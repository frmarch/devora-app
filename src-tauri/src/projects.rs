//! Project discovery: every folder in the projects root becomes `<folder>.<tld>`.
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
        projects.push(Project { name, host, url, path, docroot, kind });
    }
    projects.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    projects
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("applocal-test-{name}-{}", std::process::id()));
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
