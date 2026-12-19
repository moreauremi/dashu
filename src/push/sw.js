// Service worker de dashu (Réglages › Notifications, src/push/mod.rs).
//
// Servi par dashu à /sw.js, une adresse fixe : il couvre tout le site. Il ne
// met rien en cache et ne voit passer aucune requête : il reçoit seulement
// les notifications (chiffrées par le serveur, déchiffrées par le navigateur)
// et ouvre la page qu'elles désignent : ce site, et une seule autre origine,
// la page de validation des mises à jour (src/validation).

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
