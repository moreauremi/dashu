// Deux petites règles de la page d'un tableau : où se pose un post-it qui en recouvrirait un autre
// (frontend/tableau/postit.js) et la couleur de la pastille d'une personne (couleurs.js).
//   node tests/js/tableau-postit.mjs
import assert from "node:assert/strict";
import { decalage } from "../../frontend/tableau/postit.js";
import { teinteCurseur } from "../../frontend/tableau/couleurs.js";

const posé = (x, y, plus = {}) => ({ x, y, isDeleted: false, ...plus });

// Place libre : pas de décalage.
assert.equal(decalage([], 100, 50), 0);
assert.equal(decalage([posé(300, 50)], 100, 50), 0);
// Un post-it déjà là, pile dessous : le suivant descend de 24 px (en x et en y).
assert.equal(decalage([posé(100, 50)], 100, 50), 24);
// Trois touchers : chacun a sa place, on voit les trois.
const pile = [posé(100, 50), posé(124, 74)];
assert.equal(decalage(pile, 100, 50), 48);
// Un objet supprimé ne compte pas ; un objet qui a bougé non plus.
assert.equal(decalage([posé(100, 50, { isDeleted: true })], 100, 50), 0);
assert.equal(decalage([posé(100, 80)], 100, 50), 0);
// Les coordonnées d'un écran zoomé ont des décimales : une différence minuscule compte pour le même point.
assert.equal(decalage([posé(100.0000001, 49.9999999)], 100, 50), 24);

// La teinte est celle d'Excalidraw : hachage de la chaîne, modulo 37, par dizaines.
assert.equal(teinteCurseur(2), 130); // « 2 » : code 50, 50 % 37 = 13
assert.equal(teinteCurseur("2"), teinteCurseur(2));
assert.equal(teinteCurseur(1), 120); // « 1 » : code 49, 49 % 37 = 12
for (const id of [0, 7, 44, 123456789, "abcdefghijklmnopqrstuvwxyz"]) {
  const t = teinteCurseur(id);
  assert.ok(Number.isInteger(t) && t >= 0 && t < 370 && t % 10 === 0, `${id} : ${t}`);
}
// Deux personnes de la même page n'ont pas la même couleur (avec ces numéros).
assert.notEqual(teinteCurseur(1), teinteCurseur(2));

console.log("tableau-postit : OK");
