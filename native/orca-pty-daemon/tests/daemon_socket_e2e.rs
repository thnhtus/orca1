//! End-to-end: spawn the real daemon binary, speak the Electron daemon's wire protocol over its
//! Unix socket, and verify the ownership rules (dead entry left behind, own artifacts cleaned up).

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

const PROTOCOL_VERSION: u32 = 63;

struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        let mut suffix = [0u8; 6];
        getrandom::fill(&mut suffix).unwrap();
        let hex: String = suffix.iter().map(|byte| format!("{byte:02x}")).collect();
        let dir = std::env::temp_dir().join(format!("orca-pty-daemon-e2e-{hex}"));
        std::fs::create_dir_all(&dir).unwrap();
        Scratch { dir }
    }
    fn socket(&self) -> PathBuf {
        self.dir.join(format!("daemon-v{PROTOCOL_VERSION}.sock"))
    }
    fn token(&self) -> PathBuf {
        self.dir.join(format!("daemon-v{PROTOCOL_VERSION}.token"))
    }
    fn pid(&self) -> PathBuf {
        self.dir.join(format!("daemon-v{PROTOCOL_VERSION}.pid"))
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
    let binary = env!("CARGO_BIN_EXE_orca-pty-daemon");
    let stderr = std::fs::File::create(scratch.dir.join("daemon.stderr")).unwrap();
    let child = Command::new(binary)
        .arg("--socket")
        .arg(scratch.socket())
        .arg("--token")
        .arg(scratch.token())
        .arg("--pid-record")
        .arg(scratch.pid())
        .arg("--launch-nonce")
        .arg("e2e-nonce")
        .stdout(std::process::Stdio::null())
        .stderr(stderr)
        .spawn()
        .expect("spawn daemon");
    DaemonProcess(child)
}

fn daemon_stderr(scratch: &Scratch) -> String {
    std::fs::read_to_string(scratch.dir.join("daemon.stderr")).unwrap_or_default()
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

struct Client {
    writer: UnixStream,
    reader: BufReader<UnixStream>,
}

impl Client {
    fn connect(socket: &Path, token: &str, role: &str, client_id: &str) -> Client {
        let stream = match UnixStream::connect(socket) {
            Ok(stream) => stream,
            Err(error) => panic!("connect {}: {error}", socket.display()),
        };
        // Accepted sockets can inherit O_NONBLOCK from the listener (macOS); make this side block.
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let reader = BufReader::new(stream.try_clone().unwrap());
        let mut client = Client {
            writer: stream,
            reader,
        };
        client.write(&json!({
            "type": "hello",
            "version": PROTOCOL_VERSION,
            "token": token,
            "clientId": client_id,
            "role": role,
        }));
        let hello = client.read();
        assert_eq!(hello["type"], "hello");
        assert_eq!(hello["ok"], true, "hello rejected: {hello}");
        client
    }

    fn write(&mut self, value: &Value) {
        let mut line = serde_json::to_string(value).unwrap();
        line.push('\n');
        self.writer.write_all(line.as_bytes()).unwrap();
    }

    /// `None` on a read timeout; panics when the daemon closes the stream.
    fn try_read(&mut self) -> Option<Value> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) => panic!("daemon closed the stream"),
            Ok(_) => Some(serde_json::from_str(line.trim()).unwrap()),
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => None,
            Err(error) => panic!("read stream: {error}"),
        }
    }

    fn read(&mut self) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let mut line = String::new();
            match self.reader.read_line(&mut line) {
                Ok(0) => panic!("daemon closed the connection"),
                Ok(_) => return serde_json::from_str(line.trim()).unwrap(),
                // A read timeout is not a closed stream; keep waiting until the deadline.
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
        self.read_for(id)
    }

    fn read_for(&mut self, id: &str) -> Value {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let mut line = String::new();
            match self.reader.read_line(&mut line) {
                Ok(0) => panic!("daemon closed the connection waiting for {id}"),
                Ok(_) => return serde_json::from_str(line.trim()).unwrap(),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        Instant::now() < deadline,
                        "timed out waiting for reply to {id}"
                    );
                    continue;
                }
                Err(error) => panic!("read daemon reply for {id}: {error}"),
            }
        }
    }
}

#[test]
fn daemon_serves_the_electron_wire_protocol_and_shuts_down_cleanly() {
    let scratch = Scratch::new();
    let mut daemon = spawn_daemon(&scratch);
    wait_for_file(&scratch.token());
    wait_for_file(&scratch.socket());
    let token = std::fs::read_to_string(scratch.token()).unwrap();
    assert!(
        UnixStream::connect(scratch.socket()).is_ok(),
        "daemon not serving: {}",
        daemon_stderr(&scratch)
    );

    // The stream role pairs with the control client id.
    let mut stream_client = Client::connect(&scratch.socket(), &token, "stream", "e2e-client");
    let mut control = Client::connect(&scratch.socket(), &token, "control", "e2e-client");

    let pong = control.request("r1", "ping", None);
    assert_eq!(pong["id"], "r1");
    assert_eq!(pong["ok"], true);
    assert_eq!(pong["payload"]["pong"], true);

    let sessions = control.request("r2", "listSessions", None);
    assert_eq!(sessions["payload"]["sessions"], json!([]));
    assert_eq!(sessions["payload"]["liveRelays"], 0);

    let missing = control.request("r3", "getSize", Some(json!({ "sessionId": "nope" })));
    assert_eq!(missing["ok"], false);
    assert!(missing["error"]
        .as_str()
        .unwrap()
        .contains("Unknown session"));

    let unknown = control.request("r4", "relaySpawn", None);
    assert_eq!(unknown["ok"], false);
    assert!(unknown["error"]
        .as_str()
        .unwrap()
        .starts_with("Unknown request type"));

    // A real PTY: spawn a shell, write a command, receive its output on the stream socket.
    let created = control.request(
        "r4b",
        "createOrAttach",
        Some(json!({ "sessionId": "pty-e2e", "cols": 80, "rows": 24, "cwd": scratch.dir })),
    );
    assert_eq!(created["ok"], true, "createOrAttach failed: {created}");
    assert_eq!(created["payload"]["isNew"], true);
    assert!(created["payload"]["pid"].as_u64().unwrap() > 0);
    let listed = control.request("r4c", "listSessions", None);
    assert_eq!(listed["payload"]["sessions"][0]["sessionId"], "pty-e2e");
    let size = control.request("r4d", "getSize", Some(json!({ "sessionId": "pty-e2e" })));
    assert_eq!(size["payload"]["cols"], 80);
    let written = control.request(
        "r4e",
        "write",
        Some(json!({ "sessionId": "pty-e2e", "data": "echo orca-pty-ok\r" })),
    );
    assert_eq!(written["ok"], true, "write failed: {written}");

    // The stream socket carries the PTY output.
    let mut output = String::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !output.contains("orca-pty-ok") && Instant::now() < deadline {
        // Read timeout when the shell is idle: that is not a closed stream.
        let event = match stream_client.try_read() {
            Some(event) => event,
            None => continue,
        };
        if event["event"] == "data" {
            output.push_str(event["payload"]["data"].as_str().unwrap_or_default());
        }
    }
    assert!(output.contains("orca-pty-ok"), "pty output: {output:?}");
    // Resize reaches the tty: `stty size` prints rows then cols.
    let resized = control.request(
        "r4j",
        "resize",
        Some(json!({ "sessionId": "pty-e2e", "cols": 132, "rows": 40 })),
    );
    assert_eq!(resized["ok"], true, "resize failed: {resized}");
    control.request(
        "r4k",
        "write",
        Some(json!({ "sessionId": "pty-e2e", "data": "stty size\r" })),
    );
    let mut size_output = String::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !size_output.contains("40 132") && Instant::now() < deadline {
        if let Some(event) = stream_client.try_read() {
            if event["event"] == "data" {
                size_output.push_str(event["payload"]["data"].as_str().unwrap_or_default());
            }
        }
    }
    assert!(size_output.contains("40 132"), "stty size: {size_output:?}");

    // A snapshot replays the retained scrollback so a reattach can rebuild the screen.
    let snapshot = control.request(
        "r4l",
        "getSnapshot",
        Some(json!({ "sessionId": "pty-e2e" })),
    );
    assert_eq!(snapshot["ok"], true);
    assert!(snapshot["payload"]["snapshot"]["data"]
        .as_str()
        .unwrap()
        .contains("orca-pty-ok"));

    // Pause stops the reader draining; resume delivers what the PTY buffered meanwhile.
    let paused = control.request("r4g", "pausePty", Some(json!({ "sessionId": "pty-e2e" })));
    assert_eq!(paused["ok"], true);
    control.request(
        "r4h",
        "write",
        Some(json!({ "sessionId": "pty-e2e", "data": "echo buffered-while-paused\r" })),
    );
    let resumed = control.request("r4i", "resumePty", Some(json!({ "sessionId": "pty-e2e" })));
    assert_eq!(resumed["ok"], true);
    let mut resumed_output = String::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !resumed_output.contains("buffered-while-paused") && Instant::now() < deadline {
        if let Some(event) = stream_client.try_read() {
            if event["event"] == "data" {
                resumed_output.push_str(event["payload"]["data"].as_str().unwrap_or_default());
            }
        }
    }
    assert!(
        resumed_output.contains("buffered-while-paused"),
        "output after resume: {resumed_output:?}"
    );

    // Kill ends the shell; the exit event carries the observed signal cause, never a guess.
    let killed = control.request("r4f", "kill", Some(json!({ "sessionId": "pty-e2e" })));
    assert_eq!(killed["ok"], true);
    let mut exit_event = None;
    let deadline = Instant::now() + Duration::from_secs(10);
    while exit_event.is_none() && Instant::now() < deadline {
        if let Some(event) = stream_client.try_read() {
            if event["event"] == "exit" {
                exit_event = Some(event);
            }
        }
    }
    let exit_event = exit_event.expect("exit event after kill");
    assert_eq!(exit_event["sessionId"], "pty-e2e");
    // The cause is observed evidence, never a guess: a shell may trap SIGHUP and exit with a
    // code, so accept either shape but require the payload to agree with the cause.
    let cause = &exit_event["payload"]["cause"];
    if cause["kind"] == "signaled" {
        assert_eq!(cause["signal"], 1, "kill sends SIGHUP");
        assert_eq!(exit_event["payload"]["code"], -1);
    } else {
        assert_eq!(cause["kind"], "exited");
        assert_eq!(exit_event["payload"]["code"], cause["exitCode"]);
    }

    // SIGKILL cannot be trapped: the signaled cause is deterministic.
    let created = control.request(
        "r5",
        "createOrAttach",
        Some(
            json!({ "sessionId": "pty-kill", "cols": 80, "rows": 24, "shellOverride": "/bin/sh" }),
        ),
    );
    assert_eq!(created["ok"], true);
    let signaled = control.request(
        "r5b",
        "signal",
        Some(json!({ "sessionId": "pty-kill", "signal": "SIGKILL" })),
    );
    assert_eq!(signaled["ok"], true);
    let mut kill_exit = None;
    let deadline = Instant::now() + Duration::from_secs(10);
    while kill_exit.is_none() && Instant::now() < deadline {
        if let Some(event) = stream_client.try_read() {
            if event["event"] == "exit" && event["sessionId"] == "pty-kill" {
                kill_exit = Some(event);
            }
        }
    }
    let kill_exit = kill_exit.expect("exit event after SIGKILL");
    assert_eq!(kill_exit["payload"]["cause"]["kind"], "signaled");
    assert_eq!(kill_exit["payload"]["cause"]["signal"], 9);
    assert_eq!(kill_exit["payload"]["code"], -1);

    // A notify id gets no reply: the next reply belongs to the following request.
    control.write(&json!({ "id": "notify_1", "type": "ping", "payload": null }));
    let after_notify = control.request("r5", "ping", None);
    assert_eq!(after_notify["id"], "r5");

    // Wrong token is rejected and the socket closes.
    let stream = UnixStream::connect(scratch.socket()).unwrap();
    stream.set_nonblocking(false).unwrap();
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut writer = stream;
    let hello = json!({ "type": "hello", "version": PROTOCOL_VERSION, "token": "wrong", "clientId": "x", "role": "control" });
    writer.write_all(format!("{hello}\n").as_bytes()).unwrap();
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let rejected: Value = serde_json::from_str(line.trim()).unwrap();
    assert_eq!(rejected["ok"], false);
    assert_eq!(rejected["error"], "Invalid token");

    // Shutdown: the daemon replies, exits, then removes its own token/PID record but keeps the
    // canonical socket entry for the next publisher to replace (AGENTS.md).
    control.write(&json!({ "id": "r6", "type": "shutdown", "payload": { "killSessions": false } }));
    let shutdown_reply = control.read();
    assert_eq!(shutdown_reply["id"], "r6");
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = daemon.0.try_wait().unwrap() {
            break status;
        }
        assert!(
            Instant::now() < deadline,
            "daemon did not exit after shutdown"
        );
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success(), "daemon exit status: {status}");
    assert!(!scratch.token().exists(), "owned token must be removed");
    assert!(!scratch.pid().exists(), "owned PID record must be removed");
    assert!(
        scratch.socket().exists(),
        "canonical endpoint must survive shutdown"
    );
}

#[test]
fn second_daemon_declines_to_replace_a_live_endpoint() {
    let scratch = Scratch::new();
    let mut first = spawn_daemon(&scratch);
    wait_for_file(&scratch.socket());
    let binary = env!("CARGO_BIN_EXE_orca-pty-daemon");
    let second = Command::new(binary)
        .arg("--socket")
        .arg(scratch.socket())
        .arg("--token")
        .arg(scratch.dir.join("second.token"))
        .output()
        .expect("run second daemon");
    assert!(!second.status.success(), "second daemon must decline");
    let stderr = String::from_utf8_lossy(&second.stderr);
    assert!(stderr.contains("occupied"), "stderr: {stderr}");
    // The incumbent is untouched and still serving.
    let token = std::fs::read_to_string(scratch.token()).unwrap();
    let mut control = Client::connect(&scratch.socket(), &token, "control", "probe");
    assert_eq!(control.request("p1", "ping", None)["payload"]["pong"], true);
    let _ = first.0.kill();
}
