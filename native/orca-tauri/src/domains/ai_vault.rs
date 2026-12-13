use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tauri::Emitter;

const MAX_SCAN_DEPTH: usize = 5;
const MAX_PREVIEW_MESSAGES: usize = 6;
const MAX_TITLE_REQUESTS: usize = 64;
const MAX_SEARCH_LIMIT: usize = 100;

const DELETABLE_AGENTS: &[&str] = &[
    "copilot",
    "cursor",
    "devin",
    "openclaw",
    "droid",
    "pi",
    "omp",
    "claude",
    "codebuddy",
    "rovo",
    "grok",
    "cline",
];

fn search_generation() -> &'static AtomicU64 {
    static GEN: AtomicU64 = AtomicU64::new(1);
    &GEN
}

fn scan_progress_store() -> &'static Mutex<HashMap<String, Value>> {
    static STORE: OnceLock<Mutex<HashMap<String, Value>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn active_list_tokens() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    static TOKENS: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
    TOKENS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn format_epoch_ms_iso_like(ms: u64) -> String {
    // Simple UTC ISO-8601 formatter without chrono crate dependencies.
    let secs = (ms / 1000) as i64;
    let millis = ms % 1000;
    let days = secs.div_euclid(86_400);
    let rem_secs = secs.rem_euclid(86_400);
    let hour = rem_secs / 3600;
    let min = (rem_secs % 3600) / 60;
    let sec = rem_secs % 60;

    // Howard Hinnant's civil-from-days algorithm
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}.{millis:03}Z")
}

fn agent_scan_roots(home: &Path) -> Vec<(&'static str, PathBuf)> {
    let mut roots = vec![
        ("claude", home.join(".claude").join("projects")),
        ("codex", home.join(".codex").join("sessions")),
        ("grok", home.join(".grok").join("sessions")),
        ("omp", home.join(".omp").join("sessions")),
        ("pi", home.join(".pi").join("agent").join("sessions")),
        ("copilot", home.join(".copilot").join("session-state")),
    ];
    if let Ok(codex_home) = std::env::var("CODEX_HOME") {
        let p = PathBuf::from(codex_home).join("sessions");
        if !roots.iter().any(|(a, existing)| *a == "codex" && *existing == p) {
            roots.push(("codex", p));
        }
    }
    roots
}

fn collect_jsonl_files(root: &Path, depth: usize, out: &mut Vec<PathBuf>, cancel: &AtomicBool) {
    if cancel.load(Ordering::Relaxed) || depth == 0 || !root.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        let path = entry.path();
        if path.is_dir() {
            let is_subagent = path
                .file_name()
                .map(|n| n == "subagents")
                .unwrap_or(false);
            if !is_subagent {
                collect_jsonl_files(&path, depth - 1, out, cancel);
            }
        } else if path.is_file()
            && path.extension().and_then(|s| s.to_str()) == Some("jsonl")
        {
            out.push(path);
        }
    }
}

fn extract_text_from_content(val: Option<&Value>) -> String {
    match val {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|item| {
                let t = item.get("type").and_then(Value::as_str).unwrap_or("");
                if t == "text" || t == "input_text" || t == "output_text" {
                    item.get("text")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

struct ParsedTranscript {
    session_id: String,
    title: String,
    title_kind: &'static str,
    cwd: Option<String>,
    branch: Option<String>,
    model: Option<String>,
    first_user_prompt: Option<String>,
    last_user_prompt: Option<String>,
    preview_messages: Vec<Value>,
    message_count: usize,
    all_text_lower: String,
    modified_ms: u64,
}

fn parse_jsonl_transcript(agent: &str, path: &Path) -> Option<ParsedTranscript> {
    let meta = fs::metadata(path).ok()?;
    let modified_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);

    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);

    let mut session_id = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let mut custom_title: Option<String> = None;
    let mut cwd: Option<String> = None;
    let mut branch: Option<String> = None;
    let mut model: Option<String> = None;
    let mut first_user: Option<String> = None;
    let mut last_user: Option<String> = None;
    let mut preview: Vec<Value> = Vec::new();
    let mut message_count = 0usize;
    let mut text_corpus = String::new();

    for line in reader.lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let Some(obj) = val.as_object() else {
            continue;
        };
        if let Some(sid) = obj.get("sessionId").and_then(Value::as_str) {
            if !sid.trim().is_empty() {
                session_id = sid.trim().to_string();
            }
        }
        if cwd.is_none() {
            cwd = obj
                .get("cwd")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }
        if branch.is_none() {
            branch = obj
                .get("gitBranch")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }

        let rtype = obj.get("type").and_then(Value::as_str).unwrap_or("");
        if rtype == "custom-title" || rtype == "summary" {
            if let Some(t) = obj
                .get("customTitle")
                .or_else(|| obj.get("summary"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                custom_title = Some(t.to_string());
            }
            continue;
        }

        if rtype == "session_meta" {
            if let Some(payload) = obj.get("payload") {
                if let Some(id) = payload.get("id").and_then(Value::as_str) {
                    session_id = id.to_string();
                }
                if cwd.is_none() {
                    cwd = payload
                        .get("cwd")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
            }
            continue;
        }

        let (role, text, msg_model) = if rtype == "user" || rtype == "assistant" {
            let msg = obj.get("message").unwrap_or(&val);
            let r = msg.get("role").and_then(Value::as_str).unwrap_or(rtype);
            let m = msg
                .get("model")
                .and_then(Value::as_str)
                .map(str::to_string);
            (r, extract_text_from_content(msg.get("content")), m)
        } else if rtype == "response_item" {
            let Some(payload) = obj.get("payload") else {
                continue;
            };
            if payload.get("type").and_then(Value::as_str) != Some("message") {
                continue;
            }
            let r = payload
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("assistant");
            (r, extract_text_from_content(payload.get("content")), None)
        } else {
            continue;
        };

        if model.is_none() {
            model = msg_model;
        }
        if text.is_empty() {
            continue;
        }
        message_count += 1;
        if text_corpus.len() < 8192 {
            text_corpus.push(' ');
            text_corpus.push_str(&text.to_lowercase());
        }
        if role == "user" {
            if first_user.is_none() {
                first_user = Some(text.clone());
            }
            last_user = Some(text.clone());
        }
        let norm_role = match role {
            "user" | "assistant" | "system" | "tool" => role,
            _ => "unknown",
        };
        let snippet: String = text.chars().take(240).collect();
        if preview.len() >= MAX_PREVIEW_MESSAGES {
            preview.remove(0);
        }
        preview.push(json!({
            "role": norm_role,
            "text": snippet,
            "timestamp": Value::Null,
        }));
    }

    let _ = agent;
    let (title, title_kind) = if let Some(t) = custom_title {
        (t, "named")
    } else if let Some(ref first) = first_user {
        let first_line = first.lines().next().unwrap_or(first).trim();
        let short: String = first_line.chars().take(100).collect();
        (short, "fallback")
    } else {
        (session_id.clone(), "fallback")
    };

    Some(ParsedTranscript {
        session_id,
        title,
        title_kind,
        cwd,
        branch,
        model,
        first_user_prompt: first_user,
        last_user_prompt: last_user,
        preview_messages: preview,
        message_count,
        all_text_lower: text_corpus,
        modified_ms,
    })
}

fn resume_command_for(agent: &str, session_id: &str) -> String {
    match agent {
        "claude" => format!("claude --resume {session_id}"),
        "codex" => format!("codex resume {session_id}"),
        "copilot" => format!("gh copilot --resume {session_id}"),
        _ => format!("{agent} --resume {session_id}"),
    }
}

fn transcript_to_session_json(agent: &str, path: &Path, parsed: &ParsedTranscript) -> Value {
    let modified_iso = format_epoch_ms_iso_like(parsed.modified_ms);
    let mut row = json!({
        "accountHome": Value::Null,
        "id": format!("{agent}:{}", parsed.session_id),
        "executionHostId": "local",
        "agent": agent,
        "sessionId": parsed.session_id,
        "title": parsed.title,
        "cwd": parsed.cwd,
        "branch": parsed.branch,
        "model": parsed.model,
        "filePath": path.to_string_lossy().to_string(),
        "codexHome": Value::Null,
        "createdAt": modified_iso,
        "updatedAt": modified_iso,
        "modifiedAt": modified_iso,
        "messageCount": parsed.message_count,
        "totalTokens": 0,
        "previewMessages": parsed.preview_messages,
        "lastUserPrompt": parsed.last_user_prompt,
        "queuedMessageCount": 0,
        "subagentTranscriptCount": 0,
        "resumeCommand": resume_command_for(agent, &parsed.session_id),
        "subagent": Value::Null,
    });
    if agent == "claude" || agent == "codex" {
        row.as_object_mut()
            .unwrap()
            .insert("titleKind".to_string(), json!(parsed.title_kind));
    }
    row
}

fn scope_matches(cwd: Option<&str>, scope_paths: &[String]) -> bool {
    if scope_paths.is_empty() {
        return true;
    }
    let Some(c) = cwd else {
        return false;
    };
    scope_paths
        .iter()
        .any(|scope| c == scope || c.starts_with(&format!("{scope}/")) || c.starts_with(&format!("{scope}\\")))
}

fn validate_search_request(request: &Value) -> Result<(), String> {
    let has_within = request.get("within").map(|v| !v.is_null()).unwrap_or(false);
    let has_scope_paths = request
        .get("filters")
        .and_then(|f| f.get("scopePaths"))
        .and_then(Value::as_array)
        .map(|a| !a.is_empty())
        .unwrap_or(false);
    if has_within && has_scope_paths {
        return Err(
            "A search carries either a scope identity or explicit scope paths, not both".to_string(),
        );
    }
    Ok(())
}

fn ai_vault_search_sessions(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let started = Instant::now();
    let params_val = params.unwrap_or_else(|| json!({}));
    let request = params_val.get("request").unwrap_or(&params_val);
    validate_search_request(request)?;

    let query = request
        .get("query")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let limit = request
        .get("limit")
        .and_then(Value::as_u64)
        .map(|n| (n as usize).clamp(1, MAX_SEARCH_LIMIT))
        .unwrap_or(20);
    let filter_agents: Option<HashSet<String>> = request
        .get("filters")
        .and_then(|f| f.get("agents"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        });
    let scope_paths: Vec<String> = request
        .get("filters")
        .and_then(|f| f.get("scopePaths"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let mut hits_scored: Vec<(u64, f64, Value)> = Vec::new();
    if let Some(home) = home_dir() {
        let cancel = AtomicBool::new(false);
        for (agent, root) in agent_scan_roots(&home) {
            if let Some(ref allowed) = filter_agents {
                if !allowed.contains(agent) {
                    continue;
                }
            }
            let mut files = Vec::new();
            collect_jsonl_files(&root, MAX_SCAN_DEPTH, &mut files, &cancel);
            for file in files {
                let Some(parsed) = parse_jsonl_transcript(agent, &file) else {
                    continue;
                };
                if !scope_matches(parsed.cwd.as_deref(), &scope_paths) {
                    continue;
                }
                if !query.is_empty() {
                    let in_title = parsed.title.to_lowercase().contains(&query);
                    let in_cwd = parsed
                        .cwd
                        .as_deref()
                        .map(|c| c.to_lowercase().contains(&query))
                        .unwrap_or(false);
                    let in_body = parsed.all_text_lower.contains(&query);
                    if !in_title && !in_cwd && !in_body {
                        continue;
                    }
                    let score = if in_title {
                        3.0
                    } else if in_cwd {
                        2.0
                    } else {
                        1.0
                    };
                    let snippet = parsed
                        .first_user_prompt
                        .clone()
                        .unwrap_or_else(|| parsed.title.clone());
                    let updated_iso = format_epoch_ms_iso_like(parsed.modified_ms);
                    hits_scored.push((
                        parsed.modified_ms,
                        score,
                        json!({
                            "accountHome": Value::Null,
                            "agent": agent,
                            "executionHostId": "local",
                            "sessionId": parsed.session_id,
                            "title": parsed.title,
                            "cwd": parsed.cwd,
                            "branch": parsed.branch,
                            "updatedAt": updated_iso,
                            "messageCount": parsed.message_count,
                            "score": score,
                            "source": {
                                "presence": "present",
                                "filePath": file.to_string_lossy().to_string(),
                            },
                            "evidence": {
                                "snippet": snippet.chars().take(200).collect::<String>(),
                                "role": "user",
                                "timestamp": updated_iso,
                            },
                            "resumeCommand": resume_command_for(agent, &parsed.session_id),
                        }),
                    ));
                }
            }
        }
    }

    hits_scored.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.0.cmp(&a.0))
    });
    let has_more = hits_scored.len() > limit;
    let hits: Vec<Value> = hits_scored.into_iter().take(limit).map(|(_, _, v)| v).collect();
    let gen = search_generation().load(Ordering::Relaxed);

    Ok(json!({
        "kind": "results",
        "hits": hits,
        "page": { "cursor": Value::Null, "hasMore": has_more },
        "generation": gen,
        "truncated": {
            "candidates": has_more,
            "snippets": 0,
            "query": false,
            "freshness": false,
        },
        "durationMs": started.elapsed().as_millis() as u64,
    }))
}

fn ai_vault_search_status(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let settings = storage::read_optional_profile_state_domain(ctx.app, "settings")?;
    let enabled = settings
        .as_ref()
        .and_then(|s| s.get("aiVaultSearchEnabled"))
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let gen = search_generation().load(Ordering::Relaxed);
    Ok(json!({
        "supportedAgents": ["claude", "codex", "grok", "omp", "pi", "copilot"],
        "enabled": enabled,
        "phase": if enabled { "current" } else { "idle" },
        "filesIndexed": 0,
        "filesDue": 0,
        "filesFailed": 0,
        "messagesIndexed": 0,
        "degradedRoots": [],
        "lastReconcileAt": Value::Null,
        "lastSweepCompletedAt": Value::Null,
        "sessionsByAgent": {},
        "generation": gen,
    }))
}

fn ai_vault_set_search_enabled(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let host_id = params
        .as_ref()
        .and_then(|p| p.get("executionHostId"))
        .and_then(Value::as_str)
        .unwrap_or("local");
    if host_id == "local" {
        return Err(
            "Local Agent Session History indexing is changed through Settings, not this channel."
                .to_string(),
        );
    }
    if host_id.starts_with("ssh:") {
        return Err("unsupported".to_string());
    }
    Err("host-too-old".to_string())
}

fn ai_vault_clear_search_index(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    search_generation().fetch_add(1, Ordering::Relaxed);
    Ok(Value::Null)
}

fn ai_vault_list_sessions(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let request_token = args
        .get("requestToken")
        .and_then(Value::as_str)
        .map(str::to_string);
    let scan_id = format!("scan-{}", now_epoch_ms());
    let cancel_flag = Arc::new(AtomicBool::new(false));
    if let Some(ref token) = request_token {
        if let Ok(mut map) = active_list_tokens().lock() {
            if let Some(prev) = map.insert(token.clone(), cancel_flag.clone()) {
                prev.store(true, Ordering::Relaxed);
            }
        }
    }

    let limit = if args
        .get("unlimited")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        usize::MAX
    } else {
        args.get("limit")
            .and_then(Value::as_u64)
            .map(|n| n.max(1) as usize)
            .unwrap_or(200)
    };
    let scope_paths: Vec<String> = args
        .get("scopePaths")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let mut sessions_scored: Vec<(u64, Value)> = Vec::new();
    let started_at = now_epoch_ms();

    if let Some(home) = home_dir() {
        for (agent, root) in agent_scan_roots(&home) {
            if cancel_flag.load(Ordering::Relaxed) {
                break;
            }
            let mut files = Vec::new();
            collect_jsonl_files(&root, MAX_SCAN_DEPTH, &mut files, &cancel_flag);
            for file in files {
                if cancel_flag.load(Ordering::Relaxed) {
                    break;
                }
                let Some(parsed) = parse_jsonl_transcript(agent, &file) else {
                    continue;
                };
                if !scope_paths.is_empty() && !scope_matches(parsed.cwd.as_deref(), &scope_paths) {
                    continue;
                }
                let row = transcript_to_session_json(agent, &file, &parsed);
                sessions_scored.push((parsed.modified_ms, row));
            }
        }
    }

    if let Some(ref token) = request_token {
        if let Ok(mut map) = active_list_tokens().lock() {
            if map
                .get(token)
                .map(|c| Arc::ptr_eq(c, &cancel_flag))
                .unwrap_or(false)
            {
                map.remove(token);
            }
        }
    }

    if cancel_flag.load(Ordering::Relaxed) {
        return Ok(json!({
            "scanId": scan_id,
            "sessions": [],
            "issues": [],
            "scannedAt": format_epoch_ms_iso_like(now_epoch_ms()),
            "cancelled": true,
        }));
    }

    sessions_scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    let total = sessions_scored.len();
    let sessions: Vec<Value> = sessions_scored
        .into_iter()
        .take(limit)
        .map(|(_, v)| v)
        .collect();

    let settled_at = now_epoch_ms();
    let progress = json!({
        "scanId": scan_id,
        "stage": "finished",
        "agents": [],
        "read": { "done": total, "total": total },
        "startedAt": started_at,
        "settledAt": settled_at,
    });
    if let Ok(mut store) = scan_progress_store().lock() {
        store.insert(scan_id.clone(), progress.clone());
    }
    let _ = ctx.window.emit(
        "host:aiVault:scanProgress",
        json!({ "scanKey": scan_id, "progress": progress }),
    );

    Ok(json!({
        "scanId": scan_id,
        "fingerprint": format!("fp-{total}-{settled_at}"),
        "sessions": sessions,
        "issues": [],
        "scannedAt": format_epoch_ms_iso_like(settled_at),
    }))
}

fn ai_vault_resolve_session_titles(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("aiVault.resolveSessionTitles requires args")?;
    let requests = args
        .get("requests")
        .and_then(Value::as_array)
        .ok_or("requests array is required")?;

    let mut titles = Vec::new();
    for req in requests.iter().take(MAX_TITLE_REQUESTS) {
        let Some(agent) = req.get("agent").and_then(Value::as_str) else {
            continue;
        };
        if agent != "claude" && agent != "codex" {
            continue;
        }
        let Some(session_id) = req.get("sessionId").and_then(Value::as_str) else {
            continue;
        };
        if let Some(tp) = req.get("transcriptPath").and_then(Value::as_str) {
            if let Some(parsed) = parse_jsonl_transcript(agent, Path::new(tp)) {
                titles.push(json!({
                    "agent": agent,
                    "sessionId": session_id,
                    "title": parsed.title,
                    "kind": parsed.title_kind,
                }));
            }
        }
    }
    Ok(json!({ "titles": titles }))
}

fn ai_vault_cancel_list_sessions(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let token = params
        .as_ref()
        .and_then(|p| p.get("requestToken"))
        .and_then(Value::as_str);
    if let Some(t) = token {
        if let Ok(mut map) = active_list_tokens().lock() {
            if let Some(flag) = map.remove(t) {
                flag.store(true, Ordering::Relaxed);
            }
        }
    }
    Ok(Value::Null)
}

fn is_managed_codex_home(codex_home: &str) -> bool {
    let segments: Vec<&str> = codex_home
        .split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .collect();
    let n = segments.len();
    (n >= 2 && segments[n - 2] == "codex-runtime-home" && segments[n - 1] == "home")
        || (n >= 3 && segments[n - 3] == "codex-accounts" && segments[n - 1] == "home")
}

fn ai_vault_prepare_session_resume(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let codex_home = args.get("codexHome").and_then(Value::as_str);
    let use_real = codex_home.map(is_managed_codex_home).unwrap_or(false);
    Ok(json!({ "useRealCodexHome": use_real }))
}

fn ai_vault_prepare_session_handoff(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let file_path = params
        .as_ref()
        .and_then(|p| p.get("filePath"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let host_id = params
        .as_ref()
        .and_then(|p| p.get("executionHostId"))
        .and_then(Value::as_str);
    if host_id.map(|h| h != "local").unwrap_or(false) {
        return Ok(json!({}));
    }
    let Some(home) = home_dir() else {
        return Ok(json!({}));
    };
    // Handoff only echoes a transcript path the renderer already owns; still ensure it stays under
    // a known agent root so the field cannot be turned into an arbitrary-file existence oracle.
    if !file_path.contains('#') {
        if let Ok(canonical) = validate_read_target("claude", file_path, host_id, &home) {
            return Ok(json!({ "transcriptPath": canonical.to_string_lossy() }));
        }
    }
    Ok(json!({}))
}

fn ai_vault_list_subagent_sessions(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("aiVault.listSubagentSessions requires args")?;
    let agent = args
        .get("agent")
        .and_then(Value::as_str)
        .ok_or("agent is required")?;
    let parent_file_path = args
        .get("parentFilePath")
        .and_then(Value::as_str)
        .ok_or("parentFilePath is required")?;
    let host_id = args.get("executionHostId").and_then(Value::as_str);

    if host_id.map(|h| h != "local").unwrap_or(false) {
        return Ok(json!({ "sessions": [], "issues": [] }));
    }

    let Some(home) = home_dir() else {
        return Ok(json!({ "sessions": [], "issues": [] }));
    };
    let Ok(canonical_parent) =
        validate_read_target(agent, parent_file_path, host_id, &home)
    else {
        return Ok(json!({ "sessions": [], "issues": [] }));
    };
    let mut sessions = Vec::new();
    let parent = canonical_parent.as_path();
    if let (Some(dir), Some(stem)) = (parent.parent(), parent.file_stem()) {
        let subagents_dir = dir.join(stem).join("subagents");
        if subagents_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&subagents_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                        if let Some(parsed) = parse_jsonl_transcript(agent, &p) {
                            sessions.push(transcript_to_session_json(agent, &p, &parsed));
                        }
                    }
                }
            }
        }
    }
    Ok(json!({ "sessions": sessions, "issues": [] }))
}

fn ai_vault_get_first_user_prompt(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("aiVault.getFirstUserPrompt requires args")?;
    let agent = args
        .get("agent")
        .and_then(Value::as_str)
        .ok_or("agent is required")?;
    let file_path = args
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or("filePath is required")?;
    let host_id = args.get("executionHostId").and_then(Value::as_str);
    if host_id.map(|h| h != "local").unwrap_or(false) || file_path.contains('#') {
        return Ok(json!({ "prompt": Value::Null }));
    }
    let Some(home) = home_dir() else {
        return Ok(json!({ "prompt": Value::Null }));
    };
    let Ok(canonical) = validate_read_target(agent, file_path, host_id, &home) else {
        return Ok(json!({ "prompt": Value::Null }));
    };
    let prompt = parse_jsonl_transcript(agent, &canonical).and_then(|p| p.first_user_prompt);
    Ok(json!({ "prompt": prompt }))
}

fn known_session_roots_for_agent(agent: &str, home: &Path) -> Vec<PathBuf> {
    match agent {
        "claude" => vec![home.join(".claude")],
        "codex" => vec![home.join(".codex")],
        "grok" => vec![home.join(".grok")],
        "omp" => vec![home.join(".omp")],
        "pi" => vec![home.join(".pi")],
        "copilot" => vec![home.join(".copilot")],
        "cursor" => vec![home.join(".cursor")],
        "devin" => vec![home.join(".devin")],
        "openclaw" => vec![home.join(".openclaw")],
        "droid" => vec![home.join(".droid")],
        "codebuddy" => vec![home.join(".codebuddy")],
        "rovo" => vec![home.join(".rovodev")],
        "cline" => vec![home.join(".cline")],
        _ => vec![],
    }
}

fn validate_delete_target(
    agent: &str,
    file_path: &str,
    host_id: Option<&str>,
    home: &Path,
) -> Result<PathBuf, &'static str> {
    if host_id.map(|h| h != "local").unwrap_or(false) {
        return Err("non-local-host");
    }
    if !DELETABLE_AGENTS.contains(&agent) {
        return Err("unsupported-agent");
    }
    if file_path.trim().is_empty() {
        return Err("invalid-path");
    }
    if file_path.contains('#') {
        return Err("synthetic-path");
    }
    let pb = PathBuf::from(file_path);
    let canonical = fs::canonicalize(&pb).map_err(|_| "invalid-path")?;
    let roots: Vec<PathBuf> = known_session_roots_for_agent(agent, home)
        .into_iter()
        .filter_map(|r| fs::canonicalize(r).ok())
        .collect();
    if roots.is_empty() || !roots.iter().any(|r| canonical.starts_with(r)) {
        return Err("path-outside-known-roots");
    }
    if canonical.is_dir() {
        return Err("unexpected-target-kind");
    }
    if !canonical.is_file() {
        return Err("unexpected-target-kind");
    }
    Ok(canonical)
}

/// Read-only counterpart of [`validate_delete_target`]: transcript reads are limited to the same
/// known agent session roots so a renderer-supplied path cannot probe arbitrary files.
fn validate_read_target(
    agent: &str,
    file_path: &str,
    host_id: Option<&str>,
    home: &Path,
) -> Result<PathBuf, &'static str> {
    if host_id.map(|h| h != "local").unwrap_or(false) {
        return Err("non-local-host");
    }
    if file_path.trim().is_empty() || file_path.contains('#') {
        return Err("invalid-path");
    }
    let pb = PathBuf::from(file_path);
    let canonical = fs::canonicalize(&pb).map_err(|_| "invalid-path")?;
    let roots: Vec<PathBuf> = known_session_roots_for_agent(agent, home)
        .into_iter()
        .filter_map(|r| fs::canonicalize(r).ok())
        .collect();
    if roots.is_empty() || !roots.iter().any(|r| canonical.starts_with(r)) {
        return Err("path-outside-known-roots");
    }
    if !canonical.is_file() {
        return Err("unexpected-target-kind");
    }
    Ok(canonical)
}

fn move_file_to_trash_or_delete(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = home_dir() {
            let trash = home.join(".Trash");
            if trash.is_dir() {
                let fname = path
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| "session.jsonl".to_string());
                let mut dest = trash.join(&fname);
                if dest.exists() {
                    dest = trash.join(format!("{}-{fname}", now_epoch_ms()));
                }
                if fs::rename(path, &dest).is_ok() {
                    return Ok(());
                }
            }
        }
    }
    fs::remove_file(path).map_err(|e| format!("delete session transcript: {e}"))
}

fn ai_vault_delete_session(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("aiVault.deleteSession requires args")?;
    let agent = args
        .get("agent")
        .and_then(Value::as_str)
        .ok_or("agent is required")?;
    let file_path = args
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or("filePath is required")?;
    let host_id = args.get("executionHostId").and_then(Value::as_str);

    let Some(home) = home_dir() else {
        return Ok(json!({
            "outcome": "failed",
            "agent": agent,
            "error": "Could not locate user home directory",
        }));
    };

    match validate_delete_target(agent, file_path, host_id, &home) {
        Ok(canonical) => match move_file_to_trash_or_delete(&canonical) {
            Ok(()) => Ok(json!({ "outcome": "deleted" })),
            Err(error) => Ok(json!({ "outcome": "failed", "agent": agent, "error": error })),
        },
        Err(reason) => Ok(json!({
            "outcome": "rejected",
            "agent": agent,
            "reason": reason,
        })),
    }
}

fn ai_vault_get_scan_progress(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let scan_key = params
        .as_ref()
        .and_then(|p| p.get("scanKey").and_then(Value::as_str).or_else(|| p.as_str()));
    let Some(key) = scan_key else {
        return Ok(Value::Null);
    };
    let entry = scan_progress_store()
        .lock()
        .ok()
        .and_then(|map| map.get(key).cloned());
    Ok(entry.unwrap_or(Value::Null))
}

pub const ROUTES: Routes = &[
    ("aiVault.searchSessions", ai_vault_search_sessions),
    ("aiVault.searchStatus", ai_vault_search_status),
    ("aiVault.setSearchEnabled", ai_vault_set_search_enabled),
    ("aiVault.clearSearchIndex", ai_vault_clear_search_index),
    ("aiVault.listSessions", ai_vault_list_sessions),
    (
        "aiVault.resolveSessionTitles",
        ai_vault_resolve_session_titles,
    ),
    ("aiVault.cancelListSessions", ai_vault_cancel_list_sessions),
    (
        "aiVault.prepareSessionResume",
        ai_vault_prepare_session_resume,
    ),
    (
        "aiVault.prepareSessionHandoff",
        ai_vault_prepare_session_handoff,
    ),
    (
        "aiVault.listSubagentSessions",
        ai_vault_list_subagent_sessions,
    ),
    ("aiVault.getFirstUserPrompt", ai_vault_get_first_user_prompt),
    ("aiVault.deleteSession", ai_vault_delete_session),
    ("aiVault.getScanProgress", ai_vault_get_scan_progress),
];

#[cfg(test)]
mod tests {
    use super::{
        parse_jsonl_transcript, validate_delete_target, validate_read_target,
        validate_search_request,
    };
    use serde_json::json;
    use std::fs;

    #[test]
    fn rejects_conflicting_search_scope_and_within() {
        let req = json!({
            "query": "hello",
            "within": { "kind": "workspace", "id": "ws1" },
            "filters": { "scopePaths": ["/tmp/repo"] }
        });
        assert!(validate_search_request(&req).is_err());
    }

    #[test]
    fn enforces_delete_session_security_boundaries() {
        let tmp_home = std::env::temp_dir().join(format!("orca-aivault-sec-{}", std::process::id()));
        let claude_proj = tmp_home.join(".claude").join("projects").join("p1");
        fs::create_dir_all(&claude_proj).unwrap();
        let sess_file = claude_proj.join("s1.jsonl");
        fs::write(&sess_file, "{}\n").unwrap();

        let outside_file = tmp_home.join("outside.jsonl");
        fs::write(&outside_file, "{}\n").unwrap();

        assert_eq!(
            validate_delete_target("claude", &sess_file.to_string_lossy(), Some("ssh:1"), &tmp_home),
            Err("non-local-host")
        );
        assert_eq!(
            validate_delete_target("kimi", &sess_file.to_string_lossy(), Some("local"), &tmp_home),
            Err("unsupported-agent")
        );
        assert_eq!(
            validate_delete_target("claude", "/tmp/db.sqlite#sess1", Some("local"), &tmp_home),
            Err("synthetic-path")
        );
        assert_eq!(
            validate_delete_target("claude", &outside_file.to_string_lossy(), Some("local"), &tmp_home),
            Err("path-outside-known-roots")
        );
        assert!(validate_delete_target(
            "claude",
            &sess_file.to_string_lossy(),
            Some("local"),
            &tmp_home
        )
        .is_ok());

        // Read paths share the same root boundary.
        assert!(validate_read_target(
            "claude",
            &sess_file.to_string_lossy(),
            Some("local"),
            &tmp_home
        )
        .is_ok());
        assert_eq!(
            validate_read_target("claude", &outside_file.to_string_lossy(), Some("local"), &tmp_home),
            Err("path-outside-known-roots")
        );
        assert_eq!(
            validate_read_target("claude", "/nonexistent/x.jsonl", Some("local"), &tmp_home),
            Err("invalid-path")
        );

        let parsed = parse_jsonl_transcript("claude", &sess_file).unwrap();
        assert_eq!(parsed.session_id, "s1");

        let _ = fs::remove_dir_all(&tmp_home);
    }
}
