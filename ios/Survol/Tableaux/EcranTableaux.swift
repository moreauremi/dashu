import SurvolKit
import SwiftUI

/// Tableaux : les tableaux blancs de l'espace, partagés avec ses membres.
struct EcranTableaux: View {
    let session: Session
    let espaces: EspaceActif

    @State private var modele: ModeleTableaux
    @State private var aRenommer: Tableau?
    @State private var saisie = ""

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
        _modele = State(initialValue: ModeleTableaux(session: session, espaces: espaces))
    }

    var body: some View {
        NavigationStack {
            liste
                .accessibilityIdentifier("ecran-tableaux")
                .listStyle(.insetGrouped)
                .scrollContentBackground(.hidden)
                .background(Jeton.fond)
                .contentMargins(.bottom, 88, for: .scrollContent)
                .overlay { etatVide }
                .bandeauHorsLigne(modele.horsLigne)
                .overlay(alignment: .bottomTrailing) { nouveau }
                .refreshable { await modele.charger() }
                .navigationTitle("Tableaux")
                .choixEspace(espaces)
        }
        // Un tableau ouvert montre l'avis lui-même : une seule fois.
        .overlay(alignment: .bottom) { if modele.ouvert == nil { VueAvis(avis: $modele.avis) } }
        .fullScreenCover(item: $modele.ouvert) {
            Task { await modele.charger() }
        } content: { tableau in
            EcranTableau(modele: modele, tableau: tableau)
        }
        .alert(
            "Renommer le tableau",
            isPresented: Binding(get: { aRenommer != nil }, set: { if !$0 { aRenommer = nil } }),
            presenting: aRenommer
        ) { tableau in
            TextField("Titre", text: $saisie)
            Button("Annuler", role: .cancel) {}
            Button("Renommer") {
                let titre = saisie
                Task { await modele.renommer(tableau.id, titre) }
            }
        }
        .onAppear { modele.montrerLaCopie() }
        .task(id: session.reveils) { if modele.ouvert == nil { await modele.charger() } }
    }

    private var liste: some View {
        List(modele.tableaux) { tableau in
            Button { modele.ouvert = tableau } label: { ligne(tableau) }
                .contextMenu {
                    Button("Ouvrir", systemImage: "eye") { modele.ouvert = tableau }
                    if modele.peutModifier {
                        Button("Renommer", systemImage: "pencil") {
                            saisie = tableau.title
                            aRenommer = tableau
                        }
                        Button("Supprimer", systemImage: "trash", role: .destructive) { supprimer(tableau) }.tint(Jeton.danger)
                    }
                }
                .swipeActions(edge: .trailing) {
                    if modele.peutModifier { Button("Supprimer", systemImage: "trash") { supprimer(tableau) }.tint(Jeton.danger) }
                }
        }
    }

    private func ligne(_ tableau: Tableau) -> some View {
        let espace = espaces.slug == EspaceActif.ensemble ? espaces.espace(tableau.space) : nil
        return VStack(alignment: .leading, spacing: 4) {
            Text(tableau.title).foregroundStyle(Jeton.texte).lineLimit(2)
            HStack(spacing: 6) {
                if let espace {
                    PointEspace(couleur: espace.color)
                    Text(espace.name)
                    Text("·").accessibilityHidden(true)
                }
                Text("Modifié \(tableau.updated_at.jour.relatif(a: Paris.jour(Date())))")
            }
            .font(.subheadline)
            .foregroundStyle(Jeton.texte2)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder
    private var nouveau: some View {
        if modele.peutModifier, !modele.tableaux.isEmpty {
            BoutonPlus(titre: "Nouveau tableau", action: creer)
                .disabled(modele.creation)
                .padding(.trailing)
                .padding(.bottom, modele.avis == nil ? 12 : 76)
                .animation(.snappy, value: modele.avis == nil)
        }
    }

    @ViewBuilder
    private var etatVide: some View {
        if case .echec(let erreur) = modele.chargement {
            ContentUnavailableView {
                Label("Tes tableaux ne s’affichent pas", systemImage: "wifi.exclamationmark")
            } description: {
                Text(erreur.phraseDEcran)
            } actions: {
                Button("Réessayer") { Task { await modele.charger() } }.buttonStyle(.plein)
            }
        } else if modele.chargement == .premier {
            AttenteDiscrete()
        } else if modele.tableaux.isEmpty {
            ContentUnavailableView {
                Label("Aucun tableau", systemImage: Onglet.tableaux.symbole)
            } description: {
                Text(espaces.lectureSeule
                    ? espaces.moi?.message ?? "Ton compte est en lecture seule."
                    : "Dessine un schéma ou colle des post-it, seul ou avec les membres de l’espace.")
            } actions: {
                if modele.peutModifier { Button("Nouveau tableau", action: creer).buttonStyle(.plein).disabled(modele.creation) }
            }
        }
    }

    private func creer() { Task { await modele.creer() } }
    private func supprimer(_ tableau: Tableau) { Task { await modele.supprimer(tableau) } }
}
