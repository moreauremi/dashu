import Foundation
import Network
import Observation
import SurvolKit

/// La liste des notes, et celle qui est ouverte.
@Observable @MainActor
final class ModeleNotes {
    private(set) var notes: [ResumeNote] = []
    private(set) var horsLigne = false
    /// Rien n'est encore arrivé : des lignes grises, jamais une roue seule.
    private(set) var charge = true
    private(set) var erreur: String?
    var avis: Avis?
    var recherche = ""
    /// Une suppression en route : la ligne disparaît tout de suite, et revient si le serveur refuse.
    private var supprimee: Int?
    private(set) var ouverte: ModeleNote?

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
    private var visibles: [ResumeNote] { notes.filter { espaces.montre($0.space) && $0.id != supprimee } }

    // MARK: Lire

    func charger() async {
        let mots = recherche.trimmingCharacters(in: .whitespacesAndNewlines)
        var query = ["limit": "100"]
        if !mots.isEmpty { query["q"] = mots }
        if espaces.slug != EspaceActif.ensemble { query["space"] = espaces.slug }
        do {
            let flux: AsyncThrowingStream<Lu<[ResumeNote]>, Error> = session.client.lire("/notes", query)
            for try await lu in flux {
                notes = lu.valeur
                horsLigne = lu.horsLigne
                charge = false
            }
            erreur = nil
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
            charge = false
            erreur = (error as? ErreurSurvol)?.phrase ?? "Les notes n’ont pas pu se charger."
            // Hors connexion, la recherche se fait dans ce qui est déjà là.
            if case ErreurSurvol.horsLigne = error, !mots.isEmpty {
                horsLigne = true
                notes = notes.filter { "\($0.title) \($0.excerpt)".localizedStandardContains(mots) }
                erreur = nil
            }
        }
    }

    /// Ce qui attendait le réseau part, puis on dit ce qui est devenu une copie.
    func envoyerLesBrouillons() async {
        guard let compte = espaces.moi?.id else { return }
        do {
            let copies = try await brouillons.envoyer(client: session.client, compte: compte, sauf: ouverte?.id)
            if let copie = copies.first { avis = Avis(texte: "Un texte écrit hors connexion est gardé dans « \(copie) ».") }
        } catch { session.noter(error) }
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

    // MARK: Créer, épingler, supprimer

    func creer(_ titre: String) async {
        do {
            let note: Note = try await session.client.ecrire(.post, "/notes", NouvelleNote(title: titre, space: espaces.slug))
            await ecrire(dans: note)
        } catch { dire(error) }
    }

    /// Une note qui vient d'être créée s'ouvre en écriture.
    func ecrire(dans note: Note) async {
        ouvrir(nil)
        let nouvelle = modele(note)
        ouverte = nouvelle
        await nouvelle.modifier()
        await charger()
    }

    func epingler(_ resume: ResumeNote) async {
        do {
            let _: Note = try await session.client.ecrire(.patch, "/notes/\(resume.id)", ModifNote(pinned: !resume.pinned))
            await charger()
        } catch { dire(error) }
    }

    func supprimer(_ id: Int) async {
        supprimee = id
        if let ancienne = ouverte, ancienne.id == id {
            ouverte = nil
            await ancienne.fermer()
        }
        do {
            try await session.client.supprimer("/notes/\(id)")
            brouillons.oublier(note: id)
            notes.removeAll { $0.id == id }
            avis = Avis(texte: "Note supprimée", action: Avis.Action(titre: "Annuler") { [weak self] in
                Task { await self?.restaurer(id) }
            })
        } catch { dire(error) }
        supprimee = nil
        await change()
    }

    private func restaurer(_ id: Int) async {
        do {
            let _: Vide = try await session.client.ecrire(.post, "/trash/note/\(id)/restore", Vide())
            await charger()
            await change()
        } catch { dire(error) }
    }

    private func dire(_ erreur: any Error) {
        session.noter(erreur)
        avis = Avis(texte: (erreur as? ErreurSurvol)?.phrase ?? "Ça n’a pas marché. Réessaie.", sorte: .echec)
    }
}
