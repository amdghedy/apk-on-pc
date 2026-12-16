//! Memory: what the machine can give, what the settings ask for, and what a guest does when it
//! cannot get it.
//!
//! All three were learned the hard way on a sandbox with 1982 MB, where a guest asked for 3072
//! reset in a loop and the window called it "starting" forever.

use droiddock_core::engine::{Engine, GuestState, ItemState};
use droiddock_core::EnginePaths;
use droiddock_qemu::fake_system::FakeSystem;
use droiddock_qemu::system::System;
use droiddock_qemu::QemuEngine;
use std::rc::Rc;

fn paths() -> EnginePaths {
    EnginePaths::new("/dd/engine", "/dd/images")
}

fn machine(memory: u32) -> FakeSystem {
    FakeSystem::new()
        .with_empty_file("/dd/qemu/qemu-system-x86_64.exe")
        .with_empty_file("/dd/qemu/share/bios-256k.bin")
        .with_empty_file("/dd/qemu/share/vgabios-stdvga.bin")
        .with_empty_file("/dd/qemu/share/keymaps/en-us")
        .with_empty_file("/dd/bliss.iso")
        .with_empty_file("/dd/platform-tools/adb.exe")
        .with_file(
            "/dd/engine/config.txt",
            &format!("iso=bliss.iso\nmemory={memory}\ncores=4\nport=5555\n"),
        )
}

fn engine_with(machine: &Rc<FakeSystem>) -> QemuEngine {
    QemuEngine::new(paths(), Box::new(machine.clone()))
}

#[test]
fn a_guest_asked_for_more_memory_than_the_machine_has_is_refused_before_anything_starts() {
    let machine = Rc::new(machine(3072).with_host_memory(1982, 1200));
    let engine = engine_with(&machine);

    let report = engine.probe();
    let item = report.items.iter().find(|item| item.id == "memory").expect("a memory item");
    assert_eq!(item.state, ItemState::Missing);
    assert!(item.detail.contains("3072"), "{}", item.detail);
    assert!(item.detail.contains("1982"), "{}", item.detail);

    let error = engine.boot().unwrap_err().sentence();
    assert!(error.contains("Memory"), "{error}");
    assert_eq!(machine.spawn_count(), 0, "nothing may be started with too much memory asked for");
}

#[test]
fn asking_for_more_than_is_free_is_a_warning_and_the_guest_still_starts() {
    // 8 GB in the machine but only 1 GB free right now: worth saying, not worth refusing.
    let machine = Rc::new(machine(3072).with_host_memory(8192, 1000));
    let engine = engine_with(&machine);

    let report = engine.probe();
    let item = report.items.iter().find(|item| item.id == "memory").expect("a memory item");
    assert_eq!(item.state, ItemState::Warn, "{}", item.detail);
    assert!(item.fix.contains("Settings"), "{}", item.fix);

    engine.boot().expect("a warning must not stop the guest");
    assert_eq!(machine.spawn_count(), 1);
}

#[test]
fn a_number_the_machine_can_give_is_reported_as_fine() {
    let machine = Rc::new(machine(3072).with_host_memory(16384, 12000));
    let engine = engine_with(&machine);
    let report = engine.probe();
    let item = report.items.iter().find(|item| item.id == "memory").expect("a memory item");
    assert_eq!(item.state, ItemState::Ok, "{}", item.detail);
}

#[test]
fn a_machine_that_cannot_be_asked_is_not_judged() {
    let machine = Rc::new(machine(3072));
    let engine = engine_with(&machine);
    let report = engine.probe();
    assert!(report.items.iter().all(|item| item.id != "memory"), "nothing to claim");
    engine.boot().expect("it should boot");
}

#[test]
fn the_first_settings_file_asks_for_what_this_machine_can_give() {
    // 1982 MB in total with 1500 free, and two processors.
    let machine = Rc::new(machine(3072).with_host_memory(1982, 1500).with_host_cores(2));
    let engine = engine_with(&machine);
    let text = engine.starter_settings().expect("a starter file");
    assert!(text.contains("memory=1024"), "{text}");
    assert!(text.contains("cores=2"), "{text}");
    assert!(text.contains("port=5555"), "{text}");
    assert!(text.contains("1982 MB"), "the file says where the numbers came from: {text}");

    // And the numbers it wrote are numbers the machine can give.
    machine.files.borrow_mut().insert(
        std::path::PathBuf::from("/dd/engine/config.txt"),
        text.clone(),
    );
    let report = engine.probe();
    let item = report.items.iter().find(|item| item.id == "memory").expect("a memory item");
    assert_eq!(item.state, ItemState::Ok, "{}", item.detail);
}

#[test]
fn a_guest_that_starts_over_twice_is_not_called_a_slow_boot() {
    let machine = Rc::new(
        machine(1024)
            .with_host_memory(1982, 1500)
            .with_monitor_resets(2)
            .at_millis(1_000_000)
            .answer_run(Ok((0, "connected".to_string())))
            .answer_run(Ok((0, "offline".to_string()))),
    );
    let engine = engine_with(&machine);
    engine.boot().expect("it should boot");

    machine.clock.set(1_060_000);
    let status = engine.status();
    assert_eq!(status.state, GuestState::Unreachable);
    assert!(status.detail.as_str().contains("started over 2 times"), "{}", status.detail.as_str());
    assert!(status.detail.as_str().contains("memory"), "{}", status.detail.as_str());
}

#[test]
fn one_restart_is_reported_as_a_restart_and_not_as_a_failure_yet() {
    let machine = Rc::new(
        machine(1024)
            .with_host_memory(1982, 1500)
            .with_monitor_resets(1)
            .at_millis(1_000_000)
            .answer_run(Ok((0, "connected".to_string())))
            .answer_run(Ok((0, "offline".to_string()))),
    );
    let engine = engine_with(&machine);
    engine.boot().expect("it should boot");

    machine.clock.set(1_060_000);
    let status = engine.status();
    assert_eq!(status.state, GuestState::Starting);
    assert!(status.detail.as_str().contains("started over once"), "{}", status.detail.as_str());
}

#[test]
fn the_control_socket_is_opened_once_and_kept() {
    // A connection per look would drop every reset that happened in between.
    let machine = Rc::new(
        machine(1024)
            .with_host_memory(1982, 1500)
            .at_millis(1_000_000)
            .answer_run(Ok((0, "connected".to_string())))
            .answer_run(Ok((0, "offline".to_string()))),
    );
    let engine = engine_with(&machine);
    engine.boot().expect("it should boot");
    for _ in 0..3 {
        let _ = engine.status();
    }
    assert_eq!(machine.monitor_opens.get(), 1, "one socket, kept open");
}

#[test]
fn a_guest_with_no_control_socket_is_not_judged_about_resets() {
    let machine = Rc::new(
        machine(1024)
            .with_host_memory(1982, 1500)
            .without_monitor()
            .at_millis(1_000_000)
            .answer_run(Ok((0, "connected".to_string())))
            .answer_run(Ok((0, "offline".to_string()))),
    );
    let engine = engine_with(&machine);
    engine.boot().expect("it should boot");
    machine.clock.set(1_060_000);
    let status = engine.status();
    assert_eq!(status.state, GuestState::Starting);
    assert!(!status.detail.as_str().contains("started over"), "{}", status.detail.as_str());
}
