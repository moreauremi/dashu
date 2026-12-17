// Test de la disposition « constellations » du graphe de la mémoire
// (frontend/js/memoire.js, fonction isolée `constellationLayout`). Sans navigateur :
//   node tests/js/layout.mjs
// Vérifie : déterminisme, aucune note superposée, notes sur la sphère, plus grosse constellation face à la
// caméra, décalage aléatoire stable et sans plus de 10 % de croisements en plus, cas limites.
import assert from "node:assert/strict";
import { constellationLayout, countCrossings, hashSlug, placeNode } from "../../frontend/js/memoire.js";

// Graphe fictif déterministe : des notes très liées (index), des feuilles reliées à un index et au hasard.
function graph(n) {
  let s = 7;
  const rnd = () => (s = (s * 1664525 + 1013904223) >>> 0) / 4294967296;
  const hubs = Math.max(3, Math.round(n / 40));
  const edges = [];
  const seen = new Set();
  const add = (a, b) => {
    const k = a < b ? `${a}-${b}` : `${b}-${a}`;
    if (a === b || seen.has(k)) return;
    seen.add(k);
    edges.push([a, b]);
  };
  for (let i = hubs; i < n; i += 1) {
    add(i, Math.floor(rnd() ** 2 * hubs));
    for (let k = 0; k < 1 + Math.floor(rnd() * 2.2); k += 1) add(i, Math.floor(rnd() * i));
  }
  const degree = new Array(n).fill(0);
  for (const [a, b] of edges) {
    degree[a] += 1;
    degree[b] += 1;
  }
  return {
    degree,
    pinned: degree.map((_, i) => i % 29 === 3),
    missing: degree.map((_, i) => i % 41 === 40),
    edges,
    seed: degree.map((_, i) => hashSlug(`note-${i}`)),
  };
}

const face = [-0.525, -0.371, 0.766];
const gap = (pts) => {
  let m = Infinity;
  for (let i = 0; i < pts.length; i += 1) {
    for (let j = i + 1; j < pts.length; j += 1) m = Math.min(m, Math.hypot(pts[i].x - pts[j].x, pts[i].y - pts[j].y, (pts[i].z || 0) - (pts[j].z || 0)));
  }
  return m;
};
// Projection orthographique le long de la direction de la caméra de départ : les croisements vus à l'écran.
const flatten = (pts) => {
  const f = Math.hypot(...face);
  const w = face.map((v) => v / f);
  const u = [-w[2], 0, w[0]];
  const lu = Math.hypot(...u);
  const e1 = u.map((v) => v / lu);
  const e2 = [w[1] * e1[2] - w[2] * e1[1], w[2] * e1[0] - w[0] * e1[2], w[0] * e1[1] - w[1] * e1[0]];
  return pts.map((p) => ({ x: p.x * e1[0] + p.y * e1[1] + p.z * e1[2], y: p.x * e2[0] + p.y * e2[1] + p.z * e2[2] }));
};

for (const n of [40, 300]) {
  const input = graph(n);
  const t0 = performance.now();
  const L = constellationLayout(input, { face });
  const ms = performance.now() - t0;
  const again = constellationLayout(input, { face });
  assert.equal(JSON.stringify([L.p2, L.p3, L.R]), JSON.stringify([again.p2, again.p3, again.R]), `${n} : déterminisme`);
  // Écart minimal entre deux notes : 0,5 S (la couronne en laisse 0,85 S, le décalage en retire au plus 0,35 S).
  assert.ok(gap(L.p2) >= 0.5 * L.S, `${n} : notes superposées en 2D (${gap(L.p2).toFixed(1)})`);
  assert.ok(gap(L.p3) >= 0.5 * L.S, `${n} : notes superposées en 3D (${gap(L.p3).toFixed(1)})`);
  // Toutes les notes sont sur la sphère (le décalage ne change que le rayon sur la couronne).
  for (const p of L.p3) assert.ok(Math.abs(Math.hypot(p.x, p.y, p.z) - L.R) < 1e-6 * L.R + 1e-6, `${n} : hors de la sphère`);
  const big = L.a3[L.rank.indexOf(0)];
  assert.ok((big[0] * face[0] + big[1] * face[1] + big[2] * face[2]) / L.R / Math.hypot(...face) > 0.999, `${n} : la plus grosse constellation ne fait pas face`);
  // Le décalage aléatoire : stable, déplace les notes, ajoute au plus 10 % de croisements.
  const flat = constellationLayout(input, { face, wobble: 0 });
  assert.ok(L.p2.some((p, i) => Math.hypot(p.x - flat.p2[i].x, p.y - flat.p2[i].y) > 0.05 * L.S), `${n} : le décalage ne bouge rien`);
  const c2 = countCrossings(L.p2, input.edges);
  const f2 = countCrossings(flat.p2, input.edges);
  const c3 = countCrossings(flatten(L.p3), input.edges);
  const f3 = countCrossings(flatten(flat.p3), input.edges);
  assert.ok(c2 <= 1.1 * f2, `${n} : 2D ${c2} > 1,1 x ${f2}`);
  assert.ok(c3 <= 1.1 * f3, `${n} : 3D ${c3} > 1,1 x ${f3}`);
  // Garde-fou grossier (la cible est 100 ms sur une machine au repos ; la CI varie).
  assert.ok(ms < 1000, `${n} : disposition trop lente (${ms.toFixed(0)} ms)`);
  // L'ouverture : à k = 0 toute note est sur son ancre, à k = 1 en place.
  const out = { x: 0, y: 0 };
  placeNode(L, 5, 0, 2, out);
  const a = L.a2[L.group[5]];
  assert.ok(Math.hypot(out.x - a[0], out.y - a[1]) < 1e-9, `${n} : l'ouverture ne part pas de l'ancre`);
  placeNode(L, 5, 1, 2, out);
  assert.ok(Math.hypot(out.x - L.p2[5].x, out.y - L.p2[5].y) < 1e-9, `${n} : l'ouverture n'arrive pas en place`);
  console.log(`${n} notes : ${L.anchors.length} ancres, croisements 2D ${c2} (sans décalage ${f2}), 3D ${c3} (${f3}), ${ms.toFixed(0)} ms`);
}

// Un autre slug change le décalage (la graine compte), le même le garde.
{
  const input = graph(40);
  const a = constellationLayout(input, { face });
  const b = constellationLayout({ ...input, seed: input.seed.map((v) => v + 1) }, { face });
  assert.notEqual(JSON.stringify(a.p2), JSON.stringify(b.p2), "la graine ne change rien");
}

// Cas limites : vide, une note, deux notes liées, îlots sans épinglée, notes isolées.
for (const c of [
  { degree: [], edges: [] },
  { degree: [0], edges: [] },
  { degree: [1, 1], edges: [[0, 1]] },
  { degree: [1, 1, 1, 1, 0, 0], edges: [[0, 1], [2, 3]] },
  { degree: [3, 1, 1, 1], pinned: [0, 0, 0, 0], missing: [0, 1, 0, 0], edges: [[0, 1], [0, 2], [0, 3]] },
]) {
  const L = constellationLayout(c);
  assert.equal(L.p2.length, c.degree.length);
  for (const p of [...L.p2, ...L.p3]) for (const v of Object.values(p)) assert.ok(Number.isFinite(v), "coordonnée finie");
}
console.log("ok");

// Ordre au clavier : épinglées, puis centres, puis le reste ; plus liées d'abord, puis slug.
{
  const { navOrder, stepIndex } = await import("../../frontend/js/memoire.js");
  const nodes = [
    { slug: "d", degree: 1 },
    { slug: "c", degree: 5, anchor: true },
    { slug: "b", degree: 2, pinned: true },
    { slug: "a", degree: 1 },
    { slug: "e", degree: 9, pinned: true },
  ];
  assert.deepEqual(navOrder(nodes), [4, 2, 1, 3, 0]);
  assert.deepEqual(navOrder(nodes), navOrder([...nodes]));
  assert.deepEqual(navOrder([]), []);
  // Tab : 0 puis suivants, hors bornes -1 ; Maj + Tab sans note choisie : la dernière ; Maj + Tab sur la première : sortie.
  assert.equal(stepIndex(-1, 1, 5), 0);
  assert.equal(stepIndex(2, 1, 5), 3);
  assert.equal(stepIndex(4, 1, 5), -1);
  assert.equal(stepIndex(-1, -1, 5), 4);
  assert.equal(stepIndex(3, -1, 5), 2);
  assert.equal(stepIndex(0, -1, 5), -1);
  assert.equal(stepIndex(-1, -1, 0), -1);
  console.log("ordre clavier : ok");
}
