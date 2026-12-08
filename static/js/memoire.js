// Graphe de la mémoire de Claude (src/memoire, page /memoire/graphe).
//
// Module ES écrit à la main, sans dépendance. Il dessine les notes et leurs
// liens sur un <canvas> : disposition par forces (les nœuds se repoussent, les
// liens les rapprochent), déplacement et zoom à la souris, au doigt et au
// clavier ; un clic sur une note l'ouvre. Chargé par app.js (`memoireGraph`)
// à la première page de graphe, puis rebranché à chaque navigation :
//
//   mount(el)   branche le graphe sur `el` (le bloc [data-memoire-graph]), ou
//               arrête le précédent si `el` est absent.
//
// Attributs de `el` : data-json (les données, même origine), data-note (début
// de l'adresse d'une note). Conforme à la CSP : aucun style en ligne ; les
// couleurs sont lues sur des éléments-témoins (classes .mem-ink-* du CSS),
// donc suivent le thème clair ou sombre.

const TYPES = ["user", "feedback", "project", "reference", "decision", "journal", "index"];
const MISSING = "missing";

// Réglages de la simulation.
const REPULSION = 2400; // force entre deux nœuds, en 1/d²
const REPULSION_RANGE = 360; // au-delà, ils s'ignorent
const SPRING = 0.045; // raideur d'un lien
const REST = 54; // longueur d'un lien au repos
const GRAVITY = 0.012; // rappel vers le centre
const DAMPING = 0.82;
const COOLING = 0.985; // l'agitation baisse à chaque image
const SETTLED = 0.02; // en dessous, la disposition est posée
const MAX_NODES = 1500; // au-delà, on ne dessine que les plus liés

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

class Graph {
  constructor(el) {
    this.el = el;
    this.canvas = el.querySelector("canvas");
    this.status = el.querySelector(".mem-graph-status");
    this.ctx = this.canvas.getContext("2d");
    this.nodes = [];
    this.edges = [];
    this.bySlug = new Map();
    this.alpha = 1;
    this.view = { scale: 1, x: 0, y: 0 }; // x, y : décalage en pixels écran
    this.width = 0;
    this.height = 0;
    this.dpr = 1;
    this.hover = null;
    this.drag = null; // { kind: "node" | "pan" | "pinch", ... }
    this.pointers = new Map();
    this.colors = null;
    this.frame = 0;
    this.raf = 0;
    this.stopped = false;
    this.userMoved = false; // l'utilisateur a déplacé ou zoomé : plus de cadrage automatique
    this.step = null; // l'image suivante de la boucle d'animation
    this.listeners = [];
    this.probes = [];
  }

  say(text) {
    if (this.status) this.status.textContent = text;
  }

  async start() {
    this.makeProbes();
    this.observe();
    this.bind();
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
    const count = this.nodes.filter((n) => n.type !== MISSING).length;
    this.say(
      count === 0
        ? "La mémoire ne contient encore aucune note."
        : `${count} notes, ${this.edges.length} liens. Glisse pour déplacer, molette pour zoomer, clique une note pour l'ouvrir.`,
    );
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      // Pas d'animation : la disposition est calculée d'un coup.
      for (let i = 0; i < 400 && this.alpha > SETTLED; i += 1) this.tick();
      this.fit();
      this.draw();
    } else {
      this.loop();
    }
  }

  stop() {
    this.stopped = true;
    cancelAnimationFrame(this.raf);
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
    nodes.forEach((node, i) => this.addNode(node.slug, node.title, node.type, i, n));
    // Un lien vers une note absente : un nœud creux, qui n'ouvre rien.
    for (const [from, to] of links) {
      for (const slug of [from, to]) {
        if (!this.bySlug.has(slug) && this.nodes.length < MAX_NODES + 200) {
          this.addNode(slug, slug, MISSING, this.nodes.length, n + 1);
        }
      }
    }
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
      node.radius = 4 + Math.sqrt(node.degree) * 1.8;
    });
  }

  addNode(slug, title, type, i, total) {
    // Départ en spirale : stable d'un chargement à l'autre.
    const angle = i * 2.399963;
    const r = 18 * Math.sqrt(i + 1) + total * 0.2;
    const node = {
      index: this.nodes.length,
      slug,
      title: title || slug,
      type: TYPES.includes(type) ? type : type === MISSING ? MISSING : "index",
      x: Math.cos(angle) * r,
      y: Math.sin(angle) * r,
      vx: 0,
      vy: 0,
      degree: 0,
      radius: 5,
      fixed: false,
    };
    this.nodes.push(node);
    this.bySlug.set(slug, node);
  }

  // ------------------------------------------------------------ Couleurs

  makeProbes() {
    // Un élément-témoin par couleur : le navigateur résout `light-dark()` et
    // les variables du thème, la lecture donne un rgb() que le canvas comprend.
    this.probeFor = {};
    for (const name of [...TYPES, MISSING, "text", "muted", "line", "surface", "accent"]) {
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
      this.requestDraw();
    };
    this.resizer = new ResizeObserver(resize);
    this.resizer.observe(this.canvas);
    resize();
  }

  // ------------------------------------------------------------ Simulation

  tick() {
    const nodes = this.nodes;
    const n = nodes.length;
    const alpha = this.alpha;
    for (let i = 0; i < n; i += 1) {
      const a = nodes[i];
      for (let j = i + 1; j < n; j += 1) {
        const b = nodes[j];
        let dx = a.x - b.x;
        let dy = a.y - b.y;
        let d2 = dx * dx + dy * dy;
        if (d2 > REPULSION_RANGE * REPULSION_RANGE) continue;
        if (d2 < 1) {
          // Deux nœuds au même endroit : on les écarte un peu au hasard.
          dx = Math.random() - 0.5;
          dy = Math.random() - 0.5;
          d2 = dx * dx + dy * dy + 0.01;
        }
        const d = Math.sqrt(d2);
        const force = (REPULSION * alpha) / (d2 + 30);
        const fx = (dx / d) * force;
        const fy = (dy / d) * force;
        a.vx += fx;
        a.vy += fy;
        b.vx -= fx;
        b.vy -= fy;
      }
    }
    for (const [a, b] of this.edges) {
      const dx = b.x - a.x;
      const dy = b.y - a.y;
      const d = Math.sqrt(dx * dx + dy * dy) || 1;
      const rest = REST + Math.sqrt(a.degree + b.degree) * 4;
      const force = (d - rest) * SPRING * Math.max(alpha, 0.15);
      const fx = (dx / d) * force;
      const fy = (dy / d) * force;
      a.vx += fx;
      a.vy += fy;
      b.vx -= fx;
      b.vy -= fy;
    }
    for (const node of nodes) {
      node.vx -= node.x * GRAVITY * Math.max(alpha, 0.15);
      node.vy -= node.y * GRAVITY * Math.max(alpha, 0.15);
      if (node.fixed) {
        node.vx = 0;
        node.vy = 0;
        continue;
      }
      node.vx *= DAMPING;
      node.vy *= DAMPING;
      node.x += node.vx;
      node.y += node.vy;
    }
    this.alpha *= COOLING;
  }

  /** Cadre toute la disposition dans le canvas. */
  fit() {
    if (!this.nodes.length) return;
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    for (const node of this.nodes) {
      minX = Math.min(minX, node.x);
      maxX = Math.max(maxX, node.x);
      minY = Math.min(minY, node.y);
      maxY = Math.max(maxY, node.y);
    }
    const w = maxX - minX + 80;
    const h = maxY - minY + 80;
    const scale = Math.min(this.width / w, this.height / h, 2);
    this.view.scale = Math.max(0.15, scale);
    this.view.x = -((minX + maxX) / 2) * this.view.scale;
    this.view.y = -((minY + maxY) / 2) * this.view.scale;
  }

  // ------------------------------------------------------------ Boucle

  loop() {
    this.step = () => {
      this.raf = 0;
      // Le graphe n'est plus dans la page (navigation) : on arrête tout, la
      // boucle comprise.
      if (this.stopped || !this.el.isConnected) {
        this.stop();
        if (current && current.el === this.el) current = null;
        return;
      }
      this.frame += 1;
      const simulating = this.alpha > SETTLED;
      if (simulating) {
        // Deux pas par image : la disposition se pose plus vite.
        this.tick();
        this.tick();
        // Pendant que ça bouge, on garde le tout dans le cadre.
        if (!this.userMoved && this.frame % 4 === 0) this.fit();
      }
      if (this.frame % 90 === 1) this.colors = null; // le thème a pu changer
      this.draw();
      // La disposition posée et rien en cours : la boucle s'arrête, jusqu'à
      // la prochaine interaction (`requestDraw`).
      if (simulating || this.drag) this.raf = requestAnimationFrame(this.step);
    };
    this.raf = requestAnimationFrame(this.step);
  }

  /** Redessine à la prochaine image. */
  requestDraw() {
    if (this.stopped || this.raf || !this.nodes.length) return;
    if (this.step) this.raf = requestAnimationFrame(this.step);
    else this.draw(); // mouvement réduit : pas de boucle, on dessine tout de suite
  }

  /** Relance la simulation (un nœud déplacé). */
  wake() {
    if (this.step) {
      this.alpha = Math.max(this.alpha, 0.35);
    } else {
      // Mouvement réduit : quelques pas d'un coup, sans animation.
      this.alpha = 0.35;
      for (let i = 0; i < 40; i += 1) this.tick();
    }
    this.requestDraw();
  }

  // ------------------------------------------------------------ Dessin

  toScreen(x, y) {
    return [
      x * this.view.scale + this.width / 2 + this.view.x,
      y * this.view.scale + this.height / 2 + this.view.y,
    ];
  }

  toWorld(px, py) {
    return [
      (px - this.width / 2 - this.view.x) / this.view.scale,
      (py - this.height / 2 - this.view.y) / this.view.scale,
    ];
  }

  draw() {
    if (!this.colors) this.readColors();
    const { ctx, colors } = this;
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
    // Liens.
    ctx.lineWidth = 1;
    for (const [a, b] of this.edges) {
      const lit = hover && (a === hover || b === hover);
      ctx.strokeStyle = lit ? colors.accent : colors.line;
      ctx.globalAlpha = hover && !lit ? 0.25 : lit ? 0.95 : 0.7;
      const [ax, ay] = this.toScreen(a.x, a.y);
      const [bx, by] = this.toScreen(b.x, b.y);
      ctx.beginPath();
      ctx.moveTo(ax, ay);
      ctx.lineTo(bx, by);
      ctx.stroke();
    }
    ctx.globalAlpha = 1;
    // Nœuds.
    for (const node of this.nodes) {
      const [x, y] = this.toScreen(node.x, node.y);
      if (x < -20 || y < -20 || x > this.width + 20 || y > this.height + 20) continue;
      const r = node.radius * Math.min(Math.max(this.view.scale, 0.6), 1.6);
      ctx.globalAlpha = hover && !near.has(node) ? 0.3 : 1;
      ctx.beginPath();
      ctx.arc(x, y, r, 0, Math.PI * 2);
      if (node.type === MISSING) {
        ctx.setLineDash([3, 3]);
        ctx.lineWidth = 1.5;
        ctx.strokeStyle = colors[MISSING];
        ctx.stroke();
        ctx.setLineDash([]);
      } else {
        ctx.fillStyle = colors[node.type] || colors.muted;
        ctx.fill();
        ctx.lineWidth = node === hover ? 3 : 1.5;
        ctx.strokeStyle = node === hover ? colors.text : colors.surface;
        ctx.stroke();
      }
    }
    ctx.globalAlpha = 1;
    // Étiquettes : la note survolée et ses voisines, les nœuds très liés, et
    // toutes quand on a zoomé.
    ctx.font = `12px ${colors.font}`;
    ctx.textBaseline = "middle";
    ctx.lineJoin = "round";
    ctx.lineWidth = 3;
    for (const node of this.nodes) {
      const show = hover ? near.has(node) : node.degree >= 4 || this.view.scale >= 1.3;
      if (!show) continue;
      const [x, y] = this.toScreen(node.x, node.y);
      if (x < 0 || y < 0 || x > this.width || y > this.height) continue;
      const text = node.title.length > 32 ? `${node.title.slice(0, 31)}…` : node.title;
      const r = node.radius * Math.min(Math.max(this.view.scale, 0.6), 1.6);
      ctx.strokeStyle = colors.surface;
      ctx.strokeText(text, x + r + 4, y);
      ctx.fillStyle = node === hover ? colors.text : colors.muted;
      ctx.fillText(text, x + r + 4, y);
    }
  }

  // ------------------------------------------------------------ Interaction

  on(target, type, handler, options) {
    target.addEventListener(type, handler, options);
    this.listeners.push([target, type, handler, options]);
  }

  /** Le nœud sous le point (px, py) de l'écran, s'il y en a un. */
  nodeAt(px, py) {
    for (let i = this.nodes.length - 1; i >= 0; i -= 1) {
      const node = this.nodes[i];
      const [x, y] = this.toScreen(node.x, node.y);
      const r = node.radius * Math.min(Math.max(this.view.scale, 0.6), 1.6) + 4;
      if ((x - px) ** 2 + (y - py) ** 2 <= r * r) return node;
    }
    return null;
  }

  point(event) {
    const rect = this.canvas.getBoundingClientRect();
    return [event.clientX - rect.left, event.clientY - rect.top];
  }

  zoomAt(px, py, factor) {
    const before = this.toWorld(px, py);
    this.view.scale = Math.min(6, Math.max(0.1, this.view.scale * factor));
    // Le point sous le curseur reste sous le curseur.
    this.view.x = px - this.width / 2 - before[0] * this.view.scale;
    this.view.y = py - this.height / 2 - before[1] * this.view.scale;
    this.userMoved = true;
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
      canvas.setPointerCapture?.(event.pointerId);
      const [px, py] = this.point(event);
      this.pointers.set(event.pointerId, [px, py]);
      if (this.pointers.size === 2) {
        const [a, b] = [...this.pointers.values()];
        this.drag = { kind: "pinch", distance: Math.hypot(a[0] - b[0], a[1] - b[1]) };
        return;
      }
      const node = this.nodeAt(px, py);
      this.drag = node
        ? { kind: "node", node, moved: false, px, py }
        : { kind: "pan", moved: false, px, py, x: this.view.x, y: this.view.y };
      if (node) node.fixed = true;
      this.requestDraw();
    });

    this.on(canvas, "pointermove", (event) => {
      const [px, py] = this.point(event);
      if (this.pointers.has(event.pointerId)) this.pointers.set(event.pointerId, [px, py]);
      const drag = this.drag;
      if (drag?.kind === "pinch" && this.pointers.size >= 2) {
        const [a, b] = [...this.pointers.values()];
        const distance = Math.hypot(a[0] - b[0], a[1] - b[1]);
        if (drag.distance > 0) {
          this.zoomAt((a[0] + b[0]) / 2, (a[1] + b[1]) / 2, distance / drag.distance);
        }
        drag.distance = distance;
        return;
      }
      if (drag?.kind === "node") {
        if (Math.hypot(px - drag.px, py - drag.py) > 4) drag.moved = true;
        if (drag.moved) {
          [drag.node.x, drag.node.y] = this.toWorld(px, py);
          this.wake();
        }
        return;
      }
      if (drag?.kind === "pan") {
        if (Math.hypot(px - drag.px, py - drag.py) > 4) drag.moved = true;
        if (drag.moved) {
          this.view.x = drag.x + (px - drag.px);
          this.view.y = drag.y + (py - drag.py);
          this.userMoved = true;
          this.requestDraw();
        }
        return;
      }
      // Pas de bouton : on survole.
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
      if (drag?.kind === "node") {
        drag.node.fixed = false;
        if (!drag.moved) this.open(drag.node);
        else this.wake();
      }
      this.requestDraw();
    };
    this.on(canvas, "pointerup", release);
    this.on(canvas, "pointercancel", release);
    this.on(canvas, "pointerleave", () => {
      if (this.hover && !this.drag) {
        this.hover = null;
        canvas.classList.remove("is-link");
        this.requestDraw();
      }
    });

    // La molette zoome : l'écouteur est sur ce canvas, remplacé à chaque
    // navigation, donc rattaché à chaque `mount` (voir CLAUDE.md, « Écouteurs
    // JS »). Il n'est pas passif, pour que la page ne défile pas en même temps.
    this.on(
      canvas,
      "wheel",
      (event) => {
        event.preventDefault();
        const [px, py] = this.point(event);
        this.zoomAt(px, py, Math.exp(-event.deltaY * (event.ctrlKey ? 0.01 : 0.0015)));
      },
      { passive: false },
    );

    this.on(canvas, "keydown", (event) => {
      const step = 40;
      const moves = { ArrowLeft: [step, 0], ArrowRight: [-step, 0], ArrowUp: [0, step], ArrowDown: [0, -step] };
      if (moves[event.key]) {
        this.view.x += moves[event.key][0];
        this.view.y += moves[event.key][1];
      } else if (event.key === "+" || event.key === "=") {
        this.zoomAt(this.width / 2, this.height / 2, 1.2);
      } else if (event.key === "-") {
        this.zoomAt(this.width / 2, this.height / 2, 1 / 1.2);
      } else if (event.key === "0") {
        this.userMoved = false;
        this.fit();
      } else {
        return;
      }
      event.preventDefault();
      this.userMoved = true;
      this.requestDraw();
    });
  }
}
