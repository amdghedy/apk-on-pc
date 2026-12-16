//! Putting the engine in place from the archives that ship in the repository, and adb in place
//! from Google's own published archive.

use droiddock_core::engine::Engine;
use droiddock_core::EnginePaths;
use droiddock_qemu::fake_fetch::ScriptedFetch;
use droiddock_qemu::fake_system::FakeSystem;
use droiddock_qemu::system::System;
use droiddock_qemu::tools;
use droiddock_qemu::QemuEngine;
use std::io::Write;
use std::path::PathBuf;
use std::rc::Rc;

fn paths() -> EnginePaths {
    EnginePaths::new("/dd/engine", "/dd/images")
}

/// Build a zip the way the shipped parts are built: entries under `qemu/`.
fn part(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buffer = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut buffer);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in entries {
            writer.start_file(*name, options).expect("entry");
            writer.write_all(data).expect("write");
        }
        writer.finish().expect("finish");
    }
    buffer.into_inner()
}

fn engine_with(machine: &Rc<FakeSystem>) -> QemuEngine {
    QemuEngine::new(paths(), Box::new(machine.clone()))
}

/// Install with a scripted network, so the test never reaches the real dl.google.com.
fn install_with(machine: &Rc<FakeSystem>, fetch: &mut ScriptedFetch) -> Result<String, String> {
    match engine_with(machine).install_all(fetch, &mut |_, _| {}) {
        Ok(report) => Ok(report.detail.as_str().to_string()),
        Err(error) => Err(error.sentence()),
    }
}

/// A zip shaped like Google's platform-tools: a wrapper folder with adb inside it.
fn platform_tools() -> Vec<u8> {
    part(&[
        ("platform-tools/adb.exe", b"MZ adb"),
        ("platform-tools/AdbWinApi.dll", b"MZ dll"),
    ])
}

/// Google's repository listing, naming one Windows archive with this checksum.
fn listing_for(sha1: &str, size: usize) -> String {
    format!(
        "<sdk-schema><remotePackage path=\"platform-tools\">\
         <revision><major>37</major><minor>0</minor><micro>3</micro></revision>\
         <channelRef ref=\"channel-0\"/>\
         <archives><archive><complete><size>{size}</size>\
         <checksum type=\"sha1\">{sha1}</checksum>\
         <url>platform-tools_r37.0.3-win.zip</url></complete>\
         <host-os>windows</host-os></archive></archives></remotePackage></sdk-schema>"
    )
}

/// A scripted network that offers a correct listing and a real platform-tools zip.
fn google_with_adb() -> ScriptedFetch {
    let zip = platform_tools();
    let listing = listing_for(&tools::sha1_hex(&zip), zip.len());
    ScriptedFetch::new().with_bytes(listing.into_bytes()).with_bytes(zip)
}

/// A scripted network that offers the listing for these exact bytes, whatever they are.
fn google_offering(bytes: Vec<u8>) -> ScriptedFetch {
    let listing = listing_for(&tools::sha1_hex(&bytes), bytes.len());
    ScriptedFetch::new().with_bytes(listing.into_bytes()).with_bytes(bytes)
}

/// A machine that already has the engine in place.
fn machine_with_engine() -> Rc<FakeSystem> {
    Rc::new(
        FakeSystem::new()
            .with_empty_file("/dd/qemu/qemu-system-x86_64.exe")
            .with_empty_file("/dd/qemu/share/bios-256k.bin"),
    )
}

#[test]
fn the_parts_are_unpacked_into_the_qemu_folder() {
    let machine = Rc::new(
        FakeSystem::new()
            .with_bytes(
                "/dd/engine-parts/droiddock-engine-1of2.zip",
                part(&[
                    ("qemu/qemu-system-x86_64.exe", b"MZ"),
                    ("qemu/share/bios-256k.bin", b"bios"),
                ]),
            )
            .with_bytes(
                "/dd/engine-parts/droiddock-engine-2of2.zip",
                part(&[("qemu/share/firmware/60-edk2-x86_64.json", b"{}")]),
            ),
    );

    let report = install_with(&machine, &mut google_with_adb()).expect("it should install");
    assert!(report.contains("files unpacked"), "{report}");

    for path in [
        "/dd/qemu/qemu-system-x86_64.exe",
        "/dd/qemu/share/bios-256k.bin",
        "/dd/qemu/share/firmware/60-edk2-x86_64.json",
    ] {
        assert!(machine.exists(&PathBuf::from(path)), "{path} was not written");
    }
}

#[test]
fn an_engine_already_in_place_is_left_alone() {
    let report = install_with(&machine_with_engine(), &mut google_with_adb()).expect("already installed is fine");
    assert!(report.contains("already in place"), "{report}");
}

#[test]
fn with_no_parts_it_tries_the_download_then_says_where_the_parts_go() {
    // No parts beside the app, and no network either: the sentence has to carry both facts,
    // because the offline way is the one that works on a machine that refuses the download.
    let error = install_with(&Rc::new(FakeSystem::new()), &mut ScriptedFetch::new()).unwrap_err();
    assert!(error.contains("could not be fetched"), "{error}");
    assert!(error.contains("engine-parts folder"), "{error}");
}

#[test]
fn a_part_that_is_not_an_archive_is_reported_rather_than_half_unpacked() {
    let machine = Rc::new(FakeSystem::new().with_bytes(
        "/dd/engine-parts/droiddock-engine-1of1.zip",
        b"this is not a zip".to_vec(),
    ));
    let error = install_with(&machine, &mut ScriptedFetch::new()).unwrap_err();
    assert!(error.contains("not a readable archive"), "{error}");
}

#[test]
fn an_entry_that_tries_to_escape_the_folder_is_skipped() {
    let machine = Rc::new(FakeSystem::new().with_bytes(
        "/dd/engine-parts/droiddock-engine-1of1.zip",
        part(&[
            ("qemu/qemu-system-x86_64.exe", b"MZ"),
            ("../../evil.exe", b"MZ"),
            ("/absolute.exe", b"MZ"),
        ]),
    ));

    install_with(&machine, &mut google_with_adb()).expect("it should still install");
    assert!(machine.exists(&PathBuf::from("/dd/qemu/qemu-system-x86_64.exe")));
    assert!(!machine.exists(&PathBuf::from("/evil.exe")));
    assert!(!machine.exists(&PathBuf::from("/absolute.exe")));
}

#[test]
fn parts_that_lack_the_emulator_are_reported_as_incomplete() {
    let machine = Rc::new(FakeSystem::new().with_bytes(
        "/dd/engine-parts/droiddock-engine-1of1.zip",
        part(&[("qemu/share/bios-256k.bin", b"bios")]),
    ));
    let error = install_with(&machine, &mut ScriptedFetch::new()).unwrap_err();
    assert!(error.contains("still missing"), "{error}");
}

#[test]
fn adb_comes_from_googles_own_published_archive() {
    let machine = machine_with_engine();
    let mut fetch = google_with_adb();

    let report = install_with(&machine, &mut fetch).expect("it should install adb");

    assert_eq!(
        fetch.asked(),
        vec![
            String::from("https://dl.google.com/android/repository/repository2-3.xml"),
            String::from("https://dl.google.com/android/repository/platform-tools_r37.0.3-win.zip"),
        ],
        "adb may only come from Google's own listing and the archive that listing names"
    );
    assert!(machine.exists(&PathBuf::from("/dd/platform-tools/adb.exe")), "adb.exe was not written");
    assert!(machine.exists(&PathBuf::from("/dd/platform-tools/AdbWinApi.dll")), "the dll was not written");
    assert!(report.contains("adb is in place"), "{report}");
    assert!(report.contains("matched the SHA-1 checksum"), "{report}");
}

#[test]
fn adb_already_here_is_left_alone_and_nothing_is_downloaded() {
    let machine = Rc::new(
        FakeSystem::new()
            .with_empty_file("/dd/qemu/qemu-system-x86_64.exe")
            .with_empty_file("/dd/qemu/share/bios-256k.bin")
            .with_empty_file("/dd/platform-tools/adb.exe"),
    );
    let mut fetch = ScriptedFetch::new();

    let report = install_with(&machine, &mut fetch).expect("already there is fine");

    assert!(fetch.asked().is_empty(), "nothing should be downloaded when adb is here: {:?}", fetch.asked());
    assert!(report.contains("adb is already here"), "{report}");
}

#[test]
fn a_failed_adb_download_is_named_and_does_not_hide_the_engine() {
    let machine = machine_with_engine();
    let mut fetch = ScriptedFetch::new().with_error("the site refused the connection");

    let report = install_with(&machine, &mut fetch).expect("the engine is in place, so this is a sentence");

    assert!(report.contains("already in place"), "{report}");
    assert!(report.contains("adb was not fetched"), "{report}");
    assert!(report.contains("the site refused the connection"), "{report}");
    assert!(!machine.exists(&PathBuf::from("/dd/platform-tools/adb.exe")), "a failed download must leave no adb");
}

#[test]
fn a_download_that_does_not_match_googles_checksum_is_refused() {
    let machine = machine_with_engine();
    // The listing publishes the checksum of something else, so the bytes on offer cannot be it.
    let listing = listing_for("0000000000000000000000000000000000000000", 9);
    let mut fetch = ScriptedFetch::new()
        .with_bytes(listing.into_bytes())
        .with_bytes(b"bad bytes".to_vec());

    let report = install_with(&machine, &mut fetch).expect("the engine is in place, so this is a sentence");

    assert!(report.contains("SHA-1"), "{report}");
    assert!(report.contains("nothing was unpacked"), "{report}");
    assert!(!machine.exists(&PathBuf::from("/dd/platform-tools/adb.exe")));
    assert!(machine.bytes.borrow().keys().all(|path| !path.starts_with("/dd/platform-tools")), "nothing may be written from a refused download");
}

#[test]
fn a_download_that_is_not_a_zip_is_refused_and_leaves_no_folder_behind() {
    let machine = machine_with_engine();
    let mut fetch = google_offering(b"<html>not a zip</html>".to_vec());

    let report = install_with(&machine, &mut fetch).expect("the engine is in place, so this is a sentence");

    assert!(report.contains("not a zip"), "{report}");
    assert!(!machine.exists(&PathBuf::from("/dd/platform-tools/adb.exe")));
    assert!(
        machine.bytes.borrow().keys().all(|path| !path.starts_with("/dd/platform-tools")),
        "nothing may be written from a refused download"
    );
}

#[test]
fn a_listing_that_names_no_windows_archive_is_a_sentence_not_a_guess() {
    let machine = machine_with_engine();
    let mut fetch = ScriptedFetch::new()
        .with_bytes(b"<sdk-schema></sdk-schema>".to_vec())
        .with_bytes(platform_tools());

    let report = install_with(&machine, &mut fetch).expect("the engine is in place, so this is a sentence");

    assert!(report.contains("no Windows platform-tools archive"), "{report}");
    assert_eq!(fetch.asked().len(), 1, "nothing else should be downloaded when the listing says nothing");
}
