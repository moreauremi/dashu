// Ce que la page doit encore au serveur (src/tableaux/live.rs). Sans Excalidraw
// ni DOM : testé seul par tests/js/tableau-synchro.mjs.
//
// Excalidraw augmente `version` à chaque changement d'un objet : il suffit de
// retenir, par objet, la dernière version partie et la dernière enregistrée.

// En octets, comme le serveur, et un peu sous ses bornes (`objets::OBJET_MAX`,
// `MESSAGE_MAX`) : il réécrit chaque objet à sa façon.
const OBJET_MAX = 250 * 1024;
const LOT_MAX = 200 * 1024;
const LOT_OBJETS = 200;
const octets = new TextEncoder();
// Une moitié d'émoji rendrait tout l'envoi illisible pour le serveur.
const entier = (_, v) => (typeof v === "string" ? v.toWellFormed() : v);

/** Même règle qu'Excalidraw et que le serveur (`Objet::bat`). */
const bat = (a, b) => a.version > b.version || (a.version === b.version && a.versionNonce < b.versionNonce);

/** Au-delà, un remplissage hachuré fige la page de tous les présents : le serveur
 *  refuse l'objet (mêmes bornes, `objets.rs`). */
const TAILLE_MAX = 20000;
const TRAIT_MIN = 0.5;
export const tropGrand = (o) =>
  !o.isDeleted && (Math.abs(o.width) > TAILLE_MAX || Math.abs(o.height) > TAILLE_MAX || o.strokeWidth < TRAIT_MIN);

export function creerSynchro() {
  const partis = new Map(); // id → version partie sur cette connexion, ou venue du serveur
  const ranges = new Map(); // id → version que le serveur a déjà
  let lots = []; // envois sans réponse : { n, versions }
  let n = 0;
  const monter = (map, o) => map.set(o.id, Math.max(map.get(o.id) ?? 0, o.version));
  const attendu = (o) => o.version > (ranges.get(o.id) ?? 0);

  return {
    /** Les envois à faire pour ces objets, prêts à partir, et ceux que le
     *  serveur refuserait : { lots: [{ n, objets, corps }], trop: [id] }. */
    preparer(elements) {
      const prets = [];
      const trop = [];
      let lot = null;
      for (const o of elements) {
        if (o.version <= (partis.get(o.id) ?? 0)) continue;
        partis.set(o.id, o.version);
        const json = JSON.stringify(o, entier);
        const taille = octets.encode(json).length;
        if (taille > OBJET_MAX) {
          trop.push(o.id);
          continue;
        }
        if (!lot || lot.taille + taille > LOT_MAX || lot.objets.length >= LOT_OBJETS) {
          lot = { n: ++n, objets: [], jsons: [], taille: 0 };
          prets.push(lot);
        }
        lot.taille += taille;
        lot.objets.push(o);
        lot.jsons.push(json);
      }
      for (const { n, objets } of prets) lots.push({ n, versions: objets.map((o) => ({ id: o.id, version: o.version })) });
      const corps = (l) => `{"type":"objets","n":${l.n},"objets":[${l.jsons.join(",")}]}`;
      return { lots: prets.map((l) => ({ n: l.n, objets: l.objets, corps: corps(l) })), trop };
    },

    /** Objets venus du serveur : ils ne repartent pas. */
    recevoir(objets) {
      for (const o of objets) {
        monter(partis, o);
        monter(ranges, o);
      }
    },

    /** Le serveur a rangé tout ce qui est parti jusqu'à l'envoi `n`. */
    confirmer(jusqua) {
      for (const lot of lots) if (lot.n <= jusqua) lot.versions.forEach((o) => monter(ranges, o));
      lots = lots.filter((lot) => lot.n > jusqua);
    },

    /** Le serveur n'a pas pris ces objets de l'envoi `n` : `rendus`, ses
     *  versions à lui. Rend ceux à défaire dans la page ; un objet reparti
     *  depuis attend la réponse de son dernier envoi. */
    refuser(ids, rendus, n = Infinity) {
      const repartis = new Set(lots.filter((lot) => lot.n > n).flatMap((lot) => lot.versions.map((o) => o.id)));
      const perdus = ids.filter((id) => !repartis.has(id));
      for (const id of perdus) {
        partis.delete(id);
        ranges.delete(id);
      }
      // L'envoi `n` sera confirmé : pas pour ces objets-là.
      for (const lot of lots) lot.versions = lot.versions.filter((o) => !(lot.n <= n && ids.includes(o.id)));
      this.recevoir(rendus.filter((o) => !repartis.has(o.id)));
      return perdus;
    },

    /** Début d'une connexion : ce que la page garde de ses objets, avant de
     *  fusionner ceux du serveur. Un objet déjà rangé que le serveur n'a plus a
     *  été supprimé entre-temps ; un objet jamais rangé repartira. */
    accueillir(objets, locaux) {
      const serveur = new Map(objets.map((o) => [o.id, o]));
      const gardes = locaux.filter((o) => serveur.has(o.id) || attendu(o));
      partis.clear();
      ranges.clear();
      lots = [];
      this.recevoir(objets);
      for (const o of gardes) {
        const s = serveur.get(o.id);
        if (s && o.version === s.version && bat(o, s)) partis.delete(o.id);
      }
      return gardes;
    },

    /** Ce que le serveur n'a pas encore rangé. */
    restants: (elements) => elements.filter((o) => attendu(o) && !(o.isDeleted && !partis.has(o.id))),
    enAttente(elements) {
      return this.restants(elements).length > 0;
    },
  };
}
