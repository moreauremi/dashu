// Service worker de dashu (Réglages › Notifications, src/push/mod.rs).
//
// Servi par dashu à /sw.js, une adresse fixe : il couvre tout le site. Il ne
// met rien en cache : il reçoit les notifications (chiffrées par le serveur,
// déchiffrées par le navigateur) et ouvre la page qu'elles désignent : ce
// site, et une seule autre origine, la page de validation des mises à jour
// (src/validation). Il ne touche qu'aux ouvertures de page qui échouent
// faute de réseau (voir « Hors ligne » plus bas).

// La seule origine, en plus de dashu, qu'une notification ouvre.
const VALIDER_ORIGIN = "https://valider.dashu.dev";

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (event) => event.waitUntil(self.clients.claim()));

self.addEventListener("push", (event) => {
  let data = {};
  try {
    data = event.data ? event.data.json() : {};
  } catch {
    data = { body: event.data ? event.data.text() : "" };
  }
  const title = typeof data.title === "string" && data.title ? data.title : "Survol";
  event.waitUntil(
    self.registration.showNotification(title, {
      body: typeof data.body === "string" ? data.body : "",
      tag: typeof data.tag === "string" ? data.tag : undefined,
      data: { url: typeof data.url === "string" ? data.url : "/" },
    }),
  );
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  const target = new URL((event.notification.data && event.notification.data.url) || "/", self.location.origin);
  // La page de validation : une nouvelle fenêtre, jamais une fenêtre de
  // dashu déjà ouverte (on ne la dirige pas hors de son site).
  if (target.origin === VALIDER_ORIGIN) {
    event.waitUntil(self.clients.openWindow(target.href));
    return;
  }
  // Jamais une autre adresse que ce site.
  if (target.origin !== self.location.origin) return;
  event.waitUntil(
    (async () => {
      const windows = await self.clients.matchAll({ type: "window", includeUncontrolled: true });
      for (const client of windows) {
        if (new URL(client.url).origin !== self.location.origin) continue;
        await client.focus();
        if ("navigate" in client) {
          try {
            await client.navigate(target.href);
          } catch {
            // Une fenêtre qu'on ne peut pas diriger : on la laisse au premier plan.
          }
        }
        return;
      }
      await self.clients.openWindow(target.href);
    })(),
  );
});

// Hors ligne : l'app ouverte depuis l'écran d'accueil sans réseau recevrait la
// page d'erreur du navigateur. Une ouverture de page (et elle seule : ni
// image, ni script, ni échange htmx) qui échoue reçoit à la place cette page
// courte, avec un bouton pour réessayer. Rien n'est gardé sur l'appareil : les
// notes et les fichiers n'y restent jamais. Le style est en ligne : la page
// vient d'ici, pas du serveur, donc sans Content-Security-Policy.
const HORS_LIGNE = `<!doctype html>
<html lang="fr"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<meta name="color-scheme" content="light dark"><title>Survol</title>
<style>
:root{--bg:#fbfaf7;--text:#141413;--text-2:#5f5b55;--border:#e2dfd8}
@media (prefers-color-scheme:dark){:root{--bg:#0b0b0a;--text:#f2efe9;--text-2:#a39d94;--border:#262421}}
html{-webkit-tap-highlight-color:transparent}
body{margin:0;min-height:100dvh;display:grid;place-content:center;gap:12px;padding:24px;text-align:center;background:var(--bg);color:var(--text);font:400 16px/24px -apple-system,BlinkMacSystemFont,"Helvetica Neue",sans-serif}
h1{margin:0;font-size:24px;line-height:30px;letter-spacing:-.01em}
p{margin:0;color:var(--text-2)}
button{justify-self:center;min-width:160px;height:48px;margin-top:12px;padding:0 24px;border:0;border-radius:999px;background:var(--text);color:var(--bg);font:inherit;font-weight:600;-webkit-user-select:none;user-select:none}
button:active{opacity:.7}
</style></head>
<body><h1>Pas de connexion</h1>
<p>Survol a besoin d'Internet pour ouvrir tes notes et tes tâches. Rien n'est perdu.</p>
<button type="button" onclick="location.reload()">Réessayer</button></body></html>`;

self.addEventListener("fetch", (event) => {
  if (event.request.mode !== "navigate" || event.request.method !== "GET") return;
  event.respondWith(
    fetch(event.request).catch(
      () =>
        new Response(HORS_LIGNE, {
          status: 503,
          headers: { "Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store" },
        }),
    ),
  );
});
