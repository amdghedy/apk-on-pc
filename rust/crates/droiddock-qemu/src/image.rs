//! The Android image: the one file the app cannot make for itself.
//!
//! Two gigabytes of somebody else's operating system. It is not in the repository and it never
//! will be, so the app fetches it from the project's own published address, checked against the
//! checksum that project publishes beside it, and kept only if the bytes match. The fetching and
//! the checking are `crate::download`'s job, shared with the engine: both are large files that are
//! useless unless they are exactly right.
//!
//! The checksum protects against a truncated download and against a mirror serving something
//! else. It cannot protect against the upstream project's own account being compromised, because
//! the checksum comes from the same account. That is the same trust the F-Droid catalogue gets,
//! and it is stated here rather than implied.

use crate::download::{self, Fetched};
use droiddock_store::Fetch;
use std::path::{Path, PathBuf};

pub use crate::download::{is_the_wanted_file, sha256_of, sha256_of_bytes, Wanted};

/// The image this app knows about: Bliss OS, the build the project was written against.
pub const IMAGE_NAME: &str = "Bliss-v15.9.2-x86_64-OFFICIAL-foss-20241011.iso";
pub const IMAGE_URL: &str = "https://downloads.sourceforge.net/project/blissos-x86/Official/BlissOS15/FOSS/Generic/Bliss-v15.9.2-x86_64-OFFICIAL-foss-20241011.iso";
pub const IMAGE_SHA256: &str = "686d53f5f270ac2924430a88f9fb94085936a45fcff849044fade792fa39739b";
pub const IMAGE_BYTES: u64 = 2_019_557_376;

/// Where a person can look at the project's own page, for the release notes and the checksum file.
pub const IMAGE_PAGE: &str =
    "https://sourceforge.net/projects/blissos-x86/files/Official/BlissOS15/FOSS/Generic/";

/// The button that fetches it, named in the sentence that says what to do next.
pub const IMAGE_BUTTON: &str = "Get the Android image";

impl Wanted {
    /// The image this app ships knowledge of.
    pub fn bliss() -> Self {
        Self {
            url: String::from(IMAGE_URL),
            name: String::from(IMAGE_NAME),
            sha256: String::from(IMAGE_SHA256),
            bytes: IMAGE_BYTES,
        }
    }
}

/// Fetch the image into `folder`, keeping it only if it is the published one.
pub fn fetch_image(
    fetch: &mut dyn Fetch,
    folder: &Path,
    wanted: &Wanted,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<String, String> {
    let Fetched { already_there, .. } =
        download::fetch_verified(fetch, folder, wanted, IMAGE_BUTTON, progress)?;
    Ok(String::from(if already_there {
        "The image was already here and it matches its checksum."
    } else {
        "The image is in place and its SHA-256 matches the published one."
    }))
}

/// The folder the engine looks in for an image.
pub fn images_folder(root: &Path) -> PathBuf {
    root.join("images")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_fetch::ScriptedFetch;

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("dd-image-{name}"));
        let _ = std::fs::remove_dir_all(&path);
        path
    }

    fn wanted_for(bytes: &[u8]) -> Wanted {
        Wanted {
            url: String::from("https://example.invalid/image.iso"),
            name: String::from("image.iso"),
            sha256: crate::image::sha256_of_bytes(bytes),
            bytes: bytes.len() as u64,
        }
    }

    #[test]
    fn the_download_reports_how_far_it_has_got_while_it_runs() {
        let folder = folder("progress");
        let bytes = vec![7u8; 4096];
        let wanted = wanted_for(&bytes);
        let mut fetch = ScriptedFetch::new().with_file_bytes(&bytes);
        let mut seen: Vec<(u64, u64)> = Vec::new();

        fetch_image(&mut fetch, &folder, &wanted, &mut |got, total| seen.push((got, total)))
            .expect("it should be kept");

        assert_eq!(seen.first().map(|(got, _)| *got), Some(2048), "half way: {seen:?}");
        assert_eq!(seen.last(), Some(&(4096, 4096)), "the last word is the whole file: {seen:?}");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn an_image_that_matches_its_checksum_is_kept() {
        let folder = folder("good");
        let bytes = b"pretend this is two gigabytes".to_vec();
        let wanted = wanted_for(&bytes);
        let mut fetch = ScriptedFetch::new().with_file_bytes(&bytes);

        let sentence = fetch_image(&mut fetch, &folder, &wanted, &mut |_, _| {})
            .expect("it should be kept");
        assert!(sentence.contains("SHA-256 matches"), "{sentence}");
        assert!(folder.join("image.iso").exists());
        assert!(!folder.join("image.iso.part").exists(), "the part file must be gone");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_download_that_stops_keeps_what_arrived_and_says_where_it_stopped() {
        let folder = folder("stopped");
        let wanted = wanted_for(&vec![7u8; 4096]);
        let mut fetch = ScriptedFetch::new()
            .with_error("the download from example.invalid stopped part way through");

        let error = fetch_image(&mut fetch, &folder, &wanted, &mut |_, _| {}).unwrap_err();
        // The sentence the footer shows, then the reason and the path, which are for the log.
        let first = error.lines().next().unwrap();
        assert!(first.starts_with("Get the Android image stopped at "), "{error}");
        assert!(error.contains("Why: "), "{error}");
        assert!(error.contains("Path: "), "{error}");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// A download whose file is taken away while it runs: the case that cost him two gigabytes.
    struct Vanish {
        bytes: Vec<u8>,
        path: PathBuf,
    }

    impl Fetch for Vanish {
        fn get(&mut self, _url: &str) -> Result<Vec<u8>, String> {
            Err(String::from("unused"))
        }

        fn get_to(
            &mut self,
            _url: &str,
            path: &Path,
            progress: &mut dyn FnMut(u64, u64),
        ) -> Result<u64, String> {
            use std::io::Write;
            let mut file = std::fs::File::create(path).unwrap();
            let half = self.bytes.len() / 2;
            file.write_all(&self.bytes[..half]).unwrap();
            progress(half as u64, self.bytes.len() as u64);
            let _ = std::fs::remove_file(&self.path);
            file.write_all(&self.bytes[half..]).unwrap();
            progress(self.bytes.len() as u64, self.bytes.len() as u64);
            Ok(self.bytes.len() as u64)
        }
    }

    #[test]
    fn a_file_taken_away_under_the_download_is_reported_with_both_numbers_and_the_path() {
        let folder = folder("vanished");
        let bytes: Vec<u8> = (0..4096).map(|n| (n % 251) as u8).collect();
        let wanted = wanted_for(&bytes);
        std::fs::create_dir_all(&folder).unwrap();
        let mut fetch = Vanish { bytes: bytes.clone(), path: folder.join("image.iso.part") };

        let error = fetch_image(&mut fetch, &folder, &wanted, &mut |_, _| {}).unwrap_err();
        let first = error.lines().next().unwrap();
        assert!(first.contains("The download wrote "), "{error}");
        assert!(first.contains("the file is gone: something removed it"), "{error}");
        assert!(error.contains("Antivirus is the usual cause"), "{error}");
        assert!(error.contains("Exclude this folder"), "{error}");
        assert!(error.contains("image.iso.part"), "the path is named: {error}");
        assert!(error.contains("exists: no"), "{error}");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_part_file_shorter_than_the_count_its_writer_reported_starts_again() {
        let folder = folder("shorter");
        let bytes: Vec<u8> = (0..4096).map(|n| (n % 13) as u8).collect();
        let wanted = wanted_for(&bytes);
        std::fs::create_dir_all(&folder).unwrap();
        // The writer said it had 4000 bytes, and only 1000 are there: the file was truncated or
        // replaced, so a resume would append to a hole.
        std::fs::write(folder.join("image.iso.part"), &bytes[..1000]).unwrap();
        std::fs::write(folder.join("image.iso.part.count"), "4000").unwrap();

        let mut fetch = ScriptedFetch::new().with_file_bytes(&bytes);
        fetch_image(&mut fetch, &folder, &wanted, &mut |_, _| {}).expect("it should be kept");

        assert!(fetch.resumed().is_empty(), "it must not append to a file that shrank");
        assert_eq!(std::fs::read(folder.join("image.iso")).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_file_that_is_the_wrong_size_is_kept_rather_than_thrown_away() {
        let folder = folder("kept");
        let bytes: Vec<u8> = (0..4096).map(|n| (n % 31) as u8).collect();
        let wanted = wanted_for(&bytes);

        // A transfer that reports success having put only a quarter of the file on disk, which is
        // what a short body from a mirror looks like.
        struct Short;
        impl Fetch for Short {
            fn get(&mut self, _url: &str) -> Result<Vec<u8>, String> {
                Err(String::from("unused"))
            }
            fn get_to(
                &mut self,
                _url: &str,
                path: &Path,
                _progress: &mut dyn FnMut(u64, u64),
            ) -> Result<u64, String> {
                use std::io::Write;
                let mut file = std::fs::File::create(path).unwrap();
                file.write_all(&vec![7u8; 1024]).unwrap();
                Ok(1024)
            }
        }

        let error = fetch_image(&mut Short, &folder, &wanted, &mut |_, _| {}).unwrap_err();
        assert!(error.contains("Nothing was deleted"), "{error}");
        assert!(
            folder.join("image.iso.part").exists(),
            "the bytes that did arrive must survive a size mismatch"
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_part_file_left_by_a_stopped_run_is_carried_on_instead_of_starting_again() {
        let folder = folder("resume");
        let bytes: Vec<u8> = (0..4096).map(|n| (n % 251) as u8).collect();
        let wanted = wanted_for(&bytes);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("image.iso.part"), &bytes[..1024]).unwrap();

        let mut fetch = ScriptedFetch::new().with_resume_of(&bytes, true);
        let mut seen: Vec<(u64, u64)> = Vec::new();
        let sentence = fetch_image(&mut fetch, &folder, &wanted, &mut |got, total| seen.push((got, total)))
            .expect("it should be kept");

        assert!(sentence.contains("SHA-256 matches"), "{sentence}");
        assert_eq!(fetch.resumed(), vec![(String::from("https://example.invalid/image.iso"), 1024)]);
        assert_eq!(seen.last(), Some(&(4096, 4096)), "the count starts where the part file ended: {seen:?}");
        assert!(folder.join("image.iso").exists());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_server_that_ignores_the_range_gets_a_correct_file_not_two_files_glued_together() {
        let folder = folder("noranges");
        let bytes: Vec<u8> = (0..4096).map(|n| (n % 97) as u8).collect();
        let wanted = wanted_for(&bytes);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("image.iso.part"), &bytes[..1024]).unwrap();

        let mut fetch = ScriptedFetch::new().with_resume_of(&bytes, false);
        fetch_image(&mut fetch, &folder, &wanted, &mut |_, _| {}).expect("it should still be kept");

        let kept = std::fs::read(folder.join("image.iso")).unwrap();
        assert_eq!(kept.len(), bytes.len(), "the part file was emptied before the whole file was written");
        assert_eq!(kept, bytes);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_part_file_of_the_whole_image_is_kept_without_fetching_a_byte() {
        // The download that landed and was then told it was not the whole file. Nothing is asked
        // of the network: the file is trimmed to the pinned size, hashed, and kept.
        let folder = folder("whole");
        let bytes: Vec<u8> = (0..4096).map(|n| (n % 251) as u8).collect();
        let wanted = wanted_for(&bytes);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("image.iso.part"), &bytes).unwrap();

        let mut fetch = ScriptedFetch::new();
        let sentence = fetch_image(&mut fetch, &folder, &wanted, &mut |_, _| {})
            .expect("a complete part file should be kept");

        assert!(sentence.contains("SHA-256 matches"), "{sentence}");
        assert!(fetch.asked().is_empty(), "nothing should be downloaded: {:?}", fetch.asked());
        assert!(fetch.resumed().is_empty(), "nothing should be carried on: {:?}", fetch.resumed());
        assert_eq!(std::fs::read(folder.join("image.iso")).unwrap(), bytes);
        assert!(!folder.join("image.iso.part").exists(), "the part name is gone once it is kept");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_part_file_a_few_megabytes_past_the_end_is_trimmed_and_kept() {
        // A retry appended to a file that was already whole. The first bytes are the image, so
        // trimming to the pinned size and hashing it must keep it rather than start again.
        let folder = folder("pastend");
        let bytes: Vec<u8> = (0..4096).map(|n| (n % 97) as u8).collect();
        let wanted = wanted_for(&bytes);
        std::fs::create_dir_all(&folder).unwrap();
        let mut over = bytes.clone();
        over.extend_from_slice(&vec![9u8; 512]);
        std::fs::write(folder.join("image.iso.part"), &over).unwrap();

        let mut fetch = ScriptedFetch::new();
        fetch_image(&mut fetch, &folder, &wanted, &mut |_, _| {})
            .expect("the first bytes are the image, so it should be kept");

        assert!(fetch.asked().is_empty(), "nothing should be downloaded: {:?}", fetch.asked());
        assert_eq!(std::fs::read(folder.join("image.iso")).unwrap(), bytes, "trimmed to the pinned size");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_resume_that_runs_past_the_end_is_trimmed_and_the_whole_file_kept() {
        // The case the log showed: a part file short of the end, a retry that appended too much,
        // and a complete image on disk that the old check threw away. It is trimmed and kept in
        // the same press, without another download.
        struct Overshoots {
            whole: Vec<u8>,
        }
        impl Fetch for Overshoots {
            fn get(&mut self, _url: &str) -> Result<Vec<u8>, String> {
                Err(String::from("unused"))
            }
            fn get_to(
                &mut self,
                _url: &str,
                path: &Path,
                _progress: &mut dyn FnMut(u64, u64),
            ) -> Result<u64, String> {
                use std::io::Write;
                let half = self.whole.len() / 2;
                let mut file = std::fs::File::create(path).unwrap();
                file.write_all(&self.whole[..half]).unwrap();
                Ok(half as u64)
            }
            fn resume_to(
                &mut self,
                _url: &str,
                path: &Path,
                from: u64,
                _progress: &mut dyn FnMut(u64, u64),
            ) -> Result<droiddock_store::Continued, String> {
                use std::io::Write;
                let mut file = std::fs::OpenOptions::new().append(true).open(path).unwrap();
                file.write_all(&self.whole[from as usize..]).unwrap();
                // Fourteen megabytes past the end, the way a retry that asked from the wrong
                // place did on his machine.
                let junk = vec![9u8; 1400];
                file.write_all(&junk).unwrap();
                let written = (self.whole.len() - from as usize + junk.len()) as u64;
                Ok(droiddock_store::Continued {
                    started_at: from,
                    written,
                    total: Some(self.whole.len() as u64),
                })
            }
        }

        let folder = folder("overshoot");
        let bytes: Vec<u8> = (0..8192).map(|n| (n % 113) as u8).collect();
        let wanted = wanted_for(&bytes);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("image.iso.part"), &bytes[..4096]).unwrap();

        let mut fetch = Overshoots { whole: bytes.clone() };
        fetch_image(&mut fetch, &folder, &wanted, &mut |_, _| {})
            .expect("trimming to the pinned size leaves the whole image");

        assert_eq!(std::fs::read(folder.join("image.iso")).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_part_file_of_the_right_size_with_the_wrong_bytes_starts_again() {
        let folder = folder("toobig");
        let bytes = vec![3u8; 4096];
        let wanted = wanted_for(&bytes);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("image.iso.part"), vec![9u8; 8192]).unwrap();

        let mut fetch = ScriptedFetch::new().with_file_bytes(&bytes);
        fetch_image(&mut fetch, &folder, &wanted, &mut |_, _| {}).expect("a fresh download should be kept");

        assert!(fetch.resumed().is_empty(), "nothing to carry on from: it started again");
        assert_eq!(std::fs::read(folder.join("image.iso")).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn a_download_that_fails_its_checksum_leaves_nothing_behind() {
        let folder = folder("bad");
        let bytes = b"pretend this is two gigabytes".to_vec();
        let mut wanted = wanted_for(&bytes);
        wanted.sha256 = String::from("0000000000000000000000000000000000000000000000000000000000000000");
        let mut fetch = ScriptedFetch::new().with_file_bytes(&bytes);

        let error = fetch_image(&mut fetch, &folder, &wanted, &mut |_, _| {}).unwrap_err();
        assert!(error.contains("thrown away"), "{error}");
        assert!(!folder.join("image.iso").exists(), "a bad image must not be kept");
        assert!(!folder.join("image.iso.part").exists(), "nor left half written");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn an_image_already_there_is_not_downloaded_again() {
        let folder = folder("already");
        std::fs::create_dir_all(&folder).unwrap();
        let bytes = b"pretend this is two gigabytes".to_vec();
        std::fs::write(folder.join("image.iso"), &bytes).unwrap();
        let wanted = wanted_for(&bytes);
        let mut fetch = ScriptedFetch::new();

        let sentence = fetch_image(&mut fetch, &folder, &wanted, &mut |_, _| {})
            .expect("it is already there");
        assert!(sentence.contains("already here"), "{sentence}");
        assert!(fetch.asked().is_empty(), "nothing should be downloaded: {:?}", fetch.asked());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_published_bliss_checksum_is_a_sha256_and_not_a_placeholder() {
        assert_eq!(IMAGE_SHA256.len(), 64);
        assert!(IMAGE_SHA256.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(IMAGE_NAME.ends_with(".iso"));
        assert!(IMAGE_URL.contains(IMAGE_NAME));
        assert!(IMAGE_BYTES > 1_000_000_000, "the image is two gigabytes, not a stub");
    }
}
