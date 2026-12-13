use super::api::{to_host_value, Ctx, Routes};
use super::profile_catalog as catalog;
use crate::{os_dialogs, storage};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;
use tauri::Emitter;

const MAX_READ_TEXT_BYTES: u64 = 10 * 1024 * 1024;
const MAX_READ_CHUNK_BYTES: usize = 4 * 1024 * 1024;
const PATH_EXISTENCE_BATCH_MAX: usize = 128;
const DEFAULT_LIST_FILES_MAX: usize = 5_000;
const HARD_LIST_FILES_MAX: usize = 20_000;
const DEFAULT_SEARCH_MAX_MATCHES: usize = 1_000;
const HARD_SEARCH_MAX_MATCHES: usize = 5_000;
const MAX_SEARCH_FILE_BYTES: u64 = 2 * 1024 * 1024;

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
        let canonical_root =
            std::fs::canonicalize(root).unwrap_or_else(|_| normalize_lexical(root));
        if resolved.starts_with(&canonical_root) {
            return Ok(resolved);
        }
    }
    Err(format!(
        "access denied outside authorized workspace roots: {raw_path}"
    ))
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
    std::fs::rename(&old_resolved, &new_resolved).map_err(|error| {
        format!(
            "rename {} -> {}: {error}",
            old_resolved.display(),
            new_resolved.display()
        )
    })?;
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
        .map(
            |file_path| match authorize_path_against_roots(&roots, file_path) {
                Ok(resolved) => serde_json::json!({ "exists": resolved.exists() }),
                Err(error) => serde_json::json!({ "error": error }),
            },
        )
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
        cmd.arg("-C")
            .arg(root)
            .args(["ls-files", "-z", "--cached", "--others"]);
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
    let request: ListFilesRequest = serde_json::from_value(value)
        .map_err(|error| format!("invalid fs.listFiles args: {error}"))?;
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

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadFileChunkRequest {
    file_path: String,
    offset: u64,
    length: usize,
    #[serde(default)]
    connection_id: Option<String>,
}

fn fs_read_file_chunk(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    use std::io::{Read, Seek, SeekFrom};
    let value = params.ok_or_else(|| "fs.readFileChunk requires params".to_string())?;
    let request: ReadFileChunkRequest = serde_json::from_value(value)
        .map_err(|error| format!("invalid fs.readFileChunk args: {error}"))?;
    if request
        .connection_id
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        return Err("remote SSH filesystem is not migrated to Tauri host yet".to_string());
    }
    let (resolved, _) = authorize_path(ctx.app, &request.file_path)?;
    let mut file = std::fs::File::open(&resolved)
        .map_err(|error| format!("ENOENT: no such file or directory: {error}"))?;
    let file_len = file
        .metadata()
        .map_err(|error| format!("stat {}: {error}", resolved.display()))?
        .len();
    if request.offset >= file_len || request.length == 0 {
        return Ok(serde_json::json!({
            "contentBase64": "",
            "bytesRead": 0,
            "eof": request.offset >= file_len,
        }));
    }
    file.seek(SeekFrom::Start(request.offset))
        .map_err(|error| format!("seek {}: {error}", resolved.display()))?;
    let to_read = request.length.min(MAX_READ_CHUNK_BYTES);
    let mut buf = vec![0u8; to_read];
    let bytes_read = file
        .read(&mut buf)
        .map_err(|error| format!("read {}: {error}", resolved.display()))?;
    buf.truncate(bytes_read);
    let eof = request.offset.saturating_add(bytes_read as u64) >= file_len;
    Ok(serde_json::json!({
        "contentBase64": encode_base64(&buf),
        "bytesRead": bytes_read,
        "eof": eof,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SearchRequest {
    query: String,
    root_path: String,
    #[serde(default)]
    case_sensitive: Option<bool>,
    #[serde(default)]
    whole_word: Option<bool>,
    #[serde(default)]
    use_regex: Option<bool>,
    #[serde(default)]
    include_pattern: Option<String>,
    #[serde(default)]
    exclude_pattern: Option<String>,
    #[serde(default)]
    max_results: Option<usize>,
    #[serde(default)]
    connection_id: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchMatch {
    line: usize,
    column: usize,
    match_length: usize,
    line_content: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchFileResult {
    file_path: String,
    relative_path: String,
    matches: Vec<SearchMatch>,
    match_count: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchResult {
    files: Vec<SearchFileResult>,
    total_matches: usize,
    truncated: bool,
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn find_line_matches(
    line: &str,
    query: &str,
    case_sensitive: bool,
    whole_word: bool,
) -> Vec<(usize, usize)> {
    let haystack = if case_sensitive {
        line.to_string()
    } else {
        line.to_lowercase()
    };
    let needle = if case_sensitive {
        query.to_string()
    } else {
        query.to_lowercase()
    };
    if needle.is_empty() {
        return Vec::new();
    }
    let mut matches = Vec::new();
    let mut offset = 0;
    while let Some(pos) = haystack[offset..].find(&needle) {
        let start = offset + pos;
        let end = start + needle.len();
        let word_ok = if whole_word {
            let left_ok = start == 0 || !is_word_byte(haystack.as_bytes()[start - 1]);
            let right_ok = end >= haystack.len() || !is_word_byte(haystack.as_bytes()[end]);
            left_ok && right_ok
        } else {
            true
        };
        if word_ok {
            let col = haystack[..start].chars().count() + 1;
            let len = needle.chars().count();
            matches.push((col, len));
        }
        offset = end.max(start + 1);
    }
    matches
}

fn search_with_rg(
    root: &Path,
    request: &SearchRequest,
    max_matches: usize,
    cancel: &crate::cancellation::CancelToken,
) -> Option<SearchResult> {
    let mut cmd = std::process::Command::new("rg");
    cmd.args(["--json", "--line-number", "--column"]);
    if !request.case_sensitive.unwrap_or(false) {
        cmd.arg("--ignore-case");
    }
    if request.whole_word.unwrap_or(false) {
        cmd.arg("--word-regexp");
    }
    if !request.use_regex.unwrap_or(false) {
        cmd.arg("--fixed-strings");
    }
    if let Some(inc) = request
        .include_pattern
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        for glob in inc.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            cmd.args(["--glob", glob]);
        }
    }
    if let Some(exc) = request
        .exclude_pattern
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        for glob in exc.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            cmd.args(["--glob", &format!("!{glob}")]);
        }
    }
    cmd.arg("--").arg(&request.query).arg(root);
    let output = crate::cancellation::run_command(&mut cmd, cancel, "fs.search rg").ok()?;
    let code = output.status.code().unwrap_or(2);
    if code != 0 && code != 1 {
        return None;
    }

    let mut files: Vec<SearchFileResult> = Vec::new();
    let mut file_indices: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut total_matches = 0usize;
    let mut truncated = false;

    for raw_line in String::from_utf8_lossy(&output.stdout).lines() {
        let Ok(event) = serde_json::from_str::<Value>(raw_line) else {
            continue;
        };
        if event.get("type").and_then(Value::as_str) != Some("match") {
            continue;
        }
        let Some(data) = event.get("data") else {
            continue;
        };
        let Some(path_text) = data.pointer("/path/text").and_then(Value::as_str) else {
            continue;
        };
        let line_num = data.get("line_number").and_then(Value::as_u64).unwrap_or(1) as usize;
        let line_content = data
            .pointer("/lines/text")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim_end_matches(&['\r', '\n'][..])
            .to_string();
        let submatches = data
            .get("submatches")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let full_path = Path::new(path_text);
        let rel = full_path
            .strip_prefix(root)
            .unwrap_or(full_path)
            .to_string_lossy()
            .replace('\\', "/");
        for sub in submatches {
            if total_matches >= max_matches {
                truncated = true;
                break;
            }
            let start = sub.get("start").and_then(Value::as_u64).unwrap_or(0) as usize;
            let end = sub
                .get("end")
                .and_then(Value::as_u64)
                .unwrap_or(start as u64) as usize;
            let col = line_content
                .get(..start)
                .map(|s| s.chars().count() + 1)
                .unwrap_or(start + 1);
            let match_len = line_content
                .get(start..end)
                .map(|s| s.chars().count())
                .unwrap_or(end.saturating_sub(start));
            let idx = *file_indices.entry(rel.clone()).or_insert_with(|| {
                let next = files.len();
                files.push(SearchFileResult {
                    file_path: path_text.to_string(),
                    relative_path: rel.clone(),
                    matches: Vec::new(),
                    match_count: 0,
                });
                next
            });
            files[idx].matches.push(SearchMatch {
                line: line_num,
                column: col,
                match_length: match_len.max(1),
                line_content: line_content.clone(),
            });
            files[idx].match_count += 1;
            total_matches += 1;
        }
        if truncated {
            break;
        }
    }

    Some(SearchResult {
        files,
        total_matches,
        truncated,
    })
}

fn search_in_root_fallback(
    root: &Path,
    request: &SearchRequest,
    max_matches: usize,
    cancel: &crate::cancellation::CancelToken,
) -> SearchResult {
    let candidate_files = list_files_in_root(root, &[], None, false, HARD_LIST_FILES_MAX);
    let case_sensitive = request.case_sensitive.unwrap_or(false);
    let whole_word = request.whole_word.unwrap_or(false);
    let mut files = Vec::new();
    let mut total_matches = 0usize;
    let mut truncated = false;

    for rel in candidate_files {
        if truncated || cancel.is_cancelled() {
            break;
        }
        let full = root.join(&rel);
        let Ok(meta) = std::fs::metadata(&full) else {
            continue;
        };
        if meta.len() > MAX_SEARCH_FILE_BYTES {
            continue;
        }
        let Ok(bytes) = std::fs::read(&full) else {
            continue;
        };
        if bytes[..bytes.len().min(8_192)].contains(&0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        let mut file_matches = Vec::new();
        for (idx, line) in text.lines().enumerate() {
            for (col, match_len) in
                find_line_matches(line, &request.query, case_sensitive, whole_word)
            {
                if total_matches >= max_matches || cancel.is_cancelled() {
                    truncated = true;
                    break;
                }
                file_matches.push(SearchMatch {
                    line: idx + 1,
                    column: col,
                    match_length: match_len,
                    line_content: line.to_string(),
                });
                total_matches += 1;
            }
            if truncated {
                break;
            }
        }
        if !file_matches.is_empty() {
            let match_count = file_matches.len();
            files.push(SearchFileResult {
                file_path: full.to_string_lossy().into_owned(),
                relative_path: rel,
                matches: file_matches,
                match_count,
            });
        }
    }

    SearchResult {
        files,
        total_matches,
        truncated,
    }
}

fn fs_search(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let value = params.ok_or_else(|| "fs.search requires params".to_string())?;
    let request: SearchRequest = serde_json::from_value(value)
        .map_err(|error| format!("invalid fs.search args: {error}"))?;
    if request
        .connection_id
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
    {
        return Err("remote SSH filesystem is not migrated to Tauri host yet".to_string());
    }
    if request.query.is_empty() {
        return to_host_value(SearchResult {
            files: Vec::new(),
            total_matches: 0,
            truncated: false,
        });
    }
    let (resolved, _) = authorize_path(ctx.app, &request.root_path)?;
    let max_matches = request
        .max_results
        .unwrap_or(DEFAULT_SEARCH_MAX_MATCHES)
        .clamp(1, HARD_SEARCH_MAX_MATCHES);
    let result = search_with_rg(&resolved, &request, max_matches, &ctx.cancel)
        .unwrap_or_else(|| search_in_root_fallback(&resolved, &request, max_matches, &ctx.cancel));
    ctx.cancel.check("fs.search")?;
    to_host_value(result)
}

const LOCAL_LOG_TAIL_CHUNK_BYTES: u64 = 65_536;

fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if !clean.len().is_multiple_of(4) {
        return Err("invalid base64 length".to_string());
    }
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    let (quads, _) = clean.as_chunks::<4>();
    for quad in quads {
        let a = val(quad[0]).ok_or_else(|| "invalid base64 char".to_string())?;
        let b = val(quad[1]).ok_or_else(|| "invalid base64 char".to_string())?;
        let c = if quad[2] == b'=' {
            None
        } else {
            Some(val(quad[2]).ok_or_else(|| "invalid base64 char".to_string())?)
        };
        let d = if quad[3] == b'=' {
            None
        } else {
            Some(val(quad[3]).ok_or_else(|| "invalid base64 char".to_string())?)
        };
        out.push((a << 2) | (b >> 4));
        if let Some(c_val) = c {
            out.push((b << 4) | (c_val >> 2));
            if let Some(d_val) = d {
                out.push((c_val << 6) | d_val);
            }
        } else if d.is_some() {
            return Err("invalid base64 padding".to_string());
        }
    }
    Ok(out)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub(crate) fn write_file_bytes_inner(
    resolved: &Path,
    bytes: &[u8],
    expected_sha256: Option<&str>,
    allow_missing: bool,
) -> Result<Value, String> {
    let target = match std::fs::canonicalize(resolved) {
        Ok(canonical) => canonical,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => resolved.to_path_buf(),
        Err(error) => return Err(format!("stat {}: {error}", resolved.display())),
    };

    let existing_meta = match std::fs::metadata(&target) {
        Ok(meta) => {
            if !meta.is_file() {
                return Err("target path is not a regular file".to_string());
            }
            Some(meta)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(format!("stat {}: {error}", target.display())),
    };

    if let Some(expected) = expected_sha256 {
        match existing_meta.as_ref() {
            None if !allow_missing => {
                return Ok(serde_json::json!({ "ok": false, "diskConflict": "missing" }));
            }
            Some(_) => {
                let current_bytes = std::fs::read(&target)
                    .map_err(|error| format!("read {}: {error}", target.display()))?;
                if sha256_hex(&current_bytes) != expected {
                    return Ok(serde_json::json!({ "ok": false, "diskConflict": "changed" }));
                }
            }
            None => {}
        }
    }

    let Some(parent) = target.parent() else {
        return Err("writeFileBytes target has no parent directory".to_string());
    };
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("create parent dir {}: {error}", parent.display()))?;

    let base_name = target
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let nonce = storage::random_uuid_v4().unwrap_or_else(|_| storage::now_millis().to_string());
    let temp = parent.join(format!(".{base_name}.orca-save-{nonce}"));

    if let Err(error) = std::fs::write(&temp, bytes) {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("write temp {}: {error}", temp.display()));
    }

    #[cfg(unix)]
    if let Some(meta) = existing_meta.as_ref() {
        let _ = std::fs::set_permissions(&temp, meta.permissions());
    }

    if let Err(error) = std::fs::rename(&temp, &target) {
        let _ = std::fs::remove_file(&temp);
        return Err(format!(
            "rename {} -> {}: {error}",
            temp.display(),
            target.display()
        ));
    }

    Ok(serde_json::json!({ "ok": true }))
}

fn fs_write_file_bytes(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.writeFileBytes requires params".to_string())?;
    reject_remote_connection(&params)?;
    let file_path = params
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.writeFileBytes requires filePath".to_string())?;
    let bytes = if let Some(b64) = params.get("contentBase64").and_then(Value::as_str) {
        decode_base64(b64)?
    } else if let Some(arr) = params.get("bytes").and_then(Value::as_array) {
        arr.iter()
            .map(|v| {
                v.as_u64()
                    .and_then(|n| u8::try_from(n).ok())
                    .ok_or_else(|| "invalid byte entry in fs.writeFileBytes".to_string())
            })
            .collect::<Result<Vec<u8>, _>>()?
    } else {
        return Err("fs.writeFileBytes requires contentBase64".to_string());
    };
    let expected_sha256 = params
        .pointer("/diskPrecondition/expectedSha256")
        .and_then(Value::as_str);
    let allow_missing = params
        .pointer("/diskPrecondition/allowMissing")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let (resolved, _) = authorize_path(ctx.app, file_path)?;
    write_file_bytes_inner(&resolved, &bytes, expected_sha256, allow_missing)
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MarkdownDocument {
    file_path: String,
    relative_path: String,
    basename: String,
    name: String,
}

fn is_markdown_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .is_some_and(|ext| matches!(ext.as_str(), "md" | "mdx" | "markdown"))
}

fn markdown_doc_from_rel(root: &Path, rel: &str) -> MarkdownDocument {
    let normalized_rel = rel.trim_start_matches("./").replace('\\', "/");
    let full = root.join(&normalized_rel);
    let basename = Path::new(&normalized_rel)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&normalized_rel)
        .to_string();
    let name = Path::new(&basename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&basename)
        .to_string();
    MarkdownDocument {
        file_path: full.to_string_lossy().into_owned(),
        relative_path: normalized_rel,
        basename,
        name,
    }
}

fn walk_markdown_files(root: &Path, dir: &Path, out: &mut Vec<MarkdownDocument>) {
    if out.len() >= HARD_LIST_FILES_MAX {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= HARD_LIST_FILES_MAX {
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
        if name_str == "node_modules" || (name_str.starts_with('.') && name_str != ".github") {
            continue;
        }
        let path = entry.path();
        if ft.is_dir() {
            walk_markdown_files(root, &path, out);
        } else if ft.is_file() && is_markdown_extension(&path) {
            if let Ok(rel_path) = path.strip_prefix(root) {
                let rel = rel_path.to_string_lossy().replace('\\', "/");
                out.push(markdown_doc_from_rel(root, &rel));
            }
        }
    }
}

pub(crate) fn list_markdown_documents_inner(root: &Path) -> Vec<MarkdownDocument> {
    let mut cmd = std::process::Command::new("rg");
    cmd.current_dir(root).args([
        "--files",
        "--hidden",
        "--no-ignore",
        "--no-config",
        "--null",
        "--path-separator",
        "/",
        "--glob",
        "*.{[mM][dD],[mM][dD][xX],[mM][aA][rR][kK][dD][oO][wW][nN]}",
        "--glob",
        "!**/.*/",
        "--glob",
        "**/.github/",
        "--glob",
        "!**/node_modules/",
        ".",
    ]);
    let mut docs = if let Ok(output) = cmd.output() {
        let code = output.status.code().unwrap_or(2);
        if code == 0 || code == 1 {
            output
                .stdout
                .split(|&b| b == 0)
                .filter(|slice| !slice.is_empty())
                .map(|slice| {
                    let rel = String::from_utf8_lossy(slice);
                    markdown_doc_from_rel(root, &rel)
                })
                .take(HARD_LIST_FILES_MAX)
                .collect()
        } else {
            let mut fallback = Vec::new();
            walk_markdown_files(root, root, &mut fallback);
            fallback
        }
    } else {
        let mut fallback = Vec::new();
        walk_markdown_files(root, root, &mut fallback);
        fallback
    };
    docs.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    docs
}

fn fs_list_markdown_documents(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.listMarkdownDocuments requires params".to_string())?;
    reject_remote_connection(&params)?;
    let root_path = params
        .get("rootPath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.listMarkdownDocuments requires rootPath".to_string())?;
    let (resolved, _) = authorize_path(ctx.app, root_path)?;
    to_host_value(list_markdown_documents_inner(&resolved))
}

pub(crate) fn find_symlink_below_root_inner(
    root: &Path,
    target: &Path,
    first_only: bool,
) -> Result<Option<String>, String> {
    let norm_root = normalize_lexical(root);
    let norm_target = normalize_lexical(target);
    let Ok(rel) = norm_target.strip_prefix(&norm_root) else {
        return Ok(None);
    };
    if rel.as_os_str().is_empty() {
        return Ok(None);
    }
    let mut current = norm_root;
    let mut found: Option<String> = None;
    for comp in rel.components() {
        current.push(comp.as_os_str());
        let meta = std::fs::symlink_metadata(&current)
            .map_err(|error| format!("lstat {}: {error}", current.display()))?;
        if meta.file_type().is_symlink() {
            found = Some(current.to_string_lossy().into_owned());
            if first_only {
                return Ok(found);
            }
        }
    }
    Ok(found)
}

fn fs_find_symlink_below_root(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.findSymlinkBelowRoot requires params".to_string())?;
    let root_path = params
        .get("rootPath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.findSymlinkBelowRoot requires rootPath".to_string())?;
    let target_path = params
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.findSymlinkBelowRoot requires path".to_string())?;
    let first_only = params.get("which").and_then(Value::as_str) == Some("first");
    // Authorize against roots using lexical root check matching Electron (lstats walk without reading target).
    let (resolved_root, _) = authorize_path(ctx.app, root_path)?;
    let root_input = Path::new(root_path);
    let target_input = Path::new(target_path);
    let result = if target_input.starts_with(root_input) {
        find_symlink_below_root_inner(root_input, target_input, first_only)?
    } else {
        find_symlink_below_root_inner(&resolved_root, target_input, first_only)?
    };
    to_host_value(result)
}

fn log_file_identity(meta: &std::fs::Metadata) -> String {
    let created_ms = meta
        .created()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs_f64() * 1000.0)
        .unwrap_or(0.0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        format!("{}:{}:{}", meta.dev(), meta.ino(), created_ms)
    }
    #[cfg(not(unix))]
    {
        format!("0:0:{created_ms}")
    }
}

pub(crate) fn read_local_log_tail_inner(
    resolved: &Path,
    from_byte_offset: u64,
    expected_identity: Option<&str>,
) -> Result<Value, String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(resolved)
        .map_err(|error| format!("ENOENT: no such file or directory: {error}"))?;
    let initial_stats = file
        .metadata()
        .map_err(|error| format!("stat {}: {error}", resolved.display()))?;
    if !initial_stats.is_file() {
        return Err("Local log tail target is not a file".to_string());
    }
    let file_identity = log_file_identity(&initial_stats);
    let initial_size = initial_stats.len();
    if from_byte_offset > initial_size
        || expected_identity.is_some_and(|expected| expected != file_identity)
    {
        return Ok(serde_json::json!({
            "contentBase64": "",
            "nextByteOffset": 0,
            "fileSize": initial_size,
            "fileIdentity": file_identity,
            "hasMore": initial_size > 0,
            "reset": true,
        }));
    }

    let to_read = LOCAL_LOG_TAIL_CHUNK_BYTES.min(initial_size - from_byte_offset) as usize;
    let mut buf = vec![0u8; to_read];
    if to_read > 0 {
        file.seek(SeekFrom::Start(from_byte_offset))
            .map_err(|error| format!("seek {}: {error}", resolved.display()))?;
    }
    let bytes_read = if to_read > 0 {
        file.read(&mut buf)
            .map_err(|error| format!("read {}: {error}", resolved.display()))?
    } else {
        0
    };
    buf.truncate(bytes_read);
    let next_byte_offset = from_byte_offset.saturating_add(bytes_read as u64);
    let final_stats = file
        .metadata()
        .map_err(|error| format!("stat {}: {error}", resolved.display()))?;
    let final_size = final_stats.len();
    if next_byte_offset > final_size {
        return Ok(serde_json::json!({
            "contentBase64": "",
            "nextByteOffset": 0,
            "fileSize": final_size,
            "fileIdentity": file_identity,
            "hasMore": final_size > 0,
            "reset": true,
        }));
    }
    Ok(serde_json::json!({
        "contentBase64": encode_base64(&buf),
        "nextByteOffset": next_byte_offset,
        "fileSize": final_size,
        "fileIdentity": file_identity,
        "hasMore": next_byte_offset < final_size,
        "reset": false,
    }))
}

fn fs_read_local_log_tail(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.readLocalLogTail requires params".to_string())?;
    let file_path = params
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.readLocalLogTail requires filePath".to_string())?;
    let from_byte_offset = params
        .get("fromByteOffset")
        .and_then(Value::as_u64)
        .ok_or_else(|| "Invalid local log tail byte offset".to_string())?;
    let expected_identity = params.get("expectedIdentity").and_then(Value::as_str);
    let (resolved, _) = authorize_path(ctx.app, file_path)?;
    read_local_log_tail_inner(&resolved, from_byte_offset, expected_identity)
}

fn fs_cancel_request(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

const NATIVE_FILE_DROP_MAX_PATHS: usize = 256;
const NATIVE_FILE_DROP_MAX_PATH_BYTES: usize = 256 * 1024;

fn active_log_tails() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    static MAP: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

struct DownloadTransfer {
    dest_path: PathBuf,
    tmp_path: PathBuf,
}

fn active_download_transfers() -> &'static Mutex<HashMap<String, DownloadTransfer>> {
    static MAP: OnceLock<Mutex<HashMap<String, DownloadTransfer>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn fs_start_local_log_tail(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.startLocalLogTail requires params".to_string())?;
    let file_path = params
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.startLocalLogTail requires filePath".to_string())?;
    let subscription_id = params
        .get("subscriptionId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "fs.startLocalLogTail requires subscriptionId".to_string())?
        .to_string();
    let (resolved, _) = authorize_path(ctx.app, file_path)?;

    let stop_flag = Arc::new(AtomicBool::new(false));
    if let Ok(mut map) = active_log_tails().lock() {
        if let Some(prev) = map.insert(subscription_id.clone(), Arc::clone(&stop_flag)) {
            prev.store(true, Ordering::Relaxed);
        }
    }

    let app = ctx.app.clone();
    std::thread::spawn(move || {
        let mut last_meta = std::fs::metadata(&resolved).ok();
        let mut last_identity = last_meta.as_ref().map(log_file_identity);
        let mut last_size = last_meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let mut last_mtime = last_meta.as_ref().and_then(|m| m.modified().ok());

        while !stop_flag.load(Ordering::Relaxed) {
            std::thread::sleep(std::time::Duration::from_millis(250));
            if stop_flag.load(Ordering::Relaxed) {
                break;
            }
            let current_meta = std::fs::metadata(&resolved).ok();
            let current_identity = current_meta.as_ref().map(log_file_identity);
            let current_size = current_meta.as_ref().map(|m| m.len()).unwrap_or(0);
            let current_mtime = current_meta.as_ref().and_then(|m| m.modified().ok());

            if current_identity != last_identity {
                let _ = app.emit(
                    "host:fs:localLogTailChanged",
                    json!({
                        "subscriptionId": subscription_id,
                        "eventType": "rename",
                    }),
                );
                last_identity = current_identity;
                last_size = current_size;
                last_mtime = current_mtime;
                last_meta = current_meta;
            } else if current_size != last_size || current_mtime != last_mtime {
                let _ = app.emit(
                    "host:fs:localLogTailChanged",
                    json!({
                        "subscriptionId": subscription_id,
                        "eventType": "change",
                    }),
                );
                last_size = current_size;
                last_mtime = current_mtime;
                last_meta = current_meta;
            }
            let _ = &last_meta;
        }
    });

    Ok(Value::Null)
}

fn fs_stop_local_log_tail(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    if let Some(sub_id) = params
        .as_ref()
        .and_then(|p| p.get("subscriptionId"))
        .and_then(Value::as_str)
    {
        if let Ok(mut map) = active_log_tails().lock() {
            if let Some(flag) = map.remove(sub_id) {
                flag.store(true, Ordering::Relaxed);
            }
        }
    }
    Ok(Value::Null)
}

fn sanitize_suggested_filename(raw: &str) -> String {
    let base = raw
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if base.is_empty() || base == "." || base == ".." {
        "download".to_string()
    } else {
        base
    }
}

fn fs_save_downloaded_file(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.saveDownloadedFile requires params".to_string())?;
    let suggested = params
        .get("suggestedName")
        .and_then(Value::as_str)
        .ok_or_else(|| "suggestedName is required".to_string())?;
    let content = params
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(|| "content is required".to_string())?;
    let encoding = params
        .get("encoding")
        .and_then(Value::as_str)
        .unwrap_or("utf8");

    let clean_name = sanitize_suggested_filename(suggested);
    let Some(dest_str) = os_dialogs::save_file("Save file", None, Some(&clean_name))? else {
        return Ok(json!({ "canceled": true }));
    };
    let dest_path = PathBuf::from(&dest_str);
    let bytes = match encoding {
        "base64" => decode_base64(content)?,
        "utf8" => content.as_bytes().to_vec(),
        other => return Err(format!("unsupported encoding: {other}")),
    };
    let tmp_name = format!(".orca-save-{}.tmp", catalog::random_id()?);
    let tmp_path = dest_path
        .parent()
        .map(|p| p.join(&tmp_name))
        .unwrap_or_else(|| PathBuf::from(&tmp_name));
    std::fs::write(&tmp_path, &bytes).map_err(|e| format!("write download temp: {e}"))?;
    if let Err(e) = std::fs::rename(&tmp_path, &dest_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("finalize download {}: {e}", dest_path.display()));
    }
    Ok(json!({
        "canceled": false,
        "destinationPath": dest_str,
    }))
}

fn start_download_transfer_at(
    map: &Mutex<HashMap<String, DownloadTransfer>>,
    dest_path: PathBuf,
) -> Result<String, String> {
    let transfer_id = catalog::random_id()?;
    let tmp_name = format!(".orca-download-{transfer_id}.tmp");
    let tmp_path = dest_path
        .parent()
        .map(|p| p.join(&tmp_name))
        .unwrap_or_else(|| PathBuf::from(&tmp_name));
    std::fs::File::create(&tmp_path)
        .map_err(|e| format!("create download temp {}: {e}", tmp_path.display()))?;
    let mut guard = map
        .lock()
        .map_err(|_| "download transfer lock poisoned".to_string())?;
    guard.insert(
        transfer_id.clone(),
        DownloadTransfer {
            dest_path,
            tmp_path,
        },
    );
    Ok(transfer_id)
}

fn append_download_chunk_inner(
    map: &Mutex<HashMap<String, DownloadTransfer>>,
    transfer_id: &str,
    content_base64: &str,
) -> Result<(), String> {
    use std::io::Write;
    let tmp_path = {
        let guard = map
            .lock()
            .map_err(|_| "download transfer lock poisoned".to_string())?;
        guard
            .get(transfer_id)
            .map(|t| t.tmp_path.clone())
            .ok_or_else(|| format!("unknown download transfer: {transfer_id}"))?
    };
    let bytes = decode_base64(content_base64)?;
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&tmp_path)
        .map_err(|e| format!("open download temp {}: {e}", tmp_path.display()))?;
    file.write_all(&bytes)
        .map_err(|e| format!("append download temp {}: {e}", tmp_path.display()))?;
    Ok(())
}

fn finish_download_inner(
    map: &Mutex<HashMap<String, DownloadTransfer>>,
    transfer_id: &str,
) -> Result<String, String> {
    let transfer = {
        let mut guard = map
            .lock()
            .map_err(|_| "download transfer lock poisoned".to_string())?;
        guard
            .remove(transfer_id)
            .ok_or_else(|| format!("unknown download transfer: {transfer_id}"))?
    };
    if let Err(e) = std::fs::rename(&transfer.tmp_path, &transfer.dest_path) {
        let _ = std::fs::remove_file(&transfer.tmp_path);
        return Err(format!(
            "finalize download {}: {e}",
            transfer.dest_path.display()
        ));
    }
    Ok(transfer.dest_path.to_string_lossy().into_owned())
}

fn cancel_download_inner(
    map: &Mutex<HashMap<String, DownloadTransfer>>,
    transfer_id: &str,
) -> Result<(), String> {
    let transfer = {
        let mut guard = map
            .lock()
            .map_err(|_| "download transfer lock poisoned".to_string())?;
        guard.remove(transfer_id)
    };
    if let Some(t) = transfer {
        let _ = std::fs::remove_file(&t.tmp_path);
    }
    Ok(())
}

fn fs_start_downloaded_file(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.startDownloadedFile requires params".to_string())?;
    let suggested = params
        .get("suggestedName")
        .and_then(Value::as_str)
        .ok_or_else(|| "suggestedName is required".to_string())?;
    let clean_name = sanitize_suggested_filename(suggested);
    let Some(dest_str) = os_dialogs::save_file("Save file", None, Some(&clean_name))? else {
        return Ok(json!({ "canceled": true }));
    };
    let transfer_id =
        start_download_transfer_at(active_download_transfers(), PathBuf::from(&dest_str))?;
    Ok(json!({
        "canceled": false,
        "transferId": transfer_id,
        "destinationPath": dest_str,
    }))
}

fn fs_append_downloaded_file_chunk(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params =
        params.ok_or_else(|| "fs.appendDownloadedFileChunk requires params".to_string())?;
    let transfer_id = params
        .get("transferId")
        .and_then(Value::as_str)
        .ok_or_else(|| "transferId is required".to_string())?;
    let content_base64 = params
        .get("contentBase64")
        .and_then(Value::as_str)
        .ok_or_else(|| "contentBase64 is required".to_string())?;
    append_download_chunk_inner(active_download_transfers(), transfer_id, content_base64)?;
    Ok(json!({ "ok": true }))
}

fn fs_finish_downloaded_file(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.finishDownloadedFile requires params".to_string())?;
    let transfer_id = params
        .get("transferId")
        .and_then(Value::as_str)
        .ok_or_else(|| "transferId is required".to_string())?;
    let dest = finish_download_inner(active_download_transfers(), transfer_id)?;
    Ok(json!({
        "canceled": false,
        "destinationPath": dest,
    }))
}

fn fs_cancel_downloaded_file(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.cancelDownloadedFile requires params".to_string())?;
    let transfer_id = params
        .get("transferId")
        .and_then(Value::as_str)
        .ok_or_else(|| "transferId is required".to_string())?;
    cancel_download_inner(active_download_transfers(), transfer_id)?;
    Ok(json!({ "ok": true }))
}

fn prepare_dropped_paths_inner(paths: &[String]) -> Value {
    let path_count = paths.len();
    if path_count > NATIVE_FILE_DROP_MAX_PATHS {
        return json!({
            "paths": [],
            "failures": [{
                "byteLength": 0,
                "pathCount": path_count,
                "reason": "too-many-paths",
                "target": "rejected",
            }],
        });
    }
    let total_bytes: usize = paths.iter().map(|p| p.len()).sum();
    if total_bytes > NATIVE_FILE_DROP_MAX_PATH_BYTES {
        return json!({
            "paths": [],
            "failures": [{
                "byteLength": total_bytes,
                "pathCount": path_count,
                "reason": "paths-too-large",
                "target": "rejected",
            }],
        });
    }
    let mut accepted = Vec::new();
    let mut unresolved_count = 0usize;
    for raw in paths {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.contains('\0') {
            unresolved_count += 1;
            continue;
        }
        let p = Path::new(trimmed);
        if p.exists() {
            accepted.push(trimmed.to_string());
        } else {
            unresolved_count += 1;
        }
    }
    let mut failures = Vec::new();
    if unresolved_count > 0 && accepted.is_empty() {
        failures.push(json!({
            "byteLength": total_bytes,
            "pathCount": path_count,
            "reason": "unresolved-paths",
            "target": "rejected",
        }));
    }
    json!({
        "paths": accepted,
        "failures": failures,
    })
}

fn fs_prepare_dropped_paths(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.prepareDroppedPaths requires params".to_string())?;
    let paths: Vec<String> = params
        .get("paths")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Ok(prepare_dropped_paths_inner(&paths))
}

fn unique_dest_path(dest_dir: &Path, file_name: &str) -> (PathBuf, bool) {
    let direct = dest_dir.join(file_name);
    if !direct.exists() {
        return (direct, false);
    }
    let p = Path::new(file_name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(file_name);
    let ext = p.extension().and_then(|s| s.to_str());
    for n in 2..10_000 {
        let candidate_name = match ext {
            Some(e) if !e.is_empty() => format!("{stem} ({n}).{e}"),
            _ => format!("{stem} ({n})"),
        };
        let candidate = dest_dir.join(candidate_name);
        if !candidate.exists() {
            return (candidate, true);
        }
    }
    (dest_dir.join(format!("{stem}-copy")), true)
}

fn copy_dir_no_symlinks(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("create dir {}: {e}", dst.display()))?;
    for entry in std::fs::read_dir(src).map_err(|e| format!("read dir {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| format!("read dir entry: {e}"))?;
        let file_type = entry
            .file_type()
            .map_err(|e| format!("stat dir entry: {e}"))?;
        if file_type.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_no_symlinks(&entry.path(), &target)?;
        } else if file_type.is_file() {
            std::fs::copy(entry.path(), &target)
                .map_err(|e| format!("copy {}: {e}", entry.path().display()))?;
        }
    }
    Ok(())
}

fn import_external_paths_inner(source_paths: &[String], dest_dir: &Path) -> Vec<Value> {
    let mut results = Vec::new();
    for raw in source_paths {
        let src = Path::new(raw);
        let meta = match std::fs::symlink_metadata(src) {
            Ok(m) => m,
            Err(err) => {
                let reason = match err.kind() {
                    std::io::ErrorKind::NotFound => "missing",
                    std::io::ErrorKind::PermissionDenied => "permission-denied",
                    _ => "unsupported",
                };
                results.push(json!({
                    "sourcePath": raw,
                    "status": "skipped",
                    "reason": reason,
                }));
                continue;
            }
        };
        let ft = meta.file_type();
        if ft.is_symlink() {
            results.push(json!({
                "sourcePath": raw,
                "status": "skipped",
                "reason": "symlink",
            }));
            continue;
        }
        if !ft.is_file() && !ft.is_dir() {
            results.push(json!({
                "sourcePath": raw,
                "status": "skipped",
                "reason": "unsupported",
            }));
            continue;
        }
        let Some(file_name) = src.file_name().and_then(|s| s.to_str()) else {
            results.push(json!({
                "sourcePath": raw,
                "status": "skipped",
                "reason": "unsupported",
            }));
            continue;
        };
        let (dest_path, renamed) = unique_dest_path(dest_dir, file_name);
        let copy_res = if ft.is_dir() {
            copy_dir_no_symlinks(src, &dest_path).map(|()| "directory")
        } else {
            std::fs::copy(src, &dest_path)
                .map(|_| "file")
                .map_err(|e| format!("copy {}: {e}", src.display()))
        };
        match copy_res {
            Ok(kind) => results.push(json!({
                "sourcePath": raw,
                "status": "imported",
                "destPath": dest_path.to_string_lossy().into_owned(),
                "kind": kind,
                "renamed": renamed,
            })),
            Err(reason) => results.push(json!({
                "sourcePath": raw,
                "status": "failed",
                "reason": reason,
            })),
        }
    }
    results
}

fn fs_import_external_paths(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.importExternalPaths requires params".to_string())?;
    reject_remote_connection(&params)?;
    let dest_dir_raw = params
        .get("destDir")
        .and_then(Value::as_str)
        .ok_or_else(|| "destDir is required".to_string())?;
    let (dest_dir, _) = authorize_path(ctx.app, dest_dir_raw)?;
    if params.get("ensureDir").and_then(Value::as_bool) == Some(true) {
        std::fs::create_dir_all(&dest_dir)
            .map_err(|e| format!("create destDir {}: {e}", dest_dir.display()))?;
    }
    let source_paths: Vec<String> = params
        .get("sourcePaths")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let results = import_external_paths_inner(&source_paths, &dest_dir);
    Ok(json!({ "results": results }))
}

fn resolve_dropped_paths_inner(paths: &[String]) -> Value {
    let mut resolved_paths = Vec::new();
    let mut skipped = Vec::new();
    let mut failed = Vec::new();
    for raw in paths {
        let p = Path::new(raw);
        match std::fs::symlink_metadata(p) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    skipped.push(json!({ "sourcePath": raw, "reason": "symlink" }));
                } else if !meta.file_type().is_file() && !meta.file_type().is_dir() {
                    skipped.push(json!({ "sourcePath": raw, "reason": "unsupported" }));
                } else {
                    match std::fs::canonicalize(p) {
                        Ok(canon) => resolved_paths.push(canon.to_string_lossy().into_owned()),
                        Err(e) => {
                            failed.push(json!({ "sourcePath": raw, "reason": e.to_string() }))
                        }
                    }
                }
            }
            Err(err) => {
                let reason = match err.kind() {
                    std::io::ErrorKind::NotFound => "missing",
                    std::io::ErrorKind::PermissionDenied => "permission-denied",
                    _ => "unsupported",
                };
                skipped.push(json!({ "sourcePath": raw, "reason": reason }));
            }
        }
    }
    json!({
        "resolvedPaths": resolved_paths,
        "skipped": skipped,
        "failed": failed,
    })
}

fn fs_resolve_dropped_paths_for_agent(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let params =
        params.ok_or_else(|| "fs.resolveDroppedPathsForAgent requires params".to_string())?;
    reject_remote_connection(&params)?;
    let worktree_raw = params
        .get("worktreePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "worktreePath is required".to_string())?;
    let _ = authorize_path(ctx.app, worktree_raw)?;
    let paths: Vec<String> = params
        .get("paths")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Ok(resolve_dropped_paths_inner(&paths))
}

fn preview_grants() -> &'static Mutex<HashMap<String, PathBuf>> {
    static GRANTS: OnceLock<Mutex<HashMap<String, PathBuf>>> = OnceLock::new();
    GRANTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn active_worktree_watchers() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
    static WATCHERS: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
    WATCHERS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn resolve_preview_url_path(
    grants: &Mutex<HashMap<String, PathBuf>>,
    app: Option<&tauri::AppHandle>,
    url: &str,
) -> Result<PathBuf, String> {
    if let Ok(map) = grants.lock() {
        if let Some(granted) = map.get(url) {
            return Ok(granted.clone());
        }
    }
    if let Some(raw_path) = url.strip_prefix("file://") {
        if let Some(app_handle) = app {
            let (authorized, _) = authorize_path(app_handle, raw_path)?;
            return Ok(authorized);
        }
    }
    Err("preview grant not found".to_string())
}

fn read_preview_range_from_path(
    path: &Path,
    offset: u64,
    length: usize,
) -> Result<Vec<u8>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let capped = length.min(MAX_READ_CHUNK_BYTES);
    let mut file = std::fs::File::open(path)
        .map_err(|error| format!("open preview file {}: {error}", path.display()))?;
    file.seek(SeekFrom::Start(offset))
        .map_err(|error| format!("seek preview file {}: {error}", path.display()))?;
    let mut buf = vec![0u8; capped];
    let n = file
        .read(&mut buf)
        .map_err(|error| format!("read preview file {}: {error}", path.display()))?;
    buf.truncate(n);
    Ok(buf)
}

fn fs_read_preview_range(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.readPreviewRange requires params".to_string())?;
    let url = params
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.readPreviewRange requires url".to_string())?;
    let offset = params.get("offset").and_then(Value::as_u64).unwrap_or(0);
    let length = params
        .get("length")
        .and_then(Value::as_u64)
        .unwrap_or(65_536) as usize;

    let path = resolve_preview_url_path(preview_grants(), Some(ctx.app), url)?;
    let bytes = read_preview_range_from_path(&path, offset, length)?;
    Ok(json!({ "contentBase64": encode_base64(&bytes) }))
}

fn guess_preview_mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("pdf") => "application/pdf",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("svg") => "image/svg+xml",
        Some("mp4") => "video/mp4",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        _ => "application/octet-stream",
    }
}

fn fs_grant_runtime_file_preview(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(params) = params else {
        return Ok(Value::Null);
    };
    let candidate = params
        .get("absolutePath")
        .and_then(Value::as_str)
        .map(PathBuf::from)
        .or_else(|| {
            let wt = params.get("worktree").and_then(Value::as_str)?;
            let rel = params.get("relativePath").and_then(Value::as_str)?;
            let base = wt.strip_prefix("path:").unwrap_or(wt);
            Some(PathBuf::from(base).join(rel))
        });
    let Some(raw_path) = candidate else {
        return Ok(Value::Null);
    };
    let Ok((authorized, _)) = authorize_path(ctx.app, &raw_path.to_string_lossy()) else {
        return Ok(Value::Null);
    };
    if !authorized.is_file() {
        return Ok(Value::Null);
    }
    let meta =
        std::fs::metadata(&authorized).map_err(|error| format!("stat preview file: {error}"))?;
    let token = storage::random_uuid_v4()?;
    let media_url = format!("orca-media://{token}");
    if let Ok(mut map) = preview_grants().lock() {
        map.insert(media_url.clone(), authorized.clone());
    }
    let mime = guess_preview_mime(&authorized);
    let mut out = json!({
        "content": "",
        "isBinary": true,
        "mimeType": mime,
        "mediaUrl": media_url,
        "size": meta.len(),
    });
    if mime.starts_with("image/") {
        out["isImage"] = Value::Bool(true);
    }
    Ok(out)
}

fn copy_dir_recursive_plain(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst)
        .map_err(|error| format!("create directory {}: {error}", dst.display()))?;
    for entry in std::fs::read_dir(src)
        .map_err(|error| format!("read directory {}: {error}", src.display()))?
    {
        let entry = entry.map_err(|error| format!("read entry: {error}"))?;
        let meta = std::fs::symlink_metadata(entry.path())
            .map_err(|error| format!("stat entry: {error}"))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_recursive_plain(&entry.path(), &target)?;
        } else if meta.is_file() {
            std::fs::copy(entry.path(), &target)
                .map_err(|error| format!("copy file {}: {error}", target.display()))?;
        }
    }
    Ok(())
}

fn fs_download_file(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.downloadFile requires params".to_string())?;
    reject_remote_connection(&params)?;
    let file_path = params
        .get("filePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.downloadFile requires filePath".to_string())?;
    let (authorized, _) = authorize_path(ctx.app, file_path)?;
    let name = authorized
        .file_name()
        .map(|n| n.to_string_lossy().to_string());
    let Some(dest) = os_dialogs::save_file("Save File As", None, name.as_deref())? else {
        return Ok(json!({ "canceled": true }));
    };
    std::fs::copy(&authorized, &dest)
        .map_err(|error| format!("copy downloaded file to {dest}: {error}"))?;
    Ok(json!({ "canceled": false, "destinationPath": dest }))
}

fn fs_download_folder(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.downloadFolder requires params".to_string())?;
    reject_remote_connection(&params)?;
    let dir_path = params
        .get("dirPath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.downloadFolder requires dirPath".to_string())?;
    let (authorized, _) = authorize_path(ctx.app, dir_path)?;
    let picked = os_dialogs::pick_directories("Select Download Folder", false, None)?;
    let Some(dest_parent) = picked.into_iter().next() else {
        return Ok(json!({ "canceled": true }));
    };
    let folder_name = authorized
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "download".to_string());
    let dest = PathBuf::from(dest_parent).join(folder_name);
    copy_dir_recursive_plain(&authorized, &dest)?;
    Ok(json!({ "canceled": false, "destinationPath": dest.to_string_lossy().to_string() }))
}

fn file_identity_from_metadata(meta: &std::fs::Metadata) -> Value {
    let modified_ms = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    #[cfg(unix)]
    let (inode, device_id) = {
        use std::os::unix::fs::MetadataExt;
        (meta.ino(), meta.dev())
    };
    #[cfg(not(unix))]
    let (inode, device_id) = (0u64, 0u64);
    json!({
        "byteLength": meta.len(),
        "inode": inode,
        "deviceId": device_id,
        "modifiedAtMs": modified_ms,
    })
}

fn collect_staged_dir_entries(
    base: &Path,
    dir: &Path,
    entries: &mut Vec<Value>,
) -> Result<(), String> {
    const MAX_STAGED_ENTRIES: usize = 2_000;
    if entries.len() >= MAX_STAGED_ENTRIES {
        return Ok(());
    }
    let read = std::fs::read_dir(dir)
        .map_err(|error| format!("read staged dir {}: {error}", dir.display()))?;
    for item in read.flatten() {
        if entries.len() >= MAX_STAGED_ENTRIES {
            break;
        }
        let Ok(meta) = std::fs::symlink_metadata(item.path()) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let rel = item
            .path()
            .strip_prefix(base)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if meta.is_dir() {
            entries.push(json!({ "relativePath": rel, "kind": "directory" }));
            collect_staged_dir_entries(base, &item.path(), entries)?;
        } else if meta.is_file() {
            let mut obj = file_identity_from_metadata(&meta);
            obj["relativePath"] = Value::String(rel);
            obj["kind"] = Value::String("file".to_string());
            entries.push(obj);
        }
    }
    Ok(())
}

fn stage_external_paths_inner(source_paths: &[String]) -> Value {
    let mut sources = Vec::with_capacity(source_paths.len());
    for raw in source_paths.iter().take(500) {
        let path = Path::new(raw);
        let meta = match std::fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(err) => {
                let reason = if err.kind() == std::io::ErrorKind::NotFound {
                    "missing"
                } else if err.kind() == std::io::ErrorKind::PermissionDenied {
                    "permission-denied"
                } else {
                    "unsupported"
                };
                sources.push(json!({ "sourcePath": raw, "status": "skipped", "reason": reason }));
                continue;
            }
        };
        if meta.file_type().is_symlink() {
            sources.push(json!({ "sourcePath": raw, "status": "skipped", "reason": "symlink" }));
            continue;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "item".to_string());
        if meta.is_file() {
            let mut entry = file_identity_from_metadata(&meta);
            entry["relativePath"] = Value::String(String::new());
            entry["kind"] = Value::String("file".to_string());
            sources.push(json!({
                "sourcePath": raw,
                "status": "staged",
                "name": name,
                "kind": "file",
                "entries": [entry],
            }));
        } else if meta.is_dir() {
            let mut entries = Vec::new();
            match collect_staged_dir_entries(path, path, &mut entries) {
                Ok(()) => sources.push(json!({
                    "sourcePath": raw,
                    "status": "staged",
                    "name": name,
                    "kind": "directory",
                    "entries": entries,
                })),
                Err(reason) => {
                    sources.push(json!({ "sourcePath": raw, "status": "failed", "reason": reason }))
                }
            }
        } else {
            sources
                .push(json!({ "sourcePath": raw, "status": "skipped", "reason": "unsupported" }));
        }
    }
    json!({ "sources": sources })
}

fn fs_stage_external_paths_for_runtime_upload(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let source_paths: Vec<String> = params
        .as_ref()
        .and_then(|v| v.get("sourcePaths"))
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    Ok(stage_external_paths_inner(&source_paths))
}

fn fs_upload_external_file_to_runtime(
    _ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    let params =
        params.ok_or_else(|| "fs.uploadExternalFileToRuntime requires params".to_string())?;
    let root = params
        .get("sourceRootPath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.uploadExternalFileToRuntime requires sourceRootPath".to_string())?;
    let entry_rel = params
        .get("entryRelativePath")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let expected_len = params
        .get("expected")
        .and_then(|e| e.get("byteLength"))
        .and_then(Value::as_u64);
    let target = if entry_rel.is_empty() {
        PathBuf::from(root)
    } else {
        PathBuf::from(root).join(entry_rel)
    };
    let meta = std::fs::symlink_metadata(&target)
        .map_err(|error| format!("stat staged upload source {}: {error}", target.display()))?;
    if meta.file_type().is_symlink() {
        return Err("refusing symlink upload source".to_string());
    }
    if expected_len.is_some_and(|exp| exp != meta.len()) {
        return Err("source file changed since staging".to_string());
    }
    Err("remote runtime upload transport is not migrated to Tauri yet".to_string())
}

fn fs_upload_paths_to_agent_session_attachments(
    ctx: &Ctx<'_>,
    params: Option<Value>,
) -> Result<Value, String> {
    const MAX_ATTACHMENT_BYTES: u64 = 50 * 1024 * 1024;
    let params = params
        .ok_or_else(|| "fs.uploadPathsToAgentSessionAttachments requires params".to_string())?;
    let paths: Vec<String> = params
        .get("paths")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let base_dir = storage::user_data_dir(ctx.app)?.join("agent-session-attachments");
    std::fs::create_dir_all(&base_dir)
        .map_err(|error| format!("create attachment dir {}: {error}", base_dir.display()))?;

    let mut uploaded = Vec::new();
    let mut skipped = Vec::new();
    let mut failed = Vec::new();

    for raw in paths {
        let src = Path::new(&raw);
        let Ok(meta) = std::fs::symlink_metadata(src) else {
            skipped.push(json!({ "sourcePath": raw, "reason": "missing" }));
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_ATTACHMENT_BYTES {
            skipped.push(json!({ "sourcePath": raw, "reason": "unsupported" }));
            continue;
        }
        let upload_id = storage::random_uuid_v4()?;
        let dest_dir = base_dir.join(upload_id);
        std::fs::create_dir_all(&dest_dir)
            .map_err(|error| format!("create upload subdir {}: {error}", dest_dir.display()))?;
        let leaf = src
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "attachment".to_string());
        let dest = dest_dir.join(leaf);
        match std::fs::copy(src, &dest) {
            Ok(_) => uploaded.push(json!({
                "sourcePath": raw,
                "path": dest.to_string_lossy().to_string(),
            })),
            Err(err) => failed.push(json!({
                "sourcePath": raw,
                "reason": err.to_string(),
            })),
        }
    }

    Ok(json!({
        "uploaded": uploaded,
        "skipped": skipped,
        "failed": failed,
    }))
}

#[derive(Clone, PartialEq, Eq)]
struct WatchEntryMeta {
    is_dir: bool,
    len: u64,
    mtime_nanos: u128,
}

fn scan_watch_snapshot(root: &Path) -> HashMap<PathBuf, WatchEntryMeta> {
    const MAX_WATCHED_ENTRIES: usize = 3_000;
    let mut map = HashMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            if map.len() >= MAX_WATCHED_ENTRIES {
                return map;
            }
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            if name_str == ".git" || name_str == "node_modules" {
                continue;
            }
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            let mtime_nanos = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let is_dir = meta.is_dir();
            map.insert(
                path.clone(),
                WatchEntryMeta {
                    is_dir,
                    len: meta.len(),
                    mtime_nanos,
                },
            );
            if is_dir {
                stack.push(path);
            }
        }
    }
    map
}

fn diff_watch_snapshots(
    prev: &HashMap<PathBuf, WatchEntryMeta>,
    next: &HashMap<PathBuf, WatchEntryMeta>,
) -> Vec<Value> {
    let mut events = Vec::new();
    for (path, next_meta) in next {
        match prev.get(path) {
            None => events.push(json!({
                "kind": "create",
                "absolutePath": path.to_string_lossy().to_string(),
                "isDirectory": next_meta.is_dir,
            })),
            Some(old_meta) if old_meta != next_meta && !next_meta.is_dir => events.push(json!({
                "kind": "update",
                "absolutePath": path.to_string_lossy().to_string(),
                "isDirectory": false,
            })),
            _ => {}
        }
    }
    for (path, old_meta) in prev {
        if !next.contains_key(path) {
            events.push(json!({
                "kind": "delete",
                "absolutePath": path.to_string_lossy().to_string(),
                "isDirectory": old_meta.is_dir,
            }));
        }
    }
    events
}

fn fs_watch_worktree(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let params = params.ok_or_else(|| "fs.watchWorktree requires params".to_string())?;
    if params
        .get("connectionId")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
    {
        return Ok(Value::Null);
    }
    let worktree_raw = params
        .get("worktreePath")
        .and_then(Value::as_str)
        .ok_or_else(|| "fs.watchWorktree requires worktreePath".to_string())?;
    let Ok((authorized, _)) = authorize_path(ctx.app, worktree_raw) else {
        return Ok(Value::String("unavailable".to_string()));
    };
    if !authorized.is_dir() {
        return Ok(Value::String("unavailable".to_string()));
    }
    let key = authorized.to_string_lossy().to_string();
    {
        let mut watchers = active_worktree_watchers()
            .lock()
            .map_err(|_| "worktree watcher lock poisoned".to_string())?;
        if watchers.contains_key(&key) {
            return Ok(Value::String("watching".to_string()));
        }
        let stop = Arc::new(AtomicBool::new(false));
        watchers.insert(key.clone(), Arc::clone(&stop));

        let window = ctx.window.clone();
        let root_path = authorized.clone();
        let watch_path_str = worktree_raw.to_string();
        std::thread::spawn(move || {
            let mut prev = scan_watch_snapshot(&root_path);
            while !stop.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(250));
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let next = scan_watch_snapshot(&root_path);
                let events = diff_watch_snapshots(&prev, &next);
                if !events.is_empty() {
                    let _ = window.emit(
                        "host:fs:changed",
                        json!({
                            "worktreePath": watch_path_str,
                            "events": events,
                        }),
                    );
                }
                prev = next;
            }
        });
    }
    Ok(Value::String("watching".to_string()))
}

fn fs_unwatch_worktree(ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(worktree_raw) = params
        .as_ref()
        .and_then(|v| v.get("worktreePath"))
        .and_then(Value::as_str)
    else {
        return Ok(Value::Null);
    };
    let key = authorize_path(ctx.app, worktree_raw)
        .map(|(p, _)| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| worktree_raw.to_string());
    if let Ok(mut watchers) = active_worktree_watchers().lock() {
        if let Some(stop) = watchers.remove(&key) {
            stop.store(true, Ordering::Relaxed);
        }
    }
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("fs.readDir", fs_read_dir),
    ("fs.readFile", fs_read_file),
    ("fs.readFileChunk", fs_read_file_chunk),
    ("fs.readPreviewRange", fs_read_preview_range),
    ("fs.grantRuntimeFilePreview", fs_grant_runtime_file_preview),
    ("fs.writeFile", fs_write_file),
    ("fs.writeFileBytes", fs_write_file_bytes),
    ("fs.createFile", fs_create_file),
    ("fs.createDir", fs_create_dir),
    ("fs.rename", fs_rename),
    ("fs.copy", fs_copy),
    ("fs.deletePath", fs_delete_path),
    ("fs.stat", fs_stat),
    ("fs.pathExists", fs_path_exists),
    ("fs.pathsExist", fs_paths_exist),
    ("fs.listFiles", fs_list_files),
    ("fs.listMarkdownDocuments", fs_list_markdown_documents),
    ("fs.findSymlinkBelowRoot", fs_find_symlink_below_root),
    ("fs.readLocalLogTail", fs_read_local_log_tail),
    ("fs.startLocalLogTail", fs_start_local_log_tail),
    ("fs.stopLocalLogTail", fs_stop_local_log_tail),
    ("fs.downloadFile", fs_download_file),
    ("fs.downloadFolder", fs_download_folder),
    ("fs.saveDownloadedFile", fs_save_downloaded_file),
    ("fs.startDownloadedFile", fs_start_downloaded_file),
    (
        "fs.appendDownloadedFileChunk",
        fs_append_downloaded_file_chunk,
    ),
    ("fs.finishDownloadedFile", fs_finish_downloaded_file),
    ("fs.cancelDownloadedFile", fs_cancel_downloaded_file),
    ("fs.prepareDroppedPaths", fs_prepare_dropped_paths),
    ("fs.importExternalPaths", fs_import_external_paths),
    (
        "fs.stageExternalPathsForRuntimeUpload",
        fs_stage_external_paths_for_runtime_upload,
    ),
    (
        "fs.uploadExternalFileToRuntime",
        fs_upload_external_file_to_runtime,
    ),
    (
        "fs.uploadPathsToAgentSessionAttachments",
        fs_upload_paths_to_agent_session_attachments,
    ),
    (
        "fs.resolveDroppedPathsForAgent",
        fs_resolve_dropped_paths_for_agent,
    ),
    ("fs.watchWorktree", fs_watch_worktree),
    ("fs.unwatchWorktree", fs_unwatch_worktree),
    ("fs.cancelListFiles", fs_cancel_request),
    ("fs.cancelSearch", fs_cancel_request),
    ("fs.search", fs_search),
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

        assert!(is_exact_root(
            &roots,
            &std::fs::canonicalize(&temp).unwrap()
        ));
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
        let attempt =
            authorize_path_against_roots(&roots, &root.join("link/secret.txt").to_string_lossy());
        assert!(attempt.is_err());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn encodes_base64_and_finds_whole_word_matches() {
        assert_eq!(encode_base64(b""), "");
        assert_eq!(encode_base64(b"f"), "Zg==");
        assert_eq!(encode_base64(b"fo"), "Zm8=");
        assert_eq!(encode_base64(b"foo"), "Zm9v");
        assert_eq!(encode_base64(b"Orca!"), "T3JjYSE=");

        let hits = find_line_matches("const foo = foobar + FOO", "foo", false, true);
        assert_eq!(hits, vec![(7, 3), (22, 3)]);
    }

    #[test]
    fn write_file_bytes_checks_sha256_and_writes_atomically() {
        let base = std::env::temp_dir().join("orca-fs-write-bytes-test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let target = base.join("sample.bin");

        let missing_err = write_file_bytes_inner(&target, &[1, 2, 3], Some("deadbeef"), false)
            .expect("should report diskConflict rather than err");
        assert_eq!(missing_err["ok"], false);
        assert_eq!(missing_err["diskConflict"], "missing");

        let initial_bytes = b"hello bytes";
        let ok_res = write_file_bytes_inner(&target, initial_bytes, Some("deadbeef"), true)
            .expect("allowMissing writes new file");
        assert_eq!(ok_res["ok"], true);
        assert_eq!(std::fs::read(&target).unwrap(), initial_bytes);

        let initial_hash = sha256_hex(initial_bytes);
        let stale_res = write_file_bytes_inner(&target, b"next", Some("wronghash"), false).unwrap();
        assert_eq!(stale_res["ok"], false);
        assert_eq!(stale_res["diskConflict"], "changed");

        let replace_res =
            write_file_bytes_inner(&target, b"updated", Some(&initial_hash), false).unwrap();
        assert_eq!(replace_res["ok"], true);
        assert_eq!(std::fs::read(&target).unwrap(), b"updated");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn lists_markdown_documents_and_reads_log_tail() {
        let base = std::env::temp_dir().join("orca-fs-md-tail-test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join(".github")).unwrap();
        std::fs::create_dir_all(base.join("node_modules/pkg")).unwrap();
        std::fs::write(base.join("README.md"), "# hi").unwrap();
        std::fs::write(base.join(".github/NOTES.mdx"), "# notes").unwrap();
        std::fs::write(base.join("node_modules/pkg/ignore.md"), "skip").unwrap();
        std::fs::write(base.join("src.txt"), "text").unwrap();

        let docs = list_markdown_documents_inner(&base);
        let rels: Vec<&str> = docs.iter().map(|d| d.relative_path.as_str()).collect();
        assert_eq!(rels, vec![".github/NOTES.mdx", "README.md"]);

        let log_path = base.join("agent.log");
        std::fs::write(&log_path, b"first\nsecond\n").unwrap();
        let first = read_local_log_tail_inner(&log_path, 0, None).unwrap();
        assert_eq!(first["reset"], false);
        assert_eq!(first["nextByteOffset"], 13);
        let id = first["fileIdentity"].as_str().unwrap().to_string();
        let tail = read_local_log_tail_inner(&log_path, 6, Some(&id)).unwrap();
        assert_eq!(tail["reset"], false);
        assert_eq!(
            decode_base64(tail["contentBase64"].as_str().unwrap()).unwrap(),
            b"second\n"
        );

        let mismatched = read_local_log_tail_inner(&log_path, 6, Some("0:0:999")).unwrap();
        assert_eq!(mismatched["reset"], true);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn finds_first_or_deepest_symlink_below_root() {
        use std::os::unix::fs::symlink;
        let base = std::env::temp_dir().join("orca-fs-find-symlink-test");
        let root = base.join("root");
        let real_dir = base.join("real");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(real_dir.join("sub")).unwrap();
        std::fs::write(real_dir.join("sub/file.txt"), "hi").unwrap();
        let linked = root.join("linked");
        symlink(&real_dir, &linked).unwrap();

        let target = linked.join("sub/file.txt");
        let first = find_symlink_below_root_inner(&root, &target, true).unwrap();
        assert_eq!(first, Some(linked.to_string_lossy().into_owned()));
        let outside = find_symlink_below_root_inner(&root, &base, true).unwrap();
        assert_eq!(outside, None);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn imports_external_files_and_dirs_with_collision_renaming_and_skips_symlinks() {
        let base = std::env::temp_dir().join("orca-fs-import-external-test");
        let _ = std::fs::remove_dir_all(&base);
        let src_dir = base.join("src");
        let dst_dir = base.join("dst");
        let nested_src = src_dir.join("folder");
        std::fs::create_dir_all(&nested_src).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        let file_a = src_dir.join("note.txt");
        std::fs::write(&file_a, "v1").unwrap();
        std::fs::write(nested_src.join("inner.md"), "# inner").unwrap();

        let first = import_external_paths_inner(
            &[
                file_a.to_string_lossy().into_owned(),
                nested_src.to_string_lossy().into_owned(),
                src_dir.join("missing.txt").to_string_lossy().into_owned(),
            ],
            &dst_dir,
        );
        assert_eq!(first[0]["status"], "imported");
        assert_eq!(first[0]["kind"], "file");
        assert_eq!(first[0]["renamed"], false);
        assert_eq!(first[1]["status"], "imported");
        assert_eq!(first[1]["kind"], "directory");
        assert_eq!(first[2]["status"], "skipped");
        assert_eq!(first[2]["reason"], "missing");
        assert_eq!(
            std::fs::read_to_string(dst_dir.join("folder/inner.md")).unwrap(),
            "# inner"
        );

        let collision =
            import_external_paths_inner(&[file_a.to_string_lossy().into_owned()], &dst_dir);
        assert_eq!(collision[0]["status"], "imported");
        assert_eq!(collision[0]["renamed"], true);
        assert!(dst_dir.join("note (2).txt").exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link_path = src_dir.join("sym.txt");
            symlink(&file_a, &link_path).unwrap();
            let sym_res =
                import_external_paths_inner(&[link_path.to_string_lossy().into_owned()], &dst_dir);
            assert_eq!(sym_res[0]["status"], "skipped");
            assert_eq!(sym_res[0]["reason"], "symlink");
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn validates_dropped_paths_limits_and_resolves_agent_paths_and_downloads() {
        let too_many: Vec<String> = (0..257).map(|i| format!("/tmp/file-{i}")).collect();
        let rejected = prepare_dropped_paths_inner(&too_many);
        assert_eq!(rejected["paths"].as_array().unwrap().len(), 0);
        assert_eq!(rejected["failures"][0]["reason"], "too-many-paths");

        let base = std::env::temp_dir().join("orca-fs-drop-download-test");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let real_file = base.join("sample.txt");
        std::fs::write(&real_file, "ok").unwrap();

        let prepared = prepare_dropped_paths_inner(&[real_file.to_string_lossy().into_owned()]);
        assert_eq!(prepared["paths"].as_array().unwrap().len(), 1);
        assert_eq!(prepared["failures"].as_array().unwrap().len(), 0);

        let resolved = resolve_dropped_paths_inner(&[
            real_file.to_string_lossy().into_owned(),
            base.join("absent.txt").to_string_lossy().into_owned(),
        ]);
        assert_eq!(resolved["resolvedPaths"].as_array().unwrap().len(), 1);
        assert_eq!(resolved["skipped"][0]["reason"], "missing");

        let transfers = Mutex::new(HashMap::new());
        let dest = base.join("streamed.bin");
        let tid = start_download_transfer_at(&transfers, dest.clone()).unwrap();
        append_download_chunk_inner(&transfers, &tid, &encode_base64(b"hello ")).unwrap();
        append_download_chunk_inner(&transfers, &tid, &encode_base64(b"world")).unwrap();
        let out_path = finish_download_inner(&transfers, &tid).unwrap();
        assert_eq!(PathBuf::from(out_path), dest);
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");

        let dest2 = base.join("canceled.bin");
        let tid2 = start_download_transfer_at(&transfers, dest2.clone()).unwrap();
        append_download_chunk_inner(&transfers, &tid2, &encode_base64(b"partial")).unwrap();
        cancel_download_inner(&transfers, &tid2).unwrap();
        assert!(!dest2.exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn stages_preview_range_and_worktree_watcher_snapshot_diff() {
        let base = std::env::temp_dir().join(format!(
            "orca_fs_watch_preview_{}",
            storage::random_uuid_v4().unwrap()
        ));
        std::fs::create_dir_all(&base).unwrap();
        let file = base.join("sample.bin");
        std::fs::write(&file, b"0123456789").unwrap();

        let grants = Mutex::new(HashMap::from([(
            "orca-media://tok-1".to_string(),
            file.clone(),
        )]));
        let resolved = resolve_preview_url_path(&grants, None, "orca-media://tok-1").unwrap();
        assert_eq!(
            read_preview_range_from_path(&resolved, 2, 4).unwrap(),
            b"2345"
        );
        assert!(resolve_preview_url_path(&grants, None, "orca-media://unknown").is_err());

        let staged = stage_external_paths_inner(&[
            file.to_string_lossy().into_owned(),
            base.join("missing.bin").to_string_lossy().into_owned(),
        ]);
        let arr = staged["sources"].as_array().unwrap();
        assert_eq!(arr[0]["status"], "staged");
        assert_eq!(arr[0]["entries"][0]["byteLength"], 10);
        assert_eq!(arr[1]["status"], "skipped");
        assert_eq!(arr[1]["reason"], "missing");

        let snap1 = scan_watch_snapshot(&base);
        std::fs::write(base.join("added.txt"), b"hi").unwrap();
        std::fs::write(&file, b"0123456789!!").unwrap();
        let snap2 = scan_watch_snapshot(&base);
        let events = diff_watch_snapshots(&snap1, &snap2);
        assert!(events.iter().any(|e| e["kind"] == "create"));
        assert!(events.iter().any(|e| e["kind"] == "update"));

        let snap3 = {
            std::fs::remove_file(base.join("added.txt")).unwrap();
            scan_watch_snapshot(&base)
        };
        let events2 = diff_watch_snapshots(&snap2, &snap3);
        assert!(events2.iter().any(|e| e["kind"] == "delete"));

        let _ = std::fs::remove_dir_all(&base);
    }
}
