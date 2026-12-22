import SurvolKit
import SwiftUI

/// Ce que l'on renomme, déplace ou supprime : un fichier ou un dossier.
enum Cible: Identifiable, Equatable {
    case fichier(Fichier)
    case dossier(Dossier)

    var id: String {
        switch self {
        case .fichier(let f): "f\(f.id)"
        case .dossier(let d): "d\(d.id)"
        }
    }

    var nom: String {
        switch self {
        case .fichier(let f): f.name
        case .dossier(let d): d.name
        }
    }

    var espace: String {
        switch self {
        case .fichier(let f): f.space
        case .dossier(let d): d.space
        }
    }

    /// Le dossier qui le contient (nul : la racine de son espace).
    var parent: Int? {
        switch self {
        case .fichier(let f): f.folder
        case .dossier(let d): d.parent
        }
    }
}

/// « Déplacer vers… » : tous les espaces et leurs dossiers, comme un plan. Ce qui ne peut pas recevoir l'élément est grisé,
/// avec la raison lue par VoiceOver.
struct FeuilleDeplacement: View {
    let cible: Cible
    let modele: ModeleFichiers
    let espaces: EspaceActif
    @Environment(\.dismiss) private var fermer
    @ScaledMetric(relativeTo: .body) private var cran: CGFloat = 18
    @State private var enCours = false

    var body: some View {
        NavigationStack {
            List {
                ForEach(espaces.ouverts) { espace in
                    Section {
                        ligne("Racine de « \(espace.name) »", espace: espace.slug, dossier: nil, niveau: 0)
                        ForEach(destinations(espace.slug), id: \.dossier.id) { d in
                            ligne(d.dossier.name, espace: espace.slug, dossier: d.dossier.id, niveau: d.niveau)
                        }
                    } header: {
                        HStack(spacing: 8) {
                            PointEspace(couleur: espace.color)
                            Text(espace.name)
                        }
                        .foregroundStyle(Jeton.texte2)
                    }
                }
            }
            .scrollContentBackground(.hidden)
            .background(Jeton.fond)
            .navigationTitle("Déplacer « \(cible.nom) »")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(role: .close) { fermer() }.tint(Jeton.texte) }
            }
            .disabled(enCours)
        }
        .presentationDetents([.medium, .large])
    }

    private func destinations(_ espace: String) -> [(dossier: Dossier, niveau: Int)] {
        let sauf: Int? = if case .dossier(let d) = cible { d.id } else { nil }
        return modele.arbre.destinations(espace: espace, sauf: sauf)
    }

    @ViewBuilder
    private func ligne(_ titre: String, espace: String, dossier: Int?, niveau: Int) -> some View {
        let ici = espace == cible.espace && dossier == cible.parent
        let trop: Bool = if case .dossier(let d) = cible { !modele.arbre.peutDeplacer(d.id, vers: dossier) } else { false }
        Button {
            Task {
                enCours = true
                let reussi: Bool
                switch cible {
                case .fichier(let f): reussi = await modele.deplacer(f, vers: dossier, dans: espace)
                case .dossier(let d): reussi = await modele.deplacer(d, vers: dossier, dans: espace)
                }
                enCours = false
                if reussi { fermer() }
            }
        } label: {
            HStack(spacing: 10) {
                Image(systemName: dossier == nil ? "tray" : "folder")
                    .foregroundStyle(Jeton.texte2)
                    .accessibilityHidden(true)
                Text(titre).foregroundStyle(Jeton.texte)
                Spacer()
                if ici { Image(systemName: "checkmark").foregroundStyle(Jeton.texte2).accessibilityHidden(true) }
            }
            .padding(.leading, CGFloat(max(niveau - 1, 0)) * cran)
            .frame(minHeight: 44)
        }
        .disabled(ici || trop)
        .accessibilityHint(ici ? "C’est l’endroit actuel" : trop ? "Impossible : cinq niveaux de dossiers au plus" : "")
    }
}
