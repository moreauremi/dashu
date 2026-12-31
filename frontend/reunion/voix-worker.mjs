// Qui parle : Nemotron 3 Diarization (NVIDIA, OpenMDW 1.1) dans ONNX Runtime Web (MIT).
import * as ort from '../moteur-1/ort.wasm.min.mjs';
import { Voix, lanceur } from './voix.mjs';
let session, v = null, calcul = 0, suite = Promise.resolve();
async function traiter(m) {
  const t = performance.now();
  if (m.type === 'init') {
    ort.env.wasm.wasmPaths = new URL('../moteur-1/', import.meta.url).href;
    ort.env.wasm.numThreads = self.crossOriginIsolated ? Math.max(1, Math.min(4, navigator.hardwareConcurrency >> 1)) : 1;
    session = await ort.InferenceSession.create(new Uint8Array(m.modele), { executionProviders: ['wasm'] });
    postMessage({ type: 'pret', fils: ort.env.wasm.numThreads });
  } else if (m.type === 'debut') { v = new Voix(lanceur(ort, session)); calcul = 0; }
  else if (m.type === 'effacer') v = null;
  else if (v && m.type === 'son') { await v.ajouter(m.x); calcul += performance.now() - t; postMessage({ type: 'recu', n: m.x.length }); }
  else if (v && m.type === 'fin') { const tours = await v.finir(); v = null; postMessage({ type: 'fini', tours, calcul: (calcul + performance.now() - t) / 1000 }); }
}
onmessage = ({ data }) => { suite = suite.then(() => traiter(data)).catch(e => { v = null; postMessage({ type: 'erreur', texte: String(e?.message || e) }); }); };
