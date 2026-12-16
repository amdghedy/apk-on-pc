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

mod clipboard;
mod jobs;
mod single;
mod theme;
mod trace;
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
                .filter(|path| droiddock_core::is_apk(path))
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
    let detail = text.replace('\n', " | ");
    let line = format!("[{}] {}\r\n", droiddock_core::clock::now(), detail);
    if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}

/// The number in the footer, which is what a person judges progress by, so it counts only what is
/// actually absent. The rule lives in `EngineReport::missing_count`, where it is tested: a warning
/// is not missing, and the engine's firmware goes with the engine.
fn summary(report: &EngineReport) -> String {
    let missing = report.missing_count();
    let words = if missing == 1 { "missing item" } else { "missing items" };
    format!(
        "Backend: {}    {} {}    {}",
        report.kind.name(),
        missing,
        words,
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
        single::alert(
            "Run APKPC could not start",
            &format!("{text}\r\n\r\nA copy of this is in RunAPKPC-error.log next to the exe."),
        );
    }
}

fn run() {
    nwg::init().expect("the Windows common controls would not start");
    nwg::Font::set_global_family("Segoe UI").ok();

    // One copy at a time. Two copies would download the same image into the same part file and one
    // of them would lose it, which is exactly what happened on his machine.
    if single::already_running() {
        single::alert(
            "Run APKPC is already open",
            "Only one copy of Run APKPC can run at a time, so this one will close.\r\n\r\nUse the window that is already open: two copies would download the same image into the same file, and one of them would lose it.",
        );
        return;
    }

    let root = product_root();
    let paths = EnginePaths::new(root.join("engine"), root.join("images"));
    let engine = backends::chosen(paths);

    let dock = Rc::new(RefCell::new(Dock::build(engine, root)));

    // A drawn button has no window of its own, so its click comes back through a notice.
    let mut notice = nwg::Notice::default();
    nwg::Notice::builder()
        .parent(&dock.borrow().window)
        .build(&mut notice)
        .expect("notice for drawn buttons");
    theme::set_click_sink(notice.sender());

    let window_handle = dock.borrow().window.handle;
    let handler = {
        let dock = dock.clone();
        nwg::full_bind_event_handler(
            &window_handle,
            move |event, data, _handle| {
                let dock = dock.borrow();
                match event {
                    nwg::Event::OnFileDrop => {
                        let files = data.on_file_drop().files();
                        trace::line(&format!("{} file(s) dropped on the window", files.len()));
                        dock.take_dropped(files);
                    }
                    nwg::Event::OnWindowClose => dock.window.close(),
                    // Copy in Windows, click this window, press Ctrl+V: the text is typed into
                    // whichever app has focus inside Android. Nothing else can be done about the
                    // clipboard from outside the guest, and the About page says so.
                    nwg::Event::OnKeyPress => {
                        // 0x56 is V. Windows reports the key, not the modifier.
                        if data.on_key() == 0x56 && crate::clipboard::control_is_down() {
                            trace::line("Ctrl+V on the window");
                            dock.paste_from_windows();
                        }
                    }
                    nwg::Event::OnButtonClick => {}
                    nwg::Event::OnNotice => {
                        // A drawn button was clicked, or a download finished.
                        if let Some(clicked) = crate::theme::take_click() {
                            trace::line(&format!("click reported: button {clicked}"));
                            dock.on_click(clicked);
                            if droiddock_scene::take_poisoned() {
                                trace::problem("the window's scene had to be recovered after a panic");
                            }
                        } else {
                            trace::line("a background job finished");
                            dock.finish_job();
                        }
                    }
                    // The guest's status is polled, not guessed: this is what notices a guest
                    // becoming reachable and writes the boot time down.
                    nwg::Event::OnTimerTick => {
                        dock.refresh_guest();
                        dock.refresh_notifications();
                        dock.paint_image_progress();
                        dock.paint_engine_progress();
                    }

                    _ => {}
                }
            },
        )
    };

    theme::apply(&dock.borrow().window);
    trace::line(&format!(
        "Run APKPC {} started from {}",
        env!("CARGO_PKG_VERSION"),
        std::env::current_exe()
            .map(|exe| exe.display().to_string())
            .unwrap_or_else(|_| String::from("an unknown folder"))
    ));
    dock.borrow().write_starter_settings();
    dock.borrow().refresh_all();
    trace::line("first page is up; waiting for a click");
    nwg::dispatch_thread_events();
    nwg::unbind_event_handler(&handler);
}

impl Dock {
    fn on_click(&self, handle: u32) {
        if handle == self.nav_apps {
            self.show(View::Apps);
        } else if handle == self.nav_store {
            self.show(View::Store);
        } else if handle == self.nav_settings {
            self.show(View::Settings);
        } else if handle == self.nav_updates {
            self.show(View::Updates);
        } else if handle == self.nav_notifications {
            self.show(View::Notifications);
            self.refresh_notifications();
        } else if handle == self.nav_about {
            self.show(View::About);
        } else if handle == self.btn_start {
            self.toggle_guest();
        } else if handle == self.btn_add_apk {
            self.add_apk();
        } else if handle == self.btn_open_app {
            self.open_selected_app();
        } else if handle == self.btn_own_window {
            self.open_own_window();
        } else if handle == self.btn_save_settings {
            self.save_settings();
        } else if handle == self.btn_store_import {
            self.load_catalogue();
        } else if handle == self.btn_store_search {
            self.search_store();
        } else if handle == self.btn_store_install {
            self.install_from_store();
        } else if handle == self.btn_check_engine {
            if self.jobs.is_busy() {
                self.message("Still working on the last download. Give it a moment.");
            } else {
                self.message("Getting the engine and adb. The window stays usable while they download.");
                if let Ok(mut slot) = self.engine_progress.lock() {
                    *slot = (0, 0);
                }
                self.jobs
                    .install(self.engine.paths().clone(), self.engine_progress.clone());
            }
        } else if handle == self.btn_get_image {
            if self.jobs.is_busy() {
                self.message("Still working on the last download. Give it a moment.");
            } else {
                self.message("Getting the Android image from the Bliss OS project. It is about two gigabytes, so this takes a while, and the window stays usable while it does.");
                if let Ok(mut slot) = self.image_progress.lock() {
                    *slot = (0, 0);
                }
                self.jobs
                    .fetch_image(self.root.join("images"), self.image_progress.clone());
            }
        } else if handle == self.btn_check_all {
            if self.jobs.is_busy() {
                self.message("Still working on the last download. Give it a moment.");
            } else {
                for (name, verdict, detail) in &self.check_lines {
                    crate::theme::set_text(*name, "");
                    crate::theme::set_text(*verdict, "");
                    crate::theme::set_text(*detail, "");
                }
                self.message("Checking every step, one at a time. The window stays usable while it runs.");
                let apk = self
                    .app_paths
                    .borrow()
                    .get(crate::theme::selected(self.apps_list).unwrap_or(usize::MAX))
                    .cloned();
                self.jobs.check_everything(
                    self.engine.paths().clone(),
                    self.root.join("images"),
                    apk,
                );
            }
        } else if handle == self.btn_repo {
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
        // The same check the boot path makes, so the footer cannot say the image is missing while
        // an image the engine would use is sitting in the images folder.
        let image = report
            .items
            .iter()
            .find(|item| item.id == "iso")
            .map(|item| item.state == droiddock_core::ItemState::Ok)
            .unwrap_or(false);
        crate::theme::set_text(self.footer_image, if image {
            "Image: found"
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
        // A label followed by nothing reads as a fault. On a machine with nothing installed there
        // is no version to print, so the line says that in words.
        let installed = if report.version.trim().is_empty() {
            String::from("Installed: nothing yet")
        } else {
            format!("Installed: {}", report.version)
        };
        crate::theme::set_text(self.txt_installed, &installed);
        // The same number as the footer, from the same rule, so the two can never disagree: what
        // is missing, not what is worth knowing. The items themselves, warnings included, are
        // listed further down this page in their own words.
        let open = report.missing_count();
        crate::theme::set_text(
            self.txt_offered,
            &format!("Offered: {open} {} still open", if open == 1 { "check" } else { "checks" }),
        );
        self.refresh_guest();
    }

    /// Guest state comes from the backend, never from a flag kept in the window.
    pub fn refresh_guest(&self) {
        let status = self.engine.status();
        let running = status.state != GuestState::NotRunning;
        crate::theme::set_label(
            self.btn_start,
            if running { "Stop Android" } else { "Start Android" },
        );
        crate::theme::set_text(self.footer_guest, match status.state {
            GuestState::Running => "Android is running",
            GuestState::Starting => "Android is starting",
            GuestState::Unreachable => "Android is not answering",
            GuestState::NotRunning => "Android is not running",
        });
        // While Android is starting, the backend line carries the clock. A number that changes is
        // the difference between waiting and thinking it has died, so it is written every tick,
        // and the sentence names the stage: adb not there, adb waiting, or reachable. It steps
        // aside while a download is running, because that line is the download's.
        let starting = status.state == GuestState::Starting;
        if starting && !self.jobs.is_busy() {
            self.message(status.detail.as_str());
        }
        // The one sentence worth keeping: how long the boot actually took, said once, at the
        // moment it stops starting.
        if status.state == GuestState::Running && self.was_starting.replace(false) {
            self.message(status.detail.as_str());
        }
        self.was_starting.set(starting);
        if status.state == GuestState::Unreachable && !self.complained.get() {
            self.complained.set(true);
            self.fail(status.detail.as_str());
        }
        if status.state == GuestState::Running {
            self.complained.set(false);
        }
        // The Apps line depends on whether Android is running, so it follows the guest.
        self.update_apps_note();
    }

    fn toggle_guest(&self) {
        let running = self.engine.status().state != GuestState::NotRunning;
        if running {
            // Stop is also where the state is saved. The guest is being put down anyway, and a
            // saved state is what makes the next Start seconds instead of minutes, which matters
            // most on a machine with no acceleration. Nothing is added to the window for it: the
            // sentence says what happened.
            let saved = match self.engine.save_state() {
                Ok(report) => report.detail.as_str().to_string(),
                Err(error) => error.sentence(),
            };
            match self.engine.stop() {
                Ok(()) => self.message(&format!("Android stopped. {saved}")),
                Err(error) => self.fail(&format!("{saved} {}", error.sentence())),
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
        // The footer is one line wide. A sentence with a second line is carrying detail for the
        // log, not for the window, so only the first line is shown here.
        let first = text.split('\n').next().unwrap_or(text);
        let kind = self.engine.kind().name();
        crate::theme::set_text(self.engine_label, &format!("Backend: {kind}    {first}"));
    }

    /// The same, for something that went wrong: it also goes in the log beside the exe.
    fn fail(&self, text: &str) {
        log_failure(&self.root, text);
        self.message(text);
    }

    /// Open the selected app inside the running guest, by its real package and launcher screen.
    fn open_selected_app(&self) {
        let Some(row) = crate::theme::selected(self.apps_list) else {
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
            Some(crate::jobs::Done::Image(Ok(sentence))) => {
                // Where the file went belongs in the log, where there is room for a path, rather
                // than in the footer, where a path would push the sentence off the edge.
                log_failure(&self.root, &format!("{} ({})", sentence, self.root.join("images").display()));
                self.message(&sentence);
                self.refresh_engine();
            }
            Some(crate::jobs::Done::Image(Err(why))) => {
                // The sentence already carries its own second lines: the reason, the path, the
                // count the writer made and the size on disk. The footer shows the first line.
                self.fail(&why);
            }
            Some(crate::jobs::Done::Checked(steps)) => {
                for (index, (name, verdict, detail)) in self.check_lines.iter().enumerate() {
                    match steps.get(index) {
                        Some(step) => {
                            crate::theme::set_text(*name, step.name);
                            crate::theme::set_text(*verdict, step.verdict());
                            crate::theme::set_text(*detail, &step.detail);
                        }
                        None => {
                            crate::theme::set_text(*name, "");
                            crate::theme::set_text(*verdict, "");
                            crate::theme::set_text(*detail, "");
                        }
                    }
                }
                let summary = droiddock_backends::check_summary(&steps).as_str().to_string();
                log_failure(&self.root, &format!("self-check: {summary}"));
                // The refresh writes the backend line itself, so it has to happen before the
                // sentence, or the sentence is replaced a moment after it is written.
                self.refresh_engine();
                self.message(&summary);
            }
            Some(crate::jobs::Done::Installed(Ok(sentence))) => {
                self.message(&sentence);
                self.refresh_engine();
            }
            Some(crate::jobs::Done::Installed(Err(sentence))) => {
                log_failure(&self.root, &sentence);
                self.fail(&sentence);
                self.refresh_engine();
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
        let query = crate::theme::field_value(self.txt_store_search);
        self.fill_store_list(&query);
    }

    fn fill_store_list(&self, query: &str) {
        let hits = self.store.borrow().search(query, 200);
        let mut rows: Vec<Vec<String>> = Vec::with_capacity(hits.len());
        for app in &hits {
            let size = if app.size >= 1_000_000 {
                format!("{:.1} MB", app.size as f64 / 1_000_000.0)
            } else {
                format!("{} KB", app.size / 1000)
            };
            rows.push(vec![app.name.clone(), app.version_name.clone(), size, app.summary.clone()]);
        }
        crate::theme::set_rows(self.store_list, rows);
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
        let Some(row) = crate::theme::selected(self.store_list) else {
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
        let Some(row) = crate::theme::selected(self.apps_list) else {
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
        // The size this app's window opens at, from what was chosen last time. A size that is
        // remembered but that Android will not take is said in the window, not swallowed: a
        // picture in the corner of a bigger window looks like a bug.
        let book = self.sizes();
        let (width, height) = book.get(&info.package);
        let mut size_note = String::new();
        if let Err(error) = self.engine.set_display_size(width, height) {
            size_note = format!(
                " Android would not switch to {}: {}",
                droiddock_core::window_size::name_of(width, height),
                error.sentence()
            );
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
        let sentence = crate::viewer::show(
            plan,
            &format!("{} - Run APKPC", info.package),
            &info.package,
            &book,
            &size_note,
        );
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

        self.take_apk(PathBuf::from(chosen));
    }

    /// The remembered window sizes, kept beside the engine's own settings.
    pub fn sizes(&self) -> droiddock_core::SizeBook {
        droiddock_core::SizeBook::new(self.root.join("engine").join("window-sizes.txt"))
    }

    /// Type what Windows has copied into the Android app that has focus.
    pub fn paste_from_windows(&self) {
        match crate::clipboard::text() {
            Ok(text) => {
                let characters = text.chars().count();
                match self.engine.type_text(&text) {
                    Ok(()) => self.message(&format!(
                        "Typed {characters} character(s) from the clipboard into Android."
                    )),
                    Err(error) => self.fail(&error.sentence()),
                }
            }
            Err(why) => self.fail(&why),
        }
    }

    /// APKs dropped on the window. Explorer hands over whatever was dragged, so a file that is not
    /// an APK is said out loud rather than quietly ignored.
    pub fn take_dropped(&self, files: Vec<String>) {
        let apks: Vec<PathBuf> = files
            .into_iter()
            .map(PathBuf::from)
            .filter(|path| droiddock_core::is_apk(path))
            .collect();
        if apks.is_empty() {
            self.message("That was not an APK. Drop an .apk file on the window, or press + Add APK.");
            return;
        }
        for source in apks {
            self.take_apk(source);
        }
    }

    /// Keep one APK in the apks folder and install it if Android is up. The same path the picker
    /// and a dropped file both use.
    fn take_apk(&self, source: PathBuf) {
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
        let mut rows: Vec<Vec<String>> = Vec::with_capacity(files.len());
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
            rows.push(vec![label, version, package, file]);
            self.app_paths.borrow_mut().push(path.clone());
        }
        crate::theme::set_rows(self.apps_list, rows);
        // A count of files in the folder, said that way. "1 installed" above a guest that is not
        // even running reads as an app already inside Android, which it is not.
        let count = files.len();
        crate::theme::set_text(
            self.txt_app_count,
            &format!("{count} {} in the folder", if count == 1 { "APK" } else { "APKs" }),
        );
        self.update_apps_note();
    }

    /// The line above the list. One place decides it, so it can never say there are no APKs while
    /// the table below shows one: that contradiction was on screen in his first run.
    pub fn update_apps_note(&self) {
        let running = self.engine.status().state != GuestState::NotRunning;
        let empty = apk_files(&self.root).is_empty();
        let note = if running {
            "Copy in Windows, click this window and press Ctrl+V to type it into the app in front in Android."
        } else if empty {
            "No APKs yet. Drop one on this window, or press + Add APK."
        } else {
            "Every APK in the apks folder is listed here. Drop another on the window to add it."
        };
        crate::theme::set_text(self.txt_apps_note, note);
    }

    pub fn load_settings(&self) {
        let config = Config::read(&self.root.join("engine").join("config.txt"));
        crate::theme::set_field_value(self.txt_memory, &config.memory_mb.to_string());
        crate::theme::set_field_value(self.txt_cores, &config.cores.to_string());
        crate::theme::set_field_value(self.txt_port, &config.port.to_string());
        crate::theme::set_text(self.txt_settings_hint, &format!(
            "The engine folder is {}.",
            self.engine.paths().home().display()
        ));
    }

    fn save_settings(&self) {
        match Config::validate(
            &crate::theme::field_value(self.txt_memory),
            &crate::theme::field_value(self.txt_cores),
            &crate::theme::field_value(self.txt_port),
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

    /// The first time the window opens on a machine, write the settings it should start from.
    ///
    /// The numbers come from the backend, which asks the machine what it can give. Leaving a
    /// constant there instead is how a guest ends up asked for more memory than the machine has,
    /// which looks like a slow boot rather than like a wrong number.
    pub fn write_starter_settings(&self) {
        let path = self.root.join("engine").join("config.txt");
        if path.exists() {
            return;
        }
        let Some(text) = self.engine.starter_settings() else { return };
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        match std::fs::write(&path, text) {
            Ok(()) => trace::line("wrote the first settings file for this machine"),
            Err(error) => trace::line(&format!("could not write the first settings file: {error}")),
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
    /// Say how far the image download has got. A two gigabyte download with nothing on screen
    /// looks like a window that has stopped working.
    pub fn paint_image_progress(&self) {
        if !self.jobs.is_busy() {
            return;
        }
        let Ok(slot) = self.image_progress.lock() else {
            return;
        };
        let (got, total) = *slot;
        if got == 0 {
            return;
        }
        let mib = |bytes: u64| bytes / (1024 * 1024);
        let sentence = if total > 0 {
            format!(
                "Getting the Android image: {} of {} MB, and it is checked before it is kept.",
                mib(got),
                mib(total)
            )
        } else {
            format!("Getting the Android image: {} MB so far.", mib(got))
        };
        drop(slot);
        self.message(&sentence);
    }

    /// The same for the engine and adb. The engine is the big one and it comes from the product's
    /// own address, so a silent window during it would look exactly like a failure.
    pub fn paint_engine_progress(&self) {
        if !self.jobs.is_busy() {
            return;
        }
        let Ok(slot) = self.engine_progress.lock() else {
            return;
        };
        let (got, total) = *slot;
        if got == 0 {
            return;
        }
        let mib = |bytes: u64| bytes / (1024 * 1024);
        let sentence = if total > 0 {
            format!(
                "Getting the engine: {} of {} MB. If it stops, it carries on from where it stopped.",
                mib(got),
                mib(total)
            )
        } else {
            format!(
                "Getting the engine: {} MB so far. If it stops, it carries on from where it stopped.",
                mib(got)
            )
        };
        drop(slot);
        self.message(&sentence);
    }

    /// Read what Android is showing, but only while its page is the one being looked at: a poll
    /// nobody can see is a subprocess every five seconds for nothing.
    pub fn refresh_notifications(&self) {
        if self.showing.get() != View::Notifications {
            return;
        }
        let text = match self.engine.notifications() {
            Ok(found) if found.is_empty() => {
                vec![String::from("Nothing is showing right now.")]
            }
            Ok(found) => found.iter().map(|notice| notice.line()).collect(),
            Err(error) => vec![error.sentence().to_string()],
        };
        for (index, line) in self.notification_lines.iter().enumerate() {
            let body = text.get(index).cloned().unwrap_or_default();
            crate::theme::set_text(*line, &body);
        }
    }

    pub fn show(&self, view: View) {
        self.showing.set(view);
        let page = match view {
            View::Apps => 0u8,
            View::Store => 1,
            View::Settings => 2,
            View::Updates => 3,
            View::Notifications => 4,
            View::About => 5,
        };
        // One call. The scene shows everything that belongs to this page - its text, its buttons,
        // its fields and its table - and lights the matching sidebar entry. There is no second list
        // of controls to keep in step, which is what went wrong twice: the page changed and the
        // things on it did not.
        crate::theme::show_page(page);
    }
}

#[cfg(windows)]
fn open_in_browser(url: &str) {
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", url])
        .spawn();
}
