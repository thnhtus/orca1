use std::process::Command;

pub fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let bytes: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if bytes.is_empty() {
        return Ok(Vec::new());
    }
    if !bytes.len().is_multiple_of(4) {
        return Err("invalid base64 length".to_string());
    }
    fn decode_char(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let (chunks, _) = bytes.as_chunks::<4>();
    let total = chunks.len();
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = idx + 1 == total;
        let a = decode_char(chunk[0]).ok_or_else(|| "invalid base64 char".to_string())?;
        let b = decode_char(chunk[1]).ok_or_else(|| "invalid base64 char".to_string())?;
        let pad_c = chunk[2] == b'=';
        let pad_d = chunk[3] == b'=';
        if (pad_c && !pad_d) || (!is_last && (pad_c || pad_d)) {
            return Err("invalid base64 padding".to_string());
        }
        let c = if pad_c {
            0
        } else {
            decode_char(chunk[2]).ok_or_else(|| "invalid base64 char".to_string())?
        };
        let d = if pad_d {
            0
        } else {
            decode_char(chunk[3]).ok_or_else(|| "invalid base64 char".to_string())?
        };
        let triple = ((a as u32) << 18) | ((b as u32) << 12) | ((c as u32) << 6) | (d as u32);
        out.push(((triple >> 16) & 0xff) as u8);
        if !pad_c {
            out.push(((triple >> 8) & 0xff) as u8);
        }
        if !pad_d {
            out.push((triple & 0xff) as u8);
        }
    }
    Ok(out)
}

pub fn escape_applescript_string(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\r' | '\n' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

pub fn parse_dialog_lines(stdout: &str) -> Vec<String> {
    stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// Shows a blocking alert whose second button runs a caller action ("Open Backup Folder").
/// Returns `true` when the user picked the action button, `false` for dismiss/cancel.
pub fn confirm_alert_with_action(
    title: &str,
    message: &str,
    action_label: &str,
) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "set theChoice to display dialog \"{}\" with title \"{}\" buttons {{\"Later\", \"{}\"}} default button \"{}\" with icon caution\nreturn button returned of theChoice",
            escape_applescript_string(message),
            escape_applescript_string(title),
            escape_applescript_string(action_label),
            escape_applescript_string(action_label)
        );
        let output = Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .output()
            .map_err(|error| format!("launch alert: {error}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("-128") {
                return Ok(false);
            }
            return Err(format!("alert failed: {}", stderr.trim()));
        }
        Ok(parse_dialog_lines(&String::from_utf8_lossy(&output.stdout))
            .first()
            .is_some_and(|choice| choice == action_label))
    }

    #[cfg(target_os = "windows")]
    {
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             $r = [System.Windows.Forms.MessageBox]::Show('{}', '{}', \
               [System.Windows.Forms.MessageBoxButtons]::YesNo, \
               [System.Windows.Forms.MessageBoxIcon]::Warning); \
             Write-Output $r",
            message.replace('\'', "''"),
            title.replace('\'', "''")
        );
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", &script])
            .output()
            .map_err(|error| format!("launch alert: {error}"))?;
        if !output.status.success() {
            return Err("alert failed".to_string());
        }
        Ok(parse_dialog_lines(&String::from_utf8_lossy(&output.stdout))
            .first()
            .is_some_and(|choice| choice.eq_ignore_ascii_case("yes")))
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let output = Command::new("zenity")
            .args([
                "--question",
                &format!("--title={title}"),
                &format!("--text={message}"),
                &format!("--ok-label={action_label}"),
                "--cancel-label=Later",
            ])
            .output()
            .map_err(|error| format!("launch alert: {error}"))?;
        if output.status.code() == Some(1) {
            return Ok(false);
        }
        if !output.status.success() {
            return Err("alert failed".to_string());
        }
        Ok(true)
    }
}

/// Shows an acknowledgement-only alert (no destructive action).
pub fn show_info_alert(title: &str, message: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "display dialog \"{}\" with title \"{}\" buttons {{\"OK\"}} default button \"OK\"",
            escape_applescript_string(message),
            escape_applescript_string(title)
        );
        let output = Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .output()
            .map_err(|error| format!("launch alert: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("-128") {
            return Ok(());
        }
        Err(format!("alert failed: {}", stderr.trim()))
    }

    #[cfg(target_os = "windows")]
    {
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             [System.Windows.Forms.MessageBox]::Show('{}', '{}', \
               [System.Windows.Forms.MessageBoxButtons]::OK, \
               [System.Windows.Forms.MessageBoxIcon]::Information) | Out-Null",
            message.replace('\'', "''"),
            title.replace('\'', "''")
        );
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", &script])
            .output()
            .map_err(|error| format!("launch alert: {error}"))?;
        if !output.status.success() {
            return Err("alert failed".to_string());
        }
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let output = Command::new("zenity")
            .args([
                "--info",
                &format!("--title={title}"),
                &format!("--text={message}"),
            ])
            .output()
            .map_err(|error| format!("launch alert: {error}"))?;
        if !output.status.success() && output.status.code() != Some(1) {
            return Err("alert failed".to_string());
        }
        Ok(())
    }
}

pub fn pick_files(
    title: &str,
    extensions: &[&str],
    multiple: bool,
    default_path: Option<&str>,
) -> Result<Vec<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let mut script = format!(
            "set chosenItems to choose file with prompt \"{}\"",
            escape_applescript_string(title)
        );
        if !extensions.is_empty() {
            let quoted: Vec<String> = extensions
                .iter()
                .map(|ext| format!("\"{}\"", escape_applescript_string(ext)))
                .collect();
            script.push_str(&format!(" of type {{{}}}", quoted.join(", ")));
        }
        if multiple {
            script.push_str(" with multiple selections allowed");
        }
        if let Some(dir) = default_path.map(str::trim).filter(|s| !s.is_empty()) {
            script.push_str(&format!(
                " default location POSIX file \"{}\"",
                escape_applescript_string(dir)
            ));
        }
        let body = if multiple {
            format!(
                "{script}\nset outList to {{}}\nrepeat with f in chosenItems\nset end of outList to POSIX path of f\nend repeat\nset AppleScript's text item delimiters to linefeed\nreturn outList as text"
            )
        } else {
            format!("{script}\nreturn POSIX path of chosenItems")
        };
        let output = Command::new("/usr/bin/osascript")
            .args(["-e", &body])
            .output()
            .map_err(|error| format!("launch file dialog: {error}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("-128") {
                return Ok(Vec::new());
            }
            return Err(format!("file dialog failed: {}", stderr.trim()));
        }
        Ok(parse_dialog_lines(&String::from_utf8_lossy(&output.stdout)))
    }

    #[cfg(target_os = "windows")]
    {
        let filter = if extensions.is_empty() {
            "All files (*.*)|*.*".to_string()
        } else {
            let patterns: Vec<String> = extensions.iter().map(|ext| format!("*.{ext}")).collect();
            format!(
                "Supported files ({})|{}|All files (*.*)|*.*",
                patterns.join(", "),
                patterns.join(";")
            )
        };
        let multiselect = if multiple { "$true" } else { "$false" };
        let initial_dir = default_path
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|dir| format!("$dlg.InitialDirectory = '{}'; ", dir.replace('\'', "''")))
            .unwrap_or_default();
        let script = format!(
            "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); \
             Add-Type -AssemblyName System.Windows.Forms; \
             $dlg = New-Object System.Windows.Forms.OpenFileDialog; \
             $dlg.Title = '{}'; \
             $dlg.Filter = '{}'; \
             $dlg.Multiselect = {multiselect}; \
             {initial_dir}\
             if ($dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ \
               $dlg.FileNames | ForEach-Object {{ Write-Output $_ }} \
             }}",
            title.replace('\'', "''"),
            filter.replace('\'', "''")
        );
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", &script])
            .output()
            .map_err(|error| format!("launch file dialog: {error}"))?;
        if !output.status.success() {
            return Err("file dialog failed".to_string());
        }
        Ok(parse_dialog_lines(&String::from_utf8_lossy(&output.stdout)))
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut cmd = Command::new("zenity");
        cmd.arg("--file-selection")
            .arg(format!("--title={title}"))
            .arg("--separator=\n");
        if multiple {
            cmd.arg("--multiple");
        }
        if let Some(dir) = default_path.map(str::trim).filter(|s| !s.is_empty()) {
            cmd.arg(format!("--filename={dir}/"));
        }
        if !extensions.is_empty() {
            let patterns: Vec<String> = extensions.iter().map(|ext| format!("*.{ext}")).collect();
            cmd.arg(format!("--file-filter={}", patterns.join(" ")));
        }
        let output = cmd
            .output()
            .map_err(|error| format!("launch file dialog: {error}"))?;
        if output.status.code() == Some(1) {
            return Ok(Vec::new());
        }
        if !output.status.success() {
            return Err("file dialog failed".to_string());
        }
        Ok(parse_dialog_lines(&String::from_utf8_lossy(&output.stdout)))
    }
}

pub fn pick_directories(
    title: &str,
    multiple: bool,
    default_path: Option<&str>,
) -> Result<Vec<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let mut script = format!(
            "set chosenItems to choose folder with prompt \"{}\"",
            escape_applescript_string(title)
        );
        if multiple {
            script.push_str(" with multiple selections allowed");
        }
        if let Some(dir) = default_path.map(str::trim).filter(|s| !s.is_empty()) {
            script.push_str(&format!(
                " default location POSIX file \"{}\"",
                escape_applescript_string(dir)
            ));
        }
        let body = if multiple {
            format!(
                "{script}\nset outList to {{}}\nrepeat with f in chosenItems\nset end of outList to POSIX path of f\nend repeat\nset AppleScript's text item delimiters to linefeed\nreturn outList as text"
            )
        } else {
            format!("{script}\nreturn POSIX path of chosenItems")
        };
        let output = Command::new("/usr/bin/osascript")
            .args(["-e", &body])
            .output()
            .map_err(|error| format!("launch folder dialog: {error}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("-128") {
                return Ok(Vec::new());
            }
            return Err(format!("folder dialog failed: {}", stderr.trim()));
        }
        Ok(parse_dialog_lines(&String::from_utf8_lossy(&output.stdout)))
    }

    #[cfg(target_os = "windows")]
    {
        let _ = multiple;
        let initial_dir = default_path
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|dir| format!("$dlg.SelectedPath = '{}'; ", dir.replace('\'', "''")))
            .unwrap_or_default();
        let script = format!(
            "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); \
             Add-Type -AssemblyName System.Windows.Forms; \
             $dlg = New-Object System.Windows.Forms.FolderBrowserDialog; \
             $dlg.Description = '{}'; \
             {initial_dir}\
             if ($dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ \
               Write-Output $dlg.SelectedPath \
             }}",
            title.replace('\'', "''")
        );
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", &script])
            .output()
            .map_err(|error| format!("launch folder dialog: {error}"))?;
        if !output.status.success() {
            return Err("folder dialog failed".to_string());
        }
        Ok(parse_dialog_lines(&String::from_utf8_lossy(&output.stdout)))
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut cmd = Command::new("zenity");
        cmd.arg("--file-selection")
            .arg("--directory")
            .arg(format!("--title={title}"))
            .arg("--separator=\n");
        if multiple {
            cmd.arg("--multiple");
        }
        if let Some(dir) = default_path.map(str::trim).filter(|s| !s.is_empty()) {
            cmd.arg(format!("--filename={dir}/"));
        }
        let output = cmd
            .output()
            .map_err(|error| format!("launch folder dialog: {error}"))?;
        if output.status.code() == Some(1) {
            return Ok(Vec::new());
        }
        if !output.status.success() {
            return Err("folder dialog failed".to_string());
        }
        Ok(parse_dialog_lines(&String::from_utf8_lossy(&output.stdout)))
    }
}

pub fn save_file(
    title: &str,
    default_dir: Option<&str>,
    default_name: Option<&str>,
) -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let mut script = format!(
            "set chosenFile to choose file name with prompt \"{}\"",
            escape_applescript_string(title)
        );
        if let Some(name) = default_name.map(str::trim).filter(|s| !s.is_empty()) {
            script.push_str(&format!(
                " default name \"{}\"",
                escape_applescript_string(name)
            ));
        }
        if let Some(dir) = default_dir.map(str::trim).filter(|s| !s.is_empty()) {
            script.push_str(&format!(
                " default location POSIX file \"{}\"",
                escape_applescript_string(dir)
            ));
        }
        let body = format!("{script}\nreturn POSIX path of chosenFile");
        let output = Command::new("/usr/bin/osascript")
            .args(["-e", &body])
            .output()
            .map_err(|error| format!("launch save dialog: {error}"))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("-128") {
                return Ok(None);
            }
            return Err(format!("save dialog failed: {}", stderr.trim()));
        }
        Ok(parse_dialog_lines(&String::from_utf8_lossy(&output.stdout))
            .into_iter()
            .next())
    }
    #[cfg(windows)]
    {
        let dir_line = default_dir
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|d| format!("$dlg.InitialDirectory = '{}'; ", escape_ps_single_quoted(d)))
            .unwrap_or_default();
        let name_line = default_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|n| format!("$dlg.FileName = '{}'; ", escape_ps_single_quoted(n)))
            .unwrap_or_default();
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             $dlg = New-Object System.Windows.Forms.SaveFileDialog; \
             $dlg.Title = '{}'; {dir_line}{name_line} \
             if ($dlg.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ Write-Output $dlg.FileName }}",
            escape_ps_single_quoted(title)
        );
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-STA", "-Command", &script])
            .output()
            .map_err(|error| format!("launch save dialog: {error}"))?;
        if !output.status.success() {
            return Err("save dialog failed".to_string());
        }
        Ok(parse_dialog_lines(&String::from_utf8_lossy(&output.stdout))
            .into_iter()
            .next())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut cmd = Command::new("zenity");
        cmd.args([
            "--file-selection",
            "--save",
            "--confirm-overwrite",
            &format!("--title={title}"),
        ]);
        if let Some(dir) = default_dir.map(str::trim).filter(|s| !s.is_empty()) {
            let target = match default_name.map(str::trim).filter(|s| !s.is_empty()) {
                Some(name) => format!("{dir}/{name}"),
                None => format!("{dir}/"),
            };
            cmd.arg(format!("--filename={target}"));
        } else if let Some(name) = default_name.map(str::trim).filter(|s| !s.is_empty()) {
            cmd.arg(format!("--filename={name}"));
        }
        let output = cmd
            .output()
            .map_err(|error| format!("launch save dialog: {error}"))?;
        if output.status.code() == Some(1) {
            return Ok(None);
        }
        if !output.status.success() {
            return Err("save dialog failed".to_string());
        }
        Ok(parse_dialog_lines(&String::from_utf8_lossy(&output.stdout))
            .into_iter()
            .next())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_base64_and_parses_dialog_lines() {
        assert_eq!(encode_base64(b"hi"), "aGk=");
        assert_eq!(encode_base64(b"orca"), "b3JjYQ==");
        assert_eq!(decode_base64("").unwrap(), b"");
        assert_eq!(decode_base64("aGk=").unwrap(), b"hi");
        assert_eq!(decode_base64("b3Jj YQ==\n").unwrap(), b"orca");
        assert_eq!(
            decode_base64(&encode_base64(b"hello world!")).unwrap(),
            b"hello world!"
        );
        assert!(decode_base64("abc").is_err());
        assert!(decode_base64("a=aa").is_err());
        assert!(decode_base64("!!!!").is_err());
        assert_eq!(
            parse_dialog_lines("  /tmp/a.png \n\n /tmp/b.png  \n"),
            vec!["/tmp/a.png", "/tmp/b.png"]
        );
        assert_eq!(escape_applescript_string("a\"b\\c\nd"), "a\\\"b\\\\c d");
    }
}
