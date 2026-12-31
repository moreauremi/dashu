// Micro → mono 16 kHz, par morceaux de 40 ms (repris de la démo de TinyASR, Apache 2.0).
registerProcessor('capture', class extends AudioWorkletProcessor {
  constructor() { super(); this.r = sampleRate / 16000; this.t = 0; this.p = 0; this.q = 0; this.o = []; }
  process(entrees) {
    const c = entrees[0][0]; if (!c) return true;
    const r = this.r, n = c.length, x = new Float32Array(n);
    for (let j = 0; j < n; j++) { const a = j ? c[j - 1] : this.p, d = j + 1 < n ? c[j + 1] : c[j]; x[j] = r >= 2 ? (a + c[j] + d) / 3 : c[j]; }
    let t = this.t;
    while (t < n - 1) { const k = Math.floor(t), a = k < 0 ? this.q : x[k]; this.o.push(a + (x[k + 1] - a) * (t - k)); t += r; }
    this.t = t - n; this.p = c[n - 1]; this.q = x[n - 1];
    if (this.o.length >= 640) { const o = Float32Array.from(this.o); this.o = []; this.port.postMessage(o, [o.buffer]); }
    return true;
  }
});
