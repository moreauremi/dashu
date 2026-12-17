// Test du glissé du bord gauche (frontend/js/geste.js). Sans navigateur :
//   node tests/js/geste.mjs
import assert from "node:assert/strict";
import { navClose, navOpens, navStarts, navStep } from "../../frontend/js/geste.js";

// Départ : seulement dans l'app installée, seulement sur le bord.
assert.equal(navStarts(10, true), true);
assert.equal(navStarts(10, false), false, "Safari : le geste retour d'iOS garde le bord");
assert.equal(navStarts(24, true), false);
assert.equal(navStarts(100, true), false);

// Pas encore tranché sous 12 px dans les deux sens.
assert.deepEqual(navStep("wait", 8, 5, 280), { mode: "wait", progress: 0 });
// Net horizontal vers la droite : le tiroir suit le doigt.
assert.deepEqual(navStep("wait", 28, 4, 280), { mode: "drag", progress: 0.1 });
// Surtout vertical, ou vers la gauche, ou trop en diagonale : annulé, pour de bon.
assert.equal(navStep("wait", 5, 30, 280).mode, "cancel");
assert.equal(navStep("wait", -30, 2, 280).mode, "cancel");
assert.equal(navStep("wait", 30, 25, 280).mode, "cancel");
assert.deepEqual(navStep("cancel", 200, 0, 280), { mode: "cancel", progress: 0 });
// Une fois tranché, la verticale ne l'annule plus ; l'avancement reste dans [0, 1].
assert.equal(navStep("drag", 100, 90, 280).mode, "drag");
assert.equal(navStep("drag", 500, 0, 280).progress, 1);
assert.equal(navStep("drag", -20, 0, 280).progress, 0);

// Fermeture : vers la gauche, même seuil ; vers la droite ou en vertical, rien.
assert.deepEqual(navClose("wait", -28, 4, 280), { mode: "drag", progress: 0.1 });
assert.equal(navClose("wait", 30, 2, 280).mode, "cancel");
assert.equal(navClose("wait", -5, 40, 280).mode, "cancel");
assert.equal(navClose("drag", -140, 0, 280).progress, 0.5);
assert.equal(navClose("drag", 60, 0, 280).progress, 0);

// Relâché : ouvert à 40 % du tiroir.
assert.equal(navOpens(0.39), false);
assert.equal(navOpens(0.4), true);
assert.equal(navOpens(1), true);
console.log("geste : ok");
