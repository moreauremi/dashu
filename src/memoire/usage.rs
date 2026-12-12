//! L'usage de Claude dans la transcription d'un run : tokens par modèle et
//! par palier, lus dans les réponses de l'API (`type: "assistant"`).
//!
//! Une réponse de l'API est répétée sur plusieurs lignes (une par bloc de
//! contenu) avec le même `message.id` et le même usage : seule la première
//! compte. Les messages `<synthetic>` (écrits par Claude Code, pas par
//! l'API) sont ignorés. Fonctions pures : la lecture du disque est dans
//! `runs`.

use std::collections::{BTreeMap, HashSet};

use serde::Deserialize;

use super::modele::UsageTotaux;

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
