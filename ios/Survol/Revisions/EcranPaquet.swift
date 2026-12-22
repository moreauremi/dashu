import SurvolKit
import SwiftUI

/// Un paquet : ses fiches, à ajouter, modifier ou supprimer.
struct EcranPaquet: View {
    let id: Int
    @Bindable var modele: ModeleRevisions
    let espaces: EspaceActif

    @State private var fiches: [Fiche]?
    @State private var echec: ErreurSurvol?
    @State private var saisie: Saisie?
    @State private var reglage = false
    @State private var aSupprimer: Suppression?
    @Environment(\.dismiss) private var fermer

    enum Saisie: Identifiable {
        case nouvelle
        case fiche(Fiche)
        var id: Int { if case .fiche(let fiche) = self { fiche.id } else { 0 } }
        var fiche: Fiche? { if case .fiche(let fiche) = self { fiche } else { nil } }
    }

    private enum Suppression { case paquet, fiche(Fiche) }

    private var paquet: Paquet? { modele.paquet(id) }

    var body: some View {
        List {
            if let fiches, !fiches.isEmpty {
                Section {
                    ForEach(fiches) { fiche in ligne(fiche) }
                } footer: {
                    Text(fiches.count == 1 ? "1 fiche" : "\(fiches.count) fiches")
                }
            }
        }
        .accessibilityIdentifier("ecran-paquet")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .contentMargins(.bottom, 88, for: .scrollContent)
        .overlay { etatVide }
        .overlay(alignment: .bottomTrailing) {
            if modele.peutModifier, fiches != nil {
                BoutonPlus(titre: "Nouvelle fiche") { saisie = .nouvelle }.padding(.trailing).padding(.bottom, 12)
            }
        }
        .navigationTitle(paquet?.name ?? "Paquet")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if modele.peutModifier, let paquet {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu("Actions du paquet", systemImage: "ellipsis") {
                        Button(paquet.can_manage ? "Renommer ou déplacer" : "Renommer", systemImage: "pencil") { reglage = true }
                        if paquet.can_manage {
                            Button("Supprimer le paquet", systemImage: "trash", role: .destructive) { aSupprimer = .paquet }.tint(Jeton.danger)
                        }
                    }
                }
            }
        }
        .sheet(item: $saisie) { saisie in
            FeuilleFiche(paquet: id, fiche: saisie.fiche, modele: modele) { Task { await charger() } }
        }
        .sheet(isPresented: $reglage) { FeuillePaquet(paquet: paquet, modele: modele, espaces: espaces) }
        // La suppression est définitive, pour tout l'espace.
        .confirmationDialog(
            "Supprimer pour de bon ?",
            isPresented: Binding(get: { aSupprimer != nil }, set: { if !$0 { aSupprimer = nil } }),
            titleVisibility: .visible,
            presenting: aSupprimer
        ) { cible in
            Button("Supprimer", role: .destructive) { Task { await supprimer(cible) } }
            Button("Annuler", role: .cancel) {}
        } message: { cible in
            switch cible {
            case .paquet: Text("Le paquet, ses fiches et la progression de tous ses membres seront supprimés.")
            case .fiche(let fiche): Text("« \(fiche.question) » sera supprimée pour tous les membres de l’espace.")
            }
        }
        .task(id: modele.session.reveils) { await charger() }
        .refreshable { await charger() }
    }

    private func ligne(_ fiche: Fiche) -> some View {
        Button { saisie = .fiche(fiche) } label: {
            VStack(alignment: .leading, spacing: 4) {
                Text(fiche.question).foregroundStyle(Jeton.texte).lineLimit(3)
                Text(fiche.answer).font(.subheadline).foregroundStyle(Jeton.texte2).lineLimit(2)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .disabled(!modele.peutModifier)
        .accessibilityHint("Modifier la fiche")
        .swipeActions(edge: .trailing, allowsFullSwipe: false) {
            if modele.peutModifier {
                Button("Supprimer", systemImage: "trash") { aSupprimer = .fiche(fiche) }.tint(Jeton.danger)
            }
        }
    }

    @ViewBuilder
    private var etatVide: some View {
        if let echec, fiches == nil {
            ContentUnavailableView {
                Label("Ces fiches ne s’affichent pas", systemImage: "wifi.exclamationmark")
            } description: {
                Text(echec.phrase)
            } actions: {
                Button("Réessayer") { Task { await charger() } }.buttonStyle(.plein)
            }
        } else if fiches?.isEmpty == true {
            ContentUnavailableView(
                "Aucune fiche",
                systemImage: "rectangle.on.rectangle",
                description: Text("Une question d’un côté, la réponse de l’autre. Pour en importer beaucoup, passe par le site.")
            )
        } else if fiches == nil {
            AttenteDiscrete()
        }
    }

    private func charger() async {
        echec = await modele.fiches(de: id) { recues in
            withAnimation(fiches == nil ? nil : .default) { fiches = recues }
        }
    }

    private func supprimer(_ cible: Suppression) async {
        let chemin = switch cible {
        case .paquet: "/revisions/decks/\(id)"
        case .fiche(let fiche): "/revisions/cards/\(fiche.id)"
        }
        // La fiche s'en va tout de suite ; un refus la rend.
        if case .fiche(let fiche) = cible { withAnimation { fiches?.removeAll { $0.id == fiche.id } } }
        if let erreur = await modele.modifier({ try await $0.supprimer(chemin) }) {
            modele.avis = Avis(texte: erreur.phrase, sorte: .echec)
            await charger()
        } else if case .paquet = cible {
            fermer()
        }
    }
}
