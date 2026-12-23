// Les images d'une note. La note ne garde que l'adresse du fichier, avec sa
// taille après « # » (`/files/12/raw#1600x1200`) : le navigateur ne l'envoie
// pas au serveur, et la place est réservée avant que l'image arrive.
//
// Choisie, une image montre sa barre : l'agrandir, écrire une légende (le titre
// Markdown), la supprimer. En lecture, la toucher l'agrandit.

import { NodeSelection, Plugin } from "prosemirror-state";
import { schema } from "./format.js";
import { Floater, el, icon, keepFocus } from "./ui.js";

const N = schema.nodes;
const LEGENDE_MAX = 300;

/** Une taille annoncée vient du texte, donc de n'importe qui : hors de ces
 *  bornes, on l'ignore, sinon elle réserverait un vide immense. */
const plausible = (l, h) => [l, h].every((n) => Number.isInteger(n) && n > 0 && n <= 20000) && Math.max(l / h, h / l) <= 8;

/** Fichier de Survol montré par une image, ou null (autre site, autre adresse). */
export function lireAdresse(src) {
  const match = /^\/files\/(\d+)\/raw(?:#(\d+)x(\d+))?$/.exec(src || "");
  if (!match) return null;
  const [largeur, hauteur] = [Number(match[2]), Number(match[3])];
  return { fichier: Number(match[1]), ...(plausible(largeur, hauteur) && { largeur, hauteur }) };
}

/** L'image d'un fichier de Survol. `largeur` et `hauteur` : facultatives. */
export function noeudImage(fichier, alt, largeur, hauteur) {
  const mesure = plausible(largeur, hauteur) ? `#${largeur}x${hauteur}` : "";
  return N.image.create({ src: `/files/${fichier}/raw${mesure}`, alt });
}

export class ImageView {
  constructor(node) {
    this.node = node;
    this.dom = el("span", { class: "ed-image" });
    this.img = el("img", { src: node.attrs.src, draggable: "false" });
    const connue = lireAdresse(node.attrs.src);
    if (connue?.largeur) {
      this.img.width = connue.largeur;
      this.img.height = connue.hauteur;
      this.dom.classList.add("en-attente");
    }
    // Arrivée, l'image prend sa vraie taille ; ratée, elle ne réserve plus rien.
    const fini = (absente) => {
      this.img.removeAttribute("width");
      this.img.removeAttribute("height");
      this.dom.classList.remove("en-attente");
      this.dom.classList.toggle("is-absente", absente);
    };
    this.img.addEventListener("load", () => fini(false));
    // À la corbeille, ou pas de réseau. Une image d'un autre site garde son texte.
    this.img.addEventListener("error", () => fini(Boolean(connue)));
    this.legende = el("span", { class: "ed-legende" });
    this.dom.append(this.img, this.legende);
    this.sync();
  }

  sync() {
    const { alt, title } = this.node.attrs;
    this.img.alt = alt || "";
    this.legende.textContent = title || "";
    this.legende.hidden = !title;
  }

  update(node) {
    if (node.type !== this.node.type || node.attrs.src !== this.node.attrs.src) return false;
    this.node = node;
    this.sync();
    return true;
  }

  ignoreMutation() {
    return true;
  }
}

/** `agrandir(fichier, legende)` : la montre en grand ; `possible()` : l'app le sait-elle ? */
export function images(host, agrandir, possible = () => true) {
  const grande = (src, legende) => {
    const image = possible() && lireAdresse(src);
    if (image) agrandir(image.fichier, (legende || "").slice(0, LEGENDE_MAX));
    return Boolean(image);
  };
  return new Plugin({
    props: {
      handleDOMEvents: {
        click(view, event) {
          const dom = !view.editable && event.target.closest?.(".ed-image");
          return Boolean(dom) && grande(dom.querySelector("img").getAttribute("src"), dom.querySelector(".ed-legende").textContent);
        },
      },
    },
    view: (view) => new Barre(view, host, grande, possible),
  });
}

class Barre {
  constructor(view, host, grande, possible) {
    this.view = view;
    this.possible = possible;
    this.pop = new Floater(host, "ed-image-bar", "Image");
    this.pop.el.setAttribute("role", "toolbar");
    keepFocus(this.pop.el);
    const bouton = (label, action, nom) => {
      const button = el("button", { type: "button", class: "ed-tool", title: label, "aria-label": label }, nom ? icon(nom) : label);
      button.addEventListener("click", action);
      return button;
    };
    this.grand = bouton("Agrandir", () => {
      const node = this.image();
      if (node) grande(node.attrs.src, node.attrs.title);
    });
    this.ecrire = bouton("Légende", () => this.ouvrir());
    this.retirer = bouton("Supprimer l'image", () => {
      if (this.image()) view.dispatch(view.state.tr.deleteSelection().scrollIntoView());
      view.focus();
    }, "trash");
    this.input = el("input", {
      type: "text",
      class: "ed-link-input",
      placeholder: "Légende",
      "aria-label": "Légende de l'image",
      maxlength: LEGENDE_MAX,
      autocomplete: "off",
      enterkeyhint: "done",
      hidden: true,
    });
    this.input.addEventListener("keydown", (event) => {
      if (event.isComposing || !["Enter", "Escape"].includes(event.key)) return;
      event.preventDefault();
      event.stopPropagation();
      this.fermer(event.key === "Enter");
      view.focus();
    });
    this.input.addEventListener("blur", () => this.fermer(true));
    this.pop.el.append(this.grand, this.ecrire, this.input, this.retirer);
    this.suivre = () => this.update(this.view);
    // En capture : la page de l'app défile, le site fait défiler un panneau.
    document.addEventListener("scroll", this.suivre, { capture: true, passive: true });
    window.visualViewport?.addEventListener("resize", this.suivre);
    this.surFocus = () => setTimeout(this.suivre, 0);
    view.dom.addEventListener("focus", this.surFocus);
    view.dom.addEventListener("blur", this.surFocus);
  }

  image() {
    const { selection } = this.view.state;
    return selection instanceof NodeSelection && selection.node.type === N.image ? selection.node : null;
  }

  update(view) {
    this.view = view;
    if (view.isDestroyed) return;
    const node = view.editable && (this.saisie || view.hasFocus()) ? this.image() : null;
    if (!node) {
      this.saisie = false;
      this.pop.hide();
      return;
    }
    for (const button of [this.ecrire, this.retirer]) button.hidden = Boolean(this.saisie);
    this.grand.hidden = Boolean(this.saisie) || !lireAdresse(node.attrs.src) || !this.possible();
    this.input.hidden = !this.saisie;
    const rect = view.nodeDOM(view.state.selection.from).getBoundingClientRect();
    // Une image plus haute que l'écran garde sa barre en vue.
    const bas = (window.visualViewport?.height ?? innerHeight) - 70;
    this.pop.place({ left: rect.left, top: rect.top, bottom: Math.min(rect.bottom, Math.max(rect.top, bas)) });
  }

  ouvrir() {
    const node = this.image();
    if (!node) return;
    this.saisie = true;
    this.input.value = node.attrs.title || "";
    this.update(this.view);
    this.input.focus();
  }

  fermer(garder) {
    if (!this.saisie) return;
    this.saisie = false;
    const node = this.image();
    const title = this.input.value.trim() || null;
    if (garder && node && title !== node.attrs.title) {
      // Le texte de remplacement suit la légende (lecture native, PDF) ; retirée, il ne la garde pas.
      const alt = title || (node.attrs.alt === node.attrs.title ? "Image" : node.attrs.alt);
      const { from } = this.view.state.selection;
      const tr = this.view.state.tr.setNodeMarkup(from, null, { ...node.attrs, title, alt });
      this.view.dispatch(tr.setSelection(NodeSelection.create(tr.doc, from)));
    }
    this.update(this.view);
  }

  destroy() {
    document.removeEventListener("scroll", this.suivre, { capture: true });
    window.visualViewport?.removeEventListener("resize", this.suivre);
    this.view.dom.removeEventListener("focus", this.surFocus);
    this.view.dom.removeEventListener("blur", this.surFocus);
    this.pop.el.remove();
  }
}
