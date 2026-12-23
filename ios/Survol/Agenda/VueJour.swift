import SurvolKit
import SwiftUI

/// Une journée : la frise de la semaine, l'en-tête, puis les heures. On passe d'un jour à l'autre en glissant.
struct VueJour: View {
    let modele: ModeleAgenda
    let espaces: EspaceActif
    let espaceDeNoms: Namespace.ID
    /// L'heure touchée, au jour montré : un événement s'y crée.
    let ebauche: Heure?
    /// Absent en lecture seule.
    let creer: ((Heure) -> Void)?
    let ouvrir: (Evenement) -> Void

    /// Deux ans de part et d'autre d'aujourd'hui.
    private static let etendue = 760
    @State private var repere = Paris.jour(Date())
    @State private var pincement = false

    var body: some View {
        VStack(spacing: 0) {
            FriseDesSemaines(modele: modele, repere: repere, semaines: Self.etendue / 7)
            Divider()
            ScrollView(.horizontal) {
                LazyHStack(spacing: 0) {
                    ForEach(-Self.etendue...Self.etendue, id: \.self) { rang in
                        let jour = repere.ajouter(jours: rang)
                        PageDuJour(
                            jour: jour, modele: modele, espaces: espaces, espaceDeNoms: espaceDeNoms,
                            ebauche: jour == modele.jour ? ebauche : nil, creer: creer, ouvrir: ouvrir, pincement: $pincement
                        )
                        .containerRelativeFrame(.horizontal)
                    }
                }
                .scrollTargetLayout()
            }
            .scrollIndicators(.hidden)
            .scrollTargetBehavior(.paging)
            .scrollDisabled(pincement)
            .scrollPosition(id: Binding(
                get: { repere.jours(jusqua: modele.jour) },
                set: { rang in
                    guard let rang, rang != repere.jours(jusqua: modele.jour) else { return }
                    // La page suit déjà le doigt ; l'animation est pour la frise, qui passe à la semaine voisine.
                    withAnimation(.snappy) { modele.allerA(repere.ajouter(jours: rang)) }
                }
            ))
            // iPhone Duo : la page voisine dépassait sous l'heure et la barre d'onglets.
            .clipped()
            .accessibilityIdentifier("ecran-agenda")
        }
        // L'en-tête et la frise ne font qu'un : pas de voile du système entre les deux.
        .scrollEdgeEffectHidden(true, for: .top)
        .bandeauHorsLigne(modele.horsLigne)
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
        .clipped()
        .padding(.bottom, 6)
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
    }

    private var semaine: Int { repere.lundi.jours(jusqua: modele.jour.lundi) / 7 }

    private func jourDeLaFrise(_ jour: Jour) -> some View {
        let journee = modele.journee(jour)
        let nombre = journee.enTete.count + journee.horaires.count
        return Button {
            modele.glisserVers(jour)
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
    let ebauche: Heure?
    let creer: ((Heure) -> Void)?
    let ouvrir: (Evenement) -> Void
    @Binding var pincement: Bool

    @State private var aSupprimer: Evenement?
    @Environment(\.dynamicTypeSize) private var tailleDuTexte

    var body: some View {
        contenu.confirmerSuppression($aSupprimer) { evenement in
            if let id = evenement.event { modele.supprimer(id) }
        }
    }

    @ViewBuilder
    private var contenu: some View {
        let journee = modele.journee(jour)
        switch modele.chargement(du: jour) {
        case .echec(let erreur):
            EchecDEcran(titre: "L’agenda ne s’affiche pas", erreur: erreur, phrase: erreur.phrase) { await modele.charger(jour.premierDuMois) }
        case .enCours, .pret:
            if tailleDuTexte.isAccessibilitySize {
                liste(journee)
            } else {
                VStack(spacing: 0) {
                    entete(journee)
                    GrilleDesHeures(
                        journee: journee, espaces: espaces, espaceDeNoms: espaceDeNoms, ebauche: ebauche, creer: creer,
                        ouvrir: ouvrir, supprimer: { aSupprimer = $0 }, deplacer: { modele.deplacer($0, a: $1) },
                        pincement: $pincement
                    )
                    .refreshable { await modele.actualiser() }
                }
            }
        }
    }

    /// Au-dessus des heures, en place quand elles défilent : l'en-tête du jour, ou un mot si le jour est vide.
    @ViewBuilder
    private func entete(_ journee: JourneeAgenda) -> some View {
        if journee.enTete.isEmpty, journee.horaires.isEmpty {
            Group {
                if modele.chargement(du: jour) == .pret {
                    Text("Journée libre")
                } else {
                    ProgressView().controlSize(.small).accessibilityLabel("Chargement").modifier(ApresUnDelai(millisecondes: 400))
                }
            }
            .font(.subheadline)
            .foregroundStyle(Jeton.texte2)
            .padding(.vertical, 8)
        } else if !journee.enTete.isEmpty {
            EnTeteDuJour(
                jour: jour, evenements: journee.enTete, espaces: espaces, espaceDeNoms: espaceDeNoms,
                ouvrir: ouvrir, supprimer: { aSupprimer = $0 }
            )
        }
    }

    /// En très grand texte, une grille d'heures ne se lit plus : la journée devient une liste.
    private func liste(_ journee: JourneeAgenda) -> some View {
        List(journee.enTete + journee.horaires.map(\.evenement)) { evenement in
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
        }
        .listStyle(.insetGrouped)
        .contentMargins(.horizontal, 16, for: .scrollContent)
        .scrollContentBackground(.hidden)
        .overlay {
            if journee.enTete.isEmpty, journee.horaires.isEmpty {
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

/// La journée entière et les événements longs, une ligne chacun. Trois au plus, puis « et 2 autres » : les heures
/// gardent la place.
private struct EnTeteDuJour: View {
    let jour: Jour
    let evenements: [Evenement]
    let espaces: EspaceActif
    let espaceDeNoms: Namespace.ID
    let ouvrir: (Evenement) -> Void
    let supprimer: (Evenement) -> Void

    @State private var tout = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(tout ? evenements : Array(evenements.prefix(3))) { evenement in
                BlocEvenement(evenement: evenement, espaces: espaces, compact: true, heures: evenement.heures(le: jour)) {
                    ouvrir(evenement)
                } supprimer: {
                    supprimer(evenement)
                }
                    .frame(height: 44)
                    .matchedTransitionSource(id: evenement.id, in: espaceDeNoms)
            }
            if evenements.count > 3 {
                Button(tout ? "Réduire" : evenements.count == 4 ? "et 1 autre" : "et \(evenements.count - 3) autres") { withAnimation(.snappy) { tout.toggle() } }
                    .font(.footnote.weight(.semibold))
                    .frame(minHeight: 44)
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal)
        .padding(.vertical, 6)
    }
}
