// « Ajouter un agenda », au navigateur : « Coller » remplit le champ et envoie, un presse-papiers vide laisse la main, et
// Google n'est proposé que s'il est réglé. node tests/js/agenda-ajout.mjs <binaire> <port> [static] [captures]
import assert from "node:assert/strict";
import { demarrer } from "./serveur.mjs";

const [bin, port, staticDir = "static", captures] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir, env: { GOOGLE_CLIENT_ID: "essai", GOOGLE_CLIENT_SECRET: "essai" } });

let code = 0;
try {
  for (const [nom, viewport] of [["ordi", { width: 1280, height: 900 }], ["tel", { width: 375, height: 760 }]]) {
    const ctx = await s.nav.newContext({ viewport, storageState: s.etat, permissions: ["clipboard-read", "clipboard-write"] });
    const p = await ctx.newPage();
    await p.goto(`${s.base}/calendar/ajouter`);
    const google = p.getByRole("link", { name: "Connecter Google Agenda" });
    assert.match(await google.getAttribute("href"), /connect\?importer=1$/);
    await p.locator("[data-splash]").waitFor({ state: "hidden" }).catch(() => {});
    if (captures) await p.screenshot({ quality: 50, path: `${captures}/agenda-${nom}.jpg`, fullPage: true });
    const coller = p.getByRole("button", { name: "Coller", exact: true });
    const champ = p.locator("input[name=lien]");

    await p.evaluate(() => navigator.clipboard.writeText(" "));
    await coller.click();
    // Rien à coller : le champ prend la main.
    await p.waitForFunction(() => document.activeElement?.name === "lien");

    // Un lien refusé sans réseau : la page dit pourquoi, sans le remettre dans le champ.
    await p.evaluate(() => navigator.clipboard.writeText("https://localhost/secret.ics"));
    const envoi = p.waitForResponse((r) => r.request().method() === "POST" && r.url().endsWith("/calendar/ajouter"));
    await coller.click();
    assert.equal((await envoi).status(), 422);
    await p.getByRole("alert").filter({ hasText: "réseau local" }).waitFor();
    assert.equal(await champ.inputValue(), "");
    // Après l'échange de la page, « Coller » est toujours là.
    await coller.waitFor();
    assert.equal(await p.evaluate(() => document.documentElement.scrollWidth > innerWidth), false, "rien ne déborde");
    await ctx.close();
  }
  console.log("agenda-ajout : ok");
} catch (e) {
  code = 1;
  console.log(e);
} finally {
  await s.arreter();
}
process.exitCode = code;
