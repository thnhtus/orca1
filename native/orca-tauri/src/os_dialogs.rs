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
        assert_eq!(
            parse_dialog_lines("  /tmp/a.png \n\n /tmp/b.png  \n"),
            vec!["/tmp/a.png", "/tmp/b.png"]
        );
        assert_eq!(escape_applescript_string("a\"b\\c\nd"), "a\\\"b\\\\c d");
    }
}
