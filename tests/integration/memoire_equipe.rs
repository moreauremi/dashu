//! L'onglet « Équipe » de l'outil Mémoire : lecture seule, réservé à
//! l'administrateur. Le VRAI service tourne (voir `memoire_bout_en_bout`) ;
//! l'accès des autres comptes est testé dans `memoire_locataires`.

use crate::common::*;
use crate::memoire_bout_en_bout::demarrer;
use crate::memoire_locataires::{afficher, dashu};
use axum::http::StatusCode;
use serde_json::json;

#[tokio::test]
async fn equipe_montre_la_note_equipe_et_les_erreurs() {
    let reel = demarrer().await;
    reel.outil(
        "ecrire",
        json!({ "slug": "equipe", "type": "project", "description": "L'équipe",
                "body": "# Équipe\n\n| Nom | Poste |\n| --- | --- |\n| Élodie | Dev |\n" }),
    )
    .await;
    reel.outil(
        "ecrire",
        json!({ "slug": "erreurs", "type": "index", "description": "Les erreurs",
                "body": "# Erreurs\n\nNe pas refaire.\n" }),
    )
    .await;
    let app = dashu(&reel, true).await;
    let mut alice = app.logged_in(ALICE).await;
    afficher(&app, &mut alice, ALICE).await;
    let page = alice.get("/memoire/equipe").await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("<table"));
    assert!(page.body.contains("Élodie") && page.body.contains("Ne pas refaire"));
    assert_eq!(
        page.body
            .matches("<details class=\"hist-details\">")
            .count(),
        2
    );
    assert!(page.body.contains(r#"href="/memoire/n/equipe""#));
    assert!(page.body.contains(r#"href="/memoire/n/erreurs""#));
    // L'onglet est allumé.
    assert!(
        page.body
            .contains(r#"href="/memoire/equipe" aria-current="true""#)
    );
    // Aucune route d'écriture.
    let r = alice.post("/memoire/equipe", &[("slug", "x")]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}
