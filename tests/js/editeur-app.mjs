// L'éditeur ouvert par l'app iPhone (/app/notes/{id}, frontend/editor/pont.js) avec un faux pont, contre le vrai dashu :
// deux iPhone qui écrivent ensemble, coupures (canal coupé, canal muet, tout le monde parti plus d'une minute), note
// supprimée ou retirée du partage, commandes de format, texte hostile. Dure environ 3 minutes (la minute de grâce de
// src/notes/live.rs est attendue pour de vrai).
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/editeur-app.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import http from "node:http";
import net from "node:net";
import { demarrer } from "./serveur.mjs";
import { sql } from "./graines.mjs";

const [bin, port = "3987"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
const erreurs = [];

/** Le jeton de l'app, obtenu comme sur un iPhone : la page du site, « Continuer », puis le code. */
async function connecter() {
  const verificateur = randomBytes(32).toString("base64url");
  const defi = createHash("sha256").update(verificateur).digest("base64url");
  // Le Chromium de test se dit Linux, que la page refuse.
  const ctx = await s.nav.newContext({ storageState: s.etat, userAgent: "Mozilla/5.0 (iPhone; CPU iPhone OS 27_3 like Mac OS X)" });
  const page = await ctx.newPage();
  await page.goto(`${s.base}/app/connexion?defi=${defi}&etat=etat-de-test&canal=essai`);
  const form = await page.$$eval("form input", (champs) => Object.fromEntries(champs.map((c) => [c.name, c.value])));
  const rendu = await ctx.request.post(`${s.base}/app/connexion`, { form: { ...form, action: "continuer" }, maxRedirects: 0 });
  const code = new URL(rendu.headers().location).searchParams.get("code");
  await ctx.close();
  const jetons = await fetch(`${s.base}/app/jeton`, { method: "POST", body: JSON.stringify({ sorte: "code", code, verificateur }) });
  return (await jetons.json()).acces;
}
const acces = await connecter();
async function billet(id) {
  const r = await fetch(`${s.base}/api/app/v1/notes/${id}/editeur`, { method: "POST", headers: { authorization: `Bearer ${acces}` } });
  assert.equal(r.status, 200);
  return (await r.json()).billet;
}

/** Le réseau d'un iPhone : `ok`, `coupe` (tout tombe), `muet` (rien ne passe, rien ne le dit). */
async function reseau() {
  const paires = new Set();
  const etat = { mode: "ok" };
  const srv = net.createServer((a) => {
    if (etat.mode === "coupe") return a.destroy();
    const b = net.connect(Number(port), "127.0.0.1");
    const paire = { a, b, muet: etat.mode === "muet" };
    paires.add(paire);
    const relier = (x, y) => {
      x.on("data", (d) => paire.muet || y.write(d));
      x.on("error", () => {});
      x.on("close", () => (paires.delete(paire), y.destroy()));
    };
    relier(a, b);
    relier(b, a);
  });
  await new Promise((r) => srv.listen(0, "127.0.0.1", r));
  return {
    base: `http://127.0.0.1:${srv.address().port}`,
    passer(mode) {
      etat.mode = mode;
      for (const p of paires) {
        if (mode === "coupe") p.a.destroy();
        if (mode === "muet") p.muet = true; // celles-ci le restent : un tunnel ne rend pas les connexions
      }
    },
    arreter: () => srv.close(),
  };
}

/** Un iPhone : son réseau, sa page, les messages reçus par l'app. */
async function iphone(id, { mode = "ok", attendre = true } = {}) {
  const r = await reseau();
  const ctx = await s.nav.newContext({ viewport: { width: 390, height: 700 }, hasTouch: true, isMobile: true });
  await ctx.addInitScript(() => {
    window.__recu = [];
    window.webkit = { messageHandlers: { survol: { postMessage: (m) => window.__recu.push(structuredClone(m)) } } };
    window.__ouverts = [];
    window.open = (u) => void window.__ouverts.push(String(u));
  });
  const page = await ctx.newPage();
  page.on("pageerror", (e) => erreurs.push(String(e)));
  if (mode !== "ok") await ctx.routeWebSocket(/\/live(\?|$)/, (ws) => ws.close());
  // Le billet part avec la première requête seulement ; ensuite, la session de l'éditeur suffit.
  await page.setExtraHTTPHeaders({ "x-survol-billet": await billet(id) });
  const reponse = await page.goto(`${r.base}/app/notes/${id}`);
  await page.setExtraHTTPHeaders({});
  const t = {
    r, ctx, page, reponse,
    recu: (type) => page.evaluate((x) => window.__recu.filter((m) => m.type === x), type),
    dernier: async (type) => (await t.recu(type)).at(-1),
    attendre: (type, champs = {}, timeout = 10000) =>
      page.waitForFunction(([x, c]) => { const m = window.__recu.filter((v) => v.type === x).at(-1); return m && Object.entries(c).every(([k, v]) => m[k] === v); }, [type, champs], { timeout }),
    commande: (nom, ...args) => page.evaluate(([n, a]) => window.survolEditeur[n](...a), [nom, args]),
    // Le document, pas la page : le prénom du curseur des autres y est écrit aussi.
    texte: () => page.evaluate(() => { const { doc } = document.querySelector("#editor").pmView.state; return doc.textBetween(0, doc.content.size, "\n"); }),
    voit: (mot, timeout = 10000) => page.waitForFunction((m) => document.querySelector("#editor").pmView?.state.doc.textContent.includes(m), mot, { timeout }),
    brouillon: (mot) => page.waitForFunction((m) => window.__recu.filter((v) => v.type === "brouillon").at(-1)?.md.includes(m), mot, { timeout: 5000 }),
    /** Écrit à la fin du n-ième bloc. */
    async ecrire(bloc, mots) {
      await page.evaluate((n) => {
        const v = document.querySelector("#editor").pmView;
        let pos = -1;
        for (let i = 0; i <= n; i++) pos += v.state.doc.child(i).nodeSize;
        v.focus();
        v.dispatch(v.state.tr.setSelection(v.state.selection.constructor.near(v.state.doc.resolve(pos), -1)));
      }, bloc);
      await page.keyboard.type(mots, { delay: 15 });
    },
    fermer: async () => (await ctx.close(), r.arreter()),
  };
  if (attendre) await t.attendre("pret");
  return t;
}
const note = (title, body_md) => s.api("POST", "/notes", { title, body_md, space: "perso" }).then((n) => n.id);
const enBase = (id) => s.api("GET", `/notes/${id}`);
async function jusqua(id, test, quoi) {
  for (let i = 0; i < 60; i++) {
    if (test(await enBase(id))) return;
    await pause(250);
  }
  assert.fail(`${quoi} : ${JSON.stringify(await enBase(id))}`);
}

/** Le site : une page restée coupée plus d'une minute n'écrase pas ce qu'un autre a enregistré entre-temps. */
async function siteCoupe() {
  const id = await note("Site", "Départ.");
  const r = await reseau();
  const ctx = await s.nav.newContext({ viewport: { width: 1200, height: 800 }, storageState: s.etat });
  const p = await ctx.newPage();
  await p.goto(`${r.base}/e/perso/notes/${id}`);
  await p.waitForSelector(".ProseMirror");
  await p.click(".ProseMirror");
  r.passer("coupe");
  await p.keyboard.type("Hors ligne. ");
  await pause(63000);
  await s.api("PATCH", `/notes/${id}`, { body_md: "Texte du collègue." });
  r.passer("ok");
  await p.waitForFunction(() => /Modifiée ailleurs/.test(document.querySelector("#save-status").textContent), null, { timeout: 25000 });
  assert.equal((await enBase(id)).body_md, "Texte du collègue.");
  await ctx.close();
  r.arreter();
  console.log("ok : le site n'écrase rien");
}

// Sur sa propre note, pendant que le reste se joue : une minute d'attente de moins.
const site = siteCoupe();
site.catch(() => {});
try {
  // ---- La page : vide, stricte, en lecture tant que l'app n'a pas demandé à écrire
  let id = await note("Réseaux", "Premier paragraphe.\n\nSecond paragraphe.");
  const a = await iphone(id);
  const html = await a.reponse.text();
  assert.ok(!html.includes("Premier paragraphe") && !html.includes("Réseaux"), "la page ne contient pas la note");
  assert.doesNotMatch(html, /htmx|app\.js|csrf/i);
  const csp = a.reponse.headers()["content-security-policy"];
  assert.match(csp, /img-src 'self' data:;/);
  assert.match(csp, /form-action 'self';/);
  assert.equal(a.reponse.headers()["cache-control"], "no-store");
  assert.deepEqual(await a.recu("pret"), [{ type: "pret", version: 1, schema: 1 }]);
  assert.deepEqual(await a.recu("confirme"), [], "s'ouvrir ne confirme aucun texte");
  assert.deepEqual(await a.dernier("etat"), { type: "etat", valeur: "enregistre", fige: false });
  const editable = (t) => t.page.locator(".ProseMirror").getAttribute("contenteditable");
  assert.equal(await editable(a), "false");
  assert.equal(await a.commande("format", "h1"), false, "aucune commande en lecture");
  assert.equal(await a.page.evaluate(() => document.activeElement === document.body), true, "le clavier ne s'ouvre pas tout seul");
  assert.equal(await a.page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);

  // ---- Deux personnes en même temps
  const b = await iphone(id);
  await a.attendre("pairs");
  assert.deepEqual(Object.keys((await a.dernier("pairs")).liste[0]).sort(), ["couleur", "initiales", "nom"]);
  assert.equal(await a.commande("ecrire"), true);
  assert.equal(await b.commande("ecrire"), true);
  await Promise.all([a.ecrire(0, " alpha un deux trois"), b.ecrire(1, " bravo quatre cinq six")]);
  await Promise.all([a.voit("bravo quatre cinq six"), b.voit("alpha un deux trois")]);
  await b.page.waitForSelector(".live-caret");
  assert.equal(await a.texte(), await b.texte());
  assert.ok((await a.recu("brouillon")).every((m) => typeof m.md === "string" && Number.isInteger(m.revision)));
  await a.attendre("etat", { valeur: "enregistre" });
  // Le brouillon que l'app efface est, à la lettre, celui que le serveur vient d'enregistrer.
  const confirme = await a.dernier("confirme");
  const brouillon = await a.dernier("brouillon");
  assert.deepEqual([confirme.titre, confirme.md], [brouillon.titre, brouillon.md]);
  await jusqua(id, (n) => n.body_md.includes("alpha un deux trois") && n.body_md.includes("bravo quatre cinq six"), "les deux textes en base");
  console.log("ok : deux clients");

  // ---- Format : chaque commande s'allume, se défait, et rien d'autre ne passe
  for (const f of ["h1", "bullet", "ordered", "task"]) {
    await a.commande("format", f);
    assert.ok((await a.dernier("selection")).actifs.includes(f), `${f} actif`);
    await a.commande("format", f);
    assert.ok(!(await a.dernier("selection")).actifs.includes(f), `${f} défait`);
  }
  for (const f of ["strong", "em", "code"]) {
    await a.commande("format", f);
    assert.deepEqual((await a.dernier("selection")).actifs, [f]);
    await a.commande("format", f);
  }
  for (const f of ["paragraph", "constructor", "", null, { h1: 1 }]) assert.equal(await a.commande("format", f), false);
  await a.ecrire(0, "ZZ");
  await a.commande("annuler");
  assert.ok(!(await a.texte()).includes("ZZ"));
  assert.equal((await a.dernier("selection")).retablir, true);
  await a.commande("retablir");
  assert.ok((await a.texte()).includes("ZZ"));
  assert.ok(await a.page.evaluate(() => document.activeElement.classList.contains("ProseMirror")), "le clavier reste ouvert");
  console.log("ok : format");

  // ---- Terminer : clavier fermé, tout est en base quand la promesse est tenue
  await a.ecrire(0, " fini");
  assert.equal(await a.commande("enregistrer"), true);
  assert.equal(await editable(a), "true", "l'arrière-plan ne ferme pas l'écriture");
  assert.equal(await a.commande("terminer"), true);
  assert.match((await enBase(id)).body_md, /fini/);
  assert.equal(await editable(a), "false");
  await a.commande("ecrire");

  // ---- Coupure de 65 s pendant que l'autre écrit : chacun retrouve tout
  a.r.passer("coupe");
  await a.attendre("etat", { valeur: "hors_ligne" });
  await a.ecrire(0, " tunnel");
  await b.ecrire(1, " dehors");
  await a.brouillon("tunnel");
  const titre = a.page.locator(".note-title");
  await titre.fill("Réseaux et VLAN");
  await pause(65000);
  a.r.passer("ok");
  await a.voit("dehors", 20000);
  await b.voit("tunnel");
  await a.attendre("etat", { valeur: "enregistre" });
  await b.page.waitForFunction(() => document.querySelector(".note-title").value === "Réseaux et VLAN", null, { timeout: 5000 });
  assert.equal(await a.texte(), await b.texte());
  await jusqua(id, (n) => n.title === "Réseaux et VLAN" && /tunnel/.test(n.body_md) && /dehors/.test(n.body_md), "après la coupure");
  assert.deepEqual(await a.recu("copie"), []);
  console.log("ok : coupure de 65 s, l'autre reste");

  // ---- Un titre long passe à la ligne, chez l'autre aussi ; jamais de retour à la ligne dedans
  const hauteur = (t) => t.page.locator(".note-title").evaluate((e) => (e.scrollHeight > e.clientHeight ? "coupé" : e.clientHeight));
  const uneLigne = await hauteur(a);
  await titre.fill("Compte rendu de la réunion du 22 décembre avec l'équipe réseau");
  assert.ok((await hauteur(a)) > uneLigne * 1.5, `une ligne ${uneLigne}, long ${await hauteur(a)}`);
  await b.page.waitForFunction(() => document.querySelector(".note-title").value.endsWith("réseau"), null, { timeout: 5000 });
  assert.equal(await hauteur(b), await hauteur(a));
  await titre.fill("Réseaux VLAN");
  assert.equal(await hauteur(a), uneLigne);
  await titre.evaluate((e) => (e.setSelectionRange(8, 8), document.execCommand("insertText", false, "et\r\n  \n")));
  assert.deepEqual(await titre.evaluate((e) => [e.value, e.selectionStart]), ["Réseaux et VLAN", 11]);
  await a.page.keyboard.press("Enter");
  assert.equal(await titre.inputValue(), "Réseaux et VLAN");
  assert.ok(await a.page.evaluate(() => document.activeElement.classList.contains("ProseMirror")), "Entrée passe au texte");
  await jusqua(id, (n) => n.title === "Réseaux et VLAN", "le titre sur une ligne");
  console.log("ok : titre");

  // ---- Les deux coupés plus d'une minute (le serveur a oublié la session) : les deux textes reviennent
  a.r.passer("coupe");
  b.r.passer("coupe");
  await a.ecrire(0, " wifi-un");
  await b.ecrire(1, " wifi-deux");
  await pause(65000);
  a.r.passer("ok");
  b.r.passer("ok");
  await Promise.all([a.voit("wifi-deux", 25000), b.voit("wifi-un", 25000)]);
  assert.equal(await a.texte(), await b.texte());
  await jusqua(id, (n) => /wifi-un/.test(n.body_md) && /wifi-deux/.test(n.body_md), "après la double coupure");
  assert.deepEqual([...(await a.recu("copie")), ...(await b.recu("copie"))], []);
  await a.ecrire(0, " encore");
  await b.voit("encore"); // toujours en direct, pas de repli
  console.log("ok : les deux coupés, nouvelle session");

  // ---- Canal muet : rien ne dit qu'il est mort, on s'en aperçoit et on recommence
  a.r.passer("muet");
  a.r.passer("ok"); // les nouvelles connexions passent, l'ancienne reste muette
  await a.ecrire(0, " muet");
  await a.attendre("etat", { valeur: "hors_ligne" }, 15000);
  await b.voit("muet", 20000);
  await a.attendre("etat", { valeur: "enregistre" });
  console.log("ok : canal muet");

  // ---- Un paragraphe supprimé par l'autre pendant qu'on y écrivait hors ligne : l'app en reçoit une copie
  a.r.passer("coupe");
  await a.attendre("etat", { valeur: "hors_ligne" });
  await a.ecrire(1, " phrase condamnée");
  await b.page.evaluate(() => {
    const v = document.querySelector("#editor").pmView;
    const debut = v.state.doc.child(0).nodeSize;
    v.dispatch(v.state.tr.delete(debut, debut + v.state.doc.child(1).nodeSize));
  });
  await pause(1500);
  a.r.passer("ok");
  await a.attendre("copie", {}, 20000);
  assert.match((await a.dernier("copie")).md, /phrase condamnée/);
  console.log("ok : passage perdu gardé en copie");

  // ---- Le total d'un tableau : deux cellules changées pendant une coupure, le total est juste et ne passe pas pour une perte
  const idTotal = await note("Budget", "| Poste | Prix |\n| --- | --- |\n| Pain | 10 |\n| Lait | 20 |\n| Σ Total | 30 |");
  const [t1, t2] = [await iphone(idTotal), await iphone(idTotal)];
  await t1.commande("ecrire");
  await t2.commande("ecrire");
  const prix = (t, ligne, valeur) => t.page.evaluate(([l, x]) => {
    const v = document.querySelector("#editor").pmView;
    let n = 0;
    v.state.doc.descendants((c, pos) => void (c.type.name === "table_cell" && n++ === 2 * l + 1 && v.dispatch(v.state.tr.insertText(x, pos + 1, pos + 1 + c.content.size))));
  }, [ligne, valeur]);
  t1.r.passer("coupe");
  await t1.attendre("etat", { valeur: "hors_ligne" });
  await prix(t1, 0, "11");
  await prix(t2, 1, "25");
  await t2.attendre("etat", { valeur: "enregistre" });
  t1.r.passer("ok");
  await Promise.all([t1.voit("Σ Total36", 20000), t2.voit("Σ Total36", 20000)]);
  await jusqua(idTotal, (n) => n.body_md.includes("| 11 |") && n.body_md.includes("| 25 |") && n.body_md.includes("| Σ Total | 36 |"), "le total en base");
  assert.deepEqual([...(await t1.recu("copie")), ...(await t2.recu("copie"))], []);
  // La ligne où l'on écrivait est supprimée par l'autre : c'est une perte, que le total recalculé ne doit pas cacher.
  t1.r.passer("coupe");
  await t1.attendre("etat", { valeur: "hors_ligne" });
  await prix(t1, 1, "777");
  await t2.page.evaluate(() => {
    const v = document.querySelector("#editor").pmView;
    v.state.doc.descendants((l, pos) => void (l.type.name === "table_row" && l.textContent.startsWith("Lait") && v.dispatch(v.state.tr.delete(pos, pos + l.nodeSize))));
  });
  await t2.attendre("etat", { valeur: "enregistre" });
  t1.r.passer("ok");
  await t1.attendre("copie", {}, 20000);
  assert.match((await t1.dernier("copie")).md, /\| 777 \|/);
  await Promise.all([t1.voit("Σ Total11", 20000), t2.voit("Σ Total11", 20000)]);
  await Promise.all([t1.fermer(), t2.fermer()]);
  console.log("ok : total à deux");

  // ---- Une photo : envoyée avec le jeton de l'app, posée par la page, vue par l'autre ; à la corbeille, on le dit
  const PNG = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64");
  const jeton = { authorization: `Bearer ${acces}`, "content-type": "application/json" };
  const envoi = await fetch(`${s.base}/api/app/v1/files/uploads`, { method: "POST", headers: jeton, body: JSON.stringify({ name: "photo.png", size: PNG.length, space: "perso" }) });
  assert.equal(envoi.status, 201);
  const recue = await fetch(`${s.base}/api/app/v1/files/uploads/${(await envoi.json()).upload}?offset=0`, { method: "PUT", headers: { ...jeton, "content-type": "application/octet-stream" }, body: PNG });
  assert.equal(recue.status, 201);
  const photo = (await recue.json()).id;
  const idPhoto = await note("Photo", "Un\n\nDeux");
  const p1 = await iphone(idPhoto);
  const p2 = await iphone(idPhoto);
  assert.equal(await p1.commande("photosNatives"), true);
  // Sans toucher « Modifier » : l'app pose une photo arrivée quand la note était fermée.
  assert.equal(await p1.commande("photo", "cle-1", "photo.png"), true);
  assert.equal(await p1.commande("photoEnvoyee", "cle-1", photo, 1, 1), true);
  const vue = (t) => t.page.waitForFunction(() => document.querySelector(".ed-image img")?.naturalWidth === 1, null, { timeout: 10000 });
  await Promise.all([vue(p1), vue(p2)]);
  assert.equal(await p2.page.locator(".ed-uploading").count(), 0, "le repère ne se voit pas chez l'autre");
  await jusqua(idPhoto, (n) => n.body_md.trim() === `Un\n\nDeux![Photo](/files/${photo}/raw#1x1)`, "la photo en base");
  await Promise.all([p1.fermer(), p2.fermer()]);
  await fetch(`${s.base}/api/app/v1/files/${photo}`, { method: "DELETE", headers: jeton });
  const p3 = await iphone(idPhoto);
  await p3.page.waitForSelector(".ed-image.is-absente");
  await p3.fermer();
  console.log("ok : photo");

  // ---- Note retirée du partage pendant l'écriture : prévenu, plus rien ne part, le texte est chez l'app
  await a.attendre("etat", { valeur: "enregistre" });
  sql(s.dir, `
    INSERT INTO users (id, email, created_at) VALUES (900, 'autre@demo.invalid', 0);
    INSERT INTO spaces (id, user_id, slug, name, color, icon, position) VALUES (900, 900, 'autre', 'Autre', 'blue', 'home', 0);
    UPDATE notes SET space_id = 900 WHERE id = ${id};`);
  await a.ecrire(0, "");
  await a.page.keyboard.insertText(" trop tard"); // d'un coup : au premier refus, la page se ferme
  await a.attendre("etat", { valeur: "partie" });
  assert.equal(await editable(a), "false");
  await a.brouillon("trop");
  assert.equal(await a.commande("ecrire"), false);
  await Promise.all([a.fermer(), b.fermer()]);
  console.log("ok : retirée du partage");

  // ---- Note supprimée pendant une coupure : au retour, « partie », pas une reconnexion sans fin
  id = await note("À supprimer", "Texte");
  const c = await iphone(id);
  await c.commande("ecrire");
  c.r.passer("coupe");
  await c.ecrire(0, " orphelin");
  await s.api("DELETE", `/notes/${id}`);
  c.r.passer("ok");
  await c.attendre("etat", { valeur: "partie" }, 20000);
  await c.brouillon("orphelin");
  await c.fermer();
  console.log("ok : supprimée");

  // ---- Sans direct, la note ne s'ouvre pas en écriture : l'app garde la lecture
  id = await note("Hors ligne", "Texte");
  const d = await iphone(id, { mode: "sans-direct", attendre: false });
  await d.attendre("etat", { valeur: "hors_ligne" });
  await pause(5000);
  assert.deepEqual(await d.recu("pret"), []);
  assert.equal(await d.commande("ecrire"), false);
  await d.fermer();

  // ---- Texte hostile d'un camarade : aucune requête ailleurs, aucun lien ouvert par la page
  const vues = [];
  const temoin = http.createServer((q, r) => (vues.push(q.url), r.end()));
  await new Promise((r) => temoin.listen(0, "127.0.0.1", r));
  const ailleurs = `http://127.0.0.1:${temoin.address().port}`;
  id = await note("Piège", `<script>fetch("${ailleurs}/script")</script>\n\n![x](${ailleurs}/image.png)\n\n[lien](${ailleurs}/lien) [js](javascript:alert(1)) [note](/notes/1)\n\n<img src=x onerror="window.pirate=1">`);
  const e = await iphone(id);
  await e.commande("ecrire");
  const adresse = e.page.url();
  await e.page.evaluate(() => {
    const v = document.querySelector("#editor").pmView;
    let pos = 0;
    v.state.doc.descendants((n, p) => void (n.isText && n.text === "note" && (pos = p + 2)));
    v.dispatch(v.state.tr.setSelection(v.state.selection.constructor.near(v.state.doc.resolve(pos))));
  });
  await e.page.click(".ed-link-href");
  await pause(500);
  assert.equal(e.page.url(), adresse, "la page ne quitte pas sa note");
  assert.deepEqual(await e.page.evaluate(() => window.__ouverts), [new URL("/notes/1", adresse).href], "le lien passe par l'app");
  assert.equal(await e.page.evaluate(() => window.pirate), undefined);
  assert.deepEqual(vues, []);
  // Le menu « / » n'offre pas ce que l'app ne sait pas faire.
  await e.ecrire(0, " /ima");
  assert.equal(await e.page.locator(".ed-pop:popover-open >> text=Image").count(), 0);
  await e.fermer();
  temoin.close();
  console.log("ok : texte hostile");

  // ---- Les liens : un toucher en lecture, « Ouvrir » dans la fiche en écriture ; et la page ne se zoome pas
  id = await note("Liens", `[web](https://exemple.fr/a) [note](/notes/12) [espace](/e/ecole/notes/12) [fichier](/files/3)\n\nhttps://nue.fr\n\n${"Ligne.\n\n".repeat(20)}[bas](https://exemple.fr/${"long/".repeat(20)})`);
  const l = await iphone(id);
  const origine = new URL(l.page.url()).origin;
  const page = l.page.url();
  const ouverts = () => l.page.evaluate(() => window.__ouverts.splice(0));
  const lien = (nom) => l.page.locator(".ProseMirror a", { hasText: new RegExp(`^${nom}$`) });
  for (const [nom, attendu] of [["web", "https://exemple.fr/a"], ["note", `${origine}/notes/12`], ["espace", `${origine}/e/ecole/notes/12`], ["fichier", `${origine}/files/3`], ["https://nue.fr", "https://nue.fr"]]) {
    await lien(nom).tap();
    assert.deepEqual(await ouverts(), [attendu], `${nom}, en lecture`);
  }
  await l.commande("ecrire");
  await l.page.setViewportSize({ width: 390, height: 400 }); // le clavier est ouvert
  const fiche = l.page.locator(".ed-link-card:popover-open");
  for (const [nom, attendu] of [["note", `${origine}/notes/12`], ["bas", `https://exemple.fr/${"long/".repeat(20)}`]]) {
    await lien(nom).tap();
    await fiche.waitFor();
    await pause(200);
    assert.deepEqual(await ouverts(), [], "en écriture, toucher le lien ne l'ouvre pas");
    for (const b of await fiche.locator("button").all()) {
      const r = await b.boundingBox();
      assert.ok(r.width >= 44 && r.height >= 44 && r.x >= 0 && r.x + r.width <= 390 && r.y >= 0 && r.y + r.height <= 400, `${nom} : ${JSON.stringify(r)}`);
    }
    await fiche.getByRole("button", { name: "Ouvrir" }).tap();
    assert.deepEqual(await ouverts(), [attendu], `${nom}, par la fiche`);
  }
  assert.equal(l.page.url(), page);
  assert.match(await l.reponse.text(), /maximum-scale=1, user-scalable=no/);
  const doigts = await l.ctx.newCDPSession(l.page);
  const pincer = (type, e) => doigts.send("Input.dispatchTouchEvent", { type, touchPoints: e ? [{ x: 200, y: 200 - e, id: 0 }, { x: 200, y: 200 + e, id: 1 }] : [] });
  await pincer("touchStart", 40);
  for (let e = 50; e <= 150; e += 10) await pincer("touchMove", e);
  await pincer("touchEnd");
  await pause(300);
  assert.equal(await l.page.evaluate(() => visualViewport.scale), 1, "pas de zoom");
  await l.fermer();
  console.log("ok : liens, pas de zoom");

  // ---- Les adresses écrites telles quelles : un lien en tapant et en collant, une seule fois à deux en direct
  id = await note("Adresses", "Ancienne https://ancienne.fr/x.\n\nUn");
  const n1 = await iphone(id);
  const n2 = await iphone(id);
  const depart = (await enBase(id)).body_md;
  await n1.page.locator(".ProseMirror a").tap();
  assert.deepEqual(await n1.page.evaluate(() => window.__ouverts.splice(0)), ["https://ancienne.fr/x"], "en lecture");
  await n1.commande("ecrire");
  await n2.commande("ecrire");
  // La fiche d'une adresse nue : l'ouvrir ou la modifier, rien à retirer.
  await pause(700); // sinon, deux touchers rapprochés choisissent un mot
  await n1.page.locator(".ProseMirror a").tap();
  const ficheNue = n1.page.locator(".ed-link-card:popover-open");
  await ficheNue.waitFor();
  assert.equal(await ficheNue.getByRole("button", { name: "Retirer le lien" }).isVisible(), false);
  await ficheNue.getByRole("button", { name: "Ouvrir" }).tap();
  assert.deepEqual(await n1.page.evaluate(() => window.__ouverts.splice(0)), ["https://ancienne.fr/x"]);
  await pause(500);
  assert.deepEqual([await n1.recu("brouillon"), (await enBase(id)).body_md], [[], depart], "lire et toucher ne changent pas la note");
  const dernierMd = (t) => t.page.evaluate(() => document.querySelector("textarea[name=body_md]").value);
  n2.page.on("websocket", () => assert.fail("reconnexion"));
  await n2.page.evaluate(() => {
    window.__etapes = [];
    const v = document.querySelector("#editor").pmView;
    const avant = v.props.dispatchTransaction;
    v.setProps({ dispatchTransaction(tr) { window.__etapes.push(...tr.steps.map((x) => x.toJSON())); avant.call(this, tr); } });
  });
  await n1.ecrire(1, " (https://exemple.fr/a_b");
  assert.equal(await n1.page.locator(".ed-link-card:popover-open").count(), 0, "pas de fiche pendant qu'on tape");
  await n1.page.keyboard.type("). ");
  await n1.page.waitForFunction(() => document.querySelector("textarea[name=body_md]").value.includes("(<https://exemple.fr/a_b>)."));
  await n1.commande("annuler");
  assert.match(await dernierMd(n1), /Un \(https:\/\/exemple\.fr\/a\\?_b\)\./, "annuler rend le texte");
  await n1.commande("retablir");
  await n1.page.evaluate(() => document.querySelector("#editor").pmView.focus());
  await n1.page.keyboard.type("www.exemple.fr");
  await n1.page.keyboard.press("Enter");
  await n1.page.keyboard.type("`https://code.fr` puis ");
  const coller = (texte) => n1.page.evaluate((x) => {
    const data = new DataTransfer();
    data.setData("text/plain", x);
    document.querySelector("#editor").pmView.dom.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  }, texte);
  await coller("lis https://colle.fr/b, et `https://code2.fr`");
  await n1.page.keyboard.press("Enter");
  await n1.page.keyboard.type("``` ");
  await n1.page.keyboard.type("https://bloc.fr ");
  await coller("https://bloc2.fr et https://bloc3.fr");
  await n2.voit("bloc3");
  const voulu = "Ancienne https://ancienne.fr/x.\n\nUn (<https://exemple.fr/a_b>). [www.exemple.fr](https://www.exemple.fr)\n\n`https://code.fr` puis lis <https://colle.fr/b>, et `https://code2.fr`\n\n```\nhttps://bloc.fr https://bloc2.fr et https://bloc3.fr\n```";
  await n1.attendre("etat", { valeur: "enregistre" });
  assert.equal((await dernierMd(n1)).trim(), voulu);
  assert.equal((await dernierMd(n2)).trim(), voulu);
  await jusqua(id, (n) => n.body_md.trim() === voulu, "les adresses en base");
  const liens = (await n2.page.evaluate(() => window.__etapes)).filter((x) => x.stepType === "addMark" && x.mark.type === "link");
  assert.deepEqual(liens.map((x) => x.mark.attrs.href), ["https://exemple.fr/a_b", "https://exemple.fr/a_b", "https://www.exemple.fr"], "l'autre reçoit chaque lien (l'annulé, puis rétabli), il n'en ajoute aucun");
  await Promise.all([n1.fermer(), n2.fermer()]);

  // Le site : Ctrl + clic ouvre une adresse nue, et ouvrir la note ne l'enregistre pas.
  const site = await s.nav.newContext({ viewport: { width: 1200, height: 800 }, storageState: s.etat });
  const ps = await site.newPage();
  await ps.addInitScript(() => (window.__ouverts = []) && (window.open = (u) => void window.__ouverts.push(String(u))));
  await ps.goto(`${s.base}/e/perso/notes/${id}`);
  await ps.locator(".ProseMirror a", { hasText: "ancienne.fr" }).click({ modifiers: ["ControlOrMeta"] });
  assert.deepEqual(await ps.evaluate(() => window.__ouverts), ["https://ancienne.fr/x"]);
  assert.equal(await ps.locator(".ProseMirror code a, .ProseMirror pre a").count(), 0);
  await site.close();
  console.log("ok : adresses");

  // ---- Les marges : 16 px comme la lecture native, même quand le prénom d'un autre arrive en bout de ligne
  id = await note("Marges", `Participants\n\n${"mot".repeat(11)}\n\n- [ ] case`);
  const m1 = await iphone(id);
  const m2 = await iphone(id);
  await m2.commande("ecrire");
  await m2.ecrire(1, "");
  await m1.page.waitForSelector(".live-name");
  const marges = () => m1.page.evaluate(() => {
    scrollTo(500, 0);
    const gauche = (s) => document.querySelector(s).getBoundingClientRect().left;
    return { titre: gauche(".note-title"), texte: gauche(".ProseMirror > p"), large: innerWidth, page: document.documentElement.scrollWidth, x: scrollX };
  });
  for (const large of [390, 402]) {
    await m1.page.setViewportSize({ width: large, height: 700 });
    let bout = 0; // jusqu'où est allé le prénom
    for (let i = 0; i < 40; i++) {
      await m2.page.keyboard.type("ii");
      await pause(150); // une frappe plus rapide n'enverrait rien
      bout = Math.max(bout, await m1.page.evaluate(() => document.querySelector(".live-name").getBoundingClientRect().right));
      assert.deepEqual(await marges(), { titre: 16, texte: 16, large, page: large, x: 0 });
    }
    assert.ok(bout > large, `le prénom dépasse bien le bord (${bout})`);
  }
  await Promise.all([m1.fermer(), m2.fermer()]);
  console.log("ok : marges");

  // ---- Le menu « / » dessiné par l'app : un message par changement, la page garde la logique
  id = await note("Menus", "Un\n\nDeux");
  const g = await iphone(id);
  const menuPage = g.page.locator(".slash-menu:popover-open");
  const doc = () => g.page.evaluate(() => document.querySelector("#editor").pmView.state.doc.toString());
  await g.commande("ecrire");
  // Une app plus ancienne n'appelle pas menusNatifs() : le menu de la page, comme avant.
  await g.ecrire(0, " /tit");
  assert.equal(await menuPage.locator(".slash-item").count(), 3);
  assert.deepEqual(await g.recu("menu"), []);
  assert.equal(await g.commande("fermerMenu"), true);
  assert.equal(await menuPage.count(), 0);
  for (let i = 0; i < 5; i++) await g.page.keyboard.press("Backspace");

  assert.equal(await g.commande("menusNatifs"), true);
  await g.ecrire(0, "");
  assert.deepEqual(await g.recu("menu"), [], "rien n'est ouvert, rien n'est dit");
  await g.ecrire(0, " /titre");
  assert.equal(await menuPage.count(), 0, "la page ne montre plus son menu");
  const menus = await g.recu("menu");
  assert.deepEqual(menus.map((m) => m.requete), ["", "t", "ti", "tit", "titr", "titre"], "un message par frappe");
  assert.equal(menus[0].choix.length, 13);
  for (const c of menus[0].choix) {
    assert.deepEqual(Object.keys(c), ["id", "titre", "detail", "icone", "raccourci", "groupe"]);
    assert.ok(Object.values(c).every((v) => typeof v === "string") && /^[a-z0-9-]+$/.test(c.id));
  }
  assert.equal(new Set(menus[0].choix.map((c) => c.id)).size, 13);
  assert.deepEqual(menus.at(-1), {
    type: "menu", genre: "blocs", ouvert: true, requete: "titre",
    choix: [1, 2, 3].map((n) => ({ id: `titre-${n}`, titre: `Titre ${n}`, detail: ["Grand titre de partie", "Titre moyen", "Petit titre"][n - 1], icone: `b-h${n}`, raccourci: "#".repeat(n), groupe: "Blocs" })),
  });
  // Un id inconnu ne fait rien : ni texte, ni message, ni fermeture.
  for (const x of ["inconnu", "image", "constructor", "", null, { id: "titre-2" }]) assert.equal(await g.commande("choisir", x), false);
  assert.match(await doc(), /\/titre/);
  assert.equal((await g.recu("menu")).length, 6);
  assert.equal(await g.commande("choisir", "titre-2"), true);
  assert.equal(await doc(), 'doc(heading("Un "), paragraph("Deux"))');
  assert.deepEqual((await g.recu("menu")).slice(6), [{ type: "menu", genre: "blocs", ouvert: false }], "fermé, dit une fois");
  assert.ok(await g.page.evaluate(() => document.activeElement.classList.contains("ProseMirror")), "le clavier reste ouvert");
  await g.page.keyboard.type("ici");
  assert.match(await doc(), /"Un ici"/, "le curseur est resté");
  assert.equal(await g.commande("choisir", "titre-1"), false, "menu fermé");
  assert.equal(await g.commande("fermerMenu"), false);
  // Aucun bloc : une liste vide ; puis chaque façon de fermer le dit une fois.
  const fermetures = {
    fermerMenu: ["zz", () => g.commande("fermerMenu")],
    espace: ["", () => g.page.keyboard.press("Space")],
    "retour arrière": ["", () => g.page.keyboard.press("Backspace")],
    "toucher ailleurs": ["ta", () => g.page.tap(".ProseMirror h2")],
    "perte du clavier": ["ta", () => g.page.evaluate(() => document.activeElement.blur())],
  };
  for (const [quoi, [requete, fermer]] of Object.entries(fermetures)) {
    const avant = (await g.recu("menu")).length;
    await g.ecrire(1, ` /${requete}`);
    const ouvert = await g.dernier("menu");
    assert.deepEqual([ouvert.ouvert, ouvert.requete], [true, requete], quoi);
    if (requete === "zz") assert.deepEqual(ouvert.choix, []);
    await fermer();
    await g.attendre("menu", { ouvert: false });
    assert.equal((await g.recu("menu")).length, avant + requete.length + 2, quoi);
  }
  assert.match(await doc(), /\/zz .*\/ta/, "fermer laisse le texte");
  console.log("ok : menu de l'app");

  // ---- Le « + » de l'app : le menu s'ouvre au curseur, sans rien taper ; fermé seul, il n'a rien laissé
  id = await note("Bouton plus", "Un\n\nDeux");
  const plus = await iphone(id);
  const texte = () => plus.page.evaluate(() => document.querySelector("#editor").pmView.state.doc.toString().replaceAll("\u00a0", " "));
  assert.equal(await plus.page.evaluate(() => typeof window.survolEditeur.ouvrirMenu), "function", "l'app y cherche la commande");
  assert.equal(await plus.commande("ouvrirMenu"), false, "en lecture, rien ne s'écrit");
  await plus.commande("ecrire");
  await plus.commande("menusNatifs");
  await plus.ecrire(0, "");
  assert.equal(await plus.commande("ouvrirMenu"), true);
  assert.equal(await texte(), 'doc(paragraph("Un /"), paragraph("Deux"))', "précédé d'une espace : « / » ne s'ouvre qu'en début de mot");
  const ouvert = await plus.dernier("menu");
  assert.deepEqual([ouvert.ouvert, ouvert.requete, ouvert.choix.length], [true, "", 13]);
  assert.equal(await plus.commande("ouvrirMenu"), false, "déjà ouvert");
  assert.equal(await plus.commande("fermerMenu"), true);
  assert.equal(await texte(), 'doc(paragraph("Un"), paragraph("Deux"))', "la barre oblique ne reste pas seule");
  await plus.attendre("menu", { ouvert: false });
  await plus.page.keyboard.type(" ");
  assert.equal(await plus.commande("ouvrirMenu"), true);
  assert.equal(await texte(), 'doc(paragraph("Un /"), paragraph("Deux"))', "après une espace : « / » seul");
  assert.equal(await plus.commande("choisir", "titre-2"), true);
  assert.equal(await texte(), 'doc(heading("Un "), paragraph("Deux"))');
  await plus.ecrire(1, "");
  assert.equal(await plus.commande("ouvrirMenu"), true);
  await plus.page.keyboard.type("zz");
  assert.equal(await plus.commande("fermerMenu"), true);
  assert.match(await texte(), /Deux \/zz/, "ce qui a été tapé reste");
  await plus.fermer();
  console.log("ok : bouton + de l'app");

  // ---- La ligne en cours ne passe jamais sous les barres de l'app ni sous le clavier
  const cdp = await g.ctx.newCDPSession(g.page);
  const barres = { top: 100, bottom: 60 };
  await cdp.send("Emulation.setSafeAreaInsetsOverride", { insets: { ...barres, topMax: 100, bottomMax: 60 } });
  await g.page.evaluate(() => scrollTo(0, 0));
  assert.ok((await g.page.locator(".note-title").boundingBox()).y >= barres.top, "le titre commence sous la barre de l'app");
  const visible = async (quoi) => {
    await pause(200);
    const c = await g.page.evaluate(() => {
      const v = document.querySelector("#editor").pmView;
      const { top, bottom } = v.coordsAtPos(v.state.selection.head);
      return { top, bas: visualViewport.height - bottom };
    });
    assert.ok(c.top >= barres.top && c.bas >= barres.bottom, `${quoi} : ${JSON.stringify(c)}`);
  };
  await g.ecrire(1, "");
  for (let i = 0; i < 40; i++) await g.page.keyboard.press("Enter");
  await g.page.keyboard.type("bas");
  await visible("en écrivant en bas");
  await g.page.setViewportSize({ width: 390, height: 400 });
  await visible("le clavier s'ouvre");
  for (let i = 0; i < 20; i++) await g.page.keyboard.press("ArrowUp");
  await visible("en remontant");
  // Le curseur n'était pas à l'écran : l'ouverture du clavier ne déplace pas la lecture.
  await g.page.evaluate(() => scrollTo(0, 0));
  await g.page.setViewportSize({ width: 390, height: 350 });
  await pause(200);
  assert.equal(await g.page.evaluate(() => scrollY), 0);
  await g.page.setViewportSize({ width: 390, height: 700 });
  // Les autres menus flottants restent entre les barres et suivent la page.
  await g.page.evaluate(() => {
    const v = document.querySelector("#editor").pmView;
    v.dispatch(v.state.tr.setSelection(v.state.selection.constructor.create(v.state.doc, 1, v.state.doc.content.size - 1)));
  });
  const bulle = g.page.locator(".ed-bubble:popover-open");
  for (const y of [0, 300, 9999]) {
    await g.page.evaluate((v) => scrollTo(0, v), y);
    await pause(200);
    const box = await bulle.boundingBox();
    assert.ok(box.y >= barres.top && box.y + box.height <= 700 - barres.bottom && box.x >= 0 && box.x + box.width <= 390, `${y} : ${JSON.stringify(box)}`);
  }
  await g.fermer();
  console.log("ok : barres et clavier");

  // ---- Coupure longue : au bout de deux minutes, la note passe en lecture, et revient avec le réseau
  id = await note("Longue coupure", "Texte");
  const f = await iphone(id);
  await f.commande("ecrire");
  await f.page.clock.install();
  f.r.passer("coupe");
  await f.attendre("etat", { valeur: "hors_ligne", fige: false });
  await f.page.clock.fastForward(121000);
  await f.attendre("etat", { valeur: "hors_ligne", fige: true });
  assert.equal(await editable(f), "false");
  f.r.passer("ok");
  await f.page.clock.runFor(20000);
  await f.attendre("etat", { valeur: "enregistre", fige: false });
  assert.equal(await editable(f), "true");
  await f.fermer();
  console.log("ok : coupure longue");

  await site;
  assert.deepEqual(erreurs, []);
  console.log("editeur-app.mjs : ok");
} catch (e) {
  console.error(e);
  process.exitCode = 1;
}
await s.arreter();
process.exit();
