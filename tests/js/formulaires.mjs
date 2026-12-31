// Un formulaire validé avant que htmx soit prêt (frontend/js/formulaires.js), dans un vrai navigateur et contre le vrai
// Survol, htmx retenu en route : rien ne part, le texte reste, l'adresse ne bouge pas ; htmx arrivé, un seul envoi.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/formulaires.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";
import { jourParis } from "./graines.mjs";

const [bin, port = "3997"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
try {
  await s.api("POST", "/events", { title: "Bloc 2", date: jourParis(0), start: "00:00", end: "23:59", space: "ecole" });

  /** Ouvre `chemin` avec htmx retenu, valide deux fois `form`, vérifie que rien ne part, puis laisse arriver htmx. */
  async function tropTot(largeur, chemin, form, champ, texte, envoi) {
    const ctx = await s.nav.newContext({ viewport: { width: largeur, height: 844 }, storageState: s.etat, serviceWorkers: "block" });
    try {
      const p = await ctx.newPage();
      if (typeof chemin === "function") chemin = await chemin(p);
      const demandes = [];
      p.on("request", (r) => demandes.push(`${r.method()} ${r.url()}`));
      let arriver;
      const attente = new Promise((r) => (arriver = r));
      await p.route(/\/static\/js\/htmx\./, async (r) => { await attente; await r.continue(); });
      await p.goto(s.base + chemin, { waitUntil: "commit" });
      await p.locator(".splash").evaluateAll((l) => l.forEach((e) => e.remove()));
      const saisie = p.locator(`${form} ${champ}`);
      await saisie.fill(texte);
      const avant = p.url();
      await saisie.press("Enter", { noWaitAfter: true });
      await p.waitForTimeout(400);
      assert.equal(p.url(), avant, `${chemin} : Entrée ne change pas l'adresse`);
      await p.locator(`${form} button`).first().click({ noWaitAfter: true });
      await p.waitForTimeout(400);
      assert.equal(p.url(), avant, `${chemin} : l'adresse ne bouge pas`);
      assert.equal(await saisie.inputValue(), texte, `${chemin} : le texte reste`);
      assert.deepEqual(demandes.filter((d) => d.includes(encodeURIComponent(texte))), [], "la saisie n'est dans aucune adresse");
      assert.equal(demandes.filter((d) => d.startsWith("POST")).length, 0, "rien n'est parti");
      const reponse = p.waitForResponse((r) => r.request().method() === "POST" && r.url().includes(envoi));
      arriver();
      assert.ok((await reponse).ok(), `${envoi} : ${(await reponse).status()}`);
      await p.waitForTimeout(400);
      assert.equal(demandes.filter((d) => d.startsWith("POST") && d.includes(envoi)).length, 1, `${envoi} : un seul envoi`);
      assert.ok(!p.url().includes(encodeURIComponent(texte)), "la saisie n'est pas dans l'adresse");
    } finally {
      await ctx.close();
    }
  }

  const moment = async (p) => {
    await p.goto(`${s.base}/e/ecole/`);
    return p.locator('a[href*="/moment?"]').first().getAttribute("href");
  };
  for (const largeur of [390, 1280]) {
    await tropTot(largeur, moment, ".moment-ajout[hx-post^='/moment/tache']", "[name=titre]", `Apporter-la-maquette-${largeur}`, "/moment/tache");
    await tropTot(largeur, "/settings/connexions", ".source-add[hx-post='/settings/tokens']", "[name=name]", `Jeton-du-poste-${largeur}`, "/settings/tokens");
  }
  // Une seule tâche par ajout, malgré les deux validations.
  const tasks = await s.api("GET", "/tasks");
  assert.equal(tasks.filter((t) => t.title === "Apporter-la-maquette-1280").length, 1);

  // Deux fois Entrée, ou un double clic : un seul envoi. Recharger après une erreur : le formulaire, pas une erreur.
  const ctx = await s.nav.newContext({ viewport: { width: 1280, height: 844 }, storageState: s.etat, serviceWorkers: "block" });
  const p = await ctx.newPage();
  await p.route("**/*", async (r) => { if (r.request().method() === "POST") await new Promise((f) => setTimeout(f, 300)); await r.continue(); });
  await p.goto(`${s.base}/e/ecole/tasks`, { waitUntil: "load" });
  await p.locator(".board-add [name=title]").evaluate((champ) => {
    champ.value = "Une seule fois";
    champ.form.requestSubmit();
    champ.form.requestSubmit();
  });
  await p.waitForTimeout(1500);
  assert.equal((await s.api("GET", "/tasks")).filter((t) => t.title === "Une seule fois").length, 1, "deux fois Entrée : une tâche");
  await p.goto(`${s.base}/calendar/events/new`, { waitUntil: "load" });
  await p.fill("#evenement-form [name=title]", "Fin avant le début");
  await p.fill("#evenement-form [name=start]", "15:02");
  await p.fill("#evenement-form [name=end]", "14:00");
  const envoyer = p.locator("#evenement-form button[type=submit]").locator("visible=true").first();
  await envoyer.click();
  await p.waitForSelector("#erreur-champ");
  assert.equal((await p.reload()).status(), 200, "recharger après une erreur");
  await p.fill("#evenement-form [name=title]", "Double clic");
  await p.fill("#evenement-form [name=start]", "15:02");
  await p.fill("#evenement-form [name=end]", "16:07");
  await envoyer.dblclick();
  await p.waitForURL(/view=week/);
  await p.waitForTimeout(800);
  await p.goto(`${s.base}/e/ecole/calendar?view=day`, { waitUntil: "load" });
  assert.equal(await p.locator("article.ev", { hasText: "Double clic" }).count(), 1, "double clic : un événement");
  await ctx.close();
  console.log("formulaires : ok");
} finally {
  await s.arreter();
}
