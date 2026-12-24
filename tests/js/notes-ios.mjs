// Notes sur téléphone (étape 2 de la refonte iOS), dans un vrai navigateur et contre le vrai dashu : la liste par date,
// la note en lecture, Modifier / OK (barre du bas cachée, barre de mise en forme), la feuille « … » et sa confirmation,
// le « < » (vrai retour d'historique), « Partager », et le bureau inchangé. Un test d'intégration ne voit pas le CSS ni
// app.js.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/notes-ios.mjs <binaire dashu> [port]
// Le CSS et le JS sont lus dans static/ (DASHU_STATIC_DIR) : pas de recompilation après un changement du front.
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";

const [bin, port = "3981"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
try {
  for (const [titre, corps, epingle] of [
    ["Réseaux : les VLAN", "## Pourquoi segmenter ?\n\nUn VLAN découpe un réseau.", true],
    ["Maths : probabilités", "Loi binomiale", false],
    ["Anglais : réunion", "Phrases utiles", false],
  ]) {
    const n = await s.api("POST", "/notes", { title: titre, body_md: corps, space: "perso" });
    if (epingle) await s.api("PATCH", `/notes/${n.id}`, { pinned: true });
  }

  const contexte = (largeur, extra = {}) =>
    s.nav.newContext({ viewport: { width: largeur, height: 844 }, storageState: s.etat, bypassCSP: true, hasTouch: largeur < 600, isMobile: largeur < 600, ...extra });
  const calme = ".splash { display: none !important; } *, *::before, *::after { animation-duration: 0s !important; transition-duration: 0s !important; }";
  const erreurs = [];
  const ouvrir = async (ctx, chemin) => {
    const p = await ctx.newPage();
    p.on("pageerror", (e) => erreurs.push(String(e)));
    await p.goto(`${s.base}${chemin}`);
    await p.addStyleTag({ content: calme });
    return p;
  };
  const visible = (p, sel) => p.locator(sel).first().isVisible();

  // ---- Téléphone : la liste
  const tel = await contexte(390);
  await tel.addInitScript(() => {
    // La feuille de partage du système n'existe pas dans Chromium : un faux, qui note ce qu'on lui donne.
    navigator.share = async (d) => void (window.__partage = d);
  });
  const p = await ouvrir(tel, "/e/perso/notes");
  assert.equal(await p.locator(".mnav-t h1").first().innerText(), "Notes");
  assert.equal(await visible(p, ".desk-list"), false, "la liste par dossier du bureau est cachée");
  assert.equal(await visible(p, ".page-head"), false);
  assert.deepEqual(await p.locator(".ios-notes .ios-label").allTextContents(), ["Épinglées", "Toutes les notes"]);
  assert.equal(await p.locator(".ios-notes .ios-note").count(), 3);
  assert.ok(await visible(p, ".ios-plus button"));
  // « Depuis un modèle » : une feuille d'actions, qui se ferme.
  await p.tap("[data-sheet-open=sheet-modeles]");
  await p.waitForSelector("#sheet-modeles[open]");
  assert.ok((await p.locator("#sheet-modeles form").count()) > 0, "les modèles sont dans la feuille");
  await p.tap("#sheet-modeles .sheet-cancel");
  await p.waitForFunction(() => !document.querySelector("#sheet-modeles").open);
  // La recherche (mêmes routes htmx) filtre la liste du téléphone.
  await p.fill(".searchbar input", "probabilit");
  await p.waitForFunction(() => document.querySelectorAll(".ios-notes .ios-note").length === 1);

  // ---- Une note, en lecture
  await p.goto(`${s.base}/e/perso/notes`);
  await p.tap(".ios-note:has-text('Réseaux')");
  await p.waitForSelector(".editor-page");
  const page = p.locator(".editor-page");
  assert.equal(await page.getAttribute("data-mode"), "lecture");
  assert.ok(await visible(p, ".tabbar"), "la barre d'onglets reste en lecture");
  const sous = await p.evaluate(() => [".note-title", ".mnav"].map((s) => document.querySelector(s).getBoundingClientRect()).map((r) => [r.top, r.bottom]));
  assert.ok(sous[0][0] >= sous[1][1], `le titre commence sous l'en-tête : ${JSON.stringify(sous)}`);
  assert.equal(await visible(p, ".fmt-bar"), false);
  assert.equal(await visible(p, ".editor-actions"), false, "les icônes du bureau sont cachées");
  assert.equal(await p.locator(".ProseMirror").getAttribute("contenteditable"), "false");
  assert.equal(await p.locator(".note-title").evaluate((e) => e.readOnly), true);
  assert.equal((await p.locator("[data-edit-toggle]").innerText()).trim(), "Modifier");

  // ---- Modifier / OK
  await p.tap("[data-edit-toggle]");
  await p.waitForFunction(() => document.querySelector(".editor-page").dataset.mode === "edition");
  assert.equal((await p.locator("[data-edit-toggle]").innerText()).trim(), "OK");
  await p.locator(".tabbar").waitFor({ state: "hidden", timeout: 3000 }); // elle glisse vers le bas, puis visibility: hidden (420 ms)
  assert.equal(await visible(p, ".tabbar"), false, "la barre d'onglets se cache en édition");
  assert.ok(await visible(p, ".fmt-bar"));
  assert.equal(await p.locator(".ProseMirror").getAttribute("contenteditable"), "true");
  // La capsule se pose près du bas de l'écran (sans clavier : 10 px de marge) et ne dépasse pas.
  const boite = await p.locator(".fmt-bar").boundingBox();
  assert.ok(boite.y + boite.height <= 844 && 844 - (boite.y + boite.height) < 30, `barre en bas : ${JSON.stringify(boite)}`);
  assert.ok(boite.height >= 44);
  // Le texte garde le focus quand on touche la barre, et « Titre » transforme le bloc du curseur.
  await p.locator(".ProseMirror").click();
  await p.keyboard.press("Control+End");
  await p.keyboard.type(" suite");
  await p.tap(".fmt-bar [data-fmt=h1]");
  assert.equal(await p.locator(".ProseMirror h1").count(), 1, "le titre 1 est appliqué");
  assert.ok(await p.evaluate(() => document.activeElement.closest(".ProseMirror") !== null), "le focus reste dans le texte");
  await p.tap(".fmt-bar [data-fmt=h1]");
  assert.equal(await p.locator(".ProseMirror h1").count(), 0, "second appui : le titre se défait");
  await p.tap(".fmt-bar [data-fmt=bullet]");
  assert.equal(await p.locator(".ProseMirror ul").count(), 1);
  // Le texte tapé ne passe pas sous la barre : la marge de défilement la compte.
  // OK : retour en lecture, barre du bas revenue, texte enregistré.
  await p.tap("[data-edit-toggle]");
  await p.waitForFunction(() => document.querySelector(".editor-page").dataset.mode === "lecture");
  assert.ok(await visible(p, ".tabbar"));
  assert.equal(await visible(p, ".fmt-bar"), false);
  assert.equal(await p.locator(".ProseMirror").getAttribute("contenteditable"), "false");
  await p.waitForFunction(() => /Enregistré/.test(document.querySelector("#save-status").textContent), null, { timeout: 8000 });

  // ---- La feuille « … »
  await p.tap("[data-sheet-open=sheet-note]");
  await p.waitForSelector("#sheet-note[open]");
  const lignes = await p.locator("#sheet-note .ios-n").allInnerTexts();
  assert.deepEqual(lignes, ["Désépingler", "Partager", "Déplacer vers un dossier", "Télécharger en PDF", "Exporter en Word", "Supprimer"]);
  // Partager : la feuille de partage reçoit le titre et le Markdown.
  await p.tap("#sheet-note [data-share]");
  const partage = await p.evaluate(() => window.__partage);
  assert.equal(partage.title, "Réseaux : les VLAN");
  assert.match(partage.text, /Un VLAN découpe/);
  // Épingler : la route du bureau, le libellé suit.
  await p.tap("#sheet-note [data-pin-row]");
  await p.waitForFunction(() => !document.querySelector("#sheet-note").open);
  await p.waitForFunction(() => document.querySelector("#pin-btn")?.getAttribute("aria-pressed") === "false");
  await p.tap("[data-sheet-open=sheet-note]");
  assert.equal((await p.locator("#sheet-note [data-pin-label]").innerText()).trim(), "Épingler");
  // Déplacer : la fenêtre « Ranger » s'ouvre, la feuille s'est fermée.
  await p.tap("#sheet-note [data-picker]");
  await p.waitForSelector("#picker:popover-open");
  assert.equal(await p.evaluate(() => document.querySelector("#sheet-note").open), false);
  await p.keyboard.press("Escape");
  // Supprimer : une seconde feuille, et Annuler ne supprime rien.
  await p.tap("[data-sheet-open=sheet-note]");
  await p.tap("#sheet-note [data-sheet-open=sheet-supprimer]");
  await p.waitForSelector("#sheet-supprimer[open]");
  assert.equal(await p.evaluate(() => document.querySelector("#sheet-note").open), false);
  await p.tap("#sheet-supprimer [data-sheet-close]");
  await p.waitForFunction(() => !document.querySelector("#sheet-supprimer").open);
  assert.ok(await p.evaluate(() => document.activeElement?.matches("[data-sheet-open=sheet-note]")), "le focus revient au bouton « … »");
  assert.match(p.url(), /\/notes\/\d+/);

  // ---- « < » : un vrai retour d'historique
  const avant = await p.evaluate(() => history.length);
  await p.tap(".editor-head > a[data-retour]");
  await p.waitForSelector(".ios-notes");
  assert.equal(await p.evaluate(() => history.length), avant, "retour : pas de nouvelle entrée d'historique");
  assert.match(p.url(), /\/notes$/);

  // ---- Supprimer pour de bon, par la confirmation
  await p.tap(".ios-note:has-text('Anglais')");
  await p.waitForSelector(".editor-page");
  await p.tap("[data-sheet-open=sheet-note]");
  await p.tap("#sheet-note [data-sheet-open=sheet-supprimer]");
  const entrees = await p.evaluate(() => history.length);
  await p.tap("#sheet-supprimer button[type=submit]");
  await p.waitForSelector(".ios-notes");
  assert.equal(await p.locator(".ios-note:has-text('Anglais')").count(), 0, "la note est à la corbeille");
  // La liste remplace la note dans l'historique : un retour arrière ne mène pas à une note supprimée (404).
  assert.equal(await p.evaluate(() => history.length), entrees, "supprimer : pas de nouvelle entrée d'historique");
  assert.doesNotMatch(p.url(), /\/notes\/\d+/);
  await p.goBack();
  await p.waitForSelector(".ios-notes");
  assert.doesNotMatch(p.url(), /\/notes\/\d+/, "le retour arrière ne revient pas à la note supprimée");

  // ---- Une note neuve s'ouvre en édition
  await p.tap(".ios-plus button");
  await p.waitForSelector(".editor-page");
  assert.equal(await p.locator(".editor-page").getAttribute("data-mode"), "edition");
  await p.locator(".tabbar").waitFor({ state: "hidden", timeout: 3000 });
  // « Depuis un modèle » : le formulaire de la feuille part avec le jeton CSRF de htmx.
  await p.goto(`${s.base}/e/perso/notes`);
  await p.tap("[data-sheet-open=sheet-modeles]");
  await p.waitForSelector("#sheet-modeles[open]");
  const [reponse] = await Promise.all([
    p.waitForResponse((r) => r.url().endsWith("/notes/modeles/utiliser")),
    p.tap("#sheet-modeles form button >> nth=0"),
  ]);
  // 303 : le serveur a accepté le jeton (sans lui, 403) ; selon le modèle, la note s'ouvre ou un message revient à la liste.
  assert.equal(reponse.status(), 303, "le formulaire de la feuille porte le jeton CSRF");
  await tel.close();

  // ---- Bureau
  const bureau = await contexte(1280);
  const b = await ouvrir(bureau, "/e/perso/notes");
  assert.equal(await visible(b, ".ios-head"), false);
  assert.equal(await visible(b, ".ios-notes"), false);
  assert.ok(await visible(b, ".page-head"));
  assert.ok(await visible(b, ".note-group"));
  await b.click(".note-row >> nth=0");
  await b.waitForSelector(".editor-page");
  assert.equal(await visible(b, ".ios-nav"), false);
  assert.equal(await visible(b, ".fmt-bar"), false);
  assert.ok(await visible(b, ".editor-actions"));
  assert.equal(await b.locator(".ProseMirror").getAttribute("contenteditable"), "true");
  assert.equal(await b.locator(".note-title").evaluate((e) => e.readOnly), false);
  // Le titre : un long passe à la ligne, deux au plus ; jamais de retour à la ligne dedans ; Entrée descend dans le texte.
  const titre = b.locator(".note-title");
  await titre.fill("Court");
  const hauteur = () => titre.evaluate((e) => e.clientHeight);
  const ligne = await hauteur();
  await titre.fill("Bloc 2 : SQL et PHP – 24 décembre 2026");
  assert.equal(await hauteur(), 2 * ligne, "deux lignes");
  await titre.fill("Un titre bien trop long pour tenir sur deux lignes ".repeat(4).trim());
  assert.equal(await hauteur(), 2 * ligne, "jamais trois");
  await titre.fill("");
  await titre.evaluate((e) => (e.focus(), document.execCommand("insertText", false, "Bloc 2\r\n  \nSQL")));
  assert.equal(await titre.inputValue(), "Bloc 2 SQL");
  await b.keyboard.press("Enter");
  assert.equal(await titre.inputValue(), "Bloc 2 SQL");
  assert.ok(await b.evaluate(() => document.activeElement.classList.contains("ProseMirror")), "Entrée passe au texte");
  await b.waitForFunction(() => /Enregistré/.test(document.querySelector("#save-status").textContent), null, { timeout: 8000 });
  assert.ok(await visible(b, ".note-a-jour"), "« À jour », avec l'aile");
  await b.reload();
  await b.waitForSelector(".ProseMirror");
  assert.equal(await titre.inputValue(), "Bloc 2 SQL", "le titre est enregistré");
  await bureau.close();

  assert.deepEqual(erreurs, [], "aucune erreur JavaScript");
  console.log("notes-ios : OK");
} finally {
  await s.arreter();
}
