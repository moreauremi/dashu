// Notes en temps réel (SPEC, « Notes en temps réel ») : la note se connecte
// au serveur par une WebSocket (/notes/{id}/live) et s'édite à plusieurs.
//
// Le module officiel prosemirror-collab fait le travail délicat : il garde
// les modifications locales pas encore confirmées par le serveur et les
// recale par-dessus celles des autres. Ce fichier s'occupe du reste :
//   * la connexion, la reconnexion après une coupure, le repli sur
//     l'enregistrement classique quand le direct n'est pas possible ;
//   * l'envoi des étapes (une seule fois par version, renvoi si rien ne
//     revient), la réception de celles des autres ;
//   * l'enregistrement : une seconde après une modification confirmée (ou
//     toutes les 4 secondes sans pause), le Markdown de la note à sa version
//     confirmée part au serveur. Une page suffit pour tout le monde : les
//     autres s'en passent dès que leurs mots y sont ;
//   * le titre, les présents et les curseurs des autres ;
//   * les derniers mots d'une page fermée pendant qu'un autre écrivait : le
//     serveur les confie à une page ouverte, qui les recale (`relay`) ;
//   * un texte écrit ailleurs (Claude, l'API) : le serveur le confie à une page,
//     qui en fait des étapes (`texte`). Ce que chacun tape au même moment reste,
//     même dans un passage que ce texte remplace (`remettre`) ;
//   * la photo du document que demande le serveur quand les étapes prennent
//     trop de mémoire (`photo`) : les suivants en partent.
//
// Le serveur ne lit pas les étapes et sert d'arbitre (src/notes/live.rs).

import { EditorState, Plugin, PluginKey, Selection, TextSelection } from "prosemirror-state";
import { Decoration, DecorationSet } from "prosemirror-view";
import { Slice } from "prosemirror-model";
import { Mapping, ReplaceStep, Step } from "prosemirror-transform";
import { collab, receiveTransaction, sendableSteps, getVersion } from "prosemirror-collab";

import { schema } from "./format.js";
import { TOTAL, totaux } from "./total.js";
import { ecrits, rejoindre } from "./rejoindre.js";

/** Méta que prosemirror-collab pose sur une transaction venue du serveur. */
const REMOTE = "collab$";

/** L'identifiant du serveur pour les étapes d'un texte écrit ailleurs (src/notes/live.rs). */
const ecritAilleurs = (id) => String(id).startsWith("ailleurs-");

/** Vrai pour une transaction qui applique les modifications d'un autre. */
export const isRemote = (tr) => Boolean(tr.getMeta(REMOTE));

const SAVE_DELAY = 1000; // enregistrement, après la dernière modification confirmée
const SAVE_MAX = 4000; // le même, si la frappe ne s'arrête pas
const SAVE_BACKUP = 10000; // les mots d'un autre, si lui ne les enregistre pas
const SAVE_SPREAD = 600; // au hasard, par autre personne qui écrit : une page passe avant les autres
const CURSOR_DELAY = 80; // envoi de la position du curseur
const TITLE_DELAY = 250; // envoi du titre pendant la frappe
const FIRST_TIMEOUT = 4000; // sans réponse : enregistrement classique
const RESEND_DELAY = 2500; // étapes envoyées sans retour : renvoi
const MAX_RETRY_DELAY = 15000; // reconnexion : 1 s, 2 s, 4 s… jusqu'à 15 s
const MAX_STEPS = 1000; // étapes par envoi : au-delà, le serveur les ignore (MAX_STEPS_PER_MESSAGE)
const MAX_MESSAGE = 1 << 20; // taille d'un envoi : au-delà, le serveur coupe
const MAX_LOT = MAX_MESSAGE - 1024; // les étapes d'un envoi, sans ce qui les entoure
const SANS_RESEAU = "Pas de connexion, ton texte partira au retour du réseau";
const SANS_RESEAU_RIEN = "Pas de connexion pour l'instant"; // rien d'écrit en attente : on ne promet rien à envoyer
const IMAGE_REFUSEE = "Image trop lourde pour être collée dans le texte : ajoute-la comme fichier";
export const PLUS_ACCES = "Tu n'as plus accès à cette note";
export const A_COPIER = "Tes derniers mots ne sont pas enregistrés : copie-les, puis recharge la page.";
export const NOTE_TROP_LONGUE = "Note trop longue pour être enregistrée : retire une image collée, ou coupe-la en deux notes";
const MAX_BAD_STEPS = 3; // étapes illisibles reçues : on abandonne le direct
// App iPhone (`direct`) : un tunnel laisse un canal ouvert mais muet.
const INIT_TIMEOUT = 10000; // connexion sans réponse : on recommence
const MAX_SILENCE = 3; // renvois sans aucune réponse : le canal est mort
const SAVE_TIMEOUT = 8000; // enregistrement sans réponse : idem
const LONG_SLEEP = 20000; // app restée en arrière-plan : le canal est à refaire

// ------------------------------------------------------------- Curseurs

const cursorsKey = new PluginKey("liveCursors");

/** Curseurs et sélections des autres personnes présentes. État : une Map
 *  id → { name, color, anchor, head }, recalée à chaque modification. */
export function liveCursors() {
  return new Plugin({
    key: cursorsKey,
    state: {
      init: () => new Map(),
      apply(tr, peers) {
        let next = peers;
        if (tr.docChanged && peers.size) {
          next = new Map();
          for (const [id, p] of peers) {
            next.set(id, p.head == null ? p : { ...p, anchor: tr.mapping.map(p.anchor), head: tr.mapping.map(p.head) });
          }
        }
        const meta = tr.getMeta(cursorsKey);
        if (meta?.peers) {
          // Liste des présents : on garde la position de ceux qui restent.
          const kept = new Map();
          for (const p of meta.peers) {
            const old = next.get(p.id);
            const cursor = p.cursor ?? old;
            kept.set(p.id, { name: p.name, color: p.color, anchor: cursor?.anchor ?? null, head: cursor?.head ?? null });
          }
          next = kept;
        } else if (meta?.cursor) {
          const { id, anchor, head } = meta.cursor;
          const p = next.get(id);
          if (p) {
            next = new Map(next);
            next.set(id, { ...p, anchor, head });
          }
        }
        return next;
      },
    },
    props: {
      decorations(state) {
        const peers = cursorsKey.getState(state);
        if (!peers.size) return null;
        const size = state.doc.content.size;
        const clamp = (n) => Math.max(0, Math.min(size, Number(n) || 0));
        const decorations = [];
        for (const [id, p] of peers) {
          if (p.head == null) continue;
          const head = clamp(p.head);
          const anchor = clamp(p.anchor ?? p.head);
          const from = Math.min(head, anchor);
          const to = Math.max(head, anchor);
          if (from < to) decorations.push(Decoration.inline(from, to, { class: "live-sel", "data-accent": p.color }));
          decorations.push(Decoration.widget(head, () => caret(p), { key: `live-${id}-${p.color}-${p.name}`, side: -1 }));
        }
        return DecorationSet.create(state.doc, decorations);
      },
    },
  });
}

/** Trait du curseur d'un autre, avec son prénom au-dessus. Couleur : celle de
 *  son avatar, par l'attribut data-accent (pas de style en ligne : CSP). */
function caret(peer) {
  const el = document.createElement("span");
  el.className = "live-caret";
  el.dataset.accent = peer.color;
  // Les présents sont annoncés par leurs avatars, en haut de la note.
  el.setAttribute("aria-hidden", "true");
  const label = document.createElement("span");
  label.className = "live-name";
  label.textContent = peer.name;
  el.append(label);
  return el;
}

// ------------------------------------------------------------- Taille des envois

const octets = (valeur) => new Blob([JSON.stringify(valeur)]).size;
const tient = (message) => octets(message) <= MAX_MESSAGE;

/** Le début de `steps` (en JSON) qui tient dans un envoi ; vide si la première est déjà trop longue. */
function lot(steps) {
  let n = 0;
  for (let reste = MAX_LOT; n < steps.length && n < MAX_STEPS; n += 1) {
    reste -= octets(steps[n]) + 1;
    if (reste < 0) break;
  }
  return steps.slice(0, n);
}

const passe = (step) => lot([step.toJSON()]).length > 0;

/** La même modification que `tr`, en étapes qui tiennent chacune dans un envoi : annuler l'effacement d'une longue
 *  note, coller un long cours. Null si un seul morceau, une image dans le texte, n'y tient pas. L'historique la
 *  compte comme une frappe : annuler encore ne remonte pas plus loin qu'elle. */
function decouper(state, tr) {
  if (tr.steps.every(passe)) return tr;
  const avant = state.doc;
  const apres = tr.doc;
  // Les blocs restés les mêmes au début et à la fin ne bougent pas.
  const n = Math.min(avant.childCount, apres.childCount);
  let i = 0;
  let de = 0;
  let fin = 0;
  for (; i < n && avant.child(i).eq(apres.child(i)); i += 1) de += avant.child(i).nodeSize;
  for (let j = 1; j <= n - i && avant.child(avant.childCount - j).eq(apres.child(apres.childCount - j)); j += 1) {
    fin += avant.child(avant.childCount - j).nodeSize;
  }
  const bout = apres.content.size - fin;
  // On coupe dans un texte (tout ce qui l'entoure reste valide), jamais au milieu d'un émoji.
  const coupable = (pos) => {
    const { parent, nodeBefore } = apres.resolve(pos);
    return parent.inlineContent && !/[\ud800-\udbff]$/.test(nodeBefore?.text ?? "");
  };
  const suite = state.tr;
  let a = avant.content.size - fin;
  do {
    const { depth } = apres.resolve(de);
    const etape = (vers) => new ReplaceStep(de, a, new Slice(apres.slice(de, vers, true).content, depth, 0));
    let vers = bout;
    while (!passe(etape(vers))) {
      vers = Math.floor((de + vers) / 2);
      while (vers > de && !coupable(vers)) vers -= 1;
      if (vers === de) return null;
    }
    suite.step(etape(vers));
    de = vers;
    a = vers + apres.resolve(vers).depth; // la suite prend place avant ce qui referme les blocs ouverts
  } while (de < bout);
  return suite.setSelection(Selection.fromJSON(suite.doc, tr.selection.toJSON())).scrollIntoView();
}

// ------------------------------------------------------------- Étapes reçues

/** Applique des étapes du serveur à `state` ; `apply(state, tr)` rend l'état
 *  suivant. Celles de `clientID` peuvent suivre celles d'un autre, si une page
 *  les a recalées pour nous (`relay`) : on y va alors en plusieurs fois, pour les
 *  reconnaître. Lève une erreur si ce ne sont pas celles qu'on avait en attente. */
function receiveSteps(state, steps, clientIDs, clientID, apply) {
  const key = (step) => JSON.stringify(step.toJSON());
  for (let from = 0, to = 0; from < steps.length; from = to) {
    while (to < steps.length && clientIDs[to] === clientID) to += 1;
    const waiting = state[REMOTE].unconfirmed;
    for (let i = from; i < to; i += 1) {
      if (!waiting[i - from] || key(waiting[i - from].step) !== key(steps[i])) throw new Error("étapes inattendues");
    }
    while (to < steps.length && clientIDs[to] !== clientID) to += 1;
    state = apply(state, receiveTransaction(state, steps.slice(from, to), clientIDs.slice(from, to), { mapSelectionBackward: true }));
  }
  return state;
}

// ------------------------------------------------------------- Session

/**
 * Ouvre la note en direct. `hooks` :
 *   url            adresse du canal (/notes/{id}/live)
 *   title          le champ du titre
 *   revisionField  le champ caché de la version (garde-fou classique)
 *   peersBox       où afficher les avatars des présents
 *   setStatus(state, text, etat)  indicateur d'état ; `etat` dit à l'app iPhone ce que
 *                  `state` ne distingue pas (hors_ligne, conflit, partie, complet)
 *   buildDoc(markdown, steps, photo)  document à la version donnée : `steps` appliquées au Markdown, ou à la
 *                  photo du document s'il y en a une (lève une erreur si l'une ne va pas)
 *   createState(doc, version, clientID)  état de l'éditeur avec collab
 *   ready(state)   crée la vue (ou y met l'état) et la renvoie
 *   fallback(dirty)  repli sur l'enregistrement classique
 *   readOnly()     plus d'écriture possible (conflit, plus d'accès, trop de monde) ; crée la vue au besoin
 *   toMarkdown(doc)
 *   direct         app iPhone (frontend/editor/pont.js) : jamais de repli sur
 *                  l'enregistrement classique, qui fermerait le direct des
 *                  autres ; on se reconnecte et on recale ce qui n'était pas parti
 *   onPeers(others)         les autres présents (app)
 *   sonder()                le canal est tombé : promesse de l'état si c'est
 *                           définitif (partie, session), sinon null (app)
 *   etiquettes()            les étiquettes de la note ont changé ailleurs (site)
 *   relire()                la note vient de passer en lecture seule (site)
 *   perdu(title, markdown)  reconnexion : un passage écrit ici n'a plus de place (app)
 */
export function startLive(hooks) {
  const { url, title, revisionField, setStatus, direct } = hooks;
  const clientID = randomId();
  let ws = null;
  let view = null;
  let epoch = null;
  let me = null;
  let ended = false;
  let attempts = 0;
  let badSteps = 0;
  let inflight = null; // version des étapes parties sans retour
  let dirty = false;
  let lastCursor = "";
  let titlePending = false; // titre tapé, pas encore envoyé
  let silence = 0; // renvois depuis le dernier message reçu
  let ownVersion = 0; // la version qui contient nos derniers mots confirmés
  let savedVersion = 0; // la dernière version enregistrée, par n'importe qui
  let sent = null; // le dernier enregistrement envoyé (app)
  let others = 0; // autres présents
  let writers = new Set(); // les pages qui ont écrit depuis le dernier enregistrement
  let crowd = 0; // combien d'autres écrivaient avant lui
  let savedMd = null; // le dernier Markdown enregistré que l'on connaisse
  let whole = false; // notre reprise remplace tout le texte, et n'est pas encore confirmée (app)
  let refus = false; // la dernière image collée, trop lourde, n'est pas entrée dans la note
  let hiddenAt = Infinity;
  let sansReseau = false; // le navigateur ou le canal dit qu'il n'y a plus de réseau (site seulement)
  const timers = {};

  const open = () => ws && ws.readyState === WebSocket.OPEN;
  const send = (message) => {
    if (open()) ws.send(JSON.stringify(message));
  };
  const later = (name, delay, fn) => {
    clearTimeout(timers[name]);
    timers[name] = setTimeout(fn, delay);
  };
  const clearTimers = () => Object.values(timers).forEach(clearTimeout);

  /** Prévoit l'enregistrement : le nôtre, ou celui des mots d'un autre. Seul
   *  « save » recule à chaque frappe. */
  function planSave(own) {
    const spread = Math.random() * SAVE_SPREAD * (own ? Math.max(crowd, writers.size) : others);
    const once = (name, delay) => {
      timers[name] ??= setTimeout(saveNow, delay + spread);
    };
    if (own) {
      later("save", SAVE_DELAY + spread, saveNow);
      once("max", SAVE_MAX);
    } else once("backup", SAVE_BACKUP);
  }
  function unplanSave() {
    for (const name of ["save", "max", "backup"]) {
      clearTimeout(timers[name]);
      delete timers[name];
    }
  }
  /** Des étapes confirmées, de n'importe qui, ne sont pas enregistrées. */
  const behind = () => getVersion(view.state) > savedVersion;

  /** Du texte écrit ici n'est pas encore parti (étapes, titre) ou pas enregistré. */
  const enAttente = () => dirty || titlePending || Boolean(view && sendableSteps(view.state));

  /** Site : la coupure est connue. Le texte tapé reste dans la page et part au retour du réseau (même session, ou
   *  enregistrement classique si le serveur en a une autre : `onInit`). L'état « offline » est visible sur téléphone,
   *  où « Modifications en cours… » ne s'affiche pas. L'app (`direct`) garde son contrat. */
  function coupure() {
    if (direct || ended || !view) return;
    sansReseau = true;
    setStatus("offline", enAttente() ? SANS_RESEAU : SANS_RESEAU_RIEN, "hors_ligne");
  }
  /** Une frappe ou un titre : l'indicateur dit « en cours », sauf sans réseau. */
  const enCours = () => (sansReseau ? coupure() : setStatus("dirty", "Modifications en cours…"));

  function connect() {
    if (ended) return;
    const scheme = location.protocol === "https:" ? "wss:" : "ws:";
    try {
      ws = new WebSocket(`${scheme}//${location.host}${url}?photos=1&textes=1`);
      if (direct) later("init", INIT_TIMEOUT, cut);
    } catch {
      giveUp();
      return;
    }
    const socket = ws;
    socket.onmessage = (event) => {
      if (socket !== ws) return;
      silence = 0;
      // Le canal répond de nouveau (il était seulement muet) : l'état normal revient.
      if (sansReseau) {
        sansReseau = false;
        if (enAttente()) setStatus("dirty", "Modifications en cours…");
        else setStatus("saved", "Reconnecté");
      }
      let message;
      try {
        message = JSON.parse(event.data);
      } catch {
        return;
      }
      receive(message);
    };
    socket.onclose = () => {
      if (socket === ws) closed();
    };
  }

  /** Le canal est fermé : nouvelle tentative, de plus en plus espacée. */
  function closed() {
    ws = null;
    inflight = null;
    silence = 0;
    clearTimeout(timers.init);
    clearTimeout(timers.answer);
    if (ended) return;
    // Jamais connecté : enregistrement classique.
    if (!view && !direct) {
      giveUp();
      return;
    }
    attempts += 1;
    // Site : la première fermeture est souvent un simple recalage, la suivante (ou le navigateur) dit la coupure.
    if (direct || (navigator.onLine !== false && attempts < 2)) setStatus("dirty", "Reconnexion…", "hors_ligne");
    else coupure();
    later("retry", Math.min(MAX_RETRY_DELAY, 1000 * 2 ** (attempts - 1)), connect);
    hooks.sonder?.().then((etat) => {
      if (etat && !ended && !open()) stop(PLUS_ACCES, etat);
    });
  }

  /** Lâche un canal muet sans attendre que le navigateur s'en aperçoive. */
  function cut() {
    const socket = ws;
    if (!socket) return;
    closed();
    socket.close();
  }

  /** Plus de direct : l'éditeur enregistre comme avant (garde-fou de version). */
  function giveUp() {
    if (ended) return;
    if (direct) {
      stop("Modifiée ailleurs entre-temps", "conflit");
      return;
    }
    ended = true;
    clearTimers();
    detachGlobal();
    const socket = ws;
    ws = null;
    socket?.close();
    hooks.peersBox?.replaceChildren();
    if (view) view.dispatch(view.state.tr.setMeta(cursorsKey, { peers: [] }));
    hooks.fallback(dirty);
  }

  /** Fin du direct sans repli : la note est en lecture seule. */
  function stop(text, etat) {
    ended = true;
    clearTimers();
    detachGlobal();
    ws?.close();
    ws = null;
    setStatus("error", text, etat);
    hooks.peersBox?.replaceChildren();
    if (view) view.dispatch(view.state.tr.setMeta(cursorsKey, { peers: [] }));
    if (view || etat === "complet") hooks.readOnly();
  }

  function receive(message) {
    switch (message.type) {
      case "init":
        return onInit(message);
      case "steps":
        return onSteps(message);
      case "relay":
        return relay(message);
      case "texte":
        return texte(message);
      case "tags":
        return hooks.etiquettes?.();
      case "photo":
        return photo();
      case "cursor":
        if (view) view.dispatch(view.state.tr.setMeta(cursorsKey, { cursor: { id: message.peer, ...message.cursor } }));
        return;
      case "peers":
        return onPeers(message.peers);
      case "title":
        // Celui qui tape son titre garde le sien. Changé par Claude ou l'API, il suffit de ne rien avoir en attente :
        // une note neuve a le curseur dans son titre sans que personne n'y écrive.
        if (message.ailleurs ? !titlePending : document.activeElement !== title) title.value = message.title;
        return;
      case "saved":
        return onSaved(message);
      case "conflict":
        return stop("Modifiée ailleurs entre-temps : copie tes changements, puis recharge la note", "conflit");
      case "gone":
        return stop(PLUS_ACCES, "partie");
      case "locked":
        // Mise en lecture seule par son auteur : la page se recharge, à lire. Des mots pas encore enregistrés
        // restent à l'écran, à copier ; l'app en garde déjà un brouillon.
        if (direct || dirty) return stop(direct ? message.message : `${message.message} ${A_COPIER}`, "partie");
        ended = true;
        clearTimers();
        ws?.close();
        return hooks.relire();
      case "full":
        if (direct) return stop("Trop de monde sur la note", "complet");
        // Pas de repli : enregistrer hors du direct le fermerait à tous les autres.
        // Après une coupure, la place peut se libérer : le texte reste, on réessaie.
        if (!view) stop("Trop de pages sont ouvertes sur cette note : tu peux la lire. Ferme celles que tu n'utilises plus, puis recharge", "complet");
        return;
      default:
        // « reset » : la session repart de zéro, la reconnexion s'en charge.
        return;
    }
  }

  function onInit(message) {
    clearTimeout(timers.first);
    clearTimeout(timers.init);
    attempts = 0;
    sansReseau = false;
    me = message.me;
    const { base } = message; // la version d'où partent `steps`
    sent = null;
    if (message.epoch !== epoch) {
      ownVersion = 0;
      whole = false;
    }
    if (!view) {
      let doc;
      try {
        doc = hooks.buildDoc(message.doc, message.steps, message.photo);
      } catch {
        giveUp();
        return;
      }
      epoch = message.epoch;
      view = hooks.ready(hooks.createState(doc, message.version, clientID));
    } else if (message.epoch === epoch && getVersion(view.state) >= base) {
      // Reconnexion à la même session : les étapes manquées, puis les nôtres.
      const local = getVersion(view.state);
      if (message.version < local) {
        giveUp();
        return;
      }
      if (!catchUp(message.steps.slice(local - base), message.clientIDs.slice(local - base))) return;
      setStatus(dirty ? "dirty" : "saved", dirty ? "Modifications en cours…" : "Reconnecté");
    } else if (!dirty && !sendableSteps(view.state)) {
      // Nouvelle session et rien en attente chez nous : on repart d'elle.
      let doc;
      try {
        doc = hooks.buildDoc(message.doc, message.steps, message.photo);
      } catch {
        giveUp();
        return;
      }
      epoch = message.epoch;
      view = hooks.ready(hooks.createState(doc, message.version, clientID));
      setStatus("saved", "Reconnecté");
    } else if (direct && resume(message)) {
      setStatus("dirty", "Modifications en cours…");
    } else {
      // Nouvelle session, mais des modifications n'étaient pas parties : on
      // ne peut pas les recaler. Elles s'enregistrent comme avant, avec le
      // garde-fou de version : celle de notre dernier enregistrement. Prendre
      // celle de la nouvelle session écraserait le travail des autres.
      giveUp();
      return;
    }
    savedVersion = message.saved;
    setRevision(message.revision);
    if (!message.version) savedMd = message.doc;
    // Un titre tapé pendant l'attente ou la coupure n'est pas écrasé.
    if (titlePending) sendTitle();
    else if (document.activeElement !== title) title.value = message.title;
    onPeers(message.peers);
    maybeSend();
    sendCursor();
    if (dirty || behind()) planSave(dirty);
  }

  /** Reconnexion : applique ce qui a manqué. Un passage écrit ici pendant la
   *  coupure peut ne plus avoir de place (un autre a supprimé le paragraphe) :
   *  prosemirror-collab le retire sans rien dire, on en garde donc une copie. */
  function catchUp(steps, clientIDs) {
    const doc = view.state.doc;
    const waiting = unconfirmed();
    if (!apply(steps, clientIDs)) return false;
    const ours = clientIDs.filter((id) => id === clientID).length;
    // Un total se recalcule : ni une perte, ni de quoi en cacher une.
    const written = (list) => list.filter((step) => !step.origin.getMeta(TOTAL)).length;
    if (written(waiting.slice(ours)) > written(unconfirmed())) hooks.perdu?.(title.value, hooks.toMarkdown(doc));
    return true;
  }

  /** Les étapes locales pas encore confirmées, avec leur inverse. */
  const unconfirmed = () => view.state[REMOTE].unconfirmed;

  /** Le document à la version confirmée : sans ces étapes. */
  const confirmedDoc = () => unconfirmed().reduceRight((doc, step) => step.inverted.apply(doc).doc, view.state.doc);

  /** Le serveur demande le document : ceux qui arrivent en partiront. */
  function photo() {
    if (!view) return;
    const message = { type: "photo", version: getVersion(view.state), doc: JSON.stringify(confirmedDoc()) };
    // Trop long pour un envoi : une session trop lourde repartira du texte enregistré.
    if (tient(message)) send(message);
  }

  /** Nouvelle session (tout le monde était parti, ou le serveur a redémarré)
   *  alors que des modifications n'étaient pas enregistrées : les remet
   *  par-dessus. Rend faux si on ne peut pas le faire sans risque. */
  function resume(message) {
    const mine = view.state.doc;
    const { anchor, head } = view.state.selection;
    let base, server;
    try {
      base = hooks.buildDoc(message.doc, [], message.photo);
      server = hooks.buildDoc(message.doc, message.steps, message.photo);
    } catch {
      return false;
    }
    const waiting = unconfirmed();
    const confirmed = confirmedDoc();
    const same = (doc) => hooks.toMarkdown(doc) === hooks.toMarkdown(mine);
    let state;
    if (same(server)) {
      // Tout était arrivé.
      state = hooks.createState(server, message.version, clientID);
    } else {
      state = hooks.createState(base, message.base, clientID);
      const tr = state.tr;
      if (confirmed.eq(base)) for (const { step } of waiting) tr.step(step);
      // Personne n'a rien écrit depuis notre dernier enregistrement.
      else if (!message.version && message.doc === savedMd) {
        tr.replaceWith(0, base.content.size, mine.content);
        whole = true;
      }
      else return false;
      const size = tr.doc.content.size;
      tr.setSelection(TextSelection.between(tr.doc.resolve(Math.min(anchor, size)), tr.doc.resolve(Math.min(head, size))));
      state = state.apply(tr);
    }
    epoch = message.epoch;
    view = hooks.ready(state);
    return getVersion(state) === message.version || catchUp(message.steps, message.clientIDs);
  }

  function onSteps(message) {
    if (!view) return;
    const local = getVersion(view.state);
    if (!message.steps.length) {
      // Le serveur avait laissé nos étapes de côté, le temps d'un texte écrit ailleurs.
      inflight = null;
      return maybeSend();
    }
    if (message.from > local) {
      // Des étapes nous ont échappé : la reconnexion les rattrape.
      resync();
      return;
    }
    const skip = local - message.from; // déjà reçues
    if (skip >= message.steps.length) return;
    const ids = message.clientIDs.slice(skip);
    if (!apply(message.steps.slice(skip), ids)) return;
    inflight = null;
    clearTimeout(timers.resend);
    planSave(ids.includes(clientID));
    maybeSend();
    later("cursor", CURSOR_DELAY, sendCursor);
  }

  function apply(json, clientIDs) {
    if (!json.length) return true;
    // Un autre a écrit avant que notre reprise n'arrive : recalée, elle effacerait ses mots.
    if (whole && clientIDs[0] !== clientID) {
      giveUp();
      return false;
    }
    whole = false;
    const own = clientIDs.lastIndexOf(clientID);
    if (own >= 0) ownVersion = getVersion(view.state) + own + 1;
    for (const id of clientIDs) if (id !== clientID) writers.add(id);
    try {
      const steps = json.map((s) => Step.fromJSON(schema, s));
      const avant = view.state;
      const siens = clientIDs.some(ecritAilleurs) ? ecrits(unconfirmed().map(({ step }) => step)) : [];
      const passage = new Mapping();
      receiveSteps(view.state, steps, clientIDs, clientID, (_, tr) => {
        passage.appendMapping(tr.mapping);
        view.dispatch(tr);
        return view.state;
      });
      badSteps = 0;
      remettre(avant, siens, passage);
      return true;
    } catch {
      badSteps += 1;
      if (badSteps >= MAX_BAD_STEPS) giveUp();
      else resync();
      return false;
    }
  }

  /** Des mots tapés ici (`siens`, dans le document `avant`) étaient au milieu d'un passage que Claude vient de remplacer :
   *  prosemirror-collab les retire avec lui. Ils reviennent à cet endroit, et le curseur après eux. */
  function remettre(avant, siens, passage) {
    const lu = (doc, de, a) => doc.textBetween(de, a, "\n", "\n");
    const tr = view.state.tr;
    const { head } = avant.selection;
    let curseur = null;
    for (const [de, a] of siens) {
      const [ici, fin] = [passage.map(de, -1), passage.map(a, 1)];
      const mots = lu(avant.doc, de, a);
      if (!mots || (fin >= ici && lu(view.state.doc, ici, Math.min(fin, view.state.doc.content.size)).includes(mots))) continue;
      const place = tr.mapping.map(Math.min(ici, view.state.doc.content.size));
      const taille = tr.doc.content.size;
      tr.replace(place, place, avant.doc.slice(de, a));
      if (head >= de && head <= a) curseur = place + tr.doc.content.size - taille - (a - head);
    }
    if (!tr.docChanged) return;
    if (curseur !== null) tr.setSelection(TextSelection.near(tr.doc.resolve(Math.max(0, Math.min(curseur, tr.doc.content.size))), -1));
    view.dispatch(tr);
  }

  /** La note a été écrite ailleurs (Claude, l'API) : `doc` est ce qu'elle doit devenir, à partir de `version`, la dernière
   *  enregistrée. Des mots sont arrivés depuis : on les enregistre d'abord, et le serveur renvoie le texte avec eux. Il
   *  retient les étapes de tous jusqu'à notre réponse. */
  function texte({ id, version, doc }) {
    if (!view) return;
    if (getVersion(view.state) !== version) return saveNow();
    let steps, cursor;
    try {
      const state = EditorState.create({ doc: confirmedDoc() });
      const tr = rejoindre(state, hooks.buildDoc(doc, []));
      const etapes = decouper(state, tr)?.steps;
      if (!etapes) return;
      // Le nom de Claude se pose au bout de son dernier passage.
      const fin = ecrits(tr.steps).at(-1)?.[1];
      if (fin) cursor = { anchor: fin, head: fin };
      steps = etapes.map((s) => s.toJSON());
    } catch {
      return; // illisible ici : une autre page essaiera, le texte est en base
    }
    do {
      const debut = lot(steps);
      steps = steps.slice(debut.length);
      send({ type: "steps", relay: id, version, steps: debut, clientID, more: steps.length > 0, cursor });
    } while (steps.length);
  }

  /** Les derniers mots `last` d'une page partie, faits sur `version` sans
   *  connaître la suite : on refait ici ce qu'elle aurait fait en restant. Ce qui
   *  n'a plus de place dans le texte est abandonné. */
  function relay({ id, base, photo, doc, steps, clientIDs, version, clientID: author, last }) {
    const read = (list) => list.map((s) => Step.fromJSON(schema, s));
    const answer = { type: "steps", relay: id, version: base + steps.length, steps: [], clientID: author };
    try {
      let state = EditorState.create({ doc: hooks.buildDoc(doc, steps.slice(0, version - base), photo), plugins: [collab({ version, clientID: author }), totaux()] });
      const tr = state.tr;
      for (const step of read(last)) tr.step(step);
      state = receiveSteps(state.apply(tr), read(steps.slice(version - base)), clientIDs.slice(version - base), author, (s, received) => s.apply(received));
      const left = sendableSteps(state);
      if (left) {
        answer.steps = left.steps.map((s) => s.toJSON());
        answer.doc = hooks.toMarkdown(state.doc);
        answer.title = title.value;
      }
    } catch {
      // Déjà revenue et passée autrement, ou illisible : rien à ajouter.
    }
    if (answer.doc && !tient(answer)) {
      // Trop long d'un coup : les étapes seules, puis l'enregistrement habituel.
      delete answer.doc;
      dirty = true;
      planSave(true);
    }
    send(answer);
  }

  /** Recommence la connexion : le message init rattrape ce qui manque. */
  function resync() {
    ws?.close();
  }

  function onPeers(peers) {
    const list = (peers || []).filter((p) => p.id !== me);
    others = list.length;
    if (view) view.dispatch(view.state.tr.setMeta(cursorsKey, { peers: list }));
    hooks.onPeers?.(list);
    const box = hooks.peersBox;
    if (!box) return;
    box.replaceChildren(
      ...list.map((p) => {
        const avatar = document.createElement("span");
        avatar.className = "avatar";
        avatar.dataset.accent = p.color;
        avatar.textContent = p.initials;
        avatar.title = `${p.name} est sur la note`;
        return avatar;
      }),
    );
    box.hidden = list.length === 0;
    box.setAttribute("aria-label", list.length ? `Sur la note : ${list.map((p) => p.name).join(", ")}` : "");
  }

  function onSaved(message) {
    setRevision(message.revision);
    clearTimeout(timers.answer);
    if (!view) return;
    savedVersion = message.version;
    const idle = !sendableSteps(view.state);
    if (direct) {
      if (sent?.version === message.version) savedMd = sent.doc;
      else savedMd = idle && !behind() ? hooks.toMarkdown(view.state.doc) : null;
    }
    // Le titre enregistré peut être celui d'un autre, d'avant le nôtre : on enregistrera encore.
    const sameTitle = message.title === undefined || message.title === title.value.trim();
    // D'autres écrivent peut-être encore : seuls nos mots comptent ici.
    if (idle && message.version >= ownVersion && !titlePending && sameTitle) dirty = false;
    crowd = writers.size;
    writers = new Set();
    unplanSave();
    if (dirty || behind()) planSave(dirty);
    if (!dirty) setStatus(refus ? "error" : "saved", refus ? IMAGE_REFUSEE : `Enregistré à ${message.at}`, "enregistre");
  }

  function setRevision(revision) {
    if (revisionField && revision != null) revisionField.value = revision;
  }

  /** Envoie les étapes pas encore confirmées, une fois par version. */
  function maybeSend() {
    if (!view || !open()) return;
    const sendable = sendableSteps(view.state);
    if (!sendable || inflight === sendable.version) return;
    const steps = lot(sendable.steps.slice(0, MAX_STEPS).map((s) => s.toJSON()));
    // Une reprise de toute une longue note (`resume`) : elle ne partirait jamais.
    if (!steps.length) return giveUp();
    send({ type: "steps", version: sendable.version, steps, clientID });
    inflight = sendable.version;
    later("resend", RESEND_DELAY, () => {
      inflight = null;
      silence += 1;
      if (direct && silence >= MAX_SILENCE) {
        cut();
        return;
      }
      // Site : des envois sans aucune réponse, sans que le navigateur ait fermé le canal.
      if (silence >= 2) coupure();
      maybeSend();
    });
  }

  /** Enregistre le Markdown de la version confirmée ; ce qui n'est pas encore
   *  confirmé suivra. */
  function saveNow() {
    unplanSave();
    if (!view || !open() || !(dirty || behind())) return;
    sent = { version: getVersion(view.state), doc: hooks.toMarkdown(confirmedDoc()) };
    const message = { type: "save", ...sent, title: title.value };
    // Le serveur couperait, et la page se reconnecterait sans fin. La prochaine modification réessaie.
    if (!tient(message)) return setStatus("error", NOTE_TROP_LONGUE);
    send(message);
    if (dirty) setStatus("saving", "Enregistrement…");
    // Refusé sans un mot (version dépassée, base occupée) : on recommence.
    later("answer", SAVE_TIMEOUT, direct ? cut : saveNow);
  }

  function sendCursor() {
    if (!view || !open() || sendableSteps(view.state)) return;
    const { anchor, head } = view.state.selection;
    const key = `${getVersion(view.state)}:${anchor}:${head}`;
    if (key === lastCursor) return;
    lastCursor = key;
    send({ type: "cursor", cursor: { anchor, head } });
  }

  // Canal coupé : le titre part à la reconnexion (onInit). Sinon les autres
  // garderaient l'ancien, et leur prochain enregistrement le remettrait.
  const sendTitle = () => {
    if (!open()) return;
    titlePending = false;
    send({ type: "title", title: title.value });
  };
  const onTitle = () => {
    dirty = true;
    titlePending = true;
    enCours();
    later("title", TITLE_DELAY, sendTitle);
    planSave(true);
  };
  // Retour sur l'onglet, réseau revenu : on n'attend pas le prochain essai.
  const onWake = (event) => {
    if (document.visibilityState === "hidden") {
      hiddenAt = Date.now();
      return;
    }
    if (ended) return;
    // App : après une mise en veille ou un changement de réseau, le canal peut
    // sembler ouvert et ne plus l'être. On en ouvre un neuf.
    if (direct && (event.type === "online" || Date.now() - hiddenAt > LONG_SLEEP)) cut();
    // Site : le réseau revient. Un canal qui passait pour muet est remplacé par un neuf.
    else if (!direct && event.type === "online") {
      const muet = sansReseau && ws;
      sansReseau = false;
      if (muet) cut();
    }
    hiddenAt = Infinity;
    if (ws) return;
    clearTimeout(timers.retry);
    connect();
  };
  title.addEventListener("input", onTitle);
  document.addEventListener("visibilitychange", onWake);
  window.addEventListener("online", onWake);
  window.addEventListener("offline", coupure);
  function detachGlobal() {
    title.removeEventListener("input", onTitle);
    document.removeEventListener("visibilitychange", onWake);
    window.removeEventListener("online", onWake);
    window.removeEventListener("offline", coupure);
  }

  timers.first = setTimeout(() => {
    if (!view && !direct) giveUp();
  }, FIRST_TIMEOUT);
  connect();

  return {
    /** La transaction à appliquer à la place de `tr`, que le serveur acceptera ; null si elle ne partirait jamais. */
    preparer(tr) {
      const prete = isRemote(tr) ? tr : decouper(view.state, tr);
      if (!prete) {
        refus = true;
        setStatus("error", IMAGE_REFUSEE, dirty ? undefined : "enregistre");
      }
      return prete;
    },
    /** Une transaction vient d'être appliquée à la vue. */
    afterTransaction(tr) {
      if (tr.docChanged && !isRemote(tr)) {
        dirty = true;
        refus = false;
        enCours();
        maybeSend();
      }
      if (tr.selectionSet || tr.docChanged) later("cursor", CURSOR_DELAY, sendCursor);
    },
    /** Ctrl+S. */
    saveNow,
    /** Des modifications ne sont pas encore enregistrées. */
    unsaved: () => dirty,
    /** Le canal est fermé : rien ne part. */
    offline: () => !open(),
    /** On quitte la page : ce qui n'est pas parti part maintenant, avec le
     *  Markdown obtenu (le serveur l'enregistre si nos étapes passent). Rend
     *  faux si le canal est fermé : à l'appelant d'enregistrer autrement. */
    leaving() {
      if (!view) return true;
      // Une reprise pas confirmée ne se confie à personne : recalée par une autre page, elle effacerait aussi.
      if (!open() || whole) return !dirty;
      const sendable = sendableSteps(view.state);
      if (!sendable && !dirty && !behind()) return true;
      if (titlePending) sendTitle();
      const end = { doc: hooks.toMarkdown(view.state.doc), title: title.value };
      const steps = sendable ? sendable.steps.map((s) => s.toJSON()) : [];
      let version = getVersion(view.state);
      // Depuis la dernière version confirmée : le serveur reconnaît celles qu'il a déjà.
      const last = () => ({ type: "steps", version, steps, clientID, ...end });
      while (steps.length > MAX_STEPS || (steps.length && !tient(last()))) {
        const { length } = lot(steps);
        if (!length) return !dirty;
        // `more` : la suite, ou le texte s'il est trop long pour partir avec ; la session garde les étapes.
        send({ type: "steps", version, steps: steps.splice(0, length), clientID, more: true });
        version += length;
        if (!steps.length) return true;
      }
      const message = steps.length ? last() : { type: "save", version, ...end };
      if (tient(message)) send(message);
      return true;
    },
    /** La page est remplacée : fin de la session. */
    close() {
      this.leaving();
      ended = true;
      clearTimers();
      detachGlobal();
      ws?.close();
      ws = null;
    },
  };
}

function randomId() {
  const bytes = new Uint8Array(8);
  crypto.getRandomValues(bytes);
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}
