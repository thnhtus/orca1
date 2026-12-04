//! Structured host errors. Handlers keep returning `Result<_, String>`; this module classifies at
//! the single `host_call` boundary so the renderer can branch on a code instead of matching prose.

use serde::Serialize;

/// Wire shape rejected to the renderer. `code` is stable; `message` keeps the original text so an
/// unmigrated caller that only logs or displays an error still reads the same thing.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HostError {
    pub code: &'static str,
    pub message: String,
    pub retryable: bool,
}

pub const NOT_FOUND: &str = "not_found";
pub const INVALID_INPUT: &str = "invalid_input";
pub const PERMISSION_DENIED: &str = "permission_denied";
pub const TIMEOUT: &str = "timeout";
pub const CANCELLED: &str = "cancelled";
pub const NOT_IMPLEMENTED: &str = "not_implemented";
pub const TRANSPORT: &str = "transport";
pub const UNKNOWN: &str = "unknown";

pub fn new(code: &'static str, message: impl Into<String>) -> HostError {
    HostError {
        code,
        message: message.into(),
        retryable: is_retryable(code),
    }
}

fn is_retryable(code: &str) -> bool {
    matches!(code, TIMEOUT | TRANSPORT)
}

fn lowered(message: &str) -> String {
    message.to_ascii_lowercase()
}

fn has_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| haystack.contains(needle))
}

/// Classify by the vocabulary handlers already use (`requires`, `unknown`, `not found`, transport
/// wording from `daemon_client`). Order matters: a missing thing beats a generic invalid input.
pub fn classify(message: &str) -> HostError {
    let text = lowered(message);
    let code = if has_any(
        &text,
        &["is not implemented", "not migrated", "host method not"],
    ) {
        NOT_IMPLEMENTED
    } else if has_any(&text, &["cancelled", "canceled", "aborted"]) {
        CANCELLED
    } else if has_any(&text, &["timed out", "timeout", "deadline exceeded"]) {
        TIMEOUT
    } else if has_any(
        &text,
        &[
            "daemon closed connection",
            "write daemon request",
            "read daemon response",
            "connection refused",
            "connection reset",
            "broken pipe",
            "no such file or directory (os error 2) transport",
        ],
    ) {
        TRANSPORT
    } else if has_any(
        &text,
        &[
            "permission denied",
            "operation not permitted",
            "is not allowed",
            "unauthorized",
            "forbidden",
            "traversal",
        ],
    ) {
        PERMISSION_DENIED
    } else if has_any(
        &text,
        &[
            "not found",
            "no such file",
            "no such session",
            "missing ",
            "does not exist",
            "unknown ",
        ],
    ) {
        NOT_FOUND
    } else if has_any(
        &text,
        &[
            "requires ",
            "invalid ",
            "must be ",
            "expected ",
            "cannot be empty",
            "unsupported ",
        ],
    ) {
        INVALID_INPUT
    } else {
        UNKNOWN
    };
    new(code, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_handler_vocabulary_and_marks_only_transient_codes_retryable() {
        assert_eq!(
            classify("pty.spawn requires positive cols").code,
            INVALID_INPUT
        );
        assert_eq!(
            classify("Unknown runtime environment 'web-1'").code,
            NOT_FOUND
        );
        assert_eq!(
            classify("write daemon request: broken pipe").code,
            TRANSPORT
        );
        assert!(classify("read daemon response: timed out").retryable);
        assert_eq!(
            classify("Invalid pluginKey traversal: ../x").code,
            PERMISSION_DENIED
        );
        assert_eq!(
            classify("window.api.fs.watch is not implemented on the Tauri host yet").code,
            NOT_IMPLEMENTED
        );
        let plain = classify("something odd happened");
        assert_eq!(plain.code, UNKNOWN);
        assert!(!plain.retryable);
        assert_eq!(plain.message, "something odd happened");
    }

    #[test]
    fn not_found_wins_over_invalid_input_wording() {
        // Handlers often say "missing profile state domain '<d>' in <path>" — still a not-found.
        assert_eq!(
            classify("missing profile state domain 'settings' in /x").code,
            NOT_FOUND
        );
    }
}
