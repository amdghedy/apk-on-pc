//! The window's own painting: the dark palette, the text, and the buttons.
//!
//! Stock Win32 labels cannot be relied on for this. A label paints its own rectangle in the system
//! colour, and asking it for a background leaves white strips where the text is shorter than the
//! box. So the text is drawn here, on the window itself, in one place where the colour, the size and
//! the position are decided together. Buttons stay real buttons, because they must keep their
//! keyboard behaviour, and are drawn owner-draw through `WM_DRAWITEM`.
//!
//! The only controls left in the window are the two list views, the settings fields and the
//! buttons: everything with behaviour that would be a mistake to reimplement.

use native_windows_gui as nwg;
use std::sync::atomic::{AtomicIsize, AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;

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

/// A piece of text, and how it should look.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// A page title.
    Title,
    /// Ordinary text.
    Body,
    /// A quiet line: the note under a title, a footer fact.
    Quiet,
    /// A quiet line that wraps, for the About page.
    Paragraph,
    /// The brand in the sidebar.
    Brand,
}

impl Style {
    fn pixels(self) -> i32 {
        match self {
            Style::Title => 26,
            Style::Brand => 22,
            Style::Body => 15,
            Style::Quiet => 13,
            Style::Paragraph => 15,
        }
    }

    fn weight(self) -> i32 {
        match self {
            Style::Title | Style::Brand => 700,
            Style::Body | Style::Paragraph => 400,
            Style::Quiet => 500,
        }
    }

    fn colour(self) -> [u8; 3] {
        match self {
            Style::Title | Style::Brand | Style::Body | Style::Paragraph => INK,
            Style::Quiet => MUTED,
        }
    }

    fn flags(self) -> u32 {
        match self {
            Style::Paragraph => DT_WORDBREAK | DT_LEFT | DT_TOP,
            _ => DT_LEFT | DT_TOP | DT_SINGLELINE,
        }
    }
}

/// One line of text the window draws.
struct Line {
    id: u32,
    page: u8,
    rect: Rect,
    text: String,
    style: Style,
    visible: bool,
}

/// One button the window draws. It has no window of its own: the window's own mouse messages decide
/// when it is hovered, pressed and clicked, which is the only way to be sure of the drawing.
struct ButtonItem {
    id: u32,
    #[allow(dead_code)]
    page: u8,
    rect: Rect,
    label: String,
    role: Role,
    active: bool,
    visible: bool,
    hover: bool,
    pressed: bool,
}

/// One text field the window draws. Windows paints an edit control in the system colours whatever
/// the app asks for, so the field, its caret and its typing are all handled here. What a person gets
/// is what a field needs: click to focus, type, backspace, and Enter to run the page's action.
struct FieldItem {
    id: u32,
    #[allow(dead_code)]
    page: u8,
    rect: Rect,
    value: String,
    numeric: bool,
    focused: bool,
    visible: bool,
    /// The button Enter should press while this field has focus, if any.
    action: Option<u32>,
}

/// One table the window draws: a header, rows, a selection and a scroll offset.
struct TableItem {
    id: u32,
    #[allow(dead_code)]
    page: u8,
    rect: Rect,
    columns: Vec<(String, i32)>,
    rows: Vec<Vec<String>>,
    selected: Option<usize>,
    scroll: usize,
    visible: bool,
}

static BUTTONS: Mutex<Option<Vec<ButtonItem>>> = Mutex::new(None);
static FIELDS: Mutex<Option<Vec<FieldItem>>> = Mutex::new(None);
static TABLES: Mutex<Option<Vec<TableItem>>> = Mutex::new(None);
static CLICKS: Mutex<Option<Vec<u32>>> = Mutex::new(None);
static HOVER: AtomicU32 = AtomicU32::new(0);
static PRESSING: AtomicU32 = AtomicU32::new(0);

/// The page a line belongs to. `EVERY` means it is always shown.
pub const EVERY: u8 = 255;

static LINES: Mutex<Option<Vec<Line>>> = Mutex::new(None);
static NEXT_ID: AtomicU32 = AtomicU32::new(1);

/// Put a line of text on the window. The returned id is how it is changed later.
pub fn text(page: u8, rect: (i32, i32, i32, i32), body: &str, style: Style) -> u32 {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let line = Line {
        id,
        page,
        rect: Rect {
            left: rect.0,
            top: rect.1,
            right: rect.0 + rect.2,
            bottom: rect.1 + rect.3,
        },
        text: body.to_string(),
        style,
        visible: page == EVERY,
    };
    if let Ok(mut held) = LINES.lock() {
        held.get_or_insert_with(Vec::new).push(line);
    }
    id
}

pub fn set_text(id: u32, body: &str) {
    if let Ok(mut held) = LINES.lock() {
        if let Some(line) = held.as_mut().and_then(|lines| lines.iter_mut().find(|l| l.id == id)) {
            line.text = body.to_string();
        }
    }
    repaint();
}

/// Show or hide anything the window draws: a line, a button or a table.
pub fn set_visible(id: u32, visible: bool) {
    let mut found = false;
    if let Ok(mut held) = LINES.lock() {
        if let Some(line) = held.as_mut().and_then(|list| list.iter_mut().find(|l| l.id == id)) {
            line.visible = visible;
            found = true;
        }
    }
    if !found {
        if let Ok(mut held) = BUTTONS.lock() {
            if let Some(item) = held.as_mut().and_then(|list| list.iter_mut().find(|b| b.id == id)) {
                item.visible = visible;
                found = true;
            }
        }
    }
    if !found {
        if let Ok(mut held) = TABLES.lock() {
            if let Some(item) = held.as_mut().and_then(|list| list.iter_mut().find(|t| t.id == id)) {
                item.visible = visible;
                found = true;
            }
        }
    }
    if !found {
        if let Ok(mut held) = FIELDS.lock() {
            if let Some(item) = held.as_mut().and_then(|list| list.iter_mut().find(|f| f.id == id)) {
                item.visible = visible;
            }
        }
    }
    repaint();
}

/// Show one page's text and hide the rest.
pub fn show_page(page: u8) {
    if let Ok(mut held) = LINES.lock() {
        if let Some(lines) = held.as_mut() {
            for line in lines.iter_mut() {
                line.visible = line.page == page || line.page == EVERY;
            }
        }
    }
    repaint();
}

/// Put a button on the window. The returned id is how it is changed and how a click is reported.
pub fn button(page: u8, rect: (i32, i32, i32, i32), label: &str, role: Role) -> u32 {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let item = ButtonItem {
        id,
        page,
        rect: Rect {
            left: rect.0,
            top: rect.1,
            right: rect.0 + rect.2,
            bottom: rect.1 + rect.3,
        },
        label: label.to_string(),
        role,
        active: false,
        visible: page == EVERY,
        hover: false,
        pressed: false,
    };
    if let Ok(mut held) = BUTTONS.lock() {
        held.get_or_insert_with(Vec::new).push(item);
    }
    id
}

pub fn set_label(id: u32, label: &str) {
    if let Ok(mut held) = BUTTONS.lock() {
        if let Some(item) = held.as_mut().and_then(|list| list.iter_mut().find(|b| b.id == id)) {
            item.label = label.to_string();
        }
    }
    repaint();
}

pub fn set_active(id: u32, active: bool) {
    if let Ok(mut held) = BUTTONS.lock() {
        if let Some(item) = held.as_mut().and_then(|list| list.iter_mut().find(|b| b.id == id)) {
            item.active = active;
        }
    }
    repaint();
}

/// Put a text field on the window.
pub fn field(
    page: u8,
    rect: (i32, i32, i32, i32),
    value: &str,
    numeric: bool,
    action: Option<u32>,
) -> u32 {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let item = FieldItem {
        id,
        page,
        rect: Rect {
            left: rect.0,
            top: rect.1,
            right: rect.0 + rect.2,
            bottom: rect.1 + rect.3,
        },
        value: value.to_string(),
        numeric,
        focused: false,
        visible: page == EVERY,
        action,
    };
    if let Ok(mut held) = FIELDS.lock() {
        held.get_or_insert_with(Vec::new).push(item);
    }
    id
}

pub fn field_value(id: u32) -> String {
    FIELDS
        .lock()
        .ok()
        .and_then(|held| {
            held.as_ref().and_then(|list| list.iter().find(|f| f.id == id).map(|f| f.value.clone()))
        })
        .unwrap_or_default()
}

pub fn set_field_value(id: u32, value: &str) {
    if let Ok(mut held) = FIELDS.lock() {
        if let Some(item) = held.as_mut().and_then(|list| list.iter_mut().find(|f| f.id == id)) {
            item.value = value.to_string();
        }
    }
    repaint();
}

/// Put a table on the window. Columns are a caption and a width.
pub fn table(page: u8, rect: (i32, i32, i32, i32), columns: &[(&str, i32)]) -> u32 {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let item = TableItem {
        id,
        page,
        rect: Rect {
            left: rect.0,
            top: rect.1,
            right: rect.0 + rect.2,
            bottom: rect.1 + rect.3,
        },
        columns: columns.iter().map(|(name, width)| (name.to_string(), *width)).collect(),
        rows: Vec::new(),
        selected: None,
        scroll: 0,
        visible: page == EVERY,
    };
    if let Ok(mut held) = TABLES.lock() {
        held.get_or_insert_with(Vec::new).push(item);
    }
    id
}

pub fn set_rows(id: u32, rows: Vec<Vec<String>>) {
    if let Ok(mut held) = TABLES.lock() {
        if let Some(item) = held.as_mut().and_then(|list| list.iter_mut().find(|t| t.id == id)) {
            item.rows = rows;
            item.selected = None;
            item.scroll = 0;
        }
    }
    repaint();
}

pub fn selected(id: u32) -> Option<usize> {
    TABLES.lock().ok().and_then(|held| {
        held.as_ref()
            .and_then(|list| list.iter().find(|t| t.id == id).and_then(|t| t.selected))
    })
}

/// A click on a drawn button, once.
pub fn take_click() -> Option<u32> {
    CLICKS.lock().ok().and_then(|mut held| held.as_mut().and_then(|list| list.pop()))
}

/// What a button is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// An ordinary button.
    Quiet,
    /// The one primary action on the page.
    Primary,
    /// A page in the sidebar.
    Nav,
}

type Hwnd = *mut core::ffi::c_void;
type Hdc = *mut core::ffi::c_void;
type Hbrush = *mut core::ffi::c_void;
type Hpen = *mut core::ffi::c_void;
type Hfont = *mut core::ffi::c_void;
type Lresult = isize;
type WndProc = extern "system" fn(Hwnd, u32, usize, isize) -> Lresult;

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
fn font(pixels: i32, weight: i32) -> Hfont {
    static SLOTS: Mutex<Option<Vec<((i32, i32), usize)>>> = Mutex::new(None);
    let key = (pixels, weight);
    if let Ok(mut held) = SLOTS.lock() {
        let list = held.get_or_insert_with(Vec::new);
        if let Some((_, found)) = list.iter().find(|(k, _)| *k == key) {
            return *found as Hfont;
        }
        let face: Vec<u16> = "Segoe UI".encode_utf16().chain(std::iter::once(0)).collect();
        let made = unsafe {
            CreateFontW(
                -pixels, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY, 0,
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

/// Put the painting on a window. Call once, after the controls exist.
pub fn apply(window: &nwg::Window) {
    let Some(raw) = window.handle.hwnd() else { return };
    let hwnd = raw as Hwnd;
    TOP.store(hwnd as usize, Ordering::Relaxed);
    let entry = paint as *const ();
    let previous = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, entry as usize as isize) };
    PREVIOUS.store(previous, Ordering::Relaxed);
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

fn paint_lines(dc: Hdc) {
    let Ok(held) = LINES.lock() else { return };
    let Some(lines) = held.as_ref() else { return };
    unsafe {
        SetBkMode(dc, TRANSPARENT);
        for line in lines.iter().filter(|line| line.visible) {
            if line.text.is_empty() {
                continue;
            }
            SelectObject(dc, font(line.style.pixels(), line.style.weight()));
            SetTextColor(dc, colour(line.style.colour()));
            let shown: Vec<u16> = line.text.encode_utf16().collect();
            let mut area = line.rect;
            area.right = area.right.max(area.left + 1);
            DrawTextW(dc, shown.as_ptr(), shown.len() as i32, &mut area, line.style.flags());
        }
    }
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

fn draw_button(dc: Hdc, item: &ButtonItem) {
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
    unsafe {
        FillRect(dc, &item.rect, brush(behind(item.rect.left, item.rect.top)));
        let corner = radius(item.rect.bottom - item.rect.top);
        let pen = CreatePen(0, 1, colour(border));
        let old_pen = SelectObject(dc, pen);
        let old_brush = SelectObject(dc, brush(body));
        RoundRect(dc, item.rect.left, item.rect.top, item.rect.right, item.rect.bottom, corner, corner);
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
        let shown: Vec<u16> = item.label.encode_utf16().collect();
        let mut area = Rect {
            left: item.rect.left + 10,
            top: item.rect.top,
            right: item.rect.right - 10,
            bottom: item.rect.bottom,
        };
        DrawTextW(
            dc,
            shown.as_ptr(),
            shown.len() as i32,
            &mut area,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
}

const HEADER_HEIGHT: i32 = 34;
const ROW_HEIGHT: i32 = 30;

fn draw_table(dc: Hdc, item: &TableItem) {
    unsafe {
        // A hairline border, so an empty table still reads as a table rather than as a gap.
        FillRect(dc, &item.rect, brush(EDGE));
        let inside = Rect {
            left: item.rect.left + 1,
            top: item.rect.top + 1,
            right: item.rect.right - 1,
            bottom: item.rect.bottom - 1,
        };
        FillRect(dc, &inside, brush(PAPER));
        let header = Rect {
            left: item.rect.left,
            top: item.rect.top,
            right: item.rect.right,
            bottom: item.rect.top + HEADER_HEIGHT,
        };
        FillRect(dc, &header, brush(PANEL));
        let body = Rect {
            left: item.rect.left + 1,
            top: header.bottom,
            right: item.rect.right - 1,
            bottom: item.rect.bottom - 1,
        };
        FillRect(dc, &body, brush(PAPER));

        SetBkMode(dc, TRANSPARENT);

        // The column captions.
        let mut x = item.rect.left + 12;
        SelectObject(dc, font(12, 600));
        SetTextColor(dc, colour(MUTED));
        for (name, width) in &item.columns {
            let shown: Vec<u16> = name.encode_utf16().collect();
            let mut area = Rect {
                left: x,
                top: item.rect.top,
                right: x + width - 12,
                bottom: header.bottom,
            };
            DrawTextW(dc, shown.as_ptr(), shown.len() as i32, &mut area, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            x += width;
        }
        let rule = Rect {
            left: item.rect.left,
            top: header.bottom - 1,
            right: item.rect.right,
            bottom: header.bottom,
        };
        FillRect(dc, &rule, brush(EDGE));

        // The rows that fit.
        let room = (body.bottom - body.top) / ROW_HEIGHT;
        for (offset, row) in item.rows.iter().skip(item.scroll).take(room.max(0) as usize).enumerate() {
            let index = item.scroll + offset;
            let top = body.top + offset as i32 * ROW_HEIGHT;
            let band = Rect { left: item.rect.left, top, right: item.rect.right, bottom: top + ROW_HEIGHT };
            if item.selected == Some(index) {
                FillRect(dc, &band, brush(ACTIVE));
            }
            let mut x = item.rect.left + 12;
            SelectObject(dc, font(14, 400));
            SetTextColor(dc, colour(INK));
            for (column, (_, width)) in item.columns.iter().enumerate() {
                let cell = row.get(column).map(String::as_str).unwrap_or("");
                let shown: Vec<u16> = cell.encode_utf16().collect();
                let mut area = Rect { left: x, top, right: x + width - 12, bottom: top + ROW_HEIGHT };
                DrawTextW(dc, shown.as_ptr(), shown.len() as i32, &mut area, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
                x += width;
            }
        }
    }
}

fn draw_field(dc: Hdc, item: &FieldItem) {
    unsafe {
        FillRect(dc, &item.rect, brush(behind(item.rect.left, item.rect.top)));
        let corner = radius(item.rect.bottom - item.rect.top);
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
        let shown: Vec<u16> = item.value.encode_utf16().collect();
        let mut area = Rect {
            left: item.rect.left + 10,
            top: item.rect.top,
            right: item.rect.right - 10,
            bottom: item.rect.bottom,
        };
        let width = DrawTextW(
            dc,
            shown.as_ptr(),
            shown.len() as i32,
            &mut area,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE,
        );
        if item.focused {
            // A caret at the end of what has been typed. It does not blink: it says the field is the
            // one that will take the next key.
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

fn paint_fields(dc: Hdc) {
    let Ok(held) = FIELDS.lock() else { return };
    let Some(items) = held.as_ref() else { return };
    for item in items.iter().filter(|item| item.visible) {
        draw_field(dc, item);
    }
}

fn paint_buttons(dc: Hdc) {
    let Ok(held) = BUTTONS.lock() else { return };
    let Some(items) = held.as_ref() else { return };
    for item in items.iter().filter(|item| item.visible) {
        draw_button(dc, item);
    }
}

fn paint_tables(dc: Hdc) {
    let Ok(held) = TABLES.lock() else { return };
    let Some(items) = held.as_ref() else { return };
    for item in items.iter().filter(|item| item.visible) {
        draw_table(dc, item);
    }
}

fn cursor(hwnd: Hwnd) -> (i32, i32) {
    let mut point = Point::default();
    unsafe {
        GetCursorPos(&mut point);
        ScreenToClient(hwnd, &mut point);
    }
    (point.x, point.y)
}

fn button_at(x: i32, y: i32) -> Option<u32> {
    let held = BUTTONS.lock().ok()?;
    let items = held.as_ref()?;
    items
        .iter()
        .filter(|item| item.visible)
        .find(|item| x >= item.rect.left && x < item.rect.right && y >= item.rect.top && y < item.rect.bottom)
        .map(|item| item.id)
}

fn field_at(x: i32, y: i32) -> Option<u32> {
    let held = FIELDS.lock().ok()?;
    let items = held.as_ref()?;
    items
        .iter()
        .filter(|item| item.visible)
        .find(|item| x >= item.rect.left && x < item.rect.right && y >= item.rect.top && y < item.rect.bottom)
        .map(|item| item.id)
}

fn focus_field(id: u32) {
    if let Ok(mut held) = FIELDS.lock() {
        if let Some(items) = held.as_mut() {
            for item in items.iter_mut() {
                item.focused = item.id == id && id != 0;
            }
        }
    }
    repaint();
}


fn type_into_focused(character: char) -> bool {
    let mut took = false;
    if let Ok(mut held) = FIELDS.lock() {
        if let Some(item) = held.as_mut().and_then(|list| list.iter_mut().find(|f| f.focused)) {
            let allowed = if item.numeric { character.is_ascii_digit() } else { !character.is_control() };
            if allowed && item.value.chars().count() < 120 {
                item.value.push(character);
                took = true;
            }
        }
    }
    if took {
        repaint();
    }
    took
}

fn backspace_focused() -> bool {
    let mut took = false;
    if let Ok(mut held) = FIELDS.lock() {
        if let Some(item) = held.as_mut().and_then(|list| list.iter_mut().find(|f| f.focused)) {
            if item.value.pop().is_some() {
                took = true;
            }
        }
    }
    if took {
        repaint();
    }
    took
}

fn table_at(x: i32, y: i32) -> Option<u32> {
    let held = TABLES.lock().ok()?;
    let items = held.as_ref()?;
    items
        .iter()
        .filter(|item| item.visible)
        .find(|item| x >= item.rect.left && x < item.rect.right && y >= item.rect.top && y < item.rect.bottom)
        .map(|item| item.id)
}

fn set_button_state(id: u32, hover: Option<bool>, pressed: Option<bool>) {
    if let Ok(mut held) = BUTTONS.lock() {
        if let Some(item) = held.as_mut().and_then(|list| list.iter_mut().find(|b| b.id == id)) {
            if let Some(value) = hover {
                item.hover = value;
            }
            if let Some(value) = pressed {
                item.pressed = value;
            }
        }
    }
}

extern "system" fn paint(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult {
    let held = PREVIOUS.load(Ordering::Relaxed);
    let previous: WndProc = if held == 0 {
        unsafe { core::mem::transmute(DefWindowProcW as *const ()) }
    } else {
        unsafe { core::mem::transmute(held) }
    };
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut state = Paint::default();
            let dc = unsafe { BeginPaint(hwnd, &mut state) };
            if !dc.is_null() {
                let mut client = Rect::default();
                unsafe { GetClientRect(hwnd, &mut client) };
                paint_surfaces(dc, client);
                paint_tables(dc);
                paint_lines(dc);
                paint_fields(dc);
                paint_buttons(dc);
                unsafe { EndPaint(hwnd, &state) };
            }
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = cursor(hwnd);
            let found = button_at(x, y).unwrap_or(0);
            if HOVER.swap(found, Ordering::Relaxed) != found {
                if let Some(previous_id) = Some(HOVER.load(Ordering::Relaxed)).filter(|id| *id != 0) {
                    let _ = previous_id;
                }
                repaint();
            }
            // Hover is a per-button flag, so set it on every button, not only the one under the
            // cursor: a stale highlight on a button the cursor has left looks broken.
            if let Ok(mut held) = BUTTONS.lock() {
                if let Some(items) = held.as_mut() {
                    for item in items.iter_mut() {
                        item.hover = item.id == found;
                    }
                }
            }
            unsafe { CallWindowProcW(previous, hwnd, msg, w, l) }
        }
        WM_LBUTTONDOWN => {
            let (x, y) = cursor(hwnd);
            let found = button_at(x, y).unwrap_or(0);
            PRESSING.store(found, Ordering::Relaxed);
            if found != 0 {
                set_button_state(found, None, Some(true));
                focus_field(0);
                repaint();
            } else if let Some(field) = field_at(x, y) {
                focus_field(field);
            } else if let Some(table) = table_at(x, y) {
                focus_field(0);
                select_row(table, x, y);
            } else {
                focus_field(0);
            }
            0
        }
        WM_LBUTTONUP => {
            let (x, y) = cursor(hwnd);
            let pressed = PRESSING.swap(0, Ordering::Relaxed);
            if pressed != 0 {
                set_button_state(pressed, None, Some(false));
                if button_at(x, y) == Some(pressed) {
                    if let Ok(mut held) = CLICKS.lock() {
                        held.get_or_insert_with(Vec::new).push(pressed);
                    }
                    if let Some(sink) = SINK.lock().ok().and_then(|held| held.clone()) {
                        sink.notice();
                    }
                }
                repaint();
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((w >> 16) as i16) as i32;
            let (x, y) = cursor(hwnd);
            if let Some(id) = table_at(x, y) {
                scroll_table(id, if delta < 0 { 3 } else { -3 });
            }
            0
        }
        WM_CHAR => {
            let character = char::from_u32(w as u32).unwrap_or('\0');
            if type_into_focused(character) {
                return 0;
            }
            unsafe { CallWindowProcW(previous, hwnd, msg, w, l) }
        }
        WM_KEYDOWN => {
            match w as u32 {
                0x08 => {
                    if backspace_focused() {
                        return 0;
                    }
                }
                0x0D => {
                    let action = FIELDS.lock().ok().and_then(|held| {
                        held.as_ref()
                            .and_then(|list| list.iter().find(|f| f.focused).and_then(|f| f.action))
                    });
                    if let Some(button) = action {
                        if let Ok(mut held) = CLICKS.lock() {
                            held.get_or_insert_with(Vec::new).push(button);
                        }
                        if let Some(sink) = SINK.lock().ok().and_then(|held| held.clone()) {
                            sink.notice();
                        }
                        return 0;
                    }
                }
                0x1B => {
                    focus_field(0);
                    return 0;
                }
                _ => {}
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

fn select_row(id: u32, _x: i32, y: i32) {
    if let Ok(mut held) = TABLES.lock() {
        if let Some(item) = held.as_mut().and_then(|list| list.iter_mut().find(|t| t.id == id)) {
            let top = item.rect.top + HEADER_HEIGHT;
            if y < top {
                return;
            }
            let index = item.scroll + ((y - top) / ROW_HEIGHT) as usize;
            if index < item.rows.len() {
                item.selected = Some(index);
            }
        }
    }
    repaint();
}

fn scroll_table(id: u32, by: i32) {
    if let Ok(mut held) = TABLES.lock() {
        if let Some(item) = held.as_mut().and_then(|list| list.iter_mut().find(|t| t.id == id)) {
            let room = ((item.rect.bottom - item.rect.top - HEADER_HEIGHT) / ROW_HEIGHT).max(1) as usize;
            let most = item.rows.len().saturating_sub(room);
            let next = (item.scroll as i32 + by).clamp(0, most as i32);
            item.scroll = next as usize;
        }
    }
    repaint();
}
