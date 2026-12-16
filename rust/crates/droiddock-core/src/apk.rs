//! Reads package, versions, SDK levels and the launcher screen out of an APK's binary manifest.
//!
//! The format is Android's binary XML: a chunked stream with a string pool, then elements and
//! attributes whose values point into that pool. This reads the chunks it needs and ignores the
//! rest; it does not unzip the APK to disk.

use std::fmt;
use std::io::Read;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApkInfo {
    pub package: String,
    pub version_name: String,
    pub version_code: i64,
    pub min_sdk: u32,
    pub target_sdk: u32,
    pub launch_activity: String,
    pub label: String,
}

impl ApkInfo {
    /// True when Android could be asked to open this app on its own.
    pub fn can_open(&self) -> bool {
        !self.package.is_empty() && !self.launch_activity.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    NotAZip(String),
    NoManifest,
    NotBinaryXml,
    Truncated,
}

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAZip(why) => write!(f, "that file is not a readable APK: {why}"),
            Self::NoManifest => f.write_str("that file has no AndroidManifest.xml in it"),
            Self::NotBinaryXml => f.write_str("the manifest is not in the binary format Android uses"),
            Self::Truncated => f.write_str("the manifest ends before its first element"),
        }
    }
}

impl std::error::Error for ManifestError {}

const CHUNK_STRING_POOL: u16 = 0x0001;
const CHUNK_START_ELEMENT: u16 = 0x0102;
const CHUNK_END_ELEMENT: u16 = 0x0103;
const TYPE_STRING: u8 = 0x03;

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    let slice = data.get(at..at + 2)?;
    Some(u16::from_le_bytes([slice[0], slice[1]]))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    let slice = data.get(at..at + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

/// One string out of a binary XML string pool, in either of the two encodings.
fn pool_string(data: &[u8], at: usize, utf8: bool) -> String {
    if utf8 {
        let mut p = at;
        let Some(first) = data.get(p).copied() else { return String::new() };
        p += if first & 0x80 != 0 { 2 } else { 1 };
        let Some(second) = data.get(p).copied() else { return String::new() };
        let chars = if second & 0x80 != 0 {
            let next = data.get(p + 1).copied().unwrap_or(0) as usize;
            p += 2;
            (((second & 0x7F) as usize) << 8) | next
        } else {
            p += 1;
            second as usize
        };
        match data.get(p..p + chars) {
            Some(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            None => String::new(),
        }
    } else {
        let mut p = at;
        let Some(word) = u16_at(data, p) else { return String::new() };
        let chars = if word & 0x8000 != 0 {
            let low = u16_at(data, p + 2).unwrap_or(0);
            p += 4;
            ((((word & 0x7FFF) as usize) << 16) | low as usize) as usize
        } else {
            p += 2;
            word as usize
        };
        match data.get(p..p + chars * 2) {
            Some(bytes) => {
                let units: Vec<u16> = bytes
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect();
                String::from_utf16_lossy(&units)
            }
            None => String::new(),
        }
    }
}

/// Parse the manifest bytes out of a whole APK held in memory.
pub fn parse_manifest_bytes(apk: &[u8]) -> Result<ApkInfo, ManifestError> {
    let cursor = std::io::Cursor::new(apk);
    let mut zip = zip::ZipArchive::new(cursor).map_err(|e| ManifestError::NotAZip(e.to_string()))?;
    let mut entry = zip.by_name("AndroidManifest.xml").map_err(|_| ManifestError::NoManifest)?;
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).map_err(|_| ManifestError::NoManifest)?;
    parse_binary_xml(&bytes)
}

/// Parse a binary XML manifest that is already unpacked.
pub fn parse_binary_xml(bytes: &[u8]) -> Result<ApkInfo, ManifestError> {
    if bytes.len() < 8 {
        return Err(ManifestError::Truncated);
    }
    if u16_at(bytes, 0) != Some(0x0003) {
        return Err(ManifestError::NotBinaryXml);
    }

    let mut info = ApkInfo {
        package: String::new(),
        version_name: String::new(),
        version_code: 0,
        min_sdk: 0,
        target_sdk: 0,
        launch_activity: String::new(),
        label: String::new(),
    };

    let mut pool: Vec<String> = Vec::new();
    let mut cursor = u16_at(bytes, 2).unwrap_or(8) as usize;
    let mut open: Vec<String> = Vec::new();
    let mut candidate = String::new();
    let mut saw_main = false;
    let mut saw_launcher = false;

    while cursor + 8 <= bytes.len() {
        let kind = u16_at(bytes, cursor).unwrap_or(0);
        let length = u32_at(bytes, cursor + 4).unwrap_or(0) as usize;
        if length == 0 || cursor + length > bytes.len() {
            break;
        }

        match kind {
            CHUNK_STRING_POOL => {
                let count = u32_at(bytes, cursor + 8).unwrap_or(0) as usize;
                let flags = u32_at(bytes, cursor + 16).unwrap_or(0);
                let base = cursor + u32_at(bytes, cursor + 20).unwrap_or(0) as usize;
                let utf8 = flags & 0x100 != 0;
                pool = (0..count)
                    .map(|i| {
                        let offset = u32_at(bytes, cursor + 28 + i * 4).unwrap_or(0) as usize;
                        pool_string(bytes, base + offset, utf8)
                    })
                    .collect();
            }
            CHUNK_START_ELEMENT => {
                let name_index = u32_at(bytes, cursor + 20).unwrap_or(u32::MAX) as usize;
                let attrs_at = u16_at(bytes, cursor + 24).unwrap_or(0) as usize;
                let attr_size = u16_at(bytes, cursor + 26).unwrap_or(0) as usize;
                let attr_count = u16_at(bytes, cursor + 28).unwrap_or(0) as usize;

                let element = pool.get(name_index).cloned().unwrap_or_default();
                let mut values: Vec<(String, String)> = Vec::new();
                for a in 0..attr_count {
                    let at = cursor + 16 + attrs_at + a * attr_size;
                    let Some(name_at) = u32_at(bytes, at + 4) else { break };
                    let Some(value) = u32_at(bytes, at + 16) else { break };
                    let value_type = bytes.get(at + 15).copied().unwrap_or(0);
                    let Some(attr_name) = pool.get(name_at as usize).cloned() else { continue };
                    let text = if value_type == TYPE_STRING {
                        pool.get(value as usize).cloned().unwrap_or_default()
                    } else {
                        value.to_string()
                    };
                    values.push((attr_name, text));
                }
                let get = |key: &str| {
                    values
                        .iter()
                        .find(|(name, _)| name == key)
                        .map(|(_, value)| value.clone())
                        .unwrap_or_default()
                };

                match element.as_str() {
                    "manifest" => {
                        info.package = get("package");
                        info.version_name = get("versionName");
                        info.version_code = get("versionCode").parse().unwrap_or(0);
                    }
                    "uses-sdk" => {
                        info.min_sdk = get("minSdkVersion").parse().unwrap_or(0);
                        info.target_sdk = get("targetSdkVersion").parse().unwrap_or(0);
                    }
                    "application" => info.label = get("label"),
                    "activity" | "activity-alias" => {
                        candidate = get("name");
                        saw_main = false;
                        saw_launcher = false;
                    }
                    "action" => {
                        if get("name") == "android.intent.action.MAIN" {
                            saw_main = true;
                        }
                    }
                    "category" => {
                        if get("name") == "android.intent.category.LAUNCHER" {
                            saw_launcher = true;
                        }
                    }
                    _ => {}
                }
                open.push(element);
            }
            CHUNK_END_ELEMENT => {
                if let Some(closed) = open.pop() {
                    let is_activity = closed == "activity" || closed == "activity-alias";
                    if is_activity && saw_main && saw_launcher && info.launch_activity.is_empty() && !candidate.is_empty() {
                        info.launch_activity = candidate.clone();
                    }
                }
            }
            _ => {}
        }
        cursor += length;
    }

    if info.launch_activity.starts_with('.') {
        info.launch_activity = format!("{}{}", info.package, info.launch_activity);
    }
    if info.package.is_empty() && info.launch_activity.is_empty() {
        return Err(ManifestError::NotBinaryXml);
    }
    Ok(info)
}

/// Read an APK from disk.
/// True when this path is named like an APK, whatever case the extension is in.
///
/// A dropped file or a folder listing is filtered by this before anything is opened: a file that
/// is not an APK is said out loud rather than handed to a reader that would only reject it.
pub fn is_apk(path: &std::path::Path) -> bool {
    path.extension()
        .map(|extension| extension.eq_ignore_ascii_case("apk"))
        .unwrap_or(false)
}

/// Read the manifest of an APK on disk.
pub fn read_apk(path: &std::path::Path) -> Result<ApkInfo, ManifestError> {
    let bytes = std::fs::read(path).map_err(|e| ManifestError::NotAZip(e.to_string()))?;
    parse_manifest_bytes(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_an_apk_by_its_name_and_not_by_its_case() {
        use std::path::Path;
        assert!(is_apk(Path::new("/tmp/F-Droid.apk")));
        assert!(is_apk(Path::new("/tmp/F-DROID.APK")));
        assert!(is_apk(Path::new("C:\\Users\\me\\Downloads\\app.Apk")));
        assert!(!is_apk(Path::new("/tmp/app.apk.txt")));
        assert!(!is_apk(Path::new("/tmp/app.zip")));
        assert!(!is_apk(Path::new("/tmp/app")));
        assert!(!is_apk(Path::new("/tmp")));
        // A file called just ".apk" has no extension in Windows terms either.
        assert!(!is_apk(Path::new("/tmp/.apk")));
    }

    fn helper_apk() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../helper/apkpc-helper.apk")
    }

    #[test]
    fn reads_the_real_helper_apk() {
        let path = helper_apk();
        if !path.exists() {
            return; // the fixture lives in the repository; skip when the crate is copied alone
        }
        let info = read_apk(&path).expect("the helper apk should parse");
        assert_eq!(info.package, "com.runapkapponpc.helper");
        assert_eq!(info.version_name, "0.2.0");
        assert_eq!(info.version_code, 2);
        assert_eq!(info.min_sdk, 30);
        assert_eq!(info.launch_activity, "com.runapkapponpc.helper.MainActivity");
        assert_eq!(info.label, "APKPC Helper");
        assert!(info.can_open());
    }

    #[test]
    fn a_file_that_is_not_an_apk_is_refused() {
        let err = parse_manifest_bytes(b"this is not a zip").unwrap_err();
        assert!(matches!(err, ManifestError::NotAZip(_)));
    }

    #[test]
    fn text_that_is_not_binary_xml_is_refused() {
        let err = parse_binary_xml(b"<?xml version=\"1.0\"?><manifest/>").unwrap_err();
        assert!(matches!(err, ManifestError::Truncated | ManifestError::NotBinaryXml));
    }
}
