//! Les messages : texte brut et HTML (`courrier/_base.html`, styles en ligne).
//! Deux images au plus : l'icône de Survol et, dans l'invitation seulement, la
//! signature de Rémi (teinte moyenne, lisible en clair et en sombre). Des PNG
//! (Gmail et Outlook ne rendent ni SVG ni `data:`, Brevo n'accepte pas d'image
//! jointe), à la même adresse pour tous, sans empreinte (un vieux message garde
//! ses images) ni paramètre (aucun suivi). Askama échappe le HTML ; le texte
//! brut n'échappe rien, d'où [`nettoyer`] pour tout ce qu'un tiers a écrit
//! (nom de l'école, nom d'une personne).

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

/// Les messageries rendent cliquable ce qui ressemble à une adresse ou à un
/// numéro de téléphone, même en texte brut : un nom écrit par un tiers ne doit
/// pas fabriquer de lien. Après un point (ou un signe qui y ressemble), deux
/// signes sans espace ni chiffre : « faux.fr », pas « S.I.O » ni « 2.0 ».
pub fn cliquable(texte: &str) -> bool {
    let points = [
        '.', '\u{2024}', '\u{3002}', '\u{FE52}', '\u{FF0E}', '\u{FF61}',
    ];
    let domaine = texte.split(points).skip(1).any(|suite| {
        let debut = suite.chars().take(2);
        debut
            .filter(|c| !c.is_whitespace() && !c.is_ascii_digit())
            .count()
            == 2
    });
    let ip = texte
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .any(|m| m.parse::<std::net::Ipv4Addr>().is_ok());
    let telephone = texte.chars().filter(|c| c.is_numeric()).count() >= 9;
    texte.contains("://") || domaine || ip || telephone
}

/// Le groupe d'une invitation, tel que le courriel le dit : « Asso du quartier »
/// entre guillemets. Un nom [`cliquable`] ne part pas, la phrase reste vraie
/// sans lui.
fn groupe_cite(nom: &str) -> String {
    let nom = nettoyer(nom).replace(['«', '»'], "");
    if cliquable(&nom) || nom.trim().is_empty() {
        "un de ses groupes".into()
    } else {
        format!("«\u{a0}{}\u{a0}»", nom.trim())
    }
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
    let objet = "Ton lien pour changer de mot de passe".to_string();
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
    base: &'a str,
    salut: &'a str,
    quand: &'a str,
    ecole: &'a str,
}

/// « Ton compte Survol a été activé le … » : envoyé à l'adresse du compte
/// quand son mot de passe est choisi. Si la personne ne l'a pas fait, elle le
/// voit. Court, sans aucun lien de connexion.
pub fn compte_active(base: &str, nom: Option<&str>, ecole: &str, active_le: i64) -> Rendu {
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
        base,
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
    base: &'a str,
    texte: &'a str,
    lien: Option<&'a str>,
}

/// Une annonce de l'administrateur (`crate::annonces`), texte brut : le HTML
/// n'en garde que les retours à la ligne. `lien` est une adresse complète.
pub fn annonce(base: &str, titre: &str, texte: &str, lien: Option<&str>) -> Rendu {
    let objet = nettoyer(titre);
    let html = AnnonceHtml {
        objet: &objet,
        base,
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
    fn le_nom_du_groupe_ne_fait_ni_ligne_ni_lien_dans_l_invitation() {
        for (nom, dit) in [
            ("Asso du quartier", "«\u{a0}Asso du quartier\u{a0}»"),
            ("Promo 2026-2027", "«\u{a0}Promo 2026-2027\u{a0}»"),
            ("Projet 2.0", "«\u{a0}Projet 2.0\u{a0}»"),
            ("Asso\r\nBcc: x", "«\u{a0}Asso Bcc: x\u{a0}»"),
            ("Asso ». Va ici «", "«\u{a0}Asso . Va ici\u{a0}»"),
            ("https://faux", "un de ses groupes"),
            ("faux-survol.dev", "un de ses groupes"),
            ("faux\u{200B}.\u{200B}dev", "un de ses groupes"),
            ("faux».«dev", "un de ses groupes"),
            ("faux。dev", "un de ses groupes"),
            ("faux\u{2024}dev", "un de ses groupes"),
            ("faux\u{FE52}dev", "un de ses groupes"),
            ("va sur 192.0.2.7/a", "un de ses groupes"),
            ("BTS S.I.O", "«\u{a0}BTS S.I.O\u{a0}»"),
            ("Appelle 08 99 12 34 56", "un de ses groupes"),
            ("»", "un de ses groupes"),
        ] {
            assert_eq!(groupe_cite(nom), dit, "{nom:?}");
        }
        let rendu = invitation(
            "https://app.dashu.dev",
            "Sarah (@sarah)",
            Some("<a href=x>B&B</a>"),
            "",
            "@sarah",
            "https://app.dashu.dev/invitation/confirmer?t=abc",
            0,
            false,
        );
        assert!(!rendu.html.contains("<a href=x>"), "{}", rendu.html);
        assert!(rendu.html.contains("&#60;a href=x&#62;B&#38;B"));
        // L'objet ne porte jamais le nom.
        assert_eq!(rendu.objet, "Une invitation à rejoindre Survol");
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

    #[test]
    fn chaque_message_a_son_logo_sa_signature_et_son_lien_en_clair() {
        const BASE: &str = "https://app.survol.test";
        let lien = format!("{BASE}/x?t={}", "a".repeat(64));
        let lien = lien.as_str();
        for (rendu, signature, lien) in [
            (
                invitation(BASE, "Sarah (@sarah)", None, "", "@sarah", lien, 0, false),
                "Rémi, fondateur de Survol",
                Some(lien),
            ),
            (verification(BASE, None, lien, 0), "Survol", Some(lien)),
            (reinit(BASE, lien, 0), "Survol", Some(lien)),
            (compte_active(BASE, None, "École", 0), "Survol", None),
            (
                annonce(BASE, "Titre", "Un\nDeux", Some(lien)),
                "Survol",
                Some(lien),
            ),
        ] {
            let Rendu { objet, texte, html } = rendu;
            // Le logo, et la signature de Rémi dans la seule invitation :
            // des images à la même adresse pour tous.
            let signe = signature != "Survol";
            assert_eq!(
                html.matches("<img").count(),
                1 + usize::from(signe),
                "{objet}"
            );
            let logo = format!(r#"<img src="{BASE}/static/icons/icon-192.png" width="36""#);
            assert!(html.contains(&logo), "{objet}");
            let signee = format!(r#"<img src="{BASE}/static/courrier/signature.png""#);
            assert_eq!(html.contains(&signee), signe, "{objet}");
            assert!(html.contains(&format!("<strong>{signature}</strong>")));
            // Aucun message ne dit de ne pas répondre (voir `Reply-To`, `courrier`).
            for corps in [&html, &texte] {
                assert!(!corps.contains("ne pas y répondre"), "{objet}");
            }
            assert!(
                texte.contains(&format!("\n\n{signature}\nUne question ?")),
                "{texte}"
            );
            assert!(html.contains("mailto:support@survol.dev"));
            // Le lien se lit hors du bouton, et le texte brut le porte aussi.
            if let Some(lien) = lien {
                assert!(html.contains(&format!(">{lien}</span>")), "{html}");
                assert!(texte.contains(&format!("\n{lien}\n")), "{texte}");
            }
            // L'aperçu se lit dans la liste des messages : aucun nom d'un tiers.
            let apercu = html.split("mso-hide:all;\">").nth(1).unwrap();
            let apercu = apercu.split("</div>").next().unwrap();
            assert!(!apercu.is_empty() && !apercu.contains("Sarah"), "{apercu}");
            // Gmail coupe un message à 102 Ko.
            assert!(html.len() < 20_000, "{objet} : {}", html.len());
        }
    }
}

#[derive(Template)]
#[template(path = "courrier/invitation.txt")]
struct InvitationTexte<'a> {
    invitant: &'a str,
    groupe: Option<&'a str>,
    mot: &'a str,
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
    groupe: Option<&'a str>,
    mot: &'a str,
    court: &'a str,
    lien: &'a str,
    base: &'a str,
    jusqu_au: &'a str,
    paiement: bool,
}

/// Le courriel d'invitation : qui invite (`invitant`, déjà nettoyé : voir
/// `parrainage::presentation`), comment il se nomme en bref (`court`), le lien
/// et sa date d'expiration (14 jours). `paiement` : l'essai a une fin (`essai`).
/// `groupe` : le nom de l'espace où la personne est aussi invitée, tel quel.
/// `mot` : le petit mot de l'invitant, déjà nettoyé et sans lien, ou vide.
#[allow(clippy::too_many_arguments)]
pub fn invitation(
    base: &str,
    invitant: &str,
    groupe: Option<&str>,
    mot: &str,
    court: &str,
    lien: &str,
    expire_le: i64,
    paiement: bool,
) -> Rendu {
    // Objet fixe : le nom de l'invitant est un texte libre d'un tiers, qui
    // ne doit pas servir à écrire un message d'hameçonnage dans l'objet.
    let objet = "Une invitation à rejoindre Survol".to_string();
    let groupe = groupe.map(groupe_cite);
    let groupe = groupe.as_deref();
    // Les guillemets sont ceux du message : le mot n'en sort pas.
    let mot = mot.replace(['«', '»'], "");
    let jusqu_au = quand(expire_le);
    let texte = InvitationTexte {
        invitant,
        groupe,
        mot: &mot,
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
        groupe,
        mot: &mot,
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
