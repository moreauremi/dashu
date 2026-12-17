// La vue 3D du graphe de la mémoire remplit toute la sphère (bug du 17 déc. 2026 : les notes s'entassaient en
// croissant sur un côté, les ressorts entre constellations liées les tirant toutes vers le même pôle).
//   node tests/js/sphere.mjs
// Graphes de 130 notes en 8 groupes : chaque octant reçoit au moins 5 % des notes, le centre de masse reste près
// du centre de la sphère.
import assert from "node:assert/strict";
import { constellationLayout, hashSlug } from "../../frontend/js/memoire.js";

const face = [-0.525, -0.371, 0.766]; // la caméra de départ de la page

function groups(seed, n, k) {
  let s = seed * 7919;
  const rnd = () => (s = (s * 1664525 + 1013904223) >>> 0) / 4294967296;
  const edges = [];
  const seen = new Set();
  const add = (a, b) => {
    const key = a < b ? `${a}-${b}` : `${b}-${a}`;
    if (a === b || seen.has(key)) return;
    seen.add(key);
    edges[edges.length] = [a, b];
  };
  // Chaque note est liée au centre de son groupe, puis surtout à son groupe, parfois à un autre.
  for (let i = k; i < n; i += 1) {
    add(i, i % k);
    for (let t = 0; t < 2; t += 1) {
      const j = Math.floor(rnd() * i);
      if (j % k === i % k || rnd() < 0.3) add(i, j);
    }
  }
  const degree = new Array(n).fill(0);
  for (const [a, b] of edges) {
    degree[a] += 1;
    degree[b] += 1;
  }
  return { degree, edges, seed: degree.map((_, i) => hashSlug(`s${seed}-${i}`)) };
}

for (let seed = 1; seed <= 5; seed += 1) {
  const n = 130;
  const L = constellationLayout(groups(seed, n, 8), { face });
  const oct = new Array(8).fill(0);
  const c = [0, 0, 0];
  for (const p of L.p3) {
    oct[(p.x > 0) + 2 * (p.y > 0) + 4 * (p.z > 0)] += 1;
    c[0] += p.x;
    c[1] += p.y;
    c[2] += p.z;
  }
  const centre = Math.hypot(...c) / n / L.R;
  assert.ok(Math.min(...oct) >= 0.05 * n, `graine ${seed} : un octant presque vide (${oct.join(", ")})`);
  assert.ok(centre < 0.15, `graine ${seed} : centre de masse à ${centre.toFixed(2)} R du centre`);
  console.log(`graine ${seed} : ${L.anchors.length} constellations, octants ${oct.join(", ")}, centre ${centre.toFixed(2)} R`);
}
console.log("sphère remplie : ok");
