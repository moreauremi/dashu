// La barre du bas du téléphone avec la messagerie ouverte : Accueil, Fichiers, Agenda, Messages, Plus (Rémi, 28 décembre
// 2026 : « je veux obligatoirement Plus et Messages »). Cinq onglets à 390 et 360 px, aux trois tailles, rien de coupé ;
// Réglages › Barre du bas : trois choix au plus.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/barre-messages.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";
import { sql } from "./graines.mjs";

const [bin, port = "3997"] = process.argv.slice(2);
const MDP = "mot-de-passe-de-test-12";
const ALINE = "aline@ecole.test";

const s = await demarrer({
  bin,
  port: Number(port),
  staticDir: new URL("../../static", import.meta.url).pathname,
  env: { MESSAGERIE_ACTIVE: "1", SIGNALEMENT_ACTIF: "1", ALLOWED_EMAILS: `camille@demo.invalid,${ALINE}` },
  preparer: ({ cli, dir, env }) => {
    cli(["allowed-emails", "from-env"]);
    delete env.ALLOWED_EMAILS;
    cli(["organisation", "creer", "École d'essai", "ecole.test", "direction@ecole.test"]);
    cli(["organisation", "annuaire", "1", "on"]);
    cli(["organisation", "messagerie", "1", "on"]);
    cli(["set-password", ALINE], `${MDP}\n`);
    sql(dir, `UPDATE users SET organisation_id = 1, first_name = 'Aline', last_name = 'Kouassi', username = 'aline.essai', launch_screen = 0, visite_vue_le = 1, messages_accord_le = 1766000000 WHERE email = '${ALINE}';`);
  },
});

const erreurs = [];
let ctx;
try {
  for (const largeur of [390, 360]) {
    ctx = await s.nav.newContext({ locale: "fr-FR", viewport: { width: largeur, height: 780 }, hasTouch: true, isMobile: true, reducedMotion: "reduce" });
    const p = await ctx.newPage();
    p.on("pageerror", (e) => erreurs.push(String(e)));
    await p.goto(`${s.base}/login`);
    await p.fill("input[name=email]", ALINE);
    await p.fill("input[name=password]", MDP);
    await Promise.all([p.waitForNavigation(), p.click("button[type=submit]")]);
    await p.goto(`${s.base}/e/perso/files`);
    for (const taille of ["", "small", "large"]) {
      await p.evaluate((t) => (t ? document.querySelector("#app").setAttribute("data-size", t) : document.querySelector("#app").removeAttribute("data-size")), taille);
      const quoi = `${largeur} px, taille « ${taille || "normale"} »`;
      const barre = await p.locator("#tabbar .tab").evaluateAll((l) => l.map((e) => {
        const r = e.getBoundingClientRect(), lb = e.querySelector(".lb");
        return { texte: lb.textContent.trim(), g: r.left, d: r.right, h: r.height, entier: lb.scrollWidth <= lb.clientWidth };
      }));
      assert.deepEqual(barre.map((t) => t.texte), ["Accueil", "Fichiers", "Agenda", "Messages", "Plus"], `${quoi} : cinq onglets ${JSON.stringify(barre)}`);
      assert.ok(barre.every((t) => t.entier && t.g >= 0 && t.d <= largeur), `${quoi} : rien de coupé ${JSON.stringify(barre)}`);
      assert.ok(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${quoi} : rien ne déborde`);
      if (largeur === 390 && taille === "") console.log(`IMG barre-390 ${(await p.screenshot({ type: "jpeg", quality: 70, clip: { x: 0, y: 640, width: 390, height: 140 } })).toString("base64")}`);
    }
  }
  // Réglages : trois choix au plus, Messages n'est pas une case.
  const p = await ctx.newPage();
  await p.goto(`${s.base}/settings/barre`);
  assert.equal(await p.locator("form[data-tab-picker]").getAttribute("data-max"), "3");
  assert.equal(await p.locator('input[name="tab_messages"]').count(), 0);
  assert.match(await p.locator(".tab-fixe").first().innerText(), /Messages/);
  assert.deepEqual(erreurs, []);
  console.log("barre-messages : ok");
} finally {
  await s.arreter();
}
