//! Reading F-Droid's index, and the one rule that keeps the project out of trouble.
//!
//! The index is one JSON document with a `packages` array; every entry names an APK, its size and
//! its SHA-256. Only that array matters here: an app the catalogue does not list is not ours to
//! fetch.

use sha2::{Digest, Sha256};

/// Where the catalogue lives.
pub const CATALOGUE_URL: &str = "https://f-droid.org/repo/index-v1.json";
/// Where the APKs it lists live.
pub const REPO_BASE: &str = "https://f-droid.org/repo/";

/// One app, as the catalogue describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    pub package: String,
    pub name: String,
    pub summary: String,
    pub version_name: String,
    pub version_code: u64,
    pub apk_name: String,
    pub size: u64,
    pub sha256: String,
}

impl App {
    /// Where this app's APK comes from. Always the catalogue's own repository.
    pub fn apk_url(&self) -> String {
        format!("{REPO_BASE}{}", self.apk_name)
    }

    /// One line for the list.
    pub fn line(&self) -> String {
        format!("{} {} ({})", self.name, self.version_name, self.package)
    }
}

/// What the Store holds after reading the index.
#[derive(Debug, Default, Clone)]
pub struct Catalogue {
    apps: Vec<App>,
}

impl Catalogue {
    pub fn parse(text: &str) -> Result<Self, String> {
        let root: serde_json::Value = serde_json::from_str(text)
            .map_err(|error| format!("The catalogue is not the JSON this app expected: {error}"))?;
        let packages = root
            .get("packages")
            .and_then(|value| value.as_array())
            .ok_or_else(|| "The catalogue has no list of apps in it.".to_string())?;

        let mut apps = Vec::with_capacity(packages.len());
        for entry in packages {
            let Some(package) = entry.get("packageName").and_then(|v| v.as_str()) else { continue };
            let Some(apk_name) = entry.get("apkName").and_then(|v| v.as_str()) else { continue };
            // The name and summary sit at the top level in the default language; `localized`
            // holds the rest. An app with no name is not worth a row.
            let name = entry
                .get("name")
                .and_then(|v| v.as_str())
                .filter(|text| !text.trim().is_empty())
                .unwrap_or(package)
                .to_string();
            apps.push(App {
                package: package.to_string(),
                name,
                summary: entry
                    .get("summary")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                version_name: entry
                    .get("versionName")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string(),
                version_code: entry.get("versionCode").and_then(|v| v.as_u64()).unwrap_or(0),
                apk_name: apk_name.to_string(),
                size: entry.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
                sha256: entry
                    .get("hash")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase(),
            });
        }
        apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        Ok(Self { apps })
    }

    pub fn len(&self) -> usize {
        self.apps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.apps.is_empty()
    }

    pub fn apps(&self) -> &[App] {
        &self.apps
    }

    pub fn by_package(&self, package: &str) -> Option<&App> {
        self.apps.iter().find(|app| app.package == package)
    }

    /// Substring search over name, package and summary, case-insensitive. A name that starts with
    /// the query comes first, then a name that contains it, then everything else.
    pub fn search(&self, query: &str, limit: usize) -> Vec<App> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return self.apps.iter().take(limit).cloned().collect();
        }
        let mut scored: Vec<(u8, &App)> = self
            .apps
            .iter()
            .filter_map(|app| {
                let name = app.name.to_lowercase();
                if name.starts_with(&needle) {
                    Some((0, app))
                } else if name.contains(&needle) {
                    Some((1, app))
                } else if app.package.to_lowercase().contains(&needle)
                    || app.summary.to_lowercase().contains(&needle)
                {
                    Some((2, app))
                } else {
                    None
                }
            })
            .collect();
        scored.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
        scored.into_iter().take(limit).map(|(_, app)| app.clone()).collect()
    }
}

/// The sentence for anything the catalogue does not list. It names the vendor's page, because
/// that is where the person goes: this app never mirrors somebody else's APK.
pub fn not_in_catalogue(name: &str, vendor_page: Option<&str>) -> String {
    match vendor_page {
        Some(url) => format!(
            "{name} is not in the F-Droid catalogue, so Run APKPC will not download it. Its own page is {url}: open it there and bring the APK back with + Add APK."
        ),
        None => format!(
            "{name} is not in the F-Droid catalogue, so Run APKPC will not download it. Find it on the vendor's own site and bring the APK back with + Add APK."
        ),
    }
}

/// Does this file match the fingerprint the catalogue published? Lowercase hex, as the index has it.
pub fn verify(bytes: &[u8], sha256_hex: &str) -> Result<(), String> {
    let wanted = sha256_hex.trim().to_ascii_lowercase();
    if wanted.len() != 64 {
        return Err("the catalogue did not publish a usable fingerprint".to_string());
    }
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let got = format!("{:x}", hasher.finalize());
    if got == wanted {
        Ok(())
    } else {
        Err(format!("it is {got}, and the catalogue says {wanted}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INDEX: &str = r#"{"packages":[
      {"packageName":"org.example.notes","name":"Notes","summary":"Plain notes",
       "versionName":"1.2","versionCode":12,"apkName":"org.example.notes_12.apk",
       "hash":"AB00000000000000000000000000000000000000000000000000000000000000","size":1234},
      {"packageName":"org.example.timer","name":"Kitchen Timer","summary":"A timer for cooking",
       "versionName":"0.3","versionCode":3,"apkName":"org.example.timer_3.apk",
       "hash":"0000000000000000000000000000000000000000000000000000000000000000","size":999},
      {"packageName":"org.example.nameless","apkName":"x.apk","hash":"","size":1}
    ]}"#;

    #[test]
    fn the_index_is_read_into_apps() {
        let catalogue = Catalogue::parse(INDEX).unwrap();
        assert_eq!(catalogue.len(), 3);
        let notes = catalogue.by_package("org.example.notes").unwrap();
        assert_eq!(notes.name, "Notes");
        assert_eq!(notes.apk_url(), "https://f-droid.org/repo/org.example.notes_12.apk");
        // The fingerprint is compared in lowercase whatever case the index used.
        assert_eq!(notes.sha256, "ab00000000000000000000000000000000000000000000000000000000000000");
    }

    #[test]
    fn an_app_with_no_name_still_gets_a_row_under_its_package() {
        let catalogue = Catalogue::parse(INDEX).unwrap();
        assert_eq!(catalogue.by_package("org.example.nameless").unwrap().name, "org.example.nameless");
    }

    #[test]
    fn search_puts_a_name_that_starts_with_the_query_first() {
        let catalogue = Catalogue::parse(INDEX).unwrap();
        let hits = catalogue.search("timer", 10);
        assert_eq!(hits[0].package, "org.example.timer");
        // "timer" appears in the summary of nothing else, so one hit is right.
        assert_eq!(hits.len(), 1);
        let by_summary = catalogue.search("cooking", 10);
        assert_eq!(by_summary[0].package, "org.example.timer");
    }

    #[test]
    fn a_document_without_a_package_list_is_refused_in_a_sentence() {
        let error = Catalogue::parse("{\"repo\":{}}").unwrap_err();
        assert!(error.contains("no list of apps"), "{error}");
    }

    #[test]
    fn the_hash_check_accepts_the_right_file_and_refuses_another() {
        // sha256 of "hello"
        let wanted = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert!(verify(b"hello", wanted).is_ok());
        assert!(verify(b"hello", &wanted.to_uppercase()).is_ok());
        let wrong = verify(b"goodbye", wanted).unwrap_err();
        assert!(wrong.contains("the catalogue says"), "{wrong}");
        assert!(verify(b"hello", "not-a-hash").is_err());
    }

    #[test]
    fn anything_outside_the_catalogue_gets_the_vendors_page_not_a_download() {
        let sentence = not_in_catalogue("Some App", Some("https://vendor.example/app"));
        assert!(sentence.contains("will not download it"));
        assert!(sentence.contains("https://vendor.example/app"));
        assert!(sentence.contains("+ Add APK"));
        assert!(not_in_catalogue("Some App", None).contains("vendor's own site"));
    }
}
