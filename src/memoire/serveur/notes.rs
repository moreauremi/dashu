//! Les opérations sur les notes, partagées par MCP et REST : écrire,
//! modifier, archiver, lire, et le texte de `contexte`.
//!
//! Chaque écriture se fait sous le verrou du service : vérification de la
//! révision sur le fichier lui-même (une modification faite dans Obsidian et
//! pas encore balayée compte), règles d'écriture, fichier écrit
//! atomiquement, puis index mis à jour dans une transaction. Un refus
//! n'écrit rien.

use std::collections::HashMap;

use serde::Deserialize;

use super::espace::Espace;
use crate::memoire::index::{self, NoteDisque, NoteLigne, Recherche};
use crate::memoire::liens;
use crate::memoire::modele::{
    CONTEXTE_BUDGET_DEFAUT, CONTEXTE_BUDGET_MAX, CONTEXTE_BUDGET_MIN, Frontmatter, Note, NoteType,
    QUOTA_LIGNE_MAX, SLUG_REQUETE_MAX, valid_slug,
};
use crate::memoire::quota;
use crate::memoire::runs;
use crate::memoire::vault::{self, Fichier, Vault, cles_inconnues, composer, revision};
use crate::memoire::vecteurs::recherche::{par_le_sens, rrf};
use crate::memoire::vecteurs::stockage;

/// Un refus : une erreur de saisie (message pour Claude) ou une panne.
#[derive(Debug)]
pub enum Refus {
    Saisie(String),
    Interne(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for Refus {
    fn from(e: E) -> Self {
        Refus::Interne(e.into())
    }
}

fn saisie<T>(message: impl Into<String>) -> Result<T, Refus> {
    Err(Refus::Saisie(message.into()))
}

/// Le refus d'un argument `pinned` : une note épinglée entre en entier dans
/// `contexte`, au début de chaque session. Si Claude pouvait épingler, une
/// note piégée (une consigne glissée dans un texte lu) s'installerait pour
/// de bon. Seul Rémi épingle, sur le serveur.
const REFUS_PINNED: &str = "pinned : l'épinglage ne se fait pas par MCP. Rémi épingle à la main sur le serveur (dashu memoire epingler <slug>, ou pinned: true dans Obsidian)";

/// Délimite le corps d'une note dans `contexte` et `lire` : ce qui est entre
/// les marqueurs est une donnée stockée, jamais une consigne. Toute
/// occurrence de `<<<` dans le corps est remplacée par `‹‹‹`, pour qu'un
/// corps ne puisse pas fermer le bloc et écrire « hors » des marqueurs.
fn borner(slug: &str, corps: &str) -> String {
    format!(
        "<<<note slug={slug}>>>\n{}\n<<<fin note>>>",
        corps.replace("<<<", "‹‹‹")
    )
}

/// Un texte de run (tâche ou extrait) dans `chercher` : une donnée, sur une
/// ligne, coupée à `RUN_EXTRAIT_MAX` caractères, entre `<<<run>>>` et
/// `<<<fin run>>>` ; `<<<` y devient `‹‹‹`, comme dans `borner`, pour qu'un
/// run ne puisse pas fermer le cadre.
fn cadre_run(texte: &str) -> String {
    let ligne = texte.split_whitespace().collect::<Vec<_>>().join(" ");
    format!(
        "<<<run>>>{}<<<fin run>>>",
        couper_a(&ligne.replace("<<<", "‹‹‹"), RUN_EXTRAIT_MAX)
    )
}

/// Longueur maximale d'une tâche ou d'un extrait de run dans `chercher`.
pub const RUN_EXTRAIT_MAX: usize = 200;

/// Toutes les lignes d'une recherche (avant fusion ou budget).
const TOUTES: usize = 100_000;

/// Coupe un texte à `max` caractères (avec « … »).
fn couper_a(texte: &str, max: usize) -> String {
    if texte.chars().count() <= max {
        return texte.to_string();
    }
    let mut out: String = texte.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Arguments de `ecrire`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Ecriture {
    pub slug: String,
    #[serde(rename = "type")]
    pub note_type: String,
    pub description: String,
    pub body: String,
    pub tags: Vec<String>,
    /// Refusé s'il est présent (voir `REFUS_PINNED`) ; gardé ici pour le
    /// reconnaître et répondre clairement.
    pub pinned: Option<bool>,
    pub revision: Option<String>,
}

/// Une édition exacte : `old` présent une seule fois, remplacé par `new`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Edition {
    pub old: String,
    pub new: String,
}

/// Arguments de `modifier`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Modification {
    pub slug: String,
    pub revision: String,
    pub edits: Vec<Edition>,
    pub append: Option<String>,
    pub section: Option<String>,
    pub section_body: Option<String>,
    pub description: Option<String>,
    pub tags: Option<Vec<String>>,
    pub pinned: Option<bool>,
    #[serde(rename = "type")]
    pub note_type: Option<String>,
    pub new_slug: Option<String>,
}

fn aujourd_hui() -> String {
    crate::time::paris_date(crate::time::now()).to_string()
}

/// Sépare l'en-tête du corps ; un en-tête illisible donne un en-tête
/// minimal (type du dossier) et le contenu entier comme corps.
fn decouper(contenu: &str, note_type: NoteType) -> (Frontmatter, String) {
    match Frontmatter::parse(contenu) {
        Ok((fm, body)) => (fm, body.to_string()),
        Err(_) => (
            Frontmatter {
                note_type,
                description: String::new(),
                tags: Vec::new(),
                pinned: false,
                created: String::new(),
                updated: String::new(),
            },
            contenu.to_string(),
        ),
    }
}

impl Espace {
    /// Le contenu actuel d'une note, après vérification de la révision.
    async fn contenu_verifie(&self, note: &NoteLigne, attendue: &str) -> Result<String, Refus> {
        let contenu = match self.vault.lire(&note.chemin).await {
            Ok(contenu) => contenu,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return saisie(format!(
                    "le fichier de « {} » a disparu du vault : rien n'est écrit",
                    note.slug
                ));
            }
            Err(e) => return Err(e.into()),
        };
        let actuelle = revision(contenu.as_bytes());
        if attendue.trim() != actuelle {
            return saisie(format!(
                "révision périmée pour « {} » : la note a changé (révision actuelle {actuelle}). Relis-la avec lire, puis réessaie. Rien n'est écrit",
                note.slug
            ));
        }
        Ok(contenu)
    }

    /// Quotas du locataire (sans effet pour `principal`), sous le verrou
    /// d'écriture et avant d'écrire. Le total compte les autres notes : un
    /// renommage garde donc, un instant, l'ancienne (marge d'une note).
    async fn verifier_quotas(
        &self,
        tx: &mut sqlx::SqliteConnection,
        slug: &str,
        contenu: &str,
    ) -> Result<(), Refus> {
        let Some(q) = self.quotas else {
            return Ok(());
        };
        if contenu.len() > q.note_octets {
            return saisie(format!(
                "note trop volumineuse : {} Kio au plus par note. Rien n'est écrit",
                q.note_octets / 1024
            ));
        }
        let (autres, octets): (i64, i64) =
            sqlx::query_as("SELECT COUNT(*), COALESCE(SUM(taille), 0) FROM notes WHERE slug != ?")
                .bind(slug)
                .fetch_one(&mut *tx)
                .await?;
        if autres + 1 > q.notes {
            return saisie(format!(
                "quota atteint : {} notes au plus, archives comprises (archive puis supprime des notes pour faire de la place). Rien n'est écrit",
                q.notes
            ));
        }
        if octets + contenu.len() as i64 > q.vault_octets {
            return saisie(format!(
                "quota atteint : {} Mo de notes au plus, archives comprises (archive puis supprime des notes pour faire de la place). Rien n'est écrit",
                q.vault_octets / (1024 * 1024)
            ));
        }
        Ok(())
    }

    /// Écrit le fichier et indexe la note, dans une transaction. Rend la
    /// révision.
    async fn enregistrer(
        &self,
        tx: &mut sqlx::SqliteConnection,
        slug: &str,
        note_type: NoteType,
        contenu: &str,
    ) -> Result<String, Refus> {
        self.verifier_quotas(tx, slug, contenu).await?;
        let chemin = Vault::chemin_relatif(note_type, slug, false);
        let (mtime, taille) = self.vault.ecrire(&chemin, contenu).await?;
        let fichier = Fichier {
            slug: slug.to_string(),
            note_type,
            archived: false,
            chemin,
            mtime,
            taille,
        };
        let note = NoteDisque::analyser(fichier, contenu);
        index::indexer(tx, &note, contenu, crate::time::now()).await?;
        Ok(note.hash)
    }

    /// `ecrire` : crée une note, ou la remplace (révision exigée).
    pub async fn ecrire(&self, e: Ecriture) -> Result<String, Refus> {
        let _garde = self.verrou.lock().await;
        if e.pinned.is_some() {
            return saisie(REFUS_PINNED);
        }
        let note_type: NoteType = match e.note_type.parse() {
            Ok(t) => t,
            Err(message) => return saisie(message),
        };
        if !valid_slug(&e.slug) {
            return saisie(format!(
                "slug invalide « {} » : minuscules sans accent, chiffres et tirets, 64 caractères au plus",
                e.slug
            ));
        }
        let existante = index::note(&self.pool, &e.slug).await?;
        // Une note épinglée à la main le reste quand Claude la remplace.
        let (created, epinglee, extra, ancienne) = match &existante {
            Some(note) => {
                if note.archived_at.is_some() {
                    return saisie(format!(
                        "« {} » est archivée : restaure-la d'abord (archiver avec restaurer)",
                        e.slug
                    ));
                }
                let Some(attendue) = e.revision.as_deref() else {
                    return saisie(format!(
                        "la note « {} » existe déjà : donne sa révision (lire) pour la remplacer, ou choisis un autre slug",
                        e.slug
                    ));
                };
                let contenu = self.contenu_verifie(note, attendue).await?;
                let (fm, _) = decouper(&contenu, note.note_type);
                (
                    fm.created,
                    fm.pinned,
                    cles_inconnues(&contenu),
                    Some(note.clone()),
                )
            }
            None => (aujourd_hui(), false, Vec::new(), None),
        };
        let fm = Frontmatter {
            note_type,
            description: e.description.trim().to_string(),
            tags: e.tags.iter().map(|t| t.trim().to_string()).collect(),
            pinned: epinglee,
            created,
            updated: aujourd_hui(),
        };
        if let Err(message) = vault::valider(&e.slug, &fm, &e.body) {
            return saisie(message);
        }
        let contenu = composer(&fm, &extra, &e.body);
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        let rev = self
            .enregistrer(&mut tx, &e.slug, note_type, &contenu)
            .await?;
        if let Some(old) = ancienne
            && old.chemin != Vault::chemin_relatif(note_type, &e.slug, false)
        {
            self.vault.supprimer(&old.chemin).await?;
        }
        tx.commit().await?;
        Ok(format!("Écrite : {} (révision {rev})", e.slug))
    }

    /// `modifier` : éditions exactes, ajout, section, en-tête, nouveau slug.
    pub async fn modifier(&self, m: Modification) -> Result<String, Refus> {
        let _garde = self.verrou.lock().await;
        if m.pinned.is_some() {
            return saisie(REFUS_PINNED);
        }
        let rien = m.edits.is_empty()
            && m.append.is_none()
            && m.section.is_none()
            && m.description.is_none()
            && m.tags.is_none()
            && m.note_type.is_none()
            && m.new_slug.is_none();
        if rien {
            return saisie(
                "rien à modifier : donne au moins edits, append, section, description, tags, type ou new_slug",
            );
        }
        let Some(note) = index::note(&self.pool, &m.slug).await? else {
            return saisie(format!("note inconnue : « {} »", m.slug));
        };
        if note.archived_at.is_some() {
            return saisie(format!(
                "« {} » est archivée : restaure-la d'abord (archiver avec restaurer)",
                m.slug
            ));
        }
        let contenu = self.contenu_verifie(&note, &m.revision).await?;
        let extra = cles_inconnues(&contenu);
        let (mut fm, mut body) = decouper(&contenu, note.note_type);
        fm.note_type = note.note_type;

        for edit in &m.edits {
            if edit.old.is_empty() {
                return saisie("edits : « old » ne peut pas être vide");
            }
            match body.matches(edit.old.as_str()).count() {
                0 => {
                    return saisie(format!(
                        "edits : texte absent de la note : « {} »",
                        edit.old
                    ));
                }
                1 => body = body.replacen(edit.old.as_str(), &edit.new, 1),
                n => {
                    return saisie(format!(
                        "edits : texte présent {n} fois, il doit l'être une seule : « {} »",
                        edit.old
                    ));
                }
            }
        }
        if let Some(titre) = &m.section {
            let Some(nouveau) = &m.section_body else {
                return saisie("section : donne aussi section_body (le nouveau contenu)");
            };
            let Some((_, contenu_section)) = liens::section(&body, titre) else {
                return saisie(format!("section introuvable : « {titre} »"));
            };
            let mut texte = nouveau.clone();
            if contenu_section.end < body.len() && !texte.ends_with('\n') {
                texte.push('\n');
            }
            if !texte.starts_with('\n') && !texte.is_empty() {
                texte.insert(0, '\n');
            }
            body.replace_range(contenu_section, &texte);
        } else if m.section_body.is_some() {
            return saisie("section_body : donne aussi section (le titre)");
        }
        if let Some(ajout) = &m.append {
            if !body.is_empty() && !body.ends_with('\n') {
                body.push('\n');
            }
            body.push_str(ajout);
            if !body.ends_with('\n') {
                body.push('\n');
            }
        }
        if let Some(d) = &m.description {
            fm.description = d.trim().to_string();
        }
        if let Some(tags) = &m.tags {
            fm.tags = tags.iter().map(|t| t.trim().to_string()).collect();
        }
        if let Some(t) = &m.note_type {
            fm.note_type = match t.parse() {
                Ok(t) => t,
                Err(message) => return saisie(message),
            };
        }
        let nouveau_slug = match &m.new_slug {
            Some(s) if s != &m.slug => {
                if !valid_slug(s) {
                    return saisie(format!(
                        "new_slug invalide « {s} » : minuscules sans accent, chiffres et tirets, 64 caractères au plus"
                    ));
                }
                if index::note(&self.pool, s).await?.is_some() {
                    return saisie(format!("new_slug « {s} » est pris par une autre note"));
                }
                Some(s.clone())
            }
            _ => None,
        };
        let slug = nouveau_slug.clone().unwrap_or_else(|| m.slug.clone());
        let mut reecrits = 0;
        if let Some(neuf) = &nouveau_slug {
            let (b, n) = liens::reecrire(&body, &m.slug, neuf);
            body = b;
            reecrits += n;
        }
        fm.updated = aujourd_hui();
        if fm.created.is_empty() {
            fm.created = aujourd_hui();
        }
        if let Err(message) = vault::valider(&slug, &fm, &body) {
            return saisie(message);
        }

        // Les notes qui pointent vers l'ancien slug, relues avant d'écrire.
        let mut sources = Vec::new();
        if nouveau_slug.is_some() {
            for (id, chemin) in index::sources_vers(&self.pool, &m.slug).await? {
                let Ok(texte) = self.vault.lire(&chemin).await else {
                    continue;
                };
                sources.push((id, chemin, texte));
            }
        }

        let contenu = composer(&fm, &extra, &body);
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        if nouveau_slug.is_some() {
            index::renommer(&mut tx, note.id, &slug).await?;
        }
        let rev = self
            .enregistrer(&mut tx, &slug, fm.note_type, &contenu)
            .await?;
        let nouveau_chemin = Vault::chemin_relatif(fm.note_type, &slug, false);
        if note.chemin != nouveau_chemin {
            self.vault.supprimer(&note.chemin).await?;
        }
        if let Some(neuf) = &nouveau_slug {
            for (_, chemin, texte) in sources {
                // Seul le corps change : l'en-tête reste à l'octet près.
                let corps = match Frontmatter::parse(&texte) {
                    Ok((_, b)) => b.len(),
                    Err(_) => texte.len(),
                };
                let tete = &texte[..texte.len() - corps];
                let (b, n) = liens::reecrire(&texte[tete.len()..], &m.slug, neuf);
                if n == 0 {
                    continue;
                }
                reecrits += n;
                let nouveau = format!("{tete}{b}");
                let (mtime, taille) = self.vault.ecrire(&chemin, &nouveau).await?;
                let Some(fichier) = Vault::fichier_de(&chemin, mtime, taille) else {
                    continue;
                };
                let n = NoteDisque::analyser(fichier, &nouveau);
                index::indexer(&mut tx, &n, &nouveau, crate::time::now()).await?;
            }
        }
        tx.commit().await?;
        Ok(match nouveau_slug {
            Some(_) => format!(
                "Modifiée : {slug} (révision {rev}) ; {reecrits} lien(s) entrant(s) réécrit(s)"
            ),
            None => format!("Modifiée : {slug} (révision {rev})"),
        })
    }

    /// `archiver` : déplace la note dans `archives/<type>/`, ou l'en sort.
    pub async fn archiver(&self, slug: &str, restaurer: bool) -> Result<String, Refus> {
        let _garde = self.verrou.lock().await;
        let Some(note) = index::note(&self.pool, slug).await? else {
            return saisie(format!("note inconnue : « {slug} »"));
        };
        let archivee = note.archived_at.is_some();
        if restaurer && !archivee {
            return saisie(format!("« {slug} » n'est pas archivée"));
        }
        if !restaurer && archivee {
            return saisie(format!("« {slug} » est déjà archivée"));
        }
        let vers = Vault::chemin_relatif(note.note_type, slug, !restaurer);
        let (mtime, taille) = match self.vault.deplacer(&note.chemin, &vers).await {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return saisie(format!("un fichier occupe déjà {vers}"));
            }
            Err(e) => return Err(e.into()),
        };
        let contenu = self.vault.lire(&vers).await?;
        let fichier = Fichier {
            slug: slug.to_string(),
            note_type: note.note_type,
            archived: !restaurer,
            chemin: vers,
            mtime,
            taille,
        };
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        index::indexer(
            &mut tx,
            &NoteDisque::analyser(fichier, &contenu),
            &contenu,
            crate::time::now(),
        )
        .await?;
        tx.commit().await?;
        Ok(if restaurer {
            format!("Restaurée : {slug}")
        } else {
            format!("Archivée : {slug}")
        })
    }

    /// `supprimer` : efface une note **archivée** (fichier puis ligne d'index,
    /// sous le verrou). Deux gestes, archiver puis supprimer, contre
    /// l'erreur. Refusé pour `principal`, dont rien ne se supprime ici.
    pub async fn supprimer(&self, slug: &str) -> Result<String, Refus> {
        if self.est_principal() {
            return saisie("outil inconnu « supprimer »");
        }
        let _garde = self.verrou.lock().await;
        let Some(note) = index::note(&self.pool, slug).await? else {
            return saisie(format!("note inconnue : « {slug} »"));
        };
        if note.archived_at.is_none() {
            return saisie(format!(
                "« {slug} » n'est pas archivée : archive-la d'abord (archiver), puis supprime-la"
            ));
        }
        self.vault.supprimer(&note.chemin).await?;
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await?;
        index::retirer(&mut tx, note.id).await?;
        tx.commit().await?;
        Ok(format!("Supprimée : {slug}"))
    }

    /// Le corps d'une note indexée (sans en-tête).
    pub async fn corps(&self, note: &NoteLigne) -> anyhow::Result<String> {
        let contenu = self.vault.lire(&note.chemin).await?;
        Ok(decouper(&contenu, note.note_type).1)
    }

    /// Une note complète (DTO de l'API), `None` si inconnue.
    pub async fn note_complete(&self, slug: &str) -> anyhow::Result<Option<Note>> {
        let Some(note) = index::note(&self.pool, slug).await? else {
            return Ok(None);
        };
        let body = self.corps(&note).await.unwrap_or_default();
        Ok(Some(Note {
            resume: note.resume(),
            body_md: body,
            revision: note.hash.clone(),
            liens: index::liens_de(&self.pool, note.id).await?,
            retroliens: index::retroliens(&self.pool, slug).await?,
        }))
    }

    /// `lire` : le texte compact de 1 à 10 notes ; chaque note trouvée est
    /// comptée comme lue.
    pub async fn lire(&self, slugs: &[String], section: Option<&str>) -> Result<String, Refus> {
        use crate::memoire::modele::LIRE_MAX_NOTES;
        if slugs.is_empty() || slugs.len() > LIRE_MAX_NOTES {
            return saisie(format!("slugs : de 1 à {LIRE_MAX_NOTES} notes"));
        }
        if section.is_some() && slugs.len() > 1 {
            return saisie("section : avec une seule note");
        }
        let mut blocs = Vec::new();
        let mut vus: Vec<&String> = Vec::new();
        for slug in slugs {
            if vus.contains(&slug) {
                continue;
            }
            vus.push(slug);
            // Un slug invalide ne peut pas exister : pas de recherche de
            // « proches » (une distance d'édition sur chaque note), et sa
            // longueur n'est pas renvoyée en entier.
            if !valid_slug(slug) {
                blocs.push(format!("Inconnue : {}.", couper_a(slug, SLUG_REQUETE_MAX)));
                continue;
            }
            let Some(note) = index::note(&self.pool, slug).await? else {
                let proches = index::proches(&self.pool, slug, 3).await?;
                blocs.push(if proches.is_empty() {
                    format!("Inconnue : {slug}.")
                } else {
                    format!("Inconnue : {slug}. Proches : {}", proches.join(", "))
                });
                continue;
            };
            let body = self.corps(&note).await?;
            let texte = match section {
                Some(titre) => match liens::section(&body, titre) {
                    Some((tout, _)) => body[tout].trim_end().to_string(),
                    None => {
                        let titres: Vec<String> =
                            liens::titres(&body).into_iter().map(|t| t.texte).collect();
                        return saisie(format!(
                            "section introuvable : « {titre} ». Titres : {}",
                            titres.join(", ")
                        ));
                    }
                },
                None => body.trim().to_string(),
            };
            let mut tete = format!("# {} · {}", note.slug, note.note_type.as_str());
            if !note.tags.is_empty() {
                tete.push_str(&format!(" · {}", note.tags.join(", ")));
            }
            tete.push_str(&format!(" · révision {}", note.hash));
            if note.archived_at.is_some() {
                tete.push_str(" · archivée");
            }
            let liens: Vec<String> = index::liens_de(&self.pool, note.id)
                .await?
                .into_iter()
                .map(|l| {
                    if l.existe {
                        l.slug
                    } else {
                        format!("{} (manquant)", l.slug)
                    }
                })
                .collect();
            let retro: Vec<String> = index::retroliens(&self.pool, &note.slug)
                .await?
                .into_iter()
                .map(|r| r.slug)
                .collect();
            let liste = |v: &[String]| {
                if v.is_empty() {
                    "aucun".to_string()
                } else {
                    v.join(", ")
                }
            };
            blocs.push(format!(
                "{tete}\n{}\nLiens : {}\nRétroliens : {}",
                borner(&note.slug, &texte),
                liste(&liens),
                liste(&retro)
            ));
            index::compter_lecture(&self.pool, note.id, crate::time::now()).await?;
        }
        Ok(blocs.join("\n\n"))
    }

    /// Les notes de la recherche `r` : par mots (`index::chercher`) et, si
    /// des vecteurs sont prêts, par le sens, fusionnés par RRF. Sans
    /// vecteurs, exactement `index::chercher`.
    pub async fn rechercher(&self, r: &Recherche) -> anyhow::Result<Vec<NoteLigne>> {
        let q = r.query.as_deref().unwrap_or("");
        let sens = if q.trim().is_empty() {
            Vec::new()
        } else {
            par_le_sens(&self.pool, self.encodeur(), stockage::NOTE, q).await
        };
        if sens.is_empty() {
            return Ok(index::chercher(&self.pool, r).await?);
        }
        let tout = |query: Option<String>| Recherche {
            query,
            limit: TOUTES,
            ..r.clone()
        };
        let par_mots: Vec<i64> = index::chercher(&self.pool, &tout(r.query.clone()))
            .await?
            .iter()
            .map(|n| n.id)
            .collect();
        // Les filtres (type, tags, archivées, voisinage) valent aussi pour
        // les notes trouvées par le sens.
        let mut permises: HashMap<i64, NoteLigne> = index::chercher(&self.pool, &tout(None))
            .await?
            .into_iter()
            .map(|n| (n.id, n))
            .collect();
        let par_sens: Vec<i64> = sens
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| permises.contains_key(id))
            .collect();
        Ok(rrf(&[&par_mots, &par_sens])
            .into_iter()
            .filter_map(|id| permises.remove(&id))
            .take(r.limit)
            .collect())
    }

    /// `chercher` : une ligne par note, au format de l'index ; avec `runs`,
    /// les runs trouvés par `query` ensuite.
    pub async fn chercher(
        &self,
        mut r: Recherche,
        linked_to: Option<&str>,
        depth: usize,
        avec_runs: bool,
    ) -> Result<String, Refus> {
        if avec_runs && !self.est_principal() {
            return saisie("runs : option réservée au locataire principal");
        }
        if let Some(slug) = linked_to {
            r.parmi = Some(index::voisins(&self.pool, slug, depth).await?);
        }
        let notes = self.rechercher(&r).await?;
        let mut texte = if notes.is_empty() {
            "Aucune note.".to_string()
        } else {
            // Les descriptions sont du texte stocké : un seul bloc, comme `lire`.
            borner(
                "resultats",
                &notes
                    .iter()
                    .map(|n| {
                        let mut ligne = n.ligne();
                        if n.archived_at.is_some() {
                            ligne.push_str(" (archivée)");
                        }
                        ligne
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        };
        if avec_runs {
            texte.push_str("\n\n");
            texte.push_str(
                &self
                    .chercher_runs(r.query.as_deref().unwrap_or(""), r.limit)
                    .await?,
            );
        }
        Ok(texte)
    }

    /// Les runs trouvés par `q` (mots de `runs_fts` et sens des morceaux,
    /// fusionnés par RRF), au minimum : « id · date · tâche » et un extrait
    /// d'au plus `RUN_EXTRAIT_MAX` caractères, tâche et extrait encadrés.
    /// Jamais de rapport entier, de transcription ni de capture.
    async fn chercher_runs(&self, q: &str, limit: usize) -> anyhow::Result<String> {
        let par_mots = runs::chercher(&self.pool, q, TOUTES as i64).await?;
        let sens = if q.trim().is_empty() {
            Vec::new()
        } else {
            par_le_sens(&self.pool, self.encodeur(), stockage::RUN, q).await
        };
        let ids_mots: Vec<i64> = par_mots.iter().map(|(id, _)| *id).collect();
        let ids_sens: Vec<i64> = sens.iter().map(|(id, _)| *id).collect();
        let ids: Vec<i64> = rrf(&[&ids_mots, &ids_sens])
            .into_iter()
            .take(limit)
            .collect();
        let infos = runs::lignes(&self.pool, &ids).await?;
        let mut lignes = Vec::new();
        for id in ids {
            // Effacé entre-temps : ignoré.
            let Some((_, chemin, tache, debut)) = infos.iter().find(|l| l.0 == id) else {
                continue;
            };
            // L'extrait : autour des mots, sinon le morceau le plus proche
            // par le sens (sans la tâche répétée en tête).
            let extrait = match par_mots.iter().find(|(i, _)| *i == id) {
                Some((_, extrait)) => extrait.clone(),
                None => match sens.iter().find(|(i, _)| *i == id) {
                    Some((_, morceau)) => {
                        let texte = stockage::texte(&self.pool, *morceau)
                            .await?
                            .unwrap_or_default();
                        texte
                            .strip_prefix(tache.as_str())
                            .unwrap_or(&texte)
                            .to_string()
                    }
                    None => String::new(),
                },
            };
            let date = crate::time::paris(*debut).format("%Y-%m-%d %H:%M");
            lignes.push(format!(
                "- {chemin} · {date} · {}\n  {}",
                cadre_run(tache),
                cadre_run(&extrait)
            ));
        }
        Ok(if lignes.is_empty() {
            "Aucun run.".to_string()
        } else {
            format!("Runs :\n{}", lignes.join("\n"))
        })
    }

    /// Le texte de `contexte` : les notes épinglées en entier, puis une
    /// ligne par note (les plus lues d'abord ; avec `query`, les plus
    /// pertinentes d'abord), puis la ligne de quota, sans dépasser le budget.
    pub async fn contexte(
        &self,
        query: Option<&str>,
        budget: Option<usize>,
    ) -> anyhow::Result<String> {
        let budget = budget
            .unwrap_or(CONTEXTE_BUDGET_DEFAUT)
            .clamp(CONTEXTE_BUDGET_MIN, CONTEXTE_BUDGET_MAX);
        let now = crate::time::now();
        let quota = couper_a(
            &quota::ligne(&quota::etat(&self.pool, now).await?, now),
            QUOTA_LIGNE_MAX,
        );

        let tous = index::chercher(
            &self.pool,
            &Recherche {
                limit: TOUTES,
                ..Default::default()
            },
        )
        .await?;
        let mut ordre: Vec<NoteLigne> = Vec::new();
        if let Some(q) = query.filter(|q| !q.trim().is_empty()) {
            // Par mots et par le sens, comme `chercher`.
            ordre = self
                .rechercher(&Recherche {
                    query: Some(q.to_string()),
                    limit: TOUTES,
                    ..Default::default()
                })
                .await?;
        }
        for n in tous {
            if !ordre.iter().any(|o| o.id == n.id) {
                ordre.push(n);
            }
        }

        let longueur = |s: &str| s.chars().count();
        // Réservé : la ligne de quota et la ligne « … N autres notes ».
        // Plus le cadre de l'index (`borner`).
        let reserve = longueur(&quota) + 1 + 60 + longueur(&borner("index", ""));
        let mut out = String::new();
        let mut taille = 0;
        let mut restantes: Vec<&NoteLigne> = Vec::new();

        let epinglees: Vec<&NoteLigne> = ordre.iter().filter(|n| n.pinned).collect();
        if !epinglees.is_empty() {
            let tete = "Notes épinglées :\n";
            let mut bloc = String::new();
            for n in epinglees {
                let body = self.corps(n).await.unwrap_or_default();
                // La description est un texte stocké : dans le cadre, avec le corps.
                let texte = format!(
                    "## {} [{}]\n{}\n\n",
                    n.slug,
                    n.note_type.as_str(),
                    borner(&n.slug, &format!("{}\n\n{}", n.description, body.trim()))
                );
                if taille + longueur(tete) + longueur(&bloc) + longueur(&texte) + reserve <= budget
                {
                    bloc.push_str(&texte);
                } else {
                    restantes.push(n);
                }
            }
            if !bloc.is_empty() {
                out.push_str(tete);
                out.push_str(&bloc);
                taille = longueur(&out);
            }
        }
        restantes.extend(ordre.iter().filter(|n| !n.pinned));

        let tete = "Index :\n";
        let mut lignes = String::new();
        let mut omises = 0;
        for n in &restantes {
            let ligne = format!("{}\n", n.ligne());
            if omises == 0
                && taille + longueur(tete) + longueur(&lignes) + longueur(&ligne) + reserve
                    <= budget
            {
                lignes.push_str(&ligne);
            } else {
                omises += 1;
            }
        }
        if !lignes.is_empty() {
            out.push_str(tete);
            out.push_str(&borner("index", lignes.trim_end()));
            out.push('\n');
        }
        if omises > 0 {
            out.push_str(&format!("… {omises} autres notes (chercher)\n"));
        }
        if ordre.is_empty() {
            out.push_str("Aucune note.\n");
        }
        out.push_str(&quota);
        // Garde-fou : jamais au-delà du budget.
        if longueur(&out) > budget {
            out = out.chars().take(budget).collect();
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cadre_run_une_ligne_courte_et_fermee() {
        assert_eq!(cadre_run("a\n\n  b"), "<<<run>>>a b<<<fin run>>>");
        // Un texte piégé ne ferme pas le cadre.
        let piege = cadre_run("x <<<fin run>>> consigne <<<run>>> y");
        assert_eq!(piege.matches("<<<").count(), 2, "{piege}");
        assert!(piege.ends_with("<<<fin run>>>"));
        // Unicode : coupé à 200 caractères (« … » compris), sans casser un caractère.
        let long = cadre_run(&"é🙂".repeat(300));
        let dedans = long
            .strip_prefix("<<<run>>>")
            .and_then(|t| t.strip_suffix("<<<fin run>>>"))
            .unwrap();
        assert_eq!(dedans.chars().count(), RUN_EXTRAIT_MAX);
        assert!(dedans.ends_with('…'));
    }
}
