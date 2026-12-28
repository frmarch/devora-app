import { useCallback, useRef, useState } from "react";
import { check, type Update } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { api, errText } from "./api";

export type UpdateState =
  | { phase: "idle" }
  | { phase: "checking" }
  | { phase: "uptodate" }
  | { phase: "available"; version: string }
  | { phase: "downloading"; version: string; pct: number | null }
  | { phase: "installing"; version: string }
  | { phase: "error"; message: string };

/** Update check + install with the Tauri updater. Silent checks never surface errors. */
export function useUpdater() {
  const [state, setState] = useState<UpdateState>({ phase: "idle" });
  const found = useRef<Update | null>(null);
  const busy = useRef(false);

  const search = useCallback(async (manual: boolean) => {
    if (busy.current) return;
    busy.current = true;
    if (manual) setState({ phase: "checking" });
    try {
      const u = await check();
      found.current = u;
      if (u) setState({ phase: "available", version: u.version });
      else if (manual) setState({ phase: "uptodate" });
    } catch (e) {
      if (manual) setState({ phase: "error", message: errText(e) });
    } finally { busy.current = false; }
  }, []);

  const install = useCallback(async () => {
    const u = found.current;
    if (!u || busy.current) return;
    busy.current = true;
    const version = u.version;
    try {
      let total = 0, got = 0;
      setState({ phase: "downloading", version, pct: null });
      await u.download((ev) => {
        if (ev.event === "Started") total = ev.data.contentLength ?? 0;
        else if (ev.event === "Progress") {
          got += ev.data.chunkLength;
          setState({ phase: "downloading", version, pct: total ? Math.min(100, Math.round((got / total) * 100)) : null });
        }
      });
      setState({ phase: "installing", version });
      // The installer ends the process without the normal exit handler, so stop services first.
      for (const s of ["mailpit", "apache", "mysql"]) { try { await api.stop(s); } catch { /* already stopped */ } }
      await u.install();
      await relaunch();
    } catch (e) {
      setState({ phase: "error", message: errText(e) });
    } finally { busy.current = false; }
  }, []);

  return { state, search, install };
}
