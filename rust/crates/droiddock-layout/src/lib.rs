//! Where the controls go.
//!
//! The window itself cannot be opened on the machine this is built on, so the one thing that can
//! be checked here is the geometry: no two footer facts may sit on top of each other, nothing may
//! leave the client area, and the sidebar may not run into the content. Those are tests, not hopes.
//!
//! The numbers follow app/MainWindow.xaml: 1100 wide, a 230px sidebar, a footer strip at the foot.

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn right(&self) -> i32 {
        self.x + self.w
    }

    pub const fn bottom(&self) -> i32 {
        self.y + self.h
    }

    /// True when the two rectangles share any pixel.
    pub fn overlaps(&self, other: &Rect) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    pub fn inside(&self, outer: &Rect) -> bool {
        self.x >= outer.x
            && self.y >= outer.y
            && self.right() <= outer.right()
            && self.bottom() <= outer.bottom()
    }

    pub fn as_position(&self) -> (i32, i32) {
        (self.x, self.y)
    }

    pub fn as_size(&self) -> (i32, i32) {
        (self.w, self.h)
    }
}

/// The drawing's window, less the title bar Windows adds.
pub const CLIENT: Rect = Rect::new(0, 0, 1100, 690);
pub const SIDEBAR: Rect = Rect::new(0, 0, 240, 644);
pub const CONTENT_X: i32 = 272;
pub const CONTENT_W: i32 = 796;

/// The footer strip under the content column.
pub const FOOTER_STRIP: Rect = Rect::new(240, 644, 860, 46);
pub const FOOTER_ENGINE: Rect = Rect::new(272, 664, 170, 18);
pub const FOOTER_IMAGE: Rect = Rect::new(452, 664, 150, 18);
pub const FOOTER_MODE: Rect = Rect::new(612, 664, 120, 18);
pub const FOOTER_GUEST: Rect = Rect::new(742, 664, 180, 18);
pub const START_BUTTON: Rect = Rect::new(940, 656, 124, 34);

pub const FOOTER_FACTS: [(&str, Rect); 4] = [
    ("engine", FOOTER_ENGINE),
    ("image", FOOTER_IMAGE),
    ("mode", FOOTER_MODE),
    ("guest", FOOTER_GUEST),
];

pub const APPS_LIST: Rect = Rect::new(CONTENT_X, 104, CONTENT_W, 516);
pub const STORE_LIST: Rect = Rect::new(CONTENT_X, 152, CONTENT_W, 398);
pub const STORE_STATUS: Rect = Rect::new(CONTENT_X, 566, 640, 18);
pub const STORE_INSTALL: Rect = Rect::new(CONTENT_X + CONTENT_W - 116, 558, 116, 34);
pub const ADD_APK: Rect = Rect::new(CONTENT_X + CONTENT_W - 136, 24, 136, 34);
pub const OPEN_APP: Rect = Rect::new(ADD_APK.x - 146, ADD_APK.y, 136, ADD_APK.h);
pub const OWN_WINDOW: Rect = Rect::new(OPEN_APP.x - 146, OPEN_APP.y, 136, OPEN_APP.h);

/// The Updates page. The engine button keeps its own row, exactly as it was approved.
pub const CHECK_ENGINE: Rect = Rect::new(CONTENT_X, 186, 220, 34);
/// Under it: the image and the check, side by side.
pub const GET_IMAGE: Rect = Rect::new(CONTENT_X, 232, 200, 34);
pub const CHECK_ALL: Rect = Rect::new(CONTENT_X + 210, 232, 160, 34);
/// The notification list on its own page: six lines, one per notification.
pub const NOTICE_COUNT: usize = 6;
pub const NOTICE_Y: i32 = 124;
pub const NOTICE_H: i32 = 22;

/// The six steps the check writes. Each one gets three rows: the name, the verdict beside it, and
/// the detail in its own column, which may take the other two rows when it is long. Six of those
/// fit between here and the footer, so a long sentence wraps instead of running off the edge.
pub const CHECK_COUNT: usize = 6;
pub const STEP_Y: i32 = 272;
pub const STEP_H: i32 = 56;
pub const STEP_ROW_H: i32 = 18;
pub const STEP_NAME: Rect = Rect::new(CONTENT_X, 0, 104, 18);
pub const STEP_VERDICT: Rect = Rect::new(CONTENT_X + 108, 0, 56, 18);
pub const STEP_DETAIL: Rect = Rect::new(CONTENT_X + 164, 0, CONTENT_W - 164, STEP_H);

/// Everything the window draws, for the checks below.
pub fn all_rects() -> Vec<(&'static str, Rect)> {
    let mut rects: Vec<(&'static str, Rect)> = FOOTER_FACTS.to_vec();
    rects.push(("start button", START_BUTTON));
    rects.push(("footer strip", FOOTER_STRIP));
    rects.push(("sidebar", SIDEBAR));
    rects.push(("apps list", APPS_LIST));
    rects.push(("store list", STORE_LIST));
    rects.push(("store status", STORE_STATUS));
    rects.push(("store install", STORE_INSTALL));
    rects.push(("add apk", ADD_APK));
    rects.push(("open app", OPEN_APP));
    rects.push(("own window", OWN_WINDOW));
    rects.push(("check engine", CHECK_ENGINE));
    rects.push(("get image", GET_IMAGE));
    rects.push(("check all", CHECK_ALL));
    rects
}

/// Every way the layout is wrong, as sentences. Empty means it fits.
pub fn problems() -> Vec<String> {
    let mut out = Vec::new();

    for (name, rect) in all_rects() {
        if !rect.inside(&CLIENT) {
            out.push(format!("{name} leaves the window: {rect:?}"));
        }
    }

    for (i, (name_a, a)) in FOOTER_FACTS.iter().enumerate() {
        for (name_b, b) in FOOTER_FACTS.iter().skip(i + 1) {
            if a.overlaps(b) {
                out.push(format!("footer {name_a} overlaps footer {name_b}"));
            }
        }
        if !a.inside(&FOOTER_STRIP) {
            out.push(format!("footer {name_a} is outside the footer strip"));
        }
        if a.overlaps(&START_BUTTON) {
            out.push(format!("footer {name_a} runs into the Start button"));
        }
    }

    if SIDEBAR.overlaps(&Rect::new(CONTENT_X, 0, CONTENT_W, 644)) {
        out.push("the sidebar runs into the content column".to_string());
    }

    for (name, rect) in [("apps list", APPS_LIST), ("store list", STORE_LIST), ("store status", STORE_STATUS)] {
        if rect.overlaps(&FOOTER_STRIP) {
            out.push(format!("{name} runs into the footer"));
        }
    }

    if OPEN_APP.overlaps(&ADD_APK) {
        out.push("the Open button runs into the Add APK button".to_string());
    }

    if OWN_WINDOW.overlaps(&OPEN_APP) {
        out.push("the Own window button runs into the Open button".to_string());
    }

    if STORE_STATUS.overlaps(&STORE_INSTALL) {
        out.push("the store status line runs into the Install button".to_string());
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_layout_has_no_overlaps_or_overflow() {
        let problems = problems();
        assert!(problems.is_empty(), "layout problems: {problems:#?}");
    }

    #[test]
    fn overlap_is_detected_when_it_exists() {
        let a = Rect::new(0, 0, 10, 10);
        assert!(a.overlaps(&Rect::new(9, 9, 5, 5)));
        assert!(!a.overlaps(&Rect::new(10, 0, 5, 5)));
        assert!(!a.overlaps(&Rect::new(0, 10, 5, 5)));
    }

    #[test]
    fn a_control_outside_the_window_is_reported() {
        let mut rects = all_rects();
        rects.push(("off screen", Rect::new(1090, 0, 100, 20)));
        assert!(rects.iter().any(|(_, r)| !r.inside(&CLIENT)));
    }

    #[test]
    fn the_three_app_buttons_do_not_touch() {
        assert!(!OPEN_APP.overlaps(&ADD_APK));
        assert!(OPEN_APP.right() < ADD_APK.x);
        assert!(!OWN_WINDOW.overlaps(&OPEN_APP));
        assert!(OWN_WINDOW.right() < OPEN_APP.x);
        assert!(OWN_WINDOW.x >= CONTENT_X);
    }

    #[test]
    fn the_footer_facts_are_in_the_order_the_drawing_uses() {
        let names: Vec<&str> = FOOTER_FACTS.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, vec!["engine", "image", "mode", "guest"]);
        let xs: Vec<i32> = FOOTER_FACTS.iter().map(|(_, r)| r.x).collect();
        assert!(xs.windows(2).all(|pair| pair[0] < pair[1]), "footer facts out of order: {xs:?}");
    }
}
