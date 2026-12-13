//! Daemon command line, ported from `src/main/daemon/launch/daemon-command-arguments.ts`.
//! Flags are positional pairs, and the PID record path and launch nonce must arrive together.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonArgs {
    pub socket_path: String,
    pub token_path: String,
    pub pid_path: Option<String>,
    pub launch_nonce: Option<String>,
    pub entry_path: Option<String>,
    pub app_version: Option<String>,
    pub spawner_exec_path: Option<String>,
    pub log_file_path: Option<String>,
    pub journal_path: Option<String>,
}

pub fn parse_args(argv: &[String]) -> Result<DaemonArgs, String> {
    let mut socket_path = String::new();
    let mut token_path = String::new();
    let mut pid_path = String::new();
    let mut launch_nonce = String::new();
    let mut entry_path = String::new();
    let mut app_version = String::new();
    let mut spawner_exec_path = String::new();
    let mut log_file_path = String::new();
    let mut journal_path = String::new();

    let mut index = 0;
    while index < argv.len() {
        let flag = argv[index].as_str();
        let value = argv.get(index + 1).cloned();
        match (flag, value) {
            ("--socket", Some(v)) => socket_path = v,
            ("--token", Some(v)) => token_path = v,
            ("--log-file", Some(v)) => log_file_path = v,
            ("--journal", Some(v)) => journal_path = v,
            ("--pid-record", Some(v)) => pid_path = v,
            ("--launch-nonce", Some(v)) => launch_nonce = v,
            ("--entry-path", Some(v)) => entry_path = v,
            ("--app-version", Some(v)) => app_version = v,
            ("--spawner-exec-path", Some(v)) => spawner_exec_path = v,
            (_, _) => {
                index += 1;
                continue;
            }
        }
        index += 2;
    }

    if socket_path.is_empty() || token_path.is_empty() {
        return Err(
            "Usage: daemon-entry --socket <path> --token <path> [--log-file <path>]".to_string(),
        );
    }
    if pid_path.is_empty() != launch_nonce.is_empty() {
        return Err(
            "Daemon PID record path and launch nonce must be provided together".to_string(),
        );
    }

    Ok(DaemonArgs {
        socket_path,
        token_path,
        pid_path: (!pid_path.is_empty()).then_some(pid_path),
        launch_nonce: (!launch_nonce.is_empty()).then_some(launch_nonce),
        entry_path: (!entry_path.is_empty()).then_some(entry_path),
        app_version: (!app_version.is_empty()).then_some(app_version),
        spawner_exec_path: (!spawner_exec_path.is_empty()).then_some(spawner_exec_path),
        log_file_path: (!log_file_path.is_empty()).then_some(log_file_path),
        journal_path: (!journal_path.is_empty()).then_some(journal_path),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| item.to_string()).collect()
    }

    #[test]
    fn parses_paired_flags_and_requires_socket_and_token() {
        let parsed = parse_args(&argv(&[
            "--socket",
            "/tmp/daemon.sock",
            "--token",
            "/tmp/daemon.token",
            "--pid-record",
            "/tmp/daemon.pid",
            "--launch-nonce",
            "abc",
            "--app-version",
            "1.0.0",
        ]))
        .unwrap();
        assert_eq!(parsed.socket_path, "/tmp/daemon.sock");
        assert_eq!(parsed.token_path, "/tmp/daemon.token");
        assert_eq!(parsed.pid_path.as_deref(), Some("/tmp/daemon.pid"));
        assert_eq!(parsed.launch_nonce.as_deref(), Some("abc"));
        assert_eq!(parsed.app_version.as_deref(), Some("1.0.0"));
        assert!(parse_args(&argv(&["--socket", "/tmp/x.sock"])).is_err());
    }

    #[test]
    fn pid_record_and_nonce_must_arrive_together() {
        let missing_nonce = parse_args(&argv(&[
            "--socket",
            "/tmp/x.sock",
            "--token",
            "/tmp/x.token",
            "--pid-record",
            "/tmp/x.pid",
        ]));
        assert!(missing_nonce.is_err());
        let missing_record = parse_args(&argv(&[
            "--socket",
            "/tmp/x.sock",
            "--token",
            "/tmp/x.token",
            "--launch-nonce",
            "abc",
        ]));
        assert!(missing_record.is_err());
    }

    #[test]
    fn ignores_unknown_flags_like_the_electron_parser() {
        let parsed = parse_args(&argv(&[
            "--socket",
            "/tmp/x.sock",
            "--token",
            "/tmp/x.token",
            "--fresh-daemon-scope",
            "--login-session-watch",
        ]))
        .unwrap();
        assert_eq!(parsed.socket_path, "/tmp/x.sock");
    }
}
