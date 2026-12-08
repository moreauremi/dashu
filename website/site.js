/* En-tête : le logo se replie sur son symbole dès que la page défile (voir
   .compact et « Morphing du logo » dans site.css), et se déplie revenu en
   haut. Pendant le mouvement, la classe .morph pose le filtre « goo » et son
   flou monte puis retombe (animation SVG relancée à chaque fois). */
(() => {
  const bar = document.querySelector(".bar");
  const logo = bar.querySelector(".logo");
  const blur = logo.querySelector("animate");
  const calme = matchMedia("(prefers-reduced-motion: reduce)");
  let fin;
  const morph = (delai) => {
    if (calme.matches || !blur) return;
    clearTimeout(fin);
    setTimeout(() => {
      logo.classList.add("morph");
      blur.beginElement();
      fin = setTimeout(() => logo.classList.remove("morph"), 950);
    }, delai);
  };
  let compact = null;
  const update = () => {
    const now = scrollY > 24;
    if (now === compact) return;
    // Le dépliage du chargement ne sert qu'une fois : sans cela, il se
    // rejouerait à chaque retour en haut de page.
    if (now) logo.classList.remove("logo-anim");
    if (compact !== null) morph(0);
    compact = now;
    bar.classList.toggle("compact", now);
  };
  addEventListener("scroll", update, { passive: true });
  update();
  if (!compact) morph(300);
})();
