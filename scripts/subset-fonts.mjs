// Allège Inter (static/fonts/inter-latin.woff2) : ne garde que les caractères
// utiles en français et les graisses 400 à 700 de l'axe wght. Lancé une fois,
// le résultat est versionné ; voir le README, « Refaire le sous-ensemble d'Inter ».
//
//   npm install --no-save subset-font@2.9.0 @fontsource-variable/inter@5.3.0
//   node scripts/subset-fonts.mjs

import subsetFont from "subset-font";
import { readFile, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const source = join(root, "node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2");

// Plages Unicode gardées (aussi la `unicode-range` de @font-face dans app.css).
// La police source n'a pas U+202F ni U+200A : ces espaces viennent de la police du système.
const ranges = [
  [0x20, 0x7e], //          Latin de base
  [0xa0, 0xff], //          Latin-1 : accents, « », °, ·, ç, œ…
  [0x152, 0x153], //        Œ œ
  [0x2009, 0x200a], //      espace fine, espace très fine
  [0x202f, 0x202f], //      espace fine insécable
  [0x2010, 0x2015], //      traits d'union, – —
  [0x2018, 0x201e], //      ‘ ’ ‚ “ ” „
  [0x2020, 0x2022], //      † ‡ •
  [0x2026, 0x2026], //      …
  [0x2030, 0x2030], //      ‰
  [0x2039, 0x203a], //      ‹ ›
  [0x20ac, 0x20ac], //      €
  [0x2122, 0x2122], //      ™
  [0x2190, 0x2193], //      ← ↑ → ↓
  [0x2212, 0x2212], //      −
];
const text = ranges.flatMap(([a, b]) => Array.from({ length: b - a + 1 }, (_, i) => String.fromCodePoint(a + i))).join("");

const font = await subsetFont(await readFile(source), text, {
  targetFormat: "woff2",
  variationAxes: { wght: { min: 400, max: 700 } },
  // kern : crénage ; calt : formes selon le contexte ; tnum : chiffres tabulaires (app.css).
  keepFeatures: ["kern", "calt", "ccmp", "tnum"],
});
await writeFile(join(root, "static/fonts/inter-latin.woff2"), font);

const hex = (n) => n.toString(16).toUpperCase();
console.log(`inter-latin.woff2 : ${font.length} octets`);
console.log("unicode-range: " + ranges.map(([a, b]) => (a === b ? `U+${hex(a)}` : `U+${hex(a)}-${hex(b)}`)).join(", ") + ";");
