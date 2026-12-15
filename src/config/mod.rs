use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub const DEFAULT_STUN_SERVERS: &[&str] = &[
    "stun.l.google.com:19302",
    "stun.cloudflare.com:3478",
];
pub const DEFAULT_CHUNK_SIZE: usize = 256 * 1024; // 256 KiB
pub const MIN_CHUNK_SIZE: usize = 16 * 1024;
pub const MAX_CHUNK_SIZE: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionMode {
    #[default]
    Manual,
    SelfHosted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub nickname: String,
    pub download_dir: PathBuf,
    pub stun_enabled: bool,
    pub stun_servers: Vec<String>,
    pub chunk_size: usize,
    #[serde(default)]
    pub dark_mode: Option<bool>,
    #[serde(default)]
    pub connection_mode: ConnectionMode,
    #[serde(default)]
    pub server_url: String,
    #[serde(default)]
    pub server_token: String,
    #[serde(default)]
    pub auto_accept: bool,
}

impl AppConfig {
    pub fn with_data_dir(data_dir: &Path) -> Self {
        #[cfg(target_os = "macos")]
        let download_dir = std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join("Downloads"))
            .unwrap_or_else(|| data_dir.join("Downloads"));

        #[cfg(not(target_os = "macos"))]
        let download_dir = data_dir.join("Downloads");

        Self {
            nickname: String::new(),
            download_dir,
            stun_enabled: true,
            stun_servers: DEFAULT_STUN_SERVERS.iter().map(|s| (*s).to_string()).collect(),
            chunk_size: DEFAULT_CHUNK_SIZE,
            dark_mode: None,
            connection_mode: ConnectionMode::Manual,
            server_url: String::new(),
            server_token: String::new(),
            auto_accept: false,
        }
    }

    pub fn normalized_chunk_size(&self) -> usize {
        self.chunk_size.clamp(MIN_CHUNK_SIZE, MAX_CHUNK_SIZE)
    }
}

/// Resolves the macOS Application Support directory (`~/Library/Application Support/PearLink`),
/// avoiding writing inside `PearLink.app/Contents/MacOS/` which would invalidate bundle signing.
#[cfg(target_os = "macos")]
pub fn resolve_data_dir() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME") {
        let app_support = PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("PearLink");
        if ensure_writable(&app_support) {
            return app_support;
        }
    }
    let fallback = std::env::temp_dir().join("PearLink");
    let _ = ensure_writable(&fallback);
    fallback
}

/// Resolves the portable data directory (`Data\` next to exe), falling back to
/// `%LOCALAPPDATA%\PearLink` if the executable directory is read-only.
#[cfg(not(target_os = "macos"))]
pub fn resolve_data_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let portable = parent.join("Data");
            if ensure_writable(&portable) {
                return portable;
            }
        }
    }
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let fallback = PathBuf::from(local_app_data).join("PearLink");
        if ensure_writable(&fallback) {
            return fallback;
        }
    }
    PathBuf::from("Data")
}

fn ensure_writable(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".pearlink_write_probe");
    if fs::write(&probe, b"ok").is_ok() {
        let _ = fs::remove_file(&probe);
        true
    } else {
        false
    }
}

pub fn load_or_default(data_dir: &Path) -> AppConfig {
    let path = data_dir.join("config.json");
    if let Ok(raw) = fs::read_to_string(&path) {
        if let Ok(cfg) = serde_json::from_str::<AppConfig>(&raw) {
            return cfg;
        }
    }
    AppConfig::with_data_dir(data_dir)
}

pub fn save_config(data_dir: &Path, cfg: &AppConfig) -> std::io::Result<()> {
    fs::create_dir_all(data_dir)?;
    let path = data_dir.join("config.json");
    let json = serde_json::to_string_pretty(cfg)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    fs::write(path, json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunk_size_clamped() {
        let mut cfg = AppConfig::with_data_dir(Path::new("."));
        cfg.chunk_size = 1024;
        assert_eq!(cfg.normalized_chunk_size(), MIN_CHUNK_SIZE);
        cfg.chunk_size = 10 * 1024 * 1024;
        assert_eq!(cfg.normalized_chunk_size(), MAX_CHUNK_SIZE);
    }

    #[test]
    fn config_roundtrip() {
        let dir = std::env::temp_dir().join(format!("pearlink_cfg_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let mut cfg = AppConfig::with_data_dir(&dir);
        cfg.nickname = "Rito".to_string();
        cfg.stun_enabled = false;
        save_config(&dir, &cfg).unwrap();
        let loaded = load_or_default(&dir);
        assert_eq!(loaded.nickname, "Rito");
        assert!(!loaded.stun_enabled);
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_paths_use_app_support_and_downloads() {
        let data_dir = resolve_data_dir();
        assert!(
            data_dir.ends_with("Library/Application Support/PearLink"),
            "unexpected data_dir: {}",
            data_dir.display()
        );
        let cfg = AppConfig::with_data_dir(&data_dir);
        assert!(
            cfg.download_dir.ends_with("Downloads"),
            "unexpected download_dir: {}",
            cfg.download_dir.display()
        );
    }
}
