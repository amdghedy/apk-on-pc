//! Decoding the helper's H.264 stream with the decoder Windows already ships.
//!
//! Windows 10 and 11 include a Media Foundation H.264 decoder (CLSID_CMSH264DecoderMFT, in
//! msmpeg2vdec.dll). It takes Annex-B with start codes and gives back NV12. Nothing is vendored
//! and nothing is installed, which is the whole reason for using it.
//!
//! Two halves, deliberately separated:
//!
//! * [`annex_b`] and [`nv12`] are plain arithmetic over byte slices. They run and are tested on
//!   any machine, including the Linux box this is built on.
//! * [`windows_decoder`] is the COM pipeline. It compiles for Windows and has never been run,
//!   because there is no Windows here. Treat it as unproven until someone's PC says otherwise.

pub mod annex_b;
pub mod nv12;

/// One decoded picture, in the decoder's native NV12.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub nv12: Vec<u8>,
}

impl Frame {
    pub fn expected_len(width: u32, height: u32) -> usize {
        // Full-size luma plus one interleaved chroma plane at half resolution in both directions.
        (width as usize * height as usize) + (width as usize * height as usize / 2)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// This Windows has no Media Foundation H.264 decoder: the N and KN editions ship without it.
    NoDecoder(String),
    /// The decoder is there and refused the stream. The string is its own complaint.
    Refused(String),
    /// A decoded picture that did not match the size it claimed.
    BadFrame { expected: usize, got: usize },
}

impl DecodeError {
    /// One sentence for the window, never a code.
    pub fn sentence(&self) -> String {
        match self {
            Self::NoDecoder(why) => format!(
                "This Windows has no H.264 decoder available ({why}). Apps will open in Android's own window instead."
            ),
            Self::Refused(why) => format!("The decoder would not decode the picture: {why}"),
            Self::BadFrame { expected, got } => {
                format!("The decoder returned {got} bytes for a picture that needs {expected}.")
            }
        }
    }
}

/// Anything that turns a compressed sample into a picture.
pub trait VideoDecoder {
    /// A name for the footer: which decoder is doing the work.
    fn name(&self) -> &'static str;

    /// Decode one access unit. `payload` may be Annex-B or length-prefixed; it is normalised here.
    fn decode(&mut self, payload: &[u8], key_frame: bool) -> Result<Vec<Frame>, DecodeError>;
}

/// Is there a decoder on this machine at all?
pub fn available() -> bool {
    #[cfg(all(windows, feature = "mf-windows"))]
    {
        windows_decoder::probe().is_ok()
    }
    #[cfg(not(all(windows, feature = "mf-windows")))]
    {
        false
    }
}

/// A sentence for the window when there is no decoder, so the app can say why in plain words.
pub fn unavailable_reason() -> String {
    #[cfg(all(windows, feature = "mf-windows"))]
    {
        match windows_decoder::probe() {
            Ok(()) => String::new(),
            Err(why) => why,
        }
    }
    #[cfg(not(all(windows, feature = "mf-windows")))]
    {
        "this build carries no Media Foundation decoder yet".to_string()
    }
}

#[cfg(all(windows, feature = "mf-windows"))]
pub mod windows_decoder;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_is_luma_plus_half_sized_chroma() {
        assert_eq!(Frame::expected_len(2, 2), 4 + 2);
        assert_eq!(Frame::expected_len(1280, 800), 1280 * 800 + 1280 * 800 / 2);
    }

    #[test]
    fn the_missing_decoder_sentence_says_what_will_happen_instead() {
        let sentence = DecodeError::NoDecoder("Media Foundation is not installed".into()).sentence();
        assert!(sentence.contains("Android's own window"), "{sentence}");
    }
}
