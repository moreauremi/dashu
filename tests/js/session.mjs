// La session finie pendant qu'une note est ouverte (frontend/editor/session.js), contre un faux serveur.
// Sans navigateur :  node tests/js/session.mjs
import assert from "node:assert/strict";
import { lireSession, suivreSession } from "../../frontend/editor/session.js";

let reponse;
globalThis.fetch = async (_url, options) => {
  assert.equal(options.headers["HX-Request"], "true");
  if (!reponse) throw new TypeError("hors ligne");
  return new Response(reponse.page ?? "", { status: reponse.status });
};
const page = (compte, jeton) =>
  `<div id="app" class="app" data-compte="${compte}" data-accent="blue" hx-headers='{"X-CSRF-Token":"${jeton}","X-Espace":"perso"}'>`;
const lire = () => lireSession("/notes/1", "12");

// Ce que dit la page de la note.
reponse = { status: 401 };
assert.deepEqual(await lire(), { finie: true, partie: false, jeton: null });
for (const autre of [null, { status: 502 }, { status: 200, page: page(1, "abc") }]) {
  reponse = autre;
  assert.deepEqual(await lire(), { finie: false, partie: false, jeton: null }, "sans réseau, erreur du serveur, ou un autre compte : rien");
}
reponse = { status: 404 };
assert.deepEqual(await lire(), { finie: false, partie: true, jeton: null }, "la note n'existe plus pour ce compte");
reponse = { status: 200, page: page(12, "abc123") };
assert.deepEqual(await lire(), { finie: false, partie: false, jeton: "abc123" });

// L'éditeur : la consigne tient tant que le canal est fermé, puis le jeton neuf arrive.
let ferme = true;
let dits = 0;
let pose = null;
const s = suivreSession({ lire, poser: (jeton) => (pose = jeton), dire: () => dits++, horsLigne: () => ferme });
reponse = null;
assert.equal(await s.sonder(), null);
assert.equal(s.garde(), false, "simple coupure de réseau : « Reconnexion… » s'affiche");
reponse = { status: 404 };
assert.equal(await s.sonder(), "partie", "retiré de l'espace : le canal ne reviendra pas, live.js s'arrête");
assert.equal(dits, 0);
reponse = { status: 401 };
assert.equal(await s.sonder(), null, "live.js continue d'essayer");
assert.equal(dits, 1);
assert.equal(s.garde(), true, "ni « Reconnexion… » ni la frappe n'effacent la consigne");
reponse = { status: 200, page: page(12, "abc123") };
ferme = false;
assert.equal(s.garde(), false, "canal rouvert");
await new Promise((fini) => setTimeout(fini, 10));
assert.equal(pose, "abc123");
assert.equal(s.finie(), false);

// Une réponse arrivée après la reconnexion ne dit rien.
reponse = { status: 401 };
await s.sonder();
assert.equal(dits, 1);

// Sans direct : l'envoi refusé le dit, l'essai suivant reprend un jeton.
s.perdue();
assert.equal(dits, 2);
reponse = { status: 200, page: page(12, "def456") };
await s.reprendre();
assert.equal(pose, "def456");

// Sans direct, une session disparue refuse l'envoi en 403 (le jeton est vérifié avant tout le reste). Un faux
// serveur qui suit cette règle, et l'éditeur qui envoie, puis recommence si `refusee` a posé un jeton neuf.
let enCours = null; // le jeton de la session ouverte, ou null
let duForm = "aaa111";
let envois = 0;
const envoyer = async () => {
  envois += 1;
  assert.ok(envois < 10, "pas de boucle");
  reponse = enCours ? { status: 200, page: page(12, enCours) } : { status: 401 };
  const statut = duForm === enCours && !bloque ? 200 : 403;
  if (statut === 403 && (await f.refusee(duForm))) return envoyer();
  return statut;
};
let bloque = false;
let consignes = 0;
const f = suivreSession({ lire, poser: (jeton) => (duForm = jeton), dire: () => consignes++, horsLigne: () => false });
assert.equal(await envoyer(), 403);
assert.deepEqual([consignes, envois, duForm], [1, 1, "aaa111"], "session disparue : la consigne, un seul envoi");
enCours = "bbb222";
assert.equal(await envoyer(), 200, "reconnecté : l'envoi est refait avec le jeton neuf");
assert.deepEqual([consignes, envois, duForm], [1, 3, "bbb222"]);
// Refusé pour une autre raison, jeton déjà bon : on n'insiste pas.
bloque = true;
assert.equal(await envoyer(), 403);
assert.equal(envois, 4);
