// Une note en direct (frontend/editor/live.js) contre un faux serveur qui suit les règles de src/notes/live.rs, sans
// navigateur :
//   node tests/js/direct.mjs        (après `npm ci --ignore-scripts`)
// Rien ne se perd : longue frappe hors ligne, page quittée pendant qu'un envoi est en route, enregistrement sans réponse.
import assert from "node:assert/strict";
import { mock } from "node:test";
import { Fragment } from "prosemirror-model";
import { EditorState } from "prosemirror-state";
import { Step } from "prosemirror-transform";
import { collab } from "prosemirror-collab";
import { history, undo } from "prosemirror-history";
import { schema, parseMarkdown, toMarkdown } from "../../frontend/editor/format.js";
import { startLive, liveCursors } from "../../frontend/editor/live.js";
import { rejoindre } from "../../frontend/editor/rejoindre.js";

mock.timers.enable({ apis: ["setTimeout"] });

/** Les écouteurs posés sur `window` et `document`, par évènement : `declencher("offline")` les appelle. */
const evenements = {};
const ecouteurs = { addEventListener: (type, f) => (evenements[type] ??= new Set()).add(f), removeEventListener: (type, f) => evenements[type]?.delete(f) };
const declencher = (type) => [...(evenements[type] ?? [])].forEach((f) => f({ type }));
const sansEcouteurs = () => Object.keys(evenements).forEach((type) => delete evenements[type]);
// Depuis Node 21, `navigator` existe et ne se réaffecte pas.
Object.defineProperty(globalThis, "navigator", { value: { onLine: true }, configurable: true, writable: true });
globalThis.location = { protocol: "http:", host: "essai" };
globalThis.document = { ...ecouteurs, visibilityState: "visible", activeElement: null };
globalThis.window = ecouteurs;

/** Le serveur : une session, une page. `muet` : les messages reçus attendent `traiter()` ; `perdre` : enregistrements ignorés. */
const serveur = {};
const vider = () => Object.assign(serveur, { etapes: [], ids: [], note: "", titre: "", titreEnDirect: "", muet: false, attente: [], ws: null, ferme: false, perdre: 0, tard: 0, sauve: 0, envois: 0, base: 0, photo: "", complet: false, coupures: 0, epoch: "e", md: "" });

globalThis.WebSocket = class {
  static OPEN = 1;
  readyState = 0;
  constructor() {
    setTimeout(() => {
      if (serveur.ferme) return this.close();
      this.readyState = 1;
      serveur.ws = this;
      if (serveur.complet) {
        this.dire({ type: "full" });
        return this.close();
      }
      this.dire({ type: "init", epoch: serveur.epoch, version: serveur.etapes.length, saved: serveur.sauve, base: serveur.base, photo: serveur.photo, doc: serveur.md, steps: serveur.etapes.slice(serveur.base), clientIDs: serveur.ids.slice(serveur.base), title: serveur.titreEnDirect, revision: 0, me: 1, peers: [] });
    }, 1);
  }
  dire(message) {
    if (this.readyState === 1) this.onmessage({ data: JSON.stringify(message) });
  }
  send(texte) {
    if (Buffer.byteLength(texte) > 1 << 20) {
      serveur.coupures += 1;
      return void setTimeout(() => this.close(), 1);
    }
    serveur.attente.push(JSON.parse(texte));
    // Jamais dans l'appel : une réponse arrive toujours après.
    if (!serveur.muet) setTimeout(traiter, 1);
  }
  close() {
    this.readyState = 3;
    this.onclose?.();
  }
};

/** Des étapes acceptées, diffusées à la page (`tard` : la réponse traîne). */
function recevoir(steps, clientID) {
  if (!steps.length) return;
  const from = serveur.etapes.length;
  const ids = steps.map(() => clientID);
  serveur.etapes.push(...steps);
  serveur.ids.push(...ids);
  const { ws } = serveur;
  setTimeout(() => ws.dire({ type: "steps", from, steps, clientIDs: ids }), serveur.tard);
}

function traiter() {
  for (const m of serveur.attente.splice(0)) {
    if (m.type === "photo") serveur.recue = m;
    if (m.type === "title") serveur.titreEnDirect = m.title;
    if (m.type === "steps") {
      const connues = serveur.ids.slice(m.version);
      if (!m.steps.length || m.steps.length > 1000 || m.version > serveur.etapes.length) continue;
      if (connues.length > m.steps.length || connues.some((id) => id !== m.clientID)) continue;
      recevoir(m.steps.slice(connues.length), m.clientID);
    }
    if (m.type !== "save" && m.doc === undefined) continue;
    const version = m.type === "save" ? m.version : serveur.etapes.length;
    if (version !== serveur.etapes.length && version <= serveur.sauve) continue;
    serveur.envois += 1;
    if (serveur.perdre > 0) {
      serveur.perdre -= 1;
      continue;
    }
    serveur.sauve = version;
    serveur.note = m.doc;
    serveur.titre = m.title;
    serveur.ws.dire({ type: "saved", version, revision: 1, title: m.title, at: "12:00" });
  }
}

function ouvrir(reglages, crochets = {}) {
  vider();
  Object.assign(serveur, reglages);
  const titre = { value: "", addEventListener: (_, f) => (titre.saisie = f), removeEventListener() {} };
  const p = { titre, etat: "", vue: null };
  const vide = () => {
    const doc = parseMarkdown("");
    return doc.childCount ? doc : schema.node("doc", null, [schema.node("paragraph")]);
  };
  p.live = startLive({
    url: "/notes/1/live",
    title: titre,
    setStatus: (etat, texte) => Object.assign(p, { etat, texte }),
    toMarkdown,
    buildDoc: (md, etapes, photo) => etapes.reduce((doc, e) => Step.fromJSON(schema, e).apply(doc).doc, photo ? schema.nodeFromJSON(JSON.parse(photo)) : md ? parseMarkdown(md) : vide()),
    createState: (doc, version, clientID) => EditorState.create({ doc, plugins: [collab({ version, clientID }), liveCursors(), history()] }),
    ready: (state) => {
      p.vue = {
        state,
        domObserver: { flush() {} },
        dispatch(recue) {
          const tr = p.live.preparer(recue);
          if (!tr) return;
          this.state = this.state.apply(tr);
          p.live.afterTransaction(tr);
        },
      };
      return p.vue;
    },
    fallback: () => assert.fail("repli inattendu"),
    readOnly: () => (serveur.complet || crochets.direct ? (p.lecture = true) : assert.fail("lecture seule inattendue")),
    ...crochets,
  });
  mock.timers.tick(5);
  p.taper = (texte) => {
    for (const c of texte) p.vue.dispatch(p.vue.state.tr.insertText(c, p.vue.state.doc.content.size - 1));
  };
  return p;
}

// ---- Plus de 1000 caractères tapés pendant une coupure
{
  const p = ouvrir();
  serveur.ferme = true;
  serveur.ws.close();
  const texte = "abcdefghi ".repeat(250) + "fin";
  p.taper(texte);
  assert.ok(p.live.unsaved());
  serveur.ferme = false;
  for (let i = 0; i < 30; i += 1) mock.timers.tick(1000);
  assert.equal(serveur.note.trim(), texte, "la longue frappe hors ligne est enregistrée");
  assert.equal(p.live.unsaved(), false);
  p.live.close();
}

// ---- Page quittée pendant qu'un envoi est en route
for (const suite of [0, 3, 2300]) {
  const p = ouvrir();
  serveur.muet = true;
  const texte = `a${"b".repeat(suite)}`;
  p.taper(texte);
  p.live.close();
  traiter();
  assert.equal(serveur.note.trim(), texte, `${suite} caractères tapés après le dernier envoi`);
}

/** Le texte que donnent les étapes de la session : ce que voient les autres. */
const session = () => serveur.etapes.reduce((doc, e) => Step.fromJSON(schema, e).apply(doc).doc, schema.node("doc", null, [schema.node("paragraph")])).textContent;

// ---- Page quittée alors que la réponse traîne : l'envoi refait n'est compté qu'une fois
for (const suite of [0, 4, 1500]) {
  const p = ouvrir();
  serveur.tard = 5000;
  p.taper(`a${"b".repeat(suite)}`);
  mock.timers.tick(3000);
  p.live.close();
  mock.timers.tick(10);
  const texte = `a${"b".repeat(suite)}`;
  assert.equal(serveur.note.trim(), texte, `réponse lente, ${suite} caractères de plus`);
  assert.equal(session(), texte);
}

// ---- Page quittée alors que l'étape d'un autre est passée devant la nôtre : la sienne reste, rien ne se mélange
for (const suite of ["", "cd"]) {
  const p = ouvrir();
  serveur.muet = true;
  p.taper(`a${suite}`);
  recevoir([p.vue.state.tr.insertText("Z", 1).steps[0].toJSON()], "autre");
  p.live.leaving();
  traiter();
  assert.equal(serveur.note, "", "un texte sans la lettre de l'autre n'est pas enregistré");
  assert.equal(session(), "Z");
  // Onglet seulement caché : tout se recale.
  serveur.muet = false;
  for (let i = 0; i < 10; i += 1) mock.timers.tick(1000);
  assert.equal(session().length, 2 + suite.length);
  assert.equal(p.vue.state.doc.textContent, session());
  assert.equal(serveur.note.trim(), session());
  p.live.close();
}

// ---- Une page est partie pendant qu'un autre écrivait : une page restée recale ses derniers mots
const insertion = (texte, pos) => ({ stepType: "replace", from: pos, to: pos, slice: { content: [{ type: "text", text: texte }] } });
/** Le serveur confie `last` (étapes de « partie » faites sur `version`) à la page ; rend sa réponse. */
function confier(version, last) {
  serveur.muet = true;
  serveur.attente = [];
  serveur.ws.dire({ type: "relay", id: 7, base: serveur.base, photo: serveur.photo, doc: "", steps: serveur.etapes.slice(serveur.base), clientIDs: serveur.ids.slice(serveur.base), version, clientID: "partie", last });
  return serveur.attente.pop();
}
{
  const p = ouvrir();
  recevoir([insertion("Z", 1)], "autre");
  mock.timers.tick(5);
  const r = confier(0, [insertion("a", 1), insertion("b", 2)]);
  assert.deepEqual([r.relay, r.version, r.clientID, r.steps.length, r.doc.trim()], [7, 1, "partie", 2, "Zab"]);
  // Une partie était déjà arrivée, puis un autre a écrit : elle ne compte pas deux fois.
  recevoir([insertion("a", 2)], "partie");
  recevoir([insertion("Y", 1)], "autre");
  assert.equal(confier(1, [insertion("a", 2), insertion("b", 3)]).doc.trim(), "YZab");
  // Tout était arrivé : rien à ajouter.
  assert.deepEqual(confier(1, [insertion("a", 2)]).steps, []);
  // L'autre a supprimé le passage : les mots sont abandonnés, son texte reste.
  const avant = serveur.etapes.length;
  recevoir([{ stepType: "replace", from: 1, to: 4 }], "autre");
  assert.deepEqual(confier(avant, [insertion("c", 2)]).steps, []);
  // Illisible : rien non plus.
  assert.deepEqual(confier(avant, [{ stepType: "inconnu" }]).steps, []);
  // Claude a remplacé le passage : les mots sont remis à cet endroit.
  recevoir([insertion("Une phrase", 1)], "autre");
  const claude = serveur.etapes.length;
  recevoir([{ ...insertion("Résumé", 1), to: 11 }], "ailleurs-9");
  assert.equal(confier(claude, [insertion("c", 4), insertion("d", 5)]).doc.trim(), "cdRésumé");
  p.live.close();
}

// ---- La page partie revient (app iPhone, retour arrière) : ses mots recalés par une autre sont reconnus
for (const suite of ["", "cd"]) {
  const p = ouvrir();
  serveur.muet = true;
  p.taper("ab");
  p.live.leaving();
  serveur.ws.readyState = 3;
  p.taper(suite);
  serveur.ws.onclose();
  serveur.etapes.push(insertion("Z", 1), insertion("a", 2), insertion("b", 3));
  const moi = serveur.attente.find((m) => m.type === "steps").clientID;
  serveur.ids.push("autre", moi, moi);
  serveur.attente = [];
  serveur.muet = false;
  for (let i = 0; i < 10; i += 1) mock.timers.tick(1000);
  assert.equal(session(), `Zab${suite}`);
  assert.equal(p.vue.state.doc.textContent, session());
  assert.equal(serveur.note.trim(), session());
  p.live.close();
}

// ---- Départ de plus de 1000 étapes : le serveur sait que la suite arrive
{
  const p = ouvrir();
  serveur.muet = true;
  p.taper("a".repeat(2300));
  serveur.attente = [];
  p.live.leaving();
  assert.deepEqual(serveur.attente.map((m) => [m.steps.length, Boolean(m.more), m.doc !== undefined]), [[1000, true, false], [1000, true, false], [300, false, true]]);
  p.live.close();
}

// ---- Titre tapé juste avant de quitter : la session le connaît aussi, une réouverture dans la minute le retrouve
{
  const p = ouvrir();
  serveur.muet = true;
  p.titre.value = "Chimie";
  p.titre.saisie();
  p.live.close();
  traiter();
  assert.equal(serveur.titre, "Chimie");
  assert.equal(serveur.titreEnDirect, "Chimie");
}

// ---- Un enregistrement resté sans réponse est refait
{
  const p = ouvrir();
  serveur.perdre = 1;
  p.taper("cours");
  for (let i = 0; i < 15; i += 1) mock.timers.tick(100);
  assert.equal(serveur.note, "");
  for (let i = 0; i < 10; i += 1) mock.timers.tick(1000);
  assert.equal(serveur.note.trim(), "cours");
  assert.equal(p.etat, "saved");
  p.live.close();
}

// ---- La photo : le document confirmé, sans ce qui n'est pas parti ; les suivants en repartent sans rien perdre
{
  const p = ouvrir();
  p.taper("abc");
  mock.timers.tick(10);
  serveur.muet = true;
  p.taper("def");
  serveur.ws.dire({ type: "photo" });
  serveur.attente = serveur.attente.filter((m) => m.type !== "photo" || !(serveur.recue = m));
  assert.equal(serveur.recue.version, serveur.etapes.length);
  assert.equal(schema.nodeFromJSON(JSON.parse(serveur.recue.doc)).textContent, session());
  assert.notEqual(session(), "abcdef");
  // Le serveur oublie les étapes d'avant ; la page est coupée, puis revient avec ce qui n'était pas parti.
  Object.assign(serveur, { base: serveur.recue.version, photo: serveur.recue.doc, muet: false, attente: [] });
  serveur.ws.close();
  for (let i = 0; i < 10; i += 1) mock.timers.tick(1000);
  assert.equal(session(), "abcdef");
  assert.equal(serveur.note.trim(), "abcdef");
  // Une page partie avait écrit après la photo : ses mots se recalent aussi.
  const version = serveur.etapes.length;
  recevoir([insertion("Z", 1)], "autre");
  mock.timers.tick(5);
  const r = confier(version, [insertion("g", 7)]);
  assert.deepEqual([r.version, r.doc.trim()], [version + 1, "Zabcdefg"]);
  p.live.close();
}

// ---- Note complète : la page la lit, sans repli (qui fermerait le direct des autres)
{
  const p = ouvrir({ complet: true });
  assert.equal(p.lecture, true);
  assert.match(p.texte, /Trop de pages/);
  for (let i = 0; i < 5; i += 1) mock.timers.tick(1000);
  assert.equal(serveur.attente.length, 0);
}
// La place prise pendant une coupure : le texte reste, et part quand elle se libère.
{
  const p = ouvrir();
  serveur.complet = true;
  serveur.ws.close();
  p.taper("cours");
  for (let i = 0; i < 5; i += 1) mock.timers.tick(1000);
  assert.ok(p.live.unsaved() && !p.lecture);
  serveur.complet = false;
  for (let i = 0; i < 30; i += 1) mock.timers.tick(1000);
  assert.equal(serveur.note.trim(), "cours");
  p.live.close();
}

// ---- Une frappe sans pause s'enregistre en route, une fois toutes les quatre secondes
{
  const p = ouvrir();
  for (let i = 0; i < 100; i += 1) {
    p.taper("a");
    mock.timers.tick(100);
  }
  assert.ok(serveur.note.length >= 60, `${serveur.note.length} caractères enregistrés sur 100`);
  assert.ok(serveur.envois <= 3, `${serveur.envois} enregistrements en dix secondes`);
  p.live.close();
}

// ---- Un enregistrement plus ancien que la dernière version, mais qui contient nos mots, nous suffit
{
  const p = ouvrir();
  p.taper("abc");
  for (let i = 0; i < 20; i += 1) mock.timers.tick(1);
  assert.equal(session(), "abc");
  recevoir([insertion("Z", 1)], "autre");
  mock.timers.tick(5);
  const enregistre = (version) => serveur.ws.dire({ type: "saved", version, revision: 1, title: "", at: "12:00" });
  enregistre(serveur.etapes.length - 2);
  assert.ok(p.live.unsaved(), "il manque une de nos lettres");
  enregistre(serveur.etapes.length - 1);
  assert.equal(p.live.unsaved(), false);
  assert.equal(p.etat, "saved");
  p.live.close();
}

// ---- Les mots d'un autre, parti d'un coup sans les enregistrer : une page restée le fait, et sinon en quittant
for (const attendre of [true, false]) {
  const p = ouvrir();
  recevoir([insertion("Zut", 1)], "autre");
  mock.timers.tick(5);
  assert.equal(p.live.unsaved(), false);
  if (attendre) for (let i = 0; i < 12; i += 1) mock.timers.tick(1000);
  else {
    serveur.muet = true;
    p.live.leaving();
    traiter();
  }
  assert.equal(serveur.note.trim(), "Zut");
  p.live.close();
}
// Ou la page suivante, si tout le monde était parti.
{
  const p = ouvrir();
  recevoir([insertion("Zut", 1)], "autre");
  serveur.ws.close();
  for (let i = 0; i < 15; i += 1) mock.timers.tick(1000);
  assert.equal(serveur.note.trim(), "Zut");
  p.live.close();
}

// ---- App, après un redémarrage du serveur : la reprise remet tout le texte de la page. Si un autre a écrit avant
// qu'elle n'arrive, elle n'efface pas ses mots : la page s'arrête, son texte reste à l'écran (brouillon de l'app).
for (const autre of [false, true]) {
  const attendre = (pas, fois) => {
    for (let i = 0; i < fois; i += 1) mock.timers.tick(pas);
  };
  const p = ouvrir({}, { direct: true, sonder: () => Promise.resolve(null) });
  p.taper("abc");
  attendre(1, 20);
  attendre(100, 30);
  assert.equal(serveur.note.trim(), "abc");
  // « d » est confirmé mais pas encore enregistré quand le serveur redémarre : la session neuve part de « abc ».
  p.taper("d");
  attendre(1, 20);
  assert.deepEqual([serveur.etapes.length, serveur.note.trim()], [4, "abc"]);
  Object.assign(serveur, { epoch: "f", md: serveur.note, etapes: [], ids: [], sauve: 0, muet: true, attente: [] });
  serveur.ws.close();
  attendre(100, 12);
  attendre(1, 10);
  assert.ok(serveur.attente.some((m) => m.type === "steps"), "la reprise est partie");
  if (autre) {
    recevoir([insertion("Z", 1)], "autre");
    attendre(1, 10);
  }
  serveur.muet = false;
  traiter();
  attendre(1, 20);
  attendre(1000, 10);
  const texte = serveur.etapes.reduce((doc, e) => Step.fromJSON(schema, e).apply(doc).doc, parseMarkdown(serveur.md)).textContent;
  assert.equal(texte, autre ? "Zabc" : "abcd");
  assert.equal(Boolean(p.lecture), autre);
  assert.equal(p.vue.state.doc.textContent, "abcd");
  p.live.close();
}

// ---- Très longs textes : le serveur coupe un envoi de plus de 1 Mio, la page ne lui en fait jamais
{
  const p = ouvrir();
  const ajout = (n) => p.vue.state.tr.insertText("m".repeat(n), 1);
  const attendre = (fois) => {
    for (let i = 0; i < fois; i += 1) mock.timers.tick(1000);
  };
  // Une image qui ne partirait jamais n'entre pas dans la note, et la page le dit ; la suite s'enregistre.
  p.vue.dispatch(p.vue.state.tr.insert(1, schema.nodes.image.create({ src: `data:image/png;base64,${"A".repeat(1 << 20)}` })));
  assert.match(p.texte, /Image trop lourde/);
  assert.equal(p.live.unsaved(), false);
  assert.equal(p.vue.state.doc.textContent, "");
  p.taper("cours");
  attendre(5);
  assert.equal(serveur.note.trim(), "cours");
  assert.equal(p.etat, "saved");
  // Deux longs collages pendant une coupure : ils partent en deux envois. Le texte, lui, ne tient plus dans un.
  serveur.ferme = true;
  serveur.ws.close();
  p.vue.dispatch(ajout(600_000));
  p.vue.dispatch(ajout(600_000));
  serveur.ferme = false;
  attendre(40);
  assert.equal(session().length, 1_200_005);
  assert.match(p.texte, /Note trop longue/);
  assert.equal(p.etat, "error");
  assert.ok(p.live.unsaved() && !p.live.offline());
  // Raccourcie, elle s'enregistre.
  p.vue.dispatch(p.vue.state.tr.delete(1, 600_001));
  attendre(5);
  assert.equal(serveur.note.trim().length, 600_005);
  assert.equal(p.etat, "saved");
  // Page quittée juste après un long collage : la session a tout, même si le texte ne part pas avec.
  serveur.muet = true;
  p.vue.dispatch(ajout(300_000));
  p.live.close();
  traiter();
  mock.timers.tick(10);
  assert.equal(session().length, 900_005);
  assert.equal(serveur.coupures, 0);
}

// ---- Effacer une longue note puis annuler, tout de suite ou une fois l'effacement enregistré : tout revient, chez
// les autres et dans la note enregistrée. Coller le même texte passe aussi.
const cours = Array.from({ length: 700 }, (_, i) =>
  [`## Partie ${i} 😀`, `Du **gras**, de l'*italique* 😀${"😀".repeat(i % 7)} et du \`code\`. `.repeat(6), `1. un\n\n   suite ${i}\n   - dedans\n2. deux`, `> cité ${i}`, "```js\nconst a = 1;\n\nb();\n```", `| A | B |\n| --- | ---: |\n| ${i} | **2** |`].join("\n\n"),
).join("\n\n");
for (const [delai, geste] of [[0, "annuler"], [5, "annuler"], [5, "coller"]]) {
  const p = ouvrir({ md: cours });
  const entier = p.vue.state.doc;
  const rejoue = () => serveur.etapes.reduce((doc, e) => Step.fromJSON(schema, JSON.parse(JSON.stringify(e))).apply(doc).doc, parseMarkdown(cours));
  const attendre = (fois) => {
    for (let i = 0; i < fois; i += 1) mock.timers.tick(1000);
  };
  p.vue.dispatch(p.vue.state.tr.delete(0, entier.content.size));
  attendre(delai);
  if (delai) assert.equal(serveur.note.trim(), "");
  if (geste === "annuler") undo(p.vue.state, (tr) => p.vue.dispatch(tr));
  else p.vue.dispatch(p.vue.state.tr.replaceWith(0, p.vue.state.doc.content.size, entier.content));
  attendre(10);
  assert.ok(p.vue.state.doc.eq(entier), "le texte est revenu à l'écran");
  assert.ok(rejoue().eq(entier), "et chez les autres");
  assert.equal(serveur.note, toMarkdown(entier));
  assert.deepEqual([p.etat, p.live.unsaved(), serveur.coupures], ["saved", false, 0]);
  assert.ok(serveur.etapes.length > 2, "plusieurs étapes");
  p.live.close();
}
// Aucun émoji coupé en deux : le serveur ne saurait pas lire l'étape.
for (const debut of ["", "x"]) {
  const p = ouvrir();
  p.vue.dispatch(p.vue.state.tr.insertText(debut + "😀".repeat(300_000), 1));
  for (let i = 0; i < 10; i += 1) mock.timers.tick(1000);
  assert.equal(session(), debut + "😀".repeat(300_000));
  assert.ok(serveur.etapes.length > 1 && serveur.etapes.every((e) => !/\\ud[89a-f]/.test(JSON.stringify(e))), "émoji coupé");
  p.live.close();
}


// ---- Pas de réseau : la page le dit, sans promettre un texte qu'il n'y a pas, et tout part au retour
const PAS_DE_RESEAU = "Pas de connexion, ton texte partira au retour du réseau";
for (const coupure of ["évènement offline", "canal muet", "canal fermé"]) {
  sansEcouteurs();
  const p = ouvrir();
  const attendre = (fois) => {
    for (let i = 0; i < fois; i += 1) mock.timers.tick(1000);
  };
  p.taper("a");
  attendre(3);
  assert.equal(p.etat, "saved");
  // Rien n'est en attente : un message court et vrai, pas de promesse.
  if (coupure === "évènement offline") {
    declencher("offline");
    assert.deepEqual([p.etat, p.texte], ["offline", "Pas de connexion pour l'instant"]);
    declencher("online");
    attendre(3);
    assert.equal(p.etat, "saved");
  }
  if (coupure === "canal muet") serveur.muet = true;
  if (coupure === "canal fermé") {
    navigator.onLine = false;
    serveur.ferme = true;
    serveur.ws.close();
    attendre(4);
  }
  p.taper("bc");
  if (coupure === "évènement offline") declencher("offline");
  if (coupure === "canal muet") attendre(6);
  assert.deepEqual([p.etat, p.texte], ["offline", PAS_DE_RESEAU], coupure);
  assert.ok(p.live.unsaved());
  // Une frappe de plus ne remet pas « Modifications en cours… ».
  p.taper("d");
  p.titre.value = "Chimie";
  p.titre.saisie();
  assert.deepEqual([p.etat, p.texte], ["offline", PAS_DE_RESEAU], `${coupure} : après une frappe`);
  // Le réseau revient.
  navigator.onLine = true;
  serveur.ferme = false;
  serveur.muet = false;
  serveur.attente = [];
  declencher("online");
  attendre(12);
  assert.equal(p.etat, "saved", coupure);
  assert.equal(serveur.note.trim(), "abcd", `${coupure} : tout est enregistré`);
  assert.equal(serveur.titre, "Chimie");
  assert.equal(session(), "abcd");
  assert.equal(p.live.unsaved(), false);
  p.live.close();
}

// ---- Sans réseau, et le serveur a une autre session au retour : le texte part par l'enregistrement classique
{
  sansEcouteurs();
  let repli = null;
  const p = ouvrir({}, { fallback: (enAttente) => (repli = enAttente) });
  p.taper("abc");
  for (let i = 0; i < 3; i += 1) mock.timers.tick(1000);
  serveur.ferme = true;
  serveur.ws.close();
  declencher("offline");
  p.taper("def");
  assert.equal(p.texte, PAS_DE_RESEAU);
  // Le serveur a redémarré : session neuve, sans nos étapes.
  serveur.ferme = false;
  Object.assign(serveur, { etapes: [], ids: [], epoch: "autre", sauve: 0 });
  declencher("online");
  for (let i = 0; i < 12; i += 1) mock.timers.tick(1000);
  assert.equal(repli, true, "le texte en attente est confié à l'enregistrement classique, pas perdu");
  assert.equal(p.vue.state.doc.textContent, "abcdef");
  p.live.close();
}


// ---- Plus d'accès à la note (retiré de l'espace) : « gone » du serveur, ou page de la note devenue introuvable au retour
const PLUS_ACCES = "Tu n'as plus accès à cette note";
for (const par of ["message gone", "note introuvable à la reconnexion"]) {
  sansEcouteurs();
  let lecture = 0;
  const p = ouvrir({}, { sonder: async () => (par === "message gone" ? null : "partie"), readOnly: () => (lecture += 1) });
  p.taper("abc");
  for (let i = 0; i < 10; i += 1) mock.timers.tick(1000);
  assert.equal(serveur.note.trim(), "abc");
  if (par === "message gone") {
    serveur.ws.dire({ type: "gone" });
  } else {
    serveur.ferme = true;
    serveur.ws.close();
    await new Promise((fini) => setImmediate(fini));
  }
  assert.deepEqual([p.etat, p.texte, lecture], ["error", PLUS_ACCES, 1], par);
  // Plus aucune tentative : la page ne se reconnecte pas à une note qui n'est plus la sienne.
  serveur.ferme = false;
  const avant = serveur.envois;
  for (let i = 0; i < 40; i += 1) mock.timers.tick(1000);
  assert.equal(serveur.envois, avant);
  assert.equal(serveur.ws.readyState, 3, "canal fermé, pas rouvert");
  p.live.close();
}

// ---- Un texte écrit ailleurs (Claude, l'API) : la page en fait de petites étapes, et rien d'autre ne bouge
const docDe = (md) => {
  const doc = parseMarkdown(md);
  return doc.lastChild?.type === schema.nodes.paragraph ? doc : doc.copy(doc.content.addToEnd(schema.nodes.paragraph.create()));
};
const TEXTES = [
  "",
  "Un paragraphe.",
  "# Réunion\n\nIntro à **revoir** vite.\n\n- [ ] un\n- [x] deux\n  - dedans\n\nFin.",
  "# Réunion du lundi\n\nIntro revue vite.\n\n- [x] un\n- [x] deux\n  - dedans\n  - encore\n- trois\n\nFin.\n\nAjout.",
  "## Réunion\n\n> Intro à **revoir** vite.\n\n1. un\n2. deux\n\n```js\nconst a = 1;\n```\n\nFin.",
  "| A | B |\n| --- | --- |\n| 1 | 2 |\n\nFin.",
  "| A | B | C |\n| --- | --- | ---: |\n| 1 | 3 | 4 |\n| 5 | 6 | 7 |\n\nFin.",
  cours.slice(0, 20_000),
  cours.slice(3_000, 22_000).replaceAll("gras", "maigre"),
];
for (const vieux of TEXTES) {
  for (const neuf of TEXTES) {
    const tr = rejoindre(EditorState.create({ doc: docDe(vieux) }), docDe(neuf));
    assert.equal(toMarkdown(tr.doc), toMarkdown(docDe(neuf)), `${vieux.slice(0, 40)} -> ${neuf.slice(0, 40)}`);
    tr.doc.check();
  }
}
{
  // Le curseur d'un paragraphe retouché ailleurs, et une ligne vide où l'on va écrire, restent.
  const doc = docDe("Bonjour à tous.\n\nFin.");
  const avecVide = doc.copy(doc.content.addToStart(schema.nodes.paragraph.create()));
  const tr = rejoindre(EditorState.create({ doc: avecVide }), docDe("Titre.\n\nBonjour à vous tous.\n\nFin."));
  assert.deepEqual(tr.doc.toJSON().content.map((n) => n.content?.[0].text ?? ""), ["Titre.", "", "Bonjour à vous tous.", "Fin."]);
  const apres = tr.mapping.map(3 + "Bonjour à tous".length);
  assert.equal(tr.doc.textBetween(apres - 4, apres), "tous");
}

{
  // L'espace qui vient d'être tapée au bout d'un paragraphe ne s'écrit pas en Markdown : le texte de Claude ne l'emporte pas.
  const tapee = (md, i) => {
    const doc = docDe(md);
    return doc.copy(doc.content.replaceChild(i, doc.child(i).copy(doc.child(i).content.append(Fragment.from(schema.text(" "))))));
  };
  for (const [md, i, neuf, attendu] of [
    ["Camille : un deux\n\nFin.", 0, "Avis de Camille : un deux\n\nFin.\n\nPoint 1.", "Avis de Camille : un deux "],
    ["Intro.\n\nSacha : un deux", 1, "Intro revue.\n\nSacha : un deux", "Sacha : un deux "],
    ["Sacha : un deux\n\nFin.", 0, "Sacha : un deux trois\n\nFin.", "Sacha : un deux trois"],
  ]) {
    const tr = rejoindre(EditorState.create({ doc: tapee(md, i) }), docDe(neuf));
    assert.equal(tr.doc.child(i).textContent, attendu);
    assert.equal(toMarkdown(docDe(toMarkdown(tr.doc))), toMarkdown(docDe(neuf)));
    assert.ok(tr.steps.every((s) => s.to - s.from < tr.before.content.size), "par retouches, pas tout d'un coup");
  }
  // Dans du code, le blanc final s'écrit : retiré ailleurs, il part.
  const code = rejoindre(EditorState.create({ doc: docDe("Lance `ls -a `") }), docDe("Lance `ls -a`"));
  assert.equal(code.doc.textContent, "Lance ls -a");
}

/** Le serveur confie `md` à la page, comme `Room::confier`, et pose sa réponse, comme `Room::poser`. */
function ecrireAilleurs(md, { pendant } = {}) {
  serveur.muet = true;
  const confie = () => serveur.ws.dire({ type: "texte", id: 9, version: serveur.sauve, doc: md });
  confie();
  if (serveur.attente.at(-1)?.type === "save") {
    // Des mots pas encore enregistrés : ils le sont d'abord, le serveur renvoie le texte avec eux.
    const { version, doc } = serveur.attente.pop();
    assert.equal(version, serveur.etapes.length);
    serveur.sauve = version;
    md = `${doc.trim()}\n\n${md}`;
    serveur.ws.dire({ type: "saved", version, revision: 1, title: "", at: "12:00" });
    confie();
  }
  const reponse = serveur.attente.filter((m) => m.relay === 9);
  assert.ok(reponse.length && !reponse.at(-1).more && reponse.every((m) => m.version === serveur.etapes.length));
  // Ce qui a été tapé pendant la pose n'a pas été accepté : la page le renverra.
  pendant?.();
  serveur.attente = [];
  const steps = reponse.flatMap((m) => m.steps);
  const from = serveur.etapes.length;
  serveur.etapes.push(...steps);
  serveur.ids.push(...steps.map(() => "ailleurs-9"));
  serveur.ws.dire({ type: "steps", from, steps, clientIDs: steps.map(() => "ailleurs-9") });
  serveur.sauve = serveur.etapes.length;
  serveur.ws.dire({ type: "saved", version: serveur.sauve, revision: 2, title: "", at: "12:00" });
  serveur.muet = false;
  traiter();
  for (let i = 0; i < 8; i += 1) mock.timers.tick(1000);
}
const rejouer = (md) => serveur.etapes.reduce((doc, e) => Step.fromJSON(schema, e).apply(doc).doc, parseMarkdown(md)).textContent;
{
  sansEcouteurs();
  const md = "Le chat dort au soleil depuis ce matin.";
  const p = ouvrir({ md });
  const taper = (texte, pos) => [...texte].forEach((c, i) => p.vue.dispatch(p.vue.state.tr.insertText(c, pos + i)));
  // On tape au milieu d'une phrase que Claude remplace en entier, avant et pendant qu'elle change.
  taper("noir ", 9);
  mock.timers.tick(5);
  ecrireAilleurs("Un résumé.", { pendant: () => taper("et blanc ", 14) });
  assert.ok(p.vue.state.doc.textContent.includes("noir et blanc "), p.vue.state.doc.textContent);
  ecrireAilleurs("Tout autre chose.", { pendant: () => taper("deux mots", 14) });
  assert.ok(p.vue.state.doc.textContent.includes("deux mots"), p.vue.state.doc.textContent);
  assert.equal(rejouer(md), p.vue.state.doc.textContent, "la même chose chez les autres");
  assert.equal(p.live.unsaved(), false);
  p.live.close();
}
{
  // Une note longue réécrite en entier : les mots de chaque bloc se lisent une fois, pas à chaque comparaison.
  const longue = (mot) => docDe(Array.from({ length: 300 }, (_, i) => `${mot}${i} ${mot}${i + 1000}`).join("\n\n"));
  const [vieux, neuf] = [longue("avant"), longue("apres")];
  const { textBetween } = Object.getPrototypeOf(vieux);
  let lectures = 0;
  Object.getPrototypeOf(vieux).textBetween = function (...args) {
    lectures += 1;
    return textBetween.apply(this, args);
  };
  const tr = rejoindre(EditorState.create({ doc: vieux }), neuf);
  Object.getPrototypeOf(vieux).textBetween = textBetween;
  assert.equal(tr.doc.textContent, neuf.textContent);
  assert.ok(lectures <= 3000, `${lectures} lectures`);
}
{
  // Le texte de Claude contient déjà les lettres tapées : elles sont remises quand même, le curseur au même endroit,
  // jamais au milieu d'un emoji.
  sansEcouteurs();
  const p = ouvrir({ md: "Début.\n\nUne phrase.\n\nFin." });
  const { TextSelection } = await import("prosemirror-state");
  const aller = (pos) => p.vue.dispatch(p.vue.state.tr.setSelection(TextSelection.create(p.vue.state.doc, pos)));
  const taper = (texte) => [...texte].forEach((c) => p.vue.dispatch(p.vue.state.tr.insertText(c)));
  aller(8 + 1 + "Une".length);
  ecrireAilleurs("Un chat.", {
    pendant: () => {
      taper("chat😀s");
      aller(p.vue.state.selection.head - 1);
    },
  });
  taper("!");
  for (let i = 0; i < 8; i += 1) mock.timers.tick(1000);
  assert.ok(p.vue.state.doc.textContent.includes("chat😀!s"), p.vue.state.doc.textContent);
  assert.ok(p.vue.state.doc.textContent.includes("Un chat."), p.vue.state.doc.textContent);
  p.live.close();
}
for (const suite of ["", " et la suite"]) {
  // Claude enlève tout le paragraphe où l'on tape : les mots pas encore partis reviennent, le curseur après eux.
  sansEcouteurs();
  const p = ouvrir({ md: "Début.\n\nUne phrase à enlever.\n\nFin." });
  const { TextSelection } = await import("prosemirror-state");
  const ici = 8 + 1 + "Une phrase".length;
  p.vue.dispatch(p.vue.state.tr.setSelection(TextSelection.create(p.vue.state.doc, ici)));
  const taper = (texte) => [...texte].forEach((c) => p.vue.dispatch(p.vue.state.tr.insertText(c)));
  ecrireAilleurs("Début.\n\nFin.", { pendant: () => taper(" tapée") });
  taper(suite);
  for (let i = 0; i < 8; i += 1) mock.timers.tick(1000);
  assert.equal(toMarkdown(p.vue.state.doc).replace(/\n\s*/g, "|"), `Début.|tapée${suite}|Fin.`);
  assert.equal(serveur.note, toMarkdown(p.vue.state.doc));
  p.live.close();
}
{
  // Le titre et les étiquettes suivent ; un titre qu'on tape passe devant.
  sansEcouteurs();
  let etiquettes = 0;
  const p = ouvrir({}, { etiquettes: () => (etiquettes += 1) });
  document.activeElement = p.titre;
  serveur.ws.dire({ type: "title", title: "D'un autre" });
  assert.equal(p.titre.value, "");
  serveur.ws.dire({ type: "title", title: "De Claude", ailleurs: true });
  assert.equal(p.titre.value, "De Claude");
  p.titre.value = "Le mien";
  p.titre.saisie();
  serveur.ws.dire({ type: "title", title: "Encore", ailleurs: true });
  assert.equal(p.titre.value, "Le mien");
  serveur.ws.dire({ type: "tags" });
  assert.equal(etiquettes, 1);
  document.activeElement = null;
  p.live.close();
}

// ---- Mise en lecture seule par son auteur : « locked » du serveur. Rien à perdre : la page se recharge, à lire ; des mots
// pas encore enregistrés, ou l'app : le texte reste à l'écran, sans plus rien envoyer.
for (const [cas, options, frappe, attendu] of [
  ["tout est enregistré", {}, false, { relu: 1, lecture: 0 }],
  ["des mots en attente", {}, true, { relu: 0, lecture: 1 }],
  ["l'app", { direct: true }, false, { relu: 0, lecture: 1 }],
]) {
  sansEcouteurs();
  const vu = { relu: 0, lecture: 0 };
  const p = ouvrir({}, { ...options, relire: () => (vu.relu += 1), readOnly: () => (vu.lecture += 1) });
  p.taper("abc");
  for (let i = 0; i < 10; i += 1) mock.timers.tick(1000);
  if (frappe) p.taper("def");
  serveur.ws.dire({ type: "locked", message: "Lecture seule." });
  assert.deepEqual(vu, attendu, cas);
  if (attendu.lecture) assert.ok(p.etat === "error" && p.texte.startsWith("Lecture seule."), `${cas} : ${p.texte}`);
  const avant = serveur.envois;
  for (let i = 0; i < 40; i += 1) mock.timers.tick(1000);
  assert.equal(serveur.envois, avant, cas);
  assert.equal(serveur.ws.readyState, 3, `${cas} : canal fermé, pas rouvert`);
  p.live.close();
}

console.log("direct : ok");
