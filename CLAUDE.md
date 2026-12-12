# Consignes pour Claude Code

dashu est le tableau de bord perso de Rémi (tâches, notes Markdown, emploi du temps Pronote, trois espaces Perso, École et Taff). Un seul binaire Rust, en service sur son homelab. `SPEC.md` est le cahier des charges, `STATUS.md` l'état vérifié de chaque critère, `README.md` l'installation et l'exploitation. Les lire avant tout changement de fond.

**Nom affiché : Dashu** (depuis le 8 décembre 2026 ; on n'emploie plus « Hermes Dashboard »). En minuscules, dashu reste le nom dans le code, les commandes, les services et les variables. Le logo « Morse » (un tiret, deux points, puis le mot) est dans `static/logo.svg`, en morceaux : `tiret` et `points` pour le symbole, une lettre par morceau (`l-d` à `l-u`) pour le morphing (`assets::logo_complet`) ; favicon et icônes de l'app dans `static/favicon.svg` et `static/icons/`. Hermès, l'assistant du serveur (`deploy/hermes/`), est un autre sujet : il garde son nom. Le nom passe par `assets::APP_NAME`, le logo par `assets::logo()` (`static/logo.svg`).

Le contexte privé (infra, adresses, historique, suite prévue) est dans `PASSATION.md`, qui n'est jamais versionné. S'il est présent à la racine, le lire en début de session.

## Façon de travailler

- **Langue** : tout en français (code commenté, docs, messages de commit). Même ton que le README : phrases courtes, un terme technique expliqué la première fois.
- **Branches** : `v1` porte l'application ; `main` ne contient que la page d'accueil `website/` (GitHub Pages, dashu.dev).
- **Plus de PR** (décidé par Rémi le 4 décembre 2026) : on travaille sur `v1`, à jour de `origin/v1`, et on pousse directement dessus. Une évolution = un ou quelques commits clairs sur `v1`, pas de branche ni de PR.
- **Avant de pousser** : `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, et les scripts de `tests/deploy/` touchés. Sans review ni PR, c'est le seul contrôle avant la CI : ne jamais pousser sans eux.
- **La CI garde la production** : chaque push sur `v1` relance `.github/workflows/ci.yml` (tests, bac à sable, image Docker de moins de 30 Mo, installation). Le binaire du canal `v1` n'est publié (job `publier`) que si tout passe ; un push plus récent annule la CI en cours. Une CI rouge sur `v1` ne part donc pas en production, mais bloque aussi tout ce qui suit : la réparer tout de suite, par un nouveau commit.
- **Après le push** : attendre la CI verte de `v1` (le binaire est alors publié), puis Rémi lance `dashu-update` dans le conteneur (ou demande à Hermès « mets à jour dashu »). Rien ne se déploie tout seul. Dire à Rémi, à la fin, ce qui part et ce qu'il aura à faire sur le serveur.
- **Changements sensibles** (`deploy/lxc/`, `dashu-admin`, authentification, CSP) : sans PR, personne ne relit avant la production. Le signaler clairement à Rémi avant de pousser.
- **Chaque comportement nouveau a son test d'intégration** dans `tests/` (aide : `tests/integration/common/mod.rs`, `TestApp`, `logged_in`, `between`). Tous les tests d'intégration forment **un seul binaire** (`tests/integration/main.rs`, un `mod` par fichier, lié une fois au lieu de soixante) : un fichier nouveau se déclare dans `main.rs`, et un seul fichier se lance par `cargo test --test integration validation::`. Ils tournent en parallèle dans le même processus : pas de `set_var`, de dossier courant ni de port fixe.
- **Tenir les docs à jour** : `STATUS.md` quand un critère, une mesure ou un écart change ; `README.md` quand l'installation, l'exploitation ou une variable change.
- **Secrets** : ne jamais demander ni afficher un secret (jeton du tunnel Cloudflare, secret Google, `SESSION_SECRET`, `API_TOKEN`). Rémi les tape lui-même sur le serveur. Ne jamais versionner `.env` ni `PASSATION.md`.
- **Choix** : quand il y a une vraie décision, proposer 2 ou 3 options, dire ce que chacune change, signaler la moins chère. Être franc si une demande a un défaut.

## Pièges connus (ils ont déjà coûté du temps)

- **CSP stricte** (`src/web/headers.rs`) : aucun script ni style en ligne, pas d'attribut `style=` dans les templates. Un style calculé passe par une feuille construite en JavaScript (`new CSSStyleSheet()` + `document.adoptedStyleSheets`, voir la barre de progression du balayage dans `frontend/js/app.js`).
- **htmx** (`templates/base.html`) : `attributesToSettle` exclut `style`, sinon htmx recopie des styles en ligne et la CSP les bloque. La navigation remplace le contenu de `body` avec `transition:true` ; la règle `.htmx-added` est volontairement limitée, sinon la page clignote en noir.
- **Écouteurs JS** : la page est remplacée à chaque navigation. Les événements comme `wheel` restent accrochés à l'ancien élément au trackpad : on rattache l'écouteur à chaque nouveau `#app` (`bindWheel` dans `onPage`). Tout ce qui doit survivre à une navigation se rebranche dans `onPage`.
- **Fichiers statiques** : `build.rs` les embarque avec une empreinte dans le nom. Dans un template, toujours `{{ crate::assets::url("chemin") }}`. Les chemins `/static/…` écrits dans le CSS et le manifeste sont réécrits automatiquement. Un nouveau type de fichier demande son entrée dans `fn mime` de `build.rs`.
- **Requêtes SQL** : `sqlx::query!` est vérifié à la compilation, hors ligne, via `.sqlx/`. Après une requête ou une migration modifiée, régénérer avec la commande du README (« Modifier une requête SQL ») et versionner `.sqlx/`. Une migration ne se modifie jamais une fois poussée sur `v1` : on en ajoute une.
- **Dates** : stockées en secondes Unix UTC, affichées en Europe/Paris par `src/time.rs` (heure d'été comprise). Ne pas calculer de fuseau ailleurs.
- **Notes** : Markdown → HTML par pulldown-cmark, puis nettoyé par ammonia. Ne jamais afficher du contenu utilisateur sans ce nettoyage ou l'échappement d'askama.
- **Formulaires** : tout `POST` porte le jeton CSRF ; l'API `/api/v1` passe par le jeton `Bearer` (comparaison à temps constant).
- **Logs** : couleurs seulement dans un terminal. Sous systemd, journald classerait sinon les lignes en « blob data ».
- **Bac à sable systemd** (`deploy/lxc/hardening.conf`), absent en local et dans `cargo test` : `RestrictSUIDSGID=yes` refuse tout `chmod` qui pose le bit setgid (EPERM), et chaque `ReadWritePaths=` est un point de montage à part, donc `rename` de `/srv/dashu/tmp` vers `/srv/dashu/fichiers` échoue (EXDEV). La compression en est tombée en panne le 13 novembre 2026. Pour passer d'un dossier à l'autre : `move_file` (`src/tools/mod.rs`). La CI rejoue ce bac à sable (étape « Compression dans le bac à sable du serveur »).
- **Dépendances front** : rien en dehors de htmx et de l'éditeur (ProseMirror, markdown-it) sans justification écrite dans le README (règle de `SPEC.md`). Elles sont produites par `npm run build` et versionnées dans `static/`. Après une modification de `frontend/` (éditeur ou `frontend/js/`), relancer `npm run build` et versionner le résultat dans `static/js/` : **les scripts de dashu (`app.js`, `atelier.js`, `tasks.js`…) s'écrivent dans `frontend/js/`, jamais dans `static/js/`**, où `npm run build` n'écrit que de la version serrée. La CI refait `npm run build` et refuse un `static/` qui n'est pas celui du dépôt.
- **Éditeur de notes** (`frontend/editor/`) : le Markdown reste le format stocké. Un bloc nouveau a besoin des deux sens, lecture (`parser` de `format.js`) et écriture (`nodes`), sinon il se perd à l'enregistrement. ProseMirror retient Échap : l'éditeur rend lui-même le focus (voir `editorKeys`).
- **Téléphone** : l'application s'installe sur l'écran d'accueil de l'iPhone (`static/manifest.webmanifest`). En mode app, le zoom est bloqué (`touch-action` dans le CSS, viewport et gestes dans `app.js`) ; dans Safari il reste permis. Les champs de saisie font 16 px au moins sur écran tactile, sinon iOS zoome au focus.

## Le serveur, vu du code

- Conteneur LXC Debian sur Proxmox, binaire natif sous systemd. Pas de Docker en production (Docker reste une variante construite par la CI).
- `deploy/lxc/` contient tout ce qui tourne sur le serveur. **`dashu-update` réinstalle ces scripts à chaque mise à jour** : une modification ici part en production à la mise à jour suivante.
- `deploy/lxc/dashu-admin` est la commande forcée de la clé SSH d'Hermès, exécutée en root. Toute modification est sensible : garder exactement six actions (`status`, `logs [N]`, `restart`, `update`, `update-status`, `backup`), sans paramètre libre. Pas de restauration par Hermès.
- Le service est limité à 256 Mo de mémoire, en lecture seule sauf `/var/lib/dashu`, sans capacité Linux (`deploy/lxc/hardening.conf`). Un outil lourd (ffmpeg, LibreOffice…) doit tourner dans un service à part, pas dans dashu.
- `BASE_URL=https://app.dashu.dev` : la connexion Google ne marche que depuis cette adresse ; l'adresse Tailscale sert au mot de passe.
- Sauvegarde chaque nuit à 3 h 30 (heure du conteneur, UTC) ; `dashu-restore` pour restaurer. La base est sauvegardée sur le second disque (`ssd2`, `/var/backups/dashu`), les fichiers sur le premier (`/var/backups/dashu-fichiers`) : chaque sauvegarde est sur un autre disque que ce qu'elle protège.

## La suite : v2

Décidée avec Rémi le 11 novembre 2026, détaillée dans `PASSATION.md`. À écrire d'abord dans `SPEC.md` (périmètre, sécurité, critères d'acceptation), puis à faire par commits sur `v1`.

1. Monter le second disque du serveur (465 Go) dans le conteneur, pour les fichiers et les sauvegardes ; sauvegarder aussi les fichiers ; refaire un exercice de restauration.
2. **Fichiers, version courte** : fichiers par espace sans dossiers (tags et recherche comme les notes), aperçu, images collées et pièces jointes dans les notes, partage par lien temporaire, impossible à deviner et révocable. Fichiers envoyés servis en téléchargement ou isolés, jamais exécutés dans la page.
3. **Onglet Outils, conversions** : une zone de dépôt unique qui propose les formats possibles (images dont HEIC, PDF, Markdown et texte, audio et vidéo). Chaque conversion tourne isolée, avec limites de temps, de mémoire et de taille, sans réseau.
4. **Onglet Outils, liens YouTube, Instagram, TikTok vers MP4 ou MP3** (yt-dlp), en dernier : seuls ces trois sites sont acceptés, l'outil reste réservé au compte de Rémi, aucun partage par lien du résultat, et il n'apparaît pas dans le portfolio.
