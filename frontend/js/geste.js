// Glissé du bord gauche qui ouvre la barre latérale (téléphone), et glissé vers
// la gauche qui la referme. La décision est
// une fonction pure, testée sans navigateur : node tests/js/geste.mjs

/** Largeur du bord (px) où le glissé doit commencer. */
export const NAV_EDGE = 24;
/** Déplacement (px) à partir duquel on tranche : glissé horizontal, ou rien. */
export const NAV_LOCK = 12;
/** Fermeture : seuil plus net (24 px), 40 px si le doigt a posé sur un lien ou un bouton,
 *  pour ne pas voler le toucher d'un lien du menu. */
export const NAV_CLOSE_LOCK = 24;
export const NAV_CLOSE_LINK = 40;
/** Il faut aller plus de 1,5 fois plus loin à l'horizontale qu'à la verticale. */
export const NAV_RATIO = 1.5;
/** Part du tiroir tirée à partir de laquelle il s'ouvre au relâché. */
export const NAV_OPEN = 0.4;

/** Le geste peut-il commencer ? Seulement dans l'app installée : dans Safari, le
 *  bord gauche reste au geste « retour » d'iOS. */
export const navStarts = (x, standalone) => standalone && x < NAV_EDGE;

/** Un pas du geste. `mode` : « wait » (pas encore tranché), « drag » ou « cancel ».
 *  dx, dy : déplacement depuis le toucher (px de l'écran) ; width : largeur du tiroir en px de
 *  l'écran (getBoundingClientRect, qui tient compte du zoom de l'interface) ; lock : seuil.
 *  Rend le nouveau mode et l'avancement (0 à 1) du tiroir. */
export function navStep(mode, dx, dy, width, lock = NAV_LOCK) {
  let next = mode;
  if (next === "wait") {
    if (Math.abs(dx) < lock && Math.abs(dy) < lock) return { mode: next, progress: 0 };
    next = dx > 0 && dx > Math.abs(dy) * NAV_RATIO ? "drag" : "cancel";
  }
  const progress = next === "drag" ? Math.min(1, Math.max(0, dx / width)) : 0;
  return { mode: next, progress };
}

/** Fermeture : le même pas, vers la gauche (dx négatif). L'avancement est la part
 *  du tiroir déjà repoussée ; au relâché il se referme si `navOpens(progress)`. */
export const navClose = (mode, dx, dy, width, onLink = false) =>
  navStep(mode, -dx, dy, width, onLink ? NAV_CLOSE_LINK : NAV_CLOSE_LOCK);

/** Au relâché : l'avancement du geste atteint-il le seuil ? (Ouverture : le tiroir reste ouvert.
 *  Fermeture : il se referme.) */
export const navOpens = (progress) => progress >= NAV_OPEN;
