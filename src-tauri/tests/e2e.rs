//! Real end-to-end run: downloads binaries and drives Apache/MySQL headless.
//! `cargo test --test e2e -- --ignored --nocapture` (network + heavy; ports 38080/38443/3307; never touches the hosts file).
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
    let r = reqwest::Client::new().get(format!("http://127.0.0.1:38080{path}")).header("Host", host).send().await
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

    let mut s = config::Settings { www_dir: home.join("sites"), http_port: 38080, mysql_port: 3307, manage_hosts: false, https_enabled: true, https_port: 38443, ..Default::default() };
    config::ensure_layout(&s).unwrap();
    let rt = tauri::async_runtime::handle();

    let cat = rt.block_on(downloads::catalog()).expect("catalog");
    let php83 = newest(&cat, "php", "8.3.");
    let php84 = newest(&cat, "php", "8.4.");
    let apache = cat.iter().find(|p| p.kind == "apache").expect("apache in catalog").clone();
    let fcgid = cat.iter().find(|p| p.kind == "mod_fcgid").expect("mod_fcgid in catalog").clone();
    let mysql = newest(&cat, "mysql", "8.4.");
    let pma = cat.iter().find(|p| p.kind == "phpmyadmin").unwrap().clone();
    println!("catalog: {} {} {} {} {}", php83.folder, php84.folder, apache.folder, mysql.folder, pma.kind);
    for p in [php83.clone(), php84.clone(), apache.clone(), fcgid.clone(), mysql.clone(), pma.clone()] {
        println!("installing {}", p.url);
        rt.block_on(downloads::install_with(p.clone(), |r, t, st| if st != "download" { println!("  {st} {r}/{t}") }))
            .unwrap_or_else(|e| panic!("install {}: {e}", p.url));
    }
    assert!(config::installed("php").contains(&php83.folder));
    assert!(config::installed("php").contains(&php84.folder));
    assert!(config::bin_dir("apache").join(&apache.folder).join("bin/httpd.exe").is_file());
    assert!(services::fcgid_module().is_some(), "mod_fcgid.so installed");
    assert!(config::bin_dir("mysql").join(&mysql.folder).join("bin/mysqld.exe").is_file());
    assert!(config::bin_dir("phpmyadmin").join("index.php").is_file());

    s.php_version = Some(php83.folder.clone());
    s.apache_version = Some(apache.folder.clone());
    s.mysql_version = Some(mysql.folder.clone());

    // Global PHP = 8.3. "plain" has its own PHP (8.4); "demo-bedrock" follows the global one.
    let curl_php = "<?php $c = curl_init('https://www.phpmyadmin.net/'); curl_setopt_array($c, [CURLOPT_RETURNTRANSFER => 1, CURLOPT_TIMEOUT => 30]); \
        $b = curl_exec($c); echo $b === false ? 'CURLERR '.curl_error($c) : 'CURLOK '.curl_getinfo($c, CURLINFO_HTTP_CODE);";
    write(&s.www_dir.join("demo-bedrock/config/application.php"), "<?php\n");
    write(&s.www_dir.join("demo-bedrock/web/index.php"), "<?php echo \"BEDROCK \".PHP_VERSION;");
    write(&s.www_dir.join("demo-bedrock/web/curl.php"), curl_php);
    write(&s.www_dir.join("plain/index.php"),
        "<?php echo \"PLAIN \".PHP_VERSION.' '.(extension_loaded('mysqli')?'mysqli':'nomysqli');");
    write(&s.www_dir.join("plain/curl.php"), curl_php);
    write(&s.www_dir.join("plain/ini.php"), "<?php echo ini_get('memory_limit');");
    write(&s.www_dir.join("plain/.user.ini"), "memory_limit = 123M\n");
    s.project_php.insert("plain".into(), php84.folder.clone());
    let list = projects::scan_with(&s);
    assert_eq!(list.len(), 2);
    assert_eq!(list.iter().find(|p| p.name == "plain").unwrap().php.as_deref(), Some(php84.folder.as_str()));
    assert_eq!(list.iter().find(|p| p.name == "demo-bedrock").unwrap().php.as_deref(), Some(php83.folder.as_str()));
    sites::write_vhosts(&config::etc_dir().join("apache").join("sites-enabled"), &list, s.http_port, None).unwrap();

    let mut g = Guard(services::Services::default(), s.clone());
    let warn = g.0.start_apache(&s).expect("start apache");
    assert_eq!(warn, None, "HTTPS must be fully set up");
    g.0.start_mysql(&s).expect("start mysql");
    let apache_pid = g.0.apache.as_ref().unwrap().id();
    let mysql_pid = g.0.mysql.as_ref().unwrap().id();

    // Two PHP versions answering at the same time from the same Apache.
    let (v83, v84) = (php83.version.clone(), php84.version.clone());
    assert_ne!(v83, v84);
    let (st, body) = rt.block_on(get("demo-bedrock.test", "/"));
    assert_eq!((st, body.as_str()), (200, format!("BEDROCK {v83}").as_str()));
    let (st, body) = rt.block_on(get("plain.test", "/"));
    assert_eq!((st, body.as_str()), (200, format!("PLAIN {v84} mysqli").as_str()));
    let (st, body) = rt.block_on(get("plain.test", "/ini.php"));
    assert_eq!((st, body.as_str()), (200, "123M"), ".user.ini must apply under FastCGI");
    // PHP's curl trusts the Windows roots through the CA bundle set in each version's php.ini.
    for host in ["demo-bedrock.test", "plain.test"] {
        let (st, body) = rt.block_on(get(host, "/curl.php"));
        assert_eq!((st, body.as_str()), (200, "CURLOK 200"), "{host} curl");
    }
    let (st, body) = rt.block_on(get("localhost", "/phpmyadmin/"));
    assert_eq!(st, 200);
    assert!(body.contains("phpMyAdmin"), "pma body: {}", &body[..body.len().min(500)]);

    // HTTPS: the Devora CA as the only extra root; the certificate must cover the site name.
    let ca = std::fs::read(config::etc_dir().join("ssl/ca/ca.crt")).unwrap();
    let client = reqwest::Client::builder().add_root_certificate(reqwest::Certificate::from_pem(&ca).unwrap()).build().unwrap();
    for (host, want) in [("demo-bedrock.test", format!("BEDROCK {v83}")), ("plain.test", format!("PLAIN {v84} mysqli"))] {
        let r = rt.block_on(client.get("https://127.0.0.1:38443/").header("Host", host).send()).expect("https GET");
        assert_eq!(r.status().as_u16(), 200);
        assert_eq!(rt.block_on(r.text()).unwrap(), want);
    }

    g.0.mysql_exec(&s, "CREATE DATABASE e2e").expect("create db");
    let dbs = g.0.mysql_exec(&s, "SHOW DATABASES").unwrap();
    assert!(dbs.lines().any(|l| l.trim() == "e2e"), "dbs: {dbs}");

    // Global version switch: projects without their own PHP follow it, the others keep theirs.
    g.0.stop_apache();
    s.php_version = Some(php84.folder.clone());
    s.project_php.insert("plain".into(), php83.folder.clone());
    g.0.start_apache(&s).expect("restart apache with global php 8.4");
    let (_, body) = rt.block_on(get("demo-bedrock.test", "/"));
    assert_eq!(body, format!("BEDROCK {v84}"));
    let (_, body) = rt.block_on(get("plain.test", "/"));
    assert_eq!(body, format!("PLAIN {v83} mysqli"));

    g.0.stop_apache();
    g.0.stop_mysql(&s);
    std::thread::sleep(std::time::Duration::from_millis(1000));
    assert!(!pid_alive(apache_pid), "apache pid still alive");
    assert!(!pid_alive(mysql_pid), "mysql pid still alive");
    assert!(port_free(38080), "38080 not free");
    assert!(port_free(38443), "38443 not free");
    assert!(port_free(3307), "3307 not free");
    let _ = std::fs::remove_dir_all(&home);
}
