import SurvolKit
import SwiftUI

/// Les vingt-quatre heures d'un jour, les événements à leur place, et la ligne de l'heure.
struct GrilleDesHeures: View {
    let journee: JourneeAgenda
    let espaces: EspaceActif
    let espaceDeNoms: Namespace.ID
    let ouvrir: (Evenement) -> Void

    @ScaledMetric(relativeTo: .caption) private var heure: CGFloat = 64
    @ScaledMetric(relativeTo: .caption) private var gouttiere: CGFloat = 52
    @State private var position = ScrollPosition(edge: .top)

    var body: some View {
        ScrollView {
            TimelineView(.everyMinute) { instant in
                let present = Horodatage(date: instant.date)
                let maintenant = journee.jour == present.jour ? present.heure : nil
                ZStack(alignment: .topLeading) {
                    lignes(maintenant)
                    blocs
                    if let maintenant { ligne(de: maintenant) }
                }
                .frame(height: 24 * heure, alignment: .top)
            }
            .padding(.vertical, 12)
        }
        .scrollPosition($position)
        .onAppear { position.scrollTo(y: hauteur(premiereMinute)) }
    }

    /// La journée s'ouvre un peu avant maintenant, avant le premier événement, ou à 8 h.
    private var premiereMinute: Int {
        if journee.jour == Paris.jour(Date()) { return max(Horodatage(date: Date()).heure.minutes - 90, 0) }
        return min(journee.horaires.first.map { max($0.debut - 30, 0) } ?? 480, 480)
    }

    private func hauteur(_ minutes: Int) -> CGFloat { CGFloat(minutes) / 60 * heure }

    /// L'heure qu'il est prend la place du repère qu'elle toucherait.
    private func lignes(_ maintenant: Heure?) -> some View {
        ForEach(0..<25, id: \.self) { h in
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
            .offset(y: hauteur(h * 60))
        }
        .accessibilityHidden(true)
    }

    private var blocs: some View {
        GeometryReader { cadre in
            let gauche = gouttiere + 12
            let largeur = max(cadre.size.width - gauche - 12, 0)
            ForEach(journee.horaires, id: \.evenement.id) { place in
                let colonne = largeur / CGFloat(place.colonnes)
                let haut = max(hauteur(min(place.fin, 1440) - place.debut) - 1, 22)
                BlocEvenement(evenement: place.evenement, espaces: espaces, compact: haut < 40) { ouvrir(place.evenement) }
                    .frame(width: max(colonne - 3, 0), height: haut)
                    .matchedTransitionSource(id: place.evenement.id, in: espaceDeNoms)
                    .offset(x: gauche + colonne * CGFloat(place.colonne), y: hauteur(place.debut))
            }
        }
    }

    /// Dans l'accent, jamais en rouge. VoiceOver l'ignore : l'heure se lit déjà en haut de l'écran.
    private func ligne(de maintenant: Heure) -> some View {
        HStack(spacing: 0) {
            Text(maintenant.description)
                .font(.caption.weight(.semibold))
                .monospacedDigit()
                .frame(width: gouttiere, alignment: .trailing)
            Circle().frame(width: 9, height: 9).padding(.leading, 4)
            Rectangle().frame(height: 1.5)
        }
        .foregroundStyle(.tint)
        .frame(height: 0)
        .offset(y: hauteur(maintenant.minutes))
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
    let ouvrir: () -> Void

    @Environment(\.colorSchemeContrast) private var contraste

    private var cle: String { espaces.espace(evenement.space)?.color ?? "" }

    var body: some View {
        let forme = RoundedRectangle(cornerRadius: 10, style: .continuous)
        Button(action: ouvrir) {
            VStack(alignment: .leading, spacing: 1) {
                Text(evenement.subject)
                    .font(.footnote.weight(.semibold))
                    .lineLimit(compact ? 1 : 3)
                if !compact {
                    Text(precisions).font(.caption).lineLimit(2)
                }
            }
            .foregroundStyle(CouleurEspace(cle: cle, usage: .texte))
            .padding(.leading, 12)
            .padding(.trailing, 6)
            .padding(.vertical, compact ? 3 : 6)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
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
        .accessibilityLabel(evenement.lecture(espaces))
    }

    private var precisions: String {
        evenement.location.isEmpty ? evenement.horaire : "\(evenement.location) · \(evenement.horaire)"
    }
}

extension Evenement {
    /// « 10:00 – 12:00 », ou « Journée entière ».
    var horaire: String { all_day ? "Journée entière" : "\(start.heure) – \(end.heure)" }

    /// « Développement web, de 10:00 à 12:00, Salle B12, École » : pour VoiceOver.
    @MainActor
    func lecture(_ espaces: EspaceActif) -> String {
        let quand = all_day ? "journée entière" : "de \(start.heure) à \(end.heure)"
        return [subject, quand, location, espaces.espace(space)?.name ?? ""]
            .filter { !$0.isEmpty }
            .joined(separator: ", ")
    }
}
