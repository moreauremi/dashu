// Une photo de téléphone dit où et quand elle a été prise. Dans une note, tous
// ceux qui la lisent peuvent télécharger l'image : ses métadonnées sont retirées
// avant l'envoi. Les pixels ne sont pas touchés, seule l'orientation reste.
//
// raccourci : JPEG seulement, le format des photos ; à compléter si l'éditeur
// accepte un jour le HEIC (PNG et WebP n'ont presque jamais de position).

const ascii = (octets, de, texte) => [...texte].every((c, i) => octets[de + i] === c.charCodeAt(0));

/** Orientation (1 à 8) d'un bloc Exif, ou 1. `de` : début de l'en-tête TIFF. */
function orientation(vue, de, fin) {
  if (de + 8 > fin) return 1;
  const petit = vue.getUint16(de) === 0x4949;
  const ifd = de + vue.getUint32(de + 4, petit);
  if (ifd + 2 > fin) return 1;
  const nombre = vue.getUint16(ifd, petit);
  for (let i = 0; i < nombre; i++) {
    const entree = ifd + 2 + i * 12;
    if (entree + 12 > fin) return 1;
    if (vue.getUint16(entree, petit) !== 0x0112) continue;
    const valeur = vue.getUint16(entree + 8, petit);
    return valeur >= 1 && valeur <= 8 ? valeur : 1;
  }
  return 1;
}

/** Un bloc Exif qui ne porte que l'orientation. */
const blocOrientation = (valeur) =>
  Uint8Array.of(0xff, 0xe1, 0, 34, 0x45, 0x78, 0x69, 0x66, 0, 0, 0x4d, 0x4d, 0, 42, 0, 0, 0, 8, 0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, valeur, 0, 0, 0, 0, 0, 0);

/** Les octets d'un JPEG sans Exif, XMP, IPTC, commentaire ni images annexes
 *  (elles ont leurs propres métadonnées), ou null s'il ne se lit pas. */
export function nettoyerJpeg(octets) {
  const vue = new DataView(octets.buffer, octets.byteOffset, octets.byteLength);
  if (octets.length < 4 || vue.getUint16(0) !== 0xffd8) return null;
  const morceaux = [octets.subarray(0, 2)];
  let tourne = 1;
  let at = 2;
  for (;;) {
    if (at + 2 > octets.length || octets[at] !== 0xff) return null;
    const marque = octets[at + 1];
    if (marque === 0xff) {
      at += 1; // remplissage
      continue;
    }
    if (marque === 0xd9) break; // fin de l'image : ce qui suit est une image annexe
    if (at + 4 > octets.length) return null;
    let fin = at + 2 + vue.getUint16(at + 2);
    if (fin > octets.length || fin < at + 4) return null;
    if (marque === 0xda) {
      // Les pixels, jusqu'à la prochaine marque (FF00 et FFD0 à FFD7 en font partie).
      while (fin + 1 < octets.length && !(octets[fin] === 0xff && octets[fin + 1] !== 0 && (octets[fin + 1] & 0xf8) !== 0xd0)) fin += 1;
    }
    const exif = marque === 0xe1 && ascii(octets, at + 4, "Exif\0\0");
    if (exif) tourne = orientation(vue, at + 10, fin);
    // Restent : JFIF (E0), couleurs (E2 « ICC_PROFILE », EE « Adobe ») et tout ce qui décode l'image.
    const app = (marque >= 0xe0 && marque <= 0xef) || marque === 0xfe;
    const garde = marque === 0xe0 || marque === 0xee || (marque === 0xe2 && ascii(octets, at + 4, "ICC_PROFILE\0"));
    if (!app || garde) morceaux.push(octets.subarray(at, fin));
    at = fin;
  }
  if (tourne !== 1) morceaux.splice(1, 0, blocOrientation(tourne));
  morceaux.push(octets.subarray(at, at + 2));
  return morceaux;
}

/** Le fichier à envoyer : le même, sauf un JPEG, sans ses métadonnées. Un JPEG
 *  illisible n'est pas envoyé : on ne sait pas ce qu'il dit. */
export async function sansPosition(file) {
  if (file.type !== "image/jpeg") return file;
  const morceaux = nettoyerJpeg(new Uint8Array(await file.arrayBuffer()));
  if (!morceaux) throw new Error("photo illisible");
  return new File(morceaux, file.name, { type: file.type });
}
