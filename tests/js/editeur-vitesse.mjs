// Une longue note reste vive : le Markdown entier est réécrit à chaque frappe (frontend/editor/format.js), et ce travail
// doit grandir comme la note, pas comme son carré.
//   node tests/js/editeur-vitesse.mjs        (après `npm ci --ignore-scripts`, sans navigateur)
// Mesure, dans Chromium, avec le vrai bundle et un faux serveur du direct : temps par frappe, sans rien vérifier.
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/editeur-vitesse.mjs mesure [pages…]    (5 20 80 150)
//   EDITEUR=/chemin/editor.js : un autre bundle (avant, ou non serré) ; PROFIL=1 : les fonctions les plus lourdes.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import http from "node:http";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
import { MarkdownSerializer, MarkdownSerializerState } from "prosemirror-markdown";
import { parseMarkdown, toMarkdown } from "../../frontend/editor/format.js";

/** Une page : environ 3 000 signes, avec titre, gras, lien, adresse nue, liste et tableau. */
const PHRASE = "Le réseau de l'atelier sépare les postes en **VLAN** pour que chaque service garde ses machines, et le [routeur](https://exemple.fr/routeur) filtre ce qui passe de l'un à l'autre. ";
const unePage = (n) =>
  `## Partie ${n}\n\n${Array.from({ length: 5 }, () => PHRASE.repeat(3).trim()).join("\n\n")}\n\nVoir https://exemple.fr/page/${n} pour la suite.\n\n- un point\n- un autre *point*\n- [ ] une tâche\n\n| VLAN | Nom |\n| --- | --- |\n| ${n} | ADMIN |\n`;
const note = (pages) => Array.from({ length: pages }, (_, i) => unePage(i + 1)).join("\n");

// ---- Ce que l'écriture relit de son propre texte, compté en signes : une durée varierait d'une machine à l'autre.
{
  const { atBlank } = MarkdownSerializerState.prototype;
  let relus = 0;
  let etat;
  MarkdownSerializerState.prototype.atBlank = function () {
    etat ??= this;
    relus += this.out.length;
    return atBlank.call(this);
  };
  const compter = (texte) => {
    relus = 0;
    toMarkdown(parseMarkdown(texte));
    return relus;
  };
  const liste = (n) => "- un point de **cours**\n".repeat(n); // un seul bloc, aussi long que la note
  for (const [nom, texte] of [["pages", note], ["liste", (n) => liste(n * 20)]]) {
    const [court, long] = [compter(texte(10)), compter(texte(40))];
    assert.ok(court > 0 && long < court * 5, `${nom} : note 4 fois plus longue, ${(long / court).toFixed(1)} fois plus de signes relus`);
  }

  // Le même Markdown, au signe près, que la bibliothèque seule.
  const pieges = [
    "",
    "a",
    "ab",
    "- \n\n\n",
    "> - a\n>   - b\n>\n>     c\n>\n> 1. d\n",
    "- a\n- b\n\n* c\n\n  d\n",
    "Salut \\![lien](https://exemple.fr) et \\![[Note]]",
    "\\!<https://exemple.fr>",
    "a\\\nb **c \\\n d** *e*",
    "```js\nx = `1`\n\n```\n\n---\n\n# T #1\n",
    "| a | b |\n| :-- | --: |\n| x \\| y | **z** |\n\n- [ ] \n- [x] fait",
    "1\\. pas une liste\n\n\\# ni un titre\n\n😀",
    note(3),
  ];
  for (const texte of pieges) {
    const doc = parseMarkdown(texte);
    const seule = new MarkdownSerializer(etat.nodes, etat.marks).serialize(doc).replace(/\s+$/, "");
    assert.equal(toMarkdown(doc), seule, JSON.stringify(texte.slice(0, 60)));
  }
  MarkdownSerializerState.prototype.atBlank = atBlank;
}
if (process.argv[2] !== "mesure") {
  console.log("tests/js/editeur-vitesse.mjs : ok");
  process.exit();
}

// ---- La mesure
const { chromium } = await import(
  process.env.PLAYWRIGHT_CORE ? pathToFileURL(join(process.env.PLAYWRIGHT_CORE, "index.mjs")).href : "playwright-core"
);
const statique = new URL("../../static/", import.meta.url);
const TYPES = { js: "text/javascript", css: "text/css", svg: "image/svg+xml" };
let md = "";
let direct = true;
const page = () => `<!doctype html><html lang="fr"><head><meta charset="utf-8"><link rel="stylesheet" href="/css/app.css"></head><body><div id="app">
<div class="editor-page" data-mode="edition"><div data-note-scroll><div class="note-sheet"><span id="save-status"></span>
<form id="note-form" class="note-form" data-save-url="/notes/1"${direct ? ' data-live-url="/notes/1/live"' : ""} data-csrf="t" hx-post="/notes/1" hx-trigger="input delay:2s, flush, submit" hx-target="#save-status">
<input class="note-title" name="title" value="Longue"><textarea name="body_md" hidden>${md.replace(/&/g, "&amp;").replace(/</g, "&lt;")}</textarea>
<input type="hidden" name="revision" value="1"></form>
<div id="editor" class="editor" data-icons="/icons.svg" data-spellcheck="off"></div></div></div></div></div>
<script src="/js/htmx.js"></script><script src="/js/editor.js"></script></body></html>`;
const serveur = http.createServer((q, r) => {
  const chemin = q.url.split("?")[0];
  const type = TYPES[chemin.split(".").pop()];
  if (type) return r.writeHead(200, { "content-type": type }).end(readFileSync(chemin === "/js/editor.js" && process.env.EDITEUR ? process.env.EDITEUR : new URL(`.${chemin}`, statique)));
  r.writeHead(200, { "content-type": "text/html; charset=utf-8" }).end(page());
});
await new Promise((r) => serveur.listen(0, "127.0.0.1", r));
const nav = await chromium.launch({ executablePath: process.env.CHROMIUM || "/usr/bin/chromium-headless-shell", args: ["--no-sandbox", "--disable-dev-shm-usage"] });
const erreurs = [];

/** Ouvre la note `texte`, le curseur au milieu, à la fin d'un paragraphe. */
async function ouvrir(texte, enDirect) {
  md = texte;
  direct = enDirect;
  const p = await nav.newPage({ viewport: { width: 1200, height: 800 } });
  p.on("pageerror", (e) => erreurs.push(String(e)));
  await p.routeWebSocket(/\/live/, (ws) => {
    const dire = (m) => ws.send(JSON.stringify(m));
    let version = 0;
    ws.onMessage((brut) => {
      const m = JSON.parse(brut);
      if (m.type === "steps") {
        dire({ type: "steps", from: version, steps: m.steps, clientIDs: m.steps.map(() => m.clientID) });
        version += m.steps.length;
      }
      if (m.type === "save") dire({ type: "saved", version: m.version, revision: 1, title: m.title, at: "12:00" });
    });
    dire({ type: "init", epoch: "e", version, saved: 0, base: 0, photo: "", doc: texte, steps: [], clientIDs: [], title: "Longue", revision: 1, me: 1, peers: [] });
  });
  await p.goto(`http://127.0.0.1:${serveur.address().port}/notes/1`);
  await p.waitForSelector("#editor .ProseMirror");
  await p.evaluate(() => {
    const v = document.getElementById("editor").pmView;
    let fin = 0;
    v.state.doc.descendants((n, pos) => {
      if (pos < v.state.doc.content.size / 2 && n.type.name === "paragraph") fin = pos + 1 + n.content.size;
    });
    v.focus();
    v.dispatch(v.state.tr.setSelection(v.state.selection.constructor.create(v.state.doc, fin)).scrollIntoView());
  });
  return p;
}

const pause = (ms) => new Promise((r) => setTimeout(r, ms));

/** De la touche à l'image suivante, pour `n` frappes espacées comme à la main. */
async function mesurer(pages, enDirect, n = 60) {
  const p = await ouvrir(note(pages), enDirect);
  await pause(1500);
  await p.evaluate(() => {
    window.temps = [];
    window.script = [];
    addEventListener("keydown", () => {
      const debut = performance.now();
      requestAnimationFrame(() => {
        const canal = new MessageChannel();
        canal.port1.onmessage = () => window.temps.push(performance.now() - debut);
        canal.port2.postMessage(0);
      });
    }, true);
    const v = document.getElementById("editor").pmView;
    const { dispatchTransaction } = v.props;
    v.setProps({
      dispatchTransaction(tr) {
        const debut = performance.now();
        dispatchTransaction.call(this, tr);
        if (tr.docChanged) window.script.push(performance.now() - debut);
      },
    });
  });
  const cdp = await p.context().newCDPSession(p);
  if (process.env.PROFIL) {
    await cdp.send("Profiler.enable");
    await cdp.send("Profiler.start");
  }
  for (let i = 0; i < n; i++) {
    await p.keyboard.press("abcde fghij"[i % 11] === " " ? "Space" : "abcde fghij"[i % 11]);
    await pause(60);
  }
  if (process.env.PROFIL) {
    const { profile } = await cdp.send("Profiler.stop");
    // Temps total par fonction (une seule fois par pile), par frappe.
    const noeuds = new Map(profile.nodes.map((x) => [x.id, x]));
    const parent = new Map(profile.nodes.flatMap((x) => (x.children || []).map((c) => [c, x.id])));
    const total = new Map();
    profile.samples.forEach((id, i) => {
      const vus = new Set();
      for (let k = id; k; k = parent.get(k)) vus.add(noeuds.get(k).callFrame.functionName || "(anonyme)");
      for (const nom of vus) total.set(nom, (total.get(nom) || 0) + profile.timeDeltas[i] / 1000);
    });
    for (const [nom, ms] of [...total].sort((a, b) => b[1] - a[1]).slice(0, 30)) console.log(`    ${(ms / n).toFixed(2).padStart(8)} ms/frappe  ${nom}`);
  }
  const { temps, script } = await p.evaluate(() => ({ temps: window.temps, script: window.script }));
  await p.close();
  const rang = (liste, q) => [...liste].sort((a, b) => a - b)[Math.min(liste.length - 1, Math.floor(liste.length * q))].toFixed(1);
  const trois = (liste) => [0.5, 0.95, 1].map((q) => rang(liste, q).padStart(7)).join(" ");
  console.log(`${enDirect ? "direct    " : "formulaire"} ${String(pages).padStart(4)} pages ${String(md.length).padStart(7)} signes | touche → image ${trois(temps)} ms | script ${trois(script)} ms`);
}

try {
  const tailles = process.argv.slice(3).map(Number);
  console.log("médiane, 95 %, pire ; 60 frappes");
  for (const enDirect of [true, false]) for (const pages of tailles.length ? tailles : [5, 20, 80, 150]) await mesurer(pages, enDirect);
  assert.deepEqual(erreurs, [], "aucune erreur JS");
} finally {
  await nav.close();
  serveur.close();
}
