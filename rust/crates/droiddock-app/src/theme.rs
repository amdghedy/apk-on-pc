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

#[allow(dead_code)]
pub fn set_visible(id: u32, visible: bool) {
    if let Ok(mut held) = LINES.lock() {
        if let Some(line) = held.as_mut().and_then(|lines| lines.iter_mut().find(|l| l.id == id)) {
            line.visible = visible;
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
struct DrawItem {
    ctl_type: u32,
    ctl_id: u32,
    item_id: u32,
    item_action: u32,
    item_state: u32,
    hwnd_item: Hwnd,
    hdc: Hdc,
    rc_item: Rect,
    item_data: usize,
}

#[repr(C)]
struct NotifyHead {
    hwnd_from: Hwnd,
    id_from: usize,
    code: u32,
}

#[repr(C)]
struct ListDraw {
    head: NotifyHead,
    draw_stage: u32,
    item_spec: usize,
    rc: Rect,
    item_lparam: isize,
    clr_text: u32,
    clr_text_bk: u32,
    sub_item: i32,
    item_type: u32,
    clr_face: u32,
    icon_effect: i32,
    icon_phase: i32,
    part_id: i32,
    state_id: i32,
    rc_text: Rect,
    align: u32,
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
const WM_DRAWITEM: u32 = 0x002B;
const WM_CTLCOLOREDIT: u32 = 0x0133;
const WM_CTLCOLORSTATIC: u32 = 0x0138;
const WM_NOTIFY: u32 = 0x004E;
const BM_GETSTATE: u32 = 0x00F2;
const NM_CUSTOMDRAW: u32 = 0xFFFF_FFF4;
const CDDS_PREPAINT: u32 = 0x0000_0001;
const CDDS_ITEMPREPAINT: u32 = 0x0001_0001;
const CDRF_DODEFAULT: isize = 0;
const CDRF_NEWFONT: isize = 0x0000_0002;
const CDRF_NOTIFYITEMDRAW: isize = 0x0000_0020;
const BST_PUSHED: isize = 0x0004;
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
    fn GetWindowTextLengthW(hwnd: Hwnd) -> i32;
    fn GetWindowTextW(hwnd: Hwnd, buffer: *mut u16, max: i32) -> i32;
    fn SendMessageW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult;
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

static TOP: AtomicUsize = AtomicUsize::new(0);
static PREVIOUS: AtomicIsize = AtomicIsize::new(0);
static ROLES: Mutex<Option<Vec<(usize, Role)>>> = Mutex::new(None);

/// Say what a button is for. Anything not registered is an ordinary button.
pub fn set_role(handle: &nwg::ControlHandle, role: Role) {
    let Some(raw) = handle.hwnd() else { return };
    if let Ok(mut held) = ROLES.lock() {
        let list = held.get_or_insert_with(Vec::new);
        list.retain(|(h, _)| *h != raw as usize);
        list.push((raw as usize, role));
    }
}

fn role_of(hwnd: usize) -> Role {
    ROLES
        .lock()
        .ok()
        .and_then(|held| {
            held.as_ref().and_then(|list| list.iter().find(|(h, _)| *h == hwnd).map(|(_, r)| *r))
        })
        .unwrap_or(Role::Quiet)
}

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

fn paint_button(item: &DrawItem) {
    let pressed = item.item_state & 0x0001 != 0
        || unsafe { SendMessageW(item.hwnd_item, BM_GETSTATE, 0, 0) } & BST_PUSHED != 0;
    let text = unsafe {
        let length = GetWindowTextLengthW(item.hwnd_item);
        if length <= 0 {
            String::new()
        } else {
            let mut buffer = vec![0u16; length as usize + 1];
            let read = GetWindowTextW(item.hwnd_item, buffer.as_mut_ptr(), length + 1);
            if read <= 0 {
                String::new()
            } else {
                String::from_utf16_lossy(&buffer[..read as usize])
            }
        }
    };

    let role = role_of(item.hwnd_item as usize);
    let active = text.starts_with("> ");
    let (body, ink, border) = match role {
        Role::Primary => {
            let shade = if pressed { [76, 116, 224] } else { ACCENT };
            (shade, ON_ACCENT, shade)
        }
        Role::Nav if active => (ACTIVE, INK, ACTIVE),
        Role::Nav => (PANEL, INK, PANEL),
        Role::Quiet => {
            if pressed {
                (PRESSED, INK, EDGE)
            } else {
                (SURFACE, INK, EDGE)
            }
        }
    };

    unsafe {
        let dc = item.hdc;
        // The corner outside the rounded shape has to be the colour behind the button.
        FillRect(dc, &item.rc_item, brush(behind(item.rc_item.left, item.rc_item.top)));
        let corner = radius(item.rc_item.bottom - item.rc_item.top);
        let pen = CreatePen(0, 1, colour(border));
        let old_pen = SelectObject(dc, pen);
        let old_brush = SelectObject(dc, brush(body));
        RoundRect(
            dc,
            item.rc_item.left,
            item.rc_item.top,
            item.rc_item.right,
            item.rc_item.bottom,
            corner,
            corner,
        );
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        DeleteObject(pen);

        if role == Role::Nav && active {
            let bar = Rect {
                left: item.rc_item.left + 8,
                top: item.rc_item.top + 9,
                right: item.rc_item.left + 11,
                bottom: item.rc_item.bottom - 9,
            };
            FillRect(dc, &bar, brush(ACCENT));
        }

        SelectObject(dc, font(15, if role == Role::Primary { 600 } else { 400 }));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, colour(ink));
        let label = text.strip_prefix("> ").unwrap_or(&text);
        let shown: Vec<u16> = label.encode_utf16().collect();
        let mut area = Rect {
            left: item.rc_item.left + 10,
            top: item.rc_item.top,
            right: item.rc_item.right - 10,
            bottom: item.rc_item.bottom,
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
                paint_lines(dc);
                unsafe { EndPaint(hwnd, &state) };
            }
            0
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
        WM_DRAWITEM => {
            let item = l as *const DrawItem;
            if item.is_null() {
                return 0;
            }
            let item = unsafe { &*item };
            if item.ctl_type != 1 {
                return unsafe { CallWindowProcW(previous, hwnd, msg, w, l) };
            }
            paint_button(item);
            1
        }
        WM_NOTIFY => {
            let head = l as *const NotifyHead;
            if !head.is_null() && unsafe { (*head).code } == NM_CUSTOMDRAW {
                let draw = l as *mut ListDraw;
                let draw = unsafe { &mut *draw };
                if draw.draw_stage == CDDS_PREPAINT {
                    return CDRF_NOTIFYITEMDRAW;
                }
                if draw.draw_stage == CDDS_ITEMPREPAINT {
                    draw.clr_text = colour(INK);
                    draw.clr_text_bk = colour(PAPER);
                    return CDRF_NEWFONT;
                }
                return CDRF_DODEFAULT;
            }
            unsafe { CallWindowProcW(previous, hwnd, msg, w, l) }
        }
        _ => unsafe { CallWindowProcW(previous, hwnd, msg, w, l) },
    }
}

/// The flags a button needs to be drawn here: owner-draw, visible, reachable with Tab.
pub fn owner_drawn() -> nwg::ButtonFlags {
    const BS_OWNERDRAW: u32 = 0x0000_000B;
    const WS_TABSTOP: u32 = 0x0001_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    // The flags type only knows the styles the library itself uses, so the owner-draw bit has to be
    // kept rather than masked away.
    unsafe { nwg::ButtonFlags::from_bits_unchecked(BS_OWNERDRAW | WS_TABSTOP | WS_VISIBLE) }
}
