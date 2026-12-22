import AuthenticationServices
import SurvolKit
import SwiftUI

/// Supprimer le compte (App Store 5.1.1(v)) : ce qui part, une dernière confirmation, Face ID ou le code, puis le
/// serveur efface et l'iPhone aussi (`ModeleCompte.supprimer`).
struct EcranSuppression: View {
    let session: Session

    @State private var modele: ModeleCompte
    @State private var motDePasse = ""
    @State private var demande = false
    @State private var enCours = false
    @State private var refus: String?
    @Environment(\.webAuthenticationSession) private var fenetre

    init(session: Session) {
        self.session = session
        _modele = State(initialValue: ModeleCompte(session: session))
    }

    /// Un compte qui a un mot de passe doit le saisir ; `nil` : le serveur ne l'a pas encore dit.
    static func pret(exige: Bool?, saisie: String) -> Bool {
        guard let exige else { return false }
        return !exige || !saisie.isEmpty
    }

    var body: some View {
        List {
            Section {
                VStack(alignment: .leading, spacing: 8) {
                    Label {
                        Text("C’est définitif.").font(.headline)
                    } icon: {
                        Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(Jeton.danger)
                    }
                    Text("Tes espaces, tes notes, tes tâches, tes fichiers et tes agendas sont effacés tout de suite, puis des sauvegardes au plus tard 30 jours après. Les données gardées sur cet iPhone sont effacées aussi.")
                    Text("Ce que tu as créé dans l’espace partagé de quelqu’un d’autre y reste, au nom du propriétaire de l’espace. Si tu as partagé un espace, il disparaît aussi pour ses membres.")
                    Text("Si Google Agenda est relié, la permission est retirée chez Google ; les rendez-vous déjà copiés dans Google Agenda y restent.")
                }
                .foregroundStyle(Jeton.texte)
                .accessibilityElement(children: .combine)
            }
            Section {
                LigneExterne(
                    titre: "Exporter mes données",
                    symbole: "square.and.arrow.down",
                    adresse: PagesDuSite.url("/settings/donnees", serveur: session.serveur)
                )
            } footer: {
                Text("Avant de supprimer, garde une copie de ce qui compte : l’archive se télécharge depuis Safari. Les espaces que tu as rejoints n’y sont pas.").foregroundStyle(Jeton.texte2)
            }
            if let titulaire = modele.titulaire {
                if titulaire.a_mot_de_passe {
                    Section {
                        SecureField("Mot de passe", text: $motDePasse)
                            .textContentType(.password)
                            .submitLabel(.done)
                    } footer: {
                        Text("Entre ton mot de passe pour confirmer.").foregroundStyle(Jeton.texte2)
                    }
                } else {
                    Section {} footer: {
                        Text("Pour confirmer, la page de Survol va s’ouvrir : reconnecte-toi avec ce compte.").foregroundStyle(Jeton.texte2)
                    }
                }
            } else if let echec = modele.echec {
                Section {
                    Text(echec).foregroundStyle(Jeton.texte)
                    Button("Réessayer") { Task { await modele.chargerTitulaire() } }
                }
            }
            Section {
                Button(role: .destructive) { demande = true } label: {
                    HStack {
                        if enCours { ProgressView() }
                        Text("Supprimer mon compte")
                    }
                    .frame(maxWidth: .infinity)
                }
                .disabled(enCours || !Self.pret(exige: modele.titulaire?.a_mot_de_passe, saisie: motDePasse))
                .confirmationDialog("Supprimer ton compte pour de bon ?", isPresented: $demande, titleVisibility: .visible) {
                    Button("Supprimer mon compte", role: .destructive) { Task { await supprimer() } }
                    Button("Annuler", role: .cancel) {}
                } message: {
                    Text("Tout est effacé tout de suite. Tu ne pourras pas revenir en arrière.")
                }
            }
            if let refus {
                Section {
                    LigneRefus(texte: refus)
                    if modele.sansCode {
                        LigneExterne(titre: "Supprimer mon compte sur le site", adresse: PagesDuSite.url("/settings/donnees", serveur: session.serveur))
                    }
                }
            }
        }
        .accessibilityIdentifier("ecran-suppression")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .navigationTitle("Supprimer le compte")
        .navigationBarTitleDisplayMode(.inline)
        .hautDePage()
        .animation(.default, value: refus)
        .sensoryFeedback(.error, trigger: refus) { _, refus in refus != nil }
        .onAppear { modele.amorcer() }
        .task { await modele.chargerTitulaire() }
    }

    private func supprimer() async {
        enCours = true
        refus = nil
        refus = await modele.supprimer(motDePasse: motDePasse) { try await session.demanderCode(fenetre, reauth: true) }
        enCours = false
    }
}
