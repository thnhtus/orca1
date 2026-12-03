use std::path::Path;
use std::process::Command;

/// Validates that `raw_url` uses an allowlisted external web scheme (`http://` or `https://`)
/// with no control characters. Anything else is rejected to prevent command or scheme injection.
pub fn validate_external_http_url(raw_url: &str) -> Result<String, String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty()
        || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f)
        || trimmed.starts_with('-')
    {
        return Err("invalid external URL".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    let rest = if let Some(rest) = lower.strip_prefix("https://") {
        rest
    } else if let Some(rest) = lower.strip_prefix("http://") {
        rest
    } else {
        return Err("only http and https URLs are allowed".to_string());
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains(char::is_whitespace) {
        return Err("external URL is missing a valid host".to_string());
    }
    Ok(trimmed.to_string())
}

pub fn open_external_url(raw_url: &str) -> Result<(), String> {
    let url = validate_external_http_url(raw_url)?;
    launch_os_target(&url, false)
}

pub fn open_path_in_default_app(path: &Path) -> Result<(), String> {
    let target = path.to_string_lossy();
    if target.is_empty() {
        return Err("path cannot be empty".to_string());
    }
    launch_os_target(&target, false)
}

pub fn reveal_in_file_manager(path: &Path) -> Result<(), String> {
    let target = path.to_string_lossy();
    if target.is_empty() {
        return Err("path cannot be empty".to_string());
    }
    launch_os_target(&target, true)
}

fn launch_os_target(target: &str, reveal: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let status = {
        let mut cmd = Command::new("/usr/bin/open");
        if reveal {
            cmd.arg("-R");
        }
        cmd.arg("--").arg(target).status()
    };

    #[cfg(target_os = "windows")]
    let status = if reveal {
        Command::new("explorer.exe")
            .arg(format!("/select,{target}"))
            .status()
    } else {
        // `cmd /C start "" <target>` handles both URLs and local file paths.
        Command::new("cmd.exe")
            .args(["/C", "start", "", target])
            .status()
    };

    #[cfg(all(unix, not(target_os = "macos")))]
    let status = {
        let open_target = if reveal {
            Path::new(target)
                .parent()
                .map(|parent| parent.to_string_lossy().into_owned())
                .unwrap_or_else(|| target.to_string())
        } else {
            target.to_string()
        };
        Command::new("xdg-open").arg("--").arg(open_target).status()
    };

    let status = status.map_err(|error| format!("launch OS handler: {error}"))?;
    if !status.success() {
        return Err(format!("OS handler exited with status {status}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_valid_http_and_https_urls() {
        assert_eq!(
            validate_external_http_url("https://github.com/stablyai/orca").as_deref(),
            Ok("https://github.com/stablyai/orca")
        );
        assert_eq!(
            validate_external_http_url("http://127.0.0.1:5291/path?a=1").as_deref(),
            Ok("http://127.0.0.1:5291/path?a=1")
        );
    }

    #[test]
    fn rejects_non_http_schemes_and_injection_inputs() {
        assert!(validate_external_http_url("file:///etc/passwd").is_err());
        assert!(validate_external_http_url("javascript:alert(1)").is_err());
        assert!(validate_external_http_url("smb://evil/share").is_err());
        assert!(validate_external_http_url("-a Calculator").is_err());
        assert!(validate_external_http_url("https://example.com\nwhoami").is_err());
        assert!(validate_external_http_url("https://").is_err());
    }
}
