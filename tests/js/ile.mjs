// Les ressorts de l'île (frontend/js/ile.js). node tests/js/ile.mjs
import assert from "node:assert/strict";
import { avancer, couvert } from "../../frontend/js/ile.js";

for (const image of [1 / 60, 1 / 120, 1 / 30]) {
  const r = { x: 0, v: 0, but: 200, k: 210 };
  let t = 0;
  let max = 0;
  while (avancer(r, image) && t < 3) {
    t += image;
    max = Math.max(max, r.x);
  }
  assert.equal(r.x, 200, "il finit pile sur le but");
  assert.ok(t < 0.9, `posé en ${t} s`);
  assert.ok(max < 206, `rebond discret : ${max}`);
}

// Détourné en route, il garde sa vitesse : pas d'à-coup.
const r = { x: 0, v: 0, but: 200, k: 300 };
for (let i = 0; i < 6; i++) avancer(r, 1 / 60);
const [x, v] = [r.x, r.v];
r.but = 0;
avancer(r, 1 / 240);
assert.ok(r.x > x && r.v > 0 && r.v < v, "il ralentit avant de revenir");

assert.equal(couvert(10, 20, 0, 5), 0);
assert.equal(couvert(10, 20, 0, 15), 0.5);
assert.equal(couvert(10, 20, 0, 30), 1);
console.log("ile : ok");
