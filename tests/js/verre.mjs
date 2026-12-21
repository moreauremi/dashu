// Les fonctions pures de frontend/js/verre.js (le verre du téléphone) : sans navigateur.
//   node tests/js/verre.mjs
import assert from "node:assert/strict";

// Le module pose des écouteurs sur `document` à l'import : un faux suffit ici.
globalThis.document = { addEventListener() {}, getElementById: () => null, documentElement: { dataset: {} } };
const { ressort, genreNav, MORPH_MS } = await import("../../frontend/js/verre.js");

// Ressort : 19 images, part de l'onglet de départ, arrive pile sur l'onglet d'arrivée, sans étirement final.
for (const [a, b] of [[0, 1], [3, 0], [1, 4]]) {
  const { images, duree } = ressort(a, b);
  assert.equal(images.length, 19);
  assert.ok(duree > 300 && duree < 600);
  const x = (i) => Number(/translateX\((-?[\d.]+)%/.exec(images[i].transform)[1]) / 100;
  assert.ok(Math.abs(x(0) - a) < 0.02, `départ ${a} : ${x(0)}`);
  assert.ok(Math.abs(x(18) - b) < 0.001, `arrivée ${b} : ${x(18)}`);
  assert.match(images[18].transform, /scale\(1\.000, 1\.000\)/);
  assert.ok(images.some((im) => !/scale\(1\.000/.test(im.transform)), "la pastille s'étire en route");
}
assert.equal(MORPH_MS, 360);

// Genre de navigation : onglet sans animation, lien ou formulaire = page empilée, changement d'espace = rien.
const el = (sel) => ({ closest: (s) => (s.split(",").some((x) => sel.includes(x.trim())) ? {} : null) });
assert.equal(genreNav(null), "");
assert.equal(genreNav(el([".tabbar"])), "tab");
assert.equal(genreNav(el([".minibar", "a[href]"])), "tab");
assert.equal(genreNav(el(["a[href]"])), "empile");
assert.equal(genreNav(el(["form"])), "empile");
assert.equal(genreNav(el(["form[action='/space']", "form"])), "");
assert.equal(genreNav(el([])), "");
console.log("verre.mjs : ok");
