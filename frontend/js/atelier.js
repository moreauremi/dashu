// Micro-interactions « Atelier » (voir PROMPT de la refonte, et le CSS de
// app.css, section « Micro-interactions »).
//
// 1. Case à cocher (toute `.check` : widget, Kanban, détail, sous-tâches) :
//    l'état est posé dès le clic (aria-checked, .is-done) ; la coche se trace
//    et le titre se barre en CSS. Le remplacement htmx est retardé le temps de
//    l'animation (swapOverride), et ce qui arrive est déjà dans l'état final.
// 2. Silhouette de chargement (tout `.skeleton`) : elle reste au moins un
//    court instant à l'écran, puis s'efface avant que le contenu n'arrive.
// 3. Chiffres qui roulent : l'heure et les compteurs (tâches, colonnes du
//    Kanban, quota). Seul le chiffre qui change monte ou descend.
// 4. Ajout rapide (`form.task-add` : widget, Kanban, sous-tâches) : le texte
//    se dissout, la nouvelle ligne apparaît en fondu, le + devient ✓.
// 5. Journée finie : la dernière tâche du widget vient d'être cochée, l'aile
//    du logo se dessine (app.css, aile-trace).
// 6. Entrée de page : une seule par page. Une action qui recharge la même
//    page (case cochée, ajout) pose `data-still` sur #app : rien ne rejoue.
// 7. Hublot des pages vides : ses mouvements gardent la même horloge d'une page à l'autre.
//
// Tout passe par des écouteurs sur `document` : ils survivent aux changements
// de page de htmx, qui remplacent le contenu de <body>. Pas de style en ligne
// (CSP) : seulement des attributs `data-` (htmx recopie `class` à la fin d'un
// échange, ce qui effacerait une classe posée ici) et element.animate().
(() => {
  "use strict";
  if (window.dashuAtelier) return;
  window.dashuAtelier = true;

  // Durée de l'animation de la case : la coche finit à 260 ms, le trait du
  // titre à 280 ms ; htmx remplace la page ou le widget juste après.
  const CHECK_MS = 300;
  // La silhouette reste au moins ce temps à l'écran, puis chaque widget suit
  // le précédent de STEP_MS (six au plus), et elle s'efface en LEAVE_MS.
  const SILHOUETTE_MS = 260;
  const STEP_MS = 60;
  const LEAVE_MS = 160;
  // Durée d'un chiffre qui roule (CSS : atelier-roll-*), avec une marge.
  const ROLL_MS = 360;
  // Ajout : le texte se dissout en DISSOLVE_MS (atelier-dissolve), le ✓ reste
  // ADDED_MS avant de redevenir +.
  const DISSOLVE_MS = 220;
  const ADDED_MS = 1100;

  const ROW = ".task, .board-card";
  const COUNTERS = ".widget-count, .board-col-head .chip-count, .board-tabs .chip-count, .quota-label";

  // « Réduire les animations » : réglage du système ou du compte dashu.
  const reducedMotion = () =>
    matchMedia("(prefers-reduced-motion: reduce)").matches ||
    document.querySelector('#app[data-motion="reduced"]') !== null;

  // Moment où la page devient visible. Au premier chargement, l'écran de
  // lancement la cache 1,5 s (splash-out, app.css) ; ensuite, chaque
  // changement de page htmx la montre aussitôt.
  let shownAt = document.querySelector("[data-splash]") ? 1500 : performance.now();

  // Éléments dont le premier chargement est en cours (ids), pour l'apparition.
  const revealing = new Set();
  // Texte des compteurs avant un échange, pour faire rouler ce qui change.
  let counts = null;
  // Ajout en cours : formulaire, moment de l'envoi, lignes déjà là, rang du formulaire.
  let adding = null;
  // Une case vient d'être cochée (pas décochée).
  let checked = false;
  // La page qui arrive est celle qu'on quitte (action, pas navigation).
  let still = false;

  /** Clé d'une ligne (tâche, carte) : de quoi reconnaître celles qui existaient. */
  const rowKey = (row) => {
    const box = row.querySelector(".check");
    return row.dataset.task ?? box?.getAttribute("hx-post") ?? box?.form?.getAttribute("action");
  };
  const rowKeys = () => new Set([...document.querySelectorAll(ROW)].map(rowKey));
  const addForms = () => [...document.querySelectorAll("form.task-add")];
  /** La case que l'élément `elt` (la case, ou son formulaire) fait basculer. */
  const checkOf = (elt) => (elt.matches(".check") ? elt : elt.matches("form") ? elt.querySelector(".check") : null);

  // --- Chiffres qui roulent --------------------------------------------------

  /** Écrit `next` dans `el` ; les nombres qui diffèrent de `prev` roulent. */
  function roll(el, prev, next) {
    const before = prev.split(/(\d+)/);
    const after = next.split(/(\d+)/);
    const frag = document.createDocumentFragment();
    let changed = false;
    after.forEach((part, i) => {
      const old = before[i];
      if (!/^\d+$/.test(part) || old === undefined || old === part || !/^\d+$/.test(old)) {
        frag.append(part);
        return;
      }
      const dir = Number(part) > Number(old) ? "up" : "down";
      // Même longueur : seuls les chiffres changés roulent (14:05 → 14:06).
      const pairs = old.length === part.length ? [...part].map((c, j) => [old[j], c]) : [[old, part]];
      for (const [o, n] of pairs) {
        if (o === n) {
          frag.append(n);
          continue;
        }
        changed = true;
        const box = document.createElement("span");
        box.className = "roll";
        box.dataset.dir = dir;
        const inn = document.createElement("span");
        inn.className = "roll-in";
        inn.textContent = n;
        // Le chiffre sortant n'est pas lu : le lecteur d'écran ne voit que le nouveau.
        const out = document.createElement("span");
        out.className = "roll-out";
        out.setAttribute("aria-hidden", "true");
        out.textContent = o;
        box.append(inn, out);
        frag.append(box);
      }
    });
    if (!changed) return;
    el.dataset.rolled = next;
    el.replaceChildren(frag);
    // L'animation finie, on remet du texte simple.
    setTimeout(() => {
      if (el.isConnected && el.dataset.rolled === next && el.querySelector(".roll")) el.textContent = next;
    }, ROLL_MS);
  }

  /** Les compteurs de la page, dans l'ordre : leur texte avant l'échange. */
  const countTexts = () => [...document.querySelectorAll(COUNTERS)].map((el) => el.textContent);

  /** Après l'échange, ceux dont le texte a changé roulent. Seulement si la
   *  liste est la même (même nombre de compteurs, dans le même ordre). */
  function rollCounts() {
    const before = counts;
    counts = null;
    const now = [...document.querySelectorAll(COUNTERS)];
    if (!before || before.length !== now.length || reducedMotion()) return;
    now.forEach((el, i) => {
      if (before[i] !== el.textContent) roll(el, before[i], el.textContent);
    });
  }

  // --- 1. Case à cocher -----------------------------------------------------

  // Phase de capture : l'état visuel change avant que htmx n'envoie la requête.
  document.addEventListener(
    "click",
    (event) => {
      const box = event.target instanceof Element ? event.target.closest(".check") : null;
      // Une case sans requête (guide de style) n'a rien à confirmer.
      if (!box || !(box.hasAttribute("hx-post") || box.form)) return;
      const checked = box.getAttribute("aria-checked") !== "true";
      box.setAttribute("aria-checked", String(checked));
      box.closest(ROW)?.classList.toggle("is-done", checked);
      box.dataset.pending = String(checked);
    },
    true,
  );

  // Requête refusée ou serveur injoignable : la case reprend son état d'avant.
  document.addEventListener("htmx:afterRequest", (event) => {
    const elt = event.detail.requestConfig?.elt;
    if (!(elt instanceof Element)) return;
    if (!event.detail.successful) {
      if (adding && elt.matches("form.task-add")) {
        elt.querySelector("[data-dissolve]")?.removeAttribute("data-dissolve");
        adding = null;
      }
      const box = checkOf(elt);
      if (box?.dataset.pending !== undefined) {
        const checked = box.dataset.pending !== "true";
        box.setAttribute("aria-checked", String(checked));
        box.closest(ROW)?.classList.toggle("is-done", checked);
        delete box.dataset.pending;
      }
    }
  });

  document.addEventListener("htmx:beforeSwap", (event) => {
    const target = event.detail.target;
    if (!(target instanceof Element)) return;
    // L'élément qui a lancé la requête (l'événement, lui, part de la cible).
    const elt = event.detail.requestConfig?.elt;
    const calm = reducedMotion();
    const page = target === document.body;

    /** Retarde le remplacement de `ms`, en gardant le style d'échange de l'élément. */
    const later = (ms) => {
      const base = elt.closest("[hx-swap]")?.getAttribute("hx-swap") ?? "innerHTML";
      event.detail.swapOverride = `${base} swap:${Math.round(ms)}ms`;
    };

    if (elt instanceof Element) {
      // Un lien change de page : pas de roulement, c'est une autre liste. Le
      // reste (case, ajout, glisser) agit sur la page ou le fragment courant.
      if (!(elt instanceof HTMLAnchorElement)) counts = countTexts();
      // Même adresse qu'avant : une action recharge la page, elle n'y entre pas.
      if (page && event.detail.xhr?.responseURL) {
        const next = new URL(event.detail.xhr.responseURL);
        still = next.pathname + next.search === location.pathname + location.search;
      }
      checked = checkOf(elt)?.dataset.pending === "true";
      // Réponse à une case cochée : on laisse l'animation finir avant de remplacer.
      if (!calm && checkOf(elt)?.dataset.pending !== undefined) later(CHECK_MS);
      // Ajout : le remplacement attend la fin de la dissolution.
      if (adding && elt.matches("form.task-add")) {
        adding.swapping = true;
        const left = adding.at + DISSOLVE_MS - performance.now();
        if (!calm && left > 0) later(left);
      }
    }

    // Premier chargement : la silhouette reste un instant, puis s'efface
    // avant que le contenu ne prenne sa place.
    const skeleton = target.querySelector(":scope > .skeleton");
    if (!skeleton) return;
    if (target.id) revealing.add(target.id);
    counts = null;
    if (calm) return;
    const cards = [...document.querySelectorAll(".dw")];
    const rank = Math.min(Math.max(cards.indexOf(target.closest(".dw")), 0), 5);
    const wait = Math.max(0, shownAt + SILHOUETTE_MS + rank * STEP_MS - performance.now());
    event.detail.swapOverride = `outerHTML swap:${Math.round(wait + LEAVE_MS)}ms`;
    setTimeout(() => {
      // L'opacité de départ est celle du moment (la silhouette respire).
      skeleton.animate([{ opacity: getComputedStyle(skeleton).opacity }, { opacity: 0 }], {
        duration: LEAVE_MS,
        easing: "ease-out",
        fill: "forwards",
      });
    }, wait);
  });

  // --- 4. Ajout rapide --------------------------------------------------------

  // À l'envoi, le texte tapé se dissout (le champ garde sa valeur, déjà
  // partie avec la requête).
  document.addEventListener("htmx:beforeRequest", (event) => {
    const form = event.detail.elt;
    if (!(form instanceof Element) || !form.matches("form.task-add")) return;
    adding = { form, at: performance.now(), keys: rowKeys(), rank: addForms().indexOf(form), swapping: false };
    if (!reducedMotion()) form.querySelector('input[name="title"]')?.setAttribute("data-dissolve", "");
  });

  // 7. Le hublot (pages vides) : d'une page vide à l'autre, ses mouvements reprennent là où
  //    ils en étaient (la même horloge, celle du premier hublot montré) au lieu de repartir de
  //    zéro, et il ne se rallume pas : seul le premier s'allume (app.css, « Le hublot »).
  let horloge = null;
  const caler = () => {
    for (const a of document.getAnimations()) {
      if (!a.effect?.target?.closest?.(".hublot")) continue;
      if (a.effect.getTiming().iterations === Infinity) a.startTime = horloge ??= document.timeline.currentTime; // a.startTime est encore vide avant le premier affichage
      else if (horloge !== null && /^hublot-(allume|eteint)$/.test(a.animationName)) a.finish();
    }
  };
  document.addEventListener("htmx:afterSwap", caler);
  document.addEventListener("DOMContentLoaded", caler);

  // afterSwap part juste après l'insertion, avant le premier affichage : les
  // marques sont posées à temps, sans image intermédiaire.
  document.addEventListener("htmx:afterSwap", (event) => {
    const page = event.detail.target === document.body;
    if (page) {
      // Nouvelle page : la silhouette compte à partir de maintenant.
      shownAt = performance.now();
      document.getElementById("app")?.toggleAttribute("data-still", still);
      // Un changement de page n'est pas une action : rien ne roule.
      if (!still) counts = null;
      still = false;
    } else {
      for (const id of revealing) {
        const body = document.getElementById(id);
        if (body && !body.querySelector(":scope > .skeleton")) {
          revealing.delete(id);
          if (!reducedMotion()) body.dataset.reveal = "";
        }
      }
    }
    rollCounts();

    // Présente seulement quand il ne reste rien à cocher (_tasks.html) ; sur la page Tâches, c'est le hublot posé.
    if (checked && !reducedMotion()) document.querySelector(':is(#w-tasks, #jour-taches, #rail-taches) .day-done .aile-fin, .board-col[data-status="todo"] .hublot[data-pose]')?.setAttribute("data-envol", "");
    checked = false;

    // Une ligne ajoutée apparaît, le bouton + devient ✓ un instant. Rien de
    // nouveau (titre refusé) : pas de ✓.
    // Un autre morceau de la page peut arriver entre la réponse et le remplacement : il ne compte pas.
    if (!adding?.swapping || event.detail.requestConfig?.elt !== adding.form) return;
    const { keys, rank } = adding;
    adding = null;
    if (reducedMotion()) return;
    const fresh = [...document.querySelectorAll(ROW)].filter((row) => !keys.has(rowKey(row)));
    const submit = addForms()[rank]?.querySelector('button[type="submit"]');
    if (fresh.length === 0 || !submit) return;
    fresh.forEach((row) => row.setAttribute("data-new", ""));
    submit.setAttribute("data-added", "");
    setTimeout(() => submit.removeAttribute("data-added"), ADDED_MS);
  });
})();
