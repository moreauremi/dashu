import SurvolKit
import SwiftUI

/// Ce qui se règle dans l'écran Compte : qui on est, ce que les autres voient, et ce qui protège le compte.
struct SectionsCompte: View {
    let session: Session
    let espaces: EspaceActif
    let reglages: ModeleReglages
    /// À brancher sur le cache de la photo du compte.
    let photoChangee: @MainActor (Data?) async -> Void

    @State private var modele: ModeleCompte
    @State private var identite = false
    @State private var nomUtilisateur = false
    @State private var motDePasse = false

    init(session: Session, espaces: EspaceActif, reglages: ModeleReglages, photoChangee: @escaping @MainActor (Data?) async -> Void = { _ in }) {
        self.session = session
        self.espaces = espaces
        self.reglages = reglages
        self.photoChangee = photoChangee
        _modele = State(initialValue: ModeleCompte(session: session))
    }

    var body: some View {
        Section {
            // Le serveur refuse ces deux réglages en lecture seule ; les suivants restent ouverts.
            LignePhoto(modele: modele, reglages: reglages, photoChangee: photoChangee)
                .disabled(!reglages.peutEcrire)
                // Sur une ligne toujours là : posé sur la section, il partirait pour chaque ligne.
                .onAppear { modele.amorcer() }
                .task { await modele.charger() }
                .task(id: espaces.messagerie) { if espaces.messagerie { await modele.chargerLAccord() } }
            ligne("Prénom et nom", valeur: nomComplet) { identite = true }
                .disabled(!reglages.peutEcrire || reglages.reglages == nil)
                .sheet(isPresented: $identite) { FeuilleIdentite(modele: modele, reglages: reglages, espaces: espaces) }
            if let compte = modele.compte {
                ligne("Nom d’utilisateur", valeur: compte.nom_utilisateur.map { "@\($0)" } ?? "À choisir") { nomUtilisateur = true }
                    .sheet(isPresented: $nomUtilisateur) { FeuilleNomUtilisateur(modele: modele) }
            }
            if let email = espaces.moi?.email { LabeledContent("Adresse e-mail") { Text(email).foregroundStyle(Jeton.texte2) } }
        } footer: {
            Text("L’adresse e-mail ne se change pas.").foregroundStyle(Jeton.texte2)
        }

        if let compte = modele.compte {
            visibilite(compte)
        } else if let echec = modele.echec {
            Section {
                Text(echec).foregroundStyle(Jeton.texte)
                Button("Réessayer") { Task { await modele.charger() } }
            }
        }

        if let accord = modele.accord { SectionAccordMessagerie(accord: accord, modele: modele, espaces: espaces) }

        Section(entete: "Sécurité") {
            if modele.titulaire?.a_mot_de_passe == true {
                ligne("Changer le mot de passe", valeur: nil) { motDePasse = true }
                    .sheet(isPresented: $motDePasse) {
                        FeuilleMotDePasse(session: session, modele: modele, email: espaces.moi?.email ?? "")
                    }
            }
            NavigationLink("Appareils connectés", value: DestinationReglages.appareils)
        }
    }

    private var nomComplet: String? {
        guard let r = reglages.reglages else { return nil }
        let nom = [r.first_name, r.last_name].filter { !$0.isEmpty }.joined(separator: " ")
        return nom.isEmpty ? "À remplir" : nom
    }

    private func ligne(_ titre: String, valeur: String?, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            LabeledContent {
                if let valeur { Text(valeur).foregroundStyle(Jeton.texte2) }
            } label: {
                Text(titre).foregroundStyle(Jeton.texte)
            }
            .contentShape(Rectangle())
        }
    }

    // MARK: Ce que les autres voient

    @ViewBuilder
    private func visibilite(_ compte: CompteSurvol) -> some View {
        let v = compte.visibilite
        // Sans nom d'utilisateur, il n'y a rien à trouver : le site cache aussi cette ligne.
        let trouvable = compte.nom_utilisateur == nil ? nil : v.trouvable
        if trouvable != nil || v.photo_annuaire != nil || v.messages_lus != nil {
            Section {
                if let trouvable {
                    interrupteur(espaces.moi?.ecole == nil ? "Me trouver par mon nom d’utilisateur" : "Me montrer dans l’annuaire de mon école", "trouvable", trouvable)
                }
                if let photo = v.photo_annuaire { interrupteur("Montrer ma photo dans l’annuaire", "photo_annuaire", photo) }
                if let lus = v.messages_lus { interrupteur("Montrer quand j’ai lu un message", "messages_lus", lus) }
            } header: {
                EnTete(titre: "Visibilité")
            } footer: {
                if v.messages_lus != nil {
                    Text("Sans « lu », tu ne vois plus non plus si les autres ont lu tes messages.").foregroundStyle(Jeton.texte2)
                }
            }
        }
    }

    private func interrupteur(_ titre: String, _ champ: String, _ valeur: Bool) -> some View {
        Toggle(titre, isOn: Binding(
            get: { modele.voulus[champ] ?? valeur },
            set: { oui in
                // Tout de suite, sans attendre la tâche : l'interrupteur ne revient pas en arrière sous le doigt.
                modele.voulus[champ] = oui
                Task { if let refus = await modele.montrer(champ, oui) { reglages.avis = Avis(texte: refus, sorte: .echec) } }
            }
        ))
        .disabled(!modele.voulus.isEmpty)
    }
}
