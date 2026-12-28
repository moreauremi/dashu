//! « Mon école » (src/annuaire.rs, migration 0060) : l'annuaire des comptes
//! d'une même école, fermé par défaut, jamais l'adresse, la photo seulement
//! si la case est cochée.

use crate::common::{ALICE, BOB, Client, TestApp};
use crate::organisations::{A1, A2, A3, ADMIN_A, B1, deux_ecoles};
use axum::http::StatusCode;

const TOUS: [&str; 8] = [
    ADMIN_A,
    A1,
    A2,
    A3,
    B1,
    ALICE,
    BOB,
    "direction@ecole-b.test",
];

/// Le JPEG minimal que la route doit rendre tel quel.
const PHOTO: &[u8] = b"\xff\xd8photo-de-test\xff\xd9";

async fn nommer(app: &TestApp, email: &str, prenom: &str, nom: &str, username: &str) {
    sqlx::query("UPDATE users SET first_name = ?, last_name = ?, username = ? WHERE email = ?")
        .bind(prenom)
        .bind(nom)
        .bind(username)
        .bind(email)
        .execute(&app.state.db)
        .await
        .unwrap();
}

async fn id(app: &TestApp, email: &str) -> i64 {
    sqlx::query_scalar("SELECT id FROM users WHERE email = ?")
        .bind(email)
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

/// Deux écoles dont l'annuaire de A est ouvert ; chacun a un nom.
async fn annuaire() -> (TestApp, i64, i64) {
    let (app, a, b) = deux_ecoles().await;
    nommer(&app, ADMIN_A, "Hélène", "Direction", "direction.a").await;
    nommer(&app, A1, "Alice", "Un", "alice.un").await;
    nommer(&app, A2, "Bruno", "Deux", "bruno.deux").await;
    nommer(&app, A3, "Émilie", "Trois", "emilie.trois").await;
    nommer(&app, B1, "Zélie", "Bée", "zelie.bee").await;
    dashu::annuaire::regler(&app.state.db, a, true)
        .await
        .unwrap();
    (app, a, b)
}

/// Aucune adresse dans la page, sauf celle de la personne connectée (la barre
/// latérale la montre à elle-même).
fn sans_adresse(page: &str, moi: &str) {
    let page = page.replace(moi, "");
    for adresse in TOUS {
        assert!(!page.contains(adresse), "adresse rendue : {adresse}");
    }
    assert!(!page.contains("@ecole-"), "domaine d'école rendu");
}

async fn photo_de(app: &TestApp, email: &str) {
    sqlx::query("UPDATE users SET avatar = ?, avatar_version = 1 WHERE email = ?")
        .bind(PHOTO)
        .bind(email)
        .execute(&app.state.db)
        .await
        .unwrap();
}

async fn cocher(client: &mut Client, route: &str, champ: &str, oui: bool) {
    let form: Vec<(&str, &str)> = if oui { vec![(champ, "1")] } else { vec![] };
    let response = client.post(route, &form).await;
    assert_eq!(response.status, StatusCode::SEE_OTHER, "{route}");
}

#[tokio::test]
async fn seuls_les_comptes_de_la_meme_ecole_apparaissent() {
    let (app, _, _) = annuaire().await;
    let mut eleve = app.logged_in(A1).await;
    let response = eleve.get("/mon-ecole").await;
    assert_eq!(response.status, StatusCode::OK);
    let page = response.body;
    assert!(page.contains("École A"));
    assert!(page.contains("Les personnes qui se sont retirées n'apparaissent pas."));
    for (nom, arobase) in [
        ("Bruno Deux", "@bruno.deux"),
        ("Émilie Trois", "@emilie.trois"),
        ("Hélène Direction", "@direction.a"),
    ] {
        assert!(page.contains(nom) && page.contains(arobase), "{nom}");
    }
    // Pas soi-même dans la liste (la barre latérale le nomme), pas l'autre école.
    let liste = &page[page.find("annuaire-liste").unwrap()..];
    assert!(!liste.contains("Alice Un") && !liste.contains("@alice.un"));
    assert!(!page.contains("Zélie") && !page.contains("@zelie.bee"));
    sans_adresse(&page, A1);
    // Triée par prénom, les accents rangés avec leur lettre : Bruno, Émilie, Hélène.
    let ordre: Vec<usize> = ["Bruno Deux", "Émilie Trois", "Hélène Direction"]
        .iter()
        .map(|n| page.find(n).unwrap())
        .collect();
    assert!(ordre.windows(2).all(|w| w[0] < w[1]), "{ordre:?}");
    // L'administration de l'école est dite, une seule fois.
    assert_eq!(page.matches("Administration de l'école").count(), 1);
    // Le fragment de recherche aussi : aucune adresse.
    sans_adresse(&eleve.get_fragment("/mon-ecole/liste?q=br").await.body, A1);
}

#[tokio::test]
async fn les_autres_comptes_et_les_visiteurs_recoivent_404() {
    let (app, _, b) = annuaire().await;
    photo_de(&app, A2).await;
    let a2 = id(&app, A2).await;
    // B n'a pas ouvert son annuaire : B1 comme un compte personnel.
    for (email, qui) in [
        (B1, "école fermée"),
        (BOB, "personnel"),
        (ALICE, "installation"),
    ] {
        let mut client = app.logged_in(email).await;
        for route in [
            "/mon-ecole".to_string(),
            "/mon-ecole/liste?q=br".to_string(),
            format!("/mon-ecole/photo/{a2}"),
        ] {
            assert_eq!(
                client.get(&route).await.status,
                StatusCode::NOT_FOUND,
                "{qui} {route}"
            );
        }
        let response = client
            .post(
                "/mon-ecole/inviter",
                &[("space", "1"), ("membre", "@bruno.deux")],
            )
            .await;
        assert_eq!(response.status, StatusCode::NOT_FOUND, "{qui} inviter");
        let response = client
            .post("/settings/profil/annuaire-photo", &[("photo", "1")])
            .await;
        // Un compte d'école règle sa case même école fermée ; les autres : 404.
        let attendu = if email == B1 {
            StatusCode::SEE_OTHER
        } else {
            StatusCode::NOT_FOUND
        };
        assert_eq!(response.status, attendu, "{qui} photo");
    }
    // Visiteur sans session : jamais la page (renvoi vers la connexion).
    let mut anonyme = app.client();
    let response = anonyme.get("/mon-ecole").await;
    assert_ne!(response.status, StatusCode::OK);
    assert!(!response.body.contains("Bruno"));
    assert_ne!(
        anonyme.get(&format!("/mon-ecole/photo/{a2}")).await.status,
        StatusCode::OK
    );
    // Une fois B ouvert, B1 voit son école, pas celle de A.
    dashu::annuaire::regler(&app.state.db, b, true)
        .await
        .unwrap();
    let mut b1 = app.logged_in(B1).await;
    let page = b1.get("/mon-ecole").await.body;
    assert!(page.contains("École B") && !page.contains("Bruno") && !page.contains("Alice"));
    assert_eq!(
        b1.get(&format!("/mon-ecole/photo/{a2}")).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn l_ecole_fermee_donne_404_et_masque_l_entree() {
    let (app, a, _) = annuaire().await;
    let mut eleve = app.logged_in(A1).await;
    assert!(
        eleve
            .get("/settings/compte")
            .await
            .body
            .contains(r#"href="/mon-ecole""#)
    );
    dashu::annuaire::regler(&app.state.db, a, false)
        .await
        .unwrap();
    assert_eq!(eleve.get("/mon-ecole").await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        eleve.get("/mon-ecole/liste").await.status,
        StatusCode::NOT_FOUND
    );
    let compte = eleve.get("/settings/compte").await.body;
    assert!(!compte.contains(r#"href="/mon-ecole""#));
    // Ni la case de la photo, ni le libellé de l'annuaire.
    assert!(!compte.contains("annuaire"), "{compte}");
    // Fermée par défaut : une école neuve n'a rien ouvert.
    let ouvert: bool =
        sqlx::query_scalar("SELECT annuaire_ecole FROM organisations WHERE nom = 'École B'")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    assert!(!ouvert);
}

#[tokio::test]
async fn l_entree_de_la_barre_laterale_et_le_menu_de_l_administrateur() {
    let (app, _, _) = annuaire().await;
    let mut eleve = app.logged_in(A1).await;
    assert!(
        eleve
            .get("/settings/compte")
            .await
            .body
            .contains(r#"href="/mon-ecole""#)
    );
    // Un élève n'a pas « Gérer l'école » ; l'administrateur a les deux, bien distincts.
    assert!(!eleve.get("/settings").await.body.contains("Gérer l'école"));
    let mut admin = app.logged_in(ADMIN_A).await;
    let reglages = admin.get("/settings").await.body;
    assert!(reglages.contains("Gérer l'école") && reglages.contains(r#"href="/ecole""#));
    assert!(
        admin
            .get("/settings/compte")
            .await
            .body
            .contains(r#"href="/mon-ecole""#)
    );
    // Un compte personnel n'a pas l'entrée.
    let mut bob = app.logged_in(BOB).await;
    assert!(
        !bob.get("/settings/compte")
            .await
            .body
            .contains(r#"href="/mon-ecole""#)
    );
}

#[tokio::test]
async fn gerer_l_ecole_est_le_nouveau_nom_de_la_page_de_l_administrateur() {
    let (app, _, _) = annuaire().await;
    let mut admin = app.logged_in(ADMIN_A).await;
    let page = admin.get("/ecole").await.body;
    assert!(page.contains("<h1>Gérer l'école</h1>") && page.contains("<title>Gérer l'école"));
    assert!(!page.contains("<h1>Mon école</h1>"));
    // Trop peu d'élèves pour toutes les semaines : dit une fois, pas quatre.
    assert_eq!(page.matches("Pas montré").count(), 1);
    // Nombres seulement : aucun nom de l'annuaire, même ouvert.
    for nom in ["Bruno", "Émilie", "@bruno.deux", "Alice Un"] {
        assert!(!page.contains(nom), "{nom}");
    }
}

#[tokio::test]
async fn avec_trouvable_decoche_la_personne_disparait_et_sa_photo_aussi() {
    let (app, _, _) = annuaire().await;
    photo_de(&app, A2).await;
    let a2 = id(&app, A2).await;
    let mut deux = app.logged_in(A2).await;
    cocher(&mut deux, "/settings/profil/annuaire-photo", "photo", true).await;
    let mut eleve = app.logged_in(A1).await;
    assert!(eleve.get("/mon-ecole").await.body.contains("Bruno Deux"));
    assert_eq!(
        eleve.get(&format!("/mon-ecole/photo/{a2}")).await.status,
        StatusCode::OK
    );
    cocher(&mut deux, "/settings/profil/trouvable", "trouvable", false).await;
    let page = eleve.get("/mon-ecole").await.body;
    assert!(!page.contains("Bruno") && !page.contains("bruno.deux"));
    assert!(page.contains("Émilie Trois"));
    for q in ["bruno", "deux", "@bruno"] {
        let found = eleve
            .get_fragment(&format!("/mon-ecole/liste?q={q}"))
            .await
            .body;
        assert!(!found.contains("Bruno"), "{q}");
    }
    assert_eq!(
        eleve.get(&format!("/mon-ecole/photo/{a2}")).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn la_photo_n_est_servie_qu_avec_la_case_cochee() {
    let (app, _, _) = annuaire().await;
    photo_de(&app, A2).await;
    photo_de(&app, A3).await;
    let a2 = id(&app, A2).await;
    let a3 = id(&app, A3).await;
    let mut eleve = app.logged_in(A1).await;
    // Case décochée par défaut : initiales, route 404.
    let page = eleve.get("/mon-ecole").await.body;
    assert!(!page.contains("/mon-ecole/photo/"));
    assert!(page.contains(">BD<") && page.contains(">ÉT<"));
    assert_eq!(
        eleve.get(&format!("/mon-ecole/photo/{a2}")).await.status,
        StatusCode::NOT_FOUND
    );
    // La case est dans le profil, décochée.
    let mut deux = app.logged_in(A2).await;
    let compte = deux.get("/settings/compte").await.body;
    assert!(
        compte.contains("Montrer ma photo dans l&#39;annuaire de mon école")
            || compte.contains("Montrer ma photo dans l'annuaire de mon école")
    );
    assert!(
        compte.contains(r#"name="photo" value="1">"#),
        "case décochée par défaut"
    );
    cocher(&mut deux, "/settings/profil/annuaire-photo", "photo", true).await;
    let page = eleve.get("/mon-ecole").await.body;
    assert!(page.contains(&format!("/mon-ecole/photo/{a2}")));
    assert!(!page.contains(&format!("/mon-ecole/photo/{a3}")));
    let response = eleve.get(&format!("/mon-ecole/photo/{a2}")).await;
    assert_eq!(response.status, StatusCode::OK);
    assert_eq!(response.bytes, PHOTO);
    assert_eq!(response.header("content-type"), "image/jpeg");
    assert_eq!(response.header("cache-control"), "private, no-cache");
    assert_eq!(
        eleve.get(&format!("/mon-ecole/photo/{a3}")).await.status,
        StatusCode::NOT_FOUND
    );
    // Décochée de nouveau : plus servie.
    cocher(&mut deux, "/settings/profil/annuaire-photo", "photo", false).await;
    assert_eq!(
        eleve.get(&format!("/mon-ecole/photo/{a2}")).await.status,
        StatusCode::NOT_FOUND
    );
    // Un numéro qui n'existe pas : le même 404.
    assert_eq!(
        eleve.get("/mon-ecole/photo/999999").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn la_recherche_et_la_pagination() {
    let (app, a, _) = annuaire().await;
    for n in 1..=33 {
        sqlx::query(
            "INSERT INTO users (email, created_at, first_name, last_name, username, organisation_id)
             VALUES (?, 0, ?, 'Zorro', ?, ?)",
        )
        .bind(format!("zorro{n:02}@ecole-a.test"))
        .bind(format!("Zed{n:02}"))
        .bind(format!("zed{n:02}"))
        .bind(a)
        .execute(&app.state.db)
        .await
        .unwrap();
    }
    // Sans nom d'utilisateur : absent.
    sqlx::query("INSERT INTO users (email, created_at, first_name, organisation_id) VALUES ('sans-nom@ecole-a.test', 0, 'Sansnom', ?)")
        .bind(a)
        .execute(&app.state.db)
        .await
        .unwrap();
    let mut eleve = app.logged_in(A1).await;
    let un = eleve.get("/mon-ecole").await.body;
    // 36 personnes (33 + Bruno, Émilie, Hélène) : 30 sur la première page.
    assert_eq!(un.matches("annuaire-ligne").count(), 30);
    assert!(un.contains("Suivante") && !un.contains("Précédente"));
    assert!(!un.contains("Sansnom"));
    let deux = eleve.get("/mon-ecole?page=2").await.body;
    assert_eq!(deux.matches("annuaire-ligne").count(), 6);
    assert!(deux.contains("Précédente") && !deux.contains("Suivante"));
    assert!(un.find("Bruno").is_some() && deux.find("Zed33").is_some());
    sans_adresse(&deux, A1);
    // Recherche par préfixe : prénom, nom, @nom ; deux signes au moins.
    let zed = eleve.get_fragment("/mon-ecole/liste?q=zed3").await.body;
    assert_eq!(zed.matches("annuaire-ligne").count(), 4); // zed30 à zed33
    assert!(
        eleve
            .get_fragment("/mon-ecole/liste?q=zorro")
            .await
            .body
            .contains("Zed01")
    );
    assert!(
        eleve
            .get_fragment("/mon-ecole/liste?q=@emil")
            .await
            .body
            .contains("Émilie")
    );
    assert!(
        eleve
            .get_fragment("/mon-ecole/liste?q=%C3%89MIL")
            .await
            .body
            .contains("Émilie")
    );
    // Un seul signe : ignoré, la liste entière.
    let un_signe = eleve.get_fragment("/mon-ecole/liste?q=c").await.body;
    assert_eq!(un_signe.matches("annuaire-ligne").count(), 30);
    // `%` et `_` sont des signes ordinaires.
    for q in ["%25%25", "__", "zed_1", "%25ed"] {
        let rien = eleve
            .get_fragment(&format!("/mon-ecole/liste?q={q}"))
            .await
            .body;
        assert!(rien.contains("Aucun résultat"), "{q}");
    }
    // La recherche garde son terme d'une page à l'autre.
    let page = eleve.get("/mon-ecole?q=zed&page=1").await.body;
    assert!(page.contains("page=2&amp;q=zed"), "{page}");
}

#[tokio::test]
async fn inviter_depuis_l_annuaire() {
    let (app, _, _) = annuaire().await;
    // Les espaces d'un compte naissent à sa première connexion.
    app.logged_in(A3).await;
    let mut eleve = app.logged_in(A1).await;
    // Un élève a l'espace « École » : le sélecteur le propose.
    let page = eleve.get("/mon-ecole").await.body;
    assert!(page.contains(" à un espace\">Inviter</button>") && page.contains(r#"name="space""#));
    let espace = app.space_id(A1, "ecole").await;
    // Encore nommé « École » : la page Membres demande un nom, la personne
    // choisie reste dans le champ.
    let page = eleve
        .post(
            "/mon-ecole/inviter",
            &[("space", &espace.to_string()), ("membre", "@bruno.deux")],
        )
        .await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(page.body.contains(r#"name="nom""#) && page.body.contains(">@bruno.deux</textarea>"));
    sqlx::query("UPDATE spaces SET name = 'BTS SIO 2' WHERE id = ?")
        .bind(espace)
        .execute(&app.state.db)
        .await
        .unwrap();
    let response = eleve
        .post(
            "/mon-ecole/inviter",
            &[("space", &espace.to_string()), ("membre", "@bruno.deux")],
        )
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    let invites: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM space_invitations WHERE space_id = ? AND user_id = ?",
    )
    .bind(espace)
    .bind(id(&app, A2).await)
    .fetch_one(&app.state.db)
    .await
    .unwrap();
    assert_eq!(invites, 1);
    // L'autre école : même réponse neutre, aucune invitation.
    let response = eleve
        .post(
            "/mon-ecole/inviter",
            &[("space", &espace.to_string()), ("membre", "@zelie.bee")],
        )
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    let tous: i64 = sqlx::query_scalar("SELECT count(*) FROM space_invitations")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(tous, 1);
    // L'espace d'un autre : 404, rien n'est créé.
    let autre = app.space_id(A3, "ecole").await;
    let response = eleve
        .post(
            "/mon-ecole/inviter",
            &[("space", &autre.to_string()), ("membre", "@bruno.deux")],
        )
        .await;
    assert_eq!(response.status, StatusCode::NOT_FOUND);
    let tous: i64 = sqlx::query_scalar("SELECT count(*) FROM space_invitations")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(tous, 1);
}

#[tokio::test]
async fn la_console_ouvre_et_ferme_l_annuaire() {
    let (app, _, b) = annuaire().await;
    let n = b.to_string();
    let lire = |app: &TestApp| {
        let db = app.state.db.clone();
        async move {
            sqlx::query_scalar::<_, bool>("SELECT annuaire_ecole FROM organisations WHERE id = ?")
                .bind(b)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    assert!(!lire(&app).await);
    let (ok, out, err) = app.run_binary(&["organisation", "annuaire", &n, "on"]);
    assert!(ok, "{err}");
    assert!(out.contains("est ouvert"), "{out}");
    assert!(lire(&app).await);
    let mut b1 = app.logged_in(B1).await;
    assert_eq!(b1.get("/mon-ecole").await.status, StatusCode::OK);
    let (ok, out, err) = app.run_binary(&["organisation", "annuaire", &n, "off"]);
    assert!(ok, "{err}");
    assert!(out.contains("est fermé"), "{out}");
    assert!(!lire(&app).await);
    assert_eq!(b1.get("/mon-ecole").await.status, StatusCode::NOT_FOUND);
    // Une école qui n'existe pas, ou un mot de trop : refus.
    let (ok, _, err) = app.run_binary(&["organisation", "annuaire", "9999", "on"]);
    assert!(!ok && err.contains("aucune organisation"), "{err}");
    let (ok, _, _) = app.run_binary(&["organisation", "annuaire", &n, "peut-etre"]);
    assert!(!ok);
}

#[tokio::test]
async fn on_peut_decocher_sa_photo_meme_quand_l_annuaire_est_ferme() {
    let (app, a, _) = annuaire().await;
    photo_de(&app, A2).await;
    let mut deux = app.logged_in(A2).await;
    cocher(&mut deux, "/settings/profil/annuaire-photo", "photo", true).await;
    dashu::annuaire::regler(&app.state.db, a, false)
        .await
        .unwrap();
    // Fermé, case cochée : la case reste dans le profil, pour la retirer.
    let compte = deux.get("/settings/compte").await.body;
    assert!(
        compte.contains(r#"name="photo" value="1" checked>"#),
        "{compte}"
    );
    cocher(&mut deux, "/settings/profil/annuaire-photo", "photo", false).await;
    let cochee: bool = sqlx::query_scalar("SELECT annuaire_photo FROM users WHERE email = ?")
        .bind(A2)
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(!cochee);
    // Décochée et fermé : plus de case.
    assert!(
        !deux
            .get("/settings/compte")
            .await
            .body
            .contains("annuaire-photo")
    );
}

#[tokio::test]
async fn le_selecteur_n_offre_pas_les_espaces_archives() {
    let (app, _, _) = annuaire().await;
    let mut eleve = app.logged_in(A1).await;
    let sport = [("name", "Sport"), ("color", "rose"), ("icon", "dumbbell")];
    eleve.post("/settings/spaces", &sport).await;
    let sport = app.space_id(A1, "sport").await;
    let option = format!(r#"<option value="{sport}">"#);
    assert!(eleve.get("/mon-ecole").await.body.contains(&option));
    let response = eleve
        .post(&format!("/settings/spaces/{sport}/archive"), &[])
        .await;
    assert_eq!(response.status, StatusCode::SEE_OTHER);
    let page = eleve.get("/mon-ecole").await.body;
    assert!(
        !page.contains(&option) && page.contains("<option"),
        "{page}"
    );
}
