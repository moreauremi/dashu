// Polices servies par Survol sous leur nom exact (static/tableau/fonts), à poser
// avant qu'Excalidraw ne se charge.
window.EXCALIDRAW_ASSET_PATH = "/static/tableau/";

// Excalidraw charge une police à son premier usage : un texte tapé avant garde la
// largeur de la police de secours, et reste rogné pour tout le monde. Chaque
// police est découpée par plages de caractères : ce texte touche toutes celles du
// français (« Ÿ » est dans une autre que « É »).
const FRANCAIS = "Aa 0 ÀÂÆÇÉÈÊËÎÏÔŒÙÛÜŸ àâæçéèêëîïôœùûüÿ « » “ ” ’ … – — € °";

/** Se termine toujours : sans réseau ou trop lente, une police n'empêche pas d'ouvrir. */
export const chargerPolices = (delai = 3000) =>
  Promise.race([
    Promise.allSettled(["Excalifont", "Nunito"].map((police) => document.fonts.load(`20px ${police}`, FRANCAIS))),
    new Promise((fini) => setTimeout(fini, delai)),
  ]);
