// Fichiers sur téléphone (lot 3 de la refonte v14), dans un vrai navigateur et contre le vrai dashu : en-tête de verre
// (titre centré, « < » vers le dossier du dessus), sous-dossiers qu'on ouvre au doigt, capsule de recherche, actions
// atteignables, fichier ouvert, et le bureau inchangé (grand titre, fil d'Ariane, pas d'en-tête de verre visible).
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/fichiers-ios.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";
import { fichiersDeTest } from "./graines.mjs";

const [bin, port = "3987"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
try {
  await fichiersDeTest(s);
  const calme = ".splash { display: none !important; }";
  const erreurs = [];
  const contexte = (largeur) =>
    s.nav.newContext({ viewport: { width: largeur, height: 844 }, storageState: s.etat, bypassCSP: true, hasTouch: largeur < 600, isMobile: largeur < 600 });
  const ouvrir = async (ctx, chemin) => {
    const p = await ctx.newPage();
    p.on("pageerror", (e) => { console.log("ERR", p.url(), String(e).slice(0, 60)); erreurs.push(String(e)); });
    await p.goto(`${s.base}${chemin}`);
    await p.addStyleTag({ content: calme });
    return p;
  };
  const visible = (p, sel) => p.locator(sel).first().isVisible();
  const titre = async (p) => (await p.locator(".mnav-t h1").innerText()).trim();
  // Rien ne dépasse de l'écran : ni la page, ni l'en-tête (la pastille d'espace reste entière), ni le titre sous elle.
  const tient = async (p, quoi, rond = true) => {
    // Sur un téléphone, une page trop large agrandit la fenêtre d'affichage (innerWidth suit) : on compare à 390, la largeur réelle.
    const large = await p.evaluate(() => [innerWidth, document.documentElement.scrollWidth, [...document.querySelectorAll("body *")].filter((e) => e.getBoundingClientRect().right > 391 && !e.closest(".tabbar, .toast, dialog")).slice(0, 3).map((e) => e.className || e.tagName)]);
    assert.ok(large[0] <= 390 && large[1] <= 390, `${quoi} : pas de défilement horizontal ${large}`);
    if (await p.locator(".mnav .pastille").count()) {
      assert.equal((await p.locator(".mnav .pastille").boundingBox()).width === 44, rond, `${quoi} : pastille en rond ${rond}`);
    }
    const r = await p.evaluate(() => {
      const box = (sel) => document.querySelector(sel)?.getBoundingClientRect();
      const t = box(".mnav-t h1"), pa = box(".mnav-r .gbtn"), n = box(".mnav");
      return { t: t && [t.left, t.right], pa: pa && [pa.left, pa.right], n: n && [n.left, n.right], w: innerWidth };
    });
    assert.ok(r.pa[1] <= r.w + 0.5 && r.pa[0] >= 0, `${quoi} : la pastille est entière ${r.pa}`);
    assert.ok(Math.abs((r.t[0] + r.t[1]) / 2 - r.w / 2) < 1, `${quoi} : titre centré ${r.t}`);
    assert.ok(r.t[1] <= r.pa[0] + 0.5, `${quoi} : le titre ne passe pas sous la pastille ${r.t} ${r.pa}`);
  };

  const tel = await contexte(390);
  let p = await ouvrir(tel, "/e/perso/files");

  // ---- Racine (vue par espaces) : titre centré, pas de « < », recherche en capsule, lignes de 44 px au moins
  assert.equal(await titre(p), "Fichiers");
  assert.equal(await visible(p, ".mnav [data-retour]"), false, "pas de « < » à la racine");
  await tient(p, "racine", false);
  assert.ok(await visible(p, ".mnav .pastille .lbl"), "l'espace est écrit, pas seulement un point");
  assert.equal(await p.locator(".mnav-t h1").evaluate((e) => e.scrollWidth > e.clientWidth), false, "« Fichiers » tient en entier");
  const cap = await p.locator(".searchbar").boundingBox();
  assert.ok(cap.height >= 44 && cap.height <= 48, `capsule de recherche : ${cap.height}`);
  assert.ok(Math.abs(cap.x + cap.width / 2 - 195) < 2, "capsule centrée dans l'écran");
  const bord = await p.locator(".searchbar input[type=search]").evaluate((e) => getComputedStyle(e).borderTopWidth);
  assert.equal(bord, "0px", "un seul trait : la capsule, pas le champ");
  const icone = await p.locator(".searchbar > .i").boundingBox();
  const champ = await p.locator(".searchbar input[type=search]").boundingBox();
  assert.ok(icone.x + icone.width <= champ.x + 0.5, "l'icône ne recouvre pas la saisie");
  assert.ok((await p.locator(".file-list > li").first().boundingBox()).height >= 44, "ligne d'au moins 44 px");

  // Le détail est sous le nom, aligné avec lui (pas sous l'icône) ; la jauge est sous la liste.
  const nom = await p.locator(".file-n > span").first().boundingBox();
  const detail = await p.locator(".file-meta").first().boundingBox();
  assert.ok(Math.abs(nom.x - detail.x) < 1 && detail.y >= nom.y + nom.height - 1, `détail sous le nom : ${JSON.stringify([nom, detail])}`);
  const liste = await p.locator(".file-list").last().boundingBox();
  assert.ok((await p.locator("#quota-gauge").boundingBox()).y >= liste.y + liste.height, "jauge sous la liste");
  assert.equal(await visible(p, ".dropzone"), false, "pas de zone de dépôt");

  // « + » : la feuille envoie dans l'espace choisi.
  await p.tap("[data-sheet-open=sheet-fichiers]");
  await p.waitForSelector("#sheet-fichiers[open]");
  // Sur la liste des espaces, l'iPhone la déplierait par-dessus la feuille.
  assert.equal(await p.evaluate(() => document.activeElement.id), "sheet-fichiers-t", "le focus va au titre de la feuille");
  const ecole = await p.locator("[data-upload-select] option", { hasText: "École" }).getAttribute("value");
  await p.selectOption("[data-upload-select]", ecole);
  const ouvert = p.waitForRequest((q) => q.method() === "POST" && q.url().includes("/files/uploads?"));
  await p.setInputFiles("#sheet-fichiers [data-upload-input]", { name: "Été & co #1.txt", mimeType: "text/plain", buffer: Buffer.from("x") });
  assert.equal(new URL((await ouvert).url()).searchParams.get("space"), ecole, "l'espace choisi dans la feuille");
  await p.waitForFunction(() => !document.querySelector("#sheet-fichiers[open]"));
  await p.waitForFunction(() => /École\s+1/.test(document.querySelector(".tuiles").innerText));

  // ---- Un espace, puis un dossier, puis un sous-dossier : tout s'ouvre au doigt
  await p.goto(`${s.base}/e/perso/files?dossier=espace`);
  assert.equal(await titre(p), "Perso");
  assert.equal(await visible(p, ".mnav [data-retour]"), true, "« < » dans un espace");
  await tient(p, "espace Perso");
  const noms = (await p.locator(".tuiles .folder-name, .file-list .file-name").allInnerTexts()).map((t) => t.trim());
  assert.ok(noms.includes("Cours"), `le dossier est listé : ${noms}`);

  await p.tap(".tuiles a:has-text('Cours')");
  await p.waitForFunction(() => document.querySelector(".mnav-t h1")?.textContent.trim() === "Cours");
  await tient(p, "dossier Cours");
  // Nouveau dossier : seconde feuille, ouverte depuis la première ; un nom à rallonge ne fait pas déborder la page.
  await p.tap("[data-sheet-open=sheet-fichiers]");
  await p.tap("[data-sheet-open=sheet-dossier]");
  const long = `<b>L'été</b> & ${"très".repeat(12)}`;
  await p.fill("#sheet-dossier input[name=name]", long.slice(0, 60));
  await p.tap("#sheet-dossier button[type=submit]");
  await p.waitForFunction((n) => [...document.querySelectorAll(".folder-name")].some((e) => e.innerText.trim() === n), long.slice(0, 60));
  await tient(p, "nom long");

  // Le sous-dossier (défaut connu : on ne pouvait pas le parcourir au téléphone).
  await p.tap(".tuiles a:has-text('Réseaux')");
  await p.waitForFunction(() => document.querySelector(".mnav-t h1")?.textContent.trim() === "Réseaux");
  assert.match(await p.locator(".file-list").innerText(), /Notes-VLAN\.txt/, "le contenu du sous-dossier");
  await tient(p, "sous-dossier Réseaux");

  // « < » remonte d'un cran à chaque fois, jusqu'à la racine.
  await p.tap(".mnav [data-retour]");
  await p.waitForFunction(() => document.querySelector(".mnav-t h1")?.textContent.trim() === "Cours");
  await p.tap(".mnav [data-retour]");
  await p.waitForFunction(() => document.querySelector(".mnav-t h1")?.textContent.trim() === "Perso");

  // ---- Recherche : filtre la liste sans recharger la page
  await p.fill(".searchbar input[type=search]", "rapport");
  await p.waitForFunction(() => document.querySelectorAll(".file-list > li").length === 1, null, { timeout: 8000 });
  assert.match(await p.locator(".file-list").innerText(), /Rapport de stage\.txt/);

  // ---- Fichier ouvert : le nom entier en titre, les actions en feuille
  await p.fill(".searchbar input[type=search]", "");
  await p.waitForFunction(() => document.querySelectorAll(".file-list > li").length > 1, null, { timeout: 8000 });
  await p.tap(".file-list a:has-text('Rapport de stage.txt')");
  await p.waitForFunction(() => /Rapport/.test(document.querySelector(".mnav-t h1")?.textContent || ""));
  assert.equal(await p.locator(".mnav-t h1").evaluate((e) => e.scrollWidth > e.clientWidth), false, "le nom tient en entier");
  await tient(p, "fichier");
  assert.equal(await visible(p, ".file-view-head h1"), false, "le titre du bureau est caché");
  assert.match(await p.locator("main").innerText(), /Brouillon du rapport\./);
  // « Télécharger » seul à l'écran ; le reste dans « … », qui ouvre les mêmes fenêtres.
  assert.deepEqual((await p.locator(".file-view-actions .btn:visible").allInnerTexts()).map((t) => t.trim()), ["Télécharger"]);
  await p.tap("[data-sheet-open=sheet-fichier]");
  await p.tap("#sheet-fichier [popovertarget=pm-share]");
  await p.waitForSelector("#pm-share:popover-open");
  await tient(p, "fenêtre Partager");
  await p.keyboard.press("Escape");
  await p.tap("[data-sheet-open=sheet-fichier]");
  await p.tap("#sheet-fichier [popovertarget=pm-rename-file]");
  const boite = await p.locator("#pm-rename-file").boundingBox();
  assert.ok(boite.x >= 0 && boite.x + boite.width <= 390 && boite.y > 44, `fenêtre Renommer dans l'écran : ${JSON.stringify(boite)}`);
  await p.fill("#pm-rename-file input[name=name]", "Rapport final");
  await p.tap("#pm-rename-file button[type=submit]");
  await p.waitForFunction(() => document.querySelector(".mnav-t h1")?.textContent.trim() === "Rapport final.txt");
  await p.close();

  // ---- Corbeille : en-tête de verre, « < » vers la racine
  p = await ouvrir(tel, "/files?dossier=corbeille");
  assert.equal(await titre(p), "Corbeille");
  assert.match(await p.locator(".mnav [data-retour]").getAttribute("href"), /dossier=racine/);
  await tient(p, "corbeille");
  await p.close();

  // ---- Filtres et tuiles : rien de coupé, à 390 et 360 px, taille normale et 112 %
  await s.api("POST", "/folders", { name: "Administratif-et-comptabilité", space: "perso" });
  for (let i = 1; i <= 8; i++) await s.api("POST", "/notes", { title: `Fiche ${i}`, body_md: "Texte.", space: "perso", tags: ["bts"] });
  for (const largeur of [390, 360]) {
    const ctx = await contexte(largeur);
    p = await ouvrir(ctx, "/e/perso/files");
    for (const taille of ["", "large"]) {
      if (taille) await p.evaluate(() => (document.querySelector(".app").dataset.size = "large"));
      const quoi = `${largeur} ${taille}`;
      const puces = await p.locator(".file-tools .chip:visible").evaluateAll((l) => l.map((e) => {
        const r = e.getBoundingClientRect(), n = e.parentElement.getBoundingClientRect(), texte = document.createRange();
        texte.selectNodeContents(e);
        const c = texte.getBoundingClientRect();
        return { nom: e.textContent.trim(), g: r.left, d: r.right, entier: r.right <= n.right + 0.5 && c.left >= r.left && c.right <= r.right, y: r.top };
      }));
      assert.equal(puces.length, 4, `${quoi} : Tout, Notes, Fichiers, Trier ${JSON.stringify(puces)}`);
      assert.ok(puces.every((c) => c.entier && c.g >= 0 && c.d <= largeur), `${quoi} : puces entières ${JSON.stringify(puces)}`);
      if (!(largeur === 360 && taille)) assert.ok(puces.every((c) => Math.abs(c.y - puces[0].y) < 1), `${quoi} : une seule ligne ${JSON.stringify(puces)}`);
      const mot = await p.locator(".tuile .un-mot", { hasText: "Administratif" }).evaluate((e) => [e.getClientRects().length, e.offsetHeight, parseFloat(getComputedStyle(e).lineHeight)]);
      assert.ok(mot[1] <= mot[2] + 1, `${quoi} : un seul mot, une seule ligne ${mot}`);
    }
    await p.tap("[popovertarget=pm-tri]");
    await p.tap("#pm-tri a:has-text('#bts')");
    await p.waitForSelector(".file-tools .is-filtre");
    assert.equal(await p.locator(".file-list > li").count(), 8, "le tag filtre depuis « Trier »");
    await p.tap("[popovertarget=pm-tri]");
    assert.equal(await visible(p, "#pm-tri a:has-text('Seulement Perso')"), true);
    await ctx.close();
  }

  // ---- Bureau : rien ne change (l'en-tête de verre est caché, le grand titre et le fil d'Ariane restent)
  const bureau = await contexte(1280);
  p = await ouvrir(bureau, "/e/perso/files");
  assert.equal(await visible(p, ".mnav"), false, "pas d'en-tête de verre sur le bureau");
  assert.equal(await visible(p, ".page-head h1"), true, "le grand titre du bureau");
  assert.equal(await visible(p, ".space-kicker"), false, "l'île dit déjà l'espace");

  // La recherche est entre le nom et les boutons ; quand la place manque, elle passe dessous, au bord gauche.
  const tete = () => p.evaluate(() => [".page-head h1", ".searchbar", ".files-actions"].map((q) => { const r = document.querySelector(q).getBoundingClientRect(); return { x: r.left, d: r.right, y: r.top, b: r.bottom }; }));
  let [titreH, rech, boutons] = await tete();
  assert.ok(rech.x >= titreH.d && rech.d <= boutons.x && rech.y < titreH.b, `une ligne : ${JSON.stringify([titreH, rech, boutons])}`);
  // À 85 %, 870 px d'écran montrent 1 023 px de page : la place ne manque qu'en Grande (100 %).
  await p.setViewportSize({ width: 870, height: 800 });
  await p.evaluate(() => document.querySelector("#app").setAttribute("data-size", "large"));
  [titreH, rech, boutons] = await tete();
  assert.ok(rech.y >= boutons.b && Math.abs(rech.x - titreH.x) < 1, `dessous : ${JSON.stringify([titreH, rech, boutons])}`);
  await p.evaluate(() => document.querySelector("#app").removeAttribute("data-size"));
  await p.setViewportSize({ width: 1280, height: 800 });

  // Le nombre d'une tuile est au bord ; le menu prend sa place sans bouger le nom.
  assert.equal(await visible(p, ".file-tel"), false, "« Trier » du bureau n'a que le tri");
  const tuile = p.locator(".tuile", { hasText: "Administratif" });
  const mesure = () => tuile.evaluate((t) => { const r = (q) => t.querySelector(q).getBoundingClientRect(); const n = r(".folder-name"); return { bord: t.getBoundingClientRect().right - r(".tuile-n").right, nom: [n.left, n.right, t.offsetHeight] }; });
  const repos = await mesure();
  assert.ok(repos.bord <= 6, `nombre au bord : ${repos.bord}`);
  await tuile.hover();
  assert.deepEqual((await mesure()).nom, repos.nom, "rien ne saute au survol");
  await p.mouse.move(0, 0);
  await tuile.locator(".icon-btn").first().focus();
  await p.waitForFunction(() => { const t = [...document.querySelectorAll(".tuile")].find((e) => e.textContent.includes("Administratif")); return getComputedStyle(t.querySelector(".icon-btn")).opacity === "1" && getComputedStyle(t.querySelector(".tuile-n")).opacity === "0"; });
  assert.deepEqual((await mesure()).nom, repos.nom, "rien ne saute au clavier");

  // ---- La suite arrive au défilement : chaque élément une fois, chaque période une fois
  for (let i = 1; i <= 90; i++) await s.api("POST", "/notes", { title: `Séance ${i}`, body_md: "Compte rendu.", space: "perso" });
  await p.goto(`${s.base}/e/perso/files`);
  const total = 30 + Number((await p.locator("#suite").innerText()).match(/\d+/)[0]);
  const liens = () => p.locator(".file-list > li > a:first-child").evaluateAll((l) => l.map((a) => a.getAttribute("href")));
  while ((await liens()).length < total) {
    const avant = (await liens()).length;
    await p.locator("#suite").scrollIntoViewIfNeeded();
    await p.waitForFunction((n) => document.querySelectorAll(".file-list > li").length > n, avant, { timeout: 8000 });
  }
  assert.equal(new Set(await liens()).size, total, "aucun doublon");
  assert.equal(await p.locator("#suite").count(), 0, "plus de suite à la fin");
  const titres = await p.locator("h2.periode").allInnerTexts();
  assert.equal(new Set(titres).size, titres.length, `chaque période une fois : ${titres}`);
  await p.close();

  // ---- Deux envois rapprochés, serveur lent : les deux arrivent dans la liste, sans recharger la page
  p = await ouvrir(await contexte(1280), "/e/perso/files");
  // La réponse tarde, pas la demande : la première liste ne connaît pas encore le second fichier.
  await p.route(/\/files(\?|$)/, async (r) => {
    if (r.request().method() !== "GET") return r.continue().catch(() => {});
    const response = await r.fetch().catch(() => null);
    await p.waitForTimeout(800).catch(() => {});
    if (response) await r.fulfill({ response }).catch(() => {});
  });
  // Les 90 notes d'au-dessus ont l'heure à la seconde : un fichier de la même seconde passerait après elles.
  await p.waitForTimeout(1100);
  // Le second arrive pendant que la liste se relit pour le premier.
  const relue = p.waitForRequest((r) => r.method() === "GET" && /\/files$/.test(r.url()));
  for (const nom of ["envoi-un.txt", "envoi-deux.txt"]) {
    await p.setInputFiles("[data-upload-input] >> nth=0", { name: nom, mimeType: "text/plain", buffer: Buffer.from(nom) });
    await relue;
  }
  for (const nom of ["envoi-un.txt", "envoi-deux.txt"]) await p.waitForSelector(`.file-list a:has-text("${nom}")`, { timeout: 10000 });
  await p.unrouteAll({ behavior: "ignoreErrors" });
  // La ligne arrivée se pose en douceur (une fois) ; celles d'avant, non.
  const posee = p.locator(".file-row[data-new]");
  await posee.filter({ hasText: "envoi-deux.txt" }).waitFor({ timeout: 10000 });
  assert.equal(await posee.filter({ hasText: "Séance" }).count(), 0, "les lignes d'avant ne bougent pas");
  assert.equal(await posee.first().evaluate((l) => getComputedStyle(l).animationName), "atelier-pose");
  // Un rechargement et une recherche n'animent rien.
  await p.reload();
  assert.equal(await p.locator(".file-row[data-new]").count(), 0, "rechargement : rien ne se pose");
  await p.fill("input[type=search][name=q]", "envoi");
  await p.waitForFunction(() => location.search.includes("q=envoi") && !document.querySelector(".file-list a[href^='/notes/']"));
  assert.equal(await p.locator(".file-row[data-new]").count(), 0, "recherche : rien ne se pose");
  await p.close();

  assert.deepEqual(erreurs, [], "aucune erreur de page");
  console.log("fichiers-ios : tout est bon");
} finally {
  await s.arreter();
}
