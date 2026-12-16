//! Work that must not hold the window.
//!
//! A catalogue is tens of megabytes and an APK can be any size, so both are fetched on a thread of
//! their own. The thread owns the fetcher; the window owns everything else. When the thread is
//! done it leaves its result in one slot and taps the window on the shoulder with a notice, and the
//! window picks it up in its own event loop. Nothing here decides what a result means.

use droiddock_core::EnginePaths;
use droiddock_store::{App, Fetch};
use native_windows_gui as nwg;
use std::sync::{Arc, Mutex};

/// What the thread finished with.
pub enum Done {
    Catalogue(Result<Vec<u8>, String>),
    Apk(App, Result<Vec<u8>, String>),
    /// The engine and adb, in place or not. A sentence either way: what is there, or what is not.
    Installed(Result<String, String>),
    /// The Android image, which is two gigabytes and takes as long as it takes.
    Image(Result<String, String>),
    /// Every step of the self-check, in order.
    Checked(Vec<droiddock_backends::CheckStep>),
}

struct Slot {
    busy: bool,
    done: Option<Done>,
}

/// The one slot between the window and whatever it has running.
#[derive(Clone)]
pub struct Jobs {
    slot: Arc<Mutex<Slot>>,
    notice: nwg::NoticeSender,
}

impl Jobs {
    pub fn new(window: &nwg::Window) -> Self {
        let mut notice = nwg::Notice::default();
        nwg::Notice::builder()
            .parent(window)
            .build(&mut notice)
            .expect("notice for background work");
        Self {
            slot: Arc::new(Mutex::new(Slot { busy: false, done: None })),
            notice: notice.sender(),
        }
    }

    pub fn is_busy(&self) -> bool {
        self.slot.lock().map(|slot| slot.busy).unwrap_or(false)
    }

    fn start(&self, work: impl FnOnce() -> Done + Send + 'static) {
        if let Ok(mut slot) = self.slot.lock() {
            slot.busy = true;
            slot.done = None;
        }
        let slot = self.slot.clone();
        let notice = self.notice.clone();
        std::thread::spawn(move || {
            let finished = work();
            if let Ok(mut held) = slot.lock() {
                held.done = Some(finished);
                held.busy = false;
            }
            notice.notice();
        });
    }

    /// The catalogue, fetched in the background.
    pub fn fetch_catalogue(&self) {
        self.start(|| {
            let mut fetch = droiddock_store::net::WinHttp;
            Done::Catalogue(fetch.get(droiddock_store::CATALOGUE_URL))
        });
    }

    /// One APK, fetched in the background.
    pub fn fetch_apk(&self, app: App) {
        let url = app.apk_url();
        self.start(move || {
            let mut fetch = droiddock_store::net::WinHttp;
            let bytes = fetch.get(&url);
            Done::Apk(app, bytes)
        });
    }

    /// The engine and adb. Google's platform-tools is several megabytes and the engine is tens, so
    /// this runs on a thread of its own: a window that stops answering while it works looks broken.
    pub fn install(
        &self,
        paths: EnginePaths,
        progress: std::sync::Arc<std::sync::Mutex<(u64, u64)>>,
    ) {
        self.start(move || {
            let engine = droiddock_backends::chosen(paths);
            Done::Installed(match engine.install(&mut |got, total| {
                if let Ok(mut slot) = progress.lock() {
                    *slot = (got, total);
                }
            }) {
                Ok(report) => Ok(report.detail.as_str().to_string()),
                Err(error) => Err(error.sentence()),
            })
        });
    }

    /// The Android image, from the project that publishes it, checked against its checksum.
    ///
    /// Two gigabytes with no sign of life looks like a hang, so the bytes are counted into a slot
    /// the window paints while the download runs.
    pub fn fetch_image(
        &self,
        images: std::path::PathBuf,
        progress: std::sync::Arc<std::sync::Mutex<(u64, u64)>>,
    ) {
        self.start(move || {
            let mut fetch = droiddock_store::net::WinHttp;
            Done::Image(droiddock_backends::fetch_image(
                &mut fetch,
                &images,
                &mut |got, total| {
                    if let Ok(mut slot) = progress.lock() {
                        *slot = (got, total);
                    }
                },
            ))
        });
    }

    /// Every step of the self-check, on a thread so the window keeps answering while adb works.
    pub fn check_everything(
        &self,
        paths: EnginePaths,
        images: std::path::PathBuf,
        apk: Option<std::path::PathBuf>,
    ) {
        self.start(move || {
            let engine = droiddock_backends::chosen(paths);
            Done::Checked(droiddock_backends::self_check(engine.as_ref(), &images, apk.as_deref()))
        });
    }

    /// Whatever is ready, once.
    pub fn take(&self) -> Option<Done> {
        self.slot.lock().ok().and_then(|mut slot| slot.done.take())
    }
}
