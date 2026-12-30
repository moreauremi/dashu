//! Inscription par le lien d'une école (spec du pilote v3, § 8).
//!
//! 1. `GET /rejoindre/<jeton>` : la page de l'école, un formulaire qui ne
//!    demande que l'adresse e-mail.
//! 2. `POST /rejoindre/<jeton>` : la réponse est **la même dans tous les cas
//!    qui dépendent de l'adresse** (domaine refusé, compte existant, adresse
//!    déjà servie, relais en panne) : personne ne peut sonder qui a un compte.
//!    Seules deux réponses disent la charge (« complet », « beaucoup de
//!    demandes ») : elles ne dépendent pas de l'adresse. Le courriel part en
//!    tâche de fond, après la réponse, pour que le délai ne dise rien non plus.
//! 3. `GET /inscription/confirmer?t=` : vérifie le jeton **sans le consommer**
//!    (les messageries ouvrent les liens avant la personne) et demande le mot
//!    de passe, les 16 ans et la note d'information.
//! 4. `POST /inscription/confirmer` : consomme le jeton et crée le compte dans
//!    la même transaction, comme `organisations::creer` : organisation du
//!    jeton (jamais celle d'un formulaire), plafond de 2 Go, adresse autorisée.
//!    Le mot de passe est haché avant, hors transaction (Argon2 est lent).
//!
//! Le lien est public dès qu'il est diffusé : sa protection n'est pas son
//! secret mais le domaine de l'école, la boîte mail et les plafonds.

use askama::Template;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use tower_sessions::Session;

use crate::AppState;
use crate::auth::password;
use crate::auth::session::sign_in;
use crate::courrier::jetons::{self, Genre, Origine};
use crate::organisations::{self, LIEN_PAR_HEURE};
use crate::settings::profile::{clean, store_names};
use crate::time;
use crate::web::{self, AppError, AppResult, see_other};

/// La seule réponse du formulaire public pour une adresse.
const NEUTRE: &str = "Si cette adresse peut s'inscrire, un e-mail vient de partir (lien valable 24 heures). Rien reçu ? Regarde tes courriers indésirables, puis recommence dans 10 minutes avec l'adresse de ton école.";
const COMPLET: &str = "L'essai a atteint son nombre de comptes pour cette école. Si tu penses que c'est une erreur, préviens ton école.";
const BEAUCOUP: &str = "Beaucoup d'inscriptions en ce moment : réessaie un peu plus tard.";
const EXISTE: &str = "Ce compte existe déjà : connecte-toi.";

#[derive(Template)]
#[template(path = "rejoindre/formulaire.html")]
struct FormulairePage<'a> {
    csrf: &'a str,
    ecole: &'a str,
    jeton: &'a str,
    /// Le bouton « Se connecter avec Microsoft » (école avec un locataire).
    microsoft: bool,
    /// « @ecole.fr » : la fin des adresses acceptées.
    domaines: String,
}

#[derive(Template)]
#[template(path = "rejoindre/message.html")]
struct MessagePage<'a> {
    titre: &'a str,
    message: &'a str,
    /// Propose le bouton « Se connecter ».
    connexion: bool,
    /// Propose le bouton « Aller à l'Accueil » (personne déjà connectée).
    accueil: bool,
    /// Revenir au formulaire (même adresse de page) avec un autre e-mail.
    changer: bool,
}

#[derive(Template)]
#[template(path = "rejoindre/confirmer.html")]
struct ConfirmerPage<'a> {
    csrf: &'a str,
    ecole: &'a str,
    email: &'a str,
    jeton: &'a str,
    /// Nom d'utilisateur proposé, ou celui qui vient d'être saisi.
    username: &'a str,
    prenom: &'a str,
    nom: &'a str,
    /// Le groupe de la classe, où le compte entrera.
    groupe: Option<String>,
    error: Option<&'a str>,
    partage: bool,
}

/// Une page de ce parcours : ni mise en cache ni trace dans un moteur de
/// recherche (l'adresse porte un secret).
pub(crate) fn prive(status: StatusCode, page: Response) -> Response {
    let mut response = (status, page).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert("x-robots-tag", HeaderValue::from_static("noindex"));
    // Le jeton est dans l'adresse : aucun lien de la page ne la transmet.
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}

pub(crate) fn message(status: StatusCode, titre: &str, message: &str, connexion: bool) -> Response {
    prive(
        status,
        web::html(MessagePage {
            titre,
            message,
            connexion,
            accueil: false,
            changer: false,
        }),
    )
}

/// Un lien de courriel inconnu, expiré ou déjà servi : toujours le même 404, qui dit quoi
/// faire. Il ne dépend que de la session ouverte dans ce navigateur, jamais du lien.
pub(crate) async fn lien_mort(state: &AppState, session: &Session) -> AppResult<Response> {
    let connecte = crate::auth::session::compte(state, session)
        .await?
        .is_some();
    Ok(prive(
        StatusCode::NOT_FOUND,
        web::html(MessagePage {
            titre: "Ce lien ne marche plus",
            message: if connecte {
                "Il a expiré, ou il a déjà servi. Ta session Survol est ouverte : tu peux continuer depuis l'Accueil."
            } else {
                "Il a expiré, ou il a déjà servi. Tu as un compte\u{a0}? Connecte-toi, ou choisis «\u{a0}Mot de passe oublié\u{a0}». Tu avais reçu une invitation\u{a0}? Redemande-la à la personne qui te l'a envoyée, ou à support@survol.dev. Tu viens d'une école\u{a0}? Reprends son lien."
            },
            connexion: !connecte,
            accueil: connecte,
            changer: false,
        }),
    ))
}

/// La réponse neutre : même statut, même corps, quoi qu'il se soit passé.
fn neutre() -> Response {
    prive(
        StatusCode::OK,
        web::html(MessagePage {
            titre: "Vérifie ta boîte mail",
            message: NEUTRE,
            connexion: false,
            accueil: false,
            changer: true,
        }),
    )
}

/// `GET /rejoindre/<jeton>` : 404 identique pour un lien inconnu, expiré,
/// révoqué ou d'une organisation fermée.
pub async fn formulaire(
    State(state): State<AppState>,
    session: Session,
    Path(jeton): Path<String>,
) -> AppResult<Response> {
    let lien = organisations::lien_trouver(&state.db, &jeton, time::now())
        .await?
        .ok_or(AppError::NotFound)?;
    let csrf = crate::auth::csrf_anonyme(&session).await?;
    let microsoft = crate::auth::microsoft::ecole_microsoft(&state, lien.organisation_id).await?;
    let mut page = web::html(FormulairePage {
        csrf: &csrf,
        ecole: &lien.ecole,
        jeton: &jeton,
        microsoft,
        domaines: organisations::domaines(&state.db, lien.organisation_id).await?,
    });
    if microsoft {
        page = crate::auth::microsoft::avec_depart(&state, page);
    }
    Ok(prive(StatusCode::OK, page))
}

#[derive(Deserialize)]
pub struct DemandeForm {
    email: String,
    /// Le champ piège : une personne ne le voit pas.
    #[serde(default)]
    site: String,
}

/// `POST /rejoindre/<jeton>`.
pub async fn demander(
    State(state): State<AppState>,
    Path(jeton): Path<String>,
    axum::Form(form): axum::Form<DemandeForm>,
) -> AppResult<Response> {
    let now = time::now();
    let lien = organisations::lien_trouver(&state.db, &jeton, now)
        .await?
        .ok_or(AppError::NotFound)?;

    // L'école a choisi « Microsoft seul » : ne dépend pas de l'adresse.
    if crate::auth::microsoft::microsoft_seul(&state.db, lien.organisation_id).await? {
        return Ok(message(
            StatusCode::OK,
            "Connexion Microsoft",
            crate::auth::microsoft::EMAIL_REFUSE,
            false,
        ));
    }

    // Ce qui dépend de la charge seulement, jamais de l'adresse.
    let (pris, max) = organisations::places(&state.db, lien.organisation_id).await?;
    if pris >= max {
        return Ok(message(StatusCode::OK, "Essai complet", COMPLET, false));
    }
    let par_jour = organisations::lien_demandes(&state.db, lien.id, now - 86_400).await?;
    let par_heure = organisations::lien_demandes(&state.db, lien.id, now - 3_600).await?;
    if par_jour >= lien.max_par_jour || par_heure >= LIEN_PAR_HEURE {
        return Ok(message(
            StatusCode::OK,
            "Beaucoup d'inscriptions",
            BEAUCOUP,
            false,
        ));
    }

    // Tout le reste répond pareil.
    if !form.site.trim().is_empty() {
        return Ok(neutre());
    }
    let Some(email) = organisations::adresse_canonique(&form.email) else {
        return Ok(neutre());
    };
    if !organisations::domaine_accepte(&state.db, lien.organisation_id, &email).await? {
        return Ok(neutre());
    }
    let existe = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM users WHERE email = ?) AS "ok!: bool""#,
        email
    )
    .fetch_one(&state.db)
    .await?;
    if existe {
        return Ok(neutre());
    }

    // Le courriel part après la réponse : son délai (relais lent, plafond
    // d'adresse atteint) ne dit rien de l'adresse.
    let origine = Origine {
        organisation_id: lien.organisation_id,
        lien_id: lien.id,
    };
    tokio::spawn(async move {
        let result = crate::courrier::envoyer_verification(
            &state.courrier,
            &state.db,
            &state.config.base_url,
            now,
            &email,
            Some(&lien.ecole),
            Some(origine),
        )
        .await;
        if let Err(error) = result {
            // Jamais l'adresse : seulement le code court.
            tracing::warn!(
                code = error.code(),
                "inscription par lien : courriel de vérification non envoyé"
            );
        }
    });
    Ok(neutre())
}

#[derive(Deserialize)]
pub struct JetonQuery {
    t: String,
}

/// Ce que dit un jeton valable : son adresse, l'organisation (ouverte) et son
/// nom. 404 sinon.
async fn jeton_valable(
    state: &AppState,
    clair: &str,
    now: i64,
) -> AppResult<(String, i64, String)> {
    let verifie = jetons::verifier(&state.db, Genre::InscriptionOrg, clair, now)
        .await?
        .ok_or(AppError::NotFound)?;
    let organisation_id = verifie.organisation_id.ok_or(AppError::NotFound)?;
    let ecole = sqlx::query_scalar!(
        "SELECT nom FROM organisations WHERE id = ? AND closed_at IS NULL",
        organisation_id
    )
    .fetch_optional(&state.db)
    .await?
    .ok_or(AppError::NotFound)?;
    Ok((verifie.email, organisation_id, ecole))
}

/// `GET /inscription/confirmer?t=` : ne consomme rien.
pub async fn confirmer_page(
    State(state): State<AppState>,
    session: Session,
    Query(query): Query<JetonQuery>,
) -> AppResult<Response> {
    let (email, organisation_id, ecole) = match jeton_valable(&state, &query.t, time::now()).await {
        Err(AppError::NotFound) => return lien_mort(&state, &session).await,
        autre => autre?,
    };
    let csrf = crate::auth::csrf_anonyme(&session).await?;
    // Le nom se choisit : champ vide, jamais tiré de l'adresse (un numéro d'élève deviendrait public).
    Ok(prive(
        StatusCode::OK,
        web::html(ConfirmerPage {
            csrf: &csrf,
            ecole: &ecole,
            email: &email,
            jeton: &query.t,
            username: "",
            prenom: "",
            nom: "",
            groupe: organisations::groupe_nom(&state.db, organisation_id).await?,
            error: None,
            partage: false,
        }),
    ))
}

#[derive(Deserialize)]
pub struct ConfirmerForm {
    t: String,
    password: String,
    /// Prénom et nom, tels qu'ils s'afficheront ; vides, il faut un nom d'utilisateur.
    #[serde(default)]
    first_name: String,
    #[serde(default)]
    last_name: String,
    /// Nom d'utilisateur : vide, il vient du prénom et du nom, jamais de l'adresse.
    #[serde(default)]
    username: String,
    /// Cases à cocher : présentes (« on ») seulement si cochées.
    adulte: Option<String>,
    cgu: Option<String>,
    /// « Ordinateur partagé » (`auth::partage`).
    partage: Option<String>,
}

/// `POST /inscription/confirmer`.
pub async fn confirmer(
    State(state): State<AppState>,
    session: Session,
    axum::Form(form): axum::Form<ConfirmerForm>,
) -> AppResult<Response> {
    let now = time::now();
    let (email, organisation_id, ecole) = jeton_valable(&state, &form.t, now).await?;
    if crate::auth::microsoft::microsoft_seul(&state.db, organisation_id).await? {
        return Ok(message(
            StatusCode::OK,
            "Connexion Microsoft",
            crate::auth::microsoft::EMAIL_REFUSE,
            false,
        ));
    }
    // Une liste d'adresses fixée par l'environnement : le compte ne pourrait
    // pas se connecter. `lien creer` le refuse déjà ; ceci couvre la variable
    // ajoutée après coup.
    if state.config.from_env.allowed_emails {
        return Err(AppError::Unavailable(
            "Les inscriptions ne sont pas ouvertes sur ce serveur.".into(),
        ));
    }
    let noms = clean(&form.first_name).and_then(|p| Ok((p, clean(&form.last_name)?)));
    let (prenom, nom_civil) = noms.clone().unwrap_or_default();
    let nom =
        crate::noms::a_la_creation_ecole(&state.db, &form.username, &prenom, &nom_civil).await?;
    let erreur = if form.adulte.is_none() || form.cgu.is_none() {
        Some("Coche les deux cases pour continuer.")
    } else if form.password.chars().count() < password::MIN_LENGTH {
        Some("Le mot de passe doit faire au moins 12 caractères.")
    } else {
        noms.as_ref()
            .err()
            .map(String::as_str)
            .or(nom.as_ref().err().copied())
    };
    if let Some(error) = erreur {
        // Le jeton n'est pas touché : la personne corrige et renvoie.
        let csrf = crate::auth::csrf_anonyme(&session).await?;
        return Ok(prive(
            StatusCode::BAD_REQUEST,
            web::html(ConfirmerPage {
                csrf: &csrf,
                ecole: &ecole,
                email: &email,
                jeton: &form.t,
                username: &form.username,
                prenom: &form.first_name,
                nom: &form.last_name,
                groupe: organisations::groupe_nom(&state.db, organisation_id).await?,
                error: Some(error),
                partage: form.partage.is_some(),
            }),
        ));
    }
    let hash = password::hash(form.password).await?;
    let nom = nom.expect("un refus du nom a déjà renvoyé la page");

    let mut tx = state.db.begin().await?;
    // Écriture d'abord : la transaction prend le verrou tout de suite, deux
    // confirmations simultanées ne comptent pas la même dernière place.
    let Some(verifie) = jetons::consommer(&mut *tx, Genre::InscriptionOrg, &form.t, now).await?
    else {
        return Err(AppError::NotFound);
    };
    // L'organisation vient du jeton, jamais du formulaire.
    let organisation_id = verifie.organisation_id.ok_or(AppError::NotFound)?;
    let plein = sqlx::query_scalar!(
        r#"SELECT (SELECT count(*) FROM users u WHERE u.organisation_id = o.id) >= o.max_comptes
                  AS "plein!: bool"
           FROM organisations o WHERE o.id = ? AND o.closed_at IS NULL"#,
        organisation_id
    )
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(AppError::NotFound)?;
    if plein {
        // Le jeton n'est pas consommé (la transaction s'annule).
        return Ok(message(StatusCode::OK, "Essai complet", COMPLET, false));
    }
    let email = verifie.email;
    // Le jeton reçu par courriel prouve l'adresse. Il n'est pas consommé.
    if crate::empreintes::refusee(&mut tx, &email, now).await? {
        return Ok(message(
            StatusCode::OK,
            crate::empreintes::TITRE,
            crate::empreintes::REFUS,
            false,
        ));
    }
    let user = sqlx::query!(
        // `session_epoch` au hasard : voir `auth::set_password`.
        "INSERT INTO users (email, password_hash, created_at, session_epoch,
                            organisation_id, adult_confirmed_at, terms_accepted_at)
         VALUES (?, ?, ?, 1 + abs(random() % 1000000000000), ?, ?, ?)",
        email,
        hash,
        now,
        organisation_id,
        now,
        now
    )
    .execute(&mut *tx)
    .await;
    let user = match user {
        Ok(done) => done.last_insert_rowid(),
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            return Ok(message(StatusCode::OK, "Compte existant", EXISTE, true));
        }
        Err(error) => return Err(error.into()),
    };
    // Pris à l'instant par un autre compte : la transaction s'annule, le jeton
    // reste valable et la personne en choisit un autre.
    if !crate::noms::poser_a_la_creation(&mut tx, user, &nom, &form.username).await? {
        // La page se refait sur d'autres connexions : celle-ci se libère d'abord.
        tx.rollback().await?;
        let csrf = crate::auth::csrf_anonyme(&session).await?;
        return Ok(prive(
            StatusCode::BAD_REQUEST,
            web::html(ConfirmerPage {
                csrf: &csrf,
                ecole: &ecole,
                email: &email,
                jeton: &form.t,
                username: &form.username,
                prenom: &form.first_name,
                nom: &form.last_name,
                groupe: organisations::groupe_nom(&state.db, organisation_id).await?,
                error: Some(crate::noms::REFUS),
                partage: form.partage.is_some(),
            }),
        ));
    }
    crate::files::quota::write_cap(
        &mut tx,
        user,
        &email,
        None,
        Some(organisations::QUOTA_OCTETS),
    )
    .await?;
    crate::instance::allow(&mut *tx, &email, None).await?;
    tx.commit().await?;

    if let Err(error) = store_names(&state.db, user, &prenom, &nom_civil).await {
        tracing::warn!(?error, "nouveau compte : prénom et nom non gardés");
    }
    organisations::entrer_dans_le_groupe(&state.db, organisation_id, user).await;

    tracing::info!("compte créé par le lien d'une école");
    sign_in(&state, &session, user, form.partage.is_some()).await?;
    let app = crate::appli::connexion::suite(&session).await?;
    Ok(see_other(app.unwrap_or("/")))
}
