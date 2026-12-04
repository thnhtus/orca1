use super::api::{Ctx, Routes};
use crate::storage;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

const SKILL_DELETE_MAX_BATCH: usize = 512;

fn cancelled_installs() -> &'static Mutex<HashSet<String>> {
    static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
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

pub fn parse_skill_frontmatter(content: &str, fallback_name: &str) -> (String, Option<String>) {
    let mut name: Option<String> = None;
    let mut description: Option<String> = None;
    let trimmed = content.trim_start();
    if let Some(rest) = trimmed.strip_prefix("---") {
        if let Some(end) = rest.find("\n---") {
            let block = &rest[..end];
            for line in block.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    let key = k.trim();
                    let val = v.trim().trim_matches('"').trim_matches('\'').trim();
                    if val.is_empty() {
                        continue;
                    }
                    if key == "name" && name.is_none() {
                        name = Some(val.to_string());
                    } else if key == "description" && description.is_none() {
                        description = Some(val.to_string());
                    }
                }
            }
        }
    }
    if name.is_none() {
        for line in content.lines() {
            let l = line.trim();
            if let Some(heading) = l.strip_prefix("# ") {
                let h = heading.trim();
                if !h.is_empty() {
                    name = Some(h.to_string());
                    break;
                }
            }
        }
    }
    (name.unwrap_or_else(|| fallback_name.to_string()), description)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

fn known_home_skill_roots(home: &Path) -> Vec<(&'static str, &'static str, &'static str, PathBuf)> {
    vec![
        (
            "claude-home",
            "Claude Code (~/.claude/skills)",
            "claude",
            home.join(".claude").join("skills"),
        ),
        (
            "codex-home",
            "Codex (~/.codex/skills)",
            "codex",
            home.join(".codex").join("skills"),
        ),
        (
            "agents-home",
            "Agent Skills (~/.agents/skills)",
            "agent-skills",
            home.join(".agents").join("skills"),
        ),
    ]
}

fn known_repo_skill_roots(cwd: &Path) -> Vec<(&'static str, &'static str, &'static str, PathBuf)> {
    vec![
        (
            "claude-repo",
            "Project Claude (.claude/skills)",
            "claude",
            cwd.join(".claude").join("skills"),
        ),
        (
            "agents-repo",
            "Project Agent Skills (.agents/skills)",
            "agent-skills",
            cwd.join(".agents").join("skills"),
        ),
    ]
}

fn allowed_delete_roots(home: &Path, cwd: Option<&Path>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = known_home_skill_roots(home)
        .into_iter()
        .map(|(_, _, _, p)| p)
        .collect();
    if let Some(c) = cwd {
        roots.extend(known_repo_skill_roots(c).into_iter().map(|(_, _, _, p)| p));
    }
    roots
        .into_iter()
        .filter_map(|p| fs::canonicalize(p).ok())
        .collect()
}

pub fn validate_skill_delete_path(
    skill_dir: &Path,
    skill_file: &Path,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf, &'static str> {
    let canonical_file = fs::canonicalize(skill_file).map_err(|_| "missing")?;
    let canonical_dir = fs::canonicalize(skill_dir).map_err(|_| "missing")?;
    let in_root = allowed_roots
        .iter()
        .any(|root| canonical_dir.starts_with(root) && canonical_dir != *root);
    if !in_root || !canonical_file.starts_with(&canonical_dir) {
        return Err("unowned");
    }
    Ok(canonical_dir)
}

fn skills_discover(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let cwd = params
        .as_ref()
        .and_then(|p| p.get("cwd"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let Some(home) = home_dir() else {
        return Ok(json!({
            "skills": [],
            "sources": [],
            "scannedAt": now_epoch_ms(),
        }));
    };

    let mut roots: Vec<(&str, &str, &str, &str, PathBuf)> = known_home_skill_roots(&home)
        .into_iter()
        .map(|(id, label, prov, p)| (id, label, prov, "home", p))
        .collect();
    if let Some(ref c) = cwd {
        for (id, label, prov, p) in known_repo_skill_roots(c) {
            roots.push((id, label, prov, "repo", p));
        }
    }

    let mut sources = Vec::new();
    let mut by_canonical: HashMap<String, Value> = HashMap::new();

    for (source_id, label, provider, kind, root_path) in roots {
        let exists = root_path.is_dir();
        let owner = if provider == "agent-skills" {
            Value::Null
        } else {
            Value::String(provider.to_string())
        };
        sources.push(json!({
            "id": source_id,
            "label": label,
            "path": root_path.to_string_lossy().to_string(),
            "sourceKind": kind,
            "providers": [provider],
            "owner": owner,
            "exists": exists,
        }));
        if !exists {
            continue;
        }
        let Ok(entries) = fs::read_dir(&root_path) else {
            continue;
        };
        for entry in entries.flatten() {
            let dir_path = entry.path();
            if !dir_path.is_dir() {
                continue;
            }
            let skill_file = dir_path.join("SKILL.md");
            if !skill_file.is_file() {
                continue;
            }
            let Ok(content) = fs::read_to_string(&skill_file) else {
                continue;
            };
            let folder_name = dir_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "skill".to_string());
            let (name, description) = parse_skill_frontmatter(&content, &folder_name);
            let canonical_key = fs::canonicalize(&skill_file)
                .unwrap_or_else(|_| skill_file.clone())
                .to_string_lossy()
                .to_string();
            let updated_at = fs::metadata(&skill_file)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64);
            let root_str = root_path.to_string_lossy().to_string();

            if let Some(existing) = by_canonical.get_mut(&canonical_key) {
                if let Some(provs) = existing["providers"].as_array_mut() {
                    if !provs.iter().any(|p| p.as_str() == Some(provider)) {
                        provs.push(Value::String(provider.to_string()));
                    }
                }
                if let Some(rp) = existing["rootPaths"].as_array_mut() {
                    if !rp.iter().any(|p| p.as_str() == Some(root_str.as_str())) {
                        rp.push(Value::String(root_str));
                    }
                }
            } else {
                let id = sha256_hex(canonical_key.as_bytes())[..16].to_string();
                by_canonical.insert(
                    canonical_key,
                    json!({
                        "id": id,
                        "name": name,
                        "description": description,
                        "providers": [provider],
                        "sourceKind": kind,
                        "sourceLabel": label,
                        "rootPath": root_str,
                        "rootPaths": [root_str],
                        "directoryPath": dir_path.to_string_lossy().to_string(),
                        "skillFilePath": skill_file.to_string_lossy().to_string(),
                        "installed": true,
                        "updatedAt": updated_at,
                    }),
                );
            }
        }
    }

    let mut skills: Vec<Value> = by_canonical.into_values().collect();
    skills.sort_by(|a, b| {
        let an = a.get("name").and_then(Value::as_str).unwrap_or("");
        let bn = b.get("name").and_then(Value::as_str).unwrap_or("");
        an.cmp(bn)
    });

    Ok(json!({
        "skills": skills,
        "sources": sources,
        "scannedAt": now_epoch_ms(),
    }))
}

fn skills_bundled_plan(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let home = home_dir()
        .map(|h| h.to_string_lossy().to_string())
        .unwrap_or_default();
    let skills = json!([]);
    let digest = sha256_hex(skills.to_string().as_bytes());
    Ok(json!({
        "scope": "global",
        "homeDirectory": home,
        "skills": skills,
        "planDigest": digest,
    }))
}

fn skills_bundled_execute(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "scope": "global",
        "skills": [],
    }))
}

fn skills_bundled_auto_update(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "scope": "global",
        "skills": [],
    }))
}

fn unconfigured_cloud_op(message: &str) -> Value {
    json!({
        "status": "unconfigured",
        "message": message,
    })
}

fn skills_prepare_share(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Err("Sign in to your Orca account to share skills.".to_string())
}

fn skills_publish_share(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(unconfigured_cloud_op(
        "Sign in to your Orca account to publish skills.",
    ))
}

fn skills_cancel_share(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn skills_release_share(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn skills_resolve_share(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(unconfigured_cloud_op(
        "Sign in to your Orca account to resolve shared skills.",
    ))
}

fn skills_install_share(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(unconfigured_cloud_op(
        "Sign in to your Orca account to install shared skills.",
    ))
}

fn skills_install_bundle_share(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(unconfigured_cloud_op(
        "Sign in to your Orca account to install skill bundles.",
    ))
}

fn skills_install_bundle_package_version(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(unconfigured_cloud_op(
        "Sign in to your Orca account to install skill bundles.",
    ))
}

fn skills_install_package_version(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(unconfigured_cloud_op(
        "Sign in to your Orca account to install skill packages.",
    ))
}

fn skills_cancel_install(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let op_id = params
        .as_ref()
        .and_then(|p| p.get("operationId"))
        .and_then(Value::as_str);
    if let Some(id) = op_id {
        if let Ok(mut set) = cancelled_installs().lock() {
            set.insert(id.to_string());
        }
        return Ok(json!({ "cancelled": true }));
    }
    Ok(json!({ "cancelled": false }))
}

fn skills_preview_install(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "status": "unsupported",
        "message": "Skill package install preview requires an active Orca cloud session.",
    }))
}

fn skills_preview_bundle_install(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "status": "unsupported",
        "message": "Skill bundle install preview requires an active Orca cloud session.",
    }))
}

fn skills_remove_install(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let name = params
        .as_ref()
        .and_then(|p| p.get("name"))
        .and_then(Value::as_str)
        .ok_or("name is required")?;
    let _ = name;
    Ok(json!({
        "status": "unsupported",
        "message": "Managed skill removal is not active for this installation.",
    }))
}

fn skills_delete_supported(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Bool(true))
}

fn skills_preview_delete(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let req = params.ok_or("skills.previewDelete requires request")?;
    let operation_id = req
        .get("operationId")
        .and_then(Value::as_str)
        .unwrap_or("op");
    let cwd = req
        .get("target")
        .and_then(|t| t.get("cwd"))
        .and_then(Value::as_str)
        .map(Path::new);
    let home = home_dir().unwrap_or_else(|| PathBuf::from("."));
    let roots = allowed_delete_roots(&home, cwd);
    let skills = req
        .get("skills")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut plan_entries = Vec::new();
    for item in skills.into_iter().take(SKILL_DELETE_MAX_BATCH) {
        let id = item.get("id").and_then(Value::as_str).unwrap_or("");
        let name = item.get("name").and_then(Value::as_str).unwrap_or("");
        let dir_path = item
            .get("directoryPath")
            .and_then(Value::as_str)
            .unwrap_or("");
        let file_path = item
            .get("skillFilePath")
            .and_then(Value::as_str)
            .unwrap_or("");
        match validate_skill_delete_path(Path::new(dir_path), Path::new(file_path), &roots) {
            Ok(canonical_dir) => {
                plan_entries.push(json!({
                    "id": id,
                    "name": name,
                    "canonicalPath": file_path,
                    "placements": [{
                        "path": canonical_dir.to_string_lossy().to_string(),
                        "kind": "canonical",
                        "rootLabel": "Skills",
                    }],
                }));
            }
            Err(blocked) => {
                plan_entries.push(json!({
                    "id": id,
                    "name": name,
                    "canonicalPath": file_path,
                    "placements": [],
                    "blocked": blocked,
                }));
            }
        }
    }

    Ok(json!({
        "operationId": operation_id,
        "skills": plan_entries,
    }))
}

fn skills_delete(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let req = params.ok_or("skills.delete requires request")?;
    let operation_id = req
        .get("operationId")
        .and_then(Value::as_str)
        .unwrap_or("op");
    let cwd = req
        .get("target")
        .and_then(|t| t.get("cwd"))
        .and_then(Value::as_str)
        .map(Path::new);
    let home = home_dir().unwrap_or_else(|| PathBuf::from("."));
    let roots = allowed_delete_roots(&home, cwd);
    let skills = req
        .get("skills")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut entries = Vec::new();
    for item in skills.into_iter().take(SKILL_DELETE_MAX_BATCH) {
        let id = item.get("id").and_then(Value::as_str).unwrap_or("");
        let name = item.get("name").and_then(Value::as_str).unwrap_or("");
        let dir_path = item
            .get("directoryPath")
            .and_then(Value::as_str)
            .unwrap_or("");
        let file_path = item
            .get("skillFilePath")
            .and_then(Value::as_str)
            .unwrap_or("");
        match validate_skill_delete_path(Path::new(dir_path), Path::new(file_path), &roots) {
            Ok(canonical_dir) => match fs::remove_dir_all(&canonical_dir) {
                Ok(()) => entries.push(json!({
                    "id": id,
                    "name": name,
                    "status": "deleted",
                    "removedPaths": [canonical_dir.to_string_lossy().to_string()],
                })),
                Err(_) => entries.push(json!({
                    "id": id,
                    "name": name,
                    "status": "failed",
                    "removedPaths": [],
                })),
            },
            Err(blocked) => entries.push(json!({
                "id": id,
                "name": name,
                "status": "skipped",
                "blocked": blocked,
                "removedPaths": [],
            })),
        }
    }
    Ok(json!({
        "operationId": operation_id,
        "skills": entries,
    }))
}

fn skills_list_managed_installs(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let items = storage::read_optional_profile_state_domain(ctx.app, "managedSkillInstalls")?
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    Ok(json!({ "status": "ok", "value": items }))
}

fn skills_get_package(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(unconfigured_cloud_op(
        "Sign in to your Orca account to view skill packages.",
    ))
}

fn skills_list_owned_shares(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(unconfigured_cloud_op(
        "Sign in to your Orca account to view shared skills.",
    ))
}

fn skills_revoke_share(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(unconfigured_cloud_op(
        "Sign in to your Orca account to manage shared skills.",
    ))
}

fn skills_delete_package(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(unconfigured_cloud_op(
        "Sign in to your Orca account to delete skill packages.",
    ))
}

fn skills_list_wsl_distros(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    if !cfg!(windows) {
        return Ok(Value::Array(Vec::new()));
    }
    let output = std::process::Command::new("wsl.exe")
        .args(["--list", "--quiet"])
        .output();
    let Ok(out) = output else {
        return Ok(Value::Array(Vec::new()));
    };
    if !out.status.success() {
        return Ok(Value::Array(Vec::new()));
    }
    let text = String::from_utf8_lossy(&out.stdout).replace('\0', "");
    let distros: Vec<Value> = text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| Value::String(s.to_string()))
        .collect();
    Ok(Value::Array(distros))
}

pub const ROUTES: Routes = &[
    ("skills.discover", skills_discover),
    ("skills.bundledPlan", skills_bundled_plan),
    ("skills.bundledExecute", skills_bundled_execute),
    ("skills.bundledAutoUpdate", skills_bundled_auto_update),
    ("skills.prepareShare", skills_prepare_share),
    ("skills.publishShare", skills_publish_share),
    ("skills.cancelShare", skills_cancel_share),
    ("skills.releaseShare", skills_release_share),
    ("skills.resolveShare", skills_resolve_share),
    ("skills.installShare", skills_install_share),
    ("skills.installBundleShare", skills_install_bundle_share),
    (
        "skills.installBundlePackageVersion",
        skills_install_bundle_package_version,
    ),
    ("skills.installPackageVersion", skills_install_package_version),
    ("skills.cancelInstall", skills_cancel_install),
    ("skills.previewInstall", skills_preview_install),
    ("skills.previewBundleInstall", skills_preview_bundle_install),
    ("skills.removeInstall", skills_remove_install),
    ("skills.deleteSupported", skills_delete_supported),
    ("skills.previewDelete", skills_preview_delete),
    ("skills.delete", skills_delete),
    ("skills.listManagedInstalls", skills_list_managed_installs),
    ("skills.getPackage", skills_get_package),
    ("skills.listOwnedShares", skills_list_owned_shares),
    ("skills.revokeShare", skills_revoke_share),
    ("skills.deletePackage", skills_delete_package),
    ("skills.listWslDistros", skills_list_wsl_distros),
];

#[cfg(test)]
mod tests {
    use super::{parse_skill_frontmatter, validate_skill_delete_path};
    use std::fs;

    #[test]
    fn parses_skill_frontmatter_and_rejects_unowned_delete_targets() {
        let md = "---\nname: \"my-skill\"\ndescription: Useful workflow\n---\n# Ignored\n";
        let (name, desc) = parse_skill_frontmatter(md, "fallback");
        assert_eq!(name, "my-skill");
        assert_eq!(desc.as_deref(), Some("Useful workflow"));

        let base = std::env::temp_dir().join(format!("orca-skill-sec-{}", std::process::id()));
        let root = base.join(".claude").join("skills");
        let valid_dir = root.join("demo");
        let outside_dir = base.join("outside");
        fs::create_dir_all(&valid_dir).unwrap();
        fs::create_dir_all(&outside_dir).unwrap();
        let valid_file = valid_dir.join("SKILL.md");
        let outside_file = outside_dir.join("SKILL.md");
        fs::write(&valid_file, md).unwrap();
        fs::write(&outside_file, md).unwrap();

        let roots = vec![fs::canonicalize(&root).unwrap()];
        assert!(validate_skill_delete_path(&valid_dir, &valid_file, &roots).is_ok());
        assert_eq!(
            validate_skill_delete_path(&outside_dir, &outside_file, &roots),
            Err("unowned")
        );
        // Deleting the root folder itself must never be permitted.
        assert_eq!(
            validate_skill_delete_path(&root, &valid_file, &roots),
            Err("unowned")
        );

        let _ = fs::remove_dir_all(&base);
    }
}
