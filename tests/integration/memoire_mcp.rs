//! Les outils `memoire_*` du connecteur MCP de dashu (SPEC, « Étapes 4 à 7 »,
//! étape 6 ; exigences 4, 5, 6, 11, 12). Le VRAI service tourne, aucun faux.

use std::time::Duration;

use crate::common::*;
use crate::mcp::{call, create_token, rpc};
use crate::memoire_bout_en_bout::demarrer;
use crate::memoire_locataires::{CAROL, activer, dashu, locataire_de};
use serde_json::{Value, json};

const OUTILS: [&str; 6] = [
    "memoire_chercher",
    "memoire_lire",
    "memoire_ecrire",
    "memoire_modifier",
    "memoire_archiver",
    "memoire_supprimer",
];
const SECRET_DE_REMI: &str = "NOTE-PRIVEE-DE-REMI";

fn texte(r: &Value) -> String {
    r["content"][0]["text"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

async fn noms(app: &TestApp, token: &str) -> Vec<String> {
    let (_, body) = rpc(app, Some(token), "tools/list", json!({})).await;
    body["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect()
}

async fn ecrire(app: &TestApp, token: &str, slug: &str, corps: &str) -> Value {
    call(
        app,
        token,
        "memoire_ecrire",
        json!({ "slug": slug, "type": "user", "description": "note du compte", "body": corps }),
    )
    .await
}

/// Un compte activé, son jeton personnel.
async fn jeton_de(app: &TestApp, email: &str) -> String {
    let mut client = activer(app, email).await;
    create_token(&mut client, "claude").await
}

#[tokio::test]
async fn chaque_compte_lit_et_ecrit_sa_memoire_par_mcp() {
    let reel = demarrer().await;
    let app = dashu(&reel, true).await;
    let (bob, carol) = (jeton_de(&app, BOB).await, jeton_de(&app, CAROL).await);
    for t in [&bob, &carol] {
        let liste = noms(&app, t).await;
        assert!(
            OUTILS.iter().all(|o| liste.iter().any(|n| n == o)),
            "{liste:?}"
        );
    }

    // Bob écrit puis relit ; la note rendue est encadrée comme donnée.
    let r = ecrire(&app, &bob, "projet", "# Projet\n\nMARQUE-DE-BOB\n").await;
    assert_eq!(r["isError"], false, "{r}");
    let lu = call(&app, &bob, "memoire_lire", json!({ "slugs": ["projet"] })).await;
    assert_eq!(lu["isError"], false, "{lu}");
    let t = texte(&lu);
    assert!(t.contains("MARQUE-DE-BOB"), "{t}");
    assert!(t.contains("<<<note") && t.contains("<<<fin note>>>"), "{t}");
    // La recherche la trouve (le balayage d'index est de fond).
    let mut trouve = String::new();
    for _ in 0..50 {
        trouve = texte(
            &call(
                &app,
                &bob,
                "memoire_chercher",
                json!({ "query": "MARQUE-DE-BOB" }),
            )
            .await,
        );
        if trouve.contains("projet") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(trouve.contains("projet"), "{trouve}");
    assert!(
        trouve.contains("<<<note") && trouve.contains("<<<fin note>>>"),
        "{trouve}"
    );

    // Carol ne voit rien de Bob, même slug, ni par lecture ni par recherche.
    let chez_carol = call(&app, &carol, "memoire_lire", json!({ "slugs": ["projet"] })).await;
    assert!(!texte(&chez_carol).contains("MARQUE-DE-BOB"));
    let cherche = call(
        &app,
        &carol,
        "memoire_chercher",
        json!({ "query": "MARQUE-DE-BOB" }),
    )
    .await;
    assert!(!texte(&cherche).contains("MARQUE-DE-BOB"));

    // archiver passe ; modifier refuse une révision fausse.
    let r = call(&app, &bob, "memoire_archiver", json!({ "slug": "projet" })).await;
    assert_eq!(r["isError"], false, "{r}");
    let r = call(
        &app,
        &bob,
        "memoire_modifier",
        json!({ "slug": "projet", "revision": "0000" }),
    )
    .await;
    assert_eq!(r["isError"], true, "révision fausse refusée : {r}");

    // supprimer : une note archivée seulement, et chez lui seulement.
    ecrire(&app, &bob, "autre", "# Autre\n\nTexte.\n").await;
    let r = call(&app, &bob, "memoire_supprimer", json!({ "slug": "autre" })).await;
    assert_eq!(r["isError"], true, "non archivée : {r}");
    let r = call(&app, &bob, "memoire_supprimer", json!({ "slug": "projet" })).await;
    assert_eq!(r["isError"], false, "archivée : {r}");
    let r = call(&app, &bob, "memoire_lire", json!({ "slugs": ["projet"] })).await;
    assert!(texte(&r).contains("Inconnue : projet"), "supprimée : {r}");
}

#[tokio::test]
async fn un_argument_locataire_force_est_sans_effet() {
    let reel = demarrer().await;
    let app = dashu(&reel, true).await;
    let (bob, carol) = (jeton_de(&app, BOB).await, jeton_de(&app, CAROL).await);
    ecrire(&app, &carol, "projet", "# Projet\n\nMARQUE-DE-CAROL\n").await;
    let c = locataire_de(&app, CAROL).await.unwrap();
    for forge in [c.as_str(), "principal"] {
        for outil in ["memoire_lire", "memoire_chercher"] {
            let args = if outil == "memoire_lire" {
                json!({ "slugs": ["projet", "profil-remi"], "locataire": forge })
            } else {
                json!({ "query": "MARQUE-DE-CAROL", "locataire": forge })
            };
            let r = call(&app, &bob, outil, args).await;
            let t = texte(&r);
            assert!(
                !t.contains("MARQUE-DE-CAROL") && !t.contains(SECRET_DE_REMI),
                "{outil} {forge} : {t}"
            );
        }
        // Une écriture forgée atterrit chez Bob, pas chez la cible.
        let r = call(
            &app,
            &bob,
            "memoire_ecrire",
            json!({ "slug": format!("intrus-{forge}"), "type": "user", "description": "d", "body": "# I\n", "locataire": forge }),
        )
        .await;
        assert_eq!(r["isError"], false, "{r}");
    }
    for slug in [format!("intrus-{c}"), "intrus-principal".to_string()] {
        let chez_carol = call(&app, &carol, "memoire_lire", json!({ "slugs": [&slug] })).await;
        assert!(!texte(&chez_carol).contains("# I"), "{chez_carol}");
        let chez_bob = call(&app, &bob, "memoire_lire", json!({ "slugs": [&slug] })).await;
        assert!(texte(&chez_bob).contains("# I"), "{chez_bob}");
    }
    let chez_remi = reel
        .outil("lire", json!({ "slugs": ["intrus-principal"] }))
        .await;
    assert!(!chez_remi.contains("# I"), "{chez_remi}");
}

#[tokio::test]
async fn l_administrateur_n_a_que_son_locataire_par_mcp() {
    let reel = demarrer().await;
    let app = dashu(&reel, true).await;
    let alice = jeton_de(&app, ALICE).await;
    // La note de Rémi (principal) n'est ni lisible ni cherchable par cette voie.
    let r = call(
        &app,
        &alice,
        "memoire_lire",
        json!({ "slugs": ["profil-remi"] }),
    )
    .await;
    assert!(!texte(&r).contains(SECRET_DE_REMI), "{r}");
    let r = call(
        &app,
        &alice,
        "memoire_chercher",
        json!({ "query": SECRET_DE_REMI }),
    )
    .await;
    assert!(!texte(&r).contains("profil-remi"), "{r}");
    // Son écriture va chez son locataire : `principal` n'en sait rien.
    let r = ecrire(&app, &alice, "mienne", "# Mienne\n").await;
    assert_eq!(r["isError"], false, "{r}");
    let id = locataire_de(&app, ALICE)
        .await
        .expect("locataire de l'administratrice");
    assert_ne!(id, "principal");
    assert!(
        !reel
            .outil("lire", json!({ "slugs": ["mienne"] }))
            .await
            .contains("# Mienne")
    );
}

#[tokio::test]
async fn outil_coupe_ou_service_absent_rien_n_est_liste_ni_appele() {
    let reel = demarrer().await;
    // Sans MEMOIRE_TOKEN_SERVICE, même l'administratrice autorisée n'a rien.
    let app = dashu(&reel, false).await;
    let mut alice = app.logged_in(ALICE).await;
    let t = create_token(&mut alice, "claude").await;
    let liste = noms(&app, &t).await;
    assert!(
        !liste.iter().any(|n| n.starts_with("memoire_")),
        "{liste:?}"
    );
    let r = call(
        &app,
        &t,
        "memoire_lire",
        json!({ "slugs": ["profil-remi"] }),
    )
    .await;
    assert_eq!(r["isError"], true, "{r}");
    assert!(!texte(&r).contains(SECRET_DE_REMI));
    assert_eq!(locataire_de(&app, ALICE).await, None);

    // Avec le service : un compte qui n'a pas activé l'outil, ou qui le coupe.
    let reel = demarrer().await;
    let app = dashu(&reel, true).await;
    let mut bob = app.logged_in(BOB).await;
    let t = create_token(&mut bob, "claude").await;
    assert!(
        !noms(&app, &t)
            .await
            .iter()
            .any(|n| n.starts_with("memoire_"))
    );
    let r = ecrire(&app, &t, "x", "# X\n").await;
    assert_eq!(r["isError"], true, "{r}");
    assert_eq!(
        locataire_de(&app, BOB).await,
        None,
        "aucune requête vers le service"
    );
    let r = bob
        .post("/settings/modules/memoire", &[("actif", "1")])
        .await;
    assert!(r.status.is_redirection(), "{}", r.body);
    assert!(noms(&app, &t).await.iter().any(|n| n == "memoire_lire"));
    bob.post("/settings/modules/memoire", &[]).await;
    assert!(
        !noms(&app, &t)
            .await
            .iter()
            .any(|n| n.starts_with("memoire_"))
    );
    let r = call(&app, &t, "memoire_chercher", json!({ "query": "x" })).await;
    assert_eq!(r["isError"], true, "{r}");
}

#[tokio::test]
async fn un_secret_est_refuse_et_les_limites_remontent_en_erreur() {
    let reel = demarrer().await;
    let app = dashu(&reel, true).await;
    let bob = jeton_de(&app, BOB).await;
    let r = ecrire(&app, &bob, "cle", "# Clé\n\nmem_0123456789abcdef0123\n").await;
    assert_eq!(r["isError"], true, "{r}");
    assert!(
        !texte(&call(&app, &bob, "memoire_lire", json!({ "slugs": ["cle"] })).await)
            .contains("mem_0123")
    );
    // 10 écritures par minute : la onzième revient en erreur avec le message du service.
    let mut refus = None;
    for n in 0..12 {
        let r = ecrire(&app, &bob, &format!("n{n}"), "# N\n").await;
        if r["isError"] == true {
            refus = Some(texte(&r));
            break;
        }
    }
    let refus = refus.expect("limite atteinte");
    assert!(refus.contains("trop d'appels"), "{refus}");
}
