//! The Windows clipboard, read only.
//!
//! Android 10 and later let nothing outside the guest write the guest's clipboard unless it is the
//! focused app or the default input method, so the app cannot paste for the person. It reads what
//! they copied on Windows and types it into the Android app that already has focus. Reading is the
//! only thing here: the app never puts anything on their clipboard.

/// The text on the Windows clipboard, or a sentence saying why there is none.
#[cfg(windows)]
pub fn text() -> Result<String, String> {
    use std::ffi::c_void;

    type Handle = *mut c_void;
    const CF_UNICODETEXT: u32 = 13;

    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(owner: Handle) -> i32;
        fn CloseClipboard() -> i32;
        fn GetClipboardData(format: u32) -> Handle;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalLock(memory: Handle) -> *mut c_void;
        fn GlobalUnlock(memory: Handle) -> i32;
        fn GlobalSize(memory: Handle) -> usize;
    }
    // Another program can hold the clipboard for a moment while it copies. A few tries over a
    // fraction of a second is what every Windows program does here.
    let mut opened = false;
    for attempt in 0..5 {
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            opened = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20 * (attempt + 1) as u64));
    }
    if !opened {
        return Err(String::from(
            "the clipboard is busy in another program, so nothing was typed",
        ));
    }

    let result = (|| {
        if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) } == 0 {
            return Err(String::from("there is no text on the clipboard, so nothing was typed"));
        }
        let data = unsafe { GetClipboardData(CF_UNICODETEXT) };
        if data.is_null() {
            return Err(String::from("the clipboard gave no text, so nothing was typed"));
        }
        let pointer = unsafe { GlobalLock(data) } as *const u16;
        if pointer.is_null() {
            return Err(String::from("the clipboard text could not be read, so nothing was typed"));
        }
        let size = unsafe { GlobalSize(data) } / 2;
        let mut units: Vec<u16> = Vec::with_capacity(size.min(1 << 20));
        unsafe {
            for index in 0..size {
                let unit = *pointer.add(index);
                if unit == 0 {
                    break;
                }
                units.push(unit);
            }
            GlobalUnlock(data);
        }
        // Windows hands over UTF-16, so a character outside the basic plane is two units and only
        // a pair read together comes out right.
        let text = String::from_utf16_lossy(&units);
        if text.is_empty() {
            return Err(String::from("the clipboard is empty, so nothing was typed"));
        }
        Ok(text)
    })();

    unsafe {
        CloseClipboard();
    }
    result
}

/// Whether either Control key is down right now.
///
/// The window hears keys, not modifiers: Windows reports the key and the state of Control
/// separately, and this is that state.
#[cfg(windows)]
pub fn control_is_down() -> bool {
    const VK_CONTROL: i32 = 0x11;
    #[link(name = "user32")]
    extern "system" {
        fn GetKeyState(key: i32) -> i16;
    }
    unsafe { GetKeyState(VK_CONTROL) < 0 }
}

#[cfg(not(windows))]
pub fn control_is_down() -> bool {
    false
}

/// The clipboard is Windows' own; elsewhere this build has nothing to read.
#[cfg(not(windows))]
pub fn text() -> Result<String, String> {
    Err(String::from("this build was not made for Windows, so it cannot read the clipboard"))
}
