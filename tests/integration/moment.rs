//! Un moment et son fil (src/dashboard/jour/moment.rs) : la page d'un événement,
//! sa note qui le suit, la dernière fois, ce qu'on note pour la prochaine, et le
//! sujet corrigé.

use crate::common::{ALICE, BOB, Client, TestApp, between, note_id};
use axum::http::StatusCode;
use chrono::Days;
use dashu::calendar::ical::ParsedEvent;
use dashu::calendar::sync;
use dashu::time;

/// 14 h à Paris, `n` jours après aujourd'hui.
pub fn a_14h(n: i64) -> i64 {
    let jour = time::paris_date(time::now()) + chrono::Duration::days(n);
    // Pas `day_start + 14 h` : le 28 mars, cela ferait 15 h.
    time::local_to_ts(jour.and_hms_opt(14, 0, 0).unwrap(), time::PARIS)
}

pub fn cours(uid: &str, titre: &str, debut: i64) -> ParsedEvent {
    ParsedEvent {
        uid: uid.into(),
        title: titre.into(),
        location: "B12".into(),
        starts_at: debut,
        ends_at: debut + 7200,
        all_day: false,
    }
}

async fn source(app: &TestApp, email: &str, espace: i64) -> i64 {
    sqlx::query(
        "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at)
         VALUES (?, ?, 'École', 'http://127.0.0.1:1/a.ics', 0)",
    )
    .bind(app.user_id(email).await)
    .bind(espace)
    .execute(&app.state.db)
    .await
    .unwrap()
    .last_insert_rowid()
}

/// Une relecture : tout est effacé, puis recréé.
pub async fn relire(app: &TestApp, source: i64, cours: &[ParsedEvent]) {
    sync::store(&app.state.db, source, cours, time::now())
        .await
        .unwrap();
}

async fn evenement(app: &TestApp, email: &str, espace: i64, titre: &str, debut: i64) -> i64 {
    sqlx::query(
        "INSERT INTO events (user_id, space_id, title, location, starts_at, ends_at, all_day, created_at, updated_at)
         VALUES (?, ?, ?, '', ?, ?, 0, 0, 0)",
    )
    .bind(app.user_id(email).await)
    .bind(espace)
    .bind(titre)
    .bind(debut)
    .bind(debut + 3600)
    .execute(&app.state.db)
    .await
    .unwrap()
    .last_insert_rowid()
}

/// Ce que l'adresse garde d'un titre.
pub fn empreinte(titre: &str) -> String {
    dashu::auth::tokens::hash(titre)[..12].to_string()
}

pub fn q(suite: &str, espace: i64, titre: &str, debut: i64) -> String {
    let empreinte = empreinte(titre);
    format!("/moment{suite}?espace={espace}&debut={debut}&empreinte={empreinte}")
}

/// La page du moment, les apostrophes et les espaces rendues.
pub async fn page(client: &mut Client, espace: i64, titre: &str, debut: i64) -> String {
    let r = client.get(&q("", espace, titre, debut)).await;
    assert_eq!(r.status, StatusCode::OK, "{titre}");
    r.body.replace("&#39;", "'").replace('\u{a0}', " ")
}

pub async fn prendre(client: &mut Client, espace: i64, titre: &str, debut: i64) -> i64 {
    let r = client
        .post(
            "/widgets/aujourdhui/note",
            &[
                ("espace", &espace.to_string()),
                ("debut", &debut.to_string()),
                ("empreinte", &empreinte(titre)),
            ],
        )
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER, "{titre}");
    note_id(&r)
}

pub async fn enregistrer(client: &mut Client, note: i64, titre: &str, texte: &str) {
    let r = client
        .post(
            &format!("/notes/{note}"),
            &[("title", titre), ("body_md", texte)],
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
}

async fn nombre(app: &TestApp, table: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT count(*) FROM {table}"))
        .fetch_one(&app.state.db)
        .await
        .unwrap()
}

pub fn ouvre(page: &str, note: i64) -> bool {
    page.contains(&format!(
        r#"<a class="btn btn-primary" href="/notes/{note}?ecrire=1">Ouvrir ma note</a>"#
    ))
}

const RESEAUX: &str = "RESEAUX - MARTIN P. - B12";

#[tokio::test]
async fn la_note_suit_son_moment_renomme_relu_deplace_annule() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let s = source(&app, ALICE, ecole).await;
    let (avant, ici, apres) = (a_14h(-7), a_14h(0), a_14h(2));
    let trois = |milieu| {
        [
            cours("a", RESEAUX, avant),
            cours("b", RESEAUX, milieu),
            cours("c", "RESEAUX - DURAND J. - A03", apres),
        ]
    };
    relire(&app, s, &trois(ici)).await;

    let p = page(&mut alice, ecole, RESEAUX, ici).await;
    assert!(p.contains("<h1>RESEAUX</h1>") && p.contains(">MARTIN P.</p>"));
    assert!(p.contains("Aujourd'hui · 14:00 – 16:00") && p.contains("Matière : RESEAUX"));
    assert!(p.contains("Prendre des notes") && p.contains("Pas de note la dernière fois."));

    let note = prendre(&mut alice, ecole, RESEAUX, ici).await;
    let (titre, texte) = app.note_text(note).await;
    assert!(titre.starts_with("RESEAUX – "), "{titre}");
    assert!(texte.contains("Lieu : B12") && !texte.contains("première fois"));
    enregistrer(
        &mut alice,
        note,
        "Les VLAN",
        "Un port **trunk** porte tout.",
    )
    .await;

    // Renommée, puis l'agenda relu : les lignes ont changé d'identifiant.
    relire(&app, s, &trois(ici)).await;
    assert!(ouvre(&page(&mut alice, ecole, RESEAUX, ici).await, note));
    let jour = alice.get_fragment("/widgets/aujourdhui").await.body;
    // Avant 16 h, le cours est en tête et sa note s'ouvre prête à écrire ; après, il est dans les cours terminés.
    assert!(
        jour.contains(&format!(r#"href="/notes/{note}""#))
            || jour.contains(&format!(r#"href="/notes/{note}?ecrire=1""#))
    );
    assert!(jour.contains(r#"href="/moment?espace="#));

    // Déplacée à demain : la note suit, et n'est plus à l'ancienne heure.
    let demain = a_14h(1) + 3600;
    relire(&app, s, &trois(demain)).await;
    assert!(ouvre(&page(&mut alice, ecole, RESEAUX, demain).await, note));
    let vieille = alice.get(&q("", ecole, RESEAUX, ici)).await;
    assert_eq!(vieille.status, StatusCode::NOT_FOUND);
    assert_eq!(prendre(&mut alice, ecole, RESEAUX, demain).await, note);

    // Annulée : la note reste, et c'est « la dernière fois » de la suivante.
    let [a, _, c] = trois(demain);
    relire(&app, s, &[a, c]).await;
    let p = page(&mut alice, ecole, "RESEAUX - DURAND J. - A03", apres).await;
    let derniere = between(&p, "La dernière fois", "</section>").unwrap();
    assert!(derniere.contains("Les VLAN") && derniere.contains("Un port trunk porte tout."));
    assert!(derniere.contains(&format!(r#"href="/notes/{note}""#)));

    // Rien de tout cela n'a touché la note.
    let attendu = (
        "Les VLAN".to_string(),
        "Un port **trunk** porte tout.".to_string(),
    );
    assert_eq!(app.note_text(note).await, attendu);
    assert_eq!(nombre(&app, "notes").await, 1);
}

#[tokio::test]
async fn ce_qu_on_note_pour_la_prochaine_fois_y_revient() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let s = source(&app, ALICE, ecole).await;
    let (ici, apres) = (a_14h(0), a_14h(2));
    relire(
        &app,
        s,
        &[
            cours("b", RESEAUX, ici),
            cours("x", "ANGLAIS", a_14h(1)),
            cours("c", RESEAUX, apres),
        ],
    )
    .await;
    let note = prendre(&mut alice, ecole, RESEAUX, ici).await;
    assert!(
        app.note_text(note)
            .await
            .1
            .contains("C'est la première fois : rien à rappeler.")
    );

    let r = alice
        .post(
            &q("/tache", ecole, RESEAUX, ici),
            &[("titre", " Finir le TP *3* ")],
        )
        .await;
    assert_eq!(r.status, StatusCode::OK);
    let suite = between(&r.body, "Pour la prochaine fois", "</section>").unwrap();
    assert!(suite.contains("Finir le TP *3*") && suite.contains("Datée toute seule"));
    let (id, due, espace): (i64, String, i64) =
        sqlx::query_as("SELECT id, due_date, space_id FROM tasks")
            .fetch_one(&app.state.db)
            .await
            .unwrap();
    let jour = time::paris_date(apres).format("%Y-%m-%d").to_string();
    assert_eq!((due, espace), (jour, ecole));
    // Une tâche comme les autres, et rien pour un titre vide.
    assert!(
        alice
            .get("/e/ecole/tasks")
            .await
            .body
            .contains("Finir le TP *3*")
    );
    alice
        .post(&q("/tache", ecole, RESEAUX, ici), &[("titre", "  ")])
        .await;
    assert_eq!(nombre(&app, "tasks").await, 1);

    // La fois d'après : à faire ce jour-là, sur la page et dans la note préparée.
    let p = page(&mut alice, ecole, RESEAUX, apres).await;
    let ce_jour = between(&p, "Pour ce jour-là", "</section>").unwrap();
    assert!(ce_jour.contains("Finir le TP *3*"));
    // Rien pour un autre sujet.
    let anglais = page(&mut alice, ecole, "ANGLAIS", a_14h(1)).await;
    assert!(!anglais.contains("Finir le TP"));
    assert!(anglais.contains("C'est la première fois."));

    enregistrer(&mut alice, note, "Les VLAN", "Trois ports.").await;
    let suivante = prendre(&mut alice, ecole, RESEAUX, apres).await;
    let texte = app.note_text(suivante).await.1;
    assert!(texte.contains("- Finir le TP \\*3\\*"), "{texte}");
    assert!(
        texte.contains(&format!(":** Trois ports. [Ouvrir la note](/notes/{note})")),
        "{texte}"
    );
    assert!(texte.ends_with("\n## Pendant\n\n## À faire"), "{texte}");
    // La page de la note s'ouvre, et le rail parle du moment.
    let r = alice.get(&format!("/e/ecole/notes/{suivante}")).await;
    assert_eq!(r.status, StatusCode::OK);

    // Cochée depuis la page : elle reste visible, faite.
    let r = alice
        .post(
            &q("/coche", ecole, RESEAUX, apres),
            &[("tache", &id.to_string())],
        )
        .await;
    assert!(r.body.contains(r#"aria-checked="true""#));
    // Rouvrir ne réécrit rien.
    assert_eq!(prendre(&mut alice, ecole, RESEAUX, apres).await, suivante);
    assert_eq!(app.note_text(suivante).await.1, texte);
}

#[tokio::test]
async fn la_note_du_moment_en_cours_s_ouvre_prete_a_ecrire() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let s = source(&app, ALICE, ecole).await;
    let (ici, demain) = (time::now() - 600, a_14h(1));
    relire(
        &app,
        s,
        &[cours("a", RESEAUX, ici), cours("b", "ANGLAIS", demain)],
    )
    .await;
    const PRETE: &str = r#"data-mode="edition" data-ecrire="Pendant""#;
    let note = prendre(&mut alice, ecole, RESEAUX, ici).await;
    let adresse = format!("/e/ecole/notes/{note}");
    let prete = format!("{adresse}?ecrire=1");
    assert!(alice.get(&prete).await.body.contains(PRETE));
    // Depuis un autre espace, on arrive au même endroit.
    let r = alice
        .get(&format!("/e/entreprise/notes/{note}?ecrire=1"))
        .await;
    assert_eq!(r.location(), prete);
    // Ouverte d'ailleurs, ou pour un cours qui n'a pas commencé : comme avant.
    let lecture = alice.get(&adresse).await.body;
    assert!(lecture.contains(r#"data-mode="lecture""#) && !lecture.contains("data-ecrire"));
    let autre = prendre(&mut alice, ecole, "ANGLAIS", demain).await;
    let r = alice.get(&format!("/e/ecole/notes/{autre}?ecrire=1")).await;
    assert!(r.body.contains(r#"data-mode="lecture""#));
    // Déjà écrite : elle se lit d'abord.
    let (titre, texte) = app.note_text(note).await;
    let texte = texte.replace("## Pendant\n", "## Pendant\n\nTrois ports.\n");
    enregistrer(&mut alice, note, &titre, &texte).await;
    assert!(!alice.get(&prete).await.body.contains("data-ecrire"));
}

#[tokio::test]
async fn la_note_mene_a_son_moment_et_a_faire_donne_une_tache() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let s = source(&app, ALICE, ecole).await;
    let (ici, apres) = (a_14h(0), a_14h(2));
    let seances = [cours("b", RESEAUX, ici), cours("c", RESEAUX, apres)];
    relire(&app, s, &seances).await;
    let note = prendre(&mut alice, ecole, RESEAUX, ici).await;
    let adresse = format!("/e/ecole/notes/{note}");
    // L'agenda relu, ses lignes ont changé d'identifiant : le lien tient.
    relire(&app, s, &seances).await;
    let p = alice.get(&adresse).await.body;
    let lien = q("", ecole, RESEAUX, ici).replace('&', "&#38;");
    assert!(
        p.contains(&format!(r#"class="note-moment" href="{lien}""#)),
        "{p}"
    );
    assert!(p.contains(&format!(r#"data-tache-url="/notes/{note}/tache""#)));

    let tache = format!("/notes/{note}/tache");
    let dit = |r: crate::common::TestResponse| r.body.replace('\u{a0}', " ");
    let r = alice.post(&tache, &[("titre", " Finir le TP ")]).await;
    assert_eq!(r.status, StatusCode::OK);
    let jour = time::paris_date(apres);
    let attendu = format!("Tâche créée pour {}", time::weekday_day_month(jour));
    assert!(dit(r).starts_with(&attendu));
    let due: String = sqlx::query_scalar("SELECT due_date FROM tasks WHERE title = 'Finir le TP'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(due, jour.format("%Y-%m-%d").to_string());
    // Le même texte une seconde fois : pas de doublon, et c'est dit.
    let r = alice.post(&tache, &[("titre", "Finir le TP")]).await;
    assert_eq!(dit(r), "Cette tâche existe déjà.");
    let r = alice.post(&tache, &[("titre", "  ")]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(nombre(&app, "tasks").await, 1);
    // Le moment la montre, comme une chose notée sur sa page.
    let suite = page(&mut alice, ecole, RESEAUX, ici).await;
    let suite = between(&suite, "Pour la prochaine fois", "</section>").unwrap();
    assert!(suite.contains("Finir le TP"));

    // Un autre compte, une note sans moment : rien.
    let mut bob = app.logged_in(BOB).await;
    let r = bob.post(&tache, &[("titre", "Intrus")]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    relire(&app, s, &[]).await;
    let p = alice.get(&adresse).await.body;
    assert!(!p.contains("note-moment") && !p.contains("data-tache-url"));
    let r = alice.post(&tache, &[("titre", "Trop tard")]).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(nombre(&app, "tasks").await, 1);
}

#[tokio::test]
async fn une_serie_garde_une_note_par_date_meme_si_l_heure_change() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let s = source(&app, ALICE, ecole).await;
    let titre = "ANGLAIS";
    let serie = |decalage: i64| -> Vec<ParsedEvent> {
        [-7, 0, 7]
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let debut = a_14h(*n) + decalage;
                let uid = if i == 0 {
                    "s".into()
                } else {
                    format!("s#{debut}")
                };
                cours(&uid, titre, debut)
            })
            .collect()
    };
    relire(&app, s, &serie(0)).await;
    let mut notes = Vec::new();
    for n in [-7, 0, 7] {
        let id = prendre(&mut alice, ecole, titre, a_14h(n)).await;
        enregistrer(&mut alice, id, &format!("Leçon {n}"), "").await;
        notes.push(id);
    }
    assert_eq!(nombre(&app, "notes").await, 3);

    // Toute la série commence une heure plus tard : les `uid` changent aussi.
    relire(&app, s, &serie(3600)).await;
    for (n, id) in [-7, 0, 7].iter().zip(&notes) {
        let p = page(&mut alice, ecole, titre, a_14h(*n) + 3600).await;
        assert!(ouvre(&p, *id), "séance {n}");
    }

    // Une séance déplacée garde son `uid` : sa note la suit.
    let mut deplacee = serie(3600);
    deplacee[2].starts_at += 86_400;
    deplacee[2].ends_at += 86_400;
    let debut = deplacee[2].starts_at;
    relire(&app, s, &deplacee).await;
    assert!(ouvre(
        &page(&mut alice, ecole, titre, debut).await,
        notes[2]
    ));

    // Le flux oublie la première séance : `s` désigne maintenant une autre
    // date, qui ne prend pas la note de la première.
    let mut reste = serie(3600).split_off(1);
    reste[0].uid = "s".into();
    relire(&app, s, &reste).await;
    assert!(ouvre(
        &page(&mut alice, ecole, titre, a_14h(0) + 3600).await,
        notes[1]
    ));
}

#[tokio::test]
async fn une_note_d_avant_est_reconnue_puis_liee() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let s = source(&app, ALICE, ecole).await;
    let (avant, ici) = (a_14h(-7), a_14h(0));
    relire(
        &app,
        s,
        &[cours("a", RESEAUX, avant), cours("b", RESEAUX, ici)],
    )
    .await;
    let mut anciennes = Vec::new();
    for debut in [avant, ici] {
        alice.get("/e/ecole/notes").await;
        let r = alice.post("/notes", &[]).await;
        let id = note_id(&r);
        let date = time::date_long(time::paris_date(debut));
        let titre = format!("Reseaux – {}", date.split_once(' ').unwrap().1);
        enregistrer(&mut alice, id, &titre, "Écrite avant.").await;
        anciennes.push(id);
    }
    assert_eq!(nombre(&app, "moment_liens").await, 0);

    let p = page(&mut alice, ecole, RESEAUX, ici).await;
    assert!(ouvre(&p, anciennes[1]));
    assert!(p.contains(&format!(r#"href="/notes/{}""#, anciennes[0])));
    assert!(p.contains("Écrite avant."));
    // Vue une fois, elle tient : on peut la renommer.
    enregistrer(
        &mut alice,
        anciennes[1],
        "Tout autre chose",
        "Écrite avant.",
    )
    .await;
    assert!(ouvre(
        &page(&mut alice, ecole, RESEAUX, ici).await,
        anciennes[1]
    ));
    assert_eq!(prendre(&mut alice, ecole, RESEAUX, ici).await, anciennes[1]);
    assert_eq!(nombre(&app, "notes").await, 2);
}

#[tokio::test]
async fn deux_touchers_rapproches_font_une_seule_note() {
    let app = TestApp::new().await;
    let mut un = app.logged_in(ALICE).await;
    let mut deux = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let s = source(&app, ALICE, ecole).await;
    let tous: Vec<ParsedEvent> = (0..15)
        .map(|n| cours(&format!("u{n}"), "MATHS", a_14h(n)))
        .collect();
    relire(&app, s, &tous).await;
    for n in 0..15 {
        let (a, b) = tokio::join!(
            prendre(&mut un, ecole, "MATHS", a_14h(n)),
            prendre(&mut deux, ecole, "MATHS", a_14h(n)),
        );
        assert_eq!(a, b, "tour {n}");
        assert_eq!(nombre(&app, "notes").await, n + 1);
    }
    assert_eq!(nombre(&app, "moment_liens").await, 15);
}

#[tokio::test]
async fn le_moment_d_un_autre_compte_n_existe_pas() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    let slug = app.share_space(ALICE, "ecole", BOB).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let perso = app.space_id(ALICE, "perso").await;
    let ici = a_14h(0);
    // Un événement reste à son auteur, même dans un espace partagé.
    evenement(&app, ALICE, ecole, "Oral blanc", ici).await;
    evenement(&app, ALICE, perso, "Dentiste", ici).await;
    alice
        .post(
            &q("/tache", perso, "Dentiste", ici),
            &[("titre", "Carte vitale")],
        )
        .await;
    let tache: i64 = sqlx::query_scalar("SELECT id FROM tasks")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let tache = tache.to_string();
    let bob_ecole = app.space_id(BOB, "ecole").await;
    evenement(&app, BOB, bob_ecole, "À Bob", ici).await;

    bob.get(&format!("/e/{slug}/")).await;
    for (espace, titre) in [(ecole, "Oral blanc"), (perso, "Dentiste")] {
        for (suite, champ) in [
            ("/tache", ("titre", "x")),
            ("/coche", ("tache", tache.as_str())),
            ("/sujet", ("sujet", "x")),
        ] {
            let r = bob.post(&q(suite, espace, titre, ici), &[champ]).await;
            assert_eq!(r.status, StatusCode::NOT_FOUND, "{suite} {titre}");
        }
        let r = bob.get(&q("", espace, titre, ici)).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{titre}");
        let form = [
            ("espace", espace.to_string()),
            ("debut", ici.to_string()),
            ("empreinte", empreinte(titre)),
        ];
        let form: Vec<(&str, &str)> = form.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let r = bob.post("/widgets/aujourdhui/note", &form).await;
        assert_eq!(r.status, StatusCode::NOT_FOUND, "{titre}");
    }
    // Ni la tâche d'Alice, depuis un moment à lui.
    let r = bob
        .post(&q("/coche", bob_ecole, "À Bob", ici), &[("tache", &tache)])
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(nombre(&app, "notes").await, 0);
    assert_eq!(nombre(&app, "tasks").await, 1);
    assert_eq!(nombre(&app, "moment_sujets").await, 0);
    let faite: bool = sqlx::query_scalar("SELECT done FROM tasks")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert!(!faite);
}

#[tokio::test]
async fn dans_un_espace_partage_chacun_a_son_fil() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = app.logged_in(BOB).await;
    app.share_space(ALICE, "ecole", BOB).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let (ici, apres) = (a_14h(0), a_14h(7));
    for email in [ALICE, BOB] {
        let s = source(&app, email, ecole).await;
        relire(
            &app,
            s,
            &[cours("b", RESEAUX, ici), cours("c", RESEAUX, apres)],
        )
        .await;
    }
    // La note commune se retrouve comme avant, par son titre, et chacun la garde.
    let commune = prendre(&mut alice, ecole, RESEAUX, ici).await;
    assert_eq!(prendre(&mut bob, ecole, RESEAUX, ici).await, commune);
    enregistrer(&mut alice, commune, "Notre note", "Du groupe.").await;
    assert!(ouvre(&page(&mut bob, ecole, RESEAUX, ici).await, commune));

    // En lecture seule, elle se lit, mais Bob prend ses propres notes.
    sqlx::query("UPDATE notes SET lecture_seule = 1 WHERE id = ?")
        .bind(commune)
        .execute(&app.state.db)
        .await
        .unwrap();
    let p = page(&mut bob, ecole, RESEAUX, ici).await;
    assert!(p.contains("Prendre des notes") && p.contains("Notre note"));
    let a_bob = prendre(&mut bob, ecole, RESEAUX, ici).await;
    assert_ne!(a_bob, commune);
    assert!(ouvre(&page(&mut bob, ecole, RESEAUX, ici).await, a_bob));
    assert!(ouvre(&page(&mut alice, ecole, RESEAUX, ici).await, commune));
    assert_eq!(app.note_text(commune).await.1, "Du groupe.");

    // Le sujet de Bob et ce qu'il note pour la suite ne changent rien chez Alice.
    let r = bob
        .post(&q("/sujet", ecole, RESEAUX, ici), &[("sujet", "Bloc 2")])
        .await;
    assert_eq!(r.status, StatusCode::SEE_OTHER);
    bob.post(
        &q("/tache", ecole, RESEAUX, ici),
        &[("titre", "Câble de Bob")],
    )
    .await;
    assert!(
        page(&mut bob, ecole, RESEAUX, apres)
            .await
            .contains("Matière : Bloc 2")
    );
    let p = page(&mut alice, ecole, RESEAUX, apres).await;
    assert!(p.contains("Matière : RESEAUX") && !p.contains("Câble de Bob"));

    // La note d'un espace que l'on ne lit plus n'est plus nulle part.
    sqlx::query("DELETE FROM space_members")
        .execute(&app.state.db)
        .await
        .unwrap();
    let r = bob.get(&q("", ecole, RESEAUX, ici)).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn le_sujet_se_corrige_et_survol_s_en_souvient() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let travail = app.space_id(ALICE, "entreprise").await;
    let (avant, ici, tard) = (a_14h(-14), a_14h(0), a_14h(14));
    evenement(&app, ALICE, travail, "Point - Maison Brun", avant).await;
    evenement(&app, ALICE, travail, "Point - Atelier Mésange", a_14h(-1)).await;
    let appel = evenement(&app, ALICE, travail, "Appel Mme Brun", ici).await;
    let note = prendre(&mut alice, travail, "Point - Maison Brun", avant).await;
    enregistrer(&mut alice, note, "Enseigne", "Hésite entre deux verts.").await;
    let mesange = prendre(&mut alice, travail, "Point - Atelier Mésange", a_14h(-1)).await;
    enregistrer(&mut alice, mesange, "Logo", "Sans le filet.").await;

    // Pas de cours ici : le mot est « sujet », et deux clients ne se mêlent pas.
    let p = page(&mut alice, travail, "Appel Mme Brun", ici).await;
    assert!(p.contains("Sujet : Appel Mme Brun") && p.contains("C'est la première fois."));
    assert!(!p.contains("Matière"));
    assert!(p.contains(&format!(r#"href="/calendar/events/{appel}">Modifier</a>"#)));

    // « Maison Brun » pour les deux noms : la dernière fois se retrouve.
    for (titre, debut) in [("Point - Maison Brun", avant), ("Appel Mme Brun", ici)] {
        let r = alice
            .post(
                &q("/sujet", travail, titre, debut),
                &[("sujet", "  Maison  Brun ")],
            )
            .await;
        assert_eq!(r.status, StatusCode::SEE_OTHER);
        let r = alice.follow(r).await;
        assert!(r.body.contains("Survol s&#39;en souviendra pour"));
    }
    let p = page(&mut alice, travail, "Appel Mme Brun", ici).await;
    assert!(p.contains("Sujet : Maison Brun"));
    let derniere = between(&p, "La dernière fois", "</section>").unwrap();
    assert!(derniere.contains("Hésite entre deux verts.") && !p.contains("Sans le filet."));

    // Aucune prochaine séance : une tâche sans date, et on le dit.
    let r = alice
        .post(
            &q("/tache", travail, "Appel Mme Brun", ici),
            &[("titre", "Nuanciers")],
        )
        .await;
    assert!(r.body.contains("Pas de prochaine date connue") && r.body.contains("sans date"));
    let due: Option<String> = sqlx::query_scalar("SELECT due_date FROM tasks")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(due, None);
    // Une séance ajoutée plus tard, du même nom : le sujet est retenu.
    evenement(&app, ALICE, travail, "Appel Mme Brun", tard).await;
    let p = page(&mut alice, travail, "Appel Mme Brun", tard).await;
    assert!(p.contains("Sujet : Maison Brun") && p.contains("Nuanciers"));

    // « Aucun » : le moment reste seul, avec ce qu'on a noté sur lui.
    alice
        .post(
            &q("/sujet", travail, "Appel Mme Brun", ici),
            &[("aucun", "1")],
        )
        .await;
    let p = page(&mut alice, travail, "Appel Mme Brun", ici).await;
    assert!(p.contains("Pas de sujet") && p.contains("n'a pas de sujet."));
    assert!(p.contains("Nuanciers") && !p.contains("Hésite"));
    let p = page(&mut alice, travail, "Appel Mme Brun", tard).await;
    assert!(p.contains("Pas de sujet") && !p.contains("Nuanciers"));
    // Vide sans « aucun » : rien ne change. Son propre nom : la correction part.
    alice
        .post(
            &q("/sujet", travail, "Appel Mme Brun", ici),
            &[("sujet", " ")],
        )
        .await;
    assert_eq!(nombre(&app, "moment_sujets").await, 2);
    alice
        .post(
            &q("/sujet", travail, "Appel Mme Brun", ici),
            &[("sujet", "appel mme brun")],
        )
        .await;
    assert_eq!(nombre(&app, "moment_sujets").await, 1);

    // Le compte supprimé emporte ses liens et ses corrections.
    assert!(nombre(&app, "moment_liens").await > 0);
    sqlx::query("DELETE FROM users WHERE email = ?")
        .bind(ALICE)
        .execute(&app.state.db)
        .await
        .unwrap();
    assert_eq!(nombre(&app, "moment_liens").await, 0);
    assert_eq!(nombre(&app, "moment_sujets").await, 0);
}

#[tokio::test]
async fn un_cours_annule_reste_dans_le_fil_de_sa_matiere() {
    const MATHS: &str = "MATHS - DUPONT J.";
    const ANNULE: &str = "Cours annulé : MATHS - DUPONT J.";
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let ecole = app.space_id(ALICE, "ecole").await;
    let s = source(&app, ALICE, ecole).await;
    let (avant, ici, apres) = (a_14h(-7), a_14h(1), a_14h(3));
    let trois = |uid, titre| {
        [
            cours("a", MATHS, avant),
            cours(uid, titre, ici),
            cours("c", MATHS, apres),
        ]
    };
    relire(&app, s, &trois("b", MATHS)).await;
    let faite = prendre(&mut alice, ecole, MATHS, avant).await;
    enregistrer(&mut alice, faite, "Les fractions", "On réduit d'abord.").await;
    let prete = prendre(&mut alice, ecole, MATHS, ici).await;
    enregistrer(&mut alice, prete, "Préparée", "Pour rien.").await;

    // Annulé, l'`uid` refait puis gardé : même sujet, même note, et son titre.
    for uid in ["b2", "b"] {
        relire(&app, s, &trois(uid, ANNULE)).await;
        let p = page(&mut alice, ecole, ANNULE, ici).await;
        assert!(p.contains("<h1>Cours annulé : MATHS</h1>") && p.contains("Matière : MATHS"));
        assert!(!p.contains(r#"value="Cours annulé"#) && ouvre(&p, prete));
        let derniere = between(&p, "La dernière fois", "</section>").unwrap();
        assert!(derniere.contains("On réduit d'abord."));
    }

    // La séance suivante : la dernière fois n'est pas le cours annulé, mais sa
    // note reste dans le fil.
    let p = page(&mut alice, ecole, MATHS, apres).await;
    let derniere = between(&p, "La dernière fois", "</section>").unwrap();
    assert!(derniere.contains("On réduit d'abord.") && !derniere.contains("Pour rien."));
    let autres = between(&p, "Notes et fichiers", "</section>").unwrap();
    assert!(autres.contains(&format!(r#"href="/notes/{prete}""#)));
    // Et « la prochaine fois » non plus.
    alice
        .post(
            &q("/tache", ecole, MATHS, avant),
            &[("titre", "Exercice 4")],
        )
        .await;
    let due: String = sqlx::query_scalar("SELECT due_date FROM tasks")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    assert_eq!(due, time::paris_date(apres).to_string());

    // Un sujet déjà choisi sous le nom annulé ne change pas.
    sqlx::query(
        "INSERT INTO moment_sujets (user_id, space_id, nom, sujet)
         VALUES (?, ?, 'cours annule : maths', 'Algèbre')",
    )
    .bind(app.user_id(ALICE).await)
    .bind(ecole)
    .execute(&app.state.db)
    .await
    .unwrap();
    let sujets = async |alice: &mut Client| {
        let annule = page(alice, ecole, ANNULE, ici).await;
        let suivante = page(alice, ecole, MATHS, apres).await;
        [annule, suivante].map(|p| p.contains("Matière : Algèbre"))
    };
    assert_eq!(sujets(&mut alice).await, [true, false]);
    // Corrigé depuis la page du cours annulé : son propre nom, puis un autre,
    // qui vaut pour toute la matière.
    for (choix, attendu) in [("maths", [false, false]), ("Algèbre", [true, true])] {
        alice
            .post(&q("/sujet", ecole, ANNULE, ici), &[("sujet", choix)])
            .await;
        assert_eq!(sujets(&mut alice).await, attendu, "{choix}");
    }

    // Hors d'une école, un seul tiret reste dans le nom : même fil quand même.
    let perso = app.space_id(ALICE, "perso").await;
    evenement(&app, ALICE, perso, MATHS, avant).await;
    evenement(&app, ALICE, perso, ANNULE, ici).await;
    let p = page(&mut alice, perso, ANNULE, ici).await;
    assert!(p.contains("<h1>Cours annulé : MATHS - DUPONT J.</h1>"));
    assert!(p.contains("Sujet : MATHS - DUPONT J.") && p.contains("Pas de note la dernière fois."));
}

#[tokio::test]
async fn un_evenement_de_survol_garde_sa_note_et_l_agenda_y_mene() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let travail = app.space_id(ALICE, "entreprise").await;
    let ici = a_14h(0);
    let id = evenement(&app, ALICE, travail, "Notaire", ici).await;
    let note = prendre(&mut alice, travail, "Notaire", ici).await;
    enregistrer(&mut alice, note, "L'acte", "Signé.").await;

    // Modifié : autre jour, autre titre.
    let demain = a_14h(1);
    sqlx::query(
        "UPDATE events SET title = 'Remise des clés', starts_at = ?, ends_at = ? WHERE id = ?",
    )
    .bind(demain)
    .bind(demain + 3600)
    .bind(id)
    .execute(&app.state.db)
    .await
    .unwrap();
    assert!(ouvre(
        &page(&mut alice, travail, "Remise des clés", demain).await,
        note
    ));

    // L'agenda mène à la page, pour lui et pour un cours reçu par lien.
    let ecole = app.space_id(ALICE, "ecole").await;
    let s = source(&app, ALICE, ecole).await;
    relire(&app, s, &[cours("b", RESEAUX, demain)]).await;
    let date = (time::paris_date(time::now()) + Days::new(1)).format("%Y-%m-%d");
    let agenda = alice
        .get(&format!("/e/perso/calendar?view=day&date={date}"))
        .await
        .body
        .replace("&amp;", "&")
        .replace("&#38;", "&");
    for (espace, titre) in [(travail, "Remise des clés"), (ecole, RESEAUX)] {
        let href = q("", espace, titre, demain);
        assert!(agenda.contains(&href), "{href}");
    }
    // Aucune adresse ne porte le nom d'un rendez-vous.
    assert!(!agenda.contains("titre="));

    // Supprimé : un nouvel événement ne reprend pas sa note.
    sqlx::query("DELETE FROM events")
        .execute(&app.state.db)
        .await
        .unwrap();
    evenement(&app, ALICE, travail, "Coiffeur", demain).await;
    let p = page(&mut alice, travail, "Coiffeur", demain).await;
    assert!(p.contains("Prendre des notes") && !p.contains("Signé."));

    // L'export porte le lien ; à la corbeille, la note en sort.
    let r = alice.get("/settings/donnees/export.zip").await;
    let Some(entrees) = crate::export::read_zip(&r.bytes) else {
        eprintln!("python3 absent : archive non vérifiée");
        return;
    };
    let csv = String::from_utf8(entrees["moments.csv"].clone()).unwrap();
    assert!(csv.starts_with("\u{feff}espace;événement;date;quoi;contenu\r\n"));
    assert!(
        csv.contains(";Remise des clés;") && csv.contains(";note;L'acte\r\n"),
        "{csv}"
    );
    let r = alice.post(&format!("/notes/{note}/delete"), &[]).await;
    assert!(r.status.is_redirection() || r.status.is_success());
    let r = alice.get("/settings/donnees/export.zip").await;
    let entrees = crate::export::read_zip(&r.bytes).unwrap();
    assert!(!entrees.contains_key("moments.csv"));
}

/// Une séance déplacée le même jour qu'une autre du même nom : chacune garde sa note.
#[tokio::test]
async fn deux_seances_le_meme_jour_gardent_chacune_leur_note() {
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    let espace = app.space_id(ALICE, "ecole").await;
    let s = source(&app, ALICE, espace).await;
    let mardi = a_14h(3);
    let avant = [
        cours("a", "RESEAUX", a_14h(2)),
        cours("b", "RESEAUX", mardi),
    ];
    relire(&app, s, &avant).await;
    let a = prendre(&mut alice, espace, "RESEAUX", a_14h(2)).await;
    let b = prendre(&mut alice, espace, "RESEAUX", mardi).await;
    assert_ne!(a, b);
    let plus_tard = a_14h(2) + 3 * 3600;
    let apres = [
        cours("a", "RESEAUX", a_14h(2)),
        cours("b", "RESEAUX", plus_tard),
    ];
    relire(&app, s, &apres).await;
    assert_eq!(prendre(&mut alice, espace, "RESEAUX", a_14h(2)).await, a);
    assert_eq!(prendre(&mut alice, espace, "RESEAUX", plus_tard).await, b);
}

/// La relecture tient le verrou d'écriture de toute la base : son temps ne doit
/// pas suivre le carré du nombre d'événements (10 000 : 44 s, puis moins de 1 s).
#[tokio::test]
async fn un_tres_gros_agenda_ne_bloque_pas_les_ecritures() {
    let app = TestApp::new().await;
    app.logged_in(ALICE).await;
    let espace = app.space_id(ALICE, "ecole").await;
    let s = source(&app, ALICE, espace).await;
    let gros: Vec<_> = (0..10_000)
        .map(|n| cours(&format!("u{n}"), "RESEAUX", a_14h(1) + n * 60))
        .collect();
    let depart = std::time::Instant::now();
    relire(&app, s, &gros).await;
    assert!(
        depart.elapsed().as_secs() < 20,
        "{:?} pour une relecture",
        depart.elapsed()
    );
}
