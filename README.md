# Devora

Open-source local PHP development environment for Windows, inspired by Laragon, with a modern UI.
Built with [Tauri 2](https://tauri.app) (Rust core) and React.

## Descargar

Descarga el instalador (`Devora_x.y.z_x64-setup.exe`) desde la página de [Releases](https://github.com/frmarch/devora-app/releases/latest).
Windows SmartScreen puede avisar porque el instalador no tiene firma de código comercial: pulsa **Más información → Ejecutar de todas formas**.
Una vez instalada, Devora busca versiones nuevas al abrirse y se actualiza sola (también en *Configuración → Actualizaciones*).

## Features

- **Start/stop Apache and MySQL** with one click (clean MySQL shutdown via `mysqladmin`).
- **Version manager**: download official builds and switch between them:
  - PHP — Thread Safe x64 builds from `downloads.php.net/~windows` (run as FastCGI through `mod_fcgid`)
  - Apache — Apache Lounge Win64 (plus `mod_fcgid`, downloaded automatically the first time Apache starts)
  - MySQL — Community Server 8.0 / 8.4 / 9.4 (`cdn.mysql.com`), one data folder per series
  - phpMyAdmin (auto-login as `root`, available at `http://localhost/phpmyadmin`) and Composer
- **Automatic virtual hosts**: every folder in the projects root becomes `http://<folder>.<tld>`.
  - The TLD (`test` by default) is editable in *Configuración*.
  - Folder names are turned into valid hostnames (`Mi Sitio` → `mi-sitio.test`, `diseño` → `diseno.test`).
  - New or removed folders are picked up automatically every few seconds.
- **Document root detection**:
  | Project | Detected by | Served from |
  |---|---|---|
  | Bedrock | `config/application.php` + `web/` | `/web` |
  | Laravel | `artisan` + `public/index.php` | `/public` |
  | Other with `public/index.php` | `public/index.php` | `/public` |
  | WordPress / plain PHP | everything else | project root |
- **PHP per project**: each project card has a PHP selector (default: the global version). Sites on different PHP versions run at the same time.
  Devora switches PHP execution to FastCGI (`mod_fcgid` + each version's `php-cgi.exe`, which reads the `php.ini` next to it).
  Changing a project's PHP rewrites its vhost and restarts Apache. Terminals and Composer opened from a project use its PHP first.
- **`.htaccess` check**: `php_value` / `php_flag` / `php_admin_value` lines only work with `mod_php`. Devora flags them on the project card;
  *Convertir a .user.ini* comments them out (`# devora: `) and adds the equivalent `key = value` lines to `<docroot>/.user.ini`
  (PHP re-reads `.user.ini` every 5 minutes at most).
- **New project wizard**: blank, WordPress, Bedrock, Laravel (database created automatically when MySQL is running).
- **Mailpit** (optional, from *Versiones* → Herramientas): captures every email your sites send with `mail()`.
  Devora starts it with the other services (SMTP `127.0.0.1:1025`, UI `127.0.0.1:8025`, ports editable in *Configuración*),
  points `SMTP`, `smtp_port` and `sendmail_from` in PHP's `php.ini` at it, and shows the inbox in the **Correos** page
  (HTML / text / headers, attachments, *Vaciar bandeja*). The tray tooltip shows the unread count.
  Plugins that send through their own SMTP (WP Mail SMTP, Brevo…) bypass it and keep sending real emails.
- **Import/export databases** (Databases page): drop or pick a `.sql`, `.sql.gz` or `.zip` (one `.sql` inside); pick or create the target database (utf8mb4), optionally empty it first, and optionally replace the site URL with [WP-CLI](https://wp-cli.org) (`search-replace` of the `https`/`http` × `www`/non-`www` variants; WP-CLI is downloaded to `bin\wp-cli` on first use; needs a WordPress or Bedrock project named like the database). `DEFINER=` clauses and `CREATE DATABASE`/`USE` lines are stripped. *Exportar* writes a `.sql.gz` made with `mysqldump`.
- Databases page, per-project "create database", terminal with `php`/`mysql`/`composer` on `PATH`, live logs.

## How it works

Your projects live in `%USERPROFILE%\Devora\sites` by default (changeable in *Configuración*).
Internal data lives in `%LOCALAPPDATA%\Devora` (override with the `DEVORA_HOME` environment variable):

```
%LOCALAPPDATA%\Devora
├─ bin\php\php-8.4.x\  bin\apache\apache-2.4.x\  bin\mod_fcgid\mod_fcgid-2.3.x\  bin\mysql\mysql-8.4.x\  bin\phpmyadmin\  bin\composer\
├─ etc\apache\httpd.conf               generated on every Apache start
├─ etc\apache\sites-enabled\auto.<host>.conf   one vhost per project
├─ etc\ssl\                          local CA (ca\) and site certificate
├─ etc\mysql\my.ini
├─ data\mysql-8.4\                     MySQL data
├─ data\mailpit.db  bin\mailpit\        Mailpit inbox and binary
├─ logs\  tmp\  config.json
```

Hosts entries are written to `C:\Windows\System32\drivers\etc\hosts` as
`127.0.0.1  <host>  # devora`. Lines without that marker (including Laragon's) are never touched.
Writing the hosts file needs administrator rights, so Windows shows a UAC prompt when the list of sites changes.

## HTTPS

Every site works over `https://<site>.<tld>` and `https://www.<site>.<tld>` (on by default; switch and port in *Configuración*).
On the first Apache start Devora:

1. creates a local certificate authority, **Devora Local CA** (10 years), with the `openssl.exe` bundled in Apache, in `etc\ssl\ca\`;
2. trusts it in your **current user** certificate store (`certutil -user -addstore Root`; no administrator rights, Windows shows one confirmation dialog). Chrome and Edge then accept it; Firefox uses its own store and may still warn;
3. issues one site certificate (`etc\ssl\site.crt`, 800 days) listing every site, its `www.` alias and `localhost`, and regenerates it when the list of sites changes.

Apache serves HTTPS on `127.0.0.1:443` only (HTTP stays on port 80). Because of that, `.dev` and `.app` domains work too.
If the certificate cannot be created, Apache still starts with HTTP only and Devora shows the reason. If the HTTPS port is busy,
Apache does not start and the message says so. To remove the trust, delete *Devora Local CA* from `certmgr.msc` → Trusted Root Certification Authorities.

## Requirements

- Windows 10/11 x64
- [Microsoft Visual C++ Redistributable 2015-2022 x64](https://aka.ms/vs/17/release/vc_redist.x64.exe) (needed by PHP, Apache and MySQL builds)
- Port 80 and 3306 free (stop Laragon/XAMPP/IIS first, or change the ports in *Configuración*)

## Development

```bash
npm install
npm run tauri dev        # run the app
cd src-tauri && cargo test   # core tests
npm run tauri build      # installers in src-tauri/target/release/bundle (NSIS .exe and .msi)
```

Development needs Node.js 20+, Rust (stable) and the MSVC build tools.

## Publicar una versión

Para mantenedores. Las versiones se publican con GitHub Actions (`.github/workflows/release.yml`) al subir una etiqueta `v*`;
los instaladores se firman con la clave del actualizador y la acción genera `latest.json`, que Devora consulta.

**Una sola vez:** en GitHub → Settings → Secrets and variables → Actions, crea el secreto `TAURI_SIGNING_PRIVATE_KEY`
con el contenido del archivo de clave privada `C:\Users\Francisco\.devora-signing\devora-updater` (pégalo tú mismo; nunca lo subas al repositorio).
La clave pública ya está en `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`). Si pierdes la clave privada, las apps instaladas no podrán actualizarse.

**Cada versión:**

```bash
npm run release -- 0.3.0   # sube la versión en package.json, tauri.conf.json, Cargo.toml y Cargo.lock
```

El script no ejecuta git: imprime los comandos (`git add -A`, `git commit`, `git tag v0.3.0`, `git push --follow-tags`) para que los ejecutes tú.

## License

MIT

## Brand

The UI follows the official Devora brand kit. Assets live in `src/brand/`:

- `devora-tokens.css` + `devora-componentes.css` (loaded in `src/main.tsx`, `<html data-tema="oscuro">`, `<body class="dv">`), fonts in `fuentes/` (SIL OFL licenses included), `devora-tokens.json`.
- `sprite.svg` (UI icons), `logo/`, `ilustraciones/` (empty/error states), `animaciones/` (splash and loading).
- App/installer icons: `src-tauri/icons/` (generated with `npx tauri icon`, `icon.ico` from the kit) and `src-tauri/icons/installer/` (NSIS header/sidebar BMPs).
