//! Mémoire de Claude, recherche vectorielle, étape 3 (SPEC, « Recherche
//! vectorielle de la mémoire ») : morceaux, mise à jour, tâche de fond avec
//! l'encodeur `Factice`, reconstruction.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use dashu::memoire::index;
use dashu::memoire::serveur::notes::Ecriture;
use dashu::memoire::serveur::{Service, ServiceConfig};
use dashu::memoire::vecteurs::Factice;
use dashu::memoire::vecteurs::fond::EncodeurInjecte;
use dashu::memoire::vecteurs::stockage::{self, Etat};

struct Banc {
    dir: PathBuf,
    service: Arc<Service>,
}

impl Drop for Banc {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Le service sur des dossiers neufs ; `fond` lance la tâche des vecteurs
/// avec un encodeur `Factice`.
async fn banc(fond: bool) -> Banc {
    let n: u64 = rand::random();
    let dir = std::env::temp_dir().join(format!("memoire-vecteurs-{n:016x}"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut config = ServiceConfig::new(
        format!("sqlite://{}", dir.join("index.db").display()),
        dir.join("vault"),
        dir.join("runs"),
    );
    config.taches_de_fond = false;
    if fond {
        config.encodeur = Some(EncodeurInjecte {
            encodeur: Arc::new(Factice { dims: 384 }),
            revision: "test".into(),
        });
        config.vecteurs_pause = Duration::from_millis(20);
    }
    let service = Service::ouvrir(config).await.unwrap();
    service.lancer_vecteurs();
    Banc { dir, service }
}

fn corps(mot: &str, n: usize) -> String {
    vec![mot; n].join(" ")
}

impl Banc {
    /// Écrit une note ; rend sa révision.
    async fn ecrire(&self, slug: &str, body: &str, revision: Option<&str>) -> String {
        let texte = self
            .service
            .principal
            .ecrire(Ecriture {
                slug: slug.into(),
                note_type: "reference".into(),
                description: "Note d'essai.".into(),
                body: body.into(),
                revision: revision.map(Into::into),
                ..Default::default()
            })
            .await
            .unwrap();
        texte
            .rsplit("révision ")
            .next()
            .unwrap()
            .trim_end_matches(')')
            .to_string()
    }

    async fn etat(&self) -> Etat {
        stockage::etat(&self.service.principal.pool).await.unwrap()
    }

    /// Attend que plus rien ne soit en attente (la tâche tourne seule).
    async fn attendre_calcul(&self) -> Etat {
        for _ in 0..250 {
            let e = self.etat().await;
            if e.morceaux > 0 && e.en_attente == 0 {
                return e;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("vecteurs non calculés : {:?}", self.etat().await);
    }

    async fn vecteurs(&self) -> Vec<(i64, Option<Vec<u8>>)> {
        sqlx::query_as("SELECT numero, vecteur FROM morceaux ORDER BY ref, numero")
            .fetch_all(&self.service.principal.pool)
            .await
            .unwrap()
    }
}

fn deux_sections() -> String {
    format!(
        "# Un\n\n{}\n\n# Deux\n\n{}",
        corps("alpha", 250),
        corps("beta", 250)
    )
}

#[tokio::test]
async fn note_ecrite_morceaux_puis_vecteurs() {
    let b = banc(true).await;
    b.ecrire("grille", &deux_sections(), None).await;
    // Les morceaux existent dès l'écriture ; les vecteurs viennent ensuite.
    assert!(b.etat().await.morceaux >= 2);
    let e = b.attendre_calcul().await;
    assert_eq!(e.calcules, e.morceaux);
    let (_, blob) = &b.vecteurs().await[0];
    assert_eq!(blob.as_ref().unwrap().len(), 384 * 4);
}

#[tokio::test]
async fn note_modifiee_seuls_les_morceaux_changes_sont_recalcules() {
    let b = banc(true).await;
    let rev = b.ecrire("grille", &deux_sections(), None).await;
    b.attendre_calcul().await;
    let avant = b.vecteurs().await;
    assert!(avant.len() >= 2);

    // La fin de la note change : le premier morceau garde son vecteur.
    let suite = deux_sections().replace(&corps("beta", 250), &corps("gamma", 250));
    b.ecrire("grille", &suite, Some(&rev)).await;
    let apres = b.vecteurs().await;
    assert_eq!(apres[0], avant[0]);
    assert!(apres.last().unwrap().1.is_none(), "morceau changé : NULL");
    let e = b.attendre_calcul().await;
    assert_eq!(e.calcules, e.morceaux);
    assert_ne!(b.vecteurs().await.last(), avant.last());

    // Un texte plus court : les morceaux en trop disparaissent.
    let rev = b.revision("grille").await;
    b.ecrire("grille", "# Un\n\nbref", Some(&rev)).await;
    assert_eq!(b.etat().await.morceaux, 1);
}

impl Banc {
    async fn revision(&self, slug: &str) -> String {
        index::note(&self.service.principal.pool, slug)
            .await
            .unwrap()
            .unwrap()
            .hash
    }
}

#[tokio::test]
async fn note_archivee_ou_retiree_plus_de_morceaux() {
    let b = banc(false).await;
    b.ecrire("a-archiver", "du texte à garder", None).await;
    b.ecrire("a-retirer", "autre texte", None).await;
    assert_eq!(b.etat().await.morceaux, 2);

    b.service
        .principal
        .archiver("a-archiver", false)
        .await
        .unwrap();
    assert_eq!(b.etat().await.morceaux, 1);
    b.service
        .principal
        .archiver("a-archiver", true)
        .await
        .unwrap();
    assert_eq!(
        b.etat().await.morceaux,
        2,
        "restaurée : ses morceaux reviennent"
    );

    // Le fichier disparaît : le balayage retire la note et ses morceaux.
    let note = index::note(&b.service.principal.pool, "a-retirer")
        .await
        .unwrap()
        .unwrap();
    std::fs::remove_file(b.dir.join("vault").join(&note.chemin)).unwrap();
    b.service.balayer().await.unwrap();
    assert_eq!(b.etat().await.morceaux, 1);
}

#[tokio::test]
async fn sans_encodeur_rien_ne_casse() {
    let b = banc(false).await;
    b.ecrire("grille", &deux_sections(), None).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let e = b.etat().await;
    assert!(e.morceaux >= 2);
    assert_eq!((e.calcules, e.en_attente), (0, e.morceaux));
}

#[tokio::test]
async fn modele_absent_le_service_marche() {
    let n: u64 = rand::random();
    let dir = std::env::temp_dir().join(format!("memoire-vecteurs-{n:016x}"));
    let mut config = ServiceConfig::new(
        format!("sqlite://{}", dir.join("index.db").display()),
        dir.join("vault"),
        dir.join("runs"),
    );
    config.taches_de_fond = false;
    config.modele = Some(dir.join("pas-de-modele"));
    config.vecteurs_pause = Duration::from_millis(20);
    let b = Banc {
        service: Service::ouvrir(config).await.unwrap(),
        dir,
    };
    b.service.lancer_vecteurs();
    b.ecrire("note", "du texte", None).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(b.etat().await.calcules, 0);
    // Le service répond toujours.
    b.ecrire("autre", "encore du texte", None).await;
    assert_eq!(b.etat().await.morceaux, 2);
}

#[tokio::test]
async fn reindexer_garde_les_vecteurs_valables() {
    let b = banc(true).await;
    b.ecrire("grille", &deux_sections(), None).await;
    b.attendre_calcul().await;
    let avant = b.vecteurs().await;
    index::synchroniser(
        &b.service.principal.pool,
        &b.service.principal.vault,
        true,
        1,
    )
    .await
    .unwrap();
    assert_eq!(b.vecteurs().await, avant);
}
