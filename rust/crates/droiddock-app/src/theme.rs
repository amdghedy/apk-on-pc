//! The dark palette from the drawing, put onto stock Win32 controls.
//!
//! Stock controls paint themselves in the system colours, so this is done the way Win32 expects:
//! the window procedure is wrapped, and the messages that decide colour are answered there.
//! `WM_CTLCOLORSTATIC` sets the text colour for every label and lets the label's own background
//! brush come back from the library, `WM_CTLCOLOREDIT` paints the text boxes dark, `WM_ERASEBKGND`
//! paints the page, the sidebar and the footer strip, and `WM_DRAWITEM` draws the buttons, which
//! are created owner-drawn. Nothing here changes a control's behaviour: the same clicks arrive and
//! every control keeps its own font.

use native_windows_gui as nwg;
use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};

/// The page.
pub const PAPER: [u8; 3] = [24, 29, 38];
/// The sidebar and the footer strip, a shade darker than the page.
pub const PANEL: [u8; 3] = [18, 22, 29];
/// Buttons and text boxes.
pub const SURFACE: [u8; 3] = [38, 46, 60];
/// A button being pressed.
pub const PRESSED: [u8; 3] = [52, 62, 80];
/// The page that is showing, in the sidebar.
pub const ACTIVE: [u8; 3] = [45, 58, 78];
/// Borders.
pub const EDGE: [u8; 3] = [62, 74, 94];
/// Text.
pub const INK: [u8; 3] = [231, 234, 240];
/// Text that is there but not the point.
pub const MUTED: [u8; 3] = [150, 160, 178];

/// The colour a label sits on, chosen from where it is: the sidebar and the footer strip are the
/// darker panel, everything else is the page. This is what removes the white boxes: a label paints
/// its own rectangle, so that rectangle has to be the colour behind it.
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

/// The head of every notification: which control, and which notification.
#[repr(C)]
struct NotifyHead {
    hwnd_from: Hwnd,
    id_from: usize,
    code: u32,
}

/// What a list view sends before it paints, and before each row.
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

const WM_ERASEBKGND: u32 = 0x0014;
const WM_DRAWITEM: u32 = 0x002B;
const WM_CTLCOLOREDIT: u32 = 0x0133;
const WM_CTLCOLORSTATIC: u32 = 0x0138;
const WM_GETFONT: u32 = 0x0031;
const WM_NOTIFY: u32 = 0x004E;
const NM_CUSTOMDRAW: u32 = 0xFFFF_FFF4;
const CDDS_PREPAINT: u32 = 0x0000_0001;
const CDDS_ITEMPREPAINT: u32 = 0x0001_0001;
const CDRF_DODEFAULT: isize = 0;
const CDRF_NEWFONT: isize = 0x0000_0002;
const CDRF_NOTIFYITEMDRAW: isize = 0x0000_0020;
const GWLP_WNDPROC: i32 = -4;
const DT_CENTER: u32 = 0x0001;
const DT_VCENTER: u32 = 0x0004;
const DT_SINGLELINE: u32 = 0x0020;
const DT_END_ELLIPSIS: u32 = 0x8000;
const ODS_SELECTED: u32 = 0x0001;
const ODS_DISABLED: u32 = 0x0004;
const TRANSPARENT: i32 = 1;
const DEFAULT_GUI_FONT: i32 = 17;

#[link(name = "user32")]
extern "system" {
    fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, value: isize) -> isize;
    fn CallWindowProcW(previous: WndProc, hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult;
    fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
    fn GetWindowTextLengthW(hwnd: Hwnd) -> i32;
    fn GetWindowTextW(hwnd: Hwnd, buffer: *mut u16, max: i32) -> i32;
    fn SendMessageW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult;
    fn DrawTextW(dc: Hdc, text: *const u16, len: i32, rect: *mut Rect, flags: u32) -> i32;
    fn InvalidateRect(hwnd: Hwnd, rect: *const Rect, erase: i32) -> i32;
    fn GetClassNameW(hwnd: Hwnd, buffer: *mut u16, max: i32) -> i32;
    fn DefWindowProcW(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(color: u32) -> Hbrush;
    fn SetTextColor(dc: Hdc, color: u32) -> u32;
    fn SetBkColor(dc: Hdc, color: u32) -> u32;
    fn SetBkMode(dc: Hdc, mode: i32) -> i32;
    fn FillRect(dc: Hdc, rect: *const Rect, brush: Hbrush) -> i32;
    fn SelectObject(dc: Hdc, object: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    fn GetStockObject(index: i32) -> *mut core::ffi::c_void;
}

fn colour(rgb: [u8; 3]) -> u32 {
    (rgb[0] as u32) | ((rgb[1] as u32) << 8) | ((rgb[2] as u32) << 16)
}

/// One brush per colour, made once and kept for the life of the window.
fn brush(rgb: [u8; 3]) -> Hbrush {
    static PAPER_BRUSH: AtomicUsize = AtomicUsize::new(0);
    static PANEL_BRUSH: AtomicUsize = AtomicUsize::new(0);
    static SURFACE_BRUSH: AtomicUsize = AtomicUsize::new(0);
    static PRESSED_BRUSH: AtomicUsize = AtomicUsize::new(0);
    static ACTIVE_BRUSH: AtomicUsize = AtomicUsize::new(0);
    static EDGE_BRUSH: AtomicUsize = AtomicUsize::new(0);

    let slot = if rgb == PAPER {
        &PAPER_BRUSH
    } else if rgb == PANEL {
        &PANEL_BRUSH
    } else if rgb == SURFACE {
        &SURFACE_BRUSH
    } else if rgb == PRESSED {
        &PRESSED_BRUSH
    } else if rgb == ACTIVE {
        &ACTIVE_BRUSH
    } else {
        &EDGE_BRUSH
    };
    let held = slot.load(Ordering::Relaxed);
    if held != 0 {
        return held as Hbrush;
    }
    let made = unsafe { CreateSolidBrush(colour(rgb)) };
    slot.store(made as usize, Ordering::Relaxed);
    made
}

/// Is this child an edit control rather than a label?
unsafe fn is_edit(child: Hwnd) -> bool {
    let mut name = [0u16; 16];
    let read = GetClassNameW(child, name.as_mut_ptr(), name.len() as i32);
    if read <= 0 {
        return false;
    }
    let class = String::from_utf16_lossy(&name[..read as usize]);
    class.eq_ignore_ascii_case("Edit")
}

static PREVIOUS: AtomicIsize = AtomicIsize::new(0);

/// Put the palette on a window and everything inside it. Call once, after the controls exist.
pub fn apply(window: &nwg::Window) {
    let Some(raw) = window.handle.hwnd() else { return };
    let hwnd = raw as Hwnd;
    let entry = paint as *const ();
    let previous = unsafe { SetWindowLongPtrW(hwnd, GWLP_WNDPROC, entry as usize as isize) };
    PREVIOUS.store(previous, Ordering::Relaxed);
    let mut client = Rect::default();
    unsafe {
        GetClientRect(hwnd, &mut client);
        InvalidateRect(hwnd, &client, 1);
    }
}

/// One button, drawn here instead of by Windows.
fn draw_button(item: &DrawItem) {
    let pressed = item.item_state & ODS_SELECTED != 0;
    let disabled = item.item_state & ODS_DISABLED != 0;

    let mut text = String::new();
    unsafe {
        let length = GetWindowTextLengthW(item.hwnd_item);
        if length > 0 {
            let mut buffer = vec![0u16; length as usize + 1];
            let read = GetWindowTextW(item.hwnd_item, buffer.as_mut_ptr(), length + 1);
            if read > 0 {
                text = String::from_utf16_lossy(&buffer[..read as usize]);
            }
        }
    }
    // The page that is showing is marked with "> " by the window; it is the only button drawn as
    // chosen.
    let active = text.starts_with("> ");

    let body = if pressed {
        PRESSED
    } else if active {
        ACTIVE
    } else {
        SURFACE
    };

    unsafe {
        FillRect(item.hdc, &item.rc_item, brush(EDGE));
        let inner = Rect {
            left: item.rc_item.left + 1,
            top: item.rc_item.top + 1,
            right: item.rc_item.right - 1,
            bottom: item.rc_item.bottom - 1,
        };
        FillRect(item.hdc, &inner, brush(body));

        let font = SendMessageW(item.hwnd_item, WM_GETFONT, 0, 0) as Hfont;
        if !font.is_null() {
            SelectObject(item.hdc, font);
        } else {
            SelectObject(item.hdc, GetStockObject(DEFAULT_GUI_FONT));
        }
        SetBkMode(item.hdc, TRANSPARENT);
        SetTextColor(item.hdc, colour(if disabled { MUTED } else { INK }));

        let shown: Vec<u16> = text.encode_utf16().collect();
        let mut area = Rect {
            left: inner.left + 6,
            top: inner.top,
            right: inner.right - 6,
            bottom: inner.bottom,
        };
        DrawTextW(
            item.hdc,
            shown.as_ptr(),
            shown.len() as i32,
            &mut area,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }
}

extern "system" fn paint(hwnd: Hwnd, msg: u32, w: usize, l: isize) -> Lresult {
    // Between the moment this procedure is installed and the moment the old one is recorded a
    // message can arrive. Answering it with the default procedure beats calling nothing.
    let held = PREVIOUS.load(Ordering::Relaxed);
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
            }
            1
        }
        WM_CTLCOLORSTATIC => {
            let dc = w as Hdc;
            // A read-only text box sends this message too, and it has no background of its own, so
            // it is painted here rather than left white.
            if unsafe { is_edit(l as Hwnd) } {
                unsafe {
                    SetTextColor(dc, colour(INK));
                    SetBkColor(dc, colour(SURFACE));
                }
                return brush(SURFACE) as Lresult;
            }
            // The label's own background brush still comes back from the library, so a label in the
            // sidebar keeps the sidebar colour. Only the text colour is decided here.
            unsafe {
                SetTextColor(dc, colour(INK));
                SetBkColor(dc, colour(PAPER));
                SetBkMode(dc, TRANSPARENT);
            }
            unsafe { CallWindowProcW(previous, hwnd, msg, w, l) }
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
                // Not a button: let the control draw itself.
                return unsafe { CallWindowProcW(previous, hwnd, msg, w, l) };
            }
            draw_button(item);
            1
        }
        WM_NOTIFY => {
            // A list view asks before it paints. Answering here is what makes the rows dark and the
            // text light, without an owner-drawn list view and without losing scrolling or selection.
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

/// The flags a button needs to be drawn here: owner-draw, visible, and reachable with Tab.
pub fn owner_drawn() -> nwg::ButtonFlags {
    const BS_OWNERDRAW: u32 = 0x0000_000B;
    const WS_TABSTOP: u32 = 0x0001_0000;
    const WS_VISIBLE: u32 = 0x1000_0000;
    nwg::ButtonFlags::from_bits_truncate(BS_OWNERDRAW | WS_TABSTOP | WS_VISIBLE)
}
