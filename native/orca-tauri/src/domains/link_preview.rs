use super::api::{to_host_value, Ctx, Routes};
use serde_json::Value;
use std::collections::HashMap;
use std::net::IpAddr;
use std::process::Command;
use std::sync::{Mutex, OnceLock};

const MAX_CACHE_ENTRIES: usize = 128;
const CACHE_TTL_MS: u64 = 10 * 60 * 1000;

#[derive(Clone)]
struct CachedPreview {
    value: Value,
    expires_at_ms: u64,
}

static CACHE: OnceLock<Mutex<HashMap<String, CachedPreview>>> = OnceLock::new();

fn cache() -> &'static Mutex<HashMap<String, CachedPreview>> {
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || (v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64)
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || (v6.segments()[0] & 0xffc0) == 0xfe80
        }
    }
}

pub(crate) fn validate_preview_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let without_hash = trimmed.split('#').next().unwrap_or(trimmed);
    let rest = without_hash
        .strip_prefix("https://")
        .or_else(|| without_hash.strip_prefix("http://"))
        .ok_or_else(|| "linkPreview requires http or https URL".to_string())?;
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("Invalid URL authority".to_string());
    }
    let host = if authority.starts_with('[') {
        authority
            .split(']')
            .next()
            .unwrap_or("")
            .trim_start_matches('[')
    } else {
        authority.split(':').next().unwrap_or("")
    };
    let lower = host.to_ascii_lowercase();
    if lower.is_empty()
        || lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
    {
        return Err("Disallowed local host for link preview".to_string());
    }
    if let Ok(ip) = lower.parse::<IpAddr>() {
        if is_disallowed_ip(ip) {
            return Err("Disallowed private/loopback IP for link preview".to_string());
        }
    }
    Ok(without_hash.to_string())
}

fn extract_tag_attr(tag: &str, attr_name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{attr_name}=");
    let pos = lower.find(&needle)?;
    let after = tag[pos + needle.len()..].trim_start();
    let quote = after.chars().next()?;
    if quote == '"' || quote == '\'' {
        let inner = &after[1..];
        let end = inner.find(quote)?;
        Some(inner[..end].trim().to_string())
    } else {
        let end = after.find(char::is_whitespace).unwrap_or(after.len());
        Some(after[..end].trim().to_string())
    }
}

fn decode_basic_entities(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
}

pub(crate) fn extract_link_preview_from_html(url: &str, html: &str) -> Option<Value> {
    let lower = html.to_ascii_lowercase();
    let mut title: Option<String> = None;
    let mut description: Option<String> = None;
    let mut site_name: Option<String> = None;

    let mut search_from = 0usize;
    while let Some(rel_start) = lower[search_from..].find("<meta ") {
        let start = search_from + rel_start;
        let Some(rel_end) = lower[start..].find('>') else {
            break;
        };
        let end = start + rel_end;
        let tag = &html[start..=end];
        let prop = extract_tag_attr(tag, "property")
            .or_else(|| extract_tag_attr(tag, "name"))
            .map(|s| s.to_ascii_lowercase());
        if let (Some(prop_name), Some(content)) = (prop, extract_tag_attr(tag, "content")) {
            let clean = decode_basic_entities(content.trim());
            if !clean.is_empty() {
                match prop_name.as_str() {
                    "og:title" | "twitter:title" if title.is_none() => title = Some(clean),
                    "og:description" | "twitter:description" | "description"
                        if description.is_none() =>
                    {
                        description = Some(clean)
                    }
                    "og:site_name" if site_name.is_none() => site_name = Some(clean),
                    _ => {}
                }
            }
        }
        search_from = end + 1;
    }

    if title.is_none() {
        if let Some(t_start) = lower.find("<title") {
            if let Some(tag_close) = lower[t_start..].find('>') {
                let body_start = t_start + tag_close + 1;
                if let Some(t_end) = lower[body_start..].find("</title>") {
                    let raw_title = decode_basic_entities(html[body_start..body_start + t_end].trim());
                    if !raw_title.is_empty() {
                        title = Some(raw_title);
                    }
                }
            }
        }
    }

    let title = title?;
    Some(serde_json::json!({
        "kind": "page",
        "preview": {
            "url": url,
            "title": title,
            "description": description,
            "siteName": site_name,
            "imageDataUrl": null,
            "faviconDataUrl": null,
        }
    }))
}

fn fetch_link_preview_sync(url: &str) -> Value {
    let unavailable = serde_json::json!({ "kind": "unavailable" });
    let Ok(output) = Command::new("curl")
        .args([
            "-sSL",
            "--proto",
            "=http,https",
            "--proto-redir",
            "=http,https",
            "--max-redirs",
            "3",
            "--max-time",
            "5",
            "--max-filesize",
            "1048576",
            "-A",
            "OrcaLinkPreview/1.0",
            url,
        ])
        .output()
    else {
        return unavailable;
    };
    if !output.status.success() || output.stdout.is_empty() {
        return unavailable;
    }
    let html = String::from_utf8_lossy(&output.stdout);
    extract_link_preview_from_html(url, &html).unwrap_or(unavailable)
}

fn link_preview_get(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let unavailable = serde_json::json!({ "kind": "unavailable" });
    let Some(raw_url) = params
        .as_ref()
        .and_then(|v| v.get("url"))
        .and_then(Value::as_str)
    else {
        return Ok(unavailable);
    };
    let Ok(canonical_url) = validate_preview_url(raw_url) else {
        return Ok(unavailable);
    };
    let now = crate::storage::now_millis();
    if let Ok(guard) = cache().lock() {
        if let Some(hit) = guard.get(&canonical_url) {
            if hit.expires_at_ms > now {
                return Ok(hit.value.clone());
            }
        }
    }

    let result = fetch_link_preview_sync(&canonical_url);
    if let Ok(mut guard) = cache().lock() {
        if guard.len() >= MAX_CACHE_ENTRIES {
            guard.clear();
        }
        guard.insert(
            canonical_url,
            CachedPreview {
                value: result.clone(),
                expires_at_ms: now + CACHE_TTL_MS,
            },
        );
    }
    to_host_value(result)
}

pub const ROUTES: Routes = &[("linkPreview.get", link_preview_get)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_private_ips_and_parses_og_metadata() {
        assert!(validate_preview_url("http://127.0.0.1:8080/secret").is_err());
        assert!(validate_preview_url("http://192.168.1.10/").is_err());
        assert!(validate_preview_url("file:///etc/passwd").is_err());
        assert!(validate_preview_url("https://orca.dev/docs#top").is_ok());

        let html = r#"<html><head><title>Fallback</title><meta property="og:title" content="Orca &amp; Rust"><meta name="description" content="Fast terminal"></head></html>"#;
        let preview = extract_link_preview_from_html("https://orca.dev/docs", html).unwrap();
        assert_eq!(preview["kind"], "page");
        assert_eq!(preview["preview"]["title"], "Orca & Rust");
        assert_eq!(preview["preview"]["description"], "Fast terminal");
    }
}
