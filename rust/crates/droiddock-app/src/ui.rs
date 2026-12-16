//! The window as the drawing lays it out.
//!
//! Coordinates follow app/MainWindow.xaml one for one: a 230px sidebar, five pages, a footer
//! strip with the engine facts and the Start Android button. Stock Win32 controls are used, so
//! the structure and the wording match the drawing while the palette stays native. The list views
//! are painted in the drawing's colours because that control does support it.

use droiddock_core::engine::Engine;
use droiddock_layout as layout;
use native_windows_gui as nwg;
use std::path::PathBuf;

pub const CONTENT_X: i32 = layout::CONTENT_X;
pub const CONTENT_W: i32 = layout::CONTENT_W;

const INK: [u8; 3] = [231, 234, 240];
const PAPER: [u8; 3] = [28, 34, 45];

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum View {
    Apps,
    Store,
    Settings,
    Updates,
    About,
}

pub fn cell(column: i32, text: &str) -> nwg::InsertListViewItem {
    nwg::InsertListViewItem {
        column_index: column,
        text: Some(text.to_string()),
        ..Default::default()
    }
}

fn column(width: i32, text: &str) -> nwg::InsertListViewColumn {
    nwg::InsertListViewColumn {
        width: Some(width),
        text: Some(text.to_string()),
        ..Default::default()
    }
}

pub struct Dock {
    pub window: nwg::Window,
    pub engine: Box<dyn Engine>,
    pub root: PathBuf,
    /// The catalogue and whatever the last search found. Both sit behind a cell because the
    /// window's handler only ever gets a shared reference.
    pub store: std::cell::RefCell<droiddock_store::Store>,
    pub store_hits: std::cell::RefCell<Vec<droiddock_store::App>>,
    /// Which missing pieces have already gone into the log, so a timer that ticks every second
    /// does not fill the file.
    pub noted: std::cell::RefCell<std::collections::HashSet<String>>,
    /// Whether the person has already been told the guest is not answering.
    pub complained: std::cell::Cell<bool>,
    /// Work that happens on a thread of its own, so a download never freezes the window.
    pub jobs: crate::jobs::Jobs,
    #[allow(dead_code)]
    fonts: Vec<nwg::Font>,

    // Kept alive as handles to windows the drawing has but nothing reads back.
    #[allow(dead_code)]
    side_name: nwg::Label,
    #[allow(dead_code)]
    side_sub: nwg::Label,
    #[allow(dead_code)]
    side_engine_caption: nwg::Label,
    pub side_engine_state: nwg::Label,
    pub nav_apps: nwg::Button,
    pub nav_store: nwg::Button,
    pub nav_settings: nwg::Button,
    pub nav_updates: nwg::Button,
    pub nav_about: nwg::Button,

    pub heading_apps: nwg::Label,
    pub txt_app_count: nwg::Label,
    pub txt_apps_note: nwg::Label,
    pub apps_list: nwg::ListView,
    pub btn_add_apk: nwg::Button,
    pub btn_open_app: nwg::Button,
    pub btn_own_window: nwg::Button,
    /// The APK behind each row, in row order.
    pub app_paths: std::cell::RefCell<Vec<PathBuf>>,

    pub heading_store: nwg::Label,
    pub txt_store_note: nwg::Label,
    pub txt_store_search: nwg::TextBox,
    pub btn_store_search: nwg::Button,
    pub btn_store_import: nwg::Button,
    pub store_list: nwg::ListView,
    pub txt_store_status: nwg::Label,
    pub btn_store_install: nwg::Button,

    pub heading_settings: nwg::Label,
    pub txt_settings_note: nwg::Label,
    pub lbl_memory: nwg::Label,
    pub txt_memory: nwg::TextBox,
    pub lbl_cores: nwg::Label,
    pub txt_cores: nwg::TextBox,
    pub lbl_port: nwg::Label,
    pub txt_port: nwg::TextBox,
    pub btn_save_settings: nwg::Button,
    pub txt_settings_status: nwg::Label,
    pub txt_settings_hint: nwg::Label,

    pub heading_updates: nwg::Label,
    pub txt_updates_note: nwg::Label,
    pub txt_installed: nwg::Label,
    pub txt_offered: nwg::Label,
    pub btn_check_engine: nwg::Button,
    pub update_status: nwg::Label,

    pub heading_about: nwg::Label,
    pub txt_about_body: nwg::TextBox,
    pub btn_repo: nwg::Button,

    pub engine_label: nwg::Label,
    pub footer_engine: nwg::Label,
    pub footer_image: nwg::Label,
    pub footer_mode: nwg::Label,
    pub footer_guest: nwg::Label,
    pub btn_start: nwg::Button,
    /// Wakes the window up so the guest status, and the boot timing, keep up without a click.
    #[allow(dead_code)]
    pub ticker: nwg::AnimationTimer,
}

impl Dock {
    pub fn build(engine: Box<dyn Engine>, root: PathBuf) -> Dock {
        let store_cache = root.join("store").join("index-v1.json");
        let mut window = nwg::Window::default();
        nwg::Window::builder()
            .title("Run APKPC")
            .size((1100, 720))
            .center(true)
            .build(&mut window)
            .expect("window");
        let jobs = crate::jobs::Jobs::new(&window);

        let mut fonts = Vec::new();
        let mut make_font = |size: u32, weight: u32| {
            let mut font = nwg::Font::default();
            nwg::Font::builder()
                .family("Segoe UI")
                .size(size)
                .weight(weight)
                .build(&mut font)
                .expect("font");
            fonts.push(font);
        };
        make_font(12, 400);   // body
        make_font(11, 600);   // captions and quiet lines
        make_font(20, 700);   // page titles

        let label = |text: &str, x: i32, y: i32, w: i32, h: i32, font: usize| {
            let mut control = nwg::Label::default();
            nwg::Label::builder()
                .text(text)
                .parent(&window)
                .position((x, y))
                .size((w, h))
                .background_color(Some(crate::theme::behind(x, y)))
                .font(Some(&fonts[font]))
                .build(&mut control)
                .expect("label");
            control
        };

        let quiet = |control: &nwg::Label| {
            crate::theme::set_role(&control.handle, crate::theme::Role::Muted);
        };

        let side_name = label("Run APKPC", 20, 20, 200, 30, 2);
        let side_sub = label("Android apps, in their own windows", 20, 52, 200, 18, 1);
        quiet(&side_sub);
        let side_engine_caption = label("ANDROID ENGINE", 20, 572, 200, 16, 1);
        quiet(&side_engine_caption);
        let side_engine_state = label("checking", 20, 592, 200, 22, 0);

        let nav = |text: &str, y: i32| {
            let mut control = nwg::Button::default();
            nwg::Button::builder()
                .text(text)
                .parent(&window)
                .position((16, y))
                .size((208, 34))
                .font(Some(&fonts[0]))
                .build(&mut control)
                .expect("nav");
            control
        };
        let nav_apps = nav("Apps", 96);
        let nav_store = nav("Store", 138);
        let nav_settings = nav("Settings", 180);
        let nav_updates = nav("Updates", 222);
        let nav_about = nav("About", 264);

        // ---- Apps -------------------------------------------------------
        let heading_apps = label("Your apps", CONTENT_X, 22, 320, 34, 2);
        let txt_app_count = label("0 installed", CONTENT_X + 130, 36, 180, 18, 1);
        let txt_apps_note = label(
            "Every APK you drop in the apks folder appears here. There is no compatibility list.",
            CONTENT_X,
            72,
            CONTENT_W,
            18,
            1,
        );
        quiet(&txt_app_count);
        quiet(&txt_apps_note);
        let mut apps_list = nwg::ListView::default();
        nwg::ListView::builder()
            .parent(&window)
            .position(layout::APPS_LIST.as_position())
            .size(layout::APPS_LIST.as_size())
            .list_style(nwg::ListViewStyle::Detailed)
            .ex_flags(nwg::ListViewExFlags::FULL_ROW_SELECT)
            .build(&mut apps_list)
            .expect("apps list");
        apps_list.insert_column(column(240, "App"));
        apps_list.insert_column(column(90, "Version"));
        apps_list.insert_column(column(250, "Package"));
        apps_list.insert_column(column(220, "File"));
        paint_table(&apps_list);

        let mut btn_add_apk = nwg::Button::default();
        nwg::Button::builder()
            .text("+  Add APK")
            .parent(&window)
            .position(layout::ADD_APK.as_position())
            .size(layout::ADD_APK.as_size())
            .font(Some(&fonts[0]))
            .build(&mut btn_add_apk)
            .expect("add apk");

        let mut btn_open_app = nwg::Button::default();
        nwg::Button::builder()
            .text("Open in Android")
            .parent(&window)
            .position((layout::ADD_APK.x - 130, layout::ADD_APK.y))
            .size((120, layout::ADD_APK.h))
            .font(Some(&fonts[0]))
            .build(&mut btn_open_app)
            .expect("open app");

        let mut btn_own_window = nwg::Button::default();
        nwg::Button::builder()
            .text("Own window")
            .parent(&window)
            .position(layout::OWN_WINDOW.as_position())
            .size(layout::OWN_WINDOW.as_size())
            .font(Some(&fonts[0]))
            .build(&mut btn_own_window)
            .expect("own window");

        // ---- Store ------------------------------------------------------
        let heading_store = label("Store", CONTENT_X, 22, 320, 34, 2);
        let txt_store_note = label(
            "Apps from F-Droid, which are free software and can be redistributed. Nothing here needs an account.",
            CONTENT_X,
            72,
            CONTENT_W,
            18,
            1,
        );
        quiet(&txt_store_note);
        let mut txt_store_search = nwg::TextBox::default();
        nwg::TextBox::builder()
            .parent(&window)
            .position((CONTENT_X, 104))
            .size((460, 32))
            .font(Some(&fonts[0]))
            .build(&mut txt_store_search)
            .expect("search box");
        let mut btn_store_search = nwg::Button::default();
        nwg::Button::builder()
            .text("Search")
            .parent(&window)
            .position((CONTENT_X + 470, 104))
            .size((100, 32))
            .font(Some(&fonts[0]))
            .build(&mut btn_store_search)
            .expect("search");
        let mut btn_store_import = nwg::Button::default();
        nwg::Button::builder()
            .text("Load catalogue")
            .parent(&window)
            .position((CONTENT_X + 580, 104))
            .size((170, 32))
            .font(Some(&fonts[0]))
            .build(&mut btn_store_import)
            .expect("import");

        let mut store_list = nwg::ListView::default();
        nwg::ListView::builder()
            .parent(&window)
            .position(layout::STORE_LIST.as_position())
            .size(layout::STORE_LIST.as_size())
            .list_style(nwg::ListViewStyle::Detailed)
            .ex_flags(nwg::ListViewExFlags::FULL_ROW_SELECT)
            .build(&mut store_list)
            .expect("store list");
        store_list.insert_column(column(230, "App"));
        store_list.insert_column(column(90, "Version"));
        store_list.insert_column(column(80, "Size"));
        store_list.insert_column(column(400, "What happens"));
        paint_table(&store_list);

        let txt_store_status = label(
            "Load the catalogue to start. It comes from f-droid.org and is kept beside the app.",
            layout::STORE_STATUS.x,
            layout::STORE_STATUS.y,
            layout::STORE_STATUS.w,
            layout::STORE_STATUS.h,
            1,
        );
        quiet(&txt_store_status);
        let mut btn_store_install = nwg::Button::default();
        nwg::Button::builder()
            .text("Install")
            .parent(&window)
            .position(layout::STORE_INSTALL.as_position())
            .size(layout::STORE_INSTALL.as_size())
            .font(Some(&fonts[0]))
            .build(&mut btn_store_install)
            .expect("install");

        // ---- Settings ---------------------------------------------------
        let heading_settings = label("Settings", CONTENT_X, 22, 320, 34, 2);
        let txt_settings_note = label(
            "These are the numbers the engine passes to the emulator. They are written into engine\\config.txt.",
            CONTENT_X,
            72,
            CONTENT_W,
            18,
            1,
        );
        quiet(&txt_settings_note);
        let lbl_memory = label("Memory (MB)", CONTENT_X, 116, 150, 18, 0);
        let lbl_cores = label("CPU cores", CONTENT_X, 156, 150, 18, 0);
        let lbl_port = label("adb port", CONTENT_X, 196, 150, 18, 0);
        let edit = |x: i32, y: i32| {
            let mut control = nwg::TextBox::default();
            nwg::TextBox::builder()
                .parent(&window)
                .position((x, y))
                .size((140, 26))
                .font(Some(&fonts[0]))
                .build(&mut control)
                .expect("edit");
            control
        };
        let txt_memory = edit(CONTENT_X + 180, 112);
        let txt_cores = edit(CONTENT_X + 180, 152);
        let txt_port = edit(CONTENT_X + 180, 192);
        let mut btn_save_settings = nwg::Button::default();
        nwg::Button::builder()
            .text("Save")
            .parent(&window)
            .position((CONTENT_X, 244))
            .size((110, 34))
            .font(Some(&fonts[0]))
            .build(&mut btn_save_settings)
            .expect("save");
        let txt_settings_status = label("", CONTENT_X, 296, 520, 18, 0);
        let txt_settings_hint = label("", CONTENT_X, 322, 620, 18, 1);
        quiet(&txt_settings_hint);

        // ---- Updates ----------------------------------------------------
        let heading_updates = label("Updates", CONTENT_X, 22, 320, 34, 2);
        let txt_updates_note = label(
            "The engine is the emulator folder. This page says what is installed and what the repository offers.",
            CONTENT_X,
            72,
            CONTENT_W,
            18,
            1,
        );
        quiet(&txt_updates_note);
        let txt_installed = label("Installed: nothing yet", CONTENT_X, 116, 620, 18, 0);
        let txt_offered = label("Offered: reading...", CONTENT_X, 144, 620, 18, 0);
        quiet(&txt_offered);
        let mut btn_check_engine = nwg::Button::default();
        nwg::Button::builder()
            .text("Get or repair the engine")
            .parent(&window)
            .position((CONTENT_X, 186))
            .size((220, 34))
            .font(Some(&fonts[0]))
            .build(&mut btn_check_engine)
            .expect("check engine");
        let update_status = label("", CONTENT_X, 238, 700, 40, 0);

        // ---- About ------------------------------------------------------
        let heading_about = label("About", CONTENT_X, 22, 320, 34, 2);
        let mut txt_about_body = nwg::TextBox::default();
        nwg::TextBox::builder()
            .parent(&window)
            .position((CONTENT_X, 72))
            .size((720, 150))
            .font(Some(&fonts[0]))
            .readonly(true)
            .build(&mut txt_about_body)
            .expect("about");
        txt_about_body.set_text(
            "Run APKPC runs Android apps on a Windows PC, each in its own window, with nothing installed.\r\n\r\n\
             There are two ways to see an app, and both stay: Open in Android shows it inside the \
             emulator's own window, and Own window shows it in a window of its own, decoded by the \
             H.264 decoder Windows already has.\r\n\r\n\
             It carries no Android system of its own: the engine folder is an emulator you supply, \
             and every APK you open is one you own. No root, no system app, no modified image.\r\n\r\n\
             Apps come from the F-Droid catalogue and nowhere else. Anything not in it opens the \
             vendor's own page in your browser instead.\r\n\r\n\
             Anything that goes wrong is written to RunAPKPC-error.log beside the exe.",
        );
        let mut btn_repo = nwg::Button::default();
        nwg::Button::builder()
            .text("Open the project page")
            .parent(&window)
            .position((CONTENT_X, 244))
            .size((210, 34))
            .font(Some(&fonts[0]))
            .build(&mut btn_repo)
            .expect("repo");

        // ---- Footer -----------------------------------------------------
        let engine_label = label("Backend: -", CONTENT_X, 610, 700, 20, 1);
        let fact = |text: &str, rect: layout::Rect| {
            let control = label(text, rect.x, rect.y, rect.w, rect.h, 1);
            quiet(&control);
            control
        };
        let footer_engine = fact("Engine: not installed", layout::FOOTER_ENGINE);
        let footer_image = fact("Image: not found", layout::FOOTER_IMAGE);
        let footer_mode = fact("Mode: software", layout::FOOTER_MODE);
        let footer_guest = fact("Android is not running", layout::FOOTER_GUEST);
        let mut btn_start = nwg::Button::default();
        nwg::Button::builder()
            .text("Start Android")
            .parent(&window)
            .position(layout::START_BUTTON.as_position())
            .size(layout::START_BUTTON.as_size())
            .font(Some(&fonts[1]))
            .build(&mut btn_start)
            .expect("start");
        // The one primary action in the window: it is the reason the app exists.
        crate::theme::set_role(&btn_start.handle, crate::theme::Role::Primary);

        let mut ticker = nwg::AnimationTimer::default();
        nwg::AnimationTimer::builder()
            .parent(&window)
            .interval(std::time::Duration::from_secs(5))
            .active(true)
            .build(&mut ticker)
            .expect("ticker");

        Dock {
            window,
            engine,
            root,
            fonts,
            side_name,
            side_sub,
            side_engine_caption,
            side_engine_state,
            nav_apps,
            nav_store,
            nav_settings,
            nav_updates,
            nav_about,
            heading_apps,
            txt_app_count,
            txt_apps_note,
            apps_list,
            btn_add_apk,
            btn_open_app,
            btn_own_window,
            app_paths: std::cell::RefCell::new(Vec::new()),
            heading_store,
            txt_store_note,
            txt_store_search,
            btn_store_search,
            btn_store_import,
            store_list,
            txt_store_status,
            btn_store_install,
            heading_settings,
            txt_settings_note,
            lbl_memory,
            txt_memory,
            lbl_cores,
            txt_cores,
            lbl_port,
            txt_port,
            btn_save_settings,
            txt_settings_status,
            txt_settings_hint,
            heading_updates,
            txt_updates_note,
            txt_installed,
            txt_offered,
            btn_check_engine,
            update_status,
            heading_about,
            txt_about_body,
            btn_repo,
            store: std::cell::RefCell::new(droiddock_store::Store::new(store_cache.clone())),
            store_hits: std::cell::RefCell::new(Vec::new()),
            noted: std::cell::RefCell::new(std::collections::HashSet::new()),
            complained: std::cell::Cell::new(false),
            jobs,
            engine_label,
            footer_engine,
            footer_image,
            footer_mode,
            footer_guest,
            btn_start,
            ticker,
        }
    }
}

fn paint_table(list: &nwg::ListView) {
    list.set_headers_enabled(true);
    list.set_background_color(PAPER[0], PAPER[1], PAPER[2]);
    list.set_text_color(INK[0], INK[1], INK[2]);
}
