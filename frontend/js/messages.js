// Messagerie (src/messagerie, templates/messages/page.html ; SPEC, « Messagerie »).
//
// Un message s'affiche dès l'envoi, avec son état. Sa clé, tirée au hasard,
// ne change pas d'un essai à l'autre : le serveur reconnaît un envoi déjà
// reçu, une coupure ne crée donc jamais de doublon. Ce qui n'est pas parti
// attend dans sessionStorage (cet onglet, ce compte) et repart au retour du
// réseau. Le canal en direct ne fait que prévenir : à chaque reconnexion, la
// liste et la conversation sont relues.
//
// Chargé par la page à chaque visite : l'instance d'avant s'arrête d'abord.

import { demandeSeule, personneAucune } from "./demandes.js";
import { mentions } from "./mentions.js";

(() => {
  "use strict";
  window.survolMessages?.();
  const racine = document.querySelector("[data-msg]");
  if (!racine) return;

  const $ = (sel) => racine.querySelector(sel);
  /** Partout dans la page : l'en-tête du téléphone et le « + » sont hors du bloc. */
  const tous = (sel) => [...document.querySelectorAll(`#main ${sel}`)];
  const moi = Number(racine.dataset.moi);
  const ouverte = Number(racine.dataset.conversation);
  const fin = new AbortController();
  const ecouter = (cible, quoi, faire) => cible.addEventListener(quoi, faire, { signal: fin.signal });

  let liste = JSON.parse(racine.dataset.liste || "[]");
  /** Demandes par @nom ; `null` pour un compte d'école. */
  let demandes = JSON.parse(racine.dataset.demandes || "null");
  let conv = racine.dataset.ouverte ? JSON.parse(racine.dataset.ouverte) : null;

  /** Un élément ; tout texte passe par `append`, donc jamais lu comme du HTML. */
  function el(nom, attributs = {}, ...enfants) {
    const e = document.createElement(nom);
    for (const [cle, valeur] of Object.entries(attributs)) {
      if (valeur === false || valeur == null) continue;
      if (cle.startsWith("on")) e.addEventListener(cle.slice(2), valeur);
      else e.setAttribute(cle, valeur === true ? "" : valeur);
    }
    e.append(...enfants.filter((x) => x != null && x !== false));
    return e;
  }

  // ------------------------------------------------------------ Réseau

  const entetes = JSON.parse(document.getElementById("app").getAttribute("hx-headers"));

  /** Appel JSON. `refus` sur l'erreur : le serveur a dit non ; sinon, le réseau. */
  async function api(methode, chemin, corps) {
    const reponse = await fetch(`/messages/api${chemin}`, {
      method: methode,
      headers: { ...entetes, ...(corps ? { "Content-Type": "application/json" } : {}) },
      body: corps ? JSON.stringify(corps) : undefined,
      signal: AbortSignal.any ? AbortSignal.any([fin.signal, AbortSignal.timeout(15000)]) : fin.signal,
    });
    // Session finie ou compte suspendu : le serveur mène ailleurs.
    if (reponse.redirected) {
      location.reload();
      throw new Error("Session terminée");
    }
    if (reponse.status === 204) return null;
    const json = await reponse.json().catch(() => null);
    if (!reponse.ok || !json) {
      throw Object.assign(new Error(json?.error || "Le serveur n'a pas répondu."), {
        refus: reponse.status >= 400 && reponse.status < 500,
        statut: reponse.status,
      });
    }
    return json;
  }

  /** Un geste dont l'échec se dit ; `undefined` s'il a échoué. */
  async function tenter(faire) {
    try {
      return await faire();
    } catch (erreur) {
      if (!fin.signal.aborted) dire(erreur.refus ? erreur.message : "Pas de réseau : réessaie.");
      return undefined;
    }
  }

  let toast;
  /** `sorte` : `error` (par défaut) ou `ok`, une confirmation. */
  function dire(texte, sorte = "error") {
    toast?.remove();
    toast = el("p", { class: `toast toast-${sorte}`, role: sorte === "ok" ? "status" : "alert" }, texte);
    racine.append(toast);
    const celui = toast;
    setTimeout(() => celui.remove(), 6000);
  }

  // ------------------------------------------------------------ Dates

  const format = (options) => {
    const f = new Intl.DateTimeFormat("fr-FR", { timeZone: "Europe/Paris", ...options });
    return (secondes) => f.format(secondes * 1000);
  };
  const heure = format({ hour: "2-digit", minute: "2-digit" });
  const jour = format({ weekday: "long", day: "numeric", month: "long" });
  const court = format({ day: "numeric", month: "short" });

  // ------------------------------------------------------------ Liens de Survol

  const LIEN = /https?:\/\/[^\s<>"']+/g;
  /** Les cinq formes d'un lien de Survol, avec ou sans le nom court d'un espace devant. */
  const DANS_SURVOL = /^(?:\/e\/[a-z0-9-]+)?(\/(notes|files|tasks|calendar\/events|spaces)\/\d+)$/;
  const GENRES = {
    notes: { nom: "Note de Survol", ce: "cette note" },
    files: { nom: "Fichier de Survol", ce: "ce fichier" },
    tasks: { nom: "Tâche de Survol", ce: "cette tâche" },
    "calendar/events": { nom: "Rendez-vous de Survol", ce: "ce rendez-vous" },
    spaces: { nom: "Espace de Survol", ce: "cet espace" },
  };
  const KINDS = { note: "Note", file: "Fichier", task: "Tâche", event: "Rendez-vous", space: "Espace" };
  /** Un lien de Survol (même origine, une des cinq formes, ni « ? » ni « # ») : son genre, son nom à l'écran
      et son chemin court (celui que reçoivent les routes des cartes). Un lien de partage ou extérieur : `null`. */
  function lienSurvol(adresse) {
    if (!adresse.startsWith(`${location.origin}/`)) return null;
    let u;
    try {
      u = new URL(adresse);
    } catch {
      return null;
    }
    const cible = DANS_SURVOL.exec(u.pathname);
    // Avec « ? » ou « # » : un lien qu'on touche vers son adresse d'origine, jamais envoyé aux routes des cartes (`origine`).
    return cible && { ...GENRES[cible[2]], href: cible[1], origine: /[?#]/.test(adresse) ? `${u.pathname}${u.search}${u.hash}` : null };
  }
  /** Les liens qui peuvent devenir une carte (ni « ? » ni « # »). */
  const liensDe = (texte) => [...texte.matchAll(LIEN)].map((t) => lienSurvol(t[0])).filter((l) => l && !l.origine);
  /** Le texte sur une ligne (aperçu, citation), ces liens par leur nom. Le
      serveur le coupe à 140 signes : une adresse coupée devient « … ». */
  const enLigne = (texte) =>
    texte.replace(LIEN, (adresse, debut) => {
      const coupee = debut + adresse.length === texte.length && [...texte].length >= 140;
      return coupee ? "…" : lienSurvol(adresse)?.nom || adresse;
    });

  /** Les cartes déjà connues : chemin court → carte, ou `null` (la personne ne peut pas l'ouvrir). Absent : pas encore connue. */
  const cartes = new Map();
  /** Un appel qui a échoué (429, 404, hors ligne) : on ne réessaie pas ce lien avant cette date. */
  const cartesRefusees = new Map();
  /** Les liens dont la carte est à redemander (le message a été rediffusé : un accès a été donné ou retiré). */
  const aRefaire = new Set();
  let cartesEnCours = false;

  /** Où une carte peut mener : une page de Survol, ou la lecture d'un accès donné. Autre chose : on garde le lien du message. */
  const ADRESSE_CARTE = /^\/(?:messages\/acces|notes|files|tasks|calendar\/events|spaces)\/[a-z0-9/-]+$/;

  /** Une carte lue du serveur, ou une erreur si elle n'a pas la forme promise. */
  function carteSure(c) {
    if (c === null) return null;
    if (!c || !(c.kind in KINDS) || typeof c.title !== "string") throw new Error("Carte inattendue");
    const texte = (v) => (typeof v === "string" ? v : null);
    const nombre = (v) => (Number.isFinite(v) ? v : null);
    return {
      kind: c.kind,
      title: c.title,
      space: texte(c.space),
      size: nombre(c.size),
      thumb: c.thumb === true,
      href: typeof c.href === "string" && ADRESSE_CARTE.test(c.href) ? c.href : null,
      done: c.done === true,
      due: texte(c.due),
      at: nombre(c.at),
      allDay: c.all_day === true,
      color: typeof c.color === "string" && /^[a-z]+$/.test(c.color) ? c.color : null,
    };
  }

  /** Un appel par lot (50 liens au plus) pour tout ce que le fil montre et que l'écran ne connaît pas encore. */
  async function chargerCartes() {
    if (cartesEnCours) return;
    const voulus = [...new Set(conv.messages.filter((m) => !m.deleted && !m.event).flatMap((m) => liensDe(m.text).map((l) => l.href)))].filter(
      (h) => aRefaire.has(h) || (!cartes.has(h) && !(cartesRefusees.get(h) > Date.now())),
    );
    if (!voulus.length) return;
    cartesEnCours = true;
    let neuf = false;
    for (let i = 0; i < voulus.length; i += 50) {
      const lot = voulus.slice(i, i + 50);
      // Redemandées maintenant : une rediffusion pendant l'appel les remet dans la liste, et un nouvel appel part.
      const refaites = lot.filter((h) => aRefaire.has(h));
      for (const h of refaites) aRefaire.delete(h);
      try {
        const r = await api("GET", `/cards?${new URLSearchParams({ links: lot.join(" ") })}`);
        if (!Array.isArray(r.cards) || r.cards.length !== lot.length) throw new Error("Cartes inattendues");
        const lues = r.cards.map(carteSure);
        lot.forEach((h, j) => {
          if (!cartes.has(h) || JSON.stringify(cartes.get(h)) !== JSON.stringify(lues[j])) neuf = true;
          cartes.set(h, lues[j]);
        });
      } catch {
        for (const h of lot) cartesRefusees.set(h, Date.now() + 60000);
        // Une carte qu'on n'a pas pu redemander n'est plus sûre : le lien simple, jusqu'à la prochaine réponse.
        for (const h of refaites) cartes.delete(h);
        if (refaites.length) neuf = true;
      }
    }
    cartesEnCours = false;
    if (fin.signal.aborted) return;
    if (aRefaire.size) chargerCartes();
    if (neuf) rendreEnGardantLaPlace();
  }

  /** Le fil redessiné : qui lisait le bas y reste ; sinon le message qu'on lisait garde sa place à l'écran quand ce qui est au-dessus grandit. */
  function rendreEnGardantLaPlace() {
    const suit = enBas();
    const lu = !suit && [...ol.children].find((li) => li.id && li.getBoundingClientRect().bottom > defile.getBoundingClientRect().top);
    const avant = lu && lu.getBoundingClientRect().top;
    rendreMessages();
    if (suit) suivre();
    else if (lu) {
      const n = document.getElementById(lu.id);
      if (n) defile.scrollTop += n.getBoundingClientRect().top - avant;
    }
  }
  /** Les cartes des liens de ce texte sont à redemander : l'accès d'un de ces liens a changé. */
  function oublierCartes(texte) {
    for (const l of liensDe(texte)) aRefaire.add(l.href);
    chargerCartes();
  }

  /** 1 234 567 → « 1,2 Mo ». */
  const octets = (n) => {
    const un = (v, u) => `${v.toFixed(v < 10 ? 1 : 0).replace(".", ",")} ${u}`;
    return n < 1024 ? `${n} o` : n < 1048576 ? un(n / 1024, "Ko") : un(n / 1048576, "Mo");
  };
  /** « 2026-12-30 » ou « 2026-12-30 14:30 » → « 30 déc. » (« à 14:30 »). */
  const echeance = (iso) => {
    const [a, m, j] = iso.slice(0, 10).split("-").map(Number);
    return `${court(Date.UTC(a, m - 1, j, 12) / 1000)}${iso.length > 10 ? ` à ${iso.slice(11, 16)}` : ""}`;
  };
  /** Ce que la carte montre sous son titre, selon le genre : taille d'un fichier, état d'une tâche, jour d'un rendez-vous. */
  function detail(c) {
    if (c.kind === "file") return [(/\.([a-z0-9]{1,5})$/i.exec(c.title)?.[1] || "Fichier").toUpperCase(), c.size !== null && octets(c.size)].filter(Boolean).join(" · ");
    if (c.kind === "task") return [c.done ? "Faite" : "À faire", c.due && `pour le ${echeance(c.due)}`].filter(Boolean).join(" · ");
    if (c.kind === "event" && c.at !== null) return c.allDay ? `${court(c.at)}, toute la journée` : `${court(c.at)} à ${heure(c.at)}`;
    return null;
  }

  /** Le lien d'un message : une carte (ouverte ou refusée) si l'écran la connaît, sinon le lien simple. Une image
      s'aperçoit dans le fil (place réservée, vignette de Survol) ; sans vignette, le nom, le type et la taille. */
  function noeudLien(s) {
    if (s.origine) return el("a", { class: "msg-lien", href: s.origine }, s.nom);
    if (!cartes.has(s.href)) return el("a", { class: "msg-lien", href: s.href }, s.nom);
    const c = cartes.get(s.href);
    if (!c) return el("span", { class: "msg-carte msg-carte-refus" }, `Tu ne peux pas ouvrir ${s.ce}`);
    // Un accès donné s'ouvre par la page de lecture de Messages, et son image par sa vignette à lui : jamais l'original, jamais la vignette d'un espace.
    const adresse = c.href || s.href;
    const voir =
      c.kind === "file" &&
      c.thumb &&
      el("img", { class: "msg-carte-image", src: adresse.startsWith("/messages/acces/files/") ? `${adresse}/image` : `${s.href}/thumb`, alt: c.title, width: 240, height: 180, loading: "lazy" });
    const carte = el(
      "a",
      { class: `msg-carte msg-carte-${c.kind}${c.done ? " faite" : ""}`, href: adresse },
      voir,
      el("span", { class: "msg-carte-genre" }, c.kind === "space" && c.color ? el("i", { class: "msg-pastille", "data-accent": c.color, "aria-hidden": "true" }) : null, KINDS[c.kind]),
      el("b", { class: "msg-carte-titre" }, c.title || s.nom),
      detail(c) && el("span", { class: "msg-carte-espace" }, detail(c)),
      c.space && c.kind !== "space" && el("span", { class: "msg-carte-espace" }, c.space),
    );
    // Pas d'image qui s'ouvre (fichier retiré, vignette absente) : la carte garde son nom, son type et sa taille.
    if (voir) voir.addEventListener("error", () => voir.remove(), { once: true });
    return carte;
  }

  /** Mon accès donné par ce message, pour ce lien (la liste vient du serveur, jamais de ce que l'écran croit avoir fait). */
  let donnes = new Map();
  let accesLu = "";
  let versionAcces = 0;
  /** Le lien d'un message, avec « Accès donné · Retirer » dessous quand c'est mon message et que j'y ai donné l'accès. */
  function maillon(s, m) {
    const noeud = noeudLien(s);
    if (!m || s.origine || m.author?.id !== moi || !donnes.get(m.id)?.has(s.href)) return noeud;
    const retirer = el("button", { class: "msg-acces-retirer", type: "button", "aria-label": `Retirer l'accès à ${s.ce}`, onclick: (e) => retirerAcces(m, s, e.currentTarget) }, "Retirer");
    return el("span", { class: "msg-acces-bloc" }, noeud, el("span", { class: "msg-acces" }, "Accès donné · ", retirer));
  }

  /** Les accès que j'ai donnés dans cette conversation : à l'ouverture, après chaque don, retrait ou modification. */
  async function relireAcces() {
    if (!conv || !ouverte) return;
    if (!conv.messages.some((m) => m.author?.id === moi && !m.deleted && !m.event && liensDe(m.text).length)) {
      donnes = new Map();
      accesLu = "";
      return;
    }
    const version = ++versionAcces;
    try {
      const r = await api("GET", `/conversations/${ouverte}/access`);
      if (version !== versionAcces || !Array.isArray(r?.given)) return;
      const lus = r.given.filter((g) => Number.isInteger(g?.message) && Array.isArray(g.links));
      const recus = new Map(lus.map((g) => [g.message, new Set(g.links.filter((l) => typeof l === "string"))]));
      // Un don resté sans réponse que la liste confirme : plus rien à confirmer (pas « Accès donné » et « pas confirmé » ensemble).
      const confirmes = dons.filter((d) => d.inconnu && recus.get(d.message)?.has(d.link));
      if (confirmes.length) {
        dons = dons.filter((d) => !confirmes.includes(d));
        garderDons();
        accesLu = "";
      }
      const cle = JSON.stringify(lus);
      if (cle === accesLu) return;
      accesLu = cle;
      donnes = recus;
      rendreEnGardantLaPlace();
    } catch {
      // Pas de réponse : la ligne reste comme elle était ; le prochain geste la relit.
    }
  }

  async function retirerAcces(m, s, bouton) {
    bouton.disabled = true;
    const fait = await tenter(async () => {
      await api("POST", `/messages/${m.id}/access/remove`, { link: s.href });
      return true;
    });
    if (!fait) {
      bouton.disabled = false;
      return;
    }
    // Retiré : plus de ligne « Accès donné » tout de suite, même si la relecture échoue ; un don resté sans réponse sur ce lien ne repart pas.
    donnes.get(m.id)?.delete(s.href);
    accesLu = "";
    dons = dons.filter((d) => !(d.message === m.id && d.link === s.href));
    garderDons();
    rendreEnGardantLaPlace();
    oublierCartes(m.text);
    relireAcces();
  }

  /** Seul un lien vers une note, une tâche, un fichier ou un rendez-vous de Survol se touche ; une autre
      adresse reste du texte (pas de faux lien). L'accès est celui de Survol. */
  function corps(texte, m) {
    const p = el("p", { class: "msg-texte" });
    const cites = texte.includes("@") && conv.kind === "groupe" ? mentions(texte, nomsCites().noms, true) : [];
    // Le texte entre deux liens, avec les noms cités en couleur (textContent : le nom reste du texte).
    const ajouter = (de, a) => {
      let i = de;
      for (const c of cites.filter((x) => x.debut >= de && x.fin <= a)) {
        p.append(texte.slice(i, c.debut), mention(c, texte.slice(c.debut, c.fin)));
        i = c.fin;
      }
      p.append(texte.slice(i, a));
    };
    let debut = 0;
    for (const trouve of texte.matchAll(LIEN)) {
      const survol = lienSurvol(trouve[0]);
      if (!survol) continue;
      ajouter(debut, trouve.index);
      p.append(maillon(survol, m));
      debut = trouve.index + trouve[0].length;
    }
    ajouter(debut, texte.length);
    return p;
  }

  /** Les membres qu'un « @Nom » peut viser : ceux qui ont répondu, avec leur nom sans « @ » de tête. */
  function nomsCites() {
    const membres = conv.members.filter((m) => !m.pending);
    return { membres, noms: membres.map((m) => m.name.replace(/^@/, "")) };
  }
  /** Un nom cité : la couleur de la personne ; le mien, ou « @tous », surligné. */
  function mention(c, texte) {
    const { membres } = nomsCites();
    const vises = c.membres.map((j) => membres[j]);
    const accent = vises.length === 1 && /^[a-z]+$/.test(vises[0].color) ? vises[0].color : null;
    const moi_ = c.tous || vises.some((m) => m.id === moi);
    return el("span", { class: `msg-mention${c.tous ? " tous" : ""}${moi_ ? " moi" : ""}`, "data-accent": accent }, texte);
  }

  // ------------------------------------------------------------ La liste

  function apercu(c) {
    if (c.state === "invite") return `${c.from || "Quelqu'un"} t'invite dans ce groupe`;
    if (!c.preview) return "";
    const texte = enLigne(c.preview);
    if (c.from_me) return `Toi : ${texte}`;
    return c.kind === "groupe" ? `${prenom(c.from)} : ${texte}` : texte;
  }
  /** Le prénom seul dans la liste : le nom complet mangeait l'aperçu. « @nom » et « Un compte » restent entiers. */
  const prenom = (nom) => (!nom ? "Compte supprimé" : /^@|^Un compte$/.test(nom) ? nom : nom.split(" ")[0]);

  const initiales = (nom) =>
    nom
      .split(/\s+/)
      .map((mot) => mot.replace(/^@/, "")[0] || "")
      .slice(0, 2)
      .join("")
      .toUpperCase();
  const avatar = (texte, accent) => el("span", { class: "avatar", "data-accent": accent, "aria-hidden": "true" }, texte);
  const libelle = (titre, detail) =>
    el("span", { class: "ios-t" }, el("span", { class: "ios-n" }, titre), detail && el("span", { class: "ios-s" }, detail));

  function ligneListe(c) {
    const quand = jour(c.at) === jour(Date.now() / 1000) ? heure(c.at) : court(c.at);
    const detail = c.muted ? `Silencieux · ${apercu(c)}` : apercu(c);
    const contenu = [
      avatar(initiales(c.title)),
      libelle(c.title, detail),
      el(
        "span",
        { class: "ios-d" },
        el("time", {}, quand),
        c.unread > 0 && el("b", { class: c.muted ? "nav-n muet" : "nav-n" }, String(c.unread), el("span", { class: "sr-only" }, " à lire")),
      ),
    ];
    if (c.state !== "invite") {
      const lien = {
        class: `ios-row has-avatar${c.unread ? " non-lu" : ""}`,
        href: `/messages/${c.id}`,
        "aria-current": c.id === ouverte && "page",
      };
      return el("li", {}, el("a", lien, ...contenu));
    }
    const repondre = (accept) => async () => {
      await tenter(() => api("POST", `/conversations/${c.id}/answer`, { accept }));
      relireListe();
    };
    return el(
      "li",
      {},
      el("div", { class: "ios-row has-avatar" }, ...contenu),
      el(
        "div",
        { class: "msg-boutons" },
        el("button", { class: "btn btn-primary", type: "button", onclick: repondre(true) }, "Accepter"),
        el("button", { class: "btn", type: "button", onclick: repondre(false) }, "Refuser"),
      ),
    );
  }

  /** Une demande par @nom : qui, et rien d'autre. */
  function demandeRecue(d) {
    const repondre = (accept) => async () => {
      const lu = await tenter(() => api("POST", `/requests/${d.id}/answer`, { accept }));
      if (lu?.conversation) location.assign(`/messages/${lu.conversation}`);
      else relireListe();
    };
    return el(
      "li",
      {},
      el("div", { class: "ios-row has-avatar" }, avatar(d.from.initials, d.from.color), libelle(d.from.name, `@${d.username} voudrait t'écrire`)),
      el(
        "div",
        { class: "msg-boutons" },
        el("button", { class: "btn btn-primary", type: "button", onclick: repondre(true) }, "Accepter"),
        el("button", { class: "btn", type: "button", onclick: repondre(false) }, "Refuser"),
      ),
      // Bloquer et signaler pèsent moins qu'accepter ou refuser : des liens, à la suite de la phrase.
      el(
        "p",
        { class: "hint msg-aide" },
        "Si tu refuses, cette personne n'en est pas prévenue. ",
        el(
          "span",
          { class: "msg-liens" },
          el("a", { href: `/bloquer/${d.from.id}` }, "Bloquer"),
          el("a", { href: `/signaler/profil/${d.from.id}` }, "Signaler"),
        ),
      ),
    );
  }

  /** Posée une fois : sans réponse, c'est non. */
  function poser(question) {
    const repondre = (requests) => async () => {
      if ((await tenter(() => api("PUT", "/settings", { requests }))) === undefined) return;
      demandes.question = null;
      rendreListe();
    };
    return el(
      "section",
      { class: "card msg-question", "aria-label": question.title },
      el(
        "div",
        { class: "card-body stack" },
        el("p", {}, el("strong", {}, question.title)),
        el("p", { class: "hint" }, question.help),
        el(
          "div",
          { class: "msg-boutons" },
          el("button", { class: "btn", type: "button", onclick: repondre(true) }, question.yes),
          el("button", { class: "btn", type: "button", onclick: repondre(false) }, question.no),
        ),
      ),
    );
  }

  /** Filtrer la liste par nom, sans serveur : à partir de dix conversations. Sans accents ni casse. */
  const sansAccent = (texte) => texte.normalize("NFD").replace(/\p{Diacritic}/gu, "").toLowerCase();
  let filtre = "";
  const champFiltre = el("input", { type: "search", class: "msg-filtre", "aria-label": "Filtrer les conversations", placeholder: "Filtrer par nom", autocomplete: "off", hidden: true });
  $("[data-conversations]").before(champFiltre);
  ecouter(champFiltre, "input", () => {
    filtre = sansAccent(champFiltre.value.trim());
    rendreListe();
  });

  /** Les demandes et invitations repliées (plus d'une) restent repliées ou ouvertes d'une relecture à l'autre. */
  let attenteOuverte = false;

  function rendreListe() {
    const bloc = $("[data-conversations]");
    const invitations = liste.filter((c) => c.state === "invite");
    const autres = liste.filter((c) => c.state !== "invite");
    champFiltre.hidden = autres.length < 10;
    if (champFiltre.hidden) {
      champFiltre.value = "";
      filtre = "";
    }
    const trouvees = filtre ? autres.filter((c) => sansAccent(c.title).includes(filtre)) : autres;
    const { received = [], sent = [], question, note } = demandes || {};
    const titre = (texte) => el("h2", { class: "ios-label" }, texte);
    const groupe = (texte, lignes) =>
      lignes.length ? [titre(texte), el("ul", { class: "ios-list", role: "list" }, ...lignes.map(ligneListe))] : [];
    // À traiter : les demandes, puis les invitations. À deux ou plus, une ligne les replie : la première conversation reste à l'écran.
    const atraiter = [...(received.length ? [titre("Demandes"), el("ul", { class: "ios-list", role: "list" }, ...received.map(demandeRecue))] : []), ...groupe("Invitations", invitations)];
    const nombre = received.length + invitations.length;
    const quoi = received.length && invitations.length ? "Demandes et invitations" : received.length ? "Demandes" : "Invitations";
    bloc.replaceChildren(
      ...(nombre > 1
        ? [
            el(
              "details",
              { class: "msg-attend", open: attenteOuverte, ontoggle: (e) => (attenteOuverte = e.target.open) },
              el("summary", { class: "msg-tout" }, `${quoi}, ${nombre}`),
              ...atraiter,
            ),
          ]
        : atraiter),
      ...(filtre && !trouvees.length ? [el("p", { class: "hint msg-aide" }, "Aucune conversation à ce nom.")] : groupe("Conversations", trouvees)),
    );
    if (question) bloc.prepend(poser(question));
    if (sent.length) {
      const envoyee = (d) =>
        el("li", {}, el("div", { class: "ios-row" }, libelle(`@${d.username}`, "Demande envoyée"), el("span", { class: "ios-d" }, el("time", {}, court(d.at)))));
      bloc.append(
        titre("Demandes envoyées"),
        el("ul", { class: "ios-list", role: "list" }, ...sent.map(envoyee)),
        el("p", { class: "hint msg-aide" }, note),
      );
    }
    window.htmx?.process(bloc);
    // Rien du tout : la première action sous la phrase, et pas de « Choisis une conversation » à droite.
    const vide = liste.length + received.length + sent.length === 0;
    $("[data-aucune]").hidden = !vide;
    racine.querySelector(".msg-choisir")?.toggleAttribute("hidden", vide);
  }

  function pastille(n) {
    const b = document.querySelector(".sidebar [data-non-lus]");
    if (b) {
      b.hidden = n === 0;
      b.querySelector("[data-n]").textContent = n;
    }
    document.getElementById("app").toggleAttribute("data-messages", n > 0);
  }

  let listeAttend;
  function relireListe() {
    clearTimeout(listeAttend);
    listeAttend = setTimeout(async () => {
      try {
        const lu = await api("GET", "/conversations");
        liste = lu.conversations;
        demandes = lu.requests;
        rendreListe();
        pastille(lu.unread);
      } catch {
        // Hors ligne : la reconnexion relira.
      }
    }, 250);
  }

  // ------------------------------------------------------------ Envois en attente

  const RESERVE = `survol-messages-${moi}`;
  /** Envois pas encore confirmés, toutes conversations : `etat` vaut
      `attend`, `envoi` ou `echec` (`refus` : la raison du serveur). */
  let attente = [];
  try {
    attente = JSON.parse(sessionStorage.getItem(RESERVE)) || [];
    // Page fermée en plein envoi : à renvoyer, avec la même clé.
    for (const e of attente) {
      if (!e.refus) e.etat = "attend";
      // Relu du stockage (page rouverte, onglet dupliqué) : le message repart seul, mais l'accès a pu être retiré entre-temps.
      if (e.acces?.length) e.relu = true;
    }
  } catch {
    attente = [];
  }
  function garder() {
    try {
      if (attente.length) sessionStorage.setItem(RESERVE, JSON.stringify(attente));
      else sessionStorage.removeItem(RESERVE);
    } catch {
      // Stockage refusé : l'attente vit le temps de la page.
    }
  }
  function oublier(key) {
    attente = attente.filter((e) => e.key !== key);
    garder();
  }

  /** Les accès à donner, un par lien, une fois le message parti : `etat` vaut `attend`, `envoi` ou `echec` (`refus` : le serveur a dit non). */
  const RESERVE_DONS = `survol-messages-dons-${moi}`;
  let dons = [];
  try {
    dons = (JSON.parse(sessionStorage.getItem(RESERVE_DONS)) || []).filter((d) => Number.isInteger(d?.message) && Number.isInteger(d.conversation) && typeof d.link === "string");
    // Un don resté en route avant le rechargement a un résultat inconnu : il ne repart que par « Réessayer ».
    for (const d of dons) if (!d.refus) Object.assign(d, { etat: "echec", inconnu: true });
  } catch {
    dons = [];
  }
  function garderDons() {
    try {
      if (dons.length) sessionStorage.setItem(RESERVE_DONS, JSON.stringify(dons));
      else sessionStorage.removeItem(RESERVE_DONS);
    } catch {
      // Stockage refusé : les accès à donner vivent le temps de la page.
    }
  }
  /** Les accès à donner de ce message : une seule file, pour le message qui part et pour celui qu'on modifie. */
  function empilerDons(message, conversation, liens, inconnu = false) {
    for (const link of liens) if (!dons.some((d) => d.message === message && d.link === link)) dons.push({ message, conversation, link, etat: inconnu ? "echec" : "attend", inconnu });
    garderDons();
  }
  /** Le message de cette clé est parti : ses accès passent dans `dons`, gardés, avant que l'envoi en attente soit oublié (par la réponse, ou par la rediffusion qui arrive avant elle). */
  function accesDe(key, m) {
    const e = attente.find((x) => x.key === key);
    if (!e?.acces?.length) return;
    // Un envoi relu du stockage n'a pas de réponse sûre : ses accès attendent « Réessayer ».
    empilerDons(m.id, e.conversation, e.acces, e.relu === true);
    e.acces = undefined;
    garder();
    donnerLiens();
  }
  let donEnCours = false;
  /** Un accès après l'autre : « Accès donné » ne s'écrit jamais ici, il vient de la liste du serveur. */
  async function donnerLiens() {
    if (donEnCours) return;
    donEnCours = true;
    let d;
    let donne = false;
    while (!fin.signal.aborted && (d = dons.find((x) => x.etat === "attend"))) {
      d.etat = "envoi";
      // Gardé avant l'appel : un rechargement en plein envoi sait que le résultat est inconnu.
      garderDons();
      try {
        await api("POST", `/messages/${d.message}/access`, { link: d.link });
        dons = dons.filter((x) => x !== d);
        donne = true;
      } catch (erreur) {
        if (fin.signal.aborted) break;
        d.etat = "echec";
        // 400 dit sa raison ; 404, 403 : rien de plus à dire. Sans réponse du serveur (réseau, 5xx), le don a pu être fait : résultat inconnu.
        d.refus = erreur.refus ? (erreur.statut === 400 ? erreur.message : "refus") : null;
        d.inconnu = !erreur.refus;
      }
      garderDons();
      if (conv) rendreEnGardantLaPlace();
      donne = true;
    }
    donEnCours = false;
    // Dans tous les cas la liste du serveur dit où l'on en est.
    if (donne) relireAcces();
  }
  /** Sous mon message : l'accès en route, ou ce qui n'a pas pu se faire, avec « Réessayer ». */
  function etatsDons(m) {
    return dons
      .filter((d) => d.message === m.id)
      .map((d) => {
        const ce = GENRES[/^\/([a-z/]+)\/\d+$/.exec(d.link)?.[1]]?.ce || "ce lien";
        if (d.etat !== "echec") return el("p", { class: "msg-etat" }, `Accès à ${ce} en cours…`);
        const raison = d.inconnu ? `L'accès à ${ce} n'est pas confirmé.` : d.refus !== "refus" ? d.refus : `L'accès à ${ce} n'a pas pu être donné.`;
        const reessayer = () => {
          d.etat = "attend";
          d.refus = null;
          d.inconnu = false;
          garderDons();
          rendreMessages();
          donnerLiens();
        };
        const laisser = () => {
          dons = dons.filter((x) => x !== d);
          garderDons();
          rendreMessages();
        };
        return el(
          "div",
          { class: "msg-donfait" },
          el("p", { class: "msg-etat msg-erreur", role: "alert" }, raison),
          el("p", { class: "msg-boutons" }, el("button", { class: "btn", type: "button", onclick: reessayer }, "Réessayer"), el("button", { class: "btn", type: "button", onclick: laisser }, "Laisser")),
        );
      });
  }

  let envoiEnCours = false;
  let echecs = 0;
  let nouvelEssai;
  /** Envoie ce qui attend, un à la fois : l'ordre d'écriture est gardé. */
  async function vider() {
    if (envoiEnCours) return;
    envoiEnCours = true;
    let e;
    while (!fin.signal.aborted && (e = attente.find((x) => x.etat === "attend"))) {
      e.etat = "envoi";
      rendreAttente();
      try {
        const m = await api("POST", `/conversations/${e.conversation}/messages`, {
          text: e.text,
          key: e.key,
          reply_to: e.reply_to?.id ?? null,
        });
        echecs = 0;
        // Le message est parti : ses accès se donnent maintenant, un par lien, et se disent sur lui s'ils échouent.
        accesDe(e.key, m);
        oublier(e.key);
        if (e.conversation === ouverte) recevoir(m);
        relireListe();
      } catch (erreur) {
        if (fin.signal.aborted) break;
        e.etat = "echec";
        e.refus = erreur.refus ? erreur.message : null;
        // Réseau coupé : ce qui suit attend aussi, pour rester dans l'ordre.
        // Nouvel essai seul, de 3 à 30 secondes : le canal en direct peut
        // survivre à une requête perdue, et « online » n'arrive pas toujours.
        if (!e.refus) {
          for (const x of attente) if (x.etat === "attend") x.etat = "echec";
          clearTimeout(nouvelEssai);
          nouvelEssai = setTimeout(relancer, Math.min(30000, 3000 * 2 ** echecs++));
        }
        garder();
      }
    }
    envoiEnCours = false;
    rendreAttente();
  }

  /** Tout ce que le serveur n'a pas refusé repart, dans l'ordre. */
  function relancer() {
    for (const e of attente) if (e.etat === "echec" && !e.refus) e.etat = "attend";
    vider();
  }

  // ------------------------------------------------------------ La conversation

  const defile = $("[data-defile]");
  const ol = $("[data-messages]");
  const saisie = $("[data-saisie]");
  const champ = saisie?.elements.texte;
  const enBas = () => defile.scrollHeight - defile.scrollTop - defile.clientHeight < 80;
  function descendre() {
    defile.scrollTop = defile.scrollHeight;
    $("[data-bas]").hidden = true;
  }
  /** Redessiné ou redimensionné, sans message de plus : le fil reste en bas, sans pousser le trait « Nouveaux messages » hors de l'écran. */
  function suivre() {
    const trait = document.getElementById("nouveaux");
    if (trait && trait.offsetTop >= defile.scrollTop) defile.scrollTop = trait.offsetTop - 12;
    else descendre();
  }

  const EVENEMENTS = {
    cree: ["a créé", "as créé", " le groupe"],
    rejoint: ["a rejoint", "as rejoint", " le groupe"],
    parti: ["a quitté", "as quitté", " le groupe"],
    retire: ["a été retiré", "as été retiré", " du groupe"],
    renomme: ["a renommé", "as renommé", " le groupe"],
  };

  function viser(id) {
    const cible = document.getElementById(`m${id}`);
    if (!cible) return dire("Ce message est plus ancien : remonte dans la conversation.");
    cible.scrollIntoView({ block: "center" });
    cible.classList.add("msg-vise");
    setTimeout(() => cible.classList.remove("msg-vise"), 1500);
  }

  function citation(c) {
    const attributs = c.id ? { type: "button", onclick: () => viser(c.id) } : {};
    return el(
      c.id ? "button" : "span",
      { class: "msg-citation", ...attributs },
      c.name && el("b", {}, c.name),
      el("span", {}, enLigne(c.text)),
    );
  }

  function reaction(m, r) {
    const pose = r.users.includes(moi);
    return el(
      "button",
      {
        class: "chip",
        type: "button",
        "aria-current": pose && "true",
        "aria-pressed": String(pose),
        "aria-label": `${r.emoji}, ${r.users.length}${pose ? ", retirer la tienne" : ", ajouter la tienne"}`,
        onclick: () => reagir(m, pose ? null : r.emoji),
      },
      `${r.emoji} ${r.users.length}`,
    );
  }

  /** `avant` : le message du dessus. Même auteur, moins de 5 minutes : groupés. */
  function ligne(m, avant) {
    const mien = m.author?.id === moi;
    const nom = m.author?.name || "Compte supprimé";
    if (m.event) {
      // À deux, on n'arrive que par une demande acceptée.
      const [lui, toi, suite] = conv.kind === "groupe" ? EVENEMENTS[m.event] : ["a accepté", "as accepté", " la demande"];
      return el("li", { class: "msg-evenement", id: `m${m.id}` }, mien ? `Tu ${toi}${suite}` : `${nom} ${lui}${suite}`);
    }
    const suite = Boolean(
      avant?.author && !avant.event && avant.author.id === m.author?.id && m.at - avant.at < 300 && jour(avant.at) === jour(m.at),
    );
    return el(
      "li",
      { class: `msg-m${mien ? " mien" : ""}${suite ? " suite" : ""}`, id: `m${m.id}` },
      !mien &&
        avatar(m.author?.initials || "?", m.author?.color),
      el(
        "div",
        { class: "msg-bloc" },
        !suite && el("p", { class: "msg-nom" }, el("b", { class: (mien || conv.kind !== "groupe") && "sr-only" }, mien ? "Toi" : nom), " ", el("time", {}, heure(m.at))),
        el("div", { class: "msg-rang" }, bulle(m), !m.deleted && outils(m, mien ? "ton message" : `le message de ${nom}`)),
        ...(mien && !m.deleted ? etatsDons(m) : []),
        m.reactions.length > 0 && el("div", { class: "msg-reactions" }, ...m.reactions.map((r) => reaction(m, r))),
      ),
    );
  }

  function bulle(m) {
    const b = el(
      "div",
      { class: "msg-bulle" },
      m.reply_to && !m.deleted && citation(m.reply_to),
      m.deleted ? el("p", { class: "msg-texte muted" }, "Message supprimé") : corps(m.text, m),
      m.edited && !m.deleted && el("small", {}, "modifié"),
    );
    if (!m.deleted) appuiLong(b, () => actions(m));
    return b;
  }

  /** Souris : les gestes de tous les jours contre la bulle, au survol et au focus. Au doigt, seul « … » reste (l'appui long fait le reste). */
  const SOURIS = matchMedia("(hover: hover) and (pointer: fine)").matches;
  function outils(m, quoi) {
    const plus = el(
      "button",
      { class: "icon-btn msg-plus", type: "button", "data-outil": "plus", "data-message": m.id, "aria-haspopup": "dialog", "aria-label": `Actions sur ${quoi}, ${heure(m.at)}`, onclick: (e) => actions(m, e.currentTarget) },
      $('[data-ic="more"]').content.cloneNode(true),
    );
    const geste = (texte, faire, haspopup) =>
      el("button", { class: "msg-outil", type: "button", tabindex: -1, "data-outil": texte, "data-message": m.id, "aria-haspopup": haspopup, "aria-label": `${texte}, ${quoi}`, onclick: faire }, texte);
    return el(
      "div",
      { class: "msg-outils" },
      SOURIS && conv.state === "open" && geste("Répondre", () => preparer(m, "repondre")),
      SOURIS && conv.state === "open" && geste("Réagir", (e) => actions(m, e.currentTarget, true), "dialog"),
      SOURIS && espaces().length > 0 && geste("Tâche", (e) => versSurvol(m, "tache", e.currentTarget), "dialog"),
      plus,
    );
  }

  /** Appui long au doigt (380 ms, comme une carte de Tâches). Un doigt qui
      glisse fait défiler ; un appui court laisse les liens agir. */
  function appuiLong(b, faire) {
    let depart = null;
    let minuteur;
    const lacher = () => {
      clearTimeout(minuteur);
      depart = null;
      b.classList.remove("presse");
    };
    ecouter(b, "pointerdown", (e) => {
      if (e.pointerType === "mouse") return;
      depart = { x: e.clientX, y: e.clientY };
      b.classList.add("presse");
      minuteur = setTimeout(() => {
        lacher();
        // Le relâcher de cet appui ne doit pas ouvrir le lien touché.
        const avaler = (clic) => {
          clic.preventDefault();
          clic.stopPropagation();
        };
        addEventListener("click", avaler, { capture: true, once: true });
        setTimeout(() => removeEventListener("click", avaler, { capture: true }), 700);
        faire();
      }, 380);
    });
    ecouter(b, "pointermove", (e) => {
      if (depart && Math.hypot(e.clientX - depart.x, e.clientY - depart.y) > 8) lacher();
    });
    for (const quoi of ["pointerup", "pointercancel", "pointerleave"]) ecouter(b, quoi, lacher);
    // Le menu du système, sur un lien, ne s'ouvre pas par-dessus.
    ecouter(b, "contextmenu", (e) => depart && e.preventDefault());
  }

  /** Le premier message pas lu à l'ouverture : le trait « Nouveaux messages » est posé avant lui, jusqu'à la sortie.
      Lu avant de marquer lu. Plus de non lus que de messages chargés : avant le plus ancien chargé, « Messages plus anciens » donne la suite. */
  let traitAvant = 0;
  /** Ce que j'avais lu à l'ouverture : le trait se recalcule avec lui quand des messages plus anciens arrivent. */
  const luOuverture = conv?.members.find((m) => m.id === moi)?.read ?? 0;
  function chercherTrait() {
    const lu = luOuverture;
    const premier = conv.messages.find((m) => m.id > lu && m.author?.id !== moi && !m.event && !m.deleted);
    // Rien de lu avant lui : le trait ne dirait rien.
    const avant = premier && (conv.more || conv.messages.some((m) => m.id < premier.id && !m.event));
    traitAvant = avant ? premier.id : 0;
  }

  function rendreMessages() {
    // Le fil est redessiné : au clavier, le focus retrouve son message.
    const actif = document.activeElement;
    const foyer = ol.contains(actif) && actif.closest("li[id]")?.id;
    const outilActif = actif?.dataset?.outil;
    const noeuds = [];
    let avant = null;
    for (const m of conv.messages) {
      if (!avant || jour(avant.at) !== jour(m.at)) noeuds.push(el("li", { class: "msg-jour" }, jour(m.at)));
      if (m.id === traitAvant) noeuds.push(el("li", { class: "msg-nouveau", id: "nouveaux" }, "Nouveaux messages"));
      noeuds.push(ligne(m, avant));
      avant = m;
    }
    ol.replaceChildren(...noeuds);
    $("[data-anciens]").hidden = !conv.more;
    window.htmx?.process(ol);
    rendreAttente();
    rendreLu();
    chargerCartes();
    if (foyer) document.getElementById(foyer)?.querySelector(outilActif ? `[data-outil="${outilActif}"]` : ".msg-plus")?.focus({ preventScroll: true });
    // Une feuille ouverte sur un bouton qui vient d'être redessiné : elle se repose contre le nouveau.
    const ouverte_ = $("[data-actions]");
    if (ouverte_.open && ancreFeuille?.dataset.outil) {
      ancreFeuille = boutonDe(ancreFeuille) || ancreFeuille;
      placer(ouverte_, ancreFeuille);
    }
  }

  function ligneAttente(e) {
    const echec = e.etat === "echec";
    const renvoyer = () => {
      e.etat = "attend";
      e.refus = null;
      vider();
    };
    const reprendre = () => {
      oublier(e.key);
      champ.value = champ.value ? `${champ.value}\n${e.text}` : e.text;
      for (const h of e.acces || []) accesChoisis.add(h);
      grandir();
      memoriser();
      verifierChamp();
      rendreAvertir();
      rendreAttente();
      champ.focus();
    };
    return el(
      "li",
      { class: "msg-m mien msg-attente" },
      el(
        "div",
        { class: "msg-bloc" },
        el("div", { class: "msg-rang" }, el("div", { class: "msg-bulle" }, e.reply_to && citation({ ...e.reply_to, id: null }), corps(e.text))),
        el(
          "p",
          { class: echec ? "msg-etat msg-erreur" : "msg-etat", role: echec && "alert" },
          echec ? e.refus || "Pas envoyé : pas de réseau." : "Envoi…",
        ),
        echec &&
          el(
            "p",
            { class: "msg-boutons" },
            el("button", { class: "btn", type: "button", onclick: renvoyer }, "Renvoyer"),
            el("button", { class: "btn", type: "button", onclick: reprendre }, "Modifier"),
          ),
      ),
    );
  }

  /** Mes envois pas encore confirmés, sous les messages. */
  function rendreAttente() {
    if (!conv) return;
    const suivait = enBas();
    for (const li of ol.querySelectorAll(".msg-attente")) li.remove();
    ol.append(...attente.filter((e) => e.conversation === ouverte).map(ligneAttente));
    if (suivait) suivre();
  }

  /** « Lu », sous mon dernier message, dès que quelqu'un l'a lu. */
  function rendreLu() {
    ol.querySelector(".msg-lu")?.remove();
    const dernier = conv.messages.filter((m) => m.author?.id === moi && !m.event).at(-1);
    if (!dernier) return;
    const lecteurs = conv.members.filter((p) => p.id !== moi && !p.pending && p.read >= dernier.id).length;
    if (!lecteurs) return;
    document
      .getElementById(`m${dernier.id}`)
      ?.querySelector(".msg-bloc")
      .append(el("p", { class: "msg-etat msg-lu" }, conv.kind === "groupe" ? `Lu par ${lecteurs}` : "Lu"));
  }

  const FERMEE = {
    gone: "Ce compte est supprimé : la conversation se lit, sans réponse possible.",
    blocked: "Tu as bloqué cette personne : plus de message entre vous.",
  };

  function rendreTete() {
    for (const e of tous("[data-titre]")) e.textContent = conv.title;
    const actifs = conv.members.filter((m) => !m.pending).length;
    const sous = conv.kind === "groupe" ? `${actifs} membre${actifs > 1 ? "s" : ""}` : "";
    for (const e of tous("[data-sous-titre]")) {
      e.textContent = sous;
      e.hidden = !sous;
    }
    const ferme = FERMEE[conv.state];
    // Bloquée : la sortie est dite (Réglages › Signalements liste les personnes bloquées, avec « Débloquer »).
    $("[data-ferme]").replaceChildren(...(ferme ? [ferme] : []), ...(conv.state === "blocked" ? [" ", el("a", { href: "/settings/signalements" }, "Débloquer")] : []));
    $("[data-ferme]").hidden = !ferme;
    saisie.hidden = Boolean(ferme);
  }

  /** Un message nouveau ou changé, à sa place : l'ordre est celui des numéros. */
  function recevoir(m) {
    const i = conv.messages.findIndex((x) => x.id === m.id);
    const suivait = enBas();
    const mien = m.author?.id === moi;
    const ancien = conv.messages[i];
    if (i >= 0) {
      conv.messages[i] = m;
    } else {
      // Plus ancien que ce qui est affiché : « Messages plus anciens » le donnera.
      if (conv.more && m.id < (conv.messages[0]?.id ?? 0)) return;
      conv.messages.push(m);
      conv.messages.sort((a, b) => a.id - b.id);
      if (!mien && !m.event) $("[data-annonce]").textContent = `${m.author?.name} : ${enLigne(m.text)}`;
    }
    if (mien && m.key) {
      accesDe(m.key, m);
      oublier(m.key);
    }
    // Rediffusé : un accès a pu être donné ou retiré. Sauf une réaction seule (même texte, d'autres réactions), les cartes de ses liens sont redemandées.
    const reaction = ancien && ancien.text === m.text && ancien.edited === m.edited && JSON.stringify(ancien.reactions) !== JSON.stringify(m.reactions);
    if (ancien && !reaction && !m.deleted && !m.event && liensDe(m.text).length) {
      for (const l of liensDe(m.text)) aRefaire.add(l.href);
      if (mien) relireAcces();
    }
    if (m.author) finEcrit(m.author.id);
    rendreMessages();
    if (suivait || (i < 0 && mien)) descendre();
    else if (i < 0) $("[data-bas]").hidden = false;
    marquerLu();
  }

  let luEnvoye = 0;
  /** Lu : seulement ce qui est à l'écran, page visible et fil en bas. */
  function marquerLu() {
    const dernier = conv?.messages.at(-1)?.id ?? 0;
    const deja = Math.max(luEnvoye, conv?.members.find((m) => m.id === moi)?.read ?? 0);
    if (document.visibilityState !== "visible" || dernier <= deja || !enBas()) return;
    luEnvoye = dernier;
    api("POST", `/conversations/${ouverte}/read`, { up_to: dernier }).then(relireListe, () => {
      luEnvoye = 0;
    });
  }

  async function relireConversation() {
    if (!conv) return;
    const connus = new Set(conv.messages.map((m) => m.id));
    try {
      const neuve = await api("GET", `/conversations/${ouverte}`);
      const suivait = enBas();
      // Les plus anciens déjà affichés restent, s'il n'y a pas de trou entre
      // eux et ce qui arrive ; sinon on repart des derniers.
      const premier = neuve.messages[0]?.id ?? 0;
      const gardes = conv.messages.filter((m) => m.id < premier);
      if (neuve.more && gardes.length && conv.messages.some((m) => m.id >= premier)) {
        neuve.messages = [...gardes, ...neuve.messages];
        neuve.more = conv.more;
      }
      // Un message arrivé (ou parti d'ici) pendant cette lecture n'y est pas encore : il reste.
      const dernier = neuve.messages.at(-1)?.id ?? 0;
      neuve.messages = [...neuve.messages, ...conv.messages.filter((m) => m.id > dernier && !connus.has(m.id))];
      conv = neuve;
      rendreTete();
      rendreMessages();
      relireAcces();
      if (suivait) neuve.messages.some((m) => !connus.has(m.id)) ? descendre() : suivre();
      marquerLu();
    } catch (erreur) {
      // Parti du groupe, ou retiré : retour à la liste.
      if (erreur.refus) location.assign("/messages");
    }
  }

  async function plusAnciens() {
    const premier = conv.messages[0]?.id;
    if (!premier) return;
    const page = await tenter(() => api("GET", `/conversations/${ouverte}?before=${premier}`));
    if (!page || conv.messages[0]?.id !== premier) return;
    const depuisLeBas = defile.scrollHeight - defile.scrollTop;
    conv.messages = [...page.messages, ...conv.messages];
    conv.more = page.more;
    if (traitAvant) chercherTrait();
    rendreMessages();
    defile.scrollTop = defile.scrollHeight - depuisLeBas;
  }

  // ------------------------------------------------------------ Écrire

  /** Ce que la saisie prépare : une réponse, ou la modification d'un message. */
  let repond = null;
  let modifie = null;
  /** Le brouillon, mis de côté pendant qu'on modifie un message. */
  let misDeCote = "";

  /** Le brouillon, par conversation, dans cet onglet : comme les envois en attente, il part avec la session. */
  const BROUILLON = `survol-brouillon-${moi}-${ouverte}`;
  function memoriser() {
    if (modifie) return;
    try {
      if (champ.value) sessionStorage.setItem(BROUILLON, champ.value);
      else sessionStorage.removeItem(BROUILLON);
    } catch {
      // Stockage refusé : le brouillon vit le temps de la page.
    }
  }

  function preparer(m, quoi) {
    fermerArobase();
    const modifiait = modifie;
    repond = quoi === "repondre" ? { id: m.id, name: m.author?.name || "Compte supprimé", text: m.text.slice(0, 140) } : null;
    modifie = quoi === "modifier" ? m : null;
    $("[data-cite]").hidden = !(repond || modifie);
    $("[data-cite-texte]").textContent = repond ? `Réponse à ${repond.name} : ${enLigne(repond.text)}` : "Modifier ton message";
    // Le choix de « Donner accès » est celui du texte qu'on écrit : il ne passe pas du brouillon au message modifié, ni l'inverse.
    if (Boolean(modifiait) !== Boolean(modifie)) {
      accesChoisis.clear();
      rendreAvertir();
    }
    if (modifie) {
      if (!modifiait) misDeCote = champ.value;
      champ.value = m.text;
    } else if (modifiait) {
      champ.value = misDeCote;
    }
    if (repond || modifie) champ.focus();
    grandir();
    memoriser();
    verifierChamp();
  }

  /** Le champ grandit avec le texte ; le CSS le borne. */
  // ------------------------------------------------------------ Avant l'envoi : qui ne pourra pas ouvrir le lien

  const avertir = el("p", { class: "msg-note msg-avertir", role: "status", hidden: true });
  saisie?.before(avertir);
  /** La clé (les liens) du champ ; celle pour laquelle un avertissement est demandé ou montré. */
  let cleChamp = "";
  let cleAvertie = "";
  let minuterie;
  const noms = (ids) => {
    const prenoms = ids.map((id) => conv.members.find((m) => m.id === id)).filter(Boolean).map((m) => prenom(m.name));
    return { prenoms, liste: prenoms.length > 1 ? `${prenoms.slice(0, -1).join(", ")} et ${prenoms.at(-1)}` : prenoms[0] };
  };
  /** Ce que la dernière vérification a trouvé, par lien : la phrase, et si l'auteur peut donner l'accès. */
  let avertis = [];
  /** Les liens dont « Donner accès à cette conversation » est touché : le brouillon les porte jusqu'à l'envoi ; un second toucher les retire. */
  const accesChoisis = new Set();
  function rendreAvertir() {
    const basculer = (href) => () => {
      if (!accesChoisis.delete(href)) accesChoisis.add(href);
      rendreAvertir();
    };
    avertir.replaceChildren(
      ...avertis.flatMap((a) => [
        el("span", { class: "msg-avertir-ligne" }, a.ligne),
        (a.donnable || accesChoisis.has(a.href)) &&
          el(
            "span",
            { class: "msg-donner" },
            el("button", { class: "btn msg-donner-bouton", type: "button", "aria-pressed": String(accesChoisis.has(a.href)), onclick: basculer(a.href) }, "Donner accès à cette conversation"),
            el("span", { class: "msg-donner-dit" }, a.href.startsWith("/notes/") ? "Chaque membre pourra la lire, avec ses changements à venir. Ses images et ses fichiers ne seront pas montrés." : "Chaque membre pourra le lire et le télécharger, avec ses changements à venir."),
          ),
      ]).filter(Boolean),
    );
    avertir.hidden = !avertis.length;
  }
  /** Une ligne au-dessus du champ quand il contient un lien que des membres ne pourront pas ouvrir ; l'envoi reste permis.
      Rien ne s'affiche si la liste est vide : le serveur ne dit pas que « tout le monde peut l'ouvrir ». Sous la ligne,
      « Donner accès à cette conversation » si le serveur dit que l'auteur peut le donner : rien n'est donné sans ce geste. */
  function verifierChamp() {
    clearTimeout(minuterie);
    const liens = [...new Map(liensDe(champ.value).map((l) => [l.href, l])).values()].slice(0, 10);
    const cle = liens.map((l) => l.href).join(" ");
    if (cle === cleChamp) return;
    // Les liens ont changé : l'ancien avertissement tombe tout de suite, et une réponse en retard est jetée.
    cleChamp = cle;
    cleAvertie = "";
    // Les lignes des liens qui restent dans le champ restent (un choix fait reste visible) ; celles des autres tombent.
    avertis = avertis.filter((a) => liens.some((l) => l.href === a.href));
    // Un lien retiré du champ emporte son choix.
    for (const h of accesChoisis) if (!liens.some((l) => l.href === h)) accesChoisis.delete(h);
    rendreAvertir();
    if (!liens.length) return;
    minuterie = setTimeout(async () => {
      cleAvertie = cle;
      try {
        const r = await api("GET", `/conversations/${ouverte}/cards?${new URLSearchParams({ links: liens.map((l) => l.href).join(" ") })}`);
        if (!Array.isArray(r.cards) || r.cards.length !== liens.length) throw new Error("Cartes inattendues");
        if (cleChamp !== cle) return;
        const ancien = avertis;
        avertis = r.cards.flatMap((c, i) => {
          const { prenoms, liste } = noms(Array.isArray(c?.cannot_open) ? c.cannot_open : []);
          return prenoms.length
            ? [{ href: liens[i].href, ligne: `${liste} ${prenoms.length > 1 ? "ne peuvent" : "ne peut"} pas ouvrir ${liens[i].ce}`, donnable: c.can_give === true }]
            : [];
        });
        // Un choix déjà fait garde sa ligne et son bouton (annulable) tant qu'il partira à l'envoi ; sans ligne connue, il tombe.
        for (const h of accesChoisis) {
          const a = ancien.find((x) => x.href === h);
          if (!avertis.some((x) => x.href === h)) {
            if (a) avertis.push(a);
            else accesChoisis.delete(h);
          }
        }
        rendreAvertir();
      } catch {
        // 429, hors ligne : pas de nouvel avertissement ; le prochain changement du champ réessaie. Un choix sans ligne visible tombe.
        for (const h of accesChoisis) if (!avertis.some((x) => x.href === h)) accesChoisis.delete(h);
        rendreAvertir();
        if (cleChamp === cle) cleChamp = "";
      }
    }, 400);
  }

  // ------------------------------------------------------------ Joindre

  /** La recherche de Survol (`/cmd/recherche`), pour « Joindre » et pour « @ » : les notes, tâches et fichiers trouvés, chacun
      avec son chemin court (`cible[1]`). Les rendez-vous ne s'ouvrent que chez leur auteur : on ne les joint pas. 429 : `limite`. */
  async function rechercher(mot) {
    const reponse = await fetch(`/cmd/recherche?q=${encodeURIComponent(mot)}`, { headers: entetes, signal: fin.signal });
    if (reponse.status === 429) throw Object.assign(new Error(), { limite: true });
    if (!reponse.ok) throw new Error();
    return (await reponse.json()).groupes
      .filter((g) => ["Notes", "Tâches", "Fichiers"].includes(g.nom))
      .flatMap((g) => g.items.map((i) => ({ ...i, groupe: g.nom })))
      .map((i) => ({ ...i, cible: DANS_SURVOL.exec(new URL(i.href, location.origin).pathname) }))
      .filter((i) => i.cible);
  }

  /** « + » dans le champ : on cherche une note, une tâche ou un fichier ; son lien simple s'ajoute au message (qui reste du texte). */
  function joindre(ancre) {
    const d = $("[data-actions]");
    d.setAttribute("aria-label", "Joindre une note, une tâche ou un fichier");
    const q = el("input", { type: "search", name: "q", autocomplete: "off", spellcheck: "false", placeholder: "Titre d'une note, d'une tâche, d'un fichier", "aria-label": "Chercher ce qu'il faut joindre" });
    const etat = el("p", { class: "msg-note", role: "status" });
    const resultats = el("div", { class: "msg-gens", role: "group", "aria-label": "Résultats" });
    let numero = 0;
    let attente;
    let occupe = false;
    const ajouter = async (chemin) => {
      if (occupe) return;
      occupe = true;
      etat.textContent = "";
      try {
        const r = await api("GET", `/conversations/${ouverte}/cards?${new URLSearchParams({ links: chemin })}`);
        // La feuille a été fermée (ou remplacée) pendant l'attente : rien à ajouter.
        if (!d.open || !q.isConnected) return;
        if (!r.cards?.[0]) {
          etat.textContent = "Tu ne peux pas joindre ça.";
          return;
        }
        const adresse = `${location.origin}${chemin}`;
        const texte = champ.value && !/\s$/.test(champ.value) ? `${champ.value} ${adresse}` : champ.value + adresse;
        if ([...texte].length > champ.maxLength) {
          etat.textContent = "Ton message serait trop long.";
          return;
        }
        champ.value = texte;
        champ.dispatchEvent(new Event("input"));
        d.close();
        champ.focus({ preventScroll: true });
      } catch (e) {
        if (!fin.signal.aborted && q.isConnected) etat.textContent = e.refus ? e.message : "Pas de réseau : réessaie.";
      } finally {
        occupe = false;
      }
    };
    const chercher = async () => {
      const mot = q.value.trim();
      const moi_ = ++numero;
      if ([...mot].filter((c) => /[\p{L}\p{N}]/u.test(c)).length < 2) {
        etat.textContent = "";
        return resultats.replaceChildren();
      }
      let trouves;
      try {
        trouves = await rechercher(mot);
      } catch (e) {
        if (moi_ !== numero) return;
        etat.textContent = e.limite ? "Beaucoup de recherches d'un coup : attends quelques secondes." : "La recherche n'a pas répondu.";
        return resultats.replaceChildren();
      }
      if (moi_ !== numero) return;
      etat.textContent = trouves.length ? "" : "Rien de trouvé.";
      resultats.replaceChildren(
        ...trouves.map((i) =>
          el(
            "button",
            { class: "ios-row", type: "button", onclick: () => ajouter(i.cible[1]) },
            // Les mots trouvés sont entre deux marques (\u0001 et \u0002) : le titre se lit en texte.
            libelle(i.titre.replace(/[\u0001\u0002]/g, ""), `${i.groupe.replace(/s$/, "")} · ${i.espace}`),
          ),
        ),
      );
    };
    ecouter(q, "input", () => {
      clearTimeout(attente);
      attente = setTimeout(chercher, 350);
    });
    feuille(
      d,
      ancre,
      el(
        "div",
        { class: "sheet-group" },
        el("p", { class: "sheet-head" }, el("b", {}, "Joindre"), el("span", {}, "Le lien est ajouté à ton message ; il s'ouvre pour ceux qui y ont accès.")),
        el("label", { class: "ios-row" }, el("span", { class: "ios-n" }, "Chercher"), q),
        etat,
        resultats,
      ),
    );
    q.focus();
  }

  // ------------------------------------------------------------ « @ » : personnes, espaces, éléments

  /** Taper « @ » dans le champ ouvre une liste au-dessus (la saisie reste visible, le clavier du téléphone aussi) :
      les membres et « @tous » dans un groupe, les espaces du compte, puis les notes, tâches et fichiers trouvés.
      Une personne s'écrit « @Nom » ; le reste, par son adresse courte, comme « Joindre ». Flèches, Entrée ou Tab
      choisissent, Échap ferme ; Entrée n'envoie pas le message tant qu'un choix est actif. */
  let fermerArobase = () => {};
  function brancherArobase() {
    const groupe = conv.kind === "groupe";
    const ul = el("ul", { class: "msg-arobase", id: "msg-arobase", role: "listbox", "aria-label": "Mentionner", hidden: true });
    const dit = el("span", { class: "sr-only", role: "status" });
    saisie.append(ul, dit);
    champ.setAttribute("role", "combobox");
    champ.setAttribute("aria-autocomplete", "list");
    champ.setAttribute("aria-controls", "msg-arobase");
    champ.setAttribute("aria-expanded", "false");
    let choix = [];
    let actif = -1;
    let jeton = null;
    let numero = 0;
    let attente;
    let choisi = false;

    const fermer = () => {
      clearTimeout(attente);
      numero++;
      jeton = null;
      choix = [];
      actif = -1;
      ul.hidden = true;
      ul.replaceChildren();
      dit.textContent = "";
      champ.setAttribute("aria-expanded", "false");
      champ.removeAttribute("aria-activedescendant");
    };
    const marquer = (i) => {
      actif = i;
      [...ul.children].forEach((li, j) => li.setAttribute("aria-selected", String(j === i)));
      if (i >= 0) {
        champ.setAttribute("aria-activedescendant", `msg-ar-${i}`);
        ul.children[i].scrollIntoView({ block: "nearest" });
      } else champ.removeAttribute("aria-activedescendant");
    };
    const dessiner = () => {
      const gardee = choix[actif]?.cle;
      ul.replaceChildren(
        ...choix.map((c, i) =>
          el(
            "li",
            {
              id: `msg-ar-${i}`,
              role: "option",
              class: "msg-arobase-ligne",
              "aria-selected": "false",
              // Au doigt comme à la souris, le champ garde le focus : le clavier ne se ferme pas.
              onpointerdown: (e) => e.preventDefault(),
              onclick: () => ecrire(c),
            },
            c.avatar || avatar(c.sigle, c.accent),
            libelle(c.nom, c.detail),
          ),
        ),
      );
      ul.hidden = !choix.length;
      champ.setAttribute("aria-expanded", String(choix.length > 0));
      dit.textContent = choix.length ? `${choix.length} proposition${choix.length > 1 ? "s" : ""}` : "";
      // Un choix est actif d'avance seulement si une personne, « @tous » ou un espace est proposé ; des notes, tâches ou
      // fichiers seuls ne volent pas Entrée (« rdv @18h30 », « @tous réunion » s'envoient).
      const gardeeAt = choix.findIndex((c) => c.cle === gardee);
      marquer(gardeeAt >= 0 ? gardeeAt : choix[0]?.genre === "element" ? -1 : choix.length ? 0 : -1);
    };
    const ecrire = (c) => {
      if (!jeton) return;
      const apres = champ.value.slice(0, jeton.debut) + c.texte + champ.value.slice(jeton.fin);
      if ([...apres].length > champ.maxLength) return dire("Ton message serait trop long.");
      champ.setRangeText(c.texte, jeton.debut, jeton.fin, "end");
      fermer();
      // Le champ a changé (brouillon, hauteur, avertissement) ; la liste ne se rouvre pas sur le nom qu'on vient de poser.
      choisi = true;
      champ.dispatchEvent(new Event("input"));
      choisi = false;
      champ.focus({ preventScroll: true });
    };

    const sans = (s) => sansAccent(s).trim();
    /** Le nom commence par ce qui est tapé, ou l'un de ses mots (« Ben » trouve « Karim Benali »). */
    const debutDeMot = (nom, mot) => {
      const mots = sans(nom).split(/\s+/);
      return mots.some((_, i) => mots.slice(i).join(" ").startsWith(mot));
    };
    function propositions(mot) {
      const m = sans(mot);
      const tous = "tous".startsWith(m) ? [{ cle: "tous", nom: "@tous", detail: "Tout le groupe", sigle: "@", texte: "@tous " }] : [];
      const personnes = conv.members
        .filter((p) => !p.pending && p.id !== moi && debutDeMot(p.name.replace(/^@/, ""), m))
        .slice(0, 6)
        .map((p) => ({ cle: `p${p.id}`, nom: p.name, detail: "Personne", sigle: p.initials, accent: p.color, texte: `@${p.name.replace(/^@/, "")} ` }));
      // « @ » seul : @tous d'abord ; dès qu'une lettre est tapée, les personnes d'abord.
      const gens = groupe ? (m ? [...personnes, ...tous] : [...tous, ...personnes]) : [];
      const lieux = espaces()
        .filter((o) => sans(o.textContent).includes(m))
        .slice(0, 4)
        .map((o) => ({ cle: `e${o.value}`, nom: o.textContent, detail: "Espace", sigle: [...o.textContent.trim()][0]?.toUpperCase() ?? "E", texte: `${location.origin}/spaces/${o.value} ` }));
      return [...gens, ...lieux];
    }
    async function actualiser() {
      if (choisi) return;
      const avant = champ.value.slice(0, champ.selectionStart);
      const m = champ.selectionStart === champ.selectionEnd && /(?:^|[^\p{Alphabetic}\p{N}])@([^@\n]{0,30})$/u.exec(avant);
      if (!m || /^\s/.test(m[1]) || m[1].split(/\s+/).length > 3) return fermer();
      const neuf = { debut: avant.length - m[1].length - 1, fin: avant.length, mot: m[1] };
      if (jeton && jeton.debut === neuf.debut && jeton.mot === neuf.mot) return;
      jeton = neuf;
      const moi_ = ++numero;
      clearTimeout(attente);
      const sur = propositions(neuf.mot);
      choix = sur;
      dessiner();
      if ([...neuf.mot].filter((c) => /[\p{L}\p{N}]/u.test(c)).length < 2) return;
      attente = setTimeout(async () => {
        let trouves;
        try {
          trouves = await rechercher(neuf.mot);
        } catch {
          return;
        }
        if (moi_ !== numero || fin.signal.aborted) return;
        const items = trouves.slice(0, 6).map((i) => ({
          cle: `i${i.cible[1]}`,
          // Les mots trouvés sont entre deux marques (\u0001 et \u0002) : le titre se lit en texte.
          nom: i.titre.replace(/[\u0001\u0002]/g, ""),
          detail: `${i.groupe.replace(/s$/, "")} · ${i.espace}`,
          sigle: i.groupe[0],
          texte: `${location.origin}${i.cible[1]} `,
          genre: "element",
        }));
        choix = [...sur, ...items];
        dessiner();
      }, 300);
    }

    // Avant le gestionnaire d'Entrée de la saisie : un choix actif ne laisse pas partir le message.
    ecouter(champ, "keydown", (e) => {
      if (ul.hidden || e.isComposing) return;
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const pas = e.key === "ArrowDown" ? 1 : -1;
        marquer(actif < 0 ? (pas > 0 ? 0 : choix.length - 1) : (actif + pas + choix.length) % choix.length);
      } else if ((e.key === "Enter" || e.key === "Tab") && !e.shiftKey && actif >= 0) {
        e.preventDefault();
        e.stopImmediatePropagation();
        ecrire(choix[actif]);
      } else if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        fermer();
      }
    });
    ecouter(champ, "input", actualiser);
    ecouter(champ, "click", actualiser);
    ecouter(champ, "keyup", (e) => {
      if (["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) actualiser();
    });
    ecouter(champ, "blur", fermer);
    fermerArobase = fermer;
    fin.signal.addEventListener("abort", fermer, { once: true });
  }

  function grandir() {
    if (CSS.supports("field-sizing", "content")) return;
    champ.style.height = "auto";
    champ.style.height = `${champ.scrollHeight}px`;
  }

  const cle = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), (o) => o.toString(16).padStart(2, "0")).join("");

  /** Le nom court de l'espace (`/e/<nom>`) est à soi : il ne part pas dans le message. Pour toute adresse de ce site qui
      le porte, il est retiré, quelle que soit la page (`/e/ecole/notes/3` → `/notes/3`, `/e/ecole/calendar` → `/calendar`,
      `/e/ecole` → la racine) et ce qui suit l'adresse (virgule, point, parenthèse) reste en place. */
  const sansEspace = (texte) => {
    const prefixe = `${location.origin}/e/`;
    return texte.replace(LIEN, (adresse) => {
      if (!adresse.startsWith(prefixe)) return adresse;
      const nom = /^[a-z0-9-]+(?![A-Za-z0-9_-])\/?/.exec(adresse.slice(prefixe.length));
      return nom ? `${location.origin}/${adresse.slice(prefixe.length + nom[0].length)}` : adresse;
    });
  };

  async function envoyer() {
    // Le champ se vide : la liste « @ » se ferme, et une recherche en retard ne la rouvre pas.
    fermerArobase();
    const text = sansEspace(champ.value.trim());
    if (!text) return;
    // Les accès touchés partent avec ce message, ou avec sa modification : le brouillon ne les garde plus.
    const acces = [...accesChoisis].filter((h) => avertis.some((a) => a.href === h) && liensDe(text).some((l) => l.href === h));
    accesChoisis.clear();
    if (modifie) {
      const cible = modifie.id;
      const m = await tenter(() => api("PATCH", `/messages/${cible}`, { text }));
      if (!m) {
        for (const h of acces) accesChoisis.add(h);
        rendreAvertir();
        return;
      }
      empilerDons(m.id, ouverte, acces);
      preparer(null);
      recevoir(m);
      donnerLiens();
      return;
    }
    attente.push({ conversation: ouverte, text, key: cle(), reply_to: repond, etat: "attend", acces: acces.length ? acces : undefined });
    garder();
    champ.value = "";
    verifierChamp();
    preparer(null);
    rendreAttente();
    descendre();
    relancer();
  }

  async function reagir(m, emoji) {
    const neuf = await tenter(() => api("PUT", `/messages/${m.id}/reaction`, { emoji }));
    if (neuf) recevoir(neuf);
  }

  // ------------------------------------------------------------ Feuilles

  /** Les espaces du compte (gabarit de la page) : « En faire une tâche » et « Mettre à l'agenda » en ont besoin. */
  const espaces = () => [...($("template[data-espaces]")?.content.children ?? [])];

  /** Un POST de formulaire sur une route du site : le texte part dans le corps, jamais dans l'adresse.
      Rend le code : 303 (redirection non suivie) ou 2xx est un succès ; 401, session finie. */
  async function posterFormulaire(chemin, champs) {
    const r = await fetch(chemin, {
      method: "POST",
      // HX-Request : une session finie répond 401, pas une redirection qu'on prendrait pour un succès.
      // X-Message-Local : l'écran dit lui-même « ajouté » ; le serveur ne garde pas le même message pour la page suivante.
      headers: { ...entetes, "Content-Type": "application/x-www-form-urlencoded", "HX-Request": "true", "X-Message-Local": "1" },
      body: new URLSearchParams(champs),
      redirect: "manual",
      signal: fin.signal,
    });
    // Le code reçu ; une redirection (non suivie) est le succès de ces formulaires.
    return r.type === "opaqueredirect" ? 303 : r.status;
  }

  /** La feuille « En faire une tâche » / « Mettre à l'agenda » : le texte du message (copié : il reste si le message est effacé), modifiable, une date, un espace.
      Aucune date n'est devinée dans le texte. Sans heure, l'événement dure la journée. */
  function versSurvol(m, genre, ancre) {
    const d = $("[data-actions]");
    const tache = genre === "tache";
    const titre = el("input", { type: "text", name: "title", maxlength: 200, required: true, value: m.text.replace(/\s+/g, " ").trim().slice(0, 200) });
    const date = el("input", { type: "date", name: "date", required: !tache, value: tache ? false : new Date().toLocaleDateString("sv-SE", { timeZone: "Europe/Paris" }) });
    const heure = el("input", { type: "time", name: "heure" });
    const espace = el("select", { name: "space_id" }, ...espaces().map((o) => o.cloneNode(true)));
    const erreur = el("p", { class: "msg-erreur", role: "alert" });
    const ligneChamp = (nom, champ) => el("label", { class: "ios-row" }, el("span", { class: "ios-n" }, nom), champ);
    const ajouter = el("button", { class: "ios-row ios-centre", type: "submit" }, "Ajouter");
    // Un espace autre que Perso : ce que les autres en verront.
    const perso = espace.value;
    const visible = el("p", { class: "msg-note", role: "status" });
    const direVisible = () => {
      visible.textContent = espace.value === perso ? "" : tache ? "Les membres de cet espace la verront." : "Toi seul le verras.";
    };
    espace.addEventListener("change", direVisible);
    const envoyer = async (e) => {
      e.preventDefault();
      erreur.textContent = "";
      const intitule = titre.value.trim();
      if (!intitule) {
        erreur.textContent = "Écris un texte.";
        titre.focus();
        return;
      }
      const commun = { title: intitule, space_id: espace.value };
      let champs = { ...commun, due_date: date.value, next: `/messages/${ouverte}` };
      if (!tache) {
        // Une heure donnée : une heure de durée (au plus jusqu'à 23 h 59) ; sinon toute la journée.
        const [h, min] = heure.value.split(":").map(Number);
        if (heure.value && h * 60 + min >= 23 * 60 + 59) {
          erreur.textContent = "Choisis une heure avant 23 h 59.";
          return;
        }
        const finMin = Math.min(h * 60 + min + 60, 23 * 60 + 59);
        const finHeure = `${String(Math.floor(finMin / 60)).padStart(2, "0")}:${String(finMin % 60).padStart(2, "0")}`;
        champs = { ...commun, date: date.value, ...(heure.value ? { start: heure.value, end: finHeure } : { all_day: "1" }) };
      }
      // Un second toucher ne crée pas un doublon ; le bouton revient si ça n'a pas marché.
      ajouter.disabled = true;
      let statut;
      try {
        statut = await posterFormulaire(tache ? "/tasks/quick" : "/calendar/events", champs);
      } catch {
        if (!fin.signal.aborted) erreur.textContent = "Pas de réseau : réessaie.";
        ajouter.disabled = false;
        return;
      }
      if (statut !== 303 && !(statut >= 200 && statut < 300)) {
        erreur.textContent =
          statut === 401
            ? "Ta session est terminée : reconnecte-toi."
            : statut === 403
              ? "Survol n'a pas pu l'enregistrer. Recharge la page et réessaie."
              : statut === 400 || statut === 422
              ? tache
                ? "Revois la date."
                : "Revois le jour et l'heure."
              : "Ça n'a pas marché : réessaie.";
        ajouter.disabled = false;
        return;
      }
      d.close();
      dire(tache ? "Tâche ajoutée." : "Ajouté à l'agenda.", "ok");
    };
    d.setAttribute("aria-label", tache ? "En faire une tâche" : "Mettre à l'agenda");
    feuille(
      d,
      ancre,
      el(
        "form",
        { class: "sheet-group", "hx-boost": "false", onsubmit: envoyer },
        el("p", { class: "sheet-head" }, el("b", {}, tache ? "En faire une tâche" : "Mettre à l'agenda"), el("span", {}, "Le texte est copié : il reste même si le message est effacé.")),
        ligneChamp("Texte", titre),
        ligneChamp(tache ? "Pour le (facultatif)" : "Le", date),
        !tache && ligneChamp("À (facultatif)", heure),
        ligneChamp("Espace", espace),
        visible,
        erreur,
        ajouter,
      ),
    );
    titre.focus({ preventScroll: true });
  }

  const rangee = (texte, faire, danger) =>
    el("button", { class: danger ? "ios-row msg-danger" : "ios-row", type: "button", onclick: faire }, libelle(texte));
  /** Un geste qui ne se défait pas : le premier toucher pose la question, le second agit.
      La question est aussi annoncée aux lecteurs d'écran (un texte qui change ne l'est pas toujours). */
  function rangeeSure(texte, question, faire) {
    const annonce = el("span", { class: "sr-only", role: "status" });
    const r = rangee(
      texte,
      () => {
        if (r.dataset.sur) return faire();
        r.dataset.sur = "1";
        r.querySelector(".ios-n").textContent = question;
        annonce.textContent = question;
      },
      true,
    );
    r.append(annonce);
    return r;
  }
  const lien = (texte, href) => el("a", { class: "ios-row", href }, libelle(texte));
  const groupe = (...rangees) => el("div", { class: "sheet-group" }, ...rangees);

  /** Sur ordinateur, la feuille s'ouvre contre ce qui l'a ouverte (`ancre`), pas au milieu de l'écran. */
  function placer(dialog, ancre) {
    if (!ancre || !SOURIS) return;
    const r = ancre.getBoundingClientRect();
    const zoom = Number(getComputedStyle(document.getElementById("app")).getPropertyValue("--zoom")) || 1;
    const taille = dialog.getBoundingClientRect();
    dialog.style.margin = "0";
    dialog.style.inset = "auto";
    // Les mesures sont celles de l'écran ; la page est zoomée (--zoom) : les positions se donnent dans son repère.
    dialog.style.top = `${Math.max(8, Math.min(r.bottom + 4, innerHeight - taille.height - 8)) / zoom}px`;
    dialog.style.left = `${Math.max(8, Math.min(r.left, innerWidth - taille.width - 8)) / zoom}px`;
  }

  /** Le bouton qui a ouvert la feuille d'un message ; retrouvé par son message (#m<id>) si le fil a été redessiné depuis. */
  let ancreFeuille = null;
  let grandi = null;
  const boutonDe = (a) => (!a?.dataset.outil || a.isConnected ? a : document.querySelector(`#m${a.dataset.message} [data-outil="${a.dataset.outil}"]`));
  function feuille(dialog, ancre, ...groupes) {
    ancreFeuille = ancre;
    dialog.removeAttribute("style");
    const fermer = el("button", { class: "ios-row sheet-cancel", type: "button", onclick: () => dialog.close() }, "Fermer");
    dialog.replaceChildren(...groupes.filter(Boolean), groupe(fermer));
    window.htmx?.process(dialog);
    if (!dialog.open) dialog.showModal();
    placer(dialog, ancre);
    // La feuille grandit (une ligne, une erreur) : elle se repose pour rester à l'écran.
    if (ancre && SOURIS) {
      grandi?.disconnect();
      grandi = new ResizeObserver(() => placer(dialog, boutonDe(ancreFeuille) || ancreFeuille));
      grandi.observe(dialog);
      dialog.addEventListener("close", () => grandi?.disconnect(), { once: true });
    }
  }

  /** `reactions` : seulement les six réactions (le bouton « Réagir »). */
  function actions(m, ancre, reactions) {
    const d = $("[data-actions]");
    d.setAttribute("aria-label", "Actions sur le message");
    const mien = m.author?.id === moi;
    const ouvert = conv.state === "open";
    const puis = (faire) => () => {
      d.close();
      faire();
    };
    const mienne = m.reactions.find((r) => r.users.includes(moi))?.emoji;
    const emojis = racine.dataset.reactions.split(" ").map((emoji) =>
      el(
        "button",
        {
          type: "button",
          "aria-pressed": String(emoji === mienne),
          "aria-label": `Réagir ${emoji}`,
          onclick: puis(() => reagir(m, emoji === mienne ? null : emoji)),
        },
        emoji,
      ),
    );
    const supprimer = async () => {
      const neuf = await tenter(() => api("DELETE", `/messages/${m.id}`));
      if (neuf) recevoir(neuf);
    };
    const copier = () => navigator.clipboard?.writeText(m.text).catch(() => dire("Copie refusée par le navigateur."));
    feuille(
      d,
      ancre,
      ouvert && el("div", { class: "sheet-group msg-emojis", role: "group", "aria-label": "Réagir" }, ...emojis),
      !reactions &&
        groupe(
        ouvert && rangee("Répondre", puis(() => preparer(m, "repondre"))),
        rangee("Copier le texte", puis(copier)),
        espaces().length > 0 && rangee("En faire une tâche", () => versSurvol(m, "tache", ancre)),
        espaces().length > 0 && rangee("Mettre à l'agenda", () => versSurvol(m, "agenda", ancre)),
        mien && ouvert && rangee("Modifier", puis(() => preparer(m, "modifier"))),
        mien && rangeeSure("Supprimer pour tout le monde", "Toucher encore pour supprimer", puis(supprimer)),
        !mien && lien("Signaler ce message", `/signaler/message/${m.id}?conversation=${ouverte}`),
      ),
    );
  }

  function options() {
    const d = $("[data-options]");
    const enGroupe = conv.kind === "groupe";
    const autre = conv.members.find((m) => m.id !== moi);
    const agir = (methode, chemin, corps) => async () => {
      d.close();
      await tenter(() => api(methode, `/conversations/${ouverte}${chemin}`, corps?.()));
      relireConversation();
      relireListe();
    };
    const membre = (m) =>
      el(
        "li",
        { class: "ios-row has-avatar" },
        avatar(m.initials, m.color),
        libelle(m.id === moi ? "Toi" : m.name, m.owner ? "Responsable" : m.pending ? "Invitation envoyée" : ""),
        conv.owner &&
          m.id !== moi &&
          el("button", { class: "btn", type: "button", "aria-label": `Retirer ${m.name}`, onclick: agir("DELETE", `/members/${m.id}`) }, "Retirer"),
      );
    const nom = el("input", { type: "text", maxlength: 60, value: conv.title, required: true });
    const renommer = (e) => {
      e.preventDefault();
      agir("PATCH", "", () => ({ title: nom.value }))();
    };
    const quitter = rangeeSure("Quitter le groupe", "Toucher encore pour quitter", async () => {
      d.close();
      if ((await tenter(() => api("POST", `/conversations/${ouverte}/leave`))) === null) location.assign("/messages");
    });
    const inviterQuelquun = () => {
      d.close();
      choisir(true);
    };
    feuille(
      d,
      null,
      enGroupe && el("ul", { class: "sheet-group", role: "list" }, ...conv.members.map(membre)),
      conv.owner &&
        el(
          "form",
          { class: "sheet-group", "hx-boost": "false", onsubmit: renommer },
          el("label", { class: "ios-row" }, el("span", { class: "ios-n" }, "Nom"), nom),
          el("button", { class: "ios-row ios-centre", type: "submit" }, "Renommer"),
        ),
      groupe(
        conv.owner && rangee("Inviter quelqu'un", inviterQuelquun),
        rangee(conv.muted ? "Réactiver les notifications" : "Couper les notifications", agir("POST", "/mute", () => ({ muted: !conv.muted }))),
        lien("Signaler la conversation", `/signaler/conversation/${ouverte}?conversation=${ouverte}`),
        !enGroupe && autre && conv.state === "open" && lien(`Bloquer ${autre.name}`, `/bloquer/${autre.id}?conversation=${ouverte}`),
        enGroupe && quitter,
      ),
      enGroupe && el("p", { class: "hint" }, "Tes messages restent dans le groupe. Supprime avant ceux que tu ne veux pas laisser."),
    );
  }

  const choix = $("[data-choix]");
  /** Personnes cochées : numéro → nom. */
  let coches = new Map();
  let pourLeGroupe = false;
  /** Une personne se touche et ouvre la conversation ; les cases n'existent que pour un groupe (créé ou invité). */
  let modeGroupe = false;
  const creerGroupe = el("button", { class: "ios-row", type: "button", "data-creer-groupe": "" }, libelle("Créer un groupe"));
  $("[data-gens]").before(creerGroupe);
  ecouter(creerGroupe, "click", () => {
    modeGroupe = true;
    reglerFeuille();
    chercher();
    choix.elements.q.focus();
  });
  /** Titre, aide, ligne « Créer un groupe » et « Continuer » selon le mode. */
  function reglerFeuille() {
    $("[data-choix-titre]").textContent = pourLeGroupe ? "Inviter dans le groupe" : modeGroupe ? "Nouveau groupe" : "Nouvelle conversation";
    $("[data-choix-aide]").hidden = pourLeGroupe;
    $("[data-choix-aide]").textContent = modeGroupe ? "Choisis au moins deux personnes : chacune accepte d'entrer dans le groupe" : "Touche une personne pour lui écrire";
    creerGroupe.hidden = modeGroupe;
    continuerOuDemander();
  }

  function choisir(dansLeGroupe) {
    pourLeGroupe = dansLeGroupe;
    modeGroupe = dansLeGroupe;
    coches = new Map();
    choix.reset();
    $("[data-choix-erreur]").textContent = "";
    $("[data-groupe]").hidden = true;
    reglerFeuille();
    $("[data-choisir]").showModal();
    chercher();
  }

  async function ouvrirAvec(id) {
    try {
      const neuve = await api("POST", "/conversations", { user: id });
      location.assign(`/messages/${neuve.id}`);
    } catch (e) {
      $("[data-choix-erreur]").textContent = e.refus ? e.message : "Pas de réseau : réessaie.";
    }
  }

  function personne(p) {
    if (!modeGroupe) {
      return el("button", { class: "ios-row has-avatar", type: "button", onclick: () => ouvrirAvec(p.id) }, avatar(initiales(p.name), p.color), libelle(p.name));
    }
    const case_ = el("input", { type: "checkbox", checked: coches.has(p.id) });
    case_.addEventListener("change", () => {
      if (case_.checked) coches.set(p.id, p.name);
      else coches.delete(p.id);
      $("[data-groupe]").hidden = pourLeGroupe || coches.size < 2;
      continuerOuDemander();
    });
    return el("label", { class: "ios-row" }, avatar(initiales(p.name), p.color), libelle(p.name), case_);
  }

  let tour = 0;
  async function chercher() {
    const celui = ++tour;
    const gens = await tenter(() => api("GET", `/people?q=${encodeURIComponent(choix.elements.q.value)}`));
    if (!gens || celui !== tour) return;
    // Les personnes cochées restent en tête, même hors de la recherche.
    const lignes = [...Array.from(coches, ([id, name]) => ({ id, name })), ...gens.filter((p) => !coches.has(p.id))];
    $("[data-gens]").replaceChildren(...(lignes.length ? lignes.map(personne) : [el("p", { class: "sheet-head" }, personneAucune(Boolean(demandes) && !pourLeGroupe))]));
    proposerDemande();
  }

  /** Un @nom tapé en entier, sans rien dire de son existence : la même ligne
      pour tous. Comptes personnels seulement (`demandes` non nul). */
  const ARROBE = /^@[a-z0-9._-]{3,24}$/i;
  function proposerDemande() {
    const q = choix.elements.q.value.trim();
    const montre = Boolean(demandes) && !pourLeGroupe && ARROBE.test(q);
    $("[data-demander]").hidden = !montre;
    continuerOuDemander();
    if (montre) $("[data-demander-envoi] .ios-n").textContent = `Envoyer une demande à ${q}`;
  }
  /** Quand la demande est la seule suite : ni liste vide, ni « Continuer » qui refuserait. */
  function continuerOuDemander() {
    const seule = demandeSeule(coches.size, !$("[data-demander]").hidden);
    $("[data-gens]").hidden = seule && !$("[data-gens] :is(input, button)");
    choix.querySelector("[type=submit]").hidden = seule || !modeGroupe;
  }
  ecouter($("[data-demander-envoi]"), "click", async () => {
    try {
      const lu = await api("POST", "/requests", { username: choix.elements.q.value.trim() });
      if (lu.conversation) {
        location.assign(`/messages/${lu.conversation}`);
        return;
      }
      $("[data-choisir]").close();
      relireListe();
      dire(demandes.note, "ok");
    } catch (e) {
      $("[data-choix-erreur]").textContent = e.refus ? e.message : "Pas de réseau : réessaie.";
    }
  });

  async function valider() {
    const users = [...coches.keys()];
    const erreur = $("[data-choix-erreur]");
    // Un contact affiché pour ce nom : Entrée n'envoie pas de demande (la demande se touche).
    if (demandeSeule(users.length, !$("[data-demander]").hidden) && !$("[data-gens] :is(input, button)")) return $("[data-demander-envoi]").click();
    // Une personne se touche : Entrée n'ouvre rien tout seul (ce pourrait être la mauvaise).
    if (!modeGroupe) return;
    if (!users.length) {
      erreur.textContent = "Choisis au moins une personne.";
      return;
    }
    try {
      if (pourLeGroupe) {
        await api("POST", `/conversations/${ouverte}/members`, { users });
        $("[data-choisir]").close();
        relireConversation();
        return;
      }
      const neuve =
        users.length === 1
          ? await api("POST", "/conversations", { user: users[0] })
          : await api("POST", "/groups", { title: choix.elements.titre.value, users });
      location.assign(`/messages/${neuve.id}`);
    } catch (e) {
      erreur.textContent = e.refus ? e.message : "Pas de réseau : réessaie.";
    }
  }

  // ------------------------------------------------------------ Canal en direct

  /** Qui écrit : numéro → nom et minuteur (5 s sans nouvelle : fini). */
  const ecrivent = new Map();
  function rendreEcrit() {
    const noms = Array.from(ecrivent.values(), (e) => e.nom);
    $("[data-ecrit]").textContent = noms.length > 1 ? "Plusieurs personnes écrivent…" : noms.length ? `${noms[0]} écrit…` : "";
  }
  function finEcrit(id) {
    clearTimeout(ecrivent.get(id)?.minuteur);
    if (ecrivent.delete(id)) rendreEcrit();
  }

  let ws;
  let essai = 0;
  let dejaPret = false;
  const rendueLe = Date.now();
  let reprise;
  function connecter() {
    clearTimeout(reprise);
    if (fin.signal.aborted || ws?.readyState <= 1) return;
    ws = new WebSocket(`${location.origin.replace(/^http/, "ws")}/messages/api/live`);
    ws.onmessage = ({ data }) => direct(JSON.parse(data));
    ws.onclose = () => {
      if (fin.signal.aborted) return;
      // De 1 à 30 secondes, étalées : pas tout le monde à la fois après une
      // mise à jour du serveur.
      reprise = setTimeout(connecter, Math.min(30000, 1000 * 2 ** essai++) * (0.5 + Math.random() / 2));
    };
  }

  function direct(e) {
    const ici = Boolean(conv) && (e.conversation ?? e.message?.conversation) === ouverte;
    if (e.type === "ready") {
      essai = 0;
      // Le canal revient après une coupure : un message a pu être rediffusé sans que l'écran le sache (accès donné ou retiré),
      // toutes les cartes connues sont redemandées. Pas à la première connexion si elle est rapide : le fil vient d'être lu.
      if (dejaPret || Date.now() - rendueLe > 5000) for (const h of cartes.keys()) aRefaire.add(h);
      dejaPret = true;
      if (conv) $("[data-reseau]").hidden = true;
      relireListe();
      relireConversation();
      relancer();
    } else if (e.type === "message") {
      if (ici) recevoir(e.message);
      relireListe();
    } else if (e.type === "read") {
      const membre = ici && conv.members.find((m) => m.id === e.user);
      if (membre) {
        membre.read = Math.max(membre.read, e.up_to);
        rendreLu();
      }
      if (e.user === moi) relireListe();
    } else if (e.type === "typing" && ici) {
      clearTimeout(ecrivent.get(e.user)?.minuteur);
      ecrivent.set(e.user, { nom: e.name, minuteur: setTimeout(() => finEcrit(e.user), 5000) });
      rendreEcrit();
    } else if (e.type === "request") {
      relireListe();
    } else if (e.type === "conversation") {
      if (ici) relireConversation();
      relireListe();
    } else if (e.type === "gone") {
      location.reload();
    }
  }

  // ------------------------------------------------------------ Branchements

  function arreter() {
    fin.abort();
    clearTimeout(reprise);
    clearTimeout(nouvelEssai);
    clearTimeout(listeAttend);
    for (const e of ecrivent.values()) clearTimeout(e.minuteur);
    ws?.close();
    delete window.survolMessages;
  }
  window.survolMessages = arreter;
  // Page remplacée par htmx : plus rien à tenir à jour.
  ecouter(document, "htmx:afterSettle", () => {
    if (!racine.isConnected) arreter();
  });

  ecouter(window, "online", () => {
    essai = 0;
    connecter();
    relancer();
  });
  ecouter(window, "offline", () => {
    if (conv) $("[data-reseau]").hidden = false;
  });
  // Retour sur l'app : iOS a pu couper le canal sans le dire.
  ecouter(document, "visibilitychange", () => {
    if (document.visibilityState !== "visible") return;
    connecter();
    relireListe();
    relireConversation();
  });

  for (const b of tous("[data-nouveau]")) ecouter(b, "click", () => choisir(false));
  ecouter(choix, "submit", (e) => {
    e.preventDefault();
    valider();
  });
  let frappe;
  ecouter(choix.elements.q, "input", () => {
    clearTimeout(frappe);
    frappe = setTimeout(chercher, 250);
  });

  function brancherFil() {
    try {
      champ.value = sessionStorage.getItem(BROUILLON) || "";
    } catch {
      // Stockage refusé : pas de brouillon rendu.
    }
    grandir();
    verifierChamp();
    if (!saisie.hidden) {
      const plus = el("button", { class: "msg-joindre", type: "button", "aria-haspopup": "dialog", "aria-label": "Joindre une note, une tâche ou un fichier", onclick: (e) => joindre(e.currentTarget) }, "+");
      saisie.prepend(plus);
      brancherArobase();
    }
    for (const b of tous("[data-infos]")) ecouter(b, "click", options);
    ecouter($("[data-anciens]"), "click", plusAnciens);
    // Le fil a été redessiné pendant que la feuille était ouverte : à sa fermeture, le focus retrouve le bouton d'origine.
    ecouter($("[data-actions]"), "close", () => {
      if (document.activeElement === document.body) boutonDe(ancreFeuille)?.focus({ preventScroll: true });
    });
    ecouter($("[data-bas]"), "click", descendre);
    ecouter($("[data-cite-fermer]"), "click", () => preparer(null));
    // Le fil rétrécit quand la citation s'ouvre ou que le champ grandit : qui lisait le bas y reste.
    let basAvant = true;
    ecouter(defile, "scroll", () => {
      basAvant = enBas();
      if (!basAvant) return;
      $("[data-bas]").hidden = true;
      marquerLu();
    });
    const taille = new ResizeObserver(() => basAvant && suivre());
    taille.observe(defile);
    fin.signal.addEventListener("abort", () => taille.disconnect(), { once: true });
    ecouter(saisie, "submit", (e) => {
      e.preventDefault();
      envoyer();
    });
    // Le champ garde le focus : le clavier du téléphone reste ouvert.
    ecouter($(".msg-envoi"), "pointerdown", (e) => e.preventDefault());
    // Entrée envoie au clavier d'ordinateur ; au doigt, elle va à la ligne.
    ecouter(champ, "keydown", (e) => {
      if (e.key !== "Enter" || e.shiftKey || e.isComposing || matchMedia("(pointer: coarse)").matches) return;
      e.preventDefault();
      envoyer();
    });
    let dernierEcrit = 0;
    ecouter(champ, "input", () => {
      grandir();
      memoriser();
      verifierChamp();
      if (modifie || !champ.value.trim() || Date.now() - dernierEcrit < 3000 || ws?.readyState !== 1) return;
      dernierEcrit = Date.now();
      ws.send(JSON.stringify({ type: "typing", conversation: ouverte }));
    });
    // Clavier d'iOS : la page ne rétrécit pas, seule la zone visible change.
    // Le fil prend cette zone (--vue-h, --vue-y) : la saisie reste au-dessus.
    const zone = window.visualViewport;
    const caler = () => {
      const suivait = enBas();
      document.getElementById("main").style.setProperty("--vue-h", `${zone.height}px`);
      document.getElementById("main").style.setProperty("--vue-y", `${zone.offsetTop}px`);
      if (suivait) suivre();
    };
    if (zone) {
      ecouter(zone, "resize", caler);
      ecouter(zone, "scroll", caler);
      caler();
    }
    chercherTrait();
    rendreTete();
    rendreMessages();
    relireAcces();
    const trait = document.getElementById("nouveaux");
    if (trait) {
      // Le trait en tête de ce qui est chargé : tout en haut, pour que « Messages plus anciens » se voie.
      defile.scrollTop = conv.more && conv.messages[0].id === traitAvant ? 0 : Math.max(0, trait.offsetTop - 12);
      $("[data-bas]").hidden = enBas();
      basAvant = enBas();
    } else {
      descendre();
    }
    marquerLu();
    // Avec une souris, on écrit tout de suite ; au doigt, le clavier ne s'ouvre pas tout seul.
    if (!saisie.hidden && matchMedia("(pointer: fine)").matches) champ.focus({ preventScroll: true });
  }

  rendreListe();
  if (conv) brancherFil();
  connecter();
})();
