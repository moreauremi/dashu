// Après une déconnexion, « précédent » ne montre plus rien du compte parti. Dans Chromium, contre le vrai dashu.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/deconnexion.mjs <binaire dashu> [port]
//
// Chromium sans écran n'a pas de page figée (bfcache) : on rejoue ses deux événements, `pagehide` puis `pageshow`
// avec `persisted`, sur une page restée ouverte pendant que la session change dans un autre onglet.
// Un vrai retour dans Safari reste à essayer à la main.
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";

const [bin, port = "3990"] = process.argv.slice(2);
const A = "camille@demo.invalid";
const B = "leo@demo.invalid";
const MDP = "mot-de-passe-de-test-12";
const s = await demarrer({
  bin,
  port: Number(port),
  staticDir: new URL("../../static", import.meta.url).pathname,
  env: { ALLOWED_EMAILS: `${A},${B}` },
  preparer: ({ cli }) => {
    cli(["set-password", B], MDP + "\n");
    return [];
  },
});
try {
  const connecter = async (p, email) => {
    await p.goto(`${s.base}/login`);
    await p.fill("input[name=email]", email);
    await p.fill("input[name=password]", MDP);
    await Promise.all([p.waitForNavigation(), p.click("button[type=submit]")]);
  };
  const deconnecter = async (p) => {
    await p.goto(`${s.base}/plus`);
    await Promise.all([p.waitForURL(/\/login/), p.locator("form[action='/logout'] button:visible").first().click()]);
  };
  // innerText ne rend que ce qui est visible.
  const texte = (p) => p.evaluate(() => document.body.innerText);
  const quitter = (p) => p.evaluate(() => dispatchEvent(new PageTransitionEvent("pagehide", { persisted: true })));
  // Rend le texte visible juste après `pageshow`, avant toute réponse du serveur.
  const revenir = (p) =>
    p.evaluate(() => {
      window.temoin = 1;
      dispatchEvent(new PageTransitionEvent("pageshow", { persisted: true }));
      return document.body.innerText;
    });
  const rechargee = (p) => p.waitForFunction(() => window.temoin === undefined && document.readyState === "complete");
  const telephone = { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true };
  // Un compte connecté, sa page « Plus » (nom et adresse) quittée et figée, et un second onglet. Sans `etat`, une
  // session neuve : le serveur n'accepte que 5 connexions d'affilée, le fichier n'en fait pas plus.
  const pageFigee = async (etat) => {
    const ctx = await s.nav.newContext({ ...telephone, storageState: etat });
    const p = await ctx.newPage();
    if (!etat) await connecter(p, A);
    await p.goto(`${s.base}/plus`);
    assert.ok((await texte(p)).includes(A), "témoin : la page montre l'adresse du compte");
    await quitter(p);
    assert.equal((await texte(p)).trim(), "", "la page se fige déjà cachée");
    return { ctx, p, autre: await ctx.newPage() };
  };

  // 1. Toujours connecté : la page se remontre telle quelle, sans se recharger, au même défilement.
  {
    const { ctx, p } = await pageFigee(s.etat);
    await p.evaluate(() => scrollTo(0, 60));
    const avant = await p.evaluate(() => scrollY);
    const debut = Date.now();
    assert.equal((await revenir(p)).trim(), "", "rien avant la réponse du serveur");
    await p.waitForFunction((a) => document.body.innerText.includes(a), A);
    console.log(`retour connecté : ${Date.now() - debut} ms`);
    assert.equal(await p.evaluate(() => window.temoin), 1, "la page n'a pas été rechargée");
    assert.equal(await p.evaluate(() => scrollY), avant, "le défilement est gardé");
    await ctx.close();
  }

  // 2. Déconnecté dans un autre onglet : la page ne montre rien et part vers la connexion.
  {
    const { ctx, p, autre } = await pageFigee();
    await deconnecter(autre);
    assert.equal((await revenir(p)).trim(), "");
    await p.waitForURL(/\/login/);
    assert.ok(!(await texte(p)).includes(A));
    await ctx.close();
  }

  // 3. Un autre compte s'est connecté : la page du premier laisse la place à celle du second.
  {
    const { ctx, p, autre } = await pageFigee();
    await deconnecter(autre);
    await connecter(autre, B);
    assert.equal((await revenir(p)).trim(), "");
    await rechargee(p);
    assert.ok(!(await p.content()).includes(A));
    await ctx.close();
  }

  // 4. Réseau coupé : rien, même encore connecté.
  {
    const { ctx, p } = await pageFigee(s.etat);
    await ctx.setOffline(true);
    assert.equal((await revenir(p)).trim(), "");
    await p.waitForFunction(() => window.temoin === undefined).catch(() => {});
    assert.ok(!(await texte(p).catch(() => "")).includes(A));
    await ctx.close();
  }

  // 5. Plusieurs vrais « précédent » après la déconnexion ; l'historique des commandes (D11) est effacé.
  {
    const ctx = await s.nav.newContext(telephone);
    const p = await ctx.newPage();
    await connecter(p, A);
    for (const page of ["/plus", "/notes", "/settings/compte"]) await p.goto(s.base + page);
    await p.evaluate(() => {
      localStorage.setItem("dashu.commandes", '["/note secret"]');
      sessionStorage.setItem("dashu:defilement", '{"/notes?q=secret":3}');
    });
    await deconnecter(p);
    assert.deepEqual(
      await p.evaluate(() => [localStorage.getItem("dashu.commandes"), sessionStorage.getItem("dashu:defilement")]),
      [null, null],
      "les commandes et les pages parcourues sont oubliées",
    );
    for (let i = 1; i <= 4; i++) {
      await p.goBack().catch(() => {});
      await p.waitForLoadState("load");
      assert.ok(!(await p.content()).includes(A), `« précédent » n° ${i} : rien du compte parti`);
    }
    await ctx.close();
  }
  console.log("deconnexion : ok");
} finally {
  await s.arreter();
}
