//! Retire les secrets d'un run à la réception (SPEC, « Mémoire de Claude »).
//!
//! Le hook du PC dépose les runs sans les filtrer ; celui de l'atelier
//! (`deploy/atelier/hooks/memoire-run.sh`, `filtrer_secrets`) le fait déjà.
//! Le service refait le même tri à la réception, avant d'écrire quoi que ce
//! soit sur le disque : c'est la dernière barrière. Mêmes motifs que le hook,
//! recopiés ici ; si l'un change, changer l'autre. Chaque secret reconnu est
//! remplacé par `[secret retiré]`.
//!
//! Les jetons de la mémoire (`mem_` + hexadécimal) sont couverts par un
//! motif : le service n'en garde que l'empreinte SHA-256, il ne peut pas
//! chercher leur valeur.
//!
//! Fonctions pures : un texte qui ne contient aucun secret ressort inchangé
//! à l'octet près.

use std::borrow::Cow;
use std::sync::LazyLock;

use fancy_regex::{Captures, Regex};
use serde_json::Value;

pub const REMPLACEMENT: &str = "[secret retiré]";

/// Un motif. S'il a un groupe 1, il est gardé : `avant` est posé après lui,
/// puis le remplacement, puis `apres`.
struct Regle {
    motif: Regex,
    avant: &'static str,
    apres: &'static str,
}

static REGLES: LazyLock<Vec<Regle>> = LazyLock::new(|| {
    // (motif, avant, apres)
    let liste: [(&str, &str, &str); 13] = [
        (r"mem_[0-9a-fA-F]{16,}", "", ""),
        (r"dashu_[0-9a-fA-F]{16,}", "", ""),
        (r"gh[pousr]_[A-Za-z0-9]{10,}", "", ""),
        (r"github_pat_[A-Za-z0-9_]{10,}", "", ""),
        (r"sk-ant-[A-Za-z0-9_-]{10,}", "", ""),
        // Identifiants dans une URL : seul le mot de passe part.
        (r#"(://[^:@/\s"\\]+):[^@/\s"\\]+@"#, ":", "@"),
        // Les proxys du bac à sable de Claude (utilisateur « srt.… »).
        (r"srt\.[A-Za-z0-9_=-]{20,}", "", ""),
        (r#"([A-Z0-9_]*PASSWORD=)[^\s"\\]+"#, "", ""),
        (r"GOCSPX-[A-Za-z0-9_-]{20,}", "", ""),
        (
            r"eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
            "",
            "",
        ),
        (r"eyJ[A-Za-z0-9+/_=-]{30,}", "", ""),
        // Bloc PEM complet. Dans le JSONL d'une transcription, ses retours à
        // la ligne sont les deux caractères « \n ».
        (
            r#"-----BEGIN [A-Z0-9 ]+-----(?:[^-"]|-{1,4}[^-"])*-----END [A-Z0-9 ]+-----"#,
            "",
            "",
        ),
        // Bloc PEM coupé : de l'en-tête jusqu'à la fin du corps en base64
        // (espaces compris : dans une chaîne JSON décodée, les retours à la
        // ligne sont de vrais caractères). Les guillemets arrêtent les deux
        // motifs PEM : ils ne débordent pas sur le champ JSON suivant.
        (
            r"-----BEGIN [A-Z0-9 ]+-----(?:[A-Za-z0-9+/=\s]|\\)*",
            "",
            "",
        ),
    ];
    liste
        .into_iter()
        .map(|(motif, avant, apres)| Regle {
            motif: Regex::new(motif).expect("motif de secret valide"),
            avant,
            apres,
        })
        .collect()
});

/// Le texte sans secret, et le nombre de secrets retirés.
pub fn retirer(texte: &str) -> (Cow<'_, str>, usize) {
    let mut sortie = Cow::Borrowed(texte);
    let mut total = 0;
    for regle in REGLES.iter() {
        let mut n = 0;
        let remplace = regle.motif.replace_all(&sortie, |c: &Captures| {
            n += 1;
            let garde = c.get(1).map_or("", |m| m.as_str());
            format!("{garde}{}{REMPLACEMENT}{}", regle.avant, regle.apres)
        });
        if n > 0 {
            total += n;
            sortie = Cow::Owned(remplace.into_owned());
        }
    }
    (sortie, total)
}

/// Comme `retirer`, pour une ligne de JSONL : le résultat reste du JSON valide.
///
/// Un motif peut déborder d'une chaîne JSON sur la suivante (un bloc PEM dont
/// la fin est dans un autre champ) et manger des guillemets. Si une ligne
/// valide devient invalide, le remplacement est refait dans chaque chaîne de
/// la valeur (les clés d'ordre changent alors, pas le contenu).
pub fn retirer_json(ligne: &str) -> (Cow<'_, str>, usize) {
    let (brut, n) = retirer(ligne);
    if n == 0 || serde_json::from_str::<Value>(&brut).is_ok() {
        return (brut, n);
    }
    match serde_json::from_str::<Value>(ligne) {
        Ok(mut v) => {
            let n = retirer_valeur(&mut v);
            (Cow::Owned(v.to_string()), n)
        }
        // Pas du JSON au départ : le texte filtré est tout ce qu'on peut rendre.
        Err(_) => (brut, n),
    }
}

fn retirer_valeur(v: &mut Value) -> usize {
    match v {
        Value::String(s) => {
            let (propre, n) = retirer(s);
            if n > 0 {
                *s = propre.into_owned();
            }
            n
        }
        Value::Array(items) => items.iter_mut().map(retirer_valeur).sum(),
        Value::Object(map) => {
            let mut total = 0;
            for (cle, mut valeur) in std::mem::take(map) {
                let (cle, n) = retirer(&cle);
                total += n + retirer_valeur(&mut valeur);
                map.insert(cle.into_owned(), valeur);
            }
            total
        }
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Exemples factices, construits ici : aucun n'est un vrai secret.
    fn hexa() -> String {
        "0123456789abcdef".repeat(2)
    }

    fn exemples() -> Vec<(&'static str, String)> {
        vec![
            ("mem", format!("mem_{}", hexa())),
            ("dashu", format!("dashu_{}", hexa())),
            ("ghp", "ghp_FAUXFAUXFAUX1234".into()),
            ("gho", "gho_FAUXFAUXFAUX1234".into()),
            ("ghs", "ghs_FAUXFAUXFAUX1234".into()),
            ("github_pat", "github_pat_FAUX_FAUX_1234".into()),
            ("anthropic", "sk-ant-FAUX-FAUX-1234".into()),
            ("proxy", format!("srt.{}", "FAUX".repeat(6))),
            ("google", format!("GOCSPX-{}", "FAUX".repeat(6))),
            ("jwt", "eyJFAUXFAUX.eyJFAUXFAUX.FAUXFAUXFAUX".into()),
            ("jwt-court", format!("eyJ{}", "FAUX".repeat(10))),
        ]
    }

    #[test]
    fn chaque_jeton_est_retire() {
        for (nom, secret) in exemples() {
            let texte = format!("avant {secret} après");
            let (sortie, n) = retirer(&texte);
            assert_eq!(sortie, format!("avant {REMPLACEMENT} après"), "{nom}");
            assert_eq!(n, 1, "{nom}");
        }
    }

    #[test]
    fn mot_de_passe_d_une_url_et_variables_password() {
        let (s, n) = retirer("HTTP_PROXY=http://srtuser:fauxmdp@127.0.0.1:3128/x");
        assert_eq!(
            s,
            format!("HTTP_PROXY=http://srtuser:{REMPLACEMENT}@127.0.0.1:3128/x")
        );
        assert_eq!(n, 1);
        let (s, n) = retirer("export DB_PASSWORD=fauxfaux puis la suite");
        assert_eq!(
            s,
            format!("export DB_PASSWORD={REMPLACEMENT} puis la suite")
        );
        assert_eq!(n, 1);
        // Une URL sans mot de passe ne bouge pas.
        assert_eq!(retirer("https://exemple.org:8080/a").1, 0);
    }

    #[test]
    fn blocs_pem_complets_et_coupes() {
        let (s, n) = retirer("a -----BEGIN FAUX KEY-----\nQUJD\nREVG\n-----END FAUX KEY----- b");
        assert_eq!(s, format!("a {REMPLACEMENT} b"));
        assert_eq!(n, 1);
        // Dans une transcription : retours à la ligne en « \n ».
        let (s, n) = retirer(r"a -----BEGIN FAUX KEY-----\nQUJD\nREVG\n-----END FAUX KEY----- b");
        assert_eq!(s, format!("a {REMPLACEMENT} b"));
        assert_eq!(n, 1);
        // Coupé avant la fin.
        let (s, n) = retirer(r#"{"t":"-----BEGIN FAUX KEY-----\nQUJDREVG"}"#);
        assert_eq!(s, format!(r#"{{"t":"{REMPLACEMENT}"}}"#));
        assert_eq!(n, 1);
    }

    #[test]
    fn texte_sans_secret_inchange_a_l_octet_pres() {
        for texte in [
            "",
            "Bonjour, déjà là — ‘ça’ marche.\r\n\ttab",
            "mem_court dashu_xyz ghp_ ghp_court sk-ant- eyJabc srt.court",
            "--- BEGIN --- -----BEGIN sans fin",
            r#"{"a":"b","n":1}"#,
        ] {
            let (s, n) = retirer(texte);
            assert_eq!((n, &*s), (0, texte));
            assert!(matches!(s, Cow::Borrowed(_)), "{texte}");
        }
    }

    #[test]
    fn plusieurs_secrets_comptes() {
        let texte = format!("mem_{} et mem_{} et ghp_FAUXFAUXFAUX1234", hexa(), hexa());
        let (s, n) = retirer(&texte);
        assert_eq!(n, 3);
        assert!(!s.contains("mem_0") && !s.contains("ghp_F"));
    }

    #[test]
    fn json_reste_valide() {
        let ligne = serde_json::json!({
            "type": "user",
            "message": {"content": [{"type": "text", "text": format!("jeton \"mem_{}\"\net ghp_FAUXFAUXFAUX1234", hexa())}]},
            "n": 3
        })
        .to_string();
        let (s, n) = retirer_json(&ligne);
        assert_eq!(n, 2);
        let v: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(
            v["message"]["content"][0]["text"],
            format!("jeton \"{REMPLACEMENT}\"\net {REMPLACEMENT}")
        );
        assert_eq!(v["n"], 3);
    }

    #[test]
    fn json_un_motif_qui_casse_la_chaine_est_refait_dans_les_valeurs() {
        // Le motif du bloc coupé mangerait le « \ » du guillemet échappé : la
        // ligne brute ne serait plus du JSON. Le corps ne doit pas survivre.
        let ligne = r#"{"a":"-----BEGIN FAUX KEY-----\nQUJD\"x","b":1}"#;
        let (s, n) = retirer_json(ligne);
        assert!(n >= 1);
        let v: Value = serde_json::from_str(&s).expect("JSON valide");
        assert_eq!(v["b"], 1);
        assert!(!s.contains("QUJD"), "{s}");
    }

    #[test]
    fn json_sans_secret_inchange() {
        let ligne = r#"{"b":1,"a":"éé"}"#;
        let (s, n) = retirer_json(ligne);
        assert_eq!((n, &*s), (0, ligne));
    }
}
