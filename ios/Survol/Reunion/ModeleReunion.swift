#if DEBUG
import AVFAudio
import Foundation
import Observation
import Speech
import SurvolKit

/// L'écoute, le texte et le résumé. Le micro ne s'ouvre et ne reprend que sur un geste de la personne.
@Observable @MainActor
final class ModeleReunion {
    enum Etat: Equatable {
        case repos, preparation, ecoute, finie
        /// Le micro est coupé. La raison se dit à l'écran quand la personne ne l'a pas demandé.
        case pause(String?)
    }

    enum Transcription: Equatable { case inconnue, prete, aTelecharger, impossible(String) }

    enum Resume: Equatable { case rien, enCours, points([String], entier: Bool), echec(String) }

    private(set) var etat = Etat.repos
    private(set) var texte = TexteReunion()
    private(set) var transcription = Transcription.inconnue
    /// Le français se télécharge.
    private(set) var telechargement: Progress?
    private(set) var resume = Resume.rien
    private(set) var erreur: String?
    private(set) var microRefuse = false
    /// Un texte retrouvé après une fermeture : on prévient de nouveau avant de le continuer.
    private(set) var retrouve = false
    /// L'écoute se ferme : les derniers mots arrivent encore.
    private(set) var fermeture = false
    /// Le micro que le système utilise, et les secondes de son que la transcription n'a pas pu prendre : pour juger l'essai.
    private(set) var nomDuMicro: String?
    private(set) var perdues = 0.0
    /// Ce que le micro entend, de 0 à 1.
    private(set) var niveau = 0.0

    private var ecoutees: TimeInterval = 0
    private var depuis: Date?

    @ObservationIgnored private let journal: JournalReunion
    @ObservationIgnored private let micro = Micro()
    @ObservationIgnored private var langue: Locale?
    @ObservationIgnored private var segment: Segment?
    @ObservationIgnored private var provisoireEcrit = Date.distantPast
    @ObservationIgnored private var calcul: Task<Void, Never>?

    /// Une écoute sans pause. Chaque reprise en ouvre une neuve : une transcription restée en attente ne survit pas à un appel.
    private struct Segment {
        let analyse: SpeechAnalyzer
        let file: AsyncStream<AnalyzerInput>.Continuation
        let resultats: Task<Void, Never>
    }

    init(cache: URL) { journal = JournalReunion(cache: cache) }

    /// Le temps d'écoute, sans les pauses.
    func duree(a date: Date) -> TimeInterval { ecoutees + (depuis.map { max(date.timeIntervalSince($0), 0) } ?? 0) }

    /// L'écran peut se fermer : le micro est coupé et le texte, écrit.
    var quittable: Bool { etat != .ecoute && etat != .preparation && !fermeture }

    // MARK: Préparer

    func ouvrir() async {
        if etat == .repos, texte.vide {
            texte = journal.lire()
            if !texte.vide {
                ecoutees = texte.duree
                retrouve = true
                etat = .pause("Texte retrouvé. L’écoute s’était arrêtée.")
            }
        }
        await verifier()
    }

    private func verifier() async {
        // Le simulateur ne transcrit pas : en démonstration, l'écran se montre prêt, mais sans langue rien ne s'écoute.
        if ModeEssai.actif { return transcription = .prete }
        guard SpeechTranscriber.isAvailable else {
            transcription = .impossible("Cet iPhone ne sait pas transcrire sur place. Rien d’autre à faire : Survol n’envoie pas le son ailleurs.")
            return
        }
        guard let trouvee = await SpeechTranscriber.supportedLocale(equivalentTo: Locale(identifier: "fr_FR")) else {
            transcription = .impossible("La transcription d’Apple ne connaît pas le français sur cet iPhone.")
            return
        }
        langue = trouvee
        switch await AssetInventory.status(forModules: [Self.transcripteur(trouvee)]) {
        case .installed: transcription = .prete
        case .supported, .downloading: transcription = .aTelecharger
        case .unsupported: transcription = .impossible("La transcription en français ne marche pas sur cet iPhone.")
        @unknown default: transcription = .aTelecharger
        }
    }

    /// Le seul passage par le réseau, et c'est iOS qui le fait, sur un geste de la personne.
    func telecharger() async {
        guard let langue, telechargement == nil else { return }
        erreur = nil
        do {
            if let demande = try await AssetInventory.assetInstallationRequest(supporting: [Self.transcripteur(langue)]) {
                telechargement = demande.progress
                try await demande.downloadAndInstall()
            }
        } catch {
            erreur = "Le français n’a pas pu se télécharger. Vérifie ta connexion, puis réessaie."
        }
        telechargement = nil
        await verifier()
    }

    /// Les mots provisoires, sans l'option « rapide » : elle répond plus vite mais se trompe plus.
    private static func transcripteur(_ langue: Locale) -> SpeechTranscriber {
        SpeechTranscriber(locale: langue, transcriptionOptions: [], reportingOptions: [.volatileResults], attributeOptions: [])
    }

    // MARK: Écouter

    /// Après la feuille « Prévenir », ou « Reprendre » après une pause.
    func ecouter() async {
        guard etat == .repos || estEnPause, !fermeture, let langue else { return }
        let avant = etat
        etat = .preparation
        erreur = nil
        microRefuse = false
        guard await AVAudioApplication.requestRecordPermission() else {
            microRefuse = true
            if !texte.vide { erreur = "Survol n’a pas accès au micro. Autorise-le dans les Réglages de l’iPhone." }
            etat = avant
            return
        }
        do {
            try journal.ouvrir()
            if let dernier = texte.figer() { try journal.ecrire(dernier, definitif: true) }
            try await ouvrirUnSegment(langue)
            retrouve = false
            etat = .ecoute
        } catch {
            await fermerLeSegment(abandonner: true)
            etat = texte.vide ? .repos : .pause(nil)
            self.erreur = "L’écoute n’a pas pu commencer. Le micro sert peut-être à une autre app. (\(error.localizedDescription))"
        }
    }

    var estEnPause: Bool { if case .pause = etat { true } else { false } }

    private func ouvrirUnSegment(_ langue: Locale) async throws {
        let transcripteur = Self.transcripteur(langue)
        let analyse = SpeechAnalyzer(modules: [transcripteur])
        guard let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [transcripteur]) else { throw Micro.Indisponible() }
        // Une dizaine de minutes de son au plus : si la transcription s'endort écran verrouillé, elle peut rattraper.
        let (entrees, file) = AsyncStream.makeStream(of: AnalyzerInput.self, bufferingPolicy: .bufferingNewest(6_000))
        let decalage = ecoutees
        let resultats = Task { [weak self] in
            do {
                for try await resultat in transcripteur.results {
                    let plage = resultat.range
                    self?.recevoir(
                        String(resultat.text.characters), de: decalage + plage.start.seconds, a: decalage + plage.end.seconds,
                        definitif: resultat.isFinal
                    )
                }
            } catch {
                self?.transcriptionCoupee(error)
            }
        }
        segment = Segment(analyse: analyse, file: file, resultats: resultats)
        try await analyse.prepareToAnalyze(in: format)
        try await analyse.start(inputSequence: entrees)
        niveau = 0
        try micro.demarrer(vers: Micro.Sortie(format: format, file: file, perdre: { [weak self] secondes in
            Task { @MainActor [weak self] in self?.perdues += secondes }
        }, entendre: { [weak self] niveau in
            Task { @MainActor [weak self] in self?.niveau = niveau }
        }))
        nomDuMicro = micro.nom
        depuis = Date()
    }

    private func recevoir(_ mots: String, de debut: Double, a fin: Double, definitif: Bool) {
        let passage = Passage(debut: debut.isFinite ? debut : texte.duree, fin: fin.isFinite ? fin : texte.duree, texte: mots)
        texte.recevoir(passage, definitif: definitif)
        // Le provisoire change plusieurs fois par seconde : une ligne toutes les cinq secondes suffit après un plantage.
        guard definitif || Date().timeIntervalSince(provisoireEcrit) >= 5 else { return }
        if !definitif { provisoireEcrit = Date() }
        ecrire(passage, definitif: definitif)
    }

    private func ecrire(_ passage: Passage, definitif: Bool) {
        guard !passage.texte.isEmpty else { return }
        do {
            try journal.ecrire(passage, definitif: definitif)
        } catch {
            erreur = "Le texte ne s’écrit plus sur l’iPhone : il manque peut-être de place. Ce que tu vois sera perdu si l’app se ferme."
        }
    }

    // MARK: Interrompre

    /// `raison` : ce que la personne n'a pas demandé. Rien ne reprend tout seul, même après un appel.
    func suspendre(_ raison: String? = nil) async {
        guard etat == .ecoute else { return }
        etat = .pause(raison)
        await fermerLeSegment()
    }

    func terminer() async {
        guard etat == .ecoute || estEnPause, !fermeture else { return }
        etat = .finie
        await fermerLeSegment()
        // Un texte retrouvé après une fermeture peut finir par un passage provisoire.
        if let dernier = texte.figer() {
            try? journal.ouvrir()
            ecrire(dernier, definitif: true)
        }
        journal.fermer()
    }

    func microChange() {
        guard etat == .ecoute else { return }
        do {
            try micro.rebrancher()
            nomDuMicro = micro.nom
        } catch {
            Task { await suspendre("Le micro a changé et ne répond plus.") }
        }
    }

    /// Le système manque de mémoire et peut fermer l'app : le provisoire s'écrit tout de suite.
    func memoireBasse() {
        if etat == .ecoute, let dernier = texte.provisoire { ecrire(dernier, definitif: false) }
    }

    private func transcriptionCoupee(_ erreur: any Error) {
        guard segment != nil, etat == .ecoute else { return }
        // À part : fermer le segment attend la fin de la tâche qui appelle ici.
        Task { await suspendre("La transcription s’est arrêtée. (\(erreur.localizedDescription))") }
    }

    private func fermerLeSegment(abandonner: Bool = false) async {
        guard let segment else { return }
        self.segment = nil
        fermeture = true
        micro.arreter()
        ecoutees = duree(a: Date())
        depuis = nil
        segment.file.finish()
        if abandonner {
            await segment.analyse.cancelAndFinishNow()
        } else {
            // Les derniers mots dits deviennent définitifs ; en cas d'échec, on garde le provisoire.
            do { try await segment.analyse.finalizeAndFinishThroughEndOfInput() } catch { await segment.analyse.cancelAndFinishNow() }
        }
        await segment.resultats.value
        if let dernier = texte.figer() { ecrire(dernier, definitif: true) }
        fermeture = false
    }

    // MARK: Résumer, effacer

    func resumer() {
        guard etat == .finie, !fermeture, resume != .enCours else { return }
        let (fin, entier) = texte.fin(max: ResumeReunion.caracteres)
        guard !fin.isEmpty else { return }
        resume = .enCours
        calcul = Task {
            let rendu: Resume
            do {
                let points = try await ResumeReunion.points(de: fin)
                rendu = points.isEmpty ? .echec("Le modèle n’a trouvé aucun point.") : .points(points, entier: entier)
            } catch {
                rendu = .echec("Ce texte n’a pas pu être résumé. (\(error.localizedDescription))")
            }
            if !Task.isCancelled { resume = rendu }
        }
    }

    func toutEffacer() async {
        guard !fermeture else { return }
        calcul?.cancel()
        etat = .finie
        await fermerLeSegment(abandonner: true)
        do {
            try journal.effacer()
        } catch {
            erreur = "Le texte n’a pas pu s’effacer. Réessaie."
            return
        }
        texte = TexteReunion()
        resume = .rien
        erreur = nil
        retrouve = false
        ecoutees = 0
        perdues = 0
        nomDuMicro = nil
        etat = .repos
    }
}
#endif
