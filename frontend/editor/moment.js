// La note d'un moment (src/dashboard/jour/moment.rs) : ses parties sont des titres de niveau 2, « Avant », « Pendant »
// et « À faire ».

import { TextSelection } from "prosemirror-state";

import { schema } from "./format.js";

const N = schema.nodes;

const nomDePartie = (node) => (node?.type === N.heading && node.attrs.level === 2 ? node.textContent.trim() : null);

/** Pose le curseur sous le titre `nom`, si rien n'y est écrit. La ligne vide ajoutée ne change pas le Markdown. */
export function ecrireSous(view, nom) {
  const { doc, tr } = view.state;
  let fin = null;
  let suite = null;
  doc.forEach((node, debut, i) => {
    if (fin !== null || nomDePartie(node) !== nom) return;
    fin = debut + node.nodeSize;
    suite = doc.maybeChild(i + 1);
  });
  if (fin === null) return;
  const vide = suite?.type === N.paragraph && !suite.content.size;
  if (!vide && suite && nomDePartie(suite) === null) return;
  if (!vide) tr.insert(fin, N.paragraph.create()).setMeta("addToHistory", false);
  view.dispatch(tr.setSelection(TextSelection.create(tr.doc, fin + 1)).scrollIntoView());
}

/** Le nom de la partie où se trouve `pos`, ou null. */
export function partieDe(doc, pos) {
  let nom = null;
  doc.forEach((node, debut) => {
    if (debut < pos) nom = nomDePartie(node) ?? nom;
  });
  return nom;
}
