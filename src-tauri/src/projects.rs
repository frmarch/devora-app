//! Project discovery: every folder in the projects root becomes `<folder>.<tld>`.
use crate::config::{self, Settings};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProjectKind {
    Bedrock,
    Laravel,
    Wordpress,
    Php,
}

#[derive(Debug, Clone, Serialize)]
pub struct Project {
    pub name: String,
    pub host: String,
    pub url: String,
    pub path: PathBuf,
    pub docroot: PathBuf,
    pub kind: ProjectKind,
    /// PHP folder this project runs on (its own choice, or the global one); None when no PHP is installed.
    pub php: Option<String>,
    /// PHP folder chosen for this project only; None means "use the global version".
    pub php_override: Option<String>,
    /// Number of php_value/php_flag/php_admin_* lines in the docroot's .htaccess (ignored by PHP under FastCGI).
    pub htaccess_php: usize,
}

/// Detects the project type and the folder Apache must serve.
/// Bedrock (config/application.php + web/) -> web, Laravel/Symfony-like (public/index.php) -> public,
/// anything else -> the folder itself.
pub fn detect(dir: &Path) -> (ProjectKind, PathBuf) {
    if dir.join("config").join("application.php").is_file() && dir.join("web").is_dir() {
        return (ProjectKind::Bedrock, dir.join("web"));
    }
    if dir.join("public").join("index.php").is_file() {
        let kind = if dir.join("artisan").is_file() { ProjectKind::Laravel } else { ProjectKind::Php };
        return (kind, dir.join("public"));
    }
    if dir.join("wp-config.php").is_file() || dir.join("wp-settings.php").is_file() {
        return (ProjectKind::Wordpress, dir.to_path_buf());
    }
    (ProjectKind::Php, dir.to_path_buf())
}

/// Turns a folder name into a valid DNS label: lowercase, [a-z0-9-] only.
pub fn host_label(folder: &str) -> Option<String> {
    let mut out = String::new();
    for c in folder.to_lowercase().chars() {
        let mapped = match c {
            'a'..='z' | '0'..='9' => c,
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            _ => '-',
        };
        if !(mapped == '-' && (out.is_empty() || out.ends_with('-'))) {
            out.push(mapped);
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { None } else { Some(out) }
}

pub fn normalize_tld(tld: &str) -> String {
    tld.trim().trim_start_matches('.').to_lowercase()
}

pub fn scan(root: &Path, tld: &str, port: u16) -> Vec<Project> {
    let tld = normalize_tld(tld);
    let mut projects = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else { return projects };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if !path.is_dir() || name.starts_with('.') {
            continue;
        }
        let Some(label) = host_label(&name) else { continue };
        let host = format!("{label}.{tld}");
        let (kind, docroot) = detect(&path);
        let url = if port == 80 { format!("http://{host}") } else { format!("http://{host}:{port}") };
        projects.push(Project { name, host, url, path, docroot, kind, php: None, php_override: None, htaccess_php: 0 });
    }
    projects.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    projects
}

/// PHP folder a project runs on: its own choice when that version is still installed, else the global one.
pub fn pick_php(chosen: Option<&String>, installed: &[String], global: Option<String>) -> Option<String> {
    chosen.filter(|c| installed.contains(c)).cloned().or(global)
}

/// PHP folder for a project (or the global one when `project` is None or has no override), as a full path.
pub fn php_dir_for(s: &Settings, project: Option<&str>) -> Option<PathBuf> {
    let global = crate::services::selected("php", &s.php_version);
    let name = project.and_then(|n| s.project_php.get(n));
    match (name, config::installed("php")) {
        (Some(f), installed) if installed.contains(f) => Some(config::bin_dir("php").join(f)),
        _ => global,
    }
}

/// `scan` plus the per-project PHP version and the .htaccess check.
pub fn scan_with(s: &Settings) -> Vec<Project> {
    let installed = config::installed("php");
    let global = crate::services::selected("php", &s.php_version)
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));
    let mut list = scan(&s.www_dir, &s.tld, s.http_port);
    for p in &mut list {
        p.php_override = s.project_php.get(&p.name).filter(|c| installed.contains(c)).cloned();
        p.php = pick_php(p.php_override.as_ref(), &installed, global.clone());
        p.htaccess_php = crate::htaccess::count(&p.docroot);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn php_falls_back_to_global_when_unset_or_uninstalled() {
        let inst = vec!["php-8.5.1".to_string(), "php-8.3.20".to_string()];
        let g = Some("php-8.5.1".to_string());
        assert_eq!(pick_php(Some(&"php-8.3.20".to_string()), &inst, g.clone()).as_deref(), Some("php-8.3.20"));
        assert_eq!(pick_php(None, &inst, g.clone()).as_deref(), Some("php-8.5.1"));
        assert_eq!(pick_php(Some(&"php-7.4.0".to_string()), &inst, g.clone()).as_deref(), Some("php-8.5.1"));
        assert_eq!(pick_php(None, &[], None), None);
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("devora-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn bedrock_serves_web() {
        let d = tmp("bedrock");
        fs::create_dir_all(d.join("config")).unwrap();
        fs::write(d.join("config/application.php"), "<?php").unwrap();
        fs::create_dir_all(d.join("web/wp")).unwrap();
        assert_eq!(detect(&d), (ProjectKind::Bedrock, d.join("web")));
    }

    #[test]
    fn laravel_serves_public() {
        let d = tmp("laravel");
        fs::create_dir_all(d.join("public")).unwrap();
        fs::write(d.join("public/index.php"), "<?php").unwrap();
        fs::write(d.join("artisan"), "").unwrap();
        assert_eq!(detect(&d), (ProjectKind::Laravel, d.join("public")));
    }

    #[test]
    fn wordpress_and_plain_serve_root() {
        let d = tmp("wp");
        fs::write(d.join("wp-config.php"), "<?php").unwrap();
        assert_eq!(detect(&d), (ProjectKind::Wordpress, d.clone()));
        let p = tmp("plain");
        fs::write(p.join("index.php"), "<?php").unwrap();
        assert_eq!(detect(&p), (ProjectKind::Php, p.clone()));
    }

    #[test]
    fn host_labels() {
        assert_eq!(host_label("Demaria").as_deref(), Some("demaria"));
        assert_eq!(host_label("nmv-diseño").as_deref(), Some("nmv-diseno"));
        assert_eq!(host_label("my site_v2").as_deref(), Some("my-site-v2"));
        assert_eq!(host_label("___"), None);
    }

    #[test]
    fn scan_uses_folder_name_and_custom_tld() {
        let root = tmp("scan");
        fs::create_dir_all(root.join("Shop")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join("file.txt"), "").unwrap();
        let p = scan(&root, ".local", 80);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].host, "shop.local");
        assert_eq!(p[0].url, "http://shop.local");
        assert_eq!(scan(&root, "test", 8080)[0].url, "http://shop.test:8080");
    }
}
