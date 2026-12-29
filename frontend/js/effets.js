// L'animation d'une annonce (templates/annonces/_fenetre.html) : quelques secondes de particules sur un canevas posé
// au-dessus de la fenêtre, qui ne prend aucun clic et disparaît à la fin.

const COULEURS = ["#f0894a", "#7aa2ff", "#4fd16b", "#c48bff", "#f28cb6", "#ffd166"];
const hasard = (a, b) => a + Math.random() * (b - a);
const couleur = () => COULEURS[Math.floor(Math.random() * COULEURS.length)];

/** Les particules de départ : position (px), vitesse (px/s), chute (px/s²), départ et durée (s). */
export function particules(genre, l, h) {
  if (genre === "confettis")
    return Array.from({ length: 140 }, (_, i) => {
      const gauche = i % 2 === 0;
      return {
        x: gauche ? 0 : l, y: h * 0.85, vx: (gauche ? 1 : -1) * hasard(0.15, 1) * Math.min(l, 1100), vy: -hasard(0.7, 1.5) * h,
        chute: h * 1.3, frein: 0.9, taille: hasard(6, 11), forme: "rect", tour: hasard(-9, 9), angle: hasard(0, 6), couleur: couleur(), depart: hasard(0, 0.35), duree: 3.6,
      };
    });
  if (genre === "feux")
    return Array.from({ length: 6 }, (_, tir) => {
      const [x, y, teinte] = [hasard(0.15, 0.85) * l, hasard(0.12, 0.5) * h, couleur()];
      return Array.from({ length: 42 }, (_, i) => {
        const [angle, v] = [(i / 42) * 2 * Math.PI, hasard(0.5, 1) * 260];
        return { x, y, vx: Math.cos(angle) * v, vy: Math.sin(angle) * v, chute: 90, frein: 1.4, taille: hasard(3, 5), forme: "rond", tour: 0, angle: 0, couleur: teinte, depart: tir * 0.45, duree: 1.5 };
      });
    }).flat();
  if (genre === "etoiles")
    return Array.from({ length: 60 }, () => ({
      x: hasard(0, l), y: -20, vx: hasard(-20, 20), vy: hasard(0.25, 0.5) * h, chute: 0, frein: 0, taille: hasard(6, 14), forme: "etoile", tour: hasard(-1.5, 1.5), angle: hasard(0, 6), couleur: "#ffd166", depart: hasard(0, 1.8), duree: 2.6,
    }));
  return [];
}

function dessiner(c, p, dt, age) {
  p.vx -= p.vx * p.frein * dt;
  p.vy += (p.chute - p.vy * p.frein) * dt;
  p.x += p.vx * dt;
  p.y += p.vy * dt;
  p.angle += p.tour * dt;
  c.save();
  c.globalAlpha = Math.min(1, (1 - age / p.duree) * 2.5);
  c.fillStyle = p.couleur;
  c.translate(p.x, p.y);
  c.rotate(p.angle);
  c.beginPath();
  if (p.forme === "rect") c.rect(-p.taille / 2, -p.taille / 4, p.taille, (p.taille / 2) * Math.abs(Math.cos(p.angle * 1.7)) + 1);
  else if (p.forme === "rond") c.arc(0, 0, p.taille / 2, 0, 7);
  else for (let i = 0; i < 8; i++) c.lineTo(Math.cos((i * Math.PI) / 4) * p.taille * (i % 2 ? 0.35 : 1), Math.sin((i * Math.PI) / 4) * p.taille * (i % 2 ? 0.35 : 1));
  c.fill();
  c.restore();
}

/** Joue l'animation une fois ; rien si le système ou le compte réduit les animations. */
export function jouer(genre) {
  if (matchMedia("(prefers-reduced-motion: reduce)").matches || document.getElementById("app")?.dataset.motion === "reduced") return;
  const [l, h] = [innerWidth, innerHeight];
  const liste = particules(genre, l, h);
  const toile = document.createElement("canvas");
  // Un popover : la seule façon de passer au-dessus d'une fenêtre modale.
  if (!liste.length || !toile.showPopover) return;
  toile.className = "annonce-effet";
  toile.popover = "manual";
  toile.setAttribute("aria-hidden", "true");
  const ratio = Math.min(devicePixelRatio, 2);
  [toile.width, toile.height] = [l * ratio, h * ratio];
  document.body.append(toile);
  toile.showPopover();
  const c = toile.getContext("2d");
  const fin = Math.max(...liste.map((p) => p.depart + p.duree));
  let debut;
  let avant;
  const image = (t) => {
    debut ??= avant = t;
    const [age, dt] = [(t - debut) / 1000, Math.min((t - avant) / 1000, 0.05)];
    avant = t;
    // htmx a pu changer la page : le canevas est parti avec elle.
    if (age > fin || !toile.isConnected) return toile.remove();
    c.setTransform(ratio, 0, 0, ratio, 0, 0);
    c.clearRect(0, 0, l, h);
    for (const p of liste) if (age >= p.depart && age < p.depart + p.duree) dessiner(c, p, dt, age - p.depart);
    requestAnimationFrame(image);
  };
  requestAnimationFrame(image);
}
