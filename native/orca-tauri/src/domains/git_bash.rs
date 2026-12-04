use super::api::{Ctx, Routes};
use serde_json::Value;

fn git_bash_is_available(_ctx: &Ctx<'_>, _params: Option<Value>) -> Result<Value, String> {
    #[cfg(target_os = "windows")]
    {
        let mut candidates = Vec::new();
        for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(base) = std::env::var_os(env_key) {
                candidates.push(
                    std::path::PathBuf::from(base)
                        .join("Git")
                        .join("bin")
                        .join("bash.exe"),
                );
            }
        }
        if let Some(local) = std::env::var_os("LocalAppData") {
            candidates.push(
                std::path::PathBuf::from(local)
                    .join("Programs")
                    .join("Git")
                    .join("bin")
                    .join("bash.exe"),
            );
        }
        Ok(Value::Bool(candidates.into_iter().any(|p| p.is_file())))
    }
    #[cfg(not(target_os = "windows"))]
    {
        Ok(Value::Bool(false))
    }
}

pub const ROUTES: Routes = &[("gitBash.isAvailable", git_bash_is_available)];
