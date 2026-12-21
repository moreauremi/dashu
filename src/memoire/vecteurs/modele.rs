//! Le modèle multilingual-e5-small (384 dimensions, licence MIT), exécuté
//! sur le processeur par candle.
//!
//! Les poids ne sont pas dans le binaire : trois fichiers de Hugging Face,
//! tels quels (`config.json`, `tokenizer.json`, `model.safetensors` en f32),
//! dans un dossier. Leurs SHA-256 sont figés dans `modele.sha256` ; un
//! fichier qui ne correspond pas est refusé avant d'être lu par candle ou
//! tokenizers. Les petits fichiers sont chargés depuis les octets vérifiés ;
//! les poids sont hachés puis projetés en mémoire (mmap), pour ne pas
//! doubler les 470 Mo en mémoire au chargement.
//!
//! L'encodeur (BERT ou XLM-RoBERTa, selon `model_type`) est adapté de
//! candle-transformers, `src/models/bert.rs` (Copyright Hugging Face,
//! licence MIT OR Apache-2.0) : plongements, couches d'attention, moyenne
//! sur le masque, normalisation L2. E5 attend un préfixe : `query: ` pour
//! une question, `passage: ` pour un texte indexé ; c'est à l'appelant de
//! le mettre.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, bail};
use candle_core::safetensors::MmapedSafetensors;
use candle_core::{DType, Device, Module, Tensor};
use candle_nn::{Embedding, LayerNorm, Linear, VarBuilder};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokenizers::Tokenizer;

use super::Encodeur;

/// Les empreintes attendues, au format de `sha256sum`.
pub const EMPREINTES: &str = include_str!("modele.sha256");

/// Les fichiers du dossier du modèle, tous vérifiés.
pub const FICHIERS: [&str; 3] = ["config.json", "tokenizer.json", "model.safetensors"];

/// Les empreintes de `texte` (`<sha256>  <fichier>` par ligne, `#` pour un
/// commentaire). Une empreinte absente ou mal formée (`TODO`) est une
/// erreur : sans elle, aucun modèle n'est accepté.
fn empreintes(texte: &str) -> anyhow::Result<HashMap<&str, &str>> {
    let lues: HashMap<&str, &str> = texte
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut mots = l.split_whitespace();
            let hash = mots.next()?;
            Some((mots.next()?, hash))
        })
        .collect();
    for nom in FICHIERS {
        match lues.get(nom) {
            Some(h) if h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()) => {}
            _ => bail!("empreinte SHA-256 de {nom} absente ou non renseignée dans modele.sha256"),
        }
    }
    Ok(lues)
}

fn hex(octets: &[u8]) -> String {
    format!("{:x}", Sha256::digest(octets))
}

fn controler(nom: &str, octets: &[u8], attendues: &HashMap<&str, &str>) -> anyhow::Result<()> {
    let lue = hex(octets);
    if !lue.eq_ignore_ascii_case(attendues[nom]) {
        bail!(
            "{nom} : SHA-256 {lue}, attendu {} ; fichier refusé",
            attendues[nom]
        );
    }
    Ok(())
}

/// Vérifie les trois fichiers de `dossier` contre `attendues` (texte au
/// format de `modele.sha256`) ; rend une ligne par fichier.
pub fn verifier(dossier: &Path, attendues: &str) -> anyhow::Result<Vec<String>> {
    let attendues = empreintes(attendues)?;
    FICHIERS
        .iter()
        .map(|nom| {
            let mut fichier = std::fs::File::open(dossier.join(nom))
                .with_context(|| format!("{nom} introuvable dans {}", dossier.display()))?;
            let mut hasher = Sha256::new();
            std::io::copy(&mut fichier, &mut hasher)?;
            let lue = format!("{:x}", hasher.finalize());
            if !lue.eq_ignore_ascii_case(attendues[nom]) {
                bail!("{nom} : SHA-256 {lue}, attendu {}", attendues[nom]);
            }
            Ok(format!("ok  {nom}  {lue}"))
        })
        .collect()
}

/// Ce que l'encodeur lit de `config.json` (champs de transformers).
#[derive(Deserialize)]
struct Config {
    model_type: String,
    vocab_size: usize,
    hidden_size: usize,
    num_hidden_layers: usize,
    num_attention_heads: usize,
    intermediate_size: usize,
    max_position_embeddings: usize,
    #[serde(default = "un")]
    type_vocab_size: usize,
    layer_norm_eps: f64,
    pad_token_id: u32,
    hidden_act: String,
}

fn un() -> usize {
    1
}

struct Couche {
    requete: Linear,
    cle: Linear,
    valeur: Linear,
    sortie_attention: Linear,
    norme_attention: LayerNorm,
    intermediaire: Linear,
    sortie: Linear,
    norme_sortie: LayerNorm,
}

/// Les plongements de mots : le plus gros tenseur du modèle (384 Mo en f32),
/// laissé dans le fichier projeté en mémoire. Seules les lignes des jetons
/// demandés sont lues, et le noyau peut reprendre les pages ; candle, lui,
/// copierait les 384 Mo en mémoire anonyme.
struct Mots {
    poids: MmapedSafetensors,
    nom: String,
    dims: usize,
}

impl Mots {
    fn new(chemin: &Path, nom: String, vocab: usize, dims: usize) -> anyhow::Result<Self> {
        // SAFETY : fichier vérifié par `charger_avec`, jamais modifié par le service ; jamais de réécriture en place, seulement un rename (deploy/memoire/memoire-modele).
        let poids = unsafe { MmapedSafetensors::new(chemin)? };
        let octets = poids.get(&nom)?.data().len();
        if octets != vocab * dims * 4 {
            bail!(
                "{nom} : {octets} octets, attendu {} (f32, {vocab} x {dims})",
                vocab * dims * 4
            );
        }
        Ok(Self { poids, nom, dims })
    }

    /// Comme `Embedding::forward` : `ids` (u32) donne `ids.dims() + [dims]`.
    fn forward(&self, ids: &Tensor) -> candle_core::Result<Tensor> {
        let mut forme = ids.dims().to_vec();
        let ids = ids.flatten_all()?.to_vec1::<u32>()?;
        let vue = self.poids.get(&self.nom)?;
        let octets = vue.data();
        let ligne = self.dims * 4;
        let mut sortie = Vec::with_capacity(ids.len() * self.dims);
        for id in ids {
            let debut = id as usize * ligne;
            let bloc = octets.get(debut..debut + ligne).ok_or_else(|| {
                candle_core::Error::Msg(format!("jeton {id} hors du vocabulaire"))
            })?;
            sortie.extend(
                bloc.as_chunks::<4>()
                    .0
                    .iter()
                    .map(|o| f32::from_le_bytes(*o)),
            );
        }
        forme.extend([self.dims]);
        Tensor::from_vec(sortie, forme, &Device::Cpu)
    }
}

/// multilingual-e5-small chargé, prêt à encoder.
pub struct E5 {
    tokenizer: Tokenizer,
    mots: Mots,
    positions: Embedding,
    types: Embedding,
    norme: LayerNorm,
    couches: Vec<Couche>,
    tetes: usize,
    /// Première position : 0 pour BERT, `pad_token_id + 1` pour XLM-R.
    decalage: u32,
    longueur_max: usize,
    pad: u32,
}

impl E5 {
    /// Charge le modèle de `dossier`, vérifié contre les empreintes figées.
    pub fn charger(dossier: &Path) -> anyhow::Result<Self> {
        Self::charger_avec(dossier, EMPREINTES)
    }

    /// Comme `charger`, avec d'autres empreintes (tests du module).
    fn charger_avec(dossier: &Path, attendues: &str) -> anyhow::Result<Self> {
        let attendues = empreintes(attendues)?;
        let lire = |nom: &str| {
            std::fs::read(dossier.join(nom))
                .with_context(|| format!("{nom} introuvable dans {}", dossier.display()))
        };
        let config = lire("config.json")?;
        controler("config.json", &config, &attendues)?;
        let tokenizer = lire("tokenizer.json")?;
        controler("tokenizer.json", &tokenizer, &attendues)?;
        // Les poids (470 Mo) ne sont pas lus en entier dans un Vec : hachés
        // au fil du fichier, puis projetés en mémoire (mmap). Sans cela, le
        // pic serait le double (le Vec, puis les tenseurs).
        // raccourci : le fichier pourrait changer entre la vérification et la
        // projection ; le dossier du modèle est à root, en lecture seule pour
        // le service.
        let chemin = dossier.join("model.safetensors");
        let mut fichier = std::fs::File::open(&chemin)
            .with_context(|| format!("model.safetensors introuvable dans {}", dossier.display()))?;
        let mut hasher = Sha256::new();
        std::io::copy(&mut fichier, &mut hasher)?;
        let lue = format!("{:x}", hasher.finalize());
        if !lue.eq_ignore_ascii_case(attendues["model.safetensors"]) {
            bail!(
                "model.safetensors : SHA-256 {lue}, attendu {} ; fichier refusé",
                attendues["model.safetensors"]
            );
        }

        let config: Config = serde_json::from_slice(&config).context("config.json illisible")?;
        let mut tokenizer = Tokenizer::from_bytes(&tokenizer)
            .map_err(|e| anyhow::anyhow!("tokenizer.json illisible : {e}"))?;
        // Découpe et remplissage faits ici, pour tout le lot.
        tokenizer.with_padding(None);
        tokenizer
            .with_truncation(None)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        Self::construire(
            config,
            tokenizer,
            &chemin,
            // SAFETY : fichier vérifié ci-dessus, jamais modifié par le service.
            unsafe { VarBuilder::from_mmaped_safetensors(&[&chemin], DType::F32, &Device::Cpu)? },
        )
    }

    fn construire(
        c: Config,
        tokenizer: Tokenizer,
        chemin: &Path,
        vb: VarBuilder,
    ) -> anyhow::Result<Self> {
        let decalage = match c.model_type.as_str() {
            "bert" => 0,
            "xlm-roberta" => c.pad_token_id + 1,
            autre => bail!("model_type « {autre} » non pris en charge (bert, xlm-roberta)"),
        };
        if c.hidden_act != "gelu" {
            bail!("hidden_act « {} » non pris en charge (gelu)", c.hidden_act);
        }
        if c.num_attention_heads == 0 || !c.hidden_size.is_multiple_of(c.num_attention_heads) {
            bail!("hidden_size n'est pas un multiple de num_attention_heads");
        }
        let longueur_max = c.max_position_embeddings.saturating_sub(decalage as usize);
        if longueur_max < 2 {
            bail!("max_position_embeddings trop petit");
        }
        // Les poids d'un BertModel n'ont pas de préfixe ; ceux d'un modèle
        // à tête de tâche, si.
        let (prefixe, vb) = ["", "bert", "roberta"]
            .into_iter()
            .map(|p| (p, if p.is_empty() { vb.clone() } else { vb.pp(p) }))
            .find(|(_, vb)| vb.contains_tensor("embeddings.word_embeddings.weight"))
            .context("model.safetensors : embeddings.word_embeddings.weight absent")?;
        let nom_mots = if prefixe.is_empty() {
            "embeddings.word_embeddings.weight".to_string()
        } else {
            format!("{prefixe}.embeddings.word_embeddings.weight")
        };
        let h = c.hidden_size;
        let ln = |vb: VarBuilder| candle_nn::layer_norm(h, c.layer_norm_eps, vb);
        let e = vb.pp("embeddings");
        let couches = (0..c.num_hidden_layers)
            .map(|i| {
                let l = vb.pp(format!("encoder.layer.{i}"));
                let a = l.pp("attention");
                Ok(Couche {
                    requete: candle_nn::linear(h, h, a.pp("self.query"))?,
                    cle: candle_nn::linear(h, h, a.pp("self.key"))?,
                    valeur: candle_nn::linear(h, h, a.pp("self.value"))?,
                    sortie_attention: candle_nn::linear(h, h, a.pp("output.dense"))?,
                    norme_attention: ln(a.pp("output.LayerNorm"))?,
                    intermediaire: candle_nn::linear(
                        h,
                        c.intermediate_size,
                        l.pp("intermediate.dense"),
                    )?,
                    sortie: candle_nn::linear(c.intermediate_size, h, l.pp("output.dense"))?,
                    norme_sortie: ln(l.pp("output.LayerNorm"))?,
                })
            })
            .collect::<candle_core::Result<_>>()?;
        Ok(Self {
            tokenizer,
            mots: Mots::new(chemin, nom_mots, c.vocab_size, h)?,
            positions: candle_nn::embedding(
                c.max_position_embeddings,
                h,
                e.pp("position_embeddings"),
            )?,
            types: candle_nn::embedding(c.type_vocab_size, h, e.pp("token_type_embeddings"))?,
            norme: ln(e.pp("LayerNorm"))?,
            couches,
            tetes: c.num_attention_heads,
            decalage,
            longueur_max,
            pad: c.pad_token_id,
        })
    }

    /// Les jetons de `texte`, coupés à la longueur du modèle (le dernier,
    /// `</s>`, est gardé).
    fn jetons(&self, texte: &str) -> anyhow::Result<Vec<u32>> {
        let mut ids = self
            .tokenizer
            .encode(texte, true)
            .map_err(|e| anyhow::anyhow!("découpage en jetons : {e}"))?
            .get_ids()
            .to_vec();
        let Some(&dernier) = ids.last() else {
            bail!("texte vide après découpage en jetons");
        };
        if ids.len() > self.longueur_max {
            ids.truncate(self.longueur_max);
            ids[self.longueur_max - 1] = dernier;
        }
        Ok(ids)
    }
}

impl Encodeur for E5 {
    fn encoder(&self, textes: &[&str]) -> anyhow::Result<Vec<Vec<f32>>> {
        if textes.is_empty() {
            return Ok(Vec::new());
        }
        let jetons = textes
            .iter()
            .map(|t| self.jetons(t))
            .collect::<anyhow::Result<Vec<_>>>()?;
        let (b, n) = (jetons.len(), jetons.iter().map(Vec::len).max().unwrap_or(0));
        let mut ids = Vec::with_capacity(b * n);
        let mut masque = Vec::with_capacity(b * n);
        for j in &jetons {
            ids.extend(j.iter().copied().chain(std::iter::repeat(self.pad)).take(n));
            masque.extend((0..n).map(|i| if i < j.len() { 1f32 } else { 0. }));
        }
        let dev = &Device::Cpu;
        let ids = Tensor::from_vec(ids, (b, n), dev)?;
        let masque = Tensor::from_vec(masque, (b, n), dev)?;
        let positions = Tensor::arange(self.decalage, self.decalage + n as u32, dev)?
            .unsqueeze(0)?
            .broadcast_as((b, n))?;

        let mut x = self
            .mots
            .forward(&ids)?
            .add(&self.positions.forward(&positions)?)?
            .add(&self.types.forward(&ids.zeros_like()?)?)?;
        x = self.norme.forward(&x)?;

        // 0 sur un vrai jeton, -1e9 sur le remplissage : softmax l'ignore.
        let biais = masque.affine(1e9, -1e9)?.reshape((b, 1, 1, n))?;
        let h = x.dim(2)?;
        let d = h / self.tetes;
        let echelle = 1.0 / (d as f64).sqrt();
        let tetes = |t: Tensor| -> candle_core::Result<Tensor> {
            t.reshape((b, n, self.tetes, d))?
                .transpose(1, 2)?
                .contiguous()
        };
        for c in &self.couches {
            let q = tetes(c.requete.forward(&x)?)?;
            let k = tetes(c.cle.forward(&x)?)?;
            let v = tetes(c.valeur.forward(&x)?)?;
            let scores = (q.matmul(&k.t()?)? * echelle)?.broadcast_add(&biais)?;
            let contexte = candle_nn::ops::softmax_last_dim(&scores)?
                .matmul(&v)?
                .transpose(1, 2)?
                .reshape((b, n, h))?;
            let a = c
                .norme_attention
                .forward(&c.sortie_attention.forward(&contexte)?.add(&x)?)?;
            let i = c.intermediaire.forward(&a)?.gelu_erf()?;
            x = c.norme_sortie.forward(&c.sortie.forward(&i)?.add(&a)?)?;
        }

        // Moyenne sur les vrais jetons, puis norme 1.
        let somme = x.broadcast_mul(&masque.unsqueeze(2)?)?.sum(1)?;
        let moyenne = somme.broadcast_div(&masque.sum_keepdim(1)?)?;
        let norme = moyenne.sqr()?.sum_keepdim(1)?.sqrt()?;
        Ok(moyenne.broadcast_div(&norme)?.to_vec2()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memoire::vecteurs::cosinus;
    use std::path::PathBuf;

    const MOTS: [&str; 12] = [
        "▁le",
        "▁chat",
        "▁dort",
        "▁sur",
        "▁la",
        "▁table",
        "▁un",
        "▁chien",
        "▁mange",
        "▁vite",
        "▁très",
        "▁souvent",
    ];

    /// Un XLM-R minuscule à poids aléatoires (2 couches, 32 dimensions) et
    /// son tokenizer Unigram, comme celui d'E5 ; rend le dossier et ses
    /// empreintes.
    fn petit_modele(model_type: &str) -> (PathBuf, String) {
        let n: u64 = rand::random();
        let dir = std::env::temp_dir().join(format!("memoire-vecteurs-{n:016x}"));
        std::fs::create_dir_all(&dir).unwrap();

        let mut vocab = vec![
            serde_json::json!(["<s>", 0.0]),
            serde_json::json!(["<pad>", 0.0]),
            serde_json::json!(["</s>", 0.0]),
            serde_json::json!(["<unk>", 0.0]),
            serde_json::json!(["▁", -5.0]),
        ];
        vocab.extend(MOTS.iter().map(|m| serde_json::json!([m, -1.0])));
        vocab.extend(('a'..='z').map(|c| serde_json::json!([c.to_string(), -8.0])));
        let taille_vocab = vocab.len();
        let special = |t: &str, id: u32| {
            serde_json::json!({"id": t, "content": t, "single_word": false, "lstrip": false,
                "rstrip": false, "normalized": false, "special": true, "ids": [id], "tokens": [t]})
        };
        let tokenizer = serde_json::json!({
            "version": "1.0",
            "truncation": null,
            "padding": null,
            "added_tokens": [],
            "normalizer": null,
            "pre_tokenizer": {"type": "Metaspace", "replacement": "▁",
                "prepend_scheme": "always", "split": true},
            "post_processor": {"type": "TemplateProcessing",
                "single": [{"SpecialToken": {"id": "<s>", "type_id": 0}},
                           {"Sequence": {"id": "A", "type_id": 0}},
                           {"SpecialToken": {"id": "</s>", "type_id": 0}}],
                "pair": [{"Sequence": {"id": "A", "type_id": 0}},
                         {"Sequence": {"id": "B", "type_id": 0}}],
                "special_tokens": {"<s>": special("<s>", 0), "</s>": special("</s>", 2)}},
            "decoder": null,
            "model": {"type": "Unigram", "unk_id": 3, "vocab": vocab, "byte_fallback": false}
        });
        let config = serde_json::json!({
            "model_type": model_type, "vocab_size": taille_vocab, "hidden_size": 32,
            "num_hidden_layers": 2, "num_attention_heads": 4, "intermediate_size": 64,
            "max_position_embeddings": 20, "type_vocab_size": 1, "layer_norm_eps": 1e-5,
            "pad_token_id": 1, "hidden_act": "gelu"
        });

        let dev = &Device::Cpu;
        let mut poids = HashMap::new();
        let mut alea = |nom: String, forme: &[usize]| {
            let t = Tensor::randn(0f32, 0.5, forme, dev).unwrap();
            poids.insert(nom, t);
        };
        alea(
            "embeddings.word_embeddings.weight".into(),
            &[taille_vocab, 32],
        );
        alea("embeddings.position_embeddings.weight".into(), &[20, 32]);
        alea("embeddings.token_type_embeddings.weight".into(), &[1, 32]);
        let mut lineaire = |nom: String, sortie: usize, entree: usize| {
            alea(format!("{nom}.weight"), &[sortie, entree]);
            alea(format!("{nom}.bias"), &[sortie]);
        };
        for i in 0..2 {
            let l = format!("encoder.layer.{i}");
            for p in ["query", "key", "value"] {
                lineaire(format!("{l}.attention.self.{p}"), 32, 32);
            }
            lineaire(format!("{l}.attention.output.dense"), 32, 32);
            lineaire(format!("{l}.intermediate.dense"), 64, 32);
            lineaire(format!("{l}.output.dense"), 32, 64);
        }
        let mut normes = vec!["embeddings.LayerNorm".to_string()];
        for i in 0..2 {
            normes.push(format!("encoder.layer.{i}.attention.output.LayerNorm"));
            normes.push(format!("encoder.layer.{i}.output.LayerNorm"));
        }
        for nom in normes {
            poids.insert(
                format!("{nom}.weight"),
                Tensor::ones(32, DType::F32, dev).unwrap(),
            );
            poids.insert(
                format!("{nom}.bias"),
                Tensor::zeros(32, DType::F32, dev).unwrap(),
            );
        }

        std::fs::write(dir.join("config.json"), config.to_string()).unwrap();
        std::fs::write(dir.join("tokenizer.json"), tokenizer.to_string()).unwrap();
        candle_core::safetensors::save(&poids, dir.join("model.safetensors")).unwrap();
        let empreintes = FICHIERS
            .iter()
            .map(|f| format!("{}  {f}\n", hex(&std::fs::read(dir.join(f)).unwrap())))
            .collect();
        (dir, empreintes)
    }

    #[test]
    fn encode_forme_norme_determinisme_et_lot() {
        let (dir, empreintes) = petit_modele("xlm-roberta");
        assert_eq!(verifier(&dir, &empreintes).unwrap().len(), 3);
        let e5 = E5::charger_avec(&dir, &empreintes).unwrap();
        assert_eq!(e5.decalage, 2);

        let seul = e5.encoder(&["le chat dort"]).unwrap();
        assert_eq!(seul.len(), 1);
        assert_eq!(seul[0].len(), 32);
        assert!((cosinus(&seul[0], &seul[0]) - 1.0).abs() < 1e-5);
        assert_eq!(e5.encoder(&["le chat dort"]).unwrap(), seul);

        // En lot avec un texte plus long : le remplissage ne change rien.
        let lot = e5
            .encoder(&["un chien mange très vite sur la table", "le chat dort"])
            .unwrap();
        assert_eq!(lot.len(), 2);
        for (a, b) in lot[1].iter().zip(&seul[0]) {
            assert!((a - b).abs() < 1e-5, "{a} contre {b}");
        }
        assert!(cosinus(&lot[0], &lot[1]) < 0.9999);

        // Trop long : coupé à la longueur du modèle (20 - 2 positions).
        let long = ["le chat dort"; 20].join(" ");
        assert_eq!(e5.jetons(&long).unwrap().len(), 18);
        assert_eq!(e5.encoder(&[&long]).unwrap()[0].len(), 32);
        assert!(e5.encoder(&[]).unwrap().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bert_positions_depuis_zero() {
        let (dir, empreintes) = petit_modele("bert");
        let e5 = E5::charger_avec(&dir, &empreintes).unwrap();
        assert_eq!(e5.decalage, 0);
        assert_eq!(e5.longueur_max, 20);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn empreinte_fausse_ou_absente_refusee() {
        let (dir, empreintes) = petit_modele("xlm-roberta");
        let poids = hex(&std::fs::read(dir.join("model.safetensors")).unwrap());
        let faux = empreintes.replace(&poids, &"0".repeat(64));
        let erreur = E5::charger_avec(&dir, &faux).err().unwrap().to_string();
        assert!(erreur.contains("model.safetensors"), "{erreur}");
        assert!(verifier(&dir, &faux).is_err());

        let erreur = E5::charger_avec(&dir, "TODO  config.json\n")
            .err()
            .unwrap()
            .to_string();
        assert!(erreur.contains("non renseignée"), "{erreur}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Le vrai modèle contre l'implémentation officielle (transformers) :
    /// `reference.json` de la release `modele-e5-small-<rev8>` (workflow
    /// `modele.yml`). Lancé par le job `rust` de la CI quand la release
    /// existe : `MODELE_E5_DOSSIER=<dossier de la release> cargo test --lib
    /// -- --ignored reference_officielle`. Tant que `modele.sha256` a des
    /// `TODO`, les empreintes sont celles du `SHA256SUMS` de la release (la
    /// CI les a contrôlées avec `sha256sum -c`).
    ///
    /// Seuil : cosinus >= 0,999. Les deux côtés calculent en f32, seul l'ordre
    /// des sommes diffère (écart de l'ordre de 1e-6 par composante, cosinus à
    /// 1e-10 de 1) ; un vrai défaut (préfixe, moyenne sur le masque,
    /// positions, tokenizer) fait tomber le cosinus bien plus bas, alors que
    /// deux textes sans rapport ont déjà 0,7 à 0,9 avec E5.
    #[test]
    #[ignore = "demande le modèle : MODELE_E5_DOSSIER=<dossier de la release>"]
    fn reference_officielle() {
        #[derive(Deserialize)]
        struct Reference {
            textes: Vec<Texte>,
        }
        #[derive(Deserialize)]
        struct Texte {
            texte: String,
            vecteur: Vec<f32>,
        }
        let dossier = PathBuf::from(std::env::var("MODELE_E5_DOSSIER").unwrap());
        let e5 = if EMPREINTES.contains("TODO") {
            let sommes = std::fs::read_to_string(dossier.join("SHA256SUMS")).unwrap();
            E5::charger_avec(&dossier, &sommes).unwrap()
        } else {
            E5::charger(&dossier).unwrap()
        };
        let reference: Reference =
            serde_json::from_slice(&std::fs::read(dossier.join("reference.json")).unwrap())
                .unwrap();
        assert!(reference.textes.len() >= 3);
        for t in reference.textes {
            let v = e5.encoder(&[&t.texte]).unwrap().remove(0);
            assert_eq!(v.len(), t.vecteur.len(), "{}", t.texte);
            let ecart = v
                .iter()
                .zip(&t.vecteur)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0, f32::max);
            let cos = cosinus(&v, &t.vecteur);
            println!("{cos:.7} (écart max {ecart:.1e}) {}", t.texte);
            assert!(cos >= 0.999, "cosinus {cos} pour {}", t.texte);
        }
        // Mémoire du service (étape 6) : le pic de mémoire résidente du
        // processus après un lot de 16 passages assez longs pour être coupés
        // à 512 jetons (le pire lot de la tâche de fond) et une question. La
        // CI en fait une annotation « Mémoire du modèle » ; MemoryMax de
        // deploy/memoire/memoire.service se règle sur cette mesure.
        let passage = format!(
            "passage: Note : {}",
            "la grille de routage choisit le modèle et l'effort de chaque tâche. ".repeat(60)
        );
        let lot = vec![passage.as_str(); 16];
        assert_eq!(e5.encoder(&lot).unwrap().len(), 16);
        e5.encoder(&["query: quel modèle pour quelle tâche ?"])
            .unwrap();
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        // VmHWM compte aussi les pages du fichier projeté (mmap), que le
        // noyau peut reprendre ; RssAnon est la part qu'il ne peut pas reprendre.
        for cle in ["VmHWM:", "VmRSS:", "RssAnon:", "RssFile:"] {
            let ligne = status.lines().find(|l| l.starts_with(cle)).unwrap();
            println!(
                "mémoire du modèle, {}",
                ligne.split_whitespace().collect::<Vec<_>>().join(" ")
            );
        }
    }

    #[test]
    fn empreintes_figees_lisibles() {
        // Tant que l'étape 2 ne les a pas remplies, le vrai modèle est
        // refusé ; ensuite, elles doivent toutes être valides.
        if !EMPREINTES.contains("TODO") {
            empreintes(EMPREINTES).unwrap();
        } else {
            assert!(empreintes(EMPREINTES).is_err());
        }
    }
}
