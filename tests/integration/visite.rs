//! Premier écran d'un compte neuf : « Pour commencer », l'invitation en haut de
//! l'Accueil, l'espace Entreprise proposé, et la visite guidée relancée depuis
//! l'Aide (SPEC, « dashu — Premier écran »).

use crate::common::{ALICE, BOB, Client, TestApp};
use crate::organisations::{A1, deux_ecoles};
use axum::http::StatusCode;

const BLOC: &str = "id=\"depart-titre\"";
const AGENDA: &str = "Ajoute ton agenda";
const NOTE: &str = "Écris ta première note";
const GROUPE: &str = "Travaille à plusieurs";
const INVITATION: &str = "class=\"invite\"";
const ENTREPRISE: &str = "Ajoute l'espace Entreprise et le journal.";
const JOURNAL: &str = "Allume le journal";

async fn vue_le(app: &TestApp, email: &str) -> Option<i64> {
    sqlx::query_scalar("SELECT visite_vue_le FROM users WHERE email = ?")
        .bind(email)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Les étapes du bloc, dans l'ordre, « Ton compte est prêt » compris.
fn etapes(page: &str) -> Vec<&str> {
    let bloc = page.split_once(BLOC).map_or("", |(_, reste)| reste);
    let bloc = bloc.split("</section>").next().unwrap_or_default();
    let titres = bloc.split("<h3>").skip(1);
    titres.filter_map(|t| t.split("</h3>").next()).collect()
}

async fn accueil(client: &mut Client) -> String {
    client.get("/").await.body
}

/// Une invitation d'Alice (« École ») à Bob, posée en base. Rend son numéro.
async fn inviter_bob(app: &TestApp) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO space_invitations (space_id, user_id, invited_by, created_at)
         VALUES (?, ?, ?, 0) RETURNING id",
    )
    .bind(app.space_id(ALICE, "ecole").await)
    .bind(app.user_id(BOB).await)
    .bind(app.user_id(ALICE).await)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

/// Les espaces que ce compte possède, dans l'ordre.
async fn espaces(app: &TestApp, email: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT s.slug FROM spaces s JOIN users u ON u.id = s.user_id
         WHERE u.email = ? AND s.trash_of IS NULL ORDER BY s.position",
    )
    .bind(email)
    .fetch_all(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn chaque_etape_disparait_une_fois_faite() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let page = accueil(&mut alice).await;
    // Sans école : écrire d'abord ; l'agenda, qui demande un lien, à la fin.
    assert_eq!(etapes(&page), ["Ton compte est prêt", NOTE, GROUPE, AGENDA]);
    assert!(page.contains("et tes rendez-vous arrivent") && !page.contains("tes cours ou"));
    // Un compte personnel garde ses trois espaces de départ.
    assert!(!page.contains("En alternance"));
    assert_eq!(espaces(&app, ALICE).await, ["perso", "ecole", "entreprise"]);

    alice.post("/notes", &[]).await;
    let page = accueil(&mut alice).await;
    assert!(!page.contains(NOTE) && page.contains(AGENDA) && page.contains(GROUPE));

    sqlx::query(
        "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at)
         VALUES (?, ?, 'Cours', 'https://exemple.test/agenda.ics', 0)",
    )
    .bind(app.user_id(ALICE).await)
    .bind(app.space_id(ALICE, "ecole").await)
    .execute(&app.state.db)
    .await
    .unwrap();
    let page = accueil(&mut alice).await;
    assert_eq!(etapes(&page), ["Ton compte est prêt", GROUPE]);

    // Des cours, aucun rappel : le bloc reste pour le proposer, éteint.
    inviter_bob(&app).await;
    let page = accueil(&mut alice).await;
    assert_eq!(etapes(&page), ["Ton compte est prêt"]);
    assert!(page.contains("data-rappel data-key=") && page.contains("data-actif=\"false\""));

    // Tout est fait : le bloc part, sans que personne l'ait fermé.
    sqlx::query("UPDATE users SET remind_courses = 10 WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert!(!accueil(&mut alice).await.contains(BLOC));
    assert_eq!(vue_le(&app, ALICE).await, None);
}

#[tokio::test]
async fn ferme_a_la_main_le_bloc_ne_revient_pas() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ferme = alice.post("/visite", &[]).await;
    assert_eq!(ferme.status, StatusCode::SEE_OTHER);
    assert_eq!(ferme.location(), "/");
    assert!(!accueil(&mut alice).await.contains(BLOC));
    let mut encore = app.logged_in(ALICE).await;
    assert!(!accueil(&mut encore).await.contains(BLOC));

    // Propre à chaque compte, et la date d'origine est gardée.
    let mut bob = app.logged_in(BOB).await;
    assert!(accueil(&mut bob).await.contains(BLOC));
    sqlx::query("UPDATE users SET visite_vue_le = 42 WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    alice.post("/visite", &[]).await;
    assert_eq!(vue_le(&app, ALICE).await, Some(42));
}

#[tokio::test]
async fn sans_jeton_csrf_ou_sans_connexion_rien_n_est_marque() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let response = alice.post_without_csrf("/visite", &[]).await;
    assert_eq!(response.status, StatusCode::FORBIDDEN);
    app.client().post("/visite", &[]).await;
    assert_eq!(vue_le(&app, ALICE).await, None);
}

/// La visite ne part plus seule ; l'Aide la relance, même le bloc fermé.
#[tokio::test]
async fn la_visite_ne_part_que_depuis_l_aide() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    assert!(!accueil(&mut alice).await.contains("data-tour"));
    assert!(
        !alice
            .get("/files?type=notes")
            .await
            .body
            .contains("data-tour")
    );

    let aide = alice.get("/aide").await.body;
    assert!(aide.contains("href=\"/?visite=1\""));
    alice.post("/visite", &[]).await;
    let page = alice.get("/?visite=1").await.body;
    assert!(page.contains("data-tour"));
    // Le balisage de la bulle : dialogue modal relié à son titre et son texte.
    assert!(page.contains("role=\"dialog\" aria-modal=\"true\""));
    assert!(!alice.get("/?visite=10").await.body.contains("data-tour"));

    // « Espace du moment » renvoie l'ouverture ailleurs, sauf pour la visite.
    let ecole = app.space_id(ALICE, "ecole").await;
    sqlx::query("UPDATE users SET moment_space = ? WHERE email = ?")
        .bind(ecole)
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(alice.get("/").await.status, StatusCode::SEE_OTHER);
    assert!(alice.get("/?visite=1").await.body.contains("data-tour"));
}

#[tokio::test]
async fn l_invitation_est_en_haut_de_l_accueil_et_y_ramene() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let page = accueil(&mut bob).await;
    assert!(!page.contains(INVITATION) && !page.contains(" data-invitations"));

    let inv = inviter_bob(&app).await;
    let page = accueil(&mut bob).await;
    assert!(page.contains(INVITATION) && page.contains("Refuser"));
    // Avant « Pour commencer », et jamais l'adresse de qui invite.
    assert!(page.find(INVITATION) < page.find(BLOC));
    assert!(!page.contains(ALICE));
    // La pastille : sur Plus (data-invitations), et sur Réglages dans la barre
    // latérale et dans la page Plus.
    assert!(page.contains(" data-invitations"));
    let plus = bob.get("/plus").await.body;
    assert_eq!(plus.matches(" invitation en attente</span>").count(), 2);

    // L'invitation d'un autre compte reste introuvable.
    let vole = alice
        .post(&format!("/settings/invitations/{inv}/accept?next=/"), &[])
        .await;
    assert_eq!(vole.status, StatusCode::NOT_FOUND);

    let refus = bob
        .post(&format!("/settings/invitations/{inv}/decline?next=/"), &[])
        .await;
    assert_eq!(refus.location(), "/");
    let inv = inviter_bob(&app).await;
    // Accepter ouvre l'Accueil du groupe, jamais un autre site.
    let accepte = bob
        .post(
            &format!("/settings/invitations/{inv}/accept?next=//ailleurs.test"),
            &[],
        )
        .await;
    assert_eq!(accepte.location(), "/e/ecole-2/");
    let page = bob.follow(accepte).await.body;
    assert!(page.contains("Tu es dans «\u{a0}École\u{a0}»."));
    assert!(!page.contains(INVITATION) && !page.contains(" data-invitations"));
    // « Pour commencer » est la liste du compte : dans Perso, pas dans le groupe.
    // Membre d'un espace partagé : l'étape « à plusieurs » y est faite.
    assert!(!page.contains(BLOC));
    let page = bob.get("/e/perso/").await.body;
    assert!(page.contains(BLOC) && !page.contains(GROUPE));
}

/// Compte d'école : l'agenda d'abord, puis une seule ligne pour l'alternance, qui
/// ajoute l'espace et allume le journal d'un geste.
#[tokio::test]
async fn un_compte_d_ecole_a_deux_espaces_et_ajoute_entreprise_et_le_journal_en_un_geste() {
    let (app, _, _) = deux_ecoles().await;
    let mut eleve = app.logged_in(A1).await;
    assert_eq!(espaces(&app, A1).await, ["perso", "ecole"]);
    assert_eq!(
        eleve.get("/e/entreprise/").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(eleve.get("/journal").await.status, StatusCode::NOT_FOUND);
    let page = accueil(&mut eleve).await;
    // Une seule chose à la fois.
    assert_eq!(etapes(&page), ["Ton compte est prêt", AGENDA]);
    assert!(page.contains("tes cours ou tes rendez-vous"));
    assert!(page.contains(ENTREPRISE) && page.contains("?next=/&amp;journal=1"));
    assert_eq!(page.matches("class=\"en-alternance\"").count(), 1);
    // Réglages › Espaces n'ajoute que l'espace.
    let reglages = eleve.get("/settings/espaces").await.body;
    assert!(reglages.contains("En alternance") && !reglages.contains("journal=1"));

    let ajout = eleve
        .post(
            "/settings/spaces?next=/&journal=1",
            &[("name", "Entreprise"), ("color", "green"), ("icon", "work")],
        )
        .await;
    assert_eq!(ajout.location(), "/e/entreprise/");
    let page = eleve.follow(ajout).await.body;
    assert!(page.contains("Espace « Entreprise » créé, journal allumé"));
    assert_eq!(espaces(&app, A1).await, ["perso", "ecole", "entreprise"]);
    assert_eq!(eleve.get("/journal").await.status, StatusCode::OK);
    // Ajouté : plus proposé, et une nouvelle connexion n'y change rien.
    let page = eleve.get("/e/perso/").await.body;
    assert!(page.contains(BLOC) && !page.contains("En alternance"));
    let reglages = eleve.get("/settings/espaces").await.body;
    assert!(!reglages.contains("En alternance"));
    app.logged_in(A1).await;
    assert_eq!(espaces(&app, A1).await.len(), 3);
}

/// Un compte d'école d'avant, né avec trois espaces, les garde.
#[tokio::test]
async fn un_compte_d_ecole_existant_garde_ses_trois_espaces() {
    let (app, _, _) = deux_ecoles().await;
    let eleve = app.user_id(A1).await;
    sqlx::query(
        "INSERT INTO spaces (user_id, slug, name, color, icon, position) VALUES
         (?1, 'perso', 'Perso', 'orange', 'home', 0),
         (?1, 'ecole', 'École', 'blue', 'school', 1),
         (?1, 'entreprise', 'Entreprise', 'green', 'work', 2)",
    )
    .bind(eleve)
    .execute(&app.state.db)
    .await
    .unwrap();
    let mut client = app.logged_in(A1).await;
    assert_eq!(espaces(&app, A1).await, ["perso", "ecole", "entreprise"]);
    assert!(!accueil(&mut client).await.contains(ENTREPRISE));
}

#[tokio::test]
async fn un_compte_d_ecole_apprend_ou_allumer_le_journal_qui_reste_eteint() {
    let (app, _, _) = deux_ecoles().await;
    let mut eleve = app.logged_in(A1).await;
    // Entreprise ajouté seul (Réglages) : le journal reste éteint, la ligne dit où l'allumer.
    eleve
        .post(
            "/settings/spaces?next=/",
            &[("name", "Entreprise"), ("color", "green"), ("icon", "work")],
        )
        .await;
    assert_eq!(eleve.get("/journal").await.status, StatusCode::NOT_FOUND);
    let page = eleve.get("/e/perso/").await.body;
    assert!(page.contains(JOURNAL) && page.contains("href=\"/settings/modules\""));
    assert_eq!(page.matches("class=\"en-alternance\"").count(), 1);
    // Allumé : plus proposé. Un compte personnel ne l'a jamais.
    eleve
        .post("/settings/modules/alternance", &[("actif", "1")])
        .await;
    assert!(!eleve.get("/e/perso/").await.body.contains("En alternance"));
    let mut alice = app.logged_in(ALICE).await;
    assert!(!accueil(&mut alice).await.contains("le journal"));
}
