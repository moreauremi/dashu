//! Limite de descripteurs de fichiers ouverts du serveur.
//!
//! Chaque connexion, chaque canal en direct, chaque fichier servi et chaque
//! connexion SQLite prend un descripteur. Sous systemd, un service reçoit
//! 1024 descripteurs (limite souple) tant que son unité ne dit rien, alors que
//! la limite dure est bien plus haute : au démarrage, le serveur relève lui-même
//! la souple jusqu'à la dure, plafonnée. Cela vaut aussi pour les installations
//! dont l'unité n'a pas `LimitNOFILE` (`dashu-update` ne remplace que le binaire).
//!
//! Seul `dashu serve` appelle [`relever`] : la limite se transmet aux processus
//! lancés ensuite, mais le serveur ne lance que `df` ; les conversions et le
//! téléchargeur sont des services à part, avec leur propre limite.

use libc::rlim_t;

/// Plafond de la limite souple, quelle que soit la limite dure.
const PLAFOND: rlim_t = 65_536;

/// Valeur à donner à la limite souple : la dure, plafonnée. `None` si la souple
/// y est déjà (ou plus haut) : il n'y a rien à changer.
fn limite_visee(souple: rlim_t, dure: rlim_t) -> Option<rlim_t> {
    let cible = dure.min(PLAFOND);
    (cible > souple).then_some(cible)
}

/// Relève la limite souple de descripteurs et journalise le résultat en une
/// ligne. Un échec est journalisé et n'empêche jamais le démarrage.
pub fn relever() {
    let mut limite = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: `limite` est une structure valide que getrlimit remplit.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limite) } != 0 {
        tracing::warn!(
            "descripteurs : limite illisible ({})",
            std::io::Error::last_os_error()
        );
        return;
    }
    if let Some(cible) = limite_visee(limite.rlim_cur, limite.rlim_max) {
        let nouvelle = libc::rlimit {
            rlim_cur: cible,
            rlim_max: limite.rlim_max,
        };
        // SAFETY: `nouvelle` est une structure valide, seulement lue par setrlimit.
        if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &nouvelle) } == 0 {
            limite.rlim_cur = cible;
        } else {
            tracing::warn!(
                "descripteurs : limite non relevée ({})",
                std::io::Error::last_os_error()
            );
        }
    }
    tracing::info!(
        souple = limite.rlim_cur,
        dure = limite.rlim_max,
        "descripteurs : limite en place"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_souple_monte_jusqu_a_la_dure_sous_le_plafond() {
        assert_eq!(limite_visee(1024, 4096), Some(4096));
    }

    #[test]
    fn la_dure_trop_haute_est_plafonnee() {
        assert_eq!(limite_visee(1024, 524_288), Some(PLAFOND));
        assert_eq!(limite_visee(1024, rlim_t::MAX), Some(PLAFOND));
    }

    #[test]
    fn rien_a_changer_si_la_souple_y_est_deja() {
        assert_eq!(limite_visee(4096, 4096), None);
        assert_eq!(limite_visee(PLAFOND, 524_288), None);
        assert_eq!(limite_visee(200_000, 524_288), None);
        assert_eq!(limite_visee(1024, 1024), None);
    }
}
