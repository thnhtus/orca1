use super::api::{Ctx, Routes};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use tauri::Emitter;

const PROBE_SCRIPT: &str =
    "import sys, platform; print(sys.executable); print(platform.python_version())";
const KERNEL_BRIDGE_PY: &str = include_str!("../../../../resources/notebook/kernel-bridge.py");
const DETAIL_TAIL_CHARS: usize = 4000;

struct ActiveKernel {
    stdin: Mutex<Option<ChildStdin>>,
    child: Mutex<Child>,
}

impl ActiveKernel {
    fn send_json(&self, payload: &Value) -> Result<(), String> {
        let mut guard = self.stdin.lock().map_err(|_| "kernel stdin poisoned")?;
        if let Some(ref mut stdin) = *guard {
            let line = format!("{payload}\n");
            stdin
                .write_all(line.as_bytes())
                .and_then(|_| stdin.flush())
                .map_err(|e| format!("write kernel command: {e}"))?;
        }
        Ok(())
    }

    fn shutdown(&self) {
        if let Ok(mut guard) = self.stdin.lock() {
            *guard = None;
        }
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn kernels() -> &'static Mutex<HashMap<String, Arc<ActiveKernel>>> {
    static KERNELS: OnceLock<Mutex<HashMap<String, Arc<ActiveKernel>>>> = OnceLock::new();
    KERNELS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn venv_interpreter_path(env_dir: &Path) -> PathBuf {
    if cfg!(windows) {
        env_dir.join("Scripts").join("python.exe")
    } else {
        env_dir.join("bin").join("python")
    }
}

fn find_workspace_interpreters(notebook_path: &Path, root_path: Option<&Path>) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Some(mut dir) = notebook_path.parent().map(Path::to_path_buf) else {
        return found;
    };
    loop {
        for env_name in [".venv", ".conda"] {
            let env_dir = dir.join(env_name);
            let candidate = venv_interpreter_path(&env_dir);
            if candidate.exists() {
                found.push(candidate);
            } else if cfg!(windows) {
                let conda_win = env_dir.join("python.exe");
                if conda_win.exists() {
                    found.push(conda_win);
                }
            }
        }
        if let Some(root) = root_path {
            if dir == root || !dir.starts_with(root) {
                break;
            }
        } else {
            break;
        }
        let Some(parent) = dir.parent() else {
            break;
        };
        dir = parent.to_path_buf();
    }
    found
}

fn environment_dir(executable: &Path) -> Option<PathBuf> {
    let candidates = [
        executable.parent().and_then(|p| p.parent()),
        executable.parent(),
    ];
    for candidate in candidates.into_iter().flatten() {
        if candidate.join("pyvenv.cfg").exists() || candidate.join("conda-meta").exists() {
            return Some(candidate.to_path_buf());
        }
    }
    None
}

fn recorded_version(env_dir: &Path) -> Option<String> {
    let cfg_path = env_dir.join("pyvenv.cfg");
    if cfg_path.is_file() {
        if let Ok(mut file) = fs::File::open(&cfg_path) {
            let mut buf = vec![0_u8; 64 * 1024];
            if let Ok(n) = file.read(&mut buf) {
                let text = String::from_utf8_lossy(&buf[..n]);
                for line in text.lines() {
                    if let Some((k, v)) = line.split_once('=') {
                        let key = k.trim();
                        if key == "version" || key == "version_info" {
                            let ver = v.split_whitespace().next().unwrap_or("").trim();
                            if !ver.is_empty() {
                                return Some(ver.to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

fn describe_without_running(executable: &Path) -> Value {
    let env_dir = environment_dir(executable);
    let version = env_dir.as_deref().and_then(recorded_version);
    let name = env_dir
        .as_deref()
        .and_then(|p| p.file_name())
        .or_else(|| executable.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "python".to_string());
    let mut obj = json!({
        "path": executable.to_string_lossy().to_string(),
        "name": name,
    });
    if let Some(v) = version {
        obj.as_object_mut()
            .unwrap()
            .insert("version".to_string(), Value::String(v));
    }
    obj
}

fn probe_python(program: &str, args: &[&str], label: Option<&str>) -> Option<Value> {
    let mut cmd = Command::new(program);
    cmd.args(args).args(["-c", PROBE_SCRIPT]);
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut lines = stdout.lines().map(str::trim).filter(|s| !s.is_empty());
    let executable = lines.next()?.to_string();
    let version = lines.next()?.to_string();
    let name = label
        .map(str::to_string)
        .unwrap_or_else(|| {
            let p = Path::new(&executable);
            environment_dir(p)
                .and_then(|d| d.file_name().map(|n| n.to_string_lossy().to_string()))
                .or_else(|| p.file_name().map(|n| n.to_string_lossy().to_string()))
                .unwrap_or_else(|| program.to_string())
        });
    Some(json!({
        "path": executable,
        "name": name,
        "version": version,
    }))
}

fn notebook_list_python_environments(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = params.ok_or("notebook.listPythonEnvironments requires args")?;
    let file_path = args
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or("filePath is required")?;
    let root_path = args.get("rootPath").and_then(Value::as_str).map(Path::new);
    let run_workspace = args
        .get("runWorkspaceInterpreters")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let ws_paths = find_workspace_interpreters(Path::new(file_path), root_path);
    let mut seen = HashSet::new();
    let mut workspace = Vec::new();
    for p in ws_paths {
        let env = if run_workspace {
            probe_python(&p.to_string_lossy(), &[], None)
        } else {
            Some(describe_without_running(&p))
        };
        if let Some(env_val) = env {
            if let Some(ep) = env_val.get("path").and_then(Value::as_str) {
                if seen.insert(ep.to_string()) {
                    workspace.push(env_val);
                }
            }
        }
    }

    let path_commands: Vec<(&str, &[&str], &str)> = if cfg!(windows) {
        vec![("py", &["-3"], "py -3"), ("python", &[], "python")]
    } else {
        vec![("python3", &[], "python3"), ("python", &[], "python")]
    };
    let mut on_path = Vec::new();
    for (prog, extra, label) in path_commands {
        if let Some(env_val) = probe_python(prog, extra, Some(label)) {
            if let Some(ep) = env_val.get("path").and_then(Value::as_str) {
                if seen.insert(ep.to_string()) {
                    on_path.push(env_val);
                }
            }
        }
    }

    Ok(json!({
        "workspace": workspace,
        "path": on_path,
    }))
}

fn notebook_describe_python(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let path = params
        .as_ref()
        .and_then(|p| p.get("path"))
        .and_then(Value::as_str)
        .ok_or("path is required")?;
    Ok(probe_python(path, &[], None).unwrap_or(Value::Null))
}

fn notebook_start_kernel(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("notebook.startKernel requires args")?;
    let file_path = args
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or("filePath is required")?
        .to_string();
    let python = args
        .get("python")
        .and_then(Value::as_str)
        .ok_or("python is required")?
        .to_string();

    let cwd = Path::new(&file_path)
        .parent()
        .filter(|p| p.exists())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    if let Ok(mut map) = kernels().lock() {
        if let Some(prev) = map.remove(&file_path) {
            prev.shutdown();
        }
    }

    let mut child = Command::new(&python)
        .args(["-u", "-c", KERNEL_BRIDGE_PY])
        .current_dir(&cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn notebook kernel: {e}"))?;

    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let stderr_tail = Arc::new(Mutex::new(String::new()));
    if let Some(err_stream) = stderr {
        let tail_ref = stderr_tail.clone();
        thread::spawn(move || {
            let reader = BufReader::new(err_stream);
            for line in reader.lines().map_while(Result::ok) {
                if let Ok(mut buf) = tail_ref.lock() {
                    buf.push_str(&line);
                    buf.push('\n');
                    if buf.len() > DETAIL_TAIL_CHARS {
                        let start = buf.len() - DETAIL_TAIL_CHARS;
                        let trimmed = buf[start..].to_string();
                        *buf = trimmed;
                    }
                }
            }
        });
    }

    let active = Arc::new(ActiveKernel {
        stdin: Mutex::new(stdin),
        child: Mutex::new(child),
    });
    if let Ok(mut map) = kernels().lock() {
        map.insert(file_path.clone(), active.clone());
    }

    let (ready_tx, ready_rx): (Sender<Value>, Receiver<Value>) = mpsc::channel();
    let window = ctx.window.clone();
    let fp_clone = file_path.clone();
    let tail_clone = stderr_tail.clone();
    let active_weak = Arc::downgrade(&active);

    thread::spawn(move || {
        let mut ready_tx = Some(ready_tx);
        if let Some(out_stream) = stdout {
            let reader = BufReader::new(out_stream);
            for line in reader.lines().map_while(Result::ok) {
                let Ok(frame) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                let kind = frame.get("type").and_then(Value::as_str).unwrap_or("");
                if kind == "ready" {
                    if let Some(tx) = ready_tx.take() {
                        let _ = tx.send(json!({ "status": "ready" }));
                    }
                    continue;
                }
                if kind == "missing" {
                    let ext = frame
                        .get("externallyManaged")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if let Some(tx) = ready_tx.take() {
                        let _ = tx.send(json!({
                            "status": "missing-ipykernel",
                            "externallyManaged": ext,
                        }));
                    }
                    continue;
                }
                let _ = window.emit(
                    "host:notebook:kernelFrame",
                    json!({
                        "filePath": fp_clone,
                        "frame": frame,
                    }),
                );
            }
        }
        let detail = tail_clone
            .lock()
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        if let Some(tx) = ready_tx.take() {
            let msg = if detail.is_empty() {
                "Kernel exited before becoming ready.".to_string()
            } else {
                detail.clone()
            };
            let _ = tx.send(json!({ "status": "failed", "detail": msg }));
        } else {
            let _ = window.emit(
                "host:notebook:kernelFrame",
                json!({
                    "filePath": fp_clone,
                    "frame": { "type": "exit", "detail": detail },
                }),
            );
        }
        if let Some(strong) = active_weak.upgrade() {
            if let Ok(mut map) = kernels().lock() {
                if map
                    .get(&fp_clone)
                    .map(|k| Arc::ptr_eq(k, &strong))
                    .unwrap_or(false)
                {
                    map.remove(&fp_clone);
                }
            }
        }
    });

    match ready_rx.recv() {
        Ok(result) => Ok(result),
        Err(_) => Ok(json!({
            "status": "failed",
            "detail": "Kernel closed before reporting readiness.",
        })),
    }
}

fn tail_output(stdout: &[u8], stderr: &[u8]) -> String {
    let err = String::from_utf8_lossy(stderr).trim().to_string();
    let msg = if err.is_empty() {
        String::from_utf8_lossy(stdout).trim().to_string()
    } else {
        err
    };
    if msg.len() > DETAIL_TAIL_CHARS {
        msg[msg.len() - DETAIL_TAIL_CHARS..].to_string()
    } else {
        msg
    }
}

fn install_ipykernel_for_python(python: &str) -> (bool, String) {
    let run = |args: &[&str]| Command::new(python).args(args).output();
    let mut installed = match run(&["-m", "pip", "install", "-U", "ipykernel"]) {
        Ok(o) => o,
        Err(e) => return (false, format!("Failed to run pip: {e}")),
    };
    if !installed.status.success() {
        let stderr = String::from_utf8_lossy(&installed.stderr);
        if stderr.contains("No module named pip") {
            let _ = run(&["-m", "ensurepip"]);
            match run(&["-m", "pip", "install", "-U", "ipykernel"]) {
                Ok(o) => installed = o,
                Err(e) => return (false, format!("Failed to run pip: {e}")),
            }
        }
    }
    if !installed.status.success() {
        return (false, tail_output(&installed.stdout, &installed.stderr));
    }
    match run(&["-c", "import ipykernel, jupyter_client.manager"]) {
        Ok(o) if o.status.success() => (true, String::new()),
        Ok(o) => (false, tail_output(&o.stdout, &o.stderr)),
        Err(e) => (false, format!("Failed to verify ipykernel import: {e}")),
    }
}

fn notebook_install_ipykernel(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let python = params
        .as_ref()
        .and_then(|p| p.get("python"))
        .and_then(Value::as_str)
        .ok_or("python is required")?;
    let (ok, detail) = install_ipykernel_for_python(python);
    Ok(json!({ "ok": ok, "detail": detail }))
}

fn notebook_create_venv(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("notebook.createVenv requires args")?;
    let file_path = args
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or("filePath is required")?;
    let root_path = args.get("rootPath").and_then(Value::as_str);
    let python = args
        .get("python")
        .and_then(Value::as_str)
        .ok_or("python is required")?;

    let parent = root_path
        .map(PathBuf::from)
        .or_else(|| Path::new(file_path).parent().map(Path::to_path_buf))
        .ok_or("Could not resolve notebook parent directory")?;
    let venv_dir = parent.join(".venv");
    let interpreter = venv_interpreter_path(&venv_dir);

    if !interpreter.exists() {
        let out = Command::new(python)
            .args(["-m", "venv", &venv_dir.to_string_lossy()])
            .output()
            .map_err(|e| format!("create venv: {e}"))?;
        if !out.status.success() {
            return Ok(json!({
                "ok": false,
                "detail": tail_output(&out.stdout, &out.stderr),
            }));
        }
    }

    let interp_str = interpreter.to_string_lossy().to_string();
    let (ok, detail) = install_ipykernel_for_python(&interp_str);
    if !ok {
        return Ok(json!({ "ok": false, "detail": detail }));
    }
    match probe_python(&interp_str, &[], None) {
        Some(environment) => Ok(json!({ "ok": true, "environment": environment })),
        None => Ok(json!({
            "ok": false,
            "detail": format!("{interp_str} did not run after the environment was created."),
        })),
    }
}

fn notebook_execute(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("notebook.execute requires args")?;
    let file_path = args
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or("filePath is required")?;
    let code = args
        .get("code")
        .and_then(Value::as_str)
        .ok_or("code is required")?;
    if let Ok(map) = kernels().lock() {
        if let Some(kernel) = map.get(file_path) {
            kernel.send_json(&json!({ "op": "execute", "code": code }))?;
        }
    }
    Ok(Value::Null)
}

fn notebook_interrupt(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let file_path = params
        .as_ref()
        .and_then(|p| p.get("filePath"))
        .and_then(Value::as_str)
        .ok_or("filePath is required")?;
    if let Ok(map) = kernels().lock() {
        if let Some(kernel) = map.get(file_path) {
            kernel.send_json(&json!({ "op": "interrupt" }))?;
        }
    }
    Ok(Value::Null)
}

fn notebook_shutdown_kernel(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let file_path = params
        .as_ref()
        .and_then(|p| p.get("filePath"))
        .and_then(Value::as_str)
        .ok_or("filePath is required")?;
    if let Ok(mut map) = kernels().lock() {
        if let Some(kernel) = map.remove(file_path) {
            kernel.shutdown();
        }
    }
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    (
        "notebook.listPythonEnvironments",
        notebook_list_python_environments,
    ),
    ("notebook.describePython", notebook_describe_python),
    ("notebook.startKernel", notebook_start_kernel),
    ("notebook.installIpykernel", notebook_install_ipykernel),
    ("notebook.createVenv", notebook_create_venv),
    ("notebook.execute", notebook_execute),
    ("notebook.interrupt", notebook_interrupt),
    ("notebook.shutdownKernel", notebook_shutdown_kernel),
];
