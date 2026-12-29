# Développer

[Retour au README](../README.md)

## Développement

```text
dashu/
├── Cargo.toml
├── build.rs                empreintes des fichiers statiques, classes de la grille de l'agenda
├── migrations/             schéma SQL, appliqué au démarrage
├── .sqlx/                  métadonnées des requêtes (vérification à la compilation sans base)
├── src/
│   ├── main.rs             serveur, set-password, backup, quota, tools, healthcheck, version
│   ├── lib.rs              état partagé et routeur
│   ├── config.rs           variables d'environnement
│   ├── db.rs               pool SQLite, mode WAL, migrations
│   ├── assets.rs           fichiers statiques embarqués
│   ├── time.rs             Europe/Paris, dates en français
│   ├── registry.rs         registre des outils de la barre latérale, affichés ou masqués par espace, outils réservés
│   ├── onelife/            1Life, outil réservé : accueil, Clients (liste, fiche, identité, journées, Gantt), Audit, génération par l'IA, réglages
│   ├── auth/               identifiants, Google, sessions, limiteur de tentatives
│   ├── spaces/             espaces et espace actif
│   ├── dashboard/          page d'accueil et widgets
│   ├── tasks/              page Tâches : Kanban, détail d'une tâche, sous-tâches
│   ├── files/              fichiers : envoi, liste, téléchargement, quota (v2)
│   ├── folders/            dossiers des fichiers et des notes, fenêtre « Ranger »
│   ├── tools/              compression : tâches (mod.rs) et service de conversion (worker.rs)
│   ├── notes/              liste, éditeur, tags, rendu Markdown, téléchargement (.md, PDF)
│   ├── calendar/           lecture iCal, synchro, grille jour/semaine
│   ├── commands/           barre de commandes « / » : liste, lecture d'une ligne, exécution
│   ├── settings/           thème, mot de passe, Google, sources iCal
│   ├── demo/               démo statique de survol.dev/demo (feature `demo`, jamais sur le serveur)
│   └── web/                erreurs, CSRF, en-têtes de sécurité, /styleguide
├── templates/              gabarits askama : pages et fragments htmx (préfixe _)
├── static/                 CSS, JS, icônes, polices (embarqués dans le binaire)
├── frontend/               sources JS : éditeur de notes (ProseMirror, bundle static/js/editor.js), tableau blanc (tableau/, bundle static/js/tableau.js et css/tableau.css) et nos scripts (js/, serrés vers static/js/)
├── tests/                  tests d'intégration + fixtures/pronote.ics
├── deploy/lxc/             installation sans Docker : install.sh, services systemd, dashu-update, -backup, -restore, -admin
├── deploy/hermes/          commande `dashu` et skill de l'assistant Hermès, et leur install.sh
├── scripts/                backup.sh (variante Docker), build-assets.mjs, dev.cmd
└── Dockerfile, docker-compose.yml
```

La page d'accueil publique de survol.dev (`website/`) vit sur la branche `main`, pas ici.

**Modifier une requête SQL.** Les requêtes sont vérifiées à la compilation contre le schéma, à partir du dossier `.sqlx` (le fichier `.cargo/config.toml` active ce mode hors-ligne). Après avoir touché à une requête ou à une migration, régénérer ces métadonnées avec [sqlx-cli](https://crates.io/crates/sqlx-cli) :

```bash
cargo install sqlx-cli@0.8.6 --no-default-features --features sqlite
```

Toujours sur une base jetable, jamais sur `dashu.db` : sqlx-cli active les clés étrangères, alors que certaines migrations (0007) exigent qu'elles soient coupées, comme le fait dashu au démarrage (`src/db.rs`). Sur une base qui a du contenu, la migration 0007 refuse de tourner dans ces conditions plutôt que de tout effacer.

```bash
export DATABASE_URL=sqlite://target/prepare.db
```

```bash
sqlx database create && sqlx migrate run && cargo sqlx prepare
```

**Retoucher le CSS sans recompiler.** Les fichiers statiques sont embarqués dans le binaire. En développement, la variable `DASHU_STATIC_DIR=static` les fait relire sur le disque à chaque requête (c'est ce que fait `scripts/dev.cmd` sous Windows). Les scripts de `frontend/js/` n'y sont pas relus : après une retouche, `npm run build` les régénère dans `static/js/`.

**Le CSS est serré au build.** `static/css/app.css` reste lisible dans le dépôt (commentaires, indentation) ; `build.rs` en retire commentaires et espaces inutiles (`minify_css`) avant d'y calculer l'empreinte, et le binaire n'embarque que la version serrée (environ 25 % plus petite, 40 % en brotli). Pas de Node ni de dépendance : une dizaine de règles, testées par `tests/integration/atelier.rs` (URL de polices réécrites avec empreinte, grille de l'agenda présente). Le mode `DASHU_STATIC_DIR` sert le source tel quel. Les scripts écrits à la main (`frontend/js/` : `app.js`, `atelier.js`, `dashboard.js`, `demo.js`, `files.js`, `memoire.js`, `tasks.js`) sont serrés par esbuild dans `npm run build` (voir plus bas) : la version lisible est dans `frontend/js/`, celle que sert dashu dans `static/js/`.

**Mettre à jour htmx, l'éditeur (ProseMirror), pdf.js, Excalidraw ou les icônes, ou modifier `frontend/` (éditeur et `frontend/js/`).** Ces fichiers sont produits par un script et versionnés dans `static/` ; Node ne sert qu'à ça :

```bash
npm install && npm run build
```

La CI refait ce build (`npm ci --ignore-scripts`, `npm run build`) et échoue si `static/` en diffère : « static/ n'est pas à jour ». Le build est déterministe (deux builds de suite donnent les mêmes octets).

**Refaire le sous-ensemble d'Inter.** `static/fonts/inter-latin.woff2` n'est pas la police d'origine : `scripts/subset-fonts.mjs` en garde le français (latin de base, latin-1, `« » ’ … – — €`, quelques flèches), la graisse 400 à 700 et les seules fonctionnalités utilisées (crénage, chiffres tabulaires). Il part de `@fontsource-variable/inter` 5.3.0 (la même police, sous licence OFL). À relancer seulement pour changer la liste des caractères ; les deux paquets servent une fois et ne sont pas dans `package.json` :

```bash
npm install --no-save subset-font@2.9.0 @fontsource-variable/inter@5.3.0
node scripts/subset-fonts.mjs
```

Le script affiche la `unicode-range` à recopier dans `@font-face` (`static/css/app.css`) si les plages changent.

**Guide de style.** La page `/styleguide` (connecté) montre toutes les briques de l'interface dans les deux thèmes : couleurs, typographie (titre de page et surtitre, métadonnées en mono), boutons, champs, messages, cartes, lignes de 44 px, navigation, états vides, matières de l'agenda, note rendue. C'est la référence avant d'ajouter un écran : un composant nouveau s'y ajoute d'abord.

## Démo statique (survol.dev/demo)

Le bouton « Tester » de survol.dev ouvre une démo sans compte ni serveur : l'application v1 figée en pages statiques, avec des données fictives (Camille Laurent, des entreprises inventées). Elle est servie par GitHub Pages sous `/demo`, à côté de la page d'accueil.

**Comment elle est faite.** Rien n'est recopié à la main : la commande `dashu demo-export` démarre l'application complète dans le processus, sur une base jetable, la remplit avec `src/demo/fixtures.json` par l'API, puis parcourt les pages comme un visiteur connecté et les écrit dans un dossier (`src/demo/export.rs`). Les dates sont calculées depuis le jour de la construction : la démo est reconstruite chaque nuit, elle n'est jamais périmée. Le module n'existe qu'avec la feature Cargo `demo` ; le binaire du serveur ne le contient pas.

**Dans le navigateur**, `frontend/js/demo.js` (chargé seulement dans ces pages) traduit chaque lien et chaque fragment htmx vers le fichier exporté, et arrête toute écriture avec le message « Disponible dans la version complète ». Le thème et la taille de l'interface se règlent quand même, gardés dans le navigateur ; « Réinitialiser la démo » les oublie. Un bandeau permanent rappelle que les données sont fictives.

Ce que la démo ne fait pas, par choix : rien ne s'enregistre (créer, modifier, supprimer), pas d'envoi de fichiers, pas de conversion ni de téléchargeur, pas de barre de commandes qui exécute, pas de 1Life ni d'administration. Une recherche ne trouve que ce qui a été exporté (les tags, pas le texte libre).

**La construire en local** (dossier `out/demo`, à servir depuis `out`) :

```powershell
cargo run --features demo -- demo-export out/demo
```

```powershell
python -m http.server 8000 --directory out
```

Puis ouvrir http://localhost:8000/demo/. `--base /autre` change le préfixe.

**Mise à jour de survol.dev/demo.** Le workflow « Publier dashu.dev » (`.github/workflows/pages.yml` de la branche `main`) reconstruit la démo depuis `v1` : chaque nuit à 4 h (UTC), à chaque push sur `v1` (la CI le relance), ou à la main (« Run workflow » dans l'onglet Actions, sur `v1` ou `main`). Le cron est dans le `pages.yml` de `v1`, qui ne publie rien lui-même et relance celui de `main` : GitHub ne lance un `schedule` que depuis la branche par défaut du dépôt, ici `v1`. Modifier les données : `src/demo/fixtures.json`, puis un commit sur `v1`.

## Choix techniques à connaître

Écarts ou précisions par rapport à la stack du cahier des charges :

| Sujet | Choix | Raison |
| --- | --- | --- |
| Dépendances front | htmx, pour l'éditeur ProseMirror (dont `prosemirror-collab`) et markdown-it, pdf.js pour lire les PDF, et Excalidraw (avec React) pour les tableaux ; rien d'autre | Règle de la spec. `frontend/js/app.js` (barre de commandes, raccourcis, horloge) et `frontend/js/atelier.js` (micro-interactions : case cochée, chiffres qui roulent, ajout rapide) sont écrits à la main (dans `frontend/js/`, serrés par esbuild vers `static/js/`). esbuild et lucide-static ne servent qu'à fabriquer les fichiers de `static/` et ne sont pas servis. Pour la police, `subset-font` (BSD-3-Clause, harfbuzz en wasm) ne tourne qu'à la main, une fois : il n'est pas dans `package.json`. |
| Polices : Inter et IBM Plex Mono (12 décembre 2026, habillage « Atelier ») | Inter pour l'interface, IBM Plex Mono pour les métadonnées (dates, compteurs, étiquettes, boutons). Auto-hébergées, trois fichiers woff2 dans `static/fonts/` : `inter-latin` (Inter variable, sous-ensemble français, graisses 400 à 700), `ibm-plex-mono-400` et `-600`. | Justification exigée par la spec. Polices sous licence SIL Open Font License 1.1 : Inter (Rasmus Andersson, github.com/rsms/inter) et IBM Plex Mono (IBM, github.com/IBM/plex). Fichiers tirés du site du portfolio (remim.me), qui les sert lui-même ; Plex Mono est versionné tel quel (fichiers officiels IBM 2.5.0, complets, depuis le 16 décembre 2026, voir `LICENCES-TIERS.txt`) ; Inter est allégé par `scripts/subset-fonts.mjs` (voir « Refaire le sous-ensemble d'Inter ») : les caractères hors du français (latin étendu : polonais, tchèque, turc…) s'affichent dans la police du système. Elles remplacent Rethink Sans et JetBrains Mono, et `@fontsource-variable/*` quitte `package.json`. La police à chasse fixe des notes (Réglages › Personnaliser) est désormais IBM Plex Mono. Poids : environ 125 Ko de fichiers au total, dont environ 75 Ko (Inter, Plex Mono 400) pour une page ordinaire. |
| Lecteur de PDF : pdf.js (`pdfjs-dist`, 18 novembre 2026) | Lire un PDF en entier dans dashu, sur ordinateur comme sur iPhone en mode app | Justification exigée par la spec. Avant, seule la première page s'affichait, en image. Écarté : le lecteur du navigateur dans un cadre, qui oblige à servir le PDF sans l'en-tête `sandbox` (Chrome refuse de l'afficher avec) et que Safari sur iPhone limite souvent à la première page ; et toutes les pages en images par le service de conversion (texte impossible à sélectionner, pas de zoom en mode app, place et calcul sur le serveur). pdf.js est la bibliothèque du lecteur de Firefox, maintenue par Mozilla, sans dépendance. On prend sa version « legacy », qui marche aussi sur des navigateurs pas tout à fait à jour, sans son interface (notre lecteur tient en un fichier, `frontend/pdf.js`), ni le moteur de JavaScript des PDF, ni les polices et tables de caractères optionnelles. Ses décodeurs d'images JBIG2 et JPEG 2000 (PDF scannés) sont pris en JavaScript : la CSP refuse WebAssembly. À mettre à jour quand Mozilla corrige une faille (`npm install pdfjs-dist@<version>`, puis `npm run build`). |
| Tableau blanc : Excalidraw 0.18.1, avec React (22 décembre 2026) | Dessiner à plusieurs dans un espace, sur ordinateur et sur iPhone | Justification exigée par la spec. MIT, sans filigrane ; essayé sous la CSP du site sans rien y ouvrir ; chargé seulement sur la page d'un tableau. Mermaid, les autres langues, le découpeur de polices (WebAssembly, refusé par la CSP : l'export en image emporte la police entière) et l'adresse de secours des polices sont retirés à la construction (`scripts/build-assets.mjs`). Écartés : tldraw (clé payante et filigrane), un éditeur écrit par nous (tactile, texte et annulation à refaire). `frontend/tableau/clavier-ios.js` contourne un défaut du clavier de l'iPhone (excalidraw#12917), à retirer quand il sera corrigé chez eux |
| Éditeur de notes : ProseMirror (et non plus CodeMirror) | Une seule vue mise en forme, menu `/` (depuis le 13 novembre 2026) | Justification exigée par la spec. CodeMirror édite du texte brut : il fallait l'aperçu à côté. ProseMirror édite un document mis en forme (c'est la base de la plupart des éditeurs façon Notion) ; markdown-it lit le Markdown à l'ouverture, `prosemirror-markdown` le réécrit à chaque modification. Le serveur ne change pas : il reçoit toujours du Markdown. Le bundle pèse autant que l'ancien (environ 116 Ko en gzip) : les 2 000 entités HTML de markdown-it et la détection des adresses nues sont remplacées par deux petits fichiers (`frontend/stub-*.js`). Le code n'est pas coloré pendant l'édition (il l'est dans le rendu du serveur). |
| sqlx 0.8 (et non 0.9) | Version imposée par `tower-sessions-sqlx-store` | Deux versions de sqlx ne peuvent pas lier SQLite dans le même binaire. |
| Notes en direct : `prosemirror-collab` et une WebSocket (16 novembre 2026) | Plusieurs personnes dans la même note, avec les curseurs | Justification exigée par la spec. Module officiel de ProseMirror (même auteur, une seule dépendance : `prosemirror-state`, déjà là ; le bundle de l'éditeur prend 9 Ko, code du direct compris) : il garde les modifications pas encore confirmées et les recale par-dessus celles des autres. Le serveur n'a qu'à numéroter et diffuser (`src/notes/live.rs`), sans lire le contenu. Écarté : Yjs (un CRDT qui fusionne même hors ligne), avec quatre bibliothèques JS, une crate Rust et un second état de la note à garder d'accord avec le Markdown. Côté serveur, la WebSocket vient d'axum (fonction `ws`). |
| reqwest 0.12 (et non 0.13) | Version qu'utilise `openidconnect` 4 | Un seul client HTTP, en rustls + ring, sans dépendance système. |
| syntect | Coloration du code des notes, côté serveur | « Code avec coloration » sans ajouter de JavaScript. Les classes produites sont filtrées par ammonia. |
| Fichiers statiques | Embarqués dans le binaire, empreinte dans le nom | Un seul fichier à déployer ; cache navigateur d'un an sans risque de version périmée. |
| Styles en ligne | Aucun | La CSP les interdit. L'agenda se place avec des classes générées par `build.rs` ; les menus de l'éditeur (`/`, mise en forme, liens, tableaux) avec une feuille construite en JavaScript (`adoptedStyleSheets`). |
| Thèmes | Fonction CSS `light-dark()` | Chaque couleur est écrite une fois. Demande un navigateur de 2024 ou plus récent (Chrome 123, Firefox 120, Safari 17.5). |
| Dates | Entiers Unix (UTC) en base | Affichage en Europe/Paris par `src/time.rs`, heure d'été comprise. |
| Déploiement | Binaire natif + systemd dans un LXC, pas Docker | La spec prévoyait Docker Compose. Sur un vieux serveur, un binaire de 15 Mo sous systemd évite une couche de plus ; l'image Docker reste construite par la CI. |
