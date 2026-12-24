// Ce que l'app laisse au widget : quelques jours d'agenda et les tâches ouvertes, dans un fichier du groupe d'apps.
// Jamais le jeton, jamais un compte, ni les notes des tâches, ni les professeurs : le widget n'appelle pas le serveur.

import Foundation

public struct ExtraitWidget: Codable, Sendable, Hashable {
    /// Les écrans verrouillés ne disent que l'heure (Réglages › Rappels › Masquer le contenu).
    public var discret: Bool
    /// Dernier jour connu en entier. Après lui, le widget demande d'ouvrir l'app plutôt que d'annoncer une journée libre.
    public var fin: Jour
    public var evenements: [Evenement]
    public var taches: [Tache]
    /// Espace → clé de couleur.
    public var couleurs: [String: String]

    public init(evenements: [Evenement], taches: [Tache], couleurs: [String: String], discret: Bool, debut: Jour, jours: Int = 7) {
        let fin = debut.ajouter(jours: jours - 1)
        self.discret = discret
        self.fin = fin
        self.couleurs = couleurs
        // Après `fin`, le premier seulement (« Lundi 04/01 », pendant les vacances), et le premier à heure fixe pour « Ensuite ».
        let apres = evenements.filter { $0.start.jour > fin }
        let suivants = [Self.premier(apres), Self.premier(apres.filter { !$0.occupeLaJournee })]
        self.evenements = evenements
            .filter { $0.end.jour >= debut && ($0.start.jour <= fin || suivants.contains($0)) }
            .map { evenement in
                var e = evenement
                e.title = evenement.nomCourt
                e.subject = ""
                e.details = ""
                return e
            }
        self.taches = taches
            .filter { tache in tache.status != .done && tache.due_date.map { $0 <= fin } ?? false }
            .map { tache in
                var t = tache
                t.note = ""
                t.items = []
                return t
            }
    }

    // MARK: Ce que le widget montre à un instant

    public func perime(a date: Date) -> Bool { Paris.jour(date) > fin }

    public func prochainCours(a date: Date) -> Agenda.ProchainCours? {
        Agenda.prochainCours(parmi: evenements, maintenant: date)
    }

    /// Sous l'événement montré, dans le widget moyen.
    public enum Suite: Equatable, Sendable {
        case evenement(Evenement)
        /// Deux au plus.
        case taches([Tache])
        case rien
    }

    /// Le prochain événement d'aujourd'hui qui n'est pas déjà montré, sinon les tâches du jour.
    public func suite(a date: Date) -> Suite {
        let jour = Paris.jour(date)
        let montre = prochainCours(a: date)?.evenement
        let restants = evenements.filter { $0 != montre && $0.start.jour == jour }
        if let suivant = Agenda.pointCours(parmi: restants, maintenant: date).suivant { return .evenement(suivant) }
        let taches = tachesDuJour(a: date)
        return taches.isEmpty ? .rien : .taches(Array(taches.prefix(2)))
    }

    /// Le reste de la journée : la journée entière d'abord, puis ce qui n'est pas fini.
    public func agendaDuJour(a date: Date) -> [Evenement] {
        duJour(date).filter { !$0.fini(a: date) }
    }

    /// Quand il ne reste rien aujourd'hui : le premier événement des jours suivants. Le même jour, une heure fixe passe avant une
    /// journée entière. `nil` : il reste quelque chose, ou rien n'est connu.
    public func apresAujourdhui(a date: Date) -> Evenement? {
        guard agendaDuJour(a: date).isEmpty else { return nil }
        let jour = Paris.jour(date)
        return Self.premier(evenements.filter { $0.start.jour > jour })
    }

    private static func premier(_ evenements: [Evenement]) -> Evenement? {
        func rang(_ e: Evenement) -> (Jour, Int, Horodatage) { (e.start.jour, e.occupeLaJournee ? 1 : 0, e.start) }
        return evenements.min { rang($0) < rang($1) }
    }

    /// Toute la journée, ce qui est fini compris. Trop longue pour `maximum`, elle perd d'abord ce qui est fini.
    public func journee(a date: Date, maximum: Int) -> (montres: [Evenement], autres: Int) {
        let tous = duJour(date)
        var enTrop = tous.count - maximum
        let montres = tous.filter { evenement in
            guard enTrop > 0, evenement.fini(a: date) else { return true }
            enTrop -= 1
            return false
        }.prefix(maximum)
        return (Array(montres), tous.count - montres.count)
    }

    private func duJour(_ date: Date) -> [Evenement] {
        let jour = Paris.jour(date)
        return evenements
            .filter { $0.couvre(jour) }
            .sorted { ($0.all_day ? 0 : 1, $0.start, $0.end) < ($1.all_day ? 0 : 1, $1.start, $1.end) }
    }

    /// Les tâches du jour et celles en retard, par échéance.
    public func tachesDuJour(a date: Date) -> [Tache] {
        let jour = Paris.jour(date)
        func rang(_ t: Tache) -> (Int, Int, Int) { (t.due_date?.numero ?? .max, t.due_time?.minutes ?? .max, t.id) }
        return taches.filter { $0.due_date.map { $0 <= jour } ?? false }.sorted { rang($0) < rang($1) }
    }

    /// Les instants où l'affichage change : maintenant, chaque début, chaque fin, chaque minuit, et la fin de l'extrait.
    public func instants(depuis date: Date, maximum: Int = 60) -> [Date] {
        let jour = Paris.jour(date)
        var instants = Set(evenements.filter { !$0.all_day && $0.start.jour <= fin }.flatMap { [$0.start.date, $0.end.date] })
        if jour <= fin {
            for n in 1...(jour.jours(jusqua: fin) + 1) { instants.insert(Paris.debut(jour.ajouter(jours: n))) }
        }
        return [date] + instants.filter { $0 > date }.sorted().prefix(maximum - 1)
    }

    // MARK: Le fichier

    private static func fichier(_ dossier: URL) -> URL { dossier.appendingPathComponent("extrait-widget.json") }

    /// `nil` : rien n'est écrit (déconnecté), ou l'iPhone est verrouillé et le fichier ne se lit pas.
    public static func lire(dossier: URL) -> ExtraitWidget? {
        guard let octets = try? Data(contentsOf: fichier(dossier)) else { return nil }
        return try? JSONDecoder().decode(ExtraitWidget.self, from: octets)
    }

    /// Même protection que le cache (exigence 13). Rend faux si rien n'a changé : le widget n'a pas à se redessiner.
    public func ecrire(dossier: URL) throws -> Bool {
        guard Self.lire(dossier: dossier) != self else { return false }
        var url = Self.fichier(dossier)
        try JSONEncoder().encode(self).write(to: url, options: Cache.options)
        var valeurs = URLResourceValues()
        valeurs.isExcludedFromBackup = true
        try url.setResourceValues(valeurs)
        return true
    }

    /// Une tâche touchée dans le widget : `envoyer`, puis elle sort de l'extrait. Rien ne part si l'extrait ne l'a pas : déjà
    /// cochée, ou un widget pas encore redessiné après une déconnexion. Relu après l'envoi : effacé entre-temps, il ne revient pas.
    /// Sur le fil principal, comme la pose et l'effacement.
    @MainActor
    public static func cocher(_ tache: Int, dossier: URL, envoyer: @MainActor () async throws -> Void) async throws {
        guard lire(dossier: dossier)?.taches.contains(where: { $0.id == tache }) == true else { return }
        try await envoyer()
        guard var extrait = lire(dossier: dossier) else { return }
        extrait.taches.removeAll { $0.id == tache }
        _ = try extrait.ecrire(dossier: dossier)
    }

    public static func effacer(dossier: URL) {
        try? FileManager.default.removeItem(at: fichier(dossier))
    }

    // MARK: La galerie des widgets

    /// Des données inventées, pour l'aperçu.
    public static func exemple(a date: Date) -> ExtraitWidget {
        let jour = Paris.jour(date)
        func cours(_ titre: String, _ lieu: String, dans debut: Int, duree: Int) -> Evenement {
            let depart = date.addingTimeInterval(TimeInterval(debut * 60))
            return Evenement(
                title: titre, subject: "", details: "", location: lieu, start: Horodatage(date: depart),
                end: Horodatage(date: depart.addingTimeInterval(TimeInterval(duree * 60))), all_day: false, space: "ecole", event: nil
            )
        }
        func tache(_ id: Int, _ titre: String) -> Tache {
            Tache(id: id, title: titre, done: false, status: .todo, due_date: jour, due_time: nil, priority: .normal,
                  note: "", items: [], repeat: nil, space: "ecole", done_at: nil)
        }
        return ExtraitWidget(
            evenements: [cours("Design graphique", "B204", dans: 30, duree: 90), cours("Anglais", "A102", dans: 150, duree: 60)],
            taches: [tache(1, "Rendre la maquette"), tache(2, "Relire l’exposé")],
            couleurs: ["ecole": "blue"], discret: false, debut: jour
        )
    }
}

extension Evenement {
    /// Une journée entière compte jusqu'au soir.
    public func fini(a date: Date) -> Bool { !all_day && end.date <= date }
}
