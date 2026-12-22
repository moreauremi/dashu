import SurvolKit
import SwiftUI

/// L'ajout rapide : un titre et Ajouter. Le reste est facultatif, et déjà rempli au plus probable.
struct FeuilleNouvelleTache: View {
    let modele: ModeleTaches
    let espaces: EspaceActif

    @State private var titre = ""
    @State private var echeance = Echeance(jour: Paris.jour(Date()))
    @State private var priorite = PrioriteTache.normal
    @State private var espace: String
    @State private var envoi = false
    @State private var erreur: String?
    @FocusState private var saisie: Bool
    @Environment(\.dismiss) private var fermer

    init(modele: ModeleTaches, espaces: EspaceActif) {
        self.modele = modele
        self.espaces = espaces
        _espace = State(initialValue: espaces.slug)
    }

    var body: some View {
        NavigationStack {
            Form {
                Group {
                    Section {
                        TextField("Quoi faire ?", text: $titre)
                            .focused($saisie)
                            .submitLabel(.done)
                            .onSubmit(ajouter)
                    } footer: {
                        if let erreur { Text(erreur).foregroundStyle(Jeton.danger) }
                    }
                    SectionEcheance(echeance: $echeance)
                    Section {
                        ChoixPriorite(priorite: $priorite)
                        ChoixDeLEspace(espaces: espaces, slug: $espace)
                    }
                }
                .listRowBackground(Jeton.carteFeuille)
            }
            .fondDeFeuille()
            .navigationTitle("Nouvelle tâche")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(role: .close) { fermer() }.tint(Jeton.texte)
                }
                ToolbarItem(placement: .confirmationAction) {
                    if envoi {
                        ProgressView().accessibilityLabel("Ajout en cours")
                    } else {
                        Button("Ajouter", action: ajouter).disabled(!pret)
                    }
                }
            }
        }
        .presentationDetents([.medium, .large])
        // Un texte tapé ne part pas d'un geste de travers.
        .interactiveDismissDisabled(envoi || pret)
        .onAppear { saisie = true }
    }

    private var pret: Bool { !titre.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    private func ajouter() {
        guard pret, !envoi else { return }
        envoi = true
        erreur = nil
        let nouvelle = NouvelleTache(
            title: titre.trimmingCharacters(in: .whitespacesAndNewlines),
            space: espace,
            due_date: echeance.jour,
            due_time: echeance.heure,
            priority: priorite
        )
        Task {
            let echec = await modele.creer(nouvelle)
            envoi = false
            if let echec {
                erreur = echec.phrase
                AccessibilityNotification.Announcement(echec.phrase).post()
            } else {
                fermer()
            }
        }
    }
}
