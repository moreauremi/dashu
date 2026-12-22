import SurvolKit
import SwiftUI

/// La question, posée une fois : deux réponses de même poids, avec les mots du serveur.
struct SectionQuestionDemandes: View {
    let question: QuestionDemandes
    let modele: ModeleMessages
    @State private var envoi = false

    var body: some View {
        Section {
            VStack(alignment: .leading, spacing: 12) {
                Text(question.title).font(.headline).foregroundStyle(Jeton.texte).accessibilityAddTraits(.isHeader)
                Text(question.help).font(.subheadline).foregroundStyle(Jeton.texte2)
                bouton(question.yes, true)
                bouton(question.no, false)
            }
            .padding(.vertical, 4)
            .disabled(envoi)
            .listRowBackground(Jeton.carte)
        }
    }

    private func bouton(_ titre: String, _ oui: Bool) -> some View {
        Button {
            envoi = true
            Task {
                await modele.recevoirDesDemandes(oui)
                envoi = false
            }
        } label: {
            Text(titre).frame(maxWidth: .infinity, minHeight: 28)
        }
        // Un style explicite : sinon toute la ligne est un seul bouton.
        .buttonStyle(.bordered)
    }
}

/// Quelqu'un voudrait m'écrire : son nom et son `@nom`, jamais de photo.
struct LigneDemande: View {
    let demande: DemandeRecue
    let modele: ModeleMessages
    let ouvrir: (Int) -> Void
    @State private var enCours = false
    @State private var aSignaler: CibleSignalement?
    @State private var bloque = false

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .top, spacing: 12) {
                PastillePersonne(initiales: demande.from.initials, couleur: demande.from.color)
                VStack(alignment: .leading, spacing: 2) {
                    Text(demande.from.name).font(.headline).foregroundStyle(Jeton.texte)
                    Text("@\(demande.username) voudrait t’écrire").font(.subheadline).foregroundStyle(Jeton.texte2)
                }
                // Dans une ligne de liste, le texte se coupait à « v… » au lieu de passer à la ligne.
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel("\(demande.from.name), @\(demande.username), voudrait t’écrire")
                if !modele.motifs.isEmpty { autres }
            }
            if !modele.espaces.lectureSeule {
                ViewThatFits(in: .horizontal) {
                    HStack { boutons }
                    VStack(alignment: .leading) { boutons }
                }
            }
        }
        .padding(.vertical, 4)
        .disabled(enCours)
        .listRowBackground(Jeton.carte)
        .sheet(item: $aSignaler) { FeuilleSignalement(cible: $0, messages: modele) }
        .sheet(isPresented: $bloque) { FeuilleBlocage(compte: demande.from.id, nom: demande.from.name, messages: modele) {} }
    }

    private var autres: some View {
        Menu {
            Button("Signaler", systemImage: "flag") { aSignaler = CibleSignalement(.person, demande.from.id) }
            Button("Bloquer", systemImage: "hand.raised") { bloque = true }
        } label: {
            Image(systemName: "ellipsis").foregroundStyle(Jeton.texte2).frame(minWidth: 44, minHeight: 44).contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel("Signaler ou bloquer \(demande.from.name)")
    }

    @ViewBuilder
    private var boutons: some View {
        Button("Accepter") { repondre(true) }
            .buttonStyle(.borderedProminent)
            .foregroundStyle(Jeton.accentTexte)
            .accessibilityLabel("Accepter la demande de \(demande.from.name)")
        Button("Refuser") { repondre(false) }
            .buttonStyle(.bordered)
            .accessibilityLabel("Refuser la demande de \(demande.from.name)")
    }

    private func repondre(_ accepter: Bool) {
        enCours = true
        Task {
            if let conversation = await modele.repondre(a: demande, accepter: accepter) { ouvrir(conversation) }
            enCours = false
        }
    }
}
