//! The boot timing: seconds from spawn to adb reachable, written where it can be read later.

use droiddock_core::engine::Engine;
use droiddock_core::EnginePaths;
use droiddock_qemu::fake_system::FakeSystem;
use droiddock_qemu::system::System;
use droiddock_qemu::QemuEngine;
use std::path::PathBuf;
use std::rc::Rc;

fn paths() -> EnginePaths {
    EnginePaths::new("/dd/engine", "/dd/images")
}

fn ready_machine() -> FakeSystem {
    FakeSystem::new()
        .with_empty_file("/dd/qemu/qemu-system-x86_64.exe")
        .with_empty_file("/dd/qemu/share/bios-256k.bin")
        .with_empty_file("/dd/qemu/share/vgabios-stdvga.bin")
        .with_empty_file("/dd/qemu/share/keymaps/en-us")
        .with_empty_file("/dd/bliss.iso")
        .with_empty_file("/dd/platform-tools/adb.exe")
        .with_file("/dd/engine/config.txt", "iso=bliss.iso\nmemory=3072\ncores=4\nport=5555\n")
}

#[test]
fn the_seconds_to_reachable_are_logged_and_shown_in_the_status() {
    // The two calls the engine makes to ask: connect, then the list of devices, which shows the
    // guest as online.
    let machine = Rc::new(
        ready_machine()
            .at_millis(1_000_000)
            .answer_run(Ok((0, "connected to 127.0.0.1:5555".to_string())))
            .answer_run(Ok((0, "List of devices attached\n127.0.0.1:5555\tdevice\n".to_string()))),
    );
    let engine = QemuEngine::new(paths(), Box::new(machine.clone()));

    engine.boot().expect("it should boot");
    assert!(
        machine
            .read_text(&PathBuf::from("/dd/engine/boot-start.txt"))
            .is_some(),
        "the start time was not recorded"
    );

    // Five minutes and twelve seconds after the spawn, the guest is reachable.
    machine.clock.set(1_000_000 + 312_000);
    let status = engine.status();
    assert!(
        status.detail.as_str().contains("after 312 seconds"),
        "{}",
        status.detail.as_str()
    );

    let log = machine.read_text(&PathBuf::from("/dd/RunAPKPC-boot-times.log")).expect("no log");
    assert_eq!(log.lines().count(), 1, "{log}");
    assert!(log.contains("seconds_to_adb=312"), "{log}");
    assert!(log.contains("cores=4"), "{log}");
    assert!(log.contains("memory=3072"), "{log}");

    // Asking again does not write a second line for the same boot.
    let status_again = engine.status();
    assert!(!status_again.detail.as_str().contains("after"), "{}", status_again.detail.as_str());
    let log_again = machine.read_text(&PathBuf::from("/dd/RunAPKPC-boot-times.log")).expect("no log");
    assert_eq!(log_again.lines().count(), 1, "{log_again}");
}

#[test]
fn a_boot_that_never_becomes_reachable_is_not_logged_as_one() {
    let machine = Rc::new(
        ready_machine()
            .at_millis(1_000_000)
            .answer_run(Ok((0, "connected".to_string())))
            .answer_run(Ok((0, "offline".to_string()))),
    );
    let engine = QemuEngine::new(paths(), Box::new(machine.clone()));
    engine.boot().expect("it should boot");

    machine.clock.set(1_060_000);
    let status = engine.status();
    assert!(status.detail.as_str().contains("starting"), "{}", status.detail.as_str());
    assert!(machine.read_text(&PathBuf::from("/dd/RunAPKPC-boot-times.log")).is_none());
}
