// Les cinq premières minutes, dans un vrai navigateur et contre le vrai dashu : les trois étapes de « Pour commencer »,
// « Dernières notes » au téléphone (l'Accueil tient dans l'écran), « Accepter » qui ouvre le groupe, « Ta journée est
// dans Perso. », et l'interrupteur « Me prévenir 10 min avant chaque cours » (refus, échec, accord, coupure).
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/premiers-pas.mjs <binaire dashu> [port]
//   CAPTURES=<dossier> : enregistre aussi les écrans, 390 et 1440, clair et sombre.
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";
import { jour, sql } from "./graines.mjs";

const [bin, port = "3986"] = process.argv.slice(2);
const IPHONE = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1";
const MOI = "(SELECT id FROM users WHERE email = 'camille@demo.invalid')";
const s = await demarrer({ bin, port, staticDir: "static" });

/** Une page neuve. `prepare` : un script posé avant ceux de la page. */
async function ouvrir(chemin, { largeur = 390, prepare, dire, ...plus } = {}) {
  const tel = largeur < 861;
  const c = await s.nav.newContext({ viewport: { width: largeur, height: tel ? 844 : 900 }, isMobile: tel, hasTouch: tel, storageState: s.etat, reducedMotion: "reduce", ...plus });
  if (prepare) await c.addInitScript(prepare, dire);
  const p = await c.newPage();
  p.on("pageerror", (e) => assert.fail(`erreur JS : ${e}`));
  await p.goto(s.base + chemin);
  await p.waitForFunction(() => ![...document.querySelectorAll(".skeleton")].some((e) => e.getClientRects().length));
  return p;
}
async function photo(nom, chemin, plus) {
  if (!process.env.CAPTURES) return;
  for (const largeur of [390, 1440]) for (const colorScheme of ["light", "dark"]) {
    const p = await ouvrir(chemin, { largeur, colorScheme, ...plus });
    await p.waitForTimeout(400);
    await p.screenshot({ path: `${process.env.CAPTURES}/${nom}-${largeur}-${colorScheme === "dark" ? "sombre" : "clair"}.png` });
    await p.context().close();
  }
}
const titres = (p) => p.locator(".depart h3").allTextContents();
const visibles = (p) => p.locator(".jour-notes > li:visible strong").allTextContents();
const deborde = (p) => p.evaluate(() => document.documentElement.scrollHeight - innerHeight);

try {
  // 1. Trois étapes ; sans école, écrire d'abord.
  sql(s.dir, `UPDATE users SET visite_vue_le = NULL, username = 'camille.r' WHERE id = ${MOI};`);
  let p = await ouvrir("/e/perso/");
  assert.deepEqual(await titres(p), ["Ton compte est prêt", "Écris ta première note", "Travaille à plusieurs", "Ajoute ton agenda"]);
  assert.equal(await p.locator(".depart .btn-primary").textContent(), "Écrire");
  assert.equal(await p.locator(".jour-notes").count(), 0, "sans note, pas de bloc");
  await p.context().close();
  await photo("1-commencer", "/e/perso/");

  // 2. Les notes écrites sont sur l'Accueil du téléphone ; l'écran plein n'en garde qu'une, la dernière.
  await s.api("POST", "/notes", { title: "Révisions E5", body_md: "Réseaux", space: "perso" });
  sql(s.dir, `UPDATE users SET visite_vue_le = 1 WHERE id = ${MOI};`);
  p = await ouvrir("/e/perso/");
  assert.deepEqual(await visibles(p), ["Révisions E5"]);
  await p.click(".dw:has(.jour-notes) .card-link");
  await p.waitForURL(/\/files\?type=notes/);
  await p.context().close();
  for (const title of ["Courses", "Idées", "Plan de l'oral"]) await s.api("POST", "/notes", { title, body_md: "Un texte", space: "perso" });
  sql(s.dir, `UPDATE notes SET updated_at = updated_at + id;`);
  // Une fenêtre haute : la place ne manque pas.
  p = await ouvrir("/e/perso/", { viewport: { width: 390, height: 1600 } });
  assert.deepEqual(await visibles(p), ["Plan de l'oral", "Idées", "Courses"]);
  await p.context().close();
  await photo("2-notes", "/e/perso/");
  for (let i = 0; i < 8; i++) await s.api("POST", "/tasks", { title: `Tâche ${i}`, space: "perso", due_date: jour(0) });
  p = await ouvrir("/e/perso/");
  const vues = await visibles(p);
  assert.ok(vues.length < 3 && vues.every((v, i) => v === ["Plan de l'oral", "Idées"][i]), `l'écran est plein : moins de notes, la dernière d'abord : ${vues}`);
  await p.context().close();

  // 3. Accepter ouvre le groupe, sans « Pour commencer » ; la journée est dans Perso.
  sql(s.dir, `
    UPDATE users SET visite_vue_le = NULL WHERE id = ${MOI};
    DELETE FROM tasks;
    DELETE FROM notes;
    INSERT INTO users (email, first_name, last_name, username, created_at) VALUES ('sarah@demo.invalid', 'Sarah', 'Lemoine', 'sarah', 0);
    INSERT INTO spaces (user_id, slug, name, color, position, icon)
      SELECT (SELECT id FROM users WHERE username = 'sarah'), 'asso', 'Asso du quartier', 'green', 0, icon FROM spaces WHERE user_id = ${MOI} LIMIT 1;
    INSERT INTO space_invitations (space_id, user_id, invited_by, created_at)
      SELECT id, ${MOI}, user_id, 0 FROM spaces WHERE slug = 'asso';
    INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at)
      SELECT ${MOI}, id, 'Cours', 'https://exemple.invalid/a.ics', 0 FROM spaces WHERE user_id = ${MOI} AND slug = 'ecole';
    INSERT INTO calendar_events (source_id, uid, title, location, starts_at, ends_at)
      SELECT id, 'u' || n, 'Bloc 2 : réseaux', 'Labo 3', strftime('%s','now') + n * 86400, strftime('%s','now') + n * 86400 + 5400
        FROM calendar_sources, (SELECT 2 AS n UNION SELECT 3 UNION SELECT 9);`);
  p = await ouvrir("/e/perso/");
  await p.click(".invite .btn-primary");
  await p.waitForURL(/\/e\/asso\/$/);
  await p.waitForSelector(".jour-perso");
  assert.equal(await p.locator(".depart").count(), 0);
  assert.match(await p.locator("[data-toast]").first().textContent(), /Tu es dans/);
  assert.match(await p.locator(".jour-perso").textContent(), /Ta journée est dans Perso\./);
  assert.equal(await p.locator("text=Ajoute ton agenda").filter({ visible: true }).count(), 0);
  assert.ok((await deborde(p)) <= 1, "l'Accueil du groupe tient dans l'écran");
  await p.click("text=Ouvrir Perso");
  await p.waitForURL(/\/e\/perso\/$/);
  // Il reste une étape : écrire une note.
  await p.waitForSelector(".depart");
  assert.deepEqual(await titres(p), ["Ton compte est prêt", "Écris ta première note"]);
  await p.context().close();
  p = await ouvrir("/e/asso/", { largeur: 1440 });
  assert.match(await p.locator(".rail-vide").textContent(), /Ta journée est dans Perso\./);
  await p.context().close();
  await photo("3-groupe", "/e/asso/");

  // 4. Le rappel. Le navigateur de test n'a pas de service de notification : on joue ses réponses.
  const source = (await s.nav.newContext({ storageState: s.etat })).request;
  const reglages = async () => (await (await source.get(`${s.base}/settings/notifications`)).text()).match(/name="courses">([\s\S]*?)<\/select>/)[1].match(/value="(\d+)" selected/)[1];
  const page = `/calendar/sources/1`;
  const joue = (dire) => {
    let permission = dire.permission;
    let abonne = null;
    window.demandes = 0;
    window.Notification = class {
      static get permission() { return permission; }
      static async requestPermission() { window.demandes++; return (permission = dire.reponse); }
    };
    window.PushManager = class {};
    const pushManager = {
      getSubscription: async () => abonne,
      subscribe: async () => {
        if (dire.echec) throw new DOMException("Registration failed", "AbortError");
        const b64 = (o) => btoa(String.fromCharCode(...o)).replace(/\+/g, "-").replace(/\//g, "_").replace(/=/g, "");
        const cle = new Uint8Array(65).fill(7);
        cle[0] = 4;
        return (abonne = {
          toJSON: () => ({ endpoint: "https://fcm.googleapis.com/fcm/send/essai", keys: { p256dh: b64(cle), auth: b64(new Uint8Array(16).fill(9)) } }),
          unsubscribe: async () => ((abonne = null), true),
        });
      },
    };
    const inscription = { pushManager };
    Object.defineProperty(navigator, "serviceWorker", {
      value: { register: async () => inscription, getRegistration: async () => inscription, ready: Promise.resolve(inscription), addEventListener() {} },
    });
  };
  const inter = (p) => p.getByRole("switch", { name: "Me prévenir 10 min avant chaque cours" });
  const etat = (p) => p.locator("[data-rappel-etat]");

  // Refus : rien n'est écrit, l'interrupteur revient, la page le dit.
  p = await ouvrir(page, { prepare: joue, dire: { permission: "default", reponse: "denied" } });
  await inter(p).waitFor();
  assert.equal(await inter(p).isChecked(), false, "éteint d'office");
  assert.equal(await p.evaluate(() => window.demandes), 0, "rien n'est demandé avant l'appui");
  assert.ok((await p.locator(".edt-rappel .switch-row").boundingBox()).height >= 44);
  await inter(p).tap();
  await etat(p).filter({ hasText: "pas donné la permission" }).waitFor();
  assert.deepEqual([await inter(p).isChecked(), await reglages()], [false, "0"]);
  await p.context().close();

  // Échec du service : dit en français, rien n'est écrit.
  p = await ouvrir(page, { prepare: joue, dire: { permission: "default", reponse: "granted", echec: true } });
  await inter(p).tap();
  await etat(p).filter({ hasText: "Ça n'a pas marché : réessaie." }).waitFor();
  assert.deepEqual([await inter(p).isChecked(), await reglages()], [false, "0"]);
  await p.context().close();

  // Accord, puis coupure, au clavier : le focus reste sur l'interrupteur.
  p = await ouvrir(page, { largeur: 1440, prepare: joue, dire: { permission: "default", reponse: "granted" } });
  await inter(p).focus();
  await p.keyboard.press("Space");
  await etat(p).filter({ hasText: "C'est activé" }).waitFor();
  assert.deepEqual([await inter(p).isChecked(), await reglages(), await p.evaluate(() => window.demandes)], [true, "10", 1]);
  assert.ok(await inter(p).evaluate((e) => e === document.activeElement));
  await p.keyboard.press("Space");
  await etat(p).filter({ hasText: "C'est coupé" }).waitFor();
  assert.deepEqual([await inter(p).isChecked(), await reglages()], [false, "0"]);
  await p.context().close();

  // Safari sur iPhone : la phrase à la place. Notifications bloquées : ni l'un ni l'autre.
  p = await ouvrir(page, { userAgent: IPHONE });
  await p.locator("[data-rappel-iphone]").waitFor();
  assert.ok(await p.locator("[data-rappel]").isHidden());
  await p.context().close();
  p = await ouvrir(page, { prepare: joue, dire: { permission: "denied" } });
  await p.waitForTimeout(300);
  assert.ok((await p.locator("[data-rappel]").isHidden()) && (await p.locator("[data-rappel-iphone]").isHidden()));
  await p.context().close();
  await photo("4-rappel", page, { prepare: joue, dire: { permission: "default" } });
  await photo("4-iphone", page, { userAgent: IPHONE });
  console.log("premiers pas : ok");
} finally {
  await s.arreter();
}
