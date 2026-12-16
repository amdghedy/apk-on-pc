//! The dark palette from the drawing, put onto stock Win32 controls.
//!
//! Stock controls insist on the system colours, and a label taller than its text leaves a white
//! strip behind. So this does it the way Win32 allows without replacing any control: the window
//! procedure is wrapped for the page, the text colour and the list rows, and each child is given a
//! small procedure of its own that paints its background in the palette's colour and then lets the
//! control draw itself exactly as before. Buttons are painted here so they can be rounded and take
//! the accent. Behaviour does not change: the same clicks arrive, the same keys are typed, and every
//! control keeps its own font.

use native_windows_gui as nwg;
use std::collections::HashMap;
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};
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

/// The colour a control sits on, from where it is: the sidebar and the footer strip are the darker
/// panel, everything else is the page.
pub fn behind(x: i32, y: i32) -> [u8; 3] {
    if x < droiddock_layout::SIDEBAR.w || y >= droiddock_layout::FOOTER_STRIP.y {
        PANEL
    } else {
        PAPER
    }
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

const WM_PAINT: u32 = 0x000F;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_NCPAINT: u32 = 0x0085;
const WM_CTLCOLOREDIT: u32 = 0x0133;
const WM_CTLCOLORSTATIC: u32 = 0x0138;
const WM_GETFONT: u32 = 0x0031;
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
const DT_CENTER: u32 = 0x0001;
const DT_VCENTER: u32 = 0x0004;
const DT_SINGLELINE: u32 = 0x0020;
const DT_END_ELLIPSIS: u32 = 0x8000;
const TRANSPARENT: i32 = 1;
const DEFAULT_GUI_FONT: i32 = 17;

#[link(name = "user32")]
extern "system" {
    fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
    fn CallWindowProcW(previous: WndProc, hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult;
    fn DefWindowProcW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult;
    fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
    fn GetWindowRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
    fn ScreenToClient(hwnd: Hwnd, point: *mut Point) -> i32;
    fn GetWindowTextLengthW(hwnd: Hwnd) -> i32;
    fn GetWindowTextW(hwnd: Hwnd, buffer: *mut u16, max: i32) -> i32;
    fn GetClassNameW(hwnd: Hwnd, buffer: *mut u16, max: i32) -> i32;
    fn SendMessageW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult;
    fn DrawTextW(dc: Hdc, text: *const u16, len: i32, rect: *mut Rect, flags: u32) -> i32;
    fn InvalidateRect(hwnd: Hwnd, rect: *const Rect, erase: i32) -> i32;
    fn GetDC(hwnd: Hwnd) -> Hdc;
    fn ReleaseDC(hwnd: Hwnd, dc: Hdc) -> i32;
    fn EnumChildWindows(
        parent: Hwnd,
        callback: Option<extern "system" fn(Hwnd, isize) -> i32>,
        data: isize,
    ) -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(color: u32) -> Hbrush;
    fn CreatePen(style: i32, width: i32, color: u32) -> Hpen;
    fn SetTextColor(dc: Hdc, color: u32) -> u32;
    fn SetBkColor(dc: Hdc, color: u32) -> u32;
    fn SetBkMode(dc: Hdc, mode: i32) -> i32;
    fn FillRect(dc: Hdc, rect: *const Rect, brush: Hbrush) -> i32;
    fn RoundRect(dc: Hdc, left: i32, top: i32, right: i32, bottom: i32, w: i32, h: i32) -> i32;
    fn SelectObject(dc: Hdc, object: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    fn GetStockObject(index: i32) -> *mut core::ffi::c_void;
    fn DeleteObject(object: *mut core::ffi::c_void) -> i32;
}

fn colour(rgb: [u8; 3]) -> u32 {
    (rgb[0] as u32) | ((rgb[1] as u32) << 8) | ((rgb[2] as u32) << 16)
}

/// One brush per colour, made once and kept for the life of the window.
fn brush(rgb: [u8; 3]) -> Hbrush {
    static SLOTS: Mutex<Option<HashMap<u32, usize>>> = Mutex::new(None);
    let key = colour(rgb);
    if let Ok(mut held) = SLOTS.lock() {
        let map = held.get_or_insert_with(HashMap::new);
        if let Some(found) = map.get(&key) {
            return *found as Hbrush;
        }
        let made = unsafe { CreateSolidBrush(key) };
        map.insert(key, made as usize);
        return made;
    }
    unsafe { CreateSolidBrush(key) }
}

/// A corner radius that suits the control's height: half the height, capped, so a tall button is
/// a rounded rectangle rather than a lozenge.
fn radius(height: i32) -> i32 {
    (height / 4).clamp(6, 12)
}

/// What a control is for, which decides its colour: ordinary text, quiet text, or the one primary
/// action on the page.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Ink,
    Muted,
    Primary,
}

static ROLES: Mutex<Option<HashMap<usize, Role>>> = Mutex::new(None);

/// Say what a control is for. Anything not registered is ordinary text.
pub fn set_role(handle: &nwg::ControlHandle, role: Role) {
    let Some(raw) = handle.hwnd() else { return };
    if let Ok(mut held) = ROLES.lock() {
        held.get_or_insert_with(HashMap::new).insert(raw as usize, role);
    }
}

fn role_of(hwnd: usize) -> Role {
    ROLES
        .lock()
        .ok()
        .and_then(|held| held.as_ref().and_then(|map| map.get(&hwnd).copied()))
        .unwrap_or(Role::Ink)
}

static TOP: AtomicUsize = AtomicUsize::new(0);
static TOP_PREVIOUS: AtomicIsize = AtomicIsize::new(0);
static CHILDREN: Mutex<Option<HashMap<usize, isize>>> = Mutex::new(None);

fn remember(child: Hwnd, previous: isize) {
    if let Ok(mut held) = CHILDREN.lock() {
        held.get_or_insert_with(HashMap::new).insert(child as usize, previous);
    }
}

fn previous_of(child: Hwnd) -> WndProc {
    let held = CHILDREN
        .lock()
        .ok()
        .and_then(|map| map.as_ref().and_then(|map| map.get(&(child as usize)).copied()))
        .unwrap_or(0);
    if held == 0 {
        unsafe { core::mem::transmute(DefWindowProcW as *const ()) }
    } else {
        unsafe { core::mem::transmute(held) }
    }
}

/// Put the palette on a window and everything inside it. Call once, after the controls exist.
pub fn apply(window: &nwg::Window) {
    let Some(raw) = window.handle.hwnd() else { return };
    let hwnd = raw as Hwnd;
    TOP.store(hwnd as usize, Ordering::Relaxed);
    let entry = top_paint as *const ();
    let previous = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, entry as usize as isize) };
    TOP_PREVIOUS.store(previous, Ordering::Relaxed);
    unsafe {
        EnumChildWindows(hwnd, Some(visit), 0);
        let mut client = Rect::default();
        GetClientRect(hwnd, &mut client);
        InvalidateRect(hwnd, &client, 1);
    }
}

fn class_of(hwnd: Hwnd) -> String {
    let mut name = [0u16; 32];
    let read = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) };
    if read <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&name[..read as usize]).to_ascii_lowercase()
}

extern "system" fn visit(child: Hwnd, _data: isize) -> i32 {
    let class = class_of(child);
    let entry: *const () = match class.as_str() {
        "static" => static_paint as *const (),
        "button" => button_paint as *const (),
        "syslistview32" => list_paint as *const (),
        "edit" => edit_paint as *const (),
        _ => return 1,
    };
    let previous = unsafe { SetWindowLongPtrW(child, GWLP_WNDPROC, entry as usize as isize) };
    remember(child, previous);
    1
}

fn fill_client(hwnd: Hwnd, rgb: [u8; 3]) {
    unsafe {
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return;
        }
        let mut client = Rect::default();
        GetClientRect(hwnd, &mut client);
        FillRect(dc, &client, brush(rgb));
        ReleaseDC(hwnd, dc);
    }
}

/// The colour behind a child, worked out from where it sits in the window.
fn behind_child(child: Hwnd) -> [u8; 3] {
    let top = TOP.load(Ordering::Relaxed) as Hwnd;
    let mut rect = Rect::default();
    unsafe {
        if top.is_null() || GetWindowRect(child, &mut rect) == 0 {
            return PAPER;
        }
        let mut corner = Point { x: rect.left, y: rect.top };
        ScreenToClient(top, &mut corner);
        behind(corner.x, corner.y)
    }
}

/// A label: no white strip, and the colour of whatever it sits on.
extern "system" fn static_paint(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult {
    let previous = previous_of(hwnd);
    match msg {
        WM_NCPAINT => 0,
        WM_ERASEBKGND => {
            fill_client(hwnd, behind_child(hwnd));
            1
        }
        _ => unsafe { CallWindowProcW(previous, hwnd, msg, w, l) },
    }
}

/// A button: painted here, so it is rounded and takes the accent when it is the primary action.
extern "system" fn button_paint(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult {
    let previous = previous_of(hwnd);
    match msg {
        WM_ERASEBKGND => {
            fill_client(hwnd, behind_child(hwnd));
            1
        }
        WM_PAINT => {
            paint_button(hwnd);
            0
        }
        _ => unsafe { CallWindowProcW(previous, hwnd, msg, w, l) },
    }
}

fn text_of(hwnd: Hwnd) -> String {
    unsafe {
        let length = GetWindowTextLengthW(hwnd);
        if length <= 0 {
            return String::new();
        }
        let mut buffer = vec![0u16; length as usize + 1];
        let read = GetWindowTextW(hwnd, buffer.as_mut_ptr(), length + 1);
        if read <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buffer[..read as usize])
    }
}

fn paint_button(hwnd: Hwnd) {
    let pressed = unsafe { SendMessageW(hwnd, BM_GETSTATE, 0, 0) } & BST_PUSHED != 0;
    let text = text_of(hwnd);
    // The page that is showing is marked with "> " by the window, and the primary action says so
    // in its own text. Everything else is a quiet button.
    let active = text.starts_with("> ");
    let primary = role_of(hwnd as usize) == Role::Primary;

    let (body, ink) = if primary {
        (if pressed { [76, 116, 224] } else { ACCENT }, ON_ACCENT)
    } else if active {
        (ACTIVE, INK)
    } else if pressed {
        (PRESSED, INK)
    } else {
        (SURFACE, INK)
    };

    unsafe {
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return;
        }
        let mut client = Rect::default();
        GetClientRect(hwnd, &mut client);
        FillRect(dc, &client, brush(behind_child(hwnd)));

        let inset = 1;
        let corner = radius(client.bottom - client.top - inset * 2);
        let border = if primary || active { body } else { EDGE };
        let pen = CreatePen(0, 1, colour(border));
        let old_pen = SelectObject(dc, pen);
        let old_brush = SelectObject(dc, brush(body));
        RoundRect(
            dc,
            client.left + inset,
            client.top + inset,
            client.right - inset,
            client.bottom - inset,
            corner,
            corner,
        );
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        DeleteObject(pen);

        if active {
            // The page you are on gets a short accent bar, so the current page reads at a glance.
            let bar = Rect {
                left: client.left + 8,
                top: client.top + 9,
                right: client.left + 11,
                bottom: client.bottom - 9,
            };
            FillRect(dc, &bar, brush(ACCENT));
        }

        let font = SendMessageW(hwnd, WM_GETFONT, 0, 0) as Hfont;
        if !font.is_null() {
            SelectObject(dc, font);
        } else {
            SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
        }
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, colour(ink));

        let label = text.strip_prefix("> ").unwrap_or(&text);
        let shown: Vec<u16> = label.encode_utf16().collect();
        let mut area = Rect {
            left: client.left + 8,
            top: client.top,
            right: client.right - 8,
            bottom: client.bottom,
        };
        DrawTextW(
            dc,
            shown.as_ptr(),
            shown.len() as i32,
            &mut area,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        ReleaseDC(hwnd, dc);
    }
}

/// A list view: the rows are coloured by its own custom draw; the empty part below them is painted
/// here, because a list view paints that part itself and does not always take the colour it is given.
extern "system" fn list_paint(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult {
    let previous = previous_of(hwnd);
    match msg {
        WM_ERASEBKGND => {
            fill_client(hwnd, PAPER);
            1
        }
        WM_PAINT => {
            fill_client(hwnd, PAPER);
            unsafe { CallWindowProcW(previous, hwnd, msg, w, l) }
        }
        WM_NOTIFY => {
            // The column header asks its parent before it paints, so the same answer that colours
            // the rows colours the header.
            let head = l as *const NotifyHead;
            if !head.is_null() && unsafe { (*head).code } == NM_CUSTOMDRAW {
                let draw = l as *mut ListDraw;
                let draw = unsafe { &mut *draw };
                if draw.draw_stage == CDDS_PREPAINT {
                    return CDRF_NOTIFYITEMDRAW;
                }
                if draw.draw_stage == CDDS_ITEMPREPAINT {
                    draw.clr_text = colour(MUTED);
                    draw.clr_text_bk = colour(PANEL);
                    return CDRF_NEWFONT;
                }
                return CDRF_DODEFAULT;
            }
            unsafe { CallWindowProcW(previous, hwnd, msg, w, l) }
        }
        _ => unsafe { CallWindowProcW(previous, hwnd, msg, w, l) },
    }
}

/// A text box, so the area around the text is dark even when it is read only.
extern "system" fn edit_paint(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult {
    let previous = previous_of(hwnd);
    match msg {
        WM_ERASEBKGND => {
            fill_client(hwnd, SURFACE);
            1
        }
        _ => unsafe { CallWindowProcW(previous, hwnd, msg, w, l) },
    }
}

extern "system" fn top_paint(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult {
    let held = TOP_PREVIOUS.load(Ordering::Relaxed);
    let previous: WndProc = if held == 0 {
        unsafe { core::mem::transmute(DefWindowProcW as *const ()) }
    } else {
        unsafe { core::mem::transmute(held) }
    };
    match msg {
        WM_ERASEBKGND => {
            let dc = w as Hdc;
            let mut client = Rect::default();
            unsafe {
                GetClientRect(hwnd, &mut client);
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
                // One hairline where the sidebar ends, so the two surfaces read as separate.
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
            1
        }
        WM_CTLCOLORSTATIC => {
            let dc = w as Hdc;
            let ink = match role_of(l as usize) {
                Role::Muted => MUTED,
                _ => INK,
            };
            unsafe {
                SetTextColor(dc, colour(ink));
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
