//! Ce que la page Confidentialité promet d'un compte : tout s'exporte, ou est
//! listé ici ; tout disparaît quand il est supprimé, ou reste chez un autre et
//! est listé ici. Une ligne de Bob dans chaque table de la base : une table
//! neuve fait échouer l'essai tant qu'elle n'est pas dans [`LIGNES`] ou dans
//! [`SANS_PERSONNE`].

use std::collections::{BTreeMap, BTreeSet};

use crate::common::*;
use axum::http::StatusCode;
use sqlx::Row;

/// Le numéro de Bob : ce nombre, où qu'il soit dans la base, c'est lui.
const NUMERO: i64 = 987_654_321;

/// Tables sans donnée d'un compte : l'installation, les écoles, et des
/// empreintes ou des numéros qui ne sont reliés à personne.
const SANS_PERSONNE: &[&str] = &[
    "_sqlx_migrations",
    // Un texte de Survol à tous, sans auteur.
    "annonce_brouillon",
    "calendar_numero",
    "clair_a_effacer",
    "courrier_envois",
    "empreintes_suspension",
    "instance_settings",
    "organisation_domaines",
    "organisation_liens",
    "organisations",
    "semaines_ecole",
    "stripe_evenements",
    "stripe_orphelins",
    "validations",
    // Ont leur essai : `supprimer_son_compte_supprime_sa_memoire`, et la
    // révocation chez Google dans `agenda_evenements`.
    "memoire_locataires",
    "google_accounts",
];

/// Une ligne de Bob par table. `{b}` : Bob, `{a}` : Alice, `{pb}` : un espace de
/// Bob, `{ea}` : un espace d'Alice que Bob a rejoint. Un texte qui commence par
/// `zq` doit disparaître avec Bob ; par `legs`, il reste chez Alice.
const LIGNES: &str = "
INSERT INTO allowed_emails (email, added_at) VALUES ('bob@example.test', 0);
INSERT INTO quota_changes (email, changed_at) VALUES ('Bob@example.test', 0);
INSERT INTO email_tokens (token_hash, kind, email, user_id, created_at, expires_at) VALUES ('zqreinit', 'reinit', 'bob@example.test', {b}, 0, 1);
INSERT INTO email_tokens (token_hash, kind, email, created_at, expires_at) VALUES ('zqinscription', 'inscription_org', 'bob@example.test', 0, 1);
INSERT INTO invitations (token_hash, invitant_id, email, created_at, expires_at) VALUES ('zqinvitation', {b}, 'zqinvitee', 0, 9);
INSERT INTO invitations_tentees (user_id, at) VALUES ({b}, 0);
INSERT INTO recherches_tentees (user_id, at) VALUES ({b}, 0);
INSERT INTO abonnement_demandes (compte_id, palier, demande_le, jeton) VALUES ({b}, 'zqpalier', 0, 'zqpaiement');
INSERT INTO abonnements (compte_id, client_stripe, maj_le) VALUES ({b}, 'zqclient', 0);
INSERT INTO activite_jour (user_id, jour) VALUES ({b}, 1);
INSERT INTO annonces (id, titre, texte, publiee_le, fin_le, comptes) VALUES (9001, 'Une annonce', 'x', 0, 1, 2);
INSERT INTO annonce_lectures (annonce_id, user_id, vue_le) VALUES (9001, {b}, 0);
INSERT INTO annonce_envois (annonce_id, user_id, pris_le) VALUES (9001, {b}, 0);
INSERT INTO oauth_clients (client_id, name, redirect_uris, created_at) VALUES ('client', 'Claude', '[]', 0);
INSERT INTO oauth_codes (code_hash, client_id, user_id, redirect_uri, code_challenge, expires_at) VALUES ('zqcode', 'client', {b}, 'x', 'x', 9);
INSERT INTO oauth_grants (id, user_id, client_id, refresh_hash, created_at, expires_at) VALUES (9001, {b}, 'client', 'zqrefresh', 0, 9);
INSERT INTO oauth_refresh_used (token_hash, grant_id, used_at) VALUES ('zqrefreshused', 9001, 0);
INSERT INTO access_tokens (user_id, grant_id, name, token_hash, created_at, expires_at) VALUES ({b}, 9001, 'zqjeton', 'zqjetonhash', 0, 9);
INSERT INTO app_autorisations (id, user_id, nom, cree_le, connecte_le, session_epoch, par_microsoft) VALUES (9001, {b}, 'zqiphone', 0, 0, 0, 0);
INSERT INTO app_jetons (hash, autorisation_id, sorte) VALUES ('zqappjeton', 9001, 'acces');
INSERT INTO push_subscriptions (user_id, endpoint, p256dh, auth, created_at) VALUES ({b}, 'zqendpoint', 'x', 'x', 0);
INSERT INTO push_sent (user_id, key, sent_at) VALUES ({b}, 'zqrappel', 0);
INSERT INTO space_tools (user_id, space_id, tool, shown) VALUES ({b}, {pb}, 'zqoutil', 1);
INSERT INTO tool_grants (user_id, tool, granted_at) VALUES ({b}, 'zqouvert', 0);
INSERT INTO space_invitations (space_id, user_id, invited_by, created_at) VALUES ({pb}, {a}, {b}, 0);
INSERT INTO tags (id, user_id, name) VALUES (9001, {b}, 'zqtag');
INSERT INTO note_tags (note_id, tag_id) VALUES ({nb}, 9001);
INSERT INTO file_tags (file_id, tag_id) VALUES ({fb}, 9001);
INSERT INTO tags (id, user_id, name) VALUES (9002, {b}, 'legstag');
INSERT INTO note_tags (note_id, tag_id) VALUES ({np}, 9002);
INSERT INTO tags (id, user_id, name) VALUES (9003, {a}, 'tagdalice');
INSERT INTO note_tags (note_id, tag_id) VALUES ({nb}, 9003);
INSERT INTO file_tags (file_id, tag_id) VALUES ({fb}, 9003);
INSERT INTO note_templates (user_id, name, body_md, created_at) VALUES ({b}, 'zqmodele', 'zqmodeletexte', 0);
INSERT INTO note_envois (user_id, cle, note_id) VALUES ({b}, 'zqnoteenvoi', {nb});
INSERT INTO note_versions (note_id, created_at, user_id, via, taille, title, body_md) VALUES ({nb}, 0, {b}, 'zqvia', 0, 'zqversiontitre', 'zqversiontexte');
INSERT INTO note_versions (note_id, created_at, user_id, via, taille, title, body_md) VALUES ({np}, 0, {b}, 'zqviapartage', 0, 'legsversiontitre', 'legsversiontexte');
INSERT INTO folders (id, user_id, space_id, name, created_at) VALUES (9008, {b}, {pb}, 'zqdossier', 0);
UPDATE notes SET folder_id = 9008 WHERE id = {nb};
INSERT INTO folders (user_id, space_id, name, created_at) VALUES ({b}, {ea}, 'legsdossier', 0);
INSERT INTO tasks (id, user_id, space_id, title, note, created_at) VALUES (9001, {b}, {pb}, 'zqtache', 'zqtachenote', 0);
INSERT INTO tasks (user_id, space_id, title, created_at) VALUES ({b}, {ea}, 'legstache', 0);
INSERT INTO task_items (task_id, title, position) VALUES (9001, 'zqetape', 0);
INSERT INTO coches (task_id, user_id, etat, done_at) VALUES (9001, {b}, 'done', 0);
INSERT INTO coches_etapes (item_id, user_id, done) SELECT id, {b}, 1 FROM task_items WHERE task_id = 9001;
INSERT INTO task_envois (user_id, cle, task_id) VALUES ({b}, 'zqtacheenvoi', 9001);
INSERT INTO uploads (id, user_id, space_id, name, size, created_at, updated_at) VALUES ('zqenvoi', {b}, {pb}, 'zqenvoinom', 1, 0, 0);
INSERT INTO uploads_finis (id, user_id, fini_le) VALUES ('zqenvoifini', {b}, 0);
INSERT INTO jobs (user_id, space_id, kind, source_name, source_size, created_at, updated_at) VALUES ({b}, {ea}, 'compress', 'zqconversion', 1, 0, 0);
INSERT INTO share_links (user_id, file_id, token_hash, expires_at, created_at) VALUES ({b}, {fb}, 'zqpartage', 9, 0);
INSERT INTO events (id, user_id, space_id, title, location, starts_at, ends_at, created_at, updated_at) VALUES (9001, {b}, {pb}, 'zqevenement', 'zqlieu', 0, 9, 0, 0);
INSERT INTO events (user_id, space_id, title, starts_at, ends_at, partage, created_at, updated_at) VALUES ({b}, {ea}, 'zqevenementchezalice', 0, 9, 1, 0, 0);
INSERT INTO events (user_id, space_id, title, starts_at, ends_at, partage, created_at, updated_at) VALUES ({a}, {ea}, 'evenementdalice', 0, 9, 1, 0, 0);
INSERT INTO google_deletions (user_id, google_event_id) VALUES ({b}, 'zqgoogle');
INSERT INTO calendar_sources (id, user_id, space_id, name, ical_url, ical_empreinte, created_at) VALUES (9001, {b}, {pb}, 'zqagenda', 'zqical', 'zqempreinte', 0);
INSERT INTO calendar_sources (id, user_id, space_id, name, ical_url, ical_empreinte, partagee, created_at) VALUES (9002, {b}, {ea}, 'legsagenda', 'legsical', 'legsempreinte', 1, 0);
INSERT INTO calendar_events (source_id, uid, title, starts_at, ends_at) VALUES (9001, 'u', 'zqcours', 0, 9);
INSERT INTO calendar_changes (id, source_id, uid, etat, avant_title, avant_location, avant_starts_at, avant_ends_at, avant_all_day, lu_avant, lu_a) VALUES (9001, 9002, 'u', 'change', 'legscours', '', 0, 9, 0, 0, 0);
INSERT INTO calendar_changes_vus (change_id, user_id) VALUES (9001, {b});
INSERT INTO moment_liens (user_id, note_id, titre, debut) VALUES ({b}, {nb}, 'zqmoment', 0);
INSERT INTO moment_sujets (user_id, space_id, nom, sujet) VALUES ({b}, {ea}, 'zqsujetnom', 'zqsujet');
INSERT INTO journal_jours (user_id, jour, missions, appris, difficultes, created_at, updated_at) VALUES ({b}, '2026-12-01', 'zqmissions', 'zqappris', 'zqdifficultes', 0, 0);
INSERT INTO cand_candidatures (id, user_id, organisme, poste, lien, relance_le, contact_nom, contact_email, note, created_at, updated_at) VALUES (9001, {b}, 'zqorganisme', 'zqposte', 'zqlien', 'zqrelance', 'zqcontact', 'zqcontactmail', 'zqcandnote', 0, 0);
INSERT INTO cand_fichiers (candidature_id, file_id) VALUES (9001, {fb});
INSERT INTO minuteur_seances (user_id, titre, duree_s, pause_s, created_at) VALUES ({b}, 'zqseance', 1500, 300, 0);
INSERT INTO rev_paquets (id, space_id, created_by, nom, created_at) VALUES (9001, {pb}, {b}, 'zqpaquet', 0);
INSERT INTO rev_paquets (id, space_id, created_by, nom, created_at) VALUES (9002, {ea}, {b}, 'legspaquet', 0);
INSERT INTO rev_cartes (id, paquet_id, question, reponse, created_by, created_at, updated_at) VALUES (9001, 9001, 'zqquestion', 'zqreponse', {b}, 0, 0);
INSERT INTO rev_cartes (id, paquet_id, question, reponse, created_by, created_at, updated_at) VALUES (9002, 9002, 'legsquestion', 'legsreponse', {b}, 0, 0);
INSERT INTO rev_progres (user_id, carte_id, echeance, premiere_vue_le, derniere_reponse_a) VALUES ({b}, 9001, 'zqecheance', '2026-12-01', 0);
INSERT INTO rev_progres (user_id, carte_id, echeance, premiere_vue_le, derniere_reponse_a) VALUES ({b}, 9002, '2026-12-01', '2026-12-01', 0);
INSERT INTO conversations (id, genre, paire, cree_par, created_at, dernier_at) VALUES (9001, 'directe', '{a}:{b}', {b}, 0, 0);
INSERT INTO conversation_membres (conversation_id, user_id, created_at) VALUES (9001, {a}, 0);
INSERT INTO conversation_membres (conversation_id, user_id, invite_par, created_at) VALUES (9001, {b}, {a}, 0);
INSERT INTO messages (id, conversation_id, auteur_id, corps, created_at) VALUES (9001, 9001, {b}, 'legsmessage', 0);
INSERT INTO messages (id, conversation_id, auteur_id, corps, created_at) VALUES (9002, 9001, {a}, 'Bonjour', 0);
INSERT INTO message_acces (message_id, note_id, created_at) VALUES (9001, {np}, 0);
INSERT INTO message_reactions (message_id, user_id, emoji) VALUES (9002, {b}, 'zqreaction');
INSERT INTO message_reactions (message_id, user_id, emoji) VALUES (9001, {a}, 'reactiondalice');
INSERT INTO message_demandes (de_id, nom, pour_id, created_at) VALUES ({b}, 'zqdemande', {a}, 0);
INSERT INTO message_demandes (de_id, nom, pour_id, created_at) VALUES ({a}, 'legsdemande', {b}, 0);
INSERT INTO signalements (id, created_at, auteur_id, cible_type, cible_id, vise_id, motif, libelle) VALUES (9001, 0, {a}, 'profil', {b}, {b}, 'autre', 'legslibelle');
INSERT INTO signalements (id, created_at, auteur_id, cible_type, cible_id, motif, texte) VALUES (9002, 0, {b}, 'note', 1, 'autre', 'legstexte');
INSERT INTO signalement_concernes (signalement_id, user_id) VALUES (9001, {b});
INSERT INTO signalement_decisions (signalement_id, action, raison, par_id, at) VALUES (9001, 'classer', 'legsraison', {b}, 0);
INSERT INTO blocages (user_id, bloque_id, created_at) VALUES ({b}, {autre}, 0);
INSERT INTO onelife_settings (user_id, updated_at, consultant_name) VALUES ({b}, 0, 'zqconsultant');
INSERT INTO onelife_clients (user_id, name, created_at, updated_at) VALUES ({b}, 'zqvieuxclient', 0, 0);
INSERT INTO folders (id, user_id, space_id, name, created_at) VALUES (9100, {b}, {pb}, 'zqclientdossier', 0);
UPDATE files SET folder_id = 9100 WHERE id = {fb};
INSERT INTO onelife_client_infos (folder_id, body_md, updated_at, updated_by) VALUES (9100, 'zqinfos', 0, {b});
INSERT INTO onelife_client_fields (folder_id, key, value, updated_at, updated_by) VALUES (9100, 'k', 'zqchamp', 0, {b});
INSERT INTO onelife_client_days (event_id, folder_id, label, created_at) VALUES (9001, 9100, 'zqjourclient', 0);
INSERT INTO onelife_audits (id, user_id, client_id, notes_id, title, audit_date, created_at) VALUES (9001, {b}, 9100, {nb}, 'zqaudit', '2026-12-01', 0);
INSERT INTO onelife_audit_versions (id, audit_id, number, note_id, model, input_tokens, output_tokens, cost_micro, created_at) VALUES (9001, 9001, 1, {nb}, 'x', 0, 0, 0, 0);
INSERT INTO onelife_audit_points (version_id, position, text) VALUES (9001, 0, 'zqpoint');
INSERT INTO onelife_audit_runs (user_id, audit_id, model, started_at) VALUES ({b}, 9001, 'zqrun', 0);
UPDATE notes SET deleted_by = {b} WHERE user_id = {a};
UPDATE users SET first_name = 'zqprenom', last_name = 'zqnom', username = 'zqpseudo', avatar = CAST('zqphoto' AS BLOB), suspension_motif = 'zqmotif' WHERE id = {b};
UPDATE users SET avatar = CAST('photodalice' AS BLOB), palette = 'prune' WHERE id = {a};
";

/// Ce qui n'est pas dans l'export, dit par LISEZMOI.txt : `table.colonne` (`*` :
/// toute la table).
const HORS_EXPORT: &[&str] = &[
    // Identifiants et accès, sans contenu.
    "abonnement_demandes.*",
    "abonnements.*",
    "access_tokens.*",
    "app_autorisations.*",
    "app_jetons.*",
    "email_tokens.*",
    "google_deletions.*",
    "jobs.*",
    "note_envois.*",
    // Avec la corbeille et Temporaire.
    "note_versions.*",
    "oauth_codes.*",
    "oauth_grants.*",
    "oauth_refresh_used.*",
    "push_sent.*",
    "push_subscriptions.*",
    "share_links.*",
    "space_tools.*",
    "task_envois.*",
    "tool_grants.*",
    "uploads.*",
    "uploads_finis.*",
    "invitations.*",
    // Avec les signalements.
    "users.suspension_motif",
    // Agendas reçus par lien.
    "calendar_events.*",
    "calendar_sources.*",
    // 1Life, ouvert au seul administrateur ; ses notes et dossiers sortent.
    "onelife_audit_points.*",
    "onelife_audit_runs.*",
    "onelife_audits.*",
    "onelife_client_days.*",
    "onelife_client_fields.*",
    "onelife_client_infos.*",
    "onelife_clients.*",
    "onelife_settings.*",
];

/// Ce qui reste après la suppression, avec la phrase qui le dit dans la page
/// Confidentialité.
const RESTE: &[(&str, &str)] = &[
    (
        "folders.name",
        "ce contenu reste dans l'espace de son propriétaire",
    ),
    (
        "note_versions.title",
        "ce contenu reste dans l'espace de son propriétaire",
    ),
    (
        "note_versions.body_md",
        "ce contenu reste dans l'espace de son propriétaire",
    ),
    (
        "tasks.title",
        "ce contenu reste dans l'espace de son propriétaire",
    ),
    (
        "tags.name",
        "ce contenu reste dans l'espace de son propriétaire",
    ),
    (
        "rev_paquets.nom",
        "ce contenu reste dans l'espace de son propriétaire",
    ),
    (
        "rev_cartes.question",
        "ce contenu reste dans l'espace de son propriétaire",
    ),
    (
        "rev_cartes.reponse",
        "ce contenu reste dans l'espace de son propriétaire",
    ),
    (
        "calendar_sources.name",
        "comme un agenda que tu as partagé avec un groupe",
    ),
    (
        "calendar_sources.ical_url",
        "L'adresse iCal reste au groupe si tu quittes l'espace ou si tu supprimes ton compte",
    ),
    (
        "calendar_sources.ical_empreinte",
        "L'adresse iCal reste au groupe si tu quittes l'espace ou si tu supprimes ton compte",
    ),
    (
        "calendar_changes.avant_title",
        "comme un agenda que tu as partagé avec un groupe",
    ),
    (
        "messages.corps",
        "ou supprimes ton compte, tes anciens messages restent",
    ),
    (
        "message_demandes.nom",
        "le @nom que l'autre personne a tapé reste chez elle",
    ),
    (
        "signalements.libelle",
        "ton nom y reste jusque-là si c'est toi qui étais signalé",
    ),
    ("signalements.texte", "ils ne sont plus reliés à toi"),
    (
        "signalement_decisions.raison",
        "12 mois après la dernière décision",
    ),
];

/// Chaque case de la base : (`table.colonne`, son texte). Les tables de FTS5
/// ont leur propre essai (`les_noms_des_fichiers_quittent_l_index`).
async fn cases(app: &TestApp) -> (BTreeMap<String, usize>, Vec<(String, String)>) {
    let db = &app.state.db;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM sqlite_master WHERE type = 'table'
           AND name NOT LIKE 'sqlite!_%' ESCAPE '!' AND name NOT LIKE '%!_fts%' ESCAPE '!'",
    )
    .fetch_all(db)
    .await
    .unwrap();
    let mut lignes = BTreeMap::new();
    let mut cases = Vec::new();
    for table in tables {
        let colonnes: Vec<String> = sqlx::query_scalar("SELECT name FROM pragma_table_info(?)")
            .bind(&table)
            .fetch_all(db)
            .await
            .unwrap();
        let textes: Vec<String> = colonnes
            .iter()
            .map(|c| format!("CAST(\"{c}\" AS TEXT)"))
            .collect();
        let sql = format!("SELECT {} FROM \"{table}\"", textes.join(", "));
        let rows = sqlx::query(&sql).fetch_all(db).await.unwrap();
        for row in &rows {
            for (i, colonne) in colonnes.iter().enumerate() {
                // Un BLOB qui n'est pas du texte (rien de ce qu'on cherche).
                if let Ok(Some(texte)) = row.try_get::<Option<String>, _>(i) {
                    cases.push((format!("{table}.{colonne}"), texte));
                }
            }
        }
        lignes.insert(table, rows.len());
    }
    (lignes, cases)
}

async fn note(client: &mut Client, slug: &str, titre: &str) -> i64 {
    let r = client.post(&format!("/e/{slug}/notes"), &[]).await;
    let id = r.location().rsplit('/').next().unwrap().parse().unwrap();
    client
        .post(
            &format!("/notes/{id}"),
            &[("title", titre), ("body_md", "zqnotetexte")],
        )
        .await;
    id
}

#[tokio::test]
async fn tout_s_exporte_ou_se_dit_et_rien_ne_reste_apres_la_suppression() {
    let app = TestApp::empty().await;
    app.add_user(ALICE).await;
    // Le compte suivant prend le numéro d'après.
    sqlx::query("INSERT INTO users (id, email, created_at) VALUES (?, 'autre@example.test', 0)")
        .bind(NUMERO - 1)
        .execute(&app.state.db)
        .await
        .unwrap();
    app.add_user(BOB).await;
    assert_eq!(app.user_id(BOB).await, NUMERO);
    let mut alice = app.logged_in(ALICE).await;
    let mut bob = crate::tableaux::ouvrir(&app, BOB).await;
    let (perso, ecole) = (
        app.space_id(BOB, "perso").await,
        app.space_id(ALICE, "ecole").await,
    );
    let slug = app.share_space(ALICE, "ecole", BOB).await;
    let note_bob = note(&mut bob, "perso", "zqnotetitre").await;
    let note_partagee = note(&mut bob, &slug, "legsnote").await;
    note(&mut alice, "perso", "La sienne").await;
    let tableau = crate::tableaux::creer(&mut bob, perso, "zqtableau").await;
    for (nom, contenu, espace) in [
        ("zqfichier.txt", b"zqcontenu".as_slice(), perso),
        ("legsfichier.txt", b"legs", ecole),
    ] {
        let envoi = bob.start_upload_in(nom, contenu.len(), espace).await;
        let fin = bob.put_chunk(&envoi.body, 0, contenu, true).await;
        assert_eq!(fin.status, StatusCode::CREATED, "{}", fin.body);
    }
    let fichier: i64 = sqlx::query_scalar("SELECT id FROM files WHERE name = 'zqfichier.txt'")
        .fetch_one(&app.state.db)
        .await
        .unwrap();
    let mut sql = LIGNES.to_string();
    for (cle, valeur) in [
        ("{b}", NUMERO),
        ("{autre}", NUMERO - 1),
        ("{a}", app.user_id(ALICE).await),
        ("{pb}", perso),
        ("{ea}", ecole),
        ("{nb}", note_bob),
        ("{np}", note_partagee),
        ("{fb}", fichier),
    ] {
        sql = sql.replace(cle, &valeur.to_string());
    }
    for ligne in sql.lines().filter(|l| !l.is_empty()) {
        if let Err(erreur) = sqlx::query(ligne).execute(&app.state.db).await {
            panic!("{ligne}\n{erreur}");
        }
    }

    let (lignes, avant) = cases(&app).await;
    let oubliees: Vec<_> = lignes
        .iter()
        .filter(|(table, n)| **n == 0 && !SANS_PERSONNE.contains(&table.as_str()))
        .collect();
    assert!(
        oubliees.is_empty(),
        "à remplir dans LIGNES (avec l'export et la suppression), ou à mettre dans SANS_PERSONNE : {oubliees:?}"
    );

    // L'export : chaque texte de Bob y est, ou sa colonne est dans HORS_EXPORT.
    let zip = bob.get("/settings/donnees/export.zip").await;
    assert_eq!(zip.status, StatusCode::OK);
    if let Some(entrees) = crate::export::read_zip(&zip.bytes) {
        let tout: String = entrees
            .iter()
            .map(|(nom, contenu)| format!("{nom}\n{}\n", String::from_utf8_lossy(contenu)))
            .collect();
        // Chiffrés en base : cherchés par leur nom.
        for texte in ["zqnotetitre", "zqnotetexte", "zqtableau", "zqcontenu"] {
            assert!(tout.contains(texte), "{texte} : {:?}", entrees.keys());
        }
        let manquants: BTreeSet<&str> = avant
            .iter()
            .filter(|(_, texte)| texte.starts_with("zq") && !tout.contains(texte.as_str()))
            .map(|(colonne, _)| colonne.as_str())
            .filter(|colonne| {
                let table = colonne.split('.').next().unwrap();
                !HORS_EXPORT.contains(&format!("{table}.*").as_str())
                    && !HORS_EXPORT.contains(colonne)
            })
            .collect();
        assert!(manquants.is_empty(), "absents de l'export : {manquants:?}");
        // Ce qui est chez Alice est à elle.
        assert!(!tout.contains("legsnote") && !tout.contains("legstache"));

        let lu = |nom: &str| String::from_utf8(entrees[nom].clone()).unwrap();
        // Une étiquette posée chez Alice sort, sans nommer la note d'Alice.
        assert_eq!(
            lu("etiquettes.csv"),
            "\u{feff}étiquette;espace;quoi;nom\r\nlegstag;;;\r\n\
             zqtag;Perso;fichier;zqfichier.txt\r\nzqtag;Perso;note;zqnotetitre\r\n"
        );
        let reactions = lu("messages-reactions.csv");
        assert_eq!(reactions.lines().count(), 2, "{reactions}");
        assert!(reactions.ends_with(";zqreaction\r\n"), "{reactions}");
        let profil = lu("profil.csv");
        for ligne in [
            "adresse e-mail;bob@example.test",
            "prénom;zqprenom",
            "nom;zqnom",
            "nom d'utilisateur;zqpseudo",
            "thème;atelier",
            "rappel des événements;15 min avant",
            "garde de la corbeille;30 jours",
        ] {
            assert!(profil.contains(&format!("\r\n{ligne}\r\n")), "{profil}");
        }
        assert_eq!(entrees["photo.jpg"], b"zqphoto");
        // Rien des autres, ni l'empreinte du mot de passe.
        let empreinte: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = ?")
            .bind(NUMERO)
            .fetch_one(&app.state.db)
            .await
            .unwrap();
        for absent in [
            "tagdalice",
            "evenementdalice",
            "reactiondalice",
            "photodalice",
            "prune",
            ALICE,
            "Bonjour",
            "zqmotif",
            empreinte.as_str(),
        ] {
            assert!(!tout.contains(absent), "{absent} dans l'archive");
        }
    }

    let fait = bob
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_eq!(fait.location(), "/login?compte=supprime", "{}", fait.body);

    let (_, apres) = cases(&app).await;
    let numero = NUMERO.to_string();
    // Voulu (`abonnement::arreter_avant_suppression`) : sans Stripe, son client
    // s'efface à la main. À écrire dans la page avant d'ouvrir le paiement.
    let restes: Vec<_> = apres
        .iter()
        .filter(|(colonne, _)| colonne != "stripe_orphelins.client_stripe")
        // Un texte chiffré ou une empreinte de mot de passe peut contenir « zq » par hasard.
        .filter(|(_, texte)| !texte.starts_with("c1:") && !texte.starts_with("$argon2"))
        // Un identifiant de session (celle d'Alice reste) est tiré au sort, lui aussi.
        .filter(|(colonne, _)| colonne != "sessions.id" && colonne != "user_sessions.session_id")
        .filter(|(_, texte)| {
            texte.contains(&numero)
                || texte.contains("zq")
                || texte.to_lowercase().contains("bob@example.test")
        })
        .collect();
    assert!(
        restes.is_empty(),
        "restent après la suppression : {restes:?}"
    );
    // Le disque : le seul fichier donné au groupe.
    let fichiers = app.stored_files();
    assert_eq!(fichiers.len(), 1, "{fichiers:?}");
    assert_eq!(std::fs::read(&fichiers[0]).unwrap(), b"legs");

    // Ce qui reste chez Alice est ce que la page annonce, ni plus ni moins.
    let colonnes = |cases: &[(String, String)]| -> BTreeSet<String> {
        cases
            .iter()
            .filter(|(c, texte)| texte.starts_with("legs") && c != "files.name")
            .map(|(c, _)| c.clone())
            .collect()
    };
    let annonces: BTreeSet<String> = RESTE.iter().map(|(c, _)| c.to_string()).collect();
    assert_eq!(colonnes(&apres), annonces);
    assert_eq!(app.note_text(note_partagee).await.0, "legsnote");
    assert!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM tableaux WHERE id = ?")
            .bind(tableau)
            .fetch_one(&app.state.db)
            .await
            .unwrap()
            == 0
    );
    let page = alice
        .get("/confidentialite")
        .await
        .body
        .replace("&#39;", "'");
    for (colonne, phrase) in RESTE {
        assert!(
            page.contains(phrase),
            "{colonne} : « {phrase} » n'est plus écrit"
        );
    }
}

/// Le propriétaire supprime son compte : son groupe disparaît, avec ce que les
/// autres y ont mis. Leur agenda et leurs événements, eux, rentrent dans leur
/// Perso, et leurs messages restent.
#[tokio::test]
async fn le_proprietaire_part_et_chacun_reprend_ses_agendas() {
    let app = TestApp::new().await;
    let mut bob = app.logged_in(BOB).await;
    let mut alice = crate::tableaux::ouvrir(&app, ALICE).await;
    let alice_id = app.user_id(ALICE).await;
    let (groupe, perso) = (
        app.space_id(BOB, "ecole").await,
        app.space_id(ALICE, "perso").await,
    );
    let slug = app.share_space(BOB, "ecole", ALICE).await;
    note(&mut alice, &slug, "legsnote").await;
    crate::tableaux::creer(&mut alice, groupe, "legstableau").await;
    let envoi = alice.start_upload_in("legsfichier.txt", 4, groupe).await;
    alice.put_chunk(&envoi.body, 0, b"legs", true).await;
    for sql in [
        "INSERT INTO tasks (user_id, space_id, title, created_at) VALUES (?1, ?2, 'legstache', 0)",
        "INSERT INTO rev_paquets (space_id, created_by, nom, created_at) VALUES (?2, ?1, 'legspaquet', 0)",
        "INSERT INTO calendar_sources (user_id, space_id, name, ical_url, partagee, created_at)
         VALUES (?1, ?2, 'Mon agenda', 'x', 1, 0)",
        "INSERT INTO events (user_id, space_id, title, starts_at, ends_at, created_at, updated_at)
         VALUES (?1, ?2, 'Mon rendez-vous', 0, 9, 0, 0)",
        "INSERT INTO conversations (id, genre, cree_par, created_at, dernier_at)
         SELECT 9001, 'directe', ?1, 0, 0 WHERE ?2",
        "INSERT INTO conversation_membres (conversation_id, user_id, created_at)
         SELECT 9001, id, 0 FROM users WHERE ?1 AND ?2",
        "INSERT INTO messages (conversation_id, auteur_id, corps, created_at)
         SELECT 9001, ?1, 'Mon message', 0 WHERE ?2",
    ] {
        sqlx::query(sql)
            .bind(alice_id)
            .bind(groupe)
            .execute(&app.state.db)
            .await
            .unwrap_or_else(|erreur| panic!("{sql}\n{erreur}"));
    }

    let fait = bob
        .post("/settings/donnees/supprimer", &[("password", PASSWORD)])
        .await;
    assert_eq!(fait.location(), "/login?compte=supprime", "{}", fait.body);

    for table in ["notes", "tableaux", "files", "tasks", "rev_paquets"] {
        let n: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table}"))
            .fetch_one(&app.state.db)
            .await
            .unwrap();
        assert_eq!(n, 0, "{table}");
    }
    assert!(app.stored_files().is_empty());
    let rendus: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT name, user_id, space_id FROM calendar_sources WHERE partagee = 0
         UNION ALL SELECT title, user_id, space_id FROM events
         UNION ALL SELECT corps, auteur_id, 0 FROM messages",
    )
    .fetch_all(&app.state.db)
    .await
    .unwrap();
    assert_eq!(
        rendus,
        [
            ("Mon agenda".to_string(), alice_id, perso),
            ("Mon rendez-vous".to_string(), alice_id, perso),
            ("Mon message".to_string(), alice_id, 0),
        ]
    );
}
