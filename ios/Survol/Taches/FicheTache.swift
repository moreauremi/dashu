import SurvolKit
import SwiftUI

/// Tout ce que porte une tâche. Chaque choix s'enregistre aussitôt ; les textes, quand on quitte le champ.
struct FicheTache: View {
    let tache: Tache
    let modele: ModeleTaches
    let espaces: EspaceActif
    let supprimer: () -> Void

    @State private var titre: String
    @State private var note: String
    @State private var nouvelleSousTache = ""
    @FocusState private var champ: Champ?
    @Environment(\.scenePhase) private var phase

    private enum Champ: Hashable { case titre, note, sousTache }

    init(tache: Tache, modele: ModeleTaches, espaces: EspaceActif, supprimer: @escaping () -> Void) {
        self.tache = tache
        self.modele = modele
        self.espaces = espaces
        self.supprimer = supprimer
        _titre = State(initialValue: tache.title)
        _note = State(initialValue: tache.note)
    }

    var body: some View {
        Form {
            Section {
                TextField("Titre", text: $titre, axis: .vertical)
                    .font(.title3.weight(.semibold))
                    .focused($champ, equals: .titre)
                    .submitLabel(.done)
                    .onChange(of: titre) { _, saisi in
                        // Un titre tient sur une ligne : Retour termine la saisie.
                        guard saisi.contains(where: \.isNewline) else { return }
                        titre = saisi.split(whereSeparator: \.isNewline).joined(separator: " ")
                        champ = nil
                    }
                Picker("État", selection: Binding(
                    get: { tache.status },
                    set: { modele.deplacer(tache.id, vers: $0) }
                )) {
                    ForEach(StatutTache.allCases, id: \.self) { Text($0.titre) }
                }
            }
            SectionEcheance(echeance: Binding(
                get: { Echeance(jour: tache.due_date, heure: tache.due_time) },
                set: { enregistrer($0) }
            ))
            Section {
                ChoixPriorite(priorite: Binding(
                    get: { tache.priority },
                    set: { valeur in modele.modifier(tache.id, ModifTache(priority: valeur)) { $0.priority = valeur } }
                ))
                repetition
                ChoixDeLEspace(espaces: espaces, slug: Binding(
                    get: { tache.space },
                    set: { valeur in modele.modifier(tache.id, ModifTache(space: valeur)) { $0.space = valeur } }
                ))
            }
            if tache.id > 0 {
                sousTaches
            } else {
                Section("Sous-tâches") {
                    Text("Tu pourras en ajouter dès que la tâche sera arrivée sur Survol.").foregroundStyle(Jeton.texte2)
                }
            }
            Section("Note") {
                TextField("Ajouter une note", text: $note, axis: .vertical)
                    .lineLimit(4...)
                    .focused($champ, equals: .note)
            }
            if !espaces.lectureSeule {
                Section { Button("Supprimer la tâche", role: .destructive, action: supprimer) }
            }
        }
        .disabled(espaces.lectureSeule)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .scrollDismissesKeyboard(.interactively)
        .navigationTitle("Tâche")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if champ != nil {
                ToolbarItem(placement: .confirmationAction) { Button("OK") { champ = nil }.buttonStyle(.plein) }
            }
        }
        .onChange(of: champ) { avant, _ in
            if avant == .titre || avant == .note { enregistrerTextes() }
        }
        // Le serveur a changé le texte pendant qu'on ne l'écrivait pas.
        .onChange(of: tache.title) { _, valeur in if champ != .titre { titre = valeur } }
        .onChange(of: tache.note) { _, valeur in if champ != .note { note = valeur } }
        .onChange(of: phase) { _, phase in if phase != .active { enregistrerTextes() } }
        .onDisappear(perform: enregistrerTextes)
    }

    // MARK: Répétition

    @ViewBuilder
    private var repetition: some View {
        let actuelle = Repetition(regle: tache.repeat)
        Picker("Répéter", selection: Binding(
            get: { actuelle.genre },
            set: { repeter(Repetition($0, depuis: tache.due_date ?? Paris.jour(Date()))) }
        )) {
            ForEach(Repetition.Genre.allCases, id: \.self) { Text($0.titre) }
        }
        if case .semaine(let jours) = actuelle {
            NavigationLink {
                JoursDeRepetition(jours: jours) { repeter(.semaine($0)) }
            } label: {
                LabeledContent("Jours", value: actuelle.texte)
            }
        }
    }

    private func repeter(_ choix: Repetition) {
        guard choix != Repetition(regle: tache.repeat) else { return }
        modele.modifier(tache.id, ModifTache(repeat: choix.regle)) {
            $0.repeat = choix.regle.isEmpty ? nil : choix.regle
        }
    }

    // MARK: Sous-tâches

    private var sousTaches: some View {
        Section {
            ForEach(tache.items) { item in
                LigneSousTache(item: item, modele: modele, tache: tache.id, lectureSeule: espaces.lectureSeule)
            }
            .onDelete(perform: espaces.lectureSeule ? nil : { rangs in
                for rang in rangs { modele.retirer(tache.items[rang].id, de: tache.id) }
            })
            if !espaces.lectureSeule, tache.items.count < 50 {
                TextField("Ajouter une sous-tâche", text: $nouvelleSousTache)
                    .focused($champ, equals: .sousTache)
                    .submitLabel(.next)
                    .onSubmit(ajouterSousTache)
            }
        } header: {
            HStack {
                Text("Sous-tâches")
                Spacer()
                if !tache.items.isEmpty {
                    Text("\(tache.items.count { $0.done })/\(tache.items.count)").monospacedDigit().contentTransition(.numericText())
                }
            }
        }
    }

    private func ajouterSousTache() {
        let titre = nouvelleSousTache.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !titre.isEmpty else { return }
        nouvelleSousTache = ""
        modele.ajouterSousTache(titre, a: tache.id)
        champ = .sousTache
    }

    // MARK: Enregistrer

    private func enregistrer(_ echeance: Echeance) {
        let modif = if let jour = echeance.jour {
            ModifTache(due_date: .valeur(jour), due_time: echeance.heure?.description ?? "")
        } else {
            ModifTache(due_date: .nul)
        }
        modele.modifier(tache.id, modif) {
            $0.due_date = echeance.jour
            $0.due_time = echeance.jour == nil ? nil : echeance.heure
        }
    }

    private func enregistrerTextes() {
        guard !espaces.lectureSeule, let actuelle = modele.tache(tache.id) else { return }
        let titre = titre.trimmingCharacters(in: .whitespacesAndNewlines)
        let note = note.trimmingCharacters(in: .whitespacesAndNewlines)
        if titre.isEmpty { self.titre = actuelle.title }
        let nouveauTitre = titre.isEmpty || titre == actuelle.title ? nil : titre
        let nouvelleNote = note == actuelle.note ? nil : note
        guard nouveauTitre != nil || nouvelleNote != nil else { return }
        modele.modifier(tache.id, ModifTache(title: nouveauTitre, note: nouvelleNote)) {
            if let nouveauTitre { $0.title = nouveauTitre }
            if let nouvelleNote { $0.note = nouvelleNote }
        }
    }
}

/// Une sous-tâche : cocher, ou toucher son titre pour le corriger.
private struct LigneSousTache: View {
    let item: SousTache
    let modele: ModeleTaches
    let tache: Int
    let lectureSeule: Bool

    @State private var titre: String
    @FocusState private var saisie: Bool

    init(item: SousTache, modele: ModeleTaches, tache: Int, lectureSeule: Bool) {
        self.item = item
        self.modele = modele
        self.tache = tache
        self.lectureSeule = lectureSeule
        _titre = State(initialValue: item.title)
    }

    var body: some View {
        HStack(spacing: 4) {
            CaseACocher(
                cochee: item.done,
                action: lectureSeule ? nil : { modele.cocher(item.id, de: tache, !item.done) }
            )
            .accessibilityLabel(item.done ? "Décocher \(item.title)" : "Cocher \(item.title)")
            TextField("Sous-tâche", text: $titre)
                .strikethrough(item.done)
                .foregroundStyle(item.done ? Jeton.texte2 : Jeton.texte)
                .focused($saisie)
                .submitLabel(.done)
        }
        .onChange(of: saisie) { _, saisie in if !saisie { enregistrer() } }
        .onChange(of: item.title) { _, valeur in if !saisie { titre = valeur } }
    }

    private func enregistrer() {
        let propre = titre.trimmingCharacters(in: .whitespacesAndNewlines)
        if propre.isEmpty {
            titre = item.title
        } else if propre != item.title {
            modele.renommer(item.id, de: tache, propre)
        }
    }
}

/// Les jours d'une répétition hebdomadaire : un au moins.
private struct JoursDeRepetition: View {
    @State private var jours: Set<Int>
    private let choisir: (Set<Int>) -> Void

    init(jours: Set<Int>, choisir: @escaping (Set<Int>) -> Void) {
        _jours = State(initialValue: jours)
        self.choisir = choisir
    }

    var body: some View {
        List(1..<8, id: \.self) { jour in
            Button {
                if jours.contains(jour) {
                    guard jours.count > 1 else { return }
                    jours.remove(jour)
                } else {
                    jours.insert(jour)
                }
                choisir(jours)
            } label: {
                HStack {
                    Text(Jour.nom(iso: jour).capitalized).foregroundStyle(Jeton.texte)
                    Spacer()
                    if jours.contains(jour) {
                        Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(.tint)
                    }
                }
            }
            .accessibilityAddTraits(jours.contains(jour) ? .isSelected : [])
        }
        .navigationTitle("Jours")
        .sensoryFeedback(.selection, trigger: jours)
    }
}
