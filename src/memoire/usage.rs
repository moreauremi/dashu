//! L'usage de Claude dans la transcription d'un run : tokens par modèle et
//! par palier, lus dans les réponses de l'API (`type: "assistant"`).
//!
//! Une réponse de l'API est répétée sur plusieurs lignes (une par bloc de
//! contenu) avec le même `message.id` et le même usage : seule la première
//! compte. Les messages `<synthetic>` (écrits par Claude Code, pas par
//! l'API) sont ignorés. Fonctions pures : la lecture du disque est dans
//! `runs`.
//!
//! Le dépôt de la conversation principale (`POST /api/usage`, `DepotUsage`)
//! arrive déjà compté par le hook `Stop` de l'atelier, avec les mêmes règles
//! : le service le valide strictement et l'additionne (`runs::deposer_usage`),
//! il ne lit aucune transcription.

use std::collections::{BTreeMap, HashSet};

use serde::Deserialize;

use super::modele::UsageTotaux;
use super::quota::compte_valide;

/// Au-delà de cette entrée totale (entrée + cache écrit + cache lu), par
/// requête, un message est compté au palier `long`. C'est le seuil de Haiku
/// 5.5, le seul modèle à deux paliers (page des tarifs de l'API, lue le 12
/// décembre 2026) ; les autres coûtent pareil sur tout le contexte (voir
/// `config::TARIFS_MEMOIRE`).
pub const PALIER_LONG_SEUIL: i64 = 100_000;
pub const PALIER_STANDARD: &str = "standard";
pub const PALIER_LONG: &str = "long";
/// Lignes (modèle, palier) gardées par run, au plus : une transcription
/// forgée ne remplit pas l'index.
pub const CLES_MAX: usize = 32;
/// Longueur d'un nom de modèle gardé, en caractères.
const MODELE_MAX: usize = 64;

/// Agent des lignes de la conversation principale dans `usage_runs` (jamais
/// celui d'un sous-agent : `runs::verifier` le réserve). Leur chemin
/// synthétique est `principal/<AAAA-MM-JJ>/<session>`.
pub const AGENT_PRINCIPAL: &str = "principal";
/// Une valeur d'un dépôt : 2^40 au plus, comme à la lecture d'une transcription.
const VALEUR_MAX: i64 = 1 << 40;
/// Un dépôt ne remonte pas plus loin que la rétention (`RUNS_RETENTION_JOURS`).
const DEPOT_JOURS_MAX: i64 = 90;
/// Longueur d'un nom de modèle déposé : `MODELE_MAX` plus « (fast) ».
const MODELE_DEPOT_MAX: usize = MODELE_MAX + 7;
const SESSION_MAX: usize = 64;

/// L'usage d'un run : `(modèle, palier)` → compteurs.
pub type UsageRun = BTreeMap<(String, String), UsageTotaux>;

#[derive(Deserialize)]
struct Ligne {
    #[serde(rename = "type")]
    genre: Option<String>,
    message: Option<Message>,
}

#[derive(Deserialize)]
struct Message {
    id: Option<String>,
    model: Option<String>,
    usage: Option<Usage>,
}

// Les nombres sont facultatifs : un `null` ne rend pas la ligne illisible.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Usage {
    input_tokens: Option<i64>,
    output_tokens: Option<i64>,
    output_tokens_details: Option<DetailsSortie>,
    cache_creation_input_tokens: Option<i64>,
    cache_creation: Option<CacheEcrit>,
    cache_read_input_tokens: Option<i64>,
    server_tool_use: Option<OutilsServeur>,
    speed: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct DetailsSortie {
    thinking_tokens: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct CacheEcrit {
    ephemeral_5m_input_tokens: Option<i64>,
    ephemeral_1h_input_tokens: Option<i64>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct OutilsServeur {
    web_search_requests: Option<i64>,
}

/// Accumule l'usage d'une transcription, ligne à ligne.
#[derive(Default)]
pub struct Extracteur {
    vus: HashSet<String>,
    pub usage: UsageRun,
}

impl Extracteur {
    /// Une ligne brute de la transcription. Seules les lignes qui contiennent
    /// `"usage"` sont analysées ; une ligne illisible est ignorée.
    pub fn ligne(&mut self, octets: &[u8]) {
        if !octets.windows(7).any(|w| w == b"\"usage\"") {
            return;
        }
        let Ok(ligne) = serde_json::from_slice::<Ligne>(octets) else {
            return;
        };
        if ligne.genre.as_deref() != Some("assistant") {
            return;
        }
        let Some(Message {
            id: Some(id),
            model: Some(modele),
            usage: Some(u),
        }) = ligne.message
        else {
            return;
        };
        if modele == "<synthetic>" || self.vus.contains(&id) {
            return;
        }
        let mut modele: String = modele.chars().take(MODELE_MAX).collect();
        if u.speed.as_deref() == Some("fast") {
            modele.push_str(" (fast)");
        }
        // Borné : une valeur forgée ne fait pas déborder les sommes.
        let n = |v: Option<i64>| v.unwrap_or(0).clamp(0, 1 << 40);
        let (entree, cache_ecrit, cache_lu) = (
            n(u.input_tokens),
            n(u.cache_creation_input_tokens),
            n(u.cache_read_input_tokens),
        );
        let palier = if entree + cache_ecrit + cache_lu > PALIER_LONG_SEUIL {
            PALIER_LONG
        } else {
            PALIER_STANDARD
        };
        let cle = (modele, palier.to_string());
        if !self.usage.contains_key(&cle) && self.usage.len() >= CLES_MAX {
            return;
        }
        self.vus.insert(id);
        // Sans le détail, tout le cache écrit compte pour 5 minutes.
        let (cache_5m, cache_1h) = match u.cache_creation {
            Some(c) => (
                n(c.ephemeral_5m_input_tokens),
                n(c.ephemeral_1h_input_tokens),
            ),
            None => (cache_ecrit, 0),
        };
        let t = self.usage.entry(cle).or_default();
        t.messages += 1;
        t.entree += entree;
        t.sortie += n(u.output_tokens);
        t.reflexion += n(u.output_tokens_details.and_then(|d| d.thinking_tokens));
        t.cache_5m += cache_5m;
        t.cache_1h += cache_1h;
        t.cache_lu += cache_lu;
        t.recherches_web += n(u.server_tool_use.and_then(|s| s.web_search_requests));
    }
}

/// Le dépôt de la conversation principale : `POST /api/usage`. Des nombres et
/// des étiquettes, jamais de texte de la conversation ; tout champ inconnu,
/// manquant ou d'un autre type est refusé.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DepotUsage {
    pub compte: String,
    /// L'identifiant de la session de Claude Code (lettres, chiffres, `-`, `_`).
    pub session: String,
    pub lignes: Vec<LigneDepot>,
    /// Secondes Unix du premier et du dernier message compté, le même jour UTC.
    pub debut: i64,
    pub fin: i64,
}

/// Une ligne (modèle, palier) d'un dépôt, comme `UsageTotaux` plus ses étiquettes.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LigneDepot {
    pub modele: String,
    pub palier: String,
    pub messages: i64,
    pub entree: i64,
    pub sortie: i64,
    pub reflexion: i64,
    pub cache_5m: i64,
    pub cache_1h: i64,
    pub cache_lu: i64,
    pub recherches_web: i64,
}

impl DepotUsage {
    /// Le chemin synthétique de la session pour ce jour (UTC) :
    /// `principal/<AAAA-MM-JJ>/<session>`. À appeler après `valider`.
    /// raccourci : le jour du chemin reste UTC (le hook range par jour UTC et
    /// `valider` refuse un dépôt à cheval sur deux jours UTC : passer à Paris
    /// ferait refuser ceux d'un ancien hook) ; l'historique compte la ligne au
    /// jour de Paris de son `debut`, le premier dépôt de la session ce jour
    /// UTC, donc 1 h ou 2 h au plus de décalage ; à refaire si le hook range
    /// un jour par Paris.
    pub fn chemin(&self) -> String {
        let jour = chrono::DateTime::from_timestamp(self.debut, 0).unwrap_or_default();
        format!(
            "{AGENT_PRINCIPAL}/{}/{}",
            jour.format("%Y-%m-%d"),
            self.session
        )
    }

    /// Refuse un dépôt hors des bornes, avec un message qui dit quoi corriger.
    /// Le compte permis (`MEMOIRE_COMPTES`) se vérifie à part.
    pub fn valider(&self, now: i64) -> Result<(), String> {
        if !compte_valide(&self.compte) {
            return Err("compte invalide : une étiquette (minuscules sans accent, chiffres et -, 24 caractères au plus)".into());
        }
        if !(1..=SESSION_MAX).contains(&self.session.len())
            || !self
                .session
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(format!(
                "session invalide : lettres, chiffres, - et _, {SESSION_MAX} caractères au plus"
            ));
        }
        if self.lignes.is_empty() || self.lignes.len() > CLES_MAX {
            return Err(format!("lignes : entre 1 et {CLES_MAX} attendues"));
        }
        let borne = |v: i64, min: i64| (min..=VALEUR_MAX).contains(&v);
        for l in &self.lignes {
            let modele_ok = (1..=MODELE_DEPOT_MAX).contains(&l.modele.chars().count())
                && l.modele
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b" ._:/()-".contains(&b));
            if !modele_ok {
                return Err(
                    "modèle invalide : un nom court (lettres, chiffres, . _ : / ( ) - et espace)"
                        .into(),
                );
            }
            if l.palier != PALIER_STANDARD && l.palier != PALIER_LONG {
                return Err("palier invalide : standard ou long".into());
            }
            let nombres_ok = borne(l.messages, 1)
                && [
                    l.entree,
                    l.sortie,
                    l.reflexion,
                    l.cache_5m,
                    l.cache_1h,
                    l.cache_lu,
                    l.recherches_web,
                ]
                .into_iter()
                .all(|v| borne(v, 0));
            if !nombres_ok {
                return Err(format!(
                    "nombres invalides : des entiers de 0 à {VALEUR_MAX} (messages : 1 au moins)"
                ));
            }
        }
        let jour = |t: i64| t.div_euclid(86_400);
        if self.debut > self.fin || jour(self.debut) != jour(self.fin) {
            return Err("debut et fin : secondes Unix, debut avant fin, le même jour UTC".into());
        }
        if self.debut < now - DEPOT_JOURS_MAX * 86_400 || self.fin > now + 86_400 {
            return Err(format!(
                "dates hors bornes : {DEPOT_JOURS_MAX} jours en arrière, un jour en avant au plus"
            ));
        }
        Ok(())
    }
}

/// La somme de toutes les lignes d'un usage.
pub fn total<'a>(lignes: impl IntoIterator<Item = &'a UsageTotaux>) -> UsageTotaux {
    lignes.into_iter().fold(UsageTotaux::default(), |mut a, t| {
        a.messages += t.messages;
        a.entree += t.entree;
        a.sortie += t.sortie;
        a.reflexion += t.reflexion;
        a.cache_5m += t.cache_5m;
        a.cache_1h += t.cache_1h;
        a.cache_lu += t.cache_lu;
        a.recherches_web += t.recherches_web;
        a
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ligne(id: &str, model: &str, usage: serde_json::Value) -> Vec<u8> {
        json!({"type":"assistant","message":{"id":id,"model":model,"role":"assistant",
            "content":[{"type":"text","text":"x"}],"usage":usage}})
        .to_string()
        .into_bytes()
    }

    fn extraire(lignes: &[Vec<u8>]) -> UsageRun {
        let mut e = Extracteur::default();
        for l in lignes {
            e.ligne(l);
        }
        e.usage
    }

    fn cle(m: &str, p: &str) -> (String, String) {
        (m.to_string(), p.to_string())
    }

    #[test]
    fn dedoublonne_par_identifiant_et_ignore_synthetic() {
        let u = json!({"input_tokens":10,"output_tokens":5});
        let usage = extraire(&[
            ligne("m1", "claude-opus", u.clone()),
            ligne("m1", "claude-opus", u.clone()),
            ligne("m2", "claude-opus", u.clone()),
            ligne("m3", "<synthetic>", u.clone()),
        ]);
        assert_eq!(usage.len(), 1);
        let t = usage[&cle("claude-opus", "standard")];
        assert_eq!((t.messages, t.entree, t.sortie), (2, 20, 10));
    }

    #[test]
    fn cache_5_minutes_1_heure_et_repli() {
        let usage = extraire(&[
            ligne(
                "a",
                "m",
                json!({"cache_creation_input_tokens":300,"cache_read_input_tokens":7,
                    "cache_creation":{"ephemeral_5m_input_tokens":100,"ephemeral_1h_input_tokens":200}}),
            ),
            // Sans détail : tout en 5 minutes.
            ligne("b", "m", json!({"cache_creation_input_tokens":50})),
        ]);
        let t = usage[&cle("m", "standard")];
        assert_eq!((t.cache_5m, t.cache_1h, t.cache_lu), (150, 200, 7));
    }

    #[test]
    fn reflexion_recherches_et_mode_rapide() {
        let usage = extraire(&[
            ligne(
                "a",
                "m",
                json!({"output_tokens":100,"output_tokens_details":{"thinking_tokens":60},
                    "server_tool_use":{"web_search_requests":2}}),
            ),
            ligne(
                "b",
                "m",
                json!({"output_tokens":1,"speed":"fast","input_tokens":null}),
            ),
        ]);
        let t = usage[&cle("m", "standard")];
        assert_eq!((t.sortie, t.reflexion, t.recherches_web), (100, 60, 2));
        assert_eq!(usage[&cle("m (fast)", "standard")].sortie, 1);
    }

    #[test]
    fn palier_selon_l_entree_totale() {
        let usage = extraire(&[
            ligne(
                "a",
                "m",
                json!({"input_tokens":1,"cache_read_input_tokens":PALIER_LONG_SEUIL - 1}),
            ),
            ligne(
                "b",
                "m",
                json!({"input_tokens":1,"cache_creation_input_tokens":1,"cache_read_input_tokens":PALIER_LONG_SEUIL - 1}),
            ),
        ]);
        assert_eq!(usage[&cle("m", "standard")].messages, 1);
        assert_eq!(usage[&cle("m", "long")].messages, 1);
    }

    #[test]
    fn lignes_ignorees() {
        let usage = extraire(&[
            b"{\"usage\": pas du json".to_vec(),
            json!({"type":"user","message":{"id":"u","model":"m","usage":{"input_tokens":1}}})
                .to_string()
                .into_bytes(),
            // Sans identifiant.
            json!({"type":"assistant","message":{"model":"m","usage":{"input_tokens":1}}})
                .to_string()
                .into_bytes(),
            // Sans « usage » : pas même analysée.
            json!({"type":"assistant","message":{"id":"x","model":"m"}})
                .to_string()
                .into_bytes(),
        ]);
        assert!(usage.is_empty());
    }

    const NOW: i64 = 1_797_076_800; // 12 décembre 2026, 12 h UTC

    fn depot() -> serde_json::Value {
        json!({"compte":"compte1","session":"abc-123_DEF","debut":NOW - 60,"fin":NOW - 30,
            "lignes":[{"modele":"claude-opus-5-5","palier":"standard","messages":2,"entree":10,
                "sortie":5,"reflexion":1,"cache_5m":3,"cache_1h":4,"cache_lu":7,"recherches_web":0}]})
    }

    fn verdict(v: serde_json::Value) -> Result<(), String> {
        serde_json::from_value::<DepotUsage>(v)
            .map_err(|e| format!("illisible : {e}"))?
            .valider(NOW)
    }

    /// Chaque changement d'un champ du dépôt valable le fait refuser.
    #[test]
    fn le_depot_valable_passe_et_chaque_champ_invalide_est_refuse() {
        assert_eq!(verdict(depot()), Ok(()));
        let ligne = |champ: &str, v: serde_json::Value| {
            let mut d = depot();
            d["lignes"][0][champ] = v;
            d
        };
        let racine = |champ: &str, v: serde_json::Value| {
            let mut d = depot();
            d[champ] = v;
            d
        };
        let refuses = [
            racine("compte", json!("École")),
            racine("compte", json!("a@b.fr")),
            racine("compte", json!("")),
            racine("compte", json!("x".repeat(25))),
            racine("session", json!("")),
            racine("session", json!("a/b")),
            racine("session", json!("..")),
            racine("session", json!("é")),
            racine("session", json!("s".repeat(65))),
            racine("lignes", json!([])),
            racine(
                "lignes",
                json!(vec![depot()["lignes"][0].clone(); CLES_MAX + 1]),
            ),
            racine("debut", json!(NOW - 20)),     // après la fin
            racine("debut", json!(NOW - 86_400)), // pas le même jour UTC que la fin
            racine("debut", json!(NOW - 91 * 86_400)),
            racine("fin", json!(NOW + 2 * 86_400)),
            racine("debut", json!("1")),
            racine("fin", json!(1.5)),
            ligne("modele", json!("")),
            ligne("modele", json!("m".repeat(MODELE_DEPOT_MAX + 1))),
            ligne("modele", json!("claude\nopus")),
            ligne("modele", json!("<synthetic>")),
            ligne("palier", json!("moyen")),
            ligne("messages", json!(0)),
            ligne("messages", json!(-1)),
            ligne("entree", json!(-1)),
            ligne("sortie", json!(VALEUR_MAX + 1)),
            ligne("reflexion", json!("3")),
            ligne("cache_5m", json!(null)),
            ligne("cache_1h", json!(1.5)),
            ligne("cache_lu", json!(true)),
            ligne("recherches_web", json!(-5)),
        ];
        for d in refuses {
            assert!(verdict(d.clone()).is_err(), "devrait être refusé : {d}");
        }
        // Un champ en trop (du texte de la conversation, par exemple) ou en moins.
        let mut en_trop = depot();
        en_trop["texte"] = json!("bonjour");
        assert!(verdict(en_trop).unwrap_err().contains("illisible"));
        let mut ligne_en_trop = depot();
        ligne_en_trop["lignes"][0]["texte"] = json!("bonjour");
        assert!(verdict(ligne_en_trop).is_err());
        let mut manque = depot();
        manque["lignes"][0]
            .as_object_mut()
            .unwrap()
            .remove("cache_lu");
        assert!(verdict(manque).is_err());
        // Les bornes elles-mêmes passent ; le mode rapide s'écrit « (fast) ».
        let mut limite = depot();
        limite["lignes"][0]["entree"] = json!(VALEUR_MAX);
        limite["lignes"][0]["modele"] = json!(format!("{} (fast)", "m".repeat(MODELE_MAX)));
        assert_eq!(verdict(limite), Ok(()));
        assert_eq!(
            serde_json::from_value::<DepotUsage>(depot())
                .unwrap()
                .chemin(),
            "principal/2026-12-12/abc-123_DEF"
        );
    }

    #[test]
    fn cles_plafonnees_et_total() {
        let lignes: Vec<_> = (0..CLES_MAX + 5)
            .map(|i| {
                ligne(
                    &format!("id{i}"),
                    &format!("m{i}"),
                    json!({"input_tokens":1}),
                )
            })
            .collect();
        let usage = extraire(&lignes);
        assert_eq!(usage.len(), CLES_MAX);
        assert_eq!(total(usage.values()).entree, CLES_MAX as i64);
    }
}
