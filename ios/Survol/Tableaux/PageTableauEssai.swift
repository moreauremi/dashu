#if DEBUG
/// La page d'un tableau pour le mode `-essai` : une feuille où le doigt trace, et le même pont que la vraie. Rien ne s'enregistre.
/// `-essai-coupure` : la page s'annonce hors connexion, et ne peut pas tout enregistrer.
enum PageTableauEssai {
    static var html: String {
        let coupure = CommandLine.arguments.contains("-essai-coupure")
        return """
        <!doctype html><html lang="fr"><head><meta charset="utf-8">
        <meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1, viewport-fit=cover">
        <meta name="color-scheme" content="light dark">
        <style>html, body { margin: 0; height: 100%; overflow: hidden; background: light-dark(#ffffff, #121212); }
        canvas { display: block; width: 100vw; height: 100vh; touch-action: none; }</style></head>
        <body><canvas role="img" aria-label="Dessin du tableau"></canvas><script>
        const dire = (m) => webkit.messageHandlers.survol.postMessage(m);
        const feuille = document.querySelector("canvas"), crayon = feuille.getContext("2d");
        const taille = () => { feuille.width = innerWidth; feuille.height = innerHeight; crayon.lineWidth = 3; crayon.lineCap = "round";
          crayon.strokeStyle = matchMedia("(prefers-color-scheme: dark)").matches ? "#f2f2f2" : "#141414"; };
        taille(); addEventListener("resize", taille);
        let trace = false;
        feuille.addEventListener("pointerdown", (e) => { trace = true; crayon.beginPath(); crayon.moveTo(e.clientX, e.clientY); });
        feuille.addEventListener("pointermove", (e) => { if (trace) { crayon.lineTo(e.clientX, e.clientY); crayon.stroke(); } });
        addEventListener("pointerup", () => { trace = false; });
        window.survolTableau = {
          postit() { crayon.fillStyle = "#ffe08a"; crayon.fillRect(80, 160, 140, 140);
            dire({ type: "selection", texte: "Acheter un switch" }); return true; },
          async enregistrer() { return \(coupure ? "false" : "true"); },
          async terminer() { return \(coupure ? "false" : "true"); },
        };
        dire({ type: "pret", version: 1, schema: 1 });
        dire({ type: "etat", valeur: "\(coupure ? "hors_ligne" : "enregistre")", fige: false });
        dire({ type: "pairs", liste: [{ nom: "Hugo Lambert", initiales: "HL", couleur: "orange" }] });
        </script></body></html>
        """
    }
}
#endif
