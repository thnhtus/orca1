//! PTY spawning on Unix via `openpty(3)` + `fork` (libc), the direct port of the Electron
//! daemon's `node-pty` path: the child gets the slave as its controlling terminal in a new
//! session, and the parent keeps the master fd for reads, writes and `TIOCSWINSZ`.
//!
//! Only async-signal-safe code runs between fork and exec, so the child closes inherited fds,
//! `chdir`s, applies the environment and `execve`s directly. The parent waits for the exec
//! handshake pipe so a failed exec is reported instead of looking like an instant shell exit.

use crate::pty_common::{PtyReader, PtySpec, PtyWriter, SpawnedPty};
use std::ffi::CString;
use std::os::fd::{FromRawFd, RawFd};

/// The program the PTY runs: an explicit override, then `$SHELL`, then the login shell.
pub fn resolve_shell(spec: &PtySpec, env_lookup: impl Fn(&str) -> Option<String>) -> String {
    if let Some(shell) = spec
        .shell_override
        .as_ref()
        .filter(|shell| !shell.trim().is_empty())
    {
        return shell.clone();
    }
    if let Some(shell) = env_lookup("SHELL").filter(|shell| !shell.trim().is_empty()) {
        return shell;
    }
    login_shell().unwrap_or_else(|| "/bin/sh".to_string())
}

fn login_shell() -> Option<String> {
    // SAFETY: getpwuid returns a pointer into libc-owned storage; pw_shell is read immediately.
    unsafe {
        let entry = libc::getpwuid(libc::getuid());
        if entry.is_null() || (*entry).pw_shell.is_null() {
            return None;
        }
        std::ffi::CStr::from_ptr((*entry).pw_shell)
            .to_str()
            .ok()
            .map(str::to_string)
    }
}

/// The Unix master fd, cloned once: the reader reads its copy while the writer writes its own.
pub struct UnixPtyReader {
    master: std::fs::File,
}

/// Writes and resizes through the master fd.
pub struct UnixPtyWriter {
    master: std::fs::File,
}

impl PtyReader for UnixPtyReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        use std::io::Read;
        self.master.read(buffer)
    }
}

impl PtyWriter for UnixPtyWriter {
    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        use std::io::Write;
        self.master.write_all(bytes)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        use std::io::Write;
        self.master.flush()
    }
    fn resize(&self, cols: u32, rows: u32) -> Result<(), String> {
        set_window_size(&self.master, cols, rows)
    }
}

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// Spawns the shell on a new PTY. `environment` is the complete child environment.
pub fn spawn(spec: &PtySpec, environment: &[(String, String)]) -> Result<SpawnedPty, String> {
    let shell = resolve_shell(spec, |key| {
        environment
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
    });
    let shell_c = CString::new(shell.clone()).map_err(|_| "shell path contains NUL".to_string())?;
    let argv0_c = CString::new(
        shell
            .rsplit('/')
            .next()
            .map(|name| format!("-{name}"))
            .unwrap_or_else(|| shell.clone()),
    )
    .map_err(|_| "shell name contains NUL".to_string())?;
    let argv: [*const libc::c_char; 2] = [argv0_c.as_ptr(), std::ptr::null()];
    let env_c: Vec<CString> = environment
        .iter()
        .map(|(key, value)| CString::new(format!("{key}={value}")))
        .collect::<Result<_, _>>()
        .map_err(|_| "environment contains NUL".to_string())?;
    let mut env_ptr: Vec<*const libc::c_char> = env_c.iter().map(|item| item.as_ptr()).collect();
    env_ptr.push(std::ptr::null());
    let cwd_c = match spec.cwd.as_deref() {
        Some(cwd) => Some(CString::new(cwd).map_err(|_| "cwd contains NUL".to_string())?),
        None => None,
    };

    let mut master: RawFd = -1;
    let mut slave: RawFd = -1;
    let mut winsize = libc::winsize {
        ws_row: 24,
        ws_col: 80,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: openpty writes two fds; a null name/termios keeps the platform defaults.
    // termios and winsize are const on Linux and mutable on macOS, so the pointers are cast.
    let opened = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut winsize as *mut libc::winsize,
        )
    };
    if opened != 0 {
        return Err(format!("openpty failed: errno {}", errno()));
    }
    // Computed before fork: sysconf is not async-signal-safe in the child.
    // SAFETY: sysconf only reads a limit.
    let open_max = {
        let max = unsafe { libc::sysconf(libc::_SC_OPEN_MAX) };
        if max > 0 {
            max.min(65_536) as i32
        } else {
            1024
        }
    };
    let mut exec_pipe: [RawFd; 2] = [-1, -1];
    // SAFETY: pipe writes two fds.
    if unsafe { libc::pipe(exec_pipe.as_mut_ptr()) } != 0 {
        return Err(format!("pipe failed: errno {}", errno()));
    }
    // SAFETY: fork has no memory-safety preconditions; both branches are restricted to
    // async-signal-safe calls until execve/_exit.
    let pid = unsafe { libc::fork() };
    if pid < 0 {
        return Err(format!("fork failed: errno {}", errno()));
    }
    if pid == 0 {
        unsafe {
            libc::close(exec_pipe[0]);
            libc::close(master);
            // New session, then make the slave our controlling terminal (stdin/out/err).
            // TIOCSCTTY is skipped when it fails: dup2 of a tty already suffices for a session leader.
            libc::setsid();
            libc::ioctl(slave, libc::TIOCSCTTY as _, 0);
            for fd in 0..3 {
                libc::dup2(slave, fd);
            }
            if slave > 2 {
                libc::close(slave);
            }
            for fd in 3..open_max {
                if fd != exec_pipe[1] {
                    libc::close(fd);
                }
            }
            if let Some(cwd) = cwd_c.as_ref() {
                libc::chdir(cwd.as_ptr());
            }
            // Close-on-exec: a successful exec makes the parent's read see EOF immediately.
            libc::fcntl(exec_pipe[1], libc::F_SETFD, libc::FD_CLOEXEC);
            libc::execve(shell_c.as_ptr(), argv.as_ptr(), env_ptr.as_ptr());
            let failure = errno();
            libc::write(exec_pipe[1], &failure as *const i32 as *const _, 4);
            libc::_exit(127);
        }
    }
    // Parent: the slave belongs to the child; success is indicated by exec closing the pipe.
    unsafe {
        libc::close(slave);
        libc::close(exec_pipe[1]);
    }
    let mut reported: i32 = 0;
    let read = unsafe { libc::read(exec_pipe[0], &mut reported as *mut i32 as *mut _, 4) };
    unsafe { libc::close(exec_pipe[0]) };
    if read == 4 {
        // The child failed to exec; reap it and never hand out a dead PTY.
        unsafe {
            libc::close(master);
            let mut status = 0;
            libc::waitpid(pid, &mut status, 0);
        }
        return Err(format!("exec {} failed: errno {reported}", shell));
    }
    // SAFETY: openpty returned a valid master fd owned by us.
    let master = unsafe { std::fs::File::from_raw_fd(master) };
    let reader = master
        .try_clone()
        .map_err(|error| format!("clone pty master: {error}"))?;
    Ok(SpawnedPty {
        reader: Box::new(UnixPtyReader { master: reader }),
        writer: Box::new(UnixPtyWriter { master }),
        pid: pid as u32,
        shell,
    })
}

/// Applies a terminal size to the PTY master.
fn set_window_size(master: &std::fs::File, cols: u32, rows: u32) -> Result<(), String> {
    use std::os::fd::AsRawFd;
    let winsize = libc::winsize {
        ws_row: rows.min(u16::MAX as u32) as u16,
        ws_col: cols.min(u16::MAX as u32) as u16,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: TIOCSWINSZ reads a winsize from the valid master fd.
    let result = unsafe { libc::ioctl(master.as_raw_fd(), libc::TIOCSWINSZ, &winsize) };
    if result != 0 {
        return Err(format!("TIOCSWINSZ failed: errno {}", errno()));
    }
    Ok(())
}

/// Sends a signal to the session's process group (the shell and everything it started).
pub fn signal_session(pid: u32, signal: i32) -> Result<(), String> {
    // fork's child is a session leader, so its pid is also the process group id.
    // SAFETY: kill takes plain integers.
    let result = unsafe { libc::kill(-(pid as libc::pid_t), signal) };
    if result != 0 {
        return Err(format!("kill(-{pid}) failed: errno {}", errno()));
    }
    Ok(())
}

/// The `SIG*` names the renderer may send, mapped to numbers.
pub fn signal_number(name: &str) -> Option<i32> {
    Some(
        match name.trim().to_ascii_uppercase().trim_start_matches("SIG") {
            "HUP" => libc::SIGHUP,
            "INT" => libc::SIGINT,
            "QUIT" => libc::SIGQUIT,
            "KILL" => libc::SIGKILL,
            "TERM" => libc::SIGTERM,
            "USR1" => libc::SIGUSR1,
            "USR2" => libc::SIGUSR2,
            "CONT" => libc::SIGCONT,
            "STOP" => libc::SIGSTOP,
            "TSTP" => libc::SIGTSTP,
            "WINCH" => libc::SIGWINCH,
            _ => return None,
        },
    )
}

/// Collects the child's wait status; only observed evidence is reported.
pub fn wait_status(pid: u32) -> (i32, Option<crate::pty_common::ExitKind>) {
    use crate::pty_common::ExitKind;
    let mut status = 0;
    // SAFETY: waitpid on our own child; a signal death reports its number instead.
    let _ = unsafe { libc::waitpid(pid as libc::pid_t, &mut status, 0) };
    if libc::WIFEXITED(status) {
        let code = libc::WEXITSTATUS(status);
        (
            code,
            Some(ExitKind {
                kind: "exited",
                value: code,
            }),
        )
    } else if libc::WIFSIGNALED(status) {
        (
            -1,
            Some(ExitKind {
                kind: "signaled",
                value: libc::WTERMSIG(status),
            }),
        )
    } else {
        (-1, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_environment() -> Vec<(String, String)> {
        std::env::vars().collect()
    }

    #[test]
    fn shell_override_wins_then_environment_then_login_shell() {
        let mut spec = PtySpec::default();
        assert_eq!(
            resolve_shell(&spec, |key| (key == "SHELL")
                .then(|| "/bin/fish".to_string())),
            "/bin/fish"
        );
        spec.shell_override = Some("/bin/bash".into());
        assert_eq!(
            resolve_shell(&spec, |_| Some("/bin/fish".to_string())),
            "/bin/bash"
        );
        assert!(!resolve_shell(&PtySpec::default(), |_| None).is_empty());
    }

    #[test]
    fn spawns_a_shell_that_echoes_and_reports_the_pty_size() {
        let spec = PtySpec {
            cwd: Some(std::env::temp_dir().to_string_lossy().to_string()),
            shell_override: Some("/bin/sh".into()),
            ..Default::default()
        };
        let mut spawned = spawn(&spec, &test_environment()).expect("spawn pty");
        spawned.writer.resize(101, 33).expect("set size");
        // `stty size` reads the winsize straight from the tty: rows cols.
        spawned
            .writer
            .write_all(b"echo pty-marker; stty size\r")
            .expect("write to pty");
        let mut output = String::new();
        let mut buffer = [0u8; 4096];
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while (!output.contains("pty-marker") || !output.contains("33 101"))
            && std::time::Instant::now() < deadline
        {
            match spawned.reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => output.push_str(&String::from_utf8_lossy(&buffer[..read])),
                Err(_) => break,
            }
        }
        assert!(output.contains("pty-marker"), "output: {output:?}");
        assert!(output.contains("33 101"), "winsize not applied: {output:?}");
        signal_session(spawned.pid, libc::SIGHUP).expect("hang up shell");
    }

    #[test]
    fn failed_exec_is_reported_and_the_child_is_reaped() {
        let spec = PtySpec {
            shell_override: Some("/definitely/not/a/shell".into()),
            ..Default::default()
        };
        let error = spawn(&spec, &test_environment()).err().expect("must fail");
        assert!(error.contains("exec"), "error: {error}");
    }

    #[test]
    fn signal_names_map_to_numbers() {
        assert_eq!(signal_number("SIGTERM"), Some(libc::SIGTERM));
        assert_eq!(signal_number("int"), Some(libc::SIGINT));
        assert_eq!(signal_number("BOGUS"), None);
    }
}
