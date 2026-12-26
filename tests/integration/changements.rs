//! « Ce qui a changé » dans un agenda reçu par lien : ce qu'une relecture note,
//! ce qui est montré, à qui, et « J'ai vu ». La comparaison elle-même a ses
//! essais dans `src/calendar/changements.rs`.

use crate::common::{ALICE, BOB, TestApp};
use chrono::Duration;
use dashu::calendar::changements::{Changement, a_montrer, vu};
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
        Self {
            app: TestApp::new().await,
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
        sync::store(&self.app.state.db, source, events, self.now + apres)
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
    let flux = |events: &[ParsedEvent], annules: &[ParsedEvent]| Flux {
        events: events.to_vec(),
        annules: annules.to_vec(),
        complet: true,
    };
    let db = &e.app.state.db;
    let lu = flux(&cours, std::slice::from_ref(&annule));
    sync::ranger(db, source, &lu, e.now + H).await.unwrap();
    assert_eq!(e.dits(H).await, ["annule A03 -"]);
    // Relu, puis retirée du flux pour de bon : la même ligne.
    let id = e.montres(ALICE, "perso", H).await[0].id;
    sync::ranger(db, source, &lu, e.now + 2 * H).await.unwrap();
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

    // Une fois la date finie : plus montré, puis effacé à la lecture suivante.
    let fini = cours[1].ends_at - e.now;
    assert_eq!(e.dits(fini).await, ["change A03 B6", "change A03 B7"]);
    e.lire(source, &cours, fini).await;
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
