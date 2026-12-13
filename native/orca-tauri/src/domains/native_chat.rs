use super::api::{Ctx, Routes};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};
use tauri::Emitter;

const DEFAULT_READ_WINDOW: usize = 120;

fn naming_failures() -> &'static Mutex<HashMap<String, String>> {
    static FAILURES: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    FAILURES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn live_subscriptions() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    static SUBS: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
    SUBS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

fn find_file_recursive_by_session_id(
    root: &Path,
    session_id: &str,
    depth: usize,
) -> Option<PathBuf> {
    if depth == 0 || !root.is_dir() {
        return None;
    }
    let entries = fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if path.is_file() {
            if name_str == format!("{session_id}.jsonl")
                || name_str == format!("{session_id}.json")
                || name_str.ends_with(&format!("-{session_id}.jsonl"))
            {
                return Some(path);
            }
        } else if path.is_dir() {
            if let Some(found) = find_file_recursive_by_session_id(&path, session_id, depth - 1) {
                return Some(found);
            }
        }
    }
    None
}

fn resolve_transcript_file(
    agent: &str,
    session_id: &str,
    explicit_path: Option<&str>,
) -> Option<PathBuf> {
    if let Some(p) = explicit_path.map(str::trim).filter(|s| !s.is_empty()) {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return Some(pb);
        }
    }
    let home = home_dir()?;
    let mut candidate_roots = Vec::new();
    match agent {
        "claude" => {
            candidate_roots.push(home.join(".claude").join("projects"));
        }
        "codex" => {
            if let Ok(codex_home) = std::env::var("CODEX_HOME") {
                candidate_roots.push(PathBuf::from(codex_home).join("sessions"));
            }
            candidate_roots.push(home.join(".codex").join("sessions"));
        }
        "grok" => {
            candidate_roots.push(home.join(".grok").join("sessions"));
        }
        "omp" => {
            candidate_roots.push(home.join(".omp").join("sessions"));
        }
        _ => {
            candidate_roots.push(home.join(".claude").join("projects"));
            candidate_roots.push(home.join(".codex").join("sessions"));
        }
    }
    for root in candidate_roots {
        if let Some(found) = find_file_recursive_by_session_id(&root, session_id, 5) {
            return Some(found);
        }
    }
    None
}

fn parse_timestamp_ms(val: Option<&Value>) -> Option<u64> {
    match val {
        Some(Value::Number(n)) => n.as_u64(),
        Some(Value::String(s)) => {
            // Handle numeric strings cleanly; ISO strings yield None rather than guessing calendar math.
            s.trim().parse::<u64>().ok()
        }
        _ => None,
    }
}

fn extract_blocks_from_value(content: Option<&Value>) -> Vec<Value> {
    let mut blocks = Vec::new();
    match content {
        Some(Value::String(text)) => {
            if !text.is_empty() {
                blocks.push(json!({ "type": "text", "text": text }));
            }
        }
        Some(Value::Array(items)) => {
            for item in items {
                let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
                match kind {
                    "text" | "input_text" | "output_text" => {
                        if let Some(text) = item.get("text").and_then(Value::as_str) {
                            if !text.is_empty() {
                                blocks.push(json!({ "type": "text", "text": text }));
                            }
                        }
                    }
                    "thinking" | "reasoning" => {
                        let text = item
                            .get("thinking")
                            .or_else(|| item.get("text"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        if !text.is_empty() {
                            blocks.push(json!({ "type": "text", "text": text }));
                        }
                    }
                    "tool_use" => {
                        let name = item.get("name").and_then(Value::as_str).unwrap_or("tool");
                        let input = item.get("input").cloned().unwrap_or(json!({}));
                        let mut block = json!({
                            "type": "tool-call",
                            "name": name,
                            "input": input,
                        });
                        if let Some(id) = item.get("id").and_then(Value::as_str) {
                            block
                                .as_object_mut()
                                .unwrap()
                                .insert("callId".to_string(), Value::String(id.to_string()));
                        }
                        blocks.push(block);
                    }
                    "tool_result" => {
                        let output = item
                            .get("content")
                            .cloned()
                            .unwrap_or(Value::String(String::new()));
                        let is_error = item
                            .get("is_error")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let mut block = json!({
                            "type": "tool-result",
                            "output": output,
                            "isError": is_error,
                        });
                        if let Some(id) = item.get("tool_use_id").and_then(Value::as_str) {
                            block
                                .as_object_mut()
                                .unwrap()
                                .insert("callId".to_string(), Value::String(id.to_string()));
                        }
                        blocks.push(block);
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    blocks
}

fn decode_jsonl_record(line: &str, idx: usize) -> Option<Value> {
    let record: Value = serde_json::from_str(line).ok()?;
    let obj = record.as_object()?;
    let record_type = obj.get("type").and_then(Value::as_str).unwrap_or("");

    let id = obj
        .get("uuid")
        .or_else(|| obj.get("id"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| format!("row-{idx}"));
    let ts = parse_timestamp_ms(obj.get("timestamp"));

    // Claude / OMP user & assistant messages
    if record_type == "user" || record_type == "assistant" {
        let msg = obj.get("message").unwrap_or(&record);
        let role = msg
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or(record_type);
        let norm_role = match role {
            "user" | "assistant" | "system" | "tool" | "reasoning" => role,
            _ => "assistant",
        };
        let blocks = extract_blocks_from_value(msg.get("content"));
        if blocks.is_empty() {
            return None;
        }
        let mut out = json!({
            "id": id,
            "role": norm_role,
            "blocks": blocks,
            "timestamp": ts,
            "source": "transcript",
            "transcriptOffset": idx,
            "transcriptOrder": idx,
        });
        if let Some(model) = msg.get("model").and_then(Value::as_str) {
            out.as_object_mut()
                .unwrap()
                .insert("model".to_string(), Value::String(model.to_string()));
        }
        return Some(out);
    }

    // Codex response_item / event_msg fallback
    if record_type == "response_item" {
        if let Some(payload) = obj.get("payload") {
            let ptype = payload.get("type").and_then(Value::as_str).unwrap_or("");
            if ptype == "message" {
                let role = payload
                    .get("role")
                    .and_then(Value::as_str)
                    .unwrap_or("assistant");
                let norm_role = match role {
                    "user" | "assistant" | "system" => role,
                    _ => "assistant",
                };
                let blocks = extract_blocks_from_value(payload.get("content"));
                if blocks.is_empty() {
                    return None;
                }
                return Some(json!({
                    "id": id,
                    "role": norm_role,
                    "blocks": blocks,
                    "timestamp": ts,
                    "source": "transcript",
                    "transcriptOffset": idx,
                    "transcriptOrder": idx,
                }));
            }
        }
    }

    None
}

fn read_transcript_window(
    path: &Path,
    limit: usize,
    before_offset: Option<usize>,
) -> Result<(Vec<Value>, bool, Option<usize>), String> {
    let file = File::open(path).map_err(|e| format!("open transcript: {e}"))?;
    let reader = BufReader::new(file);
    let mut parsed: Vec<(usize, Value)> = Vec::new();
    for (idx, line_res) in reader.lines().enumerate() {
        let Ok(line) = line_res else {
            continue;
        };
        if let Some(before) = before_offset {
            if idx >= before {
                break;
            }
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(msg) = decode_jsonl_record(trimmed, idx) {
            parsed.push((idx, msg));
        }
    }

    let has_more = parsed.len() > limit;
    let start = parsed.len().saturating_sub(limit);
    let slice = &parsed[start..];
    let first_offset = slice.first().map(|(offset, _)| *offset);
    let messages: Vec<Value> = slice.iter().map(|(_, msg)| msg.clone()).collect();
    Ok((messages, has_more, first_offset))
}

fn native_chat_read_session(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("nativeChat.readSession requires args")?;
    let agent = args
        .get("agent")
        .and_then(Value::as_str)
        .ok_or("agent is required")?;
    let session_id = args
        .get("sessionId")
        .and_then(Value::as_str)
        .ok_or("sessionId is required")?;
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map(|n| n.max(1) as usize)
        .unwrap_or(DEFAULT_READ_WINDOW);
    let transcript_path = args.get("transcriptPath").and_then(Value::as_str);
    let before_offset = args
        .get("beforeOffset")
        .and_then(Value::as_u64)
        .map(|n| n as usize);

    let Some(path) = resolve_transcript_file(agent, session_id, transcript_path) else {
        return Ok(json!({
            "error": format!("Transcript not found for session {session_id}"),
            "notFound": true,
        }));
    };

    match read_transcript_window(&path, limit, before_offset) {
        Ok((messages, has_more, first_offset)) => {
            let mut out = json!({
                "messages": messages,
                "hasMore": has_more,
            });
            if let Some(offset) = first_offset {
                out.as_object_mut()
                    .unwrap()
                    .insert("beforeOffset".to_string(), json!(offset));
            }
            Ok(out)
        }
        Err(error) => Ok(json!({ "error": error })),
    }
}

fn native_chat_subscribe(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("nativeChat.subscribe requires args")?;
    let subscription_id = args
        .get("subscriptionId")
        .and_then(Value::as_str)
        .ok_or("subscriptionId is required")?
        .to_string();
    let agent = args
        .get("agent")
        .and_then(Value::as_str)
        .ok_or("agent is required")?
        .to_string();
    let session_id = args
        .get("sessionId")
        .and_then(Value::as_str)
        .ok_or("sessionId is required")?
        .to_string();
    let limit = args
        .get("limit")
        .and_then(Value::as_u64)
        .map(|n| n.max(1) as usize)
        .unwrap_or(DEFAULT_READ_WINDOW);
    let transcript_path = args
        .get("transcriptPath")
        .and_then(Value::as_str)
        .map(str::to_string);

    let stop_flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut subs) = live_subscriptions().lock() {
        if let Some(prev) = subs.insert(subscription_id.clone(), stop_flag.clone()) {
            prev.store(true, Ordering::Relaxed);
        }
    }

    let window = ctx.window.clone();
    thread::spawn(move || {
        let resolved = resolve_transcript_file(&agent, &session_id, transcript_path.as_deref());
        let mut last_count: usize = 0;
        let mut last_mtime_nanos: u128 = 0;

        if let Some(ref path) = resolved {
            if let Ok((messages, has_more, _)) = read_transcript_window(path, limit, None) {
                last_count = messages.len();
                let _ = window.emit(
                    "host:nativeChat:appended",
                    json!({
                        "subscriptionId": subscription_id,
                        "frame": {
                            "type": "snapshot",
                            "messages": messages,
                            "hasMore": has_more,
                        }
                    }),
                );
            }
        } else {
            let _ = window.emit(
                "host:nativeChat:appended",
                json!({
                    "subscriptionId": subscription_id,
                    "frame": {
                        "type": "snapshot",
                        "messages": [],
                        "hasMore": false,
                        "pending": true,
                    }
                }),
            );
        }

        while !stop_flag.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(750));
            if stop_flag.load(Ordering::Relaxed) {
                break;
            }
            let current_path = resolve_transcript_file(&agent, &session_id, transcript_path.as_deref());
            let Some(ref path) = current_path else {
                continue;
            };
            let mtime = fs::metadata(path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            if mtime != 0 && mtime == last_mtime_nanos {
                continue;
            }
            last_mtime_nanos = mtime;
            if let Ok((messages, has_more, _)) = read_transcript_window(path, limit, None) {
                if messages.len() > last_count {
                    let appended: Vec<Value> = messages[last_count..].to_vec();
                    last_count = messages.len();
                    let _ = window.emit(
                        "host:nativeChat:appended",
                        json!({
                            "subscriptionId": subscription_id,
                            "frame": {
                                "type": "appended",
                                "messages": appended,
                            }
                        }),
                    );
                } else if last_count == 0 && !messages.is_empty() {
                    last_count = messages.len();
                    let _ = window.emit(
                        "host:nativeChat:appended",
                        json!({
                            "subscriptionId": subscription_id,
                            "frame": {
                                "type": "replacement",
                                "messages": messages,
                                "hasMore": has_more,
                            }
                        }),
                    );
                }
            }
        }
    });

    Ok(Value::Null)
}

fn native_chat_unsubscribe(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let sub_id = params
        .as_ref()
        .and_then(|p| p.get("subscriptionId"))
        .and_then(Value::as_str);
    if let Some(id) = sub_id {
        if let Ok(mut subs) = live_subscriptions().lock() {
            if let Some(flag) = subs.remove(id) {
                flag.store(true, Ordering::Relaxed);
            }
        }
    }
    Ok(Value::Null)
}

fn native_chat_conversation_name_failure_output(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let session_id = params
        .as_ref()
        .and_then(|p| p.get("sessionId").and_then(Value::as_str).or_else(|| p.as_str()));
    let Some(id) = session_id else {
        return Ok(Value::Null);
    };
    let out = naming_failures()
        .lock()
        .ok()
        .and_then(|map| map.get(id).cloned());
    Ok(out.map(Value::String).unwrap_or(Value::Null))
}

pub const ROUTES: Routes = &[
    ("nativeChat.readSession", native_chat_read_session),
    ("nativeChat.subscribe", native_chat_subscribe),
    ("nativeChat.unsubscribe", native_chat_unsubscribe),
    (
        "nativeChat.getConversationNameFailureOutput",
        native_chat_conversation_name_failure_output,
    ),
];

#[cfg(test)]
mod tests {
    use super::{decode_jsonl_record, read_transcript_window};
    use std::fs;

    #[test]
    fn decodes_claude_style_transcript_window() {
        let dir = std::env::temp_dir().join(format!("orca-nc-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sess.jsonl");
        let lines = [
            r#"{"type":"user","uuid":"u1","timestamp":1000,"message":{"role":"user","content":"Hello"}}"#,
            r#"{"type":"assistant","uuid":"a1","timestamp":1001,"message":{"role":"assistant","content":[{"type":"text","text":"Hi!"}]}}"#,
        ];
        fs::write(&file, format!("{}\n", lines.join("\n"))).unwrap();

        let (msgs, has_more, before) = read_transcript_window(&file, 10, None).unwrap();
        assert!(!has_more);
        assert_eq!(before, Some(0));
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0]["role"], "user");
        assert_eq!(msgs[1]["blocks"][0]["text"], "Hi!");
        assert!(decode_jsonl_record(lines[0], 0).is_some());

        let _ = fs::remove_dir_all(&dir);
    }
}
