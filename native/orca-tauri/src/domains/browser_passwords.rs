use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use crate::{os_clipboard, os_dialogs, os_keychain, storage};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::sync::{Mutex, OnceLock};

const KEYCHAIN_PREFIX: &str = "orca.browserPasswords";

fn secret_account_name(profile_id: &str, entry_id: &str) -> String {
    format!("{KEYCHAIN_PREFIX}.{profile_id}.{entry_id}")
}

fn prompt_cache() -> &'static Mutex<HashMap<String, Value>> {
    static PROMPTS: OnceLock<Mutex<HashMap<String, Value>>> = OnceLock::new();
    PROMPTS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn normalize_site_origin(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(|c| c.is_whitespace()) {
        return None;
    }
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else if trimmed.contains("://") {
        return None;
    } else {
        let host_part = trimmed.split(['/', '?', '#']).next().unwrap_or("");
        if let Some((_, maybe_port)) = host_part.rsplit_once(':') {
            if !host_part.starts_with('[') && maybe_port.parse::<u16>().is_err() {
                return None;
            }
        }
        format!("https://{trimmed}")
    };
    let (scheme, rest) = with_scheme.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?.trim();
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    if let Some((host, port)) = authority.rsplit_once(':') {
        if !authority.ends_with(']') && (host.is_empty() || port.parse::<u16>().is_err()) {
            return None;
        }
    }
    Some(format!("{}://{}", scheme.to_lowercase(), authority.to_lowercase()))
}

pub fn parse_csv_rows(input: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut current_row = Vec::new();
    let mut current_field = String::new();
    let mut in_quotes = false;
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if in_quotes {
            if ch == '"' {
                if i + 1 < chars.len() && chars[i + 1] == '"' {
                    current_field.push('"');
                    i += 2;
                    continue;
                }
                in_quotes = false;
            } else {
                current_field.push(ch);
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if ch == ',' {
            current_row.push(std::mem::take(&mut current_field));
        } else if ch == '\n' {
            current_row.push(std::mem::take(&mut current_field));
            rows.push(std::mem::take(&mut current_row));
        } else if ch != '\r' {
            current_field.push(ch);
        }
        i += 1;
    }
    if !current_field.is_empty() || !current_row.is_empty() {
        current_row.push(current_field);
        rows.push(current_row);
    }
    rows
}

fn load_vault(app: &tauri::AppHandle) -> Result<Value, String> {
    Ok(
        storage::read_optional_profile_state_domain(app, "browserPasswords")?
            .unwrap_or_else(|| json!({ "profiles": {} })),
    )
}

fn save_vault(app: &tauri::AppHandle, vault: &Value) -> Result<(), String> {
    storage::write_profile_state_domain(app, "browserPasswords", vault, None)?;
    Ok(())
}

fn browser_passwords_get_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "availability": { "available": true },
        "reauthMethod": "none",
    }))
}

fn browser_passwords_list(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let profile_id = params
        .as_ref()
        .and_then(|p| p.get("browserProfileId"))
        .and_then(Value::as_str)
        .ok_or("browserProfileId is required")?;
    let vault = load_vault(ctx.app)?;
    let entries = vault["profiles"][profile_id]["entries"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    Ok(Value::Array(entries))
}

fn read_secret_record(profile_id: &str, entry_id: &str) -> Result<Option<(String, String)>, String> {
    let account = secret_account_name(profile_id, entry_id);
    let legacy = format!("bp-{profile_id}-{entry_id}.json");
    let Some(raw) = os_keychain::read_secret(&account, Some(&legacy), Some(KEYCHAIN_PREFIX))? else {
        return Ok(None);
    };
    if let Ok(obj) = serde_json::from_str::<Value>(&raw) {
        let pwd = obj
            .get("password")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let note = obj
            .get("note")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        return Ok(Some((pwd, note)));
    }
    Ok(Some((raw, String::new())))
}

fn write_secret_record(profile_id: &str, entry_id: &str, password: &str, note: &str) -> Result<(), String> {
    let account = secret_account_name(profile_id, entry_id);
    let payload = json!({ "password": password, "note": note }).to_string();
    os_keychain::save_secret(&account, &payload)
}

fn delete_secret_record(profile_id: &str, entry_id: &str) {
    let account = secret_account_name(profile_id, entry_id);
    let legacy = format!("bp-{profile_id}-{entry_id}.json");
    let _ = os_keychain::delete_secret(&account, Some(&legacy));
}

fn browser_passwords_get_entry_details(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = params.ok_or("browserPasswords.getEntryDetails requires args")?;
    let profile_id = args
        .get("browserProfileId")
        .and_then(Value::as_str)
        .ok_or("browserProfileId is required")?;
    let entry_id = args
        .get("entryId")
        .and_then(Value::as_str)
        .ok_or("entryId is required")?;
    let vault = load_vault(ctx.app)?;
    let exists = vault["profiles"][profile_id]["entries"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .any(|e| e.get("id").and_then(Value::as_str) == Some(entry_id))
        })
        .unwrap_or(false);
    if !exists {
        return Ok(json!({ "ok": false, "reason": "not-found" }));
    }
    match read_secret_record(profile_id, entry_id)? {
        Some((password, note)) => Ok(json!({ "ok": true, "password": password, "note": note })),
        None => Ok(json!({ "ok": false, "reason": "not-found" })),
    }
}

fn browser_passwords_add_entry(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("browserPasswords.addEntry requires args")?;
    let profile_id = args
        .get("browserProfileId")
        .and_then(Value::as_str)
        .ok_or("browserProfileId is required")?;
    let site = args.get("site").and_then(Value::as_str).unwrap_or("");
    let username = args
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let password = args.get("password").and_then(Value::as_str).unwrap_or("");
    let note = args.get("note").and_then(Value::as_str).unwrap_or("");

    let Some(origin) = normalize_site_origin(site) else {
        return Ok(json!({ "ok": false, "reason": "invalid-site" }));
    };
    if password.is_empty() {
        return Ok(json!({ "ok": false, "reason": "invalid-password" }));
    }

    let mut vault = load_vault(ctx.app)?;
    let entries = vault["profiles"][profile_id]["entries"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if entries.iter().any(|e| {
        e.get("origin").and_then(Value::as_str) == Some(origin.as_str())
            && e.get("username").and_then(Value::as_str) == Some(username.as_str())
    }) {
        return Ok(json!({ "ok": false, "reason": "duplicate" }));
    }

    let entry_id = catalog::random_id()?;
    write_secret_record(profile_id, &entry_id, password, note)?;
    let now = catalog::now_ms();
    let mut updated = entries;
    updated.push(json!({
        "id": entry_id,
        "origin": origin,
        "username": username,
        "createdAt": now,
        "updatedAt": now,
        "lastUsedAt": Value::Null,
    }));
    vault["profiles"][profile_id]["entries"] = Value::Array(updated);
    save_vault(ctx.app, &vault)?;
    Ok(json!({ "ok": true }))
}

fn browser_passwords_update_entry(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("browserPasswords.updateEntry requires args")?;
    let profile_id = args
        .get("browserProfileId")
        .and_then(Value::as_str)
        .ok_or("browserProfileId is required")?;
    let entry_id = args
        .get("entryId")
        .and_then(Value::as_str)
        .ok_or("entryId is required")?;
    let username = args
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let password = args.get("password").and_then(Value::as_str).unwrap_or("");
    let note = args.get("note").and_then(Value::as_str).unwrap_or("");
    if password.is_empty() {
        return Ok(json!({ "ok": false, "reason": "invalid-password" }));
    }

    let mut vault = load_vault(ctx.app)?;
    let Some(arr) = vault["profiles"][profile_id]["entries"].as_array_mut() else {
        return Ok(json!({ "ok": false, "reason": "unavailable" }));
    };
    let Some(entry) = arr
        .iter_mut()
        .find(|e| e.get("id").and_then(Value::as_str) == Some(entry_id))
    else {
        return Ok(json!({ "ok": false, "reason": "unavailable" }));
    };
    write_secret_record(profile_id, entry_id, password, note)?;
    entry["username"] = json!(username);
    entry["updatedAt"] = json!(catalog::now_ms());
    save_vault(ctx.app, &vault)?;
    Ok(json!({ "ok": true }))
}

fn browser_passwords_delete_all(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let profile_id = params
        .as_ref()
        .and_then(|p| p.get("browserProfileId"))
        .and_then(Value::as_str)
        .ok_or("browserProfileId is required")?;
    let mut vault = load_vault(ctx.app)?;
    if let Some(entries) = vault["profiles"][profile_id]["entries"].as_array() {
        for e in entries {
            if let Some(eid) = e.get("id").and_then(Value::as_str) {
                delete_secret_record(profile_id, eid);
            }
        }
    }
    vault["profiles"][profile_id]["entries"] = json!([]);
    save_vault(ctx.app, &vault)?;
    Ok(Value::Bool(true))
}

fn browser_passwords_copy_password(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let args = params.ok_or("browserPasswords.copyPassword requires args")?;
    let profile_id = args
        .get("browserProfileId")
        .and_then(Value::as_str)
        .ok_or("browserProfileId is required")?;
    let entry_id = args
        .get("entryId")
        .and_then(Value::as_str)
        .ok_or("entryId is required")?;
    let Some((password, _)) = read_secret_record(profile_id, entry_id)? else {
        return Ok(json!({ "ok": false, "reason": "not-found" }));
    };
    os_clipboard::write_text(&password)?;
    Ok(json!({ "ok": true }))
}

fn browser_passwords_delete_entry(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("browserPasswords.deleteEntry requires args")?;
    let profile_id = args
        .get("browserProfileId")
        .and_then(Value::as_str)
        .ok_or("browserProfileId is required")?;
    let entry_id = args
        .get("entryId")
        .and_then(Value::as_str)
        .ok_or("entryId is required")?;
    let mut vault = load_vault(ctx.app)?;
    let mut removed = false;
    if let Some(arr) = vault["profiles"][profile_id]["entries"].as_array_mut() {
        let before = arr.len();
        arr.retain(|e| e.get("id").and_then(Value::as_str) != Some(entry_id));
        removed = arr.len() < before;
    }
    if removed {
        delete_secret_record(profile_id, entry_id);
        save_vault(ctx.app, &vault)?;
    }
    Ok(Value::Bool(removed))
}

fn browser_passwords_list_never(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let profile_id = params
        .as_ref()
        .and_then(|p| p.get("browserProfileId"))
        .and_then(Value::as_str)
        .ok_or("browserProfileId is required")?;
    let vault = load_vault(ctx.app)?;
    let never = vault["profiles"][profile_id]["never"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    Ok(Value::Array(never))
}

fn browser_passwords_remove_never(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let args = params.ok_or("browserPasswords.removeNever requires args")?;
    let profile_id = args
        .get("browserProfileId")
        .and_then(Value::as_str)
        .ok_or("browserProfileId is required")?;
    let origin = args
        .get("origin")
        .and_then(Value::as_str)
        .ok_or("origin is required")?;
    let mut vault = load_vault(ctx.app)?;
    let mut removed = false;
    if let Some(arr) = vault["profiles"][profile_id]["never"].as_array_mut() {
        let before = arr.len();
        arr.retain(|v| v.as_str() != Some(origin));
        removed = arr.len() < before;
    }
    if removed {
        save_vault(ctx.app, &vault)?;
    }
    Ok(Value::Bool(removed))
}

fn browser_passwords_import_csv(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let profile_id = params
        .as_ref()
        .and_then(|p| p.get("browserProfileId"))
        .and_then(Value::as_str)
        .ok_or("browserProfileId is required")?;
    let files = os_dialogs::pick_files("Import Passwords CSV", &["csv"], false, None)?;
    let Some(file_path) = files.into_iter().next() else {
        return Ok(json!({ "ok": false, "reason": "canceled" }));
    };
    let text = match fs::read_to_string(&file_path) {
        Ok(t) => t,
        Err(e) => return Ok(json!({ "ok": false, "reason": "failed", "message": e.to_string() })),
    };
    let rows = parse_csv_rows(&text);
    if rows.len() < 2 {
        return Ok(json!({
            "ok": true,
            "summary": { "imported": 0, "duplicates": 0, "conflicts": 0, "invalid": 0, "undecryptable": 0 },
        }));
    }
    let headers: Vec<String> = rows[0]
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();
    let url_col = headers
        .iter()
        .position(|h| h == "url" || h == "origin" || h == "hostname" || h == "website");
    let user_col = headers
        .iter()
        .position(|h| h == "username" || h == "login" || h == "email");
    let pass_col = headers.iter().position(|h| h == "password");
    let note_col = headers.iter().position(|h| h == "note" || h == "notes");
    let (Some(u_idx), Some(n_idx), Some(p_idx)) = (url_col, user_col, pass_col) else {
        return Ok(json!({
            "ok": false,
            "reason": "failed",
            "message": "CSV must contain url/origin, username, and password columns.",
        }));
    };

    let mut vault = load_vault(ctx.app)?;
    let mut entries = vault["profiles"][profile_id]["entries"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut imported = 0_u64;
    let mut duplicates = 0_u64;
    let mut conflicts = 0_u64;
    let mut invalid = 0_u64;
    let now = catalog::now_ms();

    for row in rows.iter().skip(1) {
        let raw_url = row.get(u_idx).map(String::as_str).unwrap_or("");
        let username = row.get(n_idx).map(String::as_str).unwrap_or("").trim();
        let password = row.get(p_idx).map(String::as_str).unwrap_or("");
        let note = note_col
            .and_then(|c| row.get(c).map(String::as_str))
            .unwrap_or("");
        let Some(origin) = normalize_site_origin(raw_url) else {
            invalid += 1;
            continue;
        };
        if password.is_empty() {
            invalid += 1;
            continue;
        }
        if let Some(existing) = entries.iter().find(|e| {
            e.get("origin").and_then(Value::as_str) == Some(origin.as_str())
                && e.get("username").and_then(Value::as_str) == Some(username)
        }) {
            let eid = existing.get("id").and_then(Value::as_str).unwrap_or("");
            if matches!(read_secret_record(profile_id, eid), Ok(Some((ref p, _))) if p == password)
            {
                duplicates += 1;
            } else {
                conflicts += 1;
            }
            continue;
        }
        let eid = catalog::random_id()?;
        if write_secret_record(profile_id, &eid, password, note).is_err() {
            continue;
        }
        entries.push(json!({
            "id": eid,
            "origin": origin,
            "username": username,
            "createdAt": now,
            "updatedAt": now,
            "lastUsedAt": Value::Null,
        }));
        imported += 1;
    }
    vault["profiles"][profile_id]["entries"] = Value::Array(entries);
    save_vault(ctx.app, &vault)?;
    Ok(json!({
        "ok": true,
        "summary": {
            "imported": imported,
            "duplicates": duplicates,
            "conflicts": conflicts,
            "invalid": invalid,
            "undecryptable": 0,
        },
    }))
}

fn browser_passwords_import_from_browser(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(json!({
        "ok": false,
        "reason": "unavailable",
        "message": "Direct browser import requires Chromium SafeStorage decryption; export a CSV instead.",
    }))
}

fn browser_passwords_respond_save_prompt(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let prompt_id = params
        .as_ref()
        .and_then(|p| p.get("promptId"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let removed = prompt_cache()
        .lock()
        .ok()
        .and_then(|mut map| map.remove(prompt_id))
        .is_some();
    Ok(Value::Bool(removed))
}

fn browser_passwords_fill_login(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "ok": false, "reason": "unavailable" }))
}

pub const ROUTES: Routes = &[
    ("browserPasswords.getStatus", browser_passwords_get_status),
    ("browserPasswords.list", browser_passwords_list),
    (
        "browserPasswords.getEntryDetails",
        browser_passwords_get_entry_details,
    ),
    ("browserPasswords.addEntry", browser_passwords_add_entry),
    (
        "browserPasswords.updateEntry",
        browser_passwords_update_entry,
    ),
    ("browserPasswords.deleteAll", browser_passwords_delete_all),
    (
        "browserPasswords.copyPassword",
        browser_passwords_copy_password,
    ),
    (
        "browserPasswords.deleteEntry",
        browser_passwords_delete_entry,
    ),
    ("browserPasswords.listNever", browser_passwords_list_never),
    (
        "browserPasswords.removeNever",
        browser_passwords_remove_never,
    ),
    ("browserPasswords.importCsv", browser_passwords_import_csv),
    (
        "browserPasswords.importFromBrowser",
        browser_passwords_import_from_browser,
    ),
    (
        "browserPasswords.respondSavePrompt",
        browser_passwords_respond_save_prompt,
    ),
    ("browserPasswords.fillLogin", browser_passwords_fill_login),
];

#[cfg(test)]
mod tests {
    use super::{normalize_site_origin, parse_csv_rows};

    #[test]
    fn parses_csv_and_normalizes_origins() {
        let csv = "url,username,password,note\nhttps://GitHub.com/login,alice,\"s3cr3t\"\"1\",\"work\"\n";
        let rows = parse_csv_rows(csv);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1][2], "s3cr3t\"1");
        assert_eq!(
            normalize_site_origin(&rows[1][0]).as_deref(),
            Some("https://github.com")
        );
        assert!(normalize_site_origin("javascript:alert(1)").is_none());
    }
}
