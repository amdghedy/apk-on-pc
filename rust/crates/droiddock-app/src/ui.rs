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

#[allow(dead_code)]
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

    // Ids of drawn text. The brand never changes; it is kept for completeness.
    #[allow(dead_code)]
    side_name: u32,
    #[allow(dead_code)]
    side_sub: u32,
    #[allow(dead_code)]
    side_engine_caption: u32,
    pub side_engine_state: u32,
    pub nav_apps: nwg::Button,
    pub nav_store: nwg::Button,
    pub nav_settings: nwg::Button,
    pub nav_updates: nwg::Button,
    pub nav_about: nwg::Button,

    pub heading_apps: u32,
    pub txt_app_count: u32,
    pub txt_apps_note: u32,
    pub apps_list: nwg::ListView,
    pub btn_add_apk: nwg::Button,
    pub btn_open_app: nwg::Button,
    pub btn_own_window: nwg::Button,
    /// The APK behind each row, in row order.
    pub app_paths: std::cell::RefCell<Vec<PathBuf>>,

    pub heading_store: u32,
    pub txt_store_note: u32,
    pub txt_store_search: nwg::TextBox,
    pub btn_store_search: nwg::Button,
    pub btn_store_import: nwg::Button,
    pub store_list: nwg::ListView,
    pub txt_store_status: u32,
    pub btn_store_install: nwg::Button,

    pub heading_settings: u32,
    pub txt_settings_note: u32,
    pub lbl_memory: u32,
    pub txt_memory: nwg::TextBox,
    pub lbl_cores: u32,
    pub txt_cores: nwg::TextBox,
    pub lbl_port: u32,
    pub txt_port: nwg::TextBox,
    pub btn_save_settings: nwg::Button,
    pub txt_settings_status: u32,
    pub txt_settings_hint: u32,

    pub heading_updates: u32,
    pub txt_updates_note: u32,
    pub txt_installed: u32,
    pub txt_offered: u32,
    pub btn_check_engine: nwg::Button,
    pub update_status: u32,

    pub heading_about: u32,
    pub about_body: u32,
    pub btn_repo: nwg::Button,

    pub engine_label: u32,
    pub footer_engine: u32,
    pub footer_image: u32,
    pub footer_mode: u32,
    pub footer_guest: u32,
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

        // Text is drawn by the window itself (see theme.rs). Each line belongs to a page; the
        // sidebar and the footer belong to every page.
        let apps_page = 0u8;
        let store_page = 1u8;
        let settings_page = 2u8;
        let updates_page = 3u8;
        let about_page = 4u8;
        let everywhere = crate::theme::EVERY;
        let line = |page: u8, body: &str, x: i32, y: i32, w: i32, h: i32, style: crate::theme::Style| {
            crate::theme::text(page, (x, y, w, h), body, style)
        };
        let _ = &fonts;

        let side_name = line(everywhere, "Run APKPC", 20, 18, 210, 30, crate::theme::Style::Brand);
        let side_sub = line(
            everywhere,
            "Android apps, in their own windows",
            20,
            50,
            210,
            18,
            crate::theme::Style::Quiet,
        );
        let side_engine_caption =
            line(everywhere, "ANDROID ENGINE", 20, 574, 210, 16, crate::theme::Style::Quiet);
        let side_engine_state =
            line(everywhere, "checking", 20, 594, 210, 22, crate::theme::Style::Body);

        let nav = |text: &str, y: i32| {
            let mut control = nwg::Button::default();
            nwg::Button::builder()
                .flags(crate::theme::owner_drawn())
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
        for button in [&nav_apps, &nav_store, &nav_settings, &nav_updates, &nav_about] {
            crate::theme::set_role(&button.handle, crate::theme::Role::Nav);
        }

        // ---- Apps -------------------------------------------------------
        let heading_apps = line(apps_page, "Your apps", CONTENT_X, 20, 320, 34, crate::theme::Style::Title);
        let txt_app_count =
            line(apps_page, "0 installed", CONTENT_X + 140, 36, 200, 18, crate::theme::Style::Quiet);
        let txt_apps_note = line(
            apps_page,
            "Every APK you drop in the apks folder appears here. There is no compatibility list.",
            CONTENT_X,
            74,
            CONTENT_W,
            18,
            crate::theme::Style::Quiet,
        );
        let mut apps_list = nwg::ListView::default();
        nwg::ListView::builder()
            .parent(&window)
            .position(layout::APPS_LIST.as_position())
            .size(layout::APPS_LIST.as_size())
            .list_style(nwg::ListViewStyle::Detailed)
            .ex_flags(nwg::ListViewExFlags::FULL_ROW_SELECT)
            .build(&mut apps_list)
            .expect("apps list");
        apps_list.insert_column(column(250, "App"));
        apps_list.insert_column(column(90, "Version"));
        apps_list.insert_column(column(240, "Package"));
        apps_list.insert_column(column(200, "File"));
        paint_table(&apps_list);

        let mut btn_add_apk = nwg::Button::default();
        nwg::Button::builder()
            .flags(crate::theme::owner_drawn())
            .text("+  Add APK")
            .parent(&window)
            .position(layout::ADD_APK.as_position())
            .size(layout::ADD_APK.as_size())
            .font(Some(&fonts[0]))
            .build(&mut btn_add_apk)
            .expect("add apk");

        let mut btn_open_app = nwg::Button::default();
        nwg::Button::builder()
            .flags(crate::theme::owner_drawn())
            .text("Open in Android")
            .parent(&window)
            .position((layout::ADD_APK.x - 130, layout::ADD_APK.y))
            .size((120, layout::ADD_APK.h))
            .font(Some(&fonts[0]))
            .build(&mut btn_open_app)
            .expect("open app");

        let mut btn_own_window = nwg::Button::default();
        nwg::Button::builder()
            .flags(crate::theme::owner_drawn())
            .text("Own window")
            .parent(&window)
            .position(layout::OWN_WINDOW.as_position())
            .size(layout::OWN_WINDOW.as_size())
            .font(Some(&fonts[0]))
            .build(&mut btn_own_window)
            .expect("own window");

        // ---- Store ------------------------------------------------------
        let heading_store = line(store_page, "Store", CONTENT_X, 20, 320, 34, crate::theme::Style::Title);
        let txt_store_note = line(
            store_page,
            "Apps from F-Droid, which are free software and can be redistributed. Nothing here needs an account.",
            CONTENT_X,
            74,
            CONTENT_W,
            18,
            crate::theme::Style::Quiet,
        );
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
            .flags(crate::theme::owner_drawn())
            .text("Search")
            .parent(&window)
            .position((CONTENT_X + 470, 104))
            .size((100, 32))
            .font(Some(&fonts[0]))
            .build(&mut btn_store_search)
            .expect("search");
        let mut btn_store_import = nwg::Button::default();
        nwg::Button::builder()
            .flags(crate::theme::owner_drawn())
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
        store_list.insert_column(column(240, "App"));
        store_list.insert_column(column(90, "Version"));
        store_list.insert_column(column(80, "Size"));
        store_list.insert_column(column(370, "What happens"));
        paint_table(&store_list);

        let txt_store_status = line(
            store_page,
            "Load the catalogue to start. It comes from f-droid.org and is kept beside the app.",
            layout::STORE_STATUS.x,
            layout::STORE_STATUS.y,
            layout::STORE_STATUS.w,
            layout::STORE_STATUS.h,
            crate::theme::Style::Quiet,
        );
        let mut btn_store_install = nwg::Button::default();
        nwg::Button::builder()
            .flags(crate::theme::owner_drawn())
            .text("Install")
            .parent(&window)
            .position(layout::STORE_INSTALL.as_position())
            .size(layout::STORE_INSTALL.as_size())
            .font(Some(&fonts[0]))
            .build(&mut btn_store_install)
            .expect("install");

        // ---- Settings ---------------------------------------------------
        let heading_settings =
            line(settings_page, "Settings", CONTENT_X, 20, 320, 34, crate::theme::Style::Title);
        let txt_settings_note = line(
            settings_page,
            "These are the numbers the engine passes to the emulator. They are written into engine\\config.txt.",
            CONTENT_X,
            74,
            CONTENT_W,
            18,
            crate::theme::Style::Quiet,
        );
        let lbl_memory = line(settings_page, "Memory (MB)", CONTENT_X, 118, 160, 18, crate::theme::Style::Body);
        let lbl_cores = line(settings_page, "CPU cores", CONTENT_X, 158, 160, 18, crate::theme::Style::Body);
        let lbl_port = line(settings_page, "adb port", CONTENT_X, 198, 160, 18, crate::theme::Style::Body);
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
            .flags(crate::theme::owner_drawn())
            .text("Save")
            .parent(&window)
            .position((CONTENT_X, 244))
            .size((110, 34))
            .font(Some(&fonts[0]))
            .build(&mut btn_save_settings)
            .expect("save");
        let txt_settings_status =
            line(settings_page, "", CONTENT_X, 296, 520, 18, crate::theme::Style::Body);
        let txt_settings_hint =
            line(settings_page, "", CONTENT_X, 322, 620, 18, crate::theme::Style::Quiet);

        // ---- Updates ----------------------------------------------------
        let heading_updates =
            line(updates_page, "Updates", CONTENT_X, 20, 320, 34, crate::theme::Style::Title);
        let txt_updates_note = line(
            updates_page,
            "The engine is the emulator folder. This page says what is installed and what the repository offers.",
            CONTENT_X,
            74,
            CONTENT_W,
            18,
            crate::theme::Style::Quiet,
        );
        let txt_installed =
            line(updates_page, "Installed: nothing yet", CONTENT_X, 118, 620, 18, crate::theme::Style::Body);
        let txt_offered =
            line(updates_page, "Offered: reading...", CONTENT_X, 146, 620, 18, crate::theme::Style::Quiet);
        let mut btn_check_engine = nwg::Button::default();
        nwg::Button::builder()
            .flags(crate::theme::owner_drawn())
            .text("Get or repair the engine")
            .parent(&window)
            .position((CONTENT_X, 186))
            .size((220, 34))
            .font(Some(&fonts[0]))
            .build(&mut btn_check_engine)
            .expect("check engine");
        let update_status =
            line(updates_page, "", CONTENT_X, 238, 700, 44, crate::theme::Style::Paragraph);

        // ---- About ------------------------------------------------------
        let heading_about = line(about_page, "About", CONTENT_X, 20, 320, 34, crate::theme::Style::Title);
        let about_body = line(
            about_page,
            "Run APKPC runs Android apps on a Windows PC, each in its own window, with nothing installed.\r\n\r\n\
             There are two ways to see an app, and both stay: Open in Android shows it inside the \
             emulator's own window, and Own window shows it in a window of its own, decoded by the \
             H.264 decoder Windows already has.\r\n\r\n\
             It carries no Android system of its own: the engine folder is an emulator you supply, \
             and every APK you open is one you own. No root, no system app, no modified image.\r\n\r\n\
             Apps come from the F-Droid catalogue and nowhere else. Anything not in it opens the \
             vendor's own page in your browser instead.\r\n\r\n\
             Anything that goes wrong is written to RunAPKPC-error.log beside the exe.",
            CONTENT_X,
            74,
            720,
            170,
            crate::theme::Style::Paragraph,
        );
        let mut btn_repo = nwg::Button::default();
        nwg::Button::builder()
            .flags(crate::theme::owner_drawn())
            .text("Open the project page")
            .parent(&window)
            .position((CONTENT_X, 244))
            .size((210, 34))
            .font(Some(&fonts[0]))
            .build(&mut btn_repo)
            .expect("repo");

        // ---- Footer -----------------------------------------------------
        let engine_label =
            line(everywhere, "Backend: -", CONTENT_X, 610, 720, 20, crate::theme::Style::Quiet);
        let fact = |text: &str, rect: layout::Rect| {
            line(everywhere, text, rect.x, rect.y, rect.w, rect.h, crate::theme::Style::Quiet)
        };
        let footer_engine = fact("Engine: not installed", layout::FOOTER_ENGINE);
        let footer_image = fact("Image: not found", layout::FOOTER_IMAGE);
        let footer_mode = fact("Mode: software", layout::FOOTER_MODE);
        let footer_guest = fact("Android is not running", layout::FOOTER_GUEST);
        let mut btn_start = nwg::Button::default();
        nwg::Button::builder()
            .flags(crate::theme::owner_drawn())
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
            about_body,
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
