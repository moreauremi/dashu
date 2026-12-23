import SurvolKit
import SwiftUI

/// La semaine en liste, lundi d'abord. On passe à la voisine en glissant, comme d'un jour à l'autre.
struct VueSemaine: View {
    let modele: ModeleAgenda
    let espaces: EspaceActif
    let ouvrir: (Evenement) -> Void
    let ouvrirLeJour: (Jour) -> Void

    /// Deux ans de part et d'autre, comme les jours.
    private static let etendue = VueJour.etendue / 7
    @State private var repere = Paris.jour(Date()).lundi

    private var semaine: Int { repere.jours(jusqua: modele.jour.lundi) / 7 }

    var body: some View {
        VStack(spacing: 0) {
            FriseDesSemaines(modele: modele, repere: repere, semaines: Self.etendue)
            Divider()
            ScrollView(.horizontal) {
                LazyHStack(spacing: 0) {
                    ForEach(-Self.etendue...Self.etendue, id: \.self) { rang in
                        PageDeLaSemaine(
                            lundi: repere.ajouter(jours: rang * 7), modele: modele, espaces: espaces,
                            ouvrir: ouvrir, ouvrirLeJour: ouvrirLeJour
                        )
                        .containerRelativeFrame(.horizontal)
                    }
                }
                .scrollTargetLayout()
            }
            .scrollIndicators(.hidden)
            .scrollTargetBehavior(.paging)
            .scrollPosition(id: Binding(
                get: { semaine },
                set: { rang in
                    guard let rang, rang != semaine else { return }
                    withAnimation(.snappy) { modele.allerA(modele.jour.ajouter(jours: (rang - semaine) * 7)) }
                }
            ))
            .clipped()
            .accessibilityIdentifier("ecran-agenda")
        }
        .scrollEdgeEffectHidden(true, for: .top)
        .bandeauHorsLigne(modele.horsLigne)
        .background(Jeton.fond)
    }
}

private struct PageDeLaSemaine: View {
    let lundi: Jour
    let modele: ModeleAgenda
    let espaces: EspaceActif
    let ouvrir: (Evenement) -> Void
    let ouvrirLeJour: (Jour) -> Void

    @Environment(\.accessibilityReduceMotion) private var calme
    @Environment(\.dynamicTypeSize) private var tailleDuTexte

    /// La liste va à la première ligne du jour, et cacherait son nom : un peu plus bas, il se voit.
    private var sousLeNom: UnitPoint { UnitPoint(x: 0.5, y: tailleDuTexte.isAccessibilitySize ? 0.16 : 0.04) }

    var body: some View {
        // Une semaine à cheval sur deux mois : la grille du mois montré la couvre en entier.
        let reference = modele.jour.lundi == lundi ? modele.jour : lundi
        switch modele.chargement(du: reference) {
        case .echec(let erreur):
            EchecDEcran(titre: "L’agenda ne s’affiche pas", erreur: erreur, phrase: erreur.phrase) { await modele.charger(reference.premierDuMois) }
        case .enCours:
            liste(pret: false)
        case .pret:
            liste(pret: true)
        }
    }

    private func liste(pret: Bool) -> some View {
        ScrollViewReader { defilement in
            List {
                ForEach(lundi.saSemaine, id: \.self) { jour in
                    let evenements = modele.journee(jour).tous
                    if pret, evenements.isEmpty {
                        // Une ligne, pas un en-tête seul : la liste ne sait pas aller à une section vide.
                        entete(jour, libre: true).id(jour).listRowBackground(Color.clear)
                    } else {
                        Section {
                            ForEach(evenements) { LigneEvenement(evenement: $0, jour: jour, espaces: espaces, ouvrir: ouvrir) }
                        } header: {
                            entete(jour, libre: false).id(jour)
                        }
                    }
                }
            }
            .listStyle(.insetGrouped)
            .listSectionSpacing(.compact)
            .contentMargins(.horizontal, 16, for: .scrollContent)
            .scrollContentBackground(.hidden)
            .overlay {
                if !pret { ProgressView().accessibilityLabel("Chargement").modifier(ApresUnDelai(millisecondes: 400)) }
            }
            .refreshable { await modele.actualiser() }
            .onAppear {
                if modele.jour.lundi == lundi, modele.jour != lundi { defilement.scrollTo(modele.jour, anchor: sousLeNom) }
            }
            // Un jour touché dans la frise se montre ; glisser d'une semaine à l'autre ne fait pas défiler la liste.
            .onChange(of: modele.jour) { avant, jour in
                guard jour.lundi == lundi, avant.lundi == lundi || jour == Paris.jour(Date()) else { return }
                withAnimation(calme ? nil : .snappy) { defilement.scrollTo(jour, anchor: sousLeNom) }
            }
        }
    }

    /// Un jour vide tient sur cette seule ligne.
    private func entete(_ jour: Jour, libre: Bool) -> some View {
        Button { ouvrirLeJour(jour) } label: {
            HStack {
                Text("\(jour.nomDuJour.capitalized) \(jour.jourEtMois)")
                    .fontWeight(libre ? .regular : .semibold)
                    .foregroundStyle(jour == Paris.jour(Date()) ? AnyShapeStyle(.tint) : AnyShapeStyle(libre ? Jeton.texte2 : Jeton.texte))
                Spacer()
                if libre { Text("Rien").foregroundStyle(Jeton.texte2) }
            }
            .font(.subheadline)
            .frame(minHeight: 44)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .textCase(nil)
        .accessibilityLabel(jour.complet)
        .accessibilityValue(libre ? "aucun événement" : "")
        .accessibilityHint("Ouvre la journée")
        .accessibilityAddTraits(.isHeader)
    }
}

/// Un événement en ligne : la semaine, et la journée en très grand texte.
struct LigneEvenement: View {
    let evenement: Evenement
    let jour: Jour
    let espaces: EspaceActif
    /// Dans la journée seulement, pour VoiceOver.
    var deplacer: ((Creneau) -> Void)?
    let ouvrir: (Evenement) -> Void

    var body: some View {
        Button { ouvrir(evenement) } label: {
            VStack(alignment: .leading, spacing: 4) {
                Text(evenement.subject).font(.headline).foregroundStyle(Jeton.texte)
                Text(evenement.heures(le: jour) ?? "Journée entière").monospacedDigit()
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
        // Les mêmes que dans la grille des heures (`BlocEvenement`).
        .accessibilityActions {
            if let deplacer, let creneau = evenement.creneauDeplacable {
                if let tot = creneau.decale(de: -15) { Button("Un quart d’heure plus tôt") { deplacer(tot) } }
                if let tard = creneau.decale(de: 15) { Button("Un quart d’heure plus tard") { deplacer(tard) } }
            }
        }
    }
}

extension JourneeAgenda {
    /// L'en-tête d'abord, puis par heure de début.
    var tous: [Evenement] { enTete + horaires.map(\.evenement) }
}
