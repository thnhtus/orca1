use super::api::{Ctx, Routes};
use serde_json::Value;

#[allow(dead_code)]
pub fn parse_wsl_distro_list(raw: &[u8]) -> Vec<String> {
    let text = if raw.starts_with(&[0xFF, 0xFE]) {
        let pairs: Vec<u16> = raw[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&pairs)
    } else if raw.contains(&0) && raw.len().is_multiple_of(2) {
        let pairs: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&pairs)
    } else {
        String::from_utf8_lossy(raw).into_owned()
    };

    text.replace('\0', "")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

fn wsl_is_available(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        let ok = std::process::Command::new("wsl.exe")
            .arg("--status")
            .output()
            .is_ok_and(|out| out.status.success());
        Ok(Value::Bool(ok))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(Value::Bool(false))
    }
}

fn wsl_list_distros(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        let Ok(output) = std::process::Command::new("wsl.exe")
            .args(["--list", "--quiet"])
            .output()
        else {
            return Ok(Value::Array(Vec::new()));
        };
        if !output.status.success() {
            return Ok(Value::Array(Vec::new()));
        }
        let distros = parse_wsl_distro_list(&output.stdout)
            .into_iter()
            .map(Value::String)
            .collect();
        Ok(Value::Array(distros))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(Value::Array(Vec::new()))
    }
}

fn wsl_resolve_mapped_drive_path(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        let Some(raw_path) = params
            .as_ref()
            .and_then(|v| v.get("path"))
            .and_then(Value::as_str)
            .map(str::trim)
        else {
            return Ok(Value::Null);
        };
        let bytes = raw_path.as_bytes();
        if bytes.len() < 2 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
            return Ok(Value::Null);
        }
        let drive_prefix = format!("{}:", (bytes[0] as char).to_ascii_uppercase());
        let Ok(output) = std::process::Command::new("net")
            .args(["use", &drive_prefix])
            .output()
        else {
            return Ok(Value::Null);
        };
        if !output.status.success() {
            return Ok(Value::Null);
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            let trimmed = line.trim();
            if let Some(unc) = trimmed.strip_prefix("Remote name") {
                let target = unc.trim();
                let lower = target.to_ascii_lowercase();
                if lower.starts_with("\\\\wsl.localhost\\") || lower.starts_with("\\\\wsl$\\") {
                    let rest = raw_path[2..].replace('/', "\\");
                    return Ok(Value::String(format!("{target}{rest}")));
                }
            }
        }
        Ok(Value::Null)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = params;
        Ok(Value::Null)
    }
}

pub const ROUTES: Routes = &[
    ("wsl.isAvailable", wsl_is_available),
    ("wsl.listDistros", wsl_list_distros),
    ("wsl.resolveMappedDrivePath", wsl_resolve_mapped_drive_path),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_utf16le_and_utf8_wsl_distro_output() {
        assert_eq!(
            parse_wsl_distro_list(b"Ubuntu-24.04\r\nDebian\r\n\r\n"),
            vec!["Ubuntu-24.04", "Debian"]
        );
        let mut utf16 = vec![0xFF, 0xFE];
        for ch in "Ubuntu\r\nAlpine\r\n".encode_utf16() {
            utf16.extend_from_slice(&ch.to_le_bytes());
        }
        assert_eq!(parse_wsl_distro_list(&utf16), vec!["Ubuntu", "Alpine"]);
    }
}
