import Observation
import SurvolKit
import SwiftUI

/// Une note qu'on commence : une page de l'app, prête tout de suite, même hors connexion. La note n'existe sur le serveur
/// qu'une fois écrite ; d'ici là, son texte est dans un fichier (`Brouillons`), tenu à jour pendant la frappe.
@Observable @MainActor
final class PriseDeNote {
    /// Celle du fichier. Tant que cet objet vit, personne d'autre n'envoie ce texte.
    let cle: String
    var titre: String { didSet { if titre != oldValue { garderBientot() } } }
    var corps: String { didSet { if corps != oldValue { garderBientot() } } }
    /// La note se crée.
    fileprivate(set) var envoi = false
    /// L'iPhone n'a pas pu écrire le fichier.
    private(set) var nonGardee = false

    @ObservationIgnored private let session: Session
    @ObservationIgnored private let compte: Int
    @ObservationIgnored private let espace: String
    /// La note existe : son fichier ne doit plus se récrire, il en ferait une seconde.
    @ObservationIgnored private(set) var creee: Note?
    @ObservationIgnored private let brouillons: Brouillons
    /// Le titre rempli d'avance (« Réseaux · 8 janvier ») : seul, il ne fait pas une note.
    @ObservationIgnored private let titreDonne: String
    @ObservationIgnored private var essayee: Bool?
    @ObservationIgnored private var depart: Brouillon.Depart?
    /// Créée, puis supprimée ailleurs : son fichier ne doit pas revenir non plus.
    @ObservationIgnored private var supprimee = false
    @ObservationIgnored private var ecriture: Task<Void, Never>?

    /// `reprise` : un texte resté sur l'iPhone, qu'on continue.
    init(session: Session, compte: Int, espace: String, brouillons: Brouillons, reprise: Brouillon? = nil, titre titreDonne: String = "") {
        self.session = session
        cle = reprise?.cle ?? UUID().uuidString
        titre = reprise?.titre ?? titreDonne
        self.titreDonne = titreDonne
        corps = reprise?.md ?? ""
        essayee = reprise?.essayee
        depart = reprise?.depart
        self.compte = compte
        self.espace = reprise?.espace ?? espace
        self.brouillons = brouillons
        Brouillons.tenir(self)
    }

    var vide: Bool {
        TexteLibre.note(titre: titre, corps: corps) == nil || (titre == titreDonne && TexteLibre.markdown(corps).isEmpty)
    }

    var brouillon: Brouillon {
        Brouillon(compte: compte, note: 0, espace: espace, titre: titre, md: corps, revision: nil, cle: cle, essayee: essayee, depart: depart)
    }

    /// Une écriture au plus par demi-seconde : l'app peut être tuée pendant qu'on tape.
    private func garderBientot() {
        guard ecriture == nil else { return }
        ecriture = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(500))
            if !Task.isCancelled { self?.garder() }
        }
    }

    /// Tout de suite : l'écran ou l'app s'en va. Vide, il n'en reste rien.
    func garder() {
        ecriture?.cancel()
        ecriture = nil
        // Ni après la déconnexion, qui vient d'effacer les brouillons.
        guard creee == nil, !supprimee, session.etat == .connectee else { return }
        guard !vide else { return brouillons.oublier(nouvelle: cle) }
        do {
            try brouillons.garder(brouillon)
            nonGardee = false
        } catch { nonGardee = true }
    }

    /// Crée la note. Un échec laisse le fichier : elle repartira au réveil. `nil` : il n'y avait rien, ou elle a été supprimée ailleurs.
    /// Déjà créée, la même revient : jamais une seconde.
    func creer() async throws -> Note? {
        if let creee { return creee }
        guard !vide else {
            garder()
            return nil
        }
        envoi = true
        defer { envoi = false }
        garder()
        let essai = brouillon
        (essayee, depart) = (true, Brouillons.depart(essai, session.client))
        creee = try await brouillons.creer(essai, session.client)
        supprimee = creee == nil
        return creee
    }
}

/// La page vide : le titre, puis le texte, aux mêmes places que la note lue (`LectureNote`).
struct EcranNouvellePage: View {
    @Bindable var prise: PriseDeNote
    let modele: ModeleNotes

    private enum Champ { case titre, corps }
    @FocusState private var champ: Champ?
    @Environment(\.scenePhase) private var phase

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                TextField("Titre", text: $prise.titre, axis: .vertical)
                    .font(.title.bold())
                    .submitLabel(.next)
                    .onSubmit { champ = .corps }
                    .focused($champ, equals: .titre)
                    .accessibilityAddTraits(.isHeader)
                    .padding(.top, 8)
                    .padding(.bottom, 12)
                TextField("Ton texte", text: $prise.corps, axis: .vertical)
                    .focused($champ, equals: .corps)
            }
            .foregroundStyle(Jeton.texte)
            .disabled(prise.envoi)
            .frame(maxWidth: 704, alignment: .leading)
            .frame(maxWidth: .infinity)
            .padding(.horizontal)
            .padding(.bottom, 40)
        }
        .contentShape(.rect)
        // Sous la dernière ligne, on continue le texte.
        .onTapGesture { champ = .corps }
        .scrollDismissesKeyboard(.interactively)
        .background { Jeton.fond.ignoresSafeArea() }
        .safeAreaBar(edge: .bottom) { bas }
        .accessibilityIdentifier("ecran-nouvelle-note")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(.hidden, for: .tabBar)
        .toolbar { ToolbarItem(placement: .topBarTrailing) { ok } }
        .onAppear { champ = prise.vide && prise.titre.isEmpty ? .titre : .corps }
        .onChange(of: prise.titre) { _, titre in passerAuTexte(titre) }
        .onChange(of: phase) { if phase != .active { prise.garder() } }
        .onDisappear { prise.garder() }
    }

    @ViewBuilder
    private var ok: some View {
        if prise.envoi {
            ProgressView().accessibilityLabel("La note s’enregistre")
        } else if !prise.vide {
            Button("OK") { Task { await modele.terminerLaPrise(ecrire: false) } }.buttonStyle(.plein)
        }
    }

    private var bas: some View {
        HStack {
            if prise.nonGardee {
                Label("L’iPhone n’a plus de place pour garder ce texte.", systemImage: "exclamationmark.circle")
                    .font(.footnote)
                    .foregroundStyle(Jeton.danger)
            }
            Spacer()
            if !prise.vide, !prise.envoi {
                // Le reste de l'éditeur : styles, listes à cocher, écriture à plusieurs. Il lui faut la note et le réseau.
                Button("Mise en forme", systemImage: "textformat") { Task { await modele.terminerLaPrise(ecrire: true) } }
                    .labelStyle(.iconOnly)
                    .buttonStyle(.glass)
                    .controlSize(.large)
                    .accessibilityHint("Enregistre la note et ouvre l’éditeur")
            }
        }
        .padding(.horizontal)
        .padding(.bottom, 8)
    }

    /// Entrée dans le titre mène au texte ; plusieurs lignes collées : la première fait le titre, le reste le texte.
    private func passerAuTexte(_ titre: String) {
        guard let coupe = titre.firstIndex(where: \.isNewline) else { return }
        let suite = titre[titre.index(after: coupe)...].trimmingCharacters(in: .newlines)
        prise.titre = String(titre[..<coupe])
        if !suite.isEmpty { prise.corps = prise.corps.isEmpty ? suite : "\(suite)\n\(prise.corps)" }
        champ = .corps
    }
}

/// Une note écrite sans réseau, dans la liste : elle s'ouvre pour continuer.
struct LigneEnAttente: View {
    let brouillon: Brouillon
    let ouvrir: () -> Void

    var body: some View {
        Button(action: ouvrir) {
            VStack(alignment: .leading, spacing: 2) {
                Text(brouillon.titre.isEmpty ? "Sans titre" : brouillon.titre).font(.headline).foregroundStyle(Jeton.texte).lineLimit(1)
                Label("Gardée sur cet iPhone", systemImage: "icloud.and.arrow.up").font(.subheadline).foregroundStyle(Jeton.texte2)
            }
            .padding(.vertical, 4)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(.rect)
        }
        .accessibilityElement(children: .combine)
        .accessibilityHint("Ouvre la note pour continuer")
    }
}
