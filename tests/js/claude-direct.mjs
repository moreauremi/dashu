// Claude (le connecteur, par la même fonction que l'API) écrit dans une note que deux personnes ont ouverte et où elles
// tapent : son texte arrive chez elles sans recharger, et aucun mot ne se perd, ni les leurs, ni les siens.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/claude-direct.mjs <binaire dashu> [port]
//   FOIS=20 : rejoue l'essai de perte ; MESURE=1 : compte les pertes sans s'arrêter à la première (avant / après).
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";
import { sql } from "./graines.mjs";

const [bin, port = "3997"] = process.argv.slice(2);
const FOIS = Number(process.env.FOIS || 1);
const MESURE = Boolean(process.env.MESURE);
const AUTRE = "sacha@demo.invalid";
const MDP = "mot-de-passe-de-test-12";
const attendre = (ms) => new Promise((r) => setTimeout(r, ms));
const s = await demarrer({
  bin,
  port: Number(port),
  staticDir: new URL("../../static", import.meta.url).pathname,
  env: { ALLOWED_EMAILS: `camille@demo.invalid,${AUTRE}` },
  preparer: ({ cli }) => void cli(["set-password", AUTRE], `${MDP}\n`),
});
const erreurs = [];
let etape = "départ";

/** 200 caractères : cinquante mots tous différents, « c00 c01 … ». */
const mots = (lettre) => Array.from({ length: 50 }, (_, i) => `${lettre}${String(i).padStart(2, "0")}`);
const manquants = (texte, liste) => liste.filter((mot) => !texte.includes(mot));
const vu = (page) => page.evaluate(() => document.querySelector(".ProseMirror")?.innerText.replace(/\u00a0/g, " ") ?? "");
/** Le texte seul, sans les noms des curseurs. */
const lignes = (page) => page.evaluate(() => {
  const copie = document.querySelector(".ProseMirror").cloneNode(true);
  copie.querySelectorAll(".live-caret").forEach((c) => c.remove());
  return copie.textContent.replace(/\u00a0/g, " ");
});
const paraitre = (page, texte, delai = 4000) =>
  page.waitForFunction((t) => document.querySelector(".ProseMirror")?.textContent.includes(t), texte, { timeout: delai, polling: 10 }).then(() => true, () => false);
const etat = (page) => page.evaluate(() => `${document.querySelector("#save-status")?.dataset.state} : ${document.querySelector("#save-status")?.textContent}`);
const lire = (id) => s.api("GET", `/notes/${id}`);
const ecrire = (id, corps) => s.api("PATCH", `/notes/${id}`, corps);

const contexte = async (storageState) => {
  const ctx = await s.nav.newContext({ viewport: { width: 1280, height: 844 }, storageState });
  // Couper et rendre le réseau du canal, comme un tunnel.
  await ctx.addInitScript(() => {
    const Vrai = window.WebSocket;
    const ouverts = new Set();
    window.coupe = false;
    window.couper = (oui) => {
      window.coupe = oui;
      if (oui) for (const ws of ouverts) ws.close();
    };
    window.nouvelle = (message) => {
      for (const ws of ouverts) ws.onmessage?.({ data: JSON.stringify(message) });
    };
    window.WebSocket = class extends Vrai {
      constructor(url) {
        super(window.coupe ? url.replace("/live", "/nulle-part") : url);
        ouverts.add(this);
      }
    };
  });
  return ctx;
};

try {
  etape = "deux comptes, un espace partagé";
  const premiere = (await s.api("POST", "/notes", { title: "Départ", body_md: "x", space: "ecole" })).id;
  sql(s.dir, `INSERT INTO space_members (space_id, user_id, slug, position, joined_at)
    SELECT n.space_id, u.id, 'commun', 100, 0 FROM notes n, users u WHERE n.id = ${premiere} AND u.email = '${AUTRE}';`);
  const connexion = await s.nav.newContext({ viewport: { width: 1280, height: 844 } });
  const lp = await connexion.newPage();
  await lp.goto(`${s.base}/login`);
  await lp.fill("input[name=email]", AUTRE);
  await lp.fill("input[name=password]", MDP);
  await Promise.all([lp.waitForNavigation(), lp.click("button[type=submit]")]);
  await lp.fill("input[name=first_name]", "Sacha", { timeout: 5000 }).catch(() => {});
  await lp.click("button:has-text('Continuer')", { timeout: 4000 }).catch(() => {});
  await attendre(1500);
  await lp.click("form[action='/visite'] button", { timeout: 5000 }).catch(() => {});
  await attendre(500);
  const etatSacha = await connexion.storageState();
  await connexion.close();

  /** La même note chez les deux, prête à taper. */
  const ouvrir = async (corps, titre = "Réunion") => {
    const { id } = await s.api("POST", "/notes", { title: titre, body_md: corps, space: "ecole" });
    const pages = [];
    for (const [storage, espace] of [[s.etat, "ecole"], [etatSacha, "commun"]]) {
      const ctx = await contexte(storage);
      const p = await ctx.newPage();
      p.on("pageerror", (e) => erreurs.push(String(e)));
      await p.goto(`${s.base}/e/${espace}/notes/${id}`);
      await p.waitForSelector(".ProseMirror");
      pages.push(p);
    }
    return { id, pages, fermer: () => Promise.all(pages.map((p) => p.context().close())) };
  };
  /** Le curseur au bout du paragraphe qui contient `texte`. */
  const placer = async (page, texte) => {
    // La vue vient de prendre le curseur : pendant 20 ms, ProseMirror peut le reprendre.
    await attendre(100);
    await page.click(`.ProseMirror p:has-text("${texte}") >> nth=-1`);
    await page.keyboard.press("End");
  };
  const fini = async (n, liste) => {
    // Tout le monde a enregistré, et les deux pages montrent la même note.
    for (let i = 0; i < 60; i += 1) {
      await attendre(250);
      const [a, b] = [await lignes(n.pages[0]), await lignes(n.pages[1])];
      if (a === b && !manquants((await lire(n.id)).body_md, liste).length) break;
    }
    return [(await lire(n.id)).body_md, await lignes(n.pages[0]), await lignes(n.pages[1])];
  };

  for (let fois = 1; fois <= FOIS; fois += 1) {
    etape = `deux personnes tapent, Claude écrit trois fois (${fois})`;
    const n = await ouvrir("# Réunion\n\nIntro à revoir.\n\nCamille :\n\nSacha :\n\nFin de la note.");
    const [a, b] = n.pages;
    await placer(a, "Camille :");
    await placer(b, "Sacha :");
    const [ca, cb] = [mots("c"), mots("s")];
    const delais = [];
    const claude = (async () => {
      for (let i = 1; i <= 3; i += 1) {
        const lu = (await lire(n.id)).body_md;
        await attendre(900); // il réfléchit : la note a changé depuis
        // La troisième fois, il réécrit aussi les paragraphes où elles tapent.
        const envoi = `${lu.replace(/Intro.*/, `Intro revue ${i} par Claude.`)}\n\nPoint ${i} de Claude.`;
        const depart = Date.now();
        const rendu = await ecrire(n.id, { body_md: i < 3 ? envoi : envoi.replace("Camille :", "Avis de Camille :").replace("Sacha :", "Avis de Sacha :") });
        const reponse = Date.now() - depart;
        const la = await Promise.all([a, b].map(async (p) => ((await paraitre(p, `Point ${i} de Claude.`)) ? Date.now() - depart : null)));
        delais.push({ reponse, pages: la });
        assert.ok(MESURE || rendu.body_md.includes(`Point ${i} de Claude.`), "la réponse dit le vrai texte");
        await attendre(500);
      }
    })();
    await Promise.all([a.keyboard.type(` ${ca.join(" ")}`, { delay: 35 }), b.keyboard.type(` ${cb.join(" ")}`, { delay: 35 }), claude]);
    const siens = ["Point 1 de Claude.", "Point 2 de Claude.", "Point 3 de Claude.", "Intro revue 3 par Claude."];
    const ou = await fini(n, [...ca, ...cb, ...siens]);
    const pertes = ou.map((t) => manquants(t, [...ca, ...cb]).length);
    const deClaude = ou.map((t) => manquants(t, siens).length);
    console.log(JSON.stringify({ fois, delais, mots_perdus: { base: pertes[0], camille: pertes[1], sacha: pertes[2] }, de_claude_perdus: deClaude, etats: [await etat(a), await etat(b)] }));
    if (!MESURE) {
      assert.deepEqual([pertes, deClaude], [[0, 0, 0], [0, 0, 0]], ou[0]);
      // Chacune tape au même endroit du début à la fin, et personne n'a de doublon.
      for (const t of ou) {
        assert.ok(t.includes(`Avis de Camille : ${ca.join(" ")}`) && t.includes(`Avis de Sacha : ${cb.join(" ")}`), t);
        assert.equal(t.split("Point 2 de Claude.").length, 2, t);
      }
      assert.ok(delais.every((d) => d.pages.every((ms) => ms !== null && ms < 1000)), "moins d'une seconde");
    }
    await n.fermer();
  }

  if (!MESURE) {
    etape = "Claude réécrit les phrases où elles sont en train de taper";
    const n = await ouvrir("Le chat de Camille dort au soleil depuis ce matin.\n\nLe chien de Sacha court dans le jardin.");
    const [a, b] = n.pages;
    for (const [p, texte] of [[a, "Le chat"], [b, "Le chien"]]) {
      await p.click(`.ProseMirror p:has-text("${texte}")`);
      await p.keyboard.press("Home");
      for (let i = 0; i < 12; i += 1) await p.keyboard.press("ArrowRight");
    }
    const [ca, cb] = [mots("c"), mots("s")];
    const claude = (async () => {
      for (let i = 1; i <= 3; i += 1) {
        await lire(n.id);
        await attendre(600);
        await ecrire(n.id, { body_md: `Résumé ${i} : tout va bien.\n\nRien d'autre à dire.` });
        await attendre(700);
      }
    })();
    await Promise.all([a.keyboard.type(`${ca.join(" ")} `, { delay: 25 }), b.keyboard.type(`${cb.join(" ")} `, { delay: 25 }), claude]);
    const ou = await fini(n, [...ca, ...cb, "Résumé 3"]);
    for (const t of ou) assert.deepEqual(manquants(t, [...ca, ...cb, "Résumé 3", "Rien d'autre à dire."]), [], t);
    await n.fermer();

    etape = "une page coupée pendant que Claude écrit deux fois de suite";
    const c = await ouvrir("Camille :\n\nSacha :\n\nFin.");
    await placer(c.pages[0], "Camille :");
    await placer(c.pages[1], "Sacha :");
    await c.pages[1].keyboard.type(" avant");
    await attendre(300);
    await c.pages[1].evaluate(() => window.couper(true));
    await c.pages[1].keyboard.type(" pendant");
    await c.pages[0].keyboard.type(" ici");
    await Promise.all([ecrire(c.id, { append: "Un ajout." }), ecrire(c.id, { append: "Un autre." })]);
    await c.pages[1].keyboard.type(" encore");
    await c.pages[1].evaluate(() => window.couper(false));
    const attendu = ["Camille : ici", "Sacha : avant pendant encore", "Un ajout.", "Un autre."];
    for (const p of c.pages) for (const t of attendu) assert.ok(await paraitre(p, t, 20000), `${t} : ${await vu(p)}`);
    assert.deepEqual(manquants((await fini(c, attendu))[0], attendu), []);
    await c.fermer();

    etape = "une nouvelle arrive juste après un clic : le curseur reste où l'on a cliqué";
    const d = await ouvrir("Départ.\n\nIci :");
    await placer(d.pages[1], "Départ.");
    await attendre(300);
    await d.pages[1].evaluate(() => {
      const ici = [...document.querySelectorAll(".ProseMirror p")].at(-1);
      getSelection().collapse(ici.firstChild, ici.firstChild.length);
      // Avant que la page ait dit à ProseMirror que le curseur a bougé.
      window.nouvelle({ type: "peers", peers: [{ id: "zoe", name: "Zoé", color: "blue", cursor: { anchor: 2, head: 2 } }] });
    });
    await d.pages[1].keyboard.type(" là");
    assert.ok(await paraitre(d.pages[1], "Ici : là"), await vu(d.pages[1]));
    await d.fermer();

    etape = "le titre et les étiquettes suivent, même si le titre a le curseur";
    const t = await ouvrir("Texte.", "Ancien titre");
    await t.pages[0].click("#note-title, [name=title]");
    await ecrire(t.id, { title: "Titre de Claude", add_tags: ["compte-rendu"] });
    for (const p of t.pages) {
      await p.waitForFunction(() => document.querySelector("[name=title]").value === "Titre de Claude", null, { timeout: 2000 });
      await p.waitForSelector("#note-tags:has-text('compte-rendu')", { timeout: 2000 });
    }
    await placer(t.pages[1], "Texte.");
    await t.pages[1].keyboard.type(" Suite.");
    await fini(t, ["Suite."]);
    assert.equal((await lire(t.id)).title, "Titre de Claude");
    await t.fermer();
  }
  assert.deepEqual(erreurs, []);
  console.log("claude-direct.mjs : ok");
} catch (e) {
  console.log(`ÉCHEC à « ${etape} »`, erreurs);
  process.exitCode = 1;
  console.log(e);
} finally {
  await s.arreter();
}
