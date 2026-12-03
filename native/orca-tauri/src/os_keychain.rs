use std::path::PathBuf;
use std::process::Command;

const KEYCHAIN_SERVICE: &str = "com.stablyai.orca.credentials";

fn validate_account_name(account: &str) -> Result<&str, String> {
    let trimmed = account.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err("invalid credential account identifier".to_string());
    }
    Ok(trimmed)
}

fn legacy_orca_file_path(legacy_file_name: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)?;
    Some(home.join(".orca").join(legacy_file_name))
}

fn test_store_path(account: &str) -> Option<PathBuf> {
    let dir = std::env::var_os("ORCA_TAURI_TEST_KEYCHAIN_DIR")?;
    let trimmed = dir.to_string_lossy().trim().to_string();
    if trimmed.is_empty() {
        return None;
    }
    Some(PathBuf::from(trimmed).join(format!("{account}.secret")))
}

pub fn save_secret(account: &str, secret: &str) -> Result<(), String> {
    let account = validate_account_name(account)?;
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return Err("secret value is required".to_string());
    }

    if let Some(path) = test_store_path(account) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        return std::fs::write(&path, trimmed.as_bytes())
            .map_err(|error| format!("write test secret: {error}"));
    }

    #[cfg(target_os = "macos")]
    {
        let status = Command::new("/usr/bin/security")
            .args([
                "add-generic-password",
                "-U",
                "-s",
                KEYCHAIN_SERVICE,
                "-a",
                account,
                "-w",
                trimmed,
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|error| format!("invoke macOS keychain: {error}"))?;
        if !status.success() {
            return Err("failed to save credential in macOS keychain".to_string());
        }
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::io::Write;
        let mut child = Command::new("secret-tool")
            .args([
                "store",
                "--label",
                &format!("Orca ({account})"),
                "service",
                KEYCHAIN_SERVICE,
                "account",
                account,
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|error| format!("spawn secret-tool: {error}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(trimmed.as_bytes());
        }
        let status = child
            .wait()
            .map_err(|error| format!("wait secret-tool: {error}"))?;
        if !status.success() {
            return Err("failed to save credential in Linux Secret Service".to_string());
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        use std::io::Write;
        let dir = crate::storage::fallback_logs_dir()
            .and_then(|d| d.parent().map(|p| p.join("credentials")))
            .ok_or_else(|| "resolve Windows credential directory".to_string())?;
        std::fs::create_dir_all(&dir).map_err(|error| format!("create credential dir: {error}"))?;
        let dest = dir.join(format!("{account}.dpapi"));
        let script = format!(
            "$s = [Console]::In.ReadToEnd(); \
             $b = [System.Text.Encoding]::UTF8.GetBytes($s); \
             $e = [System.Security.Cryptography.ProtectedData]::Protect($b, $null, [System.Security.Cryptography.DataProtectionScope]::CurrentUser); \
             [System.IO.File]::WriteAllBytes('{}', $e)",
            dest.to_string_lossy().replace('\'', "''")
        );
        let mut child = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|error| format!("spawn DPAPI protect: {error}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(trimmed.as_bytes());
        }
        let status = child
            .wait()
            .map_err(|error| format!("wait DPAPI protect: {error}"))?;
        if !status.success() {
            return Err("failed to save credential with Windows DPAPI".to_string());
        }
        Ok(())
    }
}

pub fn has_secret(account: &str, legacy_file_name: Option<&str>) -> Result<bool, String> {
    let account = validate_account_name(account)?;

    if let Some(path) = test_store_path(account) {
        return Ok(path.exists());
    }

    let in_keychain = {
        #[cfg(target_os = "macos")]
        {
            Command::new("/usr/bin/security")
                .args([
                    "find-generic-password",
                    "-s",
                    KEYCHAIN_SERVICE,
                    "-a",
                    account,
                ])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            Command::new("secret-tool")
                .args(["lookup", "service", KEYCHAIN_SERVICE, "account", account])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
        }
        #[cfg(target_os = "windows")]
        {
            crate::storage::fallback_logs_dir()
                .and_then(|d| {
                    d.parent()
                        .map(|p| p.join("credentials").join(format!("{account}.dpapi")))
                })
                .is_some_and(|p| p.exists())
        }
    };

    if in_keychain {
        return Ok(true);
    }

    if let Some(file_name) = legacy_file_name {
        if let Some(path) = legacy_orca_file_path(file_name) {
            if path.exists() {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

pub fn delete_secret(account: &str, legacy_file_name: Option<&str>) -> Result<(), String> {
    let account = validate_account_name(account)?;

    if let Some(path) = test_store_path(account) {
        let _ = std::fs::remove_file(path);
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("/usr/bin/security")
            .args([
                "delete-generic-password",
                "-s",
                KEYCHAIN_SERVICE,
                "-a",
                account,
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = Command::new("secret-tool")
            .args(["clear", "service", KEYCHAIN_SERVICE, "account", account])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(path) = crate::storage::fallback_logs_dir().and_then(|d| {
            d.parent()
                .map(|p| p.join("credentials").join(format!("{account}.dpapi")))
        }) {
            let _ = std::fs::remove_file(path);
        }
    }

    if let Some(file_name) = legacy_file_name {
        if let Some(path) = legacy_orca_file_path(file_name) {
            let _ = std::fs::remove_file(path);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_account_names_against_injection() {
        assert_eq!(validate_account_name("opencode-go").unwrap(), "opencode-go");
        assert!(validate_account_name("../escape").is_err());
        assert!(validate_account_name("-flag").is_ok()); // passed after explicit -a flag
        assert!(validate_account_name("bad name").is_err());
        assert!(validate_account_name("").is_err());
    }
}
