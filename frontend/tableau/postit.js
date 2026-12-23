/** De combien décaler un post-it posé en (x, y) : 24 px de plus (en x et en y) par post-it déjà là, pour que chacun se voie. */
export function decalage(elements, x, y, pas = 24) {
  let d = 0;
  while (elements.some((e) => !e.isDeleted && Math.abs(e.x - x - d) < 1 && Math.abs(e.y - y - d) < 1)) d += pas;
  return d;
}
