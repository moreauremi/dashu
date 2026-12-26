//! Ce que le site ajoute à un envoi (SPEC, « Un fichier Markdown devient une
//! note ») : la question « même nom » avant, puis le nom libre, le remplacement
//! et la conversion en note à l'arrivée. `/api/v1`, l'app et le connecteur
//! Claude n'y passent pas : chez eux, un `.md` reste un fichier.

use std::collections::{HashMap, HashSet};

use askama::Template;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{Sqlite, SqliteConnection, SqlitePool, Transaction};

use super::en_note::{self, Echec};
use super::{NAME_MAX_CHARS, clean_name, place_label, split_name, voir};
use crate::AppState;
use crate::auth::session::Ctx;
use crate::notes::cle;
use crate::time;
use crate::trash::{self, Kind, Who};
use crate::verrou::verrouille;
use crate::web::{AppError, AppResult};

/// Ce que la page demande pour un fichier qui arrive.
pub(crate) struct Site {
    /// L'élément que la personne a choisi de remplacer. Ce n'est qu'un souhait :
    /// [`placer`] revérifie tout.
    pub(super) ancien: Option<(Kind, i64)>,
    /// Le module Notes est allumé : sans lui, ni note comparée, ni conversion.
    pub(super) notes: bool,
}

impl Site {
    pub(super) fn new(ctx: &Ctx, remplace: Option<&str>) -> Self {
        let ancien = remplace.and_then(|brut| {
            let (sorte, id) = brut.split_once('-')?;
            let sorte = Kind::from_key(sorte).filter(|k| matches!(k, Kind::Note | Kind::File))?;
            Some((sorte, id.parse().ok()?))
        });
        Self {
            ancien,
            notes: !ctx.tools.is_cut("notes"),
        }
    }
}

/// Ce qui porte déjà un nom dans un dossier.
struct Element {
    sorte: Kind,
    id: i64,
    nom: String,
    /// Dernière modification d'une note, arrivée d'un fichier.
    date: i64,
    /// En lecture seule pour le compte : il ne le remplace pas.
    ferme: bool,
    /// Le réglage lui-même : ce qui le remplace le garde.
    lecture_seule: bool,
}

impl Element {
    fn cle(&self) -> String {
        match self.sorte {
            Kind::Note => format!("{}.md", self.nom.trim().to_lowercase()),
            _ => cle_du_nom(&self.nom),
        }
    }
}

/// Deux noms qui ont la même clé sont le même nom : sans tenir compte des
/// majuscules, et la note « X » est le fichier « X.md » (ou « X.markdown »).
fn cle_du_nom(nom: &str) -> String {
    match en_note::titre_du_nom(nom) {
        Some(titre) => format!("{}.md", titre.trim().to_lowercase()),
        None => nom.to_lowercase(),
    }
}

/// `nom`, ou « nom (2).pdf », « nom (3).pdf »… si sa clé est prise.
fn nom_libre(nom: &str, pris: &HashSet<String>) -> String {
    if !pris.contains(&cle_du_nom(nom)) {
        return nom.to_string();
    }
    let (base, ext) = split_name(nom);
    (2..)
        .map(|n| {
            let suffixe = format!(" ({n})");
            let place = NAME_MAX_CHARS.saturating_sub(suffixe.len() + ext.chars().count());
            let base: String = base.chars().take(place).collect();
            format!("{}{suffixe}{ext}", base.trim_end())
        })
        .find(|essai| !pris.contains(&cle_du_nom(essai)))
        .unwrap_or_else(|| nom.to_string())
}

/// Les notes et les fichiers rangés exactement dans ce dossier (`None` : la
/// racine de l'espace), si le compte y a accès : rien de Temporaire, de la
/// corbeille ni d'un espace quitté. Une note sans titre n'a pas de nom.
async fn voisins(
    conn: &mut SqliteConnection,
    user: i64,
    (space, folder): (i64, Option<i64>),
    notes: bool,
) -> AppResult<Vec<Element>> {
    let fichiers: Vec<(i64, String, i64, bool, bool)> = sqlx::query_as(concat!(
        "SELECT id, name, created_at, ",
        verrouille!("files"),
        ", lecture_seule FROM files
          WHERE space_id = ?2 AND folder_id IS ?3 AND expires_at IS NULL
            AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)",
    ))
    .bind(user)
    .bind(space)
    .bind(folder)
    .fetch_all(&mut *conn)
    .await?;
    let mut la: Vec<Element> = fichiers
        .into_iter()
        .map(|(id, nom, date, ferme, lecture_seule)| Element {
            sorte: Kind::File,
            id,
            nom,
            date,
            ferme,
            lecture_seule,
        })
        .collect();
    if notes {
        let titres: Vec<(i64, String, i64, bool, bool)> = sqlx::query_as(concat!(
            "SELECT id, title, updated_at, ",
            verrouille!("notes"),
            ", lecture_seule FROM notes
              WHERE space_id = ?2 AND folder_id IS ?3 AND title != ''
                AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?1)",
        ))
        .bind(user)
        .bind(space)
        .bind(folder)
        .fetch_all(&mut *conn)
        .await?;
        for (id, scelle, date, ferme, lecture_seule) in titres {
            la.push(Element {
                sorte: Kind::Note,
                id,
                nom: cle::cle().titre(id, &scelle)?,
                date,
                ferme,
                lecture_seule,
            });
        }
    }
    Ok(la)
}

/// Dans la transaction qui range le fichier reçu : met l'ancien à la corbeille
/// si c'est demandé, puis rend un nom libre et le réglage « Lecture seule » de ce
/// qui est remplacé. Le nouveau fichier et le départ de l'ancien réussissent ou
/// échouent ensemble.
///
/// L'ancien ne part que s'il est toujours là : même dossier, même nom, visible
/// et modifiable par ce compte (le droit exigé pour supprimer). Une note ouverte
/// quelque part reste : ce qu'on y tape pourrait se perdre. Les deux sont alors
/// gardés.
pub(super) async fn placer(
    state: &AppState,
    tx: &mut Transaction<'_, Sqlite>,
    user: i64,
    lieu: (i64, Option<i64>),
    nom: &str,
    site: &Site,
) -> AppResult<(String, bool)> {
    let mut lecture_seule = false;
    let mut la = voisins(tx, user, lieu, site.notes).await?;
    let ancien = site.ancien.and_then(|(sorte, id)| {
        la.iter()
            .position(|e| e.sorte == sorte && e.id == id && e.cle() == cle_du_nom(nom))
    });
    if let Some(i) = ancien
        && !la[i].ferme
        && !(la[i].sorte == Kind::Note && state.live.occupee(la[i].id))
    {
        let ancien = la.remove(i);
        lecture_seule = ancien.lecture_seule;
        match ancien.sorte {
            Kind::Note => trash::note_in(tx, Who::site(user), ancien.id, lieu.0).await?,
            _ => trash::file_in(tx, Who::site(user), ancien.id, lieu.0).await?,
        }
    }
    let libre = nom_libre(nom, &la.iter().map(Element::cle).collect());
    Ok((libre, lecture_seule))
}

/// Le fichier `id` vient d'arriver, ou sa fin est redemandée : un `.md` devient
/// une note, une seule fois. Rend ce que la page dira ; `None` si tout a été
/// supprimé depuis. Une conversion refusée ou ratée laisse le fichier.
pub(super) async fn bilan(
    ctx: &Ctx,
    state: &AppState,
    id: i64,
    site: &Site,
) -> AppResult<Option<Value>> {
    let (db, user) = (&state.db, ctx.user.id);
    let fichier = voir(db, user, id).await?;
    let markdown = fichier
        .as_ref()
        .is_none_or(|f| en_note::titre_du_nom(&f.name).is_some());
    let (mut note, mut jours, mut raison) = (None, None, None);
    if site.notes && markdown {
        // Déjà converti d'abord : un original ressorti de la corbeille ne
        // donne pas une seconde note.
        let fait = match en_note::deja(db, user, id).await {
            Ok(None) => en_note::en_note(state, Who::site(user), id).await,
            Ok(Some(fait)) => Ok(fait),
            Err(echec) => Err(echec),
        };
        match fait {
            Ok(fait) => (note, jours) = (Some(fait.note), Some(fait.jours)),
            Err(Echec::NotFound) => return Ok(None),
            Err(Echec::Gros(_)) => raison = Some("long"),
            Err(Echec::Mauvais(_)) => raison = Some("utf8"),
            Err(Echec::Conflit(_) | Echec::Partage | Echec::Protege(_)) => raison = Some("autre"),
            Err(Echec::Interne(error)) => {
                tracing::error!(
                    error = format!("{error:#}"),
                    "fichier Markdown resté fichier"
                );
                raison = Some("autre");
            }
        }
    }
    let lieu = match (note, fichier) {
        (Some(note), _) => lieu_de_la_note(db, user, note).await?,
        (None, Some(f)) => Some((f.space_id, f.folder_id)),
        (None, None) => None,
    };
    let Some((space, folder)) = lieu else {
        return Ok(None);
    };
    let space = ctx.space_by_id(space).ok_or(AppError::NotFound)?;
    // Demandé, mais pas remplacé : l'ancien est encore visible.
    let garde = match site.ancien {
        Some((Kind::Note, id)) => lieu_de_la_note(db, user, id).await?.is_some(),
        Some((_, id)) => voir(db, user, id).await?.is_some(),
        None => false,
    };
    Ok(Some(json!({
        "lieu": place_label(ctx, db, space, folder).await?,
        "note": note,
        "jours": jours,
        "raison": raison,
        "garde": garde,
    })))
}

/// L'espace et le dossier d'une note que le compte peut lire.
async fn lieu_de_la_note(
    db: &SqlitePool,
    user: i64,
    note: i64,
) -> sqlx::Result<Option<(i64, Option<i64>)>> {
    sqlx::query_as(
        "SELECT space_id, folder_id FROM notes
          WHERE id = ? AND space_id IN (SELECT space_id FROM space_access WHERE user_id = ?)",
    )
    .bind(note)
    .bind(user)
    .fetch_optional(db)
    .await
}

/// La question « même nom ». Un seul fichier en double : on parle de lui ; au-delà,
/// un seul choix pour tous.
#[derive(Template)]
#[template(path = "files/_meme_nom.html")]
struct Question {
    /// Les noms envoyés qui sont déjà pris.
    noms: Vec<String>,
    /// Combien de fichiers sont envoyés avec eux sans être en double.
    autres: usize,
    lieu: String,
    jours: i64,
    /// Ce qui porte déjà le nom, quand il n'y en a qu'un.
    nom: String,
    note: bool,
    quand: String,
    auteur: Option<String>,
    /// Le nom qu'aurait le nouveau avec « Garder les deux ».
    libre: String,
    /// Le nouveau deviendra une note.
    en_note: bool,
    /// Ceux dont l'ancien est en lecture seule pour ce compte : gardés.
    fermes: usize,
}

#[derive(Deserialize)]
pub struct Demande {
    noms: Vec<String>,
    space: Option<i64>,
    folder: Option<i64>,
}

/// `POST /files/memes-noms` : parmi ces noms, lesquels sont déjà pris là où les
/// fichiers vont arriver ? Rien (204), ou la question à poser et ce que chaque
/// fichier remplacerait. Ne parle que de ce que le compte peut lire.
pub async fn memes_noms(
    ctx: Ctx,
    State(state): State<AppState>,
    axum::Json(demande): axum::Json<Demande>,
) -> AppResult<Response> {
    let db = &state.db;
    let lieu = super::destination(&ctx, db, demande.space, demande.folder).await?;
    let notes = !ctx.tools.is_cut("notes");
    let la = voisins(&mut *db.acquire().await?, ctx.user.id, lieu, notes).await?;
    // À nom égal, le plus récent : c'est de lui que la question parle.
    let mut pris: HashMap<String, &Element> = HashMap::new();
    for element in &la {
        let place = pris.entry(element.cle()).or_insert(element);
        if element.date > place.date {
            *place = element;
        }
    }
    let doubles: Vec<(usize, String, &Element)> = demande
        .noms
        .iter()
        .enumerate()
        .filter_map(|(i, brut)| {
            let nom = clean_name(brut);
            let ancien = *pris.get(&cle_du_nom(&nom))?;
            Some((i, nom, ancien))
        })
        .collect();
    let Some((_, premier, ancien)) = doubles.first() else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    let auteurs = match ancien.sorte {
        Kind::Note => crate::notes::auteurs(db, ctx.user.id, Some(&[ancien.id])).await?,
        _ => super::auteurs(db, ctx.user.id, &[ancien.id]).await?,
    };
    let libre = nom_libre(premier, &pris.keys().cloned().collect());
    let titre = en_note::titre_du_nom(&libre).filter(|_| notes);
    let quand = time::ago(ancien.date, time::now());
    let space = ctx.space_by_id(lieu.0).ok_or(AppError::NotFound)?;
    let html = Question {
        autres: demande.noms.len() - doubles.len(),
        lieu: place_label(&ctx, db, space, lieu.1).await?,
        jours: trash::days_of_space(db, lieu.0).await?,
        nom: ancien.nom.clone(),
        note: ancien.sorte == Kind::Note,
        quand: if quand.starts_with(|c: char| c.is_ascii_digit()) {
            format!("le {quand}")
        } else {
            quand
        },
        // Sans couleur : l'auteur n'est plus membre de l'espace, on n'en dit rien.
        auteur: auteurs
            .get(&ancien.id)
            .filter(|a| !a.color.is_empty())
            .map(|a| a.name.clone()),
        en_note: titre.is_some(),
        fermes: doubles.iter().filter(|(_, _, e)| e.ferme).count(),
        libre: titre.unwrap_or(&libre).to_string(),
        noms: doubles.iter().map(|(_, nom, _)| nom.clone()).collect(),
    }
    .render()
    .map_err(anyhow::Error::from)?;
    let anciens: Vec<Value> = doubles
        .iter()
        .map(|(i, _, e)| json!({ "i": i, "ancien": format!("{}-{}", e.sorte.key(), e.id) }))
        .collect();
    Ok(axum::Json(json!({ "html": html, "doubles": anciens })).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_note_et_son_fichier_md_ont_le_meme_nom() {
        let note = |nom: &str| Element {
            sorte: Kind::Note,
            id: 1,
            nom: nom.into(),
            date: 0,
            ferme: false,
            lecture_seule: false,
        };
        assert_eq!(note("Été ").cle(), cle_du_nom("été.MD"));
        assert_eq!(cle_du_nom("a.markdown"), cle_du_nom("A.md"));
        assert_ne!(note("sujet.pdf").cle(), cle_du_nom("sujet.pdf"));
        assert_ne!(cle_du_nom("a.txt"), cle_du_nom("a.md"));
    }

    #[test]
    fn un_nom_pris_recoit_un_numero_libre() {
        let pris: HashSet<String> = ["tp.md", "tp (2).md", "sujet.pdf"].map(String::from).into();
        assert_eq!(nom_libre("TP.md", &pris), "TP (3).md");
        assert_eq!(nom_libre("Sujet.PDF", &pris), "Sujet (2).PDF");
        assert_eq!(nom_libre("autre.md", &pris), "autre.md");
        let long = format!("{}.md", "é".repeat(197));
        let libre = nom_libre(&long, &[cle_du_nom(&long)].into());
        assert_eq!(libre.chars().count(), NAME_MAX_CHARS);
        assert!(libre.ends_with(" (2).md"));
    }
}
