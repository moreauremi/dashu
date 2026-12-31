// La page Réunion : le son (micro, onglet, fichier) va aux deux moteurs, le texte n'apparaît qu'à la fin.
import { fusionner, heure, markdown } from './fusion.mjs';
const $ = id => document.getElementById(id), corps = document.body;
const PAQUET = 16000; // une seconde de son par envoi aux deux moteurs
// Le texte déjà reconnu survit à un rechargement ; il disparaît avec l'onglet et à la déconnexion.
const BROUILLON = 'reunion';
let texte, voix = null, voixPrete = false, pret = false, prise = null, recu = 0, paquet = [], taille = 0, moments = [], mots = [], attente = null, avecVoix = false, niveaux = [], resultat = null;

function garder() {
  try { sessionStorage.setItem(BROUILLON, JSON.stringify({ mots, moments, duree: recu / 16000, tours: resultat?.voix || [], noms: resultat?.noms || {}, resume: resultat?.resume })); } catch { /* plein : la réunion continue */ }
}
function oublier() { try { sessionStorage.removeItem(BROUILLON); } catch { /* rien à effacer */ } }

async function charger(nom) {
  const cache = await caches.open('reunion-1'), url = new URL('../moteur-1/' + nom, import.meta.url).href;
  let r = await cache.match(url);
  if (!r) {
    r = await fetch(url);
    if (r.status === 404) throw new Error('le moteur n’est pas installé sur le serveur (dashu-reunion).');
    if (!r.ok) throw new Error(nom + ' : ' + r.status);
    await cache.put(url, r.clone());
  }
  return nom.endsWith('.gz') ? new Response(r.body.pipeThrough(new DecompressionStream('gzip'))).arrayBuffer() : r.arrayBuffer();
}
const attendrePret = w => new Promise((ok, non) => {
  w.onmessage = ({ data: m }) => (m.type === 'pret' ? ok(m) : m.type === 'erreur' && non(new Error(m.texte)));
  w.onerror = e => non(new Error(e.message || 'le moteur ne démarre pas'));
});
const ouvrirWorker = (nom, options) => new Worker(new URL(nom, import.meta.url), options);
async function preparerVoix() {
  $('moteur').textContent = 'Chargement des voix (105 Mo, une seule fois)…';
  voix = ouvrirWorker('voix-worker.mjs', { type: 'module' });
  try {
    const attendu = attendrePret(voix), modele = await charger('nemotron.onnx');
    voix.postMessage({ type: 'init', modele }, [modele]); await attendu;
  } catch (e) { voix.terminate(); voix = null; throw e; }
  voixPrete = true; voix.onmessage = ({ data: m }) => recevoir('voix', m);
}
function libre(oui) {
  pret = oui; $('fichier').disabled = $('separer').disabled = !oui;
  $('rec').disabled = !oui || ['calcul', 'note'].includes(corps.dataset.etat); corps.toggleAttribute('data-pret', oui);
}
async function preparer() {
  libre(false);
  try {
    $('moteur').textContent = 'Chargement du français (32 Mo, une seule fois)…';
    texte = ouvrirWorker('texte-worker.js');
    const attendu = attendrePret(texte);
    const [relax, simple, modele, vad, para] = await Promise.all(['tinyasr-relaxed.wasm', 'tinyasr.wasm', 'fr-de.tzf.gz', 'silero_vad.onnx.gz', 'tinypar.tpar.gz'].map(charger));
    texte.postMessage({ type: 'init', wasm: WebAssembly.validate(relax) ? relax : simple, modele, vad, para }, [modele, vad, para]);
    await attendu; texte.onmessage = ({ data: m }) => recevoir('texte', m);
  } catch (e) { $('moteur').textContent = 'Réunion ne peut pas démarrer : ' + e.message; return; }
  await separer();
}
async function separer() {
  libre(false);
  try { if ($('separer').checked && !voixPrete) await preparerVoix(); $('moteur').textContent = 'Prêt. Le son reste sur cet appareil.'; }
  catch (e) { $('separer').checked = false; $('moteur').textContent = 'Séparation des voix indisponible : ' + e.message; }
  libre(true);
}
$('separer').onchange = separer;

function recevoir(qui, m) {
  if (m.type === 'mots') { mots.push(...m.mots); garder(); }
  else if (m.type === 'fini') attente?.[qui](m);
  else if (m.type === 'erreur') { if (attente) attente[qui]({ erreur: m.texte }); else $('etat').textContent = 'Erreur : ' + m.texte; }
}
function debuter() {
  mots = []; moments = []; recu = 0; paquet = []; taille = 0; niveaux = []; resultat = null;
  avecVoix = $('separer').checked && voixPrete;
  texte.postMessage({ type: 'debut' }); if (avecVoix) voix.postMessage({ type: 'debut' });
}
function envoyer() {
  if (!taille) return;
  const x = new Float32Array(taille); let o = 0; for (const p of paquet) { x.set(p, o); o += p.length; }
  paquet = []; taille = 0;
  if (avecVoix) voix.postMessage({ type: 'son', x });
  texte.postMessage({ type: 'son', x });
}
function son(x) {
  if (corps.dataset.etat !== 'rec') return;
  let e = 0; for (const v of x) e += v * v;
  niveaux.unshift(Math.min(1, Math.sqrt(Math.sqrt(e / x.length) * 5))); niveaux.length = Math.min(niveaux.length, 200);
  paquet.push(x); taille += x.length; recu += x.length;
  $('temps').textContent = heure(recu / 16000);
  if (taille >= PAQUET) envoyer();
}
function etat(e, phrase) {
  corps.dataset.etat = e; $('etat').textContent = phrase;
  $('pendant').hidden = e !== 'rec' && e !== 'pause'; $('avant').hidden = e !== 'accueil'; $('note').hidden = e !== 'note';
  $('rec').disabled = !pret || e === 'calcul' || e === 'note';
  $('rec').setAttribute('aria-label', e === 'rec' || e === 'pause' ? 'Terminer' : 'Enregistrer');
}

// --- Le son : micro, onglet, ou les deux mélangés ---
// Chrome et Edge sur ordinateur : ailleurs, un onglet se partage sans son.
const partage = 'getDisplayMedia' in (navigator.mediaDevices || {}) && 'userAgentData' in navigator;
$('choix-onglet').hidden = !partage; $('sans-onglet').hidden = partage;
$('onglet').onchange = () => { $('aide-onglet').hidden = !$('onglet').checked; };
function fermer() {
  if (!prise) return;
  const p = prise; prise = null;
  p.flux.forEach(f => f.getTracks().forEach(t => t.stop())); p.ctx?.close(); p.veille?.release().catch(() => {});
}
async function ouvrir(avecMicro, avecOnglet) {
  prise = { flux: [], pistes: [] };
  // L'onglet d'abord : le navigateur ne l'accorde que juste après le clic.
  if (avecOnglet) {
    const f = await navigator.mediaDevices.getDisplayMedia({ video: { frameRate: 1 }, audio: { echoCancellation: false, noiseSuppression: false, autoGainControl: false }, selfBrowserSurface: 'exclude', systemAudio: 'include' });
    prise.flux.push(f);
    if (!f.getAudioTracks().length) throw new Error('aucun son partagé. Recommence et coche « Partager aussi l’audio ».');
    f.getVideoTracks().forEach(t => { t.enabled = false; }); // l'image n'est jamais lue ; l'arrêter pourrait couper le partage
  }
  if (avecMicro) prise.flux.push(await navigator.mediaDevices.getUserMedia({ audio: { echoCancellation: avecOnglet, noiseSuppression: false, autoGainControl: true } }));
  const ctx = prise.ctx = new AudioContext();
  await ctx.audioWorklet.addModule(new URL('capture.js', import.meta.url));
  const n = new AudioWorkletNode(ctx, 'capture', { channelCount: 1, channelCountMode: 'explicit' }); n.port.onmessage = e => son(e.data);
  prise.pistes = prise.flux.map(f => {
    const t = f.getAudioTracks()[0]; ctx.createMediaStreamSource(new MediaStream([t])).connect(n);
    t.onended = () => finDePiste(f.getVideoTracks().length > 0); return t;
  });
  if (ctx.state === 'suspended') await ctx.resume();
  prise.veille = await navigator.wakeLock?.request('screen').catch(() => null);
}
function finDePiste(onglet) {
  if (!prise) return;
  if (prise.pistes.every(t => t.readyState === 'ended')) return terminer();
  $('etat').textContent = onglet ? 'Le partage de l’onglet est arrêté. Le micro continue.' : 'Le micro est coupé. L’onglet continue.';
}

$('rec').onclick = () => {
  if (corps.dataset.etat !== 'accueil') return terminer();
  if (!$('micro').checked && !$('onglet').checked) { $('etat').textContent = 'Choisis au moins un son à enregistrer.'; return; }
  $('accord').checked = false; $('commencer').disabled = true; $('prevenir').showModal();
};
$('accord').onchange = () => { $('commencer').disabled = !$('accord').checked; };
$('annuler').onclick = () => $('prevenir').close();
$('commencer').onclick = async () => {
  $('prevenir').close(); $('rec').disabled = true;
  try { await ouvrir($('micro').checked, $('onglet').checked); debuter(); etat('rec', 'Enregistrement en cours'); }
  catch (e) { fermer(); etat('accueil', e.name === 'NotAllowedError' ? 'Accès refusé : autorise le micro, ou choisis un onglet à partager.' : 'Son indisponible : ' + e.message); }
};
function pauser(oui) {
  $('pause').textContent = oui ? 'Reprendre' : 'Pause';
  etat(oui ? 'pause' : 'rec', oui ? 'En pause : rien n’est enregistré' : 'Enregistrement en cours');
  prise?.pistes.forEach(t => { t.enabled = !oui; });
}
$('pause').onclick = () => pauser(corps.dataset.etat === 'rec');
$('marquer').onclick = () => { moments.push(recu / 16000); $('etat').textContent = 'Moment marqué à ' + heure(recu / 16000); };
$('effacer').onclick = () => {
  if (!confirm('Arrêter et tout effacer ?')) return;
  fermer(); texte.postMessage({ type: 'effacer' }); if (avecVoix) voix.postMessage({ type: 'effacer' });
  remettre();
};
function remettre() {
  oublier(); mots = []; moments = []; niveaux = []; paquet = []; taille = recu = 0; resultat = null;
  for (const id of ['texte', 'noms', 'moments', 'mesures', 'resume']) $(id).replaceChildren();
  $('temps').textContent = '00:00'; $('pause').textContent = 'Pause'; etat('accueil', 'Appuie pour enregistrer');
}
$('nouvelle').onclick = () => { if (confirm('Commencer une nouvelle réunion ? Le texte affiché ici sera effacé.')) remettre(); };
addEventListener('beforeunload', e => { if (['rec', 'pause', 'calcul'].includes(corps.dataset.etat)) e.preventDefault(); });

async function terminer() {
  fermer(); const t = performance.now();
  etat('calcul', 'Je prépare ta note…'); $('pause').textContent = 'Pause';
  const fin = {}, promesses = ['texte', ...(avecVoix ? ['voix'] : [])].map(q => new Promise(ok => { fin[q] = ok; }));
  attente = fin; envoyer();
  texte.postMessage({ type: 'fin' }); if (avecVoix) voix.postMessage({ type: 'fin' });
  const [a, b] = await Promise.all(promesses); attente = null;
  montrer(b?.tours || [], {}, a.erreur ? 'La transcription s’est arrêtée en route : ' + a.erreur : mots.length ? 'Terminé' : 'Je n’ai entendu aucune parole.');
  const duree = recu / 16000, x = s => (s ? (duree / s).toFixed(1).replace('.', ',') + ' fois plus vite que la parole' : 'non utilisé');
  $('mesures').textContent = `Durée ${heure(duree)}. Texte : ${x(a.calcul)}. Voix : ${b?.erreur || x(b?.calcul)}. Attente à la fin : ${Math.round((performance.now() - t) / 1000)} s.`;
  garder();
}
const nom = p => (p ? resultat.noms[p] || 'Personne ' + p : '');
function montrer(tours, noms, phrase, resume) {
  resultat = { ...fusionner(mots, tours), voix: tours, noms, resume };
  $('noms').replaceChildren(...Array.from({ length: resultat.personnes }, (_, i) => {
    const c = document.createElement('input');
    c.type = 'text'; c.maxLength = 60; c.placeholder = 'Personne ' + (i + 1); c.value = noms[i + 1] || ''; c.setAttribute('aria-label', 'Nom de la personne ' + (i + 1));
    c.oninput = () => { resultat.noms[i + 1] = c.value.trim(); ecrire(); garder(); }; return c;
  }));
  $('moments').textContent = moments.length ? 'Moments marqués : ' + moments.map(heure).join(', ') : '';
  $('temps').textContent = heure(recu / 16000);
  if ($('titre')) $('titre').value = 'Réunion du ' + new Date().toLocaleDateString('fr-FR', { day: 'numeric', month: 'long', year: 'numeric' });
  ecrire(); montrerResume(); etat('note', phrase);
}
// Le HTML vient du serveur, déjà nettoyé comme celui d'une note reçue.
function montrerResume() {
  $('resume').innerHTML = resultat.resume?.html || ''; $('resume').hidden = !resultat.resume;
  if ($('resumer')) $('resumer').textContent = resultat.resume ? 'Refaire le résumé' : 'Résumer la réunion';
}
function ecrire() {
  $('texte').replaceChildren(...resultat.tours.map(t => {
    const p = document.createElement('p'), b = document.createElement('b'); p.className = 're-tour';
    b.textContent = [nom(t.personne), heure(t.debut)].filter(Boolean).join(' · '); p.append(b, t.texte); return p;
  }));
}
const enMarkdown = resume => markdown({ duree: recu / 16000, moments, tours: resultat.tours, nom, resume });
async function poster(chemin, champs, echec) {
  const r = await fetch(chemin, { method: 'POST', headers: { 'X-CSRF-Token': corps.dataset.csrf }, body: new URLSearchParams(champs) });
  // Session finie : une page de connexion arrive à la place du JSON.
  const m = r.headers.get('content-type')?.includes('json') ? await r.json() : null;
  if (!r.ok || !m) throw new Error(m?.erreur || echec);
  return m;
}
$('copier').onclick = async () => {
  await navigator.clipboard.writeText(enMarkdown(resultat.resume?.texte)); $('copier').textContent = 'Copié'; setTimeout(() => { $('copier').textContent = 'Copier le texte'; }, 2000);
};
if ($('ranger')) {
  const vu = () => { $('vu').textContent = $('espace').selectedOptions[0]?.dataset.vu || ''; };
  $('espace').onchange = vu; vu();
  $('creer').onclick = async () => {
    $('creer').disabled = true;
    try {
      const m = await poster('/reunion/note', { titre: $('titre').value, texte: enMarkdown(resultat.resume?.texte), space_id: $('espace').value }, 'La note n’a pas été créée. Le texte reste ici : copie-le, puis recharge la page.');
      oublier(); location.href = m.url;
    } catch (e) { $('vu').textContent = e instanceof TypeError ? 'Pas de réseau : le texte reste ici, réessaie.' : e.message; $('creer').disabled = false; }
  };
}
if ($('resumer')) $('resumer').onclick = async () => {
  if (!mots.length) { $('etat-resume').textContent = 'Il n’y a rien à résumer.'; return; }
  if (!confirm('Envoyer le texte de la réunion à l’IA d’Anthropic (Claude) pour le résumer ?\n\nLe son n’est jamais envoyé. Les participants doivent être au courant.')) return;
  const reunion = resultat, boutons = [$('resumer'), $('creer'), $('nouvelle')];
  boutons.forEach(b => { b.disabled = true; }); $('etat-resume').textContent = 'Je résume… Cela peut prendre une minute.';
  try {
    reunion.resume = await poster('/reunion/resume', { texte: enMarkdown() }, 'Le résumé n’a pas abouti. Le texte reste ici : réessaie, ou recharge la page.');
    montrerResume(); garder(); $('etat-resume').textContent = 'Résumé prêt. Relis-le : il sera placé en tête de la note.';
  } catch (e) { $('etat-resume').textContent = e instanceof TypeError ? 'Pas de réseau : rien n’est perdu, réessaie.' : e.message; }
  boutons.forEach(b => { b.disabled = false; });
};
$('fichier').onchange = async () => {
  const f = $('fichier').files[0]; $('fichier').value = ''; if (!f) return;
  etat('calcul', 'Je lis le fichier…');
  try {
    const c = new OfflineAudioContext(1, 1, 16000), d = await c.decodeAudioData(await f.arrayBuffer());
    const x = new Float32Array(d.length);
    for (let k = 0; k < d.numberOfChannels; k++) { const y = d.getChannelData(k); for (let i = 0; i < x.length; i++) x[i] += y[i] / d.numberOfChannels; }
    debuter(); recu = x.length;
    for (let i = 0; i < x.length; i += PAQUET) { paquet.push(x.slice(i, i + PAQUET)); taille = paquet[0].length; envoyer(); }
    $('temps').textContent = heure(recu / 16000); await terminer();
  } catch (e) { etat('accueil', 'Fichier illisible : ' + e.message); }
};

// La voix sort du bouton et s'éloigne des deux côtés, comme un sillage : le plus récent au centre.
const toile = $('onde'), g = toile.getContext('2d'), calme = matchMedia('(prefers-reduced-motion: reduce)');
let lisse = 0;
function dessiner() {
  requestAnimationFrame(dessiner);
  const e = devicePixelRatio || 1, L = toile.clientWidth, H = toile.clientHeight;
  if (toile.width !== Math.round(L * e) || toile.height !== Math.round(H * e)) { toile.width = Math.round(L * e); toile.height = Math.round(H * e); }
  g.setTransform(e, 0, 0, e, 0, 0); g.clearRect(0, 0, L, H);
  const actif = corps.dataset.etat === 'rec', s = getComputedStyle(corps);
  g.strokeStyle = g.fillStyle = s.getPropertyValue(actif ? '--c-onde' : '--c-calme'); g.lineCap = 'round';
  lisse += ((actif ? niveaux[0] || 0 : 0) - lisse) * 0.25;
  g.globalAlpha = 0.18; g.beginPath(); g.arc(L / 2, H / 2, 62 + (calme.matches ? 0 : lisse * 46), 0, 7); g.fill();
  if (calme.matches) { g.globalAlpha = 0.8; g.lineWidth = 6; g.beginPath(); g.arc(L / 2, H / 2, 66, -Math.PI / 2, -Math.PI / 2 + Math.max(0.01, lisse) * 2 * Math.PI); g.stroke(); return; }
  const pas = 13, n = Math.floor((L / 2 - 84) / pas);
  for (let i = 0; i < n; i++) {
    const v = niveaux[i * 2] || 0, loin = 1 - i / n, h = 3 + v * v * (H * 0.8) * (0.35 + 0.65 * loin);
    g.globalAlpha = 0.15 + 0.85 * loin * loin; g.lineWidth = 2 + 4 * loin;
    for (const c of [-1, 1]) { const x = L / 2 + c * (84 + i * pas), biais = c * h * 0.18; g.beginPath(); g.moveTo(x - biais, H / 2 + h / 2); g.lineTo(x + biais, H / 2 - h / 2); g.stroke(); }
  }
}
// Un téléphone n'a pas toujours la mémoire des deux moteurs à la fois : les voix y restent au choix.
$('separer').checked = matchMedia('(pointer: fine)').matches;
let reste = null; try { reste = JSON.parse(sessionStorage.getItem(BROUILLON)); } catch { /* illisible : rien à reprendre */ }
if (reste?.mots?.length) { mots = reste.mots; moments = reste.moments; recu = reste.duree * 16000; montrer(reste.tours, reste.noms, 'Réunion retrouvée. Range-la, ou commences-en une nouvelle.', reste.resume); }
dessiner(); preparer();
