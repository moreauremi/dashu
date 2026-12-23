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
//     photo       { action: "choisir" }    « Image » choisie dans le menu « / »
//                 { action: "reessayer" | "retirer", cle }   sur un envoi raté
//     image       { fichier, legende }     à montrer en grand
//                                          ces deux-là seulement après photosNatives()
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
// ouvrirMenu() est le bouton « + » de l'app : il écrit « / » au curseur (« / » seul en
// début de mot, sinon précédé d'une espace) et ouvre le menu ; vrai s'il s'est ouvert,
// faux s'il l'était déjà, si le bloc n'est pas un paragraphe ou un titre, ou si la note
// n'est pas en écriture. fermerMenu() l'efface s'il est encore seul. Une app qui ne
// trouve pas cette commande ne montre pas le bouton.
//
// Les photos : l'app les envoie elle-même, avec son jeton, dans l'espace de la
// note ; la page ne reçoit que le numéro du fichier et n'envoie jamais rien.
// photosNatives() au plus tard en recevant « pret », puis photo(cle, nom) pose
// un repère au curseur (à la fin si personne n'a touché le texte), ou remet en
// envoi celui de `cle` ; photoEnvoyee(cle, fichier, largeur, hauteur) le
// remplace par l'image, une seule fois par fichier ; photoEchouee(cle) montre
// l'échec. Faux : la note n'accepte pas l'écriture (coupure longue, lecture
// seule), ou la clé est inconnue. Un rechargement perd les repères : l'app les repose.

import { redo, redoDepth, undo, undoDepth } from "prosemirror-history";
import { TextSelection } from "prosemirror-state";

import { schema } from "./format.js";
import { listItem, runFormat } from "./mobile.js";
import { insets } from "./ui.js";
import { aRepere, finirRepere, poserRepere } from "./plugins.js";
import { lireAdresse, noeudImage } from "./images.js";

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
export function creerPont({ host, title, textarea, revisionField, view, live, slash, avecPhotos, canEdit }) {
  const post = (message) => window.webkit?.messageHandlers?.survol?.postMessage(message);
  let ready = false;
  let editing = false;
  let frozen = false;
  let current = "";
  let lastSelection = "";
  let nativeMenus = false; // l'app dessine le menu « / »
  let lastMenu = "null";
  let nativePhotos = false; // l'app envoie les photos et les montre en grand
  const photos = new Map(); // clé de l'app -> { nom, ratee, pos }
  let touched = false; // la personne a placé son curseur ou écrit
  for (const type of ["pointerdown", "keydown"]) host.addEventListener(type, () => (touched ||= editing));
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
  // Le titre passe à la ligne, sans retour à la ligne : collé, il devient une
  // espace. Avant les autres écouteurs, qui envoient le titre.
  title.addEventListener("input", () => {
    const uneLigne = (texte) => texte.replace(/\s*[\r\n]+\s*/g, " ");
    if (uneLigne(title.value) === title.value) return;
    const fin = uneLigne(title.value.slice(0, title.selectionEnd)).length;
    title.value = uneLigne(title.value);
    title.setSelectionRange(fin, fin);
  });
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

  // Une photo peut arriver après « OK » : il suffit que la note accepte l'écriture.
  const accepte = () => Boolean(view()) && canEdit() && !frozen;

  function montrerRepere(cle) {
    const { nom, ratee, pos } = photos.get(cle);
    const dire = (action) => post({ type: "photo", action, cle });
    const refaire = () => {
      photos.get(cle).ratee = false;
      montrerRepere(cle);
      dire("reessayer");
    };
    const retirer = () => {
      photos.delete(cle);
      finirRepere(view(), cle);
      dire("retirer");
    };
    poserRepere(view(), { id: cle, name: nom, pos, ...(ratee && { refaire, retirer }) });
  }

  function contient(fichier) {
    let oui = false;
    view().state.doc.descendants((node) => {
      oui ||= lireAdresse(node.attrs.src)?.fichier === fichier;
    });
    return oui;
  }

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
    /** Le bouton « + » de l'app : le menu s'ouvre au curseur, avec « / » écrit comme à la frappe. Faux : déjà ouvert, ou pas ici. */
    ouvrirMenu: () => editable() && Boolean(view()) && slash().open(),
    /** L'app envoie les photos et les montre en grand. */
    photosNatives() {
      if (!nativePhotos) avecPhotos();
      nativePhotos = true;
      return true;
    },
    photo(cle, nom) {
      if (!nativePhotos || !accepte() || typeof cle !== "string" || !cle) return false;
      photos.set(cle, { nom: String(nom || "la photo").slice(0, 200), pos: touched ? view().state.selection.to : undefined });
      montrerRepere(cle);
      return true;
    },
    photoEnvoyee(cle, fichier, largeur, hauteur) {
      if (!photos.has(cle) || !accepte() || !Number.isSafeInteger(fichier) || fichier <= 0) return false;
      photos.delete(cle);
      // L'app a pu être tuée juste après une première pose : jamais deux fois la même.
      finirRepere(view(), cle, contient(fichier) ? null : noeudImage(fichier, "Photo", largeur, hauteur));
      return true;
    },
    photoEchouee(cle) {
      if (!photos.has(cle) || !view()) return false;
      photos.get(cle).ratee = true;
      montrerRepere(cle);
      return true;
    },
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
    photos: () => nativePhotos,
    choisirPhoto: () => post({ type: "photo", action: "choisir" }),
    agrandir: (fichier, legende) => post({ type: "image", fichier, legende }),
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
      // Une nouvelle session du direct a refait l'état de l'éditeur : les repères reviennent, à la fin.
      for (const [cle, photo] of photos) {
        if (aRepere(view().state, cle)) continue;
        photo.pos = undefined;
        montrerRepere(cle);
      }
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
