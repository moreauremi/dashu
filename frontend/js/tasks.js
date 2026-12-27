// Kanban de la page Tâches (SPEC, « Tâches avancées et rappels », lot 2) :
// glisser une carte d'une colonne à l'autre, à la souris (toute la carte) ou
// au doigt (appui long de 380 ms sur la carte, ou la poignée, qui ne fait
// pas défiler la page ; un appui qui bouge avant 380 ms fait défiler la liste,
// et trois zones À faire / En cours / Fait apparaissent). Lâchée sur une
// autre colonne, ou sur l'onglet d'une colonne sur téléphone, la carte y
// part : POST /tasks/{id}/status, puis la page est rechargée. Le menu
// « Déplacer vers… » de la poignée reste le chemin au clavier et au lecteur
// d'écran.
//
// Pointer events plutôt que le glisser-déposer HTML : un seul code pour la
// souris et le doigt (l'iPhone ne glisse pas les éléments HTML d'une page).
// Chargé par la page Tâches (board.html) : les écouteurs sont posés sur `document`
// et survivent aux navigations htmx.

(() => {
  "use strict";
  if (window.dashuTasks) return;
  window.dashuTasks = true;

  /** Distance (px) avant qu'un appui devienne un glissement. */
  const THRESHOLD = 6;
  /** Appui long au doigt : durée (ms), et déplacement qui le transforme en défilement. */
  const HOLD_MS = 380;
  const HOLD_SLOP = 8;

  // Position de la copie qui suit le pointeur : une feuille construite, pas
  // d'attribut style (la CSP le refuse).
  const sheet = new CSSStyleSheet();
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];

  /** L'appui en cours : carte, point de départ, copie une fois parti. */
  let press = null;
  /** Le clic qui suit un glissement n'ouvre ni la tâche ni le menu. */
  let swallowUntil = 0;

  const app = () => document.getElementById("app") || document.body;
  /** Facteur de zoom de l'app (taille de l'interface, voir app.css). */
  const zoom = () => parseFloat(getComputedStyle(app()).getPropertyValue("--zoom")) || 1;

  function headers() {
    try {
      return JSON.parse(document.querySelector("[hx-headers]").getAttribute("hx-headers"));
    } catch {
      return {};
    }
  }

  /** Colonne ou onglet sous le pointeur, s'il mène ailleurs. */
  function dropTarget(x, y) {
    const el = document.elementFromPoint(x, y)?.closest("[data-drop-status]");
    return el && el.dataset.dropStatus !== press.card.dataset.status ? el : null;
  }

  /** Allume une seule cible : celle où la carte va tomber. */
  function mark(target) {
    document.querySelectorAll("[data-drop-status].is-drop-target").forEach((el) => {
      if (el !== target) el.classList.remove("is-drop-target");
    });
    target?.classList.add("is-drop-target");
  }

  function place(x, y) {
    const z = zoom();
    let left = x - press.dx;
    let top = y - press.dy;
    if (press.hold) {
      // La carte reste dans l'écran et au-dessus des zones : leur nom se lit sous le doigt.
      const zones = document.querySelector(".board-zones").getBoundingClientRect();
      left = Math.max(8, Math.min(left, innerWidth - press.width - 8));
      top = Math.max(8, Math.min(top, zones.top - press.height - 12));
    }
    sheet.replaceSync(`.board-ghost { left: ${left / z}px; top: ${top / z}px; width: ${press.width / z}px; }`);
  }

  function start() {
    press.started = true;
    const ghost = press.card.cloneNode(true);
    ghost.classList.add("board-ghost");
    if (press.touch) ghost.classList.add("is-touch");
    ghost.setAttribute("aria-hidden", "true");
    ghost.removeAttribute("data-task");
    ghost.querySelector("[popover]")?.remove();
    ghost.querySelectorAll("[id]").forEach((el) => el.removeAttribute("id"));
    press.ghost = ghost;
    app().append(ghost);
    press.card.classList.add("is-dragging");
    if (press.hold) ghost.classList.add("is-lift");
    document.querySelector(".board-zones")?.classList.add("is-on");
    place(press.x, press.y);
  }

  /** Une fois la carte soulevée, le doigt ne fait plus défiler. */
  const gelerDefilement = (event) => press?.started && event.cancelable && event.preventDefault();

  /** Posé sur chaque tableau dès son arrivée : Safari ignore un touchmove non passif ajouté pendant le geste. */
  const armer = () => document.querySelector(".board")?.addEventListener("touchmove", gelerDefilement, { passive: false });
  armer();
  for (const type of ["htmx:afterSettle", "htmx:historyRestore"]) document.addEventListener(type, armer);

  /** Un tableau plus large que la page défile aussi avec les flèches : il prend le focus, seulement dans ce cas. */
  function defilable() {
    const tableau = document.querySelector(".board");
    if (tableau && tableau.scrollWidth > tableau.clientWidth) tableau.tabIndex = 0;
    else tableau?.removeAttribute("tabindex");
  }
  defilable();
  window.addEventListener("resize", defilable);
  for (const type of ["htmx:afterSettle", "htmx:historyRestore"]) document.addEventListener(type, defilable);

  // Ajout : la page est remplacée, mais on enchaîne les tâches. Le champ reprend le focus avant que app.js ne le donne
  // au contenu, et l'ajout est dit au lecteur d'écran. Le défilement de côté est gardé d'une action à l'autre.
  let ajoute = "";
  let decale = 0;
  document.addEventListener("htmx:beforeSwap", (event) => {
    if (event.detail.target !== document.body) return;
    const form = event.detail.requestConfig?.elt;
    decale = document.querySelector(".board")?.scrollLeft ?? 0;
    ajoute = event.detail.xhr?.status < 400 && form instanceof Element && form.matches(".board-add")
      ? form.querySelector("input[type=text]").value.trim()
      : "";
  });
  document.addEventListener("htmx:afterSwap", (event) => {
    if (event.detail.target !== document.body) return;
    const tableau = document.querySelector(".board");
    if (tableau && decale) tableau.scrollLeft = decale;
    const champ = document.querySelector(".board-add input[type=text]");
    if (!ajoute || !champ) return;
    champ.focus({ preventScroll: true });
    const dit = document.createElement("p");
    dit.className = "sr-only";
    dit.setAttribute("role", "status");
    document.body.append(dit);
    // Une région vide d'abord, son texte ensuite : sinon beaucoup de lecteurs d'écran se taisent.
    const texte = `Ajouté : ${ajoute}`;
    setTimeout(() => (dit.textContent = texte), 150);
  });

  // Date d'une tâche neuve (feuille du téléphone, champ de l'ordinateur) : « Aujourd'hui » et « Demain » remplissent
  // le champ de date, un second appui le vide. Le jour se lit au moment du clic : la page a pu rester ouverte la nuit.
  const jourParis = (decalage) => {
    const [y, m, d] = new Intl.DateTimeFormat("en-CA", { timeZone: "Europe/Paris" }).format(new Date()).split("-").map(Number);
    return new Date(Date.UTC(y, m - 1, d + decalage)).toISOString().slice(0, 10);
  };

  function montrerQuand(form) {
    const jour = form.elements.due_date.value;
    let mot = jour && new Date(jour).toLocaleDateString("fr-FR", { day: "numeric", month: "short", timeZone: "UTC" });
    for (const choix of form.querySelectorAll("[data-quand]")) {
      const bon = jour === jourParis(Number(choix.dataset.quand));
      choix.setAttribute("aria-pressed", String(bon));
      if (bon) mot = choix.textContent;
    }
    const bouton = form.querySelector("[data-quand-bouton]");
    if (!bouton) return;
    bouton.querySelector("[data-quand-mot]").textContent = mot;
    bouton.title = mot ? `Pour : ${mot}` : "Choisir une date";
    bouton.setAttribute("aria-label", bouton.title);
  }

  document.addEventListener("click", (event) => {
    const choix = event.target instanceof Element && event.target.closest("[data-quand]");
    if (!choix) return;
    const { form } = choix;
    const jour = jourParis(Number(choix.dataset.quand));
    form.elements.due_date.value = form.elements.due_date.value === jour ? "" : jour;
    montrerQuand(form);
    const menu = choix.closest("[popover]");
    if (!menu) return;
    menu.hidePopover();
    form.elements.title.focus();
  });
  document.addEventListener("input", (event) => {
    if (event.target.matches?.('[action="/tasks/quick"] [name="due_date"]')) montrerQuand(event.target.form);
  });

  // Entrée dans la date : elle est choisie, le curseur revient au titre.
  document.addEventListener("keydown", (event) => {
    if (event.key !== "Enter" || !event.target.matches?.(".board-add [name='due_date']")) return;
    event.preventDefault();
    event.target.closest("[popover]").hidePopover();
    event.target.form.elements.title.focus();
  });

  function stop() {
    if (!press) return null;
    const { card, ghost, started, target } = press;
    clearTimeout(press.minuteur);
    press = null;
    mark(null);
    document.querySelector(".board-zones")?.classList.remove("is-on");
    if (!started) return null;
    ghost.remove();
    card.classList.remove("is-dragging");
    swallowUntil = performance.now() + 400;
    return target;
  }

  document.addEventListener("pointerdown", (event) => {
    if (event.button > 0 || !(event.target instanceof Element)) return;
    if (press) {
      if (!event.isPrimary) return; // un second doigt ne vole pas la carte
      stop(); // la fin du geste d'avant n'est jamais arrivée
    }
    const card = event.target.closest(".board-card[data-task]:not([aria-busy=true])");
    if (!card || event.target.closest(".check, .pop-menu")) return;
    // Au doigt : la poignée glisse tout de suite ; le reste de la carte, après un appui long.
    const grip = event.target.closest(".board-grip") !== null;
    const box = card.getBoundingClientRect();
    // À la souris, la copie reste où on l'a prise. Au doigt, elle passe sous
    // le doigt : la colonne ou l'onglet visé reste visible au-dessus.
    const touch = event.pointerType !== "mouse";
    const hold = touch && !grip;
    press = {
      card,
      touch: touch && !hold,
      hold,
      pointerId: event.pointerId,
      x: event.clientX,
      y: event.clientY,
      dx: touch && !hold ? box.width * 0.8 : event.clientX - box.left,
      dy: touch && !hold ? -28 : event.clientY - box.top,
      width: box.width,
      height: box.height,
      started: false,
      ghost: null,
      target: null,
      minuteur: 0,
    };
    if (hold) {
      const courant = press;
      courant.minuteur = setTimeout(() => press === courant && start(), HOLD_MS);
    }
  });

  document.addEventListener("pointermove", (event) => {
    if (!press || event.pointerId !== press.pointerId) return;
    if (!press.started) {
      const moved = Math.hypot(event.clientX - press.x, event.clientY - press.y);
      if (press.hold) {
        // Le doigt bouge avant 380 ms : c'est un défilement, pas un glissement.
        if (moved > HOLD_SLOP) stop();
        return;
      }
      if (moved < THRESHOLD) return;
      start();
    }
    event.preventDefault();
    place(event.clientX, event.clientY);
    // Fenêtre étroite : près d'un bord, le tableau défile vers la colonne cachée.
    const tableau = press.card.closest(".board");
    const bord = tableau.getBoundingClientRect();
    if (event.clientX > bord.right - 40) tableau.scrollLeft += 12;
    else if (event.clientX < bord.left + 40) tableau.scrollLeft -= 12;
    press.target = dropTarget(event.clientX, event.clientY);
    mark(press.target);
  });

  document.addEventListener("pointerup", (event) => {
    if (!press || event.pointerId !== press.pointerId) return;
    const card = press.card;
    const target = stop();
    if (target) moveTo(card, target.dataset.dropStatus);
  });

  // Le menu du système (appui long sur un lien) ne s'ouvre pas pendant l'appui.
  document.addEventListener("contextmenu", (event) => press?.hold && event.preventDefault());
  // Ni le glisser du système, qu'un appui long sur le lien de la carte lancerait.
  document.addEventListener("dragstart", (event) => press?.hold && event.preventDefault());

  // Rotation, app quittée ou page remplacée pendant le geste : la carte reste où elle était.
  window.addEventListener("orientationchange", stop);
  document.addEventListener("visibilitychange", stop);
  document.addEventListener("htmx:beforeSwap", (event) => event.detail.target === document.body && stop());

  document.addEventListener("pointercancel", (event) => {
    if (press && event.pointerId === press.pointerId) stop();
  });

  // Échap pendant un glissement : la carte reste où elle était.
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && press?.started) {
      event.preventDefault();
      stop();
    }
  });

  document.addEventListener(
    "click",
    (event) => {
      if (performance.now() < swallowUntil) {
        swallowUntil = 0;
        event.preventDefault();
        event.stopPropagation();
      }
    },
    true,
  );

  /** La carte part tout de suite dans sa colonne ; le serveur enregistre,
   *  puis la page rechargée montre l'état réel (ordre, nombres, message).
   *  Refus ou connexion perdue : elle revient à sa place, et un message le dit. */
  async function moveTo(card, status) {
    const list = card.parentElement;
    const next = card.nextElementSibling;
    let saved = false;
    card.setAttribute("aria-busy", "true"); // pas de second déplacement avant la réponse
    document.querySelector(`.board-col[data-status="${status}"] .board-cards`)?.prepend(card);
    const h = headers();
    // Le tableau des candidatures (src/candidatures) réutilise ce script : son adresse et son message viennent de lui.
    const tableau = card.closest(".board");
    const adresse = (tableau?.dataset.deplacer || "/tasks/{id}/status").replace("{id}", card.dataset.task);
    try {
      const response = await fetch(adresse, {
        method: "POST",
        headers: {
          "X-CSRF-Token": h["X-CSRF-Token"] || "",
          "X-Espace": h["X-Espace"] || "",
          "Content-Type": "application/x-www-form-urlencoded",
        },
        body: new URLSearchParams({ status }),
        // La redirection (réussite) n'est pas suivie : la page est rechargée ensuite.
        redirect: "manual",
        signal: AbortSignal.timeout(15_000),
      });
      saved = response.type === "opaqueredirect";
    } catch {}
    if (!card.isConnected) return; // la page a changé entre-temps
    if (saved) {
      card.dataset.status = status;
      card.removeAttribute("aria-busy");
      await window.htmx?.ajax("GET", location.pathname + location.search, { target: "body", swap: "innerHTML" });
      // Plus rien à faire : l'aile se trace, comme sur l'Accueil, ou se pose dans le hublot.
      if (status === "done") document.querySelector('.board-col[data-status="todo"] :is(.aile-fin, .hublot[data-pose])')?.setAttribute("data-envol", "");
      return;
    }
    list.insertBefore(card, next?.parentElement === list ? next : null);
    card.removeAttribute("aria-busy");
    document.dispatchEvent(new CustomEvent("dashu:erreur", { detail: tableau?.dataset.erreur || "La tâche n'a pas été déplacée : réessaie." }));
  }
})();
