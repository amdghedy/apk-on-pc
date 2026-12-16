//! The window that shows one Android app.
//!
//! Frames arrive on a worker thread, which is the only way to keep the window answering while a
//! socket blocks. Each picture goes into a slot that holds the newest one; a notice wakes the
//! window, which takes whatever is there and paints it. Old frames are dropped rather than
//! queued, because a late frame is worth nothing.
//!
//! Nothing here is clever about failure: if the stream cannot start or stops, the window says so
//! in one sentence and points back at the guest window.

use droiddock_core::StreamPlan;
use droiddock_stream::{self as stream, Ending, Picture, Sink};
use native_windows_gui as nwg;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// What the worker and the window share.
#[derive(Default)]
pub struct Shared {
    /// The newest picture, already BGRA.
    pub picture: Mutex<Option<(u32, u32, Vec<u8>)>>,
    /// Set once the stream has ended, with the sentence to show.
    pub ending: Mutex<Option<String>>,
    pub frames: Mutex<usize>,
    /// The notification text the poll thread left for the window to paint.
    pub notices: Mutex<Option<String>>,
}

struct SlotSink {
    shared: Arc<Shared>,
    notice: nwg::NoticeSender,
    stop: Arc<AtomicBool>,
}

impl Sink for SlotSink {
    fn frame(&mut self, picture: &Picture) -> bool {
        if self.stop.load(Ordering::Relaxed) {
            return false;
        }
        if let Ok(mut slot) = self.shared.picture.lock() {
            *slot = Some((picture.width, picture.height, picture.pixels.clone()));
        }
        self.notice.notice();
        true
    }
}

/// Turn BGRA pixels into the bytes of a 32-bit BMP, which is what a Windows bitmap is made from.
pub fn bmp_bytes(width: u32, height: u32, bgra: &[u8]) -> Vec<u8> {
    let row = width as usize * 4;
    let image_size = row * height as usize;
    let mut out = Vec::with_capacity(54 + image_size);

    out.extend_from_slice(b"BM");
    out.extend_from_slice(&((54 + image_size) as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());

    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    // Negative height: rows are stored top down, which is how they arrive.
    out.extend_from_slice(&(-(height as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&(image_size as u32).to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());

    out.extend_from_slice(&bgra[..image_size.min(bgra.len())]);
    out
}

/// Show one app's window until the person closes it. Returns the sentence for the main window,
/// or an empty string when the stream simply ended because the window closed.
pub fn show(
    plan: StreamPlan,
    title: &str,
    package: &str,
    book: &droiddock_core::SizeBook,
    size_note: &str,
    paths: droiddock_core::EnginePaths,
) -> String {
    let (width, height) = (plan.width, plan.height);
    let shared = Arc::new(Shared::default());
    let stop = Arc::new(AtomicBool::new(false));

    let mut window = nwg::Window::default();
    nwg::Window::builder()
        .title(title)
        .size((width as i32 + 16, height as i32 + 168))
        .center(true)
        .build(&mut window)
        .expect("viewer window");

    let mut picture = nwg::ImageFrame::default();
    nwg::ImageFrame::builder()
        .parent(&window)
        .position((8, 8))
        .size((width as i32, height as i32))
        .background_color(Some([16, 18, 24]))
        .build(&mut picture)
        .expect("picture area");

    let mut status = nwg::Label::default();
    nwg::Label::builder()
        .parent(&window)
        .position((10, height as i32 + 18))
        .size((width as i32 - 160, 44))
        .text(&format!(
            "Showing this app in its own window, decoded by Windows, at {}. Press the size button to change it for this app; the next window uses it. If this window stays black, close it and press Open in Android: the app is installed there too.{size_note}",
            droiddock_core::window_size::name_of(plan.width, plan.height)
        ))
        .build(&mut status)
        .expect("status line");

    // Notifications, read out of Android through adb. A list rather than a toast: a toast from a
    // portable exe can be attributed to the wrong app, which is worse than no toast.
    let mut notices = nwg::Label::default();
    nwg::Label::builder()
        .parent(&window)
        .position((10, height as i32 + 68))
        .size((width as i32 - 4, 92))
        .text("Notifications: reading what Android is showing, every five seconds.")
        .build(&mut notices)
        .expect("notifications");

    // The size is one of two, remembered per app. It applies to the next window rather than this
    // one: changing the guest's screen underneath a running stream would kill it mid-picture.
    let mut size_button = nwg::Button::default();
    nwg::Button::builder()
        .parent(&window)
        .position((width as i32 - 140, height as i32 + 18))
        .size((124, 26))
        .text(&format!("Size: {}", droiddock_core::window_size::name_of(plan.width, plan.height)))
        .build(&mut size_button)
        .expect("size button");

    // Both handlers below write into the status line, so it is shared rather than moved into one.
    let status = std::rc::Rc::new(status);
    let notices = std::rc::Rc::new(notices);



    let mut notice = nwg::Notice::default();
    nwg::Notice::builder()
        .parent(&window)
        .build(&mut notice)
        .expect("notice");
    let sender = notice.sender();

    // The poll. Five seconds is slow enough to cost nothing and quick enough to read; what it
    // cannot do is see a notification that appears and clears in between, and the window says so.
    {
        let stop = stop.clone();
        let paths = paths.clone();
        let shared = shared.clone();
        let sender = notice.sender();
        std::thread::spawn(move || {
            let engine = droiddock_backends::chosen(paths);
            while !stop.load(Ordering::Relaxed) {
                let text = match engine.notifications() {
                    Ok(found) if found.is_empty() => {
                        String::from("Notifications: none right now. Read from Android every five seconds.")
                    }
                    Ok(found) => {
                        let mut lines = vec![String::from(
                            "Notifications, read from Android every five seconds:",
                        )];
                        for notice in found.iter().take(4) {
                            lines.push(notice.line());
                        }
                        lines.join("\r\n")
                    }
                    Err(error) => format!("Notifications: {}.", error.sentence()),
                };
                if let Ok(mut slot) = shared.notices.lock() {
                    *slot = Some(text);
                }
                sender.notice();
                for _ in 0..50 {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        });
    }

    {
        let shared = shared.clone();
        let stop = stop.clone();
        let sender = sender.clone();
        std::thread::spawn(move || {
            let mut sink = SlotSink { shared: shared.clone(), notice: sender, stop };
            let ask = stream::Ask {
                width: plan.width,
                height: plan.height,
                dpi: plan.dpi,
                fps: plan.fps,
                ..stream::Ask::default()
            };
            // Built here rather than handed in: the link owns a socket and the decoder owns a COM
            // object, and neither is moved between threads.
            let sentence = match droiddock_backends::decoder(plan.width, plan.height, plan.fps) {
                Ok(mut decoder) => {
                    let mut link = droiddock_backends::stream_link(&plan);
                    let Ending { sentence, pictures } =
                        stream::run(link.as_mut(), decoder.as_mut(), &mut sink, ask);
                    if let Ok(mut slot) = shared.frames.lock() {
                        *slot = pictures;
                    }
                    sentence
                }
                Err(why) => why,
            };
            if let Ok(mut slot) = shared.ending.lock() {
                *slot = Some(sentence);
            }
            sink.notice.notice();
        });
    }

    let handler = {
        let shared = shared.clone();
        let stop = stop.clone();
        let window_handle = window.handle;
        // The handler is an Fn, so the bitmap it holds and the "has anything been painted"
        // flag live in a cell beside it. The bitmap has to outlive the control that shows it.
        let held = std::rc::Rc::new(std::cell::RefCell::new((None::<nwg::Bitmap>, false)));
        let status = status.clone();
        let notices = notices.clone();
        nwg::full_bind_event_handler(&window_handle, move |event, _data, _handle| match event {
            nwg::Event::OnNotice => {
                let newest_notices = shared.notices.lock().ok().and_then(|mut slot| slot.take());
                if let Some(text) = newest_notices {
                    notices.set_text(&text);
                }
                let newest = shared.picture.lock().ok().and_then(|mut slot| slot.take());
                if let Some((w, h, pixels)) = newest {
                    let bytes = bmp_bytes(w, h, &pixels);
                    if let Ok(created) = nwg::Bitmap::from_bin(&bytes) {
                        let mut held = held.borrow_mut();
                        held.0 = Some(created);
                        if let Some(bit) = held.0.as_ref() {
                            picture.set_bitmap(Some(bit));
                        }
                        held.1 = true;
                    }
                }
                if let Ok(ending) = shared.ending.lock() {
                    if let Some(sentence) = ending.as_ref() {
                        if !sentence.is_empty() {
                            let frames = shared.frames.lock().map(|n| *n).unwrap_or(0);
                            status.set_text(&format!(
                                "{sentence} The app is still installed and running in Android: press Open in Android in the main window. ({frames} frames shown{})",
                                if held.borrow().1 { ", then the stream stopped" } else { "" }
                            ));
                        }
                    }
                }
            }
            nwg::Event::OnWindowClose => {
                stop.store(true, Ordering::Relaxed);
                window.close();
            }
            _ => {}
        })
    };

    let size_handler = {
        let book = book.clone();
        let package = package.to_string();
        let size_button = size_button;
        let status = status.clone();
        let handle = size_button.handle;
        nwg::full_bind_event_handler(&handle, move |event, _, _| {
            if let nwg::Event::OnButtonClick = event {
                let (width, height) = book.get(&package);
                let (next_width, next_height) = droiddock_core::window_size::next(width, height);
                book.set(&package, next_width, next_height);
                let name = droiddock_core::window_size::name_of(next_width, next_height);
                size_button.set_text(&format!("Size: {name}"));
                status.set_text(&format!(
                    "This app's window will open at {name} next time. Android is still at {} until then.",
                    droiddock_core::window_size::name_of(width, height)
                ));
            }
        })
    };

    nwg::dispatch_thread_events();
    stop.store(true, Ordering::Relaxed);
    nwg::unbind_event_handler(&handler);
    nwg::unbind_event_handler(&size_handler);

    shared
        .ending
        .lock()
        .ok()
        .and_then(|slot| slot.clone())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::bmp_bytes;

    #[test]
    fn a_picture_becomes_a_bitmap_a_windows_control_can_hold() {
        let bgra = vec![0u8, 0, 255, 255, 0, 255, 0, 255];
        let bmp = bmp_bytes(2, 1, &bgra);
        assert_eq!(&bmp[0..2], b"BM");
        assert_eq!(bmp.len(), 54 + 8);
        assert_eq!(i32::from_le_bytes(bmp[18..22].try_into().unwrap()), 2);
        assert_eq!(i32::from_le_bytes(bmp[22..26].try_into().unwrap()), -1);
        assert_eq!(u16::from_le_bytes(bmp[28..30].try_into().unwrap()), 32);
        assert_eq!(&bmp[54..], &bgra[..]);
    }

    #[test]
    fn a_picture_shorter_than_its_size_does_not_panic() {
        let bmp = bmp_bytes(4, 4, &[1, 2, 3]);
        assert_eq!(bmp.len(), 54 + 3);
    }
}
