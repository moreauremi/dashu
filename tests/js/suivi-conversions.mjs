// Suivi des vignettes et des conversions dans la page Fichiers (vrai htmx, vrai dashu, vrai service de conversion).
// Service arrêté d'abord : la page redemande, le serveur répond 204 tant que rien ne change et le bloc reste le même
// nœud (ni annonce répétée ni focus perdu). Puis le service démarre : la vignette prend la place de l'icône sans
// recharger la page, la conversion s'affiche finie, et plus rien ne se redemande.
//
//   PLAYWRIGHT_CORE=/chemin/node_modules/playwright-core node tests/js/suivi-conversions.mjs <binaire dashu> [port]
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { resolve } from "node:path";
import { demarrer } from "./serveur.mjs";

const [bin, port = "3990"] = process.argv.slice(2);
const s = await demarrer({ bin, port: Number(port), staticDir: new URL("../../static", import.meta.url).pathname });
const attendre = (ms) => new Promise((r) => setTimeout(r, ms));
const erreurs = [];
let worker;
let page;
try {
  const ctx = await s.nav.newContext({ storageState: s.etat, viewport: { width: 1280, height: 800 } });
  page = await ctx.newPage();
  page.on("pageerror", (e) => erreurs.push(String(e)));
  await page.goto(`${s.base}/e/ecole/files`);
  const png = await page.screenshot({ type: "png", clip: { x: 0, y: 0, width: 640, height: 480 } });

  const envoi = await s.api("POST", "/files/uploads", { name: "plage.png", size: png.length, space: "ecole" });
  await fetch(`${s.base}/api/v1/files/uploads/${envoi.upload}?offset=0`, { method: "PUT", headers: { authorization: `Bearer ${s.jeton}` }, body: png });
  const id = (await s.api("GET", "/files?space=ecole"))[0].id;

  // Une compression demandée, service éteint : elle reste « en attente ».
  await page.goto(`${s.base}/e/ecole/files`);
  const csrf = await page.evaluate(() => JSON.parse(document.querySelector("#app").getAttribute("hx-headers"))["X-CSRF-Token"]);
  const statut = await page.evaluate(
    async ([id, csrf]) =>
      (await fetch(`/files/${id}/compress`, { method: "POST", headers: { "X-CSRF-Token": csrf, "Content-Type": "application/x-www-form-urlencoded" }, body: "next=/e/ecole/files" })).status,
    [id, csrf],
  );
  assert.equal(statut, 200, "la redirection mène à la liste");

  const reponses = { jobs: [], thumbs: [] };
  page.on("response", (r) => {
    const u = new URL(r.url());
    if (u.pathname === "/files/jobs") reponses.jobs.push(r.status());
    if (u.pathname === "/files/thumbs") reponses.thumbs.push(r.status());
  });
  await page.goto(`${s.base}/e/ecole/files`);
  assert.equal(await page.locator(`#thumb-${id}`).count(), 1, "la ligne attend sa vignette");
  assert.equal(await page.locator("#thumb-poll[hx-get]").count(), 1, "la liste redemande ses vignettes");
  assert.equal(await page.locator("#file-jobs[hx-get]").count(), 1, "le suivi se redemande");
  await page.evaluate(() => {
    document.querySelector("#file-jobs").dataset.marque = "1";
    // Ce qu'un lecteur d'écran entend : les textes posés dans la région, qui doit rester le même nœud.
    window.dits = [];
    const region = document.querySelector("#jobs-dit[role=status]");
    region.dataset.marque = "1";
    new MutationObserver(() => window.dits.push(region.textContent)).observe(region, { childList: true, characterData: true, subtree: true });
    document.querySelector("a.file-name").focus();
  });
  await attendre(3600);
  assert.ok(reponses.jobs.length >= 2, `le suivi se redemande chaque seconde : ${reponses.jobs}`);
  assert.ok(reponses.jobs.every((c) => c === 204), `rien n'a changé : 204 : ${reponses.jobs}`);
  assert.equal(await page.locator("#file-jobs[data-marque]").count(), 1, "le bloc n'est pas remplacé");
  assert.equal(await page.evaluate(() => document.activeElement.className), "file-name", "le focus reste sur la ligne");
  assert.deepEqual(await page.evaluate(() => window.dits), [], "rien n'a changé : rien n'est annoncé");
  assert.equal(await page.locator("#file-jobs[aria-live], #file-jobs [aria-live]").count(), 0, "le suivi ne s'annonce pas à chaque pour cent");

  // Le service démarre : vignette et copie arrivent sans recharger.
  worker = spawn(resolve(bin), ["worker"], { env: { ...process.env, WORK_DIR: `${s.dir}/travail` }, stdio: "ignore" });
  await page.waitForSelector(`img.file-thumb[src="/files/${id}/thumb"]`, { timeout: 25000 });
  await page.waitForSelector("#file-jobs .job-row.is-done, #file-jobs .job-row.is-failed", { timeout: 25000 });
  await attendre(2500);
  assert.equal(await page.locator("#thumb-poll[hx-get]").count(), 0, "plus de vignette à attendre");
  assert.equal(await page.locator("#file-jobs[hx-get]").count(), 0, "plus de tâche à suivre");
  const dits = await page.evaluate(() => window.dits.filter(Boolean));
  assert.ok(dits.length === 1 && /^(Prêt|Échec) : plage/.test(dits[0]), `la fin est annoncée une fois : ${JSON.stringify(dits)}`);
  assert.equal(await page.locator("#jobs-dit[data-marque]").count(), 1, "la région annoncée reste en place");
  const avant = reponses.jobs.length + reponses.thumbs.length;
  await attendre(2500);
  assert.equal(reponses.jobs.length + reponses.thumbs.length, avant, "plus aucune demande");
  assert.deepEqual(erreurs, []);
  console.log(`ok : suivi ${reponses.jobs.length} demandes, vignettes ${reponses.thumbs.length}`);
} finally {
  worker?.kill();
  await s.arreter();
}
