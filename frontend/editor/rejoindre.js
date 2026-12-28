// Mettre en place dans la page un texte écrit ailleurs (Claude, l'API) : passer d'un document à un autre par de petites
// étapes, là où ils diffèrent seulement. Le curseur de chacun, et ce qu'il tape, restent à leur place.

import { Fragment, Slice } from "prosemirror-model";
import { Selection } from "prosemirror-state";
import { ReplaceStep, Mapping } from "prosemirror-transform";

import { schema } from "./format.js";

const MAX_COMPARAISONS = 1e6; // au-delà, tout ce qui est entre le début et la fin communs est remplacé
const MAX_ETAPES = 400; // au-delà, une seule (coupée si elle est trop longue pour un envoi)

/** Les paires [i, j] gardées de `a` à `b`, dans l'ordre : la plus longue suite commune selon `pareils`. */
function communs(a, b, pareils) {
  const debut = [];
  const fin = [];
  let [n, m] = [a.length, b.length];
  while (debut.length < Math.min(n, m) && pareils(a[debut.length], b[debut.length])) debut.push([debut.length, debut.length]);
  const d = debut.length;
  while (Math.min(n, m) > d && pareils(a[n - 1], b[m - 1])) fin.unshift([(n -= 1), (m -= 1)]);
  const [h, l] = [n - d, m - d];
  if (!h || !l || h * l > MAX_COMPARAISONS) return [...debut, ...fin];
  // `t[i][j]` : combien en commun à partir de là.
  const t = Array.from({ length: h + 1 }, () => new Uint32Array(l + 1));
  const oui = Array.from({ length: h }, () => new Uint8Array(l));
  for (let i = h - 1; i >= 0; i -= 1) {
    for (let j = l - 1; j >= 0; j -= 1) {
      oui[i][j] = pareils(a[d + i], b[d + j]) ? 1 : 0;
      t[i][j] = Math.max(t[i + 1][j], t[i][j + 1], oui[i][j] ? t[i + 1][j + 1] + 1 : 0);
    }
  }
  for (let i = 0, j = 0; i < h && j < l; ) {
    if (oui[i][j] && t[i][j] === t[i + 1][j + 1] + 1) debut.push([d + i++, d + j++]);
    else if (t[i + 1][j] >= t[i][j + 1]) i += 1;
    else j += 1;
  }
  return [...debut, ...fin];
}

/** Les morceaux d'un paragraphe : ses mots, ses blancs, ses images, chacun avec sa mise en forme. */
function morceaux(node) {
  const liste = [];
  node.forEach((enfant, de) => {
    if (!enfant.isText) return void liste.push({ node: enfant, de, a: de + enfant.nodeSize });
    for (const { 0: mot, index } of enfant.text.matchAll(/\s+|[^\s]+/g)) {
      liste.push({ node: enfant.cut(index, index + mot.length), de: de + index, a: de + index + mot.length });
    }
  });
  return liste;
}

const enfants = (node) => Array.from({ length: node.childCount }, (_, i) => node.child(i));
const vide = (node) => node.type === schema.nodes.paragraph && !node.content.size;

/** Les mots de chaque bloc, lus une seule fois : `proches` compare chacun à tous les autres. */
const lus = new WeakMap();
function mots(node) {
  if (!lus.has(node)) lus.set(node, new Set(node.textBetween(0, node.content.size, " ", " ").split(/\s+/).filter(Boolean)));
  return lus.get(node);
}

/** Le même bloc, retouché : même genre, et la moitié au moins des mots du plus court. */
function proches(a, b) {
  if (a.type !== b.type) return false;
  const [court, long] = [mots(a), mots(b)].sort((x, y) => x.size - y.size);
  let [deux, reste] = [0, court.size];
  for (const mot of court) {
    if (deux * 2 >= court.size || (deux + reste) * 2 < court.size) break;
    if (long.has(mot)) deux += 1;
    reste -= 1;
  }
  return deux * 2 >= court.size;
}

/** La longueur du blanc au bout d'un paragraphe : une espace tapée avant le mot suivant, que le Markdown n'écrit pas. */
function blancFinal(node) {
  const dernier = node.lastChild;
  if (node.type.spec.code || !dernier?.isText || schema.marks.code.isInSet(dernier.marks)) return 0;
  const { text: texte } = dernier;
  return texte.length - texte.trimEnd().length;
}

/** Ajoute à `etapes` ([de, a, Fragment], ou [pos, attributs]) ce qui change de `vieux` à `neuf`, dont le contenu commence en `pos`. */
function comparer(vieux, neuf, pos, etapes) {
  if (vieux.inlineContent) {
    const [a, b] = [morceaux(vieux), morceaux(neuf)];
    let [i, j] = [0, 0];
    for (const [x, y] of [...communs(a, b, (p, q) => p.node.eq(q.node)), [a.length, b.length]]) {
      const de = a[i]?.de ?? vieux.content.size;
      const vers = a[x]?.de ?? vieux.content.size;
      // Le blanc final manque au texte venu d'ailleurs : personne ne l'a retiré, il reste.
      const blanc = y === j && x === a.length && vers - de === blancFinal(vieux);
      if ((x > i || y > j) && !blanc) etapes.push([pos + de, pos + vers, neuf.content.cut(b[j]?.de ?? neuf.content.size, b[y]?.de ?? neuf.content.size)]);
      [i, j] = [x + 1, y + 1];
    }
    return;
  }
  const [a, b] = [enfants(vieux), enfants(neuf)];
  const places = [pos];
  for (const node of a) places.push(places.at(-1) + node.nodeSize);
  // Une ligne vide entre deux blocs ne s'écrit pas en Markdown : celle où quelqu'un va écrire reste, telle quelle.
  const garde = (node) => vieux.type === schema.topNodeType && vide(node);
  /** Rien de commun entre ces blocs. */
  const remplacer = (i, x, j, y) => {
    let ajout = Fragment.from(b.slice(j, y));
    let de = i;
    for (let k = i; k <= x; k += 1) {
      if (k < x && !garde(a[k])) continue;
      if (k > de || ajout.size) etapes.push([places[de], places[k], ajout]);
      ajout = Fragment.empty;
      de = k + 1;
    }
  };
  let [i, j] = [0, 0];
  for (const [x, y] of [...communs(a, b, (p, q) => p.eq(q)), [a.length, b.length]]) {
    // Entre deux blocs intacts : ceux qui ont seulement été retouchés, puis le reste.
    const retouches = communs(a.slice(i, x), b.slice(j, y), (p, q) => !garde(p) && proches(p, q)).map(([p, q]) => [i + p, j + q]);
    for (const [p, q] of [...retouches, [x, y]]) {
      remplacer(i, p, j, q);
      if (p < x) {
        if (!a[p].hasMarkup(b[q].type, b[q].attrs)) etapes.push([places[p], b[q].attrs]);
        comparer(a[p], b[q], places[p] + 1, etapes);
      }
      [i, j] = [p + 1, q + 1];
    }
    [i, j] = [x + 1, y + 1];
  }
}

const sansBlanc = (node) => {
  if (node.inlineContent) return node.cut(0, node.content.size - blancFinal(node));
  return node.copy(Fragment.from(enfants(node).map(sansBlanc)));
};
const sansVides = (doc) => doc.copy(Fragment.from(enfants(sansBlanc(doc)).filter((node) => !vide(node))));

/** La transaction qui fait du document de `state` le document `cible`, aux lignes vides et aux blancs finaux près. */
export function rejoindre(state, cible) {
  const etapes = [];
  comparer(state.doc, cible, 0, etapes);
  try {
    if (etapes.length > MAX_ETAPES) throw new Error("trop de retouches");
    const { tr } = state;
    // Depuis la fin : les places d'avant restent justes. Les attributs d'un bloc passent après son contenu.
    for (const [de, a, contenu] of etapes.reverse()) {
      if (contenu) tr.step(new ReplaceStep(de, a, new Slice(contenu, 0, 0)));
      else tr.setNodeMarkup(de, null, a);
    }
    if (sansVides(tr.doc).eq(sansVides(cible))) return tr;
  } catch {
    // Une étape ne passe pas seule (un tableau dont les colonnes changent) : tout d'un coup.
  }
  return state.tr.replaceWith(0, state.doc.content.size, cible.content);
}

/** Les passages que `steps` ont écrits et qui sont encore dans le document obtenu : [de, à], un par étape. */
function parEtape(steps) {
  const maps = steps.map((step) => step.getMap());
  const passages = [];
  maps.forEach((map, i) => {
    const suite = new Mapping(maps.slice(i + 1));
    map.forEach((_de, _a, de, a) => {
      const passage = [suite.map(de, -1), suite.map(a, 1)];
      if (passage[1] > passage[0]) passages.push(passage);
    });
  });
  return passages;
}

/** Ceux qui se touchent n'en font qu'un. */
const reunir = (passages) =>
  passages.sort((x, y) => x[0] - y[0]).reduce((liste, [de, a]) => {
    const dernier = liste.at(-1);
    if (dernier && de <= dernier[1]) dernier[1] = Math.max(dernier[1], a);
    else liste.push([de, a]);
    return liste;
  }, []);

export const ecrits = (steps) => reunir(parEtape(steps));

/** Les étapes `siennes`, faites dans `avant` sans celles de Claude, ont écrit au milieu d'un passage qu'il remplace :
 *  prosemirror-collab les retire avec lui (`passage` : ce qui a mené à `state`). Rend la transaction qui remet leurs mots
 *  à cet endroit, et le curseur après eux. Une étape reste ou s'en va en entier. */
export function remettre(state, avant, siennes, passage) {
  const tr = state.tr;
  const passages = parEtape(siennes);
  const bords = [...new Set(passages.flat())].sort((x, y) => x - y);
  const perdus = bords
    .slice(1)
    .map((a, i) => [bords[i], a])
    .filter(([de, a]) => passages.some((p) => p[0] <= de && a <= p[1]) && passage.mapResult(de, 1).deletedAfter);
  const { head } = avant.selection;
  let curseur = null;
  for (const [de, a] of reunir(perdus)) {
    const signes = (debut) => avant.doc.textBetween(debut, a, "", "\n").length;
    if (!signes(de)) continue;
    const place = tr.mapping.map(passage.map(de, -1));
    tr.replace(place, place, avant.doc.slice(de, a));
    if (head < de || head > a) continue;
    let fin = place;
    tr.mapping.maps.at(-1)?.forEach((_de, _a, _debut, apres) => (fin = apres));
    curseur = Selection.near(tr.doc.resolve(fin), -1).head;
    // Autant de signes après lui qu'avant, sans compter les blocs : remis ailleurs, les mots ont pu changer de paragraphe.
    let suivent = signes(head);
    const feuilles = [];
    tr.doc.nodesBetween(place, fin, (node, pos) => void (node.isLeaf && feuilles.push([Math.max(pos, place), Math.min(pos + node.nodeSize, fin)])));
    while (suivent > 0 && feuilles.length) {
      const [debut, bout] = feuilles.pop();
      curseur = Math.max(debut, bout - suivent);
      suivent -= bout - debut;
    }
  }
  if (curseur !== null) tr.setSelection(Selection.near(tr.doc.resolve(curseur), -1));
  return tr;
}
