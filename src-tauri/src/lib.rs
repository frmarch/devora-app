pub mod config;
pub mod dbio;
pub mod downloads;
pub mod mail;
pub mod htaccess;
pub mod proc;
pub mod projects;
pub mod services;
pub mod sites;
pub mod ssl;
mod tray;

use config::Settings;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::Mutex;
use tauri::{Emitter, Manager, State};

pub struct AppState {
    settings: Mutex<Settings>,
    services: Mutex<services::Services>,
    last_hosts: Mutex<Vec<String>>,
    /// Tray state: starts in progress, whether the last start failed, last known running count.
    starting: AtomicUsize,
    start_failed: AtomicBool,
    last_running: AtomicUsize,
    /// Unread Mailpit emails, refreshed by the tray thread only while Mailpit runs.
    last_unread: AtomicUsize,
    tray_key: AtomicUsize,
}

type Res<T> = Result<T, String>;

#[derive(Serialize)]
struct Status {
    apache: bool,
    mysql: bool,
    php: Option<String>,
    apache_version: Option<String>,
    mysql_version: Option<String>,
    phpmyadmin: bool,
    composer: bool,
    mailpit: bool,
    mailpit_installed: bool,
    base_dir: PathBuf,
}

fn dir_name(p: Option<PathBuf>) -> Option<String> {
    p.and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
}

#[tauri::command]
fn get_settings(state: State<AppState>) -> Settings { state.settings.lock().unwrap().clone() }

#[tauri::command]
fn save_settings(state: State<AppState>, settings: Settings) -> Res<()> {
    let mut s = settings;
    s.tld = projects::normalize_tld(&s.tld);
    if s.tld.is_empty() || !s.tld.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err("El dominio debe contener solo letras, números o guiones (ej: test).".into());
    }
    config::ensure_layout(&s)?;
    config::save(&s)?;
    *state.settings.lock().unwrap() = s;
    Ok(())
}

#[tauri::command]
fn get_status(state: State<AppState>) -> Status {
    let s = state.settings.lock().unwrap().clone();
    let mut sv = state.services.lock().unwrap();
    Status {
        apache: sv.apache_running(),
        mysql: sv.mysql_running(),
        php: dir_name(services::selected("php", &s.php_version)),
        apache_version: dir_name(services::selected("apache", &s.apache_version)),
        mysql_version: dir_name(services::selected("mysql", &s.mysql_version)),
        phpmyadmin: config::bin_dir("phpmyadmin").join("index.php").is_file(),
        composer: config::bin_dir("composer").join("composer.phar").is_file(),
        mailpit: sv.mailpit_running(),
        mailpit_installed: services::mailpit_exe().is_file(),
        base_dir: config::base_dir(),
    }
}

#[tauri::command]
fn list_projects(state: State<AppState>) -> Vec<projects::Project> {
    let s = state.settings.lock().unwrap().clone();
    projects::scan_with(&s)
}

/// Regenerates vhosts and hosts entries; restarts Apache when vhosts changed while running.
fn sync_inner(state: &AppState) -> Res<bool> {
    let s = state.settings.lock().unwrap().clone();
    let list = projects::scan_with(&s);
    let dir = config::etc_dir().join("apache").join("sites-enabled");
    let names: Vec<String> = list.iter().map(|p| p.host.clone()).collect();
    // HTTPS blocks only when the certificate is ready; start_apache reports why it is not.
    let mut s_ssl = s.clone();
    if s.https_enabled {
        match services::selected("apache", &s.apache_version) {
            Some(apache) => s_ssl.https_enabled = ssl::prepare(&apache, &names).is_ok(),
            None => s_ssl.https_enabled = false,
        }
    }
    let changed = sites::write_vhosts(&dir, &list, s.http_port, ssl::vhost_ssl(&s_ssl).as_ref()).map_err(|e| e.to_string())?;
    let hosts = sites::host_entries(&names);
    let mut last = state.last_hosts.lock().unwrap();
    if s.manage_hosts && *last != hosts {
        sites::apply_hosts(&hosts)?;
        *last = hosts;
    }
    drop(last);
    let mut sv = state.services.lock().unwrap();
    if changed && sv.apache_running() {
        sv.stop_apache();
        sv.start_apache(&s)?;
    }
    Ok(changed)
}

#[tauri::command]
async fn sync_sites(state: State<'_, AppState>) -> Res<bool> { sync_inner(&state) }

/// PHP runs through mod_fcgid: downloads it (Apache Lounge) the first time Apache is started.
pub async fn ensure_fcgid(app: &tauri::AppHandle) -> Res<()> {
    if services::fcgid_module().is_some() { return Ok(()); }
    downloads::install(app.clone(), downloads::fcgid_package().await?).await?;
    services::fcgid_module().map(|_| ()).ok_or_else(|| "mod_fcgid se descargó pero no contiene mod_fcgid.so".to_string())
}

/// Starts a service; `Some(msg)` is a non-fatal warning (Apache running without HTTPS).
fn start_inner(app: &tauri::AppHandle, state: &AppState, name: &str) -> Res<Option<String>> {
    use std::sync::atomic::Ordering::Relaxed;
    let s = state.settings.lock().unwrap().clone();
    if name == "apache" {
        // A declined UAC prompt must not keep Apache from starting; vhosts are still written.
        let _ = sync_inner(state);
    }
    state.starting.fetch_add(1, Relaxed);
    tray::refresh(app);
    let r = {
        let mut sv = state.services.lock().unwrap();
        match name {
            "apache" => sv.start_apache(&s),
            "mysql" => sv.start_mysql(&s).map(|_| None),
            "mailpit" => sv.start_mailpit(&s).map(|_| None),
            _ => Err(format!("Servicio desconocido: {name}")),
        }
    };
    state.start_failed.store(r.is_err(), Relaxed);
    state.starting.fetch_sub(1, Relaxed);
    tray::refresh(app);
    r
}

fn stop_inner(state: &AppState, name: &str) -> Res<()> {
    let s = state.settings.lock().unwrap().clone();
    let mut sv = state.services.lock().unwrap();
    match name {
        "apache" => sv.stop_apache(),
        "mysql" => sv.stop_mysql(&s),
        "mailpit" => sv.stop_mailpit(),
        _ => return Err(format!("Servicio desconocido: {name}")),
    }
    state.start_failed.store(false, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
async fn start_service(app: tauri::AppHandle, state: State<'_, AppState>, name: String) -> Res<Option<String>> {
    if name == "apache" { ensure_fcgid(&app).await?; }
    start_inner(&app, &state, &name)
}

#[tauri::command]
async fn stop_service(app: tauri::AppHandle, state: State<'_, AppState>, name: String) -> Res<()> {
    let r = stop_inner(&state, &name);
    tray::refresh(&app);
    r
}

#[tauri::command]
fn installed_versions() -> serde_json::Value {
    serde_json::json!({
        "php": config::installed("php"),
        "apache": config::installed("apache"),
        "mysql": config::installed("mysql"),
    })
}

#[tauri::command]
async fn available_versions() -> Res<Vec<downloads::Package>> { downloads::catalog().await }

#[tauri::command]
async fn install_package(app: tauri::AppHandle, package: downloads::Package) -> Res<()> {
    downloads::install(app, package).await
}

/// Selects the active version of a component; Apache restarts if PHP/Apache changed while running.
#[tauri::command]
async fn set_version(state: State<'_, AppState>, kind: String, folder: String) -> Res<()> {
    if !config::installed(&kind).contains(&folder) {
        return Err(format!("{folder} no está instalado"));
    }
    let s = {
        let mut s = state.settings.lock().unwrap();
        match kind.as_str() {
            "php" => s.php_version = Some(folder),
            "apache" => s.apache_version = Some(folder),
            "mysql" => s.mysql_version = Some(folder),
            _ => return Err(format!("Componente desconocido: {kind}")),
        }
        config::save(&s)?;
        s.clone()
    };
    let mut sv = state.services.lock().unwrap();
    if kind == "mysql" && sv.mysql_running() {
        sv.stop_mysql(&s);
        sv.start_mysql(&s)?;
    } else if kind != "mysql" && sv.apache_running() {
        sv.stop_apache();
        sv.start_apache(&s)?;
    }
    Ok(())
}

/// Chooses the PHP of one project (None = global). Rewrites the vhosts and restarts Apache if it is running.
#[tauri::command]
async fn set_project_php(state: State<'_, AppState>, name: String, folder: Option<String>) -> Res<()> {
    let s = {
        let mut s = state.settings.lock().unwrap();
        if !projects::scan(&s.www_dir, &s.tld, s.http_port).iter().any(|p| p.name == name) {
            return Err(format!("No existe el proyecto {name}"));
        }
        match folder {
            Some(f) => {
                if !config::installed("php").contains(&f) { return Err(format!("{f} no está instalado")); }
                s.project_php.insert(name, f);
            }
            None => { s.project_php.remove(&name); }
        }
        config::save(&s)?;
        s.clone()
    };
    // php-cgi needs its php.ini (extensions, limits, CA bundle) before the first request.
    let ca = services::ensure_ca_bundle();
    let mail = services::mail_port(&s);
    for p in projects::scan_with(&s).iter().filter_map(|p| p.php.as_ref()) {
        services::ensure_php_ini(&config::bin_dir("php").join(p), ca.as_deref(), mail)?;
    }
    sync_inner(&state).map(|_| ())
}

/// Moves php_value/php_flag lines of the project's .htaccess to its .user.ini. Returns how many lines moved.
#[tauri::command]
fn convert_htaccess(state: State<AppState>, name: String) -> Res<usize> {
    let s = state.settings.lock().unwrap().clone();
    let p = projects::scan(&s.www_dir, &s.tld, s.http_port).into_iter().find(|p| p.name == name)
        .ok_or_else(|| format!("No existe el proyecto {name}"))?;
    htaccess::convert_project(&p.docroot)
}

fn db_name(raw: &str) -> Res<String> {
    let n: String = raw.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if n.is_empty() || n.len() > 64 { Err("Nombre de base de datos inválido".into()) } else { Ok(n) }
}

#[tauri::command]
async fn create_database(state: State<'_, AppState>, name: String) -> Res<String> {
    let n = db_name(&name)?;
    let s = state.settings.lock().unwrap().clone();
    let sv = state.services.lock().unwrap();
    sv.mysql_exec(&s, &format!("CREATE DATABASE IF NOT EXISTS `{n}` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci"))?;
    Ok(n)
}

#[tauri::command]
async fn list_databases(state: State<'_, AppState>) -> Res<Vec<String>> {
    let s = state.settings.lock().unwrap().clone();
    let sv = state.services.lock().unwrap();
    let out = sv.mysql_exec(&s, "SHOW DATABASES")?;
    const SYSTEM: [&str; 4] = ["information_schema", "mysql", "performance_schema", "sys"];
    Ok(out.lines().map(str::trim).filter(|l| !l.is_empty() && !SYSTEM.contains(l)).map(String::from).collect())
}

#[tauri::command]
async fn list_mails(state: State<'_, AppState>) -> Res<mail::MailList> {
    let port = state.settings.lock().unwrap().mail_ui_port;
    mail::list(port).await
}

#[tauri::command]
async fn get_mail(state: State<'_, AppState>, id: String) -> Res<mail::MailDetail> {
    let port = state.settings.lock().unwrap().mail_ui_port;
    mail::get(port, &id).await
}

#[tauri::command]
async fn delete_all_mails(state: State<'_, AppState>) -> Res<()> {
    let port = state.settings.lock().unwrap().mail_ui_port;
    mail::delete_all(port).await
}

#[derive(serde::Deserialize)]
struct ImportRequest {
    file: PathBuf,
    db: String,
    /// Drop the database first (the UI asks for confirmation).
    empty: bool,
    /// Project whose WordPress database gets the URL replacement (needs `from` and `to`).
    project: Option<String>,
    from: Option<String>,
    to: Option<String>,
}

#[derive(Serialize)]
struct ImportOutcome {
    db: String,
    replacements: Option<u64>,
    /// The import worked but the URL replacement did not.
    replace_error: Option<String>,
}

#[derive(Clone, Serialize)]
struct DbProgress { op: &'static str, db: String, read: u64, total: u64 }

fn require_mysql(state: &AppState) -> Res<()> {
    if state.services.lock().unwrap().mysql_running() { Ok(()) } else { Err("MySQL está detenido. Inícialo primero.".into()) }
}

/// Imports a .sql/.sql.gz/.zip dump into `db` (created if missing), optionally replacing the site URL with WP-CLI.
#[tauri::command]
async fn import_database(app: tauri::AppHandle, state: State<'_, AppState>, req: ImportRequest) -> Res<ImportOutcome> {
    require_mysql(&state)?;
    let s = state.settings.lock().unwrap().clone();
    let db = db_name(&req.db)?;
    if req.empty { dbio::validate_source(&req.file)?; }
    dbio::prepare_db(&state.services.lock().unwrap(), &s, &db, req.empty)?;
    let (a, s2, d, file) = (app.clone(), s.clone(), db.clone(), req.file.clone());
    tauri::async_runtime::spawn_blocking(move || {
        let mut last = 0u64;
        dbio::import_sql(&s2, &d, &file, |read, total| {
            if read != last { last = read; let _ = a.emit("db-progress", DbProgress { op: "import", db: d.clone(), read, total }); }
        })
    }).await.map_err(|e| e.to_string())??;

    let mut out = ImportOutcome { db: db.clone(), replacements: None, replace_error: None };
    if let (Some(name), Some(from), Some(to)) = (req.project, req.from, req.to) {
        let result: Res<u64> = async {
            let project = projects::scan(&s.www_dir, &s.tld, s.http_port).into_iter().find(|p| p.name == name)
                .ok_or(format!("No existe el proyecto {name}"))?;
            let phar = dbio::ensure_wp_cli().await?;
            tauri::async_runtime::spawn_blocking(move || dbio::replace_urls(&s, &project, &db, &from, &to, &phar))
                .await.map_err(|e| e.to_string())?
        }.await;
        match result { Ok(n) => out.replacements = Some(n), Err(e) => out.replace_error = Some(e) }
    }
    Ok(out)
}

/// Exports `db` to a gzip-compressed SQL file at `dest`.
#[tauri::command]
async fn export_database(app: tauri::AppHandle, state: State<'_, AppState>, db: String, dest: PathBuf) -> Res<()> {
    require_mysql(&state)?;
    if db.is_empty() || db.starts_with('-') { return Err("Nombre de base de datos inválido".into()); }
    let s = state.settings.lock().unwrap().clone();
    tauri::async_runtime::spawn_blocking(move || {
        dbio::export_sql(&s, &db, &dest, |read| {
            let _ = app.emit("db-progress", DbProgress { op: "export", db: db.clone(), read, total: 0 });
        })
    }).await.map_err(|e| e.to_string())?
}

/// PATH with the PHP of `project` (the global one when None or not overridden), the MySQL client and Composer first,
/// for terminals and project creation.
fn tool_path(s: &Settings, project: Option<&str>) -> std::ffi::OsString {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(p) = projects::php_dir_for(s, project) { dirs.push(p); }
    if let Some(m) = services::selected("mysql", &s.mysql_version) { dirs.push(m.join("bin")); }
    dirs.push(config::bin_dir("composer"));
    let current = std::env::var_os("PATH").unwrap_or_default();
    std::env::join_paths(dirs.into_iter().chain(std::env::split_paths(&current))).unwrap_or(current)
}

#[tauri::command]
fn open_terminal(state: State<AppState>, path: Option<PathBuf>) -> Res<()> {
    let s = state.settings.lock().unwrap().clone();
    let cwd = path.unwrap_or(s.www_dir.clone());
    let project = cwd.parent().filter(|p| *p == s.www_dir.as_path()).and_then(|_| cwd.file_name()).map(|n| n.to_string_lossy().to_string());
    std::process::Command::new("cmd")
        .args(["/C", "start", "Devora", "cmd", "/K", "echo Devora terminal: php, mysql y composer disponibles"])
        .current_dir(cwd).env("PATH", tool_path(&s, project.as_deref())).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

fn log_file(name: &str) -> Res<&'static str> {
    match name {
        "apache" => Ok("apache_error.log"),
        "access" => Ok("apache_access.log"),
        "mysql" => Ok("mysql_error.log"),
        _ => Err("Log desconocido".into()),
    }
}

/// Truncates in place: Apache keeps its log open on Windows, so delete/recreate would fail.
fn truncate_log(path: &std::path::Path) -> Res<()> {
    if !path.exists() { return Ok(()); }
    std::fs::OpenOptions::new().write(true).open(path)
        .and_then(|f| f.set_len(0))
        .map_err(|e| format!("No se pudo limpiar el registro: {e}"))
}

#[tauri::command]
fn clear_log(name: String) -> Res<()> {
    truncate_log(&config::logs_dir().join(log_file(&name)?))
}

/// Opens a folder in Windows Explorer. Done from Rust: the opener plugin's JS open-path is not permitted for the window.
#[tauri::command]
fn open_folder(app: tauri::AppHandle, path: PathBuf) -> Res<()> {
    use tauri_plugin_opener::OpenerExt;
    if !path.is_dir() {
        return Err(format!("La carpeta no existe: {}", path.display()));
    }
    app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|e| format!("No se pudo abrir la carpeta: {e}"))
}

#[tauri::command]
fn read_log(name: String) -> Res<String> {
    let file = log_file(&name)?;
    let s = std::fs::read_to_string(config::logs_dir().join(file)).unwrap_or_default();
    let lines: Vec<&str> = s.lines().collect();
    Ok(lines[lines.len().saturating_sub(300)..].join("\n"))
}

/// Creates a new project folder: blank, WordPress (official zip) or Bedrock/Laravel (Composer).
#[tauri::command]
async fn create_project(app: tauri::AppHandle, state: State<'_, AppState>, name: String, template: String) -> Res<()> {
    let s = state.settings.lock().unwrap().clone();
    let label = projects::host_label(&name).ok_or("Nombre de proyecto inválido")?;
    let dir = s.www_dir.join(&label);
    if dir.exists() {
        return Err(format!("Ya existe la carpeta {}", dir.display()));
    }
    match template.as_str() {
        "blank" => {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            std::fs::write(dir.join("index.php"), "<?php\nphpinfo();\n").map_err(|e| e.to_string())?;
        }
        "wordpress" => {
            let pkg = downloads::Package { kind: "wordpress-tmp".into(), version: "latest".into(), folder: label.clone(),
                url: "https://wordpress.org/latest.zip".into(), size: None };
            downloads::install(app, pkg.clone()).await?;
            std::fs::rename(downloads::destination(&pkg), &dir).map_err(|e| e.to_string())?;
        }
        "bedrock" | "laravel" => {
            let php = projects::php_dir_for(&s, Some(&label)).ok_or("Instala PHP primero")?;
            let phar = config::bin_dir("composer").join("composer.phar");
            if !phar.is_file() { return Err("Instala Composer primero (sección Versiones)".into()); }
            let pkg = if template == "bedrock" { "roots/bedrock" } else { "laravel/laravel" };
            let out = proc::command(php.join("php.exe")).arg(&phar)
                .args(["create-project", pkg, &label, "--no-interaction", "--prefer-dist"])
                .current_dir(&s.www_dir).env("PATH", tool_path(&s, Some(&label))).output().map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err(format!("Composer falló:\n{}", String::from_utf8_lossy(&out.stderr)));
            }
        }
        _ => return Err("Plantilla desconocida".into()),
    }
    if template != "blank" && state.services.lock().unwrap().mysql_running() {
        let n = db_name(&label)?;
        let sv = state.services.lock().unwrap();
        let _ = sv.mysql_exec(&s, &format!("CREATE DATABASE IF NOT EXISTS `{n}` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci"));
    }
    let _ = sync_inner(&state);
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let settings = config::load();
    let _ = config::ensure_layout(&settings);
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(AppState {
            settings: Mutex::new(settings),
            services: Mutex::new(services::Services::default()),
            last_hosts: Mutex::new(Vec::new()),
            starting: AtomicUsize::new(0),
            start_failed: AtomicBool::new(false),
            last_running: AtomicUsize::new(0),
            last_unread: AtomicUsize::new(0),
            tray_key: AtomicUsize::new(0),
        })
        .setup(|app| {
            tray::setup(app.handle())?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the main window hides it to the tray; "Salir" quits.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_settings, save_settings, get_status, list_projects, sync_sites, start_service, stop_service,
            installed_versions, available_versions, install_package, set_version, create_database,
            list_databases, open_terminal, read_log, clear_log, open_folder, create_project, list_mails, get_mail, delete_all_mails,
            import_database, export_database, set_project_php, convert_htaccess
        ])
        .build(tauri::generate_context!())
        .expect("error while building Devora")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                let state = app.state::<AppState>();
                let s = state.settings.lock().unwrap().clone();
                let mut sv = state.services.lock().unwrap();
                sv.stop_apache();
                sv.stop_mysql(&s);
                sv.stop_mailpit();
            }
        });
}

#[cfg(test)]
mod log_tests {
    use super::*;

    #[test]
    fn truncate_log_empties_file_in_place() {
        let dir = std::env::temp_dir().join(format!("devora-clearlog-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("apache_error.log");
        std::fs::write(&f, "linea 1\nlinea 2\n").unwrap();
        truncate_log(&f).unwrap();
        assert_eq!(std::fs::metadata(&f).unwrap().len(), 0);
        truncate_log(&dir.join("no-existe.log")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
