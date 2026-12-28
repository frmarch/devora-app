//! Persistent settings and the on-disk layout under the base directory.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

/// Internal data (binaries, configs, MySQL data, logs) in %LOCALAPPDATA%\Devora; DEVORA_HOME overrides it (tests).
pub fn base_dir() -> PathBuf {
    if let Some(h) = std::env::var_os("DEVORA_HOME") {
        return PathBuf::from(h);
    }
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData")).join("Devora")
}

/// Default projects folder: %USERPROFILE%\Devora\sites.
pub fn default_sites_dir() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(base_dir).join("Devora").join("sites")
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
    pub https_enabled: bool,
    pub https_port: u16,
    /// Mailpit: SMTP port PHP's mail() sends to, and the port of its web UI/REST API.
    pub mail_smtp_port: u16,
    pub mail_ui_port: u16,
    /// Project folder name -> PHP folder (bin/php/<folder>). Projects without an entry use `php_version`.
    pub project_php: HashMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            www_dir: default_sites_dir(),
            tld: "test".into(),
            http_port: 80,
            mysql_port: 3306,
            php_version: None,
            apache_version: None,
            mysql_version: None,
            auto_sync: true,
            manage_hosts: true,
            https_enabled: true,
            https_port: 443,
            mail_smtp_port: 1025,
            mail_ui_port: 8025,
            project_php: HashMap::new(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_config_without_https_fields_keeps_loading() {
        let s: Settings = serde_json::from_str(r#"{"tld":"dev","http_port":8080}"#).unwrap();
        assert_eq!((s.tld.as_str(), s.http_port), ("dev", 8080));
        assert!(s.https_enabled);
        assert_eq!(s.https_port, 443);
        assert_eq!((s.mail_smtp_port, s.mail_ui_port), (1025, 8025));
        assert!(s.project_php.is_empty());
    }

    #[test]
    fn project_php_round_trips_and_old_config_loads() {
        let s: Settings = serde_json::from_str(r#"{"tld":"test","project_php":{"vimac":"php-8.3.20"}}"#).unwrap();
        assert_eq!(s.project_php.get("vimac").map(String::as_str), Some("php-8.3.20"));
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.project_php, s.project_php);
    }
}
