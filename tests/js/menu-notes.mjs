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
</ul>
<div id="pm-actions-note" class="pop-menu" popover>
  <button id="move" type="button" popovertarget="picker" data-picker data-note-move="/destinations?next=%2Fnotes&amp;note=">Ranger</button>
  <form method="post" data-act="pin"><input type="hidden" name="next" value="/notes"><button id="pin" type="submit">Épingler</button></form>
  <form method="post" data-act="pin" data-on hidden><input type="hidden" name="next" value="/notes"><button id="unpin" type="submit">Désépingler</button></form>
  <form method="post" data-act="delete"><input type="hidden" name="next" value="/notes"><button id="del" type="submit">Supprimer</button></form>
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
assert.deepEqual(await essai(41, "del"), ["POST /notes/41/delete espace=ecole"]);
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
assert.deepEqual(erreurs, []);
await browser.close();
server.close();
console.log("menu-notes.mjs : ok");
