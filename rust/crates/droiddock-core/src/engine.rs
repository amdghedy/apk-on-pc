//! The trait every backend implements, and the small types it speaks in.

use crate::{EnginePaths, Message};
use std::path::Path;

/// Which backend the app asked for. The window only ever sees a `Box<dyn Engine>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineKind {
    /// The bundled QEMU build, driven over a command line and adb.
    Qemu,
    /// A future backend that runs apps without a bundled emulator.
    Native,
}

impl EngineKind {
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "qemu" => Some(Self::Qemu),
            "native" => Some(Self::Native),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Qemu => "qemu",
            Self::Native => "native",
        }
    }
}

/// What a backend can do at all, as opposed to whether it can do it right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Capabilities {
    pub boot: bool,
    pub install: bool,
    pub open_app: bool,
    pub capture: bool,
}

impl Capabilities {
    pub const NONE: Self = Self { boot: false, install: false, open_app: false, capture: false };
}

/// One line of a preflight report: is this piece here, and if not what should the user do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreflightItem {
    pub id: String,
    pub label: String,
    pub state: ItemState,
    pub detail: String,
    pub fix: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemState {
    Ok,
    Warn,
    Missing,
}

impl ItemState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Missing => "missing",
        }
    }
}

/// What the backend found when it looked at its own installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineReport {
    pub kind: EngineKind,
    pub installed: bool,
    pub version: String,
    pub items: Vec<PreflightItem>,
}

impl EngineReport {
    pub fn ready(&self) -> bool {
        self.items.iter().all(|item| item.state != ItemState::Missing)
    }

    /// How many things are actually absent. This is the number the window's footer shows, so it
    /// counts only what is missing and not what is merely worth knowing: adb is only needed to
    /// install, the picture helper is optional, and a memory warning still starts the guest.
    ///
    /// The engine's firmware files belong to the engine, so a missing engine counts once however
    /// much of its folder is absent: a folder that is half there is still missing and says one. If
    /// the engine is there and its firmware is not, that is a broken folder and also says one.
    pub fn missing_count(&self) -> usize {
        let engine_gone = self
            .items
            .iter()
            .any(|item| item.id == "qemu" && item.state == ItemState::Missing);
        self.items
            .iter()
            .filter(|item| item.state == ItemState::Missing)
            .filter(|item| !(engine_gone && item.id == "qemushare"))
            .count()
    }
}

/// Where the guest is, right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestState {
    NotRunning,
    Starting,
    Running,
    Unreachable,
}

/// One notification as Android shows it. Plain data: the window shows it and never learns how it
/// was read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub package: String,
    pub title: String,
    pub text: String,
}

impl Notice {
    /// One line for the window: who it came from and what it says.
    pub fn line(&self) -> String {
        let name = self.package.rsplit('.').next().unwrap_or(&self.package);
        match (self.title.is_empty(), self.text.is_empty()) {
            (true, true) => format!("{name}: (no text)"),
            (false, true) => format!("{name}: {}", self.title),
            (true, false) => format!("{name}: {}", self.text),
            (false, false) => format!("{name}: {} - {}", self.title, self.text),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestStatus {
    pub state: GuestState,
    pub detail: Message,
}

impl GuestStatus {
    pub fn not_running() -> Self {
        Self { state: GuestState::NotRunning, detail: Message::new("Android is not running.") }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.state, GuestState::Starting | GuestState::Running)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootReport {
    pub detail: Message,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport {
    pub detail: Message,
}

/// Everything the app can ask of an emulator. Nothing here mentions QEMU, adb or a process.
pub trait Engine {
    /// Which backend this is, for the window to show and for the tests to assert on.
    fn kind(&self) -> EngineKind;

    /// What this backend can do at all.
    fn capabilities(&self) -> Capabilities;

    /// Look at what is installed and say what is missing, in sentences.
    fn probe(&self) -> EngineReport;

    /// Where the guest is now.
    fn status(&self) -> GuestStatus;

    /// Start the guest.
    fn boot(&self) -> Result<BootReport, EngineError>;

    /// Stop the guest.
    fn stop(&self) -> Result<(), EngineError>;

    /// Put the engine itself in place if it is missing or damaged. A backend that needs nothing
    /// downloaded says so and succeeds.
    /// Put the engine and adb in place. `progress` is told how many bytes have arrived and how
    /// many there are, with 0 for the total when the server did not say, because forty megabytes
    /// with no sign of life looks like a hang.
    fn install(&self, progress: &mut dyn FnMut(u64, u64)) -> Result<InstallReport, EngineError>;

    /// Install an APK that is already on disk.
    fn install_apk(&self, apk: &Path) -> Result<InstallReport, EngineError>;

    /// Open an installed app by package and activity.
    fn open_app(&self, package: &str, activity: &str) -> Result<(), EngineError>;

    /// What Android is showing as notifications right now. A backend that cannot read them says
    /// so; the window shows that sentence rather than an empty list, because an empty list claims
    /// nothing has happened.
    fn notifications(&self) -> Result<Vec<Notice>, EngineError> {
        Err(EngineError::refused(
            "This backend cannot read Android's notifications.",
        ))
    }

    /// Ask Android for a screen of exactly this size, so the picture in an app's own window is
    /// one pixel to one pixel instead of scaled.
    fn set_display_size(&self, width: u32, height: u32) -> Result<(), EngineError> {
        let _ = (width, height);
        Err(EngineError::refused(
            "This backend cannot change Android's screen size.",
        ))
    }

    /// Type text into whatever has focus in the guest.
    ///
    /// This is the half of clipboard sharing that Android allows. Since Android 10 nothing outside
    /// the guest may read or write the guest's clipboard unless it is the focused app or the
    /// default input method, so the app cannot paste for the person: it types the text instead,
    /// into the app that is already in front. The other half, the guest's clipboard coming back
    /// to Windows, is not possible without being an input method or running inside Android.
    fn type_text(&self, text: &str) -> Result<(), EngineError> {
        let _ = text;
        Err(EngineError::refused(
            "This backend cannot type into the guest.",
        ))
    }

    /// Where one app's frames can be collected, if this backend can do that at all. Plain data on
    /// purpose: the window carries it to the thread that reads the socket, and never learns what
    /// adb is or which port the guest is on.
    fn app_stream_plan(&self) -> Result<StreamPlan, EngineError>;

    /// Where this backend keeps its files, so the window can show a folder.
    fn paths(&self) -> &EnginePaths;

    /// Save the running guest's state, so the next start can resume instead of booting. A backend
    /// that cannot says so; one that can only promises it after the state is on disk.
    fn save_state(&self) -> Result<SaveReport, EngineError> {
        Err(EngineError::refused(
            "This backend cannot save the state of the guest.",
        ))
    }

    /// A settings file to write the first time the window opens, if this backend has an opinion
    /// about this machine. The default is no opinion, which is right for a backend that needs
    /// nothing tuned. It exists so a first run can start from numbers this machine can actually
    /// give, instead of a constant that may be larger than the machine's memory.
    fn starter_settings(&self) -> Option<String> {
        None
    }
}

/// What a saved state came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveReport {
    pub detail: Message,
    /// How many bytes of state were written.
    pub bytes: u64,
}

/// Everything needed to open one app's frames, and nothing that ties the window to a backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamPlan {
    /// The adb that can reach the guest.
    pub adb: std::path::PathBuf,
    /// The port the guest's helper answers on, already forwarded.
    pub port: u16,
    /// The guest screen to ask the helper for, in pixels.
    pub width: u32,
    pub height: u32,
    /// The guest's density, which the helper uses to size app widgets.
    pub dpi: u32,
    /// Frames a second to ask for.
    pub fps: u32,
}

impl StreamPlan {
    /// What to ask for when the guest cannot say how big its screen is.
    pub fn fallback(adb: std::path::PathBuf, port: u16) -> Self {
        Self { adb, port, width: 720, height: 1280, dpi: 320, fps: 30 }
    }
}

/// A failure the window can print as it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    /// The backend cannot do this at all, by design.
    Unsupported { what: String },
    /// The backend can, but something is missing or said no.
    Refused { why: Message },
}

impl EngineError {
    pub fn unsupported(what: impl Into<String>) -> Self {
        Self::Unsupported { what: what.into() }
    }

    pub fn refused(why: impl Into<String>) -> Self {
        Self::Refused { why: Message::new(why) }
    }

    pub fn sentence(&self) -> String {
        match self {
            Self::Unsupported { what } => format!("{what} is not available in this build yet."),
            Self::Refused { why } => why.0.clone(),
        }
    }
}

impl std::fmt::Display for EngineError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.sentence())
    }
}

impl std::error::Error for EngineError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, state: ItemState) -> PreflightItem {
        PreflightItem {
            id: id.to_string(),
            label: id.to_string(),
            state,
            detail: String::new(),
            fix: String::new(),
        }
    }

    fn report(items: Vec<PreflightItem>) -> EngineReport {
        EngineReport { kind: EngineKind::Qemu, installed: false, version: String::new(), items }
    }

    #[test]
    fn a_fresh_machine_missing_the_engine_and_the_image_counts_two() {
        let report = report(vec![
            item("qemu", ItemState::Missing),
            item("qemushare", ItemState::Missing),
            item("iso", ItemState::Missing),
            item("port", ItemState::Ok),
            item("memory", ItemState::Ok),
            item("adb", ItemState::Warn),
            item("apks", ItemState::Ok),
            item("helper", ItemState::Warn),
        ]);
        // The engine's firmware goes with the engine: one press, one item.
        assert_eq!(report.missing_count(), 2);
    }

    #[test]
    fn warnings_are_not_missing() {
        let report = report(vec![
            item("qemu", ItemState::Ok),
            item("qemushare", ItemState::Ok),
            item("iso", ItemState::Ok),
            item("memory", ItemState::Warn),
            item("adb", ItemState::Warn),
            item("helper", ItemState::Warn),
        ]);
        assert_eq!(report.missing_count(), 0);
    }

    #[test]
    fn an_engine_folder_that_is_half_there_still_counts_one() {
        let report = report(vec![
            item("qemu", ItemState::Ok),
            item("qemushare", ItemState::Missing),
            item("iso", ItemState::Ok),
        ]);
        assert_eq!(report.missing_count(), 1);
    }

    #[test]
    fn a_broken_port_or_a_machine_too_small_for_the_memory_counts() {
        let report = report(vec![
            item("qemu", ItemState::Ok),
            item("qemushare", ItemState::Ok),
            item("iso", ItemState::Ok),
            item("port", ItemState::Missing),
            item("memory", ItemState::Missing),
        ]);
        assert_eq!(report.missing_count(), 2);
    }
}
