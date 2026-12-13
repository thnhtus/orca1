use crate::storage;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MAX_CLIPBOARD_TEXT_BYTES: usize = 16 * 1024 * 1024;
const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

pub fn parse_png_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || bytes[..8] != PNG_SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    if width == 0 || height == 0 {
        return None;
    }
    Some((width, height))
}

pub fn extract_link_html(html: &str) -> String {
    let trimmed = html.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("<a ") || lower.contains("<a\t") || lower.contains("href=") {
        trimmed.to_string()
    } else {
        String::new()
    }
}

#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(any(test, all(unix, not(target_os = "macos"))))]
pub fn parse_file_uri_list(text: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Some(rest) = trimmed.strip_prefix("file://") else {
            continue;
        };
        let path_part = if let Some(after_localhost) = rest.strip_prefix("localhost/") {
            format!("/{after_localhost}")
        } else if rest.starts_with('/') {
            rest.to_string()
        } else {
            continue;
        };
        let mut decoded = percent_decode(&path_part);
        // Strip leading slash before Windows drive letter (e.g. /C:/dir -> C:/dir).
        let bytes = decoded.as_bytes();
        if bytes.len() >= 3
            && bytes[0] == b'/'
            && bytes[1].is_ascii_alphabetic()
            && bytes[2] == b':'
        {
            decoded.remove(0);
        }
        if !decoded.is_empty() {
            paths.push(decoded);
        }
    }
    paths
}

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
        pipe_to_command(
            "/usr/bin/pbcopy",
            &[],
            text.as_bytes(),
            &[("LC_CTYPE", "UTF-8")],
        )
    }

    #[cfg(target_os = "windows")]
    {
        let script = "[Console]::InputEncoding = [System.Text.UTF8Encoding]::new($false); \
                      $input = [Console]::In.ReadToEnd(); Set-Clipboard -Value $input";
        pipe_to_command(
            "powershell.exe",
            &["-NoProfile", "-NonInteractive", "-Command", script],
            text.as_bytes(),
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
            if pipe_to_command(program, args, text.as_bytes(), &[]).is_ok() {
                return Ok(());
            }
        }
        Err("no Linux clipboard tool available (wl-copy, xclip, or xsel)".to_string())
    }
}

pub fn read_link_html() -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        let output = Command::new("/usr/bin/osascript")
            .args([
                "-l",
                "JavaScript",
                "-e",
                "ObjC.import('AppKit'); var s = $.NSPasteboard.generalPasteboard.stringForType('public.html'); s ? ObjC.unwrap(s) : '';",
            ])
            .output()
            .map_err(|error| format!("read clipboard html: {error}"))?;
        if !output.status.success() {
            return Ok(String::new());
        }
        Ok(extract_link_html(&String::from_utf8_lossy(&output.stdout)))
    }

    #[cfg(target_os = "windows")]
    {
        let script = "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); \
                      Get-Clipboard -TextFormatType Html -Raw";
        let Ok(output) = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()
        else {
            return Ok(String::new());
        };
        if !output.status.success() {
            return Ok(String::new());
        }
        Ok(extract_link_html(&String::from_utf8_lossy(&output.stdout)))
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for (program, args) in [
            ("wl-paste", &["--type", "text/html"][..]),
            (
                "xclip",
                &["-selection", "clipboard", "-t", "text/html", "-o"][..],
            ),
        ] {
            if let Ok(output) = Command::new(program).args(args).output() {
                if output.status.success() {
                    return Ok(extract_link_html(&String::from_utf8_lossy(&output.stdout)));
                }
            }
        }
        Ok(String::new())
    }
}

pub fn read_selection_text() -> Result<String, String> {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for (program, args) in [
            ("wl-paste", &["--primary", "--no-newline"][..]),
            ("xclip", &["-selection", "primary", "-o"][..]),
            ("xsel", &["--primary", "--output"][..]),
        ] {
            if let Ok(output) = Command::new(program).args(args).output() {
                if output.status.success() {
                    return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
                }
            }
        }
        Ok(String::new())
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        Ok(String::new())
    }
}

pub fn write_selection_text(text: &str) -> Result<(), String> {
    if text.len() > MAX_CLIPBOARD_TEXT_BYTES {
        return Err("selection clipboard text exceeds maximum allowed size".to_string());
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for (program, args) in [
            ("wl-copy", &["--primary"][..]),
            ("xclip", &["-selection", "primary"][..]),
            ("xsel", &["--primary", "--input"][..]),
        ] {
            if pipe_to_command(program, args, text.as_bytes(), &[]).is_ok() {
                return Ok(());
            }
        }
        Err("no Linux primary selection clipboard tool available".to_string())
    }
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        Ok(())
    }
}

pub fn has_image() -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        let output = Command::new("/usr/bin/osascript")
            .args(["-e", "clipboard info"])
            .output()
            .map_err(|error| format!("check clipboard info: {error}"))?;
        if !output.status.success() {
            return Ok(false);
        }
        let info = String::from_utf8_lossy(&output.stdout);
        Ok(info.contains("PNGf") || info.contains("TIFF") || info.contains("JPEG"))
    }

    #[cfg(target_os = "windows")]
    {
        let script = "Add-Type -AssemblyName System.Windows.Forms; \
                      if ([System.Windows.Forms.Clipboard]::ContainsImage()) { '1' }";
        let Ok(output) = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", script])
            .output()
        else {
            return Ok(false);
        };
        Ok(output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "1")
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for (program, args) in [
            ("wl-paste", &["--list-types"][..]),
            (
                "xclip",
                &["-selection", "clipboard", "-t", "TARGETS", "-o"][..],
            ),
        ] {
            if let Ok(output) = Command::new(program).args(args).output() {
                if output.status.success() {
                    let types = String::from_utf8_lossy(&output.stdout);
                    return Ok(types.lines().any(|t| t.trim().starts_with("image/")));
                }
            }
        }
        Ok(false)
    }
}

fn temp_clipboard_png_path(prefix: &str) -> Result<PathBuf, String> {
    let id = storage::random_uuid_v4()?;
    Ok(std::env::temp_dir().join(format!("{prefix}_{id}.png")))
}

pub fn read_image_png() -> Result<Option<Vec<u8>>, String> {
    #[cfg(target_os = "macos")]
    {
        let temp_path = temp_clipboard_png_path("orca_cb_read")?;
        let temp_str = temp_path.to_string_lossy().to_string();
        let script = r#"
ObjC.import('AppKit');
ObjC.import('Foundation');
function run(argv) {
  var outPath = argv[0];
  var pb = $.NSPasteboard.generalPasteboard;
  var data = pb.dataForType('public.png');
  if (data && data.length > 0) {
    data.writeToFileAtomically(outPath, true);
    return 'ok';
  }
  var img = $.NSImage.alloc.initWithPasteboard(pb);
  if (!img) { return 'none'; }
  var tiff = img.TIFFRepresentation;
  if (!tiff) { return 'none'; }
  var rep = $.NSBitmapImageRep.imageRepWithData(tiff);
  if (!rep) { return 'none'; }
  var png = rep.representationUsingTypeProperties($.NSBitmapImageFileTypePNG, $({}));
  if (!png) { return 'none'; }
  png.writeToFileAtomically(outPath, true);
  return 'ok';
}
"#;
        let output = Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", script, &temp_str])
            .output()
            .map_err(|error| format!("read clipboard image: {error}"))?;
        let result = if output.status.success()
            && String::from_utf8_lossy(&output.stdout).trim() == "ok"
            && temp_path.is_file()
        {
            Ok(Some(std::fs::read(&temp_path).map_err(|error| {
                format!("read temp clipboard png: {error}")
            })?))
        } else {
            Ok(None)
        };
        let _ = std::fs::remove_file(&temp_path);
        result
    }

    #[cfg(target_os = "windows")]
    {
        let temp_path = temp_clipboard_png_path("orca_cb_read")?;
        let escaped = temp_path.to_string_lossy().replace('\'', "''");
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             Add-Type -AssemblyName System.Drawing; \
             $img = [System.Windows.Forms.Clipboard]::GetImage(); \
             if ($img -ne $null) {{ \
               $img.Save('{escaped}', [System.Drawing.Imaging.ImageFormat]::Png); \
               'ok' \
             }}"
        );
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", &script])
            .output()
            .map_err(|error| format!("read clipboard image: {error}"))?;
        let result = if output.status.success()
            && String::from_utf8_lossy(&output.stdout).trim() == "ok"
            && temp_path.is_file()
        {
            Ok(Some(std::fs::read(&temp_path).map_err(|error| {
                format!("read temp clipboard png: {error}")
            })?))
        } else {
            Ok(None)
        };
        let _ = std::fs::remove_file(&temp_path);
        result
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for (program, args) in [
            ("wl-paste", &["--type", "image/png"][..]),
            (
                "xclip",
                &["-selection", "clipboard", "-t", "image/png", "-o"][..],
            ),
        ] {
            if let Ok(output) = Command::new(program).args(args).output() {
                if output.status.success() && !output.stdout.is_empty() {
                    return Ok(Some(output.stdout));
                }
            }
        }
        Ok(None)
    }
}

pub fn write_image_png(png_bytes: &[u8]) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let temp_path = temp_clipboard_png_path("orca_cb_write")?;
        std::fs::write(&temp_path, png_bytes)
            .map_err(|error| format!("write temp clipboard png: {error}"))?;
        let escaped = temp_path
            .to_string_lossy()
            .replace('\\', "\\\\")
            .replace('"', "\\\"");
        let script =
            format!("set the clipboard to (read (POSIX file \"{escaped}\") as «class PNGf»)");
        let output = Command::new("/usr/bin/osascript")
            .args(["-e", &script])
            .output();
        let _ = std::fs::remove_file(&temp_path);
        let output = output.map_err(|error| format!("write clipboard image: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "write clipboard image failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let temp_path = temp_clipboard_png_path("orca_cb_write")?;
        std::fs::write(&temp_path, png_bytes)
            .map_err(|error| format!("write temp clipboard png: {error}"))?;
        let escaped = temp_path.to_string_lossy().replace('\'', "''");
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             Add-Type -AssemblyName System.Drawing; \
             $img = [System.Drawing.Image]::FromFile('{escaped}'); \
             [System.Windows.Forms.Clipboard]::SetImage($img); \
             $img.Dispose()"
        );
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-STA", "-Command", &script])
            .output();
        let _ = std::fs::remove_file(&temp_path);
        let output = output.map_err(|error| format!("write clipboard image: {error}"))?;
        if !output.status.success() {
            return Err("write clipboard image failed".to_string());
        }
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for (program, args) in [
            ("wl-copy", &["--type", "image/png"][..]),
            ("xclip", &["-selection", "clipboard", "-t", "image/png"][..]),
        ] {
            if pipe_to_command(program, args, png_bytes, &[]).is_ok() {
                return Ok(());
            }
        }
        Err("no Linux clipboard image writer available".to_string())
    }
}

pub fn read_file_paths() -> Result<Vec<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let script = r#"
ObjC.import('AppKit');
ObjC.import('Foundation');
var pb = $.NSPasteboard.generalPasteboard;
var classes = $.NSArray.arrayWithObject($.NSURL);
var urls = pb.readObjectsForClassesOptions(classes, $({ NSPasteboardURLReadingFileURLsOnlyKey: true }));
var out = [];
if (urls) {
  for (var i = 0; i < urls.count; i++) {
    var p = urls.objectAtIndex(i).path;
    if (p) out.push(ObjC.unwrap(p));
  }
}
JSON.stringify(out);
"#;
        let output = Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", script])
            .output()
            .map_err(|error| format!("read clipboard file paths: {error}"))?;
        if !output.status.success() {
            return Ok(Vec::new());
        }
        let text = String::from_utf8_lossy(&output.stdout);
        Ok(serde_json::from_str::<Vec<String>>(text.trim()).unwrap_or_default())
    }

    #[cfg(target_os = "windows")]
    {
        let script = "[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false); \
                      Get-Clipboard -Format FileDropList | ForEach-Object { $_.FullName }";
        let Ok(output) = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()
        else {
            return Ok(Vec::new());
        };
        if !output.status.success() {
            return Ok(Vec::new());
        }
        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for (program, args) in [
            ("wl-paste", &["--type", "text/uri-list"][..]),
            (
                "xclip",
                &["-selection", "clipboard", "-t", "text/uri-list", "-o"][..],
            ),
        ] {
            if let Ok(output) = Command::new(program).args(args).output() {
                if output.status.success() {
                    return Ok(parse_file_uri_list(&String::from_utf8_lossy(
                        &output.stdout,
                    )));
                }
            }
        }
        Ok(Vec::new())
    }
}

pub fn write_file_path(path: &Path) -> Result<(), String> {
    let path_str = path.to_string_lossy().to_string();

    #[cfg(target_os = "macos")]
    {
        let script = r#"
ObjC.import('AppKit');
ObjC.import('Foundation');
function run(argv) {
  var pb = $.NSPasteboard.generalPasteboard;
  pb.clearContents;
  var url = $.NSURL.fileURLWithPath(argv[0]);
  pb.writeObjects($.NSArray.arrayWithObject(url));
  return 'ok';
}
"#;
        let output = Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", script, &path_str])
            .output()
            .map_err(|error| format!("write clipboard file: {error}"))?;
        if !output.status.success() {
            return Err(format!(
                "write clipboard file failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        let escaped = path_str.replace('\'', "''");
        let script = format!("Set-Clipboard -Path '{escaped}'");
        let output = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .output()
            .map_err(|error| format!("write clipboard file: {error}"))?;
        if !output.status.success() {
            return Err("write clipboard file failed".to_string());
        }
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let uri = format!("file://{path_str}\r\n");
        for (program, args) in [
            ("wl-copy", &["--type", "text/uri-list"][..]),
            (
                "xclip",
                &["-selection", "clipboard", "-t", "text/uri-list"][..],
            ),
        ] {
            if pipe_to_command(program, args, uri.as_bytes(), &[]).is_ok() {
                return Ok(());
            }
        }
        Err("no Linux clipboard file writer available".to_string())
    }
}

fn pipe_to_command(
    program: &str,
    args: &[&str],
    input: &[u8],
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
            .write_all(input)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_png_dimensions_from_ihdr() {
        let mut hdr = Vec::from(PNG_SIGNATURE);
        hdr.extend_from_slice(&13u32.to_be_bytes());
        hdr.extend_from_slice(b"IHDR");
        hdr.extend_from_slice(&1280u32.to_be_bytes());
        hdr.extend_from_slice(&720u32.to_be_bytes());
        hdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        assert_eq!(parse_png_dimensions(&hdr), Some((1280, 720)));
        assert_eq!(parse_png_dimensions(b"not a png"), None);
    }

    #[test]
    fn extracts_only_link_html() {
        assert_eq!(
            extract_link_html("  <a href=\"https://orca.sh\">Orca</a>  "),
            "<a href=\"https://orca.sh\">Orca</a>"
        );
        assert_eq!(extract_link_html("<span>plain</span>"), "");
        assert_eq!(extract_link_html("   "), "");
    }

    #[test]
    fn parses_file_uri_lists_and_windows_drives() {
        let input = "# comment\nfile:///Users/a/hello%20world.md\nfile://localhost/tmp/x.txt\nfile:///C:/work/test.ts\nhttp://ignored.com\n";
        assert_eq!(
            parse_file_uri_list(input),
            vec!["/Users/a/hello world.md", "/tmp/x.txt", "C:/work/test.ts",]
        );
    }
}
