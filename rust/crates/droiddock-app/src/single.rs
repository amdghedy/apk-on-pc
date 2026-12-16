//! One window, one process.
//!
//! Two copies of the exe downloading the same image into the same part file is how a finished
//! download disappears: the second copy's clean-up unlinks the first copy's file, the first keeps
//! writing to a file with no name, and when it finishes it measures nothing. Nothing inside one
//! copy can do that, so the answer is to refuse the second copy.
//!
//! A named mutex is the Windows way to say this: the first copy creates it, the second one finds
//! it already there and closes. The name is per logon session, so two people on one machine can
//! each run their own.

/// Whether another copy of this program is already running.
#[cfg(windows)]
pub fn already_running() -> bool {
    use std::ffi::c_void;

    extern "system" {
        fn CreateMutexW(attributes: *mut c_void, owner: i32, name: *const u16) -> *mut c_void;
        fn GetLastError() -> u32;
    }

    const ERROR_ALREADY_EXISTS: u32 = 183;

    let name: Vec<u16> = "Local\\RunAPKPC-launcher\0".encode_utf16().collect();
    let handle = unsafe { CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr()) };
    if handle.is_null() {
        // The mutex could not be made at all. That is not a reason to refuse to start: the app
        // works without it, and a launcher that will not launch is worse than one that might
        // share a download.
        return false;
    }
    // The handle is deliberately never closed. Closing it would let a second copy in while this
    // one is still running, and the process exit releases it anyway.
    unsafe { GetLastError() == ERROR_ALREADY_EXISTS }
}

#[cfg(not(windows))]
pub fn already_running() -> bool {
    false
}

/// A message box that works before there is a window to own it.
///
/// `nwg::modal_error_message` takes a control to be the owner and panics when it is given
/// `ControlHandle::NoHandle`, so it cannot be used before the window exists: the panic hook used
/// it that way, which would have aborted the process instead of showing the sentence. This calls
/// Windows directly with no owner at all.
#[cfg(windows)]
pub fn alert(caption: &str, text: &str) {
    use std::ffi::c_void;

    extern "system" {
        fn MessageBoxW(owner: *mut c_void, text: *const u16, caption: *const u16, kind: u32)
            -> i32;
    }

    const MB_OK: u32 = 0x0000_0000;
    const MB_ICONINFORMATION: u32 = 0x0000_0040;
    const MB_SETFOREGROUND: u32 = 0x0001_0000;

    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() };
    let text = wide(text);
    let caption = wide(caption);
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND,
        );
    }
}

#[cfg(not(windows))]
pub fn alert(_caption: &str, _text: &str) {}
