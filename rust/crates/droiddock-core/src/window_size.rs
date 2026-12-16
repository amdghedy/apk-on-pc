//! The size each app's own window opens at.
//!
//! Two sizes and no scaling: the picture is drawn one pixel to one pixel, which is what keeps it
//! sharp on a machine with no GPU acceleration. The guest's own screen is asked for the same
//! resolution, so the window is exactly the size of the stream.
//!
//! The choice is remembered per package in a small text file beside the app's other settings, one
//! `package=720p` line each. A file that cannot be read, or a line that makes no sense, falls back
//! to the default without saying anything: a broken setting must never stop a window opening.

use std::path::{Path, PathBuf};

/// The sizes offered, smallest first. Only these: anything else would have to be scaled.
pub const SIZES: [(&str, u32, u32); 2] = [("720p", 1280, 720), ("1080p", 1920, 1080)];

/// What a window opens at when nothing is remembered.
pub const DEFAULT_SIZE: (u32, u32) = (1920, 1080);

/// The size behind a name, if the name is one of the offered ones.
pub fn by_name(name: &str) -> Option<(u32, u32)> {
    let wanted = name.trim();
    SIZES
        .iter()
        .find(|(label, _, _)| label.eq_ignore_ascii_case(wanted))
        .map(|(_, width, height)| (*width, *height))
}

/// The name for a size, for showing it in the window.
pub fn name_of(width: u32, height: u32) -> String {
    SIZES
        .iter()
        .find(|(_, w, h)| *w == width && *h == height)
        .map(|(label, _, _)| (*label).to_string())
        .unwrap_or_else(|| format!("{width}x{height}"))
}

/// The next size after this one, wrapping round. What a size button does.
pub fn next(width: u32, height: u32) -> (u32, u32) {
    let index = SIZES.iter().position(|(_, w, h)| *w == width && *h == height);
    let next = match index {
        Some(index) => (index + 1) % SIZES.len(),
        None => 0,
    };
    (SIZES[next].1, SIZES[next].2)
}

/// Where each app's remembered size lives.
#[derive(Debug, Clone)]
pub struct SizeBook {
    path: PathBuf,
}

impl SizeBook {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// The size this package opens at. Anything missing or unreadable means the default.
    pub fn get(&self, package: &str) -> (u32, u32) {
        self.lines()
            .find_map(|(named, size)| (named == package).then_some(size))
            .and_then(|size| by_name(&size))
            .unwrap_or(DEFAULT_SIZE)
    }

    /// Remember a size for this package, keeping every other line as it was.
    pub fn set(&self, package: &str, width: u32, height: u32) {
        let wanted = format!("{package}={}", name_of(width, height));
        let mut kept: Vec<String> = self
            .lines()
            .filter(|(named, _)| named != package)
            .map(|(named, size)| format!("{named}={size}"))
            .collect();
        kept.push(wanted);
        if let Some(folder) = self.path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let _ = std::fs::write(&self.path, kept.join("\n") + "\n");
    }

    /// The path, so a window can say where the choice is kept.
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn lines(&self) -> impl Iterator<Item = (String, String)> + '_ {
        let text = std::fs::read_to_string(&self.path).unwrap_or_default();
        text.lines()
            .filter_map(|line| {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    return None;
                }
                let (named, size) = line.split_once('=')?;
                let named = named.trim();
                if named.is_empty() {
                    return None;
                }
                Some((named.to_string(), size.trim().to_string()))
            })
            .collect::<Vec<_>>()
            .into_iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(name: &str) -> SizeBook {
        let path = std::env::temp_dir().join(format!("dd-sizes-{name}.txt"));
        let _ = std::fs::remove_file(&path);
        SizeBook::new(path)
    }

    #[test]
    fn nothing_remembered_means_the_default_and_nothing_is_said() {
        let book = book("missing");
        assert_eq!(book.get("com.example.app"), DEFAULT_SIZE);
    }

    #[test]
    fn a_remembered_size_comes_back_for_that_package_only() {
        let book = book("roundtrip");
        book.set("com.example.app", 1280, 720);
        assert_eq!(book.get("com.example.app"), (1280, 720));
        assert_eq!(book.get("com.other.app"), DEFAULT_SIZE);
        book.set("com.example.app", 1920, 1080);
        assert_eq!(book.get("com.example.app"), (1920, 1080));
    }

    #[test]
    fn a_file_full_of_nonsense_falls_back_to_the_default() {
        let path = std::env::temp_dir().join("dd-sizes-nonsense.txt");
        std::fs::write(&path, "not a line at all\n=720p\ncom.example.app=giant\n").unwrap();
        let book = SizeBook::new(&path);
        assert_eq!(book.get("com.example.app"), DEFAULT_SIZE);
        assert_eq!(book.get("whatever"), DEFAULT_SIZE);
    }

    #[test]
    fn the_size_button_cycles_through_the_offered_sizes_and_round_again() {
        assert_eq!(next(1920, 1080), (1280, 720));
        assert_eq!(next(1280, 720), (1920, 1080));
        assert_eq!(next(1000, 1000), (1280, 720));
        assert_eq!(name_of(1280, 720), "720p");
        assert_eq!(name_of(1920, 1080), "1080p");
        assert_eq!(name_of(1000, 1000), "1000x1000");
    }

    #[test]
    fn setting_one_package_leaves_the_others_alone() {
        let book = book("keep");
        book.set("one", 1280, 720);
        book.set("two", 1920, 1080);
        book.set("one", 1920, 1080);
        assert_eq!(book.get("two"), (1920, 1080));
        assert_eq!(book.get("one"), (1920, 1080));
    }
}
