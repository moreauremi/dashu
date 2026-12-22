import SurvolKit
import SwiftUI

/// Les heures utiles d'un jour (`JourneeAgenda.plage`), les événements à leur place, et la ligne de l'heure.
struct GrilleDesHeures: View {
    let journee: JourneeAgenda
    let espaces: EspaceActif
    let espaceDeNoms: Namespace.ID
    let ebauche: Heure?
    let creer: ((Heure) -> Void)?
    let ouvrir: (Evenement) -> Void
    let supprimer: (Evenement) -> Void

    @ScaledMetric(relativeTo: .caption) private var heure: CGFloat = 64
    @ScaledMetric(relativeTo: .caption) private var gouttiere: CGFloat = 52
    @State private var position = ScrollPosition(edge: .top)

    var body: some View {
        ScrollView {
            TimelineView(.everyMinute) { instant in
                let maintenant = heureVisible(instant.date)
                ZStack(alignment: .topLeading) {
                    lignes(maintenant)
                    if let creer { place(creer) }
                    if let ebauche { traceDe(ebauche) }
                    blocs
                    if let maintenant { ligne(de: maintenant) }
                }
                .frame(height: y(journee.plage.upperBound * 60), alignment: .top)
            }
            .padding(.vertical, 12)
        }
        .animation(.snappy, value: ebauche)
        .scrollPosition($position)
        // Un peu avant maintenant, sinon en haut. De nouveau quand les événements arrivent : la plage change.
        .onChange(of: journee.plage, initial: true) {
            // La personne a déjà fait défiler : la place est la sienne.
            guard !position.isPositionedByUser else { return }
            position.scrollTo(y: heureVisible(Date()).map { max(y($0.minutes - 90), 0) } ?? 0)
        }
    }

    /// L'heure qu'il est, si ce jour est aujourd'hui et que la grille la montre.
    private func heureVisible(_ date: Date) -> Heure? {
        let present = Horodatage(date: date)
        let montrees = journee.plage.lowerBound * 60...journee.plage.upperBound * 60
        return present.jour == journee.jour && montrees.contains(present.heure.minutes) ? present.heure : nil
    }

    /// La place, dans la grille, d'une minute comptée depuis minuit.
    private func y(_ minutes: Int) -> CGFloat { CGFloat(minutes - journee.plage.lowerBound * 60) / 60 * heure }

    /// L'heure qu'il est prend la place du repère qu'elle toucherait.
    private func lignes(_ maintenant: Heure?) -> some View {
        ForEach(journee.plage, id: \.self) { h in
            HStack(spacing: 8) {
                Text(String(format: "%02d:00", h % 24))
                    .font(.caption)
                    .monospacedDigit()
                    .foregroundStyle(Jeton.texte2)
                    .frame(width: gouttiere, alignment: .trailing)
                    .opacity(maintenant.map { abs($0.minutes - h * 60) < 15 } == true ? 0 : 1)
                Jeton.separateur.frame(height: 1)
            }
            .frame(height: 0)
            .offset(y: y(h * 60))
        }
        .accessibilityHidden(true)
    }

    /// La place libre, sous les événements : toucher une heure y crée un événement, à la demi-heure. VoiceOver passe par « + ».
    private func place(_ creer: @escaping (Heure) -> Void) -> some View {
        Color.clear
            .contentShape(.rect)
            .onTapGesture { lieu in
                let minutes = journee.plage.lowerBound * 60 + Int(lieu.y / heure * 60)
                let ronde = min(max(minutes, 0) / 30 * 30, 23 * 60)
                if let debut = Heure(heure: ronde / 60, minute: ronde % 60) { creer(debut) }
            }
            .accessibilityHidden(true)
    }

    /// L'heure choisie : la feuille en sort, et y revient si on annule.
    private func traceDe(_ debut: Heure) -> some View {
        RoundedRectangle(cornerRadius: 10, style: .continuous)
            .fill(.tint.opacity(0.18))
            .strokeBorder(.tint, lineWidth: 1)
            .frame(height: heure - 1)
            .matchedTransitionSource(id: "nouveau-\(debut)", in: espaceDeNoms)
            .padding(.leading, gouttiere + 12)
            .padding(.trailing, 12)
            .offset(y: y(debut.minutes))
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }

    private var blocs: some View {
        GeometryReader { cadre in
            let gauche = gouttiere + 12
            let largeur = max(cadre.size.width - gauche - 12, 0)
            ForEach(journee.horaires, id: \.evenement.id) { place in
                let colonne = largeur / CGFloat(place.colonnes)
                let haut = max(y(min(place.fin, 1440)) - y(place.debut) - 1, 22)
                BlocEvenement(evenement: place.evenement, espaces: espaces, compact: haut < 40) {
                    ouvrir(place.evenement)
                } supprimer: {
                    supprimer(place.evenement)
                }
                    .frame(width: max(colonne * CGFloat(place.largeur) - 3, 0), height: haut)
                    .matchedTransitionSource(id: place.evenement.id, in: espaceDeNoms)
                    .offset(x: gauche + colonne * CGFloat(place.colonne), y: y(place.debut))
            }
        }
    }

    /// Dans l'accent, jamais en rouge. VoiceOver l'ignore : l'heure se lit déjà en haut de l'écran.
    private func ligne(de maintenant: Heure) -> some View {
        HStack(spacing: 0) {
            Text(maintenant.description)
                .font(.caption.weight(.semibold))
                .monospacedDigit()
                .contentTransition(.numericText())
                .frame(width: gouttiere, alignment: .trailing)
            Circle().frame(width: 9, height: 9).padding(.leading, 4)
            Rectangle().frame(height: 1.5)
        }
        .foregroundStyle(.tint)
        .frame(height: 0)
        .offset(y: y(maintenant.minutes))
        .animation(.smooth, value: maintenant)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// Un événement dans la couleur de son espace : une barre pleine, un fond léger, le texte lisible dessus.
struct BlocEvenement: View {
    let evenement: Evenement
    let espaces: EspaceActif
    /// Une seule ligne : le titre.
    let compact: Bool
    /// À droite du titre, dans l'en-tête du jour.
    var heures: String?
    let ouvrir: () -> Void
    let supprimer: () -> Void

    @Environment(\.colorSchemeContrast) private var contraste

    private var cle: String { espaces.espace(evenement.space)?.color ?? "" }

    var body: some View {
        let forme = RoundedRectangle(cornerRadius: 10, style: .continuous)
        Button(action: ouvrir) {
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 8) {
                    Text(evenement.subject)
                        .font(.footnote.weight(.semibold))
                        .lineLimit(compact ? 1 : 3)
                    if let heures {
                        Spacer(minLength: 0)
                        Text(heures).font(.caption).monospacedDigit().fixedSize()
                    }
                }
                if !compact {
                    Text(precisions).font(.caption).lineLimit(2)
                }
            }
            .foregroundStyle(CouleurEspace(cle: cle, usage: .texte))
            .padding(.leading, 12)
            .padding(.trailing, 6)
            .padding(.vertical, compact ? 3 : 6)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: compact ? .leading : .topLeading)
            .background(CouleurEspace(cle: cle, usage: .bloc))
            .overlay(alignment: .leading) {
                Rectangle().fill(CouleurEspace(cle: cle)).frame(width: 4)
            }
            // Le fond de l'écran dessous : les lignes des heures ne traversent pas le texte.
            .background(Jeton.fond)
            .clipShape(forme)
            .overlay {
                if contraste == .increased { forme.strokeBorder(CouleurEspace(cle: cle, usage: .texte), lineWidth: 1) }
            }
            .contentShape(forme)
        }
        .buttonStyle(.plain)
        .contentShape(.contextMenuPreview, forme)
        .contextMenu {
            Button("Ouvrir", systemImage: "eye", action: ouvrir)
            // Un cours importé se modifie là-bas.
            if evenement.event != nil, !espaces.lectureSeule {
                Button("Supprimer", systemImage: "trash", role: .destructive, action: supprimer).tint(Jeton.danger)
            }
        } preview: {
            ApercuEvenement(evenement: evenement, espaces: espaces)
        }
        .accessibilityLabel(evenement.lecture(espaces))
    }

    private var precisions: String {
        evenement.location.isEmpty ? evenement.horaire : "\(evenement.location) · \(evenement.horaire)"
    }
}

extension Evenement {
    /// « 10:00 – 12:00 », ou « Journée entière ».
    var horaire: String { all_day ? "Journée entière" : "\(start.heure) – \(end.heure)" }

    /// Le jour ou les jours, puis les heures à la ligne.
    var quand: String {
        let debut = start.jour
        // La fin est exclusive : le dernier jour couvert, pas le lendemain.
        let fin = jours().last ?? debut
        let lesJours = debut == fin ? debut.complet : "du \(debut.complet) au \(fin.complet)"
        return "\(lesJours)\n\(horaire)"
    }

    /// « Développement web, de 10:00 à 12:00, Salle B12, École » : pour VoiceOver. Avec les jours s'il y en a plusieurs.
    @MainActor
    func lecture(_ espaces: EspaceActif) -> String {
        let quand = if all_day {
            "journée entière"
        } else if jours().count > 1 {
            "du \(start.jour.nomDuJour) \(start.jour.jourEtMois) à \(start.heure) au \(end.jour.nomDuJour) \(end.jour.jourEtMois) à \(end.heure)"
        } else {
            "de \(start.heure) à \(end.heure)"
        }
        return [subject, quand, location, espaces.espace(space)?.name ?? ""]
            .filter { !$0.isEmpty }
            .joined(separator: ", ")
    }
}
