import SurvolKit
import SwiftUI

/// Les tâches : une pile sur un écran étroit, la liste et la fiche côte à côte sur un iPhone Duo ouvert.
struct EcranTaches: View {
    let session: Session
    let espaces: EspaceActif

    @State private var modele: ModeleTaches
    @State private var colonne = StatutTache.todo
    @State private var ouverte: Int?
    @State private var ajout = false
    @State private var aSupprimer: Tache?
    @State private var viseParUnGlisser = false
    @State private var largeurDuChoix: CGFloat = 0
    @Namespace private var espaceDeNoms
    @Environment(\.dynamicTypeSize) private var tailleDuTexte

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
        _modele = State(initialValue: ModeleTaches(session: session, espaces: espaces))
    }

    var body: some View {
        NavigationSplitView {
            liste
                .navigationTitle("Tâches")
                .choixEspace(espaces)
                .toolbar(removing: .sidebarToggle)
        } detail: {
            NavigationStack {
                if let ouverte, let tache = modele.tache(ouverte) {
                    FicheTache(tache: tache, modele: modele, espaces: espaces) { aSupprimer = tache }
                        .id(ouverte)
                } else {
                    ContentUnavailableView("Choisis une tâche", systemImage: "checklist")
                        .background(Jeton.fond)
                }
            }
        }
        .navigationSplitViewStyle(.balanced)
        .overlay(alignment: .bottom) { VueAvis(avis: $modele.avis) }
        .animation(.default, value: modele.avis?.id)
        .sheet(isPresented: $ajout) {
            FeuilleNouvelleTache(modele: modele, espaces: espaces)
                .navigationTransition(.zoom(sourceID: "ajout", in: espaceDeNoms))
        }
        .confirmationDialog(
            "Supprimer cette tâche ?",
            isPresented: Binding(get: { aSupprimer != nil }, set: { if !$0 { aSupprimer = nil } }),
            titleVisibility: .visible,
            presenting: aSupprimer
        ) { tache in
            Button("Supprimer", role: .destructive) {
                if ouverte == tache.id { ouverte = nil }
                modele.supprimer(tache.id)
            }
            Button("Annuler", role: .cancel) {}
        } message: { tache in
            Text("« \(tache.title) » sera supprimée pour de bon.")
        }
        .task(id: session.reveils) { await modele.charger() }
        .onChange(of: Demandes.partagees.destination, initial: true) { _, destination in
            guard destination?.onglet == .taches else { return }
            Demandes.partagees.destination = nil
            ouverte = nil
            guard case .tache(let id) = destination else { return }
            Task {
                if modele.tache(id) == nil { await modele.charger() }
                // Supprimée depuis : la liste.
                if modele.tache(id) != nil { ouverte = id }
            }
        }
        .sensoryFeedback(.success, trigger: modele.terminees)
        .sensoryFeedback(trigger: modele.avis?.id) { _, _ in modele.avis?.sorte == .echec ? .error : nil }
    }

    // MARK: La liste

    private var liste: some View {
        List(selection: $ouverte) {
            if modele.chargement == .pret {
                if colonne == .done {
                    Section { lignes(modele.colonne(.done)) }
                } else {
                    ForEach(modele.groupes(colonne, aujourdhui: aujourdhui)) { groupe in
                        Section {
                            lignes(groupe.taches)
                        } header: {
                            EnTete(titre: groupe.section.titre)
                        }
                    }
                }
            } else if modele.chargement == .premier {
                LignesFantomes()
            }
        }
        .accessibilityIdentifier("ecran-taches")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .contentMargins(.bottom, 88, for: .scrollContent)
        .overlay { etatVide }
        .safeAreaBar(edge: .top) { barreDuHaut }
        .overlay(alignment: .bottomTrailing) { boutonPlus }
        .refreshable { await modele.charger() }
    }

    private var aujourdhui: Jour { Paris.jour(Date()) }

    private func lignes(_ taches: [Tache]) -> some View {
        ForEach(taches) { tache in
            LigneTache(
                tache: tache,
                espace: espaces.slug == EspaceActif.ensemble ? espaces.espace(tache.space) : nil,
                aujourdhui: aujourdhui,
                cocher: espaces.lectureSeule ? nil : { modele.basculer(tache.id) }
            )
            .listRowInsets(EdgeInsets(top: 12, leading: 6, bottom: 12, trailing: 16))
            .alignmentGuide(.listRowSeparatorLeading) { _ in 11 }
            .listRowBackground(ouverte == tache.id ? Color.accentColor.opacity(0.15) : Jeton.carte)
            .contextMenu { if !espaces.lectureSeule { menu(tache) } }
            .draggable(TacheGlissee.texte(tache.id))
            .swipeActions(edge: .leading, allowsFullSwipe: true) {
                if !espaces.lectureSeule {
                    let suivant = tache.status.suivant
                    Button(suivant.titre, systemImage: suivant.symbole) { modele.deplacer(tache.id, vers: suivant) }
                        .tint(.accentColor)
                }
            }
            .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                if !espaces.lectureSeule {
                    // Sans le rôle « destructive » : la ligne ne doit partir qu'après la confirmation.
                    Button("Supprimer", systemImage: "trash") { aSupprimer = tache }
                        .tint(Jeton.danger)
                }
            }
        }
    }

    @ViewBuilder
    private func menu(_ tache: Tache) -> some View {
        Section("Déplacer vers") {
            ForEach(StatutTache.allCases.filter { $0 != tache.status }, id: \.self) { statut in
                Button(statut.titre, systemImage: statut.symbole) { modele.deplacer(tache.id, vers: statut) }
            }
        }
        Button("Supprimer", systemImage: "trash", role: .destructive) { aSupprimer = tache }
    }

    // MARK: Autour de la liste

    private var barreDuHaut: some View {
        VStack(spacing: 8) {
            choixDeColonne
            if modele.horsLigne { BandeauHorsLigne() }
            if espaces.lectureSeule {
                Label(espaces.moi?.message ?? "Ton compte est en lecture seule.", systemImage: "lock")
                    .font(.footnote)
                    .foregroundStyle(Jeton.texte2)
            }
        }
        .padding(.horizontal)
        .padding(.bottom, 8)
    }

    /// Le contrôle segmenté reçoit aussi une tâche glissée : l'endroit du dépôt donne la colonne.
    /// En très grand texte, il devient un menu, et le déplacement se fait par le menu de la ligne.
    @ViewBuilder
    private var choixDeColonne: some View {
        let choix = Picker("État", selection: $colonne.animation()) {
            ForEach(StatutTache.allCases, id: \.self) { statut in
                Text("\(statut.titre) \(modele.nombre(statut))")
            }
        }
        if tailleDuTexte.isAccessibilitySize {
            choix.pickerStyle(.menu)
        } else {
            choix
                .pickerStyle(.segmented)
                .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { largeurDuChoix = $0 }
                .dropDestination(for: String.self) { textes, lieu in
                    deposer(textes, en: lieu)
                } isTargeted: { viseParUnGlisser = $0 }
                .overlay {
                    if viseParUnGlisser { Capsule().strokeBorder(.tint, lineWidth: 2) }
                }
                .sensoryFeedback(.alignment, trigger: viseParUnGlisser)
        }
    }

    private func deposer(_ textes: [String], en lieu: CGPoint) -> Bool {
        guard !espaces.lectureSeule, largeurDuChoix > 0,
              let id = textes.lazy.compactMap(TacheGlissee.id).first, modele.tache(id) != nil
        else { return false }
        let statuts = StatutTache.allCases
        let rang = Int(lieu.x / largeurDuChoix * CGFloat(statuts.count))
        modele.deplacer(id, vers: statuts[min(max(rang, 0), statuts.count - 1)])
        return true
    }

    @ViewBuilder
    private var boutonPlus: some View {
        if !espaces.lectureSeule {
            BoutonPlus(titre: "Nouvelle tâche") { ajout = true }
                .matchedTransitionSource(id: "ajout", in: espaceDeNoms)
                .padding(.trailing)
                .padding(.bottom, modele.avis == nil ? 12 : 76)
        }
    }

    @ViewBuilder
    private var etatVide: some View {
        if case .echec(let erreur) = modele.chargement {
            ContentUnavailableView {
                Label("Tes tâches ne s’affichent pas", systemImage: "wifi.exclamationmark")
            } description: {
                Text(erreur.phrase)
            } actions: {
                Button("Réessayer") { Task { await modele.charger() } }.buttonStyle(.glassProminent)
            }
        } else if modele.chargement == .pret, modele.colonne(colonne).isEmpty {
            switch colonne {
            case .todo:
                ContentUnavailableView {
                    Label("Rien à faire", systemImage: "checklist")
                } description: {
                    Text(espaces.lectureSeule ? "Aucune tâche ici." : "Profites-en, ou ajoute une tâche.")
                } actions: {
                    if !espaces.lectureSeule { Button("Nouvelle tâche") { ajout = true } }
                }
            case .doing:
                ContentUnavailableView(
                    "Rien en cours",
                    systemImage: colonne.symbole,
                    description: Text("Déplace une tâche vers « En cours » quand tu la commences.")
                )
            case .done:
                ContentUnavailableView(
                    "Rien de terminé pour l’instant",
                    systemImage: colonne.symbole,
                    description: Text("Les tâches terminées apparaîtront ici.")
                )
            }
        }
    }
}

/// Une tâche glissée voyage en texte : un texte venu d'ailleurs n'a pas ce début, et l'id est vérifié au dépôt.
enum TacheGlissee {
    private static let debut = "survol-tache:"

    static func texte(_ id: Int) -> String { debut + String(id) }

    static func id(_ texte: String) -> Int? {
        texte.hasPrefix(debut) ? Int(texte.dropFirst(debut.count)) : nil
    }
}

private extension StatutTache {
    /// Le geste du bord gauche : à faire → en cours → fait → à faire.
    var suivant: StatutTache {
        switch self {
        case .todo: .doing
        case .doing: .done
        case .done: .todo
        }
    }
}

/// Le premier chargement : la forme de la liste, après un court délai pour ne pas clignoter.
private struct LignesFantomes: View {
    @State private var visibles = false

    var body: some View {
        Section {
            ForEach(0..<3, id: \.self) { _ in
                VStack(alignment: .leading, spacing: 6) {
                    Text("Une tâche en cours d’arrivée")
                    Text("aujourd’hui · 17:00").font(.footnote)
                }
                .padding(.vertical, 8)
                .listRowBackground(Jeton.carte)
            }
        }
        .redacted(reason: .placeholder)
        .opacity(visibles ? 1 : 0)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Chargement")
        .task {
            try? await Task.sleep(for: .milliseconds(150))
            visibles = true
        }
    }
}
