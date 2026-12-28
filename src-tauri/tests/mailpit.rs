//! Real Mailpit run: downloads it, starts it on 21025/28025, sends a message over SMTP and reads it back.
//! `cargo test --test mailpit -- --ignored --nocapture` (network; temp DEVORA_HOME; never touches the real install).
use app_lib::{config, downloads, mail, services};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};

const SMTP: u16 = 21025;
const UI: u16 = 28025;

struct Guard(services::Services);
impl Drop for Guard {
    fn drop(&mut self) { self.0.stop_mailpit(); }
}

fn port_free(port: u16) -> bool { TcpListener::bind(("127.0.0.1", port)).is_ok() }

/// Minimal SMTP dialogue: every command waits for its reply code.
fn send_mail(subject: &str) {
    let s = TcpStream::connect(("127.0.0.1", SMTP)).expect("connect SMTP");
    s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
    let mut r = BufReader::new(s.try_clone().unwrap());
    let mut w = s;
    let mut reply = |expect: &str| {
        let mut line = String::new();
        loop {
            line.clear();
            r.read_line(&mut line).unwrap();
            if line.len() < 4 || line.as_bytes()[3] != b'-' { break; }
        }
        assert!(line.starts_with(expect), "expected {expect}, got {line:?}");
    };
    reply("220");
    for (cmd, code) in [("EHLO devora.test", "250"), ("MAIL FROM:<devora@localhost>", "250"), ("RCPT TO:<ana@example.com>", "250"), ("DATA", "354")] {
        write!(w, "{cmd}\r\n").unwrap();
        reply(code);
    }
    write!(w, "From: Devora <devora@localhost>\r\nTo: ana@example.com\r\nSubject: {subject}\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Hola desde <b>Devora</b></p>\r\n.\r\n").unwrap();
    reply("250");
    write!(w, "QUIT\r\n").unwrap();
    reply("221");
}

#[test]
#[ignore]
fn mailpit_receives_and_lists_mail() {
    let home = std::env::temp_dir().join(format!("devora-mailpit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::env::set_var("DEVORA_HOME", &home);
    println!("DEVORA_HOME={}", home.display());
    let s = config::Settings { www_dir: home.join("sites"), mail_smtp_port: SMTP, mail_ui_port: UI, ..Default::default() };
    config::ensure_layout(&s).unwrap();
    let rt = tauri::async_runtime::handle();

    let pkg = rt.block_on(downloads::mailpit_package());
    println!("installing {}", pkg.url);
    rt.block_on(downloads::install_with(pkg, |_, _, _| {})).expect("install mailpit");
    assert!(services::mailpit_exe().is_file());

    let mut g = Guard(services::Services::default());
    g.0.start_mailpit(&s).expect("start mailpit");
    assert!(g.0.mailpit_running());
    // A second start while running is a no-op; a busy port is reported in Spanish.
    g.0.start_mailpit(&s).unwrap();
    let mut other = services::Services::default();
    let err = other.start_mailpit(&s).unwrap_err();
    assert!(err.contains("ocupado"), "{err}");

    assert_eq!(rt.block_on(mail::list(UI)).unwrap().messages.len(), 0);
    send_mail("Pedido #1042");
    let list = rt.block_on(mail::list(UI)).unwrap();
    println!("{list:?}");
    assert_eq!((list.total, list.unread), (1, 1));
    let m = &list.messages[0];
    assert_eq!((m.subject.as_str(), m.read), ("Pedido #1042", false));
    assert_eq!(m.from.as_ref().unwrap().address, "devora@localhost");
    assert_eq!(m.to[0].address, "ana@example.com");
    assert_eq!(rt.block_on(mail::unread(UI)), Some(1));

    let d = rt.block_on(mail::get(UI, &m.id)).unwrap();
    println!("{d:?}");
    assert!(d.html.contains("<b>Devora</b>"));
    assert!(d.headers.iter().any(|h| h.name == "Subject" && h.value == "Pedido #1042"));
    assert_eq!(rt.block_on(mail::unread(UI)), Some(0), "opening a message marks it read");

    rt.block_on(mail::delete_all(UI)).unwrap();
    assert_eq!(rt.block_on(mail::list(UI)).unwrap().messages.len(), 0);

    g.0.stop_mailpit();
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(port_free(SMTP) && port_free(UI), "ports must be free after stop");
    drop(g);
    let _ = std::fs::remove_dir_all(&home);
}
