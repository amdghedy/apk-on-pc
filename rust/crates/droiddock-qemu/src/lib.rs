//! The backend that drives a bundled emulator.
//!
//! This is the only crate in the workspace that knows an emulator binary exists, and even here
//! the knowledge is confined to a [`Runner`]: a program plus the arguments that put it in
//! "machine readable answer" mode. Everything else goes through `droiddock_core::Engine`.

use droiddock_core::engine::{
    BootReport, Capabilities, Engine, EngineError, EngineKind, EngineReport, GuestState,
    GuestStatus, InstallReport, ItemState, PreflightItem,
};
use droiddock_core::{EnginePaths, Message};
use std::path::{Path, PathBuf};
use std::process::Command;

/// How to reach the guest control program.
#[derive(Debug, Clone)]
pub struct Runner {
    pub program: String,
    pub args: Vec<String>,
}

impl Runner {
    /// The shipping configuration: Windows PowerShell running the engine script.
    pub fn powershell(script: &Path) -> Self {
        Self {
            program: "powershell.exe".to_string(),
            args: vec![
                "-NoProfile".to_string(),
                "-NonInteractive".to_string(),
                "-ExecutionPolicy".to_string(),
                "Bypass".to_string(),
                "-File".to_string(),
                script.display().to_string(),
            ],
        }
    }

    /// Anything that prints the same JSON. Used by the tests, which never need Windows.
    pub fn for_tests(program: impl Into<String>, args: Vec<String>) -> Self {
        Self { program: program.into(), args }
    }

    fn run(&self, extra: &[String]) -> Result<serde_json::Value, EngineError> {
        let output = Command::new(&self.program)
            .args(&self.args)
            .args(extra)
            .arg("-Json")
            .output()
            .map_err(|e| EngineError::refused(format!("Could not start the guest control program: {e}")))?;

        let text = String::from_utf8_lossy(&output.stdout);
        let line = text
            .lines()
            .map(str::trim)
            .find(|line| line.starts_with('{'))
            .ok_or_else(|| {
                let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
                if err.is_empty() {
                    EngineError::refused(format!(
                        "The guest control program said nothing (exit code {:?}).",
                        output.status.code()
                    ))
                } else {
                    EngineError::refused(format!("The guest control program failed: {err}"))
                }
            })?;

        serde_json::from_str(line).map_err(|e| {
            EngineError::refused(format!("The guest control program answered something I could not read: {e}"))
        })
    }

    fn run_ok(&self, extra: &[String]) -> Result<serde_json::Value, EngineError> {
        let answer = self.run(extra)?;
        if answer.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) {
            Ok(answer)
        } else {
            Err(EngineError::refused(
                answer
                    .get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or("The guest control program reported a problem without saying what it was.")
                    .to_string(),
            ))
        }
    }
}

pub struct QemuEngine {
    paths: EnginePaths,
    runner: Runner,
}

impl QemuEngine {
    pub fn new(paths: EnginePaths, runner: Runner) -> Self {
        Self { paths, runner }
    }

    /// The shipping backend for a product folder: engine script under `engine/`.
    pub fn for_product(paths: EnginePaths) -> Self {
        let script = paths.home().join("engine").join("start-guest.ps1");
        Self::new(paths, Runner::powershell(&script))
    }

    fn item(id: &str, label: &str, state: ItemState, detail: &str, fix: &str) -> PreflightItem {
        PreflightItem {
            id: id.to_string(),
            label: label.to_string(),
            state,
            detail: detail.to_string(),
            fix: fix.to_string(),
        }
    }

    /// Where the bundled emulator is expected to live. The only place that names it.
    fn emulator_binary(&self) -> PathBuf {
        self.paths.home().join("qemu").join("qemu-system-x86_64.exe")
    }
}

impl Engine for QemuEngine {
    fn kind(&self) -> EngineKind {
        EngineKind::Qemu
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities { boot: true, install: true, open_app: true, capture: false }
    }

    fn probe(&self) -> EngineReport {
        let answer = self.runner.run(&["-Check".to_string()]);
        let binary = self.emulator_binary();

        let Ok(answer) = answer else {
            let why = answer.unwrap_err().sentence();
            return EngineReport {
                kind: EngineKind::Qemu,
                installed: false,
                version: String::new(),
                items: vec![Self::item("engine", "The engine check", ItemState::Missing, &why, "")],
            };
        };

        let mut items = Vec::new();
        if let Some(list) = answer.get("items").and_then(|v| v.as_array()) {
            for entry in list {
                let state = match entry.get("state").and_then(|v| v.as_str()).unwrap_or("missing") {
                    "ok" => ItemState::Ok,
                    "warn" => ItemState::Warn,
                    _ => ItemState::Missing,
                };
                items.push(Self::item(
                    entry.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                    entry.get("label").and_then(|v| v.as_str()).unwrap_or(""),
                    state,
                    entry.get("detail").and_then(|v| v.as_str()).unwrap_or(""),
                    entry.get("fix").and_then(|v| v.as_str()).unwrap_or(""),
                ));
            }
        }
        if items.is_empty() {
            items.push(Self::item(
                "engine",
                "The engine check",
                ItemState::Missing,
                "The engine answered without a list of what it needs.",
                "",
            ));
        }

        EngineReport {
            kind: EngineKind::Qemu,
            installed: binary.exists(),
            version: String::new(),
            items,
        }
    }

    fn status(&self) -> GuestStatus {
        match self.runner.run(&["-Status".to_string()]) {
            Ok(answer) => {
                let running = answer.get("running").and_then(|v| v.as_bool()).unwrap_or(false);
                let booted = answer.get("booted").and_then(|v| v.as_bool()).unwrap_or(false);
                let state = match (running, booted) {
                    (_, true) => GuestState::Running,
                    (true, false) => GuestState::Starting,
                    _ => GuestState::NotRunning,
                };
                let detail = answer
                    .get("state")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Android is not running.")
                    .to_string();
                GuestStatus { state, detail: Message::new(detail) }
            }
            Err(err) => GuestStatus { state: GuestState::Unreachable, detail: Message::new(err.sentence()) },
        }
    }

    fn boot(&self) -> Result<BootReport, EngineError> {
        let answer = self.runner.run_ok(&["-Boot".to_string()])?;
        let detail = answer
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("Android is starting.")
            .to_string();
        Ok(BootReport { detail: Message::new(detail) })
    }

    fn stop(&self) -> Result<(), EngineError> {
        self.runner.run_ok(&["-Stop".to_string()])?;
        Ok(())
    }

    fn install_apk(&self, apk: &Path) -> Result<InstallReport, EngineError> {
        let answer = self.runner.run_ok(&["-Install".to_string(), apk.display().to_string()])?;
        let detail = answer
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("The app is installed.")
            .to_string();
        Ok(InstallReport { detail: Message::new(detail) })
    }

    fn open_app(&self, package: &str, activity: &str) -> Result<(), EngineError> {
        self.runner.run_ok(&[
            "-Open".to_string(),
            package.to_string(),
            "-Package".to_string(),
            package.to_string(),
            "-Activity".to_string(),
            activity.to_string(),
        ])?;
        Ok(())
    }

    fn paths(&self) -> &EnginePaths {
        &self.paths
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> EnginePaths {
        EnginePaths::new("/tmp/droiddock-test", "/tmp/droiddock-test/images")
    }

    /// A stand-in for the PowerShell engine: prints the JSON the real one prints.
    fn stub(answer: &'static str) -> Runner {
        Runner::for_tests("/bin/sh", vec!["-c".to_string(), format!("printf '%s' '{answer}'")])
    }

    #[test]
    fn probe_reads_the_item_list() {
        let runner = stub(r#"{"ok":true,"items":[{"id":"qemu","label":"QEMU","state":"ok","detail":"found","fix":""}]}"#);
        let engine = QemuEngine::new(paths(), runner);
        let report = engine.probe();
        assert_eq!(report.kind, EngineKind::Qemu);
        assert!(report.ready());
        assert_eq!(report.items.len(), 1);
        assert_eq!(report.items[0].id, "qemu");
    }

    #[test]
    fn probe_turns_a_failed_check_into_an_item() {
        let runner = stub(r#"{"ok":false,"items":[{"id":"iso","label":"Android image","state":"missing","detail":"no .iso here","fix":"put one here"}]}"#);
        let engine = QemuEngine::new(paths(), runner);
        let report = engine.probe();
        assert!(!report.ready());
        assert_eq!(report.items[0].state, ItemState::Missing);
        assert_eq!(report.items[0].fix, "put one here");
    }

    #[test]
    fn a_silent_program_is_reported_as_a_sentence() {
        let runner = Runner::for_tests("/bin/sh", vec!["-c".to_string(), "exit 3".to_string()]);
        let engine = QemuEngine::new(paths(), runner);
        let status = engine.status();
        assert_eq!(status.state, GuestState::Unreachable);
        assert!(status.detail.as_str().contains("said nothing"));
    }

    #[test]
    fn status_maps_running_and_booted() {
        let engine = QemuEngine::new(paths(), stub(r#"{"ok":true,"running":true,"booted":true,"state":"running and reachable"}"#));
        let status = engine.status();
        assert_eq!(status.state, GuestState::Running);
        assert!(status.is_running());
    }

    #[test]
    fn boot_reports_the_reason_it_was_refused() {
        let engine = QemuEngine::new(paths(), stub(r#"{"ok":false,"error":"No Android image was found."}"#));
        let err = engine.boot().unwrap_err();
        assert_eq!(err.sentence(), "No Android image was found.");
    }

    #[test]
    fn installing_without_a_guest_says_so() {
        let engine = QemuEngine::new(
            paths(),
            stub(r#"{"ok":false,"error":"Android is not running, so nothing can be installed yet."}"#),
        );
        let err = engine.install_apk(Path::new("/tmp/app.apk")).unwrap_err();
        assert!(err.sentence().contains("not running"));
    }

    #[test]
    fn a_successful_boot_returns_its_message() {
        let engine = QemuEngine::new(paths(), stub(r#"{"ok":true,"message":"Android is starting."}"#));
        assert_eq!(engine.boot().unwrap().detail.as_str(), "Android is starting.");
    }
}
