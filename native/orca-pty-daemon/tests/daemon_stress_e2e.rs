//! D2.6 stress and crash invariants: many PTYs at once, large output, no FD or process leaks
//! after sessions close, and no orphaned shells after the daemon is SIGKILLed (closing the PTY
//! master hangs up the session).

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

const PROTOCOL_VERSION: u32 = 63;
const SESSIONS: usize = 50;

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        let mut suffix = [0u8; 6];
        getrandom::fill(&mut suffix).unwrap();
        let hex: String = suffix.iter().map(|byte| format!("{byte:02x}")).collect();
        let dir = std::env::temp_dir().join(format!("orca-pty-stress-{hex}"));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch { dir }
    }
    fn socket(&self) -> PathBuf {
        self.dir.join(format!("daemon-v{PROTOCOL_VERSION}.sock"))
    }
    fn token(&self) -> PathBuf {
        self.dir.join(format!("daemon-v{PROTOCOL_VERSION}.token"))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct DaemonProcess(Child);

impl Drop for DaemonProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn_daemon(scratch: &Scratch) -> DaemonProcess {
    let stderr = std::fs::File::create(scratch.dir.join("daemon.stderr")).unwrap();
    DaemonProcess(
        Command::new(env!("CARGO_BIN_EXE_orca-pty-daemon"))
            .arg("--socket")
            .arg(scratch.socket())
            .arg("--token")
            .arg(scratch.token())
            .stdout(std::process::Stdio::null())
            .stderr(stderr)
            .spawn()
            .expect("spawn daemon"),
    )
}

fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !path.exists() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Control {
    writer: UnixStream,
    reader: BufReader<UnixStream>,
}

impl Control {
    fn connect(socket: &Path, token: &str) -> Control {
        let stream = UnixStream::connect(socket).expect("connect daemon");
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let mut control = Control {
            reader: BufReader::new(stream.try_clone().unwrap()),
            writer: stream,
        };
        control.write(&json!({
            "type": "hello",
            "version": PROTOCOL_VERSION,
            "token": token,
            "clientId": "stress-control",
            "role": "control",
        }));
        let hello = control.read();
        assert_eq!(hello["ok"], true, "hello rejected: {hello}");
        control
    }

    fn write(&mut self, value: &Value) {
        let mut line = serde_json::to_string(value).unwrap();
        line.push('\n');
        self.writer.write_all(line.as_bytes()).unwrap();
    }

    fn read(&mut self) -> Value {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let mut line = String::new();
            match self.reader.read_line(&mut line) {
                Ok(0) => panic!("daemon closed the connection"),
                Ok(_) => return serde_json::from_str(line.trim()).unwrap(),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        Instant::now() < deadline,
                        "timed out waiting for daemon reply"
                    );
                    continue;
                }
                Err(error) => panic!("read daemon reply: {error}"),
            }
        }
    }

    fn request(&mut self, id: &str, kind: &str, payload: Option<Value>) -> Value {
        self.write(&json!({
            "id": id,
            "type": kind,
            "payload": payload.unwrap_or(Value::Null),
        }));
        self.read()
    }
}

fn pid_exists(pid: u32) -> bool {
    // signal 0 only checks existence and permission.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

fn open_fd_count(pid: u32) -> Option<usize> {
    let proc_dir = format!("/proc/{pid}/fd");
    if let Ok(entries) = std::fs::read_dir(&proc_dir) {
        return Some(entries.count());
    }
    // macOS has no /proc: count lsof's file rows for this pid.
    let output = Command::new("lsof")
        .arg("-p")
        .arg(pid.to_string())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    Some(
        text.lines()
            .skip(1)
            .filter(|line| !line.trim().is_empty())
            .count(),
    )
}

fn wait_gone(pid: u32, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !pid_exists(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    !pid_exists(pid)
}

#[test]
fn fifty_terminals_with_large_output_leak_no_fds_or_processes() {
    let scratch = Scratch::new();
    let daemon = spawn_daemon(&scratch);
    wait_for_file(&scratch.token());
    wait_for_file(&scratch.socket());
    let token = std::fs::read_to_string(scratch.token()).unwrap();
    let daemon_pid = daemon.0.id();
    let mut control = Control::connect(&scratch.socket(), &token);
    // Connections are disposed when a client disconnects, but this client stays; measure the
    // baseline after it authenticated so its own fds are included.
    let baseline_fds = open_fd_count(daemon_pid).expect("count daemon fds");

    let mut pids = Vec::new();
    for index in 0..SESSIONS {
        let session_id = format!("stress-{index}");
        let created = control.request(
            &format!("c{index}"),
            "createOrAttach",
            Some(json!({
                "sessionId": session_id,
                "cols": 80,
                "rows": 24,
                "cwd": scratch.dir,
                "shellOverride": "/bin/sh",
            })),
        );
        assert_eq!(created["ok"], true, "create {index} failed: {created}");
        pids.push(created["payload"]["pid"].as_u64().unwrap() as u32);
        // Large output: the reader drains it, the scrollback keeps its capped tail.
        let written = control.request(
            &format!("w{index}"),
            "write",
            Some(json!({ "sessionId": session_id, "data": "seq 1 20000\\r" })),
        );
        assert_eq!(written["ok"], true);
    }
    let listed = control.request("list", "listSessions", None);
    assert_eq!(
        listed["payload"]["sessions"].as_array().unwrap().len(),
        SESSIONS
    );

    // Let the output drain, then close every session.
    std::thread::sleep(Duration::from_millis(500));
    for index in 0..SESSIONS {
        let killed = control.request(
            &format!("k{index}"),
            "kill",
            Some(json!({ "sessionId": format!("stress-{index}") })),
        );
        assert_eq!(killed["ok"], true);
    }
    for pid in &pids {
        assert!(
            wait_gone(*pid, Duration::from_secs(10)),
            "shell {pid} survived its session kill"
        );
    }
    let listed = control.request("listAfter", "listSessions", None);
    assert_eq!(
        listed["payload"]["sessions"].as_array().unwrap().len(),
        0,
        "registry must forget exited sessions"
    );

    // No descriptor leak: every PTY pair and reader is released after the sessions end.
    let deadline = Instant::now() + Duration::from_secs(10);
    let final_fds = loop {
        let count = open_fd_count(daemon_pid).expect("count daemon fds");
        if count <= baseline_fds + 2 || Instant::now() >= deadline {
            break count;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    assert!(
        final_fds <= baseline_fds + 2,
        "fd leak: baseline {baseline_fds}, after {final_fds}"
    );
}

#[test]
fn killing_the_daemon_orphans_no_shells() {
    let scratch = Scratch::new();
    let mut daemon = spawn_daemon(&scratch);
    wait_for_file(&scratch.token());
    wait_for_file(&scratch.socket());
    let token = std::fs::read_to_string(scratch.token()).unwrap();
    let mut control = Control::connect(&scratch.socket(), &token);

    let mut pids = Vec::new();
    for index in 0..5 {
        let created = control.request(
            &format!("c{index}"),
            "createOrAttach",
            Some(json!({
                "sessionId": format!("crash-{index}"),
                "cols": 80,
                "rows": 24,
                "shellOverride": "/bin/sh",
            })),
        );
        pids.push(created["payload"]["pid"].as_u64().unwrap() as u32);
    }

    // Hard crash: no shutdown RPC, no cleanup path runs.
    daemon.0.kill().unwrap();
    daemon.0.wait().unwrap();

    // Closing the PTY masters hangs up each session; the shells must not survive.
    for pid in &pids {
        assert!(
            wait_gone(*pid, Duration::from_secs(10)),
            "shell {pid} was orphaned by the daemon crash"
        );
    }
}
