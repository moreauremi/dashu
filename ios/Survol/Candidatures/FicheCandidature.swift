import SurvolKit
import SwiftUI

/// Une candidature en entier. L'étape se change ici ; le reste, avec « Modifier ».
struct FicheCandidature: View {
    let candidature: Candidature
    @Bindable var modele: ModeleCandidatures
    let session: Session
    let lectureSeule: Bool

    @State private var modification = false
    @State private var aSupprimer: Candidature?
    @Environment(\.dismiss) private var fermer
    @Environment(\.dynamicTypeSize) private var tailleDuTexte

    var body: some View {
        List {
            offre
            suivi
            if !candidature.contact_name.isEmpty || !candidature.contact_email.isEmpty { contact }
            if !candidature.note.isEmpty {
                Section(entete: "Note") { Text(candidature.note).foregroundStyle(Jeton.texte).textSelection(.enabled) }
            }
            Section {
                LigneExterne(
                    titre: "Fichiers, relance et agenda",
                    symbole: "paperclip",
                    detail: "Sur le site : joindre un CV, créer la tâche de relance ou l’événement d’entretien.",
                    adresse: PagesDuSite.url("/candidatures/\(candidature.id)", serveur: session.serveur)
                )
            }
            if !lectureSeule {
                Section { Button("Supprimer la candidature", role: .destructive) { aSupprimer = candidature }.foregroundStyle(Jeton.danger) }
            }
        }
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .navigationTitle("Candidature")
        .navigationBarTitleDisplayMode(.inline)
        .hautDePage()
        .toolbar {
            if !lectureSeule {
                ToolbarItem(placement: .primaryAction) { Button("Modifier") { modification = true } }
            }
        }
        .overlay(alignment: .bottom) { VueAvis(avis: $modele.avis) }
        .sheet(isPresented: $modification) {
            FormulaireCandidature(modele: modele, session: session, candidature: candidature)
        }
        .confirmerSuppression($aSupprimer) {
            fermer()
            modele.supprimer($0.id)
        }
    }

    private var offre: some View {
        Section {
            VStack(alignment: .leading, spacing: 4) {
                Text(candidature.organization).font(.title2.bold()).foregroundStyle(Jeton.texte)
                if !candidature.position.isEmpty { Text(candidature.position).foregroundStyle(Jeton.texte2) }
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            if let adresse = candidature.offre {
                LigneExterne(titre: "Ouvrir l’offre", detail: adresse.host(), adresse: adresse)
            }
        } footer: {
            if let jours = candidature.days_without_answer {
                Label("Sans réponse depuis \(jours) jours : une relance est à faire.", systemImage: "exclamationmark.triangle")
                    .foregroundStyle(Jeton.texte)
            }
        }
    }

    private var suivi: some View {
        Section(entete: "Suivi") {
            etape.disabled(lectureSeule)
            date("Envoyée", candidature.sent_on)
            date("Relancée", candidature.follow_up_on)
            date("Entretien", candidature.interview_on, candidature.interview_at)
            date("Réponse", candidature.answered_on)
        }
    }

    /// Les quatre étapes sous les yeux, comme en haut de la liste ; un menu en très grand texte.
    @ViewBuilder
    private var etape: some View {
        let choix = Picker("Étape", selection: Binding(
            get: { candidature.stage },
            set: { modele.changerEtape(candidature.id, vers: $0) }
        )) {
            ForEach(EtapeCandidature.allCases, id: \.self) { Text($0.titre) }
        }
        if tailleDuTexte.isAccessibilitySize {
            choix.pickerStyle(.menu)
        } else {
            choix.pickerStyle(.segmented)
        }
    }

    @ViewBuilder
    private func date(_ titre: String, _ jour: Jour?, _ heure: Heure? = nil) -> some View {
        if let jour {
            LabeledContent(titre) {
                Text(jour.relatif(a: Paris.jour(Date())) + (heure.map { " à \($0)" } ?? "")).foregroundStyle(Jeton.texte2)
            }
        }
    }

    private var contact: some View {
        Section {
            if !candidature.contact_name.isEmpty { Text(candidature.contact_name).foregroundStyle(Jeton.texte) }
            if let adresse = candidature.courrier {
                LigneExterne(titre: candidature.contact_email, symbole: "envelope", adresse: adresse, ouvre: "Mail")
            }
        } header: {
            EnTete(titre: "Contact")
        } footer: {
            Text("Visible de toi seul, effacé avec la candidature.").foregroundStyle(Jeton.texte2)
        }
    }
}
