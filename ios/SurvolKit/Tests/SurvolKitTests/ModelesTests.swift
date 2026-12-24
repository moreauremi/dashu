import Foundation
import Testing
@testable import SurvolKit

/// Des réponses écrites comme `src/api/` les rend vraiment (champs, nuls, formats).
@Suite struct ModelesTests {
    @Test func uneAnnonceSeLitSansSesChampsInutiles() throws {
        let json = #"{"annonces":[{"id":3,"titre":"T","texte":"Bonjour","lien":null,"publiee_le":"2026-12-22T10:00:00+01:00","effet_le":null,"fin_le":"2027-01-10T00:00:00+01:00","lue_le":null,"a_lire":true,"reduite":false}]}"#
        let liste = try JSONDecoder().decode(ListeAnnonces.self, from: Data(json.utf8))
        #expect(liste.annonces.first?.a_lire == true)
        #expect(liste.annonces.first?.lien == nil)
    }

    func decoder<T: Decodable>(_ type: T.Type, _ json: String) throws -> T {
        try JSONDecoder().decode(T.self, from: Data(json.utf8))
    }

    @Test func tacheTelleQueLApiLaRend() throws {
        let t = try decoder(Tache.self, #"""
        {"id":7,"title":"Rendre le dossier","done":false,"status":"doing","due_date":"2026-12-24","due_time":"17:30","priority":"high",
         "note":"PDF","items":[{"id":1,"title":"Relire","done":true}],"repeat":"weekly:1,3,5","space":"ecole","champ_futur":42}
        """#)
        #expect(t.due_date == Jour("2026-12-24") && t.due_time == Heure("17:30"))
        #expect(t.status == .doing && t.priority == .high)
        #expect(t.items == [SousTache(id: 1, title: "Relire", done: true)])
        #expect(t.repeat == "weekly:1,3,5")
        #expect(t.done_at == nil, "lot S2 : champ absent tant que le serveur ne le rend pas")
        let nulle = try decoder(Tache.self, #"{"id":1,"title":"x","done":true,"status":"done","due_date":null,"due_time":null,"priority":"low","note":"","items":[],"repeat":null,"space":"perso","done_at":"2026-12-22T09:00:00+01:00"}"#)
        #expect(nulle.due_date == nil && nulle.done_at?.heure == Heure("09:00"))
    }

    @Test func uneValeurInconnueNeCassePasLaListe() throws {
        let t = try decoder(Tache.self, #"{"id":1,"title":"x","done":false,"status":"bloquee","due_date":null,"due_time":null,"priority":"urgente","note":"","items":[],"repeat":null,"space":"perso"}"#)
        #expect(t.status == .todo && t.priority == .normal)
    }

    @Test func noteEtResume() throws {
        let r = try decoder(ResumeNote.self, #"{"id":3,"title":"Réseaux","space":"ecole","pinned":true,"tags":["vlan"],"excerpt":"Un VLAN…","updated_at":"2026-12-22T08:00:00+01:00"}"#)
        #expect(r.pinned && r.tags == ["vlan"])
        let n = try decoder(Note.self, ##"{"id":3,"title":"","body_md":"# Titre\n","space":"ecole","pinned":false,"tags":[],"created_at":"2026-12-20T10:00:00+01:00","updated_at":"2026-12-22T08:00:00+01:00","revision":4,"folder":null}"##)
        #expect(n.title == "" && n.revision == 4 && n.folder == nil)
        let ancienne = try decoder(Note.self, #"{"id":3,"title":"t","body_md":"","space":"ecole","pinned":false,"tags":[],"created_at":"2026-12-20T10:00:00+01:00","updated_at":"2026-12-22T08:00:00+01:00"}"#)
        #expect(ancienne.revision == nil)
    }

    @Test func evenementDUnFluxEtCreeDansSurvol() throws {
        let cours = try decoder(Evenement.self, #"{"title":"Réseaux - M. Garnier","subject":"Réseaux","details":"M. Garnier","location":"Labo 3","start":"2026-12-22T08:30:00+01:00","end":"2026-12-22T10:30:00+01:00","all_day":false,"space":"ecole","event":null}"#)
        #expect(cours.event == nil && cours.subject == "Réseaux")
        let perso = try decoder(Evenement.self, #"{"title":"Dentiste","subject":"Dentiste","details":"","location":"","start":"2026-12-22T18:15:00+01:00","end":"2026-12-22T19:00:00+01:00","all_day":false,"space":"perso","event":3}"#)
        #expect(perso.event == 3 && perso.id != cours.id)
    }

    @Test func fichierDossierCorbeille() throws {
        let f = try decoder(Fichier.self, #"{"id":1,"name":"cours.pdf","mime":"application/pdf","size":1234,"space":"ecole","folder":null,"tags":[],"temporary":false,"expires_at":null,"created_at":"2026-12-22T08:00:00+01:00","updated_at":"2026-12-22T08:00:00+01:00"}"#)
        #expect(f.size == 1234 && f.expires_at == nil)
        let d = try decoder(Dossier.self, #"{"id":2,"name":"TP","space":"ecole","parent":null}"#)
        #expect(d.parent == nil)
        let c = try decoder(ElementCorbeille.self, #"{"kind":"note","id":9,"name":"Vieille note","origin":"perso","deleted_by":"Lina","via":"le site","deleted_at":"2026-12-22T08:00:00+01:00"}"#)
        #expect(c.contents == nil)
    }

    @Test func reglagesEspaceTableauDeBord() throws {
        let e = try decoder(Espace.self, #"{"slug":"ecole","name":"École","color":"blue","icon":"school","archived":false,"mine":true,"auto_mp4":false,"auto_heic_jpeg":true}"#)
        #expect(e.id == "ecole")
        let t = try decoder(TableauDeBord.self, #"{"space":"perso","layout":"calendar:2x3","widgets":[{"widget":"calendar","title":"Agenda","w":2,"h":3}],"available":["calendar","tasks"]}"#)
        #expect(t.widgets.first?.widget == "calendar")
    }

    // MARK: Ce que l'app envoie

    func json(_ v: some Encodable) throws -> [String: Any] {
        try JSONSerialization.jsonObject(with: JSONEncoder().encode(v)) as? [String: Any] ?? [:]
    }

    @Test func modifTacheNEnvoieQueLesChampsDonnes() throws {
        let j = try json(ModifTache(done: true))
        #expect(j.keys.sorted() == ["done"])
        #expect(try json(ModifTache(title: "t", due_date: .valeur(Jour("2026-12-24")!), due_time: "", repeat: "")).keys.sorted() == ["due_date", "due_time", "repeat", "title"])
        #expect(try json(ModifTache()).isEmpty, "rien à changer : un objet vide")
    }

    @Test func modifTacheEnvoieNullPourRetirerLeJour() throws {
        let brut = String(decoding: try JSONEncoder().encode(ModifTache(due_date: .nul)), as: UTF8.self)
        #expect(brut == #"{"due_date":null}"#)
    }

    @Test func nouvelleTacheEtNote() throws {
        let t = try json(NouvelleTache(title: "x", space: "perso", due_date: Jour("2026-12-24")!, due_time: Heure("17:30")!, priority: .high))
        #expect(t["due_date"] as? String == "2026-12-24" && t["due_time"] as? String == "17:30" && t["priority"] as? String == "high")
        #expect(try json(NouvelleTache(title: "x", space: "perso"))["due_date"] == nil, "sans jour : le serveur met aujourd'hui")
        #expect(try json(ModifNote(append: "a", revision: 3)).keys.sorted() == ["append", "revision"])
        #expect(try json(NouvelleNote(title: "t", space: "perso")).keys.sorted() == ["body_md", "space", "tags", "title"])
        #expect(try json(NouvelleNote(title: "t", space: "perso", key: "cle-12345"))["key"] as? String == "cle-12345")
    }

    @Test func corpsEvenement() throws {
        let j = try json(CorpsEvenement(title: "t", date: Jour("2026-12-24")!, start: Heure("09:00"), end: Heure("10:00"), space: "perso"))
        #expect(j["date"] as? String == "2026-12-24" && j["start"] as? String == "09:00")
    }
}
