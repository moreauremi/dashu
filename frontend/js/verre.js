// Verre du téléphone (moins de 861 px) : ce que le CSS ne fait pas seul. Voir
// « Interface du téléphone » dans static/css/app.css, et la maquette v12 à v14.
//
//  - la pastille de la barre d'onglets glisse d'un onglet à l'autre en ressort ;
//  - l'en-tête sait quand la page a défilé (une sentinelle, un IntersectionObserver :
//    aucun écouteur de défilement) ; la pastille d'espace se replie alors en rond,
//    et la barre d'onglets, sur les pages qui le demandent (data-mini), en deux ronds ;
//  - le genre de navigation (onglet, ou page empilée) est posé sur <html> pour les
//    View Transitions : un onglet change sans animation, une page glisse, « < » la
//    fait repartir en sens inverse.
//
// Le CSS donne toujours l'état final ; ici, des animations (Web Animations) vont de
// l'ancienne forme à la nouvelle. Rien n'est calculé à chaque image. Testé par
// node tests/js/verre.mjs (les fonctions pures) et tests/js/verre-ios.mjs (le navigateur).

export const PHONE = "(max-width: 860px)";
export const MORPH = "cubic-bezier(0.32, 0.72, 0, 1)";
export const MORPH_MS = 360;

/**
 * Images clés du ressort de la pastille : un ressort sous-amorti calculé une fois,
 * étiré dans le sens du mouvement, avec un léger rebond à l'arrivée. `dx` : du centre
 * de l'onglet d'arrivée à celui de l'onglet quitté, en px ; `avant`, `apres` : leurs largeurs.
 */
export function ressort(dx, avant, apres) {
  const z = 0.62;
  const w = 21;
  const wd = w * Math.sqrt(1 - z * z);
  const T = 0.46;
  const N = 18;
  const amp = Math.min(0.75, 0.2 + (0.13 * Math.abs(dx)) / apres);
  const sg = dx < 0 ? 1 : -1;
  const vit = (t) => ((w * w) / wd) * Math.exp(-z * w * t) * Math.sin(wd * t);
  let vmax = 0;
  for (let i = 0; i <= N; i++) vmax = Math.max(vmax, Math.abs(vit((T * i) / N)));
  const images = [];
  for (let i = 0; i <= N; i++) {
    const t = (T * i) / N;
    const reste = i === N ? 0 : Math.exp(-z * w * t) * (Math.cos(wd * t) + ((z * w) / wd) * Math.sin(wd * t));
    const v = vit(t);
    const s = i === N ? 1 : 1 + (amp * Math.abs(v)) / vmax;
    const tx = dx * reste + ((v * sg >= 0 ? 1 : -1) * (s - 1) * apres) / 2;
    const sx = s * (1 + (avant / apres - 1) * reste);
    images.push({ transform: `translateX(${tx.toFixed(2)}px) scale(${sx.toFixed(3)}, ${(1 - 0.2 * (s - 1)).toFixed(3)})` });
  }
  return { images, duree: T * 1000 };
}

/** Un chemin sans l'espace de l'onglet : /e/perso/notes et /notes sont la même page. */
export const sansEspace = (chemin) => chemin.replace(/^\/e\/[a-z0-9-]+(?=\/|$)/, "") || "/";

/**
 * Genre de navigation d'un changement de page : « tab » (barre d'onglets : sans
 * animation), « retour » (« < », ou une page parente : elle glisse en sens inverse),
 * « empile » (lien ou formulaire qui ouvre une autre page : elle glisse), sinon « »
 * (même page : filtre, réglage enregistré). `el` est l'élément touché (ou null) ;
 * `de` et `vers`, les adresses quittée et ouverte.
 */
export function genreNav(el, de, vers) {
  if (!el?.closest) return "";
  if (el.closest(".tabbar, .minibar")) return "tab";
  if (el.closest("a[data-retour]")) return "retour";
  if (el.closest("form[action='/space']")) return "";
  if (el.closest("a.ios-row")) return "empile"; // un dossier : même chemin, autre « ?dossier= »
  if (!el.closest("a[href], form")) return "";
  const [a, b] = [de, vers].map((x) => sansEspace(x.split(/[?#]/)[0]));
  if (a === b) return "";
  return a.startsWith(`${b}/`) ? "retour" : "empile";
}

// ------------------------------------------------------------------ navigateur

const $ = (selector, root = document) => root.querySelector(selector);
const phone = () => matchMedia(PHONE).matches;
const calme = () =>
  matchMedia("(prefers-reduced-motion: reduce)").matches || document.getElementById("app")?.dataset.motion === "reduced";

let dernier = { el: null, t: 0 };
let place = null; // onglet actif de la page d'avant : { centre, largeur }
let observateur = null;
let mini = false;
let initial = true;

const tabbar = () => document.getElementById("tabbar");
const app = () => document.getElementById("app");

function aAnimer() {
  return phone() && !initial;
}

/** Pastille de la barre : de sa place d'avant à l'onglet actif, en ressort (compositeur seulement). */
function deplacerPastille(onglet, avant, apres) {
  // Largeur nulle : la barre est cachée (une conversation ouverte), rien à animer.
  if (avant.centre === apres.centre || !apres.largeur || calme()) return;
  const { images, duree } = ressort(avant.centre - apres.centre, avant.largeur, apres.largeur);
  onglet.animate(images, { duration: duree, easing: "linear", pseudoElement: "::before" });
  $(".ico", onglet)?.animate(
    [{ transform: "scale(1)" }, { transform: "scale(1.15)", offset: 0.35 }, { transform: "scale(1)" }],
    { duration: 340, easing: "cubic-bezier(0.3, 0.7, 0.4, 1)" },
  );
}

/** Pastille d'espace : capsule → rond (clip-path, sans largeur animée), à l'inverse au retour. */
function replierPastille(nav, replie) {
  const b = $(".pastille", nav);
  // data-rond : la pastille est déjà un rond, page défilée ou non.
  if (!b || !b.getClientRects().length || nav.hasAttribute("data-rond") || calme()) return;
  const dot = $(".dot", b);
  const lbl = $(".lbl", b);
  const chev = $(".i", b);
  b.classList.add("mph");
  const W = b.offsetWidth;
  const d = MORPH_MS;
  const ordre = (plein, petit) => (replie ? [plein, petit] : [petit, plein]);
  const rond = `inset(0px 0px 0px ${W - 44}px round 22px)`;
  const plein = "inset(0px 0px 0px 0px round 22px)";
  const o = { duration: d, easing: MORPH, fill: "forwards" };
  const tenir = [
    b.animate({ clipPath: ordre(plein, rond) }, o),
    dot.animate({ transform: ordre("translateX(0px)", `translateX(${W - 41}px)`) }, o),
  ];
  const fin = () => {
    b.classList.remove("mph");
    tenir.forEach((x) => x.cancel());
  };
  tenir[0].finished.then(fin, fin);
  // Libellé et chevron : fondu et léger rétrécissement pendant le resserrement.
  const sorti = { opacity: 0, transform: "scale(0.8)" };
  const entre = { opacity: 1, transform: "scale(1)" };
  for (const e of [lbl, chev]) {
    e?.animate(
      replie
        ? [{ ...entre, offset: 0 }, { ...sorti, offset: 0.5 }, { ...sorti, offset: 1 }]
        : [{ ...sorti, offset: 0 }, { ...sorti, offset: 0.4 }, { ...entre, offset: 1 }],
      { duration: d, easing: MORPH },
    );
  }
}

/** Barre d'onglets → rond de l'onglet actif et loupe ; la capsule de recherche se resserre aussi. */
function replierBarre(replie) {
  const bar = tabbar();
  if (!bar?.animate) return;
  const d = MORPH_MS;
  const o = { duration: d, easing: MORPH };
  if (calme()) {
    for (const e of [bar, $(".minibar")]) e?.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 150, easing: "linear" });
    return;
  }
  const W = bar.offsetWidth;
  const plein = "inset(0px 0px 0px 0px round 30px)";
  const rond = `inset(6px ${W - 55}px 6px 7px round 24px)`;
  const mi = `inset(3px ${(W - 55) * 0.45}px 3px 4px round 27px)`;
  const vis = { visibility: "visible" };
  bar.animate(
    replie
      ? [{ clipPath: plein, opacity: 1, offset: 0, ...vis }, { clipPath: mi, opacity: 1, offset: 0.6, ...vis }, { clipPath: rond, opacity: 0, offset: 1, ...vis }]
      : [{ clipPath: rond, opacity: 0, offset: 0, ...vis }, { clipPath: mi, opacity: 1, offset: 0.35, ...vis }, { clipPath: plein, opacity: 1, offset: 1, ...vis }],
    o,
  );
  for (const e of bar.querySelectorAll(".tab")) {
    e.animate(
      replie
        ? [{ opacity: 1, offset: 0 }, { opacity: 0, offset: 0.4 }, { opacity: 0, offset: 1 }]
        : [{ opacity: 0, offset: 0 }, { opacity: 0, offset: 0.45 }, { opacity: 1, offset: 1 }],
      o,
    );
  }
  if (replie) {
    $("[data-mb=tab]")?.animate([{ opacity: 0, transform: "scale(0.85)" }, { opacity: 1, transform: "none" }], { duration: d * 0.7, delay: d * 0.3, easing: MORPH, fill: "backwards" });
    $("[data-mb=search]")?.animate([{ opacity: 0, transform: "translateX(-28px) scale(0.6)" }, { opacity: 1, transform: "none" }], { duration: d * 0.8, delay: d * 0.2, easing: MORPH, fill: "backwards" });
  }
  // La capsule de recherche se resserre vers sa loupe avant que la rangée ne s'efface.
  const sc = $(".bar-search .sc");
  if (sc) {
    const w = sc.offsetWidth;
    const f = "inset(0px 0px 0px 0px round 24px)";
    const c = `inset(0px ${w - 48}px 0px 0px round 24px)`;
    sc.animate({ clipPath: replie ? [f, c] : [c, f] }, o);
    $("input", sc)?.animate(
      replie ? [{ opacity: 1, offset: 0 }, { opacity: 0, offset: 0.4 }, { opacity: 0, offset: 1 }] : [{ opacity: 0, offset: 0 }, { opacity: 0, offset: 0.5 }, { opacity: 1, offset: 1 }],
      o,
    );
  }
}

function plierBarre(m) {
  if (m === mini) return;
  mini = m;
  tabbar()?.classList.toggle("mini", m);
  app()?.classList.toggle("mini", m);
  if (m) {
    // Le rond de gauche porte l'icône de l'onglet actif (celle de « Plus » si aucun ne l'est).
    const icone = ($(".tab[aria-current] .ico") || $(".tab-plus .ico"))?.innerHTML ?? "";
    const rond = $("[data-mb=tab]");
    if (rond) rond.innerHTML = icone;
  }
  if (aAnimer()) replierBarre(m);
}

/** À chaque nouvelle page : pastille d'onglet, sentinelle de défilement. */
export function initVerre() {
  observateur?.disconnect();
  observateur = null;
  mini = false;
  const onglet = $(".tabbar .tab[aria-current]");
  if (onglet && phone()) {
    const ici = { centre: onglet.offsetLeft + onglet.offsetWidth / 2, largeur: onglet.offsetWidth };
    if (place && !initial) deplacerPastille(onglet, place, ici);
    place = ici;
  }

  const nav = $(".mnav");
  const sentinelle = $(".mnav-s");
  initial = true;
  if (nav && sentinelle) {
    observateur = new IntersectionObserver((entrees) => {
      const sorti = !entrees[entrees.length - 1].isIntersecting;
      const avant = nav.hasAttribute("data-sc");
      nav.toggleAttribute("data-sc", sorti);
      if (avant !== sorti && aAnimer()) replierPastille(nav, sorti);
      // Jamais pendant une recherche : cacher le champ lui ferait perdre le clavier.
      if (nav.hasAttribute("data-mini")) plierBarre(sorti && !$(".bar-search input:focus"));
      initial = false;
    });
    observateur.observe(sentinelle);
  }
  agenda();
  // Pas d'animation pour l'état de départ (page ouverte déjà défilée) : seulement les suivants.
  setTimeout(() => (initial = false), 120);
}

/**
 * Agenda du téléphone : pas de vue Semaine (une ancienne adresse, ou la page par défaut, tombe sur le Jour) ;
 * le Jour se place sur l'heure qu'il est, le Mois sur le mois demandé.
 */
function agenda() {
  const page = $(".cal-page");
  if (!page || !phone()) return;
  if (page.dataset.vue === "semaine") {
    // Comme hx_location (src/spaces/url.rs) : la page du Jour remplace celle de la semaine sans rechargement.
    const jour = page.dataset.dayHref;
    if (!window.htmx) return location.replace(jour);
    history.replaceState(history.state, "", jour);
    return window.htmx.ajax("GET", jour, { source: "#app", target: "body", swap: "innerHTML", headers: { "HX-Boosted": "true" } }).catch(() => location.replace(jour));
  }
  // Après htmx, qui remonte en haut de la page juste après cet appel, dans la même tâche. La marge est dans app.css.
  queueMicrotask(() => {
    if (scrollY === 0) $("[data-mois-courant], [data-nowline]:not([hidden])", page)?.scrollIntoView();
  });
}

// Écouteurs sur `document` : ils survivent aux remplacements de <body> par htmx.
document.addEventListener("click", (e) => {
  if (!(e.target instanceof Element)) return;
  dernier = { el: e.target, t: Date.now() };
  if (e.target.closest("[data-mb=tab]")) plierBarre(false);
  if (e.target.closest("[data-mb=search]")) {
    const champ = $(".bar-search input");
    if (champ?.getClientRects().length) {
      plierBarre(false);
      setTimeout(() => champ.focus(), 0);
    } else $("[data-cmd-open]")?.click();
  }
}, true);
document.addEventListener("submit", (e) => (dernier = { el: e.target, t: Date.now() }), true);

// Appui maintenu : la pastille gonfle sous le doigt.
document.addEventListener("pointerdown", (e) => e.target instanceof Element && e.target.closest(".tabbar")?.classList.add("press"));
for (const type of ["pointerup", "pointercancel"]) document.addEventListener(type, () => tabbar()?.classList.remove("press"));

// Genre de la navigation, juste avant la View Transition ; le glissement d'espace
// (data-slide) n'appartient qu'à la requête qui l'a demandé (changement d'espace
// à l'ordinateur) : un changement d'onglet fait dans les 800 ms qui suivent ne l'hérite pas.
document.addEventListener("htmx:beforeTransition", (e) => {
  const racine = document.documentElement;
  const el = Date.now() - dernier.t < 3000 ? dernier.el : null;
  if (!el?.closest("form[action='/space']")) delete racine.dataset.slide;
  const chemins = e.detail.pathInfo;
  if (phone()) racine.dataset.nav = genreNav(el, location.pathname, chemins?.responsePath || chemins?.finalRequestPath || "");
  else delete racine.dataset.nav;
});

/**
 * « < » qui fait history.back() : htmx redemande la page et la remet sans View Transition ;
 * on l'y enveloppe. Pour ce retour-là seulement : le geste du bord de Safari anime déjà la page.
 */
export function retourGlisse() {
  if (!document.startViewTransition || calme()) return;
  document.addEventListener("htmx:historyCacheMiss", (e) => {
    const { xhr } = e.detail;
    const charger = xhr.onload;
    xhr.onload = () => {
      const racine = document.documentElement;
      delete racine.dataset.slide;
      racine.dataset.nav = "retour";
      document.startViewTransition(() => charger.call(xhr));
    };
  }, { once: true });
}

/**
 * Contrôle segmenté de Tâches (À faire / En cours / Fait) : les trois colonnes sont déjà dans la page,
 * on change celle qui s'affiche sans recharger. La pastille (::before du contrôle) glisse en ressort,
 * le contenu glisse de 18 px en fondu (240 ms). L'adresse suit (replaceState) : un rechargement garde la colonne.
 * Sans JavaScript, le lien recharge la page sur la bonne colonne.
 */
document.addEventListener("click", (e) => {
  const lien = e.target instanceof Element && e.target.closest(".board-tabs > a");
  const board = $(".board");
  if (!lien || !board || !phone() || e.button || e.metaKey || e.ctrlKey) return;
  e.preventDefault();
  e.stopImmediatePropagation(); // sinon htmx suit le lien
  const nav = lien.parentElement;
  const liens = [...nav.children];
  const [de, vers] = [liens.findIndex((a) => a.hasAttribute("aria-current")), liens.indexOf(lien)];
  if (de === vers) return;
  for (const a of liens) if (a === lien) a.setAttribute("aria-current", "true"); else a.removeAttribute("aria-current");
  nav.dataset.column = board.dataset.column = lien.dataset.dropStatus;
  history.replaceState(history.state, "", lien.href);
  // Cocher, déplacer ou ajouter ramène à la colonne affichée, pas à celle du chargement.
  for (const champ of document.querySelectorAll("#main input[name=next]")) champ.value = lien.getAttribute("href");
  if (calme()) return;
  const largeur = (nav.offsetWidth - 6) / 3;
  deplacerPastille(nav, { centre: de * largeur, largeur }, { centre: vers * largeur, largeur });
  board.animate(
    [{ opacity: 0, transform: `translateX(${vers > de ? 18 : -18}px)` }, { opacity: 1, transform: "none" }],
    { duration: 240, easing: "cubic-bezier(0.2, 0.9, 0.1, 1)" },
  );
}, true);
