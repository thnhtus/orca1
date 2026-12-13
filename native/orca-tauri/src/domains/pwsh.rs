use super::api::{Ctx, Routes};
use serde_json::Value;
use std::process::Command;

fn pwsh_is_available(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    let pwsh_ok = Command::new("pwsh")
        .arg("--version")
        .output()
        .is_ok_and(|out| out.status.success());
    if pwsh_ok {
        return Ok(Value::Bool(true));
    }
    #[cfg(target_os = "windows")]
    {
        let win_ps_ok = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", "$PSVersionTable.PSVersion.Major"])
            .output()
            .is_ok_and(|out| out.status.success());
        return Ok(Value::Bool(win_ps_ok));
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(Value::Bool(false))
    }
}

pub const ROUTES: Routes = &[("pwsh.isAvailable", pwsh_is_available)];
