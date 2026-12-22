import SurvolKit
import SwiftUI

/// Le mois : six semaines, une barre de couleur par événement. Toucher un jour l'ouvre.
struct VueMois: View {
    let modele: ModeleAgenda
    let espaces: EspaceActif
    let ouvrir: (Jour) -> Void

    /// Deux ans de part et d'autre, comme les jours.
    static let etendue = 24
    @State private var repere = Paris.jour(Date()).premierDuMois

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                ForEach(1..<8, id: \.self) { iso in
                    Text(Jour.nom(iso: iso).prefix(1).uppercased())
                        .font(.footnote.weight(.semibold))
                        .foregroundStyle(Jeton.texte2)
                        .frame(maxWidth: .infinity)
                }
            }
            .padding(.vertical, 8)
            .accessibilityHidden(true)
            ScrollView(.horizontal) {
                LazyHStack(spacing: 0) {
                    ForEach(-Self.etendue...Self.etendue, id: \.self) { rang in
                        GrilleDuMois(mois: repere.decale(mois: rang), modele: modele, espaces: espaces, ouvrir: ouvrir)
                            .containerRelativeFrame(.horizontal)
                    }
                }
                .scrollTargetLayout()
            }
            .scrollIndicators(.hidden)
            .scrollTargetBehavior(.paging)
            .scrollPosition(id: Binding(
                get: { (modele.mois.annee - repere.annee) * 12 + modele.mois.mois - repere.mois },
                set: { if let rang = $0 { modele.mois = repere.decale(mois: rang) } }
            ))
            .clipped()
        }
        .bandeauHorsLigne(modele.horsLigne)
        .background(Jeton.fond)
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
    }
}

private struct GrilleDuMois: View {
    let mois: Jour
    let modele: ModeleAgenda
    let espaces: EspaceActif
    let ouvrir: (Jour) -> Void

    var body: some View {
        let jours = Agenda.grilleDuMois(contenant: mois)
        let evenements = modele.grille(mois)
        Grid(horizontalSpacing: 0, verticalSpacing: 0) {
            ForEach(0..<6, id: \.self) { semaine in
                GridRow {
                    ForEach(jours[(semaine * 7)..<(semaine * 7 + 7)], id: \.self) { jour in
                        CaseDuMois(
                            jour: jour,
                            duMois: jour.mois == mois.mois,
                            choisi: jour == modele.jour,
                            evenements: evenements[jour] ?? [],
                            espaces: espaces
                        ) { ouvrir(jour) }
                    }
                }
            }
        }
        .padding(.horizontal, 4)
    }
}

private struct CaseDuMois: View {
    let jour: Jour
    let duMois: Bool
    let choisi: Bool
    let evenements: [Evenement]
    let espaces: EspaceActif
    let ouvrir: () -> Void

    @Environment(\.dynamicTypeSize) private var taille

    /// Moins de barres quand le numéro grandit : six semaines tiennent toujours dans l'écran.
    private var barres: Int { taille.isAccessibilitySize ? 1 : taille > .xLarge ? 2 : 3 }

    var body: some View {
        Button(action: ouvrir) {
            VStack(spacing: 3) {
                NumeroDuJour(jour: jour, choisi: choisi, attenue: !duMois)
                ForEach(Array(evenements.prefix(barres).enumerated()), id: \.offset) { _, evenement in
                    Capsule()
                        .fill(CouleurEspace(cle: espaces.espace(evenement.space)?.color ?? ""))
                        .frame(height: 4)
                        .padding(.horizontal, 5)
                        .opacity(duMois ? 1 : 0.4)
                }
                if evenements.count > barres {
                    Text("+\(evenements.count - barres)")
                        .font(.caption2)
                        .foregroundStyle(Jeton.texte2)
                }
                Spacer(minLength: 0)
            }
            .padding(.top, 4)
            .frame(maxWidth: .infinity, minHeight: 44, maxHeight: .infinity, alignment: .top)
            .overlay(alignment: .top) { Jeton.separateur.frame(height: 1) }
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(jour.complet)
        .accessibilityValue(lecture)
        .accessibilityHint("Ouvre la journée")
        .accessibilityAddTraits(choisi ? .isSelected : [])
    }

    private var lecture: String {
        switch evenements.count {
        case 0: "aucun événement"
        case 1: "1 événement"
        default: "\(evenements.count) événements"
        }
    }
}

/// Le numéro d'un jour : aujourd'hui dans l'accent, le jour choisi dans un disque.
struct NumeroDuJour: View {
    let jour: Jour
    let choisi: Bool
    var attenue = false

    @ScaledMetric(relativeTo: .body) private var disque: CGFloat = 36

    var body: some View {
        let cestAujourdhui = jour == Paris.jour(Date())
        Text(String(jour.jour))
            .font(.body.weight(cestAujourdhui || choisi ? .semibold : .regular))
            .monospacedDigit()
            .foregroundStyle(couleur(cestAujourdhui))
            .lineLimit(1)
            .minimumScaleFactor(0.7)
            // Jamais plus large que sa colonne : un septième de l'écran.
            .frame(maxWidth: disque)
            .frame(height: disque)
            .background {
                if choisi { Circle().fill(cestAujourdhui ? AnyShapeStyle(.tint) : AnyShapeStyle(Jeton.texte)) }
            }
            .animation(.snappy, value: choisi)
    }

    private func couleur(_ cestAujourdhui: Bool) -> AnyShapeStyle {
        if choisi { return AnyShapeStyle(cestAujourdhui ? Jeton.accentTexte : Jeton.fond) }
        if cestAujourdhui { return AnyShapeStyle(.tint) }
        return AnyShapeStyle(attenue ? Jeton.texte2 : Jeton.texte)
    }
}
