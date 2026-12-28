//! Les mentions « @ » de Messages (src/messagerie/mentions.rs, `notifier`) :
//! une personne nommée est prévenue même si elle a coupé la conversation, dans
//! la limite prévue ; le reste de la règle de notification ne change pas. La
//! table des noms reconnus (`tests/mentions.json`) se joue dans
//! `mentions::tests`.

use std::time::Duration;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::{Device, Got, TestApp, device, fake_service, subscription};
use crate::messagerie::{API, corps, dire, ecoles, envoyer, groupe, ouvrir, repondre};
use crate::organisations::{A1, A2, A3, ADMIN_A, B1};

/// Le nom donné par `ecoles()` : « Prénom Test ».
const BRUNO: &str = "Bruno Test";
const EMILE: &str = "Emile Test";

/// Un compte qui reçoit les notifications, au chemin `/<nom>` du faux service.
struct Abonne {
    nom: &'static str,
    appareil: Device,
}

async fn abonner(app: &TestApp, origine: &str, email: &str, nom: &'static str) -> Abonne {
    let appareil = device();
    let mut client = ouvrir(app, email).await;
    let r = client
        .post_json(
            "/settings/notifications/abonnement",
            &subscription(&format!("{origine}/{nom}"), &appareil),
        )
        .await;
    assert!(r.status.is_success(), "{} {}", r.status, r.body);
    Abonne { nom, appareil }
}

impl Abonne {
    /// Les textes reçus (le premier est lu ; les suivants, comptés).
    fn recus(&mut self, recus: &Got, depuis: usize) -> (usize, Option<Value>) {
        let envois: Vec<_> = recus
            .lock()
            .unwrap()
            .iter()
            .skip(depuis)
            .filter(|e| e.0 == format!("/{}", self.nom))
            .cloned()
            .collect();
        let premier = envois
            .first()
            .map(|e| crate::common::decrypt(&mut self.appareil, &e.2));
        (envois.len(), premier)
    }
}

async fn couper(client: &mut crate::common::Client, conversation: i64) {
    let r = client
        .post_json(
            &format!("{API}/conversations/{conversation}/mute"),
            &json!({ "muted": true }),
        )
        .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
}

/// Ce qui est déjà arrivé (les invitations du groupe) ne compte pas : le repère
/// est pris une fois les invitations parties.
async fn repere(recus: &Got) -> usize {
    tokio::time::sleep(Duration::from_secs(1)).await;
    recus.lock().unwrap().len()
}

/// Attend le délai de `notifier` et la fin des envois.
async fn attendre() {
    tokio::time::sleep(Duration::from_secs(5)).await;
}

/// Aline, Bruno et Emile dans un groupe où tous ont répondu.
async fn trio(app: &TestApp) -> (crate::common::Client, crate::common::Client, i64) {
    let mut aline = ouvrir(app, A1).await;
    let mut bruno = ouvrir(app, A2).await;
    let mut emile = ouvrir(app, A3).await;
    let g = groupe(app, &mut aline, "Voyage", &[A2, A3]).await;
    repondre(&mut bruno, g, true).await;
    repondre(&mut emile, g, true).await;
    (aline, bruno, g)
}

#[tokio::test]
async fn une_personne_nommee_est_prevenue_meme_si_elle_a_coupe_la_conversation() {
    let app = ecoles().await;
    let (origine, recus) = fake_service(&app).await;
    let mut bruno_abonne = abonner(&app, &origine, A2, "bruno").await;
    let mut emile_abonne = abonner(&app, &origine, A3, "emile").await;
    let mut zoe_abonne = abonner(&app, &origine, B1, "zoe").await;
    let (mut aline, mut bruno, g) = trio(&app).await;
    couper(&mut bruno, g).await;
    let depart = repere(&recus).await;

    dire(&mut aline, g, "vous venez ?").await;
    dire(&mut aline, g, &format!("@{BRUNO} réponds-moi")).await;
    // Un nom inconnu, un compte d'une autre école et un nom mal écrit : même
    // réponse de l'envoi, personne n'est prévenu.
    let mut formes = Vec::new();
    for (i, texte) in ["@Zoe Test ?", "@Zorro Inconnu ?", "@bruno test ?"]
        .iter()
        .enumerate()
    {
        let r = envoyer(&mut aline, g, texte, &format!("inconnu-{i:04}")).await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.body);
        let mut forme = corps(&r);
        let objet = forme.as_object_mut().unwrap();
        for libre in ["id", "key", "at", "text"] {
            objet.remove(libre);
        }
        formes.push(forme);
    }
    assert!(formes.iter().all(|f| *f == formes[0]), "{formes:?}");
    attendre().await;

    // Bruno (coupé) : une seule, la mention, sans le texte ni le nom du groupe.
    let (n, charge) = bruno_abonne.recus(&recus, depart);
    assert_eq!(n, 1, "une mention, rien d'autre");
    let charge = charge.unwrap().to_string();
    assert!(
        charge.contains("Aline Test a cité ton nom dans un groupe"),
        "{charge}"
    );
    assert!(charge.contains(&format!("/messages/{g}")));
    assert!(
        !charge.contains("réponds") && !charge.contains("Voyage"),
        "{charge}"
    );
    // Emile (pas coupé) : la règle d'avant, une par minute.
    let (n, charge) = emile_abonne.recus(&recus, depart);
    assert_eq!(n, 1);
    assert!(
        charge
            .unwrap()
            .to_string()
            .contains("a écrit dans un groupe")
    );
    assert_eq!(zoe_abonne.recus(&recus, depart).0, 0);
}

#[tokio::test]
async fn tous_ne_passe_pas_outre_une_conversation_coupee() {
    let app = ecoles().await;
    let (origine, recus) = fake_service(&app).await;
    let mut bruno_abonne = abonner(&app, &origine, A2, "bruno").await;
    let mut emile_abonne = abonner(&app, &origine, A3, "emile").await;
    let (mut aline, mut bruno, g) = trio(&app).await;
    couper(&mut bruno, g).await;
    let depart = repere(&recus).await;
    dire(&mut aline, g, "@tous à table").await;
    attendre().await;
    assert_eq!(bruno_abonne.recus(&recus, depart).0, 0);
    let (n, charge) = emile_abonne.recus(&recus, depart);
    assert_eq!(n, 1);
    assert!(
        charge
            .unwrap()
            .to_string()
            .contains("s'adresse à tout un groupe")
    );
}

#[tokio::test]
async fn la_quatrieme_mention_est_muette() {
    let app = ecoles().await;
    let (origine, recus) = fake_service(&app).await;
    let mut bruno_abonne = abonner(&app, &origine, A2, "bruno").await;
    let (mut aline, mut bruno, g) = trio(&app).await;
    couper(&mut bruno, g).await;
    let depart = repere(&recus).await;
    for i in 1..=4 {
        dire(&mut aline, g, &format!("@{BRUNO} numéro {i}")).await;
    }
    attendre().await;
    assert_eq!(
        bruno_abonne.recus(&recus, depart).0,
        3,
        "3 d'un coup, puis plus"
    );
}

#[tokio::test]
async fn bloque_suspendu_ou_tout_coupe_ne_recoit_pas_la_mention() {
    let app = ecoles().await;
    let (origine, recus) = fake_service(&app).await;
    let mut bruno_abonne = abonner(&app, &origine, A2, "bruno").await;
    let mut emile_abonne = abonner(&app, &origine, A3, "emile").await;
    let mut helene_abonnee = abonner(&app, &origine, ADMIN_A, "helene").await;
    let mut aline = ouvrir(&app, A1).await;
    let mut bruno = ouvrir(&app, A2).await;
    let mut emile = ouvrir(&app, A3).await;
    let mut helene = ouvrir(&app, ADMIN_A).await;
    let g = groupe(&app, &mut aline, "Voyage", &[A2, A3, ADMIN_A]).await;
    for membre in [&mut bruno, &mut emile, &mut helene] {
        repondre(membre, g, true).await;
        couper(membre, g).await;
    }
    // Bruno bloque Aline ; Emile est suspendu ; Hélène a coupé toutes ses
    // notifications de messages.
    let id_aline = app.user_id(A1).await;
    let r = bruno.post(&format!("/bloquer/{id_aline}"), &[]).await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    sqlx::query("UPDATE users SET suspended_at = 1 WHERE email = ?")
        .bind(A3)
        .execute(&app.state.db)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET notify_messages = 0 WHERE email = ?")
        .bind(ADMIN_A)
        .execute(&app.state.db)
        .await
        .unwrap();
    let depart = repere(&recus).await;
    dire(
        &mut aline,
        g,
        &format!("@{BRUNO} @{EMILE} @Helene Test, vous venez ?"),
    )
    .await;
    attendre().await;
    for abonne in [&mut bruno_abonne, &mut emile_abonne, &mut helene_abonnee] {
        assert_eq!(abonne.recus(&recus, depart).0, 0, "{}", abonne.nom);
    }
}

#[tokio::test]
async fn invite_ou_parti_ne_recoit_pas_la_mention_et_un_message_modifie_ne_previent_pas() {
    let app = ecoles().await;
    let (origine, recus) = fake_service(&app).await;
    let mut bruno_abonne = abonner(&app, &origine, A2, "bruno").await;
    let mut emile_abonne = abonner(&app, &origine, A3, "emile").await;
    let mut helene_abonnee = abonner(&app, &origine, ADMIN_A, "helene").await;
    let mut aline = ouvrir(&app, A1).await;
    let mut emile = ouvrir(&app, A3).await;
    let mut helene = ouvrir(&app, ADMIN_A).await;
    let g = groupe(&app, &mut aline, "Voyage", &[A2, A3, ADMIN_A]).await;
    // Bruno n'a pas répondu à l'invitation ; Emile a rejoint puis il est parti ;
    // Hélène a coupé la conversation.
    repondre(&mut emile, g, true).await;
    repondre(&mut helene, g, true).await;
    couper(&mut helene, g).await;
    let r = emile
        .post_json(&format!("{API}/conversations/{g}/leave"), &json!(null))
        .await;
    assert!(r.status.is_success(), "{} {}", r.status, r.body);
    let depart = repere(&recus).await;
    let a_modifier = dire(&mut aline, g, "bonjour").await;
    // Un message modifié pour y ajouter un nom ne prévient personne.
    let r = aline
        .json(
            Method::PATCH,
            &format!("{API}/messages/{a_modifier}"),
            &json!({ "text": format!("@Helene Test et @{BRUNO}") }),
        )
        .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    // Nommés par un nouveau message : l'invité et le parti n'ont toujours rien.
    dire(&mut aline, g, &format!("@{BRUNO} et @{EMILE}")).await;
    attendre().await;
    for abonne in [&mut bruno_abonne, &mut emile_abonne] {
        assert_eq!(abonne.recus(&recus, depart).0, 0, "{}", abonne.nom);
    }
    // Hélène, coupée : la seule mention est celle du dernier message, qui ne la nomme pas.
    assert_eq!(helene_abonnee.recus(&recus, depart).0, 0);
}
