// Graphe de la mémoire de Claude (src/memoire, page /memoire/graphe).
//
// Module ES écrit à la main, sans dépendance, sans WebGL : tout est dessiné
// sur un <canvas> 2D. Les notes sont disposées en « constellations » (voir
// `constellationLayout` plus bas, une fonction pure testée seule) : des
// ancres (notes épinglées ou très liées), chaque note près de l'ancre à
// laquelle elle est le plus liée, en couronnes. Le point grossit avec le
// nombre de liens ; à l'ouverture les notes partent de leur ancre et
// s'étalent, puis chacune dérive de quelques pixels autour de sa place
// (ouverture et dérive coupées en mouvement réduit).
//
//   2D  déplacement, zoom à la souris, au doigt et au clavier ; un nœud se
//       déplace en le glissant.
//   3D  les constellations sont réparties sur une sphère, comme un globe.
//       Projection en perspective sur le même canvas : glisser fait tourner
//       la sphère (deux axes), la molette zoome, les nœuds lointains sont plus
//       petits et plus pâles et on dessine du plus loin au plus proche. Une
//       rotation lente tourne tant qu'on ne touche à rien.
//
// Le bouton « 2D / 3D » de l'en-tête de la carte ([data-mem-dim]) bascule ; le
// choix est gardé dans localStorage. Un clic sur une note l'ouvre.
//
// Couleurs : la note ordinaire est un point de la couleur du texte ; la note
// épinglée est une étoile de la couleur de l'espace actif (la variable CSS
// --accent, lue à l'exécution), comme l'anneau d'un centre de constellation
// et les liens du survol ; la note citée mais absente est une croix grise. Le
// type de la note ne se lit qu'au survol.
//
// Chargé par app.js (`memoireGraph`) à la première page de graphe, puis
// rebranché à chaque navigation :
//
//   mount(el)   branche le graphe sur `el` (le bloc [data-memoire-graph]), ou
//               arrête le précédent (boucle d'animation et écouteurs compris)
//               si `el` est absent.
//
// Attributs de `el` : data-json (les données, même origine), data-note (début
// de l'adresse d'une note). Conforme à la CSP : aucun style en ligne ; les
// couleurs sont lues sur des éléments-témoins (classes .mem-ink-* du CSS),
// donc suivent le thème clair ou sombre et l'espace actif.

const MISSING = "missing";
const DIM_KEY = "dashu.memoire.graphe.dim"; // « 2d » ou « 3d »

const MAX_NODES = 1500; // au-delà, on ne dessine que les plus liés

// Une caméra d'orbite classique (comme les contrôles d'orbite habituels, ou
// le graphe d'Obsidian). Le pivot est le centre de la sphère ; la scène tourne
// en platine (le glisser horizontal tourne autour de la verticale du monde, le
// vertical incline, sans jamais retourner la scène).
const YAW0 = 0.6; // angle de départ autour de l'axe vertical
const PITCH0 = 0.38; // inclinaison de départ (on regarde un peu de dessus)
const PITCH_MAX = (85 * Math.PI) / 180; // l'inclinaison reste entre -85° et 85°
const FOV = (55 * Math.PI) / 180; // champ de vision, sur le grand côté du cadre
const SPIN = 0.16; // rotation lente au repos, en radians par seconde
const IDLE_MS = 5000; // sans interaction pendant ce temps, la rotation reprend
const INERTIA = 0.4; // secondes : la rotation lancée s'amortit en ce temps
const NEAR = 0.08; // plan proche, en part du rayon de la scène : en deçà, un nœud est masqué
const CLICK_SLOP = 5; // pixels : plus loin, un appui est un glisser, jamais un clic
const DEPTH_FAR = 0.3; // opacité d'un nœud tout au fond
const DPR_MAX = 2; // au-delà, un écran 3x ne ferait que payer 2,25 fois plus de pixels pour un trait à peine plus fin
const ALPHA_Q = 48; // les transparences sont arrondies au 1/48 : les traits et les points de même transparence partent en un seul tracé
const CALM_MS = 40; // quand seule la dérive bouge (de moins d'un pixel par image), on ne redessine que toutes les 40 ms
const KEY = 1 << 20; // clé de tri d'un lot : rang * KEY + indice

// Étiquettes.
const LABEL_FONT = 12;
const LABEL_MAX = 28; // caractères
const MAX_LABELS = 160; // au-delà, seules les plus importantes sont tentées

const clamp = (value, min, max) => Math.min(max, Math.max(min, value));

// ---------------------------------------------------------------------
// La disposition « constellations » : une fonction pure, sans DOM (elle est
// testée seule, tests/js/layout.mjs).
//
//   constellationLayout({ degree, pinned, missing, edges, seed }, { S, aspect, face, wobble })
//     degree[i] : nombre de liens de la note i ; pinned[i], missing[i] : booléens ;
//     edges : [[i, j], ...] sans doublon ; seed[i] : graine de la note (hashSlug du slug).
//   rend { anchors, group, ring, phi2, phi3, p2, p3, R, ... } ; placeNode(L, i, k, dim, out)
//   pose la note i à la fraction k (0 = sur son ancre, 1 = en place) de sa couronne.
//
// Méthode (déterministe : aucun hasard, tout est trié ou semé par slug) :
//   1. ancres = notes épinglées + notes les plus liées (+ la plus liée de chaque îlot sans ancre) ;
//   2. chaque note rejoint l'ancre à laquelle elle est le plus liée (parcours en largeur, vote des voisins,
//      puis deux passes d'affinage) ; sa couronne = sa distance à l'ancre, repoussée quand elle est pleine ;
//   3. les ancres sont réparties (plan : spirale puis relaxation ; sphère : Fibonacci puis relaxation) pour que
//      les disques ne se touchent pas, les constellations très liées restant voisines ;
//   4. sur chaque couronne, l'ordre suit l'azimut moyen des voisins : les liens vont droit vers l'ancre et se
//      croisent peu ; plusieurs essais en 2D, on garde celui qui croise le moins ;
//   5. un petit décalage de rayon et d'angle par note, et des couronnes un peu ovales (`wobble`), semés par le
//      slug : stables d'une ouverture à l'autre.
// ---------------------------------------------------------------------
const TAU = Math.PI * 2;
const GOLD = 2.399963;
const hyp = (x, y, z = 0) => Math.sqrt(x * x + y * y + z * z); // Math.hypot est lent en V8
const MAX_ANCHORS = 28;
export const hashSlug = (str) => { // FNV-1a : une graine stable par note
  let h = 2166136261;
  for (let i = 0; i < str.length; i += 1) h = Math.imul(h ^ str.charCodeAt(i), 16777619);
  return h >>> 0;
};
export const unit = (seed, k) => { // nombre de [0, 1[ fixé par (graine, k)
  let h = Math.imul(seed ^ Math.imul(k + 1, 0x9e3779b1), 0x85ebca6b);
  h ^= h >>> 13;
  h = Math.imul(h, 0xc2b2ae35);
  h ^= h >>> 16;
  return (h >>> 0) / 4294967296;
};

const ANCHOR_SPRING = 0.05; // force d'attraction entre constellations liées
// Essais en 2D : [nombre d'ancres relatif à √n, variante du départ des ancres] ; on garde celui qui croise le moins.
// Au-delà de BIG_EDGES liens, compter les croisements de chaque essai coûte plus que le gain : 3 essais seulement.
const BIG_EDGES = 1500;
const TRIES = [[1.1, 0, 2], [0.7, 0, 0], [0.7, 1, 0], [0.9, 2, 2], [0.7, 0, 2], [1.1, 1, 0], [0.9, 3, 0], [0.7, 3, 2]];

export function constellationLayout(input, opts = {}) {
  const { degree, edges } = input;
  const pinned = input.pinned || [];
  const missing = input.missing || [];
  const S = opts.S || 40; // écart entre deux couronnes (unités du monde)
  const aspect = opts.aspect || 1.7; // le cadre est large : les ancres s'étalent d'autant en 2D
  const n = degree.length;
  if (!n) return { n, S, aspect, anchors: [], isAnchor: new Uint8Array(0), group: new Int32Array(0), ring: new Int32Array(0), p2: [], p3: [], R: S };
  const adj = Array.from({ length: n }, () => []);
  for (const [a, b] of edges) {
    adj[a].push(b);
    adj[b].push(a);
  }
  adj.forEach((l) => l.sort((x, y) => x - y));
  const byDeg = Array.from({ length: n }, (_, i) => i).sort((a, b) => degree[b] - degree[a] || a - b);
  const wobble = opts.wobble ?? 1; // 0 : couronnes parfaites ; 1 : petit décalage de rayon et d'angle par note, couronnes un peu ovales
  const seed = input.seed || Array.from({ length: n }, (_, i) => i + 1); // graines par note (hashSlug du slug) : décalages stables
  const sh = { n, S, aspect, degree, pinned, missing, edges, adj, byDeg, wobble, seed };
  let best = null;
  for (const [w, v, r] of n < 12 ? TRIES.slice(0, 1) : edges.length > BIG_EDGES ? TRIES.slice(0, 3) : TRIES) {
    const L = build(sh, w, v, r);
    L.crossings = countCrossings(L.p2, edges, best ? best.crossings : Infinity);
    if (!best || L.crossings < best.crossings) best = L;
  }
  best.R = relax3D(best, best.rad, best.springs, best.rank);
  if (opts.face) turnTo(best.a3, best.a3[best.rank.indexOf(0)], opts.face); // la plus grosse constellation face à la caméra
  frames(best);
  orderRings(best, best.rings, adj, 3, S);
  const out3 = { x: 0, y: 0, z: 0 };
  for (let i = 0; i < n; i += 1) {
    placeNode(best, i, 1, 3, out3);
    best.p3.push({ x: out3.x, y: out3.y, z: out3.z });
  }
  return best;
}

/** Une disposition complète en 2D : ancres, rattachement, couronnes, répartition, azimuts. */
function build(sh, wantK, variant, refine) {
  const { n, S, aspect, degree, pinned, missing, edges, adj, byDeg, wobble, seed } = sh;
  const L = { n, S, aspect, ell: 0.1 * wobble, dr: new Float64Array(n), dp: new Float64Array(n), psi: [], anchors: [], isAnchor: new Uint8Array(n), group: new Int32Array(n).fill(-1), ring: new Int32Array(n), p2: [], p3: [], R: S, a2: [], a3: [], e1: [], e2: [] };

  // 1. Ancres.
  const anchors = L.anchors;
  const addAnchor = (i) => {
    L.isAnchor[i] = 1;
    anchors.push(i);
  };
  const want = clamp(Math.round(wantK * Math.sqrt(n)), 5, MAX_ANCHORS);
  for (const i of byDeg) if (pinned[i] && !missing[i] && anchors.length < MAX_ANCHORS) addAnchor(i);
  for (const i of byDeg) {
    if (anchors.length >= want) break;
    if (!L.isAnchor[i] && !missing[i] && degree[i] >= 4) addAnchor(i);
  }
  // Un îlot (composante connexe de plus d'une note) sans ancre reçoit la plus liée de ses notes.
  const comp = new Int32Array(n).fill(-1);
  for (const s of byDeg) {
    if (comp[s] >= 0) continue;
    const members = [s];
    comp[s] = s;
    for (let k = 0; k < members.length; k += 1) {
      for (const v of adj[members[k]]) if (comp[v] < 0) { comp[v] = s; members.push(v); }
    }
    if (members.length > 1 && !members.some((m) => L.isAnchor[m])) {
      addAnchor(members.find((m) => !missing[m]) ?? members[0]); // members[0] est la plus liée de l'îlot (byDeg)
    }
  }
  if (!anchors.length) addAnchor(byDeg[0]);
  const ng = anchors.length;

  // 2. Rattachement : parcours en largeur, vote des voisins du niveau précédent (ex æquo : le plus petit groupe).
  const lv = new Int32Array(n);
  const size = new Array(ng).fill(1);
  anchors.forEach((a, g) => (L.group[a] = g));
  let frontier = anchors.slice();
  for (let level = 1; frontier.length; level += 1) {
    const cand = new Set();
    for (const u of frontier) for (const v of adj[u]) if (L.group[v] < 0) cand.add(v);
    const next = [];
    for (const v of [...cand].sort((a, b) => a - b)) {
      const votes = new Map();
      for (const u of adj[v]) if (L.group[u] >= 0 && lv[u] === level - 1) votes.set(L.group[u], (votes.get(L.group[u]) || 0) + 1);
      let best = -1;
      for (const [g, c] of votes) {
        if (best < 0 || c > votes.get(best) || (c === votes.get(best) && (size[g] < size[best] || (size[g] === size[best] && g < best)))) best = g;
      }
      L.group[v] = best;
      lv[v] = level;
      size[best] += 1;
      next.push(v);
    }
    frontier = next;
  }
  const isolated = new Uint8Array(n);
  // Affinage : une note passe au groupe où elle a strictement plus de voisins (groupes plafonnés), deux passes ;
  // puis les niveaux sont recalculés dans chaque groupe (une note devenue injoignable va sur la dernière couronne).
  const maxSize = Math.max(12, (3 * n) / ng);
  for (let pass = 0; pass < refine; pass += 1) {
    for (let i = 0; i < n; i += 1) {
      if (L.isAnchor[i] || L.group[i] < 0) continue;
      const votes = new Map();
      for (const v of adj[i]) if (L.group[v] >= 0) votes.set(L.group[v], (votes.get(L.group[v]) || 0) + 1);
      let best = L.group[i];
      for (const [h, c] of votes) if (c > (votes.get(best) || 0) && size[h] < maxSize) best = h;
      if (best !== L.group[i]) { size[L.group[i]] -= 1; size[best] += 1; L.group[i] = best; }
    }
  }
  lv.fill(-1);
  frontier = anchors.slice();
  anchors.forEach((a) => (lv[a] = 0));
  for (let level = 1; frontier.length; level += 1) {
    const next = [];
    for (const u of frontier) for (const v of adj[u]) if (lv[v] < 0 && L.group[v] === L.group[u]) { lv[v] = level; next.push(v); }
    frontier = next;
  }
  for (let i = 0; i < n; i += 1) {
    if (L.group[i] >= 0 && lv[i] < 0) { lv[i] = 1; isolated[i] = 1; }
  }
  for (let i = 0; i < n; i += 1) {
    if (L.group[i] >= 0) continue; // notes sans lien : au plus petit groupe, sur la dernière couronne
    let g = 0;
    for (let h = 1; h < ng; h += 1) if (size[h] < size[g]) g = h;
    L.group[i] = g;
    lv[i] = 1;
    isolated[i] = 1;
    size[g] += 1;
  }

  // Couronnes : une note ne va jamais plus près que son niveau ; une couronne r tient 7 r notes, le reste déborde.
  const cap = (r) => Math.floor(TAU / 0.85) * r;
  const rings = Array.from({ length: ng }, () => [null]); // rings[g][r] = notes de la couronne r
  for (let g = 0; g < ng; g += 1) {
    const members = [];
    for (let i = 0; i < n; i += 1) if (L.group[i] === g && !L.isAnchor[i]) members.push(i);
    members.sort((a, b) => isolated[a] - isolated[b] || lv[a] - lv[b] || degree[b] - degree[a] || a - b);
    let r = 1;
    let fill = 0;
    for (const i of members) {
      if (lv[i] > r) { r = lv[i]; fill = 0; }
      if (fill >= cap(r)) { r += 1; fill = 0; }
      L.ring[i] = r;
      while (rings[g].length <= r) rings[g].push([]);
      (rings[g][r] = rings[g][r] || []).push(i);
      fill += 1;
    }
  }
  for (let i = 0; i < n; i += 1) {
    if (L.isAnchor[i]) continue;
    L.dr[i] = (unit(seed[i], 0) * 2 - 1) * 0.15 * S * wobble; // écart de rayon
    L.dp[i] = (unit(seed[i], 1) * 2 - 1) * 0.1 * wobble; // écart latéral de 0,1 S au plus, en radians x couronne
  }
  anchors.forEach((a, g) => (L.psi[g] = unit(seed[a], 2) * Math.PI)); // axe de l'ovale
  const rad = rings.map((rg) => (rg.length - 1) * S * (1 + L.ell) + (0.45 + 0.15 * wobble) * S); // rayon du disque d'une constellation, marge comprise

  // 3. Répartition des ancres (plan ici ; la sphère, une fois l'essai retenu).
  const links = new Map();
  for (const [a, b] of edges) {
    const g = L.group[a];
    const h = L.group[b];
    if (g !== h) links.set(g < h ? g * ng + h : h * ng + g, (links.get(g < h ? g * ng + h : h * ng + g) || 0) + 1);
  }
  const springs = [...links].sort((x, y) => x[0] - y[0]).map(([k, w]) => [Math.floor(k / ng), k % ng, w]);
  const order = Array.from({ length: ng }, (_, g) => g).sort((a, b) => size[b] - size[a] || a - b);
  if (variant) { // départ différent : on brasse les rangs (LCG fixe), la plus grosse reste au centre
    let seed = 12345 + 977 * variant;
    for (let i = ng - 1; i > 1; i -= 1) {
      seed = (seed * 1664525 + 1013904223) >>> 0;
      const j = 1 + (seed % i);
      [order[i], order[j]] = [order[j], order[i]];
    }
  }
  const rank = new Array(ng);
  order.forEach((g, i) => (rank[g] = i));
  Object.assign(L, { rings, rad, springs, rank });
  relax2D(L, rad, springs, rank);

  // 4. Azimuts en 2D, puis positions.
  orderRings(L, rings, adj, 2, S);
  const out2 = { x: 0, y: 0 };
  for (let i = 0; i < n; i += 1) {
    placeNode(L, i, 1, 2, out2);
    L.p2.push({ x: out2.x, y: out2.y });
  }
  return L;
}

const norm = (v) => {
  const l = hyp(v[0], v[1], v[2]) || 1;
  return [v[0] / l, v[1] / l, v[2] / l];
};

/** Fait tourner les points P (autour de l'origine) pour que le point u aille dans la direction f (rotation de Rodrigues). */
function turnTo(P, u, f) {
  const lu = hyp(u[0], u[1], u[2]);
  const lf = hyp(f[0], f[1], f[2]);
  const a = u.map((v) => v / lu);
  const b = f.map((v) => v / lf);
  const c = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
  if (c > 1 - 1e-9) return;
  let k = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
  if (hyp(k[0], k[1], k[2]) < 1e-9) k = Math.abs(a[0]) < 0.9 ? [0, a[2], -a[1]] : [-a[2], 0, a[0]]; // opposés : demi-tour
  k = norm(k);
  const cos = c;
  const sin = Math.sqrt(Math.max(0, 1 - c * c)) * (c < -1 + 1e-9 ? 0 : 1);
  const t = 1 - cos;
  for (const p of P) {
    const d = k[0] * p[0] + k[1] * p[1] + k[2] * p[2];
    const x = k[1] * p[2] - k[2] * p[1];
    const y = k[2] * p[0] - k[0] * p[2];
    const z = k[0] * p[1] - k[1] * p[0];
    p[0] = p[0] * cos + x * sin + k[0] * d * t;
    p[1] = p[1] * cos + y * sin + k[1] * d * t;
    p[2] = p[2] * cos + z * sin + k[2] * d * t;
  }
}

/** Cadre tangent (e1, e2) en chaque ancre de la sphère. */
function frames(L) {
  for (let g = 0; g < L.anchors.length; g += 1) {
    const a = L.a3[g].map((v) => v / L.R);
    const h = Math.abs(a[0]) < Math.abs(a[1]) && Math.abs(a[0]) < Math.abs(a[2]) ? [1, 0, 0] : Math.abs(a[1]) < Math.abs(a[2]) ? [0, 1, 0] : [0, 0, 1];
    const d = h[0] * a[0] + h[1] * a[1] + h[2] * a[2];
    const e1 = norm([h[0] - d * a[0], h[1] - d * a[1], h[2] - d * a[2]]);
    L.e1[g] = e1;
    L.e2[g] = [a[1] * e1[2] - a[2] * e1[1], a[2] * e1[0] - a[0] * e1[2], a[0] * e1[1] - a[1] * e1[0]];
  }
}

/** Azimut du point q (position d'une note) vu depuis l'ancre de la constellation g, dans le plan ou dans le plan
 *  tangent de la sphère. */
function dirTo(L, g, q, dim) {
  if (dim === 2) return Math.atan2(q.y - L.a2[g][1], q.x - L.a2[g][0]);
  const a = L.a3[g].map((v) => v / L.R);
  const d = (q.x * a[0] + q.y * a[1] + q.z * a[2]) / L.R;
  const t = [q.x / L.R - d * a[0], q.y / L.R - d * a[1], q.z / L.R - d * a[2]];
  return Math.atan2(t[0] * L.e2[g][0] + t[1] * L.e2[g][1] + t[2] * L.e2[g][2], t[0] * L.e1[g][0] + t[1] * L.e1[g][1] + t[2] * L.e1[g][2]);
}

/** Répartit les ancres dans le plan (spirale de Fibonacci puis relaxation ; les x sont étirés par `aspect` ensuite :
 *  les distances ne font que grandir). `rank[g]` : rang de la constellation g (la plus grosse au centre). */
function relax2D(L, rad, springs, rank) {
  const ng = rad.length;
  const mean = rad.reduce((s, r) => s + r, 0) / ng;
  const P = Array.from({ length: ng }, (_, g) => {
    const r = mean * 1.5 * Math.sqrt(rank[g] + 0.5);
    return [Math.cos(rank[g] * GOLD) * r, Math.sin(rank[g] * GOLD) * r, 0];
  });
  relax(P, 2, 0, 120, rad, springs);
  for (let k = 0; k < 6 && !isClear(P, rad, L.S); k += 1) relax(P, 2, 0, 360, rad, springs);
  L.a2 = P.map((p) => [p[0] * L.aspect, p[1]]);
}

/** Idem sur la sphère : le rayon vient de l'aire des disques (peu de mou : ils couvrent la sphère) ; s'il ne suffit
 *  pas, la sphère grossit.
 *  Rend le rayon. */
function relax3D(L, rad, springs, rank) {
  const ng = rad.length;
  let R = Math.max(Math.sqrt((1.4 / 4) * rad.reduce((s, r) => s + r * r, 0)), 1.4 * Math.max(...rad));
  let P;
  for (let tries = 0; tries < 10; tries += 1) {
    P = Array.from({ length: ng }, (_, g) => {
      const y = 1 - (2 * (rank[g] + 0.5)) / ng;
      const r = Math.sqrt(Math.max(0, 1 - y * y));
      return [Math.cos(rank[g] * GOLD) * r * R, y * R, Math.sin(rank[g] * GOLD) * r * R];
    });
    // Disques gonflés pour la répulsion : ensemble, ils pavent la sphère. Sans cela les ressorts entre constellations
    // liées les tirent toutes d'un côté (rien ne repousse au-delà du contact) et l'autre moitié reste vide.
    const f = Math.max(1, (2 * R) / Math.sqrt(rad.reduce((s, r) => s + r * r, 0)));
    relax(P, 3, R, 120, rad.map((r) => r * f), springs);
    if (isClear(P, rad, L.S)) break;
    R *= 1.1;
  }
  L.a3 = P;
  return R;
}

/** Les disques ne se recouvrent plus ; les constellations liées se rapprochent (`lastFree` dernières passes : sans ressorts). */
function relax(P, dim, R, lastFree, rad, springs) {
  const ng = P.length;
  const iters = 360;
  for (let it = 0; it < iters; it += 1) {
    const free = it >= iters - lastFree;
    for (let i = 0; i < ng; i += 1) {
      for (let j = i + 1; j < ng; j += 1) {
        let dx = P[i][0] - P[j][0];
        let dy = P[i][1] - P[j][1];
        let dz = P[i][2] - P[j][2];
        let d = hyp(dx, dy, dz);
        if (d < 1e-9) { dx = 1e-3 * (i + 1); dy = 1e-3 * (j + 1); dz = 0; d = hyp(dx, dy, dz); }
        const D = rad[i] + rad[j];
        if (d >= D) continue;
        const s = ((D - d) / 2 / d) * 1.02;
        P[i][0] += dx * s; P[i][1] += dy * s; P[i][2] += dz * s;
        P[j][0] -= dx * s; P[j][1] -= dy * s; P[j][2] -= dz * s;
      }
    }
    if (!free) {
      for (const [i, j, w] of springs) {
        const dx = P[j][0] - P[i][0];
        const dy = P[j][1] - P[i][1];
        const dz = P[j][2] - P[i][2];
        const d = hyp(dx, dy, dz) || 1;
        const D = rad[i] + rad[j];
        if (d <= D) continue;
        const s = ((d - D) / 2 / d) * ANCHOR_SPRING * Math.sqrt(Math.min(w, 9));
        P[i][0] += dx * s; P[i][1] += dy * s; P[i][2] += dz * s;
        P[j][0] -= dx * s; P[j][1] -= dy * s; P[j][2] -= dz * s;
      }
      if (dim === 2) for (const p of P) { p[0] *= 0.996; p[1] *= 0.996; }
    }
    if (dim === 3) for (const p of P) { const l = hyp(p[0], p[1], p[2]) || 1; p[0] *= R / l; p[1] *= R / l; p[2] *= R / l; }
  }
}

const isClear = (P, rad, S) => { // le plus grand recouvrement restant, petit devant S
  for (let i = 0; i < P.length; i += 1) for (let j = i + 1; j < P.length; j += 1) if (rad[i] + rad[j] - hyp(P[i][0] - P[j][0], P[i][1] - P[j][1], P[i][2] - P[j][2]) >= 0.02 * S) return false;
  return true;
};

/** Ordonne chaque couronne de chaque constellation ; rend un azimut par note. */
function orderRings(L, rings, adj, dim, S) {
  const n = L.n;
  const phi = new Float64Array(n);
  const c = 0.85 * S;
  rings.forEach((rg, g) => {
    for (let r = 1; r < rg.length; r += 1) rg[r].forEach((i, k) => (phi[i] = (TAU * k) / rg[r].length + r * 0.5));
  });
  L[dim === 2 ? "phi2" : "phi3"] = phi; // placeNode lit les azimuts en cours : les liens visent la place actuelle du voisin
  const q = { x: 0, y: 0, z: 0 };
  const dir = (g, v) => {
    placeNode(L, v, 1, dim, q);
    return dirTo(L, g, q, dim);
  };
  const target = new Float64Array(n);
  for (let pass = 0; pass < 8; pass += 1) {
    rings.forEach((rg, g) => {
      for (let k = 1; k < rg.length; k += 1) {
        const r = pass % 2 ? rg.length - k : k;
        const ids = rg[r];
        if (!ids || !ids.length) continue;
        for (const i of ids) {
          let sx = 0;
          let sy = 0;
          for (const v of adj[i]) {
            let w;
            let a;
            if (L.group[v] !== g) { w = 1.5; a = dir(g, v); }
            else if (L.ring[v] === 0) continue;
            else { w = L.ring[v] < r ? 2 : L.ring[v] > r ? 1 : 0.4; a = phi[v]; }
            sx += w * Math.cos(a);
            sy += w * Math.sin(a);
          }
          target[i] = hyp(sx, sy) > 1e-9 ? Math.atan2(sy, sx) : phi[i];
        }
        spread(ids, target, r === 1 ? TAU / ids.length : Math.min(TAU / ids.length, (2 * c) / (r * S)), phi);
      }
    });
  }
  return phi;
}

/** Pose `ids` sur une couronne : ordre cyclique des azimuts cibles, pas `delta`, centré sur la cible. */
function spread(ids, target, delta, phi) {
  const m = ids.length;
  const t = ids.map((i) => ((target[i] % TAU) + TAU) % TAU);
  const idx = ids.map((_, k) => k).sort((a, b) => t[a] - t[b] || ids[a] - ids[b]);
  let cut = 0;
  let best = -1;
  for (let k = 0; k < m; k += 1) { // on coupe le cercle à la plus grande lacune
    const gap = m === 1 ? TAU : (t[idx[(k + 1) % m]] - t[idx[k]] + TAU) % TAU;
    if (gap > best) { best = gap; cut = (k + 1) % m; }
  }
  const seq = idx.slice(cut).concat(idx.slice(0, cut));
  const u = [t[seq[0]]];
  for (let k = 1; k < m; k += 1) u.push(u[k - 1] + ((t[seq[k]] - t[seq[k - 1]] + TAU) % TAU));
  let base = 0;
  for (let k = 0; k < m; k += 1) base += u[k] - k * delta;
  base /= m;
  for (let k = 0; k < m; k += 1) phi[ids[seq[k]]] = base + k * delta;
}

/** Pose la note i à la fraction k de sa couronne, en dimension 2 ou 3, dans `out`. */
/** L'ordre des notes au clavier : épinglées, puis centres de constellation, puis le reste ; dans chaque groupe, les plus liées d'abord, puis par slug (stable). Rend des index. */
export function navOrder(nodes) {
  const rank = (n) => (n.pinned ? 0 : n.anchor ? 1 : 2);
  return nodes
    .map((n, i) => i)
    .sort((a, b) => rank(nodes[a]) - rank(nodes[b]) || nodes[b].degree - nodes[a].degree || (nodes[a].slug < nodes[b].slug ? -1 : 1));
}

/** Indice suivant au clavier (Tab = +1, Maj + Tab = -1) ; Maj + Tab sans note choisie entre par la dernière. -1 : hors bornes. */
export function stepIndex(kb, delta, len) {
  const next = kb < 0 && delta < 0 ? len - 1 : kb + delta;
  return next < 0 || next >= len ? -1 : next;
}

export function placeNode(L, i, k, dim, out) {
  const g = L.group[i];
  const r = L.ring[i];
  let phi = dim === 2 ? L.phi2[i] : L.phi3[i];
  let rho = r * L.S;
  if (r) { // couronne ovale, puis décalage propre à la note (nul sur l'ancre)
    rho = rho * (1 + L.ell * Math.cos(2 * (phi - L.psi[g]))) + L.dr[i];
    phi += L.dp[i] / r;
  }
  rho *= k;
  if (dim === 2) {
    out.x = L.a2[g][0] + rho * Math.cos(phi);
    out.y = L.a2[g][1] + rho * Math.sin(phi);
    return;
  }
  const th = rho / L.R;
  const c = Math.cos(th) * L.R;
  const s = Math.sin(th);
  const cp = Math.cos(phi);
  const sp = Math.sin(phi);
  const a = L.a3[g];
  const e1 = L.e1[g];
  const e2 = L.e2[g];
  out.x = (c * a[0]) / L.R + L.R * s * (cp * e1[0] + sp * e2[0]);
  out.y = (c * a[1]) / L.R + L.R * s * (cp * e1[1] + sp * e2[1]);
  out.z = (c * a[2]) / L.R + L.R * s * (cp * e1[2] + sp * e2[2]);
}

/** Croisements de segments (sans compter ceux qui partagent une extrémité). `pts[i]` : { x, y }. Balayage par abscisse :
 *  deux segments dont les abscisses ne se recouvrent pas ne sont jamais comparés. `limit` : on s'arrête dès que le
 *  compte l'atteint (il ne peut plus battre le meilleur essai), le résultat est alors seulement >= limit. */
export function countCrossings(pts, edges, limit = Infinity) {
  const m = edges.length;
  const order = Int32Array.from({ length: m }, (_, i) => i).sort((p, q) => Math.min(pts[edges[p][0]].x, pts[edges[p][1]].x) - Math.min(pts[edges[q][0]].x, pts[edges[q][1]].x));
  // Les segments rangés par abscisse de départ, dans des tableaux typés : la boucle interne lit en séquence.
  const X0 = new Float64Array(m);
  const Y0 = new Float64Array(m);
  const X1 = new Float64Array(m);
  const Y1 = new Float64Array(m);
  const LO = new Float64Array(m); // plus petite abscisse, puis ordonnée, puis plus grandes
  const YLO = new Float64Array(m);
  const YHI = new Float64Array(m);
  const XHI = new Float64Array(m);
  const EA = new Int32Array(m);
  const EB = new Int32Array(m);
  for (let k = 0; k < m; k += 1) {
    const [ia, ib] = edges[order[k]];
    const a = pts[ia];
    const b = pts[ib];
    X0[k] = a.x;
    Y0[k] = a.y;
    X1[k] = b.x;
    Y1[k] = b.y;
    LO[k] = Math.min(a.x, b.x);
    XHI[k] = Math.max(a.x, b.x);
    YLO[k] = Math.min(a.y, b.y);
    YHI[k] = Math.max(a.y, b.y);
    EA[k] = ia;
    EB[k] = ib;
  }
  const side = (ax, ay, bx, by, cx, cy) => Math.sign((bx - ax) * (cy - ay) - (by - ay) * (cx - ax));
  let count = 0;
  for (let i = 0; i < m; i += 1) {
    const xhi = XHI[i];
    const ylo = YLO[i];
    const yhi = YHI[i];
    const sa = EA[i];
    const sb = EB[i];
    for (let j = i + 1; j < m; j += 1) {
      if (LO[j] > xhi) break; // les suivants commencent encore plus à droite
      if (YLO[j] > yhi || YHI[j] < ylo) continue;
      const ta = EA[j];
      const tb = EB[j];
      if (sa === ta || sa === tb || sb === ta || sb === tb) continue;
      if (side(X0[i], Y0[i], X1[i], Y1[i], X0[j], Y0[j]) * side(X0[i], Y0[i], X1[i], Y1[i], X1[j], Y1[j]) < 0 && side(X0[j], Y0[j], X1[j], Y1[j], X0[i], Y0[i]) * side(X0[j], Y0[j], X1[j], Y1[j], X1[i], Y1[i]) < 0) {
        count += 1;
        if (count >= limit) return count;
      }
    }
  }
  return count;
}

const GROW_RING = 0.12; // s de retard par couronne, à l'ouverture
const GROW_DUR = 0.8; // s pour qu'une note rejoigne sa couronne
const GROW_MAX = 0.6; // retard maximal
const DRIFT = 3; // unités du monde (quelques pixels) : amplitude maximale de la dérive d'une note
const DEG = 180 / Math.PI;
const ease = (t) => 1 - (1 - t) ** 3;
const rgba = (c, a) => `rgba(${c[0] | 0},${c[1] | 0},${c[2] | 0},${clamp(a, 0, 1)})`;

/** [r, g, b] d'une couleur CSS quelconque : le canvas la normalise en #rrggbb. */
function toRgb(ctx, css) {
  ctx.fillStyle = "#000000";
  ctx.fillStyle = css;
  const s = ctx.fillStyle;
  if (s[0] === "#") return [parseInt(s.slice(1, 3), 16), parseInt(s.slice(3, 5), 16), parseInt(s.slice(5, 7), 16)];
  const m = s.match(/[\d.]+/g) || [0, 0, 0];
  return [+m[0], +m[1], +m[2]];
}

let current = null; // le graphe monté : { el, stop }

/** Branche le graphe sur `el`, ou arrête le précédent si `el` est absent. */
export function mount(el) {
  if (current && current.el === el) return;
  if (current) {
    current.stop();
    current = null;
  }
  if (!el) return;
  const graph = new Graph(el);
  current = { el, stop: () => graph.stop() };
  graph.start();
}

/** La dimension choisie la dernière fois (2 par défaut). */
function readDim() {
  try {
    return localStorage.getItem(DIM_KEY) === "3d" ? 3 : 2;
  } catch {
    return 2;
  }
}

function saveDim(dim) {
  try {
    localStorage.setItem(DIM_KEY, dim === 3 ? "3d" : "2d");
  } catch {
    // stockage refusé (navigation privée) : le choix vaut pour cette page
  }
}

function newLayout() {
  return { userMoved: false, fitted: false };
}

class Graph {
  constructor(el) {
    this.el = el;
    this.canvas = el.querySelector("canvas");
    this.status = el.querySelector(".mem-graph-status");
    this.ctx = this.canvas.getContext("2d");
    this.nodes = [];
    this.edges = [];
    this.bySlug = new Map();
    this.pos = { 2: [], 3: [] }; // les coordonnées de chaque disposition (place calculée, plus dérive)
    this.layouts = { 2: newLayout(), 3: newLayout() };
    this.fitScale = { 2: 1 }; // 2D : l'échelle du dernier cadrage, référence du zoom
    this.dim = readDim();
    this.view = { scale: 1, ax: 1, x: 0, y: 0 }; // 2D : échelle, étirement en largeur, décalage en pixels écran
    // 3D : angles, distance de la caméra au pivot (et celle du cadrage, pour le
    // zoom), décalage latéral en pixels, rayon de la scène.
    this.cam = { yaw: YAW0, pitch: PITCH0, dist: 1, fitDist: 1, x: 0, y: 0, R: 1 };
    this.vel = { yaw: 0, pitch: 0 }; // la rotation lancée, en radians par seconde
    this.spin = 0; // 0 à 1 : la rotation lente, qui démarre et s'arrête en douceur
    this.width = 0;
    this.height = 0;
    this.dpr = 1;
    this.hover = null;
    this.drag = null; // { kind: "node" | "pan" | "pinch" | "orbit", ... }
    this.pointers = new Map();
    this.lastInput = 0;
    this.colors = null;
    this.frame = 0;
    this.raf = 0;
    this.last = 0;
    this.lastDraw = 0; // instant du dernier dessin de la boucle
    this.dirty = false;
    this.stopped = false;
    this.reduced = false;
    this.time = 0; // secondes, mises à jour par la boucle
    this.hoverT = 0; // instant où le survol a changé (le trait du survol se dessine depuis la note)
    this._hover = null;
    this.animated = false; // vrai : la boucle tourne même en 2D (ouverture, dérive)
    this.grow = 0; // secondes depuis l'ouverture
    this.growEnd = GROW_MAX + GROW_DUR;
    this.path = new Float32Array(2 * 17); // le tracé d'un lien courbe
    this.q = [0, 0, 0, false]; // un point projeté, réutilisé par le tracé des liens
    this.step = null; // l'image suivante de la boucle d'animation
    this.listeners = [];
    this.probes = [];
    this.toggle = null;
    this.kb = -1; // position dans `navOrder` de la note choisie au clavier (-1 : aucune)
  }

  say(text) {
    if (this.status) this.status.textContent = text;
  }

  layout() {
    return this.layouts[this.dim];
  }

  async start() {
    this.reduced =
      window.matchMedia("(prefers-reduced-motion: reduce)").matches ||
      !!document.querySelector('[data-motion="reduced"]');
    // L'aide suit l'appareil ; l'écouteur est retiré par `stop` comme les autres.
    this.touchQuery = window.matchMedia("(hover: none) and (pointer: coarse)");
    this.on(this.touchQuery, "change", () => {
      if (this.nodes.length) this.sayHelp();
    });
    this.makeProbes();
    this.observe();
    this.bind();
    this.bindToggle();
    this.say("Chargement du graphe…");
    try {
      const response = await fetch(this.el.dataset.json, {
        headers: { Accept: "application/json" },
        credentials: "same-origin",
      });
      const data = await response.json().catch(() => ({}));
      if (this.stopped) return;
      if (!response.ok) {
        this.say(data.erreur || "Mémoire injoignable");
        return;
      }
      this.load(data);
    } catch {
      if (!this.stopped) this.say("Mémoire injoignable");
      return;
    }
    if (this.stopped) return;
    this.sayHelp();
    if (this.reduced) {
      // Pas d'animation : la disposition est posée d'un coup.
      this.draw();
    } else {
      this.loop();
    }
  }

  /** L'aide sous le graphe : une phrase, qui suit le mode (2D ou 3D). Les
   *  nombres de notes et de liens sont dans l'en-tête de la carte. */
  sayHelp() {
    const empty = this.nodes.every((n) => n.type === MISSING);
    // Au doigt, sans souris : ni molette, ni clic droit, ni double-clic fiable.
    const touch = this.touchQuery?.matches;
    let text;
    if (empty) text = "La mémoire ne contient encore aucune note.";
    else if (touch) {
      text =
        this.dim === 3
          ? "Glisse un doigt pour tourner, pince pour zoomer, deux doigts pour déplacer, touche une note pour l'ouvrir."
          : "Glisse un doigt pour déplacer, pince à deux doigts pour zoomer, touche une note pour l'ouvrir.";
    } else if (this.dim === 3) {
      text =
        "Glisse pour tourner, clic droit ou Maj + glisser pour déplacer, molette pour zoomer, double-clic pour recadrer, clique une note pour l'ouvrir.";
    } else {
      text =
        "Glisse pour déplacer, molette ou pincement pour zoomer, double-clic dans le vide pour recadrer, clique une note pour l'ouvrir.";
    }
    this.say(text);
  }

  stop() {
    this.stopped = true;
    cancelAnimationFrame(this.raf);
    this.raf = 0;
    for (const [target, type, handler, options] of this.listeners) {
      target.removeEventListener(type, handler, options);
    }
    this.listeners = [];
    this.resizer?.disconnect();
    this.probes.forEach((probe) => probe.remove());
    this.probes = [];
  }

  // ------------------------------------------------------------ Données

  load(data) {
    let nodes = Array.isArray(data.noeuds) ? data.noeuds : [];
    const links = Array.isArray(data.aretes) ? data.aretes : [];
    if (nodes.length > MAX_NODES) {
      nodes = [...nodes].sort((a, b) => (b.degre || 0) - (a.degre || 0)).slice(0, MAX_NODES);
    }
    nodes.forEach((node) => this.addNode(node.slug, node.title, node.type, !!node.epinglee));
    // Un lien vers une note absente : un nœud creux, qui n'ouvre rien.
    for (const [from, to] of links) {
      for (const slug of [from, to]) {
        if (!this.bySlug.has(slug) && this.nodes.length < MAX_NODES + 200) {
          this.addNode(slug, slug, MISSING, false);
        }
      }
    }
    // Les liens, une seule fois par paire de notes : sans doublon, sans double
    // sens et sans lien d'une note vers elle-même. Le serveur compte pareil
    // (`Graphe::nb_liens`, src/memoire/modele.rs).
    const seen = new Set();
    for (const [from, to] of links) {
      const a = this.bySlug.get(from);
      const b = this.bySlug.get(to);
      if (!a || !b || a === b) continue;
      const key = a.index < b.index ? `${a.index}-${b.index}` : `${b.index}-${a.index}`;
      if (seen.has(key)) continue;
      seen.add(key);
      this.edges.push([a, b]);
      a.degree += 1;
      b.degree += 1;
    }
    this.arrange();
  }

  /** Calcule la disposition (une fois) et pose les notes ; sans mouvement réduit, elles partent de leur ancre. */
  arrange() {
    const { nodes } = this;
    const { yaw, pitch } = this.cam; // la plus grosse constellation arrive face à la caméra de départ
    const seed = nodes.map((node) => hashSlug(node.slug));
    const L = (this.L = constellationLayout(
      {
        degree: nodes.map((node) => node.degree),
        pinned: nodes.map((node) => node.pinned),
        missing: nodes.map((node) => node.type === MISSING),
        edges: this.edges.map(([a, b]) => [a.index, b.index]),
        seed,
      },
      { face: [-Math.sin(yaw) * Math.cos(pitch), -Math.sin(pitch), Math.cos(yaw) * Math.cos(pitch)] },
    ));
    this.sphereR = L.R;
    nodes.forEach((node, i) => {
      Object.assign(node.p2, L.p2[i]);
      Object.assign(node.p3, L.p3[i]);
      node.anchor = !!L.isAnchor[i];
      node.k = 1; // fraction de l'étalement d'ouverture
      node.off = null; // décalage laissé par un glisser (2D)
      // Vitesses (rad/s) et phases de la dérive : propres à chaque note.
      node.drift = [0.25 + 0.5 * unit(seed[i], 3), 0.25 + 0.5 * unit(seed[i], 4), 6.283 * unit(seed[i], 5), 6.283 * unit(seed[i], 6)];
      node.radius = node.type === MISSING ? 3 : Math.min(14, 2 + 2.2 * Math.sqrt(node.degree)); // 4,2 px (1 lien), 6,4 (4), 9 (10), 13 (25) : grossit visiblement avec les liens
    });
    this.edges.forEach((e) => (e.cross = L.group[e[0].index] !== L.group[e[1].index]));
    this.fit(); // cadre sur la disposition finale, avant de replier les notes sur leurs ancres
    if (this.reduced) this.grow = this.growEnd;
    else this.spread();
  }

  addNode(slug, title, type, pinned) {
    const node = {
      index: this.nodes.length,
      slug,
      title: title || slug,
      type: type === MISSING ? MISSING : String(type || "index"),
      pinned,
      degree: 0,
      radius: 5,
      side: "r", // où l'étiquette s'est posée la dernière fois
      p2: { x: 0, y: 0, z: 0 },
      p3: { x: 0, y: 0, z: 0 },
      // Cache de la projection à l'écran (voir `projectAll`).
      sx: 0,
      sy: 0,
      sz: 0,
      sp: 1,
      rpx: 5,
      labelWidth: 0,
      labelFont: "",
    };
    this.nodes.push(node);
    this.pos[2].push(node.p2);
    this.pos[3].push(node.p3);
    this.bySlug.set(slug, node);
  }

  // ------------------------------------------------------------ Couleurs

  makeProbes() {
    // Un élément-témoin par couleur : le navigateur résout `light-dark()` et
    // les variables du thème et de l'espace, la lecture donne un rgb() que le
    // canvas comprend.
    this.probeFor = {};
    for (const name of ["accent", MISSING, "text", "muted", "line", "surface"]) {
      const probe = document.createElement("span");
      probe.className = `mem-probe mem-ink-${name}`;
      probe.setAttribute("aria-hidden", "true");
      this.el.appendChild(probe);
      this.probes.push(probe);
      this.probeFor[name] = probe;
    }
  }

  readColors() {
    const colors = {};
    for (const [name, probe] of Object.entries(this.probeFor)) {
      colors[name] = getComputedStyle(probe).color;
    }
    colors.font = getComputedStyle(this.el).fontFamily || "sans-serif";
    this.colors = colors;
    // Les mêmes couleurs en [r, g, b], pour les transparences : accent de l'espace, texte, discret.
    this.A = toRgb(this.ctx, colors.accent);
    this.T = toRgb(this.ctx, colors.text);
    this.css = { A: rgba(this.A, 1), T: rgba(this.T, 1) }; // les chaînes d'un fillStyle, construites une fois
    this.M = toRgb(this.ctx, colors[MISSING]);
    this.mono = getComputedStyle(document.documentElement).getPropertyValue("--font-mono") || "monospace";
  }

  // ------------------------------------------------------------ Taille

  observe() {
    const resize = () => {
      const rect = this.canvas.getBoundingClientRect();
      this.dpr = Math.min(window.devicePixelRatio || 1, DPR_MAX);
      this.width = Math.max(1, Math.round(rect.width));
      this.height = Math.max(1, Math.round(rect.height));
      this.canvas.width = Math.round(this.width * this.dpr);
      this.canvas.height = Math.round(this.height * this.dpr);
      if (this.nodes.length && !this.layout().userMoved) this.fit();
      this.requestDraw();
    };
    this.resizer = new ResizeObserver(resize);
    this.resizer.observe(this.canvas);
    resize();
  }

  // ------------------------------------------------------------ Bascule 2D / 3D

  bindToggle() {
    this.toggle = document.querySelector("[data-mem-dim]");
    if (!this.toggle) return;
    this.toggle.hidden = false;
    this.syncToggle();
    this.on(this.toggle, "click", () => this.setDim(this.dim === 3 ? 2 : 3));
  }

  syncToggle() {
    if (!this.toggle) return;
    this.toggle.setAttribute("aria-pressed", this.dim === 3 ? "true" : "false");
  }

  setDim(dim) {
    if (dim === this.dim) return;
    saveDim(dim);
    this.dim = dim;
    this.hover = null;
    this.drag = null;
    this.vel.yaw = 0;
    this.vel.pitch = 0;
    this.spin = 0;
    this.pointers.clear();
    this.canvas.classList.remove("is-link");
    this.syncToggle();
    if (!this.nodes.length) return;
    this.sayHelp();
    this.lastInput = performance.now();
    this.fit();
    if (this.grow < this.growEnd) this.spread();
    this.requestDraw();
  }

  // ------------------------------------------------------------ Mouvement

  /** Pose les notes : étalement d'ouverture selon `this.grow` (secondes ; fin : place exacte), plus une dérive lente
   *  de quelques pixels autour de la place (deux sinus par axe, vitesse et phase propres à la note), absente en
   *  mouvement réduit. */
  spread() {
    const { L, nodes, dim } = this;
    const done = this.grow >= this.growEnd;
    const t = this.time;
    nodes.forEach((node, i) => {
      node.k = done ? 1 : ease(clamp((this.grow - Math.min(GROW_MAX, GROW_RING * (L.ring[i] - 1))) / GROW_DUR, 0, 1));
      const p = dim === 3 ? node.p3 : node.p2;
      placeNode(L, i, node.k, dim, p);
      if (dim === 2 && node.off) {
        p.x += node.off.x;
        p.y += node.off.y;
      }
      if (this.reduced || (this.drag?.kind === "node" && node === this.drag.node)) return;
      const [wx, wy, fx, fy] = node.drift;
      const a = (DRIFT / 1.5) * node.k;
      p.x += a * (Math.sin(wx * t + fx) + 0.5 * Math.sin(2.3 * wy * t + fy));
      p.y += a * (Math.sin(wy * t + fy) + 0.5 * Math.sin(1.7 * wx * t + fx + 1));
      if (dim === 3) p.z += a * (Math.sin(0.8 * (wx + wy) * t + fx + fy) + 0.5 * Math.sin(1.3 * wx * t + fy));
    });
  }

  /** Chaque image : l'ouverture, la dérive, et l'instant où le survol change. */
  update(dt) {
    if (this.hover !== this._hover) {
      this._hover = this.hover;
      this.hoverT = this.time;
    }
    const growing = this.grow < this.growEnd;
    if (growing) this.grow += dt;
    if (growing || !this.reduced) this.spread();
    this.animated = growing || !this.reduced; // la dérive garde la boucle en marche, sauf en mouvement réduit
  }

  // ------------------------------------------------------------ Cadrage

  /** Cadre toute la disposition dans le canvas, avec une marge pour les
   *  étiquettes. */
  fit() {
    if (!this.nodes.length) return;
    const layout = this.layout();
    layout.fitted = true;
    if (this.dim === 3) this.fit3();
    else this.fit2();
  }

  margins() {
    return [Math.min(100, this.width * 0.16), Math.min(46, this.height * 0.09)];
  }

  fit2() {
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    for (const p of this.pos[2]) {
      minX = Math.min(minX, p.x);
      maxX = Math.max(maxX, p.x);
      minY = Math.min(minY, p.y);
      maxY = Math.max(maxY, p.y);
    }
    const [padX, padY] = this.margins();
    const spanX = Math.max(maxX - minX, 1);
    const spanY = Math.max(maxY - minY, 1);
    // Le cadre n'est pas carré : on étire un peu la disposition sur le grand
    // côté (les distances d'un graphe ne veulent rien dire), pour qu'elle le
    // remplisse au lieu de rester au milieu.
    const fitX = (this.width - 2 * padX) / spanX;
    const fitY = (this.height - 2 * padY) / spanY;
    const ax = clamp(fitX / fitY, 0.5, 2.2);
    const scale = clamp(Math.min(fitY, fitX / ax), 0.05, 12);
    this.view.scale = scale;
    this.view.ax = ax;
    this.view.x = -((minX + maxX) / 2) * scale * ax;
    this.view.y = -((minY + maxY) / 2) * scale;
    this.fitScale[2] = scale;
  }

  /** Le focale en pixels : le champ de vision vaut FOV sur le grand côté. */
  focal() {
    return Math.max(this.width, this.height) / 2 / Math.tan(FOV / 2);
  }

  /** Cadre toute la scène en 3D : le pivot est le centre de la sphère, au
   *  milieu du cadre, et la caméra recule juste assez pour que tout tienne,
   *  quel que soit l'angle de la rotation autour de la verticale. */
  fit3() {
    const P = this.pos[3];
    const R = this.sphereR;
    const { cam } = this;
    cam.R = R;
    cam.x = 0;
    cam.y = 0;
    const f = this.focal();
    const [padX, padY] = this.margins();
    // Un peu plus large que le pire angle (rare) : la marge absorbe, sans
    // jamais sortir du cadre.
    const allowX = Math.min((this.width / 2 - padX) * 1.25, this.width / 2 - 16);
    const allowY = Math.min((this.height / 2 - padY) * 1.25, this.height / 2 - 16);
    const sp = Math.sin(cam.pitch);
    const cp = Math.cos(cam.pitch);
    const turns = [];
    for (let k = 0; k < 12; k += 1) turns.push([Math.sin((k / 12) * Math.PI * 2), Math.cos((k / 12) * Math.PI * 2)]);
    const fits = (dist) => {
      for (const [sy, cy2] of turns) {
        for (const p of P) {
          const x1 = p.x * cy2 + p.z * sy;
          const z1 = -p.x * sy + p.z * cy2;
          const y2 = p.y * cp + z1 * sp;
          const z2 = -p.y * sp + z1 * cp;
          const d = dist - z2;
          if (d <= 0) return false;
          if ((Math.abs(x1) * f) / d > allowX || (Math.abs(y2) * f) / d > allowY) return false;
        }
      }
      return true;
    };
    let lo = R * 1.3;
    let hi = R * 60;
    for (let i = 0; i < 30; i += 1) {
      const mid = (lo + hi) / 2;
      if (fits(mid)) hi = mid;
      else lo = mid;
    }
    cam.dist = hi;
    cam.fitDist = hi;
  }

  /** Le zoom depuis le cadrage automatique : 1 quand tout est dans le cadre. */
  zoomRel() {
    if (this.dim === 3) return this.cam.fitDist / (this.cam.dist || 1);
    return this.view.scale / (this.fitScale[2] || 1);
  }

  /** Recentre et recadre (double-clic dans le vide, touche 0) : le graphe
   *  entier, au milieu, sans toucher à l'angle de la 3D. */
  reframe() {
    this.layout().userMoved = false;
    this.vel.yaw = 0;
    this.vel.pitch = 0;
    this.fit();
    this.touched();
    this.requestDraw();
  }

  // ------------------------------------------------------------ Boucle

  loop() {
    this.step = (now) => {
      this.raf = 0;
      // Le graphe n'est plus dans la page (navigation) : on arrête tout, la
      // boucle comprise.
      if (this.stopped || !this.el.isConnected) {
        this.stop();
        if (current && current.el === this.el) current = null;
        return;
      }
      // Seule la dérive bouge (ni ouverture, ni survol, ni glisser, ni caméra en 3D) : un pas de 40 ms la fait avancer de
      // moins d'un pixel, inutile de redessiner à chaque image de l'écran.
      const still =
        !this.dirty && this.grow >= this.growEnd && !this.drag && !this.hover &&
        (this.dim === 2 || (this.spin === 0 && this.vel.yaw === 0 && this.vel.pitch === 0 && now - this.lastInput <= IDLE_MS));
      if (still && this.layout().fitted && now - this.lastDraw < CALM_MS) {
        this.raf = requestAnimationFrame(this.step);
        return;
      }
      this.lastDraw = now;
      this.frame += 1;
      const dt = this.last ? Math.min((now - this.last) / 1000, 0.05) : 0.016;
      this.last = now;
      this.time = now / 1000;
      this.update(dt);
      const layout = this.layout();
      let draw = this.dirty || this.animated;
      if (!layout.fitted && !layout.userMoved) {
        this.fit();
        draw = true;
      }
      if (this.dim === 3 && !this.reduced && this.animateCamera(now, dt)) draw = true;
      if (this.frame % 90 === 1) {
        this.colors = null; // le thème ou l'espace a pu changer
        draw = true;
      }
      if (draw) {
        this.dirty = false;
        this.draw();
      }
      // En 3D la boucle tourne tant que le graphe est dans la page (rotation) ;
      // en 2D, tant que quelque chose bouge (ouverture, dérive) ; en mouvement
      // réduit elle ne démarre pas (`requestDraw` dessine tout de suite).
      if (this.animated || this.dim === 3 || this.drag) this.raf = requestAnimationFrame(this.step);
    };
    this.raf = requestAnimationFrame(this.step);
  }

  /** Ce qui bouge sans qu'on y touche, en 3D : la rotation qui s'amortit
   *  après un lâcher (inertie), et la rotation lente au repos. Rend vrai si la
   *  caméra a bougé. Jamais la simulation : la disposition reste posée. */
  animateCamera(now, dt) {
    const { cam, vel } = this;
    let moved = false;
    // Inertie : seulement quand on a lâché.
    if (!this.drag && (Math.abs(vel.yaw) > 0.02 || Math.abs(vel.pitch) > 0.02)) {
      cam.yaw += vel.yaw * dt;
      const pitch = clamp(cam.pitch + vel.pitch * dt, -PITCH_MAX, PITCH_MAX);
      if (pitch !== cam.pitch + vel.pitch * dt) vel.pitch = 0; // butée : l'inclinaison s'arrête
      cam.pitch = pitch;
      const decay = Math.exp(-dt / INERTIA);
      vel.yaw *= decay;
      vel.pitch *= decay;
      moved = true;
    } else if (!this.drag) {
      vel.yaw = 0;
      vel.pitch = 0;
    }
    // Rotation lente : démarre doucement après un repos, s'arrête vite au
    // moindre geste, sans à-coup.
    const idle = !this.drag && !this.hover && vel.yaw === 0 && vel.pitch === 0 && now - this.lastInput > IDLE_MS;
    this.spin += ((idle ? 1 : 0) - this.spin) * (1 - Math.exp(-dt / (idle ? 1.2 : 0.12)));
    if (!idle && this.spin < 0.002) this.spin = 0;
    if (this.spin > 0) {
      cam.yaw += SPIN * this.spin * dt;
      moved = true;
    }
    return moved;
  }

  /** Redessine à la prochaine image. */
  requestDraw() {
    if (this.stopped || !this.nodes.length) return;
    this.dirty = true;
    if (this.reduced || !this.step) {
      // Mouvement réduit : pas de boucle, on dessine tout de suite.
      this.dirty = false;
      this.draw();
    } else if (!this.raf) {
      this.raf = requestAnimationFrame(this.step);
    }
  }

  // ------------------------------------------------------------ Projection

  /** Place chaque nœud à l'écran : sx, sy, profondeur sz (grand = proche),
   *  perspective sp et rayon en pixels rpx. */
  projectAll() {
    const { width, height } = this;
    const zoom = clamp(this.zoomRel(), 0.65, 2);
    // Un point ne dépasse jamais 0,3 écart de couronne (en pixels) : deux notes voisines ne se recouvrent pas,
    // même quand le graphe est dense et que le cadrage le rapetisse.
    const cap = 0.3 * this.L.S * (this.dim === 3 ? this.focal() / this.cam.dist : this.view.scale);
    if (this.dim === 3) {
      const { cam } = this;
      const f = this.focal();
      const near = cam.R * NEAR;
      const sy = Math.sin(cam.yaw);
      const cy = Math.cos(cam.yaw);
      const sp = Math.sin(cam.pitch);
      const cp = Math.cos(cam.pitch);
      this.rot = { sy, cy, sp, cp };
      this.f = f;
      for (const node of this.nodes) {
        const p = node.p3;
        const x1 = p.x * cy + p.z * sy;
        const z1 = -p.x * sy + p.z * cy;
        const y2 = p.y * cp + z1 * sp;
        const z2 = -p.y * sp + z1 * cp;
        // Profondeur d, mesurée depuis la caméra : en deçà du plan proche, le
        // nœud est masqué (il ne passe jamais derrière la caméra).
        const d = cam.dist - z2;
        node.hidden = d < near;
        const k = f / Math.max(d, near);
        node.sx = width / 2 + cam.x + x1 * k;
        node.sy = height / 2 + cam.y + y2 * k;
        node.sz = z2;
        node.sp = clamp(cam.dist / Math.max(d, near), 0, 4);
        node.rpx = Math.min(node.radius * zoom * node.sp, cap * node.sp);
      }
    } else {
      const { view } = this;
      for (const node of this.nodes) {
        const p = node.p2;
        node.sx = p.x * view.scale * view.ax + width / 2 + view.x;
        node.sy = p.y * view.scale + height / 2 + view.y;
        node.hidden = false;
        node.sz = 0;
        node.sp = 1;
        node.rpx = Math.min(node.radius * zoom, cap);
      }
    }
  }

  /** De 0 (tout au fond) à 1 (tout devant) : la profondeur d'un nœud en 3D. */
  depth(node) {
    return this.dim === 3 ? clamp((node.sz / this.cam.R + 1) / 2, 0, 1) : 1;
  }

  toWorld2(px, py) {
    return [
      (px - this.width / 2 - this.view.x) / (this.view.scale * this.view.ax),
      (py - this.height / 2 - this.view.y) / this.view.scale,
    ];
  }

  // ------------------------------------------------------------ Dessin

  draw() {
    if (!this.colors) this.readColors();
    const { ctx, colors } = this;
    const three = this.dim === 3;
    this.projectAll();
    ctx.setTransform(this.dpr, 0, 0, this.dpr, 0, 0);
    ctx.clearRect(0, 0, this.width, this.height);
    const hover = this.hover;
    const near = new Set();
    if (hover) {
      near.add(hover);
      for (const [a, b] of this.edges) {
        if (a === hover) near.add(b);
        if (b === hover) near.add(a);
      }
    }

    // Les liens, puis les notes, du plus loin au plus proche en 3D.
    this.drawBackground();
    this.drawEdges(hover, three);
    this.drawNodes(hover, near, three);
    ctx.globalAlpha = 1;

    // Étiquettes, puis la bulle de la note survolée.
    ctx.font = `${LABEL_FONT}px ${colors.font}`;
    ctx.textBaseline = "middle";
    ctx.lineJoin = "round";
    ctx.lineWidth = 3;
    const tooltip = hover ? this.tooltipBox(hover) : null;
    for (const label of this.placeLabels(hover, near, tooltip)) this.drawLabel(label, hover, near, three);
    ctx.font = `${LABEL_FONT}px ${colors.font}`; // la bulle reprend la police des étiquettes de base
    this.drawForeground();
    ctx.globalAlpha = 1;
    ctx.textAlign = "left";
    if (tooltip) this.drawTooltip(tooltip);
  }

  nodeAlpha(node, hover, near, three) {
    let alpha = three ? DEPTH_FAR + (1 - DEPTH_FAR) * this.depth(node) : 1;
    if (hover && !near.has(node)) alpha *= 0.3;
    return alpha;
  }

  /** Fond : en 3D le graticule de la sphère (6 méridiens, 5 parallèles, moitié avant plus nette), en 2D un papier
   *  millimétré en croix discrètes. */
  drawBackground() {
    const { ctx, width: w, height: h } = this;
    ctx.lineWidth = 1;
    if (this.dim === 3) {
      const R = this.sphereR * 1.04;
      const front = new Path2D();
      const back = new Path2D();
      const line = (f) => {
        let prev = null;
        for (let i = 0; i <= 48; i += 1) {
          const p = f(i / 48);
          const q = this.proj3(p[0] * R, p[1] * R, p[2] * R);
          if (prev && !q[3] && !prev[3]) {
            const path = (q[2] + prev[2]) / 2 > 0 ? front : back;
            path.moveTo(prev[0], prev[1]);
            path.lineTo(q[0], q[1]);
          }
          prev = q;
        }
      };
      for (let k = 0; k < 6; k += 1) {
        line((t) => {
          const a = (k / 6) * Math.PI;
          const la = (t - 0.5) * Math.PI;
          return [Math.cos(la) * Math.cos(a), Math.sin(la), Math.cos(la) * Math.sin(a)];
        });
      }
      for (let k = -2; k <= 2; k += 1) {
        line((t) => {
          const la = (k / 6) * Math.PI;
          const a = t * Math.PI * 2;
          return [Math.cos(la) * Math.cos(a), Math.sin(la), Math.cos(la) * Math.sin(a)];
        });
      }
      ctx.strokeStyle = rgba(this.T, 0.05);
      ctx.stroke(back);
      ctx.strokeStyle = rgba(this.T, 0.13);
      ctx.stroke(front);
    } else {
      const g = 48;
      const p = new Path2D();
      const ox = (((this.view.x + w / 2) % g) + g) % g;
      const oy = (((this.view.y + h / 2) % g) + g) % g;
      for (let x = ox; x < w; x += g) {
        for (let y = oy; y < h; y += g) {
          p.moveTo(x - 3, y);
          p.lineTo(x + 3, y);
          p.moveTo(x, y - 3);
          p.lineTo(x, y + 3);
        }
      }
      ctx.strokeStyle = rgba(this.T, 0.16);
      ctx.stroke(p);
    }
  }

  /** Cadre d'instrument : quatre angles et la lecture de la caméra. */
  drawForeground() {
    const { ctx, width: w, height: h } = this;
    const m = 14;
    const len = 10;
    ctx.globalAlpha = 0.55;
    ctx.strokeStyle = rgba(this.T, 1);
    ctx.lineWidth = 1;
    ctx.beginPath();
    for (const [x, y, sx, sy] of [[m, m, 1, 1], [w - m, m, -1, 1], [m, h - m, 1, -1], [w - m, h - m, -1, -1]]) {
      ctx.moveTo(x, y + sy * len);
      ctx.lineTo(x, y);
      ctx.lineTo(x + sx * len, y);
    }
    ctx.stroke();
    ctx.globalAlpha = 0.7;
    ctx.fillStyle = this.colors.muted;
    ctx.textAlign = "left";
    ctx.textBaseline = "alphabetic";
    ctx.font = `10.5px ${this.mono}`;
    ctx.letterSpacing = "1px";
    const az = (((this.cam.yaw * DEG) % 360) + 360) % 360;
    const el = this.cam.pitch * DEG;
    const zoom = this.zoomRel().toFixed(2);
    ctx.fillText(this.dim === 3 ? `AZ ${az.toFixed(0).padStart(3, "0")}°   EL ${el.toFixed(0).padStart(2, "0")}°   ×${zoom}` : `PLAN   ×${zoom}`, m + 8, h - m - 8);
    ctx.letterSpacing = "0px";
    ctx.textBaseline = "middle";
    ctx.globalAlpha = 1;
  }

  /** Projection d'un point du monde avec la caméra courante (même calcul que `projectAll`). */
  /** `out` : le tableau où écrire le résultat (sinon un neuf) ; la boucle des liens en réutilise un. */
  proj3(x, y, z, out = [0, 0, 0, false]) {
    const { sy, cy, sp, cp } = this.rot;
    const { cam } = this;
    const x1 = x * cy + z * sy;
    const z1 = -x * sy + z * cy;
    const y2 = y * cp + z1 * sp;
    const z2 = -y * sp + z1 * cp;
    const near = cam.R * NEAR;
    const k = this.f / Math.max(cam.dist - z2, near);
    out[0] = this.width / 2 + cam.x + x1 * k;
    out[1] = this.height / 2 + cam.y + y2 * k;
    out[2] = z2;
    out[3] = cam.dist - z2 < near;
    return out;
  }

  /** Le chemin d'un lien de `from` à `to`, dans this.path ; rend le nombre de points. Droit dans une constellation ;
   *  entre deux constellations : en 3D un arc qui longe la sphère, en 2D une courbe qui s'écarte du centre.
   *  `smooth` : en 2D, la courbe est rendue telle quelle, en trois points (départ, contrôle, arrivée) et -1, pour
   *  `quadraticCurveTo` ; sinon elle est découpée en 16 segments (le trait du survol se dessine par morceaux). */
  trace(from, to, cross, three, smooth = false) {
    const P = this.path;
    if (!cross) {
      P[0] = from.sx;
      P[1] = from.sy;
      P[2] = to.sx;
      P[3] = to.sy;
      return 2;
    }
    if (three) {
      const a = from.p3;
      const b = to.p3;
      const R = this.L.R;
      const mx = (a.x + b.x) / 2;
      const my = (a.y + b.y) / 2;
      const mz = (a.z + b.z) / 2;
      const m = hyp(mx, my, mz) || 1;
      // Le milieu de l'arc est sur la sphère.
      const cx = (2 * R * mx) / m - mx;
      const cy = (2 * R * my) / m - my;
      const cz = (2 * R * mz) / m - mz;
      // Un arc court n'a pas besoin de 16 segments : un tous les ~24 px de corde, entre 6 et 16.
      const N = smooth ? clamp(Math.ceil(hyp(to.sx - from.sx, to.sy - from.sy) / 24), 6, 16) : 16;
      for (let k = 0; k <= N; k += 1) {
        const t = k / N;
        const u = 1 - t;
        const w0 = u * u;
        const w1 = 2 * u * t;
        const w2 = t * t;
        const q = this.proj3(w0 * a.x + w1 * cx + w2 * b.x, w0 * a.y + w1 * cy + w2 * b.y, w0 * a.z + w1 * cz + w2 * b.z, this.q);
        P[2 * k] = q[0];
        P[2 * k + 1] = q[1];
      }
      return N + 1;
    }
    const ox = this.width / 2 + this.view.x; // l'origine du plan à l'écran
    const oy = this.height / 2 + this.view.y;
    const mx = (from.sx + to.sx) / 2;
    const my = (from.sy + to.sy) / 2;
    let nx = -(to.sy - from.sy) * 0.18;
    let ny = (to.sx - from.sx) * 0.18;
    // Du côté extérieur.
    if ((mx + nx - ox) ** 2 + (my + ny - oy) ** 2 < (mx - nx - ox) ** 2 + (my - ny - oy) ** 2) {
      nx = -nx;
      ny = -ny;
    }
    const cx = mx + nx;
    const cy = my + ny;
    if (smooth) {
      P[0] = from.sx;
      P[1] = from.sy;
      P[2] = cx;
      P[3] = cy;
      P[4] = to.sx;
      P[5] = to.sy;
      return -1;
    }
    for (let k = 0; k <= 16; k += 1) {
      const t = k / 16;
      const u = 1 - t;
      P[2 * k] = u * u * from.sx + 2 * u * t * cx + t * t * to.sx;
      P[2 * k + 1] = u * u * from.sy + 2 * u * t * cy + t * t * to.sy;
    }
    return 17;
  }

  /** Transparence d'un lien : plus faible entre constellations, au fond en 3D, hors du survol, à l'ouverture. */
  edgeAlpha(edge, hover, three) {
    const [a, b] = edge;
    const lit = hover && (a === hover || b === hover);
    const depth = three ? (this.depth(a) + this.depth(b)) / 2 : 1;
    let alpha = (lit ? 0.95 : edge.cross ? 0.2 : 0.38) * (0.25 + 0.75 * depth);
    if (hover && !lit) alpha *= 0.3;
    if (this.grow < this.growEnd) alpha *= 0.2 + 0.8 * Math.min(a.k, b.k); // les liens apparaissent avec les notes
    return alpha;
  }

  /** Tous les liens. Trier une dizaine de milliers de traits un à un coûte cher au canvas : on les range par
   *  transparence (arrondie) et par sorte, et chaque lot part en un seul tracé. En 3D la transparence suit la
   *  profondeur, donc l'ordre croissant va du fond vers l'avant. Les liens du survol, animés, sont tracés à part. */
  drawEdges(hover, three) {
    const { ctx, edges } = this;
    if (!this.edgeKeys || this.edgeKeys.length < edges.length) this.edgeKeys = new Float64Array(edges.length);
    const keys = this.edgeKeys;
    let m = 0;
    for (let i = 0; i < edges.length; i += 1) {
      const edge = edges[i];
      if (edge[0].hidden || edge[1].hidden) continue;
      const level = Math.round(this.edgeAlpha(edge, hover, three) * ALPHA_Q);
      if (level > 0) keys[m++] = (level * 3 + (hover && (edge[0] === hover || edge[1] === hover) ? 2 : edge.cross ? 1 : 0)) * KEY + i;
    }
    const sorted = keys.subarray(0, m).sort();
    let batch = -1;
    for (let k = 0; k < m; k += 1) {
      const rank = Math.floor(sorted[k] / KEY);
      const edge = edges[sorted[k] - rank * KEY];
      if (rank % 3 === 2) {
        if (batch >= 0) ctx.stroke();
        batch = -1;
        this.drawEdge(edge, hover, three);
        continue;
      }
      if (rank !== batch) {
        if (batch >= 0) ctx.stroke();
        batch = rank;
        ctx.globalAlpha = Math.floor(rank / 3) / ALPHA_Q;
        ctx.lineWidth = rank % 3 ? 0.6 : 0.8;
        ctx.strokeStyle = this.css.T;
        ctx.beginPath();
      }
      const n = this.trace(edge[0], edge[1], edge.cross, three, true);
      const P = this.path;
      ctx.moveTo(P[0], P[1]);
      if (n < 0) ctx.quadraticCurveTo(P[2], P[3], P[4], P[5]);
      else for (let j = 1; j < n; j += 1) ctx.lineTo(P[2 * j], P[2 * j + 1]);
    }
    if (batch >= 0) ctx.stroke();
  }

  /** Un lien du survol : à l'accent, plus épais, et le trait se dessine depuis la note visée. */
  drawEdge(edge, hover, three) {
    const { ctx } = this;
    const [a, b] = edge;
    const [from, to] = b === hover ? [b, a] : [a, b];
    ctx.globalAlpha = this.edgeAlpha(edge, hover, three);
    ctx.strokeStyle = this.css.A;
    ctx.lineWidth = 1.4;
    // Le trait du survol se dessine depuis la note visée (0,35 s) ; sans mouvement, tout de suite.
    const p = this.reduced ? 1 : clamp((this.time - this.hoverT) / 0.35, 0, 1);
    const n = this.trace(from, to, edge.cross, three);
    const P = this.path;
    const last = (n - 1) * p;
    const whole = Math.floor(last);
    ctx.beginPath();
    ctx.moveTo(P[0], P[1]);
    for (let k = 1; k <= whole; k += 1) ctx.lineTo(P[2 * k], P[2 * k + 1]);
    if (whole < n - 1) {
      const f = last - whole;
      ctx.lineTo(P[2 * whole] + (P[2 * whole + 2] - P[2 * whole]) * f, P[2 * whole + 1] + (P[2 * whole + 3] - P[2 * whole + 1]) * f);
    }
    ctx.stroke();
  }

  /** Toutes les notes : les points ordinaires de même transparence partent en un seul tracé (en 2D, hors survol,
   *  un seul pour toutes) ; épinglées, centres, absentes et note survolée sont dessinées une à une, par-dessus. */
  drawNodes(hover, near, three) {
    const { ctx, nodes } = this;
    if (!this.nodeKeys || this.nodeKeys.length < nodes.length) this.nodeKeys = new Float64Array(nodes.length);
    const keys = this.nodeKeys;
    const growing = this.grow < this.growEnd;
    let m = 0;
    for (let i = 0; i < nodes.length; i += 1) {
      const node = nodes[i];
      const { sx, sy } = node;
      if (node.hidden || sx < -30 || sy < -30 || sx > this.width + 30 || sy > this.height + 30) continue;
      const level = Math.round(this.nodeAlpha(node, hover, near, three) * (growing ? 0.3 + 0.7 * node.k : 1) * ALPHA_Q);
      const plain = !node.pinned && !node.anchor && node.type !== MISSING && node !== hover;
      keys[m++] = (level * 2 + (plain ? 0 : 1)) * KEY + i;
    }
    const sorted = keys.subarray(0, m).sort();
    let batch = -1;
    for (let k = 0; k < m; k += 1) {
      const rank = Math.floor(sorted[k] / KEY);
      const node = nodes[sorted[k] - rank * KEY];
      if (rank % 2) {
        if (batch >= 0) ctx.fill();
        batch = -1;
        this.drawNode(node, hover, near, three);
        continue;
      }
      if (rank !== batch) {
        if (batch >= 0) ctx.fill();
        batch = rank;
        ctx.globalAlpha = Math.floor(rank / 2) / ALPHA_Q;
        ctx.fillStyle = this.css.T;
        ctx.beginPath();
      }
      const r = Math.max(1.4, node.rpx);
      ctx.moveTo(node.sx + r, node.sy);
      ctx.arc(node.sx, node.sy, r, 0, 6.283);
    }
    if (batch >= 0) ctx.fill();
  }

  /** Étoile à quatre branches concaves. */
  star(x, y, R, r) {
    const { ctx } = this;
    ctx.beginPath();
    for (let i = 0; i < 8; i += 1) {
      const a = (i * Math.PI) / 4 - Math.PI / 2;
      const rr = i % 2 ? r : R;
      if (i) ctx.lineTo(x + Math.cos(a) * rr, y + Math.sin(a) * rr);
      else ctx.moveTo(x + Math.cos(a) * rr, y + Math.sin(a) * rr);
    }
    ctx.closePath();
  }

  /** Une note : un point dont la taille suit le nombre de liens, une étoile à l'accent de l'espace si elle est
   *  épinglée, une croix si elle est citée sans être écrite ; un anneau à l'accent marque le centre d'une constellation. */
  drawNode(node, hover, near, three) {
    if (node.hidden) return;
    const { ctx } = this;
    const { sx, sy } = node;
    if (sx < -30 || sy < -30 || sx > this.width + 30 || sy > this.height + 30) return;
    ctx.globalAlpha = this.nodeAlpha(node, hover, near, three) * (this.grow < this.growEnd ? 0.3 + 0.7 * node.k : 1);
    const r = node.rpx;
    if (node.type === MISSING) {
      ctx.strokeStyle = rgba(this.M, 1);
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(sx - 3, sy);
      ctx.lineTo(sx + 3, sy);
      ctx.moveTo(sx, sy - 3);
      ctx.lineTo(sx, sy + 3);
      ctx.stroke();
    } else if (node.pinned) {
      ctx.fillStyle = rgba(this.A, 1);
      this.star(sx, sy, r * 1.9, r * 0.35);
      ctx.fill();
      ctx.strokeStyle = rgba(this.A, 0.55);
      ctx.lineWidth = 0.8;
      ctx.beginPath();
      ctx.arc(sx, sy, r * 2.5, 0, 6.283);
      ctx.stroke();
    } else {
      ctx.fillStyle = rgba(this.T, 1);
      ctx.beginPath();
      ctx.arc(sx, sy, Math.max(1.4, r), 0, 6.283);
      ctx.fill();
      if (node.anchor) {
        ctx.strokeStyle = rgba(this.A, 0.7);
        ctx.lineWidth = 0.9;
        ctx.beginPath();
        ctx.arc(sx, sy, r + 3.5, 0, 6.283);
        ctx.stroke();
      }
    }
    if (node === hover) {
      // Un réticule à l'accent, qui tourne.
      ctx.globalAlpha = 1;
      ctx.strokeStyle = rgba(this.A, 1);
      ctx.lineWidth = 1;
      ctx.setLineDash([4, 5]);
      ctx.lineDashOffset = this.reduced ? 0 : -this.time * 16;
      ctx.beginPath();
      ctx.arc(sx, sy, r + 9, 0, 6.283);
      ctx.stroke();
      ctx.setLineDash([]);
    }
  }

  /** Les étiquettes sont parcimonieuses : épinglées, centres de constellation, voisins du survol. */
  drawLabel(label, hover, near, three) {
    const node = label.node;
    const { ctx, colors } = this;
    ctx.globalAlpha = this.nodeAlpha(node, hover, near, three);
    ctx.font = `10.5px ${this.mono}`;
    ctx.letterSpacing = "1.2px";
    ctx.textAlign = label.align;
    ctx.lineWidth = 3;
    ctx.strokeStyle = colors.surface;
    const text = label.text.toUpperCase();
    ctx.strokeText(text, label.tx, label.ty);
    ctx.fillStyle = hover && near.has(node) ? colors.text : colors.muted;
    ctx.fillText(text, label.tx, label.ty);
    ctx.letterSpacing = "0px";
  }

  // ------------------------------------------------------------ Étiquettes

  labelWidth(node) {
    const font = this.ctx.font;
    if (node.labelFont !== font) {
      node.labelText =
        node.title.length > LABEL_MAX ? `${node.title.slice(0, LABEL_MAX - 1)}…` : node.title;
      node.labelWidth = this.ctx.measureText(node.labelText.toUpperCase()).width;
      node.labelFont = font;
    }
    return node.labelWidth;
  }

  /** Place les étiquettes sans qu'elles se chevauchent ni masquent un autre
   *  nœud. On essaie les notes par ordre d'importance (survolée, voisines,
   *  épinglées et très liées, puis les plus proches en 3D) ; chacune prend le
   *  premier côté libre (à droite, à gauche, au-dessus, en dessous), et se
   *  tait si aucun ne l'est. Une note sans étiquette la retrouve au survol (la
   *  bulle) ou au zoom (plus de place). */
  placeLabels(hover, near, tooltip) {
    const { ctx } = this;
    ctx.font = `10.5px ${this.mono}`; // la police et l'espacement de `drawLabel`, pour mesurer juste
    ctx.letterSpacing = "1.2px";
    const W = this.width;
    const H = this.height;
    const h = LABEL_FONT + 3;
    const three = this.dim === 3;
    const visible = this.nodes.filter(
      (n) => !n.hidden && n.sx >= 0 && n.sx <= W && n.sy >= 0 && n.sy <= H && (hover ? near.has(n) : n.pinned || n.anchor),
    );
    const weight = (n) =>
      (n === hover ? 1e6 : 0) +
      (hover ? 1e4 : 0) +
      (n.pinned ? 60 : 0) +
      n.degree * 10 +
      (three ? this.depth(n) * 8 : 0);
    visible.sort((a, b) => weight(b) - weight(a));
    // Les obstacles : la bulle, puis les étiquettes déjà posées.
    const taken = tooltip ? [tooltip] : [];
    const placed = [];
    const rounds = this.nodes.filter((n) => !n.hidden && n.sx >= -20 && n.sx <= W + 20 && n.sy >= -20 && n.sy <= H + 20);
    for (const node of visible.slice(0, MAX_LABELS)) {
      if (node === hover) continue; // la bulle donne déjà son titre
      const w = this.labelWidth(node);
      const r = node.rpx;
      const sides = [node.side, "r", "l", "t", "b"].filter((s, i, all) => all.indexOf(s) === i);
      for (const side of sides) {
        let x0;
        let y0;
        let align = "left";
        let tx;
        if (side === "r") {
          x0 = node.sx + r + 4;
          y0 = node.sy - h / 2;
          tx = x0;
        } else if (side === "l") {
          x0 = node.sx - r - 4 - w;
          y0 = node.sy - h / 2;
          tx = x0 + w;
          align = "right";
        } else if (side === "t") {
          x0 = node.sx - w / 2;
          y0 = node.sy - r - 2 - h;
          tx = node.sx;
          align = "center";
        } else {
          x0 = node.sx - w / 2;
          y0 = node.sy + r + 2;
          tx = node.sx;
          align = "center";
        }
        const box = { x0: x0 - 2, y0, x1: x0 + w + 2, y1: y0 + h };
        if (box.x0 < 2 || box.y0 < 2 || box.x1 > W - 2 || box.y1 > H - 2) continue;
        if (taken.some((t) => overlaps(box, t))) continue;
        if (rounds.some((o) => o !== node && hitsCircle(box, o.sx, o.sy, o.rpx + 2))) continue;
        taken.push(box);
        node.side = side;
        placed.push({ node, text: node.labelText, tx, ty: y0 + h / 2 + 0.5, align });
        break;
      }
    }
    ctx.letterSpacing = "0px";
    return placed;
  }

  /** La bulle d'une note survolée : titre et type. */
  tooltipBox(node) {
    const { ctx, colors } = this;
    const title = node.title.length > 60 ? `${node.title.slice(0, 59)}…` : node.title;
    const kind =
      node.type === MISSING ? "à écrire" : node.pinned ? `${node.type} · épinglée` : node.type;
    ctx.font = `600 13px ${colors.font}`;
    const titleWidth = ctx.measureText(title).width;
    ctx.font = `12px ${colors.font}`;
    const kindWidth = ctx.measureText(kind).width;
    const w = Math.max(titleWidth, kindWidth) + 20;
    const h = 42;
    let x0 = node.sx + node.rpx + 8;
    let y0 = node.sy - node.rpx - h - 2;
    if (x0 + w > this.width - 2) x0 = node.sx - node.rpx - 8 - w;
    if (y0 < 2) y0 = node.sy + node.rpx + 8;
    x0 = clamp(x0, 2, Math.max(2, this.width - w - 2));
    y0 = clamp(y0, 2, Math.max(2, this.height - h - 2));
    return { x0, y0, x1: x0 + w, y1: y0 + h, title, kind };
  }

  drawTooltip(box) {
    const { ctx, colors } = this;
    ctx.globalAlpha = 1;
    ctx.beginPath();
    ctx.roundRect(box.x0, box.y0, box.x1 - box.x0, box.y1 - box.y0, 6);
    ctx.fillStyle = colors.surface;
    ctx.fill();
    ctx.lineWidth = 1;
    ctx.strokeStyle = colors.line;
    ctx.stroke();
    ctx.textAlign = "left";
    ctx.textBaseline = "middle";
    ctx.font = `600 13px ${colors.font}`;
    ctx.fillStyle = colors.text;
    ctx.fillText(box.title, box.x0 + 10, box.y0 + 14);
    ctx.font = `12px ${colors.font}`;
    ctx.fillStyle = colors.muted;
    ctx.fillText(box.kind, box.x0 + 10, box.y0 + 31);
  }

  // ------------------------------------------------------------ Interaction

  on(target, type, handler, options) {
    target.addEventListener(type, handler, options);
    this.listeners.push([target, type, handler, options]);
  }

  touched() {
    this.lastInput = performance.now();
  }

  /** Le nœud sous le point (px, py) de l'écran : en 3D le plus proche de
   *  l'écran (le plus en avant) parmi ceux qui sont visés ; en 2D, le dernier
   *  dessiné, donc celui du dessus. */
  nodeAt(px, py) {
    this.projectAll();
    let best = null;
    let bestZ = -Infinity;
    const three = this.dim === 3;
    this.nodes.forEach((node, i) => {
      if (node.hidden) return;
      const r = Math.max(node.rpx, 6) + 4;
      if ((node.sx - px) ** 2 + (node.sy - py) ** 2 > r * r) return;
      const z = three ? node.sz : i;
      if (z > bestZ) {
        best = node;
        bestZ = z;
      }
    });
    return best;
  }

  point(event) {
    const rect = this.canvas.getBoundingClientRect();
    return [event.clientX - rect.left, event.clientY - rect.top];
  }

  zoomAt(px, py, factor) {
    this.touched();
    if (this.dim === 3) {
      // La caméra avance ou recule (multiplicatif, entre des bornes) et le
      // point sous le curseur reste sous le curseur.
      const { cam } = this;
      const next = clamp(cam.dist / factor, cam.R * 0.4, cam.fitDist * 3);
      const ratio = cam.dist / next;
      const ox = px - this.width / 2;
      const oy = py - this.height / 2;
      cam.x = ox - (ox - cam.x) * ratio;
      cam.y = oy - (oy - cam.y) * ratio;
      cam.dist = next;
    } else {
      const before = this.toWorld2(px, py);
      this.view.scale = clamp(this.view.scale * factor, 0.1, 8);
      // Le point sous le curseur reste sous le curseur.
      this.view.x = px - this.width / 2 - before[0] * this.view.scale * this.view.ax;
      this.view.y = py - this.height / 2 - before[1] * this.view.scale;
    }
    this.layout().userMoved = true;
    this.requestDraw();
  }

  /** Tourne la scène : yaw autour de la verticale du monde, pitch borné. */
  orbit(yaw, pitch) {
    this.cam.yaw = yaw;
    this.cam.pitch = clamp(pitch, -PITCH_MAX, PITCH_MAX);
    this.touched();
    this.requestDraw();
  }

  /** Tab / Maj + Tab : la note suivante ou précédente, annoncée. Faux hors des bornes : le navigateur reprend la main (pas de piège clavier). */
  focusStep(delta) {
    const order = (this.order ||= navOrder(this.nodes));
    const next = stepIndex(this.kb, delta, order.length);
    if (next < 0) return false;
    this.kb = next;
    const node = (this.hover = this.nodes[order[next]]);
    this.say(node.type === MISSING ? `${node.title}, à écrire` : `${node.title}, ${node.degree} lien${node.degree > 1 ? "s" : ""}`);
    return true;
  }

  /** Le canvas rend le focus (Échap) ou le perd : plus de note choisie, l'aide revient. */
  focusEnd() {
    if (this.kb < 0) return;
    this.kb = -1;
    this.hover = null;
    this.sayHelp();
    this.requestDraw();
  }

  open(node) {
    if (!node || node.type === MISSING) return;
    const url = `${this.el.dataset.note}${encodeURIComponent(node.slug)}`;
    // Un lien comme les autres : htmx (hx-boost) change de page sans recharger.
    const link = document.createElement("a");
    link.href = url;
    link.hidden = true;
    this.el.appendChild(link);
    if (window.htmx) {
      window.htmx.process(link);
      link.click();
    } else {
      location.assign(url);
    }
    link.remove();
  }

  bind() {
    const canvas = this.canvas;

    this.on(canvas, "pointerdown", (event) => {
      if (event.button > 2) return;
      try {
        canvas.setPointerCapture(event.pointerId);
      } catch {
        // pointeur déjà relâché : sans capture, le glisser marche quand même
      }
      this.touched();
      // On a pris la main : la rotation lancée s'arrête.
      this.vel.yaw = 0;
      this.vel.pitch = 0;
      const [px, py] = this.point(event);
      this.pointers.set(event.pointerId, [px, py]);
      if (this.pointers.size === 2) {
        // Deux doigts : pincer zoome, glisser les deux ensemble déplace.
        const [a, b] = [...this.pointers.values()];
        this.drag = {
          kind: "pinch",
          distance: Math.hypot(a[0] - b[0], a[1] - b[1]),
          cx: (a[0] + b[0]) / 2,
          cy: (a[1] + b[1]) / 2,
        };
        return;
      }
      if (this.pointers.size > 2) return;
      // Clic milieu, clic droit ou Maj + glisser : déplacement latéral.
      const sideways = event.button === 1 || event.button === 2 || event.shiftKey;
      const node = this.nodeAt(px, py);
      if (this.dim === 3) {
        // En 3D, glisser tourne la scène, même en partant d'un nœud ; presque
        // sans mouvement, c'est un clic sur ce nœud.
        this.drag = sideways
          ? { kind: "slide", px, py, x: this.cam.x, y: this.cam.y, moved: false }
          : { kind: "orbit", node, moved: false, px, py, lastX: px, lastY: py, lastT: event.timeStamp };
      } else {
        this.drag =
          node && !sideways
            ? { kind: "node", node, moved: false, px, py }
            : { kind: "pan", moved: false, px, py, x: this.view.x, y: this.view.y };
      }
      this.requestDraw();
    });

    this.on(canvas, "pointermove", (event) => {
      const [px, py] = this.point(event);
      if (this.pointers.has(event.pointerId)) this.pointers.set(event.pointerId, [px, py]);
      const drag = this.drag;
      if (drag?.kind === "pinch") {
        if (this.pointers.size < 2) return;
        const [a, b] = [...this.pointers.values()];
        const distance = Math.hypot(a[0] - b[0], a[1] - b[1]);
        const cx = (a[0] + b[0]) / 2;
        const cy = (a[1] + b[1]) / 2;
        if (drag.distance > 0) this.zoomAt(cx, cy, distance / drag.distance);
        if (this.dim === 3) {
          this.cam.x += cx - drag.cx;
          this.cam.y += cy - drag.cy;
        } else {
          this.view.x += cx - drag.cx;
          this.view.y += cy - drag.cy;
        }
        drag.distance = distance;
        drag.cx = cx;
        drag.cy = cy;
        this.requestDraw();
        return;
      }
      if (drag?.kind === "orbit") {
        if (Math.hypot(px - drag.px, py - drag.py) > CLICK_SLOP) drag.moved = true;
        if (drag.moved) {
          // La scène suit la main (on l'attrape) : un glisser sur toute la
          // largeur fait un demi-tour, autant en hauteur qu'en largeur.
          const rate = Math.PI / this.width;
          const dyaw = (px - drag.lastX) * rate;
          const dpitch = (py - drag.lastY) * rate;
          const dt = Math.max((event.timeStamp - drag.lastT) / 1000, 0.004);
          // La vitesse du geste (lissée), pour l'inertie au lâcher.
          this.vel.yaw = clamp(0.6 * (dyaw / dt) + 0.4 * this.vel.yaw, -8, 8);
          this.vel.pitch = clamp(0.6 * (dpitch / dt) + 0.4 * this.vel.pitch, -8, 8);
          drag.lastX = px;
          drag.lastY = py;
          drag.lastT = event.timeStamp;
          this.orbit(this.cam.yaw + dyaw, this.cam.pitch + dpitch);
        }
        return;
      }
      if (drag?.kind === "slide") {
        if (Math.hypot(px - drag.px, py - drag.py) > CLICK_SLOP) drag.moved = true;
        if (drag.moved) {
          this.cam.x = drag.x + (px - drag.px);
          this.cam.y = drag.y + (py - drag.py);
          this.layout().userMoved = true;
          this.touched();
          this.requestDraw();
        }
        return;
      }
      if (drag?.kind === "node") {
        if (Math.hypot(px - drag.px, py - drag.py) > CLICK_SLOP) drag.moved = true;
        if (drag.moved) {
          // La note suit le doigt ; elle garde ce décalage par rapport à sa place calculée.
          const [wx, wy] = this.toWorld2(px, py);
          const base = { x: 0, y: 0 };
          placeNode(this.L, drag.node.index, drag.node.k, 2, base);
          drag.node.off = { x: wx - base.x, y: wy - base.y };
          drag.node.p2.x = wx;
          drag.node.p2.y = wy;
          this.requestDraw();
        }
        return;
      }
      if (drag?.kind === "pan") {
        if (Math.hypot(px - drag.px, py - drag.py) > CLICK_SLOP) drag.moved = true;
        if (drag.moved) {
          this.view.x = drag.x + (px - drag.px);
          this.view.y = drag.y + (py - drag.py);
          this.layout().userMoved = true;
          this.requestDraw();
        }
        return;
      }
      // Pas de bouton : on survole.
      this.touched();
      const hover = this.nodeAt(px, py);
      if (hover !== this.hover) {
        this.hover = hover;
        canvas.classList.toggle("is-link", !!hover && hover.type !== MISSING);
        this.requestDraw();
      }
    });

    const release = (event) => {
      this.pointers.delete(event.pointerId);
      const drag = this.drag;
      if (this.pointers.size > 0) return;
      this.drag = null;
      this.touched();
      if (drag?.kind === "node") {
        if (!drag.moved) this.open(drag.node);
        else this.requestDraw();
      } else if (drag?.kind === "orbit") {
        // Un glisser n'ouvre jamais une note : seulement un appui qui n'a
        // presque pas bougé. La rotation lancée continue si la main n'était
        // pas arrêtée avant le lâcher (et jamais en mouvement réduit).
        if (!drag.moved) this.open(drag.node);
        else if (this.reduced || event.type === "pointercancel" || event.timeStamp - drag.lastT > 90) {
          this.vel.yaw = 0;
          this.vel.pitch = 0;
        }
      }
      this.requestDraw();
    };
    this.on(canvas, "pointerup", release);
    this.on(canvas, "pointercancel", release);
    this.on(canvas, "pointerleave", () => {
      this.touched();
      if (this.hover && !this.drag) {
        this.hover = null;
        canvas.classList.remove("is-link");
      }
      this.requestDraw();
    });

    // Le clic droit sert au déplacement latéral : pas de menu du navigateur.
    this.on(canvas, "contextmenu", (event) => event.preventDefault());

    // Double-clic dans le vide : recentre et recadre.
    this.on(canvas, "dblclick", (event) => {
      const [px, py] = this.point(event);
      if (!this.nodeAt(px, py)) this.reframe();
    });

    // La molette zoome : l'écouteur est sur ce canvas, remplacé à chaque
    // navigation, donc rattaché à chaque `mount` (voir CLAUDE.md, « Écouteurs
    // JS »). Il n'est pas passif, pour que la page ne défile pas (ni ne zoome,
    // pour le pincement du trackpad, qui arrive ici avec ctrlKey) en même temps.
    this.on(
      canvas,
      "wheel",
      (event) => {
        event.preventDefault();
        // Lignes ou pages deviennent des pixels, puis un facteur doux.
        let delta = event.deltaY;
        if (event.deltaMode === 1) delta *= 16;
        else if (event.deltaMode === 2) delta *= this.height;
        delta = clamp(delta, -240, 240);
        const [px, py] = this.point(event);
        this.zoomAt(px, py, Math.exp(-delta * (event.ctrlKey ? 0.01 : 0.0015)));
      },
      { passive: false },
    );

    this.on(canvas, "blur", () => this.focusEnd());
    // Entré par Maj + Tab (l'élément quitté suit le canvas) : on arrive sur la dernière note.
    this.on(canvas, "focus", (event) => {
      const from = event.relatedTarget;
      if (from && this.nodes.length && canvas.compareDocumentPosition(from) & Node.DOCUMENT_POSITION_FOLLOWING && this.focusStep(-1)) this.requestDraw();
    });
    this.on(canvas, "keydown", (event) => {
      if (event.key === "Tab" && !event.ctrlKey && !event.altKey && !event.metaKey && this.nodes.length && this.focusStep(event.shiftKey ? -1 : 1)) {
        event.preventDefault();
        this.touched();
        this.requestDraw();
        return;
      }
      if (event.key === "Enter" && this.kb >= 0) {
        event.preventDefault();
        this.open(this.hover);
        return;
      }
      if (event.key === "Escape") {
        // Une note choisie : on la retire et le focus reste ; sinon on le rend.
        if (this.kb >= 0) this.focusEnd();
        else canvas.blur();
        return;
      }
      const step = 40;
      const turn = 0.12;
      const three = this.dim === 3;
      const arrows = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
      if (arrows[event.key]) {
        const [dx, dy] = arrows[event.key];
        if (three) {
          // Comme un glisser dans la direction de la flèche.
          this.orbit(this.cam.yaw + dx * turn, this.cam.pitch + dy * turn);
        } else {
          this.view.x -= dx * step;
          this.view.y -= dy * step;
          this.layout().userMoved = true;
        }
      } else if (event.key === "+" || event.key === "=") {
        this.zoomAt(this.width / 2, this.height / 2, 1.2);
      } else if (event.key === "-") {
        this.zoomAt(this.width / 2, this.height / 2, 1 / 1.2);
      } else if (event.key === "0") {
        if (three) {
          this.cam.yaw = YAW0;
          this.cam.pitch = PITCH0;
        }
        this.reframe();
      } else {
        return;
      }
      event.preventDefault();
      this.touched();
      this.requestDraw();
    });
  }

}

/** Deux rectangles { x0, y0, x1, y1 } se recouvrent-ils ? */
function overlaps(a, b) {
  return a.x0 < b.x1 && a.x1 > b.x0 && a.y0 < b.y1 && a.y1 > b.y0;
}

/** Le rectangle touche-t-il le disque de centre (cx, cy) et de rayon r ? */
function hitsCircle(box, cx, cy, r) {
  const x = clamp(cx, box.x0, box.x1);
  const y = clamp(cy, box.y0, box.y1);
  return (x - cx) ** 2 + (y - cy) ** 2 < r * r;
}
