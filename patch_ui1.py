import re

def patch(path, pairs):
    s = open(path).read()
    for old, new in pairs:
        assert old in s, (path, old[:90])
        s = s.replace(old, new, 1)
    open(path, 'w').write(s)
    print('patched', path)


patch('rust/crates/droiddock-app/src/ui.rs', [
# 1. the Updates page goes back to the accepted words
("""            "The engine is the emulator folder, and adb is how apps get in and out of it. This page says what is installed and what the repository offers.",""",
 """            "The engine is the emulator folder. This page says what is installed and what the repository offers.","""),
("""            "Get or repair the engine and adb",""",
 """            "Get or repair the engine","""),

# 2. the Ctrl+V line, on the Updates page beside the engine sentence, in the gap between the
#    note (74-92) and Installed (118)
("""        let txt_installed =""",
 """        let txt_clipboard = line(
            updates_page,
            "Copy in Windows, click this window and press Ctrl+V: the text is typed into the app in front in Android.",
            CONTENT_X,
            96,
            CONTENT_W,
            18,
            crate::theme::Style::Quiet,
        );
        let txt_installed ="""),

# 3. About goes back to what it said: the clipboard line does not live there
("""             Apps come from the F-Droid catalogue and nowhere else. Anything not in it opens the \\
             vendor's own page in your browser instead.\\r\\n\\r\\n\\
             Text comes across one way only. Copy in Windows, click this window and press Ctrl+V, \\
             and the text is typed into the app that is in front inside Android. The other \\
             direction is not possible: Android 10 and later let nothing outside Android read its \\
             clipboard unless it is the app in front or the keyboard.\\r\\n\\r\\n\\
             Anything that goes wrong is written to RunAPKPC-error.log beside the exe.", """,
 """             Apps come from the F-Droid catalogue and nowhere else. Anything not in it opens the \\
             vendor's own page in your browser instead.\\r\\n\\r\\n\\
             Anything that goes wrong is written to RunAPKPC-error.log beside the exe.", """),
])

# the new Updates line has to reach the Dock struct so nothing is left unused
s = open('rust/crates/droiddock-app/src/ui.rs').read()
s = s.replace("""    pub txt_installed: u32,""", """    pub txt_clipboard: u32,
    pub txt_installed: u32,""", 1)
s = s.replace("""            txt_installed,""", """            txt_clipboard,
            txt_installed,""", 1)
# the apps page note becomes a field so the hint can replace it while Android runs
s = s.replace("""    pub txt_installed: u32,""", """    pub txt_apps_note: u32,
    pub txt_installed: u32,""", 1)
s = s.replace("""            txt_clipboard,""", """            txt_apps_note,
            txt_clipboard,""", 1)
open('rust/crates/droiddock-app/src/ui.rs', 'w').write(s)
print('ui fields added')

# 4. Installed: says something when there is nothing to say
patch('rust/crates/droiddock-app/src/main.rs', [
("""        crate::theme::set_text(self.txt_installed, &format!("Installed: {}", report.version));""",
 """        crate::theme::set_text(
            self.txt_installed,
            if report.version.trim().is_empty() {
                "Installed: nothing yet"
            } else {
                &format!("Installed: {}", report.version)
            },
        );"""),

# 5. the hint under the apps table: the note line carries it while Android is running
("""        crate::theme::set_text(self.footer_guest, if running {""",
 """        // The one line on the Apps page is the natural place for the paste hint: the table fills
        // everything down to the footer, so a line under it would have to move the layout.
        crate::theme::set_text(
            self.txt_apps_note,
            if running {
                "Copy in Windows, click this window and press Ctrl+V to type it into the app in front in Android."
            } else {
                "Every APK you drop in the apks folder appears here. There is no compatibility list."
            },
        );
        crate::theme::set_text(self.footer_guest, if running {"""),
])
