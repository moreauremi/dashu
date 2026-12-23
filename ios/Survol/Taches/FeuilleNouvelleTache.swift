import SurvolKit
import SwiftUI

/// Ce qui ouvre la feuille : vide, ou avec un texte déjà tapé (l'exemple de la première ouverture).
struct DebutDAjout: Identifiable {
    let id = UUID()
    var texte = ""
}

/// L'ajout rapide. Retour ajoute et attend la suivante, clavier ouvert ; Retour sur une ligne vide ferme.
/// Le jour, la priorité et l'espace restent pour la suivante. Une date écrite dans la phrase se propose, sans s'imposer.
struct FeuilleNouvelleTache: View {
    let modele: ModeleTaches
    let espaces: EspaceActif

    @State private var titre: String
    @State private var echeance = Echeance(jour: Paris.jour(Date()))
    @State private var priorite = PrioriteTache.normal
    @State private var espace: String
    @State private var ajoutees = 0
    @State private var refusee = false
    @FocusState private var saisie: Bool
    @Environment(\.dynamicTypeSize) private var tailleDuTexte
    @Environment(\.dismiss) private var fermer

    /// `TASK_MAX_CHARS` du serveur.
    private static let maximum = 200

    init(modele: ModeleTaches, espaces: EspaceActif, texte: String = "") {
        self.modele = modele
        self.espaces = espaces
        _espace = State(initialValue: espaces.slug)
        _titre = State(initialValue: texte)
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
                        if let proposee { ligneProposee(proposee) }
                    } footer: {
                        suite
                    }
                    SectionEcheance(echeance: $echeance, enFeuille: true)
                    Section {
                        ChoixPriorite(priorite: $priorite)
                        ChoixDeLEspace(espaces: espaces, slug: $espace)
                    }
                }
                .listRowBackground(Jeton.carteFeuille)
            }
            .animation(.snappy, value: proposee)
            .fondDeFeuille()
            .safeAreaInset(edge: .bottom, spacing: 0) {
                // En très grand texte, elle prendrait la place du titre : le formulaire suffit.
                if saisie, !tailleDuTexte.isAccessibilitySize {
                    PucesDuClavier(echeance: $echeance, priorite: $priorite, espace: $espace, espaces: espaces)
                }
            }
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

    /// « Rendre le TP demain 14h » : la même tâche, avec sa date et un titre propre.
    private var proposee: DateTapee? {
        guard pret else { return nil }
        let maintenant = Horodatage(date: Date())
        return DateTapee(propre, aujourdhui: maintenant.jour, maintenant: maintenant.heure)
    }

    private func ligneProposee(_ date: DateTapee) -> some View {
        let quand = date.jour.relatif(a: Paris.jour(Date())) + ((date.heure ?? echeance.heure).map { " à \($0)" } ?? "")
        return Button { ajouter(date) } label: {
            Label {
                VStack(alignment: .leading, spacing: 2) {
                    Text("Ajouter pour \(quand)").fontWeight(.semibold).monospacedDigit()
                    Text(date.titre).font(.subheadline).foregroundStyle(Jeton.texte2).lineLimit(1)
                }
            } icon: {
                Image(systemName: "calendar.badge.plus")
            }
        }
        .accessibilityLabel("Ajouter « \(date.titre) » pour \(quand)")
        .accessibilityIdentifier("date-proposee")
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
    private func ajouter(_ date: DateTapee? = nil) -> Bool {
        guard pret else { return false }
        let nom = date?.titre ?? propre
        let nouvelle = NouvelleTache(
            title: nom, space: espace, due_date: date?.jour ?? echeance.jour, due_time: date?.heure ?? echeance.heure, priority: priorite
        )
        refusee = !modele.ajouter(nouvelle)
        guard !refusee else { return false }
        AccessibilityNotification.Announcement("« \(nom) » ajoutée").post()
        titre = ""
        withAnimation { ajoutees += 1 }
        return true
    }
}

/// Le jour, la priorité et l'espace, au-dessus du clavier qui cache le formulaire : un menu les change sans le fermer.
private struct PucesDuClavier: View {
    @Binding var echeance: Echeance
    @Binding var priorite: PrioriteTache
    @Binding var espace: String
    let espaces: EspaceActif

    var body: some View {
        let aujourdhui = Paris.jour(Date())
        let quand = [echeance.jour?.relatif(a: aujourdhui) ?? "sans jour", echeance.heure.map { "\($0)" }].compactMap { $0 }.joined(separator: " à ")
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                puce("Échéance", quand) {
                    ChoixDuJour(echeance: $echeance, aujourdhui: aujourdhui)
                } marque: {
                    Image(systemName: "calendar")
                }
                puce("Priorité", priorite.titre.lowercased()) {
                    ChoixPriorite(priorite: $priorite)
                } marque: {
                    Text("Priorité")
                }
                puce("Espace", espaces.espace(espace)?.name ?? "") {
                    ChoixDeLEspace(espaces: espaces, slug: $espace)
                } marque: {
                    PointEspace(couleur: espaces.espace(espace)?.color ?? "")
                }
            }
            .padding(.horizontal)
        }
        .scrollIndicators(.hidden)
        .scrollClipDisabled()
        .padding(.vertical, 8)
    }

    private func puce(_ nom: String, _ valeur: String, @ViewBuilder choix: () -> some View, @ViewBuilder marque: () -> some View) -> some View {
        Menu {
            choix().pickerStyle(.inline)
        } label: {
            HStack(spacing: 6) {
                marque()
                Text(valeur).monospacedDigit()
            }
            .font(.subheadline)
            .foregroundStyle(Jeton.texte)
            .lineLimit(1)
            .padding(.horizontal, 14)
            .frame(minHeight: 44)
            .contentShape(.capsule)
        }
        .menuOrder(.fixed)
        .buttonStyle(.plain)
        .glassEffect(.regular.interactive(), in: .capsule)
        .accessibilityLabel(nom)
        .accessibilityValue(valeur)
        .accessibilityIdentifier("puce-\(nom)")
    }
}
