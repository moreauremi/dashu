// Minuteur de travail (SPEC, « Minuteur de travail ») : décompte du grand
// compteur de la page /minuteur. Le serveur garde l'heure : la page porte le
// reste en secondes (`data-reste`) calculé par lui, et ce script le décompte
// avec l'horloge de l'appareil, puis se recale sur GET /minuteur/etat :
//   - au retour de l'onglet, de l'app ou du réseau ;
//   - toutes les 30 s ;
//   - dès que l'horloge de l'appareil saute (écart entre l'horloge murale et
//     l'horloge monotone : veille, changement d'heure à la main) ;
//   - à la fin du décompte, jusqu'à ce que le serveur annonce la phase suivante.
// Si la phase ou la durée a changé (autre onglet, autre appareil), la page est
// rechargée : le serveur la redessine. Sans réseau, le décompte continue sur
// l'horloge locale. Chargé par la page (minuteur.html) ; un seul intervalle, qui
// retrouve l'élément à chaque tour et survit aux navigations htmx.

(() => {
  "use strict";
  if (window.dashuMinuteur) return;
  window.dashuMinuteur = true;

  const SYNC_MS = 30000;
  const SAUT_MS = 2000;
  const PHASES = { work: "travail", paused: "suspendu", break: "pause" };

  /** L'élément suivi, sa phase, l'instant local de fin (0 : suspendu) et le reste figé. */
  let el = null;
  let etat = "";
  let fin = 0;
  let figeMs = 0;
  let titre0 = "";
  let derniereDate = Date.now();
  let dernierePerf = performance.now();
  let derniereSync = 0;
  let dernierFini = 0;
  let enCours = false;

  const pad = (n) => String(n).padStart(2, "0");
  const restantMs = () => (etat === "suspendu" ? figeMs : Math.max(0, fin - Date.now()));

  function appliquer(phase, ms) {
    etat = phase;
    figeMs = ms;
    fin = phase === "suspendu" ? 0 : Date.now() + ms;
    afficher();
  }

  function adopter(nouveau) {
    el = nouveau;
    titre0 = document.title.replace(/^\d+:\d\d · /, "");
    appliquer(el.dataset.etat, Number(el.dataset.reste) * 1000);
  }

  function afficher() {
    if (!el) return;
    const s = Math.ceil(restantMs() / 1000);
    const texte = `${pad(Math.floor(s / 60))}:${pad(s % 60)}`;
    const compteur = el.querySelector("[data-compteur]");
    if (compteur && compteur.textContent !== texte) compteur.textContent = texte;
    const barre = el.querySelector("[data-barre]");
    if (barre) barre.value = Math.max(0, barre.max - s);
    document.title = `${texte} · ${titre0}`;
  }

  async function recaler() {
    if (!el || enCours) return;
    enCours = true;
    derniereSync = Date.now();
    try {
      const r = await fetch(el.dataset.source, {
        headers: { Accept: "application/json" },
        credentials: "same-origin",
        cache: "no-store",
      });
      if (!r.ok) return;
      const s = (await r.json()).session;
      const phase = s ? PHASES[s.phase] : "libre";
      const barre = el.querySelector("[data-barre]");
      if (phase !== etat || (barre && s && Number(barre.max) !== s.phase_s)) {
        location.reload();
        return;
      }
      appliquer(phase, s.remaining_s * 1000);
    } catch {
      // Hors ligne : on garde l'horloge locale, le serveur reprendra la main.
    } finally {
      enCours = false;
    }
  }

  function tick() {
    const date = Date.now();
    const perf = performance.now();
    const saut = Math.abs(date - derniereDate - (perf - dernierePerf));
    derniereDate = date;
    dernierePerf = perf;
    const courant = document.querySelector("[data-minuteur]");
    if (courant !== el) {
      if (courant) adopter(courant);
      else {
        el = null;
        return;
      }
    }
    if (saut > SAUT_MS) recaler();
    afficher();
    if (etat !== "suspendu" && restantMs() <= 0 && date - dernierFini > 1500) {
      dernierFini = date;
      recaler();
    }
  }

  const sync = () => {
    if (document.visibilityState === "visible") recaler();
  };
  document.addEventListener("visibilitychange", sync);
  window.addEventListener("focus", sync);
  window.addEventListener("online", sync);
  window.addEventListener("pageshow", sync);
  setInterval(() => {
    if (Date.now() - derniereSync >= SYNC_MS) sync();
  }, 5000);
  setInterval(tick, 500);
  tick();
})();
