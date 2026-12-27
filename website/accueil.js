/* 1. Le ciel et la matière de la fin suivent l'heure du visiteur (accueil.css) ; la photo est téléchargée seulement près de l'écran.
      La lumière et le bloc de la semaine suivent les quatre moments de l'application.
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
        if (a.timeline !== document.timeline) continue; // la capture et l'aile suivent le défilement
        if (intersectionRatio >= .35) a.play();
        else if (!isIntersecting) { a.pause(); a.currentTime = 0; }
      }
    }), { threshold: [0, .35] });
    document.querySelectorAll(".scene, .blocs li").forEach((e) => vue.observe(e));
    const fin = document.querySelector(".fin-page");
    new IntersectionObserver(([e], o) => {
      if (e.isIntersecting) { fin.classList.add("proche"); o.disconnect(); }
    }, { rootMargin: "100% 0px" }).observe(fin);
  }
  const ouvrir = () => {
    const cible = document.getElementById(location.hash.slice(1)), pli = cible?.closest("details");
    if (pli) { pli.open = true; cible.scrollIntoView(); }
  };
  addEventListener("hashchange", ouvrir);
  ouvrir();
});
