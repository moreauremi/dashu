// L'île des espaces (ordinateur) : la pastille de l'espace actif coule d'un espace à
// l'autre, sur des ressorts. Le bord de devant part plus vite que celui de derrière :
// elle s'étire, puis se referme. Les icônes changent de couleur à son passage.
//
// Les ressorts vivent hors de la page : un changement d'espace remplace tout le <body>,
// et le mouvement reprend sur la nouvelle île là où il en était, avec sa vitesse. Un
// second clic, ou un balayage au trackpad, le détourne sans le couper.
//
// Le CSS donne l'état de repos ; « .is-mouv » (app.css) n'existe que pendant le mouvement.
// Testé par node tests/js/ile.mjs (les ressorts) et tests/js/ile-ordi.mjs (le navigateur).

const DOIGT = 1800;
const DEVANT = 520;
const DERRIERE = 210;
const SUITE = 300;
const AMORTI = 0.84;
const PAS = 1 / 240;

/** Avance un ressort `{ x, v, but, k }` de `dt` secondes. Rend vrai tant qu'il bouge. */
export function avancer(r, dt) {
  const c = 2 * AMORTI * Math.sqrt(r.k);
  for (let t = dt; t > 1e-6; t -= PAS) {
    const h = Math.min(PAS, t);
    r.v += (r.k * (r.but - r.x) - c * r.v) * h;
    r.x += r.v * h;
  }
  if (Math.abs(r.but - r.x) > 0.2 || Math.abs(r.v) > 6) return true;
  r.x = r.but;
  r.v = 0;
  return false;
}

/** Part (0 à 1) de l'icône [a, b] que couvre la pastille [g, d]. */
export const couvert = (a, b, g, d) => Math.max(0, Math.min(1, (Math.min(b, d) - Math.max(a, g)) / (b - a || 1)));

let etat = null; // le mouvement en cours, ou null
let image = 0;
let avant = 0;

const ile = () => document.querySelector("[data-island]");
const calme = () =>
  matchMedia("(prefers-reduced-motion: reduce)").matches || document.getElementById("app")?.dataset.motion === "reduced";

function propre(el) {
  el.classList.remove("is-mouv");
  for (const x of [el, ...el.querySelectorAll("*")]) if (x.getAttribute("style") !== null) x.removeAttribute("style");
}

/** L'île au repos. Tout se mesure depuis son centre : c'est lui qui ne bouge pas. */
function mesurer(el) {
  // Téléphone, éditeur : cachée. Trop d'espaces pour la largeur : elle défile, sans morphisme.
  if (!el?.getClientRects().length || el.scrollWidth > el.clientWidth + 1) return null;
  const boite = el.getBoundingClientRect();
  const zoom = boite.width / el.offsetWidth || 1;
  const centre = boite.left + boite.width / 2;
  const place = (x) => {
    const r = x.getBoundingClientRect();
    return { g: (r.left - centre) / zoom, d: (r.right - centre) / zoom };
  };
  const boutons = [...el.querySelectorAll(".isl-btn, .isl-plus")].map((b) => ({
    b,
    cle: b.form ? b.form.elements.slug.value : b.getAttribute("popovertarget"),
    actif: b.getAttribute("aria-current") === "true",
    icone: place(b.querySelector("svg")),
    ...place(b),
  }));
  const actif = boutons.find((x) => x.actif);
  return actif ? { el, largeur: boite.width / zoom, boutons, actif } : null;
}

const ressort = (x, k) => ({ x, v: 0, but: x, k });

function capturer() {
  const m = mesurer(ile());
  if (!m) return null;
  return {
    m,
    largeur: ressort(m.largeur, SUITE),
    g: ressort(m.actif.g, SUITE),
    d: ressort(m.actif.d, SUITE),
    icones: new Map(m.boutons.map((x) => [x.cle, ressort(x.icone.g, SUITE)])),
    noms: new Map(m.boutons.map((x) => [x.cle, ressort(x.actif ? 100 : 0, SUITE)])),
  };
}

/** Vise l'île telle qu'elle est maintenant (autre espace actif, ou autre page). */
function viser() {
  const el = ile();
  if (el) propre(el);
  const m = mesurer(el);
  if (!m) return arreter();
  etat.m = m;
  etat.largeur.but = m.largeur;
  viserPastille(m.actif.g, m.actif.d);
  for (const x of m.boutons) {
    if (!etat.icones.has(x.cle)) etat.icones.set(x.cle, ressort(x.icone.g, SUITE));
    if (!etat.noms.has(x.cle)) etat.noms.set(x.cle, ressort(0, SUITE));
    etat.icones.get(x.cle).but = x.icone.g;
    Object.assign(etat.noms.get(x.cle), x.actif ? { but: 100, k: SUITE } : { but: 0, k: DOIGT }); // le nom quitté s'efface vite
  }
  el.classList.add("is-mouv");
  peindre();
  if (!image) {
    avant = performance.now();
    image = requestAnimationFrame(tourner);
  }
}

function viserPastille(g, d) {
  const droite = g + d > etat.g.x + etat.d.x;
  etat.g.k = droite ? DERRIERE : DEVANT;
  etat.d.k = droite ? DEVANT : DERRIERE;
  etat.g.but = g;
  etat.d.but = d;
}

function peindre() {
  const { m, g, d, largeur, icones, noms } = etat;
  m.el.style.width = `${largeur.x}px`;
  for (const { b, cle, icone, actif, g: bg, d: bd } of m.boutons) {
    const dx = icones.get(cle).x - icone.g;
    const c = couvert(icone.g + dx, icone.d + dx, g.x, d.x);
    b.style.setProperty("--dx", `${dx}px`);
    b.style.setProperty("--c", `${c * 100}%`);
    b.style.setProperty("--nom", Math.max(0, Math.min(1, noms.get(cle).x / 100)));
    if (!actif) continue;
    b.style.setProperty("--g", `${g.x - bg}px`);
    b.style.setProperty("--d", `${bd - d.x}px`);
  }
}

function tourner(t) {
  image = 0;
  if (!etat) return;
  // Page remplacée : le navigateur s'est figé un instant, le mouvement reprend sans sauter.
  const dt = Math.min(1 / 30, Math.max(0, (t - avant) / 1000));
  avant = t;
  let bouge = false;
  for (const r of [etat.largeur, etat.g, etat.d, ...etat.icones.values(), ...etat.noms.values()]) bouge = avancer(r, dt) || bouge;
  if (!bouge && !etat.tenu) return arreter();
  peindre();
  image = requestAnimationFrame(tourner);
}

function arreter() {
  cancelAnimationFrame(image);
  image = 0;
  if (etat?.m.el.isConnected) propre(etat.m.el);
  etat = null;
}

/** Change l'espace actif de l'île (`changer` pose aria-current) et y fait couler la pastille. */
export function basculer(changer) {
  if (!calme()) etat ??= capturer();
  changer();
  if (!etat) return;
  etat.tenu = false;
  viser();
}

/** Balayage au trackpad : la pastille s'étire vers l'espace voisin, de 0 à 1, et revient à 0. */
export function etirer(voisin, avancement) {
  if (calme()) return;
  if (!etat) {
    if (!avancement || !(etat = capturer())) return;
    viser();
    if (!etat) return;
  }
  etat.tenu = avancement > 0;
  const { actif, boutons } = etat.m;
  const vers = avancement ? boutons.find((x) => x.b === voisin) : null;
  viserPastille(
    vers ? actif.g + Math.min(0, vers.g - actif.g) * avancement : actif.g,
    vers ? actif.d + Math.max(0, vers.d - actif.d) * avancement : actif.d,
  );
  if (vers) etat.g.k = etat.d.k = DOIGT; // elle colle au geste
}

/** Une page qui remplace l'autre : l'île reprend le mouvement, ou le commence. */
export function initIle() {
  document.addEventListener("htmx:beforeSwap", (event) => {
    if (event.detail.target === document.body && !calme()) etat ??= capturer();
  });
  document.addEventListener("htmx:afterSwap", (event) => {
    if (event.detail.target !== document.body || !etat) return;
    etat.tenu = false;
    viser();
  });
}
