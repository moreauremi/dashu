import SurvolKit
import SwiftUI

/// L'ajout rapide. Retour ajoute et attend la suivante, clavier ouvert ; Retour sur une ligne vide ferme.
/// Le jour, la priorité et l'espace restent pour la suivante.
struct FeuilleNouvelleTache: View {
    let modele: ModeleTaches
    let espaces: EspaceActif

    @State private var titre = ""
    @State private var echeance = Echeance(jour: Paris.jour(Date()))
    @State private var priorite = PrioriteTache.normal
    @State private var espace: String
    @State private var ajoutees = 0
    @State private var refusee = false
    @FocusState private var saisie: Bool
    @Environment(\.dismiss) private var fermer

    /// `TASK_MAX_CHARS` du serveur.
    private static let maximum = 200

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
                        // Sur plusieurs lignes, Retour n'enlève pas le clavier : on le lit dans le texte.
                        TextField("Quoi faire ?", text: $titre, axis: .vertical)
                            .focused($saisie)
                            .submitLabel(.next)
                            .onChange(of: titre) { _, saisi in lireLeRetour(saisi) }
                    } footer: {
                        suite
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
                    Button("Ajouter") {
                        if ajouter() { fermer() }
                    }
                    .buttonStyle(.plein)
                    .disabled(!pret)
                }
            }
        }
        .presentationDetents([.medium, .large])
        // Un texte tapé ne part pas d'un geste de travers.
        .interactiveDismissDisabled(!propre.isEmpty)
        .onAppear { saisie = true }
    }

    /// Ce que sont devenues les précédentes.
    @ViewBuilder
    private var suite: some View {
        if propre.count > Self.maximum {
            Text("\(Self.maximum) caractères au plus.").foregroundStyle(Jeton.danger)
        } else if refusee {
            Text("Elle n’a pas pu être gardée sur ton iPhone. Réessaie dans un instant.").foregroundStyle(Jeton.danger)
        } else if ajoutees > 0 {
            Text(ajoutees == 1 ? "1 tâche ajoutée" : "\(ajoutees) tâches ajoutées").contentTransition(.numericText())
        }
    }

    private var propre: String { titre.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var pret: Bool { (1...Self.maximum).contains(propre.count) }

    /// Un Retour au bout valide ; un texte collé sur plusieurs lignes tient sur une seule.
    private func lireLeRetour(_ saisi: String) {
        guard saisi.contains(where: \.isNewline) else { return }
        let valide = saisi.last?.isNewline == true
        titre = saisi.split(whereSeparator: \.isNewline).joined(separator: " ")
        guard valide else { return }
        if propre.isEmpty { fermer() } else { ajouter() }
    }

    @discardableResult
    private func ajouter() -> Bool {
        guard pret else { return false }
        let nouvelle = NouvelleTache(title: propre, space: espace, due_date: echeance.jour, due_time: echeance.heure, priority: priorite)
        refusee = !modele.ajouter(nouvelle)
        guard !refusee else { return false }
        AccessibilityNotification.Announcement("« \(propre) » ajoutée").post()
        titre = ""
        withAnimation { ajoutees += 1 }
        return true
    }
}
