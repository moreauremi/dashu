// Feuille « Nouvelle conversation » (messages.js) : les choix qui se testent sans page. Voir tests/js/demandes.mjs.

/** Un @nom tapé en entier est proposé et personne n'est coché : la demande est la seule suite. Entrée l'envoie, « Continuer » n'a rien à faire. */
export const demandeSeule = (cochees, proposee) => proposee && cochees === 0;

/** La ligne quand la recherche ne trouve personne. Un compte personnel ne voit que ses espaces : on dit comment écrire à quelqu'un d'autre. */
export const personneAucune = (demandesPossibles) =>
  demandesPossibles
    ? "Personne à ce nom dans tes espaces. Pour écrire à quelqu'un d'autre, tape son @nom en entier."
    : "Personne à ce nom.";
