use crate::{os_dialogs, os_shell, storage};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::Manager;

pub const CURRENT_MIGRATION_VERSION: u32 = 1;

#[derive(Debug)]
pub struct MigrationFailure {
    pub message: String,
    pub backup_path: Option<PathBuf>,
}

impl MigrationFailure {
    fn new(message: String, backup_path: Option<PathBuf>) -> Self {
        Self {
            message,
            backup_path,
        }
    }
}

impl std::fmt::Display for MigrationFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<String> for MigrationFailure {
    fn from(message: String) -> Self {
        Self::new(message, None)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MigrationReport {
    pub schema_version: u32,
    pub migrated_at: u64,
    pub upgraded_from_electron: bool,
    pub already_migrated: bool,
    pub backup_path: Option<String>,
    pub checked_profiles: Vec<String>,
    pub sealed_electron_sessions: Vec<String>,
}

fn marker_path(user_data: &Path) -> PathBuf {
    user_data.join("migration-state.json")
}

fn atomic_write_json<T: Serialize>(path: &Path, val: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("create dir {}: {e}", parent.display()))?;
    }
    let bytes = serde_json::to_vec_pretty(val).map_err(|e| format!("serialize marker: {e}"))?;
    let tmp = path.with_extension(format!("json.tmp.{}", std::process::id()));
    {
        let mut f =
            File::create(&tmp).map_err(|e| format!("create temp marker {}: {e}", tmp.display()))?;
        f.write_all(&bytes)
            .and_then(|_| f.sync_all())
            .map_err(|e| format!("write temp marker {}: {e}", tmp.display()))?;
    }
    fs::rename(&tmp, path)
        .map_err(|e| format!("rename {} -> {}: {e}", tmp.display(), path.display()))
}

fn copy_if_exists(src: &Path, dst: &Path) -> Result<bool, String> {
    if !src.is_file() {
        return Ok(false);
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("create backup dir {}: {e}", parent.display()))?;
    }
    fs::copy(src, dst).map_err(|e| format!("copy {} -> {}: {e}", src.display(), dst.display()))?;
    Ok(true)
}

fn has_existing_electron_data(user_data: &Path) -> bool {
    if [
        "orca-profile-index.json",
        "orca-stats.json",
        "orca-environments.json",
    ]
    .iter()
    .any(|name| user_data.join(name).exists())
    {
        return true;
    }
    let profiles_dir = user_data.join("profiles");
    if let Ok(entries) = fs::read_dir(profiles_dir) {
        for entry in entries.flatten() {
            if entry.path().join("profile-state.db").exists() {
                return true;
            }
        }
    }
    false
}

fn collect_profile_ids(user_data: &Path) -> Vec<String> {
    let mut ids = Vec::new();
    let profiles_dir = user_data.join("profiles");
    if let Ok(entries) = fs::read_dir(profiles_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                    if !name.is_empty() && !name.starts_with('.') {
                        ids.push(name.to_string());
                    }
                }
            }
        }
    }
    ids.sort();
    ids
}

fn create_pre_tauri_backup(
    user_data: &Path,
    backup_dir: &Path,
    profile_ids: &[String],
) -> Result<(), String> {
    fs::create_dir_all(backup_dir)
        .map_err(|e| format!("create backup dir {}: {e}", backup_dir.display()))?;
    for top in [
        "orca-profile-index.json",
        "orca-profile-index.json.bak",
        "orca-stats.json",
        "orca-environments.json",
    ] {
        copy_if_exists(&user_data.join(top), &backup_dir.join(top))?;
    }
    for id in profile_ids {
        let src_dir = user_data.join("profiles").join(id);
        let dst_dir = backup_dir.join("profiles").join(id);
        for name in [
            "profile-state.db",
            "profile-state.db-wal",
            "profile-state.db-shm",
            "account-session.json.enc",
            "orca-workspace-space-analysis.json",
        ] {
            copy_if_exists(&src_dir.join(name), &dst_dir.join(name))?;
        }
    }
    Ok(())
}

fn restore_backup(user_data: &Path, backup_dir: &Path) {
    for top in [
        "orca-profile-index.json",
        "orca-profile-index.json.bak",
        "orca-stats.json",
        "orca-environments.json",
    ] {
        let _ = copy_if_exists(&backup_dir.join(top), &user_data.join(top));
    }
    let backup_profiles = backup_dir.join("profiles");
    if let Ok(entries) = fs::read_dir(backup_profiles) {
        for entry in entries.flatten() {
            let Some(id) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let src_dir = entry.path();
            let dst_dir = user_data.join("profiles").join(&id);
            for name in [
                "profile-state.db",
                "profile-state.db-wal",
                "profile-state.db-shm",
                "account-session.json.enc",
                "orca-workspace-space-analysis.json",
            ] {
                let _ = copy_if_exists(&src_dir.join(name), &dst_dir.join(name));
            }
        }
    }
}

fn heal_corrupt_profile_index(user_data: &Path) {
    let idx = user_data.join("orca-profile-index.json");
    let bak = user_data.join("orca-profile-index.json.bak");
    let valid_idx = fs::read_to_string(&idx)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .is_some();
    if !valid_idx {
        if let Ok(bak_str) = fs::read_to_string(&bak) {
            if serde_json::from_str::<Value>(&bak_str).is_ok() {
                let _ = copy_if_exists(&bak, &idx);
            }
        }
    }
}

fn verify_and_checkpoint_db(db_path: &Path) -> Result<(), String> {
    let conn = Connection::open(db_path).map_err(|e| format!("open {}: {e}", db_path.display()))?;
    conn.busy_timeout(std::time::Duration::from_millis(5_000))
        .map_err(|e| format!("busy_timeout {}: {e}", db_path.display()))?;
    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    let mut stmt = conn
        .prepare("PRAGMA integrity_check;")
        .map_err(|e| format!("prepare integrity_check {}: {e}", db_path.display()))?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| format!("query integrity_check {}: {e}", db_path.display()))?;
    let mut problems = Vec::new();
    for item in rows {
        match item {
            Ok(msg) if msg.eq_ignore_ascii_case("ok") => {}
            Ok(msg) => problems.push(msg),
            Err(e) => problems.push(e.to_string()),
        }
    }
    if !problems.is_empty() {
        return Err(format!(
            "SQLite integrity check failed for {}: {}",
            db_path.display(),
            problems.join("; ")
        ));
    }
    Ok(())
}

fn is_electron_sealed_session(user_data: &Path, profile_id: &str) -> bool {
    let p = user_data
        .join("profiles")
        .join(profile_id)
        .join("account-session.json.enc");
    fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("format").and_then(Value::as_str).map(str::to_string))
        .is_some_and(|fmt| fmt == "electron-safe-storage-v1")
}

pub fn run_migration_in_dir(user_data: &Path) -> Result<MigrationReport, MigrationFailure> {
    let marker = marker_path(user_data);
    if let Ok(raw) = fs::read_to_string(&marker) {
        if let Ok(mut existing) = serde_json::from_str::<MigrationReport>(&raw) {
            if existing.schema_version >= CURRENT_MIGRATION_VERSION {
                existing.already_migrated = true;
                return Ok(existing);
            }
        }
    }

    let now = storage::now_millis();
    if !has_existing_electron_data(user_data) {
        let report = MigrationReport {
            schema_version: CURRENT_MIGRATION_VERSION,
            migrated_at: now,
            upgraded_from_electron: false,
            already_migrated: false,
            backup_path: None,
            checked_profiles: Vec::new(),
            sealed_electron_sessions: Vec::new(),
        };
        atomic_write_json(&marker, &report)?;
        return Ok(report);
    }

    let profile_ids = collect_profile_ids(user_data);
    let backup_dir = user_data.join("backups").join(format!("pre-tauri-{now}"));
    create_pre_tauri_backup(user_data, &backup_dir, &profile_ids)?;

    heal_corrupt_profile_index(user_data);

    let mut checked_profiles = Vec::new();
    let mut sealed_electron_sessions = Vec::new();
    for id in &profile_ids {
        let db_path = user_data.join("profiles").join(id).join("profile-state.db");
        if db_path.is_file() {
            if let Err(err) = verify_and_checkpoint_db(&db_path) {
                restore_backup(user_data, &backup_dir);
                return Err(MigrationFailure::new(
                    format!(
                        "{err}. Restored pre-migration backup at {}",
                        backup_dir.display()
                    ),
                    Some(backup_dir),
                ));
            }
            checked_profiles.push(id.clone());
        }
        if is_electron_sealed_session(user_data, id) {
            sealed_electron_sessions.push(id.clone());
        }
    }

    let report = MigrationReport {
        schema_version: CURRENT_MIGRATION_VERSION,
        migrated_at: now,
        upgraded_from_electron: true,
        already_migrated: false,
        backup_path: Some(backup_dir.to_string_lossy().to_string()),
        checked_profiles,
        sealed_electron_sessions,
    };
    atomic_write_json(&marker, &report)?;
    Ok(report)
}

pub fn run_startup_migration(app: &tauri::AppHandle) -> Result<MigrationReport, MigrationFailure> {
    let user_data = storage::user_data_dir(app)?;
    if let Err(err) = app.path().app_data_dir() {
        let _ = err;
    }
    run_migration_in_dir(&user_data)
}

pub fn notify_migration_failure(failure: &MigrationFailure) {
    let message = if let Some(backup) = &failure.backup_path {
        format!(
            "{}\n\nA pre-migration backup is available at:\n{}",
            failure.message,
            backup.display()
        )
    } else {
        failure.message.clone()
    };
    match os_dialogs::confirm_alert_with_action(
        "Orca migration failed",
        &message,
        "Open Backup Folder",
    ) {
        Ok(true) => {
            if let Some(backup) = &failure.backup_path {
                let _ = os_shell::reveal_in_file_manager(backup);
            }
        }
        Ok(false) => {}
        Err(err) => {
            let _ = os_dialogs::show_info_alert(
                "Orca migration failed",
                &format!("{message}\n\n{err}"),
            );
        }
    }
}

pub fn notify_reconnect_required(sealed: &[String]) {
    if sealed.is_empty() {
        return;
    }
    let names: Vec<&str> = sealed.iter().map(|id| id.as_str()).collect();
    let _ = os_dialogs::show_info_alert(
        "Orca reconnect required",
        &format!("These profiles use Electron-protected credentials:\n{}\nPlease sign in again after restart.", names.join(", ")),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "orca-mig-{label}-{}-{}",
            std::process::id(),
            storage::now_millis()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn clean_install_writes_marker_without_backup() {
        let dir = temp_dir("clean");
        let report = run_migration_in_dir(&dir).unwrap();
        assert!(!report.upgraded_from_electron);
        assert!(!report.already_migrated);
        assert!(report.backup_path.is_none());
        assert!(marker_path(&dir).is_file());

        let second = run_migration_in_dir(&dir).unwrap();
        assert!(second.already_migrated);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn upgrades_existing_wal_profile_creates_backup_and_detects_sealed_session() {
        let dir = temp_dir("upgrade");
        let prof_dir = dir.join("profiles").join("default");
        fs::create_dir_all(&prof_dir).unwrap();
        fs::write(dir.join("orca-profile-index.json"), "{not-json").unwrap();
        fs::write(
            dir.join("orca-profile-index.json.bak"),
            r#"{"activeProfileId":"default"}"#,
        )
        .unwrap();
        fs::write(
            prof_dir.join("account-session.json.enc"),
            r#"{"format":"electron-safe-storage-v1","ciphertext":"abc"}"#,
        )
        .unwrap();

        let db_path = prof_dir.join("profile-state.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "PRAGMA journal_mode = WAL; CREATE TABLE kv (k TEXT PRIMARY KEY, v TEXT); INSERT INTO kv VALUES ('a', '1');",
            )
            .unwrap();
        }

        let report = run_migration_in_dir(&dir).unwrap();
        assert!(report.upgraded_from_electron);
        assert!(!report.already_migrated);
        assert_eq!(report.checked_profiles, vec!["default"]);
        assert_eq!(report.sealed_electron_sessions, vec!["default"]);
        let backup = PathBuf::from(report.backup_path.as_ref().unwrap());
        assert!(backup.join("profiles/default/profile-state.db").is_file());

        // Corrupt index should have been healed from .bak.
        let healed = fs::read_to_string(dir.join("orca-profile-index.json")).unwrap();
        assert!(healed.contains("default"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_profile_upgrade_backs_up_all_profiles() {
        let dir = temp_dir("multi");
        fs::write(
            dir.join("orca-profile-index.json"),
            r#"{"activeProfileId":"alpha"}"#,
        )
        .unwrap();
        fs::write(dir.join("orca-stats.json"), "{}").unwrap();
        for id in ["alpha", "beta"] {
            let prof_dir = dir.join("profiles").join(id);
            fs::create_dir_all(&prof_dir).unwrap();
            let db_path = prof_dir.join("profile-state.db");
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE kv (k TEXT PRIMARY KEY, v TEXT); INSERT INTO kv VALUES ('a', '1');",
            )
            .unwrap();
        }

        let report = run_migration_in_dir(&dir).unwrap();
        assert!(report.upgraded_from_electron);
        assert_eq!(report.checked_profiles, vec!["alpha", "beta"]);
        let backup = PathBuf::from(report.backup_path.as_ref().unwrap());
        for id in ["alpha", "beta"] {
            assert!(backup
                .join("profiles")
                .join(id)
                .join("profile-state.db")
                .is_file());
        }
        assert!(backup.join("orca-profile-index.json").is_file());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn interrupted_migration_reruns_to_completion() {
        let dir = temp_dir("interrupted");
        let prof_dir = dir.join("profiles").join("default");
        fs::create_dir_all(&prof_dir).unwrap();
        fs::write(
            dir.join("orca-profile-index.json"),
            r#"{"activeProfileId":"default"}"#,
        )
        .unwrap();
        let db_path = prof_dir.join("profile-state.db");
        Connection::open(&db_path)
            .unwrap()
            .execute_batch(
                "CREATE TABLE kv (k TEXT PRIMARY KEY, v TEXT); INSERT INTO kv VALUES ('k', 'v');",
            )
            .unwrap();
        // A crash after the backup but before the marker leaves a stale snapshot dir behind.
        let stale = dir.join("backups").join("pre-tauri-1");
        fs::create_dir_all(stale.join("profiles").join("default")).unwrap();
        fs::write(
            stale
                .join("profiles")
                .join("default")
                .join("profile-state.db"),
            b"stale",
        )
        .unwrap();

        let report = run_migration_in_dir(&dir).unwrap();
        assert!(report.upgraded_from_electron);
        assert!(marker_path(&dir).is_file());
        let backup = PathBuf::from(report.backup_path.as_ref().unwrap());
        assert_ne!(backup, stale);
        // The stale snapshot must not be overwritten or reused as this run's backup.
        assert_eq!(
            fs::read(
                stale
                    .join("profiles")
                    .join("default")
                    .join("profile-state.db")
            )
            .unwrap(),
            b"stale"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn crashed_wal_left_by_electron_keeps_every_row() {
        let dir = temp_dir("crashed-wal");
        let prof_dir = dir.join("profiles").join("big");
        fs::create_dir_all(&prof_dir).unwrap();
        fs::write(dir.join("orca-stats.json"), "{}").unwrap();

        // Electron was killed before SQLite checkpointed: rows live in the -wal sidecar.
        let staging = temp_dir("crashed-wal-src").join("profile-state.db");
        let (db_bytes, wal_bytes) = {
            let conn = Connection::open(&staging).unwrap();
            conn.execute_batch(
                "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
                 CREATE TABLE kv (k TEXT PRIMARY KEY, v TEXT);",
            )
            .unwrap();
            let tx = conn.unchecked_transaction().unwrap();
            for i in 0..5_000 {
                tx.execute(
                    "INSERT INTO kv VALUES (?1, ?2)",
                    rusqlite::params![format!("k{i}"), "v".repeat(64)],
                )
                .unwrap();
            }
            tx.commit().unwrap();
            let wal = PathBuf::from(format!("{}-wal", staging.display()));
            let bytes = fs::read(&wal).unwrap();
            (fs::read(&staging).unwrap(), bytes)
        };
        let db_path = prof_dir.join("profile-state.db");
        fs::write(&db_path, db_bytes).unwrap();
        fs::write(
            PathBuf::from(format!("{}-wal", db_path.display())),
            wal_bytes,
        )
        .unwrap();

        let report = run_migration_in_dir(&dir).unwrap();
        assert_eq!(report.checked_profiles, vec!["big"]);

        let conn = Connection::open(&db_path).unwrap();
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM kv", [], |row| row.get(0))
            .unwrap();
        assert_eq!(
            rows, 5_000,
            "checkpoint must fold the WAL into the db, not drop it"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_profile_db_triggers_rollback_and_does_not_write_marker() {
        let dir = temp_dir("corrupt");
        let prof_dir = dir.join("profiles").join("p1");
        fs::create_dir_all(&prof_dir).unwrap();
        fs::write(prof_dir.join("profile-state.db"), b"NOT A SQLITE DATABASE").unwrap();

        let err = run_migration_in_dir(&dir).unwrap_err();
        assert!(err.message.contains("Restored pre-migration backup"));
        let backup = err.backup_path.expect("failure must carry the backup path");
        assert!(
            backup.is_dir(),
            "backup path must exist for the dialog button"
        );
        assert!(!marker_path(&dir).exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
