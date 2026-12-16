//! The check that has to be enough on its own.
//!
//! When this runs on somebody else's PC for the first time, its screen is the only report that
//! comes back. So every step is named in plain words, says whether it passed, and carries the
//! failing step's own error text beside it rather than a code or a hint to read a log.

use crate::image;
use droiddock_core::engine::{Engine, GuestState};
use droiddock_core::{ItemState, Message};
use std::path::Path;

/// One line of the check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// What was being checked, in words a person reads: "Android image".
    pub name: &'static str,
    /// Whether it passed.
    pub ok: bool,
    /// What was found, and when it failed, what the failing part said itself.
    pub detail: String,
    /// True when the step could not be tried at all, so a red line is not read as a fault.
    pub skipped: bool,
}

impl Step {
    fn pass(name: &'static str, detail: impl Into<String>) -> Self {
        Self { name, ok: true, detail: detail.into(), skipped: false }
    }

    fn fail(name: &'static str, detail: impl Into<String>) -> Self {
        Self { name, ok: false, detail: detail.into(), skipped: false }
    }

    fn skipped(name: &'static str, detail: impl Into<String>) -> Self {
        Self { name, ok: false, detail: detail.into(), skipped: true }
    }

    /// The verdict, in one word a person reads without decoding anything.
    pub fn verdict(&self) -> &'static str {
        if self.ok {
            "ok"
        } else if self.skipped {
            "not tried"
        } else {
            "FAILED"
        }
    }

    /// One line for the window, without any decoration a person has to decode.
    pub fn line(&self) -> String {
        let mark = if self.ok {
            "ok"
        } else if self.skipped {
            "not tried"
        } else {
            "FAILED"
        };
        format!("{:<22} {:<9} {}", self.name, mark, self.detail)
    }
}

/// Run every step against a real engine, in the order the app needs them.
///
/// `apk` is the app to try installing and starting. Without one the last two steps say so instead
/// of pretending to be red.
pub fn run(engine: &dyn Engine, images: &Path, apk: Option<&Path>) -> Vec<Step> {
    let mut steps = Vec::new();
    let report = engine.probe();
    let item = |id: &str| report.items.iter().find(|item| item.id == id);

    // 1. The engine: the emulator itself.
    match item("qemushare") {
        Some(found) if found.state == ItemState::Ok => {
            steps.push(Step::pass("The emulator", format!("{} is in place", found.detail)))
        }
        Some(found) => steps.push(Step::fail(
            "The emulator",
            format!("{}. Press Get or repair the engine on this page.", found.detail),
        )),
        None => steps.push(Step::fail("The emulator", "the engine did not report on itself")),
    }

    // 2. adb: the tool that talks to Android.
    match item("adb") {
        Some(found) if found.state == ItemState::Ok => {
            steps.push(Step::pass("adb", format!("found at {}", found.detail)))
        }
        Some(found) => steps.push(Step::fail(
            "adb",
            format!("{}. Press Get or repair the engine on this page.", found.detail),
        )),
        None => steps.push(Step::fail("adb", "the engine did not report on adb")),
    }

    // 3. The image, and whether it is the file whose checksum is published.
    match item("iso") {
        Some(found) if found.state == ItemState::Ok => {
            let path = images.join(&found.detail);
            let wanted = image::Wanted::bliss();
            let detail = if path.file_name().and_then(|name| name.to_str()) == Some(&wanted.name) {
                if image::is_the_wanted_file(&path, &wanted) {
                    format!("{} and it matches the published SHA-256", found.detail)
                } else {
                    format!(
                        "{} but it does not match the published SHA-256, so it is not the download this app makes",
                        found.detail
                    )
                }
            } else {
                format!("{} (a file you supplied, so its checksum is not checked)", found.detail)
            };
            steps.push(Step::pass("Android image", detail));
        }
        Some(found) => steps.push(Step::fail(
            "Android image",
            format!("{}. Press Get the Android image on this page.", found.detail),
        )),
        None => steps.push(Step::fail("Android image", "the engine did not report on the image")),
    }

    // 4. The guest: running, and answering adb rather than merely alive.
    let status = engine.status();
    match status.state {
        GuestState::Running => steps.push(Step::pass("Android running", status.detail.as_str())),
        GuestState::NotRunning => steps.push(Step::fail(
            "Android running",
            "Android is not running. Press Start Android and run this check again.",
        )),
        GuestState::Starting => steps.push(Step::fail(
            "Android running",
            format!("{} Wait for it, then run this check again.", status.detail.as_str()),
        )),
        GuestState::Unreachable => steps.push(Step::fail(
            "Android running",
            format!(
                "{} The guest is alive but not answering adb, which is where installs and app starts stop.",
                status.detail.as_str()
            ),
        )),
    }

    // 5 and 6. The two steps that need an app to try.
    let Some(apk) = apk else {
        steps.push(Step::skipped(
            "Installing an app",
            "no app was chosen, so this was not tried. Add an APK and run the check again.",
        ));
        steps.push(Step::skipped("Starting an app", "nothing was installed to start."));
        return steps;
    };

    match engine.install_apk(apk) {
        Ok(report) => steps.push(Step::pass("Installing an app", report.detail.as_str())),
        Err(error) => {
            steps.push(Step::fail("Installing an app", error.sentence()));
            steps.push(Step::skipped(
                "Starting an app",
                "nothing was installed, so there was nothing to start.",
            ));
            return steps;
        }
    }

    match droiddock_core::apk::read_apk(apk) {
        Ok(info) => match engine.open_app(&info.package, &info.launch_activity) {
            Ok(()) => steps.push(Step::pass(
                "Starting an app",
                format!("Android was asked to open {}", info.package),
            )),
            Err(error) => steps.push(Step::fail("Starting an app", error.sentence())),
        },
        Err(error) => steps.push(Step::fail(
            "Starting an app",
            format!("the APK's manifest could not be read: {error}"),
        )),
    }

    steps
}

/// Everything the check found, as one sentence for the line under the pages.
pub fn summary(steps: &[Step]) -> Message {
    let failed: Vec<&Step> = steps.iter().filter(|step| !step.ok && !step.skipped).collect();
    if failed.is_empty() {
        let skipped = steps.iter().filter(|step| step.skipped).count();
        return Message::new(&if skipped == 0 {
            String::from("Every step passed.")
        } else {
            format!("Every step that could be tried passed. {skipped} were not tried.")
        });
    }
    let first = failed[0];
    let mut sentence = format!("{} failed: {}", first.name, first.detail);
    // The status line is one line wide, and the step above already carries the whole finding.
    if sentence.chars().count() > 110 {
        sentence = sentence.chars().take(107).collect::<String>() + "...";
    }
    Message::new(&sentence)
}
