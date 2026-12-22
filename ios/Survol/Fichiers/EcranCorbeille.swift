import Observation
import SurvolKit
import SwiftUI

/// Les notes, les fichiers et les dossiers supprimés, à restaurer. Effacer pour de bon ou tout vider se fait sur le site :
/// l'API de l'app ne l'ouvre pas.
@Observable @MainActor
final class ModeleCorbeille {
    private(set) var elements: [ElementCorbeille] = []
    private(set) var charge = true
    private(set) var erreur: ErreurSurvol?
    private(set) var horsLigne = false
    /// La durée de garde de mes espaces ; `nil` tant qu'elle n'est pas connue.
    private(set) var jours: Int?
    var avis: Avis?

    @ObservationIgnored private let session: Session
    @ObservationIgnored private var recue = Date.distantPast
    /// Compte les gestes : une lecture partie avant l'un d'eux ne le défait pas.
    @ObservationIgnored private var gestes = 0

    init(session: Session) { self.session = session }

    var montres: [ElementCorbeille] { elements.filter(\.restaurable) }
    /// Un espace supprimé est là aussi, mais se restaure sur le site.
    var aUnEspace: Bool { elements.contains { !$0.restaurable } }

    /// La copie de l'iPhone, dès la première image de l'écran.
    func montrerLaCopie() {
        if jours == nil, let lu: Lu<Reglages> = session.client.enCache("/settings") { jours = lu.valeur.trash_days }
        if charge, let lu: Lu<[ElementCorbeille]> = session.client.enCache("/trash") { recevoir(lu, gestes) }
    }

    private func recevoir(_ lu: Lu<[ElementCorbeille]>, _ depart: Int) {
        guard lu.date > recue else { return }
        recue = lu.date
        guard depart == gestes else { return }
        withAnimation(charge ? nil : .default) {
            elements = lu.valeur
            charge = false
        }
    }

    func charger() async {
        async let laListe: Void = chargerLaListe()
        async let laDuree: Void = chargerLaDuree()
        _ = await (laListe, laDuree)
    }

    private func chargerLaListe() async {
        let depart = gestes
        do {
            let flux: AsyncThrowingStream<Lu<[ElementCorbeille]>, Error> = session.client.lire("/trash", [:])
            for try await lu in flux {
                horsLigne = lu.horsLigne
                recevoir(lu, depart)
            }
            erreur = nil
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
            let lue = (error as? ErreurSurvol) ?? .illisible
            if charge {
                erreur = lue
            } else if lue != .deconnecte {
                avis = Avis(texte: lue.phrase, sorte: .echec)
            }
        }
    }

    /// Sans elle, la date ne s'affiche pas : rien à dire.
    private func chargerLaDuree() async {
        let flux: AsyncThrowingStream<Lu<Reglages>, Error> = session.client.lire("/settings", [:])
        do { for try await lu in flux { jours = lu.valeur.trash_days } } catch { session.noter(error) }
    }

    func restaurer(_ element: ElementCorbeille) async {
        gestes += 1
        withAnimation(.snappy) { elements.removeAll { $0.cle == element.cle } }
        do {
            let _: Vide = try await session.client.ecrire(.post, "/trash/\(element.kind)/\(element.id)/restore", Vide())
            // La copie de l'iPhone le montrerait encore à la prochaine ouverture.
            Cache(dossier: session.client.dossierDuCache).supprimer(cle: "/trash")
            avis = Avis(texte: "« \(element.nom) » est de retour dans « \(element.origin) »")
        } catch {
            session.noter(error)
            let refus = (error as? ErreurSurvol) ?? .illisible
            // Introuvable : déjà restauré ou effacé ailleurs, il ne revient pas dans la liste.
            let introuvable = if case .refus(code: 404, message: _) = refus { true } else { false }
            if !introuvable {
                gestes += 1
                withAnimation(.snappy) {
                    elements = (elements + [element]).sorted { ($0.deleted_at, $0.id) > ($1.deleted_at, $1.id) }
                }
            }
            if refus != .deconnecte { avis = Avis(texte: refus.phrase, sorte: .echec) }
        }
    }
}

extension ElementCorbeille {
    var nom: String { name.isEmpty ? "Sans titre" : name }

    var symbole: String {
        switch kind {
        case "note": "text.book.closed"
        case "dossier": "folder"
        case "tableau": Onglet.tableaux.symbole
        default: "doc"
        }
    }

    var genre: String {
        switch kind {
        case "note": "Note"
        case "dossier": "Dossier"
        case "tableau": "Tableau"
        default: "Fichier"
        }
    }
}

struct EcranCorbeille: View {
    let session: Session
    let espaces: EspaceActif
    @State private var modele: ModeleCorbeille

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
        _modele = State(initialValue: ModeleCorbeille(session: session))
    }

    var body: some View {
        liste
            .accessibilityIdentifier("ecran-corbeille")
            .listStyle(.insetGrouped)
            .scrollContentBackground(.hidden)
            .background(Jeton.fond)
            .overlay { vide }
            .navigationTitle("Corbeille")
            .navigationBarTitleDisplayMode(.inline)
            .safeAreaInset(edge: .top, spacing: 0) { lectureSeule }
            .bandeauHorsLigne(modele.horsLigne)
            .overlay(alignment: .bottom) { VueAvis(avis: $modele.avis) }
            .onAppear { modele.montrerLaCopie() }
            .task(id: session.reveils) { await modele.charger() }
            .refreshable { await modele.charger() }
    }

    private var liste: some View {
        let aujourdhui = Paris.jour(Date())
        return List {
            if !modele.montres.isEmpty {
                Section {
                    ForEach(modele.montres, id: \.cle) { element in
                        LigneCorbeille(
                            element: element,
                            disparition: modele.jours.flatMap { element.disparition(jours: $0, espaces: espaces.espaces) },
                            aujourdhui: aujourdhui,
                            restaurer: espaces.lectureSeule ? nil : { restaurer(element) }
                        )
                    }
                } footer: {
                    Text("Dans l’espace de quelqu’un d’autre, c’est cette personne qui choisit la durée de garde. Effacer tout de suite ou tout vider se fait sur le site.")
                }
            }
            if modele.aUnEspace {
                Section {
                    LigneExterne(
                        titre: "Restaurer un espace supprimé", symbole: "square.stack",
                        adresse: PagesDuSite.url("/settings/donnees", serveur: session.serveur)
                    )
                }
            }
        }
    }

    private func restaurer(_ element: ElementCorbeille) { Task { await modele.restaurer(element) } }

    @ViewBuilder
    private var lectureSeule: some View {
        if espaces.lectureSeule {
            Label(espaces.moi?.message ?? "Ton compte est en lecture seule.", systemImage: "lock")
                .font(.footnote)
                .foregroundStyle(Jeton.texte2)
                .padding(.horizontal)
                .padding(.bottom, 8)
        }
    }

    @ViewBuilder
    private var vide: some View {
        if modele.charge {
            if let erreur = modele.erreur {
                ContentUnavailableView {
                    Label("La corbeille ne s’affiche pas", systemImage: "wifi.exclamationmark")
                } description: {
                    Text(erreur.phrase)
                } actions: {
                    Button("Réessayer") { Task { await modele.charger() } }.buttonStyle(.plein)
                }
            } else {
                AttenteDiscrete()
            }
        } else if modele.elements.isEmpty {
            ContentUnavailableView(
                "La corbeille est vide",
                systemImage: "trash",
                description: Text("Les notes, les fichiers et les dossiers supprimés restent ici avant de s’effacer.")
            )
        }
    }
}

private struct LigneCorbeille: View {
    let element: ElementCorbeille
    let disparition: Jour?
    let aujourdhui: Jour
    /// `nil` en lecture seule.
    let restaurer: (() -> Void)?

    @Environment(\.dynamicTypeSize) private var tailleDuTexte
    @Environment(\.teinte) private var teinte

    /// En très grand texte, le bouton passe sous le nom.
    private var rangement: AnyLayout {
        tailleDuTexte.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 8)) : AnyLayout(HStackLayout(spacing: 12))
    }

    var body: some View {
        rangement {
            HStack(spacing: 12) {
                Image(systemName: element.symbole)
                    .font(.title3)
                    .foregroundStyle(Jeton.texte2)
                    .frame(minWidth: 32)
                    .accessibilityHidden(true)
                textes
            }
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(lu)
            if let restaurer {
                Button("Restaurer", action: restaurer)
                    .buttonStyle(.bordered)
                    .accessibilityLabel("Restaurer \(element.nom)")
            }
        }
        .padding(.vertical, 4)
        .listRowBackground(Jeton.carte)
        .swipeActions(edge: .leading, allowsFullSwipe: true) {
            if let restaurer {
                Button("Restaurer", systemImage: "arrow.uturn.backward", action: restaurer).tint(teinte)
            }
        }
    }

    private var textes: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(element.nom).font(.body).foregroundStyle(Jeton.texte)
            if let contenu = element.contents { Text("Avec \(contenu)") }
            Text(provenance)
            if let disparition { Text(phrase(disparition)).foregroundStyle(proche(disparition) ? Jeton.danger : Jeton.texte2) }
        }
        .font(.footnote)
        .foregroundStyle(Jeton.texte2)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private var provenance: String {
        "\(element.origin) · supprimé par \(element.deleted_by), \(element.deleted_at.jour.relatif(a: aujourdhui))"
    }

    private func proche(_ jour: Jour) -> Bool { aujourdhui.jours(jusqua: jour) <= 3 }

    private func phrase(_ jour: Jour) -> String {
        switch aujourdhui.jours(jusqua: jour) {
        case ...0: "S’efface aujourd’hui"
        case 1: "S’efface demain"
        default: "S’efface le \(jour.jourEtMois)"
        }
    }

    private var lu: String {
        let parties: [String?] = [
            "\(element.genre), \(element.nom)", element.contents.map { "Avec \($0)" }, provenance, disparition.map(phrase),
        ]
        return parties.compactMap { $0 }.joined(separator: ". ")
    }
}
