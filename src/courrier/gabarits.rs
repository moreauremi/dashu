//! Les messages : texte brut et HTML simple (une seule feuille de style en
//! ligne, aucune image, aucun pixel de suivi). Askama échappe le HTML ; le
//! texte brut n'échappe rien, d'où [`nettoyer`] pour tout ce qu'un tiers a
//! écrit (nom de l'école, nom d'une personne).

use askama::Template;

use super::Rendu;
use crate::time;

/// Texte écrit par un tiers, avant de partir dans un objet ou un corps : ni
/// saut de ligne ni caractère de contrôle (un `\r\nBcc: …` ne crée aucun
/// en-tête), ni caractère de direction ou de largeur nulle, espaces
/// réduits, 100 caractères au plus.
pub fn nettoyer(texte: &str) -> String {
    let net: String = texte
        .chars()
        .filter_map(|c| match c {
            _ if c.is_control() => Some(' '),
            '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}' => None,
            _ => Some(c),
        })
        .collect();
    net.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(100)
        .collect()
}

/// « samedi 19 décembre 2026 à 14:05 », heure de Paris.
fn quand(ts: i64) -> String {
    format!(
        "{} à {}",
        time::date_long(time::paris_date(ts)),
        time::hm(ts)
    )
}

#[derive(Template)]
#[template(path = "courrier/verification.txt")]
struct VerificationTexte<'a> {
    intro: &'a str,
    lien: &'a str,
    base: &'a str,
    jusqu_au: &'a str,
}

#[derive(Template)]
#[template(path = "courrier/verification.html")]
struct VerificationHtml<'a> {
    objet: &'a str,
    intro: &'a str,
    lien: &'a str,
    base: &'a str,
    jusqu_au: &'a str,
}

/// Le courriel de vérification d'une inscription : le nom de l'école (s'il y
/// en a une), le lien (`lien`, qui porte le jeton), sa date d'expiration.
/// `base` est l'adresse publique de dashu, sans barre finale : le message dit
/// que le lien commence toujours par elle.
pub fn verification(base: &str, ecole: Option<&str>, lien: &str, expire_le: i64) -> Rendu {
    let ecole = ecole.map(nettoyer).filter(|e| !e.is_empty());
    let (objet, intro) = match &ecole {
        Some(ecole) => (
            format!("Confirme ton adresse pour Survol — {ecole}"),
            format!(
                "Tu as demandé à créer un compte Survol avec cette adresse, dans le cadre du pilote facultatif proposé par {ecole}. Ce message t'est envoyé pour le compte de {ecole}."
            ),
        ),
        None => (
            "Confirme ton adresse pour Survol".to_string(),
            "Tu as demandé à créer un compte Survol avec cette adresse.".to_string(),
        ),
    };
    let jusqu_au = quand(expire_le);
    let texte = VerificationTexte {
        intro: &intro,
        lien,
        base,
        jusqu_au: &jusqu_au,
    }
    .render()
    .expect("gabarit de vérification (texte)");
    let html = VerificationHtml {
        objet: &objet,
        intro: &intro,
        lien,
        base,
        jusqu_au: &jusqu_au,
    }
    .render()
    .expect("gabarit de vérification (HTML)");
    Rendu { objet, texte, html }
}

#[derive(Template)]
#[template(path = "courrier/reinit.txt")]
struct ReinitTexte<'a> {
    lien: &'a str,
    base: &'a str,
    jusqu_au: &'a str,
}

#[derive(Template)]
#[template(path = "courrier/reinit.html")]
struct ReinitHtml<'a> {
    objet: &'a str,
    lien: &'a str,
    base: &'a str,
    jusqu_au: &'a str,
}

/// Le courriel « mot de passe oublié » : le lien (`lien`, qui porte le jeton)
/// et sa date d'expiration. Rien de ce qu'un tiers a écrit n'y figure.
pub fn reinit(base: &str, lien: &str, expire_le: i64) -> Rendu {
    let objet = "Change ton mot de passe Survol".to_string();
    let jusqu_au = quand(expire_le);
    let texte = ReinitTexte {
        lien,
        base,
        jusqu_au: &jusqu_au,
    }
    .render()
    .expect("gabarit de réinitialisation (texte)");
    let html = ReinitHtml {
        objet: &objet,
        lien,
        base,
        jusqu_au: &jusqu_au,
    }
    .render()
    .expect("gabarit de réinitialisation (HTML)");
    Rendu { objet, texte, html }
}

#[derive(Template)]
#[template(path = "courrier/active.txt")]
struct ActiveTexte<'a> {
    salut: &'a str,
    quand: &'a str,
    ecole: &'a str,
}

#[derive(Template)]
#[template(path = "courrier/active.html")]
struct ActiveHtml<'a> {
    objet: &'a str,
    salut: &'a str,
    quand: &'a str,
    ecole: &'a str,
}

/// « Ton compte Survol a été activé le … » : envoyé à l'adresse du compte
/// quand son mot de passe est choisi. Si la personne ne l'a pas fait, elle le
/// voit. Court, sans aucun lien de connexion.
pub fn compte_active(nom: Option<&str>, ecole: &str, active_le: i64) -> Rendu {
    let nom = nom.map(nettoyer).filter(|n| !n.is_empty());
    let salut = match &nom {
        Some(nom) => format!("Bonjour {nom},"),
        None => "Bonjour,".to_string(),
    };
    let ecole = nettoyer(ecole);
    let objet = "Ton compte Survol a été activé".to_string();
    let quand = quand(active_le);
    let texte = ActiveTexte {
        salut: &salut,
        quand: &quand,
        ecole: &ecole,
    }
    .render()
    .expect("gabarit « compte activé » (texte)");
    let html = ActiveHtml {
        objet: &objet,
        salut: &salut,
        quand: &quand,
        ecole: &ecole,
    }
    .render()
    .expect("gabarit « compte activé » (HTML)");
    Rendu { objet, texte, html }
}

#[derive(Template)]
#[template(path = "courrier/annonce.txt")]
struct AnnonceTexte<'a> {
    texte: &'a str,
    lien: Option<&'a str>,
}

#[derive(Template)]
#[template(path = "courrier/annonce.html")]
struct AnnonceHtml<'a> {
    objet: &'a str,
    texte: &'a str,
    lien: Option<&'a str>,
}

/// Une annonce de l'administrateur (`crate::annonces`), texte brut : le HTML
/// n'en garde que les retours à la ligne. `lien` est une adresse complète.
pub fn annonce(titre: &str, texte: &str, lien: Option<&str>) -> Rendu {
    let objet = nettoyer(titre);
    let html = AnnonceHtml {
        objet: &objet,
        texte,
        lien,
    }
    .render()
    .expect("gabarit d'annonce (HTML)");
    let texte = AnnonceTexte { texte, lien }
        .render()
        .expect("gabarit d'annonce (texte)");
    Rendu { objet, texte, html }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nettoyer_retire_sauts_de_ligne_controles_et_direction() {
        assert_eq!(nettoyer("École\r\nBcc: x@y.z"), "École Bcc: x@y.z");
        assert_eq!(nettoyer("  a\t\tb \u{0}c\u{85}d "), "a b c d");
        assert_eq!(nettoyer("a\u{202E}b\u{200B}c\u{2028}d"), "abc d");
        assert_eq!(nettoyer(&"é".repeat(300)).chars().count(), 100);
    }

    #[test]
    fn la_verification_dit_d_ou_vient_le_lien() {
        let rendu = verification(
            "https://app.dashu.dev",
            Some("MyDigitalSchool"),
            "https://app.dashu.dev/inscription/confirmer?t=abc",
            1_800_000_000,
        );
        assert_eq!(
            rendu.objet,
            "Confirme ton adresse pour Survol — MyDigitalSchool"
        );
        for corps in [&rendu.texte, &rendu.html] {
            assert!(corps.contains("MyDigitalSchool"));
            assert!(corps.contains("commence toujours par https://app.dashu.dev/ "));
            assert!(corps.contains("https://app.dashu.dev/inscription/confirmer?t=abc"));
            assert!(!corps.contains("rien n'est créé"));
        }
        // Brevo réécrit le bouton, pas le lien en clair : le HTML le dit.
        assert!(rendu.html.contains("Le bouton passe d'abord par Brevo"));
        assert!(!rendu.texte.contains("Brevo"));
    }

    #[test]
    fn le_html_echappe_ce_qu_un_tiers_a_ecrit_pas_le_texte_brut() {
        let rendu = verification(
            "https://app.dashu.dev",
            Some("<script>alert(1)</script>"),
            "https://app.dashu.dev/x?t=a&b=c",
            0,
        );
        assert!(rendu.html.contains("&#60;script&#62;"), "{}", rendu.html);
        assert!(!rendu.html.contains("<script>"));
        assert!(rendu.texte.contains("<script>alert(1)</script>"));
        assert!(!rendu.texte.contains("&#60;"));
    }
}

#[derive(Template)]
#[template(path = "courrier/invitation.txt")]
struct InvitationTexte<'a> {
    invitant: &'a str,
    court: &'a str,
    lien: &'a str,
    base: &'a str,
    jusqu_au: &'a str,
    paiement: bool,
}

#[derive(Template)]
#[template(path = "courrier/invitation.html")]
struct InvitationHtml<'a> {
    objet: &'a str,
    invitant: &'a str,
    court: &'a str,
    lien: &'a str,
    base: &'a str,
    jusqu_au: &'a str,
    paiement: bool,
}

/// Le courriel d'invitation : qui invite (`invitant`, déjà nettoyé : voir
/// `parrainage::presentation`), comment il se nomme en bref (`court`), le lien
/// et sa date d'expiration (14 jours). `paiement` : l'essai a une fin (`essai`).
pub fn invitation(
    base: &str,
    invitant: &str,
    court: &str,
    lien: &str,
    expire_le: i64,
    paiement: bool,
) -> Rendu {
    // Objet fixe : le nom de l'invitant est un texte libre d'un tiers, qui
    // ne doit pas servir à écrire un message d'hameçonnage dans l'objet.
    let objet = "Une invitation à rejoindre Survol".to_string();
    let jusqu_au = quand(expire_le);
    let texte = InvitationTexte {
        invitant,
        court,
        lien,
        base,
        jusqu_au: &jusqu_au,
        paiement,
    }
    .render()
    .expect("gabarit d'invitation (texte)");
    let html = InvitationHtml {
        objet: &objet,
        invitant,
        court,
        lien,
        base,
        jusqu_au: &jusqu_au,
        paiement,
    }
    .render()
    .expect("gabarit d'invitation (HTML)");
    Rendu { objet, texte, html }
}
