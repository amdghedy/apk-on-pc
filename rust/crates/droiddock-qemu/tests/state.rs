//! Saving the guest's state and resuming it.
//!
//! The rules these tests hold the code to, in the order they matter:
//! nothing is called saved until the bytes are on the disk, a save that fails leaves no state file
//! and a running guest, a resume that fails deletes the state and boots from the image with a
//! sentence, and a guest with no state file boots exactly as it always did.

use droiddock_core::engine::{Engine, GuestState};
use droiddock_core::EnginePaths;
use droiddock_qemu::fake_system::FakeSystem;
use droiddock_qemu::system::{Direction, System};
use droiddock_qemu::QemuEngine;
use std::path::PathBuf;
use std::rc::Rc;

fn paths() -> EnginePaths {
    EnginePaths::new("/dd/engine", "/dd/images")
}

fn machine() -> FakeSystem {
    FakeSystem::new()
        .with_empty_file("/dd/qemu/qemu-system-x86_64.exe")
        .with_empty_file("/dd/qemu/share/bios-256k.bin")
        .with_empty_file("/dd/qemu/share/vgabios-stdvga.bin")
        .with_empty_file("/dd/qemu/share/keymaps/en-us")
        .with_empty_file("/dd/bliss.iso")
        .with_empty_file("/dd/platform-tools/adb.exe")
        .with_file("/dd/engine/config.txt", "iso=bliss.iso\nmemory=1024\ncores=2\nport=5555\n")
}

fn engine_with(machine: &Rc<FakeSystem>) -> QemuEngine {
    QemuEngine::new(paths(), Box::new(machine.clone()))
}

fn state_path() -> PathBuf {
    PathBuf::from("/dd/engine/state.bin")
}

#[test]
fn saving_needs_a_running_guest() {
    let machine = Rc::new(machine());
    let engine = engine_with(&machine);
    let error = engine.save_state().unwrap_err().sentence();
    assert!(error.contains("not running"), "{error}");
    assert!(machine.monitor_commands().is_empty(), "nothing to ask a guest that is not there");
}

#[test]
fn a_save_writes_the_state_and_only_then_says_it_did() {
    let machine = Rc::new(
        machine()
            .with_monitor_answer("{\"return\":{}}")            // stop
            .with_monitor_answer("{\"return\":{}}")            // migrate
            .with_monitor_answer("{\"return\":{\"status\":\"completed\"}}") // query-migrate
            .with_state_move(Ok(6_210_992)),
    );
    let engine = engine_with(&machine);
    engine.boot().expect("it should boot");

    let report = engine.save_state().expect("it should save");
    assert_eq!(report.bytes, 6_210_992);
    assert!(report.detail.as_str().contains("saved"), "{}", report.detail.as_str());
    assert!(machine.read_text(&state_path()).is_some(), "the state file has to be there");

    let commands = machine.monitor_commands();
    assert!(commands.iter().any(|c| c.contains("\"stop\"")), "{commands:?}");
    assert!(commands.iter().any(|c| c.contains("\"migrate\"")), "{commands:?}");
    assert!(commands.iter().any(|c| c.contains("tcp:127.0.0.1:")), "{commands:?}");
    assert!(commands.iter().any(|c| c.contains("query-migrate")), "{commands:?}");
    // Held still to be saved, so nothing may let it go again after a save that worked.
    assert!(!commands.iter().any(|c| c.contains("\"cont\"")), "{commands:?}");
}

#[test]
fn a_save_that_fails_leaves_no_state_file_and_lets_the_guest_go_on() {
    let machine = Rc::new(
        machine()
            .with_monitor_answer("{\"return\":{}}")
            .with_monitor_answer("{\"return\":{}}")
            .with_state_move(Err(String::from("the guest never connected to the state socket"))),
    );
    let engine = engine_with(&machine);
    engine.boot().expect("it should boot");

    let error = engine.save_state().unwrap_err().sentence();
    assert!(error.contains("not saved"), "{error}");
    assert!(
        machine.read_text(&state_path()).is_none(),
        "a half-written state is worse than none"
    );
    let commands = machine.monitor_commands();
    assert!(
        commands.iter().any(|c| c.contains("\"cont\"")),
        "the guest was held still and has to be let go: {commands:?}"
    );
}

#[test]
fn a_save_that_qemu_never_calls_finished_is_not_called_saved() {
    let machine = Rc::new(
        machine()
            .with_monitor_answer("{\"return\":{}}")
            .with_monitor_answer("{\"return\":{}}")
            .with_monitor_answer("{\"return\":{\"status\":\"failed\"}}")
            .with_state_move(Ok(4096)),
    );
    let engine = engine_with(&machine);
    engine.boot().expect("it should boot");

    let error = engine.save_state().unwrap_err().sentence();
    assert!(error.contains("not saved"), "{error}");
    assert!(machine.read_text(&state_path()).is_none(), "the bytes are not the whole story");
}

#[test]
fn a_start_with_a_state_file_resumes_it() {
    let machine = Rc::new(
        machine()
            .with_file("/dd/engine/state.bin", "<state>")
            .with_state_move(Ok(6_210_992)),
    );
    let engine = engine_with(&machine);

    let report = engine.boot().expect("it should boot");
    assert!(report.detail.as_str().contains("resuming"), "{}", report.detail.as_str());

    let spawned = machine.last_spawn().expect("nothing was spawned");
    let args = spawned.args.join(" ");
    assert!(args.contains("-incoming tcp:127.0.0.1:4444"), "{args}");
    let moves = machine.state_moves.borrow();
    assert_eq!(moves.len(), 1, "{moves:?}");
    assert_eq!(moves[0].0, Direction::OutOfFile, "the file is handed to the guest");
    assert_eq!(moves[0].1, state_path());
    drop(moves);

    // A state is saved with the guest held still, so a guest that has just taken one is paused
    // until it is told to carry on. Without this it looks exactly like a resume that failed.
    let commands = machine.monitor_commands();
    assert!(
        commands.iter().any(|c| c.contains("\"cont\"")),
        "the resumed guest was never let go: {commands:?}"
    );
}

#[test]
fn a_resume_that_dies_cold_boots_and_says_so() {
    let machine = Rc::new(
        machine()
            .with_file("/dd/engine/state.bin", "<state>")
            .with_state_move(Ok(6_210_992))
            .dies_on_next_spawn(),
    );
    let engine = engine_with(&machine);

    let report = engine.boot().expect("a failed resume must still leave Android starting");
    let said = report.detail.as_str();
    assert!(said.contains("saved state was deleted"), "{said}");
    assert!(said.contains("starting from the image"), "{said}");
    assert_eq!(machine.spawn_count(), 2, "the resume, then the cold boot");
    assert!(
        machine.read_text(&state_path()).is_none(),
        "a state that could not be resumed must not be tried again"
    );

    let spawns = machine.spawns.borrow();
    assert!(spawns[0].args.join(" ").contains("-incoming"), "the first try resumes");
    assert!(
        !spawns[1].args.join(" ").contains("-incoming"),
        "the second try is a plain boot from the image"
    );
}

#[test]
fn a_guest_with_no_state_file_boots_exactly_as_before() {
    let machine = Rc::new(machine());
    let engine = engine_with(&machine);
    let report = engine.boot().expect("it should boot");
    assert!(report.detail.as_str().contains("first boot takes several minutes"), "{}", report.detail.as_str());
    let args = machine.last_spawn().expect("nothing was spawned").args.join(" ");
    assert!(!args.contains("-incoming"), "{args}");
    assert!(machine.state_moves.borrow().is_empty(), "nothing to move");
}

#[test]
fn a_resume_that_is_still_starting_is_not_called_running() {
    let machine = Rc::new(
        machine()
            .with_file("/dd/engine/state.bin", "<state>")
            .with_state_move(Ok(6_210_992))
            .at_millis(1_000_000)
            .answer_run(Ok((0, "connected".to_string())))
            .answer_run(Ok((0, "offline".to_string()))),
    );
    let engine = engine_with(&machine);
    engine.boot().expect("it should boot");
    assert_eq!(engine.status().state, GuestState::Starting);
}
