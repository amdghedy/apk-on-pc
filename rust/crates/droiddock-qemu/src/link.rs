//! The piece that turns the engine's adb into the stream's [`Link`].
//!
//! `droiddock-stream` knows the order of the pipeline but nothing about adb or sockets. This is
//! where those live: `adb forward`, starting the helper activity, and opening the socket. Every
//! adb call goes through [`System`], so the argument lists are tested without adb.

use crate::system::System;
use droiddock_stream::{Connection, Link};
use std::net::TcpStream;
use std::path::PathBuf;

/// The helper's package and activity, from `helper/app/.../AndroidManifest.xml`.
pub const HELPER_PACKAGE: &str = "com.runapkapponpc.helper";
pub const HELPER_ACTIVITY: &str = "com.runapkapponpc.helper.MainActivity";

/// Opens the socket. Separate from the link so a test can supply its own.
pub trait Connector {
    fn open(&mut self, port: u16) -> Result<Box<dyn Connection>, String>;
}

/// The real one.
#[derive(Debug, Default, Clone, Copy)]
pub struct TcpConnector;

impl Connector for TcpConnector {
    fn open(&mut self, port: u16) -> Result<Box<dyn Connection>, String> {
        let stream = TcpStream::connect(("127.0.0.1", port))
            .map_err(|error| format!("127.0.0.1:{port}: {error}"))?;
        let _ = stream.set_nodelay(true);
        Ok(Box::new(stream))
    }
}

/// `adb`-backed link for one app.
pub struct AdbLink {
    system: Box<dyn System>,
    adb: PathBuf,
    address: String,
    connector: Box<dyn Connector>,
}

impl AdbLink {
    pub fn new(
        system: Box<dyn System>,
        adb: PathBuf,
        port: u16,
        connector: Box<dyn Connector>,
    ) -> Self {
        Self { system, adb, address: format!("127.0.0.1:{port}"), connector }
    }

    /// The shipping link: the real machine, the real socket.
    pub fn for_product(system: Box<dyn System>, adb: PathBuf, port: u16) -> Self {
        Self::new(system, adb, port, Box::new(TcpConnector))
    }

    fn run(&mut self, args: &[&str]) -> Result<String, String> {
        let owned: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        let (code, output) = self
            .system
            .run(&self.adb, &owned)
            .map_err(|why| format!("adb could not be run: {why}"))?;
        if code != 0 {
            return Err(output.trim().to_string());
        }
        Ok(output)
    }
}

impl Link for AdbLink {
    fn forward(&mut self, port: u16) -> Result<(), String> {
        let forward = format!("tcp:{port}");
        self.run(&["forward", &forward, &forward]).map(|_| ())
    }

    fn start_helper(&mut self) -> Result<(), String> {
        let component = format!("{HELPER_PACKAGE}/{HELPER_ACTIVITY}");
        let address = self.address.clone();
        self.run(&["-s", &address, "shell", "am", "start", "-n", &component])
            .map(|_| ())
    }

    fn connect(&mut self, port: u16) -> Result<Box<dyn Connection>, String> {
        self.connector.open(port)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake_system::FakeSystem;
    use std::rc::Rc;

    struct NoSocket;
    impl Connector for NoSocket {
        fn open(&mut self, _port: u16) -> Result<Box<dyn Connection>, String> {
            Err("no socket in this test".to_string())
        }
    }

    #[test]
    fn forwarding_and_starting_the_helper_use_the_arguments_adb_expects() {
        let machine = Rc::new(FakeSystem::new());
        let mut link = AdbLink::new(
            Box::new(machine.clone()),
            PathBuf::from("/dd/platform-tools/adb.exe"),
            5555,
            Box::new(NoSocket),
        );

        link.forward(27183).expect("forward");
        link.start_helper().expect("start");

        let calls = machine.runs.borrow();
        assert_eq!(calls[0].1, vec!["forward", "tcp:27183", "tcp:27183"]);
        assert_eq!(
            calls[1].1,
            vec![
                "-s",
                "127.0.0.1:5555",
                "shell",
                "am",
                "start",
                "-n",
                "com.runapkapponpc.helper/com.runapkapponpc.helper.MainActivity"
            ]
        );
    }

    #[test]
    fn a_failing_adb_call_is_reported_with_what_adb_said() {
        let machine = Rc::new(
            FakeSystem::new().answer_run(Ok((1, "error: no devices/emulators found".into()))),
        );
        let mut link = AdbLink::new(
            Box::new(machine),
            PathBuf::from("/dd/platform-tools/adb.exe"),
            5555,
            Box::new(NoSocket),
        );
        let error = link.forward(27183).unwrap_err();
        assert!(error.contains("no devices"), "{error}");
    }

    #[test]
    fn a_socket_that_will_not_open_is_a_sentence() {
        let machine = Rc::new(FakeSystem::new());
        let mut link = AdbLink::new(
            Box::new(machine),
            PathBuf::from("/dd/platform-tools/adb.exe"),
            5555,
            Box::new(NoSocket),
        );
        match link.connect(27183) {
            Err(error) => assert!(error.contains("no socket in this test"), "{error}"),
            Ok(_) => panic!("a socket was opened in a test that has none"),
        }
    }
}
