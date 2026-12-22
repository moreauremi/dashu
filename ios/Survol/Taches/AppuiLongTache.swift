import SurvolKit
import SwiftUI

/// Le menu de l'appui long d'une tâche, le même dans Tâches et dans l'Accueil. En lecture seule : ouvrir.
struct MenuTache: View {
    let tache: Tache
    let modele: ModeleTaches
    let lectureSeule: Bool
    let ouvrir: () -> Void
    let supprimer: () -> Void

    var body: some View {
        Button("Ouvrir", systemImage: "eye", action: ouvrir)
        if !lectureSeule {
            if AjoutsDeTaches.deLApp.marque(tache.id) == .aReessayer {
                Button("Réessayer", systemImage: "arrow.clockwise") { modele.reessayer(tache.id) }
            }
            Section("Déplacer vers") {
                ForEach(StatutTache.allCases.filter { $0 != tache.status }, id: \.self) { statut in
                    Button(statut.titre, systemImage: statut.symbole) { modele.deplacer(tache.id, vers: statut) }
                }
            }
            Button("Supprimer", systemImage: "trash", role: .destructive, action: supprimer).tint(Jeton.danger)
        }
    }
}

/// L'aperçu de l'appui long : la ligne, puis la note et les sous-tâches. Tout est déjà chargé avec la liste.
struct ApercuTache: View {
    let tache: Tache
    let espace: Espace?
    let aujourdhui: Jour

    /// Au-delà, l'aperçu ne tiendrait plus à côté du menu.
    private static let sousTachesMontrees = 6
    @Environment(\.dynamicTypeSize) private var taille

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            LigneTache(tache: tache, espace: espace, aujourdhui: aujourdhui, cocher: nil)
            // En très grand texte, la ligne suffit : plus haut que la place laissée par le menu, l'aperçu serait coupé sur les côtés.
            if !taille.isAccessibilitySize { details }
        }
        .padding(EdgeInsets(top: 16, leading: 6, bottom: 16, trailing: 16))
        .frame(width: 320, alignment: .leading)
        .background(Jeton.carte)
    }

    private var details: some View {
        Group {
            if !tache.note.isEmpty { Text(tache.note).foregroundStyle(Jeton.texte2).lineLimit(5) }
            ForEach(tache.items.prefix(Self.sousTachesMontrees)) { item in
                Label {
                    Text(item.title).strikethrough(item.done).lineLimit(2)
                } icon: {
                    Image(systemName: item.done ? "checkmark.square.fill" : "square")
                }
                .foregroundStyle(item.done ? Jeton.texte2 : Jeton.texte)
            }
            if tache.items.count > Self.sousTachesMontrees {
                Text("et \(tache.items.count - Self.sousTachesMontrees) de plus").foregroundStyle(Jeton.texte2)
            }
        }
        .font(.subheadline)
        .padding(.leading, 11)
    }
}

extension View {
    /// Tâches et l'Accueil demandent la même confirmation.
    func confirmerSuppression(_ choisie: Binding<Tache?>, faire: @escaping (Tache) -> Void) -> some View {
        confirmationDialog(
            "Supprimer cette tâche ?",
            isPresented: Binding(get: { choisie.wrappedValue != nil }, set: { if !$0 { choisie.wrappedValue = nil } }),
            titleVisibility: .visible,
            presenting: choisie.wrappedValue
        ) { tache in
            Button("Supprimer", role: .destructive) { faire(tache) }
            Button("Annuler", role: .cancel) {}
        } message: { tache in
            Text("« \(tache.title) » sera supprimée pour de bon.")
        }
    }
}
