// Remplace le paquet « entities » dans le bundle de l'éditeur (voir
// scripts/build-assets.mjs). markdown-it n'en utilise que decodeHTML (et sa
// variante stricte), pour lire les entités nommées comme « &eacute; » ou
// « &Omega; ». Le paquet embarque leur liste (75 Ko) ; le navigateur la connaît
// déjà. L'éditeur montre donc le même signe que la page et le PDF. Un nom
// inconnu reste du texte. Les entités numériques (« &#233; ») sont lues par
// markdown-it lui-même.

// Jamais dans la page. N'y entre que « &nom; » : aucune balise possible.
const zone = document.createElement("div");

export function decodeHTML(text) {
  return text.replace(/&[a-z][a-z0-9]*;/gi, (entite) => {
    zone.innerHTML = entite;
    const signe = zone.textContent;
    // Nom inconnu, ou lu en partie (« &notit; » donne « ¬it; ») : du texte.
    return signe.length > 1 && signe.endsWith(";") ? entite : signe;
  });
}

/** Version stricte (entité terminée par « ; ») : la même ici. */
export const decodeHTMLStrict = decodeHTML;
