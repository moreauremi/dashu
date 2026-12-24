import SurvolKit
import SwiftUI
import UniformTypeIdentifiers

/// Les heures utiles d'un jour (`JourneeAgenda.plage`), les événements à leur place, et la ligne de l'heure.
struct GrilleDesHeures: View {
    let journee: JourneeAgenda
    let espaces: EspaceActif
    let espaceDeNoms: Namespace.ID
    let ebauche: Heure?
    let creer: ((Heure) -> Void)?
    let ouvrir: (Evenement) -> Void
    let supprimer: (Evenement) -> Void
    let deplacer: (Evenement, Creneau) -> Void
    /// Pendant un pincement, on ne passe pas au jour voisin.
    @Binding var pincement: Bool

    @ScaledMetric(relativeTo: .caption) private var heureNormale = CGFloat(Pincement.normale)
    @AppStorage("agenda-densite") private var densite = Pincement.normale
    @GestureState private var pince: Pincement?
    @ScaledMetric(relativeTo: .caption) private var gouttiere: CGFloat = 52
    @State private var position = ScrollPosition(edge: .top)
    @State private var gestes = Gestes()
    /// L'événement sous le doigt, et la place où il se poserait.
    @State private var glisse: Glisse?
    /// Un glisser a montré toute la journée : elle reste entière, rien ne saute au dépôt.
    @State private var entiere = false
    @Environment(\.accessibilityReduceMotion) private var calme
    @Environment(\.scenePhase) private var phase

    private struct Glisse: Equatable {
        let evenement: Evenement
        var vise: Creneau
    }

    /// Ce que les gestes retiennent sans redessiner la grille.
    private final class Gestes {
        var defilement: CGFloat = 0
        /// Pris au début de l'appui long ; le glisser suit, ou le menu reste seul.
        var saisi: Evenement?
        /// Du haut du bloc au doigt, quand il s'est posé : le glisser, lui, ne dit sa place qu'une fois en route.
        var prise: CGFloat = 0
        var pinceeA: Date?
    }

    private static let marge: CGFloat = 12
    private var heure: CGFloat { heureNormale * CGFloat(densite / Pincement.normale) }

    private var plage: ClosedRange<Int> { entiere ? 0...24 : journee.plage }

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
                    if let glisse { repere(glisse.vise) }
                }
                .frame(height: y(plage.upperBound * 60), alignment: .top)
                .onDrop(of: [.utf8PlainText], delegate: DepotDansLaGrille(viser: viser, quitter: { glisse = nil }, deposer: deposer))
            }
            .padding(.vertical, Self.marge)
        }
        .animation(.snappy, value: ebauche)
        .scrollPosition($position)
        .scrollDisabled(pince != nil)
        .simultaneousGesture(pincer)
        .onChange(of: pince) { avant, pince in suivre(avant, pince) }
        .onDisappear { pincement = false }
        .onScrollGeometryChange(for: CGFloat.self) { $0.contentOffset.y + $0.contentInsets.top } action: { _, y in gestes.defilement = y }
        .sensoryFeedback(trigger: glisse?.vise) { avant, vise in avant != nil && vise != nil ? .selection : nil }
        // Un appel ou le verrouillage arrête le glisser sans le dire.
        .onChange(of: phase) { if phase != .active { glisse = nil } }
        // Un peu avant maintenant, sinon en haut. De nouveau quand les événements arrivent : la plage change.
        .onChange(of: journee.plage, initial: true) {
            // La personne a déjà fait défiler : la place est la sienne.
            guard !position.isPositionedByUser, !entiere, gestes.pinceeA == nil else { return }
            position.scrollTo(y: heureVisible(Date()).map { max(y($0.minutes - 90), 0) } ?? 0)
        }
    }

    /// L'heure qu'il est, si ce jour est aujourd'hui et que la grille la montre.
    private func heureVisible(_ date: Date) -> Heure? {
        let present = Horodatage(date: date)
        let montrees = plage.lowerBound * 60...plage.upperBound * 60
        return present.jour == journee.jour && montrees.contains(present.heure.minutes) ? present.heure : nil
    }

    /// La place, dans la grille, d'une minute comptée depuis minuit.
    private func y(_ minutes: Int) -> CGFloat { CGFloat(minutes - plage.lowerBound * 60) / 60 * heure }

    /// L'inverse : la minute à cette hauteur.
    private func minute(a y: CGFloat) -> Int { plage.lowerBound * 60 + Int((y / heure * 60).rounded(.down)) }

    // MARK: Pincer

    private var pincer: some Gesture {
        MagnifyGesture().updating($pince) { geste, pince, _ in
            var suite = pince ?? Pincement(depart: densite, doigts: geste.startLocation.y, defile: gestes.defilement)
            suite.ampleur = geste.magnification
            pince = suite
        }
    }

    private func suivre(_ avant: Pincement?, _ pince: Pincement?) {
        gestes.pinceeA = Date()
        if (avant == nil) != (pince == nil) { pincement = pince != nil }
        guard let pince else { return }
        densite = pince.densite
        position.scrollTo(y: pince.defilement(marge: Self.marge))
    }

    /// Les doigts qui quittent l'écran après un pincement ne touchent rien.
    private func toucher(_ action: () -> Void) {
        if let pinceeA = gestes.pinceeA, Date().timeIntervalSince(pinceeA) < 0.3 { return }
        action()
    }

    // MARK: Déplacer

    private func deplacable(_ evenement: Evenement) -> Bool { !espaces.lectureSeule && evenement.creneauDeplacable != nil }

    /// Le repère suit le doigt. `false` : ce qui passe ici ne vient pas de cette journée.
    private func viser(_ lieu: CGPoint) -> Bool {
        guard let saisi = gestes.saisi, deplacable(saisi), let creneau = saisi.creneauDeplacable else { return false }
        let vise = creneau.pose(a: minute(a: lieu.y - gestes.prise))
        if glisse?.vise != vise { glisse = Glisse(evenement: saisi, vise: vise) }
        montrerTouteLaJournee()
        return true
    }

    /// Les heures utiles s'arrêtent près des événements : on doit pouvoir poser plus loin. Ce qui est à l'écran n'y bouge pas.
    private func montrerTouteLaJournee() {
        guard !entiere else { return }
        let ajoute = CGFloat(plage.lowerBound) * heure
        entiere = true
        if ajoute > 0 { position.scrollTo(y: gestes.defilement + ajoute) }
    }

    private func deposer(_ info: DropInfo) -> Bool {
        let fournis = info.itemProviders(for: [.utf8PlainText])
        guard viser(info.location), let pose = glisse, fournis.count == 1 else {
            glisse = nil
            return false
        }
        let finir: @MainActor @Sendable (String?) -> Void = { texte in
            glisse = nil
            // Un texte venu d'ailleurs ne déplace rien.
            if texte == pose.evenement.id { deplacer(pose.evenement, pose.vise) }
        }
        _ = fournis[0].loadObject(ofClass: String.self) { @Sendable texte, _ in
            Task { await finir(texte) }
        }
        return true
    }

    /// L'heure qu'il est prend la place du repère qu'elle toucherait.
    private func lignes(_ maintenant: Heure?) -> some View {
        ForEach(plage, id: \.self) { h in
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
                let ronde = min(max(minute(a: lieu.y), 0) / 30 * 30, 23 * 60)
                if let debut = Heure(heure: ronde / 60, minute: ronde % 60) { toucher { creer(debut) } }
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

    /// Où l'événement se poserait, avec ses heures. Il saute d'un quart d'heure à l'autre si les animations sont réduites.
    private func repere(_ vise: Creneau) -> some View {
        RoundedRectangle(cornerRadius: 10, style: .continuous)
            .fill(.tint.opacity(0.18))
            .strokeBorder(.tint, lineWidth: 1)
            .overlay(alignment: .topLeading) {
                Text(verbatim: "\(vise.debut) – \(vise.fin)")
                    .font(.caption.weight(.semibold))
                    .monospacedDigit()
                    .fixedSize()
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Jeton.fond, in: .capsule)
                    .padding(2)
            }
            .foregroundStyle(.tint)
            .frame(height: hauteur(vise.debut.minutes, vise.fin.minutes))
            .padding(.leading, gouttiere + 12)
            .padding(.trailing, 12)
            .offset(y: y(vise.debut.minutes))
            .animation(calme ? nil : .snappy, value: vise)
            .allowsHitTesting(false)
            .accessibilityHidden(true)
    }

    private func hauteur(_ debut: Int, _ fin: Int) -> CGFloat { max(y(min(fin, 1440)) - y(debut) - 1, 22) }

    private var blocs: some View {
        GeometryReader { cadre in
            let gauche = gouttiere + 12
            let largeur = max(cadre.size.width - gauche - 12, 0)
            ForEach(journee.horaires, id: \.evenement.id) { place in
                let colonne = largeur / CGFloat(place.colonnes)
                let haut = hauteur(place.debut, place.fin)
                let mobile = deplacable(place.evenement)
                BlocEvenement(
                    evenement: place.evenement, espaces: espaces, compact: haut < 40,
                    saisir: mobile ? { gestes.saisi = place.evenement } : nil,
                    deplacer: mobile ? { deplacer(place.evenement, $0) } : nil
                ) {
                    toucher { ouvrir(place.evenement) }
                } supprimer: {
                    supprimer(place.evenement)
                }
                    .frame(width: max(colonne * CGFloat(place.largeur) - 3, 0), height: haut)
                    .gesture(DoigtPose { gestes.prise = $0 })
                    // Le fantôme : il marque la place d'où l'événement part.
                    .opacity(glisse?.evenement.id == place.evenement.id ? 0.4 : 1)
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
    /// Le début d'un glisser ; absent si l'événement ne se déplace pas ici.
    var saisir: (() -> Void)?
    /// Le même déplacement sans glisser, pour VoiceOver.
    var deplacer: ((Creneau) -> Void)?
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
        .contentShape(.dragPreview, forme)
        .glissable(evenement.id, saisir)
        .accessibilityLabel(evenement.lecture(espaces))
        .accessibilityActions {
            if let deplacer, let creneau = evenement.creneauDeplacable {
                if let tot = creneau.decale(de: -15) { Button("Un quart d’heure plus tôt") { deplacer(tot) } }
                if let tard = creneau.decale(de: 15) { Button("Un quart d’heure plus tard") { deplacer(tard) } }
            }
        }
    }

    private var precisions: String {
        evenement.location.isEmpty ? evenement.horaire : "\(evenement.location) · \(evenement.horaire)"
    }
}

private extension View {
    /// Le glisser du système vit avec l'appui long et le défilement, comme dans Tâches.
    @ViewBuilder
    func glissable(_ texte: String, _ saisir: (() -> Void)?) -> some View {
        if let saisir {
            onDrag {
                saisir()
                return NSItemProvider(object: texte as NSString)
            }
        } else {
            self
        }
    }
}

/// Dit à quelle hauteur le doigt se pose, puis renonce aussitôt : le toucher, l'appui long et le défilement n'en savent rien.
private struct DoigtPose: UIGestureRecognizerRepresentable {
    let noter: (CGFloat) -> Void

    func makeUIGestureRecognizer(context: Context) -> Reconnaisseur { Reconnaisseur() }

    func updateUIGestureRecognizer(_ geste: Reconnaisseur, context: Context) {
        let lieu = context.converter
        geste.noter = { noter(lieu.localLocation.y) }
    }

    final class Reconnaisseur: UIGestureRecognizer {
        var noter: () -> Void = {}

        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
            noter()
            state = .failed
        }
    }
}

/// Suit le doigt au-dessus des heures : `dropDestination` ne donne sa place en route qu'à partir d'iOS 27.
private struct DepotDansLaGrille: DropDelegate {
    let viser: @MainActor (CGPoint) -> Bool
    let quitter: @MainActor () -> Void
    let deposer: @MainActor (DropInfo) -> Bool

    func dropEntered(info: DropInfo) { _ = viser(info.location) }
    func dropUpdated(info: DropInfo) -> DropProposal? { DropProposal(operation: viser(info.location) ? .move : .forbidden) }
    func dropExited(info: DropInfo) { quitter() }
    func performDrop(info: DropInfo) -> Bool { deposer(info) }
}

extension Evenement {
    /// « 10:00 – 12:00 », « 23:59 » pour un devoir à rendre, ou « Journée entière ».
    var horaire: String { all_day ? "Journée entière" : sansDuree ? "\(start.heure)" : "\(start.heure) – \(end.heure)" }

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
        } else if sansDuree {
            "à \(start.heure)"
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
