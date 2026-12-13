//! Les prix estimés de l'Historique (SPEC, « Historique : usage de Claude,
//! tokens et prix estimés », étape 4) : l'usage d'un modèle au tarif de
//! l'API, en millionièmes de dollar.
//!
//! La table des tarifs est un paramètre (`config::TARIFS_MEMOIRE` en
//! production, une fausse table dans les tests). La réflexion est déjà dans
//! la sortie : elle n'est jamais comptée deux fois. Un modèle sans tarif
//! donne `None` : l'appelant l'exclut du total et compte ses tokens à part.

use super::modele::{UsageModele, UsageTotaux};
use super::usage::{PALIER_LONG, PALIER_STANDARD};
use crate::config::{TarifMemoire, TarifsModele};

/// Une recherche web coûte 10 $ pour 1 000 recherches.
pub const RECHERCHE_WEB_MICRO: i64 = 10_000;
/// Suffixe que le service ajoute au modèle en mode rapide (`usage.rs`).
const RAPIDE: &str = " (fast)";

/// Le préfixe correspond à l'identifiant s'il le commence et que la suite est
/// vide, un mot (`-latest`) ou une date de 8 chiffres : `claude-opus-4-1` ne
/// prend donc pas `claude-opus-4-10`, qui reste sans tarif.
fn correspond(id: &str, prefixe: &str) -> bool {
    let Some(reste) = id.strip_prefix(prefixe) else {
        return false;
    };
    match reste.strip_prefix('-') {
        None => reste.is_empty(),
        Some(suite) => {
            let mot = suite.split('-').next().unwrap_or("");
            !mot.bytes().all(|b| b.is_ascii_digit()) || mot.len() == 8
        }
    }
}

/// Le tarif d'un modèle tel que le service le range (`modele` peut finir par
/// « (fast) »), pour un palier (`standard` ou `long`). Le préfixe le plus long
/// l'emporte.
pub fn tarif<'a>(
    table: &'a [TarifsModele],
    modele: &str,
    palier: &str,
) -> Option<&'a TarifMemoire> {
    let (id, rapide) = match modele.strip_suffix(RAPIDE) {
        Some(id) => (id, true),
        None => (modele, false),
    };
    let t = table
        .iter()
        .filter(|t| correspond(id, t.prefixe))
        .max_by_key(|t| t.prefixe.len())?;
    if rapide {
        t.rapide.as_ref()
    } else if palier == PALIER_LONG {
        Some(t.long.as_ref().unwrap_or(&t.standard))
    } else {
        Some(&t.standard)
    }
}

/// Le coût d'un usage, en millionièmes de dollar ; `None` sans tarif. Un
/// nombre négatif venu du service compte zéro.
pub fn cout(table: &[TarifsModele], modele: &str, palier: &str, u: &UsageTotaux) -> Option<i64> {
    let t = tarif(table, modele, palier)?;
    let n = |v: i64| v.max(0) as f64;
    // Un dollar par million de tokens, c'est un millionième par token.
    let micro = n(u.entree) * t.entree
        + n(u.sortie) * t.sortie
        + n(u.cache_5m) * t.cache_5m
        + n(u.cache_1h) * t.cache_1h
        + n(u.cache_lu) * t.cache_lu;
    Some(micro.round() as i64 + u.recherches_web.max(0) * RECHERCHE_WEB_MICRO)
}

/// Le coût d'un run. Avec le détail par (modèle, palier) du service, chaque
/// ligne est chiffrée à son modèle et à son palier ; une ligne sans tarif est
/// exclue, comme dans les totaux de la période (`None` si aucune ne l'est pas).
/// Sans détail (service d'avant ce champ, run sans usage), repli sur les
/// totaux au modèle du run, au palier standard : exact pour un run à un seul
/// modèle, sauf s'il a dépassé le palier long de Haiku 5.5.
pub fn cout_run(
    table: &[TarifsModele],
    modele: &str,
    totaux: &UsageTotaux,
    detail: &[UsageModele],
) -> Option<i64> {
    if detail.is_empty() {
        return cout(table, modele, PALIER_STANDARD, totaux);
    }
    detail
        .iter()
        .filter_map(|l| cout(table, &l.modele, &l.palier, &l.usage))
        .reduce(|a, b| a + b)
}

/// Tous les tokens d'un usage (réflexion déjà dans la sortie) : ce qu'on ne
/// sait pas chiffrer.
pub fn tokens(u: &UsageTotaux) -> i64 {
    [u.entree, u.sortie, u.cache_5m, u.cache_1h, u.cache_lu]
        .into_iter()
        .map(|v| v.max(0))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{TARIFS_MEMOIRE, TarifMemoire as T, TarifsModele as M};

    const fn t(e: f64, c5: f64, c1: f64, cl: f64, s: f64) -> T {
        T {
            entree: e,
            cache_5m: c5,
            cache_1h: c1,
            cache_lu: cl,
            sortie: s,
        }
    }

    /// Une fausse table : des prix ronds, tous différents, pour que chaque
    /// catégorie se reconnaisse dans un total.
    const FAUSSE: &[M] = &[
        M {
            prefixe: "m-a",
            standard: t(1.0, 2.0, 3.0, 0.5, 10.0),
            long: Some(t(4.0, 5.0, 6.0, 0.75, 20.0)),
            rapide: Some(t(8.0, 9.0, 11.0, 0.25, 30.0)),
        },
        M {
            prefixe: "m-a-b",
            standard: t(100.0, 200.0, 300.0, 50.0, 1000.0),
            long: None,
            rapide: None,
        },
        M {
            prefixe: "m-c",
            standard: t(0.5, 0.5, 0.5, 0.5, 0.5),
            long: None,
            rapide: None,
        },
    ];

    fn usage(
        entree: i64,
        sortie: i64,
        cache_5m: i64,
        cache_1h: i64,
        cache_lu: i64,
        web: i64,
    ) -> UsageTotaux {
        UsageTotaux {
            messages: 1,
            entree,
            sortie,
            reflexion: sortie / 2,
            cache_5m,
            cache_1h,
            cache_lu,
            recherches_web: web,
        }
    }

    const MILLION: i64 = 1_000_000;

    #[test]
    fn chaque_categorie_au_prix_de_sa_colonne() {
        let c = |u: UsageTotaux| cout(FAUSSE, "m-a", PALIER_STANDARD, &u);
        // Un million de tokens : le prix par million, en millionièmes.
        assert_eq!(c(usage(MILLION, 0, 0, 0, 0, 0)), Some(1_000_000));
        assert_eq!(c(usage(0, MILLION, 0, 0, 0, 0)), Some(10_000_000));
        assert_eq!(c(usage(0, 0, MILLION, 0, 0, 0)), Some(2_000_000));
        assert_eq!(c(usage(0, 0, 0, MILLION, 0, 0)), Some(3_000_000));
        assert_eq!(c(usage(0, 0, 0, 0, MILLION, 0)), Some(500_000));
        // Le tout, avec 2 recherches web à 0,01 $ : la réflexion (50 % de la
        // sortie ici) n'est pas comptée en plus.
        assert_eq!(
            c(usage(MILLION, MILLION, MILLION, MILLION, MILLION, 2)),
            Some(1_000_000 + 10_000_000 + 2_000_000 + 3_000_000 + 500_000 + 20_000)
        );
        // Petits nombres : arrondi au millionième.
        assert_eq!(c(usage(0, 0, 0, 0, 3, 0)), Some(2)); // 1,5 -> 2
        assert_eq!(c(usage(0, 0, 0, 0, 1, 0)), Some(1)); // 0,5 -> 1
    }

    #[test]
    fn palier_long_et_repli_sur_le_standard() {
        let u = usage(MILLION, MILLION, 0, 0, MILLION, 0);
        assert_eq!(
            cout(FAUSSE, "m-a", PALIER_STANDARD, &u),
            Some(1_000_000 + 10_000_000 + 500_000)
        );
        assert_eq!(
            cout(FAUSSE, "m-a", PALIER_LONG, &u),
            Some(4_000_000 + 20_000_000 + 750_000)
        );
        // Pas de palier long : « long » = standard.
        assert_eq!(
            cout(FAUSSE, "m-c", PALIER_LONG, &u),
            cout(FAUSSE, "m-c", PALIER_STANDARD, &u)
        );
    }

    #[test]
    fn mode_rapide() {
        let u = usage(MILLION, MILLION, MILLION, MILLION, MILLION, 0);
        assert_eq!(
            cout(FAUSSE, "m-a (fast)", PALIER_STANDARD, &u),
            Some(8_000_000 + 30_000_000 + 9_000_000 + 11_000_000 + 250_000)
        );
        // Le rapide ignore le palier long.
        assert_eq!(
            cout(FAUSSE, "m-a (fast)", PALIER_LONG, &u),
            cout(FAUSSE, "m-a (fast)", PALIER_STANDARD, &u)
        );
        // Un modèle sans mode rapide : sans tarif, pas le prix standard.
        assert_eq!(cout(FAUSSE, "m-c (fast)", PALIER_STANDARD, &u), None);
    }

    #[test]
    fn recherches_web_a_un_centieme() {
        let u = usage(0, 0, 0, 0, 0, 1_000);
        assert_eq!(cout(FAUSSE, "m-c", PALIER_STANDARD, &u), Some(10_000_000));
    }

    #[test]
    fn modele_inconnu_sans_tarif() {
        let u = usage(5, 6, 7, 8, 9, 1);
        for inconnu in ["", "sonnet", "x-m-a", "m", "m-d", "<synthetic>"] {
            assert_eq!(
                cout(FAUSSE, inconnu, PALIER_STANDARD, &u),
                None,
                "{inconnu}"
            );
        }
        assert_eq!(tokens(&u), 5 + 6 + 7 + 8 + 9);
        assert_eq!(tokens(&usage(-5, 3, 0, 0, 0, 0)), 3);
    }

    #[test]
    fn le_prefixe_le_plus_specifique_et_les_ids_dates() {
        let prix = |id: &str| tarif(FAUSSE, id, PALIER_STANDARD).map(|t| t.entree);
        assert_eq!(prix("m-a"), Some(1.0));
        assert_eq!(prix("m-a-b"), Some(100.0));
        // ID daté ou « -latest » : même modèle.
        assert_eq!(prix("m-a-20251001"), Some(1.0));
        assert_eq!(prix("m-a-b-20251001"), Some(100.0));
        assert_eq!(prix("m-a-latest"), Some(1.0));
        // Un numéro de version plus long n'est pas le même modèle.
        assert_eq!(prix("m-a-1"), None);
        assert_eq!(prix("m-a-12"), None);
        assert_eq!(prix("m-ab"), None);
        assert_eq!(prix("m-a-"), None);
        // L'ordre de la table n'y change rien.
        let inversee: Vec<M> = FAUSSE.iter().rev().copied().collect();
        assert_eq!(
            tarif(&inversee, "m-a-b-20251001", PALIER_STANDARD).map(|t| t.entree),
            Some(100.0)
        );
    }

    fn ligne(modele: &str, palier: &str, u: UsageTotaux) -> UsageModele {
        UsageModele {
            modele: modele.into(),
            palier: palier.into(),
            usage: u,
        }
    }

    #[test]
    fn cout_d_un_run_sans_detail_repli_au_modele_du_run_et_au_palier_standard() {
        let u = usage(MILLION, 0, 0, 0, 0, 0);
        assert_eq!(cout_run(FAUSSE, "m-a", &u, &[]), Some(1_000_000));
        assert_eq!(cout_run(FAUSSE, "inconnu", &u, &[]), None);
    }

    #[test]
    fn cout_d_un_run_a_plusieurs_modeles_ligne_a_ligne() {
        let a = usage(MILLION, MILLION, 0, 0, 0, 0);
        let c = usage(2 * MILLION, 0, 0, MILLION, 0, 1);
        let detail = [
            ligne("m-a", PALIER_STANDARD, a),
            ligne("m-a", PALIER_LONG, a),
            ligne("m-c", PALIER_STANDARD, c),
        ];
        let attendu = (1_000_000 + 10_000_000) // m-a standard
            + (4_000_000 + 20_000_000) // m-a long
            + (1_000_000 + 500_000 + 10_000); // m-c : 2 M d'entrée, 1 M cache 1 h, 1 recherche
        // Le modèle du run n'y change rien : chaque ligne a le sien.
        for modele in ["m-a", "m-c", "inconnu"] {
            assert_eq!(
                cout_run(FAUSSE, modele, &usage(0, 0, 0, 0, 0, 0), &detail),
                Some(attendu),
                "{modele}"
            );
        }
        // Le repli sur les totaux se tromperait : tout à m-a, palier standard.
        let totaux = super::super::usage::total([&a, &a, &c]);
        assert_ne!(cout_run(FAUSSE, "m-a", &totaux, &[]), Some(attendu));
        // Une ligne sans tarif est exclue du total ; aucune ligne chiffrable : rien.
        let un_inconnu = [
            ligne("m-a", PALIER_STANDARD, a),
            ligne("x", PALIER_STANDARD, a),
        ];
        assert_eq!(cout_run(FAUSSE, "m-a", &a, &un_inconnu), Some(11_000_000));
        assert_eq!(
            cout_run(FAUSSE, "m-a", &a, &[ligne("x", PALIER_STANDARD, a)]),
            None
        );
    }

    /// Opus 5.5 et Haiku 5.5, dont le palier long coûte cinq fois plus : la
    /// vraie table, comme sur la page d'un run.
    #[test]
    fn cout_exact_opus_et_haiku_au_palier_long() {
        let detail = [
            ligne(
                "claude-opus-5-5",
                PALIER_STANDARD,
                usage(MILLION, MILLION, 0, 0, 0, 0),
            ),
            ligne(
                "claude-haiku-5-5",
                PALIER_LONG,
                usage(MILLION, MILLION, 0, 0, 0, 0),
            ),
            ligne(
                "claude-haiku-5-5",
                PALIER_STANDARD,
                usage(MILLION, MILLION, 0, 0, 0, 0),
            ),
        ];
        // Opus : 4 $ + 20 $ ; Haiku long : 0,5 $ + 2,5 $ ; Haiku standard : 0,1 $ + 0,5 $.
        let exact = 24_000_000 + 3_000_000 + 600_000;
        let totaux = super::super::usage::total(detail.iter().map(|l| &l.usage));
        assert_eq!(
            cout_run(TARIFS_MEMOIRE, "claude-opus-5-5", &totaux, &detail),
            Some(exact)
        );
        // Sans détail : 3 M d'entrée et 3 M de sortie au prix d'Opus, très au-dessus.
        assert_eq!(
            cout_run(TARIFS_MEMOIRE, "claude-opus-5-5", &totaux, &[]),
            Some(3 * 4_000_000 + 3 * 20_000_000)
        );
    }

    /// La vraie table : quelques valeurs, pour attraper une faute de recopie.
    #[test]
    fn la_vraie_table_garde_les_prix_releves() {
        let v = |id: &str, palier: &str| *tarif(TARIFS_MEMOIRE, id, palier).unwrap();
        assert_eq!(v("claude-opus-5-5", "standard").entree, 4.0);
        assert_eq!(v("claude-opus-5-5-20260101", "standard").sortie, 20.0);
        assert_eq!(v("claude-haiku-5-5", "long").sortie, 2.5);
        assert_eq!(v("claude-haiku-5-5", "standard").sortie, 0.5);
        assert_eq!(v("claude-sonnet-5-5", "standard").cache_lu, 0.1);
        assert_eq!(v("claude-sonnet-5", "standard").cache_lu, 0.2);
        assert_eq!(v("claude-haiku-4-5-20251001", "standard").entree, 1.0);
        assert_eq!(v("claude-opus-4-1-20250805", "standard").entree, 15.0);
        assert_eq!(v("claude-opus-4-20250514", "standard").sortie, 75.0);
        assert_eq!(v("claude-opus-4-6", "standard").cache_5m, 6.25);
        assert_eq!(v("claude-fable-5-2", "standard").cache_lu, 0.2);
        assert_eq!(v("claude-fable-5-1", "standard").cache_lu, 0.25);
        assert_eq!(v("claude-fable-5", "standard").cache_lu, 1.0);
        assert_eq!(v("claude-mythos-5-2", "standard").sortie, 40.0);
        // Un autre modèle que Haiku 5.5 : le palier long ne change rien.
        assert_eq!(v("claude-opus-5", "long"), v("claude-opus-5", "standard"));
        // Mode rapide.
        assert_eq!(v("claude-fable-5-2 (fast)", "standard").sortie, 80.0);
        assert_eq!(v("claude-opus-5-5 (fast)", "standard").entree, 8.0);
        assert_eq!(v("claude-opus-5 (fast)", "standard").cache_lu, 1.0);
        assert!(tarif(TARIFS_MEMOIRE, "claude-sonnet-5-5 (fast)", "standard").is_none());
        // Inconnus.
        assert!(tarif(TARIFS_MEMOIRE, "claude-sonnet-5-6", "standard").is_none());
        assert!(tarif(TARIFS_MEMOIRE, "claude-3-5-sonnet-20241022", "standard").is_none());
        // Cinq millions d'entrée d'Opus 5.5 : 20 $.
        assert_eq!(
            cout(
                TARIFS_MEMOIRE,
                "claude-opus-5-5",
                "standard",
                &usage(5 * MILLION, 0, 0, 0, 0, 0)
            ),
            Some(20_000_000)
        );
    }
}
