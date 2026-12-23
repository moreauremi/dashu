import AppIntents
import SurvolKit
import SwiftUI
import WidgetKit

struct VueProchainCours: View {
    let moment: Moment
    @Environment(\.widgetFamily) private var famille

    var body: some View {
        if let extrait = moment.extrait {
            if let prochain = extrait.prochainCours(a: moment.date) {
                contenu(prochain, extrait)
            } else if famille.surEcranVerrouille {
                Text("Rien à heure fixe")
            } else {
                Entete(titre: "Ensuite") {
                    Text("Rien à heure fixe pour l’instant").font(.headline)
                }
            }
        } else {
            Invitation()
        }
    }

    @ViewBuilder
    private func contenu(_ prochain: Agenda.ProchainCours, _ extrait: ExtraitWidget) -> some View {
        let cours = prochain.evenement
        let titre = prochain.etat == .enCours ? "En ce moment" : "Ensuite"
        let quand = prochain.etat == .enCours
            ? "Jusqu’à \(cours.end.heure)"
            : famille == .systemSmall && cours.start.jour == Paris.jour(moment.date)
            // Le petit widget coupait l'heure : « Aujourd’hui à 1… ».
            ? "À \(cours.start.heure)"
            : cours.quand(depuis: moment.date)
        switch famille {
        case .accessoryInline:
            Text(verbatim: extrait.discret ? (prochain.etat == .enCours ? quand : "Ensuite : \(quand)") : "\(cours.start.heure) \(cours.title)")
                .privacySensitive(!extrait.discret)
        case .accessoryRectangular:
            VStack(alignment: .leading) {
                Text(extrait.discret ? titre : cours.title).font(.headline).widgetAccentable()
                Text(quand)
                if !extrait.discret, !cours.location.isEmpty { Text(cours.location).foregroundStyle(.secondary) }
            }
            .lineLimit(1)
            .frame(maxWidth: .infinity, alignment: .leading)
            .privacySensitive(!extrait.discret)
            .accessibilityElement(children: .combine)
        case .systemMedium:
            Entete(titre: titre) {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        BarreEspace(couleur: extrait.couleurs[cours.space])
                        VStack(alignment: .leading, spacing: 2) {
                            Text(cours.title).font(.headline)
                            Text(verbatim: cours.location.isEmpty ? quand : "\(quand) · \(cours.location)").font(.subheadline)
                        }
                        .minimumScaleFactor(0.8)
                    }
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityElement(children: .combine)
                    Divider()
                    suite(extrait)
                }
                .lineLimit(1)
                .privacySensitive()
            }
        default:
            Entete(titre: titre) {
                HStack(alignment: .top, spacing: 8) {
                    BarreEspace(couleur: extrait.couleurs[cours.space])
                    VStack(alignment: .leading, spacing: 2) {
                        Text(cours.title).font(.headline).lineLimit(3).minimumScaleFactor(0.8)
                        Quand(texte: quand, court: prochain.etat == .enCours ? quand : cours.quandCourt(depuis: moment.date)).font(.subheadline)
                        if !cours.location.isEmpty {
                            Text(cours.location).font(.subheadline).foregroundStyle(.secondary)
                        }
                    }
                    .lineLimit(1)
                }
                .fixedSize(horizontal: false, vertical: true)
                .privacySensitive()
            }
            .accessibilityElement(children: .combine)
        }
    }

    @ViewBuilder
    private func suite(_ extrait: ExtraitWidget) -> some View {
        Group {
            switch extrait.suite(a: moment.date) {
            case .evenement(let suivant):
                HStack(spacing: 8) {
                    BarreEspace(couleur: extrait.couleurs[suivant.space])
                    VStack(alignment: .leading, spacing: 2) {
                        Text(suivant.title)
                        Text(verbatim: suivant.location.isEmpty ? "\(suivant.start.heure)" : "\(suivant.start.heure) · \(suivant.location)")
                            .foregroundStyle(.secondary)
                    }
                    .minimumScaleFactor(0.8)
                }
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityElement(children: .combine)
                .accessibilityLabel(Text(verbatim: "Puis à \(suivant.start.heure), \(suivant.title)\(suivant.location.isEmpty ? "" : ", \(suivant.location)")"))
            case .taches(let taches):
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(taches) { LigneTache(tache: $0) }
                }
                .padding(.vertical, -LigneTache.marge)
            case .rien:
                Text("Rien d’autre aujourd’hui").foregroundStyle(.secondary)
            }
        }
        .font(.subheadline)
    }
}

struct VueAujourdhui: View {
    let moment: Moment
    @Environment(\.widgetFamily) private var famille

    var body: some View {
        if let extrait = moment.extrait {
            let agenda = extrait.agendaDuJour(a: moment.date)
            let taches = extrait.tachesDuJour(a: moment.date)
            switch famille {
            case .accessoryRectangular: verrouille(agenda, taches, extrait)
            case .systemMedium:
                Entete(titre: "Aujourd’hui") {
                    HStack(alignment: .top, spacing: 16) {
                        cours(agenda, extrait)
                        aFaire(taches, maximum: 3)
                    }
                    .privacySensitive()
                }
            case .systemLarge:
                Entete(titre: "Aujourd’hui") {
                    // Le plus de lignes qui tiennent, selon l'iPhone et la taille du texte.
                    ViewThatFits(in: .vertical) {
                        journee(extrait, taches, cours: 6, aFaire: 4)
                        journee(extrait, taches, cours: 5, aFaire: 3)
                        journee(extrait, taches, cours: 4, aFaire: 3)
                        journee(extrait, taches, cours: 3, aFaire: 2)
                        journee(extrait, taches, cours: 2, aFaire: 2)
                    }
                    .privacySensitive()
                }
            default:
                Entete(titre: "Aujourd’hui") {
                    cours(agenda, extrait).privacySensitive().layoutPriority(1)
                    Spacer(minLength: 0)
                    Text(nombre(taches)).font(.footnote).foregroundStyle(.secondary)
                }
            }
        } else {
            Invitation()
        }
    }

    private func cours(_ agenda: [Evenement], _ extrait: ExtraitWidget) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            if let suivant = extrait.apresAujourdhui(a: moment.date) {
                aVenir(suivant, extrait)
            } else if agenda.isEmpty {
                Text("Rien de prévu pour l’instant").foregroundStyle(.secondary).lineLimit(2)
            }
            ForEach(agenda.prefix(2)) { ligne($0, extrait) }
        }
        .font(.subheadline)
        .lineLimit(1)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func ligne(_ evenement: Evenement, _ extrait: ExtraitWidget, lieu: Bool = false) -> some View {
        let heures = evenement.heures(le: Paris.jour(moment.date)) ?? "Toute la journée"
        return HStack(spacing: 6) {
            BarreEspace(couleur: extrait.couleurs[evenement.space])
            VStack(alignment: .leading) {
                Text(evenement.title).fontWeight(.semibold)
                    // Fini : en retrait, comme son heure.
                    .foregroundStyle(evenement.fini(a: moment.date) ? .secondary : .primary)
                Text(verbatim: lieu && !evenement.location.isEmpty ? "\(heures) · \(evenement.location)" : heures)
                    .foregroundStyle(.secondary)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
        .accessibilityElement(children: .combine)
    }

    /// La journée est finie : ce qui vient les jours suivants, avec son jour. La salle part la première si la place manque.
    private func aVenir(_ evenement: Evenement, _ extrait: ExtraitWidget) -> some View {
        ViewThatFits(in: .vertical) {
            aVenir(evenement, lieu: evenement.location, extrait)
            aVenir(evenement, lieu: "", extrait)
        }
        .accessibilityElement(children: .combine)
    }

    private func aVenir(_ evenement: Evenement, lieu: String, _ extrait: ExtraitWidget) -> some View {
        HStack(spacing: 6) {
            BarreEspace(couleur: extrait.couleurs[evenement.space])
            VStack(alignment: .leading) {
                Text(evenement.title).fontWeight(.semibold).lineLimit(2)
                Quand(texte: evenement.quand(depuis: moment.date), court: evenement.quandCourt(depuis: moment.date)).foregroundStyle(.secondary)
                if !lieu.isEmpty { Text(lieu).foregroundStyle(.secondary) }
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    /// Le grand widget : les cours, puis les tâches, qui prennent aussi les places que les cours laissent.
    private func journee(_ extrait: ExtraitWidget, _ taches: [Tache], cours: Int, aFaire: Int) -> some View {
        let suivant = extrait.apresAujourdhui(a: moment.date)
        // Ce qui vient prend la place d'un cours fini.
        let (montres, autres) = extrait.journee(a: moment.date, maximum: suivant == nil ? cours : cours - 1)
        return VStack(alignment: .leading, spacing: 6) {
            if montres.isEmpty, suivant == nil { Text("Rien de prévu pour l’instant").foregroundStyle(.secondary) }
            ForEach(montres) { ligne($0, extrait, lieu: true) }
            if autres > 0 { Text(Self.suite(autres)).foregroundStyle(.secondary) }
            if let suivant { aVenir(suivant, lieu: suivant.location, extrait).accessibilityElement(children: .combine) }
            Divider()
            self.aFaire(taches, maximum: aFaire + cours - montres.count - (suivant == nil ? 0 : 1))
        }
        .font(.subheadline)
        .lineLimit(1)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// Ces lignes ouvrent les tâches ; le reste, l'agenda.
    private func aFaire(_ taches: [Tache], maximum: Int) -> some View {
        // La dernière ligne dit combien il en manque.
        let montrees = taches.count > maximum ? maximum - 1 : taches.count
        return VStack(alignment: .leading, spacing: 0) {
            if taches.isEmpty { VersTaches { Text("Aucune tâche").foregroundStyle(.secondary) } }
            ForEach(taches.prefix(montrees)) { LigneTache(tache: $0) }
            if taches.count > montrees {
                VersTaches { Text(Self.suite(taches.count - montrees)).foregroundStyle(.secondary) }
            }
        }
        .padding(.vertical, -LigneTache.marge)
        .font(.subheadline)
        .lineLimit(1)
    }

    private static func suite(_ nombre: Int) -> String { nombre == 1 ? "et 1 autre" : "et \(nombre) autres" }

    private func verrouille(_ agenda: [Evenement], _ taches: [Tache], _ extrait: ExtraitWidget) -> some View {
        VStack(alignment: .leading) {
            Text("Aujourd’hui").font(.headline).widgetAccentable()
            if let premier = agenda.first(where: { !$0.all_day }) {
                Text(verbatim: extrait.discret ? "À l’agenda à \(premier.start.heure)" : "\(premier.start.heure) \(premier.title)")
            } else if let suivant = extrait.apresAujourdhui(a: moment.date) {
                Text(verbatim: extrait.discret ? suivant.quand(depuis: moment.date) : "\(suivant.quand(depuis: moment.date)) · \(suivant.title)")
            } else {
                // Reste peut-être une journée entière : ici, seule l'heure compte.
                Text(agenda.isEmpty ? "Rien de prévu pour l’instant" : "Rien à heure fixe").minimumScaleFactor(0.8)
            }
            Text(nombre(taches)).foregroundStyle(.secondary)
        }
        .lineLimit(1)
        .frame(maxWidth: .infinity, alignment: .leading)
        .privacySensitive(!extrait.discret)
        .accessibilityElement(children: .combine)
    }

    private func nombre(_ taches: [Tache]) -> String {
        switch taches.count {
        case 0: "Aucune tâche"
        case 1: "1 tâche"
        default: "\(taches.count) tâches"
        }
    }
}

// MARK: Les morceaux

private struct Entete<Contenu: View>: View {
    let titre: String
    @ViewBuilder let contenu: Contenu

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(titre).font(.footnote.weight(.semibold)).foregroundStyle(.secondary)
            contenu
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
    }
}

/// « Lundi 04/01 à 08:30 », ou « 04/01 à 08:30 » plutôt que de perdre l'heure.
private struct Quand: View {
    let texte: String
    let court: String

    var body: some View {
        ViewThatFits(in: .horizontal) {
            Text(texte)
            Text(court).minimumScaleFactor(0.7)
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(texte))
    }
}

private extension Evenement {
    func quand(depuis date: Date) -> String {
        let jour = start.jour.quand(depuis: Paris.jour(date)).majuscule
        return occupeLaJournee ? "\(jour), toute la journée" : "\(jour) à \(start.heure)"
    }

    /// Au-delà de six jours, la date suffit.
    func quandCourt(depuis date: Date) -> String {
        guard Paris.jour(date).jours(jusqua: start.jour) > 6 else { return quand(depuis: date) }
        let jour = String(format: "%02d/%02d", start.jour.jour, start.jour.mois)
        return occupeLaJournee ? jour : "\(jour) à \(start.heure)"
    }
}

/// Rien à lire : déconnecté, ou l'app n'a pas été ouverte depuis une semaine.
private struct Invitation: View {
    @Environment(\.widgetFamily) private var famille

    var body: some View {
        if famille.surEcranVerrouille {
            Text("Ouvre Survol")
        } else {
            Entete(titre: "Survol") {
                Text("Ouvre l’app pour voir ta journée ici.").font(.headline)
            }
        }
    }
}

/// Le rond coche, le titre ouvre les tâches. Avant iOS 27, rien n'impose que la coche se fasse dans
/// l'app : le rond reste un dessin.
private struct LigneTache: View {
    /// Autour de chaque ligne : le rond se touche sur 24 points de haut.
    static let marge: CGFloat = 3
    let tache: Tache
    @Environment(\.redactionReasons) private var masques

    var body: some View {
        if #available(iOS 27.0, *) {
            HStack(spacing: 0) {
                Button(intent: CocherUneTache(tache.id)) {
                    Image(systemName: "circle").padding(.vertical, Self.marge).padding(.trailing, 8).contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text(verbatim: masques.contains(.privacy) ? "Cocher la tâche" : "Cocher « \(tache.title) »"))
                VersTaches { Text(tache.title) }
            }
            .invalidatableContent()
        } else {
            VersTaches { Label(tache.title, systemImage: "circle").labelStyle(.titleAndIcon) }
        }
    }
}

private struct VersTaches<Contenu: View>: View {
    @ViewBuilder let contenu: Contenu

    var body: some View {
        Link(destination: URL(string: "survol-widget://taches")!) {
            contenu
                .padding(.vertical, LigneTache.marge)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(.rect)
        }
    }
}

/// La couleur dit l'espace. Décorative : le titre est toujours écrit à côté.
private struct BarreEspace: View {
    let couleur: String?

    var body: some View {
        Capsule()
            .fill(CouleurEspace(cle: couleur ?? ""))
            .frame(width: 4)
            .widgetAccentable()
            .accessibilityHidden(true)
    }
}

private extension WidgetFamily {
    var surEcranVerrouille: Bool { self == .accessoryRectangular || self == .accessoryInline }
}

private extension String {
    /// « demain » → « Demain ».
    var majuscule: String { prefix(1).uppercased() + dropFirst() }
}
