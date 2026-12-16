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


#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum View {
    Apps,
    Store,
    Settings,
    Updates,
    Notifications,
    About,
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
    /// Which page is showing, so the notification poll only runs where it is being read.
    pub showing: std::cell::Cell<View>,
    /// How far the image download has got: bytes written, and the total when the server said.
    pub image_progress: std::sync::Arc<std::sync::Mutex<(u64, u64)>>,
    /// The same for the engine, which is tens of megabytes rather than gigabytes but still long
    /// enough that a silent window reads as a hang. Only one of the two runs at a time.
    pub engine_progress: std::sync::Arc<std::sync::Mutex<(u64, u64)>>,
    /// Whether the person has already been told the guest is not answering.
    pub complained: std::cell::Cell<bool>,
    /// Whether the guest was starting on the previous tick, so the sentence that says how long
    /// the boot took is written once rather than on every tick.
    pub was_starting: std::cell::Cell<bool>,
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
    pub nav_apps: u32,
    pub nav_store: u32,
    pub nav_settings: u32,
    pub nav_updates: u32,
    pub nav_notifications: u32,
    pub nav_about: u32,

    pub heading_apps: u32,
    pub txt_app_count: u32,
    pub txt_apps_note: u32,
    pub apps_list: u32,
    pub btn_add_apk: u32,
    pub btn_open_app: u32,
    pub btn_own_window: u32,
    /// The APK behind each row, in row order.
    pub app_paths: std::cell::RefCell<Vec<PathBuf>>,

    pub heading_store: u32,
    pub txt_store_note: u32,
    pub txt_store_search: u32,
    pub btn_store_search: u32,
    pub btn_store_import: u32,
    pub store_list: u32,
    pub txt_store_status: u32,
    pub btn_store_install: u32,

    pub heading_settings: u32,
    pub txt_settings_note: u32,
    pub lbl_memory: u32,
    pub txt_memory: u32,
    pub lbl_cores: u32,
    pub txt_cores: u32,
    pub lbl_port: u32,
    pub txt_port: u32,
    pub btn_save_settings: u32,
    pub txt_settings_status: u32,
    pub txt_settings_hint: u32,

    pub heading_updates: u32,
    pub txt_updates_note: u32,
    pub txt_clipboard: u32,
    pub txt_installed: u32,
    pub txt_offered: u32,
    pub btn_check_engine: u32,
    pub heading_notifications: u32,
    pub txt_notifications_note: u32,
    /// The notification lines, top to bottom.
    pub notification_lines: Vec<u32>,
    pub btn_get_image: u32,
    pub btn_check_all: u32,
    /// The six steps the self-check writes: name, verdict and detail for each, top to bottom.
    pub check_lines: Vec<(u32, u32, u32)>,

    pub heading_about: u32,
    pub about_body: u32,
    pub btn_repo: u32,

    pub engine_label: u32,
    pub footer_engine: u32,
    pub footer_image: u32,
    pub footer_mode: u32,
    pub footer_guest: u32,
    pub btn_start: u32,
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
            // An APK can be dropped straight on the window: Explorer hands it over as a file drop.
            .accept_files(true)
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
        let notifications_page = 4u8;
        let about_page = 5u8;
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

        // Buttons are drawn by the window too, and report a click by id.
        let button = |page: u8, text: &str, rect: (i32, i32, i32, i32), role: crate::theme::Role| {
            crate::theme::button(page, rect, text, role)
        };
        // A sidebar entry knows the page it goes to, so the window can work out which one is lit
        // from the page that is showing rather than from a flag set somewhere else.
        let nav = |page: u8, text: &str, y: i32| crate::theme::nav(page, (16, y, 208, 34), text);
        let nav_apps = nav(apps_page, "Apps", 96);
        let nav_store = nav(store_page, "Store", 138);
        let nav_settings = nav(settings_page, "Settings", 180);
        let nav_updates = nav(updates_page, "Updates", 222);
        let nav_notifications = nav(notifications_page, "Notifications", 264);
        let nav_about = nav(about_page, "About", 306);

        // ---- Apps -------------------------------------------------------
        let heading_apps = line(apps_page, "Your apps", CONTENT_X, 20, 320, 34, crate::theme::Style::Title);
        let txt_app_count =
            line(apps_page, "0 APKs in the folder", CONTENT_X + 140, 36, 220, 18, crate::theme::Style::Quiet);
        let txt_apps_note = line(
            apps_page,
            "Every APK you drop in the apks folder appears here. There is no compatibility list.",
            CONTENT_X,
            74,
            CONTENT_W,
            18,
            crate::theme::Style::Quiet,
        );
        let apps_list = crate::theme::table(
            apps_page,
            (
                layout::APPS_LIST.x,
                layout::APPS_LIST.y,
                layout::APPS_LIST.w,
                layout::APPS_LIST.h,
            ),
            &[("App", 250), ("Version", 90), ("Package", 240), ("File", 200)],
        );

        let btn_add_apk = button(
            apps_page,
            "+  Add APK",
            (layout::ADD_APK.x, layout::ADD_APK.y, layout::ADD_APK.w, layout::ADD_APK.h),
            crate::theme::Role::Quiet,
        );

        let btn_open_app = button(
            apps_page,
            "Open in Android",
            (layout::OPEN_APP.x, layout::OPEN_APP.y, layout::OPEN_APP.w, layout::OPEN_APP.h),
            crate::theme::Role::Quiet,
        );

        let btn_own_window = button(
            apps_page,
            "Own window",
            (layout::OWN_WINDOW.x, layout::OWN_WINDOW.y, layout::OWN_WINDOW.w, layout::OWN_WINDOW.h),
            crate::theme::Role::Quiet,
        );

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
        let btn_store_search = button(
            store_page,
            "Search",
            (CONTENT_X + 470, 104, 100, 32),
            crate::theme::Role::Quiet,
        );
        let txt_store_search = crate::theme::field(
            store_page,
            (CONTENT_X, 104, 460, 32),
            "",
            false,
            Some(btn_store_search),
        );
        let btn_store_import = button(
            store_page,
            "Load catalogue",
            (CONTENT_X + 580, 104, 170, 32),
            crate::theme::Role::Quiet,
        );

        let store_list = crate::theme::table(
            store_page,
            (
                layout::STORE_LIST.x,
                layout::STORE_LIST.y,
                layout::STORE_LIST.w,
                layout::STORE_LIST.h,
            ),
            &[("App", 240), ("Version", 90), ("Size", 80), ("What happens", 370)],
        );

        let txt_store_status = line(
            store_page,
            "Load the catalogue to start. It comes from f-droid.org and is kept beside the app.",
            layout::STORE_STATUS.x,
            layout::STORE_STATUS.y,
            layout::STORE_STATUS.w,
            layout::STORE_STATUS.h,
            crate::theme::Style::Quiet,
        );
        let btn_store_install = button(
            store_page,
            "Install",
            (
                layout::STORE_INSTALL.x,
                layout::STORE_INSTALL.y,
                layout::STORE_INSTALL.w,
                layout::STORE_INSTALL.h,
            ),
            crate::theme::Role::Quiet,
        );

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
        let txt_memory =
            crate::theme::field(settings_page, (CONTENT_X + 180, 112, 150, 30), "", true, None);
        let txt_cores =
            crate::theme::field(settings_page, (CONTENT_X + 180, 152, 150, 30), "", true, None);
        let txt_port =
            crate::theme::field(settings_page, (CONTENT_X + 180, 192, 150, 30), "", true, None);
        let btn_save_settings = button(
            settings_page,
            "Save",
            (CONTENT_X, 244, 110, 34),
            crate::theme::Role::Quiet,
        );
        let txt_settings_status =
            line(settings_page, "", CONTENT_X, 296, 520, 18, crate::theme::Style::Body);
        let txt_settings_hint =
            line(settings_page, "", CONTENT_X, 322, 620, 18, crate::theme::Style::Quiet);

        // ---- Updates ----------------------------------------------------
        let heading_updates =
            line(updates_page, "Updates", CONTENT_X, 20, 320, 34, crate::theme::Style::Title);
        let txt_updates_note = line(
            updates_page,
            "The engine is the emulator folder. This page says what is installed and what is offered.",
            CONTENT_X,
            74,
            CONTENT_W,
            18,
            crate::theme::Style::Quiet,
        );
        let txt_clipboard = line(
            updates_page,
            "Copy in Windows, click this window and press Ctrl+V: the text is typed into the app in front in Android.",
            CONTENT_X,
            96,
            CONTENT_W,
            18,
            crate::theme::Style::Quiet,
        );
        let txt_installed =
            line(updates_page, "Installed: nothing yet", CONTENT_X, 118, 620, 18, crate::theme::Style::Body);
        let txt_offered =
            line(updates_page, "Offered: reading...", CONTENT_X, 146, 620, 18, crate::theme::Style::Quiet);
        let btn_check_engine = button(
            updates_page,
            "Get or repair the engine",
            (
                layout::CHECK_ENGINE.x,
                layout::CHECK_ENGINE.y,
                layout::CHECK_ENGINE.w,
                layout::CHECK_ENGINE.h,
            ),
            crate::theme::Role::Quiet,
        );
        // A second row rather than a third button beside the first: the engine button is the one
        // pressed first, and it keeps the row it was approved on.
        let btn_get_image = button(
            updates_page,
            "Get the Android image",
            (layout::GET_IMAGE.x, layout::GET_IMAGE.y, layout::GET_IMAGE.w, layout::GET_IMAGE.h),
            crate::theme::Role::Quiet,
        );
        let btn_check_all = button(
            updates_page,
            "Check everything",
            (layout::CHECK_ALL.x, layout::CHECK_ALL.y, layout::CHECK_ALL.w, layout::CHECK_ALL.h),
            crate::theme::Role::Quiet,
        );
        let mut check_lines = Vec::with_capacity(layout::CHECK_COUNT);
        for index in 0..layout::CHECK_COUNT {
            let top = layout::STEP_Y + index as i32 * layout::STEP_H;
            let name = line(
                updates_page,
                "",
                layout::STEP_NAME.x,
                top,
                layout::STEP_NAME.w,
                layout::STEP_NAME.h,
                crate::theme::Style::Quiet,
            );
            let verdict = line(
                updates_page,
                "",
                layout::STEP_VERDICT.x,
                top,
                layout::STEP_VERDICT.w,
                layout::STEP_VERDICT.h,
                crate::theme::Style::Quiet,
            );
            // A paragraph wraps inside its column, so a long detail never leaves the page.
            let detail = line(
                updates_page,
                "",
                layout::STEP_DETAIL.x,
                top,
                layout::STEP_DETAIL.w,
                layout::STEP_DETAIL.h,
                crate::theme::Style::Paragraph,
            );
            check_lines.push((name, verdict, detail));
        }

        // ---- Notifications ----------------------------------------------
        let heading_notifications =
            line(notifications_page, "Notifications", CONTENT_X, 20, 320, 34, crate::theme::Style::Title);
        let txt_notifications_note = line(
            notifications_page,
            "What Android is showing, read with adb every five seconds. A notification that appears and clears between reads is missed.",
            CONTENT_X,
            74,
            CONTENT_W,
            40,
            crate::theme::Style::Paragraph,
        );
        let mut notification_lines = Vec::with_capacity(layout::NOTICE_COUNT);
        for index in 0..layout::NOTICE_COUNT {
            notification_lines.push(line(
                notifications_page,
                "",
                CONTENT_X,
                layout::NOTICE_Y + index as i32 * layout::NOTICE_H,
                CONTENT_W,
                layout::NOTICE_H,
                crate::theme::Style::Quiet,
            ));
        }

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
        let btn_repo = button(
            about_page,
            "Open the project page",
            (CONTENT_X, 244, 210, 34),
            crate::theme::Role::Quiet,
        );

        // ---- Footer -----------------------------------------------------
        let engine_label =
            line(everywhere, "Backend: -", CONTENT_X, 622, 720, 18, crate::theme::Style::Quiet);
        let fact = |text: &str, rect: layout::Rect| {
            line(everywhere, text, rect.x, rect.y, rect.w, rect.h, crate::theme::Style::Quiet)
        };
        let footer_engine = fact("Engine: not installed", layout::FOOTER_ENGINE);
        let footer_image = fact("Image: not found", layout::FOOTER_IMAGE);
        let footer_mode = fact("Mode: software", layout::FOOTER_MODE);
        let footer_guest = fact("Android is not running", layout::FOOTER_GUEST);
        // The one primary action in the window: it is the reason the app exists.
        let btn_start = button(
            everywhere,
            "Start Android",
            (
                layout::START_BUTTON.x,
                layout::START_BUTTON.y,
                layout::START_BUTTON.w,
                layout::START_BUTTON.h,
            ),
            crate::theme::Role::Primary,
        );

        let mut ticker = nwg::AnimationTimer::default();
        nwg::AnimationTimer::builder()
            .parent(&window)
            .interval(std::time::Duration::from_secs(5))
            .active(true)
            .build(&mut ticker)
            .expect("ticker");

        Dock {
            showing: std::cell::Cell::new(View::Apps),
            was_starting: std::cell::Cell::new(false),
            image_progress: std::sync::Arc::new(std::sync::Mutex::new((0, 0))),
            engine_progress: std::sync::Arc::new(std::sync::Mutex::new((0, 0))),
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
            nav_notifications,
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
            txt_clipboard,
            txt_installed,
            txt_offered,
            btn_check_engine,
            heading_notifications,
            txt_notifications_note,
            notification_lines,
            btn_get_image,
            btn_check_all,
            check_lines,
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

