//! L'essai d'un compte né d'une invitation (`parrainage`) : 30 jours, puis
//! lecture seule jusqu'à l'abonnement. **Tant que le paiement en ligne est
//! fermé, l'essai ne finit pas** ([`termine`]) : Basic est gratuit (décision de
//! Rémi du 28 déc. 2026). À l'ouverture, chacun reçoit au moins 30 jours
//! (`abonnement::prolonger_a_l_ouverture`).
//!
//! `users.essai_jusqu_au` : vide pour tout autre compte (ceux d'avant, ceux
//! d'une école), qui ne sont donc jamais touchés. Passée cette date, **toute
//! écriture est refusée côté serveur** : pour le site, c'est `Ctx` (méthodes
//! autres que `GET` et `HEAD`, sauf [`ecriture_permise`]) ; pour l'API et le
//! connecteur, `ApiUser`. Les `GET` qui écrivent sont refusés un à un par
//! `Ctx::lecture_seule` : le canal en direct des notes (`notes::live::socket`)
//! et le lien de Google Agenda (`calendar::google::connect` et son retour).
//! L'export, la suppression du compte, le mot de passe et le profil restent
//! ouverts ; rien n'est supprimé.

use sqlx::SqlitePool;

/// Durée de l'essai gratuit.
pub const JOURS: i64 = 30;
/// Ce que dit le refus, et le bandeau.
pub const MESSAGE: &str =
    "Ton essai est terminé : ton compte est en lecture seule. Tu peux exporter tes données.";
/// Ce que lit une personne invitée tant que le paiement est fermé.
pub const GRATUIT: &str =
    "Basic est gratuit pour toi. Si cela change, on te prévient au moins 30 jours avant.";

/// Ce que dit un compte en essai qui tente d'inviter, paiement ouvert.
pub const SANS_INVITATION: &str = "Tu pourras inviter quelqu'un une fois abonné.";

/// Un compte en essai (`fin`) n'invite sur Survol que tant que le paiement est fermé.
pub fn peut_inviter(paiement: bool, fin: Option<i64>) -> bool {
    !paiement || fin.is_none()
}

/// La fin de l'essai du compte, ou `None` (compte sans essai). Un abonnement
/// Stripe (`abonnement`) la lève tant qu'il est actif ; terminé, le compte
/// revient à son état d'avant : un compte sans essai reste sans fin, un
/// compte invité repasse en lecture seule à la fin de l'abonnement (jamais
/// avant celle de l'essai). Un compte d'école n'est jamais touché. La date
/// reste rendue paiement fermé : elle dit aussi qu'un compte est invité.
pub async fn fin(db: &SqlitePool, user: i64) -> sqlx::Result<Option<i64>> {
    sqlx::query_scalar(
        "SELECT CASE
           WHEN u.organisation_id IS NOT NULL OR a.compte_id IS NULL
                OR u.essai_jusqu_au IS NULL THEN u.essai_jusqu_au
           WHEN a.statut IN ('active', 'trialing', 'past_due') THEN NULL
           ELSE max(u.essai_jusqu_au, coalesce(a.termine_le, 0))
         END
         FROM users u LEFT JOIN abonnements a ON a.compte_id = u.id WHERE u.id = ?",
    )
    .bind(user)
    .fetch_one(db)
    .await
}

/// L'essai est fini à cet instant : le compte est en lecture seule. Jamais
/// tant que le paiement (`config.stripe`) est fermé.
pub fn termine(paiement: bool, fin: Option<i64>, now: i64) -> bool {
    paiement && fin.is_some_and(|fin| fin <= now)
}

/// Les écritures qu'un compte en lecture seule garde (par chemin, sans le
/// préfixe d'espace) : changer d'espace affiché, la visite, le profil, la
/// photo, le mot de passe, les appareils, l'app iPhone, l'apparence, ne plus
/// montrer un événement à son groupe ou le supprimer, retirer un accès donné
/// dans Messages (jamais le donner), et supprimer son compte.
/// Tout le reste d'une écriture est refusé.
pub fn ecriture_permise(chemin: &str) -> bool {
    const EXACT: &[&str] = &[
        "/space",
        "/visite",
        // Une page revient à l'écran (`settings::appareils::retour`).
        "/retour",
        // Accepter ou refuser Messages (`messagerie::accord`).
        "/messages/accord",
        "/messages/retrait",
        // « J'ai compris » (`annonces`).
        crate::annonces::PAGE,
        "/profile/avatar",
        "/settings/avatar",
        "/settings/avatar/delete",
        "/settings/profile",
        "/settings/profil/nom",
        "/settings/profil/trouvable",
        "/settings/profil/couleur",
        "/profil/photo/retirer",
        "/profil/premiere",
        "/settings/password",
        "/settings/donnees/supprimer",
        "/settings/reconnexion",
        "/settings/display",
        "/settings/display/animations",
        "/settings/display/origine",
        "/settings/theme",
        "/settings/palette",
        "/settings/size",
        "/settings/sidebar",
        "/settings/rail",
        "/settings/tabs",
        // Connecter l'app iPhone (`appli::connexion`).
        "/app/connexion",
        // S'abonner, gérer ou se rétracter (`abonnement`).
        "/settings/abonnement/payer",
        "/settings/abonnement/gerer",
        "/settings/abonnement/retracter",
    ];
    // Se protéger reste possible (`signalements`).
    const PREFIXES: &[&str] = &[
        "/settings/sessions/",
        "/signaler/",
        "/bloquer/",
        "/debloquer/",
    ];
    // Son événement seulement : `calendar::events` le vérifie.
    let evenement = chemin
        .strip_prefix("/calendar/events/")
        .and_then(|reste| reste.split_once('/'))
        .is_some_and(|(id, geste)| {
            id.parse::<i64>().is_ok() && matches!(geste, "prive" | "delete")
        });
    // Retirer un accès donné (`messagerie::partage` vérifie à qui il est).
    let acces = [
        ("/messages/api/messages/", "access/remove"),
        ("/messages/acces/files/", "retirer"),
        ("/messages/acces/notes/", "retirer"),
    ]
    .iter()
    .any(|(debut, geste)| {
        chemin
            .strip_prefix(debut)
            .and_then(|reste| reste.split_once('/'))
            .is_some_and(|(id, fin)| id.parse::<i64>().is_ok() && fin == *geste)
    });
    evenement || acces || EXACT.contains(&chemin) || PREFIXES.iter().any(|p| chemin.starts_with(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn l_essai_est_fini_a_la_date_exacte_et_jamais_sans_date() {
        assert!(!termine(true, None, 10));
        assert!(!termine(true, Some(11), 10));
        assert!(termine(true, Some(10), 10));
        assert!(termine(true, Some(1), 10));
        // Paiement fermé : jamais.
        assert!(!termine(false, Some(1), 10));
    }

    #[test]
    fn seules_les_ecritures_du_compte_restent_permises() {
        for ok in [
            "/space",
            "/settings/password",
            "/settings/profil/nom",
            "/settings/profil/couleur",
            "/settings/display/origine",
            "/profil/photo/retirer",
            "/profil/premiere",
            "/settings/sessions/3/revoke",
            "/settings/donnees/supprimer",
            "/settings/reconnexion",
            "/settings/sessions/app/3/revoke",
            "/app/connexion",
            "/calendar/events/3/prive",
            "/calendar/events/3/delete",
            "/messages/api/messages/3/access/remove",
            "/messages/acces/files/3/retirer",
            "/messages/acces/notes/3/retirer",
        ] {
            assert!(ecriture_permise(ok), "{ok}");
        }
        for non in [
            "/notes",
            "/tasks",
            "/settings/spaces",
            "/settings/spaces/3/couleur",
            "/settings/trash/empty",
            "/inviter",
            "/settings/modules/files",
            "/settings/donnees/corbeille",
            "/files/upload",
            "/profil",
            "/profil/autre",
            "/settings/profil/autre",
            "/settings/profile/x",
            "/calendar/events",
            "/calendar/events/3",
            "/calendar/events/3/autre",
            "/calendar/events/x/delete",
            "/messages/api/messages/3/access",
            "/messages/api/messages/3",
            "/messages/api/messages/x/access/remove",
            "/messages/acces/files/3",
        ] {
            assert!(!ecriture_permise(non), "{non}");
        }
    }
}
