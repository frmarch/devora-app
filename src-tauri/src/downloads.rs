//! Catalog of official downloads and zip installation into bin/<kind>/<version>.
use crate::config;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Emitter};

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Devora/0.1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Package {
    pub kind: String,
    pub version: String,
    pub folder: String,
    pub url: String,
    pub size: Option<String>,
}

#[derive(Clone, Serialize)]
struct Progress<'a> { folder: &'a str, kind: &'a str, received: u64, total: u64, stage: &'a str }

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder().user_agent(UA).build().map_err(|e| e.to_string())
}

/// PHP thread-safe x64 builds (php-cgi.exe runs them through mod_fcgid), from the official releases.json.
pub fn parse_php_releases(json: &str) -> Vec<Package> {
    let v: serde_json::Value = serde_json::from_str(json).unwrap_or_default();
    let mut out = Vec::new();
    if let Some(map) = v.as_object() {
        for (_, rel) in map {
            let Some(version) = rel.get("version").and_then(|x| x.as_str()) else { continue };
            let Some(obj) = rel.as_object() else { continue };
            let build = obj.iter().find(|(k, _)| k.starts_with("ts-") && k.ends_with("-x64"));
            if let Some((_, b)) = build {
                if let Some(path) = b.pointer("/zip/path").and_then(|x| x.as_str()) {
                    out.push(Package {
                        kind: "php".into(),
                        version: version.into(),
                        folder: format!("php-{version}"),
                        url: format!("https://downloads.php.net/~windows/releases/{path}"),
                        size: b.pointer("/zip/size").and_then(|x| x.as_str()).map(String::from),
                    });
                }
            }
        }
    }
    out.sort_by(|a, b| version_key(&b.version).cmp(&version_key(&a.version)));
    out
}

fn version_key(v: &str) -> Vec<u32> { v.split('.').map(|p| p.parse().unwrap_or(0)).collect() }

pub fn parse_apache_lounge(html: &str) -> Vec<Package> {
    let re = regex::Regex::new(r#"href="(/download/[^"]*/binaries/httpd-(2\.4\.\d+)-\d+-[Ww]in64-VS\d+\.zip)""#).unwrap();
    let mut out: Vec<Package> = re.captures_iter(html).map(|c| Package {
        kind: "apache".into(),
        version: c[2].to_string(),
        folder: format!("apache-{}", &c[2]),
        url: format!("https://www.apachelounge.com{}", &c[1]),
        size: None,
    }).collect();
    out.dedup_by(|a, b| a.version == b.version);
    out
}

/// mod_fcgid for Win64 (Apache Lounge). Newest Visual Studio build first; it provides FastCGI so each site can run its own PHP.
pub fn parse_mod_fcgid(html: &str) -> Vec<Package> {
    let re = regex::Regex::new(r#"href="(/download/VS(\d+)/modules/mod_fcgid-(\d+\.\d+\.\d+)-win64-VS\d+\.zip)""#).unwrap();
    let mut found: Vec<(u32, Package)> = re.captures_iter(html).map(|c| (c[2].parse().unwrap_or(0), Package {
        kind: "mod_fcgid".into(),
        version: c[3].to_string(),
        folder: format!("mod_fcgid-{}", &c[3]),
        url: format!("https://www.apachelounge.com{}", &c[1]),
        size: None,
    })).collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found.into_iter().map(|(_, p)| p).collect()
}

/// The mod_fcgid build to install when none is present.
pub async fn fcgid_package() -> Result<Package, String> {
    let html = client()?.get("https://www.apachelounge.com/download/").send().await
        .map_err(|e| format!("No se pudo consultar mod_fcgid: {e}"))?
        .text().await.map_err(|e| e.to_string())?;
    parse_mod_fcgid(&html).into_iter().next().ok_or_else(|| "No se encontró mod_fcgid para Win64 en Apache Lounge".to_string())
}

fn mysql_catalog() -> Vec<Package> {
    [("9.4", "9.4.0"), ("8.4", "8.4.6"), ("8.0", "8.0.43")].iter().map(|(series, v)| Package {
        kind: "mysql".into(),
        version: v.to_string(),
        folder: format!("mysql-{v}"),
        url: format!("https://cdn.mysql.com/archives/mysql-{series}/mysql-{v}-winx64.zip"),
        size: None,
    }).collect()
}

/// Mailpit's latest GitHub release: the Windows x64 zip asset.
pub fn parse_mailpit_release(json: &str) -> Option<Package> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let asset = v.get("assets")?.as_array()?.iter().find(|a| a.get("name").and_then(|n| n.as_str()) == Some("mailpit-windows-amd64.zip"))?;
    Some(Package {
        kind: "mailpit".into(),
        version: v.get("tag_name").and_then(|t| t.as_str()).unwrap_or("latest").into(),
        folder: String::new(),
        url: asset.get("browser_download_url")?.as_str()?.into(),
        size: None,
    })
}

/// The GitHub API allows 60 anonymous requests per hour per IP (shared offices hit that), so when it does not
/// answer, GitHub's stable "latest" redirect to the same asset is used.
pub async fn mailpit_package() -> Package {
    let from_api = async {
        let r = client().ok()?.get("https://api.github.com/repos/axllent/mailpit/releases/latest").send().await.ok()?;
        parse_mailpit_release(&r.text().await.ok()?)
    };
    from_api.await.unwrap_or_else(|| Package {
        kind: "mailpit".into(),
        version: "latest".into(),
        folder: String::new(),
        url: "https://github.com/axllent/mailpit/releases/latest/download/mailpit-windows-amd64.zip".into(),
        size: None,
    })
}

pub async fn catalog() -> Result<Vec<Package>, String> {
    let c = client()?;
    let mut all = Vec::new();
    match c.get("https://downloads.php.net/~windows/releases/releases.json").send().await {
        Ok(r) => all.extend(parse_php_releases(&r.text().await.unwrap_or_default())),
        Err(e) => return Err(format!("No se pudo consultar las versiones de PHP: {e}")),
    }
    if let Ok(r) = c.get("https://www.apachelounge.com/download/").send().await {
        let html = r.text().await.unwrap_or_default();
        all.extend(parse_apache_lounge(&html));
        all.extend(parse_mod_fcgid(&html));
    }
    all.extend(mysql_catalog());
    all.push(Package { kind: "phpmyadmin".into(), version: "latest".into(), folder: String::new(),
        url: "https://www.phpmyadmin.net/downloads/phpMyAdmin-latest-all-languages.zip".into(), size: None });
    all.push(Package { kind: "composer".into(), version: "latest".into(), folder: String::new(),
        url: "https://getcomposer.org/download/latest-stable/composer.phar".into(), size: None });
    all.push(mailpit_package().await);
    Ok(all)
}

/// Destination of a package: phpMyAdmin and Composer are single installs.
pub fn destination(p: &Package) -> PathBuf {
    if p.folder.is_empty() { config::bin_dir(&p.kind) } else { config::bin_dir(&p.kind).join(&p.folder) }
}

/// Chooses the real content root inside an extracted archive (Apache ships Apache24/, others one top folder).
pub fn content_root(extracted: &Path) -> PathBuf {
    if extracted.join("Apache24").is_dir() {
        return extracted.join("Apache24");
    }
    let entries: Vec<PathBuf> = std::fs::read_dir(extracted).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    if entries.len() == 1 && entries[0].is_dir() { entries[0].clone() } else { extracted.to_path_buf() }
}

/// Tauri wrapper: same work as `install_with`, reporting progress as "download-progress" events.
pub async fn install(app: AppHandle, p: Package) -> Result<(), String> {
    let (kind, folder) = (p.kind.clone(), if p.folder.is_empty() { p.kind.clone() } else { p.folder.clone() });
    install_with(p, move |received, total, stage| {
        let _ = app.emit("download-progress", Progress { folder: &folder, kind: &kind, received, total, stage });
    }).await
}

/// Downloads and installs a package; `progress(received, total, stage)` with stage download|extract|done.
pub async fn install_with(p: Package, progress: impl Fn(u64, u64, &str)) -> Result<(), String> {
    let dest = destination(&p);
    let key = if p.folder.is_empty() { p.kind.clone() } else { p.folder.clone() };
    let tmp = config::tmp_dir();
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let file_name = p.url.rsplit('/').next().unwrap_or("download.zip");
    let archive = tmp.join(file_name);

    let resp = client()?.get(&p.url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Descarga fallida ({}): {}", resp.status(), p.url));
    }
    let total = resp.content_length().unwrap_or(0);
    let mut file = std::fs::File::create(&archive).map_err(|e| e.to_string())?;
    let mut received = 0u64;
    let mut last = 0u64;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| e.to_string())?;
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        received += chunk.len() as u64;
        if received - last > 512 * 1024 {
            last = received;
            progress(received, total, "download");
        }
    }
    drop(file);
    progress(received, total, "extract");

    if p.kind == "composer" || p.kind == "wp-cli" {
        // Single-file phar installs: keep the file name from the URL (composer.phar, wp-cli.phar).
        std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
        std::fs::rename(&archive, dest.join(file_name)).map_err(|e| e.to_string())?;
        if p.kind == "composer" {
            std::fs::write(dest.join("composer.bat"), "@php \"%~dp0composer.phar\" %*\r\n").map_err(|e| e.to_string())?;
        }
    } else {
        let staging = tmp.join(format!("extract-{key}"));
        let _ = std::fs::remove_dir_all(&staging);
        let a = archive.clone();
        let s = staging.clone();
        tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
            let f = std::fs::File::open(&a).map_err(|e| e.to_string())?;
            zip::ZipArchive::new(f).map_err(|e| e.to_string())?.extract(&s).map_err(|e| e.to_string())
        }).await.map_err(|e| e.to_string())??;
        if dest.exists() {
            std::fs::remove_dir_all(&dest).map_err(|e| format!("No se pudo reemplazar {}: {e}", dest.display()))?;
        }
        std::fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::rename(content_root(&staging), &dest).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_dir_all(&staging);
        let _ = std::fs::remove_file(&archive);
    }
    progress(received, total, "done");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn php_picks_thread_safe_x64_newest_first() {
        let json = r#"{"8.3":{"version":"8.3.20","nts-vs16-x64":{"zip":{"path":"nts.zip"}},"ts-vs16-x64":{"zip":{"path":"php-8.3.20-Win32-vs16-x64.zip","size":"30MB"}},"ts-vs16-x86":{"zip":{"path":"x86.zip"}}},
                       "8.4":{"version":"8.4.5","ts-vs17-x64":{"zip":{"path":"php-8.4.5-Win32-vs17-x64.zip"}}}}"#;
        let p = parse_php_releases(json);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].version, "8.4.5");
        assert_eq!(p[1].url, "https://downloads.php.net/~windows/releases/php-8.3.20-Win32-vs16-x64.zip");
        assert_eq!(p[1].folder, "php-8.3.20");
    }

    #[test]
    fn mailpit_release_picks_windows_amd64_zip() {
        let json = r#"{"tag_name":"v1.21.8","assets":[{"name":"mailpit-linux-amd64.tar.gz","browser_download_url":"https://github.com/axllent/mailpit/releases/download/v1.21.8/mailpit-linux-amd64.tar.gz"},{"name":"mailpit-windows-amd64.zip","browser_download_url":"https://github.com/axllent/mailpit/releases/download/v1.21.8/mailpit-windows-amd64.zip"}]}"#;
        let p = parse_mailpit_release(json).unwrap();
        assert_eq!((p.kind.as_str(), p.version.as_str(), p.folder.as_str()), ("mailpit", "v1.21.8", ""));
        assert_eq!(p.url, "https://github.com/axllent/mailpit/releases/download/v1.21.8/mailpit-windows-amd64.zip");
        assert!(parse_mailpit_release(r#"{"tag_name":"v1","assets":[]}"#).is_none());
        assert_eq!(destination(&p), config::bin_dir("mailpit"));
    }

    #[test]
    fn apache_lounge_win64_only() {
        let html = r#"<a href="/download/VS18/binaries/httpd-2.4.72-261209-Win64-VS18.zip">x</a><a href="/download/VS18/binaries/httpd-2.4.72-261209-win32-vs18.zip">"#;
        let p = parse_apache_lounge(html);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].version, "2.4.72");
        assert_eq!(p[0].url, "https://www.apachelounge.com/download/VS18/binaries/httpd-2.4.72-261209-Win64-VS18.zip");
    }

    #[test]
    fn mod_fcgid_win64_newest_build_first() {
        let html = r#"<a href="/download/VS17/modules/mod_fcgid-2.3.10-win64-VS17.zip">a</a>
            <a href="/download/VS18/modules/mod_fcgid-2.3.10-win32-VS18.zip">b</a>
            <a href="/download/VS18/modules/mod_fcgid-2.3.10-win64-VS18.zip">c</a>
            <a href="/download/VS18/modules/mod_fcgid-2.3.10-win64-VS18.zip.asc">d</a>"#;
        let p = parse_mod_fcgid(html);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].kind, "mod_fcgid");
        assert_eq!(p[0].version, "2.3.10");
        assert_eq!(p[0].folder, "mod_fcgid-2.3.10");
        assert_eq!(p[0].url, "https://www.apachelounge.com/download/VS18/modules/mod_fcgid-2.3.10-win64-VS18.zip");
        assert!(p[1].url.contains("/VS17/"));
        assert!(parse_mod_fcgid("<html>nothing</html>").is_empty());
    }

    #[test]
    fn content_root_unwraps_single_folder_and_apache24() {
        let base = std::env::temp_dir().join(format!("devora-cr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("one/mysql-8.4.6-winx64/bin")).unwrap();
        assert!(content_root(&base.join("one")).ends_with("mysql-8.4.6-winx64"));
        std::fs::create_dir_all(base.join("ap/Apache24/bin")).unwrap();
        std::fs::write(base.join("ap/ReadMe.txt"), "").unwrap();
        assert!(content_root(&base.join("ap")).ends_with("Apache24"));
        std::fs::create_dir_all(base.join("php/ext")).unwrap();
        std::fs::write(base.join("php/php.exe"), "").unwrap();
        assert_eq!(content_root(&base.join("php")), base.join("php"));
    }
}
