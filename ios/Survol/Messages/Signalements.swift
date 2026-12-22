import SurvolKit
import SwiftUI

/// Signaler une personne, un message ou une conversation. Le premier envoi peut revenir sans rien enregistrer : c'est alors
/// l'école qui lirait, et la personne doit d'abord lire pourquoi, puis cocher son accord.
struct FeuilleSignalement: View {
    let messages: ModeleMessages

    @State private var formulaire: FormulaireSignalement
    @State private var envoi = false
    /// Une panne ou un refus sans texte du serveur.
    @State private var erreur: String?
    @Environment(\.dismiss) private var fermer

    init(cible: CibleSignalement, messages: ModeleMessages) {
        self.messages = messages
        _formulaire = State(initialValue: FormulaireSignalement(cible))
    }

    private var accordDemande: AccordEcole? { formulaire.refus?.school_reads }

    var body: some View {
        NavigationStack {
            Form {
                Group {
                    Section {
                        Text("**Danger immédiat ?** Appelle le [17](tel:17) ou le [112](tel:112). Harcèlement en ligne : le [3018](tel:3018), gratuit et confidentiel.")
                    }
                    Section {
                        Picker("Motif", selection: $formulaire.motif) {
                            Text("Choisir…").tag("")
                            ForEach(messages.motifs) { Text($0.label).tag($0.id) }
                        }
                        TextField("Ce qui se passe (facultatif)", text: $formulaire.texte, axis: .vertical).lineLimit(3...10)
                    } footer: {
                        Text(quiLit).foregroundStyle(Jeton.texte2)
                    }
                    Section {
                        // Juste au-dessus de la case : on ne la coche pas sans avoir le texte sous les yeux.
                        if let accordDemande {
                            Text(accordDemande.title).font(.headline)
                            ForEach(accordDemande.paragraphs, id: \.self) { Text($0) }
                            if let refus = formulaire.refus?.error { Text(refus).foregroundStyle(Jeton.danger) }
                            Toggle(accordDemande.agree, isOn: $formulaire.accord)
                        } else if messages.espaces.moi?.ecole != nil {
                            Toggle("Prévenir aussi mon école : elle verra la date et le motif, sans aucun nom ni extrait", isOn: $formulaire.prevenirLEcole)
                        }
                    } footer: {
                        if let texte = erreur ?? (accordDemande == nil ? formulaire.refus?.error : nil) {
                            Text(texte).foregroundStyle(Jeton.danger)
                        }
                    }
                }
                .listRowBackground(Jeton.carteFeuille)
            }
            .disabled(envoi)
            .fondDeFeuille()
            .navigationTitle("Signaler")
            .navigationBarTitleDisplayMode(.inline)
            .hautDePage()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(role: .close) { fermer() }.tint(Jeton.texte)
                }
                ToolbarItem(placement: .confirmationAction) {
                    if envoi {
                        ProgressView().accessibilityLabel("Envoi en cours")
                    } else {
                        Button("Envoyer", action: envoyer).buttonStyle(.plein).disabled(!formulaire.pret)
                    }
                }
            }
        }
        .interactiveDismissDisabled(envoi || !formulaire.texte.isEmpty)
        // Les numéros s'ouvrent dans Téléphone : ces liens sont à nous, pas ceux d'un message.
        .environment(\.openURL, OpenURLAction { _ in .systemAction })
    }

    private var quiLit: String {
        let secret = "Survol ne dit pas à la personne concernée qui a signalé."
        guard accordDemande == nil else { return secret }
        let copie = switch formulaire.cible.genre {
        case .message: " Une copie de ce message et de ceux qui l’entourent (3 avant, 2 après) part avec ton signalement. Le reste de la conversation n’est pas ouvert."
        case .conversation: " Une copie des 10 derniers messages part avec ton signalement. Le reste de la conversation n’est pas ouvert."
        case .person: ""
        }
        return "Ton signalement est lu par l’administrateur de Survol. \(secret)\(copie)"
    }

    private func envoyer() {
        guard formulaire.pret, !envoi else { return }
        envoi = true
        erreur = nil
        Task {
            do {
                try await messages.session.client.signaler(formulaire)
                messages.avis = Avis(texte: "Signalement reçu. Tu peux le suivre dans Messages, « Signalements et blocages ».")
                fermer()
            } catch let refus as RefusSignalement {
                formulaire.recevoir(refus)
                AccessibilityNotification.Announcement(refus.school_reads?.title ?? refus.error).post()
            } catch {
                messages.session.noter(error)
                erreur = (error as? ErreurSurvol)?.phrase ?? "Ça n’a pas marché. Réessaie."
            }
            envoi = false
        }
    }
}

/// Ce que bloquer va changer, demandé au serveur à l'instant, avant de confirmer.
struct FeuilleBlocage: View {
    let compte: Int
    let nom: String
    let messages: ModeleMessages
    let fait: () -> Void

    @State private var avenir: BlocageAVenir?
    @State private var envoi = false
    @State private var erreur: String?
    @Environment(\.dismiss) private var fermer

    var body: some View {
        NavigationStack {
            List {
                Section {
                    if let espaces = avenir?.spaces {
                        Text("Vous ne pourrez plus vous inviter dans vos espaces, dans les deux sens.")
                        Text(messages.espaces.moi?.ecole == nil
                            ? "Vous disparaissez l’un pour l’autre des recherches."
                            : "Vous disparaissez l’un pour l’autre de l’annuaire et des recherches.")
                        if !espaces.mine.isEmpty {
                            Text("Cette personne sort de tes espaces : \(noms(espaces.mine)). Ce qu’elle y a créé reste.")
                        }
                        if !espaces.theirs.isEmpty {
                            Text("Tu sors de ses espaces : \(noms(espaces.theirs)). Ce que tu y as créé y reste : copie d’abord ce dont tu as besoin.")
                        }
                        if !espaces.unchanged.isEmpty {
                            Text("Vous restez ensemble dans les espaces d’autres personnes : \(noms(espaces.unchanged)). Tu peux les quitter depuis le site.")
                        }
                        Text("Votre conversation à deux s’arrête : plus aucun message, dans les deux sens. Les anciens restent lisibles.")
                        Text("Dans un groupe où vous êtes déjà tous les deux, rien ne change : tu peux le quitter. Ses messages ne te sont plus notifiés.")
                    } else if erreur == nil {
                        ProgressView().frame(maxWidth: .infinity).accessibilityLabel("Chargement")
                    }
                } footer: {
                    if let erreur {
                        Text(erreur).foregroundStyle(Jeton.danger)
                    } else {
                        Text("Cette personne n’est pas prévenue. Tu peux la débloquer quand tu veux ; les espaces quittés ne reviennent pas seuls.").foregroundStyle(Jeton.texte2)
                    }
                }
                .listRowBackground(Jeton.carteFeuille)
                Section {
                    Button("Bloquer", role: .destructive, action: bloquer)
                        .foregroundStyle(Jeton.danger)
                        .disabled(avenir == nil || envoi)
                }
                .listRowBackground(Jeton.carteFeuille)
            }
            .fondDeFeuille()
            .navigationTitle("Bloquer \(nom) ?")
            .navigationBarTitleDisplayMode(.inline)
            .hautDePage()
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(role: .close) { fermer() }.tint(Jeton.texte)
                }
            }
        }
        .interactiveDismissDisabled(envoi)
        .task { await charger() }
    }

    private func noms(_ espaces: [String]) -> String { espaces.joined(separator: ", ") }

    private func charger() async {
        do {
            var dernier: Lu<BlocageAVenir>?
            let flux: AsyncThrowingStream<Lu<BlocageAVenir>, Error> = messages.session.client.lire("/blocks/\(compte)", [:])
            for try await lu in flux { dernier = lu }
            // Une vieille copie ne dit pas ce qui va se passer.
            guard let dernier, !dernier.horsLigne else { throw ErreurSurvol.horsLigne }
            avenir = dernier.valeur
        } catch is CancellationError {
            return
        } catch {
            dire(error)
        }
    }

    private func bloquer() {
        envoi = true
        erreur = nil
        Task {
            do {
                let _: Vide = try await messages.session.client.ecrire(.put, "/blocks/\(compte)", Vide())
                messages.relireLaListe()
                fait()
                fermer()
            } catch {
                dire(error)
            }
            envoi = false
        }
    }

    private func dire(_ erreur: any Error) {
        messages.session.noter(erreur)
        self.erreur = (erreur as? ErreurSurvol)?.phrase ?? "Ça n’a pas marché. Réessaie."
    }
}

/// Mes signalements et leur état, et les personnes que j'ai bloquées.
struct EcranSignalements: View {
    let messages: ModeleMessages

    @State private var suivis: [SuiviSignalement]?
    @State private var bloques: [PersonneBloquee]?
    @State private var erreur: String?

    var body: some View {
        List {
            Group {
                Section(entete: "Tes signalements") {
                    if let suivis {
                        if suivis.isEmpty { Text("Aucun signalement.").foregroundStyle(Jeton.texte2) }
                        ForEach(suivis) { suivi in
                            VStack(alignment: .leading, spacing: 2) {
                                Text(suivi.target).foregroundStyle(Jeton.texte)
                                Text("\(suivi.reason), \(suivi.date)").font(.subheadline).foregroundStyle(Jeton.texte2)
                                Text(suivi.status).font(.subheadline).foregroundStyle(Jeton.texte2)
                            }
                            .accessibilityElement(children: .combine)
                        }
                    }
                }
                Section(entete: "Personnes bloquées") {
                    if let bloques {
                        if bloques.isEmpty { Text("Personne.").foregroundStyle(Jeton.texte2) }
                        ForEach(bloques) { personne in
                            HStack {
                                Text(personne.name).foregroundStyle(Jeton.texte)
                                Spacer()
                                Button("Débloquer") { Task { await debloquer(personne) } }
                                    .buttonStyle(.bordered)
                                    .accessibilityLabel("Débloquer \(personne.name)")
                            }
                        }
                    }
                }
            }
            .listRowBackground(Jeton.carte)
            if let erreur { Text(erreur).font(.footnote).foregroundStyle(Jeton.danger).listRowBackground(Color.clear) }
        }
        .accessibilityIdentifier("ecran-signalements")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .navigationTitle("Signalements et blocages")
        .navigationBarTitleDisplayMode(.inline)
        .hautDePage()
        .task(id: messages.session.reveils) { await charger() }
        .refreshable { await charger() }
    }

    private func charger() async {
        do {
            let client = messages.session.client
            let fluxSuivis: AsyncThrowingStream<Lu<[SuiviSignalement]>, Error> = client.lire("/reports", [:])
            for try await lu in fluxSuivis { suivis = lu.valeur }
            let fluxBloques: AsyncThrowingStream<Lu<[PersonneBloquee]>, Error> = client.lire("/blocks", [:])
            for try await lu in fluxBloques { bloques = lu.valeur }
            erreur = nil
        } catch is CancellationError {
            return
        } catch {
            messages.session.noter(error)
            erreur = (error as? ErreurSurvol)?.phrase ?? "Ça n’a pas marché. Réessaie."
        }
    }

    private func debloquer(_ personne: PersonneBloquee) async {
        await messages.tenter { try await $0.supprimer("/blocks/\(personne.id)") }
        await charger()
    }
}
