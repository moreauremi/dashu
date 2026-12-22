// Les adresses écrites telles quelles (« https://… », « www.… ») :
//   - en tapant une espace ou Entrée après, ou dans un texte collé, elles
//     deviennent un vrai lien ; Ctrl Z rend le texte ;
//   - celles des notes déjà écrites sont affichées comme des liens (décoration),
//     sans changer la note.
// En direct, seule la page où l'on tape ou colle transforme : rien ici ne
// réagit aux modifications des autres.

import { closeHistory } from "prosemirror-history";
import { Fragment, Slice } from "prosemirror-model";
import { Plugin } from "prosemirror-state";
import { Transform } from "prosemirror-transform";
import { Decoration, DecorationSet } from "prosemirror-view";
import { schema } from "./format.js";

const M = schema.marks;
const HORS = "\ufffc"; // ce qui n'est pas du texte libre : lien, code, image

/** Adresses d'un texte : { from, to, href }, et `end`, la fin avant de retirer
 *  la ponctuation (« (voir https://exemple.fr). » donne « https://exemple.fr »). */
export function trouver(text) {
  const found = [];
  for (const match of text.matchAll(/(^|[^\p{L}\p{N}_@/.:-])((?:https?:\/\/|www\.)[^\s<>"«»“”\ufffc]+)/giu)) {
    const from = match.index + match[1].length;
    const end = from + match[2].length;
    let url = match[2];
    if (url.length > 2000) continue; // la boucle est quadratique : un texte piégé figerait la page
    for (;;) {
      const last = url.at(-1);
      const open = { ")": "(", "]": "[", "}": "{" }[last];
      // Une parenthèse fermée dans l'adresse en fait partie : …/Linux_(noyau).
      if (open ? url.split(last).length > url.split(open).length : /[.,;:!?…'’*~`|]/.test(last)) url = url.slice(0, -1);
      else break;
    }
    if (!/^(https?:\/\/[\p{L}\p{N}[]|www\.[\p{L}\p{N}-]+\.[\p{L}\p{N}])/iu.test(url)) continue;
    found.push({ from, to: from + url.length, end, href: /^www/i.test(url) ? `https://${url}` : url });
  }
  return found;
}

/** Adresses nues d'un paragraphe, d'un titre, d'une cellule ; jamais dans du code.
 *  Un bloc ne change pas : le résultat se garde. */
const known = new WeakMap();
function nues(block) {
  let found = known.get(block);
  if (!found) {
    let text = "";
    if (!block.type.spec.code) {
      block.forEach((n) => (text += n.isText && !M.link.isInSet(n.marks) && !M.code.isInSet(n.marks) ? n.text : HORS.repeat(n.nodeSize)));
    }
    known.set(block, (found = trouver(text)));
  }
  return found;
}

/** Adresse nue sous le curseur, comme `linkAt` (ui.js). */
export function nueAt({ $from, empty }) {
  const url = empty && $from.parent.isTextblock && nues($from.parent).find((u) => u.from <= $from.parentOffset && $from.parentOffset <= u.to);
  return url ? { from: $from.start() + url.from, to: $from.start() + url.to, mark: M.link.create({ href: url.href }), nue: true } : null;
}

/** L'adresse qui finit au curseur devient un lien, une fois l'espace ou le
 *  retour à la ligne écrit : une étape à part, que Ctrl Z défait seule. */
function lier(view) {
  const { $from, empty } = view.state.selection;
  const url = empty && $from.parent.isTextblock && nues($from.parent).find((u) => u.end === $from.parentOffset);
  if (!url) return;
  const from = $from.start() + url.from;
  const to = $from.start() + url.to;
  const text = view.state.doc.textBetween(from, to);
  queueMicrotask(() => {
    if (view.isDestroyed) return;
    const { doc, tr } = view.state;
    if (to > doc.content.size || doc.textBetween(from, to) !== text) return;
    if (doc.resolve(from).parent.type.spec.code) return;
    view.dispatch(closeHistory(tr.addMark(from, to, M.link.create({ href: url.href }))));
  });
}

/** Un paragraphe collé, ses adresses en liens. */
function lierBloc(block) {
  const tr = new Transform(block);
  for (const url of nues(block)) tr.addMark(url.from, url.to, M.link.create({ href: url.href }));
  return tr.doc;
}

function lierColle(content) {
  if (content.firstChild?.isInline) return lierBloc(schema.nodes.paragraph.create(null, content)).content;
  const nodes = [];
  content.forEach((node) => nodes.push(node.isTextblock ? lierBloc(node) : node.copy(lierColle(node.content))));
  return Fragment.from(nodes);
}

export function adresses() {
  return new Plugin({
    props: {
      handleTextInput(view, _from, _to, text) {
        if (/^\s$/.test(text)) lier(view);
        return false;
      },
      handleKeyDown(view, event) {
        if (event.key === "Enter" && !event.isComposing) lier(view);
        return false;
      },
      transformPasted(slice, view) {
        const { $from } = view.state.selection;
        if ($from.parent.type.spec.code || M.code.isInSet($from.marks())) return slice;
        return new Slice(lierColle(slice.content), slice.openStart, slice.openEnd);
      },
      decorations({ doc }) {
        const found = [];
        doc.descendants((block, pos) => {
          if (!block.isTextblock) return true;
          for (const url of nues(block)) {
            const attrs = { nodeName: "a", href: url.href, rel: "noopener noreferrer nofollow" };
            found.push(Decoration.inline(pos + 1 + url.from, pos + 1 + url.to, attrs));
          }
          return false;
        });
        return found.length ? DecorationSet.create(doc, found) : null;
      },
    },
  });
}
