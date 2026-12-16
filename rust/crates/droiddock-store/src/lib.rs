//! The Store.
//!
//! One catalogue and no others: F-Droid, whose apps are free software and may be handed on. The
//! index is fetched once and kept beside the app; an APK is only installed after its SHA-256
//! matches the one the index published, so a half-finished download cannot reach the guest.
//!
//! An app that is not in that catalogue is never downloaded from anywhere else. The Store says so
//! in one sentence and gives the address of the vendor's own page, which the person opens in their
//! own browser. Nothing is mirrored, and nothing is bundled.

pub mod catalogue;
pub mod net;

pub use catalogue::{App, Catalogue, CATALOGUE_URL, REPO_BASE};

use droiddock_core::{Engine, EngineError};
use std::path::{Path, PathBuf};

/// What a continued download actually did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Continued {
    /// Where the server began. Equal to the offset asked for when it honoured the range, 0 when it
    /// ignored it and sent the whole file again.
    pub started_at: u64,
    /// How many bytes this attempt sent.
    pub written: u64,
    /// How big the server says the whole file is, when it said.
    pub total: Option<u64>,
}

impl Continued {
    /// Everything in the file now: what was there before this attempt, plus what it sent.
    pub fn bytes_in_file(&self) -> u64 {
        self.started_at + self.written
    }
}

/// Anything that can fetch a URL. The real one is WinHTTP; a test supplies its own.
pub trait Fetch {
    /// The whole body, or a sentence explaining why not.
    fn get(&mut self, url: &str) -> Result<Vec<u8>, String>;

    /// The same body written straight to a file, for the things too big to hold in memory. Returns
    /// how many bytes were written. A fetcher that cannot do this says so rather than trying.
    /// `progress` is told how many bytes have arrived and how many there are in total, with 0 for
    /// the total when the server did not say. A download of two gigabytes with no sign of life
    /// looks like a hang, and that is what this is for.
    fn get_to(
        &mut self,
        url: &str,
        path: &std::path::Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<u64, String> {
        let _ = (url, path, progress);
        Err(String::from("this fetcher cannot write a download to a file"))
    }

    /// Continue a file that is already partway there, asking the server for the rest of it.
    ///
    /// `from` is how many bytes the file already holds. The answer says where the server actually
    /// began, how many bytes it sent, and how big it says the whole file is. A fetcher that cannot
    /// do this says so rather than starting over silently, because a caller that appends a whole
    /// file to a part file gets a corrupt image.
    ///
    /// Two gigabytes is not a download anybody should have to make twice: a connection that stops
    /// at 1900 MB has to be able to carry on from there.
    fn resume_to(
        &mut self,
        url: &str,
        path: &std::path::Path,
        from: u64,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<Continued, String> {
        let _ = (url, path, from, progress);
        Err(String::from("this fetcher cannot continue a download that stopped"))
    }
}

/// The Store, holding whatever catalogue has been read so far.
pub struct Store {
    cache: PathBuf,
    catalogue: Option<Catalogue>,
}

impl Store {
    pub fn new(cache: PathBuf) -> Self {
        Self { cache, catalogue: None }
    }

    /// Read the catalogue from disk if it is there, so the Store works before any download.
    pub fn from_cache(&mut self) -> Option<usize> {
        let text = std::fs::read_to_string(&self.cache).ok()?;
        let catalogue = Catalogue::parse(&text).ok()?;
        let count = catalogue.len();
        self.catalogue = Some(catalogue);
        Some(count)
    }

    /// Fetch the catalogue and keep it. The file is replaced only once it has parsed, so a broken
    /// download never destroys the copy that was working.
    pub fn refresh(&mut self, fetch: &mut dyn Fetch) -> Result<usize, String> {
        let body = fetch.get(CATALOGUE_URL)?;
        let text = String::from_utf8(body)
            .map_err(|_| "The catalogue came back as bytes that are not text.".to_string())?;
        let catalogue = Catalogue::parse(&text)?;
        let count = catalogue.len();
        if let Some(parent) = self.cache.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&self.cache, text.as_bytes());
        self.catalogue = Some(catalogue);
        Ok(count)
    }

    /// Take a catalogue that was fetched elsewhere: parse it, keep it, and say how many apps.
    /// The file is only replaced once the new one has parsed.
    pub fn accept(&mut self, body: &[u8]) -> Result<usize, String> {
        let text = String::from_utf8(body.to_vec())
            .map_err(|_| "The catalogue came back as bytes that are not text.".to_string())?;
        let catalogue = Catalogue::parse(&text)?;
        let count = catalogue.len();
        if let Some(parent) = self.cache.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&self.cache, text.as_bytes());
        self.catalogue = Some(catalogue);
        Ok(count)
    }

    pub fn is_ready(&self) -> bool {
        self.catalogue.is_some()
    }

    pub fn len(&self) -> usize {
        self.catalogue.as_ref().map(|c| c.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Search what is loaded. Empty query means the whole catalogue, in name order.
    pub fn search(&self, query: &str, limit: usize) -> Vec<App> {
        match &self.catalogue {
            Some(catalogue) => catalogue.search(query, limit),
            None => Vec::new(),
        }
    }

    /// Check a downloaded APK and hand it to the engine. The file stays in `apks` so the person can
    /// install it again or move it, and so a failed install is not a lost download.
    pub fn install_downloaded(
        &self,
        app: &App,
        bytes: &[u8],
        engine: &dyn Engine,
        apks: &Path,
    ) -> Result<PathBuf, EngineError> {
        catalogue::verify(bytes, &app.sha256).map_err(|why| {
            EngineError::refused(format!(
                "The download of {} did not match the fingerprint the catalogue published ({why}), so it was thrown away and nothing was installed.",
                app.name
            ))
        })?;
        std::fs::create_dir_all(apks).ok();
        let path = apks.join(&app.apk_name);
        std::fs::write(&path, bytes).map_err(|why| {
            EngineError::refused(format!("{} could not be saved beside the app: {why}", app.name))
        })?;
        engine.install_apk(&path)?;
        Ok(path)
    }

    /// Download one app, check it, and hand it to the engine.
    pub fn install(
        &self,
        app: &App,
        fetch: &mut dyn Fetch,
        engine: &dyn Engine,
        apks: &Path,
    ) -> Result<PathBuf, EngineError> {
        let bytes = fetch.get(&app.apk_url()).map_err(|why| {
            EngineError::refused(format!(
                "{} could not be downloaded: {why}. Nothing was installed.",
                app.name
            ))
        })?;
        catalogue::verify(&bytes, &app.sha256).map_err(|why| {
            EngineError::refused(format!(
                "The download of {} did not match the fingerprint the catalogue published ({why}), so it was thrown away and nothing was installed.",
                app.name
            ))
        })?;
        std::fs::create_dir_all(apks).ok();
        let path = apks.join(&app.apk_name);
        std::fs::write(&path, &bytes).map_err(|why| {
            EngineError::refused(format!("{} could not be saved beside the app: {why}", app.name))
        })?;
        engine.install_apk(&path)?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = r#"{
      "repo": {"name": "F-Droid", "address": "https://f-droid.org/repo"},
      "packages": [
        {"packageName": "org.example.notes", "name": "Notes", "summary": "Plain notes",
         "versionName": "1.2", "versionCode": 12, "apkName": "org.example.notes_12.apk",
         "hash": "0000000000000000000000000000000000000000000000000000000000000000", "size": 1234},
        {"packageName": "org.example.timer", "name": "Timer", "summary": "A kitchen timer",
         "versionName": "0.3", "versionCode": 3, "apkName": "org.example.timer_3.apk",
         "hash": "0000000000000000000000000000000000000000000000000000000000000000", "size": 999}
      ],
      "apps": []
    }"#;

    struct Scripted(Vec<u8>);
    impl Fetch for Scripted {
        fn get(&mut self, _url: &str) -> Result<Vec<u8>, String> {
            Ok(self.0.clone())
        }
    }

    struct Offline;
    impl Fetch for Offline {
        fn get(&mut self, _url: &str) -> Result<Vec<u8>, String> {
            Err("there is no network here".to_string())
        }
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("runapkpc-store-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_catalogue_is_read_and_can_be_searched() {
        let mut store = Store::new(temp("search").join("index-v1.json"));
        let count = store.refresh(&mut Scripted(INDEX.as_bytes().to_vec())).unwrap();
        assert_eq!(count, 2);
        assert!(store.is_ready());
        let hits = store.search("timer", 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].package, "org.example.timer");
        assert_eq!(hits[0].apk_name, "org.example.timer_3.apk");
    }

    #[test]
    fn the_catalogue_survives_a_restart() {
        let dir = temp("cache");
        let cache = dir.join("index-v1.json");
        Store::new(cache.clone()).refresh(&mut Scripted(INDEX.as_bytes().to_vec())).unwrap();
        let mut reopened = Store::new(cache);
        assert_eq!(reopened.from_cache(), Some(2));
    }

    #[test]
    fn a_failed_refresh_leaves_the_old_catalogue_alone() {
        let dir = temp("stale");
        let cache = dir.join("index-v1.json");
        let mut store = Store::new(cache.clone());
        store.refresh(&mut Scripted(INDEX.as_bytes().to_vec())).unwrap();
        assert!(store.refresh(&mut Offline).is_err());
        let kept = std::fs::read_to_string(&cache).unwrap();
        assert!(kept.contains("org.example.notes"));
    }

    #[test]
    fn a_download_that_does_not_match_its_hash_is_thrown_away() {
        let dir = temp("hash");
        let engine = droiddock_core::FakeEngine::new(droiddock_core::EnginePaths::new(
            dir.join("engine"),
            dir.join("images"),
        ));
        let mut store = Store::new(dir.join("index-v1.json"));
        store.refresh(&mut Scripted(INDEX.as_bytes().to_vec())).unwrap();
        let app = store.search("notes", 1).remove(0);
        let error = store
            .install(&app, &mut Scripted(b"not the real apk".to_vec()), &engine, &dir.join("apks"))
            .unwrap_err();
        let sentence = error.sentence();
        assert!(sentence.contains("did not match"), "{sentence}");
        assert!(!dir.join("apks").join(&app.apk_name).exists());
    }
}
