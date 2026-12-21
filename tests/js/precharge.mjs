// Préchargement au toucher (frontend/js/precharge.js et frontend/js/app.js) :
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/precharge.mjs
// 1. sans navigateur : quels liens sont préchargeables ;
// 2. dans Chromium, avec le vrai htmx et le vrai app.js : un lien ordinaire est demandé dès le toucher et la
//    navigation réutilise cette réponse (une seule requête côté serveur) ; un lien qui agit (déconnexion,
//    suppression, /auth/*, /validation/, téléchargement, lien externe, hx-post, hx-boost="false"…), le mode
//    économie de données et une deuxième demande pendant la première ne déclenchent rien.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import http from "node:http";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { urlPrechargeable } from "../../frontend/js/precharge.js";

// --- 1. La décision, sans navigateur
const base = "https://app.exemple.test/notes";
const oui = (href) => urlPrechargeable(href, base);
assert.equal(oui("/notes/7"), "https://app.exemple.test/notes/7");
assert.equal(oui("/notes?vue=2#haut"), "https://app.exemple.test/notes?vue=2");
assert.equal(oui("/mon-ecole?page=2&q=a"), "https://app.exemple.test/mon-ecole?page=2&q=a");
for (const non of [
  "/logout", "/auth/google", "/auth/microsoft/callback", "/validation/", "/validation/abc", "/login",
  "/notes/9/delete", "/settings/spaces/3/delete", "/settings/instance/comptes/4/supprimer", "/settings/donnees/supprimer",
  "/files/3/download", "/files/3/raw", "/notes/4/download.md", "/notes/4/download.pdf",
  "/settings/donnees/export.zip", "/journal/export.pdf?du=1", "/memoire/vault.zip", "/notes/new",
  "/settings/google-calendar/connect", "/s/jeton", "/rejoindre/x", "/oauth/authorize",
  "https://example.org/notes/7", "mailto:a@b.c", "javascript:alert(1)", "/notes", "/notes#haut", "#main",
]) {
  assert.equal(oui(non), null, non);
}

// --- 2. Dans Chromium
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

// Les liens qui agissent, et les liens que htmx ne boost pas : aucune requête.
let p = await ouvrir();
for (const id of ["logout", "auth", "validation", "delete", "download", "zip", "new", "externe", "sansboost", "post", "dl", "blank", "ici"]) {
  await toucher(p, id);
  await pause(p);
  assert.deepEqual(vus, [], `${id} ne doit rien précharger`);
}

// Un lien ordinaire : une requête dès le toucher, avec les en-têtes de htmx.
await toucher(p, "ok");
await pause(p);
assert.equal(vus.length, 1, "une demande au toucher");
assert.deepEqual(vus[0], { url: "/notes/7?depuis=%2Fe%2Fecole%2Fnotes", boosted: "true", espace: "ecole", current: `${origin}/notes` });
// Pas plus d'une requête en vol : le deuxième lien, touché pendant la première demande, attend.
await toucher(p, "ok2");
await pause(p);
assert.equal(vus.length, 1, "une seule requête en vol");
// Le relâché : htmx navigue avec la réponse déjà reçue, sans nouvelle requête.
await p.evaluate(() => document.getElementById("ok").click());
await p.waitForFunction(() => document.getElementById("titre")?.textContent === "Page 7");
assert.equal(vus.length, 1, "la navigation réutilise la réponse préchargée");
assert.equal(new URL(p.url()).pathname, "/notes/7", "l'historique pointe sur la page");
await p.close();

// Navigation annulée (htmx:abort) pendant l'attente de la réponse préchargée : la page ne change pas.
p = await ouvrir();
await toucher(p, "ok");
await p.evaluate(() => document.getElementById("ok").click());
await p.evaluate(() => window.htmx.trigger(document.getElementById("ok"), "htmx:abort"));
await p.waitForTimeout(700);
assert.equal(await p.$eval("#titre", (e) => e.textContent), "Notes", "une navigation annulée ne s'affiche pas");
await p.close();

// Sans toucher préalable (clavier, lien suivi sans pointerdown) : navigation ordinaire.
p = await ouvrir();
await p.evaluate(() => document.getElementById("ok2").dispatchEvent(new MouseEvent("click", { bubbles: true, cancelable: true })));
await p.waitForFunction(() => document.getElementById("titre")?.textContent === "Page 8");
assert.equal(vus.length, 1);
await p.close();

// Le geste devient un défilement (pointercancel) : la demande est abandonnée, la navigation reste normale.
p = await ouvrir();
await toucher(p, "ok");
await p.dispatchEvent("#ok", "pointercancel", { isPrimary: true });
await p.evaluate(() => document.getElementById("ok").click());
await p.waitForFunction(() => document.getElementById("titre")?.textContent === "Page 7");
assert.ok(vus.length >= 1);
await p.close();

// Démo statique (demo.js chargé avant app.js) : rien n'est préchargé.
p = await ouvrir(null, "/demo");
await toucher(p, "ok");
await pause(p);
assert.deepEqual(vus, [], "démo : aucune demande");
await p.close();

// Économie de données : rien n'est préchargé.
p = await ouvrir(() => Object.defineProperty(navigator, "connection", { value: { saveData: true } }));
await toucher(p, "ok");
await pause(p);
assert.deepEqual(vus, [], "saveData : aucune demande");
await p.close();

await browser.close();
server.close();
assert.deepEqual(erreurs, [], "aucune erreur JS");
console.log("tests/js/precharge.mjs : ok");
