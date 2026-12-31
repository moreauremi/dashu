// Le texte : TinyASR (Apache 2.0) en passage « fichier », nourri pendant la réunion ; le son n'est pas gardé.
let x, modele, f = 0, calcul = 0;
const mem = () => new Uint8Array(x.memory.buffer);
const lire = p => { if (!p) return null; const m = mem(); let e = p; while (m[e]) e++; return new TextDecoder().decode(m.slice(p, e)); };
const poser = b => { const p = x.tinyasr_alloc(b.length); mem().set(b, p); return [p, b.length]; };
const rendre = ([p, n]) => x.tinyasr_dealloc(p, n);
const avecErreur = fn => { const e = x.tinyasr_alloc(512); mem()[e] = 0; const r = fn(e), t = lire(e); x.tinyasr_dealloc(e, 512); if (!r) throw new Error(t || 'TinyASR ne démarre pas'); return r; };
function vider() { for (let r; (r = x.tinyasr_file_next(f));) postMessage({ type: 'mots', mots: JSON.parse(lire(r)) }); }
onmessage = ({ data: m }) => {
  try {
    const t = performance.now();
    if (m.type === 'init') {
      x = new WebAssembly.Instance(new WebAssembly.Module(m.wasm), { env: { now: () => performance.now() / 1000 } }).exports;
      const [a, v, p] = [m.modele, m.vad, m.para].map(b => poser(new Uint8Array(b)));
      modele = avecErreur(e => x.tinyasr_load(a[0], a[1], v[0], v[1], e, 512));
      avecErreur(e => x.tinyasr_set_para(modele, p[0], p[1], e, 512));
      [a, v, p].forEach(rendre);
      return postMessage({ type: 'pret' });
    }
    if (m.type === 'debut') {
      if (f) x.tinyasr_file_free(f);
      const l = poser(new TextEncoder().encode('fr\0')); calcul = 0;
      f = avecErreur(e => x.tinyasr_file_new(modele, l[0], 1, e, 512)); rendre(l);
    } else if (m.type === 'son' && f) {
      const p = x.tinyasr_alloc(m.x.length * 4); new Float32Array(x.memory.buffer, p, m.x.length).set(m.x);
      x.tinyasr_file_push(f, p, m.x.length); x.tinyasr_dealloc(p, m.x.length * 4); vider();
      calcul += performance.now() - t; postMessage({ type: 'recu', n: m.x.length });
    } else if (m.type === 'fin' && f) {
      x.tinyasr_file_finish(f); vider(); x.tinyasr_file_free(f); f = 0; calcul += performance.now() - t;
      postMessage({ type: 'fini', calcul: calcul / 1000 });
    } else if (m.type === 'effacer' && f) { x.tinyasr_file_free(f); f = 0; }
  } catch (err) { postMessage({ type: 'erreur', texte: String(err?.message || err) }); }
};
