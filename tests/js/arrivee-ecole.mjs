// L'arrivée d'un élève sur téléphone, dans un vrai navigateur et contre le vrai dashu : le lien du courriel, le
// formulaire (prénom, nom, un mot de passe), puis son Accueil, avec les cours de sa classe et le prochain en grand.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core [CAPTURES=/dossier] node tests/js/arrivee-ecole.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { demarrer } from "./serveur.mjs";
import { paris, sql } from "./graines.mjs";

const [bin, port = "3993"] = process.argv.slice(2);
const DELEGUEE = "deleguee@ecole.test";
const JETON = "ab".repeat(32);
const s = await demarrer({
  bin,
  port: Number(port),
  staticDir: new URL("../../static", import.meta.url).pathname,
  env: { ALLOWED_EMAILS: `camille@demo.invalid,${DELEGUEE}` },
  preparer: ({ cli, dir, env }) => {
    // Les adresses dans la base plutôt que dans l'environnement : `organisation creer` y ajoute la sienne.
    cli(["allowed-emails", "from-env"]);
    delete env.ALLOWED_EMAILS;
    cli(["organisation", "creer", "École d'essai", "ecole.test", "direction@ecole.test"]);
    cli(["set-password", DELEGUEE], "mot-de-passe-de-test-12\n");
    const cours = [["Réseaux", 9], ["Anglais", 11], ["Développement web", 14]].map(([nom, h]) => `(1, '${nom}', '${nom}', 'Salle B204', ${paris(1, h)}, ${paris(1, h + 2)})`);
    const maintenant = Math.floor(Date.now() / 1000);
    sql(dir, `
      UPDATE users SET organisation_id = 1, username = 'deleguee' WHERE email = '${DELEGUEE}';
      INSERT INTO spaces (id, user_id, slug, name, color, icon, position) SELECT 900, id, 'b3', 'B3 Dev', 'blue', 'school', 9 FROM users WHERE email = '${DELEGUEE}';
      INSERT INTO calendar_sources (id, user_id, space_id, name, ical_url, created_at, last_fetched_at, partagee)
        SELECT 1, id, 900, 'Cours', 'https://emploi-du-temps.invalid/a.ics', 0, ${maintenant}, 1 FROM users WHERE email = '${DELEGUEE}';
      INSERT INTO calendar_events (source_id, uid, title, location, starts_at, ends_at) VALUES ${cours};
      INSERT INTO email_tokens (token_hash, kind, email, organisation_id, created_at, expires_at)
        VALUES ('${createHash("sha256").update(JETON).digest("hex")}', 'inscription_org', 'eleve@ecole.test', 1, ${maintenant}, ${maintenant + 3600});`);
    cli(["organisation", "groupe", "1", "900"]);
  },
});
try {
  const ctx = await s.nav.newContext({ locale: "fr-FR", viewport: { width: 390, height: 844 }, deviceScaleFactor: 1.5, isMobile: true, hasTouch: true, bypassCSP: true });
  const p = await ctx.newPage();
  const erreurs = [];
  p.on("pageerror", (e) => erreurs.push(String(e)));
  const photo = async (nom, fullPage = false) => {
    if (process.env.CAPTURES) await p.screenshot({ path: `${process.env.CAPTURES}/${nom}.jpg`, type: "jpeg", quality: 60, fullPage });
  };

  await p.goto(`${s.base}/inscription/confirmer?t=${JETON}`);
  await p.getByText("Tu entres aussi dans le groupe").waitFor();
  assert.equal(await p.locator("input[type=password]").count(), 1, "un seul mot de passe");
  assert.equal(await p.locator("input[name=username]").isVisible(), false, "le nom d'utilisateur est replié");
  assert.equal(await p.locator("input[name=partage]").isVisible(), false, "pas d'ordinateur partagé sur un téléphone");
  await p.fill("input[name=first_name]", "Léo");
  await p.fill("input[name=last_name]", "Dupré");
  await p.fill("input[name=password]", "un-mot-de-passe-solide-9");
  await p.check("[data-voir]");
  assert.equal(await p.locator("input[name=password]").getAttribute("type"), "text", "le mot de passe se montre");
  await p.check("input[name=adulte]");
  await p.check("input[name=cgu]");
  await photo("1-inscription", true);
  await Promise.all([p.waitForNavigation(), p.click("button:has-text('Créer mon compte')")]);

  const tete = p.locator(".jour-tete");
  await p.waitForTimeout(3000);
  await photo("2-accueil");
  await photo("3-accueil-entier", true);
  await tete.waitFor({ timeout: 5000 });
  assert.match(await tete.innerText(), /Réseaux/, "le prochain cours est en grand");
  const [haut, bloc] = await Promise.all([tete.boundingBox(), p.locator(".depart").boundingBox()]);
  assert.ok(haut.y < bloc.y, "le cours passe avant « Pour commencer »");
  assert.equal(await p.locator(".depart-etape:not(.is-faite)").count(), 1, "une seule étape");
  assert.equal(await p.locator("dialog[open]").count(), 0, "rien ne couvre l'Accueil");

  // Un geste ouvre la note du cours.
  await tete.getByRole("button", { name: /Prendre des notes/ }).click();
  await p.waitForURL(/\/notes\/\d+/);
  await p.waitForTimeout(1500);
  await photo("4-note");
  assert.deepEqual(erreurs, []);
  console.log("ok : l'arrivée d'un élève");
} finally {
  await s.arreter();
}
