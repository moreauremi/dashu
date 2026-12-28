// « Qui le voit » (SPEC, « Un événement pour le groupe ») : deux comptes, deux vrais navigateurs, le vrai dashu. Camille
// crée un événement dans l'espace partagé, d'abord pour elle, puis pour le groupe ; Sacha le lit sans pouvoir le modifier.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/evenement-groupe.mjs <binaire dashu> [port]
//   HTML=1 : écrit aussi le HTML des pages, pour les photographier ailleurs.
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";
import { jour, sql } from "./graines.mjs";

const [bin, port = "3997"] = process.argv.slice(2);
const AUTRE = "sacha@demo.invalid";
const MDP = "mot-de-passe-de-test-12";
const TITRE = "Répétition générale";
const s = await demarrer({
  bin,
  port: Number(port),
  staticDir: new URL("../../static", import.meta.url).pathname,
  env: { ALLOWED_EMAILS: `camille@demo.invalid,${AUTRE}` },
  preparer: ({ cli }) => void cli(["set-password", AUTRE], `${MDP}\n`),
});
const erreurs = [];
let etape = "départ";
const pages = {};
const garder = async (nom, p) => void (process.env.HTML && (pages[nom] = await p.content()));
const taille = (l) => ({ viewport: { width: l, height: l < 600 ? 844 : 900 }, isMobile: l < 600, hasTouch: l < 600 });
const ouvrir = async (ctx, chemin) => {
  const p = await ctx.newPage();
  p.on("pageerror", (e) => erreurs.push(`${chemin} ${e}`));
  await p.goto(`${s.base}${chemin}`);
  return p;
};
try {
  etape = "deux comptes, un espace partagé";
  sql(s.dir, `INSERT INTO space_members (space_id, user_id, slug, position, joined_at)
    SELECT e.id, u.id, 'commun', 100, 0 FROM spaces e JOIN users c ON c.id = e.user_id, users u
     WHERE c.email = 'camille@demo.invalid' AND e.slug = 'ecole' AND u.email = '${AUTRE}';
    UPDATE users SET first_name = 'Camille', last_name = 'Roy' WHERE email = 'camille@demo.invalid';`);
  const bureau = await s.nav.newContext({ ...taille(1440), storageState: s.etat });
  const sacha = await s.nav.newContext(taille(1440));
  const lp = await ouvrir(sacha, "/login");
  await lp.fill("input[name=email]", AUTRE);
  await lp.fill("input[name=password]", MDP);
  await Promise.all([lp.waitForNavigation(), lp.click("button[type=submit]")]);
  await lp.fill("input[name=first_name]", "Sacha", { timeout: 5000 }).catch(() => {});
  await lp.click("button:has-text('Continuer')", { timeout: 4000 }).catch(() => {});
  await lp.waitForTimeout(1500);
  await lp.click("form[action='/visite'] button", { timeout: 5000 }).catch(() => {});
  await lp.waitForTimeout(500);
  await lp.close();

  etape = "le choix n'apparaît que pour un espace partagé";
  const demain = jour(1);
  const a = await ouvrir(bureau, `/e/perso/calendar/events/new?date=${demain}`);
  assert.equal(await a.isVisible(".event-visible"), false, "Perso : rien ne change");
  assert.ok(await a.isVisible(".event-prive"));
  await a.selectOption("[name=space_id]", { label: "École" });
  assert.ok(await a.isVisible(".event-visible"));
  assert.equal(await a.isVisible(".event-prive"), false);
  assert.ok(await a.isChecked("[name=visible][value=moi]"), "« Moi seul » d'avance");

  etape = "privé, puis montré au groupe";
  await a.fill("[name=title]", TITRE);
  await a.fill("[name=start]", "18:00");
  await a.fill("[name=end]", "20:00");
  await a.fill("[name=location]", "Salle des fêtes");
  await a.click(".event-form button[type=submit]");
  await a.waitForSelector(`.ev:has-text("${TITRE}")`);
  const b = await ouvrir(sacha, `/e/commun/calendar?view=day&date=${demain}`);
  assert.equal(await b.locator(".ev").count(), 0, "Sacha ne voit rien");
  await a.click(`.ev:has-text("${TITRE}") .ev-link`);
  await a.click(".moment-actes a:has-text('Modifier')");
  // Au clavier : le premier choix, puis la flèche.
  await a.focus("[name=visible][value=moi]");
  await a.keyboard.press("ArrowDown");
  assert.ok(await a.isChecked("[name=visible][value=groupe]"));
  const formulaire = new URL(a.url()).pathname;
  await a.click(".event-form button[type=submit]");
  await a.waitForSelector(`.ev:has-text("${TITRE}")`);

  etape = "le membre le lit";
  await b.reload();
  assert.match(await b.innerText(`.ev:has-text("${TITRE}")`), /Salle des fêtes · par Camille Roy/);
  await b.click(`.ev:has-text("${TITRE}") .ev-link`);
  await b.waitForSelector(".moment-tete:has-text('Créé par Camille Roy')");
  assert.equal(await b.locator(".moment-actes :is(a:has-text('Modifier'), button:has-text('Supprimer'))").count(), 0);

  await garder("membre_moment", b);
  await b.goto(`${s.base}/e/commun/calendar?view=day&date=${demain}`);
  await garder("membre_jour", b);
  await b.goto(`${s.base}/e/commun/calendar?view=week&date=${demain}`);
  await garder("membre_semaine", b);
  await garder("autrice_formulaire", await ouvrir(bureau, formulaire));

  etape = "au téléphone";
  const tel = await s.nav.newContext({ ...taille(390), storageState: s.etat });
  const t = await ouvrir(tel, formulaire);
  assert.ok(await t.isVisible(".event-visible"));
  assert.equal(await t.evaluate(() => document.documentElement.scrollWidth), 390, "rien ne dépasse");
  for (const choix of await t.locator(".event-visible .check-row").all()) assert.ok((await choix.boundingBox()).height >= 44, "cible de 44 px");
  await tel.close();

  etape = "un événement de Sacha : la propriétaire du groupe le supprime";
  const n = await ouvrir(sacha, `/e/commun/calendar/events/new?date=${demain}`);
  await n.fill("[name=title]", "Pot de départ");
  await n.fill("[name=start]", "09:00");
  await n.fill("[name=end]", "10:30");
  await n.check("[name=visible][value=groupe]");
  await n.click(".event-form button[type=submit]");
  await n.waitForSelector('.ev:has-text("Pot de départ")');
  await a.goto(`${s.base}/e/ecole/calendar?view=day&date=${demain}`);
  await a.click('.ev:has-text("Pot de départ") .ev-link');
  await a.waitForSelector(".moment-actes button:has-text('Supprimer')");
  await garder("proprietaire_moment", a);
  await a.click(".moment-actes button:has-text('Supprimer')");
  await a.click("#sheet-supprimer button[type=submit]");
  await a.waitForSelector(`.ev:has-text("${TITRE}")`);
  assert.equal(await a.locator('.ev:has-text("Pot de départ")').count(), 0);
  await n.reload();
  assert.equal(await n.locator('.ev:has-text("Pot de départ")').count(), 0, "parti chez Sacha aussi");

  etape = "vers Perso : de nouveau privé, et dit";
  await a.goto(`${s.base}${formulaire}`);
  await a.selectOption("[name=space_id]", { label: "Perso" });
  assert.equal(await a.isVisible(".event-visible"), false);
  await a.click(".event-form button[type=submit]");
  await a.waitForSelector("text=est plus visible que par toi");
  await n.reload();
  assert.equal(await n.locator(".ev").count(), 0);
  assert.deepEqual(erreurs, []);
  console.log("evenement-groupe.mjs : ok");
} catch (e) {
  console.error(`étape : ${etape}`);
  throw e;
} finally {
  await s.arreter();
}
if (process.env.HTML) for (const [nom, html] of Object.entries(pages)) console.log(`=== PAGE ${nom}\n${html}`);
if (process.env.HTML) console.log("=== PAGE fin");
