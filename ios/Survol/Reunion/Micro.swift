#if DEBUG
import AVFAudio
import Speech

/// Le micro vers la transcription, en mémoire : le son n'est jamais écrit.
@MainActor
final class Micro {
    struct Indisponible: Error {}

    private var moteur: AVAudioEngine?
    private var sortie: Sortie?

    /// Où va le son : le format que veut la transcription, sa file, et ce qu'il faut dire si la file déborde.
    struct Sortie: Sendable {
        let format: AVAudioFormat
        let file: AsyncStream<AnalyzerInput>.Continuation
        let perdre: @Sendable (Double) -> Void
    }

    /// « Micro iPhone », « AirPods de Rémi » : celui que le système utilise vraiment.
    var nom: String? { AVAudioSession.sharedInstance().currentRoute.inputs.first?.portName }

    func demarrer(vers sortie: Sortie) throws {
        let session = AVAudioSession.sharedInstance()
        // Sans option Bluetooth : le micro des AirPods n'est pas demandé.
        try session.setCategory(.record, mode: .default)
        // Une sonnerie ne coupe pas ; décrocher, si.
        try? session.setPrefersNoInterruptionsFromSystemAlerts(true)
        try session.setActive(true)
        self.sortie = sortie
        try brancher()
    }

    /// Le système a changé de micro (AirPods branchés ou rangés) : le moteur s'est arrêté, l'écoute, non.
    func rebrancher() throws { if sortie != nil { try brancher() } }

    func arreter() {
        debrancher()
        sortie = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    private func brancher() throws {
        debrancher()
        guard let sortie else { return }
        let session = AVAudioSession.sharedInstance()
        if let iphone = session.availableInputs?.first(where: { $0.portType == .builtInMic }) { try? session.setPreferredInput(iphone) }
        let moteur = AVAudioEngine()
        let entree = moteur.inputNode
        let format = entree.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0, let convertisseur = Convertisseur(de: format, vers: sortie.format) else {
            throw Indisponible()
        }
        entree.installTap(onBus: 0, bufferSize: 4096, format: format, block: Self.prise(convertisseur, sortie))
        moteur.prepare()
        try moteur.start()
        self.moteur = moteur
    }

    private func debrancher() {
        moteur?.inputNode.removeTap(onBus: 0)
        moteur?.stop()
        moteur = nil
    }

    /// Hors du fil principal : le système l'appelle sur le fil du son. Écrite ici, à part, elle n'hérite pas de `@MainActor`.
    private nonisolated static func prise(_ convertisseur: Convertisseur, _ sortie: Sortie) -> AVAudioNodeTapBlock {
        { tampon, _ in
            let duree = Double(tampon.frameLength) / tampon.format.sampleRate
            guard let converti = convertisseur.convertir(tampon) else { return sortie.perdre(duree) }
            if case .dropped = sortie.file.yield(AnalyzerInput(buffer: converti)) { sortie.perdre(duree) }
        }
    }
}

/// La transcription ne convertit pas : elle veut son propre format. Un seul fil s'en sert, celui du son.
private final class Convertisseur: @unchecked Sendable {
    private let interne: AVAudioConverter
    private let cible: AVAudioFormat

    init?(de source: AVAudioFormat, vers cible: AVAudioFormat) {
        guard let interne = AVAudioConverter(from: source, to: cible) else { return nil }
        // Sans amorce : elle décalerait les heures.
        interne.primeMethod = .none
        self.interne = interne
        self.cible = cible
    }

    func convertir(_ tampon: AVAudioPCMBuffer) -> AVAudioPCMBuffer? {
        let rapport = cible.sampleRate / tampon.format.sampleRate
        let place = AVAudioFrameCount((Double(tampon.frameLength) * rapport).rounded(.up)) + 1024
        guard let sortie = AVAudioPCMBuffer(pcmFormat: cible, frameCapacity: place) else { return nil }
        // Le bloc est appelé tout de suite, sur ce fil : une fois avec le son, puis sans rien.
        nonisolated(unsafe) let entree = tampon
        nonisolated(unsafe) var donne = false
        var erreur: NSError?
        let etat = interne.convert(to: sortie, error: &erreur) { _, reponse in
            reponse.pointee = donne ? .noDataNow : .haveData
            defer { donne = true }
            return donne ? nil : entree
        }
        return etat == .error || sortie.frameLength == 0 ? nil : sortie
    }
}
#endif
