//! Platform-neutral PTY surface shared by the Unix and Windows backends.
//!
//! `pty` is the platform backend (openpty + fork on Unix, ConPTY on Windows). The session host
//! only talks to these traits, so it is the same code on both platforms.

#[derive(Debug, Clone, Default)]
pub struct PtySpec {
    pub cwd: Option<String>,
    pub command: Option<String>,
    pub shell_override: Option<String>,
}

/// One observed exit shape; `kind` is `exited` or `signaled`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitKind {
    pub kind: &'static str,
    pub value: i32,
}

/// A live PTY, split into the halves the host uses on different threads.
pub struct SpawnedPty {
    pub reader: Box<dyn PtyReader>,
    pub writer: Box<dyn PtyWriter>,
    pub pid: u32,
    pub shell: String,
}

pub trait PtyReader: Send {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize>;
}

pub trait PtyWriter: Send {
    fn write_all(&mut self, bytes: &[u8]) -> std::io::Result<()>;
    fn flush(&mut self) -> std::io::Result<()>;
    /// Applies a terminal size; this is what makes `$COLUMNS`, `stty size` and TUIs lay out right.
    fn resize(&self, cols: u32, rows: u32) -> Result<(), String>;
}

/// Bracketed paste keeps embedded newlines from submitting an unfinished quote into PS2.
pub fn build_startup_command_submission(command: &str, bracketed_paste_safe: bool) -> String {
    let body = command.trim_end_matches(['\n', '\r']);
    if bracketed_paste_safe && (body.contains('\n') || body.contains('\r')) {
        return format!("\x1b[200~{body}\x1b[201~\r");
    }
    let mut submitted = body.replace("\r\n", "\r").replace('\n', "\r");
    submitted.push('\r');
    submitted
}

pub fn is_bracketed_paste_safe_shell(shell: &str) -> bool {
    let name = shell
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(shell)
        .to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    name == "bash" || name == "zsh"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_line_commands_submit_with_cr() {
        assert_eq!(
            build_startup_command_submission("echo hi", false),
            "echo hi\r"
        );
        assert_eq!(
            build_startup_command_submission("echo hi\n", false),
            "echo hi\r"
        );
    }

    #[test]
    fn multiline_commands_paste_bracket_only_for_paste_safe_shells() {
        let command = "if true; then\n  echo hi\nfi";
        assert_eq!(
            build_startup_command_submission(command, true),
            "\x1b[200~if true; then\n  echo hi\nfi\x1b[201~\r"
        );
        assert_eq!(
            build_startup_command_submission(command, false),
            "if true; then\r  echo hi\rfi\r"
        );
    }

    #[test]
    fn only_bash_and_zsh_are_paste_safe() {
        assert!(is_bracketed_paste_safe_shell("/bin/zsh"));
        assert!(is_bracketed_paste_safe_shell(
            r"C:\Program Files\Git\bin\bash.exe"
        ));
        assert!(is_bracketed_paste_safe_shell("bash"));
        assert!(!is_bracketed_paste_safe_shell("fish"));
        assert!(!is_bracketed_paste_safe_shell("pwsh"));
    }
}
