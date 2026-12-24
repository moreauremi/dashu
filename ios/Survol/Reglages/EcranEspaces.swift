import SwiftUI

/// Espaces : choisir celui qu'on regarde, changer la couleur des siens. Créer, archiver, inviter : sur le site.
struct EcranEspaces: View {
    let session: Session
    let espaces: EspaceActif

    var body: some View {
        List {
            Section {
                ForEach(espaces.ouverts) { espace in
                    Button { withAnimation(.smooth) { espaces.slug = espace.slug } } label: {
                        HStack(spacing: 12) {
                            PointEspace(couleur: espace.color)
                            VStack(alignment: .leading) {
                                Text(espace.name).foregroundStyle(Jeton.texte)
                                if espace.slug == EspaceActif.ensemble {
                                    Text("Tous tes espaces réunis").font(.subheadline).foregroundStyle(Jeton.texte2)
                                }
                            }
                            Spacer(minLength: 8)
                            if espace.slug == espaces.slug {
                                Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(.tint)
                            }
                        }
                        .contentShape(Rectangle())
                    }
                    .accessibilityAddTraits(espace.slug == espaces.slug ? .isSelected : [])
                }
            } header: {
                EnTete(titre: "Espace actif")
            } footer: {
                Text("C’est l’espace que montrent Tâches, Agenda et Notes.").foregroundStyle(Jeton.texte2)
            }
            let miens = espaces.ouverts.filter(\.mine)
            if !miens.isEmpty {
                Section(entete: "Couleur") {
                    ForEach(miens) { espace in
                        NavigationLink(value: DestinationReglages.couleur(espace.slug)) {
                            HStack(spacing: 12) {
                                PointEspace(couleur: espace.color)
                                Text(espace.name).foregroundStyle(Jeton.texte)
                                Spacer(minLength: 8)
                                Text(EcranCouleur.nom(espace.color)).foregroundStyle(Jeton.texte2)
                            }
                            .accessibilityElement(children: .combine)
                        }
                    }
                }
            }
            Section {
                LigneExterne(
                    titre: "Gérer les espaces",
                    symbole: "person.2",
                    detail: "Créer, archiver, inviter des membres",
                    adresse: PagesDuSite.url("/settings/espaces", serveur: session.serveur)
                )
            }
        }
        .accessibilityIdentifier("ecran-espaces")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .navigationTitle("Espaces")
        .navigationBarTitleDisplayMode(.inline)
        .hautDePage()
    }
}

/// La couleur d'un espace : les six que propose le site (`src/spaces/mod.rs`, `COLORS`).
struct EcranCouleur: View {
    let slug: String
    let espaces: EspaceActif
    let modele: ModeleReglages
    @ScaledMetric(relativeTo: .body) private var pastille: CGFloat = 28

    struct Choix: Identifiable {
        let cle: String
        let nom: String
        var id: String { cle }
    }

    nonisolated static let choix = [
        Choix(cle: "orange", nom: "Orange"),
        Choix(cle: "blue", nom: "Bleu"),
        Choix(cle: "green", nom: "Vert"),
        Choix(cle: "violet", nom: "Violet"),
        Choix(cle: "rose", nom: "Rose"),
        Choix(cle: "teal", nom: "Bleu-vert"),
    ]

    static func nom(_ cle: String) -> String { choix.first { $0.cle == cle }?.nom ?? cle }

    var body: some View {
        let actuelle = espaces.espace(slug)?.color
        List {
            Section {
                ForEach(Self.choix) { choix in
                    Button { choisir(choix.cle) } label: {
                        HStack(spacing: 12) {
                            Circle()
                                .fill(CouleurEspace(cle: choix.cle))
                                .frame(width: pastille, height: pastille)
                                .accessibilityHidden(true)
                            Text(choix.nom).foregroundStyle(Jeton.texte)
                            Spacer(minLength: 8)
                            if choix.cle == actuelle {
                                Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(.tint)
                            }
                        }
                        .contentShape(Rectangle())
                    }
                    .disabled(!modele.peutEcrire)
                    .accessibilityAddTraits(choix.cle == actuelle ? .isSelected : [])
                }
            } footer: {
                Text("La couleur se retrouve sur le site et sur tes autres appareils.").foregroundStyle(Jeton.texte2)
            }
        }
        .accessibilityIdentifier("ecran-couleur")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .navigationTitle(espaces.espace(slug)?.name ?? "Couleur")
        .navigationBarTitleDisplayMode(.inline)
        .hautDePage()
        .sensoryFeedback(.selection, trigger: actuelle)
    }

    private func choisir(_ cle: String) {
        guard modele.peutEcrire, cle != espaces.espace(slug)?.color else { return }
        modele.colorer(slug, cle)
    }
}
