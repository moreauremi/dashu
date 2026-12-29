// Dashboard modulaire (templates/dashboard/page.html) : mode édition,
// déplacement et taille des widgets, ajout et retrait.
//
// Les widgets sont des cases d'une grille bento : leur taille tient dans deux
// classes (w1…w4, h1…h4) et dans data-w / data-h. Rien ne passe par un
// attribut style (la CSP l'interdit) : pendant un glisser, la grille se
// réorganise en direct, le widget ne suit pas le doigt.
//
// À chaque changement, la disposition part au serveur (POST /dashboard/layout),
// pour l'espace actif. Écouteurs posés sur document : ils survivent aux
// navigations htmx, ce fichier ne s'exécute qu'une fois.
(() => {
  if (window.dashuDashboard) return;
  window.dashuDashboard = true;

  const MAX = 4;
  const $ = (selector, root = document) => root.querySelector(selector);
  const dash = () => $("[data-dash]");
  const grid = () => $("[data-dash-grid]");
  const editing = () => !!dash()?.classList.contains("editing");
  const widgets = () => [...(grid()?.querySelectorAll(".dw") ?? [])];
  // Chaque écran a sa disposition : le téléphone (sous 861 px) règle la sienne, jamais celle de l'ordinateur.
  const telephone = window.matchMedia("(max-width: 860px)");
  const ecran = () => (telephone.matches ? "tel" : "ordi");
  const clamp = (n, min, max) => Math.min(max, Math.max(min, n));

  /** En-têtes de la page : jeton CSRF et espace de l'onglet (la disposition
   *  enregistrée est celle de cet espace). */
  function headers() {
    try {
      const all = JSON.parse($("#app").getAttribute("hx-headers"));
      return { "X-CSRF-Token": all["X-CSRF-Token"] || "", "X-Espace": all["X-Espace"] || "" };
    } catch {
      return {};
    }
  }

  /** « courses:2x2,tasks:1x2 » : l'ordre et la taille de chaque widget. */
  function layout() {
    return widgets()
      .map((w) => `${w.dataset.kind}:${w.dataset.w}x${w.dataset.h}`)
      .join(",");
  }

  function status(text) {
    const node = $("[data-dash-status]");
    if (node) node.textContent = text;
  }

  /** Un refus se dit aussi dans un message : sur téléphone, la ligne d'état est en haut de la page et « OK » l'efface. */
  function echec(text) {
    status(text);
    document.dispatchEvent(new CustomEvent("dashu:erreur", { detail: text }));
  }

  // Les envois partent l'un après l'autre : le dernier arrivé gagne toujours.
  let queue = Promise.resolve();
  function send(value, empty) {
    if (grid()?.dataset.ecran !== ecran()) {
      echec("Pas enregistré : recharge la page");
      return queue;
    }
    const body = new URLSearchParams({ layout: value, ecran: ecran() });
    if (empty) body.set("empty", "1");
    status("Enregistrement…");
    queue = queue
      .then(() =>
        fetch("/dashboard/layout", {
          method: "POST",
          headers: headers(),
          body,
        }),
      )
      .then((response) => {
        if (!response.ok) return echec("Pas enregistré : recharge la page");
        status("Enregistré");
        // Téléphone : réglé, « Aujourd'hui » laisse la place aux widgets.
        const jour = $("#jour");
        if (jour && body.get("ecran") === "tel") jour.hidden = !!(value || empty);
      })
      .catch(() => echec("Pas enregistré : connexion perdue"));
    return queue;
  }

  const save = () => send(layout(), widgets().length === 0);

  /** Recharge la grille de cet écran (après un ajout ou un retour à la
   *  disposition par défaut), une fois les envois en cours arrivés. */
  async function reloadGrid() {
    await queue;
    await htmx.ajax("GET", `/dashboard/grid?ecran=${ecran()}`, { target: "[data-dash-grid]", swap: "outerHTML" });
    syncCatalog();
  }

  /** Recharge le contenu d'un widget à sa nouvelle taille. `source` : sans lui, htmx lance chaque requête
   *  depuis <body> et n'en garde que la première et la dernière quand on en envoie plusieurs d'un coup. */
  function reloadBody(widget) {
    const kind = widget.dataset.kind;
    htmx.ajax("GET", `/widgets/${kind}?w=${widget.dataset.w}&h=${widget.dataset.h}`, {
      source: `#w-${kind}`,
      target: `#w-${kind}`,
      swap: "outerHTML",
    });
  }

  /** Change la taille ; vrai si elle a changé. */
  function resize(widget, w, h) {
    w = clamp(w, 1, MAX);
    h = clamp(h, +widget.dataset.minH || 1, MAX);
    if (w === +widget.dataset.w && h === +widget.dataset.h) return false;
    widget.classList.remove(`w${widget.dataset.w}`, `h${widget.dataset.h}`);
    widget.dataset.w = w;
    widget.dataset.h = h;
    widget.classList.add(`w${w}`, `h${h}`);
    for (const button of widget.querySelectorAll('[data-dw="size"]')) {
      button.setAttribute("aria-pressed", String(+button.dataset.w === w && +button.dataset.h === h));
    }
    return true;
  }

  /** Les widgets déjà présents ne s'ajoutent pas une seconde fois. */
  function syncCatalog() {
    const present = new Set(widgets().map((w) => w.dataset.kind));
    for (const option of document.querySelectorAll("[data-dash-option]")) {
      const used = present.has(option.dataset.kind);
      option.classList.toggle("is-used", used);
      for (const button of option.querySelectorAll("button")) button.disabled = used;
    }
  }

  async function setEditing(on) {
    const entree = on && !editing();
    dash()?.classList.toggle("editing", on);
    // Téléphone jamais réglé : on part de sa grille, une copie de celle de l'ordinateur que le serveur prépare.
    if (on && grid()?.dataset.ecran !== ecran()) {
      await reloadGrid();
      if (grid()?.dataset.ecran !== ecran()) {
        dash()?.classList.remove("editing");
        return echec("Pas chargé : recharge la page");
      }
    }
    // Les cases changent de hauteur avec le mode (app.css, « Accueil en une seule vue ») : chaque liste s'y ajuste.
    for (const widget of widgets()) {
      const body = $(".widget-body", widget);
      // Téléphone : un widget caché derrière « Aujourd'hui » n'a encore rien chargé, c'est le moment.
      if (body?.hasAttribute("hx-get")) on && telephone.matches && reloadBody(widget);
      else if (body && !body.matches(".widget-cal")) fit(body);
    }
    if (!on) ajusterJour();
    status("");
    // Téléphone : « Modifier l'Accueil » est en bas de page. On commence en haut, et « OK » laisse la page où elle est.
    const focus = { preventScroll: telephone.matches };
    if (entree && telephone.matches) scrollTo(0, 0);
    if (on) $('[data-dw="move"]', grid())?.focus(focus);
    else [...document.querySelectorAll("[data-dash-edit]")].find((button) => button.getClientRects().length)?.focus(focus);
  }

  // --- Téléphone : « Aujourd'hui » (src/dashboard/jour.rs) à la place des widgets -----

  // Les widgets cachés derrière ne se chargent pas.
  document.addEventListener("htmx:beforeRequest", (event) => {
    const { elt } = event.detail;
    if (elt.matches(".dw > .widget-body") && !elt.getClientRects().length) event.preventDefault();
  });

  /** Remet la journée à l'heure (cours en cours, notes, tâches), sauf si on est en train de s'en servir. */
  function refreshJour() {
    const corps = $("#jour-corps");
    if (document.hidden || !corps?.getClientRects().length || corps.hasAttribute("hx-get")) return;
    if (corps.contains(document.activeElement) || $("dialog[open]", corps)) return;
    htmx.ajax("GET", "/widgets/aujourdhui", { source: "#jour-corps", target: "#jour-corps", swap: "outerHTML" });
  }
  setInterval(refreshJour, 5 * 60 * 1000);
  document.addEventListener("visibilitychange", refreshJour);

  // --- Clics -------------------------------------------------------------

  document.addEventListener("click", async (event) => {
    const target = event.target.closest(
      "[data-dash-edit], [data-dash-done], [data-dash-add], [data-dash-close], [data-dash-reset], [data-dash-pick], [data-dw]",
    );
    if (!target || !dash()?.contains(target)) return;

    if (target.matches("[data-dash-edit]")) return setEditing(true);
    if (target.matches("[data-dash-done]")) return setEditing(false);
    if (target.matches("[data-dash-add]")) {
      await setEditing(true);
      syncCatalog();
      return $("[data-dash-catalog]")?.showModal();
    }
    if (target.matches("[data-dash-close]")) return $("[data-dash-catalog]")?.close();
    if (target.matches("[data-dash-reset]")) {
      const tel = telephone.matches;
      if (!confirm(tel ? "Revenir à Aujourd'hui ? Les widgets choisis pour le téléphone sont retirés." : "Revenir à la disposition par défaut pour cet espace ?")) return;
      await send("", false);
      await reloadGrid();
      return tel ? setEditing(false) : undefined;
    }
    if (target.matches("[data-dash-pick]")) {
      const { kind, w, h } = target.dataset;
      $("[data-dash-catalog]")?.close();
      await send([layout(), `${kind}:${w}x${h}`].filter(Boolean).join(","), false);
      await reloadGrid();
      grid().querySelector(`.dw[data-kind="${kind}"]`)?.scrollIntoView({ block: "nearest" });
      return;
    }

    const widget = target.closest(".dw");
    if (!widget || !editing()) return;
    if (target.dataset.dw === "size") {
      if (resize(widget, +target.dataset.w, +target.dataset.h)) {
        save();
        reloadBody(widget);
      }
    } else if (target.dataset.dw === "remove") {
      const next = widget.nextElementSibling ?? widget.previousElementSibling;
      widget.remove();
      save();
      syncCatalog();
      $('[data-dw="move"]', next ?? document)?.focus();
      if (widgets().length === 0) reloadGrid();
    }
  });

  // --- Glisser : déplacer (poignée) ou agrandir (coin) ------------------

  let drag = null;

  document.addEventListener("pointerdown", (event) => {
    if (!editing() || event.button > 0) return;
    const handle = event.target.closest('[data-dw="move"], [data-dw="resize"]');
    const widget = handle?.closest(".dw");
    if (!widget) return;
    event.preventDefault();
    handle.setPointerCapture?.(event.pointerId);

    // Pas d'une colonne et d'une rangée, écarts compris, pour l'agrandissement.
    // Les mesures du CSS ignorent le zoom de l'interface (taille réglable),
    // le pointeur non : `zoom` ramène tout à l'échelle de l'écran.
    const style = getComputedStyle(grid());
    const width = grid().getBoundingClientRect().width;
    const zoom = width / (parseFloat(style.width) || width);
    const columns = style.gridTemplateColumns.split(" ").length;
    const gap = (parseFloat(style.columnGap) || 0) * zoom;
    const rowGap = (parseFloat(style.rowGap) || 0) * zoom;
    drag = {
      mode: handle.dataset.dw,
      widget,
      x: event.clientX,
      y: event.clientY,
      w: +widget.dataset.w,
      h: +widget.dataset.h,
      stepX: (width - gap * (columns - 1)) / columns + gap,
      stepY: (parseFloat(style.gridAutoRows) || 140) * zoom + rowGap,
      changed: false,
      colonne: style.display === "block",
    };
    widget.classList.add("dragging");
  });

  document.addEventListener("pointermove", (event) => {
    if (!drag) return;
    if (drag.mode === "resize") {
      const w = drag.w + Math.round((event.clientX - drag.x) / drag.stepX);
      const h = drag.h + Math.round((event.clientY - drag.y) / drag.stepY);
      if (resize(drag.widget, w, h)) drag.changed = true;
      return;
    }
    // Déplacer : le widget prend la place de celui qu'on survole, avant ou
    // après lui selon le côté où se trouve le pointeur.
    const over = document.elementFromPoint(event.clientX, event.clientY)?.closest(".dw");
    if (!over || over === drag.widget || !grid().contains(over)) return;
    const box = over.getBoundingClientRect();
    // Téléphone : les widgets sont en colonne et la poignée à droite, seule la hauteur compte.
    const x = drag.colonne ? 0.5 : (event.clientX - box.left) / box.width;
    const after = x + (event.clientY - box.top) / box.height > 1;
    const sibling = after ? over.nextElementSibling : over.previousElementSibling;
    if (sibling === drag.widget) return;
    over[after ? "after" : "before"](drag.widget);
    drag.changed = true;
  });

  function endDrag() {
    if (!drag) return;
    const { widget, mode, changed } = drag;
    drag = null;
    widget.classList.remove("dragging");
    if (!changed) return;
    save();
    if (mode === "resize") reloadBody(widget);
  }
  document.addEventListener("pointerup", endDrag);
  document.addEventListener("pointercancel", endDrag);

  // --- Clavier sur la poignée : flèches pour déplacer, Maj + flèches pour la taille

  document.addEventListener("keydown", (event) => {
    const handle = event.target.closest?.('[data-dw="move"]');
    if (!handle || !editing()) return;
    const widget = handle.closest(".dw");
    const keys = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
    const step = keys[event.key];
    if (!step) return;
    event.preventDefault();
    if (event.shiftKey) {
      if (resize(widget, +widget.dataset.w + step[0], +widget.dataset.h + step[1])) {
        save();
        reloadBody(widget);
      }
      return;
    }
    const backward = step[0] + step[1] < 0;
    const sibling = backward ? widget.previousElementSibling : widget.nextElementSibling;
    if (!sibling?.classList.contains("dw")) return;
    sibling[backward ? "before" : "after"](widget);
    handle.focus();
    save();
  });

  // --- Widget Calendrier : à son arrivée, la grille s'ouvre sur l'heure en
  // cours (ou sur le premier cours de la période), et la colonne du jour
  // vient à l'écran si la semaine défile de côté.

  function placeCalendar() {
    const scroller = $("#w-calendar .cal-scroll:not([data-placed])");
    if (!scroller) return;
    scroller.dataset.placed = "";
    const box = scroller.getBoundingClientRect();
    // Les positions à l'écran sont zoomées (taille de l'interface), le
    // défilement non : on divise par le zoom.
    const zoom = box.height / (scroller.clientHeight || box.height);
    const heads = $(".cal-heads", scroller)?.offsetHeight ?? 0;
    // Le plus tôt de « l'heure courante moins 1 h » et « le premier événement
    // d'aujourd'hui moins 30 min » : les événements du jour restent visibles.
    const top = (el) => (el.getBoundingClientRect().top - box.top) / zoom + scroller.scrollTop;
    const hours = scroller.querySelectorAll(".cal-hours span");
    const hour = hours.length > 1 ? (hours[1].getBoundingClientRect().top - hours[0].getBoundingClientRect().top) / zoom : 48;
    const now = $("[data-nowline]:not([hidden])", scroller);
    const todays = [...scroller.querySelectorAll(".cal-col.is-today .ev")].map(top);
    const marks = [...todays.map((y) => y - hour / 2), ...(now ? [top(now) - hour] : [])];
    if (!marks.length) {
      const first = $(".ev", scroller);
      if (first) marks.push(top(first) - hour / 2);
    }
    if (marks.length) scroller.scrollTop = Math.max(0, Math.min(...marks) - heads);
    const today = $(".cal-dayhead.is-today", scroller);
    const corner = $(".cal-corner", scroller);
    if (today && corner) scroller.scrollLeft = Math.max(0, today.offsetLeft - corner.offsetWidth);
  }
  // --- Un widget ne défile pas : les éléments de liste qui dépassent sont
  // cachés en partant de la fin, et une ligne « + N de plus » le dit. Le
  // calendrier, lui, est placé (placeCalendar).
  //
  // Un widget qui a son propre compteur (« 5 fichiers dans cet espace »,
  // « 1 sur 3 terminée ») y ajoute « + N de plus » ; les autres posent une
  // ligne « + N de plus » juste après la liste coupée. Seuls les <li> d'une liste
  // marquée data-fit peuvent partir (pas ceux d'un bloc sans liste data-fit : état, formulaire).
  //
  // Au moins un élément reste : dans un petit widget, c'est la ligne de pied
  // qui part, pas le contenu.
  //
  // Cachés, pas retirés : la place change (fenêtre, annonce dépliée, mode édition), et tout se refait
  // sans rien redemander au serveur.

  function fit(body) {
    body.dataset.fitted = "";
    const items = [...body.querySelectorAll("[data-fit] > li")];
    const count = body.querySelector(".widget-count");
    body.querySelector("[data-suite]")?.remove();
    for (const element of [...items, ...body.querySelectorAll("[data-fit], .widget-count")]) element.hidden = false;
    const overflows = () => body.scrollHeight > body.clientHeight + 1;
    if (!overflows()) return;
    // Dans le pied s'il y en a un, qui garde le reste (l'aile de la journée finie).
    const suite = document.createElement(count ? "span" : "p");
    suite.dataset.suite = "";
    if (count) count.append(suite);
    else suite.className = "widget-more";
    let hidden = 0;
    while (overflows() && items.length > 1) {
      const item = items.pop();
      const list = item.parentElement;
      if (!count && !hidden) list.after(suite);
      item.hidden = true;
      if (!list.querySelector(":scope > li:not([hidden])")) list.hidden = true;
      hidden += 1;
      suite.textContent = `${count ? " · " : ""}+ ${hidden} de plus`;
    }
    // Toujours trop haut avec un seul élément : la ligne de pied part. Ce qui
    // dépasse encore est coupé par le widget (overflow hidden).
    if (overflows()) (count ?? suite).hidden = true;
  }

  // --- « Aujourd'hui », au téléphone : la page tient dans l'écran. Les dernières lignes de la liste la plus
  // longue (les cours à venir, « À faire », « Dernières notes ») sont cachées, une par liste reste, et le lien du titre dit
  // combien il en manque. Si ça ne suffit pas : les vides se resserrent, « Dernières notes » s'efface, puis
  // « Agenda mis à jour ». Au bout, la page défile, avec tout le reste.
  function ajusterJour() {
    const corps = $("#jour-corps:not([hx-get])");
    if (!corps?.getClientRects().length) return;
    // « Mercredi 30 décembre » : un peu plus petit s'il lui faut deux lignes, sinon la page défile ce jour-là.
    const titre = $(".dash-ios-date");
    titre.classList.remove("date-longue");
    titre.classList.toggle("date-longue", titre.offsetHeight > 1.5 * parseFloat(getComputedStyle(titre).lineHeight));
    const listes = [...corps.querySelectorAll(":scope > .dw > .widget-body > :is(.jour-cours, .tasks, .jour-notes)")].map((ul) => ({
      ul,
      lignes: [...ul.children],
      pied: ul.parentElement.querySelector(".jour-pied:not(.day-done)"),
      lien: $(".card-link", ul.closest(".dw")),
    }));
    const vues = (l) => l.lignes.filter((li) => !li.hidden).length;
    const poser = (l, combien) => {
      l.lignes.forEach((li, i) => (li.hidden = i >= combien));
      if (l.pied) l.pied.hidden = combien < l.lignes.length;
      l.lien?.querySelector("[data-suite]")?.remove();
      if (combien === l.lignes.length) return;
      const reste = l.lignes.length - combien + (+l.pied?.dataset.reste || 0);
      const suite = document.createElement("span");
      suite.dataset.suite = "";
      suite.textContent = `+ ${reste} de plus ·`;
      l.lien.prepend(suite);
    };
    const depasse = () => document.documentElement.scrollHeight > innerHeight + 1;
    const tout = () => listes.forEach((l) => poser(l, l.lignes.length));
    const reduire = () => {
      tout();
      while (depasse()) {
        const l = listes.filter((x) => vues(x) > 1 && x.lien).sort((a, b) => vues(b) - vues(a))[0];
        if (!l) return false;
        poser(l, vues(l) - 1);
      }
      return true;
    };
    const notes = $(".jour-notes", corps)?.closest(".dw");
    const maj = $(".jour-maj", corps);
    const jour = corps.closest(".jour"); // htmx rend à #jour-corps ses attributs d'arrivée
    for (const pas of [0, 1, 2, 3]) {
      jour.classList.toggle("jour-serre", pas > 0);
      if (notes) notes.hidden = pas > 1;
      if (maj) maj.hidden = pas > 2;
      if (reduire()) return;
    }
    jour.classList.remove("jour-serre");
    if (maj) maj.hidden = false;
    tout();
  }

  // La grille change de hauteur avec la fenêtre, le rail ou une annonce dépliée.
  const place = new ResizeObserver(() => {
    for (const body of document.querySelectorAll(".dw > .widget-body[data-fitted]")) fit(body);
  });

  function settle() {
    placeCalendar();
    for (const body of document.querySelectorAll(".dw .widget-body:not([data-fitted]):not(.widget-cal)")) {
      // Le squelette de chargement n'est pas un contenu à ajuster.
      if (!body.hasAttribute("hx-get")) fit(body);
    }
    if (grid()) place.observe(grid());
  }
  document.addEventListener("htmx:afterSettle", settle);
  // Dès l'arrivée, avant que la page ne se dessine.
  document.addEventListener("htmx:afterSwap", ajusterJour);

  // De l'ordinateur au téléphone, ou l'inverse (tablette tournée, fenêtre étroite) : la grille de l'autre écran.
  telephone.addEventListener("change", () => {
    if (!dash()) return;
    dash().classList.remove("editing");
    reloadGrid();
  });

  // Seule la largeur compte pour « Aujourd'hui » : sur iPhone, la barre d'adresse qui se replie change la
  // hauteur à chaque défilement.
  let lastWidth = window.innerWidth;
  window.addEventListener("resize", () => {
    if (window.innerWidth === lastWidth) return;
    lastWidth = window.innerWidth;
    ajusterJour();
  });

  // Échap quitte le mode édition (le catalogue ouvert se ferme d'abord, seul).
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && editing() && !$("[data-dash-catalog]")?.open) setEditing(false);
  });
})();
