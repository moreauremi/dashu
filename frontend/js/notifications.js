// Notifications : quand ce navigateur renvoie son abonnement au serveur, décidé sans navigateur
// (testé par node tests/js/notifications.mjs ; le reste est dans app.js).
//
// L'abonnement s'efface du serveur avec la session (migration 0080). Le navigateur retient donc pour quel
// compte et quelle connexion il l'a envoyé : le même compte qui se reconnecte retrouve ses rappels, un autre
// compte du même navigateur ne les reçoit jamais sans l'avoir demandé.

/** Ce que le navigateur retient : le compte, et le début du jeton CSRF, neuf à chaque connexion. */
export const marque = (compte, jeton) => `${compte}:${jeton.slice(0, 8)}`;

/** Le même compte, connecté depuis : l'abonnement est à renvoyer. */
export const aRelier = (retenue, compte, jeton) =>
  Boolean(retenue && compte && jeton) && retenue.split(":")[0] === compte && retenue !== marque(compte, jeton);
