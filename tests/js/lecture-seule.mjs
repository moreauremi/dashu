// « Lecture seule » (SPEC, src/verrou.rs) : deux comptes, deux vrais navigateurs, le vrai dashu. L'autrice ferme la note
// pendant que l'autre membre l'a ouverte : sa page passe en lecture sans rien perdre ; puis elle la rouvre.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/lecture-seule.mjs <binaire dashu> [port]
//   HTML=1 : écrit aussi le HTML des pages, pour les captures.
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";
import { sql } from "./graines.mjs";

const [bin, port = "3996"] = process.argv.slice(2);
const AUTRE = "sacha@demo.invalid";
const MDP = "mot-de-passe-de-test-12";
const s = await demarrer({
  bin,
  port: Number(port),
  staticDir: new URL("../../static", import.meta.url).pathname,
  env: { ALLOWED_EMAILS: `camille@demo.invalid,${AUTRE}` },
  preparer: ({ cli }) => void cli(["set-password", AUTRE], `${MDP}\n`),
});
const pages = {};
const erreurs = [];
let etape = "départ";
const garder = async (nom, p) => (pages[nom] = await p.evaluate(() => `<!doctype html>${document.documentElement.outerHTML}`));
const taille = (l) => ({ viewport: { width: l, height: 844 }, isMobile: l < 600, hasTouch: l < 600 });
const ouvrir = async (ctx, chemin) => {
  const p = await ctx.newPage();
  p.on("pageerror", (e) => erreurs.push(`${chemin} ${e}`));
  await p.goto(`${s.base}${chemin}`);
  return p;
};
try {
  etape = "deux comptes, un espace partagé";
  const note = (await s.api("POST", "/notes", { title: "Consignes du stage", body_md: "Arriver à 9 h.\n\nPrévenir en cas d'absence.", space: "ecole", tags: ["stage"] })).id;
  await s.api("POST", "/notes", { title: "Courses communes", body_md: "Du pain.", space: "ecole" });
  const b = Buffer.from("Horaires de la semaine");
  const e = await s.api("POST", "/files/uploads", { name: "Horaires.txt", size: b.length, space: "ecole" });
  await fetch(`${s.base}/api/v1/files/uploads/${e.upload}?offset=0`, { method: "PUT", headers: { authorization: `Bearer ${s.jeton}` }, body: b });
  const fichier = (await s.api("GET", "/files?space=ecole"))[0].id;
  sql(s.dir, `INSERT INTO space_members (space_id, user_id, slug, position, joined_at)
    SELECT n.space_id, u.id, 'commun', 100, 0 FROM notes n, users u WHERE n.id = ${note} AND u.email = '${AUTRE}';`);
  const sacha = await s.nav.newContext(taille(1280));
  const lp = await sacha.newPage();
  await lp.goto(`${s.base}/login`);
  await lp.fill("input[name=email]", AUTRE);
  await lp.fill("input[name=password]", MDP);
  await Promise.all([lp.waitForNavigation(), lp.click("button[type=submit]")]);
  await lp.fill("input[name=first_name]", "Sacha", { timeout: 5000 }).catch(() => {});
  await lp.click("button:has-text('Continuer')", { timeout: 4000 }).catch(() => {});
  await lp.waitForTimeout(1500);
  await lp.click("form[action='/visite'] button", { timeout: 5000 }).catch(() => {});
  await lp.waitForTimeout(500);
  await lp.close();

  etape = "l'autre membre écrit, puis l'autrice ferme la note";
  const bureau = await s.nav.newContext({ ...taille(1280), storageState: s.etat });
  const b1 = await ouvrir(sacha, `/e/commun/notes/${note}`);
  await b1.waitForSelector(".ProseMirror");
  await b1.click("[data-edit-toggle]", { timeout: 2000 }).catch(() => {});
  await b1.click(".ProseMirror p >> nth=0");
  await b1.keyboard.press("End");
  await b1.keyboard.type(" Avec Sacha.");
  await b1.waitForFunction(() => document.querySelector("#save-status").dataset.state === "saved", null, { timeout: 15000 });
  const a1 = await ouvrir(bureau, `/e/ecole/notes/${note}`);
  await a1.waitForSelector(".ProseMirror");
  await a1.click('[popovertarget="pm-verrou"]');
  await garder("autrice_menu", a1);
  await a1.click("#pm-verrou button:has-text('Lecture seule')");
  await b1.waitForSelector(".file-ferme-mention", { timeout: 15000 });
  assert.equal(await b1.locator(".ProseMirror, [data-edit-toggle], #save-status").count(), 0, "plus d'éditeur");
  assert.match(await b1.innerText(".note-body"), /Avec Sacha\./, "ce qui était écrit reste");
  await a1.waitForSelector('#pm-verrou [aria-current="true"]:has-text("Lecture seule")', { state: "attached" });
  await garder("membre_note", b1);

  etape = "l'autrice la rouvre";
  await a1.click('[popovertarget="pm-verrou"]');
  await a1.click("#pm-verrou button:has-text('Les autres')");
  await a1.waitForSelector('#pm-verrou [aria-current="true"]:has-text("Les autres")', { state: "attached" });
  await b1.reload();
  await b1.waitForSelector(".ProseMirror");
  await b1.click(".ProseMirror p >> nth=0");
  await b1.keyboard.type("x");
  assert.equal(await b1.locator(".ProseMirror").count(), 1, "rouverte");

  etape = "un lien public créé par l'autre membre, avant la fermeture";
  const f1 = await ouvrir(sacha, `/e/commun/files/${fichier}`);
  await f1.click('[popovertarget="pm-share"]');
  await f1.click("#file-share button:has-text('1 jour')");
  await f1.waitForSelector("#share-link");

  etape = "modifiable, mais à l'autrice : l'autre membre ne la supprime pas";
  const choix = async (page) => {
    await page.click(`[data-note="${note}"]`);
    return page.$$eval("#pm-actions-note button", (t) => t.filter((x) => x.checkVisibility()).map((x) => x.innerText.trim()));
  };
  const b0 = await ouvrir(sacha, "/e/commun/files");
  assert.deepEqual(await choix(b0), ["Déplacer vers…", "Épingler"]);
  // Un clic entre deux choix ne le fait pas revenir.
  await b0.locator("#pm-actions-note").click({ position: { x: 2, y: 2 } });
  assert.equal(await b0.isVisible('#pm-actions-note [data-act="delete"]'), false);
  assert.equal(await b0.locator(`form[action="/files/${fichier}/delete"]`).count(), 0);
  await garder("membre_liste_modifiable", b0);
  assert.equal((await choix(await ouvrir(bureau, "/e/ecole/files"))).at(-1), "Supprimer");

  etape = "la copie, la liste et le fichier";
  sql(s.dir, `UPDATE notes SET lecture_seule = 1 WHERE id = ${note}; UPDATE files SET lecture_seule = 1 WHERE id = ${fichier};`);
  const b2 = await ouvrir(sacha, "/e/commun/files");
  assert.equal(await b2.locator(".file-row .file-ferme").count(), 2);
  await b2.click(`[data-note="${note}"]`);
  assert.deepEqual(await b2.$$eval("#pm-actions-note button", (t) => t.filter((x) => x.checkVisibility()).map((x) => x.innerText.trim())), ["Copier dans mes fichiers"]);
  await b2.keyboard.press("Escape");
  await garder("membre_liste", b2);
  const f2 = await ouvrir(sacha, `/e/commun/files/${fichier}`);
  await garder("membre_fichier", f2);
  await f2.click('[popovertarget="pm-share"]');
  assert.equal(await f2.locator("#file-share .share-durations").count(), 0, "plus de lien à créer");
  await f2.click("#file-share button:has-text('Révoquer')");
  await f2.waitForSelector("#file-share:has-text('Plus aucun lien')");
  const a2 = await ouvrir(bureau, "/e/ecole/files");
  await garder("autrice_liste", a2);
  await garder("autrice_fichier", await ouvrir(bureau, `/e/ecole/files/${fichier}`));
  const b3 = await ouvrir(sacha, `/e/commun/notes/${note}`);
  await Promise.all([b3.waitForURL(/\/e\/perso\/notes\/\d+/), b3.click(".file-ferme-mention button")]);
  await b3.waitForSelector(".ProseMirror");
  assert.match(await b3.innerText(".ProseMirror"), /Avec Sacha\./, "la copie s'écrit, avec tout le texte");

  etape = "au téléphone";
  const tel = await s.nav.newContext({ ...taille(390), storageState: s.etat });
  const t1 = await ouvrir(tel, `/e/ecole/notes/${note}`);
  await t1.click('[data-sheet-open="sheet-note"]');
  await t1.waitForSelector('#sheet-note [aria-current="true"]:has-text("Lecture seule")');
  await garder("autrice_feuille", t1);
  const tel2 = await s.nav.newContext({ ...taille(390), storageState: await sacha.storageState() });
  const t2 = await ouvrir(tel2, `/e/commun/notes/${note}`);
  assert.equal(await t2.locator("[data-edit-toggle]").count(), 0);
  assert.ok(await t2.isVisible(".file-ferme-mention button"));
  assert.ok((await t2.locator(".file-ferme-mention button").boundingBox()).height >= 44, "cible de 44 px");
  assert.equal(await t2.evaluate(() => document.documentElement.scrollWidth), 390, "rien ne dépasse");
  await garder("membre_tel", t2);
  assert.deepEqual(erreurs, []);
  console.log("lecture-seule.mjs : ok");
} catch (e) {
  console.log(`ÉCHEC à « ${etape} »`, erreurs);
  process.exitCode = 1;
  console.log(e);
} finally {
  await s.arreter();
}
if (process.env.HTML) for (const [nom, html] of Object.entries(pages)) console.log(`=== PAGE ${nom}\n${html}`);
if (process.env.HTML) console.log("=== PAGE fin");
