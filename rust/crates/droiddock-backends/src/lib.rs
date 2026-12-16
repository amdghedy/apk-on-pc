//! Backend selection.
//!
//! This is the only crate that names a concrete engine, which is why the window can depend on
//! `droiddock-backends` and `droiddock-core` alone. `cargo tree -p droiddock-app` must not list
//! `droiddock-qemu`; a test in `tests/no_qemu_in_app.rs` checks that from the manifests.

use droiddock_core::engine::{Engine, EngineKind};
use droiddock_core::EnginePaths;
use droiddock_native::NativeEngine;
use droiddock_qemu::QemuEngine;

/// Environment variable that picks the backend. There is no picker in the window yet.
pub const CHOICE_ENV: &str = "DROIDDOCK_ENGINE";

/// Build the backend named by `kind`.
pub fn by_kind(kind: EngineKind, paths: EnginePaths) -> Box<dyn Engine> {
    match kind {
        EngineKind::Qemu => Box::new(QemuEngine::for_product(paths)),
        EngineKind::Native => Box::new(NativeEngine::new(paths)),
    }
}

/// The backend to use: whatever `DROIDDOCK_ENGINE` names, otherwise the bundled emulator.
pub fn chosen_kind() -> EngineKind {
    std::env::var(CHOICE_ENV)
        .ok()
        .and_then(|text| EngineKind::parse(&text))
        .unwrap_or(EngineKind::Qemu)
}

/// Build the backend the environment asks for.
/// One line of the self-check, as the window shows it. The type lives with the engine that fills
/// it in, and the window only ever sees this.
pub use droiddock_qemu::selfcheck::Step as CheckStep;

/// Run the whole self-check. Behind this function so the window stays ignorant of which engine is
/// underneath it, the same rule that keeps the app off the engine crates.
pub fn self_check(
    engine: &dyn Engine,
    images: &std::path::Path,
    apk: Option<&std::path::Path>,
) -> Vec<CheckStep> {
    droiddock_qemu::selfcheck::run(engine, images, apk)
}

/// The one sentence under the check lines.
pub fn check_summary(steps: &[CheckStep]) -> droiddock_core::Message {
    droiddock_qemu::selfcheck::summary(steps)
}

/// Fetch the Android image, verified against the checksum its project publishes.
pub fn fetch_image(
    fetch: &mut dyn droiddock_store::Fetch,
    images: &std::path::Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<String, String> {
    droiddock_qemu::image::fetch_image(
        fetch,
        images,
        &droiddock_qemu::image::Wanted::bliss(),
        progress,
    )
}

pub fn chosen(paths: EnginePaths) -> Box<dyn Engine> {
    by_kind(chosen_kind(), paths)
}

/// Can an app be shown in its own Windows window on this machine?
///
/// Two things have to be true: the decoder has to be there, and the streaming path has to be
/// wired. Today only the first is answered, so this reports the sentence the window should show
/// rather than a silent downgrade.
pub fn per_app_window() -> Result<(), String> {
    if droiddock_mf::available() {
        Ok(())
    } else {
        Err(droiddock_mf::unavailable_reason())
    }
}

/// The real link for one app's frames, built from the plan the window carries. Only this crate
/// knows that a link is adb and a socket.
pub fn stream_link(plan: &droiddock_core::StreamPlan) -> Box<dyn droiddock_stream::Link> {
    Box::new(droiddock_qemu::link::AdbLink::for_product(
        Box::new(droiddock_qemu::system::RealSystem),
        plan.adb.clone(),
        plan.port,
    ))
}

/// A decoder for the per-app window, or the sentence explaining why there is none.
pub fn decoder(width: u32, height: u32, fps: u32) -> Result<Box<dyn droiddock_stream::Decoder>, String> {
    #[cfg(windows)]
    {
        let inner = droiddock_mf::mf_raw::RawDecoder::open(width, height, fps)
            .map_err(|error| error.sentence())?;
        Ok(Box::new(WindowsDecoder { inner }))
    }
    #[cfg(not(windows))]
    {
        let _ = (width, height, fps);
        Err("this build was not made for Windows".to_string())
    }
}

/// The Media Foundation decoder, presented as the stream crate's decoder: NV12 in, BGRA out,
/// because the window blits a 32-bit bitmap.
#[cfg(windows)]
struct WindowsDecoder {
    inner: droiddock_mf::mf_raw::RawDecoder,
}

#[cfg(windows)]
impl droiddock_stream::Decoder for WindowsDecoder {
    fn decode(&mut self, sample: &[u8]) -> Result<Vec<droiddock_stream::Picture>, String> {
        use droiddock_mf::VideoDecoder as _;
        let frames = self.inner.decode(sample, false).map_err(|error| error.sentence())?;
        Ok(frames
            .into_iter()
            .map(|frame| droiddock_stream::Picture {
                width: frame.width,
                height: frame.height,
                pixels: droiddock_mf::nv12::to_bgra(&frame.nv12, frame.width, frame.height),
            })
            .collect())
    }
}

/// Every backend this build can offer, for a future picker.
pub fn available() -> Vec<EngineKind> {
    vec![EngineKind::Qemu, EngineKind::Native]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths() -> EnginePaths {
        EnginePaths::new("/tmp/droiddock-backends", "/tmp/droiddock-backends/images")
    }

    #[test]
    fn either_backend_can_be_built_and_reports_itself() {
        assert_eq!(by_kind(EngineKind::Qemu, paths()).kind(), EngineKind::Qemu);
        assert_eq!(by_kind(EngineKind::Native, paths()).kind(), EngineKind::Native);
    }

    #[test]
    fn the_native_backend_answers_through_the_trait_and_refuses_to_boot() {
        let engine = by_kind(EngineKind::Native, paths());
        let report = engine.probe();
        assert_eq!(report.kind, EngineKind::Native);
        assert!(!engine.capabilities().boot);
        assert!(engine.boot().is_err());
    }

    #[test]
    fn both_backends_are_offered() {
        assert_eq!(available(), vec![EngineKind::Qemu, EngineKind::Native]);
    }
}
