// La page du panneau : lit /etat toutes les 3 secondes tant qu'elle est visible, arrête un travail,
// et demande une action sur un conteneur, signée avec Face ID (l'agent du serveur vérifie).
// Tout texte venu du serveur passe par textContent (jamais innerHTML).
const $ = (id) => document.getElementById(id);

const ROLES = {
  dashu: ["Survol", "L’application, app.survol.dev"],
  memoire: ["Mémoire", "Les notes de Claude"],
  portfolio: ["Portfolio", "remim.me"],
  atelier: ["Atelier", "Claude Code"],
  toca: ["Toca", "Maquette de Toca"],
  hermes: ["Hermès", "Plus utilisé"],
};
const COMMANDES = [
  ["Reconnecter Claude quand la connexion expire", "atelier", "atelier-connexion compte1"],
  ["Remplacer le jeton GitHub de la CI", "atelier", "atelier-secret GITHUB_TOKEN"],
  ["Épingler une note de la mémoire", "memoire", "memoire-epingler <note>"],
  ["Voir tous les conteneurs", "serveur Proxmox", "pct list"],
  ["Accepter la clé Face ID du panneau", "serveur Proxmox", "/usr/local/lib/panneau/panneau-agent cle"],
  ["Entrer dans l’atelier", "serveur Proxmox", "pct enter 123"],
  ["Rendre au disque la place libérée par l’atelier", "serveur Proxmox", "pct fstrim 123"],
  ["Lire le journal du panneau", "serveur Proxmox", "journalctl -u panneau-agent -u panneau-web -n 50"],
];
// Le bouton, la question, ce qui se passe, puis le résultat.
const ACTIONS = {
  redemarrer: ["Redémarrer", "Redémarrer", "Le conteneur s’éteint puis se rallume. Il ne répond plus pendant une minute environ.", "Redémarrage de", "redémarré"],
  sauvegarder: ["Sauvegarder", "Sauvegarder", "Une sauvegarde de plus est faite maintenant. Rien n’est effacé et rien ne s’arrête.", "Sauvegarde de", "sauvegardé"],
  "mettre-a-jour": ["Mettre à jour", "Mettre à jour", "La dernière version dont les essais sont verts est installée. Une sauvegarde est faite avant.", "Mise à jour de", "mis à jour"],
};
const LIEUX = { atelier: "dans l’atelier", pc: "sur le PC gaming" };
const LOURD = 1.5 * 2 ** 30;

let etat = null;
let dernier = "";
const enArret = new Set();

function el(balise, props = {}, ...enfants) {
  const e = Object.assign(document.createElement(balise), props);
  e.append(...enfants);
  return e;
}
const go = (octets) => {
  const g = octets / 2 ** 30;
  return String(g >= 10 ? Math.round(g) : Number(g.toFixed(1))).replace(".", ",") + " Go";
};
function duree(s) {
  if (s < 60) return s + " s";
  if (s < 3600) return Math.floor(s / 60) + " min";
  if (s < 86400) return Math.floor(s / 3600) + " h " + String(Math.floor((s % 3600) / 60)).padStart(2, "0");
  const j = Math.floor(s / 86400);
  return j + (j > 1 ? " jours" : " jour");
}
const pourcent = (v) => (v == null ? "…" : Math.round(v) + " %");

function jauge(nom, valeur, part, sur) {
  const m = el("meter", { min: 0, max: 100, value: part || 0, className: part >= 85 ? "haut" : "" });
  m.setAttribute("aria-label", nom);
  return el("div", {}, el("dt", { textContent: nom }), el("dd", {},
    el("span", { className: "valeur", textContent: valeur }), m, el("small", { textContent: sur })));
}

function machine(nom, detail, jauges) {
  return el("article", { className: "carte" }, el("h3", { textContent: nom }), el("p", { className: "doux petit", textContent: detail }),
    ...(jauges.length ? [el("dl", { className: "jauges" }, ...jauges)] : []));
}

function dessinerMachines(h, pc) {
  const serveur = machine("Serveur", "Proxmox, allumé depuis " + duree(h.depuis), [
    jauge("Processeur", pourcent(h.cpu), h.cpu, h.fils + " fils"),
    jauge("Mémoire", go(h.memoire), (100 * h.memoire) / h.memoire_max, "sur " + go(h.memoire_max)),
    ...h.disques.map((d) => jauge("Disque " + d.nom, go(d.pris), (100 * d.pris) / d.total, "sur " + go(d.total))),
  ]);
  const gaming = pc && (pc.joignable
    ? machine("PC gaming", "La part réservée à Claude, allumée depuis " + duree(pc.depuis), [
      jauge("Processeur", pourcent(pc.cpu), pc.cpu, pc.fils + " fils"),
      jauge("Mémoire", go(pc.memoire), (100 * pc.memoire) / pc.memoire_max, "sur " + go(pc.memoire_max)),
    ])
    : machine("PC gaming", pc.joignable === null ? "Lecture en cours…" : "Ne répond pas : éteint, ou réseau coupé.", []));
  $("machines").replaceChildren(serveur, ...(gaming ? [gaming] : []));
}

function dessinerConteneurs(liste) {
  $("conteneurs").replaceChildren(...liste.map((c) => {
    const [nom, role] = ROLES[c.nom] || [c.nom, ""];
    return el("article", { className: "conteneur" },
      el("div", { className: "nom" }, el("h3", { textContent: nom }), el("p", { className: "doux", textContent: [role, "n° " + c.id].filter(Boolean).join(", ") })),
      el("span", { className: "voyant" + (c.allume ? " allume" : ""), textContent: c.allume ? "Allumé" : "Éteint" }),
      el("span", { className: "chiffre", textContent: c.allume ? go(c.memoire) + " sur " + go(c.memoire_max) : "" }),
      el("span", { className: "chiffre", textContent: c.allume ? "Processeur " + pourcent(c.cpu) : "" }),
      el("span", { className: "chiffre", textContent: c.allume && c.depuis != null ? "Depuis " + duree(c.depuis) : "" }),
      ...(etat.face && c.allume ? [el("div", { className: "gestes" }, ...c.actions.filter((a) => ACTIONS[a]).map((a) => boutonAction(a, c, nom)))] : []));
  }));
}

const b64u = (octets) => btoa(String.fromCharCode(...new Uint8Array(octets))).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
const deB64u = (texte) => Uint8Array.from(atob(texte.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
const envoyer = (chemin, mots) => appeler(chemin, { method: "POST", ...(mots && { body: JSON.stringify(mots) }) });
const erreurFace = (e) => (e.name === "NotAllowedError" ? "Face ID a été annulé" : e.message);

function boutonAction(action, c, nom) {
  const [texte, question, effet] = ACTIONS[action];
  const b = el("button", { type: "button", className: "b", textContent: texte, disabled: !!etat.action?.en_cours });
  b.dataset.cle = action + c.id;
  b.setAttribute("aria-label", texte + " : " + nom);
  b.addEventListener("click", async () => {
    dire("");
    try {
      // Le défi d'abord : après le Oui, Face ID doit s'ouvrir tout de suite (iOS veut le geste).
      const d = await envoyer("/defi/" + action + "/" + c.id);
      const suite = action === "redemarrer" && c.nom === "atelier" ? " Ce que Claude est en train de faire s’arrête." : "";
      if (!(await demander(question + " " + nom + " ?", effet + suite, texte))) return;
      const r = (await navigator.credentials.get({ publicKey: {
        challenge: deB64u(d.defi), rpId: location.hostname, userVerification: "required", timeout: 120000,
        allowCredentials: [{ type: "public-key", id: deB64u(d.cle) }],
      } })).response;
      await envoyer("/signer", [b64u(r.clientDataJSON), b64u(r.authenticatorData), b64u(r.signature)]);
      await lire();
    } catch (e) {
      dire(texte + " : " + erreurFace(e) + ".", true);
    }
  });
  return b;
}

function dessinerAction(a) {
  $("face").hidden = etat.face;
  if (!a) return;
  const nom = (ROLES[a.nom] || [a.nom])[0], [, , , encours, fait] = ACTIONS[a.action];
  const heure = new Date(a.heure * 1000).toLocaleTimeString("fr-FR", { hour: "2-digit", minute: "2-digit" });
  const texte = a.en_cours ? encours + " " + nom + " en cours…"
    : a.ok ? nom + " " + fait + " à " + heure + "." : encours + " " + nom + " : raté à " + heure + (a.message ? " (" + a.message + ")." : ".");
  // role=status : n'annoncer que ce qui change.
  if ($("action").textContent !== texte) $("action").textContent = texte;
  $("action").classList.toggle("rate", a.ok === false);
}

async function activerFace() {
  dire("");
  try {
    const { defi } = await envoyer("/cle-defi");
    const c = await navigator.credentials.create({ publicKey: {
      rp: { id: location.hostname, name: "Homelab" },
      user: { id: crypto.getRandomValues(new Uint8Array(16)), name: "panneau", displayName: "Panneau du homelab" },
      challenge: deB64u(defi), pubKeyCredParams: [{ type: "public-key", alg: -7 }],
      authenticatorSelection: { residentKey: "preferred", userVerification: "required" }, attestation: "none", timeout: 120000,
    } });
    const r = await envoyer("/cle", [b64u(c.response.clientDataJSON), b64u(c.response.getPublicKey()), b64u(c.rawId)]);
    $("face-texte").replaceChildren("Dernière étape, dans la console du serveur Proxmox (10 minutes au plus) : lance ",
      el("code", { textContent: "/usr/local/lib/panneau/panneau-agent cle" }), " et vérifie que l’empreinte est bien ", el("strong", { textContent: r.empreinte }), ".");
  } catch (e) {
    dire("Activer Face ID : " + erreurFace(e) + ".", true);
  }
}

function boutonArret(t) {
  const b = el("button", { type: "button", className: "b stop", textContent: enArret.has(t.id) ? "Arrêt…" : "Arrêter", disabled: enArret.has(t.id) });
  b.dataset.cle = t.id;
  b.setAttribute("aria-label", "Arrêter : " + t.nom);
  b.addEventListener("click", async () => {
    const texte = t.session
      ? "La session et tout ce qu’elle a lancé s’arrêtent. Elle redémarre seule au bout de 30 secondes, avec la conversation."
      : "Le travail s’arrête tout de suite. Le code déjà enregistré ne bouge pas.";
    if (await demander("Arrêter « " + t.nom + " » ?", texte, "Arrêter")) arreter([t]);
  });
  return b;
}

function dessinerTravaux(liste) {
  const ouverts = liste.filter((t) => !t.session);
  document.querySelector('[data-vue="travaux"]').textContent = "En cours" + (ouverts.length ? " (" + ouverts.length + ")" : "");
  $("resume").textContent = ouverts.length ? "Ce que Claude a lancé, sur le PC et dans l’atelier." : "Claude n’a aucun travail en cours.";
  $("tout").hidden = !ouverts.length;
  $("liste-travaux").replaceChildren(...liste.map((t) => el("article", { className: "carte travail" },
    el("div", { className: "nom" }, el("h3", { textContent: t.nom }), el("p", { className: "doux petit", textContent: t.lieu === "pc" ? "PC gaming" : "Atelier" }), el("code", { textContent: t.commande })),
    el("div", { className: "mesure" }, el("span", { textContent: "Mémoire" }), el("b", { textContent: go(t.memoire) })),
    el("div", { className: "mesure" }, el("span", { textContent: "Depuis" }), el("b", { textContent: duree(t.depuis) })),
    boutonArret(t))));

  const gros = ouverts.find((t) => t.memoire >= LOURD);
  $("lourd").hidden = !gros;
  if (gros) {
    $("lourd").replaceChildren(el("div", {}, el("strong", { textContent: gros.nom + " " + LIEUX[gros.lieu] + " depuis " + duree(gros.depuis) }),
      el("p", { className: "doux petit", textContent: go(gros.memoire) + " de mémoire pris par ce travail." })), boutonArret(gros));
  }
}

function dessiner() {
  // Rien n'a changé à l'écran : le clavier et le lecteur d'écran gardent leur place.
  const vu = JSON.stringify([etat, [...enArret]]);
  if (vu === dernier) return;
  dernier = vu;
  const actif = document.activeElement;
  const cle = actif?.dataset.cle, zone = actif?.closest("[id]")?.id;
  dessinerMachines(etat.hote, etat.pc);
  dessinerConteneurs(etat.conteneurs);
  dessinerAction(etat.action);
  dessinerTravaux(etat.travaux);
  if (cle && zone) $(zone)?.querySelector('[data-cle="' + CSS.escape(cle) + '"]')?.focus();
}

async function appeler(chemin, options) {
  const r = await fetch(chemin, { cache: "no-store", signal: AbortSignal.timeout(25000), ...options });
  const corps = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(corps.erreur || "le serveur a répondu " + r.status);
  return corps;
}

async function lire() {
  try {
    etat = await appeler("/etat");
    $("panne").hidden = true;
    dessiner();
  } catch (e) {
    $("panne").textContent = "Pas de nouvelles du serveur" + (etat ? " : l’état affiché date de " + new Date(etat.heure * 1000).toLocaleTimeString("fr-FR") + "." : ".") + " Vérifie que Tailscale est allumé.";
    $("panne").hidden = false;
  }
}

function dire(texte, rate = false) {
  $("message").textContent = texte;
  $("message").className = rate ? "rate" : "";
}

async function arreter(liste) {
  dire("");
  liste.forEach((t) => enArret.add(t.id));
  dessiner();
  const rates = (await Promise.allSettled(liste.map((t) => appeler("/arreter/" + t.id, { method: "POST" })))).filter((r) => r.status === "rejected");
  liste.forEach((t) => enArret.delete(t.id));
  await lire();
  dessiner();
  if (rates.length) dire("Arrêt raté : " + rates[0].reason.message + ".", true);
  else dire(liste.length > 1 ? "Tout est arrêté." : "« " + liste[0].nom + " » est arrêté.");
}

function demander(titre, texte, oui) {
  const d = $("demande");
  $("demande-titre").textContent = titre;
  $("demande-texte").textContent = texte;
  $("demande-oui").textContent = oui;
  d.returnValue = "";
  d.showModal();
  return new Promise((fini) => d.addEventListener("close", () => fini(d.returnValue === "oui"), { once: true }));
}

function dessinerCommandes() {
  const mot = $("cherche").value.trim().toLowerCase();
  const vues = COMMANDES.filter((c) => c.join(" ").toLowerCase().includes(mot));
  $("liste-commandes").replaceChildren(...(vues.length ? vues.map(([but, ou, texte]) => {
    const b = el("button", { type: "button", className: "b", textContent: "Copier" });
    b.setAttribute("aria-label", "Copier : " + but);
    b.addEventListener("click", async () => {
      try {
        await navigator.clipboard.writeText(texte);
        b.textContent = "Copié";
      } catch {
        b.textContent = "À copier à la main";
      }
      setTimeout(() => (b.textContent = "Copier"), 2000);
    });
    return el("div", { className: "commande" },
      el("div", { className: "nom" }, el("p", { textContent: but }), el("span", { className: "doux petit", textContent: "Console : " + ou })),
      el("code", { textContent: texte }), b);
  }) : [el("p", { className: "vide", textContent: "Aucune commande ne contient ce mot." })]));
}

for (const b of document.querySelectorAll("[data-vue]")) {
  b.addEventListener("click", () => {
    for (const a of document.querySelectorAll("[data-vue]")) {
      a.setAttribute("aria-pressed", a === b);
      $(a.dataset.vue).hidden = a !== b;
    }
    dire("");
  });
}
$("face-activer").addEventListener("click", activerFace);
$("cherche").addEventListener("input", dessinerCommandes);
$("tout").addEventListener("click", async () => {
  const liste = etat.travaux.filter((t) => !t.session);
  if (await demander("Tout arrêter ?", "Tous les travaux lancés par Claude, sur le PC et dans l’atelier, s’arrêtent. Tes conteneurs et la session Claude restent allumés.", "Tout arrêter")) arreter(liste);
});

dessinerCommandes();
(async function boucle() {
  if (!document.hidden) await lire();
  setTimeout(boucle, 3000);
})();
document.addEventListener("visibilitychange", () => document.hidden || lire());
