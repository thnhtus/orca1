use super::api::{Ctx, Routes};
use super::profile_catalog as catalog;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const MAX_ORCA_YAML_BYTES: u64 = 256 * 1024;
const MAX_IMPORT_BYTES: u64 = 512 * 1024;
const MAX_SHARED_DIRECTORIES: usize = 100;

fn resolve_repo_row(ctx: &Ctx<'_>, repo_id: &str, host_id: Option<&str>) -> Option<Value> {
    let target_host = host_id
        .map(str::trim)
        .filter(|h| !h.is_empty())
        .unwrap_or(catalog::LOCAL_EXECUTION_HOST_ID);
    let repos = catalog::read_rows(ctx.app, "repos").ok()?;
    for repo in repos {
        if repo.get("id").and_then(Value::as_str) == Some(repo_id)
            && catalog::repo_execution_host_id(&repo) == target_host
        {
            return Some(repo);
        }
    }
    let folders = catalog::read_rows(ctx.app, "folderWorkspaces").ok()?;
    folders.into_iter().find(|folder| {
        folder.get("id").and_then(Value::as_str) == Some(repo_id)
            && catalog::repo_execution_host_id(folder) == target_host
    })
}

fn repo_exists_any_host(ctx: &Ctx<'_>, repo_id: &str) -> bool {
    let in_repos = catalog::read_rows(ctx.app, "repos")
        .unwrap_or_default()
        .iter()
        .any(|r| r.get("id").and_then(Value::as_str) == Some(repo_id));
    if in_repos {
        return true;
    }
    catalog::read_rows(ctx.app, "folderWorkspaces")
        .unwrap_or_default()
        .iter()
        .any(|f| f.get("id").and_then(Value::as_str) == Some(repo_id))
}

fn repo_path_and_kind(row: &Value) -> (Option<String>, bool) {
    if let Some(folder_path) = row.get("folderPath").and_then(Value::as_str) {
        return (Some(folder_path.to_string()), true);
    }
    let is_folder = row.get("kind").and_then(Value::as_str) == Some("folder");
    (
        row.get("path").and_then(Value::as_str).map(str::to_string),
        is_folder,
    )
}

fn is_ssh_repo(row: &Value) -> bool {
    catalog::repo_execution_host_id(row).starts_with("ssh:")
        || row
            .get("sshTargetId")
            .and_then(Value::as_str)
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
}

/// Strip matching surrounding quotes from a YAML scalar if present.
fn unquote_yaml_scalar(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        return trimmed[1..trimmed.len() - 1].to_string();
    }
    trimmed.to_string()
}

fn collect_indented_block(lines: &[&str], start_idx: usize, base_indent: usize) -> (String, usize) {
    let mut collected = Vec::new();
    let mut block_indent: Option<usize> = None;
    let mut idx = start_idx;
    while idx < lines.len() {
        let line = lines[idx];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            collected.push(String::new());
            idx += 1;
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent <= base_indent {
            break;
        }
        let eff_indent = *block_indent.get_or_insert(indent);
        if line.len() >= eff_indent {
            collected.push(line[eff_indent..].to_string());
        } else {
            collected.push(trimmed.to_string());
        }
        idx += 1;
    }
    while collected.last().map(|s| s.is_empty()).unwrap_or(false) {
        collected.pop();
    }
    (collected.join("\n"), idx)
}

fn parse_orca_yaml_value(content: &str, is_folder: bool) -> (Option<Value>, bool) {
    let recognized: HashSet<&str> = [
        "scripts",
        "setupAgentStartupPolicy",
        "issueCommand",
        "defaultTabs",
        "environmentRecipes",
        "worktree",
    ]
    .into_iter()
    .collect();

    let lines: Vec<&str> = content.lines().collect();
    let mut has_unrecognized = false;
    let mut setup_script: Option<String> = None;
    let mut archive_script: Option<String> = None;
    let mut setup_agent_startup_policy: Option<String> = None;
    let mut issue_command: Option<String> = None;
    let mut shared_directories: Vec<String> = Vec::new();
    let mut default_tabs: Vec<Value> = Vec::new();

    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            i += 1;
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent == 0 {
            if let Some((raw_key, raw_rest)) = trimmed.split_once(':') {
                let key = raw_key.trim();
                let rest = raw_rest.trim();
                if !recognized.contains(key) {
                    has_unrecognized = true;
                }
                match key {
                    "setupAgentStartupPolicy" => {
                        let val = unquote_yaml_scalar(rest);
                        if val == "start-immediately" || val == "wait-for-setup" {
                            setup_agent_startup_policy = Some(val);
                        }
                        i += 1;
                    }
                    "issueCommand" => {
                        if rest == "|" || rest == ">" || rest == "|-" || rest == ">-" {
                            let (block, next) = collect_indented_block(&lines, i + 1, 0);
                            if !block.trim().is_empty() {
                                issue_command = Some(block);
                            }
                            i = next;
                        } else {
                            let val = unquote_yaml_scalar(rest);
                            if !val.is_empty() {
                                issue_command = Some(val);
                            }
                            i += 1;
                        }
                    }
                    "scripts" => {
                        i += 1;
                        while i < lines.len() {
                            let sub = lines[i];
                            let sub_trim = sub.trim();
                            if sub_trim.is_empty() || sub_trim.starts_with('#') {
                                i += 1;
                                continue;
                            }
                            let sub_indent = sub.len() - sub.trim_start().len();
                            if sub_indent == 0 {
                                break;
                            }
                            if let Some((sk, sv)) = sub_trim.split_once(':') {
                                let sk = sk.trim();
                                let sv = sv.trim();
                                let value = if sv == "|" || sv == ">" || sv == "|-" || sv == ">-" {
                                    let (blk, next) = collect_indented_block(&lines, i + 1, sub_indent);
                                    i = next;
                                    blk
                                } else {
                                    i += 1;
                                    unquote_yaml_scalar(sv)
                                };
                                if !value.trim().is_empty() {
                                    if sk == "setup" {
                                        setup_script = Some(value);
                                    } else if sk == "archive" {
                                        archive_script = Some(value);
                                    }
                                }
                            } else {
                                i += 1;
                            }
                        }
                    }
                    "worktree" => {
                        i += 1;
                        let mut in_shared = false;
                        while i < lines.len() {
                            let sub = lines[i];
                            let sub_trim = sub.trim();
                            if sub_trim.is_empty() || sub_trim.starts_with('#') {
                                i += 1;
                                continue;
                            }
                            let sub_indent = sub.len() - sub.trim_start().len();
                            if sub_indent == 0 {
                                break;
                            }
                            if sub_trim.starts_with("sharedDirectories:") {
                                in_shared = true;
                                i += 1;
                                continue;
                            }
                            if in_shared {
                                if let Some(item) = sub_trim.strip_prefix('-') {
                                    let val = unquote_yaml_scalar(item)
                                        .replace('\\', "/")
                                        .trim_start_matches("./")
                                        .trim_end_matches('/')
                                        .to_string();
                                    if !val.is_empty()
                                        && !val.starts_with('/')
                                        && !val.split('/').any(|s| s == ".." || s == "." || s.is_empty() || s == ".git")
                                        && shared_directories.len() < MAX_SHARED_DIRECTORIES
                                        && !shared_directories.contains(&val)
                                    {
                                        shared_directories.push(val);
                                    }
                                } else if sub_trim.contains(':') {
                                    in_shared = false;
                                }
                            }
                            i += 1;
                        }
                    }
                    "defaultTabs" => {
                        i += 1;
                        let mut current: Option<serde_json::Map<String, Value>> = None;
                        while i < lines.len() {
                            let sub = lines[i];
                            let sub_trim = sub.trim();
                            if sub_trim.is_empty() || sub_trim.starts_with('#') {
                                i += 1;
                                continue;
                            }
                            let sub_indent = sub.len() - sub.trim_start().len();
                            if sub_indent == 0 {
                                break;
                            }
                            if let Some(after_dash) = sub_trim.strip_prefix('-') {
                                if let Some(prev) = current.take() {
                                    if !prev.is_empty() {
                                        default_tabs.push(Value::Object(prev));
                                    }
                                }
                                let mut map = serde_json::Map::new();
                                if let Some((tk, tv)) = after_dash.trim().split_once(':') {
                                    let k = tk.trim();
                                    let v = unquote_yaml_scalar(tv);
                                    if !v.is_empty() && (k == "title" || k == "color" || k == "command") {
                                        map.insert(k.to_string(), Value::String(v));
                                    }
                                }
                                current = Some(map);
                            } else if let Some((tk, tv)) = sub_trim.split_once(':') {
                                let k = tk.trim();
                                let v = unquote_yaml_scalar(tv);
                                if let Some(ref mut map) = current {
                                    if !v.is_empty() && (k == "title" || k == "color" || k == "command") {
                                        map.insert(k.to_string(), Value::String(v));
                                    }
                                }
                            }
                            i += 1;
                        }
                        if let Some(prev) = current.take() {
                            if !prev.is_empty() {
                                default_tabs.push(Value::Object(prev));
                            }
                        }
                    }
                    _ => {
                        i += 1;
                    }
                }
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }

    let mut scripts = serde_json::Map::new();
    if let Some(s) = setup_script {
        scripts.insert("setup".to_string(), Value::String(s));
    }
    if let Some(a) = archive_script {
        scripts.insert("archive".to_string(), Value::String(a));
    }

    let mut hooks_map = serde_json::Map::new();
    hooks_map.insert("scripts".to_string(), Value::Object(scripts.clone()));
    if !is_folder {
        if let Some(policy) = setup_agent_startup_policy.clone() {
            hooks_map.insert("setupAgentStartupPolicy".to_string(), Value::String(policy));
        }
        if let Some(cmd) = issue_command.clone() {
            hooks_map.insert("issueCommand".to_string(), Value::String(cmd));
        }
        if !shared_directories.is_empty() {
            hooks_map.insert(
                "worktree".to_string(),
                json!({ "sharedDirectories": shared_directories }),
            );
        }
    }
    if !default_tabs.is_empty() {
        hooks_map.insert("defaultTabs".to_string(), Value::Array(default_tabs));
    }

    let has_meaningful = !scripts.is_empty()
        || (!is_folder
            && (setup_agent_startup_policy.is_some()
                || issue_command.is_some()
                || !shared_directories.is_empty()))
        || hooks_map.contains_key("defaultTabs");

    if !has_meaningful {
        return (None, has_unrecognized);
    }
    (Some(Value::Object(hooks_map)), has_unrecognized)
}

fn read_bounded_utf8(path: &Path, max_bytes: u64) -> Option<String> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > max_bytes {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn hooks_check(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or("hooks.check requires params")?;
    let repo_id = params
        .get("repoId")
        .and_then(Value::as_str)
        .ok_or("repoId is required")?;
    let host_id = params.get("hostId").and_then(Value::as_str);
    let background = params
        .get("background")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let Some(repo) = resolve_repo_row(ctx, repo_id, host_id) else {
        let status = if host_id.is_some() || repo_exists_any_host(ctx, repo_id) {
            "error"
        } else {
            "ok"
        };
        return Ok(json!({
            "status": status,
            "hasHooks": false,
            "hooks": Value::Null,
            "mayNeedUpdate": false,
        }));
    };

    let (repo_path_opt, is_folder) = repo_path_and_kind(&repo);
    if is_folder && catalog::repo_execution_host_id(&repo) != catalog::LOCAL_EXECUTION_HOST_ID {
        return Ok(json!({
            "status": "ok",
            "hasHooks": false,
            "hooks": Value::Null,
            "mayNeedUpdate": false,
        }));
    }
    if is_ssh_repo(&repo) {
        return Ok(json!({
            "status": "error",
            "hasHooks": false,
            "hooks": Value::Null,
            "mayNeedUpdate": false,
        }));
    }

    let Some(repo_path) = repo_path_opt else {
        return Ok(json!({
            "status": "ok",
            "hasHooks": false,
            "hooks": Value::Null,
            "mayNeedUpdate": false,
        }));
    };

    let _ = background;
    // Check git ref source if createSource specifies a ref or branch on non-background checks.
    if let Some(create_source) = params.get("createSource").filter(|_| !background) {
        let ref_spec = create_source
            .get("ref")
            .or_else(|| create_source.get("branch"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if let Some(git_ref) = ref_spec {
            if let Ok(output) = Command::new("git")
                .args(["-C", &repo_path, "show", &format!("{git_ref}:orca.yaml")])
                .output()
            {
                if output.status.success() {
                    if let Ok(content) = String::from_utf8(output.stdout) {
                        let (hooks, _) = parse_orca_yaml_value(&content, is_folder);
                        return Ok(json!({
                            "status": "ok",
                            "hasHooks": hooks.is_some(),
                            "hooks": hooks,
                            "mayNeedUpdate": false,
                        }));
                    }
                }
            }
        }
    }

    let yaml_path = PathBuf::from(&repo_path).join("orca.yaml");
    let Some(content) = read_bounded_utf8(&yaml_path, MAX_ORCA_YAML_BYTES) else {
        return Ok(json!({
            "status": "ok",
            "hasHooks": yaml_path.exists(),
            "hooks": Value::Null,
            "mayNeedUpdate": false,
        }));
    };

    let (hooks, unrecognized) = parse_orca_yaml_value(&content, is_folder);
    let may_need_update = hooks.is_none() && unrecognized;
    Ok(json!({
        "status": "ok",
        "hasHooks": true,
        "hooks": hooks,
        "mayNeedUpdate": may_need_update,
    }))
}

fn json_command_string(val: Option<&Value>) -> Option<String> {
    match val {
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        Some(Value::Array(arr)) => {
            let parts: Vec<&str> = arr
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect();
            (!parts.is_empty()).then(|| parts.join("\n"))
        }
        _ => None,
    }
}

fn hooks_inspect_setup_script_imports(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let params = params.ok_or("hooks.inspectSetupScriptImports requires params")?;
    let repo_id = params
        .get("repoId")
        .and_then(Value::as_str)
        .ok_or("repoId is required")?;
    let host_id = params.get("hostId").and_then(Value::as_str);

    let Some(repo) = resolve_repo_row(ctx, repo_id, host_id) else {
        return Ok(Value::Array(Vec::new()));
    };
    let (repo_path_opt, is_folder) = repo_path_and_kind(&repo);
    if is_folder || is_ssh_repo(&repo) {
        return Ok(Value::Array(Vec::new()));
    }
    let Some(repo_path) = repo_path_opt else {
        return Ok(Value::Array(Vec::new()));
    };
    let root = PathBuf::from(&repo_path);
    let mut candidates = Vec::new();

    // 1. Superset (.superset/config.json + optional .superset/config.local.json)
    if let Some(text) = read_bounded_utf8(&root.join(".superset/config.json"), MAX_IMPORT_BYTES) {
        if let Ok(Value::Object(cfg)) = serde_json::from_str::<Value>(&text) {
            let mut files = vec![".superset/config.json".to_string()];
            let mut setup = json_command_string(cfg.get("setup"));
            let archive = json_command_string(cfg.get("teardown"));
            if let Some(local_text) =
                read_bounded_utf8(&root.join(".superset/config.local.json"), MAX_IMPORT_BYTES)
            {
                if let Ok(Value::Object(local_cfg)) = serde_json::from_str::<Value>(&local_text) {
                    files.push(".superset/config.local.json".to_string());
                    if let Some(local_setup) = json_command_string(local_cfg.get("setup")) {
                        setup = Some(local_setup);
                    }
                }
            }
            if let Some(setup_cmd) = setup {
                let mut item = json!({
                    "provider": "superset",
                    "label": "Superset",
                    "files": files,
                    "setup": setup_cmd,
                });
                if let Some(arch) = archive {
                    item.as_object_mut()
                        .unwrap()
                        .insert("archive".to_string(), Value::String(arch));
                }
                candidates.push(item);
            }
        }
    }

    // 2. Conductor (conductor.json)
    if let Some(text) = read_bounded_utf8(&root.join("conductor.json"), MAX_IMPORT_BYTES) {
        if let Ok(Value::Object(cfg)) = serde_json::from_str::<Value>(&text) {
            let scripts = cfg.get("scripts").and_then(Value::as_object);
            let setup = json_command_string(scripts.and_then(|s| s.get("setup")));
            let archive = json_command_string(scripts.and_then(|s| s.get("archive")));
            if let Some(setup_cmd) = setup {
                let mut item = json!({
                    "provider": "conductor",
                    "label": "Conductor",
                    "files": ["conductor.json"],
                    "setup": setup_cmd,
                });
                if let Some(arch) = archive {
                    item.as_object_mut()
                        .unwrap()
                        .insert("archive".to_string(), Value::String(arch));
                }
                candidates.push(item);
            }
        }
    }

    // 3. Cursor (.cursor/environment.json)
    if let Some(text) = read_bounded_utf8(&root.join(".cursor/environment.json"), MAX_IMPORT_BYTES) {
        if let Ok(Value::Object(cfg)) = serde_json::from_str::<Value>(&text) {
            if let Some(install_cmd) = json_command_string(cfg.get("install")) {
                candidates.push(json!({
                    "provider": "cursor",
                    "label": "Cursor",
                    "files": [".cursor/environment.json"],
                    "setup": install_cmd,
                }));
            }
        }
    }

    // 4. Package manager fallback when package.json & lockfile exist
    if root.join("package.json").is_file() {
        let pm = if root.join("pnpm-lock.yaml").is_file() {
            Some(("pnpm install --frozen-lockfile", "pnpm-lock.yaml"))
        } else if root.join("yarn.lock").is_file() {
            Some(("yarn install --frozen-lockfile", "yarn.lock"))
        } else if root.join("bun.lockb").is_file() {
            Some(("bun install --frozen-lockfile", "bun.lockb"))
        } else if root.join("bun.lock").is_file() {
            Some(("bun install --frozen-lockfile", "bun.lock"))
        } else if root.join("package-lock.json").is_file() {
            Some(("npm ci", "package-lock.json"))
        } else {
            None
        };
        if let Some((cmd, lock)) = pm {
            candidates.push(json!({
                "provider": "package-manager",
                "label": "Package Manager",
                "files": ["package.json", lock],
                "setup": cmd,
            }));
        }
    }

    // 5. Devcontainer (.devcontainer/devcontainer.json)
    if let Some(text) =
        read_bounded_utf8(&root.join(".devcontainer/devcontainer.json"), MAX_IMPORT_BYTES)
    {
        if let Ok(Value::Object(cfg)) = serde_json::from_str::<Value>(&text) {
            let cmd = json_command_string(cfg.get("postCreateCommand"))
                .or_else(|| json_command_string(cfg.get("onCreateCommand")));
            if let Some(setup_cmd) = cmd {
                candidates.push(json!({
                    "provider": "devcontainer",
                    "label": "Dev Container",
                    "files": [".devcontainer/devcontainer.json"],
                    "setup": setup_cmd,
                }));
            }
        }
    }

    Ok(Value::Array(candidates))
}

fn hooks_read_issue_command(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or("hooks.readIssueCommand requires params")?;
    let repo_id = params
        .get("repoId")
        .and_then(Value::as_str)
        .ok_or("repoId is required")?;
    let host_id = params.get("hostId").and_then(Value::as_str);
    let wake = params
        .get("wakeWslDistro")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let Some(repo) = resolve_repo_row(ctx, repo_id, host_id) else {
        return Ok(json!({
            "status": "ok",
            "localContent": Value::Null,
            "sharedContent": Value::Null,
            "effectiveContent": Value::Null,
            "localFilePath": "",
            "source": "none",
        }));
    };
    let (repo_path_opt, is_folder) = repo_path_and_kind(&repo);
    if is_folder || repo_path_opt.is_none() {
        return Ok(json!({
            "status": "ok",
            "localContent": Value::Null,
            "sharedContent": Value::Null,
            "effectiveContent": Value::Null,
            "localFilePath": "",
            "source": "none",
        }));
    }
    let repo_path = repo_path_opt.unwrap();
    let local_file = PathBuf::from(&repo_path).join(".orca").join("issue-command");
    let local_file_str = local_file.to_string_lossy().to_string();

    if is_ssh_repo(&repo) {
        return Ok(json!({
            "status": "error",
            "localContent": Value::Null,
            "sharedContent": Value::Null,
            "effectiveContent": Value::Null,
            "localFilePath": local_file_str,
            "source": "none",
        }));
    }

    let local_content = fs::read_to_string(&local_file)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let shared_content = read_bounded_utf8(&PathBuf::from(&repo_path).join("orca.yaml"), MAX_ORCA_YAML_BYTES)
        .and_then(|c| parse_orca_yaml_value(&c, false).0)
        .and_then(|v| {
            v.get("issueCommand")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
        });

    let source = if local_content.is_some() {
        "local"
    } else if shared_content.is_some() {
        "shared"
    } else {
        "none"
    };
    let effective_content = local_content.clone().or_else(|| shared_content.clone());

    let mut result = json!({
        "status": "ok",
        "localContent": local_content,
        "sharedContent": shared_content,
        "effectiveContent": effective_content,
        "localFilePath": local_file_str,
        "source": source,
    });

    if source == "local" && wake {
        let tracked = Command::new("git")
            .args([
                "-C",
                &repo_path,
                "ls-files",
                "--error-unmatch",
                ".orca/issue-command",
            ])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !tracked {
            result
                .as_object_mut()
                .unwrap()
                .insert("localUntracked".to_string(), Value::Bool(true));
        }
    }

    Ok(result)
}

fn hooks_write_issue_command(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or("hooks.writeIssueCommand requires params")?;
    let repo_id = params
        .get("repoId")
        .and_then(Value::as_str)
        .ok_or("repoId is required")?;
    let content = params
        .get("content")
        .and_then(Value::as_str)
        .ok_or("content is required")?;
    let host_id = params.get("hostId").and_then(Value::as_str);

    let Some(repo) = resolve_repo_row(ctx, repo_id, host_id) else {
        return Ok(Value::Null);
    };
    let (repo_path_opt, is_folder) = repo_path_and_kind(&repo);
    if is_folder {
        return Ok(Value::Null);
    }
    if is_ssh_repo(&repo) {
        return Err("Remote filesystem unavailable. Reconnect the SSH target before retrying.".to_string());
    }
    let Some(repo_path) = repo_path_opt else {
        return Ok(Value::Null);
    };

    let orca_dir = PathBuf::from(&repo_path).join(".orca");
    let file_path = orca_dir.join("issue-command");
    let trimmed = content.trim();
    if trimmed.is_empty() {
        if file_path.exists() {
            fs::remove_file(&file_path)
                .map_err(|e| format!("remove .orca/issue-command: {e}"))?;
        }
    } else {
        fs::create_dir_all(&orca_dir).map_err(|e| format!("create .orca directory: {e}"))?;
        fs::write(&file_path, format!("{trimmed}\n"))
            .map_err(|e| format!("write .orca/issue-command: {e}"))?;
    }
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("hooks.check", hooks_check),
    (
        "hooks.inspectSetupScriptImports",
        hooks_inspect_setup_script_imports,
    ),
    ("hooks.readIssueCommand", hooks_read_issue_command),
    ("hooks.writeIssueCommand", hooks_write_issue_command),
];

#[cfg(test)]
mod tests {
    use super::parse_orca_yaml_value;

    #[test]
    fn parses_orca_yaml_scripts_and_issue_command() {
        let yaml = r#"
scripts:
  setup: pnpm install
  archive: |
    echo bye
setupAgentStartupPolicy: wait-for-setup
issueCommand: "work on #{{number}}"
worktree:
  sharedDirectories:
    - ./node_modules/
    - ../escape
"#;
        let (parsed, unrecognized) = parse_orca_yaml_value(yaml, false);
        assert!(!unrecognized);
        let obj = parsed.expect("parsed hooks");
        assert_eq!(obj["scripts"]["setup"], "pnpm install");
        assert_eq!(obj["scripts"]["archive"], "echo bye");
        assert_eq!(obj["setupAgentStartupPolicy"], "wait-for-setup");
        assert_eq!(obj["issueCommand"], "work on #{{number}}");
        assert_eq!(obj["worktree"]["sharedDirectories"], serde_json::json!(["node_modules"]));
    }

    #[test]
    fn flags_unrecognized_keys_when_no_known_hooks_present() {
        let yaml = "futureSetting: true\n";
        let (parsed, unrecognized) = parse_orca_yaml_value(yaml, false);
        assert!(parsed.is_none());
        assert!(unrecognized);
    }
}
