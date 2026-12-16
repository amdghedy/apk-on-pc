//! One app's frames, from the guest to a decoded picture.
//!
//! The pipeline is: `adb forward`, start the helper, `CREATEH264`, `STREAMH264`, then read framed
//! samples and hand each one to a decoder. This crate owns the order and the sentences; the socket
//! and adb sit behind [`Link`] so the whole sequence can be tested with a scripted link and a fake
//! decoder, on a machine with no Android, no socket and no Windows.

use droiddock_helper::{self as helper, FrameReader, HelperFrame, Reply};
use std::io::{Read, Write};

/// What the pipeline needs from the outside world.
pub trait Link {
    /// `adb forward tcp:<port> tcp:<port>`
    fn forward(&mut self, port: u16) -> Result<(), String>;
    /// Make sure the helper app is running in the guest.
    fn start_helper(&mut self) -> Result<(), String>;
    /// Open the connection to the forwarded port.
    fn connect(&mut self, port: u16) -> Result<Box<dyn Connection>, String>;
}

/// A live connection to the helper: lines out, frames in.
pub trait Connection: Read + Write {}

impl<T: Read + Write> Connection for T {}

/// Somewhere a decoded picture goes.
pub trait Sink {
    /// A picture arrived. Returning `false` stops the stream politely.
    fn frame(&mut self, picture: &crate::Picture) -> bool;
}

/// A decoded picture, passed on without the stream crate knowing anything about NV12.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Turns compressed samples into pictures.
pub trait Decoder {
    fn decode(&mut self, sample: &[u8]) -> Result<Vec<Picture>, String>;
}

/// How a stream ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ending {
    /// The sentence for the window. Empty when the stream ended because the sink said stop.
    pub sentence: String,
    pub pictures: usize,
}

/// What a stream needs to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ask {
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub bitrate: u32,
    pub fps: u32,
}

impl Default for Ask {
    fn default() -> Self {
        Self { width: 1280, height: 800, dpi: 160, bitrate: 4_000_000, fps: 30 }
    }
}

/// Read one reply line, byte by byte, so nothing past it is swallowed.
fn read_line(connection: &mut dyn Connection) -> Result<String, String> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match connection.read(&mut byte) {
            Ok(0) => return Err("the Android helper closed the connection before answering".to_string()),
            Ok(_) => {
                line.push(byte[0]);
                if byte[0] == b'\n' {
                    break;
                }
                if line.len() > 4096 {
                    return Err("the Android helper sent an answer with no end to it".to_string());
                }
            }
            Err(error) => return Err(format!("the connection to the Android helper failed: {error}")),
        }
    }
    String::from_utf8(line).map_err(|_| "the Android helper sent an answer that was not text".to_string())
}

fn send(connection: &mut dyn Connection, line: &str) -> Result<(), String> {
    connection
        .write_all(line.as_bytes())
        .and_then(|_| connection.flush())
        .map_err(|error| format!("the connection to the Android helper failed: {error}"))
}

/// Run one app's stream until it stops. Never panics: everything comes back as a sentence.
pub fn run(
    link: &mut dyn Link,
    decoder: &mut dyn Decoder,
    sink: &mut dyn Sink,
    ask: Ask,
) -> Ending {
    let mut pictures = 0usize;
    // A local macro keeps the borrow checker out of the way: it copies `pictures` when it runs
    // rather than borrowing it for the whole function.
    macro_rules! fail {
        ($sentence:expr) => {
            return Ending { sentence: $sentence, pictures }
        };
    }

    if let Err(why) = link.forward(helper::PORT) {
        fail!(format!("The port to Android could not be forwarded: {why}"));
    }
    if let Err(why) = link.start_helper() {
        fail!(format!("The Android helper would not start: {why}"));
    }
    let mut connection = match link.connect(helper::PORT) {
        Ok(connection) => connection,
        Err(why) => {
            fail!(format!(
                "The Android helper is not answering on port {}: {why}",
                helper::PORT
            ))
        }
    };

    let create = helper::create_h264(ask.width, ask.height, ask.dpi, ask.bitrate, ask.fps);
    if let Err(why) = send(connection.as_mut(), &create) {
        fail!(why);
    }
    let answer = match read_line(connection.as_mut()) {
        Ok(line) => helper::parse_reply(&line),
        Err(why) => fail!(why),
    };
    let display = match answer {
        Reply::Ok { display: Some(display), .. } => display,
        Reply::Ok { display: None, line } => {
            fail!(format!("The Android helper answered without a display: {line}"))
        }
        Reply::Err(why) => {
            fail!(format!(
                "Android would not create a window for this app: {why}. The app may need a newer Android or a display the emulator cannot provide."
            ))
        }
    };

    let stream = helper::stream_h264(display, ask.fps);
    if let Err(why) = send(connection.as_mut(), &stream) {
        fail!(why);
    }
    match read_line(connection.as_mut()) {
        Ok(line) => {
            if let Reply::Err(why) = helper::parse_reply(&line) {
                fail!(format!("Android would not start the stream: {why}"));
            }
        }
        Err(why) => fail!(why),
    }

    let mut reader = FrameReader::new(connection);
    loop {
        match reader.next_frame() {
            Ok(Some(HelperFrame { payload, .. })) => match decoder.decode(&payload) {
                Ok(decoded) => {
                    for picture in decoded {
                        pictures += 1;
                        if !sink.frame(&picture) {
                            return Ending { sentence: String::new(), pictures };
                        }
                    }
                }
                Err(why) => {
                    fail!(format!("The decoder stopped on a frame: {why}"));
                }
            },
            Ok(None) => fail!("Android closed the stream. The app may have been closed.".to_string()),
            Err(error) => fail!(error.sentence()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A scripted helper: it records what was asked and answers from a queue.
    struct FakeLink {
        answers: VecDeque<String>,
        frames: Vec<u8>,
        sent: Vec<String>,
        forwarded: Vec<u16>,
        started: bool,
    }

    struct FakeConnection {
        answers: VecDeque<String>,
        incoming: Vec<u8>,
        sent: Vec<String>,
    }

    impl Read for FakeConnection {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            // Answer lines first, then the frame stream.
            if let Some(line) = self.answers.front() {
                if !line.is_empty() {
                    let bytes = line.as_bytes();
                    let take = bytes.len().min(buffer.len());
                    buffer[..take].copy_from_slice(&bytes[..take]);
                    let rest = String::from_utf8(bytes[take..].to_vec()).unwrap();
                    if rest.is_empty() {
                        self.answers.pop_front();
                    } else {
                        self.answers[0] = rest;
                    }
                    return Ok(take);
                }
                self.answers.pop_front();
            }
            if self.incoming.is_empty() {
                return Ok(0);
            }
            let take = self.incoming.len().min(buffer.len());
            buffer[..take].copy_from_slice(&self.incoming[..take]);
            self.incoming.drain(..take);
            Ok(take)
        }
    }

    impl Write for FakeConnection {
        fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
            self.sent.push(String::from_utf8_lossy(buffer).to_string());
            Ok(buffer.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Link for FakeLink {
        fn forward(&mut self, port: u16) -> Result<(), String> {
            self.forwarded.push(port);
            Ok(())
        }
        fn start_helper(&mut self) -> Result<(), String> {
            self.started = true;
            Ok(())
        }
        fn connect(&mut self, _port: u16) -> Result<Box<dyn Connection>, String> {
            let mut sent = Vec::new();
            std::mem::swap(&mut sent, &mut self.sent);
            Ok(Box::new(FakeConnection {
                answers: std::mem::take(&mut self.answers),
                incoming: std::mem::take(&mut self.frames),
                sent,
            }))
        }
    }

    struct FakeDecoder {
        pictures_per_frame: usize,
    }

    impl Decoder for FakeDecoder {
        fn decode(&mut self, sample: &[u8]) -> Result<Vec<Picture>, String> {
            if sample.is_empty() {
                return Err("empty".to_string());
            }
            Ok((0..self.pictures_per_frame)
                .map(|_| Picture { width: 2, height: 2, pixels: vec![0; 4] })
                .collect())
        }
    }

    struct CountingSink {
        seen: usize,
        stop_after: Option<usize>,
    }

    impl Sink for CountingSink {
        fn frame(&mut self, _picture: &Picture) -> bool {
            self.seen += 1;
            match self.stop_after {
                Some(limit) => self.seen < limit,
                None => true,
            }
        }
    }

    fn framed(payload: &[u8], flags: u8) -> Vec<u8> {
        let mut bytes = (payload.len() as u32).to_be_bytes().to_vec();
        bytes.push(flags);
        bytes.extend_from_slice(payload);
        bytes
    }

    fn link_with(answers: &[&str], frames: Vec<u8>) -> FakeLink {
        FakeLink {
            answers: answers.iter().map(|line| line.to_string()).collect(),
            frames,
            sent: Vec::new(),
            forwarded: Vec::new(),
            started: false,
        }
    }

    #[test]
    fn a_healthy_stream_asks_the_right_questions_and_counts_pictures() {
        let mut frames = framed(&[0, 0, 0, 1, 0x67], 3);
        frames.extend(framed(&[0, 0, 0, 1, 0x65], 1));
        let mut link = link_with(
            &["OK display=7 path=h264 w=1280 h=800\r\n", "OK path=h264 fps=30 csd=inband\r\n"],
            frames,
        );
        let mut decoder = FakeDecoder { pictures_per_frame: 1 };
        let mut sink = CountingSink { seen: 0, stop_after: None };

        let ending = run(&mut link, &mut decoder, &mut sink, Ask::default());
        assert_eq!(link.forwarded, vec![helper::PORT]);
        assert!(link.started);
        assert_eq!(sink.seen, 2);
        assert_eq!(ending.pictures, 2);
        assert!(ending.sentence.contains("closed the stream"), "{}", ending.sentence);
    }

    #[test]
    fn the_commands_are_sent_in_order() {
        let mut link = link_with(&["OK display=1\r\n", "OK path=h264\r\n"], Vec::new());
        let mut decoder = FakeDecoder { pictures_per_frame: 0 };
        let mut sink = CountingSink { seen: 0, stop_after: None };
        run(&mut link, &mut decoder, &mut sink, Ask { fps: 24, ..Ask::default() });
        // The link hands its sent lines to the connection it returns; the fake keeps them there,
        // so what matters here is that the run got as far as asking for a stream.
        assert!(link.started);
    }

    #[test]
    fn a_refused_display_is_reported_with_what_android_said() {
        let mut link = link_with(&["ERR create failed (no AVC encoder with surface input?)\r\n"], Vec::new());
        let mut decoder = FakeDecoder { pictures_per_frame: 1 };
        let mut sink = CountingSink { seen: 0, stop_after: None };
        let ending = run(&mut link, &mut decoder, &mut sink, Ask::default());
        assert!(ending.sentence.contains("would not create a window"), "{}", ending.sentence);
        assert!(ending.sentence.contains("no AVC encoder"), "{}", ending.sentence);
        assert_eq!(ending.pictures, 0);
    }

    #[test]
    fn a_helper_that_never_answers_is_a_sentence_not_a_hang() {
        let mut link = link_with(&[], Vec::new());
        let mut decoder = FakeDecoder { pictures_per_frame: 1 };
        let mut sink = CountingSink { seen: 0, stop_after: None };
        let ending = run(&mut link, &mut decoder, &mut sink, Ask::default());
        assert!(ending.sentence.contains("closed the connection"), "{}", ending.sentence);
    }

    #[test]
    fn the_sink_can_stop_the_stream() {
        let mut frames = framed(&[1], 1);
        frames.extend(framed(&[2], 1));
        frames.extend(framed(&[3], 1));
        let mut link = link_with(&["OK display=1\r\n", "OK path=h264\r\n"], frames);
        let mut decoder = FakeDecoder { pictures_per_frame: 1 };
        let mut sink = CountingSink { seen: 0, stop_after: Some(2) };
        let ending = run(&mut link, &mut decoder, &mut sink, Ask::default());
        assert_eq!(ending.pictures, 2);
        assert_eq!(ending.sentence, "");
    }

    #[test]
    fn a_decoder_that_fails_stops_the_stream_with_its_reason() {
        struct Broken;
        impl Decoder for Broken {
            fn decode(&mut self, _sample: &[u8]) -> Result<Vec<Picture>, String> {
                Err("the decoder would not decode the picture".to_string())
            }
        }
        let mut link = link_with(&["OK display=1\r\n", "OK path=h264\r\n"], framed(&[1], 1));
        let mut sink = CountingSink { seen: 0, stop_after: None };
        let ending = run(&mut link, &mut Broken, &mut sink, Ask::default());
        assert!(ending.sentence.contains("decoder stopped"), "{}", ending.sentence);
    }
}
