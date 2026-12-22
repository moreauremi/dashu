// Le pont entre un tableau et l'app iPhone (ios/ARCHITECTURE.md § 3.6), écrit
// comme celui de l'éditeur de notes (frontend/editor/pont.js). La page
// /app/tableaux/{id} (templates/appli/tableau.html) ne montre que le dessin :
// titre, présents, état et boutons sont à l'app.
//
//   page → app : webkit.messageHandlers.survol.postMessage({ type, … })
//     pret        { version, schema }     le tableau est affiché, à jour
//     etat        { valeur, fige }        enregistre, en_cours, hors_ligne, partie,
//                                         complet, session, lecture_seule ;
//                                         fige : on ne peut pas dessiner
//     titre       { titre }
//     pairs       { liste: [{ nom, initiales, couleur }] }
//     selection   { texte }               celui des objets choisis, vide sinon
//     clavier     { ouvert }              on écrit dans un texte
//     lien        { url }                 touché : http ou https seulement
//     message     { texte }               à montrer en bref
//   app → page : window.survolTableau (postit, enregistrer, terminer). Aucune
//   commande ne lit un jeton, un fichier ou autre chose que ce tableau.

const VERSION = 1; // des messages
const SCHEMA = 1; // des objets : à augmenter avec la version d'Excalidraw

export function creerPont(commandes) {
  const derniers = {};
  // Excalidraw signale chaque mouvement : un message identique au précédent ne part pas.
  const poster = (message) => {
    const texte = JSON.stringify(message);
    if (derniers[message.type] === texte) return;
    derniers[message.type] = texte;
    window.webkit?.messageHandlers?.survol?.postMessage(message);
  };
  window.survolTableau = Object.freeze(commandes);
  return {
    pret: () => poster({ type: "pret", version: VERSION, schema: SCHEMA }),
    etat: (valeur, fige) => poster({ type: "etat", valeur, fige }),
    titre: (titre) => poster({ type: "titre", titre }),
    pairs: (autres) =>
      poster({ type: "pairs", liste: autres.map(({ nom, initiales, couleur }) => ({ nom, initiales, couleur })) }),
    selection: (texte) => poster({ type: "selection", texte }),
    clavier: (ouvert) => poster({ type: "clavier", ouvert }),
    lien(url) {
      delete derniers.lien; // le même lien se touche deux fois
      if (/^https?:\/\//i.test(url)) poster({ type: "lien", url });
    },
    message(texte) {
      delete derniers.message;
      poster({ type: "message", texte });
    },
  };
}
