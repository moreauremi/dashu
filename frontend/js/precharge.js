// Préchargement d'une page au toucher : ce qui peut l'être, décidé sans navigateur
// (testé par node tests/js/precharge.mjs ; le reste est dans app.js, testé dans Chromium).
//
// Un lien qui agit (déconnexion, suppression, connexion, téléchargement…) n'est jamais
// préchargé : on le reconnaît à un segment de son chemin, ou à son extension.

const SEGMENTS_QUI_AGISSENT = new Set([
  "auth", "login", "logout", "validation", "oauth", "microsoft", "rejoindre", "reinit", "s",
  "connect", "disconnect", "delete", "supprimer", "retracter", "download", "raw", "new",
]);
const FICHIER = /\.(zip|pdf|md|ics|csv)$/;

/** URL à précharger pour ce lien, ou null : autre site, page courante, ou lien qui agit. */
export function urlPrechargeable(href, base) {
  let url;
  let courante;
  try {
    url = new URL(href, base);
    courante = new URL(base);
  } catch {
    return null;
  }
  if (url.origin !== courante.origin || !/^https?:$/.test(url.protocol)) return null;
  if (url.pathname === courante.pathname && url.search === courante.search) return null;
  const segments = url.pathname.toLowerCase().split("/").filter(Boolean);
  if (segments.some((s) => SEGMENTS_QUI_AGISSENT.has(s) || /^(export|download)/.test(s) || FICHIER.test(s))) return null;
  url.hash = "";
  return url.href;
}
