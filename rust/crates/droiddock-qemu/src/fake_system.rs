//! A machine that is not a machine: a scripted filesystem and process table for the tests.

use crate::system::{Monitor, System};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spawned {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Where the program's own output was sent.
    pub out: PathBuf,
    pub err: PathBuf,
}

#[derive(Default)]
pub struct FakeSystem {
    pub files: RefCell<HashMap<PathBuf, String>>,
    /// Files whose content is not text, such as an archive or an image.
    pub bytes: RefCell<HashMap<PathBuf, Vec<u8>>>,
    pub dirs: RefCell<HashMap<PathBuf, Vec<PathBuf>>>,
    pub alive: RefCell<HashSet<u32>>,
    pub spawns: RefCell<Vec<Spawned>>,
    pub spawn_answer: RefCell<VecDeque<Result<u32, String>>>,
    pub runs: RefCell<Vec<(PathBuf, Vec<String>)>>,
    pub run_answer: RefCell<VecDeque<Result<(i32, String), String>>>,
    pub kills: RefCell<Vec<u32>>,
    /// When set, a started program is not left running: it dies before the grace period ends.
    pub dies_on_spawn: std::cell::Cell<bool>,
    /// A guest that dies on the next start only, so a failed resume can be followed by a cold boot.
    pub dies_on_next_spawn: std::cell::Cell<bool>,
    /// Files a program writes as soon as it starts, such as the guest's serial log.
    pub on_spawn: RefCell<Vec<(PathBuf, String)>>,
    /// Folders that stand in for PATH.
    pub path_entries: RefCell<Vec<PathBuf>>,
    pub sleeps: RefCell<Vec<u64>>,
    /// The fake clock, in milliseconds since the epoch.
    pub clock: std::cell::Cell<u64>,
    /// What this machine claims about its memory and its processors. `None` means it says nothing.
    pub host_memory: std::cell::Cell<Option<(u64, u64)>>,
    pub host_cores: std::cell::Cell<Option<u32>>,
    /// The port handed out for the control socket.
    pub free_port: std::cell::Cell<Option<u16>>,
    /// What the control socket will say and what it is told. Shared so the socket the engine holds
    /// can answer after this machine is only reachable through a clone.
    pub monitor_script: std::rc::Rc<RefCell<MonitorScript>>,
    /// What moving the guest's state comes to.
    pub move_state_answer: RefCell<VecDeque<Result<u64, String>>>,
    /// Every state transfer asked for, as (direction, path, port).
    pub state_moves: RefCell<Vec<(crate::system::Direction, PathBuf, u16)>>,
    /// How many times a control socket was opened, so a test can see it is not opened twice.
    pub monitor_opens: std::cell::Cell<usize>,
    /// Whether the control socket refuses to connect at all.
    pub monitor_refused: std::cell::Cell<bool>,
}

impl FakeSystem {
    pub fn new() -> Self {
        let machine = Self::default();
        // A machine that hands out a port for the control socket unless a test says otherwise.
        machine.free_port.set(Some(4444));
        machine
    }

    /// A file with content, plus the folder entries a directory listing would show.
    pub fn with_file(self, path: &str, text: &str) -> Self {
        self.files.borrow_mut().insert(PathBuf::from(path), text.to_string());
        self.with_entry(path)
    }

    /// An empty file, for binaries and images where only its existence matters.
    pub fn with_empty_file(self, path: &str) -> Self {
        self.with_file(path, "")
    }

    /// A binary file, for archives and images.
    pub fn with_bytes(self, path: &str, data: Vec<u8>) -> Self {
        self.bytes.borrow_mut().insert(PathBuf::from(path), data);
        self.with_entry(path)
    }

    /// A name that shows up when its folder is listed.
    pub fn with_entry(self, path: &str) -> Self {
        let path = PathBuf::from(path);
        if let Some(parent) = path.parent() {
            self.dirs
                .borrow_mut()
                .entry(parent.to_path_buf())
                .or_default()
                .push(path);
        }
        self
    }

    pub fn with_alive(self, pid: u32) -> Self {
        self.alive.borrow_mut().insert(pid);
        self
    }

    /// What the next `spawn` returns.
    pub fn answer_spawn(self, answer: Result<u32, String>) -> Self {
        self.spawn_answer.borrow_mut().push_back(answer);
        self
    }

    /// Set the fake clock.
    /// A guest whose control socket reports this many resets, on every look.
    pub fn with_monitor_resets(self, resets: usize) -> Self {
        self.monitor_script.borrow_mut().reports.push_back(crate::qmp::Report {
            resets,
            note: String::from("{\"event\":\"RESET\"}"),
        });
        self
    }

    /// What the control socket answers to every command, in order.
    pub fn with_monitor_answer(self, answer: &str) -> Self {
        self.monitor_script.borrow_mut().answers.push_back(answer.to_string());
        self
    }

    /// Every command the control socket was sent.
    pub fn monitor_commands(&self) -> Vec<String> {
        self.monitor_script.borrow().commands.clone()
    }

    /// What moving the state comes to.
    pub fn with_state_move(self, answer: Result<u64, String>) -> Self {
        self.move_state_answer.borrow_mut().push_back(answer);
        self
    }

    /// A guest with no control socket at all.
    pub fn without_monitor(self) -> Self {
        self.monitor_refused.set(true);
        self
    }

    /// A machine with this much memory: total, then available.
    pub fn with_host_memory(self, total_mb: u64, available_mb: u64) -> Self {
        self.host_memory.set(Some((total_mb, available_mb)));
        self
    }

    pub fn with_host_cores(self, cores: u32) -> Self {
        self.host_cores.set(Some(cores));
        self
    }

    pub fn at_millis(self, millis: u64) -> Self {
        self.clock.set(millis);
        self
    }

    /// A program that starts and is gone by the time anyone looks.
    /// The next guest started dies at once; the one after it lives.
    pub fn dies_on_next_spawn(self) -> Self {
        self.dies_on_next_spawn.set(true);
        self
    }

    pub fn dies_on_spawn(self) -> Self {
        self.dies_on_spawn.set(true);
        self
    }

    /// A file the started program writes immediately.
    pub fn writes_on_spawn(self, path: &str, text: &str) -> Self {
        self.on_spawn
            .borrow_mut()
            .push((PathBuf::from(path), text.to_string()));
        self
    }

    /// What the next `run` returns.
    pub fn answer_run(self, answer: Result<(i32, String), String>) -> Self {
        self.run_answer.borrow_mut().push_back(answer);
        self
    }

    pub fn spawn_count(&self) -> usize {
        self.spawns.borrow().len()
    }

    pub fn last_spawn(&self) -> Option<Spawned> {
        self.spawns.borrow().last().cloned()
    }

    pub fn run_count(&self) -> usize {
        self.runs.borrow().len()
    }
}

/// What a scripted control socket says and hears.
#[derive(Default)]
pub struct MonitorScript {
    pub reports: VecDeque<crate::qmp::Report>,
    pub commands: Vec<String>,
    pub answers: VecDeque<String>,
}

/// A control socket that says what the test scripted, one report per look.
struct FakeMonitor {
    script: std::rc::Rc<RefCell<MonitorScript>>,
}

impl Monitor for FakeMonitor {
    fn drain(&mut self) -> crate::qmp::Report {
        self.script
            .borrow_mut()
            .reports
            .pop_front()
            .unwrap_or_else(|| crate::qmp::Report { resets: 0, note: String::new() })
    }

    fn command(&mut self, json: &str) -> Result<String, String> {
        let mut script = self.script.borrow_mut();
        script.commands.push(json.to_string());
        Ok(script
            .answers
            .pop_front()
            .unwrap_or_else(|| String::from("{\"return\":{}}")))
    }
}

/// A state transfer that finished before it started.
struct FakePending {
    answer: Option<Result<u64, String>>,
}

impl crate::system::Pending for FakePending {
    fn wait(&mut self) -> Result<u64, String> {
        self.answer.take().unwrap_or(Ok(0))
    }
}

impl System for FakeSystem {
    fn exists(&self, path: &Path) -> bool {
        self.files.borrow().contains_key(path)
            || self.bytes.borrow().contains_key(path)
            || self.dirs.borrow().contains_key(path)
            || self.dirs.borrow().values().any(|names| names.iter().any(|name| name == path))
    }

    fn read_text(&self, path: &Path) -> Option<String> {
        self.files.borrow().get(path).cloned()
    }

    fn read_bytes(&self, path: &Path) -> Option<Vec<u8>> {
        if let Some(data) = self.bytes.borrow().get(path) {
            return Some(data.clone());
        }
        self.files.borrow().get(path).map(|text| text.clone().into_bytes())
    }

    fn write_bytes(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        self.bytes.borrow_mut().insert(path.to_path_buf(), bytes.to_vec());
        Ok(())
    }

    fn write_text(&self, path: &Path, text: &str) -> Result<(), String> {
        self.files.borrow_mut().insert(path.to_path_buf(), text.to_string());
        Ok(())
    }

    fn remove(&self, path: &Path) {
        self.files.borrow_mut().remove(path);
        self.bytes.borrow_mut().remove(path);
    }

    fn list_dir(&self, path: &Path) -> Vec<PathBuf> {
        self.dirs.borrow().get(path).cloned().unwrap_or_default()
    }

    fn file_size(&self, path: &Path) -> Option<u64> {
        self.files.borrow().get(path).map(|text| text.len() as u64)
    }

    fn is_alive(&self, pid: u32) -> bool {
        self.alive.borrow().contains(&pid)
    }

    fn kill(&self, pid: u32) -> Result<(), String> {
        self.kills.borrow_mut().push(pid);
        self.alive.borrow_mut().remove(&pid);
        Ok(())
    }

    fn spawn(
        &self,
        program: &Path,
        args: &[String],
        cwd: &Path,
        out: &Path,
        err: &Path,
    ) -> Result<u32, String> {
        self.spawns.borrow_mut().push(Spawned {
            program: program.to_path_buf(),
            args: args.to_vec(),
            cwd: cwd.to_path_buf(),
            out: out.to_path_buf(),
            err: err.to_path_buf(),
        });
        for (path, text) in self.on_spawn.borrow().iter() {
            self.files.borrow_mut().insert(path.clone(), text.clone());
        }
        let answer = match self.spawn_answer.borrow_mut().pop_front() {
            Some(answer) => answer,
            None => Ok(4242),
        };
        // A process that was just started is running until something says otherwise.
        if let Ok(pid) = &answer {
            let once = self.dies_on_next_spawn.replace(false);
            if !self.dies_on_spawn.get() && !once {
                self.alive.borrow_mut().insert(*pid);
            }
        }
        answer
    }

    fn run(&self, program: &Path, args: &[String]) -> Result<(i32, String), String> {
        self.runs.borrow_mut().push((program.to_path_buf(), args.to_vec()));
        match self.run_answer.borrow_mut().pop_front() {
            Some(answer) => answer,
            None => Ok((0, String::new())),
        }
    }

    fn find_on_path(&self, name: &str) -> Option<PathBuf> {
        self.path_entries
            .borrow()
            .iter()
            .map(|folder| folder.join(name))
            .find(|candidate| self.files.borrow().contains_key(candidate))
    }

    fn sleep_ms(&self, ms: u64) {
        self.sleeps.borrow_mut().push(ms);
    }

    fn now_millis(&self) -> u64 {
        self.clock.get()
    }
    fn host_memory_mb(&self) -> Option<(u64, u64)> {
        self.host_memory.get()
    }
    fn host_cores(&self) -> Option<u32> {
        self.host_cores.get()
    }
    fn free_port(&self) -> Option<u16> {
        self.free_port.get()
    }
    fn open_monitor(&self, _port: u16) -> Option<Box<dyn Monitor>> {
        if self.monitor_refused.get() {
            return None;
        }
        self.monitor_opens.set(self.monitor_opens.get() + 1);
        Some(Box::new(FakeMonitor { script: self.monitor_script.clone() }))
    }

    fn move_state(
        &self,
        path: &Path,
        port: u16,
        direction: crate::system::Direction,
        _limit: std::time::Duration,
    ) -> Result<Box<dyn crate::system::Pending>, String> {
        self.state_moves.borrow_mut().push((direction, path.to_path_buf(), port));
        let answer = self
            .move_state_answer
            .borrow_mut()
            .pop_front()
            .unwrap_or(Ok(1024));
        match &answer {
            Ok(bytes) => {
                // A transfer that worked leaves the bytes where they belong.
                if direction == crate::system::Direction::IntoFile {
                    self.files.borrow_mut().insert(path.to_path_buf(), String::from("<state>"));
                }
                Ok(Box::new(FakePending { answer: Some(Ok(*bytes)) }))
            }
            Err(why) => Ok(Box::new(FakePending { answer: Some(Err(why.clone())) })),
        }
    }
}

/// So a test can hand the engine a machine and still read its records afterwards.
impl System for std::rc::Rc<FakeSystem> {
    fn exists(&self, path: &Path) -> bool {
        (**self).exists(path)
    }
    fn read_text(&self, path: &Path) -> Option<String> {
        (**self).read_text(path)
    }
    fn read_bytes(&self, path: &Path) -> Option<Vec<u8>> {
        (**self).read_bytes(path)
    }
    fn write_bytes(&self, path: &Path, bytes: &[u8]) -> Result<(), String> {
        (**self).write_bytes(path, bytes)
    }
    fn write_text(&self, path: &Path, text: &str) -> Result<(), String> {
        (**self).write_text(path, text)
    }
    fn remove(&self, path: &Path) {
        (**self).remove(path)
    }
    fn list_dir(&self, path: &Path) -> Vec<PathBuf> {
        (**self).list_dir(path)
    }
    fn file_size(&self, path: &Path) -> Option<u64> {
        (**self).file_size(path)
    }
    fn is_alive(&self, pid: u32) -> bool {
        (**self).is_alive(pid)
    }
    fn kill(&self, pid: u32) -> Result<(), String> {
        (**self).kill(pid)
    }
    fn spawn(
        &self,
        program: &Path,
        args: &[String],
        cwd: &Path,
        out: &Path,
        err: &Path,
    ) -> Result<u32, String> {
        (**self).spawn(program, args, cwd, out, err)
    }
    fn run(&self, program: &Path, args: &[String]) -> Result<(i32, String), String> {
        (**self).run(program, args)
    }
    fn find_on_path(&self, name: &str) -> Option<PathBuf> {
        (**self).find_on_path(name)
    }
    fn sleep_ms(&self, ms: u64) {
        (**self).sleep_ms(ms);
    }
    fn now_millis(&self) -> u64 {
        (**self).now_millis()
    }
    fn host_memory_mb(&self) -> Option<(u64, u64)> {
        (**self).host_memory_mb()
    }
    fn host_cores(&self) -> Option<u32> {
        (**self).host_cores()
    }
    fn free_port(&self) -> Option<u16> {
        (**self).free_port()
    }
    fn open_monitor(&self, port: u16) -> Option<Box<dyn Monitor>> {
        (**self).open_monitor(port)
    }
    fn move_state(
        &self,
        path: &Path,
        port: u16,
        direction: crate::system::Direction,
        limit: std::time::Duration,
    ) -> Result<Box<dyn crate::system::Pending>, String> {
        (**self).move_state(path, port, direction, limit)
    }
}
