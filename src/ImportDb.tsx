import { useEffect, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { ask, open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { api, errText, siteUrl, type Project, type Settings } from "./api";

type Toast = (text: string, kind?: "ok" | "err") => void;
export interface DbProgress { op: "import" | "export"; db: string; read: number; total: number }

const EXTS = ["sql", "gz", "zip"];
const NEW = "__new__";
const dbSafe = (n: string) => n.replace(/[^A-Za-z0-9_]/g, "_");
const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;
const hasExt = (p: string) => EXTS.includes((p.split(".").pop() ?? "").toLowerCase());

/** Latest progress event of each running import/export, by operation. */
export function useDbProgress() {
  const [p, setP] = useState<Record<string, DbProgress>>({});
  useEffect(() => {
    const un = listen<DbProgress>("db-progress", (e) => setP((c) => ({ ...c, [e.payload.op + e.payload.db]: e.payload })));
    return () => { un.then((f) => f()); };
  }, []);
  return p;
}

export async function exportDb(db: string, toast: Toast, busy: (v: string | null) => void) {
  const dest = await saveDialog({ defaultPath: `${db}.sql.gz`, filters: [{ name: "Respaldo SQL comprimido", extensions: ["gz"] }] });
  if (!dest) return;
  busy(db);
  try { await api.exportDatabase(db, dest); toast(`Respaldo de ${db} guardado en ${dest}`); }
  catch (e) { toast(errText(e), "err"); }
  finally { busy(null); }
}

/** Drop zone + "Importar…" button; opens the import form for the chosen file. */
export function ImportZone({ dbs, projects, settings, toast, onDone }: {
  dbs: string[]; projects: Project[]; settings: Settings; toast: Toast; onDone: () => void;
}) {
  const [file, setFile] = useState<string | null>(null);
  const [over, setOver] = useState(false);

  const choose = (path: string) => {
    if (!hasExt(path)) { toast("Formato no compatible: usa .sql, .sql.gz o .zip.", "err"); return; }
    setFile(path);
  };
  useEffect(() => {
    const un = getCurrentWebview().onDragDropEvent((e) => {
      const t = e.payload.type;
      if (t === "enter" || t === "over") setOver(true);
      else if (t === "leave") setOver(false);
      else if (t === "drop") { setOver(false); const f = e.payload.paths[0]; if (f) choose(f); }
    });
    return () => { un.then((f) => f()); };
  }, []);

  const browse = async () => {
    const f = await openDialog({ multiple: false, filters: [{ name: "Respaldo de base de datos", extensions: EXTS }] });
    if (typeof f === "string") choose(f);
  };

  return (
    <>
      <div className={`drop-zone ${over ? "over" : ""}`}>
        <span>Arrastra aquí un respaldo <b>.sql</b>, <b>.sql.gz</b> o <b>.zip</b> para importarlo</span>
        <button className="dv-boton dv-boton--secundario" onClick={browse}>Importar…</button>
      </div>
      {file && <ImportForm file={file} dbs={dbs} projects={projects} settings={settings} toast={toast}
        onClose={() => setFile(null)} onDone={() => { setFile(null); onDone(); }} />}
    </>
  );
}

function ImportForm({ file, dbs, projects, settings, toast, onClose, onDone }: {
  file: string; dbs: string[]; projects: Project[]; settings: Settings; toast: Toast; onClose: () => void; onDone: () => void;
}) {
  const guess = dbSafe(baseName(file).replace(/\.(sql\.gz|sql|gz|zip)$/i, ""));
  const [target, setTarget] = useState(dbs.includes(guess) ? guess : NEW);
  const [newName, setNewName] = useState(dbs.includes(guess) ? "" : guess);
  const [empty, setEmpty] = useState(false);
  const [replace, setReplace] = useState(false);
  const [from, setFrom] = useState("");
  const [to, setTo] = useState("");
  const [running, setRunning] = useState(false);
  const [prog, setProg] = useState<{ read: number; total: number } | null>(null);

  const db = target === NEW ? dbSafe(newName.trim()) : target;
  const isNew = target === NEW;
  // WP-CLI needs the project's WordPress files: only a WordPress/Bedrock project named like the database qualifies.
  const project = projects.find((p) => (p.kind === "wordpress" || p.kind === "bedrock") && dbSafe(p.name) === db);
  useEffect(() => { if (project) setTo(siteUrl(project, settings)); }, [project?.name]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    const un = listen<{ op: string; read: number; total: number }>("db-progress", (e) => { if (e.payload.op === "import") setProg(e.payload); });
    return () => { un.then((f) => f()); };
  }, []);

  const doReplace = replace && !!project;
  const valid = !!db && (!doReplace || (!!from.trim() && !!to.trim()));

  const submit = async () => {
    if (empty && !isNew) {
      const ok = await ask(`Se borrarán todas las tablas de «${db}» antes de importar. Esta acción no se puede deshacer.`,
        { title: "Vaciar la base de datos", kind: "warning", okLabel: "Vaciar e importar", cancelLabel: "Cancelar" });
      if (!ok) return;
    }
    setRunning(true); setProg({ read: 0, total: 0 });
    try {
      const r = await api.importDatabase({ file, db, empty: empty && !isNew, project: doReplace ? project!.name : null, from: doReplace ? from : null, to: doReplace ? to : null });
      toast(`Base «${r.db}» importada`);
      if (r.replacements !== null) toast(`URLs reemplazadas: ${r.replacements} cambios`);
      if (r.replace_error) toast(`La base se importó, pero no se pudo reemplazar la URL: ${r.replace_error}`, "err");
      onDone();
    } catch (e) { toast(errText(e), "err"); setRunning(false); setProg(null); }
  };

  const pct = prog && prog.total ? Math.min(100, Math.round((prog.read / prog.total) * 100)) : null;
  return (
    <div className="modal-bg" onClick={running ? undefined : onClose}>
      <div className="modal" onClick={(e) => e.stopPropagation()}>
        <h2>Importar base de datos</h2>
        <p className="muted small">Archivo: <code>{baseName(file)}</code></p>
        <label className="dv-campo">Base de datos de destino
          <select className="dv-entrada" disabled={running} value={target} onChange={(e) => setTarget(e.target.value)}>
            {dbs.map((d) => <option key={d} value={d}>{d}</option>)}
            <option value={NEW}>Nueva base de datos…</option>
          </select>
        </label>
        {isNew && <label className="dv-campo">Nombre de la nueva base
          <input className="dv-entrada" disabled={running} value={newName} onChange={(e) => setNewName(e.target.value)} placeholder="nombre_base_datos" />
        </label>}
        {isNew && <p className="muted small">Se crea con utf8mb4.</p>}
        {!isNew && <label className="check"><input type="checkbox" disabled={running} checked={empty} onChange={(e) => setEmpty(e.target.checked)} />Vaciar la base antes de importar</label>}

        <label className="check"><input type="checkbox" disabled={running || !project} checked={replace && !!project} onChange={(e) => setReplace(e.target.checked)} />Reemplazar URL (WordPress)</label>
        {!project && <p className="muted small">El reemplazo de URL usa WP-CLI y necesita los archivos de WordPress: crea un proyecto WordPress o Bedrock llamado «{db || "…"}» en tu carpeta de proyectos para activarlo.</p>}
        {doReplace && <>
          <div className="row">
            <label className="dv-campo grow">URL original<input className="dv-entrada" disabled={running} value={from} onChange={(e) => setFrom(e.target.value)} placeholder="https://www.vimac.cl" /></label>
            <label className="dv-campo grow">URL nueva<input className="dv-entrada" disabled={running} value={to} onChange={(e) => setTo(e.target.value)} placeholder="https://vimac.test" /></label>
          </div>
          <p className="muted small">También se reemplazan las variantes con y sin <code>www</code>, y con <code>http</code>. La primera vez se descarga WP-CLI.</p>
        </>}

        {running && <div>
          <div className="progress"><i style={{ width: `${pct ?? 0}%` }} /></div>
          <p className="muted small">{pct === null || (prog && prog.read === 0) ? "Preparando…" : pct >= 100 ? "Finalizando…" : `Importando… ${pct}%`}</p>
        </div>}
        <div className="row end">
          <button className="dv-boton dv-boton--secundario" disabled={running} onClick={onClose}>Cancelar</button>
          <button className="dv-boton" disabled={!valid || running} onClick={submit}>Importar</button>
        </div>
      </div>
    </div>
  );
}
