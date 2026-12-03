use std::io::Write;
use std::process::{Command, Stdio};

const MAX_CLIPBOARD_TEXT_BYTES: usize = 16 * 1024 * 1024;

pub fn read_text() -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        let output = Command::new("/usr/bin/pbpaste")
            .env("LC_CTYPE", "UTF-8")
            .output()
            .map_err(|error| format!("read clipboard: {error}"))?;
        if !output.status.success() {
            return Err(format!("pbpaste exited with status {}", output.status));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    #[cfg(target_os = "windows")]
    {
        let script = "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); \
                      Get-Clipboard -Raw";
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()
            .map_err(|error| format!("read clipboard: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "Get-Clipboard exited with status {}",
                output.status
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for (program, args) in [
            ("wl-paste", &["--no-newline"][..]),
            ("xclip", &["-selection", "clipboard", "-o"][..]),
            ("xsel", &["--clipboard", "--output"][..]),
        ] {
            if let Ok(output) = Command::new(program).args(args).output() {
                if output.status.success() {
                    return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
                }
            }
        }
        Err("no Linux clipboard tool available (wl-paste, xclip, or xsel)".to_string())
    }
}

pub fn write_text(text: &str) -> Result<(), String> {
    if text.len() > MAX_CLIPBOARD_TEXT_BYTES {
        return Err("clipboard text exceeds maximum allowed size".to_string());
    }

    #[cfg(target_os = "macos")]
    {
        pipe_to_command("/usr/bin/pbcopy", &[], text, &[("LC_CTYPE", "UTF-8")])
    }

    #[cfg(target_os = "windows")]
    {
        let script = "[Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false); \
                      $input = [Console]::In.ReadToEnd(); Set-Clipboard -Value $input";
        pipe_to_command(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", script],
            text,
            &[],
        )
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for (program, args) in [
            ("wl-copy", &[][..]),
            ("xclip", &["-selection", "clipboard"][..]),
            ("xsel", &["--clipboard", "--input"][..]),
        ] {
            if pipe_to_command(program, args, text, &[]).is_ok() {
                return Ok(());
            }
        }
        Err("no Linux clipboard tool available (wl-copy, xclip, or xsel)".to_string())
    }
}

fn pipe_to_command(
    program: &str,
    args: &[&str],
    input: &str,
    envs: &[(&str, &str)],
) -> Result<(), String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    for (key, value) in envs {
        cmd.env(key, value);
    }
    let mut child = cmd
        .spawn()
        .map_err(|error| format!("spawn {program}: {error}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input.as_bytes())
            .map_err(|error| format!("write to {program}: {error}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|error| format!("wait for {program}: {error}"))?;
    if !output.status.success() {
        return Err(format!("{program} exited with status {}", output.status));
    }
    Ok(())
}
