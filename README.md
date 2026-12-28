# Devora

Open-source local PHP development environment for Windows, inspired by Laragon, with a modern UI.
Built with [Tauri 2](https://tauri.app) (Rust core) and React.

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

## License

MIT

## Brand

The UI follows the official Devora brand kit. Assets live in `src/brand/`:

- `devora-tokens.css` + `devora-componentes.css` (loaded in `src/main.tsx`, `<html data-tema="oscuro">`, `<body class="dv">`), fonts in `fuentes/` (SIL OFL licenses included), `devora-tokens.json`.
- `sprite.svg` (UI icons), `logo/`, `ilustraciones/` (empty/error states), `animaciones/` (splash and loading).
- App/installer icons: `src-tauri/icons/` (generated with `npx tauri icon`, `icon.ico` from the kit) and `src-tauri/icons/installer/` (NSIS header/sidebar BMPs).
