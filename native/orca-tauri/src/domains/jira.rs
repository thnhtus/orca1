use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::{os_keychain, storage};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

const KEYCHAIN_PREFIX: &str = "orca.jira.token";

fn secret_account(site_id: &str) -> String {
    format!("{KEYCHAIN_PREFIX}.{site_id}")
}

fn active_requests() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    static REQS: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
    REQS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn validate_jira_site_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty()
        || trimmed
            .bytes()
            .any(|b| b < 0x20 || b == 0x7f || b == b'"' || b == b'\\')
        || trimmed.chars().any(|c| c.is_whitespace())
    {
        return Err("Invalid Jira site URL".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err("Jira site URL must use https:// or http://".to_string());
    }
    let after_scheme = trimmed.split_once("://").map(|(_, r)| r).unwrap_or("");
    let host = after_scheme.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return Err("Jira site URL is missing a host".to_string());
    }
    Ok(trimmed.to_string())
}

pub fn base64_encode(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn format_jira_auth_header(auth_type: &str, email: &str, token: &str) -> Result<String, String> {
    if token
        .bytes()
        .any(|b| b == b'\r' || b == b'\n' || b == 0 || b == b'"')
    {
        return Err("Invalid Jira token format".to_string());
    }
    if auth_type == "server" {
        Ok(format!(
            "header = \"Authorization: Bearer {token}\"\nheader = \"Accept: application/json\"\nheader = \"Content-Type: application/json\"\n"
        ))
    } else {
        let encoded = base64_encode(format!("{email}:{token}").as_bytes());
        Ok(format!(
            "header = \"Authorization: Basic {encoded}\"\nheader = \"Accept: application/json\"\nheader = \"Content-Type: application/json\"\n"
        ))
    }
}

fn url_encode_query(raw: &str) -> String {
    let mut encoded = String::with_capacity(raw.len() * 2);
    for byte in raw.bytes() {
        let ch = char::from(byte);
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.' || ch == '~' {
            encoded.push(ch);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn jira_request(
    site_url: &str,
    auth_type: &str,
    email: &str,
    token: &str,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    let clean_base = validate_jira_site_url(site_url)?;
    let api_prefix = if auth_type == "server" {
        "/rest/api/2"
    } else {
        "/rest/api/3"
    };
    let url = format!("{clean_base}{api_prefix}{path}");
    let config = format_jira_auth_header(auth_type, email, token)?;

    let mut cmd = Command::new("curl");
    cmd.args(["-sS", "--fail-with-body", "-K", "-", "-X", method]);
    if let Some(payload) = body {
        cmd.args(["--data-binary", &payload.to_string()]);
    }
    cmd.arg(&url)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = cmd.spawn().map_err(|e| format!("spawn curl: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(config.as_bytes())
            .map_err(|e| format!("write curl stdin: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("wait curl: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("Jira HTTP error ({})", out.status)
        } else {
            stderr
        });
    }
    if out.stdout.is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_slice(&out.stdout).map_err(|e| format!("parse Jira JSON: {e}"))
}

fn load_state(app: &tauri::AppHandle) -> Result<Value, String> {
    Ok(
        storage::read_optional_profile_state_domain(app, "jiraSites")?.unwrap_or_else(|| {
            json!({
                "sites": [],
                "activeSiteId": Value::Null,
                "selectedSiteId": Value::Null,
            })
        }),
    )
}

fn save_state(app: &tauri::AppHandle, state: &Value) -> Result<(), String> {
    storage::write_profile_state_domain(app, "jiraSites", state, None)?;
    Ok(())
}

fn build_status(state: &Value) -> Value {
    let sites = state["sites"].as_array().cloned().unwrap_or_default();
    let active_id = state.get("activeSiteId").and_then(Value::as_str);
    let viewer = active_id.and_then(|aid| {
        sites
            .iter()
            .find(|s| s.get("id").and_then(Value::as_str) == Some(aid))
            .map(|s| {
                json!({
                    "accountId": s.get("accountId").and_then(Value::as_str).unwrap_or(""),
                    "displayName": s.get("displayName").and_then(Value::as_str).unwrap_or(""),
                    "email": s.get("email").cloned().unwrap_or(Value::Null),
                })
            })
    });
    json!({
        "connected": viewer.is_some(),
        "viewer": viewer,
        "sites": sites,
        "activeSiteId": state.get("activeSiteId").cloned().unwrap_or(Value::Null),
        "selectedSiteId": state.get("selectedSiteId").cloned().unwrap_or(Value::Null),
        "supportsScopedTokens": true,
    })
}

fn resolve_site_creds(
    app: &tauri::AppHandle,
    site_id: Option<&str>,
) -> Result<(String, String, String, String, String), String> {
    let state = load_state(app)?;
    let target_id = site_id
        .filter(|s| !s.is_empty() && *s != "all")
        .or_else(|| state.get("activeSiteId").and_then(Value::as_str))
        .ok_or_else(|| "Jira is not connected".to_string())?
        .to_string();
    let site = state["sites"]
        .as_array()
        .and_then(|arr| {
            arr.iter()
                .find(|s| s.get("id").and_then(Value::as_str) == Some(target_id.as_str()))
        })
        .ok_or_else(|| "Configured Jira site not found".to_string())?;
    let site_url = site
        .get("siteUrl")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let email = site
        .get("email")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let auth_type = site
        .get("authType")
        .and_then(Value::as_str)
        .unwrap_or("cloud")
        .to_string();
    let token = os_keychain::read_secret(&secret_account(&target_id), None, Some(KEYCHAIN_PREFIX))?
        .ok_or_else(|| "Missing Jira token in keychain".to_string())?;
    Ok((target_id, site_url, auth_type, email, token))
}

fn map_jira_issue(raw: &Value) -> Value {
    let fields = raw.get("fields").unwrap_or(raw);
    let key = raw.get("key").and_then(Value::as_str).unwrap_or("");
    json!({
        "id": raw.get("id").and_then(Value::as_str).unwrap_or(""),
        "key": key,
        "summary": fields.get("summary").and_then(Value::as_str).unwrap_or(""),
        "description": fields.get("description").cloned().unwrap_or(Value::Null),
        "status": fields.get("status").cloned().unwrap_or_else(|| json!({})),
        "priority": fields.get("priority").cloned().unwrap_or(Value::Null),
        "issueType": fields.get("issuetype").cloned().unwrap_or_else(|| json!({})),
        "assignee": fields.get("assignee").cloned().unwrap_or(Value::Null),
        "labels": fields.get("labels").cloned().unwrap_or_else(|| json!([])),
        "updatedAt": fields.get("updated").and_then(Value::as_str).unwrap_or(""),
        "url": raw.get("self").and_then(Value::as_str).unwrap_or(""),
    })
}

fn jira_connect(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("jira.connect requires args")?;
    let site_url = match validate_jira_site_url(args.get("siteUrl").and_then(Value::as_str).unwrap_or("")) {
        Ok(u) => u,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let email = args
        .get("email")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let token = args
        .get("apiToken")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let auth_type = args
        .get("authType")
        .and_then(Value::as_str)
        .filter(|s| *s == "cloud" || *s == "server")
        .unwrap_or("cloud");

    let myself = match jira_request(&site_url, auth_type, &email, &token, "GET", "/myself", None) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let account_id = myself
        .get("accountId")
        .or_else(|| myself.get("key"))
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_string();
    let display_name = myself
        .get("displayName")
        .and_then(Value::as_str)
        .unwrap_or(&email)
        .to_string();
    let viewer = json!({
        "accountId": account_id,
        "displayName": display_name,
        "email": myself.get("emailAddress").cloned().unwrap_or_else(|| json!(email)),
    });

    let site_id = catalog::random_id()?;
    os_keychain::save_secret(&secret_account(&site_id), &token)?;

    let mut state = load_state(ctx.app)?;
    let mut sites = state["sites"].as_array().cloned().unwrap_or_default();
    sites.retain(|s| s.get("siteUrl").and_then(Value::as_str) != Some(site_url.as_str()));
    sites.push(json!({
        "id": site_id,
        "siteUrl": site_url,
        "email": email,
        "displayName": display_name,
        "accountId": account_id,
        "authType": auth_type,
    }));
    state["sites"] = Value::Array(sites);
    state["activeSiteId"] = Value::String(site_id.clone());
    state["selectedSiteId"] = Value::String(site_id);
    save_state(ctx.app, &state)?;
    Ok(json!({ "ok": true, "viewer": viewer }))
}

fn jira_disconnect(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let site_id = params
        .as_ref()
        .and_then(|p| p.get("siteId"))
        .and_then(Value::as_str);
    let mut state = load_state(ctx.app)?;
    if let Some(id) = site_id {
        let _ = os_keychain::delete_secret(&secret_account(id), None);
        if let Some(arr) = state["sites"].as_array_mut() {
            arr.retain(|s| s.get("id").and_then(Value::as_str) != Some(id));
        }
        if state["activeSiteId"].as_str() == Some(id) {
            state["activeSiteId"] = state["sites"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|s| s.get("id"))
                .cloned()
                .unwrap_or(Value::Null);
            state["selectedSiteId"] = state["activeSiteId"].clone();
        }
    } else {
        if let Some(arr) = state["sites"].as_array() {
            for s in arr {
                if let Some(id) = s.get("id").and_then(Value::as_str) {
                    let _ = os_keychain::delete_secret(&secret_account(id), None);
                }
            }
        }
        state["sites"] = json!([]);
        state["activeSiteId"] = Value::Null;
        state["selectedSiteId"] = Value::Null;
    }
    save_state(ctx.app, &state)?;
    Ok(Value::Null)
}

fn jira_select_site(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let site_id = params
        .as_ref()
        .and_then(|p| p.get("siteId"))
        .and_then(Value::as_str)
        .ok_or("siteId is required")?;
    let mut state = load_state(ctx.app)?;
    state["selectedSiteId"] = Value::String(site_id.to_string());
    if site_id != "all" {
        state["activeSiteId"] = Value::String(site_id.to_string());
    }
    save_state(ctx.app, &state)?;
    Ok(build_status(&state))
}

fn jira_status(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let state = load_state(ctx.app)?;
    Ok(build_status(&state))
}

fn jira_read_status(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    jira_status(ctx, params)
}

fn jira_test_connection(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let site_id = params
        .as_ref()
        .and_then(|p| p.get("siteId"))
        .and_then(Value::as_str);
    let Ok((_, url, auth_type, email, token)) = resolve_site_creds(ctx.app, site_id) else {
        return Ok(json!({ "ok": false, "error": "Jira is not connected" }));
    };
    match jira_request(&url, &auth_type, &email, &token, "GET", "/myself", None) {
        Ok(m) => Ok(json!({
            "ok": true,
            "viewer": {
                "accountId": m.get("accountId").and_then(Value::as_str).unwrap_or(""),
                "displayName": m.get("displayName").and_then(Value::as_str).unwrap_or(""),
                "email": m.get("emailAddress").cloned().unwrap_or(Value::Null),
            }
        })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn begin_cancellable_request(req_id: Option<&str>) -> Option<Arc<AtomicBool>> {
    let id = req_id.filter(|s| !s.is_empty())?;
    let flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut map) = active_requests().lock() {
        map.insert(id.to_string(), flag.clone());
    }
    Some(flag)
}

fn cancel_request_by_id(req_id: Option<&str>) {
    if let Some(id) = req_id.filter(|s| !s.is_empty()) {
        if let Ok(mut map) = active_requests().lock() {
            if let Some(flag) = map.remove(id) {
                flag.store(true, Ordering::Relaxed);
            }
        }
    }
}

fn jira_search_issues(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let req_flag = begin_cancellable_request(args.get("requestId").and_then(Value::as_str));
    let site_id = args.get("siteId").and_then(Value::as_str);
    let Ok((_, url, auth_type, email, token)) = resolve_site_creds(ctx.app, site_id) else {
        return Ok(json!([]));
    };
    if req_flag.as_ref().is_some_and(|f| f.load(Ordering::Relaxed)) {
        return Ok(json!([]));
    }
    let jql = args.get("jql").and_then(Value::as_str).unwrap_or("");
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(25);
    let path = format!(
        "/search?jql={}&maxResults={limit}",
        url_encode_query(jql)
    );
    match jira_request(&url, &auth_type, &email, &token, "GET", &path, None) {
        Ok(data) => Ok(Value::Array(
            data["issues"]
                .as_array()
                .map(|arr| arr.iter().map(map_jira_issue).collect())
                .unwrap_or_default(),
        )),
        Err(_) => Ok(json!([])),
    }
}

fn jira_cancel_by_request_id(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    cancel_request_by_id(
        params
            .as_ref()
            .and_then(|p| p.get("requestId"))
            .and_then(Value::as_str),
    );
    Ok(Value::Null)
}

fn jira_list_issues(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let site_id = args.get("siteId").and_then(Value::as_str);
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(25);
    let Ok((_, url, auth_type, email, token)) = resolve_site_creds(ctx.app, site_id) else {
        return Ok(json!([]));
    };
    let path = format!(
        "/search?jql={}&maxResults={limit}",
        url_encode_query("assignee = currentUser() ORDER BY updated DESC")
    );
    match jira_request(&url, &auth_type, &email, &token, "GET", &path, None) {
        Ok(data) => Ok(Value::Array(
            data["issues"]
                .as_array()
                .map(|arr| arr.iter().map(map_jira_issue).collect())
                .unwrap_or_default(),
        )),
        Err(_) => Ok(json!([])),
    }
}

fn jira_get_issue(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("jira.getIssue requires args")?;
    let key = args
        .get("key")
        .and_then(Value::as_str)
        .ok_or("key is required")?;
    let site_id = args.get("siteId").and_then(Value::as_str);
    let Ok((_, url, auth_type, email, token)) = resolve_site_creds(ctx.app, site_id) else {
        return Ok(Value::Null);
    };
    let path = format!("/issue/{}", url_encode_query(key));
    match jira_request(&url, &auth_type, &email, &token, "GET", &path, None) {
        Ok(raw) => Ok(map_jira_issue(&raw)),
        Err(_) => Ok(Value::Null),
    }
}

fn jira_lookup_issue_summary(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("jira.lookupIssueSummary requires args")?;
    let _flag = begin_cancellable_request(args.get("requestId").and_then(Value::as_str));
    jira_get_issue(ctx, Some(args))
}

fn jira_create_issue(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("jira.createIssue requires args")?;
    let site_id = args.get("siteId").and_then(Value::as_str);
    let (_, url, auth_type, email, token) = match resolve_site_creds(ctx.app, site_id) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let payload = json!({
        "fields": {
            "project": { "key": args.get("projectKey").and_then(Value::as_str).unwrap_or("") },
            "summary": args.get("summary").and_then(Value::as_str).unwrap_or(""),
            "issuetype": { "name": args.get("issueTypeName").and_then(Value::as_str).unwrap_or("Task") },
        }
    });
    match jira_request(&url, &auth_type, &email, &token, "POST", "/issue", Some(&payload)) {
        Ok(created) => {
            let key = created.get("key").and_then(Value::as_str).unwrap_or("");
            Ok(json!({
                "ok": true,
                "id": created.get("id").and_then(Value::as_str).unwrap_or(""),
                "key": key,
                "url": format!("{url}/browse/{key}"),
            }))
        }
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn jira_generate_issue_summary(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let _flag = begin_cancellable_request(
        params
            .as_ref()
            .and_then(|p| p.get("requestId"))
            .and_then(Value::as_str),
    );
    Ok(json!({
        "ok": false,
        "error": "Issue summary generation is unavailable offline.",
    }))
}

fn jira_update_issue(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("jira.updateIssue requires args")?;
    let key = args
        .get("key")
        .and_then(Value::as_str)
        .ok_or("key is required")?;
    let site_id = args.get("siteId").and_then(Value::as_str);
    let (_, url, auth_type, email, token) = match resolve_site_creds(ctx.app, site_id) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let mut fields = serde_json::Map::new();
    if let Some(updates) = args.get("updates").and_then(Value::as_object) {
        if let Some(s) = updates.get("summary").or_else(|| updates.get("title")) {
            fields.insert("summary".into(), s.clone());
        }
    }
    match jira_request(
        &url,
        &auth_type,
        &email,
        &token,
        "PUT",
        &format!("/issue/{}", url_encode_query(key)),
        Some(&json!({ "fields": fields })),
    ) {
        Ok(_) => Ok(json!({ "ok": true })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn jira_add_issue_comment(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("jira.addIssueComment requires args")?;
    let key = args
        .get("key")
        .and_then(Value::as_str)
        .ok_or("key is required")?;
    let body = args
        .get("body")
        .and_then(Value::as_str)
        .ok_or("body is required")?;
    let site_id = args.get("siteId").and_then(Value::as_str);
    let (_, url, auth_type, email, token) = match resolve_site_creds(ctx.app, site_id) {
        Ok(v) => v,
        Err(e) => return Ok(json!({ "ok": false, "error": e })),
    };
    let payload = if auth_type == "server" {
        json!({ "body": body })
    } else {
        json!({
            "body": {
                "type": "doc",
                "version": 1,
                "content": [{ "type": "paragraph", "content": [{ "type": "text", "text": body }] }],
            }
        })
    };
    match jira_request(
        &url,
        &auth_type,
        &email,
        &token,
        "POST",
        &format!("/issue/{}/comment", url_encode_query(key)),
        Some(&payload),
    ) {
        Ok(res) => Ok(json!({
            "ok": true,
            "id": res.get("id").and_then(Value::as_str).unwrap_or(""),
        })),
        Err(e) => Ok(json!({ "ok": false, "error": e })),
    }
}

fn jira_issue_comments(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("jira.issueComments requires args")?;
    let key = args
        .get("key")
        .and_then(Value::as_str)
        .ok_or("key is required")?;
    let site_id = args.get("siteId").and_then(Value::as_str);
    let Ok((_, url, auth_type, email, token)) = resolve_site_creds(ctx.app, site_id) else {
        return Ok(json!([]));
    };
    match jira_request(
        &url,
        &auth_type,
        &email,
        &token,
        "GET",
        &format!("/issue/{}/comment", url_encode_query(key)),
        None,
    ) {
        Ok(data) => Ok(data["comments"]
            .as_array()
            .cloned()
            .map(Value::Array)
            .unwrap_or_else(|| json!([]))),
        Err(_) => Ok(json!([])),
    }
}

fn jira_list_projects(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let site_id = params
        .as_ref()
        .and_then(|p| p.get("siteId"))
        .and_then(Value::as_str);
    let Ok((sid, url, auth_type, email, token)) = resolve_site_creds(ctx.app, site_id) else {
        return Ok(json!([]));
    };
    match jira_request(&url, &auth_type, &email, &token, "GET", "/project", None) {
        Ok(Value::Array(items)) => Ok(Value::Array(
            items
                .into_iter()
                .map(|p| {
                    json!({
                        "id": p.get("id").and_then(Value::as_str).unwrap_or(""),
                        "key": p.get("key").and_then(Value::as_str).unwrap_or(""),
                        "name": p.get("name").and_then(Value::as_str).unwrap_or(""),
                        "siteId": sid,
                    })
                })
                .collect(),
        )),
        _ => Ok(json!([])),
    }
}

fn jira_list_favourite_filters(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let site_id = params
        .as_ref()
        .and_then(|p| p.get("siteId"))
        .and_then(Value::as_str);
    let Ok((_, url, auth_type, email, token)) = resolve_site_creds(ctx.app, site_id) else {
        return Ok(json!([]));
    };
    match jira_request(
        &url,
        &auth_type,
        &email,
        &token,
        "GET",
        "/filter/favourite",
        None,
    ) {
        Ok(Value::Array(items)) => Ok(Value::Array(items)),
        _ => Ok(json!([])),
    }
}

fn jira_list_issue_types(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let site_id = params
        .as_ref()
        .and_then(|p| p.get("siteId"))
        .and_then(Value::as_str);
    let Ok((_, url, auth_type, email, token)) = resolve_site_creds(ctx.app, site_id) else {
        return Ok(json!([]));
    };
    match jira_request(&url, &auth_type, &email, &token, "GET", "/issuetype", None) {
        Ok(Value::Array(items)) => Ok(Value::Array(items)),
        _ => Ok(json!([])),
    }
}

fn jira_list_create_fields(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!([]))
}

fn jira_list_priorities(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let site_id = params
        .as_ref()
        .and_then(|p| p.get("siteId"))
        .and_then(Value::as_str);
    let Ok((_, url, auth_type, email, token)) = resolve_site_creds(ctx.app, site_id) else {
        return Ok(json!([]));
    };
    match jira_request(&url, &auth_type, &email, &token, "GET", "/priority", None) {
        Ok(Value::Array(items)) => Ok(Value::Array(items)),
        _ => Ok(json!([])),
    }
}

fn jira_list_users_helper(
    ctx: &Ctx<'_>,
    site_id: Option<&str>,
    path: String,
) -> Result<Value, String> {
    let Ok((_, url, auth_type, email, token)) = resolve_site_creds(ctx.app, site_id) else {
        return Ok(json!([]));
    };
    match jira_request(&url, &auth_type, &email, &token, "GET", &path, None) {
        Ok(Value::Array(items)) => Ok(Value::Array(items)),
        _ => Ok(json!([])),
    }
}

fn jira_list_assignable_users(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let key = args.get("key").and_then(Value::as_str).unwrap_or("");
    let query = args.get("query").and_then(Value::as_str).unwrap_or("");
    let site_id = args.get("siteId").and_then(Value::as_str);
    jira_list_users_helper(
        ctx,
        site_id,
        format!(
            "/user/assignable/search?issueKey={}&query={}",
            url_encode_query(key),
            url_encode_query(query)
        ),
    )
}

fn jira_list_assignable_users_for_project(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let project = args
        .get("projectIdOrKey")
        .and_then(Value::as_str)
        .unwrap_or("");
    let query = args.get("query").and_then(Value::as_str).unwrap_or("");
    let site_id = args.get("siteId").and_then(Value::as_str);
    jira_list_users_helper(
        ctx,
        site_id,
        format!(
            "/user/assignable/search?project={}&query={}",
            url_encode_query(project),
            url_encode_query(query)
        ),
    )
}

fn jira_search_users(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.unwrap_or_else(|| json!({}));
    let query = args.get("query").and_then(Value::as_str).unwrap_or("");
    let site_id = args.get("siteId").and_then(Value::as_str);
    jira_list_users_helper(
        ctx,
        site_id,
        format!("/user/search?query={}", url_encode_query(query)),
    )
}

fn jira_list_transitions(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("jira.listTransitions requires args")?;
    let key = args
        .get("key")
        .and_then(Value::as_str)
        .ok_or("key is required")?;
    let site_id = args.get("siteId").and_then(Value::as_str);
    let Ok((_, url, auth_type, email, token)) = resolve_site_creds(ctx.app, site_id) else {
        return Ok(json!([]));
    };
    match jira_request(
        &url,
        &auth_type,
        &email,
        &token,
        "GET",
        &format!("/issue/{}/transitions", url_encode_query(key)),
        None,
    ) {
        Ok(data) => Ok(data["transitions"]
            .as_array()
            .cloned()
            .map(Value::Array)
            .unwrap_or_else(|| json!([]))),
        Err(_) => Ok(json!([])),
    }
}

fn jira_get_project_status_order(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "statusIdsByColumn": [], "columns": [] }))
}

pub const ROUTES: Routes = &[
    ("jira.connect", jira_connect),
    ("jira.disconnect", jira_disconnect),
    ("jira.selectSite", jira_select_site),
    ("jira.status", jira_status),
    ("jira.readStatus", jira_read_status),
    ("jira.testConnection", jira_test_connection),
    ("jira.searchIssues", jira_search_issues),
    ("jira.cancelSearchIssues", jira_cancel_by_request_id),
    ("jira.listIssues", jira_list_issues),
    ("jira.getIssue", jira_get_issue),
    ("jira.lookupIssueSummary", jira_lookup_issue_summary),
    ("jira.cancelIssueSummary", jira_cancel_by_request_id),
    ("jira.createIssue", jira_create_issue),
    ("jira.generateIssueSummary", jira_generate_issue_summary),
    (
        "jira.cancelGenerateIssueSummary",
        jira_cancel_by_request_id,
    ),
    ("jira.updateIssue", jira_update_issue),
    ("jira.addIssueComment", jira_add_issue_comment),
    ("jira.issueComments", jira_issue_comments),
    ("jira.listProjects", jira_list_projects),
    ("jira.listFavouriteFilters", jira_list_favourite_filters),
    ("jira.listIssueTypes", jira_list_issue_types),
    ("jira.listCreateFields", jira_list_create_fields),
    ("jira.listPriorities", jira_list_priorities),
    ("jira.listAssignableUsers", jira_list_assignable_users),
    (
        "jira.listAssignableUsersForProject",
        jira_list_assignable_users_for_project,
    ),
    ("jira.searchUsers", jira_search_users),
    ("jira.listTransitions", jira_list_transitions),
    ("jira.getProjectStatusOrder", jira_get_project_status_order),
];

#[cfg(test)]
mod tests {
    use super::{base64_encode, format_jira_auth_header, validate_jira_site_url};

    #[test]
    fn validates_jira_urls_and_encodes_auth_headers() {
        assert_eq!(
            validate_jira_site_url("https://acme.atlassian.net/").unwrap(),
            "https://acme.atlassian.net"
        );
        assert!(validate_jira_site_url("ftp://acme.atlassian.net").is_err());
        assert!(validate_jira_site_url("https://acme.atlassian.net/bad\nline").is_err());

        assert_eq!(base64_encode(b"a@b.c:tok"), "YUBiLmM6dG9r");
        let cloud = format_jira_auth_header("cloud", "a@b.c", "tok").unwrap();
        assert!(cloud.contains("Authorization: Basic YUBiLmM6dG9r"));
        let server = format_jira_auth_header("server", "a@b.c", "pat1").unwrap();
        assert!(server.contains("Authorization: Bearer pat1"));
        assert!(format_jira_auth_header("cloud", "a@b.c", "bad\ntok").is_err());
    }
}
