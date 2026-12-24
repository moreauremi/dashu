import SurvolKit
import SwiftUI

/// Créer ou modifier une candidature, en feuille. Seul l'organisme est obligatoire.
struct FormulaireCandidature: View {
    let modele: ModeleCandidatures
    let session: Session
    /// Absente : une nouvelle candidature.
    let candidature: Candidature?

    private let avant: SaisieCandidature
    @State private var saisie: SaisieCandidature
    @State private var envoi = false
    @State private var erreur: String?
    @FocusState private var clavier: Bool
    @Environment(\.dismiss) private var fermer

    /// `exemple` : déjà saisi, donc prêt à s'ajouter ou à se corriger.
    init(modele: ModeleCandidatures, session: Session, candidature: Candidature?, exemple: SaisieCandidature? = nil) {
        self.modele = modele
        self.session = session
        self.candidature = candidature
        avant = SaisieCandidature(candidature)
        _saisie = State(initialValue: exemple ?? avant)
    }

    var body: some View {
        NavigationStack {
            Form {
                Group {
                    offre
                    suivi
                    contact
                    Section("Note") {
                        TextField("Ajouter une note", text: $saisie.note, axis: .vertical).lineLimit(4...)
                    }
                }
                .listRowBackground(Jeton.carteFeuille)
            }
            .fondDeFeuille()
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle(candidature == nil ? "Nouvelle candidature" : "Modifier")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(role: .close) { fermer() }.tint(Jeton.texte)
                }
                ToolbarItem(placement: .confirmationAction) {
                    if envoi {
                        ProgressView().accessibilityLabel("Enregistrement en cours")
                    } else {
                        Button(candidature == nil ? "Ajouter" : "Enregistrer", action: enregistrer)
                            .buttonStyle(.plein)
                            .disabled(!saisie.valable || saisie == avant)
                    }
                }
            }
        }
        // Une saisie ne part pas d'un geste de travers.
        .interactiveDismissDisabled(envoi || saisie != avant)
        .onAppear { clavier = candidature == nil }
    }

    private var offre: some View {
        Section {
            TextField("Entreprise ou école", text: $saisie.organization).focused($clavier)
            TextField("Poste ou formation", text: $saisie.position)
            TextField("Lien de l’offre", text: $saisie.link)
                .keyboardType(.URL)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
        } header: {
            Text("Offre")
        } footer: {
            if let erreur { Text(erreur).foregroundStyle(Jeton.danger) }
        }
    }

    private var suivi: some View {
        Section("Suivi") {
            Picker("Étape", selection: $saisie.stage) {
                ForEach(EtapeCandidature.allCases, id: \.self) { Text($0.titre) }
            }
            JourFacultatif(titre: "Envoyée", date: "Date d’envoi", jour: $saisie.sent_on)
            JourFacultatif(titre: "Entretien", date: "Jour de l’entretien", jour: $saisie.interview_on)
            if saisie.interview_on != nil {
                Toggle("Heure de l’entretien", isOn: Binding(
                    get: { saisie.interview_at != nil },
                    set: { saisie.interview_at = $0 ? Self.heureProposee : nil }
                ).animation())
                if let heure = saisie.interview_at {
                    ChampHeure(titre: "À", heure: Binding(
                        get: { saisie.interview_at ?? heure },
                        set: { saisie.interview_at = $0 }
                    ))
                }
            }
            JourFacultatif(titre: "Réponse reçue", date: "Date de la réponse", jour: $saisie.answered_on)
        }
    }

    private var contact: some View {
        Section {
            TextField("Nom", text: $saisie.contact_name).textInputAutocapitalization(.words)
            TextField("E-mail", text: $saisie.contact_email)
                .keyboardType(.emailAddress)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
        } header: {
            Text("Contact (facultatif)")
        } footer: {
            VStack(alignment: .leading, spacing: 4) {
                Text("Ne les note que si tu en as besoin. Visibles de toi seul, effacés avec la candidature.").foregroundStyle(Jeton.texte2)
                Link("Confidentialité", destination: PagesDuSite.url("/confidentialite", serveur: session.serveur))
                    .frame(minHeight: 44)
            }
        }
    }

    private static let heureProposee = Heure(heure: 10, minute: 0)

    private func enregistrer() {
        guard saisie.valable, !envoi else { return }
        envoi = true
        erreur = nil
        Task {
            let echec = await modele.enregistrer(saisie.corps(depuis: avant), candidature)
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

/// Un interrupteur, puis la date : aujourd'hui pour commencer.
private struct JourFacultatif: View {
    let titre: String
    let date: String
    @Binding var jour: Jour?

    var body: some View {
        Toggle(titre, isOn: Binding(
            get: { jour != nil },
            set: { jour = $0 ? Paris.jour(Date()) : nil }
        ).animation())
        if let choisi = jour {
            ChampJour(titre: date, jour: Binding(get: { jour ?? choisi }, set: { jour = $0 }))
        }
    }
}
