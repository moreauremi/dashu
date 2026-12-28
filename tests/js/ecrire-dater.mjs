// Écrire et dater, dans un vrai navigateur et contre le vrai dashu : la date d'une tâche dès sa création, la note du
// moment en cours prête à écrire sous « Pendant », le lien vers le moment et « Créer une tâche » sous « À faire », la fin
// d'un événement qui suit son début, et la feuille avant de supprimer.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/ecrire-dater.mjs <binaire dashu> [port]
//   CAPTURES=<dossier> : enregistre aussi les écrans, clair et sombre.
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { demarrer } from "./serveur.mjs";
import { jour, sql } from "./graines.mjs";

const [bin, port = "3981"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
const erreurs = [];
let etape = "";
try {
  const ouvrir = async (largeur, chemin) => {
    const tel = largeur < 600;
    const ctx = await s.nav.newContext({ viewport: { width: largeur, height: tel ? 844 : 800 }, storageState: s.etat, hasTouch: tel, isMobile: tel });
    const p = await ctx.newPage();
    p.on("pageerror", (e) => /Transition was skipped/.test(e) || (erreurs[erreurs.length] = `${etape} : ${e}`));
    p.on("dialog", (d) => {
      erreurs[erreurs.length] = `${etape} : question du navigateur, ${d.message()}`;
      d.dismiss();
    });
    await p.goto(`${s.base}${chemin}`);
    await p.waitForSelector(".splash", { state: "detached", timeout: 8000 }).catch(() => {});
    return p;
  };
  const photo = async (p, nom) => {
    if (!process.env.CAPTURES) return;
    for (const [theme, mot] of [["light", "clair"], ["dark", "sombre"]]) {
      await p.emulateMedia({ colorScheme: theme });
      await p.waitForTimeout(500);
      await p.screenshot({ path: `${process.env.CAPTURES}/${nom}-${mot}.jpg`, type: "jpeg", quality: 80 });
    }
    await p.emulateMedia({ colorScheme: "light" });
  };
  const envoi = (p, chemin, geste) => Promise.all([p.waitForResponse((r) => r.request().method() === "POST" && new URL(r.url()).pathname.endsWith(chemin)), geste()]);
  const echeance = async (titre) => {
    const r = await s.api("GET", "/tasks");
    const t = (r.tasks ?? r).find((x) => x.title === titre);
    return t && (t.due_date ?? null);
  };
  const attendre = async (vrai, quoi) => {
    for (let i = 0; i < 50; i++) {
      if (await vrai()) return;
      await new Promise((r) => setTimeout(r, 100));
    }
    assert.fail(quoi);
  };
  const debordement = (p) => p.evaluate(() => document.documentElement.scrollWidth - innerWidth);

  // ---- 1. Une date à la création
  etape = "tâche, téléphone";
  let p = await ouvrir(390, "/e/perso/tasks");
  await p.tap(".bar-seul .gbtn");
  const feuille = p.locator("#sheet-tache");
  const demain = feuille.locator("[data-quand='1']");
  assert.equal(await p.evaluate(() => document.activeElement?.name), "title", "le titre d'abord");
  await p.keyboard.type("Rendre le plan");
  await demain.tap();
  assert.equal(await feuille.locator("[name=due_date]").inputValue(), jour(1));
  assert.equal(await demain.getAttribute("aria-pressed"), "true");
  await photo(p, "tache-390");
  assert.equal(await debordement(p), 0);
  await demain.tap();
  assert.equal(await feuille.locator("[name=due_date]").inputValue(), "", "un second appui retire la date");
  await demain.tap();
  await envoi(p, "/tasks/quick", () => feuille.locator("[type=submit]").tap());
  await attendre(async () => (await echeance("Rendre le plan")) === jour(1), "datée de demain");
  await p.context().close();

  etape = "tâche, ordinateur";
  p = await ouvrir(1280, "/e/ecole/tasks");
  const champ = p.locator(".board-add");
  const ecole = await champ.locator("[name=space_id]").inputValue();
  await photo(p, "tache-vide-1280");
  const [cal, texte] = await Promise.all([".task-quand", "[name=title]"].map((x) => champ.locator(x).boundingBox()));
  assert.ok(Math.abs(cal.y - texte.y) < 4, "le calendrier tient sur la ligne du champ");
  await champ.locator("[name=title]").fill("Appeler Léa");
  await champ.locator(".task-quand").click();
  assert.ok((await p.locator("#pm-board-date").boundingBox()).x >= cal.x - 1, "le menu s'ouvre sous son bouton, pas sur le côté");
  await photo(p, "tache-menu-1280");
  await champ.locator("[data-quand='0']").click();
  assert.equal(await champ.locator("[data-quand-mot]").innerText(), "Aujourd'hui");
  assert.equal(await p.evaluate(() => document.activeElement?.name), "title", "le curseur revient au titre");
  await photo(p, "tache-datee-1280");
  const ajouter = async (titre) => {
    await p.keyboard.press("Enter");
    await p.waitForSelector(`.board-card:has-text("${titre}")`);
    await p.waitForFunction(() => document.activeElement?.matches(".board-add [name=title]"));
  };
  await ajouter("Appeler Léa");
  // On enchaîne : le champ a gardé le focus, et la date n'est pas restée.
  await p.keyboard.type("Sans date");
  await ajouter("Sans date");
  await p.keyboard.type("Plus tard");
  // La date touchée avant que le menu ait fini de s'ouvrir (appareil lent) garde le focus : sinon Entrée choisissait « Aujourd'hui ».
  const foyer = await champ.evaluate(async (form) => {
    const date = form.elements.due_date;
    const ouvert = new Promise((r) => date.closest("[popover]").addEventListener("toggle", () => setTimeout(r), { once: true }));
    form.querySelector(".task-quand").click();
    date.focus();
    await ouvert;
    return document.activeElement?.name;
  });
  assert.equal(foyer, "due_date", "le menu ne reprend pas le focus à la date");
  await champ.locator("[name=due_date]").fill(jour(9));
  assert.match(await champ.locator("[data-quand-mot]").innerText(), /^\d+ \S+$/);
  await p.keyboard.press("Enter");
  assert.equal(await p.evaluate(() => document.activeElement?.name), "title", "Entrée dans la date ramène au titre");
  await ajouter("Plus tard");
  assert.deepEqual([await echeance("Appeler Léa"), await echeance("Sans date"), await echeance("Plus tard")], [jour(0), null, jour(9)]);
  await p.context().close();

  // ---- 2 et 3. La note du moment en cours
  const now = Math.floor(Date.now() / 1000);
  const seance = (titre, debut) => `INSERT INTO events (user_id, space_id, title, location, starts_at, ends_at, all_day, created_at, updated_at)
    VALUES ((SELECT id FROM users LIMIT 1), (SELECT id FROM spaces WHERE slug = 'ecole' LIMIT 1), '${titre}', 'B12', ${debut}, ${debut + 5400}, 0, 0, 0);`;
  for (const titre of ["Réseaux", "Anglais"]) sql(s.dir, seance(titre, now - 600) + seance(titre, now + 7 * 86400));
  const moment = (p, titre) =>
    p.goto(`${s.base}/e/ecole/moment?espace=${ecole}&debut=${now - 600}&empreinte=${createHash("sha256").update(titre).digest("hex").slice(0, 12)}`);
  /** Le bloc juste avant celui du curseur, et le texte de la ligne du curseur. */
  const curseur = (p) =>
    p.evaluate(() => {
      const { $from } = document.querySelector("#editor").pmView.state.selection;
      return [$from.doc.maybeChild($from.index(0) - 1)?.textContent, $from.parent.textContent];
    });
  const pret = async (p) => {
    await p.waitForFunction(() => document.activeElement?.matches(".ProseMirror"));
    await attendre(async () => (await curseur(p))[0] === "Pendant", "curseur sous « Pendant »");
    assert.equal((await curseur(p))[1], "");
  };
  const markdown = (p) => p.locator("[name=body_md]").inputValue();
  const numero = (p) => /\/notes\/(\d+)/.exec(p.url())[1];
  /** Écrit `texte` sous « À faire », puis le choisit. */
  const aFaire = async (p, texte) => {
    await p.evaluate(() => {
      const v = document.querySelector("#editor").pmView;
      v.focus();
      v.dispatch(v.state.tr.setSelection(v.state.selection.constructor.atEnd(v.state.doc)));
      // 20 ms après avoir pris le curseur, ProseMirror repose sa sélection : ce minuteur part après le sien, donc finit après.
      return new Promise((r) => setTimeout(r, 20));
    });
    await p.keyboard.type(texte);
    await p.keyboard.press("Shift+Home");
  };

  etape = "note, téléphone";
  p = await ouvrir(390, "/e/ecole/calendar");
  await moment(p, "Réseaux");
  await p.tap("button:has-text('Prendre des notes')");
  await pret(p);
  assert.equal(await p.locator(".editor-page").getAttribute("data-mode"), "edition");
  assert.ok(await p.locator(".fmt-bar").isVisible());
  await photo(p, "note-prete-390");
  await p.keyboard.type("Trois ports.");
  assert.match(await markdown(p), /## Pendant\n\nTrois ports\.\n\n## À faire/);
  await p.waitForFunction(() => document.querySelector("#save-status").textContent.startsWith("Enregistré à"));
  const lien = p.locator(".note-moment");
  assert.ok((await lien.boundingBox()).height >= 44, "44 px sous le doigt");
  assert.equal(await debordement(p), 0);
  // Déjà écrite : elle se lit d'abord.
  await lien.tap();
  await p.waitForSelector(".moment h1:has-text('Réseaux')");
  await p.tap("a:has-text('Ouvrir ma note')");
  await p.waitForSelector(".ProseMirror");
  assert.equal(await p.locator(".editor-page").getAttribute("data-mode"), "lecture");
  await photo(p, "note-lien-390");

  etape = "à faire, téléphone";
  await p.tap("[data-edit-toggle]");
  const tacheTel = p.locator(".ed-bubble button:has-text('Créer une tâche')");
  await aFaire(p, "Finir le TP");
  await tacheTel.waitFor();
  await photo(p, "a-faire-390");
  const boite = await p.locator(".ed-bubble").boundingBox();
  assert.ok(boite.x >= 0 && boite.x + boite.width <= 390, JSON.stringify(boite));
  await envoi(p, "/tache", () => tacheTel.tap());
  await p.waitForSelector(".toast:has-text('Tâche créée pour')");
  await photo(p, "a-faire-dit-390");
  await envoi(p, "/tache", () => tacheTel.tap());
  await p.waitForSelector(".toast:has-text('existe déjà')");
  assert.equal(await echeance("Finir le TP"), jour(7));
  // Ailleurs dans la note, la barre est là sans ce bouton.
  await p.evaluate(() => {
    const v = document.querySelector("#editor").pmView;
    let ou = 0;
    v.state.doc.descendants((n, pos) => {
      if (n.isText && n.text === "Trois ports.") ou = pos;
    });
    v.dispatch(v.state.tr.setSelection(v.state.selection.constructor.create(v.state.doc, ou, ou + 5)));
  });
  await tacheTel.waitFor({ state: "hidden" });
  assert.ok(await p.locator(".ed-bubble").isVisible());
  await p.context().close();

  etape = "note, ordinateur";
  p = await ouvrir(1280, "/e/ecole/calendar");
  await moment(p, "Anglais");
  await p.click(".moment button:has-text('Prendre des notes')");
  await pret(p);
  await photo(p, "note-prete-1280");
  const id = numero(p);
  const revision = await p.locator("#note-revision").inputValue();
  // Rien d'écrit : rouverte, elle est prête aussi, sans nouvelle version ni deuxième ligne vide.
  await p.waitForTimeout(3000);
  await p.goto(`${s.base}/e/ecole/notes/${id}?ecrire=1`);
  await pret(p);
  assert.equal(await p.locator("#note-revision").inputValue(), revision, "ouvrir n'écrit rien");
  await p.keyboard.type("Vocabulaire");
  assert.match(await markdown(p), /## Pendant\n\nVocabulaire\n\n## À faire/);
  await aFaire(p, "Apprendre la liste");
  const tacheOrdi = p.locator(".ed-bubble button:has-text('Créer une tâche')");
  await tacheOrdi.waitFor();
  await photo(p, "a-faire-1280");
  await envoi(p, "/tache", () => tacheOrdi.click());
  await p.waitForSelector(".toast:has-text('Tâche créée pour')");
  await p.context().close();

  // ---- 4. La fin suit le début
  etape = "événement";
  p = await ouvrir(1280, `/e/ecole/calendar/events/new?date=${jour(3)}`);
  const debut = p.locator(".event-form [name=start]");
  const fin = p.locator(".event-form [name=end]");
  assert.deepEqual([await debut.inputValue(), await fin.inputValue()], ["09:00", "10:00"]);
  await debut.fill("14:30");
  assert.equal(await fin.inputValue(), "15:30");
  await photo(p, "evenement-1280");
  await debut.fill("23:30");
  assert.equal(await fin.inputValue(), "23:55", "jamais le lendemain");
  assert.ok(await fin.evaluate((e) => e.validity.valid));
  await debut.fill("11:00");
  assert.equal(await fin.inputValue(), "12:00", "la durée est gardée");
  await fin.fill("12:45");
  await debut.fill("10:00");
  assert.equal(await fin.inputValue(), "12:45", "une fin choisie reste");

  // ---- 5. La feuille avant de supprimer
  await p.fill(".event-form [name=title]", "Rendez-vous");
  await envoi(p, "/calendar/events", () => p.click(".event-form [type=submit]"));
  await p.context().close();
  sql(s.dir, "UPDATE events SET id = 900 WHERE title = 'Rendez-vous'; UPDATE tasks SET id = 900 WHERE title = 'Plus tard';");
  for (const [chemin, nom, largeurs] of [["/e/ecole/tasks/900", "tache", [1280, 390]], ["/e/ecole/calendar/events/900", "evenement", [390, 1280]]]) {
    for (const largeur of largeurs) {
      etape = `supprimer, ${nom}, ${largeur}`;
      p = await ouvrir(largeur, chemin);
      const bouton = p.locator("[data-sheet-open=sheet-supprimer]");
      await bouton.click();
      await p.waitForSelector("#sheet-supprimer[open]");
      await photo(p, `supprimer-${nom}-${largeur}`);
      await p.keyboard.press("Escape");
      await p.waitForSelector("#sheet-supprimer:not([open])", { state: "attached" });
      assert.ok(await bouton.evaluate((e) => e === document.activeElement), "Échap rend le focus au bouton");
      if (largeur === largeurs[1]) {
        await bouton.click();
        await envoi(p, "/delete", () => p.click("#sheet-supprimer [type=submit]"));
        await p.waitForURL((u) => !u.pathname.endsWith("/900"));
        assert.equal((await p.request.get(`${s.base}${chemin}`)).status(), 404);
      }
      await p.context().close();
    }
  }
  assert.deepEqual(erreurs, []);
  console.log("ecrire-dater : tout est vert");
} catch (e) {
  console.error(`étape : ${etape}`, erreurs);
  throw e;
} finally {
  await s.arreter();
}
