/* En-tête : le logo se replie sur son symbole dès que la page défile (voir
   .compact et « Morphing du logo » dans site.css), et se déplie revenu en
   haut. Pendant le mouvement, la classe .morph pose le filtre « goo » : son
   flou et son seuil montent ensemble puis retombent à zéro (animations SVG
   relancées à chaque fois), sans saut ni bords crénelés. */
(() => {
  const bar = document.querySelector(".bar");
  const logo = bar.querySelector(".logo");
  const anims = logo.querySelectorAll("animate");
  const calme = matchMedia("(prefers-reduced-motion: reduce)");
  let fin;
  const morph = (delai) => {
    if (calme.matches || !anims.length) return;
    clearTimeout(fin);
    setTimeout(() => {
      logo.classList.add("morph");
      anims.forEach((a) => a.beginElement());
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
