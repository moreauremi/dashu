#if DEBUG
/// La page de l'éditeur pour le mode `-essai` : sans serveur, sans ProseMirror, mais avec la structure, la zone d'affichage
/// (`viewport-fit=cover`) et les marges de la vraie (`templates/appli/note.html`, `static/css/appli-note.css`), et le même pont.
/// Rien ne s'enregistre. `-essai-coupure` : la page s'annonce hors connexion, pour voir le bandeau.
enum PageEssai {
    /// Le compte rendu des données d'essai.
    private static let autre = 2

    static var html: String {
        let etat = CommandLine.arguments.contains("-essai-coupure") ? "hors_ligne" : "enregistre"
        // La page du serveur ajoute elle-même la marge du haut depuis décembre 2026 ; avant, non. Le titre tombe au même endroit.
        let marge = CommandLine.arguments.contains("-essai-ancienne-page") ? "0px" : "env(safe-area-inset-top)"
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
        const dire = (m) => webkit.messageHandlers.survol.postMessage(m);
        const titre = document.querySelector("input"), texte = document.getElementById("editor");
        const ouvrir = (oui) => { titre.readOnly = !oui; texte.contentEditable = oui; };
        window.survolEditeur = {
          ecrire() { ouvrir(true); texte.focus(); return true; },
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
