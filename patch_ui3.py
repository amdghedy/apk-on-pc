def patch(path, pairs):
    s = open(path).read()
    for old, new in pairs:
        assert old in s, (path, old[:90])
        s = s.replace(old, new, 1)
    open(path, 'w').write(s)
    print('patched', path)


# ---------------------------------------------------------------- layout: the second row and the check lines
patch('rust/crates/droiddock-layout/src/lib.rs', [
("""pub const OWN_WINDOW: Rect = Rect::new(OPEN_APP.x - 146, OPEN_APP.y, 136, ADD_APK.h);""",
 """pub const OWN_WINDOW: Rect = Rect::new(OPEN_APP.x - 146, OPEN_APP.y, 136, ADD_APK.h);

/// The Updates page. The engine button keeps its own row, exactly as it was approved.
pub const CHECK_ENGINE: Rect = Rect::new(CONTENT_X, 186, 220, 34);
/// Under it: the image and the check, side by side.
pub const GET_IMAGE: Rect = Rect::new(CONTENT_X, 232, 200, 34);
pub const CHECK_ALL: Rect = Rect::new(CONTENT_X + 210, 232, 160, 34);
/// The six lines the check writes, and the sentence under them.
pub const CHECK_LINES_Y: i32 = 280;
pub const CHECK_LINE_H: i32 = 18;
pub const CHECK_COUNT: usize = 6;
pub const CHECK_SUMMARY: Rect = Rect::new(CONTENT_X, 396, 700, 44);"""),

("""    rects.push(("own window", OWN_WINDOW));
    rects
}""",
 """    rects.push(("own window", OWN_WINDOW));
    rects.push(("check engine", CHECK_ENGINE));
    rects.push(("get image", GET_IMAGE));
    rects.push(("check all", CHECK_ALL));
    rects.push(("check summary", CHECK_SUMMARY));
    rects
}"""),
])

# ---------------------------------------------------------------- ui: the two buttons and the six lines
patch('rust/crates/droiddock-app/src/ui.rs', [
("""        let btn_check_engine = button(
            updates_page,
            "Get or repair the engine",
            (CONTENT_X, 186, 220, 34),
            crate::theme::Role::Quiet,
        );
        let update_status =
            line(updates_page, "", CONTENT_X, 238, 700, 44, crate::theme::Style::Paragraph);""",
 """        let btn_check_engine = button(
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
        // he presses first and it keeps the row it was approved on.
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
            check_lines.push(line(
                updates_page,
                "",
                CONTENT_X,
                layout::CHECK_LINES_Y + index as i32 * layout::CHECK_LINE_H,
                780,
                layout::CHECK_LINE_H,
                crate::theme::Style::Quiet,
            ));
        }
        let update_status = line(
            updates_page,
            "",
            layout::CHECK_SUMMARY.x,
            layout::CHECK_SUMMARY.y,
            layout::CHECK_SUMMARY.w,
            layout::CHECK_SUMMARY.h,
            crate::theme::Style::Paragraph,
        );"""),

("""    pub update_status: u32,""",
 """    pub btn_get_image: u32,
    pub btn_check_all: u32,
    /// The six lines the self-check writes, top to bottom.
    pub check_lines: Vec<u32>,
    pub update_status: u32,"""),

("""            update_status,""",
 """            btn_get_image,
            btn_check_all,
            check_lines,
            update_status,"""),
])
