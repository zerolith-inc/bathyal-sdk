use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use bathyal::DEFAULT_BASE_URL;
use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct StoredConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthSource {
    Env,
    Config,
}

impl AuthSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Env => "BATHYAL_API_KEY",
            Self::Config => "config.toml",
        }
    }
}

pub fn config_path() -> Result<PathBuf, String> {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(xdg).join("bathyal").join("config.toml"));
    }
    let dirs = ProjectDirs::from("", "", "bathyal")
        .ok_or_else(|| "Unable to determine user config directory".to_string())?;
    Ok(dirs.config_dir().join("config.toml"))
}

pub fn load_config(path: &Path) -> Result<StoredConfig, String> {
    match fs::read_to_string(path) {
        Ok(raw) => toml::from_str::<StoredConfig>(&raw)
            .map_err(|err| format!("Failed to parse {}: {err}", path.display())),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(StoredConfig::default()),
        Err(err) => Err(format!("Failed to read {}: {err}", path.display())),
    }
}

pub fn save_config(path: &Path, config: &StoredConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("Failed to create {}: {err}", parent.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }

    let serialized = toml::to_string_pretty(config)
        .map_err(|err| format!("Failed to serialize config: {err}"))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)
            .map_err(|err| format!("Failed to open {}: {err}", path.display()))?;
        file.write_all(serialized.as_bytes())
            .map_err(|err| format!("Failed to write {}: {err}", path.display()))?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|err| format!("Failed to set permissions on {}: {err}", path.display()))?;
    }

    #[cfg(not(unix))]
    {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)
            .map_err(|err| format!("Failed to open {}: {err}", path.display()))?;
        file.write_all(serialized.as_bytes())
            .map_err(|err| format!("Failed to write {}: {err}", path.display()))?;
    }

    Ok(())
}

pub fn resolve_api_key(stored: &StoredConfig) -> Option<(String, AuthSource)> {
    if let Ok(env_key) = std::env::var("BATHYAL_API_KEY") {
        let trimmed = env_key.trim();
        if !trimmed.is_empty() {
            return Some((trimmed.to_string(), AuthSource::Env));
        }
    }
    stored
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| (s.to_string(), AuthSource::Config))
}

pub fn resolve_base_url(cli_flag: Option<&str>, stored: &StoredConfig) -> String {
    if let Some(url) = cli_flag.map(str::trim).filter(|s| !s.is_empty()) {
        return url.to_string();
    }
    if let Ok(env_url) = std::env::var("BATHYAL_BASE_URL") {
        let trimmed = env_url.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if let Some(stored_url) = stored
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return stored_url.to_string();
    }
    DEFAULT_BASE_URL.to_string()
}

pub fn mask_api_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() > 13 {
        let prefix: String = chars[..13].iter().collect();
        format!("{prefix}...")
    } else if chars.len() > 4 {
        let prefix: String = chars[..4].iter().collect();
        format!("{prefix}...")
    } else {
        "***".to_string()
    }
}
