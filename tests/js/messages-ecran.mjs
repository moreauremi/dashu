// L'écran de Messages dans un vrai navigateur et contre le vrai dashu : deux élèves d'une même école.
// La page ne grandit pas avec une longue conversation ; supprimer demande un second toucher ; le brouillon survit
// à un changement de conversation ; le champ qui grandit ne cache pas le message auquel on répond ; etc.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/messages-ecran.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { extname } from "node:path";
import { demarrer } from "./serveur.mjs";
import { sql } from "./graines.mjs";

const [bin, port = "3995"] = process.argv.slice(2);
const MDP = "mot-de-passe-de-test-12";
const [ALINE, BRUNO, CARLA] = ["aline@ecole.test", "bruno@ecole.test", "carla@ecole.test"];
const attendre = (ms) => new Promise((r) => setTimeout(r, ms));

const s = await demarrer({
  bin,
  port: Number(port),
  staticDir: new URL("../../static", import.meta.url).pathname,
  env: { MESSAGERIE_ACTIVE: "1", SIGNALEMENT_ACTIF: "1", ALLOWED_EMAILS: `camille@demo.invalid,${ALINE},${BRUNO},${CARLA}` },
  preparer: ({ cli, dir, env }) => {
    cli(["allowed-emails", "from-env"]);
    delete env.ALLOWED_EMAILS;
    cli(["organisation", "creer", "École d'essai", "ecole.test", "direction@ecole.test"]);
    cli(["organisation", "annuaire", "1", "on"]);
    cli(["organisation", "messagerie", "1", "on"]);
    for (const email of [ALINE, BRUNO, CARLA]) cli(["set-password", email], `${MDP}\n`);
    for (const [email, prenom] of [[ALINE, "Aline"], [BRUNO, "Bruno"], [CARLA, "Carla"]])
      sql(dir, `UPDATE users SET organisation_id = 1, first_name = '${prenom}', last_name = 'Kouassi-Delacroix', username = '${prenom.toLowerCase()}.essai', launch_screen = 0, visite_vue_le = 1, messages_accord_le = 1766500000, messages_accord_version = '2026-12-23' WHERE email = '${email}';`);
  },
});

const erreurs = [];
async function entrer(email, options) {
  const ctx = await s.nav.newContext({ locale: "fr-FR", ...options });
  const p = await ctx.newPage();
  p.on("pageerror", (e) => {
    erreurs.push(`${email} ${e}`);
    console.error(`erreur de la page (${email}) : ${e}`);
  });
  await p.goto(`${s.base}/login`);
  await p.fill("input[name=email]", email);
  await p.fill("input[name=password]", MDP);
  await Promise.all([p.waitForNavigation(), p.click("button[type=submit]")]);
  await p.goto(`${s.base}/messages`);
  // L'accord se donne une fois par compte.
  if (await p.locator('form[action="/messages/accord"]').count()) {
    await p.click('form[action="/messages/accord"] button');
    await p.locator('form[action="/messages/accord"]').waitFor({ state: "detached", timeout: 10000 });
  }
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

/** Avec CAPTURES=<dossier> : une image de l'état, en clair et en sombre (pour la relecture à l'œil, pas pour l'essai). */
const vue = async (p, nom) => {
  if (!process.env.CAPTURES) return;
  const largeur = p.viewportSize().width;
  for (const theme of ["light", "dark"]) {
    await p.emulateMedia({ colorScheme: theme });
    await p.waitForTimeout(700);
    await p.screenshot({ path: `${process.env.CAPTURES}/${nom}-${largeur}-${theme}.jpg`, type: "jpeg", quality: 60 });
  }
  await p.emulateMedia({ colorScheme: "light" });
};

/** `n` messages à tour de rôle d'Aline et de Bruno, les plus récents d'abord dans le temps. */
function semer(conversation, n) {
  const qui = (email) => `(SELECT id FROM users WHERE email = '${email}')`;
  sql(
    s.dir,
    `WITH RECURSIVE k(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM k WHERE i < ${n})
     INSERT INTO messages (conversation_id, auteur_id, corps, cle, created_at)
     SELECT ${conversation}, CASE i % 2 WHEN 0 THEN ${qui(ALINE)} ELSE ${qui(BRUNO)} END, 'Message numéro ' || i,
            'graine-' || ${conversation} || '-' || i || '-' || abs(random()), strftime('%s', 'now') - 600 + i FROM k;
     UPDATE conversations SET dernier_at = strftime('%s', 'now') WHERE id = ${conversation};`,
  );
}

try {
  const ordi = await entrer(ALINE, { viewport: { width: 1440, height: 900 } });
  const bruno = await entrer(BRUNO, { viewport: { width: 1280, height: 800 } });
  const [autre] = await api(ordi, "GET", "/people");
  const { id } = await api(ordi, "POST", "/conversations", { user: autre.id });
  let n = 0;
  const ecrire = (p, text, c = id) => api(p, "POST", `/conversations/${c}/messages`, { text, key: `essai-ecran-${n++}`, reply_to: null });

  // Défauts 13 et 17 : sans conversation, la première action est sous la phrase et la droite ne dit rien ; l'exemple du groupe est « Repas du 31 ».
  const carla0 = await entrer(CARLA, { viewport: { width: 1440, height: 900 } });
  await carla0.goto(`${s.base}/messages`);
  await carla0.locator("[data-aucune]").waitFor({ state: "visible" });
  assert.ok(await carla0.locator("[data-aucune] [data-nouveau]").isVisible(), "bouton « Nouvelle conversation » sous la phrase");
  assert.ok(!(await carla0.locator(".msg-choisir").isVisible()), "« Choisis une conversation » caché");
  await carla0.locator("[data-aucune] [data-nouveau]").click();
  assert.equal(await carla0.locator("[data-choisir] input[name=titre]").getAttribute("placeholder"), "Repas du 31");
  await carla0.context().close();

  // Défaut 1 : le texte caché des lecteurs d'écran sort du fil quand .msg-defile n'a pas de position, et la page
  // entière grandit avec les messages. Sa hauteur doit rester celle d'une conversation courte.
  const hauteur = () => ordi.evaluate(() => document.documentElement.scrollHeight);
  await ecrire(bruno, "Un seul message");
  await ordi.goto(`${s.base}/messages/${id}`);
  await ordi.locator("ol[data-messages] > li.msg-m").first().waitFor({ state: "attached" });
  const courte = await hauteur();
  // Directement dans la base : la limite d'envois du serveur arrêterait une rafale de 60.
  semer(id, 60);
  await ordi.goto(`${s.base}/messages/${id}`);
  await ordi.locator("ol[data-messages] > li.msg-m").nth(45).waitFor({ state: "attached" });
  const longue = await hauteur();
  assert.ok(longue <= courte + 1, `la page passe de ${courte} à ${longue} px avec 60 messages`);
  // Le texte caché est positionné dans le fil, par rapport à lui ou à un bloc qu'il contient (le fil peut défiler : il n'est pas « en bas » pour autant).
  const dehors = await ordi.evaluate(() => {
    const f = document.querySelector(".msg-defile");
    return [...f.querySelectorAll(".sr-only")].filter((e) => !f.contains(e.offsetParent)).length;
  });
  assert.equal(dehors, 0, "du texte caché sort du fil");

  // Défaut 2 : « Supprimer pour tout le monde » demande un second toucher ; le premier ne touche à rien.
  const actions = ordi.locator("dialog[data-actions]");
  const ouvrirActions = async (quoi) => {
    await ordi.locator(`.msg-plus[aria-label^="Actions sur ${quoi}"]`).last().click({ force: true });
    await actions.waitFor({ state: "visible" });
  };
  await ouvrirActions("ton message");
  const supprimer = actions.getByRole("button", { name: /Supprimer pour tout le monde/ });
  await supprimer.click();
  assert.match(await actions.innerText(), /Toucher encore pour supprimer/);
  assert.ok(await actions.isVisible(), "la feuille reste ouverte après le premier toucher");
  let derniers = (await api(ordi, "GET", `/conversations/${id}`)).messages;
  assert.equal(derniers.at(-1).deleted, false, "rien n'est supprimé au premier toucher");
  await actions.getByRole("button", { name: /Toucher encore pour supprimer/ }).click();
  await actions.waitFor({ state: "hidden" });
  await ordi.getByText("Message supprimé").last().waitFor();
  derniers = (await api(ordi, "GET", `/conversations/${id}`)).messages;
  assert.equal(derniers.at(-1).deleted, true, "supprimé au second toucher");

  // Défaut 3 : le brouillon suit la conversation, dans l'onglet, et ne se perd ni en changeant d'écran ni en modifiant un message.
  const champ = ordi.locator(".msg-saisie textarea");
  const cle = () => ordi.evaluate(() => Object.keys(sessionStorage).filter((k) => k.startsWith("survol-brouillon")));
  await champ.fill("Un brouillon à garder");
  await ordi.goto(`${s.base}/messages`);
  await ordi.click(`.msg-liste a[href="/messages/${id}"]`);
  await champ.waitFor();
  assert.equal(await champ.inputValue(), "Un brouillon à garder", "brouillon rendu après avoir quitté la conversation");
  await ordi.goto(`${s.base}/messages/${id}`);
  assert.equal(await champ.inputValue(), "Un brouillon à garder", "brouillon rendu après rechargement");
  await ouvrirActions("ton message");
  await actions.getByRole("button", { name: "Modifier", exact: true }).click();
  assert.match(await champ.inputValue(), /^Message numéro \d+$/, "le message à modifier remplace le brouillon dans le champ");
  await ordi.click("[data-cite-fermer]");
  assert.equal(await champ.inputValue(), "Un brouillon à garder", "brouillon rendu après avoir renoncé à modifier");
  await ouvrirActions("ton message");
  await actions.getByRole("button", { name: "Modifier", exact: true }).click();
  await champ.fill("Message corrigé");
  await champ.press("Enter");
  await ordi.getByText("Message corrigé").waitFor();
  assert.equal(await champ.inputValue(), "Un brouillon à garder", "brouillon rendu après une modification");
  await champ.press("Enter");
  await ordi.getByText("Un brouillon à garder").waitFor();
  assert.equal(await champ.inputValue(), "", "champ vidé à l'envoi");
  assert.deepEqual(await cle(), [], "brouillon effacé à l'envoi");
  await ordi.goto(`${s.base}/messages/${id}`);
  assert.equal(await champ.inputValue(), "", "pas de brouillon après l'envoi");

  // Défaut 4 : le champ qui grandit (ou la citation qui s'ouvre) ne cache pas le dernier message.
  await ordi.goto(`${s.base}/messages/${id}`);
  await champ.waitFor();
  const coupe = () => ordi.evaluate(() => {
    const f = document.querySelector(".msg-defile");
    return Math.round(f.scrollHeight - f.scrollTop - f.clientHeight);
  });
  assert.ok((await coupe()) <= 1, "le fil s'ouvre en bas");
  await ouvrirActions("le message de");
  await actions.getByRole("button", { name: "Répondre", exact: true }).click();
  await champ.fill("une\ndeux\ntrois\nquatre\ncinq");
  await ordi.waitForTimeout(300);
  assert.ok((await coupe()) <= 1, `${await coupe()} px du dernier message cachés par le champ`);
  await ordi.click("[data-cite-fermer]");
  await champ.fill("");

  // Défaut 10 : mes bulles gardent la couleur de Perso, quel que soit l'espace ouvert.
  const fond = (accent) => ordi.evaluate((a) => {
    document.getElementById("app").dataset.accent = a;
    return getComputedStyle(document.querySelector(".mien .msg-bulle")).backgroundColor;
  }, accent);
  const perso = await fond("orange");
  assert.notEqual(perso, "rgba(0, 0, 0, 0)", "la bulle a un fond");
  for (const accent of ["violet", "blue", "teal", "neutral"]) assert.equal(await fond(accent), perso, `bulle ${accent}`);

  // Défaut 11 : les réactions ont un fond et un texte de Survol, lisibles (4,5 pour 1) en clair comme en sombre.
  const { messages: tous } = await api(ordi, "GET", `/conversations/${id}`);
  await api(bruno, "PUT", `/messages/${tous.find((m) => m.text === "Message numéro 59").id}/reaction`, { emoji: "👍" });
  await ordi.goto(`${s.base}/messages/${id}`);
  await ordi.locator(".msg-reactions .chip").first().waitFor();
  const contraste = () => ordi.evaluate(() => {
    const lire = (c) => {
      const el = document.createElement("canvas").getContext("2d");
      el.fillStyle = c;
      el.fillRect(0, 0, 1, 1);
      return [...el.getImageData(0, 0, 1, 1).data.slice(0, 3)];
    };
    const lum = ([r, g, b]) => [r, g, b].map((v) => ((v /= 255) <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((a, v, i) => a + v * [0.2126, 0.7152, 0.0722][i], 0);
    const chip = getComputedStyle(document.querySelector(".msg-reactions .chip"));
    const [a, b] = [lum(lire(chip.color)), lum(lire(chip.backgroundColor))];
    return { bg: chip.backgroundColor, ratio: (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05) };
  });
  for (const scheme of ["light", "dark"]) {
    await ordi.emulateMedia({ colorScheme: scheme });
    await ordi.waitForTimeout(600); // la puce change de couleur en fondu
    const { bg, ratio } = await contraste();
    assert.notEqual(bg, "rgba(0, 0, 0, 0)", `réaction sans fond, ${scheme}`);
    assert.ok(ratio >= 4.5, `réaction à ${ratio.toFixed(2)} pour 1, thème ${scheme}`);
  }
  await ordi.emulateMedia({ colorScheme: "light" });

  // Défaut 9 : avec une souris, le curseur est dans le champ à l'ouverture ; au doigt, rien ne s'ouvre tout seul.
  await ordi.goto(`${s.base}/messages/${id}`);
  await champ.waitFor();
  assert.ok(await champ.evaluate((e) => e === document.activeElement), "souris : champ actif à l'ouverture");
  const tel = await entrer(ALINE, { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
  await tel.goto(`${s.base}/messages/${id}`);
  await tel.locator(".msg-saisie textarea").waitFor();
  assert.ok(!(await tel.locator(".msg-saisie textarea").evaluate((e) => e === document.activeElement)), "doigt : champ pas actif");
  await tel.context().close();

  // Défauts 15 et 16 : dans un groupe, la liste dit « Bruno : … » (le prénom seul) ; une conversation silencieuse a une pastille grise.
  const [bruno2, carla] = [(await api(ordi, "GET", "/people")).find((p) => p.name.startsWith("Bruno")), (await api(ordi, "GET", "/people")).find((p) => p.name.startsWith("Carla"))];
  const groupe = await api(ordi, "POST", "/groups", { title: "Repas du 31", users: [bruno2.id, carla.id] });
  await api(bruno, "POST", `/conversations/${groupe.id}/answer`, { accept: true });
  await api(ordi, "POST", `/conversations/${groupe.id}/mute`, { muted: true });
  await ecrire(bruno, "Je prends le dessert", groupe.id);
  await ecrire(bruno, "Et une pastille non silencieuse"); // dans la conversation à deux
  await ordi.goto(`${s.base}/messages`);
  const ligneGroupe = ordi.locator(`.msg-liste a[href="/messages/${groupe.id}"]`);
  await ligneGroupe.waitFor();
  assert.match(await ligneGroupe.locator(".ios-s").innerText(), /^Silencieux · Bruno : Je prends le dessert$/, "le prénom seul, sans le nom");
  const couleurs = await ordi.evaluate(([g, d]) => {
    const c = (href) => getComputedStyle(document.querySelector(`.msg-liste a[href="${href}"] .nav-n`)).backgroundColor;
    return [c(`/messages/${g}`), c(`/messages/${d}`)];
  }, [groupe.id, id]);
  assert.ok(couleurs[0] !== couleurs[1], `la pastille silencieuse a la couleur des autres : ${couleurs}`);

  // Défaut 14 : deux invitations tiennent sur une ligne repliée ; la première conversation reste à l'écran.
  for (const titre of ["Groupe 3", "Atelier du jeudi"]) await api(ordi, "POST", "/groups", { title: titre, users: [bruno2.id, carla.id] });
  await bruno.goto(`${s.base}/messages`);
  const resume = bruno.locator("details.msg-attend > summary");
  await resume.waitFor();
  assert.equal(await resume.innerText(), "Invitations, 2");
  assert.ok(!(await bruno.getByRole("button", { name: "Accepter" }).first().isVisible()), "les invitations sont repliées");
  const premiere = bruno.locator(`.msg-liste a[href="/messages/${id}"]`);
  const { y: hautPremiere } = await premiere.boundingBox();
  assert.ok(hautPremiere < 340, `la première conversation est près du haut : ${hautPremiere}`);
  await resume.click();
  await bruno.getByRole("button", { name: "Accepter" }).first().waitFor({ state: "visible" });
  await bruno.getByRole("button", { name: "Accepter" }).first().click();
  await bruno.locator("details.msg-attend").waitFor({ state: "detached" }); // une seule invitation : plus de pli

  // Étape B, 2 : on arrive au trait « Nouveaux messages », avant le premier message pas lu ; le fil n'est pas ramené en bas quand le champ grandit.
  const moiId = `(SELECT id FROM users WHERE email = '${ALINE}')`;
  const luApres = (decalage) =>
    sql(s.dir, `UPDATE conversation_membres SET lu_id = (SELECT id FROM messages WHERE conversation_id = ${id} ORDER BY id DESC LIMIT 1 OFFSET ${decalage}) WHERE conversation_id = ${id} AND user_id = ${moiId};`);
  const etat = () => ordi.evaluate(() => {
    const f = document.querySelector(".msg-defile").getBoundingClientRect();
    const n = document.getElementById("nouveaux")?.getBoundingClientRect();
    const suivant = n && document.getElementById("nouveaux").nextElementSibling.innerText;
    return { trait: Boolean(n), visible: Boolean(n) && n.top >= f.top - 1 && n.bottom <= f.bottom, suivant, nombre: document.querySelectorAll(".msg-nouveau").length, haut: document.querySelector(".msg-defile").scrollTop };
  });
  luApres(7);
  await ordi.goto(`${s.base}/messages/${id}`);
  await champ.waitFor();
  let e = await etat();
  assert.equal(e.nombre, 1, "un seul trait");
  assert.ok(e.visible, "le trait est à l'écran à l'ouverture");
  assert.match(e.suivant, /Message numéro|Un seul|pastille|corrigé|brouillon/, "le trait est avant un message");
  // Des non lus à peine plus hauts que l'écran : le fil n'est pas poussé tout en bas, le trait se voit.
  for (const moins of [30, 50, 70]) {
    await ordi.waitForTimeout(300); // l'ouverture d'avant a tout marqué comme lu
    luApres(7);
    await ordi.setViewportSize({ width: 1440, height: 900 - moins });
    await ordi.goto(`${s.base}/messages/${id}`);
    await champ.waitFor();
    await ordi.waitForTimeout(200);
    assert.ok((await etat()).visible, `le trait est à l'écran, fenêtre de ${900 - moins}`);
  }
  await ordi.setViewportSize({ width: 1440, height: 900 });
  luApres(30);
  await ordi.goto(`${s.base}/messages/${id}`);
  await champ.waitFor();
  assert.ok((await etat()).visible, "trait visible, 30 messages avant la fin");
  assert.ok((await coupe()) > 100, "le fil n'est pas ouvert en bas");
  const avant30 = (await etat()).haut;
  await champ.fill("une\ndeux\ntrois\nquatre\ncinq");
  await ordi.waitForTimeout(400);
  assert.equal((await etat()).visible, true, "le champ qui grandit n'a pas ramené le fil en bas");
  assert.ok((await etat()).haut <= avant30 + 150, "même endroit du fil");
  await champ.fill("");
  luApres(59); // plus de non lus (58) que de messages chargés (50) : le trait est avant le plus ancien chargé
  await ordi.goto(`${s.base}/messages/${id}`);
  await champ.waitFor();
  e = await etat();
  assert.equal(e.nombre, 1);
  assert.equal(e.haut, 0, "en haut du fil");
  assert.ok(await ordi.locator("[data-anciens]").isVisible(), "« Messages plus anciens » donne la suite");
  // Après les plus anciens, le trait est recalculé avec ce qui était lu à l'ouverture : il reste avant le premier non lu, pas en tête.
  const avantTrait = () => ordi.evaluate(() => [...document.querySelectorAll("ol[data-messages] > li")].slice(0, [...document.querySelectorAll("ol[data-messages] > li")].indexOf(document.getElementById("nouveaux"))).filter((l) => l.matches(".msg-m")).length);
  assert.equal(await avantTrait(), 0, "avant : le trait est en tête");
  await ordi.locator("[data-anciens]").click();
  await ordi.waitForFunction(() => document.querySelectorAll("ol[data-messages] > li.msg-m").length > 50);
  assert.equal((await etat()).nombre, 1, "toujours un seul trait");
  assert.ok((await avantTrait()) >= 1, "après les plus anciens : le trait est avant le premier non lu, plus bas");
  luApres(0); // tout lu : pas de trait
  await ordi.goto(`${s.base}/messages/${id}`);
  await champ.waitFor();
  assert.equal((await etat()).nombre, 0, "pas de trait quand tout est lu");

  // Étape B, 3 : à partir de dix conversations, un filtre par nom, sans accents ni casse, sans serveur.
  await ordi.goto(`${s.base}/messages`);
  await ordi.locator(".msg-liste a").first().waitFor();
  assert.ok(!(await ordi.locator(".msg-filtre").isVisible()), "pas de filtre sous dix conversations");
  sql(s.dir, `WITH RECURSIVE k(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM k WHERE i < 8)
    INSERT INTO conversations (organisation_id, genre, titre, paire, cree_par, created_at, dernier_at)
      SELECT 1, 'groupe', 'Équipe ' || i, NULL, ${moiId}, strftime('%s', 'now') - 259200, strftime('%s', 'now') - 259200 FROM k; -- anciennes : la limite d'ouvertures par jour ne les compte pas
    INSERT INTO conversation_membres (conversation_id, user_id, etat, silencieux, created_at)
      SELECT id, ${moiId}, 'actif', 0, strftime('%s', 'now') FROM conversations WHERE titre LIKE 'Équipe %';`);
  await ordi.goto(`${s.base}/messages`);
  const filtre = ordi.locator(".msg-filtre");
  await filtre.waitFor({ state: "visible" });
  const lignes = () => ordi.locator(".msg-liste [data-conversations] a.ios-row").count();
  const toutes = await lignes();
  assert.ok(toutes >= 10, `${toutes} conversations`);
  await filtre.fill("equipe 3");
  assert.equal(await lignes(), 1, "sans accent ni casse : une seule");
  await filtre.fill("ÉQUIPE");
  assert.equal(await lignes(), 8);
  await vue(ordi, "filtre");
  await filtre.fill("zzz");
  assert.equal(await lignes(), 0);
  await ordi.getByText("Aucune conversation à ce nom.").waitFor();
  assert.ok(await filtre.evaluate((e) => e === document.activeElement), "le champ garde le curseur");
  await filtre.fill("");
  assert.equal(await lignes(), toutes);

  // Étape B, 4 : à la souris, répondre et réagir sont contre la bulle (au survol et au focus) et la feuille s'ouvre là ; au doigt, rien ne change.
  luApres(0);
  await ordi.goto(`${s.base}/messages/${id}`);
  await champ.waitFor();
  await ordi.evaluate(() => (document.querySelector(".msg-defile").scrollTop = 0));
  const bulle = ordi.locator(".msg-m:not(.mien) .msg-bulle").first();
  const repondre = ordi.locator(".msg-m:not(.mien) .msg-outil", { hasText: "Répondre" }).first();
  assert.equal(await ordi.locator(".msg-outil:not([tabindex='-1'])").count(), 0, "un seul arrêt de Tab par message : « … »");
  await ordi.mouse.move(0, 0);
  assert.equal(await repondre.evaluate((e) => getComputedStyle(e.parentElement).opacity), "0", "outils cachés sans survol");
  await bulle.hover();
  assert.equal(await repondre.evaluate((e) => getComputedStyle(e.parentElement).opacity), "1", "outils au survol");
  const [b, o] = [await bulle.boundingBox(), await repondre.boundingBox()];
  assert.ok(o.y + o.height >= b.y - 4 && o.y <= b.y + 20 && o.x >= b.x - 4, `les outils sont contre la bulle (${JSON.stringify(o)} / ${JSON.stringify(b)})`);
  await repondre.click();
  assert.match(await ordi.locator("[data-cite-texte]").innerText(), /^Réponse à /);
  await ordi.click("[data-cite-fermer]");
  await ordi.mouse.move(0, 0);
  await ordi.locator(".msg-m:not(.mien) .msg-outil", { hasText: "Réagir" }).first().focus();
  assert.equal(await repondre.evaluate((e) => getComputedStyle(e.parentElement).opacity), "1", "outils au focus clavier");
  const reagir = ordi.locator(".msg-m:not(.mien) .msg-outil", { hasText: "Réagir" }).first();
  const ro = await reagir.boundingBox();
  await reagir.click();
  await actions.waitFor({ state: "visible" });
  await ordi.waitForTimeout(500); // la feuille finit de glisser
  const dlg = await actions.boundingBox();
  assert.ok(dlg.y >= ro.y + ro.height - 2 && dlg.y - (ro.y + ro.height) < 20 && Math.abs(dlg.x - ro.x) < 20, `la feuille s'ouvre là : ${JSON.stringify(dlg)} / ${JSON.stringify(ro)}`);
  assert.equal(await actions.getByRole("button", { name: /Copier/ }).count(), 0, "« Réagir » ne montre que les réactions");
  assert.equal(await actions.locator(".msg-emojis button").count(), 6);
  await actions.getByRole("button", { name: "Fermer" }).click();
  const doigt4 = await entrer(ALINE, { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
  await doigt4.goto(`${s.base}/messages/${id}`);
  await doigt4.locator(".msg-plus").first().waitFor({ state: "attached" });
  assert.equal(await doigt4.locator(".msg-outil").count(), 0, "au doigt, pas de boutons de plus");
  await doigt4.context().close();

  // Étape B, 5 : une personne se touche et ouvre la conversation ; « Créer un groupe » est une ligne à part.
  await ordi.goto(`${s.base}/messages`);
  await ordi.locator(".page-head [data-nouveau]").click();
  const feuilleNouvelle = ordi.locator("dialog[data-choisir]");
  await feuilleNouvelle.locator("[data-gens] button").first().waitFor();
  assert.ok(await feuilleNouvelle.locator("[data-creer-groupe]").isVisible(), "ligne « Créer un groupe »");
  assert.equal(await feuilleNouvelle.locator("[data-gens] input[type=checkbox]").count(), 0, "pas de cases pour écrire à une personne");
  assert.ok(!(await feuilleNouvelle.getByRole("button", { name: "Continuer" }).isVisible()), "pas de « Continuer »");
  await feuilleNouvelle.locator("[data-gens]").getByRole("button", { name: /Carla/ }).click();
  await ordi.waitForURL(/\/messages\/\d+$/);
  assert.notEqual(new URL(ordi.url()).pathname, `/messages/${id}`);
  await ordi.locator(".msg-fil [data-titre]").waitFor();
  assert.match(await ordi.locator(".msg-fil [data-titre]").innerText(), /Carla/);
  await ordi.goto(`${s.base}/messages`);
  await ordi.locator(".page-head [data-nouveau]").click();
  await vue(ordi, "commencer");
  await feuilleNouvelle.locator("[data-creer-groupe]").click();
  await feuilleNouvelle.locator("[data-gens] input[type=checkbox]").first().waitFor();
  assert.equal(await feuilleNouvelle.locator("[data-choix-titre]").innerText(), "Nouveau groupe");
  assert.ok(await feuilleNouvelle.getByRole("button", { name: "Continuer" }).isVisible(), "« Continuer » pour un groupe");
  assert.ok(!(await feuilleNouvelle.locator("[data-creer-groupe]").isVisible()), "la ligne s'efface");
  const cases = feuilleNouvelle.locator("[data-gens] input[type=checkbox]");
  await cases.nth(0).check();
  await cases.nth(1).check();
  assert.ok(await feuilleNouvelle.locator("[data-groupe]").isVisible(), "le nom du groupe à deux personnes cochées");
  await feuilleNouvelle.getByRole("button", { name: "Annuler" }).click();

  // Étape B, 6 : « En faire une tâche » et « Mettre à l'agenda » : le texte (modifiable) part dans le corps de la requête, jamais dans l'adresse.
  await ordi.goto(`${s.base}/messages/${id}`);
  await champ.waitFor();
  const posts = [];
  ordi.on("request", (r) => r.method() === "POST" && posts.push({ url: r.url(), corps: r.postData() || "" }));
  const bulleBruno = ordi.locator(".msg-m:not(.mien) .msg-bulle").last();
  await bulleBruno.hover();
  await ordi.locator(".msg-m:not(.mien) .msg-outil", { hasText: "Tâche" }).last().click();
  assert.equal(await actions.locator("b").first().innerText(), "En faire une tâche");
  assert.match(await actions.innerText(), /Le texte est copié : il reste même si le message est effacé\./);
  const texte = actions.locator("input[name=title]");
  assert.match(await texte.inputValue(), /^Et une pastille non silencieuse$/, "le texte du message est repris");
  await vue(ordi, "feuille-tache");
  await texte.fill("Acheter le dessert pour le 31");
  await actions.getByRole("button", { name: "Ajouter" }).click();
  await ordi.getByText("Tâche ajoutée.").waitFor();
  const tache = posts.find((p) => p.url.includes("/tasks/quick"));
  assert.ok(tache, "POST /tasks/quick");
  assert.equal(new URL(tache.url).search, "", "rien dans l'adresse");
  assert.ok(tache.corps.includes(encodeURIComponent("Acheter le dessert pour le 31").replace(/%20/g, "+")), "le texte est dans le corps");
  // Par le menu « … » : l'agenda, avec une heure.
  await ordi.locator(".msg-m:not(.mien) .msg-plus").last().click({ force: true });
  await actions.getByRole("button", { name: "Mettre à l'agenda" }).click();
  assert.equal(await actions.locator("b").first().innerText(), "Mettre à l'agenda");
  assert.match(await actions.locator("input[name=date]").inputValue(), /^\d{4}-\d{2}-\d{2}$/, "aujourd'hui d'avance, rien de deviné dans le texte");
  await actions.locator("input[name=title]").fill("Repas du 31, passer chez Carla");
  await actions.locator("input[name=heure]").fill("10:30");
  await actions.getByRole("button", { name: "Ajouter" }).click();
  await ordi.getByText("Ajouté à l'agenda.").waitFor();
  const rdv = posts.find((p) => p.url.endsWith("/calendar/events"));
  assert.ok(rdv && new URL(rdv.url).search === "" && /start=10%3A30/.test(rdv.corps) && /end=11%3A30/.test(rdv.corps), "POST /calendar/events sans rien dans l'adresse");
  // Une date refusée : le message dit quoi faire, la feuille reste.
  await ordi.locator(".msg-m:not(.mien) .msg-plus").last().click({ force: true });
  await actions.getByRole("button", { name: "En faire une tâche" }).click();
  await actions.locator("input[name=date]").evaluate((e) => { e.type = "text"; e.value = "pas une date"; });
  await actions.getByRole("button", { name: "Ajouter" }).click();
  await actions.getByRole("alert").filter({ hasText: "Revois la date." }).waitFor();
  await actions.getByRole("button", { name: "Fermer" }).click();
  // Un second toucher pendant l'envoi ne crée pas de doublon.
  const avantDouble = posts.filter((p) => p.url.includes("/tasks/quick")).length;
  await ordi.route("**/tasks/quick", async (r) => {
    await new Promise((fin) => setTimeout(fin, 600));
    await r.continue();
  });
  await ordi.locator(".msg-m:not(.mien) .msg-plus").last().click({ force: true });
  await actions.getByRole("button", { name: "En faire une tâche" }).click();
  assert.equal(await actions.locator("input[name=title]").evaluate((e) => e === document.activeElement), true, "le focus est dans le champ Texte");
  assert.equal(await actions.getAttribute("aria-label"), "En faire une tâche");
  assert.match(await actions.locator("select[name=space_id] option:checked").innerText(), /Perso/, "Perso est choisi d'avance");
  await actions.getByRole("button", { name: "Ajouter" }).dblclick();
  await ordi.waitForTimeout(1500); // l'envoi dure 600 ms ; un doublon serait parti entre-temps
  assert.equal(posts.filter((p) => p.url.includes("/tasks/quick")).length, avantDouble + 1, "un seul POST malgré le double toucher");
  await ordi.unroute("**/tasks/quick");
  // Un titre fait d'espaces est refusé ; un autre espace dit qui verra la tâche.
  await ordi.locator(".msg-m:not(.mien) .msg-plus").last().click({ force: true });
  await actions.getByRole("button", { name: "En faire une tâche" }).click();
  await actions.locator("input[name=title]").fill("   ");
  await actions.getByRole("button", { name: "Ajouter" }).click();
  await actions.getByRole("alert").filter({ hasText: "Écris un texte." }).waitFor();
  const autres = await actions.locator("select[name=space_id] option:not(:checked)").count();
  if (autres) {
    await actions.locator("select[name=space_id]").selectOption({ index: 1 });
    await actions.getByText("Les membres de cet espace la verront.").waitFor();
  }
  await actions.getByRole("button", { name: "Fermer" }).click();
  // Session finie : le serveur répond 401, l'écran ne dit pas « ajoutée ».
  const fini = await entrer(ALINE, { viewport: { width: 1440, height: 900 } });
  await fini.goto(`${s.base}/messages/${id}`);
  await fini.locator(".msg-m:not(.mien) .msg-plus").last().click({ force: true });
  await fini.locator("dialog[data-actions]").getByRole("button", { name: "En faire une tâche" }).click();
  // Un appel de fond sans session rechargerait la page avant la réponse attendue.
  await fini.route("**/messages/api/**", (r) => r.abort());
  await fini.context().clearCookies();
  await fini.locator("dialog[data-actions]").getByRole("button", { name: "Ajouter" }).click();
  const alerte = fini.locator("dialog[data-actions] [role=alert]");
  await alerte.filter({ hasText: /\S/ }).waitFor();
  assert.match(await alerte.innerText(), /^Survol n'a pas pu l'enregistrer\. Recharge la page et réessaie\./);
  assert.equal(await fini.getByText("Tâche ajoutée.").count(), 0, "pas de faux succès");
  await fini.context().close();
  await ordi.goto(`${s.base}/tasks`);
  await ordi.getByText("Acheter le dessert pour le 31").first().waitFor();
  assert.equal(await ordi.getByText(/Événement « .* » ajouté/).count(), 0, "le message du serveur ne ressort pas en double après le toast de l'écran");
  ordi.removeAllListeners("request");

  // Étape B, 1 : la question de « Toucher encore pour… » est annoncée ; les liens de Signaler et Bloquer portent le numéro de la conversation ;
  // la zone à toucher d'une réaction fait 44 px au doigt.
  await ordi.goto(`${s.base}/messages/${id}`);
  await ouvrirActions("le message de");
  assert.match(await actions.getByRole("link", { name: /Signaler ce message/ }).getAttribute("href"), new RegExp(`^/signaler/message/\\d+\\?conversation=${id}$`));
  await actions.getByRole("button", { name: "Fermer" }).click();
  await ouvrirActions("ton message");
  await actions.getByRole("button", { name: /Supprimer pour tout le monde/ }).click();
  assert.match(await actions.locator("[role=status]").innerText(), /Toucher encore pour supprimer/);
  await actions.getByRole("button", { name: "Fermer" }).click();
  const doigt = await entrer(ALINE, { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
  await doigt.goto(`${s.base}/messages/${id}`);
  // Le fil peut se redessiner pendant la mesure (puce remplacée : 0 px) : on
  // mesure de nouveau jusqu'à 44 px, au plus 5 secondes.
  let zone = 0;
  for (const fin = Date.now() + 5000; zone < 44 && Date.now() < fin; ) {
    zone = await doigt.locator(".msg-reactions .chip").first().evaluate((e) => {
      const r = e.getBoundingClientRect();
      const x = r.left + r.width / 2;
      const touche = (y) => e.contains(document.elementFromPoint(x, y));
      // Le plus haut et le plus bas des points qui touchent la puce (dessin et ::after).
      let haut = r.top, bas = r.bottom;
      while (touche(haut - 1)) haut--;
      while (touche(bas + 1)) bas++;
      return bas - haut;
    });
    if (zone < 44) await doigt.waitForTimeout(100);
  }
  assert.ok(zone >= 44, `zone tactile d'une réaction : ${zone} px`);
  await doigt.context().close();

  // Étape B, 7 : cartes dans le fil, avertissement avant l'envoi, « Joindre », barre qui ne recouvre ni l'heure ni le nom.
  // Une note vide (créée comme le bouton « Note rapide », qui mène à l'éditeur), puis son titre.
  const note = {
    id: await ordi.evaluate(async () => {
      const entetes = JSON.parse(document.getElementById("app").getAttribute("hx-headers"));
      const r = await fetch("/notes", { method: "POST", headers: entetes });
      return Number(/\/notes\/(\d+)/.exec(r.url)[1]);
    }),
  };
  // Le titre se pose par l'enregistrement de la page (les titres sont chiffrés : pas par SQL).
  await ordi.evaluate(async (n) => {
    const entetes = JSON.parse(document.getElementById("app").getAttribute("hx-headers"));
    const r = await fetch(`/notes/${n}`, { method: "POST", headers: { ...entetes, "Content-Type": "application/x-www-form-urlencoded" }, body: new URLSearchParams({ title: "Compte rendu <b>du jeudi</b>", body_md: "x" }) });
    if (!r.ok) throw new Error(`note : ${r.status}`);
  }, note.id);
  const adresseNote = `${s.base}/notes/${note.id}`;
  const lienTache = `${s.base}/tasks/999999`;
  const semerTextes = (...textes) =>
    sql(
      s.dir,
      textes
        .map(
          (texte, i) => `INSERT INTO messages (conversation_id, auteur_id, corps, cle, created_at)
            VALUES (${id}, (SELECT id FROM users WHERE email = '${ALINE}'), '${texte}', 'carte-${note.id}-${i}', strftime('%s', 'now') + ${i});`,
        )
        .join("\n") + `UPDATE conversations SET dernier_at = strftime('%s', 'now') WHERE id = ${id};`,
    );
  semerTextes(`Voici ${adresseNote}`, "Dehors https://exemple.test/notes/1", `Avec requête ${adresseNote}?a=1`, `Une tâche ${lienTache}`);
  const demandesCartes = [];
  ordi.on("request", (r) => r.url().includes("/messages/api/cards") && demandesCartes.push(new URL(r.url())));
  await ordi.goto(`${s.base}/messages/${id}`);
  const carte = ordi.locator("a.msg-carte").first();
  await carte.waitFor();
  assert.equal(await carte.locator(".msg-carte-titre").innerText(), "Compte rendu <b>du jeudi</b>", "le titre est du texte");
  assert.equal(await carte.locator("b b, .msg-carte-titre *").count(), 0, "aucune balise dans le titre");
  assert.equal(await carte.locator(".msg-carte-genre").innerText(), "Note");
  assert.ok((await carte.locator(".msg-carte-espace").innerText()).length > 0, "l'espace est dit");
  await ordi.locator(".msg-carte-refus", { hasText: "Tu ne peux pas ouvrir cette tâche" }).waitFor();
  assert.equal(demandesCartes.length, 1, "un seul appel pour tout le fil");
  assert.equal(demandesCartes[0].searchParams.get("links"), `/notes/${note.id} /tasks/999999`, "seuls les liens de Survol sans ? ni # partent, sans doublon");
  assert.equal(await ordi.locator(".msg-texte", { hasText: "https://exemple.test/notes/1" }).locator("a").count(), 0, "un lien extérieur reste du texte");
  // Avec « ? » : un lien qu'on touche, vers son adresse d'origine, sans carte ni appel.
  assert.equal(await ordi.locator(`a.msg-lien[href="/notes/${note.id}?a=1"]`).count(), 1, "le lien avec ? mène à son adresse");
  await ecrire(bruno, "Bien reçu");
  await ordi.locator(".msg-texte", { hasText: "Bien reçu" }).waitFor();
  assert.equal(demandesCartes.length, 1, "pas de nouvel appel à chaque relecture du fil");
  // Chez Bruno : la note n'est pas à lui ; une phrase vraie dans tous les cas, jamais « pas partagé ».
  await bruno.goto(`${s.base}/messages/${id}`);
  const refus = bruno.locator(".msg-carte-refus", { hasText: "Tu ne peux pas ouvrir cette note" });
  await refus.waitFor();
  assert.equal(await bruno.getByText(/partagé/i).count(), 0, "on ne dit pas que la note existe");
  await vue(bruno, "cartes-refusees");
  // 429 : le lien simple d'aujourd'hui.
  await ordi.route("**/messages/api/cards*", (r) => r.fulfill({ status: 429, headers: { "Retry-After": "5" }, contentType: "application/json", body: '{"error":"Trop de recherches"}' }));
  await ordi.goto(`${s.base}/messages/${id}`);
  await ordi.locator("a.msg-lien", { hasText: "Note de Survol" }).first().waitFor();
  assert.equal(await ordi.locator(".msg-carte").count(), 0, "sans réponse, pas de carte");
  await ordi.unroute("**/messages/api/cards*");
  // Avant l'envoi : un avertissement qui nomme ceux qui ne pourront pas ouvrir la note ; rien pour un lien extérieur.
  await ordi.goto(`${s.base}/messages/${id}`);
  await champ.waitFor();
  const avertir = ordi.locator(".msg-avertir");
  await champ.fill(`Regarde ${adresseNote}`);
  await avertir.waitFor({ state: "visible" });
  assert.equal(await avertir.locator(".msg-avertir-ligne").innerText(), "Bruno ne peut pas ouvrir cette note");
  assert.equal(await avertir.getByRole("button", { name: "Donner accès à cette conversation" }).count(), 1, "sa note, qu'elle peut donner : le bouton");
  await vue(ordi, "avertissement");
  await champ.fill("");
  await avertir.waitFor({ state: "hidden" });
  // Une réponse en retard n'affiche rien pour un texte qui n'est plus là.
  await ordi.route("**/messages/api/conversations/*/cards*", async (r) => {
    await new Promise((f) => setTimeout(f, 900));
    await r.continue();
  });
  await champ.fill(`Regarde ${adresseNote}`);
  await ordi.waitForTimeout(600);
  await champ.fill("");
  await ordi.waitForTimeout(1500);
  assert.ok(await avertir.isHidden(), "une réponse en retard n'affiche rien");
  await ordi.unroute("**/messages/api/conversations/*/cards*");
  const avant = demandesCartes.length;
  await champ.fill("Regarde https://exemple.test/notes/1");
  await ordi.waitForTimeout(700);
  assert.equal(demandesCartes.length, avant, "un lien extérieur ne part pas au serveur");
  assert.ok(await avertir.isHidden(), "rien à signaler");
  await champ.fill("");
  // « Joindre » : on cherche, on touche, le lien simple s'ajoute au message.
  await ordi.getByRole("button", { name: /Joindre une note/ }).click();
  await actions.getByRole("searchbox").fill("Compte rendu");
  const resultat = actions.getByRole("button", { name: /Compte rendu/ });
  await resultat.waitFor();
  await vue(ordi, "joindre");
  assert.ok(!(await resultat.innerText()).includes("\u0001"), "les marques de recherche ne sont pas affichées");
  await resultat.dblclick(); // un double toucher n'ajoute le lien qu'une fois
  await ordi.waitForFunction(() => document.querySelector(".msg-saisie textarea").value !== "");
  assert.equal(await champ.inputValue(), adresseNote, "le lien simple est ajouté au champ");
  await avertir.waitFor({ state: "visible" });
  await champ.fill("");
  await vue(ordi, "cartes");
  // Au doigt (390 px), pour la relecture à l'œil : cartes, avertissement, « Joindre », feuille, liste filtrée, « Commencer ».
  if (process.env.CAPTURES) {
    const tel7 = await entrer(ALINE, { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
    await tel7.goto(`${s.base}/messages/${id}`);
    await tel7.locator("a.msg-carte").first().waitFor();
    await vue(tel7, "cartes");
    const champ7 = tel7.locator(".msg-saisie textarea");
    await champ7.fill(`Regarde ${adresseNote}`);
    await tel7.locator(".msg-avertir").waitFor({ state: "visible" });
    await vue(tel7, "avertissement");
    await champ7.fill("");
    await tel7.getByRole("button", { name: /Joindre une note/ }).click();
    await tel7.locator("dialog[data-actions]").getByRole("searchbox").fill("Compte rendu");
    await tel7.locator("dialog[data-actions]").getByRole("button", { name: /Compte rendu/ }).waitFor();
    await vue(tel7, "joindre");
    await tel7.locator("dialog[data-actions]").getByRole("button", { name: "Fermer" }).click();
    await tel7.locator(".msg-m:not(.mien) .msg-plus").last().focus();
    await tel7.keyboard.press("Enter");
    await tel7.locator("dialog[data-actions]").getByRole("button", { name: "En faire une tâche" }).click();
    await vue(tel7, "feuille-tache");
    await tel7.locator("dialog[data-actions]").getByRole("button", { name: "Fermer" }).click();
    await tel7.goto(`${s.base}/messages`);
    await tel7.locator(".msg-filtre").fill("équipe");
    await vue(tel7, "filtre");
    await tel7.locator("[data-nouveau]:visible").first().click();
    await vue(tel7, "commencer");
    await tel7.context().close();
  }
  // La barre au survol ne recouvre ni l'heure ni le nom.
  await ordi.locator(".msg-m:not(.mien):not(.suite) .msg-bulle").last().hover();
  const chevauche = await ordi.evaluate(() => {
    const m = [...document.querySelectorAll(".msg-m:not(.mien):not(.suite)")].at(-1);
    const [a, b] = [m.querySelector(".msg-outils").getBoundingClientRect(), m.querySelector(".msg-nom").getBoundingClientRect()];
    const fil = document.querySelector(".msg-defile").getBoundingClientRect();
    const nom = document.createRange();
    nom.selectNodeContents(m.querySelector(".msg-nom"));
    const texte = nom.getBoundingClientRect();
    return { recouvre: a.left < texte.right && a.right > texte.left && a.top < texte.bottom && a.bottom > texte.top, dehors: a.right > fil.right || a.left < fil.left, b: b.height };
  });
  assert.equal(chevauche.recouvre, false, "la barre ne recouvre pas l'heure ni le nom");
  assert.equal(chevauche.dehors, false, "la barre reste dans le fil");

  // Mentions « @ » (lot A). La table de cas est celle du serveur (`tests/mentions.json`, jouée aussi en Rust).
  const { reconnaitre } = await import("../../frontend/js/mentions.js");
  for (const c of JSON.parse(readFileSync(new URL("../mentions.json", import.meta.url), "utf8"))) {
    const vu = reconnaitre(c.texte, c.membres, c.groupe);
    assert.deepEqual(vu.membres, c.mentionnes, c.nom);
    assert.equal(vu.tous, c.tous, c.nom);
  }
  // Dans le groupe « Repas du 31 » : Bruno a répondu, Carla pas encore (elle n'est ni colorée ni proposée).
  await ecrire(bruno, "@Aline Kouassi-Delacroix tu viens ? Et a@Bruno Kouassi-Delacroix, @Carla Kouassi-Delacroix ?", groupe.id);
  await ecrire(ordi, "@Bruno Kouassi-Delacroix oui, @tous à vingt heures", groupe.id);
  await ordi.goto(`${s.base}/messages/${groupe.id}`);
  await ordi.locator(".msg-mention").first().waitFor();
  assert.deepEqual(
    await ordi.locator(".msg-mention").evaluateAll((l) => l.map((e) => [e.textContent, e.className.replace("msg-mention ", ""), e.children.length])),
    [["@Aline Kouassi-Delacroix", "moi", 0], ["@Bruno Kouassi-Delacroix", "msg-mention", 0], ["@tous", "tous moi", 0]],
    "noms cités : le mien et @tous surlignés, ni adresse collée ni invité sans réponse",
  );
  // Contraste (4,5 pour 1) du nom en couleur, sur la bulle des autres et sur la mienne, en clair comme en sombre.
  const accents = ["orange", "blue", "green", "violet", "rose", "teal"];
  for (const theme of ["light", "dark"]) {
    await ordi.emulateMedia({ colorScheme: theme });
    const pires = await ordi.evaluate((accents) => {
      const toile = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
      const rgb = (fonds) => {
        toile.clearRect(0, 0, 1, 1);
        for (const f of fonds) {
          toile.fillStyle = f;
          toile.fillRect(0, 0, 1, 1);
        }
        return [...toile.getImageData(0, 0, 1, 1).data.slice(0, 3)];
      };
      const lum = (c) => c.map((v) => v / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4)).reduce((a, v, i) => a + v * [0.2126, 0.7152, 0.0722][i], 0);
      const rapport = (a, b) => (Math.max(lum(a), lum(b)) + 0.05) / (Math.min(lum(a), lum(b)) + 0.05);
      const hote = document.querySelector("ol[data-messages]");
      const pire = [];
      for (const mien of [false, true])
        for (const accent of accents)
          for (const moi of [false, true]) {
            const rang = document.createElement("div");
            rang.className = `msg-m${mien ? " mien" : ""}`;
            rang.innerHTML = `<div class="msg-bloc"><div class="msg-bulle"><span class="msg-mention${moi ? " moi" : ""}" data-accent="${accent}">@x</span></div></div>`;
            hote.append(rang);
            const bulle = rang.querySelector(".msg-bulle");
            const nom = rang.querySelector(".msg-mention");
            const fond = rgb([getComputedStyle(bulle).backgroundColor, getComputedStyle(nom).backgroundColor]);
            const texte = rgb([getComputedStyle(nom).color]);
            pire.push([rapport(fond, texte), `${mien ? "mien" : "autre"} ${accent}${moi ? " moi" : ""}`]);
            rang.remove();
          }
      return pire.filter(([r]) => r < 4.5).map(([r, n]) => `${n} : ${r.toFixed(2)}`);
    }, accents);
    assert.deepEqual(pires, [], `contraste du nom cité (${theme})`);
  }
  await ordi.emulateMedia({ colorScheme: "light" });
  await vue(ordi, "mentions");

  // La liste « @ » : personnes (pas moi, pas l'invitée), « @tous », au clavier ; Entrée choisit sans envoyer.
  const liste = ordi.locator("#msg-arobase");
  const nbMessages = async () => (await api(ordi, "GET", `/conversations/${groupe.id}`)).messages.length;
  const avantEnvoi = await nbMessages();
  await champ.click();
  await champ.pressSequentially("@");
  await liste.waitFor({ state: "visible" });
  assert.equal(await champ.getAttribute("role"), "combobox");
  assert.equal(await champ.getAttribute("aria-expanded"), "true");
  const optionsDe = () => liste.getByRole("option").evaluateAll((l) => l.map((e) => [e.querySelector(".ios-n").textContent, e.querySelector(".ios-s").textContent]));
  assert.deepEqual((await optionsDe()).filter(([, genre]) => genre !== "Espace"), [["@tous", "Tout le groupe"], ["Bruno Kouassi-Delacroix", "Personne"]]);
  assert.ok((await optionsDe()).some(([, genre]) => genre === "Espace"), "les espaces suivent les personnes");
  await ordi.keyboard.press("ArrowDown");
  assert.equal(await liste.locator('[aria-selected="true"] .ios-n').innerText(), "Bruno Kouassi-Delacroix");
  assert.equal(await champ.getAttribute("aria-activedescendant"), "msg-ar-1");
  await ordi.keyboard.press("ArrowUp");
  await ordi.keyboard.press("Enter");
  assert.equal(await champ.inputValue(), "@tous ");
  assert.equal(await nbMessages(), avantEnvoi, "Entrée choisit : le message ne part pas");
  assert.ok(await liste.isHidden(), "la liste se ferme");
  await champ.fill("");
  await champ.pressSequentially("@Bru");
  await liste.waitFor({ state: "visible" });
  await ordi.keyboard.press("Escape");
  assert.ok(await liste.isHidden(), "Échap ferme");
  assert.equal(await champ.inputValue(), "@Bru", "Échap garde le texte");
  await champ.fill("");
  await champ.pressSequentially("écris à moi@exemple");
  assert.ok(await liste.isHidden(), "une adresse de courriel n'ouvre rien");
  await champ.fill("");
  await champ.pressSequentially("@Bru");
  await liste.getByRole("option", { name: /Bruno Kouassi-Delacroix/ }).click();
  assert.equal(await champ.inputValue(), "@Bruno Kouassi-Delacroix ", "toucher une personne écrit son nom");
  assert.ok(await champ.evaluate((e) => document.activeElement === e), "le champ garde le focus");
  await champ.press("Enter");
  await ordi.locator(".msg-mention", { hasText: "@Bruno Kouassi-Delacroix" }).nth(1).waitFor();
  for (let i = 0; i < 20 && (await nbMessages()) !== avantEnvoi + 1; i++) await attendre(250);
  assert.equal(await nbMessages(), avantEnvoi + 1, "sans liste ouverte, Entrée envoie");
  // Entrée envoie quand rien n'est vraiment choisi : un nom suivi d'autres mots, « @tous réunion » ou « rdv @18h30 » partent tels quels.
  const partis = async (texte, attendu, c = groupe.id) => {
    let dernier;
    for (let i = 0; i < 24; i++) {
      dernier = (await api(ordi, "GET", `/conversations/${c}`)).messages.at(-1).text;
      if (dernier === attendu) return;
      await attendre(250);
    }
    assert.equal(dernier, attendu, `« ${texte} » part tel quel`);
  };
  for (const texte of ["@tous réunion", "@Bruno Kouassi-Delacroix merci", "rdv @18h30"]) {
    await champ.fill("");
    await champ.pressSequentially(texte);
    await champ.press("Enter");
    await partis(texte, texte);
    assert.equal(await champ.inputValue(), "", `« ${texte} » : le champ est vidé`);
  }
  // Envoyer par le bouton ferme la liste, et une recherche en retard ne la rouvre pas sur un champ vide.
  await champ.pressSequentially("@Bru");
  await liste.waitFor({ state: "visible" });
  await ordi.locator(".msg-envoi").click();
  await liste.waitFor({ state: "hidden" });
  await partis("@Bru", "@Bru");
  assert.equal(await champ.inputValue(), "");
  // Une note et un espace : l'adresse courte, comme « Joindre » ; les titres restent du texte.
  await ordi.goto(`${s.base}/messages/${id}`);
  await champ.click();
  await champ.pressSequentially("@Compte");
  const trouvee = liste.getByRole("option", { name: /Compte rendu/ });
  await trouvee.waitFor();
  assert.equal(await trouvee.locator("b, i").count(), 0, "le titre trouvé est du texte");
  await trouvee.click();
  assert.equal(await champ.inputValue(), `${adresseNote} `);
  await champ.fill("");
  await champ.pressSequentially("@Perso");
  const espace = liste.getByRole("option", { name: /Perso/ }).first();
  await espace.waitFor();
  await espace.click();
  const adresseEspace = /^http\S+\/spaces\/(\d+) $/.exec(await champ.inputValue());
  assert.ok(adresseEspace, "l'adresse de l'espace est ajoutée");
  await champ.fill("");
  await champ.pressSequentially("@");
  await liste.waitFor({ state: "visible" });
  const adeux = await optionsDe();
  assert.ok(adeux.length > 0 && adeux.every(([, genre]) => genre === "Espace"), `à deux : les espaces, ni personne ni @tous (${JSON.stringify(adeux)})`);
  await champ.pressSequentially("Compte");
  await liste.getByRole("option", { name: /Compte rendu/ }).waitFor();
  assert.ok((await optionsDe()).every(([, genre]) => genre !== "Personne"), "à deux : dès qu'un mot est tapé, les notes, tâches et fichiers");
  // Le nom court de l'espace ne part pas dans le message ; la carte d'espace montre son nom et sa couleur.
  await champ.fill(`${s.base}/e/perso/notes/${note.id} puis ${adresseEspace[0].trim()}`);
  await champ.press("Enter");
  await ordi.locator("a.msg-carte-space .msg-pastille").last().waitFor();
  const envoye = (await api(ordi, "GET", `/conversations/${id}`)).messages.at(-1).text;
  assert.equal(envoye, `${adresseNote} puis ${adresseEspace[0].trim()}`, "pas de /e/<nom court> dans le message");
  // Des notes, tâches ou fichiers seuls ne volent pas Entrée ; la flèche haut choisit la dernière ligne.
  await champ.pressSequentially("@Compte");
  await liste.getByRole("option").first().waitFor();
  assert.equal(await liste.locator('[aria-selected="true"]').count(), 0, "rien n'est choisi d'avance");
  assert.equal(await champ.getAttribute("aria-activedescendant"), null);
  await ordi.keyboard.press("ArrowUp");
  assert.equal(await liste.locator('[aria-selected="true"]').count(), 1, "la flèche haut choisit une ligne");
  await ordi.keyboard.press("Escape");
  await champ.fill("");
  await champ.pressSequentially("@Compte");
  await liste.getByRole("option").first().waitFor();
  await champ.press("Enter");
  await partis("@Compte", "@Compte", id);
  // Une recherche en retard ne rouvre pas la liste après l'envoi par le bouton.
  await champ.pressSequentially("@Compte");
  await ordi.locator(".msg-envoi").click();
  await ordi.waitForTimeout(1500);
  assert.ok(await liste.isHidden(), "la liste reste fermée après l'envoi");
  assert.equal(await champ.inputValue(), "");
  // Le nom court de l'espace part aussi quand l'adresse est suivie d'une virgule, d'un point ou d'une parenthèse, ou mène à une autre page.
  await champ.fill(`${s.base}/e/perso/notes/${note.id}, puis (${s.base}/e/perso/calendar). Et ${s.base}/e/perso`);
  await champ.press("Enter");
  await partis("adresses avec espace", `${s.base}/notes/${note.id}, puis (${s.base}/calendar). Et ${s.base}/`, id);
  // Chez Bruno, qui n'a pas cet espace : la phrase, sans rien dire de plus.
  await bruno.goto(`${s.base}/messages/${id}`);
  await bruno.locator(".msg-carte-refus", { hasText: "Tu ne peux pas ouvrir cet espace" }).waitFor();

  // Cartes riches (réponses du serveur simulées : le serveur réel est essayé en Rust) : image dans le fil, repli, tâche, rendez-vous.
  const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==", "base64");
  const riches = {
    "/files/5": { kind: "file", title: "plan.png", space: "Perso", href: "/files/5", mime: "image/png", size: 2048, thumb: true },
    "/files/6": { kind: "file", title: "budget.pdf", space: "Perso", href: "/files/6", mime: "application/pdf", size: 1234567, thumb: false },
    "/files/10": { kind: "file", title: "perdu.jpg", space: "Perso", href: "/files/10", mime: "image/jpeg", size: 90, thumb: true },
    "/tasks/7": { kind: "task", title: "Louer la salle", space: "Perso", href: "/tasks/7", done: true, due: "2026-12-30" },
    "/tasks/8": { kind: "task", title: "Écrire <i>aux</i> voisins", space: "Perso", href: "/tasks/8", done: false },
    "/calendar/events/9": { kind: "event", title: "Montage", space: "Perso", href: "/calendar/events/9", at: 1798804200, all_day: false },
  };
  await ordi.route("**/messages/api/cards*", (r) => {
    const liens = new URL(r.request().url()).searchParams.get("links").split(" ");
    r.fulfill({ contentType: "application/json", body: JSON.stringify({ cards: liens.map((l) => riches[l] ?? null) }) });
  });
  await ordi.route("**/files/5/thumb", (r) => r.fulfill({ contentType: "image/png", body: png }));
  await ordi.route("**/files/10/thumb", (r) => r.fulfill({ status: 404, body: "" }));
  sql(
    s.dir,
    Object.keys(riches)
      .map((chemin, i) => `INSERT INTO messages (conversation_id, auteur_id, corps, cle, created_at)
        VALUES (${id}, (SELECT id FROM users WHERE email = '${ALINE}'), 'Voir ${s.base}${chemin}', 'riche-${i}', strftime('%s', 'now') + ${i});`)
      .join("\n") + `UPDATE conversations SET dernier_at = strftime('%s', 'now') WHERE id = ${id};`,
  );
  await ordi.goto(`${s.base}/messages/${id}`);
  const carteFichier = ordi.locator('a.msg-carte[href="/files/5"]');
  // D'un seul coup dans la page : le fil peut se redessiner entre deux appels, et l'élément trouvé ne serait plus là.
  for (const chemin of ["/files/5", "/files/10", "/files/5"])
    await ordi.waitForFunction((h) => {
      const e = document.querySelector(`a.msg-carte[href="${h}"]`);
      e?.scrollIntoView({ block: "center" });
      return !!e;
    }, chemin);
  const image = carteFichier.locator("img.msg-carte-image");
  await image.waitFor();
  await ordi.waitForFunction(() => document.querySelector('a[href="/files/5"] img').complete);
  const [alt, chargement, imgL, imgH, src] = await image.evaluate((e) => [e.getAttribute("alt"), e.getAttribute("loading"), e.getBoundingClientRect().width, e.getBoundingClientRect().height, e.getAttribute("src")]);
  assert.deepEqual([alt, chargement, src], ["plan.png", "lazy", "/files/5/thumb"], "image : texte alternatif, chargement différé, vignette de Survol");
  // La place est réservée en 4:3 (l'image d'essai ne fait qu'un pixel) ; la taille d'interface (zoom) change les pixels, pas la forme.
  assert.ok(imgL > 150 && imgL <= 240 && Math.abs(imgL / imgH - 4 / 3) < 0.02, `place de l'image : ${imgL} x ${imgH}`);
  const texteCarte = async (chemin) => (await ordi.locator(`a.msg-carte[href="${chemin}"]`).innerText()).replace(/\s+/g, " ").trim();
  assert.equal(await texteCarte("/files/6"), "Fichier budget.pdf PDF · 1,2 Mo Perso");
  assert.equal(await ordi.locator('a.msg-carte[href="/files/6"] img').count(), 0, "sans vignette : le nom, le type, la taille");
  await ordi.locator('a.msg-carte[href="/files/10"]').waitFor();
  await ordi.waitForFunction(() => !document.querySelector('a[href="/files/10"] img'));
  assert.match(await texteCarte("/files/10"), /perdu\.jpg JPG · 90 o/, "vignette absente : la carte garde le nom, le type et la taille");
  assert.equal(await texteCarte("/tasks/7"), "Tâche Louer la salle Faite · pour le 30 déc. Perso");
  assert.ok(await ordi.locator('a.msg-carte.faite[href="/tasks/7"]').count(), "tâche faite : titre barré");
  assert.equal(await ordi.locator('a.msg-carte[href="/tasks/8"] .msg-carte-titre').innerText(), "Écrire <i>aux</i> voisins", "le titre est du texte");
  assert.match(await texteCarte("/tasks/8"), /À faire/);
  assert.match(await texteCarte("/calendar/events/9"), /Rendez-vous Montage \d+ \S+ à \d\d:\d\d/);
  await vue(ordi, "cartes-riches");
  await ordi.unroute("**/messages/api/cards*");
  await ordi.unroute("**/files/5/thumb");
  await ordi.unroute("**/files/10/thumb");

  // Au doigt : la liste « @ » s'ouvre au-dessus du champ, qui reste visible et garde le focus (le clavier reste ouvert).
  const tel8 = await entrer(ALINE, { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
  await tel8.goto(`${s.base}/messages/${groupe.id}`);
  const champ8 = tel8.locator(".msg-saisie textarea");
  await champ8.tap();
  await champ8.pressSequentially("@B");
  const liste8 = tel8.locator("#msg-arobase");
  await liste8.waitFor({ state: "visible" });
  const boites = await tel8.evaluate(() => {
    const [c, l] = [document.querySelector(".msg-saisie textarea"), document.querySelector("#msg-arobase")].map((e) => e.getBoundingClientRect());
    return { champHaut: c.top, champBas: c.bottom, listeBas: l.bottom, listeHaut: l.top, hauteur: innerHeight, largeur: innerWidth, droite: l.right };
  });
  assert.ok(boites.champBas <= boites.hauteur && boites.champHaut >= 0, "le champ reste à l'écran");
  assert.ok(boites.listeBas <= boites.champHaut + 1 && boites.listeHaut >= 0 && boites.droite <= boites.largeur, "la liste est au-dessus du champ, dans l'écran");
  const ligne8 = await liste8.getByRole("option").first().boundingBox();
  assert.ok(ligne8.height >= 44, `ligne tactile de ${ligne8.height} px`);
  await vue(tel8, "arobase");
  await liste8.getByRole("option", { name: /Bruno/ }).tap();
  assert.equal(await champ8.inputValue(), "@Bruno Kouassi-Delacroix ");
  assert.ok(await champ8.evaluate((e) => document.activeElement === e), "le champ garde le focus");
  await tel8.context().close();

  // « Donner accès à cette conversation » (lot B2), avec de vrais comptes et de vrais accès : une vraie note et une vraie
  // image d'Aline, lues par Bruno ; aucune carte ni réponse simulée. Le fil est celui d'Aline et Bruno (`id`).
  {
    const statutDe = (p, chemin, methode = "GET") =>
      p.evaluate(
        async ([chemin, methode]) => {
          const entetes = JSON.parse(document.getElementById("app").getAttribute("hx-headers"));
          return (await fetch(chemin, { method: methode, headers: entetes, redirect: "manual" })).status;
        },
        [chemin, methode],
      );
    const formulaire = (p, chemin, champs = {}) =>
      p.evaluate(
        async ([chemin, champs]) => {
          const entetes = JSON.parse(document.getElementById("app").getAttribute("hx-headers"));
          const r = await fetch(chemin, { method: "POST", headers: { ...entetes, "Content-Type": "application/x-www-form-urlencoded" }, body: new URLSearchParams(champs) });
          if (!r.ok) throw new Error(`${chemin} : ${r.status}`);
          return r.url;
        },
        [chemin, champs],
      );
    const nouvelleNote = async (titre, texte) => {
      const n = Number(/\/notes\/(\d+)/.exec(await formulaire(ordi, "/notes"))[1]);
      await formulaire(ordi, `/notes/${n}`, { title: titre, body_md: texte });
      return n;
    };
    const noteDonnee = await nouvelleNote("Programme du jeudi", "Le menu : couscous aux légumes");
    // Une vraie image, déposée comme depuis l'onglet Fichiers ; sa vignette est faite par le serveur.
    await ordi.goto(`${s.base}/e/perso/files`);
    const image = await ordi.screenshot({ type: "png", clip: { x: 0, y: 0, width: 96, height: 72 } });
    await ordi.locator("[data-upload-input]").first().setInputFiles([{ name: "plage.png", mimeType: "image/png", buffer: image }]);
    const lienImage = ordi.locator(".file-list a[href*='/files/']", { hasText: "plage.png" }).first();
    await lienImage.waitFor();
    const fichierDonne = Number(/\/files\/(\d+)/.exec(await lienImage.getAttribute("href"))[1]);
    // Le service de conversion ne tourne pas ici : la vignette (un vrai JPEG) est posée à côté du contenu, comme il le ferait.
    const cleStockage = spawnSync("python3", ["-I", "-c", "import sqlite3,sys; print(sqlite3.connect(sys.argv[1]).execute(sys.argv[2]).fetchone()[0])", `${s.dir}/dashu.db`, `SELECT storage_key FROM files WHERE id = ${fichierDonne}`], { encoding: "utf8" }).stdout.trim();
    const fichiersDuServeur = (d) => readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? fichiersDuServeur(`${d}/${e.name}`) : [`${d}/${e.name}`]));
    const contenu = fichiersDuServeur(`${s.dir}/fichiers`).find((f) => f.split("/").at(-1) === cleStockage);
    assert.ok(contenu, "le contenu de l'image est sur le disque");
    const jpeg = await ordi.screenshot({ type: "jpeg", clip: { x: 0, y: 0, width: 96, height: 72 } });
    for (const suffixe of ["thumb", "preview"]) writeFileSync(`${contenu.slice(0, contenu.length - extname(contenu).length)}.${suffixe}.jpg`, jpeg);
    sql(s.dir, `UPDATE files SET thumb = 1, preview = 1 WHERE id = ${fichierDonne};`);
    assert.equal(await statutDe(ordi, `/files/${fichierDonne}/thumb`), 200, "la vignette de l'image est lue par son auteur");

    // Bruno a déjà la conversation ouverte pendant le don. Son canal en direct peut être coupé (le serveur ne lui dit plus rien),
    // puis rouvert : `coupe` retient les messages du serveur, `canal` est le canal à fermer pour que la page se reconnecte.
    const requetes = [];
    bruno.on("request", (r) => requetes.push(new URL(r.url()).pathname));
    let coupe = false;
    let canal = null;
    await bruno.routeWebSocket(/\/messages\/api\/live/, (ws) => {
      const serveur = ws.connectToServer();
      canal = ws;
      ws.onMessage((m) => serveur.send(m));
      serveur.onMessage((m) => {
        if (!coupe) ws.send(m);
      });
    });
    await bruno.goto(`${s.base}/messages/${id}`);
    await bruno.locator("ol[data-messages] > li.msg-m").first().waitFor({ state: "attached" });

    // Avant l'envoi : la ligne, le bouton, sa phrase ; un toucher marque, un second retire.
    await ordi.goto(`${s.base}/messages/${id}`);
    const lienNote = `${s.base}/notes/${noteDonnee}`;
    const lienImageAdresse = `${s.base}/files/${fichierDonne}`;
    await champ.fill(`${lienNote} ${lienImageAdresse}`);
    const donner = ordi.getByRole("button", { name: "Donner accès à cette conversation" });
    await donner.nth(1).waitFor();
    assert.equal(await donner.count(), 2, "un bouton pour la note, un pour l'image");
    const dit = await ordi.locator(".msg-avertir").innerText();
    assert.match(dit, /Bruno ne peut pas ouvrir cette note/);
    assert.match(dit, /Bruno ne peut pas ouvrir ce fichier/);
    const phrases = await ordi.locator(".msg-donner-dit").allInnerTexts();
    assert.equal(phrases[0], "Chaque membre pourra la lire, avec ses changements à venir. Ses images et ses fichiers ne seront pas montrés.");
    assert.equal(phrases[1], "Chaque membre pourra le lire et le télécharger, avec ses changements à venir.");
    const marque = (b) => b.getAttribute("aria-pressed");
    assert.equal(await marque(donner.first()), "false", "rien n'est donné sans le geste");
    await donner.first().click();
    assert.equal(await marque(donner.first()), "true");
    await donner.first().click();
    assert.equal(await marque(donner.first()), "false", "un second toucher annule");
    await donner.first().click();
    await donner.nth(1).click();
    assert.deepEqual([await marque(donner.first()), await marque(donner.nth(1))], ["true", "true"]);
    // L'image quitte le champ : son choix tombe, et ne revient pas avec le lien.
    await champ.fill(lienNote);
    await ordi.locator(".msg-donner-bouton").nth(1).waitFor({ state: "detached" });
    await champ.fill(`${lienNote} ${lienImageAdresse}`);
    await donner.nth(1).waitFor();
    assert.deepEqual([await marque(donner.first()), await marque(donner.nth(1))], ["true", "false"], "le choix de l'élément retiré est tombé");
    await donner.nth(1).click();
    await vue(ordi, "donner-acces");

    // À l'envoi : le message, puis le don ; « Accès donné · Retirer » sous chaque carte, d'après la liste du serveur.
    await champ.press("Enter");
    await ordi.locator(".msg-acces").nth(1).waitFor();
    assert.deepEqual(await ordi.locator(".msg-acces").allInnerTexts(), ["Accès donné · Retirer", "Accès donné · Retirer"]);
    const donnes = (await api(ordi, "GET", `/conversations/${id}/access`)).given;
    assert.deepEqual(donnes.flatMap((g) => g.links).sort(), [`/files/${fichierDonne}`, `/notes/${noteDonnee}`].sort(), "le serveur a bien les deux accès");
    assert.equal(await ordi.locator(".msg-donfait").count(), 0, "aucun échec à dire");

    // Bruno, sans rien recharger : le message est arrivé, puis la rediffusion du don a ouvert ses cartes. Elles mènent aux pages de
    // lecture ; l'image du fil est la vignette de l'accès, jamais l'original ni la vignette d'un espace.
    const carteNote = bruno.locator("a.msg-carte-note").last();
    const carteImage = bruno.locator("a.msg-carte-file").last();
    await carteImage.waitFor();
    assert.equal(await carteNote.getAttribute("href"), `/messages/acces/notes/${noteDonnee}`);
    assert.equal(await carteImage.getAttribute("href"), `/messages/acces/files/${fichierDonne}`);
    assert.equal(await carteNote.locator(".msg-carte-titre").innerText(), "Programme du jeudi");
    await bruno.waitForFunction(() => [...document.querySelectorAll("img.msg-carte-image")].some((i) => i.complete && i.naturalWidth > 0), null, { timeout: 15000 });
    assert.ok(requetes.includes(`/messages/acces/files/${fichierDonne}/image`), "l'image du fil est la vignette de l'accès");
    assert.ok(!requetes.some((p) => p === `/files/${fichierDonne}/thumb` || p.endsWith("/raw")), `ni l'original ni la vignette d'un espace (${requetes.filter((p) => /files/.test(p))})`);
    assert.equal(await statutDe(bruno, `/notes/${noteDonnee}`), 404, "la page ordinaire reste fermée à Bruno");
    assert.equal(await statutDe(bruno, `/messages/acces/notes/${noteDonnee}/messages`), 404, "le nombre de messages n'est pas pour lui");

    // La page de lecture : le texte, rien d'autre que ce que l'accès permet, sur ordinateur et au téléphone.
    await carteNote.click();
    await bruno.waitForURL(/\/messages\/acces\/notes\/\d+$/);
    assert.equal(await bruno.locator("h1").first().innerText(), "Programme du jeudi");
    assert.match(await bruno.locator(".file-preview-doc").innerText(), /couscous aux légumes/);
    const sansAction = (n, f) =>
      bruno.evaluate(
        ([n, f]) => [`a[href="/notes/${n}"]`, `[href^="/notes/${n}/"]`, `[action^="/notes/${n}"]`, `a[href="/files/${f}"]`, `[href^="/files/${f}/"]`, `[action^="/files/${f}"]`, "[data-edit-toggle]"].filter((c) => document.querySelector(c)),
        [n, f],
      );
    assert.deepEqual(await sansAction(noteDonnee, fichierDonne), [], "aucune action ni adresse de la page ordinaire");
    await vue(bruno, "acces-note");
    await bruno.goto(`${s.base}/messages/acces/files/${fichierDonne}`);
    await bruno.locator(".file-preview img").waitFor();
    assert.ok(await bruno.locator(".file-preview img").evaluate((i) => i.complete && i.naturalWidth > 0), "l'image s'ouvre en grand");
    assert.equal(await bruno.locator("a[download]").getAttribute("href"), `/messages/acces/files/${fichierDonne}/download`);
    assert.deepEqual(await sansAction(noteDonnee, fichierDonne), []);
    await vue(bruno, "acces-fichier");
    const tel9 = await entrer(BRUNO, { viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });
    for (const adresse of [`/messages/acces/notes/${noteDonnee}`, `/messages/acces/files/${fichierDonne}`]) {
      await tel9.goto(`${s.base}${adresse}`);
      await tel9.locator("h1").first().waitFor();
      assert.ok(await tel9.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `${adresse} : pas de défilement de côté au téléphone`);
      await vue(tel9, adresse.includes("/notes/") ? "acces-note" : "acces-fichier");
    }
    await tel9.context().close();

    // Sur la page d'Aline : « Accès donné dans 1 message · Tout retirer », rien pour qui n'y a pas droit.
    await ordi.goto(`${s.base}/notes/${noteDonnee}`);
    await ordi.locator("form.acces-ouvert").waitFor({ state: "visible" });
    assert.equal((await ordi.locator("form.acces-ouvert").innerText()).replace(/\s+/g, " "), "Accès donné dans 1 message · Tout retirer");

    // Retirer, sous la carte, pendant que le canal de Bruno est coupé : sa carte reste ouverte, puis se ferme sans recharger dès que
    // le canal revient (la conversation est relue, les cartes redemandées) ; la page répond 404.
    await bruno.goto(`${s.base}/messages/${id}`);
    await bruno.locator('a.msg-carte-note[href^="/messages/acces/"]').waitFor();
    coupe = true;
    await ordi.goto(`${s.base}/messages/${id}`);
    const sousNote = ordi.locator(".msg-acces-bloc", { has: ordi.locator("a.msg-carte-note") }).last();
    await sousNote.getByRole("button", { name: /Retirer/ }).click();
    await ordi.locator(".msg-acces").nth(1).waitFor({ state: "detached" });
    assert.equal(await ordi.locator(".msg-acces").count(), 1, "il reste l'accès à l'image");
    await attendre(1500);
    assert.ok(await bruno.locator('a.msg-carte-note[href^="/messages/acces/"]').count(), "canal coupé : Bruno n'a rien su du retrait");
    coupe = false;
    await canal.close();
    await bruno.waitForFunction(() => !document.querySelector('a.msg-carte-note[href^="/messages/acces/"]'), null, { timeout: 30000 });
    assert.ok((await bruno.locator(".msg-carte-refus", { hasText: "Tu ne peux pas ouvrir cette note" }).count()) > 0, "la carte se ferme chez Bruno au retour du canal, sans recharger");
    assert.equal(await statutDe(bruno, `/messages/acces/notes/${noteDonnee}`), 404, "retiré : 404");
    assert.equal(await statutDe(bruno, `/messages/acces/files/${fichierDonne}`), 200, "l'autre accès tient");
    await ordi.goto(`${s.base}/notes/${noteDonnee}`);
    await attendre(800);
    assert.equal(await ordi.locator("form.acces-ouvert").isVisible(), false, "rien à 0 message");

    // « Tout retirer » sur la page du fichier.
    await ordi.goto(`${s.base}/files/${fichierDonne}`);
    await ordi.locator("form.acces-ouvert").waitFor({ state: "visible" });
    assert.equal((await ordi.locator("form.acces-ouvert").innerText()).replace(/\s+/g, " "), "Accès donné dans 1 message · Tout retirer");
    ordi.once("dialog", (d) => d.accept());
    await ordi.locator("form.acces-ouvert button").click();
    await ordi.waitForURL(/\/files\/\d+$/);
    await attendre(800);
    assert.equal(await ordi.locator("form.acces-ouvert").isVisible(), false);
    assert.equal(await statutDe(bruno, `/messages/acces/files/${fichierDonne}`), 404, "tout retiré : 404");

    // Un don qui échoue se dit sur le message, avec « Réessayer » ; jamais « Accès donné ». La note est mise à la corbeille
    // entre le choix et l'envoi : le serveur refuse vraiment, puis accepte quand elle est restaurée.
    const noteTardive = await nouvelleNote("À donner trop tard", "texte");
    await ordi.goto(`${s.base}/messages/${id}`);
    await champ.fill(`${s.base}/notes/${noteTardive}`);
    await donner.first().waitFor();
    await donner.first().click();
    await formulaire(ordi, `/notes/${noteTardive}/delete`, { next: "/notes" });
    await champ.press("Enter");
    const rate = ordi.locator("li.msg-m", { has: ordi.locator(".msg-donfait") });
    await rate.waitFor();
    assert.match(await rate.locator(".msg-donfait").innerText(), /L'accès à cette note n'a pas pu être donné\./);
    assert.equal(await rate.locator(".msg-acces").count(), 0, "jamais « Accès donné » sur un échec");
    await vue(ordi, "acces-echec");
    await formulaire(ordi, `/settings/trash/note/${noteTardive}/restore`);
    await rate.getByRole("button", { name: "Réessayer" }).click();
    await ordi.locator(".msg-donfait").waitFor({ state: "detached" });
    await ordi.locator(".msg-acces").first().waitFor();
    assert.equal(await ordi.locator(".msg-acces").count(), 1, "après « Réessayer », l'accès est donné et lu sur la liste du serveur");

    // La réponse du don se perd alors que le serveur l'a fait : l'écran dit « pas confirmé », ne le rejoue pas seul, et un retrait
    // suivi d'un rechargement le laisse fermé.
    const noteSansReponse = await nouvelleNote("Don sans réponse", "texte");
    let appels = 0;
    await ordi.route(/\/messages\/api\/messages\/\d+\/access$/, async (route) => {
      appels++;
      await route.fetch();
      await route.abort();
    });
    await champ.fill(`${s.base}/notes/${noteSansReponse}`);
    await donner.first().waitFor();
    await donner.first().click();
    await champ.press("Enter");
    const perdu = ordi.locator("li.msg-m", { has: ordi.locator(`a[href="/notes/${noteSansReponse}"]`) });
    await perdu.locator(".msg-acces").waitFor();
    await ordi.unroute(/\/messages\/api\/messages\/\d+\/access$/);
    await attendre(1500);
    assert.equal(appels, 1, "un don sans réponse ne repart pas seul");
    assert.equal(await perdu.locator(".msg-donfait").count(), 0, "la liste du serveur le confirme : pas « Accès donné » et « pas confirmé » ensemble");
    await perdu.getByRole("button", { name: /Retirer/ }).click();
    await perdu.locator(".msg-acces").waitFor({ state: "detached" });
    assert.equal(await perdu.locator(".msg-donfait").count(), 0, "le retrait emporte le don resté sans réponse");
    await ordi.goto(`${s.base}/messages/${id}`);
    await ordi.locator(`a[href="/notes/${noteSansReponse}"]`).waitFor();
    await attendre(1500);
    assert.equal(await perdu.locator(".msg-acces, .msg-donfait").count(), 0, "après rechargement, l'accès reste fermé");
    assert.equal(await statutDe(bruno, `/messages/acces/notes/${noteSansReponse}`), 404, "fermé pour Bruno");
    assert.equal(appels, 1, "aucun don rejoué au rechargement");

    // Un don en modifiant un message : le bouton marque, la modification part, puis l'accès.
    const noteModifiee = await nouvelleNote("Ajoutée en corrigeant", "texte");
    await ecrire(ordi, "À corriger");
    await ordi.goto(`${s.base}/messages/${id}`);
    // Les cartes arrivent et redessinent le fil : un toucher perdu dans ce redessin est refait.
    await ordi.locator("li.msg-m", { hasText: "À corriger" }).last().waitFor();
    await attendre(1500);
    for (let i = 0; i < 6 && !(await actions.isVisible()); i++) {
      await ordi.evaluate(() => [...document.querySelectorAll('.msg-plus[aria-label^="Actions sur ton message"]')].at(-1).click());
      await attendre(500);
    }
    if (!(await actions.isVisible())) {
      const etat = await ordi.evaluate(() => ({
        plus: [...document.querySelectorAll(".msg-plus")].slice(-3).map((e) => e.getAttribute("aria-label")),
        ouvert: document.querySelector("dialog[data-actions]").open,
        lis: document.querySelectorAll("ol[data-messages] > li").length,
        fin: document.querySelector("ol[data-messages]").lastElementChild?.textContent.slice(0, 80),
        champ: document.querySelector(".msg-saisie textarea").value.slice(0, 60),
      }));
      console.error(`diagnostic Modifier : ${JSON.stringify(etat)}`);
    }
    await actions.waitFor({ state: "visible" });
    await actions.getByRole("button", { name: "Modifier", exact: true }).click();
    await champ.fill(`À corriger ${s.base}/notes/${noteModifiee}`);
    await donner.first().waitFor();
    await donner.first().click();
    assert.equal(await marque(donner.first()), "true");
    await champ.press("Enter");
    const corrige = ordi.locator("li.msg-m", { has: ordi.locator(`a[href="/notes/${noteModifiee}"]`) });
    await corrige.locator(".msg-acces").waitFor();
    assert.equal(await champ.inputValue(), "", "le champ est vide");
    assert.equal(await ordi.locator(".msg-donner-bouton").count(), 0, "le choix n'est pas passé au brouillon");
    assert.equal(await statutDe(bruno, `/messages/acces/notes/${noteModifiee}`), 200, "Bruno lit la note ajoutée en modifiant");

    // Le bouton perd sa coche quand le choix est vidé : le brouillon et le message modifié ont ici le même lien.
    const ouvrirModifier = async () => {
      await attendre(1500);
      for (let i = 0; i < 6 && !(await actions.isVisible()); i++) {
        await ordi.evaluate(() => [...document.querySelectorAll('.msg-plus[aria-label^="Actions sur ton message"]')].at(-1).click());
        await attendre(500);
      }
      await actions.waitFor({ state: "visible" });
      await actions.getByRole("button", { name: "Modifier", exact: true }).click();
    };
    const noteMemeLien = await nouvelleNote("Même lien", "texte");
    const lienMeme = `${s.base}/notes/${noteMemeLien}`;
    await ecrire(ordi, `À reprendre ${lienMeme}`);
    await ordi.goto(`${s.base}/messages/${id}`);
    await ordi.locator("li.msg-m", { hasText: "À reprendre" }).last().waitFor();
    await champ.fill(lienMeme);
    await donner.first().waitFor();
    await donner.first().click();
    assert.equal(await marque(donner.first()), "true");
    await ouvrirModifier();
    assert.match(await champ.inputValue(), /^À reprendre /);
    assert.equal(await marque(donner.first()), "false", "le choix du brouillon ne passe pas au message modifié, coche comprise");
    await ordi.click("[data-cite-fermer]");
    assert.equal(await champ.inputValue(), lienMeme, "le brouillon revient");
    await champ.fill("");

    // Un envoi relu du stockage (page rouverte) repart seul, mais ne redonne jamais l'accès tout seul : « pas confirmé » et « Réessayer ».
    const noteRelue = await nouvelleNote("Envoi relu", "texte");
    let postsAcces = 0;
    await ordi.route("**/messages/api/conversations/*/messages", (route) => (route.request().method() === "POST" ? route.abort() : route.continue()));
    await ordi.route(/\/messages\/api\/messages\/\d+\/access$/, (route) => {
      postsAcces++;
      return route.continue();
    });
    await champ.fill(`${s.base}/notes/${noteRelue}`);
    await donner.first().waitFor();
    await donner.first().click();
    await champ.press("Enter");
    await ordi.locator(".msg-attente .msg-erreur").waitFor();
    await ordi.unroute("**/messages/api/conversations/*/messages");
    // Une lecture du fil partie avant l'envoi et revenue après lui : le message envoyé reste à l'écran.
    await ordi.route(/\/messages\/api\/conversations\/\d+$/, async (route) => {
      const reponse = await route.fetch();
      await attendre(1000);
      await route.fulfill({ response: reponse });
    });
    await ordi.reload();
    const relu = ordi.locator("li.msg-m", { has: ordi.locator(`a[href="/notes/${noteRelue}"]`) });
    await relu.locator(".msg-donfait").waitFor({ timeout: 10000 }).catch(async (erreur) => {
      const etat = await ordi.evaluate(() => ({
        lis: [...document.querySelectorAll("ol[data-messages] > li")].slice(-3).map((e) => e.textContent.slice(0, 160)),
        attente: document.querySelector(".msg-attente")?.textContent.slice(0, 300),
        reserves: Object.entries(sessionStorage).filter(([k]) => k.startsWith("survol-messages-")).map(([k, v]) => `${k} ${v.slice(0, 400)}`),
      }));
      console.error(`diagnostic envoi relu (note ${noteRelue}, ${postsAcces} don) : ${JSON.stringify(etat)}`);
      throw erreur;
    });
    assert.match(await relu.locator(".msg-donfait").innerText(), /L'accès à cette note n'est pas confirmé\./);
    await attendre(1500);
    await ordi.unroute(/\/messages\/api\/conversations\/\d+$/);
    assert.equal(postsAcces, 0, "aucun don refait tout seul");
    assert.equal(await statutDe(bruno, `/messages/acces/notes/${noteRelue}`), 404, "fermé pour Bruno");
    await relu.getByRole("button", { name: "Réessayer" }).click();
    await relu.locator(".msg-acces").waitFor();
    assert.equal(postsAcces, 1, "« Réessayer » donne l'accès, une fois");
    assert.equal(await statutDe(bruno, `/messages/acces/notes/${noteRelue}`), 200, "Bruno lit la note");
    await ordi.unroute(/\/messages\/api\/messages\/\d+\/access$/);
  }

  // Défaut 12 : une conversation bloquée dit comment débloquer, et le lien mène à la liste des personnes bloquées.
  await ordi.goto(`${s.base}/bloquer/${bruno2.id}`);
  await ordi.getByRole("button", { name: "Bloquer", exact: true }).click();
  await ordi.waitForURL(/\/settings\/signalements/);
  await ordi.goto(`${s.base}/messages/${id}`);
  const debloquer = ordi.locator("[data-ferme] a");
  await debloquer.waitFor();
  assert.equal(await debloquer.innerText(), "Débloquer");
  await debloquer.click();
  await ordi.waitForURL(/\/settings\/signalements/);
  assert.ok(await ordi.getByRole("button", { name: /Débloquer/ }).first().isVisible(), "la page mène au bouton Débloquer");

  assert.deepEqual(erreurs, []);
  console.log("messages-ecran : OK");
} finally {
  await s.arreter();
}
