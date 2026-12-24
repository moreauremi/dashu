import Observation
import SurvolKit
import SwiftUI

/// Les tableaux des espaces qu'on voit. Un geste se montre tout de suite ; un refus le défait et le dit.
@Observable @MainActor
final class ModeleTableaux {
    enum Chargement: Equatable { case premier, pret, echec(ErreurSurvol) }

    private(set) var chargement = Chargement.premier
    private(set) var horsLigne = false
    /// Le tableau neuf se crée : le bouton attend, une seule fois.
    private(set) var creation = false
    var avis: Avis?
    /// Celui qu'on dessine, en plein écran.
    var ouvert: Tableau?
    private var tous: [Tableau] = []

    @ObservationIgnored let session: Session
    @ObservationIgnored let espaces: EspaceActif
    @ObservationIgnored private var recue = Date.distantPast
    /// Compte les gestes : une lecture partie avant l'un d'eux ne le défait pas.
    @ObservationIgnored private var gestes = 0

    init(session: Session, espaces: EspaceActif) {
        self.session = session
        self.espaces = espaces
    }

    /// Le dernier modifié d'abord.
    var tableaux: [Tableau] {
        tous.filter { espaces.montre($0.space) }.sorted { ($0.updated_at, $0.id) > ($1.updated_at, $1.id) }
    }

    var peutModifier: Bool { !horsLigne && !espaces.lectureSeule }

    // MARK: Lire

    /// La copie de l'iPhone, avant la première image. `charger` prend la suite.
    func montrerLaCopie() {
        guard chargement == .premier, let lu: Lu<[Tableau]> = session.client.enCache("/tableaux") else { return }
        recevoir(lu, gestes)
    }

    func charger() async {
        let depart = gestes
        do {
            let flux: AsyncThrowingStream<Lu<[Tableau]>, Error> = session.client.lire("/tableaux", [:])
            for try await lu in flux {
                horsLigne = lu.horsLigne
                recevoir(lu, depart)
            }
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
            let erreur = (error as? ErreurSurvol) ?? .illisible
            horsLigne = erreur.serveurInjoignable
            if chargement != .pret {
                chargement = .echec(erreur)
            } else if erreur != .deconnecte {
                avis = Avis(texte: erreur.phrase, sorte: .echec)
            }
        }
    }

    private func recevoir(_ lu: Lu<[Tableau]>, _ depart: Int) {
        guard lu.date > recue else { return }
        recue = lu.date
        guard depart == gestes else { return }
        withAnimation(chargement == .pret ? .default : nil) {
            tous = lu.valeur
            chargement = .pret
        }
    }

    // MARK: Les gestes

    private func agir(_ geste: () -> Void) {
        gestes += 1
        withAnimation(.snappy, geste)
    }

    /// Un toucher, et on dessine : le titre se donne ensuite, dans la barre.
    func creer() async {
        guard peutModifier, !creation else { return }
        creation = true
        defer { creation = false }
        do {
            let neuf: Tableau = try await session.client.ecrire(.post, "/tableaux", NouveauTableau(space: espaces.slug))
            agir { tous.append(neuf) }
            ouvert = neuf
        } catch { dire(error) }
    }

    func renommer(_ id: Int, _ saisi: String) async {
        let titre = saisi.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let avant = tous.first(where: { $0.id == id }), !titre.isEmpty, titre != avant.title else { return }
        poser(titre, sur: id)
        do {
            let rendu: Tableau = try await session.client.ecrire(.patch, "/tableaux/\(id)", ["title": titre])
            poser(rendu.title, sur: id)
        } catch {
            poser(avant.title, sur: id)
            dire(error)
        }
    }

    /// Le titre donné ici, ou par quelqu'un d'autre pendant qu'on dessine.
    func poser(_ titre: String, sur id: Int) {
        guard let i = tous.firstIndex(where: { $0.id == id }), tous[i].title != titre else { return }
        agir { tous[i].title = titre }
    }

    func supprimer(_ tableau: Tableau) async {
        agir { tous.removeAll { $0.id == tableau.id } }
        do {
            try await session.client.supprimer("/tableaux/\(tableau.id)")
            avis = Avis(texte: "Tableau dans la corbeille", action: Avis.Action(titre: "Annuler") { [weak self] in
                Task { await self?.restaurer(tableau) }
            })
        } catch {
            agir { tous.append(tableau) }
            dire(error)
        }
    }

    private func restaurer(_ tableau: Tableau) async {
        do {
            let _: Vide = try await session.client.ecrire(.post, "/trash/tableau/\(tableau.id)/restore", Vide())
            agir { tous.append(tableau) }
        } catch {
            dire(error)
            // Toujours dans la corbeille : l'offre reste.
            guard (error as? ErreurSurvol)?.serveurInjoignable == true else { return }
            avis?.action = Avis.Action(titre: "Réessayer") { [weak self] in Task { await self?.restaurer(tableau) } }
        }
    }

    /// Supprimé, ou plus partagé, pendant qu'il était ouvert.
    func disparu(_ id: Int) {
        agir { tous.removeAll { $0.id == id } }
        ouvert = nil
        avis = Avis(texte: "Ce tableau n’existe plus, ou tu n’y as plus accès.", sorte: .echec)
    }

    private func dire(_ erreur: any Error) {
        guard !(erreur is CancellationError) else { return }
        session.noter(erreur)
        let erreur = (erreur as? ErreurSurvol) ?? .illisible
        if erreur != .deconnecte { avis = Avis(texte: erreur.phrase, sorte: .echec) }
    }
}
