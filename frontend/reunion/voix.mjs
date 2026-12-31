// Qui parle quand : Nemotron 3 Diarization, profil « enregistrement » (fenêtres de 30,4 s, pas de 27,2 s).
// Porté de sherpa-onnx (Apache 2.0), sherpa-onnx/csrc/nemotron-diarization.cc.
export const PERSONNES = 8;
const CACHE = 512, PAS = 160, FFT = 512, FACTEUR = 8, MORCEAU = 340, SUITE = 40, MEMOIRE = 264, FILE = 40, MAJ = 300;
const TRAMES = (MORCEAU + SUITE) * FACTEUR;
const FENETRE = (TRAMES - 1) * PAS + 200;
const HISTOIRE = (Math.floor(FFT / 2 / PAS) + 1) * PAS;

export function choisir(probs) {
  const n = probs.length, large = n + 1, total = PERSONNES * large;
  const s = new Float32Array(total).fill(-Infinity), log2 = Math.fround(Math.log(2)), budget = MEMOIRE / PERSONNES - 1;
  for (let t = 0; t < n; t++) {
    const c = [];
    let somme = 0;
    for (let p = 0; p < PERSONNES; p++) { c[p] = Math.log(Math.max(0.25, 1 - probs[t][p])); somme += c[p]; }
    for (let p = 0; p < PERSONNES; p++) if (probs[t][p] > 0.5) s[p * large + t] = Math.log(probs[t][p]) - c[p] + somme + log2;
  }
  const ordre = (a, b) => (s[a] === s[b] ? a - b : s[b] > s[a] ? 1 : -1);
  for (let p = 0; p < PERSONNES; p++) {
    const base = p * large;
    let positifs = 0;
    for (let t = 0; t < n; t++) if (s[base + t] > 0) positifs++;
    for (let t = 0; t < n; t++) {
      if (positifs >= Math.floor(budget / 2) && s[base + t] <= 0) s[base + t] = -Infinity;
      else if (t >= MEMOIRE) s[base + t] += 0.05;
    }
    const rang = Array.from({ length: n }, (_, t) => base + t).sort(ordre);
    const faible = Math.min(n, Math.floor((budget * 3) / 2)), fort = Math.floor((budget * 3) / 4);
    for (let r = 0; r < faible; r++) s[rang[r]] += r < fort ? 3 * log2 : log2;
    s[base + n] = Infinity;
  }
  const garde = Array.from({ length: total }, (_, i) => i).sort(ordre).slice(0, MEMOIRE);
  while (garde.length < MEMOIRE) garde.push(total);
  return garde.map(i => (i < total && s[i] === -Infinity ? total : i)).sort((a, b) => a - b).map(i => (i === total ? n : i % large));
}

export class Voix {
  // lancer(entrées) → { logits, embeds, silence } (Float32Array)
  constructor(lancer) {
    this.lancer = lancer; this.son = new Float32Array(0); this.debut = 0; this.total = 0;
    this.contexte = new Float32Array(0); this.caches = 0; this.probs = [];
    this.trames = 0; this.tours = Array.from({ length: PERSONNES }, () => []);
  }
  async ajouter(x) {
    const s = new Float32Array(this.son.length + x.length);
    s.set(this.son); s.set(x, this.son.length); this.son = s; this.total += x.length;
    while (this.son.length - this.debut >= FENETRE) await this.fenetre();
  }
  async finir(minParle = 0.2, minSilence = 0.5) {
    while (this.son.length - this.debut >= PAS) await this.fenetre();
    return this.resultat(minParle, minSilence);
  }
  async fenetre() {
    const dispo = Math.min(this.son.length - this.debut, FENETRE), valides = Math.floor(dispo / PAS);
    const trames = Math.min(TRAMES, valides + 1), acquis = Math.min(MORCEAU * FACTEUR, valides);
    const passe = Math.min(this.debut, HISTOIRE), o = this.debut - passe, compte = passe + dispo;
    const w = new Float32Array((trames - 1) * PAS + FFT), d = passe - FFT / 2;
    for (let i = Math.max(0, d); i < Math.min(compte, d + w.length); i++) w[i - d] = this.son[o + i] - Math.fround(0.97 * (i ? this.son[o + i - 1] : 0));
    const ctx = this.contexte.length / CACHE;
    const { logits, embeds, silence } = await this.lancer({ audio: w, valides, contexte: this.contexte, ctx });
    const base = ctx * FACTEUR * PERSONNES;
    for (let t = 0; t < acquis; t++, this.trames++)
      for (let p = 0; p < PERSONNES; p++)
        if (logits[base + t * PERSONNES + p] > 0) {
          const l = this.tours[p], fin = l[l.length - 1];
          if (fin && fin[1] === this.trames) fin[1]++; else l.push([this.trames, this.trames + 1]);
        }
    if (valides > acquis) this.memoriser(embeds, logits, silence);
    this.debut += acquis * PAS;
    if (this.debut > HISTOIRE) { this.son = this.son.slice(this.debut - HISTOIRE); this.debut = HISTOIRE; }
  }
  memoriser(embeds, logits, silence) {
    const taille = this.contexte.length / CACHE, fin = taille + MORCEAU, file = fin - this.caches;
    const candidats = this.caches + Math.min(file, Math.max(MAJ, file - FILE));
    if (candidats <= MEMOIRE) { this.contexte = embeds.slice(0, fin * CACHE); this.caches = candidats; return; }
    const probs = this.probs.slice();
    for (let t = probs.length; t < candidats; t++) {
      const l = new Float32Array(PERSONNES);
      for (let k = 0; k < FACTEUR; k++) for (let p = 0; p < PERSONNES; p++) l[p] += 1 / (1 + Math.exp(-logits[(t * FACTEUR + k) * PERSONNES + p])) / FACTEUR;
      probs.push(l);
    }
    const reste = fin - candidats, c = new Float32Array((MEMOIRE + reste) * CACHE);
    this.probs = choisir(probs).map((t, i) => {
      c.set(t === candidats ? silence.subarray(0, CACHE) : embeds.subarray(t * CACHE, (t + 1) * CACHE), i * CACHE);
      return t === candidats ? new Float32Array(PERSONNES) : probs[t];
    });
    c.set(embeds.subarray(candidats * CACHE, fin * CACHE), MEMOIRE * CACHE);
    this.contexte = c; this.caches = MEMOIRE;
  }
  resultat(minParle, minSilence) {
    const r = [];
    this.tours.forEach((l, voix) => {
      for (let i = 0; i < l.length;) {
        let [a, b] = l[i++];
        while (i < l.length && (l[i][0] - b) / 100 < minSilence) b = l[i++][1];
        if ((b - a) / 100 >= minParle) r.push({ debut: a / 100, fin: b / 100, voix });
      }
    });
    return r.sort((a, b) => a.debut - b.debut);
  }
}

export function lanceur(ort, session) {
  return async ({ audio, valides, contexte, ctx }) => {
    const T = ort.Tensor, un = n => new T('int64', BigInt64Array.of(BigInt(n)), []);
    const r = await session.run({
      'frontend/preemphasized': new T('float32', audio, [1, audio.length]), chunk_mel_length: un(valides),
      context_embeds: new T('float32', contexte, [1, ctx, CACHE]), context_length: un(ctx),
    });
    return { logits: r.logits.data, embeds: r.embeds.data, silence: r.silence.data };
  };
}
