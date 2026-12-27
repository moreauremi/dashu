// Données de départ des tests Tâches et Agenda du téléphone : des tâches de toutes les colonnes et échéances,
// des événements (journée entière, sur plusieurs jours, qui se chevauchent). Les routes de l'API créent les
// tâches ; le reste (colonne, sous-tâches, événements) passe par la base du serveur de test, que python3 ouvre
// (aucun module de plus ; le serveur de test est jetable).
import { spawnSync } from "node:child_process";

export const jour = (decalage) => jourParis(decalage);

/** Lance une requête SQL (ou plusieurs) sur la base du serveur de test. */
export function sql(dir, instructions) {
  const r = spawnSync("python3", ["-I", "-c", "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.executescript(sys.stdin.read()); c.commit()", `${dir}/dashu.db`], { input: instructions, encoding: "utf8" });
  if (r.status !== 0) throw new Error(`sql : ${r.stderr}`);
}

/** Tâches : 2 en retard, 3 cette semaine, 2 plus tard, 1 sans date ; 2 en cours ; 2 faites. */
export async function tachesDeTest(s) {
  const t = async (title, due_date, priority = "normal", space = "perso") => s.api("POST", "/tasks", { title, space, due_date, priority });
  const ids = {};
  ids.retard1 = (await t("Rendre le TP de Debian", jour(-1))).id;
  ids.retard2 = (await t("Rendez-vous chez le dentiste", jour(-2))).id;
  ids.semaine1 = (await t("Rendre le dossier E5", jour(0), "high")).id;
  ids.semaine2 = (await t("Acheter le cadeau de Noël", jour(3))).id;
  ids.semaine3 = (await t("Rapport de stage : plan", jour(6), "high")).id;
  ids.tard1 = (await t("Réviser les VLAN", jour(20))).id;
  ids.tard2 = (await t("Préparer l'oral", jour(40))).id;
  ids.cours1 = (await t("Configurer le pare-feu", jour(1))).id;
  ids.cours2 = (await t("Écrire le compte rendu", jour(-3))).id;
  ids.fait1 = (await t("Envoyer le CV", jour(-5))).id;
  ids.fait2 = (await t("Ranger le bureau", jour(-1))).id;
  sql(s.dir, `
    UPDATE tasks SET doing = 1 WHERE id IN (${ids.cours1}, ${ids.cours2});
    UPDATE tasks SET done = 1, done_at = strftime('%s','now') WHERE id IN (${ids.fait1}, ${ids.fait2});
    INSERT INTO task_items (task_id, title, done, position) VALUES
      (${ids.semaine1}, 'Plan du dossier', 1, 0), (${ids.semaine1}, 'Relire la partie réseau', 0, 1), (${ids.semaine1}, 'Schéma', 0, 2);
    UPDATE tasks SET repeat = 'daily' WHERE id = ${ids.semaine2};
  `);
  return ids;
}

/** Instant Unix (secondes) d'une heure de Paris, `decalage` jours après aujourd'hui (l'heure d'été et d'hiver comprises). */
export function paris(decalage, h, m = 0) {
  const [y, mo, d] = jourParis(decalage).split("-").map(Number);
  const brut = Date.UTC(y, mo - 1, d, h, m);
  const parts = new Intl.DateTimeFormat("en-US", { timeZone: "Europe/Paris", hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric" }).formatToParts(new Date(brut));
  const v = Object.fromEntries(parts.map((p) => [p.type, Number(p.value)]));
  const decalageMin = (Date.UTC(v.year, v.month - 1, v.day, v.hour, v.minute) - brut) / 60000;
  return (brut - decalageMin * 60000) / 1000;
}

/** Le jour (AAAA-MM-JJ) de Paris, `decalage` jours après aujourd'hui. */
export function jourParis(decalage = 0) {
  // Des jours civils, pas des multiples de 24 h : un jour de changement d'heure en dure 23 ou 25.
  const [y, m, d] = new Intl.DateTimeFormat("en-CA", { timeZone: "Europe/Paris" }).format(new Date()).split("-").map(Number);
  return new Date(Date.UTC(y, m - 1, d + decalage)).toISOString().slice(0, 10);
}

/**
 * Événements : cours, déjeuner, deux événements qui se chevauchent (14 h – 16 h et 14 h 30 – 15 h 30), une journée
 * entière, un événement de 3 jours (aujourd'hui 17 h à après-demain 12 h), et un le mois prochain.
 */
export function evenementsDeTest(s) {
  const ev = (espace, titre, lieu, debut, fin, journee = 0) =>
    `INSERT INTO events (user_id, space_id, title, location, starts_at, ends_at, all_day, created_at, updated_at)
     VALUES ((SELECT id FROM users LIMIT 1), (SELECT id FROM spaces WHERE name = '${espace}' LIMIT 1), '${titre}', '${lieu}', ${debut}, ${fin}, ${journee}, 0, 0);`;
  const midi = (n) => paris(n, 0);
  sql(s.dir, [
    ev("École", "Cours de maths", "Salle A3", paris(0, 10), paris(0, 11)),
    ev("Perso", "Déjeuner avec Léa", "", paris(0, 12, 15), paris(0, 13, 15)),
    ev("École", "Réseaux, TP en salle B12", "Salle B12", paris(0, 14), paris(0, 16)),
    ev("Entreprise", "Appel avec le tuteur", "", paris(0, 14, 30), paris(0, 15, 30)),
    ev("Perso", "Salle de sport", "", paris(0, 18), paris(0, 19)),
    ev("Entreprise", "Jour férié", "", midi(0), midi(1), 1),
    ev("École", "Séminaire de trois jours", "", paris(0, 17), paris(2, 12)),
    ev("Perso", "Dîner de famille", "", paris(35, 20), paris(35, 22)),
  ].join("\n"));
}

/**
 * Fichiers : un dossier « Cours » dans Perso, un sous-dossier « Réseaux » dedans, et trois fichiers (deux à la racine,
 * un dans le sous-dossier), envoyés par la page comme le fait un compte, depuis un navigateur de bureau.
 */
export async function fichiersDeTest(s) {
  const ctx = await s.nav.newContext({ viewport: { width: 1280, height: 800 }, storageState: s.etat });
  const p = await ctx.newPage();
  const racine = `${s.base}/e/perso/files`;
  const creer = async (nom) => {
    await p.click("[popovertarget=pm-nouveau]");
    await p.click("#pm-nouveau [popovertarget=pm-new-folder]");
    await p.fill("#pm-new-folder input[name=name]", nom);
    await Promise.all([p.waitForNavigation(), p.click("#pm-new-folder button[type=submit]")]);
  };
  const entrer = async (nom) => {
    await p.click(`main a:has-text("${nom}")`);
    // Pas l'adresse : celle de la page de départ a déjà un « dossier= ».
    await p.waitForFunction((n) => document.querySelector(".files-head h1")?.textContent.trim() === n, nom);
  };
  const envoyer = async (nom, texte) => {
    await p.setInputFiles(".page-head [data-upload-input]", { name: nom, mimeType: "text/plain", buffer: Buffer.from(texte) });
    // Arrivé au serveur : le nom s'affiche dans la file d'envoi bien avant. Puis une page neuve, sans recharge en cours.
    for (let i = 0; i < 150 && !(await s.api("GET", "/files?space=perso")).some((f) => f.name === nom); i++) await p.waitForTimeout(100);
    await p.reload();
    await p.waitForSelector(`.file-list a:has-text("${nom}")`, { timeout: 15000 });
  };
  const perso = `${racine}?dossier=espace`;
  await p.goto(perso);
  await creer("Cours");
  await p.goto(perso);
  await envoyer("Rapport de stage.txt", "Brouillon du rapport.");
  await envoyer("Liste de courses.txt", "Pain, lait.");
  await entrer("Cours");
  const cours = p.url();
  await creer("Réseaux");
  await p.goto(cours);
  await entrer("Réseaux");
  await envoyer("Notes-VLAN.txt", "Les VLAN séparent les réseaux.");
  await ctx.close();
}
