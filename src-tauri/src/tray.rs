//! System tray: state icon, tooltip and menu.
use crate::{start_inner, stop_inner, AppState};
use std::sync::atomic::Ordering;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_opener::OpenerExt;

const ID: &str = "main";

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum TrayState { Activo, Iniciando, Detenido, Error }

/// `running` is how many of the two services (Apache, MySQL) are up. Partial counts as active.
pub fn state_of(starting: bool, failed: bool, running: usize) -> TrayState {
    if starting { TrayState::Iniciando }
    else if failed && running < 2 { TrayState::Error }
    else if running > 0 { TrayState::Activo }
    else { TrayState::Detenido }
}

pub fn tooltip(running: usize, unread: usize) -> String {
    let base = format!("Devora: {running} de 2 servicios activos");
    match unread {
        0 => base,
        1 => format!("{base} · 1 correo nuevo"),
        n => format!("{base} · {n} correos nuevos"),
    }
}

/// True when the Windows taskbar uses the light theme (=> "barra-clara" icons).
fn light_taskbar() -> bool {
    let out = crate::proc::command("reg")
        .args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "/v", "SystemUsesLightTheme"])
        .output();
    match out {
        Ok(o) => String::from_utf8_lossy(&o.stdout).contains("0x1"),
        Err(_) => false,
    }
}

fn icon(state: TrayState, light: bool) -> Image<'static> {
    let bytes: &[u8] = match (state, light) {
        (TrayState::Activo, true) => include_bytes!("../icons/tray/activo-barra-clara.ico"),
        (TrayState::Activo, false) => include_bytes!("../icons/tray/activo-barra-oscura.ico"),
        (TrayState::Iniciando, true) => include_bytes!("../icons/tray/iniciando-barra-clara.ico"),
        (TrayState::Iniciando, false) => include_bytes!("../icons/tray/iniciando-barra-oscura.ico"),
        (TrayState::Detenido, true) => include_bytes!("../icons/tray/detenido-barra-clara.ico"),
        (TrayState::Detenido, false) => include_bytes!("../icons/tray/detenido-barra-oscura.ico"),
        (TrayState::Error, true) => include_bytes!("../icons/tray/error-barra-clara.ico"),
        (TrayState::Error, false) => include_bytes!("../icons/tray/error-barra-oscura.ico"),
    };
    Image::from_bytes(bytes).expect("tray icon").to_owned()
}

/// Current (state, running count). While a service operation holds the mutex the last known count is reused.
fn current(app: &AppHandle) -> (TrayState, usize) {
    let st = app.state::<AppState>();
    let running = match st.services.try_lock() {
        Ok(mut sv) => {
            let n = sv.apache_running() as usize + sv.mysql_running() as usize;
            st.last_running.store(n, Ordering::Relaxed);
            n
        }
        Err(_) => st.last_running.load(Ordering::Relaxed),
    };
    let starting = st.starting.load(Ordering::Relaxed) > 0;
    (state_of(starting, st.start_failed.load(Ordering::Relaxed), running), running)
}

/// Re-reads service state and updates the tray icon and tooltip.
pub fn refresh(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(ID) else { return };
    let (state, running) = current(app);
    let st = app.state::<AppState>();
    let key = (state as usize) * 8 + running;
    let light = light_taskbar();
    let key = key * 2 + light as usize;
    let unread = st.last_unread.load(Ordering::Relaxed);
    let key = key * 1000 + unread.min(999);
    // Skip redundant icon updates; the tooltip is cheap but follows the same key.
    if st.tray_key.swap(key + 1, Ordering::Relaxed) == key + 1 { return; }
    let _ = tray.set_icon(Some(icon(state, light)));
    let _ = tray.set_tooltip(Some(tooltip(running, unread)));
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

/// Runs start/stop of both services off the UI thread, then refreshes tray and UI.
fn all(app: &AppHandle, start: bool) {
    let app = app.clone();
    std::thread::spawn(move || {
        let st = app.state::<AppState>();
        let mailpit = crate::services::mailpit_exe().is_file();
        for name in ["mysql", "apache", "mailpit"].into_iter().filter(|n| *n != "mailpit" || mailpit) {
            if start && name == "apache" { let _ = tauri::async_runtime::block_on(crate::ensure_fcgid(&app)); }
            let _ = if start { start_inner(&app, &st, name).map(|_| ()) } else { stop_inner(&st, name) };
        }
        refresh(&app);
        let _ = app.emit("services-changed", ());
    });
}

/// Updates the unread-email count, asking Mailpit only while it is running.
fn poll_unread(app: &AppHandle) {
    let st = app.state::<AppState>();
    let up = match st.services.try_lock() {
        Ok(mut sv) => sv.mailpit_running(),
        Err(_) => return, // a service operation is in progress; keep the last known count
    };
    let unread = if up {
        let port = st.settings.lock().unwrap().mail_ui_port;
        tauri::async_runtime::block_on(crate::mail::unread(port)).unwrap_or(0)
    } else { 0 };
    st.last_unread.store(unread as usize, Ordering::Relaxed);
}

pub fn setup(app: &AppHandle) -> tauri::Result<()> {
    let menu = Menu::with_items(app, &[
        &MenuItem::with_id(app, "open", "Abrir Devora", true, None::<&str>)?,
        &MenuItem::with_id(app, "start_all", "Iniciar todo", true, None::<&str>)?,
        &MenuItem::with_id(app, "stop_all", "Detener todo", true, None::<&str>)?,
        &PredefinedMenuItem::separator(app)?,
        &MenuItem::with_id(app, "sites", "Abrir carpeta de sitios", true, None::<&str>)?,
        &MenuItem::with_id(app, "pma", "phpMyAdmin", true, None::<&str>)?,
        &PredefinedMenuItem::separator(app)?,
        &MenuItem::with_id(app, "quit", "Salir", true, None::<&str>)?,
    ])?;
    let (state, running) = current(app);
    TrayIconBuilder::with_id(ID)
        .icon(icon(state, light_taskbar()))
        .tooltip(tooltip(running, 0))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "open" => show_main(app),
            "start_all" => all(app, true),
            "stop_all" => all(app, false),
            "sites" => {
                let dir = app.state::<AppState>().settings.lock().unwrap().www_dir.clone();
                let _ = app.opener().open_path(dir.to_string_lossy(), None::<&str>);
            }
            "pma" => {
                let port = app.state::<AppState>().settings.lock().unwrap().http_port;
                let _ = app.opener().open_url(format!("http://localhost:{port}/phpmyadmin"), None::<&str>);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
                show_main(tray.app_handle());
            }
        })
        .build(app)?;
    let handle = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(3));
        poll_unread(&handle);
        refresh(&handle);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_and_tooltip() {
        assert_eq!(state_of(false, false, 0), TrayState::Detenido);
        assert_eq!(state_of(false, false, 1), TrayState::Activo);
        assert_eq!(state_of(false, false, 2), TrayState::Activo);
        assert_eq!(state_of(true, true, 0), TrayState::Iniciando);
        assert_eq!(state_of(false, true, 0), TrayState::Error);
        assert_eq!(tooltip(1, 0), "Devora: 1 de 2 servicios activos");
        assert_eq!(tooltip(2, 1), "Devora: 2 de 2 servicios activos · 1 correo nuevo");
        assert_eq!(tooltip(2, 3), "Devora: 2 de 2 servicios activos · 3 correos nuevos");
    }
}
