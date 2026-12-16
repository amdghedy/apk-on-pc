//! The Media Foundation decoder, as COM.
//!
//! Compiled for Windows, never executed here. The parts that can be tested (bitstream shape,
//! colour conversion) live in the sibling modules; this module is the pipeline itself.
//!
//! The rules it follows, all from Microsoft's H.264 Video Decoder page: the input type is
//! MFVideoFormat_H264 with MFMediaType_Video; input data is Annex-B with start codes; the first
//! frames may produce MF_E_TRANSFORM_STREAM_CHANGE, which means the output type must be
//! re-negotiated before asking again; and a call may return MF_E_TRANSFORM_NEED_MORE_INPUT,
//! which is not an error.

use crate::{annex_b, DecodeError, Frame, VideoDecoder};
use windows::core::GUID;
use windows::Win32::Media::MediaFoundation::{
    IMFMediaType, IMFSample, IMFTransform, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
    MFMediaType_Video, MFStartup, MFVideoFormat_H264, MFVideoFormat_NV12, MFVideoInterlace_Progressive,
    MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MFSTARTUP_FULL, MF_E_NOTACCEPTING, MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE,
    MF_VERSION, MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_INFO,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};

/// CLSID_CMSH264DecoderMFT, from wmcodecdsp.h.
const CLSID_CMSH264_DECODER_MFT: GUID = GUID::from_u128(0x62CE_7E72_4C71_4D20_B15D_4528_318A_7D9D);

fn init() -> Result<(), String> {
    unsafe {
        // RPC_E_CHANGED_MODE means someone already initialised COM differently: fine for us.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL)
            .map_err(|e| format!("Media Foundation would not start: {e}"))
    }
}

/// Is the decoder on this machine, and will it take an H.264 input type?
pub fn probe() -> Result<(), String> {
    init()?;
    unsafe {
        let transform: IMFTransform =
            CoCreateInstance(&CLSID_CMSH264_DECODER_MFT, None, CLSCTX_INPROC_SERVER)
                .map_err(|e| format!("Windows has no Media Foundation H.264 decoder: {e}"))?;
        let input = input_type()?;
        transform
            .SetInputType(0, &input, 0)
            .map_err(|e| format!("The decoder refused an H.264 input type: {e}"))?;
    }
    Ok(())
}

fn input_type() -> Result<IMFMediaType, String> {
    unsafe {
        let media_type: IMFMediaType = MFCreateMediaType().map_err(|e| format!("no media type: {e}"))?;
        media_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .and_then(|_| media_type.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264))
            .and_then(|_| {
                media_type.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            })
            .map_err(|e| format!("the input type could not be described: {e}"))?;
        Ok(media_type)
    }
}

fn pack(width: u32, height: u32) -> u64 {
    ((width as u64) << 32) | height as u64
}

pub struct MfDecoder {
    transform: IMFTransform,
    width: u32,
    height: u32,
    frame_duration: i64,
    next_time: i64,
}

impl MfDecoder {
    /// Build a decoder for a stream of `width` x `height` at `fps`.
    pub fn open(width: u32, height: u32, fps: u32) -> Result<Self, DecodeError> {
        init().map_err(DecodeError::NoDecoder)?;
        unsafe {
            let transform: IMFTransform =
                CoCreateInstance(&CLSID_CMSH264_DECODER_MFT, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| DecodeError::NoDecoder(format!("{e}")))?;

            let input = input_type().map_err(DecodeError::NoDecoder)?;
            input
                .SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))
                .and_then(|_| input.SetUINT64(&MF_MT_FRAME_RATE, pack(fps.max(1), 1)))
                .map_err(|e| DecodeError::Refused(format!("input type: {e}")))?;
            transform
                .SetInputType(0, &input, 0)
                .map_err(|e| DecodeError::Refused(format!("input type: {e}")))?;

            let mut decoder = Self {
                transform,
                width,
                height,
                frame_duration: 1_000_000 / i64::from(fps.max(1)),
                next_time: 0,
            };
            decoder.negotiate_output()?;
            Ok(decoder)
        }
    }

    /// Ask for an NV12 output type. Also the recovery path after MF_E_TRANSFORM_STREAM_CHANGE.
    fn negotiate_output(&mut self) -> Result<(), DecodeError> {
        unsafe {
            for index in 0..8u32 {
                let Ok(candidate) = self.transform.GetOutputAvailableType(0, index) else {
                    break;
                };
                let Ok(subtype) = candidate.GetGUID(&MF_MT_SUBTYPE) else {
                    continue;
                };
                if subtype != MFVideoFormat_NV12 {
                    continue;
                }
                if let Ok(size) = candidate.GetUINT64(&MF_MT_FRAME_SIZE) {
                    let width = (size >> 32) as u32;
                    let height = (size & 0xFFFF_FFFF) as u32;
                    if width > 0 && height > 0 {
                        self.width = width;
                        self.height = height;
                    }
                }
                self.transform
                    .SetOutputType(0, &candidate, 0)
                    .map_err(|e| DecodeError::Refused(format!("output type: {e}")))?;
                return Ok(());
            }
        }
        Err(DecodeError::Refused(
            "the decoder offered no NV12 output type".to_string(),
        ))
    }

    fn push(&mut self, sample: &[u8]) -> Result<(), DecodeError> {
        unsafe {
            let buffer = MFCreateMemoryBuffer(sample.len() as u32)
                .map_err(|e| DecodeError::Refused(format!("buffer: {e}")))?;
            let mut pointer = std::ptr::null_mut();
            buffer
                .Lock(&mut pointer, None, None)
                .map_err(|e| DecodeError::Refused(format!("lock: {e}")))?;
            std::ptr::copy_nonoverlapping(sample.as_ptr(), pointer, sample.len());
            let _ = buffer.Unlock();
            buffer
                .SetCurrentLength(sample.len() as u32)
                .map_err(|e| DecodeError::Refused(format!("length: {e}")))?;

            let media_sample: IMFSample =
                MFCreateSample().map_err(|e| DecodeError::Refused(format!("sample: {e}")))?;
            media_sample
                .AddBuffer(&buffer)
                .map_err(|e| DecodeError::Refused(format!("add buffer: {e}")))?;
            media_sample
                .SetSampleTime(self.next_time)
                .and_then(|_| media_sample.SetSampleDuration(self.frame_duration))
                .map_err(|e| DecodeError::Refused(format!("timestamps: {e}")))?;
            self.next_time += self.frame_duration;

            match self.transform.ProcessInput(0, &media_sample, 0) {
                Ok(()) => Ok(()),
                // The decoder wants more data before it can accept another sample: not an error.
                Err(error) if error.code() == MF_E_NOTACCEPTING => Ok(()),
                Err(error) => Err(DecodeError::Refused(format!("ProcessInput: {error}"))),
            }
        }
    }

    fn pull(&mut self) -> Result<Option<Frame>, DecodeError> {
        unsafe {
            let info: MFT_OUTPUT_STREAM_INFO = self
                .transform
                .GetOutputStreamInfo(0)
                .map_err(|e| DecodeError::Refused(format!("output info: {e}")))?;

            let size = if info.cbSize > 0 {
                info.cbSize
            } else {
                Frame::expected_len(self.width, self.height) as u32
            };
            let buffer = MFCreateMemoryBuffer(size)
                .map_err(|e| DecodeError::Refused(format!("output buffer: {e}")))?;
            let sample: IMFSample =
                MFCreateSample().map_err(|e| DecodeError::Refused(format!("output sample: {e}")))?;
            sample
                .AddBuffer(&buffer)
                .map_err(|e| DecodeError::Refused(format!("output add buffer: {e}")))?;

            let mut outputs = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: std::mem::ManuallyDrop::new(Some(sample.clone())),
                dwStatus: 0,
                pEvents: std::mem::ManuallyDrop::new(None),
            }];
            let mut status = 0u32;
            let result = self.transform.ProcessOutput(0, &mut outputs, &mut status);

            if let Err(error) = result {
                if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT {
                    return Ok(None);
                }
                if error.code() == MF_E_TRANSFORM_STREAM_CHANGE {
                    self.negotiate_output()?;
                    return Ok(None);
                }
                return Err(DecodeError::Refused(format!("ProcessOutput: {error}")));
            }

            let mut contiguous = buffer;
            sample
                .ConvertToContiguousBuffer(&mut contiguous)
                .map_err(|e| DecodeError::Refused(format!("contiguous buffer: {e}")))?;
            let mut length = 0u32;
            contiguous
                .GetCurrentLength(&mut length)
                .map_err(|e| DecodeError::Refused(format!("output length: {e}")))?;

            let expected = Frame::expected_len(self.width, self.height);
            if (length as usize) < expected {
                return Err(DecodeError::BadFrame { expected, got: length as usize });
            }
            let mut data = vec![0u8; expected];
            let mut pointer = std::ptr::null_mut();
            contiguous
                .Lock(&mut pointer, None, None)
                .map_err(|e| DecodeError::Refused(format!("output lock: {e}")))?;
            std::ptr::copy_nonoverlapping(pointer, data.as_mut_ptr(), expected);
            let _ = contiguous.Unlock();

            Ok(Some(Frame { width: self.width, height: self.height, nv12: data }))
        }
    }
}

impl VideoDecoder for MfDecoder {
    fn name(&self) -> &'static str {
        "Windows Media Foundation"
    }

    fn decode(&mut self, payload: &[u8], _key_frame: bool) -> Result<Vec<Frame>, DecodeError> {
        if payload.is_empty() {
            return Ok(Vec::new());
        }
        let annex_b = annex_b::to_annex_b(payload);
        self.push(&annex_b)?;

        let mut frames = Vec::new();
        // A single input can produce nothing, one picture, or several. Ask until it stops giving.
        for _ in 0..4 {
            match self.pull()? {
                Some(frame) => frames.push(frame),
                None => break,
            }
        }
        Ok(frames)
    }
}
