// Le pont entre l'éditeur et l'app iPhone (ios/ARCHITECTURE.md, § 3.4). La page
// /app/notes/{id} (templates/appli/note.html) ne montre que le titre et le
// texte : la barre de format, les présents et l'état sont dessinés par l'app.
//
//   page → app : webkit.messageHandlers.survol.postMessage({ type, … })
//     pret        { version, schema }      la note est affichée, à jour
//     etat        { valeur, fige }         enregistre, en_cours, hors_ligne, conflit,
//                                          partie, complet, session
//     selection   { actifs, annuler, retablir }
//     pairs       { liste: [{ nom, initiales, couleur }] }
//     brouillon   { titre, md, revision }  tant que tout n'est pas enregistré
//     confirme    { titre, md }            le serveur a enregistré ce texte-là
//     copie       { titre, md }            un passage perdu à la reconnexion
//     menu        { genre: "blocs", ouvert: true, requete, choix: [{ id, titre, detail, icone, raccourci, groupe }] }
//                 { genre: "blocs", ouvert: false }
//                                          seulement après menusNatifs()
//   app → page : window.survolEditeur (plus bas). Aucune commande ne lit un
//   jeton, un fichier ou autre chose que cette note.
//
// Le menu « / » dessiné par l'app : elle appelle menusNatifs() au plus tard en
// recevant « pret » ; sans cet appel, la page montre le sien. La page garde la
// logique (ouverture, filtre, fermeture) et envoie un message à l'ouverture, à
// chaque changement de la requête et à la fermeture. `choix` est déjà filtré et
// trié, parfois vide ; `icone` est un nom de static/icons.svg ; `detail` et
// `raccourci` peuvent être vides. choisir(id) efface « /requête » et applique le
// bloc, fermerMenu() ferme et laisse le texte : vrai s'ils ont agi, faux si
// l'id est inconnu ou le menu fermé. Entrée au clavier prend le premier choix.

import { redo, redoDepth, undo, undoDepth } from "prosemirror-history";
import { TextSelection } from "prosemirror-state";

import { schema } from "./format.js";
import { listItem, runFormat } from "./mobile.js";
import { insets } from "./ui.js";

const VERSION = 1; // des messages
const SCHEMA = 1; // du document : à augmenter avec frontend/editor/format.js
const DRAFT_DELAY = 1000;
const FREEZE_DELAY = 120000; // coupure longue : la note passe en lecture
const FINISH_TIMEOUT = 6000;
const FORMATS = ["h1", "strong", "em", "bullet", "ordered", "task", "code"];

/** Formats actifs au curseur, dans les mots de `runFormat`. */
export function actifs(state) {
  const { $from, from, to, empty } = state.selection;
  const on = ["strong", "em", "code"].filter((name) => {
    const mark = schema.marks[name];
    return empty ? Boolean(mark.isInSet(state.storedMarks || $from.marks())) : state.doc.rangeHasMark(from, to, mark);
  });
  if ($from.parent.type === schema.nodes.heading && $from.parent.attrs.level === 1) on.push("h1");
  const found = listItem($from);
  if (found) on.push(found.item.attrs.checked != null ? "task" : found.list.type === schema.nodes.ordered_list ? "ordered" : "bullet");
  return on;
}

/** `view()`, `live()` et `slash()` : l'éditeur, sa session et son menu « / », dès qu'ils existent. */
export function creerPont({ title, textarea, revisionField, view, live, slash, canEdit }) {
  const post = (message) => window.webkit?.messageHandlers?.survol?.postMessage(message);
  let ready = false;
  let editing = false;
  let frozen = false;
  let current = "";
  let lastSelection = "";
  let nativeMenus = false; // l'app dessine le menu « / »
  let lastMenu = "null";
  let draftTimer = 0;
  let drafted = false; // l'app garde un brouillon de cette page
  let freezeTimer = 0;

  const editable = () => canEdit() && editing && !frozen;
  const refresh = () => {
    title.readOnly = !editable();
    view()?.setProps({ editable });
  };

  const sendState = () => post({ type: "etat", valeur: current, fige: frozen });
  function etat(state, precise) {
    const next = precise || (state === "saved" ? "enregistre" : "en_cours");
    if (next === "enregistre" && drafted) {
      // L'app n'efface son brouillon que s'il est ce texte-là, à la lettre.
      if (draftTimer) postDraft();
      drafted = false;
      post({ type: "confirme", titre: title.value, md: textarea.value });
    }
    if (next === current) return;
    current = next;
    clearTimeout(freezeTimer);
    frozen = false;
    if (next === "hors_ligne") {
      freezeTimer = setTimeout(() => {
        frozen = true;
        refresh();
        sendState();
      }, FREEZE_DELAY);
    }
    refresh();
    sendState();
  }

  function postDraft() {
    clearTimeout(draftTimer);
    draftTimer = 0;
    drafted = true;
    post({ type: "brouillon", titre: title.value, md: textarea.value, revision: Number(revisionField.value) });
  }
  function sendDraft() {
    clearTimeout(draftTimer);
    draftTimer = 0;
    if (view() && live()?.unsaved()) postDraft();
  }
  // Un au plus par seconde, et le premier tout de suite : l'app peut être tuée.
  const draft = () => {
    if (draftTimer) return;
    sendDraft();
    draftTimer = setTimeout(sendDraft, DRAFT_DELAY);
  };
  title.addEventListener("input", draft);
  document.addEventListener("visibilitychange", () => document.visibilityState === "hidden" && sendDraft());

  function selection() {
    const { state } = view();
    const message = { type: "selection", actifs: actifs(state), annuler: undoDepth(state) > 0, retablir: redoDepth(state) > 0 };
    const key = JSON.stringify(message);
    if (key === lastSelection) return;
    lastSelection = key;
    post(message);
  }

  /** Menu « / » (slashMenu, ui.js) : vrai si l'app le dessine. */
  function menu(open) {
    if (!nativeMenus) return false;
    const key = JSON.stringify(open && [open.query, open.matches.map((item) => item.id)]);
    if (key === lastMenu) return true;
    lastMenu = key;
    const choix = open?.matches.map((item) => ({
      id: item.id,
      titre: item.label,
      detail: item.desc || "",
      icone: item.icon,
      raccourci: item.hint || "",
      groupe: item.group,
    }));
    post({ type: "menu", genre: "blocs", ouvert: Boolean(open), ...(open && { requete: open.query, choix }) });
    return true;
  }

  // La ligne en cours reste entre les barres de l'app et au-dessus du clavier.
  // ProseMirror ne lit ni scroll-padding, ni le décalage de visualViewport.
  const clear = {
    left: 5,
    right: 5,
    get top() {
      return insets().top + (window.visualViewport?.offsetTop || 0);
    },
    get bottom() {
      return insets().bottom - (window.visualViewport?.offsetTop || 0);
    },
  };
  let visibleBottom = 0;
  function onResize() {
    const { offsetTop, height } = window.visualViewport;
    const before = visibleBottom;
    visibleBottom = offsetTop + height;
    const v = view();
    if (!v?.hasFocus()) return;
    // Le clavier s'ouvre : on suit le curseur s'il se voyait, sinon on laisse la personne où elle lit.
    const { top, bottom } = v.coordsAtPos(v.state.selection.head);
    if (bottom > 0 && top < before) v.dispatch(v.state.tr.scrollIntoView());
  }

  const command = (run) => {
    const v = view();
    if (!v || !editable()) return false;
    run(v);
    v.focus();
    return true;
  };

  async function enregistrer() {
    sendDraft();
    live()?.leaving();
    for (const end = Date.now() + FINISH_TIMEOUT; live()?.unsaved() && Date.now() < end; ) await new Promise((r) => setTimeout(r, 100));
    return !live()?.unsaved();
  }

  window.survolEditeur = Object.freeze({
    format: (kind) => FORMATS.includes(kind) && command((v) => runFormat(v, kind)),
    annuler: () => command((v) => undo(v.state, v.dispatch)),
    retablir: () => command((v) => redo(v.state, v.dispatch)),
    /** L'app dessine les menus : la page ne montre plus le sien. */
    menusNatifs() {
      nativeMenus = true;
      return true;
    },
    choisir: (id) => editable() && slash().choose(id),
    fermerMenu: () => slash().close(),
    /** Passe en écriture, le curseur dans le titre s'il est vide, sinon où il était. */
    ecrire() {
      const v = view();
      if (!v || !canEdit()) return false;
      editing = true;
      refresh();
      if (title.value) v.focus();
      else title.focus();
      return true;
    },
    /** L'app passe à l'arrière-plan : tout part maintenant. Vrai si tout est au
     *  serveur ; sinon le brouillon que l'app vient de recevoir fait foi. */
    enregistrer,
    /** « OK » : ferme le clavier, repasse en lecture et enregistre. */
    terminer() {
      editing = false;
      refresh();
      title.blur();
      view()?.dom.blur();
      return enregistrer();
    },
  });

  return {
    etat,
    menu,
    mode: { editing: () => editing, refresh, destroy() {} },
    direct: {
      direct: true,
      onPeers: (others) => post({ type: "pairs", liste: others.map((p) => ({ nom: p.name, initiales: p.initials, couleur: p.color })) }),
      perdu: (titre, md) => post({ type: "copie", titre, md }),
      // La page elle-même répond 404 (supprimée, plus partagée) ou 401 (session finie).
      sonder: () =>
        fetch(location.pathname, { cache: "no-store", redirect: "manual" }).then(
          (r) => (r.status === 404 ? "partie" : r.status === 401 || r.status === 403 || r.type === "opaqueredirect" ? "session" : null),
          () => null,
        ),
    },
    /** La note est affichée : l'app peut montrer la page. */
    pret() {
      refresh();
      if (ready) return;
      ready = true;
      post({ type: "pret", version: VERSION, schema: SCHEMA });
      etat("saved");
      selection();
      view().setProps({ scrollThreshold: clear, scrollMargin: clear });
      if (window.visualViewport) {
        visibleBottom = window.visualViewport.offsetTop + window.visualViewport.height;
        window.visualViewport.addEventListener("resize", onResize);
      }
      // Toucher sous la fin du texte : le curseur va à la fin.
      document.addEventListener("click", (event) => {
        if (event.target !== document.body && event.target !== document.documentElement) return;
        command((v) => v.dispatch(v.state.tr.setSelection(TextSelection.atEnd(v.state.doc))));
      });
    },
    transaction(tr) {
      if (tr.docChanged) draft();
      selection();
    },
  };
}
