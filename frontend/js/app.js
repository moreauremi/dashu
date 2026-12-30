import { tirerDeclenche, tirerPas } from "./tirer.js";
import { urlPrechargeable } from "./precharge.js";
import { aRelier, marque } from "./notifications.js";
import { jouer } from "./effets.js";
import { basculer, etirer, initIle } from "./ile.js";
import { initVerre, PHONE, retourGlisse, sansEspace } from "./verre.js";

// Comportements communs à toutes les pages de dashu.
//
// Ce fichier est chargé une seule fois. htmx (hx-boost) remplace ensuite le
// contenu de <body> à chaque navigation : tout passe donc par des écouteurs
// posés sur `document`, qui survivent à ces remplacements, et par `onPage()`,
// rejouée à chaque nouvelle page.
//
// Aucune requête n'est écrite ici : les échanges avec le serveur sont décrits
// par les attributs hx-* des gabarits.

(() => {
  "use strict";

  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];

  // Deux changements de page rapprochés : le second coupe l'animation du premier.
  // C'est voulu, et htmx ne rattrape pas ce refus. Une vraie erreur de la page
  // passe toujours, par `updateCallbackDone`.
  const transition = document.startViewTransition;
  if (transition)
    document.startViewTransition = (...args) => {
      const t = transition.apply(document, args);
      t.ready.catch(() => {});
      return t;
    };

  // --------------------------------------- Page revue par « précédent »

  // Safari garde la page quittée telle quelle et la remontre sans rien
  // demander, même après une déconnexion. Elle part donc cachée (.gelee,
  // app.css) et ne se montre au retour que si le serveur reconnaît encore sa
  // session, d'après le jeton CSRF de la page (GET /session). Sinon, ou sans
  // réseau, on la recharge : la connexion, le compte du moment, ou « Pas de
  // connexion ».
  const racine = document.documentElement.classList;
  const PARTAGE = "survol.partage";
  // La connexion, avec ce qui reste à faire sur un ordinateur partagé, et sans page d'arrivée.
  const SORTI = "/login?compte=sorti";
  const jetonDePage = () => !$(".demo-banner") && $('form[action="/logout"] [name="_csrf"]')?.value;
  let verification = 0;

  // « Ordinateur partagé » (src/auth/partage.rs) : le serveur ferme la session
  // 2 h après le dernier geste. La page dit les gestes (`POST /session`, une
  // fois par minute au plus) et s'en va quand la session est finie.
  const partagee = () => !!$("#app[data-partage]") && !!jetonDePage();
  let dernierGeste = Date.now();
  let gesteEnvoye = 0;
  const tropTard = () => partagee() && Date.now() - dernierGeste > 2 * 3600_000;

  async function direLeGeste(event) {
    if (!event.isTrusted || !partagee()) return;
    // L'ordinateur sort de veille : le serveur dit d'abord si la session vaut encore.
    if (tropTard()) return veiller();
    dernierGeste = Date.now();
    if (dernierGeste - gesteEnvoye < 60_000) return;
    gesteEnvoye = dernierGeste;
    try {
      const reponse = await fetch("/session", {
        method: "POST",
        headers: { "HX-Request": "true", "X-CSRF-Token": jetonDePage() },
        // Le geste peut être le clic qui quitte la page.
        keepalive: true,
      });
      if (!reponse.ok) veiller();
    } catch {
      // Sans réseau : un nouvel essai dans 5 secondes, au prochain geste.
      gesteEnvoye -= 55_000;
    }
  }
  for (const geste of ["pointerdown", "keydown", "wheel"])
    addEventListener(geste, direLeGeste, { capture: true, passive: true });

  // Le formulaire de connexion vaut une heure (`ANONYMOUS_HOURS`).
  const arrivee = Date.now();

  function veiller() {
    if (location.pathname === "/login" && Date.now() - arrivee > 3600_000) location.replace("/login");
    if (!partagee()) return;
    if (tropTard()) racine.add("gelee");
    verifierSession(true);
  }
  setInterval(veiller, 60_000);
  document.addEventListener("visibilitychange", () => document.hidden || veiller());
  // Le titre d'une tâche ouverte s'affiche en entier, sur plusieurs lignes ; Entrée enregistre, comme dans un champ d'une ligne.
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" || event.isComposing || !event.target.matches?.(".task-titre")) return;
    event.preventDefault();
    event.target.form.requestSubmit();
  });
  // Une page restée ouverte revient à l'écran un autre jour : c'est une visite (`appareils::retour`). Le jour
  // est UTC, comme en base ; un envoi raté se retente au retour suivant.
  const jourUtc = () => Math.floor(Date.now() / 86400_000);
  let jourVu = jourUtc();
  document.addEventListener("visibilitychange", async () => {
    const jour = jourUtc();
    if (document.hidden || jour === jourVu || !$("#app")) return;
    const reponse = await fetch("/retour", { method: "POST", headers: { "X-CSRF-Token": pushJeton() } }).catch(() => null);
    if (reponse?.ok) jourVu = jour;
  });
  // Un autre onglet vient de quitter ce compte (`tenirLeStockage`).
  addEventListener("storage", (event) => (event.key === null || event.key === PARTAGE) && veiller());

  /** `veille` : la page est à l'écran, une coupure du réseau ne la retire pas. */
  async function verifierSession(veille = false) {
    const numero = ++verification;
    let statut = 0;
    try {
      const reponse = await fetch("/session", {
        headers: { "HX-Request": "true", "X-CSRF-Token": jetonDePage() },
        cache: "no-store",
        signal: AbortSignal.timeout(5000),
      });
      statut = reponse.status;
    } catch {}
    // Une page quittée puis revue entre-temps a sa propre vérification.
    if (numero !== verification) return;
    if (veille && statut !== 204 && statut !== 401 && !racine.contains("gelee")) return;
    racine.toggle("gelee", statut !== 204);
    if (statut === 204) {
      // Un autre onglet a servi pendant ce temps.
      if (tropTard()) dernierGeste = Date.now();
    } else if (partagee()) {
      location.replace(SORTI);
    } else {
      location.reload();
    }
  }

  addEventListener("pagehide", () => {
    if (jetonDePage()) racine.add("gelee");
    // Une page de connexion ou d'inscription se quitte vide.
    $$('.auth-card :is([type="email"], [type="password"])').forEach((champ) => (champ.value = ""));
  });
  // Vers Google ou Microsoft, le mot de passe ne sert pas : il ne part pas avec le formulaire.
  document.addEventListener("click", (event) => {
    const bouton = event.target.closest(".auth-card button[formaction]");
    if (bouton) [...bouton.form.elements].forEach((champ) => champ.type === "password" && (champ.value = ""));
  });
  addEventListener("pageshow", (event) => {
    if (!event.persisted || !jetonDePage()) return;
    racine.add("gelee");
    verifierSession();
  });
  // Page relue du cache HTTP : après une déconnexion, `Vary: Cookie` l'écarte
  // déjà (src/web/headers.rs) ; reste la session expirée ou coupée d'ailleurs.
  if (performance.getEntriesByType("navigation")[0]?.type === "back_forward" && jetonDePage())
    verifierSession();

  // ---------------------------------------------------------------- Heure

  const parisTime = new Intl.DateTimeFormat("fr-FR", {
    timeZone: "Europe/Paris",
    hour: "2-digit",
    minute: "2-digit",
    hourCycle: "h23",
  });

  /** Minutes écoulées depuis minuit, à Paris. */
  function parisMinutes() {
    const parts = parisTime.formatToParts(new Date());
    const get = (type) => Number(parts.find((p) => p.type === type).value);
    return get("hour") * 60 + get("minute");
  }

  /** Déplace la ligne « maintenant » de l'agenda (une rangée = 5 minutes). */
  function updateNowLine() {
    const line = $("[data-nowline]");
    const cal = $(".cal");
    if (!line || !cal) return;
    const first = Number(cal.dataset.firstHour) * 60;
    const last = first + Number(cal.dataset.hours) * 60;
    const now = parisMinutes();
    line.hidden = now < first || now >= last;
    if (!line.hidden) line.className = `nowline gs${Math.round((now - first) / 5)}`;
    const heure = $(".nowline-h", line);
    if (heure) heure.textContent = parisTime.format(new Date());
  }

  setInterval(() => {
    updateNowLine();
    avancerRail();
  }, 20_000);

  // ------------------------------------------------- À chaque nouvelle page

  // Clair ou sombre et le thème sont portés par #app (remplacé à chaque navigation) ; on les recopie sur <html>,
  // que htmx ne touche pas. Sans #app (connexion), c'est Atelier.
  function suivreTheme() {
    const app = $("#app");
    const { dataset } = document.documentElement;
    if (app) {
      if (app.dataset.theme) dataset.theme = app.dataset.theme;
      else delete dataset.theme;
    }
    if (app?.dataset.couleurs) dataset.palette = app.dataset.couleurs;
    else delete dataset.palette;
    syncThemeColor();
  }

  /** « Accès donné dans N messages · Tout retirer » (templates/messages/_ouvert.html) : montré seulement si le serveur
      compte au moins un message ; 404 pour qui n'y a pas droit, et rien ne s'affiche. */
  async function accesDonnes() {
    const f = $("[data-acces-donnes]");
    if (!f) return;
    try {
      const r = await fetch(f.dataset.accesDonnes, { headers: { Accept: "application/json" } });
      const n = r.ok ? (await r.json()).count : 0;
      if (!Number.isInteger(n) || n < 1 || !f.isConnected) return;
      f.querySelector("[data-texte]").textContent = `Accès donné dans ${n} message${n > 1 ? "s" : ""}`;
      f.hidden = false;
    } catch {
      // Pas de réponse : la ligne reste cachée jusqu'à la prochaine ouverture de la page.
    }
  }

  function onPage() {
    const app = $("#app");
    if ((app || location.pathname === "/login") && tenirLeStockage(app) && location.href.endsWith("/login"))
      location.replace(SORTI);
    if (location.pathname === "/login") oublierLeCompte();

    suivreTheme();
    initVerre();
    initRail();
    accesDonnes();

    // Feuille « … » d'une note : « Partager » n'existe que si le navigateur
    // a la feuille de partage du système (iPhone).
    $$("[data-share]").forEach((button) => (button.hidden = !navigator.share));

    rappelPage();

    // Message flash : visible 4 secondes, 8 s'il porte un lien ou un bouton (le temps de
    // le suivre) ou dit une erreur (le temps de la lire).
    $$("[data-toast]").forEach((toast) => {
      const delay = toast.matches(".toast-error, :has(a, button)") ? 8000 : 4000;
      setTimeout(() => toast.classList.add("is-leaving"), delay);
      setTimeout(() => toast.remove(), delay + 300);
    });

    // Agenda sur téléphone : la semaine défile horizontalement, on amène la colonne d'aujourd'hui à l'écran.
    // Sur ordinateur, même dans une fenêtre étroite, elle s'ouvre sur le lundi.
    const today = $(".cal-dayhead.is-today");
    const scroller = $(".cal-scroll");
    if (today && scroller && matchMedia("(max-width: 860px)").matches) scroller.scrollLeft = today.offsetLeft - $(".cal-corner").offsetWidth;

    // Mois sur téléphone : « Aujourd'hui » revient dès que le défilement a quitté ce jour (le serveur a déjà
    // réglé les autres vues, page.html).
    const ceJour = $(".md.is-today");
    const retourJour = $("[data-retour-jour]");
    if (ceJour && retourJour) new IntersectionObserver(([e]) => (retourJour.hidden = e.isIntersecting)).observe(ceJour);

    // Île des espaces : quand elle défile (beaucoup d'espaces), l'espace actif
    // reste visible. scrollLeft et non scrollIntoView : la page ne bouge pas.
    const island = $("[data-island]");
    const current = island && $(".isl-btn[aria-current]", island);
    if (current) island.scrollLeft = current.offsetLeft - (island.clientWidth - current.offsetWidth) / 2;

    // Onglets de la Mémoire sur téléphone : l'onglet ouvert est amené à l'écran.
    $$(".mem-tabs").forEach((tabs) => {
      const tab = $("[aria-current]", tabs)?.getBoundingClientRect();
      const box = tabs.getBoundingClientRect();
      if (tab?.right > box.right) tabs.scrollLeft += tab.right - box.right + 16;
    });

    // Réglages › Notifications : l'état de cet appareil.
    const push = $("[data-push]");
    if (push) pushState(push);
    else pushRelier();

    bindWheel();
    $$("[data-tab-picker]").forEach(tabPicker);
    updateNowLine();
    pdfViewer();
    apercuImage();
    memoireGraph();
    setupPage();
    tourPage();
  }

  // Premier lancement (/setup, src/setup.rs). L'adresse proposée est celle
  // que le navigateur utilise vraiment (le serveur ne voit que l'en-tête
  // Host, pas toujours le bon protocole), et l'adresse de retour de Google la
  // suit. À la fin, dashu se relance : on attend qu'il réponde de nouveau
  // pour ouvrir l'accueil.
  function setupPage() {
    const origin = $("[data-setup-origin]");
    const callback = $("[data-setup-callback]");
    if (origin) {
      if (!origin.dataset.touched) origin.value = location.origin;
      const sync = () => {
        if (callback) callback.textContent = origin.value.replace(/\/+$/, "") + "/auth/google/callback";
      };
      origin.addEventListener("input", () => {
        origin.dataset.touched = "1";
        sync();
      });
      sync();
    }
    const reload = $("[data-setup-reload]");
    if (reload) {
      let tries = 0;
      const wait = () => {
        tries += 1;
        fetch("/health", { cache: "no-store" })
          .then((r) => (r.ok ? location.assign("/") : Promise.reject()))
          .catch(() => tries < 60 && setTimeout(wait, 1000));
      };
      setTimeout(wait, 2500);
    }
  }

  /** Une image que le navigateur ne sait pas lire : la phrase à côté, pas son icône cassée. */
  function apercuImage() {
    const img = $(".file-preview.is-image > img");
    if (!img) return;
    const rater = () => {
      img.hidden = true;
      img.nextElementSibling.hidden = false;
    };
    if (img.complete && !img.naturalWidth) rater();
    else img.addEventListener("error", rater);
  }

  // Lecteur de PDF (static/js/pdf.js, source dans frontend/pdf.js) : chargé
  // à la première page de PDF ouverte, puis gardé pour les suivantes. À
  // chaque page, il se branche sur le nouveau lecteur, ou se ferme et rend
  // sa mémoire s'il n'y en a pas.
  let pdfModule = null;
  function pdfViewer() {
    const el = $("[data-pdf]");
    if (!pdfModule) {
      if (!el) return;
      pdfModule = import(el.dataset.script);
    }
    pdfModule.then(
      (module) => module.mount($("[data-pdf]")),
      () => {
        pdfModule = null;
        const status = $("[data-pdf] .pdf-status");
        if (status) status.textContent = "Le lecteur de PDF ne s'est pas chargé : recharge la page, ou télécharge le fichier.";
      },
    );
  }

  // Graphe de la mémoire de Claude (static/js/memoire.js, écrit à la main) :
  // chargé de la même façon que le lecteur de PDF, à la première page de
  // graphe, puis gardé. À chaque page, il se branche sur le nouveau canvas, ou
  // arrête son animation et rend sa mémoire s'il n'y en a pas.
  let memoireModule = null;
  function memoireGraph() {
    const el = $("[data-memoire-graph]");
    if (!memoireModule) {
      if (!el) return;
      memoireModule = import(el.dataset.script);
    }
    memoireModule.then(
      (module) => module.mount($("[data-memoire-graph]")),
      () => {
        memoireModule = null;
        const status = $("[data-memoire-graph] .mem-graph-status");
        if (status) status.textContent = "Le graphe ne s'est pas chargé : recharge la page, ou ouvre la liste des notes.";
      },
    );
  }

  // Réglages : quatre raccourcis au plus. Une fois le maximum atteint, les
  // cases restantes se grisent (le serveur vérifie aussi). Les cases cochées passent dans « Dans la barre » (quatre au plus, une au
  // moins), leur ordre se change au glisser ou aux flèches de la poignée, l'aperçu et le champ `order` suivent.
  function tabPicker(form) {
    if (form.dataset.ready) return;
    form.dataset.ready = "1";
    const max = Number(form.dataset.max) || 4;
    const [inside, outside] = [$("[data-tab-in]", form), $("[data-tab-out]", form)];
    const rows = (box) => $$(".tab-row", box);
    const say = (text) => {
      $("[data-tab-say]", form).textContent = text;
    };
    function sync() {
      const bar = rows(inside);
      $("[data-tab-order]", form).value = bar.map((row) => row.dataset.key).join(",");
      $("[data-tab-count]", form).textContent = bar.length;
      $$('input[type="checkbox"]', form).forEach((box) => (box.disabled = !box.checked && bar.length >= max));
      $("[data-tab-limit]", form).hidden = bar.length < max;
      const preview = $("[data-tab-prev]", form);
      $$("span:not(.is-plus)", preview).forEach((span) => span.remove());
      for (const row of bar) {
        const item = document.createElement("span");
        item.append(row.querySelector("svg").cloneNode(true));
        const label = document.createElement("b");
        label.textContent = row.querySelector(".tab-choice span").textContent;
        item.append(label);
        preview.insertBefore(item, $(".is-plus", preview));
      }
    }
    // Une rangée de plus d'un cran : vers le haut (-1) ou le bas (+1) de « Dans la barre ».
    function move(row, step) {
      if (!inside.contains(row)) return false; // une rangée hors de la barre ne se range pas
      const bar = rows(inside);
      const to = bar.indexOf(row) + step;
      if (to < 0 || to >= bar.length) return false;
      // C'est la voisine qui bouge : la rangée tenue, retirée du DOM, perdrait la capture du pointeur et le focus.
      inside.insertBefore(bar[to], step < 0 ? row.nextSibling : row);
      return true;
    }
    form.addEventListener("change", (event) => {
      const box = event.target;
      if (!(box instanceof HTMLInputElement) || box.type !== "checkbox") return;
      const row = box.closest(".tab-row");
      if (box.checked) inside.append(row);
      else {
        const next = rows(outside).find((other) => Number(other.dataset.all) > Number(row.dataset.all));
        outside.insertBefore(row, next ?? null);
      }
      sync();
      box.focus({ preventScroll: true }); // changer de liste a fait perdre le focus
    });
    form.addEventListener("keydown", (event) => {
      const grip = event.target instanceof Element && event.target.closest(".tab-grip");
      if (!grip || (event.key !== "ArrowUp" && event.key !== "ArrowDown")) return;
      event.preventDefault();
      const row = grip.closest(".tab-row");
      if (!move(row, event.key === "ArrowUp" ? -1 : 1)) return;
      sync();
      say(`${row.querySelector(".tab-choice span").textContent}, position ${rows(inside).indexOf(row) + 1} sur ${rows(inside).length}`);
    });
    form.addEventListener("pointerdown", (event) => {
      const grip = event.target instanceof Element && event.target.closest(".tab-grip");
      if (!grip || (event.pointerType === "mouse" && event.button !== 0)) return;
      event.preventDefault();
      const row = grip.closest(".tab-row");
      if (!inside.contains(row)) return;
      grip.setPointerCapture(event.pointerId);
      row.classList.add("is-drag");
      const over = (moveEvent) => {
        const bar = rows(inside);
        const i = bar.indexOf(row);
        const above = bar[i - 1]?.getBoundingClientRect();
        const below = bar[i + 1]?.getBoundingClientRect();
        if (above && moveEvent.clientY < above.top + above.height / 2) move(row, -1);
        else if (below && moveEvent.clientY > below.top + below.height / 2) move(row, 1);
      };
      const end = () => {
        grip.removeEventListener("pointermove", over);
        grip.removeEventListener("pointerup", end);
        grip.removeEventListener("pointercancel", end);
        row.classList.remove("is-drag");
        sync();
      };
      grip.addEventListener("pointermove", over);
      grip.addEventListener("pointerup", end);
      grip.addEventListener("pointercancel", end);
    });
    sync();
  }

  // Écran de lancement : une fois effacé (fin de son animation en CSS), on le
  // retire de la page. Les animations du logo, à l'intérieur, sont ignorées.
  document.addEventListener("animationend", (event) => {
    if (event.target instanceof Element && event.target.matches("[data-splash]")) {
      event.target.remove();
    }
  });

  document.addEventListener("DOMContentLoaded", onPage);
  // Dès que la page est remplacée, sans attendre la suite : aucune image dans les couleurs d'avant.
  document.addEventListener("htmx:afterSwap", (event) => {
    if (event.detail.target === document.body) suivreTheme();
  });
  document.addEventListener("htmx:afterSettle", (event) => {
    if (event.detail.target !== document.body) return;
    onPage();
    // Navigation au clavier : après un changement de page, le focus repart du
    // contenu (sauf si la page l'a déjà placé, comme l'éditeur).
    if (document.activeElement === document.body) $("#main")?.focus({ preventScroll: true });
  });

  // Bouton « Précédent » du navigateur : htmx redemande la page au serveur
  // et la remet en place, il faut la préparer comme une autre.
  document.addEventListener("htmx:historyRestore", onPage);

  // ------------------------------------------- App sur l'écran d'accueil

  // Barre d'état de l'app : couleur de la barre du haut (--surface ; --bg au
  // téléphone, sous un en-tête de verre), en clair ou en sombre si les réglages
  // l'imposent, sinon selon le système (les deux balises theme-color de
  // base.html). La couleur vient du thème : « light-dark(#clair, #sombre) ».
  function syncThemeColor() {
    const jeton = $(".mnav") && matchMedia(PHONE).matches ? "--bg" : "--surface";
    const [light, dark] = getComputedStyle(document.documentElement).getPropertyValue(jeton).match(/#[0-9a-f]{6}/g) || [];
    if (!dark) return;
    const couleurs = { light, dark };
    const forced = couleurs[document.documentElement.dataset.theme];
    $$('meta[name="theme-color"]').forEach((meta) => {
      meta.content = forced || couleurs[meta.media.includes("dark") ? "dark" : "light"];
    });
  }

  // Ouverte depuis l'écran d'accueil, dashu ne zoome plus, comme une app
  // (dans le navigateur, le zoom reste permis). Le CSS coupe le double tap ;
  // ici on interdit le zoom dans le viewport, et comme iOS ignore cette
  // consigne depuis iOS 10, on bloque aussi le pincement lui-même.
  const standalone =
    matchMedia("(display-mode: standalone), (display-mode: fullscreen)").matches ||
    navigator.standalone === true;

  if (standalone) {
    // Android a son propre « tirer pour rafraîchir » : le nôtre suffit (app.css). Sur iOS, il faut garder l'élastique.
    if (/Android/.test(navigator.userAgent)) document.documentElement.classList.add("app-android");
    const viewport = $('meta[name="viewport"]');
    if (viewport) viewport.content += ", maximum-scale=1, user-scalable=no";

    // Événements propres à Safari iOS : gesture* = pincement en cours.
    if ("ongesturestart" in window) {
      const block = (event) => event.preventDefault();
      document.addEventListener("gesturestart", block, { passive: false });
      document.addEventListener("gesturechange", block, { passive: false });
      document.addEventListener(
        "touchmove",
        (event) => {
          if (event.touches.length > 1) event.preventDefault();
        },
        { passive: false },
      );
    }
  }

  // Le service worker (/sw.js) : sans réseau, l'app ouverte depuis l'écran
  // d'accueil montre « Pas de connexion » au lieu de l'erreur du navigateur.
  // Enregistré pour tous les comptes ; pas dans la démo statique, qui n'a pas de /sw.js.
  if ("serviceWorker" in navigator && !$(".demo-banner")) {
    navigator.serviceWorker.register("/sw.js", { scope: "/" }).catch(() => {});
  }

  // ------------------------------------- Chargement et rafraîchissement

  // Les éléments ci-dessous sont posés sur <html>, hors de <body> : htmx
  // remplace le contenu de <body> à chaque navigation.

  // Barre fine en haut de l'écran pendant un changement de page qui tarde
  // (réseau lent) : sans elle, un lien touché ne montre rien. Rien avant
  // 150 ms, pour ne pas clignoter sur une page rapide.
  const loadBar = document.createElement("div");
  loadBar.className = "nav-progress";
  loadBar.setAttribute("aria-hidden", "true");
  document.documentElement.append(loadBar);
  let loadTimer = 0;

  document.addEventListener("htmx:beforeRequest", (event) => {
    if (!event.detail.requestConfig?.boosted) return;
    clearTimeout(loadTimer);
    loadTimer = setTimeout(() => {
      loadBar.dataset.accent = $("#app")?.dataset.accent ?? "";
      loadBar.dataset.state = "loading";
    }, 150);
  });
  for (const type of ["htmx:afterRequest", "htmx:sendError", "htmx:timeout"]) {
    document.addEventListener(type, (event) => {
      if (!event.detail.requestConfig?.boosted) return;
      clearTimeout(loadTimer);
      if (loadBar.dataset.state === "loading") loadBar.dataset.state = "done";
    });
  }
  loadBar.addEventListener("transitionend", () => {
    if (loadBar.dataset.state === "done") loadBar.dataset.state = "";
  });

  // Préchargement au toucher : un lien interne (navigation hx-boost) est demandé dès que le
  // doigt se pose, pas au relâché (~100 ms de gagnées). La requête que htmx envoie ensuite est
  // remplacée par la réponse déjà reçue (htmx:beforeSend), sans autre changement : mêmes
  // en-têtes, même swap, même historique. Une seule demande à la fois ; rien en mode économie de
  // données ; jamais un lien qui agit (precharge.js). Le texte reste 3 s en mémoire, jamais stocké.
  const PRECHARGE_VIE = 3000;
  let precharge = null; // { url, ctrl, enVol, promesse, t }
  // La démo statique (demo.js) traduit chaque adresse vers un fichier exporté : rien à précharger.
  const DEMO = !!$('script[src*="/js/demo."]');

  /** Adresse sans ancre, paramètres triés : la même pour htmx et pour nous. */
  function canonique(url) {
    url.hash = "";
    url.searchParams.sort();
    return url.href;
  }

  /** Le lien est-il une navigation boostée ordinaire ? (pas de verbe hx-*, pas de téléchargement) */
  function lienBoost(a) {
    return (
      a.closest("[hx-boost]")?.getAttribute("hx-boost") === "true" &&
      !a.hasAttribute("download") &&
      (!a.target || a.target === "_self") &&
      !a.matches("[hx-get],[hx-post],[hx-put],[hx-patch],[hx-delete]")
    );
  }

  document.addEventListener(
    "pointerdown",
    (event) => {
      if (event.button !== 0 || !event.isPrimary || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
      if (navigator.connection?.saveData || document.visibilityState !== "visible" || DEMO) return;
      const a = event.target instanceof Element ? event.target.closest("a[href]") : null;
      if (!a || !lienBoost(a) || precharge?.enVol) return;
      // Une note neuve peut s'effacer en se fermant : la page suivante se demande après.
      if ($("#note-form[data-neuve]")) return;
      const cible = urlPrechargeable(a.getAttribute("href"), location.href);
      if (!cible) return;
      // La même adresse que celle de htmx, « depuis » compris (voir plus bas, « Retour à la bonne place »).
      const demande = new URL(cible);
      if (FILE_PAGE.test(demande.pathname) && !demande.searchParams.has("depuis")) demande.searchParams.set("depuis", currentPage());
      const url = canonique(demande);
      if (precharge && precharge.url === url && Date.now() - precharge.t < PRECHARGE_VIE) return;
      let headers = {};
      try {
        headers = JSON.parse(a.closest("[hx-headers]")?.getAttribute("hx-headers") || "{}");
      } catch {
        return;
      }
      const ctrl = new AbortController();
      const p = (precharge = { url, ctrl, enVol: true, t: Date.now() });
      p.promesse = fetch(demande.href, {
        headers: { ...headers, "HX-Request": "true", "HX-Boosted": "true", "HX-Current-URL": location.href },
        credentials: "same-origin",
        signal: ctrl.signal,
      })
        .then(async (r) => (r.status === 200 ? { r, text: await r.text() } : null))
        .catch(() => null)
        .finally(() => {
          p.enVol = false;
        });
    },
    { passive: true },
  );
  // Le doigt part en défilement : le navigateur annule le geste, la demande aussi.
  document.addEventListener("pointercancel", () => {
    if (!precharge?.enVol) return;
    precharge.ctrl.abort();
    precharge = null;
  });

  document.addEventListener("htmx:beforeSend", (event) => {
    const { xhr, requestConfig, pathInfo } = event.detail;
    const p = precharge;
    if (!p || requestConfig?.verb !== "get" || !event.detail.boosted) return;
    let url;
    try {
      url = canonique(new URL(pathInfo.finalRequestPath, location.href));
    } catch {
      return;
    }
    if (url !== p.url || Date.now() - p.t > PRECHARGE_VIE) return;
    precharge = null;
    let annulee = false;
    // htmx:abort (ou une navigation qui en remplace une autre) : la réponse arrivée ensuite n'est pas montrée.
    xhr.abort = () => {
      annulee = true;
      xhr.onabort?.();
    };
    xhr.send = () =>
      p.promesse.then((got) => {
        if (annulee) return;
        // Rien d'utilisable (erreur, redirection vers la connexion…) : la vraie requête part.
        if (!got) return XMLHttpRequest.prototype.send.call(xhr);
        const { r, text } = got;
        Object.defineProperties(xhr, {
          status: { value: r.status },
          response: { value: text },
          responseText: { value: text },
          responseURL: { value: r.url },
        });
        xhr.getResponseHeader = (name) => r.headers.get(name);
        xhr.onload();
      });
  });
  // Une écriture change les pages : ce qui a été préchargé avant est périmé.
  document.addEventListener("htmx:beforeRequest", (event) => {
    if (event.detail.requestConfig?.verb !== "get") precharge = null;
  });

  // Tirer pour rafraîchir : dans l'app installée, rien ne recharge la page
  // (ni barre d'adresse, ni geste du navigateur). En haut d'une page, tirer
  // vers le bas remplit un rond ; relâché plein, la page est redemandée comme
  // pour un changement de page (sans écran de lancement). Décision : tirer.js.
  const pull = document.createElement("div");
  pull.className = "pull-refresh";
  pull.setAttribute("aria-hidden", "true");
  document.documentElement.append(pull);
  const pullSheet = new CSSStyleSheet();
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, pullSheet];
  let pullTouch = null;

  /** Un élément qui défile, déjà descendu, sous le doigt : c'est lui qui doit défiler. */
  const scrolledInside = (el) => {
    for (; el instanceof Element && el !== document.body; el = el.parentElement) {
      if (el.scrollTop > 0) return true;
    }
    return false;
  };

  document.addEventListener(
    "touchstart",
    (event) => {
      pullTouch = null;
      const app = $("#app");
      if (!standalone || event.touches.length !== 1 || !app || !matchMedia("(max-width: 860px)").matches) return;
      if (window.scrollY > 0 || scrolledInside(event.target)) return;
      if ($(".editor-page") || bar()?.open || $("dialog[open]") || $("[data-tour]")) return;
      pullTouch = { x: event.touches[0].clientX, y: event.touches[0].clientY, mode: "wait", progress: 0 };
    },
    { passive: true },
  );

  document.addEventListener(
    "touchmove",
    (event) => {
      if (!pullTouch) return;
      const t = event.touches[0];
      Object.assign(pullTouch, tirerPas(pullTouch.mode, t.clientX - pullTouch.x, t.clientY - pullTouch.y));
      if (pullTouch.mode !== "drag") return;
      pull.dataset.state = tirerDeclenche(pullTouch.progress) ? "ready" : "pulling";
      pullSheet.replaceSync(`.pull-refresh { --p: ${pullTouch.progress}; }`);
    },
    { passive: true },
  );

  const endPull = () => {
    const done = pullTouch?.mode === "drag" && tirerDeclenche(pullTouch.progress);
    pullTouch = null;
    pull.dataset.state = done ? "loading" : "";
    if (!done) return;
    const stop = () => (pull.dataset.state = "");
    for (const type of ["htmx:afterSettle", "htmx:sendError", "htmx:timeout"]) document.addEventListener(type, stop, { once: true });
    setTimeout(stop, 15000);
    if (window.htmx) {
      htmx
        .ajax("GET", location.pathname + location.search, {
          source: "#app",
          target: "body",
          swap: "innerHTML",
          headers: { "HX-Boosted": "true" },
        })
        .catch(stop);
    } else {
      location.reload();
    }
  };
  document.addEventListener("touchend", endPull, { passive: true });
  document.addEventListener("touchcancel", endPull, { passive: true });

  // ------------------------------------------------- Espaces : île et balayage
  //
  // L'île (en haut, ordinateur) liste les espaces dans l'ordre : Perso, École,
  // Entreprise. On peut aussi balayer de côté, à deux doigts au trackpad :
  // l'icône de l'espace voisin apparaît du côté du geste, dans un rond qui se
  // remplit ; quand il est plein, la page glisse vers cet espace. Relâché
  // avant, le rond se vide et rien ne se passe. Pas au doigt : sur téléphone
  // le bord de l'écran est au « retour » du système, et la pastille du haut
  // (feuille des espaces, plus bas) change d'espace.

  /** Défilement horizontal (en px) pour remplir le rond au trackpad. */
  const WHEEL_DISTANCE = 320;
  /** Sans nouvel événement pendant ce délai, le geste est considéré relâché. */
  const RELEASE_MS = 160;
  /** Après un changement, on attend ce calme pour réarmer (inertie du trackpad). */
  const REARM_MS = 250;

  initIle();

  const spaceButtons = () => $$("[data-island] .isl-btn");
  const activeIndex = () =>
    spaceButtons().findIndex((b) => b.getAttribute("aria-current") === "true");

  /** Bouton de l'espace voisin : +1 à droite, −1 à gauche (pas de boucle). */
  function neighbour(dir) {
    const i = activeIndex();
    return i < 0 ? null : spaceButtons()[i + dir] || null;
  }

  /** Prépare le glissement de page, puis envoie le formulaire de l'espace. */
  function switchSpace(button, dir) {
    if (!button || button.getAttribute("aria-current") === "true") return;
    document.documentElement.dataset.slide = dir > 0 ? "next" : "prev";
    // L'île bascule tout de suite ; la page suit quand le serveur répond.
    basculer(() => {
      spaceButtons().forEach((b) => b.toggleAttribute("aria-current", b === button));
      button.setAttribute("aria-current", "true");
    });
    button.form.requestSubmit(button);
    setTimeout(() => delete document.documentElement.dataset.slide, 800);
  }

  // Clic dans l'île : même glissement, dans le sens du bouton choisi.
  document.addEventListener("click", (event) => {
    const button = event.target instanceof Element && event.target.closest("[data-island] .isl-btn");
    if (!button) return;
    event.preventDefault();
    const buttons = spaceButtons();
    switchSpace(button, Math.sign(buttons.indexOf(button) - activeIndex()));
  });

  const gesture = {
    dir: 0,
    progress: 0,
    releaseTimer: 0,
    rearmTimer: 0,
    blocked: false,
    // Plus petite amplitude vue depuis le blocage : l'inertie décroît.
    minAmp: Infinity,
  };

  function rearm() {
    clearTimeout(gesture.rearmTimer);
    gesture.blocked = false;
    gesture.minAmp = Infinity;
  }

  // L'avancement (--p) passe par une feuille de style construite, pas par un
  // attribut style : la Content-Security-Policy refuse tout style en ligne, et
  // htmx recopie le <body> quand il change de page.
  const progressSheet = new CSSStyleSheet();
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, progressSheet];
  const setProgress = (value) => progressSheet.replaceSync(`.swipe-hint { --p: ${value}; }`);

  function hint() {
    let el = $(".swipe-hint");
    if (!el) {
      el = document.createElement("div");
      el.className = "swipe-hint";
      el.setAttribute("aria-hidden", "true");
      document.body.append(el);
    }
    return el;
  }

  function showProgress(dir, progress) {
    const target = neighbour(dir);
    const el = hint();
    if (gesture.dir !== dir || !el.firstChild) {
      el.replaceChildren(...(target ? [target.querySelector("svg").cloneNode(true)] : []));
      el.dataset.accent = target?.dataset.accent || "";
      el.dataset.side = dir > 0 ? "right" : "left";
    }
    gesture.dir = dir;
    gesture.progress = Math.max(0, Math.min(1, progress));
    el.classList.remove("is-releasing", "is-done");
    el.classList.toggle("is-on", gesture.progress > 0.04);
    setProgress(gesture.progress);
    etirer(target, gesture.progress);
    if (gesture.progress >= 1) complete();
  }

  function release() {
    clearTimeout(gesture.releaseTimer);
    const el = $(".swipe-hint");
    gesture.progress = 0;
    etirer(null, 0);
    if (!el) return;
    el.classList.add("is-releasing");
    el.classList.remove("is-on");
    setProgress(0);
  }

  function complete() {
    const dir = gesture.dir;
    const el = hint();
    el.classList.add("is-done");
    gesture.blocked = true;
    gesture.minAmp = Infinity;
    gesture.progress = 0;
    clearTimeout(gesture.releaseTimer);
    // Filet de sécurité si la page ne change pas (réseau coupé…).
    clearTimeout(gesture.rearmTimer);
    gesture.rearmTimer = setTimeout(rearm, 1500);
    setTimeout(() => {
      el.classList.add("is-releasing");
      el.classList.remove("is-on", "is-done");
    }, 120);
    switchSpace(neighbour(dir), dir);
  }

  /** Vrai si un élément sous le pointeur peut encore défiler dans ce sens. */
  function scrollsHorizontally(node, dir) {
    for (let el = node; el instanceof Element && el !== document.body; el = el.parentElement) {
      if (el.scrollWidth <= el.clientWidth + 1) continue;
      const overflow = getComputedStyle(el).overflowX;
      if (overflow !== "auto" && overflow !== "scroll") continue;
      if (dir > 0 && el.scrollLeft + el.clientWidth < el.scrollWidth - 1) return true;
      if (dir < 0 && el.scrollLeft > 0) return true;
    }
    return false;
  }

  /** Le geste est-il permis à cet endroit ? */
  function swipeAllowed(target) {
    if (!$("[data-island]") || $(".editor-page") || bar()?.open || $("dialog[open]")) return false;
    // Petit écran : l'île est cachée, la pastille d'espace la remplace.
    if (matchMedia("(max-width: 860px)").matches) return false;
    // Dashboard en mode édition : le doigt déplace les widgets, pas l'espace.
    if ($(".dash.editing")) return false;
    // Outil Mémoire (graphe 3D, runs, quota) : ses zones gèrent leurs gestes.
    if ($(".mem-tabs")) return false;
    return !(target instanceof Element && target.closest("input, textarea, select, [contenteditable]"));
  }

  // Trackpad (ou Maj + molette) : on cumule le défilement horizontal.
  function onWheel(event) {
    const dx = event.deltaX * (event.deltaMode === 1 ? 16 : 1);

    // Juste après un changement, le trackpad continue sur sa lancée avec des
    // valeurs qui décroissent. On réarme au calme, ou dès qu'un net regain
    // d'amplitude montre que c'est un nouveau geste.
    if (gesture.blocked) {
      const amp = Math.abs(dx);
      gesture.minAmp = Math.min(gesture.minAmp, amp);
      clearTimeout(gesture.rearmTimer);
      gesture.rearmTimer = setTimeout(rearm, REARM_MS);
      if (!(gesture.minAmp < 6 && amp > Math.max(10, gesture.minAmp * 4))) return;
      rearm();
    }

    if (event.ctrlKey || Math.abs(dx) < 1 || Math.abs(dx) < Math.abs(event.deltaY) * 1.5) return;
    const dir = Math.sign(dx);
    if (!swipeAllowed(event.target) || scrollsHorizontally(event.target, dir)) return;

    // Retour en arrière pendant le geste : le rond se vide d'abord.
    let progress = gesture.dir === dir ? gesture.progress : -gesture.progress;
    progress += Math.abs(dx) / WHEEL_DISTANCE;
    if (progress < 0) {
      showProgress(-dir, -progress);
    } else if (neighbour(dir)) {
      showProgress(dir, progress);
    }
    clearTimeout(gesture.releaseTimer);
    gesture.releaseTimer = setTimeout(release, RELEASE_MS);
  }

  // L'écouteur est posé sur chaque #app, pas sur document. Au trackpad, Firefox
  // et Chrome envoient tout un geste (inertie comprise) à l'élément sous le
  // pointeur au début du geste. Après un changement de page, cet élément a
  // été retiré par htmx : ses événements ne remontent plus jusqu'à document,
  // mais ils passent encore par l'ancien #app, qui garde son écouteur. Sans
  // cela, il fallait cliquer pour refaire un balayage.
  const wheelBound = new WeakSet();
  function bindWheel() {
    const app = $("#app");
    if (!app || wheelBound.has(app)) return;
    wheelBound.add(app);
    app.addEventListener("wheel", onWheel, { passive: true });
  }

  // Nouvelle page : le geste repart de zéro (réarmé après le calme).
  document.addEventListener("htmx:afterSettle", (event) => {
    if (event.detail.target !== document.body) return;
    gesture.dir = 0;
    gesture.progress = 0;
    if (gesture.blocked) {
      clearTimeout(gesture.rearmTimer);
      gesture.rearmTimer = setTimeout(rearm, REARM_MS);
    }
  });

  // ------------------------------------------------- Barre de commandes
  //
  // Une seule barre : sans « / », elle cherche partout (« Recherche partout »,
  // plus bas) ; avec, elle lance une commande. Le bouton « Rechercher » et la
  // touche « / » hors d'un champ l'ouvrent vide ; y taper « / » donne les
  // commandes (SPEC, « Barre de commandes »). La liste des commandes
  // arrive du serveur à l'ouverture (GET /cmd/catalogue) : la complétion se
  // fait ici, sans l'attendre à chaque touche. Seules les suggestions de
  // /ouvrir (notes, fichiers) se cherchent sur le serveur (GET /cmd/suggest).
  //
  // Une ligne validée part par le formulaire htmx de layout.html (POST /cmd).
  // Le serveur la relit avec les mêmes règles (src/commands/mod.rs, à garder
  // en accord avec `analyse` et `findNode`) et répond par la page à ouvrir
  // (en-tête HX-Location, htmx s'en charge), ou par un message d'erreur
  // inséré dans #cmd-msg.

  const bar = () => $("#cmdbar");
  const field = () => $("#cmd-input");

  const cmd = {
    tree: null, // commandes reçues du serveur
    treeFor: "", // page pour laquelle elles ont été demandées
    loading: false,
    failed: false,
    list: [], // suggestions affichées
    index: -1, // suggestion en surbrillance
    chosen: false, // choisie aux flèches : Entrée la prend
    cycle: null, // Tab répétés : { base, start, list, index, value }
    history: null, // position dans l'historique, ou null
    help: false, // liste de /aide affichée
    pendingEnter: false, // Entrée pressée avant l'arrivée des commandes
    confirm: "", // ligne qui attend un second Entrée (suppression)
    remote: { q: null, items: [], timer: 0 },
    search: { q: null, pending: null, items: [], failed: "", timer: 0 },
  };

  /** Minuscules sans accents, comme `fold` côté serveur. */
  const fold = (text) =>
    text
      .toLowerCase()
      .normalize("NFD")
      .replace(/[̀-ͯ]/g, "");

  const wordsOf = (node) => [node.name, ...(node.aliases || [])];
  const matches = (choice, typed) =>
    [choice.v, ...(choice.alias || [])].some((w) => fold(w).startsWith(typed));

  /** Mots d'un texte, avec leur position. */
  function tokens(text) {
    const out = [];
    for (const m of text.matchAll(/\S+/g)) out.push({ text: m[0], start: m.index });
    return out;
  }

  /** La commande d'un niveau que désigne un mot (mêmes règles que le serveur). */
  function findNode(level, word) {
    const w = fold(word);
    const exact = level.find((n) => wordsOf(n).some((x) => fold(x) === w));
    if (exact) return { node: exact };
    const matching = level.filter((n) => wordsOf(n).some((x) => fold(x).startsWith(w)));
    const open = matching.filter((n) => !n.off);
    if (open.length === 1) return { node: open[0] };
    if (!open.length && matching.length === 1) return { node: matching[0] };
    if (!matching.length) return { unknown: true };
    return { many: (open.length ? open : matching).map((n) => n.name) };
  }

  const namesOf = (level) =>
    level
      .filter((n) => !n.off)
      .map((n) => n.name)
      .join(", ");

  /**
   * Lit la ligne comme le serveur. Rend la commande atteinte (`node`, son
   * chemin `path`), puis ce qui est en cours de frappe : un mot du niveau
   * `level` (`token`, à partir de `start`), ou l'argument de la commande
   * (`arg`, à partir de `argStart`). `error` si la ligne ne peut pas aboutir.
   */
  function analyse(value) {
    const body = value.slice(1);
    const list = tokens(body);
    const done = body === "" || /\s$/.test(body);
    let level = cmd.tree || [];
    let node = null;
    const path = [];
    const withArg = (from) => {
      const arg = body.slice(from);
      const last = done ? null : list[list.length - 1];
      return {
        node,
        path,
        arg,
        argStart: from + 1,
        token: last && last.start >= from ? last.text : "",
        start: last && last.start >= from ? last.start + 1 : value.length,
      };
    };
    for (let i = 0; i < list.length; i++) {
      const word = list[i];
      if (node && !node.children) return withArg(word.start);
      if (i === list.length - 1 && !done) return { node, path, level, token: word.text, start: word.start + 1 };
      const found = findNode(level, word.text);
      if (found.unknown) {
        return {
          node,
          path,
          inconnue: !path.length,
          error: path.length
            ? `« ${word.text} » n'existe pas après /${path.join(" ")} : ${namesOf(level)}.`
            : `Aucune commande « ${word.text} » : Entrée cherche partout.`,
        };
      }
      if (found.many) return { node, path, many: true, error: `« ${word.text} » peut être : ${found.many.join(", ")}.` };
      if (found.node.off) return { node: found.node, path, error: found.node.off };
      node = found.node;
      path.push(node.name);
      level = node.children || [];
    }
    if (node && !node.children) return withArg(body.length);
    return { node, path, level, token: "", start: value.length };
  }

  /** Ce qui manque pour lancer la ligne (mêmes messages que le serveur), ou "". */
  function missing(value) {
    const a = analyse(`${value.trimEnd()} `);
    if (a.error) return a.error;
    const node = a.node;
    const path = a.path.join(" ");
    if (!node) return "Tape une commande après « / », ou /aide pour les voir toutes.";
    if (node.children && !node.run) {
      const next = node.children.filter((c) => !c.off).map((c) => `/${path} ${c.name}`);
      return `Il manque la suite : ${next.join(", ")}.`;
    }
    const arg = (a.arg || "").trim();
    if (node.arg?.required && !arg) return `Il manque la suite : /${path} ${node.arg.usage}.`;
    if (!node.arg && arg) return `Rien n'est attendu après /${path}.`;
    return "";
  }

  /** Suggestions pour la saisie en cours. */
  function suggestions(a) {
    if (a.error) return [];
    const typed = fold(a.token);
    if (a.arg === undefined) {
      // Un nom de commande : d'abord ceux qui commencent par la saisie.
      return a.level
        .filter((n) => !n.off && wordsOf(n).some((w) => fold(w).startsWith(typed)))
        .sort((x, y) => fold(y.name).startsWith(typed) - fold(x.name).startsWith(typed))
        .map((n) => ({ v: n.name, help: n.help, node: n }));
    }
    const spec = a.node.arg;
    if (!spec) return [];
    if (spec.mode === "remote") return cmd.remote.q === a.arg.trim() ? cmd.remote.items : [];
    if (spec.mode === "line") {
      // Toute la ligne (le titre d'une tâche) : ce qui commence par la
      // saisie d'abord, puis ce qui la contient.
      const whole = fold(a.arg.trim());
      return (spec.values || [])
        .filter((c) => fold(c.v).includes(whole))
        .sort((x, y) => fold(y.v).startsWith(whole) - fold(x.v).startsWith(whole))
        .map((c) => ({ ...c, mode: spec.mode }));
    }
    // Texte libre : on ne propose qu'une fois un mot commencé (@ecole, demain).
    if (spec.mode === "free" && !typed) return [];
    return (spec.values || []).filter((c) => matches(c, typed)).map((c) => ({ ...c, mode: spec.mode }));
  }

  /** /aide : toutes les commandes disponibles, avec leur usage (celles d'un niveau, pour la fenêtre d'aide). */
  function helpList(level = cmd.tree || [], prefix = "") {
    const out = [];
    const walk = (level, prefix) => {
      for (const node of level) {
        if (node.off) continue;
        const name = `${prefix}${node.name}`;
        if (node.run || !node.children) {
          out.push({ v: `/${name}${node.arg ? ` ${node.arg.usage}` : ""}`, help: node.help, insert: `/${name}` });
        }
        if (node.children) walk(node.children, `${name} `);
      }
    };
    walk(level, prefix);
    return out;
  }

  // --- Affichage

  /** Recalcule les suggestions d'après la saisie, puis redessine. */
  function update() {
    const input = field();
    if (!input) return;
    if (searching()) {
      cmd.cycle = null;
      fetchSearch(input.value.trim());
      return showSearch();
    }
    const a = analyse(input.value);
    if (cmd.cycle) {
      cmd.list = cmd.cycle.list;
      cmd.index = cmd.cycle.index;
    } else {
      cmd.list = cmd.help ? helpList() : suggestions(a);
      // Aucune commande de ce nom : la barre propose de chercher ces mots.
      const mots = input.value.slice(1).trim();
      if (cmd.tree && !cmd.list.length && !a.node && !a.many && mots) {
        cmd.list = [{ v: `Rechercher «\u00a0${mots}\u00a0» partout`, search: mots }];
      }
      // La première est en surbrillance : c'est elle que Tab complète.
      cmd.index = cmd.list.length ? 0 : -1;
      cmd.chosen = false;
      if (a.node?.arg?.mode === "remote") fetchRemote(a.arg.trim());
    }
    draw(a);
  }

  /** L'argument se complète en entier (/open, titre d'une tâche), pas mot à mot. */
  const wholeLine = (a) => ["remote", "line"].includes(a.node?.arg?.mode);

  /** Suite grisée dans la ligne : ce que Tab ajouterait au mot commencé. */
  function ghost(a) {
    const typed = wholeLine(a) ? a.arg.trimStart() : a.token;
    const s = !cmd.cycle && !cmd.help && cmd.list[Math.max(cmd.index, 0)];
    return s && !s.search && typed && fold(s.v).startsWith(fold(typed)) ? s.v.slice(typed.length) : "";
  }

  /** Un texte et ses mots trouvés, que le serveur met entre \u0001 et \u0002. */
  const marked = (text) =>
    text.split(/[\u0001\u0002]/).map((part, i) => {
      if (i % 2 === 0) return part;
      const mark = document.createElement("mark");
      mark.textContent = part;
      return mark;
    });

  /** Une ligne de la liste. */
  function option(s, i) {
    const li = document.createElement("li");
    li.id = `cmd-opt-${i}`;
    li.className = s.href || s.search ? "cmd-item is-item" : "cmd-item";
    li.setAttribute("role", "option");
    li.setAttribute("aria-selected", String(i === cmd.index));
    li.dataset.index = String(i);
    const main = document.createElement("span");
    main.className = "cmd-main";
    const name = document.createElement("span");
    name.className = "cmd-name";
    name.append(...marked(s.v));
    main.append(name);
    if (s.sub) {
      const sub = document.createElement("span");
      sub.className = "cmd-sub";
      sub.append(...marked(s.sub));
      main.append(sub);
    }
    const help = document.createElement("span");
    help.className = "cmd-desc";
    help.textContent = s.help || "";
    li.append(main, help);
    return li;
  }

  /** Dit au champ quelle ligne est en surbrillance, et la montre. */
  function showActive() {
    const input = field();
    if (cmd.index >= 0) {
      input.setAttribute("aria-activedescendant", `cmd-opt-${cmd.index}`);
      $(`#cmd-opt-${cmd.index}`)?.scrollIntoView({ block: "nearest" });
    } else {
      input.removeAttribute("aria-activedescendant");
    }
  }

  /** Dessine la liste, la suite grisée et la ligne d'aide. */
  function draw(a) {
    if (searching()) return drawSearch();
    const input = field();
    const value = input.value;
    a ??= analyse(value);

    bar().classList.remove("is-search");
    $("#cmd-live").textContent = "";
    $("#cmd-list").replaceChildren(...cmd.list.map(option));
    showActive();

    $(".cmd-typed").textContent = value;
    $(".cmd-rest").textContent = input.scrollWidth > input.clientWidth ? "" : ghost(a);

    // Aide : usage de la commande, ou erreur en rouge.
    const hint = $("#cmd-hint");
    hint.classList.toggle("is-error", cmd.failed || (!!cmd.tree && !!a.error && !a.inconnue));
    if (cmd.failed) hint.textContent = "Commandes indisponibles : vérifie la connexion, puis rouvre la barre.";
    else if (!cmd.tree) hint.textContent = "Chargement des commandes…";
    else if (a.error) hint.textContent = a.error;
    else if (cmd.help) hint.textContent = "Toutes les commandes. Tab, ou ↑ ↓ puis Entrée, en reprend une.";
    else if (a.arg === undefined && a.token && !cmd.list.some((s) => !s.search)) {
      hint.textContent = a.path.length
        ? `« ${a.token} » n'existe pas après /${a.path.join(" ")} : ${namesOf(a.level)}.`
        : `Aucune commande « ${a.token} » : Entrée cherche partout.`;
      hint.classList.toggle("is-error", a.path.length > 0);
    } else if (a.node) {
      const usage = a.node.arg ? ` ${a.node.arg.usage}` : a.node.children ? ` <${namesOf(a.node.children).replaceAll(", ", "|")}>` : "";
      hint.textContent = `/${a.path.join(" ")}${usage} · ${a.node.help}`;
    } else if (matchMedia("(pointer: coarse)").matches) {
      hint.textContent = "Touche une suggestion pour la reprendre. /aide liste toutes les commandes.";
    } else hint.textContent = "Tab complète. /aide liste toutes les commandes.";
  }

  /** Suggestions de /open, cherchées pendant la frappe. */
  function fetchRemote(q) {
    const remote = cmd.remote;
    if (remote.q === q || remote.pending === q) return;
    remote.pending = q;
    clearTimeout(remote.timer);
    remote.timer = setTimeout(async () => {
      try {
        const response = await fetch(`/cmd/suggest?q=${encodeURIComponent(q)}`, { headers: tabHeaders() });
        if (!response.ok) throw new Error(String(response.status));
        const data = await response.json();
        if (remote.pending !== q) return;
        remote.q = q;
        remote.items = data.items || [];
        update();
      } catch {
        remote.pending = null;
      }
    }, 120);
  }

  // --- Recherche partout (la barre sans « / »)

  const searching = () => !field().value.startsWith("/");
  /** Le serveur ne cherche pas moins de deux lettres. */
  const tooShort = (q) => q.replace(/[^\p{L}\p{N}]/gu, "").length < 2;

  /** Cherche `q` une fois la frappe posée ; showSearch() montre la suite. */
  function fetchSearch(q) {
    const s = cmd.search;
    if (s.pending === q) return;
    clearTimeout(s.timer);
    s.pending = null;
    s.failed = "";
    if (s.q === q) return;
    if (tooShort(q)) {
      Object.assign(s, { q: null, items: [] });
      return;
    }
    s.pending = q;
    s.timer = setTimeout(async () => {
      let items = null;
      let failed = "Recherche indisponible\u00a0: vérifie la connexion, puis réessaie.";
      try {
        const response = await fetch(`/cmd/recherche?q=${encodeURIComponent(q)}`, { headers: tabHeaders() });
        if (response.status === 429) failed = "Beaucoup de recherches d'un coup\u00a0: attends quelques secondes.";
        if (response.ok) {
          items = (await response.json()).groupes.flatMap((g) =>
            g.items.map((r) => ({
              group: g.nom,
              v: r.titre,
              sub: r.extrait,
              help: [r.espace, r.quand].filter(Boolean).join(" · "),
              href: r.href,
            })),
          );
        }
      } catch {}
      // La saisie a changé, ou la barre s'est rouverte entre-temps.
      if (s.pending !== q) return;
      Object.assign(s, { pending: null, q: items ? q : null, items: items || [], failed: items ? "" : failed });
      if (!field() || !searching()) return;
      showSearch();
      if (cmd.pendingEnter) {
        cmd.pendingEnter = false;
        if (items) enter();
      }
    }, 200);
  }

  /** Les résultats connus, le premier en surbrillance. */
  function showSearch() {
    cmd.list = cmd.search.items;
    cmd.index = cmd.list.length ? 0 : -1;
    drawSearch();
  }

  /** Dessine les résultats par type, et ce qu'on peut faire s'il n'y en a pas. */
  function drawSearch() {
    const q = field().value.trim();
    const s = cmd.search;
    bar().classList.add("is-search");
    $(".cmd-typed").textContent = "";
    $(".cmd-rest").textContent = "";

    const groups = new Map();
    cmd.list.forEach((item, i) => {
      if (!groups.has(item.group)) groups.set(item.group, []);
      groups.get(item.group).push(option(item, i));
    });
    $("#cmd-list").replaceChildren(
      ...[...groups].map(([name, options]) => {
        const group = document.createElement("li");
        group.setAttribute("role", "group");
        group.setAttribute("aria-label", name);
        const title = document.createElement("span");
        title.className = "cmd-group";
        title.setAttribute("aria-hidden", "true");
        title.textContent = name;
        const ul = document.createElement("ul");
        ul.setAttribute("role", "none");
        ul.append(...options);
        group.append(title, ul);
        return group;
      }),
    );
    showActive();

    const hint = $("#cmd-hint");
    hint.classList.toggle("is-error", !!s.failed);
    if (s.failed) hint.textContent = s.failed;
    else if (!q) hint.textContent = "Cherche dans tous tes espaces. Commence par «\u00a0/\u00a0» pour une commande.";
    else if (tooShort(q)) hint.textContent = "Tape au moins deux lettres.";
    else if (s.q !== q) hint.textContent = "Recherche…";
    else if (!cmd.list.length) hint.textContent = `Rien pour «\u00a0${q}\u00a0». Essaie un seul mot, ou seulement son début.`;
    else hint.textContent = "";

    // Lecteur d'écran : le résultat, une fois la recherche finie.
    const live = $("#cmd-live");
    let say = "";
    if (s.failed || (q && s.q === q && !cmd.list.length)) say = hint.textContent;
    else if (q && s.q === q) say = `Résultats pour «\u00a0${q}\u00a0»\u00a0: ${[...groups].map(([name, options]) => `${name} ${options.length}`).join(", ")}.`;
    if (live.textContent !== say) live.textContent = say;
  }

  /** En-têtes d'une requête de la barre, comme celles de htmx. */
  function tabHeaders() {
    let tab = "";
    try {
      tab = JSON.parse($("#app").getAttribute("hx-headers"))["X-Espace"] || "";
    } catch {}
    return { "HX-Request": "true", "X-Espace": tab };
  }

  let treeLoad = null; // la demande en cours : la fenêtre d'aide l'attend
  function loadTree() {
    const page = $("#cmd-page")?.value || "/";
    if (cmd.tree && cmd.treeFor === page) return Promise.resolve();
    return (cmd.loading && treeLoad) || (treeLoad = fetchTree(page));
  }

  async function fetchTree(page) {
    cmd.loading = true;
    cmd.failed = false;
    try {
      const response = await fetch(`/cmd/catalogue?page=${encodeURIComponent(page)}`, { headers: tabHeaders() });
      if (!response.ok) throw new Error(String(response.status));
      cmd.tree = (await response.json()).commands;
      cmd.treeFor = page;
    } catch {
      cmd.failed = true;
    }
    cmd.loading = false;
    // En recherche, les commandes ne servent pas encore.
    if (!field() || searching()) return;
    update();
    // Entrée pressée pendant le chargement : on la rejoue.
    if (cmd.pendingEnter && cmd.tree) {
      cmd.pendingEnter = false;
      enter();
    }
  }

  // --- Ouvrir, fermer

  /** Ouvre la barre ; `line` (une commande de la fenêtre d'aide) y est déjà écrite, sans être lancée. */
  function openBar(line = "") {
    const dialog = bar();
    if (!dialog || dialog.open) return;
    Object.assign(cmd, { cycle: null, history: null, help: false, chosen: false, index: -1, list: [] });
    Object.assign(cmd.remote, { q: null, pending: null, items: [] });
    Object.assign(cmd.search, { q: null, pending: null, items: [], failed: "" });
    dialog.showModal();
    const input = field();
    input.value = "";
    input.focus();
    $("#cmd-msg").replaceChildren();
    cmd.pendingEnter = false;
    cmd.confirm = "";
    if (line) setValue(line);
    update();
    loadTree();
  }

  const closeBar = () => bar()?.open && bar().close();

  // Changement de page en cours (lien, ou page ouverte par une commande) :
  // la nouvelle page remplacera la barre. « / » tapé entre-temps l'ouvre
  // donc une fois la page en place.
  let navigating = false;
  let openAfter = false;
  document.addEventListener("htmx:beforeRequest", (event) => {
    if (event.detail.target === document.body) navigating = true;
  });
  document.addEventListener("htmx:afterRequest", (event) => {
    if (event.detail.target === document.body && !event.detail.successful) navigating = false;
  });

  /** « / » : ouvre la barre, ou dès que la page en cours d'arrivée est là. */
  function askBar() {
    if (navigating) openAfter = true;
    else openBar();
  }

  // Nouvelle page : ses commandes seront redemandées (note, fichier ouverts…).
  document.addEventListener("htmx:afterSettle", (event) => {
    if (event.detail.target !== document.body) return;
    cmd.tree = null;
    navigating = false;
    if (openAfter) {
      openAfter = false;
      openBar();
    }
  });

  // --- Saisie

  /** Remplace ce qui est en cours de frappe par une suggestion. */
  function completion(base, start, s) {
    if (s.insert) return `${s.insert} `;
    // Une commande qui attend une suite, ou un mot de texte libre : un espace
    // pour enchaîner.
    const more = s.node ? s.node.children || s.node.arg : s.mode === "free";
    return `${base.slice(0, start)}${s.v}${more ? " " : ""}`;
  }

  /** Début de ce que remplace une suggestion, dans la ligne. */
  function replaceFrom(value) {
    const a = analyse(value);
    if (cmd.help) return 0;
    return wholeLine(a) ? a.argStart : a.start;
  }

  function setValue(value) {
    const input = field();
    input.value = value;
    input.setSelectionRange(value.length, value.length);
    $("#cmd-msg").replaceChildren();
  }

  /** Tab : complète, puis passe à la suggestion suivante (Maj : précédente). */
  function tab(back) {
    const input = field();
    if (cmd.cycle && input.value === cmd.cycle.value) {
      const c = cmd.cycle;
      c.index = (c.index + (back ? -1 : 1) + c.list.length) % c.list.length;
      c.value = completion(c.base, c.start, c.list[c.index]);
      setValue(c.value);
      return update();
    }
    if (!cmd.list.length) return;
    if (searching()) return move(back ? -1 : 1);
    const index = Math.max(cmd.index, 0);
    if (cmd.list[index].search) return searchFor(cmd.list[index].search);
    const base = input.value;
    const start = replaceFrom(base);
    const value = completion(base, start, cmd.list[index]);
    const list = cmd.list;
    cmd.help = false;
    // Une seule possibilité : on passe directement au niveau suivant.
    cmd.cycle = list.length > 1 ? { base, start, list, index, value } : null;
    setValue(value);
    update();
  }

  /** Passe de « /mot » à la recherche de ce mot. */
  function searchFor(words) {
    cmd.history = null;
    setValue(words);
    update();
  }

  function move(step) {
    if (!cmd.list.length) return;
    cmd.index = (cmd.index + step + cmd.list.length) % cmd.list.length;
    cmd.chosen = true;
    if (cmd.cycle) {
      // Pendant les Tab, les flèches choisissent dans la même liste.
      const c = cmd.cycle;
      c.index = cmd.index;
      c.value = completion(c.base, c.start, c.list[c.index]);
      setValue(c.value);
    }
    draw();
  }

  // --- Historique (dans ce navigateur seulement)

  const HISTORY = "dashu.commandes";

  function history() {
    try {
      const list = JSON.parse(localStorage.getItem(HISTORY));
      return Array.isArray(list) ? list.filter((l) => typeof l === "string") : [];
    } catch {
      return [];
    }
  }

  function remember(line) {
    try {
      const list = history().filter((l) => l !== line);
      list.push(line);
      localStorage.setItem(HISTORY, JSON.stringify(list.slice(-50)));
    } catch {}
  }

  /** Un compte ouvert sur un ordinateur partagé marque ce que garde le
   *  navigateur ; la première page qui n'est plus à lui l'efface, même quand la
   *  session a fini sans déconnexion. Vrai si elle vient de le faire. */
  function tenirLeStockage(app) {
    const compte = app?.dataset.partage === undefined ? "" : app.dataset.compte;
    let efface = false;
    try {
      for (const stockage of [localStorage, sessionStorage]) {
        const avant = stockage.getItem(PARTAGE);
        if (avant && avant !== compte) {
          stockage.clear();
          efface = true;
        }
        if (compte) stockage.setItem(PARTAGE, compte);
      }
    } catch {}
    return efface;
  }

  /** Sur la page de connexion : le compte suivant ne voit ni les commandes ni
   *  les pages parcourues par le précédent. */
  function oublierLeCompte() {
    try {
      localStorage.removeItem(HISTORY);
      sessionStorage.clear();
    } catch {}
  }

  /** ↑ / ↓ sur un « / » seul, ou pendant qu'on parcourt l'historique. */
  function browseHistory(step) {
    const list = history();
    const at = (cmd.history ?? list.length) + step;
    if (at < 0 || !list.length) return;
    cmd.cycle = null;
    if (at >= list.length) {
      cmd.history = null;
      setValue("/");
    } else {
      cmd.history = at;
      setValue(list[at]);
    }
    update();
  }

  // --- Exécution

  /** Ouvre une page comme un lien de l'application (suggestion de /open, résultat). */
  function navigate(href) {
    closeBar();
    window.htmx.ajax("GET", href, {
      source: "#app",
      target: "body",
      swap: "innerHTML transition:true",
      headers: { "HX-Boosted": "true" },
      push: "true",
    });
  }

  function refuse(message) {
    const hint = $("#cmd-hint");
    hint.textContent = message;
    hint.classList.add("is-error");
  }

  function enter() {
    const input = field();
    if (searching()) {
      const q = input.value.trim();
      if (tooShort(q)) return;
      if (cmd.search.q === q) {
        // Jamais dans l'historique : il ne garde que des commandes.
        if (cmd.list[cmd.index]) navigate(cmd.list[cmd.index].href);
        return;
      }
      // Résultats pas encore arrivés : Entrée les attend.
      cmd.pendingEnter = true;
      return update();
    }
    if (!cmd.tree) {
      // Commandes pas encore arrivées : Entrée attend le chargement.
      cmd.pendingEnter = !cmd.failed;
      return;
    }
    // Une suggestion choisie aux flèches (ou celle de /open), ou la suite
    // grisée d'un mot commencé (« dem » -> « demain ») : on la prend.
    const s = cmd.list[cmd.index];
    if (s?.search) return searchFor(s.search);
    if (s && (cmd.chosen || s.href || ghost(analyse(input.value)))) {
      if (s.href) {
        remember(input.value.trim());
        return navigate(s.href);
      }
      const value = completion(input.value, replaceFrom(input.value), s);
      cmd.help = false;
      cmd.cycle = null;
      setValue(value);
      update();
      // La commande attend encore quelque chose : on s'arrête là.
      if (missing(value)) return;
    }
    const line = input.value.trim();
    const problem = missing(line);
    if (problem) return refuse(problem);
    const node = analyse(`${line} `).node;
    // Suppression : un second Entrée sur la même ligne confirme.
    if (node.confirm && cmd.confirm !== line) {
      cmd.confirm = line;
      return refuse(node.confirm);
    }
    if (node.client === "help") {
      cmd.help = true;
      cmd.cycle = null;
      setValue("/aide");
      return update();
    }
    remember(line);
    if (node.client === "file") {
      // Un sélecteur de fichiers, que files.js envoie dans l'espace de la
      // page. Ouvert dans le geste de la touche : le navigateur l'exige.
      const picker = document.createElement("input");
      picker.type = "file";
      picker.multiple = true;
      picker.className = "sr-only";
      picker.tabIndex = -1;
      picker.dataset.uploadInput = "";
      document.body.append(picker);
      picker.click();
      return closeBar();
    }
    $("#cmd-form").requestSubmit();
  }

  function cmdKey(event) {
    const input = field();
    if (event.target !== input) return;
    if (event.key === "Tab") {
      event.preventDefault();
      cmd.history = null;
      tab(event.shiftKey);
    } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
      event.preventDefault();
      const step = event.key === "ArrowUp" ? -1 : 1;
      if (cmd.history !== null || (input.value === "/" && step < 0)) browseHistory(step);
      else move(step);
    } else if (event.key === "Enter") {
      event.preventDefault();
      if (!event.isComposing) enter();
    }
  }

  document.addEventListener("input", (event) => {
    if (event.target !== field()) return;
    const input = field();
    // « / » ouvre la barre : qui en tape deux de plus n'a pas « //ajouter ».
    if (input.value.startsWith("//")) input.value = input.value.slice(1);
    cmd.cycle = null;
    cmd.history = null;
    cmd.help = false;
    cmd.confirm = "";
    if (searching()) cmd.pendingEnter = false;
    $("#cmd-msg").replaceChildren();
    update();
  });

  // Clavier du téléphone ouvert : la barre s'arrête au-dessus de lui (--vue, app.css).
  const vueSheet = new CSSStyleSheet();
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, vueSheet];
  window.visualViewport?.addEventListener("resize", () => {
    vueSheet.replaceSync(`:root { --vue: ${window.visualViewport.height}px; }`);
  });

  // Toucher ou cliquer une suggestion : comme Tab (ou ouvrir une note).
  document.addEventListener("mousedown", (event) => {
    if (event.target instanceof Element && event.target.closest("#cmd-list")) event.preventDefault();
  });
  document.addEventListener("click", (event) => {
    const item = event.target instanceof Element && event.target.closest("#cmd-list .cmd-item");
    if (!item) return;
    cmd.index = Number(item.dataset.index);
    cmd.chosen = true;
    // Un résultat touché s'ouvre, même si la recherche suivante est en route.
    if (searching()) return navigate(cmd.list[cmd.index].href);
    enter();
    field()?.focus();
  });

  // Requête de la barre partie : le message précédent s'efface ; la barre se
  // ferme si le serveur ouvre une page (htmx s'en charge ensuite).
  document.addEventListener("htmx:afterRequest", (event) => {
    if (event.detail.elt?.id !== "cmd-form") return;
    const xhr = event.detail.xhr;
    // Une page s'ouvre, ou un téléchargement part : la barre a fini.
    if (event.detail.successful && (xhr.getResponseHeader("HX-Location") || xhr.getResponseHeader("HX-Redirect"))) {
      closeBar();
    }
  });

  // ------------------------------------------------------------- Clics

  document.addEventListener("click", (event) => {
    const target = event.target;
    if (!(target instanceof Element)) return;

    if (target.closest("[data-cmd-open]")) return openBar();

    // Clic sur le fond assombri, ou sur « Annuler » (la touche « Échap » du téléphone) : ferme la barre de commandes.
    if (target === bar() || target.closest(".cmd-cancel")) closeBar();

    // Clic en dehors d'un menu ouvert : on le referme.
    $$("details.menu[open]").forEach((menu) => {
      if (!menu.contains(target)) menu.open = false;
    });
  });

  // ----------------------------------------------------------- Feuilles
  //
  // Feuille d'actions du téléphone : un <dialog class="sheet"> (composants
  // communs, « Interface du téléphone » dans app.css). [data-sheet-open="id"]
  // l'ouvre, [data-sheet-close] la ferme ; toucher le voile aussi. Modale
  // native : le focus reste dedans, Échap la ferme, le reste de la page est
  // inerte. Le focus revient au bouton qui l'a ouverte.

  let sheetOpener = null;

  document.addEventListener("click", (event) => {
    const target = event.target;
    if (!(target instanceof Element)) return;
    const opener = target.closest("[data-sheet-open]");
    if (opener) {
      const dialog = document.getElementById(opener.dataset.sheetOpen);
      if (dialog instanceof HTMLDialogElement && !dialog.open) {
        // Ouverte depuis une autre feuille (« Supprimer » de la note) : la
        // première se ferme, le focus reviendra à son propre bouton.
        const parent = opener.closest("dialog.sheet");
        if (parent) parent.close();
        else sheetOpener = opener;
        // Le titre de la note a pu changer depuis le chargement de la page.
        if (dialog.id === "sheet-note") $("#sheet-note-t").textContent = nomDeLaNote();
        dialog.showModal();
      }
      return;
    }
    // Une ligne qui agit (route, formulaire) et ferme : le clic continue vers elle.
    if (target.closest("[data-sheet-close]")) return target.closest("dialog.sheet")?.close();
    // Le voile : un clic hors des groupes tombe sur le dialogue lui-même.
    if (target instanceof HTMLDialogElement && target.classList.contains("sheet")) target.close();
  });

  // « close » ne remonte pas : on l'écoute à la capture.
  document.addEventListener(
    "close",
    (event) => {
      if (!(event.target instanceof HTMLDialogElement) || !event.target.classList.contains("sheet")) return;
      // Une autre feuille a pris le relais (« Supprimer ») : le focus revient à la fin de celle-là.
      if (document.querySelector("dialog.sheet[open]")) return;
      if (sheetOpener?.isConnected) sheetOpener.focus({ preventScroll: true });
      sheetOpener = null;
    },
    true,
  );

  // Une feuille ouverte ne doit pas entrer dans l'historique de htmx : au retour
  // arrière elle reviendrait ouverte, sans voile ni focus.
  document.addEventListener("htmx:beforeHistorySave", () => {
    $$("dialog.sheet[open]").forEach((dialog) => dialog.close());
  });

  // -------------------------------------------------------- Aide en fenêtre
  //
  // « ? », le lien Aide du menu et la ligne Aide de Plus (a[data-aide], de vrais liens vers /aide) ouvrent #aide
  // par-dessus la page : pas de navigation, la saisie en cours, le défilement et la note ouverte restent comme ils sont.
  // C'est une feuille (dialog.sheet : focus rendu, Échap, pas d'historique), centrée sur ordinateur. Le contenu est celui
  // de la page /aide (requête htmx : le fragment sans la page autour), demandé une fois ; les commandes viennent du
  // catalogue de la barre (loadTree), déjà filtré selon la page, l'espace et les droits. Toucher une commande ferme l'aide
  // et l'écrit dans la barre sans la lancer : c'est la personne qui valide. Dans le contenu, data-g est un bloc qui
  // se cache quand le filtre ne laisse rien dedans, data-u ce que le filtre trie.

  const aide = () => $("#aide");
  let aideHtml = ""; // le texte de /aide ne change pas d'une page à l'autre
  let aideAnnonce = 0;
  const GROUPE_LONG = 6; // au-delà, un groupe de commandes se replie

  document.addEventListener("click", (event) => {
    const target = event.target instanceof Element ? event.target : null;
    const lien = target?.closest("a[data-aide]");
    // Ctrl, Cmd, Maj ou clic du milieu : le lien fait ce qu'il dit, une vraie page /aide.
    if (lien && !event.button && !event.ctrlKey && !event.metaKey && !event.shiftKey && !event.altKey) {
      event.preventDefault();
      if (!aide() || aide().open) return;
      // Ouverte par « ? » (lien caché) : le focus revient où il était.
      sheetOpener = lien.hidden ? document.activeElement : lien;
      aide().showModal();
      aide().focus({ preventScroll: true }); // la fenêtre, pas la croix ni le champ : « ? » la referme, Tab entre dedans
      $("#aide-q").value = "";
      return aideCharger();
    }
    if (!target || !aide()?.contains(target)) return;
    if (target.closest("[data-aide-reessayer]")) return aideCharger();
    const ligne = target.closest("[data-aide-ligne]")?.dataset.aideLigne;
    if (ligne) return aideVersBarre(ligne);
    if (target.closest("[data-aide-partout]")) aideVersBarre($("#aide-q").value.trim());
  });

  document.addEventListener("input", (event) => {
    if (event.target.id === "aide-q") aideFiltrer();
  });

  /** L'aide se ferme, la barre s'ouvre avec `ligne` : une commande à valider, ou des mots à chercher partout. */
  function aideVersBarre(ligne) {
    sheetOpener = null; // la barre prend le focus
    aide().close();
    openBar(ligne);
  }

  async function aideCharger() {
    const [charge, echec, contenu] = ["charge", "echec", "contenu"].map((id) => $(`#aide-${id}`));
    echec.hidden = true;
    try {
      if (!contenu.firstElementChild) {
        charge.hidden = false;
        if (!aideHtml) {
          const reponse = await fetch("/aide", { headers: { "HX-Request": "true" } });
          if (!reponse.ok) throw new Error(String(reponse.status));
          aideHtml = await reponse.text();
        }
        contenu.innerHTML = aideHtml;
      }
    } catch {
      charge.hidden = true;
      echec.hidden = false;
      return;
    }
    charge.hidden = true;
    contenu.hidden = false;
    await aideCommandes(contenu);
    contenu.dataset.pret = "";
    aideFiltrer();
  }

  /** Les commandes de cette page, de cet espace et de ce compte : celles du catalogue de la barre, sans les coupées. */
  async function aideCommandes(contenu) {
    const section = $("[data-aide-commandes]", contenu);
    await loadTree();
    if (cmd.failed || !cmd.tree) {
      const phrase = document.createElement("p");
      phrase.textContent = "Les commandes ne se sont pas chargées.";
      const bouton = document.createElement("button");
      bouton.type = "button";
      bouton.className = "btn";
      bouton.dataset.aideReessayer = "";
      bouton.textContent = "Réessayer";
      $("[data-aide-liste]", section).replaceChildren(phrase, bouton);
    } else {
      $("[data-aide-liste]", section).replaceChildren(...aideGroupes().map(aideGroupe));
    }
    section.hidden = false;
  }

  /** Les commandes seules d'abord, puis un groupe par commande à suite (/aller, /ajouter…). */
  function aideGroupes() {
    const seules = [];
    const groupes = [];
    for (const node of cmd.tree) {
      if (node.off || node.client === "help") continue;
      if (node.children && !node.run) {
        const items = helpList(node.children, `${node.name} `);
        if (items.length) groupes.push({ titre: node.help, items });
      } else seules.push(...helpList([node]));
    }
    return seules.length ? [{ titre: "Les commandes de base", items: seules }, ...groupes] : groupes;
  }

  const aideNombre = (n) => `${n}\u00a0commande${n > 1 ? "s" : ""}`;

  /** Un groupe : un titre et ses commandes ; replié s'il est long. Une commande est un bouton, sa forme puis sa phrase. */
  function aideGroupe({ titre, items }) {
    const long = items.length > GROUPE_LONG;
    const groupe = document.createElement(long ? "details" : "div");
    groupe.className = "aide-groupe";
    groupe.dataset.g = "";
    const nom = document.createElement("h3");
    nom.textContent = titre;
    const liste = document.createElement("ul");
    liste.setAttribute("role", "list");
    for (const item of items) {
      const forme = document.createElement("code");
      forme.textContent = item.v;
      const phrase = document.createElement("span");
      phrase.textContent = item.help;
      const bouton = document.createElement("button");
      bouton.type = "button";
      bouton.className = "aide-cmd";
      bouton.dataset.aideLigne = `${item.insert} `;
      bouton.append(forme, phrase);
      const ligne = document.createElement("li");
      ligne.dataset.u = "";
      ligne.append(bouton);
      liste.append(ligne);
    }
    if (long) {
      const resume = document.createElement("summary");
      const nombre = document.createElement("span");
      nombre.textContent = aideNombre(items.length);
      resume.append(nom, nombre);
      groupe.dataset.long = "";
      groupe.append(resume, liste);
    } else groupe.append(nom, liste);
    return groupe;
  }

  /** Trie à la frappe : tous les mots tapés dans le texte d'une ligne, sans tenir compte des accents ni des majuscules. */
  function aideFiltrer() {
    const contenu = $("#aide-contenu");
    if (!contenu || !("pret" in contenu.dataset)) return;
    const saisie = $("#aide-q").value.trim();
    const mots = fold(saisie).split(/\s+/).filter(Boolean);
    const unites = $$("[data-u]", contenu);
    for (const u of unites) u.hidden = mots.length > 0 && !mots.every((mot) => fold(u.textContent).includes(mot));
    // Les blocs du plus profond au plus haut ; les groupes de commandes pliés s'ouvrent pour montrer ce qu'ils gardent.
    for (const g of $$("[data-g]", contenu).reverse()) g.hidden = mots.length > 0 && !$("[data-u]:not([hidden])", g);
    for (const d of $$("details[data-long]", contenu)) {
      d.open = mots.length > 0 && !d.hidden;
      $("summary > span", d).textContent = aideNombre($$("[data-u]:not([hidden])", d).length);
    }
    // Au téléphone les touches sont cachées : elles ne comptent pas.
    const tel = matchMedia("(max-width: 860px)").matches;
    const n = unites.filter((u) => !u.hidden && !(tel && u.closest(".ios-masque"))).length;
    $("[data-aide-rien]", contenu).hidden = !mots.length || n > 0;
    $("[data-aide-q]", contenu).textContent = saisie;
    // Le nombre de résultats s'annonce une fois la frappe posée.
    clearTimeout(aideAnnonce);
    const live = $("#aide-live");
    if (!mots.length) live.textContent = "";
    else aideAnnonce = setTimeout(() => (live.textContent = n ? `${n}\u00a0résultat${n > 1 ? "s" : ""}.` : "Rien trouvé."), 300);
  }

  // ------------------------------------------- Notes : retour, partage, épingle
  //
  // Téléphone : « < » d'une note (ou d'un dossier) est un vrai retour
  // d'historique quand la page d'avant est celle où il mène : le même geste
  // que le glissé du bord d'iOS (qui fait « précédent »), et la liste retrouve
  // son défilement. Sinon (page ouverte par un lien, rechargée), c'est le lien.
  let quittee = null; // la page que la dernière navigation de htmx a quittée
  document.addEventListener("htmx:beforeRequest", (event) => {
    if (event.detail.boosted) quittee = sansEspace(location.pathname) + location.search;
  });
  document.addEventListener("htmx:historyRestore", () => (quittee = null));
  document.addEventListener(
    "click",
    (event) => {
      const link = event.target instanceof Element && event.target.closest("a[data-retour]");
      if (!link || event.defaultPrevented || event.button !== 0 || quittee === null) return;
      if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      if (!matchMedia("(max-width: 860px)").matches) return;
      const to = new URL(link.href);
      // Un lien sans paramètres mène aussi à la page quittée si elle en avait (la colonne « Fait », le jour de l'agenda,
      // une recherche) ; dans la même page (un dossier et son parent), ils comptent.
      const vers = sansEspace(to.pathname);
      const meme = !to.search && vers !== sansEspace(location.pathname) ? quittee.split("?")[0] === vers : quittee === vers + to.search;
      // Aide : ouverte de partout, elle revient toujours d'où l'on vient.
      if (!meme && link.dataset.retour !== "precedent") return;
      // En capture : htmx suivrait sinon le lien avant nous.
      event.preventDefault();
      event.stopImmediatePropagation();
      retourGlisse();
      window.history.back(); // « history » est une fonction de la barre de commandes, plus haut
    },
    true,
  );

  // « Partager » : la feuille de partage du système, avec le titre et le
  // Markdown de la note.
  document.addEventListener("click", async (event) => {
    if (!(event.target instanceof Element) || !event.target.closest("[data-share]")) return;
    const title = nomDeLaNote();
    const text = $("#note-form textarea[name=body_md]")?.value || "";
    try {
      await navigator.share({ title, text });
    } catch {} // annulé : rien à dire
  });

  // « Épingler » de la feuille : la route répond par le bouton du bureau (caché
  // sur téléphone), qu'elle remplace ; le libellé de la feuille suit.
  document.addEventListener("htmx:afterSwap", (event) => {
    if (event.detail.target?.id !== "pin-btn") return;
    const on = $("#pin-btn")?.getAttribute("aria-pressed") === "true";
    const label = $("[data-pin-label]");
    if (label) label.textContent = on ? "Désépingler" : "Épingler";
    showToast(on ? "Note épinglée" : "Note désépinglée");
  });

  // ------------------------------------------------------ Rail du jour
  //
  // À droite des pages, sur ordinateur (templates/layout.html,
  // dashboard/_rail.html). Assez de place : il pousse la page, et le choix
  // (ouvert ou replié) est gardé sur le compte. Sinon il s'ouvre par-dessus la
  // page (.is-ouvert) et rien n'est enregistré. Les largeurs sont celles de
  // app.css.
  const rail = () => $("#rail");
  const railParDessus = () => !!rail()?.classList.contains("is-ouvert");

  /** Le rail a la place de pousser la page. */
  const railPousse = () =>
    matchMedia($("#app")?.hasAttribute("data-rail-large") ? "(min-width: 1440px)" : "(min-width: 1200px)").matches;

  function direRail() {
    if (!rail()) return; // page sans rail (Aide, connexion) : la largeur peut y changer aussi
    const pousse = railPousse();
    if (pousse) rail()?.classList.remove("is-ouvert");
    const ouvert = pousse ? $("#app").dataset.rail === "ouvert" : railParDessus();
    $("#rail-btn")?.setAttribute("aria-expanded", String(ouvert));
  }

  /** Ouvre ou replie le rail (le bouton, ou la touche J). */
  function basculerRail() {
    const app = $("#app");
    const bouton = $("#rail-btn");
    if (!bouton?.getClientRects().length) return;
    const dedans = rail().contains(document.activeElement);
    if (railPousse()) {
      const replie = app.dataset.rail === "ouvert";
      app.dataset.rail = replie ? "replie" : "ouvert";
      // Le focus était dans ce qui vient de se cacher.
      if (replie && dedans) bouton.focus();
      fetch("/settings/rail", {
        method: "POST",
        headers: { "X-CSRF-Token": JSON.parse(app.getAttribute("hx-headers"))["X-CSRF-Token"] },
        body: new URLSearchParams({ replie: replie ? "1" : "0" }),
      })
        .then((reponse) => reponse.ok || Promise.reject())
        .catch(() => showToast("Le choix n'a pas été enregistré", "error"));
    } else if (railParDessus()) {
      fermerRail();
    } else {
      rail().classList.add("is-ouvert");
      $("#rail-panneau")?.focus();
    }
    direRail();
  }

  /** Referme le rail ouvert par-dessus la page ; le focus revient au bouton s'il y était. */
  function fermerRail() {
    const dedans = rail().contains(document.activeElement);
    rail().classList.remove("is-ouvert");
    if (dedans) $("#rail-btn").focus();
    direRail();
  }

  document.addEventListener("click", (event) => {
    if (event.target instanceof Element && event.target.closest("#rail-btn")) basculerRail();
  });
  document.addEventListener("pointerdown", (event) => {
    if (railParDessus() && !rail().contains(event.target)) fermerRail();
  });
  for (const largeur of [1200, 1440]) matchMedia(`(min-width: ${largeur}px)`).addEventListener("change", direRail);

  // À la souris, la bande repliée s'ouvre au survol (0,3 s) et se referme
  // après (0,4 s) ; jamais bouton enfoncé, on glisse peut-être quelque chose.
  let survolRail = 0;
  function initRail() {
    clearTimeout(survolRail);
    const r = rail();
    if (!r) return;
    direRail();
    r.addEventListener("pointerenter", (event) => {
      clearTimeout(survolRail);
      // Le panneau pas encore chargé n'est pas un rail replié.
      const replie = !(railPousse() && $("#app").dataset.rail === "ouvert") && !$("#rail-panneau")?.getClientRects().length;
      if (event.pointerType !== "mouse" || event.buttons || !replie) return;
      survolRail = setTimeout(() => {
        r.classList.add("is-ouvert");
        $("#rail-btn").setAttribute("aria-expanded", "true");
      }, 300);
    });
    r.addEventListener("pointerleave", () => {
      clearTimeout(survolRail);
      if (!railParDessus() || r.contains(document.activeElement)) return;
      survolRail = setTimeout(fermerRail, 400);
    });
  }

  // Dernier essai de rechargement : gardé ici, la réponse remplace le corps du rail.
  let railRelu = 0;

  /** Fait avancer l'heure du rail ; au début et à la fin du cours en tête, recharge le tout. */
  function avancerRail() {
    const corps = $("#rail-corps[data-recharge]");
    if (!corps?.getClientRects().length) return;
    const now = Date.now() / 1000;
    const fil = $("[data-rail-fil]", corps);
    if (fil) {
      const { debut, fin } = fil.dataset;
      const part = `${(Math.min(1, Math.max(0, (now - debut) / (fin - debut))) * 100).toFixed(1)}%`;
      $(".rail-fil-fait", fil).setAttribute("width", part);
      $("svg", fil).setAttribute("x", part);
    }
    // Pas sous le focus : on y lit ou on y coche. Hors ligne, ou horloge en avance, nouvel essai dans cinq minutes.
    if (now >= Number(corps.dataset.recharge) && now >= railRelu + 300 && !corps.contains(document.activeElement)) {
      railRelu = now;
      window.htmx?.trigger("#rail-maj", "rail:maj");
    }
  }

  // Le rail se recharge seul : une erreur ne remplace pas son contenu, et une session finie ne quitte pas la note ouverte.
  document.addEventListener("htmx:beforeOnLoad", (event) => {
    if (event.target.id === "rail-maj" && event.detail.xhr.status !== 200) event.preventDefault();
  });

  // Une tâche peut être à la fois dans le rail et dans le widget « Tâches du jour » : l'un change, l'autre suit.
  document.addEventListener("htmx:afterRequest", (event) => {
    const { target, successful, requestConfig } = event.detail;
    if (!successful || requestConfig.verb === "get") return;
    if (target.id === "w-tasks" && rail()?.getClientRects().length) window.htmx.trigger("#rail-maj", "rail:maj");
    if (target.id === "rail-taches" && $("#w-tasks")) window.htmx.ajax("GET", "/widgets/tasks", { source: "#w-tasks", target: "#w-tasks", swap: "outerHTML" });
  });

  // ----------------------------------------------------------- Clavier

  /** Vrai si la frappe est destinée à un champ de saisie. */
  function isTyping(event) {
    const el = event.composedPath()[0];
    if (!(el instanceof Element)) return false;
    return el.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName);
  }

  // « G » attend une seconde lettre, celle du `key` de l'outil (src/registry.rs).
  let pendingG = 0;

  function go(key) {
    $(`[data-key="${key}"]`)?.click();
  }

  /** Dans l'aide ouverte, la touche pressée éclaire sa capsule (CSS : aide-touche). Sans défilement, sans rien lancer. */
  function allumer(touche) {
    const lettre = touche.toUpperCase();
    for (const kbd of $$("#aide kbd")) {
      if (kbd.textContent.trim() !== lettre || !kbd.getClientRects().length) continue;
      kbd.removeAttribute("data-presse");
      void kbd.offsetWidth; // l'animation repart si la touche revient vite
      kbd.setAttribute("data-presse", "");
      setTimeout(() => kbd.removeAttribute("data-presse"), 400);
    }
  }

  document.addEventListener("keydown", (event) => {
    if (bar()?.open) return cmdKey(event);

    // L'aide ouverte : « ? » la ferme, sauf dans son champ de recherche ; Échap la ferme déjà (fenêtre modale).
    if (aide()?.open) {
      if (event.key === "?" && !isTyping(event) && !event.ctrlKey && !event.metaKey && !event.altKey) {
        event.preventDefault();
        aide().close();
      } else if (event.key.length === 1 && !isTyping(event) && !event.ctrlKey && !event.metaKey && !event.altKey) allumer(event.key);
      return;
    }

    if (event.key === "Escape") {
      $$("details.menu[open]").forEach((menu) => {
        // Le focus était dans le menu : il revient au bouton qui l'a ouvert.
        if (menu.contains(document.activeElement)) menu.querySelector("summary")?.focus();
        menu.open = false;
      });
      // Échap sort du champ en cours (l'éditeur de notes compris), pour que
      // « / » ouvre ensuite la barre. Sauf si le champ s'en est
      // déjà servi (fermer une liste, réduire une sélection…) ou s'il est
      // dans une fenêtre ou un menu, que la touche referme.
      const el = event.composedPath()[0];
      if (isTyping(event) && !event.defaultPrevented && !el.closest("dialog, [popover]")) el.blur();
      if (railParDessus() && !$("dialog[open], [popover]:popover-open")) fermerRail();
      return;
    }

    // Raccourcis : jamais pendant une saisie, avec Ctrl, Cmd ou Alt, ni sous une fenêtre ou un menu ouvert.
    if (event.ctrlKey || event.metaKey || event.altKey || isTyping(event) || $("dialog[open], [popover]:popover-open")) return;

    // « / » ouvre la barre, pour chercher.
    if (event.key === "/") {
      event.preventDefault();
      return askBar();
    }

    const key = event.key.toLowerCase();
    if (pendingG && Date.now() - pendingG < 1000 && ["d", "t", "n", "f", "c", "o"].includes(key)) {
      pendingG = 0;
      event.preventDefault();
      return go(`g ${key}`);
    }
    pendingG = 0;

    if (key === "g") {
      pendingG = Date.now();
    } else if (key === "n" && !location.pathname.startsWith("/settings")) {
      event.preventDefault();
      go("n");
    } else if (key === "?") {
      go("?"); // le lien caché de layout.html : il ouvre la fenêtre d'aide
    } else if (key === "j") {
      basculerRail();
    }
  });

  // ------------------------------------------------------------- Menus
  //
  // Menus de l'app (attribut popover, ouverts par popovertarget) : affichés
  // par-dessus la page, jamais coupés par un widget, fermés au clic dehors ou
  // par Échap. On les place sous leur bouton, aligné à droite, ou au-dessus
  // s'ils dépasseraient du bas de l'écran. La position passe par une feuille
  // construite (pas de style en ligne, voir la CSP).
  const menuSheet = new CSSStyleSheet();
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, menuSheet];

  /** Facteur de zoom de l'app (taille de l'interface). */
  const zoom = () => parseFloat(getComputedStyle($("#app") || document.body).getPropertyValue("--zoom")) || 1;

  /** Bouton qui ouvre ce menu. Ouvert depuis un autre menu (« Renommer » du
   *  menu « … »), qui se ferme alors, il se place sous le bouton de ce menu. */
  const openers = new Map();
  const opener = (id) => {
    const last = openers.get(id);
    return last?.isConnected ? last : $(`[popovertarget="${CSS.escape(id)}"]`);
  };
  // Un même menu peut servir à plusieurs boutons (« … » des notes) : le dernier cliqué est le bon.
  document.addEventListener(
    "click",
    (event) => {
      const button = event.target instanceof Element && event.target.closest("[popovertarget]");
      if (button) openers.set(button.getAttribute("popovertarget"), button);
    },
    true,
  );

  function menuOpener(menu) {
    const own = opener(menu.id);
    const parent = own?.closest(".pop-menu");
    return (parent && opener(parent.id)) || own;
  }

  // Menu « … » des notes : un seul pour toute la liste. Le clic sur le bouton
  // d'une ligne y met l'identifiant de la note et l'état de son épingle ; ses
  // formulaires gardent les adresses d'avant (/notes/N/pin, /notes/N/delete).
  document.addEventListener(
    "click",
    (event) => {
      const target = event.target instanceof Element ? event.target : null;
      const more = target?.closest("[data-note]");
      const menu = $("#pm-actions-note");
      if (more && menu && more !== menu) {
        const ligne = more.closest("li");
        const pinned = ligne?.hasAttribute("data-pin");
        // En lecture seule pour ce compte : rien que la copie. À lui de choisir : le réglage (src/verrou.rs).
        const ferme = !!ligne?.hasAttribute("data-ferme");
        const seule = ligne?.dataset.seule;
        // À un autre membre du groupe : ni supprimée, ni effacée par ce compte.
        const garde = ferme || (!!ligne?.hasAttribute("data-groupe") && !seule);
        menu.dataset.note = more.dataset.note;
        for (const form of menu.querySelectorAll("form[data-act]")) {
          // htmx lit l'action d'un formulaire boosté au chargement : seul formaction, lu à l'envoi, change la cible.
          form.querySelector("button[type=submit]").setAttribute("formaction", `/notes/${more.dataset.note}/${form.dataset.act}`);
          if (form.dataset.act === "copier") form.hidden = !ferme;
          else form.hidden = (form.dataset.act === "delete" ? garde : ferme) || (form.dataset.act === "pin" && form.hasAttribute("data-on") !== pinned);
          // La question ne vaut que pour une note partagée : sa suppression touche les autres.
          if (form.dataset.question) form.setAttribute("hx-confirm", ligne?.hasAttribute("data-groupe") ? form.dataset.question : "unset");
          if (form.dataset.seule) form.querySelector("button[type=submit]").toggleAttribute("aria-current", false);
        }
        menu.querySelector("[data-note-move]").hidden = ferme;
        menu.querySelector(":scope > .pop-sep").hidden = garde;
        menu.querySelector("[data-verrou]").hidden = !seule;
        if (seule) menu.querySelector(`[data-seule="${seule}"] button`).setAttribute("aria-current", "true");
      }
      const move = target?.closest("[data-note-move]");
      if (move && menu?.dataset.note) {
        window.htmx?.ajax("GET", move.dataset.noteMove + menu.dataset.note, { source: move, target: "#picker-body", swap: "innerHTML" });
      }
    },
    true,
  );

  function placeMenu(menu, above) {
    const opener = menuOpener(menu);
    if (!opener) return;
    const z = zoom();
    const r = opener.getBoundingClientRect();
    const right = Math.max(8, innerWidth - r.right) / z;
    const top = above ? (r.top - 4 - menu.getBoundingClientRect().height) / z : (r.bottom + 4) / z;
    menuSheet.replaceSync(`#${CSS.escape(menu.id)} { top: ${Math.max(8 / z, top)}px; ${"gauche" in menu.dataset ? `left: ${r.left / z}px; right: auto` : `right: ${right}px`}; }`);
  }

  // Ces événements ne remontent pas : on les écoute à la capture.
  document.addEventListener(
    "beforetoggle",
    (event) => {
      const menu = event.target;
      if (menu instanceof HTMLElement && menu.matches(".pop-menu") && event.newState === "open") {
        placeMenu(menu, false);
      }
    },
    true,
  );
  document.addEventListener(
    "toggle",
    (event) => {
      const menu = event.target;
      if (!(menu instanceof HTMLElement) || !menu.matches(".pop-menu") || event.newState !== "open") return;
      if (menu.getBoundingClientRect().bottom > innerHeight - 8) placeMenu(menu, true);
      // Au clavier, le premier choix (ou le champ à remplir) prend le focus ;
      // un nom à changer est sélectionné, prêt à être retapé.
      // Sauf s'il est déjà dedans : « toggle » arrive après l'ouverture, plus tard encore sur un appareil lent.
      if (menu.contains(document.activeElement)) return;
      const first = menu.querySelector('button:not([disabled]), a[href], input:not([type="hidden"]), select');
      first?.focus({ preventScroll: true });
      if (first instanceof HTMLInputElement && first.type === "text") first.select();
    },
    true,
  );

  // Un choix de menu qui ouvre une autre fenêtre (sous-menu, « Ranger »,
  // avertissement) ferme d'abord son menu : la nouvelle fenêtre le remplace,
  // au lieu de s'empiler dessus. Ce clic passe avant l'ouverture.
  document.addEventListener("click", (event) => {
    const opener = event.target instanceof Element && event.target.closest("[popovertarget]");
    const menu = opener?.closest(".pop-menu");
    if (menu && opener.getAttribute("popovertarget") !== menu.id) menu.hidePopover();
  });

  // ------------------------------------------------ Télécharger une note
  //
  // Le serveur exporte la version enregistrée de la note (Markdown ou PDF,
  // src/notes/export.rs). Des modifications pas encore parties ? On les
  // envoie (Ctrl+S du mode classique ; en direct, elles partent seules en une
  // seconde) et on attend « Enregistré », 4 secondes au plus, avant de
  // télécharger. Le Markdown est un lien ; le PDF, un formulaire (taille du
  // texte, titres gardés avec leur texte), qui prend quelques secondes : un
  // message le dit.
  document.addEventListener("click", (event) => {
    const link = event.target instanceof Element && event.target.closest("a[data-note-export]");
    if (!link || event.defaultPrevented || event.button !== 0) return;
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    exportNote(link.href, link);
  });

  document.addEventListener("submit", (event) => {
    const form = event.target;
    if (!(form instanceof HTMLFormElement) || !form.matches("form[data-note-export]")) return;
    event.preventDefault();
    const query = new URLSearchParams(new FormData(form)).toString();
    exportNote(`${form.action}?${query}`, form);
  });

  function exportNote(url, from) {
    from.closest(".pop-menu")?.hidePopover();
    from.closest("dialog.sheet")?.close();
    const status = $("#save-status");
    const form = $("#note-form");
    const pending = () => ["dirty", "saving"].includes(status?.dataset.state);
    if (status?.dataset.state === "dirty" && form && window.htmx) window.htmx.trigger(form, "flush");
    const asked = Date.now();
    const go = () => {
      if (pending() && Date.now() - asked < 4000) {
        setTimeout(go, 150);
        return;
      }
      if (from.dataset.noteExport === "pdf") {
        showToast("PDF en préparation : le téléchargement démarre dans quelques secondes");
      }
      window.location.assign(url);
    };
    go();
  }

  // « Générer l'audit » depuis l'éditeur d'une note d'audit (1Life,
  // templates/onelife/_generate.html) : l'IA lit la version enregistrée des
  // notes. Comme pour un téléchargement, les modifications en attente partent
  // d'abord ; le formulaire repart ensuite, par htmx. L'écouteur est posé en
  // capture, pour passer avant celui de htmx.
  document.addEventListener(
    "submit",
    (event) => {
      const form = event.target;
      if (!(form instanceof HTMLFormElement) || !form.matches("form[data-note-flush]")) return;
      const status = $("#save-status");
      const note = $("#note-form");
      const pending = () => ["dirty", "saving"].includes(status?.dataset.state);
      if (form.dataset.flushed || !pending()) {
        delete form.dataset.flushed;
        return;
      }
      event.preventDefault();
      event.stopImmediatePropagation();
      if (status.dataset.state === "dirty" && note && window.htmx) window.htmx.trigger(note, "flush");
      const asked = Date.now();
      const go = () => {
        if (pending() && Date.now() - asked < 4000) {
          setTimeout(go, 150);
          return;
        }
        form.dataset.flushed = "1";
        form.requestSubmit();
      };
      go();
    },
    true,
  );

  /** Le titre de la note ouverte, ou le nom que les listes lui donnent sans titre (frontend/editor.js). */
  function nomDeLaNote() {
    const titre = $("#note-form [name=title]");
    return titre ? titre.value.trim() || titre.dataset.nom : "";
  }

  /** Message passager, comme le message flash d'après une redirection. `action` : un bouton, le temps de l'atteindre. */
  function showToast(text, kind = "ok", action = null) {
    const toast = document.createElement("p");
    toast.className = `toast toast-${kind}`;
    toast.setAttribute("role", "status");
    toast.textContent = text;
    if (action) toast.append(" ", action);
    ($("#main") || document.body).append(toast);
    const delay = kind === "error" || action ? 8000 : 4000;
    setTimeout(() => toast.classList.add("is-leaving"), delay);
    setTimeout(() => toast.remove(), delay + 300);
  }

  // Une note neuve vient de se fermer (frontend/editor/neuve.js) : ce qu'elle est devenue. Elle a son message ici, sur
  // la page suivante, et sa ligne y prend le focus.
  document.addEventListener("dashu:fermee", ({ detail: { texte, effacee, ranger, adresse } }) => {
    const liens = $$("#main a[href]").filter((a) => new URL(a.href).pathname.endsWith(adresse));
    if (effacee) {
      // Retour du navigateur : la page a pu être demandée avant l'effacement.
      for (const lien of liens) lien.closest("li")?.remove();
      window.htmx?.trigger(document.body, "files-changed");
      // #main : l'arrivée sur la page a pu y poser le focus juste avant.
    } else if ([document.body, $("#main")].includes(document.activeElement)) liens[0]?.focus({ preventScroll: true });
    let bouton = null;
    if (ranger) {
      bouton = document.createElement("button");
      bouton.type = "button";
      bouton.className = "toast-lien";
      bouton.textContent = "Déplacer vers…";
      bouton.dataset.picker = "";
      bouton.setAttribute("popovertarget", "picker");
      bouton.setAttribute("hx-get", `/destinations?note=${adresse.split("/").pop()}&next=${encodeURIComponent(currentPage())}`);
      bouton.setAttribute("hx-target", "#picker-body");
      bouton.setAttribute("hx-swap", "innerHTML");
    }
    showToast(texte, "ok", bouton);
    if (bouton) window.htmx?.process(bouton);
  });

  // Une tâche vient d'être cochée (en-tête X-Coche) : ce que ça a fait, et « Annuler », qui la décoche.
  document.addEventListener("htmx:afterRequest", ({ detail: { xhr, target, requestConfig } }) => {
    const dit = xhr?.getResponseHeader("X-Coche");
    if (!dit || !target?.id) return;
    $(".toast[data-coche]")?.remove();
    const bouton = document.createElement("button");
    bouton.type = "button";
    bouton.className = "toast-lien";
    bouton.textContent = "Annuler";
    bouton.addEventListener("click", () => {
      bouton.closest(".toast").remove();
      window.htmx.ajax("POST", requestConfig.path, { target: `#${target.id}`, swap: "outerHTML" });
    });
    showToast(decodeURIComponent(dit.replaceAll("+", " ")), "ok", bouton);
    bouton.closest(".toast").dataset.coche = "";
  });

  // L'espace choisi dans un formulaire : qui verra ce qu'on y met.
  document.addEventListener("change", ({ target }) => {
    const dit = target.selectedOptions?.[0]?.dataset.vu;
    const ligne = dit && target.form?.querySelector("[data-vu-par]");
    if (ligne) ligne.textContent = dit;
  });

  // Les scripts d'une page (tasks.js) passent par cet événement pour dire une erreur.
  document.addEventListener("dashu:message", (event) => showToast(event.detail));
  document.addEventListener("dashu:erreur", (event) => showToast(event.detail, "error"));

  // Formulaire refusé (« Un paquet porte déjà ce nom… ») : le serveur répond par
  // la page d'erreur. On n'en garde que le message : la page et la saisie restent.
  document.addEventListener("htmx:beforeSwap", (event) => {
    const { xhr, requestConfig } = event.detail;
    // 423 : en lecture seule (src/verrou.rs), refusé aussi à un bouton qui n'attend qu'un morceau de page.
    const ferme = xhr.status === 423;
    if (!ferme && (requestConfig?.verb !== "post" || ![400, 413].includes(xhr.status))) return;
    const refus = new DOMParser().parseFromString(xhr.responseText, "text/html").querySelector(ferme ? ".error-card > .muted, .frag-error" : ".error-card > .muted");
    if (!refus) return;
    event.detail.shouldSwap = false;
    showToast(refus.textContent, "error");
  });

  // ------------------------------------------------ Retour à la bonne place
  //
  // La page d'un fichier revient là où on l'a ouverte (un dossier, une
  // recherche, un tag, la racine de Perso, le dashboard, une note) : on lui
  // passe l'adresse de la page quittée, espace compris, dans le paramètre
  // « depuis » (src/files/mod.rs, view). Son lien de retour (data-retour) y
  // ramène.
  // Même chose pour une note (src/notes/mod.rs, edit_page).
  const FILE_PAGE = /^(\/e\/[a-z0-9-]+)?\/(files|notes)\/\d+$/;
  const SPACE_PREFIX = /^\/e\/[a-z0-9-]+(\/|$)/;

  /** Adresse de la page affichée, avec l'espace de l'onglet. */
  function currentPage() {
    const page = location.pathname + location.search;
    if (SPACE_PREFIX.test(location.pathname)) return page;
    let tab = "";
    try {
      tab = JSON.parse($("#app")?.getAttribute("hx-headers") || "{}")["X-Espace"] || "";
    } catch {}
    return tab ? `/e/${tab}${page}` : page;
  }

  /** L'adresse demandée par ce formulaire « Note rapide » (menu, touche N, téléphone) : dans le dossier de Fichiers
   *  ouvert, avec la page où revenir. */
  function noteRapide(form) {
    const ici = $("[data-note-ici]") || form;
    const url = new URL(ici.getAttribute("action"), location.origin);
    if (!location.pathname.endsWith("/notes/new")) url.searchParams.set("depuis", currentPage());
    return url.pathname + url.search;
  }

  // La touche N juste après un changement de page : htmx n'a pas encore vu le formulaire, qui partirait sans son jeton.
  document.addEventListener("submit", (event) => event.target.matches("[data-note-rapide]") && window.htmx?.process(event.target), true);

  document.addEventListener("htmx:configRequest", (event) => {
    const detail = event.detail;
    const note = detail.elt.matches("[data-note-rapide]");
    if (note) detail.path = noteRapide(detail.elt);
    // Un réseau qui ne répond plus n'échoue jamais de lui-même : on le dit au bout de 10 secondes (« htmx:timeout »).
    if (note || /\/notes\/new$/.test(detail.path)) detail.timeout = 10_000;
    if (detail.verb !== "get") return;
    const url = new URL(detail.path, location.origin);
    if (FILE_PAGE.test(url.pathname) && !url.searchParams.has("depuis")) {
      detail.parameters.depuis = currentPage();
    }
  });

  // En revenant sur une page, par ce lien ou par le retour du navigateur, on
  // retrouve le même défilement : htmx ne garde pas de copie des pages
  // (historyCacheSize à 0 dans base.html), il les redemande et les montre en
  // haut. La position de chaque page quittée est notée pour l'onglet
  // (sessionStorage), les 30 dernières.
  const SCROLLS = "dashu:defilement";
  const RETURNING = "dashu:retour";

  function readScrolls() {
    try {
      return JSON.parse(sessionStorage.getItem(SCROLLS) || "{}");
    } catch {
      return {};
    }
  }

  const lastScroll = () => readScrolls()[location.pathname + location.search];

  function restoreScroll() {
    const y = lastScroll();
    if (y > 0) requestAnimationFrame(() => scrollTo(0, y));
  }

  document.addEventListener("htmx:beforeRequest", (event) => {
    if (!event.detail.boosted) return;
    try {
      const scrolls = readScrolls();
      const page = location.pathname + location.search;
      delete scrolls[page];
      scrolls[page] = scrollY;
      const pages = Object.keys(scrolls);
      if (pages.length > 30) delete scrolls[pages[0]];
      sessionStorage.setItem(SCROLLS, JSON.stringify(scrolls));
    } catch {}
  });
  document.addEventListener("click", (event) => {
    if (!(event.target instanceof Element) || !event.target.closest("a[data-retour]")) return;
    try {
      sessionStorage.setItem(RETURNING, "1");
    } catch {}
  });
  document.addEventListener("htmx:afterSettle", (event) => {
    // Seulement à l'arrivée sur la nouvelle page (pas un fragment qui se
    // recharge entre-temps, comme le suivi des conversions).
    if (!event.detail.boosted) return;
    try {
      if (sessionStorage.getItem(RETURNING) !== "1") return;
      sessionStorage.removeItem(RETURNING);
    } catch {
      return;
    }
    restoreScroll();
  });
  // Tout de suite, sans attendre une image : le glissement du retour (retourGlisse, verre.js)
  // photographie la page dès la fin de cet événement.
  document.addEventListener("htmx:historyRestore", () => {
    const y = lastScroll();
    if (y !== undefined) scrollTo(0, y);
  });

  // Fenêtre « Ranger » (#picker, layout.html) : un bouton data-picker l'ouvre
  // (popovertarget) et y charge les choix de son élément (hx-get), ou les
  // membres de l'espace ouvert. Son contenu arrivé, le premier champ
  // d'« Inviter » ou le premier choix possible prend le focus ; fermée, elle se vide, pour
  // ne jamais montrer les choix d'un autre élément pendant le chargement
  // suivant.
  document.addEventListener("htmx:afterSwap", (event) => {
    if (event.detail.target?.id !== "picker-body") return;
    const choice = $("#picker-body :is([name=nom], [name=membre])") || $("#picker-body .dest:not([disabled])");
    choice?.focus({ preventScroll: true });
    choice?.scrollIntoView({ block: "nearest" });
  });
  document.addEventListener(
    "toggle",
    (event) => {
      if (event.target?.id !== "picker" || event.newState !== "closed") return;
      const waiting = document.createElement("p");
      waiting.className = "muted";
      waiting.setAttribute("role", "status");
      waiting.textContent = "Chargement…";
      $("#picker-body")?.replaceChildren(waiting);
    },
    true,
  );

  // « Copier » (lien de partage d'un fichier) : le texte du champ nommé par
  // data-copy part dans le presse-papiers ; sans lui, le champ est sélectionné.
  document.addEventListener("click", async (event) => {
    const button = event.target instanceof Element && event.target.closest("[data-copy]");
    const field = button && document.getElementById(button.dataset.copy);
    if (!field) return;
    try {
      await navigator.clipboard.writeText(field.value);
      button.textContent = "Copié";
    } catch {
      field.select();
    }
  });

  // « Coller » (lien d'un agenda) : le presse-papiers va dans le champ nommé par
  // data-coller, et le formulaire part. Refusé ou vide : le champ prend la main.
  function collerPage() {
    if (navigator.clipboard?.readText) $$("[data-coller]").forEach((b) => (b.hidden = false));
  }
  document.addEventListener("DOMContentLoaded", collerPage);
  document.addEventListener("htmx:afterSettle", collerPage);
  document.addEventListener("click", async (event) => {
    const button = event.target instanceof Element && event.target.closest("[data-coller]");
    const field = button && button.form.elements[button.dataset.coller];
    if (!field) return;
    const texte = await navigator.clipboard.readText().catch(() => "");
    if (!texte.trim()) return field.focus();
    field.value = texte.trim();
    button.form.requestSubmit();
  });

  // Choix d'un espace dans un formulaire (ajout d'une tâche) : la valeur et
  // le nom passent sur le bouton qui a ouvert le menu.
  document.addEventListener("click", (event) => {
    const choice = event.target instanceof Element && event.target.closest("[data-set-space]");
    if (!choice) return;
    const form = choice.closest("form");
    const menu = choice.closest(".pop-menu");
    const value = form?.querySelector("[data-space-value]");
    const button = form?.querySelector("[data-space-button]");
    if (!value || !button) return;
    value.value = choice.dataset.setSpace;
    button.dataset.accent = choice.dataset.color;
    button.setAttribute("aria-label", `Espace de la tâche : ${choice.dataset.name}`);
    const label = button.querySelector("[data-space-label]");
    if (label) label.textContent = choice.dataset.name;
    menu?.hidePopover();
    form.querySelector("input[name=title]")?.focus();
  });

  // Formulaire d'un événement : la fin suit le début, à la même durée, jusqu'à ce qu'on la choisisse soi-même. Au plus
  // tard dans la journée, de 5 en 5 minutes comme le champ : 23:59 serait refusé à l'envoi.
  document.addEventListener("input", (event) => {
    const { form, name } = event.target;
    if (!form?.matches?.(".event-form") || !["start", "end"].includes(name)) return;
    const { start, end } = form.elements;
    if (name === "end") return void (end.dataset.choisie = "");
    const minutes = (heure) => Number(heure.slice(0, 2)) * 60 + Number(heure.slice(3, 5));
    const duree = minutes(end.defaultValue) - minutes(start.defaultValue);
    if ("choisie" in end.dataset || !start.value || !(duree > 0)) return;
    let fin = minutes(start.value) + duree;
    while (fin > 23 * 60 + 59) fin -= 5;
    end.value = [Math.floor(fin / 60), fin % 60].map((n) => String(n).padStart(2, "0")).join(":");
  });

  // ------------------------------------------------- Photo de profil

  // Réglages : la photo choisie est recadrée au carré et réduite à 256 px
  // ici même (canvas), puis envoyée en JPEG. Le serveur ne reçoit qu'une
  // petite image, qu'il relit et réenregistre (src/settings/profile.rs).
  document.addEventListener("change", async (event) => {
    const input = event.target.closest?.("[data-avatar-input]");
    const file = input?.files?.[0];
    if (!file) return;
    const status = $("[data-avatar-status]");
    const say = (text) => {
      if (status) status.textContent = text;
    };
    say("Envoi de la photo…");
    try {
      const bitmap = await createImageBitmap(file);
      const side = Math.min(bitmap.width, bitmap.height);
      const canvas = document.createElement("canvas");
      canvas.width = canvas.height = 256;
      canvas
        .getContext("2d")
        .drawImage(bitmap, (bitmap.width - side) / 2, (bitmap.height - side) / 2, side, side, 0, 0, 256, 256);
      const jpeg = await new Promise((resolve) => canvas.toBlob(resolve, "image/jpeg", 0.9));
      if (!jpeg) throw new Error("canvas");
      const token = JSON.parse($("#app").getAttribute("hx-headers"))["X-CSRF-Token"];
      const response = await fetch("/settings/avatar", {
        method: "POST",
        headers: { "X-CSRF-Token": token, "Content-Type": "image/jpeg" },
        body: jpeg,
      });
      if (!response.ok) throw new Error(String(response.status));
      // Dans la fenêtre de profil, la page reste ouverte (les champs déjà
      // remplis ne se perdent pas) : l'aperçu change seul.
      const preview = input.closest("[data-profil]")?.querySelector(".avatar");
      if (preview) {
        const img = document.createElement("img");
        img.src = canvas.toDataURL("image/jpeg", 0.9);
        img.alt = "";
        img.width = img.height = 72;
        preview.replaceChildren(img);
        say("Photo enregistrée.");
        return;
      }
      // La page se recharge : la nouvelle photo apparaît partout, avec le message.
      window.location.reload();
    } catch {
      say("Cette image n'a pas pu être lue. Essaie une photo JPEG ou PNG.");
      input.value = "";
    }
  });

  // ------------------------------------------- Fenêtre de profil

  // Première connexion (src/profil.rs) : le serveur la livre `open`, pour que
  // le formulaire marche sans JavaScript. Ici elle devient modale, sans croix
  // ni Échap : le nom d'utilisateur est obligatoire.
  function profilPage() {
    const dialog = $("dialog[data-profil]");
    if (!dialog || dialog.matches(":modal")) return;
    dialog.addEventListener("cancel", (event) => event.preventDefault());
    dialog.close();
    dialog.showModal();
  }
  // « Retirer » : le même formulaire part vers la suppression, qui rend la
  // fenêtre avec ce qui était tapé (un bouton d'envoi avant « Continuer »
  // deviendrait celui d'Entrée, d'où `type="button"`).
  document.addEventListener("click", (event) => {
    const button = event.target instanceof Element && event.target.closest("[data-profil-retirer]");
    if (!button?.form) return;
    button.form.action = "/profil/photo/retirer";
    button.form.requestSubmit();
  });
  document.addEventListener("DOMContentLoaded", profilPage);
  document.addEventListener("htmx:afterSettle", (event) => {
    if (event.detail.target === document.body) profilPage();
  });
  document.addEventListener("htmx:historyRestore", profilPage);

  // ------------------------------------------- Fenêtre d'une annonce

  // Une annonce à lire (annonces/_fenetre.html) s'ouvre une fois par ouverture
  // de Survol : cette liste vit autant que la page, que htmx ne recharge pas.
  const annoncesMontrees = new Set();
  function annoncePage() {
    const dialog = $$("dialog[data-annonce]").find((d) => !annoncesMontrees.has(d.dataset.annonce));
    if (!dialog || $("dialog:modal")) return;
    // Après l'écran de lancement et la visite guidée.
    const devant = $$("[data-splash], [data-tour]").some((el) => getComputedStyle(el).display !== "none");
    if (devant) return void setTimeout(annoncePage, 300);
    annoncesMontrees.add(dialog.dataset.annonce);
    dialog.showModal();
    jouer(dialog.dataset.animation);
  }
  document.addEventListener("click", (event) => {
    if (event.target instanceof Element) event.target.closest("[data-annonce-fermer]")?.closest("dialog").close();
  });
  document.addEventListener("DOMContentLoaded", annoncePage);
  document.addEventListener("htmx:afterSettle", (event) => {
    if (event.detail.target === document.body) annoncePage();
  });

  // ------------------------------------------ Notifications (Réglages)

  // Réglages › Notifications (src/push) : abonner cet appareil. Le
  // navigateur demande la permission, obtient une adresse auprès du service
  // de notification de son système, et l'envoie au serveur avec ses clés.
  // Les notifications arrivent au service worker (/sw.js).
  const pushSupported = () =>
    "serviceWorker" in navigator && "PushManager" in window && "Notification" in window;

  const pushJeton = () => JSON.parse($("#app")?.getAttribute("hx-headers") || "{}")["X-CSRF-Token"];

  const pushPost = (path, body) =>
    fetch(path, {
      method: "POST",
      headers: {
        "X-CSRF-Token": pushJeton(),
        "Content-Type": "application/json",
      },
      body: JSON.stringify(body),
    });

  // Clé publique VAPID (base64url) en octets, pour `applicationServerKey`.
  const keyBytes = (b64) => {
    const s = b64.replace(/-/g, "+").replace(/_/g, "/");
    const raw = atob(s + "=".repeat((4 - (s.length % 4)) % 4));
    return Uint8Array.from(raw, (c) => c.charCodeAt(0));
  };

  // Le serveur oublie l'abonnement avec la session : à la première page d'une nouvelle connexion du même
  // compte, il est renvoyé (frontend/js/notifications.js). Un seul essai par connexion.
  const PUSH_MARQUE = "survol.notifications";
  let pushEssaye;

  async function pushEnvoyer(subscription) {
    const nouvelle = marque($("#app").dataset.compte, pushJeton());
    const response = await pushPost("/settings/notifications/abonnement", subscription.toJSON());
    try {
      if (response.ok) localStorage.setItem(PUSH_MARQUE, nouvelle);
    } catch {}
    return response;
  }

  async function pushRelier() {
    const jeton = pushJeton();
    if (partagee() || pushEssaye === jeton || !pushSupported() || Notification.permission !== "granted") return;
    try {
      if (!aRelier(localStorage.getItem(PUSH_MARQUE), $("#app")?.dataset.compte, jeton)) return;
      pushEssaye = jeton;
      const registration = await navigator.serviceWorker.getRegistration("/");
      const subscription = registration && (await registration.pushManager.getSubscription());
      if (subscription) await pushEnvoyer(subscription);
    } catch {}
  }

  /** Demande la permission, puis abonne cet appareil. `false` : permission refusée. */
  async function pushActiver(cle) {
    // La permission d'abord, directement dans le geste (exigé par iOS).
    if ((await Notification.requestPermission()) !== "granted") return false;
    const registration = await navigator.serviceWorker.register("/sw.js", { scope: "/" });
    await navigator.serviceWorker.ready;
    // Un ancien abonnement (autre clé du serveur) gênerait le nouveau.
    const old = await registration.pushManager.getSubscription();
    if (old) await old.unsubscribe();
    const subscription = await registration.pushManager.subscribe({
      userVisibleOnly: true,
      applicationServerKey: keyBytes(cle),
    });
    const response = await pushEnvoyer(subscription);
    if (!response.ok) {
      await subscription.unsubscribe();
      throw new Error(response.status === 400 ? await response.text() : "réessaie.");
    }
    return true;
  }

  // ---- Rappel avant un cours (templates/calendar/source.html) : éteint tant que la personne ne l'a pas
  // allumé, montré seulement là où il marche. Sur iPhone, les notifications n'existent que dans l'app posée.
  async function pushAbonnement() {
    if (Notification.permission !== "granted") return null;
    const registration = await navigator.serviceWorker.getRegistration("/");
    return registration ? registration.pushManager.getSubscription() : null;
  }

  async function rappelPage() {
    const box = $("[data-rappel]");
    if (!box || partagee()) return;
    if (/iPhone|iPod/.test(navigator.userAgent) && !standalone) {
      $("[data-rappel-iphone]").hidden = false;
      return;
    }
    if (!pushSupported() || Notification.permission === "denied") return;
    const abonne = await pushAbonnement().catch(() => null);
    $("input", box).checked = box.dataset.actif === "true" && !!abonne;
    box.hidden = false;
  }

  document.addEventListener("change", async (event) => {
    const box = event.target.closest?.("[data-rappel]");
    if (!box) return;
    const bouton = event.target;
    const etat = $("[data-rappel-etat]", box);
    // Pas `disabled`, qui ferait perdre le focus : un second appui pendant l'envoi ne compte pas.
    if (box.ariaBusy === "true") {
      bouton.checked = !bouton.checked;
      return;
    }
    const actif = bouton.checked;
    box.ariaBusy = "true";
    etat.textContent = "";
    try {
      if (actif) {
        // Sans permission encore, rien n'attend avant de la demander : iOS l'exige dans le geste.
        const abonne = Notification.permission === "granted" && (await pushAbonnement());
        if (!abonne && !(await pushActiver(box.dataset.key))) {
          bouton.checked = false;
          etat.textContent = "Tu n'as pas donné la permission : rien n'est activé. Tu peux l'autoriser dans les réglages de ton appareil.";
          return;
        }
        if (abonne && !(await pushEnvoyer(abonne)).ok) throw new Error("réessaie.");
      }
      const response = await pushPost("/settings/notifications/cours", { actif });
      if (!response.ok) throw new Error("réessaie.");
      box.dataset.actif = String(actif);
      etat.textContent = actif
        ? "C'est activé sur cet appareil. Les autres rappels sont dans Réglages › Notifications."
        : "C'est coupé : plus de rappel avant les cours.";
    } catch (error) {
      bouton.checked = !actif;
      // Les erreurs du navigateur sont en anglais ; les nôtres disent quoi faire.
      etat.textContent = `Ça n'a pas marché : ${error?.constructor === Error ? error.message : "réessaie."}`;
    } finally {
      box.ariaBusy = null;
    }
  });

  async function pushState(box) {
    const status = $("[data-push-status]", box);
    const on = $("[data-push-enable]", box);
    const off = $("[data-push-disable]", box);
    const show = (text, enable, disable) => {
      status.textContent = text;
      on.hidden = !enable;
      off.hidden = !disable;
    };
    if (partagee()) {
      show("Pas de notifications sur un ordinateur partagé.", false, false);
      return;
    }
    if (!pushSupported()) {
      show(
        standalone
          ? "Cet appareil ne gère pas les notifications web (iOS 16.4 ou plus)."
          : "Ce navigateur ne gère pas les notifications web. Sur iPhone, ouvre l'app depuis l'écran d'accueil.",
        false,
        false,
      );
      return;
    }
    if (Notification.permission === "denied") {
      show("Les notifications sont bloquées pour ce site : autorise-les dans les réglages du système.", false, false);
      return;
    }
    try {
      const registration = await navigator.serviceWorker.getRegistration("/");
      const subscription = registration && (await registration.pushManager.getSubscription());
      if (subscription && Notification.permission === "granted") {
        // Garde le serveur à jour (adresse renouvelée par le système).
        await pushEnvoyer(subscription);
        show("Activé sur cet appareil.", false, true);
      } else {
        show("Pas encore activé sur cet appareil.", true, false);
      }
    } catch {
      show("Pas encore activé sur cet appareil.", true, false);
    }
  }

  document.addEventListener("click", async (event) => {
    const button = event.target.closest("[data-push-enable], [data-push-disable]");
    if (!button) return;
    const box = button.closest("[data-push]");
    const status = $("[data-push-status]", box);
    button.disabled = true;
    try {
      if (button.matches("[data-push-enable]")) {
        if (!(await pushActiver(box.dataset.key))) {
          status.textContent = "Permission refusée : rien n'est activé.";
          return;
        }
      } else {
        const registration = await navigator.serviceWorker.getRegistration("/");
        const subscription = registration && (await registration.pushManager.getSubscription());
        if (subscription) {
          await pushPost("/settings/notifications/desabonnement", { endpoint: subscription.endpoint });
          await subscription.unsubscribe();
        }
      }
      window.location.reload();
    } catch (error) {
      status.textContent = `Échec : ${error && error.message ? error.message : "réessaie."}`;
    } finally {
      button.disabled = false;
    }
  });

  // -------------------------------------------------- Portfolio : brouillon

  // « Reformuler la sélection » (src/portfolio) : le passage sélectionné
  // dans le texte du brouillon part avec le formulaire, compté en caractères
  // (et non en unités UTF-16, comme `selectionStart`), pour que le serveur
  // découpe le même passage.
  function syncDraftSelection(text) {
    if (!(text instanceof HTMLTextAreaElement) || !text.matches("[data-pf-text]")) return;
    const form = text.closest("[data-pf-draft]");
    if (!form) return;
    const chars = (end) => Array.from(text.value.slice(0, end)).length;
    $("[data-pf-start]", form).value = String(chars(text.selectionStart));
    $("[data-pf-end]", form).value = String(chars(text.selectionEnd));
  }
  for (const type of ["select", "keyup", "mouseup", "touchend", "input"]) {
    document.addEventListener(type, (event) => syncDraftSelection(event.target), true);
  }
  // Poignées de sélection de l'iPhone : seul `selectionchange` les suit.
  document.addEventListener("selectionchange", () => syncDraftSelection(document.activeElement));

  // ---------------------------------------- Portfolio : l'IA travaille

  // « Préparer le brouillon » et « Reformuler la sélection » attendent l'IA
  // du pilote (10 s, parfois une minute). Pendant l'appel, une vague de
  // pointillés couvre le champ concerné (templates/portfolio/_ia.html), avec
  // le libellé du bouton (`data-pf-ai`), répété dans une zone role="status".
  // Les boutons, eux, sont désactivés par htmx (`hx-disabled-elt`).
  // Le bouton qui envoie le formulaire, retenu avant que htmx ne l'envoie.
  const submitters = new WeakMap();
  document.addEventListener(
    "submit",
    (event) => {
      if (event.target instanceof HTMLFormElement) submitters.set(event.target, event.submitter);
    },
    true,
  );

  function aiZone(form) {
    // Le champ du formulaire, ou celui que vise son attribut `form`.
    return $("[data-pf-ai-zone]", form);
  }

  function setAiBusy(zone, label) {
    zone.classList.toggle("pf-ai-busy", Boolean(label));
    if (label) zone.setAttribute("aria-busy", "true");
    else zone.removeAttribute("aria-busy");
    $("[data-pf-ai-label]", zone).textContent = label || "";
    $("[data-pf-ai-status]", zone).textContent = label || "";
  }

  document.addEventListener("htmx:beforeRequest", (event) => {
    const form = event.detail.elt;
    if (!(form instanceof HTMLFormElement)) return;
    const button = submitters.get(form) || event.detail.requestConfig?.triggeringEvent?.submitter;
    const label = button?.dataset?.pfAi;
    const zone = label && aiZone(form);
    if (zone) setAiBusy(zone, label);
  });
  // Réponse arrivée (la page est alors remplacée) ou échec réseau : on retire
  // la surcouche, pour ne jamais la laisser tourner.
  for (const type of ["htmx:afterRequest", "htmx:sendError", "htmx:timeout"]) {
    document.addEventListener(type, (event) => {
      const form = event.detail.elt;
      const zone = form instanceof HTMLFormElement && aiZone(form);
      if (zone) setAiBusy(zone, "");
    });
  }

  // Réseau coupé ou trop lent : sans cela, un lien ou un bouton touché ne
  // fait rien, sans un mot (tout passe par hx-boost). Seules les demandes
  // faites d'un geste comptent : les rafraîchissements automatiques
  // (« every 3s », « load ») n'ont pas d'événement déclencheur.
  for (const type of ["htmx:sendError", "htmx:timeout"]) {
    document.addEventListener(type, (event) => {
      const { elt, requestConfig } = event.detail;
      // « Note rapide » de la barre du téléphone : la page /notes/new envoie seule la création.
      const note = elt?.matches("[data-note-rapide]") || /\/notes\/new$/.test(requestConfig?.path);
      if (!requestConfig?.triggeringEvent && !note) return;
      if ($(".toast-error:not(.is-leaving)")) return;
      showToast(note ? "Pas de connexion pour l'instant : la note n'a pas été créée" : "Pas de connexion : l'action n'a pas été faite", "error");
    });
  }

  // ------------------------------------------------------- Visite guidée

  // Relancée depuis l'Aide (`/?visite=1`) : le serveur pose `data-tour`
  // (layout.html, SPEC « Visite guidée »). Le fond est assombri par l'ombre d'une « découpe »
  // posée sur l'élément présenté ; une bulle explique à côté. La position de
  // l'une et de l'autre passe par une feuille construite (la CSP refuse tout
  // style en ligne), recalculée au redimensionnement et au défilement.
  const tour = { root: null, i: 0, done: false, opener: null };
  const tourSheet = new CSSStyleSheet();
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, tourSheet];

  const isTouch = () => matchMedia("(pointer: coarse)").matches;

  /** Visible à l'écran : ni masqué, ni hors champ (barre latérale repliée). */
  function onScreen(el) {
    if (!el) return false;
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0 && r.right > 0 && r.bottom > 0 && r.left < innerWidth && r.top < innerHeight;
  }

  /**
   * Un outil de la navigation : sa ligne de la barre latérale, sinon son
   * onglet du téléphone, sinon l'onglet « Plus » du téléphone, sinon une bulle
   * centrée ; `null` si l'outil n'est pas affiché dans cet espace (l'étape
   * saute).
   */
  const toolTarget = (id, route) => () => {
    const side = $(`[data-tool="${id}"]`);
    if (onScreen(side)) return { el: side };
    // L'Agenda du téléphone s'ouvre sur « ?view=day ».
    const tab = $(`.tabbar a.tab[href$="${route}"], .tabbar a.tab[href*="${route}?"]`);
    if (onScreen(tab)) return { el: tab };
    if (!side) return null;
    const plus = $(".tabbar .tab-plus");
    return { el: onScreen(plus) ? plus : null, menu: true };
  };

  const inMenu = (touch) => (touch ? " Il est dans l'onglet «\u00a0Plus\u00a0», en bas à droite." : "");

  const TOUR_STEPS = [
    {
      title: "Bienvenue sur Survol",
      text: () => "Tes tâches, tes notes, ton agenda et tes fichiers, rangés par espace. La visite dure une minute. Tu peux la passer quand tu veux.",
      find: () => ({ el: null }),
    },
    {
      title: "Tes espaces",
      text: (t) => `Perso, École… Chaque espace a ses notes, ses tâches et son agenda. ${t ? "Touche la pastille de couleur, en haut à droite," : "Clique sur un nom"} pour en changer.`,
      find: () => {
        const pill = $$("[data-sheet-open='sheet-espaces']").find(onScreen);
        if (pill) return { el: pill };
        return { el: onScreen($("[data-island]")) ? $("[data-island]") : null };
      },
    },
    {
      title: "Tes notes et tes fichiers",
      text: (t, c) => `Tout est rangé ici, dans l'espace actif.${t || !$(".new-note") ? "" : " La touche N écrit une note."}${c.menu ? inMenu(t) : ""} Le menu «\u00a0…\u00a0» d'un fichier le convertit, le partage ou le déplace.`,
      find: () => toolTarget("files", "/files")() || toolTarget("notes", "/notes")(),
    },
    {
      title: "Tes tâches",
      text: (t, c) => `Ce que tu as à faire, avec une échéance et des rappels si tu veux.${c.menu ? inMenu(t) : ""}`,
      find: toolTarget("tasks", "/tasks"),
    },
    {
      title: "Ton agenda",
      text: (t, c) => `Ton emploi du temps et tes événements, d'un coup d'œil.${c.menu ? inMenu(t) : ""}`,
      find: toolTarget("calendar", "/calendar"),
    },
    {
      title: "Les réglages",
      text: (t, c) => (c.menu ? `${t ? "Touche" : "Ouvre"} l'onglet «\u00a0Plus\u00a0», en bas à droite\u00a0: les réglages y sont, avec ton compte.` : "Thème, taille, ta couleur, espaces, outils, notifications et compte : tout se règle ici."),
      find: () => {
        const link = $('.sidebar-foot a[href="/settings"]');
        if (onScreen(link)) return { el: link };
        const tab = $('.tabbar a.tab[href$="/settings"]');
        if (onScreen(tab)) return { el: tab };
        const plus = $(".tabbar .tab-plus");
        return onScreen(plus) ? { el: plus, menu: true } : { el: null };
      },
    },
    {
      title: "À toi de jouer",
      text: (t) => `${t ? "Le bouton Rechercher, dans Plus," : "Le bouton Rechercher, à gauche,"} retrouve une note, une tâche, un fichier ou un événement dans tous tes espaces. Bonne découverte !`,
      find: () => ({ el: null }),
    },
  ];

  /** Étapes affichables sur cet écran, chacune avec son élément. */
  function tourPlan() {
    return TOUR_STEPS.flatMap((step) => {
      const found = step.find();
      return found ? [{ step, ...found }] : [];
    });
  }

  function tourPage() {
    const root = $("[data-tour]");
    if (!root) return;
    // Recharger la page ne relance pas la visite.
    window.history.replaceState(window.history.state, "", location.pathname); // « history » : voir plus haut
    if (tour.done) {
      root.hidden = true;
      return;
    }
    if (tour.root === root) return;
    tour.root = root;
    if (!tour.opener) tour.opener = document.activeElement;
    // Après l'écran de lancement, qui retire lui-même son élément (sous
    // « réduire les animations » il reste dans la page, mais sans s'afficher).
    const splash = () => {
      const el = document.querySelector("[data-splash]");
      return el && getComputedStyle(el).display !== "none";
    };
    const start = () => (splash() ? setTimeout(start, 300) : tourShow());
    start();
  }

  function tourShow() {
    const { root } = tour;
    if (!root?.isConnected || tour.done) return;
    root.hidden = false;
    const plan = tourPlan();
    tour.i = Math.max(0, Math.min(tour.i, plan.length - 1));
    const { step, el, menu } = plan[tour.i];
    const bubble = $(".tour-bubble", root);
    $(".tour-count", root).textContent = `${tour.i + 1} / ${plan.length}`;
    $(".tour-title", root).textContent = step.title;
    $(".tour-text", root).textContent = step.text(isTouch(), { menu });
    const last = tour.i === plan.length - 1;
    $("[data-tour-prev]", root).hidden = tour.i === 0;
    $("[data-tour-next]", root).textContent = last ? "Terminer" : "Suivant";
    // Le dernier pas se passe de « Passer ».
    $("[data-tour-skip]", root).hidden = last;
    root.classList.toggle("is-center", !el);
    if (el) el.scrollIntoView({ block: "nearest", inline: "nearest" });
    tourPlace(el, bubble);
    // Le focus suit l'étape : un lecteur d'écran lit son titre et son texte.
    if (document.activeElement !== bubble) bubble.focus({ preventScroll: true });
  }

  /** Découpe sur `el` (ou fond plein) et bulle à côté, en pixels du zoom de #app. */
  function tourPlace(el, bubble) {
    if (!el) {
      tourSheet.replaceSync("");
      return;
    }
    const zoom = Number(getComputedStyle($("#app")).getPropertyValue("--zoom")) || 1;
    const pad = 6;
    const gap = 14;
    const edge = 8;
    const r = el.getBoundingClientRect();
    const hole = { x: r.left / zoom - pad, y: r.top / zoom - pad, w: r.width / zoom + 2 * pad, h: r.height / zoom + 2 * pad };
    const vw = innerWidth / zoom;
    const vh = innerHeight / zoom;
    const size = bubble.getBoundingClientRect();
    const w = size.width / zoom;
    const h = size.height / zoom;
    const clamp = (v, lo, hi) => Math.max(lo, Math.min(v, hi));
    const centerX = clamp(hole.x + hole.w / 2 - w / 2, edge, vw - w - edge);
    const centerY = clamp(hole.y + hole.h / 2 - h / 2, edge, vh - h - edge);
    const sides = {
      right: { x: hole.x + hole.w + gap, y: centerY, ok: hole.x + hole.w + gap + w <= vw - edge },
      below: { x: centerX, y: hole.y + hole.h + gap, ok: hole.y + hole.h + gap + h <= vh - edge },
      above: { x: centerX, y: hole.y - gap - h, ok: hole.y - gap - h >= edge },
      left: { x: hole.x - gap - w, y: centerY, ok: hole.x - gap - w >= edge },
    };
    // Une cible collée au bord gauche (barre latérale) : la bulle va à droite ;
    // sinon d'abord dessous, puis dessus.
    const order = hole.x < 300 && hole.w < vw / 3 ? ["right", "below", "above", "left"] : ["below", "above", "right", "left"];
    const side = sides[order.find((name) => sides[name].ok)] || { x: centerX, y: clamp(vh / 2 - h / 2, edge, vh - h - edge) };
    const px = (n) => `${Math.round(n)}px`;
    tourSheet.replaceSync(
      `.tour-hole { left: ${px(hole.x)}; top: ${px(hole.y)}; width: ${px(hole.w)}; height: ${px(hole.h)}; } ` +
        `.tour-bubble { left: ${px(side.x)}; top: ${px(side.y)}; }`,
    );
  }

  /** Fin ou abandon : le focus revient. */
  function tourEnd() {
    const { root, opener } = tour;
    tour.done = true;
    if (!root) return;
    root.hidden = true;
    tourSheet.replaceSync("");
    const back = opener?.isConnected && opener !== document.body ? opener : $("#main");
    back?.focus({ preventScroll: true });
  }

  function tourGo(step) {
    const next = tour.i + step;
    if (next >= tourPlan().length) return tourEnd();
    tour.i = Math.max(0, next);
    tourShow();
  }

  let tourFrame = 0;
  function tourReflow() {
    if (!tour.root || tour.done || tour.root.hidden || tourFrame) return;
    tourFrame = requestAnimationFrame(() => {
      tourFrame = 0;
      tourShow();
    });
  }
  addEventListener("resize", tourReflow);
  addEventListener("scroll", tourReflow, { capture: true, passive: true });

  document.addEventListener("click", (event) => {
    const target = event.target instanceof Element ? event.target : null;
    if (!tour.root || tour.done || !target) return;
    if (target.closest("[data-tour-next]")) tourGo(1);
    else if (target.closest("[data-tour-prev]")) tourGo(-1);
    else if (target.closest("[data-tour-skip]")) tourEnd();
  });

  // Tant que la visite est ouverte, le clavier lui appartient : les raccourcis
  // de la page (« / », « g n »…) ne se déclenchent pas dessous.
  document.addEventListener(
    "keydown",
    (event) => {
      if (!tour.root || tour.done || tour.root.hidden) return;
      if (event.key === "Escape") tourEnd();
      else if (event.key === "ArrowRight") tourGo(1);
      else if (event.key === "ArrowLeft") tourGo(-1);
      else if (event.key === "Tab") {
        // Le focus reste dans la bulle.
        const buttons = $$("button", tour.root).filter((b) => !b.hidden);
        const [first] = buttons;
        const last = buttons[buttons.length - 1];
        const active = document.activeElement;
        const inside = buttons.includes(active);
        if (event.shiftKey && (!inside || active === first)) last.focus();
        else if (!event.shiftKey && (!inside || active === last)) first.focus();
        else return event.stopPropagation();
      } else return event.stopPropagation();
      event.preventDefault();
      event.stopPropagation();
    },
    true,
  );
})();
