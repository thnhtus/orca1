use super::api::{Ctx, Routes};
use crate::storage;

fn app_icon_remove_custom(
    ctx: &Ctx<'_>,
    _params: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let path = storage::user_data_dir(ctx.app)?
        .join("app-icon")
        .join("custom.png");
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(serde_json::Value::Null),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(serde_json::Value::Null),
        Err(error) => Err(format!("remove custom app icon {}: {error}", path.display())),
    }
}

pub const ROUTES: Routes = &[("appIcon.removeCustom", app_icon_remove_custom)];
