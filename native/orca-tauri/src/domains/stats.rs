use super::api::{to_host_value, Ctx, Routes};
use crate::storage;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatsSummary {
    #[serde(default)]
    total_agents_spawned: u64,
    // Why: the JSON on disk has always used `PRs`, while serde's camelCase is `Prs`.
    #[serde(default, rename = "totalPRsCreated")]
    total_prs_created: u64,
    #[serde(default)]
    total_agent_time_ms: u64,
    #[serde(default)]
    first_event_at: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatsFile {
    #[serde(default)]
    aggregates: Option<StatsSummary>,
}

fn empty_stats_summary() -> StatsSummary {
    StatsSummary {
        total_agents_spawned: 0,
        total_prs_created: 0,
        total_agent_time_ms: 0,
        first_event_at: None,
    }
}

fn stats_file_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(storage::user_data_dir(app)?.join("orca-stats.json"))
}

fn stats_get_summary(ctx: &Ctx<'_>, _params: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    let path = stats_file_path(ctx.app)?;
    let contents = match std::fs::read_to_string(&path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return to_host_value(empty_stats_summary());
        }
        Err(error) => return Err(format!("read stats {}: {error}", path.display())),
    };
    let file: StatsFile = serde_json::from_str(&contents)
        .map_err(|error| format!("parse stats {}: {error}", path.display()))?;
    to_host_value(file.aggregates.unwrap_or_else(empty_stats_summary))
}

pub const ROUTES: Routes = &[("stats.getSummary", stats_get_summary)];
