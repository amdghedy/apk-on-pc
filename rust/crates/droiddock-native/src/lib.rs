//! The backend that will one day run apps without a bundled emulator.
//!
//! It exists from the first commit on purpose. Every method returns
//! [`EngineError::Unsupported`] with a sentence a person can read, which means the window can be
//! pointed at it, the seam is exercised in tests, and nothing in the app can quietly assume a
//! bundled emulator is there. When the runtime grows up, this file stops being a stub and the
//! rest of the product does not change.

use droiddock_core::engine::{
    BootReport, Capabilities, Engine, EngineError, EngineKind, EngineReport, GuestState,
    GuestStatus, InstallReport, ItemState, PreflightItem, StreamPlan,
};
use droiddock_core::{EnginePaths, Message};
use std::path::Path;

pub struct NativeEngine {
    paths: EnginePaths,
}

impl NativeEngine {
    pub fn new(paths: EnginePaths) -> Self {
        Self { paths }
    }

    fn not_yet(what: &str) -> EngineError {
        EngineError::Unsupported { what: what.to_string() }
    }
}

impl Engine for NativeEngine {
    fn kind(&self) -> EngineKind {
        EngineKind::Native
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::NONE
    }

    fn probe(&self) -> EngineReport {
        EngineReport {
            kind: EngineKind::Native,
            installed: true,
            version: env!("CARGO_PKG_VERSION").to_string(),
            items: vec![PreflightItem {
                id: "native".to_string(),
                label: "Native backend".to_string(),
                state: ItemState::Warn,
                detail: "This backend is a stub: it compiles, it answers, and it cannot run an app yet.".to_string(),
                fix: "Use the bundled emulator backend until the native runtime exists.".to_string(),
            }],
        }
    }

    fn status(&self) -> GuestStatus {
        GuestStatus {
            state: GuestState::NotRunning,
            detail: Message::new("The native backend has no guest to report on yet."),
        }
    }

    fn boot(&self) -> Result<BootReport, EngineError> {
        Err(Self::not_yet("Starting a guest"))
    }

    fn stop(&self) -> Result<(), EngineError> {
        Ok(())
    }

    fn install_apk(&self, _apk: &Path) -> Result<InstallReport, EngineError> {
        Err(Self::not_yet("Installing an app"))
    }

    fn open_app(&self, _package: &str, _activity: &str) -> Result<(), EngineError> {
        Err(Self::not_yet("Opening an app"))
    }

    fn install(&self, _progress: &mut dyn FnMut(u64, u64)) -> Result<InstallReport, EngineError> {
        // Nothing to download: this backend is code, not a folder of someone else's binaries.
        Ok(InstallReport { detail: Message::new("The native engine needs nothing downloaded.") })
    }

    fn app_stream_plan(&self) -> Result<StreamPlan, EngineError> {
        Err(EngineError::unsupported("Streaming one app's window"))
    }

    fn paths(&self) -> &EnginePaths {
        &self.paths
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> NativeEngine {
        NativeEngine::new(EnginePaths::new("/tmp/native", "/tmp/native/images"))
    }

    #[test]
    fn every_action_says_it_is_not_available_yet() {
        let engine = engine();
        assert!(engine.boot().unwrap_err().sentence().contains("not available in this build yet"));
        assert!(engine.install_apk(Path::new("/tmp/x.apk")).unwrap_err().sentence().contains("not available"));
        assert!(engine.open_app("org.example", "org.example.Main").unwrap_err().sentence().contains("not available"));
    }

    #[test]
    fn it_reports_itself_honestly() {
        let report = engine().probe();
        assert_eq!(report.kind, EngineKind::Native);
        assert_eq!(report.items[0].state, ItemState::Warn);
        assert!(report.items[0].detail.contains("stub"));
    }

    #[test]
    fn it_claims_no_capabilities() {
        assert_eq!(engine().capabilities(), Capabilities::NONE);
    }
}
