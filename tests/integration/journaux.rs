//! Journaux de Survol (`journalctl -u dashu`) : l'assistant de code les lit
//! pour déboguer, donc rien de personnel dedans (décision de Rémi du 20 déc.
//! 2026), ni numéro de compte, de note ou de fichier (pseudonymes : avis
//! d'Antoine du 20 déc.). Restent : route en modèle, méthode, statut, durée,
//! type d'erreur, messages fixes.

use crate::common::{ALICE, TestApp, captured_logs};

/// Noms refusés dans un `tracing::…!` : champ (`email = …`, `%email`),
/// argument (`user.email`) ou `{email}` d'un message. Tout nom en `_id` aussi.
const INTERDITS: &[&str] = &[
    "email",
    "mail",
    "courriel",
    "destinataire",
    "ip",
    "user_agent",
    "title",
    "titre",
    "content",
    "contenu",
    "body",
    "token",
    "jeton",
    "password",
    "name",
    "nom",
    "prenom",
    "via",
    "uri",
    "url",
    "query",
    // Identifiants : compte, note, fichier, dossier, espace, école, invitation…
    "id",
    "user",
    "compte",
    "note",
    "file",
    "folder",
    "space",
    "invitation",
    "member",
    "locataire",
    "tid",
    "job",
];

/// Le service de la mémoire (journal `memoire`, pas `dashu`) : hors du lot.
const HORS_PERIMETRE: &[&str] = &[
    "src/memoire/serveur/",
    "src/memoire/index.rs",
    "src/memoire/runs.rs",
    "src/memoire/vault.rs",
    "src/memoire/vecteurs/",
    "src/memoire/cli.rs",
];

/// Exceptions justifiées : (fichier ou dossier, nom, pourquoi).
const EXCEPTIONS: &[(&str, &str, &str)] = &[
    (
        "src/oauth/endpoints.rs",
        "uri",
        "adresse de retour refusée d'une application OAuth, pas d'une personne",
    ),
    (
        "src/demo/export.rs",
        "url",
        "page de la démo (comptes fictifs), commande `dashu demo`",
    ),
    (
        "src/settings/instance.rs",
        "url",
        "adresse du pilote du portfolio, réglée par l'administrateur",
    ),
];

#[test]
fn aucun_champ_personnel_dans_les_macros_de_journal() {
    let racine = concat!(env!("CARGO_MANIFEST_DIR"), "/");
    let mut fichiers = vec![format!("{racine}src")];
    let mut fautes = Vec::new();
    let mut vus = 0;
    while let Some(chemin) = fichiers.pop() {
        for entree in std::fs::read_dir(&chemin).unwrap() {
            let chemin = entree.unwrap().path();
            if chemin.is_dir() {
                fichiers.push(chemin.display().to_string());
                continue;
            }
            if chemin.extension().is_none_or(|e| e != "rs") {
                continue;
            }
            let relatif = chemin.display().to_string().replacen(racine, "", 1);
            if HORS_PERIMETRE.iter().any(|h| relatif.starts_with(h)) {
                continue;
            }
            let source = std::fs::read_to_string(&chemin).unwrap();
            for appel in appels(&source) {
                vus += 1;
                for nom in noms(&appel) {
                    let excuse = EXCEPTIONS
                        .iter()
                        .any(|(f, n, _)| relatif.starts_with(f) && *n == nom);
                    let interdit = INTERDITS.contains(&nom.as_str()) || nom.ends_with("_id");
                    if interdit && !excuse {
                        fautes.push(format!("{relatif} : « {nom} » dans {appel}"));
                    }
                }
            }
        }
    }
    assert!(
        vus > 100,
        "{vus} appels de journal trouvés : l'analyse est cassée"
    );
    assert!(
        fautes.is_empty(),
        "donnée personnelle probable dans un journal (retirer, ou ajouter une exception justifiée) :\n{}",
        fautes.join("\n")
    );
}

/// Les arguments de chaque `tracing::<niveau>!(…)` du fichier.
fn appels(source: &str) -> Vec<String> {
    let mut appels = Vec::new();
    for niveau in ["trace", "debug", "info", "warn", "error"] {
        let motif = format!("tracing::{niveau}!(");
        for (debut, _) in source.match_indices(&motif) {
            appels.push(jusqu_a_la_fermante(&source[debut + motif.len()..]));
        }
    }
    appels
}

/// Le texte jusqu'à la parenthèse qui ferme, sans compter celles des chaînes.
fn jusqu_a_la_fermante(reste: &str) -> String {
    let (mut profondeur, mut chaine, mut echappe) = (1, false, false);
    for (i, c) in reste.char_indices() {
        match c {
            _ if echappe => echappe = false,
            '\\' if chaine => echappe = true,
            '"' => chaine = !chaine,
            '(' if !chaine => profondeur += 1,
            ')' if !chaine => {
                profondeur -= 1;
                if profondeur == 0 {
                    return reste[..i].to_string();
                }
            }
            _ => {}
        }
    }
    reste.to_string()
}

/// Les noms qu'un appel journalise : `{nom}` des chaînes ; hors chaînes, le
/// côté gauche de `champ = valeur`, ou chaque mot d'un argument sans `=`.
fn noms(appel: &str) -> Vec<String> {
    let mot = |c: char| c.is_alphanumeric() || c == '_';
    let mut noms = Vec::new();
    let mut code = String::new();
    for (i, morceau) in appel.replace("\\\"", "").split('"').enumerate() {
        if i % 2 == 1 {
            for apres in morceau.split('{').skip(1) {
                noms.push(apres.chars().take_while(|c| mot(*c)).collect());
            }
        } else {
            code.push_str(morceau);
            code.push(',');
        }
    }
    for argument in code.split(',') {
        let gauche = argument.split_once(" = ").map_or(argument, |(g, _)| g);
        noms.extend(gauche.split(|c| !mot(c)).map(str::to_string));
    }
    noms.retain(|n| !n.is_empty());
    noms
}

#[test]
fn l_analyse_trouve_les_champs_les_arguments_et_le_message() {
    let source =
        r#"tracing::warn!(email = %e, ?user.ip, tool = name, "à {title:?} ({x})", ctx.via);"#;
    let trouves = noms(&appels(source)[0]);
    for attendu in ["email", "user", "ip", "tool", "title", "x", "ctx", "via"] {
        assert!(
            trouves.iter().any(|n| n == attendu),
            "{attendu} : {trouves:?}"
        );
    }
    // La valeur d'un champ nommé n'est pas un nom journalisé.
    assert!(
        !trouves.iter().any(|n| n == "name" || n == "e"),
        "{trouves:?}"
    );
}

/// La couche HTTP ne garde que la route en modèle : ni le numéro tapé dans
/// l'adresse, ni la requête (`?t=` d'un lien porte un jeton).
#[tokio::test]
async fn la_couche_http_journalise_la_route_en_modele() {
    let logs = captured_logs();
    let app = TestApp::new().await;
    let mut alice = app.logged_in(ALICE).await;
    alice.get("/notes/4242424242?t=secret-de-journaux").await;

    let logs = String::from_utf8_lossy(&logs.0.lock().unwrap()).into_owned();
    assert!(logs.contains("/notes/{id}"), "route absente des journaux");
    assert!(
        !logs.contains("4242424242"),
        "numéro de l'adresse journalisé"
    );
    assert!(!logs.contains("secret-de-journaux"), "requête journalisée");
}
