// Un tableau en plein écran (templates/tableaux/tableau.html, src/tableaux) :
// Excalidraw, et le direct avec les autres. Chargé seulement sur cette page, et
// sur celle de l'app iPhone (templates/appli/tableau.html), qui n'a pas de barre :
// ce qu'elle dirait part par le pont.
import { chargerPolices } from "./polices.js";
import "./clavier-ios.js";

import {
  CaptureUpdateAction,
  Excalidraw,
  MainMenu,
  convertToExcalidrawElements,
  reconcileElements,
  restoreElements,
  viewportCoordsToSceneCoords,
} from "@excalidraw/excalidraw";
import { useState } from "react";
import { createRoot } from "react-dom/client";

import { teinteCurseur } from "./couleurs.js";
import { creerPont } from "./pont.js";
import { decalage } from "./postit.js";
import { creerSynchro, tropGrand } from "./synchro.js";

const zone = document.getElementById("tableau");
const { id, csrf, espace } = zone.dataset;
const lectureSeule = "lectureSeule" in zone.dataset;
const adresse = `/tableaux/${id}`;
const etat = document.querySelector(".tab-etat");
const titre = document.querySelector(".tab-titre");
const presents = document.querySelector(".tab-presents");
const boutonTache = document.querySelector("[data-tache]");

const ENVOI = 150; // ms entre deux envois
const CURSEUR = 80;
const CHOIX = 300;
const RANGER = 8000; // un gros tableau met cinq secondes à s'enregistrer
const REPONSE = 20000; // sans « enregistre » d'ici là, la connexion est morte

let api = null;
const pont = "pont" in zone.dataset ? creerPont({ postit, enregistrer, terminer }) : null;

const ETATS = {
  enregistre: "Enregistré",
  en_cours: "Enregistrement…",
  hors_ligne: "Hors connexion : tes changements partiront au retour",
  complet: "Trop de monde pour l'instant : nouvel essai dans quelques secondes",
  // Le serveur a joint le dessin : on le regarde en attendant (l'app dit « complet », elle a sa phrase).
  regard: "Tableau complet\u00a0: tu peux regarder, ta place arrive",
  partie: "Tu n'as plus accès à ce tableau",
  session: "Tu es déconnecté : recharge la page",
  lecture_seule: "Lecture seule",
};
const LIRE = 8000;
let garde = 0;
/** Ces phrases sont calmes ; toute autre (une erreur, une coupure) s'écrit en rouge. */
const CALMES = new Set(["", ETATS.enregistre, ETATS.en_cours, ETATS.lecture_seule, ETATS.regard, "Tâche créée"]);
/** `garder` : le temps, en ms, où un état ordinaire ne remplace pas ce texte. */
function ecrire(texte, garder) {
  if (!garder && Date.now() < garde) return;
  garde = Date.now() + (garder ?? 0);
  if (etat.textContent !== texte) etat.textContent = texte;
  etat.classList.toggle("tab-alerte", !CALMES.has(texte));
}
let gele = true;
let poserGel = () => {};
function dire(valeur, garder) {
  if (pont) pont.etat(valeur, gele);
  else ecrire(ETATS[valeur], garder);
}
function figer(gel) {
  gele = gel;
  poserGel(gel);
}
/** Une phrase à lire, qui n'est pas un état. */
function annoncer(texte) {
  if (pont) return pont.message(texte);
  ecrire("", LIRE); // deux fois la même phrase : un vide entre les deux, pour qu'on la revoie
  setTimeout(() => ecrire(texte, LIRE), 150);
}

const tous = () => api.getSceneElementsIncludingDeleted();
const formulaire = (url, champs) => fetch(url, { method: "POST", body: new URLSearchParams({ ...champs, _csrf: csrf }) });

// --- Fusion ------------------------------------------------------------

const synchro = creerSynchro();
/** Objets reçus pendant que je modifie le même : repris une fois ma main levée. */
const differes = new Map();
const enMain = () => {
  const { editingTextElement, resizingElement, newElement } = api.getAppState();
  return [editingTextElement?.id, resizingElement?.id, newElement?.id];
};

/** Un objet se dessine ou s'agrandit en ce moment. */
const enGeste = () => {
  const { newElement, multiElement, isResizing } = api.getAppState();
  return Boolean(newElement || multiElement || isResizing);
};

/** Un objet supprimé n'arrive qu'avec sa marque : le reste vient de la page. */
function enElements(objets, locaux) {
  const ici = new Map(locaux.map((e) => [e.id, e]));
  return [
    ...restoreElements(objets.filter((o) => !o.isDeleted), null),
    ...objets.filter((o) => o.isDeleted && ici.has(o.id)).map((o) => ({ ...ici.get(o.id), ...o })),
  ];
}

function afficher(elements) {
  api.updateScene({ elements, captureUpdate: CaptureUpdateAction.NEVER });
}

function fusionner(objets, locaux = tous()) {
  const main = enMain();
  for (const o of objets) if (main.includes(o.id)) differes.set(o.id, o);
  afficher(reconcileElements(locaux, enElements(objets, locaux), api.getAppState()));
}

const REFUS = {
  plein: "Tableau plein : le dernier ajout n'a pas été gardé",
  grand: "Objet trop grand (20 000 px au plus) ou trait trop fin : dernier changement annulé",
  objet: "Cet objet n'est pas accepté dans un tableau",
};

/** Le serveur n'a pas pris ces objets de l'envoi `n` : sa version, ou rien. */
function rendre(ids, objets, raison, n) {
  const perdus = synchro.refuser(ids, objets, n);
  if (!perdus.length) return;
  if (raison === "objet" && tous().some((e) => perdus.includes(e.id) && tropGrand(e))) raison = "grand";
  fusionner(
    objets.filter((o) => perdus.includes(o.id)),
    tous().filter((e) => !perdus.includes(e.id)),
  );
  annoncer(REFUS[raison] ?? REFUS.objet);
}

// --- Direct ------------------------------------------------------------

let ws = null;
let pret = false;
let essais = 0;
let reprise = 0;
let minuteur = 0;
let reponse = 0;
let fini = false;
let plein = false; // « complet » : ce n'est pas une coupure

function envoyer() {
  minuteur = 0;
  if (!pret || !api) return;
  if (differes.size && !enMain().some((e) => differes.has(e))) {
    const repris = [...differes.values()];
    differes.clear();
    fusionner(repris);
  }
  // Un objet trop grand attend la fin du geste : il a le temps de rapetisser, et
  // sa réponse ne coupe pas la main. Le serveur rend alors la version d'avant.
  const { lots, trop } = synchro.preparer(enGeste() ? tous().filter((e) => !tropGrand(e)) : tous());
  for (const lot of lots) {
    ws.send(lot.corps);
    reponse ||= setTimeout(() => ws.close(), REPONSE);
    dire("en_cours");
  }
  if (trop.length) {
    rendre(trop, [], "plein");
    ws.close(); // Le retour rend la version que le serveur a déjà.
  }
}

const bientot = () => (minuteur ||= setTimeout(envoyer, ENVOI));

/** Le tableau du serveur à l'écran, avec ce que la page lui doit encore : à l'accueil, et pour le dessin d'un tableau complet. */
function afficherServeur(objets) {
  const premier = !tous().length;
  fusionner(objets, synchro.accueillir(objets, tous()));
  if (premier) api.scrollToContent(undefined, { fitToContent: true });
}

function finir(valeur) {
  fini = true;
  pret = false;
  if (valeur === "session") garder();
  else oublier();
  figer(true);
  dire(valeur, LIRE);
}

// App iPhone : ce qui n'est pas enregistré survit à une page rechargée dans la
// même vue web (billet périmé, processus tué par iOS). Son stockage est en
// mémoire et disparaît avec elle. Sur le site, rien n'est gardé.
const CLE = `tableau-${id}`;
let repris = !pont;
let garderPlusTard = 0;
function garder() {
  clearTimeout(garderPlusTard);
  garderPlusTard = 0;
  if (!pont || !repris) return;
  const restants = synchro.restants(tous());
  try {
    if (restants.length) localStorage.setItem(CLE, JSON.stringify(restants));
    else localStorage.removeItem(CLE);
  } catch {
    // Plein ou refusé : la page garde ses objets, comme sur le site.
  }
}
/** Plus d'accès au tableau : rien n'en reste dans la vue web. */
function oublier() {
  if (!pont) return;
  repris = false; // garder() ne range plus rien
  try {
    localStorage.removeItem(CLE);
  } catch {
    // Stockage refusé : il n'y avait rien.
  }
}
function reprendre() {
  if (repris) return;
  try {
    const restants = JSON.parse(localStorage.getItem(CLE) ?? "[]");
    if (restants.length) afficher(restoreElements(restants, null));
  } catch {
    // Illisible : on repart du serveur.
  }
  repris = true;
}

// Dans l'app, la session n'ouvre que la page elle-même.
const sonder = () =>
  pont ? fetch(location.pathname, { cache: "no-store" }) : fetch(`${adresse}/export`, { method: "HEAD" });

function connecter() {
  clearTimeout(reprise);
  if (fini || (ws && ws.readyState <= WebSocket.OPEN)) return;
  const url = new URL(`${adresse}/live`, location.href);
  url.protocol = url.protocol.replace("http", "ws");
  const canal = (ws = new WebSocket(url));
  let accueilli = false;
  plein = false;
  canal.onmessage = ({ data }) => {
    const m = JSON.parse(data);
    if (m.type === "accueil") {
      accueilli = pret = true;
      essais = 0;
      differes.clear();
      afficherServeur(m.objets);
      montrerPresents(m.presents, m.moi);
      montrerTitre(m.titre);
      figer(false);
      dire("enregistre");
      envoyer();
      pont?.pret();
    } else recevoir(m);
  };
  canal.onclose = async () => {
    pret = false;
    clearTimeout(reponse);
    reponse = 0;
    if (fini) return;
    if (!plein) dire("hors_ligne");
    garder();
    // Un refus à l'ouverture ne dit pas pourquoi : la page, si.
    if (!accueilli) {
      const page = await sonder().catch(() => null);
      if (page?.status === 404) return finir("partie");
      if (page && (page.redirected || page.status === 401 || (pont && page.status === 403))) return finir("session");
    }
    reprise = setTimeout(connecter, Math.min(1000 * 2 ** essais++, 15000));
  };
}

let moi = 0;
function recevoir(m) {
  if (m.type === "objets") {
    synchro.recevoir(m.objets);
    fusionner(m.objets);
  } else if (m.type === "enregistre") {
    clearTimeout(reponse);
    reponse = 0;
    synchro.confirmer(m.n);
    if (!synchro.enAttente(tous())) dire("enregistre");
    garder();
  } else if (m.type === "refus") rendre(m.ids, m.objets, m.raison, m.n);
  else if (m.type === "presents") montrerPresents(m.presents, moi);
  else if (m.type === "curseur") curseur(m);
  else if (m.type === "titre") montrerTitre(m.titre);
  else if (m.type === "parti") finir("partie");
  else if (m.type === "complet") {
    figer(true);
    plein = true;
    essais = 4;
    // Sans dessin (compte qui a déjà toutes ses pages, mémoire pleine) : l'attente seule.
    if (!Array.isArray(m.objets)) return dire("complet");
    afficherServeur(m.objets);
    montrerTitre(m.titre);
    if (pont) dire("complet");
    else ecrire(ETATS.regard);
    pont?.pret();
  }
}

// --- Les autres ---------------------------------------------------------

const autres = new Map(); // page → { username, pointer }

function montrerPresents(liste, page) {
  moi = page;
  const ici = new Set(liste.map((p) => String(p.id)));
  for (const cle of autres.keys()) if (!ici.has(cle)) autres.delete(cle);
  for (const p of liste) if (p.id !== moi) autres.set(String(p.id), { ...autres.get(String(p.id)), username: p.nom });
  api.updateScene({ collaborators: new Map(autres) });
  if (pont) return pont.pairs(liste.filter((p) => p.id !== moi));
  presents.replaceChildren(
    ...liste.filter((p) => p.id !== moi).map((p) => {
      const rond = document.createElement("span");
      rond.className = "avatar";
      rond.dataset.accent = p.couleur;
      rond.title = p.nom;
      rond.setAttribute("role", "img");
      rond.setAttribute("aria-label", p.nom);
      rond.textContent = p.initiales;
      // La couleur du curseur de cette personne dans le dessin.
      rond.style.setProperty("--teinte", teinteCurseur(p.id));
      return rond;
    }),
  );
}

function curseur({ page, x, y }) {
  const autre = autres.get(String(page));
  if (!autre) return;
  autres.set(String(page), { ...autre, pointer: { x, y, tool: "pointer" } });
  api.updateScene({ collaborators: new Map(autres) });
}

let dernierCurseur = 0;
function monCurseur({ pointer }) {
  const maintenant = Date.now();
  if (!pret || !autres.size || maintenant - dernierCurseur < CURSEUR) return;
  dernierCurseur = maintenant;
  ws.send(JSON.stringify({ type: "curseur", x: pointer.x, y: pointer.y }));
}

// --- Titre, post-it, tâche ------------------------------------------------

function montrerTitre(texte) {
  if (pont) return pont.titre(texte || "Sans titre");
  if (document.activeElement === titre) return;
  titre.value = texte || "Sans titre";
  document.title = document.title.replace(/^.*(?= · )/, () => titre.value);
}
titre?.addEventListener("keydown", (e) => e.key === "Enter" && titre.blur());
// « Sans titre » n'est pas un vrai titre : on écrit par-dessus.
titre?.addEventListener("focus", () => titre.value === "Sans titre" && titre.select());
titre?.addEventListener("change", async () => {
  const r = await formulaire(adresse, { titre: titre.value }).catch(() => null);
  if (!r?.ok) annoncer("Le titre n'est pas enregistré : réessaie");
});

document.querySelector("[data-postit]")?.addEventListener("click", postit);
/** Faux : on ne peut pas dessiner en ce moment. */
function postit() {
  if (gele) return false;
  const milieu = viewportCoordsToSceneCoords({ clientX: innerWidth / 2, clientY: innerHeight / 2 }, api.getAppState());
  // Un deuxième toucher ne pose pas le post-it pile sur le premier.
  const d = decalage(tous(), milieu.x - 90, milieu.y - 90);
  const nouveaux = convertToExcalidrawElements([
    {
      type: "rectangle",
      x: milieu.x - 90 + d,
      y: milieu.y - 90 + d,
      width: 180,
      height: 180,
      backgroundColor: "#ffec99",
      strokeColor: "#1e1e1e",
      strokeWidth: 1,
      fillStyle: "solid",
      roughness: 0,
      label: { text: "Post-it", fontSize: 20 },
    },
  ]);
  api.updateScene({
    elements: [...tous(), ...nouveaux],
    appState: { selectedElementIds: { [nouveaux[0].id]: true } },
    captureUpdate: CaptureUpdateAction.IMMEDIATELY,
  });
  return true;
}

/** L'app passe à l'arrière-plan, ou ferme : tout part. Vrai si tout est rangé. */
async function enregistrer() {
  if (!api || lectureSeule) return true;
  envoyer();
  garder();
  for (const fin = Date.now() + RANGER; synchro.enAttente(tous()) && Date.now() < fin; ) await new Promise((r) => setTimeout(r, 100));
  return !synchro.enAttente(tous());
}

/** Ferme le clavier (le texte en cours est gardé), puis enregistre. */
async function terminer() {
  document.activeElement?.blur();
  await new Promise((r) => setTimeout(r, 50));
  return enregistrer();
}

/** Le texte des objets choisis, celui d'un post-it compris. */
function texteChoisi(elements, { selectedElementIds: choix }) {
  return elements
    .filter((e) => e.type === "text" && !e.isDeleted && (choix[e.id] || choix[e.containerId]))
    .map((e) => e.originalText || e.text)
    .join(" ")
    .replace(/\s+/g, " ")
    .trim();
}
boutonTache?.addEventListener("click", async () => {
  const title = texteChoisi(tous(), api.getAppState());
  if (!title) return;
  const r = await formulaire("/tasks/quick", { title, space_id: espace, next: adresse }).catch(() => null);
  annoncer(r?.ok ? "Tâche créée" : "La tâche n'est pas créée : réessaie");
});

// --- Page ----------------------------------------------------------------

// Un fichier lâché sur le tableau le remplacerait : pas d'import en version 1.
for (const geste of ["dragover", "drop"]) {
  addEventListener(geste, (e) => e.dataTransfer?.types.includes("Files") && (e.preventDefault(), e.stopPropagation()), true);
}
if (!lectureSeule) {
  addEventListener("online", connecter);
  document.addEventListener("visibilitychange", () => (document.hidden ? envoyer() : connecter()));
  addEventListener("pagehide", () => {
    envoyer();
    if (api) garder();
  });
  if (!pont) addEventListener("beforeunload", (e) => api && !fini && synchro.enAttente(tous()) && e.preventDefault());
}

// Tout effacer effacerait le travail de tous : retiré du menu, et du raccourci
// (Ctrl ou ⌘ + Suppr), qu'Excalidraw garde même avec `clearCanvas: false`.
addEventListener(
  "keydown",
  (e) => {
    if (!(e.ctrlKey || e.metaKey) || !["Backspace", "Delete"].includes(e.key)) return;
    if (!e.target.closest?.("input, textarea")) e.stopPropagation();
  },
  true,
);

let choix = 0;
const sombre = matchMedia("(prefers-color-scheme: dark)");
const theme = () => document.documentElement.dataset.theme || (sombre.matches ? "dark" : "light");

async function ouvrir(prete) {
  if (api) return;
  api = prete;
  // Excalidraw pose sa scène de départ, vide, un peu après : la nôtre ensuite.
  do await new Promise((r) => setTimeout(r, 20));
  while (api.getAppState().isLoading);
  await chargerPolices();
  if (!lectureSeule) {
    reprendre();
    return connecter();
  }
  const r = await fetch(`${adresse}/export`).catch(() => null);
  if (!r?.ok) {
    dire(r?.status === 404 ? "partie" : r?.status === 401 ? "session" : "hors_ligne");
    return annoncer("Le tableau ne s'est pas chargé : rouvre-le");
  }
  afficher(restoreElements((await r.json()).elements, null));
  api.scrollToContent(undefined, { fitToContent: true });
  dire("lecture_seule");
  pont?.pret();
}

function Tableau() {
  const [fige, setFige] = useState(true);
  const [couleurs, setCouleurs] = useState(theme);
  poserGel = setFige;
  sombre.onchange = () => setCouleurs(theme());
  return (
    <Excalidraw
      excalidrawAPI={ouvrir}
      langCode="fr-FR"
      theme={couleurs}
      viewModeEnabled={fige}
      isCollaborating={!lectureSeule}
      aiEnabled={false}
      validateEmbeddable={false}
      onPointerUpdate={monCurseur}
      onLinkOpen={(objet, evenement) => {
        if (!pont) return;
        evenement.preventDefault();
        pont.lien(objet.link);
      }}
      // Ni image ni fichier collés : le serveur les refuserait.
      onPaste={(_, e) => !e?.clipboardData?.files.length}
      onChange={(elements, appState) => {
        bientot();
        if (boutonTache) boutonTache.disabled = !texteChoisi(elements, appState);
        if (pont) {
          garderPlusTard ||= setTimeout(garder, 1000);
          const ecrit = Boolean(appState.editingTextElement);
          pont.clavier(ecrit);
          // Pendant la frappe, pas un message par lettre ; à la fin, tout de suite.
          clearTimeout(choix);
          const texte = texteChoisi(elements, appState);
          if (ecrit) choix = setTimeout(() => pont.selection(texte), CHOIX);
          else pont.selection(texte);
        }
      }}
      UIOptions={{
        canvasActions: { loadScene: false, saveToActiveFile: false, toggleTheme: false, changeViewBackgroundColor: false, clearCanvas: false },
        tools: { image: false },
      }}
    >
      <MainMenu>
        {/* Dans l'app, pas de menu (tableau.css) : une zone web ne télécharge pas. */}
        <MainMenu.DefaultItems.SaveAsImage />
        <MainMenu.DefaultItems.Export />
        <MainMenu.DefaultItems.Help />
      </MainMenu>
    </Excalidraw>
  );
}

createRoot(zone).render(<Tableau />);
