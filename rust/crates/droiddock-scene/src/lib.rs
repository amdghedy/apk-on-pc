//! What the window shows, as data.
//!
//! The window has no controls of its own. Every label, button, field and table is drawn by the
//! window procedure, so each one has to be remembered somewhere: the paint reads the list, and a
//! click looks for the rectangle under the cursor. That is all this is - the things on screen, the
//! page each belongs to, and the little state a click or a key changes.
//!
//! It holds no Windows types on purpose. A page switch is one loop over four lists, so "after
//! clicking Store, is the Store page's Install button visible, and is Start Android still there?"
//! is a test instead of a screenshot. That question is the one that was answered wrongly twice by
//! the window: text appeared and the buttons beside it did not.

use std::sync::{Mutex, MutexGuard, PoisonError};

/// The page a thing belongs to when it is shown on every page: the sidebar and the footer strip.
pub const EVERY: u8 = 255;

/// What a line of text is for. The window decides how each one looks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    Title,
    Body,
    Quiet,
    Paragraph,
    Brand,
}

/// What a button is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Quiet,
    Primary,
    Nav,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Rect {
        Rect {
            left: x,
            top: y,
            right: x + width,
            bottom: y + height,
        }
    }

    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

pub struct Line {
    pub id: u32,
    pub page: u8,
    pub rect: Rect,
    pub text: String,
    pub style: Style,
    pub visible: bool,
}

pub struct Button {
    pub id: u32,
    pub page: u8,
    /// For a sidebar entry: the page it goes to. The highlight is worked out from the page that is
    /// showing, so the tint cannot disagree with the page.
    pub nav: Option<u8>,
    pub rect: Rect,
    pub label: String,
    pub role: Role,
    pub active: bool,
    pub visible: bool,
    pub hover: bool,
    pub pressed: bool,
}

pub struct Field {
    pub id: u32,
    pub page: u8,
    pub rect: Rect,
    pub value: String,
    pub numeric: bool,
    pub focused: bool,
    pub visible: bool,
    /// The button Enter presses while this field has the focus, if any.
    pub action: Option<u32>,
}

pub struct Table {
    pub id: u32,
    pub page: u8,
    pub rect: Rect,
    pub columns: Vec<(String, i32)>,
    pub rows: Vec<Vec<String>>,
    pub selected: Option<usize>,
    pub scroll: usize,
    pub visible: bool,
}

/// How many characters a field will hold. Long enough for a search, short enough to stay a field.
const FIELD_LIMIT: usize = 120;

pub struct Scene {
    pub lines: Vec<Line>,
    pub buttons: Vec<Button>,
    pub fields: Vec<Field>,
    pub tables: Vec<Table>,
    clicks: Vec<u32>,
    next_id: u32,
    pub hover: u32,
    pub pressing: u32,
}

impl Scene {
    pub const fn new() -> Scene {
        Scene {
            lines: Vec::new(),
            buttons: Vec::new(),
            fields: Vec::new(),
            tables: Vec::new(),
            clicks: Vec::new(),
            next_id: 1,
            hover: 0,
            pressing: 0,
        }
    }

    fn id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn text(&mut self, page: u8, rect: Rect, body: &str, style: Style) -> u32 {
        let id = self.id();
        self.lines.push(Line {
            id,
            page,
            rect,
            text: body.to_string(),
            style,
            visible: page == EVERY,
        });
        id
    }

    pub fn button(&mut self, page: u8, rect: Rect, label: &str, role: Role) -> u32 {
        let id = self.id();
        self.buttons.push(Button {
            id,
            page,
            nav: None,
            rect,
            label: label.to_string(),
            role,
            active: false,
            visible: page == EVERY,
            hover: false,
            pressed: false,
        });
        id
    }

    /// A sidebar entry. It is on every page and lights up when its page is the one showing.
    pub fn nav(&mut self, page: u8, rect: Rect, label: &str) -> u32 {
        let id = self.id();
        self.buttons.push(Button {
            id,
            page: EVERY,
            nav: Some(page),
            rect,
            label: label.to_string(),
            role: Role::Nav,
            active: false,
            visible: true,
            hover: false,
            pressed: false,
        });
        id
    }

    pub fn field(
        &mut self,
        page: u8,
        rect: Rect,
        value: &str,
        numeric: bool,
        action: Option<u32>,
    ) -> u32 {
        let id = self.id();
        self.fields.push(Field {
            id,
            page,
            rect,
            value: value.to_string(),
            numeric,
            focused: false,
            visible: page == EVERY,
            action,
        });
        id
    }

    pub fn table(&mut self, page: u8, rect: Rect, columns: &[(&str, i32)]) -> u32 {
        let id = self.id();
        self.tables.push(Table {
            id,
            page,
            rect,
            columns: columns.iter().map(|(name, width)| (name.to_string(), *width)).collect(),
            rows: Vec::new(),
            selected: None,
            scroll: 0,
            visible: page == EVERY,
        });
        id
    }

    /// Show one page: everything that belongs to it, and everything that belongs to every page.
    /// One loop per kind of thing, so a new kind of thing cannot be left out of a page switch.
    pub fn show_page(&mut self, page: u8) {
        for line in &mut self.lines {
            line.visible = line.page == page || line.page == EVERY;
        }
        for button in &mut self.buttons {
            button.visible = button.page == page || button.page == EVERY;
            button.active = button.nav == Some(page);
            button.hover = false;
            button.pressed = false;
        }
        for field in &mut self.fields {
            field.visible = field.page == page || field.page == EVERY;
            field.focused = false;
        }
        for table in &mut self.tables {
            table.visible = table.page == page || table.page == EVERY;
        }
        self.hover = 0;
        self.pressing = 0;
    }

    pub fn set_text(&mut self, id: u32, body: &str) {
        if let Some(line) = self.lines.iter_mut().find(|line| line.id == id) {
            line.text = body.to_string();
        }
    }

    pub fn set_label(&mut self, id: u32, label: &str) {
        if let Some(button) = self.buttons.iter_mut().find(|button| button.id == id) {
            button.label = label.to_string();
        }
    }

    pub fn set_field_value(&mut self, id: u32, value: &str) {
        if let Some(field) = self.fields.iter_mut().find(|field| field.id == id) {
            field.value = value.to_string();
        }
    }

    pub fn field_value(&self, id: u32) -> String {
        self.fields
            .iter()
            .find(|field| field.id == id)
            .map(|field| field.value.clone())
            .unwrap_or_default()
    }

    pub fn set_rows(&mut self, id: u32, rows: Vec<Vec<String>>) {
        if let Some(table) = self.tables.iter_mut().find(|table| table.id == id) {
            table.rows = rows;
            table.selected = None;
            table.scroll = 0;
        }
    }

    pub fn selected(&self, id: u32) -> Option<usize> {
        self.tables
            .iter()
            .find(|table| table.id == id)
            .and_then(|table| table.selected)
    }

    /// The button under the cursor, if it is one that is showing.
    pub fn button_at(&self, x: i32, y: i32) -> Option<u32> {
        self.buttons
            .iter()
            .filter(|button| button.visible)
            .find(|button| button.rect.contains(x, y))
            .map(|button| button.id)
    }

    pub fn field_at(&self, x: i32, y: i32) -> Option<u32> {
        self.fields
            .iter()
            .filter(|field| field.visible)
            .find(|field| field.rect.contains(x, y))
            .map(|field| field.id)
    }

    pub fn table_at(&self, x: i32, y: i32) -> Option<u32> {
        self.tables
            .iter()
            .filter(|table| table.visible)
            .find(|table| table.rect.contains(x, y))
            .map(|table| table.id)
    }

    /// Hover belongs to exactly one button. Returns whether the highlight moved.
    pub fn set_hover(&mut self, id: u32) -> bool {
        let changed = self.hover != id;
        self.hover = id;
        for button in &mut self.buttons {
            button.hover = button.id == id;
        }
        changed
    }

    pub fn set_pressing(&mut self, id: u32) {
        self.pressing = id;
        for button in &mut self.buttons {
            button.pressed = button.id == id;
        }
    }

    pub fn take_pressing(&mut self) -> u32 {
        let pressed = self.pressing;
        self.pressing = 0;
        for button in &mut self.buttons {
            button.pressed = false;
        }
        pressed
    }

    /// A click on a drawn button, once.
    pub fn push_click(&mut self, id: u32) {
        self.clicks.push(id);
    }

    pub fn take_click(&mut self) -> Option<u32> {
        self.clicks.pop()
    }

    /// Give the focus to one field, or to none with 0.
    pub fn focus(&mut self, id: u32) {
        for field in &mut self.fields {
            field.focused = field.id == id && id != 0;
        }
    }

    /// The button Enter presses, while a field has the focus.
    pub fn focused_action(&self) -> Option<u32> {
        self.fields
            .iter()
            .find(|field| field.focused)
            .and_then(|field| field.action)
    }

    /// Type into the field that has the focus. False means the key was not taken.
    pub fn type_char(&mut self, character: char) -> bool {
        let Some(field) = self.fields.iter_mut().find(|field| field.focused) else {
            return false;
        };
        let allowed = if field.numeric {
            character.is_ascii_digit()
        } else {
            !character.is_control()
        };
        if !allowed || field.value.chars().count() >= FIELD_LIMIT {
            return false;
        }
        field.value.push(character);
        true
    }

    pub fn backspace(&mut self) -> bool {
        let Some(field) = self.fields.iter_mut().find(|field| field.focused) else {
            return false;
        };
        field.value.pop().is_some()
    }

    /// Click inside a table: pick the row under the cursor, if there is one.
    pub fn select_row(&mut self, id: u32, y: i32, header: i32, row_height: i32) {
        if row_height <= 0 {
            return;
        }
        if let Some(table) = self.tables.iter_mut().find(|table| table.id == id) {
            let top = table.rect.top + header;
            if y < top {
                return;
            }
            let index = table.scroll + ((y - top) / row_height) as usize;
            if index < table.rows.len() {
                table.selected = Some(index);
            }
        }
    }

    pub fn scroll(&mut self, id: u32, by: i32, header: i32, row_height: i32) {
        if row_height <= 0 {
            return;
        }
        if let Some(table) = self.tables.iter_mut().find(|table| table.id == id) {
            let room = ((table.rect.height() - header) / row_height).max(1) as usize;
            let most = table.rows.len().saturating_sub(room);
            table.scroll = (table.scroll as i32 + by).clamp(0, most as i32) as usize;
        }
    }

    pub fn scroll_of(&self, id: u32) -> usize {
        self.tables
            .iter()
            .find(|table| table.id == id)
            .map(|table| table.scroll)
            .unwrap_or(0)
    }

    /// How many of each kind of thing are showing, for the trace and for the tests.
    pub fn counts(&self) -> (usize, usize, usize, usize) {
        (
            self.lines.iter().filter(|line| line.visible).count(),
            self.buttons.iter().filter(|button| button.visible).count(),
            self.fields.iter().filter(|field| field.visible).count(),
            self.tables.iter().filter(|table| table.visible).count(),
        )
    }
}

impl Default for Scene {
    fn default() -> Scene {
        Scene::new()
    }
}

static SCENE: Mutex<Scene> = Mutex::new(Scene::new());
static POISONED: Mutex<bool> = Mutex::new(false);

/// The one scene. Only the window thread touches it, so this never waits; it is here because the
/// window procedure is called from C and a static needs to be reachable from it.
///
/// A panic while it was held leaves the mutex poisoned. That is recovered rather than skipped: the
/// earlier version answered a failed lock by quietly drawing nothing, which is how a page could
/// lose its buttons and look like a design fault instead of a failure.
pub fn lock() -> MutexGuard<'static, Scene> {
    match SCENE.lock() {
        Ok(held) => held,
        Err(poisoned) => {
            if let Ok(mut flag) = POISONED.lock() {
                *flag = true;
            }
            poisoned.into_inner()
        }
    }
}

/// Whether a poisoned scene has been recovered from since this was last asked.
pub fn take_poisoned() -> bool {
    match POISONED.lock() {
        Ok(mut flag) => core::mem::replace(&mut *flag, false),
        Err(poisoned) => {
            let mut flag = PoisonError::into_inner(poisoned);
            core::mem::replace(&mut *flag, false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window as it is built: five sidebar entries, a footer button on every page, and a page's
    /// own buttons, field and table.
    struct Window {
        scene: Scene,
        nav: Vec<u32>,
        apps_button: u32,
        apps_table: u32,
        store_button: u32,
        store_install: u32,
        store_field: u32,
        store_table: u32,
        settings_field: u32,
        start: u32,
    }

    fn window() -> Window {
        let mut scene = Scene::new();
        let nav: Vec<u32> = (0..5)
            .map(|page| scene.nav(page, Rect::new(16, 96 + page as i32 * 42, 208, 34), "entry"))
            .collect();
        let apps_button = scene.button(0, Rect::new(900, 24, 136, 34), "Add APK", Role::Quiet);
        let apps_table = scene.table(0, Rect::new(272, 104, 796, 516), &[("App", 250)]);
        let store_button = scene.button(1, Rect::new(742, 104, 100, 32), "Search", Role::Quiet);
        let store_field = scene.field(1, Rect::new(272, 104, 460, 32), "", false, Some(store_button));
        let store_install = scene.button(1, Rect::new(952, 558, 116, 34), "Install", Role::Quiet);
        let store_table = scene.table(1, Rect::new(272, 152, 796, 398), &[("App", 240)]);
        let settings_field = scene.field(2, Rect::new(452, 112, 150, 30), "", true, None);
        let start = scene.button(EVERY, Rect::new(940, 656, 124, 34), "Start Android", Role::Primary);
        scene.show_page(0);
        Window {
            scene,
            nav,
            apps_button,
            apps_table,
            store_button,
            store_install,
            store_field,
            store_table,
            settings_field,
            start,
        }
    }

    fn visible(scene: &Scene, id: u32) -> bool {
        scene
            .buttons
            .iter()
            .find(|button| button.id == id)
            .map(|button| button.visible)
            .or_else(|| {
                scene
                    .fields
                    .iter()
                    .find(|field| field.id == id)
                    .map(|field| field.visible)
            })
            .or_else(|| {
                scene
                    .tables
                    .iter()
                    .find(|table| table.id == id)
                    .map(|table| table.visible)
            })
            .unwrap_or(false)
    }

    #[test]
    fn the_first_page_shows_its_own_things_and_no_one_else_s() {
        let w = window();
        assert!(visible(&w.scene, w.apps_button));
        assert!(visible(&w.scene, w.apps_table));
        assert!(!visible(&w.scene, w.store_button));
        assert!(!visible(&w.scene, w.store_install));
        assert!(!visible(&w.scene, w.store_field));
        assert!(!visible(&w.scene, w.store_table));
        assert!(!visible(&w.scene, w.settings_field));
    }

    /// The failure that was reported: after a page change the page's own text arrived and the
    /// buttons beside it did not.
    #[test]
    fn every_kind_of_thing_arrives_with_its_page() {
        let mut w = window();
        w.scene.show_page(1);
        assert!(visible(&w.scene, w.store_button), "Search button");
        assert!(visible(&w.scene, w.store_install), "Install button");
        assert!(visible(&w.scene, w.store_field), "search field");
        assert!(visible(&w.scene, w.store_table), "store table");
        assert!(!visible(&w.scene, w.apps_button));
        assert!(!visible(&w.scene, w.apps_table));
        assert!(!visible(&w.scene, w.settings_field));
    }

    #[test]
    fn the_footer_button_stays_on_every_page() {
        let mut w = window();
        for page in 0..5 {
            w.scene.show_page(page);
            assert!(visible(&w.scene, w.start), "Start Android on page {page}");
        }
    }

    #[test]
    fn the_sidebar_lights_up_the_page_that_is_showing() {
        let mut w = window();
        for page in 0..5u8 {
            w.scene.show_page(page);
            for (index, id) in w.nav.iter().enumerate() {
                let button = w
                    .scene
                    .buttons
                    .iter()
                    .find(|button| button.id == *id)
                    .expect("nav button");
                assert_eq!(
                    button.active,
                    index as u8 == page,
                    "nav entry {index} on page {page}"
                );
                assert!(button.visible, "nav entry {index} on page {page}");
            }
        }
    }

    #[test]
    fn a_page_change_drops_a_half_typed_field_and_a_stale_click() {
        let mut w = window();
        w.scene.show_page(1);
        w.scene.focus(w.store_field);
        assert!(w.scene.type_char('a'));
        w.scene.set_hover(w.store_button);
        w.scene.set_pressing(w.store_button);
        w.scene.show_page(2);
        assert!(!w.scene.type_char('b'), "no field on this page has the focus");
        assert_eq!(w.scene.hover, 0);
        assert_eq!(w.scene.take_pressing(), 0);
    }

    #[test]
    fn a_hidden_button_cannot_be_clicked() {
        let mut w = window();
        // The Store search button's rectangle, while the Apps page is showing.
        assert_eq!(w.scene.button_at(760, 110), None);
        w.scene.show_page(1);
        assert_eq!(w.scene.button_at(760, 110), Some(w.store_button));
    }

    #[test]
    fn typing_goes_to_the_field_that_has_the_focus_and_nowhere_else() {
        let mut w = window();
        w.scene.show_page(2);
        assert!(!w.scene.type_char('1'), "nothing has the focus yet");
        w.scene.focus(w.settings_field);
        assert!(w.scene.type_char('5'));
        assert!(!w.scene.type_char('x'), "a number field refuses letters");
        assert!(w.scene.type_char('0'));
        assert_eq!(w.scene.field_value(w.settings_field), "50");
        assert!(w.scene.backspace());
        assert_eq!(w.scene.field_value(w.settings_field), "5");
    }

    #[test]
    fn a_field_stops_at_its_limit() {
        let mut w = window();
        w.scene.show_page(1);
        w.scene.focus(w.store_field);
        for _ in 0..FIELD_LIMIT + 10 {
            w.scene.type_char('a');
        }
        assert_eq!(w.scene.field_value(w.store_field).chars().count(), FIELD_LIMIT);
    }

    #[test]
    fn enter_runs_the_field_s_action() {
        let mut w = window();
        w.scene.show_page(1);
        w.scene.focus(w.store_field);
        assert_eq!(w.scene.focused_action(), Some(w.store_button));
        w.scene.show_page(2);
        w.scene.focus(w.settings_field);
        assert_eq!(w.scene.focused_action(), None);
    }

    #[test]
    fn the_header_is_not_a_row_and_scrolling_stops_at_the_last_one() {
        let mut w = window();
        w.scene.show_page(0);
        w.scene.set_rows(w.apps_table, (0..40).map(|n| vec![format!("row {n}")]).collect());
        // 516 tall table, 34 header, 30 rows: 16 rows fit.
        w.scene.select_row(w.apps_table, 104 + 10, 34, 30);
        assert_eq!(w.scene.selected(w.apps_table), None, "a click in the header picks nothing");
        w.scene.select_row(w.apps_table, 104 + 34 + 5, 34, 30);
        assert_eq!(w.scene.selected(w.apps_table), Some(0));
        w.scene.scroll(w.apps_table, 100, 34, 30);
        assert_eq!(w.scene.scroll_of(w.apps_table), 24, "40 rows less the 16 that fit");
    }

    #[test]
    fn clicks_come_back_one_at_a_time() {
        let mut w = window();
        w.scene.push_click(7);
        w.scene.push_click(9);
        assert_eq!(w.scene.take_click(), Some(9));
        assert_eq!(w.scene.take_click(), Some(7));
        assert_eq!(w.scene.take_click(), None);
    }

    #[test]
    fn the_counts_are_of_what_is_showing() {
        let mut w = window();
        let (lines, buttons, fields, tables) = w.scene.counts();
        assert_eq!((lines, buttons, fields, tables), (0, 7, 0, 1));
        w.scene.show_page(1);
        let (_, buttons, fields, tables) = w.scene.counts();
        assert_eq!((buttons, fields, tables), (8, 1, 1));
    }
}
