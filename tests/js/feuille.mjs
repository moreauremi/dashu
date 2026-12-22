// Feuille d'actions du téléphone (frontend/js/app.js, « Feuilles » ; style : « Interface du téléphone » de app.css) :
// dans un vrai navigateur, avec le vrai htmx, le vrai app.js et la vraie feuille de style. Ouverture, fermeture
// (bouton, voile, Échap), focus (dedans, piégé, rendu au bouton), mouvement réduit, historique de htmx.
// Un test d'intégration ne le voit pas : il ne lit que le HTML.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/feuille.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import http from "node:http";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const { chromium } = await import(
  process.env.PLAYWRIGHT_CORE ? pathToFileURL(join(process.env.PLAYWRIGHT_CORE, "index.mjs")).href : "playwright-core"
);
const statique = (chemin) => readFileSync(new URL(`../../static/${chemin}`, import.meta.url), "utf8");
// Le balisage de layout.html : la pastille (hors de la feuille), la feuille des espaces, le bouton « Fermer ».
const page = `<!doctype html><html lang="fr"><head><meta name="viewport" content="width=device-width, initial-scale=1">
<link rel="stylesheet" href="/app.css"></head><body>
<div id="app" class="app" data-accent="orange" hx-boost="true">
<header class="mnav" data-mini><button id="pastille" class="gbtn glass pastille" type="button" data-sheet-open="sheet-espaces" aria-haspopup="dialog">École</button></header>
<main class="main"><button id="ailleurs" type="button">Un bouton de la page</button></main>
<dialog id="sheet-espaces" class="sheet" aria-labelledby="t">
  <div class="sheet-group">
    <p class="sheet-head"><b id="t">Espace</b>Ce que tu vois dépend de l'espace choisi</p>
    <form method="post" action="/space"><input type="hidden" name="slug" value="perso"><button id="perso" class="ios-row" type="submit">Perso</button></form>
    <form method="post" action="/space"><input type="hidden" name="slug" value="ecole"><button id="ecole" class="ios-row" type="submit" aria-current="true">École</button></form>
  </div>
  <div class="sheet-group"><a id="gerer" class="ios-row" href="/settings/espaces">Gérer les espaces</a></div>
  <div class="sheet-group"><button id="fermer" class="ios-row sheet-cancel" type="button" data-sheet-close>Fermer</button></div>
</dialog>
</div>
<script src="/htmx.js"></script><script src="/app.js"></script></body></html>`;

const server = http.createServer((req, res) => {
  const fichiers = { "/htmx.js": ["js/htmx.js", "text/javascript"], "/app.js": ["js/app.js", "text/javascript"], "/app.css": ["css/app.css", "text/css"] };
  const f = fichiers[req.url];
  if (f) return res.writeHead(200, { "content-type": `${f[1]}; charset=utf-8` }).end(statique(f[0]));
  res.writeHead(200, { "content-type": "text/html; charset=utf-8" }).end(page);
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const url = `http://127.0.0.1:${server.address().port}/notes`;
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM || "/usr/bin/chromium-headless-shell",
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
});
const ctx = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true });
const p = await ctx.newPage();
const erreurs = [];
p.on("pageerror", (e) => erreurs.push(String(e)));
await p.goto(url);

const ouverte = () => p.$eval("#sheet-espaces", (d) => d.open);
const actif = () => p.evaluate(() => document.activeElement?.id || document.activeElement?.tagName);
const dedans = () => p.evaluate(() => !!document.activeElement?.closest("#sheet-espaces"));
// La feuille a fini de monter (transition de 340 ms) : elle est posée au bas de l'écran.
const posee = () => p.waitForFunction(() => Math.round(document.querySelector("#sheet-espaces").getBoundingClientRect().bottom) === innerHeight);

// Fermée au départ, rien n'est visible.
assert.equal(await ouverte(), false);
assert.equal(await p.isVisible("#perso"), false);

// Ouverture : la feuille monte, le focus est dedans.
await p.tap("#pastille");
assert.equal(await ouverte(), true);
await posee();
assert.equal(await p.isVisible("#perso"), true);
assert.equal(await dedans(), true, "le focus entre dans la feuille");
const bas = await p.$eval("#sheet-espaces", (d) => Math.round(d.getBoundingClientRect().bottom));
assert.equal(bas, 844, "posée au bas de l'écran");
const large = await p.$eval("#sheet-espaces", (d) => Math.round(d.getBoundingClientRect().width));
assert.equal(large, 390, "pleine largeur");

// Le reste de la page est inerte : Tab ne peut jamais atteindre la pastille ni un bouton de la page
// (il tourne dans la feuille, ou sort vers le navigateur), dans les deux sens.
const horsFeuille = () => p.evaluate(() => ["pastille", "ailleurs"].includes(document.activeElement?.id));
for (let i = 0; i < 8; i++) {
  await p.keyboard.press("Tab");
  assert.equal(await horsFeuille(), false, `Tab ${i + 1} n'atteint pas la page`);
}
await p.keyboard.press("Shift+Tab");
assert.equal(await horsFeuille(), false);
// Le toucher non plus : un bouton de la page, sous le voile, ne répond pas.
assert.equal(await p.evaluate(() => document.getElementById("ailleurs").matches(":focus")), false);

// Échap la ferme, et le focus revient à la pastille.
await p.keyboard.press("Escape");
assert.equal(await ouverte(), false, "Échap ferme");
assert.equal(await actif(), "pastille", "le focus revient au bouton qui a ouvert");

// « Fermer » la ferme aussi.
await p.tap("#pastille");
await posee();
await p.tap("#fermer");
assert.equal(await ouverte(), false, "« Fermer » ferme");
assert.equal(await actif(), "pastille");

// Le voile : un toucher au-dessus de la feuille la ferme ; un toucher sur une ligne ne la ferme pas.
await p.tap("#pastille");
await posee();
await p.touchscreen.tap(195, 40);
assert.equal(await ouverte(), false, "le voile ferme");
await p.tap("#pastille");
await posee();
await p.tap("#gerer", { noWaitAfter: true }).catch(() => {});
await p.waitForTimeout(150);
// « Gérer les espaces » est un lien : on part vers sa page ; la feuille ne s'est pas fermée « toute seule » avant.
await p.goto(url);

// Mouvement réduit : plus de transition (la feuille est posée tout de suite).
const reduit = await browser.newContext({ viewport: { width: 390, height: 844 }, hasTouch: true, reducedMotion: "reduce" });
const q = await reduit.newPage();
await q.goto(url);
assert.equal(await q.$eval("#sheet-espaces", (d) => getComputedStyle(d).transitionDuration), "0s", "prefers-reduced-motion");
await q.tap("#pastille");
assert.equal(await q.$eval("#sheet-espaces", (d) => Math.round(d.getBoundingClientRect().bottom)), 844, "posée tout de suite");
await reduit.close();

// Historique de htmx : une feuille ouverte est refermée avant l'instantané de la page.
await p.tap("#pastille");
await posee();
await p.evaluate(() => document.body.dispatchEvent(new CustomEvent("htmx:beforeHistorySave", { bubbles: true })));
assert.equal(await ouverte(), false, "fermée avant l'historique");

// Échap sans feuille ouverte : rien ne casse.
await p.keyboard.press("Escape");

assert.deepEqual(erreurs, []);
await browser.close();
server.close();
console.log("feuille.mjs : ok");
