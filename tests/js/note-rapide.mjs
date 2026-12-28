// « Note rapide » (SPEC, « Note rapide »), dans un vrai navigateur et contre le vrai dashu : curseur dans le texte, note
// rangée pendant la frappe sans perdre un caractère, note vide effacée à la fermeture (et seulement elle), message sans
// réseau, pilule du téléphone entière.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/note-rapide.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";

const [bin, port = "3994"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
const pages = {};
const erreurs = [];
let etape = "";
try {
  const attendre = (ms) => new Promise((r) => setTimeout(r, ms));
  const contexte = (l) => s.nav.newContext({ viewport: { width: l, height: 844 }, storageState: s.etat, hasTouch: l < 600, isMobile: l < 600 });
  const ouvrir = async (ctx, chemin) => {
    const p = await ctx.newPage();
    // Deux pages coup sur coup : le navigateur saute l'animation de la première et le signale, rien de plus.
    p.on("pageerror", (e) => /Transition was skipped/.test(e) || erreurs.push(`${etape} : ${e}`));
    await p.goto(`${s.base}${chemin}`);
    await p.waitForSelector(".splash", { state: "detached", timeout: 8000 }).catch(() => {});
    return p;
  };
  // Le HTML pour les captures : les cadres chargés, le texte de l'éditeur dans son champ.
  const photo = async (p, nom) => {
    await p.waitForFunction(() => ![...document.querySelectorAll("#main .skeleton")].some((e) => e.checkVisibility()), null, { timeout: 5000 }).catch(() => {});
    await p.evaluate(() => document.querySelectorAll("#main textarea").forEach((t) => (t.textContent = t.value)));
    pages[nom] = await p.content();
  };
  const editeur = async (p) => {
    await p.waitForURL(/\/notes\/\d+/);
    await p.waitForSelector(".ProseMirror");
    return Number(/\/notes\/(\d+)/.exec(p.url())[1]);
  };
  const dansLeTexte = (p) => p.evaluate(() => !!document.activeElement?.closest(".ProseMirror"));
  const note = (id) => s.api("GET", `/notes/${id}`).catch(() => null);
  const existe = async (id) => (await note(id)) !== null;
  const message = async (p) => (await p.locator(".toast").last().innerText()).replace(/\s+/g, " ").trim();
  const enregistree = (p) => p.waitForFunction(() => document.querySelector("#save-status")?.textContent.startsWith("Enregistré à"));

  const bureau = await contexte(1280);
  let p = await ouvrir(bureau, "/e/ecole/files?dossier=espace");
  await p.click("[popovertarget=pm-nouveau]");
  await p.click("#pm-nouveau [popovertarget=pm-new-folder]");
  await p.fill("#pm-new-folder input[name=name]", "Réseaux");
  await Promise.all([p.waitForNavigation(), p.click("#pm-new-folder button[type=submit]")]);

  etape = "touche N dans un dossier";
  await p.click(".tuiles a:has-text('Réseaux')");
  await p.waitForFunction(() => document.querySelector(".files-head h1")?.textContent.trim() === "Réseaux");
  const dossier = Number(new URL(p.url()).searchParams.get("dossier"));
  await p.keyboard.press("n");
  let id = await editeur(p);
  assert.ok(await dansLeTexte(p), "curseur dans le texte");
  assert.equal(await p.locator(".note-ou").count(), 0, "rien à demander dans un dossier");
  await p.keyboard.type("Sous-réseaux");
  assert.equal(await p.locator(".note-title").getAttribute("placeholder"), "Sous-réseaux", "la première ligne, en gris");
  // Un serveur lent : la page suivante a déjà pris le focus quand la fermeture répond.
  await p.route("**/fermer", async (route) => { await attendre(600); await route.continue(); });
  await p.click("[data-retour]");
  await p.waitForSelector(".file-list a:has-text('Sous-réseaux')");
  assert.equal(await message(p), "Note rangée dans École / Réseaux.");
  assert.ok(await p.evaluate((n) => document.activeElement?.pathname?.endsWith(`/notes/${n}`), id), "le focus sur la ligne de la note");
  await p.unroute("**/fermer");
  assert.deepEqual([(await note(id)).title, (await note(id)).folder], ["", dossier]);

  etape = "touche N avant que htmx ait vu la page";
  await p.goto(`${s.base}/e/perso/files?dossier=espace`);
  await p.evaluate(() => {
    const f = document.querySelector("#nav-tools [data-note-rapide]");
    f.outerHTML = f.outerHTML; // un formulaire que htmx ne connaît pas
    document.querySelector("#nav-tools [data-note-rapide] button").click();
  });
  id = await editeur(p);
  await s.api("DELETE", `/notes/${id}`);

  etape = "ranger pendant la frappe";
  await p.goto(`${s.base}/e/perso/files`);
  await p.keyboard.press("n");
  id = await editeur(p);
  assert.ok(await dansLeTexte(p));
  await photo(p, "question");
  const texte = Array.from({ length: 60 }, (_, i) => `mot${i}`).join(" ");
  const haut = () => p.evaluate(() => document.querySelector(".ProseMirror").getBoundingClientRect().top);
  const avant = await haut();
  // Le rangement est lent : la frappe continue avant, pendant et après la réponse.
  await p.route("**/folder", async (r) => {
    await attendre(700);
    await r.continue();
  });
  const frappe = p.keyboard.type(texte, { delay: 12 });
  await attendre(600);
  await p.evaluate(() => {
    window.sorties = 0;
    document.querySelector(".ProseMirror").addEventListener("blur", () => (window.sorties += 1));
  });
  const boite = await p.locator(".note-ou .chip:has-text('École')").first().boundingBox();
  await p.mouse.click(boite.x + boite.width / 2, boite.y + boite.height / 2);
  await p.waitForSelector(".note-ou", { state: "detached" });
  await frappe;
  assert.equal(await p.evaluate(() => window.sorties), 0, "le curseur n'a pas quitté le texte");
  assert.equal(await p.locator(".ProseMirror").innerText().then((t) => t.trim()), texte, "rien de perdu à l'écran");
  assert.ok(Math.abs((await haut()) - avant) < 0.5, "le texte n'a pas bougé"); // à 90 %, l'arrondi varie d'un 64e de pixel
  assert.match(await p.locator(".folder-chip").innerText(), /École/);
  await enregistree(p);
  let n = await note(id);
  assert.deepEqual([n.body_md.trim(), n.space, n.title], [texte, "ecole", ""], "rien de perdu en base");
  await p.unroute("**/folder");

  etape = "Autre dossier, pendant la frappe";
  await p.goto(`${s.base}/e/perso/files`);
  await p.keyboard.press("n");
  id = await editeur(p);
  await p.keyboard.type("Début");
  await p.click(".note-ou .chip:has-text('Autre dossier')");
  await p.click("#picker .dest:has-text('Réseaux')");
  await p.waitForSelector(".note-ou", { state: "detached" });
  assert.ok(await dansLeTexte(p), "le curseur revient dans le texte");
  await p.keyboard.type(" et suite");
  await enregistree(p);
  n = await note(id);
  assert.deepEqual([n.body_md.trim(), n.folder], ["Début et suite", dossier]);

  etape = "le dernier endroit, puis sans réponse";
  await p.goto(`${s.base}/e/perso/files`);
  await p.keyboard.press("n");
  id = await editeur(p);
  assert.deepEqual((await p.locator(".note-ou .chip").allInnerTexts()).map((t) => t.trim()).slice(0, 3), ["Perso", "École / Réseaux", "École"]);
  await photo(p, "dernier");
  await p.keyboard.type("Idée");
  await p.click("[data-retour]");
  await p.waitForSelector(".toast:has-text('Note gardée dans Perso.')");
  await photo(p, "gardee");
  await p.click(".toast button:has-text('Déplacer vers…')");
  await p.waitForSelector("#picker .dest:has-text('Réseaux')");
  await p.keyboard.press("Escape");
  assert.equal((await note(id)).body_md.trim(), "Idée");

  etape = "note vide, retour par la page";
  await p.goto(`${s.base}/e/perso/files`);
  await p.keyboard.press("n");
  id = await editeur(p);
  await p.click("[data-retour]");
  await p.waitForSelector(".toast");
  assert.equal(await message(p), "Note vide : rien n'a été gardé.");
  assert.equal(await existe(id), false);
  assert.equal(await p.locator(`.file-list a[href*="/notes/${id}"]`).count(), 0, "la liste ne la montre pas");
  await p.goBack();
  await attendre(500);
  assert.equal(await p.locator(".error-card").count(), 0, "le retour ne mène pas à une note effacée");

  etape = "note vide, retour du navigateur";
  await p.goto(`${s.base}/e/perso/files`);
  await p.keyboard.press("n");
  id = await editeur(p);
  await p.goBack();
  await p.waitForSelector(".toast:has-text('Note vide')");
  await attendre(400);
  assert.equal(await existe(id), false);
  assert.equal(await p.locator(`.file-list a[href*="/notes/${id}"]`).count(), 0);

  etape = "un mot tapé puis effacé";
  await p.keyboard.press("n");
  id = await editeur(p);
  await p.keyboard.type("a");
  await p.keyboard.press("Backspace");
  await p.click("[data-retour]");
  await p.waitForSelector(".toast");
  assert.ok(await existe(id), "gardée");
  await s.api("DELETE", `/notes/${id}`);

  for (const [par, partir] of [
    ["lien du menu", () => p.click('.nav a[data-tool="tasks"]')],
    ["« < »", () => p.click("[data-retour]")],
    ["retour du navigateur", () => p.goBack()],
  ]) {
    etape = `un mot tapé, fermée aussitôt : ${par}`;
    await p.goto(`${s.base}/e/perso/files`);
    await p.keyboard.press("n");
    id = await editeur(p);
    await p.keyboard.type("Vite");
    await partir();
    await p.waitForSelector(".toast");
    await attendre(1500);
    assert.equal((await note(id))?.body_md.trim(), "Vite", par);
  }

  etape = "un second onglet écrit sans réseau";
  await p.goto(`${s.base}/e/perso/files`);
  await p.keyboard.press("n");
  id = await editeur(p);
  const autre = await contexte(1280);
  const q = await ouvrir(autre, `/notes/${id}`);
  await q.waitForSelector(".ProseMirror");
  await autre.setOffline(true);
  await q.click(".ProseMirror");
  await q.keyboard.type("Hors ligne");
  await p.click("[data-retour]");
  await p.waitForSelector(".toast");
  assert.ok(await existe(id), "gardée : un texte est en route");
  await autre.setOffline(false);
  await enregistree(q);
  assert.equal((await note(id)).body_md.trim(), "Hors ligne");
  await autre.close();

  etape = "sans réseau, une note neuve garde son texte";
  await p.goto(`${s.base}/e/perso/files`);
  await p.keyboard.press("n");
  id = await editeur(p);
  await attendre(500);
  await bureau.setOffline(true);
  await p.keyboard.type("Coupure");
  await p.click("[data-retour]");
  await p.waitForSelector(".toast-error");
  assert.equal(await p.locator(".ProseMirror").innerText().then((t) => t.trim()), "Coupure", "la page et le texte restent");
  await bureau.setOffline(false);
  await enregistree(p);
  assert.equal((await note(id)).body_md.trim(), "Coupure");

  etape = "sans réseau, une note vide reste ouverte et utilisable";
  await p.goto(`${s.base}/e/perso/files`);
  await p.keyboard.press("n");
  id = await editeur(p);
  await attendre(500);
  await bureau.setOffline(true);
  await p.click("[data-retour]");
  await p.waitForSelector(".toast-error");
  await p.click(".ProseMirror");
  await p.keyboard.type("Encore là");
  await bureau.setOffline(false);
  await enregistree(p);
  assert.equal((await note(id)).body_md.trim(), "Encore là");
  await p.goto(`${s.base}/e/perso/`);
  await photo(p, "bureau");
  await bureau.close();

  etape = "téléphone";
  const tel = await contexte(390);
  p = await ouvrir(tel, "/e/perso/files");
  await photo(p, "fichiers");
  const entiere = async (quoi, large) => {
    const r = await p.evaluate(() => {
      const bouton = document.querySelector(".gbtn-note");
      const b = bouton.getBoundingClientRect();
      const mots = document.createRange();
      mots.selectNodeContents(bouton);
      const t = mots.getBoundingClientRect();
      const barre = document.querySelector(".tabbar").getBoundingClientRect();
      return { b: [b.left, b.right, b.bottom], t: [t.left, t.right], barre: barre.top, page: document.documentElement.scrollWidth };
    });
    assert.ok(r.b[0] >= 0 && r.b[1] <= large && r.t[0] >= r.b[0] && r.t[1] <= r.b[1] && r.b[2] <= r.barre && r.page <= large, `${quoi} : ${JSON.stringify(r)}`);
  };
  // Fichiers : un seul bouton, « + », et « Note rapide » en première ligne de sa feuille.
  assert.equal(await p.locator(".gbtn-note").count(), 0, "pas de second bouton dans Fichiers");
  const noteDansLaFeuille = async () => {
    await p.tap("[data-sheet-open=sheet-fichiers]");
    await p.waitForSelector("#sheet-fichiers[open]");
    const ligne = p.locator("#sheet-fichiers .ios-row").first();
    assert.equal((await ligne.innerText()).trim(), "Note rapide");
    await ligne.tap();
  };
  await p.goto(`${s.base}/e/perso/`);
  await entiere("390", 390);
  await p.setViewportSize({ width: 360, height: 780 });
  await entiere("360", 360);
  await p.setViewportSize({ width: 390, height: 844 });
  await p.evaluate(() => (document.querySelector(".app").dataset.size = "large"));
  await entiere("390 en 112 %", 390);
  await photo(p, "accueil");
  await p.tap("[data-dash-edit]:visible");
  assert.equal(await p.locator(".gbtn-note").isVisible(), false, "le coin est à « + » pendant la modification");

  etape = "téléphone, sans réseau";
  for (const chemin of ["/e/perso/files", "/e/perso/files?type=notes", "/e/perso/"]) {
    await p.goto(`${s.base}${chemin}`);
    await attendre(300);
    await tel.setOffline(true);
    if (chemin.includes("files")) await noteDansLaFeuille();
    else await p.tap("[data-note-rapide] button:visible");
    await p.waitForSelector(".toast-error");
    assert.equal(await message(p), "Pas de connexion pour l'instant : la note n'a pas été créée", chemin);
    await tel.setOffline(false);
  }

  etape = "téléphone, raccourci de la barre du bas sans réseau";
  await p.goto(`${s.base}/e/perso/tasks`);
  await p.evaluate(() => {
    const a = document.querySelector("#tabbar a").cloneNode(true);
    a.href = "/e/perso/notes/new";
    a.id = "essai";
    document.querySelector("#tabbar").prepend(a);
    window.htmx.process(a);
  });
  await tel.setOffline(true);
  await p.tap("#essai");
  await p.waitForSelector(".toast-error:has-text('la note n')");
  await tel.setOffline(false);

  etape = "téléphone, réseau qui ne répond pas";
  await p.goto(`${s.base}/e/perso/files`);
  const muet = (u) => u.pathname === "/notes" || u.pathname === "/e/perso/notes";
  await p.route(muet, () => {}); // ni réponse, ni échec
  await noteDansLaFeuille();
  await attendre(8000);
  console.log("réseau muet, après 8 s :", await p.locator(".toast").count(), "message");
  await p.waitForSelector(".toast-error:has-text('la note n')", { timeout: 5000 });
  await p.unroute(muet);

  etape = "téléphone, note neuve";
  await p.goto(`${s.base}/e/perso/files`);
  await noteDansLaFeuille();
  id = await editeur(p);
  assert.equal(await p.locator(".editor-page").getAttribute("data-mode"), "edition");
  await photo(p, "neuve");
  await p.tap(".note-ou .chip:has-text('Entreprise')");
  await p.waitForSelector(".note-ou", { state: "detached" });
  await p.keyboard.type("Une première ligne assez longue pour ne pas tenir dans le champ du titre");
  await enregistree(p);
  assert.equal((await note(id)).space, "entreprise");
  await photo(p, "rangee");
  assert.deepEqual(erreurs, []);
  console.log("note rapide : ok");
} catch (e) {
  console.log("ÉCHEC", etape, String(e.stack).slice(0, 1500), JSON.stringify(erreurs));
  process.exitCode = 1;
} finally {
  await s.arreter();
}
if (process.env.HTML) for (const nom of process.env.HTML.split(",")) console.log(`=== PAGE ${nom}\n${pages[nom]}`);
if (process.env.HTML) console.log("=== PAGE fin");
