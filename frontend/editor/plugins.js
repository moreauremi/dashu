// Petits plugins de l'éditeur : texte d'aide sur la ligne vide, paragraphe
// toujours présent en fin de note, fichiers collés ou lâchés, et l'affichage
// des cases à cocher et des tableaux.

import { Plugin, PluginKey, Selection } from "prosemirror-state";
import { Decoration, DecorationSet } from "prosemirror-view";
import { schema } from "./format.js";
import { ImageView, noeudImage } from "./images.js";
import { sansPosition } from "./exif.js";

const N = schema.nodes;

// --------------------------------------------------- Texte d'aide

const HINTS = {
  heading: (node) => `Titre ${node.attrs.level}`,
  code_block: () => "Code",
};

/** « Tape / pour choisir un bloc » sur la ligne vide du curseur (le CSS ne
 *  l'affiche que si l'éditeur a le focus), et une invite sur une note vide. */
export function placeholder(vide = "Écris, ou tape « / » pour choisir un bloc…") {
  return new Plugin({
    props: {
      decorations(state) {
        const { doc, selection } = state;
        const only = doc.childCount === 1 ? doc.firstChild : null;
        if (only && only.type === N.paragraph && only.content.size === 0) {
          return DecorationSet.create(doc, [
            Decoration.node(0, only.nodeSize, {
              class: "is-empty is-doc-empty",
              "data-placeholder": vide,
            }),
          ]);
        }
        const { $from, empty } = selection;
        const parent = $from.parent;
        if (!empty || !parent.isTextblock || parent.content.size > 0) return null;
        if (parent.type.spec.tableRole) return null;
        const inItem = $from.depth > 1 && $from.node(-1).type === N.list_item;
        const hint = HINTS[parent.type.name]?.(parent) ?? (inItem ? "Liste" : "Tape « / » pour choisir un bloc");
        const pos = $from.before();
        return DecorationSet.create(doc, [
          Decoration.node(pos, pos + parent.nodeSize, { class: "is-empty", "data-placeholder": hint }),
        ]);
      },
    },
  });
}

/** Une note se termine toujours par un paragraphe : après un tableau ou un
 *  bloc de code, on peut cliquer dessous et continuer à écrire. En direct, seule
 *  une modification faite ici l'ajoute : si chaque page réagissait aussi aux
 *  modifications des autres, toutes l'ajouteraient en même temps, et la note
 *  finirait par plusieurs paragraphes vides. */
export function trailingParagraph() {
  return new Plugin({
    appendTransaction(trs, _old, state) {
      if (trs.some((tr) => tr.getMeta("collab$"))) return null;
      const last = state.doc.lastChild;
      if (last && last.type === N.paragraph) return null;
      return state.tr.insert(state.doc.content.size, N.paragraph.create());
    },
  });
}

// ----------------------------------------------------- Fichiers

const uploadKey = new PluginKey("uploads");

/** Le repère d'un envoi : « Envoi de photo.jpg… », ou l'échec et ses deux boutons. */
function repere({ name, raison, refaire, retirer }) {
  const label = document.createElement("span");
  label.className = "ed-uploading";
  label.contentEditable = "false";
  label.setAttribute("role", "status");
  label.textContent = refaire ? `Échec : ${name}. ${raison ? `${raison} ` : ""}` : `Envoi de ${name}…`;
  if (!refaire) return label;
  label.classList.add("is-echec");
  for (const [texte, action] of [["Réessayer", refaire], ["Retirer", retirer]]) {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = texte;
    // Le curseur reste dans le texte.
    button.addEventListener("mousedown", (event) => event.preventDefault());
    button.addEventListener("click", action);
    label.append(button);
  }
  return label;
}

/** Repères des envois en cours ou ratés. Seule la page qui envoie les voit. */
export function uploads() {
  return new Plugin({
    key: uploadKey,
    state: {
      init: () => DecorationSet.empty,
      apply(tr, set) {
        set = set.map(tr.mapping, tr.doc);
        const meta = tr.getMeta(uploadKey);
        if (!meta) return set;
        const found = set.find(null, null, (spec) => spec.id === meta.id);
        set = set.remove(found);
        if (!meta.name) return set;
        const pos = Math.min(found[0]?.from ?? meta.pos ?? Infinity, Selection.atEnd(tr.doc).from);
        return set.add(tr.doc, [Decoration.widget(pos, repere(meta), { id: meta.id, stopEvent: () => true })]);
      },
    },
    props: {
      decorations: (state) => uploadKey.getState(state),
    },
  });
}

const trouver = (state, id) => uploadKey.getState(state).find(null, null, (spec) => spec.id === id)[0];

export const aRepere = (state, id) => Boolean(trouver(state, id));

/** Pose le repère d'un envoi à `pos` (sans `pos`, à la fin), ou remplace sur
 *  place celui de cet `id` ; avec `refaire` et `retirer`, l'envoi a raté (`raison`,
 *  s'il y en a une à dire). */
export function poserRepere(view, { id, name, pos, raison, refaire, retirer }) {
  view.dispatch(view.state.tr.setMeta(uploadKey, { id, name, pos, raison, refaire, retirer }));
}

/** Retire un repère et met `node` à sa place. Si son paragraphe a été supprimé
 *  entre-temps, à la fin de la note : rien ne se perd sans le dire. */
export function finirRepere(view, id, node = null) {
  const found = trouver(view.state, id);
  const tr = view.state.tr.setMeta(uploadKey, { id });
  if (node) {
    const $at = found ? tr.doc.resolve(found.from) : Selection.atEnd(tr.doc).$from;
    const { parent } = $at;
    if (parent.inlineContent && parent.canReplaceWith($at.index(), $at.index(), node.type)) tr.insert($at.pos, node);
    else tr.insert(parent.inlineContent ? $at.after() : $at.pos, N.paragraph.create(null, node)); // dans du code : dessous
  }
  view.dispatch(tr);
}

/** « 2026-11-13-140512 » : nom d'une image collée. */
function stamp() {
  const d = new Date();
  const p = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
}

/** Envoie des fichiers dans l'espace de la note (static/js/files.js) et les
 *  insère à leur place : une image s'affiche, le reste devient un lien. */
export function uploadFiles(view, files, pos = null) {
  if (!files || files.length === 0 || !window.dashuUpload) return false;
  let at = pos;
  for (const file of files) {
    const pasted = !file.name || file.name === "image.png";
    const ext = (file.type.split("/")[1] || "png").replace("jpeg", "jpg");
    const name = pasted ? `collage-${stamp()}.${ext}` : file.name;
    const id = {};
    if (at === null) {
      if (!view.state.selection.empty) view.dispatch(view.state.tr.deleteSelection());
      at = view.state.selection.from;
    }
    const debut = at;
    const image = /^image\/(png|jpeg|gif|webp)$/.test(file.type);
    const envoyer = async () => {
      poserRepere(view, { id, name, pos: debut });
      let raison = "";
      try {
        const [fileId, mesure] = await Promise.all([
          sansPosition(file).then((propre) => window.dashuUpload(propre, name).catch((error) => {
            raison = error.message; // le refus du serveur, en français
            throw error;
          })),
          image ? createImageBitmap(file).catch(() => null) : null,
        ]);
        const node = image
          ? noeudImage(fileId, name, mesure?.width, mesure?.height)
          : schema.text(name, [schema.marks.link.create({ href: `/files/${fileId}` })]);
        mesure?.close();
        if (!view.isDestroyed) finirRepere(view, id, node);
      } catch {
        if (!view.isDestroyed) poserRepere(view, { id, name, raison, refaire: envoyer, retirer: () => finirRepere(view, id) });
      }
    };
    envoyer();
  }
  return true;
}

/** Ouvre le sélecteur de fichiers (menu « / » : Image, Fichier). */
export function pickFiles(view, accept) {
  const input = document.createElement("input");
  input.type = "file";
  input.multiple = true;
  if (accept) input.accept = accept;
  input.hidden = true;
  const at = view.state.selection.from;
  input.addEventListener("change", () => {
    uploadFiles(view, input.files, Math.min(at, view.state.doc.content.size));
    input.remove();
    view.focus();
  });
  // Dans la page : Safari n'ouvre pas le sélecteur d'un champ détaché.
  view.dom.parentNode.append(input);
  input.click();
}

// ------------------------------------------------------- Affichage

/** Élément de liste : une vraie case à cocher pour les tâches. */
class ListItemView {
  constructor(node, view, getPos) {
    this.node = node;
    this.dom = document.createElement("li");
    this.contentDOM = document.createElement("div");
    this.contentDOM.className = "li-body";
    if (node.attrs.checked !== null) {
      this.box = document.createElement("input");
      this.box.type = "checkbox";
      this.box.className = "li-check";
      this.box.setAttribute("aria-label", "Fait");
      this.box.contentEditable = "false";
      this.box.addEventListener("mousedown", (event) => event.preventDefault());
      this.box.addEventListener("click", (event) => {
        event.preventDefault();
        const pos = getPos();
        if (pos == null || !view.editable) return;
        const checked = !this.node.attrs.checked;
        view.dispatch(view.state.tr.setNodeMarkup(pos, null, { ...this.node.attrs, checked }));
      });
      this.dom.append(this.box);
    }
    this.dom.append(this.contentDOM);
    this.sync();
  }

  sync() {
    if (this.node.attrs.checked === null) {
      this.dom.removeAttribute("data-checked");
    } else {
      this.dom.setAttribute("data-checked", String(this.node.attrs.checked));
      this.box.checked = this.node.attrs.checked;
    }
  }

  update(node) {
    if (node.type !== this.node.type) return false;
    // Puce devenue case (ou l'inverse) : on refait l'élément.
    if ((node.attrs.checked === null) !== (this.node.attrs.checked === null)) return false;
    this.node = node;
    this.sync();
    return true;
  }

  stopEvent(event) {
    return event.target === this.box;
  }

  ignoreMutation(mutation) {
    return mutation.target === this.box || (mutation.type === "attributes" && mutation.target === this.dom);
  }
}

/** Tableau : défile de côté s'il est plus large que la note. */
class TableView {
  constructor() {
    this.dom = document.createElement("div");
    this.dom.className = "table-wrap";
    // Une zone qui défile doit s'atteindre au clavier (WCAG 2.1.1) et avoir un nom.
    this.dom.tabIndex = 0;
    this.dom.setAttribute("role", "region");
    this.dom.setAttribute("aria-label", "Tableau");
    const table = document.createElement("table");
    this.contentDOM = document.createElement("tbody");
    table.append(this.contentDOM);
    this.dom.append(table);
  }

  update(node) {
    return node.type === N.table;
  }

  ignoreMutation(mutation) {
    return mutation.type === "attributes" && (mutation.target === this.dom || mutation.target === this.contentDOM.parentNode);
  }
}

export const nodeViews = {
  list_item: (node, view, getPos) => new ListItemView(node, view, getPos),
  table: () => new TableView(),
  image: (node) => new ImageView(node),
};
