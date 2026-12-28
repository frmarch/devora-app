//! Generates the local CA + site certificate with the real openssl.exe of an installed Apache (downloads Apache only).
//! `cargo test --test ssl -- --ignored --nocapture`. Uses a temp DEVORA_HOME; never touches the Windows certificate store.
use app_lib::{config, downloads, ssl};
use std::ffi::OsStr;

#[test]
#[ignore]
fn ca_and_leaf_certificate_verify_with_real_openssl() {
    let home = std::env::temp_dir().join(format!("devora-ssl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::env::set_var("DEVORA_HOME", &home);
    let rt = tauri::async_runtime::handle();
    let cat = rt.block_on(downloads::catalog()).expect("catalog");
    let apache = cat.iter().find(|p| p.kind == "apache").expect("apache in catalog").clone();
    rt.block_on(downloads::install_with(apache.clone(), |_, _, _| {})).expect("install apache");
    let apache_dir = config::bin_dir("apache").join(&apache.folder);

    let hosts = vec!["demo-bedrock.test".to_string(), "centro-de-movilidad-sostenible.test".to_string()];
    let f = ssl::ensure_site_cert(&apache_dir, &hosts).expect("certificates");
    let openssl = apache_dir.join("bin").join("openssl.exe");
    let conf = ssl::ssl_dir().join("openssl.cnf");
    let run = |args: &[&OsStr]| {
        let o = std::process::Command::new(&openssl).args(args).env("OPENSSL_CONF", &conf).output().unwrap();
        assert!(o.status.success(), "openssl failed: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr)
    };
    let v = run(&["verify".as_ref(), "-CAfile".as_ref(), f.ca_cert.as_os_str(), f.cert.as_os_str()]);
    assert!(v.contains("OK"), "verify: {v}");
    let san = run(&["x509".as_ref(), "-in".as_ref(), f.cert.as_os_str(), "-noout".as_ref(), "-ext".as_ref(), "subjectAltName".as_ref()]);
    for n in ["www.demo-bedrock.test", "demo-bedrock.test", "www.centro-de-movilidad-sostenible.test", "localhost"] {
        assert!(san.contains(&format!("DNS:{n}")), "SAN missing {n}: {san}");
    }
    let ca = run(&["x509".as_ref(), "-in".as_ref(), f.ca_cert.as_os_str(), "-noout".as_ref(), "-subject".as_ref()]);
    assert!(ca.contains("Devora Local CA"), "{ca}");

    // Same host list again: the certificate is reused; a new host regenerates it.
    let before = std::fs::read(&f.cert).unwrap();
    ssl::ensure_site_cert(&apache_dir, &hosts).unwrap();
    assert_eq!(std::fs::read(&f.cert).unwrap(), before);
    let mut more = hosts.clone();
    more.push("nuevo.test".into());
    ssl::ensure_site_cert(&apache_dir, &more).unwrap();
    assert_ne!(std::fs::read(&f.cert).unwrap(), before);
    let _ = std::fs::remove_dir_all(&home);
}
