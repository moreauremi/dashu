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
            if modele.horsLigne { BandeauHorsLigne().padding(.bottom, 8) }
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
        }
        // La rangée « Aujourd'hui » flotte sous la grille.
        .padding(.bottom, 72)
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

    private static let barres = 3

    var body: some View {
        Button(action: ouvrir) {
            VStack(spacing: 3) {
                NumeroDuJour(jour: jour, choisi: choisi, attenue: !duMois)
                ForEach(Array(evenements.prefix(Self.barres).enumerated()), id: \.offset) { _, evenement in
                    Capsule()
                        .fill(CouleurEspace(cle: espaces.espace(evenement.space)?.color ?? ""))
                        .frame(height: 4)
                }
                if evenements.count > Self.barres {
                    Text("+\(evenements.count - Self.barres)")
                        .font(.caption2)
                        .foregroundStyle(Jeton.texte2)
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 5)
            .padding(.top, 4)
            .frame(maxWidth: .infinity, minHeight: 44, maxHeight: .infinity)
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
            .frame(width: disque, height: disque)
            .background {
                if choisi { Circle().fill(cestAujourdhui ? AnyShapeStyle(.tint) : AnyShapeStyle(Jeton.texte)) }
            }
    }

    private func couleur(_ cestAujourdhui: Bool) -> AnyShapeStyle {
        if choisi { return AnyShapeStyle(cestAujourdhui ? Jeton.accentTexte : Jeton.fond) }
        if cestAujourdhui { return AnyShapeStyle(.tint) }
        return AnyShapeStyle(attenue ? Jeton.texte2 : Jeton.texte)
    }
}
