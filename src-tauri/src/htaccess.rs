//! PHP settings in .htaccess (php_value & co.) only work with mod_php. Under FastCGI they are ignored or
//! rejected, so Devora detects them and moves them to .user.ini.
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Directive {
    pub key: String,
    pub value: String,
}

const KINDS: [&str; 4] = ["php_admin_value", "php_admin_flag", "php_value", "php_flag"];

fn parse_line(line: &str) -> Option<Directive> {
    let t = line.trim();
    let lower = t.to_ascii_lowercase();
    let kind = KINDS.iter().find(|k| lower.strip_prefix(**k).is_some_and(|r| r.starts_with(char::is_whitespace)))?;
    let (key, value) = t[kind.len()..].trim().split_once(char::is_whitespace)?;
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    let value = if kind.ends_with("flag") {
        match value.to_ascii_lowercase().as_str() {
            "on" | "1" | "true" => "On".to_string(),
            "off" | "0" | "false" => "Off".to_string(),
            _ => value.to_string(),
        }
    } else {
        value.to_string()
    };
    Some(Directive { key: key.to_string(), value })
}

/// Active (not commented out) php_value / php_flag / php_admin_value / php_admin_flag lines.
pub fn find_php_directives(htaccess: &str) -> Vec<Directive> {
    htaccess.lines().filter_map(parse_line).collect()
}

fn ini_has_key(ini: &str, key: &str) -> bool {
    ini.lines().any(|l| {
        let l = l.trim();
        !l.starts_with(';') && l.split_once('=').is_some_and(|(k, _)| k.trim() == key)
    })
}

/// Returns the converted (.htaccess, .user.ini) contents: each directive is commented out with "# devora: " and its
/// `key = value` appended to the ini unless the ini already sets that key. Converting twice changes nothing.
pub fn convert(htaccess: &str, user_ini: &str) -> (String, String) {
    let mut ht = String::new();
    let mut ini = user_ini.to_string();
    for line in htaccess.split_inclusive('\n') {
        match parse_line(line.trim_end_matches(['\r', '\n'])) {
            Some(d) => {
                ht.push_str("# devora: ");
                ht.push_str(line);
                if !ini_has_key(&ini, &d.key) {
                    if !ini.is_empty() && !ini.ends_with('\n') {
                        ini.push('\n');
                    }
                    ini.push_str(&format!("{} = {}\n", d.key, d.value));
                }
            }
            None => ht.push_str(line),
        }
    }
    (ht, ini)
}

/// Number of php_* directives in `<docroot>/.htaccess`; 0 when the file is missing or unreadable.
pub fn count(docroot: &Path) -> usize {
    std::fs::read_to_string(docroot.join(".htaccess")).map(|s| find_php_directives(&s).len()).unwrap_or(0)
}

/// Converts `<docroot>/.htaccess` in place and appends to `<docroot>/.user.ini` (created if missing).
/// Returns how many lines moved; 0 touches nothing.
pub fn convert_project(docroot: &Path) -> Result<usize, String> {
    let ht_path = docroot.join(".htaccess");
    let Ok(ht) = std::fs::read_to_string(&ht_path) else { return Ok(0) };
    let n = find_php_directives(&ht).len();
    if n == 0 {
        return Ok(0);
    }
    let ini_path = docroot.join(".user.ini");
    let ini = std::fs::read_to_string(&ini_path).unwrap_or_default();
    let (ht2, ini2) = convert(&ht, &ini);
    // The ini goes first: if the second write fails nothing is lost and a retry is idempotent.
    std::fs::write(&ini_path, ini2).map_err(|e| format!("{}: {e}", ini_path.display()))?;
    std::fs::write(&ht_path, ht2).map_err(|e| format!("{}: {e}", ht_path.display()))?;
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HT: &str = "# BEGIN WordPress\nphp_value upload_max_filesize 64M\n  php_flag display_errors off\n<IfModule mod_php.c>\nphp_admin_value memory_limit \"1G\"\n</IfModule>\n# php_value ignored 1\nRewriteRule php_value x [L]\nphp_valuefoo bar\n";

    #[test]
    fn detects_active_php_directives_only() {
        let d = find_php_directives(HT);
        assert_eq!(d.iter().map(|d| (d.key.as_str(), d.value.as_str())).collect::<Vec<_>>(),
            vec![("upload_max_filesize", "64M"), ("display_errors", "Off"), ("memory_limit", "\"1G\"")]);
        assert!(find_php_directives("RewriteEngine On\n").is_empty());
    }

    #[test]
    fn converts_to_user_ini_and_comments_htaccess() {
        let (ht, ini) = convert(HT, "");
        assert!(ht.contains("# devora: php_value upload_max_filesize 64M\n"));
        assert!(ht.contains("# devora:   php_flag display_errors off\n"));
        assert!(ht.contains("# devora: php_admin_value memory_limit \"1G\"\n"));
        assert!(ht.contains("RewriteRule php_value x [L]\n"));
        assert!(ht.contains("# BEGIN WordPress\n"));
        assert!(find_php_directives(&ht).is_empty());
        assert!(ini.contains("upload_max_filesize = 64M\n"));
        assert!(ini.contains("display_errors = Off\n"));
        assert!(ini.contains("memory_limit = \"1G\"\n"));
    }

    #[test]
    fn conversion_is_idempotent_and_never_duplicates_keys() {
        let (ht, ini) = convert(HT, "upload_max_filesize = 128M");
        assert_eq!(ini.matches("upload_max_filesize").count(), 1);
        assert!(ini.starts_with("upload_max_filesize = 128M\n"));
        assert_eq!(convert(&ht, &ini), (ht.clone(), ini.clone()));
    }

    #[test]
    fn convert_project_writes_files_once() {
        let dir = std::env::temp_dir().join(format!("devora-ht-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(count(&dir), 0);
        assert_eq!(convert_project(&dir), Ok(0));
        assert!(!dir.join(".user.ini").exists());
        std::fs::write(dir.join(".htaccess"), HT).unwrap();
        assert_eq!(count(&dir), 3);
        assert_eq!(convert_project(&dir), Ok(3));
        assert_eq!(count(&dir), 0);
        let (ht, ini) = (std::fs::read_to_string(dir.join(".htaccess")).unwrap(), std::fs::read_to_string(dir.join(".user.ini")).unwrap());
        assert!(ht.contains("# devora: php_value upload_max_filesize 64M"));
        assert!(ini.contains("display_errors = Off"));
        assert_eq!(convert_project(&dir), Ok(0));
        assert_eq!(std::fs::read_to_string(dir.join(".user.ini")).unwrap(), ini);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
