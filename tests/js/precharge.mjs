// Pas de préchargement au toucher (retiré le 21 déc. 2026 : pages très lentes sur l'iPhone, voir STATUS.md) :
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/precharge.mjs
// Dans Chromium, avec le vrai htmx et le vrai app.js : toucher un lien (pointerdown) ne demande rien ; la
// navigation (clic) fait une seule requête, avec les en-têtes de htmx.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import http from "node:http";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const { chromium } = await import(
  process.env.PLAYWRIGHT_CORE ? pathToFileURL(join(process.env.PLAYWRIGHT_CORE, "index.mjs")).href : "playwright-core"
);
const statique = (f) => readFileSync(new URL(`../../static/js/${f}`, import.meta.url), "utf8");
const liens = `
<a id="ok" href="/notes/7">Sept</a>
<a id="ok2" href="/notes/8">Huit</a>
<a id="logout" href="/logout">Déconnexion</a>
<a id="auth" href="/auth/google">Google</a>
<a id="validation" href="/validation/">Validation</a>
<a id="delete" href="/notes/9/delete">Supprimer</a>
<a id="download" href="/files/3/download">Télécharger</a>
<a id="zip" href="/settings/donnees/export.zip">Export</a>
<a id="new" href="/notes/new">Nouvelle</a>
<a id="externe" href="https://example.org/x">Externe</a>
<a id="sansboost" href="/notes/10" hx-boost="false">Sans boost</a>
<a id="post" href="/notes/11" hx-post="/notes/11/pin">Épingler</a>
<a id="dl" href="/notes/12" download>Fichier</a>
<a id="blank" href="/notes/13" target="_blank">Onglet</a>
<a id="ici" href="/notes">Ici</a>`;
const page = (titre, demo = false) => `<!doctype html><html><body>
<div id="app" hx-boost="true" hx-swap="innerHTML" hx-headers='{"X-CSRF-Token":"t","X-Espace":"ecole"}'>
<h1 id="titre">${titre}</h1>${liens}</div>
${demo ? '<script src="/static/js/demo.0123456789.js"></script>' : ""}<script src="/htmx.js"></script><script src="/app.js"></script></body></html>`;

let vus = [];
const server = http.createServer((req, res) => {
  if (req.url.startsWith("/static/js/demo.")) return res.writeHead(200, { "content-type": "text/javascript" }).end("");
  const f = { "/htmx.js": "htmx.js", "/app.js": "app.js" }[req.url];
  if (f) return res.writeHead(200, { "content-type": "text/javascript; charset=utf-8" }).end(statique(f));
  // /sw.js : le service worker de app.js s'enregistre quand il veut, ce n'est pas une page.
  if (req.url !== "/sw.js") vus.push({ url: req.url, boosted: req.headers["hx-boosted"], espace: req.headers["x-espace"], current: req.headers["hx-current-url"] });
  const m = req.url.split("?")[0].match(/^\/notes\/(\d+)$/);
  // 400 ms : la première demande est encore en vol quand on touche le deuxième lien.
  setTimeout(() => res.writeHead(200, { "content-type": "text/html; charset=utf-8" }).end(page(m ? `Page ${m[1]}` : "Notes", req.url.startsWith("/demo"))), m ? 400 : 0);
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const origin = `http://127.0.0.1:${server.address().port}`;
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM || "/usr/bin/chromium-headless-shell",
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
});
const erreurs = [];
async function ouvrir(init, chemin = "/notes") {
  const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true });
  if (init) await ctx.addInitScript(init);
  const p = await ctx.newPage();
  p.on("pageerror", (e) => erreurs.push(String(e)));
  vus = [];
  await p.goto(`${origin}${chemin}`);
  await p.waitForFunction(() => window.htmx);
  vus = [];
  return p;
}
const toucher = (p, id) => p.dispatchEvent(`#${id}`, "pointerdown", { button: 0, isPrimary: true, pointerType: "touch" });
const pause = (p) => p.waitForTimeout(250);

// Toucher un lien ordinaire : aucune requête avant le clic.
let p = await ouvrir();
await toucher(p, "ok");
await pause(p);
assert.deepEqual(vus, [], "le toucher ne demande rien");

// Le clic : une seule requête, la navigation ordinaire de htmx.
await p.evaluate(() => document.getElementById("ok").click());
await p.waitForFunction(() => document.getElementById("titre")?.textContent === "Page 7");
assert.equal(vus.length, 1, "une seule requête");
assert.deepEqual(vus[0], { url: "/notes/7?depuis=%2Fe%2Fecole%2Fnotes", boosted: "true", espace: "ecole", current: `${origin}/notes` });
assert.equal(new URL(p.url()).pathname, "/notes/7", "l'historique pointe sur la page");
await p.close();

await browser.close();
server.close();
assert.deepEqual(erreurs, [], "aucune erreur JS");
console.log("tests/js/precharge.mjs : ok");
