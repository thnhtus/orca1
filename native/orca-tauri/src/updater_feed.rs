//! Update check against the published electron-updater manifests
//! (`https://github.com/<repo>/releases/download/<tag>/latest[-mac|-linux].yml`), the same feed
//! the Electron updater read (`src/main/updater/releases/updater-release-readiness.ts`).
//!
//! No HTTP client is linked into the Tauri host yet, so the manifest body is fetched by the
//! caller (curl/WebView) and this module owns the policy: which tag to look at, which manifest a
//! platform needs, how to compare versions, and what status the renderer hears.

#![allow(dead_code)] // Policy helpers land with the updater plugin and its HTTP client.

use serde_json::{json, Value};

pub const MAIN_RELEASE_REPO: &str = "stablyai/orca";
pub const HOURLY_RELEASE_REPO: &str = "stablyai/orca-hourly";
pub const DAILY_RELEASE_REPO: &str = "stablyai/orca-daily";
pub const ADHOC_RELEASE_REPO: &str = "stablyai/orca-adhoc";

/// The release channel a version belongs to, mirroring `getVersionChannel`.
pub fn version_channel(version: &str) -> &'static str {
    let normalized = version.trim().trim_start_matches(['v', 'V']);
    let lower = normalized.to_ascii_lowercase();
    if lower.contains("hourly") {
        return "hourly";
    }
    if lower.contains("daily") {
        return "daily";
    }
    if lower.contains("adhoc") {
        return "adhoc";
    }
    if normalized.contains('-') {
        "rc"
    } else {
        "stable"
    }
}

pub fn release_repo(channel: &str) -> &'static str {
    match channel {
        "hourly" => HOURLY_RELEASE_REPO,
        "daily" => DAILY_RELEASE_REPO,
        "adhoc" => ADHOC_RELEASE_REPO,
        _ => MAIN_RELEASE_REPO,
    }
}

/// `latest-mac.yml` on macOS, `latest.yml` on Windows; Linux carries one manifest per arch.
pub fn manifest_names(platform: &str, arch: &str) -> Vec<&'static str> {
    match platform {
        "darwin" => vec!["latest-mac.yml"],
        "win32" => vec!["latest.yml"],
        "linux" if arch == "x86_64" || arch == "x64" => {
            vec!["latest-linux.yml", "latest-linux-arm64.yml"]
        }
        "linux" => vec!["latest-linux-arm64.yml", "latest-linux.yml"],
        _ => Vec::new(),
    }
}

pub fn manifest_url(tag: &str, manifest: &str) -> String {
    format!(
        "https://github.com/{MAIN_RELEASE_REPO}/releases/download/{}/{manifest}",
        tag.trim()
    )
}

/// Numeric dotted versions (`1.4.214`, `V4.1.0`), prerelease parts after the core compared as
/// strings; anything unparsable sorts as equal, like `compareAppVersions`.
pub fn compare_versions(left: &str, right: &str) -> std::cmp::Ordering {
    fn parse(value: &str) -> Option<(Vec<u64>, Vec<String>)> {
        let normalized = value.trim().trim_start_matches(['v', 'V']);
        let (core, pre) = match normalized.split_once('-') {
            Some((core, pre)) => (core, pre),
            None => (normalized, ""),
        };
        let core: Vec<u64> = core
            .split('.')
            .map(|part| part.parse::<u64>().ok())
            .collect::<Option<_>>()?;
        let pre = pre
            .split('.')
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect();
        Some((core, pre))
    }
    match (parse(left), parse(right)) {
        (Some((left_core, left_pre)), Some((right_core, right_pre))) => left_core
            .cmp(&right_core)
            .then_with(|| compare_prerelease(&left_pre, &right_pre)),
        _ => std::cmp::Ordering::Equal,
    }
}

/// A release sorts after its prereleases: no prerelease part is the newest.
fn compare_prerelease(left: &[String], right: &[String]) -> std::cmp::Ordering {
    match (left.is_empty(), right.is_empty()) {
        (true, true) => std::cmp::Ordering::Equal,
        (true, false) => std::cmp::Ordering::Greater,
        (false, true) => std::cmp::Ordering::Less,
        (false, false) => {
            for (left_id, right_id) in left.iter().zip(right.iter()) {
                let ordering = match (left_id.parse::<u64>(), right_id.parse::<u64>()) {
                    (Ok(left_num), Ok(right_num)) => left_num.cmp(&right_num),
                    (Ok(_), Err(_)) => std::cmp::Ordering::Less,
                    (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
                    (Err(_), Err(_)) => left_id.cmp(right_id),
                };
                if ordering != std::cmp::Ordering::Equal {
                    return ordering;
                }
            }
            left.len().cmp(&right.len())
        }
    }
}

/// The `version:` line of an electron-updater manifest.
pub fn manifest_version(manifest: &str) -> Option<String> {
    manifest.lines().find_map(|line| {
        let value = line
            .trim()
            .strip_prefix("version:")?
            .trim()
            .trim_matches('"');
        (!value.is_empty()).then(|| value.to_string())
    })
}

/// Status for a finished check: `available` only when the manifest names a newer version.
pub fn check_status(current: &str, manifest: Option<&str>, user_initiated: bool) -> Value {
    let Some(latest) = manifest.and_then(manifest_version) else {
        return json!({
            "state": "error",
            "message": "Could not read the update manifest.",
            "failurePhase": "check",
        });
    };
    if compare_versions(&latest, current) == std::cmp::Ordering::Greater {
        json!({
            "state": "available",
            "version": latest,
            "changelog": null,
            "userInitiated": user_initiated,
        })
    } else {
        json!({ "state": "not-available", "userInitiated": user_initiated })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_like_the_electron_updater() {
        use std::cmp::Ordering;
        assert_eq!(compare_versions("1.4.214", "1.4.9"), Ordering::Greater);
        assert_eq!(compare_versions("v4.1.0", "4.1.0"), Ordering::Equal);
        assert_eq!(compare_versions("1.5.0-rc.1", "1.5.0"), Ordering::Less);
        assert_eq!(
            compare_versions("1.5.0-rc.2", "1.5.0-rc.10"),
            Ordering::Less
        );
        assert_eq!(compare_versions("garbage", "1.0.0"), Ordering::Equal);
    }

    #[test]
    fn reads_the_manifest_version_line() {
        let manifest = "version: 1.4.215\nfiles:\n  - url: Orca.dmg\npath: Orca.dmg\n";
        assert_eq!(manifest_version(manifest).as_deref(), Some("1.4.215"));
        assert_eq!(manifest_version("files: []"), None);
    }

    #[test]
    fn reports_available_only_for_a_newer_manifest() {
        assert_eq!(
            check_status("1.4.214", Some("version: 1.4.215"), true)["state"],
            "available"
        );
        assert_eq!(
            check_status("1.4.215", Some("version: 1.4.215"), false)["state"],
            "not-available"
        );
        assert_eq!(check_status("1.4.214", None, false)["state"], "error");
    }

    #[test]
    fn platform_manifests_and_channels() {
        assert_eq!(manifest_names("darwin", "aarch64"), vec!["latest-mac.yml"]);
        assert_eq!(manifest_names("win32", "x86_64"), vec!["latest.yml"]);
        assert!(manifest_names("linux", "x86_64").contains(&"latest-linux-arm64.yml"));
        assert_eq!(version_channel("1.4.214"), "stable");
        assert_eq!(version_channel("1.5.0-rc.1"), "rc");
        assert_eq!(version_channel("1.5.0-hourly.20260101"), "hourly");
        assert_eq!(release_repo("hourly"), HOURLY_RELEASE_REPO);
        assert_eq!(
            manifest_url(" v1.4.215 ", "latest-mac.yml"),
            "https://github.com/stablyai/orca/releases/download/v1.4.215/latest-mac.yml"
        );
    }
}
