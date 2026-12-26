//! Réglages › Personnaliser : « Ta couleur », la couleur de chaque espace en un
//! geste, « Revenir aux réglages d'origine », et le prénom sur l'Accueil.

use crate::common::{ALICE, BOB, Client, TestApp, between};
use crate::organisations::{A1, deux_ecoles};
use axum::http::StatusCode;

const PAGE: &str = "/settings/apparence";

async fn page(client: &mut Client) -> String {
    client
        .get(PAGE)
        .await
        .body
        .replace("&#39;", "'")
        .replace('\u{a0}', " ")
}

/// Nom, couleur, icône, règles et position d'un espace.
type Espace = (String, String, String, bool, bool, i64);

async fn espace(app: &TestApp, id: i64) -> Espace {
    sqlx::query_as(
        "SELECT name, color, icon, auto_mp4, auto_heic_jpeg, position FROM spaces WHERE id = ?",
    )
    .bind(id)
    .fetch_one(&app.state.db)
    .await
    .unwrap()
}

#[tokio::test]
async fn la_page_dit_automatique_et_a_qui_sont_ces_choix() {
    let (app, ..) = deux_ecoles().await;
    let mut perso = app.logged_in(ALICE).await;
    let corps = page(&mut perso).await;
    assert!(corps.contains("Automatique</button>") && !corps.contains("Système"));
    assert!(corps.contains("Ces choix sont à toi.") && !corps.contains("Ton école"));
    assert!(corps.contains("3 blocs dans Perso · bouton « Modifier », en haut de l'Accueil"));
    assert!(corps.contains("Accueil, Fichiers, Agenda, Tâches"));
    assert!(corps.contains("Largeur normale, sans empattement, correcteur allumé"));
    assert!(corps.contains("Sur le dernier espace utilisé"));
    assert!(corps.contains("Aucune : tes initiales, A"));

    let mut eleve = app.logged_in(A1).await;
    let corps = page(&mut eleve).await;
    assert!(corps.contains("Ton école ne peut pas les changer, et ne voit que ta couleur."));
}

#[tokio::test]
async fn le_theme_est_un_des_six_et_la_page_arrive_dans_ses_couleurs() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let adresse = "/settings/palette";
    let lire = || async {
        sqlx::query_scalar::<_, String>("SELECT palette FROM users WHERE email = ?")
            .bind(ALICE)
            .fetch_one(&app.state.db)
            .await
            .unwrap()
    };

    // Un compte sans choix : le Survol d'avant, rien de plus dans la page.
    assert_eq!(lire().await, "atelier");
    let accueil = alice.get("/").await.body;
    assert!(accueil.contains("<html lang=\"fr\">"));
    assert!(!accueil.contains("data-palette") && !accueil.contains("data-couleurs"));
    assert!(accueil.contains("content=\"#f3f1ec\" media=\"(prefers-color-scheme: light)\""));
    let choisi = |corps: &str| {
        let bouton = between(
            corps,
            "name=\"palette\" value=\"",
            "\" aria-pressed=\"true\"",
        );
        bouton
            .unwrap()
            .rsplit("value=\"")
            .next()
            .unwrap()
            .to_owned()
    };
    assert_eq!(choisi(&page(&mut alice).await), "atelier");

    let r = alice.post(adresse, &[("palette", "nuit")]).await;
    assert_eq!(r.location(), PAGE);
    assert_eq!(choisi(&page(&mut alice).await), "nuit");
    let accueil = alice.get("/").await.body;
    assert!(accueil.contains("<html lang=\"fr\" data-palette=\"nuit\">"));
    assert!(accueil.contains("data-couleurs=\"nuit\""));
    assert!(accueil.contains("content=\"#ecf2fa\" media=\"(prefers-color-scheme: light)\""));
    // « Clair ou sombre » reste à part, et la barre d'état suit les deux.
    alice.post("/settings/theme", &[("theme", "dark")]).await;
    let accueil = alice.get("/").await.body;
    assert!(accueil.contains("<html lang=\"fr\" data-theme=\"dark\" data-palette=\"nuit\">"));
    assert_eq!(accueil.matches("content=\"#061740\"").count(), 2);

    let r = alice.post(adresse, &[("palette", "fluo")]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = alice
        .post_without_csrf(adresse, &[("palette", "lagon")])
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(lire().await, "nuit");
}

#[tokio::test]
async fn ta_couleur_est_une_des_six() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let lire = || async {
        sqlx::query_scalar::<_, String>("SELECT avatar_color FROM users WHERE email = ?")
            .bind(ALICE)
            .fetch_one(&app.state.db)
            .await
            .unwrap()
    };
    let r = alice
        .post("/settings/profil/couleur", &[("color", "teal")])
        .await;
    assert_eq!(r.location(), PAGE);
    assert_eq!(lire().await, "teal");
    let corps = page(&mut alice).await;
    assert!(corps.contains("Couleur enregistrée") && corps.contains("te voient en bleu-vert."));

    for refusee in ["", "rouge", "Teal", "neutral", "#ff0000"] {
        let r = alice
            .post("/settings/profil/couleur", &[("color", refusee)])
            .await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{refusee}");
    }
    let r = alice
        .post_without_csrf("/settings/profil/couleur", &[("color", "rose")])
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(lire().await, "teal");
}

#[tokio::test]
async fn la_couleur_d_un_espace_ne_change_rien_d_autre() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let id = app.space_id(ALICE, "perso").await;
    // Une icône que le site ne propose plus : la page montre « Maison », la base la garde.
    sqlx::query("UPDATE spaces SET name = 'Chez moi', icon = 'ancienne', auto_mp4 = 1, auto_heic_jpeg = 1 WHERE id = ?")
        .bind(id)
        .execute(&app.state.db)
        .await
        .unwrap();
    let avant = espace(&app, id).await;
    let adresse = format!("/settings/spaces/{id}/couleur");
    let r = alice.post(&adresse, &[("color", "green")]).await;
    assert_eq!((r.status, r.location()), (StatusCode::SEE_OTHER, PAGE));
    let mut attendu = avant.clone();
    attendu.1 = "green".into();
    assert_eq!(espace(&app, id).await, attendu);

    let r = alice.post(&adresse, &[("color", "rouge")]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = alice
        .post_without_csrf(&adresse, &[("color", "rose")])
        .await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    assert_eq!(espace(&app, id).await, attendu);
}

#[tokio::test]
async fn la_couleur_d_un_espace_rejoint_ne_se_change_pas() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let id = app.space_id(ALICE, "ecole").await;
    let adresse = format!("/settings/spaces/{id}/couleur");
    let avant = espace(&app, id).await;

    let corps = page(&mut bob).await;
    assert!(corps.contains("Partagé : sa couleur est la même pour tous."));
    assert!(corps.contains("2 membres") && !corps.contains(&adresse));
    let r = bob.post(&adresse, &[("color", "rose")]).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    // Un espace qui n'est pas partagé avec Bob : il n'existe pas pour lui.
    let prive = app.space_id(ALICE, "perso").await;
    let r = bob
        .post(
            &format!("/settings/spaces/{prive}/couleur"),
            &[("color", "rose")],
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(espace(&app, id).await, avant);

    // Sa propriétaire la change, et sait que les autres la verront.
    let corps = page(&mut alice).await;
    assert!(corps.contains(&adresse));
    assert!(corps.contains("Partagé : sa couleur change aussi pour les autres."));
}

#[tokio::test]
async fn revenir_a_l_origine_ne_touche_que_quatre_reglages() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let perso = app.space_id(ALICE, "perso").await;
    alice
        .post("/settings/palette", &[("palette", "prune")])
        .await;
    alice.post("/settings/theme", &[("theme", "dark")]).await;
    alice.post("/settings/size", &[("size", "large")]).await;
    alice
        .post("/settings/display/animations", &[("reduce_motion", "on")])
        .await;
    alice
        .post(
            "/settings/display",
            &[("note_width", "wide"), ("note_font", "mono")],
        )
        .await;
    alice
        .post("/settings/profil/couleur", &[("color", "rose")])
        .await;
    alice
        .post(
            &format!("/settings/spaces/{perso}/couleur"),
            &[("color", "teal")],
        )
        .await;

    let origine = "/settings/display/origine";
    let r = alice.post_without_csrf(origine, &[]).await;
    assert_eq!(r.status, StatusCode::FORBIDDEN);
    let r = alice.post(origine, &[]).await;
    assert_eq!(r.location(), PAGE);
    assert!(page(&mut alice).await.contains("Réglages d'origine remis"));

    type Ligne = (
        String,
        Option<String>,
        Option<String>,
        bool,
        bool,
        String,
        String,
        String,
    );
    let lu: Ligne = sqlx::query_as(
        "SELECT palette, theme, ui_size, reduce_motion, launch_screen, note_width, note_font, avatar_color
           FROM users WHERE email = ?",
    )
    .bind(ALICE)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        lu,
        (
            "atelier".into(),
            None,
            None,
            false,
            false,
            "wide".into(),
            "mono".into(),
            "rose".into()
        )
    );
    assert_eq!(espace(&app, perso).await.1, "teal");
}

#[tokio::test]
async fn le_prenom_salue_sur_l_accueil_et_reste_du_texte() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let accueil = alice.get("/").await.body;
    assert!(!accueil.contains("Bonjour") && !accueil.contains("Bonsoir"));

    sqlx::query("UPDATE users SET first_name = '<img src=x>' WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    let ordi = alice.get("/").await.body;
    let phrase = between(&ordi, "class=\"dash-semaine\">", "</p>").unwrap();
    let tel = alice.get_fragment("/widgets/aujourdhui").await.body;
    let resume = between(&tel, "class=\"jour-resume\">", "</p>").unwrap();
    for texte in [phrase, resume] {
        assert!(
            texte.starts_with("<b>Bonjour ") || texte.starts_with("<b>Bonsoir "),
            "{texte}"
        );
        assert!(
            !texte.contains("<img") && texte.contains("img src=x"),
            "{texte}"
        );
    }
    assert!(phrase.trim_end().ends_with('.'), "{phrase}");
}
