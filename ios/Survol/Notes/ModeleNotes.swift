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
    var annonce: String?
    var recherche = ""
    /// La note qu'on vient de supprimer, le temps d'« Annuler ».
    private(set) var supprimee: ResumeNote?
    private(set) var ouverte: ModeleNote?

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
    private var visibles: [ResumeNote] { notes.filter { espaces.montre($0.space) && $0.id != supprimee?.id } }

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
            if let copie = copies.first { annonce = "Un texte écrit hors connexion est gardé dans « \(copie) »." }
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
            var garde = false
            do {
                for try await lu in flux {
                    // La copie est à jour : quitter la boucle annule la demande au serveur.
                    garde = lu.valeur.updated_at >= resume.updated_at
                    if garde { break }
                }
            } catch { return }
            if !garde { try? await Task.sleep(for: .seconds(1)) }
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
        ouverte = modele(resume)
    }

    private func modele(_ resume: ResumeNote) -> ModeleNote {
        ModeleNote(resume, session: session, espaces: espaces) { [weak self] in self?.ouvrir($0) }
    }

    /// Le lien d'une note vers une autre, absente de la liste.
    private func ouvrirDepuisLeServeur(_ id: Int) async {
        do {
            let flux: AsyncThrowingStream<Lu<Note>, Error> = session.client.lire("/notes/\(id)", [:])
            for try await lu in flux { ouverte = modele(ResumeNote(lu.valeur)); return }
        } catch {
            session.noter(error)
            annonce = (error as? ErreurSurvol)?.phrase
        }
    }

    // MARK: Créer, épingler, supprimer

    func creer(_ titre: String) async {
        do {
            let note: Note = try await session.client.ecrire(.post, "/notes", NouvelleNote(title: titre, space: espaces.slug))
            let resume = ResumeNote(note)
            notes.insert(resume, at: 0)
            ouvrir(note.id)
            await ouverte?.modifier()
        } catch { dire(error) }
    }

    func epingler(_ resume: ResumeNote) async {
        do {
            let _: Note = try await session.client.ecrire(.patch, "/notes/\(resume.id)", ModifNote(pinned: !resume.pinned))
            await charger()
        } catch { dire(error) }
    }

    func supprimer(_ id: Int) async {
        guard let resume = notes.first(where: { $0.id == id }) ?? ouverte?.resume else { return }
        if ouverte?.id == id {
            await ouverte?.fermer()
            ouverte = nil
        }
        supprimee = resume
        do {
            try await session.client.supprimer("/notes/\(id)")
            brouillons.oublier(note: id)
            notes.removeAll { $0.id == id }
        } catch {
            supprimee = nil
            dire(error)
        }
    }

    func annulerLaSuppression() async {
        guard let resume = supprimee else { return }
        supprimee = nil
        do {
            let _: Vide = try await session.client.ecrire(.post, "/trash/note/\(resume.id)/restore", Vide())
            await charger()
        } catch { dire(error) }
    }

    func oublierLaSuppression() { supprimee = nil }

    private func dire(_ erreur: any Error) {
        session.noter(erreur)
        annonce = (erreur as? ErreurSurvol)?.phrase ?? "Ça n’a pas marché. Réessaie."
    }
}

extension ResumeNote {
    /// Une note entière, vue comme une ligne de la liste.
    init(_ note: Note) {
        self.init(
            id: note.id, title: note.title, space: note.space, pinned: note.pinned,
            tags: note.tags, excerpt: String(note.body_md.prefix(200)), updated_at: note.updated_at
        )
    }
}
