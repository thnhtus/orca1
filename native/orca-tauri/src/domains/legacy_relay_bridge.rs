use super::api::{Ctx, Routes};
use serde_json::{json, Value};

fn legacy_relay_bridge_list_panes(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Array(Vec::new()))
}

fn legacy_relay_bridge_attach(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "status": "not-bridged" }))
}

fn legacy_relay_bridge_write(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn legacy_relay_bridge_resize(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn legacy_relay_bridge_detach(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(Value::Null)
}

fn legacy_relay_bridge_close(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    Ok(json!({ "status": "not-bridged" }))
}

fn legacy_relay_bridge_set_output_paused(
    _ctx: &Ctx<'_>,
    _params: Option<Value>,
) -> Result<Value, String> {
    Ok(Value::Null)
}

pub const ROUTES: Routes = &[
    ("legacyRelayBridge.listPanes", legacy_relay_bridge_list_panes),
    ("legacyRelayBridge.attach", legacy_relay_bridge_attach),
    ("legacyRelayBridge.write", legacy_relay_bridge_write),
    ("legacyRelayBridge.resize", legacy_relay_bridge_resize),
    ("legacyRelayBridge.detach", legacy_relay_bridge_detach),
    ("legacyRelayBridge.close", legacy_relay_bridge_close),
    (
        "legacyRelayBridge.setOutputPaused",
        legacy_relay_bridge_set_output_paused,
    ),
];
