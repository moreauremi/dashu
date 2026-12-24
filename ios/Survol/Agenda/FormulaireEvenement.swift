import SurvolKit
import SwiftUI

/// Créer ou modifier un événement à soi. À poser dans un `NavigationStack`.
struct FormulaireEvenement: View {
    let modele: ModeleAgenda
    let espaces: EspaceActif
    /// Absent : un nouvel événement, au jour montré.
    let evenement: Evenement?
    let termine: () -> Void

    @State private var titre: String
    @State private var lieu: String
    @State private var jour: Jour
    @State private var creneau: Creneau
    @State private var journeeEntiere: Bool
    @State private var espace: String
    @State private var envoi = false
    @State private var erreur: String?
    @FocusState private var saisie: Bool

    /// `debut` : l'heure touchée dans la grille.
    init(modele: ModeleAgenda, espaces: EspaceActif, evenement: Evenement?, debut: Heure? = nil, termine: @escaping () -> Void) {
        self.modele = modele
        self.espaces = espaces
        self.evenement = evenement
        self.termine = termine
        let jour = evenement?.start.jour ?? modele.jour
        let propose = Creneau.propose(pour: jour, maintenant: Horodatage(date: Date()))
        let creneau = if let evenement, !evenement.all_day {
            Creneau(debut: evenement.start.heure, fin: evenement.end.heure)
        } else {
            debut.map(Creneau.dUneHeure) ?? propose
        }
        _titre = State(initialValue: evenement?.title ?? "")
        _lieu = State(initialValue: evenement?.location ?? "")
        _jour = State(initialValue: jour)
        _creneau = State(initialValue: creneau)
        _journeeEntiere = State(initialValue: evenement?.all_day ?? false)
        _espace = State(initialValue: evenement?.space ?? espaces.slug)
    }

    var body: some View {
        Form {
            Group {
                Section {
                    TextField("Titre", text: $titre).focused($saisie)
                    TextField("Lieu", text: $lieu)
                } footer: {
                    if let erreur { Text(erreur).foregroundStyle(Jeton.danger) }
                }
                Section {
                    Toggle("Journée entière", isOn: $journeeEntiere.animation())
                    ChampJour(titre: "Date", jour: $jour)
                    if !journeeEntiere {
                        ChampHeure(titre: "Début", heure: $creneau.debut)
                        ChampHeure(titre: "Fin", heure: $creneau.fin)
                        DureesProposees(creneau: $creneau)
                    }
                } footer: {
                    if !journeeEntiere, !creneau.valable {
                        Text("La fin doit venir après le début.").foregroundStyle(Jeton.danger)
                    }
                }
                Section { ChoixDeLEspace(espaces: espaces, slug: $espace) }
            }
            .listRowBackground(Jeton.carteFeuille)
        }
        .fondDeFeuille()
        .navigationTitle(evenement == nil ? "Nouvel événement" : "Modifier")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                if envoi {
                    ProgressView().accessibilityLabel("Enregistrement en cours")
                } else {
                    Button(evenement == nil ? "Ajouter" : "Enregistrer", action: enregistrer).buttonStyle(.plein).disabled(!pret)
                }
            }
        }
        .interactiveDismissDisabled(envoi || !titrePropre.isEmpty)
        .onAppear { saisie = evenement == nil }
    }

    private var titrePropre: String { titre.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var pret: Bool { !titrePropre.isEmpty && (journeeEntiere || creneau.valable) }

    private func enregistrer() {
        guard pret, !envoi else { return }
        envoi = true
        erreur = nil
        let corps = CorpsEvenement(
            title: titrePropre,
            date: jour,
            start: journeeEntiere ? nil : creneau.debut,
            end: journeeEntiere ? nil : creneau.fin,
            all_day: journeeEntiere,
            location: lieu.trimmingCharacters(in: .whitespacesAndNewlines),
            space: espace
        )
        Task {
            let echec = await modele.enregistrer(corps, id: evenement?.event)
            envoi = false
            if let echec {
                erreur = echec.phrase
                AccessibilityNotification.Announcement(echec.phrase).post()
            } else {
                termine()
            }
        }
    }
}

/// Les durées les plus courantes, en un toucher. Le début reste.
private struct DureesProposees: View {
    @Binding var creneau: Creneau
    @Environment(\.teinte) private var teinte

    private static let durees = [(30, "30 min"), (60, "1 h"), (90, "1 h 30"), (120, "2 h")]

    var body: some View {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                ForEach(Self.durees, id: \.0) { minutes, nom in
                    let choisie = creneau.duree == minutes
                    let voulu = creneau.durant(minutes)
                    Button(nom) { if let voulu { withAnimation { creneau = voulu } } }
                        .buttonStyle(.bordered)
                        .buttonBorderShape(.capsule)
                        .tint(choisie ? teinte : Jeton.texte2)
                        .frame(minHeight: 44)
                        .disabled(voulu == nil)
                        .accessibilityLabel("Durée : \(nom)")
                        .accessibilityAddTraits(choisie ? .isSelected : [])
                }
            }
        }
        .scrollIndicators(.hidden)
        .scrollClipDisabled()
    }
}
