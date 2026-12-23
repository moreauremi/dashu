// Les métadonnées d'une photo mise dans une note (frontend/editor/exif.js), sans navigateur : node tests/js/exif.mjs
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { nettoyerJpeg, sansPosition } from "../../frontend/editor/exif.js";

const photo = new Uint8Array(readFileSync(new URL("../fixtures/photo.jpg", import.meta.url)));
const texte = (t) => [...t].map((c) => c.charCodeAt(0));
const bloc = (marque, contenu) => [0xff, marque, (contenu.length + 2) >> 8, (contenu.length + 2) & 255, ...contenu];
const avec = (...blocs) => Uint8Array.from([...photo.subarray(0, 2), ...blocs.flat(), ...photo.subarray(2)]);
const colle = (morceaux) => Buffer.concat(morceaux);

// Un Exif comme celui d'un iPhone : orientation 6, et un IFD GPS avec une latitude.
function exif(petit) {
  const o = Buffer.alloc(64 + 12);
  const u16 = (v, at) => (petit ? o.writeUInt16LE(v, at) : o.writeUInt16BE(v, at));
  const u32 = (v, at) => (petit ? o.writeUInt32LE(v, at) : o.writeUInt32BE(v, at));
  o.write(petit ? "II" : "MM", 0);
  u16(42, 2);
  u32(8, 4);
  u16(2, 8);
  u16(0x0112, 10), u16(3, 12), u32(1, 14), u16(6, 18);
  u16(0x8825, 22), u16(4, 24), u32(1, 26), u32(38, 30);
  o.write("LATITUDE-SECRETE", 38);
  return bloc(0xe1, [...texte("Exif\0\0"), ...o]);
}
const secrets = [
  exif(true),
  bloc(0xe1, texte("http://ns.adobe.com/xap/1.0/\0<x exif:GPSLatitude='SECRET'/>")),
  bloc(0xe2, texte("MPF\0SECRET")),
  bloc(0xed, texte("Photoshop 3.0\0SECRET")),
  bloc(0xfe, texte("SECRET commentaire")),
];
const icc = bloc(0xe2, texte("ICC_PROFILE\0\x01\x01profil"));

// Rien à retirer : les mêmes octets.
assert.deepEqual(colle(nettoyerJpeg(photo)), Buffer.from(photo));
for (const petit of [true, false]) {
  const propre = colle(nettoyerJpeg(avec(exif(petit))));
  assert.ok(!propre.includes("LATITUDE") && !propre.includes(Buffer.from([0x88, 0x25])), "plus de position");
  // L'orientation reste : relue, elle ressort à l'identique.
  assert.equal(propre.subarray(6, 10).toString(), "Exif");
  assert.equal(propre[2 + 4 + 6 + 8 + 2 + 9], 6);
  assert.deepEqual(colle(nettoyerJpeg(new Uint8Array(propre))), propre);
}
// Tout à la fois, et une image annexe après la fin, avec son propre Exif : les pixels et les couleurs restent.
const tout = Uint8Array.from([...avec(...secrets, icc), ...avec(exif(true))]);
const propre = colle(nettoyerJpeg(tout));
assert.ok(!propre.includes("SECRET"));
assert.ok(propre.includes("ICC_PROFILE"));
assert.deepEqual(propre.subarray(-(photo.length - 2)), Buffer.from(photo.subarray(2)));

// Coupé ou truqué : refusé, jamais envoyé tel quel, et sans boucle.
for (let n = 0; n < photo.length; n += 7) assert.equal(nettoyerJpeg(photo.subarray(0, n)), null, `coupé à ${n}`);
assert.equal(nettoyerJpeg(Uint8Array.from([0xff, 0xd8, 0xff, 0xe1, 0, 0])), null);
await assert.rejects(sansPosition(new File([photo.subarray(0, 40)], "x.jpg", { type: "image/jpeg" })));
// Un Exif abîmé s'en va, sans erreur.
assert.deepEqual(colle(nettoyerJpeg(avec(bloc(0xe1, texte("Exif\0\0II*\0\xff\xff\xff\x7f"))))), Buffer.from(photo));
// Un autre type n'est pas touché ; un JPEG garde son nom.
const pdf = new File(["x"], "a.pdf", { type: "application/pdf" });
assert.equal(await sansPosition(pdf), pdf);
const rendue = await sansPosition(new File([tout], "IMG_1.jpg", { type: "image/jpeg" }));
assert.deepEqual([rendue.name, rendue.type, rendue.size], ["IMG_1.jpg", "image/jpeg", propre.length]);
console.log("tests/js/exif.mjs : ok");
