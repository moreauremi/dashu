// Une note en direct (frontend/editor/live.js) contre un faux serveur qui suit les règles de src/notes/live.rs, sans
// navigateur :
//   node tests/js/direct.mjs        (après `npm ci --ignore-scripts`)
// Rien ne se perd : longue frappe hors ligne, page quittée pendant qu'un envoi est en route, enregistrement sans réponse.
import assert from "node:assert/strict";
import { mock } from "node:test";
import { EditorState } from "prosemirror-state";
import { Step } from "prosemirror-transform";
import { collab } from "prosemirror-collab";
import { schema, parseMarkdown, toMarkdown } from "../../frontend/editor/format.js";
import { startLive, liveCursors } from "../../frontend/editor/live.js";

mock.timers.enable({ apis: ["setTimeout"] });

const ecouteurs = { addEventListener() {}, removeEventListener() {} };
globalThis.location = { protocol: "http:", host: "essai" };
globalThis.document = { ...ecouteurs, visibilityState: "visible", activeElement: null };
globalThis.window = ecouteurs;

/** Le serveur : une session, une page. `muet` : les messages reçus attendent `traiter()` ; `perdre` : enregistrements ignorés. */
const serveur = {};
const vider = () => Object.assign(serveur, { etapes: [], ids: [], note: "", titre: "", titreEnDirect: "", muet: false, attente: [], ws: null, ferme: false, perdre: 0 });

globalThis.WebSocket = class {
  static OPEN = 1;
  readyState = 0;
  constructor() {
    setTimeout(() => {
      if (serveur.ferme) return this.close();
      this.readyState = 1;
      serveur.ws = this;
      this.dire({ type: "init", epoch: "e", version: serveur.etapes.length, doc: "", steps: serveur.etapes, clientIDs: serveur.ids, title: serveur.titreEnDirect, revision: 0, me: 1, peers: [] });
    }, 1);
  }
  dire(message) {
    if (this.readyState === 1) this.onmessage({ data: JSON.stringify(message) });
  }
  send(texte) {
    serveur.attente.push(JSON.parse(texte));
    // Jamais dans l'appel : une réponse arrive toujours après.
    if (!serveur.muet) setTimeout(traiter, 1);
  }
  close() {
    this.readyState = 3;
    this.onclose?.();
  }
};

function traiter() {
  for (const m of serveur.attente.splice(0)) {
    if (m.type === "title") serveur.titreEnDirect = m.title;
    if (m.type === "steps") {
      if (!m.steps.length || m.steps.length > 1000 || m.version !== serveur.etapes.length) continue;
      const ids = m.steps.map(() => m.clientID);
      serveur.etapes.push(...m.steps);
      serveur.ids.push(...ids);
      serveur.ws.dire({ type: "steps", from: m.version, steps: m.steps, clientIDs: ids });
    }
    if (m.type === "save" ? m.version !== serveur.etapes.length : m.doc === undefined) continue;
    if (serveur.perdre > 0) {
      serveur.perdre -= 1;
      continue;
    }
    serveur.note = m.doc;
    serveur.titre = m.title;
    serveur.ws.dire({ type: "saved", version: serveur.etapes.length, revision: 1, title: m.title, at: "12:00" });
  }
}

function ouvrir() {
  vider();
  const titre = { value: "", addEventListener: (_, f) => (titre.saisie = f), removeEventListener() {} };
  const p = { titre, etat: "", vue: null };
  const vide = () => {
    const doc = parseMarkdown("");
    return doc.childCount ? doc : schema.node("doc", null, [schema.node("paragraph")]);
  };
  p.live = startLive({
    url: "/notes/1/live",
    title: titre,
    setStatus: (etat) => (p.etat = etat),
    toMarkdown,
    buildDoc: (_, etapes) => etapes.reduce((doc, e) => Step.fromJSON(schema, e).apply(doc).doc, vide()),
    createState: (doc, version, clientID) => EditorState.create({ doc, plugins: [collab({ version, clientID }), liveCursors()] }),
    ready: (state) => {
      p.vue = {
        state,
        dispatch(tr) {
          this.state = this.state.apply(tr);
          p.live.afterTransaction(tr);
        },
      };
      return p.vue;
    },
    fallback: () => assert.fail("repli inattendu"),
    readOnly: () => assert.fail("lecture seule inattendue"),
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

console.log("direct : ok");
