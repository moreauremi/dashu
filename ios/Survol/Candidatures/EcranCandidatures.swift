import SurvolKit
import SwiftUI

/// Stages, alternances, écoles : de « À envoyer » à « Réponse ». S'ouvre dans la pile de Plus.
struct EcranCandidatures: View {
    let session: Session
    let espaces: EspaceActif

    @State private var modele: ModeleCandidatures
    @State private var etape = EtapeCandidature.to_send
    @State private var ajout: DebutDeCandidature?
    @State private var aSupprimer: Candidature?
    /// Ouverte par le menu de l'appui long ; un simple toucher passe par le lien de la ligne.
    @State private var ouverte: Candidature?
    /// Une fiche la couvre : l'avis se montre là-bas, une seule fois.
    @State private var enVue = true
    @Namespace private var espaceDeNoms
    @Environment(\.dynamicTypeSize) private var tailleDuTexte
    @Environment(\.teinte) private var teinte

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
        _modele = State(initialValue: ModeleCandidatures(session: session))
    }

    var body: some View {
        List {
            if modele.chargement == .pret, !modele.candidatures.isEmpty { sections }
            if modele.chargement == .pret, !premiereFois { Section {} footer: { MotDeConfidentialite(session: session) } }
        }
        .accessibilityIdentifier("ecran-candidatures")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .contentMargins(.bottom, 88, for: .scrollContent)
        .overlay { etatVide }
        .safeAreaBar(edge: .top) { barreDuHaut }
        .overlay(alignment: .bottomTrailing) { boutonPlus }
        .refreshable { await modele.charger() }
        .navigationTitle("Candidatures")
        .navigationBarTitleDisplayMode(.large)
        .navigationDestination(for: Candidature.self) { fiche($0) }
        .navigationDestination(item: $ouverte) { fiche($0) }
        .overlay(alignment: .bottom) { if enVue { VueAvis(avis: $modele.avis) } }
        .sheet(item: $ajout) { debut in
            FormulaireCandidature(modele: modele, session: session, candidature: nil, exemple: debut.exemple)
                .navigationTransition(.zoom(sourceID: "ajout", in: espaceDeNoms))
        }
        .confirmerSuppression($aSupprimer) { modele.supprimer($0.id) }
        .onAppear {
            enVue = true
            modele.montrerLaCopie()
        }
        .onDisappear { enVue = false }
        .task(id: session.reveils) { await modele.charger() }
    }

    /// Supprimée pendant qu'on la lit : la dernière version reste, le temps de revenir.
    private func fiche(_ ouverte: Candidature) -> some View {
        FicheCandidature(candidature: modele.candidature(ouverte.id) ?? ouverte, modele: modele, session: session, lectureSeule: espaces.lectureSeule)
    }

    // MARK: La liste

    @ViewBuilder
    private var sections: some View {
        let aRelancer = modele.candidatures.aRelancer
        let siennes = modele.candidatures.etape(etape)
        // Une candidature à relancer est déjà en haut.
        let autres = siennes.filter { !$0.needs_follow_up }
        if !aRelancer.isEmpty {
            Section {
                lignes(aRelancer)
            } header: {
                EnTete(titre: "À relancer cette semaine", detail: "\(aRelancer.count)")
            }
        }
        if !autres.isEmpty {
            Section {
                lignes(autres)
            } header: {
                EnTete(titre: etape.titre, detail: "\(siennes.count)")
            }
        } else if siennes.isEmpty {
            Section {
                Text(etape.vide).foregroundStyle(Jeton.texte2)
            } header: {
                EnTete(titre: etape.titre)
            }
        }
    }

    private func lignes(_ candidatures: [Candidature]) -> some View {
        ForEach(candidatures) { candidature in
            // Le fond du système : lui seul répond dès que le doigt se pose.
            NavigationLink(value: candidature) { LigneCandidature(candidature: candidature) }
                .contextMenu {
                    Button("Ouvrir", systemImage: "eye") { ouverte = candidature }
                    if !espaces.lectureSeule { menu(candidature) }
                } preview: {
                    ApercuCandidature(candidature: candidature)
                }
                .swipeActions(edge: .leading, allowsFullSwipe: true) {
                    if !espaces.lectureSeule, let suivante = candidature.stage.suivante {
                        Button(suivante.titre, systemImage: suivante.symbole) { modele.changerEtape(candidature.id, vers: suivante) }
                            .tint(teinte)
                    }
                }
                .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                    if !espaces.lectureSeule {
                        // Sans le rôle « destructive » : la ligne ne doit partir qu'après la confirmation.
                        Button("Supprimer", systemImage: "trash") { aSupprimer = candidature }
                            .tint(Jeton.danger)
                    }
                }
        }
    }

    @ViewBuilder
    private func menu(_ candidature: Candidature) -> some View {
        Section("Déplacer vers") {
            ForEach(EtapeCandidature.allCases.filter { $0 != candidature.stage }, id: \.self) { etape in
                Button(etape.titre, systemImage: etape.symbole) { modele.changerEtape(candidature.id, vers: etape) }
            }
        }
        Button("Supprimer", systemImage: "trash", role: .destructive) { aSupprimer = candidature }.tint(Jeton.danger)
    }

    // MARK: Autour de la liste

    private var barreDuHaut: some View {
        VStack(spacing: 8) {
            let choix = Picker("Étape", selection: $etape.animation()) {
                ForEach(EtapeCandidature.allCases, id: \.self) { Text($0.titre) }
            }
            if tailleDuTexte.isAccessibilitySize {
                choix.pickerStyle(.menu).frame(maxWidth: .infinity, alignment: .leading)
            } else {
                choix.pickerStyle(.segmented)
            }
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

    private var premiereFois: Bool { modele.chargement == .pret && modele.candidatures.isEmpty && !espaces.lectureSeule }

    @ViewBuilder
    private var boutonPlus: some View {
        if !espaces.lectureSeule, !premiereFois {
            BoutonPlus(titre: "Nouvelle candidature") { ajout = DebutDeCandidature() }
                .matchedTransitionSource(id: "ajout", in: espaceDeNoms)
                .padding(.trailing)
                .padding(.bottom, modele.avis == nil ? 12 : 76)
                .animation(.snappy, value: modele.avis == nil)
        }
    }

    @ViewBuilder
    private var etatVide: some View {
        switch modele.chargement {
        case .premier:
            AttenteDiscrete()
        case .echec(let erreur):
            ContentUnavailableView {
                Label("Tes candidatures ne s’affichent pas", systemImage: "wifi.exclamationmark")
            } description: {
                Text(erreur.phraseDEcran)
            } actions: {
                Button("Réessayer") { Task { await modele.charger() } }.buttonStyle(.plein)
            }
        case .pret:
            if premiereFois {
                PremierPas(phrase: "Suis tes stages, tes alternances et tes écoles, de l’envoi à la réponse.", bouton: "Nouvelle candidature") {
                    ajout = DebutDeCandidature()
                } exemple: {
                    CarteExemple(titre: "Atelier Dubois", detail: "Stage au service informatique. Touche pour essayer.") {
                        var exemple = SaisieCandidature()
                        exemple.organization = "Atelier Dubois"
                        exemple.position = "Stage au service informatique"
                        ajout = DebutDeCandidature(exemple: exemple)
                    }
                }
            } else if modele.candidatures.isEmpty {
                ContentUnavailableView("Aucune candidature", systemImage: "briefcase")
            }
        }
    }
}

/// Ce qui ouvre le formulaire : vide, ou l'exemple de la première ouverture.
private struct DebutDeCandidature: Identifiable {
    let id = UUID()
    var exemple: SaisieCandidature?
}

/// L'organisme, le poste, et la date qui compte à cette étape.
private struct LigneCandidature: View {
    let candidature: Candidature

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(candidature.organization).font(.headline).foregroundStyle(Jeton.texte)
            if !candidature.position.isEmpty {
                Text(candidature.position).font(.subheadline).foregroundStyle(Jeton.texte2)
            }
            if let date { Text(date).font(.footnote).monospacedDigit().foregroundStyle(Jeton.texte2) }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }

    private var date: String? {
        if let jours = candidature.days_without_answer { return "Sans réponse depuis \(jours) jours" }
        let aujourdhui = Paris.jour(Date())
        switch candidature.stage {
        case .to_send: return nil
        case .sent: return candidature.sent_on.map { "Envoyée \($0.relatif(a: aujourdhui))" }
        case .interview:
            return candidature.interview_on.map { jour in
                "Entretien \(jour.relatif(a: aujourdhui))" + (candidature.interview_at.map { " à \($0)" } ?? "")
            }
        case .answered: return candidature.answered_on.map { "Réponse \($0.relatif(a: aujourdhui))" }
        }
    }
}

/// L'aperçu de l'appui long : la ligne, puis la note.
private struct ApercuCandidature: View {
    let candidature: Candidature

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            LigneCandidature(candidature: candidature)
            Label(candidature.stage.titre, systemImage: candidature.stage.symbole).font(.subheadline).foregroundStyle(Jeton.texte)
            if !candidature.note.isEmpty {
                Text(candidature.note).font(.subheadline).foregroundStyle(Jeton.texte2).lineLimit(6)
            }
        }
        .padding()
        .frame(width: 320, alignment: .leading)
        .background(Jeton.carte)
    }
}

private struct MotDeConfidentialite: View {
    let session: Session

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text("Visibles de toi seul, jamais lues par une IA.")
            Link("Confidentialité", destination: PagesDuSite.url("/confidentialite", serveur: session.serveur))
                .frame(minHeight: 44)
                .contentShape(.rect)
        }
        .font(.footnote)
    }
}

private extension EtapeCandidature {
    var vide: String {
        switch self {
        case .to_send: "Rien à envoyer."
        case .sent: "Aucune candidature en attente de réponse."
        case .interview: "Aucun entretien prévu."
        case .answered: "Aucune réponse pour l’instant."
        }
    }
}

extension View {
    /// La liste et la fiche demandent la même confirmation.
    func confirmerSuppression(_ choisie: Binding<Candidature?>, faire: @escaping (Candidature) -> Void) -> some View {
        confirmationDialog(
            "Supprimer cette candidature ?",
            isPresented: Binding(get: { choisie.wrappedValue != nil }, set: { if !$0 { choisie.wrappedValue = nil } }),
            titleVisibility: .visible,
            presenting: choisie.wrappedValue
        ) { candidature in
            Button("Supprimer", role: .destructive) { faire(candidature) }
            Button("Annuler", role: .cancel) {}
        } message: { candidature in
            Text("« \(candidature.organization) » sera supprimée pour de bon, avec le contact et la note.")
        }
    }
}
