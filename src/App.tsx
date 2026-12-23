import { useCallback, useEffect, useMemo, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { openUrl, openPath } from "@tauri-apps/plugin-opener";
import {
  Activity, Database, FolderOpen, Globe, HardDrive, LayoutDashboard, Layers, Loader2, Play, Plus, RefreshCw,
  ScrollText, Settings as Cog, Square, Terminal, Download, Check, ExternalLink, Search, Sparkles,
} from "lucide-react";
import { api, errText, type Installed, type Package, type Project, type Settings, type Status } from "./api";

type Page = "dashboard" | "projects" | "versions" | "databases" | "logs" | "settings";
type Toast = { id: number; text: string; kind: "ok" | "err" };

const KIND_LABEL: Record<string, string> = { bedrock: "Bedrock", laravel: "Laravel", wordpress: "WordPress", php: "PHP" };

export default function App() {
  const [page, setPage] = useState<Page>("dashboard");
  const [status, setStatus] = useState<Status | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [projects, setProjects] = useState<Project[]>([]);
  const [busy, setBusy] = useState<string | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);

  const toast = useCallback((text: string, kind: Toast["kind"] = "ok") => {
    const id = Date.now() + Math.random();
    setToasts((t) => [...t, { id, text, kind }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), kind === "err" ? 9000 : 3500);
  }, []);

  const refresh = useCallback(async () => {
    const [st, se, pr] = await Promise.all([api.status(), api.settings(), api.projects()]);
    setStatus(st); setSettings(se); setProjects(pr);
  }, []);

  const run = useCallback(async (key: string, fn: () => Promise<unknown>, ok?: string) => {
    setBusy(key);
    try { await fn(); if (ok) toast(ok); } catch (e) { toast(errText(e), "err"); }
    finally { setBusy(null); refresh(); }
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

  const startAll = () => run("all", async () => { await api.start("mysql"); await api.start("apache"); }, "Servicios iniciados");
  const stopAll = () => run("all", async () => { await api.stop("apache"); await api.stop("mysql"); }, "Servicios detenidos");
  const running = !!status?.apache || !!status?.mysql;

  const nav: { id: Page; label: string; icon: React.ReactNode }[] = [
    { id: "dashboard", label: "Inicio", icon: <LayoutDashboard size={18} /> },
    { id: "projects", label: "Proyectos", icon: <Globe size={18} /> },
    { id: "versions", label: "Versiones", icon: <Layers size={18} /> },
    { id: "databases", label: "Bases de datos", icon: <Database size={18} /> },
    { id: "logs", label: "Registros", icon: <ScrollText size={18} /> },
    { id: "settings", label: "Configuración", icon: <Cog size={18} /> },
  ];

  return (
    <div className="shell">
      <aside className="sidebar">
        <div className="brand"><div className="logo"><Sparkles size={18} /></div><span>AppLocal</span></div>
        <nav>
          {nav.map((n) => (
            <button key={n.id} className={page === n.id ? "nav active" : "nav"} onClick={() => setPage(n.id)}>
              {n.icon}<span>{n.label}</span>
              {n.id === "projects" && <em>{projects.length}</em>}
            </button>
          ))}
        </nav>
        <div className="side-foot">
          <button className={running ? "btn danger wide" : "btn primary wide"} disabled={busy === "all"} onClick={running ? stopAll : startAll}>
            {busy === "all" ? <Loader2 className="spin" size={16} /> : running ? <Square size={16} /> : <Play size={16} />}
            {running ? "Detener todo" : "Iniciar todo"}
          </button>
        </div>
      </aside>

      <main className="content">
        {page === "dashboard" && status && settings && (
          <Dashboard status={status} settings={settings} projects={projects} busy={busy} run={run} go={setPage} />
        )}
        {page === "projects" && settings && <Projects projects={projects} settings={settings} status={status} run={run} busy={busy} toast={toast} />}
        {page === "versions" && status && <Versions status={status} run={run} toast={toast} />}
        {page === "databases" && status && <Databases status={status} run={run} />}
        {page === "logs" && <Logs />}
        {page === "settings" && settings && <SettingsPage settings={settings} run={run} />}
      </main>

      <div className="toasts">
        {toasts.map((t) => <div key={t.id} className={`toast ${t.kind}`}>{t.text}</div>)}
      </div>
    </div>
  );
}

type Run = (key: string, fn: () => Promise<unknown>, ok?: string) => Promise<void>;

function Header({ title, sub, children }: { title: string; sub?: string; children?: React.ReactNode }) {
  return (
    <header className="page-head">
      <div><h1>{title}</h1>{sub && <p>{sub}</p>}</div>
      <div className="actions">{children}</div>
    </header>
  );
}

function ServiceCard({ name, label, version, on, busy, run, icon, extra }: {
  name: string; label: string; version: string | null; on: boolean; busy: string | null; run: Run; icon: React.ReactNode; extra?: React.ReactNode;
}) {
  return (
    <div className={`card service ${on ? "on" : ""}`}>
      <div className="service-top">
        <div className="service-icon">{icon}</div>
        <span className={`pill ${on ? "green" : "gray"}`}><i />{on ? "En ejecución" : "Detenido"}</span>
      </div>
      <h3>{label}</h3>
      <p className="muted">{version ?? "No instalado"}</p>
      <div className="row">
        <button className={on ? "btn ghost" : "btn primary"} disabled={busy === name || !version}
          onClick={() => run(name, () => (on ? api.stop(name) : api.start(name)), on ? `${label} detenido` : `${label} iniciado`)}>
          {busy === name ? <Loader2 className="spin" size={15} /> : on ? <Square size={15} /> : <Play size={15} />}
          {on ? "Detener" : "Iniciar"}
        </button>
        {extra}
      </div>
    </div>
  );
}

function Dashboard({ status, settings, projects, busy, run, go }: {
  status: Status; settings: Settings; projects: Project[]; busy: string | null; run: Run; go: (p: Page) => void;
}) {
  const missing = !status.apache_version || !status.php || !status.mysql_version;
  return (
    <>
      <Header title="Hola 👋" sub={`Tus proyectos en ${settings.www_dir} se publican como carpeta.${settings.tld}`}>
        <button className="btn ghost" onClick={() => api.terminal()}><Terminal size={16} />Terminal</button>
        <button className="btn ghost" onClick={() => openPath(settings.www_dir)}><FolderOpen size={16} />Carpeta www</button>
      </Header>
      {missing && (
        <div className="banner">
          <Download size={18} />
          <div><b>Faltan componentes.</b> Descarga Apache, PHP y MySQL (y phpMyAdmin) para empezar.</div>
          <button className="btn primary" onClick={() => go("versions")}>Ir a Versiones</button>
        </div>
      )}
      <div className="grid3">
        <ServiceCard name="apache" label="Apache" version={status.apache_version} on={status.apache} busy={busy} run={run} icon={<Globe size={20} />}
          extra={status.apache && <button className="btn ghost" onClick={() => openUrl(`http://localhost:${settings.http_port}`)}><ExternalLink size={15} /></button>} />
        <ServiceCard name="mysql" label="MySQL" version={status.mysql_version} on={status.mysql} busy={busy} run={run} icon={<Database size={20} />}
          extra={status.phpmyadmin && status.apache && (
            <button className="btn ghost" onClick={() => openUrl(`http://localhost:${settings.http_port}/phpmyadmin`)}>phpMyAdmin</button>)} />
        <div className="card service on-accent">
          <div className="service-top"><div className="service-icon"><Activity size={20} /></div></div>
          <h3>PHP</h3>
          <p className="muted">{status.php ?? "No instalado"}</p>
          <div className="row"><button className="btn ghost" onClick={() => go("versions")}>Cambiar versión</button></div>
        </div>
      </div>
      <div className="section-head"><h2>Proyectos recientes</h2><button className="link" onClick={() => go("projects")}>Ver todos</button></div>
      <div className="project-grid">
        {projects.slice(0, 6).map((p) => <ProjectCard key={p.path} p={p} status={status} run={run} busy={busy} />)}
        {projects.length === 0 && <Empty text={`Crea una carpeta en ${settings.www_dir} o usa "Nuevo proyecto".`} />}
      </div>
    </>
  );
}

function Empty({ text }: { text: string }) {
  return <div className="empty"><HardDrive size={28} /><p>{text}</p></div>;
}

function ProjectCard({ p, status, run, busy }: { p: Project; status: Status | null; run: Run; busy: string | null }) {
  const docrootRel = p.docroot.length > p.path.length ? p.docroot.slice(p.path.length).replace(/\\/g, "/") : "/";
  return (
    <div className="card project">
      <div className="project-top">
        <div className={`avatar k-${p.kind}`}>{p.name.slice(0, 1).toUpperCase()}</div>
        <div className="grow">
          <h3>{p.name}</h3>
          <button className="link url" onClick={() => openUrl(p.url)}>{p.host}<ExternalLink size={12} /></button>
        </div>
        <span className={`tag k-${p.kind}`}>{KIND_LABEL[p.kind]}</span>
      </div>
      <p className="muted small">Sirve desde <code>{docrootRel}</code></p>
      <div className="row">
        <button className="btn ghost sm" disabled={!status?.apache} onClick={() => openUrl(p.url)}><Globe size={14} />Abrir</button>
        <button className="btn ghost sm" onClick={() => openPath(p.path)}><FolderOpen size={14} /></button>
        <button className="btn ghost sm" onClick={() => api.terminal(p.path)}><Terminal size={14} /></button>
        <button className="btn ghost sm" disabled={!status?.mysql || busy === `db-${p.name}`}
          onClick={() => run(`db-${p.name}`, async () => api.createDatabase(p.name), `Base de datos creada para ${p.name}`)}>
          <Database size={14} />Crear BD
        </button>
      </div>
    </div>
  );
}

function Projects({ projects, settings, status, run, busy, toast }: {
  projects: Project[]; settings: Settings; status: Status | null; run: Run; busy: string | null; toast: (t: string, k?: "ok" | "err") => void;
}) {
  const [q, setQ] = useState("");
  const [showNew, setShowNew] = useState(false);
  const list = projects.filter((p) => (p.name + p.host + p.kind).toLowerCase().includes(q.toLowerCase()));
  return (
    <>
      <Header title="Proyectos" sub={`Cada carpeta de ${settings.www_dir} es un sitio. Bedrock sirve /web y Laravel /public automáticamente.`}>
        <button className="btn ghost" disabled={busy === "sync"} onClick={() => run("sync", api.sync, "Sitios sincronizados")}>
          <RefreshCw size={16} className={busy === "sync" ? "spin" : ""} />Recargar
        </button>
        <button className="btn primary" onClick={() => setShowNew(true)}><Plus size={16} />Nuevo proyecto</button>
      </Header>
      <div className="search"><Search size={16} /><input placeholder="Buscar proyecto…" value={q} onChange={(e) => setQ(e.target.value)} /></div>
      <div className="project-grid">
        {list.map((p) => <ProjectCard key={p.path} p={p} status={status} run={run} busy={busy} />)}
        {list.length === 0 && <Empty text="No hay proyectos que coincidan." />}
      </div>
      {showNew && <NewProject status={status} onClose={() => setShowNew(false)} run={run} toast={toast} tld={settings.tld} />}
    </>
  );
}

function NewProject({ onClose, run, status, tld }: { onClose: () => void; run: Run; status: Status | null; toast: (t: string, k?: "ok" | "err") => void; tld: string }) {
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
        <label>Nombre<input autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder="mi-proyecto" /></label>
        {slug && <p className="muted small">Se publicará en <b>http://{slug}.{tld}</b></p>}
        <div className="tpl-grid">
          {templates.map((t) => (
            <button key={t.id} className={tpl === t.id ? "tpl active" : "tpl"} onClick={() => setTpl(t.id)}>
              <b>{t.label}</b><span>{t.desc}</span>
            </button>
          ))}
        </div>
        {needsComposer && !status?.composer && <p className="warn small">Necesitas instalar Composer en Versiones.</p>}
        {tpl !== "blank" && <p className="muted small">Si MySQL está encendido, se crea también la base de datos <code>{slug.replace(/-/g, "_")}</code>.</p>}
        <div className="row end">
          <button className="btn ghost" onClick={onClose}>Cancelar</button>
          <button className="btn primary" disabled={!slug || (needsComposer && !status?.composer)}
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
      <Header title="Versiones" sub="Descarga varias versiones y cambia entre ellas con un clic. Todo se guarda en tu carpeta de AppLocal." />
      {sections.map((s) => (
        <section key={s.kind} className="card block">
          <div className="section-head"><div><h2>{s.title}</h2><p className="muted small">{s.desc}</p></div></div>
          <div className="versions">
            {installed[s.kind].map((v) => (
              <div key={v} className={`version ${active[s.kind] === v ? "current" : ""}`}>
                <span>{v}</span>
                {active[s.kind] === v ? <span className="pill green"><Check size={12} />Activa</span> :
                  <button className="btn ghost sm" onClick={() => run(`use-${v}`, () => api.setVersion(s.kind, v), `${s.title} → ${v}`)}>Usar</button>}
              </div>
            ))}
            {installed[s.kind].length === 0 && <p className="muted small">Ninguna instalada todavía.</p>}
          </div>
          <div className="downloads">
            {available === null ? <p className="muted small"><Loader2 size={14} className="spin" /> Consultando versiones…</p> :
              available.filter((p) => p.kind === s.kind && !installed[s.kind].includes(p.folder)).map((p) => (
                <DownloadChip key={p.url} p={p} prog={progress[p.folder]} onClick={() => install(p)} />
              ))}
          </div>
        </section>
      ))}
      <section className="card block">
        <div className="section-head"><div><h2>Herramientas</h2><p className="muted small">phpMyAdmin y Composer</p></div></div>
        <div className="downloads">
          {(available ?? []).filter((p) => p.kind === "phpmyadmin" || p.kind === "composer").map((p) => {
            const has = p.kind === "phpmyadmin" ? status.phpmyadmin : status.composer;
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
  const label = p.kind === "phpmyadmin" ? "phpMyAdmin" : p.kind === "composer" ? "Composer" : p.version;
  return (
    <button className="dl" disabled={!!working} onClick={onClick}>
      {working ? <Loader2 size={14} className="spin" /> : done ? <RefreshCw size={14} /> : <Download size={14} />}
      <span>{label}</span>
      {working && <small>{prog!.stage === "extract" ? "extrayendo…" : pct !== null ? `${pct}%` : `${(prog!.received / 1e6).toFixed(1)} MB`}</small>}
      {!working && done && <small>actualizar</small>}
      {!working && !done && p.size && <small>{p.size}</small>}
      {working && pct !== null && <i className="bar" style={{ width: `${pct}%` }} />}
    </button>
  );
}

function Databases({ status, run }: { status: Status; run: Run }) {
  const [dbs, setDbs] = useState<string[]>([]);
  const [name, setName] = useState("");
  const load = useCallback(() => { if (status.mysql) api.databases().then(setDbs).catch(() => setDbs([])); }, [status.mysql]);
  useEffect(load, [load]);
  return (
    <>
      <Header title="Bases de datos" sub="Usuario root sin contraseña en 127.0.0.1 (solo desarrollo local).">
        {status.phpmyadmin && <button className="btn primary" disabled={!status.apache} onClick={() => api.settings().then((s) => openUrl(`http://localhost:${s.http_port}/phpmyadmin`))}>Abrir phpMyAdmin</button>}
      </Header>
      {!status.mysql ? <Empty text="Inicia MySQL para ver tus bases de datos." /> : (
        <>
          <div className="row create-db">
            <input placeholder="nombre_base_datos" value={name} onChange={(e) => setName(e.target.value)} />
            <button className="btn primary" disabled={!name} onClick={() => run("newdb", async () => { await api.createDatabase(name); setName(""); load(); }, "Base de datos creada")}>
              <Plus size={16} />Crear
            </button>
          </div>
          <div className="db-list">{dbs.map((d) => <div key={d} className="card db"><Database size={16} />{d}</div>)}</div>
        </>
      )}
    </>
  );
}

function Logs() {
  const [name, setName] = useState("apache");
  const [text, setText] = useState("");
  useEffect(() => {
    const load = () => api.log(name).then(setText).catch(() => setText(""));
    load();
    const t = setInterval(load, 3000);
    return () => clearInterval(t);
  }, [name]);
  return (
    <>
      <Header title="Registros">
        <div className="tabs">
          {[["apache", "Apache errores"], ["access", "Apache accesos"], ["mysql", "MySQL"]].map(([k, l]) => (
            <button key={k} className={name === k ? "tab active" : "tab"} onClick={() => setName(k)}>{l}</button>
          ))}
        </div>
      </Header>
      <pre className="log">{text || "Sin registros todavía."}</pre>
    </>
  );
}

function SettingsPage({ settings, run }: { settings: Settings; run: Run }) {
  const [s, setS] = useState(settings);
  const pick = async () => {
    const dir = await openDialog({ directory: true, defaultPath: s.www_dir });
    if (typeof dir === "string") setS({ ...s, www_dir: dir });
  };
  return (
    <>
      <Header title="Configuración" sub="Los cambios de dominio o puerto regeneran los sitios automáticamente." />
      <div className="card block form">
        <label>Carpeta de proyectos
          <div className="row"><input value={s.www_dir} onChange={(e) => setS({ ...s, www_dir: e.target.value })} />
            <button className="btn ghost" onClick={pick}><FolderOpen size={16} /></button></div>
        </label>
        <label>Dominio local
          <div className="row tld"><span>carpeta.</span><input value={s.tld} onChange={(e) => setS({ ...s, tld: e.target.value })} /></div>
          <small className="muted">Ej: <b>test</b> → mi-proyecto.test. Evita <b>.dev</b> y <b>.app</b>: los navegadores fuerzan HTTPS en ellos.</small>
        </label>
        <div className="grid2">
          <label>Puerto HTTP<input type="number" value={s.http_port} onChange={(e) => setS({ ...s, http_port: Number(e.target.value) })} /></label>
          <label>Puerto MySQL<input type="number" value={s.mysql_port} onChange={(e) => setS({ ...s, mysql_port: Number(e.target.value) })} /></label>
        </div>
        <label className="check"><input type="checkbox" checked={s.auto_sync} onChange={(e) => setS({ ...s, auto_sync: e.target.checked })} />
          Crear los sitios automáticamente cuando aparece una carpeta nueva</label>
        <label className="check"><input type="checkbox" checked={s.manage_hosts} onChange={(e) => setS({ ...s, manage_hosts: e.target.checked })} />
          Gestionar el archivo hosts de Windows (pide permiso de administrador al agregar sitios)</label>
        <div className="row end">
          <button className="btn primary" onClick={() => run("settings", async () => { await api.saveSettings(s); await api.sync(); }, "Configuración guardada")}>Guardar</button>
        </div>
      </div>
    </>
  );
}
