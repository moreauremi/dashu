import SurvolKit
import SwiftUI

/// Plus, le dernier onglet : le compte, l'espace actif, les écrans qui n'ont pas leur place dans la barre,
/// Réglages, Aide et « Se déconnecter ». Mêmes blocs que la page Plus du site, avec les composants du système.
struct EcranPlus<Ecran: View>: View {
    let session: Session
    let espaces: EspaceActif
    @Bindable var reglages: ModeleReglages
    let barre: Barre
    var messagesNonLus = 0
    /// L'écran racine d'un onglet : Plus ouvre ainsi ceux de la barre qui n'y sont pas.
    @ViewBuilder let ecran: (Onglet) -> Ecran

    @State private var ouvert: Onglet?
    #if DEBUG
    @State private var reunion = false
    #endif
    @State private var recherche: ModeleRecherche
    @State private var notesOuvertes: ModeleNotes
    @State private var evenement: Evenement?
    @Namespace private var espaceDeNoms

    init(session: Session, espaces: EspaceActif, reglages: ModeleReglages, barre: Barre, messagesNonLus: Int, @ViewBuilder ecran: @escaping (Onglet) -> Ecran) {
        self.session = session
        self.espaces = espaces
        self.reglages = reglages
        self.barre = barre
        self.messagesNonLus = messagesNonLus
        self.ecran = ecran
        let recherche = ModeleRecherche(session: session, espaces: espaces, taches: nil, agenda: nil)
        let notes = ModeleNotes(session: session, espaces: espaces)
        notes.change = { [weak recherche] in await recherche?.chercher() }
        _recherche = State(initialValue: recherche)
        _notesOuvertes = State(initialValue: notes)
    }

    var body: some View {
        NavigationStack {
            List {
                Section { compte }
                Section(entete: "Espace actif") { espaceActif }
                let autres = RaccourcisBarre.horsBarre(barre.onglets, coupes: espaces.coupes)
                let candidatures = !espaces.coupes.contains("candidatures")
                if !autres.isEmpty || candidatures {
                    Section {
                        ForEach(autres) { onglet in
                            Button { ouvert = onglet } label: {
                                Label(onglet.titre, systemImage: onglet.symbole).foregroundStyle(Jeton.texte)
                            }
                            .badge(onglet == .messages ? messagesNonLus : 0)
                        }
                        if candidatures {
                            NavigationLink(value: DestinationReglages.candidatures) {
                                Label("Candidatures", systemImage: "briefcase").foregroundStyle(Jeton.texte)
                            }
                            // Les autres écrans de cette liste s'ouvrent en feuille, sans flèche.
                            .navigationLinkIndicatorVisibility(.hidden)
                        }
                    } header: {
                        EnTete(titre: "Écrans")
                    } footer: {
                        Text("Les raccourcis de la barre du bas se choisissent dans Réglages › Barre du bas.").foregroundStyle(Jeton.texte2)
                    }
                }
                Section {
                    NavigationLink(value: DestinationReglages.reglages) {
                        Label("Réglages", systemImage: "gearshape").foregroundStyle(Jeton.texte)
                    }
                    LigneExterne(titre: "Aide", symbole: "info.circle", adresse: PagesDuSite.url("/aide", serveur: session.serveur))
                }
                #if DEBUG
                LienReunion(ouvert: $reunion)
                #endif
                Section { BoutonDeconnexion(session: session) }
            }
            .accessibilityIdentifier("ecran-plus")
            .listStyle(.insetGrouped)
            .scrollContentBackground(.hidden)
            .modifier(RecherchePartout(session: session, espaces: espaces, modele: recherche, evenement: $evenement))
            .background(Jeton.fond)
            .navigationTitle("Plus")
            .navigationDestination(for: DestinationReglages.self) { destination($0) }
            .modifier(Ouvertures(
                session: session,
                espaces: espaces,
                taches: recherche.taches,
                agenda: recherche.agenda,
                notes: notesOuvertes,
                evenement: $evenement,
                espaceDeNoms: espaceDeNoms
            ))
        }
        .overlay(alignment: .bottom) {
            VStack(spacing: 0) {
                AvisReunis(taches: recherche.taches, agenda: recherche.agenda, notes: notesOuvertes)
                VueAvis(avis: $reglages.avis)
            }
        }
        // Une tâche cochée depuis la recherche, comme dans l'Accueil.
        .sensoryFeedback(.success, trigger: recherche.taches.terminees)
        // Le widget, un rappel ou l'icône visent un écran absent de la barre.
        .onChange(of: Demandes.partagees.destination, initial: true) { _, destination in
            if let onglet = destination?.onglet, !barre.onglets.contains(onglet) { ouvert = onglet }
        }
        .sheet(item: $ouvert) { onglet in
            ecran(onglet).niveauDeBase().presentationDragIndicator(.visible)
        }
        #if DEBUG
        .fullScreenCover(isPresented: $reunion) { EcranReunion(cache: session.client.dossierDuCache) }
        #endif
    }

    // MARK: Les blocs

    private var compte: some View {
        NavigationLink(value: DestinationReglages.compte) {
            HStack(spacing: 12) {
                PastilleCompte(nom: espaces.moi?.nom ?? "", photo: reglages.photo)
                VStack(alignment: .leading) {
                    Text(espaces.moi?.nom ?? "Compte").font(.headline).foregroundStyle(Jeton.texte)
                        .accessibilityLabel(espaces.moi.map { "Compte, \($0.nom)" } ?? "Compte")
                    if let moi = espaces.moi {
                        Text(moi.email).font(.subheadline).foregroundStyle(Jeton.texte2)
                        if let ecole = moi.ecole {
                            Text(ecole).font(.subheadline).foregroundStyle(Jeton.texte2)
                        }
                    }
                }
            }
            .accessibilityElement(children: .combine)
        }
    }

    private var espaceActif: some View {
        NavigationLink(value: DestinationReglages.espaces) {
            HStack(spacing: 12) {
                if let choisi = espaces.choisi { PointEspace(couleur: choisi.color) }
                VStack(alignment: .leading) {
                    Text(espaces.choisi?.name ?? "Espaces").foregroundStyle(Jeton.texte)
                    Text("Changer d’espace").font(.subheadline).foregroundStyle(Jeton.texte2)
                }
            }
            .accessibilityElement(children: .combine)
        }
    }

    @ViewBuilder
    private func destination(_ vers: DestinationReglages) -> some View {
        switch vers {
        case .reglages: EcranReglages(session: session, espaces: espaces, modele: reglages)
        case .candidatures: EcranCandidatures(session: session, espaces: espaces)
        case .rappels: EcranRappels()
        case .compte: EcranCompte(session: session, espaces: espaces, reglages: reglages)
        case .espaces: EcranEspaces(session: session, espaces: espaces)
        case .modules: EcranModules(espaces: espaces, modele: reglages)
        case .barre: EcranBarre(espaces: espaces, modele: reglages)
        case .couleur(let slug): EcranCouleur(slug: slug, espaces: espaces, modele: reglages)
        case .licences: EcranLicences()
        case .suppression: EcranSuppression(session: session)
        case .appareils: EcranAppareils(session: session)
        case .corbeille: EcranCorbeille(session: session, espaces: espaces)
        }
    }
}
