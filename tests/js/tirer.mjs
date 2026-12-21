// Test de « tirer pour rafraîchir » (frontend/js/tirer.js). Sans navigateur :
//   node tests/js/tirer.mjs
import assert from "node:assert/strict";
import { TIRER_SEUIL, TIRER_FREIN, tirerDeclenche, tirerPas } from "../../frontend/js/tirer.js";

// Trop court pour trancher.
assert.deepEqual(tirerPas("wait", 2, 5), { mode: "wait", progress: 0 });
// Vers le bas : le geste est pris.
assert.equal(tirerPas("wait", 2, 30).mode, "drag");
// Vers le haut ou de côté : jamais pris (défilement ou balayage d'espace).
assert.equal(tirerPas("wait", 0, -30).mode, "cancel");
assert.equal(tirerPas("wait", 40, 30).mode, "cancel");
// Un geste annulé le reste.
assert.deepEqual(tirerPas("cancel", 0, 200), { mode: "cancel", progress: 0 });
// Le doigt est freiné : il faut SEUIL / FREIN px pour remplir le rond.
const plein = TIRER_SEUIL / TIRER_FREIN;
assert.equal(tirerDeclenche(tirerPas("drag", 0, plein - 1).progress), false);
assert.equal(tirerDeclenche(tirerPas("drag", 0, plein).progress), true);
// L'avancement est plafonné, et jamais négatif.
assert.equal(tirerPas("drag", 0, 10000).progress, 1);
assert.equal(tirerPas("drag", 0, -50).progress, 0);
console.log("tirer.mjs : ok");
