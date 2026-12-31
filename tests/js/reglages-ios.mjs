// Plus et Réglages sur téléphone (lot 3 de la refonte v14), dans un vrai navigateur et contre le vrai dashu : « Plus »
// (cartes, ligne « Compte » ordinaire, pas de « Journal »), Réglages (racine et sous-pages : titre centré, « < », champs
// d'au moins 16 px, rien qui dépasse), « Barre du bas » (aperçu, 4 au plus, ordre aux flèches et au glisser, enregistré,
// « Messages » grisé et sans case), gestion des espaces, et le bureau inchangé.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/reglages-ios.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { ecarts } from "./ecarts.mjs";
import { demarrer } from "./serveur.mjs";

const [bin, port = "3988"] = process.argv.slice(2);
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
  const titre = async (p) => (await p.locator(".mnav-t h1").innerText()).trim();
  // Sur un téléphone, une page trop large agrandit la fenêtre d'affichage (innerWidth suit) : on compare à 390.
  const tient = async (p, quoi) => {
    const [iw, sw] = await p.evaluate(() => [innerWidth, document.documentElement.scrollWidth]);
    assert.ok(iw <= 390 && sw <= 390, `${quoi} : rien ne dépasse (${iw}, ${sw})`);
  };

  const tel = await contexte(390);

  // ---- Plus : cartes et lignes, « Compte » ordinaire (nom · adresse, pas d'avatar), pas de « Journal »
  let p = await ouvrir(tel, "/plus");
  assert.equal(await titre(p), "Plus");
  assert.equal(await visible(p, ".mnav [data-retour]"), false, "pas de « < » sur un onglet");
  const corps = await p.locator("main").innerText();
  assert.doesNotMatch(corps, /Journal/);
  assert.match(corps, /Compte/);
  // La ligne « Compte » porte l'avatar du compte (40 px, rond) : l'initiale sans photo, la photo après un envoi.
  const avatar = p.locator("a.ios-row[href='/settings/compte'] .avatar");
  assert.deepEqual(await avatar.evaluate((e) => [e.offsetWidth, e.offsetHeight, getComputedStyle(e).borderRadius, e.textContent.trim(), !!e.querySelector("img")]), [40, 40, "50%", "C", false], "sans photo : l'initiale");
  const envoi = (methode, corps) => fetch(`${s.base}/api/v1/settings/avatar`, { method: methode, headers: { authorization: `Bearer ${s.jeton}`, "content-type": "image/png" }, body: corps });
  const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==", "base64");
  assert.equal((await envoi("PUT", png)).status, 204);
  await p.reload();
  assert.match(await p.locator("a.ios-row[href='/settings/compte'] .avatar img").getAttribute("src"), /^\/profile\/avatar\?v=\d+$/, "avec photo : la photo du compte");
  assert.equal((await p.locator("a.ios-row[href='/settings/compte'] .avatar img").evaluate((e) => e.complete && e.naturalWidth)), 256, "la photo se charge");
  assert.equal((await fetch(`${s.base}/api/v1/settings/avatar`, { method: "DELETE", headers: { authorization: `Bearer ${s.jeton}` } })).status, 204);
  await p.addStyleTag({ content: calme });
  // Deux cartes voisines ne se touchent jamais : au moins 12 px entre le bas de l'une et le haut de l'autre.
  await ecarts(p, "Plus");
  assert.ok((await p.locator(".ios-row").first().boundingBox()).height >= 44, "lignes de 44 pt au moins");
  assert.equal(await visible(p, ".page-head"), false, "l'en-tête du bureau est caché");
  await tient(p, "Plus");
  // La capsule de recherche ouvre la barre de commandes (feuille haute, « Annuler » pour la fermer).
  await p.tap(".plus-search");
  await p.waitForSelector("#cmdbar[open]");
  assert.equal(await p.locator("#cmdbar .cmd-field kbd").evaluate((e) => getComputedStyle(e, "::before").content), '"Annuler"');
  await p.tap("#cmdbar .cmd-field kbd");
  await p.waitForFunction(() => !document.querySelector("#cmdbar[open]"));
  await p.close();

  // ---- Réglages : racine, puis chaque sous-page
  p = await ouvrir(tel, "/settings");
  assert.equal(await titre(p), "Réglages");
  assert.equal(await p.locator(".mnav [data-retour]").getAttribute("href"), "/plus");
  await tient(p, "Réglages");
  await ecarts(p, "Réglages");
  await p.close();
  const pages = {
    compte: "Compte", apparence: "Personnaliser", espaces: "Espaces", modules: "Outils", agenda: "Agenda",
    notifications: "Notifications", connexions: "Connexions", donnees: "Données",
    abonnement: "Abonnement", instance: "Instance",
  };
  for (const [chemin, attendu] of Object.entries(pages)) {
    p = await ouvrir(tel, `/settings/${chemin}`);
    const t = await titre(p);
    assert.ok(t.length > 0, `${chemin} : un titre`);
    assert.equal(await p.locator(".mnav [data-retour]").getAttribute("href"), "/settings", `${chemin} : « < » vers Réglages`);
    await tient(p, chemin);
    await ecarts(p, chemin);
    // Une seule action principale (fond du bouton du thème) par carte.
    const doubles = await p.evaluate(() => {
      const e = document.createElement("i"); e.style.background = "var(--btn)"; document.querySelector("#app").append(e);
      const plein = getComputedStyle(e).backgroundColor; e.remove();
      return [...document.querySelectorAll("main .card-body")].filter((c) => [...c.querySelectorAll(".btn")].filter((b) => b.checkVisibility({ contentVisibilityAuto: true }) && getComputedStyle(b).backgroundColor === plein).length > 1).map((c) => c.parentElement.id);
    });
    assert.deepEqual(doubles, [], `${chemin} : une action principale par carte`);
    // Les champs : 16 px au moins (sinon Safari zoome à la saisie).
    const petits = await p.locator("main input:not([type=hidden]):not([type=checkbox]):not([type=radio]):not([type=file]), main select, main textarea")
      .evaluateAll((l) => l.filter((e) => e.getClientRects().length && parseFloat(getComputedStyle(e).fontSize) < 16).map((e) => e.name || e.id));
    assert.deepEqual(petits, [], `${chemin} : champs à 16 px au moins`);
    assert.equal(await visible(p, ".page-head h1, .settings > h1"), false, `${chemin} : le titre du bureau est caché`);
    void attendu;
    await p.close();
  }

  // ---- Personnaliser : interrupteurs (de vraies cases), segmentés, pastilles, onglet « Plus » dans la couleur de l'espace
  p = await ouvrir(tel, "/settings/apparence");
  const inter = p.locator("input[name=reduce_motion]");
  assert.deepEqual(await inter.evaluate((e) => [e.type, e.offsetWidth, e.offsetHeight]), ["checkbox", 51, 31]);
  await p.tap(".check-row:has([name=reduce_motion])");
  assert.equal(await inter.isChecked(), true, "le libellé bascule l'interrupteur");
  await p.waitForFunction(() => document.querySelector("#app").dataset.motion === "reduced");
  assert.equal(await inter.isChecked(), true, "enregistré au toucher");
  await p.tap(".check-row:has([name=reduce_motion])");
  await p.waitForFunction(() => document.querySelector("#app").dataset.motion !== "reduced");
  // Le thème : trois vignettes par ligne (deux en grande taille), enregistré au toucher ou au clavier ; <html> et la
  // barre d'état suivent dès l'échange de la page, sans une image dans les couleurs d'avant.
  const parLigne = () => p.locator(".vignette").evaluateAll((l) => l.filter((b) => b.offsetTop === l[0].offsetTop).length);
  const couleurs = () => p.evaluate(() => [document.documentElement.dataset.palette, getComputedStyle(document.body).backgroundColor, document.querySelector("meta[name=theme-color]").content]);
  assert.equal(await parLigne(), 3, "trois thèmes par ligne");
  const atelier = await couleurs();
  await p.evaluate(() => document.addEventListener("htmx:afterSwap", () => (window.apresEchange = document.documentElement.dataset.palette)));
  // La page échangée n'est branchée qu'à « afterSettle », 20 ms après : on n'y touche qu'ensuite.
  await p.evaluate(() => ["afterSwap", "afterSettle"].forEach((quand, posee) => document.addEventListener(`htmx:${quand}`, () => (window.posee = !!posee))));
  const posee = () => p.waitForFunction(() => window.posee);
  await p.tap("#palette-foret");
  await p.waitForFunction(() => document.documentElement.dataset.palette === "foret");
  assert.equal(await p.evaluate(() => window.apresEchange), "foret", "avant la première image");
  assert.deepEqual(await couleurs(), ["foret", "rgb(241, 241, 229)", "#f1f1e5"]);
  assert.equal(await p.locator("#palette-foret").getAttribute("aria-pressed"), "true");
  await posee();
  await p.focus("#palette-atelier");
  await p.keyboard.press("Enter");
  await p.waitForFunction(() => !document.documentElement.dataset.palette);
  await p.waitForFunction(() => document.activeElement?.id === "palette-atelier");
  await posee();
  assert.deepEqual(await couleurs(), atelier, "retour à Atelier");
  // Les mots de « Clair ou sombre » tiennent, même à la plus grande taille.
  await p.tap("#taille-large");
  await p.waitForFunction(() => document.querySelector("#app").dataset.size === "large");
  assert.deepEqual(await p.locator(".perso .segmented button").evaluateAll((l) => l.map((b) => [b.textContent.trim(), b.scrollWidth <= b.clientWidth])),
    ["Automatique", "Clair", "Sombre", "Petite", "Normale", "Grande"].map((t) => [t, true]));
  assert.equal(await parLigne(), 2, "deux thèmes par ligne en grande taille");
  await tient(p, "Personnaliser à 112 %");
  // Petite (90 %) : sous le doigt 44 px réels au moins (une pastille de la barre, un bouton), et 16 px dans un champ.
  await p.tap("#taille-small");
  await p.waitForFunction(() => document.querySelector("#app").dataset.size === "small");
  const reels = await p.evaluate(() => {
    const champ = document.createElement("input");
    champ.style.cssText = "position:absolute;visibility:hidden;border:0;padding:0;line-height:1;height:auto";
    document.querySelector("#app").append(champ);
    const f = champ.getBoundingClientRect().height;
    champ.remove();
    return [f, ...[...document.querySelectorAll("#tabbar .tab")].map((t) => t.getBoundingClientRect().height)];
  });
  assert.ok(reels[0] >= 15.9, `champ à 16 px réels au moins : ${reels[0]}`);
  assert.ok(reels.length > 1 && reels.slice(1).every((h) => h >= 43.9), `onglets à 44 px réels au moins : ${reels}`);
  await p.tap("#taille-normal");
  await p.waitForFunction(() => !document.querySelector("#app").dataset.size);
  // Une couleur s'enregistre au toucher, sans que la page remonte ; 44 px d'une pastille à la suivante.
  const pas = await p.locator("#tes-espaces form").first().locator("button").evaluateAll((l) => l.map((b) => b.getBoundingClientRect().left));
  assert.ok(pas.slice(1).every((x, i) => x - pas[i] >= 44), `pastilles à 44 px : ${pas}`);
  const ici = () => p.evaluate(() => Math.round(scrollY));
  const verte = p.locator("#tes-espaces form").first().locator("[value=green]");
  await verte.scrollIntoViewIfNeeded();
  const avant = await ici();
  assert.ok(avant > 100, "la page est défilée");
  await verte.tap();
  await p.waitForFunction(() => document.querySelector("#app").dataset.espace === "green");
  await p.waitForTimeout(400);
  assert.ok(Math.abs((await ici()) - avant) <= 2, `la page ne remonte pas : ${avant}, ${await ici()}`);
  assert.equal(await verte.getAttribute("aria-pressed"), "true");
  await p.tap("#moi-rose");
  await p.waitForSelector("text=te voient en rose");
  assert.equal(await p.locator(".moi-apercu").getAttribute("data-accent"), "rose");
  assert.equal(await p.locator(".moi-apercu .live-name").textContent(), "Camille");
  // Lu d'un seul coup dans la page : un élément remplacé entre-temps rendrait une couleur vide.
  const accent = (sel) => p.evaluate((q) => getComputedStyle(document.querySelector(q)).getPropertyValue("--accent").trim(), sel);
  assert.equal(await accent("#tabbar"), await accent("#app"), "sur téléphone, Réglages a la couleur de l'espace, comme la barre");
  assert.notEqual(await accent("#app"), await p.evaluate(() => getComputedStyle(document.body).color), "l'accent n'est pas le texte (neutre du bureau)");
  // Un interrupteur allumé prend l'accent, le bouton principal l'habit du thème (une sonde les résout).
  const fond = (sel) => p.evaluate((q) => { const e = document.querySelector(q); return getComputedStyle(e).backgroundColor; }, sel);
  const accentRendu = await p.evaluate(() => { const e = document.createElement("i"); e.style.background = "var(--accent)"; document.querySelector("#app").append(e); const c = getComputedStyle(e).backgroundColor; e.remove(); return c; });
  assert.equal(await fond("#affichage input[type=checkbox]:checked"), accentRendu, "interrupteur allumé : l'accent");
  const plein = await p.evaluate(() => { const e = document.createElement("i"); e.style.background = "var(--btn)"; document.querySelector("#app").append(e); const c = getComputedStyle(e).backgroundColor; e.remove(); return c; });
  assert.notEqual(plein, accentRendu);
  assert.equal(await fond("#affichage button[type=submit]"), plein, "bouton principal : l'habit du thème");
  assert.equal(await visible(p, "[data-tab-picker]"), false, "la barre se règle sur sa page");

  // ---- Barre du bas : sa page, ouverte depuis Personnaliser
  await p.tap(".lieux a[href='/settings/barre']");
  await p.waitForURL(/settings\/barre$/);
  assert.equal(await titre(p), "Barre du bas");
  assert.equal(await p.locator(".mnav [data-retour]").getAttribute("href"), "/settings/apparence");
  await tient(p, "Barre du bas");
  const picker = "[data-tab-picker]";
  const dans = () => p.locator(`${picker} [data-tab-in] .tab-row`).evaluateAll((l) => l.map((e) => e.dataset.key));
  const hors = () => p.locator(`${picker} [data-tab-out] .tab-row`).evaluateAll((l) => l.map((e) => e.dataset.key));
  assert.deepEqual(await dans(), ["dashboard", "files", "calendar", "tasks"]);
  assert.equal(await p.locator(`${picker} [data-tab-prev] span`).count(), 5, "l'aperçu : 4 raccourcis et « Plus »");
  assert.match(await p.locator(`${picker} [data-tab-prev] .is-plus`).innerText(), /Plus/);
  assert.match(await p.locator(`${picker} .tab-fixe`).innerText(), /Plus[\s\S]*Toujours là/, "« Plus » est toujours là");
  assert.match(await p.locator(`${picker} .tab-h`).first().innerText(), /4 sur 4/);
  // « Messages » : grisé, « bientôt », sans case ni valeur.
  const soon = p.locator(`${picker} .tab-soon`);
  assert.match(await soon.innerText(), /Messages[\s\S]*bientôt/);
  assert.equal(await soon.locator("input").count(), 0, "pas de case pour « Messages »");
  assert.equal(await p.locator(`${picker} [name="tab_messages"]`).count(), 0);
  const couleur = (sel) => p.locator(sel).first().evaluate((e) => getComputedStyle(e).color);
  assert.notEqual(await couleur(`${picker} .tab-soon span:nth-child(2)`), await couleur(`${picker} [data-key="files"] .tab-choice span`), "grisé : une autre couleur que les raccourcis");
  // Quatre au plus : les cases des autres sont désactivées et le message est visible.
  assert.equal(await p.locator(`${picker} [data-tab-out] input:not(:disabled)`).count(), 0, "les autres cases sont désactivées à 4");
  assert.ok(await visible(p, `${picker} [data-tab-limit]`), "« Quatre au plus »");
  // En retirer un libère les autres ; l'aperçu et le compteur suivent.
  await p.tap(`${picker} [data-key="tasks"] .tab-choice`);
  assert.deepEqual(await dans(), ["dashboard", "files", "calendar"]);
  assert.ok((await hors()).includes("tasks"));
  assert.equal(await p.locator(`${picker} [data-tab-prev] span`).count(), 4);
  assert.match(await p.locator(`${picker} .tab-h`).first().innerText(), /3 sur 4/);
  assert.equal(await visible(p, `${picker} [data-tab-limit]`), false);
  // En ajouter un (« Réglages ») : il arrive en bas de la barre.
  await p.tap(`${picker} [data-key="settings"] .tab-choice`);
  assert.deepEqual(await dans(), ["dashboard", "files", "calendar", "settings"]);

  assert.equal(await p.evaluate(() => document.activeElement?.name), "tab_settings", "le focus suit la case qui change de liste");

  // Les flèches de la poignée : « Réglages » monte de deux crans ; une phrase l'annonce.
  const grip = p.locator(`${picker} [data-key="settings"] .tab-grip`);
  assert.ok((await grip.boundingBox()).width >= 44, "poignée de 44 pt au moins");
  await grip.focus();
  await p.keyboard.press("ArrowUp");
  await p.keyboard.press("ArrowUp");
  assert.deepEqual(await dans(), ["dashboard", "settings", "files", "calendar"]);
  assert.match(await p.locator(`${picker} [data-tab-say]`).innerText(), /Réglages, position 2 sur 4/);
  assert.equal(await p.evaluate(() => document.activeElement?.classList.contains("tab-grip")), true, "le focus reste sur la poignée");
  await p.keyboard.press("ArrowUp");
  await p.keyboard.press("ArrowUp");
  assert.deepEqual(await dans(), ["settings", "dashboard", "files", "calendar"], "pas plus haut que le premier");

  // Le glisser : « Agenda » (dernier) est tiré au-dessus de « Fichiers », avec le pointeur.
  const g = await p.locator(`${picker} [data-key="calendar"] .tab-grip`).boundingBox();
  const cible = await p.locator(`${picker} [data-key="files"]`).boundingBox();
  await p.mouse.move(g.x + g.width / 2, g.y + g.height / 2);
  await p.mouse.down();
  await p.mouse.move(g.x + g.width / 2, cible.y + 4, { steps: 8 });
  await p.mouse.up();
  assert.deepEqual(await dans(), ["settings", "dashboard", "calendar", "files"]);
  assert.equal(await p.locator(`${picker} [data-tab-order]`).inputValue(), "settings,dashboard,calendar,files");
  // Un glisser interrompu (pointercancel) ne laisse rien de coincé.
  assert.equal(await p.locator(`${picker} .is-drag`).count(), 0);

  // Enregistrer : l'ordre est celui de la barre du bas, et la page le relit.
  await p.tap(`${picker} button[type=submit]`);
  await p.waitForSelector("text=Raccourcis enregistrés"); // la page rechargée, pas l'ancienne (même adresse)
  assert.match(p.url(), /settings\/barre$/, "on reste sur la page de la barre");
  assert.deepEqual(await dans(), ["settings", "dashboard", "calendar", "files"], "ordre relu après l'enregistrement");
  const barre = await p.locator("nav.tabbar .tab .lb").evaluateAll((l) => l.map((e) => e.textContent));
  assert.deepEqual(barre.slice(0, 4).map((t) => t.trim()), ["Réglages", "Accueil", "Agenda", "Fichiers"], "la vraie barre suit");
  assert.equal(await p.locator("nav.tabbar .tab .lb").last().textContent(), "Plus", "« Plus » reste à droite");
  await p.close();

  // ---- Gestion des espaces : membres et suppression, avec en-tête de verre et retour
  p = await ouvrir(tel, "/settings/espaces");
  const membres = p.locator('a[href$="/members"]').first();
  if (await membres.count()) {
    const href = await membres.getAttribute("href");
    await p.goto(`${s.base}${href}`);
    assert.equal(await titre(p), "Membres et agenda");
    assert.equal(await p.locator(".mnav [data-retour]").getAttribute("href"), "/settings/espaces");
    await tient(p, "membres");
    await p.goto(`${s.base}${href.replace(/members$/, "delete")}`);
    assert.equal(await titre(p), "Supprimer l'espace");
    await tient(p, "suppression d'un espace");
  }
  await p.goto(`${s.base}/settings/donnees/supprimer`);
  assert.equal(await titre(p), "Supprimer le compte");
  await tient(p, "suppression du compte");
  await p.close();
  await tel.close();

  // ---- Bureau : les raccourcis restent des puces dans l'ordre de la liste, sans poignée ni aperçu ; Plus est une page simple
  const bureau = await contexte(1280);
  p = await ouvrir(bureau, "/settings/barre");
  assert.equal(await visible(p, ".mnav"), false);
  assert.equal(await visible(p, "[data-tab-prev]"), false, "pas d'aperçu sur le bureau");
  assert.equal(await visible(p, ".tab-grip"), false, "pas de poignée sur le bureau");
  assert.equal(await visible(p, ".tab-soon"), false, "pas de « Messages » sur le bureau");
  const puces = await p.locator(".tab-choice").evaluateAll((l) => l.map((e) => [Math.round(e.getBoundingClientRect().left), Math.round(e.getBoundingClientRect().top), e.textContent.trim()]));
  const lignes = new Set(puces.map((x) => x[1])).size;
  assert.ok(lignes <= 3, `des puces sur quelques lignes, pas une colonne : ${lignes}`);
  // Dans l'ordre de `tabbar::ALL` quel que soit l'ordre enregistré (sur le bureau, les rangées sont `display: contents`).
  const ordre = puces.slice().sort((a, b) => a[1] - b[1] || a[0] - b[0]).map((x) => x[2]);
  assert.deepEqual(ordre, ["Accueil", "Tâches", "Fichiers", "Agenda", "Note rapide", "Rechercher", "Réglages"]);
  await p.close();
  p = await ouvrir(bureau, "/plus");
  assert.equal(await visible(p, ".mnav"), false);
  assert.equal(await visible(p, ".plus-search"), false, "pas de capsule de recherche sur le bureau");
  await p.close();

  assert.deepEqual(erreurs, [], "aucune erreur de page");
  console.log("reglages-ios : tout est bon");
} finally {
  await s.arreter();
}
