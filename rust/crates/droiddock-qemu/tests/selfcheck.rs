//! The check that has to be readable on somebody else's screen.

use droiddock_core::EnginePaths;
use droiddock_qemu::fake_system::FakeSystem;
use droiddock_qemu::{selfcheck, QemuEngine};
use std::path::PathBuf;
use std::rc::Rc;

fn engine_with(machine: &Rc<FakeSystem>) -> QemuEngine {
    QemuEngine::new(EnginePaths::new("/dd/engine", "/dd/images"), Box::new(machine.clone()))
}

fn ready_machine() -> FakeSystem {
    FakeSystem::new()
        .with_empty_file("/dd/qemu/qemu-system-x86_64.exe")
        .with_empty_file("/dd/qemu/share/bios-256k.bin")
        .with_empty_file("/dd/qemu/share/vgabios-stdvga.bin")
        .with_empty_file("/dd/qemu/share/keymaps/en-us")
        .with_empty_file("/dd/platform-tools/adb.exe")
        .with_empty_file("/dd/images/Bliss-v15.9.2-x86_64-OFFICIAL-foss-20241011.iso")
}

#[test]
fn on_a_bare_machine_every_step_names_itself_and_the_summary_names_the_first_failure() {
    let machine = Rc::new(FakeSystem::new());
    let steps = selfcheck::run(&engine_with(&machine), &PathBuf::from("/dd/images"), None);

    let names: Vec<&str> = steps.iter().map(|step| step.name).collect();
    assert_eq!(
        names,
        vec!["The emulator", "adb", "Android image", "Android running", "Installing an app", "Starting an app"]
    );
    assert!(steps[0].ok == false && !steps[0].skipped, "the emulator should be a real failure");
    assert!(steps[4].skipped && steps[5].skipped, "nothing to install means not tried, not failed");

    let summary = selfcheck::summary(&steps);
    assert!(summary.as_str().contains("The emulator failed"), "{}", summary.as_str());
    assert!(
        summary.as_str().contains("bios-256k.bin"),
        "the failing step's own words should be in the sentence: {}",
        summary.as_str()
    );
    assert!(summary.as_str().chars().count() <= 113, "the status line is one line: {}", summary.as_str());
}

#[test]
fn every_line_says_ok_failed_or_not_tried_in_plain_words() {
    let machine = Rc::new(FakeSystem::new());
    let steps = selfcheck::run(&engine_with(&machine), &PathBuf::from("/dd/images"), None);
    let lines: Vec<String> = steps.iter().map(|step| step.line()).collect();
    assert!(lines[0].contains("FAILED"), "{}", lines[0]);
    assert!(lines[4].contains("not tried"), "{}", lines[4]);
    for line in &lines {
        assert!(
            line.contains("ok") || line.contains("FAILED") || line.contains("not tried"),
            "every line has a verdict: {line}"
        );
    }
}

#[test]
fn a_machine_with_everything_but_a_guest_says_the_guest_is_the_one_thing_missing() {
    let machine = Rc::new(ready_machine());
    let steps = selfcheck::run(&engine_with(&machine), &PathBuf::from("/dd/images"), None);

    assert!(steps[0].ok, "{}", steps[0].line());
    assert!(steps[1].ok, "{}", steps[1].line());
    assert!(steps[2].ok, "{}", steps[2].line());
    assert!(!steps[3].ok && !steps[3].skipped, "{}", steps[3].line());
    assert!(steps[3].detail.contains("not running"), "{}", steps[3].detail);
    let summary = selfcheck::summary(&steps);
    assert!(summary.as_str().contains("Android running failed"), "{}", summary.as_str());
}

#[test]
fn the_image_line_says_whether_it_is_the_file_whose_checksum_is_published() {
    let machine = Rc::new(ready_machine());
    let steps = selfcheck::run(&engine_with(&machine), &PathBuf::from("/dd/images"), None);
    let image = &steps[2];
    assert!(image.detail.contains("does not match the published SHA-256"), "{}", image.detail);
}
