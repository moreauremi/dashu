// Glissé du bord gauche qui ouvre la barre latérale (téléphone), et glissé vers
// la gauche qui la referme. La décision est
// une fonction pure, testée sans navigateur : node tests/js/geste.mjs

/** Largeur du bord (px) où le glissé doit commencer. */
export const NAV_EDGE = 24;
/** Déplacement (px) à partir duquel on tranche : glissé horizontal, ou rien. */
export const NAV_LOCK = 12;
/** Il faut aller plus de 1,5 fois plus loin à l'horizontale qu'à la verticale. */
export const NAV_RATIO = 1.5;
/** Part du tiroir tirée à partir de laquelle il s'ouvre au relâché. */
export const NAV_OPEN = 0.4;

/** Le geste peut-il commencer ? Seulement dans l'app installée : dans Safari, le
 *  bord gauche reste au geste « retour » d'iOS. */
export const navStarts = (x, standalone) => standalone && x < NAV_EDGE;

/** Un pas du geste. `mode` : « wait » (pas encore tranché), « drag » ou « cancel ».
 *  dx, dy : déplacement depuis le toucher ; width : largeur du tiroir.
 *  Rend le nouveau mode et l'avancement (0 à 1) du tiroir. */
export function navStep(mode, dx, dy, width) {
  let next = mode;
  if (next === "wait") {
    if (Math.abs(dx) < NAV_LOCK && Math.abs(dy) < NAV_LOCK) return { mode: next, progress: 0 };
    next = dx > 0 && dx > Math.abs(dy) * NAV_RATIO ? "drag" : "cancel";
  }
  const progress = next === "drag" ? Math.min(1, Math.max(0, dx / width)) : 0;
  return { mode: next, progress };
}

/** Fermeture : le même pas, vers la gauche (dx négatif). L'avancement est la part
 *  du tiroir déjà repoussée ; au relâché il se referme si `navOpens(progress)`. */
export const navClose = (mode, dx, dy, width) => navStep(mode, -dx, dy, width);

/** Au relâché : l'avancement du geste atteint-il le seuil ? (Ouverture : le tiroir reste ouvert.
 *  Fermeture : il se referme.) */
export const navOpens = (progress) => progress >= NAV_OPEN;
