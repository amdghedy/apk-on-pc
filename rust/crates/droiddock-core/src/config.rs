//! The settings file the window edits. Format is one `key=value` per line, `#` starts a comment.

use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub memory_mb: u32,
    pub cores: u32,
    pub port: u16,
    pub image: String,
    /// Where adb lives, if the user pointed at it. Empty means "look in the usual places".
    pub adb: String,
}

impl Default for Config {
    fn default() -> Self {
        Self { memory_mb: 3072, cores: 4, port: 5555, image: String::new(), adb: String::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    Memory(String),
    Cores(String),
    Port(String),
}

impl ConfigError {
    pub fn sentence(&self) -> String {
        match self {
            Self::Memory(v) => format!("Memory has to be a number of megabytes between 512 and 16384, not '{v}'."),
            Self::Cores(v) => format!("Cores has to be a number between 1 and 16, not '{v}'."),
            Self::Port(v) => format!("The port has to be a number between 1024 and 65535, not '{v}'."),
        }
    }
}

impl Config {
    pub fn parse(text: &str) -> Self {
        let mut config = Config::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim();
            match key.as_str() {
                "memory" => {
                    if let Ok(number) = value.parse() {
                        config.memory_mb = number;
                    }
                }
                "cores" => {
                    if let Ok(number) = value.parse() {
                        config.cores = number;
                    }
                }
                "port" => {
                    if let Ok(number) = value.parse() {
                        config.port = number;
                    }
                }
                "iso" => config.image = value.to_string(),
                "adb" => config.adb = value.to_string(),
                _ => {}
            }
        }
        config
    }

    pub fn read(path: &Path) -> Self {
        std::fs::read_to_string(path).map(|text| Self::parse(&text)).unwrap_or_default()
    }

    /// Check the three numbers the window lets people type, and say which one is wrong.
    pub fn validate(memory: &str, cores: &str, port: &str) -> Result<(u32, u32, u16), ConfigError> {
        let memory: u32 = memory.trim().parse().map_err(|_| ConfigError::Memory(memory.to_string()))?;
        if !(512..=16384).contains(&memory) {
            return Err(ConfigError::Memory(memory.to_string()));
        }
        let cores: u32 = cores.trim().parse().map_err(|_| ConfigError::Cores(cores.to_string()))?;
        if !(1..=16).contains(&cores) {
            return Err(ConfigError::Cores(cores.to_string()));
        }
        let port: u16 = port.trim().parse().map_err(|_| ConfigError::Port(port.to_string()))?;
        if port < 1024 {
            return Err(ConfigError::Port(port.to_string()));
        }
        Ok((memory, cores, port))
    }

    /// Rewrite the file, keeping every comment and unknown key where it was.
    pub fn rewrite(text: &str, memory: u32, cores: u32, port: u16) -> String {
        let wanted: BTreeMap<&str, String> = BTreeMap::from([
            ("memory", memory.to_string()),
            ("cores", cores.to_string()),
            ("port", port.to_string()),
        ]);
        let mut seen = Vec::new();
        let mut out = String::new();
        for line in text.lines() {
            let trimmed = line.trim();
            let mut replaced = false;
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                if let Some((key, _)) = trimmed.split_once('=') {
                    let key = key.trim().to_ascii_lowercase();
                    if let Some(value) = wanted.get(key.as_str()) {
                        out.push_str(&format!("{key}={value}\n"));
                        seen.push(key);
                        replaced = true;
                    }
                }
            }
            if !replaced {
                out.push_str(line);
                out.push('\n');
            }
        }
        for (key, value) in &wanted {
            if !seen.iter().any(|k| k == key) {
                out.push_str(&format!("{key}={value}\n"));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_when_the_file_is_empty() {
        let config = Config::parse("");
        assert_eq!(config.memory_mb, 3072);
        assert_eq!(config.cores, 4);
        assert_eq!(config.port, 5555);
    }

    #[test]
    fn reads_values_and_ignores_comments() {
        let config = Config::parse("# a comment\nmemory=2048\ncores=2\nport=5556\niso=bliss.iso\nadb=C:\\tools\\adb.exe\n");
        assert_eq!(config.memory_mb, 2048);
        assert_eq!(config.cores, 2);
        assert_eq!(config.port, 5556);
        assert_eq!(config.image, "bliss.iso");
        assert_eq!(config.adb, r"C:\tools\adb.exe");
    }

    #[test]
    fn validate_rejects_what_a_person_would_actually_type() {
        assert!(Config::validate("2048", "2", "5555").is_ok());
        assert!(matches!(Config::validate("lots", "2", "5555"), Err(ConfigError::Memory(_))));
        assert!(matches!(Config::validate("2048", "0", "5555"), Err(ConfigError::Cores(_))));
        assert!(matches!(Config::validate("2048", "2", "80"), Err(ConfigError::Port(_))));
        assert!(matches!(Config::validate("2048", "2", "99999"), Err(ConfigError::Port(_))));
    }

    #[test]
    fn rewrite_keeps_comments_and_updates_numbers() {
        let before = "# keep me\nmemory=1024\ncores=1\nport=5555\n";
        let after = Config::rewrite(before, 4096, 4, 6000);
        assert!(after.contains("# keep me"));
        assert!(after.contains("memory=4096"));
        assert!(after.contains("cores=4"));
        assert!(after.contains("port=6000"));
        assert_eq!(after.lines().count(), 4);
    }
}
