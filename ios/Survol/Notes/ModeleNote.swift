import Observation
import SurvolKit
import SwiftUI
import UIKit

/// Une note ouverte : la lecture native, l'éditeur web dessous, et le texte que le serveur n'a pas encore.
/// Il vit dans `ModeleNotes`, pas dans l'écran : ouvrir ou fermer un iPhone Duo ne perd rien.
@Observable @MainActor
final class ModeleNote: Identifiable {
    /// Ce qui se passe quand on ne peut plus écrire, avec un choix à faire.
    enum Annonce: Identifiable, Equatable {
        case message(String)
        /// Plus d'accès, avec un texte jamais parti : à la personne de dire si elle le garde.
        case garder

        var id: String {
            switch self {
            case .message(let texte): texte
            case .garder: "garder"
            }
        }
    }

    let id: Int
    private(set) var titre: String
    private(set) var espace: String
    private(set) var epinglee: Bool
    private(set) var note: Note?
    private(set) var blocs: [BlocNote] = []
    private(set) var horsLigne = false
    private(set) var erreur: String?
    /// La page web est montrée à la place de la lecture native.
    private(set) var enDirect = false
    /// La personne écrit : barre de format, barre d'onglets cachée.
    private(set) var ecriture = false
    /// « Modifier » touché avant que la page soit prête.
    private(set) var attend = false
    var annonce: Annonce?
    /// Bougé seulement par la lecture native ; très haut tant qu'elle n'a pas défilé.
    /// Écrit à chaque image du défilement : personne ne doit se redessiner pour lui.
    @ObservationIgnored var defilement: CGFloat = -.greatestFiniteMagnitude
    /// La page se recharge (iOS l'a fermée pendant une longue pause) : là où on en était, la lecture qui revient l'ignore.
    @ObservationIgnored private var reprise: CGFloat?

    let editeur: EditeurWeb
    let photos: PhotosDeNote
    let images: ImagesDeNote
    let recherche = RechercheNote()
    @ObservationIgnored private let session: Session
    @ObservationIgnored private let espaces: EspaceActif
    @ObservationIgnored private let brouillons: Brouillons
    @ObservationIgnored private let ouvrirNote: (Int) -> Void
    /// La page ouverte a écrit un brouillon qui n'est pas encore au serveur.
    @ObservationIgnored private var aEcrit = false

    /// Le titre, l'espace et l'épingle connus de la liste s'affichent avant le texte.
    init(
        id: Int, titre: String, espace: String, epinglee: Bool,
        session: Session, espaces: EspaceActif, brouillons: Brouillons = .deLApp, ouvrirNote: @escaping (Int) -> Void
    ) {
        self.id = id
        self.titre = titre
        self.espace = espace
        self.epinglee = epinglee
        self.session = session
        self.espaces = espaces
        self.brouillons = brouillons
        self.ouvrirNote = ouvrirNote
        let editeur = EditeurWeb(note: id, client: session.client, serveur: session.serveur)
        self.editeur = editeur
        photos = PhotosDeNote(note: id, editeur: editeur, envois: session.envois)
        images = ImagesDeNote(session: session)
        photos.dire = { [weak self] in self?.annonce = .message($0) }
        // Arrivée pendant la lecture : la page, qui l'a, prend la place de la copie, qui ne l'a pas.
        photos.posee = { [weak self] in self?.passerEnDirect() }
        editeur.recevoir = { [weak self] in self?.recevoir($0) }
        editeur.echouer = { [weak self] in self?.echec($0) }
        editeur.avantDeRecharger = { [weak self] in
            // Le temps du chargement, la lecture native revient.
            if let self, enDirect { reprise = editeur.web.scrollView.contentOffset.y }
            self?.enDirect = false
            await self?.libererLeBrouillon()
        }
        editeur.ouvrirLien = { [weak self] in self?.ouvrir($0) }
    }

    // MARK: Lire

    func charger() async {
        // Pendant le direct, la page est plus à jour que l'API.
        guard !enDirect else { return }
        // Un texte d'une fois précédente (app tuée, tunnel) part avant tout : la note lue ensuite le contient.
        if editeur.phase == .fermee { await libererLeBrouillon() }
        do {
            let flux: AsyncThrowingStream<Lu<Note>, Error> = session.client.lire("/notes/\(id)", [:])
            for try await lu in flux {
                horsLigne = lu.horsLigne
                await montrer(lu.valeur)
            }
            erreur = nil
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
            let phrase = (error as? ErreurSurvol)?.phrase ?? "La note n’a pas pu s’ouvrir."
            if note == nil { erreur = phrase }
            return
        }
        // La page se prépare pendant la lecture : « Modifier » n'attend pas, et les présents s'affichent.
        if peutModifier { await editeur.ouvrir() }
    }

    /// Une note qu'on vient d'écrire : son texte est déjà là, la lecture n'a rien à attendre.
    func amorcer(_ note: Note) async { await montrer(note) }

    private func montrer(_ lue: Note) async {
        photos.ecrit(lue.body_md)
        if note?.body_md != lue.body_md { blocs = await Self.decouper(lue.body_md) }
        note = lue
        titre = lue.title
        espace = lue.space
        epinglee = lue.pinned
        recherche.lire(titre: titre, blocs: blocs)
    }

    /// « Rechercher dans la note », sans passer en écriture : la barre d'iOS, sur ce qui est affiché.
    func chercher() {
        if enDirect { editeur.chercher() } else { recherche.ouvrir() }
    }

    /// Une longue note se découpe hors du fil principal.
    @concurrent nonisolated static func decouper(_ markdown: String) async -> [BlocNote] { BlocNote.lire(markdown) }

    // MARK: Écrire

    /// Sans compte connu, un brouillon ne pourrait pas se garder : on n'écrit pas.
    var peutModifier: Bool { !horsLigne && !espaces.lectureSeule && espaces.moi != nil && note != nil }

    func modifier() async {
        attend = true
        if editeur.phase == .fermee { await editeur.ouvrir() }
        if editeur.phase == .prete { await commencer() }
    }

    private func commencer() async {
        await editeur.dessinee()
        // Pendant l'attente, la page a pu se fermer ou se recharger.
        guard attend || ecriture, editeur.phase == .prete else { return }
        attend = false
        ecriture = true
        passerEnDirect()
        editeur.ecrire()
    }

    /// Des photos choisies ou prises ; on reprend ensuite le texte où il en était.
    func ajouter(photos sources: [URL]) async {
        await photos.ajouter(sources, espace: espace)
        if ecriture { editeur.ecrire() }
    }

    /// La page prend la place de la lecture, au même endroit du texte.
    private func passerEnDirect() {
        guard !enDirect else { return }
        recherche.fermer()
        let vue = editeur.web.scrollView
        let haut = -vue.adjustedContentInset.top
        let bas = max(haut, vue.contentSize.height - vue.bounds.height + vue.adjustedContentInset.bottom)
        vue.setContentOffset(CGPoint(x: 0, y: min(max(reprise ?? defilement, haut), bas)), animated: false)
        reprise = nil
        enDirect = true
    }

    /// « OK ». La page reste affichée : on continue de voir les autres écrire.
    func terminer() async {
        ecriture = false
        attend = false
        _ = await editeur.terminer()
    }

    /// On quitte la note : ce qui manque au serveur est dans le brouillon, `ModeleNotes` l'enverra.
    func fermer() async {
        recherche.fermer()
        reprise = nil
        if editeur.phase == .prete { await terminer() }
        editeur.fermer()
        enDirect = false
    }

    private func revenirALaLecture() {
        ecriture = false
        attend = false
        enDirect = false
    }

    // MARK: Ce que dit l'éditeur

    private func recevoir(_ message: MessagePont) {
        switch message {
        case .pret:
            photos.pagePrete()
            if attend || ecriture { Task { await commencer() } }
        case .pairs(let liste):
            // Quelqu'un est là : on montre le direct plutôt qu'une copie.
            guard !liste.isEmpty else { return }
            Task {
                await editeur.dessinee()
                if editeur.phase == .prete, !editeur.pairs.isEmpty { passerEnDirect() }
            }
        case .brouillon(let titre, let md, let revision):
            aEcrit = true
            if garder(titre, md, revision) { photos.ecrit(md) }
        case .copie(let titre, let md):
            garder(titre, md, nil)
            Task {
                await envoyerLeBrouillon()
                annonce = .message("Quelqu’un a supprimé le passage que tu écrivais hors connexion. Ton texte est gardé dans « \(Brouillons.titreDeCopie(titre)) ».")
            }
        case .confirme(let titre, let md):
            // Le serveur a ce texte-là, et pas seulement « tout est enregistré » : la page le dit aussi en s'ouvrant.
            if brouillons.oublier(note: id, si: (titre, md)) { aEcrit = false }
            photos.ecrit(md)
        case .etat(.horsLigne, _) where attend && editeur.phase == .charge:
            attend = false
            annonce = .message("Impossible d’écrire pour l’instant : Survol ne répond pas. Tu peux lire la note, et réessayer dans un moment.")
        case .etat(.conflit, _):
            Task { await apresConflit() }
        case .etat(.partie, _):
            revenirALaLecture()
            editeur.fermer()
            annonce = aEcrit ? .garder : .message("Tu n’as plus accès à cette note.")
        case .etat(.complet, _):
            revenirALaLecture()
            editeur.fermer()
            annonce = .message("Vous êtes déjà 20 sur cette note. Tu peux la lire, et réessayer plus tard.")
            Task { await envoyerLeBrouillon() }
        case .etat(.enregistre, _):
            // Une photo refusée pendant la coupure se pose maintenant.
            photos.accorder()
        case .photo(let action):
            photos.recevoir(action)
        case .image(let fichier):
            images.agrandir(fichier)
        case .etat, .selection, .menu:
            break
        }
    }

    /// Vrai : le texte est sur l'iPhone.
    @discardableResult
    private func garder(_ titre: String, _ md: String, _ revision: Int?) -> Bool {
        // Un message en vol ne recrée pas un fichier que la déconnexion vient d'effacer.
        guard session.etat == .connectee else { return false }
        guard let compte = espaces.moi?.id else {
            annonce = .message("Ton texte ne peut pas être gardé sur cet iPhone pour l’instant. Ne ferme pas la note avant qu’elle soit enregistrée.")
            return false
        }
        do {
            try brouillons.garder(Brouillon(compte: compte, note: id, espace: espace, titre: titre, md: md, revision: revision))
            return true
        } catch {
            annonce = .message("L’iPhone n’a plus de place pour garder ton texte. Ne ferme pas la note avant qu’elle soit enregistrée.")
            return false
        }
    }

    /// La note a changé hors du direct : rien n'est écrasé, notre texte devient une copie, et on repart du serveur.
    private func apresConflit() async {
        let avait = brouillons.lire(note: id)
        revenirALaLecture()
        editeur.fermer()
        let copies = await envoyerLeBrouillon()
        if let copie = copies.first {
            annonce = .message("Cette note a changé ailleurs pendant que tu écrivais. Ton texte est gardé dans « \(copie) ».")
        } else if avait != nil, brouillons.lire(note: id) != nil {
            annonce = .message("Cette note a changé ailleurs. Ton texte est gardé sur cet iPhone, et partira au retour du réseau.")
        }
        await charger()
    }

    @discardableResult
    private func envoyerLeBrouillon() async -> [String] {
        guard let compte = espaces.moi?.id else { return [] }
        do { return try await brouillons.envoyer(client: session.client, compte: compte) } catch {
            session.noter(error)
            return []
        }
    }

    /// Avant d'ouvrir la page : le brouillon est envoyé ou, à défaut, mis de côté. Le prochain ne l'écrasera pas.
    private func libererLeBrouillon() async {
        aEcrit = false
        guard brouillons.lire(note: id) != nil else { return }
        let copies = await envoyerLeBrouillon()
        if let copie = copies.first { annonce = .message("Un texte écrit hors connexion est gardé dans « \(copie) ».") }
        try? brouillons.mettreDeCote(note: id)
    }

    /// Réponse à « Garder mon texte ? » : une note à soi, ou rien.
    func garderLeTexte(oui: Bool) async {
        guard oui else { return brouillons.oublier(note: id) }
        try? brouillons.mettreDeCote(note: id)
        await envoyerLeBrouillon()
    }

    private func echec(_ erreur: any Error) {
        session.noter(erreur)
        let voulait = attend || ecriture
        revenirALaLecture()
        if voulait { annonce = .message((erreur as? ErreurSurvol)?.phrase ?? "L’éditeur n’a pas pu s’ouvrir.") }
    }

    // MARK: Liens

    func ouvrir(_ adresse: URL) {
        ouvrir(LienNote(adresse, serveur: session.serveur))
    }

    private(set) var courriel: URL?
    func oublierLeCourriel() { courriel = nil }

    private func ouvrir(_ lien: LienNote?) {
        switch lien {
        case .note(let id): ouvrirNote(id)
        case .web(let adresse): UIApplication.shared.open(adresse)
        case .courriel(let adresse): courriel = adresse
        case nil: annonce = .message("Ce lien ne s’ouvre pas depuis une note.")
        }
    }

    // MARK: Le menu « … »

    func epingler() async { await changer(ModifNote(pinned: !epinglee)) }
    func deplacer(vers slug: String) async { await changer(ModifNote(space: slug)) }

    private func changer(_ modif: ModifNote) async {
        do {
            let rendue: Note = try await session.client.ecrire(.patch, "/notes/\(id)", modif)
            await montrer(rendue)
        } catch {
            session.noter(error)
            annonce = .message((error as? ErreurSurvol)?.phrase ?? "Ça n’a pas marché. Réessaie.")
        }
    }
}
