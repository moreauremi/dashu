// La session finie (expirée, coupée d'un autre appareil) pendant qu'une note est ouverte : l'éditeur du site le
// dit au lieu de « Reconnexion… » sans fin, garde le texte, et reprend l'enregistrement quand le même compte
// s'est reconnecté dans un autre onglet. L'app iPhone a le sien (frontend/editor/pont.js).

/** La page de la note, relue : `finie` si la connexion est demandée ; `partie` si la note n'existe plus pour ce
 *  compte (404 : retiré de l'espace, note supprimée ou déplacée) ; `jeton`, le jeton CSRF de la session en cours
 *  (neuf à chaque connexion), seulement si c'est toujours le compte `compte`. */
export async function lireSession(url, compte) {
  try {
    // En-tête d'htmx : la réponse est alors 401, et cette page n'est pas retenue pour après la connexion.
    const r = await fetch(url, { headers: { "HX-Request": "true" }, cache: "no-store", signal: AbortSignal.timeout(5000) });
    if (r.status === 401) return { finie: true, partie: false, jeton: null };
    const page = r.ok ? await r.text() : "";
    const meme = compte && /<div id="app"[^>]* data-compte="(\d+)"/.exec(page)?.[1] === compte;
    return { finie: false, partie: r.status === 404, jeton: (meme && /"X-CSRF-Token":"([0-9a-f]+)"/.exec(page)?.[1]) || null };
  } catch {
    return { finie: false, partie: false, jeton: null };
  }
}

/** Le suivi de la session de l'éditeur. `hooks` :
 *    lire()       lireSession pour cette page
 *    poser(jeton) met le jeton neuf partout dans la page
 *    dire()       affiche qu'il faut se reconnecter
 *    horsLigne()  le canal en direct est fermé (faux sans direct) */
export function suivreSession({ lire, poser, dire, horsLigne }) {
  let finie = false;
  const perdue = () => {
    finie = true;
    dire();
  };
  const reprendre = async () => {
    finie = false;
    const { jeton } = await lire();
    if (jeton) poser(jeton);
  };
  return {
    perdue,
    /** À faire avant un envoi par le formulaire : son jeton est peut-être celui d'une session passée. */
    reprendre,
    /** Envoi du formulaire refusé (403) : son jeton `actuel` n'est plus celui de la session. Vrai si un jeton
     *  neuf est posé : l'envoi est à refaire. Le même jeton rend faux, sinon on recommencerait sans fin. */
    async refusee(actuel) {
      const { finie: partie, jeton } = await lire();
      if (partie) perdue();
      else if (jeton && jeton !== actuel) {
        poser(jeton);
        return true;
      }
      return false;
    },
    /** Le canal en direct est tombé : la session y est-elle pour quelque chose ? Définitif (« partie ») seulement si
     *  la note n'existe plus pour ce compte ; sinon null, et live.js continue ses essais. */
    async sonder() {
      const { finie, partie } = await lire();
      if (finie && horsLigne()) perdue();
      return partie ? "partie" : null;
    },
    /** L'état `Reconnexion…`, ou celui de la frappe, ne remplace pas la consigne tant que le canal est fermé. */
    garde() {
      if (!finie) return false;
      if (horsLigne()) return true;
      reprendre();
      return false;
    },
    finie: () => finie,
  };
}
