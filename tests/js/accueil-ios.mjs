// Accueil sur téléphone (étape 3 de la refonte iOS), dans un vrai navigateur et contre le vrai dashu : les widgets
// sont des sections de listes groupées, dans l'ordre choisi par le compte ; la case d'une tâche (44 px) coche par la
// même route htmx, avec le jeton CSRF ; « Modifier » rend la grille ; le bureau garde sa grille. Un test d'intégration
// ne voit ni le CSS ni app.js.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/accueil-ios.mjs <binaire dashu> [port]
// Le CSS et le JS sont lus dans static/ (DASHU_STATIC_DIR) : pas de recompilation après un changement du front.
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";
import { jourParis, paris, sql } from "./graines.mjs";

const [bin, port = "3982"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
try {
  const aCocher = await s.api("POST", "/tasks", { title: "Rendre le dossier E5", space: "perso" });
  await s.api("POST", "/tasks", { title: "Réviser le contrôle de réseaux", space: "perso" });
  for (const titre of ["Réseaux : les VLAN", "Maths : probabilités"]) await s.api("POST", "/notes", { title: titre, body_md: "Un texte", space: "perso" });

  // L'ordinateur a Tâches du jour (il n'est plus dans la disposition par défaut).
  await s.api("PUT", "/spaces/perso/dashboard", { layout: "tasks:2x2,notes:2x1" });

  const contexte = (largeur) =>
    s.nav.newContext({ viewport: { width: largeur, height: 844 }, storageState: s.etat, bypassCSP: true, hasTouch: largeur < 600, isMobile: largeur < 600 });
  const calme = ".splash { display: none !important; } *, *::before, *::after { animation-duration: 0s !important; transition-duration: 0s !important; }";
  const erreurs = [];
  const ouvrir = async (ctx) => {
    const p = await ctx.newPage();
    p.on("pageerror", (e) => erreurs.push(String(e)));
    await p.goto(`${s.base}/e/perso/`);
    await p.addStyleTag({ content: calme });
    await p.waitForFunction(() => ![...document.querySelectorAll(".skeleton")].some((e) => e.getClientRects().length), null, { timeout: 10000 });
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
    async (h) => (await fetch("/dashboard/layout", { method: "POST", headers: h, body: new URLSearchParams({ layout: "notes:2x1,tasks:2x2,courses:2x1", ecran: "tel" }) })).status,
    csrf,
  );
  assert.equal(envoi, 204);
  await p.reload();
  await p.addStyleTag({ content: calme });
  await p.waitForFunction(() => ![...document.querySelectorAll(".skeleton")].some((e) => e.getClientRects().length), null, { timeout: 10000 });

  assert.match((await p.locator(".dash-ios-date").innerText()).trim(), /\d/, "la date est le titre");
  assert.equal(await p.locator(".mnav-t span").evaluate((e) => e.scrollWidth > e.clientWidth), false, "la date de l'en-tête est entière");
  assert.equal(await visible(p, "#jour"), false, "des widgets réglés : pas d'« Aujourd'hui »");
  // Le `.page-head` des Notes (cachée sous 861 px) ne doit pas cacher celui de l'Accueil (ni celui des autres pages) :
  // « Terminé » et le titre en dépendent.
  assert.equal(await visible(p, ".dash-head h1"), false, "le titre du bureau est caché : l'en-tête de verre le remplace");
  assert.ok(await visible(p, ".dash-ios-date"), "le titre de l'Accueil est visible");
  assert.ok(await visible(p, ".dash-ios-edit"), "« Modifier » est visible");
  assert.equal(await visible(p, "[data-dash-done]"), false, "« Terminé » ne l'est pas hors du mode");
  assert.equal(await visible(p, ".dash-ios-add"), false, "le « + » n'est que dans le mode");
  await p.goto(`${s.base}/e/perso/files`);
  assert.ok(await visible(p, ".mnav-t h1"), "le titre d'une autre page est visible");
  await p.goto(`${s.base}/e/perso/`);
  await p.addStyleTag({ content: calme });
  await p.waitForFunction(() => ![...document.querySelectorAll(".skeleton")].some((e) => e.getClientRects().length), null, { timeout: 10000 });
  assert.deepEqual(await titres(p), ["Dernières notes", "Tâches du jour", "Prochain événement"], "l'ordre du compte");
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

  // ---- « Modifier » : « − », poignée, « Terminé » ; « + » ouvre le catalogue (une feuille) ; l'ordre se règle et s'enregistre.
  await p.tap(".dash-ios-edit");
  await p.waitForSelector(".dash.editing");
  await p.waitForFunction(() => scrollY === 0, null, { timeout: 3000 }); // le bouton est en bas de page : on commence en haut
  await p.waitForFunction(() => ![...document.querySelectorAll(".skeleton")].some((e) => e.getClientRects().length));
  assert.equal(await visible(p, ".dash-ios-edit"), false, "« Modifier » laisse la place à « Terminé »");
  assert.ok(await visible(p, "[data-dash-done]"), "« Terminé »");
  await p.waitForSelector(".dash-ios-add button", { state: "visible" }); // il revient avec la barre, une fois en haut
  const carte = p.locator(".dw").first();
  const moins = carte.locator('[data-dw="remove"]');
  const m = await moins.boundingBox();
  assert.ok(Math.abs(m.width - 28) < 1 && Math.abs(m.height - 28) < 1, `« − » rond de 28 pt : ${m.width}×${m.height}`);
  // Sa zone tactile fait 44 pt (le ::after déborde de 8 pt) : un toucher à 7 pt du bord le rejoint.
  assert.equal(await p.evaluate(([x, y]) => document.elementFromPoint(x, y)?.closest('[data-dw="remove"]') !== null, [m.x - 7, m.y + 14]), true, "zone tactile de 44 pt");
  const poignee = await carte.locator('[data-dw="move"]').boundingBox();
  assert.ok(poignee.width >= 44 && poignee.height >= 44, `poignée de 44 pt : ${poignee.width}×${poignee.height}`);
  assert.equal(await visible(p, ".dw-size"), false, "les tailles ne sont pas sur le téléphone");
  // Contraste : le corps d'un widget n'est plus à 0,6 d'opacité (2,6:1) ; le titre est en pleine couleur.
  assert.equal(await p.locator(".dw .widget-body").first().evaluate((e) => getComputedStyle(e).opacity), "1");
  assert.equal(await p.locator(".bento").evaluate((e) => getComputedStyle(e).display), "block");
  const avant = await titres(p);
  // La poignée au clavier : ↓ descend le premier widget d'un cran, et l'ordre part au serveur.
  await carte.locator('[data-dw="move"]').focus();
  await p.keyboard.press("ArrowDown");
  const apres = await titres(p);
  assert.deepEqual(apres, [avant[1], avant[0], avant[2]], "le widget a descendu d'un cran");
  await p.waitForTimeout(600);
  // Au pointeur : tirée au-dessus du milieu du voisin (la poignée est à droite), la carte passe devant ; un serveur
  // qui refuse se dit dans un message.
  const tirer = async () => {
    const [haut, bas] = [await p.locator(".dw").nth(0).boundingBox(), await p.locator('.dw [data-dw="move"]').nth(1).boundingBox()];
    await p.mouse.move(bas.x + 22, bas.y + 22);
    await p.mouse.down();
    await p.mouse.move(bas.x + 22, haut.y + haut.height * 0.3, { steps: 6 });
    await p.mouse.up();
  };
  await p.evaluate(() => scrollTo(0, 0));
  await p.route("**/dashboard/layout", (route) => route.fulfill({ status: 500 }));
  await tirer();
  assert.deepEqual(await titres(p), avant, "la carte tirée passe devant sa voisine");
  await p.waitForSelector(".toast:has-text('Pas enregistré')");
  await p.unroute("**/dashboard/layout");
  await tirer();
  assert.deepEqual(await titres(p), apres);
  await p.waitForTimeout(600);
  // « + » : la feuille du catalogue ; un widget déjà là n'y propose plus ses tailles.
  await p.tap(".dash-ios-add button");
  await p.waitForSelector(".dash-catalog[open]");
  const feuille = await p.locator(".dash-catalog").boundingBox();
  assert.ok(feuille.x === 0 && feuille.width === 390 && Math.round(feuille.y + feuille.height) === 844, `feuille collée en bas : ${JSON.stringify(feuille)}`);
  const pris = await p.locator(".dash-option:not(.is-used)").count();
  assert.ok(pris > 0, "il reste un widget à ajouter");
  const bouton = p.locator(".dash-option:not(.is-used) [data-dash-pick]").first();
  assert.ok((await bouton.boundingBox()).height >= 44, "tailles de 44 pt");
  const choisi = await bouton.getAttribute("data-kind");
  await bouton.tap();
  await p.waitForFunction((k) => document.querySelector(`.dw[data-kind="${k}"]`), choisi);
  assert.equal(await p.locator(".dash-catalog[open]").count(), 0, "la feuille se ferme");
  // « − » retire un widget (le serveur garde la disposition réduite).
  const avantRetrait = await p.locator(".dw").count();
  await p.locator('.dw[data-kind="' + choisi + '"] [data-dw="remove"]').tap();
  await p.waitForFunction((n) => document.querySelectorAll(".dw").length === n - 1, avantRetrait);
  await p.tap("[data-dash-done]");
  await p.waitForFunction(() => !document.querySelector(".dash.editing"));
  await p.waitForFunction(() => ![...document.querySelectorAll(".skeleton")].some((e) => e.getClientRects().length));
  assert.equal(await p.locator(".bento").evaluate((e) => getComputedStyle(e).display), "block");
  assert.deepEqual(await titres(p), apres, "l'ordre choisi est gardé, le widget ajouté puis retiré a disparu");
  await p.reload();
  await p.waitForFunction(() => ![...document.querySelectorAll(".skeleton")].some((e) => e.getClientRects().length), null, { timeout: 10000 });
  assert.deepEqual(await titres(p), apres, "enregistré côté serveur");
  // ---- « Revenir à Aujourd'hui » : la journée reprend la place des widgets, et l'ordinateur n'a pas bougé.
  await p.goto(`${s.base}/e/perso/`);
  await p.waitForSelector('.bento[data-ecran="tel"]');
  await p.tap(".dash-ios-edit");
  p.once("dialog", (d) => d.accept());
  await p.locator("[data-dash-reset]").tap();
  await p.waitForSelector("#jour .jour-tete");
  assert.equal(await visible(p, ".bento"), false);

  // ---- La journée : le cours en tête n'est pas redit, ce qui est fini se replie, chaque ligne tient sur deux lignes.
  const long = "Administration des systèmes et des réseaux informatiques de l'entreprise";
  for (const [title, location] of [["Bloc 2", "Labo 3"], [long, "Bâtiment des sciences, amphithéâtre Marguerite-Perey"]])
    await s.api("POST", "/events", { title, location, date: jourParis(0), start: "00:00", end: "23:59", space: "ecole" });
  const fini = Math.floor(Date.now() / 1000);
  sql(s.dir, `INSERT INTO events (user_id, space_id, title, location, starts_at, ends_at, all_day, created_at, updated_at)
    VALUES ((SELECT id FROM users LIMIT 1), (SELECT id FROM spaces WHERE slug = 'ecole'), 'Oral blanc', '', ${paris(-1, 23)}, ${fini}, 0, 0, 0);`);
  await p.goto(`${s.base}/e/perso/`);
  await p.addStyleTag({ content: calme });
  await p.waitForSelector("#jour .jour-finis");
  const noms = await p.locator("#jour .jour-tete h2, #jour .jour-lien").evaluateAll((l) => l.map((e) => e.textContent.trim()));
  assert.deepEqual([...noms].sort(), [long, "Bloc 2", "Oral blanc"].sort(), "chaque chose une seule fois");
  const suite = await p.locator(".jour-ligne").first().boundingBox();
  assert.ok(suite.height >= 44 && suite.height <= 60, `deux lignes de texte : ${suite.height}`);
  assert.equal(await p.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0, "un nom long ne déborde pas");
  const pli = p.locator(".jour-finis > summary");
  assert.equal((await pli.innerText()).trim(), "1 événement terminé");
  assert.ok((await pli.boundingBox()).height >= 44, "le pli se touche");
  assert.equal(await visible(p, ".jour-finis .jour-ligne"), false, "replié");
  await pli.tap();
  assert.ok(await visible(p, ".jour-finis .jour-ligne"), "déplié au doigt");
  await pli.focus();
  await p.keyboard.press("Enter");
  assert.equal(await visible(p, ".jour-finis .jour-ligne"), false, "replié au clavier");
  // En fin de page, « Note rapide » ne couvre rien.
  await p.evaluate(() => scrollTo(0, document.documentElement.scrollHeight));
  const bas = await p.locator(".dash-ios-edit").boundingBox();
  const rapide = await p.locator(".gbtn-note").boundingBox();
  assert.ok(bas.height >= 44 && bas.y + bas.height <= rapide.y, `« Modifier l'Accueil » au-dessus de « Note rapide » : ${JSON.stringify([bas, rapide])}`);
  await tel.close();

  // ---- Bureau : la grille, la date en titre et la semaine.
  const bureau = await contexte(1280);
  const b = await ouvrir(bureau);
  assert.equal(await visible(b, ".dash-ios-edit"), false, "« Modifier l'Accueil » du bas : téléphone seulement");
  assert.equal(await b.locator(".bento").evaluate((e) => getComputedStyle(e).display), "grid");
  assert.equal(await visible(b, ".dash-ios-title"), false);
  assert.ok(await visible(b, ".dash-head .semaine .courbe-trait"), "la semaine en tête");
  assert.ok((await b.locator(".task .task-move, .task .task-delete").evaluateAll((l) => l.filter((e) => getComputedStyle(e).display !== "none").length)) >= 4, "Déplacer et Supprimer restent sur ordinateur");
  assert.ok(await b.locator(".dw").first().evaluate((e) => getComputedStyle(e).borderTopWidth === "1px"), "les widgets restent des cartes");
  assert.equal((await b.locator(".dash-head h1").innerText()).includes("Accueil"), false);
  // Dernières notes : le nom, puis la date dessous.
  const note = await b.locator("#w-notes .note-links a").first().evaluate((a) => [a.querySelector(".note-link-title"), a.querySelector(".row-date")].map((e) => e.getBoundingClientRect()).map((r) => [r.top, r.bottom]));
  assert.ok(note[1][0] >= note[0][1] - 1, `deux niveaux : ${JSON.stringify(note)}`);
  // L'île : la bande de papier est derrière elle, et ne reçoit aucun clic.
  assert.deepEqual(await b.evaluate(() => { const s = getComputedStyle(document.querySelector("#app"), "::after"); return [s.position, s.pointerEvents, Number(s.zIndex) < Number(getComputedStyle(document.querySelector(".island")).zIndex)]; }), ["sticky", "none", true]);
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
