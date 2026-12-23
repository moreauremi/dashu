import SurvolKit
import SwiftUI

extension TypeFichier {
    /// `SymbolesTests` vérifie que chacun existe.
    var symbole: String {
        switch self {
        case .image: "photo"
        case .video: "film"
        case .audio: "waveform"
        case .archive: "doc.zipper"
        case .pdf: "doc.richtext"
        case .texte, .document: "doc.text"
        case .tableur: "tablecells"
        case .presentation: "play.rectangle"
        case .code: "curlybraces"
        case .autre: "doc"
        }
    }
}

/// Un fichier dans une liste. `chemin` : où il est rangé, quand on le trouve par la recherche.
struct LigneFichier: View {
    let fichier: Fichier
    var chemin: String?
    var vignettes: Vignettes?
    var progression: Double?
    /// Pour ouvrir l'aperçu depuis la vignette.
    var espaceDeNoms: Namespace.ID?

    private var type: TypeFichier { TypeFichier(mime: fichier.mime) }

    private var detail: String {
        let taille = fichier.size.enOctets
        let date = fichier.updated_at.date.formatted(date: .abbreviated, time: .omitted)
        return "\(taille) · \(date)"
    }

    var body: some View {
        HStack(spacing: 12) {
            if let espaceDeNoms {
                vignette.matchedTransitionSource(id: fichier.id, in: espaceDeNoms)
            } else {
                vignette
            }
            VStack(alignment: .leading, spacing: 0) {
                Text(fichier.name)
                    .font(.body)
                    .foregroundStyle(Jeton.texte)
                Text(detail)
                    .font(.footnote)
                    .foregroundStyle(Jeton.texte2)
                if let chemin {
                    Text(chemin)
                        .font(.footnote)
                        .foregroundStyle(Jeton.texte2)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        // La marge de la liste est ôtée (`VueDossier`) : une ligne tient au plus près de son texte, jamais sous 44 points.
        .padding(.vertical, 5)
        .frame(minHeight: 44)
        .contentShape(.rect)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("\(type.libelle), \(fichier.name)")
        .accessibilityValue([detail, chemin].compactMap { $0 }.joined(separator: ", "))
        .accessibilityHint("Ouvre l’aperçu")
        .accessibilityAddTraits(.isButton)
    }

    private var vignette: some View { VignetteFichier(fichier: fichier, vignettes: vignettes, progression: progression) }
}

/// Un dossier dans une liste ; la couleur est celle de l'espace.
struct LigneDossier: View {
    let dossier: Dossier
    let couleur: String
    /// La colonne des vignettes, pour que les noms s'alignent.
    @ScaledMetric(relativeTo: .body) private var colonne: CGFloat = 36

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: "folder.fill")
                .font(.title3)
                .foregroundStyle(CouleurEspace(cle: couleur, usage: .texte))
                .frame(minWidth: colonne)
                .accessibilityHidden(true)
            Text(dossier.name)
                .font(.body)
                .foregroundStyle(Jeton.texte)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.vertical, 5)
        .frame(minHeight: 44)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Dossier, \(dossier.name)")
        .accessibilityHint("Ouvre le dossier")
    }
}

/// Un fichier glissé voyage en texte, comme une tâche (`TacheGlissee`) : un texte venu d'ailleurs n'a pas ce début.
enum FichierGlisse {
    private static let debut = "survol-fichier:"

    static func texte(_ id: Int) -> String { debut + String(id) }

    static func id(_ texte: String) -> Int? {
        texte.hasPrefix(debut) ? Int(texte.dropFirst(debut.count)) : nil
    }
}

extension View {
    @ViewBuilder
    func glissable(_ fichier: Fichier, si permis: Bool) -> some View {
        if permis { draggable(FichierGlisse.texte(fichier.id)) } else { self }
    }
}

/// L'aperçu de l'appui long : la ligne, seule sur sa carte. Le contenu demanderait un téléchargement.
struct ApercuFichier<Ligne: View>: View {
    @ViewBuilder let ligne: Ligne

    var body: some View {
        ligne
            .padding()
            .frame(width: 320)
            .background(Jeton.carte)
    }
}

/// Le stockage, discret : une barre fine et une ligne de texte. Elle ne devient rouge qu'à 90 %.
struct JaugeStockage: View {
    let stockage: Stockage
    @Environment(\.teinte) private var teinte

    private var texte: String {
        "\(EnvoisEnCours.octets(stockage.used)) utilisés sur \(EnvoisEnCours.octets(stockage.cap))"
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ProgressView(value: Double(min(stockage.used, stockage.cap)), total: Double(max(stockage.cap, 1)))
                .tint(stockage.presquePlein ? Jeton.danger : teinte)
            Text(texte)
                .font(.footnote)
                .foregroundStyle(Jeton.texte2)
            if stockage.presquePlein {
                Label("Presque plein", systemImage: "exclamationmark.triangle")
                    .font(.footnote)
                    .foregroundStyle(Jeton.danger)
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Stockage")
        .accessibilityValue("\(min(stockage.pourcentage, 100)) pour cent utilisé. \(texte).\(stockage.presquePlein ? " Presque plein." : "")")
    }
}

/// Le premier chargement : la forme de la liste, après un court délai pour ne pas clignoter.
struct LignesFantomesFichiers: View {
    @State private var visibles = false

    var body: some View {
        Section {
            ForEach(0..<4, id: \.self) { _ in
                VStack(alignment: .leading, spacing: 4) {
                    Text("Un fichier en cours d’arrivée")
                    Text("1,2 Mo · 12 janv.").font(.footnote)
                }
                .padding(.vertical, 6)
                .listRowBackground(Jeton.carte)
            }
        }
        .redacted(reason: .placeholder)
        .opacity(visibles ? 1 : 0)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Chargement")
        .task {
            try? await Task.sleep(for: .milliseconds(150))
            visibles = true
        }
    }
}

// MARK: Les envois en cours, en bas de l'écran

struct PanneauEnvois: View {
    let envois: EnvoisEnCours
    private static let visibles = 4

    var body: some View {
        if !envois.montres.isEmpty {
            VStack(spacing: 10) {
                ForEach(envois.montres.prefix(Self.visibles)) { LigneEnvoi(transfert: $0, envois: envois) }
                if envois.montres.count > Self.visibles {
                    Text("et \(envois.montres.count - Self.visibles) autres envois")
                        .font(.footnote)
                        .foregroundStyle(Jeton.texte2)
                }
            }
            .padding(14)
            .modifier(VerreLisible(forme: .rect(cornerRadius: 26)))
            .frame(maxWidth: 560)
            .padding(.horizontal)
            .padding(.bottom, 8)
            .transition(.move(edge: .bottom).combined(with: .opacity))
        }
    }
}

private struct LigneEnvoi: View {
    let transfert: Transfert
    let envois: EnvoisEnCours

    private var fraction: Double {
        transfert.envoi.taille > 0 ? Double(transfert.envoye) / Double(transfert.envoi.taille) : 0
    }

    private var etat: String {
        switch transfert.etat {
        case .attente: "En attente"
        case .enCours: "\(EnvoisEnCours.octets(transfert.envoye)) sur \(EnvoisEnCours.octets(transfert.envoi.taille))"
        case .pause(let m), .echec(let m): m
        case .termine: "Envoyé"
        }
    }

    private var enEchec: Bool { if case .echec = transfert.etat { true } else { false } }

    var body: some View {
        HStack(spacing: 8) {
            VStack(alignment: .leading, spacing: 4) {
                Text(transfert.envoi.nom)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Jeton.texte)
                if !enEchec, transfert.etat != .termine {
                    ProgressView(value: min(max(fraction, 0), 1))
                        .animation(.smooth, value: fraction)
                        .accessibilityLabel("Envoi de \(transfert.envoi.nom)")
                }
                Text(etat)
                    .font(.footnote)
                    .monospacedDigit()
                    .contentTransition(.numericText())
                    .animation(.smooth, value: etat)
                    .foregroundStyle(enEchec ? Jeton.danger : Jeton.texte2)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityElement(children: .combine)
            boutons
        }
    }

    @ViewBuilder
    private var boutons: some View {
        switch transfert.etat {
        case .pause:
            Button("Reprendre", systemImage: "arrow.clockwise") { envois.reprendre(transfert) }
                .labelStyle(.iconOnly)
                .frame(minWidth: 44, minHeight: 44)
            Button("Annuler l’envoi", systemImage: "xmark") { envois.annuler(transfert) }
                .labelStyle(.iconOnly)
                .frame(minWidth: 44, minHeight: 44)
        case .echec:
            Button("Réessayer", systemImage: "arrow.clockwise") { envois.reprendre(transfert) }
                .labelStyle(.iconOnly)
                .frame(minWidth: 44, minHeight: 44)
            Button("Fermer", systemImage: "xmark") { envois.fermer(transfert) }
                .labelStyle(.iconOnly)
                .frame(minWidth: 44, minHeight: 44)
        case .termine:
            Image(systemName: "checkmark.circle")
                .foregroundStyle(Jeton.succes)
                .accessibilityHidden(true)
        default:
            Button("Annuler l’envoi", systemImage: "xmark") { envois.annuler(transfert) }
                .labelStyle(.iconOnly)
                .frame(minWidth: 44, minHeight: 44)
        }
    }
}

/// « Téléchargement de plan.pdf… » avec « Annuler », pendant qu'un fichier arrive pour l'aperçu, le partage ou l'enregistrement.
struct BandeauTelechargement: View {
    let fichier: Fichier
    let annuler: () -> Void

    var body: some View {
        HStack(spacing: 12) {
            ProgressView()
            Text("Téléchargement de \(fichier.name)")
                .font(.subheadline)
                .foregroundStyle(Jeton.texte)
                .frame(maxWidth: .infinity, alignment: .leading)
            Button("Annuler", action: annuler)
                .fontWeight(.semibold)
                .frame(minHeight: 44)
        }
        .padding(.horizontal, 18)
        .padding(.vertical, 4)
        .modifier(VerreLisible(forme: .rect(cornerRadius: 26)))
        .frame(maxWidth: 560)
        .padding(.horizontal)
        .padding(.bottom, 8)
        .accessibilityElement(children: .contain)
        .transition(.move(edge: .bottom).combined(with: .opacity))
    }
}
