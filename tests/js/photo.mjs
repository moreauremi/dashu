// Les photos d'une note (frontend/editor/images.js, plugins.js, pont.js), dans Chromium avec le vrai bundle, sans dashu :
// la page de l'app avec un faux pont, puis celle du site avec un faux envoi. À deux en direct : tests/js/editeur-app.mjs.
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/photo.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import http from "node:http";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const { chromium } = await import(
  process.env.PLAYWRIGHT_CORE ? pathToFileURL(join(process.env.PLAYWRIGHT_CORE, "index.mjs")).href : "playwright-core"
);
const statique = new URL("../../static/", import.meta.url);
const TYPES = { js: "text/javascript", css: "text/css", svg: "image/svg+xml" };
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
const demandes = [];
let md = "";
let app = true;
const echappe = (t) => t.replace(/&/g, "&amp;").replace(/</g, "&lt;");
const page = () => `<!doctype html><html lang="fr"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<link rel="stylesheet" href="/css/app.css">${app ? '<link rel="stylesheet" href="/css/appli-note.css">' : ""}</head><body${app ? ' class="appli-note"' : ""}>
<main class="editor-page"><div class="note-sheet"><form id="note-form" class="note-form">${app ? '<textarea class="note-title" rows="1" name="title">Photos</textarea>' : '<input class="note-title" type="text" name="title" value="Photos">'}
<textarea name="body_md" hidden>${echappe(md)}</textarea><input type="hidden" name="revision" value="1"></form>
<div id="editor" class="editor"${app ? " data-pont" : ""} data-icons="/icons.svg"></div></div></main><script src="/js/editor.js"></script></body></html>`;
const serveur = http.createServer(async (q, r) => {
  const fichier = /^\/files\/(\d+)\/raw$/.exec(q.url);
  if (fichier) {
    demandes.push(q.url);
    if (fichier[1] === "404") return r.writeHead(404).end();
    await pause(400); // le temps de voir la place réservée
    return r.writeHead(200, { "content-type": TYPES.svg }).end('<svg xmlns="http://www.w3.org/2000/svg" width="800" height="600"><rect width="800" height="600" fill="teal"/></svg>');
  }
  const type = TYPES[q.url.split("?")[0].split(".").pop()];
  if (type) return r.writeHead(200, { "content-type": type }).end(readFileSync(new URL(`.${q.url.split("?")[0]}`, statique)));
  r.writeHead(200, { "content-type": "text/html; charset=utf-8" }).end(page());
});
await new Promise((r) => serveur.listen(0, "127.0.0.1", r));
const nav = await chromium.launch({ executablePath: process.env.CHROMIUM || "/usr/bin/chromium-headless-shell", args: ["--no-sandbox", "--disable-dev-shm-usage"] });
const erreurs = [];

async function ouvrir(texte, { mobile = true } = {}) {
  md = texte;
  app = mobile;
  const ctx = await nav.newContext(mobile ? { viewport: { width: 390, height: 700 }, hasTouch: true, isMobile: true } : { viewport: { width: 1200, height: 800 } });
  await ctx.addInitScript(() => {
    window.__recu = [];
    window.webkit = { messageHandlers: { survol: { postMessage: (m) => window.__recu.push(structuredClone(m)) } } };
  });
  const p = await ctx.newPage();
  p.on("pageerror", (e) => erreurs.push(String(e)));
  await p.goto(`http://127.0.0.1:${serveur.address().port}/`);
  await p.waitForSelector(".ProseMirror");
  return {
    p,
    dire: (nom, ...args) => p.evaluate(([n, a]) => window.survolEditeur[n](...a), [nom, args]),
    recu: (type) => p.evaluate((t) => window.__recu.splice(0).filter((m) => m.type === t), type),
    md: () => p.$eval("textarea[name=body_md]", (t) => t.value.trim()),
    boite: (s) => p.locator(s).boundingBox(),
    curseur: (n) => p.evaluate((pos) => {
      document.querySelector("#editor").dispatchEvent(new PointerEvent("pointerdown"));
      const v = document.querySelector("#editor").pmView;
      v.focus();
      v.dispatch(v.state.tr.setSelection(v.state.selection.constructor.near(v.state.doc.resolve(pos))));
    }, n),
    fermer: () => ctx.close(),
  };
}

try {
  // ---- Une app plus ancienne : rien ne change
  let t = await ouvrir("Un ![vue](/files/9/raw#800x600)");
  assert.equal(await t.dire("photo", "a", "x.jpg"), false);
  await t.p.waitForSelector(".ed-image:not(.en-attente)");
  await t.p.tap(".ed-image");
  assert.deepEqual(await t.recu("image"), []);
  await t.fermer();

  // ---- L'app envoie, la page montre : repère, échec, « Réessayer », image à sa place
  t = await ouvrir("Un\n\nDeux");
  assert.equal(await t.dire("photosNatives"), true);
  assert.equal(await t.dire("photosNatives"), true);
  await t.dire("ecrire");
  // Personne n'a touché le texte (page rechargée) : à la fin.
  await t.dire("photo", "a", "IMG.jpg");
  assert.match(await t.p.locator(".ProseMirror p").last().textContent(), /^DeuxEnvoi de IMG\.jpg…$/);
  assert.equal(await t.md(), "Un\n\nDeux", "le repère n'est pas dans la note");
  await t.dire("photoEchouee", "a");
  assert.equal(await t.p.locator(".ed-uploading").count(), 1);
  assert.ok((await t.boite(".ed-uploading button >> nth=0")).height >= 44);
  await t.p.getByRole("button", { name: "Réessayer" }).tap();
  assert.deepEqual(await t.recu("photo"), [{ type: "photo", action: "reessayer", cle: "a" }]);
  assert.match(await t.p.locator(".ed-uploading").textContent(), /^Envoi de/);
  for (const [cle, fichier] of [["inconnue", 5], ["a", 0], ["a", "5"], ["a", 1.5], ["a", null]]) assert.equal(await t.dire("photoEnvoyee", cle, fichier, 1, 1), false);
  assert.equal(await t.dire("photoEnvoyee", "a", 5, 800, 600), true);
  assert.equal(await t.md(), "Un\n\nDeux![Photo](/files/5/raw#800x600)");
  // La place est réservée avant que l'image arrive, et ne bouge plus.
  const avant = await t.boite(".ed-image img");
  assert.ok(Math.abs(avant.width / avant.height - 4 / 3) < 0.02 && avant.x >= 16 && avant.x + avant.width <= 374.5, JSON.stringify(avant));
  await t.p.waitForSelector(".ed-image:not(.en-attente)");
  assert.deepEqual(await t.boite(".ed-image img"), avant);
  assert.deepEqual(demandes.splice(0).at(-1), "/files/5/raw", "la taille ne part pas au serveur");
  // Au curseur, une fois le texte touché ; et jamais deux fois le même fichier.
  await t.curseur(3);
  await t.dire("photo", "b", "B.jpg");
  await t.dire("photoEnvoyee", "b", 6);
  assert.match(await t.md(), /^Un!\[Photo\]\(\/files\/6\/raw\)\n\nDeux/);
  await t.dire("photo", "c", "C.jpg");
  assert.equal(await t.dire("photoEnvoyee", "c", 6, 800, 600), true);
  assert.equal((await t.md()).match(/files\/6/g).length, 1);
  assert.equal(await t.p.locator(".ed-uploading").count(), 0);
  // « Retirer », puis un paragraphe supprimé pendant l'envoi : l'image arrive à la fin.
  await t.dire("photo", "d", "D.jpg");
  await t.dire("photoEchouee", "d");
  await t.recu("photo");
  await t.p.getByRole("button", { name: "Retirer" }).tap();
  assert.deepEqual(await t.recu("photo"), [{ type: "photo", action: "retirer", cle: "d" }]);
  assert.equal(await t.p.locator(".ed-uploading").count(), 0);
  await t.dire("photo", "e", "E.jpg");
  await t.p.evaluate(() => {
    const v = document.querySelector("#editor").pmView;
    v.dispatch(v.state.tr.delete(0, v.state.doc.firstChild.nodeSize));
  });
  await t.dire("photoEnvoyee", "e", 7);
  assert.match(await t.md(), /raw\)$/);
  assert.match(await t.md(), /files\/7\/raw\)$/);
  // Après « OK », la photo se pose encore.
  await t.dire("photo", "f", "F.jpg");
  await t.p.evaluate(() => void window.survolEditeur.terminer());
  assert.equal(await t.dire("photoEnvoyee", "f", 8), true);
  assert.match(await t.md(), /files\/8\/raw/);
  await t.fermer();

  // ---- Le menu « / » propose l'image, et l'app ouvre son sélecteur
  t = await ouvrir("Un");
  await t.dire("photosNatives");
  await t.dire("menusNatifs");
  await t.dire("ecrire");
  await t.curseur(3);
  await t.p.keyboard.type(" /ima");
  assert.deepEqual((await t.recu("menu")).at(-1).choix.map((c) => c.id), ["image"]);
  assert.equal(await t.dire("choisir", "image"), true);
  assert.deepEqual(await t.recu("photo"), [{ type: "photo", action: "choisir" }]);
  await t.fermer();

  // ---- Dans du code, l'image va dessous
  t = await ouvrir("```\nx = 1\n```");
  await t.dire("photosNatives");
  await t.dire("ecrire");
  await t.curseur(3);
  await t.dire("photo", "a", "A.jpg");
  await t.dire("photoEnvoyee", "a", 5);
  assert.equal(await t.md(), "```\nx = 1\n```\n\n![Photo](/files/5/raw)");
  await t.fermer();

  // ---- Lecture : toucher agrandit. Écriture : la barre, la légende, la suppression comme du texte
  t = await ouvrir('Un ![vue](/files/9/raw#800x600 "Salle \\"B\\"") fin');
  await t.dire("photosNatives");
  await t.p.waitForSelector(".ed-image:not(.en-attente)");
  await t.p.tap(".ed-image img");
  assert.deepEqual(await t.recu("image"), [{ type: "image", fichier: 9, legende: 'Salle "B"' }]);
  assert.equal(await t.p.locator(".ed-legende").textContent(), 'Salle "B"');
  await t.dire("ecrire");
  await pause(700); // deux touchers rapprochés en feraient un double
  await t.p.tap(".ed-image img");
  const barre = t.p.locator(".ed-image-bar:popover-open");
  await barre.waitFor();
  for (const b of await barre.locator("button:visible").all()) {
    const r = await b.boundingBox();
    assert.ok(r.height >= 44 && r.x >= 0 && r.x + r.width <= 390 && r.y >= 0 && r.y + r.height <= 700, JSON.stringify(r));
  }
  assert.deepEqual(await t.recu("image"), [], "en écriture, toucher ne l'agrandit pas");
  await barre.getByRole("button", { name: "Agrandir" }).tap();
  assert.equal((await t.recu("image"))[0].fichier, 9);
  await barre.getByRole("button", { name: "Légende" }).tap();
  await t.p.keyboard.press("ControlOrMeta+a");
  await t.p.keyboard.type('Tableau \\ "réseau"');
  await t.p.keyboard.press("Enter");
  const voulu = 'Un ![Tableau \\\\ "réseau"](/files/9/raw#800x600 "Tableau \\\\ \\"réseau\\"") fin';
  assert.equal(await t.md(), voulu);
  await barre.getByRole("button", { name: "Légende" }).tap();
  await t.p.keyboard.type("non");
  await t.p.keyboard.press("Escape");
  assert.equal(await t.md(), voulu, "Échap ne garde rien");
  // Toucher ailleurs garde la légende ; vidée, elle s'en va.
  await barre.getByRole("button", { name: "Légende" }).tap();
  await t.p.keyboard.press("ControlOrMeta+a");
  await t.p.keyboard.press("Backspace");
  await t.p.keyboard.press("Enter");
  assert.equal(await t.md(), "Un ![Image](/files/9/raw#800x600) fin");
  await barre.getByRole("button", { name: "Supprimer l'image" }).tap();
  assert.equal(await t.md(), "Un  fin");
  await t.p.keyboard.press("ControlOrMeta+z");
  assert.match(await t.md(), /files\/9/);
  await t.p.evaluate(() => {
    const v = document.querySelector("#editor").pmView;
    let apres = 0;
    v.state.doc.descendants((n, pos) => void (n.type.name === "image" && (apres = pos + 1)));
    window.getSelection().collapse(v.domAtPos(apres).node, v.domAtPos(apres).offset);
  });
  await pause(100);
  await t.p.keyboard.press("Backspace");
  assert.equal(await t.md(), "Un  fin", "Retour arrière après l'image");
  await t.fermer();

  // ---- Une taille truquée n'abîme pas la page ; une image à la corbeille le dit
  t = await ouvrir("![a](/files/1/raw#1x99999)\n\n![b](/files/2/raw#99999999x1)\n\n![c](/files/3/raw#800x8000)\n\n![d](/files/4/raw#0x0)\n\n![e](/files/404/raw#800x600)\n\n![f](https://ailleurs.invalid/x.png#800x600)");
  await t.p.waitForFunction(() => [...document.querySelectorAll(".ed-image")].slice(0, 4).every((n) => n.querySelector("img").naturalWidth === 800));
  await pause(100);
  assert.equal(await t.p.evaluate(() => document.documentElement.scrollWidth), 390);
  assert.ok((await t.p.$$eval(".ed-image img", (l) => l.slice(0, 4).map((i) => i.clientHeight))).every((h) => Math.abs(h - 268.5) < 1), "la vraie taille l'emporte");
  assert.deepEqual(await t.p.$$eval(".ed-image", (l) => l.map((n) => n.classList.contains("is-absente"))), [false, false, false, false, true, false]);
  await t.fermer();

  // ---- Le site : coller une image ; un échec se voit et se retente
  t = await ouvrir("Un", { mobile: false });
  await t.p.evaluate(() => {
    window.__essais = 0;
    window.dashuUpload = async () => {
      if (++window.__essais === 1) throw new Error("Ce groupe est plein.");
      return 12;
    };
  });
  await t.curseur(3);
  await t.p.evaluate(async () => {
    const toile = Object.assign(document.createElement("canvas"), { width: 40, height: 20 });
    const blob = await new Promise((r) => toile.toBlob(r, "image/png"));
    const data = new DataTransfer();
    data.items.add(new File([blob], "schema.png", { type: "image/png" }));
    document.querySelector(".ProseMirror").dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  });
  await t.p.getByText("Échec : schema.png. Ce groupe est plein.").waitFor(); // la raison du serveur
  await t.p.getByRole("button", { name: "Réessayer" }).click();
  await t.p.waitForSelector(".ed-image");
  assert.equal(await t.md(), "Un![schema.png](/files/12/raw#40x20)");
  assert.equal(await t.p.locator(".ed-uploading").count(), 0);
  await t.fermer();

  assert.deepEqual(erreurs, []);
  assert.ok(!demandes.some((d) => d.includes("#")));
  console.log("tests/js/photo.mjs : ok");
} catch (e) {
  console.error(e);
  process.exitCode = 1;
}
await nav.close();
serveur.close();
