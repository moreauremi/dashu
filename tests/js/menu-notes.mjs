// Menu « … » commun des notes de Fichiers (frontend/js/app.js) : dans un vrai navigateur, avec le vrai htmx et le
// vrai app.js, Épingler / Désépingler / Supprimer / Ranger visent la note de la ligne ouverte. Un test d'intégration
// ne le voit pas : il ne lit que le HTML, jamais l'action que htmx envoie.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/menu-notes.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import http from "node:http";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const { chromium } = await import(
  process.env.PLAYWRIGHT_CORE ? pathToFileURL(join(process.env.PLAYWRIGHT_CORE, "index.mjs")).href : "playwright-core"
);
const statique = (f) => readFileSync(new URL(`../../static/js/${f}`, import.meta.url), "utf8");
// Le balisage de templates/files/list.html : #app boosté, deux lignes (la 2e épinglée), un menu, la fenêtre « Ranger ».
const page = `<!doctype html><html><body>
<div id="app" hx-boost="true" hx-headers='{"X-CSRF-Token":"t","X-Espace":"ecole"}'>
<ul>
<li class="note-item"><a class="note-row" href="/notes/41">Une</a><div class="note-actions"><button id="m41" class="icon-btn" type="button" popovertarget="pm-actions-note" data-note="41">…</button></div></li>
<li class="note-item" data-pin><a class="note-row" href="/notes/42">Deux</a><div class="note-actions"><button id="m42" class="icon-btn" type="button" popovertarget="pm-actions-note" data-note="42">…</button></div></li>
<li class="note-item" data-ferme><button id="m43" type="button" popovertarget="pm-actions-note" data-note="43">…</button></li>
<li class="note-item" data-seule="oui" data-groupe><button id="m44" type="button" popovertarget="pm-actions-note" data-note="44">…</button></li>
</ul>
<div id="pm-actions-note" class="pop-menu" popover>
  <form method="post" data-act="copier" hidden><button id="copier" type="submit">Copier</button></form>
  <button id="move" type="button" popovertarget="picker" data-picker data-note-move="/destinations?next=%2Fnotes&amp;note=">Ranger</button>
  <form method="post" data-act="pin"><input type="hidden" name="next" value="/notes"><button id="pin" type="submit">Épingler</button></form>
  <form method="post" data-act="pin" data-on hidden><input type="hidden" name="next" value="/notes"><button id="unpin" type="submit">Désépingler</button></form>
  <div id="reglage" data-verrou hidden>
    <form method="post" data-act="lecture-seule" data-seule="non"><input type="hidden" name="seule" value="non"><button id="ouvrir" type="submit">Les autres peuvent la modifier</button></form>
    <form method="post" data-act="lecture-seule" data-seule="oui"><input type="hidden" name="seule" value="oui"><button id="fermer" type="submit">Lecture seule pour les autres</button></form>
  </div>
  <div class="pop-sep" role="separator"></div>
  <form method="post" data-act="delete" data-question="Pour tout le groupe ?" hx-confirm="Pour tout le groupe ?"><input type="hidden" name="next" value="/notes"><button id="del" type="submit">Supprimer</button></form>
</div>
<div id="picker" popover><div id="picker-body"></div></div>
</div>
<script src="/htmx.js"></script><script src="/app.js"></script></body></html>`;

let vus = [];
const server = http.createServer((req, res) => {
  if (req.url === "/htmx.js") return res.writeHead(200, { "content-type": "text/javascript; charset=utf-8" }).end(statique("htmx.js"));
  if (req.url === "/app.js") return res.writeHead(200, { "content-type": "text/javascript; charset=utf-8" }).end(statique("app.js"));
  if (req.method === "POST" || req.url.startsWith("/destinations")) {
    vus.push(`${req.method} ${req.url} espace=${req.headers["x-espace"] ?? "-"}`);
    return res.writeHead(200, { "content-type": "text/html; charset=utf-8" }).end("<p>ok</p>");
  }
  res.writeHead(200, { "content-type": "text/html; charset=utf-8" }).end(page);
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const url = `http://127.0.0.1:${server.address().port}/notes`;
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM || "/usr/bin/chromium-headless-shell",
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
});
const p = await browser.newPage();
const erreurs = [];
p.on("pageerror", (e) => erreurs.push(String(e)));
async function essai(ligne, choix) {
  vus = [];
  await p.goto(url);
  await p.click(`#m${ligne}`);
  await p.click(`#${choix}`);
  await p.waitForTimeout(400);
  return vus;
}
assert.deepEqual(await essai(41, "pin"), ["POST /notes/41/pin espace=ecole"]);
// Supprimer : sans question, sauf pour une note de groupe ; refusée, rien ne part.
const questions = [];
p.on("dialog", (d) => {
  questions.push(d.message());
  d.dismiss();
});
assert.deepEqual(await essai(41, "del"), ["POST /notes/41/delete espace=ecole"]);
assert.deepEqual(questions, []);
assert.deepEqual(await essai(44, "del"), []);
assert.deepEqual(questions, ["Pour tout le groupe ?"]);
// La note 42 est épinglée : seul « Désépingler » est visible, et il vise la note 42.
vus = [];
await p.goto(url);
await p.click("#m42");
assert.equal(await p.isVisible("#pin"), false);
assert.equal(await p.isVisible("#unpin"), true);
await p.click("#unpin");
await p.waitForTimeout(400);
assert.deepEqual(vus, ["POST /notes/42/pin espace=ecole"]);
// « Ranger » charge la fenêtre de la bonne note, avec l'espace actif (X-Espace).
assert.deepEqual(await essai(42, "move"), ["GET /destinations?next=%2Fnotes&note=42 espace=ecole"]);
// En lecture seule pour ce compte : la copie, et rien qui serait refusé.
const visibles = () => p.$$eval("#pm-actions-note button", (tous) => tous.filter((b) => b.checkVisibility()).map((b) => b.id));
assert.deepEqual(await essai(43, "copier"), ["POST /notes/43/copier espace=ecole"]);
await p.goto(url);
await p.click("#m43");
assert.deepEqual(await visibles(), ["copier"]);
// À lui de choisir : le choix en cours est marqué, et le réglage vise la bonne note.
await p.goto(url);
await p.click("#m44");
assert.deepEqual(await visibles(), ["move", "pin", "ouvrir", "fermer", "del"]);
assert.deepEqual(await p.$$eval("#reglage [aria-current]", (b) => b.map((x) => x.id)), ["fermer"]);
assert.deepEqual(await essai(44, "ouvrir"), ["POST /notes/44/lecture-seule espace=ecole"]);
// Une note d'un espace privé, après elles : ni copie ni réglage.
await p.goto(url);
await p.click("#m43");
await p.keyboard.press("Escape");
await p.click("#m41");
assert.deepEqual(await visibles(), ["move", "pin", "del"]);
assert.deepEqual(erreurs, []);
await browser.close();
server.close();
console.log("menu-notes.mjs : ok");
