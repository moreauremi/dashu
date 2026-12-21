// Le verre du téléphone (lot 1 de la refonte v14), dans un vrai navigateur et contre le vrai dashu :
//  - un changement d'onglet n'a ni glissement ni animation de page, même juste après un changement d'espace (data-slide) ;
//  - une page ouverte par un lien est « empilée » (elle glisse), « < » glisse en sens inverse, le « précédent » du
//    navigateur (le geste de Safari, déjà animé) non ;
//  - la pastille est derrière l'onglet actif, aucun libellé de la barre n'est coupé ;
//  - la pastille d'espace et la barre se replient quand la page a défilé (une sentinelle, aucun écouteur de défilement) ;
//  - tous les champs font 16 px au moins (sinon iOS zoome en écrivant) ;
//  - le bureau n'est pas touché (pas de verre, pas de barre flottante).
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/verre-ios.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";

const [bin, port = "3983"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
try {
  for (let i = 0; i < 14; i++) await s.api("POST", "/notes", { title: `Note ${i}`, body_md: `Texte ${i}`, space: "perso" });
  const calme = ".splash { display: none !important; }";
  const erreurs = [];
  const contexte = (largeur) =>
    s.nav.newContext({ viewport: { width: largeur, height: 844 }, storageState: s.etat, bypassCSP: true, hasTouch: largeur < 600, isMobile: largeur < 600 });
  const ouvrir = async (ctx, chemin) => {
    const p = await ctx.newPage();
    p.on("pageerror", (e) => erreurs.push(String(e)));
    await p.goto(`${s.base}${chemin}`);
    await p.addStyleTag({ content: calme });
    return p;
  };

  const tel = await contexte(390);
  // Ce que <html> porte à chaque View Transition (lu après verre.js, qui pose data-nav).
  await tel.addInitScript(() => {
    window.__vt = [];
    window.__vues = [];
    const vraie = document.startViewTransition.bind(document);
    document.startViewTransition = (f) => {
      const v = vraie(f);
      window.__vues.push(v);
      return v;
    };
    document.addEventListener("htmx:beforeTransition", () => setTimeout(() => window.__vt.push({ nav: document.documentElement.dataset.nav ?? "", slide: document.documentElement.dataset.slide ?? "" }), 0));
  });
  const p = await ouvrir(tel, "/e/perso/notes");
  const dernier = () => p.evaluate(() => window.__vt.at(-1));

  // ---- Onglet : pas de glissement, même avec un data-slide resté sur <html> (800 ms après un changement d'espace)
  await p.evaluate(() => (document.documentElement.dataset.slide = "next"));
  await p.tap(".tabbar a.tab:not([aria-current]) >> nth=0");
  await p.waitForFunction(() => window.__vt.length === 1);
  assert.deepEqual(await dernier(), { nav: "tab", slide: "" }, "changement d'onglet : data-nav=tab, aucun data-slide");

  // ---- Page ouverte par un lien : empilée
  await p.goto(`${s.base}/e/perso/notes`);
  await p.evaluate(() => (window.__vt = []));
  await p.tap(".ios-note >> nth=0");
  await p.waitForSelector(".editor-page");
  await p.waitForFunction(() => window.__vt.length >= 1);
  assert.equal((await dernier()).nav, "empile");

  // ---- « < » : glissement en sens inverse, liste prête et à sa place ; « précédent » du navigateur : aucune animation de plus
  const vues = () => p.evaluate(() => window.__vues.length);
  await p.goto(`${s.base}/e/perso/notes`);
  await p.evaluate(() => scrollTo(0, 300));
  await p.waitForFunction(() => document.getElementById("app").classList.contains("mini"));
  await p.locator(".ios-note >> nth=7").evaluate((a) => a.click());
  await p.waitForSelector(".editor-page");
  await p.evaluate(() => Promise.allSettled(window.__vues.map((v) => v.finished)));
  const avant = await vues();
  await p.tap(".editor-head > a[data-retour]");
  await p.waitForSelector(".ios-notes");
  assert.equal(await vues(), avant + 1, "un retour, une transition");
  const anims = await p.evaluate(async () => {
    await window.__vues.at(-1).ready;
    return document.getAnimations().filter((a) => /(old|new)\(root\)$/.test(a.effect.pseudoElement)).map((a) => [a.effect.pseudoElement, a.animationName, a.effect.getTiming().direction]);
  });
  assert.deepEqual(anims.sort(), [["::view-transition-new(root)", "vt-dessous", "reverse"], ["::view-transition-old(root)", "vt-dessus", "reverse"]]);
  assert.equal(await p.evaluate(() => scrollY), 300, "la liste retrouve son défilement");
  await p.evaluate(() => window.__vues.at(-1).finished);
  await p.locator(".ios-note >> nth=7").evaluate((a) => a.click());
  await p.waitForSelector(".editor-page");
  await p.evaluate(() => window.__vues.at(-1).finished);
  const avant2 = await vues();
  await p.goBack();
  await p.waitForSelector(".ios-notes");
  assert.equal(await vues(), avant2, "« précédent » du navigateur : pas de seconde animation");

  // ---- Barre : la pastille est derrière l'icône, aucun libellé coupé
  assert.equal(await p.evaluate(() => getComputedStyle(document.querySelector(".tab[aria-current]"), "::before").zIndex), "-1");
  assert.deepEqual(await p.evaluate(() => [...document.querySelectorAll(".tabbar .lb")].filter((l) => l.scrollWidth > l.clientWidth).map((l) => l.textContent)), []);

  // ---- Champs : 16 px au moins (note, liste, recherche, ajout de tag)
  const petits = async (pg) =>
    pg.evaluate(() =>
      [...document.querySelectorAll("input:not([type=hidden]):not([type=checkbox]):not([type=radio]):not([type=range]):not([type=file]), textarea, select")]
        .filter((e) => e.offsetParent !== null || getComputedStyle(e).position === "fixed")
        .map((e) => [e.name || e.className || e.tagName, parseFloat(getComputedStyle(e).fontSize)])
        .filter(([, px]) => px < 16),
    );
  assert.deepEqual(await petits(p), [], "note : tous les champs à 16 px au moins");
  await p.goto(`${s.base}/e/perso/notes`);
  assert.deepEqual(await petits(p), [], "liste : tous les champs à 16 px au moins");
  assert.ok(await p.locator(".tag-add input").count() === 0 || (await p.locator(".tag-add input").first().evaluate((e) => parseFloat(getComputedStyle(e).fontSize))) >= 16);

  // ---- Repli : la sentinelle sort de l'écran, la pastille et la barre se replient
  assert.equal(await p.locator(".mnav").getAttribute("data-sc"), null, "en haut : pastille dépliée");
  assert.equal(await p.evaluate(() => document.getElementById("app").classList.contains("mini")), false);
  await p.evaluate(() => window.scrollTo(0, 600));
  await p.waitForFunction(() => document.querySelector(".mnav").hasAttribute("data-sc"), null, { timeout: 4000 });
  await p.waitForFunction(() => document.getElementById("app").classList.contains("mini"), null, { timeout: 4000 });
  assert.ok(await p.locator(".minibar").isVisible(), "barre repliée : deux ronds");
  await p.waitForFunction(() => !document.querySelector(".mnav .pastille").classList.contains("mph"), null, { timeout: 3000 }); // fin du morphing (360 ms)
  const pastille = await p.locator(".mnav .pastille").boundingBox();
  assert.ok(Math.abs(pastille.width - pastille.height) < 2, `la pastille est ronde : ${JSON.stringify(pastille)}`);
  assert.ok(pastille.width >= 44 && pastille.height >= 44, "cible de 44 px au moins");
  // Retour en haut : tout se redéplie.
  await p.evaluate(() => window.scrollTo(0, 0));
  await p.waitForFunction(() => !document.querySelector(".mnav").hasAttribute("data-sc") && !document.getElementById("app").classList.contains("mini"), null, { timeout: 4000 });
  // Une recherche en cours garde sa barre quand la page défile (cachée, elle perdrait le clavier).
  await p.locator(".bar-search input").focus();
  await p.evaluate(() => window.scrollTo(0, 600));
  await p.waitForFunction(() => document.querySelector(".mnav").hasAttribute("data-sc"));
  assert.equal(await p.evaluate(() => document.getElementById("app").classList.contains("mini")), false);
  assert.ok(await p.evaluate(() => document.activeElement.matches(".bar-search input")));
  // Aucun écouteur de défilement posé par verre.js : le défilement passe par un IntersectionObserver.
  const src = await (await fetch(`${s.base}/static/js/app.js`)).text();
  assert.ok(!/verre[^]{0,4000}addEventListener\(["']scroll/.test(src.split("function initVerre")[1] ?? ""), "pas d'écouteur de défilement dans initVerre");
  await tel.close();

  // ---- Bureau : ni verre, ni barre flottante, ni barre repliée
  const bureau = await contexte(1280);
  const b = await ouvrir(bureau, "/e/perso/notes");
  for (const sel of [".tabbar", ".minibar", ".bar-search .gbtn", ".mnav", ".ios-plus"]) {
    assert.equal(await b.locator(sel).first().isVisible().catch(() => false), false, `bureau : ${sel} caché`);
  }
  assert.equal(await b.evaluate(() => getComputedStyle(document.querySelector(".searchbar")).backdropFilter), "none", "bureau : la recherche n'a pas de verre");
  await bureau.close();

  assert.deepEqual(erreurs, [], "aucune erreur JavaScript");
  console.log("verre-ios : OK");
} finally {
  await s.arreter();
}
