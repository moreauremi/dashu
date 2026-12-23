/** La teinte (0 à 360, par dizaines) qu'Excalidraw donne au curseur de la personne `id` : son calcul, repris tel quel
    (hachage de la chaîne, modulo 37), pour que la pastille de la barre ait la couleur du curseur.
    raccourci : copié d'Excalidraw 0.18.1 (`getClientColor`) ; à revoir si la version change. */
export function teinteCurseur(id) {
  const s = String(id);
  let t = 0;
  for (let i = 0; i < s.length; i++) t = (t << 5) - t + s.charCodeAt(i);
  return (Math.abs(t) % 37) * 10;
}
