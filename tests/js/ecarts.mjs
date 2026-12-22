// Deux cartes voisines ne se touchent jamais : les blocs visibles d'une page (listes groupées, corps de carte, menus de
// Réglages), pris dans l'ordre, laissent 12 px au moins entre le bas de l'un et le haut du suivant (les blocs emboîtés
// sont ignorés).
import assert from "node:assert/strict";

export async function ecarts(p, quoi) {
  const boites = await p.locator("main .ios-list, main .card-body, main .settings-menu ul").evaluateAll((l) =>
    l.filter((e) => e.getClientRects().length).map((e) => { const r = e.getBoundingClientRect(); return [r.top + scrollY, r.bottom + scrollY, e.className]; }).sort((a, b) => a[0] - b[0]));
  for (let i = 1; i < boites.length; i++) {
    if (boites[i][0] < boites[i - 1][1] - 1) continue;
    assert.ok(boites[i][0] - boites[i - 1][1] >= 12, `${quoi} : « ${boites[i - 1][2]} » et « ${boites[i][2]} » se touchent (${Math.round(boites[i][0] - boites[i - 1][1])} px)`);
  }
}
