// Les fonctions pures de frontend/js/verre.js (le verre du téléphone) : sans navigateur.
//   node tests/js/verre.mjs
import assert from "node:assert/strict";

// Le module pose des écouteurs sur `document` à l'import : un faux suffit ici.
globalThis.document = { addEventListener() {}, getElementById: () => null, documentElement: { dataset: {} } };
const { ressort, genreNav, MORPH_MS } = await import("../../frontend/js/verre.js");

// Ressort : 19 images, part de la place et de la largeur de l'onglet quitté, arrive pile sur l'autre, sans étirement final.
for (const [dx, avant, apres] of [[-68, 68, 68], [204, 60, 80], [-200, 90, 50]]) {
  const { images, duree } = ressort(dx, avant, apres);
  assert.equal(images.length, 19);
  assert.ok(duree > 300 && duree < 600);
  const lu = (i) => /translateX\((-?[\d.]+)px\) scale\((-?[\d.]+),/.exec(images[i].transform).slice(1).map(Number);
  assert.ok(Math.abs(lu(0)[0] - dx) < 1, `départ ${dx} : ${lu(0)}`);
  assert.ok(Math.abs(lu(0)[1] * apres - avant) < 1, `largeur de départ ${avant} : ${lu(0)}`);
  assert.equal(images[18].transform, "translateX(0.00px) scale(1.000, 1.000)");
  assert.ok(images.some((im) => !/, 1\.000\)/.test(im.transform)), "la pastille s'étire en route");
}
assert.equal(MORPH_MS, 360);

// Genre de navigation : onglet sans animation, autre page = empilée, « < » ou page parente = retour, même page ou espace = rien.
const el = (sel) => ({ closest: (s) => (s.split(",").some((x) => sel.includes(x.trim())) ? {} : null) });
const lien = el(["a[href]"]);
assert.equal(genreNav(null, "/notes", "/tasks"), "");
assert.equal(genreNav(el([]), "/notes", "/tasks"), "");
assert.equal(genreNav(el([".tabbar", "a[href]"]), "/notes", "/tasks"), "tab");
assert.equal(genreNav(el([".minibar", "a[href]"]), "/notes", "/tasks"), "tab");
assert.equal(genreNav(lien, "/e/perso/notes", "/notes/12?depuis=%2Fnotes"), "empile");
assert.equal(genreNav(el(["form"]), "/e/perso/notes", "/notes/12"), "empile", "une note neuve");
assert.equal(genreNav(el(["a[data-retour]", "a[href]"]), "/files/3", "/notes"), "retour");
assert.equal(genreNav(el(["a[data-retour]", "a[href]"]), "/settings/apparence", "/settings"), "retour");
assert.equal(genreNav(el(["form"]), "/notes/12", "/e/perso/notes"), "retour", "une note supprimée ramène à la liste");
assert.equal(genreNav(lien, "/e/perso/notes", "/notes?seul=1"), "", "un filtre ne glisse pas");
assert.equal(genreNav(el(["form"]), "/tasks", "/e/ecole/tasks"), "", "un formulaire de la même page ne glisse pas");
assert.equal(genreNav(el(["a.ios-row", "a[href]"]), "/notes", "/notes?dossiers=1"), "empile", "un dossier");
assert.equal(genreNav(el(["form[action='/space']", "form"]), "/notes", "/tasks"), "");
console.log("verre.mjs : ok");
