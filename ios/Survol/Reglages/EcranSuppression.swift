import SurvolKit
import SwiftUI

/// Supprimer le compte (App Store 5.1.1(v)) : ce qui part, une dernière confirmation, puis le serveur efface et
/// l'iPhone aussi. La route `POST /compte/suppression` est à écrire côté serveur (lot S3).
struct EcranSuppression: View {
    let session: Session
    let modele: ModeleReglages

    @State private var motDePasse = ""
    /// `a_mot_de_passe` de `GET /moi` : vrai, faux, ou `nil` tant que le serveur ne le dit pas.
    @State private var exige: Bool?
    @State private var demande = false
    @State private var enCours = false
    @State private var refus: String?

    /// Un compte qui a un mot de passe doit le saisir ; sans mot de passe (Microsoft), le serveur regarde la connexion.
    static func pret(exige: Bool?, saisie: String) -> Bool {
        exige == true ? !saisie.isEmpty : true
    }

    /// Le message du serveur dit quoi faire (mot de passe, connexion trop ancienne) : on le montre tel quel.
    static func texte(_ erreur: ErreurSurvol) -> String {
        if case .refus(_, let message) = erreur { return message }
        return erreur.phrase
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
                Text("Avant de supprimer, garde une copie de ce qui compte : l’archive se télécharge depuis Safari. Les espaces que tu as rejoints n’y sont pas.")
            }
            if exige != false {
                Section {
                    SecureField("Mot de passe", text: $motDePasse)
                        .textContentType(.password)
                        .submitLabel(.done)
                } footer: {
                    Text(exige == true
                        ? "Entre ton mot de passe pour confirmer."
                        : "Entre ton mot de passe pour confirmer. Si ton compte n’en a pas (connexion Microsoft), laisse ce champ vide : ta connexion doit dater de moins de 10 minutes.")
                }
            } else {
                Section {} footer: {
                    Text("Pour confirmer, ta connexion doit dater de moins de 10 minutes. Si Survol te demande de te reconnecter, déconnecte-toi, reconnecte-toi, puis reviens ici.")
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
                .disabled(enCours || modele.horsLigne || !Self.pret(exige: exige, saisie: motDePasse))
                .confirmationDialog("Supprimer ton compte pour de bon ?", isPresented: $demande, titleVisibility: .visible) {
                    Button("Supprimer mon compte", role: .destructive) { Task { await supprimer() } }
                    Button("Annuler", role: .cancel) {}
                } message: {
                    Text("Tout est effacé tout de suite. Tu ne pourras pas revenir en arrière.")
                }
            } footer: {
                if let refus {
                    Label(refus, systemImage: "exclamationmark.circle")
                        .foregroundStyle(Jeton.danger)
                } else if modele.horsLigne {
                    Text("Hors connexion : la suppression demande le réseau.")
                }
            }
        }
        .accessibilityIdentifier("ecran-suppression")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .navigationTitle("Supprimer le compte")
        .navigationBarTitleDisplayMode(.inline)
        .task { exige = await modele.exigeUnMotDePasse() }
    }

    private func supprimer() async {
        enCours = true
        refus = nil
        let erreur = await modele.supprimerLeCompte(motDePasse: motDePasse)
        enCours = false
        if let erreur { refus = Self.texte(erreur) }
    }
}
