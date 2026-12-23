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
// vient d'ici, pas du serveur, donc sans Content-Security-Policy. Le ciel, la
// courbe et l'aile sont ceux de la page d'erreur (templates/error.html,
// app.css) ; elle se recharge seule quand la connexion revient.
const ciel = (h) => (h >= 6 && h < 9 ? "aube" : h >= 9 && h < 17 ? "jour" : h >= 17 && h < 21 ? "soir" : "nuit");
const horsLigne = () => `<!doctype html>
<html lang="fr"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">
<meta name="color-scheme" content="light dark"><title>Survol</title>
<style>
:root{color-scheme:light dark;--bg:light-dark(#fbfaf7,#0b0b0a);--text:light-dark(#141413,#f2efe9);--text-2:light-dark(#5f5b55,#a39d94)}
html{-webkit-tap-highlight-color:transparent}
body{margin:0;min-height:100dvh;display:grid;grid-template-rows:auto 1fr;background:var(--bg);color:var(--text);font:400 16px/24px -apple-system,BlinkMacSystemFont,"Helvetica Neue",sans-serif}
.ciel{box-sizing:border-box;--ciel:#080b1f,#1d2350;display:flex;align-items:flex-end;min-height:46dvh;padding-top:6vw;overflow:hidden;background:linear-gradient(light-dark(transparent,rgb(0 0 0/.35)) 0 0),linear-gradient(var(--ciel));color:#fff}
.aube{--ciel:#42598c,#a293b2 55%,#caa09b}
.jour{--ciel:#3273ac,#66aee1}
.soir{--ciel:#f0a48c,#f6bfa0}
.ciel:not(.nuit){color:light-dark(#0b0b0f,#fff)}
svg{flex:none;width:100%;margin-bottom:-1px;overflow:visible;fill:currentColor}
.sol{fill:var(--bg)}
.aile{transform:translate(714px,876px) rotate(-3.6deg) scale(.36) translate(-116px,-110px)}
@media (max-width:600px){.aile{transform:translate(714px,846px) rotate(-3.6deg) scale(.54) translate(-116px,-110px)}}
main{box-sizing:border-box;width:100%;max-width:1080px;margin:0 auto;padding:24px max(5vw,20px) 40px}
h1{margin:0 0 12px;font-size:32px;line-height:1.1;letter-spacing:-.03em}
p{margin:0;max-width:48ch;color:var(--text-2)}
button{min-width:160px;height:48px;margin-top:24px;padding:0 24px;border:0;border-radius:999px;background:var(--text);color:var(--bg);font:inherit;font-weight:600;-webkit-user-select:none;user-select:none}
button:active{opacity:.7}
</style></head>
<body><div class="ciel ${ciel(new Date().getHours())}" aria-hidden="true"><svg viewBox="0 880 1080 240"><path class="sol" d="M-60 1134.7C485.4 941 892.2 870.8 1057.3 1021.6C1089 1050.5 1111.2 1086.8 1125 1129.4V1140H-60Z"/><path class="aile" d="M30.17 5.57C139.48 54.39 218.36 99.67 218.36 137.87C218.36 181.03 120.02 207.56 13.9 213.57C45.73 188.1 144.78 142.82 144.78 109.57C144.78 80.21 88.18 37.76 30.17 5.57Z"/></svg></div>
<main><h1>Pas de connexion</h1>
<p>Survol a besoin d'Internet pour ouvrir tes notes et tes tâches. Rien n'est perdu.</p>
<button type="button" onclick="location.reload()">Réessayer</button></main>
<script>addEventListener("online", () => location.reload())</script></body></html>`;

self.addEventListener("fetch", (event) => {
  if (event.request.mode !== "navigate" || event.request.method !== "GET") return;
  event.respondWith(
    fetch(event.request).catch(
      () =>
        new Response(horsLigne(), {
          status: 503,
          headers: { "Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store" },
        }),
    ),
  );
});
