import SurvolKit
import SwiftUI

/// Révisions : la séance du jour, puis les paquets de fiches.
struct EcranRevisions: View {
    let session: Session
    let espaces: EspaceActif

    @State private var modele: ModeleRevisions
    @State private var enSeance = false
    @State private var nouveau = false

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
        _modele = State(initialValue: ModeleRevisions(session: session, espaces: espaces))
    }

    /// Un espace choisi ailleurs ou un réveil : la séance change.
    private struct Demande: Equatable {
        let reveils: Int
        let espace: String
        let compte: Int?
    }

    var body: some View {
        NavigationStack {
            List {
                if modele.chargement == .pret, !premiereFois {
                    Section { seance }
                    if !modele.paquets.isEmpty {
                        Section(entete: "Paquets") {
                            ForEach(modele.paquets) { paquet in
                                NavigationLink(value: paquet.id) {
                                    LignePaquet(
                                        paquet: paquet,
                                        espace: espaces.slug == EspaceActif.ensemble ? espaces.espace(paquet.space) : nil
                                    )
                                }
                            }
                        }
                    }
                }
            }
            .accessibilityIdentifier("ecran-revisions")
            .listStyle(.insetGrouped)
            .scrollContentBackground(.hidden)
            .background(Jeton.fond)
            .contentMargins(.bottom, 88, for: .scrollContent)
            .overlay { etatVide }
            .bandeauHorsLigne(modele.horsLigne)
            .overlay(alignment: .bottomTrailing) {
                if modele.peutModifier, modele.chargement == .pret, !premiereFois {
                    BoutonPlus(titre: "Nouveau paquet") { nouveau = true }
                        .padding(.trailing)
                        .padding(.bottom, modele.avis == nil ? 12 : 76)
                        .animation(.snappy, value: modele.avis == nil)
                }
            }
            .refreshable { await modele.charger() }
            .navigationTitle("Révisions")
            .choixEspace(espaces)
            .navigationDestination(for: Int.self) { EcranPaquet(id: $0, modele: modele, espaces: espaces) }
        }
        .overlay(alignment: .bottom) { VueAvis(avis: $modele.avis) }
        .sheet(isPresented: $nouveau) { FeuillePaquet(paquet: nil, modele: modele, espaces: espaces) }
        .fullScreenCover(isPresented: $enSeance) {
            modele.relireLaSeance()
            Task { await modele.charger() }
        } content: {
            EcranSeance(modele: modele)
        }
        .onAppear { modele.montrerLaCopie() }
        .task(id: Demande(reveils: session.reveils, espace: espaces.slug, compte: espaces.moi?.id)) {
            // Jamais sous une séance ouverte : ses fiches ne bougent pas.
            if !enSeance { await modele.charger() }
        }
    }

    private var premiereFois: Bool { modele.chargement == .pret && modele.aucunPaquet && modele.peutModifier }

    @ViewBuilder
    private var seance: some View {
        let nombre = modele.aFaire.count
        let reprise = modele.interrompue?.seance
        VStack(alignment: .leading, spacing: 12) {
            Text(reprise != nil ? "Séance en cours" : nombre == 0 ? "Rien à revoir pour l’instant" : nombre == 1 ? "1 fiche à revoir" : "\(nombre) fiches à revoir")
                .font(.title2.weight(.semibold))
                .monospacedDigit()
                .contentTransition(.numericText(value: Double(nombre)))
                .foregroundStyle(Jeton.texte)
            if nombre == 0 {
                Text(modele.paquets.isEmpty ? "Crée un paquet pour commencer." : "Tes fiches reviennent au bon moment, ou dès que tu en ajoutes.")
                    .font(.subheadline)
                    .foregroundStyle(Jeton.texte2)
            } else {
                if let reprise {
                    Text("Tu en es à la fiche \(reprise.faites + 1) sur \(reprise.fiches.count).")
                        .font(.subheadline)
                        .monospacedDigit()
                        .foregroundStyle(Jeton.texte2)
                }
                Button { enSeance = true } label: {
                    Text(reprise == nil ? "Commencer" : "Reprendre").fontWeight(.semibold).frame(maxWidth: .infinity, minHeight: 32)
                }
                .buttonStyle(.plein)
                .disabled(!modele.peutReviser)
            }
            if espaces.lectureSeule {
                Label(espaces.moi?.message ?? "Ton compte est en lecture seule.", systemImage: "lock")
                    .font(.footnote)
                    .foregroundStyle(Jeton.texte2)
            }
        }
        .padding(.vertical, 8)
    }

    @ViewBuilder
    private var etatVide: some View {
        if case .echec(let erreur) = modele.chargement {
            ContentUnavailableView {
                Label("Tes fiches ne s’affichent pas", systemImage: "wifi.exclamationmark")
            } description: {
                Text(erreur.phraseDEcran)
            } actions: {
                Button("Réessayer") { Task { await modele.charger() } }.buttonStyle(.plein)
            }
        } else if premiereFois {
            PremierPas(phrase: "Une question d’un côté, la réponse de l’autre. Survol te les repose au bon moment.", bouton: "Créer un paquet") {
                nouveau = true
            } exemple: {
                CarteAEssayer()
            }
        } else if modele.chargement == .premier {
            AttenteDiscrete()
        }
    }
}

private struct LignePaquet: View {
    let paquet: Paquet
    /// Seulement dans la vue d'ensemble.
    let espace: Espace?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(paquet.name).foregroundStyle(Jeton.texte)
            HStack(spacing: 6) {
                if let espace {
                    PointEspace(couleur: espace.color)
                    Text(espace.name)
                    Text("·").accessibilityHidden(true)
                }
                Text(detail).monospacedDigit().contentTransition(.numericText())
            }
            .font(.subheadline)
            .foregroundStyle(Jeton.texte2)
        }
        .accessibilityElement(children: .combine)
    }

    private var detail: String {
        let total = paquet.cards == 0 ? "Aucune fiche" : paquet.cards == 1 ? "1 fiche" : "\(paquet.cards) fiches"
        let aVoir = paquet.due + paquet.new
        return aVoir == 0 ? total : "\(total), \(aVoir) à voir"
    }
}
