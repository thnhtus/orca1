//! PTY spawning through the `script(1)` utility.
//!
//! `script` allocates a real PTY for its child (`script -q /dev/null sh -c ...`), so a terminal
//! gets the tty semantics it expects (line editing, job control, `isatty`) without a libc
//! dependency. It runs in its own session, so killing it kills the whole process group.
//!
//! Linux `script` takes `-e -c <cmd>`; the BSD/macOS `script` takes the command positionally.
//! Windows ConPTY comes with the Windows port of this module.

use std::process::{Command, Stdio};

#[derive(Debug, Clone)]
pub struct PtySpec {
    pub cwd: Option<String>,
    pub command: Option<String>,
    pub shell_override: Option<String>,
    pub env: Vec<(String, String)>,
    pub env_to_delete: Vec<String>,
}

#[derive(Debug)]
pub struct SpawnedPty {
    pub child: std::process::Child,
}

fn default_shell() -> String {
    std::env::var("SHELL")
        .ok()
        .filter(|shell| !shell.trim().is_empty())
        .unwrap_or_else(|| "/bin/zsh".to_string())
}

/// The program the PTY runs: an explicit override, then `$SHELL`, then the platform default.
pub fn resolve_shell(spec: &PtySpec) -> String {
    spec.shell_override
        .clone()
        .filter(|shell| !shell.trim().is_empty())
        .unwrap_or_else(default_shell)
}

/// Bracketed paste keeps embedded newlines from submitting an unfinished quote into PS2.
pub fn build_startup_command_submission(command: &str, bracketed_paste_safe: bool) -> String {
    let body = command.trim_end_matches(['\n', '\r']);
    if bracketed_paste_safe && (body.contains('\n') || body.contains('\r')) {
        return format!("\x1b[200~{body}\x1b[201~\r");
    }
    let mut submitted = body.replace("\r\n", "\r").replace('\n', "\r");
    submitted.push('\r');
    submitted
}

pub fn is_bracketed_paste_safe_shell(shell: &str) -> bool {
    let name = shell
        .rsplit('/')
        .next()
        .unwrap_or(shell)
        .to_ascii_lowercase();
    name == "bash" || name == "zsh"
}

pub fn spawn(spec: &PtySpec) -> Result<SpawnedPty, String> {
    let shell = resolve_shell(spec);
    let mut command = Command::new("script");
    command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdin(Stdio::piped());
    if cfg!(target_os = "linux") {
        command.arg("-q").arg("-e").arg("-c");
    } else {
        command.arg("-q");
    }
    // Run the shell in a login-less interactive mode; the startup command (if any) is typed in
    // after the session starts, like the Electron daemon's shell-ready barrier.
    let inner = format!("exec {shell} -i");
    if cfg!(target_os = "linux") {
        command.arg(&inner).arg("/dev/null");
    } else {
        command.arg("/dev/null").arg("sh").arg("-c").arg(&inner);
    }
    if let Some(cwd) = spec.cwd.as_deref() {
        command.current_dir(cwd);
    }
    for key in &spec.env_to_delete {
        command.env_remove(key);
    }
    for (key, value) in &spec.env {
        command.env(key, value);
    }
    let child = command
        .spawn()
        .map_err(|error| format!("spawn pty via script: {error}"))?;
    Ok(SpawnedPty { child })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_line_commands_submit_with_cr() {
        assert_eq!(
            build_startup_command_submission("echo hi", false),
            "echo hi\r"
        );
        assert_eq!(
            build_startup_command_submission("echo hi\n", false),
            "echo hi\r"
        );
    }

    #[test]
    fn multiline_commands_paste_bracket_only_for_paste_safe_shells() {
        let command = "if true; then\n  echo hi\nfi";
        assert_eq!(
            build_startup_command_submission(command, true),
            "\x1b[200~if true; then\n  echo hi\nfi\x1b[201~\r"
        );
        assert_eq!(
            build_startup_command_submission(command, false),
            "if true; then\r  echo hi\rfi\r"
        );
    }

    #[test]
    fn only_bash_and_zsh_are_paste_safe() {
        assert!(is_bracketed_paste_safe_shell("/bin/zsh"));
        assert!(is_bracketed_paste_safe_shell("bash"));
        assert!(!is_bracketed_paste_safe_shell("fish"));
        assert!(!is_bracketed_paste_safe_shell("pwsh"));
    }

    #[test]
    fn shell_override_wins_over_environment() {
        let spec = PtySpec {
            cwd: None,
            command: None,
            shell_override: Some("/bin/bash".into()),
            env: vec![],
            env_to_delete: vec![],
        };
        assert_eq!(resolve_shell(&spec), "/bin/bash");
    }
}
