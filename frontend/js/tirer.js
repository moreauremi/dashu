// Tirer pour rafraîchir (app installée, téléphone). La décision est une
// fonction pure, testée sans navigateur : node tests/js/tirer.mjs

/** Déplacement (px) du doigt, une fois freiné, qui déclenche le rafraîchissement. */
export const TIRER_SEUIL = 64;
/** Le doigt freine : le rond avance de moitié moins vite que lui. */
export const TIRER_FREIN = 0.5;
/** Déplacement (px) à partir duquel on tranche : vers le bas, ou rien. */
export const TIRER_VERROU = 10;
/** Il faut aller plus de 1,5 fois plus loin à la verticale qu'à l'horizontale. */
export const TIRER_RATIO = 1.5;

/** Un pas du geste. `mode` : « wait » (pas encore tranché), « drag » ou « cancel ».
 *  Rend le nouveau mode et l'avancement (0 à 1, plafonné) du rond. */
export function tirerPas(mode, dx, dy) {
  let next = mode;
  if (next === "wait") {
    if (Math.abs(dx) < TIRER_VERROU && Math.abs(dy) < TIRER_VERROU) return { mode: next, progress: 0 };
    next = dy > 0 && dy > Math.abs(dx) * TIRER_RATIO ? "drag" : "cancel";
  }
  const progress = next === "drag" ? Math.min(1, Math.max(0, (dy * TIRER_FREIN) / TIRER_SEUIL)) : 0;
  return { mode: next, progress };
}

/** Au relâché : le rond est-il plein ? */
export const tirerDeclenche = (progress) => progress >= 1;
