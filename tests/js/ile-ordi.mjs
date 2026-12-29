// L'île des espaces, au navigateur (ordinateur) : la pastille coule sans saut, survit au changement de page, suit le
// trackpad, et ne laisse rien derrière elle. node tests/js/ile-ordi.mjs <binaire> <port> [dossier static] [captures]
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";

const [bin, port, staticDir = "static", captures] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir });
const attendre = (ms) => new Promise((r) => setTimeout(r, ms));

/** Relève, à chaque image, les bords de la pastille (px, fenêtre) et l'adresse. */
const relever = () => {
  const releve = (window.releve = []);
  const tour = (t) => {
    if (window.releve !== releve) return;
    const ile = document.querySelector("[data-island]");
    const b = ile?.querySelector('.isl-btn[aria-current="true"]');
    if (b) {
      const r = b.getBoundingClientRect();
      const px = (n) => (ile.classList.contains("is-mouv") ? parseFloat(b.style.getPropertyValue(n)) || 0 : 0);
      window.releve.push({ t, g: r.left + px("--g"), d: r.right - px("--d"), l: ile.getBoundingClientRect().width, m: ile.classList.contains("is-mouv"), ou: location.pathname });
    }
    if (window.releve.length < 400) requestAnimationFrame(tour);
  };
  requestAnimationFrame(tour);
};

function verifier(nom, releve) {
  const mouv = releve.filter((x) => x.m);
  const sauts = releve.slice(1).map((x, i) => ({ s: Math.max(Math.abs(x.g - releve[i].g), Math.abs(x.d - releve[i].d)), dt: x.t - releve[i].t }));
  const saut = Math.max(...sauts.map((x) => x.s));
  const course = Math.abs(releve.at(-1).g - releve[0].g);
  const dts = mouv.slice(1).map((x, i) => x.t - mouv[i].t).sort((a, b) => a - b);
  console.log(nom, JSON.stringify({ images: mouv.length, duree: Math.round(mouv.at(-1)?.t - mouv[0]?.t), saut: Math.round(saut), course: Math.round(course), median: +dts[dts.length >> 1]?.toFixed(1), pire: +dts.at(-1)?.toFixed(1) }));
  if (captures) console.log(releve.filter((x, i) => x.m || releve[i + 1]?.m || (i && Math.abs(x.g - releve[i - 1].g) + Math.abs(x.l - releve[i - 1].l) > 1)).map((x) => `${Math.round(x.t - releve[0].t)}:${Math.round(x.g)}-${Math.round(x.d)}/${Math.round(x.l)}`).join(" "));
  assert.ok(mouv.length > 8, `${nom} : il y a un mouvement`);
  assert.ok(saut < Math.max(30, course * 0.45), `${nom} : saut de ${saut} px`);
  assert.ok(!releve.at(-1).m, `${nom} : l'île revient au repos`);
}

let code = 0;
try {
  const ctx = await s.nav.newContext({ viewport: { width: 1280, height: 800 }, storageState: s.etat, deviceScaleFactor: 2 });
  const p = await ctx.newPage();
  const erreurs = [];
  p.on("pageerror", (e) => erreurs.push(String(e)));
  p.on("console", (m) => m.type() === "error" && erreurs.push(m.text()));
  await p.goto(`${s.base}/tasks`);
  await attendre(600);
  const boutons = p.locator("[data-island] .isl-btn");
  const actif = () => boutons.evaluateAll((l) => l.findIndex((b) => b.getAttribute("aria-current") === "true"));
  const dernier = (await boutons.count()) - 1;
  assert.equal(await actif(), 0);

  // Un clic, d'un bout à l'autre : la page est remplacée en route.
  await p.evaluate(relever);
  await boutons.nth(dernier).click();
  await attendre(1500);
  verifier("clic", await p.evaluate(() => window.releve.slice(0, -1)));
  assert.equal(await actif(), dernier);
  assert.equal(await p.locator("[data-island] [style], [data-island][style]").count(), 0, "rien ne reste");

  // Un second clic détourne le premier.
  await p.evaluate(relever);
  await p.evaluate(() => {
    const l = document.querySelectorAll("[data-island] .isl-btn");
    l[0].click();
    setTimeout(() => document.querySelectorAll("[data-island] .isl-btn")[1].click(), 70);
  });
  await attendre(1800);
  verifier("détourné", await p.evaluate(() => window.releve.slice(0, -1)));

  // Le trackpad : la pastille s'étire avec le geste, et revient s'il s'arrête avant.
  await p.goto(`${s.base}/e/perso/tasks`);
  await p.waitForFunction(() => !document.querySelector("[data-splash]"));
  await attendre(1000);
  await p.mouse.move(700, 600);
  const depart = await actif();
  await p.evaluate(relever);
  // Densité 2 : la page reçoit la moitié du geste.
  for (let i = 0; i < 8; i++) {
    await p.mouse.wheel(50, 0);
    await attendre(25);
  }
  const tendue = await p.evaluate(() => window.releve.at(-1));
  if (captures) console.log("geste", await p.evaluate(() => window.releve.map((x) => `${Math.round(x.g)}-${Math.round(x.d)}`).join(" ")));
  if (captures) await p.locator("[data-island]").screenshot({ path: `${captures}/geste.png` });
  await attendre(900);
  const geste = await p.evaluate(() => window.releve);
  assert.ok(tendue.d - tendue.g > geste[0].d - geste[0].g + 8, "la pastille s'étire avec le geste");
  assert.equal(await actif(), depart, "geste trop court : même espace");
  assert.ok(!geste.at(-1).m && Math.abs(geste.at(-1).g - geste[0].g) < 1, "elle revient à sa place");
  for (let i = 0; i < 16; i++) {
    await p.mouse.wheel(60, 0);
    await attendre(16);
  }
  await attendre(1200);
  assert.equal(await actif(), depart + 1, "geste entier : espace voisin");

  // Animations réduites : aucun mouvement.
  await p.emulateMedia({ reducedMotion: "reduce" });
  await boutons.nth(0).click();
  assert.equal(await p.locator(".island.is-mouv").count(), 0);
  await attendre(500);
  await p.emulateMedia({ reducedMotion: "no-preference" });

  if (captures) {
    for (let i = 0; i < 7; i++) {
      await p.goto(`${s.base}/e/perso/tasks`);
      await attendre(400);
      await p.route("**/space", async (r) => (await attendre(600), r.continue().catch(() => {})));
      await p.evaluate(({ dernier, image }) => {
        // Fige le mouvement après `image` images.
        const vrai = window.requestAnimationFrame.bind(window);
        let n = 0;
        window.requestAnimationFrame = (f) => (n++ < image ? vrai(f) : 0);
        document.querySelectorAll("[data-island] .isl-btn")[dernier].click();
      }, { dernier, image: i * 3 });
      await attendre(450);
      const c = await p.locator("[data-island]").boundingBox();
      await p.screenshot({ path: `${captures}/film-${i}.png`, clip: { x: 440, y: c.y - 8, width: 400, height: c.height + 16 } });
      await p.unrouteAll({ behavior: "ignoreErrors" });
    }
  }
  // Une transition de page coupée par la suivante n'est pas une erreur.
  await p.evaluate(() => {
    document.startViewTransition(() => {});
    document.startViewTransition(() => {});
  });
  await attendre(500);
  assert.deepEqual(erreurs, []);
  console.log("ile-ordi : ok");
} catch (e) {
  code = 1;
  console.log(e);
} finally {
  await s.arreter();
}
process.exitCode = code;
