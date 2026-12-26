// Audit d'accessibilité de Survol : axe-core (WCAG 2.1 A et AA) sur les écrans principaux et sur les écrans ouverts
// (menus « … », Partager, Membres avec bilan d'invitation, lecture seule, Aide, compte neuf), en clair et en sombre,
// à 1280 et 390 px ; les six thèmes dans les deux modes sur trois écrans ; un contrôle du clavier (Tab) sur chaque
// écran ; l'ouverture et la fermeture des menus et feuilles au clavier (Échap rend le focus, piège à focus de la
// fenêtre modale) ; la touche N sous une fenêtre ouverte. Rien n'est ajouté aux dépendances : axe-core et
// playwright-core se prennent hors du dépôt.
//
//   AXE_JS=/chemin/axe.min.js PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core \
//     node tests/js/accessibilite.mjs [binaire dashu, par défaut target/debug/dashu]
//
// Le script lance lui-même une base jetable (dossier temporaire), le service mémoire sur 127.0.0.1:3100 et dashu
// sur 127.0.0.1:3917 (static/ du dépôt), remplit le compte avec les données de la démo (src/demo/fixtures.json) par l'API, audite,
// puis arrête tout. Chromium : CHROMIUM (défaut /usr/bin/chromium-headless-shell). Sortie : une ligne AXE par
// règle violée, CLAVIER par écran, OUVERTURE par menu ou feuille, et le total ; code de sortie 1 si une violation
// serious ou critical reste, ou si une OUVERTURE ou la touche N échoue.
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { sql } from "./graines.mjs";

const BIN = resolve(process.argv[2] || "target/debug/dashu");
const AXE = readFileSync(process.env.AXE_JS || "axe.min.js", "utf8");
const { chromium } = await import(
  process.env.PLAYWRIGHT_CORE ? pathToFileURL(join(process.env.PLAYWRIGHT_CORE, "index.mjs")).href : "playwright-core"
);
const CAPTURES = process.env.CAPTURES; // dossier : une capture par écran et par thème si renseigné
const SEUL = process.env.ECRANS?.split(","); // ne garder que ces écrans (essais)
const PORT = 3917;
const BASE = `http://127.0.0.1:${PORT}`;
const EMAIL = "camille@demo.invalid";
const SACHA = "sacha@demo.invalid"; // membre de l'espace partagé (lecture seule)
const NEUF = "neuf@demo.invalid"; // compte jamais ouvert : premier écran
const MDP = "mot-de-passe-de-test-12";
const API = "jeton-de-test-" + "x".repeat(40);
const dir = mkdtempSync(join(tmpdir(), "dashu-a11y-"));
const enfants = [];
const arreter = () => enfants.forEach((e) => e.kill());
process.on("exit", arreter);

const env = {
  ...process.env,
  SESSION_SECRET: "s".repeat(64),
  ALLOWED_EMAILS: `${EMAIL},${SACHA},${NEUF}`,
  DASHU_STATIC_DIR: resolve("static"),
  BASE_URL: BASE,
  BIND_ADDR: `127.0.0.1:${PORT}`,
  DATABASE_URL: `sqlite://${dir}/dashu.db?mode=rwc`,
  FILES_DIR: `${dir}/fichiers`,
  API_TOKEN: API,
  API_USER_EMAIL: EMAIL,
  MEMOIRE_URL: "http://127.0.0.1:3100",
};
const memoire = {
  ...process.env,
  DATABASE_URL: `sqlite://${dir}/memoire.db?mode=rwc`,
  MEMOIRE_VAULT: `${dir}/vault`,
  MEMOIRE_RUNS: `${dir}/runs`,
};
mkdirSync(`${dir}/fichiers`);
mkdirSync(`${dir}/runs`);
const attendre = (ms) => new Promise((r) => setTimeout(r, ms));
async function pret(url) {
  for (let i = 0; i < 120; i++) {
    try {
      if ((await fetch(url)).status < 500) return;
    } catch {}
    await attendre(500);
  }
  throw new Error(`${url} ne répond pas`);
}

// --- Mémoire : quelques notes liées entre elles (le graphe en a besoin), un jeton, puis le service. ---
const notes = {
  "user/remi": ["Qui est Rémi", "Étudiant en BTS SIO, aime les outils sobres. Voir [[projet-dashu]] et [[decision-sobriete]]."],
  "project/projet-dashu": ["Projet dashu", "Tableau de bord personnel. Suit [[decision-sobriete]], utilise [[remi]]."],
  "decision/decision-sobriete": ["Sobriété", "Pas de dépendance pour quelques lignes. Lié à [[projet-dashu]]."],
  "reference/outil-axe": ["Outil axe", "Audit d'accessibilité WCAG. Voir [[projet-dashu]]."],
  "feedback/relire-les-captures": ["Relire les captures", "Une capture se relit à l'œil. [[outil-axe]]"],
};
for (const [chemin, [titre, corps]] of Object.entries(notes)) {
  const [type, slug] = chemin.split("/");
  mkdirSync(`${dir}/vault/${type}`, { recursive: true });
  writeFileSync(`${dir}/vault/${type}/${slug}.md`, `---\ntype: ${type}\ndescription: ${titre}\ntags:\n  - essai\n---\n# ${titre}\n\n${corps}\n`);
}
const cli = (args, entree = "", e = env) => {
  const r = spawnSync(BIN, args, { env: e, input: entree, encoding: "utf8" });
  if (r.status !== 0) throw new Error(`${args.join(" ")} : ${r.stderr}`);
  return r.stdout;
};
cli(["memoire", "reindexer"], "", memoire);
const jeton = cli(["memoire", "jeton", "creer", "audit", "ecriture"], "", memoire).match(/mem_[0-9a-f]+/)[0];
env.MEMOIRE_TOKEN = jeton;
enfants.push(spawn(BIN, ["memoire"], { env: memoire, stdio: "ignore" }));
for (const e of [EMAIL, SACHA, NEUF]) cli(["set-password", e], MDP + "\n");
cli(["tools", "grant", EMAIL, "memoire"]); // outil réservé : sans cela /memoire répond 404
enfants.push(spawn(BIN, [], { env, stdio: "ignore" }));
await pret(`${BASE}/health`);
await attendre(1500);

// --- Données : les fixtures de la démo, par l'API JSON. ---
const fx = JSON.parse(readFileSync(new URL("../../src/demo/fixtures.json", import.meta.url), "utf8"));
const api = async (methode, chemin, corps, brut) => {
  const r = await fetch(`${BASE}/api/v1${chemin}`, {
    method: methode,
    headers: { authorization: `Bearer ${API}`, "content-type": brut ? "application/octet-stream" : "application/json" },
    body: brut ?? (corps === undefined ? undefined : JSON.stringify(corps)),
  });
  if (!r.ok) throw new Error(`${methode} ${chemin} : ${r.status} ${await r.text()}`);
  return r.status === 204 ? null : r.json();
};
const jour = (d) => new Date(Date.now() + d * 864e5).toISOString().slice(0, 10);
// Tous les outils ouverts dans chaque espace (Outils, Mémoire) : sinon ces écrans renvoient au dashboard.
for (const e of fx.spaces) await api("PUT", `/spaces/${e.slug}/tools`, { tools: { notes: true, calendar: true, files: true, tools: true, memoire: true } });
const dossiers = {};
for (const d of fx.folders) {
  const c = await api("POST", "/folders", d.parent ? { name: d.name, parent: dossiers[d.parent] } : { name: d.name, space: d.space });
  dossiers[d.key] = c.id;
}
const ids = [];
for (const n of fx.notes) {
  const c = await api("POST", "/notes", { title: n.title, body_md: n.body_md, space: n.space, tags: n.tags });
  ids.push(c.id);
  const m = {};
  if (n.pinned) m.pinned = true;
  if (n.folder) m.folder = dossiers[n.folder];
  if (Object.keys(m).length) await api("PATCH", `/notes/${c.id}`, m);
}
for (const t of fx.tasks) {
  const c = await api("POST", "/tasks", { title: t.title, space: t.space, due_date: jour(t.days), ...(t.priority && { priority: t.priority }), ...(t.time && { due_time: t.time }) });
  if (t.done || t.doing) await api("PATCH", `/tasks/${c.id}`, { status: t.done ? "done" : "doing" });
}
for (const e of fx.events) {
  await api("POST", "/events", { title: e.title, date: jour(e.days), start: e.start, end: e.end, all_day: e.all_day, location: e.location, space: e.space });
}
for (const f of fx.files.filter((f) => f.kind === "text" || f.name.endsWith(".txt") || f.name.endsWith(".md")).slice(0, 4)) {
  const octets = Buffer.from(f.text || f.lines?.join("\n") || "contenu d'essai");
  const e = await api("POST", "/files/uploads", { name: f.name, size: octets.length, ...(f.folder ? { folder: dossiers[f.folder] } : { space: f.space }) });
  await api("PUT", `/files/uploads/${e.upload}?offset=0`, undefined, octets);
}

// --- Données de plus : une note de l'espace École partagée en lecture seule avec Sacha, un fichier, un dossier. ---
const lire = (requete) => {
  const r = spawnSync("python3", ["-I", "-c", "import sqlite3,sys; print(sqlite3.connect(sys.argv[1]).execute(sys.argv[2]).fetchone()[0])", `${dir}/dashu.db`, requete], { encoding: "utf8" });
  if (r.status !== 0) throw new Error(`lire : ${r.stderr}`);
  return r.stdout.trim();
};
const noteLS = (await api("POST", "/notes", { title: "Consignes du stage", body_md: "Arriver à 9 h.\n\nPrévenir en cas d'absence.", space: "ecole" })).id;
sql(dir, `INSERT INTO space_members (space_id, user_id, slug, position, joined_at)
  SELECT n.space_id, u.id, 'commun', 100, 0 FROM notes n, users u WHERE n.id = ${noteLS} AND u.email = '${SACHA}';
  UPDATE notes SET lecture_seule = 1 WHERE id = ${noteLS};
  UPDATE users SET first_name = 'Sacha', last_name = 'Essai', username = 'sacha.essai', launch_screen = 0, visite_vue_le = 1 WHERE email = '${SACHA}';`);
const espaceEcole = lire(`SELECT n.space_id FROM notes n WHERE n.id = ${noteLS}`);
let fichier = null;
for (const e of fx.spaces) {
  const l = await api("GET", `/files?space=${e.slug}`).catch(() => []);
  if (l[0]) { fichier = l[0].id; break; }
}
if (!fichier) throw new Error("aucun fichier de démonstration");
const dossier = Object.values(dossiers)[0];

// --- Écrans. « sans » : écran sans session ; « compte » : autre compte ; « avant » : gestes avant l'audit. ---
const visible = (page, sel) => page.locator(sel).locator("visible=true").first();
const cliquer = async (page, sel) => void (await visible(page, sel).click({ timeout: 4000 }));
// Menu ou feuille ouverts par leur bouton : bureau (menu popover) ou téléphone (feuille).
const ouvrirMenu = (bureau, tel) => async (page, largeur) => cliquer(page, largeur > 600 ? bureau : tel);
const ECRANS = [
  ["connexion", "/login", { sans: true }],
  ["dashboard", "/"],
  ["taches", "/tasks"],
  ["notes", "/files?type=notes"],
  ["editeur", `/notes/${ids[0]}`],
  ["agenda", "/calendar"],
  ["fichiers", "/files"],
  ["outils", "/tools"],
  ["plus", "/plus"],
  ["reglages-compte", "/settings/compte"],
  ["reglages-apparence", "/settings/apparence"],
  ["reglages-barre", "/settings/barre"],
  ["fichier", "/files/1"],
  ["memoire", "/memoire"],
  ["memoire-note", "/memoire/n/projet-dashu"],
  ["graphe", "/memoire/graphe"],
  // Écrans de la refonte (décembre 2026).
  ["fichiers-racine", "/e/ecole/files?dossier=espace"],
  ["fichiers-dossier", `/files?dossier=${dossier}`],
  ["fichier-ouvert", `/files/${fichier}`],
  ["fichiers-menu", "/e/ecole/files?dossier=espace", { avant: ouvrirMenu("button.icon-btn[popovertarget^=pm-actions]", "[data-sheet-open=sheet-fichiers]") }],
  ["fichier-partager", `/files/${fichier}`, { avant: ouvrirMenu("button[popovertarget=pm-share]", "[data-sheet-open=sheet-fichier]") }],
  ["note-menu", `/notes/${ids[0]}`, { avant: ouvrirMenu("button[popovertarget=pm-note-download]", "[data-sheet-open=sheet-note]") }],
  ["note-lecture-seule-autrice", `/e/ecole/notes/${noteLS}`, { avant: ouvrirMenu("button[popovertarget=pm-verrou]", "[data-sheet-open=sheet-note]") }],
  ["note-lecture-seule-membre", `/e/commun/notes/${noteLS}`, { compte: "sacha" }],
  ["personnaliser", "/settings"],
  ["membres", `/settings/spaces/${espaceEcole}/members`],
  ["membres-bilan", `/settings/spaces/${espaceEcole}/members`, { avant: async (page) => {
    // Une liste : seul un bilan de plusieurs lignes reste sur la page (une adresse seule rend un message à l'Accueil).
    await page.fill("input[name=nom]", "BTS SIO 2", { timeout: 800 }).catch(() => {});
    await page.fill("textarea[name=membre]", "a@inconnu.invalid\nb@inconnu.invalid");
    await page.click("#inviter button[type=submit]");
    await page.waitForSelector("#invite-bilan", { timeout: 4000 });
  } }],
  ["aide", "/aide", { avant: (page) => cliquer(page, "summary") }],
  ["compte-neuf-arrivee", "/", { compte: "neuf", brut: true }],
  ["compte-neuf-accueil", "/", { compte: "neuf", avant: async (page) => {
    await page.fill("input[name=first_name]", "Nina", { timeout: 2000 }).catch(() => {});
    await page.click("button:has-text('Continuer')", { timeout: 2000 }).catch(() => {});
    await attendre(1200);
  } }],
].filter(([nom]) => !SEUL || SEUL.includes(nom));
// Trois écrans pour la matrice des six thèmes.
const TROIS = [["accueil", "/"], ["fichiers", "/e/ecole/files?dossier=espace"], ["note", `/notes/${ids[0]}`]];
const THEMES = ["atelier", "nuit", "foret", "prune", "peche", "lagon"];

const nav = await chromium.launch({
  executablePath: process.env.CHROMIUM || "/usr/bin/chromium-headless-shell",
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
});
const sessions = {};
async function contexte(theme, largeur, sans, compte = "camille", brut = false, tactile = false) {
  const opts = { viewport: { width: largeur, height: largeur > 600 ? 900 : 844 }, colorScheme: theme, bypassCSP: true, ...(tactile && { isMobile: true, hasTouch: true }) };
  if (sans) return nav.newContext(opts);
  // Une connexion par thème et par compte (la connexion est limitée en débit) ; le même état sert aux deux largeurs.
  const cle = `${compte}-${theme}`;
  if (!sessions[cle]) {
    const c = await nav.newContext(opts);
    const p = await c.newPage();
    await p.goto(`${BASE}/login`);
    await p.fill("input[name=email]", { camille: EMAIL, sacha: SACHA, neuf: NEUF }[compte]);
    await p.fill("input[name=password]", MDP);
    await Promise.all([p.waitForNavigation(), p.click("button[type=submit]")]);
    // « Pour commencer » occupe le haut de l'Accueil d'un compte neuf : on le ferme, comme le ferait quelqu'un d'habitué.
    if (compte === "camille") await p.click("form[action='/visite'] button", { timeout: 5000 }).catch(() => {});
    await attendre(500);
    sessions[cle] = await c.storageState();
    await c.close();
  }
  return nav.newContext({ ...opts, storageState: sessions[cle] });
}

let total = 0;
let graves = 0;
let echecs = 0;
const bilan = {};
async function auditer(page, cle) {
  // Les animations d'entrée (le rail du jour, 200 ms) finies : axe mesure sinon un texte à moitié fondu.
  await page.evaluate(() => Promise.all(document.getAnimations().filter((a) => a.effect?.getComputedTiming().iterations !== Infinity).map((a) => a.finished.catch(() => {}))));
  await page.addScriptTag({ content: AXE });
  const r = await page.evaluate(() => axe.run(document, { runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"] } }));
  bilan[cle] = r.violations.map((v) => `${v.id}:${v.impact}:${v.nodes.length}`);
  for (const v of r.violations) {
    total += v.nodes.length;
    if (v.impact === "serious" || v.impact === "critical") graves += v.nodes.length;
    const ex = v.nodes.slice(0, 3).map((n) => {
      const d = n.any.concat(n.all).find((c) => c.data?.contrastRatio)?.data;
      return `${n.target.join(" ")}${d ? ` ${d.fgColor}/${d.bgColor} ${d.contrastRatio}:1` : ""}`;
    });
    console.log(`AXE ${cle} ${v.id} (${v.impact}) x${v.nodes.length} : ${ex.join(" | ")}`);
  }
}

for (const theme of ["light", "dark"]) {
  for (const largeur of [1280, 390]) {
    for (const [nom, chemin, o = {}] of ECRANS) {
      const ctx = await contexte(theme, largeur, o.sans, o.compte, o.brut);
      const page = await ctx.newPage();
      await page.goto(`${BASE}${chemin}`, { waitUntil: "load" });
      await page.evaluate(() => document.fonts.ready);
      await attendre(nom === "graphe" ? 2500 : 500);
      try {
        await o.avant?.(page, largeur);
      } catch (e) {
        console.log(`GESTE ${nom} ${theme} ${largeur} : ECHEC ${String(e).split("\n")[0].slice(0, 160)}`);
        echecs++;
      }
      await attendre(400);
      const cle = `${nom} ${theme} ${largeur}`;
      // Le bon écran est bien là (une page d'erreur ne montrerait aucune violation).
      if (theme === "light" && largeur === 1280) console.log(`PAGE ${nom} : ${page.url().replace(BASE, "")} · ${(await page.locator("h1").first().innerText({ timeout: 1500 }).catch(() => "(sans h1)")).replace(/\s+/g, " ").slice(0, 60)}`);
      await auditer(page, cle);
      if (theme === "light" && largeur === 1280) {
        // Clavier : Tab jusqu'à 80 fois ; chaque arrêt doit montrer un focus, la fin de page doit être atteinte.
        // Sans transition : sinon le style lu juste après blur() est celui du focus qui s'efface (faux « sans focus »).
        await page.addStyleTag({ content: "*,*::before,*::after{transition:none!important}" });
        const sansFocus = [];
        let arrets = 0;
        for (let i = 0; i < 80; i++) {
          await page.keyboard.press("Tab");
          const e = await page.evaluate(() => {
            const el = document.activeElement;
            if (!el || el === document.body) return null;
            // Le focus d'une tuile se voit sur la tuile (`.tuile:has(:focus-visible)`) : on lit aussi deux niveaux au-dessus.
            const s = () =>
              [el, el.parentElement, el.parentElement?.parentElement]
                .map((e) => {
                  const c = e && getComputedStyle(e);
                  return c && `${c.outlineStyle} ${c.outlineWidth} ${c.outlineColor} ${c.boxShadow} ${c.borderColor} ${c.backgroundColor}`;
                })
                .join("|");
            const avec = s();
            if (el.closest(".ProseMirror,.cm-editor,canvas,input[type=date],input[type=time]")) return { nom: el.tagName, visible: true };
            el.blur();
            const sans = s();
            el.focus();
            const nom = (el.getAttribute("aria-label") || el.textContent || el.name || el.tagName).trim().replace(/\s+/g, " ");
            return { nom: `${el.tagName.toLowerCase()} « ${nom.slice(0, 30)} »`, visible: avec !== sans };
          });
          if (!e) break;
          arrets++;
          if (!e.visible) sansFocus.push(e.nom);
        }
        console.log(`CLAVIER ${nom} arrets=${arrets} sans-focus=${sansFocus.length}${sansFocus.length ? " : " + [...new Set(sansFocus)].slice(0, 5).join(" ; ") : ""}`);
      }
      if (CAPTURES) {
        mkdirSync(CAPTURES, { recursive: true });
        await page.screenshot({ path: join(CAPTURES, `${nom}-${theme}-${largeur}.png`) });
      }
      await ctx.close();
    }
  }
}

// --- Les six thèmes, clair et sombre, 1280 et 390, sur trois écrans (le thème est un réglage du compte). ---
if (!SEUL || process.env.THEMES) {
  for (const palette of THEMES) {
    sql(dir, `UPDATE users SET palette = '${palette}' WHERE email = '${EMAIL}';`);
    for (const theme of ["light", "dark"]) {
      for (const largeur of [1280, 390]) {
        const ctx = await contexte(theme, largeur);
        for (const [nom, chemin] of TROIS) {
          const page = await ctx.newPage();
          await page.goto(`${BASE}${chemin}`, { waitUntil: "load" });
          await page.evaluate(() => document.fonts.ready);
          await attendre(500);
          const reel = await page.evaluate(() => document.documentElement.dataset.palette || "atelier");
          if (reel !== palette) { console.log(`THEME ${palette} ${nom} : ECHEC le thème affiché est « ${reel} »`); echecs++; }
          await auditer(page, `theme-${palette} ${nom} ${theme} ${largeur}`);
          if (CAPTURES) await page.screenshot({ path: join(CAPTURES, `theme-${palette}-${nom}-${theme}-${largeur}.png`) });
          await page.close();
        }
        await ctx.close();
      }
    }
  }
  sql(dir, `UPDATE users SET palette = 'atelier' WHERE email = '${EMAIL}';`);
}

// --- Ouvertures au clavier : bouton + Entrée ouvre, Tab entre, Échap ferme et rend le focus au bouton ; la fenêtre
// modale garde le focus ; la touche N ne crée rien tant qu'une fenêtre ou un menu est ouvert. ---
const OUVERTURES = [
  // [nom, chemin, bouton, largeur]
  ["menu-nouveau", "/e/ecole/files?dossier=espace", "[popovertarget=pm-nouveau]", 1280],
  ["menu-fichier", "/e/ecole/files?dossier=espace", "button.icon-btn[popovertarget^=pm-actions-file]", 1280],
  ["menu-note-liste", "/e/ecole/files?dossier=espace", "button.icon-btn[popovertarget=pm-actions-note]", 1280],
  ["partager", `/files/${fichier}`, "button[popovertarget=pm-share]", 1280],
  ["verrou-note", `/e/ecole/notes/${noteLS}`, "button[popovertarget=pm-verrou]", 1280],
  ["telecharger-note", `/notes/${ids[0]}`, "button[popovertarget=pm-note-download]", 1280],
  ["membres-fenetre", "/", ".isl-plus[popovertarget=picker]", 1280],
  ["nouvel-espace", "/", ".isl-plus[popovertarget=nouvel-espace]", 1280],
  ["barre-de-recherche", "/", null, 1280],
  ["feuille-fichiers", "/e/ecole/files?dossier=espace", "[data-sheet-open=sheet-fichiers]", 390],
  ["feuille-fichier", `/files/${fichier}`, "[data-sheet-open=sheet-fichier]", 390],
  ["feuille-note", `/notes/${ids[0]}`, "[data-sheet-open=sheet-note]", 390],
  ["feuille-espaces", "/", "[data-sheet-open=sheet-espaces]", 390],
  ["menu-fichier-tel", "/e/ecole/files?dossier=espace", "button.icon-btn[popovertarget^=pm-actions-file]", 390],
];
if (!SEUL || process.env.OUVERTURES) {
  for (const [nom, chemin, selecteur, largeur] of OUVERTURES) {
    const ctx = await contexte("light", largeur, false, "camille", false, largeur < 600);
    const page = await ctx.newPage();
    const ko = [];
    try {
      await page.goto(`${BASE}${chemin}`, { waitUntil: "load" });
      await page.evaluate(() => document.fonts.ready);
      await attendre(1800); // la page finit de se poser (rechargement de l'Accueil, éditeur) avant qu'on y mette le focus
      let cible;
      let modale = false;
      if (selecteur) {
        const bouton = visible(page, selecteur);
        if (!(await bouton.count())) throw new Error(`bouton introuvable (${selecteur})`);
        await bouton.focus();
        page.on("load", () => console.log(`  (${nom} : la page a été rechargée)`));
        if (!(await bouton.evaluate((b) => document.activeElement === b))) console.log(`  (${nom} : le focus n'est pas sur le bouton après focus())`);
        await bouton.evaluate((b) => b.setAttribute("data-essai-bouton", ""));
        cible = await bouton.evaluate((b) => b.getAttribute("popovertarget") || b.dataset.sheetOpen);
        await page.evaluate(() => {
          window.__j = [];
          document.addEventListener("click", (e) => __j.push(`click ${e.target.tagName} detail=${e.detail} prevented=${e.defaultPrevented}`));
          document.addEventListener("keydown", (e) => __j.push(`keydown ${e.key} prevented=${e.defaultPrevented} cible=${e.target.tagName}.${e.target.className}`));
        });
        await page.keyboard.press("Enter");
      } else {
        cible = "cmdbar";
        await page.keyboard.press("/");
      }
      const ouvert = () => page.evaluate((id) => {
        const e = document.getElementById(id);
        return !!e && (e.matches("dialog") ? e.open : e.matches(":popover-open"));
      }, cible);
      const suivi = [];
      for (const t of [100, 500, 1500]) {
        await attendre(t === 100 ? 100 : t === 500 ? 400 : 1000);
        suivi.push(`${t} ms : ${await page.evaluate(() => [...document.querySelectorAll(":popover-open")].map((e) => e.id).join(",") || "rien")}`);
      }
      if (!(await ouvert())) {
        let souris = "sans essai";
        if (selecteur) {
          await visible(page, selecteur).click().catch(() => {});
          await attendre(600);
          souris = await ouvert();
        }
        const bt = selecteur ? await visible(page, selecteur).evaluate((b) => `${b.outerHTML.slice(0, 160)} dans form=${b.closest("form")?.action} visible=${b.checkVisibility()} rect=${JSON.stringify(b.getBoundingClientRect())}`).catch(() => "?") : "";
        throw new Error(`[${page.url()}] ${bt} « ${cible} » ne s'ouvre pas au clavier (ouverts : ${suivi.join(" ; ")} ; événements : ${await page.evaluate(() => (window.__j || []).join(" | "))} ; à la souris : ${souris} ; focus : ${await page.evaluate(() => document.activeElement?.outerHTML.slice(0, 80))})`);
      }
      modale = await page.evaluate((id) => document.getElementById(id).matches("dialog"), cible);
      await auditer(page, `ouvert-${nom} ${largeur}`);
      // Touche N : rien ne doit se créer tant que c'est ouvert.
      const url = page.url();
      if (selecteur) {
        await page.keyboard.press("n");
        await attendre(900);
        if (page.url() !== url || !(await ouvert())) {
          ko.push(`la touche N a agi sous « ${cible} » (${url} → ${page.url()})`);
          echecs++;
        }
      }
      // Piège à focus : dans une fenêtre modale, 12 Tab restent dedans.
      if (modale && (await ouvert())) {
        let dehors = 0;
        for (let i = 0; i < 12; i++) {
          await page.keyboard.press("Tab");
          // Tab qui quitte la fenêtre modale pour l'interface du navigateur laisse <body> : ce n'est pas une fuite.
          if (!(await page.evaluate((id) => document.activeElement === document.body || document.getElementById(id).contains(document.activeElement), cible))) dehors++;
        }
        if (dehors) ko.push(`piège à focus : ${dehors} Tab sur 12 sortent de la fenêtre`);
      } else if (await ouvert()) {
        await page.keyboard.press("Tab"); // le focus entre dans le menu : Échap doit le ramener au bouton
      }
      const dedans = await page.evaluate((id) => document.getElementById(id)?.contains(document.activeElement), cible);
      let suiteTab = "";
      if (!dedans && !modale) {
        for (let i = 0; i < 3; i++) {
          await page.keyboard.press("Tab");
          suiteTab += ` > ${await page.evaluate((id) => `${document.activeElement?.tagName}${document.getElementById(id)?.contains(document.activeElement) ? "(dans)" : ""}:${(document.activeElement?.getAttribute("aria-label") || document.activeElement?.textContent || "").trim().slice(0, 20)}`, cible)}`;
        }
      }
      const ou = await page.evaluate(() => document.activeElement?.outerHTML.slice(0, 70));
      const ouvertApresTab = await ouvert();
      const contenu = await page.evaluate((id) => [...document.getElementById(id).querySelectorAll("a,button,input,select")].map((e) => `${e.tagName}${e.tabIndex < 0 ? "(tabindex<0)" : ""}${e.checkVisibility() ? "" : "(caché)"}${e.disabled ? "(désactivé)" : ""}`).join(","), cible);
      await page.keyboard.press("Escape");
      await attendre(500);
      if (await ouvert()) ko.push("Échap ne ferme pas");
      else if (selecteur && !(await page.evaluate(() => document.activeElement?.hasAttribute("data-essai-bouton")))) ko.push(`Échap ferme mais le focus ne revient pas au bouton (focus dedans avant : ${dedans}, sur ${ou} ; suite des Tab :${suiteTab} ; toujours ouvert après Tab : ${ouvertApresTab} ; contenu : ${contenu}) : ${await page.evaluate(() => document.activeElement?.outerHTML.slice(0, 90))}`);
      if (ko.length) {
        echecs += ko.length;
        console.log(`OUVERTURE ${nom} ${largeur} : ECHEC ${ko.join(" ; ")}`);
      } else console.log(`OUVERTURE ${nom} ${largeur} : ok (${modale ? "modale" : "menu"} ; focus dans la fenêtre avant Échap : ${dedans})`);
    } catch (e) {
      echecs++;
      console.log(`OUVERTURE ${nom} ${largeur} : ECHEC ${String(e).split("\n")[0].slice(0, 900)}`);
    }
    await ctx.close();
  }
}

// --- Lien d'évitement : premier Tab, puis Entrée, doit mettre le focus dans le contenu. ---
if (!SEUL || process.env.OUVERTURES) {
  const ctx = await contexte("light", 1280);
  const page = await ctx.newPage();
  await page.goto(`${BASE}/files`, { waitUntil: "load" });
  await attendre(600);
  await page.keyboard.press("Tab");
  const premier = await page.evaluate(() => document.activeElement?.textContent.trim());
  await page.keyboard.press("Enter");
  await attendre(300);
  await page.keyboard.press("Tab");
  const apres = await page.evaluate(() => !!document.activeElement?.closest("#main"));
  console.log(`EVITEMENT premier Tab : « ${premier} » ; Tab après Entrée dans #main : ${apres}${premier === "Aller au contenu" && apres ? "" : " : ECHEC"}`);
  if (!(premier === "Aller au contenu" && apres)) echecs++;
  await ctx.close();
}

// --- Trois parcours au clavier seul (thème clair, 1280 px) : aucune souris, Tab et Entrée. ---
if (!SEUL || process.env.PARCOURS) {
  const ctx = await contexte("light", 1280, false);
  const page = await ctx.newPage();
  // Tab jusqu'à ce que `sel` soit le focus ; rend le nombre de Tab, ou -1 (piège : le focus ne bouge plus, ou introuvable).
  const tabJusqua = async (sel, max = 80) => {
    let avant = "";
    for (let i = 1; i <= max; i++) {
      await page.keyboard.press("Tab");
      const [ok, id] = await page.evaluate((s) => [document.activeElement?.matches(s) ?? false, document.activeElement?.outerHTML.slice(0, 80)], sel);
      if (ok) return i;
      if (id === avant && i > 2) return -1;
      avant = id;
    }
    return -1;
  };
  const p = (nom, ok, detail) => console.log(`PARCOURS ${nom} : ${ok ? "ok" : "ECHEC"} ${detail}`);
  // 1. Créer une tâche.
  await page.goto(`${BASE}/tasks`);
  let n = await tabJusqua('input[aria-label="Nouvelle tâche"]');
  await page.keyboard.type("Tâche saisie au clavier");
  await page.keyboard.press("Enter");
  await attendre(1200);
  p("tâche", n > 0 && (await page.locator("text=Tâche saisie au clavier").count()) > 0, `(${n} Tab jusqu'au champ ; tâche visible après Entrée : ${(await page.locator("text=Tâche saisie au clavier").count()) > 0})`);
  // 2. Écrire une note : « Note rapide » de la barre latérale, puis l'éditeur.
  await page.goto(`${BASE}/files?type=notes`);
  n = await tabJusqua("button.new-note");
  await page.keyboard.press("Enter");
  await page.waitForURL(/\/notes\/\d+/, { timeout: 5000 }).catch(() => {});
  await attendre(800);
  const dansEditeur = await page.evaluate(() => !!document.activeElement?.closest(".ProseMirror"));
  if (!dansEditeur) await tabJusqua(".ProseMirror", 30);
  await page.keyboard.type("Texte écrit au clavier seul");
  await attendre(2500);
  await page.reload();
  await attendre(800);
  const garde = (await page.locator("text=Texte écrit au clavier seul").count()) > 0;
  // Piège : Tab depuis l'éditeur doit en sortir.
  await page.locator(".ProseMirror").first().focus();
  await page.keyboard.press("Tab");
  const sorti = await page.evaluate(() => !document.activeElement?.closest(".ProseMirror"));
  p("note", n > 0 && garde && sorti, `(${n} Tab jusqu'à « Note rapide » ; focus déjà dans l'éditeur à l'ouverture : ${dansEditeur} ; texte gardé après rechargement : ${garde} ; Tab sort de l'éditeur : ${sorti})`);
  // 3. Changer d'espace avec le sélecteur (l'île).
  await page.goto(`${BASE}/`);
  const avant = (await page.locator(".isl-btn[aria-current]").first().getAttribute("title"));
  n = await tabJusqua(".isl-btn:not([aria-current])");
  await page.keyboard.press("Enter");
  await page.waitForLoadState("load");
  await attendre(800);
  const apres = (await page.locator(".isl-btn[aria-current]").first().getAttribute("title"));
  p("espace", n > 0 && avant !== apres, `(${n} Tab jusqu'au sélecteur ; « ${avant} » devient « ${apres} »)`);
  await ctx.close();
}
await nav.close();
arreter();
console.log(`AXE-TOTAL ${total} (serious ou critical : ${graves}) ; échecs clavier ${echecs} ; sur ${Object.keys(bilan).length} écrans-thèmes-largeurs`);
process.exit(graves || echecs ? 1 : 0);
