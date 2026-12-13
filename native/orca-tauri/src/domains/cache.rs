use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::Value;

const GITHUB_CACHE_DOMAIN: &str = "githubCache";

fn empty_github_cache() -> Value {
    serde_json::json!({ "pr": {}, "issue": {} })
}

/// Mirrors `PersistedState['githubCache']`: `{ pr: Record<key, {data, fetchedAt}>, issue: … }`.
/// Electron keeps this in a memory-only sidecar; the host stores it as one profile-state domain
/// because the renderer treats the cache as disposable and rewrites it on every poll.
fn normalize_github_cache(cache: &Value) -> Result<Value, String> {
    let object = cache
        .as_object()
        .ok_or_else(|| "cache.setGitHub requires a cache object".to_string())?;
    let mut normalized = serde_json::Map::new();
    for key in ["pr", "issue"] {
        let entries = match object.get(key) {
            None | Some(Value::Null) => serde_json::Map::new(),
            Some(Value::Object(entries)) => entries.clone(),
            Some(_) => return Err(format!("cache.setGitHub requires '{key}' to be an object")),
        };
        normalized.insert(key.to_string(), Value::Object(entries));
    }
    Ok(Value::Object(normalized))
}

fn github_cache_get(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    match storage::read_profile_state_domain(ctx.app, GITHUB_CACHE_DOMAIN) {
        Ok(cache) => {
            // A corrupted row is disposable — the renderer re-polls and rewrites the whole cache.
            Ok(normalize_github_cache(&cache).unwrap_or(empty_github_cache()))
        }
        // A fresh profile has no cache row; Electron starts from an empty cache too.
        Err(error) if error.starts_with("missing profile state domain") => Ok(empty_github_cache()),
        Err(error) => Err(error),
    }
}

fn github_cache_set(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "cache.setGitHub requires params".to_string())?;
    let cache = params
        .get("cache")
        .ok_or_else(|| "cache.setGitHub requires a cache object".to_string())?;
    let normalized = normalize_github_cache(cache)?;

    // The renderer polls every second; rewriting an unchanged domain would bump the profile
    // revision (and rewrite every PR row) for nothing.
    if let Ok(existing) = storage::read_profile_state_domain(ctx.app, GITHUB_CACHE_DOMAIN) {
        if normalize_github_cache(&existing).is_ok_and(|current| current == normalized) {
            return Ok(Value::Null);
        }
    }

    storage::write_profile_state_domain(ctx.app, GITHUB_CACHE_DOMAIN, &normalized, None)?;
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("cache.getGitHub", github_cache_get),
    ("cache.setGitHub", github_cache_set),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_fills_missing_halves() {
        let normalized = normalize_github_cache(&serde_json::json!({ "pr": { "a": { "fetchedAt": 1.0 } } }))
            .expect("valid cache");
        assert!(normalized["pr"]["a"].is_object());
        assert_eq!(normalized["issue"], serde_json::json!({}));
    }

    #[test]
    fn normalize_rejects_non_object_halves() {
        let error = normalize_github_cache(&serde_json::json!({ "pr": [], "issue": {} }))
            .expect_err("array cache map must be rejected");
        assert!(error.contains("'pr' to be an object"), "{error}");
    }

    #[test]
    fn normalize_rejects_non_object_cache() {
        assert!(normalize_github_cache(&serde_json::json!("nope")).is_err());
    }
}
