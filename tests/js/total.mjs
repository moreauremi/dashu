// La ligne « Σ Total » des tableaux d'une note (frontend/editor/total.js), sans navigateur :
//   node tests/js/total.mjs        (après `npm ci --ignore-scripts`)
// Les nombres français, l'aller-retour Markdown, ce qui n'est jamais écrasé, et deux personnes en direct par le vrai
// prosemirror-collab : même document des deux côtés, total juste, et plus rien à envoyer une fois les échanges finis.
import assert from "node:assert/strict";
import { EditorState, TextSelection } from "prosemirror-state";
import { collab, getVersion, receiveTransaction, sendableSteps } from "prosemirror-collab";
import { history, undo } from "prosemirror-history";
import { addColumnAfter, deleteRow } from "prosemirror-tables";
import { parseMarkdown, toMarkdown } from "../../frontend/editor/format.js";
import { ajouterLigne, basculerTotal, ligneAvantTotal, somme, totaux } from "../../frontend/editor/total.js";

const vu = (texte) => texte?.replaceAll("\u00a0", "~"); // l'espace insécable, visible

// ---- Nombres
for (const [entree, attendu] of [
  [["0,1", "0,2"], "0,3"],
  [["1 234,5", "1\u00a0000", "1\u202f000,25"], "3~234,75"],
  [["12,50 €", "7,50 €"], "20,00~€"],
  [["15 %", "5%"], "20~%"],
  [["15%", "5%"], "20%"],
  [["12 €", "3"], "15"],
  [["12 €", "3 %"], "15"],
  [["-5", "−2,5", "- 1"], "-8,5"],
  [["-0,05", "0,02"], "-0,03"],
  [["5", "-5"], "0"],
  [["+3", "12.50"], "15,50"],
  [["999 999", "1"], "1~000~000"],
  [["9007199254740993", "0,1"], "9~007~199~254~740~993,1"],
  [["2 h", "3 h"], "5~h"],
  [["", "abc", "4"], "4"],
  [["12/05", "1 2345", "12h30", "06 12 34 56 78", "10.0.0.1", "-", "3 et 4"], null],
  [["", "abc"], null],
  [[], null],
]) assert.equal(vu(somme(entree) ?? undefined), attendu ?? undefined, JSON.stringify(entree));

// ---- Un éditeur
const plugins = [history(), totaux()];
const ouvrir = (md, plus = []) => EditorState.create({ doc: parseMarkdown(md), plugins: [...plugins, ...plus] });
const tableau = (...lignes) => ["| Poste | Prix |", "| --- | ---: |", ...lignes].join("\n");
/** Position du début du n-ième texte de cellule (toutes les cellules, dans l'ordre). */
function cellule(state, n) {
  let i = 0, trouve = null;
  state.doc.descendants((node, pos) => {
    if (node.type.spec.tableRole === "cell" || node.type.spec.tableRole === "header_cell") if (i++ === n) trouve = { de: pos + 1, a: pos + 1 + node.content.size };
  });
  return trouve;
}
const placer = (state, n) => state.apply(state.tr.setSelection(TextSelection.create(state.doc, cellule(state, n).a)));
const ecrire = (state, n, texte) => { const { de, a } = cellule(state, n); return state.apply(state.tr.insertText(texte, de, a)); };
const faire = (state, commande, ...args) => { let s = state; assert.ok(commande(state, (tr) => (s = s.apply(tr)), ...args)); return s; };
const md = (state) => vu(toMarkdown(state.doc));

let e = placer(ouvrir(tableau("| Pain | 1,20 € |", "| Lait | 0,95 € |")), 3);
e = faire(e, basculerTotal);
assert.equal(md(e), tableau("| Pain | 1,20 € |", "| Lait | 0,95 € |", "| Σ Total | 2,15~€ |"));
// Aller-retour : le même Markdown, et le total vit encore après réouverture.
e = placer(ouvrir(toMarkdown(e.doc)), 3);
assert.equal(md(e), tableau("| Pain | 1,20 € |", "| Lait | 0,95 € |", "| Σ Total | 2,15~€ |"));
e = ecrire(e, 3, "2 €");
assert.match(md(e), /Σ Total \| 2,95~€ \|$/);
// Une seule annulation défait la cellule et le total.
assert.match(md(faire(e, undo)), /1,20 € \|\n.*\n\| Σ Total \| 2,15~€ \|$/);
// Écrire dans le total : il revient. Vider la colonne : cellule vide.
assert.match(md(ecrire(e, 7, "99")), /Σ Total \| 2,95~€ \|$/);
assert.match(md(ecrire(ecrire(e, 3, "?"), 5, "")), /Σ Total \| {2}\|$/);
// Lignes et colonnes : jamais sous le total, la colonne neuve n'a pas de somme.
assert.match(md(faire(placer(e, 7), ajouterLigne)), /Lait.*\n\| {2}\| {2}\|\n\| Σ Total \| 2,95~€ \|$/);
for (const [depuis, tab] of [[5, true], [5, false], [7, true], [7, false]]) {
  const s = faire(placer(e, depuis), ligneAvantTotal, tab);
  assert.equal(s.selection.from, cellule(s, tab ? 6 : 7).de);
  assert.match(md(s), /\| {2}\| {2}\|\n\| Σ Total \| 2,95~€ \|$/);
}
assert.equal(ligneAvantTotal(placer(e, 4), null, true), false, "Tab au milieu d'une ligne : cellule suivante");
assert.match(md(faire(placer(e, 3), addColumnAfter)), /Σ Total \| 2,95~€ \| {2}\|$/);
assert.match(md(faire(placer(e, 3), deleteRow)), /Σ Total \| 0,95~€ \|$/);
// Les cellules neuves suivent l'alignement de l'en-tête (la colonne Prix est à droite).
{
  const s = faire(placer(ouvrir(tableau("| Pain | 1 |")), 3), basculerTotal);
  assert.equal(s.doc.nodeAt(cellule(s, 5).de - 1).attrs.align, "right");
}
// Retirer, et le curseur dans la ligne retirée.
assert.equal(md(faire(placer(e, 7), basculerTotal)), tableau("| Pain | 2 € |", "| Lait | 0,95 € |"));

// ---- Ce que quelqu'un a tapé : intact, tant qu'il ne demande pas un total
const main = tableau("| Pain | 1 |", "| **Total** | 50 |");
assert.equal(md(ecrire(ouvrir(main), 3, "2")), tableau("| Pain | 2 |", "| **Total** | 50 |"));
assert.equal(md(faire(placer(ouvrir(main), 3), basculerTotal)), tableau("| Pain | 1 |", "| **Σ Total** | 1 |"), "sa ligne est reprise, pas doublée");
// Un mot dans le total d'une colonne sans nombre reste.
assert.match(md(ecrire(ouvrir("| a | b | c |\n| --- | --- | --- |\n| x | 1 | y |\n| Σ Total | 1 | à voir |"), 4, "2")), /Σ Total \| 2 \| à voir \|$/);
// Un total périmé (modifié ailleurs) n'est pas réécrit en touchant autre chose.
const perime = `Avant\n\n${tableau("| Pain | 1 |", "| Σ Total | 9 |")}`;
let p = ouvrir(perime);
p = p.apply(p.tr.insertText("!", 1));
assert.match(md(p), /^!Avant[^]*Total \| 9 \|$/);
// Une seule colonne, ou des cellules fusionnées : rien.
assert.equal(basculerTotal(placer(ouvrir("| a |\n| --- |\n| 1 |"), 1), null), false);

// ---- À deux, en direct : un arbitre comme src/notes/live.rs (il accepte des étapes à la version courante, sinon rien)
function session(markdown, n = 2) {
  const etapes = [], auteurs = [];
  const gens = Array.from({ length: n }, (_, i) => ({ state: ouvrir(markdown, [collab({ version: 0, clientID: `c${i}` })]), envois: 0 }));
  return {
    gens,
    recevoir(g) {
      const v = getVersion(g.state);
      if (v < etapes.length) g.state = g.state.apply(receiveTransaction(g.state, etapes.slice(v), auteurs.slice(v), { mapSelectionBackward: true }));
    },
    envoyer(g) {
      const s = sendableSteps(g.state);
      if (!s || s.version !== etapes.length) return false;
      etapes.push(...s.steps);
      auteurs.push(...s.steps.map(() => s.clientID));
      g.envois++;
      return true;
    },
    /** Échange jusqu'au silence ; échoue si ça ne s'arrête pas. */
    calmer() {
      for (let tour = 0; tour < 10; tour++) {
        let bouge = false;
        for (const g of gens) { this.recevoir(g); bouge = this.envoyer(g) || bouge; }
        gens.forEach((g) => this.recevoir(g));
        if (!bouge) return;
      }
      assert.fail("boucle d'écritures");
    },
  };
}
const cree = tableau("| Pain | 10 |", "| Lait | 20 |", "| Σ Total | 30 |");
{
  const s = session(cree);
  const [a, b] = s.gens;
  a.state = ecrire(a.state, 3, "11");
  b.state = ecrire(b.state, 5, "25"); // en même temps
  s.calmer();
  assert.equal(md(a.state), tableau("| Pain | 11 |", "| Lait | 25 |", "| Σ Total | 36 |"));
  assert.equal(md(b.state), md(a.state));
  assert.deepEqual([a.envois, b.envois], [1, 1], "un envoi chacun");
  // Une seule personne modifie : l'autre n'écrit rien.
  a.state = ecrire(a.state, 3, "1");
  s.calmer();
  assert.match(md(b.state), /Σ Total \| 26 \|$/);
  assert.equal(b.envois, 1);
}
{
  // Tirage au hasard, rejouable : trois personnes, frappes et échanges mêlés.
  let graine = 7;
  const hasard = (n) => (graine = (graine * 48271) % 2147483647) % n;
  for (let partie = 0; partie < 200; partie++) {
    const s = session(cree, 3);
    for (let coup = 0; coup < 25; coup++) {
      const g = s.gens[hasard(3)];
      const quoi = hasard(6);
      if (quoi < 3) g.state = ecrire(g.state, [3, 5][hasard(2)], String(hasard(500)));
      else if (quoi === 3) g.state = faire(placer(g.state, 3), ajouterLigne);
      else if (quoi === 4) s.recevoir(g);
      else s.envoyer(g);
    }
    s.calmer();
    const [x, y, z] = s.gens.map((g) => md(g.state));
    assert.ok(x === y && y === z, `partie ${partie} : documents différents`);
    const prix = x.split("\n").slice(2).map((l) => l.split("|")[2].replaceAll("~", ""));
    const total = prix.pop().trim();
    assert.equal(Number(total || 0), prix.reduce((t, v) => t + Number(v), 0), `partie ${partie}\n${x}`);
  }
}
console.log("tests/js/total.mjs : ok");
