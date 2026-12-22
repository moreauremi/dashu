import SwiftUI

/// Barre du bas : 4 raccourcis au plus, dans l'ordre qu'on glisse ; « Plus » reste toujours à droite. Chaque geste
/// s'enregistre tout de suite, et la vraie barre, en dessous, change avec lui.
struct EcranBarre: View {
    let espaces: EspaceActif
    @Bindable var modele: ModeleReglages

    private var dans: [String] { modele.clesDeLaBarre.filter { RaccourcisBarre.ecrans.contains($0) } }

    private var autres: [String] {
        let coupes = espaces.moi?.modules_coupes ?? []
        return RaccourcisBarre.ecrans.filter { !dans.contains($0) && !coupes.contains($0) }
    }

    var body: some View {
        List {
            Section {
                ForEach(dans, id: \.self) { cle in ligneDansLaBarre(cle) }
                    .onMove { depuis, vers in
                        var liste = dans
                        liste.move(fromOffsets: depuis, toOffset: vers)
                        enregistrer(liste)
                    }
                    .moveDisabled(!modele.peutEcrire)
                Label("Plus", systemImage: Onglet.plus.symbole)
                    .foregroundStyle(Jeton.texte2)
                    .badge("Toujours là")
            } header: {
                Text("Dans la barre · \(dans.count) sur \(Barre.maximum)")
            } footer: {
                Text("Glisse une ligne pour changer l’ordre. Quatre au plus : retires-en un pour en ajouter un autre.")
            }
            Section("Autres raccourcis") {
                ForEach(autres, id: \.self) { cle in ligneAutre(cle) }
                Label("Messages", systemImage: "bubble.left")
                    .badge("bientôt")
                    .disabled(true)
                    .accessibilityElement(children: .combine)
                    .accessibilityHint("Pas encore disponible")
            }
        }
        .accessibilityIdentifier("ecran-barre")
        .listStyle(.insetGrouped)
        .scrollContentBackground(.hidden)
        .background(Jeton.fond)
        .environment(\.editMode, .constant(.active))
        .navigationTitle("Barre du bas")
        .navigationBarTitleDisplayMode(.inline)
    }

    // MARK: Les lignes

    @ViewBuilder
    private func ligneDansLaBarre(_ cle: String) -> some View {
        if let onglet = Onglet(cle: cle) {
            HStack {
                Button {
                    enregistrer(dans.filter { $0 != cle })
                } label: {
                    Image(systemName: "minus.circle.fill")
                        .foregroundStyle(Jeton.danger)
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.borderless)
                .disabled(dans.count <= 1 || !modele.peutEcrire)
                .accessibilityLabel("Retirer \(onglet.titre) de la barre")
                Label(onglet.titre, systemImage: onglet.symbole).foregroundStyle(Jeton.texte)
            }
            .accessibilityAction(named: "Monter") { enregistrer(RaccourcisBarre.decaler(dans, cle, pas: -1)) }
            .accessibilityAction(named: "Descendre") { enregistrer(RaccourcisBarre.decaler(dans, cle, pas: 1)) }
        }
    }

    @ViewBuilder
    private func ligneAutre(_ cle: String) -> some View {
        if let onglet = Onglet(cle: cle) {
            HStack {
                Button {
                    enregistrer(dans + [cle])
                } label: {
                    Image(systemName: "plus.circle.fill")
                        .foregroundStyle(.tint)
                        .frame(minWidth: 44, minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.borderless)
                .disabled(dans.count >= Barre.maximum || !modele.peutEcrire)
                .accessibilityLabel("Ajouter \(onglet.titre) à la barre")
                Label(onglet.titre, systemImage: onglet.symbole).foregroundStyle(Jeton.texte)
            }
        }
    }

    /// Une liste vide ou trop longue ne part jamais : le serveur la refuserait.
    private func enregistrer(_ choisis: [String]) {
        guard modele.peutEcrire, !choisis.isEmpty, choisis.count <= Barre.maximum, choisis != dans else { return }
        let cles = RaccourcisBarre.aEnregistrer(choisis: choisis, anciennes: modele.reglages?.mobile_tabs ?? [])
        modele.changer(CorpsReglages(mobile_tabs: cles)) { $0.mobile_tabs = cles }
    }
}
