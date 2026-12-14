//! La recherche par le sens : la question devient un vecteur (préfixe
//! `query: `), comparé par cosinus à tous les vecteurs calculés d'une source
//! (parcours complet, révision courante du modèle) ; chaque note ou run
//! prend le score de son meilleur morceau. Le classement obtenu se fusionne
//! avec celui des mots par RRF (*reciprocal rank fusion*).
//!
//! Jamais d'échec : sans encodeur chargé, sans vecteur ou sur une erreur,
//! le classement par le sens est vide et la recherche reste celle des mots.

use std::collections::HashMap;

use anyhow::Context;
use sqlx::SqlitePool;

use super::cosinus;
use super::fond::EncodeurPartage;
use super::stockage::{self, Calcule, depuis_blob};

/// La constante de RRF : un rang `r` (à partir de 1) vaut `1 / (K + r)`.
pub const RRF_K: f64 = 60.0;

/// Fusion RRF de plusieurs classements (identifiants, du meilleur au
/// moins bon) : chaque identifiant reçoit la somme de `1 / (RRF_K + rang)`
/// sur les classements où il paraît. À score égal, l'ordre de première
/// apparition (le premier classement d'abord).
pub fn rrf(classements: &[&[i64]]) -> Vec<i64> {
    let mut ordre = Vec::new();
    let mut scores: HashMap<i64, f64> = HashMap::new();
    for classement in classements {
        for (rang, &id) in classement.iter().enumerate() {
            *scores.entry(id).or_insert_with(|| {
                ordre.push(id);
                0.0
            }) += 1.0 / (RRF_K + rang as f64 + 1.0);
        }
    }
    // Tri stable : les ex-aequo gardent l'ordre de première apparition.
    ordre.sort_by(|a, b| scores[b].total_cmp(&scores[a]));
    ordre
}

/// Classe les références par leur meilleur morceau (cosinus avec
/// `question`), de la plus proche à la plus lointaine ; à égalité, la plus
/// petite référence d'abord. Rend (référence, id du meilleur morceau). Un
/// vecteur d'une autre dimension que la question est ignoré.
pub fn classer(question: &[f32], morceaux: &[Calcule]) -> Vec<(i64, i64)> {
    let mut meilleurs: HashMap<i64, (f32, i64)> = HashMap::new();
    for (id, reference, blob) in morceaux {
        let Some(v) = depuis_blob(blob, question.len()) else {
            continue;
        };
        let score = cosinus(question, &v);
        let entree = meilleurs.entry(*reference).or_insert((score, *id));
        if score > entree.0 {
            *entree = (score, *id);
        }
    }
    let mut out: Vec<(i64, f32, i64)> = meilleurs
        .into_iter()
        .map(|(r, (score, id))| (r, score, id))
        .collect();
    out.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    out.into_iter().map(|(r, _, id)| (r, id)).collect()
}

/// Le classement par le sens de `question` parmi les morceaux de `source`
/// (`stockage::NOTE` ou `stockage::RUN`). Vide sans encodeur, sans vecteur
/// du modèle courant ou sur une erreur (dite au journal).
pub async fn par_le_sens(
    pool: &SqlitePool,
    encodeur: Option<&(EncodeurPartage, String)>,
    source: &str,
    question: &str,
) -> Vec<(i64, i64)> {
    let Some((enc, revision)) = encodeur.cloned() else {
        return Vec::new();
    };
    match calculer(pool, enc, &revision, source, question).await {
        Ok(classement) => classement,
        Err(error) => {
            tracing::warn!("recherche par le sens impossible, repli sur les mots : {error:#}");
            Vec::new()
        }
    }
}

async fn calculer(
    pool: &SqlitePool,
    enc: EncodeurPartage,
    revision: &str,
    source: &str,
    question: &str,
) -> anyhow::Result<Vec<(i64, i64)>> {
    let morceaux = stockage::calcules(pool, source, revision).await?;
    if morceaux.is_empty() {
        return Ok(Vec::new());
    }
    let question = format!("query: {question}");
    // Encodage et parcours : du calcul, hors du fil async.
    tokio::task::spawn_blocking(move || {
        let q = enc
            .encoder(&[&question])?
            .pop()
            .context("l'encodeur n'a rendu aucun vecteur")?;
        Ok(classer(&q, &morceaux))
    })
    .await?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memoire::vecteurs::stockage::vers_blob;

    #[test]
    fn rrf_calcule_a_la_main() {
        // 1 : 1/61 + 1/63 = 0,032266 ; 3 : 1/63 + 1/62 = 0,032002 ;
        // 4 : 1/61 = 0,016393 ; 2 : 1/62 = 0,016129.
        assert_eq!(rrf(&[&[1, 2, 3], &[4, 3, 1]]), vec![1, 3, 4, 2]);
        // Ex-aequo : l'ordre de première apparition.
        assert_eq!(rrf(&[&[5], &[6]]), vec![5, 6]);
        assert_eq!(rrf(&[&[7, 8], &[]]), vec![7, 8]);
        assert!(rrf(&[&[], &[]]).is_empty());
    }

    #[test]
    fn classer_garde_le_meilleur_morceau() {
        let q = [1.0, 0.0];
        let morceaux = vec![
            (10, 1, vers_blob(&[0.0, 1.0])),
            (11, 1, vers_blob(&[0.8, 0.6])),
            (12, 2, vers_blob(&[0.6, 0.8])),
            (13, 3, vers_blob(&[0.8, 0.6])),
            // Mauvaise dimension : ignoré.
            (14, 4, vers_blob(&[1.0, 0.0, 0.0])),
        ];
        // 1 et 3 à égalité (0,8) : la plus petite référence d'abord.
        assert_eq!(classer(&q, &morceaux), vec![(1, 11), (3, 13), (2, 12)]);
        assert!(classer(&q, &[]).is_empty());
    }
}
