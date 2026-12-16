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

    /// Start a program detached and hand back its process id.
    fn spawn(&self, program: &Path, args: &[String], cwd: &Path) -> Result<u32, String>;

    /// Run a program to completion. Returns the exit code and everything it printed.
    fn run(&self, program: &Path, args: &[String]) -> Result<(i32, String), String>;

    /// Find a program on PATH, for tools the user installed themselves such as adb.
    fn find_on_path(&self, name: &str) -> Option<PathBuf>;

    fn sleep_ms(&self, ms: u64);

    /// Milliseconds since the Unix epoch. The boot timing is measured against this.
    fn now_millis(&self) -> u64;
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

    fn spawn(&self, program: &Path, args: &[String], cwd: &Path) -> Result<u32, String> {
        let child = std::process::Command::new(program)
            .args(args)
            .current_dir(cwd)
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
}
