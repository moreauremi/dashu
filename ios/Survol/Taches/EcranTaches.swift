import SurvolKit
import SwiftUI

/// Les tâches : une pile sur un écran étroit, la liste et la fiche côte à côte sur un iPhone Duo ouvert.
struct EcranTaches: View {
    let session: Session
    let espaces: EspaceActif

    @State private var modele: ModeleTaches
    @State private var colonne = StatutTache.todo
    @State private var ouverte: Int?
    @State private var ajout: DebutDAjout?
    @State private var aSupprimer: Tache?
    @State private var viseParUnGlisser = false
    @State private var largeurDuChoix: CGFloat = 0
    /// La tâche qu'on vient d'ajouter : la liste va jusqu'à elle, et sa ligne se teinte un instant.
    @State private var versLaDerniere: Int?
    @State private var visee: Int?
    @State private var teinteVive = false
    @State private var finDeLaTeinte: Task<Void, Never>?
    @State private var rangees = 0
    @Namespace private var espaceDeNoms
    @Environment(\.accessibilityReduceMotion) private var sansMouvement
    @Environment(\.dynamicTypeSize) private var tailleDuTexte
    @Environment(\.horizontalSizeClass) private var largeur
    @Environment(\.teinte) private var teinte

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
        .sheet(item: $ajout, onDismiss: montrerLaDerniere) { debut in
            FeuilleNouvelleTache(modele: modele, espaces: espaces, texte: debut.texte)
                .navigationTransition(.zoom(sourceID: "ajout", in: espaceDeNoms))
        }
        .confirmerSuppression($aSupprimer) { tache in
            if let choisie = ouverte, modele.tache(choisie)?.id == tache.id { ouverte = nil }
            modele.supprimer(tache.id)
        }
        .onAppear { modele.montrerLaCopie() }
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
        .sensoryFeedback(.success, trigger: rangees)
    }

    // MARK: La liste

    private var liste: some View {
        ScrollViewReader { proxy in
            laListe.onChange(of: versLaDerniere) { _, id in
                guard let id else { return }
                versLaDerniere = nil
                // Sans mouvement, on y est : la teinte dit où. Sans ancre, la liste ne bouge pas si la ligne se voit déjà.
                if sansMouvement { proxy.scrollTo(modele.vrai(id)) } else { withAnimation(.snappy) { proxy.scrollTo(modele.vrai(id)) } }
            }
        }
    }

    /// À la fermeture de la feuille. Dans une autre colonne, ou un autre espace, la tâche n'est pas là : rien ne bouge.
    private func montrerLaDerniere() {
        guard let id = modele.prendreLaDerniere(), let tache = modele.tache(id),
              modele.colonne(colonne).contains(where: { $0.id == tache.id })
        else { return }
        // Une seule fois, même pour cinq tâches.
        rangees += 1
        visee = id
        teinteVive = true
        versLaDerniere = id
        finDeLaTeinte?.cancel()
        finDeLaTeinte = Task {
            try? await Task.sleep(for: .seconds(1.2))
            guard !Task.isCancelled else { return }
            withAnimation(.smooth) { teinteVive = false }
            try? await Task.sleep(for: .milliseconds(600))
            if !Task.isCancelled { visee = nil }
        }
    }

    /// La carte, teintée de l'espace tant que la ligne vient d'être ajoutée ; sinon le fond du système (`nil`).
    private func fond(_ tache: Tache) -> Color? {
        if let visee, modele.vrai(visee) == tache.id { return Jeton.carte.mix(with: teinte, by: teinteVive ? 0.22 : 0) }
        // Sur un écran étroit, le fond du système : lui seul répond dès que le doigt se pose.
        return largeur == .regular && ouverte == tache.id ? teinte.opacity(0.15) : nil
    }

    private var laListe: some View {
        List(selection: $ouverte) {
            if modele.chargement == .pret {
                if colonne == .done {
                    Section { lignes(modele.colonne(.done)) }
                } else {
                    ForEach(modele.groupes(colonne, aujourdhui: aujourdhui)) { groupe in
                        Section {
                            lignes(groupe.taches, sousLeJour: jour(de: groupe.section))
                        } header: {
                            enTete(groupe)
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

    @ViewBuilder
    private func enTete(_ groupe: ModeleTaches.Groupe) -> some View {
        if groupe.section == .enRetard, !espaces.lectureSeule {
            // En très grand texte, l'un sous l'autre : côte à côte, le titre se couperait au milieu d'un mot.
            let pile = tailleDuTexte.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 16)) : AnyLayout(HStackLayout(alignment: .firstTextBaseline))
            pile {
                EnTete(titre: groupe.section.titre)
                Button("Tout à demain") { modele.reporter(groupe.taches, au: aujourdhui.ajouter(jours: 1)) }
                    .font(.subheadline.weight(.semibold))
                    .textCase(nil)
                    .fixedSize()
                    .frame(minHeight: 44)
                    .contentShape(.rect)
                    // 44 points à toucher, sans écarter l'en-tête ; l'un sous l'autre, il toucherait la carte.
                    .padding(.vertical, tailleDuTexte.isAccessibilitySize ? 0 : -12)
                    .accessibilityLabel("Reporter à demain tout ce qui est en retard")
            }
        } else {
            EnTete(titre: groupe.section.titre)
        }
    }

    /// Aucune tâche nulle part, même faite : la première ouverture. Ensuite, une colonne vide est une bonne nouvelle.
    private var premiereFois: Bool { modele.chargement == .pret && modele.taches.isEmpty && !espaces.lectureSeule }

    /// Le jour que dit le titre de la section, s'il n'en dit qu'un.
    private func jour(de section: SectionTaches) -> Jour? {
        switch section {
        case .aujourdhui: aujourdhui
        case .demain: aujourdhui.ajouter(jours: 1)
        case .enRetard, .plusTard: nil
        }
    }

    private func lignes(_ taches: [Tache], sousLeJour: Jour? = nil) -> some View {
        ForEach(taches) { tache in
            let espace = espaces.slug == EspaceActif.ensemble ? espaces.espace(tache.space) : nil
            LigneTache(
                tache: tache,
                espace: espace,
                aujourdhui: aujourdhui,
                cocher: espaces.lectureSeule ? nil : { modele.basculer(tache.id) },
                sousLeJour: sousLeJour
            )
            .listRowInsets(EdgeInsets(top: 12, leading: 6, bottom: 12, trailing: 16))
            .listRowBackground(fond(tache))
            .contextMenu {
                MenuTache(tache: tache, modele: modele, lectureSeule: espaces.lectureSeule) {
                    ouverte = tache.id
                } supprimer: {
                    aSupprimer = tache
                }
            } preview: {
                ApercuTache(tache: tache, espace: espace, aujourdhui: aujourdhui)
            }
            .draggable(TacheGlissee.texte(tache.id))
            .swipeActions(edge: .leading, allowsFullSwipe: true) {
                if !espaces.lectureSeule {
                    let suivant = tache.status.suivant
                    Button(suivant.titre, systemImage: suivant.symbole) { modele.deplacer(tache.id, vers: suivant) }
                        .tint(teinte)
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
        .animation(.default, value: modele.horsLigne)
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
            choix.pickerStyle(.menu).frame(maxWidth: .infinity, alignment: .leading)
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
                .sensoryFeedback(.alignment, trigger: viseParUnGlisser) { _, vise in vise }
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
        if !espaces.lectureSeule, !premiereFois {
            BoutonPlus(titre: "Nouvelle tâche") { ajout = DebutDAjout() }
                .matchedTransitionSource(id: "ajout", in: espaceDeNoms)
                .padding(.trailing)
                .padding(.bottom, modele.avis == nil ? 12 : 76)
                .animation(.snappy, value: modele.avis == nil)
        }
    }

    @ViewBuilder
    private var etatVide: some View {
        if case .echec(let erreur) = modele.chargement {
            EchecDEcran(titre: "Tes tâches ne s’affichent pas", erreur: erreur, phrase: erreur.phrase) { await modele.charger() }
        } else if premiereFois {
            PremierPas(phrase: "Écris ce que tu as à faire. Survol le range par jour.", bouton: "Nouvelle tâche") {
                ajout = DebutDAjout()
            } exemple: {
                CarteExemple(titre: "Rendre le TP demain 14h", detail: "Touche pour essayer : le jour et l’heure se comprennent.") {
                    ajout = DebutDAjout(texte: "Rendre le TP demain 14h")
                }
            }
        } else if modele.chargement == .pret, modele.colonne(colonne).isEmpty {
            switch colonne {
            case .todo:
                ContentUnavailableView {
                    Label("Rien à faire", systemImage: "checklist")
                } description: {
                    Text(espaces.lectureSeule ? "Aucune tâche ici." : "Profites-en, ou ajoute une tâche.")
                } actions: {
                    if !espaces.lectureSeule { Button("Nouvelle tâche") { ajout = DebutDAjout() } }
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
            withAnimation { visibles = true }
        }
    }
}
