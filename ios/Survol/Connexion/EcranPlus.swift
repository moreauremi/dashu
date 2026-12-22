import SwiftUI

/// Plus, en attendant les Réglages (lot R) : le compte ouvert, et « Se déconnecter ».
struct EcranPlus: View {
    let session: Session
    let espaces: EspaceActif

    var body: some View {
        NavigationStack {
            List {
                if let moi = espaces.moi {
                    Section("Compte") {
                        VStack(alignment: .leading) {
                            Text(moi.nom).font(.headline).foregroundStyle(Jeton.texte)
                            Text(moi.email).font(.subheadline).foregroundStyle(Jeton.texte2)
                            if let ecole = moi.ecole {
                                Text(ecole).font(.subheadline).foregroundStyle(Jeton.texte2)
                            }
                        }
                        .accessibilityElement(children: .combine)
                    }
                }
                Section { BoutonDeconnexion(session: session) }
            }
            .accessibilityIdentifier("ecran-plus")
            .scrollContentBackground(.hidden)
            .background(Jeton.fond)
            .navigationTitle("Plus")
        }
    }
}
