// Une note que « Note rapide » vient de créer (SPEC, « Note rapide ») :
//   * « Où ranger cette note ? », à la place de la puce de l'endroit : un choix
//     range la note sans recharger la page, le curseur reste dans le texte ;
//   * sa fermeture : jamais écrite, elle s'efface (le serveur revérifie tout,
//     src/notes/mod.rs, `fermer`) ; sinon la page suivante dit où elle est.

const DELAI = 4000; // sans réponse du serveur, on quitte la page quand même

/**
 * @param {object} o
 * @param {HTMLFormElement} o.form     #note-form
 * @param {HTMLElement} o.page         .editor-page
 * @param {string} o.compte            le dernier endroit est gardé par compte
 * @param {() => boolean} o.intacte    rien n'a été écrit, ni n'attend de partir
 * @param {() => () => void} o.figer   bloque l'écriture ; rend de quoi la rouvrir
 * @param {() => void} o.ecrire        remet le curseur dans le texte
 * @param {(texte: string) => void} o.dire
 */
export function noteNeuve({ form, page, compte, intacte, figer, ecrire, dire }) {
  const adresse = form.dataset.saveUrl;
  const lieu = () => page.querySelector("#note-folder");
  let endroit = lieu();
  const question = () => endroit?.hasAttribute("data-question");

  // --------------------------------------------- Où ranger cette note ?

  // raccourci : le dernier endroit est par appareil, à mettre sur le compte si Rémi le demande.
  const CLE = `dashu:dernier-lieu:${compte}`;
  const oublier = () => {
    try {
      localStorage.removeItem(CLE);
    } catch {}
  };

  function proposerLeDernier() {
    let d = null;
    try {
      d = JSON.parse(localStorage.getItem(CLE));
    } catch {}
    const perso = endroit.querySelector("[aria-current]");
    // Les espaces proposés le sont déjà par leur racine.
    if (!d?.dossier || !d.nom || !perso) return;
    const puce = document.createElement("button");
    puce.type = "button";
    puce.className = "chip";
    puce.dataset.accent = d.couleur;
    puce.dataset.dernier = "";
    const point = document.createElement("span");
    point.className = "dot";
    point.setAttribute("aria-hidden", "true");
    const nom = document.createElement("span");
    nom.textContent = d.nom;
    puce.append(point, nom);
    for (const attribut of ["hx-post", "hx-target", "hx-swap"]) puce.setAttribute(attribut, perso.getAttribute(attribut));
    puce.setAttribute("hx-vals", JSON.stringify({ space_id: String(d.espace), folder_id: String(d.dossier) }));
    perso.after(puce);
    window.htmx?.process(puce);
  }
  if (question()) proposerLeDernier();

  // Un clic sur un choix ne prend pas le focus au texte.
  const onDown = (event) => {
    if (question() && event.target.closest?.(".note-ou button")) event.preventDefault();
  };

  // La question laisse la place à la puce : la ligne garde sa hauteur, le texte ne bouge pas.
  const onBeforeSwap = (event) => {
    const ligne = endroit?.parentElement;
    if (question() && event.detail.target === endroit) ligne.style.minHeight = getComputedStyle(ligne).height;
  };

  const onSwap = () => {
    const nouveau = lieu();
    if (!nouveau || nouveau === endroit) return;
    const repondu = question();
    endroit = nouveau;
    const { lieu: nom, lieuEspace: espace, lieuDossier: dossier, lieuCouleur: couleur } = endroit.dataset;
    form.dataset.noteSpace = espace; // une image collée va dans l'espace de la note
    if (dossier) {
      try {
        localStorage.setItem(CLE, JSON.stringify({ espace, dossier, nom, couleur }));
      } catch {}
    }
    if (!repondu) return;
    dire(`Rangée dans ${nom}.`);
    ecrire();
  };

  const onRefus = (event) => {
    const puce = event.target.closest?.("[data-dernier]");
    if (!puce || event.detail.xhr.status !== 404) return;
    oublier();
    puce.remove();
    document.dispatchEvent(new CustomEvent("dashu:erreur", { detail: "Ce dossier n'existe plus : choisis un autre endroit" }));
    ecrire();
  };

  // « Autre dossier… » : le choix de la fenêtre « Ranger » range aussi sur place, sans recharger la note.
  const onSubmit = (event) => {
    const choix = event.target;
    if (!question() || !choix.closest?.("#picker") || !choix.getAttribute("action")?.endsWith(`${adresse}/move`)) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    document.getElementById("picker").hidePopover();
    const { space_id, folder_id } = Object.fromEntries(new FormData(choix));
    window.htmx.ajax("POST", `${adresse}/folder`, { source: endroit, target: "#note-folder", swap: "outerHTML", values: { space_id, folder_id } });
  };

  // ------------------------------------------------------- Fermeture

  let fermeture = null;

  async function fermer(vide) {
    const body = new URLSearchParams({ _csrf: form.dataset.csrf });
    if (vide) body.set("vide", "1");
    if (question()) body.set("question", "1");
    try {
      const r = await fetch(`${adresse}/fermer`, { method: "POST", body, keepalive: true, signal: AbortSignal.timeout(DELAI) });
      return r.ok ? await r.json() : null;
    } catch {
      return null;
    }
  }

  // Un lien quitte la note vide : elle s'efface d'abord, pour que la page suivante ne la montre pas. D'ici là, plus
  // rien ne s'écrit : un mot tapé partirait avec elle.
  const onQuitter = (event) => {
    const { elt, verb, path, target, issueRequest } = event.detail;
    const quitte = verb === "get" ? elt.matches("a[href]") : elt.matches("[data-note-rapide]");
    if (fermeture || target !== document.body || !quitte || !intacte()) return;
    event.preventDefault();
    const rouvrir = figer();
    fermeture = fermer(true);
    fermeture.then((r) => {
      if (!r) fermeture = null;
      // L'adresse d'une note effacée ne reste pas dans l'historique.
      if (r?.effacee) history.replaceState(history.state, "", verb === "get" ? path : page.querySelector("[data-retour]").getAttribute("href"));
      else rouvrir();
      issueRequest(true);
    });
  };

  page.addEventListener("mousedown", onDown);
  page.addEventListener("htmx:beforeSwap", onBeforeSwap);
  page.addEventListener("htmx:afterSwap", onSwap);
  page.addEventListener("htmx:responseError", onRefus);
  document.addEventListener("submit", onSubmit, true);
  document.addEventListener("htmx:confirm", onQuitter);

  return {
    /** La page est remplacée : la suivante dit ce qu'est devenue la note. */
    fin() {
      document.removeEventListener("submit", onSubmit, true);
      document.removeEventListener("htmx:confirm", onQuitter);
      // La même note, rechargée.
      if (document.getElementById("note-form")?.dataset.saveUrl === adresse) return;
      (fermeture ?? fermer(intacte())).then((r) => {
        if (r) document.dispatchEvent(new CustomEvent("dashu:fermee", { detail: { ...r, adresse } }));
      });
    },
  };
}
