use super::api::{to_host_value, Ctx, Routes};
use crate::{os_dialogs, storage};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) fn sanitize_pdf_title(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .take(100)
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "export".to_string()
    } else {
        trimmed.to_string()
    }
}

fn find_pdf_browser_binary() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    let candidates = [
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Brave Browser.app/Contents/MacOS/Brave Browser",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
    ];
    #[cfg(all(unix, not(target_os = "macos")))]
    let candidates = [
        "google-chrome",
        "chromium",
        "chromium-browser",
        "microsoft-edge",
    ];
    #[cfg(windows)]
    let candidates = [
        r"C:\Program Files\Google\Chrome\Application\chrome.exe",
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
    ];

    for cand in candidates {
        let p = Path::new(cand);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
        if !cand.contains('/') && !cand.contains('\\') {
            if let Some(path_var) = std::env::var_os("PATH") {
                for dir in std::env::split_paths(&path_var) {
                    let full = dir.join(cand);
                    if full.is_file() {
                        return Some(full);
                    }
                }
            }
        }
    }
    None
}

fn export_html_to_pdf(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let Some(params) = params else {
        return Ok(json!({ "success": false, "error": "No content to export." }));
    };
    let html = params.get("html").and_then(Value::as_str).unwrap_or("");
    if html.trim().is_empty() {
        return Ok(json!({ "success": false, "error": "Document has no exportable content." }));
    }
    let title = params.get("title").and_then(Value::as_str).unwrap_or("export");
    let default_name = format!("{}.pdf", sanitize_pdf_title(title));

    let Some(dest_path) = os_dialogs::save_file("Export PDF", None, Some(&default_name))? else {
        return Ok(json!({ "success": false, "cancelled": true }));
    };

    let Some(browser) = find_pdf_browser_binary() else {
        return Ok(json!({
            "success": false,
            "error": "PDF export requires Google Chrome, Chromium, or Microsoft Edge installed."
        }));
    };

    let nonce = storage::random_uuid_v4().unwrap_or_else(|_| storage::now_millis().to_string());
    let temp_html = std::env::temp_dir().join(format!("orca-export-{nonce}.html"));
    std::fs::write(&temp_html, html.as_bytes())
        .map_err(|e| format!("write temp export html: {e}"))?;

    let file_url = format!("file://{}", temp_html.to_string_lossy());
    let status = Command::new(&browser)
        .args([
            "--headless",
            "--disable-gpu",
            "--no-pdf-header-footer",
            &format!("--print-to-pdf={dest_path}"),
            &file_url,
        ])
        .status();
    let _ = std::fs::remove_file(&temp_html);

    match status {
        Ok(s) if s.success() && Path::new(&dest_path).is_file() => to_host_value(json!({
            "success": true,
            "filePath": dest_path,
        })),
        _ => to_host_value(json!({
            "success": false,
            "error": "Failed to render PDF output.",
        })),
    }
}

pub const ROUTES: Routes = &[("export.htmlToPdf", export_html_to_pdf)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_export_filenames() {
        assert_eq!(sanitize_pdf_title("a/b:c*d?e"), "a_b_c_d_e");
        assert_eq!(sanitize_pdf_title("   "), "export");
    }
}
