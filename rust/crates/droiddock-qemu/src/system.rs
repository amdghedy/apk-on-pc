//! Everything this backend does to the machine, behind one trait.
//!
//! The engine never calls `std::process` or `std::fs` directly. It asks a [`System`]. That is what
//! lets the whole boot path - preflight, spawn, the four-second check, the serial tail, adb - be
//! tested on a machine with no emulator and no Windows.

use std::path::{Path, PathBuf};

/// What the backend can observe and change outside itself.
pub trait System {
    fn exists(&self, path: &Path) -> bool;
    fn read_text(&self, path: &Path) -> Option<String>;
    fn read_bytes(&self, path: &Path) -> Option<Vec<u8>>;
    fn write_bytes(&self, path: &Path, bytes: &[u8]) -> Result<(), String>;
    fn write_text(&self, path: &Path, text: &str) -> Result<(), String>;
    fn remove(&self, path: &Path);
    fn list_dir(&self, path: &Path) -> Vec<PathBuf>;
    fn file_size(&self, path: &Path) -> Option<u64>;

    /// Is this process still running?
    fn is_alive(&self, pid: u32) -> bool;
    /// Stop it, hard. The guest has no reason to cooperate on the way out.
    fn kill(&self, pid: u32) -> Result<(), String>;

    /// Start a program detached, with its own output going to two files, and hand back its
    /// process id.
    ///
    /// The redirection is not a nicety. QEMU writes the reason it will not start to its standard
    /// error, not to the serial port, so a startup failure that only read the serial log looked
    /// like a guest that died without saying anything, when it had said exactly what was wrong.
    fn spawn(
        &self,
        program: &Path,
        args: &[String],
        cwd: &Path,
        out: &Path,
        err: &Path,
    ) -> Result<u32, String>;

    /// Run a program to completion. Returns the exit code and everything it printed.
    fn run(&self, program: &Path, args: &[String]) -> Result<(i32, String), String>;

    /// Find a program on PATH, for tools the user installed themselves such as adb.
    fn find_on_path(&self, name: &str) -> Option<PathBuf>;

    fn sleep_ms(&self, ms: u64);

    /// Milliseconds since the Unix epoch. The boot timing is measured against this.
    fn now_millis(&self) -> u64;

    /// This machine's physical memory, total and available, in megabytes. `None` when the machine
    /// cannot be asked, in which case nothing is claimed about it.
    fn host_memory_mb(&self) -> Option<(u64, u64)>;

    /// How many processors this machine has, if it can be asked.
    fn host_cores(&self) -> Option<u32>;

    /// A port on this machine that nothing is using, for the guest's control socket. `None` when
    /// one cannot be found, in which case the guest is started without a socket and the window
    /// says nothing about resets rather than guessing.
    fn free_port(&self) -> Option<u16>;

    /// Connect to the control socket the guest was told to listen on.
    fn open_monitor(&self, port: u16) -> Option<Box<dyn Monitor>>;

    /// Start moving the guest's state over a loopback socket on `port`.
    ///
    /// The two directions are not symmetrical, and getting them the wrong way round makes the
    /// feature fail in a way that looks like a QEMU fault:
    ///
    /// * Saving: `migrate tcp:host:port` makes QEMU the source, so it connects to us. The listener
    ///   is bound before this returns, so the guest can be told the port at once and cannot
    ///   connect before something is listening.
    /// * Resuming: `-incoming tcp:host:port` makes QEMU the destination, and QEMU binds the port
    ///   and waits. We connect to it and send the state. Binding it here would make QEMU refuse
    ///   with "Failed to find an available port".
    ///
    /// Either way the bytes move on their own thread: a state is large and must not be moved on
    /// the window's thread.
    fn move_state(
        &self,
        path: &Path,
        port: u16,
        direction: Direction,
        limit: std::time::Duration,
    ) -> Result<Box<dyn Pending>, String>;
}

/// A connection to the guest's control socket.
pub trait Monitor {
    /// Read whatever is waiting. Never waits for something that will not come: the window asks
    /// this every few seconds and has to stay responsive.
    fn drain(&mut self) -> crate::qmp::Report;

    /// Send one command and hand back its reply line.
    fn command(&mut self, json: &str) -> Result<String, String>;
}

/// Which way the guest's state is going.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// The guest is sending its state and it lands in the file.
    IntoFile,
    /// The file is handed to a guest that is waiting for it.
    OutOfFile,
}

/// A state transfer running on its own thread.
pub trait Pending {
    /// Wait for it to finish, and say how many bytes moved.
    fn wait(&mut self) -> Result<u64, String>;
}

/// The folder to start a program in.
///
/// Windows answers CreateProcess with ERROR_DIRECTORY (267) when the working directory does not
/// exist, and names the program rather than the folder, so the message reads as if the program
/// were wrong. The engine folder is only created when something writes into it, so a product
/// folder that has never saved a setting does not have one yet. Make it; if that cannot be done,
/// start the program in its own folder, which has to exist because the program is in it.
fn working_directory(program: &Path, cwd: &Path) -> PathBuf {
    if std::fs::create_dir_all(cwd).is_ok() && cwd.is_dir() {
        return cwd.to_path_buf();
    }
    program
        .parent()
        .filter(|folder| folder.is_dir())
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The real machine.
#[derive(Debug, Default, Clone, Copy)]
pub struct RealSystem;

impl System for RealSystem {
    fn exists(&self, path: &Path) -> bool {
        path.exists()
    }

    fn read_text(&self, path: &Path) -> Option<String> {
        std::fs::read_to_string(path).ok()
    }

    fn read_bytes(&self, path: &Path) -> Option<Vec<u8>> {
        std::fs::read(path).ok()
    }

    fn write_bytes(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(path, bytes).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn write_text(&self, path: &Path, text: &str) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn remove(&self, path: &Path) {
        let _ = std::fs::remove_file(path);
    }

    fn list_dir(&self, path: &Path) -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(path)
            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default();
        found.sort();
        found
    }

    fn file_size(&self, path: &Path) -> Option<u64> {
        std::fs::metadata(path).ok().map(|meta| meta.len())
    }

    fn is_alive(&self, pid: u32) -> bool {
        if pid == 0 {
            return false;
        }
        #[cfg(windows)]
        {
            // tasklist ships with Windows and needs no rights to list your own processes.
            let output = std::process::Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/NH"])
                .output();
            match output {
                Ok(output) => String::from_utf8_lossy(&output.stdout).contains(&pid.to_string()),
                Err(_) => false,
            }
        }
        #[cfg(not(windows))]
        {
            std::process::Command::new("kill")
                .args(["-0", &pid.to_string()])
                .status()
                .map(|status| status.success())
                .unwrap_or(false)
        }
    }

    fn kill(&self, pid: u32) -> Result<(), String> {
        #[cfg(windows)]
        let status = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .output();
        #[cfg(not(windows))]
        let status = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .output();

        match status {
            Ok(output) if output.status.success() => Ok(()),
            Ok(output) => Err(String::from_utf8_lossy(&output.stderr).trim().to_string()),
            Err(error) => Err(error.to_string()),
        }
    }

    fn spawn(
        &self,
        program: &Path,
        args: &[String],
        cwd: &Path,
        out: &Path,
        err: &Path,
    ) -> Result<u32, String> {
        let working = working_directory(program, cwd);
        let out_file =
            std::fs::File::create(out).map_err(|e| format!("{}: {e}", out.display()))?;
        let err_file =
            std::fs::File::create(err).map_err(|e| format!("{}: {e}", err.display()))?;
        let child = std::process::Command::new(program)
            .args(args)
            .current_dir(&working)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::from(out_file))
            .stderr(std::process::Stdio::from(err_file))
            .spawn()
            .map_err(|e| format!("{}: {e}", program.display()))?;
        Ok(child.id())
    }

    fn run(&self, program: &Path, args: &[String]) -> Result<(i32, String), String> {
        let output = std::process::Command::new(program)
            .args(args)
            .output()
            .map_err(|e| format!("{}: {e}", program.display()))?;
        let mut text = String::from_utf8_lossy(&output.stdout).to_string();
        let errors = String::from_utf8_lossy(&output.stderr);
        if !errors.trim().is_empty() {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&errors);
        }
        Ok((output.status.code().unwrap_or(-1), text))
    }

    fn find_on_path(&self, name: &str) -> Option<PathBuf> {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|folder| folder.join(name))
            .find(|candidate| candidate.is_file())
    }

    fn sleep_ms(&self, ms: u64) {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }

    fn now_millis(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_millis() as u64)
            .unwrap_or(0)
    }

    fn host_memory_mb(&self) -> Option<(u64, u64)> {
        host::memory_mb()
    }

    fn host_cores(&self) -> Option<u32> {
        std::thread::available_parallelism().ok().map(|count| count.get() as u32)
    }

    fn free_port(&self) -> Option<u16> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
        let port = listener.local_addr().ok()?.port();
        drop(listener);
        Some(port)
    }

    fn open_monitor(&self, port: u16) -> Option<Box<dyn Monitor>> {
        crate::qmp::QmpMonitor::open(port, std::time::Duration::from_millis(400))
            .ok()
            .map(|monitor| Box::new(monitor) as Box<dyn Monitor>)
    }

    fn move_state(
        &self,
        path: &Path,
        port: u16,
        direction: Direction,
        limit: std::time::Duration,
    ) -> Result<Box<dyn Pending>, String> {
        let path = path.to_path_buf();
        match direction {
            Direction::IntoFile => {
                // Bound here, in the caller, so the guest cannot be told the port before
                // something is listening on it.
                let listener = std::net::TcpListener::bind(("127.0.0.1", port)).map_err(|error| {
                    format!("the state socket could not be opened on port {port}: {error}")
                })?;
                listener
                    .set_nonblocking(true)
                    .map_err(|error| format!("the state socket would not go quiet: {error}"))?;
                let handle = std::thread::spawn(move || {
                    let deadline = std::time::Instant::now() + limit;
                    let mut socket = loop {
                        match listener.accept() {
                            Ok((socket, _)) => break socket,
                            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                                if std::time::Instant::now() >= deadline {
                                    return Err(String::from(
                                        "the guest never connected to the state socket",
                                    ));
                                }
                                std::thread::sleep(std::time::Duration::from_millis(50));
                            }
                            Err(error) => return Err(format!("the state socket failed: {error}")),
                        }
                    };
                    let _ = socket.set_nonblocking(false);
                    let mut file = std::fs::File::create(&path)
                        .map_err(|error| format!("{}: {error}", path.display()))?;
                    let moved = std::io::copy(&mut socket, &mut file)
                        .map_err(|error| format!("the state could not be written: {error}"))?;
                    // A state that is not on the disk is not saved, so this is part of saving.
                    file.sync_all().map_err(|error| {
                        format!("the state could not be flushed to the disk: {error}")
                    })?;
                    Ok(moved)
                });
                Ok(Box::new(Transfer { handle: Some(handle) }))
            }
            Direction::OutOfFile => {
                // Nothing to bind: QEMU was started with -incoming on this port and is the one
                // listening. It needs a moment to get there, so the connect is retried.
                let handle = std::thread::spawn(move || {
                    let deadline = std::time::Instant::now() + limit;
                    let mut socket = loop {
                        match std::net::TcpStream::connect(("127.0.0.1", port)) {
                            Ok(socket) => break socket,
                            Err(error) => {
                                if std::time::Instant::now() >= deadline {
                                    return Err(format!(
                                        "the guest never accepted the state on port {port}: {error}"
                                    ));
                                }
                                std::thread::sleep(std::time::Duration::from_millis(50));
                            }
                        }
                    };
                    let _ = socket.set_nonblocking(false);
                    let mut file = std::fs::File::open(&path)
                        .map_err(|error| format!("{}: {error}", path.display()))?;
                    std::io::copy(&mut file, &mut socket).map_err(|error| {
                        format!("the state could not be handed to the guest: {error}")
                    })
                });
                Ok(Box::new(Transfer { handle: Some(handle) }))
            }
        }
    }
}

impl Monitor for crate::qmp::QmpMonitor {
    fn drain(&mut self) -> crate::qmp::Report {
        crate::qmp::QmpMonitor::drain(self)
    }

    fn command(&mut self, json: &str) -> Result<String, String> {
        crate::qmp::QmpMonitor::command(self, json)
    }
}

/// One transfer, and the thread doing it.
struct Transfer {
    handle: Option<std::thread::JoinHandle<Result<u64, String>>>,
}

impl Pending for Transfer {
    fn wait(&mut self) -> Result<u64, String> {
        match self.handle.take() {
            Some(handle) => handle
                .join()
                .unwrap_or_else(|_| Err(String::from("the state transfer stopped unexpectedly"))),
            None => Err(String::from("the state transfer was already waited for")),
        }
    }
}

/// What the machine itself says about its memory.
///
/// A guest asked for more memory than the machine has does not fail politely. QEMU cannot allocate
/// it, or the guest kernel resets in a loop, and both look like a slow boot. Asking first turns
/// that into a sentence before anything is started.
mod host {
    #[cfg(windows)]
    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }

    #[cfg(windows)]
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    }

    /// Total and available physical memory in megabytes, or `None` when it cannot be read.
    #[cfg(windows)]
    pub fn memory_mb() -> Option<(u64, u64)> {
        let mut status = MemoryStatusEx {
            length: core::mem::size_of::<MemoryStatusEx>() as u32,
            ..Default::default()
        };
        let asked = unsafe { GlobalMemoryStatusEx(&mut status) };
        if asked == 0 || status.total_phys == 0 {
            return None;
        }
        const MB: u64 = 1024 * 1024;
        Some((status.total_phys / MB, status.avail_phys / MB))
    }

    #[cfg(not(windows))]
    pub fn memory_mb() -> Option<(u64, u64)> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_working_directory_that_does_not_exist_yet_is_made() {
        let root = std::env::temp_dir().join("runapkpc-spawn-test");
        let _ = std::fs::remove_dir_all(&root);
        let program = root.join("qemu").join("qemu-system-x86_64.exe");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, b"not really a program").unwrap();

        let engine = root.join("engine");
        assert!(!engine.exists());
        let chosen = working_directory(&program, &engine);
        assert_eq!(chosen, engine, "the engine folder is made and then used");
        assert!(engine.is_dir());
    }

    #[test]
    fn a_folder_that_cannot_be_made_falls_back_to_the_program_s_own_folder() {
        let root = std::env::temp_dir().join("runapkpc-spawn-test-2");
        let _ = std::fs::remove_dir_all(&root);
        let program = root.join("qemu").join("qemu-system-x86_64.exe");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, b"not really a program").unwrap();

        // A file where the folder should be: the folder cannot be made.
        let blocked = root.join("engine");
        std::fs::write(&blocked, b"a file, not a folder").unwrap();
        let chosen = working_directory(&program, &blocked);
        assert_eq!(chosen, root.join("qemu"));
    }
}

#[cfg(test)]
mod state_tests {
    use super::*;
    use std::io::{Read, Write};

    fn temp_state(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(name);
        let _ = std::fs::remove_file(&path);
        path
    }

    /// QEMU's `-incoming tcp:` form is the destination: QEMU binds the port and waits, so this
    /// side connects and sends. Getting this backwards makes QEMU refuse to start at all with
    /// "Failed to find an available port", which is how the mistake was found.
    #[test]
    fn resuming_connects_to_a_guest_that_is_listening() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let received = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = received.clone();
        std::thread::spawn(move || {
            if let Ok((mut socket, _)) = listener.accept() {
                let mut buffer = Vec::new();
                let _ = socket.read_to_end(&mut buffer);
                *sink.lock().unwrap() = buffer;
            }
        });

        let path = temp_state("runapkpc-resume-test.bin");
        std::fs::write(&path, b"guest state here").unwrap();
        let mut moving = RealSystem
            .move_state(&path, port, Direction::OutOfFile, std::time::Duration::from_secs(5))
            .expect("a transfer");
        assert_eq!(moving.wait().expect("it should move"), 16);
        assert_eq!(&*received.lock().unwrap(), b"guest state here");
    }

    /// Saving is the other way round: `migrate tcp:` makes QEMU the source, so this side listens
    /// and the guest connects to it.
    #[test]
    fn saving_listens_and_takes_what_the_guest_sends() {
        let port = RealSystem.free_port().expect("a free port");
        let path = temp_state("runapkpc-save-test.bin");
        let mut moving = RealSystem
            .move_state(&path, port, Direction::IntoFile, std::time::Duration::from_secs(5))
            .expect("a transfer");

        let mut socket = std::net::TcpStream::connect(("127.0.0.1", port)).expect("the socket");
        socket.write_all(b"state bytes").expect("it should send");
        drop(socket);

        assert_eq!(moving.wait().expect("it should move"), 11);
        assert_eq!(std::fs::read(&path).unwrap(), b"state bytes");
    }

    #[test]
    fn a_guest_that_never_connects_is_a_sentence_not_a_hang() {
        let port = RealSystem.free_port().expect("a free port");
        let path = temp_state("runapkpc-noshow-test.bin");
        let mut moving = RealSystem
            .move_state(&path, port, Direction::IntoFile, std::time::Duration::from_millis(300))
            .expect("a transfer");
        let error = moving.wait().unwrap_err();
        assert!(error.contains("never connected"), "{error}");
    }
}
