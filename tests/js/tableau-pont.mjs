// Le pont d'un tableau avec l'app iPhone (frontend/tableau/pont.js) : rien ne part
// deux fois, et seul un lien http(s) passe. `node tests/js/tableau-pont.mjs`
import assert from "node:assert/strict";

const recus = [];
globalThis.window = { webkit: { messageHandlers: { survol: { postMessage: (m) => recus.push(m) } } } };
const { creerPont } = await import("../../frontend/tableau/pont.js");
const lire = () => recus.splice(0);

const pont = creerPont({ postit: () => true });
assert.equal(window.survolTableau.postit(), true);
assert.throws(() => (window.survolTableau.autre = 1));

pont.pret();
pont.pret();
pont.etat("enregistre", false);
pont.etat("enregistre", false);
pont.etat("enregistre", true);
assert.deepEqual(lire(), [
  { type: "pret", version: 1, schema: 1 },
  { type: "etat", valeur: "enregistre", fige: false },
  { type: "etat", valeur: "enregistre", fige: true },
]);

pont.pairs([{ id: 3, nom: "Bob", initiales: "B", couleur: "blue", autre: "x" }]);
assert.deepEqual(lire(), [{ type: "pairs", liste: [{ nom: "Bob", initiales: "B", couleur: "blue" }] }]);

for (const url of ["javascript:alert(1)", "/notes/1", "mailto:a@b.test", "", undefined]) pont.lien(url);
assert.deepEqual(lire(), []);
pont.lien("https://exemple.test");
pont.lien("https://exemple.test");
pont.message("Plein");
pont.message("Plein");
assert.equal(lire().length, 4);

// Hors de l'app, rien ne casse.
delete window.webkit;
pont.titre("Plan");

console.log("tableau-pont : OK");
