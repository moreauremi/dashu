import Foundation
import Network
import Observation
import SurvolKit
import SwiftUI

/// La liste des notes, et celle qui est ouverte.
@Observable @MainActor
final class ModeleNotes {
    private(set) var notes: [ResumeNote] = []
    private(set) var horsLigne = false
    /// Rien n'est encore arrivé : des lignes grises, jamais une roue seule.
    private(set) var charge = true
    private(set) var erreur: String?
    var avis: Avis?
    /// Ce qui est déjà sur l'iPhone répond à chaque lettre ; le serveur complète quand la frappe s'arrête.
    var recherche = "" { didSet { if recherche != oldValue { filtrerIci() } } }
    /// La recherche à laquelle le serveur a répondu.
    private var repondue: [String] = []
    /// La dernière liste sans recherche.
    @ObservationIgnored private var toutes: [ResumeNote] = []
    @ObservationIgnored private var affichee: [String: String] = [:]
    @ObservationIgnored private var recue = Date.distantPast
    /// Compte les gestes : une lecture partie avant l'un d'eux ne le défait pas.
    @ObservationIgnored private var gestes = 0
    /// Une suppression en route : la ligne disparaît tout de suite, et revient si le serveur refuse.
    private var supprimees: Set<Int> = []
    private(set) var ouverte: ModeleNote?
    /// La page vide de « Nouvelle note », à la place de la note ouverte.
    private(set) var prise: PriseDeNote?
    /// Celle qu'on vient de quitter, tant qu'elle s'envoie : on peut y revenir.
    @ObservationIgnored private weak var partante: PriseDeNote?
    /// Les notes écrites ici que le serveur n'a pas encore.
    private(set) var enAttente: [Brouillon] = []
    /// La ligne que la liste croit choisie pendant qu'on écrit cette page.
    static let idDeLaPrise = -1
    var selection: Int? { prise == nil ? ouverte?.id : Self.idDeLaPrise }

    /// Une note a pu changer (fermée, supprimée, restaurée) : l'écran qui l'a ouverte relit sa propre liste.
    @ObservationIgnored var change: () async -> Void = {}

    @ObservationIgnored let session: Session
    @ObservationIgnored let espaces: EspaceActif
    @ObservationIgnored private let brouillons = Brouillons.deLApp

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
        session.resteUnBrouillon = { [brouillons] in !brouillons.tous.isEmpty }
    }

    var epinglees: [ResumeNote] { visibles.filter(\.pinned) }
    var autres: [ResumeNote] { visibles.filter { !$0.pinned } }
    private var visibles: [ResumeNote] { notes.filter { espaces.montre($0.space) && !supprimees.contains($0.id) } }

    private var mots: [String] { Recherche.mots(recherche) }
    /// Le serveur n'a pas encore répondu à ce qui est tapé.
    var attend: Bool { !mots.isEmpty && repondue != mots }

    // MARK: Lire

    private var query: [String: String] {
        var query = ["limit": "100"]
        if espaces.slug != EspaceActif.ensemble { query["space"] = espaces.slug }
        return query
    }

    /// La copie de l'iPhone, dès la première image de l'écran.
    func montrerLaCopie() {
        relireEnAttente()
        guard charge, let lu: Lu<[ResumeNote]> = session.client.enCache("/notes", query) else { return }
        recevoir(lu, query, gestes)
    }

    private func recevoir(_ lu: Lu<[ResumeNote]>, _ query: [String: String], _ depart: Int) {
        // La copie passe d'abord : elle ne défait pas un geste tout juste fait sur une liste plus récente.
        guard lu.date > recue || query != affichee else { return }
        recue = lu.date
        guard depart == gestes || query != affichee else { return }
        affichee = query
        withAnimation(charge ? nil : .default) {
            toutes = lu.valeur
            if mots.isEmpty { notes = toutes } else { filtrerIci() }
            charge = false
        }
    }

    private func filtrerIci() {
        let mots = self.mots
        guard !mots.isEmpty else {
            notes = toutes
            return
        }
        notes = Recherche.completer(toutes, avec: notes).filter { Recherche.correspond(mots, [$0.title, $0.excerpt]) }
    }

    /// Le même geste sur la liste et sur ce que la recherche en montre.
    private func changer(_ geste: (inout [ResumeNote]) -> Void) {
        gestes += 1
        withAnimation(.snappy) {
            geste(&toutes)
            geste(&notes)
        }
    }

    func charger() async {
        let mots = self.mots
        let depart = gestes
        var query = self.query
        if !mots.isEmpty { query["q"] = mots.joined(separator: " ") }
        do {
            let flux: AsyncThrowingStream<Lu<[ResumeNote]>, Error> = session.client.lire("/notes", query)
            for try await lu in flux {
                horsLigne = lu.horsLigne
                if mots.isEmpty {
                    recevoir(lu, query, depart)
                } else if mots == self.mots {
                    notes = Recherche.completer(notes, avec: lu.valeur)
                    repondue = mots
                    charge = false
                }
            }
            erreur = nil
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
            charge = false
            erreur = (error as? ErreurSurvol)?.phrase ?? "Les notes n’ont pas pu se charger."
            repondue = mots
            // Hors connexion, la recherche se fait dans ce qui est déjà là.
            if case ErreurSurvol.horsLigne = error, !mots.isEmpty {
                horsLigne = true
                erreur = nil
            }
        }
    }

    /// Les notes écrites sans réseau partent aussi sans ouvrir Notes ni l'Accueil (`RacineView`).
    static func envoyerLesNouvelles(_ session: Session, _ espaces: EspaceActif) async {
        guard let compte = espaces.moi?.id else { return }
        do { try await Brouillons.deLApp.envoyerLesNouvelles(client: session.client, compte: compte) } catch { session.noter(error) }
    }

    /// Ce qui attendait le réseau part, puis on dit ce qui est devenu une copie.
    func envoyerLesBrouillons() async {
        guard let compte = espaces.moi?.id else { return }
        relireEnAttente()
        let avant = enAttente.count
        do {
            let copies = try await brouillons.envoyer(client: session.client, compte: compte, sauf: ouverte?.id)
            if let copie = copies.first { avis = Avis(texte: "Un texte écrit hors connexion est gardé dans « \(copie) ».") }
        } catch { session.noter(error) }
        relireEnAttente()
        // Parties : elles entrent dans la liste.
        guard enAttente.count < avant else { return }
        await charger()
        await change()
    }

    // MARK: Nouvelle note

    /// Ouvre la page vide, ou celle qu'on avait commencée sans réseau. `titre` et `espace` : ceux d'un cours.
    func prendre(_ reprise: Brouillon? = nil, titre: String = "", dans espace: String? = nil) {
        guard !espaces.lectureSeule, let compte = espaces.moi?.id else { return }
        if let cle = reprise?.cle, !Brouillons.libre(cle) {
            // Elle s'envoie encore : on y revient ; partie d'un autre écran, elle n'est pas à nous.
            guard let partante, partante.cle == cle else { return }
            ouvrir(nil)
            prise = partante
            return
        }
        ouvrir(nil)
        prise = PriseDeNote(
            session: session, compte: compte, espace: espace ?? espaces.slug, brouillons: brouillons, reprise: reprise, titre: titre
        )
    }

    /// « OK » ou « Mise en forme » : la note se crée, puis se lit ou s'écrit dans l'éditeur.
    func terminerLaPrise(ecrire: Bool) async {
        guard let prise, !prise.envoi else { return }
        do {
            guard let note = try await prise.creer() else {
                self.prise = nil
                return
            }
            // Partie pendant l'envoi : la liste la montrera.
            guard self.prise === prise else {
                relireEnAttente()
                return await charger()
            }
            if ecrire {
                self.prise = nil
                await self.ecrire(dans: note)
            } else {
                let nouvelle = modele(note)
                await nouvelle.amorcer(note)
                self.prise = nil
                ouverte = nouvelle
                await charger()
            }
            await change()
        } catch {
            session.noter(error)
            let echec = (error as? ErreurSurvol) ?? .illisible
            guard session.etat == .connectee else { return }
            if echec.serveurInjoignable, !ecrire {
                if self.prise === prise { self.prise = nil }
                relireEnAttente()
                avis = Avis(texte: "Survol est injoignable : ta note est gardée sur cet iPhone, et partira toute seule.")
            } else {
                avis = Avis(texte: echec.serveurInjoignable ? "La mise en forme demande le réseau. Ton texte est gardé." : echec.phrase, sorte: .echec)
            }
        }
    }

    /// On quitte la page sans « OK » : comme « OK », sans ouvrir la note. Vide, il n'en reste rien.
    private func laisserLaPrise() {
        guard let prise else { return }
        self.prise = nil
        partante = prise
        prise.garder()
        relireEnAttente()
        // « OK » a déjà lancé la création : elle finira seule.
        guard !prise.vide, !prise.envoi else { return }
        Task {
            // Revenu, puis « OK », avant que cette sortie ne commence : l'envoi est déjà parti, un second ferait une note en double.
            guard !prise.envoi, prise.creee == nil else { return }
            do {
                if let note = try await prise.creer(), self.prise === prise {
                    // On y est revenu pendant l'envoi : la note prend la place de la page.
                    let nouvelle = modele(note)
                    await nouvelle.amorcer(note)
                    self.prise = nil
                    ouverte = nouvelle
                }
            } catch { session.noter(error) }
            relireEnAttente()
            await charger()
            await change()
        }
    }

    func relireEnAttente() {
        let compte = espaces.moi?.id
        let attendent = brouillons.tous.map(\.brouillon).filter { $0.cle != nil && $0.cle != prise?.cle && $0.compte == compte }
        withAnimation(.snappy) { enAttente = attendent.sorted { ($0.titre, $0.cle ?? "") < ($1.titre, $1.cle ?? "") } }
    }

    /// En Wi-Fi, garde le texte des notes récentes pour le métro. Doucement : le serveur limite le débit.
    func preparerLeHorsLigne() async {
        for await chemin in NWPathMonitor() {
            guard chemin.status == .satisfied, !chemin.isExpensive, !chemin.isConstrained else { return }
            break
        }
        for resume in notes {
            guard !Task.isCancelled else { return }
            let flux: AsyncThrowingStream<Lu<Note>, Error> = session.client.lire("/notes/\(resume.id)", [:])
            do {
                // La copie est à jour : quitter la boucle annule la demande au serveur.
                for try await lu in flux where lu.valeur.updated_at >= resume.updated_at { break }
            } catch { return }
            try? await Task.sleep(for: .milliseconds(600))
        }
    }

    // MARK: Ouvrir

    func ouvrir(_ id: Int?) {
        if prise != nil {
            guard id != Self.idDeLaPrise else { return }
            laisserLaPrise()
        }
        guard id != ouverte?.id else { return }
        if let ancienne = ouverte {
            Task {
                await ancienne.fermer()
                await envoyerLesBrouillons()
                await charger()
            }
        }
        guard let id else {
            ouverte = nil
            return
        }
        guard let resume = notes.first(where: { $0.id == id }) else {
            ouverte = nil
            Task { await ouvrirDepuisLeServeur(id) }
            return
        }
        ouverte = modele(id, resume.title, resume.space, resume.pinned)
    }

    /// Depuis l'Accueil ou la recherche : la note n'est pas dans cette liste, mais on sait déjà son titre.
    func ouvrir(_ resume: ResumeNote) {
        guard ouverte == nil else { return }
        ouverte = modele(resume.id, resume.title, resume.space, resume.pinned)
    }

    /// L'écran d'une note ouverte hors de l'onglet Notes s'en va.
    func fermer() async {
        laisserLaPrise()
        guard let ancienne = ouverte else { return }
        ouverte = nil
        await ancienne.fermer()
        await envoyerLesBrouillons()
        await change()
    }

    private func modele(_ id: Int, _ titre: String, _ espace: String, _ epinglee: Bool) -> ModeleNote {
        ModeleNote(id: id, titre: titre, espace: espace, epinglee: epinglee, session: session, espaces: espaces) { [weak self] in
            self?.ouvrir($0)
        }
    }

    private func modele(_ note: Note) -> ModeleNote { modele(note.id, note.title, note.space, note.pinned) }

    /// Le lien d'une note vers une autre, absente de la liste.
    private func ouvrirDepuisLeServeur(_ id: Int) async {
        do {
            let flux: AsyncThrowingStream<Lu<Note>, Error> = session.client.lire("/notes/\(id)", [:])
            for try await lu in flux {
                ouverte = modele(lu.valeur)
                return
            }
        } catch {
            dire(error)
        }
    }

    // MARK: Écrire, épingler, supprimer

    /// Une note qui vient d'être créée s'ouvre en écriture.
    func ecrire(dans note: Note) async {
        ouvrir(nil)
        let nouvelle = modele(note)
        ouverte = nouvelle
        await nouvelle.modifier()
        await charger()
    }

    func epingler(_ resume: ResumeNote) async {
        func poser(_ epinglee: Bool) {
            changer { liste in
                if let i = liste.firstIndex(where: { $0.id == resume.id }) { liste[i].pinned = epinglee }
            }
        }
        poser(!resume.pinned)
        do {
            let _: Note = try await session.client.ecrire(.patch, "/notes/\(resume.id)", ModifNote(pinned: !resume.pinned))
            await charger()
            await change()
        } catch {
            poser(resume.pinned)
            dire(error)
        }
    }

    func supprimer(_ id: Int) async {
        withAnimation(.snappy) { _ = supprimees.insert(id) }
        if let ancienne = ouverte, ancienne.id == id {
            ouverte = nil
            await ancienne.fermer()
        }
        do {
            try await session.client.supprimer("/notes/\(id)")
            brouillons.oublier(note: id)
            changer { $0.removeAll { $0.id == id } }
            avis = Avis(texte: "Note dans la corbeille", action: Avis.Action(titre: "Annuler") { [weak self] in
                Task { await self?.restaurer(id) }
            })
        } catch { dire(error) }
        withAnimation(.snappy) { _ = supprimees.remove(id) }
        await change()
    }

    private func restaurer(_ id: Int) async {
        do {
            let _: Vide = try await session.client.ecrire(.post, "/trash/note/\(id)/restore", Vide())
            await charger()
            await change()
        } catch {
            dire(error)
            // Toujours dans la corbeille : l'offre reste.
            guard (error as? ErreurSurvol)?.serveurInjoignable == true else { return }
            avis?.action = Avis.Action(titre: "Réessayer") { [weak self] in Task { await self?.restaurer(id) } }
        }
    }

    private func dire(_ erreur: any Error) {
        session.noter(erreur)
        avis = Avis(texte: (erreur as? ErreurSurvol)?.phrase ?? "Ça n’a pas marché. Réessaie.", sorte: .echec)
    }
}
