//! The guest's control socket, as much of it as this program needs.
//!
//! QEMU can be started with `-qmp tcp:127.0.0.1:PORT,server=on,wait=off` and then speaks a small
//! line-delimited JSON protocol on that socket. Two things need it and they are the same two
//! things: knowing when the guest resets, because a guest that resets looks exactly like a slow
//! boot, and saving the machine's state to a file, which is a command on this socket.
//!
//! This is not a general QMP client. It reads the greeting, says hello, and then reads what QEMU
//! sends without being asked. Commands are added when a feature needs one.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::Duration;

/// What the socket said since the last look.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// How many times the guest has reset since this connection was opened.
    pub resets: usize,
    /// The last event QEMU sent, trimmed, for the log and for a sentence.
    pub note: String,
}

pub struct QmpMonitor {
    reader: BufReader<TcpStream>,
    writer: TcpStream,
    /// Bytes that arrived without a newline yet. A read can stop mid-line, and half a message read
    /// twice is worse than half a message read once.
    buffer: String,
    resets: usize,
    note: String,
    closed: bool,
}

impl QmpMonitor {
    /// Connect and say hello. Until the handshake finishes QEMU ignores everything else.
    pub fn open(port: u16, wait: Duration) -> Result<QmpMonitor, String> {
        let address = format!("127.0.0.1:{port}");
        let writer = TcpStream::connect(&address)
            .map_err(|error| format!("the control socket at {address} did not answer: {error}"))?;
        writer
            .set_read_timeout(Some(wait))
            .map_err(|error| format!("the control socket would not take a timeout: {error}"))?;
        let reader = BufReader::new(
            writer
                .try_clone()
                .map_err(|error| format!("the control socket could not be read: {error}"))?,
        );
        let mut monitor = QmpMonitor {
            reader,
            writer,
            buffer: String::new(),
            resets: 0,
            note: String::new(),
            closed: false,
        };
        monitor.handshake()?;
        // After the handshake the socket is only read, and reading must never wait: the window
        // asks for this on its own thread every few seconds, and waiting there four times a
        // minute is a window that stutters.
        monitor
            .writer
            .set_nonblocking(true)
            .map_err(|error| format!("the control socket would not go quiet: {error}"))?;
        Ok(monitor)
    }

    fn handshake(&mut self) -> Result<(), String> {
        let greeting = self.read_line()?;
        if !greeting.contains("\"QMP\"") {
            return Err(format!("the control socket did not greet: {greeting}"));
        }
        self.send("{\"execute\":\"qmp_capabilities\"}")?;
        // Events may arrive before the reply to the command; anything else is a refusal.
        for _ in 0..8 {
            let line = self.read_line()?;
            if line.contains("\"return\"") {
                return Ok(());
            }
            if line.contains("\"error\"") {
                return Err(format!("QEMU refused the monitor handshake: {line}"));
            }
            self.take_note(&line);
        }
        Err(String::from("the control socket never answered the handshake"))
    }

    /// Send one command and return its reply line. Events that arrive first are kept.
    ///
    /// A command has to wait for its answer, so the socket is made blocking for the length of it
    /// and put back to quiet afterwards. Save state is the feature that needs this.
    pub fn command(&mut self, json: &str) -> Result<String, String> {
        self.writer
            .set_nonblocking(false)
            .map_err(|error| format!("the control socket would not take a command: {error}"))?;
        let answer = self.command_while_blocking(json);
        let _ = self.writer.set_nonblocking(true);
        answer
    }

    fn command_while_blocking(&mut self, json: &str) -> Result<String, String> {
        self.send(json)?;
        for _ in 0..64 {
            let line = self.read_line()?;
            if line.contains("\"return\"") || line.contains("\"error\"") {
                return Ok(line);
            }
            self.take_note(&line);
        }
        Err(String::from("the control socket sent no reply"))
    }

    fn send(&mut self, line: &str) -> Result<(), String> {
        let mut bytes = String::from(line);
        bytes.push('\n');
        self.writer
            .write_all(bytes.as_bytes())
            .and_then(|_| self.writer.flush())
            .map_err(|error| format!("the control socket would not take a command: {error}"))
    }

    /// One complete line, waiting for it if need be. Used for the handshake, where waiting is the
    /// point.
    fn read_line(&mut self) -> Result<String, String> {
        let mut line = String::new();
        match self.reader.read_line(&mut line) {
            Ok(0) => {
                self.closed = true;
                Err(String::from("the control socket closed"))
            }
            Ok(_) => Ok(line),
            Err(error) => Err(format!("the control socket said nothing: {error}")),
        }
    }

    fn take_note(&mut self, line: &str) {
        if !line.contains("\"event\"") {
            return;
        }
        if line.contains("\"RESET\"") {
            self.resets += 1;
        }
        let trimmed: String = line.trim().chars().take(200).collect();
        self.note = trimmed;
    }

    /// Read everything waiting, without waiting for more than the timeout.
    pub fn drain(&mut self) -> Report {
        if self.closed {
            return Report { resets: self.resets, note: self.note.clone() };
        }
        loop {
            let mut chunk = String::new();
            match self.reader.read_line(&mut chunk) {
                Ok(0) => {
                    self.closed = true;
                    break;
                }
                Ok(_) => self.buffer.push_str(&chunk),
                Err(_) => {
                    // A timeout is the normal way this ends: nothing more is waiting. Anything
                    // half-read is kept for the next look.
                    self.buffer.push_str(&chunk);
                    break;
                }
            }
        }
        while let Some(index) = self.buffer.find('\n') {
            let line: String = self.buffer.drain(..=index).collect();
            self.take_note(&line);
        }
        Report { resets: self.resets, note: self.note.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::net::TcpListener;
    use std::thread;

    /// A socket that speaks like QEMU: greeting, then the reply to the handshake, then whatever
    /// the test asks for.
    fn fake_qemu(script: Vec<&'static str>) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("an address").port();
        thread::spawn(move || {
            if let Ok((mut socket, _)) = listener.accept() {
                let _ = socket.write_all(b"{\"QMP\":{\"version\":{},\"capabilities\":[]}}\n");
                let mut reader = BufReader::new(socket.try_clone().expect("a clone"));
                let mut hello = String::new();
                let _ = reader.read_line(&mut hello);
                let _ = socket.write_all(b"{\"return\":{}}\n");
                for line in script {
                    let _ = socket.write_all(line.as_bytes());
                    let _ = socket.write_all(b"\n");
                }
                // Hold the socket open so the reader times out instead of seeing a close.
                thread::sleep(std::time::Duration::from_millis(600));
            }
        });
        port
    }

    #[test]
    fn the_handshake_is_done_before_anything_else() {
        let port = fake_qemu(vec![]);
        let monitor = QmpMonitor::open(port, Duration::from_millis(300));
        assert!(monitor.is_ok(), "{:?}", monitor.err());
    }

    #[test]
    fn a_reset_event_is_counted_and_other_events_are_not() {
        let port = fake_qemu(vec![
            "{\"event\":\"RESET\",\"data\":{\"reason\":\"guest-reset\"}}",
            "{\"event\":\"STOP\"}",
            "{\"event\":\"RESET\",\"data\":{\"reason\":\"guest-reset\"}}",
        ]);
        let mut monitor = QmpMonitor::open(port, Duration::from_millis(300)).expect("a monitor");
        thread::sleep(std::time::Duration::from_millis(120));
        let report = monitor.drain();
        assert_eq!(report.resets, 2, "{report:?}");
        assert!(report.note.contains("RESET"), "{report:?}");
        // Asking again does not count them twice.
        let again = monitor.drain();
        assert_eq!(again.resets, 2, "{again:?}");
    }

    #[test]
    fn a_socket_that_says_nothing_is_a_sentence_not_a_hang() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("an address").port();
        // Accept and then say nothing at all: the greeting never arrives.
        thread::spawn(move || {
            let _ = listener.accept();
            thread::sleep(std::time::Duration::from_millis(600));
        });
        let started = std::time::Instant::now();
        let monitor = QmpMonitor::open(port, Duration::from_millis(200));
        assert!(monitor.is_err(), "a silent socket must not be called a monitor");
        assert!(started.elapsed() < std::time::Duration::from_secs(2), "it must give up");
    }

    #[test]
    fn a_port_with_nothing_on_it_is_a_sentence() {
        // Port 1 on localhost: nothing listens there, and it must not be a panic.
        let monitor = QmpMonitor::open(1, Duration::from_millis(200));
        assert!(monitor.is_err());
    }
}
