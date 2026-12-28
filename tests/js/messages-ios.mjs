// La messagerie sur téléphone, dans un vrai navigateur et contre le vrai dashu : deux élèves d'une même école.
// La capsule de saisie est à l'écran et se touche aux trois tailles d'interface, à 390 et à 320 pt ; à deux, le nom
// n'est pas répété au-dessus des messages ; un lien de Survol porte son nom dans la bulle, la citation et l'aperçu ;
// un message arrive en direct ; la première ouverture demande l'accord ; une coupure ne perd ni ne double rien ; l'appui long ouvre les actions.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/messages-ios.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";
import { sql } from "./graines.mjs";

const [bin, port = "3994"] = process.argv.slice(2);
const MDP = "mot-de-passe-de-test-12";
const [ALINE, BRUNO] = ["aline@ecole.test", "bruno@ecole.test"];
const attendre = (ms) => new Promise((r) => setTimeout(r, ms));

const s = await demarrer({
  bin,
  port: Number(port),
  staticDir: new URL("../../static", import.meta.url).pathname,
  env: { MESSAGERIE_ACTIVE: "1", SIGNALEMENT_ACTIF: "1", ALLOWED_EMAILS: `camille@demo.invalid,${ALINE},${BRUNO}` },
  preparer: ({ cli, dir, env }) => {
    // Les adresses dans la base plutôt que dans l'environnement : `organisation creer` y ajoute la sienne.
    cli(["allowed-emails", "from-env"]);
    delete env.ALLOWED_EMAILS;
    cli(["organisation", "creer", "École d'essai", "ecole.test", "direction@ecole.test"]);
    cli(["organisation", "annuaire", "1", "on"]);
    cli(["organisation", "messagerie", "1", "on"]);
    for (const email of [ALINE, BRUNO]) cli(["set-password", email], `${MDP}\n`);
    for (const [email, prenom] of [[ALINE, "Aline"], [BRUNO, "Bruno"]])
      sql(dir, `UPDATE users SET organisation_id = 1, first_name = '${prenom}', last_name = 'Essai', username = '${prenom.toLowerCase()}.essai', launch_screen = 0, visite_vue_le = 1 WHERE email = '${email}';`);
  },
});

const erreurs = [];
async function entrer(email, options) {
  const ctx = await s.nav.newContext({ locale: "fr-FR", ...options });
  const p = await ctx.newPage();
  p.on("pageerror", (e) => erreurs.push(`${email} ${e}`));
  await p.goto(`${s.base}/login`);
  await p.fill("input[name=email]", email);
  await p.fill("input[name=password]", MDP);
  await Promise.all([p.waitForNavigation(), p.click("button[type=submit]")]);
  return p;
}
const api = (p, methode, chemin, corps) =>
  p.evaluate(
    async ([methode, chemin, corps]) => {
      const entetes = JSON.parse(document.getElementById("app").getAttribute("hx-headers"));
      const r = await fetch(`/messages/api${chemin}`, {
        method: methode,
        headers: { ...entetes, "Content-Type": "application/json" },
        body: corps ? JSON.stringify(corps) : undefined,
      });
      if (!r.ok) throw new Error(`${methode} ${chemin} : ${r.status} ${await r.text()}`);
      return r.status === 204 ? null : r.json();
    },
    [methode, chemin, corps],
  );

try {
  const tel = { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true };
  const aline = await entrer(ALINE, tel);
  const bruno = await entrer(BRUNO, { viewport: { width: 1280, height: 800 } });
  // Première ouverture : la page d'accord, puis Messages.
  for (const p of [aline, bruno]) {
    await p.goto(`${s.base}/messages`);
    // La page peut changer par un échange htmx sans vraie navigation : on attend que le formulaire d'accord parte.
    await p.click('form[action="/messages/accord"] button');
    await p
      .locator('form[action="/messages/accord"]')
      .waitFor({ state: "detached", timeout: 10000 })
      .catch(async () => {
        throw new Error(`accord pas pris : ${p.url()} · ${(await p.locator("body").innerText()).slice(0, 400)}`);
      });
  }
  const [autre] = await api(aline, "GET", "/people");
  const { id } = await api(aline, "POST", "/conversations", { user: autre.id });
  let n = 0;
  const ecrire = (p, text, reply_to, c = id) => api(p, "POST", `/conversations/${c}/messages`, { text, key: `essai-ios-${n++}`, reply_to });
  const plan = await ecrire(bruno, `Le plan : ${s.base}/e/ecole/notes/1`);
  await ecrire(aline, "Vu.", plan.id);
  await ecrire(bruno, `Et le fichier ${s.base}/files/2`);

  // Le nom du lien, jamais son adresse, dans l'aperçu, la bulle et la citation.
  await aline.goto(`${s.base}/messages`);
  assert.match(await aline.locator(".msg-liste .ios-s").first().innerText(), /Et le fichier Fichier de Survol/);
  await aline.goto(`${s.base}/messages/${id}`);
  assert.equal(await aline.locator(".msg-citation span").innerText(), "Le plan : Note de Survol");
  // Le lien est une carte, une phrase si la note n'est pas à Aline, ou le lien simple (le temps que la carte arrive) : jamais une adresse.
  await aline.locator(".msg-lien, a.msg-carte, .msg-carte-refus").first().waitFor();
  await aline.waitForTimeout(800);
  const ouvrable = aline.locator("a.msg-lien, a.msg-carte").first();
  if (await ouvrable.count()) assert.equal(await ouvrable.getAttribute("href"), "/notes/1");
  assert.ok(!(await aline.locator("ol[data-messages]").innerText()).includes("http"), "aucune adresse brute");
  // À deux, le nom reste pour les lecteurs d'écran seulement.
  assert.equal(await aline.locator(".msg-nom b:not(.sr-only)").count(), 0);

  // La capsule, aux trois tailles, page chargée avec le réglage.
  for (const taille of ["", "normal", "large"]) {
    sql(s.dir, `UPDATE users SET ui_size = ${taille ? `'${taille}'` : "NULL"} WHERE email = '${ALINE}';`);
    for (const width of [390, 320]) {
      const quoi = `taille « ${taille || "normale"} », ${width} pt`;
      await aline.setViewportSize({ width, height: 844 });
      await aline.goto(`${s.base}/messages/${id}`);
      const vu = await aline.evaluate(() => {
        const touche = (sel) => {
          const e = document.querySelector(sel);
          const r = e.getBoundingClientRect();
          return { dedans: r.top >= 0 && r.left >= 0 && r.bottom <= innerHeight && r.right <= innerWidth, dessus: e.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)) };
        };
        return {
          taille: document.getElementById("app").dataset.size || "",
          champ: touche(".msg-saisie textarea"),
          envoi: touche(".msg-envoi"),
          retour: touche(".mnav [data-retour]"),
          large: document.documentElement.scrollWidth - innerWidth,
          corps: parseFloat(getComputedStyle(document.querySelector(".msg-saisie textarea")).fontSize),
        };
      });
      assert.equal(vu.taille, taille, quoi);
      for (const sel of ["champ", "envoi", "retour"]) assert.deepEqual(vu[sel], { dedans: true, dessus: true }, `${sel}, ${quoi}`);
      assert.ok(vu.large <= 0, `débordement, ${quoi}`);
      assert.ok(vu.corps >= 16, `champ à ${vu.corps} px, ${quoi}`);
    }
  }
  // Taille changée page ouverte (Réglages, retour) : la capsule suit.
  await aline.evaluate(() => (document.getElementById("app").dataset.size = "normal"));
  await aline.evaluate(() => (document.getElementById("app").dataset.size = "large"));
  assert.ok(await aline.evaluate(() => document.querySelector(".msg-envoi").getBoundingClientRect().bottom <= innerHeight), "taille changée page ouverte");
  sql(s.dir, `UPDATE users SET ui_size = NULL WHERE email = '${ALINE}';`);
  await aline.setViewportSize(tel.viewport);
  await aline.goto(`${s.base}/messages/${id}`);

  // En direct.
  await attendre(500);
  await ecrire(bruno, "En direct");
  await aline.getByText("En direct", { exact: true }).last().waitFor({ timeout: 5000 });

  // Réseau coupé : l'échec se voit, puis tout repart une seule fois, dans l'ordre.
  await aline.context().setOffline(true);
  for (const texte of ["Premier", "Second"]) {
    await aline.fill(".msg-saisie textarea", texte);
    await aline.tap(".msg-envoi");
  }
  await aline.locator(".msg-attente .msg-erreur").nth(1).waitFor({ timeout: 5000 });
  await aline.context().setOffline(false);
  await aline.locator(".msg-attente").first().waitFor({ state: "detached", timeout: 40000 });
  await aline.waitForFunction(() => !document.querySelector(".msg-attente"), null, { timeout: 40000 });
  const { messages } = await api(aline, "GET", `/conversations/${id}`);
  assert.deepEqual(messages.slice(-2).map((m) => m.text), ["Premier", "Second"]);
  assert.equal(messages.filter((m) => m.text === "Premier").length, 1);

  // Appui long sur la bulle : la feuille d'actions, sans « … » à l'écran.
  assert.ok((await aline.locator(".msg-plus").first().boundingBox()).width <= 1);
  const boite = await aline.locator(".msg-bulle").last().boundingBox();
  const cdp = await aline.context().newCDPSession(aline);
  await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x: boite.x + 20, y: boite.y + 15 }] });
  // Le doigt reste posé jusqu'à la feuille : relevé avant les 380 ms de la page, ce serait un simple toucher.
  await aline.getByText("Copier le texte").waitFor({ timeout: 3000 });
  await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
  await aline.getByText("Copier le texte").waitFor({ timeout: 3000 });

  assert.deepEqual(erreurs, []);
  console.log("messages-ios : OK");
} finally {
  await s.arreter();
}
