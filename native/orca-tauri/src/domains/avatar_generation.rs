//! `avatarGeneration` namespace: one short image-capable agent run that makes a single avatar.
//!
//! Follows `src/main/avatar-generation/avatar-image-agent-run.ts` and
//! `avatar-image-agent-output.ts`: the agent runs in an empty temp folder, its streamed JSON names
//! where the image landed, and only images inside this run's own folders are read back.

use super::api::{to_host_value, Ctx, Routes};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const MAX_DESCRIPTION_CHARS: usize = 500;
const RUN_TIMEOUT: Duration = Duration::from_secs(4 * 60);
const MAX_OUTPUT_CHARS: usize = 2 * 1024 * 1024;
// `MAX_BOT_AVATAR_SOURCE_BYTES` from src/shared/bot-avatar.ts: what the avatar UI can accept.
const MAX_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
const PROMPT_FILE: &str = "prompt.txt";

static CANCELLED_REQUESTS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn cancelled() -> &'static Mutex<HashSet<String>> {
    CANCELLED_REQUESTS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn is_cancelled(request_id: &str) -> bool {
    cancelled()
        .lock()
        .is_ok_and(|guard| guard.contains(request_id))
}

fn clear_cancelled(request_id: &str) {
    if let Ok(mut guard) = cancelled().lock() {
        guard.remove(request_id);
    }
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn probe_cli_exists(binary: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| {
        let p = dir.join(binary);
        #[cfg(windows)]
        {
            if p.is_file() {
                return true;
            }
            for ext in ["exe", "cmd", "bat"] {
                if dir.join(format!("{binary}.{ext}")).is_file() {
                    return true;
                }
            }
            false
        }
        #[cfg(not(windows))]
        {
            p.is_file()
        }
    })
}

fn is_agent_signed_in(agent: &str) -> bool {
    let home = home_dir();
    match agent {
        "codex" => {
            std::env::var_os("OPENAI_API_KEY").is_some_and(|v| !v.is_empty())
                || home.join(".codex/auth.json").is_file()
        }
        "grok" => {
            std::env::var_os("XAI_API_KEY").is_some_and(|v| !v.is_empty())
                || home.join(".grok/config.json").is_file()
                || home.join(".config/grok/auth.json").is_file()
        }
        _ => false,
    }
}

fn avatar_capability(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let mut agents = Vec::new();
    for agent in ["codex", "grok"] {
        if probe_cli_exists(agent) {
            let status = if is_agent_signed_in(agent) {
                "ready"
            } else {
                "signed-out"
            };
            agents.push(json!({ "agent": agent, "status": status }));
        }
    }
    to_host_value(json!({ "agents": agents }))
}

pub(crate) fn validate_generate_request(
    params: &Option<Value>,
) -> Result<(&str, &str, &str), String> {
    let params = params
        .as_ref()
        .ok_or_else(|| "Invalid avatar generation args".to_string())?;
    let request_id = params
        .get("requestId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .ok_or_else(|| "Invalid requestId".to_string())?;
    let description = params
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= MAX_DESCRIPTION_CHARS)
        .ok_or_else(|| "Invalid description".to_string())?;
    let agent = params
        .get("agent")
        .and_then(Value::as_str)
        .filter(|&a| a == "codex" || a == "grok")
        .ok_or_else(|| "Unsupported avatar agent".to_string())?;
    Ok((request_id, description, agent))
}

fn avatar_prompt(description: &str) -> String {
    format!(
        "Generate one square avatar image from this description and save it as a PNG file: \
         {description}\n\
         If the description is refused or nothing can be drawn, reply with the word REFUSED."
    )
}

fn codex_args(cwd: &Path) -> Vec<String> {
    [
        "exec",
        "--json",
        "--skip-git-repo-check",
        "--ephemeral",
        "-s",
        "read-only",
        "-c",
        "model_reasoning_effort=\"low\"",
        "-C",
        &cwd.to_string_lossy(),
        "-",
    ]
    .iter()
    .map(|arg| arg.to_string())
    .collect()
}

fn grok_args(cwd: &Path) -> Vec<String> {
    [
        "--prompt-file".to_string(),
        cwd.join(PROMPT_FILE).to_string_lossy().into_owned(),
        "--permission-mode".to_string(),
        "dontAsk".to_string(),
        "--tools".to_string(),
        "image_gen".to_string(),
        "--allow".to_string(),
        "image_gen".to_string(),
        "--disable-web-search".to_string(),
        "--reasoning-effort".to_string(),
        "low".to_string(),
        "--output-format".to_string(),
        "streaming-json".to_string(),
        "--cwd".to_string(),
        cwd.to_string_lossy().into_owned(),
    ]
    .to_vec()
}

/// One agent run: its exit kind plus everything it printed (bounded like Electron's buffers).
struct AgentExit {
    kind: &'static str,
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

fn run_agent(agent: &str, prompt: &str, cwd: &Path, request_id: &str) -> AgentExit {
    let (binary, args) = if agent == "codex" {
        ("codex", codex_args(cwd))
    } else {
        ("grok", grok_args(cwd))
    };
    let stdin = if agent == "codex" {
        Stdio::piped()
    } else {
        Stdio::null()
    };
    let mut child = match Command::new(binary)
        .args(&args)
        .current_dir(cwd)
        .stdin(stdin)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(_) => {
            return AgentExit {
                kind: "error",
                code: None,
                stdout: String::new(),
                stderr: String::new(),
            }
        }
    };
    if let Some(mut input) = child.stdin.take() {
        use std::io::Write;
        let _ = input.write_all(prompt.as_bytes());
    }
    let read_bounded = |stream: Option<Box<dyn Read + Send>>| -> String {
        let Some(stream) = stream else {
            return String::new();
        };
        let mut buffer = Vec::new();
        let _ = stream.take(MAX_OUTPUT_CHARS as u64).read_to_end(&mut buffer);
        String::from_utf8_lossy(&buffer).into_owned()
    };
    // Both pipes drain before waiting, so a chatty agent can't fill one and deadlock.
    let stdout = read_bounded(child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let stderr = read_bounded(child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>));
    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < RUN_TIMEOUT && !is_cancelled(request_id) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(None) => {
                timed_out = true;
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Err(_) => break None,
        }
    };
    AgentExit {
        kind: if timed_out {
            "timed-out"
        } else if status.is_some() {
            "exit"
        } else {
            "error"
        },
        code: status.and_then(|status| status.code()),
        stdout,
        stderr,
    }
}

fn json_lines(stdout: &str) -> Vec<Value> {
    stdout
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            trimmed
                .starts_with('{')
                .then(|| serde_json::from_str(trimmed).ok())
                .flatten()
        })
        .filter(Value::is_object)
        .collect()
}

fn safe_id(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn codex_thread_id(stdout: &str) -> Option<String> {
    json_lines(stdout).into_iter().find_map(|record| {
        (record["type"] == "thread.started")
            .then(|| record["thread_id"].as_str().map(str::to_string))
            .flatten()
            .filter(|id| safe_id(id))
    })
}

fn string_field(record: &Value, key: &str) -> String {
    match &record[key] {
        Value::String(text) => text.clone(),
        Value::Object(object) => object
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        _ => String::new(),
    }
}

fn agent_error_text(stdout: &str) -> String {
    json_lines(stdout)
        .iter()
        .filter(|record| record["type"] == "error" || record["type"] == "turn.failed")
        .map(|record| format!("{} {}", string_field(record, "message"), string_field(record, "error")))
        .collect::<Vec<_>>()
        .join("\n")
}

fn agent_reply_text(stdout: &str) -> String {
    json_lines(stdout)
        .iter()
        .map(|record| {
            if record["type"] == "text" {
                return record["data"].as_str().unwrap_or_default().to_string();
            }
            let item = &record["item"];
            if record["type"] == "item.completed" && item["type"] == "agent_message" {
                if let Some(text) = item["text"].as_str() {
                    return format!("{text}\n");
                }
            }
            String::new()
        })
        .collect()
}

fn matches_any(patterns: &[&str], text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    patterns.iter().any(|pattern| {
        if pattern.starts_with('/') {
            // `/re/` entries are the original case-insensitive regexes, kept as literal probes.
            lower.contains(pattern.trim_matches('/').split('|').next().unwrap_or(""))
        } else {
            lower.contains(pattern)
        }
    })
}

fn classify_failure(output: &str) -> &'static str {
    const USAGE_LIMIT: &[&str] = &[
        "usage limit",
        "rate limit",
        "quota",
        "too many requests",
        "/429/",
        "credits",
        "out of credits",
    ];
    const SIGNED_OUT: &[&str] = &[
        "not logged in",
        "not signed in",
        "log in again",
        "sign in again",
        "please log in",
        "please sign in",
        "unauthorized",
        "unauthorised",
        "/401/",
        "authentication",
        "invalid api key",
        "token expired",
        "token revoked",
    ];
    if matches_any(USAGE_LIMIT, output) {
        return "usage-limit";
    }
    if matches_any(SIGNED_OUT, output) {
        return "signed-out";
    }
    "failed"
}

fn image_mime(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

fn is_inside(directory: &Path, path: &Path) -> bool {
    path.strip_prefix(directory)
        .is_ok_and(|relative| !relative.as_os_str().is_empty())
}

fn grok_sessions_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("GROK_SESSIONS_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(dir) = std::env::var_os("XDG_STATE_HOME") {
        return PathBuf::from(dir).join("grok").join("sessions");
    }
    home_dir().join(".grok").join("sessions")
}

/// Grok files a run's session under its cwd, encoded into one folder name.
fn grok_session_dirs(cwd: &Path) -> Vec<PathBuf> {
    let root = grok_sessions_dir();
    let names: Vec<PathBuf> = [cwd.to_path_buf(), cwd.canonicalize().unwrap_or(cwd.to_path_buf())]
        .into_iter()
        .map(|path| {
            let encoded = path
                .to_string_lossy()
                .trim_start_matches('/')
                .replace(['/', '\\', ':'], "-");
            root.join(encoded)
        })
        .collect();
    let mut roots = vec![root.clone()];
    if let Ok(real) = root.canonicalize() {
        roots.push(real);
    }
    roots
        .into_iter()
        .flat_map(|_| names.iter().cloned())
        .collect()
}

fn grok_tool_path(text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(text).ok()?;
    value["path"].as_str().map(str::to_string)
}

fn grok_image_paths(stdout: &str) -> Vec<String> {
    let mut image_calls = HashSet::new();
    let mut paths = Vec::new();
    for record in json_lines(stdout) {
        if record["type"] == "tool_call" && record["toolName"] == "image_gen" {
            image_calls.insert(record["toolCallId"].to_string());
            continue;
        }
        if record["type"] != "tool_call_update"
            || record["status"] != "completed"
            || !image_calls.contains(&record["toolCallId"].to_string())
        {
            continue;
        }
        if let Some(content) = record["content"].as_array() {
            for entry in content {
                let inner = &entry["content"];
                if inner["type"] == "text" {
                    if let Some(path) = inner["text"].as_str().and_then(grok_tool_path) {
                        paths.push(path);
                    }
                }
            }
        }
    }
    paths
}

fn newest_image_in(directory: &Path) -> Option<PathBuf> {
    let mut newest: Option<(PathBuf, std::time::SystemTime)> = None;
    for entry in std::fs::read_dir(directory).ok()?.flatten() {
        let path = entry.path();
        if image_mime(&path).is_none() {
            continue;
        }
        let modified = entry.metadata().and_then(|m| m.modified()).ok();
        if let Some(modified) = modified {
            if newest.as_ref().is_none_or(|(_, at)| modified > *at) {
                newest = Some((path, modified));
            }
        }
    }
    newest.map(|(path, _)| path)
}

fn image_path(agent: &str, stdout: &str, grok_dirs: &[PathBuf]) -> Option<PathBuf> {
    if agent == "grok" {
        let claimed = PathBuf::from(grok_image_paths(stdout).last()?);
        if !claimed.is_absolute() {
            return None;
        }
        // Read only what this run saved in its own session folder, whatever a reply claims.
        let real = claimed.canonicalize().ok()?;
        return grok_dirs
            .iter()
            .any(|dir| is_inside(dir, &real))
            .then_some(real);
    }
    let thread_id = codex_thread_id(stdout)?;
    let codex_home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join(".codex"));
    newest_image_in(&codex_home.join("generated_images").join(thread_id))
}

fn read_image(path: &Path) -> Option<Value> {
    let mime = image_mime(path)?;
    let size = std::fs::metadata(path).ok()?.len();
    if size == 0 || size > MAX_IMAGE_BYTES {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(json!({
        "mimeType": mime,
        "base64": crate::os_dialogs::encode_base64(&bytes),
    }))
}

fn generate_outcome(request_id: &str, description: &str, agent: &str) -> Value {
    if !probe_cli_exists(agent) {
        return json!({ "ok": false, "error": "unavailable", "agent": agent });
    }
    if !is_agent_signed_in(agent) {
        return json!({ "ok": false, "error": "signed-out", "agent": agent });
    }
    let cwd = std::env::temp_dir().join(format!(
        "orca-avatar-{}-{}",
        std::process::id(),
        request_id.replace(|c: char| !c.is_ascii_alphanumeric(), "")
    ));
    if std::fs::create_dir_all(&cwd).is_err() {
        return json!({ "ok": false, "error": "failed", "agent": agent });
    }
    let prompt = avatar_prompt(description);
    if agent == "grok" {
        let _ = std::fs::write(cwd.join(PROMPT_FILE), &prompt);
    }
    let exit = run_agent(agent, &prompt, &cwd, request_id);
    // The run is one-off: its images and Grok session must not pile up or show in history.
    let grok_dirs = if agent == "grok" { grok_session_dirs(&cwd) } else { Vec::new() };
    let mut cleanup: Vec<PathBuf> = Vec::new();
    let outcome = if is_cancelled(request_id) {
        json!({ "ok": false, "error": "canceled", "agent": agent })
    } else if exit.kind == "error" {
        json!({ "ok": false, "error": "failed", "agent": agent })
    } else if exit.kind == "timed-out" {
        json!({ "ok": false, "error": "timed-out", "agent": agent })
    } else if let Some(path) = image_path(agent, &exit.stdout, &grok_dirs) {
        if let Some(image) = read_image(&path) {
            json!({ "ok": true, "agent": agent, "image": image })
        } else {
            json!({ "ok": false, "error": "no-image", "agent": agent })
        }
    } else {
        let error_text = format!("{}\n{}", agent_error_text(&exit.stdout), exit.stderr);
        if exit.code != Some(0) {
            json!({ "ok": false, "error": classify_failure(&error_text), "agent": agent })
        } else if agent_reply_text(&exit.stdout).contains("REFUSED") {
            json!({ "ok": false, "error": "no-image", "agent": agent })
        } else {
            let failure = classify_failure(&error_text);
            let error = if failure == "failed" { "no-image" } else { failure };
            json!({ "ok": false, "error": error, "agent": agent })
        }
    };
    if agent == "grok" {
        cleanup.extend(grok_dirs);
    }
    for directory in std::iter::once(cwd).chain(cleanup) {
        let _ = std::fs::remove_dir_all(directory);
    }
    clear_cancelled(request_id);
    outcome
}

fn avatar_generate(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let (request_id, description, agent) = validate_generate_request(&params)?;
    if is_cancelled(request_id) {
        clear_cancelled(request_id);
        return Ok(json!({ "ok": false, "error": "canceled", "agent": agent }));
    }
    to_host_value(generate_outcome(request_id, description, agent))
}

fn avatar_cancel(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(id) = params
        .as_ref()
        .and_then(|v| v.get("requestId"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 128)
    {
        if let Ok(mut guard) = cancelled().lock() {
            guard.insert(id.to_string());
        }
    }
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("avatarGeneration.capability", avatar_capability),
    ("avatarGeneration.generate", avatar_generate),
    ("avatarGeneration.cancel", avatar_cancel),
];
