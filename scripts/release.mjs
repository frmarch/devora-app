// Sube la versión en package.json, tauri.conf.json, Cargo.toml y Cargo.lock.
// No ejecuta git: solo imprime los comandos a correr.
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

const version = process.argv[2];
if (!/^\d+\.\d+\.\d+$/.test(version ?? "")) {
  console.error("Uso: npm run release -- <x.y.z>   (ejemplo: npm run release -- 0.3.0)");
  process.exit(1);
}

const path = (p) => fileURLToPath(new URL(p, import.meta.url));
const edit = (file, fn) => {
  const f = path(file);
  const src = readFileSync(f, "utf8");
  const out = fn(src);
  if (out === src && !src.includes(version)) throw new Error(`No se pudo actualizar ${file}`);
  writeFileSync(f, out);
  console.log(`✔ ${file}`);
};

const json = (src) => src.replace(/("version":\s*")[^"]+(")/, `$1${version}$2`);
edit("../package.json", json);
edit("../src-tauri/tauri.conf.json", json);
edit("../src-tauri/Cargo.toml", (s) => s.replace(/(\[package\][^]*?\nversion\s*=\s*")[^"]+(")/, `$1${version}$2`));
edit("../src-tauri/Cargo.lock", (s) => s.replace(/(\[\[package\]\]\r?\nname = "devora"\r?\nversion = ")[^"]+(")/, `$1${version}$2`));
edit("../package-lock.json", (s) => {
  const j = JSON.parse(s);
  j.version = version;
  if (j.packages?.[""]) j.packages[""].version = version;
  return JSON.stringify(j, null, 2) + (s.endsWith("\n") ? "\n" : "");
});

console.log(`
Versión ${version} lista. Ahora ejecuta:

  git add -A
  git commit -m "Devora v${version}"
  git tag v${version}
  git push --follow-tags
`);
