import SurvolKit
import SwiftUI

/// Une journée : la frise de la semaine, la journée entière, puis les heures. On passe d'un jour à l'autre en glissant.
struct VueJour: View {
    let modele: ModeleAgenda
    let espaces: EspaceActif
    let espaceDeNoms: Namespace.ID
    let ouvrir: (Evenement) -> Void

    /// Deux ans de part et d'autre d'aujourd'hui.
    private static let etendue = 760
    @State private var repere = Paris.jour(Date())

    var body: some View {
        VStack(spacing: 0) {
            FriseDesSemaines(modele: modele, repere: repere, semaines: Self.etendue / 7)
            if modele.horsLigne { BandeauHorsLigne().padding(.vertical, 6) }
            Divider()
            ScrollView(.horizontal) {
                LazyHStack(spacing: 0) {
                    ForEach(-Self.etendue...Self.etendue, id: \.self) { rang in
                        PageDuJour(
                            jour: repere.ajouter(jours: rang),
                            modele: modele, espaces: espaces, espaceDeNoms: espaceDeNoms, ouvrir: ouvrir
                        )
                        .containerRelativeFrame(.horizontal)
                    }
                }
                .scrollTargetLayout()
            }
            .scrollIndicators(.hidden)
            .scrollTargetBehavior(.paging)
            .scrollPosition(id: Binding(
                get: { repere.jours(jusqua: modele.jour) },
                set: { if let rang = $0 { modele.allerA(repere.ajouter(jours: rang)) } }
            ))
            .accessibilityIdentifier("ecran-agenda")
        }
        // L'en-tête et la frise ne font qu'un : pas de voile du système entre les deux.
        .scrollEdgeEffectHidden(true, for: .top)
        .background(Jeton.fond)
    }
}

/// Sept jours à la fois. Glisser garde le jour de la semaine, comme la page d'en dessous.
private struct FriseDesSemaines: View {
    let modele: ModeleAgenda
    let repere: Jour
    let semaines: Int

    var body: some View {
        ScrollView(.horizontal) {
            LazyHStack(spacing: 0) {
                ForEach(-semaines...semaines, id: \.self) { rang in
                    let lundi = repere.lundi.ajouter(jours: rang * 7)
                    HStack(spacing: 0) {
                        ForEach(0..<7, id: \.self) { n in
                            jourDeLaFrise(lundi.ajouter(jours: n))
                        }
                    }
                    .containerRelativeFrame(.horizontal)
                }
            }
            .scrollTargetLayout()
        }
        .scrollIndicators(.hidden)
        .scrollTargetBehavior(.paging)
        .scrollPosition(id: Binding(
            get: { semaine },
            set: { if let rang = $0, rang != semaine { modele.allerA(modele.jour.ajouter(jours: (rang - semaine) * 7)) } }
        ))
        .fixedSize(horizontal: false, vertical: true)
        .padding(.bottom, 6)
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
    }

    private var semaine: Int { repere.lundi.jours(jusqua: modele.jour.lundi) / 7 }

    private func jourDeLaFrise(_ jour: Jour) -> some View {
        let journee = modele.journee(jour)
        let nombre = journee.journeeEntiere.count + journee.horaires.count
        return Button {
            modele.allerA(jour)
        } label: {
            VStack(spacing: 2) {
                Text(jour.nomDuJour.prefix(1).uppercased())
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(Jeton.texte2)
                NumeroDuJour(jour: jour, choisi: jour == modele.jour, attenue: jour.jourDeSemaine > 5)
                Circle()
                    .fill(Jeton.texte2)
                    .frame(width: 5, height: 5)
                    .opacity(nombre > 0 ? 1 : 0)
            }
            .frame(maxWidth: .infinity, minHeight: 44)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(jour.complet)
        .accessibilityValue(nombre == 0 ? "aucun événement" : nombre == 1 ? "1 événement" : "\(nombre) événements")
        .accessibilityAddTraits(jour == modele.jour ? .isSelected : [])
    }
}

private struct PageDuJour: View {
    let jour: Jour
    let modele: ModeleAgenda
    let espaces: EspaceActif
    let espaceDeNoms: Namespace.ID
    let ouvrir: (Evenement) -> Void

    @Environment(\.dynamicTypeSize) private var tailleDuTexte

    var body: some View {
        let journee = modele.journee(jour)
        switch modele.chargement(du: jour) {
        case .echec(let erreur):
            ContentUnavailableView {
                Label("L’agenda ne s’affiche pas", systemImage: "wifi.exclamationmark")
            } description: {
                Text(erreur.phrase)
            } actions: {
                Button("Réessayer") { Task { await modele.charger(jour.premierDuMois) } }
                    .buttonStyle(.glassProminent)
            }
        case .enCours, .pret:
            if tailleDuTexte.isAccessibilitySize {
                liste(journee)
            } else {
                VStack(spacing: 0) {
                    entete(journee)
                    GrilleDesHeures(journee: journee, espaces: espaces, espaceDeNoms: espaceDeNoms, ouvrir: ouvrir)
                        .refreshable { await modele.actualiser() }
                }
            }
        }
    }

    /// Au-dessus des heures : la journée entière, ou un mot si le jour est vide.
    @ViewBuilder
    private func entete(_ journee: JourneeAgenda) -> some View {
        if journee.journeeEntiere.isEmpty, journee.horaires.isEmpty {
            Group {
                if modele.chargement(du: jour) == .pret {
                    Text("Journée libre")
                } else {
                    ProgressView().controlSize(.small).accessibilityLabel("Chargement")
                }
            }
            .font(.subheadline)
            .foregroundStyle(Jeton.texte2)
            .padding(.vertical, 8)
        } else if !journee.journeeEntiere.isEmpty {
            JourneeEntiere(evenements: journee.journeeEntiere, espaces: espaces, espaceDeNoms: espaceDeNoms, ouvrir: ouvrir)
        }
    }

    /// En très grand texte, une grille d'heures ne se lit plus : la journée devient une liste.
    private func liste(_ journee: JourneeAgenda) -> some View {
        List(journee.journeeEntiere + journee.horaires.map(\.evenement)) { evenement in
            Button { ouvrir(evenement) } label: {
                VStack(alignment: .leading, spacing: 4) {
                    Text(evenement.subject).font(.headline).foregroundStyle(Jeton.texte)
                    Text(evenement.horaire).monospacedDigit()
                    if !evenement.location.isEmpty { Text(evenement.location) }
                    if let espace = espaces.espace(evenement.space) {
                        HStack {
                            PointEspace(couleur: espace.color)
                            Text(espace.name)
                        }
                    }
                }
                .foregroundStyle(Jeton.texte2)
            }
            .listRowBackground(Jeton.carte)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(evenement.lecture(espaces))
            .accessibilityAddTraits(.isButton)
        }
        .listStyle(.insetGrouped)
        .contentMargins(.horizontal, 16, for: .scrollContent)
        .scrollContentBackground(.hidden)
        .overlay {
            if journee.journeeEntiere.isEmpty, journee.horaires.isEmpty {
                if modele.chargement(du: jour) == .pret {
                    ContentUnavailableView("Journée libre", systemImage: "calendar", description: Text("Aucun événement ce jour-là."))
                } else {
                    ProgressView().accessibilityLabel("Chargement")
                }
            }
        }
        .refreshable { await modele.actualiser() }
    }
}

/// Deux lignes au plus, puis « Voir les autres » : les heures gardent la place.
private struct JourneeEntiere: View {
    let evenements: [Evenement]
    let espaces: EspaceActif
    let espaceDeNoms: Namespace.ID
    let ouvrir: (Evenement) -> Void

    @State private var tout = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(tout ? evenements : Array(evenements.prefix(2))) { evenement in
                BlocEvenement(evenement: evenement, espaces: espaces, compact: true) { ouvrir(evenement) }
                    .fixedSize(horizontal: false, vertical: true)
                    .matchedTransitionSource(id: evenement.id, in: espaceDeNoms)
            }
            if evenements.count > 2 {
                Button(tout ? "Réduire" : "Voir les \(evenements.count - 2) autres") { withAnimation { tout.toggle() } }
                    .font(.footnote.weight(.semibold))
                    .frame(minHeight: 44)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal)
        .padding(.vertical, 6)
    }
}
