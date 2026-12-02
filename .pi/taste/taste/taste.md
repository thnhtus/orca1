# Taste — Command Code

## Communication
- Communicates in Vietnamese and expects replies in Vietnamese. Confidence: 0.8
- Terse approvals ("oke", "tiếp tục") — takes a plan as approved and expects immediate execution rather than further clarification questions. Confidence: 0.75

## Migration workflow (Electron → Tauri)
- Wants full coverage: when asked to migrate, migrate ALL remaining namespaces rather than a chosen subset ("làm toàn bộ namespace còn lại đi"). Confidence: 0.85
- Accepts bulk stub generation (script/generator emitting a stub Rust + TS proxy per un-migrated contract, throwing HostMethodNotMigratedError) before filling real logic. Confidence: 0.7
- One file per namespace on each side: `native/orca-tauri/src/domains/<ns>.rs` + `src/renderer/src/tauri-host/namespaces/<ns>.ts`. Confidence: 0.8
- Relies on per-file auto-registration / build.rs-generated dispatch mapping so parallel namespace work never touches a shared registry or mod.rs. Confidence: 0.85
- Only implement methods that have real call-sites; skip contract surface with no consumer. Confidence: 0.75
- Keep the migrated progress count (`N/99 namespace`) in `docs/tauri-migration/README.md` up to date alongside the contract doc. Confidence: 0.8
- Verify per slice with smoke/contract tests rather than one big batch validated at the end. Confidence: 0.7
