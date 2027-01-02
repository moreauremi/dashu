// Déposer des fichiers sur le site, dans un vrai navigateur et contre le vrai dashu : un .md devient une note, le
// résumé, la question « même nom » (un fichier, un lot), le .md trop long, une question sans réponse du serveur.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/depot-md.mjs <binaire dashu> [port]
//   HTML=question,lot,bilan,reste : écrit aussi le HTML de ces états, pour les captures.
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";

const [bin, port = "3989"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
const pages = {};
try {
  const erreurs = [];
  const contexte = (largeur) =>
    s.nav.newContext({ viewport: { width: largeur, height: 844 }, storageState: s.etat, bypassCSP: true, hasTouch: largeur < 600, isMobile: largeur < 600 });
  const ouvrir = async (ctx, chemin) => {
    const p = await ctx.newPage();
    p.on("pageerror", (e) => erreurs.push(String(e)));
    await p.goto(`${s.base}${chemin}`);
    return p;
  };
  const f = (name, texte) => ({ name, mimeType: "text/plain", buffer: Buffer.from(texte) });
  const envoyer = (p, ...fichiers) => p.setInputFiles(".page-head [data-upload-input]", fichiers);
  const lire = async (p, sel) => (await p.locator(sel).innerText()).replace(/\s+/g, " "); // insécables comprises
  const bilan = (p) => lire(p, ".upload-bilan");
  const sansBilan = (p) => p.waitForFunction(() => !document.querySelector(".upload-bilan"));
  const fermer = async (p) => {
    await p.click(".upload-bilan button");
    await sansBilan(p);
  };
  const garder = async (p, nom) => {
    pages[nom] = await p.evaluate(() => {
      // Une fenêtre ouverte par showModal ne se recopie pas : les captures la rouvrent.
      document.querySelectorAll("dialog[open]").forEach((d) => d.setAttribute("data-ouverte", ""));
      return `<!doctype html>${document.documentElement.outerHTML}`;
    });
  };
  const notes = async () => (await s.api("GET", "/notes?space=ecole&limit=50")).map((n) => n.title).sort();

  // ---- Compte neuf : la page entière est remplacée, et le résumé est là quand même.
  let p = await ouvrir(await contexte(1280), "/e/ecole/files");
  await p.setInputFiles("[data-upload-input] >> nth=0", [f("Premier.md", "# Un")]);
  await p.waitForSelector(".upload-bilan");
  assert.match(await bilan(p), /^1 fichier ajouté dans École 1 fichier Markdown est devenu une note : ouvre-la et écris dedans\. Son original reste 30 jours/);
  await p.waitForSelector(".file-list a[href*='/notes/']");

  // ---- Un lot : 2 .md, un texte, un .md trop long. Pas de question.
  await p.goto(`${s.base}/e/ecole/files?dossier=espace`);
  await envoyer(p, f("TP VLAN.md", "Créer deux VLAN."), f("Consignes.md", "# Consignes"), f("Liste.txt", "a"), f("Livre entier.md", "Un paragraphe du livre. ".repeat(9000)));
  await p.waitForSelector(".upload-bilan");
  assert.equal(await p.locator("dialog.meme-nom").count(), 0, "aucun nom pris : aucune question");
  const lot = await bilan(p);
  assert.match(lot, /4 fichiers ajoutés dans École/);
  assert.match(lot, /2 fichiers Markdown sont devenus des notes : ouvre-les et écris dedans\. Leurs originaux restent 30 jours/);
  assert.match(lot, /1 fichier Markdown reste un fichier : il est trop long pour devenir une note\./);
  assert.equal(await p.locator(".upload-item").count(), 0, "les lignes arrivées laissent la place au résumé");
  await p.waitForSelector(".file-list a:has-text('Livre entier.md')");
  await garder(p, "bilan");
  await fermer(p);
  assert.equal(await p.evaluate(() => document.activeElement.id), "main", "le focus n'est pas perdu");

  // ---- La page du .md resté fichier.
  await p.click(".file-list a:has-text('Livre entier.md')");
  await p.waitForSelector(".file-reste");
  assert.match(await lire(p, ".file-reste"), /Ce fichier reste un fichier\s+Il est trop long/);
  assert.equal(await p.locator("button:has-text('Modifier')").count(), 0);
  await garder(p, "reste");
  await p.setViewportSize({ width: 390, height: 844 });
  await p.evaluate(() => (document.querySelector(".file-preview-doc p").textContent = "x".repeat(2000)));
  assert.ok(await p.evaluate(() => document.documentElement.scrollWidth <= 390), "un mot sans fin n'élargit pas la page");
  await p.setViewportSize({ width: 1280, height: 844 });

  // ---- Même nom, un fichier. Échap : rien ne part.
  await p.goto(`${s.base}/e/ecole/files?dossier=espace`);
  const avant = await notes();
  await envoyer(p, f("tp vlan.md", "Deux."));
  await p.waitForSelector("dialog.meme-nom[open]");
  assert.equal(await p.evaluate(() => document.activeElement.id), "meme-nom-t", "le focus va au titre");
  assert.match(await lire(p, ".meme-nom"), /« TP VLAN » existe déjà dans École/);
  assert.equal(await p.locator(".meme-nom button").first().getAttribute("value"), "garder", "le choix sûr d'abord");
  await garder(p, "question");
  await p.keyboard.press("Escape");
  await p.waitForFunction(() => !document.querySelector(".meme-nom") && !document.querySelector(".upload-item"));
  await p.waitForTimeout(300);
  assert.deepEqual(await notes(), avant, "rien n'est envoyé");

  // Garder les deux.
  await envoyer(p, f("TP VLAN.md", "Deux."));
  await p.click(".meme-nom button[value=garder]");
  await p.waitForSelector(".upload-bilan");
  assert.deepEqual(await notes(), [...avant, "TP VLAN (2)"].sort());
  await fermer(p);

  // Remplacer : le même nombre de notes, le nouveau texte.
  await envoyer(p, f("TP VLAN (2).md", "Texte remplacé."));
  await p.click(".meme-nom button[value=remplacer]");
  await p.waitForSelector(".upload-bilan");
  assert.deepEqual(await notes(), [...avant, "TP VLAN (2)"].sort());
  assert.equal((await s.api("GET", "/notes?space=ecole&q=remplacé")).length, 1);
  await fermer(p);

  // ---- Même nom, un lot : une seule question ; « seulement les nouveaux ». Un nom hostile reste du texte.
  const hostile = "<img src=x onerror=window.piege=1>.txt";
  await envoyer(p, f(hostile, "x"));
  await p.waitForSelector(".upload-bilan");
  await fermer(p);
  await envoyer(p, f("TP VLAN.md", "3"), f("Liste.txt", "b"), f(hostile, "y"), f("Neuf.md", "n"), f("Neuf.txt", "n"));
  await p.waitForSelector("dialog.meme-nom[open]");
  assert.equal(await p.locator("dialog.meme-nom").count(), 1);
  assert.match(await lire(p, ".meme-nom"), /3 des 5 fichiers existent déjà ici/);
  await garder(p, "lot");
  await p.click(".meme-nom button[value=nouveaux]");
  await p.waitForSelector(".upload-bilan");
  assert.match(await bilan(p), /2 fichiers ajoutés dans École/);
  assert.equal(await p.evaluate(() => window.piege), undefined);
  assert.deepEqual(await notes(), [...avant, "TP VLAN (2)", "Neuf"].sort());
  await fermer(p);

  // ---- La question ne répond pas : tout part, les deux sont gardés.
  await p.route("**/files/memes-noms", (r) => r.abort());
  await envoyer(p, f("Neuf.md", "encore"));
  await p.waitForSelector(".upload-bilan");
  assert.ok((await notes()).includes("Neuf (2)"));
  await p.unroute("**/files/memes-noms");

  // ---- Ailleurs que dans Fichiers : la ligne mène à la note.
  await p.goto(`${s.base}/e/ecole/`);
  await p.evaluate(() => {
    const d = new DataTransfer();
    d.items.add(new File(["# Lâché"], "Lâché ici.md"));
    document.querySelector("#main").dispatchEvent(new DragEvent("drop", { bubbles: true, cancelable: true, dataTransfer: d }));
  });
  await p.waitForSelector(".upload-queue.is-floating .upload-bilan");
  assert.match(await p.locator(".upload-item a").getAttribute("href"), /^\/notes\/\d+$/);

  // ---- À la fois : deux gros fichiers, ou quatre petits. Les ouvertures sont retenues, puis coupées.
  const retenues = [];
  await p.route("**/files/uploads?*", (r) => retenues.push(r));
  for (const [mo, ensemble] of [[17, 2], [1, 4]]) {
    await p.evaluate((mo) => {
      const d = new DataTransfer();
      for (let i = 0; i < 6; i++) d.items.add(new File([new Uint8Array(mo << 20)], `${mo}-${i}.bin`));
      document.querySelector("#main").dispatchEvent(new DragEvent("drop", { bubbles: true, cancelable: true, dataTransfer: d }));
    }, mo);
    await p.waitForTimeout(1500);
    assert.equal(retenues.length, ensemble, `fichiers de ${mo} Mo envoyés à la fois`);
    while (retenues.length) {
      for (const r of retenues.splice(0)) await r.abort();
      await p.waitForTimeout(200);
    }
    assert.equal(await p.locator(".upload-item.is-error", { hasText: `${mo}-` }).count(), 6, "chacun a eu son tour");
  }
  await p.unroute("**/files/uploads?*");
  await p.close();

  // ---- Téléphone : la feuille « + », la question par-dessus, rien de coupé.
  p = await ouvrir(await contexte(390), "/e/ecole/files?dossier=espace");
  await p.tap("[data-sheet-open=sheet-fichiers]");
  await p.waitForSelector("#sheet-fichiers[open]");
  const nom = `Compte rendu du ${"très ".repeat(12)}long TP.md`;
  await p.setInputFiles("#sheet-fichiers [data-upload-input]", [f(nom, "1")]);
  await p.waitForSelector(".upload-bilan");
  await p.tap("[data-sheet-open=sheet-fichiers]");
  await p.setInputFiles("#sheet-fichiers [data-upload-input]", [f(nom, "2")]);
  await p.waitForSelector("dialog.meme-nom[open]");
  await p.waitForTimeout(600);
  const coupes = await p.evaluate(() =>
    [...document.querySelectorAll(".meme-nom b, .meme-nom .ios-n, .meme-nom .ios-s, .meme-nom .sheet-head")]
      .filter((e) => e.scrollWidth > e.clientWidth + 1)
      .map((e) => e.textContent),
  );
  assert.deepEqual(coupes, [], "rien de coupé dans la question");
  for (const b of await p.locator(".meme-nom button").all()) assert.ok((await b.boundingBox()).height >= 44, "44 px au doigt");
  await p.tap(".meme-nom button[value=garder]");
  await p.waitForFunction(() => !document.querySelector(".meme-nom") && document.querySelector(".upload-bilan"));
  const large = await p.evaluate(() => [innerWidth, document.documentElement.scrollWidth]);
  assert.ok(large[0] <= 390 && large[1] <= 390, `pas de défilement horizontal ${large}`);

  // ---- Une image abîmée : une phrase, pas l'icône cassée du navigateur.
  const large2 = await contexte(1280);
  const i = await ouvrir(large2, "/e/ecole/files");
  await envoyer(i, { name: "abimee.jpg", mimeType: "image/jpeg", buffer: Buffer.from([0xff, 0xd8, 0xff, 0xe0, 1, 2, 3]) });
  await i.waitForSelector(".upload-bilan");
  await i.goto(`${s.base}/e/ecole/files`);
  await i.goto(`${s.base}${await i.locator('a[href*="/files/"]', { hasText: "abimee" }).first().getAttribute("href")}`);
  await i.locator(".file-preview", { hasText: "Aperçu impossible" }).waitFor();
  assert.equal(await i.locator(".file-preview > img").isVisible(), false);
  await large2.close();

  assert.deepEqual(erreurs, []);
  console.log("depot-md : tout est bon");
} finally {
  await s.arreter();
}
if (process.env.HTML) for (const nom of process.env.HTML.split(",")) console.log(`=== PAGE ${nom}\n${pages[nom]}`);
if (process.env.HTML) console.log("=== PAGE fin");
