// L'éditeur de notes (static/js/editor.js) ouvre une note qui contient un tableau : dans Chromium, avec le vrai bundle.
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/editeur-tableau.mjs
// Le tableau s'affiche dès l'ouverture, les touches de cellule marchent (Tab, Entrée, ajout de ligne au bout), la barre
// du tableau est là, et le Markdown réécrit dans le <textarea> caché est celui qu'on attend. Aucune erreur JS.
// Si l'éditeur est un jour découpé (extensions chargées à la demande), ce test garde la promesse : une note avec un
// tableau est juste dès l'ouverture.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import http from "node:http";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const { chromium } = await import(
  process.env.PLAYWRIGHT_CORE ? pathToFileURL(join(process.env.PLAYWRIGHT_CORE, "index.mjs")).href : "playwright-core"
);
const dossier = new URL("../../static/js/", import.meta.url);
const types = { js: "text/javascript; charset=utf-8" };
const markdown = "# Réseau\n\nAvant : &Omega; &hearts; &notit; &lt;b&gt;.\n\n| VLAN | Nom |\n| --- | --- |\n| 10 | ADMIN |\n| 20 | COMPTA |\n\nAprès.\n";
// Le balisage de templates/notes/edit.html, sans la WebSocket (repli : enregistrement par le formulaire).
const page = `<!doctype html><html lang="fr"><body>
<div class="editor-page"><div data-note-scroll>
<form id="note-form" data-save-url="/notes/1" data-csrf="t">
<input name="title" value="Réseau"><input type="hidden" name="revision" value="1">
<textarea name="body_md" hidden>${markdown.replaceAll("&", "&amp;")}</textarea></form>
<div id="editor" data-icons="/icons.svg" data-spellcheck="off"><article class="prose note-body"><p>rendu du serveur</p></article></div>
</div></div><script src="/js/editor.js"${readdirSync(dossier).some((f) => /^editor-.*\.js$/.test(f)) ? ' type="module"' : ""}></script></body></html>`;

const server = http.createServer((req, res) => {
  const f = req.url.startsWith("/js/") ? req.url.slice(4).split("?")[0] : null;
  if (f && /^[\w.-]+\.js$/.test(f)) return res.writeHead(200, { "content-type": types.js }).end(readFileSync(new URL(f, dossier)));
  res.writeHead(200, { "content-type": req.url === "/icons.svg" ? "image/svg+xml" : "text/html; charset=utf-8" }).end(page);
});
await new Promise((r) => server.listen(0, "127.0.0.1", r));
const browser = await chromium.launch({
  executablePath: process.env.CHROMIUM || "/usr/bin/chromium-headless-shell",
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
});
const p = await browser.newPage({ viewport: { width: 390, height: 844 } });
const erreurs = [];
p.on("pageerror", (e) => erreurs.push(String(e)));
await p.goto(`http://127.0.0.1:${server.address().port}/notes/1`);

// Dès l'ouverture : l'éditeur remplace le rendu du serveur, avec le tableau.
await p.waitForSelector("#editor .ProseMirror table");
const cellules = await p.$$eval("#editor .ProseMirror table tr", (rows) => rows.map((r) => [...r.children].map((c) => `${c.tagName}:${c.textContent}`)));
assert.deepEqual(cellules, [["TH:VLAN", "TH:Nom"], ["TD:10", "TD:ADMIN"], ["TD:20", "TD:COMPTA"]]);
assert.equal(await p.$eval("#editor", (e) => e.textContent.includes("rendu du serveur")), false);
// Une entité donne son signe (frontend/stub-entities.js) ; un nom inconnu et une balise écrite restent du texte.
assert.equal(await p.$eval("#editor .ProseMirror p", (e) => e.innerHTML), "Avant : Ω ♥ &amp;notit; &lt;b&gt;.");

// Le curseur dans la dernière cellule : Tab ajoute une ligne et s'y place ; on écrit.
await p.click("#editor td:last-child >> nth=1");
await p.keyboard.press("End");
// Chaque geste attend l'état de l'éditeur qu'il suppose (la sélection de ProseMirror, pas seulement le DOM) : sur un
// runner lent, le Tab partait avant que le curseur soit au bout de COMPTA et « 30 » s'écrivait dans la cellule.
const curseur = (texte, ligne) => p.waitForFunction(
  ([t, l]) => {
    const { $from, empty } = document.getElementById("editor").pmView.state.selection;
    return empty && $from.parent.textContent === t && $from.parentOffset === t.length && $from.index(-2) === l;
  },
  [texte, ligne],
);
await curseur("COMPTA", 2);
await p.keyboard.press("Tab");
await p.waitForFunction(() => document.querySelectorAll("#editor .ProseMirror table tr").length === 4);
await curseur("", 3);
await p.keyboard.type("30");
await curseur("30", 3);
await p.keyboard.press("Tab");
await curseur("", 3);
await p.keyboard.type("RH");
// La barre du tableau est montrée (le curseur est dans une cellule).
await p.waitForSelector(".ed-table-bar:not([hidden])", { state: "attached" });
const sortie = await p.$eval("textarea[name=body_md]", (t) => t.value);
assert.ok(
  sortie.includes("| 20 | COMPTA |\n| 30 | RH |"),
  `le Markdown garde le tableau et la ligne ajoutée :\n${sortie}`,
);
assert.ok(sortie.startsWith("# Réseau\n\nAvant : Ω ♥ \\&notit; \\<b>.\n\n| VLAN | Nom |"), sortie);
assert.ok(sortie.trimEnd().endsWith("Après."), sortie);

// « Ajouter un total » : la somme s'écrit, suit la frappe, et Tab au bout de la dernière ligne en ajoute une au-dessus.
const md = () => p.$eval("textarea[name=body_md]", (t) => t.value);
await p.click(".ed-table-bar [aria-label='Ajouter un total']");
await p.waitForSelector(".ed-table-bar [aria-label='Retirer le total']");
assert.match(await md(), /\| 30 \| RH \|\n\| Σ Total \| {2}\|\n\nAprès/, "aucun nombre dans la colonne : cellule vide");
await curseur("RH", 3);
for (let i = 0; i < 2; i++) await p.keyboard.press("Backspace");
await p.keyboard.type("1200,5");
assert.match(await md(), /\| 30 \| 1200,5 \|\n\| Σ Total \| 1\u00a0200,5 \|/);
await p.keyboard.press("Tab");
await curseur("", 4);
await p.keyboard.type("40");
await p.keyboard.press("Tab");
await p.keyboard.type("0,25");
assert.match(await md(), /\| 40 \| 0,25 \|\n\| Σ Total \| 1\u00a0200,75 \|/);
await p.click(".ed-table-bar [aria-label='Retirer le total']");
await p.waitForSelector(".ed-table-bar [aria-label='Ajouter un total']");
assert.match(await md(), /\| 40 \| 0,25 \|\n\nAprès/);
assert.deepEqual(erreurs, [], "aucune erreur JS");
await browser.close();
server.close();
console.log("tests/js/editeur-tableau.mjs : ok");
