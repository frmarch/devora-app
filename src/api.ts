import { invoke } from "@tauri-apps/api/core";

export type ProjectKind = "bedrock" | "laravel" | "wordpress" | "php";
export interface Project { name: string; host: string; url: string; path: string; docroot: string; kind: ProjectKind;
  /** PHP folder the site runs on (own choice or global). */ php: string | null;
  /** PHP folder chosen for this site only; null = global. */ php_override: string | null;
  /** php_value/php_flag lines in .htaccess (ignored under FastCGI). */ htaccess_php: number }
export interface Settings {
  www_dir: string; tld: string; http_port: number; mysql_port: number;
  php_version: string | null; apache_version: string | null; mysql_version: string | null; auto_sync: boolean; manage_hosts: boolean;
  https_enabled: boolean; https_port: number; mail_smtp_port: number; mail_ui_port: number;
  project_php: Record<string, string>;
}
export interface Status {
  apache: boolean; mysql: boolean; php: string | null; apache_version: string | null; mysql_version: string | null;
  phpmyadmin: boolean; composer: boolean; mailpit: boolean; mailpit_installed: boolean; base_dir: string;
}
export interface MailAddress { name: string; address: string }
export interface MailSummary {
  id: string; read: boolean; from: MailAddress | null; to: MailAddress[]; subject: string; created: string; snippet: string; attachments: number;
}
export interface MailList { total: number; unread: number; messages: MailSummary[] }
export interface MailDetail {
  id: string; from: MailAddress | null; to: MailAddress[]; cc: MailAddress[]; subject: string; date: string; html: string; text: string;
  attachments: { name: string; content_type: string; size: number }[]; headers: { name: string; value: string }[];
}
export interface Package { kind: string; version: string; folder: string; url: string; size: string | null }
export interface ImportRequest { file: string; db: string; empty: boolean; project: string | null; from: string | null; to: string | null }
export interface ImportOutcome { db: string; replacements: number | null; replace_error: string | null }
export type Installed = Record<"php" | "apache" | "mysql", string[]>;

export const api = {
  settings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  status: () => invoke<Status>("get_status"),
  projects: () => invoke<Project[]>("list_projects"),
  sync: () => invoke<boolean>("sync_sites"),
  /** Resolves to a warning (e.g. HTTPS not available) when the service started anyway. */
  start: (name: string) => invoke<string | null>("start_service", { name }),
  stop: (name: string) => invoke<void>("stop_service", { name }),
  installed: () => invoke<Installed>("installed_versions"),
  available: () => invoke<Package[]>("available_versions"),
  install: (pkg: Package) => invoke<void>("install_package", { package: pkg }),
  setVersion: (kind: string, folder: string) => invoke<void>("set_version", { kind, folder }),
  createDatabase: (name: string) => invoke<string>("create_database", { name }),
  databases: () => invoke<string[]>("list_databases"),
  importDatabase: (req: ImportRequest) => invoke<ImportOutcome>("import_database", { req }),
  exportDatabase: (db: string, dest: string) => invoke<void>("export_database", { db, dest }),
  terminal: (path?: string) => invoke<void>("open_terminal", { path: path ?? null }),
  openFolder: (path: string) => invoke<void>("open_folder", { path }),
  log: (name: string) => invoke<string>("read_log", { name }),
  clearLog: (name: string) => invoke<void>("clear_log", { name }),
  mails: () => invoke<MailList>("list_mails"),
  mail: (id: string) => invoke<MailDetail>("get_mail", { id }),
  deleteAllMails: () => invoke<void>("delete_all_mails"),
  setProjectPhp: (name: string, folder: string | null) => invoke<void>("set_project_php", { name, folder }),
  convertHtaccess: (name: string) => invoke<number>("convert_htaccess", { name }),
  createProject: (name: string, template: string) => invoke<void>("create_project", { name, template }),
};

export const errText = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e));

/** Address of a project: https when HTTPS is on (the port is omitted when it is the default 443). */
export const siteUrl = (p: Project, s: Settings | null) =>
  s?.https_enabled ? `https://${p.host}${s.https_port === 443 ? "" : `:${s.https_port}`}` : p.url;
