// Accueil sur téléphone (étape 3 de la refonte iOS), dans un vrai navigateur et contre le vrai dashu : les widgets
// sont des sections de listes groupées, dans l'ordre choisi par le compte ; la case d'une tâche (44 px) coche par la
// même route htmx, avec le jeton CSRF ; « Modifier » rend la grille ; le bureau garde sa grille. Un test d'intégration
// ne voit ni le CSS ni app.js.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/accueil-ios.mjs <binaire dashu> [port]
// Le CSS et le JS sont lus dans static/ (DASHU_STATIC_DIR) : pas de recompilation après un changement du front.
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";

const [bin, port = "3982"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
try {
  const aCocher = await s.api("POST", "/tasks", { title: "Rendre le dossier E5", space: "perso" });
  await s.api("POST", "/tasks", { title: "Réviser le contrôle de réseaux", space: "perso" });
  for (const titre of ["Réseaux : les VLAN", "Maths : probabilités"]) await s.api("POST", "/notes", { title: titre, body_md: "Un texte", space: "perso" });

  const contexte = (largeur) =>
    s.nav.newContext({ viewport: { width: largeur, height: 844 }, storageState: s.etat, bypassCSP: true, hasTouch: largeur < 600, isMobile: largeur < 600 });
  const calme = ".splash { display: none !important; } *, *::before, *::after { animation-duration: 0s !important; transition-duration: 0s !important; }";
  const erreurs = [];
  const ouvrir = async (ctx) => {
    const p = await ctx.newPage();
    p.on("pageerror", (e) => erreurs.push(String(e)));
    await p.goto(`${s.base}/e/perso/`);
    await p.addStyleTag({ content: calme });
    await p.waitForFunction(() => !document.querySelector(".dw .skeleton"), null, { timeout: 10000 });
    return p;
  };
  const visible = (p, sel) => p.locator(sel).first().isVisible();
  // textContent : innerText rendrait les petites capitales du CSS.
  const titres = (p) => p.locator(".dw .card-head h2").evaluateAll((l) => l.map((e) => e.textContent.trim()));

  // ---- Téléphone : un ordre à soi (pas celui par défaut), enregistré comme le fait « Modifier ».
  const tel = await contexte(390);
  let p = await ouvrir(tel);
  const csrf = await p.evaluate(() => JSON.parse(document.querySelector("#app").getAttribute("hx-headers")));
  const envoi = await p.evaluate(
    async (h) => (await fetch("/dashboard/layout", { method: "POST", headers: h, body: new URLSearchParams({ layout: "notes:2x1,tasks:2x2,courses:2x1" }) })).status,
    csrf,
  );
  assert.equal(envoi, 204);
  await p.reload();
  await p.addStyleTag({ content: calme });
  await p.waitForFunction(() => !document.querySelector(".dw .skeleton"), null, { timeout: 10000 });

  assert.equal((await p.locator(".ios-title, .dash-ios-title").first().innerText()).trim(), "Accueil");
  assert.equal(await visible(p, "[data-clock]"), false, "l'heure est dans la barre d'état de l'iPhone");
  // Le `.page-head` des Notes (cachée sous 861 px) ne doit pas cacher celui de l'Accueil (ni celui des autres pages) :
  // « Modifier » et le titre en dépendent.
  assert.ok(await visible(p, ".dash-head h1"), "le titre de l'Accueil est visible");
  assert.ok(await visible(p, "[data-dash-edit]"), "« Modifier » est visible");
  await p.goto(`${s.base}/e/perso/files`);
  assert.ok(await visible(p, ".page-head h1"), "le titre d'une autre page est visible");
  await p.goto(`${s.base}/e/perso/`);
  await p.addStyleTag({ content: calme });
  await p.waitForFunction(() => !document.querySelector(".dw .skeleton"), null, { timeout: 10000 });
  assert.deepEqual(await titres(p), ["Notes", "Tâches du jour", "Prochain événement"], "l'ordre du compte");
  // Empilées l'une sous l'autre, chacune dans un bloc arrondi (et plus dans la grille).
  assert.equal(await p.locator(".bento").evaluate((e) => getComputedStyle(e).display), "block");
  const boites = await p.locator(".dw").evaluateAll((l) => l.map((e) => e.getBoundingClientRect()));
  for (let i = 1; i < boites.length; i++) assert.ok(boites[i].top >= boites[i - 1].bottom - 1, "sections empilées");
  assert.ok(boites.every((b) => b.width <= 390 && b.left >= 0), "pleine largeur, sans débordement");
  assert.equal(await p.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0, "pas de défilement horizontal");
  assert.equal(await p.locator("#w-notes").evaluate((e) => getComputedStyle(e).borderTopLeftRadius), "14px");
  assert.equal(await p.locator("#w-notes .note-links li").count(), 2, "les notes récentes, en lignes");
  const ligne = await p.locator("#w-notes .note-links a").first().boundingBox();
  assert.ok(ligne.height >= 44, `ligne d'au moins 44 px : ${ligne.height}`);

  // Décision de Rémi : Déplacer et Supprimer ne sont pas sur le téléphone (ils restent dans la page Tâches).
  const boutonsTache = ".task .task-move, .task .task-delete";
  assert.ok((await p.locator(boutonsTache).count()) >= 4, "les boutons sont dans le HTML");
  assert.equal(await p.locator(boutonsTache).evaluateAll((l) => l.filter((e) => e.getBoundingClientRect().width > 0).length), 0, "mais pas affichés");

  // ---- La case d'une tâche : 44 px, même route (hx-post + CSRF), la tâche est faite pour de bon.
  const tache = p.locator(".task", { hasText: "Rendre le dossier E5" });
  const case_ = tache.locator(".check");
  const t = await case_.boundingBox();
  assert.ok(t.width >= 44 && t.height >= 44, `case de 44 pt : ${t.width}×${t.height}`);
  assert.equal(await case_.getAttribute("aria-checked"), "false");
  await case_.tap();
  // atelier.js coche tout de suite ; le compteur vient de la réponse du serveur (le fragment remplacé).
  await p.waitForFunction(() => /^1 sur 2/.test(document.querySelector("#w-tasks .widget-count")?.textContent.trim() ?? ""), null, { timeout: 8000 });
  const faite = (await s.api("GET", "/tasks?status=done")).find((x) => x.id === aCocher.id);
  assert.ok(faite, "la tâche est cochée côté serveur");

  // ---- « Modifier » : la grille d'avant (outils de disposition), « Terminé » rend les sections.
  await p.tap("[data-dash-edit]");
  await p.waitForSelector(".dash.editing");
  await p.waitForFunction(() => !document.querySelector(".dw .skeleton"));
  assert.equal(await p.locator(".bento").evaluate((e) => getComputedStyle(e).display), "grid");
  assert.ok(await visible(p, ".dw-tools"));
  assert.ok(await visible(p, "[data-dash-done]"));
  await p.tap("[data-dash-done]");
  await p.waitForFunction(() => !document.querySelector(".dash.editing"));
  await p.waitForFunction(() => !document.querySelector(".dw .skeleton"));
  assert.equal(await p.locator(".bento").evaluate((e) => getComputedStyle(e).display), "block");
  assert.deepEqual(await titres(p), ["Notes", "Tâches du jour", "Prochain événement"]);
  await tel.close();

  // ---- Bureau : la grille, l'heure et la date en titre, rien de neuf.
  const bureau = await contexte(1280);
  const b = await ouvrir(bureau);
  assert.equal(await b.locator(".bento").evaluate((e) => getComputedStyle(e).display), "grid");
  assert.equal(await visible(b, ".dash-ios-title"), false);
  assert.ok(await visible(b, "[data-clock]"));
  assert.ok((await b.locator(".task .task-move, .task .task-delete").evaluateAll((l) => l.filter((e) => getComputedStyle(e).display !== "none").length)) >= 4, "Déplacer et Supprimer restent sur ordinateur");
  assert.ok(await b.locator(".dw").first().evaluate((e) => getComputedStyle(e).borderTopWidth === "1px"), "les widgets restent des cartes");
  assert.equal((await b.locator(".dash-head h1").innerText()).includes("Accueil"), false);
  // reloadBody (source: "#w-<type>") : au redimensionnement, chaque widget se recharge une fois. Sans `source`, htmx
  // lançait les requêtes depuis <body> et n'en gardait que la première et la dernière.
  const rechargements = [];
  b.on("request", (r) => /\/widgets\/[a-z-]+\?/.test(r.url()) && rechargements.push(new URL(r.url()).pathname));
  const nb = await b.locator(".dw").count();
  await b.setViewportSize({ width: 1100, height: 800 });
  await b.waitForTimeout(1500);
  assert.equal(rechargements.length, nb, `un rechargement par widget : ${rechargements}`);
  assert.equal(new Set(rechargements).size, nb, "chacun une seule fois");
  await bureau.close();

  assert.deepEqual(erreurs, [], "aucune erreur JavaScript");
  console.log("accueil-ios : OK");
} finally {
  await s.arreter();
}
