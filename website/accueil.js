/* 1. Le ciel suit l'heure du visiteur (accueil.css) ; la lumière, les quatre moments de l'application. Elle bouge seulement à l'écran.
   2. La visite : la phrase et la capture du moment suivent le défilement. Sans JavaScript : une simple suite.
   3. Un lien vers une partie repliée (#developpeurs, #acces…) l'ouvre. */
{
  const h = new Date().getHours(), html = document.documentElement;
  html.dataset.heure = h;
  html.dataset.ciel = h < 6 || h > 20 ? "nuit" : h < 9 ? "aube" : h < 17 ? "jour" : "soir";
  if (window.IntersectionObserver) html.dataset.vivant = "";
}
addEventListener("DOMContentLoaded", () => {
  if (!document.querySelector(".visite")) return; // pages intérieures : seulement le ciel
  if (window.IntersectionObserver) {
    const vue = new IntersectionObserver((es) => es.forEach(({ target, isIntersecting, intersectionRatio }) => {
      for (const a of target.getAnimations({ subtree: true })) {
        if (a.timeline !== document.timeline) continue; // la capture et l'aile suivent le défilement
        if (intersectionRatio >= .35) a.play();
        else if (!isIntersecting) { a.pause(); a.currentTime = 0; }
      }
    }), { threshold: [0, .35] });
    vue.observe(document.querySelector(".scene"));
  }
  const visite = document.querySelector(".visite"), cadre = visite.querySelector("ol"), vues = [...cadre.children];
  const regle = () => {
    const { top, height } = visite.getBoundingClientRect(), part = -top / Math.max(1, height - cadre.offsetHeight);
    const n = Math.min(vues.length - 1, Math.max(0, Math.floor(part * vues.length)));
    cadre.style.setProperty("--n", n);
    vues.forEach((v, i) => v.classList.toggle("vu", i === n));
  };
  addEventListener("scroll", regle, { passive: true });
  addEventListener("resize", regle);
  regle();
  const ouvrir = () => {
    const cible = document.getElementById(location.hash.slice(1)), pli = cible?.closest("details");
    if (pli) { pli.open = true; cible.scrollIntoView(); }
  };
  addEventListener("hashchange", ouvrir);
  ouvrir();
});
