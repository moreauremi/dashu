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

// --- Locataires : un encodeur, un lot par index, à tour de rôle ---

use dashu::memoire::index::Recherche;
use dashu::memoire::locataire::Locataire;
use dashu::memoire::serveur::espace::Espace;
use dashu::memoire::serveur::espace::{creer_locataire, supprimer_locataire};
use dashu::memoire::vecteurs::Encodeur;

/// Un encodeur qui a un sens : une dimension par idée, allumée par ses mots
/// (« chat » et « félin » vont ensemble, pas « voiture »).
struct Idees;

impl Encodeur for Idees {
    fn encoder(&self, textes: &[&str]) -> anyhow::Result<Vec<Vec<f32>>> {
        const IDEES: [&[&str]; 3] = [&["chat", "félin"], &["voiture", "auto"], &["pain"]];
        Ok(textes
            .iter()
            .map(|t| {
                let t = t.to_lowercase();
                let mut v: Vec<f32> = IDEES
                    .iter()
                    .map(|mots| f32::from(mots.iter().any(|m| t.contains(m))))
                    .collect();
                let norme = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1.0);
                v.iter_mut().for_each(|x| *x /= norme);
                v
            })
            .collect())
    }
}

async fn banc_sens() -> Banc {
    let n: u64 = rand::random();
    let dir = std::env::temp_dir().join(format!("memoire-vecteurs-{n:016x}"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut config = ServiceConfig::new(
        format!("sqlite://{}", dir.join("index.db").display()),
        dir.join("vault"),
        dir.join("runs"),
    );
    config.taches_de_fond = false;
    config.encodeur = Some(EncodeurInjecte {
        encodeur: Arc::new(Idees),
        revision: "test".into(),
    });
    config.vecteurs_pause = Duration::from_millis(20);
    let service = Service::ouvrir(config).await.unwrap();
    service.lancer_vecteurs();
    Banc { dir, service }
}

impl Banc {
    /// Crée un locataire sur le disque et ouvre son espace par le chemin du service.
    async fn locataire(&self) -> (Locataire, Arc<Espace>) {
        let l = creer_locataire(&self.dir).await.unwrap();
        let e = self.service.ouvrir_espace(&l).await.unwrap().unwrap();
        (l, e)
    }
}

async fn noter(e: &Espace, slug: &str, corps: &str) {
    e.ecrire(Ecriture {
        slug: slug.into(),
        note_type: "reference".into(),
        description: "Note d'essai.".into(),
        body: corps.into(),
        ..Default::default()
    })
    .await
    .unwrap();
}

async fn tout_calcule(e: &Espace) {
    for _ in 0..250 {
        let s = stockage::etat(&e.pool).await.unwrap();
        if s.morceaux > 0 && s.en_attente == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("vecteurs non calculés");
}

async fn slugs(e: &Espace, question: &str) -> Vec<String> {
    let r = Recherche {
        query: Some(question.into()),
        limit: 10,
        ..Default::default()
    };
    e.rechercher(&r)
        .await
        .unwrap()
        .into_iter()
        .map(|n| n.slug)
        .collect()
}

#[tokio::test]
async fn chaque_locataire_cherche_par_le_sens_dans_son_seul_index() {
    let b = banc_sens().await;
    let (_, a) = b.locataire().await;
    let (_, autre) = b.locataire().await;
    noter(&b.service.principal, "p-chat", "Le chat de Rémi").await;
    noter(&a, "a-chat", "Le chat de A dort").await;
    noter(&a, "a-auto", "La voiture de A").await;
    noter(&autre, "b-chat", "Le chat de B dort").await;
    for e in [&*b.service.principal, &*a, &*autre] {
        tout_calcule(e).await;
    }
    // « félin » n'est dans aucun texte : seul le sens trouve les chats.
    assert_eq!(slugs(&a, "félin").await.first().unwrap(), "a-chat");
    for (e, propres, marque) in [
        (&*a, ["a-chat", "a-auto"].as_slice(), "de A"),
        (&*autre, ["b-chat"].as_slice(), "de B"),
        (&*b.service.principal, ["p-chat"].as_slice(), "de Rémi"),
    ] {
        let trouves = slugs(e, "félin").await;
        assert!(!trouves.is_empty());
        assert!(
            trouves.iter().all(|s| propres.contains(&s.as_str())),
            "{trouves:?}"
        );
        // Les morceaux et vecteurs d'un index ne viennent que de ses notes.
        let textes: Vec<(String,)> = sqlx::query_as("SELECT texte FROM morceaux")
            .fetch_all(&e.pool)
            .await
            .unwrap();
        assert!(!textes.is_empty());
        assert!(textes.iter().all(|(t,)| t.contains(marque)), "{textes:?}");
    }
}

#[tokio::test]
async fn locataire_supprime_pendant_le_tour_n_est_pas_recree() {
    let b = banc_sens().await;
    let (l, e) = b.locataire().await;
    for i in 0..40 {
        noter(&e, &format!("n{i}"), &format!("Le chat numéro {i}")).await;
    }
    supprimer_locataire(&b.dir, &l).await.unwrap();
    // `principal` continue d'avancer : la tâche n'est pas tombée.
    noter(&b.service.principal, "p", "Le chat de Rémi").await;
    tout_calcule(&b.service.principal).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!l.base(&b.dir).unwrap().exists());
    assert!(b.service.ouvrir_espace(&l).await.unwrap().is_none());
}

#[tokio::test]
async fn sans_vecteurs_les_locataires_cherchent_par_les_mots() {
    let b = banc(false).await;
    let (_, a) = b.locataire().await;
    noter(&a, "a-chat", "Le chat de A dort").await;
    assert_eq!(slugs(&a, "chat").await, ["a-chat"]);
    assert!(slugs(&a, "félin").await.is_empty());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(stockage::etat(&a.pool).await.unwrap().calcules, 0);
}

/// Un index neuf ouvert par dix tâches à la fois (le service, la tâche des
/// vecteurs et la création d'un locataire le font) : une seule joue les
/// migrations, aucune n'échoue (« table … already exists »).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn un_index_neuf_s_ouvre_en_parallele_sans_erreur() {
    for _ in 0..20 {
        let n: u64 = rand::random();
        let dir = std::env::temp_dir().join(format!("memoire-course-{n:016x}"));
        let url = format!("sqlite://{}", dir.join("index.db").display());
        let taches: Vec<_> = (0..10)
            .map(|_| {
                let url = url.clone();
                tokio::spawn(async move {
                    index::ouvrir(&url).await?.close().await;
                    anyhow::Ok(())
                })
            })
            .collect();
        for t in taches {
            t.await.unwrap().unwrap();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
