// Réunion (frontend/reunion) : des mots et des tours de parole au texte de la note. Sans navigateur ni modèle :
//   node tests/js/reunion.mjs
import assert from "node:assert/strict";
import { extraits, fusionner, heure, markdown } from "../../frontend/reunion/fusion.mjs";
import { choisir } from "../../frontend/reunion/voix.mjs";

const mot = (text, start, end) => ({ text, start, end });
const tours = [{ debut: 0, fin: 2, voix: 5 }, { debut: 2, fin: 4, voix: 1 }];
const r = fusionner([mot(" Bonjour", 0, 0.5), mot(" à", 0.6, 0.7), mot(" tous.", 0.8, 1.5), mot(" Merci.", 2.2, 3)], tours);
assert.equal(r.personnes, 2);
assert.deepEqual(r.tours.map((t) => [t.personne, t.texte]), [[1, "Bonjour à tous."], [2, "Merci."]]);
// Un mot seul pris par une autre voix entre deux mots de la même : une erreur de bord.
assert.equal(fusionner([mot("a", 1.5, 1.8), mot("b", 2.1, 2.3), mot("c", 1.7, 1.9)], tours).tours.length, 1);
// Sans voix : personne n'est nommé, une longue pause coupe le paragraphe.
assert.deepEqual(fusionner([mot("un", 0, 1), mot("deux", 9, 10)], []).tours.map((t) => t.personne), [0, 0]);
assert.equal(heure(3725), "1:02:05");

// Pour nommer une voix : sa première vraie phrase, coupée à un mot ; sinon sa plus longue prise de parole.
const long = "Je propose de commencer par le calendrier puis de passer au budget et enfin à la répartition des tâches de chacun.";
const dits = [{ personne: 1, debut: 0, texte: "Oui." }, { personne: 2, debut: 3, texte: "Bon, d'accord." }, { personne: 1, debut: 5, texte: long }, { personne: 2, debut: 9, texte: "Non." }];
const [un, deux] = extraits(dits, 2);
assert.equal(un.debut, 5);
assert.ok(un.texte.length <= 91 && un.texte.endsWith("…") && long.startsWith(un.texte.slice(0, -1)) && long[un.texte.length - 1] === " ", un.texte);
assert.deepEqual(deux, { debut: 3, texte: "Bon, d'accord." });

// Rien de ce qui est dit ne devient un lien ni une mise en forme de la note.
const md = markdown({ duree: 65, moments: [12], tours: [{ personne: 1, debut: 0, texte: "[[Note]] <b> *gras*" }], nom: () => "Léa_B" });
assert.ok(md.includes("- 00:12") && md.includes("**Léa\\_B · 00:00**"), md);
assert.ok(md.includes("\\[\\[Note\\]\\] \\<b\\> \\*gras\\*"), md);

// Le résumé passe avant la transcription, sans être échappé ; sans résumé, rien ne change.
const avec = markdown({ duree: 65, moments: [], tours: [], nom: () => "", resume: "## En bref" });
assert.ok(avec.indexOf("\n## En bref\n") > 0 && avec.indexOf("## En bref") < avec.indexOf("## Transcription"), avec);
assert.ok(!md.includes("undefined"));

// La mémoire des voix garde toujours 264 trames, avec les deux personnes entendues.
const garde = choisir(Array.from({ length: 300 }, (_, t) => Float32Array.from({ length: 8 }, (_, p) => (p === (t < 150 ? 0 : 1) ? 0.95 : 0.02))));
assert.equal(garde.length, 264);
assert.ok(garde.some((t) => t < 150) && garde.some((t) => t >= 150 && t < 300));
console.log("reunion : OK");
