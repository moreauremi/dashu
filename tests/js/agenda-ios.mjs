// Agenda sur téléphone (lot 2 de la refonte v14), dans un vrai navigateur et contre le vrai dashu : le Jour (titre en
// deux lignes, frise L–D, grille horaire, événements qui se chevauchent, journée entière, événement de plusieurs jours),
// le Mois (grille continue, barres fines, toucher un jour ouvre le Jour), « Aujourd'hui » et « + », pas de vue Semaine
// (une ancienne adresse tombe sur le Jour), et le bureau inchangé (semaine, pas d'en-tête de verre).
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/agenda-ios.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";
import { evenementsDeTest, jourParis } from "./graines.mjs";

const [bin, port = "3987"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
try {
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
  const visible = (p, sel) => p.locator(sel).first().isVisible();
  const aujourdhui = jourParis(0);

  // ---- Agenda vide, à 320 px, 112 %, sur un écran de 640 px : les boutons flottants (« Aujourd'hui », « + ») ne passent
  // pas sur « Ajouter un événement » (ils le recouvraient). Avant les événements de test : sans eux l'agenda est vide.
  const etroit = await contexte(320);
  const vide = await ouvrir(etroit, `/calendar?view=day&date=${jourParis(2)}`);
  await vide.setViewportSize({ width: 320, height: 640 });
  await vide.evaluate(() => (document.getElementById("app").dataset.size = "large"));
  assert.ok(await visible(vide, ".cal-page > .empty-state .cta-row .btn"), "agenda vide : ses deux boutons");
  const recouvre = await vide.evaluate(() => {
    const boite = (e) => e.getBoundingClientRect();
    const flottants = [...document.querySelectorAll(".bar-cal > *")].filter((e) => e.getClientRects().length);
    return [...document.querySelectorAll(".cal-page > .empty-state .cta-row .btn")].flatMap((c) =>
      flottants
        .filter((f) => { const [x, y] = [boite(f), boite(c)]; return x.left < y.right && y.left < x.right && x.top < y.bottom && y.top < x.bottom; })
        .map((f) => `${f.textContent.trim() || f.getAttribute("aria-label")} sur ${c.textContent.trim()}`),
    );
  });
  assert.deepEqual(recouvre, [], "agenda vide : rien ne passe sur ses boutons");
  await etroit.close();
  evenementsDeTest(s);

  const tel = await contexte(390);
  // ---- /calendar (la semaine, par défaut) tombe sur le Jour ; une ancienne adresse « semaine » aussi, avec sa date
  const p = await tel.newPage();
  p.on("pageerror", (e) => erreurs.push(String(e)));
  let chargements = 0;
  p.on("load", () => chargements++);
  await p.goto(`${s.base}/calendar`);
  await p.waitForURL(/view=day/);
  await p.waitForSelector(".cal-strip");
  assert.match(p.url(), new RegExp(`date=${aujourdhui}`));
  assert.equal(chargements, 1, "la semaine est remplacée par le Jour sans recharger la page");
  await p.addStyleTag({ content: calme });
  await p.goto(`${s.base}/calendar?view=week&date=${jourParis(9)}`);
  await p.waitForURL(/view=day/);
  assert.match(p.url(), new RegExp(`date=${jourParis(9)}`), "la date demandée est gardée");
  await p.goto(`${s.base}/calendar?view=day&date=${aujourdhui}`);
  await p.addStyleTag({ content: calme });

  // ---- Jour : titre en deux lignes, frise L–D
  assert.match(await p.locator(".mnav-t h1").innerText(), /^\d{1,2} \p{L}+$/u);
  assert.match(await p.locator(".mnav-t span").innerText(), /^\p{L}+ · semaine \d+$/u);
  assert.equal(await visible(p, ".cal-head"), false, "l'en-tête du bureau est caché");
  assert.deepEqual(await p.locator(".cal-strip .cl").allInnerTexts(), ["L", "M", "M", "J", "V", "S", "D"]);
  assert.equal(await p.locator(".cal-strip a[aria-current=date]").count(), 1);
  assert.equal(await p.locator(".cal-strip a.is-today").count(), 1);
  assert.equal(await p.locator(".cal-strip a.is-selected .cn").evaluate((e) => getComputedStyle(e).backgroundColor !== "rgba(0, 0, 0, 0)"), true, "le jour choisi est dans l'accent");
  // ---- La courbe de la semaine : au plus 58 px de plus que l'ancienne frise (68 px), dont 8 pour le rond du jour agrandi ; sept jours, l'aile sur maintenant.
  assert.ok(await p.locator(".courbe").evaluate((e) => e.offsetHeight) <= 126, "hauteur de la courbe");
  assert.equal(await p.locator(".courbe .cal-strip a").count(), 7);
  assert.ok(await visible(p, ".courbe-aile"), "l'aile sur maintenant");
  // ---- Grille : les événements, deux qui se chevauchent côte à côte, la journée entière et l'événement de plusieurs jours
  const titres = await p.locator(".cal-col .ev strong").allInnerTexts();
  for (const t of ["Cours de maths", "Déjeuner avec Léa", "Réseaux, TP en salle B12", "Appel avec le tuteur", "Salle de sport"]) assert.ok(titres.includes(t), `${t} dans la grille`);
  const place = async (t) => p.locator(`.ev:has-text("${t}")`).boundingBox();
  const [tp, appel] = [await place("Réseaux, TP"), await place("Appel avec")];
  assert.ok(tp.x + tp.width <= appel.x + 4 || appel.x + appel.width <= tp.x + 4, "les événements simultanés sont côte à côte");
  assert.ok(tp.y < appel.y + appel.height && appel.y < tp.y + tp.height, "…et se chevauchent dans le temps");
  assert.deepEqual((await p.locator(".cal-allday").allInnerTexts()).map((t) => t.replace(/\s+/g, " ").trim()).sort(), ["Entreprise · Jour férié", "École · Séminaire de trois jours dès 17:00"].sort());
  assert.ok(await visible(p, ".cal-allday"), "journée entière visible");
  assert.deepEqual(await p.locator(".cal").evaluate((e) => [e.dataset.firstHour, e.dataset.hours]), ["9", "11"], "de 9 h à 20 h : du premier au dernier événement, une heure de marge");
  assert.deepEqual(await p.locator(".cal-allday").evaluateAll((l) => l.map((e) => e.dataset.space).sort()), ["blue", "green"], "journée entière dans la couleur de son espace");
  const [titreBox, pastilleBox] = [await p.locator(".mnav-t").boundingBox(), await p.locator(".mnav .pastille").boundingBox()];
  assert.ok(titreBox.x + titreBox.width + 8 <= pastilleBox.x, "le titre ne touche pas la pastille");
  const heures = await p.evaluate(() => {
    const h = document.querySelector(".cal-hours span").getBoundingClientRect();
    return (h.top + h.bottom) / 2 - document.querySelector(".cal-col").getBoundingClientRect().top;
  });
  assert.ok(Math.abs(heures) <= 1, `l'heure est centrée sur son trait : ${heures}`);
  assert.equal(await p.locator(".ev[data-space]").count() > 0, true, "couleur de l'espace sur les événements d'un autre espace");
  // l'événement de plusieurs jours reste dans la journée entière du lendemain, pas Salle de sport
  // Le dimanche, demain est dans l'autre semaine : la frise ne l'a pas.
  const demain = p.locator(`.cal-strip a[href$="date=${jourParis(1)}"]`);
  if (await demain.count()) await demain.tap();
  else await p.goto(`${s.base}/calendar?view=day&date=${jourParis(1)}`);
  await p.waitForURL(new RegExp(`date=${jourParis(1)}`));
  assert.ok((await p.locator(".cal-allday").allInnerTexts()).join("|").includes("Séminaire"), "l'événement de 3 jours revient le lendemain");
  assert.equal((await p.locator(".cal-col .ev strong").allInnerTexts()).includes("Salle de sport"), false);

  // ---- Mois : grille continue, barres, un jour ouvre le Jour
  // Ouvert par un lien (htmx remonte la page) comme par son adresse : le mois demandé est en haut, sous la ligne des jours.
  const enHaut = async (mois) => {
    // La page se place une fois montée : on attend sa place, 5 s au plus, puis on la mesure.
    await p.waitForFunction(() => {
      const t = document.querySelector("[data-mois-courant] .mois-t")?.getBoundingClientRect().top;
      const ligne = document.querySelector(".cal-strip")?.getBoundingClientRect().bottom;
      return scrollY > 0 && t >= ligne && t < ligne + 40;
    }, null, { timeout: 5000 }).catch(() => {});
    const [ligne, titre, texte] = await p.evaluate(() => {
      const t = document.querySelector("[data-mois-courant] .mois-t");
      return [document.querySelector(".cal-strip").getBoundingClientRect().bottom, t.getBoundingClientRect().top, t.textContent];
    });
    assert.ok(titre >= ligne && titre < ligne + 40, `le mois demandé s'ouvre en haut : ${titre} sous ${ligne}`);
    assert.equal(texte.toLowerCase(), new Intl.DateTimeFormat("fr", { month: "long", year: "numeric" }).format(new Date(`${mois}T12:00:00Z`)));
  };
  await p.goto(`${s.base}/calendar?view=month&date=2027-03-15`);
  await enHaut("2027-03-15");
  await p.goto(`${s.base}/calendar?view=day&date=${aujourdhui}`);
  await p.tap(".mnav-l a");
  await p.waitForURL(/view=month/);
  await enHaut(aujourdhui);
  assert.deepEqual(await p.locator(".cal-strip .cl").allInnerTexts(), ["L", "M", "M", "J", "V", "S", "D"]);
  assert.equal(await p.locator("[data-mois-courant] .mbars").evaluateAll((l) => Math.max(...l.map((e) => e.offsetHeight))), 6, "une seule barre fine par jour");
  assert.equal(await p.locator(".mois-m").count(), 8, "huit mois d'une même grille");
  assert.equal(await visible(p, ".mois-ordi"), false, "le Mois de l'ordinateur reste sur l'ordinateur");
  assert.match(await p.locator(".mnav-t h1").innerText(), /^\p{Lu}\p{L}+$/u);
  assert.match(await p.locator(".mnav-t span").innerText(), /^\d{4}$/);
  const moisCourant = await p.locator("[data-mois-courant] .mois-t").innerText();
  assert.ok(moisCourant.length > 6);
  assert.ok(await p.locator("[data-mois-courant]").evaluate((e) => e.getBoundingClientRect().top < innerHeight), "la page s'ouvre sur le mois du jour");
  const auj = p.locator(`.md[href$="date=${aujourdhui}"]`);
  assert.equal(await auj.locator(".mb").count(), 4, "au plus quatre barres par jour");
  assert.equal(await p.locator(`.md[href$="date=${jourParis(1)}"] .mb`).count(), 1, "l'événement de plusieurs jours a sa barre le lendemain");
  assert.equal(await auj.evaluate((e) => e.classList.contains("is-today")), true);
  assert.equal(await auj.locator(".mdn").evaluate((e) => getComputedStyle(e).backgroundColor !== "rgba(0, 0, 0, 0)"), true, "aujourd'hui dans une pastille pleine");
  assert.ok(await p.locator(".mb[data-space]").count() > 0, "barres dans la couleur de l'espace");
  await p.locator(`.md[href$="date=${jourParis(2)}"]`).scrollIntoViewIfNeeded();
  await p.tap(`.md[href$="date=${jourParis(2)}"]`);
  await p.waitForURL((u) => u.search.includes("view=day") && u.search.includes(`date=${jourParis(2)}`));
  assert.equal(await visible(p, ".cal-strip"), true, "toucher un jour ouvre le Jour");

  // ---- « Aujourd'hui », seulement quand on l'a quitté, et « + » ; ils ne se replient pas au défilement
  const retour = ".bar-cal a:has-text('Aujourd')";
  await p.tap(retour);
  await p.waitForURL(new RegExp(`date=${aujourdhui}`));
  await p.locator(retour).waitFor({ state: "hidden" });
  await p.goto(`${s.base}/calendar?view=month&date=${aujourdhui}`);
  await p.locator(retour).waitFor({ state: "hidden" });
  await p.evaluate(() => window.scrollTo(0, document.body.scrollHeight));
  await p.locator(retour).waitFor({ state: "visible" });
  await p.goto(`${s.base}/calendar?view=day&date=${aujourdhui}`);
  await p.evaluate(() => window.scrollTo(0, 400));
  await p.waitForTimeout(700);
  assert.ok(await visible(p, ".bar-cal .gbtn-big"), "le « + » reste là au défilement");
  assert.match(await p.locator(".bar-cal .gbtn-big").getAttribute("href"), /\/calendar\/events\/new/);
  const cibles = await p.locator(".bar-cal a, .mnav a, .cal-strip a").evaluateAll((l) => l.filter((e) => e.offsetParent).map((e) => Math.min(e.offsetWidth, e.offsetHeight)).filter((x) => x < 44));
  assert.deepEqual(cibles, [], "cibles de 44 px au moins");

  // ---- « À faire » : une tâche du jour, au-dessus des heures ; cochée en haut de la page, on y reste (pas de saut à l'heure qu'il est)
  await s.api("POST", "/tasks", { title: "Rendre le TP de réseau", space: "perso", due_date: aujourdhui });
  await p.goto(`${s.base}/calendar?view=day&date=${aujourdhui}`);
  await p.addStyleTag({ content: calme });
  const caseTache = p.getByRole("checkbox", { name: "Fait : Rendre le TP de réseau" });
  assert.ok((await caseTache.boundingBox()).y < (await p.locator(".cal-grid").boundingBox()).y, "la bande est au-dessus des heures");
  assert.ok(await p.locator(".cal-tache a").evaluate((e) => e.offsetHeight) >= 44, "tâche de 44 px au moins");
  assert.ok(await p.evaluate(() => document.documentElement.scrollWidth <= innerWidth), "rien ne déborde");
  await p.waitForTimeout(400);
  assert.equal(await p.evaluate(() => scrollY), 0, "une tâche reste à faire : le Jour s'ouvre en haut");
  await caseTache.click();
  await p.waitForSelector(".cal-tache.is-done");
  await p.waitForTimeout(400);
  assert.equal(await p.evaluate(() => scrollY), 0, "la page ne bouge pas");
  assert.equal(await caseTache.getAttribute("aria-checked"), "true");
  await tel.close();

  // ---- Bureau : la semaine, rien du téléphone
  const bureau = await contexte(1280);
  const b = await ouvrir(bureau, "/calendar");
  await b.waitForTimeout(600);
  assert.doesNotMatch(b.url(), /view=day/, "bureau : pas de redirection vers le Jour");
  assert.ok((await b.locator(".cal-dayhead").count()) >= 5, "bureau : la semaine");
  for (const sel of [".mnav", ".cal-strip", ".bar-cal", ".minibar"]) assert.equal(await visible(b, sel), false, `bureau : ${sel} caché`);
  assert.ok(await visible(b, ".cal-head"));
  assert.ok(await visible(b, ".segmented"));
  // Un cours : le nom en entier (trois lignes au plus), l'heure dessous, rien qui dépasse ; un cours court garde son nom.
  const jour = new Date().toLocaleDateString("sv", { timeZone: "Europe/Paris" });
  for (const [title, de, a] of [["Administration des systèmes et des réseaux", "08:00", "10:00"], ["Vie de classe", "11:00", "11:30"]]) await s.api("POST", "/events", { title, space: "perso", location: "Labo 3", date: jour, start: de, end: a });
  await b.goto(`${s.base}/e/perso/calendar`);
  const bloc = (nom) => b.locator(".cal-page .ev", { hasText: nom }).first().evaluate((e) => {
    const r = (q) => { const x = e.querySelector(q).getBoundingClientRect(); return [x.top, x.bottom, x.right].map(Math.round); };
    const n = e.querySelector("strong");
    return { bloc: [e.getBoundingClientRect().bottom, e.getBoundingClientRect().right].map(Math.round), nom: r("strong"), lignes: Math.round(n.getBoundingClientRect().height / 16), heure: r(".ev-h") };
  });
  const long = await bloc("Administration des systèmes"), court = await bloc("Vie de classe");
  assert.ok(long.lignes >= 2 && long.lignes <= 3 && long.heure[0] >= long.nom[1] - 1 && long.heure[1] <= long.bloc[0], `nom puis heure : ${JSON.stringify(long)}`);
  assert.ok(court.lignes === 1 && court.nom[2] <= court.bloc[1], `cours court : ${JSON.stringify(court)}`);
  await b.setViewportSize({ width: 900, height: 700 });
  await b.goto(`${s.base}/e/perso/calendar`);
  await b.waitForTimeout(600);
  assert.equal(await b.locator(".cal-scroll").evaluate((e) => e.scrollLeft), 0, "fenêtre étroite : la semaine s'ouvre sur le lundi");

  // ---- Bureau, Mois : des semaines entières dans l'écran, sans le Mois du téléphone ; « suivant » avance d'un mois
  await b.setViewportSize({ width: 1280, height: 720 });
  await Promise.all([b.waitForURL(/view=month/), b.click(".segmented a:has-text('Mois')")]);
  await b.addStyleTag({ content: calme });
  assert.deepEqual([await visible(b, ".mois-ordi"), await visible(b, ".mois")], [true, false], "bureau : son propre Mois");
  assert.equal((await b.locator(".mj").count()) % 7, 0, "des semaines entières");
  assert.ok(await visible(b, ".mj.is-today .mj-l"), "les événements d'aujourd'hui, par leur nom");
  await b.goto(`${s.base}/calendar?view=month&date=2026-10-15`);
  assert.ok(await b.evaluate(() => document.documentElement.scrollHeight <= innerHeight), "cinq semaines tiennent à 1280 × 720");
  await Promise.all([b.waitForURL(/date=2026-11-01/), b.click("[aria-label='Mois suivant']")]);

  // ---- Bureau, formulaires : deux colonnes, « Enregistrer » à l'écran
  const tache = await s.api("POST", "/tasks", { title: "Rendre le dossier", space: "perso" });
  for (const [adresse, gauche, droite] of [["/calendar/events/new", "location", "space_id"], [`/tasks/${tache.id}`, "repeat", "note"]]) {
    await b.goto(s.base + adresse);
    const haut = (nom) => b.locator(`.form-card form [name=${nom}]`).first().evaluate((e) => Math.round(e.getBoundingClientRect().top));
    assert.equal(await haut(gauche), await haut(droite), `${adresse} : ${gauche} et ${droite} côte à côte`);
    assert.ok(await b.locator(".form-card .btn-primary").first().evaluate((e) => e.getBoundingClientRect().bottom <= innerHeight), `${adresse} : Enregistrer visible`);
  }
  await bureau.close();

  assert.deepEqual(erreurs, [], "aucune erreur JavaScript");
  console.log("agenda-ios : OK");
} finally {
  await s.arreter();
}
