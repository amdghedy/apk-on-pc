//! One file from one address, kept only if it is the file it should be.
//!
//! Both things this app downloads are large, arrive over somebody else's mirror, and are useless
//! unless they are exactly right: the Android image and the emulator. They share this path so the
//! second one cannot end up with a worse copy of the first one's care.
//!
//! What the path does, in order: write to `<name>.part` as the bytes arrive; keep that part file
//! when a download stops, so the next attempt carries on instead of starting again; refuse to
//! append to a file that has shrunk since its writer last reported; check the size the server says
//! the whole file is against the size the caller pinned; keep a file that is the wrong size rather
//! than delete it, and say which side lost the bytes; and rename into place only once the SHA-256
//! matches. The only thing it deletes is a file whose checksum is wrong, because that one cannot be
//! trusted for a resume either.

use droiddock_store::{Continued, Fetch};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

/// What a verified download left behind.
#[derive(Debug, Clone)]
pub struct Fetched {
    /// Where the file is now, under its own name.
    pub path: PathBuf,
    /// True when it was already there and already right, so nothing was fetched.
    pub already_there: bool,
}

/// One file, from one address, with the checksum it must have.
#[derive(Debug, Clone)]
pub struct Wanted {
    pub url: String,
    pub name: String,
    pub sha256: String,
    pub bytes: u64,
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

/// Fetch one file into `folder`, keeping it only if it is the file the caller pinned.
///
/// Returns where it is. The sentence about what happened belongs to the caller, which knows what
/// the file is for.
pub fn fetch_verified(
    fetch: &mut dyn Fetch,
    folder: &Path,
    wanted: &Wanted,
    button: &str,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Fetched, String> {
    let target = folder.join(&wanted.name);
    if is_the_wanted_file(&target, wanted) {
        return Ok(Fetched { path: target, already_there: true });
    }

    std::fs::create_dir_all(folder)
        .map_err(|why| format!("could not make the folder {}: {why}", folder.display()))?;
    let part = folder.join(format!("{}.part", wanted.name));
    // What the last run's writer said it had put in the file. It is how a file that has been
    // truncated or replaced since is caught: appending to a hole produces an image that only the
    // checksum would reject, an hour later.
    let count_path = folder.join(format!("{}.part.count", wanted.name));

    let mut already = file_len(&part);

    // The file on disk is at or past the size the pin says. Not a byte is fetched: what is there
    // may be the whole image already, and a download that landed must never be thrown away because
    // a retry added a few megabytes to the end of it. Trim to the pinned size, and let the hash
    // decide. Only a file that fails the hash starts again.
    if wanted.bytes != 0 && already >= wanted.bytes {
        if already > wanted.bytes {
            trim_to(&part, wanted.bytes)?;
        }
        if is_the_wanted_file(&part, wanted) {
            promote(&part, &target, &count_path)?;
            return Ok(Fetched { path: target, already_there: false });
        }
        let _ = std::fs::remove_file(&part);
        let _ = std::fs::remove_file(&count_path);
        already = 0;
    }

    // What the last run's writer said it had put in the file. It is how a file that has been
    // truncated or replaced since is caught: appending to a hole produces an image that only the
    // checksum would reject, an hour later.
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
            let on_disk = file_len(&part);
            write_count(&count_path, on_disk);
            return Err(format!(
                "{button} stopped at {} MB; press it again to carry on\nWhy: {why}\nPath: {} ({} on disk)",
                on_disk / MEGABYTE,
                part.display(),
                bytes_words(on_disk)
            ));
        }
    };

    let mut on_disk = file_len(&part);

    // A resume that ran past the end of the file. Trim to the size the pin says and let the hash
    // decide: a file that was whole before the retry appended to it comes back whole.
    if wanted.bytes != 0 && on_disk > wanted.bytes {
        let over = on_disk - wanted.bytes;
        trim_to(&part, wanted.bytes)?;
        on_disk = wanted.bytes;
        if is_the_wanted_file(&part, wanted) {
            promote(&part, &target, &count_path)?;
            return Ok(Fetched { path: target, already_there: false });
        }
        let _ = std::fs::remove_file(&part);
        let _ = std::fs::remove_file(&count_path);
        return Err(format!(
            "the download ran {over} bytes past the end and what was there is not the image, so it was thrown away\nWhy: the file was {on_disk} bytes and the image is {}, and its SHA-256 did not match\nPath: {}",
            wanted.bytes,
            part.display()
        ));
    }

    // A mirror holding a different file, or one that answered with something other than the rest
    // of this one, is named as such. It is only worth saying when the file on disk is not already
    // the whole of it: a complete file is decided by its hash, not by a header.
    if let (Some(total), true) = (attempt.total, wanted.bytes != 0) {
        if total != wanted.bytes && on_disk != wanted.bytes {
            write_count(&count_path, file_len(&part));
            return Err(format!(
                "the server's file is a different size\nWhy: it says {total} bytes and the image is {}; nothing was deleted, so the bytes on disk are kept\nPath: {}",
                wanted.bytes,
                part.display()
            ));
        }
    }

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
                    format!("Antivirus is the usual cause: it can take a finished download away the moment it is closed. Exclude this folder from scanning, then press {button} again."),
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
            // Short of the end, counted in bytes rather than in rounded megabytes: "1926 MB" in
            // a sentence hid that the file was a few thousand bytes short of the whole image.
            let short = wanted.bytes - on_disk;
            (
                format!(
                    "The download has {on_disk} bytes and the image is {}: {short} short.",
                    wanted.bytes
                ),
                format!("Nothing was deleted; press {button} again to carry on from there."),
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
            "the download did not match its published SHA-256, so it was thrown away\nWhy: the file hashes to {actual} and the published one is {}\nPath: {}",
            wanted.sha256,
            part.display()
        ));
    }

    promote(&part, &target, &count_path)?;
    Ok(Fetched { path: target, already_there: false })
}

/// How many bytes are in a file, and 0 when it is not there.
fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0)
}

/// Cut a file down to `len` bytes, leaving the first `len` of them alone.
fn trim_to(path: &Path, len: u64) -> Result<(), String> {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .map_err(|why| format!("could not open {} to trim it: {why}", path.display()))?;
    file.set_len(len)
        .map_err(|why| format!("could not trim {} to {len} bytes: {why}", path.display()))
}

/// The checked file takes the name the rest of the app looks for, and the writer's count goes.
fn promote(part: &Path, target: &Path, count_path: &Path) -> Result<(), String> {
    std::fs::rename(part, target)
        .map_err(|why| format!("the download was checked but could not be kept: {why}"))?;
    let _ = std::fs::remove_file(count_path);
    Ok(())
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

