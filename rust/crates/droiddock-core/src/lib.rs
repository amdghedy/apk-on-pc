//! What the rest of DroidDock is allowed to know about an emulator.
//!
//! Nothing in this crate mentions QEMU, adb, a file called qemu-system-*.exe, or Windows.
//! A backend implements [`Engine`]; the window and the store hold a `Box<dyn Engine>` and
//! cannot reach past it. That is the seam a future native backend plugs into.

use std::fmt;
use std::path::{Path, PathBuf};

pub mod apk;
pub mod window_size;
pub mod clock;
pub mod config;
pub mod engine;
pub mod fake;

pub use apk::{is_apk, ApkInfo, ManifestError};
pub use window_size::{SizeBook, DEFAULT_SIZE, SIZES};
pub use config::{Config, ConfigError};
pub use engine::{
    StreamPlan,
    BootReport, Capabilities, Engine, EngineError, EngineKind, EngineReport, GuestState,
    GuestStatus, InstallReport, ItemState, PreflightItem,
};
pub use fake::FakeEngine;

/// Where a backend keeps its own files. The app passes this in and never looks inside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnginePaths {
    /// Folder the backend may treat as its own, for a binary, a disk image or scratch files.
    pub home: PathBuf,
    /// Folder holding the Android image the user supplied, if any.
    pub images: PathBuf,
}

impl EnginePaths {
    pub fn new(home: impl Into<PathBuf>, images: impl Into<PathBuf>) -> Self {
        Self { home: home.into(), images: images.into() }
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn images(&self) -> &Path {
        &self.images
    }
}

/// A sentence for the window, never a panic and never a bare error code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message(pub String);

impl Message {
    pub fn new(text: impl Into<String>) -> Self {
        Self(text.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
