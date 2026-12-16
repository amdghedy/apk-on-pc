//! Media Foundation without a wrapper crate: our own declarations, our own COM calls.
//!
//! The `windows` crate cannot be built on the machine this is written on: its build runs
//! `x86_64-w64-mingw32-dlltool`, which is refused there. But MinGW already ships the import
//! libraries for the DLLs this needs (`libole32.a`, `libmfplat.a`), so plain `#[link]` works and
//! the only thing left to write is the COM plumbing. That is what this file is.
//!
//! Every GUID and every error code here was read out of the MinGW headers on disk, not from
//! memory: `mfapi.h`, `wmcodecdsp.h` and `mferror.h`. Each constant says which.

#![allow(non_snake_case)]
#![allow(non_upper_case_globals)]

use crate::{annex_b, DecodeError, Frame, VideoDecoder};

// ---------------------------------------------------------------- GUIDs ---
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    pub d1: u32,
    pub d2: u16,
    pub d3: u16,
    pub d4: [u8; 8],
}

impl Guid {
    pub const fn new(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> Self {
        Self { d1, d2, d3, d4 }
    }
}

/// The tail every `DEFINE_MEDIATYPE_GUID` uses: 80 00 00 aa 00 38 9b 71 (mfapi.h).
const MEDIA_TYPE_TAIL: [u8; 8] = [0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71];

// mfapi.h
pub const MF_MT_MAJOR_TYPE: Guid = Guid::new(0x48eb_a18e, 0xf8c9, 0x4687, [0xbf, 0x11, 0x0a, 0x74, 0xc9, 0xf9, 0x6a, 0x8f]);
pub const MF_MT_SUBTYPE: Guid = Guid::new(0xf7e3_4c9a, 0x42e8, 0x4714, [0xb7, 0x4b, 0xcb, 0x29, 0xd7, 0x2c, 0x35, 0xe5]);
pub const MF_MT_FRAME_SIZE: Guid = Guid::new(0x1652_c33d, 0xd6b2, 0x4012, [0xb8, 0x34, 0x72, 0x03, 0x08, 0x49, 0xa3, 0x7d]);
pub const MF_MT_FRAME_RATE: Guid = Guid::new(0xc459_a2e8, 0x3d2c, 0x4e44, [0xb1, 0x32, 0xfe, 0xe5, 0x15, 0x6c, 0x7b, 0xb0]);
pub const MF_MT_INTERLACE_MODE: Guid = Guid::new(0xe272_4bb8, 0xe676, 0x4806, [0xb4, 0xb2, 0xa8, 0xd6, 0xef, 0xb4, 0x4c, 0xcd]);
/// `DEFINE_GUID(MFMediaType_Video, 0x73646976, ...)` in mfapi.h.
pub const MFMediaType_Video: Guid = Guid::new(0x7364_6976, 0x0000, 0x0010, MEDIA_TYPE_TAIL);
/// `DEFINE_MEDIATYPE_GUID(MFVideoFormat_H264, FCC('H264'))` - the four characters, byte-swapped.
pub const MFVideoFormat_H264: Guid = Guid::new(0x3436_3248, 0x0000, 0x0010, MEDIA_TYPE_TAIL);
/// `DEFINE_MEDIATYPE_GUID(MFVideoFormat_NV12, FCC('NV12'))`.
pub const MFVideoFormat_NV12: Guid = Guid::new(0x3231_564e, 0x0000, 0x0010, MEDIA_TYPE_TAIL);
/// `DEFINE_GUID(CLSID_CMSH264DecoderMFT, ...)` in wmcodecdsp.h.
pub const CLSID_CMSH264_DECODER_MFT: Guid =
    Guid::new(0x62ce_7e72, 0x4c71, 0x4d20, [0xb1, 0x5d, 0x45, 0x28, 0x31, 0xa8, 0x7d, 0x9d]);

// ------------------------------------------------------------ constants ---
/// `MF_VERSION` for Windows 8 and later: MF_SDK_VERSION 0x2, MF_API_VERSION 0x0070 (mfapi.h).
pub const MF_VERSION: u32 = (0x2 << 16) | 0x0070;
/// `MFSTARTUP_FULL` (mfapi.h).
pub const MFSTARTUP_FULL: u32 = 0;
const COINIT_MULTITHREADED: u32 = 0x0;
const CLSCTX_INPROC_SERVER: u32 = 0x1;
/// `MFVideoInterlace_Progressive` (mfapi.h).
const MFVIDEO_INTERLACE_PROGRESSIVE: u32 = 2;
/// mferror.h
const MF_E_NOTACCEPTING: i32 = 0xc00d_36b5u32 as i32;
const MF_E_TRANSFORM_STREAM_CHANGE: i32 = 0xc00d_6d61u32 as i32;
const MF_E_TRANSFORM_NEED_MORE_INPUT: i32 = 0xc00d_6d72u32 as i32;

type Hr = i32;

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: *const core::ffi::c_void, flags: u32) -> Hr;
    fn CoCreateInstance(
        clsid: *const Guid,
        outer: *mut core::ffi::c_void,
        context: u32,
        iid: *const Guid,
        out: *mut *mut core::ffi::c_void,
    ) -> Hr;
}

#[link(name = "mfplat")]
unsafe extern "system" {
    fn MFStartup(version: u32, flags: u32) -> Hr;
    fn MFCreateMediaType(out: *mut *mut core::ffi::c_void) -> Hr;
    fn MFCreateSample(out: *mut *mut core::ffi::c_void) -> Hr;
    fn MFCreateMemoryBuffer(max_length: u32, out: *mut *mut core::ffi::c_void) -> Hr;
}

// ------------------------------------------------------------- COM calls ---
// The interface identifiers come from mfobjects.h: IUnknown is QueryInterface, AddRef, Release,
// then the interface's own methods in declaration order. The slots below are counted from the
// headers, not guessed.

/// `IID_IMFTransform`
const IID_IMFTRANSFORM: Guid = Guid::new(0xbf94_c65e, 0xc006, 0x4b91, [0x9f, 0xa0, 0xc4, 0x9f, 0x4a, 0x9e, 0xdd, 0x40]);

/// IUnknown::Release
unsafe fn release(this: *mut core::ffi::c_void) {
    if this.is_null() {
        return;
    }
    let vtable = *(this as *mut *const usize);
    let method: unsafe extern "system" fn(*mut core::ffi::c_void) -> u32 = std::mem::transmute(*vtable.add(2));
    method(this);
}

unsafe fn slot(this: *mut core::ffi::c_void, index: usize) -> usize {
    // The first word of a COM object is its vtable pointer; the vtable is an array of pointers.
    let vtable = *(this as *mut *const usize);
    *vtable.add(index)
}

// IMFAttributes: SetUINT32 = 21, SetUINT64 = 22, SetGUID = 24, GetUINT64 = 8, GetGUID = 10
unsafe fn attrs_set_u32(this: *mut core::ffi::c_void, key: &Guid, value: u32) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, *const Guid, u32) -> Hr =
        std::mem::transmute(slot(this, 21));
    f(this, key, value)
}

unsafe fn attrs_set_u64(this: *mut core::ffi::c_void, key: &Guid, value: u64) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, *const Guid, u64) -> Hr =
        std::mem::transmute(slot(this, 22));
    f(this, key, value)
}

unsafe fn attrs_set_guid(this: *mut core::ffi::c_void, key: &Guid, value: &Guid) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, *const Guid, *const Guid) -> Hr =
        std::mem::transmute(slot(this, 24));
    f(this, key, value)
}

unsafe fn attrs_get_u64(this: *mut core::ffi::c_void, key: &Guid, value: *mut u64) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, *const Guid, *mut u64) -> Hr =
        std::mem::transmute(slot(this, 8));
    f(this, key, value)
}

unsafe fn attrs_get_guid(this: *mut core::ffi::c_void, key: &Guid, value: *mut Guid) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, *const Guid, *mut Guid) -> Hr =
        std::mem::transmute(slot(this, 10));
    f(this, key, value)
}

// IMFTransform: GetOutputStreamInfo = 7, GetOutputAvailableType = 14, SetInputType = 15,
// SetOutputType = 16, ProcessInput = 24, ProcessOutput = 25
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct OutputStreamInfo {
    pub flags: u32,
    pub size: u32,
    pub alignment: u32,
}

#[repr(C)]
pub struct OutputDataBuffer {
    pub stream_id: u32,
    pub sample: *mut core::ffi::c_void,
    pub status: u32,
    pub events: *mut core::ffi::c_void,
}

unsafe fn output_stream_info(this: *mut core::ffi::c_void, info: *mut OutputStreamInfo) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, u32, *mut OutputStreamInfo) -> Hr =
        std::mem::transmute(slot(this, 7));
    f(this, 0, info)
}

unsafe fn output_available_type(this: *mut core::ffi::c_void, index: u32, out: *mut *mut core::ffi::c_void) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, u32, u32, *mut *mut core::ffi::c_void) -> Hr =
        std::mem::transmute(slot(this, 14));
    f(this, 0, index, out)
}

unsafe fn set_input_type(this: *mut core::ffi::c_void, media_type: *mut core::ffi::c_void) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, u32, *mut core::ffi::c_void, u32) -> Hr =
        std::mem::transmute(slot(this, 15));
    f(this, 0, media_type, 0)
}

unsafe fn set_output_type(this: *mut core::ffi::c_void, media_type: *mut core::ffi::c_void) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, u32, *mut core::ffi::c_void, u32) -> Hr =
        std::mem::transmute(slot(this, 16));
    f(this, 0, media_type, 0)
}

unsafe fn process_input(this: *mut core::ffi::c_void, sample: *mut core::ffi::c_void) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, u32, *mut core::ffi::c_void, u32) -> Hr =
        std::mem::transmute(slot(this, 24));
    f(this, 0, sample, 0)
}

unsafe fn process_output(this: *mut core::ffi::c_void, buffers: *mut OutputDataBuffer, status: *mut u32) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, u32, *mut OutputDataBuffer, u32, *mut u32) -> Hr =
        std::mem::transmute(slot(this, 25));
    f(this, 0, buffers, 1, status)
}

// IMFMediaBuffer: Lock = 3, Unlock = 4, GetCurrentLength = 5, SetCurrentLength = 6
unsafe fn buffer_lock(this: *mut core::ffi::c_void, out: *mut *mut u8) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, *mut *mut u8, *mut u32, *mut u32) -> Hr =
        std::mem::transmute(slot(this, 3));
    f(this, out, std::ptr::null_mut(), std::ptr::null_mut())
}

unsafe fn buffer_unlock(this: *mut core::ffi::c_void) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void) -> Hr = std::mem::transmute(slot(this, 4));
    f(this)
}

unsafe fn buffer_length(this: *mut core::ffi::c_void, out: *mut u32) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, *mut u32) -> Hr =
        std::mem::transmute(slot(this, 5));
    f(this, out)
}

unsafe fn buffer_set_length(this: *mut core::ffi::c_void, length: u32) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, u32) -> Hr =
        std::mem::transmute(slot(this, 6));
    f(this, length)
}

// IMFSample: SetSampleTime = 36, SetSampleDuration = 38, ConvertToContiguousBuffer = 41,
// AddBuffer = 42
unsafe fn sample_set_time(this: *mut core::ffi::c_void, time: i64) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, i64) -> Hr =
        std::mem::transmute(slot(this, 36));
    f(this, time)
}

unsafe fn sample_set_duration(this: *mut core::ffi::c_void, duration: i64) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, i64) -> Hr =
        std::mem::transmute(slot(this, 38));
    f(this, duration)
}

unsafe fn sample_contiguous(this: *mut core::ffi::c_void, out: *mut *mut core::ffi::c_void) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, *mut *mut core::ffi::c_void) -> Hr =
        std::mem::transmute(slot(this, 41));
    f(this, out)
}

unsafe fn sample_add_buffer(this: *mut core::ffi::c_void, buffer: *mut core::ffi::c_void) -> Hr {
    let f: unsafe extern "system" fn(*mut core::ffi::c_void, *mut core::ffi::c_void) -> Hr =
        std::mem::transmute(slot(this, 42));
    f(this, buffer)
}

fn failed(code: Hr) -> String {
    format!("0x{:08X}", code as u32)
}

fn pack(width: u32, height: u32) -> u64 {
    ((width as u64) << 32) | height as u64
}

/// Start COM and Media Foundation once for the process.
pub fn start() -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED);
        let code = MFStartup(MF_VERSION, MFSTARTUP_FULL);
        if code < 0 {
            return Err(format!("Media Foundation would not start ({})", failed(code)));
        }
    }
    Ok(())
}

/// Build an H.264 input type and hand it to the decoder.
unsafe fn make_input_type(transform: *mut core::ffi::c_void, width: u32, height: u32, fps: u32) -> Result<(), String> {
    let mut media_type: *mut core::ffi::c_void = std::ptr::null_mut();
    let code = MFCreateMediaType(&mut media_type);
    if code < 0 {
        return Err(format!("no media type ({})", failed(code)));
    }
    let mut result = attrs_set_guid(media_type, &MF_MT_MAJOR_TYPE, &MFMediaType_Video);
    if result >= 0 {
        result = attrs_set_guid(media_type, &MF_MT_SUBTYPE, &MFVideoFormat_H264);
    }
    if result >= 0 {
        result = attrs_set_u32(media_type, &MF_MT_INTERLACE_MODE, MFVIDEO_INTERLACE_PROGRESSIVE);
    }
    if result >= 0 {
        result = attrs_set_u64(media_type, &MF_MT_FRAME_SIZE, pack(width, height));
    }
    if result >= 0 {
        result = attrs_set_u64(media_type, &MF_MT_FRAME_RATE, pack(fps.max(1), 1));
    }
    if result < 0 {
        release(media_type);
        return Err(format!("the input type was refused ({})", failed(result)));
    }
    let code = set_input_type(transform, media_type);
    release(media_type);
    if code < 0 {
        return Err(format!("the decoder refused an H.264 input type ({})", failed(code)));
    }
    Ok(())
}

/// Is the decoder there and will it take our input type?
pub fn probe() -> Result<(), String> {
    start()?;
    unsafe {
        let mut transform: *mut core::ffi::c_void = std::ptr::null_mut();
        let code = CoCreateInstance(
            &CLSID_CMSH264_DECODER_MFT,
            std::ptr::null_mut(),
            CLSCTX_INPROC_SERVER,
            &IID_IMFTRANSFORM,
            &mut transform,
        );
        if code < 0 || transform.is_null() {
            return Err(format!(
                "Windows has no Media Foundation H.264 decoder ({})",
                failed(code)
            ));
        }
        let result = make_input_type(transform, 1280, 800, 30);
        release(transform);
        result
    }
}

pub struct RawDecoder {
    transform: *mut core::ffi::c_void,
    width: u32,
    height: u32,
    frame_duration: i64,
    next_time: i64,
}

impl RawDecoder {
    pub fn open(width: u32, height: u32, fps: u32) -> Result<Self, DecodeError> {
        start().map_err(DecodeError::NoDecoder)?;
        unsafe {
            let mut transform: *mut core::ffi::c_void = std::ptr::null_mut();
            let code = CoCreateInstance(
                &CLSID_CMSH264_DECODER_MFT,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_IMFTRANSFORM,
                &mut transform,
            );
            if code < 0 || transform.is_null() {
                return Err(DecodeError::NoDecoder(failed(code)));
            }
            make_input_type(transform, width, height, fps).map_err(DecodeError::NoDecoder)?;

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

    fn negotiate_output(&mut self) -> Result<(), DecodeError> {
        unsafe {
            for index in 0..8u32 {
                let mut candidate: *mut core::ffi::c_void = std::ptr::null_mut();
                let code = output_available_type(self.transform, index, &mut candidate);
                if code < 0 || candidate.is_null() {
                    break;
                }
                let mut subtype = Guid::new(0, 0, 0, [0; 8]);
                let ok = attrs_get_guid(candidate, &MF_MT_SUBTYPE, &mut subtype) >= 0;
                if ok && subtype == MFVideoFormat_NV12 {
                    let mut size = 0u64;
                    if attrs_get_u64(candidate, &MF_MT_FRAME_SIZE, &mut size) >= 0 {
                        let width = (size >> 32) as u32;
                        let height = (size & 0xFFFF_FFFF) as u32;
                        if width > 0 && height > 0 {
                            self.width = width;
                            self.height = height;
                        }
                    }
                    let set = set_output_type(self.transform, candidate);
                    release(candidate);
                    if set < 0 {
                        return Err(DecodeError::Refused(format!("output type ({})", failed(set))));
                    }
                    return Ok(());
                }
                release(candidate);
            }
        }
        Err(DecodeError::Refused(
            "the decoder offered no NV12 output type".to_string(),
        ))
    }

    fn push(&mut self, sample: &[u8]) -> Result<(), DecodeError> {
        unsafe {
            let mut buffer: *mut core::ffi::c_void = std::ptr::null_mut();
            let code = MFCreateMemoryBuffer(sample.len() as u32, &mut buffer);
            if code < 0 {
                return Err(DecodeError::Refused(format!("buffer ({})", failed(code))));
            }
            let mut pointer: *mut u8 = std::ptr::null_mut();
            if buffer_lock(buffer, &mut pointer) < 0 {
                release(buffer);
                return Err(DecodeError::Refused("buffer could not be locked".to_string()));
            }
            std::ptr::copy_nonoverlapping(sample.as_ptr(), pointer, sample.len());
            let _ = buffer_unlock(buffer);
            let _ = buffer_set_length(buffer, sample.len() as u32);

            let mut media_sample: *mut core::ffi::c_void = std::ptr::null_mut();
            if MFCreateSample(&mut media_sample) < 0 {
                release(buffer);
                return Err(DecodeError::Refused("sample could not be made".to_string()));
            }
            let _ = sample_add_buffer(media_sample, buffer);
            let _ = sample_set_time(media_sample, self.next_time);
            let _ = sample_set_duration(media_sample, self.frame_duration);
            self.next_time += self.frame_duration;

            let code = process_input(self.transform, media_sample);
            release(media_sample);
            release(buffer);
            if code < 0 && code != MF_E_NOTACCEPTING {
                return Err(DecodeError::Refused(format!("ProcessInput ({})", failed(code))));
            }
            Ok(())
        }
    }

    fn pull(&mut self) -> Result<Option<Frame>, DecodeError> {
        unsafe {
            let mut info = OutputStreamInfo::default();
            let code = output_stream_info(self.transform, &mut info);
            if code < 0 {
                return Err(DecodeError::Refused(format!("output info ({})", failed(code))));
            }
            let size = if info.size > 0 {
                info.size
            } else {
                Frame::expected_len(self.width, self.height) as u32
            };

            let mut buffer: *mut core::ffi::c_void = std::ptr::null_mut();
            if MFCreateMemoryBuffer(size, &mut buffer) < 0 {
                return Err(DecodeError::Refused("output buffer could not be made".to_string()));
            }
            let mut media_sample: *mut core::ffi::c_void = std::ptr::null_mut();
            if MFCreateSample(&mut media_sample) < 0 {
                release(buffer);
                return Err(DecodeError::Refused("output sample could not be made".to_string()));
            }
            let _ = sample_add_buffer(media_sample, buffer);

            let mut outputs = [OutputDataBuffer {
                stream_id: 0,
                sample: media_sample,
                status: 0,
                events: std::ptr::null_mut(),
            }];
            let mut status = 0u32;
            let code = process_output(self.transform, outputs.as_mut_ptr(), &mut status);

            if code == MF_E_TRANSFORM_NEED_MORE_INPUT {
                release(media_sample);
                release(buffer);
                return Ok(None);
            }
            if code == MF_E_TRANSFORM_STREAM_CHANGE {
                release(media_sample);
                release(buffer);
                self.negotiate_output()?;
                return Ok(None);
            }
            if code < 0 {
                release(media_sample);
                release(buffer);
                return Err(DecodeError::Refused(format!("ProcessOutput ({})", failed(code))));
            }

            let mut contiguous: *mut core::ffi::c_void = std::ptr::null_mut();
            let converted = sample_contiguous(outputs[0].sample, &mut contiguous);
            let source = if converted >= 0 && !contiguous.is_null() {
                contiguous
            } else {
                buffer
            };

            let mut length = 0u32;
            let _ = buffer_length(source, &mut length);
            let expected = Frame::expected_len(self.width, self.height);
            if (length as usize) < expected {
                release(media_sample);
                release(buffer);
                if !contiguous.is_null() && contiguous != buffer {
                    release(contiguous);
                }
                return Err(DecodeError::BadFrame { expected, got: length as usize });
            }

            let mut pointer: *mut u8 = std::ptr::null_mut();
            let mut data = vec![0u8; expected];
            if buffer_lock(source, &mut pointer) >= 0 {
                std::ptr::copy_nonoverlapping(pointer, data.as_mut_ptr(), expected);
                let _ = buffer_unlock(source);
            }

            release(media_sample);
            release(buffer);
            if !contiguous.is_null() && contiguous != buffer {
                release(contiguous);
            }

            Ok(Some(Frame { width: self.width, height: self.height, nv12: data }))
        }
    }
}

impl VideoDecoder for RawDecoder {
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
        for _ in 0..4 {
            match self.pull()? {
                Some(frame) => frames.push(frame),
                None => break,
            }
        }
        Ok(frames)
    }
}

impl Drop for RawDecoder {
    fn drop(&mut self) {
        unsafe { release(self.transform) }
    }
}
