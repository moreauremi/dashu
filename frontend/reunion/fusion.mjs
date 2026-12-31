// Réunit les mots (texte, heures) et les tours de parole en paragraphes « personne, heure, texte ».
export function fusionner(mots, tours) {
  const voix = new Map(), r = [];
  const qui = m => {
    let mieux = null, note = -Infinity;
    for (const t of tours) {
      const commun = Math.min(m.end, t.fin) - Math.max(m.start, t.debut); // négatif : la distance au tour
      if (commun > note + 1e-6) { note = commun; mieux = t.voix; }
    }
    return note > -2 ? mieux : null;
  };
  const vrais = mots.filter(m => m.text.trim()).map(m => ({ ...m, v: qui(m) }));
  // Un mot seul entre deux mots d'une même autre voix : une erreur de bord, pas un tour de parole.
  vrais.forEach((m, i) => { const a = vrais[i - 1], b = vrais[i + 1]; if (a && b && a.v === b.v && m.v !== a.v && m.end - m.start < 0.4) m.v = a.v; });
  for (const m of vrais) {
    const d = r[r.length - 1];
    if (d && d.cle === m.v && !(m.start - d.fin > 4)) { d.texte += ' ' + m.text.trim(); d.fin = m.end; continue; }
    if (m.v !== null && !voix.has(m.v)) voix.set(m.v, voix.size + 1);
    r.push({ cle: m.v, personne: m.v === null ? 0 : voix.get(m.v), debut: m.start, fin: m.end, texte: m.text.trim() });
  }
  return { personnes: voix.size, tours: r.map(({ cle, ...t }) => t) };
}
// Pour reconnaître une voix avant de la nommer : sa première vraie phrase (cinq mots au moins), sinon sa plus longue.
export const extraits = (tours, personnes) => Array.from({ length: personnes }, (_, i) => {
  const siens = tours.filter(t => t.personne === i + 1), mots = t => t.texte.split(' ').length;
  const t = siens.find(t => mots(t) >= 5) || siens.reduce((a, b) => (mots(b) > mots(a) ? b : a));
  return { debut: t.debut, texte: t.texte.length > 90 ? t.texte.slice(0, 90).replace(/\s+\S*$/, '') + '…' : t.texte };
});
export const heure = s => { const n = Math.floor(s), h = Math.floor(n / 3600), d = x => String(x).padStart(2, '0'); return (h ? h + ':' : '') + d(Math.floor(n / 60) % 60) + ':' + d(n % 60); };
// Ce qu'une personne a dit, ou le nom qu'on lui donne, ne devient jamais une mise en forme ni un lien de la note.
const brut = t => t.replace(/[\\`*_[\]<>#|~]/g, '\\$&').replace(/^(\d+)([.)])/, '$1\\$2').replace(/^([-+])/, '\\$1');
export const markdown = ({ duree, moments, tours, nom, resume }) => [
  'Durée : ' + heure(duree) + '. Transcription faite par une IA, à relire.',
  ...(resume ? ['', resume] : []),
  ...(moments.length ? ['', '## Moments marqués', '', ...moments.map(m => '- ' + heure(m))] : []),
  '', '## Transcription',
  ...tours.flatMap(t => ['', `**${[brut(nom(t.personne)), heure(t.debut)].filter(Boolean).join(' · ')}**`, '', brut(t.texte)]),
].join('\n');
