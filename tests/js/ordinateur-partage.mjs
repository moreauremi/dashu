// « Ordinateur partagé » (src/auth/partage.rs) : ce que le navigateur garde pendant, après la déconnexion et après
// une session finie toute seule. Dans Chromium, contre le vrai dashu.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/ordinateur-partage.mjs <binaire dashu> [port]
//
// Chromium sans écran n'a pas de page figée (bfcache) : un vrai « précédent » dans Safari et Firefox reste à essayer.
// CAPTURES=<dossier> : photos de la page de connexion.
import assert from "node:assert/strict";
import { join } from "node:path";
import { demarrer } from "./serveur.mjs";

const [bin, port = "3991"] = process.argv.slice(2);
const A = "camille@demo.invalid";
const MDP = "mot-de-passe-de-test-12";
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
try {
  const ctx = await s.nav.newContext({ viewport: { width: 1280, height: 900 } });
  const p = await ctx.newPage();
  const gestes = [];
  p.on("request", (r) => r.method() === "POST" && r.url().endsWith("/session") && gestes.push(r));
  const connecter = async (partage) => {
    await p.goto(`${s.base}/login`);
    assert.equal(await p.isChecked("input[name=partage]"), false, "décochée d'office");
    assert.ok(await p.isVisible(".partage .si-prive"));
    await p.fill("input[name=email]", A);
    await p.fill("input[name=password]", MDP);
    if (partage) {
      await p.check("input[name=partage]");
      assert.ok(await p.isVisible(".partage .si-partage"), "l'aide change avec la case");
      assert.ok(!(await p.isVisible(".partage .si-prive")));
    }
    await Promise.all([p.waitForNavigation(), p.click(".auth-card button.btn-primary")]);
  };
  const remplir = () =>
    p.evaluate(() => {
      localStorage.setItem("dashu.commandes", '["/note secret"]');
      localStorage.setItem("dashu:dernier-lieu:1", "secret");
      sessionStorage.setItem("survol-messages-1", "secret");
    });
  const garde = () =>
    p.evaluate(async () => ({
      local: Object.keys(localStorage),
      session: Object.keys(sessionStorage),
      bases: (await indexedDB.databases()).length,
      caches: (await caches.keys()).length,
      abonne: !!(await (await navigator.serviceWorker.getRegistration("/"))?.pushManager.getSubscription()),
    }));
  const RIEN = { local: [], session: [], bases: 0, caches: 0, abonne: false };
  const cookie = async () => (await ctx.cookies()).find((c) => c.name === "dashu");

  // 1. Le cookie n'a pas de durée, le rappel est sous le nom.
  await connecter(true);
  await p.goto(`${s.base}/notes`);
  assert.equal((await cookie()).expires, -1, "cookie de session du navigateur");
  assert.ok(await p.isVisible(".account-name small"), "rappel dans la barre latérale");

  // 2. La page seule ne dit aucun geste ; un vrai geste, une fois par minute au plus.
  gestes.length = 0;
  await p.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await p.evaluate(() => document.body.click());
  await p.waitForTimeout(800);
  assert.equal(gestes.length, 0, "ni la veille ni un clic de script ne comptent");
  await p.mouse.wheel(0, 40);
  await p.keyboard.press("Shift");
  await p.waitForTimeout(800);
  assert.equal(gestes.length, 1, "deux gestes, une requête");
  assert.equal((await gestes[0].response()).status(), 204);

  // 3. Déconnexion : rien dans le stockage, un autre onglet s'en va aussi, « précédent » ne montre rien.
  await remplir();
  const autre = await ctx.newPage();
  await autre.goto(`${s.base}/plus`);
  await p.goto(`${s.base}/plus`);
  await Promise.all([p.waitForURL(/\/login/), p.locator("form[action='/logout'] button:visible").first().click()]);
  assert.match(await p.innerText(".auth-card"), /Tu es déconnecté de Survol/);
  assert.deepEqual(await garde(), RIEN, "après la déconnexion");
  await autre.waitForURL(/\/login/, { timeout: 10_000 });
  assert.equal(await autre.evaluate(() => sessionStorage.length), 0);
  await autre.close();
  if (process.env.CAPTURES) await p.screenshot({ path: join(process.env.CAPTURES, "sortie-1280.png") });
  for (let i = 1; i <= 5; i++) {
    await p.goBack().catch(() => {});
    await p.waitForLoadState("load");
    assert.ok(!(await p.content()).includes(A), `« précédent » n° ${i} : rien du compte parti`);
    const champs = await p.$$eval("#connexion :is([name=email], [name=password])", (l) => l.map((c) => c.value).join(""));
    assert.equal(champs, "", `« précédent » n° ${i} : la page de connexion est vide`);
  }

  // 4. Session finie sans déconnexion : la page s'en va seule.
  await connecter(true);
  await p.goto(`${s.base}/notes`);
  await remplir();
  // Vu de la page, une session finie (la durée elle-même : tests/integration/ordinateur_partage.rs).
  await ctx.clearCookies();
  await p.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  await p.waitForURL(/\/login/, { timeout: 10_000 });
  assert.deepEqual(await garde(), RIEN, "après la fin de la session");
  await connecter(false);
  assert.equal(new URL(p.url()).pathname, "/", "la connexion suivante arrive à l'Accueil");

  // 5. Case décochée : la durée d'avant, aucun geste envoyé, le stockage ordinaire reste.
  assert.ok((await cookie()).expires > Date.now() / 1000 + 29 * 86_400, "30 jours");
  await remplir();
  gestes.length = 0;
  await p.mouse.wheel(0, 40);
  await p.waitForTimeout(500);
  assert.equal(gestes.length, 0);
  assert.equal(await p.locator(".account-name small").count(), 0);
  await p.goto(`${s.base}/plus`);
  await Promise.all([p.waitForURL(/\/login$/), p.locator("form[action='/logout'] button:visible").first().click()]);
  assert.deepEqual((await garde()).local, ["dashu:dernier-lieu:1"]);

  // Photos : décochée, cochée, après la déconnexion, au téléphone (390, et 112 %) et à 1280, clair et sombre.
  if (process.env.CAPTURES)
    for (const [nom, width, zoom] of [["390", 390, ""], ["390-112", 390, "112%"], ["1280", 1280, ""]])
      for (const colorScheme of ["light", "dark"]) {
        await p.setViewportSize({ width, height: 900 });
        await p.emulateMedia({ colorScheme });
        for (const [etat, chemin] of [["decochee", "/login"], ["cochee", "/login"], ["sortie", "/login?compte=sorti"]]) {
          await p.goto(s.base + chemin);
          if (zoom) await p.evaluate((z) => (document.documentElement.style.fontSize = z), zoom);
          if (etat === "cochee") await p.check("input[name=partage]");
          await p.waitForTimeout(700);
          const large = await p.evaluate(() => document.documentElement.scrollWidth > innerWidth);
          assert.ok(!large, `${etat} ${nom} : pas de défilement de côté`);
          await p.screenshot({ path: join(process.env.CAPTURES, `${etat}-${nom}-${colorScheme}.png`), fullPage: true });
        }
      }
  await ctx.close();
  console.log("ordinateur-partage : ok");
} finally {
  await s.arreter();
}
