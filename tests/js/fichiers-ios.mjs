// Fichiers sur téléphone (lot 3 de la refonte v14), dans un vrai navigateur et contre le vrai dashu : en-tête de verre
// (titre centré, « < » vers le dossier du dessus), sous-dossiers qu'on ouvre au doigt, capsule de recherche, actions
// atteignables, fichier ouvert, et le bureau inchangé (grand titre, fil d'Ariane, pas d'en-tête de verre visible).
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/fichiers-ios.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";
import { fichiersDeTest } from "./graines.mjs";

const [bin, port = "3987"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
try {
  await fichiersDeTest(s);
  const calme = ".splash { display: none !important; }";
  const erreurs = [];
  const contexte = (largeur) =>
    s.nav.newContext({ viewport: { width: largeur, height: 844 }, storageState: s.etat, bypassCSP: true, hasTouch: largeur < 600, isMobile: largeur < 600 });
  const ouvrir = async (ctx, chemin) => {
    const p = await ctx.newPage();
    p.on("pageerror", (e) => { console.log("ERR", p.url(), String(e).slice(0, 60)); erreurs.push(String(e)); });
    await p.goto(`${s.base}${chemin}`);
    await p.addStyleTag({ content: calme });
    return p;
  };
  const visible = (p, sel) => p.locator(sel).first().isVisible();
  const titre = async (p) => (await p.locator(".mnav-t h1").innerText()).trim();
  // Rien ne dépasse de l'écran : ni la page, ni l'en-tête (la pastille d'espace reste entière), ni le titre sous elle.
  const tient = async (p, quoi) => {
    // Sur un téléphone, une page trop large agrandit la fenêtre d'affichage (innerWidth suit) : on compare à 390, la largeur réelle.
    const large = await p.evaluate(() => [innerWidth, document.documentElement.scrollWidth, [...document.querySelectorAll("body *")].filter((e) => e.getBoundingClientRect().right > 391 && !e.closest(".files-actions, .file-view-actions, .tabbar, .toast, dialog")).slice(0, 3).map((e) => e.className || e.tagName)]);
    assert.ok(large[0] <= 390 && large[1] <= 390, `${quoi} : pas de défilement horizontal ${large}`);
    const r = await p.evaluate(() => {
      const box = (sel) => document.querySelector(sel)?.getBoundingClientRect();
      const t = box(".mnav-t h1"), pa = box(".mnav .pastille"), n = box(".mnav");
      return { t: t && [t.left, t.right], pa: pa && [pa.left, pa.right], n: n && [n.left, n.right], w: innerWidth };
    });
    assert.ok(r.pa[1] <= r.w + 0.5 && r.pa[0] >= 0, `${quoi} : la pastille est entière ${r.pa}`);
    assert.ok(r.t[1] <= r.pa[0] + 0.5, `${quoi} : le titre ne passe pas sous la pastille ${r.t} ${r.pa}`);
  };

  const tel = await contexte(390);
  let p = await ouvrir(tel, "/e/perso/files");

  // ---- Racine (vue par espaces) : titre centré, pas de « < », recherche en capsule, lignes de 44 px au moins
  assert.equal(await titre(p), "Fichiers");
  assert.equal(await visible(p, ".mnav [data-retour]"), false, "pas de « < » à la racine");
  await tient(p, "racine");
  const cap = await p.locator(".searchbar").boundingBox();
  assert.ok(cap.height >= 44 && cap.height <= 48, `capsule de recherche : ${cap.height}`);
  assert.ok(Math.abs(cap.x + cap.width / 2 - 195) < 2, "capsule centrée dans l'écran");
  const bord = await p.locator(".searchbar input[type=search]").evaluate((e) => getComputedStyle(e).borderTopWidth);
  assert.equal(bord, "0px", "un seul trait : la capsule, pas le champ");
  const icone = await p.locator(".searchbar > .i").boundingBox();
  const champ = await p.locator(".searchbar input[type=search]").boundingBox();
  assert.ok(icone.x + icone.width <= champ.x + 0.5, "l'icône ne recouvre pas la saisie");
  assert.ok((await p.locator(".file-list > li").first().boundingBox()).height >= 44, "ligne d'au moins 44 px");

  // ---- Un espace, puis un dossier, puis un sous-dossier : tout s'ouvre au doigt
  await p.tap("main a.folder-name:has-text('Perso'), main a:has-text('Perso')");
  await p.waitForURL(/dossier=|espace=|files\?/);
  assert.equal(await titre(p), "Perso");
  assert.equal(await visible(p, ".mnav [data-retour]"), true, "« < » dans un espace");
  await tient(p, "espace Perso");
  const noms = (await p.locator(".file-list .folder-name, .file-list .file-name, .file-list a.row-title").allInnerTexts()).map((t) => t.trim());
  assert.ok(noms.includes("Cours"), `le dossier est listé : ${noms}`);

  await p.tap(".file-list a:has-text('Cours')");
  await p.waitForFunction(() => document.querySelector(".mnav-t h1")?.textContent.trim() === "Cours");
  await tient(p, "dossier Cours");
  assert.equal(await p.locator(".files-actions .btn").first().isVisible(), true, "les actions sont visibles");
  // Les actions restent sur une ligne (elle défile si elle est trop longue) et on peut toucher chacune.
  const ys = await p.locator(".files-actions .btn").evaluateAll((l) => l.filter((e) => e.getClientRects().length).map((e) => Math.round(e.getBoundingClientRect().top)));
  assert.equal(new Set(ys).size, 1, `actions sur une ligne ${ys}`);

  // Le sous-dossier (défaut connu : on ne pouvait pas le parcourir au téléphone).
  await p.tap(".file-list a:has-text('Réseaux')");
  await p.waitForFunction(() => document.querySelector(".mnav-t h1")?.textContent.trim() === "Réseaux");
  assert.match(await p.locator(".file-list").innerText(), /Notes-VLAN\.txt/, "le contenu du sous-dossier");
  await tient(p, "sous-dossier Réseaux");

  // « < » remonte d'un cran à chaque fois, jusqu'à la racine.
  await p.tap(".mnav [data-retour]");
  await p.waitForFunction(() => document.querySelector(".mnav-t h1")?.textContent.trim() === "Cours");
  await p.tap(".mnav [data-retour]");
  await p.waitForFunction(() => document.querySelector(".mnav-t h1")?.textContent.trim() === "Perso");

  // ---- Recherche : filtre la liste sans recharger la page
  await p.fill(".searchbar input[type=search]", "rapport");
  await p.waitForFunction(() => document.querySelectorAll(".file-list > li").length === 1, null, { timeout: 8000 });
  assert.match(await p.locator(".file-list").innerText(), /Rapport de stage\.txt/);

  // ---- Fichier ouvert : le nom en titre (tronqué sans passer sous la pastille), actions en capsules sur une ligne
  await p.fill(".searchbar input[type=search]", "");
  await p.waitForFunction(() => document.querySelectorAll(".file-list > li").length > 1, null, { timeout: 8000 });
  await p.tap(".file-list a:has-text('Rapport de stage.txt')");
  await p.waitForFunction(() => /Rapport/.test(document.querySelector(".mnav-t h1")?.textContent || ""));
  assert.equal(await p.locator(".mnav-t h1").evaluate((e) => e.scrollWidth > e.clientWidth), true, "le long nom est tronqué par « … »");
  await tient(p, "fichier");
  assert.equal(await visible(p, ".file-view-head h1"), false, "le titre du bureau est caché");
  assert.match(await p.locator("main").innerText(), /Brouillon du rapport\./);
  const ys2 = await p.locator(".file-view-actions .btn").evaluateAll((l) => l.filter((e) => e.getClientRects().length).map((e) => Math.round(e.getBoundingClientRect().top)));
  assert.equal(new Set(ys2).size, 1, `actions du fichier sur une ligne ${ys2}`);
  await p.close();

  // ---- Corbeille : en-tête de verre, « < » vers la racine
  p = await ouvrir(tel, "/files?dossier=corbeille");
  assert.equal(await titre(p), "Corbeille");
  assert.match(await p.locator(".mnav [data-retour]").getAttribute("href"), /dossier=racine/);
  await tient(p, "corbeille");
  await p.close();

  // ---- Bureau : rien ne change (l'en-tête de verre est caché, le grand titre et le fil d'Ariane restent)
  const bureau = await contexte(1280);
  p = await ouvrir(bureau, "/e/perso/files");
  assert.equal(await visible(p, ".mnav"), false, "pas d'en-tête de verre sur le bureau");
  assert.equal(await visible(p, ".page-head h1"), true, "le grand titre du bureau");
  await p.close();

  assert.deepEqual(erreurs, [], "aucune erreur de page");
  console.log("fichiers-ios : tout est bon");
} finally {
  await s.arreter();
}
