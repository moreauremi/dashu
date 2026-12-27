// Mémoire, 1Life, Journal, Mon école, Aide et les pages restantes sur téléphone (lot 4 de la refonte v14), dans un vrai
// navigateur et contre le vrai dashu : chacune porte l'en-tête de verre (titre centré, « < » vers sa page mère), plus
// l'ancienne barre du haut ni le titre du bureau, rien ne dépasse de l'écran (390 pt), les champs font 16 px au moins ;
// et le bureau ne change pas. Le service Mémoire est le vrai (même binaire), 1Life, Journal et Mémoire sont accordés
// au compte, Mon école a une organisation avec annuaire.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/pages-ios.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { ecarts } from "./ecarts.mjs";
import { demarrer } from "./serveur.mjs";
import { sql } from "./graines.mjs";

const [bin, port = "3989"] = process.argv.slice(2);
const EMAIL = "camille@demo.invalid";
const notes = {
  "user/remi": ["Qui est Rémi", "Étudiant en BTS SIO. Voir [[projet-dashu]]."],
  "project/projet-dashu": ["Projet dashu", "Tableau de bord personnel. Suit [[remi]]."],
};
const preparer = async ({ cli, env, dir }) => {
  const memoire = { ...process.env, DATABASE_URL: `sqlite://${dir}/memoire.db?mode=rwc`, MEMOIRE_VAULT: `${dir}/vault`, MEMOIRE_RUNS: `${dir}/runs` };
  mkdirSync(`${dir}/runs`);
  for (const [chemin, [titre, corps]] of Object.entries(notes)) {
    const [type, slug] = chemin.split("/");
    mkdirSync(`${dir}/vault/${type}`, { recursive: true });
    writeFileSync(`${dir}/vault/${type}/${slug}.md`, `---\ntype: ${type}\ndescription: ${titre}\ntags:\n  - essai\n---\n# ${titre}\n\n${corps}\n`);
  }
  const lancer = (args, entree = "") => spawnSync(bin.startsWith("/") ? bin : `${process.cwd()}/${bin}`, args, { env: memoire, input: entree, encoding: "utf8" });
  lancer(["memoire", "reindexer"]);
  env.MEMOIRE_URL = "http://127.0.0.1:3100";
  env.MEMOIRE_TOKEN = lancer(["memoire", "jeton", "creer", "pages", "ecriture"]).stdout.match(/mem_[0-9a-f]+/)[0];
  const service = spawn(bin.startsWith("/") ? bin : `${process.cwd()}/${bin}`, ["memoire"], { env: memoire, stdio: "ignore" });
  for (const outil of ["memoire", "1life"]) cli(["tools", "grant", EMAIL, outil]);
  let prete = false;
  for (let i = 0; i < 120 && !prete; i++) {
    prete = await fetch(`${env.MEMOIRE_URL}/health`).then((r) => r.ok, () => false);
    if (!prete) await new Promise((r) => setTimeout(r, 250));
  }
  if (!prete) {
    service.kill();
    throw new Error("la mémoire ne répond pas");
  }
  return [service];
};
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname, preparer });
try {
  await s.api("PUT", "/spaces/perso/tools", { tools: { memoire: true, "1life": true, notes: true, calendar: true, files: true, tools: true } });
  sql(s.dir, `INSERT INTO tool_grants (user_id, tool, granted_at) SELECT id, 'journal', 0 FROM users;`);
  const calme = ".splash { display: none !important; }";
  const erreurs = [];
  const contexte = (largeur) =>
    s.nav.newContext({ viewport: { width: largeur, height: 844 }, storageState: s.etat, bypassCSP: true, hasTouch: largeur < 600, isMobile: largeur < 600 });
  const ouvrir = async (ctx, chemin) => {
    const p = await ctx.newPage();
    p.on("pageerror", (e) => erreurs.push(`${chemin} ${String(e)}`));
    const r = await p.goto(`${s.base}${chemin}`);
    await p.addStyleTag({ content: calme });
    return [p, r.status()];
  };
  const visible = (p, sel) => p.locator(sel).first().isVisible();

  // Un client et un audit pour les pages de détail de 1Life.
  const [pc, st0] = await ouvrir(await contexte(390), "/e/perso/1life/clients");
  assert.equal(st0, 200, `1Life ouvert : ${st0} ${pc.url()}`);
  // Le dossier des clients (un dossier de Fichiers), puis un client dedans : les routes de la page, avec son jeton CSRF.
  const dossier = await s.api("POST", "/folders", { name: "Clients", space: "perso" });
  const poster = (chemin, corps) => pc.evaluate(async ([c, b]) => {
    const csrf = JSON.parse(document.querySelector("#app").getAttribute("hx-headers"));
    return (await fetch(c, { method: "POST", headers: { ...csrf, "content-type": "application/x-www-form-urlencoded" }, body: new URLSearchParams(b) })).status;
  }, [chemin, corps]);
  await poster("/e/perso/1life/clients/dossier", { folder_id: String(dossier.id) });
  await poster("/e/perso/1life/clients", { name: "Cabinet Martin" });
  await pc.reload();
  const fiche = await pc.locator("a[href*='/1life/clients/']").first().getAttribute("href").catch(() => null);
  assert.ok(fiche, "un client créé pour les pages de détail");

  // [chemin, titre, « < »]
  const pages = [
    ["/memoire", "Mémoire", "/plus"],
    ["/memoire/n/projet-dashu", "Projet dashu", "/memoire"],
    ["/memoire/graphe", "Graphe", "/memoire"],
    ["/memoire/quota", "Quota", "/memoire"],
    ["/memoire/historique", "Historique", "/memoire"],
    ["/memoire/runs", "Runs", "/memoire/historique"],
    ["/memoire/equipe", "Équipe", "/memoire"],
    ["/e/perso/1life", "1Life", "/plus"],
    ["/e/perso/1life/clients", "Clients", "/e/perso/1life"],
    ["/e/perso/1life/audit", "Audit", null],
    ["/e/perso/1life/audit/nouveau", "Nouvel audit", null],
    ["/e/perso/1life/audit/modeles", "Modèles d'audit", null],
    ["/e/perso/1life/reglages", "Réglages", null],
    ["/aide", "Aide", "/"],
    ["/e/perso/files?dossier=temporaire", "Temporaire", null],
    ["/journal", "Alternance", "/plus"],
    ["/journal/semaine", null, "/journal"],
    ["/notes/modeles", "Modèles de notes", "/files?type=notes"],
    ["/calendar/events/new", "Événement", "/calendar"],
    ["/inviter", "Inviter sur Survol", "/settings"],
    [fiche, "Cabinet Martin", null],
    [`${fiche}/journees/new`, "Journée", null],
  ];
  const tel = await s.nav.newContext({ viewport: { width: 390, height: 844 }, storageState: s.etat, bypassCSP: true, hasTouch: true, isMobile: true, colorScheme: process.env.SCHEME || "light" });
  const vus = [];
  for (const [chemin, titre, retour] of pages) {
    const [p, statut] = await ouvrir(tel, chemin);
    assert.equal(statut, 200, `${chemin} : ${statut}`);
    await p.waitForTimeout(500);
    assert.equal(await visible(p, ".mnav"), true, `${chemin} : en-tête de verre`);
    const t = (await p.locator(".mnav-t h1").innerText()).trim();
    if (titre) assert.equal(t, titre, `${chemin} : titre`);
    else assert.ok(t.length > 0, `${chemin} : un titre`);
    const href = await p.locator(".mnav [data-retour]").getAttribute("href");
    if (retour) assert.equal(href, retour, `${chemin} : « < »`);
    else assert.ok(href && href.startsWith("/"), `${chemin} : « < » ${href}`);
    await ecarts(p, chemin);
    // Ni l'ancienne barre du haut, ni le titre du bureau.
    assert.equal(await visible(p, ".app > .topbar"), false, `${chemin} : plus de barre du haut`);
    assert.equal(await visible(p, ".main .page-head h1"), false, `${chemin} : le titre du bureau est caché`);
    // Rien ne dépasse (en `isMobile`, une page trop large agrandit la fenêtre : on compare à 390).
    const [iw, sw] = await p.evaluate(() => [innerWidth, document.documentElement.scrollWidth]);
    assert.ok(iw <= 390 && sw <= 390, `${chemin} : rien ne dépasse (${iw}, ${sw})`);
    // Pastille d'espace entière, titre qui ne passe pas dessous.
    const r = await p.evaluate(() => {
      const box = (sel) => document.querySelector(sel)?.getBoundingClientRect();
      const h = box(".mnav-t h1"), pa = box(".mnav .pastille");
      return { h: h && [h.left, h.right], pa: pa && [pa.left, pa.right] };
    });
    if (r.pa) {
      assert.ok(r.pa[1] <= 390.5, `${chemin} : pastille entière ${r.pa}`);
      assert.ok(r.h[1] <= r.pa[0] + 0.5, `${chemin} : titre ${r.h} sous la pastille ${r.pa}`);
    }
    // Rien de coupé : titre et sous-titre entiers, actions dans l'écran (une page qui défile en largeur les cacherait sans dépasser).
    const coupes = await p.locator(".mnav-t h1, .mnav-t span").evaluateAll((l) => l.filter((e) => e.scrollWidth > e.clientWidth).map((e) => e.textContent));
    assert.deepEqual(coupes, [], `${chemin} : titre coupé`);
    const dehors = await p.locator(".ios-keep .btn").evaluateAll((l) => l.filter((e) => e.getBoundingClientRect().right > 390).map((e) => e.textContent.trim()));
    assert.deepEqual(dehors, [], `${chemin} : action hors de l'écran`);
    const onglet = await p.locator(".mem-tabs [aria-current]").evaluateAll((l) => l.every((e) => e.getBoundingClientRect().right <= 390));
    assert.ok(onglet, `${chemin} : l'onglet ouvert est à l'écran`);
    // Un seul habit : cartes et champs comme dans Réglages, cases en interrupteurs.
    const bruts = await p.locator("main .card-body, main .field > textarea, main .field > input[type=number], main .check-row > [type=checkbox]").evaluateAll((l) =>
      l.filter((e) => e.getClientRects().length && parseFloat(getComputedStyle(e).borderTopLeftRadius) < (e.matches(".card-body") ? 25 : 8)).map((e) => e.name || e.className));
    assert.deepEqual(bruts, [], `${chemin} : habit du navigateur ou du bureau`);
    assert.equal(await visible(p, "main a[href='/memoire/vault.zip'] >> visible=true"), chemin === "/memoire", `${chemin} : « Télécharger le vault » seulement sous la liste`);
    const petits = await p.locator("main input:not([type=hidden]):not([type=checkbox]):not([type=radio]):not([type=file]), main select, main textarea")
      .evaluateAll((l) => l.filter((e) => e.getClientRects().length && parseFloat(getComputedStyle(e).fontSize) < 16).map((e) => e.name || e.id || e.type));
    assert.deepEqual(petits, [], `${chemin} : champs à 16 px au moins`);
    // Accessibilité (axe-core, WCAG 2.1 A et AA) quand AXE_JS est donné : aucune violation grave ni critique.
    if (process.env.AXE_JS) {
      await p.evaluate(readFileSync(process.env.AXE_JS, "utf8"));
      const graves = await p.evaluate(async () =>
        (await axe.run(document, { runOnly: ["wcag2a", "wcag2aa", "wcag21aa"] })).violations
          .filter((v) => v.impact === "serious" || v.impact === "critical")
          .map((v) => `${v.id} ${v.nodes.slice(0, 2).map((n) => n.target.join(" ")).join(" | ")}`));
      assert.deepEqual(graves, [], `${chemin} : axe`);
    }
    vus.push(chemin);
    if (process.env.CAPTURES) await p.screenshot({ path: `${process.env.CAPTURES}/${chemin.replace(/[^a-z0-9]+/gi, "_")}-${process.env.SCHEME || "light"}.png` });
    await p.close();
  }
  assert.ok(vus.length >= 22, `pages vues : ${vus.length}`);

  // « < » de la note de mémoire ramène à la liste, qui s'ouvre et se filtre sans quitter l'en-tête.
  const [p, ] = await ouvrir(tel, "/memoire/n/projet-dashu");
  await p.tap(".mnav [data-retour]");
  await p.waitForFunction(() => location.pathname === "/memoire");
  assert.equal((await p.locator(".mnav-t h1").innerText()).trim(), "Mémoire");
  await p.close();

  // ---- Bureau : rien de neuf (l'en-tête de verre est caché, les titres et liens de retour restent)
  const bureau = await contexte(1280);
  for (const chemin of ["/memoire", "/e/perso/1life/clients", "/journal"]) {
    const [b] = await ouvrir(bureau, chemin);
    assert.equal(await visible(b, ".mnav"), false, `${chemin} : pas d'en-tête de verre sur le bureau`);
    assert.equal(await visible(b, ".main .page-head h1"), true, `${chemin} : le titre du bureau`);
    await b.close();
  }
  // ---- Formulaire refusé : le message s'affiche, la page et la saisie restent. Commandes : « /add » tapé en entier.
  sql(s.dir, `INSERT INTO tool_grants (user_id, tool, granted_at) SELECT id, 'revisions', 0 FROM users;`);
  await s.api("POST", "/revisions/decks", { space: "ecole", name: "Réseaux" });
  const [f] = await ouvrir(await contexte(390), "/e/ecole/revisions");
  const nom = f.locator('form[action="/revisions/paquets"] input[name=nom]');
  await nom.fill("Réseaux");
  await nom.press("Enter");
  await f.locator(".toast-error").waitFor();
  assert.match(await f.locator(".toast-error").innerText(), /porte déjà ce nom/);
  assert.equal(await nom.inputValue(), "Réseaux");
  assert.equal(new URL(f.url()).pathname, "/e/ecole/revisions");
  await f.goto(`${new URL(f.url()).origin}/plus`);
  await f.locator(".plus-search").click();
  await f.keyboard.type("/add");
  assert.equal(await f.locator("#cmd-input").inputValue(), "/add");
  await f.close();

  // ---- Mon école, en dernier : une organisation à annuaire dont le compte fait partie éteint Mémoire et 1Life.
  sql(s.dir, `
INSERT INTO organisations (id, nom, created_at, annuaire_ecole) VALUES (1, 'BTS SIO', 0, 1);
UPDATE users SET is_admin = 0, organisation_id = 1;
`);
  for (const [contexteEcole, largeur] of [[tel, 390], [bureau, 1280]]) {
    const [e, statut] = await ouvrir(contexteEcole, "/mon-ecole");
    assert.equal(statut, 200, "Mon école");
    if (largeur === 390) {
      assert.equal((await e.locator(".mnav-t h1").innerText()).trim(), "Mon école");
      assert.match(await e.locator(".mnav-t span").innerText(), /BTS SIO/);
      assert.equal(await e.locator(".mnav [data-retour]").getAttribute("href"), "/plus");
      const [iw, sw] = await e.evaluate(() => [innerWidth, document.documentElement.scrollWidth]);
      assert.ok(iw <= 390 && sw <= 390, `Mon école : rien ne dépasse (${iw}, ${sw})`);
      assert.equal(await visible(e, ".app > .topbar"), false);
    } else {
      assert.equal(await visible(e, ".mnav"), false);
      assert.equal(await visible(e, ".main .page-head h1"), true);
    }
    await e.close();
  }

  assert.deepEqual(erreurs, [], "aucune erreur de page");
  console.log(`pages-ios : tout est bon (${vus.length + 1} pages)`);
} finally {
  await s.arreter();
}
