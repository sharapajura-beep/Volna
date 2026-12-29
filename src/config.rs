use anyhow::{Context, Result};
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

pub const DEFAULT_CLIENT_ID: &str = "65b708073fc0480ea92a077233ca87bd";
pub const DEFAULT_REDIRECT_URI: &str = "http://127.0.0.1:8898/login";
pub const DEFAULT_DEVICE_NAME: &str = crate::APP_NAME;

pub const SPOTIFY_SCOPES: &[&str] = &[
    "streaming",
    "user-read-private",
    "user-read-email",
    "user-read-playback-state",
    "user-modify-playback-state",
    "user-read-currently-playing",
    "user-library-read",
    "user-library-modify",
    "playlist-read-private",
    "playlist-read-collaborative",
    "user-read-recently-played",
    "user-top-read",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub client_id: String,
    pub redirect_uri: String,
    pub device_name: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            client_id: DEFAULT_CLIENT_ID.to_string(),
            redirect_uri: DEFAULT_REDIRECT_URI.to_string(),
            device_name: DEFAULT_DEVICE_NAME.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredAuth {
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at_epoch_secs: u64,
    pub client_id: String,
}

// Keep the original data directories so upgrades retain the login, cache and settings.
pub fn config_dir() -> PathBuf {
    if let Some(proj) = ProjectDirs::from("dev", "rustify", "Rustify") {
        proj.config_dir().to_path_buf()
    } else if let Ok(home) = std::env::var("HOME") {
        PathBuf::from(home).join(".config").join("rustify")
    } else {
        PathBuf::from(".rustify")
    }
}

fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

fn auth_path() -> PathBuf {
    config_dir().join("auth.json")
}

pub fn cache_dir() -> PathBuf {
    if let Some(proj) = ProjectDirs::from("dev", "rustify", "Rustify") {
        proj.cache_dir().to_path_buf()
    } else {
        config_dir().join("cache")
    }
}

pub fn load_settings() -> AppSettings {
    let path = settings_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return AppSettings::default();
    };
    parse_settings(&raw)
}

fn parse_settings(raw: &str) -> AppSettings {
    let mut settings: AppSettings = serde_json::from_str(raw).unwrap_or_default();
    if settings.device_name == "Rustify" {
        settings.device_name = DEFAULT_DEVICE_NAME.into();
    }
    settings
}

pub fn save_settings(settings: &AppSettings) -> Result<()> {
    let dir = config_dir();
    fs::create_dir_all(&dir).context("Failed to create config directory")?;
    let json = serde_json::to_string_pretty(settings)?;
    fs::write(settings_path(), json).context("Failed to write settings.json")?;
    Ok(())
}

pub fn load_auth() -> Option<StoredAuth> {
    let raw = fs::read_to_string(auth_path()).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_auth(auth: &StoredAuth) -> Result<()> {
    let dir = config_dir();
    fs::create_dir_all(&dir).context("Failed to create config directory")?;
    let json = serde_json::to_string_pretty(auth)?;
    fs::write(auth_path(), json).context("Failed to write auth.json")?;
    Ok(())
}

pub fn clear_auth() -> Result<()> {
    let path = auth_path();
    if path.exists() {
        fs::remove_file(path).context("Failed to remove auth.json")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_old_default_device_name_changes() {
        for (old, expected) in [("Rustify", "Volna"), ("My Mac", "My Mac")] {
            let settings = AppSettings {
                device_name: old.into(),
                ..Default::default()
            };
            let loaded = parse_settings(&serde_json::to_string(&settings).unwrap());
            assert_eq!(loaded.device_name, expected);
            assert_eq!(loaded.client_id, settings.client_id);
            assert_eq!(loaded.redirect_uri, settings.redirect_uri);
        }
    }
}
