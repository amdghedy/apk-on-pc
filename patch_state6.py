def patch(path, pairs):
    s = open(path).read()
    for old, new in pairs:
        assert old in s, (path, old[:90])
        s = s.replace(old, new, 1)
    open(path, 'w').write(s)
    print('patched', path)


# ------------------------------------------------------------------ the two directions are not symmetrical
patch('rust/crates/droiddock-qemu/src/system.rs', [
("""    /// Start moving the guest's state over a loopback socket on `port`.
    ///
    /// The listener is bound before this returns, so the guest can be told the port immediately
    /// and cannot connect before anything is listening. The transfer itself runs on its own
    /// thread: a state is gigabytes and must not be moved on the window's thread.
    fn move_state(""",
"""    /// Start moving the guest's state over a loopback socket on `port`.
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
    fn move_state("""),

("""    fn move_state(
        &self,
        path: &Path,
        port: u16,
        direction: Direction,
        limit: std::time::Duration,
    ) -> Result<Box<dyn Pending>, String> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", port)).map_err(|error| {
            format!("the state socket could not be opened on port {port}: {error}")
        })?;
        listener
            .set_nonblocking(true)
            .map_err(|error| format!("the state socket would not go quiet: {error}"))?;
        let path = path.to_path_buf();
        let handle = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + limit;
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => break socket,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        if std::time::Instant::now() >= deadline {
                            return Err(String::from("the guest never connected to the state socket"));
                        }
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    Err(error) => return Err(format!("the state socket failed: {error}")),
                }
            };
            let _ = socket.set_nonblocking(false);
            match direction {
                Direction::IntoFile => {
                    let mut file = std::fs::File::create(&path)
                        .map_err(|error| format!("{}: {error}", path.display()))?;
                    let moved = std::io::copy(&mut socket, &mut file)
                        .map_err(|error| format!("the state could not be written: {error}"))?;
                    // A state that is not on the disk is not saved, so this is part of saving.
                    file.sync_all()
                        .map_err(|error| format!("the state could not be flushed to the disk: {error}"))?;
                    Ok(moved)
                }
                Direction::OutOfFile => {
                    let mut file = std::fs::File::open(&path)
                        .map_err(|error| format!("{}: {error}", path.display()))?;
                    std::io::copy(&mut file, &mut socket)
                        .map_err(|error| format!("the state could not be handed to the guest: {error}"))
                }
            }
        });
        Ok(Box::new(Transfer { handle: Some(handle) }))
    }""",
"""    fn move_state(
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
    }"""),
])

# ------------------------------------------------------------------ a resumed guest has to be let go
patch('rust/crates/droiddock-qemu/src/lib.rs', [
("""        // The guest only comes up once it has the whole state, so the transfer is part of starting
        // it. A transfer that does not finish is a guest that is waiting forever.
        if let Some(mut moving) = moving {
            if let Err(why) = moving.wait() {
                let _ = self.system.kill(pid);
                self.system.remove(&self.pid_path());
                return Err(EngineError::refused(format!(
                    "Android did not take the saved state: {why}."
                )));
            }
        }""",
"""        // The guest only comes up once it has the whole state, so the transfer is part of starting
        // it. A transfer that does not finish is a guest that is waiting forever.
        if let Some(mut moving) = moving {
            if let Err(why) = moving.wait() {
                let _ = self.system.kill(pid);
                self.system.remove(&self.pid_path());
                return Err(EngineError::refused(format!(
                    "Android did not take the saved state: {why}."
                )));
            }
            // A state is saved with the guest held still, so a guest that has just taken one is
            // paused. Without this it sits there frozen with a perfect state, looking exactly like
            // a resume that failed.
            if !self.let_guest_go_for_real() {
                let _ = self.system.kill(pid);
                self.system.remove(&self.pid_path());
                return Err(EngineError::refused(
                    "Android took the saved state but would not start running again",
                ));
            }
        }"""),

("""    /// After a save that did not work, the guest was held still. Let it go.
    fn let_guest_go(&self) {
        let _ = self.tell_guest("{\\"execute\\":\\"cont\\"}");
    }""",
"""    /// After a save that did not work, the guest was held still. Let it go.
    fn let_guest_go(&self) {
        let _ = self.tell_guest("{\\"execute\\":\\"cont\\"}");
    }

    /// Let a guest that has just taken a saved state start running, and say whether it did.
    ///
    /// The socket may not be up yet the first time, since the guest has only just started, so it
    /// is opened here and the command is tried once more before the resume is called failed.
    fn let_guest_go_for_real(&self) -> bool {
        for attempt in 0..2 {
            if attempt > 0 {
                self.monitor.replace(None);
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            self.watch();
            if let Ok(reply) = self.tell_guest("{\\"execute\\":\\"cont\\"}") {
                if reply.contains("return") {
                    return true;
                }
            }
        }
        false
    }"""),
])
print('done')
