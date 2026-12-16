//! Backend selection.
//!
//! This is the only crate that names a concrete engine, which is why the window can depend on
//! `droiddock-backends` and `droiddock-core` alone. `cargo tree -p droiddock-app` must not list
//! `droiddock-qemu`; a test in `tests/no_qemu_in_app.rs` checks that from the manifests.

use droiddock_core::engine::{Engine, EngineKind};
use droiddock_core::EnginePaths;
use droiddock_native::NativeEngine;
use droiddock_qemu::QemuEngine;

/// Environment variable that picks the backend. There is no picker in the window yet.
pub const CHOICE_ENV: &str = "DROIDDOCK_ENGINE";

/// Build the backend named by `kind`.
pub fn by_kind(kind: EngineKind, paths: EnginePaths) -> Box<dyn Engine> {
    match kind {
        EngineKind::Qemu => Box::new(QemuEngine::for_product(paths)),
        EngineKind::Native => Box::new(NativeEngine::new(paths)),
    }
}

/// The backend to use: whatever `DROIDDOCK_ENGINE` names, otherwise the bundled emulator.
pub fn chosen_kind() -> EngineKind {
    std::env::var(CHOICE_ENV)
        .ok()
        .and_then(|text| EngineKind::parse(&text))
        .unwrap_or(EngineKind::Qemu)
}

/// Build the backend the environment asks for.
pub fn chosen(paths: EnginePaths) -> Box<dyn Engine> {
    by_kind(chosen_kind(), paths)
}

/// Can an app be shown in its own Windows window on this machine?
///
/// Two things have to be true: the decoder has to be there, and the streaming path has to be
/// wired. Today only the first is answered, so this reports the sentence the window should show
/// rather than a silent downgrade.
pub fn per_app_window() -> Result<(), String> {
    if droiddock_mf::available() {
        Err("the decoder is present, but the per-app window is not wired up in this build yet".to_string())
    } else {
        Err(droiddock_mf::unavailable_reason())
    }
}

/// Every backend this build can offer, for a future picker.
pub fn available() -> Vec<EngineKind> {
    vec![EngineKind::Qemu, EngineKind::Native]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> EnginePaths {
        EnginePaths::new("/tmp/droiddock-backends", "/tmp/droiddock-backends/images")
    }

    #[test]
    fn either_backend_can_be_built_and_reports_itself() {
        assert_eq!(by_kind(EngineKind::Qemu, paths()).kind(), EngineKind::Qemu);
        assert_eq!(by_kind(EngineKind::Native, paths()).kind(), EngineKind::Native);
    }

    #[test]
    fn the_native_backend_answers_through_the_trait_and_refuses_to_boot() {
        let engine = by_kind(EngineKind::Native, paths());
        let report = engine.probe();
        assert_eq!(report.kind, EngineKind::Native);
        assert!(!engine.capabilities().boot);
        assert!(engine.boot().is_err());
    }

    #[test]
    fn both_backends_are_offered() {
        assert_eq!(available(), vec![EngineKind::Qemu, EngineKind::Native]);
    }
}
