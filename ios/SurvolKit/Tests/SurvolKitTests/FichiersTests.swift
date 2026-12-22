import Foundation
import Testing
@testable import SurvolKit

/// L'arbre des dossiers, les noms et le plafond : mêmes règles que `src/folders/mod.rs` et `src/files/`.
@Suite struct FichiersTests {
    func d(_ id: Int, _ nom: String, _ parent: Int? = nil, _ espace: String = "ecole") -> Dossier {
        Dossier(id: id, name: nom, space: espace, parent: parent)
    }

    /// ecole : Cours > (Réseaux, Systèmes) ; perso : Administratif.
    var arbre: ArbreFichiers {
        ArbreFichiers(dossiers: [d(1, "Cours"), d(2, "Réseaux", 1), d(3, "Systèmes", 1), d(4, "Administratif", nil, "perso")])
    }

    /// Cinq niveaux : 10 > 11 > 12 > 13 > 14.
    var profond: ArbreFichiers {
        ArbreFichiers(dossiers: [d(10, "N1"), d(11, "N2", 10), d(12, "N3", 11), d(13, "N4", 12), d(14, "N5", 13), d(20, "Autre")])
    }

    // MARK: Arbre

    @Test func enfantsParEspaceEtParNom() {
        #expect(arbre.enfants(de: nil, espace: "ecole").map(\.name) == ["Cours"])
        #expect(arbre.enfants(de: 1, espace: "ecole").map(\.name) == ["Réseaux", "Systèmes"])
        #expect(arbre.enfants(de: nil, espace: "perso").map(\.name) == ["Administratif"])
        #expect(arbre.enfants(de: nil, espace: "inconnu").isEmpty)
        let accents = ArbreFichiers(dossiers: [d(1, "zèbre"), d(2, "Écoute"), d(3, "abc"), d(4, "dossier 10"), d(5, "dossier 2")])
        #expect(accents.enfants(de: nil, espace: "ecole").map(\.name) == ["abc", "dossier 2", "dossier 10", "Écoute", "zèbre"])
    }

    @Test func cheminEtNiveau() {
        #expect(arbre.chemin(jusqua: 2).map(\.name) == ["Cours", "Réseaux"])
        #expect(arbre.chemin(jusqua: 99).isEmpty)
        #expect(arbre.niveau(de: nil) == 0)
        #expect(arbre.niveau(de: 1) == 1)
        #expect(arbre.niveau(de: 2) == 2)
        #expect(profond.niveau(de: 14) == 5)
    }

    @Test func unCycleNeBloquePasLApp() {
        let abime = ArbreFichiers(dossiers: [d(1, "A", 2), d(2, "B", 1)])
        #expect(abime.chemin(jusqua: 1).count <= ArbreFichiers.niveauxMax + 2)
        #expect(abime.descendants(de: 1) == [1, 2])
    }

    @Test func cinqNiveauxAuPlus() {
        #expect(profond.peutCreer(dans: nil))
        #expect(profond.peutCreer(dans: 13))
        #expect(!profond.peutCreer(dans: 14), "pas de dossier dans le cinquième niveau")
        #expect(profond.hauteur(de: 10) == 5)
        #expect(profond.hauteur(de: 14) == 1)
    }

    @Test func deplacerUnDossier() {
        let a = arbre
        #expect(a.peutDeplacer(2, vers: nil))
        #expect(a.peutDeplacer(2, vers: 3))
        #expect(!a.peutDeplacer(1, vers: 1), "pas dans lui-même")
        #expect(!a.peutDeplacer(1, vers: 2), "pas dans un descendant")
        #expect(!a.peutDeplacer(99, vers: nil))
        // N1..N5 sous « Autre » : 1 + 5 niveaux, un de trop. Une branche de deux niveaux tient encore sous N3 (niveau 3 + 2).
        let p = profond
        #expect(!p.peutDeplacer(10, vers: 20))
        #expect(p.peutDeplacer(13, vers: 12) == true)
        #expect(!p.peutDeplacer(13, vers: 14), "dans son propre descendant")
        let large = ArbreFichiers(dossiers: [d(1, "A"), d(2, "B", 1), d(3, "C", 2), d(4, "D", 3), d(5, "E")])
        #expect(large.peutDeplacer(5, vers: 4), "5e niveau : permis")
        #expect(!ArbreFichiers(dossiers: [d(1, "A"), d(2, "B", 1), d(3, "C", 2), d(4, "D", 3), d(5, "E", 4), d(6, "Z")]).peutDeplacer(6, vers: 5),
                "le 6e niveau n'existe pas")
    }

    @Test func destinationsSansLeDossierDeplace() {
        let a = arbre.destinations(espace: "ecole").map { "\($0.niveau):\($0.dossier.name)" }
        #expect(a == ["1:Cours", "2:Réseaux", "2:Systèmes"])
        let sans = arbre.destinations(espace: "ecole", sauf: 1)
        #expect(sans.isEmpty, "ni lui ni ses descendants")
        #expect(arbre.destinations(espace: "ecole", sauf: 2).map(\.dossier.name) == ["Cours", "Systèmes"])
    }

    @Test func nomsDeDossier() {
        #expect(ArbreFichiers.nomPropre("  Cours \n  VLAN\t") == "Cours VLAN")
        #expect(ArbreFichiers.nomPropre("   ") == nil)
        #expect(ArbreFichiers.nomPropre(String(repeating: "é", count: 80))?.count == ArbreFichiers.nomMax)
        #expect(arbre.nomPris("réseaux", parent: 1, espace: "ecole"), "casse et accents ignorés")
        #expect(arbre.nomPris("RESEAUX", parent: 1, espace: "ecole"))
        #expect(!arbre.nomPris("Réseaux", parent: nil, espace: "ecole"), "pas le même parent")
        #expect(!arbre.nomPris("Réseaux", parent: 1, espace: "ecole", sauf: 2), "le dossier qu'on renomme ne compte pas")
    }

    // MARK: Noms de fichiers (mêmes cas que `renommer_garde_l_extension` et `noms_nettoyes`)

    @Test func decouperUnNom() {
        #expect(NomsFichiers.decouper("cours.pdf") == ("cours", ".pdf"))
        #expect(NomsFichiers.decouper("archive.tar.gz") == ("archive.tar", ".gz"))
        #expect(NomsFichiers.decouper(".bashrc") == (".bashrc", ""))
        #expect(NomsFichiers.decouper("sans-extension") == ("sans-extension", ""))
        #expect(NomsFichiers.decouper("fin.") == ("fin.", ""))
    }

    @Test func renommerGardeLExtension() {
        #expect(NomsFichiers.renomme(ancien: "cours.pdf", saisi: "  Cours VLAN ") == "Cours VLAN.pdf")
        #expect(NomsFichiers.renomme(ancien: "cours.pdf", saisi: "vlan.PDF") == "vlan.pdf")
        #expect(NomsFichiers.renomme(ancien: "cours.pdf", saisi: "vlan.html") == "vlan.html.pdf")
        #expect(NomsFichiers.renomme(ancien: "notes", saisi: "idées") == "idées")
        #expect(NomsFichiers.renomme(ancien: "cours.pdf", saisi: "../../etc/passwd") == "passwd.pdf")
        #expect(NomsFichiers.renomme(ancien: "cours.pdf", saisi: "a\u{0}b") == "ab.pdf")
        #expect(NomsFichiers.renomme(ancien: "cours.pdf", saisi: "  ") == nil)
        #expect(NomsFichiers.renomme(ancien: "cours.pdf", saisi: ".pdf") == nil)
        #expect(NomsFichiers.renomme(ancien: "cours.pdf", saisi: "..") == nil)
        let long = NomsFichiers.renomme(ancien: "cours.pdf", saisi: String(repeating: "é", count: 300))
        #expect(long?.hasSuffix(".pdf") == true && long?.count == NomsFichiers.nomMax)
    }

    @Test func nomsNettoyes() {
        #expect(NomsFichiers.nettoye("rapport.pdf") == "rapport.pdf")
        #expect(NomsFichiers.nettoye("../../etc/passwd") == "passwd")
        #expect(NomsFichiers.nettoye("C:\\Users\\moi\\photo.jpg") == "photo.jpg")
        #expect(NomsFichiers.nettoye("a\u{0}b\nc.txt") == "abc.txt")
        #expect(NomsFichiers.nettoye("..") == "fichier")
        #expect(NomsFichiers.nettoye("   ") == "fichier")
        #expect(NomsFichiers.nettoye(String(repeating: "é", count: 300)).count == 200)
    }

    @Test func unNomDuServeurNeSortJamaisDuDossier() {
        #expect(NomsFichiers.nomLocal("../../../etc/passwd") == "passwd")
        #expect(NomsFichiers.nomLocal(".bashrc") == "bashrc")
        #expect(NomsFichiers.nomLocal("..") == "fichier")
        #expect(NomsFichiers.nomLocal("Cours VLAN.pdf") == "Cours VLAN.pdf")
        #expect(NomsFichiers.nomLocal(String(repeating: "a", count: 500)).count == 120)
    }

    // MARK: Plafond

    @Test func plafondDuCompte() {
        let s = Stockage(used: 1_500, cap: 2_000, max_upload: 800)
        #expect(s.restant == 500)
        #expect(s.pourcentage == 75)
        #expect(!s.presquePlein)
        #expect(s.refus(pour: 500) == nil, "pile le reste : ça tient")
        #expect(s.refus(pour: 501) == .espacePlein(restant: 500, plafond: 2_000))
        #expect(s.refus(pour: 900) == .tropGros(max: 800), "la taille maximale passe avant le plafond")
        let plein = Stockage(used: 2_100, cap: 2_000, max_upload: 800)
        #expect(plein.restant == 0, "plafond baissé sous l'usage : jamais négatif")
        #expect(plein.pourcentage == 105)
        #expect(plein.presquePlein)
        #expect(Stockage(used: 1_800, cap: 2_000, max_upload: 1).presquePlein, "90 % : la jauge passe en alerte")
        #expect(Stockage(used: 0, cap: 0, max_upload: 1).pourcentage == 100)
    }

    // MARK: Tri

    func f(_ id: Int, _ nom: String, _ taille: Int, _ date: String) -> Fichier {
        Fichier(id: id, name: nom, mime: "text/plain", size: taille, space: "ecole", folder: nil, tags: [], temporary: false,
                expires_at: nil, created_at: Horodatage(date)!, updated_at: Horodatage(date)!)
    }

    @Test func tris() {
        let liste = [f(1, "banane.txt", 10, "2026-12-01T10:00:00+01:00"), f(2, "Ananas.txt", 300, "2026-12-03T10:00:00+01:00"),
                     f(3, "cerise.txt", 20, "2026-12-02T10:00:00+01:00")]
        #expect(TriFichiers.nom.trier(liste).map(\.id) == [2, 1, 3])
        #expect(TriFichiers.date.trier(liste).map(\.id) == [2, 3, 1], "les plus récents d'abord")
        #expect(TriFichiers.taille.trier(liste).map(\.id) == [2, 3, 1], "les plus gros d'abord")
    }

    // MARK: Corps des requêtes

    @Test func lesCorpsDistinguentAbsentEtNul() throws {
        func dict<T: Encodable>(_ v: T) throws -> [String: Any] {
            try #require(try JSONSerialization.jsonObject(with: JSONEncoder().encode(v)) as? [String: Any])
        }
        #expect(try dict(ModifFichier(name: "a.pdf")).keys.sorted() == ["name"])
        #expect(try dict(ModifFichier(folder: .nul)).keys.sorted() == ["folder"], "null explicite : la racine")
        #expect(try dict(ModifFichier(folder: .nul))["folder"] is NSNull)
        #expect(try dict(ModifFichier(folder: .valeur(7)))["folder"] as? Int == 7)
        #expect(try dict(ModifDossier(parent: .nul))["parent"] is NSNull)
        #expect(try dict(ModifDossier()).isEmpty)
        let dossier = try dict(NouveauDossier(name: "X", parent: 3))
        #expect(dossier["parent"] as? Int == 3 && dossier["space"] == nil)
        let envoi = try dict(NouvelEnvoi(name: "a.pdf", size: 5, folder: 2))
        #expect(envoi["folder"] as? Int == 2 && envoi["size"] as? Int == 5 && envoi["space"] == nil)
    }
}

@Suite struct TypeFichierTests {
    @Test func lesTypesDuServeur() {
        #expect(TypeFichier(mime: "image/heic") == .image)
        #expect(TypeFichier(mime: "video/quicktime") == .video)
        #expect(TypeFichier(mime: "audio/mp4") == .audio)
        #expect(TypeFichier(mime: "application/pdf") == .pdf)
        #expect(TypeFichier(mime: "application/zip") == .archive)
        #expect(TypeFichier(mime: "text/markdown") == .texte)
        #expect(TypeFichier(mime: "text/csv") == .code)
        #expect(TypeFichier(mime: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet") == .tableur)
        #expect(TypeFichier(mime: "application/vnd.openxmlformats-officedocument.presentationml.presentation") == .presentation)
        #expect(TypeFichier(mime: "application/vnd.openxmlformats-officedocument.wordprocessingml.document") == .document)
        #expect(TypeFichier(mime: "application/octet-stream") == .autre)
        #expect(TypeFichier.image.libelle == "Image")
    }
}
