// Le rail du jour (ordinateur), dans un vrai navigateur et contre le vrai dashu : J l'ouvre et le replie, le choix
// est gardé ; J ne joue pas dans l'éditeur, Échap puis J oui ; ouvert par-dessus la page, le focus y entre et Échap le
// rend au bouton ; le survol de la bande ; cocher une tâche ; rien ne déborde ; le téléphone ne le demande pas.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/rail.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";
import { jourParis } from "./graines.mjs";

const [bin, port = "3989"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
try {
  const jour = jourParis;
  await s.api("POST", "/events", { title: "Bloc 2", date: jour(0), start: "00:00", end: "23:59", location: "B112", space: "ecole" });
  for (const [title, d] of [["Fiche E5", -1], ["TP SQL", 0], ["Exposé", 1]]) await s.api("POST", "/tasks", { title, space: "ecole", due_date: jour(d) });
  const note = await s.api("POST", "/notes", { title: "Fiches", body_md: "Un texte", space: "ecole" });

  const erreurs = [];
  const demandes = [];
  const ouvrir = async (largeur, chemin, attendre = true) => {
    const ctx = await s.nav.newContext({ viewport: { width: largeur, height: 800 }, storageState: s.etat, reducedMotion: "reduce" });
    const p = await ctx.newPage();
    p.on("pageerror", (e) => erreurs.push(String(e)));
    p.on("request", (r) => r.url().includes("/widgets/aujourdhui") && demandes.push(r.url()));
    await p.goto(`${s.base}${chemin}`);
    if (attendre) await charge(p);
    return p;
  };
  const charge = (p) => p.waitForSelector("#rail-corps[data-recharge]", { state: "attached" });
  const panneau = (p) => p.locator("#rail-panneau").isVisible();
  const deplie = (p) => p.getAttribute("#rail-btn", "aria-expanded");
  const focus = (p) => p.evaluate(() => document.activeElement?.id ?? "");
  const zoom = (p) => p.evaluate(() => parseFloat(getComputedStyle(document.querySelector("#app")).getPropertyValue("--zoom")));
  // Dans les pixels de la mise en page : l'écran les montre à la taille de l'interface.
  const largeurDuRail = async (p) => Math.round((await p.evaluate(() => document.querySelector("#rail").getBoundingClientRect().width)) / (await zoom(p)));
  const sansDebord = async (p, ou) => assert.ok(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `débordement : ${ou}`);

  // ---- 1280 px : il pousse la page ; J le replie, et le choix reste après un rechargement.
  let p = await ouvrir(1280, "/e/ecole/");
  assert.ok(await panneau(p), "ouvert au départ");
  assert.equal(await deplie(p), "true");
  assert.equal(await largeurDuRail(p), 320);
  await sansDebord(p, "Accueil ouvert");
  const garde = p.waitForResponse((r) => r.url().endsWith("/settings/rail"));
  await p.keyboard.press("j");
  assert.equal((await garde).status(), 204);
  assert.equal(await panneau(p), false);
  assert.equal(await deplie(p), "false");
  assert.equal(await largeurDuRail(p), 44);
  await sansDebord(p, "Accueil replié");
  await p.reload();
  await charge(p);
  assert.equal(await panneau(p), false, "le choix est gardé");
  const nom = await p.locator("#rail-btn").evaluate((b) =>
    b
      .getAttribute("aria-labelledby")
      .split(" ")
      .map((id) => document.getElementById(id)?.textContent)
      .join(" "),
  );
  assert.deepEqual(await p.locator(".rail-bref").allInnerTexts().then((t) => t.map((x) => x.replace(/\s+/g, " "))), ["Fin 23:59", "Retard 2"]);
  assert.match(nom, /Bloc 2, en cours jusqu'à 23:59\. 2 tâches à faire/);

  // Le survol de la bande l'ouvre par-dessus, sans prendre le focus ; il se referme en partant.
  await p.mouse.move(1260, 400);
  await p.waitForSelector("#rail-panneau", { state: "visible" });
  assert.equal(await focus(p), "");
  await sansDebord(p, "survol");
  await p.mouse.move(400, 400);
  await p.waitForSelector("#rail-panneau", { state: "hidden" });

  // ---- L'éditeur : J s'écrit, Échap puis J ouvre.
  await p.goto(`${s.base}/e/ecole/notes/${note.id}`);
  await charge(p);
  await p.click(".ProseMirror");
  await p.keyboard.press("j");
  assert.equal(await panneau(p), false, "J ne fait rien dans l'éditeur");
  assert.match(await p.locator(".ProseMirror").innerText(), /j/);
  await p.keyboard.press("Escape");
  await p.keyboard.press("j");
  assert.ok(await panneau(p), "Échap puis J");
  await sansDebord(p, "note");
  // Le rail se recharge seul pendant que la session est finie : on ne quitte pas la note, et le rail reste.
  await p.route("**/widgets/aujourdhui*", (r) => r.fulfill({ status: 401, headers: { "HX-Redirect": "/login" }, body: "" }));
  const refus = p.waitForResponse((r) => r.url().includes("/widgets/aujourdhui"));
  await p.evaluate(() => window.htmx.trigger("#rail-maj", "rail:maj"));
  assert.equal((await refus).status(), 401);
  await p.waitForTimeout(300);
  assert.match(p.url(), /\/notes\/\d+$/, "session finie : la note reste ouverte");
  assert.ok(await p.locator("#rail-corps[data-recharge]").count(), "le rail reste");
  await p.unroute("**/widgets/aujourdhui*");

  // ---- Agenda à 1280 px : par-dessus la page, focus dedans, Échap le rend au bouton ; rien n'est enregistré.
  await p.goto(`${s.base}/e/ecole/calendar`);
  await charge(p);
  assert.equal(await panneau(p), false, "replié sous 1440 px");
  await p.keyboard.press("j");
  assert.ok(await panneau(p));
  assert.equal(await focus(p), "rail-panneau");
  assert.equal(await deplie(p), "true");
  await sansDebord(p, "Agenda, rail par-dessus");
  await p.keyboard.press("Escape");
  assert.equal(await panneau(p), false);
  assert.equal(await focus(p), "rail-btn");
  assert.equal(await deplie(p), "false");
  await p.context().close();

  // ---- 1440 px : il pousse aussi l'Agenda. Cocher met à jour la section et le nombre, sans recharger la page.
  p = await ouvrir(1440, "/e/ecole/calendar");
  assert.ok(await panneau(p));
  assert.equal(await largeurDuRail(p), 344);
  await p.click(`#rail-taches .check[aria-label^="Fiche E5"]`);
  await p.waitForFunction(() => !document.querySelector("#rail-taches").textContent.includes("Fiche E5"));
  assert.equal(await p.locator("#rail-n-dit").textContent(), "1 tâche à faire");
  await sansDebord(p, "Agenda 1440");
  await p.context().close();

  // ---- Une grille réglée avec « Tâches du jour » : cocher dans le widget met le rail à jour, et l'inverse.
  await s.api("PUT", "/spaces/ecole/dashboard", { layout: "tasks:2x2" });
  p = await ouvrir(1440, "/e/ecole/");
  await p.click('#w-tasks .check[aria-label="TP SQL"]');
  await p.waitForSelector('#rail-taches .check[aria-label^="TP SQL"][aria-checked="true"]', { state: "attached" });
  if (!(await panneau(p))) await p.keyboard.press("j");
  await p.click('#rail-taches .check[aria-label^="TP SQL"]');
  await p.waitForSelector('#w-tasks .check[aria-label="TP SQL"][aria-checked="false"]');
  await p.context().close();

  // ---- Très grands écrans : un palier de zoom par largeur (dès 1 680, 1 920 et 2 400 px), pour chacune des trois
  // tailles (Petite 80 %, Normale 90 %, Grande 100 % sur ordinateur), la page grandit d'autant, et l'île reste au milieu.
  for (const [largeur, petite, attendu, grande] of [[1600, 0.8, 0.9, 1], [1679, 0.8, 0.9, 1], [1680, 0.88, 0.99, 1.1], [1920, 0.92, 1.035, 1.15], [2560, 1.2, 1.35, 1.5]]) {
    p = await ouvrir(largeur, "/e/ecole/");
    assert.equal(await zoom(p), attendu, `zoom à ${largeur} px`);
    assert.equal(await p.evaluate(() => Math.round(document.querySelector("#sidebar").getBoundingClientRect().width)), Math.round(240 * attendu), "la page grandit vraiment");
    const ile = await p.evaluate(() => { const b = document.querySelector(".island").getBoundingClientRect(); return (b.left + b.right) / 2 - innerWidth / 2; });
    assert.ok(Math.abs(ile) <= 1, `l'île est centrée sur l'écran à ${largeur} px (${ile})`);
    await sansDebord(p, `Accueil ${largeur}`);
    for (const [taille, vaut] of [["small", petite], ["large", grande]]) {
      await p.evaluate((t) => document.querySelector("#app").setAttribute("data-size", t), taille);
      assert.equal(await zoom(p), vaut, `${taille} à ${largeur} px`);
      await sansDebord(p, `Accueil ${largeur}, ${taille}`);
    }
    const [bx, hx] = await p.evaluate(() => { const r = document.querySelector("#rail").getBoundingClientRect(), i = document.querySelector(".island").getBoundingClientRect(); return [r.left - i.right, innerWidth - r.right]; });
    assert.ok(bx >= 0 && hx >= 0, "l'île ne passe pas sous le rail");
    await p.context().close();
  }

  // ---- Téléphone : rien, et aucune demande de plus.
  demandes.length = 0;
  p = await ouvrir(390, "/e/ecole/files?type=notes", false);
  await p.waitForLoadState("networkidle");
  assert.equal(await p.locator("#rail").isVisible(), false);
  assert.deepEqual(demandes, []);
  await p.keyboard.press("j");
  assert.equal(await p.getAttribute("#app", "data-rail"), "ouvert", "J ne joue pas sans rail");
  await p.context().close();

  // ---- L'Aide n'a pas de rail : la fenêtre qui s'élargit n'y casse rien.
  p = await ouvrir(1100, "/aide", false);
  await p.waitForLoadState("networkidle");
  await p.setViewportSize({ width: 1280, height: 800 });
  await p.waitForTimeout(300);
  await p.context().close();

  assert.deepEqual(erreurs, []);
  console.log("rail : ok");
} finally {
  await s.arreter();
}
