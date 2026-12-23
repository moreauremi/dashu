import Foundation
import Observation
import SurvolKit
import SwiftUI

/// Un endroit où l'on regarde : la racine d'un espace (`dossier` nul) ou un de ses dossiers.
struct Lieu: Hashable {
    let espace: String
    let dossier: Int?
}

/// Ce que l'on ouvre avec le système : l'aperçu (QuickLook), la feuille de partage, « Enregistrer dans Fichiers ».
enum Presentation: Identifiable {
    case partage(URL)
    case enregistrement(URL)

    var id: String {
        switch self {
        case .partage(let u): "partage-\(u.path)"
        case .enregistrement(let u): "enregistrement-\(u.path)"
        }
    }
}

/// Les fichiers et les dossiers de tous les espaces. Chaque geste part au serveur, puis change l'écran : un refus dit
/// pourquoi et ne laisse rien de moitié fait. Les fichiers ouverts vont dans `ouverts/`, dans le cache du compte
/// (protégé, hors sauvegarde, effacé à la déconnexion et au lancement suivant).
@Observable @MainActor
final class ModeleFichiers {
    enum Chargement: Equatable { case premier, pret, echec(ErreurSurvol) }

    private(set) var dossiers: [Dossier] = []
    private(set) var arbre = ArbreFichiers(dossiers: [])
    private(set) var fichiers: [Lieu: [Fichier]] = [:]
    private(set) var chargements: [Lieu: Chargement] = [:]
    /// La liste d'un lieu a atteint le plafond de 200 fichiers du serveur : la fin n'est pas montrée.
    private(set) var tronques: Set<Lieu> = []
    private(set) var stockage: Stockage?
    private(set) var horsLigne = false
    var avis: Avis?
    /// Ouvert par QuickLook.
    var apercu: FichierOuvert?
    var presentation: Presentation?
    /// Un téléchargement en cours (le nom du fichier) ; on peut l'annuler.
    var telechargement: Fichier? { ouvreur.lent ? ouvreur.telechargement : nil }
    /// L'anneau autour de la vignette du fichier qui arrive.
    func progression(de fichier: Fichier) -> Double? { ouvreur.telechargement?.id == fichier.id ? ouvreur.progression : nil }

    let envois: EnvoisEnCours
    let vignettes: Vignettes

    @ObservationIgnored private let session: Session
    private let ouvreur: OuvreurFichiers
    /// La copie de l'iPhone passe d'abord : elle ne défait ni une liste plus récente, ni un geste tout juste fait.
    @ObservationIgnored private var recues: [Lieu: Date] = [:]
    @ObservationIgnored private var dossiersRecus = Date.distantPast
    /// Compte les gestes : une lecture partie avant l'un d'eux ne le défait pas.
    @ObservationIgnored private var gestes = 0
    /// Compte les envois rangés par le serveur : une lecture partie avant l'un d'eux ne l'a pas, et se refait.
    @ObservationIgnored private var arrives = 0

    init(session: Session) {
        self.session = session
        ouvreur = OuvreurFichiers(session: session)
        envois = session.envois
        vignettes = Vignettes(session: session)
    }

    /// Pas dans l'`init` : SwiftUI en crée d'autres, aussitôt jetés, qui prendraient la place du vrai.
    func ecouterLesEnvois() {
        envois.termine = { [weak self] fichier in self?.apparu(fichier) }
    }

    /// Un geste de la personne, ou ce qu'il devient : il se voit tout de suite.
    private func agir(_ geste: () -> Void) {
        gestes += 1
        withAnimation(.snappy, geste)
    }

    // MARK: Lire

    func fichiers(de lieu: Lieu, tri: TriFichiers) -> [Fichier] { tri.trier(fichiers[lieu] ?? []) }

    func sousDossiers(de lieu: Lieu) -> [Dossier] { arbre.enfants(de: lieu.dossier, espace: lieu.espace) }

    func chargement(de lieu: Lieu) -> Chargement { chargements[lieu] ?? .premier }

    private func requete(_ lieu: Lieu) -> [String: String] {
        var requete = ["space": lieu.espace, "limit": "200"]
        if let d = lieu.dossier { requete["folder"] = String(d) }
        return requete
    }

    /// Dès la première image de l'écran, ce que l'iPhone a déjà.
    func montrerLaCopie(_ lieu: Lieu) {
        if dossiers.isEmpty, let lu: Lu<[Dossier]> = session.client.enCache("/folders") {
            dossiersRecus = lu.date
            changerDossiers(lu.valeur)
        }
        if chargements[lieu] == nil, let lu: Lu<[Fichier]> = session.client.enCache("/files", requete(lieu)) { recevoir(lu, lieu, gestes) }
    }

    private func recevoir(_ lu: Lu<[Fichier]>, _ lieu: Lieu, _ depart: Int) {
        guard lu.date > recues[lieu] ?? .distantPast else { return }
        recues[lieu] = lu.date
        guard depart == gestes || chargements[lieu] != .pret else { return }
        withAnimation(chargements[lieu] == .pret ? .default : nil) {
            // Sans `folder`, le serveur rend aussi ce qui est rangé dans les dossiers : la racine ne garde que le sien.
            fichiers[lieu] = lieu.dossier == nil ? lu.valeur.filter { $0.folder == nil } : lu.valeur
            if lu.valeur.count >= 200 { tronques.insert(lieu) } else { tronques.remove(lieu) }
            chargements[lieu] = .pret
        }
    }

    /// Les fichiers d'un lieu. Les dossiers se chargent à part (`chargerTout`), en même temps.
    func charger(_ lieu: Lieu) async {
        let depart = gestes
        let arrivesAvant = arrives
        do {
            let flux: AsyncThrowingStream<Lu<[Fichier]>, Error> = session.client.lire("/files", requete(lieu))
            for try await lu in flux {
                horsLigne = lu.horsLigne
                if arrives == arrivesAvant { recevoir(lu, lieu, depart) } else { recues[lieu] = lu.date }
            }
            if arrives != arrivesAvant { await charger(lieu) }
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
            let erreur = (error as? ErreurSurvol) ?? .illisible
            if chargements[lieu] != .pret { chargements[lieu] = .echec(erreur) }
            else if erreur != .deconnecte { avis = Avis(texte: erreur.phrase, sorte: .echec) }
        }
    }

    /// Les fichiers du lieu, les dossiers et la jauge, en même temps.
    func chargerTout(_ lieu: Lieu) async {
        async let arbreCharge: Void = chargerDossiers()
        async let jaugeChargee: Void = chargerStockage()
        await charger(lieu)
        await arbreCharge
        await jaugeChargee
    }

    func chargerDossiers() async {
        let depart = gestes
        do {
            let flux: AsyncThrowingStream<Lu<[Dossier]>, Error> = session.client.lire("/folders", [:])
            for try await lu in flux where lu.date > dossiersRecus {
                dossiersRecus = lu.date
                guard depart == gestes || dossiers.isEmpty else { continue }
                withAnimation(dossiers.isEmpty ? nil : .default) { changerDossiers(lu.valeur) }
            }
        } catch is CancellationError {
            return
        } catch {
            session.noter(error)
        }
    }

    /// La jauge : sans la route `/files/stockage` (404), elle reste cachée et le serveur décide seul.
    func chargerStockage() async {
        do {
            let flux: AsyncThrowingStream<Lu<Stockage>, Error> = session.client.lire("/files/stockage", [:])
            for try await lu in flux { stockage = lu.valeur }
        } catch is CancellationError {
            return
        } catch ErreurSurvol.refus(code: 404, message: _) {
            stockage = nil
        } catch {
            session.noter(error)
        }
    }

    /// Dans ce que l'app a déjà lu de cet espace, à chaque lettre. `deja` : ce que la recherche montrait.
    func trouverIci(_ texte: String, espace: String, deja: [Fichier]) -> [Fichier] {
        let mots = Recherche.mots(texte)
        let ici = fichiers.values.joined().filter { $0.space == espace }
        return TriFichiers.nom.trier(Recherche.completer(ici, avec: deja).filter { Recherche.correspond(mots, [$0.name]) })
    }

    /// La recherche du serveur (nom, accents ignorés) dans un espace : tout ce qu'il contient, dossiers compris.
    func chercher(_ texte: String, espace: String) async -> [Fichier]? {
        do {
            let flux: AsyncThrowingStream<Lu<[Fichier]>, Error> = session.client.lire("/files", ["space": espace, "q": texte, "limit": "100"])
            var dernier: [Fichier]?
            for try await lu in flux { dernier = lu.valeur; horsLigne = lu.horsLigne }
            return dernier
        } catch is CancellationError {
            return nil
        } catch {
            session.noter(error)
            if (error as? ErreurSurvol) != .deconnecte { avis = Avis(texte: ((error as? ErreurSurvol) ?? .illisible).phrase, sorte: .echec) }
            return nil
        }
    }

    /// Un fichier que l'envoi vient de ranger : il entre dans la liste de son lieu, et la jauge se met à jour.
    private func apparu(_ fichier: Fichier) {
        arrives += 1
        withAnimation(.snappy) { ranger(fichier) }
        Task { await chargerStockage() }
    }

    private func ranger(_ fichier: Fichier) {
        let lieu = Lieu(espace: fichier.space, dossier: fichier.folder)
        var liste = fichiers[lieu] ?? []
        liste.removeAll { $0.id == fichier.id }
        liste.append(fichier)
        // Un lieu qu'on n'a pas encore ouvert se charge en entier à sa première visite.
        if chargements[lieu] != nil { fichiers[lieu] = liste }
    }

    // MARK: Ouvrir, partager, enregistrer

    /// `modifier` : un fichier Markdown, à changer en note.
    func ouvrir(_ fichier: Fichier, modifier: Bool = false) {
        telecharger(fichier) { self.apercu = FichierOuvert(fichier: fichier, url: $0, modifier: modifier) }
    }

    /// Devenu une note, il est dans la corbeille.
    func converti(_ fichier: Fichier) {
        agir { retirer(fichier) }
        Task { await chargerStockage() }
    }

    func partager(_ fichier: Fichier) { telecharger(fichier) { self.presentation = .partage($0) } }
    func enregistrer(_ fichier: Fichier) { telecharger(fichier) { self.presentation = .enregistrement($0) } }

    func annulerTelechargement() { ouvreur.annuler() }

    private func telecharger(_ fichier: Fichier, suite: @escaping @MainActor (URL) -> Void) {
        ouvreur.telecharger(fichier, echec: { self.avis = $0 }, suite: suite)
    }

    // MARK: Fichiers : renommer, déplacer, supprimer

    /// `saisi` : le nom sans l'extension, qui ne change jamais. Rend vrai si le serveur l'a pris.
    @discardableResult
    func renommer(_ fichier: Fichier, saisi: String) async -> Bool {
        guard let nom = NomsFichiers.renomme(ancien: fichier.name, saisi: saisi) else {
            avis = Avis(texte: "Donne un nom au fichier.", sorte: .echec)
            return false
        }
        if nom == fichier.name { return true }
        var change = fichier
        change.name = nom
        return await modifier(fichier, change, ModifFichier(name: nom))
    }

    /// `espace` : celui d'arrivée ; `dossier` nul : sa racine.
    @discardableResult
    func deplacer(_ fichier: Fichier, vers dossier: Int?, dans espace: String) async -> Bool {
        let ailleurs = espace != fichier.space
        var change = fichier
        change.space = espace
        change.folder = dossier
        return await modifier(fichier, change, ModifFichier(space: ailleurs ? espace : nil, folder: dossier.map { .valeur($0) } ?? .nul))
    }

    /// Glissés ensemble sur un dossier de leur espace ; « Annuler » les remet où ils étaient. Au premier refus, on s'arrête : il se dit,
    /// et « Annuler » remet ceux d'avant lui.
    func ranger(_ glisses: [Fichier], dans dossier: Dossier) async {
        for (rang, fichier) in glisses.enumerated() {
            guard await deplacer(fichier, vers: dossier.id, dans: dossier.space) else {
                if rang > 0, let refus = avis, refus.sorte == .echec {
                    avis = Avis(
                        texte: "\(rang) \(rang > 1 ? "fichiers rangés" : "fichier rangé") sur \(glisses.count). \(refus.texte)",
                        sorte: .echec, action: remettre("Annuler", Array(glisses.prefix(rang)), depuis: dossier)
                    )
                }
                // Le dossier n'existe peut-être plus : la liste se remet à jour.
                await chargerDossiers()
                return
            }
        }
        let quoi = glisses.count == 1 ? "Rangé" : "\(glisses.count) fichiers rangés"
        avis = Avis(texte: "\(quoi) dans « \(dossier.name) »", action: remettre("Annuler", glisses, depuis: dossier))
    }

    /// Un refus en route garde l'offre pour ceux qui restent : la coupure qui a arrêté le rangement dure peut-être encore.
    private func remettre(_ titre: String, _ ranges: [Fichier], depuis dossier: Dossier) -> Avis.Action {
        Avis.Action(titre: titre) { [weak self] in
            Task {
                for (rang, fichier) in ranges.enumerated() {
                    var range = fichier
                    range.folder = dossier.id
                    guard let self else { return }
                    guard await self.deplacer(range, vers: fichier.folder, dans: fichier.space) else {
                        self.avis?.action = self.remettre("Réessayer", Array(ranges.dropFirst(rang)), depuis: dossier)
                        return
                    }
                }
            }
        }
    }

    /// `change` se voit tout de suite ; un refus remet le fichier d'avant.
    private func modifier(_ fichier: Fichier, _ change: Fichier, _ modif: ModifFichier) async -> Bool {
        remplacer(change)
        do {
            let neuf: Fichier = try await session.client.ecrire(.patch, "/files/\(fichier.id)", modif)
            remplacer(neuf)
            return true
        } catch {
            remplacer(fichier)
            signaler(error)
            return false
        }
    }

    private func remplacer(_ fichier: Fichier) {
        agir {
            retirer(fichier)
            ranger(fichier)
        }
    }

    /// Sans confirmation : « Annuler » le sort de la corbeille.
    func supprimer(_ fichier: Fichier) async {
        agir { retirer(fichier) }
        do {
            try await session.client.supprimer("/files/\(fichier.id)")
            proposerDAnnuler("« \(fichier.name) » est dans la corbeille", "fichier", fichier.id) { $0.ranger(fichier) }
            await chargerStockage()
        } catch {
            agir { ranger(fichier) }
            signaler(error)
        }
    }

    private func proposerDAnnuler(_ texte: String, _ genre: String, _ id: Int, remettre: @escaping @MainActor (ModeleFichiers) -> Void) {
        avis = Avis(texte: texte, action: Avis.Action(titre: "Annuler") { [weak self] in
            Task { await self?.restaurer(genre, id, remettre) }
        })
    }

    private func restaurer(_ genre: String, _ id: Int, _ remettre: @escaping @MainActor (ModeleFichiers) -> Void) async {
        do {
            let _: Vide = try await session.client.ecrire(.post, "/trash/\(genre)/\(id)/restore", Vide())
            agir { remettre(self) }
            await chargerDossiers()
            await chargerStockage()
        } catch {
            signaler(error)
            // Toujours dans la corbeille : l'offre reste.
            guard (error as? ErreurSurvol)?.serveurInjoignable == true else { return }
            avis?.action = Avis.Action(titre: "Réessayer") { [weak self] in Task { await self?.restaurer(genre, id, remettre) } }
        }
    }

    private func retirer(_ fichier: Fichier) {
        for lieu in fichiers.keys { fichiers[lieu]?.removeAll { $0.id == fichier.id } }
    }

    // MARK: Dossiers : créer, renommer, déplacer, supprimer

    @discardableResult
    func creerDossier(_ nom: String, dans lieu: Lieu) async -> Bool {
        guard let propre = ArbreFichiers.nomPropre(nom) else {
            avis = Avis(texte: "Donne un nom au dossier.", sorte: .echec)
            return false
        }
        guard !arbre.nomPris(propre, parent: lieu.dossier, espace: lieu.espace) else {
            avis = Avis(texte: "Un dossier « \(propre) » existe déjà ici.", sorte: .echec)
            return false
        }
        do {
            let corps = NouveauDossier(name: propre, space: lieu.dossier == nil ? lieu.espace : nil, parent: lieu.dossier)
            let neuf: Dossier = try await session.client.ecrire(.post, "/folders", corps)
            agir { changerDossiers(dossiers + [neuf]) }
            return true
        } catch {
            signaler(error)
            return false
        }
    }

    @discardableResult
    func renommer(_ dossier: Dossier, saisi: String) async -> Bool {
        guard let propre = ArbreFichiers.nomPropre(saisi) else {
            avis = Avis(texte: "Donne un nom au dossier.", sorte: .echec)
            return false
        }
        if propre == dossier.name { return true }
        guard !arbre.nomPris(propre, parent: dossier.parent, espace: dossier.space, sauf: dossier.id) else {
            avis = Avis(texte: "Un dossier « \(propre) » existe déjà ici.", sorte: .echec)
            return false
        }
        var change = dossier
        change.name = propre
        return await modifier(change, ModifDossier(name: propre))
    }

    @discardableResult
    func deplacer(_ dossier: Dossier, vers parent: Int?, dans espace: String) async -> Bool {
        let ailleurs = espace != dossier.space
        var change = dossier
        change.space = espace
        change.parent = parent
        return await modifier(change, ModifDossier(space: ailleurs ? espace : nil, parent: parent.map { .valeur($0) } ?? .nul))
    }

    /// `change` se voit tout de suite ; un refus remet les dossiers d'avant.
    private func modifier(_ change: Dossier, _ modif: ModifDossier) async -> Bool {
        let avant = dossiers
        agir { changerDossiers(dossiers.map { $0.id == change.id ? change : $0 }) }
        do {
            let _: Dossier = try await session.client.ecrire(.patch, "/folders/\(change.id)", modif)
            // Parti dans un autre espace, son contenu a changé d'adresse : il se relira à sa prochaine visite.
            if avant.first(where: { $0.id == change.id })?.space != change.space { oublierLeContenu(de: change.id) }
            await chargerDossiers()
            return true
        } catch {
            // Lui seul revient : un dossier créé entre-temps reste.
            if let original = avant.first(where: { $0.id == change.id }) {
                agir { changerDossiers(dossiers.map { $0.id == original.id ? original : $0 }) }
            }
            signaler(error)
            return false
        }
    }

    /// Avec tout ce qu'il contient ; « Annuler » rend le tout.
    func supprimer(_ dossier: Dossier) async {
        let avant = dossiers
        let partis = arbre.descendants(de: dossier.id).union([dossier.id])
        agir { changerDossiers(dossiers.filter { !partis.contains($0.id) }) }
        do {
            try await session.client.supprimer("/folders/\(dossier.id)")
            proposerDAnnuler("« \(dossier.name) » et son contenu sont dans la corbeille", "dossier", dossier.id) { modele in
                modele.changerDossiers(modele.dossiers + avant.filter { partis.contains($0.id) })
            }
            await chargerStockage()
        } catch {
            agir {
                let presents = Set(dossiers.map(\.id))
                changerDossiers(dossiers + avant.filter { partis.contains($0.id) && !presents.contains($0.id) })
            }
            signaler(error)
        }
    }

    private func oublierLeContenu(de id: Int) {
        let partis = arbre.descendants(de: id).union([id])
        for lieu in fichiers.keys where lieu.dossier.map(partis.contains) == true {
            fichiers[lieu] = nil
            chargements[lieu] = nil
            recues[lieu] = nil
        }
    }

    private func changerDossiers(_ liste: [Dossier]) {
        dossiers = liste
        arbre = ArbreFichiers(dossiers: liste)
    }

    private func signaler(_ erreur: any Error) {
        session.noter(erreur)
        let e = (erreur as? ErreurSurvol) ?? .illisible
        if e != .deconnecte { avis = Avis(texte: e.phrase, sorte: .echec) }
    }
}
