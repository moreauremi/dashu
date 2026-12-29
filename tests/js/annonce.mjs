// La fenêtre d'une annonce, au navigateur : elle s'ouvre à l'Accueil, joue son animation sans gêner les clics, ne revient
// pas pendant la même ouverture, et se tait après « J'ai compris ». node tests/js/annonce.mjs <binaire> <port> [static] [captures]
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";

const [bin, port, staticDir = "static", captures] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir });
const attendre = (ms) => new Promise((r) => setTimeout(r, ms));
const fenetre = "dialog[data-annonce]:modal";

let code = 0;
try {
  const ctx = await s.nav.newContext({ viewport: { width: 1280, height: 800 }, storageState: s.etat });
  const p = await ctx.newPage();
  const erreurs = [];
  p.on("pageerror", (e) => erreurs.push(String(e)));
  p.on("console", (m) => m.type() === "error" && erreurs.push(m.text()));
  const publier = async (animation) => {
    await p.goto(`${s.base}/settings/instance/annonces`);
    const csrf = await p.locator('form[action="/settings/instance/annonces"] [name=_csrf]').inputValue();
    if (captures) await p.screenshot({ quality: 50, path: `${captures}/formulaire.jpg`, fullPage: true });
    const form = { _csrf: csrf, titre: `Tu peux inviter (${animation})`, texte: "Trois coupons pour toi.\nLes places sont limitées.", lien: "/cgu", fin: "2099-01-01", animation };
    assert.ok((await p.request.post(`${s.base}/settings/instance/annonces`, { form })).ok());
  };

  for (const animation of ["confettis", "feux", "etoiles"]) {
    await publier(animation);
    await p.goto(s.base);
    await p.locator(fenetre).waitFor();
    assert.equal(await p.locator(fenetre).count(), 1);
    assert.equal(await p.locator("canvas.annonce-effet").count(), 1, `${animation} : le canevas est là`);
    await attendre(900);
    const peint = await p.evaluate(() => {
      const t = document.querySelector("canvas.annonce-effet");
      return t.getContext("2d").getImageData(0, 0, t.width, t.height).data.some((v) => v > 0);
    });
    assert.ok(peint, `${animation} : quelque chose est dessiné`);
    if (captures) await p.screenshot({ quality: 50, path: `${captures}/${animation}.jpg` });
    if (animation !== "etoiles") {
      // Le bouton répond pendant l'animation.
      await p.locator(fenetre).getByRole("button", { name: "J'ai compris" }).click();
      await p.locator(fenetre).waitFor({ state: "detached" });
    }
  }

  // « Plus tard » : fermée, elle ne revient pas en changeant de page, mais à la prochaine ouverture.
  await p.locator(fenetre).getByRole("button", { name: "Plus tard" }).click();
  await p.locator("canvas.annonce-effet").waitFor({ state: "detached", timeout: 8000 });
  await p.locator('a[href="/tasks"]:visible').first().click();
  await p.waitForURL("**/tasks");
  await p.goBack();
  await attendre(800);
  assert.equal(await p.locator(fenetre).count(), 0, "pas deux fois dans la même ouverture");

  // Animations réduites, au téléphone : la fenêtre, sans animation.
  await p.emulateMedia({ reducedMotion: "reduce" });
  await p.setViewportSize({ width: 375, height: 700 });
  await p.goto(s.base);
  await p.locator(fenetre).waitFor();
  await attendre(200);
  assert.equal(await p.locator("canvas.annonce-effet").count(), 0);
  if (captures) await p.screenshot({ quality: 50, path: `${captures}/telephone.jpg` });
  await p.locator(fenetre).getByRole("button", { name: "J'ai compris" }).click();
  await p.locator(fenetre).waitFor({ state: "detached" });
  await p.goto(s.base);
  await attendre(800);
  assert.equal(await p.locator("dialog[data-annonce]").count(), 0, "plus rien après « J'ai compris »");
  assert.deepEqual(erreurs, []);
  console.log("annonce : ok");
} catch (e) {
  code = 1;
  console.log(e);
} finally {
  await s.arreter();
}
process.exitCode = code;
