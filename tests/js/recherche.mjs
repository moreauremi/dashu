// « Rechercher » (SPEC, « Recherche partout »), dans un vrai navigateur et contre le vrai dashu : un mot trouve
// partout, au clavier ; « / » cherche, « / » encore donne les commandes ; au téléphone, le champ fait 16 px au moins et rien ne dépasse.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/recherche.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";

const [bin, port = "3996"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
try {
  await s.api("POST", "/notes", { space: "ecole", title: "SQL : les jointures", body_md: "INNER JOIN garde les lignes des deux côtés. <b>jointure</b>" });
  await s.api("POST", "/tasks", { space: "perso", title: "Rendre le TP (jointures)" });
  const erreurs = [];
  const ouvrir = async (largeur, avant) => {
    const ctx = await s.nav.newContext({ viewport: { width: largeur, height: 844 }, storageState: s.etat, bypassCSP: true, hasTouch: largeur < 600, isMobile: largeur < 600 });
    const p = await ctx.newPage();
    p.on("pageerror", (e) => erreurs.push(String(e)));
    await avant?.(p);
    await p.goto(`${s.base}/e/perso/tasks`);
    await p.addStyleTag({ content: ".splash { display: none !important; }" });
    return p;
  };
  const champ = "#cmd-input";
  const lignes = (p) => p.locator("#cmd-list [role=option]");
  const texte = (p, sel) => p.locator(sel).evaluate((e) => e.textContent.replaceAll("\u00a0", " "));

  // ---- Ordinateur : le bouton, un mot, les flèches, Entrée
  let p = await ouvrir(1200);
  await p.click(".search-btn");
  assert.equal(await p.inputValue(champ), "", "le bouton ouvre la barre vide");
  await p.keyboard.type("JOINTURE");
  await lignes(p).nth(1).waitFor();
  assert.deepEqual(await p.locator("#cmd-list [role=group]").evaluateAll((l) => l.map((e) => e.getAttribute("aria-label"))), ["Notes", "Tâches"]);
  assert.equal(await p.locator("#cmd-list mark").first().textContent(), "jointures");
  assert.equal(await p.locator("#cmd-list b").count(), 0, "un extrait reste du texte");
  assert.match(await lignes(p).first().innerText(), /École/);
  assert.equal(await texte(p, "#cmd-live"), "Résultats pour « JOINTURE » : Notes 1, Tâches 1.");
  await p.keyboard.press("ArrowDown");
  assert.equal(await p.getAttribute(champ, "aria-activedescendant"), "cmd-opt-1");
  await p.keyboard.press("ArrowUp");
  await p.keyboard.press("Enter");
  await p.waitForURL(/\/notes\/\d+/);
  assert.equal(await p.evaluate(() => localStorage.getItem("dashu.commandes")), null, "une recherche ne va pas dans l'historique");

  // ---- « / » cherche ; « / » encore, les commandes ; un mot qui n'en est pas une se cherche, sans rouge ; Échap
  await p.goto(`${s.base}/e/perso/tasks`);
  await p.keyboard.press("/");
  assert.equal(await p.inputValue(champ), "", "« / » ouvre la barre vide, comme le clic");
  await p.keyboard.type("jointure");
  await lignes(p).nth(1).waitFor();
  await p.fill(champ, "");
  await p.keyboard.type("/");
  await lignes(p).first().waitFor();
  assert.deepEqual((await p.locator("#cmd-list .cmd-name").allTextContents()).slice(0, 3), ["aide", "aller", "ouvrir"], "noms français");
  await p.keyboard.type("jointure");
  await p.locator("#cmd-list", { hasText: "Rechercher" }).waitFor();
  const rouge = () => p.locator("#cmd-hint").evaluate((e) => e.classList.contains("is-error"));
  assert.equal(await rouge(), false, "un mot inconnu n'est pas une erreur");
  await p.keyboard.type(" vlan");
  assert.equal(await rouge(), false, "plusieurs mots non plus");
  await p.fill(champ, "/jointure");
  await p.keyboard.press("Enter");
  assert.equal(await p.inputValue(champ), "jointure");
  await lignes(p).nth(1).waitFor();
  await p.fill(champ, "introuvable");
  await p.locator("#cmd-hint", { hasText: "Rien pour" }).waitFor();
  assert.equal(await lignes(p).count(), 0);
  assert.match(await texte(p, "#cmd-live"), /^Rien pour « introuvable »/);
  await p.fill(champ, "/go ag");
  assert.match(await lignes(p).first().innerText(), /agenda/);
  await p.fill(champ, "/tac");
  await p.keyboard.press("Tab");
  assert.equal(await p.inputValue(champ), "/tâche ", "sans accent, complété avec");
  await p.keyboard.press("Escape");
  await p.waitForFunction(() => !document.querySelector("#cmdbar[open]"));

  // ---- « ? » : l'Aide en fenêtre, par-dessus la page ; pendant une saisie, un point d'interrogation s'écrit
  const saisie = p.locator("#main input[type=text]:visible").first();
  await saisie.focus();
  await p.keyboard.type("quoi ?");
  assert.equal(await saisie.inputValue(), "quoi ?");
  assert.match(p.url(), /\/tasks$/);
  await p.keyboard.press("Escape");
  const historique = await p.evaluate(() => history.length);
  const taches = (await s.api("GET", "/tasks")).length;
  await p.keyboard.press("?");
  await p.waitForSelector("#aide[open]");
  assert.match(p.url(), /\/tasks$/, "l'adresse ne change pas");
  assert.equal(await saisie.inputValue(), "quoi ?", "le texte commencé reste");
  await p.locator("#aide .aide-cmd").first().waitFor({ state: "attached" });
  assert.equal(await p.evaluate(() => history.length), historique, "rien dans l'historique");
  assert.equal(await p.evaluate(() => document.activeElement.id), "aide", "le focus est dans la fenêtre, pas dans le champ de la page");
  // La touche pressée éclaire sa capsule, sans rien lancer (« N » écrirait une note) ni faire défiler ; dans le champ, rien ne s'allume.
  const defile = await p.locator("#aide-corps, #aide-contenu").first().evaluate((e) => e.scrollTop);
  await p.keyboard.press("n");
  await p.waitForSelector("#aide kbd[data-presse]");
  assert.deepEqual(await p.locator("#aide kbd[data-presse]").allTextContents(), ["N"], "seule la capsule N");
  assert.match(p.url(), /\/tasks$/, "N n'ouvre pas de note");
  assert.equal(await p.locator("#aide kbd[data-presse]").evaluate((k) => getComputedStyle(k, "::after").animationName), "aide-touche");
  await p.waitForFunction(() => !document.querySelector("#aide kbd[data-presse]"));
  assert.equal(await p.locator("#aide-corps, #aide-contenu").first().evaluate((e) => e.scrollTop), defile, "pas de défilement");
  await p.focus("#aide-q");
  await p.keyboard.type("j");
  assert.equal(await p.locator("#aide kbd[data-presse]").count(), 0, "pendant la saisie, rien ne s'allume");
  await p.fill("#aide-q", "");
  await p.locator("#aide").focus({ preventScroll: true });
  const boite = await p.locator("#aide").boundingBox();
  assert.ok(boite.height <= 844 && boite.width <= 640 && Math.abs(boite.x + boite.width / 2 - 600) < 2, "centrée, jamais plus haute que l'écran");
  assert.equal(await p.locator("#aide").getAttribute("aria-labelledby"), "aide-titre");
  assert.equal(await p.locator("label[for=aide-q]").textContent(), "Chercher dans l'aide");
  // Les commandes : celles de cette page (pas « /épingler », absente d'une liste de tâches), sans « /aide ».
  const formes = await p.locator("#aide .aide-cmd code").allTextContents();
  assert.ok(formes.some((f) => f.startsWith("/ajouter tâche ")) && formes.some((f) => f.startsWith("/aller agenda")), "les commandes du catalogue");
  assert.ok(!formes.some((f) => f.startsWith("/épingler") || f === "/aide"), "ni les coupées, ni /aide");
  assert.equal(await p.locator("#aide details[data-long]").first().evaluate((d) => d.open), false, "un groupe long est replié");
  assert.deepEqual(
    (await p.locator("#aide-contenu h2").allTextContents()).slice(0, 3),
    ["Pour commencer", "Les questions", "Commandes"],
    "questions, commandes, touches",
  );
  // Le filtre : sans accents ni majuscules, nombre annoncé, « Aucun résultat » et le renvoi vers la recherche générale.
  await p.fill("#aide-q", "TACHE");
  await p.waitForFunction(() => /^\d+ résultats?\.$/.test(document.querySelector("#aide-live").textContent.replaceAll("\u00a0", " ")));
  assert.equal(await p.locator("#aide details[data-long]:not([hidden])").first().evaluate((d) => d.open), true, "un groupe long s'ouvre sur ce qu'il garde");
  const gardees = await p.locator("#aide .aide-cmd:visible").allTextContents();
  assert.ok(gardees.length >= 2 && gardees.every((t) => /t[aâ]che/i.test(t)), "seules les commandes de tâches restent");
  // Le nombre écrit sur un groupe replié suit le filtre : il comptait toutes les commandes même quand il n'en restait que deux.
  const compteurs = () =>
    p.locator("#aide details[data-long]:not([hidden])").evaluateAll((ds) =>
      ds.map((d) => [
        d.querySelector("summary > span").textContent.replaceAll("\u00a0", " "),
        d.querySelectorAll("li[data-u]:not([hidden])").length,
        d.querySelectorAll("li[data-u]").length,
      ]),
    );
  const juste = (l) => l.length > 0 && l.every(([texte, n]) => texte === `${n} commande${n > 1 ? "s" : ""}`);
  const filtre = await compteurs();
  assert.ok(juste(filtre), `le compteur du groupe suit le filtre : ${JSON.stringify(filtre)}`);
  assert.ok(filtre.some(([, n, tout]) => n < tout), "le filtre a bien retiré des commandes d'un groupe long");
  await p.fill("#aide-q", "");
  const entiers = await compteurs();
  assert.ok(juste(entiers) && entiers.every(([, n, tout]) => n === tout), `sans filtre, le compteur redit tout : ${JSON.stringify(entiers)}`);
  await p.fill("#aide-q", "TACHE");
  assert.equal(await p.locator("#aide-contenu details[data-u]:visible", { hasText: "Combien de place" }).count(), 0, "une question sans le mot se cache");
  await p.fill("#aide-q", "hyperplanning");
  assert.equal(await p.locator("#aide .aide-cmd:visible").count(), 0);
  assert.equal(await p.locator("#aide-contenu details[data-u]:visible").count(), 1, "une question se trouve par son texte");
  await p.fill("#aide-q", "zzqxw");
  await p.locator("[data-aide-rien]").waitFor();
  await p.waitForFunction(() => document.querySelector("#aide-live").textContent === "Aucun résultat.");
  assert.equal(await p.locator("#aide-contenu h2:visible").count(), 0, "plus aucun titre vide");
  // « ? » dans le champ de recherche s'écrit, et la fenêtre reste ouverte.
  await p.focus("#aide-q");
  await p.keyboard.type("?");
  assert.equal(await p.inputValue("#aide-q"), "zzqxw?");
  assert.equal(await p.locator("#aide").evaluate((d) => d.open), true);
  // Chercher partout : la fenêtre se ferme, la barre s'ouvre sur ces mots (rien n'est lancé).
  await p.fill("#aide-q", "zzqxw");
  await p.click("[data-aide-partout]");
  await p.waitForFunction(() => !document.querySelector("#aide[open]") && document.querySelector("#cmdbar[open]"));
  assert.equal(await p.inputValue(champ), "zzqxw");
  await p.keyboard.press("Escape");
  // Une commande touchée s'écrit dans la barre, sans partir : rien n'est créé.
  await p.keyboard.press("?");
  await p.locator("#aide .aide-cmd").first().waitFor({ state: "attached" });
  await p.locator("#aide .aide-cmd", { hasText: "/ajouter tâche" }).click();
  await p.waitForFunction(() => !document.querySelector("#aide[open]") && document.querySelector("#cmdbar[open]"));
  assert.equal(await p.inputValue(champ), "/ajouter tâche ", "la commande est écrite, sans le titre");
  assert.equal(await p.evaluate(() => document.activeElement.id), "cmd-input", "le focus est dans la barre");
  await p.waitForTimeout(500);
  assert.equal((await s.api("GET", "/tasks")).length, taches, "rien n'a été créé");
  assert.match(p.url(), /\/tasks$/);
  await p.keyboard.press("Escape");
  // Une commande sans suite, sur la page d'une note : écrite aussi, jamais lancée.
  const note = await s.api("POST", "/notes", { space: "perso", title: "Aide : une note", body_md: "texte" });
  // Échap avant que la note soit prête (réponse retardée) : elle ne prend pas le curseur, et « ? » ne s'y écrit pas.
  await p.routeWebSocket(/\/live/, (page) => {
    page.connectToServer().onMessage((message) => setTimeout(() => page.send(message), 500));
  });
  await p.goto(`${s.base}/notes/${note.id}`);
  await p.keyboard.press("Escape");
  await p.waitForSelector("#editor .ProseMirror");
  assert.equal(await p.evaluate(() => !!document.activeElement.closest("#editor")), false, "la note ne reprend pas le curseur");
  await p.keyboard.press("?");
  await p.fill("#aide-q", "epingler");
  await p.locator("#aide .aide-cmd", { hasText: "/épingler" }).click();
  await p.waitForFunction(() => document.querySelector("#cmdbar[open]"));
  assert.equal(await p.inputValue(champ), "/épingler ");
  await p.waitForTimeout(500);
  const relue = await s.api("GET", `/notes/${note.id}`);
  assert.equal(relue.pinned, false, "pas épinglée : il faut valider");
  assert.equal(relue.body_md, "texte", "rien d'écrit dans la note");
  await p.keyboard.press("Escape");
  await p.goto(`${s.base}/e/perso/tasks`);
  // Le focus revient où il était : au lien du menu qui l'a ouverte (Entrée).
  const lien = p.locator(".sidebar a[data-aide]:not([hidden])");
  await lien.focus();
  await p.keyboard.press("Enter");
  await p.waitForSelector("#aide[open]");
  assert.match(p.url(), /\/tasks$/, "le lien du menu n'a pas changé d'adresse");
  await p.keyboard.press("Escape");
  await p.waitForFunction(() => !document.querySelector("#aide[open]"));
  assert.equal(await lien.evaluate((e) => e === document.activeElement), true, "Échap rend le focus au lien");
  // « ? » une seconde fois la ferme ; un clic hors de la fenêtre aussi ; la croix aussi.
  await p.keyboard.press("?");
  await p.waitForSelector("#aide[open]");
  await p.keyboard.press("?");
  await p.waitForFunction(() => !document.querySelector("#aide[open]"));
  await p.keyboard.press("?");
  await p.waitForSelector("#aide[open]");
  await p.mouse.click(5, 5);
  await p.waitForFunction(() => !document.querySelector("#aide[open]"));
  await p.keyboard.press("?");
  await p.click("#aide .aide-x");
  await p.waitForFunction(() => !document.querySelector("#aide[open]"));
  // Un lien de la fenêtre change de page ; la fenêtre ouverte n'entre pas dans l'historique : au retour, elle n'y est plus.
  await p.keyboard.press("?");
  await p.locator('#aide-contenu a[href="/?visite=1"]').click();
  await p.waitForURL(/visite=1/);
  await p.goBack();
  await p.waitForURL(/\/tasks$/);
  assert.equal(await p.locator("#aide[open]").count(), 0, "pas de fenêtre au retour arrière");
  // Ctrl + clic reste un vrai lien vers la page /aide.
  const [autre] = await Promise.all([p.context().waitForEvent("page"), lien.click({ modifiers: ["Control"] })]);
  await autre.waitForLoadState();
  assert.match(autre.url(), /\/aide$/);
  await autre.close();
  assert.equal(await p.locator("#aide[open]").count(), 0);
  assert.equal(await p.locator(".sidebar").getByRole("link", { name: "Tâches", exact: true }).count(), 1, "la touche n'entre pas dans le nom du lien");
  await p.close();

  // ---- Sans réseau : la fenêtre le dit, avec « Réessayer »
  // La coupure est posée avant l'ouverture : sur une page déjà là, elle met un instant à prendre et laissait passer /aide.
  let coupe = true;
  p = await ouvrir(1200, (page) => page.route("**/aide", (r) => (coupe ? r.abort() : r.continue())));
  await p.keyboard.press("?");
  await p.locator("#aide-echec").waitFor();
  assert.match(await p.locator("#aide-echec").innerText(), /ne s'est pas chargée/);
  coupe = false;
  await p.click("[data-aide-reessayer]");
  await p.locator("#aide .aide-cmd").first().waitFor({ state: "attached" });
  assert.equal(await p.locator("#aide-echec").isHidden(), true);
  await p.close();

  // ---- Sans JavaScript : /aide est une vraie page (visiteur, puis connecté par le lien du menu)
  const sans = await s.nav.newContext({ javaScriptEnabled: false });
  p = await sans.newPage();
  assert.equal((await p.goto(`${s.base}/aide`)).status(), 200);
  assert.ok((await p.locator("details").count()) >= 5 && (await p.locator("#clavier").count()) === 1 && (await p.locator("#aide").count()) === 0);
  await sans.close();
  const connecte = await s.nav.newContext({ javaScriptEnabled: false, storageState: s.etat });
  p = await connecte.newPage();
  await p.goto(`${s.base}/e/perso/tasks`);
  await Promise.all([p.waitForURL(/\/aide$/), p.click(".sidebar a[data-aide]:not([hidden])")]);
  assert.ok((await p.locator("details").count()) >= 5);
  await connecte.close();

  // ---- Téléphone
  for (const largeur of [320, 390, 430]) {
    p = await ouvrir(largeur);
    await p.goto(`${s.base}/plus`);
    await p.tap(".plus-search");
    assert.ok((await p.locator(champ).evaluate((e) => parseFloat(getComputedStyle(e).fontSize))) >= 16, "champ de 16 px");
    await p.keyboard.type("jointure");
    await lignes(p).nth(1).waitFor();
    assert.ok((await lignes(p).first().boundingBox()).height >= 44, "lignes de 44 px");
    assert.ok((await p.evaluate(() => document.documentElement.scrollWidth)) <= largeur, `${largeur} : rien ne dépasse`);
    await lignes(p).nth(1).tap();
    await p.waitForURL(/\/tasks\/\d+/);
    // L'Aide : la feuille de l'app, par-dessus Plus, sans quitter la page ; pas de touches, rien ne dépasse.
    await p.goto(`${s.base}/plus`);
    await p.tap(".ios-list a[data-aide]");
    await p.waitForSelector("#aide[open]");
    await p.locator("#aide .aide-cmd").first().waitFor({ state: "attached" });
    assert.match(p.url(), /\/plus$/);
    const feuille = await p.locator("#aide").boundingBox();
    assert.ok(feuille.width <= largeur && feuille.y + feuille.height >= 843, `${largeur} : une feuille qui monte du bas`);
    assert.equal(await p.locator("#clavier").isVisible(), false, "les touches ne sont pas pour le téléphone");
    assert.ok((await p.locator("#aide-q").evaluate((e) => parseFloat(getComputedStyle(e).fontSize))) >= 16, "champ de 16 px");
    assert.ok((await p.evaluate(() => document.documentElement.scrollWidth)) <= largeur, `${largeur} : rien ne dépasse`);
    assert.ok(await p.locator("#aide-corps").evaluate((e) => e.scrollWidth <= e.clientWidth), `${largeur} : rien ne dépasse dans la feuille`);
    await p.fill("#aide-q", "agenda");
    const agenda = p.locator("#aide .aide-cmd:visible", { hasText: "/aller agenda" });
    assert.ok((await agenda.boundingBox()).height >= 44, "commandes de 44 px");
    await agenda.tap();
    await p.waitForSelector("#cmdbar[open]");
    assert.match(await p.inputValue(champ), /^\/aller agenda $/);
    await p.close();
  }
  assert.deepEqual(erreurs, []);
  console.log("recherche : ok");
} finally {
  await s.arreter();
}
