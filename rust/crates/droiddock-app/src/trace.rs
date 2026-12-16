//! A plain record of what the window did, written beside the exe.
//!
//! A screenshot says what the last frame looked like; it cannot say whether the window stopped
//! painting or stopped listening, and those are different faults. This file answers that: every
//! click, key, page switch and frame is one line, in order, with the count of what was drawn. If the
//! last line is a mouse-down and nothing follows, the window stopped. If frames keep arriving, the
//! drawing is wrong instead.
//!
//! It is written for a person to send back, so it says what happened rather than dumping state.

use std::io::Write;
use std::sync::Mutex;

/// Roughly how much is kept. Past this the file starts again, so it can never grow without end.
const LIMIT: u64 = 400_000;

static WRITING: Mutex<()> = Mutex::new(());

fn beside_exe(name: &str) -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|folder| folder.join(name)))
        .unwrap_or_else(|| std::path::PathBuf::from(name))
}

fn append(name: &str, text: &str, restart_at: u64) {
    let path = beside_exe(name);
    let too_big = std::fs::metadata(&path).map(|meta| meta.len() > restart_at).unwrap_or(false);
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    if too_big {
        options.truncate(true);
    }
    if let Ok(mut file) = options.open(&path) {
        if too_big {
            let _ = writeln!(file, "---- the log was getting long, so it starts again here ----");
        }
        let _ = writeln!(file, "[{}] {}", droiddock_core::clock::now(), text);
        let _ = file.flush();
    }
}

/// One thing that happened.
pub fn line(text: &str) {
    if let Ok(_held) = WRITING.lock() {
        append("RunAPKPC-trace.log", text, LIMIT);
    }
}

/// Something went wrong: it goes in the trace and in the error log beside the exe, which is the file
/// the app already tells people to send.
pub fn problem(text: &str) {
    if let Ok(_held) = WRITING.lock() {
        append("RunAPKPC-trace.log", text, LIMIT);
        append("RunAPKPC-error.log", text, LIMIT);
    }
}
