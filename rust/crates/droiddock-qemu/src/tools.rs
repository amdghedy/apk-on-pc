//! adb, fetched from Google the way the engine comes from its parts.
//!
//! Without adb the app can start Android but cannot put an app into it, and until now the app
//! answered that by telling the person to go to Google, download a zip and unpack it in the right
//! place. That is the app's job, not theirs.
//!
//! Where it comes from, and what is checked. Google publishes an SDK repository listing at
//! `repository2-3.xml`; it names the current platform-tools archives per host, each with a SHA-1
//! and a size. The app reads that listing, takes the Windows archive, downloads exactly that file,
//! and refuses it unless the bytes match the published checksum. That is stronger than the
//! `platform-tools-latest-windows.zip` convenience address, which carries no published checksum of
//! its own. Only after the checksum matches is anything unpacked, and if `adb.exe` is not in it,
//! everything written is removed again.

use crate::system::System;
use std::path::{Path, PathBuf};

/// Google's SDK repository listing: what platform-tools archives exist, and their checksums.
pub const REPOSITORY_URL: &str = "https://dl.google.com/android/repository/repository2-3.xml";

/// Where the archives it names live.
pub const REPOSITORY_BASE: &str = "https://dl.google.com/android/repository/";

/// The folder Google's zip wraps everything in.
const WRAPPER: &str = "platform-tools/";

/// One platform-tools archive, as Google's own listing describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformTools {
    /// The whole address, on dl.google.com.
    pub url: String,
    /// The SHA-1 Google publishes for exactly these bytes, in lower-case hex.
    pub sha1: String,
    /// The size Google publishes, or 0 when the listing does not say.
    pub size: u64,
}

/// Read Google's listing and pick the Windows platform-tools archive to download.
///
/// The stable channel is preferred over a preview one: a preview build of adb on somebody's PC is
/// not this app's business. Within the same channel the highest revision wins.
pub fn platform_tools_archive(listing: &str) -> Result<PlatformTools, String> {
    let marker = "<remotePackage path=\"platform-tools\">";
    let mut best: Option<(bool, (u64, u64, u64), PlatformTools)> = None;
    let mut rest = listing;

    while let Some(start) = rest.find(marker) {
        let after = &rest[start + marker.len()..];
        let block = match after.find("</remotePackage>") {
            Some(end) => &after[..end],
            None => after,
        };
        rest = &after[block.len()..];

        let stable = between(block, "<channelRef ref=\"", "\"")
            .map(|channel| channel.trim() == "channel-0")
            .unwrap_or(false);
        let revision = (
            number(between(block, "<major>", "</major>")),
            number(between(block, "<minor>", "</minor>")),
            number(between(block, "<micro>", "</micro>")),
        );

        for archive in archives(block) {
            if between(archive, "<host-os>", "</host-os>").map(str::trim) != Some("windows") {
                continue;
            }
            let (Some(url), Some(sha1)) = (
                between(archive, "<url>", "</url>").map(|text| text.trim().to_string()),
                between(archive, "<checksum type=\"sha1\">", "</checksum>")
                    .map(|text| text.trim().to_ascii_lowercase()),
            ) else {
                continue;
            };
            if url.is_empty() || sha1.is_empty() {
                continue;
            }
            let size = number(between(archive, "<size>", "</size>"));
            let found = PlatformTools { url: format!("{REPOSITORY_BASE}{url}"), sha1, size };
            let better = match &best {
                None => true,
                Some((best_stable, best_revision, _)) => match (stable, *best_stable) {
                    (true, false) => true,
                    (false, true) => false,
                    _ => revision > *best_revision,
                },
            };
            if better {
                best = Some((stable, revision, found));
            }
        }
    }

    best.map(|(_, _, found)| found).ok_or_else(|| {
        String::from(
            "Google's repository listing names no Windows platform-tools archive with a checksum, so there is nothing a download could be checked against",
        )
    })
}

/// Refuse a download that is not the file Google's listing describes.
pub fn verify_platform_tools(bytes: &[u8], archive: &PlatformTools) -> Result<(), String> {
    if archive.size != 0 && bytes.len() as u64 != archive.size {
        return Err(format!(
            "the download is {} bytes and Google's listing says {}, so nothing was unpacked",
            bytes.len(),
            archive.size
        ));
    }
    let actual = sha1_hex(bytes);
    if actual != archive.sha1 {
        return Err(format!(
            "the download's SHA-1 is {actual} and Google's listing says {}, so nothing was unpacked",
            archive.sha1
        ));
    }
    Ok(())
}

/// Unpack Google's platform-tools zip into `target`, and keep it only if `adb.exe` came out.
///
/// The zip holds a `platform-tools` folder, and the app looks for adb in a folder of that name, so
/// the wrapper is stripped as the files are written. Nothing is left behind on a failure: a half
/// unpacked folder that the next run would find and believe is worse than an empty one.
pub fn unpack_adb(zip_bytes: &[u8], target: &Path, system: &dyn System) -> Result<PathBuf, String> {
    if !zip_bytes.starts_with(b"PK\x03\x04") {
        return Err(String::from(
            "what came back from dl.google.com is not a zip file, so nothing was unpacked",
        ));
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes))
        .map_err(|why| format!("the platform-tools download is not a readable archive: {why}"))?;

    let mut written: Vec<PathBuf> = Vec::new();
    let mut failure: Option<String> = None;

    for index in 0..archive.len() {
        let mut entry = match archive.by_index(index) {
            Ok(entry) => entry,
            Err(why) => {
                failure = Some(format!("the platform-tools archive is damaged: {why}"));
                break;
            }
        };
        let name = entry.name().to_string();
        if name.ends_with('/') {
            continue;
        }
        let Some(rest) = name.strip_prefix(WRAPPER) else {
            // Anything outside the platform-tools folder is not ours to write.
            continue;
        };
        if rest.is_empty() || rest.starts_with('/') || rest.split('/').any(|part| part == "..") {
            continue;
        }
        let mut buffer = Vec::new();
        if let Err(why) = std::io::Read::read_to_end(&mut entry, &mut buffer) {
            failure = Some(format!("{name} could not be read out of the archive: {why}"));
            break;
        }
        let destination = target.join(rest);
        if let Err(why) = system.write_bytes(&destination, &buffer) {
            failure = Some(format!("could not write {}: {why}", destination.display()));
            break;
        }
        written.push(destination);
    }

    let adb = target.join("adb.exe");
    if failure.is_none() && !system.exists(&adb) {
        failure = Some(String::from(
            "the archive unpacked, but it held no adb.exe, so it is not the platform-tools",
        ));
    }
    if let Some(why) = failure {
        for path in written.iter().rev() {
            system.remove(path);
        }
        return Err(why);
    }
    Ok(adb)
}

/// What `adb shell input text` needs in order to type this text, one line at a time.
///
/// `input text` types one line and cannot press Enter, so each line becomes its own command and a
/// key event goes between them. Two rules come from the command itself: a space has to be written
/// `%s`, and everything the guest's shell would read as syntax has to be escaped, because the
/// argument is parsed by that shell before `input` ever sees it. Non-ASCII text is refused rather
/// than typed as something else: `input` maps characters through the keyboard layout of the
/// device, and anything outside plain ASCII comes out wrong or not at all.
pub fn input_text_steps(text: &str) -> Result<Vec<Vec<String>>, String> {
    if text.trim().is_empty() {
        return Err(String::from("there was nothing to type"));
    }
    let mut steps: Vec<Vec<String>> = Vec::new();
    for (index, line) in text.split('\n').enumerate() {
        if index > 0 {
            steps.push(vec![
                String::from("shell"),
                String::from("input"),
                String::from("keyevent"),
                String::from("66"),
            ]);
        }
        if line.is_empty() {
            continue;
        }
        steps.push(vec![
            String::from("shell"),
            String::from("input"),
            String::from("text"),
            escape_for_input(line)?,
        ]);
    }
    if steps.is_empty() {
        return Err(String::from("there was nothing to type"));
    }
    Ok(steps)
}

/// One line, as the guest's shell must receive it.
fn escape_for_input(line: &str) -> Result<String, String> {
    let mut out = String::with_capacity(line.len() + 8);
    for character in line.chars() {
        if !character.is_ascii() || character.is_ascii_control() {
            return Err(format!(
                "'{character}' cannot be typed into Android: its input command only types plain ASCII, so this text has to be typed by hand or pasted inside Android itself"
            ));
        }
        match character {
            ' ' => out.push_str("%s"),
            '\'' | '"' | '\\' | '$' | '`' | '&' | '|' | ';' | '<' | '>' | '(' | ')' | '*' | '?'
            | '#' | '!' | '~' | '[' | ']' | '{' | '}' | '^' => {
                out.push('\\');
                out.push(character);
            }
            other => out.push(other),
        }
    }
    Ok(out)
}

/// The text between two markers, if both are there.
fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let rest = &text[start..];
    let end = rest.find(close)?;
    Some(&rest[..end])
}

/// A number from a listing field, or 0 when it is missing or not a number.
fn number(text: Option<&str>) -> u64 {
    text.and_then(|text| text.trim().parse::<u64>().ok()).unwrap_or(0)
}

/// Every `<archive>` block inside a package.
fn archives(block: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut rest = block;
    while let Some(start) = rest.find("<archive>") {
        let after = &rest[start + "<archive>".len()..];
        let body = match after.find("</archive>") {
            Some(end) => &after[..end],
            None => after,
        };
        found.push(body);
        rest = &after[body.len()..];
    }
    found
}

/// SHA-1, in lower-case hex.
///
/// Written out rather than pulled in as a dependency: it is one hash over one download, and the
/// listing that comes with it publishes SHA-1 and nothing else.
pub fn sha1_hex(bytes: &[u8]) -> String {
    let mut state: [u32; 5] = [0x6745_2301, 0xEFCD_AB89, 0x98BA_DCFE, 0x1032_5476, 0xC3D2_E1F0];
    let mut message = Vec::with_capacity(bytes.len() + 72);
    message.extend_from_slice(bytes);
    let bits = (bytes.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bits.to_be_bytes());

    for chunk in message.chunks(64) {
        let mut words = [0u32; 80];
        for (index, word) in words.iter_mut().take(16).enumerate() {
            let at = index * 4;
            *word = u32::from_be_bytes([chunk[at], chunk[at + 1], chunk[at + 2], chunk[at + 3]]);
        }
        for index in 16..80 {
            words[index] =
                (words[index - 3] ^ words[index - 8] ^ words[index - 14] ^ words[index - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (state[0], state[1], state[2], state[3], state[4]);
        for (index, word) in words.iter().enumerate() {
            let (f, k) = match index {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
    }

    state.iter().map(|word| format!("{word:08x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_system::FakeSystem;
    use std::io::Write;
    use std::rc::Rc;

    /// A zip shaped like Google's: a platform-tools folder with whatever the test asks for.
    fn zip_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buffer);
            let options: zip::write::FileOptions<'_, ()> =
                zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Stored);
            for (name, bytes) in entries {
                writer.start_file(*name, options).expect("an entry");
                writer.write_all(bytes).expect("the bytes");
            }
            writer.finish().expect("a zip");
        }
        buffer.into_inner()
    }

    /// A listing with a stable and a preview platform-tools package, shaped like Google's.
    fn listing(stable: &str, preview: &str) -> String {
        let package = |major: u64, minor: u64, micro: u64, channel: &str, win: &str, sha: &str| {
            format!(
                "<remotePackage path=\"platform-tools\">\
                 <revision><major>{major}</major><minor>{minor}</minor><micro>{micro}</micro></revision>\
                 <channelRef ref=\"{channel}\"/>\
                 <archives>\
                 <archive><complete><size>11</size><checksum type=\"sha1\">{sha}</checksum>\
                 <url>platform-tools_r{major}.{minor}.{micro}-linux.zip</url></complete>\
                 <host-os>linux</host-os></archive>\
                 <archive><complete><size>7</size><checksum type=\"sha1\">{win}</checksum>\
                 <url>platform-tools_r{major}.{minor}.{micro}-win.zip</url></complete>\
                 <host-os>windows</host-os></archive>\
                 </archives></remotePackage>"
            )
        };
        format!(
            "<sdk-schema>{}{}</sdk-schema>",
            package(37, 0, 4, "channel-2", stable, "ea47cb02c83c6194957d618fe62c3d68bccd7f38"),
            package(37, 0, 3, "channel-0", preview, "7fea85bc18d0480bc81d3603952d666f49496e5a"),
        )
    }

    #[test]
    fn sha1_matches_the_published_vectors() {
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            sha1_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }

    #[test]
    fn plain_text_is_one_command_and_spaces_are_written_the_way_input_expects() {
        let steps = input_text_steps("hello world").expect("it should be typable");
        assert_eq!(
            steps,
            vec![vec![
                String::from("shell"),
                String::from("input"),
                String::from("text"),
                String::from("hello%sworld"),
            ]]
        );
    }

    #[test]
    fn what_the_guest_shell_would_read_as_syntax_is_escaped() {
        let steps = input_text_steps("a&b|c;d$e").expect("it should be typable");
        assert_eq!(steps[0][3], String::from("a\\&b\\|c\\;d\\$e"));
    }

    #[test]
    fn each_line_is_its_own_command_with_a_return_between_them() {
        let steps = input_text_steps("one\ntwo").expect("it should be typable");
        assert_eq!(steps.len(), 3);
        assert_eq!(steps[0][3], String::from("one"));
        assert_eq!(steps[1], vec![String::from("shell"), String::from("input"), String::from("keyevent"), String::from("66")]);
        assert_eq!(steps[2][3], String::from("two"));
    }

    #[test]
    fn text_that_cannot_be_typed_says_so_instead_of_typing_something_else() {
        let error = input_text_steps("مرحبا").unwrap_err();
        assert!(error.contains("plain ASCII"), "{error}");
        let error = input_text_steps("   ").unwrap_err();
        assert!(error.contains("nothing to type"), "{error}");
    }

    #[test]
    fn the_stable_windows_archive_is_the_one_that_is_chosen() {
        let chosen = platform_tools_archive(&listing("preview-sha", "stable-sha")).expect("a choice");
        assert_eq!(
            chosen.url,
            "https://dl.google.com/android/repository/platform-tools_r37.0.3-win.zip"
        );
        assert_eq!(chosen.sha1, "stable-sha");
        assert_eq!(chosen.size, 7);
    }

    #[test]
    fn a_preview_only_listing_is_still_usable() {
        let only_preview = "<remotePackage path=\"platform-tools\">\
             <revision><major>37</major><minor>0</minor><micro>4</micro></revision>\
             <channelRef ref=\"channel-2\"/>\
             <archives><archive><complete><size>7</size>\
             <checksum type=\"sha1\">preview-sha</checksum>\
             <url>platform-tools_r37.0.4-win.zip</url></complete>\
             <host-os>windows</host-os></archive></archives></remotePackage>";
        let chosen = platform_tools_archive(only_preview).expect("a choice");
        assert_eq!(chosen.sha1, "preview-sha");
    }

    #[test]
    fn a_listing_without_a_windows_archive_is_refused_with_a_sentence() {
        let error = platform_tools_archive("<sdk-schema></sdk-schema>").unwrap_err();
        assert!(error.contains("no Windows platform-tools archive"), "{error}");
    }

    #[test]
    fn a_download_that_does_not_match_the_checksum_is_refused() {
        let archive = PlatformTools {
            url: String::from("https://dl.google.com/android/repository/platform-tools_r37.0.3-win.zip"),
            sha1: String::from("7fea85bc18d0480bc81d3603952d666f49496e5a"),
            size: 3,
        };
        let error = verify_platform_tools(b"abc", &archive).unwrap_err();
        assert!(error.contains("SHA-1"), "{error}");
        let error = verify_platform_tools(b"abcd", &archive).unwrap_err();
        assert!(error.contains("4 bytes"), "{error}");
    }

    #[test]
    fn adb_comes_out_of_the_wrapper_folder_and_lands_where_the_app_looks_for_it() {
        let machine = Rc::new(FakeSystem::new());
        let zip = zip_with(&[
            ("platform-tools/adb.exe", b"not really adb"),
            ("platform-tools/AdbWinApi.dll", b"a dll"),
            ("platform-tools/NOTICE.txt", b"licence"),
        ]);
        let target = PathBuf::from("/dd/platform-tools");
        let adb = unpack_adb(&zip, &target, machine.as_ref()).expect("it should unpack");
        assert_eq!(adb, target.join("adb.exe"));
        assert!(machine.exists(&adb));
        assert!(machine.exists(&target.join("AdbWinApi.dll")));
        assert!(machine.exists(&target.join("NOTICE.txt")));
    }

    #[test]
    fn a_zip_without_adb_is_refused_and_leaves_nothing_behind() {
        let machine = Rc::new(FakeSystem::new());
        let zip = zip_with(&[("platform-tools/NOTICE.txt", b"licence")]);
        let target = PathBuf::from("/dd/platform-tools");
        let error = unpack_adb(&zip, &target, machine.as_ref()).unwrap_err();
        assert!(error.contains("no adb.exe"), "{error}");
        assert!(
            !machine.exists(&target.join("NOTICE.txt")),
            "a refused unpack must not leave files that a later run would believe"
        );
    }

    #[test]
    fn something_that_is_not_a_zip_is_refused_before_anything_is_written() {
        let machine = Rc::new(FakeSystem::new());
        let error =
            unpack_adb(b"<html>404</html>", &PathBuf::from("/dd/platform-tools"), machine.as_ref())
                .unwrap_err();
        assert!(error.contains("not a zip"), "{error}");
        assert!(machine.files.borrow().is_empty());
    }

    #[test]
    fn an_entry_that_tries_to_escape_the_folder_is_skipped() {
        let machine = Rc::new(FakeSystem::new());
        let zip = zip_with(&[
            ("platform-tools/adb.exe", b"adb"),
            ("platform-tools/../../evil.exe", b"not ours"),
            ("elsewhere/thing.txt", b"not ours either"),
        ]);
        let target = PathBuf::from("/dd/platform-tools");
        unpack_adb(&zip, &target, machine.as_ref()).expect("it should unpack");
        assert!(machine.exists(&target.join("adb.exe")));
        assert!(!machine.exists(&PathBuf::from("/dd/evil.exe")));
        assert!(!machine.exists(&PathBuf::from("/dd/thing.txt")));
    }

    /// Run by hand against the real download, when one is pointed at:
    /// `APKPC_PLATFORM_TOOLS_ZIP=/tmp/pt.zip APKPC_PLATFORM_TOOLS_SHA1=<published> cargo test real_download`.
    #[test]
    fn a_real_download_matches_the_checksum_google_publishes_for_it() {
        let (Ok(path), Ok(published)) = (
            std::env::var("APKPC_PLATFORM_TOOLS_ZIP"),
            std::env::var("APKPC_PLATFORM_TOOLS_SHA1"),
        ) else {
            return;
        };
        let bytes = std::fs::read(&path).expect("the file named by APKPC_PLATFORM_TOOLS_ZIP");
        let archive = PlatformTools { url: String::new(), sha1: published, size: 0 };
        verify_platform_tools(&bytes, &archive).expect("the real download should match");
        let machine = Rc::new(FakeSystem::new());
        let adb = unpack_adb(&bytes, &PathBuf::from("/dd/platform-tools"), machine.as_ref())
            .expect("the real download should unpack");
        assert_eq!(adb, PathBuf::from("/dd/platform-tools/adb.exe"));
        assert!(machine.exists(&adb));
    }
}
