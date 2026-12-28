//! Le compte réglé depuis l'app iPhone (src/appli/compte.rs,
//! ios/ARCHITECTURE.md § 2.5). L'inventaire des routes et l'accès croisé sont
//! dans `app_connexion` (t02, t09).

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::app_connexion::{
    IPHONE, MAC, adresse, code_de, connecter, demander, echanger, ecrire_session, editeur,
    executer, lit, nombre, page_note, paire, refuse, renouveler, telephone, toucher,
};
use crate::common::{ALICE, BOB, Client, PASSWORD, TestApp};
use crate::microsoft;
use crate::notes_direct::note_in;
use crate::oauth::{CHALLENGE, VERIFIER};
use crate::organisations::{A1, deux_ecoles};

const NOUVEAU: &str = "un nouveau mot de passe";

async fn appel(
    app: &TestApp,
    acces: &str,
    methode: Method,
    chemin: &str,
    corps: Option<Value>,
) -> (StatusCode, Value) {
    let chemin = format!("/api/app/v1{chemin}");
    app.api(methode, &chemin, corps, Some(acces)).await
}

async fn changer(app: &TestApp, acces: &str, actuel: &str, nouveau: &str) -> (StatusCode, Value) {
    let corps = json!({ "actuel": actuel, "nouveau": nouveau });
    appel(
        app,
        acces,
        Method::POST,
        "/compte/mot-de-passe",
        Some(corps),
    )
    .await
}

async fn supprimer(app: &TestApp, acces: &str, corps: Value) -> (StatusCode, Value) {
    appel(app, acces, Method::POST, "/compte/suppression", Some(corps)).await
}

async fn existe(app: &TestApp, email: &str) -> bool {
    let sql = format!("SELECT count(*) FROM users WHERE email = '{email}'");
    nombre(app, &sql).await == 1
}

/// Ce navigateur est-il encore connecté au site ?
async fn sur_le_site(c: &mut Client) -> bool {
    c.get("/settings/compte").await.status == StatusCode::OK
}

/// Une connexion vieille de onze minutes, au lieu d'attendre.
async fn vieillir_la_connexion(app: &TestApp) {
    executer(
        app,
        "UPDATE app_autorisations SET connecte_le = connecte_le - 660",
    )
    .await;
}

#[tokio::test]
async fn le_nom_d_utilisateur_se_change_comme_sur_le_site() {
    let app = TestApp::new().await;
    executer(
        &app,
        "UPDATE users SET username = NULL, username_change_le = NULL",
    )
    .await;
    let (alice, _) = telephone(&app, ALICE).await;
    let (bob, _) = telephone(&app, BOB).await;
    let nommer = async |acces: &str, nom: &str| {
        let corps = Some(json!({ "nom": nom }));
        appel(&app, acces, Method::PUT, "/compte/nom-utilisateur", corps).await
    };
    let (statut, compte) = appel(&app, &alice, Method::GET, "/compte", None).await;
    assert_eq!(statut, StatusCode::OK, "{compte}");
    assert_eq!(compte["nom_utilisateur"], Value::Null);

    // Le premier choix est libre ; le changement suivant ouvre les 30 jours.
    let (statut, compte) = nommer(&alice, "@Alice.B").await;
    assert_eq!(statut, StatusCode::OK, "{compte}");
    assert_eq!(compte["nom_utilisateur"], "alice.b");
    assert_eq!(compte["nom_modifiable_le"], Value::Null);
    let (statut, compte) = nommer(&alice, "alice.c").await;
    assert_eq!(statut, StatusCode::OK, "{compte}");
    let le = compte["nom_modifiable_le"].as_str().unwrap();
    let le = chrono::DateTime::parse_from_rfc3339(le)
        .unwrap()
        .timestamp();
    assert!((le - dashu::time::now() - 30 * 86_400).abs() < 60, "{le}");
    let (statut, refus) = nommer(&alice, "alice.d").await;
    assert_eq!(statut, StatusCode::BAD_REQUEST);
    assert!(refus["error"].as_str().unwrap().contains("30 jours"));
    // Le même nom, redemandé : rien à attendre.
    assert_eq!(nommer(&alice, "alice.c").await.0, StatusCode::OK);

    // Pris et réservé se refusent de la même façon.
    let pris = nommer(&bob, "alice.c").await;
    assert_eq!(pris.0, StatusCode::BAD_REQUEST);
    assert_eq!(pris, nommer(&bob, "admin").await);

    executer(&app, "UPDATE users SET username_change_le = 1").await;
    let (_, compte) = appel(&app, &alice, Method::GET, "/compte", None).await;
    assert_eq!(compte["nom_modifiable_le"], Value::Null);
    assert_eq!(nommer(&alice, "alice.d").await.0, StatusCode::OK);
}

#[tokio::test]
async fn la_visibilite_suit_ce_que_l_ecole_a_ouvert() {
    let (app, a, _) = deux_ecoles().await;
    dashu::appli::regler(&app.state.db, a, true).await.unwrap();
    let (eleve, _) = telephone(&app, A1).await;
    let (alice, _) = telephone(&app, ALICE).await;
    let regler = async |app: &TestApp, acces: &str, corps: Value| {
        appel(app, acces, Method::PATCH, "/compte/visibilite", Some(corps)).await
    };

    // Annuaire fermé, messagerie éteinte : rien à montrer, et une demande
    // refusée ne change pas le reste.
    let rien = json!({ "trouvable": true, "photo_annuaire": null, "messages_lus": null });
    let (_, compte) = appel(&app, &eleve, Method::GET, "/compte", None).await;
    assert_eq!(compte["visibilite"], rien);
    let corps = json!({ "trouvable": false, "messages_lus": false });
    assert_eq!(regler(&app, &eleve, corps).await.0, StatusCode::NOT_FOUND);
    let (_, compte) = appel(&app, &eleve, Method::GET, "/compte", None).await;
    assert_eq!(compte["visibilite"], rien);

    let app = app.avec_messagerie().await;
    dashu::messagerie::regler(&app.state.db, a, true)
        .await
        .unwrap();
    dashu::annuaire::regler(&app.state.db, a, true)
        .await
        .unwrap();
    let tout = json!({ "trouvable": false, "photo_annuaire": true, "messages_lus": false });
    let (statut, compte) = regler(&app, &eleve, tout.clone()).await;
    assert_eq!(statut, StatusCode::OK, "{compte}");
    assert_eq!(compte["visibilite"], tout);
    // Annuaire refermé : l'accord donné se retire encore.
    dashu::annuaire::regler(&app.state.db, a, false)
        .await
        .unwrap();
    let (_, compte) = regler(&app, &eleve, json!({ "photo_annuaire": false })).await;
    assert_eq!(compte["visibilite"]["photo_annuaire"], Value::Null);
    assert_eq!(compte["visibilite"]["trouvable"], false);

    // Un compte personnel n'a pas l'annuaire.
    let (statut, compte) = regler(&app, &alice, json!({ "trouvable": false })).await;
    assert_eq!(statut, StatusCode::OK);
    assert_eq!(
        compte["visibilite"],
        json!({ "trouvable": false, "photo_annuaire": null, "messages_lus": true })
    );
    for absent in ["photo_annuaire"] {
        assert_eq!(
            regler(&app, &alice, json!({ absent: true })).await.0,
            StatusCode::NOT_FOUND,
            "{absent}"
        );
    }
    assert_eq!(
        regler(&app, &alice, json!({ "is_admin": true })).await.0,
        StatusCode::BAD_REQUEST
    );
}

/// Le téléphone qui change le mot de passe reste connecté, avec des jetons
/// neufs ; tout le reste tombe, une copie de ses anciens jetons comprise.
#[tokio::test]
async fn changer_le_mot_de_passe_ne_garde_que_ce_telephone() {
    let app = TestApp::new().await;
    let mut mac = app.logged_in(ALICE).await;
    let (acces, renouvellement) = telephone(&app, ALICE).await;
    let (autre, _) = telephone(&app, ALICE).await;
    let (bob, _) = telephone(&app, BOB).await;
    let note = note_in(&app, ALICE, "perso", "Bonjour").await;
    let mut vue = editeur(&app, &acces, note).await;
    vieillir_la_connexion(&app).await;
    let dates = "SELECT cree_le + connecte_le FROM app_autorisations ORDER BY id LIMIT 1";
    let avant = nombre(&app, dates).await;

    // Refusé : rien ne change, et l'app n'est pas déconnectée.
    let (statut, refus) = changer(&app, &acces, "faux", NOUVEAU).await;
    assert_eq!(statut, StatusCode::FORBIDDEN, "{refus}");
    assert_eq!(
        changer(&app, &acces, PASSWORD, "court").await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(lit(&app, &acces).await, StatusCode::OK);
    assert!(sur_le_site(&mut mac).await);

    let (neuf, suivant) = paire(changer(&app, &acces, PASSWORD, NOUVEAU).await);
    assert_eq!(lit(&app, &neuf).await, StatusCode::OK);
    for ancien in [&acces, &autre] {
        assert_eq!(lit(&app, ancien).await, StatusCode::UNAUTHORIZED);
    }
    refuse(renouveler(&app, &renouvellement).await);
    assert!(!sur_le_site(&mut mac).await);
    assert_eq!(
        page_note(&mut vue, note, None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(lit(&app, &bob).await, StatusCode::OK);
    // L'ancien jeton rejoué n'a pas coupé le nouveau.
    let (neuf, _) = paire(renouveler(&app, &suivant).await);
    let (_, appareils) = appel(&app, &neuf, Method::GET, "/appareils", None).await;
    assert_eq!(appareils.as_array().unwrap().len(), 1, "{appareils}");
    assert_eq!(appareils[0]["courant"], true);
    // Ni les 90 jours d'une école ni la dernière vraie connexion ne repartent.
    let apres = "SELECT cree_le + connecte_le FROM app_autorisations ORDER BY id DESC LIMIT 1";
    assert_eq!(nombre(&app, apres).await, avant);

    let ancien = app.client().login(ALICE, PASSWORD).await;
    assert_ne!(ancien.status, StatusCode::SEE_OTHER);
    let nouveau = app.client().login(ALICE, NOUVEAU).await;
    assert_eq!(nouveau.status, StatusCode::SEE_OTHER);
}

/// Deux changements à la fois : un seul passe, un seul téléphone reste.
#[tokio::test]
async fn deux_changements_simultanes_ne_laissent_qu_un_telephone() {
    let app = TestApp::new().await;
    let (acces, _) = telephone(&app, BOB).await;
    let (un, deux) = tokio::join!(
        changer(&app, &acces, PASSWORD, NOUVEAU),
        changer(&app, &acces, PASSWORD, "un autre mot de passe"),
    );
    let (gagnant, perdant) = if un.0 == StatusCode::OK {
        (un, deux)
    } else {
        (deux, un)
    };
    assert!(
        [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&perdant.0),
        "{perdant:?}"
    );
    assert_eq!(lit(&app, &paire(gagnant).0).await, StatusCode::OK);
    assert_eq!(
        nombre(&app, "SELECT count(*) FROM app_autorisations").await,
        1
    );
}

/// Un jeton volé, sans le mot de passe : ni le compte, ni sa suppression. Les
/// essais sont comptés, et ceux de l'app avec ceux de la page de connexion.
#[tokio::test]
async fn un_jeton_vole_ne_prend_pas_le_compte() {
    let app = TestApp::new().await;
    let id = app.user_id(BOB).await;
    let (acces, _) = telephone(&app, BOB).await;
    let sans_preuve = supprimer(&app, &acces, json!({ "compte": id })).await;
    assert_eq!(sans_preuve.0, StatusCode::FORBIDDEN, "{}", sans_preuve.1);
    assert_eq!(
        changer(&app, &acces, "faux", NOUVEAU).await.0,
        StatusCode::FORBIDDEN
    );
    // Deux essais faits sur cinq (un de plus revient toutes les 12 secondes).
    let sans_adresse = std::net::IpAddr::from([0, 0, 0, 0]);
    let restants = (0..10)
        .filter(|_| app.state.connexions.essai(sans_adresse, BOB).is_ok())
        .count();
    assert!(restants <= 4, "{restants}");
    // Même le bon mot de passe attend, sur les deux routes.
    assert_eq!(
        changer(&app, &acces, PASSWORD, NOUVEAU).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    let juste = json!({ "compte": id, "mot_de_passe": PASSWORD });
    assert_eq!(
        supprimer(&app, &acces, juste).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(lit(&app, &acces).await, StatusCode::OK);

    // Le propriétaire, lui, se connecte toujours, et reprend tout.
    appel(
        &app,
        &acces,
        Method::PUT,
        "/compte/nom-utilisateur",
        Some(json!({ "nom": "voleur" })),
    )
    .await;
    let mut proprietaire = app.logged_in(BOB).await;
    proprietaire
        .post("/settings/sessions/revoke-others", &[])
        .await;
    assert_eq!(lit(&app, &acces).await, StatusCode::UNAUTHORIZED);
    assert!(sur_le_site(&mut proprietaire).await);
}

/// Un compte sans mot de passe : l'app n'en pose pas un premier, et la
/// suppression veut une connexion récente, que le renouvellement ne donne pas.
#[tokio::test]
async fn sans_mot_de_passe_il_faut_une_connexion_recente() {
    let app = TestApp::new().await;
    let id = app.user_id(BOB).await;
    let (_, renouvellement) = telephone(&app, BOB).await;
    executer(
        &app,
        &format!("UPDATE users SET password_hash = NULL WHERE id = {id}"),
    )
    .await;
    vieillir_la_connexion(&app).await;
    let (acces, _) = paire(renouveler(&app, &renouvellement).await);
    for actuel in ["", PASSWORD] {
        assert_eq!(
            changer(&app, &acces, actuel, NOUVEAU).await.0,
            StatusCode::CONFLICT
        );
    }
    let corps = json!({ "compte": id, "mot_de_passe": PASSWORD });
    let (statut, refus) = supprimer(&app, &acces, corps).await;
    assert_eq!(statut, StatusCode::FORBIDDEN);
    assert!(
        refus["error"]
            .as_str()
            .unwrap()
            .starts_with("Reconnecte-toi")
    );
    assert!(existe(&app, BOB).await);
    let sans = "SELECT count(*) FROM users WHERE password_hash IS NULL";
    assert_eq!(nombre(&app, sans).await, 1);
}

#[tokio::test]
async fn supprimer_son_compte_avec_son_mot_de_passe() {
    let (app, a, _) = deux_ecoles().await;
    dashu::appli::regler(&app.state.db, a, true).await.unwrap();
    // L'administrateur de l'instance : refus, comme sur le site.
    let (alice, _) = telephone(&app, ALICE).await;
    let id = app.user_id(ALICE).await;
    let corps = json!({ "compte": id, "mot_de_passe": PASSWORD });
    let (statut, refus) = supprimer(&app, &alice, corps).await;
    assert_eq!(statut, StatusCode::FORBIDDEN);
    assert_eq!(
        refus["error"],
        "Le compte administrateur ne se supprime pas."
    );

    for email in [BOB, A1] {
        let id = app.user_id(email).await;
        let (acces, renouvellement) = telephone(&app, email).await;
        // Un autre compte que celui affiché, un mot de passe faux, un corps vide.
        let autre = json!({ "compte": id + 1, "mot_de_passe": PASSWORD });
        assert_eq!(supprimer(&app, &acces, autre).await.0, StatusCode::CONFLICT);
        let faux = json!({ "compte": id, "mot_de_passe": "faux" });
        assert_eq!(supprimer(&app, &acces, faux).await.0, StatusCode::FORBIDDEN);
        assert_eq!(
            supprimer(&app, &acces, json!({})).await.0,
            StatusCode::BAD_REQUEST
        );
        assert!(existe(&app, email).await);

        let corps = json!({ "compte": id, "mot_de_passe": PASSWORD });
        let (statut, recu) = supprimer(&app, &acces, corps.clone()).await;
        assert_eq!(statut, StatusCode::NO_CONTENT, "{recu}");
        assert!(!existe(&app, email).await);
        // Réponse perdue : la même demande dit que le téléphone est déconnecté.
        assert_eq!(
            supprimer(&app, &acces, corps).await.0,
            StatusCode::UNAUTHORIZED
        );
        refuse(renouveler(&app, &renouvellement).await);
    }
    assert!(existe(&app, ALICE).await);
    assert_eq!(
        nombre(&app, "SELECT count(*) FROM app_autorisations").await,
        1
    );
}

/// Essai fini : le compte se règle et se supprime encore, rien d'autre.
#[tokio::test]
async fn en_lecture_seule_le_compte_se_regle_encore() {
    let app = TestApp::new().await.avec_paiement().await;
    let id = app.user_id(BOB).await;
    let (acces, _) = telephone(&app, BOB).await;
    executer(
        &app,
        &format!("UPDATE users SET essai_jusqu_au = 1, username = NULL WHERE id = {id}"),
    )
    .await;
    let tache = Some(json!({ "title": "Réviser", "space": "perso" }));
    assert_eq!(
        appel(&app, &acces, Method::POST, "/tasks", tache).await.0,
        StatusCode::FORBIDDEN
    );
    for (methode, chemin, corps) in [
        (
            Method::PUT,
            "/compte/nom-utilisateur",
            json!({ "nom": "bob.b" }),
        ),
        (
            Method::PATCH,
            "/compte/visibilite",
            json!({ "trouvable": false }),
        ),
    ] {
        let (statut, recu) = appel(&app, &acces, methode, chemin, Some(corps)).await;
        assert_eq!(statut, StatusCode::OK, "{chemin} {recu}");
    }
    let (acces, _) = paire(changer(&app, &acces, PASSWORD, NOUVEAU).await);
    let corps = json!({ "compte": id, "mot_de_passe": NOUVEAU });
    assert_eq!(
        supprimer(&app, &acces, corps).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(!existe(&app, BOB).await);
}

/// Un compte suspendu n'a plus l'app ; il part par le site (`PERMIS_SUSPENDU`).
#[tokio::test]
async fn un_compte_suspendu_part_par_le_site() {
    let app = TestApp::new().await;
    let id = app.user_id(BOB).await;
    let (acces, _) = telephone(&app, BOB).await;
    executer(
        &app,
        &format!(
            "UPDATE users SET suspended_at = 1, session_epoch = session_epoch + 1 WHERE id = {id}"
        ),
    )
    .await;
    let corps = json!({ "compte": id, "mot_de_passe": PASSWORD });
    assert_eq!(
        supprimer(&app, &acces, corps).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert!(existe(&app, BOB).await);
}

#[tokio::test]
async fn les_appareils_se_listent_et_se_deconnectent() {
    let app = TestApp::new().await;
    let mut mac = app.logged_in(ALICE).await;
    mac.with_header("user-agent", MAC)
        .get("/settings/compte")
        .await;
    let (acces, _) = telephone(&app, ALICE).await;
    let (autre, _) = telephone(&app, ALICE).await;
    let (bob, _) = telephone(&app, BOB).await;
    let lister = async |acces: &str| {
        let (statut, liste) = appel(&app, acces, Method::GET, "/appareils", None).await;
        assert_eq!(statut, StatusCode::OK, "{liste}");
        liste.as_array().unwrap().clone()
    };
    let retirer = async |acces: &str, id: &str| {
        let chemin = format!("/appareils/{id}");
        appel(&app, acces, Method::DELETE, &chemin, None).await.0
    };
    let id = |appareil: &Value| appareil["id"].as_str().unwrap().to_string();

    let liste = lister(&acces).await;
    let courants: Vec<&Value> = liste.iter().filter(|a| a["courant"] == true).collect();
    assert_eq!(courants.len(), 1, "{liste:?}");
    let ici = id(courants[0]);
    let telephones: Vec<&Value> = liste.iter().filter(|a| a["sorte"] == "telephone").collect();
    assert_eq!(telephones.len(), 2, "{liste:?}");
    let la_bas = id(telephones.iter().find(|a| id(a) != ici).unwrap());
    let site = liste.iter().find(|a| a["nom"] == "Mac · Safari").unwrap();
    assert_eq!(site["sorte"], "navigateur");
    let site = id(site);

    // D'un autre compte ou illisible : 404, et rien ne tombe.
    for inconnu in [
        la_bas.as_str(),
        site.as_str(),
        "app-x",
        "app",
        "autre-1",
        "1",
    ] {
        assert_eq!(
            retirer(&bob, inconnu).await,
            StatusCode::NOT_FOUND,
            "{inconnu}"
        );
    }
    assert_eq!(retirer(&acces, &ici).await, StatusCode::CONFLICT);
    assert!(sur_le_site(&mut mac).await);
    assert_eq!(lit(&app, &autre).await, StatusCode::OK);

    for appareil in [&la_bas, &site] {
        assert_eq!(retirer(&acces, appareil).await, StatusCode::NO_CONTENT);
        assert_eq!(retirer(&acces, appareil).await, StatusCode::NOT_FOUND);
    }
    assert_eq!(lit(&app, &autre).await, StatusCode::UNAUTHORIZED);
    assert!(!sur_le_site(&mut mac).await);
    assert_eq!(lister(&acces).await.len(), liste.len() - 2);

    // Un compte n'en retire pas à la chaîne, sans gêner les autres.
    let mut statuts = Vec::new();
    for _ in 0..10 {
        statuts.push(retirer(&bob, "app-999999").await);
    }
    assert_eq!(statuts[9], StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(retirer(&acces, &la_bas).await, StatusCode::NOT_FOUND);
    lister(&bob).await;
}

/// Compte Microsoft seul : la page de l'app fait vraiment se reconnecter, après
/// un geste, puis la suppression passe.
#[tokio::test]
async fn un_compte_microsoft_se_reconnecte_puis_se_supprime() {
    const ELEVE: &str = "eleve@ecole-a.test";
    let p = microsoft::pilote().await;
    let app = &p.app;
    dashu::appli::regler(&app.state.db, p.a, true)
        .await
        .unwrap();
    let mut eleve = app.client();
    demander(&mut eleve).await;
    let depart = microsoft::partir(&mut eleve).await;
    assert_eq!(depart.param("prompt").as_deref(), Some("select_account"));
    let identite = microsoft::membre_a(&p, &depart, "oid-1", ELEVE);
    microsoft::revenir(&p, &mut eleve, &depart, &identite).await;
    microsoft::creer(&mut eleve, true).await;
    let (acces, _) = connecter(app, &mut eleve).await;
    let corps = json!({ "compte": app.user_id(ELEVE).await });
    vieillir_la_connexion(app).await;
    let il_y_a_onze_minutes = dashu::time::now() - 660;
    ecrire_session(app, &eleve, "signed_in_at", il_y_a_onze_minutes).await;
    assert_eq!(
        supprimer(app, &acces, corps.clone()).await.0,
        StatusCode::FORBIDDEN
    );

    // Ouvrir l'adresse ne déconnecte personne ; « Continuer » n'y est pas.
    let reauth = format!(
        "{}&reauth=1",
        adresse(CHALLENGE, "etat-de-l-app-0123456789", "essai")
    );
    let page = eleve.with_header("user-agent", IPHONE).get(&reauth).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.body);
    assert!(page.body.contains("value=\"reconnecter\""), "{}", page.body);
    assert!(!page.body.contains("value=\"continuer\""));
    assert_ne!(eleve.get("/settings/compte").await.location(), "/login");

    let r = toucher(&mut eleve, &page, "reconnecter").await;
    assert_eq!(r.location(), "/login", "{}", r.body);
    assert_eq!(eleve.get("/settings/compte").await.location(), "/login");
    // Microsoft répond d'abord avec sa session ouverte ce matin : ce n'est pas
    // une reconnexion. Puis avec une vraie (son horloge avance un peu).
    let maintenant = dashu::time::now();
    let mut page = None;
    for (auth_time, bouton) in [
        (maintenant - 4 * 3600, "value=\"reconnecter\""),
        (maintenant + 30, "value=\"continuer\""),
    ] {
        let depart = microsoft::partir(&mut eleve).await;
        assert_eq!(depart.param("prompt").as_deref(), Some("login"));
        assert_eq!(depart.param("max_age").as_deref(), Some("0"));
        let mut identite = microsoft::membre_a(&p, &depart, "oid-1", ELEVE);
        identite.auth_time = Some(auth_time);
        let r = microsoft::revenir(&p, &mut eleve, &depart, &identite).await;
        assert_eq!(r.location(), "/app/connexion", "{}", r.body);
        let vue = eleve
            .with_header("user-agent", IPHONE)
            .get("/app/connexion")
            .await;
        assert!(vue.body.contains(bouton), "{}", vue.body);
        if bouton.contains("reconnecter") {
            toucher(&mut eleve, &vue, "reconnecter").await;
        }
        page = Some(vue);
    }
    let page = page.unwrap();
    let code = code_de(&toucher(&mut eleve, &page, "continuer").await);
    let (neuf, _) = paire(echanger(app, &code, VERIFIER).await);
    let derniere = "SELECT max(connecte_le) FROM app_autorisations";
    assert!(nombre(app, derniere).await <= dashu::time::now());

    // L'ancien jeton n'y gagne rien ; le neuf suffit.
    assert_eq!(
        supprimer(app, &acces, corps.clone()).await.0,
        StatusCode::FORBIDDEN
    );
    let (statut, recu) = supprimer(app, &neuf, corps).await;
    assert_eq!(statut, StatusCode::NO_CONTENT, "{recu}");
    assert!(!existe(app, ELEVE).await);
}
