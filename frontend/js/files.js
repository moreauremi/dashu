// Envoi des fichiers : sur les pages Fichiers et Outils (zone de dépôt ou
// bouton), mais aussi partout ailleurs (un fichier lâché sur n'importe quelle
// page part dans l'espace de la page) et depuis l'éditeur de notes (image
// collée, voir frontend/editor.js et `window.dashuUpload`). Plusieurs
// fichiers, une barre de progression par fichier.
//
// Chaque fichier part en morceaux de 50 Mo : Cloudflare refuse toute requête
// de plus de 100 Mo. POST /files/uploads ouvre l'envoi, puis chaque morceau
// part dans un PUT /files/uploads/{id}?offset=…, avec le jeton CSRF de la
// page dans l'en-tête, comme le fait htmx. Un morceau raté est renvoyé (trois
// essais) ; si le serveur attend un autre morceau, il dit lequel (409) et on
// reprend de là. On passe par XMLHttpRequest plutôt que fetch : lui seul donne
// la progression d'un envoi. Quand tout est parti, htmx recharge la liste.
//
// Avant d'envoyer, on demande au serveur si des noms sont déjà pris (« même
// nom ») ; à l'arrivée, il fait une note d'un .md et dit ce qu'il a fait, d'où
// le résumé. Ni l'un ni l'autre pour une image collée ou pour Convertir.
//
// Ce script est chargé une fois par base.html ; les écouteurs sont posés sur
// `document`, et survivent donc aux navigations htmx.

(() => {
  "use strict";
  if (window.dashuFiles) return;
  window.dashuFiles = true;

  /** Places d'envoi : le serveur est un vieux portable. Un petit fichier en
   *  prend une (surtout de l'attente du réseau), un gros deux. */
  const PLACES = 4;
  const PETIT = 16 * 1024 * 1024;
  const places = (job) => (job.file.size > PETIT ? 2 : 1);
  /** Taille d'un morceau : 50 Mo, sous la limite de Cloudflare. */
  const CHUNK = 50 * 1024 * 1024;
  const TRIES = 3;
  const waiting = [];
  /** Places prises. */
  let running = 0;
  let received = 0;
  /** Ce que le serveur a dit de chaque fichier arrivé, pour le résumé. */
  let arrives = [];
  /** Une question « même nom » à la fois. */
  let questions = Promise.resolve();

  const $ = (selector) => document.querySelector(selector);

  function csrfToken() {
    try {
      return JSON.parse($("[hx-headers]").getAttribute("hx-headers"))["X-CSRF-Token"] || "";
    } catch {
      return "";
    }
  }

  function tabSpace() {
    try {
      return JSON.parse($("[hx-headers]").getAttribute("hx-headers"))["X-Espace"] || "";
    } catch {
      return "";
    }
  }

  /** Une ligne dans la file d'envoi : nom, barre, état. */
  function addRow(file) {
    const row = document.createElement("li");
    row.className = "upload-item";
    row.setAttribute("aria-atomic", "true"); // annoncé en entier : le nom, puis l'état
    const name = document.createElement("span");
    name.className = "upload-name";
    name.textContent = file.name;
    const bar = document.createElement("progress");
    bar.max = 100;
    bar.value = 0;
    bar.setAttribute("aria-label", `Envoi de ${file.name}`);
    const status = document.createElement("span");
    status.className = "upload-status";
    status.textContent = "En attente";
    row.append(name, bar, status);
    queue().append(row);
    return { row, bar, status };
  }

  /** La file d'envoi de la page, ou une file flottante (dépôt hors des pages
   *  Fichiers et Outils), posée sur `body` : elle survit aux navigations. */
  function queue() {
    let list = $("[data-upload-queue]");
    if (!list) {
      list = document.createElement("ul");
      list.className = "upload-queue is-floating";
      list.setAttribute("role", "list");
      list.setAttribute("aria-live", "polite");
      list.dataset.uploadQueue = "";
      document.body.append(list);
    }
    return list;
  }

  function fail(job, text) {
    job.row.classList.add("is-error");
    job.bar.remove();
    job.status.removeAttribute("aria-live");
    job.status.textContent = text;
  }

  /** Où part un envoi, figé quand on le demande : `where` (un espace et un
   *  dossier précis), sinon ce que dit la page : le dossier ouvert dans
   *  l'onglet Fichiers (il donne son espace), l'espace choisi au-dessus de la
   *  zone de dépôt, l'espace actif. Convertir : un fichier pas encore rangé. */
  function destination(where) {
    const zone = $("[data-dropzone]");
    const folder = where ? where.folder : zone?.dataset.folder;
    const space = where ? where.space : folder ? "" : $("[data-upload-space]:checked")?.value;
    return { folder, space, tools: !!zone?.hasAttribute("data-tools"), onglet: tabSpace() };
  }

  /** Met des fichiers dans la file d'envoi (`where` : voir `destination`). */
  function addFiles(files, where) {
    const zone = $("[data-dropzone]");
    const max = Number(zone?.dataset.max) || 0;
    const lieu = destination(where);
    const jobs = [];
    for (const file of files) {
      // macOS écrit « é » en deux signes : sans cela, le même nom paraît différent.
      const name = file.name.normalize("NFC");
      const job = { file, name, lieu, site: !lieu.tools, ...addRow({ name }) };
      if (max && file.size > max) fail(job, `Trop volumineux : ${zone.dataset.maxLabel} au plus`);
      else jobs.push(job);
    }
    if (!jobs.length) return;
    questions = questions
      .then(() => (lieu.tools ? jobs : trier(jobs, lieu)))
      // La question n'a pas pu être posée : tout part, le serveur garde les deux.
      .catch(() => jobs)
      .then((prets) => {
        waiting.push(...prets);
        pump();
      });
  }

  /** Pose la question « même nom » si des noms sont pris, et rend les envois à faire. */
  async function trier(jobs, lieu) {
    const demande = { noms: jobs.map((job) => job.name), space: Number(lieu.space) || null, folder: Number(lieu.folder) || null };
    const xhr = await request("POST", "/files/memes-noms", JSON.stringify(demande), {
      type: "application/json",
      onglet: lieu.onglet,
      timeout: 10000,
    });
    if (xhr?.status !== 200) return jobs;
    const { html, doubles } = JSON.parse(xhr.responseText);
    const choix = await demander(html);
    const pris = new Set(doubles.map(({ i }) => jobs[i]));
    if (choix === "garder") return jobs;
    if (choix === "remplacer") {
      for (const { i, ancien } of doubles) jobs[i].ancien = ancien;
      return jobs;
    }
    const prets = choix === "nouveaux" ? jobs.filter((job) => !pris.has(job)) : [];
    for (const job of jobs) if (!prets.includes(job)) job.row.remove();
    return prets;
  }

  /** Montre la question ; rend le bouton choisi, « » si on l'a fermée. */
  function demander(html) {
    // Le serveur a échappé les noms ; DOMParser n'exécute rien.
    const dialog = new DOMParser().parseFromString(html, "text/html").querySelector("dialog");
    ($("#app") || document.body).append(dialog);
    return new Promise((resolve) => {
      const fin = () => {
        document.removeEventListener("htmx:afterSettle", parti);
        dialog.remove();
        resolve(dialog.returnValue);
      };
      // La page a changé sous la question : rien n'est envoyé.
      const parti = () => dialog.isConnected || fin();
      dialog.addEventListener("close", fin, { once: true });
      document.addEventListener("htmx:afterSettle", parti);
      dialog.showModal();
    });
  }

  /** Envoie un fichier dans l'espace de la page et rend son identifiant
   *  (éditeur de notes : image collée). `name` remplace le nom du fichier. */
  // L'image va dans l'espace de la note (data-note-space), qui peut différer
  // de l'espace actif : une note d'École ouverte depuis Perso.
  window.dashuUpload = (file, name) =>
    new Promise((resolve, reject) => {
      const noteSpace = document.querySelector("[data-note-space]")?.dataset.noteSpace;
      const lieu = destination(noteSpace ? { space: noteSpace } : undefined);
      waiting.push({ file, name, lieu, resolve, reject, ...addRow({ name: name || file.name }) });
      pump();
    });

  function pump() {
    while (waiting.length && running + places(waiting[0]) <= PLACES) send(waiting.shift());
    if (running === 0 && waiting.length === 0 && received > 0) {
      received = 0;
      const faits = arrives;
      arrives = [];
      refreshList().then(() => resumer(faits));
    }
  }

  /** Une requête, sous forme de promesse (`null` : pas de réponse). `onProgress`
   *  reçoit les octets partis. */
  function request(method, url, body, { onProgress, type = "application/octet-stream", onglet = tabSpace(), timeout = 0 } = {}) {
    return new Promise((resolve) => {
      const xhr = new XMLHttpRequest();
      xhr.open(method, url);
      xhr.setRequestHeader("X-CSRF-Token", csrfToken());
      // L'espace de l'onglet, comme pour une requête htmx.
      xhr.setRequestHeader("X-Espace", onglet);
      // Les erreurs reviennent alors en une ligne, comme pour un fragment htmx.
      xhr.setRequestHeader("HX-Request", "true");
      if (body) xhr.setRequestHeader("Content-Type", type);
      xhr.timeout = timeout;
      if (onProgress) {
        xhr.upload.addEventListener("progress", (event) => onProgress(event.loaded));
      }
      xhr.addEventListener("load", () => resolve(xhr));
      xhr.addEventListener("error", () => resolve(null));
      xhr.addEventListener("timeout", () => resolve(null));
      xhr.send(body);
    });
  }

  async function send(job) {
    running += places(job);
    try {
      const { id, bilan } = await upload(job);
      job.status.removeAttribute("aria-live");
      job.bar.value = 100;
      job.row.classList.add("is-done");
      // Hors des pages Fichiers et Outils : un lien vers le fichier arrivé.
      if (id && !$("#file-results, #tool-results")) {
        const link = document.createElement("a");
        link.href = bilan?.note ? `/notes/${bilan.note}` : `/files/${id}`;
        link.textContent = "Envoyé · voir";
        job.status.replaceChildren(link);
      } else {
        job.status.textContent = "Envoyé";
      }
      received += 1;
      if (bilan) arrives.push({ id, name: job.name, row: job.row, ...bilan });
      job.resolve?.(id);
    } catch (error) {
      fail(job, error.message);
      job.reject?.(error);
    }
    running -= places(job);
    pump();
  }

  async function upload(job) {
    const { file, lieu } = job;
    const name = encodeURIComponent(job.name || file.name);
    let where = lieu.space ? `&space=${encodeURIComponent(lieu.space)}` : "";
    if (lieu.folder) where += `&folder=${encodeURIComponent(lieu.folder)}`;
    if (lieu.tools) where += "&tools=1";
    const { onglet } = lieu;
    const suite = job.site ? `&site=1${job.ancien ? `&remplace=${job.ancien}` : ""}` : "";
    const opened = await request("POST", `/files/uploads?name=${name}&size=${file.size}${where}`, null, { onglet });
    if (!opened) throw new Error("Connexion perdue pendant l'envoi : réessaie");
    if (opened.status !== 201) throw new Error(errorText(opened));
    const id = opened.responseText.trim();

    // La file est annoncée aux lecteurs d'écran : pas chaque pour cent, seulement la fin.
    job.status.setAttribute("aria-live", "off");
    const show = (sent) => {
      const percent = file.size ? Math.floor((sent / file.size) * 100) : 100;
      job.bar.value = percent;
      job.status.textContent = `${percent} %`;
    };
    show(0);

    let offset = 0;
    let tries = 0;
    for (;;) {
      const chunk = file.slice(offset, offset + CHUNK);
      const xhr = await request("PUT", `/files/uploads/${id}?offset=${offset}${suite}`, chunk, {
        onProgress: (sent) => show(offset + sent),
        onglet,
      });
      // Dernier morceau : le serveur donne l'identifiant du fichier rangé, et ce qu'il en a fait.
      if (xhr && xhr.status === 201) {
        return { id: xhr.getResponseHeader("x-file-id"), bilan: job.site ? JSON.parse(xhr.responseText) : null };
      }
      if (xhr && xhr.status === 200) {
        offset = Number(xhr.getResponseHeader("x-upload-received"));
        tries = 0;
        continue;
      }
      if (xhr && xhr.status === 409) {
        // Le serveur attend un autre morceau : on reprend où il en est.
        offset = Number(xhr.getResponseHeader("x-upload-received"));
        continue;
      }
      // Coupure ou erreur passagère : on renvoie le même morceau.
      tries += 1;
      if (tries < TRIES && (!xhr || xhr.status >= 500 || xhr.status === 400)) {
        job.status.textContent = "Nouvel essai…";
        await new Promise((resolve) => setTimeout(resolve, 2000 * tries));
        continue;
      }
      throw new Error(xhr ? errorText(xhr) : "Connexion perdue pendant l'envoi : réessaie");
    }
  }

  /** Message à afficher pour un envoi refusé. */
  function errorText(xhr) {
    // Nos refus arrivent en <p class="frag-error">…</p>. DOMParser lit le
    // texte sans rien exécuter.
    const doc = new DOMParser().parseFromString(xhr.responseText || "", "text/html");
    const message = doc.querySelector(".frag-error")?.textContent;
    if (message) return message;
    if (xhr.status === 403) return "Page expirée : recharge-la et réessaie";
    return `Échec de l'envoi (erreur ${xhr.status}) : réessaie`;
  }

  const RAISONS = {
    long: ["il est trop long pour devenir une note", "ils sont trop longs pour devenir des notes"],
    utf8: ["il n'est pas en UTF-8", "ils ne sont pas en UTF-8"],
    autre: ["la conversion n'a pas abouti, ouvre-le pour réessayer", "la conversion n'a pas abouti, ouvre-les pour réessayer"],
  };

  /** Ce qu'est devenu le lot, en phrases. La première est le titre. */
  function phrases(faits, lieu) {
    const n = faits.length;
    const notes = faits.filter((f) => f.note);
    const lignes = [n === 1 ? `1 fichier ajouté dans ${lieu}` : `${n} fichiers ajoutés dans ${lieu}`];
    if (notes.length === 1) {
      lignes.push(`1 fichier Markdown est devenu une note : ouvre-la et écris dedans. Son original reste ${notes[0].jours} jours dans la corbeille.`);
    } else if (notes.length) {
      lignes.push(`${notes.length} fichiers Markdown sont devenus des notes : ouvre-les et écris dedans. Leurs originaux restent ${notes[0].jours} jours dans la corbeille.`);
    }
    for (const [raison, [un, plusieurs]] of Object.entries(RAISONS)) {
      const k = faits.filter((f) => f.raison === raison).length;
      if (k === 1) lignes.push(`1 fichier Markdown reste un fichier : ${un}.`);
      else if (k) lignes.push(`${k} fichiers Markdown restent des fichiers : ${plusieurs}.`);
    }
    for (const f of faits.filter((f) => f.garde)) {
      lignes.push(`« ${f.name} » : l'ancien n'a pas été remplacé, il est ouvert en ce moment, en lecture seule, ou il a changé. Les deux sont gardés.`);
    }
    return lignes;
  }

  /** Le résumé d'un lot, dans la file d'envoi, à la place des lignes arrivées. */
  function resumer(faits) {
    if (!faits.length) return;
    document.querySelectorAll(".upload-bilan").forEach((ancien) => ancien.remove());
    const liste = !!$("#file-results"); // ailleurs, chaque ligne garde son lien « Envoyé · voir »
    for (const lieu of new Set(faits.map((f) => f.lieu))) {
      const ceux = faits.filter((f) => f.lieu === lieu);
      if (liste) ceux.forEach((f) => f.row.remove());
      const bloc = document.createElement("li");
      bloc.className = "upload-bilan";
      bloc.setAttribute("aria-atomic", "true");
      const texte = document.createElement("div");
      phrases(ceux, lieu).forEach((phrase, i) => {
        const p = document.createElement(i ? "p" : "strong");
        p.textContent = phrase;
        texte.append(p);
      });
      const fermer = document.createElement("button");
      fermer.type = "button";
      fermer.className = "btn";
      fermer.textContent = "Fermer";
      fermer.addEventListener("click", () => {
        ceux.forEach((f) => f.row.remove());
        bloc.remove();
        $("#main")?.focus({ preventScroll: true });
      });
      bloc.append(texte, fermer);
      queue().append(bloc);
    }
  }

  let relecture = Promise.resolve();

  /** Recharge la liste de la page (Fichiers ou Outils). */
  async function refreshList() {
    const results = $("#file-results, #tool-results");
    if (!window.htmx || !results) return;
    // Compte neuf : la recherche et les boutons arrivent avec le premier fichier.
    if ("neuf" in results.dataset) {
      // La page entière est remplacée, et la file avec : on y remet les envois refusés.
      const refus = [...document.querySelectorAll(".upload-item.is-error")];
      const posee = new Promise((resolve) => {
        document.addEventListener("htmx:afterSettle", resolve, { once: true });
        setTimeout(resolve, 5000);
      });
      window.htmx.ajax("GET", location.pathname + location.search, { target: "body", swap: "innerHTML transition:true" });
      await posee;
      if (refus.length) queue().append(...refus);
      return;
    }
    // Une relecture à la fois, demandée par la liste elle-même : htmx fige la cible à l'appel, et une demande mise en
    // attente écrirait dans la liste que la précédente vient de retirer. La jauge du quota vient avec.
    relecture = relecture
      .then(() => {
        const liste = $("#file-results, #tool-results");
        // L'adresse entière : dans l'onglet Fichiers, ?dossier=… dit quel dossier.
        const page = location.pathname + location.search;
        const quoi = { source: liste, target: liste, select: `#${liste?.id}`, selectOOB: "#quota-gauge", swap: "outerHTML" };
        // Les lignes d'avant : celles qui arrivent seules se posent en douceur (app.css, [data-new]) ; la liste, elle, ne bouge pas.
        const lignes = () => [...document.querySelectorAll("#file-results .file-row")];
        const avant = new Set(lignes().map((ligne) => ligne.querySelector("a")?.getAttribute("href")));
        return (
          liste &&
          window.htmx.ajax("GET", page, quoi).then(() => {
            if (liste.id === "file-results") lignes().filter((ligne) => !avant.has(ligne.querySelector("a")?.getAttribute("href"))).forEach((ligne) => ligne.setAttribute("data-new", ""));
          })
        );
      })
      .catch(() => {});
  }

  // --- Bouton : sélecteur de fichiers
  document.addEventListener("change", (event) => {
    const input = event.target;
    if (!(input instanceof HTMLInputElement) || !input.matches("[data-upload-input]")) return;
    addFiles(input.files);
    input.value = "";
    input.closest("dialog")?.close(); // feuille « + » du téléphone : la file d'envoi est dessous
  });
  // L'espace d'arrivée choisi dans cette feuille est celui des pastilles (upload le lit là).
  document.addEventListener("change", ({ target }) => {
    if (!(target instanceof HTMLSelectElement) || !target.matches("[data-upload-select]")) return;
    document.querySelector(`[data-upload-space][value="${CSS.escape(target.value)}"]`).checked = true;
  });

  // --- Glisser-déposer : sur les pages Fichiers et Outils, la zone de dépôt
  // s'allume ; ailleurs, un voile dit dans quel espace le fichier va partir.
  // L'éditeur de notes gère lui-même ce qu'on y lâche (image insérée).
  /** Ligne de l'onglet Fichiers en train d'être glissée (voir « Ranger en
   *  glissant ») : ce n'est pas un envoi, même si Chrome joint sa vignette
   *  comme un fichier. */
  let dragged = null;
  const carriesFiles = (event) =>
    !dragged && event.dataTransfer && [...event.dataTransfer.types].includes("Files");
  const inEditor = (event) => event.target instanceof Element && !!event.target.closest(".ProseMirror");

  /** Voile du dépôt hors des pages Fichiers et Outils. */
  function veil(show) {
    let el = $(".drop-veil");
    if (!show) {
      el?.classList.remove("is-visible");
      return;
    }
    if (!el) {
      el = document.createElement("div");
      el.className = "drop-veil";
      el.setAttribute("aria-hidden", "true");
      el.append(document.createElement("p"));
      document.body.append(el);
    }
    const space = $("[data-island] .isl-btn[aria-current='true'] .isl-label")?.textContent?.trim();
    el.firstChild.textContent = space ? `Lâcher pour envoyer dans ${space}` : "Lâcher pour envoyer";
    el.classList.add("is-visible");
  }

  document.addEventListener("dragover", (event) => {
    if (!carriesFiles(event) || !$("#app") || inEditor(event)) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "copy";
    const zone = $("[data-dropzone]");
    // Au-dessus d'un dossier, c'est lui qui s'allume (voir « Ranger en glissant »).
    if (zone) zone.classList.toggle("is-over", !dropTarget(event));
    else veil(true);
  });

  document.addEventListener("dragleave", (event) => {
    // relatedTarget vide : le pointeur a quitté la fenêtre.
    if (event.relatedTarget !== null) return;
    $("[data-dropzone]")?.classList.remove("is-over");
    veil(false);
    mark(null);
  });

  document.addEventListener("drop", (event) => {
    if (!carriesFiles(event) || !$("#app") || event.defaultPrevented || inEditor(event)) return;
    event.preventDefault();
    $("[data-dropzone]")?.classList.remove("is-over");
    veil(false);
    // Lâchés sur un dossier de l'onglet Fichiers : ils y arrivent.
    const target = dropTarget(event);
    mark(null);
    addFiles(
      event.dataTransfer.files,
      target ? { space: target.dataset.dropSpace, folder: target.dataset.dropFolder } : undefined,
    );
  });

  // --- Ranger en glissant (onglet Fichiers, SPEC « Dossiers ») : un fichier,
  // une note ou un dossier lâché sur un dossier (une ligne, le dossier d'un
  // espace, un pas du fil d'Ariane) y est rangé. La ligne porte l'adresse de
  // son rangement (data-drag-move), le dossier son espace et son numéro
  // (data-drop-space, data-drop-folder : vide pour la racine de l'espace).
  // Le serveur vérifie tout (niveaux, homonymes) et dit ce qu'il a fait : la
  // page est rechargée avec son message. La fenêtre « Ranger » reste le
  // chemin au clavier et au doigt.

  /** Dossier sous le pointeur, s'il en est un. */
  function dropTarget(event) {
    return event.target instanceof Element ? event.target.closest("[data-drop-space]") : null;
  }

  /** Allume un seul dossier : celui où l'on va lâcher. */
  function mark(target) {
    document.querySelectorAll(".is-drop-target").forEach((el) => {
      if (el !== target) el.classList.remove("is-drop-target");
    });
    target?.classList.add("is-drop-target");
  }

  /** Un dossier ne se lâche pas sur lui-même. */
  const accepts = (target) =>
    !!target && !(dragged?.folder && target.dataset.dropFolder === dragged.folder);

  document.addEventListener("dragstart", (event) => {
    const row = event.target instanceof Element ? event.target.closest("[data-drag-move]") : null;
    if (!row) return;
    dragged = { url: row.dataset.dragMove, folder: row.dataset.dragFolder || "" };
    event.dataTransfer.effectAllowed = "move";
    // Firefox ne commence le glissement qu'avec une donnée.
    event.dataTransfer.setData("text/plain", row.querySelector("a")?.textContent?.trim() || "");
    row.classList.add("is-dragging");
  });

  document.addEventListener("dragend", () => {
    document.querySelector(".is-dragging")?.classList.remove("is-dragging");
    mark(null);
    dragged = null;
  });

  document.addEventListener("dragover", (event) => {
    const target = dropTarget(event);
    const fromComputer = carriesFiles(event);
    if (!dragged && !fromComputer) return;
    mark(accepts(target) ? target : null);
    if (dragged && accepts(target)) {
      event.preventDefault();
      event.dataTransfer.dropEffect = "move";
    }
  });

  document.addEventListener("drop", (event) => {
    if (!dragged) return;
    event.preventDefault();
    const target = dropTarget(event);
    const move = dragged;
    dragged = null;
    mark(null);
    if (accepts(target)) rangeTo(move.url, target.dataset.dropSpace, target.dataset.dropFolder);
  });

  /** Envoie le rangement (le formulaire de la fenêtre « Ranger »), puis
   *  recharge la page : le serveur y met son message (rangé, ou refusé). */
  async function rangeTo(url, space, folder) {
    const here = location.pathname + location.search;
    const body = new URLSearchParams({ space_id: space, folder_id: folder || "", next: here });
    try {
      await fetch(url, {
        method: "POST",
        headers: {
          "X-CSRF-Token": csrfToken(),
          "X-Espace": tabSpace(),
          "Content-Type": "application/x-www-form-urlencoded",
        },
        body,
        // La redirection n'est pas suivie : c'est la page rechargée qui lit
        // le message laissé par le serveur.
        redirect: "manual",
      });
    } catch {
      // Connexion perdue : la page rechargée montre que rien n'a bougé.
    }
    window.htmx?.ajax("GET", here, { target: "body", swap: "innerHTML transition:true" });
  }
})();
