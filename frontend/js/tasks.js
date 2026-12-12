// Kanban de la page Tâches (SPEC, « Tâches avancées et rappels », lot 2) :
// glisser une carte d'une colonne à l'autre, à la souris (toute la carte) ou
// au doigt (la poignée, qui ne fait pas défiler la page). Lâchée sur une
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
    sheet.replaceSync(
      `.board-ghost { left: ${(x - press.dx) / z}px; top: ${(y - press.dy) / z}px; width: ${press.width / z}px; }`,
    );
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
  }

  function stop() {
    if (!press) return null;
    const { card, ghost, started, target } = press;
    press = null;
    mark(null);
    if (!started) return null;
    ghost.remove();
    card.classList.remove("is-dragging");
    swallowUntil = performance.now() + 400;
    return target;
  }

  document.addEventListener("pointerdown", (event) => {
    if (event.button > 0 || !(event.target instanceof Element)) return;
    const card = event.target.closest(".board-card[data-task]");
    if (!card || event.target.closest(".check, .pop-menu")) return;
    // Au doigt, seule la poignée glisse : le reste de la carte fait défiler.
    if (event.pointerType !== "mouse" && !event.target.closest(".board-grip")) return;
    const box = card.getBoundingClientRect();
    // À la souris, la copie reste où on l'a prise. Au doigt, elle passe sous
    // le doigt : la colonne ou l'onglet visé reste visible au-dessus.
    const touch = event.pointerType !== "mouse";
    press = {
      card,
      touch,
      pointerId: event.pointerId,
      x: event.clientX,
      y: event.clientY,
      dx: touch ? box.width * 0.8 : event.clientX - box.left,
      dy: touch ? -28 : event.clientY - box.top,
      width: box.width,
      started: false,
      ghost: null,
      target: null,
    };
  });

  document.addEventListener("pointermove", (event) => {
    if (!press || event.pointerId !== press.pointerId) return;
    if (!press.started) {
      if (Math.hypot(event.clientX - press.x, event.clientY - press.y) < THRESHOLD) return;
      start();
    }
    event.preventDefault();
    place(event.clientX, event.clientY);
    press.target = dropTarget(event.clientX, event.clientY);
    mark(press.target);
  });

  document.addEventListener("pointerup", (event) => {
    if (!press || event.pointerId !== press.pointerId) return;
    const card = press.card;
    const target = stop();
    if (target) moveTo(card, target.dataset.dropStatus);
  });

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
   *  puis la page rechargée montre l'état réel (ordre, nombres, message). */
  async function moveTo(card, status) {
    const here = location.pathname + location.search;
    document.querySelector(`.board-col[data-status="${status}"] .board-cards`)?.prepend(card);
    const h = headers();
    try {
      await fetch(`/tasks/${card.dataset.task}/status`, {
        method: "POST",
        headers: {
          "X-CSRF-Token": h["X-CSRF-Token"] || "",
          "X-Espace": h["X-Espace"] || "",
          "Content-Type": "application/x-www-form-urlencoded",
        },
        body: new URLSearchParams({ status, next: here }),
        // La redirection n'est pas suivie : la page est rechargée ensuite.
        redirect: "manual",
      });
    } catch {
      // Connexion perdue : la page rechargée montre que rien n'a bougé.
    }
    window.htmx?.ajax("GET", here, { target: "body", swap: "innerHTML" });
  }
})();
