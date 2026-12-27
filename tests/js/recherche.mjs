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
  const ouvrir = async (largeur) => {
    const ctx = await s.nav.newContext({ viewport: { width: largeur, height: 844 }, storageState: s.etat, bypassCSP: true, hasTouch: largeur < 600, isMobile: largeur < 600 });
    const p = await ctx.newPage();
    p.on("pageerror", (e) => erreurs.push(String(e)));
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

  // ---- « ? » : l'Aide, sur ses touches ; pendant une saisie, un point d'interrogation
  const saisie = p.locator("#main input[type=text]:visible").first();
  await saisie.focus();
  await p.keyboard.type("quoi ?");
  assert.equal(await saisie.inputValue(), "quoi ?");
  assert.match(p.url(), /\/tasks$/);
  await p.keyboard.press("Escape");
  await p.keyboard.press("?");
  await p.waitForURL(/\/aide#clavier$/);
  await p.waitForFunction(() => { const y = document.querySelector("#clavier").getBoundingClientRect().top; return y >= 0 && y < innerHeight; });
  await p.goto(`${s.base}/e/perso/tasks`);
  assert.equal(await p.locator(".sidebar").getByRole("link", { name: "Tâches", exact: true }).count(), 1, "la touche n'entre pas dans le nom du lien");
  await p.close();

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
    await p.close();
  }
  assert.deepEqual(erreurs, []);
  console.log("recherche : ok");
} finally {
  await s.arreter();
}
