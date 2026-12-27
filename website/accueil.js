/* 1. La matière du premier écran suit l'heure du visiteur (accueil.css). Fait avant l'affichage : une seule photo est téléchargée.
      Le ciel (lumière du titre, bloc de la semaine) suit les quatre moments de l'application.
   2. La lumière et les petites démos bougent seulement à l'écran. Sans JavaScript : une couette, et des blocs immobiles, complets.
   3. Un lien vers une partie repliée (#developpeurs, #acces…) l'ouvre. */
{
  const h = new Date().getHours(), html = document.documentElement;
  html.dataset.heure = h;
  html.dataset.ciel = h < 6 || h > 20 ? "nuit" : h < 9 ? "aube" : h < 17 ? "jour" : "soir";
  if (window.IntersectionObserver) html.dataset.vivant = "";
}
addEventListener("DOMContentLoaded", () => {
  if (window.IntersectionObserver) {
    const vue = new IntersectionObserver((es) => es.forEach(({ target, isIntersecting, intersectionRatio }) => {
      for (const a of target.getAnimations({ subtree: true })) {
        if (a.timeline !== document.timeline) continue; // l'aile du titre suit le défilement
        if (intersectionRatio >= .35) a.play();
        else if (!isIntersecting) { a.pause(); a.currentTime = 0; }
      }
    }), { threshold: [0, .35] });
    document.querySelectorAll(".ciel .matiere, .blocs li").forEach((e) => vue.observe(e));
  }
  const ouvrir = () => {
    const cible = document.getElementById(location.hash.slice(1)), pli = cible?.closest("details");
    if (pli) { pli.open = true; cible.scrollIntoView(); }
  };
  addEventListener("hashchange", ouvrir);
  ouvrir();
});
