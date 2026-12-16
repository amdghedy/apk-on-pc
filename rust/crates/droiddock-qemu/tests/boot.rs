//! The boot path, driven end to end against a scripted machine.
//!
//! Nothing here needs an emulator, a Windows machine or a guest. What it proves is the order of
//! events and the sentences: what is refused, what is spawned, what is written, and what the
//! window is told.

use droiddock_core::engine::{Engine, GuestState, ItemState};
use droiddock_core::EnginePaths;
use droiddock_qemu::fake_system::FakeSystem;
use droiddock_qemu::system::System;
use droiddock_qemu::QemuEngine;
use std::path::PathBuf;
use std::rc::Rc;

const ENGINE_DIR: &str = "/dd/engine";

fn paths() -> EnginePaths {
    EnginePaths::new(ENGINE_DIR, "/dd/images")
}

/// A product folder with everything in place.
fn ready_machine() -> FakeSystem {
    FakeSystem::new()
        .with_empty_file("/dd/qemu/qemu-system-x86_64.exe")
        .with_empty_file("/dd/qemu/share/bios-256k.bin")
        .with_empty_file("/dd/qemu/share/vgabios-stdvga.bin")
        .with_empty_file("/dd/qemu/share/keymaps/en-us")
        .with_empty_file("/dd/bliss.iso")
        .with_empty_file("/dd/platform-tools/adb.exe")
        .with_file("/dd/engine/config.txt", "iso=bliss.iso\nmemory=3072\ncores=4\nport=5555\n")
        .with_entry("/dd/apks/termux.apk")
        .with_entry("/dd/apkpc-helper.apk")
}

fn engine_with(machine: &Rc<FakeSystem>) -> QemuEngine {
    QemuEngine::new(paths(), Box::new(machine.clone()))
}

#[test]
fn an_empty_folder_says_what_is_missing_and_refuses_to_boot() {
    let machine = Rc::new(FakeSystem::new());
    let engine = engine_with(&machine);

    let report = engine.probe();
    assert!(!report.installed);
    let missing: Vec<&str> = report
        .items
        .iter()
        .filter(|item| item.state == ItemState::Missing)
        .map(|item| item.id.as_str())
        .collect();
    assert_eq!(missing, vec!["qemu", "qemushare", "iso"]);

    let error = engine.boot().unwrap_err().sentence();
    assert!(error.starts_with("Cannot start Android yet."), "{error}");
    assert!(error.contains("QEMU: not found at"), "{error}");
    assert!(error.contains("Android image: no .iso file"), "{error}");
    assert_eq!(machine.spawn_count(), 0, "nothing may be started when the check fails");
}

#[test]
fn a_ready_folder_boots_and_writes_the_process_id() {
    let machine = Rc::new(ready_machine());
    let engine = engine_with(&machine);

    let report = engine.boot().expect("it should boot");
    assert!(report.detail.as_str().contains("Android is starting"), "{}", report.detail.as_str());
    assert_eq!(machine.spawn_count(), 1);
    assert_eq!(machine.sleeps.borrow().as_slice(), &[4000]);
    let pid_file = machine.read_text(&PathBuf::from("/dd/engine/guest.pid"));
    assert_eq!(pid_file.as_deref(), Some("4242\n"));
}

#[test]
fn the_argument_list_is_the_one_the_engine_script_used() {
    let machine = Rc::new(ready_machine());
    let engine = engine_with(&machine);

    engine.boot().expect("it should boot");

    let spawned = machine.last_spawn().expect("nothing was spawned");
    let args = spawned.args.join(" ");
    for expected in [
        "-name Run APKPC guest",
        "-machine q35",
        "-cpu max",
        "-smp 4",
        "-m 3072",
        "-accel tcg,thread=multi",
        // No option ROM: the guest boots from the image, and the trimmed engine does not ship
        // the EFI network ROM that an e1000 with a default ROM asks for.
        "-device e1000,netdev=n0,romfile=",
        "-netdev user,id=n0,hostfwd=tcp:127.0.0.1:5555-:5555",
        "-display sdl",
        // An id is required on every audiodev, including the one that means no audio at all:
        // without it QEMU refuses to start with "Parameter 'id' is missing".
        "-audiodev none,id=noaudio",
        "-rtc base=utc",
        "-L /dd/qemu/share",
        "-cdrom /dd/bliss.iso",
        "-boot d",
        "-serial file:/dd/engine/serial.log",
    ] {
        assert!(args.contains(expected), "missing {expected} in {args}");
    }
    assert_eq!(spawned.program, PathBuf::from("/dd/qemu/qemu-system-x86_64.exe"));
    assert_eq!(spawned.cwd, PathBuf::from(ENGINE_DIR));
    // QEMU's own words go to files, so a guest that dies at once can say why.
    assert_eq!(spawned.err, PathBuf::from("/dd/engine/qemu-err.log"));
    assert_eq!(spawned.out, PathBuf::from("/dd/engine/qemu-out.log"));
    // The control socket: the only way to know the guest reset, and the way save state will ask
    // it to write itself out.
    assert!(
        args.contains("-qmp tcp:127.0.0.1:4444,server=on,wait=off"),
        "missing the control socket in {args}"
    );
    assert_eq!(
        machine.read_text(&PathBuf::from("/dd/engine/qmp-port.txt")).as_deref(),
        Some("4444\n"),
        "the port has to outlive this process, so a reopened window can find a running guest"
    );
}

#[test]
fn a_guest_that_dies_at_once_is_reported_with_its_last_words() {
    let machine = Rc::new(
        ready_machine()
            .writes_on_spawn("/dd/engine/serial.log", "Booting\nKernel panic - not syncing: no usable memory\n")
            .answer_spawn(Ok(777))
            .dies_on_spawn(),
    );
    let engine = engine_with(&machine);

    let error = engine.boot().unwrap_err().sentence();
    assert!(error.contains("stopped straight away"), "{error}");
    assert!(error.contains("Kernel panic"), "{error}");
    assert!(
        machine.read_text(&PathBuf::from("/dd/engine/guest.pid")).is_none(),
        "a dead guest must not leave a pid file behind"
    );
}

#[test]
fn a_failed_spawn_is_reported_rather_than_swallowed() {
    let machine = Rc::new(ready_machine().answer_spawn(Err("permission denied".to_string())));
    let engine = engine_with(&machine);

    let error = engine.boot().unwrap_err().sentence();
    assert!(error.contains("Windows would not start QEMU"), "{error}");
    assert!(error.contains("permission denied"), "{error}");
}

#[test]
fn a_guest_already_running_is_not_started_twice() {
    let machine = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242),
    );
    let engine = engine_with(&machine);

    let report = engine.boot().expect("already running is not an error");
    assert!(report.detail.as_str().contains("already running"), "{}", report.detail.as_str());
    assert_eq!(machine.spawn_count(), 0);
}

#[test]
fn status_tells_the_three_states_apart() {
    let idle = Rc::new(ready_machine());
    assert_eq!(engine_with(&idle).status().state, GuestState::NotRunning);

    // Running, but adb has not seen it yet: the list is the answer, and it is empty.
    let starting = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242)
            .answer_run(Ok((0, "connected to 127.0.0.1:5555".to_string())))
            .answer_run(Ok((0, "List of devices attached\n\n".to_string()))),
    );
    assert_eq!(engine_with(&starting).status().state, GuestState::Starting);

    // Running and answering.
    let running = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242)
            .answer_run(Ok((0, "connected to 127.0.0.1:5555".to_string())))
            .answer_run(Ok((0, "List of devices attached\n127.0.0.1:5555\tdevice\n".to_string()))),
    );
    let status = engine_with(&running).status();
    assert_eq!(status.state, GuestState::Running);
    assert!(status.detail.as_str().contains("reachable"), "{}", status.detail.as_str());
}

#[test]
fn a_boot_that_succeeds_says_how_long_it_took_and_writes_it_down() {
    // The guest was started 125 seconds ago by the fake clock, and adb answers now.
    let machine = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242)
            .with_file("/dd/engine/boot-start.txt", "4242 1000\n")
            .answer_run(Ok((0, "connected to 127.0.0.1:5555".to_string())))
            .answer_run(Ok((0, "List of devices attached\n127.0.0.1:5555\tdevice\n".to_string()))),
    );
    // The fake clock says 126 seconds have passed since the guest was started at 1 second.
    machine.clock.set(126_000);
    let status = engine_with(&machine).status();
    assert_eq!(status.state, GuestState::Running);
    assert!(
        status.detail.as_str().contains("reachable after 125 seconds"),
        "{}",
        status.detail.as_str()
    );
    let log = machine.read_text(&PathBuf::from("/dd/RunAPKPC-boot-times.log")).unwrap_or_default();
    assert!(log.contains("seconds_to_adb=125"), "{log}");
}

#[test]
fn adb_is_asked_less_often_than_the_window_ticks() {
    // Two process launches every five seconds is what endpoint protection reads as beaconing. The
    // window still ticks every five seconds; the question is asked every fifteen while starting.
    let machine = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242)
            .answer_run(Ok((0, "connected to 127.0.0.1:5555".to_string())))
            .answer_run(Ok((0, "List of devices attached\n\n".to_string())))
            .answer_run(Ok((0, "connected to 127.0.0.1:5555".to_string())))
            .answer_run(Ok((0, "List of devices attached\n\n".to_string()))),
    );
    machine.clock.set(1_000_000);
    let engine = engine_with(&machine);

    engine.status();
    assert_eq!(machine.run_count(), 2, "one ask, which is two processes");
    machine.clock.set(1_005_000);
    engine.status();
    assert_eq!(machine.run_count(), 2, "five seconds later it must not ask again");
    machine.clock.set(1_016_000);
    engine.status();
    assert_eq!(machine.run_count(), 4, "after fifteen seconds it asks again");
}

#[test]
fn a_guest_that_is_not_there_is_never_called_reachable() {
    // The exact text adb prints when the device does not exist. A search for the word "device"
    // finds it, which is how a guest that was not running came to be reported as reachable.
    let machine = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242)
            .answer_run(Ok((0, "failed to connect to '127.0.0.1:5555': Connection refused".to_string())))
            .answer_run(Ok((0, "List of devices attached\n\n".to_string()))),
    );
    let status = engine_with(&machine).status();
    assert_eq!(status.state, GuestState::Starting, "{}", status.detail.as_str());
    assert!(!status.detail.as_str().contains("reachable"), "{}", status.detail.as_str());
}

#[test]
fn the_starting_line_says_how_long_it_has_been_and_which_stage_it_is_in() {
    let found = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242)
            .answer_run(Ok((0, "connected to 127.0.0.1:5555".to_string())))
            .answer_run(Ok((0, "List of devices attached\n127.0.0.1:5555\toffline\n".to_string()))),
    );
    let status = engine_with(&found).status();
    assert_eq!(status.state, GuestState::Starting);
    let line = status.detail.as_str();
    assert!(line.starts_with("Android is starting: "), "{line}");
    assert!(line.contains("adb found it and is waiting"), "{line}");

    let unseen = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242)
            .answer_run(Ok((0, "connected to 127.0.0.1:5555".to_string())))
            .answer_run(Ok((0, "List of devices attached\n\n".to_string()))),
    );
    let line = engine_with(&unseen).status().detail.as_str().to_string();
    assert!(line.contains("adb has not found it yet"), "{line}");
}

#[test]
fn a_running_guest_without_adb_is_not_claimed_to_be_reachable() {
    let machine = Rc::new(
        FakeSystem::new()
            .with_empty_file("/dd/qemu/qemu-system-x86_64.exe")
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242),
    );
    let status = engine_with(&machine).status();
    assert_eq!(status.state, GuestState::Starting);
    assert!(
        status.detail.as_str().contains("adb is not in platform-tools yet"),
        "{}",
        status.detail.as_str()
    );
}

#[test]
fn stopping_kills_the_guest_and_forgets_it() {
    let machine = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242),
    );
    let engine = engine_with(&machine);

    engine.stop().expect("stop should work");
    assert_eq!(machine.kills.borrow().as_slice(), &[4242]);
    assert!(machine.read_text(&PathBuf::from("/dd/engine/guest.pid")).is_none());
    assert_eq!(engine.status().state, GuestState::NotRunning);

    // Stopping something that is not running is not an error.
    engine.stop().expect("stopping twice is fine");
}

#[test]
fn installing_needs_a_running_guest() {
    let machine = Rc::new(
        FakeSystem::new()
            .with_empty_file("/dd/platform-tools/adb.exe")
            .with_entry("/dd/apks/termux.apk"),
    );
    let error = engine_with(&machine)
        .install_apk(&PathBuf::from("/dd/apks/termux.apk"))
        .unwrap_err()
        .sentence();
    assert!(error.contains("not running"), "{error}");
}

#[test]
fn installing_without_adb_says_where_to_get_it() {
    let machine = Rc::new(FakeSystem::new().with_entry("/dd/apks/termux.apk"));
    let error = engine_with(&machine)
        .install_apk(&PathBuf::from("/dd/apks/termux.apk"))
        .unwrap_err()
        .sentence();
    assert!(error.contains("adb.exe was not found"), "{error}");
}

#[test]
fn installing_passes_the_apk_to_adb_and_believes_its_answer() {
    let machine = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242)
            .answer_run(Ok((0, "connected".to_string())))
            .answer_run(Ok((0, "Performing Streamed Install\nSuccess".to_string()))),
    );
    let report = engine_with(&machine)
        .install_apk(&PathBuf::from("/dd/apks/termux.apk"))
        .expect("it should install");
    assert!(report.detail.as_str().contains("termux.apk"), "{}", report.detail.as_str());

    let calls = machine.runs.borrow();
    let install = calls.last().expect("no adb call");
    assert!(install.1.contains(&"install".to_string()));
    assert!(install.1.contains(&"/dd/apks/termux.apk".to_string()));
}

#[test]
fn a_refused_install_quotes_android_rather_than_inventing_a_reason() {
    let machine = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242)
            .answer_run(Ok((0, "connected".to_string())))
            .answer_run(Ok((1, "Failure [INSTALL_FAILED_NO_MATCHING_ABIS]".to_string()))),
    );
    let error = engine_with(&machine)
        .install_apk(&PathBuf::from("/dd/apks/termux.apk"))
        .unwrap_err()
        .sentence();
    assert!(error.contains("INSTALL_FAILED_NO_MATCHING_ABIS"), "{error}");
}

#[test]
fn opening_an_app_asks_android_to_start_that_component() {
    let machine = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242)
            .answer_run(Ok((0, "Starting: Intent".to_string()))),
    );
    engine_with(&machine)
        .open_app("com.termux", "com.termux.app.TermuxActivity")
        .expect("it should open");
    let calls = machine.runs.borrow();
    let last = calls.last().expect("no adb call");
    assert!(last.1.contains(&"shell".to_string()));
    assert!(last.1.contains(&"com.termux/com.termux.app.TermuxActivity".to_string()));
}

#[test]
fn a_bad_port_stops_the_boot_before_anything_is_spawned() {
    let machine = Rc::new(ready_machine().with_file("/dd/engine/config.txt", "iso=bliss.iso\nport=80\n"));
    let error = engine_with(&machine).boot().unwrap_err().sentence();
    assert!(error.contains("Port"), "{error}");
    assert_eq!(machine.spawn_count(), 0);
}

#[test]
fn an_image_in_the_images_folder_is_found() {
    // The footer points at an images folder, so an image put there has to be the one that boots.
    let machine = Rc::new(
        FakeSystem::new()
            .with_empty_file("/dd/qemu/qemu-system-x86_64.exe")
            .with_empty_file("/dd/qemu/share/bios-256k.bin")
            .with_empty_file("/dd/qemu/share/vgabios-stdvga.bin")
            .with_empty_file("/dd/qemu/share/keymaps/en-us")
            .with_empty_file("/dd/images/bliss.iso"),
    );
    let engine = engine_with(&machine);
    let report = engine.probe();
    let image = report.items.iter().find(|item| item.id == "iso").expect("an image item");
    assert_eq!(image.state, ItemState::Ok, "{}", image.detail);
    assert!(image.detail.contains("bliss.iso"), "{}", image.detail);
    let booted = engine.boot().expect("it should boot with the image from the images folder");
    assert!(booted.detail.as_str().contains("Android is starting"), "{}", booted.detail.as_str());
}

#[test]
fn a_missing_rom_the_command_line_needs_is_refused_by_name_not_by_qemu() {
    // What happened on the sandbox: the engine had been trimmed and no longer shipped the EFI
    // network ROM, QEMU refused at once, and its refusal went to standard error, which nothing
    // was reading.
    let machine = Rc::new(
        FakeSystem::new()
            .with_empty_file("/dd/qemu/qemu-system-x86_64.exe")
            .with_empty_file("/dd/qemu/share/bios-256k.bin")
            .with_empty_file("/dd/bliss.iso"),
    );
    let engine = engine_with(&machine);
    let error = engine.boot().unwrap_err().sentence();
    assert!(error.contains("missing from qemu"), "{error}");
    assert!(error.contains("vgabios-stdvga.bin"), "{error}");
    assert!(error.contains("keymaps/en-us"), "{error}");
    assert_eq!(machine.spawn_count(), 0, "nothing may be started with a file missing");
}

#[test]
fn what_qemu_wrote_to_its_own_output_is_quoted_when_it_dies_at_once() {
    // QEMU says why on standard error, not on the serial port.
    let machine = Rc::new(
        ready_machine()
            .writes_on_spawn("/dd/engine/qemu-err.log", "failed to find romfile efi-e1000.rom\n")
            .answer_spawn(Ok(778))
            .dies_on_spawn(),
    );
    let engine = engine_with(&machine);
    let error = engine.boot().unwrap_err().sentence();
    assert!(error.contains("stopped straight away"), "{error}");
    assert!(error.contains("efi-e1000.rom"), "{error}");
}

#[test]
fn typing_text_reaches_android_as_one_input_command() {
    let machine = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242)
            .answer_run(Ok((0, "connected".to_string())))
            .answer_run(Ok((0, String::new()))),
    );
    engine_with(&machine).type_text("hello world").expect("it should type");

    let calls = machine.runs.borrow();
    let typed = calls.last().expect("no adb call");
    assert_eq!(
        typed.1,
        vec![
            String::from("-s"),
            String::from("127.0.0.1:5555"),
            String::from("shell"),
            String::from("input"),
            String::from("text"),
            String::from("hello%sworld"),
        ]
    );
}

#[test]
fn text_android_refuses_is_quoted_rather_than_called_typed() {
    let machine = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242)
            .answer_run(Ok((0, "connected".to_string())))
            .answer_run(Ok((1, "Error: Invalid arguments for command: text".to_string()))),
    );
    let error = engine_with(&machine).type_text("hello").unwrap_err().sentence();
    assert!(error.contains("Invalid arguments"), "{error}");
}

#[test]
fn typing_without_android_running_says_so_before_touching_adb() {
    let machine = Rc::new(ready_machine());
    let error = engine_with(&machine).type_text("hello").unwrap_err().sentence();
    assert!(error.contains("Android is not running"), "{error}");
    assert!(machine.runs.borrow().is_empty(), "nothing should be run");
}

#[test]
fn the_screen_size_is_asked_for_by_its_own_command() {
    let machine = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242)
            .answer_run(Ok((0, "connected".to_string())))
            .answer_run(Ok((0, String::new()))),
    );
    engine_with(&machine).set_display_size(1280, 720).expect("it should be accepted");

    let calls = machine.runs.borrow();
    let asked = calls.last().expect("no adb call");
    assert_eq!(
        asked.1,
        vec![
            String::from("-s"),
            String::from("127.0.0.1:5555"),
            String::from("shell"),
            String::from("wm"),
            String::from("size"),
            String::from("1280x720"),
        ]
    );
}

#[test]
fn a_refused_screen_size_quotes_android() {
    let machine = Rc::new(
        ready_machine()
            .with_file("/dd/engine/guest.pid", "4242\n")
            .with_alive(4242)
            .answer_run(Ok((0, "connected".to_string())))
            .answer_run(Ok((1, "Error: bad size".to_string()))),
    );
    let error = engine_with(&machine).set_display_size(1280, 720).unwrap_err().sentence();
    assert!(error.contains("1280x720"), "{error}");
    assert!(error.contains("bad size"), "{error}");
}
