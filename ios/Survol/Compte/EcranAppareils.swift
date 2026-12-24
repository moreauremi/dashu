import SurvolKit
import SwiftUI

/// Où le compte est ouvert, et de quoi déconnecter un appareil perdu.
struct EcranAppareils: View {
    let session: Session
    @State private var modele: ModeleCompte
    @State private var aRetirer: Appareil?
    @State private var enCours: String?
    @State private var refus: String?

    init(session: Session) {
        self.session = session
        _modele = State(initialValue: ModeleCompte(session: session))
    }

    var body: some View {
        List {
            if let refus {
                Section {
                    LigneRefus(texte: refus)
                    if modele.sansCode {
                        LigneExterne(titre: "Ouvrir mes appareils sur le site", adresse: PagesDuSite.url("/settings/compte#appareils", serveur: session.serveur))
                    }
                }
            }
            if let appareils = modele.appareils {
                Section {
                    ForEach(appareils) { ligne($0) }
                } footer: {
                    Text("Tu ne reconnais pas un appareil ? Déconnecte-le, puis change ton mot de passe.").foregroundStyle(Jeton.texte2)
                }
            } else if let echec = modele.echec {
                Section {
                    Text(echec).foregroundStyle(Jeton.texte)
                    Button("Réessayer") { Task { await modele.chargerAppareils() } }
                }
            } else {
                // La première fois seulement : la forme de la liste, pas une roue.
                Section {
                    ForEach(0..<3, id: \.self) { _ in
                        Label {
                            VStack(alignment: .leading) {
                                Text("Safari sur Mac")
                                Text("Vu le 12 janvier 2027").font(.subheadline)
                            }
                        } icon: {
                            Image(systemName: "globe")
                        }
                    }
                }
                .redacted(reason: .placeholder)
                .accessibilityHidden(true)
            }
        }
        .accessibilityIdentifier("ecran-appareils")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .navigationTitle("Appareils connectés")
        .navigationBarTitleDisplayMode(.inline)
        .hautDePage()
        .animation(.default, value: refus)
        .onAppear { modele.amorcerLesAppareils() }
        .task { await modele.chargerAppareils() }
        .refreshable { await modele.chargerAppareils() }
        .confirmationDialog(
            "Déconnecter « \(aRetirer?.nom ?? "") » ?",
            isPresented: Binding(get: { aRetirer != nil }, set: { if !$0 { aRetirer = nil } }),
            titleVisibility: .visible,
            presenting: aRetirer
        ) { appareil in
            Button("Déconnecter", role: .destructive) { Task { await retirer(appareil) } }
            Button("Annuler", role: .cancel) {}
        } message: { _ in
            Text("Il faudra s’y reconnecter pour revoir ton compte.")
        }
    }

    private func ligne(_ appareil: Appareil) -> some View {
        HStack(spacing: 12) {
            Label {
                VStack(alignment: .leading) {
                    Text(appareil.nom).foregroundStyle(Jeton.texte)
                    Text(appareil.courant ? "Utilisé en ce moment" : "Vu le \(appareil.vu_le.jour.jourEtMois) \(String(appareil.vu_le.jour.annee))")
                        .font(.subheadline)
                        .foregroundStyle(Jeton.texte2)
                }
            } icon: {
                Image(systemName: appareil.sorte == "telephone" ? "iphone" : "globe").foregroundStyle(Jeton.texte)
            }
            .accessibilityElement(children: .combine)
            Spacer(minLength: 8)
            if enCours == appareil.id {
                ProgressView().accessibilityLabel("Déconnexion en cours")
            } else if !appareil.courant {
                Button("Déconnecter", systemImage: "xmark.circle") { aRetirer = appareil }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.borderless)
                    .foregroundStyle(Jeton.danger)
                    .frame(minWidth: 44, minHeight: 44)
                    .disabled(enCours != nil)
                    .accessibilityLabel("Déconnecter \(appareil.nom)")
            }
        }
    }

    private func retirer(_ appareil: Appareil) async {
        enCours = appareil.id
        refus = nil
        refus = await modele.retirer(appareil)
        enCours = nil
    }
}
