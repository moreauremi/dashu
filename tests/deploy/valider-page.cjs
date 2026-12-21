// Test de la page de validation (deploy/valider/valider.js), lancé par
// tests/deploy/valider.sh (qui fournit une clé P-256 faite par openssl et
// l'empreinte que l'agent de l'hôte en calcule) :
//
//   SPKI=<fichier DER> EMPREINTE_AGENT="xxxx xxxx xxxx xxxx xxxx" node tests/deploy/valider-page.cjs
//
// La vraie page tourne contre un faux DOM, un faux fetch et de fausses
// passkeys (navigator.credentials). crypto.subtle est celui de Node
// (webcrypto). Aucun réseau. Une section par comportement, un échec arrête tout.
"use strict";
const fs = require("node:fs");
const path = require("node:path");
const assert = require("node:assert/strict");
const { createHash, webcrypto } = require("node:crypto");

const ICI = path.resolve(__dirname, "../../deploy/valider");
const CODE = fs.readFileSync(path.join(ICI, "valider.js"), "utf8");
const HTML = fs.readFileSync(path.join(ICI, "index.html"), "utf8");
const SPKI = new Uint8Array(fs.readFileSync(process.env.SPKI ?? ""));
const EMPREINTE_AGENT = process.env.EMPREINTE_AGENT ?? "";
assert.equal(SPKI.length, 91, "SPKI=<fichier DER de 91 octets> manque");
assert.match(EMPREINTE_AGENT, /^[0-9a-f]{4}( [0-9a-f]{4}){4}$/, "EMPREINTE_AGENT manque");

const APP = "https://app.dashu.dev";
const ID = "0123456789abcdef0123456789abcdef";
const S = "2".repeat(40);
const DEPUIS = "1".repeat(40);
const b64u = (b) => Buffer.from(b).toString("base64url");
const sha = (b) => createHash("sha256").update(b).digest();
const maintenant = () => Math.floor(Date.now() / 1000);
const attendre = (ms) => new Promise((r) => setTimeout(r, ms));

// Les images de la page : URL.createObjectURL range le Blob ici ; decode() de
// <img> le lit et rend ses dimensions par DECODEUR (octets → [l, h], ou une
// erreur : image que le navigateur ne sait pas afficher).
const BLOBS = new Map();
const JPEG_OK = (o) => {
  if (!(o[0] === 0xff && o[1] === 0xd8 && o[2] === 0xff)) throw new Error("EncodingError");
  return [1080, 1350];
};
let DECODEUR = JPEG_OK;
const fauxURL = {
  createObjectURL: (b) => {
    const u = `blob:valider/${BLOBS.size + 1}`;
    BLOBS.set(u, b);
    return u;
  },
};
// Les octets que montre une <img> de la page (null : aucune image).
const montres = async (img) => (BLOBS.has(img.attrs.src) ? Buffer.from(await BLOBS.get(img.attrs.src).arrayBuffer()) : null);

// ---------- Faux DOM : les éléments de index.html, rien de plus ----------

class Element {
  constructor(tag) {
    this.tag = tag;
    this.children = [];
    this.attrs = {};
    this.listeners = {};
    this.hidden = false;
    this.disabled = false;
    this.className = "";
    this._texte = "";
  }
  set textContent(v) {
    this._texte = String(v);
    this.children = [];
  }
  get textContent() {
    return this._texte + this.children.map((c) => c.textContent).join("");
  }
  set innerHTML(v) {
    throw new Error("innerHTML interdit");
  }
  set outerHTML(v) {
    throw new Error("outerHTML interdit");
  }
  insertAdjacentHTML() {
    throw new Error("insertAdjacentHTML interdit");
  }
  append(...n) {
    this.children.push(...n);
  }
  replaceChildren(...n) {
    this._texte = "";
    this.children = n;
  }
  setAttribute(k, v) {
    this.attrs[k] = String(v);
  }
  addEventListener(type, f) {
    (this.listeners[type] ??= []).push(f);
  }
  click() {
    if (this.disabled) return;
    for (const f of this.listeners.click ?? []) f();
  }
  async decode() {
    const b = BLOBS.get(this.attrs.src);
    if (this.tag !== "img" || !b) throw new Error("EncodingError");
    [this.naturalWidth, this.naturalHeight] = DECODEUR(new Uint8Array(await b.arrayBuffer()));
  }
  tous() {
    return [this, ...this.children.flatMap((c) => c.tous())];
  }
}

// Les éléments sont ceux de l'index.html : un getElementById sur un id absent
// du HTML renvoie null et fait échouer la page.
function faireDocument() {
  const elements = {};
  for (const m of HTML.matchAll(/<(\w+)([^>]*?)\sid="([^"]+)"([^>]*)>/g)) {
    const e = new Element(m[1]);
    e.hidden = /\shidden(\s|$)/.test(m[2] + " " + m[4]);
    e.disabled = /\sdisabled(\s|$)/.test(m[2] + " " + m[4]);
    elements[m[3]] = e;
  }
  // Le texte d'attente de l'index.html : sans lui, « message() !== "Chargement…" » est vrai d'emblée.
  elements.message.textContent = /id="message"[^>]*>([^<]*)</.exec(HTML)[1];
  return { elements, getElementById: (id) => elements[id] ?? null, createElement: (t) => new Element(t) };
}

// ---------- Le monde de la page ----------

// opts : hash, top (false : dans un cadre), serveur (id → {status, octets}),
// get / create (fausses passkeys), post (code de réponse), pied (fichiers).
async function charger(opts) {
  DECODEUR = opts.decodeur ?? JPEG_OK;
  const document = faireDocument();
  const appels = [];
  const window = { scrollTo: () => {} };
  window.top = opts.top === false ? {} : window;
  const fetch = async (url, o = {}) => {
    appels.push({ url, o });
    if (url.startsWith(APP)) {
      if (o.method === "POST") {
        if (opts.post === "reseau") throw new TypeError("réseau");
        return { status: opts.post ?? 204, ok: (opts.post ?? 204) < 300, arrayBuffer: async () => new ArrayBuffer(0) };
      }
      if (opts.serveur === "reseau") throw new TypeError("réseau");
      const r = opts.serveur ?? { status: 404 };
      const buf = r.octets ? Uint8Array.from(r.octets).buffer : new ArrayBuffer(0);
      return { status: r.status ?? 200, ok: (r.status ?? 200) < 300, arrayBuffer: async () => buf };
    }
    const f = (opts.pied ?? {})[url];
    if (!f) return { status: 404, ok: false, arrayBuffer: async () => new ArrayBuffer(0) };
    return { status: 200, ok: true, arrayBuffer: async () => Uint8Array.from(f).buffer };
  };
  const navigator = { credentials: { get: opts.get, create: opts.create } };
  const remplacements = [];
  const minuteurs = [];
  const location = { hash: opts.hash ?? "", replace: (u) => remplacements.push(u) };
  const setTimeout = (f, ms) => minuteurs.push({ f, ms });
  new Function("window", "document", "location", "fetch", "navigator", "crypto", "setTimeout", "URL", "Blob", CODE)(
    window, document, location, fetch, navigator, webcrypto, setTimeout, fauxURL, Blob,
  );
  const el = document.elements;
  const monde = {
    el, appels, remplacements, minuteurs,
    message: () => el.message.textContent,
    posts: () => appels.filter((a) => a.o.method === "POST"),
    // Attend qu'une condition soit vraie (les promesses de la page courent seules).
    async jusqua(cond, quoi) {
      for (let i = 0; i < 400; i++) {
        if (cond()) return;
        await attendre(5);
      }
      assert.fail(`délai dépassé : ${quoi} ; message : « ${el.message.textContent} »`);
    },
    tout: () => Object.values(el).flatMap((e) => e.tous()),
  };
  return monde;
}

// ---------- Fabriques ----------

const octets = (obj, sep = "") => Buffer.from(typeof obj === "string" ? obj : JSON.stringify(obj, null, sep === "" ? 0 : sep));

const demande = (sur = {}) => ({
  v: 1, genre: "demande", id: ID, cree: maintenant() - 60, expire: maintenant() + 43200,
  depot: "moreauremi/dashu", branche: "v1", commit: S, titre: "Corrige la sauvegarde", run: 20412345678,
  depuis: DEPUIS, actions: ["memoire", "dashu", "atelier"],
  commits: [{ sha: "abc1234", titre: "Premier" }, { sha: "def5678", titre: "Second" }], commits_total: 7,
  deploy: [
    { fichier: "deploy/lxc/dashu-update", etat: "modified", plus: 4, moins: 1, portee: "dashu" },
    { fichier: "deploy/atelier/creer.sh", etat: "modified", plus: 12, moins: 3, portee: "hote" },
  ],
  deploy_total: 2, lien: `https://github.com/moreauremi/dashu/compare/${DEPUIS}...${S}`, ...sur,
});

// Ce qui change pour une publication du portfolio (décision du 14 décembre 2026).
const portfolio = (sur = {}) => ({
  depot: "portfolio", branche: "main", titre: "Nouvelle page", run: 0, actions: ["portfolio"],
  commits: [{ sha: S.slice(0, 7), titre: "Nouvelle page" }], commits_total: 1, deploy: [], deploy_total: 0, lien: "", ...sur,
});

// Une publication sur les réseaux sociaux (décision du 17 décembre 2026).
// L'empreinte se calcule ici comme chez le gardien (empreinte_pub) : la page
// doit retrouver la même depuis l'image et le texte qu'elle montre.
const TEXTE = "Nouveau menu d'hiver !\n\n\t#dashu #cuisine @chef.paul";
const IMAGE = Buffer.concat([Buffer.from([0xff, 0xd8, 0xff, 0xe0]), Buffer.alloc(3000, 7), Buffer.from([0xff, 0xd9])]);
const PROFIL = Buffer.concat([Buffer.from([0xff, 0xd8, 0xff, 0xe0]), Buffer.alloc(200, 9), Buffer.from([0xff, 0xd9])]);
const hexsha = (b) => createHash("sha256").update(b).digest("hex");
const empreinte = (image, texte) => hexsha(`${hexsha(image)}  image.jpg\n${hexsha(Buffer.from(texte))}  texte.txt\n`);
const E = empreinte(IMAGE, TEXTE);
const social = (sur = {}) => ({
  depot: "social", branche: "instagram-facebook", commit: E, titre: "Nouveau menu d'hiver !", run: 0, depuis: "",
  actions: ["social"], commits: [], commits_total: 0, deploy: [], deploy_total: 0, lien: "",
  texte: TEXTE, image_octets: IMAGE.length, image: IMAGE.toString("base64"),
  compte: "dashu.app", profil: PROFIL.toString("base64"), reprise: false, ...sur,
});

const serveur = (o) => ({ [ID]: o });
const avec = (b) => ({ serveur: { status: 200, octets: b } });

// Fausse passkey : une assertion dont chaque champ est reconnaissable.
const ASSERTION = {
  rawId: Uint8Array.from([1, 2, 3, 4]),
  response: {
    clientDataJSON: Buffer.from('{"type":"webauthn.get"}'),
    authenticatorData: Uint8Array.from({ length: 37 }, (_, i) => i),
    signature: Uint8Array.from([0x30, 0x44, 1, 2, 3, 4, 5, 6, 7, 8]),
  },
};

let n = 0;
async function section(nom, f) {
  await f();
  n++;
  console.log(`  ok : ${nom}`);
}

// ---------- Sections ----------

(async () => {
  await section("Oui : challenge = SHA-256 des octets EXACTS reçus, corps POST exact", async () => {
    // Espaces, indentation, A : une re-sérialisation changerait l'empreinte.
    const brut = octets(demande(), 2).toString().replace("Corrige", "Corrig\\u0065");
    const appelsGet = [];
    const m = await charger({
      hash: `#${ID}`, ...avec(Buffer.from(brut)),
      get: async (o) => (appelsGet.push(o), ASSERTION),
    });
    assert.equal(m.el.oui.disabled, true, "Oui désactivé au départ");
    await m.jusqua(() => !m.el.oui.disabled, "Oui actif");
    assert.equal(m.el.demande.hidden, false, "encadré affiché avant Oui");
    assert.equal(m.el.non.disabled, false);
    m.el.oui.click();
    await m.jusqua(() => m.posts().length === 1, "POST");
    assert.equal(appelsGet.length, 1);
    const { publicKey: pk } = appelsGet[0];
    assert.deepEqual(Buffer.from(pk.challenge), sha(Buffer.from(brut)), "challenge = SHA-256 des octets reçus");
    assert.notDeepEqual(Buffer.from(pk.challenge), sha(Buffer.from(JSON.stringify(JSON.parse(brut)))), "pas celui d'une re-sérialisation");
    assert.equal(pk.rpId, "valider.dashu.dev");
    assert.equal(pk.userVerification, "required");
    assert.equal(pk.timeout, 120000);
    assert.equal(pk.allowCredentials, undefined, "passkey trouvée sans liste");
    const p = m.posts()[0];
    assert.equal(p.url, `${APP}/validation/${ID}`);
    assert.equal(p.o.credentials, "omit");
    assert.deepEqual(p.o.headers, { "Content-Type": "text/plain" }, "requête simple : aucun autre en-tête");
    assert.equal(
      p.o.body,
      JSON.stringify({
        oui: {
          clientDataJSON: b64u(ASSERTION.response.clientDataJSON),
          authenticatorData: b64u(ASSERTION.response.authenticatorData),
          signature: b64u(ASSERTION.response.signature),
          id: b64u(ASSERTION.rawId),
        },
      }),
    );
    assert.doesNotMatch(p.o.body, /[+/=]/, "base64url sans remplissage");
    await m.jusqua(() => /^Oui envoyé\. .*Retour à dashu… Retour à dashu$/.test(m.message()), "message final");
    const lien = m.el.message.children[0];
    assert.equal(lien.tag, "a");
    assert.equal(lien.attrs.href, `${APP}/`);
    assert.equal(m.minuteurs.length, 1);
    assert.equal(m.minuteurs[0].ms, 2000);
    assert.deepEqual(m.remplacements, [], "pas de redirection avant le délai");
    m.minuteurs[0].f();
    assert.deepEqual(m.remplacements, [`${APP}/`]);
    assert.equal(m.el.message.className, "fini");
    assert.equal(m.el.demande.hidden, true, "l'écran de la demande est retiré");
    assert.equal(m.el.oui.disabled && m.el.non.disabled, true, "plus de second envoi");
    const get = m.appels.find((a) => a.url.startsWith(APP) && !a.o.method);
    assert.equal(get.url, `${APP}/validation/${ID}`);
    assert.equal(get.o.credentials, "omit");
  });

  await section("l'encadré : commit, titre, empreinte, CI, actions, deploy/ (hôte en rouge d'abord), lien, validité", async () => {
    const m = await charger({ hash: `#${ID}`, ...avec(octets(demande())), get: async () => ASSERTION });
    await m.jusqua(() => !m.el.oui.disabled, "encadré");
    const e = m.el;
    assert.equal(e["demande-titre"].textContent, `Mettre à jour vers ${S.slice(0, 7)} ?`);
    assert.equal(e["commit-titre"].textContent, "Corrige la sauvegarde");
    assert.equal(e["commit-sha"].textContent, S, "empreinte complète, 40 caractères");
    assert.equal(e.ci.textContent, "CI verte, run n° 20412345678");
    const actions = e.actions.children.map((c) => c.textContent);
    assert.deepEqual(actions, [
      "Mémoire : memoire-update, dans le conteneur memoire.",
      "dashu : dashu-update, dans le conteneur dashu (quelques secondes de coupure).",
      "Atelier : creer.sh en root sur l'hôte Proxmox ; Chat (1) et Chat (2) sont coupés.",
    ]);
    assert.equal(e.depuis.textContent, `Depuis ${DEPUIS.slice(0, 7)} : 7 commits`);
    assert.deepEqual(e.commits.children.map((c) => c.textContent), ["abc1234 Premier", "def5678 Second", "… et 5 autres, plus anciens."]);
    const [hote, autre] = e.deploy.children;
    assert.equal(hote.className, "danger", "l'hôte est en rouge");
    assert.match(hote.textContent, /^deploy\/atelier\/creer\.sh.*s'exécute en root sur l'hôte Proxmox/);
    assert.equal(autre.className, "");
    assert.match(autre.textContent, /^deploy\/lxc\/dashu-update.*modifié, \+4 −1 : conteneur dashu/);
    assert.equal(e["deploy-vide"].hidden, true);
    assert.equal(e.lien.hidden, false);
    assert.equal(e.lien.attrs.href, `https://github.com/moreauremi/dashu/compare/${DEPUIS}...${S}`);
    assert.match(e.valable.textContent, /^Valable jusqu'à \d{1,2} h \d{2}(, le .+)?\.$/);
    // Sans changement dans deploy/ : « rien », et un seul commit au singulier.
    const m2 = await charger({
      hash: `#${ID}`, get: async () => ASSERTION,
      ...avec(octets(demande({ deploy: [], deploy_total: 0, commits: [{ sha: "abc1234", titre: "Seul" }], commits_total: 1, actions: ["memoire", "dashu"] }))),
    });
    await m2.jusqua(() => !m2.el.oui.disabled, "encadré 2");
    assert.equal(m2.el["deploy-vide"].hidden, false);
    assert.equal(m2.el.deploy.children.length, 0);
    assert.equal(m2.el.depuis.textContent, `Depuis ${DEPUIS.slice(0, 7)} : 1 commit`);
    assert.equal(m2.el.actions.children.length, 2);
  });

  await section("publication du portfolio : titre, sans CI, deploy/ vide, sans lien", async () => {
    const m = await charger({
      hash: `#${ID}`, get: async () => ASSERTION,
      ...avec(octets(demande(portfolio()))),
    });
    await m.jusqua(() => !m.el.oui.disabled, "encadré du portfolio");
    const e = m.el;
    assert.equal(e["demande-titre"].textContent, `Portfolio : publier ${S.slice(0, 7)} ?`);
    assert.equal(e.ci.textContent, "Branche atelier du portfolio, en avance sur main (pas de CI).");
    assert.deepEqual(e.actions.children.map((c) => c.textContent), [
      "Portfolio : main avance jusqu'à ce commit (avance rapide seulement), puis portfolio-deploy republie remim.me.",
    ]);
    assert.equal(e.depuis.textContent, `Depuis ${DEPUIS.slice(0, 7)} : 1 commit`);
    assert.equal(e["deploy-vide"].hidden, false);
    assert.equal(e.lien.hidden, true, "aucun lien vers GitHub");
  });

  await section("publication sociale : aperçu Instagram ; image montrée = image publiée (même empreinte), légende entière", async () => {
    const m = await charger({
      hash: `#${ID}`, get: async () => ASSERTION,
      ...avec(octets(demande(social()))),
    });
    await m.jusqua(() => !m.el.oui.disabled, "encadré de la publication");
    const e = m.el;
    assert.equal(e["demande-titre"].textContent, `Instagram et Facebook : publier ${E.slice(0, 12)} ?`);
    assert.equal(e["commit-sha"].textContent, E, "empreinte complète, 64 caractères");
    assert.match(e.ci.textContent, new RegExp(`^Image JPEG de ${IMAGE.length} octets et texte, montrés ci-dessous`));
    assert.deepEqual(e.actions.children.map((c) => c.textContent), [
      "Réseaux sociaux : le gardien des clés publie cette image et ce texte sur Instagram, puis sur la page Facebook de Survol. C'est public et définitif.",
    ]);
    assert.equal(e.depuis.hidden && e.commits.hidden, true, "le texte est dans l'aperçu");
    assert.equal(e.lien.hidden, true, "aucun lien");
    // L'aperçu : compte, photo de profil, image, légende.
    assert.equal(e.apercu.hidden, false);
    assert.equal(e["ig-compte"].textContent, "dashu.app");
    assert.equal(e["ig-compte-legende"].textContent, "dashu.app");
    assert.equal(e["ig-photo"].children.length, 1, "photo de profil à la place de l'initiale");
    assert.deepEqual(await montres(e["ig-photo"].children[0]), PROFIL, "photo de profil");
    assert.equal(e["ig-cadre"].children.length, 1, "une image");
    const vue = await montres(e["ig-cadre"].children[0]);
    assert.deepEqual(vue, IMAGE, "l'image montrée est, à l'octet près, celle de la demande");
    assert.equal(e["ig-texte"].textContent, TEXTE, "légende entière, fins de ligne et tabulation comprises");
    assert.equal(empreinte(vue, e["ig-texte"].textContent), e["commit-sha"].textContent, "ce qui est montré donne l'empreinte que le Oui signe");
    assert.deepEqual(e["ig-texte"].children.filter((c) => c.className === "ig-lien").map((c) => c.textContent), ["#dashu", "#cuisine", "@chef.paul"]);
    assert.equal(e["ig-reprise"].hidden, true);
    assert.equal(e.oui.hidden, false);
    assert.match(m.message(), /^Empreinte de l'image et du texte vérifiée/);
    // Oui : la signature porte sur les octets reçus, image comprise.
    m.el.oui.click();
    await m.jusqua(() => m.posts().length === 1, "POST");
  });

  await section("publication sociale : image modifiée, absente de l'affichage, non décodable ou hors rapport : pas de Oui (Non possible)", async () => {
    const autre = Buffer.from(IMAGE);
    autre[100] ^= 1;
    const cas = {
      "image modifiée après l'empreinte": { d: social({ image: autre.toString("base64") }) },
      "texte modifié après l'empreinte": { d: social({ texte: TEXTE + " " }) },
      "taille annoncée fausse": { d: social({ image_octets: IMAGE.length + 1 }) },
      "pas un JPEG": { d: social({ image: Buffer.from("GIF89a....").toString("base64"), image_octets: 10 }) },
      "le navigateur ne l'affiche pas": { d: social(), decodeur: () => { throw new Error("EncodingError"); } },
      "image sans dimensions": { d: social(), decodeur: () => [0, 0] },
      "trop haute pour Instagram (1080 × 1500)": { d: social(), decodeur: () => [1080, 1500] },
      "trop large pour Instagram (2000 × 1000)": { d: social(), decodeur: () => [2000, 1000] },
    };
    for (const [nom, c] of Object.entries(cas)) {
      let get = 0;
      const m = await charger({ hash: `#${ID}`, ...avec(octets(demande(c.d))), decodeur: c.decodeur, get: async () => (get++, ASSERTION) });
      await m.jusqua(() => m.el.message.className === "erreur", `${nom} : message d'erreur`);
      assert.equal(m.el.oui.hidden, true, `${nom} : Oui caché`);
      assert.equal(m.el["ig-cadre"].children.length, 0, `${nom} : aucune image montrée`);
      assert.equal(m.el.oui.disabled, true, `${nom} : Oui inactif`);
      assert.equal(m.el.message.className, "erreur", `${nom} : message d'erreur`);
      assert.match(m.message(), /pas de Oui/, nom);
      m.el.oui.click();
      await attendre(20);
      assert.equal(get, 0, `${nom} : aucune passkey`);
      assert.equal(m.posts().length, 0, `${nom} : rien envoyé`);
    }
    // Non reste possible.
    const m = await charger({ hash: `#${ID}`, ...avec(octets(demande(social({ image: autre.toString("base64") })))) });
    await m.jusqua(() => !m.el.non.disabled, "Non actif");
    m.el.non.click();
    await m.jusqua(() => m.posts().length === 1, "POST Non");
    assert.equal(m.posts()[0].o.body, '{"non":true}');
  });

  await section("publication sociale : sans photo de profil (initiale), reprise Facebook annoncée, emoji composé (ZWJ) accepté, 4:5 à 1.91:1 acceptés", async () => {
    const texte = "Famille \u{1f468}\u200d\u{1f469}\u200d\u{1f467} !";
    for (const [l, h] of [[1080, 1350], [1080, 1080], [1910, 1000]]) {
      const m = await charger({
        hash: `#${ID}`, decodeur: () => [l, h],
        ...avec(octets(demande(social({ profil: "", reprise: { instagram: "a-verifier", facebook: "inconnu" }, texte, commit: empreinte(IMAGE, texte) })))),
      });
      await m.jusqua(() => !m.el.oui.disabled, `${l} × ${h}`);
      assert.equal(m.el["ig-photo"].children.length, 0, "sans photo de profil");
      assert.equal(m.el["ig-photo"].textContent, "D", "l'initiale du compte");
      assert.equal(m.el["ig-reprise"].hidden, false);
      assert.equal(m.el["ig-reprise"].textContent, "Instagram : envoyé, résultat à vérifier (il n'est pas republié) : seule la page Facebook sera publiée. Vérifie la page Facebook avant de valider : la photo y est peut-être déjà.");
      assert.equal(m.el["ig-texte"].textContent, texte);
    }
  });

  await section("Non : {\"non\":true}, aucune passkey demandée", async () => {
    let get = 0;
    const m = await charger({ hash: `#${ID}`, ...avec(octets(demande())), get: async () => (get++, ASSERTION) });
    await m.jusqua(() => !m.el.non.disabled, "encadré");
    m.el.non.click();
    await m.jusqua(() => m.posts().length === 1, "POST");
    assert.equal(m.posts()[0].o.body, '{"non":true}');
    assert.equal(get, 0);
    await m.jusqua(() => /Non envoyé\. .*Retour à dashu… Retour à dashu$/.test(m.message()), "message");
    assert.equal(m.minuteurs.length, 1);
    assert.equal(m.el.demande.hidden, true);
  });

  await section("texte venu de la demande : textContent seulement, jamais interprété", async () => {
    const piege = '<img src=x onerror=alert(1)><script>alert(2)</script>';
    const m = await charger({
      hash: `#${ID}`, get: async () => ASSERTION,
      ...avec(octets(demande({ titre: piege, commits: [{ sha: "abc1234", titre: piege }], deploy: [{ fichier: `deploy/${piege}`, etat: "added", plus: 1, moins: 0, portee: "autre" }], deploy_total: 1 }))),
    });
    await m.jusqua(() => !m.el.oui.disabled, "encadré");
    assert.equal(m.el["commit-titre"].textContent, piege);
    assert.ok(m.el.commits.children[0].textContent.includes(piege));
    assert.ok(m.el.deploy.children[0].textContent.includes(piege));
    // Aucun élément créé par la page n'est autre chose que li, code et span.
    const tags = new Set(m.tout().map((x) => x.tag));
    for (const t of tags) assert.ok(["main", "p", "h1", "h2", "h3", "section", "ul", "li", "code", "span", "a", "div", "button", "footer", "figure", "figcaption", "img", "strong"].includes(t), `élément inattendu : ${t}`);
  });

  const refusees = {
    "pas du JSON": () => Buffer.from("pas du json"),
    "UTF-8 invalide": () => Buffer.from([0x7b, 0xff, 0xfe, 0x7d]),
    "BOM": () => Buffer.concat([Buffer.from([0xef, 0xbb, 0xbf]), octets(demande())]),
    "un tableau": () => octets([]),
    "version 2": () => octets(demande({ v: 2 })),
    "genre enregistrement": () => octets(demande({ genre: "enregistrement" })),
    "autre identifiant": () => octets(demande({ id: "f".repeat(32) })),
    "commit trop court": () => octets(demande({ commit: "abc" })),
    "commit en majuscules": () => octets(demande({ commit: "A".repeat(40), lien: `https://github.com/moreauremi/dashu/compare/${DEPUIS}...${"A".repeat(40)}` })),
    "demande expirée": () => octets(demande({ cree: maintenant() - 90000, expire: maintenant() - 10 })),
    "autre dépôt": () => octets(demande({ depot: "autre/depot", lien: `https://github.com/autre/depot/compare/${DEPUIS}...${S}` })),
    "action inconnue": () => octets(demande({ actions: ["memoire", "rm"] })),
    "action en double": () => octets(demande({ actions: ["dashu", "dashu"] })),
    "actions vides": () => octets(demande({ actions: [] })),
    "portfolio mêlé à une mise à jour": () => octets(demande({ actions: ["memoire", "portfolio"] })),
    "portfolio sur le dépôt de dashu": () => octets(demande({ actions: ["portfolio"] })),
    "dépôt portfolio, action dashu": () => octets(demande(portfolio({ actions: ["dashu"] }))),
    "dépôt portfolio avec un lien": () => octets(demande(portfolio({ lien: "https://exemple.org/" }))),
    "dépôt portfolio avec deploy/": () => octets(demande(portfolio({ deploy: [{ fichier: "deploy/x", etat: "added", plus: 1, moins: 0, portee: "hote" }], deploy_total: 1 }))),
    "dépôt portfolio avec une CI": () => octets(demande(portfolio({ run: 42 }))),
    "social avec un commit de 40": () => octets(demande(social({ commit: S }))),
    "social sur le dépôt de dashu": () => octets(demande({ actions: ["social"] })),
    "dépôt social, action dashu": () => octets(demande(social({ actions: ["dashu"] }))),
    "social mêlé à une mise à jour": () => octets(demande(social({ actions: ["social", "dashu"] }))),
    "dépôt social avec un lien": () => octets(demande(social({ lien: "https://exemple.org/" }))),
    "dépôt social sans texte": () => octets(demande(social({ texte: "" }))),
    "dépôt social, texte trop long": () => octets(demande(social({ texte: "a".repeat(8193) }))),
    "dépôt social, contrôle dans le texte": () => octets(demande(social({ texte: "a\rb" }))),
    "dépôt social, sens inversé dans le texte": () => octets(demande(social({ texte: "a\u202eb" }))),
    "dépôt social, image sans taille": () => octets(demande(social({ image_octets: 0 }))),
    "dépôt social, sans image": () => octets(demande(social({ image: "" }))),
    "dépôt social, image absente": () => { const d = demande(social()); delete d.image; return octets(d); },
    "dépôt social, image en base64url": () => octets(demande(social({ image: "-_-_" }))),
    "dépôt social, image de plus de 4 Mo": () => octets(demande(social({ image_octets: 4000001 }))),
    "dépôt social, compte avec une espace": () => octets(demande(social({ compte: "dashu app" }))),
    "dépôt social, reprise qui n'est pas un booléen": () => octets(demande(social({ reprise: "non" }))),
    "dépôt social, reprise vraie sans détail": () => octets(demande(social({ reprise: true }))),
    "dépôt social, reprise d'état inconnu": () => octets(demande(social({ reprise: { instagram: "publie", facebook: "echec" } }))),
    "dépôt social, usage privé dans le texte": () => octets(demande(social({ texte: "a\ue000b" }))),
    "mise à jour de plus de 16 Kio (espaces en fin)": () => Buffer.concat([octets(demande()), Buffer.alloc(16384, 0x20)]),
    "plus de 6 Mio": () => Buffer.alloc(6 * 1024 * 1024 + 1, 0x20),
    "dépôt social avec des commits": () => octets(demande(social({ commits: [{ sha: "abc1234", titre: "x" }], commits_total: 1 }))),
    "caractère de contrôle dans le titre": () => octets(demande({ titre: "bonjour\u0007" })),
    "retour à la ligne dans le titre": () => octets(demande({ titre: "a\nb" })),
    "sens d'écriture inversé dans un nom de fichier": () => octets(demande({ deploy: [{ fichier: "deploy/‮gnp.sh", etat: "added", plus: 1, moins: 0, portee: "hote" }], deploy_total: 1 })),
    "largeur nulle dans un titre de commit": () => octets(demande({ commits: [{ sha: "abc1234", titre: "ok​ok" }] })),
    "contrôle C1": () => octets(demande({ titre: "a\u0085b" })),
    "lien vers un autre site": () => octets(demande({ lien: "https://exemple.org/compare/x" })),
    "lien javascript:": () => octets(demande({ lien: "javascript:alert(1)" })),
    "lien sans le bon couple de commits": () => octets(demande({ lien: `https://github.com/moreauremi/dashu/compare/${S}...${DEPUIS}` })),
    "portée inconnue": () => octets(demande({ deploy: [{ fichier: "deploy/x", etat: "added", plus: 1, moins: 0, portee: "root" }], deploy_total: 1 })),
    "état inconnu": () => octets(demande({ deploy: [{ fichier: "deploy/x", etat: "x", plus: 1, moins: 0, portee: "autre" }], deploy_total: 1 })),
    "nombre négatif": () => octets(demande({ deploy: [{ fichier: "deploy/x", etat: "added", plus: -1, moins: 0, portee: "autre" }], deploy_total: 1 })),
    "total plus petit que la liste": () => octets(demande({ commits_total: 1 })),
    "champ manquant": () => { const d = demande(); delete d.titre; return octets(d); },
    "titre qui n'est pas du texte": () => octets(demande({ titre: { a: 1 } })),
    "plus de 16 Kio": () => Buffer.alloc(16385, 0x20),
    "réponse vide": () => Buffer.alloc(0),
  };
  await section(`refus d'une demande mal formée (${Object.keys(refusees).length} cas) : rien d'affiché, Oui et Non restent inactifs`, async () => {
    for (const [nom, f] of Object.entries(refusees)) {
      let get = 0;
      const m = await charger({ hash: `#${ID}`, ...avec(f()), get: async () => (get++, ASSERTION) });
      await m.jusqua(() => m.message() !== "Chargement…", nom);
      assert.equal(m.el.message.className, "erreur", `${nom} : message d'erreur`);
      assert.equal(m.el.demande.hidden, true, `${nom} : encadré caché`);
      assert.equal(m.el.oui.disabled && m.el.non.disabled, true, `${nom} : boutons inactifs`);
      assert.equal(m.el.lien.hidden, true, `${nom} : lien caché`);
      assert.equal(get, 0);
    }
  });

  await section("adresse et serveur : adresse mal formée (aucune requête vers dashu), 404, 500, hors ligne ; jamais de POST", async () => {
    for (const [nom, o, requete] of [
      ["sans id", { hash: "" }, false],
      ["id trop court", { hash: "#abc" }, false],
      ["id en majuscules", { hash: `#${ID.toUpperCase()}` }, false],
      ["id suivi d'autre chose", { hash: `#${ID}&x=1` }, false],
      ["genre inconnu", { hash: `#autre=${ID}` }, false],
      ["404", { hash: `#${ID}`, serveur: { status: 404 } }, true],
      ["500", { hash: `#${ID}`, serveur: { status: 500 } }, true],
      ["hors ligne", { hash: `#${ID}`, serveur: "reseau" }, true],
    ]) {
      const m = await charger({ get: async () => ASSERTION, ...o });
      await m.jusqua(() => m.message() !== "Chargement…", nom);
      assert.equal(m.el.demande.hidden && m.el.enregistrement.hidden, true, nom);
      assert.equal(m.el.oui.disabled, true, nom);
      assert.equal(m.posts().length, 0, nom);
      assert.equal(m.appels.some((a) => a.url.startsWith(APP)), requete, `${nom} : requête vers dashu`);
      assert.equal(m.el.message.className, requete ? "erreur" : "", nom);
    }
  });

  await section("dans un cadre : un message, aucune requête vers dashu, aucune passkey", async () => {
    let get = 0;
    const m = await charger({ hash: `#${ID}`, top: false, ...avec(octets(demande())), get: async () => (get++, ASSERTION) });
    await m.jusqua(() => /cadre/.test(m.message()), "message de cadre");
    await attendre(30);
    assert.equal(m.appels.length, 0, "aucune requête du tout");
    assert.equal(m.el.demande.hidden && m.el.enregistrement.hidden, true);
    assert.equal(m.el.oui.disabled, true);
  });

  await section("erreurs du POST : 404, 409, 413, 429, 400, réseau ", async () => {
    for (const [code, motif, ferme] of [[404, /introuvable/, false], [409, /déjà reçu/, true], [413, /trop grosse/, false], [429, /Trop de requêtes/, false], [400, /refusé/, false], [500, /inattendue de dashu \(code 500\)/, false], ["reseau", /Impossible de joindre/, false]]) {
      const m = await charger({ hash: `#${ID}`, ...avec(octets(demande())), get: async () => ASSERTION, post: code });
      await m.jusqua(() => !m.el.oui.disabled, "encadré");
      m.el.non.click();
      await m.jusqua(() => m.posts().length === 1 && motif.test(m.message()), `message ${code}`);
      await attendre(10);
      assert.equal(m.el.message.className, "erreur");
      assert.equal(m.el.oui.disabled, ferme, `${code} : boutons ${ferme ? "fermés" : "rouverts pour réessayer"}`);
      assert.equal(m.el.demande.hidden, ferme, `${code} : écran de la demande ${ferme ? "retiré" : "gardé"}`);
      assert.equal(m.minuteurs.length, ferme ? 1 : 0, `${code} : redirection ${ferme ? "prévue" : "aucune"}`);
    }
  });

  await section("Face ID annulé ou autre erreur : rien n'est envoyé, on peut réessayer", async () => {
    for (const [nom, motif] of [["NotAllowedError", /annulé, refusé ou expiré/], ["SecurityError", /SecurityError/]]) {
      const m = await charger({
        hash: `#${ID}`, ...avec(octets(demande())),
        get: async () => { throw Object.assign(new Error("x"), { name: nom }); },
      });
      await m.jusqua(() => !m.el.oui.disabled, "encadré");
      m.el.oui.click();
      await m.jusqua(() => motif.test(m.message()), nom);
      await attendre(10);
      assert.equal(m.posts().length, 0);
      assert.equal(m.el.oui.disabled, false);
    }
    const vide = await charger({ hash: `#${ID}`, ...avec(octets(demande())), get: async () => ({ rawId: new Uint8Array(1), response: {} }) });
    await vide.jusqua(() => !vide.el.oui.disabled, "encadré");
    vide.el.oui.click();
    await vide.jusqua(() => /n'a rien rendu/.test(vide.message()), "assertion vide");
    assert.equal(vide.posts().length, 0);
  });

  await section("un double toucher n'envoie qu'une réponse", async () => {
    let get = 0;
    const m = await charger({ hash: `#${ID}`, ...avec(octets(demande())), get: async () => (get++, await attendre(20), ASSERTION) });
    await m.jusqua(() => !m.el.oui.disabled, "encadré");
    m.el.oui.click();
    m.el.oui.click();
    m.el.non.click();
    await m.jusqua(() => m.posts().length >= 1, "POST");
    await attendre(60);
    assert.equal(get, 1);
    assert.equal(m.posts().length, 1);
  });

  // ---------- Enregistrement ----------

  const ch32 = Buffer.alloc(32).map((_, i) => 200 - i);
  const enreg = (sur = {}) => ({ v: 1, genre: "enregistrement", id: ID, challenge: b64u(ch32), expire: maintenant() + 600, ...sur });
  const CDJ = Buffer.from('{"type":"webauthn.create"}');

  // attestationObject « none », comme celui d'un iPhone : authData avec la clé COSE ES256.
  const attestation = (spki, { credId = Buffer.alloc(32, 7), flags = 0x45, entete = "58" } = {}) => {
    const x = spki.subarray(27, 59), y = spki.subarray(59, 91);
    const cose = Buffer.concat([Buffer.from("a5010203262001215820", "hex"), x, Buffer.from("225820", "hex"), y]);
    const ad = Buffer.concat([Buffer.alloc(32, 9), Buffer.from([flags, 0, 0, 0, 0]), Buffer.alloc(16), Buffer.from([credId.length >> 8, credId.length & 255]), credId, cose]);
    const len = entete === "58" ? Buffer.from([0x58, ad.length]) : Buffer.from([0x59, ad.length >> 8, ad.length & 255]);
    return Buffer.concat([Buffer.from("a363666d74646e6f6e65", "hex"), Buffer.from("6861747453746d74a0", "hex"), Buffer.from("686175746844617461", "hex"), len, ad]);
  };
  const creation = (response) => ({ rawId: Uint8Array.from([9, 8, 7]), response: { clientDataJSON: CDJ, ...response } });

  await section("enregistrement : create avec les bons réglages, getPublicKey, empreinte = celle de l'agent, corps POST exact", async () => {
    const appelsCreate = [];
    const m = await charger({
      hash: `#enregistrer=${ID}`, ...avec(octets(enreg())),
      create: async (o) => (appelsCreate.push(o), creation({ getPublicKey: () => SPKI.buffer.slice(SPKI.byteOffset, SPKI.byteOffset + 91) })),
    });
    await m.jusqua(() => !m.el.creer.disabled, "bouton Créer");
    assert.equal(m.el.enregistrement.hidden, false);
    assert.equal(m.el.demande.hidden, true);
    m.el.creer.click();
    await m.jusqua(() => m.posts().length === 1, "POST");
    const { publicKey: pk } = appelsCreate[0];
    assert.deepEqual(Buffer.from(pk.challenge), ch32, "challenge de l'enregistrement, décodé");
    assert.deepEqual(pk.rp, { id: "valider.dashu.dev", name: "Survol" });
    assert.deepEqual(pk.pubKeyCredParams, [{ type: "public-key", alg: -7 }]);
    assert.deepEqual(pk.authenticatorSelection, { residentKey: "required", requireResidentKey: true, userVerification: "required" });
    assert.equal(pk.attestation, "none");
    assert.equal(pk.user.id.length, 16);
    assert.equal(m.el["empreinte-cle"].textContent, EMPREINTE_AGENT, "même empreinte que dashu-valideur");
    assert.equal(m.el.cle.hidden, false);
    assert.equal(m.posts()[0].o.body, JSON.stringify({ cle: { clientDataJSON: b64u(CDJ), spki: b64u(SPKI), id: b64u([9, 8, 7]) } }));
    assert.deepEqual(m.posts()[0].o.headers, { "Content-Type": "text/plain" });
    await m.jusqua(() => /Clé envoyée\. Compare l'empreinte/.test(m.message()), "message");
    assert.equal(m.minuteurs.length, 0, "pas de redirection après l'enregistrement");
    assert.equal(m.el.message.className, "fini");
    assert.equal(m.el["creer-boutons"].hidden, true, "bouton retiré");
    assert.equal(m.el.cle.hidden, false, "empreinte de la clé toujours visible");
  });

  await section("getPublicKey absent, nul ou en erreur : la SPKI est lue dans attestationObject, même empreinte", async () => {
    for (const [nom, rep] of [
      ["absent", { attestationObject: attestation(SPKI) }],
      ["nul", { getPublicKey: () => null, attestationObject: attestation(SPKI) }],
      ["en erreur", { getPublicKey: () => { throw new Error("non"); }, attestationObject: attestation(SPKI) }],
      ["authData sur deux octets de longueur", { attestationObject: attestation(SPKI, { entete: "59", credId: Buffer.alloc(200, 3) }) }],
    ]) {
      const m = await charger({ hash: `#enregistrer=${ID}`, ...avec(octets(enreg())), create: async () => creation(rep) });
      await m.jusqua(() => !m.el.creer.disabled, "bouton");
      m.el.creer.click();
      await m.jusqua(() => m.posts().length === 1, `POST (${nom})`);
      assert.equal(m.el["empreinte-cle"].textContent, EMPREINTE_AGENT, nom);
      assert.equal(JSON.parse(m.posts()[0].o.body).cle.spki, b64u(SPKI), `${nom} : même SPKI`);
    }
  });

  await section("clé refusée avant envoi : pas P-256, attestation abîmée, extensions, pas de clé jointe", async () => {
    const autre = Buffer.from(SPKI);
    autre[10] ^= 0xff; // autre courbe : l'en-tête DER change
    const cas = {
      "SPKI d'une autre courbe": { getPublicKey: () => autre.buffer.slice(autre.byteOffset, autre.byteOffset + 91) },
      "SPKI trop courte": { getPublicKey: () => SPKI.slice(0, 90).buffer },
      "attestation sans authData": { attestationObject: Buffer.from("a0", "hex") },
      "attestation tronquée": { attestationObject: attestation(SPKI).subarray(0, 100) },
      "drapeau extensions levé": { attestationObject: attestation(SPKI, { flags: 0xc5 }) },
      "pas de clé jointe": { attestationObject: attestation(SPKI, { flags: 0x05 }) },
    };
    for (const [nom, rep] of Object.entries(cas)) {
      const m = await charger({ hash: `#enregistrer=${ID}`, ...avec(octets(enreg())), create: async () => creation(rep) });
      await m.jusqua(() => !m.el.creer.disabled, "bouton");
      m.el.creer.click();
      await m.jusqua(() => m.el.message.className === "erreur", nom);
      await attendre(10);
      assert.equal(m.posts().length, 0, `${nom} : rien envoyé`);
      assert.equal(m.el.cle.hidden, true, `${nom} : aucune empreinte affichée`);
    }
  });

  await section("enregistrement refusé : mauvais genre, challenge de 31 octets, challenge non canonique, expiré, annulation", async () => {
    for (const [nom, o] of Object.entries({
      "une demande à l'adresse enregistrer": octets(demande()),
      "challenge court": octets(enreg({ challenge: b64u(ch32.subarray(0, 31)) })),
      "challenge avec un caractère de trop": octets(enreg({ challenge: b64u(ch32) + "A" })),
      "challenge avec +": octets(enreg({ challenge: "+".repeat(43) })),
      "expiré": octets(enreg({ expire: maintenant() - 1 })),
      "autre id": octets(enreg({ id: "e".repeat(32) })),
    })) {
      const m = await charger({ hash: `#enregistrer=${ID}`, ...avec(o), create: async () => creation({}) });
      await m.jusqua(() => m.message() !== "Chargement…", nom);
      assert.equal(m.el.enregistrement.hidden, true, nom);
      assert.equal(m.el.creer.disabled, true, nom);
    }
    const m = await charger({
      hash: `#enregistrer=${ID}`, ...avec(octets(enreg())),
      create: async () => { throw Object.assign(new Error("x"), { name: "NotAllowedError" }); },
    });
    await m.jusqua(() => !m.el.creer.disabled, "bouton");
    m.el.creer.click();
    await m.jusqua(() => /annulée ou expirée/.test(m.message()), "annulation");
    await attendre(10);
    assert.equal(m.el.creer.disabled, false, "on peut réessayer");
    assert.equal(m.posts().length, 0);
  });

  await section("pied de page : SHA-256 des trois fichiers bout à bout, 16 caractères en 4 groupes ; « indisponible » sinon", async () => {
    const fichiers = ["index.html", "valider.js", "valider.css"].map((f) => fs.readFileSync(path.join(ICI, f)));
    const attendu = sha(Buffer.concat(fichiers)).toString("hex").slice(0, 16).replace(/(.{4})/g, "$1 ").trim();
    const m = await charger({ hash: "", pied: { "./": fichiers[0], "valider.js": fichiers[1], "valider.css": fichiers[2] } });
    await m.jusqua(() => m.el["empreinte-page"].textContent !== "", "pied");
    assert.equal(m.el["empreinte-page"].textContent, attendu);
    for (const a of m.appels) assert.equal(a.o.cache, "no-store");
    if (process.env.EMPREINTE_PAGE) assert.equal(m.el["empreinte-page"].textContent, process.env.EMPREINTE_PAGE, "même empreinte que publier.sh");
    const seul = await charger({ hash: "", pied: { "./": fichiers[0] } });
    await seul.jusqua(() => seul.el["empreinte-page"].textContent !== "", "pied absent");
    assert.equal(seul.el["empreinte-page"].textContent, "indisponible");
  });

  console.log(`valider-page.cjs : ${n} sections, tout passe`);
})().catch((e) => {
  console.error("ÉCHEC :", e && e.stack ? e.stack : e);
  process.exit(1);
});
