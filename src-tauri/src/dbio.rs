//! Database import/export (streaming through mysql/mysqldump) and WordPress URL replacement with WP-CLI.
use crate::config::Settings;
use crate::projects::{Project, ProjectKind};
use crate::{config, downloads, proc, services};
use flate2::read::MultiGzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use std::borrow::Cow;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

pub const WP_CLI_URL: &str = "https://raw.githubusercontent.com/wp-cli/builds/gh-pages/phar/wp-cli.phar";

// ---------- SQL line filter ----------

/// Prepares one line of a dump for importing into a chosen database: removes `DEFINER=user@host` clauses
/// (the user may not exist locally) and drops `CREATE DATABASE ...;` / `USE ...;` statements, which would
/// send the data to the database named in the dump. `None` means "skip this line".
pub fn filter_line(line: &[u8]) -> Option<Cow<'_, [u8]>> {
    static DEFINER: OnceLock<regex::bytes::Regex> = OnceLock::new();
    let definer = DEFINER.get_or_init(|| {
        let name = r#"(?:`[^`]*`|'[^']*'|"[^"]*"|[\w$]+)"#;
        let host = r#"(?:`[^`]*`|'[^']*'|"[^"]*"|[\w$%.\-]+)"#;
        regex::bytes::Regex::new(&format!(r"(?i-u)DEFINER\s*=\s*{name}@{host}\s*")).unwrap()
    });
    let head = line.trim_ascii_start();
    let stmt = head.trim_ascii_end();
    let starts = |kw: &[u8]| head.len() >= kw.len() && head[..kw.len()].eq_ignore_ascii_case(kw);
    if stmt.ends_with(b";") && (starts(b"create database") || starts(b"use ")) {
        return None;
    }
    Some(definer.replace_all(line, &b""[..]))
}

// ---------- Dump sources: .sql, .sql.gz, .zip ----------

/// Bytes consumed so far from the underlying file (compressed bytes for .gz) or entry (.zip).
pub type Counter = Arc<AtomicU64>;

struct Counting<R> { inner: R, n: Counter }
impl<R: Read> Read for Counting<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let k = self.inner.read(buf)?;
        self.n.fetch_add(k as u64, Ordering::Relaxed);
        Ok(k)
    }
}

/// Opens a dump as a stream of plain SQL and calls `f(reader, total, counter)`: `counter / total` is the
/// progress (compressed size for .gz, uncompressed entry size for .zip).
pub fn with_source<T>(path: &Path, f: impl FnOnce(&mut dyn Read, u64, &Counter) -> Result<T, String>) -> Result<T, String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !matches!(ext.as_str(), "sql" | "gz" | "zip") {
        return Err("Formato no compatible: usa .sql, .sql.gz o .zip.".into());
    }
    let file = std::fs::File::open(path).map_err(|e| format!("No se pudo abrir {}: {e}", path.display()))?;
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let counter = Counter::default();
    match ext.as_str() {
        "sql" => f(&mut Counting { inner: file, n: counter.clone() }, size, &counter),
        "gz" => f(&mut MultiGzDecoder::new(Counting { inner: file, n: counter.clone() }), size, &counter),
        _ => {
            let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("El .zip no se pudo leer: {e}"))?;
            let sql: Vec<usize> = (0..zip.len()).filter(|&i| {
                let name = zip.name_for_index(i).unwrap_or("").to_lowercase();
                let base = name.rsplit('/').next().unwrap_or("");
                name.ends_with(".sql") && !name.starts_with("__macosx/") && !base.starts_with("._")
            }).collect();
            let i = match sql.as_slice() {
                [] => return Err("El .zip no contiene ningún archivo .sql.".into()),
                [i] => *i,
                _ => return Err("El .zip contiene varios archivos .sql; deja solo uno.".into()),
            };
            let entry = zip.by_index(i).map_err(|e| e.to_string())?;
            let total = entry.size();
            let mut reader = Counting { inner: entry, n: counter.clone() };
            let result = f(&mut reader, total, &counter);
            result
        }
    }
}

// ---------- URL replacement ----------

/// Every common spelling of a site address: https/http × with/without `www.`. Anything after the host
/// (a path) is kept. Empty when `from` has no host.
pub fn url_variants(from: &str) -> Vec<String> {
    let t = from.trim();
    let lower = t.to_lowercase();
    let rest = if lower.starts_with("https://") { &t[8..] } else if lower.starts_with("http://") { &t[7..] } else { t };
    let rest = if rest.to_lowercase().starts_with("www.") { &rest[4..] } else { rest };
    let rest = rest.trim_end_matches('/');
    if rest.is_empty() || rest.starts_with('/') {
        return Vec::new();
    }
    ["https://www.", "http://www.", "https://", "http://"].iter().map(|p| format!("{p}{rest}")).collect()
}

/// (search, replace) pairs for every variant of `from`, skipping a variant equal to `to`.
pub fn replacement_pairs(from: &str, to: &str) -> Vec<(String, String)> {
    let to = to.trim().trim_end_matches('/');
    url_variants(from).into_iter().filter(|v| v != to).map(|v| (v, to.to_string())).collect()
}

/// Number of replacements reported by `wp search-replace` (`--format=count` prints just the number).
pub fn parse_replacements(out: &str) -> u64 {
    static MADE: OnceLock<regex::Regex> = OnceLock::new();
    let made = MADE.get_or_init(|| regex::Regex::new(r"Made (\d+) replacement").unwrap());
    if let Some(c) = made.captures(out) {
        return c[1].parse().unwrap_or(0);
    }
    out.lines().rev().map(str::trim).find(|l| !l.is_empty()).and_then(|l| l.parse().ok()).unwrap_or(0)
}

// ---------- Import / export ----------

fn mysql_bin(s: &Settings, exe: &str) -> Result<PathBuf, String> {
    Ok(services::selected("mysql", &s.mysql_version).ok_or("MySQL no está instalado")?.join("bin").join(exe))
}

fn conn_args(s: &Settings) -> [String; 6] {
    ["-u".into(), "root".into(), "-h".into(), "127.0.0.1".into(), "-P".into(), s.mysql_port.to_string()]
}

fn drain(mut r: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = r.read_to_end(&mut b);
        String::from_utf8_lossy(&b).trim().to_string()
    })
}

/// Checks that a dump can be read (extension, file, gzip header, exactly one .sql in a .zip) without importing it,
/// so a bad file is rejected before anything is dropped.
pub fn validate_source(path: &Path) -> Result<(), String> {
    with_source(path, |r, _, _| {
        let mut first = [0u8; 1];
        r.read(&mut first).map(|_| ()).map_err(|e| format!("El archivo está dañado o incompleto: {e}"))
    })
}

/// Creates the target database (utf8mb4); with `empty` it is dropped first so the import starts clean.
pub fn prepare_db(sv: &services::Services, s: &Settings, db: &str, empty: bool) -> Result<(), String> {
    if empty {
        sv.mysql_exec(s, &format!("DROP DATABASE IF EXISTS `{db}`"))?;
    }
    sv.mysql_exec(s, &format!("CREATE DATABASE IF NOT EXISTS `{db}` CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci"))?;
    Ok(())
}

/// Streams a dump into `mysql.exe` for `db`. `progress(read, total)` is called about every 256 KB.
pub fn import_sql(s: &Settings, db: &str, path: &Path, mut progress: impl FnMut(u64, u64)) -> Result<(), String> {
    let mysql = mysql_bin(s, "mysql.exe")?;
    with_source(path, |reader, total, counter| {
        let mut child = proc::command(mysql).args(conn_args(s)).args(["--default-character-set=utf8mb4", "--max-allowed-packet=256M", db])
            .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
        let mut stdin = child.stdin.take().ok_or("sin stdin")?;
        let stderr = drain(child.stderr.take().ok_or("sin stderr")?);
        let mut lines = BufReader::with_capacity(1 << 20, reader);
        let mut line = Vec::new();
        let (mut last, mut broken, mut read_err) = (0u64, false, None);
        loop {
            line.clear();
            match lines.read_until(b'\n', &mut line) {
                Ok(0) => break,
                Ok(_) => {
                    if let Some(out) = filter_line(&line) {
                        if stdin.write_all(&out).is_err() { broken = true; break; }
                    }
                    let n = counter.load(Ordering::Relaxed);
                    if n - last >= 256 * 1024 { last = n; progress(n.min(total), total); }
                }
                Err(e) => { read_err = Some(e.to_string()); break; }
            }
        }
        drop(stdin);
        let status = child.wait().map_err(|e| e.to_string())?;
        let err = stderr.join().unwrap_or_default();
        if !status.success() || broken {
            return Err(if err.is_empty() { "mysql terminó con error al importar.".to_string() } else { err });
        }
        if let Some(e) = read_err {
            return Err(format!("El archivo está dañado o incompleto: {e}"));
        }
        progress(total, total);
        Ok(())
    })
}

/// Dumps `db` with mysqldump and writes it gzip-compressed to `dest`; `progress(bytes of SQL so far)`.
pub fn export_sql(s: &Settings, db: &str, dest: &Path, mut progress: impl FnMut(u64)) -> Result<(), String> {
    let dump = mysql_bin(s, "mysqldump.exe")?;
    let mut child = proc::command(dump).args(conn_args(s))
        .args(["--single-transaction", "--routines", "--triggers", "--default-character-set=utf8mb4", db])
        .stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let mut out = child.stdout.take().ok_or("sin stdout")?;
    let stderr = drain(child.stderr.take().ok_or("sin stderr")?);
    let result = (|| -> Result<(), String> {
        let file = std::fs::File::create(dest).map_err(|e| format!("No se pudo crear {}: {e}", dest.display()))?;
        let mut gz = GzEncoder::new(std::io::BufWriter::new(file), Compression::default());
        let (mut buf, mut n, mut last) = (vec![0u8; 64 * 1024], 0u64, 0u64);
        loop {
            let k = out.read(&mut buf).map_err(|e| e.to_string())?;
            if k == 0 { break; }
            gz.write_all(&buf[..k]).map_err(|e| e.to_string())?;
            n += k as u64;
            if n - last >= 256 * 1024 { last = n; progress(n); }
        }
        gz.finish().and_then(|mut w| w.flush()).map_err(|e| e.to_string())?;
        progress(n);
        Ok(())
    })();
    let status = child.wait().map_err(|e| e.to_string());
    let err = stderr.join().unwrap_or_default();
    let ok = result.is_ok() && matches!(&status, Ok(st) if st.success());
    if !ok {
        let _ = std::fs::remove_file(dest); // never leave a truncated backup that looks valid
        return Err(match result {
            Err(e) if err.is_empty() => e,
            _ if !err.is_empty() => err,
            _ => "mysqldump terminó con error.".into(),
        });
    }
    Ok(())
}

// ---------- WP-CLI ----------

pub fn wp_cli_phar() -> PathBuf { config::bin_dir("wp-cli").join("wp-cli.phar") }

/// Downloads WP-CLI into bin/wp-cli on first use.
pub async fn ensure_wp_cli() -> Result<PathBuf, String> {
    let phar = wp_cli_phar();
    if !phar.is_file() {
        let pkg = downloads::Package { kind: "wp-cli".into(), version: "latest".into(), folder: String::new(), url: WP_CLI_URL.into(), size: None };
        downloads::install_with(pkg, |_, _, _| {}).await.map_err(|e| format!("No se pudo descargar WP-CLI: {e}"))?;
    }
    Ok(phar)
}

/// Value of `--path`: WP-CLI looks for wp-config.php in that folder and in its parent, so Bedrock's
/// `web/wp` finds `web/wp-config.php` (which loads config/application.php and the project's environment file).
pub fn wp_path(p: &Project) -> Option<PathBuf> {
    match p.kind {
        ProjectKind::Bedrock => Some(p.path.join("web").join("wp")),
        ProjectKind::Wordpress => Some(p.path.clone()),
        _ => None,
    }
}

fn wp(php: &Path, phar: &Path, project: &Project, path: &Path, args: &[&str]) -> Result<String, String> {
    let out = proc::command(php.join("php.exe")).arg(phar).args(args)
        .arg(format!("--path={}", path.display())).args(["--skip-plugins", "--skip-themes"])
        .current_dir(&project.path).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).to_string()) }
    else {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = if err.trim().is_empty() { String::from_utf8_lossy(&out.stdout) } else { err };
        Err(err.trim().to_string())
    }
}

/// Replaces every variant of `from` by `to` in the project's database; returns the total replacements.
pub fn replace_urls(s: &Settings, project: &Project, db: &str, from: &str, to: &str, phar: &Path) -> Result<u64, String> {
    if to.trim().is_empty() { return Err("Indica la URL nueva.".into()); }
    let pairs = replacement_pairs(from, to);
    if pairs.is_empty() { return Err("La URL original no es válida (ej: https://www.sitio.cl).".into()); }
    let path = wp_path(project).ok_or("El proyecto no es WordPress ni Bedrock.")?;
    if !path.join("wp-load.php").is_file() {
        return Err(format!("No se encontró WordPress en {}. ¿Falta ejecutar composer install?", path.display()));
    }
    let php = services::selected("php", &s.php_version).ok_or("Instala PHP primero")?;
    services::ensure_php_ini(&php, None, services::mail_port(s))?;
    // WP-CLI works on the database from the project's own configuration: make sure it is the imported one.
    let project_db = wp(&php, phar, project, &path, &["eval", "echo DB_NAME;"])?;
    let project_db = project_db.lines().last().unwrap_or("").trim();
    if project_db != db {
        return Err(format!("El proyecto «{}» usa la base de datos «{project_db}», no «{db}». Importa en esa base o cambia DB_NAME en la configuración del proyecto.", project.name));
    }
    let mut total = 0;
    for (search, replace) in pairs {
        let out = wp(&php, phar, project, &path, &["search-replace", &search, &replace, "--all-tables", "--precise", "--skip-columns=guid", "--format=count"])?;
        total += parse_replacements(&out);
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(s: &str) -> Option<String> { filter_line(s.as_bytes()).map(|c| String::from_utf8(c.into_owned()).unwrap()) }

    #[test]
    fn definer_is_removed_everywhere() {
        assert_eq!(f("/*!50013 DEFINER=`root`@`localhost` SQL SECURITY DEFINER */\n").unwrap(), "/*!50013 SQL SECURITY DEFINER */\n");
        assert_eq!(f("/*!50017 DEFINER=`prod`@`%`*/ /*!50003 TRIGGER t BEFORE INSERT ON x FOR EACH ROW SET @a=1 */;;\n").unwrap(),
            "/*!50017 */ /*!50003 TRIGGER t BEFORE INSERT ON x FOR EACH ROW SET @a=1 */;;\n");
        assert_eq!(f("CREATE DEFINER=`a`@`10.0.0.%` PROCEDURE `p`() BEGIN END ;;\n").unwrap(), "CREATE PROCEDURE `p`() BEGIN END ;;\n");
        assert_eq!(f("CREATE DEFINER='a'@'localhost' FUNCTION f() RETURNS INT RETURN 1;\n").unwrap(), "CREATE FUNCTION f() RETURNS INT RETURN 1;\n");
    }

    #[test]
    fn create_database_and_use_are_skipped() {
        assert_eq!(f("CREATE DATABASE /*!32312 IF NOT EXISTS*/ `vimac` /*!40100 DEFAULT CHARACTER SET utf8mb4 */;\n"), None);
        assert_eq!(f("create database vimac;\n"), None);
        assert_eq!(f("USE `vimac`;\n"), None);
        assert_eq!(f("use vimac;\r\n"), None);
    }

    #[test]
    fn normal_lines_are_untouched() {
        for l in [
            "INSERT INTO `wp_options` VALUES (1,'siteurl','https://www.vimac.cl','yes');\n",
            "INSERT INTO `t` VALUES (1,'use the DEFINER keyword');\n",
            "CREATE TABLE `wp_users` (\n",
            "-- USE `vimac`\n",
            "  `user` varchar(60),\n",
            "USER_DATA continues\n",
            "no newline at end",
        ] {
            assert_eq!(f(l).as_deref(), Some(l), "{l}");
        }
        assert_eq!(filter_line(&[0xff, 0xfe, b'\n']).unwrap().as_ref(), &[0xff, 0xfe, b'\n']);
    }

    #[test]
    fn url_variants_cover_scheme_and_www() {
        let want = ["https://www.vimac.cl", "http://www.vimac.cl", "https://vimac.cl", "http://vimac.cl"];
        for input in ["https://www.vimac.cl", "http://vimac.cl/", "vimac.cl", " www.vimac.cl ", "https://vimac.cl"] {
            assert_eq!(url_variants(input), want, "{input}");
        }
        assert_eq!(url_variants("https://example.com/blog/"), ["https://www.example.com/blog", "http://www.example.com/blog", "https://example.com/blog", "http://example.com/blog"]);
        assert!(url_variants("   ").is_empty());
        assert!(url_variants("https://").is_empty());
    }

    #[test]
    fn replacements_are_parsed() {
        assert_eq!(parse_replacements("45\n"), 45);
        assert_eq!(parse_replacements("Notice: x\n7\n"), 7);
        assert_eq!(parse_replacements("Success: Made 12 replacements.\n"), 12);
        assert_eq!(parse_replacements("Success: Made 1 replacement.\n"), 1);
        assert_eq!(parse_replacements("nothing"), 0);
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("devora-dbio-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn read_all(path: &Path) -> Result<(String, u64, u64), String> {
        with_source(path, |r, total, counter| {
            let mut s = String::new();
            r.read_to_string(&mut s).map_err(|e| e.to_string())?;
            Ok((s, total, counter.load(Ordering::Relaxed)))
        })
    }

    fn gz(data: &str) -> Vec<u8> {
        let mut e = GzEncoder::new(Vec::new(), Compression::default());
        e.write_all(data.as_bytes()).unwrap();
        e.finish().unwrap()
    }

    fn zip_of(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, body) in entries {
            w.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(body.as_bytes()).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn opens_plain_gz_and_zip() {
        let d = tmp("src");
        let sql = "CREATE TABLE a (id int);\nINSERT INTO a VALUES (1);\n";
        std::fs::write(d.join("a.sql"), sql).unwrap();
        let bytes = gz(sql);
        std::fs::write(d.join("a.SQL.GZ"), &bytes).unwrap();
        std::fs::write(d.join("a.zip"), zip_of(&[("__MACOSX/._a.sql", "junk"), ("notes.txt", "x"), ("dump/a.sql", sql)])).unwrap();

        assert_eq!(read_all(&d.join("a.sql")).unwrap(), (sql.to_string(), sql.len() as u64, sql.len() as u64));
        // gz: progress is measured in compressed bytes
        assert_eq!(read_all(&d.join("a.SQL.GZ")).unwrap(), (sql.to_string(), bytes.len() as u64, bytes.len() as u64));
        // zip: progress is measured in uncompressed bytes of the single .sql entry
        assert_eq!(read_all(&d.join("a.zip")).unwrap(), (sql.to_string(), sql.len() as u64, sql.len() as u64));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn rejects_bad_sources() {
        let d = tmp("bad");
        std::fs::write(d.join("none.zip"), zip_of(&[("readme.txt", "x")])).unwrap();
        std::fs::write(d.join("two.zip"), zip_of(&[("a.sql", "1"), ("b.sql", "2")])).unwrap();
        std::fs::write(d.join("dump.rar"), "x").unwrap();
        assert_eq!(read_all(&d.join("none.zip")).unwrap_err(), "El .zip no contiene ningún archivo .sql.");
        assert_eq!(read_all(&d.join("two.zip")).unwrap_err(), "El .zip contiene varios archivos .sql; deja solo uno.");
        assert_eq!(read_all(&d.join("dump.rar")).unwrap_err(), "Formato no compatible: usa .sql, .sql.gz o .zip.");
        assert!(read_all(&d.join("missing.sql")).unwrap_err().starts_with("No se pudo abrir"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn validate_source_rejects_bad_files_and_accepts_good_ones() {
        let d = tmp("validate");
        std::fs::write(d.join("ok.sql"), "SELECT 1;").unwrap();
        std::fs::write(d.join("ok.sql.gz"), gz("SELECT 1;")).unwrap();
        std::fs::write(d.join("ok.zip"), zip_of(&[("a.sql", "SELECT 1;")])).unwrap();
        for ok in ["ok.sql", "ok.sql.gz", "ok.zip"] { assert_eq!(validate_source(&d.join(ok)), Ok(()), "{ok}"); }

        std::fs::write(d.join("bad.sql.gz"), "this is not gzip").unwrap();
        std::fs::write(d.join("two.zip"), zip_of(&[("a.sql", "1"), ("b.sql", "2")])).unwrap();
        assert!(validate_source(&d.join("bad.sql.gz")).unwrap_err().starts_with("El archivo está dañado"));
        assert_eq!(validate_source(&d.join("two.zip")).unwrap_err(), "El .zip contiene varios archivos .sql; deja solo uno.");
        assert!(validate_source(&d.join("missing.sql")).unwrap_err().starts_with("No se pudo abrir"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
