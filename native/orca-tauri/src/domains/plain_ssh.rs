use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use tauri::Emitter;

struct PlainSshSession {
    stdin: Mutex<Option<ChildStdin>>,
    child: Mutex<Child>,
}

impl PlainSshSession {
    fn write_bytes(&self, data: &str) -> Result<(), String> {
        let mut guard = self.stdin.lock().map_err(|_| "ssh stdin poisoned")?;
        if let Some(ref mut stdin) = *guard {
            stdin
                .write_all(data.as_bytes())
                .and_then(|_| stdin.flush())
                .map_err(|e| format!("write ssh stdin: {e}"))?;
        }
        Ok(())
    }

    fn close(&self) {
        if let Ok(mut guard) = self.stdin.lock() {
            *guard = None;
        }
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn sessions() -> &'static Mutex<HashMap<String, Arc<PlainSshSession>>> {
    static MAP: OnceLock<Mutex<HashMap<String, Arc<PlainSshSession>>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn build_ssh_destination(target: &Value) -> Option<(String, Option<u16>, String)> {
    let host = target.get("host").and_then(Value::as_str)?.trim();
    if host.is_empty() {
        return None;
    }
    let user = target
        .get("username")
        .or_else(|| target.get("user"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let dest = match user {
        Some(u) => format!("{u}@{host}"),
        None => host.to_string(),
    };
    let port = target
        .get("port")
        .and_then(Value::as_u64)
        .and_then(|p| u16::try_from(p).ok());
    let label = target
        .get("label")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| dest.clone());
    Some((dest, port, label))
}

fn plain_ssh_open(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("plainSsh.open requires args")?;
    let target_id = args
        .get("targetId")
        .and_then(Value::as_str)
        .ok_or("targetId is required")?;

    let targets = catalog::read_rows(ctx.app, "sshTargets")?;
    let Some(target) = targets
        .into_iter()
        .find(|t| t.get("id").and_then(Value::as_str) == Some(target_id))
    else {
        return Ok(json!({ "ok": false, "reason": "unknown-target" }));
    };

    let Some((dest, port, label)) = build_ssh_destination(&target) else {
        return Ok(json!({ "ok": false, "reason": "unknown-target" }));
    };

    let mut cmd = Command::new("ssh");
    cmd.args(["-tt", "-o", "BatchMode=yes"]);
    if let Some(p) = port {
        cmd.args(["-p", &p.to_string()]);
    }
    cmd.arg(&dest)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(json!({
                "ok": false,
                "reason": "ssh-missing",
                "message": "OpenSSH client (`ssh`) was not found on PATH.",
            }));
        }
        Err(err) => {
            return Ok(json!({
                "ok": false,
                "reason": "spawn-failed",
                "message": err.to_string(),
            }));
        }
    };

    let session_id = catalog::random_id()?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let session = Arc::new(PlainSshSession {
        stdin: Mutex::new(stdin),
        child: Mutex::new(child),
    });

    if let Ok(mut map) = sessions().lock() {
        map.insert(session_id.clone(), session.clone());
    }

    if let Some(mut out) = stdout {
        let win = ctx.window.clone();
        let sid = session_id.clone();
        thread::spawn(move || {
            let mut buf = [0_u8; 4096];
            while let Ok(n) = out.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                let _ = win.emit(
                    "host:plainSsh:event",
                    json!({ "kind": "data", "sessionId": sid, "data": text }),
                );
            }
        });
    }

    if let Some(mut err_stream) = stderr {
        let win = ctx.window.clone();
        let sid = session_id.clone();
        thread::spawn(move || {
            let mut buf = [0_u8; 4096];
            while let Ok(n) = err_stream.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                let _ = win.emit(
                    "host:plainSsh:event",
                    json!({ "kind": "data", "sessionId": sid, "data": text }),
                );
            }
            let exit_code = sessions()
                .lock()
                .ok()
                .and_then(|mut m| m.remove(&sid))
                .and_then(|s| s.child.lock().ok().and_then(|mut c| c.wait().ok()))
                .and_then(|status| status.code())
                .unwrap_or(1);
            let _ = win.emit(
                "host:plainSsh:event",
                json!({ "kind": "exit", "sessionId": sid, "exitCode": exit_code }),
            );
        });
    }

    Ok(json!({
        "ok": true,
        "sessionId": session_id,
        "label": label,
    }))
}

fn plain_ssh_write(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("plainSsh.write requires args")?;
    let session_id = args
        .get("sessionId")
        .and_then(Value::as_str)
        .ok_or("sessionId is required")?;
    let data = args.get("data").and_then(Value::as_str).unwrap_or("");
    if let Ok(map) = sessions().lock() {
        if let Some(s) = map.get(session_id) {
            s.write_bytes(data)?;
        }
    }
    Ok(Value::Null)
}

fn plain_ssh_resize(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn plain_ssh_close(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let session_id = params
        .as_ref()
        .and_then(|p| p.get("sessionId"))
        .and_then(Value::as_str);
    if let Some(sid) = session_id {
        if let Ok(mut map) = sessions().lock() {
            if let Some(s) = map.remove(sid) {
                s.close();
            }
        }
    }
    Ok(Value::Null)
}

fn plain_ssh_ack(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("plainSsh.open", plain_ssh_open),
    ("plainSsh.write", plain_ssh_write),
    ("plainSsh.resize", plain_ssh_resize),
    ("plainSsh.close", plain_ssh_close),
    ("plainSsh.ack", plain_ssh_ack),
];
