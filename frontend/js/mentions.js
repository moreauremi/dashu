// Les mentions « @ » d'un message (src/messagerie/mentions.rs ; SPEC, « Messagerie »).
//
// Le message reste du texte : `@` suivi du nom affiché d'un membre (sans son « @ »
// de tête), ou `@tous` dans un groupe. Même règle que le serveur, qui la rejoue
// pour notifier ; la table `tests/mentions.json` sert aux deux.

/** Lettre ou chiffre, comme `char::is_alphanumeric` côté Rust. */
const COLLE = /^[\p{Alphabetic}\p{N}]$/u;
const colle = (c) => c !== undefined && COLLE.test(c);
/** Le caractère juste avant la position `i` (une paire de substitution compte pour un). */
const avant = (texte, i) => {
  const bas = texte.charCodeAt(i - 1);
  return i >= 2 && bas >= 0xdc00 && bas <= 0xdfff ? texte.slice(i - 2, i) : texte.slice(i - 1, i) || undefined;
};
/** Le caractère à la position `i`. */
const apres = (texte, i) => (i < texte.length ? String.fromCodePoint(texte.codePointAt(i)) : undefined);

/** Les mentions d'un texte : `{ debut, fin, membres, tous }` (positions en unités UTF-16 du texte, rangs des
    membres cités dans `noms`). Le nom le plus long d'abord, la casse exacte ; ni lettre ni chiffre collé avant le
    « @ » ou après le nom ; deux homonymes sont cités tous les deux ; la lecture reprend après le nom trouvé. */
export function mentions(texte, noms, groupe) {
  const ordre = noms.map((n, i) => i).filter((i) => noms[i]);
  ordre.sort((a, b) => [...noms[b]].length - [...noms[a]].length);
  const trouvees = [];
  for (let i = 0; i < texte.length; ) {
    const arobase = texte.indexOf("@", i);
    if (arobase < 0) break;
    i = arobase + 1;
    if (colle(avant(texte, arobase))) continue;
    const finOk = (nom) => !colle(apres(texte, i + nom.length));
    const k = ordre.find((j) => texte.startsWith(noms[j], i) && finOk(noms[j]));
    if (k !== undefined) {
      const membres = noms.map((n, j) => j).filter((j) => noms[j] === noms[k]);
      trouvees.push({ debut: arobase, fin: i + noms[k].length, membres, tous: false });
      i += noms[k].length;
    } else if (groupe && texte.startsWith("tous", i) && finOk("tous")) {
      trouvees.push({ debut: arobase, fin: i + 4, membres: [], tous: true });
      i += 4;
    }
  }
  return trouvees;
}

/** Ce que le texte cite, en bloc : les rangs (croissants, sans doublon) et `@tous`. */
export function reconnaitre(texte, noms, groupe) {
  const vues = mentions(texte, noms, groupe);
  return { membres: [...new Set(vues.flatMap((m) => m.membres))].sort((a, b) => a - b), tous: vues.some((m) => m.tous) };
}
