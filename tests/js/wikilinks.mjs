// Test des `[[liens]]` dans l'éditeur de notes (frontend/editor/format.js), sans navigateur :
//   node tests/js/wikilinks.mjs        (après `npm ci --ignore-scripts`)
// L'éditeur écrit le Markdown en échappant `[` et `]` ; sans correctif, `[[Ma note]]` était
// enregistré `\[\[Ma note\]\]` et le serveur n'y voyait pas de lien. Vérifie l'aller-retour
// Markdown -> document -> Markdown : les liens survivent, tout le reste est échappé comme avant.
import assert from "node:assert/strict";
import { parseMarkdown, schema, toMarkdown } from "../../frontend/editor/format.js";

const roundTrip = (markdown) => toMarkdown(parseMarkdown(markdown));

// Ce qui doit ressortir à l'identique.
const same = {
  "les trois formes": "Voir [[Ma note]], [[Autre|libellé]] et [[Titre#section]].",
  "au début de ligne": "[[Ma note]] - suite",
  "deux liens, un titre accentué": "[[École]] puis [[Ça marche]]",
  "dans un titre": "## Voir [[Ma note]]",
  "dans une liste": "- [[Ma note]]\n- autre",
  "dans un tableau": "| a | b |\n| --- | --- |\n| [[Ma note\\|libellé]] | x |",
  "contenu échappé comme avant": "[[a\\*b]] et [[snake_case]]",
  // Pas des liens : échappés comme avant.
  "crochets simples": "a \\[ b \\] c",
  "lien vide": "\\[\\[\\]\\]",
  "crochets imbriqués": "\\[\\[a\\[b\\]\\]",
  "suivi d'une parenthèse": "\\[\\[x\\]\\](y)",
  // Dans du code, rien n'est échappé ni changé.
  "code en ligne": "Code `[[x]]` fin",
  "bloc de code": "```\n[[x]]\n```",
  // Un vrai lien Markdown, et les autres caractères spéciaux.
  "lien Markdown": "Voir [Ma note](/notes/12) ok",
  "caractères spéciaux": "\\*pas gras\\* et \\_pas italique\\_ et \\~x\\~",
};
for (const [name, markdown] of Object.entries(same)) {
  assert.equal(roundTrip(markdown), markdown, name);
}

// Idempotent : relire ce qu'on vient d'écrire ne change plus rien.
for (const markdown of Object.values(same)) {
  const once = roundTrip(markdown);
  assert.equal(roundTrip(once), once, `idempotence : ${markdown}`);
}

// Un texte tapé dans un paragraphe se relit tel quel, et le serveur n'y voit ni balise ni entité.
for (const texte of ["la balise <div> ici", "List<String> l", "x <!-- c --> y", "</p>", "a < b && c > d", "R&D", "&lt; et &#233;", "&eacute;", "<https://x.fr>", "1) a", "2026) a", "1. a", "<br>"]) {
  const markdown = toMarkdown(schema.node("doc", null, [schema.node("paragraph", null, [schema.text(texte)])]));
  const relu = parseMarkdown(markdown);
  assert.equal(relu.firstChild.type.name, "paragraph", texte);
  assert.equal(relu.textContent, texte);
  assert.ok(texte === "<br>" || !/(^|[^\\])(<[a-z/!?]|&#?\w+;)/i.test(markdown), markdown);
}
// Un paragraphe en retrait ne devient pas un bloc de code.
const retrait = parseMarkdown(toMarkdown(schema.node("doc", null, [schema.node("paragraph", null, [schema.text("    a")])])));
assert.equal(retrait.firstChild.type.name, "paragraph");
assert.equal(retrait.textContent.trim(), "a");

// Le cas du bug : le texte tapé `[[Ma note]]` (un nœud texte) ne s'enregistre plus échappé.
assert.ok(!toMarkdown(parseMarkdown("Voir [[Ma note]]")).includes("\\["));

console.log(`tests/js/wikilinks.mjs : ${Object.keys(same).length} cas, OK`);
