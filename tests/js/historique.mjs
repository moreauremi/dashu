// Historique d'une note (SPEC, src/notes/historique.rs) : l'assistant remplace le texte, la personne le retrouve et le
// remet, au clavier sur ordinateur puis au doigt sur téléphone. Le vrai dashu, un vrai navigateur, une page à la fois.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/historique.mjs <binaire dashu> [port]
//   HTML=1 : écrit aussi le HTML des pages, pour les captures.
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";
import { sql } from "./graines.mjs";

const [bin, port = "3997"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
const pages = {};
const erreurs = [];
let etape = "départ";
const garder = async (nom, p) => (pages[nom] = await p.evaluate(() => `<!doctype html>${document.documentElement.outerHTML}`));
const ouvrir = async (largeur, chemin) => {
  const tel = largeur < 600;
  const ctx = await s.nav.newContext({ viewport: { width: largeur, height: 844 }, isMobile: tel, hasTouch: tel, storageState: s.etat });
  const p = await ctx.newPage();
  p.on("pageerror", (e) => erreurs.push(`${chemin} ${e}`));
  await p.goto(`${s.base}${chemin}`);
  return p;
};
const texte = (p) => p.innerText(".ProseMirror");
try {
  const body_md = "## À retenir\n\n- Un VLAN **isole** les machines.\n- [x] Relire le TP\n\n| Port | Rôle |\n| --- | --- |\n| 1 | Trunk |\n\nMon texte à moi.";
  const note = (await s.api("POST", "/notes", { title: "Cours de réseau", body_md, space: "ecole" })).id;
  sql(s.dir, `UPDATE notes SET created_at = created_at - 7200, updated_at = updated_at - 7200 WHERE id = ${note};`);

  etape = "ordinateur, au clavier : la note est vide d'historique, on écrit";
  const a = await ouvrir(1440, `/e/ecole/notes/${note}`);
  await a.waitForSelector(".ProseMirror");
  await a.click(".ProseMirror p >> nth=-1");
  await a.keyboard.press("End");
  await a.keyboard.type(" Et la suite.");
  await a.waitForFunction(() => document.querySelector("#save-status").dataset.state === "saved" && /Enregistré à/.test(document.querySelector("#save-status").textContent), null, { timeout: 15000 });
  await garder("note", a);
  await a.focus('.editor-actions a[href$="/historique"]');
  await Promise.all([a.waitForURL(/\/historique$/), a.keyboard.press("Enter")]);
  await a.waitForSelector(".trash-row");
  assert.deepEqual(await a.locator(".trash-row > .muted").allInnerTexts(), ["Avant ta modification"], "l'enregistrement en direct garde le texte d'avant");

  etape = "l'assistant remplace tout, deux fois";
  await s.api("PATCH", `/notes/${note}`, { body_md: "Résumé." });
  await s.api("PATCH", `/notes/${note}`, { body_md: "Résumé, plus court." });
  await a.reload();
  assert.deepEqual(await a.locator(".trash-row > .muted").allInnerTexts(), ["Avant une modification de Hermès", "Avant une modification de Hermès", "Avant ta modification"]);
  await garder("liste", a);

  etape = "ordinateur : la version, puis la remise, au clavier";
  await a.focus(".trash-row:nth-child(2) .btn");
  await Promise.all([a.waitForURL(/\/historique\/\d+$/), a.keyboard.press("Enter")]);
  await a.waitForSelector(".note-version");
  assert.match(await a.innerText(".note-version"), /Mon texte à moi\. Et la suite\./);
  assert.equal(await a.locator(".ProseMirror, [contenteditable=true]").count(), 0, "lecture seule");
  await garder("version", a);
  await a.focus("form[action*='/historique/'] button");
  await Promise.all([a.waitForURL((u) => u.pathname.endsWith(`/notes/${note}`)), a.keyboard.press("Enter")]);
  await a.waitForSelector(".ProseMirror");
  assert.match(await texte(a), /Mon texte à moi\. Et la suite\./, "le texte est revenu dans l'éditeur");
  assert.equal((await s.api("GET", `/notes/${note}`)).body_md, `${body_md} Et la suite.`, "le même Markdown");
  await a.context().close();

  etape = "téléphone : le menu « … », la liste, la version remplacée par la remise";
  const t = await ouvrir(390, `/e/ecole/notes/${note}`);
  await t.click('[data-sheet-open="sheet-note"]');
  await Promise.all([t.waitForURL(/\/historique$/), t.click('#sheet-note a:has-text("Historique")')]);
  await t.waitForSelector(".trash-row");
  assert.equal(await t.locator(".trash-row").count(), 4);
  assert.equal(await t.innerText(".trash-row:nth-child(1) > .muted"), "Avant le retour à une autre version");
  assert.equal(await t.evaluate(() => document.documentElement.scrollWidth), 390, "rien ne dépasse");
  assert.ok((await t.locator(".trash-row .btn >> nth=0").boundingBox()).height >= 44, "cible de 44 px");
  await Promise.all([t.waitForURL(/\/historique\/\d+$/), t.click(".trash-row:nth-child(1) .btn")]);
  await t.waitForSelector(".note-version");
  assert.match(await t.innerText(".note-version"), /Résumé, plus court\./, "rien n'est perdu");
  assert.equal(await t.evaluate(() => document.documentElement.scrollWidth), 390, "rien ne dépasse");
  await Promise.all([t.waitForURL((u) => u.pathname.endsWith(`/notes/${note}`)), t.click("button:has-text('Remettre cette version')")]);
  assert.equal((await s.api("GET", `/notes/${note}`)).body_md, "Résumé, plus court.");
  await t.context().close();

  etape = "la note reste ouverte dans un second onglet pendant la remise";
  const autre = (await s.api("POST", "/notes", { title: "À deux onglets", body_md: "Le bon texte.", space: "ecole" })).id;
  await s.api("PATCH", `/notes/${autre}`, { body_md: "Remplacé par erreur." });
  const o = await ouvrir(1440, `/e/ecole/notes/${autre}`);
  await o.waitForSelector(".ProseMirror");
  await o.waitForFunction(() => document.querySelector("#save-status")?.dataset.state === "saved", null, { timeout: 15000 });
  const r = await o.context().newPage();
  await r.goto(`${s.base}/notes/${autre}/historique`);
  assert.match(await r.getAttribute(".trash-row:nth-child(1) .btn", "aria-label"), /^Voir la version 1 sur 1, /);
  await r.click(".trash-row:nth-child(1) .btn");
  await r.waitForSelector(".note-version");
  await Promise.all([r.waitForURL((u) => u.pathname.endsWith(`/notes/${autre}`)), r.click("button:has-text('Remettre cette version')")]);
  await o.waitForFunction(() => document.querySelector(".ProseMirror").innerText.trim() === "Le bon texte.", null, { timeout: 5000 });
  await o.click(".ProseMirror p");
  await o.keyboard.press("End");
  await o.keyboard.type(" Et la suite.");
  for (let i = 0; i < 40 && !(await s.api("GET", `/notes/${autre}`)).body_md.includes("suite."); i += 1) await o.waitForTimeout(250);
  assert.equal((await s.api("GET", `/notes/${autre}`)).body_md, "Le bon texte. Et la suite.", "l'onglet ouvert continue sur la version remise");
  assert.equal(await o.evaluate(() => document.querySelector("#save-status").dataset.state), "saved", "aucun mot à recopier");
  assert.deepEqual(erreurs, []);
  console.log("historique.mjs : ok");
} catch (e) {
  console.log(`ÉCHEC à « ${etape} »`, erreurs);
  process.exitCode = 1;
  console.log(e);
} finally {
  await s.arreter();
}
if (process.env.HTML) for (const [nom, html] of Object.entries(pages)) console.log(`=== PAGE ${nom}\n${html}`);
if (process.env.HTML) console.log("=== PAGE fin");
