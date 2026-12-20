//! « Mon école » : la page de l'administrateur d'une école (spec v3, O1, G10,
//! C11), en lecture seule.
//!
//! Elle ne parle que de l'école de l'administrateur, lue sur la ligne du compte
//! que `Ctx` recharge à chaque requête (jamais l'adresse ni un formulaire), et
//! ne rend que des nombres et des dates : ni adresse, ni nom d'élève (G23).
//! Pour tout autre compte, 404 (pas 403 : la page n'existe pas pour lui).

use askama::Template;
use axum::extract::State;
use axum::response::Response;

use crate::AppState;
use crate::auth::session::{Ctx, Shell};
use crate::web::{self, AppError, AppResult};

/// Sous ce nombre de comptes, aucun total d'activité n'est donné (C11).
const COHORTE_MINIMUM: i64 = 5;
/// Jours sans connexion après lesquels un compte compte comme inactif.
const INACTIF_JOURS: i64 = 30;
/// Les totaux d'activité sont arrondis à ce pas (C11).
const PAS: i64 = 5;

/// Garde de la page : l'organisation de l'administrateur d'école, sinon 404.
/// `org_admin` ne va jamais sans organisation (spec v3, O1) : sans elle, 404 aussi.
pub fn require_org_admin(ctx: &Ctx) -> AppResult<i64> {
    match ctx.user.organisation_id {
        Some(id) if ctx.user.org_admin => Ok(id),
        _ => Err(AppError::NotFound),
    }
}

/// Le nombre à montrer pour `n` comptes parmi `cohorte` (C11) : rien sous
/// [`COHORTE_MINIMUM`] comptes, rien si personne ou tous sont concernés, sinon
/// arrondi à [`PAS`] (et rien si l'arrondi retombe sur 0 ou sur tous).
pub fn masquer(n: i64, cohorte: i64) -> Option<i64> {
    if cohorte < COHORTE_MINIMUM || n <= 0 || n >= cohorte {
        return None;
    }
    let arrondi = (n + PAS / 2) / PAS * PAS;
    (0 < arrondi && arrondi < cohorte).then_some(arrondi)
}

/// Le lien d'inscription actif : seule son empreinte est gardée, son adresse
/// n'est donc pas relisible ici (elle se redonne par la console).
struct LienActif {
    jusqu_au: String,
    inscrits: i64,
    par_jour: i64,
}

#[derive(Template)]
#[template(path = "ecole/page.html")]
struct EcolePage {
    shell: Shell,
    nom: String,
    pris: i64,
    max: i64,
    microsoft: bool,
    microsoft_seul: bool,
    comptes_microsoft: i64,
    liens: Vec<LienActif>,
    /// Comptes ouverts depuis [`INACTIF_JOURS`] jours ou plus.
    anciens: i64,
    inactifs: Option<i64>,
    inactif_jours: i64,
}

/// `GET /ecole`
pub async fn page(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let ecole = require_org_admin(&ctx)?;
    let now = crate::time::now();
    let limite = now - INACTIF_JOURS * 86_400;
    let (pris, max) = crate::organisations::places(&state.db, ecole).await?;
    let (nom, microsoft, microsoft_seul): (String, bool, bool) = sqlx::query_as(
        "SELECT nom, entra_tid IS NOT NULL, microsoft_seul FROM organisations WHERE id = ?",
    )
    .bind(ecole)
    .fetch_one(&state.db)
    .await?;
    let (comptes_microsoft, anciens, sans_activite): (i64, i64, i64) = sqlx::query_as(
        "SELECT coalesce(sum(entra_oid IS NOT NULL), 0),
                coalesce(sum(created_at <= ?1), 0),
                coalesce(sum(created_at <= ?1 AND NOT EXISTS
                    (SELECT 1 FROM activite_jour a WHERE a.user_id = u.id AND a.jour >= ?1 / 86400)), 0)
           FROM users u WHERE u.organisation_id = ?2",
    )
    .bind(limite)
    .bind(ecole)
    .fetch_one(&state.db)
    .await?;
    let rows: Vec<(i64, i64, i64)> = sqlx::query_as(
        "SELECT l.expires_at, l.max_par_jour,
                (SELECT count(*) FROM email_tokens t WHERE t.lien_id = l.id AND t.used_at IS NOT NULL)
           FROM organisation_liens l
          WHERE l.organisation_id = ? AND l.revoked_at IS NULL AND l.expires_at > ?
          ORDER BY l.id",
    )
    .bind(ecole)
    .bind(now)
    .fetch_all(&state.db)
    .await?;
    let liens = rows
        .into_iter()
        .map(|(fin, par_jour, inscrits)| LienActif {
            jusqu_au: crate::time::date_long(crate::time::paris_date(fin)),
            inscrits,
            par_jour,
        })
        .collect();
    Ok(web::html(EcolePage {
        nom,
        pris,
        max,
        microsoft,
        microsoft_seul,
        comptes_microsoft,
        liens,
        anciens,
        inactifs: masquer(sans_activite, anciens),
        inactif_jours: INACTIF_JOURS,
        shell: ctx.shell("settings").await?,
    }))
}

#[cfg(test)]
mod tests {
    use super::masquer;

    #[test]
    fn le_masquage_suit_c11() {
        // Sous 5 comptes : rien.
        assert_eq!(masquer(2, 4), None);
        // Personne ou tous : rien.
        assert_eq!(masquer(0, 40), None);
        assert_eq!(masquer(40, 40), None);
        // Arrondi à 5, jamais 0 ni tous.
        assert_eq!(masquer(37, 100), Some(35));
        assert_eq!(masquer(38, 100), Some(40));
        assert_eq!(masquer(1, 100), None);
        assert_eq!(masquer(2, 100), None);
        assert_eq!(masquer(3, 100), Some(5));
        assert_eq!(masquer(4, 6), Some(5));
        assert_eq!(masquer(5, 6), Some(5));
        assert_eq!(masquer(6, 6), None);
    }
}
