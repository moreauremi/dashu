// La page Réunion : le son (micro, onglet, fichier) va aux deux moteurs, le texte n'apparaît qu'à la fin.
import { extraits, fusionner, heure, markdown } from './fusion.mjs';
const $ = id => document.getElementById(id), corps = document.body;
const PAQUET = 16000; // une seconde de son par envoi aux deux moteurs
// Le texte déjà reconnu survit à un rechargement ; il disparaît avec l'onglet et à la déconnexion.
const BROUILLON = 'reunion';
const INVITE = 'Appuie pour enregistrer', EN_COURS = 'J’enregistre. Appuie sur le carré pour terminer.', PROMESSE = 'Survol écrit qui a dit quoi. Le son reste sur cet appareil.';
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
    if (r.status === 404) throw new Error('le moteur n’est pas installé sur le serveur.');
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
  $('moteur').textContent = 'Je charge les voix (105 Mo, une seule fois)…';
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
  if (corps.dataset.etat === 'accueil' && !(oui && $('etat').classList.contains('re-erreur'))) etat('accueil', oui ? INVITE : 'Préparation…');
}
async function preparer() {
  libre(false);
  try {
    $('moteur').textContent = 'Je charge le français (32 Mo, une seule fois)…';
    texte = ouvrirWorker('texte-worker.js');
    const attendu = attendrePret(texte);
    const [relax, simple, modele, vad, para] = await Promise.all(['tinyasr-relaxed.wasm', 'tinyasr.wasm', 'fr-de.tzf.gz', 'silero_vad.onnx.gz', 'tinypar.tpar.gz'].map(charger));
    texte.postMessage({ type: 'init', wasm: WebAssembly.validate(relax) ? relax : simple, modele, vad, para }, [modele, vad, para]);
    await attendu; texte.onmessage = ({ data: m }) => recevoir('texte', m);
  } catch (e) { $('moteur').textContent = ''; etat('accueil', 'Réunion ne peut pas démarrer : ' + e.message, true); return; }
  await separer();
}
async function separer() {
  libre(false);
  try { if ($('separer').checked && !voixPrete) await preparerVoix(); $('moteur').textContent = PROMESSE; }
  catch (e) { $('separer').checked = false; $('moteur').textContent = 'Séparation des voix indisponible : ' + e.message; }
  libre(true);
}
$('separer').onchange = separer;

function recevoir(qui, m) {
  if (m.type === 'mots') { mots.push(...m.mots); garder(); }
  else if (m.type === 'fini') attente?.[qui](m);
  else if (m.type === 'erreur') { if (attente) attente[qui]({ erreur: m.texte }); else etat(corps.dataset.etat, 'Erreur : ' + m.texte, true); }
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
function etat(e, phrase, erreur = false) {
  corps.dataset.etat = e; $('etat').textContent = phrase; $('etat').classList.toggle('re-erreur', erreur);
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
  if (!$('micro').checked && !$('onglet').checked) return etat('accueil', 'Choisis au moins un son à enregistrer.', true);
  $('accord').checked = false; $('commencer').disabled = true; $('prevenir').showModal();
};
$('accord').onchange = () => { $('commencer').disabled = !$('accord').checked; };
$('annuler').onclick = () => $('prevenir').close();
$('commencer').onclick = async () => {
  $('prevenir').close(); $('rec').disabled = true;
  try { await ouvrir($('micro').checked, $('onglet').checked); debuter(); etat('rec', EN_COURS); }
  catch (e) { fermer(); etat('accueil', e.name === 'NotAllowedError' ? 'Accès refusé : autorise le micro, ou choisis un onglet à partager.' : 'Son indisponible : ' + e.message, true); }
};
function pauser(oui) {
  $('pause').textContent = oui ? 'Reprendre' : 'Pause';
  etat(oui ? 'pause' : 'rec', oui ? 'En pause : rien n’est enregistré' : EN_COURS);
  prise?.pistes.forEach(t => { t.enabled = !oui; });
}
$('pause').onclick = () => pauser(corps.dataset.etat === 'rec');
$('marquer').onclick = () => {
  const phrase = 'Moment marqué à ' + heure(recu / 16000); moments.push(recu / 16000); $('etat').textContent = phrase;
  setTimeout(() => { if (corps.dataset.etat === 'rec' && $('etat').textContent === phrase) $('etat').textContent = EN_COURS; }, 2500);
};
// Une question importante : le dialogue de la page, pas celui du navigateur. Échap ou « Annuler » répondent non.
function demander(titre, texte, oui, danger = false) {
  const d = $('demande'), b = $('demande-oui');
  $('dt').textContent = titre; $('dp').textContent = texte; b.textContent = oui;
  b.classList.toggle('btn-danger', danger); b.classList.toggle('btn-primary', !danger);
  d.returnValue = ''; d.showModal();
  $('demande-non').onclick = () => d.close(''); b.onclick = () => d.close('oui');
  return new Promise(ok => { d.onclose = () => ok(d.returnValue === 'oui'); });
}
$('effacer').onclick = async () => {
  if (!await demander('Arrêter et tout effacer\u00a0?', 'L’enregistrement s’arrête. Rien n’est gardé : ni le son, ni le texte.', 'Tout effacer', true)) return;
  if (!['rec', 'pause'].includes(corps.dataset.etat)) return; // la réunion s'est terminée seule pendant la question
  fermer(); texte.postMessage({ type: 'effacer' }); if (avecVoix) voix.postMessage({ type: 'effacer' });
  remettre();
};
function remettre() {
  oublier(); mots = []; moments = []; niveaux = []; paquet = []; taille = recu = 0; resultat = null;
  for (const id of ['texte', 'noms', 'moments', 'resume']) $(id)?.replaceChildren(); // en lecture seule, pas de résumé
  $('temps').textContent = '00:00'; $('pause').textContent = 'Pause'; etat('accueil', pret ? INVITE : 'Préparation…');
}
$('nouvelle').onclick = async () => { if (await demander('Commencer une nouvelle réunion\u00a0?', 'Le texte affiché ici sera effacé.', 'Effacer et recommencer', true)) remettre(); };
addEventListener('beforeunload', e => { if (['rec', 'pause', 'calcul'].includes(corps.dataset.etat)) e.preventDefault(); });

async function terminer() {
  fermer(); const t = performance.now();
  etat('calcul', 'Je prépare ta note…'); $('pause').textContent = 'Pause';
  const fin = {}, promesses = ['texte', ...(avecVoix ? ['voix'] : [])].map(q => new Promise(ok => { fin[q] = ok; }));
  attente = fin; envoyer();
  texte.postMessage({ type: 'fin' }); if (avecVoix) voix.postMessage({ type: 'fin' });
  const [a, b] = await Promise.all(promesses); attente = null;
  montrer(b?.tours || [], {}, a.erreur ? 'La transcription s’est arrêtée en route : ' + a.erreur : mots.length ? 'Ta réunion est prête.' : 'Je n’ai entendu aucune parole.', !!a.erreur);
  const duree = recu / 16000, x = s => (s ? (duree / s).toFixed(1).replace('.', ',') + ' fois plus vite que la parole' : 'non utilisé');
  console.info(`Réunion : durée ${heure(duree)}. Texte : ${x(a.calcul)}. Voix : ${b?.erreur || x(b?.calcul)}. Attente à la fin : ${Math.round((performance.now() - t) / 1000)} s.`);
  garder();
}
const nom = p => (p ? resultat.noms[p] || 'Personne ' + p : '');
function montrer(tours, noms, phrase, erreur, resume) {
  resultat = { ...fusionner(mots, tours), voix: tours, noms, resume };
  // Sous chaque nom à donner, ce que la voix a dit : c'est ce qui permet de la reconnaître.
  $('noms').replaceChildren(...extraits(resultat.tours, resultat.personnes).map((x, i) => {
    const l = document.createElement('div'), c = document.createElement('input'), e = document.createElement('span');
    l.className = 're-voix'; e.id = 'extrait-' + (i + 1); e.textContent = `« ${x.texte} » ${heure(x.debut)}`;
    c.type = 'text'; c.maxLength = 60; c.placeholder = 'Personne ' + (i + 1); c.value = noms[i + 1] || ''; c.setAttribute('aria-label', 'Nom de la personne ' + (i + 1)); c.setAttribute('aria-describedby', e.id);
    c.oninput = () => { resultat.noms[i + 1] = c.value.trim(); ecrire(); garder(); }; l.append(c, e); return l;
  }));
  $('qui').hidden = !resultat.personnes; $('note').toggleAttribute('data-vide', !mots.length);
  $('bilan').textContent = [heure(recu / 16000), ...(resultat.personnes > 1 ? [resultat.personnes + ' voix'] : [])].join(' · ') + '.';
  $('moments').textContent = moments.length ? 'Moments marqués : ' + moments.map(heure).join(', ') : '';
  $('temps').textContent = heure(recu / 16000);
  if ($('titre')) $('titre').value = 'Réunion du ' + new Date().toLocaleDateString('fr-FR', { day: 'numeric', month: 'long', year: 'numeric' });
  ecrire(); montrerResume(); etat('note', phrase, erreur);
}
// Le HTML vient du serveur, déjà nettoyé comme celui d'une note reçue.
function montrerResume() {
  if (!$('resume')) return;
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
  const vu = () => { $('vu').textContent = $('espace').selectedOptions[0]?.dataset.vu || ''; $('vu').classList.remove('re-erreur'); };
  $('espace').onchange = vu; vu();
  $('creer').onclick = async () => {
    $('creer').disabled = true;
    try {
      const m = await poster('/reunion/note', { titre: $('titre').value, texte: enMarkdown(resultat.resume?.texte), space_id: $('espace').value }, 'La note n’a pas été créée. Le texte reste ici : copie-le, puis recharge la page.');
      oublier(); location.href = m.url;
    } catch (e) { $('vu').textContent = e instanceof TypeError ? 'Pas de réseau : le texte reste ici, réessaie.' : e.message; $('vu').classList.add('re-erreur'); $('creer').disabled = false; }
  };
}
if ($('resumer')) $('resumer').onclick = async () => {
    if (!await demander('Envoyer le texte à l’IA\u00a0?', 'Le texte de la réunion part à l’IA d’Anthropic (Claude) pour être résumé. Le son n’est jamais envoyé. Les participants doivent être au courant.', 'Envoyer et résumer')) return;
  const reunion = resultat, boutons = [$('resumer'), $('creer'), $('nouvelle')], dire = (phrase, erreur = false) => { $('etat-resume').textContent = phrase; $('etat-resume').classList.toggle('re-erreur', erreur); };
  boutons.forEach(b => { b.disabled = true; }); dire('Je résume… Cela peut prendre une minute.'); $('resume').hidden = true; $('attente-resume').hidden = false;
  try {
    reunion.resume = await poster('/reunion/resume', { texte: enMarkdown() }, 'Le résumé n’a pas abouti. Le texte reste ici : réessaie, ou recharge la page.');
    garder(); dire('Résumé prêt. Relis-le : il sera placé en tête de la note.');
  } catch (e) { dire(e instanceof TypeError ? 'Pas de réseau : rien n’est perdu, réessaie.' : e.message, true); }
  $('attente-resume').hidden = true; if (resultat === reunion) montrerResume(); boutons.forEach(b => { b.disabled = false; });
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
  } catch (e) { etat('accueil', 'Fichier illisible : ' + e.message, true); }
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
  // Pendant que la note se prépare, une vague lente part du bouton : la page travaille, elle n'est pas figée.
  const vague = corps.dataset.etat === 'calcul' ? i => 0.3 + 0.2 * Math.sin(performance.now() / 280 - i * 0.5) : null;
  g.strokeStyle = g.fillStyle = s.getPropertyValue(actif ? '--c-onde' : '--c-calme'); g.lineCap = 'round';
  lisse += ((actif ? niveaux[0] || 0 : vague ? vague(0) : 0) - lisse) * 0.25;
  g.globalAlpha = 0.18; g.beginPath(); g.arc(L / 2, H / 2, 62 + (calme.matches ? 0 : lisse * 46), 0, 7); g.fill();
  if (calme.matches) { g.globalAlpha = 0.8; g.lineWidth = 6; g.beginPath(); g.arc(L / 2, H / 2, 66, -Math.PI / 2, -Math.PI / 2 + Math.max(0.01, lisse) * 2 * Math.PI); g.stroke(); return; }
  const pas = 13, n = Math.floor((L / 2 - 84) / pas);
  for (let i = 0; i < n; i++) {
    const v = vague ? vague(i) : niveaux[i * 2] || 0, loin = 1 - i / n, h = 3 + v * v * (H * 0.8) * (0.35 + 0.65 * loin);
    g.globalAlpha = 0.15 + 0.85 * loin * loin; g.lineWidth = 2 + 4 * loin;
    for (const c of [-1, 1]) { const x = L / 2 + c * (84 + i * pas), biais = c * h * 0.18; g.beginPath(); g.moveTo(x - biais, H / 2 + h / 2); g.lineTo(x + biais, H / 2 - h / 2); g.stroke(); }
  }
}
// Un téléphone n'a pas toujours la mémoire des deux moteurs à la fois : les voix y restent au choix.
$('separer').checked = matchMedia('(pointer: fine)').matches;
let reste = null; try { reste = JSON.parse(sessionStorage.getItem(BROUILLON)); } catch { /* illisible : rien à reprendre */ }
if (reste?.mots?.length) { mots = reste.mots; moments = reste.moments; recu = reste.duree * 16000; montrer(reste.tours, reste.noms, 'Réunion retrouvée.', false, reste.resume); }
dessiner(); preparer();
