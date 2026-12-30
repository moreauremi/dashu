//! Exporter mes données (SPEC, « Réglages en menus », lot 6) : une archive
//! ZIP de tout ce qui appartient au compte, téléchargée depuis Réglages ›
//! Données.
//!
//! * `notes/<espace>/<dossier>/…/<titre>.md` : chaque note, en Markdown
//!   (le titre en `# Titre`, comme « Télécharger » d'une note) ;
//! * `fichiers/<espace>/<dossier>/…/<nom>` : chaque fichier, tel quel ;
//! * `taches.csv` (séparateur `;`, pour Excel en français), et `coches.csv` (les
//!   siennes dans le groupe de la classe) ;
//! * `agenda.ics` : les événements créés dans dashu ;
//! * `modeles/<nom>.md` : les modèles de notes ;
//! * `moments.csv` : les notes et les tâches rattachées à un événement, et les
//!   sujets corrigés ;
//! * `etiquettes.csv` : les étiquettes du compte et ce qu'elles marquent ;
//! * `profil.csv`, `photo.jpg` : le profil et les réglages du compte ;
//! * `messages-reactions.csv` : ses réactions ;
//! * `LISEZMOI.txt` : ce qu'il y a dedans, et ce qui n'y est pas.
//!
//! Seuls les espaces du compte (archivés compris) : ni les espaces rejoints,
//! qui appartiennent à leur propriétaire, ni la corbeille, ni Temporaire.
//!
//! L'archive s'écrit au fil de l'eau dans la réponse (`zip`) : la mémoire de
//! dashu ne dépend pas de la taille du compte. Un export à la fois par
//! compte ; un fichier absent du disque est noté dans `erreurs.txt` au lieu
//! d'arrêter l'export.

pub mod zip;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use sqlx::{Column as _, Row as _};
use tokio::io::AsyncWrite;

use crate::AppState;
use crate::auth::session::Ctx;
use crate::settings::instance::is_admin;
use crate::time;
use crate::web::{AppResult, see_other};

use self::zip::{ZipWriter, dos_time};

/// Comptes dont un export est en cours.
pub type Running = Arc<Mutex<HashSet<i64>>>;

/// Tant qu'elle vit, l'export du compte est « en cours ».
struct Guard {
    running: Running,
    user: i64,
}

impl Drop for Guard {
    fn drop(&mut self) {
        if let Ok(mut set) = self.running.lock() {
            set.remove(&self.user);
        }
    }
}

/// `GET /settings/donnees/export.zip`
pub async fn download(ctx: Ctx, State(state): State<AppState>) -> AppResult<Response> {
    let user = ctx.user.id;
    let started = state
        .exports
        .lock()
        .map(|mut set| set.insert(user))
        .unwrap_or(false);
    if !started {
        ctx.flash_error("Un export est déjà en cours : attends qu'il se termine.")
            .await?;
        return Ok(see_other("/settings/donnees"));
    }
    let guard = Guard {
        running: state.exports.clone(),
        user,
    };
    let email = ctx.user.email.clone();
    let now = time::now();
    let (writer, reader) = tokio::io::duplex(64 * 1024);
    let task_state = state.clone();
    tokio::spawn(async move {
        let _guard = guard;
        if let Err(error) = write(&task_state, user, &email, now, writer).await {
            // Le plus souvent : le téléchargement a été interrompu.
            tracing::warn!("export interrompu : {error}");
        }
    });

    let filename = format!("survol-{}.zip", time::paris_date(now).format("%Y-%m-%d"));
    let mut response = Body::from_stream(tokio_util::io::ReaderStream::new(reader)).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/zip"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        crate::files::attachment(&filename),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(crate::files::FILE_CSP),
    );
    tracing::info!("export des données");
    Ok(response)
}

/// Un nom sûr pour un chemin d'archive : sans séparateur ni caractère que
/// Windows refuse, sans point ni espace aux bouts, 120 caractères au plus.
fn clean(name: &str, fallback: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .take(120)
        .collect();
    let cleaned = cleaned.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned.to_string()
    }
}

/// Garde les chemins uniques (sans tenir compte de la casse, pour macOS et
/// Windows) : « Note.md », puis « Note (2).md ».
#[derive(Default)]
struct Names(HashSet<String>);

impl Names {
    fn unique(&mut self, path: &str) -> String {
        if self.0.insert(path.to_lowercase()) {
            return path.to_string();
        }
        let (stem, ext) = match path.rfind('.') {
            Some(dot) if dot > path.rfind('/').map_or(0, |s| s + 1) => path.split_at(dot),
            _ => (path, ""),
        };
        (2..)
            .map(|n| format!("{stem} ({n}){ext}"))
            .find(|candidate| self.0.insert(candidate.to_lowercase()))
            .expect("un nom libre")
    }
}

/// Heure et date DOS d'un instant, à l'heure de Paris.
fn modified(ts: i64) -> (u16, u16) {
    dos_time(time::paris(ts).naive_local())
}

/// Une ligne de `taches.csv`.
#[derive(sqlx::FromRow)]
struct Tache {
    space_id: i64,
    title: String,
    due_date: Option<String>,
    done: bool,
    done_at: Option<i64>,
    created_at: i64,
    due_time: Option<String>,
    priority: String,
    repeat: Option<String>,
    note: String,
    etapes: Option<String>,
}

/// Écrit l'archive du compte dans `out`.
async fn write<W: AsyncWrite + Unpin>(
    state: &AppState,
    user: i64,
    email: &str,
    now: i64,
    out: W,
) -> anyhow::Result<()> {
    let db = &state.db;
    let mut zip = ZipWriter::new(out);
    let stamp = modified(now);

    // Les espaces du compte, archivés compris ; un dossier par espace, au
    // nom unique.
    let spaces = sqlx::query!(
        r#"SELECT id AS "id!", name FROM spaces
           WHERE user_id = ? AND trash_of IS NULL AND deleted_at IS NULL
           ORDER BY position, id"#,
        user
    )
    .fetch_all(db)
    .await?;
    let mut space_dirs: HashMap<i64, String> = HashMap::new();
    let mut taken = Names::default();
    for space in &spaces {
        let dir = taken.unique(&clean(&space.name, "Espace"));
        space_dirs.insert(space.id, dir);
    }
    let space_names: HashMap<i64, String> = spaces.iter().map(|s| (s.id, s.name.clone())).collect();

    // Les dossiers de ces espaces : leur chemin, depuis l'espace.
    let folders = sqlx::query!(
        r#"SELECT f.id AS "id!", f.parent_id, f.name FROM folders f
           JOIN spaces s ON s.id = f.space_id
           WHERE s.user_id = ? AND s.trash_of IS NULL AND s.deleted_at IS NULL
             AND f.deleted_at IS NULL"#,
        user
    )
    .fetch_all(db)
    .await?;
    let parents: HashMap<i64, (Option<i64>, String)> = folders
        .into_iter()
        .map(|f| (f.id, (f.parent_id, clean(&f.name, "Dossier"))))
        .collect();
    let folder_path = |mut id: Option<i64>| {
        let mut parts = Vec::new();
        // Cinq niveaux au plus ; la borne protège d'une boucle en base.
        while let Some(current) = id {
            let Some((parent, name)) = parents.get(&current) else {
                break;
            };
            parts.push(name.clone());
            id = *parent;
            if parts.len() > 8 {
                break;
            }
        }
        parts.reverse();
        parts
    };
    let place = |root: &str, space: i64, folder: Option<i64>| {
        let mut path = vec![root.to_string(), space_dirs[&space].clone()];
        path.extend(folder_path(folder));
        path.join("/")
    };

    let mut names = Names::default();
    let readme = readme(email, now);
    zip.add_bytes("LISEZMOI.txt", stamp, readme.as_bytes())
        .await?;

    profil(db, user, &mut zip, stamp).await?;

    // Notes. Leur espace et leur nom resservent aux étiquettes.
    let mut noms_des_notes: HashMap<i64, (i64, String)> = HashMap::new();
    let notes = sqlx::query!(
        r#"SELECT n.id AS "id!", n.space_id, n.folder_id, n.title, n.body_md, n.updated_at
           FROM notes n JOIN spaces s ON s.id = n.space_id
           WHERE s.user_id = ? AND s.trash_of IS NULL AND s.deleted_at IS NULL
             AND n.deleted_at IS NULL
           ORDER BY n.id"#,
        user
    )
    .fetch_all(db)
    .await?;
    for note in &notes {
        let cle = crate::notes::cle::cle();
        let (title, body) = (
            cle.titre(note.id, &note.title)?,
            cle.texte(note.id, &note.body_md)?,
        );
        let nom = crate::notes::nom_de(db, note.id, title.clone())
            .await
            .map_err(|e| anyhow::anyhow!("export d'une note : {e:?}"))?;
        let dir = place("notes", note.space_id, note.folder_id);
        let path = names.unique(&format!("{dir}/{}.md", clean(&nom, "Sans titre")));
        let body = crate::notes::export::markdown_file(&title, &body);
        zip.add_bytes(&path, modified(note.updated_at), body.as_bytes())
            .await?;
        noms_des_notes.insert(note.id, (note.space_id, nom));
    }

    // Tableaux, lus et déchiffrés un par un, module éteint ou non.
    for t in crate::tableaux::a_exporter(db, user)
        .await
        .map_err(|e| anyhow::anyhow!("export des tableaux : {e:?}"))?
    {
        let dir = place("tableaux", t.space_id, None);
        let path = names.unique(&format!(
            "{dir}/{}.excalidraw",
            clean(&t.titre, "Sans titre")
        ));
        let fichier = crate::tableaux::fichier(db, t.id)
            .await
            .map_err(|e| anyhow::anyhow!("export d'un tableau : {e:?}"))?;
        zip.add_bytes(&path, modified(t.updated_at), fichier.as_bytes())
            .await?;
    }

    // Fichiers, lus sur le disque au fil de l'eau.
    let mut missing = Vec::new();
    if let Some(files) = &state.config.files {
        for file in crate::files::pour_export(db, user).await? {
            let dir = place("fichiers", file.space_id, file.folder_id);
            let path = names.unique(&format!("{dir}/{}", clean(&file.name, "fichier")));
            match tokio::fs::File::open(file.contenu.chemin(files)).await {
                Ok(content) => {
                    zip.add_reader(&path, modified(file.updated_at), content)
                        .await?;
                }
                Err(_) => missing.push(path),
            }
        }
    }

    // Étiquettes : celles du compte seulement, avec les notes et les fichiers de
    // l'archive qu'elles marquent. Une étiquette qui n'en marque aucun (espace
    // rejoint, corbeille) sort seule, sans nommer ce qui n'est pas exporté.
    type Marque = (String, Option<i64>, Option<i64>, Option<String>);
    let marques: Vec<Marque> = sqlx::query_as(
        "SELECT t.name, nt.note_id, NULL, NULL
           FROM tags t JOIN note_tags nt ON nt.tag_id = t.id WHERE t.user_id = ?1
         UNION ALL
         SELECT t.name, NULL, f.space_id, f.name
           FROM tags t JOIN file_tags ft ON ft.tag_id = t.id
           JOIN files f ON f.id = ft.file_id JOIN spaces s ON s.id = f.space_id
          WHERE t.user_id = ?1 AND s.user_id = ?1 AND s.trash_of IS NULL
            AND s.deleted_at IS NULL AND f.deleted_at IS NULL AND f.expires_at IS NULL
         UNION ALL
         SELECT name, NULL, NULL, NULL FROM tags WHERE user_id = ?1",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    let mut lignes = Vec::new();
    let mut seules = BTreeSet::new();
    for (etiquette, note, espace, fichier) in marques {
        let (quoi, trouve) = match note {
            Some(id) => ("note", noms_des_notes.get(&id).cloned()),
            None => ("fichier", espace.zip(fichier)),
        };
        match trouve {
            Some((espace, nom)) => {
                let espace = space_names.get(&espace).cloned().unwrap_or_default();
                lignes.push([etiquette, espace, quoi.to_string(), nom]);
            }
            None => {
                seules.insert(etiquette);
            }
        }
    }
    for [etiquette, ..] in &lignes {
        seules.remove(etiquette);
    }
    lignes.extend(
        seules
            .into_iter()
            .map(|e| [e, String::new(), String::new(), String::new()]),
    );
    if !lignes.is_empty() {
        lignes.sort();
        let mut csv = String::from("\u{feff}étiquette;espace;quoi;nom\r\n");
        for ligne in lignes {
            csv.push_str(&ligne.map(|v| csv_field(&v)).join(";"));
            csv.push_str("\r\n");
        }
        zip.add_bytes("etiquettes.csv", stamp, csv.as_bytes())
            .await?;
    }

    // Tâches.
    let tasks: Vec<Tache> = sqlx::query_as(
        "SELECT t.space_id, t.title, t.due_date, t.done, t.done_at, t.created_at,
                t.due_time, t.priority, t.repeat, t.note,
                (SELECT group_concat(iif(i.done, '[x] ', '[ ] ') || i.title, char(10)
                                     ORDER BY i.position, i.id)
                   FROM task_items i WHERE i.task_id = t.id) AS etapes
           FROM tasks t JOIN spaces s ON s.id = t.space_id
          WHERE s.user_id = ? AND s.trash_of IS NULL AND s.deleted_at IS NULL
          ORDER BY t.space_id, t.done, t.due_date, t.created_at",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    let mut csv = String::from(
        "\u{feff}espace;titre;échéance;faite;cochée le;créée le;heure;priorité;répétition;note;étapes\r\n",
    );
    for task in tasks {
        let day = |ts: i64| time::paris(ts).format("%Y-%m-%d %H:%M").to_string();
        let priorite = match task.priority.as_str() {
            "low" => "basse",
            "high" => "haute",
            _ => "normale",
        };
        let row = [
            space_names.get(&task.space_id).cloned().unwrap_or_default(),
            task.title,
            task.due_date.unwrap_or_default(),
            if task.done { "oui" } else { "non" }.to_string(),
            task.done_at.map(day).unwrap_or_default(),
            day(task.created_at),
            task.due_time.unwrap_or_default(),
            priorite.to_string(),
            task.repeat
                .and_then(|r| crate::tasks::repeat::Rule::parse(&r))
                .map(|r| r.label())
                .unwrap_or_default(),
            task.note,
            task.etapes.unwrap_or_default(),
        ];
        csv.push_str(&row.map(|v| csv_field(&v)).join(";"));
        csv.push_str("\r\n");
    }
    zip.add_bytes("taches.csv", stamp, csv.as_bytes()).await?;

    // Ses coches dans le groupe de la classe, dont les tâches sont à un autre.
    let coches: Vec<(String, String, String, String, Option<i64>)> = sqlx::query_as(
        "SELECT s.name, t.title, '', c.etat, c.done_at
           FROM coches c JOIN tasks t ON t.id = c.task_id JOIN spaces s ON s.id = t.space_id
          WHERE c.user_id = ?1
         UNION ALL
         SELECT s.name, t.title, i.title, iif(c.done, 'done', 'todo'), NULL
           FROM coches_etapes c JOIN task_items i ON i.id = c.item_id
           JOIN tasks t ON t.id = i.task_id JOIN spaces s ON s.id = t.space_id
          WHERE c.user_id = ?1
          ORDER BY 1, 2, 3",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    if !coches.is_empty() {
        let mut csv = String::from("\u{feff}espace;tâche;étape;état;cochée le\r\n");
        for (espace, tache, etape, etat, le) in coches {
            let etat = match etat.as_str() {
                "done" => "faite",
                "doing" => "en cours",
                _ => "à faire",
            };
            let le = le.map(|ts| time::paris(ts).format("%Y-%m-%d %H:%M").to_string());
            let row = [espace, tache, etape, etat.into(), le.unwrap_or_default()];
            csv.push_str(&row.map(|v| csv_field(&v)).join(";"));
            csv.push_str("\r\n");
        }
        zip.add_bytes("coches.csv", stamp, csv.as_bytes()).await?;
    }

    // Modèles de notes.
    let modeles: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT name, body_md, created_at FROM note_templates WHERE user_id = ? ORDER BY id",
    )
    .bind(user)
    .fetch_all(db)
    .await?;
    for (nom, texte, cree_le) in modeles {
        let path = names.unique(&format!("modeles/{}.md", clean(&nom, "Sans titre")));
        zip.add_bytes(&path, modified(cree_le), texte.as_bytes())
            .await?;
    }

    // Événements créés dans dashu : ceux du compte, espaces rejoints compris.
    // Ceux que d'autres montrent au groupe sont dans leur export à eux.
    let events = sqlx::query!(
        r#"SELECT e.id AS "id!", e.space_id, e.title, e.location, e.starts_at, e.ends_at,
                  e.all_day AS "all_day!: bool", e.updated_at
           FROM events e JOIN spaces s ON s.id = e.space_id
           WHERE e.user_id = ? AND s.trash_of IS NULL AND s.deleted_at IS NULL
           ORDER BY e.starts_at"#,
        user
    )
    .fetch_all(db)
    .await?;
    let mut ics = Ics::new(now);
    for event in &events {
        ics.event(&IcsEvent {
            id: event.id,
            title: &event.title,
            location: &event.location,
            category: space_names.get(&event.space_id).map_or("", String::as_str),
            starts_at: event.starts_at,
            ends_at: event.ends_at,
            all_day: event.all_day,
            updated_at: event.updated_at,
        });
    }
    zip.add_bytes("agenda.ics", stamp, ics.finish().as_bytes())
        .await?;

    // Journal d'alternance : la portabilité suit la donnée, tant que le compte
    // a des lignes, que le module soit allumé ou non.
    let journal = crate::journal::tous(db, user).await?;
    if !journal.is_empty() {
        let mut csv = String::from("\u{feff}jour;lieu;faits;appris;difficultés\r\n");
        for j in &journal {
            let row = [&j.jour, &j.lieu, &j.missions, &j.appris, &j.difficultes];
            csv.push_str(&row.map(|v| csv_field(v)).join(";"));
            csv.push_str("\r\n");
        }
        zip.add_bytes("journal-alternance.csv", stamp, csv.as_bytes())
            .await?;
    }

    let (accord, version, retrait) = crate::messagerie::accord::trace(db, user).await?;
    if accord.is_some() || retrait.is_some() {
        let date = |ts: Option<i64>| {
            ts.map(|ts| time::paris(ts).format("%Y-%m-%d %H:%M").to_string())
                .unwrap_or_default()
        };
        let csv = format!(
            "\u{feff}accord;version;retrait\r\n{};{};{}\r\n",
            date(accord),
            version.unwrap_or_default(),
            date(retrait)
        );
        zip.add_bytes("messages-accord.csv", stamp, csv.as_bytes())
            .await?;
    }

    let demandes = crate::messagerie::demandes::traces(db, user).await?;
    if !demandes.is_empty() {
        let mut csv = String::from("\u{feff}sens;personne;date;réponse\r\n");
        for d in &demandes {
            let date = time::paris(d.le).format("%Y-%m-%d %H:%M").to_string();
            let row = [&d.sens, &d.nom, &date, &d.reponse];
            csv.push_str(&row.map(|v| csv_field(v)).join(";"));
            csv.push_str("\r\n");
        }
        zip.add_bytes("messages-demandes.csv", stamp, csv.as_bytes())
            .await?;
    }

    // Messagerie : ce que le compte a écrit, jamais ce que les autres ont écrit.
    let messages = crate::messagerie::ecrits(db, user).await?;
    if !messages.is_empty() {
        let mut csv = String::from("\u{feff}conversation;date;message;accès donné\r\n");
        for (conversation, at, texte, donnes) in &messages {
            let date = time::paris(*at).format("%Y-%m-%d %H:%M").to_string();
            let row = [
                conversation,
                &date,
                texte,
                donnes.as_deref().unwrap_or_default(),
            ];
            csv.push_str(&row.map(csv_field).join(";"));
            csv.push_str("\r\n");
        }
        zip.add_bytes("messages.csv", stamp, csv.as_bytes()).await?;
    }

    let reactions = crate::messagerie::reactions_du_compte(db, user).await?;
    if !reactions.is_empty() {
        let mut csv = String::from("\u{feff}conversation;réaction\r\n");
        for (conversation, emoji) in &reactions {
            csv.push_str(&[conversation, emoji].map(|v| csv_field(v)).join(";"));
            csv.push_str("\r\n");
        }
        zip.add_bytes("messages-reactions.csv", stamp, csv.as_bytes())
            .await?;
    }

    // Annonces : quand elles se sont affichées, « J'ai compris », le courriel.
    let annonces = crate::annonces::traces(db, user).await?;
    if !annonces.is_empty() {
        let mut csv = String::from("\u{feff}annonce;publiée;affichée;j'ai compris;courriel\r\n");
        let date = |ts: i64| time::paris(ts).format("%Y-%m-%d %H:%M").to_string();
        for a in annonces {
            let [vue, lue, envoye] =
                [a.vue_le, a.lue_le, a.envoye_le].map(|ts| ts.map(date).unwrap_or_default());
            let row = [a.titre, date(a.publiee_le), vue, lue, envoye];
            csv.push_str(&row.map(|v| csv_field(&v)).join(";"));
            csv.push_str("\r\n");
        }
        zip.add_bytes("annonces.csv", stamp, csv.as_bytes()).await?;
    }

    // Candidatures : même règle que le journal. Le contact est une donnée d'un
    // tiers que le compte a saisie : elle sort avec le reste.
    let candidatures = crate::candidatures::toutes(db, user).await?;
    if !candidatures.is_empty() {
        let mut csv = String::from(
            "\u{feff}organisme;poste;lien;étape;envoyée le;entretien le;heure;réponse le;contact;e-mail du contact;note;relance le\r\n",
        );
        for c in &candidatures {
            let vide = String::new();
            let row = [
                &c.organisme,
                &c.poste,
                &c.lien,
                &c.etape,
                c.envoye_le.as_ref().unwrap_or(&vide),
                c.entretien_le.as_ref().unwrap_or(&vide),
                c.entretien_a.as_ref().unwrap_or(&vide),
                c.reponse_le.as_ref().unwrap_or(&vide),
                &c.contact_nom,
                &c.contact_email,
                &c.note,
                c.relance_le.as_ref().unwrap_or(&vide),
            ];
            csv.push_str(&row.map(|v| csv_field(v)).join(";"));
            csv.push_str("\r\n");
        }
        zip.add_bytes("candidatures.csv", stamp, csv.as_bytes())
            .await?;
    }

    // Minuteur de travail : de même, module allumé ou non. Durées en secondes.
    let seances = crate::minuteur::toutes(db, user).await?;
    if !seances.is_empty() {
        let mut csv =
            String::from("\u{feff}debut;tache;phase;travail_secondes;duree_prevue_secondes\r\n");
        for s in &seances {
            let debut = crate::time::paris(s.created_at).to_rfc3339();
            let row = [
                debut,
                s.titre.clone(),
                s.phase.clone(),
                s.travail_s.to_string(),
                s.duree_s.to_string(),
            ];
            csv.push_str(&row.map(|v| csv_field(&v)).join(";"));
            csv.push_str("\r\n");
        }
        zip.add_bytes("minuteur.csv", stamp, csv.as_bytes()).await?;
    }

    // Un moment et son fil : ce qui tient à un événement, puis les sujets corrigés.
    use crate::dashboard::jour::moment;
    let liens = moment::liens_du_compte(db, user).await?;
    let corrections = moment::corrections_du_compte(db, user).await?;
    if !liens.is_empty() || !corrections.is_empty() {
        let mut csv = String::from("\u{feff}espace;événement;date;quoi;contenu\r\n");
        let espace = |id: &i64| space_names.get(id).cloned().unwrap_or_default();
        let mut lignes = Vec::new();
        // Ni les espaces rejoints, comme pour les notes et les tâches.
        let a_moi = liens.iter().filter(|l| space_names.contains_key(&l.0));
        for (id, titre, debut, note, tache) in a_moi {
            let (quoi, contenu) = match (note, tache) {
                (Some(note), _) => {
                    let lue = crate::notes::cle::lire_note(db, *note).await?;
                    ("note", lue.unwrap_or_default().0)
                }
                (_, tache) => ("tâche", tache.clone().unwrap_or_default()),
            };
            let date = time::paris(*debut).format("%Y-%m-%d %H:%M").to_string();
            lignes.push([espace(id), titre.clone(), date, quoi.into(), contenu]);
        }
        for (id, nom, sujet) in &corrections {
            let sujet = if sujet.is_empty() { "aucun" } else { sujet };
            let vide = String::new();
            lignes.push([espace(id), nom.clone(), vide, "sujet".into(), sujet.into()]);
        }
        for ligne in lignes {
            csv.push_str(&ligne.map(|v| csv_field(&v)).join(";"));
            csv.push_str("\r\n");
        }
        zip.add_bytes("moments.csv", stamp, csv.as_bytes()).await?;
    }

    // Révisions : les fiches des espaces du compte et sa progression, tant qu'il
    // en a, que le module soit allumé ou non.
    let fiches = crate::revisions::export_compte(db, user).await?;
    if !fiches.is_empty() {
        let mut csv = String::from("\u{feff}espace;paquet;question;réponse;étape;échéance\r\n");
        for f in &fiches {
            let etape = f.etape.map(|e| e.to_string()).unwrap_or_default();
            let echeance = f.echeance.clone().unwrap_or_default();
            let row = [
                &f.espace,
                &f.paquet,
                &f.question,
                &f.reponse,
                &etape,
                &echeance,
            ];
            csv.push_str(&row.map(|v| csv_field(v)).join(";"));
            csv.push_str("\r\n");
        }
        zip.add_bytes("revisions.csv", stamp, csv.as_bytes())
            .await?;
    }

    memoire(state, user, &mut zip, stamp, &mut missing).await?;

    if !missing.is_empty() {
        let text = format!(
            "Ces éléments ne sont pas dans l'archive (fichiers en base mais absents du disque du serveur, ou mémoire qui n'a pas répondu).\r\n\r\n{}\r\n",
            missing.join("\r\n")
        );
        zip.add_bytes("erreurs.txt", stamp, text.as_bytes()).await?;
    }
    zip.finish().await?;
    Ok(())
}

/// `profil.csv` : ce que le compte a saisi ou choisi dans Réglages, une ligne
/// par colonne de la requête, qui en donne le nom. `photo.jpg` : sa photo.
/// Colonnes citées une à une : jamais une empreinte, un identifiant de Google
/// ou de Microsoft, ni une colonne ajoutée plus tard sans y penser.
async fn profil<W: AsyncWrite + Unpin>(
    db: &sqlx::SqlitePool,
    user: i64,
    zip: &mut ZipWriter<W>,
    stamp: (u16, u16),
) -> anyhow::Result<()> {
    let ligne = sqlx::query(
        r#"SELECT u.email AS "adresse e-mail", u.first_name AS "prénom", u.last_name AS "nom",
                  u.username AS "nom d'utilisateur",
                  (SELECT o.nom FROM organisations o WHERE o.id = u.organisation_id) AS "école",
                  iif(u.trouvable, 'oui', 'non') AS "me trouver par mon nom d'utilisateur",
                  iif(u.annuaire_photo, 'oui', 'non') AS "ma photo dans l'annuaire de l'école",
                  iif(u.messages_lus, 'oui', 'non') AS "montrer quand j'ai lu un message",
                  u.palette AS "thème",
                  CASE u.theme WHEN 'light' THEN 'clair' WHEN 'dark' THEN 'sombre'
                       ELSE 'automatique' END AS "clair ou sombre",
                  CASE u.ui_size WHEN 'small' THEN 'petite' WHEN 'large' THEN 'grande'
                       ELSE 'normale' END AS "taille de l'interface",
                  iif(u.sidebar_floating, 'oui', 'non') AS "barre latérale détachée",
                  coalesce(u.mobile_tabs, 'par défaut') AS "raccourcis du téléphone",
                  iif(u.reduce_motion, 'oui', 'non') AS "réduire les animations",
                  iif(u.launch_screen, 'oui', 'non') AS "écran de lancement",
                  iif(u.note_width = 'wide', 'large', 'normale') AS "largeur des notes",
                  CASE u.note_font WHEN 'serif' THEN 'avec empattement' WHEN 'mono' THEN 'chasse fixe'
                       ELSE 'sans empattement' END AS "police des notes",
                  iif(u.spellcheck, 'oui', 'non') AS "correcteur orthographique",
                  (SELECT s.name FROM spaces s WHERE s.id = u.moment_space AND s.user_id = u.id)
                       AS "espace des jours sans cours",
                  CASE u.done_tasks WHEN 'now' THEN 'disparaissent tout de suite'
                       WHEN 'never' THEN 'restent visibles'
                       ELSE 'restent jusqu''à minuit' END AS "tâches cochées",
                  CASE u.cal_week WHEN 'auto' THEN 'automatique' ELSE u.cal_week || ' jours' END
                       AS "semaine de l'agenda",
                  coalesce(u.cal_start_hour || ' h', 'automatique') AS "début de la grille",
                  coalesce(u.cal_end_hour || ' h', 'automatique') AS "fin de la grille",
                  coalesce(u.remind_tasks_hour || ' h', 'non') AS "rappel des tâches",
                  iif(u.remind_events, u.remind_events || ' min avant', 'non') AS "rappel des événements",
                  iif(u.remind_courses, u.remind_courses || ' min avant', 'non') AS "rappel des cours",
                  iif(u.notify_invitations, 'oui', 'non') AS "notifications d'invitation",
                  iif(u.notify_jobs, 'oui', 'non') AS "notifications de conversion",
                  iif(u.notify_messages, 'oui', 'non') AS "notifications de message",
                  u.trash_days || ' jours' AS "garde de la corbeille",
                  u.avatar
             FROM users u WHERE u.id = ?"#,
    )
    .bind(user)
    .fetch_one(db)
    .await?;
    let mut csv = String::from("\u{feff}quoi;valeur\r\n");
    for colonne in ligne.columns().iter().filter(|c| c.name() != "avatar") {
        let valeur: Option<String> = ligne.try_get(colonne.ordinal())?;
        let champs = [colonne.name(), valeur.as_deref().unwrap_or_default()];
        csv.push_str(&champs.map(csv_field).join(";"));
        csv.push_str("\r\n");
    }
    zip.add_bytes("profil.csv", stamp, csv.as_bytes()).await?;
    if let Some(photo) = ligne.try_get::<Option<Vec<u8>>, _>("avatar")? {
        zip.add_bytes("photo.jpg", stamp, &photo).await?;
    }
    Ok(())
}

/// `memoire.zip` : le vault du locataire du compte (SPEC, « Cycle de vie »),
/// seulement pour un compte non administrateur qui en a un. Jamais `principal`.
/// Mémoire injoignable : une ligne dans `erreurs.txt`, l'export continue.
async fn memoire<W: AsyncWrite + Unpin>(
    state: &AppState,
    user: i64,
    zip: &mut ZipWriter<W>,
    stamp: (u16, u16),
    missing: &mut Vec<String>,
) -> anyhow::Result<()> {
    let Some(base) = state.memoire.as_ref().filter(|m| m.ouverte()) else {
        return Ok(());
    };
    if is_admin(&state.db, user)
        .await
        .map_err(|e| anyhow::anyhow!("{e:?}"))?
    {
        return Ok(());
    }
    let Some(id) = sqlx::query_scalar!(
        "SELECT locataire FROM memoire_locataires WHERE user_id = ?",
        user
    )
    .fetch_optional(&state.db)
    .await?
    else {
        return Ok(());
    };
    let Some(vue) = base.chez(&id) else {
        missing.push("memoire.zip : mémoire non réglée".to_string());
        return Ok(());
    };
    match vue.vault_zip().await {
        Ok(flux) => zip.add_reader("memoire.zip", stamp, flux).await?,
        Err(error) => missing.push(format!("memoire.zip : {}", error.message())),
    }
    Ok(())
}

fn readme(email: &str, now: i64) -> String {
    let when = time::paris(now).format("%d/%m/%Y à %H:%M");
    format!(
        "Export de {app}, le {when} (heure de Paris), compte {email}.\r\n\
         \r\n\
         notes/      une note par fichier Markdown (.md), rangées par espace et par dossier\r\n\
         fichiers/   les fichiers, avec leur nom, rangés de la même façon\r\n\
         profil.csv  ton profil et tes réglages ; photo.jpg, ta photo, si tu en as mis une\r\n\
         etiquettes.csv  tes étiquettes, avec les notes et les fichiers de cette archive qu'elles marquent, si tu en as\r\n\
         taches.csv  les tâches (séparateur « ; », s'ouvre dans Excel ou Numbers)\r\n\
         coches.csv  tes coches sur les tâches du groupe de ta classe, s'il y en a\r\n\
         modeles/    tes modèles de notes, si tu en as\r\n\
         agenda.ics  les événements que tu as créés dans {app}, à importer dans un agenda\r\n\
         moments.csv  tes notes et tes tâches rattachées à un événement, et les sujets que tu as corrigés, s'il y en a\r\n\
         journal-alternance.csv  ton journal d'alternance, si tu en as un (même outil éteint)\r\n\
         messages.csv  les messages que tu as écrits, et les notes ou fichiers que tu y as ouverts, si tu en as ; pas ceux des autres\r\n\
         messages-reactions.csv  tes réactions, avec la conversation, si tu en as ; pas les messages des autres\r\n\
         annonces.csv  les annonces de Survol que tu as reçues, avec les dates, s'il y en a\r\n\
         messages-demandes.csv  tes demandes par @nom, envoyées et reçues, et ton réglage, s'il y en a\r\n\
         messages-accord.csv  la date de ton accord à Messages, ou de ton refus, si tu as répondu\r\n\
         candidatures.csv  tes candidatures, avec le contact que tu y as noté, si tu en as (même outil éteint)\r\n\
         minuteur.csv  tes séances du minuteur, si tu en as (même outil éteint)\r\n\
         revisions.csv  tes fiches de révision et ta progression, si tu en as (espaces à toi, même outil éteint)\r\n\
         tableaux/   tes tableaux, si tu en as (même outil éteint) ; s'ouvrent sur excalidraw.com\r\n\
         memoire.zip ta mémoire de Claude (tes notes), si tu en as une : un zip dans le zip\r\n\
         \r\n\
         Ne sont pas dans l'export : les espaces rejoints (ils appartiennent à leur\r\n\
         propriétaire), la corbeille, Temporaire, l'historique de tes notes (gardé 30 jours,\r\n\
         à lire dans chaque note), les agendas iCal importés (Pronote),\r\n\
         les événements que d'autres montrent à un groupe (ils sont à leur auteur),\r\n\
         les signalements, les blocages et une suspension, tes appareils, tes invitations,\r\n\
         les dates de ton compte (création, conditions acceptées), tes identifiants Google et\r\n\
         Microsoft, les réglages de chaque espace et de chaque outil, et les jetons. Pour les\r\n\
         avoir, demande-les :\r\n\
         support@survol.dev.\r\n",
        app = crate::assets::APP_NAME,
    )
}

/// Un champ CSV : entre guillemets s'il contient `;`, `"` ou un retour à la
/// ligne (les guillemets doublés). Un champ qui commence par `=`, `+`, `-`
/// ou `@` est précédé d'une apostrophe : un tableur ne doit pas l'exécuter
/// comme une formule.
pub(crate) fn csv_field(value: &str) -> String {
    let value = if value.starts_with(['=', '+', '-', '@']) {
        format!("'{value}")
    } else {
        value.to_string()
    };
    if value.contains([';', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

struct IcsEvent<'a> {
    id: i64,
    title: &'a str,
    location: &'a str,
    category: &'a str,
    starts_at: i64,
    ends_at: i64,
    all_day: bool,
    updated_at: i64,
}

/// Un agenda iCalendar (RFC 5545) : lignes en CRLF, pliées à 75 octets.
struct Ics {
    out: String,
    stamp: String,
}

fn utc(ts: i64) -> String {
    chrono::DateTime::from_timestamp(ts, 0)
        .unwrap_or_default()
        .format("%Y%m%dT%H%M%SZ")
        .to_string()
}

/// Échappe un texte iCalendar : `\`, `;`, `,` et les retours à la ligne.
fn ics_text(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\\n")
        .replace(['\n', '\r'], "\\n")
}

impl Ics {
    fn new(now: i64) -> Self {
        let mut ics = Ics {
            out: String::new(),
            stamp: utc(now),
        };
        ics.line("BEGIN:VCALENDAR");
        ics.line("VERSION:2.0");
        ics.line(&format!("PRODID:-//{}//dashu//FR", crate::assets::APP_NAME));
        ics.line("CALSCALE:GREGORIAN");
        ics
    }

    /// Ajoute une ligne, pliée : 75 octets au plus, la suite après un
    /// retour et une espace, sans couper un caractère.
    fn line(&mut self, text: &str) {
        let mut width = 0;
        for c in text.chars() {
            let len = c.len_utf8();
            if width + len > 75 {
                self.out.push_str("\r\n ");
                width = 1;
            }
            self.out.push(c);
            width += len;
        }
        self.out.push_str("\r\n");
    }

    fn event(&mut self, event: &IcsEvent<'_>) {
        self.line("BEGIN:VEVENT");
        self.line(&format!("UID:evenement-{}@dashu", event.id));
        let stamp = self.stamp.clone();
        self.line(&format!("DTSTAMP:{stamp}"));
        self.line(&format!("LAST-MODIFIED:{}", utc(event.updated_at)));
        if event.all_day {
            let day = |ts: i64| time::paris_date(ts).format("%Y%m%d").to_string();
            self.line(&format!("DTSTART;VALUE=DATE:{}", day(event.starts_at)));
            self.line(&format!("DTEND;VALUE=DATE:{}", day(event.ends_at)));
        } else {
            self.line(&format!("DTSTART:{}", utc(event.starts_at)));
            self.line(&format!("DTEND:{}", utc(event.ends_at)));
        }
        self.line(&format!("SUMMARY:{}", ics_text(event.title)));
        if !event.location.is_empty() {
            self.line(&format!("LOCATION:{}", ics_text(event.location)));
        }
        if !event.category.is_empty() {
            self.line(&format!("CATEGORIES:{}", ics_text(event.category)));
        }
        self.line("END:VEVENT");
    }

    fn finish(mut self) -> String {
        self.line("END:VCALENDAR");
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noms_surs_et_uniques() {
        assert_eq!(clean("Cours / TD : réseaux?", "x"), "Cours _ TD _ réseaux_");
        assert_eq!(clean("  ..  ", "Sans titre"), "Sans titre");
        assert_eq!(clean("..", "Sans titre"), "Sans titre");
        assert_eq!(clean("a\u{0}b", "x"), "a_b");
        assert_eq!(clean(&"é".repeat(200), "x").chars().count(), 120);
        let mut names = Names::default();
        assert_eq!(names.unique("notes/Perso/Note.md"), "notes/Perso/Note.md");
        assert_eq!(
            names.unique("notes/Perso/note.md"),
            "notes/Perso/note (2).md"
        );
        assert_eq!(
            names.unique("notes/Perso/Note.md"),
            "notes/Perso/Note (3).md"
        );
        assert_eq!(names.unique("fichiers/v1.2/sans"), "fichiers/v1.2/sans");
        assert_eq!(names.unique("fichiers/v1.2/sans"), "fichiers/v1.2/sans (2)");
    }

    #[test]
    fn champs_csv() {
        assert_eq!(csv_field("simple"), "simple");
        assert_eq!(csv_field("a;b"), "\"a;b\"");
        assert_eq!(csv_field("il a dit \"oui\""), "\"il a dit \"\"oui\"\"\"");
        assert_eq!(csv_field("=SOMME(A1)"), "'=SOMME(A1)");
        assert_eq!(csv_field("-2"), "'-2");
    }

    #[test]
    fn agenda_ics() {
        let mut ics = Ics::new(0);
        ics.event(&IcsEvent {
            id: 7,
            title: "Cours, TD; réseau\\x",
            location: "",
            category: "École",
            starts_at: 1_765_184_400, // 8 décembre 2025, 9 h UTC
            ends_at: 1_765_188_000,
            all_day: false,
            updated_at: 0,
        });
        let long = "é".repeat(60);
        ics.line(&format!("SUMMARY:{long}"));
        let text = ics.finish();
        assert!(text.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n"));
        assert!(text.contains("SUMMARY:Cours\\, TD\\; réseau\\\\x\r\n"));
        assert!(text.contains("UID:evenement-7@dashu\r\n"));
        assert!(text.contains("DTSTART:20251208T090000Z\r\n"));
        assert!(text.ends_with("END:VCALENDAR\r\n"));
        for line in text.split("\r\n") {
            assert!(line.len() <= 75, "ligne trop longue : {line}");
        }
    }
}
