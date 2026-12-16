//! The Android image: the one file the app cannot make for itself.
//!
//! Two gigabytes of somebody else's operating system. It is not in the repository and it never
//! will be, so the app fetches it the way it fetches adb: from the project's own published
//! address, checked against the checksum that project publishes beside it, and kept only if the
//! bytes match. Unlike adb, this one is far too big to hold in memory, so it is written straight
//! to disk as it arrives and hashed on the way past.
//!
//! The checksum protects against a truncated download and against a mirror serving something
//! else. It cannot protect against the upstream project's own account being compromised, because
//! the checksum comes from the same account. That is the same trust the F-Droid catalogue gets,
//! and it is stated here rather than implied.

use droiddock_store::{Continued, Fetch};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

/// The image this app knows about: Bliss OS, the build the project was written against.
pub const IMAGE_NAME: &str = "Bliss-v15.9.2-x86_64-OFFICIAL-foss-20241011.iso";
pub const IMAGE_URL: &str = "https://downloads.sourceforge.net/project/blissos-x86/Official/BlissOS15/FOSS/Generic/Bliss-v15.9.2-x86_64-OFFICIAL-foss-20241011.iso";
pub const IMAGE_SHA256: &str = "686d53f5f270ac2924430a88f9fb94085936a45fcff849044fade792fa39739b";
pub const IMAGE_BYTES: u64 = 2_019_557_376;

/// Where a person can look at the project's own page, for the release notes and the checksum file.
pub const IMAGE_PAGE: &str =
    "https://sourceforge.net/projects/blissos-x86/files/Official/BlissOS15/FOSS/Generic/";

/// One file, from one address, with the checksum it must have.
#[derive(Debug, Clone)]
pub struct Wanted {
    pub url: String,
    pub name: String,
    pub sha256: String,
    pub bytes: u64,
}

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

/// The SHA-256 of some bytes, in lower-case hex. Used by the tests to build a file that matches.
pub fn sha256_of_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The SHA-256 of a file on disk, in lower-case hex.
pub fn sha256_of(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path)
        .map_err(|why| format!("could not read {}: {why}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|why| format!("could not read {}: {why}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

/// True when this file is the one that was wanted: the right size and the right SHA-256.
pub fn is_the_wanted_file(path: &Path, wanted: &Wanted) -> bool {
    let Ok(size) = std::fs::metadata(path).map(|meta| meta.len()) else {
        return false;
    };
    if wanted.bytes != 0 && size != wanted.bytes {
        return false;
    }
    matches!(sha256_of(path), Ok(actual) if actual.eq_ignore_ascii_case(&wanted.sha256))
}

/// Fetch the image into `folder`, keeping it only if the checksum matches.
///
/// The download goes to `<name>.part` and is renamed only once it has been checked. A run that
/// stops leaves the part file where it is, so the next press carries on from there instead of
/// asking for two gigabytes again. Nothing is deleted on a size mismatch: a file that is not the
/// size it should be is either a head start or a mystery, and either way it is worth more on disk
/// than gone, with the numbers to say which.
///
/// The only thing that deletes a part file is a checksum that does not match, because that file
/// cannot be trusted for a resume either.
pub fn fetch_image(
    fetch: &mut dyn Fetch,
    folder: &Path,
    wanted: &Wanted,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<String, String> {
    let target = folder.join(&wanted.name);
    if is_the_wanted_file(&target, wanted) {
        return Ok(String::from(
            "The image was already here and it matches its checksum.",
        ));
    }

    std::fs::create_dir_all(folder)
        .map_err(|why| format!("could not make the images folder {}: {why}", folder.display()))?;
    let part = folder.join(format!("{}.part", wanted.name));
    // What the last run's writer said it had put in the file. It is how a file that has been
    // truncated or replaced since is caught: appending to a hole produces an image that only the
    // checksum would reject, an hour later.
    let count_path = folder.join(format!("{}.part.count", wanted.name));

    let mut already = std::fs::metadata(&part).map(|meta| meta.len()).unwrap_or(0);
    if wanted.bytes != 0 && already >= wanted.bytes {
        // Not a head start: something else is in that file.
        let _ = std::fs::remove_file(&part);
        let _ = std::fs::remove_file(&count_path);
        already = 0;
    }
    if let Some(count) = read_count(&count_path) {
        if already < count {
            let _ = std::fs::remove_file(&part);
            let _ = std::fs::remove_file(&count_path);
            already = 0;
        }
    }

    let attempt = if already == 0 {
        fetch.get_to(&wanted.url, &part, progress).map(|written| Continued {
            started_at: 0,
            written,
            total: None,
        })
    } else {
        fetch.resume_to(&wanted.url, &part, already, progress)
    };

    let attempt = match attempt {
        Ok(attempt) => attempt,
        Err(why) => {
            let on_disk = std::fs::metadata(&part).map(|meta| meta.len()).unwrap_or(0);
            write_count(&count_path, on_disk);
            return Err(format!(
                "Get the Android image stopped at {} MB; press it again to carry on\nWhy: {why}\nPath: {} ({} on disk)",
                on_disk / MEGABYTE,
                part.display(),
                bytes_words(on_disk)
            ));
        }
    };

    // A mirror holding a different file, or one that answered with something other than the rest
    // of this one, is refused before anything is appended to what is already there.
    if let (Some(total), true) = (attempt.total, wanted.bytes != 0) {
        if total != wanted.bytes {
            let _ = std::fs::remove_file(&part);
            let _ = std::fs::remove_file(&count_path);
            return Err(format!(
                "the server's image is a different size, so it was thrown away\nWhy: it says {total} bytes and the published one is {}\nPath: {}",
                wanted.bytes,
                part.display()
            ));
        }
    }

    let on_disk = std::fs::metadata(&part).map(|meta| meta.len()).unwrap_or(0);
    if wanted.bytes != 0 && on_disk != wanted.bytes {
        // Kept, not deleted. The writer's count and the size on disk are both in the sentence,
        // because when they disagree the sentence says which side lost the file.
        write_count(&count_path, attempt.bytes_in_file().max(on_disk));
        let wrote = attempt.bytes_in_file();
        let (first, next) = if wrote > 0 && on_disk == 0 {
            // The writer put bytes in it and the file is not there any more. Nothing in this
            // program deletes a file it has just written, so something else did.
            (
                format!(
                    "The download wrote {} MB and the file is gone: something removed it.",
                    wrote / MEGABYTE
                ),
                String::from(
                    "Antivirus is the usual cause: it can take a finished download away the moment it is closed. Exclude this folder from scanning, then press Get the Android image again.",
                ),
            )
        } else if on_disk < wrote {
            (
                format!(
                    "The download wrote {} MB but only {} is on disk.",
                    wrote / MEGABYTE,
                    bytes_words(on_disk)
                ),
                String::from(
                    "Something is taking part of the file away as it arrives; antivirus is the usual cause. Exclude this folder from scanning.",
                ),
            )
        } else {
            (
                format!("The download wrote {} MB, which is not the whole image.", wrote / MEGABYTE),
                String::from("Nothing was deleted; press Get the Android image again to carry on from there."),
            )
        };
        return Err(format!(
            "{first}\n{next}\nPath: {} (exists: {})",
            part.display(),
            if on_disk > 0 { "yes" } else { "no" }
        ));
    }

    let actual = sha256_of(&part)?;
    if !actual.eq_ignore_ascii_case(&wanted.sha256) {
        let _ = std::fs::remove_file(&part);
        let _ = std::fs::remove_file(&count_path);
        return Err(format!(
            "the image did not match its published SHA-256, so it was thrown away\nWhy: the file hashes to {actual} and the published one is {}\nPath: {}",
            wanted.sha256,
            part.display()
        ));
    }

    std::fs::rename(&part, &target)
        .map_err(|why| format!("the image was checked but could not be kept: {why}"))?;
    let _ = std::fs::remove_file(&count_path);
    Ok(String::from(
        "The image is in place and its SHA-256 matches the published one.",
    ))
}

/// One megabyte, for the sentences.
const MEGABYTE: u64 = 1024 * 1024;

/// A count of bytes as a person reads it, in the units that make it short.
fn bytes_words(bytes: u64) -> String {
    if bytes >= MEGABYTE {
        format!("{} MB", bytes / MEGABYTE)
    } else if bytes >= 1024 {
        format!("{} KB", bytes / 1024)
    } else {
        format!("{bytes} bytes")
    }
}

/// What the last run's writer said it had written into the part file.
fn read_count(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn write_count(path: &Path, bytes: u64) {
    let _ = std::fs::write(path, bytes.to_string());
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
    fn a_part_file_as_big_as_the_whole_image_is_thrown_away_rather_than_trusted() {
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
