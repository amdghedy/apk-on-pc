//! Fetching over HTTPS, with what Windows already has.
//!
//! WinHTTP is part of Windows, so the app stays a single exe with nothing to install: no TLS
//! library is linked in and no certificate store is shipped. Every failure comes back as a
//! sentence, because the window has nowhere to put a code.

use crate::Fetch;

/// The agent name the catalogue sees.
const AGENT: &str = "RunAPKPC/0.2 (Windows launcher for Android apps)";

/// Split an https URL into the host and the path WinHTTP wants.
fn split(url: &str) -> Result<(String, String, u16), String> {
    let (scheme, rest) = url
        .split_once("://")
        .ok_or_else(|| format!("'{url}' is not an address this app can open"))?;
    let secure = match scheme.to_ascii_lowercase().as_str() {
        "https" => true,
        "http" => false,
        other => return Err(format!("'{other}' addresses are not used here: {url}")),
    };
    let (host, path) = match rest.split_once('/') {
        Some((host, path)) => (host, format!("/{path}")),
        None => (rest, "/".to_string()),
    };
    if host.is_empty() {
        return Err(format!("'{url}' has no site name in it"));
    }
    let host = host.rsplit('@').next().unwrap_or(host).to_string();
    Ok((host, path, if secure { 443 } else { 80 }))
}

/// The real fetcher.
#[derive(Debug, Default, Clone, Copy)]
pub struct WinHttp;

impl Fetch for WinHttp {
    fn get(&mut self, url: &str) -> Result<Vec<u8>, String> {
        get(url)
    }

    fn get_to(
        &mut self,
        url: &str,
        path: &std::path::Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<u64, String> {
        get_to(url, path, progress)
    }

    fn resume_to(
        &mut self,
        url: &str,
        path: &std::path::Path,
        from: u64,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<crate::Continued, String> {
        resume_to(url, path, from, progress)
    }
}

#[cfg(windows)]
mod imp {
    use super::{split, AGENT};
    use std::ffi::c_void;
    use std::io::Write;

    type Handle = *mut c_void;

    #[link(name = "winhttp")]
    extern "system" {
        fn WinHttpOpen(
            agent: *const u16,
            access: u32,
            proxy: *const u16,
            bypass: *const u16,
            flags: u32,
        ) -> Handle;
        fn WinHttpConnect(session: Handle, host: *const u16, port: u16, reserved: u32) -> Handle;
        fn WinHttpOpenRequest(
            connect: Handle,
            verb: *const u16,
            path: *const u16,
            version: *const u16,
            referrer: *const u16,
            accept_types: *const u16,
            flags: u32,
        ) -> Handle;
        fn WinHttpSetOption(handle: Handle, option: u32, buffer: *mut c_void, len: u32) -> i32;
        fn WinHttpSetTimeouts(handle: Handle, resolve: i32, connect: i32, send: i32, receive: i32)
            -> i32;
        fn WinHttpSendRequest(
            request: Handle,
            headers: *const u16,
            headers_len: u32,
            optional: *mut c_void,
            optional_len: u32,
            total: u32,
            context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(request: Handle, reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            request: Handle,
            info_level: u32,
            name: *const u16,
            buffer: *mut c_void,
            buffer_len: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpReadData(request: Handle, buffer: *mut c_void, to_read: u32, read: *mut u32)
            -> i32;
        fn WinHttpCloseHandle(handle: Handle) -> i32;
    }

    const ACCESS_AUTOMATIC_PROXY: u32 = 4;
    const FLAG_SECURE: u32 = 0x0080_0000;
    const QUERY_STATUS_CODE: u32 = 19;
    const QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
    const QUERY_CONTENT_LENGTH: u32 = 5;
    /// A header asked for by name rather than by the number Windows gives it.
    const QUERY_CUSTOM: u32 = 65535;
    const OPTION_REDIRECT_POLICY: u32 = 110;
    const REDIRECT_ALLOW_SAME_SCHEME: u32 = 1;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// A handle that is closed however the function below leaves.
    struct Owned(Handle);
    impl Drop for Owned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    pub fn get(url: &str) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let status = std::cell::Cell::new(0u32);
        let range_start: std::cell::Cell<Option<u64>> = std::cell::Cell::new(None);
        transfer(url, None, &status, &range_start, &mut |chunk, _total| {
            out.extend_from_slice(chunk);
            Ok(())
        })?;
        if out.is_empty() {
            return Err(String::from("the download was empty"));
        }
        Ok(out)
    }

    /// The same request, handed over in pieces so a two gigabyte file never sits in memory.
    pub fn get_to(
        url: &str,
        path: &std::path::Path,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<u64, String> {
        let mut file = std::fs::File::create(path)
            .map_err(|why| format!("could not start writing {}: {why}", path.display()))?;
        let mut written: u64 = 0;
        let status = std::cell::Cell::new(0u32);
        let range_start: std::cell::Cell<Option<u64>> = std::cell::Cell::new(None);
        transfer(url, None, &status, &range_start, &mut |chunk, length| {
            file.write_all(chunk)
                .map_err(|why| format!("could not write to {}: {why}", path.display()))?;
            written += chunk.len() as u64;
            progress(written, length);
            Ok(())
        })?;
        file.flush().map_err(|why| format!("could not finish writing {}: {why}", path.display()))?;
        if written == 0 {
            return Err(String::from("the download was empty"));
        }
        Ok(written)
    }

    /// Carry on from where a stopped download left off, and say where the server actually began.
    ///
    /// The range header is only sent when there is something to carry on from. A server that
    /// ignores it answers 200 and sends the whole file again, and then the part file is emptied
    /// first: appending a whole file on top of two gigabytes already there would make an image
    /// that only the checksum would catch, an hour later.
    pub fn resume_to(
        url: &str,
        path: &std::path::Path,
        from: u64,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<crate::Continued, String> {
        if from == 0 {
            let written = get_to(url, path, progress)?;
            return Ok(crate::Continued { started_at: 0, written, total: None });
        }
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)
            .map_err(|why| format!("could not open {} to carry on with it: {why}", path.display()))?;
        let header = format!("Range: bytes={from}-\r\n");
        let status = std::cell::Cell::new(0u32);
        let mut began_at = from;
        let mut decided = false;
        let mut written: u64 = 0;
        let mut server_total: u64 = 0;
        let range_start: std::cell::Cell<Option<u64>> = std::cell::Cell::new(None);
        transfer(url, Some(&header), &status, &range_start, &mut |chunk, length| {
            server_total = length;
            if !decided {
                decided = true;
                // 206 is the server saying it started where it was asked to. Anything else that
                // got this far is the whole file from the beginning.
                if status.get() != 206 {
                    began_at = 0;
                    file.set_len(0)
                        .map_err(|why| format!("could not empty {}: {why}", path.display()))?;
                } else if let Some(start) = range_start.get() {
                    // A mirror that says 206 and then sends from a different place would put the
                    // wrong bytes in the middle of a two gigabyte file, and only the checksum
                    // would notice, an hour later. Nothing is written when it disagrees.
                    if start != from {
                        return Err(format!(
                            "the server answered from byte {start} when byte {from} was asked for, so nothing was written"
                        ));
                    }
                }
            }
            file.write_all(chunk)
                .map_err(|why| format!("could not write to {}: {why}", path.display()))?;
            written += chunk.len() as u64;
            progress(began_at + written, began_at + length);
            Ok(())
        })?;
        file.flush().map_err(|why| format!("could not finish writing {}: {why}", path.display()))?;
        if written == 0 {
            return Err(String::from("the server had nothing more to send"));
        }
        // For a range that runs to the end of the file, the length the server sent is the rest of
        // it, so the whole file is where it began plus what it sent. That is what the caller
        // checks against the size it expects: a mirror holding a different file is refused before
        // a byte is appended to a part file that belongs to the right one.
        let total = if server_total == 0 { None } else { Some(began_at + server_total) };
        Ok(crate::Continued { started_at: began_at, written, total })
    }

    /// One request, with an optional header, streamed into `sink`.
    ///
    /// The status is put in `status` as soon as the answer arrives, before a byte of the body is
    /// read, because the caller decides where to write the first chunk from it: 200 and 206 mean
    /// different things when a file is already half there.
    fn transfer(
        url: &str,
        headers: Option<&str>,
        status_out: &std::cell::Cell<u32>,
        range_start_out: &std::cell::Cell<Option<u64>>,
        sink: &mut dyn FnMut(&[u8], u64) -> Result<(), String>,
    ) -> Result<(), String> {
        let (host, path, port) = split(url)?;
        let agent = wide(AGENT);
        let host_w = wide(&host);
        let path_w = wide(&path);
        let verb = wide("GET");

        let session = Owned(unsafe {
            WinHttpOpen(agent.as_ptr(), ACCESS_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0)
        });
        if session.0.is_null() {
            return Err(format!("Windows would not start a connection to {host}"));
        }
        unsafe {
            WinHttpSetTimeouts(session.0, 10_000, 10_000, 30_000, 120_000);
            let mut policy = REDIRECT_ALLOW_SAME_SCHEME;
            WinHttpSetOption(
                session.0,
                OPTION_REDIRECT_POLICY,
                &mut policy as *mut u32 as *mut c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }

        let connect = Owned(unsafe { WinHttpConnect(session.0, host_w.as_ptr(), port, 0) });
        if connect.0.is_null() {
            return Err(format!("Windows could not reach {host}"));
        }

        let flags = if port == 443 { FLAG_SECURE } else { 0 };
        let request = Owned(unsafe {
            WinHttpOpenRequest(
                connect.0,
                verb.as_ptr(),
                path_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                flags,
            )
        });
        if request.0.is_null() {
            return Err(format!("Windows would not build a request for {url}"));
        }

        // A range request is the only header this app ever sends, and only to carry on with a
        // download that stopped.
        let extra = headers.map(wide);
        let (header_ptr, header_len) = match &extra {
            Some(text) => (text.as_ptr(), (text.len() - 1) as u32),
            None => (std::ptr::null(), 0),
        };
        if unsafe {
            WinHttpSendRequest(request.0, header_ptr, header_len, std::ptr::null_mut(), 0, 0, 0)
        } == 0
        {
            return Err(format!("{host} did not accept the request for {url}"));
        }
        if unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) } == 0 {
            return Err(format!("{host} did not answer the request for {url}"));
        }

        let mut status: u32 = 0;
        let mut len = std::mem::size_of::<u32>() as u32;
        let asked = unsafe {
            WinHttpQueryHeaders(
                request.0,
                QUERY_STATUS_CODE | QUERY_FLAG_NUMBER,
                std::ptr::null(),
                &mut status as *mut u32 as *mut c_void,
                &mut len,
                std::ptr::null_mut(),
            )
        };
        if asked == 0 {
            return Err(format!("{host} answered without a status, so nothing was used"));
        }
        if status != 200 && status != 206 {
            return Err(match status {
                404 => format!("{url} is not there any more (404)"),
                403 => format!("{host} refused the request (403)"),
                416 => format!("{host} has nothing to send from that point in the file (416)"),
                other => format!("{host} answered {other} instead of the file"),
            });
        }
        // Told to the caller before the body is read, so it knows whether the bytes are the whole
        // file or the rest of one.
        status_out.set(status);
        // Where a 206 says it began. A server is free to answer a range request with a different
        // start, and appending those bytes to the end of a part file is one way a file ends up
        // with the wrong fourteen megabytes inside it.
        if status == 206 {
            range_start_out.set(content_range_start(request.0));
        }

        // How big the file is, if the server says. 0 means it did not, and the caller shows a
        // count without a total rather than a made-up one.
        let mut total: u64 = 0;
        // The buffer for a number query is the size of the number it writes, and the length asked
        // for here is a 64-bit one because the answer is a u64.
        let mut length: u32 = std::mem::size_of::<u64>() as u32;
        let asked = unsafe {
            WinHttpQueryHeaders(
                request.0,
                QUERY_CONTENT_LENGTH | QUERY_FLAG_NUMBER,
                std::ptr::null(),
                &mut total as *mut u64 as *mut c_void,
                &mut length,
                std::ptr::null_mut(),
            )
        };
        if asked == 0 {
            total = 0;
        }

        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let mut read: u32 = 0;
            let ok = unsafe {
                WinHttpReadData(
                    request.0,
                    buffer.as_mut_ptr() as *mut c_void,
                    buffer.len() as u32,
                    &mut read,
                )
            };
            if ok == 0 {
                return Err(format!("the download from {host} stopped part way through"));
            }
            if read == 0 {
                break;
            }
            sink(&buffer[..read as usize], total)?;
        }
        Ok(())
    }

    /// The first byte a Content-Range header names, as in `bytes 1000-1999/2000`.
    ///
    /// `None` when the server did not send one, or sent something this program does not read.
    fn content_range_start(request: Handle) -> Option<u64> {
        let name = wide("Content-Range");
        let mut buffer = [0u16; 128];
        let mut len = (buffer.len() * 2) as u32;
        let asked = unsafe {
            WinHttpQueryHeaders(
                request,
                QUERY_CUSTOM,
                name.as_ptr(),
                buffer.as_mut_ptr() as *mut c_void,
                &mut len,
                std::ptr::null_mut(),
            )
        };
        if asked == 0 {
            return None;
        }
        let chars = (len as usize / 2).min(buffer.len());
        let text: String = String::from_utf16_lossy(&buffer[..chars]);
        let text = text.trim_end_matches('\0').trim();
        let rest = text.strip_prefix("bytes")?.trim_start();
        let start = rest.split('-').next()?.trim();
        start.parse::<u64>().ok()
    }
}

#[cfg(windows)]
pub use imp::{get, get_to, resume_to};

#[cfg(not(windows))]
pub fn get(_url: &str) -> Result<Vec<u8>, String> {
    Err("this build was not made for Windows, so it cannot download anything".to_string())
}

#[cfg(not(windows))]
pub fn get_to(
    _url: &str,
    _path: &std::path::Path,
    _progress: &mut dyn FnMut(u64, u64),
) -> Result<u64, String> {
    Err("this build was not made for Windows, so it cannot download anything".to_string())
}

#[cfg(not(windows))]
pub fn resume_to(
    _url: &str,
    _path: &std::path::Path,
    _from: u64,
    _progress: &mut dyn FnMut(u64, u64),
) -> Result<crate::Continued, String> {
    Err("this build was not made for Windows, so it cannot download anything".to_string())
}

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn an_address_is_split_into_what_winhttp_wants() {
        let (host, path, port) = split("https://f-droid.org/repo/index-v1.json").unwrap();
        assert_eq!(host, "f-droid.org");
        assert_eq!(path, "/repo/index-v1.json");
        assert_eq!(port, 443);
    }

    #[test]
    fn an_address_with_no_path_still_asks_for_the_root() {
        assert_eq!(split("https://f-droid.org").unwrap().1, "/");
    }

    #[test]
    fn anything_that_is_not_a_web_address_is_refused_in_a_sentence() {
        assert!(split("file:///C:/x").unwrap_err().contains("not used here"));
        assert!(split("nonsense").unwrap_err().contains("not an address"));
        assert!(split("https:///x").unwrap_err().contains("no site name"));
    }
}
