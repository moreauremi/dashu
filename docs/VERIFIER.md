# Survol : vérifier un changement

Quoi lancer selon ce qu'on a changé. La référence est `.github/workflows/ci.yml` : si une commande diffère ici, c'est la CI qui a raison.

## Où lancer, et comment ne pas figer le serveur

Règles de Rémi (25 décembre 2026) :

1. **Compilations et tests complets : sur son PC quand il est allumé**, sinon dans l'atelier. Mode d'emploi : `deploy/atelier/CLAUDE-atelier.md`, « Le conteneur build ». Pas pendant une CI de `v1` : elle tourne sur le même PC.
2. **Dans l'atelier, une seule tâche lourde à la fois** : compilation, clippy, tests ou navigateur. Avant de lancer cargo, prendre le verrou commun : `flock /srv/atelier/cache/.cargo-atelier.lock cargo …`.
3. **Jamais `-j` ni `CARGO_BUILD_JOBS`** dans l'atelier : ils annulent la limite d'un compilateur à la fois. Un seul compilateur prend déjà environ 3 Go.
4. **Un seul navigateur, une seule page**, fermés dès la fin, même en cas d'erreur (`try … finally`). `messages-ios` et `editeur-app` ont besoin de deux personnes, donc de deux pages : les laisser à la CI ou les lancer sur le PC.
5. **Une commande tuée (signal 9, SIGKILL)** : penser d'abord au manque de mémoire, pas à un bug. Ne pas la relancer telle quelle ; prévenir Rémi.

## Quoi lancer

| Changement | À lancer |
| --- | --- |
| **Document seul** | Rien à compiler. Vérifier que chaque chemin, test et commande cités existent. |
| **Rust** | « Rust », ci-dessous |
| **Gabarit (`templates/`)** | « Rust » (les gabarits sont compilés), l'essai de l'écran, l'œil |
| **CSS (`static/css/app.css`)** | l'essai de l'écran, l'œil ; « Rust » avant l'envoi |
| **JavaScript (`frontend/`)** | « JavaScript », l'essai de l'écran, l'œil ; « Rust » avant l'envoi |
| **Requête SQL ou migration** | « SQL », puis « Rust » |
| **`deploy/`** | « Scripts de déploiement » |
| **API ou `src/appli/`** | « Rust », avec `app_contrat::` : l'app iPhone installée doit continuer à marcher |

Un document dans `docs/` fait quand même tout reconstruire par la CI ; seuls les `*.md` à la racine y échappent. Le grouper avec un envoi de code.

### Rust

Pendant le travail, un seul fichier de tests : `cargo test --locked --test integration accueil_jour::`. Avant l'envoi, tout :

```bash
cargo fmt --all --check
cargo clippy --all-targets --all-features --locked -- -D warnings
cargo clippy --all-targets --no-default-features --locked -- -D warnings
cargo test --locked
```

Si la démo est touchée (`src/demo/`, ou une page qu'elle montre) : `cargo test --locked --features demo --test demo`.

### JavaScript

Écrire dans `frontend/`, jamais dans `static/js/`. Puis `npm ci --ignore-scripts` et `npm run build`, et versionner `static/` avec le reste.

Essais sans navigateur, quelques secondes chacun (`node tests/js/<nom>.mjs`) :

- éditeur de notes : `wikilinks`, `adresses`, `exif`, `total`, `direct`, `session` ;
- tableaux : `tableau-synchro`, `tableau-pont`, `tableau-postit` ;
- graphe de la mémoire : `layout`, `sphere` ; gestes, messages, notifications, verre : `tirer`, `demandes`, `notifications`, `verre`.

### SQL

Une migration déjà envoyée sur `v1` ne se modifie jamais : on en ajoute une. Prendre le numéro qui suit la dernière de `migrations/`, après avoir regardé les branches en cours (deux branches ont déjà pris le même). Puis, sur une base jetable, jamais sur la vraie : `export DATABASE_URL=sqlite://target/prepare.db`, puis `sqlx database create && sqlx migrate run && cargo sqlx prepare` (cette dernière compile). Versionner `.sqlx/`. Si une garde échoue (`tests/requetes_comptes.txt`, `tests/requetes_fichiers.txt`), relire la requête avant de recopier la ligne : voir [SECURITE.md](SECURITE.md).

### Scripts de déploiement

Lancer `bash tests/deploy/<nom>.sh` :

- `deploy/lxc/` : `chemins` toujours ; plus `sauvegarde-fichiers` (`dashu-backup-files`), `cle-notes` (`dashu-cle-notes`), `comptes` (`dashu-compte`) ;
- `deploy/memoire/` : `memoire` ; `deploy/atelier/` : `atelier` (une partie : `--section <nom>`) ; `deploy/valider/` : `valider` ;
- `deploy/hote/` : `valideur` (`dashu-valideur`), `horsite` (`dashu-horsite` ; demande `restic` et `sqlite3`).

`tests/deploy/installation.sh` installe pour de vrai, en root : seulement dans la CI. `install.sh` et `dashu-update` ne sont donc prouvés que par une CI verte.

## Essais dans un navigateur

Préparation, une fois, hors du dépôt :

```bash
PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1 npm install --prefix /srv/atelier/cache/pw --no-save playwright-core@1.66.0
export CHROMIUM=/usr/bin/chromium-headless-shell
export PLAYWRIGHT_CORE=/srv/atelier/cache/pw/node_modules/playwright-core
```

**Sans Survol compilé** (`node tests/js/<nom>.mjs`) : `menu-notes`, `precharge`, `editeur-tableau`, `photo`, `feuille`.

**Avec le vrai binaire** : `cargo build --locked`, puis `node tests/js/<nom>.mjs target/debug/dashu`. Le CSS et le JavaScript sont relus sur le disque : pas de nouvelle compilation après une retouche. Un gabarit, lui, en demande une.

| Écran | Essai |
| --- | --- |
| Accueil (téléphone) | `accueil-ios` |
| Rail du jour (ordinateur) | `rail` |
| Notes | `notes-ios`, `menu-notes`, `editeur-tableau`, `photo` |
| Note écrite par Claude pendant qu'on y tape | `claude-direct` (`FOIS=20` : vingt fois l'essai de perte) |
| Note ouverte dans l'app iPhone | `editeur-app` (environ 4 minutes) |
| Agenda, Tâches, Fichiers | `agenda-ios`, `taches-ios`, `fichiers-ios` |
| Messages, Recherche | `messages-ios`, `messages-ecran`, `recherche` |
| Réglages, Plus ; Mémoire, 1Life, Journal, Mon école, Aide | `reglages-ios` ; `pages-ios` |
| Barre du bas, transitions, feuilles | `verre-ios`, `feuille` |
| Connexion et déconnexion | `deconnexion`, `ordinateur-partage` |
| Un formulaire validé avant que htmx soit prêt | `formulaires` |

Les essais `*-ios` vérifient aussi que l'ordinateur n'a pas changé : les lancer même pour une retouche du téléphone seul.

**Accessibilité**, à la main (la CI ne le lance pas), pour un écran nouveau ou une couleur changée : `AXE_JS=/chemin/axe-core/axe.min.js node tests/js/accessibilite.mjs target/debug/dashu`.

## À l'œil

Un essai vert ne dit pas que c'est beau. Regarder une capture de la vraie page, **en relisant la demande de Rémi**, pas le code :

- **Largeurs** : 320 et 390 px (téléphone) ; 860 et 861 px (la bascule) ; 1280, 1440 et 1920 px (le rail change à 1200 et 1440 ; le zoom, à 1680, 1920 et 2400).
- **Clair et sombre**, toujours les deux ; pour un écran nouveau ou une couleur changée, dans les six thèmes (Réglages › Personnaliser).
- **Tailles « Petite » et « Grande »** (Réglages › Personnaliser), surtout sur téléphone, où elles valent 90 et 112 %.
- **L'Accueil tient dans la fenêtre** : 1366 × 650, 1440 × 780 et 1905 × 910 ; 390 × 844 au téléphone.
- **Contenus difficiles** : titre très long, liste vide, compte neuf, journée chargée, Perso (qui réunit tous les espaces), espace partagé.
- **Rail ouvert et replié**, mouvement réduit. Rien ne déborde, rien ne se touche, aucun texte n'est en double.

## Ce que ces essais ne prouvent pas

- **Le vrai Safari** : le retour par le bord, le flou du verre, le clavier, le zoom à la saisie, la police du système et sa taille. Chromium n'a pas San Francisco : une capture de téléphone n'a pas la bonne police.
- **Le vrai Android** : l'app installée, le geste retour, les notifications.
- **Un lecteur d'écran** : axe trouve les oublis, pas une lecture confuse.
- **Le doigt** : la fluidité et le confort se jugent sur un téléphone.
- **Le serveur** : `cargo test` n'a pas son bac à sable. Seule la CI le rejoue, et en partie.

Dire à Rémi ce qui n'a pas été essayé, avec le geste précis à faire. « Tests verts » ne veut pas dire « vérifié sur iPhone ».

**Avant de dire que c'est fini**, donner les commandes lancées et leur résultat ; ce qui a échoué ou n'a pas été lancé ; ce qui reste à essayer à la main. Une CI rouge sur `v1` se répare tout de suite, par un nouveau commit.
