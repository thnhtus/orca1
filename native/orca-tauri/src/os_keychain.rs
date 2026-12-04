use std::path::PathBuf;
use std::process::Command;

const KEYCHAIN_SERVICE: &str = "com.stablyai.orca.credentials";

fn validate_account_name(account: &str) -> Result<&str, String> {
    let trimmed = account.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || trimmed.starts_with('-')
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err("invalid credential account identifier".to_string());
    }
    Ok(trimmed)
}

pub fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Formats an interactive `/usr/bin/security -i` command with hex-encoded secret so the secret
/// never appears in process `argv` or fails on quotes/newlines.
pub fn format_macos_keychain_add_command(service: &str, account: &str, secret: &str) -> String {
    format!(
        "add-generic-password -U -s {service} -a {account} -X {}\n",
        encode_hex(secret.as_bytes())
    )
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

/// Mirrors `classifyUnenvelopedCredential` and envelope prefix parsing from Electron.
pub fn classify_legacy_bytes(raw: &[u8], envelope_prefix: Option<&str>) -> &'static str {
    if let Some(prefix) = envelope_prefix {
        if let Ok(text) = std::str::from_utf8(raw) {
            if let Some(rest) = text.strip_prefix(prefix) {
                if let Some((kind, _payload)) = rest.split_once(':') {
                    return if kind == "plaintext" {
                        "plaintext"
                    } else {
                        "sealed"
                    };
                }
            }
        }
    }
    match std::str::from_utf8(raw) {
        Err(_) => "sealed",
        Ok(text) => {
            if text.contains('\u{FFFD}')
                || text
                    .chars()
                    .any(|c| matches!(c as u32, 0x00..=0x08 | 0x0E..=0x1F))
            {
                "sealed"
            } else {
                "plaintext"
            }
        }
    }
}

fn read_plaintext_legacy_secret(raw: &[u8], envelope_prefix: Option<&str>) -> Option<String> {
    if classify_legacy_bytes(raw, envelope_prefix) != "plaintext" {
        return None;
    }
    let text = std::str::from_utf8(raw).ok()?;
    if let Some(prefix) = envelope_prefix {
        if let Some(rest) = text.strip_prefix(prefix) {
            if let Some(("plaintext", b64)) = rest.split_once(':') {
                let decoded = decode_base64(b64.trim())?;
                let s = String::from_utf8(decoded).ok()?;
                let trimmed = s.trim();
                return (!trimmed.is_empty()).then(|| trimmed.to_string());
            }
        }
    }
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let (chunks, remainder) = bytes.as_chunks::<4>();
    if !remainder.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity((bytes.len() / 4) * 3);
    for chunk in chunks {
        let mut vals = [0u8; 4];
        let mut pad = 0usize;
        for (i, &b) in chunk.iter().enumerate() {
            if b == b'=' {
                if i < 2 || (i == 2 && chunk[3] != b'=') {
                    return None;
                }
                pad += 1;
                vals[i] = 0;
            } else {
                vals[i] = match b {
                    b'A'..=b'Z' => b - b'A',
                    b'a'..=b'z' => b - b'a' + 26,
                    b'0'..=b'9' => b - b'0' + 52,
                    b'+' => 62,
                    b'/' => 63,
                    _ => return None,
                };
            }
        }
        out.push((vals[0] << 2) | (vals[1] >> 4));
        if pad < 2 {
            out.push((vals[1] << 4) | (vals[2] >> 2));
        }
        if pad == 0 {
            out.push((vals[2] << 6) | vals[3]);
        }
    }
    Some(out)
}

fn keychain_has_secret(account: &str) -> bool {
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
        use std::io::Write;
        let mut child = Command::new("/usr/bin/security")
            .args(["-i"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|error| format!("invoke macOS keychain: {error}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let cmd = format_macos_keychain_add_command(KEYCHAIN_SERVICE, account, trimmed);
            stdin
                .write_all(cmd.as_bytes())
                .map_err(|error| format!("write macOS keychain command: {error}"))?;
        }
        let status = child
            .wait()
            .map_err(|error| format!("wait macOS keychain: {error}"))?;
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

#[allow(dead_code)]
pub fn read_secret(
    account: &str,
    legacy_file_name: Option<&str>,
    envelope_prefix: Option<&str>,
) -> Result<Option<String>, String> {
    let account = validate_account_name(account)?;

    if let Some(path) = test_store_path(account) {
        if !path.exists() {
            return Ok(None);
        }
        let raw =
            std::fs::read_to_string(&path).map_err(|error| format!("read test secret: {error}"))?;
        let trimmed = raw.trim();
        return Ok((!trimmed.is_empty()).then(|| trimmed.to_string()));
    }

    #[cfg(target_os = "macos")]
    {
        let output = Command::new("/usr/bin/security")
            .args([
                "find-generic-password",
                "-s",
                KEYCHAIN_SERVICE,
                "-a",
                account,
                "-w",
            ])
            .output()
            .map_err(|error| format!("invoke macOS keychain: {error}"))?;
        if output.status.success() {
            let text = String::from_utf8(output.stdout)
                .map_err(|error| format!("decode keychain secret: {error}"))?;
            let trimmed = text.trim();
            return Ok((!trimmed.is_empty()).then(|| trimmed.to_string()));
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let output = Command::new("secret-tool")
            .args(["lookup", "service", KEYCHAIN_SERVICE, "account", account])
            .output()
            .map_err(|error| format!("spawn secret-tool: {error}"))?;
        if output.status.success() {
            let text = String::from_utf8(output.stdout)
                .map_err(|error| format!("decode secret-tool secret: {error}"))?;
            let trimmed = text.trim();
            return Ok((!trimmed.is_empty()).then(|| trimmed.to_string()));
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(path) = crate::storage::fallback_logs_dir().and_then(|d| {
            d.parent()
                .map(|p| p.join("credentials").join(format!("{account}.dpapi")))
        }) {
            if path.exists() {
                let script = format!(
                    "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); \
                     $e = [System.IO.File]::ReadAllBytes('{}'); \
                     $b = [System.Security.Cryptography.ProtectedData]::Unprotect($e, $null, [System.Security.Cryptography.DataProtectionScope]::CurrentUser); \
                     [Console]::Out.Write([System.Text.Encoding]::UTF8.GetString($b))",
                    path.to_string_lossy().replace('\'', "''")
                );
                let output = Command::new("powershell.exe")
                    .args(["-NoProfile", "-NonInteractive", "-Command", &script])
                    .output()
                    .map_err(|error| format!("spawn DPAPI unprotect: {error}"))?;
                if output.status.success() {
                    let text = String::from_utf8(output.stdout)
                        .map_err(|error| format!("decode DPAPI secret: {error}"))?;
                    let trimmed = text.trim();
                    return Ok((!trimmed.is_empty()).then(|| trimmed.to_string()));
                }
            }
        }
    }

    // Legacy plaintext files remain readable without Electron safeStorage; encrypted legacy files
    // return None so callers can treat them as sealed-elsewhere until re-saved.
    if let Some(file_name) = legacy_file_name {
        if let Some(path) = legacy_orca_file_path(file_name) {
            if let Ok(raw) = std::fs::read(&path) {
                return Ok(read_plaintext_legacy_secret(&raw, envelope_prefix));
            }
        }
    }

    Ok(None)
}

pub fn has_secret(account: &str, legacy_file_name: Option<&str>) -> Result<bool, String> {
    let account = validate_account_name(account)?;

    if let Some(path) = test_store_path(account) {
        return Ok(path.exists());
    }

    if keychain_has_secret(account) {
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

pub fn secret_protection(
    account: &str,
    legacy_file_name: Option<&str>,
    envelope_prefix: Option<&str>,
) -> Result<Option<&'static str>, String> {
    let account = validate_account_name(account)?;

    if let Some(path) = test_store_path(account) {
        return Ok(path.exists().then_some("sealed"));
    }

    if keychain_has_secret(account) {
        return Ok(Some("sealed"));
    }

    if let Some(file_name) = legacy_file_name {
        if let Some(path) = legacy_orca_file_path(file_name) {
            if let Ok(raw) = std::fs::read(&path) {
                return Ok(Some(classify_legacy_bytes(&raw, envelope_prefix)));
            }
        }
    }

    Ok(None)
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
        assert!(validate_account_name("-flag").is_err());
        assert!(validate_account_name("bad name").is_err());
        assert!(validate_account_name("").is_err());
    }

    #[test]
    fn formats_macos_keychain_add_command_with_hex_without_raw_secret() {
        let secret = "sk-test \"quoted\"\nline2";
        let cmd = format_macos_keychain_add_command(KEYCHAIN_SERVICE, "zcode-plan", secret);
        assert!(cmd.starts_with(
            "add-generic-password -U -s com.stablyai.orca.credentials -a zcode-plan -X "
        ));
        assert!(!cmd.contains("sk-test"));
        assert!(!cmd.contains("quoted"));
        let hex_part = cmd.trim_end().rsplit(' ').next().unwrap();
        assert_eq!(hex_part, encode_hex(secret.as_bytes()));
    }

    #[test]
    fn classifies_legacy_envelopes_and_unenveloped_credentials() {
        let prefix = Some("orca-zcode-plan-api-key:v1:");
        assert_eq!(
            classify_legacy_bytes(b"orca-zcode-plan-api-key:v1:plaintext:c2stMTIz", prefix),
            "plaintext"
        );
        assert_eq!(
            classify_legacy_bytes(b"orca-zcode-plan-api-key:v1:encrypted:AQID", prefix),
            "sealed"
        );
        assert_eq!(
            classify_legacy_bytes(b"raw-plaintext-cookie", None),
            "plaintext"
        );
        assert_eq!(
            classify_legacy_bytes(&[0x76, 0x31, 0x30, 0xFF, 0x00, 0x01], None),
            "sealed"
        );
        assert_eq!(
            read_plaintext_legacy_secret(b"orca-zcode-plan-api-key:v1:plaintext:c2stMTIz", prefix)
                .as_deref(),
            Some("sk-123")
        );
        assert_eq!(
            read_plaintext_legacy_secret(b"orca-zcode-plan-api-key:v1:encrypted:AQID", prefix),
            None
        );
    }
}
