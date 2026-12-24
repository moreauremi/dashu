import SurvolKit
import SwiftUI

/// Une note à lire, dessinée par le système : elle s'affiche tout de suite, même hors connexion.
/// Mêmes tailles et mêmes marges que la page de l'éditeur (`static/css/appli-note.css`), pour passer de l'une à l'autre sans saut.
struct LectureNote: View {
    let titre: String
    let blocs: [BlocNote]
    let ouvrirLien: (URL) -> Void
    /// Où en est la lecture : l'éditeur s'ouvre au même endroit.
    @Binding var defilement: CGFloat
    /// Absent (aperçus) : le texte de remplacement seulement.
    var images: ImagesDeNote?
    /// Absente (aperçus) : on n'y cherche pas.
    var recherche: RechercheNote?

    var body: some View {
        ScrollViewReader { defileur in
            page.onChange(of: recherche?.pas) { montrer(recherche?.trouves?.visee, defileur) }
        }
    }

    private var page: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                Text(titre.isEmpty ? "Sans titre" : recherche?.trouves?.titre ?? AttributedString(titre))
                    .font(.title.bold())
                    .foregroundStyle(titre.isEmpty ? Jeton.texte2 : Jeton.texte)
                    .accessibilityAddTraits(.isHeader)
                    .padding(.top, 8)
                    .padding(.bottom, 12)
                    .id(Self.idDuTitre)
                ForEach(morceaux) { morceau in
                    if morceau.lignes.isEmpty { VueBloc(bloc: morceau.bloc, images: images) } else { Tableau(lignes: morceau.lignes) }
                }
            }
            .textSelection(.enabled)
            .frame(maxWidth: 704, alignment: .leading)
            .frame(maxWidth: .infinity)
            .padding(.horizontal)
            .padding(.bottom, 40)
        }
        // Comme dans l'éditeur : passer de l'un à l'autre ne change pas le haut de la page.
        .scrollEdgeEffectStyle(.soft, for: .top)
        .onScrollGeometryChange(for: CGFloat.self) { $0.contentOffset.y } action: { _, y in defilement = y }
        .environment(\.openURL, OpenURLAction { adresse in
            ouvrirLien(adresse)
            return .handled
        })
    }
}

private extension LectureNote {
    /// Les blocs commencent à 0.
    static let idDuTitre = -1

    /// Le mot trouvé vient à l'écran, même au milieu d'un bloc plus haut que lui.
    func montrer(_ place: MotsTrouves.Place?, _ defileur: ScrollViewProxy) {
        guard let place else { return }
        guard let bloc = place.bloc, let morceau = morceaux.last(where: { $0.id <= bloc }) else {
            return defileur.scrollTo(Self.idDuTitre, anchor: .center)
        }
        // Dans un tableau, la hauteur est celle de la ligne.
        let hauteur = morceau.lignes.isEmpty ? place.hauteur : Double(bloc - morceau.id) / Double(morceau.lignes.count)
        defileur.scrollTo(morceau.id, anchor: UnitPoint(x: 0.5, y: hauteur))
    }

    /// Un bloc, ou un tableau entier : ses lignes se suivent et partagent leurs colonnes.
    struct Morceau: Identifiable {
        let bloc: BlocNote
        var lignes: [Tableau.Ligne] = []
        var id: Int { bloc.id }
    }

    var morceaux: [Morceau] {
        (recherche?.trouves?.blocs ?? blocs).reduce(into: []) { suite, bloc in
            guard case .ligne(let cellules, let entete) = bloc.genre else { return suite.append(Morceau(bloc: bloc)) }
            let ligne = Tableau.Ligne(id: bloc.id, cellules: cellules, entete: entete)
            // Un nom de colonnes ouvre un nouveau tableau.
            if !entete, let dernier = suite.indices.last, !suite[dernier].lignes.isEmpty {
                suite[dernier].lignes.append(ligne)
            } else {
                suite.append(Morceau(bloc: bloc, lignes: [ligne]))
            }
        }
    }
}

/// Un tableau : chaque colonne prend la largeur de son texte. Trop large pour l'écran, il se fait défiler de côté.
private struct Tableau: View {
    struct Ligne: Identifiable {
        let id: Int
        let cellules: [AttributedString]
        let entete: Bool
    }

    let lignes: [Ligne]

    var body: some View {
        ViewThatFits(in: .horizontal) {
            grille
            ScrollView(.horizontal) { grille }.scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        }
        .padding(.bottom, 16)
    }

    private var grille: some View {
        Grid(alignment: .topLeading, horizontalSpacing: 20, verticalSpacing: 8) {
            ForEach(lignes) { ligne in
                GridRow {
                    ForEach(ligne.cellules.indices, id: \.self) { rang in
                        cellule(ligne.cellules[rang]).fontWeight(ligne.entete ? .semibold : nil)
                    }
                }
                .accessibilityElement(children: .combine)
                Divider().gridCellUnsizedAxes(.horizontal)
            }
        }
    }

    /// Un texte court tient sur une ligne (une adresse ne se coupe pas) ; un long passe à la ligne.
    @ViewBuilder
    private func cellule(_ texte: AttributedString) -> some View {
        if texte.characters.count <= 28 {
            Text(texte).fixedSize()
        } else {
            Text(texte).frame(width: 260, alignment: .leading)
        }
    }
}

private struct VueBloc: View {
    let bloc: BlocNote
    let images: ImagesDeNote?

    var body: some View {
        switch bloc.genre {
        case .texte:
            texte.padding(.bottom, 12)
        case .titre(let niveau):
            texte
                .font(niveau == 1 ? .title2.bold() : niveau == 2 ? .title3.bold() : .headline)
                .accessibilityAddTraits(.isHeader)
                .padding(.top, 8)
                .padding(.bottom, 8)
        case .puce(let niveau):
            element(niveau) { Text("•").accessibilityHidden(true) }
        case .numero(let rang, let niveau):
            element(niveau) { Text("\(rang).").monospacedDigit() }
        case .tache(let faite, let niveau):
            element(niveau) {
                Image(systemName: faite ? "checkmark.square.fill" : "square")
                    .foregroundStyle(faite ? AnyShapeStyle(.tint) : AnyShapeStyle(Jeton.texte2))
                    .accessibilityLabel(faite ? "Fait" : "À faire")
            }
            .foregroundStyle(faite ? Jeton.texte2 : Jeton.texte)
        case .citation:
            texte
                .foregroundStyle(Jeton.texte2)
                .padding(.leading, 14)
                .overlay(alignment: .leading) { Capsule().fill(Jeton.separateur).frame(width: 3) }
                .padding(.bottom, 12)
        case .code:
            texte
                .font(.callout.monospaced())
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Jeton.carte, in: .rect(cornerRadius: 10))
                .padding(.bottom, 12)
        case .separateur:
            Divider().padding(.vertical, 12)
        case .ligne:
            // Dessinée par Tableau, avec ses voisines.
            EmptyView()
        case .image(let description, let image):
            if let image, let images {
                VueImageDeNote(image: image, legende: description, images: images).padding(.bottom, 12)
            } else {
                Label(description.isEmpty ? "Image" : description, systemImage: "photo")
                    .font(.callout)
                    .foregroundStyle(Jeton.texte2)
                    .accessibilityLabel(description.isEmpty ? "Image" : "Image : \(description)")
                    .padding(.bottom, 12)
            }
        }
    }

    private var texte: some View {
        Text(bloc.texte).frame(maxWidth: .infinity, alignment: .leading)
    }

    private func element(_ niveau: Int, @ViewBuilder marque: () -> some View) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            marque()
            texte
        }
        .padding(.leading, CGFloat(niveau - 1) * 22)
        .padding(.bottom, 6)
        .accessibilityElement(children: .combine)
    }
}
