use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_READ_TEXT_BYTES: u64 = 10 * 1024 * 1024;
const PATH_EXISTENCE_BATCH_MAX: usize = 128;
const DEFAULT_LIST_FILES_MAX: usize = 5_000;
const HARD_LIST_FILES_MAX: usize = 20_000;

fn reject_remote_connection(params: &Value) -> Result<(), String> {
    if params
        .get("connectionId")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
    {
        return Err("remote SSH filesystem is not migrated to Tauri host yet".to_string());
    }
    Ok(())
}

/// Lexically resolves `.` and `..` without touching disk.
fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Canonicalizes the deepest existing ancestor (resolving symlinks) and appends any non-existing
/// tail components after lexical normalization.
fn resolve_with_symlinks(path: &Path) -> Result<PathBuf, String> {
    let normalized = normalize_lexical(path);
    if !normalized.is_absolute() {
        return Err("filesystem path must be absolute".to_string());
    }
    let mut tail = Vec::new();
    let mut cursor = normalized.as_path();
    while !cursor.exists() {
        let Some(name) = cursor.file_name() else {
            break;
        };
        tail.push(name.to_os_string());
        let Some(parent) = cursor.parent() else {
            break;
        };
        cursor = parent;
    }
    let mut resolved = std::fs::canonicalize(cursor).unwrap_or_else(|_| cursor.to_path_buf());
    for segment in tail.into_iter().rev() {
        resolved.push(segment);
    }
    Ok(resolved)
}

fn authorize_path_against_roots(roots: &[PathBuf], raw_path: &str) -> Result<PathBuf, String> {
    if raw_path.is_empty() || raw_path.contains('\0') {
        return Err("invalid filesystem path".to_string());
    }
    let resolved = resolve_with_symlinks(Path::new(raw_path))?;
    for root in roots {
        let canonical_root = std::fs::canonicalize(root).unwrap_or_else(|_| normalize_lexical(root));
        if resolved.starts_with(&canonical_root) {
            return Ok(resolved);
        }
    }
    Err(format!("access denied outside authorized workspace roots: {raw_path}"))
}

pub(crate) fn authorize_path(
    app: &tauri::AppHandle,
    raw_path: &str,
) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let roots = storage::allowed_local_fs_roots(app)?;
    let resolved = authorize_path_against_roots(&roots, raw_path)?;
    Ok((resolved, roots))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DirEntry {
    name: String,
    is_directory: bool,
    is_symlink: bool,
}

fn fs_read_dir(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.readDir requires params".to_string())?;
    reject_remote_connection(&params)?;
    let dir_path = params
        .get("dirPath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.readDir requires dirPath".to_string())?;
    let follow_symlinks = params
        .get("followSymlinks")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let (resolved, roots) = authorize_path(ctx.app, dir_path)?;
    let read = std::fs::read_dir(&resolved)
        .map_err(|error| format!("readDir {}: {error}", resolved.display()))?;
    let mut entries = Vec::new();
    for item in read {
        let Ok(entry) = item else {
            continue;
        };
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let is_symlink = ft.is_symlink();
        let is_directory = if ft.is_dir() {
            true
        } else if is_symlink && follow_symlinks {
            // Only follow symlinks that stay inside authorized workspace roots.
            authorize_path_against_roots(&roots, &entry.path().to_string_lossy())
                .map(|target| target.is_dir())
                .unwrap_or(false)
        } else {
            false
        };
        entries.push(DirEntry {
            name: entry.file_name().to_string_lossy().into_owned(),
            is_directory,
            is_symlink,
        });
    }
    to_host_value(entries)
}

fn fs_read_file(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.readFile requires params".to_string())?;
    reject_remote_connection(&params)?;
    let file_path = params
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.readFile requires filePath".to_string())?;
    let (resolved, _) = authorize_path(ctx.app, file_path)?;
    let metadata = std::fs::metadata(&resolved)
        .map_err(|error| format!("ENOENT: no such file or directory: {error}"))?;
    if metadata.is_dir() {
        return Err("EISDIR: illegal operation on a directory".to_string());
    }
    if metadata.len() > MAX_READ_TEXT_BYTES {
        return Err("file_too_large".to_string());
    }
    let bytes = std::fs::read(&resolved)
        .map_err(|error| format!("readFile {}: {error}", resolved.display()))?;
    let sample_len = bytes.len().min(8_192);
    let is_binary = bytes[..sample_len].contains(&0);
    if is_binary {
        return Ok(serde_json::json!({
            "content": "",
            "isBinary": true,
            "size": bytes.len(),
        }));
    }
    let content = String::from_utf8_lossy(&bytes).into_owned();
    Ok(serde_json::json!({
        "content": content,
        "isBinary": false,
        "size": bytes.len(),
    }))
}

fn fs_write_file(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.writeFile requires params".to_string())?;
    reject_remote_connection(&params)?;
    let file_path = params
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.writeFile requires filePath".to_string())?;
    let content = params
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.writeFile requires content".to_string())?;
    let (resolved, _) = authorize_path(ctx.app, file_path)?;
    if let Some(parent) = resolved.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("create parent dir {}: {error}", parent.display()))?;
    }
    std::fs::write(&resolved, content.as_bytes())
        .map_err(|error| format!("writeFile {}: {error}", resolved.display()))?;
    Ok(serde_json::json!({ "ok": true }))
}

fn fs_create_file(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.createFile requires params".to_string())?;
    reject_remote_connection(&params)?;
    let file_path = params
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.createFile requires filePath".to_string())?;
    let (resolved, _) = authorize_path(ctx.app, file_path)?;
    if let Some(parent) = resolved.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("create parent dir {}: {error}", parent.display()))?;
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&resolved)
        .map_err(|error| format!("createFile {}: {error}", resolved.display()))?;
    Ok(Value::Null)
}

fn fs_create_dir(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.createDir requires params".to_string())?;
    reject_remote_connection(&params)?;
    let dir_path = params
        .get("dirPath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.createDir requires dirPath".to_string())?;
    let (resolved, _) = authorize_path(ctx.app, dir_path)?;
    std::fs::create_dir_all(&resolved)
        .map_err(|error| format!("createDir {}: {error}", resolved.display()))?;
    Ok(Value::Null)
}

fn fs_rename(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.rename requires params".to_string())?;
    reject_remote_connection(&params)?;
    let old_path = params
        .get("oldPath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.rename requires oldPath".to_string())?;
    let new_path = params
        .get("newPath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.rename requires newPath".to_string())?;
    let roots = storage::allowed_local_fs_roots(ctx.app)?;
    let old_resolved = authorize_path_against_roots(&roots, old_path)?;
    let new_resolved = authorize_path_against_roots(&roots, new_path)?;
    std::fs::rename(&old_resolved, &new_resolved)
        .map_err(|error| format!("rename {} -> {}: {error}", old_resolved.display(), new_resolved.display()))?;
    Ok(Value::Null)
}

fn copy_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if src.is_dir() {
        std::fs::create_dir_all(dst)
            .map_err(|error| format!("create dir {}: {error}", dst.display()))?;
        for entry in std::fs::read_dir(src)
            .map_err(|error| format!("read dir {}: {error}", src.display()))?
        {
            let entry = entry.map_err(|error| format!("read dir entry: {error}"))?;
            copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        if let Some(parent) = dst.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("create dir {}: {error}", parent.display()))?;
        }
        std::fs::copy(src, dst)
            .map_err(|error| format!("copy {} -> {}: {error}", src.display(), dst.display()))?;
        Ok(())
    }
}

fn fs_copy(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.copy requires params".to_string())?;
    reject_remote_connection(&params)?;
    let source_path = params
        .get("sourcePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.copy requires sourcePath".to_string())?;
    let dest_path = params
        .get("destinationPath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.copy requires destinationPath".to_string())?;
    let roots = storage::allowed_local_fs_roots(ctx.app)?;
    let src = authorize_path_against_roots(&roots, source_path)?;
    let dst = authorize_path_against_roots(&roots, dest_path)?;
    copy_recursive(&src, &dst)?;
    Ok(Value::Null)
}

fn is_exact_root(roots: &[PathBuf], candidate: &Path) -> bool {
    roots.iter().any(|root| {
        let canonical = std::fs::canonicalize(root).unwrap_or_else(|_| normalize_lexical(root));
        canonical == candidate
    })
}

fn fs_delete_path(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.deletePath requires params".to_string())?;
    reject_remote_connection(&params)?;
    let target_path = params
        .get("targetPath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.deletePath requires targetPath".to_string())?;
    let recursive = params
        .get("recursive")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let (resolved, roots) = authorize_path(ctx.app, target_path)?;
    if is_exact_root(&roots, &resolved) {
        return Err("refusing to delete an authorized workspace root".to_string());
    }
    let meta = std::fs::symlink_metadata(&resolved)
        .map_err(|error| format!("deletePath {}: {error}", resolved.display()))?;
    if meta.is_dir() && !meta.file_type().is_symlink() {
        if recursive {
            std::fs::remove_dir_all(&resolved)
                .map_err(|error| format!("remove dir {}: {error}", resolved.display()))?;
        } else {
            std::fs::remove_dir(&resolved)
                .map_err(|error| format!("remove dir {}: {error}", resolved.display()))?;
        }
    } else {
        std::fs::remove_file(&resolved)
            .map_err(|error| format!("remove file {}: {error}", resolved.display()))?;
    }
    Ok(Value::Null)
}

fn fs_stat(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.stat requires params".to_string())?;
    reject_remote_connection(&params)?;
    let file_path = params
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.stat requires filePath".to_string())?;
    let (resolved, _) = authorize_path(ctx.app, file_path)?;
    let meta = std::fs::metadata(&resolved)
        .map_err(|error| format!("ENOENT: no such file or directory: {error}"))?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0);
    Ok(serde_json::json!({
        "size": meta.len(),
        "isDirectory": meta.is_dir(),
        "mtime": mtime,
    }))
}

fn fs_path_exists(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.pathExists requires params".to_string())?;
    reject_remote_connection(&params)?;
    let file_path = params
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.pathExists requires filePath".to_string())?;
    let Ok((resolved, _)) = authorize_path(ctx.app, file_path) else {
        return to_host_value(false);
    };
    to_host_value(resolved.exists())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PathsExistRequest {
    file_paths: Vec<String>,
    #[serde(default)]
    connection_id: Option<String>,
}

fn fs_paths_exist(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "Invalid path existence batch".to_string())?;
    let request: PathsExistRequest =
        serde_json::from_value(value).map_err(|_| "Invalid path existence batch".to_string())?;
    if request
        .connection_id
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        return Err("remote SSH filesystem is not migrated to Tauri host yet".to_string());
    }
    if request.file_paths.len() > PATH_EXISTENCE_BATCH_MAX {
        return Err("Invalid path existence batch".to_string());
    }
    let roots = storage::allowed_local_fs_roots(ctx.app)?;
    let results: Vec<Value> = request
        .file_paths
        .iter()
        .map(|file_path| match authorize_path_against_roots(&roots, file_path) {
            Ok(resolved) => serde_json::json!({ "exists": resolved.exists() }),
            Err(error) => serde_json::json!({ "error": error }),
        })
        .collect();
    Ok(Value::Array(results))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListFilesRequest {
    root_path: String,
    #[serde(default)]
    connection_id: Option<String>,
    #[serde(default)]
    exclude_paths: Vec<String>,
    #[serde(default)]
    max_results: Option<usize>,
    #[serde(default)]
    search_query: Option<String>,
    #[serde(default)]
    name_filter: Option<String>,
    #[serde(default)]
    include_ignored: Option<bool>,
}

fn should_exclude_relative(rel: &str, excludes: &[String]) -> bool {
    excludes.iter().any(|prefix| {
        let trimmed = prefix.trim_matches('/');
        !trimmed.is_empty() && (rel == trimmed || rel.starts_with(&format!("{trimmed}/")))
    })
}

fn matches_file_filter(rel: &str, query: Option<&str>) -> bool {
    let Some(q) = query.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    rel.to_ascii_lowercase().contains(&q.to_ascii_lowercase())
}

fn walk_dir_files(
    root: &Path,
    dir: &Path,
    excludes: &[String],
    query: Option<&str>,
    limit: usize,
    out: &mut Vec<String>,
) {
    if out.len() >= limit {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= limit {
            return;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == ".git" || name_str == "node_modules" {
            continue;
        }
        let path = entry.path();
        let Ok(rel_path) = path.strip_prefix(root) else {
            continue;
        };
        let rel = rel_path.to_string_lossy().replace('\\', "/");
        if should_exclude_relative(&rel, excludes) {
            continue;
        }
        if ft.is_dir() {
            walk_dir_files(root, &path, excludes, query, limit, out);
        } else if ft.is_file() && matches_file_filter(&rel, query) {
            out.push(rel);
        }
    }
}

fn list_files_in_root(
    root: &Path,
    excludes: &[String],
    query: Option<&str>,
    include_ignored: bool,
    limit: usize,
) -> Vec<String> {
    // Prefer `git ls-files` inside Git repos so .gitignore rules match Electron's file finder.
    if root.join(".git").exists() {
        let mut cmd = std::process::Command::new("git");
        cmd.arg("-C").arg(root).args(["ls-files", "-z", "--cached", "--others"]);
        if !include_ignored {
            cmd.arg("--exclude-standard");
        }
        if let Ok(output) = cmd.output() {
            if output.status.success() {
                let mut results = Vec::new();
                for slice in output.stdout.split(|&b| b == 0) {
                    if slice.is_empty() {
                        continue;
                    }
                    let rel = String::from_utf8_lossy(slice).into_owned();
                    if should_exclude_relative(&rel, excludes) || !matches_file_filter(&rel, query)
                    {
                        continue;
                    }
                    results.push(rel);
                    if results.len() >= limit {
                        break;
                    }
                }
                return results;
            }
        }
    }
    let mut results = Vec::new();
    walk_dir_files(root, root, excludes, query, limit, &mut results);
    results
}

fn fs_list_files(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "fs.listFiles requires params".to_string())?;
    let request: ListFilesRequest =
        serde_json::from_value(value).map_err(|error| format!("invalid fs.listFiles args: {error}"))?;
    if request
        .connection_id
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        return Err("remote SSH filesystem is not migrated to Tauri host yet".to_string());
    }
    let (resolved, _) = authorize_path(ctx.app, &request.root_path)?;
    let limit = request
        .max_results
        .unwrap_or(DEFAULT_LIST_FILES_MAX)
        .clamp(1, HARD_LIST_FILES_MAX);
    let query = request
        .search_query
        .as_deref()
        .or(request.name_filter.as_deref());
    let files = list_files_in_root(
        &resolved,
        &request.exclude_paths,
        query,
        request.include_ignored.unwrap_or(false),
        limit,
    );
    to_host_value(files)
}

pub const ROUTES: Routes = &[
    ("fs.readDir", fs_read_dir),
    ("fs.readFile", fs_read_file),
    ("fs.writeFile", fs_write_file),
    ("fs.createFile", fs_create_file),
    ("fs.createDir", fs_create_dir),
    ("fs.rename", fs_rename),
    ("fs.copy", fs_copy),
    ("fs.deletePath", fs_delete_path),
    ("fs.stat", fs_stat),
    ("fs.pathExists", fs_path_exists),
    ("fs.pathsExist", fs_paths_exist),
    ("fs.listFiles", fs_list_files),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal_and_outside_paths() {
        let temp = std::env::temp_dir().join("orca-fs-boundary-test");
        let _ = std::fs::create_dir_all(&temp);
        let roots = vec![temp.clone()];

        let ok = authorize_path_against_roots(&roots, &temp.join("sub/file.txt").to_string_lossy());
        assert!(ok.is_ok());

        let escaped =
            authorize_path_against_roots(&roots, &temp.join("../outside.txt").to_string_lossy());
        assert!(escaped.is_err());

        let relative = authorize_path_against_roots(&roots, "relative/file.txt");
        assert!(relative.is_err());

        assert!(is_exact_root(&roots, &std::fs::canonicalize(&temp).unwrap()));
        let _ = std::fs::remove_dir_all(&temp);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escape_outside_root() {
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir().join("orca-fs-symlink-test");
        let root = base.join("workspace");
        let outside = base.join("outside");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.txt"), "secret").unwrap();
        symlink(&outside, root.join("link")).unwrap();

        let roots = vec![root.clone()];
        let attempt = authorize_path_against_roots(
            &roots,
            &root.join("link/secret.txt").to_string_lossy(),
        );
        assert!(attempt.is_err());

        let _ = std::fs::remove_dir_all(&base);
    }
}
