import { useCallback, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog, ask, message } from "@tauri-apps/plugin-dialog";
import { parseLogLine } from "./logs";
import { ImportZone, exportDb, useDbProgress } from "./ImportDb";
import { openUrl } from "@tauri-apps/plugin-opener";
import sprite from "./brand/sprite.svg?raw";
import logoOscuro from "./brand/logo/devora-horizontal-oscuro.svg";
import logoClaro from "./brand/logo/devora-horizontal-claro.svg";
import { guardarTema, leerTema, type Tema } from "./tema";
import inicioAnim from "./brand/animaciones/devora-inicio.svg";
import cargandoAnim from "./brand/animaciones/devora-cargando.svg";
import ilSinProyectos from "./brand/ilustraciones/sin-proyectos.svg";
import ilError from "./brand/ilustraciones/servicio-con-error.svg";
import ilListo from "./brand/ilustraciones/todo-listo.svg";
import { getVersion } from "@tauri-apps/api/app";
import { useUpdater, type UpdateState } from "./updater";
import { api, errText, siteUrl, type Installed, type MailAddress, type MailDetail, type MailList, type Package, type Project, type Settings, type Status } from "./api";

type Page = "dashboard" | "projects" | "versions" | "databases" | "mails" | "logs" | "settings";
type Toast = { id: number; text: string; kind: "ok" | "err" };

/** Kit icon (03-iconos-interfaz) from the inlined sprite; takes currentColor. */
function Icon({ n, size = 20 }: { n: string; size?: number }) {
  return <svg width={size} height={size} aria-hidden="true"><use href={`#dv-${n}`} /></svg>;
}

/** Kit loading animation (05-animaciones/devora-cargando.svg). */
function Cargando({ size = 20 }: { size?: number }) {
  return <img className="cargando" src={cargandoAnim} width={size * 0.76} height={size} alt="Cargando" />;
}

type Aura = "activo" | "parcial" | "iniciando" | "error" | "detenido";
const AURA_TEXT: Record<Aura, [string, string]> = {
  activo: ["Todo encendido", "Apache y MySQL en ejecución"],
  parcial: ["Encendido en parte", "Un servicio en ejecución"],
  iniciando: ["Encendiendo", "Iniciando servicios…"],
  error: ["Algo falló", "No se pudo iniciar. Revisa los Registros"],
  detenido: ["Todo detenido", "Ningún servicio en ejecución"],
};

const KIND_LABEL: Record<string, string> = { bedrock: "Bedrock", laravel: "Laravel", wordpress: "WordPress", php: "PHP" };

/** Address of the default local site (localhost, phpMyAdmin): https when HTTPS is on. */
const localUrl = (s: Settings, path: string) =>
  s.https_enabled ? `https://localhost${s.https_port === 443 ? "" : `:${s.https_port}`}${path}` : `http://localhost:${s.http_port}${path}`;

/** Opens a folder in Explorer; failures surface as a native error dialog instead of failing silently. */
function openFolder(path: string) {
  api.openFolder(path).catch((e) => message(errText(e), { title: "Abrir carpeta", kind: "error" }));
}

export default function App() {
  const [page, setPage] = useState<Page>("dashboard");
  const [status, setStatus] = useState<Status | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [projects, setProjects] = useState<Project[]>([]);
  const [phpVersions, setPhpVersions] = useState<string[]>([]);
  const [busy, setBusy] = useState<string | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [starting, setStarting] = useState(false);
  const [failed, setFailed] = useState(false);
  const [splash, setSplash] = useState(true);
  useEffect(() => { const t = setTimeout(() => setSplash(false), 1500); return () => clearTimeout(t); }, []);
  const updater = useUpdater();
  const [bannerOff, setBannerOff] = useState(false);
  const { search: searchUpdate } = updater;
  // One silent check once the splash is gone; errors are only shown on a manual check.
  useEffect(() => { if (!splash) searchUpdate(false); }, [splash, searchUpdate]);

  const toast = useCallback((text: string, kind: Toast["kind"] = "ok") => {
    const id = Date.now() + Math.random();
    setToasts((t) => [...t, { id, text, kind }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), kind === "err" ? 9000 : 3500);
  }, []);

  const refresh = useCallback(async () => {
    const [st, se, pr, ins] = await Promise.all([api.status(), api.settings(), api.projects(), api.installed()]);
    setStatus(st); setSettings(se); setProjects(pr); setPhpVersions(ins.php);
  }, []);

  const run = useCallback(async (key: string, fn: () => Promise<unknown>, ok?: string, start = false) => {
    setBusy(key);
    if (start) { setStarting(true); setFailed(false); }
    try { const r = await fn(); if (ok) toast(ok); if (start && typeof r === "string") toast(r, "err"); } catch (e) { toast(errText(e), "err"); if (start) setFailed(true); }
    finally { setBusy(null); setStarting(false); refresh(); }
  }, [refresh, toast]);

  useEffect(() => { refresh(); }, [refresh]);

  // Dynamic sites: new or removed folders get their vhost and .test entry automatically.
  const hostsKey = useMemo(() => projects.map((p) => p.host + p.docroot).join("|"), [projects]);
  useEffect(() => {
    if (!settings?.auto_sync) return;
    api.sync().catch((e) => toast(errText(e), "err"));
  }, [hostsKey, settings?.auto_sync, toast]);
  useEffect(() => {
    const t = setInterval(() => { api.projects().then(setProjects).catch(() => {}); api.status().then(setStatus).catch(() => {}); }, 4000);
    return () => clearInterval(t);
  }, []);

  const startAll = () => run("all", async () => {
    await api.start("mysql");
    const warning = await api.start("apache");
    // Mailpit is optional: its failure gets its own toast and must not hide the Apache warning or fail the action.
    if (status?.mailpit_installed) { try { await api.start("mailpit"); } catch (e) { toast(errText(e), "err"); } }
    return warning;
  }, "Servicios iniciados", true);
  const stopAll = () => run("all", async () => { await api.stop("mailpit"); await api.stop("apache"); await api.stop("mysql"); }, "Servicios detenidos");
  const running = !!status?.apache || !!status?.mysql || !!status?.mailpit;
  const aura: Aura = starting ? "iniciando" : failed && !(status?.apache && status?.mysql) ? "error"
    : status?.apache && status?.mysql ? "activo" : running ? "parcial" : "detenido";

  const nav: { id: Page; label: string; icon: string }[] = [
    { id: "dashboard", label: "Inicio", icon: "servicios" },
    { id: "projects", label: "Proyectos", icon: "proyectos" },
    { id: "versions", label: "Versiones", icon: "descargar" },
    { id: "databases", label: "Bases de datos", icon: "base-de-datos" },
    { id: "mails", label: "Correos", icon: "correo" },
    { id: "logs", label: "Registros", icon: "registros" },
    { id: "settings", label: "Configuración", icon: "ajustes" },
  ];

  return (
    <div className="shell">
      <div style={{ display: "none" }} dangerouslySetInnerHTML={{ __html: sprite }} />
      {splash && <div className="splash"><img src={inicioAnim} width={114} height={150} alt="Devora" /></div>}
      <aside className="sidebar">
        <div className="brand">
          <img className="logo-fondo-oscuro" src={logoOscuro} height={28} alt="Devora" />
          <img className="logo-fondo-claro" src={logoClaro} height={28} alt="Devora" />
        </div>
        <nav className="dv-nav" aria-label="Principal">
          {nav.map((n) => (
            <a key={n.id} href={`#${n.id}`} aria-current={page === n.id ? "page" : undefined}
              onClick={(e) => { e.preventDefault(); setPage(n.id); }}>
              <Icon n={n.icon} /><span>{n.label}</span>
              {n.id === "projects" && <em>{projects.length}</em>}
            </a>
          ))}
        </nav>
        <div className="side-foot">
          <div className="aura-box" role="status">
            <svg className="dv-aura" data-aura={aura} viewBox="0 0 76 100" role="img" aria-label={AURA_TEXT[aura][0]}>
              <path className="nucleo" d="M0 32H26A18 18 0 0 1 26 68H0Z" />
              <path className="anillo-1" d="M0 20H26A30 30 0 0 1 26 80H0" />
              <path className="anillo-2" d="M0 4H26A46 46 0 0 1 26 96H0" />
            </svg>
            <div><b>{AURA_TEXT[aura][0]}</b><div className="dv-ayuda">{AURA_TEXT[aura][1]}</div></div>
          </div>
          <button className={running ? "dv-boton dv-boton--peligro wide" : "dv-boton wide"} disabled={busy === "all"} onClick={running ? stopAll : startAll}>
            {busy === "all" ? <Cargando /> : <Icon n={running ? "detener" : "iniciar"} />}
            {running ? "Detener todo" : "Iniciar todo"}
          </button>
        </div>
      </aside>

      <main className="content">
        {!bannerOff && ["available", "downloading", "installing"].includes(updater.state.phase) && (
          <UpdateBanner state={updater.state} install={updater.install} dismiss={() => setBannerOff(true)} />
        )}
        {page === "dashboard" && status && settings && (
          <Dashboard status={status} settings={settings} projects={projects} phpVersions={phpVersions} busy={busy} run={run} go={setPage} starting={starting} failed={failed} />
        )}
        {page === "dashboard" && !(status && settings) && <div className="center"><Cargando size={40} /></div>}
        {page === "projects" && settings && <Projects projects={projects} phpVersions={phpVersions} settings={settings} status={status} run={run} busy={busy} toast={toast} />}
        {page === "versions" && status && <Versions status={status} run={run} toast={toast} />}
        {page === "databases" && status && settings && <Databases status={status} settings={settings} projects={projects} run={run} busy={busy} toast={toast} />}
        {page === "mails" && settings && status && <Mails status={status} settings={settings} run={run} busy={busy} go={setPage} />}
        {page === "logs" && <Logs />}
        {page === "settings" && settings && <SettingsPage settings={settings} run={run} updater={updater} />}
      </main>

      <div className="toasts">
        {toasts.map((t) => <div key={t.id} className={`toast ${t.kind}`}>{t.text}</div>)}
      </div>
    </div>
  );
}

type Run = (key: string, fn: () => Promise<unknown>, ok?: string, start?: boolean) => Promise<void>;

function UpdateBanner({ state, install, dismiss }: { state: UpdateState; install: () => void; dismiss: () => void }) {
  const working = state.phase === "downloading" || state.phase === "installing";
  return (
    <div className="dv-aviso banner" role="status">
      <Icon n="descargar" size={22} />
      <div className="dv-aviso__texto">
        {state.phase === "available" && <>Hay una versión nueva de Devora (v{state.version}).</>}
        {state.phase === "downloading" && <>Descargando v{state.version}{state.pct !== null ? ` (${state.pct}%)` : "…"}</>}
        {state.phase === "installing" && <>Instalando v{state.version}. Devora se reiniciará sola…</>}
      </div>
      {state.phase === "available" && <>
        <button className="dv-boton" onClick={install}>Actualizar ahora</button>
        <button className="dv-boton dv-boton--fantasma" onClick={dismiss}>Más tarde</button>
      </>}
      {working && <Cargando />}
    </div>
  );
}

function Header({ title, sub, children }: { title: string; sub?: string; children?: React.ReactNode }) {
  return (
    <header className="page-head">
      <div><h1>{title}</h1>{sub && <p>{sub}</p>}</div>
      <div className="actions">{children}</div>
    </header>
  );
}

type SvcState = "activo" | "iniciando" | "error" | "detenido";
const SVC_TEXT: Record<SvcState, string> = { activo: "En ejecución", iniciando: "Iniciando", error: "Error al iniciar", detenido: "Detenido" };

function ServiceRow({ name, label, version, port, on, busy, run, state, extra }: {
  name: string; label: string; version: string | null; port: number; on: boolean; busy: string | null; run: Run; state: SvcState; extra?: React.ReactNode;
}) {
  return (
    <li className="dv-fila">
      <div className="dv-fila__nombre">{label} <span className="dv-codigo dv-secundario">{version ?? "No instalado"}</span></div>
      <div className="dv-codigo">:{port}</div>
      <div className={`dv-estado dv-estado--${state}`}>{SVC_TEXT[state]}</div>
      <div className="row">
        <button className={on ? "dv-boton dv-boton--secundario" : "dv-boton"} disabled={busy === name || !version}
          onClick={() => run(name, () => (on ? api.stop(name) : api.start(name)), on ? `${label} detenido` : `${label} iniciado`, !on)}>
          {busy === name ? <Cargando /> : <Icon n={on ? "detener" : "iniciar"} />}
          {on ? "Detener" : "Iniciar"}
        </button>
        {extra}
      </div>
    </li>
  );
}

function Dashboard({ status, settings, projects, phpVersions, busy, run, go, starting, failed }: {
  status: Status; settings: Settings; projects: Project[]; phpVersions: string[]; busy: string | null; run: Run; go: (p: Page) => void; starting: boolean; failed: boolean;
}) {
  const missing = !status.apache_version || !status.php || !status.mysql_version;
  const st = (name: string, on: boolean): SvcState =>
    on ? "activo" : starting && (busy === name || busy === "all") ? "iniciando" : failed ? "error" : "detenido";
  return (
    <>
      <Header title="Inicio" sub={`Tus proyectos en ${settings.www_dir} se publican como carpeta.${settings.tld}`}>
        <button className="dv-boton dv-boton--secundario" onClick={() => api.terminal()}><Icon n="terminal" />Terminal</button>
        <button className="dv-boton dv-boton--secundario" onClick={() => openFolder(settings.www_dir)}><Icon n="abrir" />Carpeta sites</button>
      </Header>
      {missing && (
        <div className="dv-aviso banner">
          <Icon n="alerta" size={22} />
          <div className="dv-aviso__texto"><b>Faltan componentes.</b> Descarga Apache, PHP y MySQL (y phpMyAdmin) para empezar.</div>
          <button className="dv-boton" onClick={() => go("versions")}>Ir a Versiones</button>
        </div>
      )}
      <h2 className="sec-title">Servicios</h2>
      <ul className="dv-lista">
        <ServiceRow name="apache" label="Apache" version={status.apache_version} port={settings.http_port} on={status.apache} state={st("apache", status.apache)} busy={busy} run={run}
          extra={status.apache && <button className="dv-boton dv-boton--secundario dv-boton--icono" aria-label="Abrir sitio local" onClick={() => openUrl(localUrl(settings, ""))}><Icon n="navegador" /></button>} />
        <ServiceRow name="mysql" label="MySQL" version={status.mysql_version} port={settings.mysql_port} on={status.mysql} state={st("mysql", status.mysql)} busy={busy} run={run}
          extra={status.phpmyadmin && status.apache && (
            <button className="dv-boton dv-boton--fantasma" onClick={() => openUrl(localUrl(settings, "/phpmyadmin"))}>phpMyAdmin</button>)} />
        {status.mailpit_installed && (
          <ServiceRow name="mailpit" label="Mailpit" version="SMTP" port={settings.mail_smtp_port} on={status.mailpit} state={st("mailpit", status.mailpit)} busy={busy} run={run}
            extra={status.mailpit && <button className="dv-boton dv-boton--fantasma" onClick={() => go("mails")}>Ver correos</button>} />
        )}
        <li className="dv-fila">
          <div className="dv-fila__nombre">PHP <span className="dv-codigo dv-secundario">{status.php ?? "No instalado"}</span></div>
          <div />
          <div className={`dv-estado ${status.php ? "dv-estado--activo" : ""}`}>{status.php ? "Instalado" : "No instalado"}</div>
          <div className="row"><button className="dv-boton dv-boton--secundario" onClick={() => go("versions")}>Cambiar versión</button></div>
        </li>
      </ul>
      <div className="section-head"><h2>Proyectos recientes</h2><button className="dv-boton dv-boton--fantasma" onClick={() => go("projects")}>Ver todos</button></div>
      <div className="project-grid">
        {projects.slice(0, 6).map((p) => <ProjectCard key={p.path} p={p} settings={settings} status={status} run={run} busy={busy} phpVersions={phpVersions} />)}
      </div>
      {projects.length === 0 && (
        <Empty img={ilSinProyectos} title="Aún no tienes proyectos"
          text={`Crea una carpeta en ${settings.www_dir} y Devora le asigna su dirección .${settings.tld}.`}
          action={<button className="dv-boton" onClick={() => go("projects")}>Crear proyecto</button>} />
      )}
    </>
  );
}

function Empty({ img, title, text, action }: { img: string; title: string; text: string; action?: React.ReactNode }) {
  return (
    <div className="dv-vacio">
      <img src={img} alt="" /><h3>{title}</h3><div className="dv-secundario">{text}</div>{action}
    </div>
  );
}

const phpLabel = (folder: string) => folder.replace(/^php-/, "PHP ");

function ProjectCard({ p, settings, status, run, busy, phpVersions }: { p: Project; settings: Settings; status: Status | null; run: Run; busy: string | null; phpVersions: string[] }) {
  const convertir = async () => {
    const ok = await ask(
      `Se comentarán ${p.htaccess_php} línea(s) php_value/php_flag del .htaccess de ${p.name} (con el prefijo «# devora: ») y se agregarán a .user.ini. Apache con FastCGI ignora esas líneas en .htaccess. ¿Convertir?`,
      { title: "Convertir a .user.ini", kind: "warning", okLabel: "Convertir", cancelLabel: "Cancelar" });
    if (ok) run(`ht-${p.name}`, () => api.convertHtaccess(p.name), "Convertido a .user.ini (los cambios pueden tardar unos minutos en aplicarse)");
  };
  const globalPhp = status?.php;
  const docrootRel = p.docroot.length > p.path.length ? p.docroot.slice(p.path.length).replace(/\\/g, "/") : "/";
  return (
    <div className="card project">
      <div className="project-top">
        <div className={`avatar k-${p.kind}`}>{p.name.slice(0, 1).toUpperCase()}</div>
        <div className="grow">
          <h3>{p.name}</h3>
          <button className="link url" onClick={() => openUrl(siteUrl(p, settings))}>{p.host}<Icon n="abrir" size={14} /></button>
        </div>
        <span className={`tag k-${p.kind}`}>{KIND_LABEL[p.kind]}</span>
      </div>
      <p className="muted small">Sirve desde <code>{docrootRel}</code></p>
      <label className="muted small row">PHP
        <select className="dv-entrada" aria-label={`Versión de PHP de ${p.name}`} value={p.php_override ?? ""} disabled={busy === `php-${p.name}` || phpVersions.length === 0}
          onChange={(e) => run(`php-${p.name}`, () => api.setProjectPhp(p.name, e.target.value || null), `${p.name} ahora usa ${e.target.value ? phpLabel(e.target.value) : "la versión global"}`)}>
          <option value="">Global{globalPhp ? ` (${phpLabel(globalPhp)})` : ""}</option>
          {phpVersions.map((v) => <option key={v} value={v}>{phpLabel(v)}</option>)}
        </select>
        {busy === `php-${p.name}` && <Cargando size={16} />}
      </label>
      {p.htaccess_php > 0 && (
        <div className="dv-aviso row">
          <Icon n="alerta" size={16} /><span className="small">php_value en .htaccess</span>
          <button className="dv-boton dv-boton--secundario sm" disabled={busy === `ht-${p.name}`} onClick={convertir}>Convertir a .user.ini</button>
        </div>
      )}
      <div className="row">
        <button className="dv-boton dv-boton--secundario sm" disabled={!status?.apache} onClick={() => openUrl(siteUrl(p, settings))}><Icon n="navegador" />Abrir</button>
        <button className="dv-boton dv-boton--secundario sm" title="Abrir en el explorador" onClick={() => openFolder(p.path)}><Icon n="abrir" />Carpeta</button>
        <button className="dv-boton dv-boton--secundario dv-boton--icono sm" aria-label="Abrir terminal" title="Abrir terminal" onClick={() => api.terminal(p.path)}><Icon n="terminal" /></button>
        <button className="dv-boton dv-boton--secundario sm" disabled={!status?.mysql || busy === `db-${p.name}`}
          onClick={() => run(`db-${p.name}`, async () => api.createDatabase(p.name), `Base de datos creada para ${p.name}`)}>
          <Icon n="base-de-datos" />Crear BD
        </button>
      </div>
    </div>
  );
}

function Projects({ projects, phpVersions, settings, status, run, busy, toast }: {
  projects: Project[]; phpVersions: string[]; settings: Settings; status: Status | null; run: Run; busy: string | null; toast: (t: string, k?: "ok" | "err") => void;
}) {
  const [q, setQ] = useState("");
  const [showNew, setShowNew] = useState(false);
  const list = projects.filter((p) => (p.name + p.host + p.kind).toLowerCase().includes(q.toLowerCase()));
  return (
    <>
      <Header title="Proyectos">
        <button className="dv-boton dv-boton--secundario" onClick={() => openFolder(settings.www_dir)}><Icon n="abrir" />Abrir carpeta</button>
        <button className="dv-boton dv-boton--secundario" disabled={busy === "sync"} onClick={() => run("sync", api.sync, "Sitios sincronizados")}>
          {busy === "sync" ? <Cargando /> : <Icon n="actualizar" />}Recargar
        </button>
        <button className="dv-boton" onClick={() => setShowNew(true)}><Icon n="agregar" />Nuevo proyecto</button>
      </Header>
      <div className="search"><Icon n="buscar" /><input className="dv-entrada" placeholder="Buscar proyecto…" aria-label="Buscar proyecto" value={q} onChange={(e) => setQ(e.target.value)} /></div>
      <div className="project-grid">
        {list.map((p) => <ProjectCard key={p.path} p={p} settings={settings} status={status} run={run} busy={busy} phpVersions={phpVersions} />)}
      </div>
      {list.length === 0 && (projects.length === 0
        ? <Empty img={ilSinProyectos} title="Aún no tienes proyectos" text={`Crea el primero y Devora le asigna su dirección .${settings.tld}.`}
            action={<button className="dv-boton" onClick={() => setShowNew(true)}>Crear proyecto</button>} />
        : <Empty img={ilSinProyectos} title="Sin resultados" text="No hay proyectos que coincidan. Prueba con otro nombre." />)}
      {showNew && <NewProject status={status} onClose={() => setShowNew(false)} run={run} toast={toast} tld={settings.tld} https={settings.https_enabled} />}
    </>
  );
}

function NewProject({ onClose, run, status, tld, https }: { onClose: () => void; run: Run; status: Status | null; toast: (t: string, k?: "ok" | "err") => void; tld: string; https: boolean }) {
  const [name, setName] = useState("");
  const [tpl, setTpl] = useState("blank");
  const needsComposer = tpl === "bedrock" || tpl === "laravel";
  const slug = name.toLowerCase().normalize("NFD").replace(/[\u0300-\u036f]/g, "").replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
  const templates = [
    { id: "blank", label: "En blanco", desc: "index.php con phpinfo()" },
    { id: "wordpress", label: "WordPress", desc: "Última versión oficial" },
    { id: "bedrock", label: "Bedrock", desc: "roots/bedrock vía Composer" },
    { id: "laravel", label: "Laravel", desc: "laravel/laravel vía Composer" },
  ];
  return (
    <div className="modal-bg" onClick={onClose}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        <h2>Nuevo proyecto</h2>
        <label className="dv-campo">Nombre<input className="dv-entrada" autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder="mi-proyecto" /></label>
        {slug && <p className="muted small">Se publicará en <b>{https ? "https" : "http"}://{slug}.{tld}</b></p>}
        <div className="tpl-grid">
          {templates.map((t) => (
            <button key={t.id} className={tpl === t.id ? "tpl active" : "tpl"} onClick={() => setTpl(t.id)}>
              <b>{t.label}</b><span>{t.desc}</span>
            </button>
          ))}
        </div>
        {needsComposer && !status?.composer && <p className="dv-ayuda dv-ayuda--error">Necesitas instalar Composer en Versiones.</p>}
        {tpl !== "blank" && <p className="muted small">Si MySQL está encendido, se crea también la base de datos <code>{slug.replace(/-/g, "_")}</code>.</p>}
        <div className="row end">
          <button className="dv-boton dv-boton--secundario" onClick={onClose}>Cancelar</button>
          <button className="dv-boton" disabled={!slug || (needsComposer && !status?.composer)}
            onClick={() => { onClose(); run("create", () => api.createProject(name, tpl), `Proyecto ${slug} creado`); }}>Crear</button>
        </div>
      </div>
    </div>
  );
}

function Versions({ status, run, toast }: { status: Status; run: Run; toast: (t: string, k?: "ok" | "err") => void }) {
  const [installed, setInstalled] = useState<Installed>({ php: [], apache: [], mysql: [] });
  const [available, setAvailable] = useState<Package[] | null>(null);
  const [progress, setProgress] = useState<Record<string, { received: number; total: number; stage: string }>>({});

  const load = useCallback(() => { api.installed().then(setInstalled); }, []);
  useEffect(() => {
    load();
    api.available().then(setAvailable).catch((e) => { toast(errText(e), "err"); setAvailable([]); });
    const un = listen<{ folder: string; received: number; total: number; stage: string }>("download-progress", (e) =>
      setProgress((p) => ({ ...p, [e.payload.folder]: e.payload })));
    return () => { un.then((f) => f()); };
  }, [load, toast]);

  const active: Record<string, string | null> = { php: status.php, apache: status.apache_version, mysql: status.mysql_version };
  const sections = [
    { kind: "php", title: "PHP", desc: "Builds Thread Safe x64 oficiales de windows.php.net" },
    { kind: "apache", title: "Apache", desc: "Apache Lounge (Win64)" },
    { kind: "mysql", title: "MySQL", desc: "MySQL Community Server (cdn.mysql.com)" },
  ] as const;

  const install = (p: Package) => run(`dl-${p.folder || p.kind}`, async () => { await api.install(p); load(); }, `${p.kind} ${p.version} instalado`);

  return (
    <>
      <Header title="Versiones" sub="Descarga varias versiones y cambia entre ellas con un clic. Todo se guarda en tu carpeta de Devora." />
      {sections.map((s) => (
        <section key={s.kind} className="card block">
          <div className="section-head"><div><h2>{s.title}</h2><p className="muted small">{s.desc}</p></div></div>
          <div className="versions">
            {installed[s.kind].map((v) => (
              <div key={v} className={`version ${active[s.kind] === v ? "current" : ""}`}>
                <span>{v}</span>
                {active[s.kind] === v ? <span className="dv-estado dv-estado--activo"><Icon n="listo" size={16} />Activa</span> :
                  <button className="dv-boton dv-boton--secundario sm" onClick={() => run(`use-${v}`, () => api.setVersion(s.kind, v), `${s.title} → ${v}`)}>Usar</button>}
              </div>
            ))}
            {installed[s.kind].length === 0 && <p className="muted small">Ninguna instalada todavía.</p>}
          </div>
          <div className="downloads">
            {available === null ? <p className="muted small row"><Cargando size={20} /> Consultando versiones…</p> :
              available.filter((p) => p.kind === s.kind && !installed[s.kind].includes(p.folder)).map((p) => (
                <DownloadChip key={p.url} p={p} prog={progress[p.folder]} onClick={() => install(p)} />
              ))}
          </div>
        </section>
      ))}
      <section className="card block">
        <div className="section-head"><div><h2>Herramientas</h2><p className="muted small">phpMyAdmin, Composer y Mailpit (captura los correos de tus sitios)</p></div></div>
        <div className="downloads">
          {(available ?? []).filter((p) => p.kind === "phpmyadmin" || p.kind === "composer" || p.kind === "mailpit").map((p) => {
            const has = p.kind === "phpmyadmin" ? status.phpmyadmin : p.kind === "composer" ? status.composer : status.mailpit_installed;
            return <DownloadChip key={p.url} p={p} prog={progress[p.kind]} done={has} onClick={() => install(p)} />;
          })}
        </div>
      </section>
    </>
  );
}

function DownloadChip({ p, prog, onClick, done }: { p: Package; prog?: { received: number; total: number; stage: string }; onClick: () => void; done?: boolean }) {
  const working = prog && prog.stage !== "done";
  const pct = prog && prog.total ? Math.round((prog.received / prog.total) * 100) : null;
  const label = p.kind === "phpmyadmin" ? "phpMyAdmin" : p.kind === "composer" ? "Composer" : p.kind === "mailpit" ? "Mailpit" : p.version;
  if (done && !working) {
    return (
      <div className="version current">
        <span className="dv-estado dv-estado--activo"><Icon n="listo" size={16} />{label} instalado</span>
        <button className="dv-boton dv-boton--fantasma dv-boton--icono sm" onClick={onClick} title="Descargar la última versión" aria-label="Descargar la última versión">
          <Icon n="actualizar" size={16} />
        </button>
      </div>
    );
  }
  return (
    <button className="dl" disabled={!!working} onClick={onClick}>
      {working ? <Cargando size={18} /> : <Icon n={done ? "actualizar" : "descargar"} size={18} />}
      <span>{label}</span>
      {working && <small>{prog!.stage === "extract" ? "extrayendo…" : pct !== null ? `${pct}%` : `${(prog!.received / 1e6).toFixed(1)} MB`}</small>}
      {!working && !done && p.size && <small>{p.size}</small>}
      {working && pct !== null && <i className="bar" style={{ width: `${pct}%` }} />}
    </button>
  );
}

function Databases({ status, settings, projects, run, busy, toast }: { status: Status; settings: Settings; projects: Project[]; run: Run; busy: string | null; toast: (t: string, k?: "ok" | "err") => void }) {
  const [dbs, setDbs] = useState<string[]>([]);
  const [exporting, setExporting] = useState<string | null>(null);
  const prog = useDbProgress();
  const [name, setName] = useState("");
  const load = useCallback(() => { if (status.mysql) api.databases().then(setDbs).catch(() => setDbs([])); }, [status.mysql]);
  useEffect(load, [load]);
  return (
    <>
      <Header title="Bases de datos" sub="Usuario root sin contraseña en 127.0.0.1 (solo desarrollo local).">
        {status.phpmyadmin && <button className="dv-boton" disabled={!status.apache} onClick={() => api.settings().then((s) => openUrl(localUrl(s, "/phpmyadmin")))}>Abrir phpMyAdmin</button>}
      </Header>
      {!status.mysql ? (
        <Empty img={ilError} title="MySQL está detenido" text="Inicia MySQL para ver y crear tus bases de datos."
          action={<button className="dv-boton" disabled={busy === "mysql" || !status.mysql_version}
            onClick={() => run("mysql", () => api.start("mysql"), "MySQL iniciado", true)}>
            {busy === "mysql" ? <Cargando /> : <Icon n="iniciar" />}Iniciar MySQL</button>} />
      ) : (
        <>
          <div className="row create-db">
            <input className="dv-entrada" placeholder="nombre_base_datos" aria-label="Nombre de la base de datos" value={name} onChange={(e) => setName(e.target.value)} />
            <button className="dv-boton" disabled={!name} onClick={() => run("newdb", async () => { await api.createDatabase(name); setName(""); load(); }, "Base de datos creada")}>
              <Icon n="agregar" />Crear
            </button>
          </div>
          <ImportZone dbs={dbs} projects={projects} settings={settings} toast={toast} onDone={load} />
          {dbs.length === 0 && <Empty img={ilListo} title="MySQL está listo" text="Aún no hay bases de datos. Crea la primera arriba." />}
          <div className="db-list">{dbs.map((d) => (
            <div key={d} className="card db">
              <span className="db-name"><Icon n="base-de-datos" /><span className="dv-codigo" title={d}>{d}</span></span>
              <button className="dv-boton dv-boton--secundario sm" disabled={exporting !== null} onClick={() => exportDb(d, toast, setExporting)}>
                {exporting === d ? <><Cargando size={16} />{prog["export" + d] ? `${(prog["export" + d].read / 1e6).toFixed(1)} MB` : "Exportando…"}</> : "Exportar"}
              </button>
            </div>
          ))}</div>
        </>
      )}
    </>
  );
}

const addr = (a: MailAddress | null | undefined) => (a ? (a.name ? `${a.name} <${a.address}>` : a.address) : "(sin remitente)");
const who = (a: MailAddress | null | undefined) => (a ? a.name || a.address : "(sin remitente)");

/** Readable date: "hace 5 min", the time for today, otherwise day and month. */
function mailDate(iso: string): string {
  const t = new Date(iso);
  if (isNaN(t.getTime())) return "";
  const mins = Math.floor((Date.now() - t.getTime()) / 60000);
  if (mins < 1) return "ahora";
  if (mins < 60) return `hace ${mins} min`;
  if (t.toDateString() === new Date().toDateString()) return t.toLocaleTimeString("es", { hour: "2-digit", minute: "2-digit" });
  return t.toLocaleDateString("es", { day: "numeric", month: "short", year: t.getFullYear() === new Date().getFullYear() ? undefined : "numeric" });
}

const kb = (n: number) => (n < 1024 ? `${n} B` : `${(n / 1024).toFixed(1)} KB`);

function Mails({ status, settings, run, busy, go }: { status: Status; settings: Settings; run: Run; busy: string | null; go: (p: Page) => void }) {
  const [list, setList] = useState<MailList | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [sel, setSel] = useState<string | null>(null);
  const [detail, setDetail] = useState<MailDetail | null>(null);
  const [tab, setTab] = useState<"html" | "text" | "headers">("html");

  // Poll every 3 s while the page is open and Mailpit runs.
  useEffect(() => {
    if (!status.mailpit) { setList(null); return; }
    const load = () => api.mails().then((l) => { setList(l); setError(null); }).catch((e) => setError(errText(e)));
    load();
    const t = setInterval(load, 3000);
    return () => clearInterval(t);
  }, [status.mailpit]);

  const open = (id: string) => {
    setSel(id); setDetail(null); setTab("html");
    api.mail(id).then((d) => { setDetail(d); if (!d.html) setTab("text"); }).catch((e) => setError(errText(e)));
  };
  const clear = async () => {
    if (!(await ask("¿Vaciar la bandeja? Se borrarán todos los correos capturados.", { title: "Vaciar bandeja", kind: "warning", okLabel: "Vaciar", cancelLabel: "Cancelar" }))) return;
    await run("mails-clear", async () => { await api.deleteAllMails(); setSel(null); setDetail(null); setList(await api.mails()); }, "Bandeja vacía");
  };

  const head = (
    <Header title="Correos" sub="Los correos que envían tus sitios con mail() se quedan aquí; nunca salen de tu equipo.">
      <button className="dv-boton dv-boton--secundario" disabled={!status.mailpit} onClick={() => openUrl(`http://127.0.0.1:${settings.mail_ui_port}`)}><Icon n="navegador" />Abrir Mailpit</button>
      <button className="dv-boton dv-boton--secundario" disabled={!list?.messages.length || busy === "mails-clear"} onClick={clear}><Icon n="eliminar" />Vaciar bandeja</button>
    </Header>
  );
  const notice = (
    <div className="dv-aviso banner">
      <Icon n="info" size={22} />
      <div className="dv-aviso__texto">Los plugins que envían por SMTP propio (WP Mail SMTP, Brevo…) no pasan por Devora y siguen enviando correos reales.</div>
    </div>
  );

  if (!status.mailpit_installed) {
    return <>{head}{notice}<Empty img={ilError} title="Mailpit no está instalado" text="Descárgalo en Versiones para capturar los correos de tus sitios."
      action={<button className="dv-boton" onClick={() => go("versions")}>Ir a Versiones</button>} /></>;
  }
  if (!status.mailpit) {
    return <>{head}{notice}<Empty img={ilError} title="Mailpit está detenido" text="Inícialo para recibir los correos de tus sitios."
      action={<button className="dv-boton" disabled={busy === "mailpit"} onClick={() => run("mailpit", () => api.start("mailpit"), "Mailpit iniciado", true)}>
        {busy === "mailpit" ? <Cargando /> : <Icon n="iniciar" />}Iniciar Mailpit</button>} /></>;
  }
  return (
    <>
      {head}{notice}
      {error && <p className="dv-ayuda dv-ayuda--error">{error}</p>}
      {list && list.messages.length === 0 ? (
        <Empty img={ilListo} title="Bandeja vacía" text={`Cuando un sitio envíe un correo con mail() aparecerá aquí. Servidor SMTP: 127.0.0.1:${settings.mail_smtp_port}.`} />
      ) : (
        <div className="mail-layout">
          <ul className="mail-list card" aria-label="Bandeja de entrada">
            {(list?.messages ?? []).map((m) => (
              <li key={m.id}>
                <button className={`mail-item${m.read ? "" : " unread"}${sel === m.id ? " active" : ""}`} onClick={() => open(m.id)}>
                  <span className="mail-from">{who(m.from)}</span>
                  <span className="mail-date muted small">{mailDate(m.created)}</span>
                  <span className="mail-subject">{m.subject || "(sin asunto)"}</span>
                  <span className="mail-to muted small">Para: {m.to.map((a) => a.address).join(", ") || "—"}</span>
                </button>
              </li>
            ))}
          </ul>
          <section className="mail-detail card">
            {!sel && <p className="muted">Elige un correo para verlo.</p>}
            {sel && !detail && <div className="center"><Cargando size={32} /></div>}
            {detail && (
              <>
                <h2>{detail.subject || "(sin asunto)"}</h2>
                <dl className="mail-meta small">
                  <dt>De</dt><dd>{addr(detail.from)}</dd>
                  <dt>Para</dt><dd>{detail.to.map(addr).join(", ") || "—"}</dd>
                  {detail.cc.length > 0 && <><dt>Cc</dt><dd>{detail.cc.map(addr).join(", ")}</dd></>}
                  <dt>Fecha</dt><dd>{new Date(detail.date).toLocaleString("es")}</dd>
                </dl>
                {detail.attachments.length > 0 && (
                  <ul className="mail-attachments small">
                    {detail.attachments.map((a, i) => <li key={i}><Icon n="descargar" size={16} />{a.name || "(sin nombre)"} <span className="muted">{a.content_type} · {kb(a.size)}</span></li>)}
                  </ul>
                )}
                <div className="tabs">
                  {([["html", "HTML"], ["text", "Texto"], ["headers", "Encabezados"]] as const).map(([k, l]) => (
                    <button key={k} className={tab === k ? "tab active" : "tab"} onClick={() => setTab(k)}>{l}</button>
                  ))}
                </div>
                {tab === "html" && (detail.html
                  ? <iframe className="mail-frame" title="Contenido del correo" sandbox="" srcDoc={detail.html} />
                  : <p className="muted">Este correo no tiene versión HTML.</p>)}
                {tab === "text" && <pre className="mail-text dv-codigo">{detail.text || "Este correo no tiene versión de texto."}</pre>}
                {tab === "headers" && (
                  <dl className="mail-headers dv-codigo small">
                    {detail.headers.map((h, i) => <div key={i}><dt>{h.name}</dt><dd>{h.value}</dd></div>)}
                  </dl>
                )}
              </>
            )}
          </section>
        </div>
      )}
    </>
  );
}

function Logs() {
  const [name, setName] = useState("apache");
  const [text, setText] = useState("");
  const load = useCallback(() => api.log(name).then(setText).catch(() => setText("")), [name]);
  useEffect(() => {
    load();
    const t = setInterval(load, 3000);
    return () => clearInterval(t);
  }, [load]);
  const clear = async () => {
    if (!(await ask("¿Limpiar este registro? Se borrará todo su contenido.", { title: "Limpiar registro", kind: "warning", okLabel: "Limpiar", cancelLabel: "Cancelar" }))) return;
    try { await api.clearLog(name); } catch (e) { await message(errText(e), { title: "Limpiar registro", kind: "error" }); }
    load();
  };
  const lines = text ? text.split("\n").map(parseLogLine) : [];
  return (
    <>
      <Header title="Registros">
        <div className="tabs">
          {[["apache", "Apache errores"], ["access", "Apache accesos"], ["mysql", "MySQL"]].map(([k, l]) => (
            <button key={k} className={name === k ? "tab active" : "tab"} onClick={() => setName(k)}>{l}</button>
          ))}
        </div>
        <button className="dv-boton dv-boton--secundario" disabled={!text} onClick={clear}><Icon n="eliminar" />Limpiar</button>
      </Header>
      <div className="log dv-codigo">
        {lines.length === 0 ? "Sin registros todavía." : lines.map((l, i) => (
          <div key={i} className="log-line"><span className="log-date">{l.date}</span><span className="log-rest">{l.rest}</span></div>
        ))}
      </div>
    </>
  );
}

function SettingsPage({ settings, run, updater }: { settings: Settings; run: Run; updater: ReturnType<typeof useUpdater> }) {
  const [version, setVersion] = useState("");
  useEffect(() => { getVersion().then(setVersion).catch(() => {}); }, []);
  const u = updater.state;
  const checking = u.phase === "checking" || u.phase === "downloading" || u.phase === "installing";
  const [s, setS] = useState(settings);
  const pick = async () => {
    const dir = await openDialog({ directory: true, defaultPath: s.www_dir });
    if (typeof dir === "string") setS({ ...s, www_dir: dir });
  };
  const [tema, setTema] = useState<Tema>(leerTema);
  const elegirTema = (t: Tema) => { guardarTema(t); setTema(t); };
  return (
    <>
      <Header title="Configuración" sub="Los cambios de dominio o puerto regeneran los sitios automáticamente." />
      <div className="card block form">
        <div className="dv-campo">Actualizaciones
          <div className="row">
            <span>Versión instalada: <b className="dv-codigo">{version ? `v${version}` : "…"}</b></span>
            {u.phase === "available"
              ? <button className="dv-boton" onClick={updater.install}>Actualizar a v{u.version}</button>
              : <button className="dv-boton dv-boton--secundario" disabled={checking} onClick={() => updater.search(true)}>
                {checking ? <Cargando size={16} /> : <Icon n="actualizar" />}Buscar actualizaciones</button>}
          </div>
          <small className={u.phase === "error" ? "dv-ayuda dv-ayuda--error" : "muted"} role="status">
            {u.phase === "checking" && "Buscando actualizaciones…"}
            {u.phase === "uptodate" && "Devora está al día."}
            {u.phase === "available" && `Hay una versión nueva disponible: v${u.version}.`}
            {u.phase === "downloading" && `Descargando v${u.version}${u.pct !== null ? ` (${u.pct}%)` : "…"}`}
            {u.phase === "installing" && "Instalando… Devora se reiniciará sola."}
            {u.phase === "error" && `No se pudo buscar o instalar la actualización: ${u.message}`}
          </small>
        </div>
        <div className="dv-campo">Tema
          <div className="seg" role="group" aria-label="Tema">
            {([["oscuro", "Oscuro"], ["claro", "Claro"], ["sistema", "Sistema"]] as const).map(([v, l]) => (
              <button key={v} className="seg-op" aria-pressed={tema === v} onClick={() => elegirTema(v)}>{l}</button>))}
          </div>
          <small className="muted">«Sistema» sigue el tema de Windows y cambia con él.</small>
        </div>
        <label>Carpeta de proyectos
          <div className="row"><input className="dv-entrada" value={s.www_dir} onChange={(e) => setS({ ...s, www_dir: e.target.value })} />
            <button className="dv-boton dv-boton--secundario" onClick={pick}>Elegir…</button>
            <button className="dv-boton dv-boton--secundario dv-boton--icono" type="button" aria-label="Abrir en el explorador" title="Abrir en el explorador" onClick={() => openFolder(s.www_dir)}><Icon n="abrir" /></button></div>
        </label>
        <label>Dominio local
          <div className="row tld"><span>carpeta.</span><input className="dv-entrada" value={s.tld} onChange={(e) => setS({ ...s, tld: e.target.value })} /></div>
          <small className="muted">{s.https_enabled
            ? <>Ej: <b>test</b> → mi-proyecto.test. Con HTTPS activado también funcionan <b>.dev</b> y <b>.app</b>.</>
            : <>Ej: <b>test</b> → mi-proyecto.test. Evita <b>.dev</b> y <b>.app</b>: los navegadores fuerzan HTTPS en ellos.</>}</small>
        </label>
        <div className="grid2">
          <label className="dv-campo">Puerto HTTP<input className="dv-entrada dv-codigo" type="number" value={s.http_port} onChange={(e) => setS({ ...s, http_port: Number(e.target.value) })} /></label>
          <label className="dv-campo">Puerto MySQL<input className="dv-entrada dv-codigo" type="number" value={s.mysql_port} onChange={(e) => setS({ ...s, mysql_port: Number(e.target.value) })} /></label>
        </div>
        <div className="grid2">
          <label className="dv-campo">Puerto SMTP de Mailpit<input className="dv-entrada dv-codigo" type="number" value={s.mail_smtp_port} onChange={(e) => setS({ ...s, mail_smtp_port: Number(e.target.value) })} /></label>
          <label className="dv-campo">Puerto de la interfaz de Mailpit<input className="dv-entrada dv-codigo" type="number" value={s.mail_ui_port} onChange={(e) => setS({ ...s, mail_ui_port: Number(e.target.value) })} /></label>
        </div>
        <label className="check"><input className="dv-interruptor" type="checkbox" role="switch" checked={s.https_enabled} onChange={(e) => setS({ ...s, https_enabled: e.target.checked })} />
          HTTPS para todos los sitios (certificado local de confianza; Windows pide confirmar la primera vez)</label>
        {s.https_enabled && <label className="dv-campo">Puerto HTTPS<input className="dv-entrada dv-codigo" type="number" value={s.https_port} onChange={(e) => setS({ ...s, https_port: Number(e.target.value) })} /></label>}
        <label className="check"><input className="dv-interruptor" type="checkbox" role="switch" checked={s.auto_sync} onChange={(e) => setS({ ...s, auto_sync: e.target.checked })} />
          Crear los sitios automáticamente cuando aparece una carpeta nueva</label>
        <label className="check"><input className="dv-interruptor" type="checkbox" role="switch" checked={s.manage_hosts} onChange={(e) => setS({ ...s, manage_hosts: e.target.checked })} />
          Gestionar el archivo hosts de Windows (pide permiso de administrador al agregar sitios)</label>
        <div className="row end">
          <button className="dv-boton" onClick={() => run("settings", async () => { await api.saveSettings(s); await api.sync(); }, "Configuración guardada")}>Guardar</button>
        </div>
      </div>
    </>
  );
}
