//! The backend that drives the bundled emulator.
//!
//! This is the only crate in the workspace that knows an emulator binary exists. Even here the
//! knowledge is one path and one argument list, and every effect on the machine goes through
//! [`System`], so the whole boot path can be tested without an emulator or a Windows machine.
//!
//! The behaviour is the one `engine/start-guest.ps1` has been running: the same preflight, the
//! same QEMU arguments, the same four-second check for a guest that died at once, the same adb
//! calls. What changes is that it is Rust now, with no PowerShell in the path.

pub mod fake_system;
pub mod link;
pub mod system;

use droiddock_core::engine::{
    BootReport, Capabilities, Engine, EngineError, EngineKind, EngineReport, GuestState,
    GuestStatus, InstallReport, ItemState, PreflightItem, StreamPlan,
};
use droiddock_core::{Config, EnginePaths, Message};
use std::path::{Path, PathBuf};
use system::{RealSystem, System};

/// How long to wait before deciding a guest that will not stay up has already died.
const STARTUP_GRACE_MS: u64 = 4000;

pub struct QemuEngine {
    paths: EnginePaths,
    system: Box<dyn System>,
    root: PathBuf,
    /// When this guest process was first seen alive, so a guest that never answers can be named
    /// as such instead of looking like a slow one forever.
    watching: std::cell::Cell<Option<(u32, std::time::Instant)>>,
}

/// How long a guest may run without answering adb before it is called unreachable.
const UNREACHABLE_AFTER_SECS: u64 = 600;

impl QemuEngine {
    pub fn new(paths: EnginePaths, system: Box<dyn System>) -> Self {
        let root = paths
            .home()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| paths.home().to_path_buf());
        Self { paths, system, root, watching: std::cell::Cell::new(None) }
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

    /// Ask the guest whether it is answering. `None` means adb could not be asked at all.
    fn adb_state(&self) -> Option<bool> {
        let adb = self.adb()?;
        let address = self.address();
        let _ = self.system.run(&adb, &["connect".to_string(), address.clone()]);
        let (_, output) = self
            .system
            .run(&adb, &["-s".to_string(), address, "get-state".to_string()])
            .ok()?;
        Some(output.contains("device"))
    }

    /// The argument list, exactly as the engine script has been passing it.
    fn guest_args(&self, iso: &Path) -> Vec<String> {
        let config = self.config();
        let serial = self.serial_path();
        [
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
            ("-audiodev", "none".to_string()),
            ("-rtc", "base=utc".to_string()),
            ("-L", self.share().display().to_string()),
            ("-cdrom", iso.display().to_string()),
            ("-boot", "d".to_string()),
            ("-serial", format!("file:{}", serial.display())),
        ]
        .into_iter()
        .flat_map(|(flag, value)| [flag.to_string(), value])
        .collect()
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

        match self.adb() {
            Some(adb) => items.push(Self::item("adb", "adb", ItemState::Ok, &adb.display().to_string(), "")),
            None => items.push(Self::item(
                "adb",
                "adb",
                ItemState::Warn,
                "not found, so apps cannot be installed or opened yet",
                "Download platform-tools-latest-windows.zip from https://dl.google.com/android/repository/platform-tools-latest-windows.zip, unzip it, and put the folder here renamed to platform-tools.",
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
        match self.adb_state() {
            Some(true) => {
                let measured = self.record_boot_time(pid);
                let detail = match measured {
                    Some(seconds) => format!(
                        "Android is running and reachable after {seconds} seconds (process {pid}). Logged to RunAPKPC-boot-times.log."
                    ),
                    None => format!("Android is running and reachable (process {pid})."),
                };
                GuestStatus { state: GuestState::Running, detail: Message::new(&detail) }
            }
            Some(false) if seen_for >= UNREACHABLE_AFTER_SECS => GuestStatus {
                state: GuestState::Unreachable,
                detail: Message::new(&format!(
                    "Android has been running for {} minutes (process {pid}) and has never answered adb, so nothing can be installed or opened. Stop it, then check that the images folder holds a working image.",
                    seen_for / 60
                )),
            },
            Some(false) => GuestStatus {
                state: GuestState::Starting,
                detail: Message::new(&format!(
                    "Android is starting (process {pid}). It is not answering adb yet; the first boot takes several minutes."
                )),
            },
            None if seen_for >= UNREACHABLE_AFTER_SECS => GuestStatus {
                state: GuestState::Unreachable,
                detail: Message::new(&format!(
                    "Android has been running for {} minutes (process {pid}) and adb has never been usable, so nothing can be installed or opened. adb.exe belongs in platform-tools beside the exe.",
                    seen_for / 60
                )),
            },
            None => GuestStatus {
                state: GuestState::Starting,
                detail: Message::new(&format!(
                    "Android is running (process {pid}). adb is missing, so nothing can be installed or opened."
                )),
            },
        }
    }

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

        self.system.remove(&self.serial_path());
        let args = self.guest_args(&iso);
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

        let _ = self.system.write_text(
            &self.boot_start_path(),
            &format!("{pid} {}\n", self.system.now_millis()),
        );

        Ok(BootReport {
            detail: Message::new(
                "Android is starting. The first boot takes several minutes. The seconds it takes are written to RunAPKPC-boot-times.log beside the exe.",
            ),
        })
    }

    fn stop(&self) -> Result<(), EngineError> {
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

    fn install(&self) -> Result<InstallReport, EngineError> {
        if self.system.exists(&self.emulator()) && self.system.exists(&self.firmware()) {
            return Ok(InstallReport {
                detail: Message::new("The engine is already in place. Nothing was downloaded."),
            });
        }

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

        if parts.is_empty() {
            return Err(EngineError::refused(format!(
                "There are no engine parts in {}. The PowerShell build can download the engine, or copy a portable QEMU folder in and rename it to qemu.",
                parts_dir.display()
            )));
        }

        let mut written = 0usize;
        for part in &parts {
            let bytes = self.system.read_bytes(part).ok_or_else(|| {
                EngineError::refused(format!("{} could not be read.", part.display()))
            })?;
            let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|why| {
                EngineError::refused(format!("{} is not a readable archive: {why}", part.display()))
            })?;

            for index in 0..archive.len() {
                let mut entry = archive.by_index(index).map_err(|why| {
                    EngineError::refused(format!("{} is damaged: {why}", part.display()))
                })?;
                let name = entry.name().to_string();
                if name.ends_with('/') {
                    continue;
                }
                // Never write outside the product folder, whatever the archive claims.
                if name.starts_with('/') || name.split('/').any(|part| part == "..") {
                    continue;
                }
                let mut buffer = Vec::new();
                std::io::Read::read_to_end(&mut entry, &mut buffer).map_err(|why| {
                    EngineError::refused(format!("{name} could not be read out of {}: {why}", part.display()))
                })?;
                let target = self.root.join(&name);
                self.system.write_bytes(&target, &buffer).map_err(|why| {
                    EngineError::refused(format!("Could not write {}: {why}", target.display()))
                })?;
                written += 1;
            }
        }

        if !self.system.exists(&self.emulator()) {
            return Err(EngineError::refused(
                "The parts were unpacked, but the emulator itself is still missing. The parts in engine-parts are incomplete.",
            ));
        }

        Ok(InstallReport {
            detail: Message::new(&format!(
                "The engine is in place: {written} files unpacked into qemu\\. Starting Android for the first time still takes several minutes."
            )),
        })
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
