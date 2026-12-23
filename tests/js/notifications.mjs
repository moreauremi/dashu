// Quand un navigateur relie ses notifications après une reconnexion (frontend/js/notifications.js).
// Sans navigateur :  node tests/js/notifications.mjs
import assert from "node:assert/strict";
import { aRelier, marque } from "../../frontend/js/notifications.js";

const avant = marque("12", "aaaaaaaabbbb");
assert.equal(avant, "12:aaaaaaaa", "le jeton entier n'est pas gardé");
// Même connexion : rien à renvoyer. Même compte, reconnecté : une fois.
assert.equal(aRelier(avant, "12", "aaaaaaaabbbb"), false);
assert.equal(aRelier(avant, "12", "ccccccccdddd"), true);
// Un autre compte du même navigateur (« 1 » et « 12 » compris) : jamais.
assert.equal(aRelier(avant, "7", "ccccccccdddd"), false);
assert.equal(aRelier(avant, "1", "ccccccccdddd"), false);
// Jamais activé ici, ou page sans compte (connexion) : rien.
assert.equal(aRelier(null, "12", "ccccccccdddd"), false);
assert.equal(aRelier(avant, undefined, undefined), false);
