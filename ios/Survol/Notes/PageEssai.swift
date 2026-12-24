#if DEBUG
/// La page de l'éditeur pour le mode `-essai` : sans serveur, sans ProseMirror, mais avec la structure, la zone d'affichage
/// (`viewport-fit=cover`) et les marges de la vraie (`templates/appli/note.html`, `static/css/appli-note.css`), et le même pont.
/// Rien ne s'enregistre. `-essai-coupure` : la page s'annonce hors connexion, pour voir le bandeau.
enum PageEssai {
    /// Le compte rendu des données d'essai.
    private static let autre = 2

    /// Le menu « / », avec la même forme de message que `frontend/editor/pont.js`.
    private static let blocs = """
    let natif = false, ouvert = false;
    const BLOCS = [["texte", "Texte", "Un paragraphe simple", "b-text"], ["titre-1", "Titre 1", "Grand titre de partie", "b-h1"],
      ["titre-2", "Titre 2", "Titre moyen", "b-h2"], ["titre-3", "Titre 3", "Petit titre", "b-h3"], ["puces", "Liste à puces", "Une liste simple", "b-list"],
      ["numeros", "Liste numérotée", "Une liste avec des numéros", "b-olist"], ["taches", "Liste de tâches", "Des cases à cocher", "tasks"],
      ["tableau", "Tableau", "Lignes et colonnes", "b-table"], ["citation", "Citation", "Un passage mis en retrait", "b-quote"],
      ["separateur", "Séparateur", "Une ligne entre deux parties", "b-hr"], ["code", "Bloc de code", "Du code, en police fixe", "code"],
      ["lien", "Lien", "Une adresse, une note ou un fichier", "link", "Insérer"], ["image", "Image", "Envoyer une photo dans l'espace", "image", "Insérer"],
      ["date", "Date du jour", "Écrit la date d'aujourd'hui", "calendar", "Insérer"]];
    const mot = () => {
      const s = getSelection(), n = s.anchorNode;
      if (n?.nodeType !== 3) return null;
      const m = n.data.slice(0, s.anchorOffset).match(/(?:^|\\s)\\/([^\\s\\/]*)$/);
      return m && { n, de: s.anchorOffset - m[1].length - 1, a: s.anchorOffset, requete: m[1] };
    };
    const trouves = (q) => BLOCS.filter((b) => b[1].toLowerCase().split(" ").some((d) => d.startsWith(q.toLowerCase())));
    function fermerMenu() { const etait = ouvert; ouvert = false; if (etait) dire({ type: "menu", genre: "blocs", ouvert: false }); return etait; }
    function suivre() {
      const m = natif && mot();
      if (!m) return fermerMenu();
      ouvert = true;
      dire({ type: "menu", genre: "blocs", ouvert: true, requete: m.requete, choix: trouves(m.requete).map(([id, titre, detail, icone, groupe]) =>
        ({ id, titre, detail, icone, raccourci: "", groupe: groupe || "Blocs" })) });
    }
    function ouvrirMenu() {
      const s = getSelection(), n = s.anchorNode;
      if (!natif || ouvert || document.activeElement !== texte || !s.rangeCount) return false;
      const avant = n?.nodeType === 3 ? n.data.slice(0, s.anchorOffset).slice(-1) : "";
      document.execCommand("insertText", false, avant && !/\\s/.test(avant) ? " /" : "/");
      return true;
    }
    function choisir(id) {
      const m = mot(), b = BLOCS.find((b) => b[0] === id);
      if (!ouvert || !m || !b) return false;
      m.n.replaceData(m.de, m.a - m.de, "[" + b[1] + "] ");
      getSelection().collapse(m.n, m.de + b[1].length + 3);
      fermerMenu();
      return true;
    }
    """

    static var html: String {
        let etat = CommandLine.arguments.contains("-essai-coupure") ? "hors_ligne" : "enregistre"
        // La page du serveur ajoute elle-même la marge du haut depuis décembre 2026 ; avant, non. Le titre tombe au même endroit.
        let marge = CommandLine.arguments.contains("-essai-ancienne-page") ? "0px" : "env(safe-area-inset-top)"
        // Une page d'avant n'a pas ces quatre commandes.
        let menu = CommandLine.arguments.contains("-essai-ancienne-page") ? "" : "menusNatifs() { natif = true; return true; }, choisir, fermerMenu, ouvrirMenu,"
        let suite = (1...40).map { "<p>Paragraphe \($0). Un port access appartient à un seul VLAN ; un trunk en transporte plusieurs.</p>" }.joined()
        return """
        <!doctype html><html lang="fr"><head><meta charset="utf-8">
        <meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1, user-scalable=no, viewport-fit=cover">
        <meta name="color-scheme" content="light dark">
        <style>
        html { font: 17px/1.45 system-ui, sans-serif; font: -apple-system-body; scroll-padding: 24px 0; color-scheme: light dark; }
        body { margin: 0; font-size: max(16px, 1rem); background: light-dark(#efede8, #000000); color: light-dark(#141414, #f2f2f2); }
        .note-sheet { padding-top: \(marge); max-width: 44rem; margin: auto; padding-inline: max(16px, env(safe-area-inset-left)) max(16px, env(safe-area-inset-right)); }
        input { box-sizing: border-box; width: 100%; padding: 8px 0 12px; border: 0; outline: 0; background: none; color: inherit;
                font: inherit; font-size: 1.65rem; font-weight: 700; line-height: 1.2; }
        #editor { min-height: 60vh; padding-bottom: 40vh; outline: 0; }
        #editor p { margin: 0 0 .7em; }
        </style></head><body><main><div class="note-sheet">
        <input class="note-title" value="Titre de la note" aria-label="Titre de la note" readonly>
        <div id="editor" role="textbox" aria-label="Texte de la note"><p>Première ligne de la note.</p>
        <p><a href="tel:123">Lien refusé</a></p><p><a href="/notes/\(autre)">Lien vers une note</a></p>
        <p><button onclick="window.open('https://example.com/')">Ouvrir le lien</button></p>\(suite)</div>
        </div></main><script>
        \(blocs)
        const dire = (m) => webkit.messageHandlers.survol.postMessage(m);
        const titre = document.querySelector("input"), texte = document.getElementById("editor");
        texte.addEventListener("input", suivre);
        // La page raccourcit (clavier, menu) : la ligne en cours reste visible, comme `onResize` dans `frontend/editor/pont.js`.
        visualViewport.addEventListener("resize", () => {
          const s = getSelection();
          if (document.activeElement !== texte || !s.rangeCount) return;
          // Au début d'une ligne vide, le curseur n'a pas de cadre : celui de la ligne.
          const curseur = s.getRangeAt(0).getClientRects()[0], n = s.anchorNode;
          const bas = (curseur ?? (n.nodeType === 3 ? n.parentElement : n).getBoundingClientRect()).bottom;
          const trop = bas - (visualViewport.offsetTop + visualViewport.height - 24);
          if (trop > 0) scrollBy(0, trop);
        });
        texte.addEventListener("keydown", (e) => {
          const premier = e.key === "Enter" && ouvert && trouves(mot()?.requete ?? "")[0];
          if (premier) { e.preventDefault(); choisir(premier[0]); }
        });
        const ouvrir = (oui) => { titre.readOnly = !oui; texte.contentEditable = oui; };
        window.survolEditeur = {
          ecrire() { ouvrir(true); texte.focus(); return true; },
          \(menu)
          format() { return true; }, annuler() { return true; }, retablir() { return true; },
          async enregistrer() { return true; },
          photosNatives() { return \(CommandLine.arguments.contains("-essai-ancienne-page") ? "false" : "true"); },
          photo(cle, nom) {
            let p = document.getElementById(cle);
            if (!p) { p = document.createElement("p"); p.id = cle; texte.prepend(p); }
            p.textContent = "Envoi de " + nom + "…"; return true;
          },
          photoEnvoyee(cle, fichier) { document.getElementById(cle).textContent = "Photo n° " + fichier;
            // Enregistrée aussitôt, comme sur le serveur : l'app n'a plus à la retenir.
            dire({ type: "confirme", titre: titre.value, md: "![](/files/" + fichier + "/raw)" }); return true;
          },
          photoEchouee(cle) { document.getElementById(cle).textContent = "Photo pas envoyée"; return true; },
          async terminer() { ouvrir(false); document.activeElement?.blur(); return true; },
        };
        dire({ type: "pret", version: 1, schema: 1 });
        dire({ type: "etat", valeur: "\(etat)", fige: false });
        </script></body></html>
        """
    }
}
#endif
