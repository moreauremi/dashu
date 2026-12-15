// Graphe de la mémoire de Claude (src/memoire, page /memoire/graphe).
//
// Module ES écrit à la main, sans dépendance, sans WebGL : tout est dessiné
// sur un <canvas> 2D. Les notes et leurs liens sont placés par une disposition
// par forces (les nœuds se repoussent, les liens les rapprochent), en deux
// dimensions ou en trois :
//
//   2D  un rappel doux garde les nœuds dans le cadre ; déplacement, zoom à la
//       souris, au doigt et au clavier ; un nœud se déplace en le glissant.
//   3D  toutes les notes sont posées sur la surface d'une même sphère, comme
//       un globe : les forces s'exercent, puis chaque nœud est ramené sur la
//       sphère. Projection en perspective sur le même canvas : glisser fait
//       tourner la sphère (deux axes), la molette zoome, les nœuds lointains
//       sont plus petits et plus pâles et on dessine du plus loin au plus
//       proche. Une rotation lente tourne tant qu'on ne touche à rien.
//
// Le bouton « 2D / 3D » de l'en-tête de la carte ([data-mem-dim]) bascule ; le
// choix est gardé dans localStorage. Un clic sur une note l'ouvre.
//
// Couleurs : la note ordinaire est un rond blanc cerclé de la couleur de
// l'espace actif (la variable CSS --accent, lue à l'exécution) ; la note
// épinglée est pleine de cette couleur ; la note citée mais absente est en
// pointillé gris. Le type de la note ne se lit qu'au survol.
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

// Réglages de la simulation.
const REPULSION = 3600; // force entre deux nœuds, en 1/d²
const REPULSION_RANGE = 800; // au-delà, ils s'ignorent
const SPRING = 0.04; // raideur d'un lien
const REST = 66; // longueur d'un lien au repos
const GRAVITY = 0.0065; // rappel vers le centre (plus faible sur le grand côté du cadre)
const DAMPING = 0.82;
const COOLING = 0.985; // l'agitation baisse à chaque image
const SETTLED = 0.02; // en dessous, la disposition est posée
const MAX_NODES = 1500; // au-delà, on ne dessine que les plus liés

// Vue 3D : les nœuds sont sur une sphère centrée à l'origine ; son rayon vient
// du nombre de nœuds, pour que la surface offre SPHERE_SPACING pixels de côté
// à chacun. Les liens y ont une longueur de repos en part du rayon (SPHERE_REST),
// la répulsion y est plus forte (SPHERE_REPULSION) et un nœud très lié tire ses
// voisins moins fort (son ressort est divisé par √(degré a · degré b) / SPHERE_DEGREE) :
// sans cela, quelques notes-index reliées à presque tout rassemblent les autres
// sur une calotte et laissent l'autre face vide.
const SPHERE_SPACING = 56;
const SPHERE_REST = 0.6;
const SPHERE_REPULSION = 18000;
const SPHERE_DEGREE = 4;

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
const ARC_STEP = (8 * Math.PI) / 180; // un segment par 8° d'arc de lien, en 3D
const ARC_MAX = 16; // segments au plus par lien

// Étiquettes.
const LABEL_FONT = 12;
const LABEL_MAX = 28; // caractères
const MAX_LABELS = 160; // au-delà, seules les plus importantes sont tentées

const clamp = (value, min, max) => Math.min(max, Math.max(min, value));

/** Le rayon de la sphère pour `n` nœuds : 4πR² = n · SPHERE_SPACING². */
function sphereRadius(n) {
  return SPHERE_SPACING * Math.sqrt(Math.max(n, 1) / (4 * Math.PI));
}

/** Le point `i` sur `n` de la spirale de Fibonacci à la surface de la sphère de
 *  rayon `R` : une répartition régulière, la même à chaque chargement. */
function fibonacciPoint(i, n, R) {
  const y = 1 - (2 * (i + 0.5)) / Math.max(n, 1);
  const r = Math.sqrt(Math.max(0, 1 - y * y));
  const angle = i * 2.399963; // l'angle d'or
  return { x: Math.cos(angle) * r * R, y: y * R, z: Math.sin(angle) * r * R };
}

/** Ramène `p` sur la sphère de rayon `R` (au pôle s'il est au centre) et lui
 *  retire sa vitesse radiale : il ne glisse plus que sur la surface. */
function projectOnSphere(p, R) {
  const d = Math.hypot(p.x, p.y, p.z);
  if (d < 1e-6) {
    p.x = 0;
    p.y = R;
    p.z = 0;
    return;
  }
  const ux = p.x / d;
  const uy = p.y / d;
  const uz = p.z / d;
  p.x = ux * R;
  p.y = uy * R;
  p.z = uz * R;
  const radial = p.vx * ux + p.vy * uy + p.vz * uz;
  p.vx -= radial * ux;
  p.vy -= radial * uy;
  p.vz -= radial * uz;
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
  return { alpha: 1, userMoved: false, fitted: false };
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
    this.pos = { 2: [], 3: [] }; // les coordonnées de chaque disposition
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
    this.dirty = false;
    this.stopped = false;
    this.reduced = false;
    this.step = null; // l'image suivante de la boucle d'animation
    this.listeners = [];
    this.probes = [];
    this.toggle = null;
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
      // Pas d'animation : la disposition est calculée d'un coup.
      this.settle();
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
    const n = nodes.length;
    nodes.forEach((node, i) => this.addNode(node.slug, node.title, node.type, !!node.epinglee, i));
    // Un lien vers une note absente : un nœud creux, qui n'ouvre rien.
    for (const [from, to] of links) {
      for (const slug of [from, to]) {
        if (!this.bySlug.has(slug) && this.nodes.length < MAX_NODES + 200) {
          this.addNode(slug, slug, MISSING, false, this.nodes.length);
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
    this.nodes.forEach((node) => {
      node.radius = 4.5 + Math.sqrt(node.degree) * 1.7 + (node.pinned ? 1 : 0);
    });
    // Tous les nœuds, notes absentes comprises, sur la sphère de départ.
    this.sphereR = sphereRadius(this.nodes.length);
    this.nodes.forEach((node, i) => Object.assign(node.p3, fibonacciPoint(i, this.nodes.length, this.sphereR)));
  }

  addNode(slug, title, type, pinned, i) {
    // Départ stable d'un chargement à l'autre : spirale en 2D (la sphère de
    // Fibonacci de la 3D est posée à la fin de `load`).
    const angle = i * 2.399963;
    const r2 = 26 * Math.sqrt(i + 1);
    const node = {
      index: this.nodes.length,
      slug,
      title: title || slug,
      type: type === MISSING ? MISSING : String(type || "index"),
      pinned,
      degree: 0,
      radius: 5,
      fixed: false,
      side: "r", // où l'étiquette s'est posée la dernière fois
      p2: { x: Math.cos(angle) * r2, y: Math.sin(angle) * r2, z: 0, vx: 0, vy: 0, vz: 0 },
      p3: { x: 0, y: 0, z: 0, vx: 0, vy: 0, vz: 0 },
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
    for (const name of ["white", "accent", MISSING, "text", "muted", "line", "surface"]) {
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
  }

  // ------------------------------------------------------------ Taille

  observe() {
    const resize = () => {
      const rect = this.canvas.getBoundingClientRect();
      this.dpr = window.devicePixelRatio || 1;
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
    if (this.reduced) {
      this.settle();
      this.draw();
    } else {
      this.fit();
      this.requestDraw();
    }
  }

  // ------------------------------------------------------------ Simulation

  /** Poids du rappel vers le centre sur chaque axe : plus faible sur le grand
   *  côté du cadre, pour que la disposition le remplisse au lieu de se tasser
   *  en rond au milieu. */
  gravity() {
    const m = Math.min(this.width, this.height);
    return [GRAVITY * (m / this.width) ** 3.5, GRAVITY * (m / this.height) ** 3.5];
  }

  tick(dim) {
    const P = this.pos[dim];
    const layout = this.layouts[dim];
    const three = dim === 3;
    const n = P.length;
    const alpha = layout.alpha;
    const range2 = REPULSION_RANGE * REPULSION_RANGE;
    const repulsion = three ? SPHERE_REPULSION : REPULSION;
    for (let i = 0; i < n; i += 1) {
      const a = P[i];
      for (let j = i + 1; j < n; j += 1) {
        const b = P[j];
        let dx = a.x - b.x;
        let dy = a.y - b.y;
        let dz = three ? a.z - b.z : 0;
        let d2 = dx * dx + dy * dy + dz * dz;
        if (d2 > range2) continue;
        if (d2 < 1) {
          // Deux nœuds au même endroit : on les écarte un peu au hasard.
          dx = Math.random() - 0.5;
          dy = Math.random() - 0.5;
          dz = three ? Math.random() - 0.5 : 0;
          d2 = dx * dx + dy * dy + dz * dz + 0.01;
        }
        const d = Math.sqrt(d2);
        const force = (repulsion * alpha) / (d2 + 30);
        const fx = (dx / d) * force;
        const fy = (dy / d) * force;
        const fz = (dz / d) * force;
        a.vx += fx;
        a.vy += fy;
        a.vz += fz;
        b.vx -= fx;
        b.vy -= fy;
        b.vz -= fz;
      }
    }
    const key = three ? "p3" : "p2";
    const pull = Math.max(alpha, 0.15);
    for (const [na, nb] of this.edges) {
      const a = na[key];
      const b = nb[key];
      const dx = b.x - a.x;
      const dy = b.y - a.y;
      const dz = three ? b.z - a.z : 0;
      const d = Math.sqrt(dx * dx + dy * dy + dz * dz) || 1;
      const rest = three ? SPHERE_REST * this.sphereR : REST + Math.sqrt(na.degree + nb.degree) * 4;
      const spring = three ? SPRING / Math.max(1, Math.sqrt(na.degree * nb.degree) / SPHERE_DEGREE) : SPRING;
      const force = (d - rest) * spring * pull;
      const fx = (dx / d) * force;
      const fy = (dy / d) * force;
      const fz = (dz / d) * force;
      a.vx += fx;
      a.vy += fy;
      a.vz += fz;
      b.vx -= fx;
      b.vy -= fy;
      b.vz -= fz;
    }
    if (three) {
      // Ni rappel ni recentrage : la sphère fixe la place des nœuds.
      for (const p of P) {
        p.vx *= DAMPING;
        p.vy *= DAMPING;
        p.vz *= DAMPING;
        p.x += p.vx;
        p.y += p.vy;
        p.z += p.vz;
        projectOnSphere(p, this.sphereR);
      }
      layout.alpha *= COOLING;
      return;
    }
    const [gx, gy] = this.gravity();
    let cx = 0;
    let cy = 0;
    for (let i = 0; i < n; i += 1) {
      const p = P[i];
      p.vx -= p.x * gx * pull;
      p.vy -= p.y * gy * pull;
      if (this.nodes[i].fixed) {
        p.vx = 0;
        p.vy = 0;
        p.vz = 0;
      } else {
        p.vx *= DAMPING;
        p.vy *= DAMPING;
        p.x += p.vx;
        p.y += p.vy;
      }
      cx += p.x;
      cy += p.y;
    }
    // Recentrage : la disposition reste autour de l'origine.
    if (n) {
      cx /= n;
      cy /= n;
      for (const p of P) {
        p.x -= cx;
        p.y -= cy;
      }
    }
    layout.alpha *= COOLING;
  }

  /** Pose la disposition courante d'un coup (mouvement réduit), puis la cadre. */
  settle() {
    const layout = this.layout();
    for (let i = 0; i < 500 && layout.alpha > SETTLED; i += 1) this.tick(this.dim);
    this.fit();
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
      this.frame += 1;
      const dt = this.last ? Math.min((now - this.last) / 1000, 0.05) : 0.016;
      this.last = now;
      const layout = this.layout();
      const simulating = layout.alpha > SETTLED;
      let draw = this.dirty;
      if (simulating) {
        // Deux pas par image : la disposition se pose plus vite.
        this.tick(this.dim);
        this.tick(this.dim);
        // Pendant que ça bouge, et une dernière fois à la fin, on garde le
        // tout dans le cadre.
        if (!layout.userMoved && (this.frame % 4 === 0 || layout.alpha <= SETTLED)) this.fit();
        draw = true;
      } else if (!layout.fitted && !layout.userMoved) {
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
      // en 2D, la disposition posée et rien en cours, elle s'arrête jusqu'à la
      // prochaine interaction (`requestDraw`).
      if (simulating || this.dim === 3 || this.drag) this.raf = requestAnimationFrame(this.step);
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

  /** Relance la simulation (un nœud déplacé en 2D). */
  wake() {
    const layout = this.layouts[2];
    if (this.step) {
      layout.alpha = Math.max(layout.alpha, 0.35);
    } else {
      // Mouvement réduit : quelques pas d'un coup, sans animation.
      layout.alpha = 0.35;
      for (let i = 0; i < 40; i += 1) this.tick(2);
    }
    this.requestDraw();
  }

  // ------------------------------------------------------------ Projection

  /** Place chaque nœud à l'écran : sx, sy, profondeur sz (grand = proche),
   *  perspective sp et rayon en pixels rpx. */
  projectAll() {
    const { width, height } = this;
    const zoom = clamp(this.zoomRel(), 0.65, 2);
    if (this.dim === 3) {
      const { cam } = this;
      const f = this.focal();
      const near = cam.R * NEAR;
      const sy = Math.sin(cam.yaw);
      const cy = Math.cos(cam.yaw);
      const sp = Math.sin(cam.pitch);
      const cp = Math.cos(cam.pitch);
      this.rot = { sy, cy, sp, cp };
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
        node.rpx = node.radius * zoom * node.sp;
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
        node.rpx = node.radius * zoom;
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

    // Ce qu'on dessine, du plus loin au plus proche (en 2D : les liens, puis
    // les nœuds). En 3D un lien se place à la profondeur de son bout le plus
    // lointain, pour passer sous les deux nœuds qu'il relie.
    const items = [];
    for (const edge of this.edges) {
      if (edge[0].hidden || edge[1].hidden) continue;
      items.push({ z: three ? Math.min(edge[0].sz, edge[1].sz) - 1e-6 : -1, edge });
    }
    for (const node of this.nodes) if (!node.hidden) items.push({ z: three ? node.sz : 0, node });
    if (three) items.sort((a, b) => a.z - b.z);

    if (three) this.drawRing();
    ctx.lineWidth = 1;
    for (const item of items) {
      if (item.edge) this.drawEdge(item.edge, hover, three);
      else this.drawNode(item.node, hover, near, three);
    }
    ctx.globalAlpha = 1;

    // Étiquettes, puis la bulle de la note survolée.
    ctx.font = `${LABEL_FONT}px ${colors.font}`;
    ctx.textBaseline = "middle";
    ctx.lineJoin = "round";
    ctx.lineWidth = 3;
    const tooltip = hover ? this.tooltipBox(hover) : null;
    for (const label of this.placeLabels(hover, near, tooltip)) {
      const node = label.node;
      ctx.globalAlpha = this.nodeAlpha(node, hover, near, three);
      ctx.textAlign = label.align;
      ctx.strokeStyle = colors.surface;
      ctx.strokeText(label.text, label.tx, label.ty);
      ctx.fillStyle = hover && near.has(node) ? colors.text : colors.muted;
      ctx.fillText(label.text, label.tx, label.ty);
    }
    ctx.globalAlpha = 1;
    ctx.textAlign = "left";
    if (tooltip) this.drawTooltip(tooltip);
  }

  nodeAlpha(node, hover, near, three) {
    let alpha = three ? DEPTH_FAR + (1 - DEPTH_FAR) * this.depth(node) : 1;
    if (hover && !near.has(node)) alpha *= 0.3;
    return alpha;
  }

  /** En 3D, un cercle posé à plat au milieu de la scène (le plan horizontal) : un
   *  repère qui donne l'inclinaison et la rotation, plus pâle au fond. */
  drawRing() {
    const { ctx, colors, cam } = this;
    let radius = 1;
    for (const p of this.pos[3]) radius = Math.max(radius, Math.hypot(p.x, p.z));
    radius *= 0.72;
    const f = this.focal();
    const near = cam.R * NEAR;
    const sy = Math.sin(cam.yaw);
    const cy = Math.cos(cam.yaw);
    const sp = Math.sin(cam.pitch);
    const cp = Math.cos(cam.pitch);
    const steps = 72;
    let prev = null;
    ctx.strokeStyle = colors.muted;
    ctx.lineWidth = 1;
    for (let k = 0; k <= steps; k += 1) {
      const angle = (k / steps) * Math.PI * 2;
      const x = Math.cos(angle) * radius;
      const z = Math.sin(angle) * radius;
      const x1 = x * cy + z * sy;
      const z1 = -x * sy + z * cy;
      const y2 = z1 * sp;
      const z2 = z1 * cp;
      const d = cam.dist - z2;
      if (d < near) {
        prev = null;
        continue;
      }
      const point = [this.width / 2 + cam.x + (x1 * f) / d, this.height / 2 + cam.y + (y2 * f) / d, z2];
      if (prev) {
        ctx.globalAlpha = 0.05 + 0.2 * clamp((point[2] / cam.R + 1) / 2, 0, 1);
        ctx.beginPath();
        ctx.moveTo(prev[0], prev[1]);
        ctx.lineTo(point[0], point[1]);
        ctx.stroke();
      }
      prev = point;
    }
    ctx.globalAlpha = 1;
  }

  drawEdge([a, b], hover, three) {
    const { ctx, colors } = this;
    const lit = hover && (a === hover || b === hover);
    ctx.strokeStyle = lit ? colors.accent : colors.muted;
    let alpha = lit ? 0.95 : 0.34;
    ctx.lineWidth = 1;
    if (three) {
      // Plus pâle et plus fin au fond, plus net devant.
      const near = (this.depth(a) + this.depth(b)) / 2;
      alpha *= 0.3 + 0.7 * near;
      ctx.lineWidth = 0.6 + 0.8 * near;
    }
    if (hover && !lit) alpha *= 0.35;
    ctx.globalAlpha = alpha;
    ctx.beginPath();
    if (three) this.traceArc(a.p3, b.p3);
    else {
      ctx.moveTo(a.sx, a.sy);
      ctx.lineTo(b.sx, b.sy);
    }
    ctx.stroke();
  }

  /** Trace en 3D l'arc de grand cercle qui relie deux points de la sphère, sur le
   *  chemin courant : chaque point est projeté comme les nœuds (même rotation,
   *  même perspective), et le tracé s'interrompt là où un point passe sous le
   *  plan proche. */
  traceArc(pa, pb) {
    const { ctx, cam } = this;
    const { sy, cy, sp, cp } = this.rot;
    const f = this.focal();
    const near = cam.R * NEAR;
    const R = this.sphereR;
    const la = Math.hypot(pa.x, pa.y, pa.z) || 1;
    const lb = Math.hypot(pb.x, pb.y, pb.z) || 1;
    const u = [pa.x / la, pa.y / la, pa.z / la];
    const v = [pb.x / lb, pb.y / lb, pb.z / lb];
    const dot = clamp(u[0] * v[0] + u[1] * v[1] + u[2] * v[2], -1, 1);
    const angle = Math.acos(dot);
    // w : la direction, perpendiculaire à u, dans laquelle l'arc s'éloigne de u.
    // Deux points confondus : rien à courber ; antipodaux : tout grand cercle
    // convient, on en prend un.
    let w = [v[0] - dot * u[0], v[1] - dot * u[1], v[2] - dot * u[2]];
    let wl = Math.hypot(w[0], w[1], w[2]);
    if (wl < 1e-6 && dot < 0) {
      w = Math.abs(u[0]) < 0.9 ? [0, u[2], -u[1]] : [-u[2], 0, u[0]];
      wl = Math.hypot(w[0], w[1], w[2]);
    }
    const steps = wl < 1e-6 ? 1 : clamp(Math.ceil(angle / ARC_STEP), 1, ARC_MAX);
    let pen = false;
    for (let k = 0; k <= steps; k += 1) {
      let x = pa.x;
      let y = pa.y;
      let z = pa.z;
      if (wl >= 1e-6) {
        const c = Math.cos((k / steps) * angle) * R;
        const s = (Math.sin((k / steps) * angle) * R) / wl;
        x = u[0] * c + w[0] * s;
        y = u[1] * c + w[1] * s;
        z = u[2] * c + w[2] * s;
      } else if (k === steps) {
        x = pb.x;
        y = pb.y;
        z = pb.z;
      }
      const x1 = x * cy + z * sy;
      const z1 = -x * sy + z * cy;
      const d = cam.dist - (-y * sp + z1 * cp);
      if (d < near) {
        pen = false;
        continue;
      }
      const sx = this.width / 2 + cam.x + (x1 * f) / d;
      const sY = this.height / 2 + cam.y + ((y * cp + z1 * sp) * f) / d;
      if (pen) ctx.lineTo(sx, sY);
      else ctx.moveTo(sx, sY);
      pen = true;
    }
  }

  drawNode(node, hover, near, three) {
    const { ctx, colors } = this;
    const { sx, sy } = node;
    if (node.hidden) return;
    if (sx < -30 || sy < -30 || sx > this.width + 30 || sy > this.height + 30) return;
    const r = node.rpx;
    ctx.globalAlpha = this.nodeAlpha(node, hover, near, three);
    ctx.beginPath();
    ctx.arc(sx, sy, r, 0, Math.PI * 2);
    if (node.type === MISSING) {
      // Citée mais pas écrite : un rond creux en pointillé, gris.
      ctx.setLineDash([3, 3]);
      ctx.lineWidth = 1.5;
      ctx.strokeStyle = node === hover ? colors.text : colors[MISSING];
      ctx.stroke();
      ctx.setLineDash([]);
    } else {
      // Note ordinaire : rond blanc cerclé de la couleur de l'espace ;
      // épinglée : pleine de cette couleur.
      ctx.fillStyle = node.pinned ? colors.accent : colors.white;
      ctx.fill();
      ctx.lineWidth = node === hover ? 3 : 2;
      ctx.strokeStyle = node === hover ? colors.text : colors.accent;
      ctx.stroke();
    }
    ctx.lineWidth = 1;
  }

  // ------------------------------------------------------------ Étiquettes

  labelWidth(node) {
    const font = this.ctx.font;
    if (node.labelFont !== font) {
      node.labelText =
        node.title.length > LABEL_MAX ? `${node.title.slice(0, LABEL_MAX - 1)}…` : node.title;
      node.labelWidth = this.ctx.measureText(node.labelText).width;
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
    ctx.font = `${LABEL_FONT}px ${this.colors.font}`;
    const W = this.width;
    const H = this.height;
    const h = LABEL_FONT + 3;
    const three = this.dim === 3;
    const visible = this.nodes.filter(
      (n) => !n.hidden && n.sx >= 0 && n.sx <= W && n.sy >= 0 && n.sy <= H && (!hover || near.has(n)),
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
        if (this.drag.kind === "node") node.fixed = true;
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
          [drag.node.p2.x, drag.node.p2.y] = this.toWorld2(px, py);
          this.wake();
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
        drag.node.fixed = false;
        if (!drag.moved) this.open(drag.node);
        else this.wake();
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

    this.on(canvas, "keydown", (event) => {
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
