// Ligne « Σ Total » d'un tableau (SPEC, « Total d'un tableau ») : la somme de
// chaque colonne, écrite en vrai dans les cellules, donc juste aussi dans le
// Markdown, le PDF et le Word.
//
// Le « Σ » est la marque, seule chose que le Markdown garde : une ligne
// « Total » tapée à la main n'est jamais touchée. En direct, seul celui qui
// modifie le tableau recalcule ; les autres reçoivent le résultat.

import { Plugin, TextSelection } from "prosemirror-state";
import { addRow, isInTable, selectedRect } from "prosemirror-tables";
import { schema } from "./format.js";

const N = schema.nodes;
const LIBELLE = "Σ Total";
const INSECABLE = "\u00a0";
/** Méta des transactions de recalcul : rien que la personne ait écrit. */
export const TOTAL = "total";

// ------------------------------------------------------------- Nombres

/** « -1 234,50 € » : signe, entier (groupé ou non), décimales, unité d'un mot. */
const NOMBRE = /^([-−+]?)\s?(\d{1,3}(?:\s\d{3})+|\d+)(?:[.,](\d+))?(\s?)([\p{L}%€$£°/²³]*)$/u;

function lire(texte) {
  const m = NOMBRE.exec(texte.trim());
  if (!m) return null;
  const [, signe, entier, decimales = "", espace, unite] = m;
  const valeur = BigInt(entier.replace(/\s/g, "") + decimales);
  return { valeur: signe === "-" || signe === "−" ? -valeur : valeur, decimales: decimales.length, espace, unite };
}

/** Somme exacte (entiers, jamais de flottants) des textes qui sont des
 *  nombres, écrite à la française ; null s'il n'y en a aucun. */
export function somme(textes) {
  const nombres = textes.map(lire).filter(Boolean);
  if (!nombres.length) return null;
  const decimales = Math.max(...nombres.map((n) => n.decimales));
  const total = nombres.reduce((t, n) => t + n.valeur * 10n ** BigInt(decimales - n.decimales), 0n);
  const chiffres = String(total < 0n ? -total : total).padStart(decimales + 1, "0");
  const coupe = chiffres.length - decimales;
  const { unite, espace } = nombres[0];
  return (
    (total < 0n ? "-" : "") +
    chiffres.slice(0, coupe).replace(/\B(?=(\d{3})+$)/g, INSECABLE) +
    (decimales ? `,${chiffres.slice(coupe)}` : "") +
    (unite && nombres.every((n) => n.unite === unite) ? (espace && INSECABLE) + unite : "")
  );
}

// ------------------------------------------------------------- Tableau

const estTotal = (table, i) => i > 0 && table.maybeChild(i)?.firstChild?.textContent.trim() === LIBELLE;

const lignesTotal = (table) => Array.from({ length: table.childCount }, (_, i) => i).filter((i) => estTotal(table, i));

export const aTotal = (table) => lignesTotal(table).length > 0;

/** Il faut une colonne pour « Total » et une à additionner, sans cellules
 *  fusionnées (un collage) : les colonnes ne se correspondraient plus. */
export function peutTotaliser(table) {
  const largeur = table.firstChild.childCount;
  let simple = largeur > 1;
  table.forEach((ligne) => {
    if (ligne.childCount !== largeur) simple = false;
    ligne.forEach((c) => {
      if (c.attrs.colspan > 1 || c.attrs.rowspan > 1) simple = false;
    });
  });
  return simple;
}

const debutLigne = (table, debut, i) => {
  for (let k = 0; k < i; k++) debut += table.child(k).nodeSize;
  return debut;
};

function calculer(tr, table, debut) {
  const totaux = lignesTotal(table);
  if (!totaux.length || !peutTotaliser(table)) return;
  // Ni l'en-tête (« 2026 » n'est pas un montant), ni les totaux eux-mêmes.
  const donnees = table.content.content.filter((_, i) => i > 0 && !totaux.includes(i));
  for (const i of totaux) {
    const base = debutLigne(table, debut, i) + 1;
    table.child(i).forEach((cellule, decalage, col) => {
      if (!col) return;
      const texte = cellule.textContent;
      // Sans nombre au-dessus, un ancien total s'efface, mais pas un mot.
      const voulu = somme(donnees.map((l) => l.child(col).textContent)) ?? (lire(texte) ? "" : texte);
      if (voulu === texte) return;
      const de = tr.mapping.map(base + decalage + 1);
      tr.replaceWith(de, de + cellule.content.size, voulu ? schema.text(voulu, cellule.firstChild?.marks) : []);
    });
  }
}

/** Recalcule les tableaux que l'on vient de modifier, dans la même mise à jour
 *  (un seul envoi, une seule annulation). Les étapes des autres ne font rien
 *  écrire ici, sauf si les nôtres, pas encore parties, ont été recalées
 *  par-dessus : les deux totaux se sont croisés, et c'est à nous de le refaire. */
export function totaux() {
  return new Plugin({
    appendTransaction(trs, avant, apres) {
      if (!trs.some((tr) => tr.docChanged)) return null;
      if (trs.some((tr) => tr.getMeta("collab$") && !tr.getMeta("rebased"))) return null;
      const connus = new Set();
      avant.doc.descendants((n) => {
        if (n.type === N.table) connus.add(n);
        return n.type !== N.table;
      });
      const tr = apres.tr;
      apres.doc.descendants((n, pos) => {
        if (n.type === N.table && !connus.has(n)) calculer(tr, n, pos + 1);
        return n.type !== N.table;
      });
      return tr.docChanged ? tr.setMeta(TOTAL, true) : null;
    },
  });
}

// ------------------------------------------------------------- Gestes

/** Une ligne neuve, alignée comme l'en-tête (`addRow` seul oublie l'alignement). */
function insererLigne(tr, rect, i) {
  if (!peutTotaliser(rect.table)) return addRow(tr, rect, i);
  const cellules = rect.table.firstChild.content.content.map((c) => N.table_cell.create({ align: c.attrs.align }));
  return tr.insert(debutLigne(rect.table, rect.tableStart, i), N.table_row.create(null, cellules));
}

/** « Ajouter un total » ou « Retirer le total ». Une dernière ligne « Total »
 *  tapée à la main est reprise, plutôt que comptée puis doublée. */
export function basculerTotal(state, dispatch) {
  if (!isInTable(state)) return false;
  const rect = selectedRect(state);
  const { table, tableStart } = rect;
  if (!aTotal(table) && !peutTotaliser(table)) return false;
  if (!dispatch) return true;
  const tr = state.tr;
  const lignes = lignesTotal(table);
  const fin = table.childCount - 1;
  if (lignes.length) {
    for (const i of lignes.reverse()) {
      const de = debutLigne(table, tableStart, i);
      tr.delete(de, de + table.child(i).nodeSize);
    }
  } else if (fin > 0 && /^total\s*:?$/i.test(table.child(fin).firstChild.textContent.trim())) {
    const cellule = table.child(fin).firstChild;
    const de = debutLigne(table, tableStart, fin) + 2;
    tr.replaceWith(de, de + cellule.content.size, schema.text(LIBELLE, cellule.firstChild.marks));
  } else {
    insererLigne(tr, rect, table.childCount).insert(tableStart + table.content.size + 2, schema.text(LIBELLE));
  }
  dispatch(tr);
  return true;
}

/** Où ajouter une ligne : sous le curseur, mais jamais sous le total. */
const placeLigne = (rect) => (estTotal(rect.table, rect.top) ? rect.top : rect.bottom);

export function ajouterLigne(state, dispatch) {
  if (!isInTable(state)) return false;
  const rect = selectedRect(state);
  dispatch?.(insererLigne(state.tr, rect, placeLigne(rect)));
  return true;
}

/** Entrée, ou Tab en bout de ligne (`tab`), juste au-dessus du total ou dans
 *  le total : une ligne neuve avant lui, avec le curseur. */
export function ligneAvantTotal(state, dispatch, tab) {
  const rect = selectedRect(state);
  const i = placeLigne(rect);
  if (!estTotal(rect.table, i) || (tab && rect.right < rect.map.width)) return false;
  if (dispatch) {
    const tr = insererLigne(state.tr, rect, i);
    // Les cellules neuves sont vides : 2 positions chacune.
    const pos = debutLigne(rect.table, rect.tableStart, i) + 2 + 2 * (tab ? 0 : rect.left);
    dispatch(tr.setSelection(TextSelection.create(tr.doc, pos)).scrollIntoView());
  }
  return true;
}
