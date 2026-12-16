//! The backend that drives the bundled emulator.
//!
//! This is the only crate in the workspace that knows an emulator binary exists. Even here the
//! knowledge is one path and one argument list, and every effect on the machine goes through
//! [`System`], so the whole boot path can be tested without an emulator or a Windows machine.
//!
//! The behaviour is the one `engine/start-guest.ps1` has been running: the same preflight, the
//! same QEMU arguments, the same four-second check for a guest that died at once, the same adb
//! calls. What changes is that it is Rust now, with no PowerShell in the path.

pub mod download;
pub mod fake_fetch;
pub mod image;
pub mod fake_system;
pub mod link;
pub mod qmp;
pub mod notifications;
pub mod selfcheck;
pub mod system;
pub mod tools;

use droiddock_core::engine::{
    BootReport, Capabilities, Engine, EngineError, EngineKind, EngineReport, GuestState,
    GuestStatus, InstallReport, ItemState, PreflightItem, SaveReport, StreamPlan,
};
use droiddock_core::{Config, EnginePaths, Message};
use std::path::{Path, PathBuf};
use system::{Direction, Monitor, RealSystem, System};

/// How long to wait before deciding a guest that will not stay up has already died.
const STARTUP_GRACE_MS: u64 = 4000;

/// The memory in the settings, against what this machine can give.
///
/// `usable` is the most a guest should be asked for: three quarters of what is free, in whole
/// 256 MB steps, never below 512. `None` when the machine cannot be asked, in which case nothing
/// is claimed about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryPlan {
    pub asked: u32,
    pub usable: Option<u32>,
    pub total: Option<u64>,
    pub available: Option<u64>,
}

pub struct QemuEngine {
    paths: EnginePaths,
    system: Box<dyn System>,
    root: PathBuf,
    /// When this guest process was first seen alive, so a guest that never answers can be named
    /// as such instead of looking like a slow one forever.
    watching: std::cell::Cell<Option<(u32, std::time::Instant)>>,
    /// The guest's control socket, opened once and kept, because a reset that happened between two
    /// looks is still a reset.
    monitor: std::cell::RefCell<Option<Box<dyn Monitor>>>,
    /// The port the guest was told to listen on, kept here and in a file so a window that is
    /// reopened can find a guest that is already running.
    qmp_port: std::cell::Cell<Option<u16>>,
    /// How many times this guest has reset, as the socket reported it.
    resets: std::cell::Cell<usize>,
    /// The last answer adb gave about the guest, and when it was asked. Asking every five seconds
    /// is two process launches every five seconds, about twenty-four a minute, which is the shape
    /// endpoint protection reads as beaconing. The clock on screen still moves every five seconds;
    /// the question is just asked less often.
    adb_asked: std::cell::Cell<Option<(u64, AdbStage)>>,
}

/// How long a guest may run without answering adb before it is called unreachable.
/// Ten minutes of a guest that has never answered adb is worth a warning, not a verdict: a first
/// boot on a machine with no acceleration can genuinely take that long.
const WARN_AFTER_SECS: u64 = 600;
/// Fifteen minutes is the verdict. That sits above the slowest first boot anybody has reported
/// for an Android guest under software emulation.
const UNREACHABLE_AFTER_SECS: u64 = 900;

/// How far adb has got with the guest. Three different problems, and a person watching a slow
/// first boot should be able to tell which one they are in without reading a log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdbStage {
    /// adb.exe is not there at all, so nothing can be asked.
    Missing,
    /// adb is there and has not seen the guest yet.
    NotSeen,
    /// adb has the address and the guest is not answering on it yet: it is booting.
    Found,
    /// adb has the guest and it answers.
    Online,
}

/// "3 min 12 s", or "48 s" before the first minute is up.
pub fn elapsed_words(seconds: u64) -> String {
    let minutes = seconds / 60;
    let rest = seconds % 60;
    match (minutes, rest) {
        (0, s) => format!("{s} s"),
        (m, 0) => format!("{m} min"),
        (m, s) => format!("{m} min {s} s"),
    }
}

/// The line the window shows while Android is starting: how long it has been, and which of the
/// three stages it is in. It has to fit one footer line, so it says the time and the stage and
/// nothing else.
pub fn starting_words(seconds: u64, stage: AdbStage) -> String {
    let time = elapsed_words(seconds);
    let stage = match stage {
        AdbStage::Missing => "adb is not in platform-tools yet",
        AdbStage::NotSeen => "adb has not found it yet",
        AdbStage::Found => "adb found it and is waiting for Android",
        AdbStage::Online => "adb answers, so Android is nearly up",
    };
    format!("Android is starting: {time}. {stage}.")
}

/// How long the guest gets to connect for a state transfer before the transfer is called failed.
/// A guest that is being resumed connects at once; one that is being saved connects as soon as it
/// is told to, so a long wait here means something is wrong rather than something is slow.
const STATE_CONNECT_SECS: u64 = 60;

/// The emulator, as one archive, on the product's own repository.
///
/// It is pinned to a commit and checked against a SHA-256 written here, so the file cannot change
/// under a build that already shipped. The address is a raw file on a branch that carries nothing
/// else, which keeps 42 MB out of the product's history and needs no release token to publish;
/// when the engine moves to a proper release the address changes and nothing else does.
pub const ENGINE_URL: &str =
    "https://raw.githubusercontent.com/amdghedy/apk-on-pc/385c08a079602b0b1da95ba0602bf12d68850ca5/engine-parts.zip";
pub const ENGINE_SHA256: &str = "98eeec38c5a8da8673b01d21b7fe72ad4e236e2d614e6eab53ef232c7c348fb4";
pub const ENGINE_BYTES: u64 = 44_115_342;
/// The button that fetches it, named in the sentence that says what to do next.
pub const ENGINE_BUTTON: &str = "Get or repair the engine";

/// How often adb is asked whether the guest is up: every fifteen seconds while it is starting,
/// every thirty once it is up. Two processes each time, so this is the difference between two
/// dozen process launches a minute and four.
const ADB_ASK_WHILE_STARTING_MS: u64 = 15_000;
const ADB_ASK_WHEN_UP_MS: u64 = 30_000;

impl QemuEngine {
    pub fn new(paths: EnginePaths, system: Box<dyn System>) -> Self {
        let root = paths
            .home()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| paths.home().to_path_buf());
        Self {
            paths,
            system,
            root,
            watching: std::cell::Cell::new(None),
            monitor: std::cell::RefCell::new(None),
            qmp_port: std::cell::Cell::new(None),
            resets: std::cell::Cell::new(0),
            adb_asked: std::cell::Cell::new(None),
        }
    }

    /// The shipping backend for a product folder, on the real machine.
    pub fn for_product(paths: EnginePaths) -> Self {
        Self::new(paths, Box::new(RealSystem))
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

    /// The settings, read through the machine so a test can supply them.
    fn config(&self) -> Config {
        match self.system.read_text(&self.paths.home().join("config.txt")) {
            Some(text) => Config::parse(&text),
            None => Config::default(),
        }
    }

    /// What this machine can give a guest, and what the number in the settings means for it.
    ///
    /// A guest asked for more memory than the machine has does not fail politely: QEMU cannot
    /// allocate it, or the guest kernel resets in a loop, and both look like a slow boot. This is
    /// read before anything is started, so the answer can be a sentence instead.
    fn memory_plan(&self) -> MemoryPlan {
        let asked = self.config().memory_mb;
        match self.system.host_memory_mb() {
            None => MemoryPlan { asked, usable: None, total: None, available: None },
            Some((total, available)) => {
                // Available is what matters, but a machine that reports nothing free is more
                // likely to be reporting badly than to be full, so fall back to three quarters
                // of the total.
                let free = if available == 0 { total * 3 / 4 } else { available };
                let room = (free * 3 / 4).min(total * 3 / 4);
                let usable = ((room / 256) * 256).max(512) as u32;
                MemoryPlan {
                    asked,
                    usable: Some(usable),
                    total: Some(total),
                    available: Some(available),
                }
            }
        }
    }

    fn emulator(&self) -> PathBuf {
        self.root.join("qemu").join("qemu-system-x86_64.exe")
    }

    fn share(&self) -> PathBuf {
        self.root.join("qemu").join("share")
    }

    fn firmware(&self) -> PathBuf {
        self.share().join("bios-256k.bin")
    }

    fn pid_path(&self) -> PathBuf {
        self.paths.home().join("guest.pid")
    }

    /// Where the control socket's port is written, so it outlives this process.
    fn qmp_port_path(&self) -> PathBuf {
        self.paths.home().join("qmp-port.txt")
    }

    /// Where a saved guest state lives.
    fn state_path(&self) -> PathBuf {
        self.paths.home().join("state.bin")
    }

    fn state_bytes(&self) -> u64 {
        self.system.file_size(&self.state_path()).unwrap_or(0)
    }

    fn serial_path(&self) -> PathBuf {
        self.paths.home().join("serial.log")
    }

    /// When the current guest was started, and which process it was.
    fn boot_start_path(&self) -> PathBuf {
        self.paths.home().join("boot-start.txt")
    }

    /// Which process's boot time has already been written to the log.
    fn boot_logged_path(&self) -> PathBuf {
        self.paths.home().join("boot-logged.txt")
    }

    /// The record of how long each boot took, beside the exe so it survives a restart.
    fn times_log(&self) -> PathBuf {
        self.root.join("RunAPKPC-boot-times.log")
    }

    /// If the guest has just become reachable, write the seconds it took to the log and say so.
    fn record_boot_time(&self, pid: u32) -> Option<u64> {
        let start = self.system.read_text(&self.boot_start_path())?;
        let mut parts = start.split_whitespace();
        let started_pid: u32 = parts.next()?.parse().ok()?;
        let started_at: u64 = parts.next()?.parse().ok()?;
        if started_pid != pid {
            return None;
        }
        let already = self
            .system
            .read_text(&self.boot_logged_path())
            .map(|text| text.trim() == pid.to_string())
            .unwrap_or(false);
        if already {
            return None;
        }

        let seconds = self.system.now_millis().saturating_sub(started_at) / 1000;
        let config = self.config();
        let line = format!(
            "pid={pid} seconds_to_adb={seconds} cores={} memory={} port={}\n",
            config.cores, config.memory_mb, config.port
        );
        let mut log = self.system.read_text(&self.times_log()).unwrap_or_default();
        log.push_str(&line);
        let _ = self.system.write_text(&self.times_log(), &log);
        let _ = self.system.write_text(&self.boot_logged_path(), &pid.to_string());
        Some(seconds)
    }

    /// The Android image: the one named in config.txt, else the first .iso beside the product.
    fn iso(&self) -> Option<PathBuf> {
        let config = self.config();
        if !config.image.is_empty() {
            let named = PathBuf::from(&config.image);
            let candidate = if named.is_absolute() {
                named
            } else {
                self.paths.home().join(named)
            };
            if self.system.exists(&candidate) {
                return Some(candidate);
            }
        }
        // The folder the window points at first, then the product folder and the engine folder,
        // so an image put in any of the three is found rather than only the two the first
        // version happened to look in.
        for folder in [
            self.paths.images().to_path_buf(),
            self.root.clone(),
            self.paths.home().to_path_buf(),
        ] {
            for entry in self.system.list_dir(&folder) {
                let is_iso = entry
                    .extension()
                    .map(|ext| ext.eq_ignore_ascii_case("iso"))
                    .unwrap_or(false);
                if is_iso {
                    return Some(entry);
                }
            }
        }
        None
    }

    /// adb, if it is anywhere we can find it.
    fn adb(&self) -> Option<PathBuf> {
        let config = self.config();
        if !config.adb.is_empty() {
            let named = PathBuf::from(&config.adb);
            if self.system.exists(&named) {
                return Some(named);
            }
        }
        let candidates = [
            self.root.join("platform-tools").join("adb.exe"),
            self.root.join("adb.exe"),
            self.paths.home().join("platform-tools").join("adb.exe"),
        ];
        if let Some(found) = candidates.into_iter().find(|path| self.system.exists(path)) {
            return Some(found);
        }
        self.system
            .find_on_path("adb.exe")
            .or_else(|| self.system.find_on_path("adb"))
    }

    /// The guest's own screen, asked of the guest. Falls back to a common phone size when adb
    /// will not answer, so a window can still open instead of refusing.
    fn guest_screen(&self, adb: &Path) -> (u32, u32, u32) {
        let address = self.address();
        let ask = |what: &str| -> Option<String> {
            let (_, out) = self
                .system
                .run(adb, &["-s".to_string(), address.clone(), "shell".to_string(), what.to_string()])
                .ok()?;
            Some(out)
        };
        let size = ask("wm size").and_then(|text| {
            text.lines()
                .filter_map(|line| line.split_once(':'))
                .filter_map(|(_, value)| {
                    let (w, h) = value.trim().split_once('x')?;
                    Some((w.trim().parse::<u32>().ok()?, h.trim().parse::<u32>().ok()?))
                })
                .last()
        });
        let dpi = ask("wm density").and_then(|text| {
            text.lines()
                .filter_map(|line| line.split_once(':'))
                .filter_map(|(_, value)| value.trim().parse::<u32>().ok())
                .last()
        });
        match size {
            Some((w, h)) if w > 0 && h > 0 => (w, h, dpi.unwrap_or(320)),
            _ => (720, 1280, dpi.unwrap_or(320)),
        }
    }

    /// Listen to the guest's control socket, opening it if this is the first look.
    ///
    /// The socket is kept open between looks on purpose: a guest that resets while the window is
    /// not looking still sends its RESET event, and a connection per poll would drop it.
    fn watch(&self) {
        if self.monitor.borrow().is_none() {
            let port = self.qmp_port.get().or_else(|| {
                self.system
                    .read_text(&self.qmp_port_path())
                    .and_then(|text| text.trim().parse::<u16>().ok())
            });
            if let Some(port) = port {
                if let Some(opened) = self.system.open_monitor(port) {
                    self.qmp_port.set(Some(port));
                    self.monitor.replace(Some(opened));
                }
            }
        }
        let report = self.monitor.borrow_mut().as_mut().map(|monitor| monitor.drain());
        if let Some(report) = report {
            self.resets.set(self.resets.get().max(report.resets));
        }
    }

    /// How many times the guest has reset since it was started.
    fn resets(&self) -> usize {
        self.resets.get()
    }

    fn guest_pid(&self) -> Option<u32> {
        let text = self.system.read_text(&self.pid_path())?;
        let pid: u32 = text.lines().next()?.trim().parse().ok()?;
        if self.system.is_alive(pid) {
            Some(pid)
        } else {
            None
        }
    }

    fn address(&self) -> String {
        format!("127.0.0.1:{}", self.config().port)
    }

    /// How far adb has got with the guest, which is the stage a person watching a slow first boot
    /// needs to be told. `adb devices` is the list the answer comes from: it is the only place that
    /// says whether the address is there and whether it is online, offline or not answering yet.
    ///
    /// This used to be `get-state` and a search for the word "device", which is true of
    /// "error: device '127.0.0.1:5555' not found" as well: a guest that did not exist was called
    /// reachable, and a window that says Android is running while nothing is running is the worst
    /// kind of wrong.
    pub fn adb_stage(&self) -> AdbStage {
        let now = self.system.now_millis();
        if let Some((asked_at, stage)) = self.adb_asked.get() {
            let wait = match stage {
                AdbStage::Online => ADB_ASK_WHEN_UP_MS,
                _ => ADB_ASK_WHILE_STARTING_MS,
            };
            if now.saturating_sub(asked_at) < wait {
                return stage;
            }
        }
        let stage = self.ask_adb();
        self.adb_asked.set(Some((now, stage)));
        stage
    }

    /// The question itself, with the two processes it costs.
    fn ask_adb(&self) -> AdbStage {
        let Some(adb) = self.adb() else {
            return AdbStage::Missing;
        };
        let address = self.address();
        let _ = self.system.run(&adb, &["connect".to_string(), address.clone()]);
        let Ok((_, listing)) = self.system.run(&adb, &["devices".to_string()]) else {
            return AdbStage::NotSeen;
        };
        for line in listing.lines() {
            let mut fields = line.split_whitespace();
            if fields.next() != Some(address.as_str()) {
                continue;
            }
            return match fields.next() {
                Some("device") => AdbStage::Online,
                Some("offline") | Some("unauthorized") | Some("authorizing") => AdbStage::Found,
                _ => AdbStage::NotSeen,
            };
        }
        AdbStage::NotSeen
    }

    /// Ask the guest whether it is answering. `None` means adb could not be asked at all.
    fn adb_state(&self) -> Option<bool> {
        match self.adb_stage() {
            AdbStage::Missing => None,
            AdbStage::Online => Some(true),
            AdbStage::NotSeen | AdbStage::Found => Some(false),
        }
    }

    /// The argument list, exactly as the engine script has been passing it.
    fn guest_args(&self, iso: &Path, qmp_port: Option<u16>) -> Vec<String> {
        let config = self.config();
        let serial = self.serial_path();
        let mut args: Vec<String> = [
            ("-name", "Run APKPC guest".to_string()),
            ("-machine", "q35".to_string()),
            ("-cpu", "max".to_string()),
            ("-smp", config.cores.to_string()),
            ("-m", config.memory_mb.to_string()),
            ("-accel", "tcg,thread=multi".to_string()),
            // No option ROM on the network card. The guest boots from the image, so nothing wants
            // to boot from the network, and asking for one made QEMU look for a file the trimmed
            // engine no longer ships: "failed to find romfile efi-e1000.rom".
            ("-device", "e1000,netdev=n0,romfile=".to_string()),
            (
                "-netdev",
                format!(
                    "user,id=n0,hostfwd=tcp:127.0.0.1:{port}-:{port}",
                    port = config.port
                ),
            ),
            ("-display", "sdl".to_string()),
            // Every audiodev needs an id in this QEMU, even the one that means "no audio".
            ("-audiodev", "none,id=noaudio".to_string()),
            ("-rtc", "base=utc".to_string()),
            ("-L", self.share().display().to_string()),
            ("-cdrom", iso.display().to_string()),
            ("-boot", "d".to_string()),
            ("-serial", format!("file:{}", serial.display())),
        ]
        .into_iter()
        .flat_map(|(flag, value)| [flag.to_string(), value])
        .collect();
        // The control socket: the only way to know the guest reset, and the only way to ask it to
        // save its state later. A guest started without one still runs; it just cannot be asked.
        if let Some(port) = qmp_port {
            args.push(String::from("-qmp"));
            args.push(format!("tcp:127.0.0.1:{port},server=on,wait=off"));
        }
        args
    }

    fn out_path(&self) -> PathBuf {
        self.paths.home().join("qemu-out.log")
    }

    fn err_path(&self) -> PathBuf {
        self.paths.home().join("qemu-err.log")
    }

    /// What the guest said before it stopped, from wherever it said it: its serial port, and the
    /// two files QEMU's own output goes to. A refusal is written to standard error, so reading
    /// only the serial log made a refusal look like silence.
    fn startup_words(&self) -> String {
        let mut said: Vec<String> = Vec::new();
        for path in [self.serial_path(), self.err_path(), self.out_path()] {
            let Some(text) = self.system.read_text(&path) else { continue };
            let lines: Vec<&str> = text.lines().filter(|line| !line.trim().is_empty()).collect();
            if lines.is_empty() {
                continue;
            }
            let start = lines.len().saturating_sub(5);
            said.push(lines[start..].join(" / "));
        }
        said.join(" | ")
    }

    /// Everything that has to be true before Android can start, in sentences.
    pub fn preflight(&self) -> Vec<PreflightItem> {
        let config = self.config();
        let mut items = Vec::new();

        let emulator = self.emulator();
        if self.system.exists(&emulator) {
            items.push(Self::item("qemu", "QEMU", ItemState::Ok, "found in the qemu folder", ""));
        } else {
            items.push(Self::item(
                "qemu",
                "QEMU",
                ItemState::Missing,
                &format!("not found at {}", emulator.display()),
                "Press Get the engine in the window: it downloads about 42 MB once and unpacks it here. Or copy a portable QEMU folder in and rename it to qemu.",
            ));
        }

        // Every file the argument list asks QEMU to read out of its share folder. A missing one is
        // caught here, by name, instead of QEMU dying four seconds later with a sentence that had
        // nowhere to go.
        let needed = ["bios-256k.bin", "vgabios-stdvga.bin", "keymaps/en-us"];
        let missing: Vec<&str> = needed
            .iter()
            .copied()
            .filter(|name| !self.system.exists(&self.share().join(name)))
            .collect();
        if missing.is_empty() {
            items.push(Self::item(
                "qemushare",
                "QEMU firmware files",
                ItemState::Ok,
                "the firmware, the display ROM and the keyboard map are in qemu\\share",
                "",
            ));
        } else {
            items.push(Self::item(
                "qemushare",
                "QEMU firmware files",
                ItemState::Missing,
                &format!("missing from qemu\\share: {}", missing.join(", ")),
                "The qemu folder is incomplete. Copy the whole portable folder, including its share folder.",
            ));
        }

        match self.iso() {
            Some(iso) => {
                let name = iso
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("the image")
                    .to_string();
                items.push(Self::item("iso", "Android image", ItemState::Ok, &name, ""));
            }
            None => items.push(Self::item(
                "iso",
                "Android image",
                ItemState::Missing,
                "no .iso file in the images folder or beside the app",
                "Put the Bliss OS .iso in the images folder next to the app, or write its full path after iso= in engine\\config.txt.",
            )),
        }

        if (1024..=65535).contains(&config.port) {
            items.push(Self::item("port", "Port", ItemState::Ok, &config.port.to_string(), ""));
        } else {
            items.push(Self::item(
                "port",
                "Port",
                ItemState::Missing,
                &format!("port={} is not a usable port number", config.port),
                "Set port=5555 in engine\\config.txt.",
            ));
        }

        // Memory: the number in the settings against what this machine can actually give.
        let plan = self.memory_plan();
        if let (Some(usable), Some(total)) = (plan.usable, plan.total) {
            let asked = plan.asked as u64;
            let free = plan.available.unwrap_or(0);
            if asked > total {
                items.push(Self::item(
                    "memory",
                    "Memory",
                    ItemState::Missing,
                    &format!(
                        "memory={asked} MB is more than this machine has: {total} MB in total, {free} MB free"
                    ),
                    &format!(
                        "Set Memory on the Settings page to {usable} or less. A guest asked for more memory than the machine has will reset in a loop, or QEMU will stop, and neither says why."
                    ),
                ));
            } else if asked > usable as u64 {
                items.push(Self::item(
                    "memory",
                    "Memory",
                    ItemState::Warn,
                    &format!(
                        "memory={asked} MB, and this machine has {total} MB with {free} MB free, so about {usable} MB is what it can spare"
                    ),
                    &format!(
                        "If Android resets or never comes up, set Memory on the Settings page to {usable}."
                    ),
                ));
            } else {
                items.push(Self::item(
                    "memory",
                    "Memory",
                    ItemState::Ok,
                    &format!("{asked} MB, and this machine has {total} MB with {free} MB free"),
                    "",
                ));
            }
        }

        match self.adb() {
            Some(adb) => items.push(Self::item("adb", "adb", ItemState::Ok, &adb.display().to_string(), "")),
            None => items.push(Self::item(
                "adb",
                "adb",
                ItemState::Warn,
                "not found, so apps cannot be installed or opened yet",
                "Press Get or repair the engine on the Updates page: it also fetches Google's platform-tools into the platform-tools folder and checks it against the checksum Google publishes. Or unzip platform-tools-latest-windows.zip from https://dl.google.com/android/repository/platform-tools-latest-windows.zip into this folder yourself.",
            )),
        }

        let apks: Vec<PathBuf> = self
            .system
            .list_dir(&self.root.join("apks"))
            .into_iter()
            .filter(|path| {
                path.extension()
                    .map(|ext| ext.eq_ignore_ascii_case("apk"))
                    .unwrap_or(false)
            })
            .collect();
        if apks.is_empty() {
            items.push(Self::item(
                "apks",
                "Apps",
                ItemState::Warn,
                "the apks folder is empty",
                "Put the .apk files you want to open into the apks folder.",
            ));
        } else {
            items.push(Self::item(
                "apks",
                "Apps",
                ItemState::Ok,
                &format!("{} app file(s) in apks", apks.len()),
                "",
            ));
        }

        let helper = self
            .system
            .list_dir(&self.root)
            .into_iter()
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| name.starts_with("apkpc-helper") && name.ends_with(".apk"))
                    .unwrap_or(false)
            });
        match helper {
            Some(path) => {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("apkpc-helper.apk")
                    .to_string();
                items.push(Self::item("helper", "Picture helper", ItemState::Ok, &name, ""));
            }
            None => items.push(Self::item(
                "helper",
                "Picture helper",
                ItemState::Warn,
                "not in this folder, so showing an app inside a window is not available yet",
                "Put apkpc-helper.apk in this folder. Not needed to start Android or open apps in the Android window.",
            )),
        }

        items
    }

    fn blocking(&self) -> Vec<PreflightItem> {
        self.preflight()
            .into_iter()
            .filter(|item| item.state == ItemState::Missing)
            .collect()
    }
    fn start_guest(&self, iso: &Path, resume: bool) -> Result<(), EngineError> {
        self.system.remove(&self.serial_path());
        let qmp_port = self.system.free_port();
        let mut args = self.guest_args(iso, qmp_port);
        let mut moving: Option<Box<dyn system::Pending>> = None;
        if resume {
            let Some(port) = self.system.free_port() else {
                return Err(EngineError::refused(
                    "No free port could be found for the saved state, so it was not resumed.",
                ));
            };
            // The listener has to exist before QEMU starts, because QEMU connects to it at once.
            let offered = self.system.move_state(
                &self.state_path(),
                port,
                Direction::OutOfFile,
                std::time::Duration::from_secs(STATE_CONNECT_SECS),
            ).map_err(|why| {
                EngineError::refused(format!(
                    "The saved state could not be offered to Android: {why}"
                ))
            })?;
            args.push(String::from("-incoming"));
            args.push(format!("tcp:127.0.0.1:{port}"));
            moving = Some(offered);
        }

        let pid = self
            .system
            .spawn(&self.emulator(), &args, self.paths.home(), &self.out_path(), &self.err_path())
            .map_err(|why| EngineError::refused(format!("Windows would not start QEMU: {why}")))?;
        self.system
            .write_text(&self.pid_path(), &format!("{pid}\n"))
            .map_err(|why| {
                EngineError::refused(format!(
                    "The guest started but its process id could not be written: {why}"
                ))
            })?;
        self.qmp_port.set(qmp_port);
        self.resets.set(0);
        self.monitor.replace(None);
        match qmp_port {
            Some(port) => {
                let _ = self.system.write_text(&self.qmp_port_path(), &format!("{port}\n"));
            }
            None => self.system.remove(&self.qmp_port_path()),
        }

        self.system.sleep_ms(STARTUP_GRACE_MS);
        if !self.system.is_alive(pid) {
            let tail = self.startup_words();
            self.system.remove(&self.pid_path());
            let said = if tail.is_empty() {
                "QEMU stopped straight away and said nothing. Its output files are in the engine folder.".to_string()
            } else {
                format!("QEMU stopped straight away. What it said: {tail}")
            };
            return Err(EngineError::refused(said));
        }

        // The guest only comes up once it has the whole state, so the transfer is part of starting
        // it. A transfer that does not finish is a guest that is waiting forever.
        if let Some(mut moving) = moving {
            if let Err(why) = moving.wait() {
                let _ = self.system.kill(pid);
                self.system.remove(&self.pid_path());
                return Err(EngineError::refused(format!(
                    "Android did not take the saved state: {why}."
                )));
            }
            if !self.let_guest_go_for_real() {
                let _ = self.system.kill(pid);
                self.system.remove(&self.pid_path());
                return Err(EngineError::refused(
                    "Android took the saved state but would not start running again",
                ));
            }
        }

        let _ = self.system.write_text(
            &self.boot_start_path(),
            &format!("{pid} {}\n", self.system.now_millis()),
        );
        Ok(())
    }

    fn tell_guest(&self, json: &str) -> Result<String, String> {
        let mut held = self.monitor.borrow_mut();
        match held.as_mut() {
            Some(monitor) => monitor.command(json),
            None => Err(String::from("the control socket is not open")),
        }
    }

    /// After a save that did not work, the guest was held still. Let it go.
    fn let_guest_go(&self) {
        let _ = self.tell_guest("{\"execute\":\"cont\"}");
    }

    /// Let a guest that has just taken a saved state start running, and say whether it did.
    ///
    /// A state is saved with the guest held still, so a guest that has just taken one is paused.
    /// Without this it sits there frozen with a perfect state, which looks exactly like a resume
    /// that failed. The socket may not be up yet the first time, since the guest has only just
    /// started, so it is opened here and tried once more before the resume is called failed.
    fn let_guest_go_for_real(&self) -> bool {
        for attempt in 0..2 {
            if attempt > 0 {
                self.monitor.replace(None);
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            self.watch();
            if let Ok(reply) = self.tell_guest("{\"execute\":\"cont\"}") {
                if reply.contains("return") {
                    return true;
                }
            }
        }
        false
    }


    /// Put in place everything the app needs from outside: the engine from its parts, then adb
    /// from Google. Each half is reported in its own words, and one half failing does not hide the
    /// other: a person who pressed the button needs to know what is now there as well as what is
    /// not.
    pub fn install_all(
        &self,
        fetch: &mut dyn droiddock_store::Fetch,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<InstallReport, EngineError> {
        let mut said: Vec<String> = Vec::new();

        if self.system.exists(&self.emulator()) && self.system.exists(&self.firmware()) {
            said.push(String::from("The engine is already in place."));
        } else {
            said.push(self.install_engine(fetch, progress)?);
        }

        match self.install_adb(fetch) {
            Ok(sentence) => said.push(sentence),
            Err(error) => said.push(error.sentence()),
        }

        Ok(InstallReport { detail: Message::new(&said.join(" ")) })
    }

/// Unpack the engine parts into the qemu folder.
    fn install_engine(
        &self,
        fetch: &mut dyn droiddock_store::Fetch,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<String, EngineError> {
        let parts_dir = self.root.join("engine-parts");
        let parts: Vec<PathBuf> = self
            .system
            .list_dir(&parts_dir)
            .into_iter()
            .filter(|path| {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                name.starts_with("droiddock-engine-") && name.ends_with(".zip")
            })
            .collect();

        // Parts beside the app come first: that is the portable way, it needs no network, and it
        // is the only way on a machine where a download of an executable is refused.
        if parts.is_empty() {
            return self.download_engine(&parts_dir, fetch, progress);
        }

        let mut written = 0usize;
        for part in &parts {
            let bytes = self.system.read_bytes(part).ok_or_else(|| {
                EngineError::refused(format!("{} could not be read.", part.display()))
            })?;
            written += self.unpack_engine(&bytes, &part.display().to_string())?;
        }

        if !self.system.exists(&self.emulator()) {
            return Err(EngineError::refused(
                "The parts were unpacked, but the emulator itself is still missing. The parts in engine-parts are incomplete.",
            ));
        }

        Ok(format!(
            "The engine is in place: {written} files unpacked into qemu\\."
        ))
    }

    /// The engine as one archive, from the product's own address, checked before anything is
    /// unpacked. Same path as the image: it streams to disk, it keeps what arrived if it stops, it
    /// carries on rather than starting again, and it is unpacked only if its SHA-256 matches the
    /// one written into this program.
    fn download_engine(
        &self,
        parts_dir: &Path,
        fetch: &mut dyn droiddock_store::Fetch,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<String, EngineError> {
        let folder = self.root.join("engine-download");
        let wanted = download::Wanted {
            url: String::from(ENGINE_URL),
            name: String::from("engine-parts.zip"),
            sha256: String::from(ENGINE_SHA256),
            bytes: ENGINE_BYTES,
        };
        let fetched = download::fetch_verified(fetch, &folder, &wanted, ENGINE_BUTTON, progress)
            .map_err(|why| {
                // Two ways to get the engine, and the sentence names the second one, because a
                // machine that refuses the download is the case this path exists for.
                EngineError::refused(format!(
                    "The engine is not here and could not be fetched\nWhy: {why}\nThe offline way: put an engine-parts folder, with droiddock-engine-*.zip inside it, in {}, then press the button again.",
                    parts_dir.display()
                ))
            })?;
        let bytes = self.system.read_bytes(&fetched.path).ok_or_else(|| {
            EngineError::refused(format!(
                "the engine archive was checked but could not be read back from {}",
                fetched.path.display()
            ))
        })?;
        let written = self.unpack_engine(&bytes, "the engine archive")?;
        // The archive has done its job; the unpacked files are what the engine needs.
        let _ = std::fs::remove_file(&fetched.path);

        if !self.system.exists(&self.emulator()) {
            return Err(EngineError::refused(
                "The engine archive was unpacked, but the emulator itself is still missing from it.",
            ));
        }
        Ok(format!(
            "The engine came from {} and matched its SHA-256: {written} files unpacked into qemu\\.",
            ENGINE_URL
        ))
    }

    /// Write one engine archive's files into the product folder. Never outside it, whatever the
    /// archive claims.
    fn unpack_engine(&self, bytes: &[u8], what: &str) -> Result<usize, EngineError> {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec()))
            .map_err(|why| EngineError::refused(format!("{what} is not a readable archive: {why}")))?;
        let mut written = 0usize;
        for index in 0..archive.len() {
            let mut entry = archive
                .by_index(index)
                .map_err(|why| EngineError::refused(format!("{what} is damaged: {why}")))?;
            let name = entry.name().to_string();
            if name.ends_with('/') {
                continue;
            }
            if name.starts_with('/') || name.split('/').any(|part| part == "..") {
                continue;
            }
            let mut buffer = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut buffer).map_err(|why| {
                EngineError::refused(format!("{name} could not be read out of {what}: {why}"))
            })?;
            let target = self.root.join(&name);
            self.system.write_bytes(&target, &buffer).map_err(|why| {
                EngineError::refused(format!("Could not write {}: {why}", target.display()))
            })?;
            written += 1;
        }
        Ok(written)
    }

    /// Fetch Google's platform-tools and put adb where the app looks for it.
    ///
    /// Two downloads: the listing that says which archive is current and what its SHA-1 is, then
    /// the archive itself. Nothing is unpacked unless the bytes match the checksum the listing
    /// published for them.
    fn install_adb(&self, fetch: &mut dyn droiddock_store::Fetch) -> Result<String, EngineError> {
        if let Some(adb) = self.adb() {
            return Ok(format!("adb is already here, at {}.", adb.display()));
        }

        let listing = fetch.get(tools::REPOSITORY_URL).map_err(|why| {
            EngineError::refused(format!(
                "adb was not fetched: Google's repository listing could not be read ({why}), and without it there is nothing a download could be checked against. Nothing was changed."
            ))
        })?;
        let archive = tools::platform_tools_archive(&String::from_utf8_lossy(&listing)).map_err(
            |why| EngineError::refused(format!("adb was not fetched: {why}. Nothing was changed.")),
        )?;

        let bytes = fetch.get(&archive.url).map_err(|why| {
            EngineError::refused(format!(
                "adb was not fetched: {} could not be downloaded ({why}). Nothing was changed.",
                archive.url
            ))
        })?;
        tools::verify_platform_tools(&bytes, &archive)
            .map_err(|why| EngineError::refused(format!("adb was not unpacked: {why}.")))?;

        let target = self.root.join("platform-tools");
        let adb = tools::unpack_adb(&bytes, &target, self.system.as_ref())
            .map_err(|why| EngineError::refused(format!("adb was not unpacked: {why}.")))?;

        Ok(format!(
            "adb is in place at {}. It came over HTTPS from dl.google.com and matched the SHA-1 checksum Google publishes for it.",
            adb.display()
        ))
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
        let version = self
            .system
            .read_text(&self.root.join("qemu").join("VERSION"))
            .map(|text| text.trim().to_string())
            .unwrap_or_default();
        EngineReport {
            kind: EngineKind::Qemu,
            installed: self.system.exists(&self.emulator()),
            version,
            items: self.preflight(),
        }
    }

    fn status(&self) -> GuestStatus {
        let Some(pid) = self.guest_pid() else {
            // Nothing is running, so nothing is listened to.
            self.monitor.replace(None);
            self.resets.set(0);
            return GuestStatus {
                state: GuestState::NotRunning,
                detail: Message::new("Android is not running."),
            };
        };
        let seen_for = match self.watching.get() {
            Some((watched, since)) if watched == pid => since.elapsed().as_secs(),
            _ => {
                self.watching.set(Some((pid, std::time::Instant::now())));
                0
            }
        };
        // Asked once. The stage decides both the state and the sentence, and asking adb twice for
        // it made the second answer a different one.
        let stage = self.adb_stage();
        match stage {
            AdbStage::Online => {
                let measured = self.record_boot_time(pid);
                let detail = match measured {
                    Some(seconds) => format!("Android is running and reachable after {seconds} seconds."),
                    None => format!("Android is running and reachable (process {pid})."),
                };
                GuestStatus { state: GuestState::Running, detail: Message::new(&detail) }
            }
            AdbStage::NotSeen | AdbStage::Found => {
                self.watch();
                let restarts = self.resets();
                let asked = self.config().memory_mb;
                if restarts >= 2 {
                    // A guest that has started over twice has not had a slow boot; it has failed
                    // twice. Calling that "starting" forever is the worst answer, because it looks
                    // like patience will fix it.
                    GuestStatus {
                        state: GuestState::Unreachable,
                        detail: Message::new(&format!(
                            "Android restarted {restarts} times and never came up; lower Memory in Settings."
                        )),
                    }
                } else if restarts == 1 {
                    GuestStatus {
                        state: GuestState::Starting,
                        detail: Message::new(&format!(
                            "Android started over once and is booting again; it may not get its {asked} MB."
                        )),
                    }
                } else if seen_for >= UNREACHABLE_AFTER_SECS {
                    GuestStatus {
                        state: GuestState::Unreachable,
                        detail: Message::new(&format!(
                            "Android has run {} minutes and adb never answered; stop it and check the image.",
                            seen_for / 60
                        )),
                    }
                } else if seen_for >= WARN_AFTER_SECS {
                    GuestStatus {
                        state: GuestState::Starting,
                        detail: Message::new(&format!(
                            "{} so far. A slow first start can take this long; give it five more.",
                            elapsed_words(seen_for)
                        )),
                    }
                } else {
                    GuestStatus {
                        state: GuestState::Starting,
                        detail: Message::new(&starting_words(seen_for, stage)),
                    }
                }
            }
            AdbStage::Missing if seen_for >= UNREACHABLE_AFTER_SECS => GuestStatus {
                state: GuestState::Unreachable,
                detail: Message::new(&format!(
                    "Android has run {} minutes and adb is not installed; put adb.exe in platform-tools.",
                    seen_for / 60
                )),
            },
            AdbStage::Missing => GuestStatus {
                state: GuestState::Starting,
                detail: Message::new(&starting_words(seen_for, AdbStage::Missing)),
            },
        }
    }

    /// Start the guest, resuming a saved state when there is one.
    ///
    /// A resume that quietly does not resume is worse than no resume at all, so a failed resume
    /// deletes the state and boots from the image in the same breath, and says both things.
    fn boot(&self) -> Result<BootReport, EngineError> {
        if let Some(pid) = self.guest_pid() {
            return Ok(BootReport {
                detail: Message::new(&format!("Android was already running (process {pid}).")),
            });
        }

        let blocking = self.blocking();
        if !blocking.is_empty() {
            let said: Vec<String> = blocking
                .iter()
                .map(|item| format!("{}: {}", item.label, item.detail))
                .collect();
            return Err(EngineError::refused(format!(
                "Cannot start Android yet. {}",
                said.join("; ")
            )));
        }

        let Some(iso) = self.iso() else {
            return Err(EngineError::refused("No Android image (.iso) was found."));
        };

        if self.state_bytes() > 0 {
            match self.start_guest(&iso, true) {
                Ok(()) => {
                    return Ok(BootReport {
                        detail: Message::new(&format!(
                            "Android is resuming from the state saved earlier ({} MB), so it should be usable in seconds rather than minutes.",
                            self.state_bytes() / 1_000_000
                        )),
                    });
                }
                Err(why) => {
                    self.system.remove(&self.state_path());
                    self.start_guest(&iso, false)?;
                    return Ok(BootReport {
                        detail: Message::new(&format!(
                            "{} The saved state was deleted, so Android is starting from the image instead, and the first boot takes several minutes.",
                            why.sentence()
                        )),
                    });
                }
            }
        }

        self.start_guest(&iso, false)?;
        Ok(BootReport {
            detail: Message::new(
                "Android is starting. The first boot takes several minutes. The seconds it takes are written to RunAPKPC-boot-times.log beside the exe.",
            ),
        })
    }

    /// Spawn QEMU once, with or without a state waiting for it, and make sure it stayed up.

    /// Save the running guest's state, or say why it could not be saved.
    ///
    /// Nothing here is called saved until the bytes are on the disk: the guest is held still, the
    /// socket is opened before the guest is told about it, and the file is only kept when QEMU
    /// itself says the migration completed. Any failure deletes the file and lets the guest carry
    /// on running, because a half-written state that a later Start would try to load is worse than
    /// no state at all.
    fn save_state(&self) -> Result<SaveReport, EngineError> {
        if self.guest_pid().is_none() {
            return Err(EngineError::refused(
                "Android is not running, so there is no state to save.",
            ));
        }
        self.watch();
        if self.monitor.borrow().is_none() {
            return Err(EngineError::refused(
                "Android's control socket is not open, so its state cannot be saved. That happens when the guest was started before this version of the app.",
            ));
        }
        let Some(port) = self.system.free_port() else {
            return Err(EngineError::refused(
                "No free port could be found, so Android's state was not saved.",
            ));
        };

        // Hold the guest still, so the state is one moment rather than a moving picture.
        if let Err(why) = self.tell_guest("{\"execute\":\"stop\"}") {
            return Err(EngineError::refused(format!(
                "Android would not be held still to save its state: {why}"
            )));
        }

        let mut moving = match self.system.move_state(
            &self.state_path(),
            port,
            Direction::IntoFile,
            std::time::Duration::from_secs(STATE_CONNECT_SECS),
        ) {
            Ok(moving) => moving,
            Err(why) => {
                self.let_guest_go();
                return Err(EngineError::refused(format!(
                    "Android's state was not saved: {why}"
                )));
            }
        };

        let migrate = format!(
            "{{\"execute\":\"migrate\",\"arguments\":{{\"uri\":\"tcp:127.0.0.1:{port}\"}}}}"
        );
        if let Err(why) = self.tell_guest(&migrate) {
            self.system.remove(&self.state_path());
            self.let_guest_go();
            return Err(EngineError::refused(format!(
                "Android would not write its state out: {why}"
            )));
        }

        let bytes = match moving.wait() {
            Ok(bytes) => bytes,
            Err(why) => {
                self.system.remove(&self.state_path());
                self.let_guest_go();
                return Err(EngineError::refused(format!(
                    "Android's state was not saved: {why}"
                )));
            }
        };

        let finished = self
            .tell_guest("{\"execute\":\"query-migrate\"}")
            .unwrap_or_default();
        if !finished.contains("completed") || bytes == 0 {
            self.system.remove(&self.state_path());
            self.let_guest_go();
            return Err(EngineError::refused(
                "Android's state was not saved: QEMU did not say the state had been written.",
            ));
        }

        Ok(SaveReport {
            detail: Message::new(&format!(
                "Android's state was saved ({:.0} MB). The next Start resumes it instead of booting.",
                bytes as f64 / 1_000_000.0
            )),
            bytes,
        })
    }


    /// Stop the guest. The state is saved before this is called, by the window, because a guest
    /// that is being put down anyway is the moment its state is worth keeping.
    fn stop(&self) -> Result<(), EngineError> {
        self.monitor.replace(None);
        self.resets.set(0);
        // A stopped guest must be asked about afresh the moment it starts again.
        self.adb_asked.set(None);
        self.qmp_port.set(None);
        self.system.remove(&self.qmp_port_path());
        let Some(pid) = self.guest_pid() else {
            self.system.remove(&self.pid_path());
            return Ok(());
        };
        self.system
            .kill(pid)
            .map_err(|why| EngineError::refused(format!("Could not stop Android: {why}")))?;
        self.system.remove(&self.pid_path());
        Ok(())
    }

    fn install_apk(&self, apk: &Path) -> Result<InstallReport, EngineError> {
        let Some(adb) = self.adb() else {
            return Err(EngineError::refused(
                "adb.exe was not found, so apps cannot be installed yet. See the adb line in the window for where to get it.",
            ));
        };
        if !self.system.exists(apk) {
            return Err(EngineError::refused(format!("There is no file at {}.", apk.display())));
        }
        if self.guest_pid().is_none() {
            return Err(EngineError::refused(
                "Android is not running, so nothing can be installed yet.",
            ));
        }
        let address = self.address();
        let _ = self.system.run(&adb, &["connect".to_string(), address.clone()]);
        let (_, output) = self
            .system
            .run(
                &adb,
                &[
                    "-s".to_string(),
                    address,
                    "install".to_string(),
                    "-r".to_string(),
                    apk.display().to_string(),
                ],
            )
            .map_err(|why| EngineError::refused(format!("adb could not be run: {why}")))?;
        if output.contains("Success") {
            let name = apk.file_name().and_then(|n| n.to_str()).unwrap_or("the app");
            Ok(InstallReport { detail: Message::new(&format!("{name} is installed.")) })
        } else {
            Err(EngineError::refused(format!(
                "Android would not install it. adb said: {}",
                output.trim()
            )))
        }
    }

    /// What Android is showing as notifications right now.
    ///
    /// No helper and no permission: this is read through adb, which is allowed to dump the
    /// notification state. A dump this app cannot make sense of is an error with a sentence, never
    /// an empty list, because an empty list claims nothing has happened.
    fn notifications(&self) -> Result<Vec<droiddock_core::engine::Notice>, EngineError> {
        if self.guest_pid().is_none() {
            return Err(EngineError::refused(
                "Android is not running, so there are no notifications to read.",
            ));
        }
        let Some(adb) = self.adb() else {
            return Err(EngineError::refused(
                "adb.exe was not found, so notifications cannot be read. See the adb line in the window for where to get it.",
            ));
        };
        let address = self.address();
        let _ = self.system.run(&adb, &["connect".to_string(), address.clone()]);
        match self.system.run(
            &adb,
            &[
                "-s".to_string(),
                address,
                "shell".to_string(),
                "dumpsys".to_string(),
                "notification".to_string(),
                "--noredact".to_string(),
            ],
        ) {
            Ok((0, output)) => notifications::parse(&output).map_err(EngineError::refused),
            Ok((_, output)) => {
                let said = output.trim();
                Err(EngineError::refused(if said.is_empty() {
                    String::from("Android would not say what it is showing and gave no reason.")
                } else {
                    format!("Android would not say what it is showing: {said}")
                }))
            }
            Err(why) => Err(EngineError::refused(format!(
                "adb could not ask Android what it is showing: {why}"
            ))),
        }
    }

    /// Ask Android for a screen of exactly this size, so the app's own window is not a scaled
    /// picture. Android takes it from `wm size`, and the guest keeps it until it is asked again.
    fn set_display_size(&self, width: u32, height: u32) -> Result<(), EngineError> {
        if self.guest_pid().is_none() {
            return Err(EngineError::refused(
                "Android is not running, so its screen cannot be resized yet.",
            ));
        }
        let Some(adb) = self.adb() else {
            return Err(EngineError::refused(
                "adb.exe was not found, so Android's screen cannot be resized. See the adb line in the window for where to get it.",
            ));
        };
        let address = self.address();
        let _ = self.system.run(&adb, &["connect".to_string(), address.clone()]);
        let wanted = format!("{width}x{height}");
        match self.system.run(
            &adb,
            &["-s".to_string(), address, "shell".to_string(), "wm".to_string(), "size".to_string(), wanted.clone()],
        ) {
            Ok((0, _)) => Ok(()),
            Ok((_, output)) => {
                let said = output.trim();
                Err(EngineError::refused(if said.is_empty() {
                    format!("Android would not switch its screen to {wanted} and said nothing about why.")
                } else {
                    format!("Android would not switch its screen to {wanted}: {said}")
                }))
            }
            Err(why) => Err(EngineError::refused(format!(
                "adb could not ask Android to resize its screen: {why}"
            ))),
        }
    }

    /// Type text into whatever has focus in the guest, one line at a time.
    ///
    /// The clipboard half Android allows: nothing outside the guest may write the guest's
    /// clipboard unless it is the focused app or the default input method, so the app types into
    /// the app that is already in front instead.
    fn type_text(&self, text: &str) -> Result<(), EngineError> {
        // The guest first: "Android is not running" is the more useful sentence when both are
        // wrong, because it is the one the person can act on from this window.
        if self.guest_pid().is_none() {
            return Err(EngineError::refused(
                "Android is not running, so there is nothing to type into.",
            ));
        }
        let Some(adb) = self.adb() else {
            return Err(EngineError::refused(
                "adb.exe was not found, so text cannot be typed into Android yet. See the adb line in the window for where to get it.",
            ));
        };
        let steps = tools::input_text_steps(text).map_err(EngineError::refused)?;
        let address = self.address();
        let _ = self.system.run(&adb, &["connect".to_string(), address.clone()]);
        for step in steps {
            let mut args = vec!["-s".to_string(), address.clone()];
            args.extend(step);
            match self.system.run(&adb, &args) {
                Ok((0, _)) => {}
                Ok((_, output)) => {
                    let said = output.trim();
                    return Err(EngineError::refused(if said.is_empty() {
                        String::from("Android did not accept the text and said nothing about why.")
                    } else {
                        format!("Android did not accept the text: {said}")
                    }));
                }
                Err(why) => {
                    return Err(EngineError::refused(format!(
                        "adb could not type into Android: {why}"
                    )))
                }
            }
        }
        Ok(())
    }

    fn open_app(&self, package: &str, activity: &str) -> Result<(), EngineError> {
        let Some(adb) = self.adb() else {
            return Err(EngineError::refused(
                "adb.exe was not found, so apps cannot be opened yet.",
            ));
        };
        if self.guest_pid().is_none() {
            return Err(EngineError::refused(
                "Android is not running, so there is nothing to open.",
            ));
        }
        let address = self.address();
        let (_, output) = self
            .system
            .run(
                &adb,
                &[
                    "-s".to_string(),
                    address,
                    "shell".to_string(),
                    "am".to_string(),
                    "start".to_string(),
                    "-n".to_string(),
                    format!("{package}/{activity}"),
                ],
            )
            .map_err(|why| EngineError::refused(format!("adb could not be run: {why}")))?;
        if output.contains("Error") {
            return Err(EngineError::refused(format!(
                "Android would not open it. adb said: {}",
                output.trim()
            )));
        }
        Ok(())
    }

    /// Numbers this machine can actually give, for the first time the window opens.
    fn starter_settings(&self) -> Option<String> {
        let cores = self.system.host_cores().map(|count| count.clamp(1, 8)).unwrap_or(4);
        let (memory, note) = match self.system.host_memory_mb() {
            Some((total, available)) => {
                let free = if available == 0 { total * 3 / 4 } else { available };
                // A quarter of the machine, at least a gigabyte and at most four, and never more
                // than three quarters of what is free right now.
                let wish = (total / 4).clamp(1024, 4096);
                let room = (free * 3 / 4).max(512);
                (
                    wish.min(room) as u32,
                    format!("{total} MB of memory with {available} MB free, and {cores} processors"),
                )
            }
            None => (3072, format!("{cores} processors; the memory could not be read from this machine, so it is the usual default")),
        };
        Some(format!(
            "# Run APKPC settings. The window writes this file; these are the numbers it starts from.\n\
             # Chosen for this machine: {note}.\n\
             memory={memory}\ncores={cores}\nport=5555\n"
        ))
    }

    fn install(&self, progress: &mut dyn FnMut(u64, u64)) -> Result<InstallReport, EngineError> {
        let mut fetch = droiddock_store::net::WinHttp;
        self.install_all(&mut fetch, progress)
    }

    fn app_stream_plan(&self) -> Result<StreamPlan, EngineError> {
        let Some(adb) = self.adb() else {
            return Err(EngineError::refused(
                "adb.exe was not found, so an app cannot be shown in its own window yet.",
            ));
        };
        if self.guest_pid().is_none() {
            return Err(EngineError::refused(
                "Android is not running, so there is no app to show yet.",
            ));
        }
        let port = self.config().port;
        let (width, height, dpi) = self.guest_screen(&adb);
        Ok(StreamPlan { adb, port, width, height, dpi, fps: 30 })
    }

    fn paths(&self) -> &EnginePaths {
        &self.paths
    }
}
