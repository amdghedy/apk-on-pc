//! The window's own painting: the dark palette, the text, the buttons, the fields and the tables.
//!
//! Stock Win32 controls cannot be relied on for this. A label paints its own rectangle in the
//! system colour, an edit control paints itself white whatever the app asks for, and a button
//! draws in the visual-style theme. So everything is drawn here, on the window itself, in one place
//! where the colour, the size and the position are decided together.
//!
//! What is on screen lives in `droiddock_scene`, which knows nothing about Windows. This file is
//! the only thing that draws it, and the only thing that turns a mouse or a key into a change.

use droiddock_scene::{self as scene, Scene};
use native_windows_gui as nwg;
use std::sync::atomic::{AtomicIsize, AtomicU64, AtomicUsize, Ordering};
use std::sync::Mutex;

pub use droiddock_scene::{Role, Style, EVERY};

/// The page.
pub const PAPER: [u8; 3] = [20, 24, 33];
/// The sidebar and the footer strip, a shade darker than the page.
pub const PANEL: [u8; 3] = [15, 19, 26];
/// Buttons and fields.
pub const SURFACE: [u8; 3] = [34, 41, 54];
/// A button being pressed.
pub const PRESSED: [u8; 3] = [48, 58, 76];
/// The page that is showing, in the sidebar.
pub const ACTIVE: [u8; 3] = [31, 40, 56];
/// Borders and dividers.
pub const EDGE: [u8; 3] = [48, 58, 74];
/// Text.
pub const INK: [u8; 3] = [235, 238, 245];
/// Text that is there but not the point.
pub const MUTED: [u8; 3] = [143, 154, 175];
/// The one accent, for the current page and the primary action.
pub const ACCENT: [u8; 3] = [96, 140, 255];
/// Text on the accent.
pub const ON_ACCENT: [u8; 3] = [12, 16, 24];

fn pixels(style: Style) -> i32 {
    match style {
        Style::Title => 26,
        Style::Brand => 22,
        Style::Body => 15,
        Style::Quiet => 13,
        Style::Paragraph => 15,
    }
}

fn weight(style: Style) -> i32 {
    match style {
        Style::Title | Style::Brand => 700,
        Style::Body | Style::Paragraph => 400,
        Style::Quiet => 500,
    }
}

fn ink_of(style: Style) -> [u8; 3] {
    match style {
        Style::Quiet => MUTED,
        _ => INK,
    }
}

fn flags(style: Style) -> u32 {
    match style {
        Style::Paragraph => DT_WORDBREAK | DT_LEFT | DT_TOP,
        // A line that does not fit ends with an ellipsis. Nothing in this window may be cut
        // mid-word: a sentence that stops without a mark reads as a fault, and it has been one.
        _ => DT_LEFT | DT_TOP | DT_SINGLELINE | DT_END_ELLIPSIS,
    }
}

// ---- the scene, as the rest of the window sees it -------------------------------------------

/// Put a line of text on the window. The returned id is how it is changed later.
pub fn text(page: u8, rect: (i32, i32, i32, i32), body: &str, style: Style) -> u32 {
    let id = scene::lock().text(page, to_rect(rect), body, style);
    repaint();
    id
}

/// Put a button on the window. The returned id is how it is changed and how a click is reported.
pub fn button(page: u8, rect: (i32, i32, i32, i32), label: &str, role: Role) -> u32 {
    let id = scene::lock().button(page, to_rect(rect), label, role);
    repaint();
    id
}

/// A sidebar entry: on every page, lit when its page is the one showing.
pub fn nav(page: u8, rect: (i32, i32, i32, i32), label: &str) -> u32 {
    let id = scene::lock().nav(page, to_rect(rect), label);
    repaint();
    id
}

/// Put a text field on the window.
pub fn field(
    page: u8,
    rect: (i32, i32, i32, i32),
    value: &str,
    numeric: bool,
    action: Option<u32>,
) -> u32 {
    let id = scene::lock().field(page, to_rect(rect), value, numeric, action);
    repaint();
    id
}

/// Put a table on the window. Columns are a caption and a width.
pub fn table(page: u8, rect: (i32, i32, i32, i32), columns: &[(&str, i32)]) -> u32 {
    let id = scene::lock().table(page, to_rect(rect), columns);
    repaint();
    id
}

pub fn set_text(id: u32, body: &str) {
    scene::lock().set_text(id, body);
    repaint();
}

pub fn set_label(id: u32, label: &str) {
    scene::lock().set_label(id, label);
    repaint();
}

pub fn set_rows(id: u32, rows: Vec<Vec<String>>) {
    scene::lock().set_rows(id, rows);
    repaint();
}

pub fn set_field_value(id: u32, value: &str) {
    scene::lock().set_field_value(id, value);
    repaint();
}

pub fn field_value(id: u32) -> String {
    scene::lock().field_value(id)
}

pub fn selected(id: u32) -> Option<usize> {
    scene::lock().selected(id)
}

/// Show one page. One call, because the scene switches every kind of thing it holds: a page's
/// buttons, its fields, its tables and its text all arrive together or not at all.
pub fn show_page(page: u8) {
    FRAMES_TO_LOG.store(2, Ordering::Relaxed);
    let mut held = scene::lock();
    held.show_page(page);
    let (lines, buttons, fields, tables) = held.counts();
    drop(held);
    crate::trace::line(&format!(
        "page {page} shown: {lines} lines, {buttons} buttons, {fields} fields, {tables} tables"
    ));
    repaint();
}

/// A click on a drawn button, once.
pub fn take_click() -> Option<u32> {
    scene::lock().take_click()
}

fn to_rect(rect: (i32, i32, i32, i32)) -> scene::Rect {
    scene::Rect::new(rect.0, rect.1, rect.2, rect.3)
}

/// The scene's rectangle as the Win32 one. Same four numbers in the same order.
fn win(rect: scene::Rect) -> Rect {
    Rect {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

// ---- Win32 -----------------------------------------------------------------------------------

type Hwnd = *mut core::ffi::c_void;
type Hdc = *mut core::ffi::c_void;
type Hbrush = *mut core::ffi::c_void;
type Hpen = *mut core::ffi::c_void;
type Hfont = *mut core::ffi::c_void;
type Lresult = isize;
type WndProc = unsafe extern "system" fn(Hwnd, u32, usize, isize) -> Lresult;

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Default, Clone, Copy)]
struct Size {
    cx: i32,
    cy: i32,
}

#[repr(C)]
#[derive(Default)]
struct Paint {
    hdc: Hdc,
    erase: i32,
    paint: Rect,
    restore: i32,
    inc_update: i32,
    reserved: [u32; 32],
}

const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_CHAR: u32 = 0x0102;
const WM_KEYDOWN: u32 = 0x0100;
const WM_CTLCOLOREDIT: u32 = 0x0133;
const WM_CTLCOLORSTATIC: u32 = 0x0138;
const GWLP_WNDPROC: i32 = -4;
const DT_LEFT: u32 = 0x0000;
const DT_TOP: u32 = 0x0000;
const DT_CENTER: u32 = 0x0001;
const DT_VCENTER: u32 = 0x0004;
const DT_WORDBREAK: u32 = 0x0010;
const DT_SINGLELINE: u32 = 0x0020;
const DT_END_ELLIPSIS: u32 = 0x8000;
const TRANSPARENT: i32 = 1;
const CLEARTYPE_QUALITY: u32 = 5;
const DEFAULT_CHARSET: u32 = 1;

#[link(name = "user32")]
extern "system" {
    fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
    fn CallWindowProcW(previous: WndProc, hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult;
    fn DefWindowProcW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult;
    fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
    fn GetCursorPos(point: *mut Point) -> i32;
    fn ScreenToClient(hwnd: Hwnd, point: *mut Point) -> i32;
    fn DrawTextW(dc: Hdc, text: *const u16, len: i32, rect: *mut Rect, flags: u32) -> i32;
    fn GetTextExtentPoint32W(dc: Hdc, text: *const u16, len: i32, size: *mut Size) -> i32;
    fn InvalidateRect(hwnd: Hwnd, rect: *const Rect, erase: i32) -> i32;
    fn BeginPaint(hwnd: Hwnd, paint: *mut Paint) -> Hdc;
    fn EndPaint(hwnd: Hwnd, paint: *const Paint) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(color: u32) -> Hbrush;
    fn CreatePen(style: i32, width: i32, color: u32) -> Hpen;
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> Hfont;
    fn SetTextColor(dc: Hdc, color: u32) -> u32;
    fn SetBkColor(dc: Hdc, color: u32) -> u32;
    fn SetBkMode(dc: Hdc, mode: i32) -> i32;
    fn FillRect(dc: Hdc, rect: *const Rect, brush: Hbrush) -> i32;
    fn RoundRect(dc: Hdc, left: i32, top: i32, right: i32, bottom: i32, w: i32, h: i32) -> i32;
    fn SelectObject(dc: Hdc, object: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    fn DeleteObject(object: *mut core::ffi::c_void) -> i32;
}

fn colour(rgb: [u8; 3]) -> u32 {
    (rgb[0] as u32) | ((rgb[1] as u32) << 8) | ((rgb[2] as u32) << 16)
}

fn brush(rgb: [u8; 3]) -> Hbrush {
    static SLOTS: Mutex<Option<Vec<(u32, usize)>>> = Mutex::new(None);
    let key = colour(rgb);
    if let Ok(mut held) = SLOTS.lock() {
        let list = held.get_or_insert_with(Vec::new);
        if let Some((_, found)) = list.iter().find(|(k, _)| *k == key) {
            return *found as Hbrush;
        }
        let made = unsafe { CreateSolidBrush(key) };
        list.push((key, made as usize));
        return made;
    }
    unsafe { CreateSolidBrush(key) }
}

/// One font per size and weight, made once.
fn font(size: i32, weight: i32) -> Hfont {
    static SLOTS: Mutex<Option<Vec<((i32, i32), usize)>>> = Mutex::new(None);
    let key = (size, weight);
    if let Ok(mut held) = SLOTS.lock() {
        let list = held.get_or_insert_with(Vec::new);
        if let Some((_, found)) = list.iter().find(|(k, _)| *k == key) {
            return *found as Hfont;
        }
        let face: Vec<u16> = "Segoe UI".encode_utf16().chain(std::iter::once(0)).collect();
        let made = unsafe {
            CreateFontW(
                -size, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY, 0,
                face.as_ptr(),
            )
        };
        list.push((key, made as usize));
        return made;
    }
    std::ptr::null_mut()
}

/// A way to wake the window's event loop when a drawn button is clicked.
static SINK: Mutex<Option<nwg::NoticeSender>> = Mutex::new(None);

pub fn set_click_sink(sender: nwg::NoticeSender) {
    if let Ok(mut held) = SINK.lock() {
        *held = Some(sender);
    }
}

static TOP: AtomicUsize = AtomicUsize::new(0);
static PREVIOUS: AtomicIsize = AtomicIsize::new(0);
static FRAME: AtomicU64 = AtomicU64::new(0);

/// Put the painting on a window. Call once, after the controls exist.
pub fn apply(window: &nwg::Window) {
    let Some(raw) = window.handle.hwnd() else { return };
    let hwnd = raw as Hwnd;
    TOP.store(hwnd as usize, Ordering::Relaxed);
    let entry = paint as *const ();
    let previous = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, entry as usize as isize) };
    PREVIOUS.store(previous, Ordering::Relaxed);
    crate::trace::line("window procedure wrapped: painting and input are handled here");
    start_watchdog();
    repaint();
}

fn repaint() {
    let hwnd = TOP.load(Ordering::Relaxed) as Hwnd;
    if hwnd.is_null() {
        return;
    }
    unsafe {
        InvalidateRect(hwnd, std::ptr::null(), 0);
    }
}

fn send_click(id: u32) {
    scene::lock().push_click(id);
    if let Some(sink) = SINK.lock().ok().and_then(|held| held.clone()) {
        sink.notice();
    }
}

// ---- painting ---------------------------------------------------------------------------------

/// The page, the sidebar, the footer strip and the two hairlines between them.
fn paint_surfaces(dc: Hdc, client: Rect) {
    unsafe {
        FillRect(dc, &client, brush(PAPER));
        let sidebar = Rect {
            left: 0,
            top: 0,
            right: droiddock_layout::SIDEBAR.w,
            bottom: client.bottom,
        };
        FillRect(dc, &sidebar, brush(PANEL));
        let footer = Rect {
            left: droiddock_layout::FOOTER_STRIP.x,
            top: droiddock_layout::FOOTER_STRIP.y,
            right: client.right,
            bottom: client.bottom,
        };
        FillRect(dc, &footer, brush(PANEL));
        let divider = Rect {
            left: droiddock_layout::SIDEBAR.w,
            top: 0,
            right: droiddock_layout::SIDEBAR.w + 1,
            bottom: client.bottom,
        };
        FillRect(dc, &divider, brush(EDGE));
        let above_footer = Rect {
            left: droiddock_layout::SIDEBAR.w,
            top: droiddock_layout::FOOTER_STRIP.y,
            right: client.right,
            bottom: droiddock_layout::FOOTER_STRIP.y + 1,
        };
        FillRect(dc, &above_footer, brush(EDGE));
    }
}

fn draw_line(dc: Hdc, line: &scene::Line) {
    if line.text.is_empty() {
        return;
    }
    unsafe {
        SetBkMode(dc, TRANSPARENT);
        SelectObject(dc, font(pixels(line.style), weight(line.style)));
        SetTextColor(dc, colour(ink_of(line.style)));
    }
    let mut area = win(line.rect);
    area.right = area.right.max(area.left + 1);
    draw_text(dc, &line.text, area, flags(line.style));
}

/// The colour behind a rectangle of the window: the panel in the sidebar and the footer strip, the
/// page everywhere else. A rounded button needs this to fill its corners.
fn behind(x: i32, y: i32) -> [u8; 3] {
    if x < droiddock_layout::SIDEBAR.w || y >= droiddock_layout::FOOTER_STRIP.y {
        PANEL
    } else {
        PAPER
    }
}

/// A corner radius that suits the control's height.
fn radius(height: i32) -> i32 {
    (height / 4).clamp(6, 12)
}

/// Draw one run of text.
///
/// An empty string is never handed to Windows. `Vec::new().as_ptr()` is a dangling pointer, and
/// asking GDI to draw a zero-length string at it is asking for trouble: the Store page was the
/// only page with a field, the field starts empty, and that page was the only one whose frame never
/// finished. Nothing to draw is answered here, before the call.
fn draw_text(dc: Hdc, text: &str, area: Rect, flags: u32) -> i32 {
    let shown: Vec<u16> = text.encode_utf16().collect();
    if shown.is_empty() {
        return 0;
    }
    let mut area = area;
    unsafe { DrawTextW(dc, shown.as_ptr(), shown.len() as i32, &mut area, flags) }
}

/// How wide a run of text is. `DrawText` answers with the height, so the caret cannot be placed
/// from its result.
fn text_width(dc: Hdc, text: &str) -> i32 {
    let shown: Vec<u16> = text.encode_utf16().collect();
    if shown.is_empty() {
        return 0;
    }
    let mut size = Size::default();
    unsafe { GetTextExtentPoint32W(dc, shown.as_ptr(), shown.len() as i32, &mut size) };
    size.cx
}

/// What the frame is doing right now, so a frame that never comes back can still say where it
/// stopped. A window that hangs cannot write anything itself, so a thread beside it does the
/// writing.
#[derive(Clone, Copy)]
struct Step {
    kind: &'static str,
    id: u32,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

const NO_STEP: Step = Step {
    kind: "nothing",
    id: 0,
    left: 0,
    top: 0,
    right: 0,
    bottom: 0,
};

static STEP: Mutex<Step> = Mutex::new(NO_STEP);
static IN_FRAME: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static BEAT: AtomicU64 = AtomicU64::new(0);
static STUCK_REPORTED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Frames right after a page change are written step by step, because that is the frame that has
/// gone wrong twice. A process that dies inside the frame cannot be watched from outside, so the
/// step has to reach the file before the call is made.
static LOG_STEPS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static FRAMES_TO_LOG: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(2);

fn at_step(kind: &'static str, id: u32, rect: scene::Rect) {
    if let Ok(mut held) = STEP.lock() {
        *held = Step {
            kind,
            id,
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        };
    }
    BEAT.fetch_add(1, Ordering::Relaxed);
    if LOG_STEPS.load(Ordering::Relaxed) {
        crate::trace::line(&format!(
            "  step: {kind} id={id} rect {},{} {},{}",
            rect.left, rect.top, rect.right, rect.bottom
        ));
    }
}

/// Watch the frame from outside. If one frame has been running for seconds without reaching its
/// next step, write down the step it is on, once, and keep the window as it is.
fn start_watchdog() {
    std::thread::spawn(|| {
        let mut last = 0u64;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(4));
            let beat = BEAT.load(Ordering::Relaxed);
            if IN_FRAME.load(Ordering::Relaxed) && beat == last {
                if !STUCK_REPORTED.swap(true, Ordering::Relaxed) {
                    let step = STEP.lock().map(|held| *held).unwrap_or(NO_STEP);
                    crate::trace::problem(&format!(
                        "one frame has been running for 4 seconds and has not moved: it stopped at {} (id {}) at {},{} {},{}",
                        step.kind, step.id, step.left, step.top, step.right, step.bottom
                    ));
                }
            }
            last = beat;
        }
    });
}

fn draw_button(dc: Hdc, item: &scene::Button) {
    let (body, ink, border) = match item.role {
        Role::Primary => {
            let shade = if item.pressed { [76, 116, 224] } else { ACCENT };
            (shade, ON_ACCENT, shade)
        }
        Role::Nav if item.active => (ACTIVE, INK, ACTIVE),
        Role::Nav if item.hover => (SURFACE, INK, SURFACE),
        Role::Nav => (PANEL, INK, PANEL),
        Role::Quiet if item.pressed => (PRESSED, INK, EDGE),
        Role::Quiet if item.hover => ([44, 53, 68], INK, EDGE),
        Role::Quiet => (SURFACE, INK, EDGE),
    };
    let area = win(item.rect);
    unsafe {
        FillRect(dc, &area, brush(behind(item.rect.left, item.rect.top)));
        let corner = radius(item.rect.height());
        let pen = CreatePen(0, 1, colour(border));
        let old_pen = SelectObject(dc, pen);
        let old_brush = SelectObject(dc, brush(body));
        RoundRect(
            dc,
            item.rect.left,
            item.rect.top,
            item.rect.right,
            item.rect.bottom,
            corner,
            corner,
        );
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        DeleteObject(pen);

        if item.role == Role::Nav && item.active {
            let bar = Rect {
                left: item.rect.left + 8,
                top: item.rect.top + 9,
                right: item.rect.left + 11,
                bottom: item.rect.bottom - 9,
            };
            FillRect(dc, &bar, brush(ACCENT));
        }

        SelectObject(dc, font(15, if item.role == Role::Primary { 600 } else { 400 }));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, colour(ink));
        at_step("the caption of a button", item.id, item.rect);
        draw_text(
            dc,
            &item.label,
            Rect {
                left: item.rect.left + 10,
                top: item.rect.top,
                right: item.rect.right - 10,
                bottom: item.rect.bottom,
            },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
}

const HEADER_HEIGHT: i32 = 34;
const ROW_HEIGHT: i32 = 30;

fn draw_table(dc: Hdc, item: &scene::Table) {
    let area = win(item.rect);
    unsafe {
        // A hairline border, so an empty table still reads as a table rather than as a gap.
        FillRect(dc, &area, brush(EDGE));
        let inside = Rect {
            left: area.left + 1,
            top: area.top + 1,
            right: area.right - 1,
            bottom: area.bottom - 1,
        };
        FillRect(dc, &inside, brush(PAPER));
        let header = Rect {
            left: area.left,
            top: area.top,
            right: area.right,
            bottom: area.top + HEADER_HEIGHT,
        };
        FillRect(dc, &header, brush(PANEL));
        let body = Rect {
            left: area.left + 1,
            top: header.bottom,
            right: area.right - 1,
            bottom: area.bottom - 1,
        };
        FillRect(dc, &body, brush(PAPER));

        SetBkMode(dc, TRANSPARENT);

        // The column captions.
        let mut x = area.left + 12;
        SelectObject(dc, font(12, 600));
        SetTextColor(dc, colour(MUTED));
        for (name, width) in &item.columns {
            let caption = Rect {
                left: x,
                top: area.top,
                right: x + width - 12,
                bottom: header.bottom,
            };
            draw_text(dc, name, caption, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            x += width;
        }
        let rule = Rect {
            left: area.left,
            top: header.bottom - 1,
            right: area.right,
            bottom: header.bottom,
        };
        FillRect(dc, &rule, brush(EDGE));

        // The rows that fit.
        let room = (body.bottom - body.top) / ROW_HEIGHT;
        for (offset, row) in item.rows.iter().skip(item.scroll).take(room.max(0) as usize).enumerate() {
            let index = item.scroll + offset;
            let top = body.top + offset as i32 * ROW_HEIGHT;
            let band = Rect {
                left: area.left,
                top,
                right: area.right,
                bottom: top + ROW_HEIGHT,
            };
            if item.selected == Some(index) {
                FillRect(dc, &band, brush(ACTIVE));
            }
            let mut x = area.left + 12;
            SelectObject(dc, font(14, 400));
            SetTextColor(dc, colour(INK));
            for (column, (_, width)) in item.columns.iter().enumerate() {
                let cell = row.get(column).map(String::as_str).unwrap_or("");
                let cell_area = Rect {
                    left: x,
                    top,
                    right: x + width - 12,
                    bottom: top + ROW_HEIGHT,
                };
                draw_text(dc, cell, cell_area, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                x += width;
            }
        }
    }
}

fn draw_field(dc: Hdc, item: &scene::Field) {
    let area = win(item.rect);
    at_step("the box of a field", item.id, item.rect);
    unsafe {
        FillRect(dc, &area, brush(behind(item.rect.left, item.rect.top)));
        let corner = radius(item.rect.height());
        let border = if item.focused { ACCENT } else { EDGE };
        let pen = CreatePen(0, 1, colour(border));
        let old_pen = SelectObject(dc, pen);
        let old_brush = SelectObject(dc, brush(SURFACE));
        RoundRect(
            dc,
            item.rect.left,
            item.rect.top,
            item.rect.right,
            item.rect.bottom,
            corner,
            corner,
        );
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        DeleteObject(pen);

        SelectObject(dc, font(15, 400));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, colour(INK));
        at_step("the text of a field", item.id, item.rect);
        draw_text(
            dc,
            &item.value,
            Rect {
                left: item.rect.left + 10,
                top: item.rect.top,
                right: item.rect.right - 10,
                bottom: item.rect.bottom,
            },
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        let width = text_width(dc, &item.value);
        if item.focused {
            // A caret after what has been typed. It does not blink: it says the field is the one
            // that will take the next key.
            let caret = Rect {
                left: item.rect.left + 11 + width,
                top: item.rect.top + 7,
                right: item.rect.left + 12 + width,
                bottom: item.rect.bottom - 7,
            };
            FillRect(dc, &caret, brush(INK));
        }
    }
}

/// One frame. Everything is read from one borrow of the scene, so a frame cannot show half a page.
fn paint_frame(dc: Hdc, client: Rect, held: &Scene) {
    at_step("the background", 0, scene::Rect::default());
    paint_surfaces(dc, client);
    for item in held.tables.iter().filter(|item| item.visible) {
        at_step("a table", item.id, item.rect);
        draw_table(dc, item);
    }
    for line in held.lines.iter().filter(|line| line.visible) {
        at_step("a line", line.id, line.rect);
        draw_line(dc, line);
    }
    for item in held.fields.iter().filter(|item| item.visible) {
        at_step("a field", item.id, item.rect);
        draw_field(dc, item);
    }
    for item in held.buttons.iter().filter(|item| item.visible) {
        at_step("a button", item.id, item.rect);
        draw_button(dc, item);
    }
    at_step("the end of the frame", 0, scene::Rect::default());
}

fn cursor(hwnd: Hwnd) -> (i32, i32) {
    let mut point = Point::default();
    unsafe {
        GetCursorPos(&mut point);
        ScreenToClient(hwnd, &mut point);
    }
    (point.x, point.y)
}

// ---- the window procedure ----------------------------------------------------------------------

extern "system" fn paint(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult {
    // A panic here used to be the end of the window: this is called from C, so unwinding out of it
    // aborts the process and the last frame stays on screen looking like a frozen window. Catching
    // it writes the reason to the trace and to the error log, and the window keeps going.
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| window_proc(hwnd, msg, w, l))) {
        Ok(result) => result,
        Err(payload) => {
            let what = payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_else(|| String::from("unknown panic"));
            crate::trace::line(&format!("panicked while handling message {msg:#06x}: {what}"));
            crate::trace::problem(&format!("Run APKPC caught a fault while drawing message {msg:#06x}: {what}"));
            0
        }
    }
}

fn window_proc(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult {
    let held = PREVIOUS.load(Ordering::Relaxed);
    let previous: WndProc = if held == 0 {
        unsafe { core::mem::transmute(DefWindowProcW as *const ()) }
    } else {
        unsafe { core::mem::transmute(held) }
    };
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let frame = FRAME.fetch_add(1, Ordering::Relaxed) + 1;
            let mut state = Paint::default();
            let dc = unsafe { BeginPaint(hwnd, &mut state) };
            if dc.is_null() {
                crate::trace::line(&format!("paint {frame}: the window gave no drawing surface"));
                return 0;
            }
            let mut client = Rect::default();
            unsafe { GetClientRect(hwnd, &mut client) };
            let held = scene::lock();
            let (lines, buttons, fields, tables) = held.counts();
            IN_FRAME.store(true, Ordering::Relaxed);
            STUCK_REPORTED.store(false, Ordering::Relaxed);
            let logging = FRAMES_TO_LOG.load(Ordering::Relaxed) > 0;
            if logging {
                FRAMES_TO_LOG.fetch_sub(1, Ordering::Relaxed);
            }
            LOG_STEPS.store(logging, Ordering::Relaxed);
            // Written before the drawing and after it, so a frame that stops half way says so:
            // the last line of the trace is then "drawing" with no "drawn" after it.
            crate::trace::line(&format!(
                "paint {frame} drawing: {lines} lines, {buttons} buttons, {fields} fields, {tables} tables"
            ));
            paint_frame(dc, client, &held);
            IN_FRAME.store(false, Ordering::Relaxed);
            drop(held);
            unsafe { EndPaint(hwnd, &state) };
            crate::trace::line(&format!("paint {frame} drawn"));
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = cursor(hwnd);
            let (found, moved) = {
                let mut held = scene::lock();
                let found = held.button_at(x, y).unwrap_or(0);
                let moved = held.set_hover(found);
                (found, moved)
            };
            if moved {
                crate::trace::line(&format!("hover x={x} y={y} button={found}"));
                repaint();
            }
            unsafe { CallWindowProcW(previous, hwnd, msg, w, l) }
        }
        WM_LBUTTONDOWN => {
            let (x, y) = cursor(hwnd);
            let (button, field, table) = {
                let mut scene = scene::lock();
                let button = scene.button_at(x, y);
                let field = scene.field_at(x, y);
                let table = scene.table_at(x, y);
                match button {
                    Some(id) => {
                        scene.set_pressing(id);
                        scene.focus(0);
                    }
                    None => match field {
                        Some(id) => scene.focus(id),
                        None => {
                            scene.focus(0);
                            if let Some(id) = table {
                                scene.select_row(id, y, HEADER_HEIGHT, ROW_HEIGHT);
                            }
                        }
                    },
                }
                (button, field, table)
            };
            crate::trace::line(&format!(
                "mouse down x={x} y={y} button={button:?} field={field:?} table={table:?}"
            ));
            repaint();
            0
        }
        WM_LBUTTONUP => {
            let (x, y) = cursor(hwnd);
            let (pressed, hit) = {
                let mut scene = scene::lock();
                let pressed = scene.take_pressing();
                let hit = if pressed != 0 && scene.button_at(x, y) == Some(pressed) {
                    Some(pressed)
                } else {
                    None
                };
                (pressed, hit)
            };
            crate::trace::line(&format!(
                "mouse up x={x} y={y} pressed={pressed} click={hit:?}"
            ));
            if let Some(id) = hit {
                send_click(id);
            }
            repaint();
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((w >> 16) as i16) as i32;
            let (x, y) = cursor(hwnd);
            let table = {
                let mut scene = scene::lock();
                let table = scene.table_at(x, y);
                if let Some(id) = table {
                    scene.scroll(id, if delta < 0 { 3 } else { -3 }, HEADER_HEIGHT, ROW_HEIGHT);
                }
                table
            };
            crate::trace::line(&format!("wheel x={x} y={y} table={table:?}"));
            0
        }
        WM_CHAR => {
            let character = char::from_u32(w as u32).unwrap_or('\0');
            let took = scene::lock().type_char(character);
            if took {
                crate::trace::line(&format!("typed {character:?}"));
                repaint();
                return 0;
            }
            unsafe { CallWindowProcW(previous, hwnd, msg, w, l) }
        }
        WM_KEYDOWN => {
            match w as u32 {
                0x08 => {
                    if scene::lock().backspace() {
                        crate::trace::line("backspace");
                        repaint();
                        return 0;
                    }
                }
                0x0D => {
                    let action = scene::lock().focused_action();
                    if let Some(button) = action {
                        crate::trace::line(&format!("enter pressed button {button}"));
                        send_click(button);
                        return 0;
                    }
                }
                0x1B => {
                    scene::lock().focus(0);
                    repaint();
                    return 0;
                }
                other => {
                    crate::trace::line(&format!("key {other:#04x}"));
                }
            }
            unsafe { CallWindowProcW(previous, hwnd, msg, w, l) }
        }
        WM_CTLCOLORSTATIC => {
            let dc = w as Hdc;
            unsafe {
                SetTextColor(dc, colour(INK));
                SetBkColor(dc, colour(PAPER));
                SetBkMode(dc, TRANSPARENT);
            }
            brush(PAPER) as Lresult
        }
        WM_CTLCOLOREDIT => {
            let dc = w as Hdc;
            unsafe {
                SetTextColor(dc, colour(INK));
                SetBkColor(dc, colour(SURFACE));
            }
            brush(SURFACE) as Lresult
        }
        _ => unsafe { CallWindowProcW(previous, hwnd, msg, w, l) },
    }
}
