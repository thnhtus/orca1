use super::api::{Ctx, Routes};
use serde_json::{json, Value};

fn wsl_drive_project_preview(_ctx: &Ctx<'_>, params: Option<Value>) -> Result<Value, String> {
    let project_id = params
        .as_ref()
        .and_then(|v| v.get("projectId"))
        .and_then(Value::as_str)
        .unwrap_or("");
    Ok(json!({
        "projectId": project_id,
        "distro": null,
        "repos": [],
        "blockers": [{ "kind": "not-wsl-runtime" }],
    }))
}

fn wsl_drive_project_convert(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({
        "ok": false,
        "blockers": [{ "kind": "not-wsl-runtime" }],
    }))
}

pub const ROUTES: Routes = &[
    ("wslDriveProject.preview", wsl_drive_project_preview),
    ("wslDriveProject.convert", wsl_drive_project_convert),
];
