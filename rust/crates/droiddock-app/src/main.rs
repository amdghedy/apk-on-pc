#![windows_subsystem = "windows"]
// Run APKPC, Rust build.
//
// The window holds a `Box<dyn Engine>` handed to it by droiddock-backends. It names no emulator,
// no binary and no adb. Every control here mirrors app/MainWindow.xaml, which is the drawing the
// owner approved; the palette differs because these are stock Win32 controls (see ARCHITECTURE.md).

use droiddock_backends as backends;
use droiddock_core::engine::{EngineReport, GuestState};
use droiddock_core::{Config, EnginePaths};
use native_windows_gui as nwg;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

mod jobs;
mod theme;
mod ui;
mod viewer;

use ui::{Dock, View};

/// The product folder: the folder holding the exe, its engine folder, its images and its apks.
fn product_root() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn apk_files(root: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(root.join("apks"))
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension()
                        .and_then(|ext| ext.to_str())
                        .map(|ext| ext.eq_ignore_ascii_case("apk"))
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

/// Failures go into a file beside the exe as well as on screen, so a person can send the exact
/// words back instead of describing them.
fn log_failure(root: &Path, text: &str) {
    use std::io::Write;
    let path = root.join("RunAPKPC-error.log");
    let line = format!("[{}] {}\r\n", droiddock_core::clock::now(), text);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}

fn summary(report: &EngineReport) -> String {
    let missing = report
        .items
        .iter()
        .filter(|item| item.state != droiddock_core::ItemState::Ok)
        .count();
    format!(
        "Backend: {}    {} missing item(s)    {}",
        report.kind.name(),
        missing,
        report.version
    )
}

/// A window that never opens is the worst failure: the user double-clicks and nothing happens.
/// Every panic is written next to the exe and shown in a message box, so a crash is a sentence
/// they can send back instead of silence.
fn main() {
    let note = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    {
        let note = note.clone();
        let log = product_root().join("RunAPKPC-error.log");
        std::panic::set_hook(Box::new(move |info| {
            let text = format!("{info}");
            if let Ok(mut slot) = note.lock() {
                *slot = text.clone();
            }
            let _ = std::fs::write(&log, format!("Run APKPC could not start.\r\n{text}\r\n"));
        }));
    }

    if std::panic::catch_unwind(run).is_err() {
        let text = note
            .lock()
            .map(|slot| slot.clone())
            .unwrap_or_else(|_| String::from("unknown failure"));
        nwg::modal_error_message(
            nwg::ControlHandle::NoHandle,
            "Run APKPC could not start",
            &format!("{text}\r\n\r\nA copy of this is in RunAPKPC-error.log next to the exe."),
        );
    }
}

fn run() {
    nwg::init().expect("the Windows common controls would not start");
    nwg::Font::set_global_family("Segoe UI").ok();

    let root = product_root();
    let paths = EnginePaths::new(root.join("engine"), root.join("images"));
    let engine = backends::chosen(paths);

    let dock = Rc::new(RefCell::new(Dock::build(engine, root)));

    let window_handle = dock.borrow().window.handle;
    let handler = {
        let dock = dock.clone();
        nwg::full_bind_event_handler(
            &window_handle,
            move |event, _data, handle| {
                let dock = dock.borrow();
                match event {
                    nwg::Event::OnWindowClose => dock.window.close(),
                    nwg::Event::OnButtonClick => dock.on_click(handle),
                    // The guest's status is polled, not guessed: this is what notices a guest
                    // becoming reachable and writes the boot time down.
                    nwg::Event::OnTimerTick => dock.refresh_guest(),
                    // A download finished on its own thread; take it here, on the window's.
                    nwg::Event::OnNotice => dock.finish_job(),
                    _ => {}
                }
            },
        )
    };

    theme::apply(&dock.borrow().window);
    dock.borrow().refresh_all();
    nwg::dispatch_thread_events();
    nwg::unbind_event_handler(&handler);
}

/// Turn a set of controls on or off together. The controls have different types, so this has to
/// expand to one call each.
macro_rules! show {
    ($visible:expr, $($control:expr),* $(,)?) => {
        $( $control.set_visible($visible); )*
    };
}

impl Dock {
    fn on_click(&self, handle: nwg::ControlHandle) {
        if handle == self.nav_apps.handle {
            self.show(View::Apps);
        } else if handle == self.nav_store.handle {
            self.show(View::Store);
        } else if handle == self.nav_settings.handle {
            self.show(View::Settings);
        } else if handle == self.nav_updates.handle {
            self.show(View::Updates);
        } else if handle == self.nav_about.handle {
            self.show(View::About);
        } else if handle == self.btn_start.handle {
            self.toggle_guest();
        } else if handle == self.btn_add_apk.handle {
            self.add_apk();
        } else if handle == self.btn_open_app.handle {
            self.open_selected_app();
        } else if handle == self.btn_own_window.handle {
            self.open_own_window();
        } else if handle == self.btn_save_settings.handle {
            self.save_settings();
        } else if handle == self.btn_store_import.handle {
            self.load_catalogue();
        } else if handle == self.btn_store_search.handle {
            self.search_store();
        } else if handle == self.btn_store_install.handle {
            self.install_from_store();
        } else if handle == self.btn_check_engine.handle {
            match self.engine.install() {
                Ok(report) => {
                    crate::theme::set_text(self.update_status, report.detail.as_str());
                    self.message(report.detail.as_str());
                }
                Err(error) => {
                    crate::theme::set_text(self.update_status, &error.sentence());
                    self.fail(&error.sentence());
                }
            }
            self.refresh_engine();
        } else if handle == self.btn_repo.handle {
            open_in_browser("https://github.com/amdghedy/apk-on-pc");
        }
    }

    /// Probe the backend and paint what it says into the sidebar and the footer.
    pub fn refresh_engine(&self) {
        let report = self.engine.probe();
        crate::theme::set_text(self.side_engine_state, if report.installed {
            "in place"
        } else {
            "not installed"
        });
        crate::theme::set_text(self.footer_engine, if report.installed {
            "Engine: in place"
        } else {
            "Engine: not installed"
        });
        crate::theme::set_text(self.footer_image, if self.root.join("images").exists() {
            "Image: folder found"
        } else {
            "Image: not found"
        });
        crate::theme::set_text(self.footer_mode, "Mode: software");
        crate::theme::set_text(self.engine_label, &summary(&report));
        for item in &report.items {
            if item.state != droiddock_core::ItemState::Ok && !self.noted.borrow().contains(&item.id) {
                self.noted.borrow_mut().insert(item.id.clone());
                log_failure(
                    &self.root,
                    &format!("{} is not ready: {}. {}", item.label, item.detail, item.fix),
                );
            }
        }
        crate::theme::set_text(self.txt_installed, &format!("Installed: {}", report.version));
        crate::theme::set_text(self.txt_offered, &format!(
            "Offered: {} check(s) still open",
            report
                .items
                .iter()
                .filter(|item| item.state != droiddock_core::ItemState::Ok)
                .count()
        ));
        self.refresh_guest();
    }

    /// Guest state comes from the backend, never from a flag kept in the window.
    pub fn refresh_guest(&self) {
        let status = self.engine.status();
        let running = status.state != GuestState::NotRunning;
        self.btn_start
            .set_text(if running { "Stop Android" } else { "Start Android" });
        crate::theme::set_text(self.footer_guest, match status.state {
            GuestState::Running => "Android is running",
            GuestState::Starting => "Android is starting",
            GuestState::Unreachable => "Android is not answering",
            GuestState::NotRunning => "Android is not running",
        });
        if status.state == GuestState::Unreachable && !self.complained.get() {
            self.complained.set(true);
            self.fail(status.detail.as_str());
        }
        if status.state == GuestState::Running {
            self.complained.set(false);
        }
    }

    fn toggle_guest(&self) {
        let running = self.engine.status().state != GuestState::NotRunning;
        if running {
            match self.engine.stop() {
                Ok(()) => self.message("Android stopped"),
                Err(error) => self.fail(&error.sentence()),
            }
        } else {
            match self.engine.boot() {
                Ok(report) => self.message(report.detail.as_str()),
                Err(error) => self.fail(&error.sentence()),
            }
        }
        self.refresh_guest();
    }

    /// A sentence for the line under the pages. Always visible, so an error cannot hide on a tab
    /// the user is not looking at.
    fn message(&self, text: &str) {
        let kind = self.engine.kind().name();
        crate::theme::set_text(self.engine_label, &format!("Backend: {kind}    {text}"));
    }

    /// The same, for something that went wrong: it also goes in the log beside the exe.
    fn fail(&self, text: &str) {
        log_failure(&self.root, text);
        self.message(text);
    }

    /// Open the selected app inside the running guest, by its real package and launcher screen.
    fn open_selected_app(&self) {
        let Some(row) = self.apps_list.selected_item() else {
            self.message("Choose an app in the list first.");
            return;
        };
        let path = self.app_paths.borrow().get(row).cloned();
        let Some(path) = path else {
            self.message("That row does not point at a file any more. Press + Add APK again.");
            return;
        };
        let info = match droiddock_core::apk::read_apk(&path) {
            Ok(info) => info,
            Err(error) => {
                self.fail(&format!(
                    "I could not read the manifest in {}: {error}",
                    path.display()
                ));
                return;
            }
        };
        if !info.can_open() {
            self.message(&format!(
                "{} has no launcher screen, so there is nothing to open. It may be a library or a service.",
                info.package
            ));
            return;
        }
        match self.engine.open_app(&info.package, &info.launch_activity) {
            Ok(()) => self.message(&format!("Asked Android to open {}.", info.package)),
            Err(error) => self.fail(&error.sentence()),
        }
    }

    /// Fetch the catalogue from f-droid.org and keep it. This is the only address the Store
    /// reads, and it happens on this thread so the window needs no second one.
    fn load_catalogue(&self) {
        if self.jobs.is_busy() {
            crate::theme::set_text(self.txt_store_status, "Still working on the last download. Give it a moment.");
            return;
        }
        crate::theme::set_text(self.txt_store_status, 
            "Reading the catalogue from f-droid.org. The window stays usable while it downloads.",
        );
        self.jobs.fetch_catalogue();
    }

    /// Take whatever the worker finished: a catalogue, or an APK for the Store to check.
    pub fn finish_job(&self) {
        match self.jobs.take() {
            Some(crate::jobs::Done::Catalogue(Ok(bytes))) => match self.store.borrow_mut().accept(&bytes) {
                Ok(count) => {
                    crate::theme::set_text(self.txt_store_status, &format!(
                        "The catalogue has {count} apps in it. Type a name and press Search."
                    ));
                    self.fill_store_list("");
                }
                Err(why) => self.catalogue_failed(&why),
            },
            Some(crate::jobs::Done::Catalogue(Err(why))) => self.catalogue_failed(&why),
            Some(crate::jobs::Done::Apk(app, Ok(bytes))) => {
                let apks = self.root.join("apks");
                let result = {
                    let store = self.store.borrow();
                    store.install_downloaded(&app, &bytes, self.engine.as_ref(), &apks)
                };
                match result {
                    Ok(path) => {
                        crate::theme::set_text(self.txt_store_status, &format!(
                            "{} is installed. It is in the list on the Apps page, and the file is kept at {}.",
                            app.name,
                            path.display()
                        ));
                        self.refresh_apps();
                    }
                    Err(error) => {
                        log_failure(&self.root, &error.sentence());
                        crate::theme::set_text(self.txt_store_status, &error.sentence());
                    }
                }
            }
            Some(crate::jobs::Done::Apk(app, Err(why))) => {
                let sentence = format!("{} could not be downloaded: {why}. Nothing was installed.", app.name);
                log_failure(&self.root, &sentence);
                crate::theme::set_text(self.txt_store_status, &sentence);
            }
            None => {}
        }
    }

    fn catalogue_failed(&self, why: &str) {
        let cached = self.store.borrow_mut().from_cache();
        crate::theme::set_text(self.txt_store_status, &match cached {
            Some(count) => format!(
                "The catalogue could not be read ({why}). The copy saved earlier, with {count} apps, is being used instead."
            ),
            None => format!(
                "The catalogue could not be read: {why}. Nothing was changed. Check the connection and press Load catalogue again."
            ),
        });
    }

    /// Search what is loaded, and load it first if it has never been read.
    fn search_store(&self) {
        if !self.store.borrow().is_ready() {
            let _ = self.store.borrow_mut().from_cache();
        }
        if !self.store.borrow().is_ready() {
            self.load_catalogue();
        }
        let query = self.txt_store_search.text();
        self.fill_store_list(&query);
    }

    fn fill_store_list(&self, query: &str) {
        let hits = self.store.borrow().search(query, 200);
        self.store_list.clear();
        for app in &hits {
            let size = if app.size >= 1_000_000 {
                format!("{:.1} MB", app.size as f64 / 1_000_000.0)
            } else {
                format!("{} KB", app.size / 1000)
            };
            self.store_list.insert_item(nwg::InsertListViewItem {
                index: None,
                column_index: 0,
                text: Some(app.name.clone()),
                ..Default::default()
            });
            let row = self.store_list.len() as i32 - 1;
            for (column, text) in [(1, app.version_name.clone()), (2, size), (3, app.summary.clone())] {
                self.store_list.insert_item(nwg::InsertListViewItem {
                    index: Some(row),
                    column_index: column,
                    text: Some(text),
                    ..Default::default()
                });
            }
        }
        *self.store_hits.borrow_mut() = hits.clone();
        crate::theme::set_text(self.txt_store_status, &match hits.len() {
            0 if query.trim().is_empty() => "The catalogue is loaded and empty, which is odd.".to_string(),
            0 => format!(
                "Nothing in the F-Droid catalogue matches '{query}'. Run APKPC will not fetch an app from anywhere else: find the vendor's own page in a browser and bring the APK back with + Add APK."
            ),
            n => format!("{n} apps in the catalogue match. Choose one and press Install."),
        });
    }

    /// Install the chosen app: download from the catalogue's own repository, check the SHA-256 the
    /// catalogue published, then hand the file to the engine.
    fn install_from_store(&self) {
        let Some(row) = self.store_list.selected_item() else {
            crate::theme::set_text(self.txt_store_status, "Choose an app in the list first.");
            return;
        };
        let app = self.store_hits.borrow().get(row).cloned();
        let Some(app) = app else {
            crate::theme::set_text(self.txt_store_status, "That row is not from the current search. Press Search again.");
            return;
        };
        if !self.engine.status().is_running() {
            crate::theme::set_text(self.txt_store_status, 
                "Android is not running, so nothing can be installed yet. Press Start Android, then Install again.",
            );
            return;
        }
        if self.jobs.is_busy() {
            crate::theme::set_text(self.txt_store_status, "Still working on the last download. Give it a moment.");
            return;
        }
        crate::theme::set_text(self.txt_store_status, &format!(
            "Downloading {} from f-droid.org. The window stays usable while it downloads.",
            app.name
        ));
        self.jobs.fetch_apk(app);
    }

    /// Show the chosen app in a window of its own, decoded here, rather than in the guest.
    /// Everything this needs is asked for in order, and every refusal is a sentence.
    fn open_own_window(&self) {
        let Some(row) = self.apps_list.selected_item() else {
            self.message("Choose an app in the list first.");
            return;
        };
        let path = self.app_paths.borrow().get(row).cloned();
        let Some(path) = path else {
            self.message("That row does not point at a file any more. Press + Add APK again.");
            return;
        };
        let info = match droiddock_core::apk::read_apk(&path) {
            Ok(info) => info,
            Err(error) => {
                self.fail(&format!("I could not read the manifest in {}: {error}", path.display()));
                return;
            }
        };
        if !info.can_open() {
            self.message(&format!(
                "{} has no launcher screen, so there is nothing to open. It may be a library or a service.",
                info.package
            ));
            return;
        }
        if !self.engine.status().is_running() {
            self.message(
                "Android is not running yet, so there is nothing to show in its own window. Press Start, then try again.",
            );
            return;
        }
        let plan = match self.engine.app_stream_plan() {
            Ok(plan) => plan,
            Err(error) => {
                self.fail(&error.sentence());
                return;
            }
        };
        // The app has to be running in the guest for the helper to capture it.
        if let Err(error) = self.engine.open_app(&info.package, &info.launch_activity) {
            self.fail(&format!(
                "{} could not be started in Android, so its own window was not opened: {}",
                info.package,
                error.sentence()
            ));
            return;
        }
        self.message(&format!(
            "Showing {} in its own window. Android keeps running behind it: press Open in Android to see the same app there.",
            info.package
        ));
        let sentence = crate::viewer::show(plan, &format!("{} - Run APKPC", info.package));
        if sentence.is_empty() {
            self.message(&format!("The window for {} was closed.", info.package));
        } else {
            self.fail(&sentence);
        }
    }

    /// Pick an APK, keep it in the apks folder, and install it if Android is up.
    fn add_apk(&self) {
        let mut dialog = nwg::FileDialog::default();
        let built = nwg::FileDialog::builder()
            .title("Choose an APK")
            .action(nwg::FileDialogAction::Open)
            .filters("APK files (*.apk);*.apk")
            .build(&mut dialog);
        if built.is_err() {
            self.message("The file picker would not open.");
            return;
        }
        if !dialog.run(Some(self.window.handle)) {
            return;
        }
        let Ok(chosen) = dialog.get_selected_item() else {
            self.message("Nothing was chosen.");
            return;
        };

        let source = PathBuf::from(chosen);
        let Some(name) = source.file_name().map(|n| n.to_string_lossy().to_string()) else {
            self.message("That file has no name I can use.");
            return;
        };
        let folder = self.root.join("apks");
        let _ = std::fs::create_dir_all(&folder);
        let target = folder.join(&name);
        if let Err(error) = std::fs::copy(&source, &target) {
            self.fail(&format!("Could not copy {name} into the apks folder: {error}"));
            return;
        }
        self.refresh_apps();

        if self.engine.status().is_running() {
            match self.engine.install_apk(&target) {
                Ok(report) => self.message(report.detail.as_str()),
                Err(error) => self.fail(&error.sentence()),
            }
        } else {
            self.message(&format!(
                "{name} is in the apks folder. Start Android, then press Install to put it in."
            ));
        }
    }

    pub fn refresh_apps(&self) {
        let files = apk_files(&self.root);
        self.apps_list.clear();
        self.app_paths.borrow_mut().clear();
        for path in &files {
            let file = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("")
                .to_string();
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("unknown")
                .to_string();
            // The real package and version come out of the APK itself, not out of its name.
            let (label, version, package) = match droiddock_core::apk::read_apk(path) {
                Ok(info) => (
                    if info.label.is_empty() { stem } else { info.label },
                    info.version_name,
                    info.package,
                ),
                Err(_) => (stem, String::new(), "not readable".to_string()),
            };
            self.apps_list.insert_items_row(
                None,
                &[
                    ui::cell(0, &label),
                    ui::cell(1, &version),
                    ui::cell(2, &package),
                    ui::cell(3, &file),
                ],
            );
            self.app_paths.borrow_mut().push(path.clone());
        }
        crate::theme::set_text(self.txt_app_count, &format!(
            "{} installed",
            if files.is_empty() { 0 } else { files.len() }
        ));
        if files.is_empty() {
            crate::theme::set_text(self.txt_apps_note, 
                "No APKs yet. Put one in the apks folder next to the exe, then reopen this window.",
            );
        }
    }

    pub fn load_settings(&self) {
        let config = Config::read(&self.root.join("engine").join("config.txt"));
        self.txt_memory.set_text(&config.memory_mb.to_string());
        self.txt_cores.set_text(&config.cores.to_string());
        self.txt_port.set_text(&config.port.to_string());
        crate::theme::set_text(self.txt_settings_hint, &format!(
            "The engine folder is {}.",
            self.engine.paths().home().display()
        ));
    }

    fn save_settings(&self) {
        match Config::validate(
            &self.txt_memory.text(),
            &self.txt_cores.text(),
            &self.txt_port.text(),
        ) {
            Ok((memory, cores, port)) => {
                let path = self.root.join("engine").join("config.txt");
                let current = std::fs::read_to_string(&path).unwrap_or_default();
                let rewritten = Config::rewrite(&current, memory, cores, port);
                match std::fs::write(&path, rewritten) {
                    Ok(()) => crate::theme::set_text(
                        self.txt_settings_status,
                        "Saved. The engine reads this the next time Android starts.",
                    ),
                    Err(error) => {
                        let sentence = format!("Could not write {}: {error}", path.display());
                        log_failure(&self.root, &sentence);
                        crate::theme::set_text(self.txt_settings_status, &sentence);
                    }
                }
            }
            Err(error) => crate::theme::set_text(self.txt_settings_status, &error.sentence()),
        }
    }

    pub fn refresh_all(&self) {
        // Say up front how an app will be shown, rather than let it come as a surprise.
        if let Err(why) = backends::per_app_window() {
            self.fail(&format!(
                "Apps will open in Android's own window, because {why}"
            ));
        }
        self.refresh_engine();
        self.refresh_apps();
        self.load_settings();
        self.show(View::Apps);
    }

    /// Show one page and mark the active nav entry. Stock buttons cannot change colour, so the
    /// active page carries a marker instead.
    pub fn show(&self, view: View) {
        let apps = view == View::Apps;
        let store = view == View::Store;
        let settings = view == View::Settings;
        let updates = view == View::Updates;
        let about = view == View::About;

        for (button, active, label) in [
            (&self.nav_apps, apps, "Apps"),
            (&self.nav_store, store, "Store"),
            (&self.nav_settings, settings, "Settings"),
            (&self.nav_updates, updates, "Updates"),
            (&self.nav_about, about, "About"),
        ] {
            let shown = if active {
                format!("> {label}")
            } else {
                label.to_string()
            };
            button.set_text(&shown);
        }

        // The drawn text knows which page it belongs to; only the real controls are switched here.
        let page = match view {
            View::Apps => 0u8,
            View::Store => 1,
            View::Settings => 2,
            View::Updates => 3,
            View::About => 4,
        };
        crate::theme::show_page(page);

        show!(
            apps,
            &self.apps_list,
            &self.btn_add_apk,
            &self.btn_open_app,
            &self.btn_own_window
        );
        show!(
            store,
            &self.txt_store_search,
            &self.btn_store_search,
            &self.btn_store_import,
            &self.store_list,
            &self.btn_store_install
        );
        show!(
            settings,
            &self.txt_memory,
            &self.txt_cores,
            &self.txt_port,
            &self.btn_save_settings
        );
        show!(updates, &self.btn_check_engine);
        show!(about, &self.btn_repo);
    }
}

#[cfg(windows)]
fn open_in_browser(url: &str) {
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
}
