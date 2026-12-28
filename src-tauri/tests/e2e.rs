//! Real end-to-end run: downloads binaries and drives Apache/MySQL headless.
//! `cargo test --test e2e -- --ignored --nocapture` (network + heavy; ports 8080/3307; never touches the hosts file).
use app_lib::{config, downloads, projects, services, sites};
use std::net::TcpListener;
use std::path::Path;

struct Guard(services::Services, config::Settings);
impl Drop for Guard {
    fn drop(&mut self) {
        self.0.stop_apache();
        self.0.stop_mysql(&self.1);
    }
}

fn newest(cat: &[downloads::Package], kind: &str, prefix: &str) -> downloads::Package {
    cat.iter().find(|p| p.kind == kind && p.version.starts_with(prefix))
        .unwrap_or_else(|| panic!("no {kind} {prefix}* in catalog")).clone()
}

fn pid_alive(pid: u32) -> bool {
    let out = std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
}

fn port_free(port: u16) -> bool { TcpListener::bind(("127.0.0.1", port)).is_ok() }

async fn get(host: &str, path: &str) -> (u16, String) {
    let r = reqwest::Client::new().get(format!("http://127.0.0.1:8080{path}")).header("Host", host).send().await
        .unwrap_or_else(|e| panic!("GET {host}{path}: {e}"));
    (r.status().as_u16(), r.text().await.unwrap())
}

fn write(p: &Path, body: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

#[test]
#[ignore]
fn full_stack_real_binaries() {
    let home = std::env::temp_dir().join(format!("devora-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::env::set_var("DEVORA_HOME", &home);
    std::env::set_var("DEVORA_SKIP_TRUST", "1"); // never add the test CA to the real Windows store
    println!("DEVORA_HOME={}", home.display());

    let mut s = config::Settings { www_dir: home.join("sites"), http_port: 8080, mysql_port: 3307, manage_hosts: false, https_enabled: true, https_port: 8443, ..Default::default() };
    config::ensure_layout(&s).unwrap();
    let rt = tauri::async_runtime::handle();

    let cat = rt.block_on(downloads::catalog()).expect("catalog");
    let php83 = newest(&cat, "php", "8.3.");
    let php84 = newest(&cat, "php", "8.4.");
    let apache = cat.iter().find(|p| p.kind == "apache").expect("apache in catalog").clone();
    let mysql = newest(&cat, "mysql", "8.4.");
    let pma = cat.iter().find(|p| p.kind == "phpmyadmin").unwrap().clone();
    println!("catalog: {} {} {} {} {}", php83.folder, php84.folder, apache.folder, mysql.folder, pma.kind);
    for p in [php83.clone(), php84.clone(), apache.clone(), mysql.clone(), pma.clone()] {
        println!("installing {}", p.url);
        rt.block_on(downloads::install_with(p.clone(), |r, t, st| if st != "download" { println!("  {st} {r}/{t}") }))
            .unwrap_or_else(|e| panic!("install {}: {e}", p.url));
    }
    assert!(config::installed("php").contains(&php83.folder));
    assert!(config::installed("php").contains(&php84.folder));
    assert!(config::bin_dir("apache").join(&apache.folder).join("bin/httpd.exe").is_file());
    assert!(config::bin_dir("mysql").join(&mysql.folder).join("bin/mysqld.exe").is_file());
    assert!(config::bin_dir("phpmyadmin").join("index.php").is_file());

    s.php_version = Some(php83.folder.clone());
    s.apache_version = Some(apache.folder.clone());
    s.mysql_version = Some(mysql.folder.clone());

    write(&s.www_dir.join("demo-bedrock/config/application.php"), "<?php\n");
    write(&s.www_dir.join("demo-bedrock/web/index.php"), "<?php echo \"BEDROCK \".PHP_VERSION;");
    write(&s.www_dir.join("plain/index.php"),
        "<?php echo \"PLAIN \".PHP_VERSION.' '.(extension_loaded('mysqli')?'mysqli':'nomysqli');");
    let list = projects::scan(&s.www_dir, &s.tld, s.http_port);
    assert_eq!(list.len(), 2);
    sites::write_vhosts(&config::etc_dir().join("apache").join("sites-enabled"), &list, s.http_port, None).unwrap();

    let mut g = Guard(services::Services::default(), s.clone());
    let warn = g.0.start_apache(&s).expect("start apache");
    assert_eq!(warn, None, "HTTPS must be fully set up");
    g.0.start_mysql(&s).expect("start mysql");
    let apache_pid = g.0.apache.as_ref().unwrap().id();
    let mysql_pid = g.0.mysql.as_ref().unwrap().id();

    let v83 = php83.version.clone();
    let (st, body) = rt.block_on(get("demo-bedrock.test", "/"));
    assert_eq!((st, body.as_str()), (200, format!("BEDROCK {v83}").as_str()));
    let (st, body) = rt.block_on(get("plain.test", "/"));
    assert_eq!((st, body.as_str()), (200, format!("PLAIN {v83} mysqli").as_str()));
    let (st, body) = rt.block_on(get("localhost", "/phpmyadmin/"));
    assert_eq!(st, 200);
    assert!(body.contains("phpMyAdmin"), "pma body: {}", &body[..body.len().min(500)]);

    // HTTPS: the Devora CA as the only extra root; the certificate must cover the site name.
    let ca = std::fs::read(config::etc_dir().join("ssl/ca/ca.crt")).unwrap();
    let client = reqwest::Client::builder().add_root_certificate(reqwest::Certificate::from_pem(&ca).unwrap()).build().unwrap();
    let r = rt.block_on(client.get("https://127.0.0.1:8443/").header("Host", "demo-bedrock.test").send()).expect("https GET");
    assert_eq!(r.status().as_u16(), 200);
    assert_eq!(rt.block_on(r.text()).unwrap(), format!("BEDROCK {v83}"));

    g.0.mysql_exec(&s, "CREATE DATABASE e2e").expect("create db");
    let dbs = g.0.mysql_exec(&s, "SHOW DATABASES").unwrap();
    assert!(dbs.lines().any(|l| l.trim() == "e2e"), "dbs: {dbs}");

    // Switch PHP version
    g.0.stop_apache();
    s.php_version = Some(php84.folder.clone());
    g.0.start_apache(&s).expect("restart apache with php 8.4");
    let v84 = php84.version.clone();
    let (_, body) = rt.block_on(get("demo-bedrock.test", "/"));
    assert_eq!(body, format!("BEDROCK {v84}"));
    assert_ne!(v83, v84);

    g.0.stop_apache();
    g.0.stop_mysql(&s);
    std::thread::sleep(std::time::Duration::from_millis(1000));
    assert!(!pid_alive(apache_pid), "apache pid still alive");
    assert!(!pid_alive(mysql_pid), "mysql pid still alive");
    assert!(port_free(8080), "8080 not free");
    assert!(port_free(8443), "8443 not free");
    assert!(port_free(3307), "3307 not free");
    let _ = std::fs::remove_dir_all(&home);
}
