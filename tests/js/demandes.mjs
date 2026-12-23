// La feuille « Nouvelle conversation » (frontend/js/demandes.js) : quand la demande par @nom est la seule suite.
// Sans navigateur :  node tests/js/demandes.mjs
import assert from "node:assert/strict";
import { demandeSeule, personneAucune } from "../../frontend/js/demandes.js";

// Un @nom en entier et personne de coché : Entrée envoie la demande, « Continuer » se cache.
assert.equal(demandeSeule(0, true), true);
// Quelqu'un est coché : la conversation ou le groupe passent avant, rien ne change.
assert.equal(demandeSeule(1, true), false);
assert.equal(demandeSeule(3, true), false);
// Pas d'@nom proposé (texte sans arobase, groupe, compte d'école) : Entrée garde son sens d'avant.
assert.equal(demandeSeule(0, false), false);
assert.equal(demandeSeule(2, false), false);

// Un compte qui reçoit des demandes apprend comment joindre quelqu'un hors de ses espaces ; les autres, rien de plus.
assert.match(personneAucune(true), /@nom en entier/);
assert.equal(personneAucune(false), "Personne à ce nom.");
// La même phrase, que le @nom existe ou non : elle ne dépend d'aucune réponse du serveur.
assert.equal(personneAucune(true), personneAucune(true));

console.log("demandes : OK");
