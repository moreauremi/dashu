// Un vrai dashu pour les tests de navigateur : le binaire sur une base jetable, un compte, trois notes, une session
// ouverte (storageState). Tout dans la même commande (réseau privé de chaque commande, dans l'atelier).
//
//   const s = await demarrer({ bin, port, staticDir });  …  await s.arreter();
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

const EMAIL = "camille@demo.invalid";
const MDP = "mot-de-passe-de-test-12";
const JETON = "jeton-de-test-" + "x".repeat(40);
const attendre = (ms) => new Promise((r) => setTimeout(r, ms));

export async function demarrer({ bin, port, staticDir, racine = process.cwd(), env: extra = {}, preparer }) {
  const { chromium } = await import(
    process.env.PLAYWRIGHT_CORE ? pathToFileURL(join(process.env.PLAYWRIGHT_CORE, "index.mjs")).href : "playwright-core"
  );
  const base = `http://127.0.0.1:${port}`;
  const dir = mkdtempSync(join(process.env.TMPDIR || tmpdir(), "dashu-js-"));
  mkdirSync(`${dir}/fichiers`);
  mkdirSync(`${dir}/travail`);
  const env = {
    ...process.env,
    SESSION_SECRET: "s".repeat(64),
    ALLOWED_EMAILS: EMAIL,
    BASE_URL: base,
    BIND_ADDR: `127.0.0.1:${port}`,
    DATABASE_URL: `sqlite://${dir}/dashu.db?mode=rwc`,
    FILES_DIR: `${dir}/fichiers`,
    WORK_DIR: `${dir}/travail`,
    API_TOKEN: JETON,
    API_USER_EMAIL: EMAIL,
    ...(staticDir ? { DASHU_STATIC_DIR: resolve(staticDir) } : {}),
    ...extra,
  };
  const cli = spawnSync(resolve(bin), ["set-password", EMAIL], { env, input: MDP + "\n", encoding: "utf8", cwd: racine });
  if (cli.status !== 0) throw new Error(`set-password : ${cli.stderr}`);
  // `preparer({ cli, env, dir })` : accorde des outils, lance un service de plus (renvoie ses processus, arrêtés avec le serveur).
  const cli2 = (args, entree = "") => {
    const r = spawnSync(resolve(bin), args, { env, input: entree, encoding: "utf8", cwd: racine });
    if (r.status !== 0) throw new Error(`${args.join(" ")} : ${r.stderr}`);
    return r.stdout;
  };
  const enfants = (await preparer?.({ cli: cli2, env, dir })) ?? [];
  const serveur = spawn(resolve(bin), [], { env, stdio: "ignore", cwd: racine });
  for (let i = 0; i < 120; i++) {
    try {
      if ((await fetch(`${base}/health`)).status < 500) break;
    } catch {}
    await attendre(500);
  }
  const api = async (methode, chemin, corps) => {
    const r = await fetch(`${base}/api/v1${chemin}`, {
      method: methode,
      headers: { authorization: `Bearer ${JETON}`, "content-type": "application/json" },
      body: corps === undefined ? undefined : JSON.stringify(corps),
    });
    if (!r.ok) throw new Error(`${methode} ${chemin} : ${r.status} ${await r.text()}`);
    return r.status === 204 ? null : r.json();
  };

  // Session : connexion une fois, puis passage de la première visite.
  const nav = await chromium.launch({
    executablePath: process.env.CHROMIUM || "/usr/bin/chromium-headless-shell",
    args: ["--no-sandbox", "--disable-dev-shm-usage"],
  });
  const connexion = await nav.newContext();
  const lp = await connexion.newPage();
  await lp.goto(`${base}/login`);
  await lp.fill("input[name=email]", EMAIL);
  await lp.fill("input[name=password]", MDP);
  await Promise.all([lp.waitForNavigation(), lp.click("button[type=submit]")]);
  await lp.fill("input[name=first_name]", "Camille").catch(() => {});
  await lp.click("button:has-text('Continuer')", { timeout: 4000 }).catch(() => {});
  await attendre(1500);
  await lp.waitForSelector("text=Passer la visite", { timeout: 5000 }).then(() => lp.click("text=Passer la visite")).catch(() => {});
  await attendre(800);
  const etat = await connexion.storageState();
  await connexion.close();

  return {
    base,
    jeton: JETON,
    dir,
    nav,
    api,
    etat,
    async arreter() {
      await nav.close();
      serveur.kill();
      enfants.forEach((e) => e.kill());
    },
  };
}
