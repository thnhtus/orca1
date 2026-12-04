use super::api::{Ctx, Routes};
use crate::os_dialogs::decode_base64;
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

// cursor-agent 2026.06+ keeps the token in the OS secret store instead of auth.json.
const KEYCHAIN_SERVICE: &str = "cursor-access-token";
const KEYCHAIN_ACCOUNT: &str = "cursor-user";
// Cursor 3.x encrypts IDE tokens at rest with this prefix + Chromium os_crypt AES-256-GCM.
const SAFE_STORAGE_PREFIX: &str = "cursor-safe-storage:v1:";
const DPAPI_KEY_PREFIX: &[u8] = b"DPAPI";
const KEYCHAIN_UNAVAILABLE: &str = "Unable to read the Cursor login from the macOS Keychain";
const KEYRING_UNAVAILABLE: &str = "Unable to read the Cursor login from the Linux keyring";
const KEYRING_LOCKED: &str =
    "Orca couldn't read the Cursor login from your Linux keyring (locked or access not granted).";
const CLI_INVALID: &str = "Cursor CLI auth file is invalid";
const CLI_UNREADABLE: &str = "Unable to read the Cursor CLI auth file";
const DPAPI_ERROR: &str = "Unable to decrypt the Cursor CLI login";
const IDE_KEY_ERROR: &str = "Unable to read the Cursor IDE encryption key";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorAuthPaths {
    pub cli_auth: PathBuf,
    pub cli_config: PathBuf,
    pub desktop_state_db: PathBuf,
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

fn env_trimmed(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(|v| v.to_string_lossy().trim().to_string())
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

impl Default for CursorAuthPaths {
    fn default() -> Self {
        let home = home_dir();
        let (cli_root, desktop_root) = if cfg!(target_os = "macos") {
            (
                home.join(".cursor"),
                home.join("Library")
                    .join("Application Support")
                    .join("Cursor"),
            )
        } else if cfg!(target_os = "windows") {
            let root =
                env_trimmed("APPDATA").unwrap_or_else(|| home.join("AppData").join("Roaming"));
            (root.join("Cursor"), root.join("Cursor"))
        } else {
            let root = env_trimmed("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
            (root.join("cursor"), root.join("Cursor"))
        };
        Self {
            cli_auth: cli_root.join("auth.json"),
            cli_config: cli_root.join("cli-config.json"),
            desktop_state_db: desktop_root
                .join("User")
                .join("globalStorage")
                .join("state.vscdb"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenSource {
    Keychain,
    Cli,
    Desktop,
}

impl TokenSource {
    pub fn as_str(self) -> &'static str {
        match self {
            TokenSource::Keychain => "keychain",
            TokenSource::Cli => "cli",
            TokenSource::Desktop => "desktop",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorSessionToken {
    pub raw: String,
    /// WorkOS subject (`auth0|user_…`), the first half of the dashboard session cookie.
    pub subject: String,
    pub expires_at_ms: Option<i64>,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn decode_base64url(segment: &str) -> Option<Vec<u8>> {
    let normalised: String = segment
        .chars()
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            other => other,
        })
        .collect();
    let padded = match normalised.len() % 4 {
        0 => normalised,
        n => format!("{normalised}{}", "=".repeat(4 - n)),
    };
    decode_base64(&padded).ok()
}

/// Reads `sub`/`exp` from a JWT payload without verifying the signature (the token is the credential).
pub fn decode_jwt_payload(token: &str) -> Option<(Option<String>, Option<i64>)> {
    let mut parts = token.split('.');
    let _header = parts.next()?;
    let payload = parts.next()?;
    if payload.is_empty() {
        return None;
    }
    let bytes = decode_base64url(payload)?;
    let parsed: Value = serde_json::from_slice(&bytes).ok()?;
    let subject = parsed
        .get("sub")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let exp = parsed.get("exp").and_then(Value::as_f64).and_then(|n| {
        if n.is_finite() {
            Some((n * 1000.0) as i64)
        } else {
            None
        }
    });
    Some((subject, exp))
}

pub fn parse_cursor_session_token(raw: &str) -> Option<CursorSessionToken> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (subject, expires_at_ms) = decode_jwt_payload(trimmed)?;
    let subject = subject?;
    Some(CursorSessionToken {
        raw: trimmed.to_string(),
        subject,
        expires_at_ms,
    })
}

pub fn is_cursor_session_token_expired(token: &CursorSessionToken, now: i64) -> bool {
    token.expires_at_ms.is_some_and(|exp| exp <= now)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CursorIdentity {
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub membership_type: Option<String>,
    pub subscription_status: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CursorAuthSession {
    pub identity: CursorIdentity,
    pub token: CursorSessionToken,
    pub source: TokenSource,
}

pub enum CursorAuthRead {
    Missing,
    Error(String),
    Ok(Box<CursorAuthSession>),
}

pub fn parse_cursor_cli_config(contents: &str) -> (Option<String>, Option<String>) {
    let Ok(parsed) = serde_json::from_str::<Value>(contents) else {
        return (None, None);
    };
    let auth_info = parsed.get("authInfo").and_then(Value::as_object);
    let pick = |key: &str| {
        auth_info
            .and_then(|m| m.get(key))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    (pick("email"), pick("displayName"))
}

pub fn read_cursor_cli_identity(config_path: &Path) -> CursorIdentity {
    let Ok(raw) = std::fs::read_to_string(config_path) else {
        return CursorIdentity::default();
    };
    let (email, display_name) = parse_cursor_cli_config(&raw);
    CursorIdentity {
        email,
        display_name,
        ..CursorIdentity::default()
    }
}

/// auth.json holds `{ accessToken }`; newer CLI builds keep `{ storedIn: "os-secret-store" }`.
enum CliFileRead {
    Missing,
    Error(String),
    InKeyring,
    Ok(String),
}

fn parse_cli_credentials(text: &str) -> CliFileRead {
    let Ok(parsed) = serde_json::from_str::<Value>(text) else {
        return CliFileRead::Error(CLI_INVALID.to_string());
    };
    if let Some(token) = parsed.get("accessToken").and_then(Value::as_str) {
        if !token.is_empty() {
            return CliFileRead::Ok(token.to_string());
        }
    }
    if parsed.get("storedIn").and_then(Value::as_str) == Some("os-secret-store") {
        CliFileRead::InKeyring
    } else {
        CliFileRead::Missing
    }
}

fn read_cli_file(auth_path: &Path) -> CliFileRead {
    if !auth_path.exists() {
        return CliFileRead::Missing;
    }
    match std::fs::read_to_string(auth_path) {
        Ok(raw) => parse_cli_credentials(&raw),
        Err(error) => CliFileRead::Error(
            if error.kind() == std::io::ErrorKind::InvalidData {
                CLI_INVALID
            } else {
                CLI_UNREADABLE
            }
            .to_string(),
        ),
    }
}

fn read_macos_keychain_token() -> Result<Option<String>, String> {
    let output = Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-s",
            KEYCHAIN_SERVICE,
            "-a",
            KEYCHAIN_ACCOUNT,
            "-w",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| KEYCHAIN_UNAVAILABLE.to_string())?;
    if !output.status.success() {
        // Item not found is a normal signed-out state, not an error.
        return Ok(None);
    }
    let text = String::from_utf8(output.stdout).map_err(|_| KEYCHAIN_UNAVAILABLE.to_string())?;
    let trimmed = text.trim();
    Ok((!trimmed.is_empty()).then(|| trimmed.to_string()))
}

fn read_linux_keyring_token() -> Result<Option<String>, String> {
    // `search` instead of `lookup`: never unlocks, so background polls do not prompt.
    let output = Command::new("secret-tool")
        .args([
            "search",
            "service",
            "cursor-credentials",
            "account",
            "cursor-user",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| KEYRING_UNAVAILABLE.to_string())?;
    if !output.status.success() {
        return Err(KEYRING_UNAVAILABLE.to_string());
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        if let Some(secret) = line.strip_prefix("secret = ") {
            return Ok(Some(secret.to_string()));
        }
    }
    // A matched item prints without its secret while it is locked or access was not granted.
    if text.lines().any(|l| l.starts_with('[')) {
        return Err(KEYRING_LOCKED.to_string());
    }
    Ok(None)
}

fn unprotect_dpapi(blob_b64: &str) -> Result<Option<Vec<u8>>, String> {
    const SCRIPT: &str = concat!(
        "try { Add-Type -AssemblyName System.Security.Cryptography.ProtectedData -ErrorAction Stop }",
        "catch { try { Add-Type -AssemblyName System.Security -ErrorAction Stop } catch {} };",
        "$in=[Convert]::FromBase64String([Console]::In.ReadLine());",
        "$out=[System.Security.Cryptography.ProtectedData]::Unprotect($in,$null,",
        "[System.Security.Cryptography.DataProtectionScope]::CurrentUser);",
        "[Convert]::ToBase64String($out)"
    );
    use std::io::Write;
    let mut child = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| DPAPI_ERROR.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(blob_b64.trim().as_bytes())
            .map_err(|_| DPAPI_ERROR.to_string())?;
    }
    let output = child
        .wait_with_output()
        .map_err(|_| DPAPI_ERROR.to_string())?;
    if !output.status.success() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    decode_base64(trimmed)
        .map(Some)
        .map_err(|_| DPAPI_ERROR.to_string())
}

fn read_windows_dpapi_token(auth_path: &Path) -> Result<Option<String>, String> {
    let dpapi_path = auth_path.with_file_name("auth.dpapi");
    let Ok(raw) = std::fs::read_to_string(&dpapi_path) else {
        return Ok(None);
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&raw) else {
        return Ok(None);
    };
    if parsed.get("version").and_then(Value::as_u64) != Some(1) {
        return Ok(None);
    }
    let Some(blob) = parsed.get("dpapi").and_then(Value::as_str) else {
        return Ok(None);
    };
    let Some(plaintext) = unprotect_dpapi(blob)? else {
        return Err(DPAPI_ERROR.to_string());
    };
    let text = String::from_utf8_lossy(&plaintext).to_string();
    match parse_cli_credentials(&text) {
        CliFileRead::Ok(token) => Ok(Some(token)),
        _ => Ok(None),
    }
}

#[derive(Default)]
pub struct CursorDesktopProfile {
    pub access_token: Option<String>,
    pub email: Option<String>,
    pub membership_type: Option<String>,
    pub subscription_status: Option<String>,
}

fn read_desktop_profile(db_path: &Path) -> Option<CursorDesktopProfile> {
    if !db_path.exists() {
        return None;
    }
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let _ = conn.busy_timeout(Duration::from_millis(250));
    let mut stmt = conn
        .prepare("SELECT key, value FROM ItemTable WHERE key LIKE 'cursorAuth/%'")
        .ok()?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, rusqlite::types::Value>(1)?,
            ))
        })
        .ok()?;
    let mut profile = CursorDesktopProfile::default();
    for row in rows.flatten() {
        let value = match row.1 {
            rusqlite::types::Value::Text(text) => text,
            rusqlite::types::Value::Blob(bytes) => String::from_utf8_lossy(&bytes).to_string(),
            _ => continue,
        };
        let trimmed = value.trim();
        if trimmed.is_empty() {
            continue;
        }
        match row.0.as_str() {
            "cursorAuth/accessToken" => profile.access_token = Some(trimmed.to_string()),
            "cursorAuth/cachedEmail" => profile.email = Some(trimmed.to_string()),
            "cursorAuth/stripeMembershipType" => {
                profile.membership_type = Some(trimmed.to_string())
            }
            "cursorAuth/stripeSubscriptionStatus" => {
                profile.subscription_status = Some(trimmed.to_string())
            }
            _ => {}
        }
    }
    Some(profile)
}

fn decrypt_ide_token(stored: &str, db_path: &Path) -> Result<Option<String>, String> {
    if !cfg!(target_os = "windows") || !stored.starts_with(SAFE_STORAGE_PREFIX) {
        return Ok(Some(stored.to_string()));
    }
    let local_state = db_path
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .map(|root| root.join("Local State"));
    let Some(local_state) = local_state else {
        return Ok(None);
    };
    let Ok(raw) = std::fs::read_to_string(&local_state) else {
        return Ok(None);
    };
    let Ok(parsed) = serde_json::from_str::<Value>(&raw) else {
        return Ok(None);
    };
    let Some(encrypted_key) = parsed
        .get("os_crypt")
        .and_then(|c| c.get("encrypted_key"))
        .and_then(Value::as_str)
    else {
        return Ok(None);
    };
    let Ok(wrapped) = decode_base64(encrypted_key) else {
        return Ok(None);
    };
    if wrapped.len() <= DPAPI_KEY_PREFIX.len() || !wrapped.starts_with(DPAPI_KEY_PREFIX) {
        return Ok(None);
    }
    let key_b64 = wrapped[DPAPI_KEY_PREFIX.len()..].to_vec();
    let encrypted_key_b64 = crate::os_dialogs::encode_base64(&key_b64);
    let Some(key) = unprotect_dpapi(&encrypted_key_b64)? else {
        return Err(IDE_KEY_ERROR.to_string());
    };
    if key.len() != 32 {
        return Err(IDE_KEY_ERROR.to_string());
    }
    let Ok(payload) = decode_base64(&stored[SAFE_STORAGE_PREFIX.len()..]) else {
        return Ok(None);
    };
    // Chromium os_crypt: 3-byte version tag, 12-byte nonce, ciphertext, 16-byte GCM tag.
    if payload.len() < 3 + 12 + 16 {
        return Ok(None);
    }
    use aes_gcm::aead::Aead;
    use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
    let cipher = match Aes256Gcm::new_from_slice(&key) {
        Ok(cipher) => cipher,
        Err(_) => return Err(IDE_KEY_ERROR.to_string()),
    };
    let nonce = Nonce::from_slice(&payload[3..15]);
    match cipher.decrypt(nonce, &payload[15..]) {
        Ok(plaintext) => Ok(Some(String::from_utf8_lossy(&plaintext).to_string())),
        Err(_) => Ok(None),
    }
}

fn session_from(
    raw: &str,
    source: TokenSource,
    identity: CursorIdentity,
) -> Option<CursorAuthSession> {
    let token = parse_cursor_session_token(raw)?;
    Some(CursorAuthSession {
        identity,
        token,
        source,
    })
}

/// One auth source: the token it holds, or the error that prevented reading it.
struct Candidate {
    source: TokenSource,
    identity: CursorIdentity,
    read: Result<Option<String>, String>,
}

fn keychain_candidate(paths: &CursorAuthPaths) -> Candidate {
    let read = if cfg!(target_os = "macos") {
        read_macos_keychain_token()
    } else if cfg!(target_os = "windows") {
        Ok(None)
    } else {
        match read_cli_file(&paths.cli_auth) {
            CliFileRead::InKeyring => read_linux_keyring_token(),
            _ => Ok(None),
        }
    };
    Candidate {
        source: TokenSource::Keychain,
        identity: read_cursor_cli_identity(&paths.cli_config),
        read,
    }
}

fn cli_candidate(paths: &CursorAuthPaths) -> Candidate {
    let file = read_cli_file(&paths.cli_auth);
    let read = if cfg!(target_os = "windows") && matches!(file, CliFileRead::InKeyring) {
        read_windows_dpapi_token(&paths.cli_auth)
    } else {
        cli_file_token(file)
    };
    Candidate {
        source: TokenSource::Cli,
        identity: read_cursor_cli_identity(&paths.cli_config),
        read,
    }
}

fn desktop_candidate(paths: &CursorAuthPaths) -> Option<Candidate> {
    let profile = read_desktop_profile(&paths.desktop_state_db)?;
    let stored = profile.access_token.as_deref()?;
    let read = decrypt_ide_token(stored, &paths.desktop_state_db);
    Some(Candidate {
        source: TokenSource::Desktop,
        identity: CursorIdentity {
            email: profile.email,
            display_name: None,
            membership_type: profile.membership_type,
            subscription_status: profile.subscription_status,
        },
        read,
    })
}

/// Priority: live CLI secret store, CLI auth file, then Cursor IDE; never refreshes or writes credentials.
pub fn read_cursor_auth_session(paths: &CursorAuthPaths) -> CursorAuthRead {
    let now = now_ms();
    let mut errors: Vec<String> = Vec::new();
    // A live lower-priority session outranks an expired CLI token.
    let mut expired: Option<CursorAuthSession> = None;
    let mut candidates = vec![keychain_candidate(paths), cli_candidate(paths)];
    candidates.extend(desktop_candidate(paths));
    for candidate in candidates {
        let token = match candidate.read {
            Ok(Some(token)) => token,
            Ok(None) => continue,
            Err(error) => {
                // A failed IDE key read may hide a live sign-in, so it outranks expired-login guidance.
                if candidate.source == TokenSource::Desktop {
                    return CursorAuthRead::Error(error);
                }
                errors.push(error);
                continue;
            }
        };
        let Some(session) = session_from(&token, candidate.source, candidate.identity) else {
            continue;
        };
        if is_cursor_session_token_expired(&session.token, now) {
            expired.get_or_insert(session);
            continue;
        }
        return CursorAuthRead::Ok(Box::new(session));
    }
    if let Some(session) = expired {
        return CursorAuthRead::Ok(Box::new(session));
    }
    match errors.into_iter().next() {
        Some(error) => CursorAuthRead::Error(error),
        None => CursorAuthRead::Missing,
    }
}

fn cli_file_token(read: CliFileRead) -> Result<Option<String>, String> {
    match read {
        CliFileRead::Ok(token) => Ok(Some(token)),
        CliFileRead::Error(error) => Err(error),
        CliFileRead::Missing | CliFileRead::InKeyring => Ok(None),
    }
}

/// Presence of any Cursor login (secret store, CLI auth file, or IDE DB) without exposing the token.
pub fn is_cursor_auth_configured(paths: &CursorAuthPaths) -> bool {
    matches!(read_cursor_auth_session(paths), CursorAuthRead::Ok(_))
}

fn cursor_get_status(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let paths = CursorAuthPaths::default();
    let signed_out = |error: Option<String>| {
        json!({
            "signedIn": false,
            "email": null,
            "displayName": null,
            "credentialSource": null,
            "planType": null,
            "tokenFresh": false,
            "error": error,
        })
    };
    match read_cursor_auth_session(&paths) {
        CursorAuthRead::Ok(session) => Ok(json!({
            "signedIn": true,
            "email": session.identity.email,
            "displayName": session.identity.display_name,
            "credentialSource": session.source.as_str(),
            "planType": session.identity.membership_type,
            "tokenFresh": !is_cursor_session_token_expired(&session.token, now_ms()),
            "error": null,
        })),
        CursorAuthRead::Error(error) => Ok(signed_out(Some(error))),
        CursorAuthRead::Missing => Ok(signed_out(None)),
    }
}

pub const ROUTES: Routes = &[("cursorAccounts.getStatus", cursor_get_status)];

#[cfg(test)]
mod tests {
    use super::*;

    fn b64url(input: &str) -> String {
        crate::os_dialogs::encode_base64(input.as_bytes())
            .trim_end_matches('=')
            .replace('+', "-")
            .replace('/', "_")
    }

    fn jwt(payload: &str) -> String {
        format!("{}.{}.sig", b64url(r#"{"alg":"RS256"}"#), b64url(payload))
    }

    #[test]
    fn parses_cursor_cli_identity() {
        let raw = r#"{ "authInfo": { "email": "dev@orca.sh", "displayName": "Dev" } }"#;
        assert_eq!(
            parse_cursor_cli_config(raw),
            (Some("dev@orca.sh".to_string()), Some("Dev".to_string()))
        );
        assert_eq!(parse_cursor_cli_config("{bad"), (None, None));
    }

    #[test]
    fn parses_jwt_subject_and_expiry() {
        let token = jwt(r#"{"sub":"auth0|user_1","exp":2000000000}"#);
        let parsed = parse_cursor_session_token(&token).expect("session token");
        assert_eq!(parsed.subject, "auth0|user_1");
        assert_eq!(parsed.expires_at_ms, Some(2_000_000_000_000));
        assert!(!is_cursor_session_token_expired(&parsed, 1_000_000));
        assert!(is_cursor_session_token_expired(&parsed, 2_000_000_000_001));
    }

    #[test]
    fn rejects_tokens_without_subject() {
        assert!(parse_cursor_session_token(&jwt(r#"{"exp":1}"#)).is_none());
        assert!(parse_cursor_session_token("   ").is_none());
        assert!(parse_cursor_session_token("not-a-jwt").is_none());
    }

    #[test]
    fn classifies_cli_credentials() {
        assert!(matches!(
            parse_cli_credentials(r#"{"accessToken":"tok"}"#),
            CliFileRead::Ok(token) if token == "tok"
        ));
        assert!(matches!(
            parse_cli_credentials(r#"{"storedIn":"os-secret-store"}"#),
            CliFileRead::InKeyring
        ));
        assert!(matches!(
            parse_cli_credentials(r#"{}"#),
            CliFileRead::Missing
        ));
        assert!(matches!(
            parse_cli_credentials("{oops"),
            CliFileRead::Error(_)
        ));
    }

    #[test]
    fn prefers_live_cli_file_over_expired_keychain_when_keychain_absent() {
        let dir = std::env::temp_dir().join(format!("orca-cursor-{}", now_ms()));
        let _ = std::fs::create_dir_all(&dir);
        let future = now_ms() / 1000 + 3600;
        std::fs::write(
            dir.join("auth.json"),
            format!(
                r#"{{"accessToken":"{}"}}"#,
                jwt(&format!(r#"{{"sub":"u1","exp":{future}}}"#))
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join("cli-config.json"),
            r#"{"authInfo":{"email":"cli@orca.sh"}}"#,
        )
        .unwrap();
        let paths = CursorAuthPaths {
            cli_auth: dir.join("auth.json"),
            cli_config: dir.join("cli-config.json"),
            desktop_state_db: dir.join("missing-state.vscdb"),
        };
        let read = read_cursor_auth_session(&paths);
        let CursorAuthRead::Ok(session) = read else {
            panic!("expected a live CLI session");
        };
        // Linux/Windows take the CLI path here; macOS reads the real Keychain first.
        if !cfg!(target_os = "macos") {
            assert_eq!(session.source, TokenSource::Cli);
            assert_eq!(session.identity.email.as_deref(), Some("cli@orca.sh"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
