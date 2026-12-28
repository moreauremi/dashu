// Éditeur de notes : une seule vue, mise en forme à mesure qu'on écrit,
// comme Notion. « / » ouvre le menu des blocs (titres, listes, cases à
// cocher, tableau, citation, code, lien, image…), une sélection montre la
// barre de mise en forme, et les raccourcis Markdown marchent pendant la
// frappe (« # », « - », « [] », « > », « ``` », « --- », **gras**…).
// Source du bundle static/js/editor.js (voir scripts/build-assets.mjs).
//
// Construit sur ProseMirror (frontend/editor/) ; le Markdown reste le
// format stocké. À chaque modification, le document est réécrit en Markdown
// dans le <textarea> caché du formulaire : ce sont les attributs htmx du
// formulaire qui déclenchent la sauvegarde automatique (2 s). En direct
// (frontend/editor/live.js), la note s'édite à plusieurs par une WebSocket et
// l'enregistrement passe par ce canal ; le formulaire reste le repli. Sinon,
// ce fichier ne parle au serveur que pour la sauvegarde de dernière seconde
// (beacon) et la recherche de notes à lier (GET /cmd/suggest).

import { EditorState, Selection, TextSelection } from "prosemirror-state";
import { EditorView } from "prosemirror-view";
import { Fragment, Slice } from "prosemirror-model";
import { Step } from "prosemirror-transform";
import { collab } from "prosemirror-collab";
import { keymap } from "prosemirror-keymap";
import { baseKeymap } from "prosemirror-commands";
import { history } from "prosemirror-history";
import { dropCursor } from "prosemirror-dropcursor";
import { gapCursor } from "prosemirror-gapcursor";
import { tableEditing, fixTables } from "prosemirror-tables";

import { schema, parseMarkdown, toMarkdown, sliceToMarkdown, safeHref, premiereLigne } from "./editor/format.js";
import { turnInto, insertTable, insertRule, insertText, markdownShortcuts, editorKeys } from "./editor/commands.js";
import { placeholder, trailingParagraph, uploads, uploadFiles, pickFiles, nodeViews } from "./editor/plugins.js";
import { totaux } from "./editor/total.js";
import { slashMenu, floatingTools, setSprite, attachSheet, detachSheet, openHref, pageHeaders } from "./editor/ui.js";
import { startLive, liveCursors, NOTE_TROP_LONGUE, PLUS_ACCES, A_COPIER } from "./editor/live.js";
import { lireSession, suivreSession } from "./editor/session.js";
import { ecrireSous } from "./editor/moment.js";
import { mobileMode } from "./editor/mobile.js";
import { noteNeuve } from "./editor/neuve.js";
import { creerPont } from "./editor/pont.js";
import { images } from "./editor/images.js";
import { adresses } from "./editor/adresses.js";

/** Blocs du menu « / ». `hint` : le raccourci Markdown équivalent. `id` : figé, l'app iPhone le renvoie. */
function slashItems(editLink) {
  const block = (kind, attrs) => (view) => turnInto(view, kind, attrs);
  return [
    { group: "Blocs", id: "texte", label: "Texte", desc: "Un paragraphe simple", icon: "b-text", keys: ["paragraphe", "normal", "text"], run: block("paragraph") },
    { group: "Blocs", id: "titre-1", label: "Titre 1", desc: "Grand titre de partie", icon: "b-h1", hint: "#", keys: ["h1", "heading", "grand"], run: block("heading", { level: 1 }) },
    { group: "Blocs", id: "titre-2", label: "Titre 2", desc: "Titre moyen", icon: "b-h2", hint: "##", keys: ["h2", "heading", "sous-titre"], run: block("heading", { level: 2 }) },
    { group: "Blocs", id: "titre-3", label: "Titre 3", desc: "Petit titre", icon: "b-h3", hint: "###", keys: ["h3", "heading"], run: block("heading", { level: 3 }) },
    { group: "Blocs", id: "puces", label: "Liste à puces", desc: "Une liste simple", icon: "b-list", hint: "-", keys: ["puces", "bullet", "ul"], run: block("bullet") },
    { group: "Blocs", id: "numeros", label: "Liste numérotée", desc: "Une liste avec des numéros", icon: "b-olist", hint: "1.", keys: ["numeros", "ordered", "ol"], run: block("ordered") },
    { group: "Blocs", id: "taches", label: "Liste de tâches", desc: "Des cases à cocher", icon: "tasks", hint: "[]", keys: ["taches", "todo", "to-do", "cases", "cocher", "checkbox"], run: block("task") },
    { group: "Blocs", id: "tableau", label: "Tableau", desc: "Lignes et colonnes", icon: "b-table", keys: ["table", "grille", "colonnes"], run: (view) => insertTable(view) },
    { group: "Blocs", id: "citation", label: "Citation", desc: "Un passage mis en retrait", icon: "b-quote", hint: ">", keys: ["quote", "retrait"], run: block("quote") },
    { group: "Blocs", id: "separateur", label: "Séparateur", desc: "Une ligne entre deux parties", icon: "b-hr", hint: "---", keys: ["ligne", "divider", "hr", "trait"], run: (view) => insertRule(view) },
    { group: "Blocs", id: "code", label: "Bloc de code", desc: "Du code, en police fixe", icon: "code", hint: "```", keys: ["programme", "snippet"], run: block("code_block") },
    { group: "Insérer", id: "lien", label: "Lien", desc: "Une adresse, une note ou un fichier", icon: "link", keys: ["url", "adresse", "note", "fichier", "page"], run: (view) => editLink(view) },
    { group: "Insérer", id: "image", label: "Image", desc: "Envoyer une photo dans l'espace", icon: "image", keys: ["photo", "img", "picture"], run: (view) => pickFiles(view, "image/*") },
    { group: "Insérer", id: "fichier", label: "Fichier", desc: "Joindre un fichier de l'appareil", icon: "paperclip", keys: ["piece jointe", "pdf", "document", "file"], run: (view) => pickFiles(view) },
    {
      group: "Insérer",
      id: "date",
      label: "Date du jour",
      desc: "Écrit la date d'aujourd'hui",
      icon: "calendar",
      keys: ["aujourdhui", "jour", "today"],
      run: (view) => insertText(view, new Date().toLocaleDateString("fr-FR", { day: "numeric", month: "long", year: "numeric" })),
    },
  ];
}

/** Bloc du menu « / » : crée un tableau (src/tableaux) au titre de la note, dans
 *  son espace, et pose son lien. Le lien de la note reste si on en repart. */
function tableauBlanc(form) {
  return {
    group: "Insérer",
    id: "tableau-blanc",
    label: "Tableau blanc",
    desc: "Dessiner à plusieurs, avec un lien ici",
    icon: "whiteboard",
    keys: ["canvas", "dessin", "schema", "postit", "whiteboard"],
    run: async (view) => {
      const titre = form.elements.title.value.trim() || form.elements.title.dataset.nom;
      const body = new URLSearchParams({ titre, space_id: form.dataset.noteSpace, _csrf: form.dataset.csrf });
      // Le serveur renvoie vers le tableau créé.
      const r = await fetch("/tableaux", { method: "POST", body }).catch(() => null);
      const href = r?.ok && new URL(r.url).pathname;
      if (!href || !/^\/tableaux\/\d+$/.test(href)) return insertText(view, "(le tableau n'a pas pu être créé)");
      view.dispatch(view.state.tr.replaceSelectionWith(schema.text(`Tableau : ${titre}`, [schema.marks.link.create({ href })]), false));
    },
  };
}

/** Texte collé : lu comme du Markdown (une liste collée devient une liste).
 *  Dans du code, ou avec Maj (collage sans mise en forme), du texte brut. */
function parsePastedText(text, $context, plain) {
  const clean = text.replace(/\r\n?/g, "\n");
  if ($context.parent.type.spec.code) return clean ? new Slice(Fragment.from(schema.text(clean)), 0, 0) : Slice.empty;
  if ($context.parent.type.spec.tableRole || plain) {
    const lines = clean.split("\n").filter((line) => line.trim());
    if ($context.parent.type.spec.tableRole) {
      const one = lines.join(" ");
      return one ? new Slice(Fragment.from(schema.text(one)), 0, 0) : Slice.empty;
    }
    const paragraphs = lines.map((line) => schema.nodes.paragraph.create(null, schema.text(line)));
    return paragraphs.length ? new Slice(Fragment.from(paragraphs), 1, 1) : Slice.empty;
  }
  const doc = parseMarkdown(clean);
  const content = doc.content;
  const open = (node) => (node && node.isTextblock ? 1 : 0);
  return new Slice(content, open(content.firstChild), open(content.lastChild));
}

/** Le champ du titre. Sur ordinateur, un <textarea> prend la place de l'<input> : un titre long y passe à la ligne ;
 *  l'app iPhone a déjà le sien (templates/appli/note.html). Le téléphone garde l'<input> et ses points de suspension. */
function champTitre(form) {
  let title = form.querySelector("[name=title]");
  if (title?.matches("input") && matchMedia("(min-width: 861px)").matches) {
    const long = document.createElement("textarea");
    for (const { name, value } of title.attributes) if (!["type", "value"].includes(name)) long.setAttribute(name, value);
    long.rows = 1;
    long.value = title.value;
    const actif = document.activeElement === title;
    title.replaceWith(long);
    if (actif) long.focus();
    title = long;
  }
  // Jamais de retour à la ligne dedans : collé, il devient une espace. Avant les autres écouteurs, qui envoient le titre.
  title?.addEventListener("input", () => {
    const uneLigne = (texte) => texte.replace(/\s*[\r\n]+\s*/g, " ");
    if (uneLigne(title.value) === title.value) return;
    const fin = uneLigne(title.value.slice(0, title.selectionEnd)).length;
    title.value = uneLigne(title.value);
    title.setSelectionRange(fin, fin);
  });
  // Safari avant 26.2 : la hauteur suit le texte à la main ; le CSS la borne à deux lignes.
  if (title?.matches("#app textarea") && !CSS.supports("field-sizing", "content")) {
    const grandir = () => {
      title.style.height = "auto";
      title.style.height = `${title.scrollHeight}px`;
    };
    title.addEventListener("input", grandir);
    title.addEventListener("focusout", grandir);
    grandir();
  }
  return title;
}

function initEditor() {
  const host = document.getElementById("editor");
  const spell = host?.dataset.spellcheck !== "off";
  const form = document.getElementById("note-form");
  const page = host?.closest(".editor-page");
  const neuve = form && "neuve" in form.dataset;
  if (!host || !form || !page || host.pmView || host.dataset.starting) return;

  const textarea = form.querySelector("textarea[name=body_md]");
  const title = champTitre(form);
  const revisionField = form.querySelector("input[name=revision]");
  const status = document.getElementById("save-status");
  setSprite(host.dataset.icons);
  attachSheet();

  // App iPhone (templates/appli/note.html) : l'état, les présents et les
  // commandes passent par le pont (frontend/editor/pont.js).
  const pont =
    "pont" in host.dataset
      ? creerPont({ host, title, textarea, revisionField, view: () => view, live: () => live, slash: () => slash, avecPhotos: () => blocks.splice(-1, 0, photo), canEdit: () => !readOnly })
      : null;

  const setStatus = (state, text, etat) => {
    pont?.etat(state, etat);
    if (!status || session.garde()) return;
    status.dataset.state = state;
    status.textContent = text;
  };

  const app = document.getElementById("app");
  const session = suivreSession({
    lire: () => lireSession(location.pathname, app?.dataset.compte),
    poser(jeton) {
      app.setAttribute("hx-headers", JSON.stringify({ ...JSON.parse(app.getAttribute("hx-headers")), "X-CSRF-Token": jeton }));
      form.dataset.csrf = jeton;
      for (const champ of document.querySelectorAll('input[name="_csrf"]')) champ.value = jeton;
    },
    dire() {
      if (!status) return;
      status.dataset.state = "error";
      // App de l'écran d'accueil (iPhone) : pas d'autre onglet, le lien quitterait la note.
      if (navigator.standalone) {
        status.textContent = "Session expirée : copie ton texte, puis reconnecte-toi";
        return;
      }
      const lien = document.createElement("a");
      lien.href = "/login";
      lien.target = "_blank";
      lien.textContent = "Reconnecte-toi";
      status.replaceChildren(lien, " puis reviens ici : ton texte est gardé");
    },
    horsLigne: () => Boolean(live?.offline()),
  });

  // Session en direct (frontend/editor/live.js), ou null : enregistrement
  // classique par le formulaire htmx, avec le garde-fou de version.
  let live = null;
  let view = null;

  let dirty = false;
  // Note neuve : la moindre saisie, même effacée ou pas encore partie, la garde (frontend/editor/neuve.js).
  let touchee = false;
  const toucher = () => {
    touchee = true;
  };
  const markDirty = () => {
    dirty = true;
    if (!live) setStatus("dirty", "Modifications en cours…");
  };

  // Sauvegarde immédiate (Ctrl+S) : en direct, le Markdown part tout de suite ;
  // sinon, le même envoi htmx que l'autosave.
  const flush = () => {
    if (live) live.saveNow();
    else if (window.htmx) window.htmx.trigger(form, "flush");
  };

  const toTitle = () => {
    if (!title) return false;
    title.focus();
    title.setSelectionRange(title.value.length, title.value.length);
    return true;
  };

  // Téléphone : lecture, puis « Modifier » (frontend/editor/mobile.js). Sur
  // ordinateur, toujours modifiable. `readOnly` : lecture seule imposée par la
  // session en direct, que « Modifier » ne lève pas.
  let readOnly = false;
  const mobile = pont
    ? pont.mode
    : mobileMode({
        page,
        title,
        view: () => view,
        flush,
        canEdit: () => !readOnly,
      });

  const { tacheUrl } = form.dataset;
  const creerTache = async (titre) => {
    const body = new URLSearchParams({ titre, _csrf: form.dataset.csrf });
    const r = await fetch(tacheUrl, { method: "POST", headers: pageHeaders(), body }).catch(() => null);
    const [type, detail] = r?.ok ? ["dashu:message", await r.text()] : ["dashu:erreur", "La tâche n'est pas créée : réessaie."];
    document.dispatchEvent(new CustomEvent(type, { detail }));
  };
  const tools = floatingTools(page, tacheUrl && creerTache);
  // App iPhone : la page n'envoie aucun fichier (files.js n'est pas chargé). L'app
  // envoie les photos elle-même, et ajoute ce choix au menu si elle sait le faire.
  const photo = { ...slashItems().find((item) => item.id === "image"), desc: "Prendre ou choisir une photo", run: () => pont.choisirPhoto() };
  const blocks = slashItems(tools.editLink).filter((item) => !pont || !["image", "fichier"].includes(item.id));
  if ("tableaux" in form.dataset) blocks.push(tableauBlanc(form));
  const slash = slashMenu(blocks, page, pont?.menu);
  const plugins = [
    slash.plugin,
    adresses(),
    markdownShortcuts(),
    tableEditing(),
    keymap(editorKeys({ save: flush, link: tools.editLink, toTitle })),
    keymap(baseKeymap),
    history(),
    dropCursor({ class: "ed-drop-cursor", color: false }),
    gapCursor(),
    placeholder(neuve ? "Écris ici…" : undefined),
    trailingParagraph(),
    totaux(),
    uploads(),
    tools.plugin,
    images(page, pont ? pont.agrandir : (fichier) => openHref(`/files/${fichier}`), pont?.photos),
  ];

  /** Document d'un Markdown, toujours construit de la même façon : en direct,
   *  toutes les pages doivent partir du même document pour la version 0. Il se
   *  termine par un paragraphe, et un tableau mal formé (lignes de longueurs
   *  différentes) est complété, sans compter comme une modification. */
  function docOf(markdown) {
    let doc = parseMarkdown(markdown);
    if (doc.lastChild?.type !== schema.nodes.paragraph) {
      doc = doc.copy(doc.content.addToEnd(schema.nodes.paragraph.create()));
    }
    const bare = EditorState.create({ doc });
    const fixed = fixTables(bare);
    return fixed ? bare.apply(fixed).doc : doc;
  }

  const classicState = (doc, selection) => EditorState.create({ doc, plugins, selection });

  /** Plus d'écriture possible : le texte reste affiché, sélectionnable et copiable. */
  const lectureSeule = () => {
    readOnly = true;
    if (title) title.readOnly = true;
    if (!view) createView(classicState(docOf(textarea.value)));
    view.setProps({ editable: () => false });
  };

  /** Sans titre, la note porte le nom de sa première ligne : le champ la montre en gris, rien ne l'écrit. */
  const montrerNom = () => {
    if (!title || pont) return;
    const ligne = premiereLigne(view.state.doc);
    title.dataset.nom = ligne || title.dataset.nomVide;
    title.placeholder = ligne || (neuve ? "Titre (facultatif)" : title.dataset.nomVide);
  };

  function dispatchTransaction(tr) {
    if (live) tr = live.preparer(tr);
    if (!tr) return;
    view.updateState(view.state.apply(tr));
    if (tr.docChanged) {
      touchee = true;
      montrerNom();
    }
    if (live) {
      if (tr.docChanged) textarea.value = toMarkdown(view.state.doc);
      live.afterTransaction(tr);
      pont?.transaction(tr);
      return;
    }
    if (!tr.docChanged) return;
    textarea.value = toMarkdown(view.state.doc);
    // Événement « input » : c'est lui que htmx écoute sur le formulaire.
    textarea.dispatchEvent(new Event("input", { bubbles: true }));
  }

  // Échap pendant que la note se prépare : elle ne prend pas le curseur, sinon le raccourci suivant (« ? ») s'y écrirait.
  let echap = false;
  const onEchap = (event) => (echap ||= event.key === "Escape");
  document.addEventListener("keydown", onEchap);

  function createView(state) {
    document.removeEventListener("keydown", onEchap);
    // Le rendu fait par le serveur (affiché en attendant) laisse la place à
    // l'éditeur.
    host.replaceChildren();
    view = new EditorView(host, {
      state,
      nodeViews,
      attributes: {
        class: "prose note-body",
        "aria-label": "Contenu de la note",
        "aria-multiline": "true",
        role: "textbox",
        // Correcteur orthographique, réglé sur le compte (Réglages ›
        // Apparence) ; autocorrect : la correction en tapant de Safari.
        spellcheck: spell ? "true" : "false",
        autocorrect: spell ? "on" : "off",
      },
      editable: () => !readOnly && mobile.editing(),
      dispatchTransaction,
      clipboardTextParser: parsePastedText,
      clipboardTextSerializer: sliceToMarkdown,
      handlePaste(view, event) {
        const data = event.clipboardData;
        if (data?.files?.length) return uploadFiles(view, data.files);
        const text = data?.getData("text/plain")?.trim();
        const href = text && /^(https?:\/\/|mailto:)\S+$/i.test(text) ? safeHref(text) : null;
        const { selection } = view.state;
        if (!href || selection.$from.parent.type.spec.code) return false;
        // Une adresse collée sur une sélection en fait un lien ; seule, elle
        // s'écrit comme un lien.
        const mark = schema.marks.link.create({ href });
        if (!selection.empty) {
          view.dispatch(view.state.tr.addMark(selection.from, selection.to, mark));
        } else {
          const tr = view.state.tr.replaceSelectionWith(schema.text(text, [mark]), false);
          view.dispatch(tr.removeStoredMark(schema.marks.link).scrollIntoView());
        }
        return true;
      },
      handleDrop(view, event, _slice, moved) {
        const files = event.dataTransfer?.files;
        if (moved || !files?.length) return false;
        const at = view.posAtCoords({ left: event.clientX, top: event.clientY });
        event.preventDefault();
        return uploadFiles(view, files, at ? at.pos : null);
      },
    });
    host.pmView = view;
    delete host.dataset.starting;
    mobile.refresh();
    montrerNom();
    // Note vide : on commence par le titre, sinon (et pour une note neuve)
    // directement dans le texte ; en lecture (téléphone), le clavier ne s'ouvre pas.
    if (pont || echap || !mobile.editing()) return view;
    if (title && !title.value && !neuve && !textarea.value.trim()) title.focus();
    else view.focus();
    // Après `ready` : le direct ne connaît la vue qu'une fois celle-ci rendue.
    if (page.dataset.ecrire) queueMicrotask(() => ecrireSous(view, page.dataset.ecrire));
    return view;
  }

  /** Met un état dans la vue (créée au besoin). */
  const show = (state) => {
    if (view) {
      view.updateState(state);
      return view;
    }
    return createView(state);
  };

  const liveUrl = form.dataset.liveUrl;
  if (liveUrl && "WebSocket" in window) {
    // En attendant la session, le rendu du serveur reste affiché.
    host.dataset.starting = "1";
    live = startLive({
      url: liveUrl,
      title,
      revisionField,
      peersBox: document.getElementById("live-peers"),
      setStatus,
      toMarkdown,
      sonder: session.sonder,
      ...pont?.direct,
      buildDoc(markdown, steps, photo) {
        let doc = photo ? schema.nodeFromJSON(JSON.parse(photo)) : docOf(markdown);
        if (photo) doc.check();
        for (const json of steps) {
          const result = Step.fromJSON(schema, json).apply(doc);
          if (result.failed) throw new Error(result.failed);
          doc = result.doc;
        }
        return doc;
      },
      createState: (doc, version, clientID) =>
        EditorState.create({ doc, plugins: [...plugins, collab({ version, clientID }), liveCursors()] }),
      ready: (state) => {
        const shown = show(state);
        textarea.value = toMarkdown(state.doc);
        pont?.pret();
        return shown;
      },
      fallback(unsaved) {
        live = null;
        if (!view) {
          createView(classicState(docOf(textarea.value)));
          return;
        }
        // Même document, sans le direct : ce qui n'était pas parti
        // s'enregistre par le formulaire, avec le garde-fou de version.
        view.updateState(classicState(view.state.doc, view.state.selection));
        textarea.value = toMarkdown(view.state.doc);
        if (unsaved) {
          dirty = true;
          session.reprendre().then(flush);
        }
      },
      readOnly: lectureSeule,
      relire: () => location.reload(),
      // Pas sous les doigts de celui qui en ajoute une.
      etiquettes() {
        if (!window.htmx || !document.getElementById("note-tags") || document.getElementById("tag-new")?.value) return;
        window.htmx.ajax("GET", location.pathname, { target: "#note-tags", select: "#note-tags", swap: "outerHTML" });
      },
    });
  } else {
    createView(classicState(docOf(textarea.value)));
  }

  if (neuve) for (const type of ["beforeinput", "input", "compositionstart", "paste", "drop"]) page.addEventListener(type, toucher, true);
  const naissance = neuve
    ? noteNeuve({
        form,
        page,
        compte: app?.dataset.compte,
        intacte: () => Boolean(!touchee && !dirty && view && !title.value && !toMarkdown(view.state.doc).trim() && !live?.unsaved() && !live?.offline()),
        figer() {
          title.readOnly = true;
          view.setProps({ editable: () => false });
          return mobile.refresh;
        },
        ecrire() {
          if (view && !view.hasFocus() && document.activeElement !== title) view.focus();
        },
        dire: (texte) => setStatus("saved", texte),
      })
    : null;

  // Titre : Entrée ou flèche bas descend dans le texte, comme dans Notion.
  title?.addEventListener("keydown", (event) => {
    if (event.isComposing) return;
    if (!view) return void (event.key === "Enter" && event.preventDefault());
    if (event.key === "Enter" || (event.key === "ArrowDown" && title.selectionStart === title.value.length)) {
      event.preventDefault();
      view.focus();
      view.dispatch(view.state.tr.setSelection(Selection.atStart(view.state.doc)).scrollIntoView());
    } else if (event.key === "s" && (event.metaKey || event.ctrlKey)) {
      event.preventDefault();
      flush();
    }
  });

  // Clic sous la fin de la note : le curseur va à la fin.
  const scroller = host.closest("[data-note-scroll]");
  const onScrollerDown = (event) => {
    if (!view) return;
    if (event.target !== scroller && !event.target.matches?.(".note-sheet")) return;
    if (event.clientY < view.dom.getBoundingClientRect().bottom) return;
    event.preventDefault();
    view.focus();
    view.dispatch(view.state.tr.setSelection(TextSelection.atEnd(view.state.doc)).scrollIntoView());
  };
  scroller?.addEventListener("mousedown", onScrollerDown);

  // Sauvegarde de dernière seconde quand on quitte la page avec des
  // modifications pas encore envoyées. En direct, elles partent par le canal ;
  // canal fermé (coupure) ou mode classique, par un envoi qui survit à la page
  // (`keepalive`), avec le garde-fou de version : ça passe si personne d'autre
  // n'a modifié la note. Le jeton CSRF part dans le corps (champ _csrf).
  function beacon() {
    if (live) {
      // Dans l'app, ce qui n'est pas parti est déjà un brouillon sur l'iPhone.
      if (live.leaving() || !live.unsaved() || pont) return;
    } else if (!dirty) {
      return;
    }
    const data = new URLSearchParams(new FormData(form));
    data.set("_csrf", form.dataset.csrf || "");
    dirty = false;
    lastChance(data);
  }

  /** La page est souvent seulement cachée (autre onglet) : au retour, elle doit
   *  avoir la nouvelle version de la note, sinon son prochain enregistrement
   *  serait refusé comme venu d'ailleurs. */
  async function lastChance(body) {
    const post = (keepalive) => fetch(form.dataset.saveUrl, { method: "POST", body, keepalive });
    // `keepalive` refuse plus de 64 Ko : une longue note part sans lui.
    const answer = await post(true).catch(() => post(false)).catch(() => null);
    const revision = answer?.ok && /name="revision"[^>]* value="(\d+)"/.exec(await answer.text())?.[1];
    if (revision) form.elements.revision.value = revision;
    else dirty = true;
  }

  // Fermer l'onglet perdrait ce qui n'a pas pu partir : le navigateur demande.
  function onUnload(event) {
    const erreur = status?.dataset.state === "error";
    const stuck = live ? live.unsaved() && (live.offline() || erreur) : dirty && erreur;
    if (stuck && !pont) event.preventDefault();
  }

  form.addEventListener("input", markDirty);

  form.addEventListener("htmx:beforeRequest", (e) => {
    if (e.target !== form) return;
    // En direct, l'enregistrement passe par le canal, pas par le formulaire.
    if (live) {
      e.preventDefault();
      return;
    }
    setStatus("saving", "Enregistrement…");
  });
  // Session finie : htmx partirait vers la connexion, et le texte avec.
  form.addEventListener("htmx:beforeOnLoad", (e) => {
    if (e.target === form && e.detail.xhr.status === 401) e.preventDefault();
  });
  form.addEventListener("htmx:afterRequest", (e) => {
    if (e.target !== form) return;
    if (e.detail.successful) {
      // Le serveur a répondu avec le fragment « Enregistré à HH:MM ».
      dirty = false;
      if (status) status.dataset.state = "saved";
    } else if (e.detail.xhr?.status === 401) {
      session.perdue();
    } else if (e.detail.xhr?.status === 423) {
      // En lecture seule depuis peu (src/verrou.rs) : rien n'a été écrit, le texte reste à copier.
      lectureSeule();
      if (status) {
        status.dataset.state = "error";
        status.textContent = `Lecture seule. ${A_COPIER}`;
      }
    } else if (e.detail.xhr?.status === 404) {
      // La note n'existe plus pour ce compte (retiré de l'espace, note supprimée ou déplacée) : rien n'a été écrit et
      // rien ne le sera. Le texte reste à l'écran, en lecture seule ; aucune autre note n'est créée.
      lectureSeule();
      if (status) {
        status.dataset.state = "error";
        status.textContent = PLUS_ACCES;
      }
    } else if (status) {
      status.dataset.state = "error";
      // 409 : la note a été modifiée ailleurs (espace partagé, autre onglet).
      // Le serveur n'a rien écrit et sa réponse, déjà affichée, dit quoi
      // faire : on la garde.
      if (e.detail.xhr?.status !== 409) {
        status.textContent = e.detail.xhr?.status === 413 ? NOTE_TROP_LONGUE : "Échec de l'enregistrement";
      }
      // 403 : la session a disparu ou changé, le jeton de la page ne vaut plus rien (src/web/csrf.rs).
      if (e.detail.xhr?.status === 403) session.refusee(form.dataset.csrf).then((neuf) => neuf && flush());
    }
  });

  const onHide = () => {
    if (document.visibilityState === "hidden") beacon();
    // De retour de la connexion : en direct, live.js se reconnecte seul.
    else if (session.finie() && !live) session.reprendre().then(flush);
  };
  const onLeave = (e) => {
    // Navigation htmx (hx-boost) vers une autre page pendant qu'on édite, ou
    // commande de la barre « / » (elle peut recharger la page ou en changer).
    const d = e.detail;
    if (d && (d.boosted || d.target === document.body || d.elt?.id === "cmd-form")) beacon();
  };
  document.addEventListener("visibilitychange", onHide);
  window.addEventListener("pagehide", beacon);
  window.addEventListener("beforeunload", onUnload);
  document.body.addEventListener("htmx:beforeRequest", onLeave);

  // Nettoyage quand htmx remplace la page : sans ça les écouteurs globaux
  // s'accumuleraient à chaque note ouverte.
  const observer = new MutationObserver(() => {
    if (host.isConnected) return;
    observer.disconnect();
    naissance?.fin();
    live?.close();
    live = null;
    document.removeEventListener("keydown", onEchap);
    document.removeEventListener("visibilitychange", onHide);
    window.removeEventListener("pagehide", beacon);
    window.removeEventListener("beforeunload", onUnload);
    document.body.removeEventListener("htmx:beforeRequest", onLeave);
    scroller?.removeEventListener("mousedown", onScrollerDown);
    mobile.destroy();
    view?.destroy();
    detachSheet();
  });
  observer.observe(document.body, { childList: true, subtree: true });
}

initEditor();
