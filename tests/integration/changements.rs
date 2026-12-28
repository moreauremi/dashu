//! « Ce qui a changé » dans un agenda reçu par lien : ce qu'une relecture note,
//! ce qui est montré, à qui, et « J'ai vu ». La comparaison elle-même a ses
//! essais dans `src/calendar/changements.rs`.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use crate::common::{ALICE, BOB, TestApp};
use axum::http::StatusCode;
use chrono::Duration;
use dashu::calendar::changements::{
    AFFICHER_CHANGEMENTS, Changement, Comparaison, Ligne, MAX_DATES, a_montrer, lecture_d_avant,
    menage, vu,
};
use dashu::calendar::ical::{Flux, ParsedEvent};
use dashu::calendar::sync;
use dashu::time;

const MIN: i64 = 60;
const H: i64 = 60 * MIN;

struct Essai {
    app: TestApp,
    now: i64,
}

impl Essai {
    async fn new() -> Self {
        let mut app = TestApp::new().await;
        Arc::make_mut(&mut app.state.config).changements = true;
        app.refaire_le_routeur();
        // Les espaces naissent à la première connexion.
        app.logged_in(ALICE).await;
        app.logged_in(BOB).await;
        Self {
            app,
            now: time::now(),
        }
    }

    async fn agenda(&self, espace: &str, nom: &str) -> i64 {
        sqlx::query(
            "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, created_at)
             VALUES (?, ?, ?, 'https://emploi-du-temps.invalid/a.ics', 0)",
        )
        .bind(self.app.user_id(ALICE).await)
        .bind(self.app.space_id(ALICE, espace).await)
        .bind(nom)
        .execute(&self.app.state.db)
        .await
        .unwrap()
        .last_insert_rowid()
    }

    /// Un cours par jour, de demain à dans douze jours, à 10 h.
    fn cours(&self) -> Vec<ParsedEvent> {
        (1..=12)
            .map(|n| {
                let jour = time::paris_date(self.now) + Duration::days(n);
                let debut = time::day_start(jour) + 10 * H;
                ParsedEvent {
                    uid: format!("u{n}"),
                    title: format!("MATIERE{n} - PROF"),
                    location: "A03".into(),
                    starts_at: debut,
                    ends_at: debut + 2 * H,
                    all_day: false,
                }
            })
            .collect()
    }

    /// Une lecture, `apres` secondes après le début de l'essai.
    async fn lire(&self, source: i64, events: &[ParsedEvent], apres: i64) {
        self.ranger(source, events, &[], apres).await;
    }

    async fn ranger(
        &self,
        source: i64,
        events: &[ParsedEvent],
        annules: &[ParsedEvent],
        apres: i64,
    ) {
        let flux = Flux {
            events: events.to_vec(),
            annules: annules.to_vec(),
            complet: true,
        };
        let comparaison = Comparaison::de(self.app.state.config.changements);
        self.ranger_selon(source, &flux, apres, comparaison).await;
    }

    async fn ranger_selon(&self, source: i64, flux: &Flux, apres: i64, comparaison: Comparaison) {
        let db = &self.app.state.db;
        sync::ranger(db, source, None, flux, self.now + apres, comparaison)
            .await
            .unwrap();
    }

    async fn montres(&self, email: &str, espace: &str, apres: i64) -> Vec<Changement> {
        let user = self.app.user_id(email).await;
        let space = self.app.space_id(email, espace).await;
        let tout = espace == "perso";
        a_montrer(&self.app.state.db, user, space, tout, self.now + apres)
            .await
            .unwrap()
    }

    /// Ce que montre l'Accueil d'Alice : état, lieu d'avant et de maintenant.
    async fn dits(&self, apres: i64) -> Vec<String> {
        self.montres(ALICE, "perso", apres)
            .await
            .iter()
            .map(|c| {
                let lieu = c.location.as_deref().unwrap_or("-");
                format!("{} {} {lieu}", c.etat, c.avant_location)
            })
            .collect()
    }

    async fn notes(&self) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM calendar_changes")
            .fetch_one(&self.app.state.db)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn un_lieu_change_puis_change_encore() {
    let e = Essai::new().await;
    let source = e.agenda("ecole", "Agenda de l'école").await;
    let mut cours = e.cours();
    e.lire(source, &cours, 0).await;
    assert_eq!(e.notes().await, 0, "première lecture : rien à comparer");

    cours[1].location = "B12".into();
    e.lire(source, &cours, H).await;
    let montres = e.montres(ALICE, "perso", H).await;
    assert_eq!(montres.len(), 1);
    let c = &montres[0];
    assert_eq!((c.lu_avant, c.lu_a), (e.now, e.now + H));
    assert_eq!(c.agenda, "Agenda de l'école");
    assert!(c.ecole);
    // Relu sans changement : la même ligne, pas une de plus.
    e.lire(source, &cours, 2 * H).await;
    assert_eq!(e.dits(2 * H).await, ["change A03 B12"]);

    let db = &e.app.state.db;
    let alice = e.app.user_id(ALICE).await;
    let bob = e.app.user_id(BOB).await;
    // Bob ne voit pas cet agenda : ni la ligne, ni « J'ai vu ».
    assert!(e.montres(BOB, "perso", 2 * H).await.is_empty());
    assert!(!vu(db, bob, c.id).await.unwrap());
    assert!(!vu(db, alice, c.id + 100).await.unwrap());
    assert_eq!(e.dits(2 * H).await.len(), 1);
    assert!(vu(db, alice, c.id).await.unwrap());
    assert!(vu(db, alice, c.id).await.unwrap(), "un second appui");
    assert!(e.dits(2 * H).await.is_empty());

    // Un nouveau changement de la même date redevient à voir, et remplace le premier.
    cours[1].location = "C01".into();
    e.lire(source, &cours, 3 * H).await;
    assert_eq!(e.dits(3 * H).await, ["change B12 C01"]);
    assert_eq!(e.notes().await, 1);
}

#[tokio::test]
async fn une_date_qui_manque_n_est_annoncee_qu_a_la_deuxieme_lecture() {
    let e = Essai::new().await;
    let source = e.agenda("ecole", "École").await;
    let cours = e.cours();
    let mut sans = cours.clone();
    sans.remove(1);
    e.lire(source, &cours, 0).await;
    e.lire(source, &sans, H).await;
    assert!(e.dits(H).await.is_empty());
    // Deux « Rafraîchir » de suite ne confirment rien.
    e.lire(source, &sans, H + 5 * MIN).await;
    assert!(e.dits(H + 5 * MIN).await.is_empty());
    // Une lecture vide non plus, et elle ne fait rien disparaître d'autre.
    e.lire(source, &[], 2 * H).await;
    assert!(e.dits(2 * H).await.is_empty());
    e.lire(source, &sans, 3 * H).await;
    assert_eq!(e.dits(3 * H).await, ["absent A03 -"]);
    let c = e.montres(ALICE, "perso", 3 * H).await.remove(0);
    assert_eq!(c.lu_avant, e.now, "la dernière fois qu'elle y était");
    // Toujours absente : la même ligne.
    e.lire(source, &sans, 4 * H).await;
    assert_eq!(e.montres(ALICE, "perso", 4 * H).await[0].id, c.id);
    // Revenue : plus rien à dire.
    e.lire(source, &cours, 5 * H).await;
    assert_eq!(e.notes().await, 0);

    // Partie, puis revenue avant la confirmation, à une autre heure.
    e.lire(source, &sans, 6 * H).await;
    let mut plus_tard = cours.clone();
    plus_tard[1].starts_at += H;
    plus_tard[1].ends_at += H;
    e.lire(source, &plus_tard, 7 * H).await;
    assert_eq!(e.dits(7 * H).await, ["change A03 A03"]);
}

#[tokio::test]
async fn annule_seulement_si_le_flux_le_dit() {
    let e = Essai::new().await;
    let source = e.agenda("ecole", "École").await;
    let mut cours = e.cours();
    e.lire(source, &cours, 0).await;
    let annule = cours.remove(1);
    let annules = std::slice::from_ref(&annule);
    e.ranger(source, &cours, annules, H).await;
    assert_eq!(e.dits(H).await, ["annule A03 -"]);
    // Relu, puis retirée du flux pour de bon : la même ligne.
    let id = e.montres(ALICE, "perso", H).await[0].id;
    e.ranger(source, &cours, annules, 2 * H).await;
    for heure in 3..6 {
        e.lire(source, &cours, heure * H).await;
    }
    let montres = e.montres(ALICE, "perso", 6 * H).await;
    assert_eq!((montres.len(), montres[0].id), (1, id));
    assert_eq!(montres[0].etat, "annule");
    // Rétablie : la fausse annulation s'efface.
    e.lire(source, &e.cours(), 7 * H).await;
    assert_eq!(e.notes().await, 0);
}

/// Un événement du même nom à la même heure : le sien dit que la date tient, celui
/// d'un autre membre ne cache pas l'annulation.
#[tokio::test]
async fn l_evenement_d_un_autre_ne_cache_pas_l_annulation() {
    let e = Essai::new().await;
    let source = e.agenda("ecole", "École").await;
    e.app.share_space(ALICE, "ecole", BOB).await;
    let mut cours = e.cours();
    e.lire(source, &cours, 0).await;
    let annule = cours.remove(1);
    e.ranger(source, &cours, std::slice::from_ref(&annule), H)
        .await;
    for (auteur, dits) in [(BOB, &["annule A03 -"][..]), (ALICE, &[])] {
        sqlx::query(
            "INSERT INTO events (user_id, space_id, title, starts_at, ends_at, partage, created_at, updated_at)
             VALUES (?, ?, ?, ?, ?, 1, 0, 0)",
        )
        .bind(e.app.user_id(auteur).await)
        .bind(e.app.space_id(ALICE, "ecole").await)
        .bind(&annule.title)
        .bind(annule.starts_at)
        .bind(annule.ends_at)
        .execute(&e.app.state.db)
        .await
        .unwrap();
        assert_eq!(e.dits(H).await, dits, "{auteur}");
    }
}

#[tokio::test]
async fn montre_dans_son_espace_pour_les_sept_jours_puis_efface() {
    let e = Essai::new().await;
    let source = e.agenda("ecole", "École").await;
    let mut cours = e.cours();
    e.lire(source, &cours, 0).await;
    // Dans deux jours, dans sept, dans huit.
    for n in [1, 6, 7] {
        cours[n].location = format!("B{n}");
    }
    e.lire(source, &cours, H).await;
    assert_eq!(e.dits(0).await, ["change A03 B1", "change A03 B6"]);
    assert_eq!(e.montres(ALICE, "ecole", 0).await.len(), 2);
    assert!(e.montres(ALICE, "entreprise", 0).await.is_empty());
    // Celui de dans huit jours est gardé : il se verra demain.
    assert_eq!(e.dits(24 * H).await.len(), 3);

    // Une fois la date finie : plus montré, puis effacé par le ménage.
    let fini = cours[1].ends_at - e.now;
    assert_eq!(e.dits(fini).await, ["change A03 B6", "change A03 B7"]);
    e.lire(source, &cours, fini).await;
    assert_eq!(e.notes().await, 3);
    menage(&e.app.state.db, e.now + fini).await.unwrap();
    assert_eq!(e.notes().await, 2);

    // L'espace archivé, puis l'agenda retiré.
    let db = &e.app.state.db;
    let ecole = e.app.space_id(ALICE, "ecole").await;
    sqlx::query("UPDATE spaces SET archived_at = 1 WHERE id = ?")
        .bind(ecole)
        .execute(db)
        .await
        .unwrap();
    assert!(e.dits(fini).await.is_empty());
    sqlx::query("DELETE FROM calendar_sources WHERE id = ?")
        .bind(source)
        .execute(db)
        .await
        .unwrap();
    assert_eq!(e.notes().await, 0);
    // Une lecture en route quand l'agenda est retiré : rien à ranger, pas d'erreur.
    e.lire(source, &cours, fini + H).await;
}

#[tokio::test]
async fn le_meme_agenda_deux_fois_ne_se_dit_qu_une() {
    let e = Essai::new().await;
    let (a, b) = (
        e.agenda("ecole", "École").await,
        e.agenda("perso", "Copie").await,
    );
    let mut cours = e.cours();
    e.lire(a, &cours, 0).await;
    e.lire(b, &cours, 0).await;
    cours[1].location = "B12".into();
    e.lire(a, &cours, H).await;
    let alice = e.app.user_id(ALICE).await;
    let premier = e.montres(ALICE, "perso", H).await[0].id;
    e.lire(b, &cours, H + MIN).await;
    assert_eq!(e.notes().await, 2);
    assert_eq!(e.dits(2 * H).await.len(), 1);
    // Vu une fois : l'autre copie ne revient pas.
    assert!(vu(&e.app.state.db, alice, premier).await.unwrap());
    assert!(e.dits(2 * H).await.is_empty());
}

#[tokio::test]
async fn une_date_encore_dans_un_autre_agenda_n_est_pas_annoncee() {
    let e = Essai::new().await;
    let (a, b) = (
        e.agenda("ecole", "École").await,
        e.agenda("perso", "Copie").await,
    );
    let mut cours = e.cours();
    e.lire(a, &cours, 0).await;
    e.lire(b, &cours, 0).await;
    let annule = cours.remove(1);
    cours.remove(2);
    // Une annulée, une disparue, dans l'un seulement.
    for heure in 1..3 {
        e.ranger(a, &cours, std::slice::from_ref(&annule), heure * H)
            .await;
    }
    assert_eq!(e.notes().await, 2);
    assert!(e.dits(2 * H).await.is_empty());
    // L'autre agenda le dit aussi : annoncé, une fois.
    for heure in 3..5 {
        e.ranger(b, &cours, std::slice::from_ref(&annule), heure * H)
            .await;
    }
    assert_eq!(e.dits(4 * H).await, ["annule A03 -", "absent A03 -"]);
}

#[tokio::test]
async fn tout_change_d_un_coup_une_seule_ligne() {
    let e = Essai::new().await;
    let source = e.agenda("ecole", "École").await;
    let mut cours = e.cours();
    e.lire(source, &cours, 0).await;
    cours[1].location = "B12".into();
    e.lire(source, &cours, H).await;
    assert_eq!(e.dits(H).await, ["change A03 B12"]);
    // Onze dates sur douze : une ligne, à la place de celle d'avant.
    for c in &mut cours[1..] {
        c.location = "C01".into();
    }
    e.lire(source, &cours, 2 * H).await;
    let montres = e.montres(ALICE, "perso", 2 * H).await;
    assert_eq!(montres.len(), 1);
    let ligne = Ligne::de(&montres[0], e.now + 2 * H);
    assert_eq!(
        ligne.titre.replace('\u{a0}', " "),
        "Beaucoup de dates ont changé dans « École »"
    );
    // Relu sans rien de neuf : la même ligne. Puis un changement seul s'ajoute.
    e.lire(source, &cours, 3 * H).await;
    assert_eq!(e.montres(ALICE, "perso", 3 * H).await[0].id, montres[0].id);
    cours[2].location = "D02".into();
    e.lire(source, &cours, 4 * H).await;
    assert_eq!(e.dits(4 * H).await, ["beaucoup  ", "change C01 D02"]);
    // Vue, elle s'en va ; sinon, au bout de sept jours.
    assert!(e.dits(10 * 24 * H).await.is_empty());
    let alice = e.app.user_id(ALICE).await;
    assert!(vu(&e.app.state.db, alice, montres[0].id).await.unwrap());
    assert_eq!(e.dits(4 * H).await, ["change C01 D02"]);
}

#[tokio::test]
async fn une_lecture_plus_ancienne_n_ecrase_pas_la_derniere() {
    let e = Essai::new().await;
    let source = e.agenda("ecole", "École").await;
    let vieux = e.cours();
    let mut neuf = vieux.clone();
    neuf[1].location = "B12".into();
    e.lire(source, &vieux, 0).await;
    e.lire(source, &neuf, H).await;
    // Partie avant, arrivée après.
    e.lire(source, &vieux, H - MIN).await;
    assert_eq!(e.dits(H).await, ["change A03 B12"]);
    let lieu: String = sqlx::query_scalar("SELECT location FROM calendar_events WHERE uid = 'u2'")
        .fetch_one(&e.app.state.db)
        .await
        .unwrap();
    assert_eq!(lieu, "B12");
}

#[tokio::test]
async fn sur_l_accueil_seulement_et_j_ai_vu() {
    let e = Essai::new().await;
    let source = e.agenda("ecole", "Agenda <b>").await;
    let mut cours = e.cours();
    e.lire(source, &cours, -H).await;
    cours[1].location = "B12".into();
    cours[2].location = "B13".into();
    e.lire(source, &cours, 0).await;
    let mut alice = e.app.logged_in(ALICE).await;
    const TELEPHONE: &str = "/widgets/aujourdhui";
    const RAIL: &str = "/widgets/aujourdhui?page=accueil";
    for page in [TELEPHONE, RAIL] {
        let body = alice.get_fragment(page).await.body;
        assert!(body.contains("Ce qui a changé"), "{body}");
        assert!(body.contains("Lieu changé : A03 → B12"), "{body}");
        assert!(body.contains("MATIERE2, "), "{body}");
        assert!(!body.contains("Agenda <b>"), "le nom est échappé");
    }
    // Les autres pages ont le rail, sans cette section.
    for page in ["autre", "agenda", "taches"] {
        let page = format!("/widgets/aujourdhui?page={page}");
        let body = alice.get_fragment(&page).await.body;
        assert!(!body.contains("Ce qui a changé") && !body.contains("Agenda mis à jour"));
    }

    let ids: Vec<i64> = e
        .montres(ALICE, "perso", 0)
        .await
        .iter()
        .map(|c| c.id)
        .collect();
    let adresse = |id: i64| format!("/widgets/changements/{id}/vu");
    // Bob ne voit pas cet agenda.
    let mut bob = e.app.logged_in(BOB).await;
    let refus = bob.post(&adresse(ids[0]), &[]).await;
    assert_eq!(refus.status, StatusCode::NOT_FOUND);
    let reste = alice.post(&adresse(ids[0]), &[]).await;
    assert_eq!(reste.status, StatusCode::OK);
    assert!(reste.body.contains("id=\"changements\"") && reste.body.contains("autofocus"));
    assert!(!reste.body.contains("B12") && reste.body.contains("B13"));
    let reste = alice
        .post(&format!("{}?rail=true", adresse(ids[1])), &[])
        .await;
    assert_eq!((reste.status, reste.body.as_str()), (StatusCode::OK, ""));
    let body = alice.get_fragment(TELEPHONE).await.body;
    assert!(!body.contains("Ce qui a changé"));

    // « Relire l'agenda » revient sur l'Accueil ; sans retour demandé, à l'Agenda.
    let retour = bob.post("/calendar/refresh", &[("next", "/")]).await;
    assert_eq!(retour.location(), "/");
    let retour = bob.post("/calendar/refresh", &[]).await;
    assert_eq!(retour.location(), "/calendar");
}

/// Ce que le serveur écrirait dans son journal.
#[derive(Clone, Default)]
struct Journal(Arc<Mutex<Vec<u8>>>);

impl Write for Journal {
    fn write(&mut self, octets: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(octets)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Journal {
    /// Le journal de cet essai, tant que la garde vit.
    fn ouvrir() -> (Self, tracing::subscriber::DefaultGuard) {
        let journal = Self::default();
        let sortie = journal.clone();
        let abonne = tracing_subscriber::fmt()
            .json()
            .with_writer(move || sortie.clone())
            .finish();
        (journal, tracing::subscriber::set_default(abonne))
    }

    fn texte(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }

    /// Les lignes « agenda comparé », entières.
    fn comparaisons(&self) -> Vec<serde_json::Value> {
        self.texte()
            .lines()
            .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap())
            .filter(|l| l["fields"]["message"] == "agenda comparé")
            .collect()
    }
}

/// Comparer sans afficher : des nombres dans le journal, et rien d'autre ; aucun
/// changement en base.
#[tokio::test]
async fn compter_ne_garde_que_des_nombres() {
    let e = Essai::new().await;
    let source = e.agenda("ecole", "Agenda secret").await;
    let flux = |events: &[ParsedEvent], annules: &[ParsedEvent]| Flux {
        events: events.to_vec(),
        annules: annules.to_vec(),
        complet: true,
    };
    let cours = e.cours();
    let mut apres = cours.clone();
    apres[1].location = "B12".into();
    apres[2].starts_at += H;
    apres[2].ends_at += H;
    apres[3].title = "MATIERE4 - REMPLACANT".into();
    apres[6].starts_at += 24 * H;
    apres[6].ends_at += 24 * H;
    let annule = apres.remove(5);
    apres.remove(4);
    let mut trouee = apres.clone();
    trouee.drain(2..7);
    let (avant, apres) = (flux(&cours, &[]), flux(&apres, &[annule]));

    let (journal, _garde) = Journal::ouvrir();
    let compter = Comparaison::Compter;
    e.ranger_selon(source, &avant, 0, compter).await;
    assert!(journal.comparaisons().is_empty(), "première lecture");
    e.ranger_selon(source, &apres, H, compter).await;
    e.ranger_selon(source, &apres, 2 * H, compter).await;
    e.ranger_selon(source, &flux(&trouee, &[]), 3 * H, compter)
        .await;
    // Éteinte : la même lecture n'écrit rien.
    e.ranger_selon(source, &avant, 4 * H, Comparaison::Eteinte)
        .await;

    let mut lignes = journal.comparaisons();
    assert_eq!(lignes.len(), 3, "{}", journal.texte());
    for ligne in &mut lignes {
        let mut cles: Vec<_> = ligne.as_object().unwrap().keys().cloned().collect();
        cles.sort_unstable();
        assert_eq!(cles, ["fields", "level", "target", "timestamp"]);
        let champs = ligne["fields"].as_object_mut().unwrap();
        assert!(champs.remove("duree_ms").unwrap().is_u64());
    }
    // Tous les champs, et eux seuls.
    let attendu = |dates, bouges, massif| {
        serde_json::json!({
            "message": "agenda comparé", "dates": dates, "jours": bouges, "heures": bouges,
            "lieux": bouges, "titres": bouges, "annulees": bouges, "disparues": bouges,
            "massif": massif,
        })
    };
    assert_eq!(lignes[0]["fields"], attendu(10, 1, false));
    assert_eq!(lignes[1]["fields"], attendu(10, 0, false));
    // La moitié des dates manque : rien n'est compté, et cela se voit.
    assert_eq!(lignes[2]["fields"], attendu(5, 0, true));
    for secret in [
        "MATIERE",
        "PROF",
        "REMPLACANT",
        "A03",
        "B12",
        "secret",
        "emploi-du-temps",
        ALICE,
    ] {
        assert!(!journal.texte().contains(secret), "{secret}");
    }
    assert_eq!(e.notes().await, 0);
}

/// Trop de dates, dans la nouvelle lecture puis dans l'ancienne : l'agenda se met
/// à jour, et le journal ne dit pas « comparé ».
#[tokio::test]
async fn trop_de_dates_ne_se_comparent_pas() {
    let e = Essai::new().await;
    let source = e.agenda("ecole", "École").await;
    let cours = e.cours();
    let flux = |events: Vec<ParsedEvent>| Flux {
        events,
        annules: Vec::new(),
        complet: true,
    };
    let trop = (0..=MAX_DATES).map(|n| ParsedEvent {
        uid: format!("t{n}"),
        ..cours[0].clone()
    });
    let (petit, trop) = (flux(cours.clone()), flux(trop.collect()));
    let (journal, _garde) = Journal::ouvrir();
    for (heure, lu, comparees) in [
        (0, &petit, 0),
        (1, &trop, 0),
        (2, &petit, 0),
        (3, &petit, 1),
    ] {
        e.ranger_selon(source, lu, heure * H, Comparaison::Compter)
            .await;
        let rangees: i64 = sqlx::query_scalar("SELECT count(*) FROM calendar_events")
            .fetch_one(&e.app.state.db)
            .await
            .unwrap();
        assert_eq!(rangees, lu.events.len() as i64, "lecture {heure}");
        assert_eq!(journal.comparaisons().len(), comparees, "lecture {heure}");
    }
}

/// La comparaison échoue (ancienne lecture illisible) : l'agenda se met à jour
/// quand même.
#[tokio::test]
async fn une_comparaison_en_echec_ne_gene_pas_l_agenda() {
    let e = Essai::new().await;
    let source = e.agenda("ecole", "École").await;
    let mut flux = Flux {
        events: e.cours(),
        annules: Vec::new(),
        complet: true,
    };
    let compter = Comparaison::Compter;
    e.ranger_selon(source, &flux, 0, compter).await;
    let db = &e.app.state.db;
    sqlx::query("UPDATE calendar_events SET location = CAST(x'ff' AS TEXT)")
        .execute(db)
        .await
        .unwrap();
    assert!(lecture_d_avant(db, source).await.is_none());

    flux.events[1].location = "B12".into();
    e.ranger_selon(source, &flux, H, compter).await;
    let lieux: Vec<String> =
        sqlx::query_scalar("SELECT location FROM calendar_events ORDER BY starts_at")
            .fetch_all(db)
            .await
            .unwrap();
    assert_eq!(lieux.len(), 12);
    assert_eq!(lieux[..3], ["A03", "B12", "A03"]);
    let lue: i64 = sqlx::query_scalar("SELECT last_fetched_at FROM calendar_sources")
        .fetch_one(db)
        .await
        .unwrap();
    assert_eq!(lue, e.now + H);
}

/// Le mode de la production : rien n'est noté ni affiché, même s'il y
/// a déjà des changements en base ; la fraîcheur de l'agenda, elle, se voit.
#[tokio::test]
async fn muet_par_defaut() {
    let mut e = Essai::new().await;
    let source = e.agenda("ecole", "École").await;
    let mut cours = e.cours();
    e.lire(source, &cours, -2 * H).await;
    cours[1].location = "B12".into();
    e.lire(source, &cours, -H).await;
    let id = e.montres(ALICE, "perso", 0).await[0].id;

    // Comme au démarrage du serveur.
    Arc::make_mut(&mut e.app.state.config).changements = AFFICHER_CHANGEMENTS;
    e.app.refaire_le_routeur();
    let (avant, muet) = (e.notes().await, !AFFICHER_CHANGEMENTS);
    cours[2].location = "B13".into();
    e.lire(source, &cours, 0).await;
    assert_eq!(e.notes().await == avant, muet);
    let mut alice = e.app.logged_in(ALICE).await;
    for page in ["/widgets/aujourdhui", "/widgets/aujourdhui?page=accueil"] {
        let body = alice.get_fragment(page).await.body;
        assert_eq!(!body.contains("Ce qui a changé"), muet);
        assert!(body.contains("Agenda mis à jour "), "{body}");
        assert!(!body.contains("dernière lecture ratée"));
    }
    let vu = alice
        .post(&format!("/widgets/changements/{id}/vu"), &[])
        .await;
    assert_eq!(vu.status == StatusCode::NOT_FOUND, muet);

    // Une lecture en échec se dit ; sans agenda reçu par lien, rien.
    sqlx::query("UPDATE calendar_sources SET last_error = 'panne'")
        .execute(&e.app.state.db)
        .await
        .unwrap();
    let body = alice.get_fragment("/widgets/aujourdhui").await.body;
    assert!(body.contains("dernière lecture ratée"), "{body}");
    let mut bob = e.app.logged_in(BOB).await;
    let body = bob.get_fragment("/widgets/aujourdhui").await.body;
    assert!(!body.contains("Agenda mis à jour"));
}

#[tokio::test]
async fn dans_un_groupe_chacun_son_j_ai_vu() {
    let e = Essai::new().await;
    let source = e.agenda("ecole", "Agenda du groupe").await;
    let (db, alice, bob) = (
        &e.app.state.db,
        e.app.user_id(ALICE).await,
        e.app.user_id(BOB).await,
    );
    let mut cours = e.cours();
    e.lire(source, &cours, 0).await;
    cours[1].location = "B12".into();
    e.lire(source, &cours, H).await;
    e.app.share_space(ALICE, "ecole", BOB).await;
    // Rangé dans un espace partagé sans être partagé : il reste à Alice.
    assert!(e.montres(BOB, "perso", H).await.is_empty());
    sqlx::query("UPDATE calendar_sources SET partagee = 1")
        .execute(db)
        .await
        .unwrap();
    let id = e.montres(ALICE, "perso", H).await[0].id;
    assert_eq!(e.montres(BOB, "perso", H).await[0].id, id);

    assert!(vu(db, alice, id).await.unwrap());
    assert!(e.montres(ALICE, "perso", H).await.is_empty());
    assert_eq!(e.montres(BOB, "perso", H).await.len(), 1, "pas vu par Bob");
    assert!(vu(db, bob, id).await.unwrap());
    assert!(e.montres(BOB, "perso", H).await.is_empty());

    // Parti du groupe : plus rien à voir, ni à marquer.
    sqlx::query("DELETE FROM space_members WHERE user_id = ?")
        .bind(bob)
        .execute(db)
        .await
        .unwrap();
    assert!(!vu(db, bob, id).await.unwrap());
}
