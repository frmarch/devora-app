//! Persistent settings and the on-disk layout under the base directory.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Base directory without spaces: Apache and MySQL configs are simpler and safer that way.
pub fn base_dir() -> PathBuf {
    std::env::var_os("APPLOCAL_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\AppLocal"))
}

pub fn bin_dir(kind: &str) -> PathBuf { base_dir().join("bin").join(kind) }
pub fn etc_dir() -> PathBuf { base_dir().join("etc") }
pub fn data_dir() -> PathBuf { base_dir().join("data") }
pub fn logs_dir() -> PathBuf { base_dir().join("logs") }
pub fn tmp_dir() -> PathBuf { base_dir().join("tmp") }

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub www_dir: PathBuf,
    pub tld: String,
    pub http_port: u16,
    pub mysql_port: u16,
    pub php_version: Option<String>,
    pub apache_version: Option<String>,
    pub mysql_version: Option<String>,
    pub auto_sync: bool,
    pub manage_hosts: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            www_dir: base_dir().join("www"),
            tld: "test".into(),
            http_port: 80,
            mysql_port: 3306,
            php_version: None,
            apache_version: None,
            mysql_version: None,
            auto_sync: true,
            manage_hosts: true,
        }
    }
}

fn settings_path() -> PathBuf { base_dir().join("config.json") }

pub fn load() -> Settings {
    std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(s: &Settings) -> Result<(), String> {
    std::fs::create_dir_all(base_dir()).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    std::fs::write(settings_path(), json).map_err(|e| e.to_string())
}

pub fn ensure_layout(s: &Settings) -> Result<(), String> {
    for d in [etc_dir().join("apache").join("sites-enabled"), etc_dir().join("mysql"), data_dir(), logs_dir(), tmp_dir(), s.www_dir.clone()] {
        std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    Ok(())
}

/// Installed versions of a component: folder names under bin/<kind>.
pub fn installed(kind: &str) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(bin_dir(kind))
        .map(|r| r.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    v.sort_by(|a, b| b.cmp(a));
    v
}
