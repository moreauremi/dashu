//! Réunir deux textes partis du même (SPEC, « Notes en temps réel ») : une note
//! que des personnes écrivent, et ce que Claude ou l'API en a fait de son côté.
//!
//! Ce que chacun a ajouté reste ; ce que l'un des deux a enlevé s'en va. On
//! compare par lignes ; une ligne changée des deux côtés se compare par mots, et
//! si elle n'a presque plus rien de commun, les deux versions restent, l'une
//! sous l'autre. Aucun mot ajouté n'est jamais jeté.

/// Différences au plus entre deux textes comparés finement. Au-delà, tout ce qui
/// est entre le début et la fin communs compte comme remplacé : rien ne se perd,
/// et la mémoire reste bornée (4 Mo).
const MAX_ECARTS: usize = 1000;

/// Un passage changé : `ote` dans le texte de départ, `mis` dans l'autre.
type Ecart = (std::ops::Range<usize>, std::ops::Range<usize>);

/// Le texte qui réunit `ici` et `ailleurs`, tous deux partis de `base`.
pub(crate) fn fusion(base: &str, ici: &str, ailleurs: &str) -> String {
    if ici == base || ici == ailleurs {
        return ailleurs.to_string();
    }
    if ailleurs == base {
        return ici.to_string();
    }
    let [base, ici, ailleurs] = [base, ici, ailleurs].map(|t| t.split('\n').collect::<Vec<_>>());
    marier(&base, &ici, &ailleurs, true).join("\n")
}

/// Combien de signes séparent `a` de `b` (pour reconnaître le texte qu'une
/// personne ou Claude a lu avant d'écrire `b`). Mot par mot dans les lignes
/// changées : une phrase qui s'allonge reste proche d'elle-même.
pub(crate) fn distance(a: &str, b: &str) -> usize {
    let [a, b] = [a, b].map(|t| t.split('\n').collect::<Vec<_>>());
    ecarts(&a, &b)
        .into_iter()
        .map(|(ote, mis)| {
            let (a, b) = (a[ote].join("\n"), b[mis].join("\n"));
            let (a, b) = (mots(&a), mots(&b));
            ecarts(&a, &b)
                .into_iter()
                .map(|(ote, mis)| signes(&a[ote]) + signes(&b[mis]))
                .sum::<usize>()
        })
        .sum()
}

/// `envoi` garde au moins la moitié de `lu` : il a pu être écrit à partir de lui.
pub(crate) fn reprend(lu: &str, envoi: &str) -> bool {
    proches(&mots(lu), &mots(envoi))
}

fn signes(morceaux: &[&str]) -> usize {
    morceaux.iter().map(|m| m.trim().len()).sum()
}

/// Un morceau du résultat, et sa place dans chacun des deux textes s'il en vient.
struct Morceau {
    texte: String,
    ici: Option<(usize, usize)>,
    ailleurs: Option<(usize, usize)>,
}

fn marier(base: &[&str], ici: &[&str], ailleurs: &[&str], lignes: bool) -> Vec<String> {
    let (a, b) = (ecarts(base, ici), ecarts(base, ailleurs));
    let ote = |ecarts: &[Ecart], i: usize| {
        let k = ecarts.partition_point(|(ote, _)| ote.start <= i);
        k > 0 && ecarts[k - 1].0.end > i
    };
    let mis = |ecarts: &[Ecart], i: usize| match ecarts.get(avant(ecarts, i)) {
        Some((ote, mis)) if ote.start == i => mis.clone(),
        _ => 0..0,
    };
    let mut sortie: Vec<Morceau> = Vec::new();
    let mut i = 0;
    let mut vu = 0;
    loop {
        if lignes
            && i >= vu
            && let Some((zone, za, zb)) = deux_fois(&a, &b, i)
        {
            vu = zone.end;
            let [mots_base, mots_ici, mots_ailleurs] =
                [&base[zone.clone()], &ici[za.clone()], &ailleurs[zb.clone()]]
                    .map(|l| l.join("\n"));
            let [m, x, y] = [&mots_base, &mots_ici, &mots_ailleurs].map(|t| mots(t));
            if proches(&m, &x) && proches(&m, &y) {
                sortie.push(Morceau {
                    texte: marier(&m, &x, &y, false).concat(),
                    ici: Some((za.start, za.end)),
                    ailleurs: Some((zb.start, zb.end)),
                });
                i = zone.end;
                continue;
            }
        }
        let (de_a, de_b) = (mis(&a, i), mis(&b, i));
        // Le même ajout des deux côtés ne compte qu'une fois.
        let pareil = ici[de_a.clone()] == ailleurs[de_b.clone()];
        for (k, j) in de_a.clone().enumerate() {
            sortie.push(Morceau {
                texte: ici[j].to_string(),
                ici: Some((j, j + 1)),
                ailleurs: pareil.then_some((de_b.start + k, de_b.start + k + 1)),
            });
        }
        for j in de_b.filter(|_| !pareil) {
            sortie.push(Morceau {
                texte: ailleurs[j].to_string(),
                ici: None,
                ailleurs: Some((j, j + 1)),
            });
        }
        if i == base.len() {
            break;
        }
        if !ote(&a, i) && !ote(&b, i) {
            let (x, y) = (place(&a, i), place(&b, i));
            let (x, y) = (x + mis(&a, i).len(), y + mis(&b, i).len());
            sortie.push(Morceau {
                texte: base[i].to_string(),
                ici: Some((x, x + 1)),
                ailleurs: Some((y, y + 1)),
            });
        }
        i += 1;
    }
    recoller(sortie, lignes)
}

/// Combien d'écarts commencent avant `i`.
fn avant(ecarts: &[Ecart], i: usize) -> usize {
    ecarts.partition_point(|(ote, _)| ote.start < i)
}

/// Où tombe dans l'autre texte l'endroit `i` du départ, avant ce qui y est ajouté.
/// Jamais demandé au milieu d'un passage ôté.
fn place(ecarts: &[Ecart], i: usize) -> usize {
    match avant(ecarts, i).checked_sub(1).map(|k| &ecarts[k]) {
        Some((ote, mis)) => i - ote.end + mis.end,
        None => i,
    }
}

/// Le passage qui commence en `i` et que les deux textes ont remplacé, avec sa
/// place dans chacun.
fn deux_fois(
    a: &[Ecart],
    b: &[Ecart],
    i: usize,
) -> Option<(
    std::ops::Range<usize>,
    std::ops::Range<usize>,
    std::ops::Range<usize>,
)> {
    let commence = |ecarts: &[Ecart]| {
        ecarts
            .iter()
            .any(|(ote, _)| ote.start == i && !ote.is_empty())
    };
    if !commence(a) && !commence(b) {
        return None;
    }
    let mut fin = i + 1;
    let mut touches = (false, false);
    loop {
        let avant = fin;
        for (ecarts, touche) in [(a, &mut touches.0), (b, &mut touches.1)] {
            for (ote, _) in ecarts {
                if ote.start < fin && ote.end > i {
                    *touche = true;
                    fin = fin.max(ote.end);
                }
            }
        }
        if fin == avant {
            break;
        }
    }
    (touches == (true, true)).then(|| {
        (
            i..fin,
            place(a, i)..place(a, fin),
            place(b, i)..place(b, fin),
        )
    })
}

/// Deux morceaux qui ne se suivaient dans aucun des deux textes se séparent : une
/// ligne vide entre deux paragraphes, une espace entre deux mots. Pas entre deux
/// lignes d'une même liste, d'un même tableau ou d'une même citation.
fn recoller(morceaux: Vec<Morceau>, lignes: bool) -> Vec<String> {
    let suite = |x: Option<(usize, usize)>, y: Option<(usize, usize)>| {
        x.zip(y).is_some_and(|(x, y)| x.1 == y.0)
    };
    let vide = |t: &str| t.trim().is_empty();
    let genre = |t: &str| match t.trim_start().chars().next() {
        Some(c @ ('-' | '*' | '+' | '|' | '>')) => Some(c),
        Some(c) if c.is_ascii_digit() => Some('1'),
        _ => None,
    };
    let mut sortie: Vec<String> = Vec::new();
    let mut dernier: Option<Morceau> = None;
    for m in morceaux {
        if let Some(p) = dernier
            && !suite(p.ici, m.ici)
            && !suite(p.ailleurs, m.ailleurs)
        {
            let (fin, debut) = (
                p.texte.rsplit('\n').next().unwrap_or_default(),
                m.texte.split('\n').next().unwrap_or_default(),
            );
            if lignes
                && !vide(fin)
                && !vide(debut)
                && (genre(fin).is_none() || genre(fin) != genre(debut))
            {
                sortie.push(String::new());
            } else if !lignes && !vide(&p.texte) && !vide(&m.texte) {
                sortie.push(" ".into());
            }
        }
        sortie.push(m.texte.clone());
        dernier = Some(m);
    }
    sortie
}

/// Les mots et les blancs, chacun à part ; un retour à la ligne est seul.
fn mots(texte: &str) -> Vec<&str> {
    let genre = |c: char| {
        if c == '\n' {
            2
        } else {
            u8::from(c.is_whitespace())
        }
    };
    let mut sortie = Vec::new();
    let mut debut = 0;
    let mut avant: Option<u8> = None;
    for (i, c) in texte.char_indices() {
        if avant.is_some_and(|g| g != genre(c) || g == 2) {
            sortie.push(&texte[debut..i]);
            debut = i;
        }
        avant = Some(genre(c));
    }
    if debut < texte.len() {
        sortie.push(&texte[debut..]);
    }
    sortie
}

/// `b` garde au moins la moitié des mots de `a`, qui en a.
fn proches(a: &[&str], b: &[&str]) -> bool {
    let otes: usize = ecarts(a, b)
        .into_iter()
        .map(|(ote, _)| signes(&a[ote]))
        .sum();
    signes(a) > 0 && 2 * otes <= signes(a)
}

/// Ce qui change de `a` à `b`, dans l'ordre : algorithme de Myers, entre le début
/// et la fin communs.
fn ecarts(a: &[&str], b: &[&str]) -> Vec<Ecart> {
    let debut = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let fin = a[debut..]
        .iter()
        .rev()
        .zip(b[debut..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (n, m) = (a.len() - fin - debut, b.len() - fin - debut);
    let mut sortie = Vec::new();
    let (mut x, mut y) = (0, 0);
    for (i, j) in communs(&a[debut..debut + n], &b[debut..debut + m])
        .into_iter()
        .chain([(n, m)])
    {
        if (x, y) != (i, j) {
            sortie.push((debut + x..debut + i, debut + y..debut + j));
        }
        (x, y) = (i + 1, j + 1);
    }
    sortie
}

/// Les éléments gardés de `a` à `b`, par paires de positions ; aucun s'il y a trop
/// de différences.
fn communs(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
    let max = (a.len() + b.len()).min(MAX_ECARTS);
    let mut portee = vec![0usize; 2 * max + 3];
    let mut trace: Vec<Vec<u32>> = Vec::new();
    // `portee[max + 1 + k]` : jusqu'où on va dans `a` sur la diagonale k = x - y.
    let au_dela = |portee: &[usize], d: usize, k: usize| {
        // `k` est décalé de `max + 1` ; vrai : on vient d'un ajout de `b`.
        k == max + 1 - d || (k != max + 1 + d && portee[k - 1] < portee[k + 1])
    };
    let mut fini = None;
    'cherche: for d in 0..=max {
        trace.push(
            portee[max + 1 - d..=max + 1 + d]
                .iter()
                .map(|x| *x as u32)
                .collect(),
        );
        for k in (max + 1 - d..=max + 1 + d).step_by(2) {
            let mut x = if d == 0 {
                0
            } else if au_dela(&portee, d, k) {
                portee[k + 1]
            } else {
                portee[k - 1] + 1
            };
            // y = x - k ; une diagonale hors du texte ne mène nulle part.
            let Some(mut y) = (x + max + 1).checked_sub(k) else {
                portee[k] = x;
                continue;
            };
            while x < a.len() && y < b.len() && a[x] == b[y] {
                (x, y) = (x + 1, y + 1);
            }
            portee[k] = x;
            if x >= a.len() && y >= b.len() {
                fini = Some(d);
                break 'cherche;
            }
        }
    }
    let Some(fini) = fini else {
        return Vec::new();
    };
    let mut paires = Vec::new();
    let (mut x, mut y) = (a.len(), b.len());
    for d in (0..=fini).rev() {
        // L'état d'avant le tour `d`, remis à sa place.
        let mut avant = vec![0usize; 2 * max + 3];
        for (i, v) in trace[d].iter().enumerate() {
            avant[max + 1 - d + i] = *v as usize;
        }
        let k = x + max + 1 - y;
        let (px, py) = if d == 0 {
            (0, 0)
        } else {
            let k = if au_dela(&avant, d, k) { k + 1 } else { k - 1 };
            (avant[k], avant[k] + max + 1 - k)
        };
        while x > px && y > py && x > 0 && y > 0 && a[x - 1] == b[y - 1] {
            (x, y) = (x - 1, y - 1);
            paires.push((x, y));
        }
        (x, y) = (px, py);
    }
    paires.reverse();
    paires
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chacun_garde_ce_qu_il_a_ajoute() {
        let base = "Intro.\n\nCamille :\n\nSacha :\n\nFin.";
        let ici = "Intro.\n\nCamille : un mot\n\nSacha : deux mots\n\nFin.";
        let claude = "Intro revue.\n\nCamille :\n\nSacha :\n\nFin.\n\nUn ajout.";
        assert_eq!(
            fusion(base, ici, claude),
            "Intro revue.\n\nCamille : un mot\n\nSacha : deux mots\n\nFin.\n\nUn ajout."
        );
        // Rien n'a changé d'un côté : l'autre texte, tel quel.
        assert_eq!(fusion(base, base, claude), claude);
        assert_eq!(fusion(base, ici, base), ici);
        assert_eq!(fusion(base, claude, claude), claude);
    }

    #[test]
    fn la_meme_ligne_changee_des_deux_cotes_se_reunit_par_mots() {
        assert_eq!(
            fusion(
                "Camille : le plan",
                "Camille : le plan du site",
                "Avis de Camille : le plan"
            ),
            "Avis de Camille : le plan du site"
        );
        // Le même mot remplacé des deux côtés : les deux restent.
        assert_eq!(
            fusion(
                "Rendez-vous mardi à midi pile",
                "Rendez-vous lundi à midi pile",
                "Rendez-vous jeudi à midi pile"
            ),
            "Rendez-vous lundi jeudi à midi pile"
        );
    }

    #[test]
    fn un_paragraphe_reecrit_laisse_celui_qu_on_ecrit() {
        // Claude remplace tout pendant qu'on complète une phrase : la phrase reste, son texte aussi.
        let reuni = fusion(
            "Le chat dort.\n\nFin.",
            "Le chat noir dort.\n\nFin.",
            "Un résumé entièrement neuf.",
        );
        assert_eq!(reuni, "Le chat noir dort.\n\nUn résumé entièrement neuf.");
        // Un paragraphe ajouté là où Claude a coupé ne se colle pas au voisin.
        assert_eq!(
            fusion("A.\n\nB.", "A.\n\nNeuf.\n\nB.", "A."),
            "A.\n\nNeuf.\n"
        );
        // Une liste reste une liste.
        assert_eq!(fusion("- a", "- a\n- b", "- a\n- c"), "- a\n- b\n- c");
        // Un paragraphe supprimé par Claude, que personne n'a touché, s'en va.
        assert_eq!(
            fusion("A.\n\nB.\n\nC.", "A.\n\nB.\n\nC. Suite.", "A.\n\nC."),
            "A.\n\nC. Suite."
        );
    }

    /// Des textes au hasard : chaque mot ajouté d'un côté ou de l'autre est là, et
    /// un mot que personne n'a touché n'est ni perdu ni doublé.
    #[test]
    fn aucun_mot_ajoute_ne_se_perd() {
        let mut graine = 7u64;
        let mut tirage = |n: usize| {
            graine = graine
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (graine >> 33) as usize % n
        };
        for tour in 0..3000 {
            let mots_de_base: Vec<String> = (0..1 + tirage(30)).map(|i| format!("m{i}")).collect();
            let mut texte = String::new();
            for mot in &mots_de_base {
                texte.push_str(mot);
                texte.push_str([" ", " ", " ", "\n", "\n\n", "\n- "][tirage(6)]);
            }
            let mut change = |nom: &str| {
                let mut autre: Vec<String> = mots(&texte).into_iter().map(String::from).collect();
                let mut neufs = Vec::new();
                for i in 0..1 + tirage(6) {
                    let ou = tirage(autre.len() + 1);
                    if tirage(3) == 0 && ou < autre.len() {
                        let fin = (ou + 1 + tirage(8)).min(autre.len());
                        autre.drain(ou..fin);
                    } else {
                        let neuf = format!("{nom}{i}");
                        autre.insert(ou, format!(" {neuf} "));
                        neufs.push(neuf);
                    }
                }
                let autre = autre.concat();
                neufs.retain(|n| autre.split_whitespace().any(|m| m == n));
                (autre, neufs)
            };
            let ((ici, neufs_ici), (ailleurs, neufs_ailleurs)) = (change("ici"), change("la"));
            let reuni = fusion(&texte, &ici, &ailleurs);
            let compte =
                |texte: &str, mot: &str| texte.split_whitespace().filter(|m| m == &mot).count();
            for neuf in neufs_ici.iter().chain(&neufs_ailleurs) {
                assert_eq!(
                    compte(&reuni, neuf),
                    1,
                    "tour {tour}, {neuf} : {texte:?} / {ici:?} / {ailleurs:?} -> {reuni:?}"
                );
            }
            for mot in &mots_de_base {
                if compte(&ici, mot) == 1 && compte(&ailleurs, mot) == 1 {
                    assert!(compte(&reuni, mot) >= 1, "tour {tour}, {mot} : {reuni:?}");
                }
            }
        }
    }

    /// Claude ajoute une ligne à ce qu'il vient de lire : cette lecture est plus proche que
    /// la précédente, même si une phrase s'est allongée entre les deux.
    #[test]
    fn la_lecture_la_plus_proche_se_compare_par_mots() {
        let avant = "Camille :\n\nFin.";
        let lu = "Camille : un deux trois quatre\n\nFin.\n\nPoint 1.";
        let envoi = "Avis de Camille : un deux trois quatre\n\nFin.\n\nPoint 1.\n\nPoint 2.";
        assert!(distance(lu, envoi) < distance(avant, envoi));
        assert_eq!(distance(lu, lu), 0);
    }

    #[test]
    fn un_tres_long_texte_reste_borne() {
        let lignes = |mot: &str| {
            (0..20_000)
                .map(|i| format!("{mot}{i}"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let (base, claude) = (lignes("a"), lignes("b"));
        let ici = format!("{base}\nun mot tapé");
        let debut = std::time::Instant::now();
        let reuni = fusion(&base, &ici, &claude);
        assert!(reuni.contains("un mot tapé") && reuni.contains("b19999"));
        assert!(debut.elapsed() < std::time::Duration::from_secs(5));
        assert!(distance(&base, &ici) < distance(&base, &claude));
    }
}
