/* 1. La matière du premier écran suit l'heure du visiteur (accueil.css). Fait avant l'affichage : une seule photo est téléchargée.
   2. La visite : la phrase et la capture du moment suivent le défilement. Sans JavaScript : une couette, puis une simple suite.
   3. Un lien vers une partie repliée (#developpeurs, #acces…) l'ouvre. */
document.documentElement.dataset.heure = new Date().getHours();
addEventListener("DOMContentLoaded", () => {
  const tour = document.querySelector(".tour"), vues = [...tour.querySelectorAll("li")];
  const regle = () => {
    const { top, height } = tour.getBoundingClientRect(), part = -top / Math.max(1, height - innerHeight);
    const n = Math.min(vues.length - 1, Math.max(0, Math.floor(part * vues.length)));
    tour.style.setProperty("--n", n);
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
