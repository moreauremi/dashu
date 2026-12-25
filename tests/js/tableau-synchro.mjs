// Ce que la page d'un tableau doit au serveur (frontend/tableau/synchro.js) :
// rien ne part deux fois, rien n'est oublié après une coupure, et un objet
// supprimé par un autre ne revient pas. `node tests/js/tableau-synchro.mjs`
import assert from "node:assert/strict";
import { creerSynchro, tropGrand } from "../../frontend/tableau/synchro.js";

const o = (id, version, versionNonce = 5, plus = {}) => ({ id, version, versionNonce, ...plus });
const ids = ({ lots }) => lots.flatMap((l) => l.objets.map((e) => e.id));

// Un changement part une fois, puis attend sa confirmation.
let s = creerSynchro();
assert.deepEqual(s.accueillir([o("a", 1)], []), []);
let scene = [o("a", 1), o("b", 1)];
let { lots } = s.preparer(scene);
assert.deepEqual(ids({ lots }), ["b"]);
assert.deepEqual(s.preparer(scene).lots, []);
assert(s.enAttente(scene));
s.confirmer(lots[0].n);
assert(!s.enAttente(scene));

// Modifié pendant l'enregistrement : la confirmation de l'ancien ne suffit pas.
scene = [o("a", 1), o("b", 2)];
const [ancien] = s.preparer(scene).lots;
scene = [o("a", 1), o("b", 3)];
const [recent] = s.preparer(scene).lots;
s.confirmer(ancien.n);
assert(s.enAttente(scene));
s.confirmer(recent.n);
assert(!s.enAttente(scene));

// Coupure : « c » n'était pas rangé, il repart ; « b », rangé puis supprimé par
// un autre, s'en va ; « a », changé ailleurs, ne repart pas.
scene = [...scene, o("c", 1)];
s.preparer(scene);
let gardes = s.accueillir([o("a", 4)], scene);
assert.deepEqual(gardes.map((e) => e.id), ["a", "c"]);
assert.deepEqual(ids(s.preparer([o("a", 4), o("c", 1)])), ["c"]);

// Au retour, à version égale, le plus petit nonce est à la page : il repart.
s.accueillir([o("a", 5, 9)], [o("a", 5, 2)]);
assert.deepEqual(ids(s.preparer([o("a", 5, 2)])), ["a"]);
s.accueillir([o("a", 5, 2)], [o("a", 5, 9)]);
assert.deepEqual(s.preparer([o("a", 5, 2)]).lots, []);

// Reçu d'un autre : ne repart pas. Refusé : la version du serveur fait foi.
s.recevoir([o("d", 7)]);
assert.deepEqual(s.preparer([o("a", 5, 2), o("d", 7)]).lots, []);
s.preparer([o("d", 8)]);
s.refuser(["d"], [o("d", 7)]);
assert(!s.enAttente([o("d", 7)]));
assert.deepEqual(ids(s.preparer([o("d", 8)])), ["d"]);

// Un gros ajout part en plusieurs envois, numérotés de suite.
s = creerSynchro();
({ lots } = s.preparer(Array.from({ length: 450 }, (_, i) => o(`e${i}`, 1))));
assert.deepEqual(lots.map((l) => l.objets.length), [200, 200, 50]);
assert.deepEqual(lots.map((l) => l.n), [1, 2, 3]);
const gros = (id, n) => o(id, 1, 5, { t: "x".repeat(n) });
assert.equal(s.preparer([gros("f", 150000), gros("g", 150000)]).lots.length, 2);
assert.deepEqual(s.preparer([gros("h", 300000)]), { lots: [], trop: ["h"] });

// Les tailles se comptent en octets : « é » en pèse deux. Un envoi ne dépasse
// jamais ce que le serveur lit, quelle que soit la langue.
const accents = Array.from({ length: 30 }, (_, i) => o(`l${i}`, 1, 5, { t: "é".repeat(20000) }));
({ lots } = s.preparer(accents));
assert.equal(lots.flatMap((l) => l.objets).length, 30);
for (const l of lots) assert(Buffer.byteLength(l.corps) <= 256 * 1024);
assert.deepEqual(s.preparer([o("m", 1, 5, { t: "é".repeat(150000) })]).trop, ["m"]);
// Ce qui part se relit, même avec une moitié d'émoji.
({ lots } = s.preparer([o("p", 1, 5, { t: "a\ud83d" })]));
assert.deepEqual(JSON.parse(lots[0].corps), { type: "objets", n: lots[0].n, objets: [o("p", 1, 5, { t: "a\ufffd" })] });

// Refusé, mais reparti depuis : la page garde sa version, la réponse suivante
// décide.
s = creerSynchro();
const [premier] = s.preparer([o("a", 1)]).lots;
const [second] = s.preparer([o("a", 2)]).lots;
assert.deepEqual(s.refuser(["a"], [], premier.n), []);
s.confirmer(premier.n);
assert(s.enAttente([o("a", 2)]));
assert.deepEqual(s.preparer([o("a", 2)]).lots, []);
assert.deepEqual(s.refuser(["a"], [], second.n), ["a"]);
// Refusé pour de bon : la confirmation de l'envoi ne le compte pas.
s.confirmer(second.n);
assert(s.enAttente([o("a", 2)]));

// Tableau complet : la page voit le dessin du serveur (même chemin que l'accueil,
// mais sans y entrer), et le revoit à chaque essai. Ses changements non envoyés
// restent à envoyer et ne comptent pas comme enregistrés ; ce que les autres ont
// supprimé disparaît ; à l'entrée, ce qui lui reste part, une fois.
s = creerSynchro();
s.accueillir([o("a", 1), o("b", 1), o("c", 1)], []);
let vue = [o("a", 1), o("b", 1), o("c", 1), o("n", 1)]; // « n » : dessiné ici, jamais envoyé
s.preparer(vue); // « n » est parti, sans réponse : coupure
// Elle revient sur un tableau plein : « b » a été supprimé, « a » a changé ailleurs.
gardes = s.accueillir([o("a", 2), o("c", 1)], vue);
assert.deepEqual(gardes.map((e) => e.id), ["a", "c", "n"]);
assert(s.enAttente(gardes));
assert.deepEqual(s.restants(gardes).map((e) => e.id), ["n"]);
// Rien ne part pendant qu'elle regarde (la page n'envoie qu'une fois entrée) ; le
// prochain essai montre la suppression de « c » et garde « n ».
vue = [o("a", 2), o("n", 1)];
gardes = s.accueillir([o("a", 2)], vue);
assert.deepEqual(gardes.map((e) => e.id), ["a", "n"]);
assert.deepEqual(s.restants(gardes).map((e) => e.id), ["n"]);
// Entrée : « n » part, et lui seul.
gardes = s.accueillir([o("a", 3)], gardes);
assert.deepEqual(ids(s.preparer(gardes)), ["n"]);

// Les bornes d'un objet : ce qu'Excalidraw propose (traits de 1, 2 et 4) passe.
const forme = (width, height, strokeWidth, plus) => ({ width, height, strokeWidth, ...plus });
for (const trait of [0.5, 1, 2, 4]) assert(!tropGrand(forme(20000, -20000, trait)));
for (const grand of [forme(20001, 1, 1), forme(1, -20001, 1), forme(1, 1, 0.4)]) assert(tropGrand(grand));
assert(!tropGrand(forme(30000, 1, 1, { isDeleted: true })));

console.log("tableau-synchro : OK");
