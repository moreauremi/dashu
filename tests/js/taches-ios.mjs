// Tâches sur téléphone (lot 2 de la refonte v14), dans un vrai navigateur et contre le vrai dashu : en-tête de verre,
// contrôle segmenté (la pastille glisse, la colonne change sans recharger), sections d'échéance, la ligne de l'Accueil,
// glisser une carte d'une colonne à l'autre au toucher (appui long de 380 ms ; un doigt qui bouge avant = défilement ;
// relâché ailleurs = la carte revient), feuille d'ajout, tâche ouverte, et le bureau inchangé (glisser à la souris compris).
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/taches-ios.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";
import { tachesDeTest } from "./graines.mjs";

const [bin, port = "3985"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
try {
  const ids = await tachesDeTest(s);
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
  const statut = async (id) => (await s.api("GET", `/tasks/${id}`)).status;
  const visible = (p, sel) => p.locator(sel).first().isVisible();

  const tel = await contexte(390);
  const p = await ouvrir(tel, "/e/perso/tasks");
  const cdp = await tel.newCDPSession(p);
  const toucher = (type, x, y) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: type === "touchEnd" ? [] : [{ x, y, id: 1 }] });

  // ---- En-tête, segmenté, sections
  assert.equal(await p.locator(".mnav-t h1").innerText(), "Tâches");
  assert.equal(await p.locator(".mnav-t span").count(), 0, "le compte est dit une seule fois, dans l'onglet");
  assert.equal(await visible(p, ".page-head"), false, "l'en-tête du bureau est caché");
  assert.deepEqual(await p.locator(".board-tabs a").allInnerTexts().then((t) => t.map((x) => x.replace(/\s+/g, " ").trim())), ["À faire 7", "En cours 2", "Fait 2"]);
  const sections = (statut) => p.locator(`.board-col[data-status=${statut}] .board-cards`).evaluate((ul) => {
    // L'ordre à l'écran : celui de `order` (titres et cartes d'une section se suivent), puis celui du HTML.
    const r = []; let cle = "";
    const vus = [...ul.children].map((li, i) => [Number(getComputedStyle(li).order), i, li]).sort((a, b) => a[0] - b[0] || a[1] - b[1]);
    for (const [, , li] of vus) {
      if (li.classList.contains("board-sec")) { cle = li.textContent.trim(); r.push([cle]); } else r[r.length - 1].push(li.querySelector(".task-text").textContent);
    }
    return r;
  });
  assert.deepEqual(await sections("todo"), [
    ["En retard", "Rendez-vous chez le dentiste", "Rendre le TP de Debian"],
    ["Cette semaine", "Rendre le dossier E5", "Rapport de stage : plan", "Acheter le cadeau de Noël"],
    ["Plus tard", "Réviser les VLAN", "Préparer l'oral"],
  ]);
  assert.deepEqual((await sections("doing")).map((x) => x[0]), ["En retard", "Cette semaine"]);

  // ---- La ligne de l'Accueil : case ronde de 44 px, date en texte, une section en un seul bloc, mini-barre
  const e5 = p.locator(`.board-card[data-task="${ids.semaine1}"]`);
  assert.match(await e5.locator(".board-due").innerText(), /aujourd'hui/);
  assert.deepEqual(await e5.locator(".board-due").evaluate((e) => [e.classList.contains("is-late"), e.classList.contains("is-today")]), [false, true]);
  assert.ok(await e5.locator(".board-high").count(), "priorité haute");
  assert.deepEqual(await e5.locator(".board-bar").evaluate((e) => [e.value, e.max]), [1, 3]);
  assert.match(await e5.locator(".board-items").innerText(), /1\/3/);
  assert.ok(await p.locator(`.board-card[data-task="${ids.retard1}"] .board-due.is-late`).count(), "échéance dépassée : rouge");
  assert.ok(await p.locator(`.board-card[data-task="${ids.semaine2}"] .board-repeat`).count(), "répétition");
  const visage = (page, ligne) => page.locator(ligne).first().evaluate((e) => {
    const [c, t] = [e.querySelector(".check"), e.querySelector(".task-text")].map((x) => getComputedStyle(x));
    const rond = getComputedStyle(e.querySelector(".check"), "::before");
    return [c.width, c.height, rond.inset, rond.borderRadius, rond.borderColor, t.font, getComputedStyle(e).minHeight];
  });
  const ici = await visage(p, `.board-card[data-task="${ids.semaine1}"]`);
  assert.deepEqual(ici.slice(0, 4), ["44px", "44px", "10px", "50%"], "case ronde de 24 px, 44 px sous le doigt");
  const [haut, milieu, dernier] = await p.locator(".board-col[data-status=todo] .board-card.s1").evaluateAll((l) =>
    l.map((e) => ({ y: e.getBoundingClientRect(), s: getComputedStyle(e) })).map(({ y, s }) => [y.top, y.bottom, s.borderTopLeftRadius, s.borderBottomLeftRadius]));
  assert.deepEqual([haut.slice(2), milieu.slice(2), dernier.slice(2)], [["14px", "0px"], ["0px", "0px"], ["0px", "14px"]], "un seul bloc arrondi");
  assert.ok(Math.abs(haut[1] - milieu[0]) < 1 && Math.abs(milieu[1] - dernier[0]) < 1, "lignes jointives");
  assert.equal(await p.evaluate(() => document.documentElement.scrollWidth - innerWidth), 0, "rien ne déborde");
  assert.ok(await visible(p, ".bar-seul .gbtn"), "« + » rond");

  // ---- Segmenté : la colonne change sans recharger, la pastille glisse
  await p.evaluate(() => (window.__marque = 1));
  await p.tap(".board-tabs a >> nth=1");
  assert.ok(await p.evaluate(() => document.getAnimations().some((a) => a.effect?.pseudoElement === "::before")), "la pastille glisse (ressort)");
  assert.equal(await p.locator(".board").getAttribute("data-column"), "doing");
  assert.equal(await p.evaluate(() => window.__marque), 1, "pas de rechargement");
  assert.match(p.url(), /colonne=doing/);
  assert.equal(await p.locator(".board-tabs a[aria-current=true]").count(), 1);
  assert.ok(await p.locator(`.board-card[data-task="${ids.cours1}"]`).isVisible());
  assert.equal(await p.locator(`.board-card[data-task="${ids.semaine1}"]`).isVisible(), false);
  await p.tap(".board-tabs a >> nth=0");
  await p.waitForFunction(() => document.querySelector(".board").dataset.column === "todo");

  // ---- Glisser : un doigt qui bouge avant 380 ms fait défiler, ne glisse pas
  const carte = async (id) => p.locator(`.board-card[data-task="${id}"]`).boundingBox();
  let b = await carte(ids.retard1);
  await toucher("touchStart", b.x + 150, b.y + 30);
  await toucher("touchMove", b.x + 150, b.y + 80);
  await p.waitForTimeout(520);
  assert.equal(await p.locator(".board-ghost").count(), 0, "défilement : pas de carte levée");
  await toucher("touchEnd");
  assert.equal(await statut(ids.retard1), "todo");

  /** Le geste, puis la réponse du serveur à ce qu'il envoie. */
  const envoye = (page, adresse, geste) => Promise.all([page.waitForResponse((r) => r.request().method() === "POST" && adresse.test(new URL(r.url()).pathname)), geste()]);
  const STATUT = /\/tasks\/\d+\/status$/;

  // ---- Appui long, relâché hors des zones : la carte revient
  await p.evaluate(() => window.scrollTo(0, 0));
  b = await carte(ids.retard1);
  await toucher("touchStart", b.x + 150, b.y + 30);
  await p.waitForSelector(".board-ghost.is-lift");
  assert.equal(await p.locator(".board-ghost.is-lift").count(), 1, "la carte se soulève après 380 ms");
  assert.ok(await visible(p, ".board-zones.is-on .board-zone"), "trois zones apparaissent");
  assert.equal(await p.locator(".board-zone").count(), 3);
  await toucher("touchMove", b.x + 150, b.y + 200);
  await toucher("touchEnd");
  await p.waitForTimeout(500);
  assert.equal(await p.locator(".board-ghost").count(), 0);
  assert.equal(await statut(ids.retard1), "todo", "relâchée ailleurs : elle revient");
  assert.match(p.url(), /\/tasks/, "le relâchement n'ouvre pas la carte");

  // ---- Sur la zone « Fait » : la carte reste dans l'écran et ne cache pas le nom des zones ; un second doigt ne la vole pas ;
  //      la page quittée pendant le geste la repose
  const soulever = async (id, zone) => {
    await p.evaluate(() => window.scrollTo(0, 0));
    b = await carte(id);
    await toucher("touchStart", b.x + 150, b.y + 30);
    await p.waitForSelector(".board-ghost.is-lift");
    await p.waitForTimeout(450); // les zones sont montées
    const z = await p.locator(`.board-zone[data-drop-status=${zone}]`).boundingBox();
    await toucher("touchMove", z.x + z.width / 2, z.y + z.height / 2);
    await p.waitForSelector(`.board-zone[data-drop-status=${zone}].is-drop-target`);
    return z;
  };
  const zoneFait = await soulever(ids.retard1, "done");
  const levee = await p.locator(".board-ghost").boundingBox();
  assert.ok(levee.x >= 0 && levee.x + levee.width <= 390, `la carte levée reste dans l'écran : ${JSON.stringify(levee)}`);
  assert.ok(levee.y + levee.height <= zoneFait.y, "la carte levée ne cache pas les zones");
  await p.evaluate(() => document.querySelector(".board-card:not(.is-dragging)").dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, pointerId: 77, pointerType: "touch", isPrimary: false })));
  assert.equal(await p.locator(".board-ghost").count(), 1);
  await p.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
  assert.equal(await p.locator(".board-ghost, .is-dragging, .board-zones.is-on").count(), 0, "geste interrompu : rien ne reste soulevé");
  await toucher("touchEnd");
  assert.equal(await statut(ids.retard1), "todo");

  // ---- Le serveur refuse, puis la connexion tombe : la carte revient à sa place, l'erreur se voit
  const ordre = () => p.locator(".board-col[data-status=todo] .board-card").evaluateAll((l) => l.map((c) => c.dataset.task));
  const avant = await ordre();
  for (const panne of [(r) => r.fulfill({ status: 500, body: "" }), (r) => r.abort()]) {
    await p.route("**/tasks/*/status", panne);
    await p.waitForTimeout(450); // le clic avalé après le geste d'avant
    await soulever(ids.retard1, "done");
    await toucher("touchEnd");
    await p.waitForSelector(".toast-error:has-text('pas été déplacée')");
    assert.deepEqual(await ordre(), avant, "la carte est revenue à sa place");
    assert.ok(await p.locator(`.board-card[data-task="${ids.retard1}"]`).isVisible());
    assert.equal(await p.locator(".board-card[aria-busy]").count(), 0);
    await p.unroute("**/tasks/*/status");
    await p.locator(".toast-error").evaluate((e) => e.remove());
  }
  assert.equal(await statut(ids.retard1), "todo");

  // ---- Cocher après avoir changé de segment : on reste dans la colonne affichée, les nombres suivent
  await p.tap(".board-tabs a >> nth=1");
  await p.tap(`.board-card[data-task="${ids.cours2}"] .check`);
  await p.waitForFunction(() => /En cours\s*1/.test(document.querySelector(".board-tabs").textContent));
  assert.equal(await p.locator(".board").getAttribute("data-column"), "doing", "cocher ne change pas de colonne");
  assert.match(await p.locator(".board-tabs a >> nth=2").innerText(), /Fait\s*3/);
  await p.goto(`${s.base}/e/perso/tasks`);
  await p.addStyleTag({ content: calme });

  // ---- Appui long puis relâché sur « En cours » puis « Fait »
  for (const [zone, attendu] of [["doing", "doing"], ["done", "done"]]) {
    await p.evaluate(() => window.scrollTo(0, 0));
    if (zone === "done") await p.tap(".board-tabs a >> nth=1"); // la carte est « En cours » après le premier dépôt
    await p.waitForSelector(`.board-card[data-task="${ids.retard1}"]`, { state: "visible" });
    await soulever(ids.retard1, zone);
    await envoye(p, STATUT, () => toucher("touchEnd"));
    assert.equal(await statut(ids.retard1), attendu, `déposée sur la zone ${zone}`);
    await p.goto(`${s.base}/e/perso/tasks`);
    await p.addStyleTag({ content: calme });
  }

  // ---- Au clavier et au lecteur d'écran : la poignée (menu « Déplacer vers ») et la ligne « Colonne » de la tâche
  const poignee = p.locator(".board-card .board-grip").first();
  assert.ok(await poignee.getAttribute("aria-label"), "poignée nommée");
  assert.ok((await p.locator(".board-card .pop-menu form").count()) >= 2, "menu Déplacer vers…");

  // ---- Feuille d'ajout : champs de 16 px au moins, la tâche arrive dans « À faire »
  await p.tap("[data-sheet-open=sheet-tache]");
  await p.waitForSelector("#sheet-tache[open]");
  const petits = await p.locator("#sheet-tache input:not([type=hidden]), #sheet-tache select").evaluateAll((l) => l.map((e) => parseFloat(getComputedStyle(e).fontSize)).filter((x) => x < 16));
  assert.deepEqual(petits, [], "champs de la feuille à 16 px au moins");
  await p.fill("#sheet-tache input[name=title]", "Appeler la banque");
  await p.tap("#sheet-tache button[type=submit]");
  await p.waitForSelector(".board-card:has-text('Appeler la banque')");

  // ---- « < » d'une tâche ouverte depuis « Fait » y revient, sans nouvelle entrée d'historique
  await p.tap(".board-tabs a >> nth=2");
  await p.waitForFunction(() => /colonne=done/.test(location.search));
  await p.locator(".board-card-title >> visible=true").first().tap();
  await p.waitForSelector(".task-detail");
  const entrees = await p.evaluate(() => history.length);
  await p.tap(".mnav [data-retour]");
  await p.waitForFunction(() => /colonne=done/.test(location.search), null, { timeout: 5000 });
  await p.waitForSelector(".board-tabs");
  assert.equal(await p.evaluate(() => history.length), entrees, "« < » est un vrai retour");
  await p.tap(".board-tabs a >> nth=0");
  await p.waitForSelector(".board-card:has-text('Appeler la banque') >> visible=true");

  // ---- Une tâche ouverte : « Détails », Enregistrer enregistre
  await p.tap(".board-card:has-text('Appeler la banque') .board-card-title");
  await p.waitForSelector(".task-detail");
  assert.equal(await p.locator(".mnav-t h1").innerText(), "Détails");
  assert.equal(await visible(p, ".space-actions"), false, "boutons du bureau cachés");
  const petitsDetail = await p.locator(".task-detail input:not([type=hidden]):not([type=checkbox]), .task-detail select, .task-detail textarea").evaluateAll((l) => l.filter((e) => e.offsetParent).map((e) => parseFloat(getComputedStyle(e).fontSize)).filter((x) => x < 16));
  assert.deepEqual(petitsDetail, [], "champs de la tâche à 16 px au moins");
  // Un titre long se lit en entier dans la tâche ouverte, et s'arrête à trois lignes dans la liste.
  const titre = p.locator("#tache-form [name=title]");
  const uneLigne = await titre.evaluate((e) => e.offsetHeight);
  await titre.fill("Appeler la banque ".repeat(5) + "\n" + "Appeler la banque ".repeat(5));
  assert.ok(await titre.evaluate((e, h) => e.offsetHeight > 2 * h && e.scrollHeight <= e.clientHeight + 1, uneLigne), "le titre long est entier");
  await envoye(p, /\/tasks\/\d+$/, () => titre.press("Enter"));
  assert.ok(JSON.stringify(await s.api("GET", "/tasks")).includes("Appeler la banque  Appeler"), "un titre collé sur deux lignes n'en a qu'une");
  await p.goto(`${s.base}/e/perso/tasks`);
  const longue = p.locator(".board-card-title:has-text('Appeler la banque') >> visible=true").first();
  assert.ok(await longue.evaluate((e) => Math.round(e.clientHeight / parseFloat(getComputedStyle(e).lineHeight))) === 3, "trois lignes au plus dans la liste");
  await longue.tap();
  await p.waitForSelector(".task-detail");
  await p.fill("#tache-form [name=title]", "Appeler la banque demain");
  await envoye(p, /\/tasks\/\d+$/, () => p.tap(".mnav-r button[form=tache-form]"));
  const tout = await s.api("GET", "/tasks");
  assert.ok(JSON.stringify(tout).includes("Appeler la banque demain"), "Enregistrer enregistre le titre");
  await p.goto(`${s.base}/e/perso/`);
  await p.waitForSelector("#jour-taches .task");
  assert.deepEqual(await visage(p, "#jour-taches .task:not(.is-done)"), ici, "le même visage que sur l'Accueil");
  await tel.close();

  // ---- Bureau : rien ne change (trois colonnes, pas de zones ni de « + »), et le glisser à la souris marche toujours
  const bureau = await contexte(1280);
  const b2 = await ouvrir(bureau, "/e/perso/tasks");
  for (const sel of [".board-zones", ".board-sec", ".bar-seul", ".ios-head", ".board-tabs", ".board-bar"]) assert.equal(await visible(b2, sel), false, `bureau : ${sel} caché`);
  assert.equal(await b2.locator(".board-col:visible").count(), 3);
  assert.ok(await visible(b2, ".page-head"));
  const cible = await b2.locator(".board-col[data-status=doing]").boundingBox();
  const source = await b2.locator(`.board-card[data-task="${ids.semaine3}"]`).boundingBox();
  await b2.mouse.move(source.x + 80, source.y + 20);
  await b2.mouse.down();
  await b2.mouse.move(source.x + 120, source.y + 60, { steps: 4 });
  // Tout en bas de la colonne, bien sous sa dernière carte.
  const gauche = await b2.locator(".board-col[data-status=todo]").boundingBox();
  assert.equal(cible.height, gauche.height, "bureau : les colonnes ont la même hauteur");
  await b2.mouse.move(cible.x + cible.width / 2, cible.y + cible.height - 8, { steps: 6 });
  assert.ok(await b2.locator(".board-col[data-status=doing].is-drop-target").count(), "bureau : toute la colonne s'allume");
  await envoye(b2, STATUT, () => b2.mouse.up());
  assert.equal(await statut(ids.semaine3), "doing", "bureau : glisser à la souris");
  // Un autre morceau arrive entre la réponse et le remplacement (le rail du jour, sur un appareil lent) : la carte se pose quand même.
  await b2.evaluate(() => {
    document.addEventListener("htmx:beforeSwap", (e) => {
      if (e.detail.target === document.body) window.htmx.swap(document.body.appendChild(document.createElement("div")), "<p></p>", { swapStyle: "innerHTML" });
    });
  });
  // Deux ajouts de suite sans quitter le champ, dits au lecteur d'écran.
  await b2.click(".board-add input[name=title]");
  for (const titre of ["Relire le contrat", "Rendre la clé"]) {
    await b2.keyboard.type(titre);
    await envoye(b2, /\/tasks\/quick$/, () => b2.keyboard.press("Enter"));
    await b2.waitForFunction((t) => [...document.querySelectorAll("[role=status]")].some((e) => e.textContent === `Ajouté : ${t}`), titre);
    assert.ok(await b2.evaluate(() => document.activeElement.matches(".board-add input[name=title]") && !document.activeElement.value), "bureau : le champ garde le focus");
  }
  // La carte ajoutée se pose (une seule, sans toucher aux autres) ; un filtre ou un rechargement n'animent rien.
  await b2.locator(".board-card[data-new]").waitFor({ timeout: 5000 });
  assert.equal(await b2.locator(".board-card[data-new]").count(), 1, "bureau : une seule carte se pose");
  assert.equal(await b2.locator(".board-card[data-new]").evaluate((c) => getComputedStyle(c).animationName), "atelier-pose");
  // Le choix en cours porte le nom de la transition, une fois sur la page.
  const noms = () => b2.evaluate(() => [...document.querySelectorAll("*")].filter((e) => getComputedStyle(e).viewTransitionName === "choix").length);
  assert.equal(await noms(), 1, "bureau : un seul « choix » par page");
  const courant = await b2.locator(".board-filters .chip[aria-current]").innerText();
  await b2.click(".board-filters .chip:not([aria-current])");
  await b2.waitForFunction((avant) => document.querySelector(".board-filters .chip[aria-current]")?.textContent !== avant, courant);
  assert.equal(await b2.locator(".board-card[data-new]").count(), 0, "bureau : un filtre n'anime rien");
  assert.equal(await noms(), 1, "bureau : toujours un seul « choix »");
  await b2.reload();
  assert.equal(await b2.locator(".board-card[data-new]").count(), 0, "bureau : un rechargement n'anime rien");
  await bureau.close();

  assert.deepEqual(erreurs, [], "aucune erreur JavaScript");
  console.log("taches-ios : OK");
} finally {
  await s.arreter();
}
