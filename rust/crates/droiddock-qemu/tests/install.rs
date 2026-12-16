//! Putting the engine in place from the archives that ship in the repository.

use droiddock_core::engine::Engine;
use droiddock_core::EnginePaths;
use droiddock_qemu::fake_system::FakeSystem;
use droiddock_qemu::system::System;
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

    let report = engine_with(&machine).install().expect("it should install");
    assert!(report.detail.as_str().contains("files unpacked"), "{}", report.detail.as_str());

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
    let machine = Rc::new(
        FakeSystem::new()
            .with_empty_file("/dd/qemu/qemu-system-x86_64.exe")
            .with_empty_file("/dd/qemu/share/bios-256k.bin"),
    );
    let report = engine_with(&machine).install().expect("already installed is fine");
    assert!(report.detail.as_str().contains("already in place"), "{}", report.detail.as_str());
}

#[test]
fn with_no_parts_it_says_where_the_parts_should_be() {
    let machine = Rc::new(FakeSystem::new());
    let error = engine_with(&machine).install().unwrap_err().sentence();
    assert!(error.contains("engine-parts"), "{error}");
    assert!(error.contains("PowerShell build"), "{error}");
}

#[test]
fn a_part_that_is_not_an_archive_is_reported_rather_than_half_unpacked() {
    let machine = Rc::new(FakeSystem::new().with_bytes(
        "/dd/engine-parts/droiddock-engine-1of1.zip",
        b"this is not a zip".to_vec(),
    ));
    let error = engine_with(&machine).install().unwrap_err().sentence();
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

    engine_with(&machine).install().expect("it should still install");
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
    let error = engine_with(&machine).install().unwrap_err().sentence();
    assert!(error.contains("still missing"), "{error}");
}
