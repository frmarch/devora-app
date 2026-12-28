//! Real MySQL: imports a gz dump into a new database, exports it and checks both ends.
//! `cargo test --test dbio -- --ignored --nocapture` (downloads MySQL; port 13307; temp DEVORA_HOME, never the real one).
use app_lib::{config, dbio, downloads, services};
use flate2::{read::GzDecoder, write::GzEncoder, Compression};
use std::io::{Read, Write};

struct Guard(services::Services, config::Settings);
impl Drop for Guard {
    fn drop(&mut self) { self.0.stop_mysql(&self.1); }
}

#[test]
#[ignore]
fn import_and_export_with_real_mysql() {
    let home = std::env::temp_dir().join(format!("devora-dbio-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::env::set_var("DEVORA_HOME", &home);
    println!("DEVORA_HOME={}", home.display());

    let mut s = config::Settings { www_dir: home.join("sites"), http_port: 18080, mysql_port: 13307, manage_hosts: false, https_enabled: false, ..Default::default() };
    config::ensure_layout(&s).unwrap();
    let rt = tauri::async_runtime::handle();
    let cat = rt.block_on(downloads::catalog()).expect("catalog");
    let mysql = cat.iter().find(|p| p.kind == "mysql" && p.version.starts_with("8.4.")).expect("mysql 8.4").clone();
    rt.block_on(downloads::install_with(mysql.clone(), |_, _, _| {})).expect("install mysql");
    s.mysql_version = Some(mysql.folder.clone());

    let mut g = Guard(services::Services::default(), s.clone());
    g.0.start_mysql(&s).expect("start mysql");

    // A production-style dump: DEFINER clauses plus CREATE DATABASE/USE pointing at another database.
    let dump = "CREATE DATABASE /*!32312 IF NOT EXISTS*/ `produccion` /*!40100 DEFAULT CHARACTER SET utf8mb4 */;\n\
        USE `produccion`;\n\
        CREATE TABLE `wp_options` (`id` int NOT NULL, `name` varchar(50), `val` varchar(100), PRIMARY KEY (`id`)) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;\n\
        INSERT INTO `wp_options` VALUES (1,'siteurl','https://www.vimac.cl'),(2,'nombre','Diseño ñandú');\n\
        /*!50001 CREATE ALGORITHM=UNDEFINED */ /*!50013 DEFINER=`prod`@`%` SQL SECURITY DEFINER */ /*!50001 VIEW `v_opts` AS select `wp_options`.`name` AS `name` from `wp_options` */;\n";
    let src = home.join("tmp").join("dump.sql.gz");
    let mut e = GzEncoder::new(std::fs::File::create(&src).unwrap(), Compression::default());
    e.write_all(dump.as_bytes()).unwrap();
    e.finish().unwrap();

    dbio::prepare_db(&g.0, &s, "vimac", false).unwrap();
    let mut last = (0, 0);
    dbio::import_sql(&s, "vimac", &src, |r, t| last = (r, t)).expect("import");
    assert_eq!(last.0, last.1, "progress ends complete");
    let tables = g.0.mysql_exec(&s, "SHOW TABLES FROM vimac").unwrap();
    assert!(tables.lines().any(|l| l.trim() == "wp_options"), "tables: {tables}");
    assert!(tables.lines().any(|l| l.trim() == "v_opts"), "view imported without DEFINER problems: {tables}");
    assert_eq!(g.0.mysql_exec(&s, "SELECT val FROM vimac.wp_options WHERE name='siteurl'").unwrap().trim(), "https://www.vimac.cl");
    let dbs = g.0.mysql_exec(&s, "SHOW DATABASES").unwrap();
    assert!(!dbs.lines().any(|l| l.trim() == "produccion"), "CREATE DATABASE/USE must be skipped: {dbs}");

    // Export, then check the file is gzip with the table and the data.
    let out = home.join("tmp").join("vimac.sql.gz");
    dbio::export_sql(&s, "vimac", &out, |_| {}).expect("export");
    let mut sql = String::new();
    GzDecoder::new(std::fs::File::open(&out).unwrap()).read_to_string(&mut sql).expect("valid gzip");
    assert!(sql.contains("CREATE TABLE `wp_options`"), "dump: {}", &sql[..sql.len().min(400)]);
    assert!(sql.contains("Diseño ñandú"));

    // "Vaciar antes de importar": the old content is gone, the re-import works.
    g.0.mysql_exec(&s, "CREATE TABLE vimac.sobrante (id int)").unwrap();
    dbio::prepare_db(&g.0, &s, "vimac", true).unwrap();
    assert!(!g.0.mysql_exec(&s, "SHOW TABLES FROM vimac").unwrap().contains("sobrante"));
    dbio::import_sql(&s, "vimac", &out, |_, _| {}).expect("re-import of the export");
    assert_eq!(g.0.mysql_exec(&s, "SELECT COUNT(*) FROM vimac.wp_options").unwrap().trim(), "2");

    // A broken dump reports mysql's own message.
    let bad = home.join("tmp").join("bad.sql");
    std::fs::write(&bad, "CREATE TABLE oops (;\n").unwrap();
    let err = dbio::import_sql(&s, "vimac", &bad, |_, _| {}).unwrap_err();
    assert!(err.contains("ERROR 1064"), "stderr: {err}");

    drop(g);
    let _ = std::fs::remove_dir_all(&home);
}
