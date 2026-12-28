//! Local HTTPS: a private CA ("Devora Local CA", trusted in the current user's Windows store) and one
//! leaf certificate whose SAN lists every site, its www. alias and localhost. Uses the openssl.exe that
//! ships with the Apache bundle.
use crate::config::{self, Settings};
use crate::proc;
use crate::sites::{self, Ssl};
use std::path::{Path, PathBuf};

const CA_NAME: &str = "Devora Local CA";
/// Browsers reject leaf certificates valid for more than 825 days; renewed well before that.
const LEAF_DAYS: u32 = 800;
const RENEW_AFTER_SECS: u64 = 700 * 24 * 3600;

pub struct SslFiles {
    pub ca_cert: PathBuf,
    pub ca_secret: PathBuf,
    pub cert: PathBuf,
    pub key: PathBuf,
}

pub fn ssl_dir() -> PathBuf { config::etc_dir().join("ssl") }

pub fn site_files() -> SslFiles {
    let d = ssl_dir();
    SslFiles { ca_cert: d.join("ca").join("ca.crt"), ca_secret: d.join("ca").join("ca-private.pem"), cert: d.join("site.crt"), key: d.join("site.key") }
}

/// HTTPS vhost parameters, or None when HTTPS is off.
pub fn vhost_ssl(s: &Settings) -> Option<Ssl> {
    s.https_enabled.then(|| {
        let f = site_files();
        Ssl { port: s.https_port, cert: f.cert, key: f.key }
    })
}

/// DNS names for the certificate: every site and its www. alias (same list as the hosts file), plus localhost.
pub fn san_hosts(hosts: &[String]) -> Vec<String> {
    let mut v = sites::host_entries(hosts);
    v.push("localhost".into());
    v
}

/// Apache Lounge's openssl.exe looks for a config in a path that does not exist; this minimal one is enough.
pub fn render_openssl_conf() -> String {
    "[req]\ndistinguished_name = dn\nprompt = no\n[dn]\nCN = Devora\n".into()
}

fn render_leaf_ext(names: &[String]) -> String {
    let mut san: Vec<String> = names.iter().map(|n| format!("DNS:{n}")).collect();
    san.push("IP:127.0.0.1".into());
    format!(
        "basicConstraints = critical,CA:FALSE\nkeyUsage = critical,digitalSignature,keyEncipherment\nextendedKeyUsage = serverAuth\nsubjectAltName = {}\n",
        san.join(",")
    )
}

fn openssl(apache: &Path, args: &[&std::ffi::OsStr]) -> Result<String, String> {
    let exe = apache.join("bin").join("openssl.exe");
    if !exe.is_file() {
        return Err(format!("No se encontró {}", exe.display()));
    }
    let conf = ssl_dir().join("openssl.cnf");
    std::fs::create_dir_all(ssl_dir()).map_err(|e| e.to_string())?;
    std::fs::write(&conf, render_openssl_conf()).map_err(|e| e.to_string())?;
    let out = proc::command(&exe).args(args).env("OPENSSL_CONF", &conf).output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(format!("openssl falló: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

macro_rules! os { ($($a:expr),* $(,)?) => { &[$(std::ffi::OsStr::new(&$a)),*] }; }

/// Creates the CA once (10 years). Returns its certificate path.
pub fn ensure_ca(apache: &Path) -> Result<PathBuf, String> {
    let f = site_files();
    if f.ca_cert.is_file() && f.ca_secret.is_file() {
        return Ok(f.ca_cert);
    }
    std::fs::create_dir_all(f.ca_cert.parent().unwrap()).map_err(|e| e.to_string())?;
    openssl(apache, os![
        "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-sha256", "-days", "3650",
        "-keyout", f.ca_secret, "-out", f.ca_cert, "-subj", format!("/CN={CA_NAME}"),
        "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign",
    ])?;
    Ok(f.ca_cert)
}

fn leaf_is_current(f: &SslFiles, names: &[String]) -> bool {
    let list = ssl_dir().join("site.hosts");
    let fresh = std::fs::metadata(&f.cert).ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age.as_secs() < RENEW_AFTER_SECS);
    f.cert.is_file() && f.key.is_file() && fresh && std::fs::read_to_string(list).ok().as_deref() == Some(names.join("\n").as_str())
}

/// (Re)generates the CA and the site certificate when missing, expiring or when the host list changed.
pub fn ensure_site_cert(apache: &Path, hosts: &[String]) -> Result<SslFiles, String> {
    std::fs::create_dir_all(ssl_dir()).map_err(|e| e.to_string())?;
    let ca = ensure_ca(apache)?;
    let f = site_files();
    let names = san_hosts(hosts);
    if leaf_is_current(&f, &names) {
        return Ok(f);
    }
    let (csr, ext) = (ssl_dir().join("site.csr"), ssl_dir().join("site.ext"));
    std::fs::write(&ext, render_leaf_ext(&names)).map_err(|e| e.to_string())?;
    openssl(apache, os!["req", "-new", "-newkey", "rsa:2048", "-nodes", "-keyout", f.key, "-out", csr, "-subj", "/CN=localhost"])?;
    openssl(apache, os![
        "x509", "-req", "-in", csr, "-CA", ca, "-CAkey", f.ca_secret, "-CAcreateserial", "-out", f.cert,
        "-days", LEAF_DAYS.to_string(), "-sha256", "-extfile", ext,
    ])?;
    let _ = std::fs::remove_file(&csr);
    std::fs::write(ssl_dir().join("site.hosts"), names.join("\n")).map_err(|e| e.to_string())?;
    Ok(f)
}

/// Adds the CA to the current user's Root store unless its thumbprint is already there. Windows shows its
/// own one-time confirmation dialog; no administrator rights are needed.
pub fn trust_ca(apache: &Path, ca: &Path) -> Result<(), String> {
    // Tests must never touch the real Windows certificate store.
    if std::env::var_os("DEVORA_SKIP_TRUST").is_some() {
        return Ok(());
    }
    let out = openssl(apache, os!["x509", "-in", ca, "-noout", "-fingerprint", "-sha1"])?;
    let thumb: String = out.trim().rsplit('=').next().unwrap_or("").chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if thumb.len() != 40 {
        return Err("No se pudo calcular la huella del certificado".into());
    }
    let present = proc::command("certutil").args(["-user", "-verifystore", "Root", &thumb]).output()
        .map(|o| o.status.success()).unwrap_or(false);
    if present {
        return Ok(());
    }
    let add = proc::command("certutil").args(["-user", "-addstore", "Root"]).arg(ca).output().map_err(|e| e.to_string())?;
    if add.status.success() { Ok(()) } else { Err(format!("certutil: {}", String::from_utf8_lossy(&add.stdout).trim())) }
}

/// Certificates for HTTPS: generated, and the CA trusted. Err when the certificate cannot be produced
/// (HTTP-only fallback); Ok(Some(msg)) when it works but the browser may not trust it.
pub fn prepare(apache: &Path, hosts: &[String]) -> Result<Option<String>, String> {
    let f = ensure_site_cert(apache, hosts)?;
    Ok(trust_ca(apache, &f.ca_cert).err().map(|e| format!("HTTPS activo, pero no se pudo confiar en el certificado de Devora ({e}). El navegador mostrará una advertencia.")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn san_list_has_host_www_and_localhost() {
        let san = san_hosts(&["shop.test".to_string(), "blog.test".to_string()]);
        for n in ["shop.test", "www.shop.test", "blog.test", "www.blog.test", "localhost"] {
            assert!(san.contains(&n.to_string()), "missing {n}: {san:?}");
        }
    }
}
