import SurvolKit
import SwiftUI

/// Une feuille qui change une chose : des champs, « Enregistrer », et le refus du serveur sous les champs.
struct FeuilleReglage<Champs: View>: View {
    let titre: String
    let pret: Bool
    /// Rend ce qu'il faut dire en cas de refus ; `nil` ferme la feuille.
    let enregistrer: @MainActor () async -> String?
    @ViewBuilder let champs: () -> Champs

    @State private var envoi = false
    @State private var refus: String?
    @Environment(\.dismiss) private var fermer

    var body: some View {
        NavigationStack {
            Form {
                Group {
                    champs()
                    if let refus {
                        Section { LigneRefus(texte: refus) }
                    }
                }
                .listRowBackground(Jeton.carteFeuille)
            }
            .disabled(envoi)
            .animation(.default, value: refus)
            .fondDeFeuille()
            .navigationTitle(titre)
            .navigationBarTitleDisplayMode(.inline)
            .hautDePage()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(role: .close) { fermer() }.tint(Jeton.texte).disabled(envoi)
                }
                ToolbarItem(placement: .confirmationAction) {
                    if envoi {
                        ProgressView().accessibilityLabel("Enregistrement en cours")
                    } else {
                        Button("Enregistrer") { Task { await envoyer() } }.buttonStyle(.plein).disabled(!pret)
                    }
                }
            }
        }
        .sensoryFeedback(.error, trigger: refus) { _, refus in refus != nil }
        .interactiveDismissDisabled(envoi)
        .presentationDragIndicator(.visible)
    }

    private func envoyer() async {
        envoi = true
        refus = nil
        refus = await enregistrer()
        envoi = false
        if refus == nil { fermer() }
    }
}

/// Un refus, montré et lu par VoiceOver.
struct LigneRefus: View {
    let texte: String

    var body: some View {
        Label(texte, systemImage: "exclamationmark.circle")
            .font(.subheadline)
            .foregroundStyle(Jeton.danger)
            .task(id: texte) { AccessibilityNotification.Announcement(texte).post() }
    }
}

struct FeuilleIdentite: View {
    let modele: ModeleCompte
    let reglages: ModeleReglages
    let espaces: EspaceActif

    @State private var prenom: String
    @State private var nom: String
    @FocusState private var champ: Champ?

    private enum Champ { case prenom, nom }

    /// La limite du serveur (`NAME_MAX_CHARS`).
    static let maximum = 40

    init(modele: ModeleCompte, reglages: ModeleReglages, espaces: EspaceActif) {
        self.modele = modele
        self.reglages = reglages
        self.espaces = espaces
        _prenom = State(initialValue: reglages.reglages?.first_name ?? "")
        _nom = State(initialValue: reglages.reglages?.last_name ?? "")
    }

    var body: some View {
        FeuilleReglage(titre: "Prénom et nom", pret: max(prenom.count, nom.count) <= Self.maximum, enregistrer: enregistrer) {
            Section {
                TextField("Prénom", text: $prenom)
                    .textContentType(.givenName)
                    .focused($champ, equals: .prenom)
                    .submitLabel(.next)
                    .onSubmit { champ = .nom }
                TextField("Nom", text: $nom)
                    .textContentType(.familyName)
                    .focused($champ, equals: .nom)
            } footer: {
                Text("\(Self.maximum) caractères au plus pour chacun.").foregroundStyle(Jeton.texte2)
            }
        }
        .onAppear { champ = .prenom }
    }

    private func enregistrer() async -> String? {
        if let refus = await modele.nommer(prenom: prenom, nom: nom) { return refus }
        await reglages.charger()
        await espaces.charger()
        return nil
    }
}

struct FeuilleNomUtilisateur: View {
    let modele: ModeleCompte
    @State private var nom: String
    @FocusState private var saisie: Bool

    init(modele: ModeleCompte) {
        self.modele = modele
        _nom = State(initialValue: modele.compte?.nom_utilisateur ?? "")
    }

    var body: some View {
        FeuilleReglage(titre: "Nom d’utilisateur", pret: pret, enregistrer: { await modele.choisirNomUtilisateur(nom) }) {
            Section {
                TextField("Nom d’utilisateur", text: $nom)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .keyboardType(.asciiCapable)
                    .focused($saisie)
                    .disabled(modele.compte?.nom_modifiable_le != nil)
            } footer: {
                if let quand = modele.compte?.nom_modifiable_le {
                    Text("Tu pourras en changer à partir du \(quand.jour.jourEtMois) \(String(quand.jour.annee)).").foregroundStyle(Jeton.texte2)
                } else {
                    Text("3 à 24 signes : lettres minuscules, chiffres, point, tiret, tiret bas. Tu pourras en changer de nouveau 30 jours après.").foregroundStyle(Jeton.texte2)
                }
            }
        }
        .onAppear { saisie = modele.compte?.nom_modifiable_le == nil }
    }

    private var pret: Bool {
        modele.compte?.nom_modifiable_le == nil && !nom.isEmpty && nom != modele.compte?.nom_utilisateur
    }
}

struct FeuilleMotDePasse: View {
    let session: Session
    let modele: ModeleCompte
    let email: String

    @State private var actuel = ""
    @State private var nouveau = ""
    @State private var confirmation = ""
    @FocusState private var champ: Champ?

    private enum Champ { case actuel, nouveau, confirmation }

    private var manque: String? { NouveauMotDePasse.manque(actuel: actuel, nouveau: nouveau, confirmation: confirmation) }

    var body: some View {
        FeuilleReglage(titre: "Mot de passe", pret: manque == nil, enregistrer: enregistrer) {
            Section {
                // Le trousseau d'Apple range le nouveau mot de passe avec cette adresse.
                TextField("Adresse e-mail", text: .constant(email))
                    .textContentType(.username)
                    .foregroundStyle(Jeton.texte2)
                    .disabled(true)
                SecureField("Mot de passe actuel", text: $actuel)
                    .textContentType(.password)
                    .focused($champ, equals: .actuel)
                    .submitLabel(.next)
                    .onSubmit { champ = .nouveau }
            }
            Section {
                SecureField("Nouveau mot de passe", text: $nouveau)
                    .textContentType(.newPassword)
                    .focused($champ, equals: .nouveau)
                    .submitLabel(.next)
                    .onSubmit { champ = .confirmation }
                SecureField("Nouveau, encore une fois", text: $confirmation)
                    .textContentType(.newPassword)
                    .focused($champ, equals: .confirmation)
            } footer: {
                VStack(alignment: .leading, spacing: 8) {
                    // Seulement une fois la saisie commencée : la feuille ne s'ouvre pas sur un reproche.
                    if let manque, !nouveau.isEmpty { Text(manque).foregroundStyle(Jeton.texte2) } else { Text("\(NouveauMotDePasse.minimum) caractères au moins.").foregroundStyle(Jeton.texte2) }
                    Text("Tous tes autres appareils seront déconnectés. Cet iPhone reste connecté.").foregroundStyle(Jeton.texte2)
                }
            }
            if modele.sansCode {
                Section { LigneExterne(titre: "Ouvrir mon compte sur le site", adresse: PagesDuSite.url("/settings/compte", serveur: session.serveur)) }
            }
        }
        .onAppear { champ = .actuel }
    }

    private func enregistrer() async -> String? { await modele.changerMotDePasse(actuel: actuel, nouveau: nouveau) }
}
