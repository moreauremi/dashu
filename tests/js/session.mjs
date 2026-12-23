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
assert.deepEqual(await lire(), { finie: true, jeton: null });
for (const autre of [null, { status: 404 }, { status: 502 }, { status: 200, page: page(1, "abc") }]) {
  reponse = autre;
  assert.deepEqual(await lire(), { finie: false, jeton: null }, "sans réseau, sans la note, ou un autre compte : rien");
}
reponse = { status: 200, page: page(12, "abc123") };
assert.deepEqual(await lire(), { finie: false, jeton: "abc123" });

// L'éditeur : la consigne tient tant que le canal est fermé, puis le jeton neuf arrive.
let ferme = true;
let dits = 0;
let pose = null;
const s = suivreSession({ lire, poser: (jeton) => (pose = jeton), dire: () => dits++, horsLigne: () => ferme });
reponse = null;
assert.equal(await s.sonder(), null);
assert.equal(s.garde(), false, "simple coupure de réseau : « Reconnexion… » s'affiche");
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
