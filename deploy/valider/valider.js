"use strict";
// Page de validation des mises à jour de dashu (SPEC, « La page de
// validation » et « Enregistrer la passkey »). Servie par GitHub Pages à
// https://valider.dashu.dev, depuis un dépôt à part : dashu ne choisit ni
// le texte affiché ni le challenge. Aucune dépendance, aucun script ni style
// en ligne (CSP de la balise <meta>), aucun innerHTML : tout le texte venu de
// la demande passe par textContent.
//
// Deux parcours, choisis par l'adresse :
//   #<id>               valider une demande : Oui (Face ID) ou Non ;
//   #enregistrer=<id>   créer la passkey et montrer son empreinte.

// ---------- Constantes (une autre installation les change ici) ----------

const APP = "https://app.dashu.dev";
const RPID = "valider.dashu.dev";
const DEPOT = "moreauremi/dashu";
// Les trois fichiers de la page, dans l'ordre de l'empreinte du pied.
// « ./ » est index.html, tel que le navigateur l'a chargé.
const FICHIERS = ["./", "valider.js", "valider.css"];
const MAX_OCTETS = 16384;
// Une publication sociale porte son image (base64) : 6 Mio au plus.
const MAX_SOCIAL = 6 * 1024 * 1024;

const ACTIONS = {
  memoire: "Mémoire : memoire-update, dans le conteneur memoire.",
  dashu: "dashu : dashu-update, dans le conteneur dashu (quelques secondes de coupure).",
  atelier: "Atelier : creer.sh en root sur l'hôte Proxmox ; Chat (1) et Chat (2) sont coupés.",
  portfolio: "Portfolio : main avance jusqu'à ce commit (avance rapide seulement), puis portfolio-deploy republie remim.me.",
  social: "Réseaux sociaux : le gardien des clés publie cette image et ce texte sur Instagram, puis sur la page Facebook de Survol. C'est public et définitif.",
};
// Une publication du portfolio (décision de Rémi du 14 décembre 2026) : dépôt
// « portfolio » (le dépôt git du conteneur, pas GitHub), action portfolio
// seule, ni CI, ni deploy/, ni lien.
const PORTFOLIO = "portfolio";
// Une publication sur les réseaux sociaux (décision de Rémi du 17 décembre
// 2026) : dépôt « social », action social seule ; commit = empreinte SHA-256
// (64 caractères) de l'image et du texte, texte montré en entier.
const SOCIAL = "social";
const TEXTE_MAX = 8192;
const IMAGE_MAX = 4000000;
const PROFIL_MAX = 200000;
// Instagram : rapport largeur / hauteur de 4:5 à 1.91:1 (doc Meta, IG User
// Media, « Image Specifications », lue le 17 décembre 2026).
const RATIO_MIN = 4 / 5;
const RATIO_MAX = 1.91;
const ETATS = {
  added: "ajouté", removed: "supprimé", modified: "modifié", renamed: "renommé",
  copied: "copié", changed: "changé", unchanged: "inchangé", autre: "autre",
};
const PORTEES = {
  hote: "s'exécute en root sur l'hôte Proxmox",
  atelier: "conteneur atelier",
  dashu: "conteneur dashu",
  memoire: "conteneur memoire",
  autre: "ne s'installe pas par cette mise à jour",
};

// Début fixe (DER) de la SPKI d'une clé P-256, avec l'octet 0x04 du point
// non compressé ; puis x et y, 64 octets : 91 en tout.
const SPKI_P256 = [
  0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01,
  0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00, 0x04,
];
// Clé COSE ES256 d'un attestationObject, jusqu'à x (32 octets) ; puis
// 0x22 0x58 0x20 et y (32 octets).
const COSE_X = [0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01, 0x21, 0x58, 0x20];
const COSE_Y = [0x22, 0x58, 0x20];

// Contrôles (C0, C1), caractères invisibles de format (sens d'écriture,
// largeur nulle), séparateurs de ligne, substituts isolés, usage privé.
const SUSPECT = /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Cs}\p{Co}]/u;

// ---------- Outils ----------

class Refus extends Error {}
const refus = (message) => {
  throw new Refus(message);
};
const $ = (id) => document.getElementById(id);
const el = (tag, texte, classe) => {
  const e = document.createElement(tag);
  if (texte !== undefined) e.textContent = texte;
  if (classe) e.className = classe;
  return e;
};

function message(texte, erreur) {
  const m = $("message");
  m.textContent = texte;
  m.className = erreur === true ? "erreur" : erreur || "";
}

const hex = (octets) => Array.from(octets, (b) => b.toString(16).padStart(2, "0")).join("");
const groupes = (texte, n) => texte.slice(0, n).match(/.{4}/g).join(" ");
const b64u = (octets) =>
  btoa(String.fromCharCode(...new Uint8Array(octets)))
    .replace(/\+/g, "-")
    .replace(/\//g, "_")
    .replace(/=+$/, "");
const sha256 = async (octets) => new Uint8Array(await crypto.subtle.digest("SHA-256", octets));
const egal = (a, b) => a.length === b.length && a.every((x, i) => x === b[i]);

// ---------- La demande, vérifiée champ par champ ----------

const forme = (nom, ok) => ok || refus(`Demande mal formée : ${nom}.`);
const objet = (v) => v !== null && typeof v === "object" && !Array.isArray(v);
const entier = (v) => Number.isSafeInteger(v) && v >= 0;
const hex40 = (v) => typeof v === "string" && /^[0-9a-f]{40}$/.test(v);
const hex64 = (v) => typeof v === "string" && /^[0-9a-f]{64}$/.test(v);
// base64 classique, au plus de quoi écrire max octets.
const base64 = (v, max) =>
  typeof v === "string" && v.length <= Math.ceil(max / 3) * 4 && v.length % 4 === 0 && /^[A-Za-z0-9+/]*={0,2}$/.test(v);
const deBase64 = (v) => Uint8Array.from(atob(v), (c) => c.charCodeAt(0));
const jpeg = (o) => o.length >= 3 && o[0] === 0xff && o[1] === 0xd8 && o[2] === 0xff;
const texte = (nom, v, max, min = 0) => {
  forme(nom, typeof v === "string" && v.length >= min && v.length <= max);
  if (SUSPECT.test(v)) {
    refus(`Caractère invisible ou de contrôle dans « ${nom} » : la page refuse d'afficher cette demande.`);
  }
  return v;
};

function lireJson(octets) {
  try {
    return JSON.parse(new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(octets));
  } catch {
    return refus("La réponse de dashu est illisible. Rien n'est affiché.");
  }
}

function lireDemande(octets, id) {
  const d = lireJson(octets);
  forme("objet attendu", objet(d));
  forme("version ou genre inconnus", d.v === 1 && d.genre === "demande");
  forme("identifiant autre que celui de l'adresse", d.id === id);
  forme("cree", entier(d.cree));
  forme("expire", entier(d.expire) && d.expire > d.cree);
  const portfolio = d.depot === PORTFOLIO;
  const social = d.depot === SOCIAL;
  forme("depot", d.depot === DEPOT || portfolio || social);
  // Au-delà de 16 Kio : seulement une publication sociale (son image).
  if (octets.length > (social ? MAX_SOCIAL : MAX_OCTETS)) refus("La réponse de dashu a une taille anormale. Rien n'est affiché.");
  texte("branche", d.branche, 64, 1);
  forme("branche", /^[A-Za-z0-9._/-]+$/.test(d.branche));
  forme("commit", social ? hex64(d.commit) : hex40(d.commit));
  forme("depuis", social ? d.depuis === "" : hex40(d.depuis));
  texte("titre", d.titre, 200);
  forme("run", entier(d.run));
  forme("actions", Array.isArray(d.actions) && d.actions.length >= 1 && d.actions.length <= 3);
  forme("actions", d.actions.every((a, i) => typeof a === "string" && Object.hasOwn(ACTIONS, a) && d.actions.indexOf(a) === i));
  // L'action portfolio va seule, et seulement avec le dépôt portfolio.
  forme("actions", portfolio === (d.actions.length === 1 && d.actions[0] === PORTFOLIO));
  forme("actions", portfolio || !d.actions.includes(PORTFOLIO));
  // De même pour social, avec le dépôt social.
  forme("actions", social === (d.actions.length === 1 && d.actions[0] === SOCIAL));
  forme("actions", social || !d.actions.includes(SOCIAL));
  forme("commits", Array.isArray(d.commits) && d.commits.length <= 20);
  for (const c of d.commits) {
    forme("commits", objet(c) && typeof c.sha === "string" && /^[0-9a-f]{7}$/.test(c.sha));
    texte("titre d'un commit", c.titre, 200);
  }
  forme("commits_total", entier(d.commits_total) && d.commits_total >= d.commits.length);
  forme("deploy", Array.isArray(d.deploy) && d.deploy.length <= 50);
  for (const f of d.deploy) {
    forme("deploy", objet(f) && entier(f.plus) && entier(f.moins));
    texte("nom de fichier", f.fichier, 200, 1);
    forme("deploy (état)", typeof f.etat === "string" && Object.hasOwn(ETATS, f.etat));
    forme("deploy (portée)", typeof f.portee === "string" && Object.hasOwn(PORTEES, f.portee));
  }
  forme("deploy_total", entier(d.deploy_total) && d.deploy_total >= d.deploy.length);
  forme("lien", portfolio || social ? d.lien === "" : d.lien === `https://github.com/${DEPOT}/compare/${d.depuis}...${d.commit}`);
  if (portfolio || social) forme("deploy", d.deploy_total === 0 && d.run === 0);
  if (social) {
    // Le texte publié : fins de ligne, tabulations et ZWJ (emojis composés)
    // permis, rien d'autre d'invisible ; le gardien filtre de même.
    forme("texte", typeof d.texte === "string" && d.texte.length >= 1 && d.texte.length <= TEXTE_MAX);
    if (SUSPECT.test(d.texte.replace(/[\n\t\u200d]/g, ""))) {
      refus("Caractère invisible ou de contrôle dans le texte : la page refuse d'afficher cette demande.");
    }
    forme("image", entier(d.image_octets) && d.image_octets >= 1 && d.image_octets <= IMAGE_MAX);
    forme("image", base64(d.image, IMAGE_MAX) && d.image.length >= 4);
    forme("profil", base64(d.profil, PROFIL_MAX));
    forme("compte", typeof d.compte === "string" && /^[A-Za-z0-9._]{1,30}$/.test(d.compte));
    // Reprise de la page seule : ce que le gardien sait d'Instagram et de la page.
    forme("reprise", d.reprise === false || (objet(d.reprise) && Object.keys(d.reprise).length === 2 &&
      ["confirme", "a-verifier"].includes(d.reprise.instagram) && ["echec", "inconnu"].includes(d.reprise.facebook)));
    forme("commits", d.commits.length === 0 && d.commits_total === 0);
  }
  if (Date.now() / 1000 >= d.expire) refus("Cette demande a expiré. Il n'y a rien à valider.");
  return d;
}

function lireEnregistrement(octets, id) {
  const d = lireJson(octets);
  forme("objet attendu", objet(d));
  forme("version ou genre inconnus", d.v === 1 && d.genre === "enregistrement");
  forme("identifiant autre que celui de l'adresse", d.id === id);
  forme("expire", entier(d.expire));
  forme("challenge", typeof d.challenge === "string" && /^[A-Za-z0-9_-]{43}$/.test(d.challenge));
  const challenge = Uint8Array.from(atob(d.challenge.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
  forme("challenge", challenge.length === 32 && b64u(challenge) === d.challenge);
  if (Date.now() / 1000 >= d.expire) refus("Cet enregistrement a expiré. Relance « dashu-valideur enregistrer ».");
  return challenge;
}

// « 22 h 40 », avec le jour s'il n'est pas aujourd'hui (heure de Paris).
function quand(secondes) {
  const fmt = (o) => new Intl.DateTimeFormat("fr-FR", { timeZone: "Europe/Paris", hourCycle: "h23", ...o });
  const date = new Date(secondes * 1000);
  const p = Object.fromEntries(fmt({ hour: "numeric", minute: "2-digit" }).formatToParts(date).map((x) => [x.type, x.value]));
  const heure = `${Number(p.hour)} h ${p.minute}`;
  const jour = (d) => fmt({ day: "numeric", month: "numeric", year: "numeric" }).format(d);
  return jour(date) === jour(new Date()) ? heure : `${heure}, le ${fmt({ day: "numeric", month: "long" }).format(date)}`;
}

// ---------- L'encadré (textContent seulement) ----------

function afficher(d) {
  const portfolio = d.depot === PORTFOLIO;
  const social = d.depot === SOCIAL;
  $("demande-titre").textContent = social
    ? `Instagram et Facebook : publier ${d.commit.slice(0, 12)} ?`
    : portfolio
      ? `Portfolio : publier ${d.commit.slice(0, 7)} ?`
      : `Mettre à jour vers ${d.commit.slice(0, 7)} ?`;
  $("commit-titre").textContent = d.titre;
  $("commit-sha").textContent = d.commit;
  $("ci").textContent = social
    ? `Image JPEG de ${d.image_octets} octets et texte, montrés ci-dessous tels qu'ils seront publiés ; cette page a recalculé leur empreinte SHA-256 (ci-dessus) : un fichier changé, et rien n'est publié.`
    : portfolio
      ? "Branche atelier du portfolio, en avance sur main (pas de CI)."
      : `CI verte, run n° ${d.run}`;
  $("actions").replaceChildren(...d.actions.map((a) => el("li", ACTIONS[a])));

  const n = d.commits_total;
  if (social) {
    // Le texte est dans l'aperçu, en entier.
    $("depuis").hidden = true;
    $("commits").hidden = true;
  } else {
    $("depuis").textContent = `Depuis ${d.depuis.slice(0, 7)} : ${n} commit${n > 1 ? "s" : ""}`;
    const commits = d.commits.map((c) => el("li", `${c.sha} ${c.titre}`));
    if (n > d.commits.length) commits.push(el("li", `… et ${n - d.commits.length} autres, plus anciens.`));
    $("commits").replaceChildren(...commits);
  }

  // L'hôte d'abord, en rouge : c'est ce qui s'exécute en root.
  const fichiers = [...d.deploy.filter((f) => f.portee === "hote"), ...d.deploy.filter((f) => f.portee !== "hote")];
  const lignes = fichiers.map((f) => {
    const li = el("li", undefined, f.portee === "hote" ? "danger" : "");
    li.append(
      el("code", f.fichier),
      el("span", `${ETATS[f.etat]}, +${f.plus} −${f.moins} : ${PORTEES[f.portee]}`),
    );
    return li;
  });
  if (d.deploy_total > d.deploy.length) {
    lignes.push(el("li", `… et ${d.deploy_total - d.deploy.length} autres fichiers dans deploy/.`));
  }
  $("deploy").replaceChildren(...lignes);
  $("deploy-vide").hidden = d.deploy_total > 0;

  $("lien").setAttribute("href", d.lien);
  $("lien").hidden = portfolio || social;
  $("valable").textContent = `Valable jusqu'à ${quand(d.expire)}.`;
  message("Lis l'encadré, puis choisis.");
  $("demande").hidden = false;
}

// ---------- L'aperçu d'une publication sociale ----------

// La légende comme sur Instagram : fins de ligne gardées (CSS pre-wrap),
// hashtags et mentions en couleur ; du texte seulement (textContent).
const legende = (t) => t.split(/([#@][\p{L}\p{N}_.]+)/u).map((p, i) => el("span", p, i % 2 ? "ig-lien" : undefined));

// montrer <img> <octets JPEG> : ces octets-là, en mémoire (blob:), jamais
// rechargés d'ailleurs ; rend [largeur, hauteur] une fois l'image décodée.
async function montrer(img, octets) {
  img.setAttribute("src", URL.createObjectURL(new Blob([octets], { type: "image/jpeg" })));
  await img.decode();
  return [img.naturalWidth, img.naturalHeight];
}

// L'image est montrée seulement si elle et le texte donnent l'empreinte de la
// demande (celle que le gardien recalcule avant de publier) ; sinon Refus, et
// pas de Oui. La photo de profil, elle, n'est jamais publiée : sans elle,
// l'initiale du compte.
async function apercu(d) {
  $("ig-compte").textContent = d.compte;
  $("ig-compte-legende").textContent = d.compte;
  $("ig-photo").textContent = d.compte[0].toUpperCase();
  $("ig-texte").replaceChildren(...legende(d.texte));
  $("ig-reprise").hidden = !d.reprise;
  if (d.reprise) {
    $("ig-reprise").textContent =
      (d.reprise.instagram === "confirme"
        ? "Instagram est déjà publié : seule la page Facebook le sera."
        : "Instagram : envoyé, résultat à vérifier (il n'est pas republié) : seule la page Facebook sera publiée.") +
      (d.reprise.facebook === "inconnu" ? " Vérifie la page Facebook avant de valider : la photo y est peut-être déjà." : "");
  }
  $("apercu").hidden = false;
  if (d.profil !== "") {
    try {
      const p = deBase64(d.profil);
      if (!jpeg(p)) throw new Error("profil");
      const img = el("img");
      img.setAttribute("alt", "");
      await montrer(img, p);
      $("ig-photo").replaceChildren(img);
    } catch {
      // L'initiale reste.
    }
  }
  let image;
  try {
    image = deBase64(d.image);
  } catch {
    return refus("Image illisible : pas de Oui (jamais de validation à l'aveugle).");
  }
  if (image.length !== d.image_octets || !jpeg(image)) refus("L'image reçue n'est pas celle annoncée : pas de Oui.");
  const utf8 = (t) => new TextEncoder().encode(t);
  const hi = hex(await sha256(image));
  const ht = hex(await sha256(utf8(d.texte)));
  const e = hex(await sha256(utf8(`${hi}  image.jpg\n${ht}  texte.txt\n`)));
  if (e !== d.commit) refus("L'image et le texte ne donnent pas l'empreinte à valider : pas de Oui.");
  let l, h;
  const img = el("img", undefined, "ig-image");
  img.setAttribute("alt", "L'image qui sera publiée");
  try {
    [l, h] = await montrer(img, image);
  } catch {
    return refus("L'image ne s'affiche pas : pas de Oui (jamais de validation à l'aveugle).");
  }
  if (!(l > 0 && h > 0)) refus("L'image ne s'affiche pas : pas de Oui (jamais de validation à l'aveugle).");
  if (l / h < RATIO_MIN - 1e-3 || l / h > RATIO_MAX + 1e-3) {
    refus(`Instagram refusera cette image (${l} × ${h} : rapport hors de 4:5 à 1.91:1) : pas de Oui.`);
  }
  // Montrée seulement une fois tout vérifié.
  $("ig-cadre").replaceChildren(img);
  message("Empreinte de l'image et du texte vérifiée. Regarde l'aperçu, puis choisis.");
}

// ---------- Parcours : valider une demande ----------

// Les messages d'un POST refusé : le texte du serveur n'est jamais affiché.
const ERREURS_POST = {
  400: "Le serveur a refusé la réponse (400).",
  404: "Demande introuvable : elle a expiré, ou une plus récente l'a remplacée.",
  409: "Cette demande a déjà reçu une réponse.",
  413: "Réponse trop grosse pour le serveur (413).",
  429: "Trop de requêtes, réessaie dans une minute.",
};

// Renvoie le code de la réponse (204 : acceptée), ou 0 sans réponse.
async function envoyer(id, corps) {
  let r;
  try {
    r = await fetch(`${APP}/validation/${id}`, {
      method: "POST",
      headers: { "Content-Type": "text/plain" },
      body: corps,
      credentials: "omit",
      cache: "no-store",
      referrerPolicy: "no-referrer",
    });
  } catch {
    message("Impossible de joindre dashu : rien n'a été enregistré. Réessaie.", true);
    return 0;
  }
  if (r.status !== 204) message(ERREURS_POST[r.status] ?? `Réponse inattendue de dashu (code ${r.status}).`, true);
  return r.status;
}

// Réponse acceptée : lien de secours, puis retour sur dashu après 2 s.
function retour() {
  const a = document.createElement("a");
  a.textContent = "Retour à dashu";
  a.setAttribute("href", APP + "/");
  $("message").append(a);
  setTimeout(() => location.replace(APP + "/"), 2000);
}

async function valider(octets, id) {
  // Le challenge est l'empreinte des octets exacts reçus : l'hôte calcule la
  // même sur sa copie, et la signature ne vaut que pour eux.
  const challenge = await sha256(octets);
  const d = lireDemande(octets, id);
  afficher(d);
  // Publication sociale : Oui seulement si l'image vérifiée est affichée ; Non reste possible.
  let ouiPermis = true;
  if (d.depot === SOCIAL) {
    try {
      await apercu(d);
    } catch (e) {
      ouiPermis = false;
      message(e instanceof Refus ? e.message : "L'aperçu a échoué : pas de Oui (jamais de validation à l'aveugle).", true);
    }
  }
  $("oui").hidden = !ouiPermis;
  let occupe = false;
  const verrou = (v) => {
    $("oui").disabled = v || !ouiPermis;
    $("non").disabled = v;
  };

  const dire = async (oui) => {
    if (occupe || (oui && !ouiPermis)) return;
    occupe = true;
    verrou(true);
    let code = 0;
    try {
      let corps = '{"non":true}';
      if (oui) {
        // Appelé tout de suite : iOS veut le geste de l'utilisateur.
        const a = await navigator.credentials.get({
          publicKey: { challenge, rpId: RPID, userVerification: "required", timeout: 120000 },
        });
        const r = a && a.response;
        if (!r || !r.clientDataJSON || !r.authenticatorData || !r.signature) refus("Face ID n'a rien rendu. Réessaie.");
        corps = JSON.stringify({
          oui: {
            clientDataJSON: b64u(r.clientDataJSON),
            authenticatorData: b64u(r.authenticatorData),
            signature: b64u(r.signature),
            id: b64u(a.rawId),
          },
        });
      }
      code = await envoyer(id, corps);
      if (code === 204) {
        message(
          oui
            ? "Oui envoyé. Le serveur vérifie et lance la mise à jour ; une notification dira le résultat. Retour à dashu… "
            : "Non envoyé. Rien ne sera fait pour ce commit. Retour à dashu… ",
          "fini",
        );
      }
    } catch (e) {
      if (e instanceof Refus) message(e.message, true);
      else if (e && e.name === "NotAllowedError") message("Face ID annulé, refusé ou expiré. Rien n'a été envoyé. Tu peux réessayer.", true);
      else message(`La passkey a échoué (${e && e.name ? e.name : "erreur"}). Rien n'a été envoyé.`, true);
    }
    occupe = false;
    // Une réponse envoyée (204) ou déjà reçue (409) remplace l'écran de la demande par le message ; sinon on peut réessayer.
    if (code === 204 || code === 409) {
      $("demande").hidden = true;
      window.scrollTo(0, 0);
      retour();
    } else verrou(false);
  };
  $("oui").addEventListener("click", () => dire(true));
  $("non").addEventListener("click", () => dire(false));
  // L'encadré est affiché, construit depuis les octets vérifiés : Oui devient possible.
  verrou(false);
}

// ---------- Parcours : enregistrer la passkey ----------

// La SPKI d'un attestationObject (attestation « none »), dont la forme est
// fixe pour ES256 : authData, puis la clé COSE à la suite de l'identifiant.
function spkiDepuisAttestation(brut) {
  const o = new Uint8Array(brut);
  const nom = [..."authData"].map((c) => c.charCodeAt(0));
  const i = o.findIndex((_, k) => egal(o.subarray(k, k + nom.length), nom));
  forme("attestation", i >= 0);
  let p = i + nom.length;
  let n;
  if (o[p] === 0x58) [n, p] = [o[p + 1], p + 2];
  else if (o[p] === 0x59) [n, p] = [(o[p + 1] << 8) | o[p + 2], p + 3];
  else return refus("Clé illisible (attestation).");
  const ad = o.subarray(p, p + n);
  const l = (ad[53] << 8) | ad[54];
  const c = 55 + l;
  const ok =
    ad.length === n && n === c + 77 &&
    (ad[32] & 0xc0) === 0x40 && // clé jointe, pas d'extension
    egal(ad.subarray(c, c + 10), COSE_X) &&
    egal(ad.subarray(c + 42, c + 45), COSE_Y);
  if (!ok) refus("Clé illisible : ce n'est pas une clé P-256.");
  return Uint8Array.from([...SPKI_P256, ...ad.subarray(c + 10, c + 42), ...ad.subarray(c + 45, c + 77)]);
}

async function enregistrer(octets, id) {
  const challenge = lireEnregistrement(octets, id);
  const bouton = $("creer");
  let fait = false;
  $("enregistrement").hidden = false;
  message("Touche « Créer la clé ».");
  bouton.addEventListener("click", async () => {
    if (fait) return;
    bouton.disabled = true;
    try {
      const c = await navigator.credentials.create({
        publicKey: {
          rp: { id: RPID, name: "Survol" },
          user: { id: crypto.getRandomValues(new Uint8Array(16)), name: "dashu-valideur", displayName: "Validation Survol" },
          challenge,
          pubKeyCredParams: [{ type: "public-key", alg: -7 }],
          authenticatorSelection: { residentKey: "required", requireResidentKey: true, userVerification: "required" },
          attestation: "none",
          timeout: 120000,
        },
      });
      const r = c && c.response;
      if (!r || !r.clientDataJSON) refus("L'iPhone n'a rien rendu. Réessaie.");
      let spki = null;
      try {
        spki = r.getPublicKey ? r.getPublicKey() : null;
      } catch {
        spki = null;
      }
      spki = spki ? new Uint8Array(spki) : spkiDepuisAttestation(r.attestationObject);
      if (spki.length !== 91 || !egal(spki.subarray(0, 27), SPKI_P256)) refus("Ce n'est pas une clé P-256 : elle n'est pas envoyée.");
      // Même calcul que l'agent de l'hôte : SHA-256 de la SPKI, 20 caractères en 5 groupes.
      $("empreinte-cle").textContent = groupes(hex(await sha256(spki)), 20);
      $("cle").hidden = false;
      const code = await envoyer(id, JSON.stringify({ cle: { clientDataJSON: b64u(r.clientDataJSON), spki: b64u(spki), id: b64u(c.rawId) } }));
      fait = code === 204 || code === 409;
      if (code === 204) message("Clé envoyée. Compare l'empreinte ci-dessous avec celle de la console de l'hôte : réponds oui là-bas seulement si elle est identique. Tu peux ensuite fermer cette page.", "fini");
      if (fait) {
        $("creer-boutons").hidden = true;
        window.scrollTo(0, 0);
      }
    } catch (e) {
      if (e instanceof Refus) message(e.message, true);
      else if (e && e.name === "NotAllowedError") message("Création annulée ou expirée. Rien n'a été envoyé. Tu peux réessayer.", true);
      else message(`La création a échoué (${e && e.name ? e.name : "erreur"}).`, true);
    }
    bouton.disabled = fait;
  });
  bouton.disabled = false;
}

// ---------- Départ ----------

async function lireOctets(id) {
  let r;
  try {
    r = await fetch(`${APP}/validation/${id}`, { credentials: "omit", cache: "no-store", referrerPolicy: "no-referrer" });
  } catch {
    return refus("Impossible de joindre dashu. Vérifie la connexion et réessaie.");
  }
  if (r.status === 404) refus("Demande introuvable : elle a expiré, ou une plus récente l'a remplacée.");
  if (r.status !== 200) refus(`Réponse inattendue de dashu (code ${r.status}).`);
  const octets = new Uint8Array(await r.arrayBuffer());
  // La borne de chaque genre est revue après lecture (lireDemande).
  if (octets.length === 0 || octets.length > MAX_SOCIAL) refus("La réponse de dashu a une taille anormale. Rien n'est affiché.");
  return octets;
}

// L'empreinte de la page : SHA-256 de ses trois fichiers bout à bout, 16
// caractères. Un repère contre une publication oubliée, pas une preuve :
// seul verifier.sh fait foi.
async function pied() {
  try {
    const parts = await Promise.all(
      FICHIERS.map(async (f) => {
        const r = await fetch(f, { cache: "no-store", credentials: "omit" });
        if (!r.ok) throw new Error("lecture");
        return new Uint8Array(await r.arrayBuffer());
      }),
    );
    const tout = new Uint8Array(parts.reduce((s, p) => s + p.length, 0));
    parts.reduce((debut, p) => (tout.set(p, debut), debut + p.length), 0);
    $("empreinte-page").textContent = groupes(hex(await sha256(tout)), 16);
  } catch {
    $("empreinte-page").textContent = "indisponible";
  }
}

async function main() {
  // Jamais dans un cadre : un autre site ne peut pas l'habiller.
  if (window.top !== window) {
    $("empreinte-page").textContent = "-";
    return message("Cette page ne s'affiche pas dans un cadre.", true);
  }
  pied();
  const m = /^#(enregistrer=)?([0-9a-f]{32})$/.exec(location.hash);
  if (!m) return message("Ouvre cette page depuis la notification de dashu.");
  const octets = await lireOctets(m[2]);
  return m[1] ? enregistrer(octets, m[2]) : valider(octets, m[2]);
}

main().catch((e) => message(e instanceof Refus ? e.message : "Erreur inattendue : la page s'arrête.", true));
