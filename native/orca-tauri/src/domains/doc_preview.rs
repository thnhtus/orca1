use super::api::{to_host_value, Ctx, Routes};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

#[derive(Clone)]
struct PreviewGrant {
    root: PathBuf,
    authorized_dirs: HashSet<String>,
}

static GRANTS: OnceLock<Mutex<HashMap<String, PreviewGrant>>> = OnceLock::new();

fn grants() -> &'static Mutex<HashMap<String, PreviewGrant>> {
    GRANTS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn is_valid_grant_id(grant_id: &str) -> bool {
    grant_id.len() == 32 && grant_id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn is_safe_relative_subpath(rel: &str) -> bool {
    let normalized = rel.replace('\\', "/");
    let trimmed = normalized.trim_start_matches('/');
    !trimmed.is_empty()
        && !trimmed
            .split('/')
            .any(|seg| seg == ".." || seg == "." || seg.is_empty())
}

fn new_grant_id() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| format!("generate grant id: {e}"))?;
    let mut out = String::with_capacity(32);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    Ok(out)
}

fn doc_preview_mint_grant(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "docPreview.mintGrant requires params".to_string())?;
    let root_str = params
        .get("root")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "docPreview.mintGrant requires root".to_string())?;
    let entry_rel = params
        .get("entryRelativePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "docPreview.mintGrant requires entryRelativePath".to_string())?;
    if !is_safe_relative_subpath(entry_rel) {
        return Err("Invalid docPreview entryRelativePath".to_string());
    }
    let grant_id = new_grant_id()?;
    let mut dirs = HashSet::new();
    dirs.insert(".".to_string());
    if let Ok(mut guard) = grants().lock() {
        guard.insert(
            grant_id.clone(),
            PreviewGrant {
                root: PathBuf::from(root_str),
                authorized_dirs: dirs,
            },
        );
    }
    let clean_rel = entry_rel
        .replace('\\', "/")
        .trim_start_matches('/')
        .to_string();
    let url = format!("orca-preview://{grant_id}/{clean_rel}");
    to_host_value(json!({
        "grantId": grant_id,
        "url": url,
    }))
}

fn doc_preview_revoke_grant(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(grant_id) = params
        .as_ref()
        .and_then(|v| v.get("grantId"))
        .and_then(Value::as_str)
        .filter(|id| is_valid_grant_id(id))
    else {
        return Ok(Value::Bool(false));
    };
    let removed = grants()
        .lock()
        .ok()
        .is_some_and(|mut g| g.remove(grant_id).is_some());
    Ok(Value::Bool(removed))
}

fn doc_preview_authorize_directory(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(params) = params else {
        return Ok(Value::Bool(false));
    };
    let Some(grant_id) = params
        .get("grantId")
        .and_then(Value::as_str)
        .filter(|id| is_valid_grant_id(id))
    else {
        return Ok(Value::Bool(false));
    };
    let rel = params
        .get("relativePath")
        .and_then(Value::as_str)
        .unwrap_or("");
    if !is_safe_relative_subpath(rel) {
        return Ok(Value::Bool(false));
    }
    let authorized = grants().lock().ok().is_some_and(|mut g| {
        if let Some(grant) = g.get_mut(grant_id) {
            let _ = &grant.root;
            grant.authorized_dirs.insert(rel.replace('\\', "/"));
            true
        } else {
            false
        }
    });
    Ok(Value::Bool(authorized))
}

pub const ROUTES: Routes = &[
    ("docPreview.mintGrant", doc_preview_mint_grant),
    ("docPreview.revokeGrant", doc_preview_revoke_grant),
    (
        "docPreview.authorizeDirectory",
        doc_preview_authorize_directory,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_grant_ids_and_rejects_traversal_subpaths() {
        let id = new_grant_id().unwrap();
        assert!(is_valid_grant_id(&id));
        assert!(!is_valid_grant_id("../escape"));
        assert!(is_safe_relative_subpath("docs/readme.html"));
        assert!(!is_safe_relative_subpath("../secret.html"));
    }
}
