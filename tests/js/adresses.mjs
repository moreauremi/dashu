// Les adresses écrites telles quelles (frontend/editor/adresses.js) et leur Markdown, sans navigateur :
//   node tests/js/adresses.mjs        (après `npm ci --ignore-scripts`)
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { trouver } from "../../frontend/editor/adresses.js";
import { parseMarkdown, schema, toMarkdown } from "../../frontend/editor/format.js";

// Les mêmes cas que le rendu du serveur (src/notes/markdown.rs).
const cas = JSON.parse(readFileSync(new URL("./adresses.json", import.meta.url), "utf8"));
for (const [texte, attendu] of Object.entries(cas)) {
  assert.deepEqual(trouver(texte).map((u) => texte.slice(u.from, u.to)), attendu, texte);
}
assert.equal(trouver("www.exemple.fr")[0].href, "https://www.exemple.fr");
const debut = performance.now();
trouver("https://a.fr/" + ")".repeat(20000));
trouver("https://".repeat(20000));
assert.ok(performance.now() - debut < 1000, "un texte piégé ne fige pas la page");

// L'aller-retour : le Markdown reste simple, et relire puis réécrire ne change rien.
const lien = (href, texte = href) =>
  toMarkdown(schema.node("doc", null, [schema.node("paragraph", null, [schema.text("Voir "), schema.text(texte, [schema.marks.link.create({ href })]), schema.text(".")])]));
for (const [href, texte, attendu] of [
  ["https://exemple.fr/a_b?c=d&e=*", undefined, "Voir <https://exemple.fr/a_b?c=d&e=*>."],
  ["https://fr.wikipedia.org/wiki/École_(film)", undefined, "Voir <https://fr.wikipedia.org/wiki/École_(film)>."],
  ["https://www.exemple.fr", "www.exemple.fr", "Voir [www.exemple.fr](https://www.exemple.fr)."],
]) {
  const markdown = lien(href, texte);
  assert.equal(markdown, attendu);
  assert.equal(toMarkdown(parseMarkdown(markdown)), markdown, `aller-retour : ${markdown}`);
}
for (const markdown of ["Nue https://exemple.fr/a ici.", "`https://exemple.fr`", "[x](https://exemple.fr)", "<https://exemple.fr/a%20b>"]) {
  const une = toMarkdown(parseMarkdown(markdown));
  assert.equal(toMarkdown(parseMarkdown(une)), une, markdown);
}
assert.equal(toMarkdown(parseMarkdown("Nue https://exemple.fr/a ici.")), "Nue https://exemple.fr/a ici.", "ouvrir une note n'y change rien");
console.log("tests/js/adresses.mjs : ok");
