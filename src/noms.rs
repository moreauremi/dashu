//! Noms d'utilisateur (migration 0057 ; spec A du 19 décembre 2026) : un nom
//! unique par compte, pour inviter quelqu'un dans un espace sans connaître
//! son adresse.
//!
//! Le format est vérifié ici et par la base (`CHECK` de 0057) ; les noms
//! réservés seulement ici (une liste en code se change sans migration).
//! La recherche reste dans l'organisation du compte qui cherche : l'école
//! pour un compte d'école, les comptes sans organisation pour les autres.
//! Le partage entre écoles (annuaire ouvert) n'existe pas encore.
//!
//! Les requêtes sont sans macro (pas de `.sqlx` à régénérer) : leur nombre
//! est gardé par `tests/requetes_comptes.txt`.

use crate::commands::fold;
use sqlx::{SqliteConnection, SqliteExecutor, SqlitePool};

use crate::web::AppResult;

pub const MIN: usize = 3;
pub const MAX: usize = 24;
/// Délai avant de pouvoir changer à nouveau de nom.
const DELAI_JOURS: i64 = 30;
/// Recherches de comptes par heure et par compte (au-delà, refus).
pub const RECHERCHES_PAR_HEURE: i64 = 60;
/// Résultats au plus, dans une école.
const RESULTATS: i64 = 8;

/// Refus de format, de réservation ou de nom déjà pris : un seul texte pour
/// ne pas dire lequel (on ne sonde pas les noms pris).
pub const REFUS: &str = "Ce nom est déjà pris ou n'est pas permis.";
/// Rien n'a été saisi à l'inscription d'un compte d'école, où le nom se choisit : ce n'est pas un nom refusé.
pub const VIDE: &str = "Choisis ton nom d'utilisateur : il est obligatoire.";
pub const AIDE: &str = "3 à 24 signes : lettres minuscules, chiffres, point, tiret, tiret bas.";
/// Réponse unique à une invitation par nom, faite ou non.
pub const INVITATION_PAR_NOM: &str =
    "Si cette personne peut être invitée, une invitation lui est envoyée.";
pub const RECHERCHES_EPUISEES: &str = "Beaucoup de recherches : réessaie plus tard.";

/// Noms qu'un compte ne peut pas prendre, en plus de tout nom qui commence
/// par `survol` ou `dashu`.
const RESERVES: &[&str] = &[
    "admin",
    "administrateur",
    "anthropic",
    "api",
    "aide",
    "claude",
    "contact",
    "ecole",
    "invite",
    "me",
    "moderateur",
    "moi",
    "null",
    "root",
    "support",
    "system",
    "undefined",
];

fn signe(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-')
}

/// Nom mis en forme (espaces ôtés, `@` initial retiré, minuscules ASCII) et
/// de format valide, sinon `None`. Sert à la saisie et à la recherche.
pub fn normaliser(brut: &str) -> Option<String> {
    let nom = brut.trim().trim_start_matches('@').to_ascii_lowercase();
    let n = nom.chars().count();
    let bord = |c: char| matches!(c, '.' | '_' | '-');
    let valide = (MIN..=MAX).contains(&n)
        && nom.chars().all(signe)
        && !nom.starts_with(bord)
        && !nom.ends_with(bord)
        && !nom.as_bytes().windows(2).any(|w| {
            let separateur = |b: &u8| matches!(b, b'.' | b'_' | b'-');
            w.iter().all(separateur)
        });
    valide.then_some(nom)
}

/// Un nom qu'un compte a le droit de prendre : bon format, ni réservé, ni
/// fait d'un mot interdit.
pub fn permis(brut: &str) -> Option<String> {
    let nom = normaliser(brut)?;
    let reserve =
        RESERVES.contains(&nom.as_str()) || nom.starts_with("survol") || nom.starts_with("dashu");
    (!reserve && !crate::mots::interdit(&nom)).then_some(nom)
}

/// Personne n'a ce nom.
pub async fn libre(db: impl SqliteExecutor<'_>, nom: &str) -> sqlx::Result<bool> {
    let pris: Option<(i64,)> = sqlx::query_as("SELECT id FROM users WHERE username = ?")
        .bind(nom)
        .fetch_optional(db)
        .await?;
    Ok(pris.is_none())
}

/// Un nom permis tiré de `brut` : minuscules ASCII, tout autre signe devient
/// un séparateur (jamais deux de suite, ni au bord).
fn nettoyer(brut: &str) -> String {
    let mut base = String::new();
    for c in brut.chars().map(|c| c.to_ascii_lowercase()) {
        let c = if signe(c) { c } else { '-' };
        let doublon = matches!(c, '.' | '_' | '-') && base.ends_with(['.', '_', '-']);
        if !doublon {
            base.push(c);
        }
    }
    let base = base.trim_matches(['.', '_', '-']);
    base.chars().take(MAX - 2).collect()
}

/// Le premier nom libre : `base`, puis `base2`, `base3`…, sinon (`repli`)
/// « membre » et ses numéros (base vide ou préfixe réservé comme `survol`) ;
/// vide si 99 essais de chaque sont pris.
async fn premier_libre(db: &SqlitePool, base: &str, repli: bool) -> sqlx::Result<String> {
    let bases: &[&str] = if repli { &[base, "membre"] } else { &[base] };
    for &base in bases {
        for n in 1..100 {
            let essai = if n == 1 {
                base.to_string()
            } else {
                format!("{base}{n}")
            };
            if let Some(nom) = permis(&essai)
                && libre(db, &nom).await?
            {
                return Ok(nom);
            }
        }
    }
    Ok(String::new())
}

/// Le nom proposé à la création d'un compte personnel : la partie locale de
/// l'adresse, nettoyée, avec un numéro si le nom est déjà pris.
pub async fn proposer(db: &SqlitePool, email: &str) -> sqlx::Result<String> {
    let local = email.split('@').next().unwrap_or_default();
    premier_libre(db, &nettoyer(local), true).await
}

/// Le nom proposé à un compte d'école : `prenom.nom` sans accents, avec un
/// numéro si le nom est déjà pris. Jamais tiré de l'adresse : l'annuaire de
/// l'école montre le `@nom` à tous, et le domaine de l'école est connu (un
/// numéro d'élève en tête d'adresse deviendrait public). Sans prénom ni nom,
/// ou si `prenom.nom` est réservé : rien (vide), la personne choisit. Jamais
/// « membre » : 40 élèves nommés `membre`, `membre2`… ne se reconnaîtraient plus.
pub async fn proposer_ecole(db: &SqlitePool, prenom: &str, nom: &str) -> sqlx::Result<String> {
    let base = format!("{}.{}", fold(prenom.trim()), fold(nom.trim()));
    premier_libre(db, &nettoyer(&base), false).await
}

/// Le nom d'un compte qu'on crée : celui de la saisie (refusé s'il n'est pas
/// permis ou s'il est pris), ou, saisie vide, la proposition tirée de
/// l'adresse (compte personnel).
pub async fn a_la_creation(
    db: &SqlitePool,
    saisie: &str,
    email: &str,
) -> sqlx::Result<Result<String, &'static str>> {
    a_la_creation_avec(db, saisie, proposer(db, email)).await
}

/// Comme [`a_la_creation`] pour un compte d'école : la proposition vient du
/// prénom et du nom (voir [`proposer_ecole`]), jamais de l'adresse. Saisie
/// vide et rien à proposer : [`VIDE`], pas un refus de nom.
pub async fn a_la_creation_ecole(
    db: &SqlitePool,
    saisie: &str,
    prenom: &str,
    nom: &str,
) -> sqlx::Result<Result<String, &'static str>> {
    let nom = a_la_creation_avec(db, saisie, proposer_ecole(db, prenom, nom)).await?;
    Ok(if saisie.trim().is_empty() && nom.is_err() {
        Err(VIDE)
    } else {
        nom
    })
}

async fn a_la_creation_avec(
    db: &SqlitePool,
    saisie: &str,
    proposition: impl Future<Output = sqlx::Result<String>>,
) -> sqlx::Result<Result<String, &'static str>> {
    if saisie.trim().is_empty() {
        // Vide : aucun nom ne s'est trouvé, la personne en tape un.
        return Ok(Some(proposition.await?)
            .filter(|nom| !nom.is_empty())
            .ok_or(REFUS));
    }
    match permis(saisie) {
        Some(nom) if libre(db, &nom).await? => Ok(Ok(nom)),
        _ => Ok(Err(REFUS)),
    }
}

/// Pose le nom d'un compte qui n'en a pas encore (à sa création). Pris
/// entre-temps par un autre compte : `false` si la personne l'a tapé
/// (`saisie`) ; un nom proposé prend le numéro suivant (deux homonymes d'une
/// classe s'inscrivent au même instant).
pub async fn poser_a_la_creation(
    db: &mut SqliteConnection,
    user: i64,
    nom: &str,
    saisie: &str,
) -> sqlx::Result<bool> {
    let base = nom.trim_end_matches(|c: char| c.is_ascii_digit());
    let suivants = (2..100).map(|n| format!("{base}{n}"));
    let essais = if saisie.trim().is_empty() { 99 } else { 1 };
    for essai in std::iter::once(nom.to_string())
        .chain(suivants)
        .take(essais)
    {
        let fait = sqlx::query("UPDATE users SET username = ? WHERE id = ? AND username IS NULL")
            .bind(&essai)
            .bind(user)
            .execute(&mut *db)
            .await;
        match fait {
            Ok(_) => return Ok(true),
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {}
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

/// Le compte change de nom (Réglages › Profil). Le premier choix est libre ;
/// un nouveau changement attend ensuite [`DELAI_JOURS`] jours. Rend le nom
/// enregistré, ou le refus à montrer.
pub async fn choisir(db: &SqlitePool, user: i64, brut: &str) -> AppResult<Result<String, String>> {
    // Rien de tapé : ce n'est pas un nom refusé, et ça ne compte pas comme une recherche.
    if brut.trim().trim_start_matches('@').is_empty() {
        return Ok(Err(VIDE.into()));
    }
    // Chaque essai compte comme une recherche : sans cela, ce formulaire dit
    // sans limite si un nom est pris.
    if !recherche_permise(db, user).await? {
        return Ok(Err(RECHERCHES_EPUISEES.into()));
    }
    let Some(nom) = permis(brut) else {
        return Ok(Err(REFUS.into()));
    };
    let actuel: Option<(Option<String>,)> =
        sqlx::query_as("SELECT username FROM users WHERE id = ?")
            .bind(user)
            .fetch_optional(db)
            .await?;
    if actuel.is_some_and(|(n,)| n.as_deref() == Some(&nom)) {
        return Ok(Ok(nom));
    }
    let now = crate::time::now();
    // Le délai se vérifie dans l'UPDATE : deux onglets ne passent pas ensemble.
    let fait = sqlx::query(
        "UPDATE users SET
           username_change_le = CASE WHEN username IS NULL THEN NULL ELSE ?2 END,
           username = ?1
         WHERE id = ?3 AND (username IS NULL OR username_change_le IS NULL OR username_change_le <= ?4)",
    )
    .bind(&nom)
    .bind(now)
    .bind(user)
    .bind(now - DELAI_JOURS * 86_400)
    .execute(db)
    .await;
    match fait {
        Ok(done) if done.rows_affected() == 1 => Ok(Ok(nom)),
        Ok(_) => Ok(Err(format!(
            "Tu as changé de nom il y a moins de {DELAI_JOURS} jours : réessaie plus tard."
        ))),
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => Ok(Err(REFUS.into())),
        Err(error) => Err(error.into()),
    }
}

/// « Me trouver par mon nom d'utilisateur » (Réglages › Profil).
pub async fn regler_trouvable(db: &SqlitePool, user: i64, oui: bool) -> sqlx::Result<()> {
    sqlx::query("UPDATE users SET trouvable = ? WHERE id = ?")
        .bind(oui)
        .bind(user)
        .execute(db)
        .await?;
    Ok(())
}

/// Le nom d'un compte, son réglage « trouvable », et quand il pourra changer de
/// nom (`None` : tout de suite, voir [`choisir`]).
pub async fn reglages(
    db: &SqlitePool,
    user: i64,
) -> sqlx::Result<(Option<String>, bool, Option<i64>)> {
    let ligne: Option<(Option<String>, bool, Option<i64>)> =
        sqlx::query_as("SELECT username, trouvable, username_change_le FROM users WHERE id = ?")
            .bind(user)
            .fetch_optional(db)
            .await?;
    let (nom, trouvable, change_le) = ligne.unwrap_or((None, true, None));
    let modifiable_le = change_le
        .map(|le| le + DELAI_JOURS * 86_400)
        .filter(|le| *le > crate::time::now());
    Ok((nom, trouvable, modifiable_le))
}

/// Note une recherche de comptes. Faux si ce compte en a déjà fait
/// [`RECHERCHES_PAR_HEURE`] dans l'heure : rien n'est noté alors.
pub async fn recherche_permise(db: &SqlitePool, user: i64) -> sqlx::Result<bool> {
    let now = crate::time::now();
    let mut tx = db.begin().await?;
    // Écriture d'abord : la transaction prend le verrou tout de suite, deux
    // onglets ne comptent pas la même place.
    sqlx::query("DELETE FROM recherches_tentees WHERE user_id = ? AND at <= ?")
        .bind(user)
        .bind(now - 3_600)
        .execute(&mut *tx)
        .await?;
    let (faites,): (i64,) =
        sqlx::query_as("SELECT count(*) FROM recherches_tentees WHERE user_id = ?")
            .bind(user)
            .fetch_one(&mut *tx)
            .await?;
    if faites >= RECHERCHES_PAR_HEURE {
        tx.commit().await?;
        return Ok(false);
    }
    sqlx::query("INSERT INTO recherches_tentees (user_id, at) VALUES (?, ?)")
        .bind(user)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}

/// Comptes qu'on peut inviter dans l'espace, trouvés par leur nom dans
/// l'organisation de `organisation` (celle de qui cherche) : par préfixe dans
/// une école, par nom exact pour les comptes sans organisation (un client ne
/// doit pas pouvoir lister les autres). Jamais soi-même, ni un compte déjà
/// membre ou invité, ni un compte sans nom ou qui a refusé d'être trouvé.
/// Aucune autre donnée que le nom, avec le nom civil (vide sinon) de qui
/// partage déjà un espace avec soi : la page Membres le montre déjà.
pub async fn chercher(
    db: &SqlitePool,
    user: i64,
    organisation: Option<i64>,
    space: i64,
    q: &str,
) -> sqlx::Result<Vec<(String, String)>> {
    let Some(q) = normaliser(q) else {
        return Ok(Vec::new());
    };
    // Dans une école : tous les noms qui commencent par `q` (de `q` à `q`
    // suivi du plus grand caractère). Ailleurs : `q` seul.
    let haut = if organisation.is_some() {
        format!("{q}{}", char::MAX)
    } else {
        q.clone()
    };
    sqlx::query_as(
        "SELECT u.username,
                CASE WHEN EXISTS (SELECT 1 FROM space_access a JOIN space_access b ON b.space_id = a.space_id
                                   WHERE a.user_id = ?2 AND b.user_id = u.id)
                     THEN trim(u.first_name || ' ' || u.last_name) ELSE '' END
           FROM users u
          WHERE u.organisation_id IS ?1 AND u.id != ?2
            AND u.trouvable = 1 AND u.username IS NOT NULL
            AND u.username >= ?3 AND u.username <= ?4
            AND u.suspended_at IS NULL
            AND u.id NOT IN (SELECT autre_id FROM blocages_mutuels WHERE user_id = ?2)
            AND u.id NOT IN (SELECT user_id FROM space_members WHERE space_id = ?5)
            AND u.id NOT IN (SELECT user_id FROM space_invitations WHERE space_id = ?5)
            AND (u.organisation_id IS NULL OR EXISTS
                 (SELECT 1 FROM organisations o WHERE o.id = u.organisation_id AND o.closed_at IS NULL))
          ORDER BY u.username LIMIT ?6",
    )
    .bind(organisation)
    .bind(user)
    .bind(&q)
    .bind(&haut)
    .bind(space)
    .bind(if organisation.is_some() { RESULTATS } else { 1 })
    .fetch_all(db)
    .await
}

/// Le compte qui porte ce nom exactement, dans la même organisation que
/// `organisation` et trouvable : pour inviter par `@nom`. L'adresse sert à
/// la suite de l'invitation (adresse encore autorisée) et ne sort jamais.
pub async fn par_nom(
    db: &SqlitePool,
    organisation: Option<i64>,
    nom: &str,
) -> sqlx::Result<Option<(i64, String)>> {
    let Some(nom) = normaliser(nom) else {
        return Ok(None);
    };
    sqlx::query_as(
        "SELECT u.id, u.email FROM users u
          WHERE u.username = ? AND u.organisation_id IS ? AND u.trouvable = 1",
    )
    .bind(nom)
    .bind(organisation)
    .fetch_optional(db)
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_format_a_ses_bornes() {
        for bon in [
            "abc",
            "a.b",
            "a-b_c",
            "x1y2z3",
            "@Alice",
            " bob ",
            &"a".repeat(24),
        ] {
            assert!(normaliser(bon).is_some(), "{bon}");
        }
        for mauvais in [
            "ab",
            &"a".repeat(25),
            ".ab",
            "ab.",
            "a..b",
            "a._b",
            "é-lise",
            "a b",
            "a%b",
            "a@b",
            "",
            "日本語です",
        ] {
            assert!(normaliser(mauvais).is_none(), "{mauvais}");
        }
        assert_eq!(normaliser("@ALICE").as_deref(), Some("alice"));
    }

    #[test]
    fn les_noms_reserves_sont_refuses() {
        for nom in ["admin", "Root", "survol", "survol-aide", "dashu2", "claude"] {
            assert!(permis(nom).is_none(), "{nom}");
        }
        assert!(permis("alice").is_some());
    }
}
