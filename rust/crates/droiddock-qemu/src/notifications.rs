//! What Android is showing as notifications, read through adb.
//!
//! No helper and no permission: Android's shell is allowed to dump notification state, so
//! `adb shell dumpsys notification --noredact` prints the active records with their text. That is
//! a debug dump rather than an interface, and its shape is not a contract, so everything here is
//! parsed defensively: a dump that does not look like notifications is an error with a sentence,
//! never an empty list. An empty list would say "nothing has happened", which is a different claim
//! from "I could not look".

pub use droiddock_core::engine::Notice;

/// The most notifications worth showing at once.
pub const SHOWN: usize = 6;

/// Read the notification records out of a `dumpsys notification` dump.
pub fn parse(dump: &str) -> Result<Vec<Notice>, String> {
    const MARK: &str = "NotificationRecord(";
    if !dump.contains(MARK) {
        return Err(String::from(
            "notifications could not be read from this Android: its dump had no notification records in it",
        ));
    }

    let mut found: Vec<Notice> = Vec::new();
    for block in dump.split(MARK).skip(1) {
        // A record ends where the next one starts, and never runs past its own block.
        let block = match block.find("NotificationRecord(") {
            Some(end) => &block[..end],
            None => block,
        };
        let Some(package) = field(block, "pkg=") else {
            continue;
        };
        if package.is_empty() || package == "android" {
            continue;
        }
        let title = quoted(block, "android.title=").unwrap_or_default();
        let text = quoted(block, "android.text=").unwrap_or_default();
        let notice = Notice { package, title, text };
        if found.iter().any(|seen| seen.package == notice.package
            && seen.title == notice.title
            && seen.text == notice.text)
        {
            continue;
        }
        found.push(notice);
        if found.len() >= SHOWN {
            break;
        }
    }

    if found.is_empty() {
        return Err(String::from(
            "notifications could not be read from this Android: its dump had records but none this app could make sense of",
        ));
    }
    Ok(found)
}

/// A bare `name=value` field, up to the next space.
fn field(block: &str, name: &str) -> Option<String> {
    let start = block.find(name)? + name.len();
    let rest = &block[start..];
    let end = rest
        .find(|character: char| character.is_whitespace() || character == ':' || character == ')')
        .unwrap_or(rest.len());
    Some(rest[..end].trim().to_string())
}

/// A field whose value is printed as `String (the text)` or `CharSequence (the text)`, which is how
/// the dump writes the parts of a notification a person actually reads.
fn quoted(block: &str, name: &str) -> Option<String> {
    let start = block.find(name)? + name.len();
    let rest = block[start..].trim_start();
    let rest = rest
        .strip_prefix("String (")
        .or_else(|| rest.strip_prefix("CharSequence ("))
        .or_else(|| rest.strip_prefix("SpannableString ("))?;
    let end = rest.find(')')?;
    let value = rest[..end].trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shaped like the dump of a modern Android: a list of records, each with its extras.
    const DUMP: &str = r#"
Current Notification Manager state:
  Notification List:
    NotificationRecord(0a1b2c3d: pkg=com.android.chrome user=UserHandle{0} id=1 tag=null key=0|com.android.chrome|1|null|10123: Notification(channel=tabs pri=0 contentView=null vibrate=null sound=null defaults=0x0 flags=0x0 color=0x00000000 vis=PRIVATE))
      uid=10123 userId=0
      extras={
        android.title=String (Chrome)
        android.text=String (2 tabs open)
      }
    NotificationRecord(0e4f5a6b: pkg=org.fdroid.fdroid user=UserHandle{0} id=7 tag=null key=0|org.fdroid.fdroid|7|null|10150: Notification(channel=updates pri=0 contentView=null vibrate=null sound=null defaults=0x0 flags=0x0 color=0x00000000 vis=PRIVATE))
      extras={
        android.title=String (F-Droid)
        android.text=String (3 updates available)
      }
  Zen mode: off
"#;

    #[test]
    fn the_apps_and_their_text_come_out_of_a_real_shaped_dump() {
        let notices = parse(DUMP).expect("it should parse");
        assert_eq!(notices.len(), 2);
        assert_eq!(notices[0].package, "com.android.chrome");
        assert_eq!(notices[0].title, "Chrome");
        assert_eq!(notices[0].text, "2 tabs open");
        assert_eq!(notices[1].line(), "fdroid: F-Droid - 3 updates available");
    }

    #[test]
    fn a_dump_with_no_records_is_an_error_and_not_an_empty_list() {
        let error = parse("Current Notification Manager state:\n  Notification List:\n").unwrap_err();
        assert!(error.contains("could not be read"), "{error}");
    }

    #[test]
    fn a_dump_whose_shape_changed_is_an_error_rather_than_a_guess() {
        let error = parse("NotificationRecord(something entirely different)").unwrap_err();
        assert!(error.contains("none this app could make sense of"), "{error}");
    }

    #[test]
    fn a_notification_with_only_a_title_still_reads_sensibly() {
        let dump = "NotificationRecord(0x1: pkg=com.example.app id=2: Notification(...))\n\
                    extras={\n android.title=String (Reminder)\n}\n";
        let notices = parse(dump).expect("it should parse");
        assert_eq!(notices[0].line(), "app: Reminder");
    }
}
