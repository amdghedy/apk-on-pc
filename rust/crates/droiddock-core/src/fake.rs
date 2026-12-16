//! An engine that answers from a script. It exists so the window and the tests can be written
//! against the trait without a guest, and so a test can prove the app never needs QEMU.

use crate::engine::{
    BootReport, Capabilities, Engine, EngineError, EngineKind, EngineReport, GuestState,
    GuestStatus, InstallReport, ItemState, PreflightItem, StreamPlan,
};
use crate::{EnginePaths, Message};
use std::path::Path;

pub struct FakeEngine {
    paths: EnginePaths,
    running: std::cell::Cell<bool>,
    fail_boot: bool,
}

impl FakeEngine {
    pub fn new(paths: EnginePaths) -> Self {
        Self { paths, running: std::cell::Cell::new(false), fail_boot: false }
    }

    pub fn that_cannot_boot(paths: EnginePaths) -> Self {
        Self { paths, running: std::cell::Cell::new(false), fail_boot: true }
    }
}

impl Engine for FakeEngine {
    fn kind(&self) -> EngineKind {
        EngineKind::Qemu
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { boot: true, install: true, open_app: true, capture: false }
    }

    fn probe(&self) -> EngineReport {
        EngineReport {
            kind: EngineKind::Qemu,
            installed: true,
            version: "fake".to_string(),
            items: vec![PreflightItem {
                id: "fake".to_string(),
                label: "Test engine".to_string(),
                state: ItemState::Ok,
                detail: "always ready".to_string(),
                fix: String::new(),
            }],
        }
    }

    fn status(&self) -> GuestStatus {
        if self.running.get() {
            GuestStatus { state: GuestState::Running, detail: Message::new("The test guest is running.") }
        } else {
            GuestStatus::not_running()
        }
    }

    fn boot(&self) -> Result<BootReport, EngineError> {
        if self.fail_boot {
            return Err(EngineError::refused("The test engine was told to fail its boot."));
        }
        self.running.set(true);
        Ok(BootReport { detail: Message::new("The test guest started.") })
    }

    fn stop(&self) -> Result<(), EngineError> {
        self.running.set(false);
        Ok(())
    }

    fn install_apk(&self, apk: &Path) -> Result<InstallReport, EngineError> {
        if !self.running.get() {
            return Err(EngineError::refused("Android is not running, so nothing can be installed yet."));
        }
        if !apk.exists() {
            return Err(EngineError::refused(format!("The app file is gone: {}", apk.display())));
        }
        Ok(InstallReport { detail: Message::new("Installed in the test guest.") })
    }

    fn open_app(&self, package: &str, _activity: &str) -> Result<(), EngineError> {
        if !self.running.get() {
            return Err(EngineError::refused("Android is not running."));
        }
        if package.is_empty() {
            return Err(EngineError::refused("No package was given."));
        }
        Ok(())
    }

    fn install(&self, _progress: &mut dyn FnMut(u64, u64)) -> Result<InstallReport, EngineError> {
        Ok(InstallReport { detail: Message::new("The test engine is already in place.") })
    }

    fn app_stream_plan(&self) -> Result<StreamPlan, EngineError> {
        Err(EngineError::unsupported("Streaming one app's window"))
    }

    fn paths(&self) -> &EnginePaths {
        &self.paths
    }
}
