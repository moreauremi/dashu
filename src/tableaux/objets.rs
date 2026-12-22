//! Les objets d'un tableau (formes, traits, textes), au format d'Excalidraw.
//!
//! Le serveur ne fait pas confiance à la page : chaque objet reçu est
//! **réécrit** champ par champ. Un type hors de la liste (image, cadre web), un
//! champ mal formé ou un lien autre que `http(s)` font refuser l'objet ; un
//! champ inconnu est laissé de côté. Aucun HTML ni SVG n'entre donc en base.

use serde_json::{Map, Value};

/// Un objet au plus : un long trait à main levée y tient.
pub const OBJET_MAX: usize = 256 * 1024;
const TEXTE_MAX: usize = 20_000;
const POINTS_MAX: usize = 20_000;
const LIENS_MAX: usize = 500;
const POSITION_MAX: f64 = 100_000.0;
/// Côté d'un objet, points compris, et trait le plus fin : le temps de dessin
/// d'un remplissage hachuré suit leur rapport. La page a les mêmes bornes
/// (`tropGrand`, frontend/tableau/synchro.js).
const TAILLE_MAX: f64 = 20_000.0;
const TRAIT_MIN: f64 = 0.5;
/// Au-delà, une page ne pourrait plus dépasser ce numéro (entiers JavaScript).
const VERSION_MAX: u64 = 1 << 50;

const TYPES: [&str; 8] = [
    "rectangle",
    "diamond",
    "ellipse",
    "arrow",
    "line",
    "freedraw",
    "text",
    "frame",
];

/// Les pointes de flèche d'Excalidraw 0.18.1 (`Arrowhead`).
const POINTES: [&str; 12] = [
    "arrow",
    "bar",
    "dot",
    "circle",
    "circle_outline",
    "triangle",
    "triangle_outline",
    "diamond",
    "diamond_outline",
    "crowfoot_one",
    "crowfoot_many",
    "crowfoot_one_or_many",
];

/// Un objet relu, prêt à être rangé et renvoyé.
#[derive(Debug, Clone, PartialEq)]
pub struct Objet {
    pub version: u64,
    pub nonce: u64,
    pub supprime: bool,
    /// Place dans la pile (index fractionnaire) : se compare comme un texte.
    pub index: String,
    /// L'objet en JSON ; pour un objet supprimé, sa seule marque.
    pub json: String,
}

impl Objet {
    /// La règle d'Excalidraw (`reconcileElements`) : la version la plus haute
    /// gagne ; à égalité, le plus petit `versionNonce`.
    pub fn bat(&self, autre: &Self) -> bool {
        self.version > autre.version || (self.version == autre.version && self.nonce < autre.nonce)
    }
}

/// L'identifiant d'un objet, s'il a la forme attendue.
pub fn identifiant(objet: &Value) -> Option<&str> {
    objet.get("id")?.as_str().filter(|id| est_id(id))
}

fn est_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Relit un objet. `None` : refusé.
pub fn lire(recu: &Value) -> Option<(String, Objet)> {
    let recu = recu.as_object()?;
    let id = recu.get("id")?.as_str().filter(|id| est_id(id))?;
    let entier = |cle: &str| recu.get(cle)?.as_u64().filter(|n| *n <= VERSION_MAX);
    let (version, nonce) = (entier("version")?, entier("versionNonce")?);
    let index: &str = match recu.get("index") {
        None | Some(Value::Null) => "",
        Some(Value::String(i))
            if i.len() <= 200 && i.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            i
        }
        Some(_) => return None,
    };
    let supprime = recu.get("isDeleted").and_then(Value::as_bool) == Some(true);

    let mut garde = Map::new();
    if supprime {
        // Ce qui a été supprimé ne reste nulle part, pas même en mémoire.
        for cle in ["id", "version", "versionNonce", "index", "isDeleted"] {
            garde.insert(cle.into(), recu.get(cle).cloned().unwrap_or(Value::Null));
        }
    } else {
        let genre = recu.get("type")?.as_str().filter(|t| TYPES.contains(t))?;
        let exiges: &[&str] = match genre {
            "text" => &["text", "fontSize"],
            "arrow" | "line" => &["points"],
            "freedraw" => &["points", "pressures"],
            _ => &[],
        };
        if ["x", "y", "width", "height"]
            .iter()
            .chain(exiges)
            .any(|cle| !recu.contains_key(*cle))
        {
            return None;
        }
        for (cle, valeur) in recu {
            match champ(cle, valeur) {
                Champ::Garde => {
                    garde.insert(cle.clone(), valeur.clone());
                }
                Champ::Inconnu => {}
                Champ::Refuse => return None,
            }
        }
    }
    let json = Value::Object(garde).to_string();
    (json.len() <= OBJET_MAX).then(|| {
        (
            id.to_string(),
            Objet {
                version,
                nonce,
                supprime,
                index: index.to_string(),
                json,
            },
        )
    })
}

enum Champ {
    Garde,
    Inconnu,
    Refuse,
}

fn champ(cle: &str, v: &Value) -> Champ {
    let ok = match cle {
        // Déjà relus par `lire`.
        "id" | "type" | "version" | "versionNonce" | "index" => true,
        "x" | "y" => taille(v, POSITION_MAX),
        "width" | "height" => taille(v, TAILLE_MAX),
        "angle" => taille(v, 100.0),
        "strokeWidth" => entre(v, TRAIT_MIN, 100.0),
        "roughness" | "lineHeight" => entre(v, 0.0, 10.0),
        "opacity" => entre(v, 0.0, 100.0),
        // Un titre agrandi au zoom de 10 % dépasse 1 000.
        "fontSize" => entre(v, 1.0, 10_000.0),
        "fontFamily" => entre(v, 0.0, 1000.0),
        "seed" | "updated" => taille(v, 1e15),
        "isDeleted" | "locked" | "elbowed" | "autoResize" | "simulatePressure" => v.is_boolean(),
        "startIsSpecial" | "endIsSpecial" => v.is_null() || v.is_boolean(),
        "strokeColor" | "backgroundColor" | "frameColor" => mot(v, 40, |b| {
            b.is_ascii_alphanumeric() || b"#(),.% -".contains(&b)
        }),
        "fillStyle" => parmi(v, &["hachure", "cross-hatch", "solid", "zigzag"]),
        "strokeStyle" => parmi(v, &["solid", "dashed", "dotted"]),
        "textAlign" => parmi(v, &["left", "center", "right"]),
        "verticalAlign" => parmi(v, &["top", "middle", "bottom"]),
        "startArrowhead" | "endArrowhead" => v.is_null() || parmi(v, &POINTES),
        "text" | "originalText" => texte(v, TEXTE_MAX),
        "name" => v.is_null() || texte(v, 200),
        "link" => v.is_null() || lien(v),
        "containerId" | "frameId" => v.is_null() || reference(v),
        "groupIds" => liste(v, 50, reference),
        "points" => liste(v, POINTS_MAX, point) && etendue(v) <= TAILLE_MAX,
        "pressures" => liste(v, POINTS_MAX, |p| entre(p, 0.0, 10.0)),
        "lastCommittedPoint" => v.is_null() || point(v),
        "boundElements" => {
            v.is_null()
                || liste(v, LIENS_MAX, |lie| {
                    objet(lie, |cle, v| match cle {
                        "id" => reference(v),
                        "type" => parmi(v, &["arrow", "text"]),
                        _ => false,
                    })
                })
        }
        "startBinding" | "endBinding" => {
            v.is_null()
                || objet(v, |cle, v| match cle {
                    "elementId" => reference(v),
                    // Excalidraw range parfois un calcul sans résultat (`null`),
                    // et le relit comme zéro.
                    "focus" | "gap" => v.is_null() || taille(v, 1e6),
                    "fixedPoint" => v.is_null() || point(v),
                    // Écrit par les versions plus récentes (collage).
                    "mode" => nom(v),
                    _ => false,
                })
        }
        "roundness" => {
            v.is_null()
                || objet(v, |cle, v| match cle {
                    "type" => entre(v, 1.0, 3.0),
                    "value" => entre(v, 0.0, TAILLE_MAX),
                    _ => false,
                })
        }
        "fixedSegments" => {
            v.is_null()
                || liste(v, POINTS_MAX, |segment| {
                    objet(segment, |cle, v| match cle {
                        "start" | "end" => point(v),
                        "index" => entre(v, 0.0, 1e6),
                        _ => false,
                    })
                })
        }
        _ => return Champ::Inconnu,
    };
    if ok { Champ::Garde } else { Champ::Refuse }
}

fn entre(v: &Value, min: f64, max: f64) -> bool {
    v.as_f64().is_some_and(|n| (min..=max).contains(&n))
}

fn taille(v: &Value, max: f64) -> bool {
    entre(v, -max, max)
}

fn parmi(v: &Value, permis: &[&str]) -> bool {
    v.as_str().is_some_and(|t| permis.contains(&t))
}

fn mot(v: &Value, max: usize, permis: impl Fn(u8) -> bool) -> bool {
    v.as_str()
        .is_some_and(|t| t.len() <= max && t.bytes().all(permis))
}

/// Un nom de réglage d'Excalidraw (`cross-hatch`, `triangle_outline`).
fn nom(v: &Value) -> bool {
    mot(v, 40, |b| {
        b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
    })
}

fn texte(v: &Value, max: usize) -> bool {
    v.as_str().is_some_and(|t| t.chars().count() <= max)
}

fn reference(v: &Value) -> bool {
    v.as_str().is_some_and(est_id)
}

fn point(v: &Value) -> bool {
    v.as_array()
        .is_some_and(|p| p.len() == 2 && p.iter().all(|n| taille(n, TAILLE_MAX)))
}

/// Le plus grand côté du cadre de ces points.
fn etendue(points: &Value) -> f64 {
    let cote = |axe: usize| {
        let valeurs = points.as_array().into_iter().flatten();
        let (min, max) = valeurs
            .filter_map(|p| p[axe].as_f64())
            .fold((f64::MAX, f64::MIN), |(min, max), n| {
                (min.min(n), max.max(n))
            });
        max - min
    };
    cote(0).max(cote(1))
}

fn liste(v: &Value, max: usize, chacun: impl Fn(&Value) -> bool) -> bool {
    v.as_array()
        .is_some_and(|l| l.len() <= max && l.iter().all(chacun))
}

fn objet(v: &Value, chaque: impl Fn(&str, &Value) -> bool) -> bool {
    v.as_object()
        .is_some_and(|o| o.iter().all(|(cle, v)| chaque(cle, v)))
}

fn lien(v: &Value) -> bool {
    v.as_str().is_some_and(|l| {
        l.len() <= 2000 && url::Url::parse(l).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rectangle() -> Value {
        json!({
            "id": "a1", "type": "rectangle", "version": 3, "versionNonce": 7, "index": "a0",
            "x": 1.5, "y": -2, "width": 10, "height": 20, "strokeColor": "#1e1e1e",
            "backgroundColor": "transparent", "groupIds": [], "link": null, "isDeleted": false,
            "boundElements": [{ "id": "t1", "type": "text" }], "roundness": { "type": 3 },
        })
    }

    fn avec(cle: &str, valeur: Value) -> Value {
        let mut o = rectangle();
        o[cle] = valeur;
        o
    }

    #[test]
    fn un_objet_ordinaire_passe_sans_ses_champs_inconnus() {
        let (id, o) = lire(&avec("customData", json!({ "html": "<b>" }))).unwrap();
        assert_eq!((id.as_str(), o.version, o.nonce), ("a1", 3, 7));
        let relu: Value = serde_json::from_str(&o.json).unwrap();
        assert_eq!(relu, rectangle());
        // Relire ce qu'on a rangé ne change rien.
        assert_eq!(lire(&relu).unwrap().1, o);
    }

    #[test]
    fn le_contenu_hostile_est_refuse() {
        for (cle, valeur) in [
            ("type", json!("iframe")),
            ("type", json!("embeddable")),
            ("type", json!("image")),
            ("type", json!("magicframe")),
            ("link", json!("javascript:alert(1)")),
            ("link", json!("data:text/html,<script>")),
            ("link", json!("/notes/1")),
            ("strokeColor", json!("url(https://x.test/)\"")),
            ("x", json!("1")),
            ("x", json!(1e300)),
            ("width", Value::Null),
            ("version", json!(-1)),
            ("version", json!(u64::MAX)),
            ("versionNonce", json!(1.5)),
            ("id", json!("a b")),
            ("id", json!("")),
            ("index", json!("a<")),
            ("groupIds", json!(["<svg>"])),
            (
                "boundElements",
                json!([{ "id": "t1", "type": "text", "html": "" }]),
            ),
            ("startBinding", json!({ "elementId": "../x" })),
            ("points", json!([[0, 0, 0]])),
        ] {
            assert!(lire(&avec(cle, valeur.clone())).is_none(), "{cle} {valeur}");
        }
        assert!(lire(&json!("a1")).is_none());
        // Un texte sans texte, un trait sans point : ils casseraient les autres pages.
        assert!(lire(&avec("type", json!("text"))).is_none());
        assert!(lire(&avec("type", json!("freedraw"))).is_none());
        // Trop gros.
        let mut texte = avec("type", json!("text"));
        texte["fontSize"] = json!(20);
        texte["text"] = json!("a".repeat(TEXTE_MAX));
        assert!(lire(&texte).is_some());
        texte["text"] = json!("a".repeat(TEXTE_MAX + 1));
        assert!(lire(&texte).is_none());
    }

    #[test]
    fn les_mesures_et_les_styles_ont_des_bornes() {
        for (cle, bon, refuse) in [
            ("x", json!(-99_999.5), json!(100_001)),
            ("width", json!(20_000), json!(20_001)),
            ("height", json!(-20), json!(-1e6)),
            ("angle", json!(6.2), json!(1e4)),
            ("strokeWidth", json!(0.5), json!(0.4)),
            ("roughness", json!(2), json!(50)),
            ("opacity", json!(100), json!(101)),
            ("fontSize", json!(20.5), json!(0)),
            ("fontFamily", json!(5), json!(1e6)),
            ("lineHeight", json!(1.25), json!(-1)),
            ("points", json!([[0, 0], [1.5, -3]]), json!([[0, 1e9]])),
            (
                "points",
                json!([[-10_000, 0], [10_000, 5]]),
                json!([[-10_001, 0], [10_000, 5]]),
            ),
            ("pressures", json!([0, 0.5, 1]), json!([1e9])),
            (
                "roundness",
                json!({ "type": 3, "value": 32 }),
                json!({ "type": 9 }),
            ),
            ("fillStyle", json!("cross-hatch"), json!("autre")),
            ("strokeStyle", json!("dotted"), json!("autre")),
            ("textAlign", json!("center"), json!("autre")),
            ("verticalAlign", json!("middle"), json!("autre")),
            (
                "endArrowhead",
                json!("crowfoot_one_or_many"),
                json!("autre"),
            ),
            ("startArrowhead", Value::Null, json!(1)),
            (
                "endBinding",
                json!({ "elementId": "b", "focus": null, "gap": 4.5, "fixedPoint": [0.5, 1.01] }),
                json!({ "elementId": "b", "gap": "4" }),
            ),
        ] {
            assert!(lire(&avec(cle, bon.clone())).is_some(), "{cle} {bon}");
            assert!(lire(&avec(cle, refuse.clone())).is_none(), "{cle} {refuse}");
        }
    }

    #[test]
    fn un_objet_supprime_ne_garde_que_sa_marque() {
        let mut o = avec("isDeleted", json!(true));
        o["text"] = json!("secret");
        let (_, o) = lire(&o).unwrap();
        assert!(o.supprime);
        assert!(!o.json.contains("secret") && !o.json.contains("width"));
    }

    #[test]
    fn la_plus_haute_version_gagne_puis_le_plus_petit_nonce() {
        let o = |version, nonce| Objet {
            version,
            nonce,
            supprime: false,
            index: String::new(),
            json: String::new(),
        };
        assert!(o(2, 9).bat(&o(1, 1)));
        assert!(!o(1, 1).bat(&o(2, 9)));
        assert!(o(2, 1).bat(&o(2, 9)));
        assert!(!o(2, 9).bat(&o(2, 1)));
        assert!(!o(2, 1).bat(&o(2, 1)));
    }
}
