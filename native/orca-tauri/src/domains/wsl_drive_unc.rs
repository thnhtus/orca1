//! `wslDriveUnc` namespace: converting a project spelled as a WSL UNC path
//! (`\\wsl$\<distro>\mnt\c\...`) to its Windows drive path, keeping terminals in WSL (D1c).
//!
//! Ports the decision layer of `wsl-drive-unc-project-scope.ts`, `wsl-drive-unc-mounts.ts` and
//! `wsl-guest-drive-mountinfo.ts`; the journal/terminal-pause/restart pipeline stays with the
//! Electron host until the Rust PTY daemon can sleep panes.

use super::api::{Ctx, Routes};
use crate::domains::profile_catalog as catalog;
use crate::storage;
use serde_json::{json, Value};

const VALID_STORE_IDS: &[&str] = &[
    "quick-open-history",
    "file-view-preferences",
    "notebook-environments",
];
const WSL_HOSTS_GATE_SETTING: &str = "wslHostsEnabled";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsDriveMount {
    pub mount_point: String,
    /// The drive root as this computer spells it (`C:\`), or None when not a whole lettered drive.
    pub windows_root: Option<String>,
}

/// Decode mountinfo octal escapes, including whitespace and backslashes.
fn decode_mount_field(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = String::with_capacity(field.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' && index + 3 < bytes.len() {
            if let Ok(octal) = u32::from_str_radix(&field[index + 1..index + 4], 8) {
                if let Some(decoded) = char::from_u32(octal) {
                    out.push(decoded);
                    index += 4;
                    continue;
                }
            }
        }
        out.push(bytes[index] as char);
        index += 1;
    }
    out
}

fn is_windows_drive_mount(fs_type: &str, super_options: &str) -> bool {
    if fs_type == "drvfs" || fs_type == "virtiofs" {
        return true;
    }
    // WSL shares other things over 9p; only aname=drvfs is a Windows drive.
    fs_type == "9p"
        && super_options
            .split([',', ';'])
            .any(|option| option == "aname=drvfs")
}

/// `parseWindowsDriveMountInfo`: one entry per Windows drive mount in `/proc/self/mountinfo`.
pub fn parse_windows_drive_mount_info(mount_info: &str) -> Vec<WindowsDriveMount> {
    let mut mounts = Vec::new();
    for line in mount_info.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let Some(separator) = fields.iter().position(|field| *field == "-") else {
            continue;
        };
        if separator < 5 || fields.len() < separator + 3 {
            continue;
        }
        let root = decode_mount_field(fields[3]);
        let mount_point = decode_mount_field(fields[4])
            .trim_end_matches('/')
            .to_string();
        let fs_type = decode_mount_field(fields[separator + 1]);
        let source = decode_mount_field(fields[separator + 2]);
        let super_options = fields
            .get(separator + 3)
            .map(|field| decode_mount_field(field))
            .unwrap_or_default();
        if mount_point.is_empty() || !is_windows_drive_mount(&fs_type, &super_options) {
            continue;
        }
        // Only a whole drive named by letter maps to `X:\`; a wrong prefill is worse than none.
        let letter = (root == "/")
            .then(|| {
                let mut chars = source.chars();
                match (chars.next(), chars.next(), chars.next()) {
                    (Some(letter), Some(':'), rest @ (None | Some('\\')))
                        if letter.is_ascii_alphabetic() && rest.is_none_or(|c| c == '\\') =>
                    {
                        Some(letter.to_ascii_uppercase())
                    }
                    _ => None,
                }
            })
            .flatten();
        mounts.push(WindowsDriveMount {
            mount_point,
            windows_root: letter.map(|letter| format!("{letter}:\\")),
        });
    }
    mounts
}

/// The distro's drive mounts, read through its own `/proc/self/mountinfo`; None when unreadable,
/// which refuses every path rather than guessing.
pub fn read_wsl_distro_drive_mounts(distro: &str) -> Option<Vec<WindowsDriveMount>> {
    if !cfg!(windows) {
        return None;
    }
    let output = std::process::Command::new("wsl.exe")
        .args(["-d", distro, "--", "cat", "/proc/self/mountinfo"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(parse_windows_drive_mount_info(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

fn is_path_separator(c: char) -> bool {
    c == '/' || c == '\\'
}

/// `(distro, linuxPath)` for `\\wsl$\<distro>\...` or `\\wsl.localhost\<distro>\...`, either slash.
fn parse_wsl_unc_path(path: &str) -> Option<(String, String)> {
    let mut chars = path.chars();
    if !chars.next().is_some_and(is_path_separator) || !chars.next().is_some_and(is_path_separator) {
        return None;
    }
    let normalized = path.replace('\\', "/");
    let rest = normalized.trim_start_matches('/');
    let mut parts = rest.splitn(3, '/');
    let server = parts.next()?.to_ascii_lowercase();
    if server != "wsl.localhost" && server != "wsl$" {
        return None;
    }
    let distro = parts.next()?.to_string();
    let linux = match parts.next() {
        Some(tail) => format!("/{tail}"),
        None => "/".to_string(),
    };
    Some((distro, linux))
}

/// `wslUncPathToLinux`: the Linux path when `path` is a UNC path of `distro` (case-insensitive).
fn wsl_unc_path_to_linux(path: &str, distro: &str) -> Option<String> {
    let (path_distro, linux) = parse_wsl_unc_path(path)?;
    path_distro
        .eq_ignore_ascii_case(distro)
        .then_some(linux)
}

/// `wslUncDrivePathToWindows`: `/mnt/<letter>/...` becomes `X:\...`, anything else None.
pub fn wsl_unc_drive_path_to_windows(path: &str, distro: &str) -> Option<String> {
    let linux = wsl_unc_path_to_linux(path, distro)?.replace('\\', "/");
    let rest = linux.strip_prefix("/mnt/")?;
    let mut parts = rest.splitn(2, '/');
    let letter = parts.next()?;
    if letter.len() != 1 || !letter.chars().next()?.is_ascii_alphabetic() {
        return None;
    }
    let tail = parts
        .next()
        .unwrap_or("")
        .trim_end_matches('/')
        .replace('/', "\\");
    let tail = if tail.is_empty() {
        tail
    } else {
        format!("\\{tail}")
    };
    let letter = letter.to_ascii_uppercase();
    Some(if tail.is_empty() {
        format!("{letter}:\\")
    } else {
        format!("{letter}:{tail}")
    })
}

/// Comparison-only normalization: fold case and separators for Windows-drive paths, fold only the
/// server/distro part of a UNC path (its Linux tail is case-sensitive), collapse POSIX slashes.
pub fn normalize_runtime_path(path: &str) -> String {
    if let Some((distro, linux)) = parse_wsl_unc_path(path) {
        let tail = linux.trim_end_matches('/');
        return format!(
            "//wsl$/{}/{}",
            distro.to_ascii_lowercase(),
            tail.trim_start_matches('/')
        );
    }
    let is_windows = path
        .split(['\\', '/'])
        .next()
        .is_some_and(|first| first.len() == 2 && first.ends_with(':'));
    if is_windows {
        let unified = path.replace('/', "\\");
        let trimmed = unified.trim_end_matches('\\');
        return if trimmed.is_empty() || trimmed.ends_with(':') {
            format!("{trimmed}\\")
        } else {
            trimmed.to_ascii_lowercase()
        }
        .to_ascii_lowercase();
    }
    let mut collapsed = String::with_capacity(path.len());
    let mut last_sep = false;
    for c in path.chars() {
        if c == '/' {
            if !last_sep {
                collapsed.push(c);
            }
            last_sep = true;
        } else {
            collapsed.push(c);
            last_sep = false;
        }
    }
    let trimmed = collapsed.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

/// `wslUncPathIsWindowsDriveFolder`: the mount covering the path is the drive the Windows path names.
pub fn wsl_unc_path_is_windows_drive_folder(
    path: &str,
    distro: &str,
    windows_path: &str,
    mounts: &[WindowsDriveMount],
) -> bool {
    let Some(linux) = wsl_unc_path_to_linux(path, distro) else {
        return false;
    };
    let normalized = normalize_runtime_path(&linux.replace('\\', "/"));
    let mount = mounts
        .iter()
        .filter(|mount| {
            normalized == mount.mount_point || normalized.starts_with(&format!("{}/", mount.mount_point))
        })
        .max_by_key(|mount| mount.mount_point.len());
    let Some(mount) = mount else {
        return false;
    };
    let Some(root) = mount.windows_root.as_deref() else {
        return false;
    };
    let tail = normalized
        .strip_prefix(&mount.mount_point)
        .unwrap_or("")
        .trim_start_matches('/')
        .replace('/', "\\");
    let expected = format!(
        "{}{}",
        root.trim_end_matches('\\'),
        if tail.is_empty() {
            "\\".to_string()
        } else {
            format!("\\{tail}")
        }
    );
    expected.eq_ignore_ascii_case(windows_path)
}

fn host_is_local(host: Option<&str>, connection: Option<&str>) -> Option<bool> {
    if let Some(host) = host.map(str::trim).filter(|value| !value.is_empty()) {
        return Some(host == catalog::LOCAL_EXECUTION_HOST_ID);
    }
    connection
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|_| false)
}

fn folder_workspace_is_local(
    folder: &Value,
    groups: &[Value],
    repos: &[Value],
) -> bool {
    let explicit = host_is_local(
        folder.get("executionHostId").and_then(Value::as_str),
        folder.get("connectionId").and_then(Value::as_str),
    );
    if let Some(local) = explicit {
        return local;
    }
    let group = groups.iter().find(|group| {
        group.get("id") == folder.get("projectGroupId")
    });
    if let Some(group) = group {
        if let Some(local) = host_is_local(
            group.get("executionHostId").and_then(Value::as_str),
            group.get("connectionId").and_then(Value::as_str),
        ) {
            return local;
        }
    }
    let Some(folder_path) = folder.get("folderPath").and_then(Value::as_str) else {
        return true;
    };
    let root = normalize_runtime_path(folder_path);
    !repos.iter().any(|repo| {
        let path = repo.get("path").and_then(Value::as_str).unwrap_or("");
        let repo_path = normalize_runtime_path(path);
        (repo_path == root || repo_path.starts_with(&format!("{root}/")))
            && catalog::repo_execution_host_id(repo) != catalog::LOCAL_EXECUTION_HOST_ID
    })
}

/// Every folder a repo names: its checkout plus an absolute worktree base.
fn repo_paths(repo: &Value) -> Vec<String> {
    let Some(path) = repo.get("path").and_then(Value::as_str) else {
        return Vec::new();
    };
    let mut paths = vec![path.to_string()];
    if let Some(base) = repo
        .get("worktreeBasePath")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        let is_absolute = base.starts_with('/')
            || base.starts_with('\\')
            || base.as_bytes().get(1) == Some(&b':');
        paths.push(if is_absolute {
            base.to_string()
        } else {
            format!("{}/{}", path.trim_end_matches(['/', '\\']), base)
        });
    }
    paths
}

/// `driveRoots`: the whole normalized drive path, so a repo's roots do not collapse onto `C:\`.
fn windows_root_of(path: &str, distro: &str) -> Option<String> {
    wsl_unc_drive_path_to_windows(path, distro).map(|windows| normalize_runtime_path(&windows))
}

/// `nests` with `isInside`'s separator rule: a drive root normalizes to `c:/`, already ending in it.
fn nests(a: &str, b: &str) -> bool {
    let inside = |path: &str, folder: &str| {
        if folder.ends_with('/') {
            path.starts_with(folder)
        } else {
            path.starts_with(&format!("{folder}/"))
        }
    };
    a == b || inside(a, b) || inside(b, a)
}

#[derive(Default, Debug)]
struct UncScope {
    repo_ids: Vec<String>,
    folder_workspace_ids: Vec<String>,
    refused: Vec<Value>,
}

fn collect_unc_scope(
    repos: &[Value],
    folders: &[Value],
    groups: &[Value],
    distro: &str,
    mounts: &[WindowsDriveMount],
) -> UncScope {
    let on_drive_mount = |path: &str| -> bool {
        wsl_unc_drive_path_to_windows(path, distro)
            .is_some_and(|target| wsl_unc_path_is_windows_drive_folder(path, distro, &target, mounts))
    };
    let mut scope = UncScope::default();
    let mut claimed_repo_paths: Vec<String> = repos
        .iter()
        .filter(|repo| catalog::repo_execution_host_id(repo) == catalog::LOCAL_EXECUTION_HOST_ID)
        .filter_map(|repo| repo.get("path").and_then(Value::as_str))
        .map(normalize_runtime_path)
        .collect();
    for repo in repos {
        let Some(path) = repo.get("path").and_then(Value::as_str) else {
            continue;
        };
        let Some(target) = wsl_unc_drive_path_to_windows(path, distro) else {
            continue;
        };
        let key = normalize_runtime_path(&target);
        let paths = repo_paths(repo);
        let reason = if catalog::repo_execution_host_id(repo) != catalog::LOCAL_EXECUTION_HOST_ID {
            Some("not-local")
        } else if !paths
            .iter()
            .all(|path| wsl_unc_drive_path_to_windows(path, distro).is_some())
        {
            Some("mixed-locations")
        } else if !paths.iter().all(|path| on_drive_mount(path)) {
            Some("not-windows-drive-mount")
        } else if claimed_repo_paths.contains(&key) {
            Some("duplicate-windows-project")
        } else {
            None
        };
        match reason {
            Some(reason) => scope.refused.push(json!({
                "kind": "repo", "id": repo["id"], "reason": reason,
            })),
            None => {
                claimed_repo_paths.push(key);
                scope.repo_ids.push(repo["id"].as_str().unwrap_or("").to_string());
            }
        }
    }
    let is_local = |folder: &Value| folder_workspace_is_local(folder, groups, repos);
    let mut claimed_folder_paths: Vec<String> = folders
        .iter()
        .filter(|folder| is_local(folder))
        .filter_map(|folder| folder.get("folderPath").and_then(Value::as_str))
        .map(normalize_runtime_path)
        .collect();
    for folder in folders {
        let Some(path) = folder.get("folderPath").and_then(Value::as_str) else {
            continue;
        };
        let Some(target) = wsl_unc_drive_path_to_windows(path, distro) else {
            continue;
        };
        let key = normalize_runtime_path(&target);
        let reason = if !is_local(folder) {
            Some("not-local")
        } else if !on_drive_mount(path) {
            Some("not-windows-drive-mount")
        } else if claimed_folder_paths.contains(&key) {
            Some("duplicate-windows-project")
        } else {
            None
        };
        match reason {
            Some(reason) => scope.refused.push(json!({
                "kind": "folder-workspace", "id": folder["id"], "reason": reason,
            })),
            None => {
                claimed_folder_paths.push(key);
                scope
                    .folder_workspace_ids
                    .push(folder["id"].as_str().unwrap_or("").to_string());
            }
        }
    }
    refuse_overlaps(&mut scope, repos, folders, distro);
    scope
}

/// A converted project nested with a refused one would rewrite the refused one's paths, so it is
/// refused too, transitively.
fn refuse_overlaps(scope: &mut UncScope, repos: &[Value], folders: &[Value], distro: &str) {
    let roots_of = |kind: &str, id: &str| -> Vec<String> {
        if kind == "repo" {
            repos
                .iter()
                .filter(|repo| repo["id"] == id)
                .flat_map(repo_paths)
                .filter_map(|path| windows_root_of(&path, distro))
                .collect()
        } else {
            folders
                .iter()
                .filter(|folder| folder["id"] == id)
                .filter_map(|folder| folder.get("folderPath").and_then(Value::as_str))
                .filter_map(|path| windows_root_of(path, distro))
                .collect()
        }
    };
    loop {
        let refused_roots: Vec<String> = scope
            .refused
            .iter()
            .filter(|entry| entry["reason"] != "duplicate-windows-project")
            .flat_map(|entry| {
                roots_of(
                    entry["kind"].as_str().unwrap_or(""),
                    entry["id"].as_str().unwrap_or(""),
                )
            })
            .collect();
        let mut removed: Option<Value> = None;
        for (kind, ids) in [
            ("repo", &scope.repo_ids),
            ("folder-workspace", &scope.folder_workspace_ids),
        ] {
            for id in ids {
                let roots = roots_of(kind, id);
                if roots
                    .iter()
                    .any(|root| refused_roots.iter().any(|refused| nests(root, refused)))
                {
                    removed = Some(json!({ "kind": kind, "id": id, "reason": "overlaps-refused-project" }));
                    break;
                }
            }
            if removed.is_some() {
                break;
            }
        }
        let Some(entry) = removed else {
            return;
        };
        let id = entry["id"].as_str().unwrap_or("").to_string();
        scope.repo_ids.retain(|value| value != &id);
        scope.folder_workspace_ids.retain(|value| value != &id);
        scope.refused.push(entry);
    }
}

fn wsl_hosts_opted_in(ctx: &Ctx<'_>) -> bool {
    storage::read_optional_profile_state_domain(ctx.app, "settings")
        .ok()
        .flatten()
        .and_then(|settings| settings.get(WSL_HOSTS_GATE_SETTING).and_then(Value::as_bool))
        .unwrap_or(false)
}


fn wsl_drive_unc_convert(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    // Opt-in: the setting off, or off Windows, stops a conversion before anything is read.
    if !cfg!(windows) || !wsl_hosts_opted_in(ctx) {
        return Ok(json!({ "outcome": "refused", "blockers": [{ "kind": "not-convertible", "id": "", "reason": "not-in-scope" }] }));
    }
    let Some(request) = params.as_ref() else {
        return Err("wslDriveUnc.convert requires a request".to_string());
    };
    let distro = request
        .get("distro")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or("wslDriveUnc.convert requires distro")?
        .to_string();
    let requested_repos: Vec<&str> = request
        .get("repoIds")
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let requested_folders: Vec<&str> = request
        .get("folderWorkspaceIds")
        .and_then(Value::as_array)
        .map(|ids| ids.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let repos = catalog::read_rows(ctx.app, "repos")?;
    let folders = catalog::read_rows(ctx.app, "folderWorkspaces")?;
    let groups = catalog::read_rows(ctx.app, "projectGroups")?;
    let Some(mounts) = read_wsl_distro_drive_mounts(&distro) else {
        return Ok(json!({
            "outcome": "refused",
            "blockers": [{ "kind": "not-convertible", "id": "", "reason": "not-windows-drive-mount" }],
        }));
    };
    let scope = collect_unc_scope(&repos, &folders, &groups, &distro, &mounts);
    let mut blockers: Vec<Value> = scope
        .refused
        .iter()
        .map(|entry| {
            json!({
                "kind": "not-convertible",
                "id": entry["id"],
                "reason": entry["reason"],
            })
        })
        .collect();
    for (id, ids) in requested_repos
        .iter()
        .map(|id| (*id, &scope.repo_ids))
        .chain(requested_folders.iter().map(|id| (*id, &scope.folder_workspace_ids)))
    {
        if !ids.iter().any(|value| value == id) {
            blockers.push(json!({ "kind": "not-convertible", "id": id, "reason": "not-in-scope" }));
        }
    }
    if !blockers.is_empty() {
        return Ok(json!({ "outcome": "refused", "blockers": blockers }));
    }
    // The journal/pause/restart pipeline needs the Rust PTY daemon to sleep panes; until it lands
    // nothing is changed and the renderer is told why instead of seeing a fake restart.
    Ok(json!({
        "outcome": "pause-failed",
        "detail": "wsl-drive-unc-conversion-not-ported-to-tauri-host",
    }))
}

fn wsl_drive_unc_list_pending(ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    match storage::read_optional_profile_state_domain(ctx.app, "wslDriveUncPendingRewrites")? {
        Some(Value::Array(arr)) => Ok(Value::Array(arr)),
        _ => Ok(Value::Array(Vec::new())),
    }
}

fn wsl_drive_unc_record_rewritten(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(map) = params.as_ref().and_then(Value::as_object) else {
        return Ok(json!({ "recorded": false, "reason": "failed" }));
    };
    let migration_id = map
        .get("migrationId")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    let store_id = map
        .get("storeId")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("");
    if !VALID_STORE_IDS.contains(&store_id) {
        return Ok(json!({ "recorded": false, "reason": "unknown-store" }));
    }
    if migration_id.is_empty() {
        return Ok(json!({ "recorded": false, "reason": "not-pending" }));
    }

    let Some(Value::Array(mut rows)) =
        storage::read_optional_profile_state_domain(ctx.app, "wslDriveUncPendingRewrites")?
    else {
        return Ok(json!({ "recorded": false, "reason": "not-pending" }));
    };

    let mut matched = false;
    for row in &mut rows {
        if row.get("migrationId").and_then(Value::as_str) != Some(migration_id) {
            continue;
        }
        if let Some(arr) = row.get_mut("storeIds").and_then(Value::as_array_mut) {
            let before = arr.len();
            arr.retain(|entry| entry.as_str() != Some(store_id));
            if arr.len() != before {
                matched = true;
            }
        }
    }
    if !matched {
        return Ok(json!({ "recorded": false, "reason": "not-pending" }));
    }

    storage::write_profile_state_domain(
        ctx.app,
        "wslDriveUncPendingRewrites",
        &Value::Array(rows),
        None,
    )?;
    Ok(json!({ "recorded": true }))
}

pub const ROUTES: Routes = &[
    ("wslDriveUnc.convert", wsl_drive_unc_convert),
    (
        "wslDriveUnc.listPendingRendererRewrites",
        wsl_drive_unc_list_pending,
    ),
    ("wslDriveUnc.recordStoreRewritten", wsl_drive_unc_record_rewritten),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(id: &str, path: &str, host: Option<&str>) -> Value {
        let mut row = json!({ "id": id, "path": path, "kind": "git" });
        if let Some(host) = host {
            row["executionHostId"] = json!(host);
        }
        row
    }

    #[test]
    fn parses_drive_mounts_and_ignores_other_9p_shares() {
        let info = "\
26 0 0:2 / / rw,relatime - ext4 /dev/sda1 rw
40 26 0:21 / /mnt/c rw,relatime - 9p C:\\ rw,aname=drvfs
41 26 0:22 / /mnt/wsl rw,relatime - 9p none rw,aname=drivers
42 26 0:23 / /mnt/d rw,relatime - drvfs D:\\134 rw
43 26 0:24 /sub /mnt/e/share rw,relatime - 9p E:\\134 rw,aname=drvfs
";
        let mounts = parse_windows_drive_mount_info(info);
        assert_eq!(mounts.len(), 3);
        assert_eq!(mounts[0].mount_point, "/mnt/c");
        assert_eq!(mounts[0].windows_root.as_deref(), Some("C:\\"));
        assert_eq!(mounts[1].windows_root.as_deref(), Some("D:\\"));
        // A bind mount of one subfolder is not the whole drive.
        assert_eq!(mounts[2].windows_root, None);
    }

    #[test]
    fn converts_unc_paths_to_windows_drive_paths() {
        assert_eq!(
            wsl_unc_drive_path_to_windows(r"\\wsl$\Ubuntu\mnt\c\Users\me", "ubuntu").as_deref(),
            Some("C:\\Users\\me")
        );
        assert_eq!(
            wsl_unc_drive_path_to_windows("//wsl.localhost/Ubuntu/mnt/d/", "Ubuntu").as_deref(),
            Some("D:\\")
        );
        assert_eq!(wsl_unc_drive_path_to_windows(r"\\wsl$\Ubuntu\home\me", "Ubuntu"), None);
        assert_eq!(wsl_unc_drive_path_to_windows(r"\\wsl$\Other\mnt\c", "Ubuntu"), None);
    }

    #[test]
    fn accepts_only_paths_under_the_named_drive_mount() {
        let mounts = parse_windows_drive_mount_info(
            "40 26 0:21 / /mnt/c rw - 9p C:\\ rw,aname=drvfs\n",
        );
        assert!(wsl_unc_path_is_windows_drive_folder(
            r"\\wsl$\Ubuntu\mnt\c\work",
            "Ubuntu",
            "C:\\work",
            &mounts
        ));
        // `/mnt/C` is a real directory on a case-sensitive filesystem, not the drive.
        assert!(!wsl_unc_path_is_windows_drive_folder(
            r"\\wsl$\Ubuntu\mnt\C\work",
            "Ubuntu",
            "C:\\work",
            &mounts
        ));
        assert!(!wsl_unc_path_is_windows_drive_folder(
            r"\\wsl$\Ubuntu\home\me",
            "Ubuntu",
            "C:\\work",
            &mounts
        ));
    }

    #[test]
    fn scopes_convertible_projects_and_refuses_the_rest() {
        let mounts = parse_windows_drive_mount_info(
            "40 26 0:21 / /mnt/c rw - 9p C:\\ rw,aname=drvfs\n",
        );
        assert_eq!(mounts[0].windows_root.as_deref(), Some("C:\\"));
        let repos = vec![
            repo("r1", r"\\wsl$\Ubuntu\mnt\c\work\one", Some("local")),
            repo("r2", r"\\wsl$\Ubuntu\mnt\c\work\two", Some("ssh:dev")),
            repo("r3", r"\\wsl$\Ubuntu\mnt\c\work\one", Some("local")),
        ];
        let scope = collect_unc_scope(&repos, &[], &[], "Ubuntu", &mounts);
        assert_eq!(scope.repo_ids, vec!["r1"]);
        let reasons: Vec<&str> = scope
            .refused
            .iter()
            .map(|entry| entry["reason"].as_str().unwrap_or(""))
            .collect();
        assert_eq!(reasons, vec!["not-local", "duplicate-windows-project"]);
    }

    #[test]
    fn normalizes_windows_and_unc_paths_for_comparison() {
        assert_eq!(normalize_runtime_path(r"c:\Work\One\"), r"c:\work\one");
        assert_eq!(
            normalize_runtime_path(r"\\WSL$\Ubuntu\mnt\C\Work"),
            "//wsl$/ubuntu/mnt/C/Work"
        );
        assert_eq!(normalize_runtime_path("/mnt/c//work/"), "/mnt/c/work");
    }
}
