// Un formulaire validé avant que htmx soit prêt partirait tel quel : en GET vers la page ouverte, la saisie dans
// l'adresse (hx-post seul), ou sans le jeton des requêtes htmx (hx-boost). Il attend donc ici, texte en place, et
// repart une fois htmx prêt. Chargé dans l'en-tête sans `defer` (base.html) : aucun formulaire n'existe avant lui.

(() => {
  let retenu = null; // le dernier seulement : valider deux fois n'envoie qu'une fois

  /** Vrai si le navigateur sait envoyer ce formulaire sans htmx. */
  const natif = (form) =>
    form.getAttribute("method")?.toLowerCase() === "dialog" ||
    (form.hasAttribute("action") &&
      !["get", "post", "put", "patch", "delete"].some((verbe) => form.hasAttribute(`hx-${verbe}`)) &&
      form.closest("[hx-boost]")?.getAttribute("hx-boost") !== "true");

  // Sur `window`, après tous les autres : htmx ou un script de page qui prend l'envoi a déjà appelé preventDefault().
  addEventListener("submit", (event) => {
    if (event.defaultPrevented || natif(event.target)) return;
    event.preventDefault();
    retenu = { form: event.target, bouton: event.submitter };
  });

  // « Afficher le mot de passe » : les champs du même formulaire, le temps qu'elle est cochée.
  addEventListener("change", ({ target }) => {
    if (!target.matches?.("[data-voir]")) return;
    for (const champ of target.form.querySelectorAll('[autocomplete="new-password"]')) champ.type = target.checked ? "text" : "password";
  });

  // Au premier chargement, puis après chaque fragment que htmx a fini de préparer.
  addEventListener("htmx:load", () => {
    const { form, bouton } = retenu ?? {};
    retenu = null;
    if (form?.isConnected) form.requestSubmit(bouton?.form === form ? bouton : null);
  });
})();
