// Téléphone (moins de 861 px) : une note s'ouvre en lecture ; « Modifier »
// passe en édition (clavier, barre du bas cachée, barre de mise en forme au-
// dessus du clavier), « OK » en sort. Sur ordinateur, l'éditeur est toujours
// modifiable et ce module ne change rien. L'éditeur lui-même n'est pas touché :
// on rhabille le sien (propriété `editable` de ProseMirror).
//
// Gabarit : templates/notes/edit.html (data-mode, data-edit-toggle, .fmt-bar).
// Style : « Notes, téléphone » dans static/css/app.css.

import { toggleMark } from "prosemirror-commands";

import { schema } from "./format.js";
import { turnInto } from "./commands.js";

const N = schema.nodes;

/** Plus petit écran « ordinateur » : le même seuil que le CSS. */
const PHONE = "(max-width: 860px)";

/** Ancêtre du curseur qui est un élément de liste, ou null. */
export function listItem($from) {
  for (let d = $from.depth; d > 0; d--) if ($from.node(d).type === N.list_item) return { item: $from.node(d), list: $from.node(d - 1) };
  return null;
}

/** Commande d'un bouton de la barre : celles du menu « / » et de la barre de
 *  sélection, qui se défont au second appui. */
export function runFormat(view, kind) {
  const { state } = view;
  const { $from } = state.selection;
  if (kind === "strong" || kind === "em" || kind === "code") return toggleMark(schema.marks[kind])(state, view.dispatch);
  if (kind === "h1") {
    const same = $from.parent.type === N.heading && $from.parent.attrs.level === 1;
    return turnInto(view, same ? "paragraph" : "heading", { level: 1 });
  }
  const found = listItem($from);
  const same =
    found &&
    (kind === "task" ? found.item.attrs.checked != null : found.item.attrs.checked == null && found.list.type === (kind === "ordered" ? N.ordered_list : N.bullet_list));
  turnInto(view, same ? "paragraph" : kind);
}

/**
 * @param {object} o
 * @param {HTMLElement} o.page       .editor-page
 * @param {HTMLInputElement|null} o.title
 * @param {() => import("prosemirror-view").EditorView|null} o.view
 * @param {() => void} o.flush       enregistre tout de suite
 * @param {() => boolean} o.canEdit  faux si la session en direct impose la lecture seule
 * @returns {{ editing: () => boolean, refresh: () => void, destroy: () => void }}
 */
export function mobileMode({ page, title, view, flush, canEdit }) {
  const mq = matchMedia(PHONE);
  const toggle = page.querySelector("[data-edit-toggle]");
  const bar = document.querySelector(".fmt-bar");
  let editing = page.dataset.mode !== "lecture";
  // Position de la barre : la hauteur du clavier, mesurée sur le viewport
  // visuel, passe dans --kb par une feuille construite (la CSP interdit le style en ligne).
  const sheet = new CSSStyleSheet();
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  const vv = window.visualViewport;
  const zoom = () => parseFloat(getComputedStyle(document.getElementById("app") || document.body).getPropertyValue("--zoom")) || 1;
  const keyboard = () => {
    const kb = vv && mq.matches && editing ? Math.max(0, innerHeight - vv.height - vv.offsetTop) : 0;
    sheet.replaceSync(`:root { --kb: ${kb / zoom()}px; --safe: ${kb > 0 ? 0 : 1}; }`);
  };

  const render = () => {
    const edit = editing || !mq.matches;
    page.dataset.mode = edit ? "edition" : "lecture";
    if (title) title.readOnly = !edit;
    if (toggle) toggle.textContent = editing ? "Terminé" : "Modifier";
    if (bar) bar.hidden = !(mq.matches && editing);
    const v = view();
    v?.setProps({ editable: () => canEdit() && edit });
    // Le curseur ne doit pas passer sous la barre : la marge de défilement de
    // ProseMirror la compte.
    v?.setProps({ scrollMargin: { top: 8, left: 8, right: 8, bottom: mq.matches && editing ? 96 : 8 } });
    keyboard();
  };

  const onToggle = () => {
    editing = !editing;
    render();
    if (editing) view()?.focus();
    else {
      flush();
      view()?.dom.blur();
      title?.blur();
    }
  };
  toggle?.addEventListener("click", onToggle);

  // Les boutons de la barre gardent le focus du texte (sinon le clavier se ferme).
  const keep = (event) => event.preventDefault();
  bar?.addEventListener("pointerdown", keep);
  bar?.addEventListener("mousedown", keep);
  const onBar = (event) => {
    const button = event.target.closest?.("[data-fmt]");
    const v = view();
    if (!button || !v) return;
    runFormat(v, button.dataset.fmt);
    v.focus();
  };
  bar?.addEventListener("click", onBar);

  vv?.addEventListener("resize", keyboard);
  vv?.addEventListener("scroll", keyboard);
  mq.addEventListener("change", render);
  render();

  return {
    editing: () => editing || !mq.matches,
    refresh: render,
    destroy() {
      toggle?.removeEventListener("click", onToggle);
      bar?.removeEventListener("click", onBar);
      bar?.removeEventListener("pointerdown", keep);
      bar?.removeEventListener("mousedown", keep);
      vv?.removeEventListener("resize", keyboard);
      vv?.removeEventListener("scroll", keyboard);
      mq.removeEventListener("change", render);
      document.adoptedStyleSheets = document.adoptedStyleSheets.filter((s) => s !== sheet);
      if (bar) bar.hidden = true;
    },
  };
}
