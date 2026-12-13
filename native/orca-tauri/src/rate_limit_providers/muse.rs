//! Muse Code usage. `muse usage --json` (1.4.13+) reports the subscription allowance without a
//! model turn, so the host shells out to the CLI instead of guessing an endpoint.

use super::{base, finite_number, with_metadata, with_window, Window};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const USAGE_ARGS: [&str; 2] = ["usage", "--json"];
const HELP_ARGS: [&str; 1] = ["--help"];
const USAGE_TIMEOUT: Duration = Duration::from_secs(6);
const HELP_TIMEOUT: Duration = Duration::from_secs(2);
const SESSION_WINDOW_MINUTES: i64 = 300;
const WEEKLY_WINDOW_MINUTES: i64 = 10_080;
/// Must match the launcher's `.muse-version` shape, e.g. `1.4.14-R7309.1`.
const MIN_USAGE_VERSION: [u32; 3] = [1, 4, 13];

struct RunOutput {
    status_ok: bool,
    stdout: String,
    stderr: String,
    timed_out: bool,
}

fn resolve_program(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var)
        .map(|dir| dir.join(binary))
        .find(|candidate| is_executable(candidate))
}

fn is_executable(file: &Path) -> bool {
    #[cfg(windows)]
    {
        return file.is_file();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(file)
            .map(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
}

/// Runs with a hard deadline so a hung launcher cannot stall the usage queue.
fn run_cli(program: &Path, args: &[&str], envs: &[(&str, &str)], timeout: Duration) -> RunOutput {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in envs {
        command.env(key, value);
    }
    let Ok(mut child) = command.spawn() else {
        return RunOutput {
            status_ok: false,
            stdout: String::new(),
            stderr: String::new(),
            timed_out: false,
        };
    };
    let stdout = child.stdout.take().map(drain_async);
    let stderr = child.stderr.take().map(drain_async);
    let deadline = Instant::now() + timeout;
    let mut timed_out = false;
    let status_ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                timed_out = true;
                break false;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(_) => {
                let _ = child.kill();
                break false;
            }
        }
    };
    // A killed child still has to be reaped before its pipes close.
    let _ = child.wait();
    RunOutput {
        status_ok,
        stdout: stdout
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default(),
        stderr: stderr
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default(),
        timed_out,
    }
}

fn drain_async<R: Read + Send + 'static>(mut pipe: R) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = pipe.read_to_end(&mut buffer);
        String::from_utf8_lossy(&buffer).to_string()
    })
}

/// Parsed `.muse-version`, plus whether that build has the `usage` subcommand.
fn parse_version(raw: &str) -> Option<(String, [u32; 3])> {
    let trimmed = raw.trim();
    let (head, _) = trimmed.split_once("-R")?;
    let mut parts = head.split('.');
    let major: u32 = parts.next()?.parse().ok()?;
    let minor: u32 = parts.next()?.parse().ok()?;
    let patch: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    // The suffix after `-R` is digits with an optional single `.digits`.
    let suffix = &trimmed[head.len() + 2..];
    let (build, tail) = match suffix.split_once('.') {
        Some((build, tail)) => (build, Some(tail)),
        None => (suffix, None),
    };
    if build.is_empty()
        || !build.bytes().all(|b| b.is_ascii_digit())
        || tail.is_some_and(|tail| tail.is_empty() || !tail.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    Some((trimmed.to_string(), [major, minor, patch]))
}

fn supports_usage(version: [u32; 3]) -> bool {
    for (index, minimum) in MIN_USAGE_VERSION.iter().enumerate() {
        if version[index] != *minimum {
            return version[index] > *minimum;
        }
    }
    true
}

enum Install {
    Versioned { program: PathBuf, version: String },
    Unversioned { program: PathBuf, launcher: PathBuf },
}

/// The launcher resolves its own symlinks to find the active build; do the same.
fn resolve_install(program: &Path) -> Install {
    let launcher = std::fs::canonicalize(program).unwrap_or_else(|_| program.to_path_buf());
    let dir = launcher.parent().unwrap_or(Path::new("."));
    let version = std::fs::read_to_string(dir.join(".muse-version"))
        .ok()
        .and_then(|raw| parse_version(&raw));
    let Some((version, parts)) = version else {
        return Install::Unversioned {
            program: program.to_path_buf(),
            launcher,
        };
    };
    let binary = dir.join(format!("muse-bin-{version}"));
    // Running the build directly skips the launcher's update, sign-in and install paths.
    let program = if is_executable(&binary) {
        binary
    } else {
        program.to_path_buf()
    };
    let _ = parts;
    Install::Versioned { program, version }
}

fn help_lists_usage(help: &str) -> bool {
    let Some(commands) = help.split("Commands:").nth(1) else {
        return false;
    };
    commands.lines().any(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with("usage") && trimmed["usage".len()..].starts_with(char::is_whitespace)
    })
}

fn shows_signed_out(output: &str) -> bool {
    let lower = output.to_ascii_lowercase();
    // `not logged in` / `not signed in` from Muse 1.4.14.
    lower.contains("not logged in") || lower.contains("not signed in")
}

fn failure(status: &str, failure_kind: &str, error: &str) -> serde_json::Map<String, Value> {
    let mut map = base("muse", status, Some(error.to_string()));
    with_metadata(
        &mut map,
        json!({ "source": "cli", "attemptedSources": ["cli"], "failureKind": failure_kind }),
    );
    map
}

fn missing_allowance_reason(reason: Option<&str>) -> (&'static str, &'static str) {
    match reason {
        Some("api_key") => (
            "no-subscription",
            "Muse usage is unavailable. Muse is signed in with an API key, not a subscription.",
        ),
        Some("no_allowance") => (
            "no-subscription",
            "Muse usage is unavailable. This account has no Muse subscription allowance.",
        ),
        _ => (
            "usage-unavailable",
            "Muse usage is unavailable. Muse did not report a subscription allowance.",
        ),
    }
}

fn parse_window(raw: Option<&Value>, window_minutes: i64) -> Result<Option<Window>, ()> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    if raw.is_null() {
        return Ok(None);
    }
    let Some(used) = raw.get("usedPercent").and_then(finite_number) else {
        return Err(());
    };
    if used < 0.0 {
        return Err(());
    }
    let resets_at = match raw.get("resetsAtMs") {
        None | Some(Value::Null) => None,
        Some(value) => match finite_number(value) {
            Some(ms) if ms > 0.0 => Some(ms as i64),
            _ => return Err(()),
        },
    };
    // Muse reports over-quota usage above 100; meters share the 0-100 contract.
    Ok(Some(Window::new(
        used.min(100.0),
        window_minutes,
        resets_at,
    )))
}

enum Reading {
    Ok(Value),
    NoAllowance(&'static str, &'static str),
    Unrecognized,
}

/// Parses `muse usage --json` (schemaVersion 1); anything else is unrecognized.
fn parse_usage_stdout(stdout: &str) -> Reading {
    let Ok(payload) = serde_json::from_str::<Value>(stdout.trim()) else {
        return Reading::Unrecognized;
    };
    if payload.get("schemaVersion").and_then(Value::as_u64) != Some(1) {
        return Reading::Unrecognized;
    }
    if payload.get("allowance").is_none() {
        return Reading::Unrecognized;
    }
    let allowance = &payload["allowance"];
    if allowance.is_null() {
        let (kind, message) =
            missing_allowance_reason(payload.get("reason").and_then(Value::as_str));
        return Reading::NoAllowance(kind, message);
    }
    if !allowance.is_object() {
        return Reading::Unrecognized;
    }
    let session = parse_window(allowance.get("window"), SESSION_WINDOW_MINUTES);
    let weekly = parse_window(allowance.get("weekly"), WEEKLY_WINDOW_MINUTES);
    let (Ok(session), Ok(weekly)) = (session, weekly) else {
        return Reading::Unrecognized;
    };
    if session.is_none() && weekly.is_none() {
        let (kind, message) =
            missing_allowance_reason(payload.get("reason").and_then(Value::as_str));
        return Reading::NoAllowance(kind, message);
    }
    let mut map = base("muse", "ok", None);
    with_window(&mut map, "session", &session);
    with_window(&mut map, "weekly", &weekly);
    if let Some(tier) = allowance
        .get("tier")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|tier| !tier.is_empty())
    {
        map.insert("planType".into(), json!(tier));
    }
    with_metadata(
        &mut map,
        json!({ "source": "cli", "attemptedSources": ["cli"] }),
    );
    Reading::Ok(Value::Object(map))
}

pub fn fetch() -> serde_json::Map<String, Value> {
    let Some(program) = resolve_program("muse") else {
        return failure(
            "unavailable",
            "cli-unavailable",
            "Muse usage is unavailable. The Muse CLI (`muse`) was not found on this machine.",
        );
    };
    let install = resolve_install(&program);
    // The launcher must not self-update or start a device sign-in from a background poll.
    let envs: [(&str, &str); 3] = [
        ("MUSE_NO_AUTO_UPDATE", "1"),
        ("MUSE_LOGIN", "0"),
        ("MUSE_LAUNCHER_INSTALL", "0"),
    ];
    let needs_update = || {
        failure(
            "unavailable",
            "usage-unavailable",
            "Muse usage needs a newer Muse CLI with the `muse usage` command. Update Muse to show quota.",
        )
    };
    let (program, version) = match install {
        Install::Versioned { program, version } => {
            let Some((_, parts)) = parse_version(&version) else {
                return needs_update();
            };
            if !supports_usage(parts) {
                return needs_update();
            }
            (program, Some(version))
        }
        Install::Unversioned { program, launcher } => {
            let _ = launcher;
            // Older builds treat an unknown subcommand as a prompt, so confirm via --help first.
            let help = run_cli(&program, &HELP_ARGS, &envs, HELP_TIMEOUT);
            if help.timed_out || !help.status_ok {
                return failure(
                    "error",
                    "usage-unavailable",
                    "Muse usage is unavailable. The Muse CLI did not answer `muse --help`.",
                );
            }
            if !help_lists_usage(&help.stdout) {
                return needs_update();
            }
            (program, None)
        }
    };

    let result = run_cli(&program, &USAGE_ARGS, &envs, USAGE_TIMEOUT);
    if let Some(expected) = &version {
        // A Muse update swapped the active build mid-call; don't trust that reading.
        let current = resolve_install(&program);
        let swapped = match current {
            Install::Versioned { version, .. } => &version != expected,
            Install::Unversioned { .. } => true,
        };
        if swapped {
            return failure(
                "error",
                "usage-unavailable",
                "Muse usage is unavailable. Muse updated during the refresh.",
            );
        }
    }
    if result.timed_out {
        return failure(
            "error",
            "usage-unavailable",
            "Muse usage is unavailable. The Muse CLI did not answer in time.",
        );
    }
    if !result.status_ok {
        return if shows_signed_out(&format!("{}\n{}", result.stdout, result.stderr)) {
            failure(
                "unavailable",
                "missing-credentials",
                "Muse usage is unavailable. Sign in with `muse login`, then refresh usage.",
            )
        } else {
            failure(
                "error",
                "server",
                "Muse usage is unavailable. The Muse allowance request failed.",
            )
        };
    }
    match parse_usage_stdout(&result.stdout) {
        Reading::Ok(limits) => match limits {
            Value::Object(map) => map,
            _ => failure(
                "error",
                "parse",
                "Muse usage is unavailable. The Muse CLI returned an unrecognized usage response.",
            ),
        },
        Reading::NoAllowance(kind, message) => failure("unavailable", kind, message),
        Reading::Unrecognized => failure(
            "error",
            "parse",
            "Muse usage is unavailable. The Muse CLI returned an unrecognized usage response.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_versioned_launcher_files() {
        let (version, parts) = parse_version("1.4.14-R7309.1").unwrap();
        assert_eq!(version, "1.4.14-R7309.1");
        assert!(supports_usage(parts));
        let (_, old) = parse_version("1.4.12-R7000").unwrap();
        assert!(!supports_usage(old));
        let (_, newer) = parse_version("1.5.0-R1").unwrap();
        assert!(supports_usage(newer));
        assert!(parse_version("1.4.14").is_none());
        assert!(parse_version("nope").is_none());
    }

    #[test]
    fn reads_allowance_windows_and_tier() {
        let reading = parse_usage_stdout(
            r#"{"schemaVersion":1,"allowance":{"tier":"pro","window":{"usedPercent":42.5,"resetsAtMs":1796378400000},"weekly":{"usedPercent":140}}}"#,
        );
        let Reading::Ok(limits) = reading else {
            panic!("expected an ok reading");
        };
        assert_eq!(limits["provider"], json!("muse"));
        assert_eq!(limits["planType"], json!("pro"));
        assert_eq!(limits["session"]["usedPercent"], json!(43.0));
        assert_eq!(limits["weekly"]["usedPercent"], json!(100.0));
        assert_eq!(limits["session"]["resetsAt"], json!(1_796_378_400_000i64));
    }

    #[test]
    fn reports_missing_allowance_reasons() {
        let reading =
            parse_usage_stdout(r#"{"schemaVersion":1,"allowance":null,"reason":"api_key"}"#);
        match reading {
            Reading::NoAllowance(kind, _) => assert_eq!(kind, "no-subscription"),
            _ => panic!("expected a missing allowance"),
        }
        let no_windows = parse_usage_stdout(
            r#"{"schemaVersion":1,"allowance":{"window":null,"weekly":null},"reason":"no_allowance"}"#,
        );
        match no_windows {
            Reading::NoAllowance(kind, _) => assert_eq!(kind, "no-subscription"),
            _ => panic!("expected a missing allowance"),
        }
        assert!(matches!(
            parse_usage_stdout(r#"{"schemaVersion":2,"allowance":{}}"#),
            Reading::Unrecognized
        ));
    }

    #[test]
    fn detects_usage_in_help_output() {
        assert!(help_lists_usage(
            "Usage: muse [options]\n\nCommands:\n  usage      Show subscription usage\n  login      Sign in\n"
        ));
        assert!(!help_lists_usage(
            "Usage: muse [options]\n\nCommands:\n  login      Sign in\n"
        ));
        assert!(!help_lists_usage("no commands here"));
        assert!(shows_signed_out(
            "error: not logged in: run `muse login` first"
        ));
    }
}
