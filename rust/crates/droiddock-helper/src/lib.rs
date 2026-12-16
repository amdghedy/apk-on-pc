//! The Android-side helper's protocol, as bytes.
//!
//! `helper/` in this repository is a small Android app that creates a virtual display and encodes
//! one app's frames as H.264. It listens on port 27183 and speaks lines in, lines out, then a
//! framed byte stream. This crate is that protocol and nothing else: no sockets, no Windows, so
//! every rule in it can be tested anywhere.
//!
//! Read from the helper's own source (`helper/app/.../HelperService.java`), not from a summary:
//!
//! * `CREATEH264 <w> <h> <dpi> [bitrate] [fps]` answers `OK display=<id> ...` or `ERR ...`
//! * `STREAMH264 <id> [fps]` answers `OK path=h264 fps=<n> csd=inband`, then frames
//! * `DESTROY <id>`, `PING`, `VERSION`, `SELFTEST`, `RESET`
//! * each frame is `[4-byte big-endian length][1 byte flags][payload]`, bit 0 set for a key frame
//!   and bit 1 set for a codec-configuration buffer (the SPS and PPS).

use std::io::Read;

/// The port the helper listens on, in the guest and after `adb forward`.
pub const PORT: u16 = 27183;

/// A frame as it arrives from the helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperFrame {
    pub payload: Vec<u8>,
    /// A key frame: the decoder can start here.
    pub key: bool,
    /// A codec configuration buffer: the SPS and PPS that make the stream decodable.
    pub config: bool,
}

/// What can go wrong reading from the helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperError {
    /// The stream ended between frames. The guest probably stopped or the display was destroyed.
    Closed,
    /// A frame length that no sane encoder would send. Refused before allocating.
    TooLarge { length: u32 },
    /// The stream said something that is not a frame.
    Malformed(String),
    /// The socket itself failed.
    Io(String),
}

impl HelperError {
    pub fn sentence(&self) -> String {
        match self {
            Self::Closed => {
                "The Android helper closed the stream. Android may have stopped, or the app was closed.".to_string()
            }
            Self::TooLarge { length } => format!(
                "The Android helper sent a frame of {length} bytes, which is not believable, so the stream was stopped."
            ),
            Self::Malformed(why) => format!("The Android helper sent something I could not read: {why}."),
            Self::Io(why) => format!("The connection to the Android helper failed: {why}."),
        }
    }
}

/// The largest frame accepted. Anything bigger is a broken length field, and refusing it keeps a
/// bad header from asking for gigabytes.
pub const MAX_FRAME_BYTES: u32 = 16 * 1024 * 1024;

/// `CREATEH264 w h dpi bitrate fps`
pub fn create_h264(width: u32, height: u32, dpi: u32, bitrate: u32, fps: u32) -> String {
    format!("CREATEH264 {width} {height} {dpi} {bitrate} {fps}\n")
}

/// `STREAMH264 <id> <fps>`
pub fn stream_h264(display: u32, fps: u32) -> String {
    format!("STREAMH264 {display} {fps}\n")
}

/// `DESTROY <id>`
pub fn destroy(display: u32) -> String {
    format!("DESTROY {display}\n")
}

/// A line from the helper, understood.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// `OK ...`, with the display number when the helper gave one.
    Ok { display: Option<u32>, line: String },
    /// `ERR ...`, with what it said.
    Err(String),
}

impl Reply {
    pub fn is_ok(&self) -> bool {
        matches!(self, Reply::Ok { .. })
    }
}

/// Read one reply line.
pub fn parse_reply(line: &str) -> Reply {
    let line = line.trim_end_matches(['\r', '\n']).to_string();
    if let Some(rest) = line.strip_prefix("ERR") {
        return Reply::Err(rest.trim().to_string());
    }
    if line.starts_with("OK") {
        return Reply::Ok { display: find_number(&line, "display="), line };
    }
    Reply::Err(format!("unexpected answer: {line}"))
}

/// Pull `key=<number>` out of a reply line.
pub fn find_number(line: &str, key: &str) -> Option<u32> {
    let start = line.find(key)? + key.len();
    let digits: String = line[start..].chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

/// Reads frames off the helper's stream, one at a time.
pub struct FrameReader<R: Read> {
    reader: R,
}

impl<R: Read> FrameReader<R> {
    pub fn new(reader: R) -> Self {
        Self { reader }
    }

    /// The next frame, or `Ok(None)` at a clean end of stream.
    pub fn next_frame(&mut self) -> Result<Option<HelperFrame>, HelperError> {
        let mut header = [0u8; 4];
        match read_exactly(&mut self.reader, &mut header)? {
            0 => return Ok(None),
            n if n < 4 => {
                return Err(HelperError::Malformed(format!(
                    "the stream ended inside a frame header ({n} of 4 bytes)"
                )))
            }
            _ => {}
        }
        let length = u32::from_be_bytes(header);
        if length == 0 {
            return Err(HelperError::Malformed("a frame with no bytes in it".to_string()));
        }
        if length > MAX_FRAME_BYTES {
            return Err(HelperError::TooLarge { length });
        }

        let mut flag = [0u8; 1];
        if read_exactly(&mut self.reader, &mut flag)? < 1 {
            return Err(HelperError::Closed);
        }
        let mut payload = vec![0u8; length as usize];
        if read_exactly(&mut self.reader, &mut payload)? < length as usize {
            return Err(HelperError::Closed);
        }

        Ok(Some(HelperFrame { payload, key: flag[0] & 1 != 0, config: flag[0] & 2 != 0 }))
    }
}

/// Read as much as the reader will give, up to `buffer.len()`. Returns how many bytes arrived.
fn read_exactly<R: Read>(reader: &mut R, buffer: &mut [u8]) -> Result<usize, HelperError> {
    let mut got = 0;
    while got < buffer.len() {
        match reader.read(&mut buffer[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(HelperError::Io(error.to_string())),
        }
    }
    Ok(got)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn frame(payload: &[u8], flags: u8) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        bytes.push(flags);
        bytes.extend_from_slice(payload);
        bytes
    }

    #[test]
    fn the_commands_are_the_ones_the_helper_reads() {
        assert_eq!(create_h264(1280, 800, 160, 4_000_000, 30), "CREATEH264 1280 800 160 4000000 30\n");
        assert_eq!(stream_h264(3, 24), "STREAMH264 3 24\n");
        assert_eq!(destroy(3), "DESTROY 3\n");
    }

    #[test]
    fn replies_are_read_for_the_display_number() {
        let reply = parse_reply(
            "OK display=2 path=h264 w=1280 h=800 dpi=160 bitrate=4000000 fps=30 flags=private\r\n",
        );
        match reply {
            Reply::Ok { display, line } => {
                assert_eq!(display, Some(2));
                assert!(line.contains("path=h264"));
            }
            other => panic!("{other:?}"),
        }

        assert!(parse_reply("OK path=h264 fps=30 csd=inband").is_ok());
        assert!(matches!(
            parse_reply("ERR create failed (no AVC encoder with surface input?)"),
            Reply::Err(why) if why.contains("no AVC encoder")
        ));
    }

    #[test]
    fn a_frame_carries_its_flags_and_payload() {
        let mut bytes = frame(&[0, 0, 0, 1, 0x67, 0x42], 3);
        bytes.extend(frame(&[0, 0, 0, 1, 0x65, 0x11, 0x22], 1));
        let mut reader = FrameReader::new(Cursor::new(bytes));

        let first = reader.next_frame().expect("first").expect("a frame");
        assert_eq!(first.payload, vec![0, 0, 0, 1, 0x67, 0x42]);
        assert!(first.key && first.config);

        let second = reader.next_frame().expect("second").expect("a frame");
        assert_eq!(second.payload.len(), 7);
        assert!(second.key);
        assert!(!second.config);

        assert_eq!(reader.next_frame().expect("end"), None);
    }

    #[test]
    fn a_broken_length_is_refused_before_anything_is_allocated() {
        let mut reader = FrameReader::new(Cursor::new(u32::MAX.to_be_bytes().to_vec()));
        match reader.next_frame() {
            Err(HelperError::TooLarge { length }) => assert_eq!(length, u32::MAX),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_stream_that_stops_mid_frame_says_so() {
        let mut bytes = frame(&[1, 2, 3, 4], 1);
        bytes.truncate(bytes.len() - 2);
        let mut reader = FrameReader::new(Cursor::new(bytes));
        assert_eq!(reader.next_frame(), Err(HelperError::Closed));
    }

    #[test]
    fn a_zero_length_frame_is_not_a_frame() {
        let mut reader = FrameReader::new(Cursor::new(0u32.to_be_bytes().to_vec()));
        assert!(matches!(reader.next_frame(), Err(HelperError::Malformed(_))));
    }

    #[test]
    fn every_error_has_a_sentence_a_person_can_act_on() {
        for error in [
            HelperError::Closed,
            HelperError::TooLarge { length: 999_999_999 },
            HelperError::Malformed("nonsense".into()),
            HelperError::Io("connection reset".into()),
        ] {
            let sentence = error.sentence();
            assert!(sentence.contains('.'), "{sentence}");
            assert!(!sentence.contains("Error"), "{sentence}");
        }
    }
}
