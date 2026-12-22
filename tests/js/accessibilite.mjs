// Audit d'accessibilité de dashu : axe-core (WCAG 2.1 A et AA) sur les écrans principaux, en clair et en
// sombre, à 1280 et 390 px, puis un contrôle du clavier (Tab) sur chaque écran. Rien n'est ajouté aux
// dépendances de dashu : axe-core et playwright-core se prennent hors du dépôt.
//
//   AXE_JS=/chemin/axe.min.js PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core \
//     node tests/js/accessibilite.mjs [binaire dashu, par défaut target/debug/dashu]
//
// Le script lance lui-même une base jetable (dossier temporaire), le service mémoire sur 127.0.0.1:3100 et dashu
// sur 127.0.0.1:3917, remplit le compte avec les données de la démo (src/demo/fixtures.json) par l'API, audite,
// puis arrête tout. Chromium : CHROMIUM (défaut /usr/bin/chromium-headless-shell). Sortie : une ligne AXE par
// règle violée, CLAVIER par écran, et le total ; code de sortie 1 si une violation serious ou critical reste.
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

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
const MDP = "mot-de-passe-de-test-12";
const API = "jeton-de-test-" + "x".repeat(40);
const dir = mkdtempSync(join(tmpdir(), "dashu-a11y-"));
const enfants = [];
const arreter = () => enfants.forEach((e) => e.kill());
process.on("exit", arreter);

const env = {
  ...process.env,
  SESSION_SECRET: "s".repeat(64),
  ALLOWED_EMAILS: EMAIL,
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
cli(["set-password", EMAIL], MDP + "\n");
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

// --- Écrans. « sans » : écran sans session ; « note » : l'éditeur de la première note. ---
const ECRANS = [
  ["connexion", "/login", { sans: true }],
  ["dashboard", "/"],
  ["taches", "/tasks"],
  ["notes", "/notes"],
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
].filter(([nom]) => !SEUL || SEUL.includes(nom));

const nav = await chromium.launch({
  executablePath: process.env.CHROMIUM || "/usr/bin/chromium-headless-shell",
  args: ["--no-sandbox", "--disable-dev-shm-usage"],
});
const sessions = {};
async function contexte(theme, largeur, sans) {
  const opts = { viewport: { width: largeur, height: largeur > 600 ? 900 : 844 }, colorScheme: theme, bypassCSP: true };
  if (sans) return nav.newContext(opts);
  // Une connexion par thème (la connexion est limitée en débit) ; le même état sert aux deux largeurs.
  if (!sessions[theme]) {
    const c = await nav.newContext(opts);
    const p = await c.newPage();
    await p.goto(`${BASE}/login`);
    await p.fill("input[name=email]", EMAIL);
    await p.fill("input[name=password]", MDP);
    await Promise.all([p.waitForNavigation(), p.click("button[type=submit]")]);
    // La visite guidée recouvre la page à la première ouverture : on la passe, comme le ferait quelqu'un d'habitué.
    await p.waitForSelector("text=Passer la visite", { timeout: 5000 }).then(() => p.click("text=Passer la visite")).catch(() => {});
    await attendre(500);
    sessions[theme] = await c.storageState();
    await c.close();
  }
  return nav.newContext({ ...opts, storageState: sessions[theme] });
}

let total = 0;
let graves = 0;
const bilan = {};
for (const theme of ["light", "dark"]) {
  for (const largeur of [1280, 390]) {
    for (const [nom, chemin, o = {}] of ECRANS) {
      const ctx = await contexte(theme, largeur, o.sans);
      const page = await ctx.newPage();
      await page.goto(`${BASE}${chemin}`, { waitUntil: "load" });
      await page.evaluate(() => document.fonts.ready);
      await attendre(nom === "graphe" ? 2500 : 500);
      await page.addScriptTag({ content: AXE });
      const r = await page.evaluate(() => axe.run(document, { runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"] } }));
      const cle = `${nom} ${theme} ${largeur}`;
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
            const s = () => {
              const c = getComputedStyle(el);
              return `${c.outlineStyle} ${c.outlineWidth} ${c.outlineColor} ${c.boxShadow} ${c.borderColor} ${c.backgroundColor}`;
            };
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
  // 2. Écrire une note : « Nouvelle note » de la barre latérale, puis l'éditeur.
  await page.goto(`${BASE}/notes`);
  n = await tabJusqua("a.new-note");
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
  p("note", n > 0 && garde && sorti, `(${n} Tab jusqu'à « Nouvelle note » ; focus déjà dans l'éditeur à l'ouverture : ${dansEditeur} ; texte gardé après rechargement : ${garde} ; Tab sort de l'éditeur : ${sorti})`);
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
console.log(`AXE-TOTAL ${total} (serious ou critical : ${graves}) sur ${Object.keys(bilan).length} écrans-thèmes-largeurs`);
process.exit(graves ? 1 : 0);
