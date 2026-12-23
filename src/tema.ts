export type Tema = "oscuro" | "claro" | "sistema";
const KEY = "devora-tema";

export function leerTema(): Tema {
  const v = localStorage.getItem(KEY);
  return v === "oscuro" || v === "claro" ? v : "sistema";
}

/** Applies and persists the theme (the kit reads data-tema on <html>; "sistema" follows prefers-color-scheme live in CSS). */
export function guardarTema(t: Tema) {
  localStorage.setItem(KEY, t);
  document.documentElement.dataset.tema = t;
}
