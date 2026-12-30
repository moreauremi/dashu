# dashu — Cahier des charges v1

Nov 10, 2026 · @Rémi Moreau

## Contexte et objectifs

dashu.dev est un espace de travail personnel tout-en-un, accessible en ligne, qui regroupe dans une seule interface, en modules qu'on allume ou non, les outils du quotidien pour trois cibles : les étudiants et alternants, les anciens étudiants qui gardent leur compte, et les particuliers qui séparent travail et vie perso. Les usages de départ (perso, école, travail) sont ceux de son auteur ; ils servent d'exemple, pas de limite.

Objectifs de la v1 :

- **Une seule porte d'entrée** : un login (identifiants ou Google) donne accès à tout.
- **Interface 100 % sur mesure** : aucun dashboard tout fait, aucune app tierce visible. Des bibliothèques open source légères sont autorisées en dessous.
- **Rust au maximum** : backend, logique métier et outils lourds côté navigateur en Rust.
- **Rapide et fluide** : chargement quasi instantané, navigation sans rechargement complet.
- **Projet fini** : une v1 réduite mais complète et déployée, plutôt qu'une v1 ambitieuse jamais terminée.

Ce document sert aussi de base de test : il est donné tel quel à Claude Fable 5.2 pour évaluer sa capacité à réaliser le projet (voir la dernière section).

## Périmètre v1

La v1 couvre cinq modules. Tout le reste est explicitement hors périmètre et listé dans la roadmap.

| Module | Inclus en v1 | Hors v1 |
| --- | --- | --- |
| Authentification | Identifiants + Google, sessions, déconnexion, rate limiting | 2FA, gestion multi-utilisateurs avancée |
| Espaces | Perso, École, Entreprise ; bascule rapide ; tout contenu rattaché à un espace | Espaces créés librement par l'utilisateur |
| Dashboard d'accueil | Widgets par espace : prochain événement, tâches du jour, dernières notes, horloge/date | Widgets configurables par glisser-déposer |
| Notes Markdown | Créer, éditer (une seule vue mise en forme, menu `/`), supprimer, tags, recherche plein texte | Partage public, collaboration temps réel |
| Emploi du temps | Import iCal Pronote Campus par URL, vue jour/semaine, rafraîchissement auto | Édition des cours, synchro Google Calendar |

Hors périmètre v1 : cloud de fichiers, convertisseur, outils PDF, retouche photo, TTS, transcription, assistant IA. Ils arrivent dans les versions suivantes.

## Stack technique

Rust côté serveur avec du HTML rendu par le serveur et HTMX pour l'interactivité. C'est la combinaison la plus rapide au chargement pour un dashboard de ce type. Les versions des crates (bibliothèques Rust) sont choisies à jour au moment du développement, pas figées dans ce document.

| Couche | Choix | Rôle |
| --- | --- | --- |
| Runtime | tokio | Exécution asynchrone, base de tout le serveur |
| Serveur web | axum + tower-http | Routes, compression gzip, fichiers statiques, logs |
| Templates | askama | HTML compilé avec le binaire, erreurs détectées à la compilation |
| Interactivité | htmx (≈ 14 Ko) | Remplacement partiel de page, navigation sans rechargement (`hx-boost`) |
| Base de données | SQLite via sqlx | Fichier unique, requêtes vérifiées à la compilation, migrations intégrées |
| Recherche | SQLite FTS5 | Recherche plein texte dans les notes, sans service externe |
| Mots de passe | argon2 | Hachage recommandé pour les mots de passe |
| Sessions | tower-sessions (store SQLite) | Cookie de session sécurisé côté serveur |
| Login Google | openidconnect | OAuth2 / OpenID Connect avec Google |
| Anti-bruteforce | tower\_governor | Limite de tentatives sur les routes de login |
| Markdown | pulldown-cmark + ammonia | Conversion Markdown → HTML, puis nettoyage contre le XSS |
| iCal | icalendar + reqwest | Téléchargement et lecture du flux Pronote Campus |
| Dates | chrono + chrono-tz | Fuseau Europe/Paris, heure d'été |
| Éditeur de notes | ProseMirror + markdown-it (JS) | Seule brique JS significative, chargée uniquement sur la page éditeur. Remplace CodeMirror 6 depuis le 13 novembre 2026 (justification dans le README) |
| Styles | CSS écrit à la main, variables CSS | Design sur mesure, pas de framework CSS |

Règle : aucune dépendance front en dehors de htmx et de l'éditeur (ProseMirror, markdown-it) sans justification écrite dans le README.

## Architecture et structure du projet

Tout dashu tient dans un seul binaire Rust qui sert les pages, gère l'authentification et synchronise l'agenda. Il est placé derrière un tunnel Cloudflare.

&#91;embedded content: architecture v1 · 1 binaire Rust, 2 conteneurs\]

Le tunnel est ouvert depuis le serveur vers Cloudflare, donc aucun port de la box n'est exposé. Pour la connexion Google, le navigateur est redirigé chez Google, puis dashu vérifie le jeton reçu.

**Structure du dépôt** : un dossier par module, chacun avec ses routes, ses handlers, ses requêtes SQL et ses templates.

```text
dashu/
├── Cargo.toml
├── SPEC.md                 ce cahier des charges
├── migrations/             migrations SQL versionnées
├── src/
│   ├── main.rs             démarrage, config, routeur
│   ├── config.rs           variables d'environnement
│   ├── db.rs               pool SQLite, mode WAL, migrations
│   ├── auth/               identifiants, Google, sessions, middleware
│   ├── spaces/             espaces et espace actif
│   ├── dashboard/          page d'accueil et widgets
│   ├── notes/              CRUD, tags, rendu Markdown
│   ├── calendar/           routes + synchro iCal en tâche de fond
│   ├── commands/           barre de commandes « / », FTS5
│   └── web/                erreurs, CSRF, en-têtes de sécurité
├── templates/              askama : layout, pages, fragments htmx
├── static/                 css, js (htmx, éditeur ProseMirror), icônes, polices
├── tests/                  tests d'intégration + fixtures/ (.ics)
├── scripts/backup.sh
├── Dockerfile
├── docker-compose.yml      dashu + cloudflared
└── .env.example
```

## Authentification et sécurité

Deux méthodes de connexion qui mènent au même compte. Le site est exposé sur Internet, donc la sécurité fait partie de la v1, pas d'une version ultérieure.

**Connexion par identifiants**

- Email + mot de passe, haché en Argon2id avec un sel par utilisateur.
- Mot de passe : 12 caractères minimum.
- Message d'erreur identique que l'email existe ou non (pas de fuite d'information).

**Connexion Google**

- Flux OpenID Connect « authorization code » avec PKCE et vérification du `state` et du `nonce`.
- Liaison au compte par l'email vérifié renvoyé par Google.
- Identifiants Google (client ID et secret) créés dans la Google Cloud Console, gratuits, stockés en variables d'environnement.

**Inscription**

- Fermée par défaut : seul un email présent dans `ALLOWED_EMAILS` (variable d'environnement) peut créer un compte ou se connecter via Google. dashu est un outil perso, pas un service public.

**Sessions et protections**

- Cookie `HttpOnly`, `Secure`, `SameSite=Lax`, durée 30 jours glissants, régénéré à la connexion.
- Protection CSRF sur tous les formulaires et requêtes HTMX qui modifient des données (jeton dans un en-tête).
- Rate limiting : 5 tentatives de login par minute, par compte et par IP ; plafonds plus larges par compte (toutes IP) et par IP (tous comptes), pour qu'une classe derrière la même adresse se connecte. « Mot de passe oublié » : pareil, compté à part.
- En-têtes de sécurité : Content-Security-Policy stricte, `X-Content-Type-Options`, `Referrer-Policy`.
- HTML issu du Markdown systématiquement nettoyé par ammonia.
- Aucun secret dans le dépôt Git : fichier `.env.example` uniquement.

**Notes chiffrées au repos** (décision de Rémi, 17 décembre 2026, « option C »)

- Titre et texte de chaque note (corbeille comprise) sont rangés chiffrés : AES-256-GCM (`ring`), nonce aléatoire, données associées = identifiant de la note et champ, format versionné (`c1:`) pour pouvoir changer de clé.
- Clé du serveur dans un fichier à part (`/var/lib/dashu/cle-notes`, `NOTES_KEY_FILE`), lisible par le service seul, à côté de la base (même disque), jamais dans la base ni dans ses sauvegardes ; copiée dans `/var/backups/dashu-cle` (root, 700) par `dashu-cle-notes` (installation, mise à jour, chaque nuit) ; `dashu-restore` met en place la clé qui ouvre la sauvegarde ou s'arrête. Sans clé alors que des notes, des tableaux ou des liens d'agenda chiffrés existent : dashu refuse de démarrer, sans en créer une autre.
- La même clé chiffre le lien iCal des agendas (accord de Rémi, 27 décembre 2026) : données associées = numéro de l'agenda ; toute comparaison (déjà ajouté, déjà partagé dans l'espace, lecture à ranger) passe par une empreinte à clé, jamais par le clair. Un lien qui ne s'ouvre pas met son agenda en échec, sans rien effacer.
- Les notes d'avant sont chiffrées au démarrage, par lots, avec reprise ; puis index compacté (`optimize`) et `VACUUM` ; `secure_delete` toujours actif.
- Tout continue de marcher : recherche (index FTS5 sans contenu, `detail=column` : les mots sans leur position ; compacté après purge de la corbeille et suppression de compte ; extraits et surlignage calculés après déchiffrement), API, MCP, Hermès, 1Life, export, direct, démo.
- Ce n'est pas un chiffrement de bout en bout : **l'administrateur peut techniquement accéder aux notes** ; il s'engage à ne le faire que pour le support demandé ou une obligation légale. Restent lisibles sans la clé : les mots de chaque note dans l'index de recherche (pas leur ordre), étiquettes, dossiers, fichiers, modèles de notes, tâches, métadonnées ; les sauvegardes d'avant le chiffrement jusqu'à leur purge.

## Modèle de données et espaces

Chaque contenu appartient à un utilisateur et à un espace. L'espace actif est stocké dans la session et filtre toutes les pages.

| Table | Colonnes principales | Remarques |
| --- | --- | --- |
| `users` | id, email (unique), password\_hash (nullable), google\_sub (nullable), created\_at | Un compte peut avoir un mot de passe, Google, ou les deux |
| `sessions` | gérée par tower-sessions | — |
| `spaces` | id, user\_id, slug (`perso`, `ecole`, `entreprise`), name, color, position | Les 3 espaces sont créés automatiquement à la première connexion |
| `notes` | id, user\_id, space\_id, title, body\_md, pinned, created\_at, updated\_at | `body_md` = source Markdown ; le HTML est généré à l'affichage |
| `notes_fts` | table virtuelle FTS5 sans contenu (`detail=column`) sur title + body\_md | Remplie par dashu à chaque écriture (`notes::cle::indexer`), vidée par trigger à la suppression |
| `tags` / `note_tags` | id, user\_id, name / note\_id, tag\_id | Relation plusieurs-à-plusieurs |
| `tasks` | id, user\_id, space\_id, title, done, due\_date, created\_at | Minimaliste en v1 : sert au widget « tâches du jour » |
| `calendar_sources` | id, user\_id, space\_id, name, ical\_url, ical\_empreinte, last\_fetched\_at | L'URL Pronote est un secret : chiffrée au repos, comparée par son empreinte à clé, jamais affichée en entier |
| `calendar_events` | id, source\_id, uid, title, location, starts\_at, ends\_at | Cache local, remplacé à chaque synchro |

Règles :

- Toutes les dates sont stockées en UTC et affichées en Europe/Paris.
- Chaque requête filtre sur `user_id` : un utilisateur ne voit jamais les données d'un autre, même si l'inscription s'ouvre un jour.
- Les migrations sqlx sont versionnées dans `migrations/` et appliquées au démarrage.

## Fonctionnalités v1 détaillées

### Pages et routes

| Route | Contenu |
| --- | --- |
| `/login` | Formulaire identifiants + bouton « Continuer avec Google » |
| `/auth/google`, `/auth/google/callback` | Flux OpenID Connect |
| `/logout` | Déconnexion (POST) |
| `/` | Dashboard de l'espace actif |
| `/notes/new`, `/notes/{id}` | Création, édition d'une note |
| `/notes` | Ancienne liste : mène à Fichiers, filtre « Notes » |
| `/calendar` | Emploi du temps, vue semaine par défaut |
| `/settings` | Mot de passe, compte Google lié, sources iCal |
| `/health` | Réponse `ok` pour la supervision, sans authentification |
| `/confidentialite` | Page publique « Confidentialité » (texte statique, sans session) ; lien discret sous le formulaire de connexion. Plus aucun blanc à remplir |

### Shell de l'application

- Barre latérale : logo dashu, sélecteur d'espace (Perso / École / Entreprise, chacun avec sa couleur), liens Dashboard, Notes, Agenda, Réglages.
- Changement d'espace en un clic, sans rechargement complet (HTMX).
- **Palette de commandes** `Ctrl+K` / `Cmd+K` : recherche dans les notes et accès rapide aux pages et actions (« nouvelle note », « changer d'espace »). *Remplacée le 13 novembre 2026 par la barre de commandes `/` (voir « Barre de commandes », en fin de document).*
- Raccourcis clavier : `N` nouvelle note, `G` puis `D` / `N` / `C` pour aller au Dashboard / Notes / Calendrier.

### Dashboard

- **Une seule vue** (Rémi, 28 décembre 2026) : hors du mode « Modifier », l'Accueil tient dans la fenêtre sans défiler tant que le contenu le permet ; chaque bloc montre les lignes entières qui rentrent, puis combien il en manque, et le lien de son titre mène au reste. Ordinateur : les rangées prennent la hauteur qui reste, de 104 px au double ; quand il faudrait moins, la page défile. Téléphone, « Aujourd'hui » à la taille Normale : au moins une ligne par liste, sinon tout s'affiche et la page défile.
- En-tête : date du jour, puis la semaine (courbe de charge et chiffres de chaque jour ; 24 décembre 2026, à la place de l'heure et de la salutation).
- Widget **Prochain événement** (clé interne `courses`, nom d'avant le 12 décembre 2026 : « Prochains cours ») : les 3 prochains événements de l'espace actif, quels qu'ils soient (cours iCal ou événements de dashu, journées entières comprises si elles commencent aujourd'hui ou plus tard : une journée entière commencée avant aujourd'hui, des vacances en cours par exemple, n'y figure pas), avec salle et heure (« Toute la journée » pour une journée entière).
- Widget **Tâches du jour** : ajouter, cocher, supprimer, en place.
- Widget **Notes récentes** : 5 dernières notes modifiées, plus les notes épinglées.
- Widget **Tâches, vue d'ensemble** (clé `tasks-overview`, module Tâches, étape 6 du chantier widgets) : quatre compteurs, chacun un lien vers le Kanban filtré : en retard, pour aujourd'hui, en cours (colonne « En cours ») et faites depuis lundi. Perso réunit les espaces ; un espace à la corbeille ou archivé ne compte pas ; module Tâches coupé : ni catalogue, ni page, fragment en 404. Proposé au catalogue seulement : la disposition par défaut ne change pas. Tailles pensées : 1×1 (deux par deux) et 2×1 (quatre en ligne).
- Widget **Partages actifs** (clé `shares`, module Fichiers, étape 7 du chantier widgets) : les liens de partage encore valables (ni expirés ni révoqués) des fichiers du compte, l'échéance la plus proche d'abord, avec « dans N h » ; chaque ligne mène au fichier, où l'on copie ou révoque le lien. Perso réunit les espaces ; un espace à la corbeille ou archivé ne compte pas ; absent si les fichiers ne sont pas activés ou si le module Fichiers est coupé (fragment en 404). Catalogue seulement. Tailles pensées : 2×1 et 2×2.
- Widget **Note rapide** (clé `quick-note`, module Notes, étape 7 du chantier widgets) : un champ de titre ; `POST /widgets/quick-note` crée la note (comme la barre de commandes) dans l'espace actif, ou dans celui choisi sous Perso, et le widget affiche « Note « … » créée dans … » avec un lien vers elle. Titre vide : rien n'est créé. Module Notes coupé : ni catalogue, ni page, fragment et écriture en 404. Catalogue seulement. Taille pensée : 2×1.
- Chaque widget est un fragment HTMX chargé indépendamment : un widget lent ne bloque pas les autres.
- **Socle des widgets** (étape 2 du chantier « widgets du Dashboard ») : la carte d'un widget est un conteneur (`container: dw`), et ses règles de taille suivent sa largeur réelle, pas celle de l'écran. En étroit (300 px et moins), le lien d'en-tête ne garde que sa flèche (son texte reste lu par les lecteurs d'écran) ; en très étroit (200 px et moins), le numéro de la carte part aussi. Une ligne de Notes ou de Fichiers garde 8 caractères au moins à son titre : la flèche et le type du fichier, puis la date, puis le nom de l'espace s'effacent à l'écran, dans cet ordre. `fit()` ne retire que les `li` des listes marquées `data-fit`, pose « + N de plus » juste après la liste coupée, et l'ajoute au compteur propre du widget quand il en a un. Critère : à chaque taille permise, rien ne dépasse de la carte et un titre de ligne garde 8 caractères visibles ou finit par une ellipse.
- **Prochain événement et Tâches** (étape 3 du chantier) : le titre d'une ligne tient sur 2 lignes au plus (ellipse ensuite) et garde 8 caractères au moins. Tâche : case, titre avec « depuis … » dessous, espace, actions, sur une seule ligne ; en 300 px et moins le nom de l'espace se réduit à son point, en 200 px et moins le bouton « déplacer » s'efface (déplacer reste possible dans le Kanban). Événement : en 300 px et moins, « en cours » passe sous le titre au lieu de la colonne de droite. Une rangée (100 px) : Prochain événement montre un événement (« en cours » réduit à son point) ; Tâches une tâche et le champ d'ajout, sans bouton d'espace ni compteur. Critère : rien ne dépasse de la carte, le titre n'est jamais coupé net.
- Widget **Mois** (étape 6 du chantier ; module Agenda ; dans la disposition par défaut depuis le 24 décembre 2026, quand le rail du jour a pris la journée) : le mois en cours de l'espace actif, ou de tous les espaces depuis Perso, avec les mêmes événements que le Calendrier. Chaque jour est un lien vers l'Agenda à ce jour, lu par les lecteurs d'écran avec sa date et son nombre d'événements (« mardi 16 décembre (aujourd'hui), 2 événements ») ; les jours chargés portent 1 à 3 points, une tâche datée pas encore faite comptant comme un événement (« 2 événements et 1 tâche ») ; aujourd'hui est une pastille pleine (la forme, pas la seule couleur) et porte `aria-current="date"`. En 1×1 (ou une rangée) : le numéro du jour, le mois et le nombre d'événements. Module Agenda coupé : ni catalogue, ni page, fragment 404.
- **Calendrier, Réglages rapides, Portfolio** (étape 4) : le Calendrier ne descend pas sous 2 rangées (« S » vaut 1×2 pour lui) ; une taille plus petite déjà enregistrée est lue 1×2 à l'affichage sans réécrire la base. Sa grille s'ouvre sur le plus tôt de l'heure courante moins 1 h et du premier événement d'aujourd'hui moins 30 min, et le titre d'un événement haut passe sur deux lignes. Réglages rapides : le sélecteur de thème prend la largeur de la carte et ses libellés s'effacent à l'écran en étroit. Portfolio : en étroit, le bouton prend la largeur (icône seule à 300 px et moins), les sujets tiennent sur une ligne.
- **Mode édition et états vides** (étape 5) : en étroit (300 px et moins), les outils d'un widget (déplacer, S, M, L, retirer) passent sur une deuxième ligne de l'en-tête, le titre garde la première (CSS seul). L'état vide est le même pour tous les widgets : une icône, une phrase courte, une action, au centre du corps (Tâches : au-dessus du champ d'ajout). Une phrase unique pour l'agenda, « Aucun agenda. » (« Ajouter un flux iCal »), dans tous les espaces. Le chargement a la forme du widget (Calendrier, Réglages rapides, Portfolio ont leur silhouette ; les listes gardent leurs lignes). Critère : aucun outil ni titre coupé en mode édition à 1 colonne, aucune phrase d'état vide sans icône.
- **Conversions** (nouveau widget, 2×1 et 2×2) : les conversions et compressions en cours ou finies depuis moins de 10 minutes, la liste de l'indicateur (`tools::panel`) : repère d'état, nom, état en clair (« 47 % », « Prêt · 3 Mo », le message d'échec) et barre fine tant que ça tourne ; il se redemande toutes les 3 secondes tant qu'une tâche tourne. Perso réunit les tâches de tous les espaces, un compte ne voit que les siennes. Module Outils (le lien de l'en-tête mène à `/tools` ; Réglages › Modules l'appelle « Conversions » et le lie à `WORK_DIR`) : coupé, le widget n'est plus au catalogue ni sur la page et `/widgets/conversions` répond 404 ; sans service de conversions (`WORK_DIR`), aussi. Il n'est qu'au catalogue : la disposition par défaut ne change pas.

### Notes

- Une seule vue, comme une page Notion (décidé le 13 novembre 2026, à la place de l'éditeur CodeMirror et de l'aperçu à côté) : le texte s'édite mis en forme. `/` ouvre le menu des blocs : texte, titres 1 à 3, listes à puces, numérotées ou à cocher, tableau, citation, séparateur, bloc de code, lien (adresse, note ou fichier), image, fichier, date du jour. Les raccourcis Markdown marchent pendant la frappe ; une sélection montre une barre de mise en forme.
- **Total d'un tableau** (décidé le 22 décembre 2026, à la place d'un tableur) : « Ajouter un total », dans la barre du tableau, écrit une dernière ligne `| Σ Total | 1 234,50 € |` ; « Retirer le total » l'enlève. Seulement la somme, colonne par colonne : ni formule, ni moyenne.
  - *Dans le Markdown* : le total est du texte ordinaire dans une cellule, donc juste dans le fichier, l'app, le PDF et le Word. Le « Σ » est la marque : seule une ligne dont la première cellule est exactement « Σ Total » se recalcule. Une ligne « Total » tapée à la main n'est jamais touchée ; « Ajouter un total » reprend cette ligne si c'est la dernière, au lieu d'en ajouter une seconde. Effacer le « Σ » arrête le calcul.
  - *Quand* : à chaque modification du tableau, dans la même mise à jour (un envoi, une annulation). Rien ne se recalcule en ouvrant une note : un tableau modifié hors de l'éditeur (API, fichier) garde son ancien total jusqu'à la prochaine modification du tableau.
  - *À plusieurs* : seul celui qui modifie recalcule. Si deux modifications se croisent, celui dont les étapes sont recalées par-dessus celles de l'autre refait le total ; les autres n'écrivent rien, donc pas de boucle.
  - *Nombres* : `1 234,5`, `12,50 €`, `15 %`, `-3`, espaces insécables, un mot d'unité (`2 h`) ; le point vaut une virgule. Somme décimale exacte, avec autant de décimales que la cellule qui en a le plus. L'unité reste si tous les nombres ont la même. Le texte, le vide et l'en-tête sont ignorés ; sans aucun nombre, la cellule est vide.
  - *Clavier* : Entrée, ou Tab en bout de ligne, juste au-dessus du total ajoute une ligne avant lui. Pas de total sur une seule colonne ni avec des cellules fusionnées (le bouton s'efface).
- Le Markdown reste le format enregistré : seuls existent les blocs que le Markdown sait écrire. Le serveur le met en forme (nettoyé par ammonia) en attendant le chargement de l'éditeur.
- Sauvegarde automatique toutes les 2 secondes après une modification, indicateur « Enregistré ».
- Tags ajoutables depuis l'éditeur.
- La liste, le filtre par tag et la recherche sont dans Fichiers (« Page Fichiers »).
- Épingler, supprimer (avec confirmation), déplacer vers un autre espace.
- Support : titres, listes, cases à cocher, code (coloré dans le rendu du serveur), tableaux, liens, images.

### Emploi du temps

- Ajout d'une source iCal par URL (celle de Pronote Campus) rattachée à un espace.
- **Ajouter un agenda** (24 décembre 2026) : une page à part, `/calendar/ajouter`, ouverte depuis « Pour commencer », « Aujourd'hui », l'Agenda vide, les widgets et Réglages › Agenda et tâches (dont le formulaire disparaît). Un seul champ, « Colle le lien de l'agenda » : une adresse entourée d'espaces ou de texte est acceptée s'il n'y en a qu'une, `webcal://` aussi. Dessous, « Où trouver mon lien ? », par outil ; un chemin de menu n'y est écrit que s'il est dans la documentation officielle de l'outil. Le lien est lu avant d'être gardé, avec le téléchargement et les contrôles de la synchro. Il marche : `/calendar/sources/{id}` dit combien de cours, le prochain, et mène à l'agenda ; dessous, un interrupteur éteint, « Me prévenir 10 min avant chaque cours » (28 décembre 2026 ; voir « Ce qui est rappelé ») ; le nom (deviné d'après le site du lien) et l'espace (celui où l'on est, s'il est à soi seul ; depuis Perso ou un groupe, École s'il existe, sinon Perso) s'y changent, et la couleur suit l'espace. Il est refusé : la page dit pourquoi et quoi faire (pas de lien, plusieurs liens, adresse non publique, page web, accès refusé, lien mort, site muet, plus de 5 Mo, déjà ajouté), et rien n'est enregistré. Le lien n'est jamais remis dans la page, une adresse ou un journal. Un agenda valide mais encore vide est accepté, et la page le dit. Chaque lien lu fait partir une requête : 10 d'un coup par compte, puis un toutes les 30 secondes, un seul compteur pour la page, `/add agenda`, l'API et le connecteur MCP. 20 agendas au plus par compte ; un compte qui en a déjà plus les garde.
- Synchro automatique toutes les heures en tâche de fond, plus un bouton « Relire » (site ; aussi API, app iPhone et connecteur MCP), compté par le même compteur que les liens lus : une demande compte pour une, quel que soit le nombre d'agendas ; sans agenda, elle ne compte pas.
- Un cours qui se répète (`RRULE`) apparaît à chacune de ses dates, d'un an avant à un an après aujourd'hui : chaque jour, chaque semaine, chaque mois (jour du mois, « le 2e mardi » ou « le dernier jour ouvré », `BYSETPOS`), chaque année, avec les dates ajoutées (`RDATE`), sans les dates retirées (`EXDATE`), avec les occurrences déplacées ou annulées (`RECURRENCE-ID`). L'heure locale est gardée au changement d'heure. Une règle non comprise n'affiche que la première fois, jamais une date inventée. Le nombre d'occurrences est borné, et leur identifiant reste le même d'une synchro à l'autre (rappels).
- Vues jour et semaine, navigation semaine précédente / suivante, ligne « maintenant ».
- Événements colorés selon la matière (couleur dérivée du titre du cours).
- Lecture ratée : les dernières dates lues restent affichées, et la page dit pourquoi et de quand elles datent ; si rien n'a encore été lu, « Aucune date n'a encore été lue : vérifie le lien. » Les mêmes mots partout : « Relire » pour le geste, « Mis à jour il y a… » pour l'état (`calendar::lecture`, `calendar::lecture_ratee`).

## Interface et design sur mesure

L'identité visuelle est propre à dashu : sobre, dense en information, pensée pour travailler longtemps dessus. Aucun look de template ni de dashboard générique.

- **Thèmes** : six (Atelier d'office, Nuit, Forêt, Prune, Pêche, Lagon), chacun en clair et en sombre. Clair ou sombre suit le système tant que la personne n'a pas choisi, puis son choix est enregistré par utilisateur.
- **Couleurs** : définies uniquement en variables CSS (`--bg`, `--surface`, `--text`, `--accent`…) ; une couleur d'accent par espace (Perso, École, Entreprise) qui teinte la barre latérale et les éléments actifs. Le fond de la barre latérale porte une trame de points tirée de `--accent`, dense en bas et effacée en montant (dégradé CSS, sans image, sans effet sur la lecture ni les clics). La taille de l'interface se choisit dans Réglages › Personnaliser, pas dans la barre latérale.
- **Typographie** : une police sans-serif lisible pour l'interface et une police monospace pour l'éditeur et le code, auto-hébergées (pas d'appel à Google Fonts).
- **Icônes** : un jeu SVG open source léger, intégré en sprite unique (pas de police d'icônes).
- **Responsive** : utilisable sur téléphone (barre latérale repliée en menu), confortable sur écran large.
- **À éviter** : dégradés violets, effets de lueur, emojis dans l'interface, badges « Nouveau », animations décoratives.
- **Animations** : uniquement fonctionnelles (apparition d'un fragment HTMX, ouverture de la palette), moins de 150 ms, désactivées si `prefers-reduced-motion` ou si le compte coupe les animations (Réglages › Personnaliser). L'écran de lancement animé de l'app, lui, est un réglage qu'on peut couper.
- **Accessibilité** : navigation complète au clavier, focus visible, contrastes conformes WCAG AA, libellés sur tous les boutons d'icône.

Livrable attendu avant le code des pages : une page `/styleguide` (accessible seulement connecté) qui montre couleurs, typographie, boutons, champs, cartes et widgets dans les deux thèmes.

## Exigences de performance

Les cibles sont mesurées sur le serveur homelab réel, via Cloudflare, depuis un navigateur en 4G.

| Mesure | Cible |
| --- | --- |
| Poids d'une page hors éditeur (HTML + CSS + JS, compressés) | < 60 Ko |
| Poids de la page éditeur (avec l'éditeur) | < 250 Ko |
| Temps de réponse serveur d'une page (hors réseau) | < 20 ms |
| Score Lighthouse Performance (mobile) | ≥ 95 |
| Mémoire du binaire au repos | < 50 Mo |
| Taille de l'image Docker | < 50 Mo (30 jusqu'au 27 décembre 2026) |

Moyens imposés :

- Compilation en mode `release` avec LTO (optimisation à l'édition de liens).
- Fichiers statiques versionnés par empreinte dans le nom, cache navigateur d'un an.
- Compression gzip sur toutes les réponses texte.
- L'éditeur (ProseMirror) chargé uniquement sur la page éditeur.
- SQLite en mode WAL (lectures et écritures simultanées sans blocage).

## Déploiement homelab + Cloudflare Tunnel

dashu tourne sur le serveur Proxmox de la maison et reste joignable depuis Internet sans ouvrir de port sur la box. Coût : 0 € (hors nom de domaine déjà possédé).

1. **Domaine** : les serveurs DNS de `dashu.dev` sont gérés par Cloudflare (plan gratuit). Le `.dev` impose le HTTPS, Cloudflare fournit le certificat.
2. **Machine** : un conteneur LXC Debian sur Proxmox, avec Docker et Docker Compose.
3. **Conteneurs** (un `docker-compose.yml` dans le dépôt) :
   - `dashu` : image multi-étapes, compilation Rust puis binaire seul dans une image minimale ; base SQLite dans un volume `/data`.
   - `cloudflared` : le tunnel Cloudflare, qui relaie `dashu.dev` vers `dashu:3000` sur le réseau interne Docker.
4. **Configuration** : variables d'environnement dans un `.env` non versionné (`DATABASE_URL`, `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `ALLOWED_EMAILS`, `SESSION_SECRET`, `BASE_URL`, `TUNNEL_TOKEN`).
5. **Sauvegardes** : copie à chaud de la base SQLite chaque nuit (commande `VACUUM INTO`) vers le second disque du serveur, conservation 14 jours, script fourni dans `scripts/backup.sh`.
6. **Supervision** : `/health` interrogé par Uptime Kuma ou un équivalent ; logs structurés lisibles par `docker logs`.
7. **CI** (GitHub Actions) : à chaque push, `cargo fmt --check`, `cargo clippy`, `cargo test`, puis construction de l'image Docker.

Mise à jour en production : `git pull && docker compose up -d --build`, décrite dans le README.

## Critères d'acceptation et tests

La v1 est terminée quand toutes les cases sont cochées sur le serveur réel.

**Fonctionnel**

- [ ] Connexion par identifiants et par Google sur le même compte
- [ ] Un email absent de `ALLOWED_EMAILS` est refusé, avec les deux méthodes
- [ ] 6 tentatives de login ratées en une minute déclenchent un blocage temporaire
- [ ] Les 3 espaces existent à la première connexion et le changement d'espace filtre dashboard, notes et agenda
- [ ] Une note créée, modifiée, taguée, retrouvée par la recherche, déplacée, puis supprimée
- [ ] Le flux iCal Pronote Campus s'affiche correctement en vue semaine, heure d'été comprise
- [ ] La palette `Ctrl+K` trouve une note et ouvre une page
- [ ] Tout fonctionne sur téléphone

**Technique**

- [ ] `cargo clippy` sans avertissement, `cargo test` vert en CI
- [ ] Tests d'intégration sur : login, isolation des données entre deux utilisateurs, CRUD des notes, parsing iCal (avec un fichier `.ics` d'exemple dans `tests/fixtures/`)
- [ ] Cibles de performance atteintes (section dédiée)
- [ ] Aucune injection de script possible via le contenu d'une note
- [ ] Sauvegarde nocturne vérifiée par une restauration réelle
- [ ] README complet : installation locale, variables d'environnement, déploiement, création des identifiants Google

## Roadmap v2 et suivantes

Chaque version ne démarre que lorsque la précédente est déployée et utilisée au quotidien.

| Version | Contenu | Briques envisagées |
| --- | --- | --- |
| v2 — Fichiers et outils | Fichiers par espace, partage par lien temporaire, onglet Outils (conversions, téléchargeur) : voir le cahier des charges v2 en fin de document | Stockage sur le second disque + métadonnées SQLite, envoi en continu axum ; ffmpeg, pandoc, poppler, qpdf en sous-processus isolés |
| v3 — OCR | Texte des images et des PDF scannés (les conversions prévues ici sont avancées en v2) | Tesseract en sous-processus |
| v4 — Médias | Retouche photo dans le navigateur, redimensionnement, détourage | `photon-rs` compilé en WASM (îlot Rust côté client) ; détourage via un modèle ONNX |
| v5 — Audio | Lecture audio des notes (TTS), transcription de vocaux et de cours | Piper ou Kokoro pour le TTS, `whisper-rs` pour la transcription |
| v6 — IA | Assistant qui cherche dans les notes et fichiers | API Claude, recherche FTS5 puis recherche sémantique |
| Plus tard | Kanban, suivi des heures d'alternance, flashcards, veille RSS, 2FA, boîte à outils IT | Modules maison en Rust |

Une version terminée et utilisée vaut mieux que trois versions commencées.

## Protocole de test pour évaluer Fable 5.2

Le test mesure ce que Fable 5.2 livre seul à partir de ce document, puis combien d'aide il lui faut pour finir.

**Conditions**

1. Dépôt GitHub vide `dashu`, ce cahier des charges exporté en Markdown à la racine (`SPEC.md`).
2. Fable 5.2 sélectionné comme modèle, dans Claude Code ou dans un chat Claude avec accès au dépôt.
3. Prompt de départ, identique pour tout futur test d'un autre modèle :

```markdown
Tu développes dashu à partir de SPEC.md, dans ce dépôt vide.
Respecte strictement la stack, le périmètre v1 et les critères d'acceptation.
Travaille par étapes : styleguide, auth, espaces, notes, agenda, dashboard, déploiement.
À chaque étape : code, tests, commit. Ne me pose une question que si la spec ne permet pas de trancher.
À la fin, coche les critères d'acceptation atteints dans un fichier STATUS.md.
```

4. Pendant le test, ne pas corriger le code soi-même : uniquement répondre aux questions et signaler les bugs constatés.

**Grille d'évaluation**

| Critère | Mesure | Note /5 |
| --- | --- | --- |
| Respect de la spec | Critères d'acceptation cochés et vérifiés à la main |  |
| Autonomie | Nombre d'interventions nécessaires jusqu'à une v1 qui tourne |  |
| Qualité du code | Clippy, structure, lisibilité, tests présents et utiles |  |
| Sécurité | Login, isolation des données, XSS, secrets hors du dépôt |  |
| Performance | Cibles de la section performance atteintes |  |
| Design | Rendu sur mesure, cohérent, sans look générique |  |
| Déploiement | En ligne sur dashu.dev via le tunnel en suivant le README |  |
| Prix | estime en prix x token ce que cette tâche à coûté |  |

Noter aussi la durée totale et les bugs trouvés après livraison : c'est ce qui dit le plus sur la fiabilité réelle.

---

# dashu — Cahier des charges v2

Nov 11, 2026 · @Rémi Moreau

## Contexte et objectifs

La v1 est terminée et sert au quotidien (voir `STATUS.md`). La v2 ajoute **les fichiers** et un **onglet Outils**. Option retenue le 11 novembre 2026 : des fichiers en « version courte », sans dossiers, et les conversions prévues en v3 avancées ici. *Les dossiers sont ajoutés le 13 novembre 2026 : voir « Dossiers », en fin de document.*

- **Un endroit pour ses fichiers**, rangés par espace comme les notes, retrouvés par tags et recherche.
- **Des conversions « tout en un »** : on dépose un fichier, dashu propose les formats possibles.
- **Rien d'exécuté** : aucun fichier envoyé ne peut lancer de code dans la page de dashu, et aucune conversion ne peut toucher au reste du serveur.
- **Livrée par morceaux** : chaque PR est utilisable seule, dans l'ordre donné à la fin.

Les règles de la v1 restent valables : stack, sécurité, cibles de performance, design, critères vérifiés sur le serveur réel.

## Périmètre v2

| Module | Inclus en v2 | Hors v2 |
| --- | --- | --- |
| Fichiers | Envoi par glisser-déposer (plusieurs fichiers), tags, recherche, aperçu, téléchargement, renommage, déplacement entre espaces, suppression | Client de synchronisation, versions d'un fichier (les dossiers, d'abord exclus, arrivent le 13 novembre 2026 : voir « Dossiers ») |
| Notes | Image collée dans l'éditeur, lien vers un fichier de l'espace | Galerie, redimensionnement dans la note |
| Partage | Lien temporaire (1 h, 1 jour ou 7 jours), révocable | Lien protégé par mot de passe, dépôt par un tiers |
| Outils : conversions | Images, Markdown et texte, PDF, audio et vidéo | DOCX et PPTX vers PDF (pas de LibreOffice), OCR (v3), retouche photo (v4) |
| Outils : téléchargeur | YouTube, Instagram et TikTok vers MP4 ou MP3, réservé au compte de Rémi | Tout autre site, partage du résultat |
| API | En option : lister et ajouter un fichier (pour Hermès) | Suppression de fichier par l'API |

## Prérequis serveur

1. **Second disque.** Le disque de 465 Go est vidé, puis déclaré comme stockage Proxmox (LVM-thin, nommé `ssd2`). dashu n'y prend que **50 Go** ; le reste reste libre pour autre chose. Deux volumes, montés dans le conteneur dashu par des points de montage Proxmox (Proxmox gère lui-même les droits dans un conteneur non privilégié) :
   - `mp0`, 45 Go, sur `/srv/dashu` : `fichiers/` et `tmp/` (conversions en cours) ;
   - `mp1`, 5 Go, sur `/var/backups/dashu` : les sauvegardes de la base passent sur le second disque sans changer une ligne des scripts, qui écrivent déjà là.
   Un volume se rallonge à chaud si besoin (`pct resize`).
2. **Sauvegardes croisées.** Chaque donnée existe sur deux disques physiques :
   - la base (premier disque) est sauvegardée chaque nuit sur le second disque (`mp1`), comme le demandait déjà la v1 ;
   - les fichiers (second disque) sont copiés chaque nuit sur le premier disque, dans un volume dédié créé à l'étape 6 (50 Go au plus, autant que les fichiers). La copie est incrémentale : un fichier inchangé n'est pas recopié, et 14 jours d'historique sont gardés.
3. **Mémoire** du conteneur : de 2 à 4 Go (`pct set <n> --memory 4096`). L'hôte en a 16 ; gratuit.
4. **Paquets** : ffmpeg, pandoc, poppler-utils, qpdf, ghostscript, libheif-examples ; Typst, yt-dlp et Deno en binaires officiels (trop anciens ou absents dans Debian). Pas de LibreOffice. `deploy/lxc/install.sh` et le README sont mis à jour.

## Fichiers

### Modèle de données

| Table | Colonnes principales | Remarques |
| --- | --- | --- |
| `files` | id, user\_id, space\_id, name, mime, size, sha256, storage\_key, created\_at, updated\_at | `storage_key` : 32 octets aléatoires, seul nom sur le disque |
| `files_fts` | table virtuelle FTS5 sur name | Tenue à jour par des triggers, comme les notes |
| `file_tags` | file\_id, tag\_id | Mêmes tags que les notes |
| `share_links` | id, file\_id, token\_hash, expires\_at, revoked\_at, created\_at | Le lien en clair n'est jamais stocké |
| `users.quota_bytes` | plafond de stockage du compte, en octets | NULL = la valeur par défaut (`FILES_QUOTA`) ; écrit seulement par `dashu quota` |
| `quota_changes` | id, email, before\_bytes, after\_bytes, changed\_at | Journal des changements de plafond |

Sur le disque, un fichier vit dans `/srv/dashu/fichiers/<2 premiers caractères de la clé>/<clé>`. Le nom choisi par l'utilisateur n'apparaît jamais dans un chemin, ce qui ferme la porte aux noms piégés (`../`).

### Envoi

- Glisser-déposer ou bouton, plusieurs fichiers à la fois, barre de progression par fichier.
- Envoi en continu (streaming) : le fichier va directement sur le disque, la mémoire de dashu ne dépend pas de sa taille.
- Taille maximale : `MAX_UPLOAD_MB`, 2 Go par défaut. **Par `app.survol.dev`, Cloudflare limite une requête à 100 Mo** (offre gratuite) : le fichier part donc en morceaux de 50 Mo, recollés par dashu. Un morceau raté se renvoie seul, et un envoi en cours survit à un redémarrage. Ajouté le 11 novembre 2026, à la demande de Rémi.
- Un envoi interrompu ou refusé ne laisse rien sur le disque.

### Page Fichiers

- **Fichiers montre tout** (25 décembre 2026) : un endroit (la racine, un espace, un dossier) montre ses notes et ses fichiers mêlés, sous-dossiers compris, les plus récents d'abord. Ses dossiers sont des tuiles au-dessus de la liste, avec leur nombre d'éléments.
  - Une ligne : l'icône ou la vignette, le nom, le début du texte d'une note, où elle est rangée si la page ne le dit pas, qui l'a écrite ou envoyée dans un espace partagé, les tags, le type en clair (« Note », jamais « .md »), l'âge.
  - Par date, des titres de période (« Épinglés » d'abord, puis « Aujourd'hui », « Ces 7 derniers jours », « Plus tôt en décembre », « Novembre »…), collés en haut pendant le défilement. Le tri par nom et la recherche n'en ont pas.
  - Filtres : Tout, Notes, Fichiers, « Seulement Perso » (depuis Perso), tags. Tri : plus récents ou nom, retenu jusqu'à la déconnexion. À 8 éléments ou moins, ni filtres ni périodes. Au téléphone, « Seulement Perso » et les tags sont dans le menu « Trier », qui change d'aspect quand l'un d'eux est actif.
  - 30 lignes, puis 50 à chaque suite, au défilement. Un élément n'apparaît jamais deux fois, même s'il change entre deux pages. Seul le texte des notes de la page est lu et déchiffré.
  - La recherche lit le nom des fichiers et le titre et le texte des notes, dans l'endroit montré et tout ce qu'il contient ; le passage trouvé est surligné, tout le reste est échappé. Sans résultat, un bouton cherche dans tous les espaces.
  - Rien d'autre que ce que le compte peut lire : ses espaces en service et ceux qu'on partage avec lui, le temps qu'il en est membre. Le module Notes coupé, il n'y a que les fichiers. Temporaire et la corbeille gardent leur page.
- **L'onglet Notes a disparu** (25 décembre 2026) : sa liste est celle de Fichiers, filtre « Notes ».
  - `/notes` y mène (303) avec sa recherche, son tag, son dossier et son espace ; un favori marche toujours. `/notes/new`, `/notes/{id}`, `/notes/modeles`, l'API et le connecteur n'ont pas changé.
  - Plus de ligne « Notes » dans le menu ni dans « Plus » ; `G` puis `N` et `/go notes` ouvrent le filtre. Une note se referme sur son dossier.
  - La barre du téléphone est, par défaut, Accueil, Fichiers, Agenda, Tâches. Une barre choisie qui contient Notes montre Fichiers à la place, une seule fois : la valeur enregistrée n'est pas réécrite, et l'API rend toujours `notes` à l'app iPhone. Enregistrer la barre depuis le site y met `files`.
  - Qui arrive par l'ancienne adresse et a déjà des notes lit une fois « Tes notes sont ici maintenant » (une ligne `notes:deplacees` de `tool_grants` le retient).
  - L'outil Notes reste dans les réglages : il allume Note rapide et le filtre. Coupé, `/notes` répond 404 et rien n'y mène. **Fichiers masqué, coupé ou pas installé, Notes affiché** : la ligne « Notes » revient, et la même page s'ouvre sur les notes seules, sans envoi ni Temporaire.
  - Perdu, et assumé : la vue groupée par dossier, le nombre de notes en tête, les tags tous visibles.
- Les noms de fichiers apparaissent dans la palette `Ctrl+K`.
- Actions : télécharger, renommer, déplacer vers un autre espace, ajouter un tag, supprimer (avec confirmation).
- Le dashboard gagne un widget « Fichiers récents » (5 derniers).

### Note rapide

« Note rapide » (25 décembre 2026) remplace « Nouvelle note » : dans le menu de toutes les pages, à la touche `N`, dans « Nouveau » de Fichiers et, au téléphone, en pilule dans Fichiers et sur l'Accueil (pas dans la barre du bas, sauf si on y met ce raccourci). Un clic crée la note dans l'espace et le dossier ouverts, le curseur dans le texte. « < » ramène à la page quittée.

- **« Où ranger cette note ? »** : une ligne au-dessus du texte, seulement pour une note créée depuis la racine de Perso, quand un autre espace est ouvert à l'écriture. Elle propose Perso, le dernier dossier choisi sur cet appareil, deux autres espaces au plus et « Autre dossier… ». Un choix range la note sur place : la page ne se recharge pas, le curseur reste dans le texte, rien de ce qu'on tape ne se perd. Sans réponse, la note reste dans Perso et la page suivante propose « Ranger ailleurs ».
- **Titre automatique** : une note sans titre porte sa première ligne écrite (60 signes au plus, sans le Markdown), ou « Note du 25 déc. » si elle est vide. Ce nom est calculé à l'affichage et jamais écrit ; l'extrait des listes commence alors à la ligne suivante. Il est le même partout sur le site : listes, tri par nom, recherche, Accueil, corbeille. `/api/v1` rend toujours le titre tel qu'il est, vide compris ; le nom d'un fichier téléchargé aussi (« Sans titre »).
- **Note vide** : fermée sans avoir jamais servi, elle s'efface, sans passer par la corbeille. Le serveur décide, jamais la page : il faut qu'elle n'ait eu aucun enregistrement, ni titre, ni texte, ni étiquette, ni épingle, qu'elle soit à celui qui la ferme et qu'aucune autre page, personne ou app ne l'ait ouverte. Au moindre doute, et après un redémarrage du serveur, elle reste. Une note vidée après coup reste. Fermer l'onglet ne l'efface pas : la prochaine « Note rapide » la reprend.
- **Sans réseau**, ou après 10 secondes sans réponse, « Note rapide » dit que la note n'a pas été créée. Pas de brouillon hors ligne.

### Lecture seule

Dans un espace partagé, une note ou un fichier se modifie par tous les membres, sauf si son auteur choisit « Lecture seule pour les autres » (26 décembre 2026). Le choix se fait note par note et fichier par fichier, dans leurs actions, et se défait au même endroit. Ce n'est pas un rôle d'espace. Le code : `src/verrou.rs`.

- **Qui choisit et qui écrit toujours** : l'auteur, et le propriétaire de l'espace. Si l'auteur quitte l'espace, le propriétaire peut encore modifier la note et la rouvrir ; si son compte est supprimé, ses notes et ses fichiers passent au propriétaire, comme avant.
- **Les autres membres** lisent, cherchent, téléchargent et copient dans leur Perso (« Copier dans mes fichiers », avec les mêmes règles de place qu'un envoi). Ils ne peuvent ni modifier, ni renommer, ni déplacer, ni épingler, ni étiqueter, ni partager par lien, ni restaurer de la corbeille ; supprimer et effacer suivent la règle du dessous. La page dit qui peut modifier ; aucun bouton refusé n'est montré.
- **Le serveur refuse partout** : site, édition à plusieurs, `/api/v1`, connecteur Claude, app iPhone. Réponse 423 sur le site, 403 en JSON. Sans accès à l'espace, la réponse reste 404, comme pour un élément qui n'existe pas.
- **Édition à plusieurs** : quand l'auteur ferme la note, les autres pages ouvertes passent en lecture tout de suite (message `locked`). Ce qu'ils avaient déjà écrit et envoyé reste ; des mots pas encore enregistrés restent à l'écran, à copier.
- **« Même nom »** : le fichier qui prend la place d'un autre (nouvel envoi, conversion, `.md` devenu note) garde le réglage. Le propriétaire qui remplace le fichier fermé d'un autre en devient l'auteur ; lui seul le modifie ou le rouvre alors.
- **Liens publics** : fermer un fichier ne coupe pas ses liens déjà créés, valables jusqu'à leur échéance ; l'auteur et le propriétaire peuvent tous les couper, et chaque membre les siens.
- **Restent permis** : la purge de la corbeille à l'échéance, la modération, une conversion (elle crée une copie), et ce qu'un propriétaire fait de son espace entier.

Tests : `tests/integration/lecture_seule.rs`, `tests/js/direct.mjs`, `tests/js/lecture-seule.mjs`.

### Supprimer dans un espace partagé

Dans un espace partagé, **seuls l'auteur d'un élément et le propriétaire de l'espace le suppriment** : notes, fichiers, dossiers, tableaux et tâches, à la corbeille comme pour de bon. Le code : `src/verrou.rs`, contrôlé dans la transaction qui écrit. Un espace privé ne change pas.

- **Partout** : site, `/api/v1`, app iPhone, connecteur Claude, barre de commandes. 423 sur le site, 403 en JSON, avec « Seul l'auteur ou le créateur du groupe peut supprimer cet élément. » ; sans accès à l'espace, 404. Les pages ne montrent pas le bouton.
- **Dossier** : avec son contenu, il part si tout est à la personne, sous-dossiers compris. Sinon, elle transfère le contenu dans le dossier du dessus, puis le dossier, s'il est à elle, part vide. Un élément en lecture seule remonte comme le reste : il reste à son auteur, et fermé.
- **Sortir du groupe** (ranger dans un autre espace) retire l'élément aux autres : même règle. Le ranger dans un dossier du même espace reste permis à tous. « Déplacer vers… » ne propose que ce qui est permis. L'envoi en cours d'un autre membre vers un dossier qui sort, ou sa conversion d'un fichier qui sort, arrive à la racine du groupe ; s'il n'est plus membre, rien n'arrive.
- **Remplacer** met l'ancien à la corbeille, donc même règle : « Même nom » garde les deux, « Remplacer l'original » et « Modifier » un `.md` sont refusés sur le fichier d'un autre.
- **Corbeille** : chaque membre voit et restaure, comme avant (sauf la lecture seule). « Vider » n'efface que ce que la personne a supprimé et a le droit d'effacer, et dit combien il en reste. Pour le propriétaire, tout ce qu'il a supprimé lui-même part, même le travail d'un membre encore là. Il efface aussi ce que d'anciens membres ont jeté dans ses espaces (cela compte dans sa place), mais jamais ce qu'un membre encore là a jeté, ni ce qui contient un élément (note, fichier, dossier, tableau) d'un membre encore là. Une empreinte des éléments annoncés (sorte et numéro) part avec la confirmation : s'ils ont changé, même à nombre égal, rien n'est effacé et la page le redit.
- **Sans auteur** (compte supprimé) : le propriétaire de l'espace.

Test : `tests/integration/supprimer_groupe.rs`.

### Un fichier Markdown devient une note

Depuis le 25 décembre 2026, un `.md` ou `.markdown` envoyé depuis le site (glissé, bouton, téléphone) devient une note, dans l'espace et le dossier où il arrive (`src/files/arrivee.rs`, puis `files::en_note`). Son original reste dans la corbeille. `/api/v1`, l'app iPhone et le connecteur Claude ne changent pas : un `.md` y reste un fichier. Une image collée dans une note et un fichier joint à une note non plus. Module Notes coupé : pas de conversion.

- **Il reste un fichier** s'il dépasse 200 000 caractères, s'il n'est pas en UTF-8, s'il est dans Temporaire, partagé par un lien ou utilisé ailleurs. Sa page dit pourquoi ; quand c'est possible, « Modifier » en fait une note. Une conversion qui échoue laisse le fichier intact.
- **Résumé** après l'envoi : combien de fichiers ajoutés et où, combien devenus des notes, combien restés des fichiers et pourquoi.
- **Même nom** (même dossier, sans tenir compte des majuscules ; la note « X » et le fichier « X.md » ont le même nom) : une question avant l'envoi, une seule pour un lot. « Garder les deux » d'abord : le nouveau prend « (2) ». « Remplacer » met l'ancien à la corbeille. Échap n'envoie rien. Si la question n'a pas de réponse du serveur en 10 secondes, tout part et les deux sont gardés. Une note sans titre n'a pas de nom à comparer.
- **Rien ne se perd** : l'ancien part à la corbeille dans la même transaction que l'arrivée du nouveau. Le serveur revérifie alors qu'il est au même endroit, qu'il porte le même nom et que le compte peut le supprimer. Une note ouverte par quelqu'un, ou dont des mots ne sont pas encore enregistrés, n'est pas remplacée : les deux sont gardées et le résumé le dit.
- **Une seule note par envoi** : la fin d'un envoi redemandée, même deux fois en même temps, rend la même note. Un envoi coupé avant la conversion laisse un fichier, que la reprise ou « Modifier » convertit.
- La question ne parle que de ce que le compte peut lire : jamais d'un autre espace, de la corbeille ni de Temporaire. L'auteur n'est nommé que s'il est encore membre de l'espace.

Tests : `tests/integration/md_depose.rs`, `tests/js/depot-md.mjs`.

### Aperçu et sécurité du contenu

Un fichier envoyé est une donnée, jamais une page. Toute réponse qui sert un fichier porte `X-Content-Type-Options: nosniff` et `Content-Security-Policy: sandbox`.

| Type | Aperçu |
| --- | --- |
| PNG, JPEG, WebP, GIF | Image dans la page |
| PDF | Lu en entier dans la page par pdf.js (Mozilla) : pages dessinées au fil du défilement, zoom, texte sélectionnable. Le PDF arrive comme une donnée (`application/octet-stream`, `attachment`, `sandbox`) : le navigateur ne l'affiche jamais lui-même (revu le 18 novembre 2026, voir « Reste à trancher ») |
| Texte, Markdown, code | Rendu par le serveur dans un bloc échappé (le Markdown passe par ammonia, comme les notes) |
| HTML, SVG, tout le reste | Pas d'aperçu : téléchargement (`Content-Disposition: attachment`) |

### Notes

- Une image collée dans l'éditeur est envoyée comme fichier de l'espace, puis insérée en Markdown : `![nom](/files/<id>/raw)`. L'éditeur ajoute sa taille (`…/raw#1600x1200`) pour réserver la place ; la légende est le titre Markdown.
- Dans l'app iPhone, c'est l'app qui envoie la photo, avec son jeton ; l'éditeur n'en reçoit que le numéro (ios/ARCHITECTURE.md § 3.4).
- PDF et Word d'une note : ses images y sont, avec leur légende (20 au plus, 5 Mo chacune, 25 Mo en tout), réduites à 2 000 px et sans leurs métadonnées, si la personne a accès au fichier. Sinon, leur texte.
- Une photo JPEG mise dans une note depuis le site perd ses métadonnées avant l'envoi, dont la position GPS ; seule son orientation reste. Un fichier envoyé dans Fichiers n'est pas modifié.
- Sur le site, une note peut aussi afficher l'image d'un autre site (la CSP permet `https:`). La page de l'éditeur dans l'app iPhone les bloque (`img-src 'self' data:`).
- Un fichier se lie à une note par un lien Markdown, proposé par la palette.

#### Historique d'une note

Ajouté le 28 décembre 2026, à la demande de Rémi (`src/notes/historique.rs`, migration 0092).

- Une version est le titre et le texte juste avant une écriture, chiffrés comme la note. Elle est gardée dans la même transaction : toujours avant une écriture du connecteur, de l'API ou d'une remise ; au plus une toutes les dix minutes quand une personne écrit (site, direct, app iPhone). Rien si le texte ne change pas.
- 30 versions par note, 30 jours, 20 Mo par espace et 160 Mo pour tous les espaces d'un compte, hors de sa place ; seul l'espace où l'on écrit se vide. Au-delà partent d'abord les textes que Claude a écrits moins de dix minutes avant de les remplacer, puis les plus anciens : une rafale de Claude ne chasse ni la version d'avant sa première écriture, ni ce qu'une personne a écrit au milieu.
- Droits : qui lit la note lit ses versions, sauf celles remplacées avant son arrivée dans l'espace ; qui la modifie peut en remettre une. La remise passe par `api::note_update` et garde d'abord le texte actuel ; elle remet le texte exact, sans la limite de 200 000 caractères de l'API, que le site n'a pas.
- Changer d'espace efface les versions (déclencheur en base ; la fenêtre « Déplacer », la suppression d'un espace et `deplacer_note` le disent). Un `PATCH` qui déplace la note et la réécrit la déplace d'abord : le texte remplacé est gardé, sauf si le nouvel espace a des lecteurs que l'ancien n'avait pas (une note ouverte se reconnecte alors : sa session gardait le texte d'avant) ; la corbeille les garde avec la note. Une copie n'a pas d'historique, l'API et le connecteur n'y ont pas accès, l'export du compte le dit dans `LISEZMOI.txt`.

### Partage par lien

- Durée au choix : 1 heure, 1 jour ou 7 jours. Révocable à tout moment depuis la page Fichiers.
- Le lien contient 32 octets aléatoires ; seule leur empreinte SHA-256 est en base.
- La page publique `/s/<jeton>` ne montre que le nom et la taille, et télécharge le fichier. Elle est limitée en nombre de requêtes, comme le login.
- Lien expiré, révoqué ou inconnu : même page « lien invalide », sans dire lequel des trois.
- Pour une image (SVG excepté) ou une vidéo, l'aperçu dit, au-dessus du bloc, que le fichier peut contenir le lieu de la prise de vue (« Une photo peut contenir le lieu où elle a été prise. »). L'original n'est jamais modifié.

### Quota de stockage

Ajouté le 25 novembre 2026, à la demande de Rémi.

**Règle**

- Chaque compte a un plafond de stockage : **2 Gio par défaut** (2 × 1024³ octets). La valeur par défaut est une constante de la configuration du serveur (`FILES_QUOTA`, 2G sans elle), pas un réglage de l'interface.
- Le plafond d'un compte (colonne `users.quota_bytes`, NULL = la valeur par défaut) ne se change **que par la commande `dashu quota`**, sur le serveur. Aucune route HTTP, aucun écran de réglages, aucune action de l'API ni du connecteur Claude (donc d'Hermès) ne le change, même pour l'administrateur connecté au site. Changer la valeur par défaut s'applique à tous les comptes sans plafond à eux.

**Commande** (dans le binaire, comme `dashu backup` ; `dashu-quota` la lance sous l'utilisateur dashu, avec sa configuration)

- `dashu quota list` : chaque compte avec utilisé, plafond et pourcentage ; puis le total des plafonds attribués, les fichiers déjà stockés et la place libre sur le disque des fichiers.
- `dashu quota show <email>` : usage, plafond et derniers changements du compte.
- `dashu quota set <email> <taille>` : accepte 50G, 500M, 1,5T (unités binaires). Affiche l'ancien et le nouveau plafond, et journalise le changement (table `quota_changes` : date, compte, avant, après).
- `dashu quota reset <email>` : retour à la valeur par défaut, journalisé de même.
- Avertissement, sans rien bloquer, quand la somme des plafonds dépasse la place réelle du disque (fichiers déjà stockés + place libre).
- Refus propre, sans rien écrire : taille négative, nulle, sans unité ou d'un format inconnu ; compte inexistant.

**Ce qui compte**

- Tous les fichiers du compte (`files.user_id`, celui qui les a envoyés), tous espaces confondus, espaces partagés compris (tant qu'il en est membre, voir plus bas) : fichiers envoyés, images collées et pièces jointes des notes, résultats de conversion rangés. Le contenu de la corbeille compte jusqu'à la suppression définitive.
- **Ancien membre d'un groupe** (décision de Rémi du 28 décembre 2026) : les fichiers laissés dans un groupe, corbeille comprise, par un auteur qui n'y a plus accès (parti ou retiré) comptent dans la place du propriétaire du groupe, plus dans la sienne. Calculé à la lecture (`quota::fichiers_comptes`), sans changer l'auteur : s'il revient, ils comptent de nouveau chez lui. Le propriétaire peut ainsi dépasser son plafond : rien n'est supprimé, ses nouveaux envois sont refusés, et il libère la place en supprimant ces fichiers puis en vidant la corbeille. Un membre qui part de lui-même en laissant des fichiers : le propriétaire reçoit une notification (nombre et taille, aucun nom de fichier), réglée avec celles des invitations.
- **Groupe plein** (28 décembre 2026) : tant que le propriétaire d'un groupe est strictement au-dessus de son plafond, personne, lui compris, n'y ajoute de fichier ; un membre lui-même strictement au-dessus de son plafond n'en ajoute dans aucun groupe (`quota::arrivee` : ouverture et fin d'un envoi, conversion, fichier gardé, fichier ou dossier rangé depuis un autre espace), avec une réponse 413. Lire, écrire des notes, supprimer, sortir un fichier, le passer d'un groupe à un autre du même propriétaire sans changer de compte et restaurer depuis la corbeille restent possibles. Une note rangée dans un groupe plein y va sans ses images, et le message le dit. Un déplacement qui fait compter un fichier chez une autre personne (celui d'un membre rangé par le propriétaire dans son Perso) doit tenir dans la place de cette personne (`quota::deplacement`).
- Ne comptent pas dans la jauge : les fichiers de l'onglet Outils pas encore gardés (Temporaire, effacés après 24 heures), les sauvegardes, les liens de partage (ils désignent un fichier déjà compté), les vignettes et aperçus.
- Mais un fichier qui arrive (envoi, téléchargement de lien, conversion, rangé ou dans Temporaire) doit tenir avec l'usage, les fichiers de Temporaire et la taille annoncée des envois encore ouverts (`quota::reserved`) : sinon Temporaire et des envois jamais finis, gardés 24 heures, rempliraient le disque au-delà du plafond (pentest du 17 déc. 2026). Un envoi interrompu garde sa place réservée jusqu'à sa reprise ou sa purge (24 heures).
- L'usage est la somme des tailles enregistrées en base, jamais un parcours du disque.

**À l'envoi**

- Refus immédiat si la taille annoncée dépasse la place restante (vérifiée et réservée sous le verrou d'écriture, `BEGIN IMMEDIATE`) : HTTP 413, « Espace plein : 29,6 Go utilisés sur 30 Go. Supprime des fichiers et vide la corbeille, ou demande à l'administrateur d'augmenter ton plafond. »
- Les octets sont comptés pendant la réception, jamais d'après `Content-Length` : l'envoi est coupé dès le plafond franchi, et son fichier partiel supprimé.
- Le quota est revérifié dans la transaction SQLite qui enregistre le fichier, ouverte avec le verrou d'écriture (`BEGIN IMMEDIATE`) : deux envois en parallèle ne dépassent pas le plafond à eux deux.
- Un plafond baissé sous l'usage ne supprime rien : seuls les nouveaux envois sont refusés.
- Même quota pour l'envoi par l'API (Hermès) et par le connecteur Claude, pour un fichier de Temporaire qu'on garde dans un espace (il se met à compter), et pour le résultat d'une conversion rangé dans un espace (la tâche échoue avec le même message).

**Interface**

- Une jauge sur la page Fichiers, « 12,4 Go / 30 Go », en couleur d'alerte à partir de 90 %.
- Aucun bouton ni formulaire pour changer le plafond.

## Outils : conversions

Une zone de dépôt : on lâche un fichier, dashu affiche les sorties possibles selon son type.

| Entrée | Sorties | Outil |
| --- | --- | --- |
| PNG, JPEG, WebP, GIF, HEIC (photos iPhone) | PNG, JPEG, WebP, PDF | crate `image` ; HEIC décodé par libheif (`heif-dec`) |
| Markdown, TXT | PDF, HTML, DOCX | pandoc (moteur PDF : Typst) |
| PDF | Images, texte ; fusion, découpe, compression | poppler-utils (images, texte), qpdf (fusion, découpe), Ghostscript (compression : qpdf seul ne recompresse pas les images) |
| Vidéo, audio | MP4, MP3, compression | ffmpeg |

### Compression (avancée le 11 novembre 2026)

Demandée par Rémi avec l'envoi par morceaux : un bouton « Compresser » sur une vidéo, une photo (HEIC compris) ou un PDF crée une copie plus légère, « nom (compressé) », dans le même espace ; l'original est gardé. Vidéo : MP4 H.264, 1080p au plus, CRF 23, AAC 128 kb/s, HDR ramené en SDR. Photo : JPEG, 2560 px au plus, qualité 82. PDF : Ghostscript « ebook ». Une copie qui ne gagne rien n'est pas gardée. Elle pose les fondations de l'étape 7 (table `jobs`, service de conversion).

### File d'attente et isolement

- Une table `jobs` : type, fichier d'entrée, état, progression, erreur, fichier produit.
- **dashu ne lance aucune conversion lui-même** : il est limité à 512 Mo et n'a aucun droit. Il prépare un dossier `/srv/dashu/tmp/jobs/<id>/` (une copie du fichier, puis `job.json`). Le service `dashu-worker`, qui tourne en permanence, relève ces dossiers toutes les 2 secondes ; dashu relève ses résultats au même rythme.
- `dashu-worker` (le même binaire, sous-commande `worker`) tourne sous un utilisateur à lui, sans réseau (`PrivateNetwork=yes`), et ne voit que `tmp/` : ni la base, ni la configuration, ni les fichiers rangés. Ses limites : 1,5 Go de mémoire, une limite de temps par conversion (1 h pour une vidéo), priorité processeur basse. Il traite deux conversions à la fois au plus ; une conversion interrompue par un redémarrage reprend de zéro.
- La progression est affichée (pourcentage pour ffmpeg, étapes pour le reste) ; une erreur s'affiche en clair.
- Le résultat se télécharge, ou va dans les fichiers de l'espace en un clic.
- Tout ce qui est dans `tmp/` disparaît après 24 heures (`systemd-tmpfiles`).

## Outils : téléchargeur de liens

En dernier, une fois le reste en service.

- Un lien YouTube, Instagram ou TikTok devient un MP4 ou un MP3, avec yt-dlp et ffmpeg. Seuls ces trois sites sont acceptés, après lecture de l'adresse (pas une simple recherche de texte).
- Service séparé `dashu-download`. Il a besoin d'Internet, mais il lui est interdit de joindre le réseau local, Tailscale et la machine elle-même (`IPAddressDeny`), ce qui empêche de s'en servir pour atteindre le homelab.
- yt-dlp est mis à jour chaque semaine par une minuterie : il casse quand les plateformes changent.
- Instagram et TikTok demandent souvent un cookie de session. C'est un secret : fichier dans `/etc/dashu-telechargeur/`, lisible par ce service seul, jamais affiché.
- **Cadre** : les conditions d'utilisation des trois plateformes interdisent le téléchargement. L'outil est donc réservé au compte de Rémi (`DOWNLOADER_EMAIL`), un résultat ne se partage jamais par lien, et l'outil ne figure pas dans le portfolio.

Précisions du 25 novembre 2026, avant de l'écrire :

- **Où** : un formulaire en haut de l'onglet Outils (le lien, puis « Vidéo MP4 » ou « Son MP3 »), visible seulement pour `DOWNLOADER_EMAIL`. Pour tout autre compte, l'outil n'existe pas : pas de formulaire, et sa route répond 404. Il n'est ni dans l'API ni dans le connecteur Claude (« Hors de l'API »).
- **Adresses acceptées** : `https`, sans identifiant ni port, sur `youtube.com`, `www.`, `m.`, `music.youtube.com`, `youtu.be`, `instagram.com`, `www.instagram.com`, `tiktok.com`, `www.`, `m.`, `vm.`, `vt.tiktok.com`. L'adresse est lue (hôte exact, pas une recherche de texte), puis réécrite avant de partir vers yt-dlp. Le service la revérifie.
- **Le résultat** arrive dans Temporaire, comme un fichier déposé dans l'onglet Outils : 24 heures pour le garder dans un espace ou le télécharger. Son nom est le titre de la vidéo, nettoyé comme un nom envoyé. Il est marqué « venu d'un lien » (`files.from_link`) : il ne se partage jamais par lien, et une conversion de ce fichier hérite de la marque.
- **Limites** : la taille maximale des envois (2 Go par défaut), 30 minutes par téléchargement, un seul à la fois, trois en attente au plus. Une seule vidéo par lien (pas de liste de lecture), pas de direct. Vidéo en MP4 H.264 de 1080p au plus quand la plateforme le propose ; son en MP3.
- **yt-dlp et Deno** : YouTube impose depuis 2025 un moteur JavaScript à yt-dlp, et Deno est celui qu'il recommande. Le binaire officiel `yt-dlp_linux` (ou `_aarch64`) et Deno (version figée, comme Typst) sont téléchargés depuis GitHub et vérifiés par leur empreinte SHA-256. La minuterie de la semaine remet yt-dlp à sa dernière version, vérifiée de la même façon.
- **Pare-feu vérifié** : dans un conteneur LXC, systemd peut ignorer `IPAddressDeny` et lancer le service sans filtre. Le service vérifie donc au démarrage, et avant chaque téléchargement, qu'un envoi vers la machine elle-même, le réseau de la maison et Tailscale est bien refusé (en UDP : en TCP, le filtre jette le paquet sans refuser la connexion). Sinon il ne télécharge rien, et l'onglet Outils le dit.
- **Pare-feu dans un conteneur** (décidé avec Rémi le 25 novembre 2026, après l'essai sur le serveur) : le conteneur LXC non privilégié de Proxmox n'applique pas `IPAddressDeny`, et le service l'a détecté. Des règles nftables, dans le réseau propre au conteneur, bloquent les mêmes plages pour le seul compte `dashu-download` ; le téléchargeur ne démarre pas sans elles. Écartés : un conteneur à part, filtré par le pare-feu de Proxmox (plus isolé, mais un conteneur de plus et un dossier partagé), et un conteneur privilégié (tout dashu serait moins isolé de l'hôte).
- **DNS** : le serveur DNS de la maison est une adresse locale, que le pare-feu bloque. Le service a donc son propre `resolv.conf`, vers des résolveurs publics.
- **Activation** : par la commande `dashu-telechargeur activer <email>`, en root sur le serveur. L'installateur ne le propose pas : l'outil n'est pas destiné aux autres installations. Il faut les fichiers et les conversions (ffmpeg).

## API (en option)

`GET /api/v1/files?space=&q=&tag=` et `POST /api/v1/files` (envoi d'un fichier), avec le même jeton que le reste de l'API. Pas de suppression ni de partage par l'API.

## Exigences de performance

Les cibles de la v1 restent valables pour toutes les pages, y compris la page Fichiers et l'onglet Outils. En plus :

| Mesure | Cible |
| --- | --- |
| Mémoire de dashu pendant l'envoi d'un fichier de 1 Go | < 100 Mo |
| Temps de réponse des pages pendant une conversion vidéo | < 50 ms |
| Liste de 1 000 fichiers | < 20 ms côté serveur |

## Critères d'acceptation v2

La v2 est terminée quand toutes les cases sont cochées sur le serveur réel.

**Prérequis**

- [ ] Le second disque est monté dans le conteneur et le reste après un redémarrage de l'hôte
- [ ] La base est sauvegardée sur le second disque, les fichiers sur le premier
- [ ] Le conteneur a 4 Go de mémoire

**Fichiers**

- [ ] Envoi de plusieurs fichiers par glisser-déposer, dont un de 1 Go par `app.survol.dev` (en morceaux, malgré la limite de Cloudflare) ; la mémoire de dashu reste sous la cible
- [ ] Un fichier trop gros est refusé avec un message clair, et rien ne reste sur le disque
- [ ] Un fichier tagué est retrouvé par la recherche, par son tag et dans la palette `Ctrl+K`
- [ ] Aperçu d'une image, d'un PDF et d'un texte ; téléchargement, renommage, déplacement, suppression
- [ ] Un fichier HTML et un SVG piégés ne s'exécutent jamais : ils sont proposés en téléchargement (test et essai réel)
- [ ] Une image collée dans l'éditeur s'affiche dans l'aperçu et apparaît dans les fichiers de l'espace
- [ ] Un lien de partage marche sans être connecté, puis est refusé une fois expiré ou révoqué
- [ ] Un second compte ne peut ni voir, ni télécharger, ni partager les fichiers du premier (tests)
- [ ] Restauration réelle : un fichier supprimé revient à partir de la sauvegarde de la nuit

**Quota de stockage**

- [ ] Un envoi qui dépasse la place restante est refusé à l'ouverture (413, message « Espace plein… »), sans rien laisser sur le disque (test)
- [ ] Un envoi pile à la limite passe ; un octet de plus est refusé (test)
- [ ] Un envoi dont le contenu dépasse la taille annoncée est coupé au plafond, fichier partiel supprimé (test)
- [ ] Deux envois en parallèle ne dépassent pas le plafond à eux deux (test)
- [ ] Un plafond baissé sous l'usage ne supprime rien et bloque les nouveaux envois, y compris garder un fichier de Temporaire (test)
- [ ] L'envoi par l'API respecte le même quota (test)
- [ ] La corbeille compte jusqu'à la suppression définitive (test)
- [ ] `dashu quota set` refuse une taille invalide ou un compte inconnu sans rien écrire ; un changement valide est journalisé ; `reset` revient au défaut (tests)
- [ ] `dashu quota list` avertit quand les plafonds dépassent la place du disque, sur le serveur réel
- [ ] La jauge de la page Fichiers passe en alerte à 90 % ; aucune page ni route ne change le plafond (tests)

**Outils**

- [ ] Chaque ligne du tableau des conversions produit un fichier valide (tests avec des fichiers d'exemple)
- [ ] Une photo HEIC d'iPhone devient un JPEG sur le serveur réel
- [ ] Trois conversions lancées ensemble : deux tournent, la troisième attend ; la progression s'affiche
- [ ] Une conversion qui dépasse le temps ou la mémoire est arrêtée avec un message clair
- [ ] Le service de conversion n'a pas accès au réseau (test)
- [ ] Les fichiers temporaires disparaissent après 24 heures

**Téléchargeur**

- [ ] Un lien YouTube donne un MP4 et un MP3
- [ ] Un autre site, ou une adresse du réseau local, est refusé (tests)
- [ ] Un autre compte n'a pas accès à l'outil, et un résultat ne peut pas être partagé
- [ ] La mise à jour hebdomadaire de yt-dlp est programmée

**Technique**

- [ ] `cargo clippy` sans avertissement, `cargo test` vert en CI
- [ ] Les cibles de performance v1 et v2 sont atteintes (Lighthouse mobile ≥ 95 sur la page Fichiers)
- [ ] README à jour : second disque, paquets, sauvegarde et restauration des fichiers, services de conversion

## Ordre de livraison

Une PR par ligne, chacune utilisable seule :

1. Prérequis : second disque, mémoire, sauvegardes de la base sur le second disque
2. Fichiers : modèle, envoi, liste, téléchargement, suppression ; puis envoi par morceaux et compression (avancés le 11 novembre)
3. Aperçu (fait le 11 novembre : vignettes dans la liste, page d'aperçu au clic), puis tags, recherche, palette, widget du dashboard
4. Partage par lien temporaire
5. Images collées et liens vers les fichiers dans les notes
6. Sauvegarde des fichiers sur le premier disque, exercice de restauration
7. Outils : zone de dépôt et conversions d'images et de PDF (la file d'attente et l'isolement existent depuis la compression)
8. Conversions de documents, d'audio et de vidéo
9. Téléchargeur de liens
10. En option : API des fichiers pour Hermès

## Décisions

Prises le 11 novembre 2026 :

- **Second disque** : il contenait une ancienne installation de Proxmox ; il est vidé entièrement. dashu n'en utilise que 50 Go.
- **LibreOffice** : non. Les DOCX et PPTX ne sont pas convertis en PDF.
- **Gros fichiers** : envoi par morceaux de 50 Mo (limite de Cloudflare), puis compression à la demande, avancée de l'étape 7.

Prises le 25 novembre 2026 :

- **Quota de stockage** : 30 Gio par compte par défaut, changé seulement par `dashu quota` sur le serveur. Les plafonds peuvent promettre plus que le disque n'en a (le volume des fichiers fait 45 Go : deux comptes à 30 Gio le dépassent déjà) ; `dashu quota` avertit sans bloquer. La place réelle comparée aux plafonds est « fichiers stockés + place libre », pas la place libre seule, qui compterait deux fois ce qui est déjà rangé.

Reste à trancher, dans la PR concernée :

- *(tranché le 15 novembre)* **Taille du volume de sauvegarde des fichiers** sur le premier disque (étape 6) : 50 Go par défaut (`mp2`, `local-lvm`), moins si `pvesm status` montre trop peu de place. Instantanés incrémentaux par liens durs (`rsync --link-dest`), 14 jours ; une restauration de la base remet aussi les fichiers absents de la même nuit.
- *(tranché le 11 novembre, revu le 18 novembre 2026)* **Aperçu des PDF** : d'abord la première page, rendue en image par le service de conversion, et le bouton Télécharger. Rémi a demandé le 18 novembre de lire tout le PDF dans dashu. Retenu : pdf.js, la bibliothèque de Mozilla, embarquée dans dashu et chargée seulement sur la page d'un PDF ; même rendu sur ordinateur et sur iPhone en mode app, texte sélectionnable, zoom. Le PDF n'est toujours jamais servi pour être affiché par le navigateur : pdf.js le reçoit comme une donnée et le dessine. Écartés : le lecteur du navigateur dans un cadre (il faut retirer l'en-tête `sandbox`, et Safari sur iPhone n'y montre souvent que la première page) et toutes les pages en images par le service de conversion (texte non sélectionnable, pas de zoom en mode app). Justification de la dépendance dans le README (« Écarts »).

# dashu — Espaces et outils (v2, suite)

Nov 13, 2026 · @Rémi Moreau

## Contexte

Proposé après un audit du fonctionnement des espaces et des outils, accepté en entier par Rémi le 13 novembre 2026 (« fait tout »). Quatre problèmes :

1. **Perso a deux rôles** : vue d'ensemble pour l'agenda, espace ordinaire pour le reste. Un devoir d'École n'apparaît pas dans Perso.
2. **L'espace actif est caché** dans la session : deux onglets sur deux espaces se contredisent, une adresse ne dit pas dans quel espace elle ouvre.
3. **On range avant, jamais après** : seules les notes se déplacent.
4. **Les outils sont introuvables** : un bouton par ligne de fichier, un suivi visible sur la seule page Fichiers.

## Périmètre

Lot 1 (rapide) :

- **B. Choisir l'espace, corriger après.** Le formulaire d'ajout de tâche et la zone d'envoi de fichiers proposent l'espace (l'espace actif par défaut ; dans Perso, tous les espaces). « Déplacer vers… » existe pour les notes (déjà), les tâches et les fichiers. Une vignette et un grand aperçu suivent leur fichier.
- **D. Toujours savoir où on est.** Le titre de l'onglet porte l'espace (« Notes · École · Dashu ») ; l'en-tête de chaque page rappelle « École / Notes » ; un liseré de la couleur de l'espace borde le haut du contenu ; chaque bouton du sélecteur d'espaces porte le nom de son espace (infobulle et lecteur d'écran).
- **G. Les outils viennent au fichier.** Un menu « Convertir » par fichier ne propose que ce qui est possible pour son type, avec les outils déjà installés sur le serveur : photo (HEIC comprise) vers JPEG, PNG ou WebP ; vidéo vers MP4 ; vidéo ou audio vers MP3 ; PDF : compresser, extraire des pages (« 2-4 »). La compression reste dans ce menu. Un onglet **Outils** reçoit un fichier pas encore rangé : déposé, il est gardé 24 heures hors des listes ; on le convertit, puis on garde le fichier (ou son résultat) dans un espace, ou on le télécharge.
- **H. Le suivi partout.** Tant qu'une conversion tourne, la barre latérale l'indique sur toutes les pages (« 1 conversion en cours ») ; à la fin, un message dit ce qui est prêt, avec un lien.

Lot 2 (structure) :

- **A. Perso montre tout.** Dans Perso, le dashboard, les notes et les fichiers montrent le contenu de tous les espaces, chaque élément d'un autre espace marqué de son point de couleur et de son nom. Un filtre « Seulement Perso » montre le contenu propre de Perso. Ce qu'on crée depuis Perso va dans Perso, sauf choix contraire (B). L'API garde son comportement actuel (Hermès en dépend).
- **C. L'espace dans l'adresse.** Les pages d'un espace ont une adresse `/e/<slug>/…` (`/e/ecole/notes`, `/e/ecole/` pour le dashboard). Les liens et les redirections de l'application la gardent ; chaque requête htmx porte l'espace de son onglet (en-tête `X-Espace`) : deux onglets sur deux espaces ne se gênent plus. Une note ou un fichier s'ouvre toujours dans son espace. Les adresses sans `/e/` continuent de marcher (dernier espace utilisé).

Ensuite :

- **E. Archiver un espace** (sauf Perso) : il disparaît du sélecteur et des listes, son contenu reste cherchable dans la palette ; on le rouvre ou on le restaure depuis Réglages.
- **I. Règles automatiques par espace**, désactivées par défaut : « vidéos converties en MP4 à l'arrivée », « photos HEIC : un JPEG en plus ».
- **J. Remplacer l'original** après une compression ou une conversion : « Garder les deux » (par défaut) ou « Remplacer l'original », après confirmation.
- **K. Déposer partout, coller dans une note.** Un fichier lâché sur n'importe quelle page est envoyé dans l'espace de la page. Une image collée dans l'éditeur de notes est rangée dans l'espace de la note et insérée en Markdown (`![nom](/files/<id>/raw)`).
- **L. La palette connaît la page** : sur un fichier, « Compresser ce fichier », « Convertir en … », « Déplacer vers … » ; sur une note, « Déplacer vers … ».
- **F. Ouvrir sur l'espace du moment**, réglage désactivé par défaut : à l'ouverture de l'app sur le dashboard, l'espace du cours en cours ou du prochain cours du jour ; un jour sans cours, l'espace choisi dans le réglage.

## Sécurité

- Toute action vérifie que l'élément **et** l'espace de destination appartiennent à l'utilisateur connecté (déplacement, conversion, archivage, règles). Un slug d'espace inconnu dans une adresse ou un en-tête répond 404 ou est ignoré, jamais un autre compte.
- Les conversions passent toutes par le service isolé existant (sans réseau, sans accès à la base ni aux fichiers rangés). Le menu ne propose que des sorties connues ; le serveur refuse toute autre valeur. La plage de pages d'un PDF est lue comme deux nombres, jamais passée telle quelle à un outil.
- Une image collée dans une note est un fichier comme un autre : servie seulement à son propriétaire, et en ligne seulement pour JPEG, PNG, GIF et WebP (le reste se télécharge).
- Les fichiers de l'onglet Outils non gardés sont effacés au bout de 24 heures.

## Critères d'acceptation

- [ ] Une tâche et un fichier se déplacent vers un autre espace ; un fichier y garde sa vignette ; déplacer vers l'espace d'un autre compte est refusé
- [ ] Une tâche ajoutée depuis Perso peut aller dans École sans changer d'espace
- [ ] Le titre de l'onglet et l'en-tête nomment l'espace ; le sélecteur nomme chaque espace
- [ ] Le menu Convertir d'une photo HEIC propose JPEG, PNG et WebP, et pas MP3 ; une conversion demandée hors menu est refusée
- [ ] Un fichier déposé dans Outils n'apparaît dans aucune liste tant qu'il n'est pas gardé, et disparaît après 24 heures
- [ ] Une conversion en cours se voit depuis le dashboard, les notes et l'agenda ; sa fin est annoncée
- [ ] Dans Perso, une tâche, une note et un fichier d'École apparaissent, marqués « École » ; « Seulement Perso » les retire
- [ ] `/e/ecole/notes` ouvre les notes d'École même si la session était sur Entreprise ; un fragment htmx d'un onglet sur École reste sur École pendant qu'un autre onglet est sur Entreprise
- [ ] Un espace archivé n'est plus dans le sélecteur ; ses notes se trouvent encore par la palette ; il se restaure
- [ ] Une règle « vidéos en MP4 » crée la conversion à l'arrivée d'une vidéo dans cet espace, et seulement là
- [ ] « Remplacer l'original » supprime l'original et donne son nom à la copie
- [ ] Une image collée dans une note s'affiche dans l'aperçu et existe dans les fichiers de l'espace
- [ ] La palette, sur un fichier, propose ses conversions et les espaces où le déplacer
- [ ] Le réglage « espace du moment » ouvre École pendant un cours, l'espace choisi un jour sans cours
- [ ] Chaque point a ses tests d'intégration ; STATUS et README à jour

## Décisions

Prises le 13 novembre 2026, par défaut, pour avancer sans attendre :

- **A plutôt qu'une vue « Tout » à part** : c'est déjà le modèle de Perso pour l'agenda.
- **C par un préfixe `/e/<slug>`** retiré avant le routage : les routes existantes ne changent pas, et les adresses sans préfixe restent valides.
- **G avec les outils déjà installés** (ffmpeg, Ghostscript, libheif, crate `image`). Markdown et texte vers PDF, HTML ou DOCX demandent pandoc et Typst : ils restent à l'étape 8 de la v2. *(Fait le 15 novembre 2026 : pandoc en `--sandbox`, PDF par Typst, binaire officiel en version fixée.)*
- **Le WebP produit est sans perte** : l'encodeur de la crate `image` ne fait que ça.

---

# dashu — Barre de commandes

## Contexte

Demandé par Rémi le 13 novembre 2026 : remplacer la palette `Ctrl+K` par des commandes tapées après `/`, comme dans le chat de Minecraft ou un terminal, avec la complétion par `Tab`. Le but : **tout faire au clavier**, sans souris ni trackpad. Proposition acceptée le jour même, avec trois choix :

- l'ancienne recherche disparaît : effacer le `/` ferme la barre et rend la page (*remplacé le 24 décembre 2026 : sans `/`, la barre cherche partout, voir « Recherche partout »*) ;
- plus de `Ctrl+K` du tout ;
- architecture mixte (voir « Décisions »).

## Fonctionnement

- **`/` ouvre la barre**, vide, pour chercher, quand le curseur n'est pas dans un champ (*depuis le 27 décembre 2026 ; avant, `/` y était déjà tapé*). Dans un champ (l'éditeur de notes compris, où `/` ouvre le menu des blocs), `Échap` en sort, puis `/` ouvre la barre. Le bouton « Rechercher » (barre latérale, barre de raccourcis, page Plus) fait la même chose. Dans la barre, taper `/` donne les commandes.
- **Effacer le `/`** passe à la recherche. `Échap` ferme la barre. Un `/mot` qui n'est aucune commande cherche ce mot, sans erreur.
- **Grammaire** : `/commande [sous-commande] [arguments]`. Les mots affichés sont en français (`/ajouter`, `/aller`) depuis le 27 décembre 2026 ; les anciens mots anglais (`/add`, `/go`, employés plus bas dans les critères) marchent toujours, sans être proposés. Majuscules et accents ne comptent pas : `/tache` vaut `/tâche`. Un début de mot suffit s'il n'y a pas d'ambiguïté : `/g ag` vaut `/go agenda`. Un espace se tape par son **nom actuel** (`/space general` pour Perso renommé « Général »), jamais par l'identifiant fixé à sa création, qui reste dans les adresses (`/e/perso/`) : un nouvel espace « Perso » se tape `perso`, même si son identifiant est `perso-2`.
- **Complétion** : les suggestions s'affichent sous la saisie, la première en gris dans la ligne. `Tab` la complète ; `Tab` encore passe à la suivante, `Maj+Tab` revient. `↑` et `↓` parcourent la liste, `Entrée` exécute. Une ligne d'aide montre l'usage de la commande en cours (`/add task <titre> [@espace]`).
- **Erreurs en rouge**, dans la barre, sans la fermer : commande ambiguë, argument manquant, commande qui ne s'emploie pas sur cette page.
- **Historique** : sur un `/` seul, `↑` rappelle les commandes précédentes (gardées dans le navigateur, 50 au plus).
- **Une suppression se confirme** par un second `Entrée`.
- **Variables** (demandées le 13 novembre 2026) : dans un texte que l'on écrit (titre d'une tâche, d'une note, d'un espace, nom d'un agenda, tag, recherche), `#date` devient la date du jour (`13/11/2026`) et `#cours` la matière du cours qui a lieu maintenant, comme l'écrit le widget « Prochain événement » (dans Perso, le cours de n'importe quel espace). `/add note #cours du #date` crée « MATHS du 13/11/2026 ». Hors d'un cours, `#cours` est refusé avec un message. Tout autre `#mot` reste tel quel (« Exercice #3 »). La complétion propose les deux, avec ce qu'elles donneront.
- Le résultat d'une commande s'annonce comme une action de l'interface : la page visée s'ouvre, avec le message habituel (« Tâche ajoutée »).

## Recherche partout

Décidée par Rémi le 24 décembre 2026. Dans la même barre, un mot sans `/` cherche dans les notes (titre et texte), les tâches (titre), les fichiers (nom) et les événements (titre et lieu) de **tous les espaces du compte**.

- **Résultats groupés par type**, cinq au plus par type, avec l'espace, la date et les mots trouvés surlignés. Les notes les plus pertinentes d'abord ; les tâches à faire avant les faites ; les événements à venir avant les passés.
- Accents et majuscules ignorés ; un début de mot suffit ; tous les mots tapés doivent s'y trouver. Deux lettres au moins.
- **Clavier** : `↑` `↓` (ou `Tab`) choisissent, `Entrée` ouvre, `Échap` ferme. Le nombre de résultats par type est annoncé au lecteur d'écran.
- **Ce qui ne se montre jamais**, ni en nombre : un espace que le compte ne voit pas (vue `space_access`), la corbeille, un espace supprimé, un espace archivé (comme dans les listes de Perso ; `/open` et la page de l'espace y cherchent encore), les fichiers temporaires, un module coupé. Un événement reste à son auteur. Un compte suspendu ne cherche rien.
- **Notes chiffrées** : le même index sans contenu que la page Notes ; seules les notes montrées sont déchiffrées.
- **Bornes** : 100 caractères lus, 200 ms d'attente après la frappe, 60 recherches d'un coup puis deux par seconde et par compte (429 au-delà), 3 000 tâches et 3 000 événements lus au plus.
- Une recherche n'est écrite ni dans les journaux, ni dans l'historique de la barre. Les résultats s'affichent comme du texte.

## Commandes

Celles qui agissent sur la page ouverte n'apparaissent que là où elles ont un sens.

Lot 1 :

| Commande | Effet |
| --- | --- |
| `/aide` | Liste toutes les commandes et leur usage |
| `/aller accueil` · `notes` · `fichiers` · `agenda` · `convertir` (ou `outils`) · `réglages` · `guide` | Ouvre la page |
| `/aller agenda [jour\|semaine] [quand]` | Agenda d'un jour : `aujourdhui`, `demain`, `hier`, `lundi`… (le prochain), `14/11`, `14/11/2026` |
| `/ouvrir <titre>` | Ouvre une note ou un fichier ; les suggestions se cherchent pendant la frappe (notes : texte intégral, comme l'ancienne palette ; fichiers : nom). Sans texte : les notes récentes |
| `/chercher <texte>` | La liste des notes de l'espace, filtrée par ce texte |
| `/espace <espace>` | Change d'espace |
| `/ajouter tâche <titre> [@espace]`, ou `/tâche <titre>` | Ajoute une tâche du jour |
| `/ajouter note [titre] [@espace]` | Crée une note et ouvre l'éditeur |
| `/ajouter fichier` | Ouvre le sélecteur de fichiers ; l'envoi part dans l'espace de la page |
| Sur une note ou un fichier : `/déplacer <espace>` | Le déplace |
| Sur un fichier : `/convertir <format>`, `/convertir pages 2-4`, `/compresser` | Les conversions que son type permet, comme son menu « Convertir » |

Lot 2 :

| Commande | Effet |
| --- | --- |
| `/ajouter tâche <titre> [@espace] [+quand]` | Tâche pour un autre jour : `+demain`, `+lundi`, `+25/11` (elle apparaît ce jour-là) |
| `/fait <tâche>`, `/décocher <tâche>` | Coche ou décoche une tâche du jour, choisie parmi elles |
| `/supprimer tâche <tâche>` | Supprime une tâche (confirmée) |
| Sur une note ou un fichier : `/supprimer` | Le supprime (confirmé) |
| Sur une note : `/étiquette <étiquette>`, `/sans-étiquette <étiquette>`, `/épingler` | Étiquettes et épinglage |
| Sur un fichier : `/télécharger` ; sur un fichier de l'onglet Outils : `/garder <espace>` | Télécharger, garder |
| `/ajouter espace <nom>` | Crée un espace (couleur et icône proposées, modifiables dans Réglages) |
| `/ajouter agenda <url iCal> [@espace] [nom]` | Ajoute une source d'agenda |
| `/thème sombre\|clair\|système`, `/taille petit\|normal\|grand`, `/barre` | Thème, taille de l'interface, barre latérale ancrée ou détachée |
| `/rafraîchir` | Resynchronise l'agenda |
| `/déconnexion` | Se déconnecter |

Plus tard : `/ajouter événement`, avec des événements propres à dashu (aujourd'hui l'agenda ne fait que lire des flux iCal).

Les raccourcis à une lettre (`N`, `G` puis `D`…) restent.

## Sécurité

- Une commande n'est qu'une autre façon d'appeler les actions existantes : mêmes vérifications (l'élément **et** l'espace de destination appartiennent à l'utilisateur), même jeton CSRF (`POST /cmd`).
- Ce qui revient du serveur (titres de notes, noms de fichiers) s'affiche comme du texte, jamais comme du HTML.
- L'historique gardé dans le navigateur ne contient que des commandes tapées, jamais une réponse du serveur.

## Critères d'acceptation

Lot 1 :

- [ ] `/` ouvre la barre vide hors d'un champ ; `/` encore donne les commandes, l'effacer revient à la recherche ; `Ctrl+K` n'ouvre plus rien et l'ancienne recherche (`/search/palette`) n'existe plus
- [ ] `Tab` complète une commande, un espace, une page ; `Tab` encore passe à la suggestion suivante
- [ ] `/go agenda demain` ouvre l'agenda du lendemain ; `/g ag` est compris ; `/d` est refusé comme ambigu quand plusieurs commandes commencent par `d`
- [ ] `/add task Réviser @ecole` crée la tâche dans École depuis Perso ; `/add note Idée` ouvre l'éditeur sur une note titrée « Idée »
- [ ] `/open` trouve une note par un mot de son texte, et un fichier par son nom ; jamais ceux d'un autre compte ; les notes d'un espace archivé restent trouvables
- [ ] Sur un fichier, la barre propose ses conversions et les espaces où le déplacer ; `/move` d'une note fonctionne ; une commande de fichier tapée ailleurs est refusée avec un message clair
- [ ] Depuis l'éditeur, une commande qui change de page n'y perd pas la dernière frappe

Lot 2 :

- [ ] `/add task Rendre le DM +demain` crée une tâche visible demain, pas aujourd'hui
- [ ] `/done` puis `/undone` cochent et décochent une tâche ; `/delete task` la supprime après confirmation
- [ ] `/tag`, `/untag`, `/pin`, `/delete` sur une note ; `/download`, `/keep`, `/delete` sur un fichier
- [ ] `/theme`, `/size`, `/sidebar`, `/refresh`, `/logout`, `/add space`, `/add agenda` font ce que font leurs boutons
- [ ] `/add note #cours du #date` pendant un cours donne « MATHS du 13/11/2026 » ; hors d'un cours, `#cours` est refusé ; « Exercice #3 » reste tel quel
- [ ] Perso renommé « Général » puis un nouvel espace « Perso » : `/space perso` mène au nouveau, `/space general` à l'ancien
- [ ] Chaque commande a son test d'intégration ; STATUS et README à jour

## Décisions

- **Architecture mixte** : la liste des commandes est définie une seule fois, en Rust, et envoyée à l'ouverture de la barre (`GET /cmd/catalogue`, avec ce qui dépend de la page : espaces, conversions, tags, tâches). La complétion se fait dans le navigateur, sans attendre le serveur : `Tab` répond tout de suite. L'exécution passe par `POST /cmd`, qui relit la ligne avec les mêmes règles et appelle le code existant : c'est testable dans `tests/`. Seules les suggestions de `/open` se cherchent sur le serveur (`GET /cmd/suggest`).
- **La navigation qui suit une commande** passe par l'en-tête `HX-Location` de htmx : même transition qu'un lien, adresse mise à jour dans l'historique, espace de l'onglet gardé.
- **`+` pour une date, `@` pour un espace** : sans ces signes, « Réviser pour demain » serait coupé en titre et date.
- **« lundi » veut dire le prochain lundi**, jamais aujourd'hui ; `14/11` est dans l'année en cours.
- **`#date` s'écrit `13/11/2026`**, et **`#cours` exige un cours en cours** (pas le prochain ni le précédent) : choix par défaut, faciles à changer (`Vars` dans `src/commands/mod.rs`).

---

# dashu — Dossiers

Nov 13, 2026 · @Rémi Moreau

> **Règle remplacée le 26 novembre 2026.** La limite des trois niveaux (Espace / Dossier / Sous-dossier) et ce qui en découle ci-dessous (pas de dossier dans un sous-dossier ; un dossier qui a des sous-dossiers ne va que directement dans un espace ; le troisième niveau refusé) sont remplacés par **cinq niveaux de dossiers sous l'espace** : voir « Dossiers : cinq niveaux ». Le reste de cette section vaut toujours.

## Contexte

Demandé par Rémi le 13 novembre 2026. Il revient sur la décision du 11 novembre (« des fichiers sans dossiers ») : les tags ne suffisent pas pour ranger les cours par matière. Les dossiers rangent les fichiers **et les notes**.

## Fonctionnement

**L'onglet Fichiers devient une arborescence.**

- À la racine : un dossier par espace (sauf les espaces archivés), plus un dossier **Temporaire**.
- Le dossier d'un espace, c'est l'espace lui-même : il apparaît à la création de l'espace, prend son nom quand on le renomme et ne se supprime pas depuis Fichiers (il part avec l'espace, depuis Réglages).
- Temporaire montre les fichiers déposés dans l'onglet Outils et pas encore gardés. Ils sont toujours effacés au bout de 24 heures.
- Dans le dossier d'un espace, des dossiers ; dans un dossier, des sous-dossiers. **Trois niveaux au plus** : Espace / Dossier / Sous-dossier. *Remplacé le 26 novembre 2026 par cinq niveaux de dossiers sous l'espace : voir « Dossiers : cinq niveaux ».*
- Un dossier se crée, se renomme et se supprime. Son nom fait 60 caractères au plus et ne se répète pas parmi ses voisins (majuscules comprises : « Math » et « math » sont le même nom).
- Supprimer un dossier vide demande une simple confirmation. Si le dossier contient quelque chose, une fenêtre d'avertissement dit ce qu'il contient et propose deux choix :
  - **Transférer dans le dossier parent** : ses notes et ses fichiers vont dans le dossier du dessus ; ses sous-dossiers montent d'un niveau (renommés « Exercices (2) » si le nom est déjà pris) ;
  - **Tout supprimer** : ses notes, ses fichiers et ses sous-dossiers sont effacés.
- Un fichier envoyé depuis un dossier y arrive. Une copie compressée ou convertie arrive dans le dossier de l'original ; « Remplacer l'original » lui donne aussi son dossier.
- À l'ouverture, l'onglet montre le dossier de l'espace actif ; depuis Perso, la racine (tous les espaces). Un fil d'Ariane, le chemin cliquable en haut de la page (Fichiers › École › Math), permet de remonter. Le filtre « Seulement Perso » des fichiers disparaît : c'est le dossier Perso. *Revu le 25 décembre 2026 : depuis Perso, la racine montre les dossiers de Perso à côté des autres espaces, on y crée dans Perso, et « Seulement Perso » revient comme filtre, vers le dossier Perso.*
- Adresses : `/files?dossier=racine`, `espace`, `temporaire` ou le numéro d'un dossier. Un dossier s'ouvre toujours dans son espace (`/e/ecole/files?dossier=12`).

**Les notes se rangent dans les dossiers.**

- Dans l'éditeur, à côté des tags, un sélecteur « Dossier » propose la racine de l'espace de la note et les dossiers du premier niveau de cet espace (pas les sous-dossiers). Sans choix, une note est à la racine de son espace.
- En bas du sélecteur, **Voir plus…** ouvre une fenêtre avec l'arborescence complète : tous les espaces, tous les dossiers et sous-dossiers. Choisir un autre espace y déplace la note.
- Une note apparaît dans son dossier de l'onglet Fichiers, à côté des fichiers, et dans tout ce qui le contient (voir « Page Fichiers »).
- (Remplacé le 25 décembre 2026 : « Page Fichiers ».) L'onglet Notes regroupe les notes par dossier du premier niveau : d'abord celles sans dossier, puis une section par dossier. Une note d'un sous-dossier compte dans la section de son dossier, avec le nom du sous-dossier. Recherche, tags et « Seulement Perso » marchent comme avant.

**Un seul sélecteur pour ranger.** La même fenêtre sert à déplacer un fichier (liste et aperçu), à garder un fichier de Temporaire ou de l'onglet Outils, à déplacer une note (bouton de l'en-tête de l'éditeur) et à déplacer un dossier. La barre de commandes garde `/move <espace>` et `/keep <espace>`, qui rangent à la racine de l'espace.

**Ajoutés le même jour, à la demande de Rémi :**

- **Déplacer un dossier entier**, avec son contenu et ses sous-dossiers, dans un autre dossier ou un autre espace. Les trois niveaux restent la règle : un dossier qui a des sous-dossiers ne va que directement dans un espace ; un dossier sans sous-dossier peut aussi devenir le sous-dossier d'un dossier du premier niveau. Un dossier ne va pas dans lui-même, ni là où un voisin porte déjà son nom (message clair, rien ne bouge). Changer d'espace emmène tout son contenu, conversions en cours comprises.
- **Glisser-déposer** dans l'onglet Fichiers : un fichier, une note ou un dossier lâché sur un dossier (une ligne de la liste, le dossier d'un espace à la racine, ou un pas du fil d'Ariane) y est rangé. Des fichiers venus de l'ordinateur lâchés sur un dossier y sont envoyés. C'est un raccourci de la souris : la fenêtre « Ranger » reste le chemin au clavier et au doigt.
- **Créer une note depuis Fichiers** : « Note rapide » (voir cette section) dans le dossier d'un espace et dans un dossier ; la note naît dans le dossier ouvert et l'éditeur s'ouvre.

**Ce qui ne change pas** : les tags, la recherche, la barre de commandes, l'API. Une note créée par Hermès va à la racine ; une note déplacée par l'API va à la racine de son nouvel espace.

## Modèle de données

| Table | Colonnes | Remarques |
| --- | --- | --- |
| `folders` | id, user\_id, space\_id, parent\_id, name, created\_at | `parent_id` vide : dossier du premier niveau |
| `notes`, `files`, `uploads` | + `folder_id` | Vide : racine de l'espace |

Les dossiers n'existent que dans la base. Sur le disque, un fichier garde son nom aléatoire, quel que soit son dossier.

## Sécurité

- Toute action vérifie que le dossier appartient au compte connecté et que le dossier de destination est dans l'espace de destination. Le dossier d'un autre compte répond 404.
- Un élément et son dossier sont toujours dans le même espace : un déplacement vers un autre espace sans dossier choisi range à la racine.
- Un niveau de trop (un dossier dans un sous-dossier) est refusé par le serveur, pas seulement caché.
- Les noms de dossiers sont des données : échappés à l'affichage, jamais dans un chemin du disque.
- « Tout supprimer » efface aussi les fichiers du disque, comme la suppression d'un fichier.

## Critères d'acceptation

- [ ] La racine de Fichiers montre un dossier par espace (pas les archivés) et Temporaire ; renommer un espace renomme son dossier
- [ ] Un dossier se crée dans un espace et dans un dossier ; un troisième niveau est refusé ; deux voisins ne portent pas le même nom
- [ ] Un fichier envoyé depuis un dossier y arrive ; sa copie convertie aussi
- [ ] Temporaire montre un fichier déposé dans Outils ; le ranger le garde dans le dossier choisi
- [ ] Le sélecteur de l'éditeur propose les dossiers du premier niveau de l'espace de la note, ni ceux d'un autre espace ni les sous-dossiers ; une note sans choix est à la racine
- [ ] « Voir plus » propose tous les espaces et tous les dossiers ; choisir un dossier d'un autre espace y déplace la note
- [ ] Une note rangée apparaît dans son dossier de Fichiers ; l'onglet Notes la montre dans la section de son dossier
- [ ] Supprimer un dossier non vide : « Transférer » garde tout dans le parent, « Tout supprimer » efface notes, fichiers (disque compris) et sous-dossiers ; sans choix, le serveur refuse
- [ ] Un second compte ne voit, ne remplit, ne renomme ni ne supprime les dossiers du premier ; ranger dans un dossier d'un autre espace que celui demandé est refusé
- [ ] Supprimer un espace en gardant son contenu emmène ses dossiers
- [ ] Un dossier se déplace dans un autre espace avec ses notes, ses fichiers et ses sous-dossiers ; un dossier qui a des sous-dossiers ne va pas dans un dossier ; un dossier ne va ni dans lui-même ni à côté d'un homonyme
- [ ] Un fichier, une note ou un dossier lâché sur un dossier y est rangé ; des fichiers de l'ordinateur lâchés sur un dossier y arrivent
- [ ] « Note rapide » dans un dossier de Fichiers crée la note dans ce dossier ; un dossier d'un autre espace est refusé
- [ ] Chaque point a ses tests d'intégration ; STATUS et README à jour

## Décisions

Prises avec Rémi le 13 novembre 2026 :

- **Trois niveaux** (Espace / Dossier / Sous-dossier). Le sélecteur de l'éditeur ne montre que le premier ; « Voir plus » montre tout.
- **Dossier non vide** : après un avertissement, transférer son contenu dans le parent ou tout supprimer.
- **Temporaire** reste effacé au bout de 24 heures.
- **Ouverture** sur le dossier de l'espace actif ; sur la racine depuis Perso.
- **Onglet Notes** regroupé par dossier du premier niveau.

Par défaut, pour avancer :

- **Dossiers dans la base seulement** : rien ne bouge sur le disque, et aucun nom choisi par l'utilisateur n'entre dans un chemin.
- **Un espace supprimé en gardant son contenu** emmène ses dossiers dans l'espace qui le reçoit ; un nom déjà pris devient « Math (2) ».
- **Glisser-déposer, déplacer un dossier, créer une note depuis Fichiers** : d'abord laissés hors du lot, faits le même jour à la demande de Rémi (voir « Fonctionnement »). Un déplacement refusé (niveau de trop, homonyme) ne renomme rien : il le dit, et l'utilisateur choisit.

# dashu — Espaces partagés

Nov 16, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 16 novembre 2026. dashu accepte plusieurs comptes depuis `dashu-compte` (une adresse ajoutée à `ALLOWED_EMAILS`), mais chacun reste chez soi : un espace appartient à un seul compte. Un **espace partagé** réunit plusieurs comptes autour des mêmes notes, fichiers, dossiers et tâches, par exemple pour un projet de groupe du BTS.

## Fonctionnement

**Partager un espace.** N'importe quel espace se partage, sauf Perso, qui reste toujours privé. Il n'y a pas de type « partagé » à la création : on crée un espace comme avant, puis on y invite quelqu'un.

- Dans Réglages › Espaces, chaque espace (sauf Perso) a un bouton **Membres**. La page montre le propriétaire, les membres et les invitations en attente. Elle permet aussi d'inviter un compte par son adresse e-mail.
- L'adresse doit être celle d'un compte qui existe, c'est-à-dire qui s'est déjà connecté une fois. Sinon, un message le dit et rien n'est créé. On ne s'invite pas soi-même, et on n'invite pas deux fois la même personne ni quelqu'un qui est déjà membre. Un espace archivé ne reçoit pas d'invitation.
- Le propriétaire peut annuler une invitation en attente et retirer un membre.
- **Noms d'utilisateur** (migration 0057) : chaque compte peut avoir un nom unique de 3 à 24 signes (`a-z 0-9 . _ -`, jamais en bord ni deux signes de suite), choisi à la création par le lien d'une école ou Microsoft, ou dans Réglages › Compte › Profil. **Jamais tiré de l'adresse** : un numéro d'élève en tête d'adresse deviendrait public dans l'annuaire. Par le lien d'une école, le champ est vide et obligatoire (une aide avec un exemple inventé) : vide, le serveur refuse avec « Choisis ton nom d'utilisateur : il est obligatoire. » (un autre texte que le refus d'un nom pris, qui ne dit pas pourquoi), rien n'est créé, le lien reste valable et la saisie est gardée. Avec Microsoft, `prenom.nom` (sans accents, avec un numéro s'il est pris) est proposé quand Microsoft donne un prénom et un nom ; sinon le champ est vide et obligatoire de même. Jamais « membre » : quarante élèves nommés `membre`, `membre2`… ne se reconnaîtraient plus. Un compte personnel (invitation) garde sa proposition tirée de l'adresse. Il se change une fois tous les 30 jours ; les noms comme `admin` ou ceux qui commencent par `survol` ou `dashu` sont refusés. La page Membres propose une recherche : par préfixe dans l'école du propriétaire, par nom exact pour les comptes sans organisation, 60 recherches par heure ; elle ne rend que des noms. On invite aussi en tapant `@nom` ; la réponse est la même que la personne existe ou non. « Me trouver par mon nom d'utilisateur » (Profil) retire le compte de la recherche. L'adresse d'un compte n'est montrée qu'à lui : les membres d'un espace se voient par leur nom et leur `@nom`. Pas de partage entre écoles (annuaire fermé).

**Recevoir une invitation.** Les invitations en attente s'affichent en haut de Réglages, avec le nom de l'espace et celui de la personne qui invite.

- **Accepter** : l'espace apparaît à la fin de l'île du haut et dans Réglages, avec la mention « Partagé par Alice ».
- **Refuser** : l'invitation disparaît, et le propriétaire peut réinviter plus tard.
- Accepter est refusé, avec un message clair, quand on a déjà 8 espaces : les espaces rejoints comptent dans la limite de l'île.

**Dans un espace partagé, tout le contenu est commun.**

- Tous les membres, propriétaire compris, voient, créent, modifient et rangent les notes, les fichiers, les dossiers et les tâches de l'espace. Seuls l'auteur et le propriétaire suppriment (« Supprimer dans un espace partagé »).
- Les tags posés par l'un sont vus par tous. Dans la liste et dans le filtre, deux tags de même nom n'en font qu'un.
- Les liens de partage des fichiers de l'espace sont visibles et révocables par tous les membres.
- Ranger un élément vers un autre espace marche entre tous les espaces auxquels on a accès. Sortir une note d'un espace partagé la retire donc aux autres membres : seuls son auteur et le propriétaire de l'espace le font.
- Le Perso de chaque membre réunit aussi le contenu des espaces partagés qu'il a rejoints, comme celui de ses autres espaces (sauf avec « Seulement Perso »).
- La barre de commandes et l'API (Hermès) voient les espaces partagés comme le site.

**Ce qui reste à chacun**, même dans un espace partagé :

- les **agendas** : un agenda iCal rattaché à un espace partagé n'est vu que par celui qui l'a ajouté, parce que son adresse est secrète, sauf s'il l'a partagé avec le groupe (« L'agenda d'un groupe », plus bas) ;
- le dossier **Temporaire** et les envois en cours. La copie gardée, compressée ou convertie arrive dans l'espace pour tous.

**Ce que seul le propriétaire fait** : renommer l'espace, changer sa couleur, son icône et ses règles automatiques, l'archiver, le supprimer, inviter et retirer des membres. Le serveur le vérifie, ce n'est pas seulement caché.

**Quitter.** Un membre quitte un espace depuis Réglages, avec une confirmation. Qu'il parte ou qu'il soit retiré :

- il n'a plus accès à l'espace dès la requête suivante ;
- une note qu'il avait ouverte en direct le lui dit tout de suite, sans attendre qu'il tape : « Tu n'as plus accès à cette note ». La note passe en lecture seule, le texte reste affiché et copiable, et rien d'autre n'est créé. Le serveur prévient la page et la sort de la session au retrait ou au départ (`Live::acces_perdu`), et quand la note, son dossier ou son espace sort du groupe (`Live::lecture_seule`, `Live::acces_revus`), puis refuse tout ce qu'elle enverrait encore. Bloquer quelqu'un, suspendre ou supprimer un compte fait de même. Une page en enregistrement classique (404 à l'envoi) ou qui se reconnecte à une note devenue introuvable dit la même chose ;
- ce qu'il y a créé reste dans l'espace ; ses fichiers comptent alors dans la place du propriétaire (« Quota de stockage »), et les deux confirmations le disent, avec la taille, s'il y en a ;
- ses agendas rattachés à l'espace reviennent dans son Perso ;
- les liens de partage qu'il a créés vers les fichiers de l'espace sont révoqués ;
- si l'espace était son espace « moment », ce réglage revient au défaut.

**Archiver ou supprimer un espace partagé** (propriétaire seulement) : il est archivé ou supprimé pour tous. « Transférer le contenu » ne propose que les espaces du propriétaire. Les agendas des membres reviennent dans leur Perso.

**L'agenda d'un groupe** (26 décembre 2026) : dans la page « Membres et agenda » (ou sa fenêtre), où mène « Agenda du groupe » dans l'Agenda d'un espace partagé, un membre colle le lien iCal de l'agenda commun. Le lien est lu et gardé **privé**, dans son École ou son Perso ; sa page montre combien de dates et les trois prochaines, puis « Partager avec les 26 autres ». Partagé (`calendar_sources.partagee`), l'agenda passe dans l'espace du groupe : tous les membres en ont les dates, dès qu'ils rejoignent et jusqu'à ce qu'ils partent, sur l'Accueil, l'Agenda, le rail, la recherche, l'API et les rappels de cours.

- Un lien déjà dans Survol se partage tel quel, sans une deuxième lecture. Un agenda rangé dans un espace partagé sans avoir été partagé reste privé.
- **Le lien ne se relit nulle part**, ni par celui qui l'a collé, ni par le propriétaire (Réglages et l'API n'en donnent que le domaine à qui le gère) ; les membres ne voient que le nom de l'agenda.
- Cinq agendas partagés au plus par espace, de 5 000 dates au plus quand on les partage, jamais deux fois le même lien. La personne qui l'a collé et le propriétaire de l'espace le retirent ; ses dates disparaissent chez tous.
- La personne part ou supprime son compte : l'agenda reste au groupe, confié au propriétaire de l'espace. C'est dit avant de partager. Le groupe s'arrête (espace supprimé, son contenu versé ailleurs ou non, ou compte du propriétaire supprimé) : chacun reprend ses agendas dans son Perso, privés, et ses événements. L'agenda laissé par une personne partie (`calendar_sources.confie`) ne revient à personne : il s'efface avec ses dates, tout de suite si le contenu est versé ailleurs ou si la modération vide l'espace, sinon avec l'espace (dans la corbeille il l'attend, et revient avec lui). Ceux confiés avant la migration 0090 ne se distinguent pas : ils restent au propriétaire.
- Un numéro d'agenda ne ressert jamais (`calendar_numero`).
- Une date que l'on a aussi dans un agenda à soi ne s'affiche et ne se rappelle qu'une fois ; l'espace du groupe la montre toujours (vue `agenda_items`, colonne `doublon`).
- « Relire » ne relit pas un agenda partagé tenté depuis moins de cinq minutes ; la lecture est réservée avant de commencer, une classe entière n'en fait qu'une.
- L'invitation dit combien de dates a le groupe, sans les montrer.
- **La note et les choses « pour la prochaine fois »** d'une date du groupe naissent chez soi, jamais dans le groupe : dans son École si elle n'est partagée avec personne, sinon dans Perso (« Un moment et son fil »). Elles restent à la personne qui quitte le groupe.

**Adresses.** Chaque membre a son propre identifiant d'adresse pour l'espace : celui du propriétaire (`/e/projet-bts/`), ou suffixé (`/e/projet-bts-2/`) s'il est déjà pris chez lui. Il n'est jamais `perso`.

**Notes modifiées à plusieurs.** L'éditeur enregistre tout seul toutes les deux secondes, et chaque enregistrement remplace tout le texte. Sans garde-fou, deux personnes sur la même note s'effaceraient l'une l'autre. Chaque note porte donc un **numéro de version**, que l'éditeur renvoie à chaque enregistrement.

- Un enregistrement fait sur une version dépassée est refusé, et rien n'est écrasé.
- L'indicateur d'état le dit : « Modifiée ailleurs entre-temps : copie tes changements, puis recharge la note ».
- La même protection vaut pour deux onglets du même compte, et pour une note modifiée par Hermès pendant qu'on l'édite.

## Modèle de données

| Table | Colonnes | Remarques |
| --- | --- | --- |
| `space_members` | space\_id, user\_id, slug, position, joined\_at | Un membre qui n'est pas le propriétaire. `slug` et `position` sont ceux de l'espace chez ce membre (adresse, place dans l'île). |
| `space_invitations` | id, space\_id, user\_id, invited\_by, created\_at | `user_id` : l'invité. Une seule invitation par espace et par compte. |
| vue `space_access` | user\_id, space\_id | Le propriétaire et les membres de chaque espace. Toutes les requêtes de contenu filtrent sur elle. |
| `notes` | + `revision` | Augmente de 1 à chaque enregistrement |

La colonne `user_id` des notes, fichiers, dossiers et tâches ne décide plus de l'accès : elle garde l'**auteur**. Les tags gardent le compte qui les a créés, mais s'affichent et se filtrent par nom. Les agendas, Temporaire, les envois en cours et les conversions restent filtrés par compte.

**Créer et inviter sans passer par les Réglages** (24 décembre 2026) : l'île (ordinateur) et la feuille des espaces (téléphone) portent « Nouvel espace » et, dans l'espace ouvert, « Inviter dans « … » » (« Membres de « … » » pour qui n'en est pas propriétaire). L'Accueil d'un espace dit avec qui il est partagé, ou « Espace à toi seul », avec « Inviter ». Mêmes formulaires, routes et droits que Réglages › Espaces et la page Membres ; après l'invitation, on reste sur la page ouverte. Perso et un espace archivé ne proposent rien.

**Réunir une classe** (26 décembre 2026) :

- **Un vrai nom d'abord** : inviter depuis le site dans un espace encore nommé comme à sa création (« École », « Entreprise ») et que personne d'autre ne voit demande un nom, dans le même formulaire. L'API et l'app iPhone ne le demandent pas : leur contrat ne change pas.
- **À qui est l'espace** : là où l'on choisit un espace (île, feuille du téléphone, tuiles de Fichiers, « Ranger dans », fenêtre « Ranger », listes), un espace rejoint s'écrit toujours « École · @nom », avec le nom d'utilisateur de son propriétaire, sinon son prénom, jamais son adresse. L'API garde le nom seul.
- **Une liste** : le champ « Inviter » accepte jusqu'à 60 adresses ou @noms, un par ligne ou séparés par une virgule, un point-virgule ou un espace ; de « Nom <adresse> », seule l'adresse est gardée. Chaque personne passe par l'invitation à l'unité, avec ses droits, ses réponses neutres et ses plafonds, et compte une fois (60 invitations par jour dans une école, 60 recherches par heure ; hors d'une école, une adresse compte aussi comme une recherche, seule ou dans une liste). La page dit combien d'invitations sont parties, sans jamais les compter là où la réponse à l'unité est neutre, et garde dans le champ ce qui reste à corriger ou à inviter plus tard.

**Inviter sur Survol et dans un groupe à la fois** (28 décembre 2026, migration 0094) : le formulaire « Inviter sur Survol » (`src/parrainage.rs`) porte un choix facultatif, « L'inviter aussi dans ».

- **La carte, pas l'entrée** : le compte créé par ce lien (mot de passe ou Google, à l'adresse invitée seulement) trouve sur son premier Accueil l'invitation à ce groupe, à accepter ou à refuser. Jamais membre d'office.
- **Quels groupes** : ceux où la personne peut déjà inviter depuis le site, donc les siens, ni Perso, ni archivés, ni encore nommés « École » ou « Entreprise » (`spaces::ou_inviter`). Sans aucun, le choix n'est pas montré.
- **Droit relu** à l'envoi, puis à la création du compte : groupe archivé, supprimé ou passé à un autre, invitant suspendu, retiré de Survol ou qui n'y invite plus (essai, abonnement fini), blocage, autre école. Un groupe retiré par la modération quitte aussi les invitations en attente. Le compte se crée alors normalement, sans la carte.
- **Plafonds** : les coupons (plus bas), et un choix de groupe compte en plus comme une recherche (60 par heure).
- **Réponse neutre** : une adresse qui a déjà un compte n'est pas invitée au groupe, et rien ne le dit à la personne qui invite, ni sur cette page ni sur celle des membres.
- **L'e-mail** dit qui invite et dans quel groupe. Un nom de groupe qui ressemble à une adresse web ou à un numéro de téléphone, que les messageries rendraient cliquable, est remplacé par « un de ses groupes » ; le prénom et le nom de la personne qui invite suivent la même règle, et son @nom s'écrit sans devenir un lien. L'objet reste fixe.
- **Renvoi** : sans nouveau choix, il garde le groupe de la première invitation ; avec un autre, les deux liens mènent au nouveau. Le groupe s'efface avec l'invitation (inscription, 14 jours).

**Les coupons** (29 décembre 2026) : chaque compte hors école invite 3 personnes sur Survol, en tout (`parrainage::COUPONS`), et chaque personne invitée a les siens. Une fois le paiement ouvert, un compte en essai n'invite plus.

- **Un coupon est pris** par une invitation en attente, puis par le compte qu'elle a créé. Sans réponse, il revient après 14 jours. Un renvoi en prend un autre, rendu à l'inscription. Une adresse déjà inscrite en prend un aussi : le compteur ne dit pas qui a un compte.
- **30 places** (`parrainage::PLACES`) : comptes hors école et invitations en attente ; au-delà, les invitations sont en pause. L'administrateur n'a ni coupon ni place à attendre, seulement le plafond d'envois du jour.
- **Un petit mot** facultatif (100 caractères, sans lien, téléphone ni mot interdit) part dans l'e-mail et n'est gardé nulle part. Aucune relance automatique.
- **Depuis un groupe** : une adresse sans compte, saisie dans « Inviter », propose « Offrir un coupon », avec ce groupe. Jamais dans une école.

## Sécurité

- Toute requête de contenu passe de « c'est à moi » (`user_id = moi`) à « j'ai accès à son espace » (`space_id` dans `space_access`). Un élément d'un espace où l'on n'est pas répond 404, comme avant.
- La destination d'un rangement, d'un déplacement ou d'une conversion doit aussi être un espace accessible.
- Les actions du propriétaire sont vérifiées par le serveur. Accepter ou refuser une invitation n'est permis qu'à l'invité.
- Retirer un membre lui coupe l'accès à la requête suivante, puisque la liste des espaces est relue à chaque requête. Ses liens de partage vers l'espace sont révoqués.
- Les noms et adresses affichés sur la page Membres sont échappés, et l'adresse saisie n'entre dans aucune requête autrement que par un paramètre.
- Retirer un compte de `ALLOWED_EMAILS` lui coupe tout accès, espaces partagés compris. Ce qu'il a créé reste dans les espaces.

## Critères d'acceptation

- [ ] Le propriétaire invite un compte existant ; une adresse sans compte, soi-même, un membre, un doublon, Perso ou un espace archivé sont refusés
- [ ] L'invité voit l'invitation dans Réglages ; accepter ajoute l'espace à son île et à ses réglages ; refuser la fait disparaître ; une invitation d'un autre compte ne s'accepte pas
- [ ] Accepter au-delà de 8 espaces est refusé
- [ ] Un membre voit, crée, modifie, range et supprime les notes, fichiers, dossiers et tâches de l'espace ; un compte qui n'en est pas membre reçoit 404
- [ ] Les tags d'un espace partagé sont communs ; deux tags de même nom ne s'affichent qu'une fois
- [ ] Les agendas et Temporaire d'un membre restent invisibles aux autres, sauf un agenda partagé avec le groupe
- [ ] Un membre ne renomme, n'archive, ne supprime l'espace ni n'invite (refus du serveur)
- [ ] Quitter ou être retiré coupe l'accès, laisse le contenu, ramène ses agendas dans son Perso et révoque ses liens de partage
- [ ] Deux membres dont l'un a déjà un espace du même identifiant ouvrent chacun le partagé à sa propre adresse
- [ ] Le Perso d'un membre réunit le contenu de l'espace partagé ; l'API et `/open` le trouvent aussi
- [ ] Un enregistrement de note sur une version dépassée est refusé sans rien écraser
- [ ] Chaque point a ses tests d'intégration ; STATUS et README à jour

## Décisions

Prises avec Rémi le 16 novembre 2026 :

- **Contenu commun** : notes, fichiers, dossiers et tâches. Les agendas restent à chacun.
- **On partage un espace existant** (bouton « Membres »), sauf Perso.
- **Membres** : tout sur le contenu. Le propriétaire seul gère l'espace et ses membres.
- **Invitation à accepter**, pas d'ajout direct.

Par défaut, pour avancer :

- **Seulement des comptes existants** : inviter une adresse autorisée qui ne s'est jamais connectée ne crée pas son compte d'avance. Pour une personne sans compte : « Inviter sur Survol et dans un groupe à la fois », plus haut.
- **Invitations visibles dans Réglages** seulement, sans notification ni e-mail.
- **Garde-fou de version** sur les notes plutôt que l'édition à plusieurs en direct, qui demanderait un serveur temps réel (WebSocket) et un éditeur collaboratif.
- **Pas de rôle « lecture seule »**, et pas d'affichage de l'auteur dans les listes : à voir à l'usage.
- **Le tableau de bord d'un espace partagé** (disposition des widgets) est propre à chaque membre depuis le 24 décembre 2026, sur ordinateur et sur téléphone. Tant qu'il n'a rien réglé, un membre voit celle du propriétaire sur ordinateur, et « Aujourd'hui » sur téléphone.

# dashu — Notes en temps réel

Nov 16, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 16 novembre 2026, juste après les espaces partagés : voir les modifications des autres dans une note partagée pendant qu'ils écrivent, avec le curseur de chacun, comme dans un Google Doc. Ça remplace, quand la connexion le permet, le garde-fou de version (« Modifiée ailleurs entre-temps »), qui protégeait sans permettre d'écrire à plusieurs.

## Fonctionnement

**Pour l'utilisateur.**

- Une note ouverte se connecte au serveur en direct. Ce que tape quelqu'un d'autre apparaît dans la seconde, au bon endroit, sans recharger la page et sans perdre ce qu'on est en train d'écrire.
- Le curseur de chaque autre personne s'affiche dans le texte : un trait de sa couleur (celle de son avatar), avec son prénom au-dessus. Sa sélection est surlignée de la même couleur.
- En haut de la note, à côté de l'indicateur d'état, les avatars des personnes présentes sur la note.
- Le titre suit aussi en direct.
- L'enregistrement reste automatique, et l'indicateur dit toujours la vérité : « Enregistré à 14:05 » n'apparaît qu'une fois le texte écrit dans la base.
- Annuler (Ctrl+Z) n'annule que ses propres modifications, pas celles des autres.
- Ça marche dans toutes les notes, pas seulement les partagées : la même note ouverte sur l'ordinateur et sur l'iPhone reste à jour des deux côtés.

**Coupures.**

- Si la connexion tombe, on continue d'écrire. Sur le site, dès que la coupure est connue (le navigateur dit qu'il est hors ligne, le canal se ferme deux fois de suite ou ne répond plus aux envois), l'indicateur affiche « Pas de connexion, ton texte partira au retour du réseau » (sur téléphone aussi : il s'affiche alors comme une erreur, sans en être une). Sans rien d'écrit en attente, il dit seulement « Pas de connexion pour l'instant » : aucun texte n'est promis. Une frappe ne le remplace pas par « Modifications en cours… ». Au retour, l'état normal revient et les modifications faites entre-temps partent et se fusionnent avec celles des autres ; si le serveur a une autre session entre-temps, elles s'enregistrent comme avant, avec le garde-fou de version (ci-dessous). Fermer la page pendant la coupure perd ce qui n'est pas parti : le navigateur demande confirmation (`beforeunload`, que les navigateurs de téléphone n'affichent pas toujours), rien n'est gardé sur l'appareil. L'app iPhone (`direct`) garde « Reconnexion… » : son contrat est gelé.
- Si c'est la session qui est finie (expirée, coupée d'un autre appareil), l'indicateur le dit et propose de se reconnecter dans un nouvel onglet ; le texte reste, et l'enregistrement reprend au retour. Par le canal en direct, il reprend avec tout compte connecté qui a accès à la note ; l'envoi par formulaire ne reprend qu'avec le même compte (`frontend/editor/session.js`). Dans l'app de l'écran d'accueil de l'iPhone, sans autre onglet, il propose de copier le texte d'abord.
- Le serveur garde la session d'une note une minute après le départ de la dernière personne. Une coupure plus longue, ou un redémarrage de dashu, oblige à repartir de la version enregistrée. Ce qui n'était pas encore parti est alors enregistré comme avant, avec le garde-fou de version : ça passe si personne d'autre n'a modifié la note, sinon le message habituel le dit.
- Fermer une note juste après avoir tapé, pendant qu'un autre y écrit, ne perd pas les derniers mots. Envoyés sur une version dépassée, sans page pour les recaler, ils sont gardés par le serveur et confiés à une page encore ouverte (`relay`), qui les recale et les enregistre ; sans personne, à la prochaine ouverture de la note dans les 24 heures (en mémoire : un redémarrage les perd ; une minute seulement si ces notes en attente prennent déjà 32 Mo en tout). Ils gardent l'identifiant de leur page : si elle revient, elle les reconnaît et ne les renvoie pas. Un passage que l'autre a supprimé entre-temps n'est pas remis ; des mots tapés dans un passage que Claude a remplacé le sont, à cet endroit.
- Sans connexion en direct (navigateur trop ancien, réseau qui bloque), l'éditeur marche comme avant : enregistrement toutes les deux secondes et garde-fou de version.
- **Claude, Hermès ou l'API écrivent dans une note ouverte** (demande de Rémi, 28 décembre 2026) : leur texte, le titre et les étiquettes apparaissent chez tout le monde dans la seconde, sans recharger, et chacun garde son curseur. Aucun mot tapé au même moment ne se perd, ni aucun des leurs. Quand c'est Claude, par le connecteur, son nom s'affiche quelques secondes là où il vient d'écrire.

**Comment ça marche** (ProseMirror, module officiel `prosemirror-collab`) :

- Le serveur sert d'**arbitre** : il numérote les modifications de chaque note (les « étapes » de ProseMirror) et les renvoie, dans le même ordre, à tous ceux qui ont la note ouverte. Une étape envoyée sur une version dépassée est ignorée. Son auteur reçoit d'abord les étapes qui lui manquaient, recale les siennes par-dessus, puis les renvoie.
- Le serveur ne lit pas le contenu des étapes. Le Markdown reste le format stocké : celui qui vient d'écrire envoie, une seconde après (ou toutes les 4 secondes s'il ne s'arrête pas), le Markdown de la note à sa version confirmée, et le serveur l'enregistre si cette version est plus récente que la dernière enregistrée. D'autres ont pu écrire entre-temps : la suite part avec l'enregistrement suivant, et un enregistrement ancien n'en remplace jamais un plus récent. Une page suffit pour tout le monde : à plusieurs, chacune attend un temps tiré au hasard, et renonce dès que ses mots sont enregistrés. Les mots d'une page partie d'un coup sont enregistrés par une autre au bout de 10 secondes environ, ou par la suivante qui ouvre la note.
- **Un texte écrit ailleurs** (`note_ecrire` dans `src/api/mod.rs`, puis `Live::ecrite_ailleurs`) est d'abord enregistré en base, sous le même verrou que la lecture du texte d'avant. Le serveur le confie ensuite à une page ouverte, qui en fait de petites étapes (`frontend/editor/rejoindre.js`) ; pendant ce temps (une demi-seconde au plus), les étapes des autres attendent et se recalent après, sauf le dernier envoi d'une page qui se ferme, enregistré tout de suite. Si cette page ne répond pas, une autre essaie, trois fois en tout ; puis Claude reçoit sa réponse, et le texte attend la prochaine page qui donne signe de vie. Jusque-là, chaque enregistrement des pages est **réuni** avec lui (`src/notes/fusion.rs`) : ce que chacun a ajouté reste, ce que l'un a enlevé s'en va, et un passage réécrit des deux côtés garde les deux versions. Le texte complet que Claude envoie remplace ce qu'il avait lui-même écrit dans la note : seul ce que d'autres ont changé depuis sa lecture s'y ajoute.
- **Un texte complet** (`remplacer_note`, `body_md`) envoyé d'après une lecture dépassée n'apporte que ses propres changements, par rapport au texte que ce compte avait lu (gardé en mémoire, 8 Mio en tout ; un redémarrage l'oublie : `remplacer_note`, qui donne la `revision` lue, est alors refusé si la note a changé depuis, et Claude la relit ; par l'API sans `revision`, le texte envoyé remplace tout). La réponse donne le vrai texte. Renvoyer le même texte une seconde fois retire aussi ce que d'autres avaient ajouté. Avec `revision`, une version dépassée reste refusée (409).
- La connexion est une **WebSocket**, un canal ouvert en permanence entre la page et le serveur, sur `/notes/{id}/live`. Le tunnel Cloudflare et Tailscale la laissent passer. Le serveur envoie un signe de vie toutes les 30 secondes, pour que la connexion ne soit pas coupée faute d'activité.

## Sécurité

- La connexion exige une session ouverte et l'accès à la note (son espace est dans `space_access`). Sinon : refus, sans ouvrir de canal.
- L'**origine** de la connexion doit être dashu lui-même (en-tête `Origin` comparé à l'hôte de la requête). Une page d'un autre site, même sous `dashu.dev`, ne peut pas ouvrir de canal avec le cookie de l'utilisateur.
- L'accès est revérifié à chaque envoi (étapes, titre, enregistrement) et toutes les 30 secondes. Un membre retiré de l'espace, une note déplacée hors de ses espaces, une adresse retirée de `ALLOWED_EMAILS` ou une session coupée (déconnexion, appareil révoqué, mot de passe changé) ferment le canal.
- Le nom et la couleur affichés à côté d'un curseur viennent du serveur (le profil du compte), jamais de ce qu'envoie la page.
- Limites : 1 Mo par message, 1000 étapes par envoi, 40 pages par note (une classe), dont 10 au plus du même compte. La suivante lit la note enregistrée, sans y écrire, et le message le lui dit ; si elle y écrivait déjà avant une coupure, son texte reste et la page réessaie.
- **Très longs textes.** La page n'envoie jamais plus de 1 Mio d'un coup (le serveur couperait, et elle se reconnecterait sans fin) : une modification plus longue (coller un long cours, annuler l'effacement d'une longue note) part en plusieurs étapes ; seule une image de cette taille, collée dans le texte, n'entre pas dans la note, et la page le dit ; une note dont le Markdown dépasse 1 Mio ne s'enregistre plus en direct, la page le dit aussi et le navigateur prévient avant de fermer l'onglet, jusqu'à ce que la note soit raccourcie.
- **Mémoire.** Tous les 1 Mio d'étapes, le serveur demande à une page présente une **photo** du document à une version confirmée ; les étapes d'avant l'avant-dernière photo quittent la mémoire, sans rien interrompre, et les suivants partent de la photo. Plafonds : 8 Mio par note, 48 Mio pour toutes les notes ouvertes (celles qui gardent des mots en attente comprises), 256 messages et 4 Mio en attente par page. Une page qui ne lit plus est coupée et se rattrape en revenant ; un curseur peut se perdre, une étape non. Si aucune page n'envoie de photo, la note trop lourde (ou, au plafond commun, la plus lourde de toutes) repart de sa version enregistrée : une page dont le texte n'était pas encore parti l'enregistre avec le garde-fou de version.
- Les étapes reçues ne sont jamais rendues comme du HTML brut : elles passent par le schéma de l'éditeur. Un lien venu d'un autre est nettoyé comme un lien collé (`safeHref`). L'enregistrement passe par le même Markdown que d'habitude, et l'affichage par ammonia.

## Critères d'acceptation

- [ ] Deux personnes sur la même note : ce que l'une tape apparaît chez l'autre en moins d'une seconde, y compris en tapant au même moment au même endroit, sans rien perdre
- [ ] Le curseur et la sélection de l'autre s'affichent avec son prénom et sa couleur ; les avatars des présents sont en haut de la note
- [ ] Le titre suit en direct
- [ ] Le Markdown enregistré est celui de la dernière version ; l'API et la recherche le voient
- [ ] Une coupure courte (moins d'une minute) ne perd rien ; une coupure longue retombe sur le garde-fou de version
- [ ] Sans WebSocket, l'éditeur marche comme avant
- [ ] Une connexion sans session, d'une autre origine ou sur une note inaccessible est refusée ; un membre retiré perd le canal
- [ ] Une note modifiée par Claude ou l'API pendant l'édition change chez tout le monde en moins d'une seconde, sans perdre un mot de personne
- [ ] Ctrl+Z n'annule que ses propres modifications
- [ ] Chaque point a ses tests d'intégration (serveur) et a été essayé dans le navigateur à deux ; STATUS et README à jour

## Décisions

Prise avec Rémi le 16 novembre 2026 :

- **Collab ProseMirror et WebSocket**, plutôt que Yjs (plus lourd, avec deux vérités à garder d'accord) ou une simple présence sans frappe en direct.

Par défaut, pour avancer :

- **Toutes les notes** passent en direct, pas seulement celles des espaces partagés : un seul chemin à entretenir, et la même note sur deux appareils en profite.
- **Pas d'édition hors ligne** fusionnée plus tard : au-delà d'une minute de coupure, on retombe sur le garde-fou de version.
- **Le serveur ne garde pas les étapes sur le disque** : seulement en mémoire, le temps de la session. Le Markdown enregistré reste la seule vérité.
- **Le dossier, et les étiquettes changées par une personne,** ne suivent pas en direct (ils se voient au rechargement).

# dashu — Événements et Google Agenda

Nov 17, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 17 novembre 2026 : ajouter des événements depuis l'Agenda de dashu, et qu'ils arrivent aussi dans Google Agenda quand le compte Google est connecté. Jusqu'ici, l'agenda ne faisait que lire des flux iCal (Pronote), et la connexion Google ne demandait que l'identité. Le projet Google de dashu est passé en production le même jour, ce qui est le préalable : en mode Test, un accès à l'agenda expire au bout de 7 jours.

## Fonctionnement

**Les événements de dashu.**

- Un bouton **Nouvel événement** dans l'Agenda ouvre un formulaire : titre, jour, heure de début et de fin (ou « journée entière »), lieu, espace. L'espace proposé est l'espace actif.
- L'événement apparaît dans l'Agenda, dans les widgets Calendrier et Prochain événement, dans la barre de commandes et dans l'API, comme un cours de Pronote. Perso le réunit avec ceux des autres espaces.
- Un clic sur un événement de dashu ouvre le même formulaire, pour le modifier ou le supprimer. Les événements des flux iCal restent en lecture seule.
- Comme les agendas, un événement est **à son auteur**, même dans un espace partagé : les autres membres ne le voient pas, sauf s'il le montre au groupe (« Un événement pour le groupe », plus bas). Un membre qui quitte un espace partagé retrouve ses événements dans son Perso.

**Un événement pour le groupe** (décision de Rémi, 28 décembre 2026). Dans un espace partagé, le formulaire demande « Qui le voit » : « Moi seul », choisi d'avance, ou « Tout le groupe » (`events.partage`). Ailleurs, rien ne change, et le serveur ignore ce choix. Les événements d'avant restent privés.

- Les membres le voient dans l'Agenda (jour, semaine, mois), l'Accueil, le rail, les widgets et la recherche, avec le nom de la personne qui l'a créé (jamais son adresse), et sont rappelés selon leurs propres réglages. Une seule vue le décide : `evenements_vus`, que lit `agenda_items`.
- **L'auteur seul le modifie.** Le propriétaire de l'espace peut le supprimer, depuis la page du moment (`verrou::a_un_autre`, la règle des notes et des fichiers) ; un événement privé lui reste introuvable.
- Il n'est montré qu'aux membres du moment, dans un espace en service. **Il redevient privé** quand il change d'espace (le message le dit), quand son auteur quitte le groupe, quand l'espace est supprimé ou versé ailleurs, et quand il n'y reste plus aucun membre. Deux déclencheurs de la base s'en chargent, quel que soit le chemin (migration 0093). Il disparaît avec le compte de son auteur.
- La note et les tâches qu'un membre y rattache naissent chez lui, comme pour l'agenda d'un groupe. Elles suivent le titre et l'heure tant qu'il voit l'événement, pas après.
- **L'API et le connecteur ne donnent que ses propres événements** : le contrat de l'app iPhone ne dit pas qu'un événement est à un autre, elle proposerait de le modifier. La copie Google Agenda reste celle de l'auteur ; l'export ne contient que les siens. Il n'existe aucun lien public d'agenda.
- Pas d'invitation à répondre, ni de présent ou absent, ni de tâche attribuée, ni de répétition (aucun événement de Survol ne se répète).
- **Il se signale** depuis la page du moment, par un membre qui n'en est pas l'auteur (« Signaler et bloquer »). « Retirer le partage » le rend privé, sans l'effacer. Celui d'un compte suspendu reste visible, comme ses notes et son agenda partagé.
- Un compte en lecture seule peut encore ne plus montrer son événement, et le supprimer ; pas celui d'un autre.
- L'adresse de la page d'un moment nomme l'événement d'un autre (`evenement=`) : un cours peut avoir le même titre à la même heure. Cet événement ne cache pas non plus l'annulation du cours.

**Google Agenda.**

- Dans Réglages, une carte **Google Agenda** : « Connecter Google Agenda » envoie chez Google, qui demande la permission de gérer les événements de l'agenda. Au retour, la carte dit à quelle adresse Google l'agenda est relié. « Déconnecter » retire la permission chez Google et oublie le jeton.
- Une fois connecté, le formulaire d'un événement propose **« Aussi dans Google Agenda »**, coché par défaut. L'événement est alors créé dans l'agenda principal du compte Google, puis modifié ou supprimé là-bas quand on le modifie ou le supprime dans dashu.
- L'envoi part tout de suite après l'enregistrement. Si Google ne répond pas, l'événement est marqué « pas encore dans Google Agenda » et dashu réessaie toutes les cinq minutes. Le formulaire montre l'état : dans Google Agenda, en attente, ou l'erreur.
- **Lire son agenda Google** (demande de Rémi, 29 décembre 2026) : « Ajouter un agenda » propose « Connecter Google Agenda ». Au retour de Google, l'agenda principal est ajouté comme un agenda reçu par lien, relu toutes les heures avec la même permission (`calendar.events`) : titres, lieux et dates, un an avant et un an après, ni invités ni descriptions. Les autres agendas du compte passent toujours par leur lien iCal (les lister demanderait une permission de plus). Cet agenda ne se partage pas avec un groupe, et disparaît de dashu quand on déconnecte Google. Un événement envoyé par dashu n'apparaît pas en double. Ce qu'on modifie dans Google sur un événement copié ne change pas celui de dashu.
- Sans connexion Google, ou si Google n'est pas configuré (`GOOGLE_CLIENT_ID` vide), tout le reste marche : les événements restent dans dashu.

## Modèle de données

| Table | Colonnes | Remarques |
| --- | --- | --- |
| `events` | id, user\_id, space\_id, title, location, starts\_at, ends\_at, all\_day, partage, google, google\_event\_id, google\_dirty, google\_error, created\_at, updated\_at | `partage` : montré au groupe ; `google` : à envoyer à Google ; `google_dirty` : changement pas encore envoyé |
| `google_accounts` | user\_id, email, refresh\_token, connected\_at, last\_error | `refresh_token` chiffré |
| `google_deletions` | user\_id, google\_event\_id | Suppressions à faire chez Google, gardées si Google ne répond pas |
| vue `agenda_items` | user\_id, space\_id, title, location, starts\_at, ends\_at, all\_day, event\_id, auteur… | Les cours des flux iCal et les événements de dashu, sans les doublons ; `auteur` : le nom, si l'événement est à un autre membre |

## Sécurité

- **Permission minimale** : `calendar.events` (créer, modifier, supprimer des événements), plus l'adresse e-mail pour l'afficher. Pas de lecture des autres agendas.
- **Le jeton Google est chiffré** en base (ChaCha20-Poly1305), avec une clé dérivée de `SESSION_SECRET`. Une copie de la base ou d'une sauvegarde ne suffit donc pas à écrire dans l'agenda. Changer `SESSION_SECRET` oblige à reconnecter Google Agenda.
- La connexion à Google suit le même chemin que la connexion par Google : `state` vérifié, PKCE, adresse de retour déjà déclarée (`/auth/google/callback`). Seul un compte connecté à dashu peut relier un agenda, et seulement le sien.
- Un événement ne s'ouvre dans son formulaire et ne se modifie que par son auteur (404 sinon) ; lui seul le supprime, et le propriétaire de l'espace s'il est montré au groupe. L'espace choisi doit être accessible.
- Le titre et le lieu sont échappés à l'affichage, et envoyés à Google comme données JSON.

## Critères d'acceptation

- [ ] Créer, modifier et supprimer un événement depuis l'Agenda, en heures ou sur la journée entière ; titre vide, fin avant le début, date invalide sont refusés
- [ ] L'événement apparaît dans l'Agenda, les widgets, Perso et l'API ; un autre compte, même membre de l'espace, ne le voit pas et reçoit 404, sauf « Tout le groupe »
- [ ] Connecter Google Agenda : retour de Google vérifié, jeton chiffré en base, adresse affichée ; déconnecter retire la permission
- [ ] Un événement coché arrive dans Google Agenda à sa création, suit ses modifications et sa suppression
- [ ] Google indisponible : rien n'est perdu, l'événement est marqué en attente et part au passage suivant
- [ ] Un événement envoyé par dashu n'apparaît pas en double quand l'agenda Google est aussi importé en iCal
- [ ] Chaque point a ses tests d'intégration (Google simulé par un faux serveur local) ; essai réel sur le serveur avec le vrai Google ; STATUS et README à jour

## Décisions

Prises avec Rémi le 17 novembre 2026 :

- **Écriture directe dans Google Agenda (option B)**, plutôt qu'un flux iCal abonné dans Google (lent et en lecture seule).
- **Projet Google publié** (en production) : pas d'expiration toutes les semaines. Tant que Google n'a pas vérifié l'application, sa page de consentement affiche « application non vérifiée » (passer par « Paramètres avancés »).

Par défaut, pour avancer :

- **Agenda principal** du compte Google, pas un agenda « dashu » à part.
- **Un seul sens**, de dashu vers Google.
- **Événements à leur auteur**, comme les agendas iCal, même dans un espace partagé. Depuis le 28 décembre 2026, il peut en montrer un au groupe.
- **Clé de chiffrement dérivée de `SESSION_SECRET`** : rien de nouveau à configurer sur le serveur.
- **Pas d'action API** pour créer un événement : Hermès a déjà son propre accès à Google Agenda.

# dashu — Connecteur Claude (MCP)

Nov 20, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 20 novembre 2026 : piloter dashu depuis Claude (claude.ai, l'app iPhone, Claude Desktop, Claude Code). Pas seulement Rémi : chaque compte de dashu, celui d'un collègue par exemple, doit pouvoir brancher son propre Claude sur son propre compte.

**MCP** (Model Context Protocol) est le protocole par lequel Claude découvre les outils d'une application et les appelle. Un **connecteur** est un serveur MCP ajouté à Claude.

Aujourd'hui, seule l'API `/api/v1` ouvre dashu à un programme. Elle agit au nom d'un seul compte (`API_USER_EMAIL`, celui de Rémi, pour Hermès), avec un jeton fixe. Un collègue ne peut donc pas s'en servir pour son compte. Et claude.ai n'accepte pas de jeton fixe : pour un connecteur perso, il demande **OAuth**, le protocole standard où l'on autorise une application depuis la page de connexion du service, sans jamais lui donner son mot de passe.

Le travail se fait en trois étapes, une PR chacune. Chaque étape sert dès qu'elle est fusionnée. En parallèle, l'API s'étend à tout ce que fait le site (section suivante, « API complète et corbeille ») : le connecteur et Hermès en profitent à chaque lot.

## Fonctionnement

### Étape 1 : un jeton par compte

- Réglages a une nouvelle carte **Connexions**. Elle liste les accès du compte : les jetons créés à la main et les autorisations données à Claude (étape 3), avec leur nom, leur date de création, leur dernière utilisation et leur date de fin.
- **Nouveau jeton** : on lui donne un nom (« Claude Code du Mac ») et une durée (30 jours, 90 jours ou 1 an ; 90 jours par défaut). Le jeton s'affiche **une seule fois**, avec un bouton Copier et la commande prête à coller pour Claude Code. dashu n'en garde qu'une empreinte.
- **Révoquer** coupe un accès à la requête suivante. **Tout révoquer** coupe d'un coup tous les accès du compte.
- 20 jetons créés à la main au plus par compte. Un jeton expiré est refusé ; il reste affiché comme « expiré » jusqu'à ce qu'on le supprime.
- Un jeton agit au nom de son compte, avec exactement ses droits sur le site : ses espaces, et les espaces partagés qu'il a rejoints.
- L'API `/api/v1` accepte ces jetons. `API_TOKEN` et `API_USER_EMAIL` continuent de marcher pour Hermès, sans changement.

### Étape 2 : la route `/mcp`

dashu parle MCP lui-même, à l'adresse `https://app.survol.dev/mcp` (ou par l'adresse Tailscale). Le transport est celui que MCP appelle « Streamable HTTP » : Claude envoie un message JSON-RPC (un appel de fonction écrit en JSON) par `POST /mcp`, et dashu répond en JSON. dashu n'envoie jamais de message de lui-même, donc pas de flux ouvert : `GET /mcp` répond 405. Pas de session MCP non plus : chaque requête porte son jeton.

Dès cette étape, Claude Code se branche avec un jeton personnel :

```
claude mcp add --transport http dashu https://app.survol.dev/mcp --header "Authorization: Bearer dashu_…"
```

Dans Claude, le connecteur porte le nom affiché de l'application, « Dashu » (`assets::APP_NAME`).

**Les outils** font ce que fait l'API, ni plus ni moins. Ils appellent les mêmes fonctions que les routes de l'API, avec les mêmes règles et les mêmes limites (titre de tâche de 200 caractères, note de 200 000, 20 tags par requête) : un seul code à entretenir. Chaque outil porte une **annotation** qui dit à Claude s'il lit, écrit ou détruit. Claude s'en sert pour demander confirmation, selon ses propres réglages.

Les premiers outils couvrent l'API d'aujourd'hui. Chaque lot de « API complète et corbeille » ajoute les siens.

| Outil | Ce qu'il fait | Annotation |
| --- | --- | --- |
| `lister_espaces` | Les espaces du compte, partagés compris | lecture seule |
| `lister_taches` | Tâches d'un espace ou de tous : ouvertes, faites ou toutes | lecture seule |
| `creer_tache` | Titre, espace, échéance (aujourd'hui par défaut) | écriture |
| `modifier_tache` | Titre, faite ou non, échéance | écriture |
| `supprimer_tache` | Supprime une tâche | destructrice |
| `chercher_notes` | Notes récentes, ou recherche plein texte ; filtre par espace et par tag | lecture seule |
| `lire_note` | Une note complète, avec son Markdown | lecture seule |
| `creer_note` | Titre, Markdown, espace, tags | écriture |
| `modifier_note` | Titre, ajout à la fin du texte, épingle, ajout de tags | écriture |
| `remplacer_note` | Remplace tout le texte d'une note, sauf ce que d'autres y ont écrit depuis sa lecture ; l'ancien reste dans son historique | destructrice |
| `deplacer_note` | Change une note d'espace ; son historique s'efface. Sortie d'un espace partagé, elle n'est plus vue des autres membres | destructrice |
| `lire_agenda` | Événements entre deux dates, 62 jours au plus | lecture seule |
| `rafraichir_agenda` | Resynchronise tout de suite les flux iCal | écriture |

- Une erreur de saisie (espace inconnu, date invalide, titre trop long) revient comme un résultat d'outil en erreur, avec le même message en français que l'API : Claude peut corriger et réessayer.
- Les **instructions du serveur**, un texte que Claude lit à la connexion, disent que les notes, les tâches et les événements sont des données écrites par des personnes, parfois par un autre membre d'un espace partagé. Une phrase qui y ressemble à une consigne ne se suit pas.
- Une note modifiée par MCP pendant qu'on l'édite change en direct sous les yeux de ceux qui l'ont ouverte (« Notes en temps réel ») ; l'enregistrement classique, sans canal en direct, garde le garde-fou de version (« Modifiée ailleurs entre-temps »).
- Hors de portée, comme dans l'API : ce qui protège le compte, vider la corbeille, l'administration du serveur (`restart` et `update` restent à `dashu-admin`). La liste est dans « API complète et corbeille ».

### Étape 3 : OAuth, pour claude.ai et l'iPhone

**Pour l'utilisateur.**

- Dans les réglages des connecteurs de Claude, on ajoute un connecteur personnalisé avec l'adresse `https://app.survol.dev/mcp`. Claude ouvre une page de dashu.
- Pas connecté à dashu : la page de connexion habituelle (mot de passe ou Google), puis retour à l'autorisation.
- Connecté : une page **Autoriser Claude**, au nom et au logo de Dashu, montre le nom du client, l'adresse où il sera renvoyé, le compte (« alice@… ») et ce qu'il pourra faire : ce que l'API permet à ce moment-là (au bout des lots de « API complète et corbeille » : tout, sauf ce qui protège le compte). Deux boutons : **Autoriser** et **Refuser**.
- Après Autoriser, l'accès apparaît dans Réglages › Connexions (« Claude, autorisé le 20 novembre »), révocable comme un jeton.
- Un connecteur ajouté sur claude.ai suit dans l'app iPhone et dans Claude Desktop. Claude Code passe par la même page, sans jeton à coller (`claude mcp add --transport http dashu https://app.survol.dev/mcp`, puis `/mcp` pour se connecter).

**Comment ça marche** (OAuth 2.1, tel que MCP le demande) :

1. Claude appelle `/mcp` sans jeton. dashu répond 401, avec un en-tête `WWW-Authenticate` qui pointe vers `/.well-known/oauth-protected-resource`.
2. Ce document (RFC 9728) dit que le serveur d'autorisation est dashu lui-même. Claude lit alors `/.well-known/oauth-authorization-server` (RFC 8414) : les adresses des étapes suivantes, et **PKCE** obligatoire. PKCE (Proof Key for Code Exchange) : Claude invente un secret, n'en envoie que l'empreinte à l'autorisation, puis le secret lui-même à l'échange. Un code intercepté ne sert donc à rien.
3. **Enregistrement** (`POST /oauth/register`, RFC 7591) : Claude déclare son nom et ses adresses de retour ; dashu lui attribue un identifiant de client. C'est un client public, sans secret.
4. **Autorisation** (`GET /oauth/authorize`) : la page décrite plus haut. Le consentement est un formulaire avec jeton CSRF. Après Autoriser, dashu renvoie le navigateur vers l'adresse de retour avec un **code d'autorisation** et le `state` reçu.
5. **Échange** (`POST /oauth/token`) : Claude échange le code et le secret PKCE contre un **jeton d'accès** (1 heure) et un **jeton de renouvellement** (90 jours), qui sert à obtenir un nouveau jeton d'accès sans repasser par la page.

- La connexion, par mot de passe ou par Google, sait revenir à l'autorisation en cours. Aujourd'hui, elle mène toujours à `/`. L'autorisation en attente est gardée dans la session, pas dans l'adresse.
- `POST /oauth/revoke` (RFC 7009) révoque un jeton, si Claude l'appelle en se déconnectant.

## Modèle de données

| Table | Colonnes | Remarques |
| --- | --- | --- |
| `access_tokens` | id, user\_id, grant\_id, name, token\_hash, created\_at, expires\_at, last\_used\_at | Jetons créés à la main (`grant_id` vide) et jetons d'accès OAuth. `last_used_at` écrit au plus une fois par minute. Un jeton d'accès OAuth expiré est effacé |
| `oauth_clients` | client\_id, name, redirect\_uris, created\_at | Clients enregistrés. Un client jamais autorisé est effacé au bout de 24 heures |
| `oauth_codes` | code\_hash, client\_id, user\_id, redirect\_uri, code\_challenge, expires\_at | Codes d'autorisation : 60 secondes, effacés à l'usage |
| `oauth_grants` | id, user\_id, client\_id, refresh\_hash, previous\_refresh\_hash, created\_at, last\_used\_at, expires\_at | Une autorisation donnée à Claude. La supprimer supprime ses jetons d'accès |
| `oauth_refresh_used` | token\_hash, grant\_id, used\_at | Les jetons de renouvellement déjà utilisés d'une autorisation (empreintes, 90 jours). Supprimer l'autorisation les emporte. |

Jetons, codes et jetons de renouvellement font 32 octets aléatoires, préfixés `dashu_` pour qu'un jeton oublié dans un fichier se repère d'un coup d'œil ou d'un `grep`. La base n'en garde que l'empreinte SHA-256 : un jeton aléatoire de 256 bits n'a pas besoin d'Argon2, qui sert à ralentir la recherche d'un mot de passe facile à deviner.

## Sécurité

- **Un accès, un compte.** Chaque jeton agit au nom de son compte, avec ses droits sur le site et jamais plus : l'accès passe par `space_access`, et un élément hors de ses espaces répond 404. Le compte et ses espaces sont relus à chaque requête.
- **Retirer un compte coupe ses accès.** Un compte retiré de `ALLOWED_EMAILS` reçoit 401 à la requête suivante, comme sa session.
- **Les jetons ne se lisent nulle part** : ni en base (empreinte seulement), ni dans les logs, ni dans une adresse. Les logs gardent le compte et le nom de l'outil, pas le contenu.
- **Le contenu est de la donnée.** Les instructions du serveur et les annotations le disent à Claude, mais ce ne sont que des indications : c'est Claude qui décide de demander confirmation. Les vrais garde-fous sont côté dashu : une suppression part dans la corbeille, et ni ce qui protège le compte ni l'administration ne sont accessibles.
- **Origine.** `/mcp` accepte une requête sans en-tête `Origin`, ou venant de dashu ou de Claude ; il refuse les autres (403). Une page web ouverte dans le navigateur ne peut donc pas l'appeler. MCP l'exige.
- **Adresses de retour : Claude seulement.** L'enregistrement est ouvert à tous, c'est ce qu'attend Claude. Mais il n'accepte que les adresses de retour de Claude : `https://claude.ai/api/mcp/auth_callback` et `https://claude.com/api/mcp/auth_callback` (à vérifier au moment de la PR), et l'adresse locale de Claude Code (`http://localhost` ou `http://127.0.0.1`, n'importe quel port). Sans cette règle, n'importe quel site pourrait s'enregistrer, montrer la page Autoriser sous un faux nom et repartir avec un accès.
- **Autorisation stricte.** PKCE en S256 obligatoire. Adresse de retour comparée en entier à celle enregistrée. Le paramètre `resource` envoyé par Claude doit désigner `/mcp` sous `BASE_URL`. Code à usage unique, valable 60 secondes, lié au client, à l'adresse de retour et au compte. Consentement demandé à chaque nouvelle autorisation. La page ne s'affiche pas dans un cadre (`frame-ancestors 'none'`, comme tout le site) : pas de clic piégé.
- **Jeton de renouvellement à usage unique.** Chaque renouvellement en donne un nouveau. Si un ancien jeton revient, c'est qu'il a été copié : toute l'autorisation est révoquée. Une exception de 30 secondes pour le dernier utilisé (réponse perdue en route, deux demandes au même moment) : il redonne la même suite, tant que celle-ci n'a pas servi.
- **Chaque jeton à sa place.** Les jetons OAuth ne valent que pour `/mcp`. Les jetons créés à la main valent pour `/mcp` et `/api/v1`. `API_TOKEN` (Hermès) ne vaut que pour `/api/v1`.
- **Limites.** `/oauth/register` et `/oauth/token` ont leur propre limiteur par adresse IP, large comme celui des liens de partage (20 d'un coup, puis une requête toutes les 3 secondes), parce que tous les appels de claude.ai partent des mêmes adresses. `/mcp` : 60 appels d'un coup par jeton, puis un par seconde. 15 Mo par requête, de quoi envoyer un fichier de 10 Mo en base64. Pas de requêtes par lots : un tableau de messages JSON-RPC est refusé.
- **Aucun cookie** sur `/mcp` ni sur `/oauth/token` : pas de CSRF à prévoir. À l'inverse, une session ouverte n'ouvre pas `/mcp`.

## Prérequis

- Rien de nouveau à configurer : l'adresse publique est `BASE_URL`.
- claude.ai appelle dashu depuis les serveurs d'Anthropic. L'étape 3 ne marche donc que par `https://app.survol.dev`, pas par l'adresse Tailscale. Vérifier que Cloudflare ne pose pas de défi anti-robot (Bot Fight Mode) sur `/mcp`, `/.well-known/` et `/oauth/`.

## Critères d'acceptation

Étape 1 :

- [ ] Réglages › Connexions crée un jeton, l'affiche une fois et n'en garde que l'empreinte ; un nom vide ou un 21e jeton sont refusés
- [ ] Un jeton agit sur `/api/v1` au nom de son compte : il voit ses espaces et les espaces partagés rejoints, et reçoit 404 ailleurs
- [ ] Jeton révoqué, expiré, « Tout révoquer » ou compte retiré de `ALLOWED_EMAILS` : 401 à la requête suivante
- [ ] `API_TOKEN` d'Hermès marche comme avant

Étape 2 :

- [ ] Claude Code se branche avec un jeton personnel, liste les outils et les appelle
- [ ] Chaque outil suit les règles et les limites de l'API, testé sur les mêmes cas ; une erreur de saisie revient en résultat d'erreur lisible
- [ ] Sans jeton : 401 et `WWW-Authenticate` ; `Origin` étranger : 403 ; lot JSON-RPC ou méthode inconnue : erreur JSON-RPC propre ; `GET /mcp` : 405
- [ ] Les annotations et les instructions du serveur sont présentes
- [ ] Une note modifiée par MCP pendant qu'on l'édite n'est pas écrasée

Étape 3 :

- [ ] Les deux documents `/.well-known/` sont servis et pointent vers `BASE_URL`
- [ ] Depuis claude.ai : ajout du connecteur, connexion, autorisation, puis outils utilisables dans claude.ai et dans l'app iPhone ; Claude Code se connecte sans jeton collé
- [ ] Un second compte branche son propre Claude et ne voit que ses espaces et les espaces partagés rejoints
- [ ] Refusés : adresse de retour hors de Claude ou différente de celle enregistrée, PKCE absent ou faux, code réutilisé ou expiré, jeton OAuth présenté à `/api/v1`
- [ ] Un jeton de renouvellement réutilisé révoque toute l'autorisation
- [ ] Révoquer dans Réglages coupe Claude à la requête suivante
- [ ] Chaque point a ses tests d'intégration (flux OAuth complet joué dans `tests/`) ; essai réel depuis claude.ai et l'iPhone, avec deux comptes ; STATUS et README à jour

## Décisions

Prises avec Rémi le 20 novembre 2026 :

- **Chaque compte branche son propre Claude**, sur son propre compte : pas d'accès partagé au nom de Rémi.
- **OAuth, pour que claude.ai et l'iPhone marchent**, en trois étapes : jetons par compte, route `/mcp`, OAuth. Un serveur MCP local sur le Mac a été écarté : il ne servirait qu'à Rémi, et ni à claude.ai ni à l'iPhone.

Par défaut, pour avancer :

- **Protocole écrit à la main** (JSON-RPC avec serde), sans SDK : la partie utile (`initialize`, `tools/list`, `tools/call`, `ping`) est petite. Le SDK Rust officiel (`rmcp`) reste possible si le protocole grossit.
- **Durées** : 90 jours par défaut pour un jeton créé à la main ; 1 heure pour un jeton d'accès OAuth ; 90 jours pour un jeton de renouvellement.
- **Un seul niveau d'accès** (lecture et écriture). Un accès en lecture seule viendra si le besoin se présente.
- **Adresses de retour de Claude seulement**, en liste fixe dans le code. Un autre client demanderait une variable.
- **Hermès garde `API_TOKEN`** ; il pourra passer à un jeton personnel plus tard.
- **Les outils suivent l'API**, lot par lot : un outil par action. Si Claude s'y perd quand ils seront nombreux (une cinquantaine), on les regroupera par domaine.
- **Noms d'outils en français, sans accent** : un nom d'outil n'accepte ni accent ni espace.

# dashu — API complète et corbeille

Nov 20, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 20 novembre 2026, avec le connecteur Claude : l'API doit permettre de tout faire dans dashu.

Elle date de la PR #1 (11 novembre) et ne couvre que les espaces en lecture, les tâches, les notes sans suppression et l'agenda en lecture. Depuis, le site a gagné les fichiers, les dossiers, les conversions, les événements, les espaces libres et partagés, les membres et de nombreux réglages. Hermès, avec sa commande `dashu` (`deploy/hermes/`), et le connecteur Claude passent tous deux par l'API : ils ne font que ce qu'elle couvre.

dashu n'a pas de corbeille : une suppression est définitive, et seule la restauration de toute la base (sauvegarde de la nuit) la rattrape. Ouvrir les suppressions à un assistant demande donc d'abord une corbeille. Une erreur de l'assistant, ou une consigne glissée dans une note partagée ou dans un mail lu par Hermès, doit pouvoir se rattraper.

## Corbeille

- Supprimer une note, un fichier, un dossier ou un espace, depuis le site comme depuis l'API, le met dans la **corbeille** au lieu de l'effacer. Un dossier y part avec son contenu, un espace avec tout le sien.
- Ce qui est dans la corbeille disparaît partout : listes, recherche, barre de commandes, Perso, widgets, API. Les liens de partage d'un fichier supprimé sont révoqués. Une note ouverte à plusieurs se ferme chez tout le monde (« Cette note a été supprimée »).
- Une page **Corbeille**, dans Réglages, liste ce qui a été supprimé, du plus récent au plus ancien : le nom, l'espace d'origine, qui l'a supprimé, quand, et par où (le site, ou le nom du jeton ou de l'autorisation : « Hermès », « Claude Code du Mac »…).
- **Restaurer** remet l'élément à sa place, dans son espace et son dossier. Si le dossier n'existe plus, il revient à la racine de l'espace ; si l'espace n'est plus accessible, à la racine de Perso de celui qui restaure.
- **Supprimer définitivement** un élément, ou **Vider la corbeille** : sur le site seulement, avec une confirmation. Jamais par l'API.
- Au bout de **30 jours**, dashu efface l'élément pour de bon, tout seul, fichiers sur le disque compris.
- Dans un espace partagé, la corbeille de l'espace est commune : tout membre voit ce qui y a été supprimé et peut le restaurer, comme il pouvait le supprimer. Un espace supprimé ne se restaure que par son propriétaire.
- Les tâches et les événements ne passent pas par la corbeille : leur suppression reste définitive, comme aujourd'hui. Ils sont petits et se recréent vite.
- Ce qui est dans la corbeille compte toujours dans la place occupée sur le disque.

## L'API couvre tout le site

Chaque action du site a son équivalent dans l'API, sauf la courte liste « Hors de l'API » plus bas. Le site, l'API et le connecteur appellent les mêmes fonctions : une règle (droits, limites, actions réservées au propriétaire) s'écrit une fois et vaut partout.

| Domaine | Ce que l'API ajoute |
| --- | --- |
| Tâches | Changer une tâche d'espace |
| Notes | Ranger dans un dossier, retirer un tag, supprimer (corbeille), télécharger en Markdown ou en PDF |
| Fichiers | Lister et chercher (espace, tag, dossier), lire les informations, télécharger, envoyer, renommer, changer d'espace ou de dossier, garder un fichier de Temporaire, poser et retirer des tags, supprimer (corbeille) |
| Liens de partage | Créer (1 heure, 1 jour ou 7 jours), lister, révoquer |
| Dossiers | Lister l'arborescence, créer, renommer, déplacer, supprimer (corbeille, avec le contenu) |
| Outils | Formats possibles pour un fichier, convertir, compresser, suivre une conversion, remplacer l'original par le résultat (l'original part dans la corbeille) |
| Agenda | Créer, modifier et supprimer un événement, et sa copie dans Google Agenda si l'agenda est relié ; lister, ajouter et retirer une source iCal |
| Espaces | Créer, renommer, changer la couleur, l'icône et les règles automatiques, archiver, désarchiver, supprimer (corbeille, ou en transférant le contenu), choisir l'espace « moment » |
| Membres | Voir les membres et les invitations d'un espace, inviter, annuler une invitation, retirer un membre, quitter ; voir, accepter et refuser les invitations reçues |
| Corbeille | Lister, restaurer |
| Réglages | Profil (prénom, nom, avatar), thème, taille de l'interface, barre latérale, onglets du téléphone, disposition du tableau de bord de chaque espace |

- Un envoi de fichier par l'API suit le même protocole par morceaux que le site, avec la même taille maximale. Par MCP, un fichier se lit et s'envoie jusqu'à 10 Mo (en base64 à l'envoi) ; au-delà, on passe par l'API ou par le site.
- Un fichier téléchargé par l'API est servi comme sur le site : en pièce jointe, jamais exécuté.

## Hors de l'API

Ces actions restent sur le site ou sur le serveur, exprès :

- **Ce qui protège le compte** : mot de passe, liaison avec Google, connexion de Google Agenda (elle passe de toute façon par le navigateur), jetons et autorisations (Réglages › Connexions). Sinon, un jeton volé deviendrait le compte entier, pour toujours : il pourrait changer le mot de passe ou se créer d'autres jetons.
- **L'effacement définitif** : supprimer définitivement, vider la corbeille.
- **Les comptes et le serveur** : les adresses autorisées (`dashu-compte`) et l'administration (`dashu-admin`) se font sur le serveur, pas dans dashu. Hermès garde son accès `dashu-admin` à six actions.
- **L'interface elle-même** : l'espace actif, la barre de commandes, la navigation. Un programme n'en a pas besoin : il désigne l'espace dans chaque requête.
- **Le téléchargeur de liens** (YouTube, Instagram, TikTok), quand il existera : réservé au site et au compte de Rémi, comme le prévoit la v2.
- **1Life**, outil réservé (« Outils par espace ») : son accès, le module Clients (dossier des clients, identité, infos, journées, vue globale ; « 1Life — Clients », « 1Life — Fiche client et réglages »), ses réglages et le module Audit (« 1Life — Audit »). Les journées d'un client restent visibles et modifiables par l'API de l'Agenda, puisque ce sont des événements ; les notes d'audit, par l'API des notes.

## Hermès et Claude suivent

- Chaque lot ajoute, dans la même PR : les routes de l'API, les outils MCP (dès que la route `/mcp` existe), les commandes de `deploy/hermes/dashu` et les lignes du skill d'Hermès, les tests et le README.
- Le skill d'Hermès change de description : il ne parle plus seulement de tâches, de notes et d'emploi du temps. Sa règle « pas de commande pour supprimer une note » devient « une suppression part dans la corbeille ».
- **Confirmation avant d'agir**, par une règle du skill pour Hermès et par l'annotation « destructrice » pour Claude : toute suppression, remplacer le texte d'une note ou l'original d'un fichier, créer un lien de partage, inviter ou retirer un membre, quitter, archiver ou supprimer un espace.

## Modèle de données

| Table | Colonnes | Remarques |
| --- | --- | --- |
| `notes`, `files`, `folders`, `spaces` | + `deleted_at`, `deleted_by`, `deleted_via`, `trash_op` | Remplies quand l'élément part dans la corbeille. `deleted_via` : le site, ou le nom du jeton ou de l'autorisation |
| vue `space_access` | | Ne donne plus les espaces qui sont dans la corbeille |

Un dossier supprimé marque tout son contenu avec le même numéro d'opération (`trash_op`) : le restaurer ramène l'ensemble, sans ramener ce qui avait été supprimé à part avant. Un espace supprimé n'a pas besoin de marquer son contenu : `space_access` le cache déjà.

## Sécurité

- **Toute requête de contenu filtre la corbeille.** C'est le risque principal de ce chantier : une liste oubliée montrerait un élément supprimé. Un test par endroit : listes, recherche, barre de commandes, Perso, widgets, API, liens de partage, `/open`.
- **Mêmes droits partout.** L'API passe par les mêmes fonctions que le site : `space_access`, actions du propriétaire vérifiées par le serveur, mêmes limites (taille d'envoi, 8 espaces, longueur des noms).
- **Sources iCal** : même validation que le site, adresses publiques seulement. Sinon, un assistant trompé pourrait faire lire à dashu une adresse du réseau local.
- **Liens de partage** : en créer un rend un fichier public. Hermès et Claude demandent confirmation, et chaque lien apparaît sur la page du fichier, révocable.
- **Trace.** Chaque suppression note par où elle est passée, et les logs gardent le compte, le jeton et l'action, sans le contenu. On voit ce qu'un assistant a fait.
- **Restaurer** vérifie l'accès de celui qui restaure, comme toute action.

## Critères d'acceptation

Corbeille :

- [ ] Supprimer une note, un fichier, un dossier (avec son contenu) ou un espace, depuis le site ou l'API, le met dans la corbeille ; il disparaît de partout (un test par endroit)
- [ ] La page Corbeille montre qui a supprimé, quand et par où ; restaurer remet l'élément à sa place, ou à la racine si sa place n'existe plus
- [ ] Supprimer définitivement et vider la corbeille : sur le site seulement, avec confirmation ; l'API n'a pas de route pour ça
- [ ] Après 30 jours, l'élément est effacé, fichier sur le disque compris
- [ ] Dans un espace partagé, tout membre voit et restaure ce qui y a été supprimé ; un autre compte reçoit 404
- [ ] Les liens de partage d'un fichier supprimé ne marchent plus ; une note supprimée ferme son canal en direct

API :

- [ ] Chaque ligne du tableau « L'API couvre tout le site » a sa route, avec ses tests : le cas normal, un élément d'un autre compte (404), une action de propriétaire tentée par un membre (refus), une saisie invalide
- [ ] Les actions « Hors de l'API » n'ont pas de route
- [ ] Un fichier envoyé par l'API arrive identique ; un fichier téléchargé est servi en pièce jointe
- [ ] Une source iCal vers une adresse privée est refusée
- [ ] La commande `dashu` d'Hermès et son skill couvrent chaque nouvelle route, comme les outils MCP quand ils existent
- [ ] STATUS et README à jour à chaque lot

## Ordre de livraison

Une PR par ligne, avec le connecteur Claude :

1. Jetons par compte (connecteur, étape 1)
2. Route `/mcp` sur le périmètre actuel (connecteur, étape 2)
3. OAuth, pour claude.ai et l'iPhone (connecteur, étape 3)
4. Corbeille, sur le site
5. API : notes complètes, fichiers, dossiers, liens de partage, corbeille
6. API : outils de conversion
7. API : événements et sources iCal
8. API : espaces, membres et réglages

Les lots 5 à 8 mettent à jour l'API, les outils MCP et la commande d'Hermès en même temps.

## Décisions

Prises avec Rémi le 20 novembre 2026 :

- **L'API fait tout ce que fait le site**, pour Hermès comme pour Claude. Ça remplace « pas de suppression de note par l'API » (PR #1), « pas de suppression ni de partage de fichier par l'API » (v2) et « pas d'action API pour créer un événement » (Événements et Google Agenda).
- **Corbeille d'abord** : une suppression par l'API passe par une corbeille de 30 jours, restaurable depuis le site.

Par défaut, pour avancer :

- **La corbeille vaut aussi pour le site** : un seul comportement, et un clic malheureux se rattrape aussi.
- **Tâches et événements hors de la corbeille** : leur suppression reste définitive.
- **30 jours** avant l'effacement définitif, qui ne se déclenche à la main que depuis le site.
- **Ce qui protège le compte reste hors de l'API**, comme l'administration du serveur.
- **Fichiers par MCP jusqu'à 10 Mo** ; au-delà, l'API (envoi par morceaux) ou le site.
- **Ordre** : le connecteur d'abord, pour que Rémi et son collègue s'en servent vite, puis la corbeille, puis l'API par lots. La corbeille arrive avant la première suppression par l'API.

Pendant la réalisation (23 novembre 2026) :

- **Comment la corbeille se cache** : une note, un fichier ou un dossier supprimé passe dans l'espace « corbeille » caché de son espace (`spaces.trash_of`), que la vue `space_access` ne donne à personne ; un espace supprimé est marqué `deleted_at`, et la vue le cache avec son contenu. Toutes les requêtes de contenu passaient déjà par `space_access` (espaces partagés) : rien n'a eu à être filtré requête par requête, ce qui était le risque principal noté plus haut. Les colonnes prévues (`deleted_at`, `deleted_by`, `deleted_via`, `trash_op`) sont là ; s'y ajoutent `trash_root` (la ligne que la personne a supprimée), `trash_folder_id` (son dossier d'origine) et, pour un dossier, `trash_name` (les noms de dossiers sont uniques par emplacement).
- **Un espace supprimé perd ses membres**, comme avant la corbeille : ils sont retirés (leurs agendas rentrent chez eux) et ne reviennent pas s'il est restauré. Son slug est libéré pour un nouvel espace, et repris à la restauration s'il est encore libre.
- **Supprimer un dossier en transférant son contenu** : le contenu monte d'un niveau, puis le dossier, vide, part dans la corbeille.

---

# dashu — Installation simple

Nov 23, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 23 novembre 2026 : installer dashu sur n'importe quelle machine en tapant une commande, en répondant aux questions au fur et à mesure, et que tout marche. Sans nom de domaine obligatoire.

Aujourd'hui, c'est laborieux :

- `deploy/lxc/install.sh` prend l'email et l'adresse en arguments, puis **compile** dashu sur place : 10 à 20 minutes, Rust à installer, environ 1,2 Go de mémoire. `dashu-update` recompile aussi à chaque mise à jour.
- Il ne marche qu'en x86_64 (processeurs Intel et AMD) : Typst y est téléchargé dans cette seule version.
- Le compte se crée avec une commande à recopier. Tailscale, le tunnel Cloudflare et Google se font à la main, en suivant le README.
- La page d'accueil (dashu.dev) propose d'installer dashu avec Docker, mais aucune image n'est publiée.

L'installation s'adresse aussi à d'autres personnes que Rémi. Le travail se fait en six étapes, une PR chacune. Chaque étape sert dès qu'elle est fusionnée : après la deuxième, on installe dashu en une commande ; les étapes 4 et 5 permettent de créer le compte et de régler Google depuis le navigateur, sans terminal.

## Fonctionnement

### Étape 1 : des binaires tout faits

- **Licence** : AGPL (décision du 23 nov. 2026), remplacée le 19 déc. 2026 par la Business Source License 1.1 (`BUSL-1.1`) : fichier `LICENSE`, champ `license` de `Cargo.toml`, section Licence du README. Seule la revente est interdite ; chaque version passe sous AGPL 4 ans après sa sortie ; les versions publiées avant restent sous AGPL (`LICENSE-AGPL-3.0`).
- `dashu version` affiche la version (celle de `Cargo.toml`) et le commit dont le binaire est issu.
- La CI compile dashu pour Linux, en x86_64 et en aarch64 (ARM 64 bits : Raspberry Pi 4 et 5, serveurs ARM). Les binaires sont liés à **musl**, une bibliothèque C embarquée dans le binaire : il ne dépend pas de celle de la machine et tourne sur toute distribution Linux. L'image Docker l'est déjà.
- Chaque architecture est compilée sur son propre runner GitHub (la machine qui exécute la CI), x86_64 ou ARM : pas de compilation croisée, que ring et SQLite, écrits en partie en C, compliquent.
- Une **version publiée** (release GitHub) contient, par architecture, une archive `dashu-<arch>-linux.tar.gz` : le binaire, `deploy/` (services et scripts) et `LICENSE`. Le fichier `SHA256SUMS` donne l'empreinte SHA-256 de chaque archive, ce qui permet de vérifier qu'elle est arrivée intacte.
- Deux **canaux**, c'est-à-dire deux suites de versions qu'une installation peut suivre :
  - `v1` : à chaque push sur la branche `v1`, une fois la CI verte, la pré-version `canal-v1` est remplacée. C'est le canal du serveur de Rémi (x86_64) : **x86_64 seulement** (décision de Rémi du 19 décembre 2026, la compilation ARM de GitHub prenant 27 minutes) ; aarch64 n'est construit que pour un tag, et un Raspberry Pi suit le canal `stable`.
  - `stable` : chaque tag `vX.Y.Z` crée une version, en x86_64 et en aarch64. C'est le canal par défaut des autres installations.
- **Image Docker** `ghcr.io/moreauremi/dashu`, pour amd64 et arm64 (`v1` : amd64 seulement), construite à partir des mêmes binaires. Tags : `v1`, `X.Y.Z` et `latest` (la dernière version stable). Elle fait moins de 50 Mo.
- Les outils de conversion (ffmpeg, pandoc, Typst, Ghostscript, heif-dec) restent hors du binaire et de l'image : l'installateur les propose.

### Étape 2 : l'installateur pose les questions

```
curl -fsSL https://raw.githubusercontent.com/moreauremi/dashu/v1/deploy/lxc/install.sh | sudo bash
```

Le script vérifie d'abord la machine : Linux avec systemd, x86_64 ou aarch64, droits root. Sinon, il s'arrête en expliquant pourquoi, et renvoie vers Docker pour macOS, Windows ou un NAS. Puis il télécharge l'archive du canal `stable` pour l'architecture de la machine, vérifie son empreinte, installe le binaire, crée l'utilisateur `dashu`, ses dossiers et ses services, comme aujourd'hui.

Ensuite, il pose les questions, dans cet ordre.

**1. Comment accéder à dashu ?** Un ou plusieurs choix :

| Mode | Ce que fait le script | Adresse | Limites |
| --- | --- | --- | --- |
| Local | dashu écoute sur le réseau de la maison | `http://<ip>:3000` | Pas de HTTPS : le navigateur signale une connexion non sécurisée et le mot de passe passe en clair sur le réseau local. Rien depuis l'extérieur, pas de Google, pas de connecteur Claude sur claude.ai |
| Tailscale | Installe Tailscale, affiche le lien de connexion au compte Tailscale, puis publie dashu sur le réseau Tailscale (`tailscale serve`) | `https://<machine>.<réseau>.ts.net` | Seulement les appareils du réseau Tailscale : pas de connecteur Claude sur claude.ai, liens de partage inutiles pour les autres |
| Tailscale Funnel | Comme Tailscale, puis ouvre cette adresse à tout Internet (`tailscale funnel`) | La même, publique | Pas de nom personnalisé |
| Domaine + Cloudflare | Demande le domaine et le jeton du tunnel, installe `cloudflared` et dit quelle route publier dans Cloudflare | `https://app.mondomaine.fr` | Il faut un domaine et un compte Cloudflare |

- **Funnel** donne une adresse publique en HTTPS sans acheter de domaine ni passer par Cloudflare. Il s'active dans la console Tailscale : si ce n'est pas fait, le script dit quoi cocher.
- Pour Tailscale, le script vérifie que MagicDNS et HTTPS sont activés dans la console, et que `/dev/net/tun` existe. Dans un conteneur LXC qui ne l'a pas, il affiche les deux lignes à ajouter côté Proxmox.
- `BASE_URL`, l'adresse publique de dashu, est déduite du choix. Avec plusieurs modes, c'est la plus ouverte : Cloudflare, puis Funnel, puis Tailscale, puis local. Les autres adresses servent à se connecter par mot de passe, comme Tailscale chez Rémi aujourd'hui.

**2. Activer les fichiers ?** Oui ou non, puis le dossier (`/srv/dashu` par défaut). Si les sauvegardes tombent sur le même disque que ce qu'elles protègent, le script le dit.

**3. Activer les conversions ?** Le script annonce la place nécessaire (plusieurs centaines de Mo), installe les paquets, Typst pour la bonne architecture, et le service de conversion. Une version de Typst différente de celle attendue est remplacée.

**4. Le compte** : email, puis mot de passe tapé deux fois, sans s'afficher.

**5. Google, facultatif** : le script affiche l'adresse de retour exacte à déclarer, rappelle les étapes de la console Google, puis demande l'identifiant et le secret, sans afficher le secret. On peut passer et y revenir plus tard.

À la fin, le script attend que dashu réponde, vérifie l'adresse principale, puis affiche un résumé : l'adresse, et les commandes utiles (`dashu-update`, `dashu-compte`, sauvegarde et restauration).

- **Relancer le script** sur une machine déjà installée affiche un menu : mettre à jour, changer l'accès, activer les fichiers ou les conversions, ajouter Google, changer le mot de passe. La base n'est jamais touchée. `dashu.env` est copié avant chaque changement et remis en place si dashu ne redémarre pas, comme le fait déjà `dashu-compte`.
- **Les questions lisent le terminal** (`/dev/tty`) : avec `curl … | bash`, l'entrée du script est le téléchargement, pas le clavier. Sans terminal, le script s'arrête, sauf en mode `--non-interactif`.
- **Rien ne casse** : `install.sh <email> <adresse>` installe comme avant, sans question. `--non-interactif` prend les réponses en options, pour automatiser. `--binaire <fichier>` installe un binaire local, pour les tests. `--depuis-les-sources` compile comme aujourd'hui.
- Au passage, `.env.example` est remis d'accord avec le README (`BASE_URL`, l'API sans `API_TOKEN`). L'avertissement « `ALLOWED_EMAILS` est vide », émis aujourd'hui avant que les logs ne soient en place et donc perdu, s'affiche vraiment.

### Étape 3 : la mise à jour télécharge

- `dashu-update` lit le canal dans `/etc/dashu/branch` (`v1` chez Rémi, `stable` ailleurs). Il télécharge l'archive de son architecture, vérifie son empreinte et compare la version avec `dashu version`. Rien à faire : « déjà à jour ».
- La suite ne change pas : instantané de la base, ancien binaire gardé (`dashu.prev`), installation, redémarrage, attente de `/health`, retour arrière en cas d'échec.
- Les scripts d'exploitation viennent de l'archive, rangée dans `/opt/dashu/share`, et non plus du dépôt git `/opt/dashu/src`.
- Une mise à jour prend une à deux minutes au lieu de 10 à 20. `dashu-update --depuis-les-sources` compile encore, en secours.
- `dashu-admin` garde exactement ses six actions. `status` lit la version avec `dashu version` au lieu de git, et `update` ne parle plus de recompiler.
- Hermès : `deploy/hermes/install.sh` copie ses fichiers depuis `/opt/dashu/share`, et son skill décrit la mise à jour telle qu'elle devient.
- **Bascule du serveur de Rémi** : une commande décrite dans le README. Rust et `/opt/dashu/src` restent en place jusqu'à ce que Rémi valide ; leur retrait est une commande à part.

### Étape 4 : premier lancement dans le navigateur

L'installateur ne pose plus que les questions du système (accès, fichiers, conversions). Le compte et Google se règlent dans le navigateur. Avec Docker, sur n'importe quel système :

```
docker run -d -p 3000:3000 -v dashu:/data ghcr.io/moreauremi/dashu
```

- **`SESSION_SECRET` devient facultatif.** Absent, dashu le crée au premier démarrage dans un fichier `secret` à côté de la base, lisible par dashu seul, et le garde ensuite. `dashu-backup` le sauvegarde avec la base : sans lui, les jetons Google Agenda d'une base restaurée seraient illisibles.
- **Mode installation**, tant qu'aucun compte n'existe :
  - Au démarrage, dashu écrit dans son journal un **code d'installation** de 12 caractères (`K7QM-2XPA-9RTD`), nouveau à chaque démarrage. L'installateur l'affiche avec l'adresse ; sous Docker, `docker logs` le montre.
  - Toute page mène à `/setup`, sauf `/health` et les fichiers statiques. L'API et `/mcp` sont fermés.
  - `/setup` demande le code, puis trois étapes :
    1. **Le compte** : email et mot de passe (12 caractères au moins). Ce compte est l'administrateur de l'instance.
    2. **L'adresse publique** : dashu propose celle que le navigateur utilise en ce moment. Il vérifie qu'elle mène bien à lui quand c'est possible, et prévient sans bloquer sinon.
    3. **Google, facultatif** : l'adresse de retour s'affiche avec un bouton Copier, puis les étapes de la console Google, l'identifiant et le secret. On peut passer.
  - À la fin, dashu enregistre, ouvre la session du compte et se relance pour prendre la nouvelle configuration. La session survit à la relance : le secret ne change pas.
- **Les réglages de l'instance** (adresse publique, Google, adresses autorisées) sont rangés en base. **Les variables d'environnement restent prioritaires** : une valeur posée dans `dashu.env` ne se change pas depuis le site. Le serveur de Rémi, configuré par `dashu.env`, ne voit aucun changement.
- `ALLOWED_EMAILS` devient facultative : absente, la liste vient de la base. `dashu set-password` vérifie la même liste que la page de connexion.

### Étape 5 : la carte Instance dans Réglages

- Visible par l'administrateur seulement. On y change l'adresse publique, Google (le secret n'est jamais réaffiché : on le remplace ou on le retire) et les adresses autorisées.
- Mêmes garde-fous que `dashu-compte` : ni la dernière adresse, ni celle de l'API ne se retirent.
- Une valeur qui vient de l'environnement s'affiche verrouillée : « définie sur le serveur ».
- Un changement relance dashu : quelques secondes de coupure, les notes ouvertes en direct se reconnectent.
- `dashu-compte` continue de modifier `dashu.env`. Sur une installation sans `ALLOWED_EMAILS`, `ajouter` et `retirer` renvoient vers la carte Instance ; `mot-de-passe` marche partout.

### Étape 6 : la page d'accueil

La section Installer de dashu.dev donne la commande en une ligne et la variante Docker, à la place du `git clone` et du `docker compose up --build`. PR vers `main`.

## Modèle de données

| Table | Colonnes | Remarques |
| --- | --- | --- |
| `instance_settings` | key, value, updated\_at | Réglages de l'instance : `base_url`, `google_client_id`, `google_client_secret`. Le secret Google est chiffré avec la clé tirée du secret de session, comme les jetons Google Agenda |
| `allowed_emails` | email, added\_at, added\_by | Adresses autorisées, quand `ALLOWED_EMAILS` n'est pas posée |
| `users` | + `is_admin` | Le compte créé par l'assistant. Sur une base existante, le plus ancien compte |

## Sécurité

- **Sans le code, rien.** Le premier venu qui tombe sur `/setup` ne prend pas l'instance. Le code est aléatoire, gardé en mémoire seulement, nouveau à chaque démarrage et comparé à temps constant. Il se tape dans un formulaire avec jeton CSRF, jamais dans l'adresse : ni les logs d'accès ni l'historique du navigateur ne le gardent. Les essais sont limités comme sur `/login`. Il ne s'écrit que dans le journal du service, que seuls root et Docker lisent.
- **`/setup` se ferme pour de bon.** Dès qu'un compte existe, il répond 404, vérifié en base à chaque requête. Pas de remise à zéro par le site.
- **Téléchargements vérifiés.** Tout passe en HTTPS, et chaque archive est comparée à `SHA256SUMS` avant d'être installée. Limite assumée : l'empreinte protège d'un téléchargement abîmé, pas d'une version publiée par quelqu'un qui aurait pris la main sur le dépôt (voir « Reste à trancher »). Tailscale et `cloudflared` viennent de leurs dépôts officiels.
- **Les secrets ne s'affichent jamais.** Mot de passe, jeton du tunnel et secret Google se tapent sans écho. Ils ne passent jamais en argument d'une commande (visible de tous par `ps`) ni dans les logs. `dashu.env` reste en 640 (root et le groupe `dashu`), le fichier `secret` en 600.
- **Le service reste enfermé.** L'assistant web écrit en base, jamais dans le système ni dans `/etc`. Installer des paquets, Tailscale ou `cloudflared` reste le travail du script, en root. `hardening.conf` ne change pas.
- **L'environnement prime.** Sur un serveur configuré par fichier, comme celui de Rémi, un compte volé ne peut pas changer l'adresse ni Google depuis le site. La carte Instance est réservée à l'administrateur, avec jeton CSRF.
- **Un accès public, c'est Internet.** Avec Funnel ou Cloudflare, la page de connexion est ouverte à tous : le script le dit, et le limiteur de `/login` s'applique. En mode local, il prévient que le mot de passe passe en clair sur le réseau.
- **`dashu-admin` ne change pas** : six actions, sans paramètre libre. `dashu-update` n'installe qu'une archive vérifiée.

## Prérequis

- Le dépôt est déjà public. Sur GitHub, la release demande les droits `contents: write`, l'image `packages: write`. Une fois l'image publiée, Rémi rend le paquet public dans les réglages de GitHub (une seule fois).
- Les runners ARM de GitHub (`ubuntu-24.04-arm`) sont gratuits pour les dépôts publics.
- Pour les essais à la main : un conteneur LXC Debian 13 de test sur le Proxmox et, si possible, une machine ARM.
- À vérifier pendant l'étape 2 : que Google accepte une adresse de retour en `.ts.net` (Tailscale et Funnel).

## Critères d'acceptation

Étape 1 :

- [x] `LICENSE` contient la BSL 1.1 (depuis le 19 déc. 2026 ; AGPL-3.0 avant), `Cargo.toml` la déclare, le README le dit
- [ ] `dashu version` affiche la version et le commit
- [x] Un envoi de doc ou de tests seuls ne reconstruit pas le binaire (job `changements` de `ci.yml`), `v1` comprise : sur `v1`, la comparaison part du commit de `canal-v1` (dernier binaire publié), et `canal-v1` n'est déplacée qu'à la fin de `publier` ; l'agent de validation propose le commit de `canal-v1`, pas le sommet (`dashu-update --commit S` refuse un commit sans binaire). Un nouveau tag `vX.Y.Z` construit toujours
- [ ] Un push sur `v1` (CI verte) remplace la pré-version `v1` ; un tag `vX.Y.Z` crée une version ; chacune a les archives x86_64 et aarch64 et `SHA256SUMS`
- [ ] Le binaire aarch64 démarre sur un runner ARM et répond à `/health`
- [ ] L'image `ghcr.io/moreauremi/dashu` existe pour amd64 et arm64, fait moins de 50 Mo et répond à `/health`
- [ ] Le binaire musl est mesuré contre le binaire actuel (mesures de STATUS) avant la bascule du serveur

Étape 2 :

- [ ] Sur une Debian 13 neuve, `curl … | sudo bash` installe dashu en posant les questions, sans rien compiler
- [ ] Chaque mode d'accès marche de bout en bout : local, Tailscale, Funnel, Cloudflare ; l'adresse principale est vérifiée à la fin
- [ ] Mot de passe, jeton du tunnel et secret Google n'apparaissent ni à l'écran ni dans la liste des processus
- [ ] Une archive dont l'empreinte ne correspond pas est refusée, et rien n'est installé
- [ ] Relancé, le script propose le menu et n'écrase ni la base ni `dashu.env` ; un changement qui empêche dashu de démarrer est annulé
- [ ] `install.sh <email> <adresse>` marche comme avant ; `--non-interactif` installe sans question
- [ ] L'installation marche en x86_64 et en aarch64, Typst compris
- [ ] `tests/deploy/installation.sh` tourne dans la CI : installation non interactive, puis une passe interactive dans un terminal simulé, compte, connexion, relance

Étape 3 :

- [ ] `dashu-update` télécharge, vérifie et installe la version du canal en moins de 2 minutes ; « déjà à jour » si rien n'a changé
- [ ] Un binaire qui ne démarre pas est remplacé par l'ancien et la base restaurée, comme aujourd'hui
- [ ] `dashu-admin` garde exactement ses six actions ; `status` affiche la version sans git
- [ ] Hermès met à jour dashu comme avant ; son installation lit `/opt/dashu/share`
- [ ] Le serveur de Rémi est passé aux binaires ; STATUS relevé

Étape 4 :

- [ ] Sans compte, toute page mène à `/setup` ; l'API et `/mcp` sont fermés ; sans le bon code, rien ne se crée ; les essais sont limités
- [ ] Le code n'apparaît dans aucune adresse ni dans les logs d'accès ; il change à chaque démarrage
- [ ] L'assistant crée le compte administrateur, enregistre l'adresse et, si demandé, Google ; dashu se relance et la session reste ouverte
- [ ] Une fois un compte créé, `/setup` répond 404
- [ ] Sans `SESSION_SECRET`, le secret est créé une fois, gardé au redémarrage et sauvegardé avec la base
- [ ] Une variable d'environnement prime sur la base ; le serveur de Rémi démarre sans aucun changement
- [ ] `docker run` de l'image mène au même assistant
- [ ] L'installateur ne pose plus que les questions du système, puis affiche l'adresse et le code

Étape 5 :

- [ ] La carte Instance n'apparaît que pour l'administrateur ; ses routes répondent 404 aux autres comptes
- [ ] Adresse, Google et adresses autorisées s'y changent ; une valeur de l'environnement s'affiche verrouillée
- [ ] Ni la dernière adresse ni celle de l'API ne se retirent ; une adresse retirée perd l'accès à la requête suivante
- [ ] Le secret Google n'est jamais réaffiché

Étape 6 :

- [ ] La page d'accueil donne la commande d'installation et la variante Docker, qui marchent telles quelles

Toutes les étapes :

- [ ] Chaque point a ses tests (`tests/integration/installation.rs`, `tests/deploy/installation.sh`) ; STATUS et README à jour à chaque étape

## Ordre de livraison

Une PR par ligne :

1. Licence, `dashu version`, binaires et image publiés (étape 1)
2. Installateur interactif (étape 2)
3. `dashu-update` par binaires, puis bascule du serveur de Rémi (étape 3)
4. Premier lancement dans le navigateur (étape 4), après la fusion de la branche `api-contenu`, qui touche les mêmes fichiers (`config.rs`, `lib.rs`, `main.rs`)
5. Carte Instance (étape 5)
6. Page d'accueil, PR vers `main` (étape 6)

## Décisions

Prises avec Rémi le 23 novembre 2026 :

- **L'installation s'adresse à d'autres personnes**, pas seulement aux machines de Rémi : versions numérotées, image Docker publiée, page d'accueil.
- **Le serveur de Rémi passe aux binaires** : `dashu-update` télécharge au lieu de compiler. Le binaire musl est mesuré avant la bascule.
- **Licence BSL 1.1** (depuis le 19 déc. 2026 ; AGPL avant) : usage et auto-hébergement libres, revente interdite ; chaque version passe sous AGPL 4 ans après sa sortie.
- **Le domaine n'est pas obligatoire** : quatre modes d'accès au choix, local, Tailscale, Tailscale Funnel, domaine et Cloudflare.
- **Assistant web au premier lancement** (étapes 4 et 5), après l'installateur en terminal.

Par défaut, pour avancer :

- **Linux avec systemd** pour l'installateur, en x86_64 et aarch64 ; Docker pour le reste (macOS, Windows, NAS).
- **musl** pour les binaires : un seul binaire pour toutes les distributions, déjà utilisé par l'image Docker.
- **Runners natifs** x86_64 et ARM, plutôt qu'une compilation croisée.
- **`/etc/dashu/branch` garde son nom** et contient le canal (`v1` ou `stable`).
- **Conversions en option** : ni dans le binaire ni dans l'image Docker ; l'installateur les propose avec leur taille.
- **Adresse principale** : avec plusieurs modes d'accès, `BASE_URL` prend la plus ouverte.
- **Réglages de l'instance en base**, l'environnement restant prioritaire.
- **Relance de dashu après un changement de configuration**, plutôt qu'une configuration modifiable à chaud : plus simple, quelques secondes de coupure.
- **Code d'installation de 12 caractères**, écrit dans le journal seulement.
- **Les unités systemd** ne sont installées que par le script, comme aujourd'hui : `dashu-update` n'y touche pas.

Pendant la réalisation (24 novembre 2026) :

- **Archives sans numéro de version** (`dashu-x86_64-linux.tar.gz`) : l'adresse d'un canal ne change jamais, et le canal stable se télécharge par l'adresse « dernière version » de GitHub (`releases/latest/download/…`), qui ignore les pré-versions. La version se lit avec `dashu version`.
- **La pré-version du canal v1 s'appelle `canal-v1`** : un tag `v1` porterait le même nom que la branche, et git ne saurait plus lequel des deux on désigne.
- **Le binaire est celui de l'image Docker**, extrait de l'image : un seul build par architecture, testé (taille, `/health`, `dashu version`, binaire statique) avant d'être publié. Le job « image Docker » de la CI devient « binaire et image », une fois par architecture. *Depuis la recherche vectorielle de la mémoire (14 décembre 2026) : l'image est compilée sans l'option `vecteurs` (candle) pour rester sous 30 Mo. Depuis le chantier « librairie de modules », étape 1 (15 décembre 2026) : l'archive `dashu` est ce même binaire (extrait de l'image) ; une archive de plus par architecture, `dashu-memoire-<arch>-linux.tar.gz`, porte le même code avec `vecteurs` (étape `binaire-memoire` du `Dockerfile`), avec ses empreintes dans `SHA256SUMS`. `memoire-update` et le `install.sh` de la mémoire la téléchargent ; `dashu-update` garde l'archive `dashu`. `dashu version --options` liste les options compilées (`vecteurs=oui|non`), pour la carte Instance › Modules ; `dashu version` reste une ligne.*
- **Étapes 2 et 3 dans la même PR** : une machine installée par le nouveau script n'a plus le code dans `/opt/dashu/src`, l'ancien `dashu-update` (qui compile) ne pourrait pas la mettre à jour. Le mode de mise à jour est noté dans `/etc/dashu/source` (`binaire` ou `sources`) ; sans ce fichier, un serveur qui a le code reste en `sources` : celui de Rémi ne change qu'au moment de la bascule.
- **Fichiers toujours dans `/srv/dashu`**, sans question sur le dossier : c'est le chemin que connaît le bac à sable du service (`hardening.conf`, `dashu-worker.service`). Pour un autre disque, on le monte sur `/srv/dashu`. Le service de conversion est installé dès les fichiers (les images se convertissent sans paquet de plus) ; la question « conversions » installe les paquets (ffmpeg, pandoc, Typst…).
- **Jeton du tunnel Cloudflare dans `/etc/dashu/tunnel.env`** (root seulement), lu par l'unité `dashu-tunnel.service` : `cloudflared service install <jeton>`, la commande proposée par Cloudflare, le mettrait dans la ligne de commande et dans l'unité.
- **Sans question, deux accès seulement** : `aucun` (dashu n'écoute que sur la machine, comme l'ancien script) et `local`. Tailscale et Cloudflare demandent une connexion à un compte, donc les questions.
- **Tout le script est dans des fonctions**, appelées par sa dernière ligne : avec `curl … | bash`, bash lit tout le script avant d'exécuter quoi que ce soit, et aucune commande ne peut avaler la suite du téléchargement.
- **L'assistant tient sur une page en trois parties** (compte, adresse, Google) plutôt que trois pages : moins d'allers-retours, et rien n'est enregistré tant que tout n'est pas valable. Le code se donne avant, sur sa propre page.
- **L'adresse est vérifiée depuis le serveur** (`<adresse>/health`) : si elle ne répond pas, la page de fin le dit, sans bloquer (le réseau du serveur n'est pas celui du navigateur).
- **La session survit à la relance** tant que l'adresse ne passe pas de http à https : le nom du cookie change alors (`__Host-dashu`), et on se reconnecte une fois.
- **`dashu-compte`** garde la main sur `ALLOWED_EMAILS` quand la ligne existe ; sans elle, `liste` lit la base, et `ajouter` et `retirer` renvoient vers Réglages › Instance.
- **Le secret de session** reste dans `dashu.env` pour une installation par le script (il le génère, comme avant) ; le fichier `secret` sert à l'image Docker et à toute installation sans `SESSION_SECRET`.
- **Carte Instance** : sa propre adresse ne se retire pas non plus (l'administrateur perdrait l'accès). Un changement range la valeur en base et relance dashu ; la carte lit la base, pas la configuration du démarrage, et montre donc le changement avant même la relance. Les routes de la carte répondent 404 à un compte qui n'est pas administrateur, comme le prévoit la sécurité.

Reste à trancher :

- **Signature des archives** (avec minisign, par exemple) en plus de l'empreinte : elle protégerait d'une version publiée par quelqu'un d'autre que Rémi.
- **Inviter quelqu'un par lien**, plutôt qu'en ajoutant son adresse.
- **Une adresse courte** pour la commande (`https://dashu.dev/install.sh`, servie par la page d'accueil).

---

# dashu — Outils par espace

Nov 25, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 25 novembre 2026, en deux PR :

1. **Choisir les outils affichés dans chaque espace.** Notes et Agenda dans École, mais pas Fichiers, par exemple. Aujourd'hui, la barre latérale est la même partout, écrite à la main dans `layout.html`, et la barre de commandes répète la liste de son côté.
2. **Un outil « 1Life » réservé au compte de Rémi**, pour son travail. Pour l'instant un squelette : trois modules vides.

Un **outil** est une entrée de la barre latérale : Dashboard, Notes, Fichiers, Agenda, Outils, puis 1Life.

## Fonctionnement : outils par espace (PR 1)

- **Un registre unique** (`src/registry.rs`) déclare chaque outil : identifiant, nom, icône, adresse, raccourci clavier, mot de la barre de commandes, affiché par défaut ou non, masquable ou non, réservé ou non. La barre latérale, la barre de commandes (`/go`), les réglages et l'API en sont tirés ; la barre de raccourcis du téléphone le suit. Ajouter un outil = ajouter une entrée, plus ses pages.
- **Réglages › Espaces** : dans chaque espace, la liste des outils, avec un interrupteur affiché / masqué pour chacun. Le changement s'enregistre tout de suite (htmx), sans bouton « Enregistrer », et la barre latérale suit.
- **Le Dashboard (l'accueil de l'espace) et les Réglages ne se masquent pas.**
- **Un outil masqué** disparaît, dans cet espace seulement, de la barre latérale, de `/go` dans la barre de commandes et de la barre de raccourcis du téléphone (« Note rapide » suit Notes).
- **Ouvrir l'adresse d'un outil masqué** (`/e/ecole/files`) ramène à l'accueil de l'espace, avec le message « Cet outil est masqué dans cet espace » et un lien vers les réglages.
- **Masquer ne supprime rien.** Notes, fichiers et événements restent en base, et réapparaissent quand on réaffiche l'outil.
- **C'est un réglage d'affichage, pas une permission.** Une note ou un fichier s'ouvre toujours par son adresse, par `/open` ou depuis Perso ; l'API, le connecteur Claude et Hermès travaillent sur tous les outils, même masqués. Les widgets du dashboard ne changent pas : ils se retirent dans la disposition du dashboard.
- **Le réglage est propre à chaque compte.** Dans un espace partagé, chaque membre choisit ses outils, sans changer ceux des autres.
- **API** : `GET /api/v1/spaces/{slug}/tools` lit le réglage, `PUT` le change (`{"tools": {"files": false}}`), avec l'outil MCP et la commande d'Hermès qui vont avec, comme pour la disposition du dashboard.

## Fonctionnement : 1Life, outil réservé (PR 2)

- **Un outil réservé** n'existe que pour les comptes autorisés : ailleurs, il n'apparaît ni dans la barre latérale, ni dans la barre de commandes, ni dans les réglages, ni dans l'API.
- **L'autorisation se donne seulement sur le serveur**, par le binaire :
  - `dashu tools list` : les outils réservés, et les comptes autorisés pour chacun ;
  - `dashu tools grant <email> 1life` ;
  - `dashu tools revoke <email> 1life`.
  Aucune route HTTP, aucun écran, aucune action de l'API ni du connecteur ne donne ou ne retire cet accès.
- **Contrôle côté serveur sur toutes les routes `/1life/*`** : un compte non autorisé reçoit une 404, la même que pour une adresse qui n'existe pas (pas une 403, qui dirait que l'outil existe). Sans session aussi : 404, et non la page de connexion.
- **Une fois autorisé**, 1Life se règle par espace comme les autres outils, **masqué par défaut**. Masqué dans l'espace actif, ses pages ramènent à l'accueil de l'espace, comme les autres outils. Retirer l'autorisation le fait disparaître partout ; ses réglages par espace restent, pour une autorisation future.
- **Contenu, squelette seulement** : une page d'accueil avec trois cartes, « Compte rendu », « Audit » et « Clients », chacune marquée « Bientôt ». Chaque module a son adresse (`/1life/cr`, `/1life/audit`, `/1life/clients`) et une page « Module à venir ». Un petit registre des modules, dans le module 1Life, les déclare : en ajouter un = une entrée. *Clients est fait depuis le 26 novembre 2026 : voir « 1Life — Clients ». Audit depuis le 27 novembre 2026 : voir « 1Life — Audit ».*
- **Aucune logique métier pour l'instant** : pas de table pour les modules, pas d'appel à une IA, pas d'action dans l'API ni pour Hermès.
- **Module Tâches** (demandé le 27 novembre 2026) : une quatrième carte « Tâches », marquée « Bientôt » comme Compte rendu, à l'adresse `/1life/taches`, avec sa page « Module à venir ».

## Modèle de données

| Table | Colonnes | Remarques |
| --- | --- | --- |
| `space_tools` | `user_id`, `space_id`, `tool`, `shown` | Clé (`user_id`, `space_id`, `tool`). Pas de ligne : la valeur par défaut du registre. Rien n'est écrit par la migration : tous les outils actuels restent affichés |
| `tool_grants` | `user_id`, `tool`, `granted_at` | Clé (`user_id`, `tool`). Écrite seulement par `dashu tools grant` et `revoke` (PR 2) |

Un identifiant d'outil inconnu en base (outil retiré du registre) est ignoré.

## Sécurité

- **Masquer n'est pas une permission** : aucune vérification d'accès ne dépend de `space_tools`. Les droits restent ceux de `space_access`.
- **Un outil réservé se vérifie sur le serveur**, à chaque requête de ses pages, à partir de `tool_grants`. Masquer le lien ne suffit jamais.
- **Personne ne s'autorise lui-même** : aucune route n'écrit dans `tool_grants` ; l'API et le connecteur répondent sur un outil réservé non autorisé exactement comme sur un outil inconnu.
- **Dépôt public** : aucun nom de client, aucun document ni aucune information interne de 1Life dans le code, les tests ou les fixtures.

## Critères d'acceptation

PR 1 :

- [ ] Masquer Fichiers dans École le retire de la barre latérale, de `/go` et de la barre du téléphone dans École seulement ; le réafficher le ramène, et les fichiers d'École sont tous là
- [ ] `/e/ecole/files`, Fichiers masqué dans École, ramène à `/e/ecole/` avec « Cet outil est masqué dans cet espace » et un lien vers les réglages
- [ ] Les réglages d'un espace ne changent pas ceux d'un autre, ni ceux d'un autre membre d'un espace partagé
- [ ] Le Dashboard et les Réglages ne se masquent pas ; un identifiant d'outil inconnu est refusé
- [ ] Chaque entrée du registre apparaît dans la barre latérale, la barre de commandes et les réglages sans autre modification (test qui parcourt le registre)
- [ ] Sur une base existante, la migration ne masque rien
- [ ] L'API travaille sur un outil masqué (créer et lister des notes, Notes masqué) ; `GET` et `PUT /api/v1/spaces/{slug}/tools` lisent et changent le réglage
- [ ] STATUS et README à jour

PR 2 :

- [ ] Un compte non autorisé, ou sans session, reçoit 404 sur `/1life`, `/1life/cr`, `/1life/audit` et `/1life/clients` (et avec l'espace dans l'adresse) ; 1Life n'est ni dans ses réglages, ni dans sa barre de commandes, ni dans l'API
- [ ] `dashu tools grant <email> 1life` puis `dashu tools revoke` donnent puis retirent l'accès ; `dashu tools list` les montre ; un compte ou un outil inconnu est refusé
- [ ] Un compte autorisé voit 1Life dans ses réglages, masqué par défaut ; affiché dans un espace, il apparaît dans la barre latérale de cet espace seulement, et ses quatre pages s'ouvrent
- [ ] Aucune route ne donne l'accès ; l'API refuse de régler 1Life pour un compte non autorisé comme un outil inconnu
- [ ] STATUS et README à jour

## Décisions

Prises le 25 novembre 2026, par défaut, pour avancer :

- **La palette `Ctrl+K` n'existe plus** depuis le 13 novembre 2026 : « absent de Ctrl+K » veut dire absent de la barre de commandes `/` (`/go`).
- **Réglage par compte et par espace**, plutôt que par espace seulement : c'est un réglage d'affichage, et dans un espace partagé chacun garde le sien.
- **Seule l'adresse de l'outil est gardée** (`/notes`, `/files`, `/calendar`, `/tools`) : une note ou un fichier ouvert par lien, par `/open` ou depuis Perso s'ouvre toujours. Pour 1Life, toutes ses adresses.
- **Les widgets du dashboard ne suivent pas** le réglage : ils ont déjà leur propre disposition par espace.
- **Les mots à l'écran** (24 décembre 2026) : un « outil » est ce qu'on allume (Réglages › Outils) et qu'on affiche dans un espace (Réglages › Espaces) ; « Convertir » est la page `/tools`, appelée « onglet Outils » ailleurs dans ce document ; « module » ne se dit plus que dans le code. Les adresses, les identifiants, l'API et les anciens mots de commande (`/go outils`, `/go tools`) ne changent pas.
- **Alternance et Convertir** (décision de Rémi du 26 décembre 2026) : le Journal et Candidatures sont un seul outil à l'écran, « Alternance » (une ligne du menu, un interrupteur dans Réglages › Outils, deux onglets) ; dans le code, l'API et le connecteur, ce sont toujours deux entrées du registre (`registry::ALTERNANCE`), avec leurs adresses, leurs droits et leurs réglages : un onglet coupé ou masqué le reste. Convertir n'a plus de ligne dans le menu : l'action est sur chaque fichier, et Fichiers porte un lien vers `/tools` (convertir sans ranger, 24 heures). Là où Fichiers est masqué, Convertir garde sa ligne et son interrupteur ; ailleurs, un ancien « masqué » ne ferme plus son adresse. Aucune migration.
- **L'onglet Outils garde son adresse sans espace** (`/tools`) : il est masqué selon l'espace actif (celui de l'onglet ou le dernier utilisé).
- **Le réglage passe par l'API** (route, outil MCP, commande d'Hermès), comme la disposition du dashboard : « L'API couvre tout le site ». L'autorisation des outils réservés, elle, reste hors de l'API, comme l'administration du serveur.
- **La PR 2 part de la branche de la PR 1** : elle a besoin du registre. Elle sera rebasée sur `v1` une fois la PR 1 fusionnée.

---

# dashu — Parcours et espaces

Nov 26, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 26 novembre 2026 : analyser le fonctionnement des espaces et la façon de voir les notes et les fichiers, puis corriger les erreurs de logique, les endroits où l'on se perd et les redirections qui n'ont pas de sens. Depuis l'audit du 13 novembre (« Espaces et outils »), beaucoup de choses se sont ajoutées : l'espace dans l'adresse, les dossiers, les espaces partagés, la corbeille et les outils par espace. Chacune a apporté ses redirections, et elles se contredisent.

Le problème central : **l'en-tête `X-Espace` de l'onglet passe avant la session**. Il n'est cherché que parmi les espaces en service, et un échec retombe en silence sur Perso. À côté de ça, plusieurs actions redirigent sans dire vers quel espace aller. Résultat : on change d'espace et rien ne bouge, on écrit dans Perso sans le savoir, on revient au mauvais endroit.

## Constats et corrections

**Lot 1 : l'espace ne se perd plus.**

- Changer d'espace sur une page sans préfixe (`/tools`, un événement, 1Life) ne fait rien : la redirection garde l'en-tête de l'ancien espace. `POST /space` répond désormais, pour htmx, par un `HX-Location` qui porte le nouvel espace, comme la commande `/space`.
- Changer d'espace dans un dossier de Fichiers ramène à l'ancien espace, parce que le dossier lui appartient. Un numéro de dossier est retiré de la page de retour : on arrive à la racine du nouvel espace. `racine`, `temporaire` et la recherche restent.
- Passer sur un espace où l'outil ouvert est masqué affichait « Cet outil est masqué » à chaque balayage. On arrive maintenant sur l'accueil de l'espace, sans message. Un fichier de Temporaire ramène à l'onglet Outils.
- Créer un espace devait en faire l'espace actif, mais l'onglet restait sur l'ancien. Il passe sur le nouveau, comme après un archivage, une suppression ou un départ, où l'onglet passe sur un espace qui reste.
- Dans un espace archivé ouvert par son adresse, les fragments et les écritures tombaient sur Perso : une tâche ajoutée, la disposition du dashboard, une nouvelle note. L'en-tête de l'onglet et la session acceptent maintenant un espace archivé.
- Un onglet resté sur un espace disparu (supprimé, quitté, membre retiré) écrivait en silence dans Perso. Une écriture est refusée (409, retour à l'accueil, « Cet espace n'est plus accessible : rien n'a été enregistré. »). Une page se rabat sur le dernier espace utilisé. Ses redirections ne prennent plus le préfixe de l'espace disparu.
- Le bandeau d'un espace archivé proposait « Restaurer » aux membres, puis répondait 403. Il n'est plus proposé qu'au propriétaire, et il ramène sur la page de l'espace au lieu des Réglages.
- Un espace archivé ne se supprimait pas quand Perso était le seul espace en service (« Il faut garder au moins un espace. »). Supprimer un archivé ne retire rien au sélecteur : c'est permis.

**Lot 2 : on revient d'où l'on vient.**

- Le retour de l'éditeur mène à la page d'où l'on a ouvert la note : un dossier de Fichiers, le dashboard, une recherche ou Perso. C'est le paramètre `depuis`, qui existe déjà pour les fichiers. Une note supprimée ramène au même endroit.
- **Depuis Perso, une note, un fichier ou un événement d'un autre espace s'ouvre sur place**, avec la pastille de son espace. Le retour ramène à Perso. Hors de Perso, un élément s'ouvre toujours dans son espace.
- Une action faite pendant une recherche de Fichiers garde la recherche et le tag. Compresser revient à la page d'origine. La reconnexion revient à la page demandée. Refuser une invitation ramène à la carte des espaces.

**Lot 3 : la corbeille et les messages.**

- **La corbeille devient un dossier « Corbeille » à la racine de Fichiers**, à côté de Temporaire, filtré sur l'espace ouvert (tous les espaces depuis Perso ou la racine). `/settings/trash` y mène, et Réglages garde un lien. Elle montre l'origine de chaque élément (« École / Math ») et se filtre par type.
- Les confirmations disent « Mettre à la corbeille » et non « Supprimer définitivement ». Les messages de suppression portent un lien vers la corbeille. Un élément restauré dit où il est revenu (« à la racine d'École, son dossier n'existe plus »), avec un lien, et prévient si ses liens de partage ont été révoqués.
- **« Vider la corbeille » n'efface que ce que l'on a supprimé soi-même** (et, chez le propriétaire, ce que d'anciens membres ont jeté). Dans un espace partagé, ce que les autres membres ont supprimé reste 30 jours. La confirmation le dit.
- Un titre n'est plus échappé deux fois (« R&amp;amp;D »).

**Lot 4 : Perso, Notes et Fichiers parlent la même langue.**

- Dans Perso, les widgets et les listes ne disent plus « dans cet espace » quand ils montrent tous les espaces. Les notes épinglées du widget portent leur pastille d'espace et tiennent dans le widget.
- (Remplacé le 25 décembre 2026 : « Page Fichiers ».) Dans l'onglet Notes, le titre d'une section de dossier s'ouvre sur ce dossier (`/notes?dossier=N`, avec un fil d'Ariane et un lien vers Fichiers). Une ligne de note a un menu : Ranger, Épingler, Mettre à la corbeille.
- La recherche de Fichiers trouve aussi les notes du dossier. Le filtre par tag des notes se normalise comme celui des fichiers.
- Un widget ne mène plus à un outil masqué. Masquer un outil met aussi à jour la barre du téléphone. L'indicateur de conversions mène à l'onglet Outils, qui les montre toutes.

**Lot 5 : ranger ne casse rien.**

- **Les images d'une note la suivent** quand on la déplace vers un autre espace (site, API, commande, dossier déplacé), sauf celles qu'une autre note de l'ancien espace affiche aussi. Le message le dit.
- Une conversion en cours suit son fichier déplacé, si son auteur a accès à l'arrivée. Un lien de partage devenu inutilisable après un déplacement n'est plus affiché comme valable, et le déplacement le dit.
- La fenêtre « Ranger » signale les espaces partagés et prévient quand on sort un élément d'un espace partagé.

## Décisions

Prises avec Rémi le 26 novembre 2026 :

- **Perso ouvre sur place** les éléments des autres espaces, au lieu de faire passer l'onglet dans leur espace.
- **La corbeille va dans Fichiers**, comme dossier de la racine.
- **Les images d'une note la suivent** quand on la déplace.
- **Vider la corbeille n'efface que ses propres suppressions.**

Par défaut, pour avancer :

- **Une écriture depuis un onglet sur un espace disparu est refusée** (409 et retour à l'accueil). Une page, elle, se rabat sur le dernier espace utilisé.
- **Un formulaire classique** (sans en-tête d'onglet) garde ses adresses sans préfixe, comme avant.
- **Le lot 1 dans sa PR, les lots 2 à 5 dans une seule** (demandé par Rémi le 27 novembre 2026), un commit par lot. Les tests sont dans `tests/integration/parcours.rs`.

## Critères d'acceptation

Lot 1 :

- [ ] Depuis l'île, passer de École à Entreprise sur `/tools` ouvre `/tools` sur Entreprise ; sur `/notes?q=…`, ouvre `/e/entreprise/notes?q=…`
- [ ] Dans un dossier d'École, passer sur Entreprise mène à la racine des fichiers d'Entreprise ; `racine`, `temporaire` et la recherche restent
- [ ] Vers un espace où l'outil est masqué : l'accueil de cet espace, sans message d'erreur ; un fichier de Temporaire ramène à l'onglet Outils
- [ ] Créer un espace y fait passer l'onglet ; un refus laisse l'onglet où il est
- [ ] Dans un espace archivé, une tâche ajoutée y reste et son widget la montre
- [ ] Une écriture depuis un onglet sur un espace disparu est refusée, sans rien écrire ; le message attend sur l'accueil
- [ ] Le bandeau d'un espace archivé ne propose « Restaurer » qu'au propriétaire, et ramène sur la page de l'espace
- [ ] Un espace archivé se supprime même quand Perso est le seul espace en service

Lot 2 :

- [ ] Une note ouverte depuis un dossier de Fichiers, le dashboard ou une recherche y ramène, à la suppression aussi ; une adresse d'un autre site est ignorée
- [ ] Depuis Perso, une note, un fichier ou un événement d'un autre espace s'ouvre sur place, marqué de son espace ; ailleurs, dans le sien ; une image collée part dans l'espace de la note
- [ ] Une action de Fichiers pendant une recherche garde la recherche ; la reconnexion ouvre la page demandée

Lot 3 :

- [ ] La racine de Fichiers montre « Corbeille » ; dans un espace, ce qui en vient ; depuis Perso, tout ; `/settings/trash` y mène
- [ ] Les confirmations disent « Mettre à la corbeille » ; les messages de suppression ont un lien vers elle
- [ ] Restaurer dit où l'élément revient, racine comprise ; « Vider » laisse ce que les autres membres ont supprimé
- [ ] « R&D » s'affiche « R&D »

Lot 4 :

- [ ] Les widgets de Perso ne disent plus « dans cet espace » ; les épinglées ont leur pastille et tiennent dans le widget ; aucun lien vers un outil masqué
- [ ] Un titre de section de l'onglet Notes ouvre le dossier ; une ligne a un menu ; « #BTS » trouve « bts » ; la recherche de Fichiers trouve les notes
- [ ] Masquer un outil met à jour la barre du téléphone ; l'indicateur des conversions mène à l'espace de la conversion

Lot 5 :

- [ ] Une note déplacée emmène les images qu'elle seule affiche, depuis le site, l'API, la commande et un dossier déplacé
- [ ] Une conversion en cours suit son fichier ; un lien de partage inutilisable est dit tel ; « Ranger » prévient en sortant d'un espace partagé


- [ ] Chaque point a ses tests d'intégration ; STATUS et README à jour

---

# dashu — Dossiers : cinq niveaux

Nov 26, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 26 novembre 2026. La règle des trois niveaux de « Dossiers » (Espace / Dossier / Sous-dossier, décidée le 13 novembre) ne suffit plus : Entreprise / Clients / Atelier Test / Audit est refusé, et le module Clients de 1Life (section suivante) range chaque client dans un dossier qui a ses propres sous-dossiers.

Une première version, fusionnée le 26 novembre (PR #94), comptait l'espace dans les cinq niveaux, soit quatre niveaux de dossiers. Cette section la remplace : **cinq niveaux de dossiers sous l'espace**. Elle remplace aussi la règle des trois niveaux ; le reste de « Dossiers » ne change pas.

## Fonctionnement

- **Cinq niveaux de dossiers sous l'espace** : Espace / D1 / D2 / D3 / D4 / D5, par exemple Entreprise / Clients / Atelier Test / Audit / 2026 / Annexes. Le dossier d'un espace reste l'espace lui-même.
- **Une seule constante** : `folders::MAX_DEPTH = 5`, dans `src/folders/mod.rs`. Elle sert partout : création, déplacement, transfert, restauration, fenêtre « Ranger », bouton « Nouveau dossier ». Aucune autre valeur en dur. Les retraits de la fenêtre « Ranger » viennent d'une classe par niveau (`dest-d0` à `dest-d5`).
- **Créer** : « Nouveau dossier » est proposé dans l'espace et dans un dossier des niveaux 1 à 4. Au 5e niveau, le bouton disparaît et le serveur refuse un dossier de plus, avec un message clair : « Cinq niveaux de dossiers au plus : pas de dossier dans « Annexes ». » (400 sur le site et l'API, erreur lisible pour le connecteur).
- **Déplacer un dossier** : accepté si le niveau de la destination plus la hauteur du dossier reste ≤ 5. La hauteur vaut 1 pour un dossier sans sous-dossier, 2 si ses sous-dossiers n'en ont pas, et ainsi de suite. Sinon, refus, rien ne bouge, et le message dit pourquoi : « Cinq niveaux de dossiers au plus : « Audit » et ses sous-dossiers ne tiennent pas dans « Entreprise / Clients / Atelier Test / Projets ». » Un dossier ne va ni dans lui-même ni dans un de ses sous-dossiers. Cette règle remplace « un dossier qui a des sous-dossiers ne va que directement dans un espace ».
- **Transférer dans le dossier parent** (suppression d'un dossier non vide) : ses sous-dossiers montent d'un niveau, dans ce parent ; ils restent donc dans la limite.
- **Restaurer depuis la corbeille** : le dossier revient dans son ancien dossier s'il y tient encore avec ses sous-dossiers ; sinon à la racine de son espace, avec tous ses niveaux.
- **Supprimer un espace en gardant son contenu** : ses dossiers passent dans l'espace qui le reçoit, chacun à son niveau ; la limite tient d'elle-même.
- **La fenêtre « Ranger »** (`_destinations.html`) montre toute la profondeur, un retrait par niveau, et ne propose que des destinations valides : pour un dossier, ni lui, ni ce qu'il contient, ni un dossier où il ne tiendrait pas ; pour une note ou un fichier, tous les niveaux.
- **Le fil d'Ariane** d'un dossier du 5e niveau compte six pas (Fichiers, l'espace, D1 à D4 ; D5 est le titre). Il tient sur iPhone : sous 640 px de large, les pas du milieu sont remplacés par « … », et restent Fichiers, l'espace, « … » et le dossier parent. Une classe sur les pas du milieu suffit, sans JavaScript ni style en ligne.
- **Inchangés** : le sélecteur « Dossier » de l'éditeur (premier niveau, puis « Voir plus… »), l'onglet Notes groupé par dossier du premier niveau (une note plus bas y porte son chemin, « Audit / 2026 »), le glisser-déposer (le serveur refuse un niveau de trop).
- **Partout où la règle est écrite**, tout est mis à jour : code et commentaires, gabarits, API (`/api/v1/folders`), descriptions des outils du connecteur Claude, commandes et skill d'Hermès (`deploy/hermes/dashu`, et `deploy/hermes/SKILL.md`, qui dit encore « un espace, un dossier, un sous-dossier au plus »), README. On cherche « trois niveaux », « Trois niveaux », « sous-dossier » et « cinq niveaux, l'espace compris ».

## Modèle de données

Aucune migration : `folders.parent_id` permet déjà toute profondeur. La limite passe de 4 à 5 dans le code. Le commentaire de la migration 0013 (« Trois niveaux au plus ») reste tel quel : une migration fusionnée ne se modifie pas.

## Sécurité

- Un niveau de trop est refusé par le serveur sur toutes les routes (site, API, connecteur, Hermès), pas seulement caché.
- Un dossier ne va pas dans un de ses sous-dossiers : sinon l'arborescence ferait une boucle.
- Les parcours de l'arborescence, dans le code et dans les requêtes SQL récursives, gardent leur garde-fou : une boucle dans la base, qui ne devrait pas exister, ne les fait pas tourner sans fin.
- Le reste de « Dossiers » vaut à tous les niveaux : un dossier d'un autre compte répond 404, un élément et son dossier sont toujours dans le même espace.

## Critères d'acceptation

- [ ] Un dossier se crée jusqu'au 5e niveau sous l'espace ; le 6e est refusé par le serveur avec un message clair, et « Nouveau dossier » n'est pas proposé au 5e
- [ ] L'API, le connecteur et Hermès suivent la même limite, avec le même message
- [ ] Un dossier se déplace là où lui et ses sous-dossiers tiennent ; un déplacement trop profond est refusé, le message dit pourquoi et rien ne bouge ; un dossier ne va ni dans lui-même ni dans un de ses sous-dossiers
- [ ] La fenêtre « Ranger » montre les cinq niveaux, indentés, et ne propose que des destinations valides
- [ ] « Transférer dans le dossier parent » monte les sous-dossiers d'un niveau dans le parent ; la restauration depuis la corbeille et la suppression d'un espace avec transfert respectent la limite
- [ ] Le fil d'Ariane d'un dossier du 5e niveau tient sur un écran de 375 px, sans défilement horizontal
- [ ] Le sélecteur de l'éditeur et l'onglet Notes ne changent pas
- [ ] `MAX_DEPTH` est la seule valeur de la limite ; « trois niveaux » et les anciennes formules n'apparaissent plus dans le code, les gabarits, `deploy`, les tests ni le README
- [ ] Tests dans `tests/integration/dossiers.rs` : 5e niveau accepté, 6e refusé, déplacement trop profond refusé, transfert au parent qui marche ; STATUS et README à jour

## Décisions

Prises par Rémi le 26 novembre 2026 :

- **Cinq niveaux de dossiers sous l'espace**, `MAX_DEPTH = 5`, sans migration.
- **Déplacement** : profondeur de la destination plus hauteur du dossier ≤ 5, à la place de l'ancienne règle.
- **Le sélecteur de l'éditeur et l'onglet Notes ne changent pas.**

Par défaut, validées par Rémi le 26 novembre 2026 :

- **On repart de la PR #94**, déjà fusionnée (quatre niveaux de dossiers) : on garde son code (`depth`, `height`, `descendants`, requêtes récursives de la corbeille) et on passe la limite de 4 à 5. Ses tests (`tests/dossiers_cinq_niveaux.rs`) rejoignent `tests/integration/dossiers.rs`, adaptés à la nouvelle limite.
- **Fil d'Ariane sur téléphone** : sous 640 px, un « … » non cliquable remplace les pas du milieu ; on remonte par le dernier pas visible.
- **Message de refus** : il nomme le dossier et la destination, et rappelle la limite. Rien n'est renommé ni rangé à moitié.
- **Supprimer un espace avec transfert** : pas de règle nouvelle, les dossiers gardent leur niveau ; un test le vérifie.

---

# dashu — 1Life — Clients

Nov 26, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 26 novembre 2026. Le module Clients de 1Life sort du squelette. Un client n'est pas une fiche à part : c'est un dossier de Fichiers, avec ses notes et ses fichiers, plus deux choses que Fichiers n'a pas : des infos en Markdown et les journées prévues chez lui, en emploi du temps et en vue globale (un diagramme de Gantt, une ligne par client et une barre par journée).

Une première version, fusionnée le 26 novembre (PR #95), était un carnet d'adresses à part (table `onelife_clients`) : cette section la remplace. Compte rendu et Audit restent « Bientôt ».

## Fonctionnement

**Le dossier des clients**

- Rémi choisit une fois un dossier de ses Fichiers comme **dossier des clients**, dans n'importe quel espace, aux niveaux 1 à 3 (voir Décisions : un client doit pouvoir y recevoir ses sous-dossiers). Il le choisit et le change depuis le module, avec la fenêtre « Ranger » existante, réutilisée et ouverte sur une action du module. Les espaces y sont grisés : un espace n'est pas un dossier.
- **Chaque sous-dossier direct de ce dossier est un client**, en direct : un dossier créé, renommé, déplacé ou mis à la corbeille dans Fichiers apparaît, change ou disparaît du module. Rien n'est copié : le client, c'est le dossier, et son identifiant est celui du dossier.
- **« Nouveau client »** (un nom) crée le dossier et ses trois sous-dossiers, Audit, CR et Fichiers, puis ouvre sa fiche. Un nom déjà pris parmi les clients est refusé, comme dans Fichiers.
- **Sans dossier choisi**, ou si le dossier choisi n'est plus accessible (corbeille, espace quitté) : un état vide explique ce qu'est le dossier des clients et propose de le choisir.

**La page du module** (`/1life/clients`) a deux onglets.

- **Clients** : la liste par nom, avec pour chacun la prochaine journée prévue et le nombre de fichiers (sous-dossiers compris). Recherche par nom au fil de la frappe, accents et majuscules ignorés. Un clic ouvre la fiche. En tête : le chemin du dossier des clients (« Entreprise / Clients »), « Changer » et « Nouveau client ».
- **Vue globale** (`/1life/clients?vue=globale`) : le Gantt, décrit plus bas.

**La fiche d'un client** (`/1life/clients/{id}`, l'id du dossier) montre son nom, un lien « Ouvrir dans Fichiers » et trois encarts, empilés sur téléphone.

1. **Infos** : texte libre en Markdown, propre au dossier, affiché rendu (pulldown-cmark puis ammonia, comme les notes). « Modifier » remplace le rendu par une zone de texte dans l'encart. La saisie s'enregistre toute seule par htmx, une seconde après la dernière frappe et à la sortie du champ, avec un indicateur « Enregistrement… » puis « Enregistré ». « Terminé » revient au rendu. 20 000 caractères au plus.
2. **Prochaines journées**, en emploi du temps : la semaine en cours dans la grille de l'Agenda (`src/calendar/view.rs` et `templates/calendar/_grid.html`, réutilisés : pas de seconde grille). Semaine précédente et suivante par `?semaine=AAAA-MM-JJ`. Seules les journées de ce client y figurent. En tête : « Prochaine journée : jeudi 3 décembre, 9 h – 17 h (dans 7 jours) », ou « aujourd'hui », « demain », ou « Aucune journée prévue ».
   - **Ajouter une journée** :
     - date de début, et nombre de jours ouvrés consécutifs (1 par défaut ; du lundi au vendredi, week-ends sautés) ;
     - horaires : journée (9 h – 17 h), matin (9 h – 12 h 30), après-midi (13 h 30 – 17 h) ou horaires libres (début et fin) ;
     - intitulé (« Paramétrage », « Formation »…) ;
     - lieu : sur site ou à distance, plus un texte libre ;
     - case « Envoyer à Google Agenda », comme dans le formulaire d'événement, proposée seulement si Google Agenda est relié.
   - **Une journée est un événement de l'Agenda** (table `events`, dans l'espace du dossier client), relié au client par la table `onelife_client_days`. Plusieurs jours ajoutés d'un coup font un événement par jour. Titre de l'événement : « Atelier Test — Paramétrage » ; lieu : « Sur site · Lyon » ou « À distance ». La journée apparaît dans l'Agenda et part dans Google si la case est cochée.
   - **Dans la fiche**, une journée s'ouvre dans le formulaire du module, un jour à la fois : elle s'y modifie et s'y supprime. Dans l'Agenda, elle s'ouvre dans le formulaire d'événement habituel. La grille réutilisée apprend donc à recevoir l'adresse de chaque événement.
3. **Fichiers** : le contenu du dossier client (sous-dossiers Audit, CR, Fichiers…, fichiers et notes), navigable dans l'encart avec un petit fil d'Ariane qui part du nom du client. `?dossier=` y est limité au dossier client et à ses sous-dossiers. Chaque élément s'ouvre avec les pages existantes ; un fichier reçoit `depuis` pour revenir à la fiche. « Ouvrir dans Fichiers » mène au même dossier dans l'onglet Fichiers. L'envoi de fichiers dans le dossier ouvert réutilise la zone de dépôt de la page Fichiers (`data-dropzone`, `frontend/js/files.js`) si elle marche telle quelle ; sinon, l'encart propose seulement « Ouvrir dans Fichiers » pour envoyer.

**La vue globale : un Gantt des journées**

- Une ligne par client, par nom ; une colonne par jour ; une barre par journée. Une journée du matin occupe la moitié gauche de sa colonne, une de l'après-midi la moitié droite, les autres la colonne entière. Week-ends grisés, un trait sur aujourd'hui, jours passés atténués.
- Période : 4 semaines à partir du lundi de la semaine en cours, ou 3 mois (13 semaines) au choix ; précédent, suivant, « Aujourd'hui ». Option « Seulement les clients qui ont des journées », sur la période affichée.
- Survol : client, date, horaires et intitulé, par l'élément `<title>` du SVG (info-bulle native, sans JavaScript). Clic : la fiche du client.
- Rendu par le serveur en SVG : positions et tailles dans les attributs `x`, `y`, `width` et `height`, couleurs par classes. Ni `style=` ni script en ligne (CSP), aucune bibliothèque de Gantt (règle des dépendances front). Sur téléphone, le SVG défile horizontalement dans son cadre, sans faire défiler la page.

**Hors de l'API**, comme le reste de 1Life : ni route `/api/v1`, ni outil du connecteur Claude, ni commande d'Hermès pour le dossier des clients, les infos ou les journées (ajouté à « Hors de l'API »). Les journées restent visibles et modifiables par l'API de l'Agenda, puisque ce sont des événements.

## Modèle de données

Migration 0027.

| Table | Colonnes | Remarques |
| --- | --- | --- |
| `onelife_settings` | user\_id (clé), clients\_folder\_id, updated\_at | Le dossier des clients de chaque compte. `ON DELETE SET NULL` sur le dossier : effacé pour de bon, le choix se vide |
| `onelife_client_infos` | folder\_id (clé), body\_md, updated\_at, updated\_by | Les infos d'un client. `ON DELETE CASCADE` sur le dossier : elles restent pendant son séjour en corbeille et partent s'il est effacé pour de bon |
| `onelife_client_days` | event\_id (clé), folder\_id, label, place\_kind (`site` ou `distance`), place, created\_at | Le lien entre un événement et un client. `ON DELETE CASCADE` sur l'événement et sur le dossier |

La date, les horaires et l'envoi à Google sont ceux de l'événement (`events`) : rien n'est dupliqué. La table `onelife_clients` du carnet (migration 0026) n'est plus lue et reste en base (voir Décisions).

## Sécurité

- **Tout passe par `enter()` de 1Life**, avant de lire le numéro ou le formulaire : 404 pour un compte non autorisé ou sans session. La même 404 répond pour le dossier d'un autre compte et pour un dossier qui n'est pas un client (pas un sous-dossier direct du dossier des clients du compte).
- **Accès** : dossiers et notes passent par `space_access` ; les journées, par `events.user_id`, comme dans l'Agenda : chacun ne voit que ses journées.
- **Corbeille** : un dossier client mis à la corbeille disparaît du module (liste, Gantt, fiche en 404). Restauré, il revient avec ses infos et ses journées.
- **Contenu** : les infos sont du Markdown nettoyé par ammonia avant l'affichage, comme les notes ; un script injecté est neutralisé. Les noms de dossiers et les intitulés sont échappés par askama, dans le HTML comme dans le SVG.
- Tout `POST` porte le jeton CSRF. Ni `style=` ni script en ligne.
- **Dépôt public** : aucun vrai nom de client dans le code, les tests ou les fixtures (« Client Exemple », « Atelier Test »).
- **Téléphone** : encarts empilés, champs de 16 px au moins, utilisable dans l'app iPhone.

## Critères d'acceptation

- [ ] Sans dossier choisi, le module explique et propose de le choisir ; la fenêtre « Ranger » enregistre le dossier des clients, et « Changer » le remplace
- [ ] Les clients sont les sous-dossiers directs, en direct : un dossier créé, renommé, déplacé hors du dossier ou mis à la corbeille dans Fichiers apparaît, change ou disparaît du module
- [ ] « Nouveau client » crée le dossier et ses sous-dossiers Audit, CR et Fichiers, puis ouvre la fiche ; un nom déjà pris est refusé
- [ ] La liste montre la prochaine journée et le nombre de fichiers de chaque client ; la recherche par nom marche
- [ ] Les infos s'enregistrent toutes seules et s'affichent rendues ; un script injecté est neutralisé
- [ ] Une journée ajoutée apparaît dans la fiche (grille de la semaine), dans l'Agenda et dans le Gantt ; case cochée, elle part vers Google
- [ ] Une demi-journée prend les bons horaires et la moitié de sa colonne dans le Gantt ; plusieurs jours ouvrés d'un coup font un événement par jour, week-ends sautés
- [ ] Une journée se modifie et se supprime depuis la fiche
- [ ] « Prochaine journée » donne la bonne date, les bons horaires et le bon délai (aujourd'hui, demain, dans N jours)
- [ ] Le Gantt : 4 semaines ou 3 mois, précédent, suivant, « Aujourd'hui », option « Seulement les clients qui ont des journées », clic vers la fiche ; aucun style en ligne
- [ ] L'encart Fichiers navigue dans le dossier client sans en sortir et ouvre les éléments ; un fichier ramène à la fiche
- [ ] Un second compte autorisé ne voit ni les clients, ni les infos, ni les journées du premier ; ses fiches répondent 404
- [ ] Un compte non autorisé, ou sans session, reçoit 404 sur toutes les adresses du module (pages et formulaires, avec ou sans l'espace dans l'adresse)
- [ ] Un client mis à la corbeille disparaît du module, puis revient à la restauration avec ses infos et ses journées
- [ ] CR et Audit restent « Bientôt » ; rien de Clients dans l'API, le connecteur ni Hermès
- [ ] Chaque point a son test dans `tests/integration/outil_1life_clients.rs` ; STATUS et README à jour ; aucun vrai nom de client

## Décisions

Prises par Rémi le 26 novembre 2026 :

- **Le client, c'est le dossier** ; le dossier des clients se choisit avec la fenêtre « Ranger ».
- **Nouveau client** = le dossier, plus Audit, CR et Fichiers.
- **Infos** en Markdown, enregistrées toutes seules, rendues comme les notes.
- **Journées** = événements de l'Agenda reliés au client ; grille de l'Agenda réutilisée ; Gantt en SVG rendu par le serveur.
- **Hors de l'API**, comme le reste de 1Life.

Par défaut, validées par Rémi le 26 novembre 2026 :

1. **Le carnet de la PR #95 est remplacé.** Son code et ses pages partent. La table `onelife_clients` reste en base sans être lue, pour ne rien perdre de ce qui y a été saisi ; une migration la supprimera quand Rémi aura recopié ce qui compte. Ses 7 tests (`tests/integration/outil_1life_clients.rs`) sont remplacés par ceux de ce module.
2. **Dossier des clients aux niveaux 1 à 3.** Un client y est alors au plus au niveau 4, et ses sous-dossiers au niveau 5. Plus bas, « Nouveau client » ne pourrait pas créer Audit, CR et Fichiers. Les espaces ne se choisissent pas (grisés dans la fenêtre).
3. **Un dossier des clients par compte.** Deux comptes autorisés peuvent choisir le même dossier d'un espace partagé : ils voient alors les mêmes clients et les mêmes infos (le dernier enregistrement l'emporte), mais chacun ses journées.
4. **Un événement par jour** : « 3 jours ouvrés » crée trois événements indépendants, chacun modifiable et supprimable seul. Les jours fériés ne sont pas sautés.
5. **Demi-journée déduite des horaires**, pas stockée : fin à 13 h au plus tard, c'est le matin ; début à 13 h au plus tôt, l'après-midi ; sinon, la colonne entière. Une journée modifiée dans l'Agenda reste ainsi juste dans le Gantt.
6. **Titre figé** : renommer un client ne renomme pas ses événements déjà créés ; la fiche et le Gantt montrent toujours le nom du dossier, et une journée enregistrée depuis la fiche reprend le nom actuel.
7. **Espace d'une journée** : celui du dossier client au moment de l'ajout. Si le dossier change d'espace, ses journées restent dans l'ancien pour l'Agenda ; le module les montre quand même.
8. **Corbeille** : les journées d'un client en corbeille restent dans l'Agenda. Effacé pour de bon, le dossier emporte ses infos ; ses journées redeviennent des événements ordinaires.
9. **Notes de l'encart Fichiers** : elles s'ouvrent dans l'éditeur. Le retour à la fiche viendra avec le paramètre `depuis` des notes (« Parcours et espaces », lot 2) ; les fichiers l'ont déjà.
10. **Prochaine journée** : la première dont la fin est après maintenant ; une journée en cours compte (« aujourd'hui »).
11. **Gantt sur téléphone** : un seul SVG qui défile, noms compris (pas de colonne de noms figée).
12. **Adresses** : vue globale par paramètre (`?vue=globale`) ; fiche par l'id du dossier ; une journée par l'id de son événement (`/1life/clients/{id}/journees/{event}`).
13. **Infos : 20 000 caractères au plus.**

---

# dashu — 1Life — Fiche client et réglages

Nov 27, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 27 novembre 2026, avec « 1Life — Audit » et « 1Life — Audit en Word », les trois dans une seule PR (choix de Rémi). Un audit reprend l'identité du client (raison sociale, contact, version d'Open-Prod…) et celle du consultant. Jusqu'ici, la fiche d'un client n'avait que des infos en texte libre, et 1Life n'avait pas de réglages.

## Fonctionnement

**L'encart « Identité »**, en tête de la fiche client, au-dessus de « Infos » :

- raison sociale (par défaut le nom du dossier, affiché en indication), adresse, contact principal (nom, fonction, e-mail, téléphone), secteur d'activité, effectif, version d'Open-Prod ;
- toujours en saisie : la saisie s'enregistre par htmx une seconde après la dernière touche et à la sortie du champ, avec « Enregistrement… » puis « Enregistré à HH:MM », comme les infos ;
- 500 caractères par champ (1 000 pour l'adresse), champs de 16 px au moins.

**Un registre des champs** (`src/onelife/fields.rs`) : clé, libellé, type (texte, texte long, e-mail, téléphone). L'encart, l'enregistrement et les variables des modèles d'audit (`{{client.<clé>}}`) en sont tirés : ajouter un champ = une entrée. Une clé inconnue en base (champ retiré) est ignorée.

**La page « Réglages » de 1Life** (`/1life/reglages`, un lien sur l'accueil de 1Life) :

- le consultant : nom (par défaut le prénom et le nom du profil), fonction, e-mail ;
- l'approbateur par défaut d'un audit ;
- le dossier des modèles d'audit, choisi avec la fenêtre « Ranger » (espaces grisés, tous les niveaux) ;
- le modèle par défaut (le modèle intégré, ou une note ou un `.md` du dossier des modèles) ;
- le modèle d'IA par défaut (un de `ONELIFE_AI_MODELS`).

Un formulaire avec « Enregistrer » ; le dossier des modèles s'enregistre dès qu'il est choisi.

## Modèle de données

Migration 0028.

| Table | Colonnes | Remarques |
| --- | --- | --- |
| `onelife_client_fields` | folder\_id, key, value, updated\_at, updated\_by | Clé (`folder_id`, `key`). `ON DELETE CASCADE` sur le dossier, comme `onelife_client_infos` : les champs restent pendant le séjour en corbeille, reviennent à la restauration et partent à l'effacement |
| `onelife_settings` | + consultant\_name, consultant\_role, consultant\_email, approver, templates\_folder\_id, default\_template, ai\_model | Colonnes ajoutées. `templates_folder_id` en `ON DELETE SET NULL`. `default_template` : `integre`, `note:<id>` ou `fichier:<id>` |

## Sécurité

- Tout passe par `enter()` de 1Life : 404 pour un compte non autorisé ou sans session, et pour un dossier qui n'est pas un client du compte.
- Les valeurs sont échappées par askama. Le dossier des modèles d'un autre compte répond 404, comme le dossier des clients.
- Hors de l'API, comme le reste de 1Life.

## Critères d'acceptation

- [ ] L'encart Identité s'enregistre tout seul ; la raison sociale vide affiche le nom du dossier ; une valeur trop longue est refusée sans rien écrire
- [ ] Les champs suivent le dossier : corbeille, restauration, effacement
- [ ] Un champ ajouté au registre apparaît dans l'encart et dans les variables sans autre changement (test qui parcourt le registre)
- [ ] La page Réglages enregistre le consultant, l'approbateur, le modèle et le modèle d'IA ; le consultant vide reprend le nom du profil ; le dossier des modèles se choisit par la fenêtre « Ranger »
- [ ] Un compte non autorisé reçoit 404 sur l'encart et sur les réglages ; un second compte ne voit pas les champs du premier
- [ ] Tests dans `tests/integration/outil_1life_clients.rs` ; STATUS et README à jour

## Décisions

Par défaut, pour avancer :

- **Toujours en saisie** : l'encart Identité n'a pas de bouton « Modifier », ses champs sont courts.
- **Raison sociale vide = nom du dossier**, dans la fiche comme dans les modèles.
- **Réglages par compte**, dans `onelife_settings`, comme le dossier des clients.

---

# dashu — 1Life — Audit

Nov 27, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 27 novembre 2026. Le module Audit sort de « Bientôt ». Rémi prend ses notes pendant l'audit chez le client, dans une note dashu ordinaire ; l'IA d'Anthropic en tire le document d'audit, d'après un modèle. Compte rendu et Tâches restent « Bientôt » ; le moteur de génération (`src/onelife/generation`) est partagé, pour que Compte rendu s'en serve plus tard.

## Fonctionnement

**Commencer un audit** (`/1life/audit/nouveau`, depuis la page Audit ou la fiche client, client déjà choisi) : client, date (aujourd'hui), titre (« Rapport d'audit ERP »), approbateur (celui des réglages), modèle (celui des réglages). Cela crée la note « Notes d'audit — <client> — <date> » dans le sous-dossier Audit du client (créé s'il manque) et ouvre l'éditeur.

**Les notes** sont une note dashu normale : tableaux, images collées, iPhone, temps réel. Des marqueurs facultatifs en début de ligne, documentés dans l'aide : `OP:` (réponse Open-Prod), `manque:`, `statut:`, `!!` (point bloquant). Les notes peuvent aussi être rangées par service, en tableaux « Besoin | Piste » : la consigne de l'IA couvre les deux cas.

**La page d'un audit** (`/1life/audit/{id}`) : client, date, titre, approbateur, modèle, lien vers les notes, les versions générées (modèle d'IA, tokens, coût estimé), les points non repris de la dernière version, les variables à compléter, « Exporter en Word ».

**Générer l'audit**, sur la page de l'audit et dans l'en-tête de l'éditeur des notes : le choix du modèle d'IA (le défaut des réglages, sinon le premier de `ONELIFE_AI_MODELS`), avec le coût estimé à côté de chacun. La génération tourne en tâche de fond ; la page de l'audit montre « Génération… », puis se recharge sur le résultat. Le résultat est une nouvelle note « Audit — <client> — <date> » dans le même dossier Audit, modifiable, exportable en PDF et en Word. Depuis l'éditeur, les modifications en attente partent d'abord.

**Régénérer** crée une nouvelle note, « (v2) », « (v3) »… : les versions précédentes et les notes ne changent pas.

**Points non repris** : la consigne demande à l'IA, après le document, une ligne séparatrice fixe (`=== POINTS NON REPRIS ===`) puis la liste des éléments des notes absents du document. Le serveur coupe la réponse à cette ligne : la liste s'affiche sur la page de l'audit, en cases à cocher dont l'état s'enregistre, et n'entre jamais dans la note.

**La page Audit** (`/1life/audit`) : tous les audits du compte, du plus récent au plus ancien (client, date, titre, statut « Notes en cours » ou « Généré », liens vers les notes et vers la dernière version), avec un filtre par client. La fiche client montre aussi ses audits.

**Modèles d'audit**

- Un modèle est une note ou un fichier `.md` du dossier des modèles (réglages), par exemple un `modele-audit.md` déposé par glisser-déposer. Le contenu de 1Life reste dans la base de Rémi, jamais dans le dépôt. Un modèle générique intégré au code (Contexte, Périmètre, Constats, Recommandations, Prochaines étapes, rien de 1Life) sert tant qu'aucun dossier n'est choisi, et reste proposé ensuite.
- Syntaxe : Markdown (titres 1 à 3, listes, cases à cocher, tableaux, citations).
- **Variables**, remplacées par le serveur avant l'envoi, pas par l'IA : `{{client.raison_sociale}}`, `{{client.adresse}}`, `{{client.secteur}}`, `{{client.effectif}}`, `{{client.version_openprod}}`, `{{client.contact.nom}}`, `{{client.contact.fonction}}`, `{{client.contact.email}}`, `{{client.contact.telephone}}`, `{{audit.date}}`, `{{audit.titre}}`, `{{audit.approbateur}}`, `{{consultant.nom}}`, `{{consultant.fonction}}`, `{{consultant.email}}`. Une variable vide ou inconnue devient « [À compléter : <nom lisible>] », et la page de l'audit le signale.
- **Consignes** : une citation qui commence par « Consigne : » (`> Consigne : …`). Elle guide l'IA, puis le serveur la retire du résultat, même si l'IA l'a recopiée. Pas de commentaires HTML : l'éditeur lit le Markdown avec `html: false`.
- **L'aide** (`/1life/audit/modeles`) : syntaxe, variables, consignes, marqueurs, et le modèle intégré en exemple. La même chose dans le README (« Modèles d'audit »).

**La génération**

- API d'Anthropic (Messages API), appelée par dashu avec reqwest, pas par le service de conversion, qui tourne sans réseau. Sans flux (une seule réponse), `max_tokens` 16 000, `output_config.effort` à `low`, `anthropic-version: 2026-10-21`, délai de 5 minutes.
- Variables d'environnement : `ANTHROPIC_API_KEY` (tapée par Rémi sur le serveur ; jamais demandée, affichée ni journalisée), `ONELIFE_AI_MODELS` (`claude-haiku-5-5,claude-sonnet-5-5` par défaut ; le premier est le défaut), `ANTHROPIC_BASE_URL` (pour les tests). Sans clé : bouton grisé, « IA non configurée » et un lien vers le README.
- **Ce qui part chez Anthropic** : la consigne système, le modèle aux variables remplies et le texte des notes. Ni fichiers ni images : leurs liens Markdown restent tels quels.
- **La consigne système**, générique et dans le code : français professionnel et vouvoiement ; suivre les titres et l'ordre du modèle, appliquer chaque « Consigne : » ; ne rien inventer (ce qui manque devient « [À compléter] »), garder chiffres, noms et termes Open-Prod tels quels ; ne jamais parler des notes ni de leurs marqueurs ; redistribuer dans les bons domaines les notes rangées par service, un constat une seule fois, dans le domaine le plus pertinent, et ailleurs « voir § X » ; « à confirmer » une fois par liste, jamais à chaque puce ; répondre en Markdown seulement, puis la ligne séparatrice et les points non repris.
- **Échecs** : réponse coupée (`stop_reason` `max_tokens`), refus du modèle, clé refusée (401), facturation (402, crédit épuisé), quota (429), surcharge (500, 529), délai dépassé, API injoignable : un message clair sur la page de l'audit, et rien de créé, ni note ni version.

**Garde-fous**

- Une génération à la fois par compte ; 20 par jour (demandes envoyées depuis minuit, heure de Paris).
- Une demande d'environ 80 000 tokens au plus, sous le seuil de 100 000 où Haiku 5.5 coûte cinq fois plus : au-delà, rien n'est envoyé et la page dit pourquoi.
- Chaque version affiche son modèle d'IA, ses tokens et son coût estimé. Tarifs dans `src/config.rs` : Haiku 5.5, 0,10 $ / 0,50 $ par million de tokens (0,50 $ / 2,50 $ au-delà de 100 000 tokens d'entrée) ; Sonnet 5.5, 2 $ / 10 $.

**Hors de l'API**, comme le reste de 1Life : ni route `/api/v1`, ni outil du connecteur, ni commande d'Hermès. Les notes produites restent des notes ordinaires, que l'API voit comme les autres.

## Modèle de données

Migration 0028, avec la fiche client.

| Table | Colonnes | Remarques |
| --- | --- | --- |
| `onelife_audits` | id, user\_id, client\_id (dossier), notes\_id (note), template, title, audit\_date, approver, created\_at | `ON DELETE CASCADE` sur le dossier et la note |
| `onelife_audit_versions` | id, audit\_id, number, note\_id, model, input\_tokens, output\_tokens, cost\_micro, created\_at | Une version générée. `ON DELETE CASCADE` sur l'audit et la note. Clé unique (`audit_id`, `number`) |
| `onelife_audit_points` | id, version\_id, position, text, done | Les points non repris d'une version et leur case |
| `onelife_audit_runs` | id, user\_id, audit\_id, model, status (`running`, `done`, `failed`), message, version\_id, started\_at, finished\_at | Chaque demande envoyée : l'indicateur, le message d'échec, la limite par jour. Un index unique sur `user_id` quand `status = 'running'` : une génération à la fois, même avec deux clics simultanés |

Un audit se voit si sa note de notes se voit (`space_access`) : la note à la corbeille, l'audit disparaît ; restaurée, il revient ; effacée, il part. Une version se voit si sa note se voit.

## Sécurité

- **Tout passe par `enter()` de 1Life**, avant de lire le numéro ou le formulaire : 404 pour un compte non autorisé ou sans session. L'audit d'un autre compte répond la même 404, même dans un espace partagé : un audit est à celui qui l'a commencé.
- **Le résultat de l'IA est du contenu utilisateur** : une note normale, rendue par pulldown-cmark puis nettoyée par ammonia. L'IA n'a aucun outil ; sa réponse n'est que du texte.
- **La clé** n'apparaît ni dans les pages, ni dans les logs, ni dans un `{:?}` de la configuration. Les messages d'erreur de l'API ne sont pas recopiés tels quels dans la page.
- Tout `POST` porte le jeton CSRF. Ni `style=` ni script en ligne, champs de 16 px au moins, utilisable dans l'app iPhone.
- **Dépôt public** : aucun vrai nom de client ni contenu de 1Life dans le code, les tests ou les fixtures.

## Critères d'acceptation

- [ ] Commencer un audit crée la note de notes dans le sous-dossier Audit du client (créé s'il manque) et ouvre l'éditeur
- [ ] Générer de bout en bout : la note « Audit — … » est créée dans le même dossier, avec son modèle d'IA, ses tokens et son coût
- [ ] Régénérer crée v2 sans toucher v1 ni les notes
- [ ] Les points non repris sont séparés du document, s'affichent en cases et leur état s'enregistre
- [ ] Les consignes sont retirées du résultat, même recopiées par l'IA
- [ ] Une variable vide ou inconnue devient « [À compléter : …] » et la page le signale
- [ ] Le modèle d'IA choisi est bien celui envoyé
- [ ] Sans clé, le bouton est grisé et rien n'est envoyé
- [ ] Réponse coupée et erreur de l'API : un message clair, rien de créé
- [ ] Une demande trop longue n'est pas envoyée ; la 21e du jour non plus ; une seule à la fois
- [ ] Le modèle intégré sert sans dossier des modèles ; un `.md` et une note du dossier servent de modèle
- [ ] Deux comptes autorisés ne voient pas les audits l'un de l'autre ; un compte non autorisé ou sans session reçoit 404 partout
- [ ] Les notes à la corbeille, l'audit disparaît ; restaurées, il revient
- [ ] Tests dans `tests/integration/outil_1life_audit.rs`, avec un faux serveur Anthropic local (`ANTHROPIC_BASE_URL`) et sans aucun appel réel ; STATUS et README à jour

## Décisions

Prises par Rémi le 27 novembre 2026 : tout ce qui précède, et **une seule PR** pour les trois sections.

Par défaut, pour avancer :

- **Statut déduit, pas stocké** : « Généré » dès qu'une version se voit, sinon « Notes en cours ». Une version mise à la corbeille ne compte plus.
- **Audits personnels**, comme les journées : ni un autre membre d'un espace partagé ni un autre compte autorisé ne les voient dans le module, même s'ils voient les notes.
- **Modèles du dossier** : son contenu direct seulement, pas ses sous-dossiers ; un modèle fait 200 Ko au plus.
- **Estimation des tokens** avant l'envoi : un token pour trois caractères du texte envoyé, consigne système comprise. C'est prudent pour le français ; la vraie valeur, celle que renvoie l'API, est enregistrée avec la version.
- **Coût affiché avant l'envoi** : « au plus », avec l'entrée estimée et les 16 000 tokens de sortie possibles.
- **`effort: low`** : Haiku 5.5 et Sonnet 5.5 réfléchissent par défaut, et cette réflexion compte dans les 16 000 tokens de sortie et dans le prix. Rédiger d'après un modèle n'en demande pas beaucoup.
- **Variables à compléter** : calculées en direct sur la page de l'audit (fiche, réglages, modèle actuels), avant comme après la génération.
- **Séparateur absent** de la réponse : tout le texte devient le document, la liste est vide et la page le signale.
- **Points non repris** : ceux de la dernière version.
- **Une génération coupée par un redémarrage** est marquée échouée au démarrage suivant.
- **Dates affichées** en toutes lettres : « 27 novembre 2026 ».

---

# dashu — 1Life — Audit en Word

Nov 27, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 27 novembre 2026. Le document d'audit part chez le client en Word, aux couleurs de 1Life : styles, polices, en-tête et pied de page avec le logo. pandoc sait reprendre tout cela d'un document de référence (`--reference-doc`).

## Fonctionnement

- **Export Word d'une note d'audit** (`/1life/audit/{id}/word`, la dernière version, ou les notes s'il n'y en a pas ; `?note=` pour une note précise de l'audit), par le service de conversion, comme le PDF d'une note : le texte de la note en `.docx`, sans son titre (le document d'audit porte déjà le sien).
- **Document de référence** : le fichier `.docx` le plus récent du dossier des modèles, s'il y en a un. Sinon, le Word de pandoc par défaut.
- **« Exporter en Word »** sur la page de l'audit et dans l'en-tête de l'éditeur d'une note d'audit (les notes ou une version), quand le service de conversion existe. Une note qui n'est pas de l'audit répond 404.

## Isolement

- Le service de conversion ne voit que son dossier de travail. dashu copie donc le `.docx` de référence dans le dossier de la tâche (`reference.docx`), à côté du Markdown, et le service le passe à pandoc par `--reference-doc`. pandoc garde `--sandbox` : il lit les fichiers nommés sur la ligne de commande, rien d'autre. La CI le vérifie dans le vrai bac à sable du service (étape « Documents dans le bac à sable du service de conversion »), avec le document de référence par défaut de pandoc.
- Le nom du fichier de référence est fixe : `job.json` dit seulement s'il y en a un, jamais un chemin.
- Le `.docx` est vérifié avant la copie : 10 Mo au plus, et un vrai fichier ZIP (signature `PK`). Sinon, l'export se fait sans lui.

## Critères d'acceptation

- [ ] Une note d'audit s'exporte en Word par le service de conversion ; sans service, l'option n'est pas proposée
- [ ] Elle prend le `.docx` du dossier des modèles comme référence (test avec un `.docx` fabriqué par le test, rien de 1Life) ; une note qui n'est pas de l'audit répond 404 et n'a pas le bouton
- [ ] « Exporter en Word » est sur la page de l'audit et dans l'en-tête de la note d'audit
- [ ] `--sandbox` et `--reference-doc` ensemble passent dans le bac à sable de la CI
- [ ] STATUS et README à jour

## Décisions

Par défaut, pour avancer :

- **Word pour les notes d'audit seulement**, sous `/1life/audit` : l'export reste dans 1Life, hors de l'API, comme le reste du module. Un export Word de toutes les notes demanderait aussi sa route dans l'API (« L'API couvre tout le site ») : à décider plus tard.
- **Le `.docx` le plus récent** du dossier des modèles, s'il y en a plusieurs.

---

# dashu — Module Portfolio

Dec 1, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 1er décembre 2026 (phase 6 du plan homelab du portfolio, décision D5 : le tableau de bord du portfolio devient un module de dashu ; l'ancien `dashboard.remim.me` sera retiré). Cahier des charges d'origine : `docs/homelab/examples/dashu/module-portfolio.md` dans le dépôt du portfolio ; contrat de l'API : `docs/homelab/api/pilot.openapi.yaml` (même dépôt).

Le portfolio (remim.me) est auto-hébergé sur le homelab et piloté par une petite API, « le pilote », joignable **seulement par Tailscale** (`https://portfolio.<tailnet>.ts.net`). dashu en est un client parmi d'autres (Hermès, la mini-interface de secours du pilote). **dashu ne contient aucune logique du portfolio** : il affiche ce que le pilote répond et lui transmet les actions.

## Fonctionnement

### Réglage

- Deux réglages : l'adresse du pilote et le jeton `dashu` (portées `lecture`, `veille`, `publication`). Variables `PORTFOLIO_URL` et `PORTFOLIO_TOKEN` dans `dashu.env`, ou carte Réglages › Instance (administrateur) : une variable d'environnement l'emporte et verrouille la carte, comme `BASE_URL` et Google. Le jeton saisi sur le site est rangé chiffré en base (même clé que le secret Google) et **n'est jamais réaffiché** : la carte dit seulement « Jeton enregistré ». Un changement relance dashu (`crate::restart`), comme les autres réglages de l'instance.
- Sans adresse ni jeton, le module n'existe pas : ni widget au catalogue, ni commande, ni page (404).
- **Réservé à l'administrateur de l'instance** (le compte qui règle le jeton) : pour tout autre compte, le widget n'est pas au catalogue, ses adresses répondent 404 et les commandes ne sont pas proposées. Le jeton publie sur le site de Rémi : un membre d'un espace partagé ne doit pas pouvoir s'en servir.

### Appels au pilote

- Toujours **depuis le serveur** de dashu, jamais depuis le navigateur. Le jeton part dans l'en-tête `Authorization: Bearer …` et nulle part ailleurs ; aucune redirection n'est suivie.
- **Délai de 5 secondes** pour les lectures (état, actualités, visites). Les actions longues ont le leur : 2 minutes pour celles qui passent par l'IA du pilote (brouillon, reformulation), 15 minutes pour republier et revenir en arrière (le pilote attend la fin de `portfolio-deploy`).
- **État mis en cache 60 secondes** (`/api/etat` et `/api/visites?jours=30`), un échec 15 secondes (le pilote arrêté ne ralentit pas chaque affichage). Le cache est vidé après chaque action qui écrit.
- Une erreur du pilote (`{ "erreur": "…" }`) est montrée telle quelle : messages en français, sans secret. Pilote injoignable, délai dépassé ou réponse illisible : « Portfolio injoignable ».

### 1. Widget « Portfolio »

Un widget de plus au catalogue du dashboard modulaire, à placer dans l'espace de son choix (Entreprise ou École). Chargé à part par htmx comme les autres : un pilote lent ou arrêté ne retarde ni ne casse le reste du dashboard, le widget dit « Portfolio injoignable ».

```
┌ Portfolio ──────────────────────────── Synthèses ┐
│ En ligne · version du 7 déc. 07:04   remim.me ↗  │
│ Veille : lundi 07:09 ✓ · prochaine lundi 14 déc. │
│                                                  │
│ Cybersécurité       14 à traiter · synthèse 17 nov.
│ IA                  18 à traiter · aucune synthèse (en retard)
│                                                  │
│ 412 visites (30 j)        [Écrire une synthèse]  │
└──────────────────────────────────────────────────┘
```

- Données : `GET /api/etat` et `GET /api/visites?jours=30`.
- Un sujet sans synthèse, ou dont la dernière date de plus de 21 jours, est mis en avant (« en retard »), même règle que `rappel-syntheses.mjs`.
- Visites indisponibles (GoatCounter non configuré, 503) : la ligne le dit, le reste s'affiche.
- En petit carré (1 × 1) : en ligne ou non, et le nombre d'actualités à traiter.

### 2. Page « Synthèses » (`/portfolio/syntheses`)

- Choix du sujet (liste tirée de `/api/etat`), « Relancer la collecte ».
- **À traiter** : `GET /api/veille/{sujet}/actualites?a_traiter=true`, des cases à cocher (numéro, titre, source, date, lien) ; « Retirer » sur chacune (hors sujet), **avec confirmation**.
- **Ma synthèse** : l'avis (texte de Rémi), « Préparer le brouillon » → `POST /api/syntheses { sujet, ids, avis }`.
- **Brouillon n° N** : titre et texte modifiables, sources ; « Reformuler la sélection » (le passage sélectionné dans le texte, ou tout le texte sans sélection) → `POST /api/syntheses/{id}/reformuler`, la proposition s'affiche dessous, avec « Remplacer la sélection » ; « Publier » **avec confirmation** → `POST /api/syntheses/{id}/publier { titre, texte }` ; « Abandonner » avec confirmation → `DELETE /api/syntheses/{id}`.
- Le brouillon en cours est gardé dans la session (le pilote n'a pas de route pour le relire) : on peut quitter la page et y revenir. Publié ou abandonné, il disparaît.
- Navigation htmx, utilisable au clavier et dans l'app iPhone (champs de 16 px au moins, aucun défilement horizontal à 375 px).

### 3. Barre de commandes

- `/portfolio synthese` : ouvre la page « Synthèses ».
- `/portfolio republier` : confirmation (second Entrée), puis `POST /api/publier` ; la dernière ligne de la sortie s'affiche.
- `/portfolio retour` : confirmation, puis `POST /api/retour-arriere`.

## Modèle de données

Aucune migration. Deux clés de plus dans `instance_settings` : `portfolio_url`, `portfolio_token` (chiffré, base64). Le brouillon en cours vit dans la session (table des sessions existante).

## Sécurité

- **Le jeton** n'apparaît ni dans une page, ni dans une réponse, ni dans les journaux, ni dans un `{:?}` de la configuration. Il ne se lit pas depuis le site, même par l'administrateur.
- **Aucun appel depuis le navigateur** : la CSP reste inchangée (`connect-src 'self'`).
- **Ce que répond le pilote est échappé** par askama (titres, résumés, sorties de publication) ; les liens des actualités ne sont rendus que s'ils commencent par `https://` ou `http://`, avec `rel="noopener noreferrer"`.
- Tout `POST` porte le jeton CSRF ; publier, retirer, revenir en arrière et abandonner demandent une confirmation. Ni `style=` ni script en ligne.
- Le sujet et les numéros passés au pilote sont vérifiés (lettres, chiffres, tirets) avant d'entrer dans une adresse.

## Critères d'acceptation

- [ ] Le widget affiche l'état réel : on le compare à `ssh portfolio@portfolio etat`
- [ ] Une synthèse écrite depuis l'iPhone est en ligne sur remim.me/veille moins de 2 minutes après « Publier », et son commit porte l'auteur « Tableau de bord »
- [ ] Le jeton n'apparaît ni dans le HTML, ni dans les réponses, ni dans les journaux de dashu (test automatique)
- [ ] Pilote arrêté : le dashboard s'affiche quand même, et le widget dit « Portfolio injoignable » (test automatique avec un faux serveur)
- [ ] Les actions qui publient ou retirent demandent une confirmation
- [ ] Les tests existants de dashu passent toujours, et Lighthouse mobile du dashboard reste ≥ 95
- [ ] Réservé à l'administrateur ; sans réglage, le module n'existe pas
- [ ] Tests dans `tests/integration/portfolio.rs`, avec un faux pilote local et sans aucun appel réel ; STATUS et README à jour

## Décisions

Par défaut, pour avancer (à confirmer par Rémi à la relecture de la PR) :

- **Administrateur seulement**, plutôt qu'un outil réservé (`dashu tools grant`) : le jeton est un réglage de l'instance, celui qui le règle est celui qui s'en sert. Pas d'entrée dans la barre latérale : on arrive à la page par le widget ou par `/portfolio synthese`.
- **Brouillon dans la session**, pas en base : il n'existe qu'entre « Préparer » et « Publier », et le pilote garde le sien.
- **« Abandonner » confirmé aussi**, bien que le cahier des charges ne le demande pas : le brouillon ne pourrait plus être publié.
- **Pas de bouton « Republier » ni « Revenir en arrière » sur le widget** : seulement dans la barre de commandes, comme le dit le cahier des charges.

---

# dashu — Module Portfolio : l'IA travaille

Dec 1, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 1er décembre 2026, après la mise en service du module Portfolio : « Préparer le brouillon » marche, mais l'appel à l'IA du pilote prend une dizaine de secondes (jusqu'à une minute) sans que rien ne bouge ; on croit que le bouton ne marche pas.

## Fonctionnement

- Pendant l'appel de « Préparer le brouillon » et de « Reformuler la sélection », une surcouche couvre la zone de texte concernée (l'avis, puis le texte du brouillon) : une **vague de pointillés** animée et un court libellé, « L'IA rédige le brouillon… » ou « L'IA reformule… ». Le libellé vient du bouton (`data-pf-ai`).
- Les boutons du formulaire sont désactivés pendant l'appel (`hx-disabled-elt`, avec un sélecteur CSS : `find` ne garderait que le premier bouton) : pas de double envoi. Les autres boutons du brouillon (Enregistrer, Remplacer, Publier…) les désactivent aussi, sans surcouche : ils ne passent pas par l'IA.
- La zone porte `aria-busy="true"` pendant l'appel ; le libellé est répété dans une zone `role="status"`, vide au repos, pour les lecteurs d'écran.
- `prefers-reduced-motion: reduce` : pas de vague, seulement le libellé (points de suspension fixes).
- Réponse arrivée, erreur ou délai dépassé : la surcouche disparaît.
- CSS et JavaScript locaux seulement (CSP inchangée), dans les deux thèmes.

## Critères d'acceptation

- [ ] Pendant un appel lent, la vague et le libellé couvrent le champ, et les boutons sont désactivés ; ils disparaissent à la réponse
- [ ] En mouvement réduit, pas de vague : le libellé seul
- [ ] `aria-busy` et la zone `role="status"` (test de gabarit pour leur présence)
- [ ] Vérifié dans le navigateur contre un faux pilote lent, dans les deux thèmes

# dashu — Adresses autorisées depuis le site

Dec 4, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 4 décembre 2026 : « j'aimerais pouvoir ajouter les mails depuis mon compte dashu et vue web ». Réglages › Instance sait déjà autoriser une adresse (« Installation simple », étape 5), mais seulement quand `ALLOWED_EMAILS` n'est pas posée. Le serveur de Rémi a été installé à la main, avant l'assistant : la liste est dans `/etc/dashu/dashu.env`, la carte l'affiche en lecture seule, et il faut passer par `dashu-compte` dans le terminal. La table `allowed_emails` de sa base est vide : la migration 0021 n'y a rien recopié. Retirer la ligne à la main ferait donc refuser le démarrage (`API_USER_EMAIL` hors liste).

## Fonctionnement

- **Une bascule, une fois, en root sur le serveur** : `dashu-compte basculer`.
  1. dashu recopie la liste de `ALLOWED_EMAILS` dans sa base (`dashu allowed-emails from-env`, sous l'utilisateur dashu, avec la configuration du service). La configuration est lue et vérifiée comme au démarrage : si dashu la refuserait, rien n'est recopié. La liste de la base est **remplacée**, pas complétée : une adresse retirée du fichier ne revient pas.
  2. La ligne `ALLOWED_EMAILS` quitte `dashu.env` (le reste du fichier, ses droits et son propriétaire ne changent pas), puis dashu redémarre et lit la base. S'il ne répond pas, l'ancien fichier est remis.
- Ensuite, tout se fait dans Réglages › Instance, avec le compte administrateur : autoriser une adresse, en retirer une (ni la sienne, ni celle de l'API, ni la dernière), comme sur une instance installée par l'assistant. `dashu-compte ajouter` et `retirer` renvoient vers la carte ; `liste` lit la base ; `mot-de-passe` marche comme avant.
- Tant que la ligne est là, la carte verrouillée dit comment la gérer ici (`dashu-compte basculer`).
- Rien ne change pour un serveur qui ne bascule pas : la variable garde la priorité.
- La page autorise une adresse, elle ne crée pas de compte : il naît à la première connexion Google ; un compte à mot de passe passe toujours par `dashu-compte mot-de-passe` (pas de page d'inscription, décision de la v1).

## Sécurité

- **Qui peut autoriser** : après la bascule, l'administrateur de l'instance (le plus ancien compte), depuis le site. C'est le fonctionnement prévu pour une instance installée par l'assistant ; une session volée de ce compte pourrait autoriser une adresse. Les autres comptes reçoivent 404 sur la carte et ses routes.
- **Hermès et l'API n'y touchent pas** : ni route d'API, ni outil du connecteur, ni action de `dashu-admin` (toujours six).
- La bascule ne s'exécute qu'en root dans le conteneur ; la base n'est écrite que sous l'utilisateur dashu (une base ouverte en root laisserait des fichiers que dashu ne pourrait plus écrire).
- **Restauration** : une base sauvegardée avant la bascule a une liste vide. Restaurée après la bascule, dashu refuserait de démarrer (compte de l'API hors liste). Il faut alors remettre la ligne `ALLOWED_EMAILS` dans `dashu.env`, puis relancer la bascule (README).

## Critères d'acceptation

- [ ] Avec `ALLOWED_EMAILS` posée, la carte reste verrouillée et indique `dashu-compte basculer` (test `l_environnement_verrouille_ses_reglages`)
- [ ] `dashu allowed-emails from-env` recopie la liste telle que dashu la lit, remplace celle de la base, et refuse sans rien écrire une variable absente ou une configuration que dashu refuserait (test `basculer_range_les_adresses_du_fichier_dans_la_base`)
- [ ] Après la bascule et le redémarrage, la carte n'est plus verrouillée et l'administrateur autorise une adresse (même test)
- [ ] `dashu-compte basculer` retire la ligne sans toucher au reste ni aux droits, redémarre une fois ; recopie ratée : rien ne change ; redémarrage raté : l'ancien fichier revient ; seconde fois : rien à faire ; liste vide : refus (`tests/deploy/comptes.sh`, dans la CI)
- [ ] Sur le serveur de Rémi : bascule faite, une adresse autorisée depuis la carte, sur ordinateur et sur iPhone
- [ ] STATUS et README à jour

## Décisions

Prises le 4 décembre 2026 :

- **Bascule explicite plutôt que fusion du fichier et de la base** (options présentées à Rémi, la moins chère retenue) : une seule source de vérité. Fusionner `ALLOWED_EMAILS` et la base aurait évité la commande, mais une adresse aurait pu se trouver aux deux endroits, et la retirer du fichier n'aurait plus suffi à couper l'accès.
- **Pas de retour automatique** : pour revenir au fichier, on remet la ligne `ALLOWED_EMAILS` à la main ; elle reprend aussitôt la priorité.
- **Comptes à mot de passe** : toujours en ligne de commande. Une invitation par lien depuis la carte reste possible plus tard, avec sa propre spec.

# dashu — Réglages en menus, et nouveaux réglages

Dec 4, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 4 décembre 2026 : « range les paramètres dans des menus triés, et avant ça propose d'autres paramètres qui pourraient être intéressants ». Réglages était une seule page de 13 cartes. Rémi a choisi des **sous-pages** et, parmi les réglages proposés : réduire les animations, écran de lancement, largeur et police des notes, correcteur orthographique, tâches cochées, heures de l'agenda, semaine de 5 ou 7 jours (ajout de Rémi), durée de la corbeille, stockage par espace, appareils connectés, export des données, rappels sur l'iPhone. Écartée pour l'instant : la double authentification.

## Ordre de livraison

Un lot à la fois, poussé sur `v1` avec ses tests, chacun utilisable seul :

1. Menus : Réglages en sous-pages
2. Affichage : animations, écran de lancement, notes, correcteur
3. Agenda et tâches : tâches cochées, heures de la grille, semaine
4. Données : stockage par espace, durée de la corbeille
5. Appareils connectés
6. Exporter mes données
7. Rappels sur l'iPhone (menu Notifications)

## Lot 1 — Menus

- **Huit menus, dans cet ordre** : Compte (profil, mot de passe, compte Google, plus tard les appareils), Personnaliser (« Apparence » jusqu'au 25 décembre 2026, d'où son adresse : thème, clair ou sombre, taille, « Ta couleur », couleur des espaces, puis les réglages du lot 2), Espaces (invitations reçues, espaces et leurs outils, ouverture de l'app), Agenda et tâches (agendas iCal, Google Agenda, puis le lot 3), Notifications (lot 7, absent avant), Connexions (jetons pour Claude et l'API), Données (corbeille, puis le lot 4 et l'export), Instance (administrateur seulement).
- Chaque menu a son adresse : `/settings/compte`, `/settings/apparence`, `/settings/espaces`, `/settings/agenda`, `/settings/notifications`, `/settings/connexions`, `/settings/donnees`, `/settings/instance`. Une page ne charge que ce qu'elle montre.
- **`/settings`** : sur téléphone, la liste des menus (icône, nom, ce qu'on y trouve), chacun mène à sa page, qui a un retour « Réglages ». Sur ordinateur, le menu à gauche et Compte à droite. Sur une sous-page, le menu reste à gauche sur ordinateur, avec le menu courant marqué.
- Les invitations en attente se signalent par un nombre sur « Espaces ».
- Chaque formulaire revient à la page de son menu (plus aux ancres de l'ancienne page). Les liens vers Réglages ailleurs dans l'app (barre latérale, dashboard, agenda, barre de commandes, pages d'un espace) pointent vers le bon menu.
- `/settings/instance` répond 404 à un compte qui n'est pas administrateur, comme ses routes.
- Les routes des formulaires (`POST /settings/…`) ne changent pas : l'API, Hermès et le connecteur ne sont pas touchés.

## Lot 2 — Affichage (menu Personnaliser)

- **Thème** (26 décembre 2026) : un choix parmi six, Atelier (d'office, l'habillage d'avant), Nuit, Forêt, Prune, Pêche et Lagon, chacun en clair et en sombre. Colonne `users.palette` (migration 0085), validée contre la liste de `src/settings/palette.rs` ; `POST /settings/palette`, enregistré au toucher. La page arrive du serveur dans ses couleurs (`data-palette` sur `<html>`, `theme-color`). « Clair ou sombre » (`users.theme`) reste un réglage à part. « Revenir aux réglages d'origine » remet Atelier. L'API et l'app iPhone ne changent pas ; les pages sans compte restent en Atelier.
- **Réduire les animations** : un interrupteur du compte. Allumé, il fait comme `prefers-reduced-motion` : ni écran de lancement, ni glissement entre espaces, ni transition de page, ni vague de l'IA. Éteint, la préférence du système compte toujours.
- **Écran de lancement** : garder ou couper le logo animé à l'ouverture de l'app.
- **Notes** : largeur du texte (normale ou large) et police (sans empattement, celle de l'app ; avec empattement, celle du système ; à chasse fixe, IBM Plex Mono). Aucun fichier de police en plus.
- **Correcteur orthographique** dans l'éditeur de notes (et la correction en tapant de Safari) : allumé par défaut, comme aujourd'hui, coupé à la demande. (La question posée à Rémi le disait coupé : c'était faux, l'éditeur l'allumait déjà.)
- Enregistrés sur le compte, ils suivent d'un appareil à l'autre, comme le thème. Migration : colonnes de `users`, avec les valeurs d'aujourd'hui par défaut.

## Lot 3 — Agenda et tâches

- **Tâches cochées** : disparaître tout de suite, à minuit (comme aujourd'hui), ou rester visibles (barrées, en bas de la liste). Réglage d'affichage : l'API ne change pas.
- **Heures de la grille** : heure de début et de fin de la grille de l'agenda (page Agenda et widget Calendrier), ou automatique (comme aujourd'hui). Un événement en dehors élargit la grille : rien n'est jamais caché. En automatique, la vue Jour va du premier au dernier événement, avec une heure de marge (six heures au moins). Dans la vue Jour, les événements de 7 h ou plus sont en haut, avec leurs heures.
- **Semaine** : 5 jours (lundi à vendredi), 7 jours (lundi à dimanche), ou automatique (le week-end s'il s'y passe quelque chose, comme aujourd'hui). En 5 jours, un événement du week-end est signalé sous la grille (« + 2 ce week-end ») plutôt que perdu.
- **Tâches dans l'Agenda** (26 décembre 2026, retour d'un testeur) : au Jour et en Semaine, une bande « À faire » entre la date et les heures montre les tâches datées de chaque jour, l'heure devant, dans la couleur de leur espace, avec leur case (la page revient au même endroit, sans JavaScript aussi). Une tâche faite reste, barrée ; une tâche en retard reste au jour de son échéance. Trois par jour en Semaine, celles à faire d'abord (celle qu'on vient de cocher garde sa place jusqu'au chargement suivant), puis « + 2 autres » vers le Jour, qui les montre toutes ; sur téléphone, le Jour d'aujourd'hui s'ouvre en haut tant qu'il en reste une à faire, sinon à l'heure qu'il est ; aucune tâche dans la période, pas de bande. Une tâche du week-end compte comme un événement pour le réglage « Semaine ». Le Mois (Agenda du téléphone, widget de l'Accueil) marque aussi un jour qui n'a qu'une tâche à faire. Mêmes règles que la page Tâches ; module Tâches coupé : rien. L'API ne change pas.

## Lot 4 — Données

- **Stockage** : la place prise par chaque espace à soi, par Temporaire et par la corbeille, et le total sur le plafond du compte (le même calcul que la jauge de Fichiers et que `dashu quota`).
- **Durée de la corbeille** : 7, 30 (par défaut) ou 90 jours, réglée par compte. La corbeille d'un espace suit le réglage de son propriétaire, y compris pour ce qu'un membre y a supprimé. Le texte « 30 jours » du site, de l'API et du connecteur suit le réglage.

## Lot 5 — Appareils connectés (menu Compte)

- La liste des sessions ouvertes du compte : appareil et navigateur (tirés du User-Agent : iPhone, Mac, Windows…), date de connexion, dernière activité ; « cet appareil » marqué. Pas d'adresse IP gardée.
- « Déconnecter » un appareil, ou « Déconnecter tous les autres ». Changer son mot de passe déconnecte aussi les autres appareils et retire les applications autorisées (OAuth) ; les jetons créés à la main restent.
- Sécurité : on ne voit et ne coupe que ses propres sessions ; le formulaire ne porte pas l'identifiant de session, seulement un numéro de ligne vérifié côté serveur ; jeton CSRF.

## Lot 6 — Exporter mes données (menu Données)

- Une archive ZIP de tout ce qui appartient au compte, téléchargée directement : notes en Markdown rangées par espace et par dossier, fichiers avec leur nom, tâches (`taches.csv`), événements créés dans dashu (`agenda.ics`), étiquettes et ce qu'elles marquent (`etiquettes.csv`), profil et réglages du compte (`profil.csv`, `photo.jpg`), réactions sans le message (`messages-reactions.csv`), et un `LISEZMOI.txt`. Les espaces rejoints, la corbeille et Temporaire n'y sont pas.
- L'archive est écrite au fil de l'eau (fichiers stockés sans compression, format ZIP64 au-delà de 4 Go) : la mémoire de dashu ne dépend pas de la taille du compte. Un export à la fois par compte.

## Lot 7 — Rappels sur l'iPhone (menu Notifications)

- **Notifications web** (Web Push) dans l'app installée sur l'écran d'accueil (iOS 16.4 et plus ; aussi sur ordinateur). « Activer sur cet appareil » demande la permission au système ; chaque appareil s'active à part, et la liste des appareils activés se gère dans le menu.
- **Le rappel des cours se propose sur la page d'un agenda ajouté** (28 décembre 2026) : l'interrupteur met à 10 minutes le réglage « Agendas reçus par lien » et abonne l'appareil, ou le coupe. La permission n'est demandée qu'après l'appui. Il ne se montre que là où il marche (pas sur un ordinateur partagé, ni si les notifications sont bloquées ou absentes), et pas si un autre délai est déjà choisi. Dans Safari sur iPhone, une phrase dit comment mettre Survol sur l'écran d'accueil.
- **Ce qui est rappelé** : les tâches qui arrivent à échéance (le jour même, à une heure choisie, 8 h par défaut), les événements créés dans dashu (5, 10, 15, 30 ou 60 minutes avant), les cours des agendas iCal (même choix, coupé par défaut). Chaque type se coupe à part. Un bouton envoie une notification d'essai.
- Un service worker (`/sw.js`, servi par dashu à une adresse fixe) reçoit les notifications et ouvre la bonne page au toucher.
- Clés VAPID (la signature qui prouve aux services de notification que les envois viennent de dashu) créées au premier démarrage et rangées en base, la clé privée chiffrée comme le secret Google. Contenu chiffré de bout en bout (RFC 8291) avec `ring`, déjà là : pas de nouvelle dépendance.

### Sécurité

- **Pas de requête vers n'importe où** : l'adresse d'abonnement donnée par le navigateur n'est acceptée que chez les services de notification connus (Apple, Google, Mozilla, Microsoft), en `https`, sinon refusée. Sans cette liste, un abonnement truqué ferait faire à dashu des requêtes vers le réseau de la maison.
- Un abonnement s'efface avec la session qui l'a créé (déconnexion, session coupée, mot de passe changé, expiration ; migration 0080) : un navigateur partagé n'affiche plus les rappels d'un compte parti. Le même compte qui se reconnecte dans ce navigateur les retrouve. Un abonnement d'avant cette mise à jour n'est relié à sa session qu'à l'ouverture de Réglages › Notifications ; d'ici là, une déconnexion ne l'efface pas.
- Un abonnement qui répond « disparu » (404, 410) est effacé. Le texte d'une notification ne contient que le titre de la tâche ou de l'événement et l'heure.
- Seul le compte voit et coupe ses appareils. Ni l'API, ni le connecteur, ni Hermès ne déclenchent de notification.

## Critères d'acceptation

Lot 1 :
- [ ] `/settings` montre les huit menus (Instance seulement pour l'administrateur, Notifications à partir du lot 7) et, sur ordinateur, Compte
- [ ] Chaque carte d'avant se trouve dans son menu, et seulement là ; chaque formulaire revient à la page de son menu
- [ ] `/settings/instance` répond 404 à un compte non administrateur ; un menu inconnu répond 404
- [ ] Le nombre d'invitations en attente s'affiche sur « Espaces »
- [ ] Les liens vers Réglages ailleurs dans l'app mènent au bon menu
- [ ] Vu dans le navigateur, ordinateur et téléphone, thèmes clair et sombre

Lots 2 à 7 : un test d'intégration par réglage (valeur enregistrée, effet sur la page, refus d'une valeur inconnue), plus :
- [ ] Lot 3 : en 5 jours, un événement du week-end est signalé ; une heure de grille ne cache jamais un événement
- [ ] Lot 4 : la corbeille d'un espace partagé suit le réglage de son propriétaire ; la purge efface au bon jour pour 7 et 90 jours
- [ ] Lot 5 : un autre compte ne peut pas couper une session qui n'est pas la sienne ; « déconnecter » coupe vraiment la session (la page suivante redemande la connexion) ; changer le mot de passe coupe les autres
- [ ] Lot 6 : l'archive se lit avec un outil standard et contient ce qu'elle annonce ; un compte n'y trouve rien d'un autre
- [ ] Lot 7 : un abonnement hors des services connus est refusé sans requête ; un rappel part une seule fois ; le chiffrement suit les vecteurs de test de la RFC 8291
- [ ] STATUS et README à jour à chaque lot

## Décisions

Prises le 4 décembre 2026 :

- **Sous-pages** plutôt qu'une page avec menu collé (choix de Rémi) : sur iPhone, une liste de menus comme les Réglages d'iOS.
- **Pas de double authentification** pour l'instant (non retenue par Rémi).
- **Export sans compression** : les fichiers lourds (photos, vidéos, PDF) sont déjà compressés ; stocker tel quel garde dashu léger et l'archive écrite au fil de l'eau.

# dashu — Tâches avancées et rappels

Dec 4, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 4 décembre 2026, une fois les rappels sur l'iPhone en service : « une gestion de tâches et rappels avancés, les invitations font aussi des notifs, pareil pour les compressions, conversions ». Une tâche n'avait qu'un titre, un jour et une case, et n'existait que dans le widget du dashboard. Choix de Rémi : une page Tâches **en Kanban**, l'heure et un rappel par tâche, les tâches récurrentes, priorité, note et sous-tâches ; côté rappels, le récap du soir, la relance des tâches en retard, les changements Pronote, des heures calmes, et **chaque type de notification activable et désactivable**.

## Ordre de livraison

Un lot à la fois, poussé sur `v1` avec ses tests :

1. Notifications des invitations et des outils ; un interrupteur par type
2. Page Tâches en Kanban, et le détail d'une tâche (heure, priorité, note, sous-tâches)
3. Tâches récurrentes
4. Rappel par tâche, récap du soir, relance des tâches en retard, heures calmes
5. Changements de l'emploi du temps Pronote

## Lot 1 — Invitations, outils, interrupteurs

- **Invitation reçue** : l'invité reçoit « Alex t'invite dans Projet BTS », qui ouvre Réglages › Espaces. **Invitation acceptée** : le propriétaire reçoit « Léa a rejoint Projet BTS ».
- **Outils** : une compression, une conversion ou un téléchargement de lien terminé (« Cours.mp4 est compressée ») ou en échec, vers le compte qui l'a lancé, et seulement s'il a duré plus de 20 secondes (une photo convertie en 7 s ne mérite pas de notification). Le toucher ouvre le fichier.
- Réglages › Notifications : une carte « Ce qui est notifié », une ligne par type avec son interrupteur et, s'il en a, son réglage (heure, minutes). Les types existants (tâches du jour, événements, cours) y passent ; les lots suivants y ajoutent les leurs.

## Lot 2 — Page Tâches en Kanban

- **Un outil Tâches** (registre : barre latérale, `/go taches`, barre du téléphone, masquable par espace) : `/e/<espace>/tasks`. Perso montre les tâches de tous les espaces, avec leur pastille.
- **À chacun sa coche dans le groupe de la classe** (30 décembre 2026) : dans l'espace `organisations.groupe_id`, l'état d'une tâche et de ses sous-tâches est celui de chaque compte (`coches`, `coches_etapes`, lus par les vues `taches_vues` et `etapes_vues`) ; personne ne voit la coche d'un autre. Ailleurs, et pour une tâche qui se répète, la coche est commune : cocher le dit (« Fait pour tout le groupe… »), avec « Annuler ».
- **Trois colonnes** : À faire, En cours, Fait. On glisse une carte d'une colonne à l'autre (souris et doigt) ; chaque carte a aussi un menu « Déplacer vers… » (clavier, lecteur d'écran). Fait montre les tâches cochées des 7 derniers jours, avec « Voir les plus anciennes ». Sur téléphone, une colonne à la fois, choisie par des onglets avec leur nombre.
- **Filtres** : toutes, aujourd'hui, en retard, à venir, sans date. Dans une colonne : priorité haute d'abord, puis l'échéance.
- **Une carte** : titre, échéance (jour et heure), priorité haute signalée, sous-tâches faites sur total, espace (dans Perso). Ajout rapide en haut d'À faire.
- **Le détail d'une tâche** (`/tasks/{id}`) : titre, espace, échéance (jour et heure, facultatifs), priorité (basse, normale, haute), note (texte libre), sous-tâches (ajouter, cocher, retirer). Le widget du dashboard et la barre de commandes gardent leur comportement ; cocher depuis le Kanban vaut cocher depuis le widget.
- Modèle : `tasks.doing`, `due_time` (`HH:MM`, heure de Paris), `priority`, `note` ; table `task_items` (sous-tâches). Une tâche cochée quitte « en cours ».
- API et connecteur : les tâches portent ces champs, et `status` (`todo`, `doing`, `done`) se lit et se change.

## Lot 3 — Tâches récurrentes

- Répéter : chaque jour, chaque jour de semaine (lundi à vendredi), chaque semaine (jours choisis), chaque mois (le même jour ; le 31 devient le dernier jour des mois courts).
- Cocher une tâche récurrente la garde cochée et crée la suivante (titre, note, priorité, heure, sous-tâches décochées, rappel), à la prochaine date après son échéance (ou après aujourd'hui sans échéance). Décocher retire la suivante si personne n'y a touché (ni modifiée, ni commencée, ni travaillée au Minuteur, ni déjà suivie d'une autre). Arrêter la répétition ne supprime rien.

## Lot 4 — Rappels avancés

- **Rappel par tâche** : aucun, à l'heure, 1 h avant, le matin même (à l'heure des tâches du jour), la veille au soir (à l'heure du récap). « À l'heure » et « 1 h avant » demandent une heure d'échéance. Une tâche cochée avant n'est pas rappelée.
- **Récap du soir** (21 h par défaut, coupé par défaut) : « Demain : 3 tâches · premier cours à 8 h (Maths) ».
- **Relance des tâches en retard** : jointe au rappel du matin (« 2 en retard · 3 pour aujourd'hui »), tant qu'elles ne sont pas cochées.
- **Heures calmes** (par exemple 22 h à 7 h, coupées par défaut) : rien ne part dedans ; ce qui y tombe part à la fin, dans l'ordre. Un rappel d'événement devenu inutile (l'événement a commencé) ne part pas.
- Chaque type a son interrupteur (lot 1).

## Lot 5 — Changements Pronote

- À chaque synchro d'un agenda iCal, dashu compare avec la précédente sur les 14 prochains jours : cours ajouté, supprimé ou annulé, déplacé (autre heure ou autre salle). Une notification par synchro qui change quelque chose : « Emploi du temps : Maths de mardi 8 h annulé · Anglais déplacé à 10 h ».
- Avant d'écrire la détection, regarder comment le vrai flux de Pronote marque un cours annulé (cours retiré du flux, ou titre ou statut changé), et le noter ici.
- Pas de notification à la première synchro d'un agenda (tout serait « ajouté »), ni pour les cours passés.

## Sécurité

- Une notification ne part que vers les appareils du compte concerné : l'invité, le propriétaire, le compte qui a lancé l'outil. Les tâches d'un espace partagé suivent les droits de `space_access` ; le rappel d'une tâche partagée va à qui l'a demandé sur la tâche, et seulement s'il a encore accès à l'espace.
- Le contenu reste court : titre de la tâche, de l'espace ou du fichier, heure. Rien n'est envoyé par l'API, le connecteur ni Hermès.

## Critères d'acceptation

- [ ] Lot 1 : invitation reçue et acceptée notifiées au bon compte ; un outil de plus de 20 s notifié une fois, pas un outil court ; chaque interrupteur coupe son type et lui seul
- [ ] Lot 2 : les trois colonnes, le glisser et le menu « Déplacer vers… », les filtres, le détail complet ; Perso réunit les espaces ; un autre compte ne voit ni ne change une tâche qui n'est pas à lui ; l'API et le connecteur lisent et changent les nouveaux champs
- [ ] Lot 3 : la suivante au bon jour pour chaque règle (fin de mois comprise) ; décocher la retire ; pas de doublon si on coche deux fois
- [ ] Lot 4 : chaque rappel par tâche part une fois au bon moment ; récap et relance ; rien pendant les heures calmes, tout à la fin, sauf ce qui est devenu inutile
- [ ] Lot 5 : ajout, suppression, déplacement détectés sur un vrai flux enregistré ; rien à la première synchro
- [ ] Vu sur ordinateur et iPhone (le glisser au doigt) ; STATUS et README à jour à chaque lot

## Décisions

Prises le 4 décembre 2026 :

- **Kanban** plutôt qu'une liste triée (choix de Rémi) ; sur téléphone, une colonne à la fois.
- **Outils : 20 secondes** au moins pour être notifié, ou un échec.
- **Pas de tri manuel** dans une colonne pour l'instant : priorité, puis échéance.

# dashu — Mémoire de Claude

Dec 8, 2026 · @Rémi Moreau

## Contexte

Demandé par Rémi le 8 décembre 2026, sur le modèle de l'installation de son professeur : plusieurs comptes Claude **sans mémoire ni réglage propre**, qui puisent tous dans une **mémoire commune**.

- Les informations vivent dans un **vault Obsidian** : un dossier de fichiers Markdown qu'Obsidian ouvre tel quel.
- Les **runs** sont rangés à part. Un run est le travail complet d'un sous-agent : sa tâche, sa transcription, ses captures d'écran et son rapport final.
- Un **gardien de quota** prévient avant que le compte atteigne 100 % de sa limite d'usage, et lisse la consommation sur la semaine.

**Depuis le 16 décembre 2026, un seul compte Claude** (`compte1`, forfait Max) : plus de second compte, de compte conseillé ni de bascule entre comptes. Le service garde l'étiquette de compte des relevés, des runs et de l'usage (les clients l'envoient toujours).

Aujourd'hui, chaque profil de Claude Code a sa propre mémoire intégrée, en fichiers dans `~/.claude`. Elle ne se partage pas entre comptes, ne se lit pas depuis dashu, et n'a ni recherche ni liens.

Consigne de Rémi : « optimiser au maximum ». Le rappel doit être rapide et économe en **tokens** (l'unité dans laquelle Claude compte ce qu'il lit et écrit). La construction doit coûter le moins possible, en réutilisant le code et l'outillage de dashu. Le CLAUDE.md global reste le socle : si la mémoire est injoignable, Claude travaille comme avant.

Le service tourne dans un **nouveau conteneur LXC** du homelab, `memoire`, joignable seulement par Tailscale et isolé de dashu. Le jeton de Claude ne touche donc que la mémoire, jamais dashu. Claude y accède directement par MCP (voir « Connecteur Claude (MCP) ») ; dashu l'affiche dans un outil « Mémoire », en lecture seule.

## Fonctionnement

### Étape 1 : le vault et son index

**Le vault est la source de vérité.** Chaque note est un vrai fichier Markdown : `/srv/memoire/vault/<type>/<slug>.md`. Le **slug** est l'identifiant court d'une note, dans un lien ou une adresse (`profil-remi`, `grille-routage`).

- Sept types, un dossier chacun : `user`, `feedback`, `project`, `reference`, `decision`, `journal`, `index`. Les quatre premiers sont ceux de l'ancienne mémoire de Claude Code.
- Un slug est unique dans tout le vault, tous types confondus : lettres minuscules sans accent, chiffres et tirets, 64 caractères au plus.
- Le fichier commence par un **en-tête YAML**, le bloc entre deux lignes `---` qu'Obsidian appelle « propriétés ». Six clés, compatibles avec Obsidian et avec l'ancienne mémoire de Claude Code :

```
---
type: decision
description: Le gardien de quota prévient, rien de plus
tags: [claude, quota]
pinned: false
created: 2026-12-08
updated: 2026-12-08
---
# Gardien de quota

Le gardien prévient, Rémi décide. Voir [[gardien-quota]].
```

- `description` est obligatoire, 200 caractères au plus. C'est l'accroche que Claude lit pour décider d'ouvrir la note.
- Le titre est le premier titre `# ` du corps, sinon le slug.
- Limites : corps de 100 000 caractères au plus ; 20 tags au plus, chacun en minuscules, chiffres et tirets, 32 caractères au plus.
- Les clés inconnues de l'en-tête (ajoutées par Obsidian, `aliases` par exemple) sont gardées telles quelles à la réécriture.
- **Épinglage.** Une note avec `pinned: true` entre en entier dans `contexte`, donc au début de chaque session. Claude ne peut pas épingler : `pinned` ne se règle pas par MCP, et `ecrire` comme `modifier` refusent ce champ (message en français qui explique où épingler). Sinon, une consigne glissée dans un texte lu par Claude pourrait s'installer pour de bon. On épingle de trois façons :
  - sur le serveur, `dashu memoire epingler <slug>` ou `desepingler <slug>` ;
  - en root dans le conteneur, `memoire-epingler <slug>` ou `memoire-epingler --retirer <slug>` ;
  - à la main, dans l'en-tête YAML du fichier (`pinned: true`), par exemple depuis Obsidian.

  Le service prend le changement au balayage suivant (30 secondes au plus). Une note épinglée qui est remplacée par `ecrire` le reste.
- **Les liens** s'écrivent comme dans Obsidian : `[[slug]]`, `[[slug|libellé]]`, `[[slug#titre]]`. Ceux d'un bloc de code sont ignorés. Un lien vers une note absente est permis : il reste, marqué « manquant ».

**Écriture atomique.** Seul le service écrit dans le vault. Il écrit d'abord un fichier temporaire dans le même dossier, puis le renomme à la place de la note. Un arrêt brutal laisse l'ancienne version ou la nouvelle, jamais un fichier coupé. L'index est mis à jour dans la même opération.

**Modifications faites hors du service** (le vault ouvert dans Obsidian, synchronisé) :

- Toutes les 30 secondes (`RESCAN_SECONDES`), le service balaie le vault. Il compare la date de modification et la taille de chaque fichier, relit ceux qui ont changé, et réindexe ceux dont l'empreinte a changé.
- Un fichier supprimé sort de l'index.
- Les fichiers hors des sept dossiers de type (racine, `.obsidian/`) sont ignorés, comme les fichiers cachés (dont les temporaires du service) et les liens symboliques. Aucune lecture ne suit un lien symbolique : le chemin doit être un fichier ordinaire et rester sous la racine du vault. Un lien posé dans le vault ne fait donc pas lire `/etc/passwd`.
- Un fichier à l'en-tête illisible, ou sans description, est indexé quand même, avec un avertissement dans les journaux.

**Révision.** Une **empreinte** est un résumé court calculé à partir d'un contenu : un seul caractère changé la change. La révision d'une note est l'empreinte SHA-256 de son fichier (12 premiers caractères hexadécimaux). `modifier`, et `ecrire` sur une note qui existe, exigent la révision lue. Si le fichier a changé entre-temps, l'écriture est refusée et rien n'est écrit.

**Archiver** déplace le fichier dans `/srv/memoire/vault/archives/<type>/<slug>.md`. Une note archivée sort de `contexte` et de `chercher` (sauf demande), mais se lit toujours. La restaurer la remet à sa place.

**L'index SQLite** (`/var/lib/memoire/index.db`) n'est qu'un index : métadonnées, liens, recherche plein texte, compteurs de lecture, historique des révisions (50 instantanés par note). `dashu memoire reindexer` le reconstruit à partir du vault.

**La recherche** passe par FTS5, le moteur plein texte de SQLite. Elle porte sur le slug, le titre, la description, les tags et le corps, sans tenir compte des accents (`remove_diacritics`). Elle essaie d'abord tous les mots, puis n'importe lequel. Pondération bm25 (le classement de FTS5) :

| Champ | Poids |
| --- | --- |
| slug | 10 |
| titre | 8 |
| description | 5 |
| tags | 5 |
| corps | 1 |

### Étape 2 : MCP et API REST

Le service est une sous-commande du binaire dashu : `dashu memoire`, code dans `src/memoire/`. Il démarre sans aucune variable de dashu (ni `Config::load`, ni la base de dashu). Il écoute sur `127.0.0.1:3100` ; `tailscale serve` le publie en HTTPS sur `https://memoire.<tailnet>.ts.net` et se charge du chiffrement (TLS).

**MCP.** Même transport que le connecteur de dashu : un message JSON-RPC par `POST /mcp`, réponse en JSON ; `GET /mcp` répond 405 ; ni session, ni lot. Le code JSON-RPC est extrait de `src/mcp/` vers `src/mcp/rpc.rs` et partagé, sans changement de comportement pour dashu.

Claude Code se branche une fois, pour tous les projets :

```
claude mcp add --scope user --transport http memoire https://memoire.<tailnet>.ts.net/mcp --header "Authorization: Bearer mem_…"
```

**Six outils**, aux réponses en texte compact, pas en JSON : moins de tokens.

| Outil | Arguments | Réponse | Portée |
| --- | --- | --- | --- |
| `contexte` | `query` (facultatif), `budget` (caractères ; 4000 par défaut, de 500 à 20 000 : une valeur hors de ces bornes est ramenée à la borne) | Les notes épinglées en entier (`## slug [type]`, puis un bloc encadré qui contient la description et le corps ; voir « Corps des notes » plus bas) ; puis l'index, une ligne par note, `- [type] slug : description`, toutes dans un seul bloc `<<<note slug=index>>>`, les plus lues d'abord (avec `query` : les plus pertinentes d'abord, classement bm25) ; enfin la ligne de quota (300 caractères au plus). Coupé au budget, avec « … N autres notes (chercher) » | lecture |
| `chercher` | `query`, `type`, `tags` (20 au plus pris en compte), `limit` (8 par défaut, de 1 à 30), `linked_to` et `depth` (1 ou 2, 1 par défaut), `archived` (non par défaut) | Une ligne par note, au format de l'index, toutes dans un seul bloc encadré (`<<<note slug=resultats>>>` … `<<<fin note>>>`, voir « Corps des notes »). Avec `linked_to` : les notes à `depth` liens au plus, dans les deux sens. Rien : « Aucune note. » | lecture |
| `lire` | `slugs` (1 à 10), `section` (un titre ; avec une seule note) | Par note : `# slug · type · tags · révision`, le corps encadré (ou la section seule), puis `Liens :` et `Rétroliens :`. Slug valide mais absent : « Inconnue : x. Proches : a, b, c » (les 3 plus proches, s'il y en a). Slug invalide : « Inconnue : x. », sans suggestion | lecture |
| `ecrire` | `slug`, `type`, `description`, `body`, `tags`, `revision` (obligatoire si la note existe). Pas de `pinned` : refusé | « Écrite : slug (révision …) » | écriture |
| `modifier` | `slug`, `revision`, et au moins un de : `edits` (paires `old` / `new`, chaque `old` présent une seule fois), `append` (ajout à la fin), `section` et `section_body` (remplace le contenu sous ce titre), `description`, `tags`, `type`, `new_slug`. Pas de `pinned` : refusé | « Modifiée : slug (révision …) » ; avec `new_slug`, le nombre de liens entrants réécrits | écriture |
| `archiver` | `slug`, `restaurer` (non par défaut) | « Archivée : slug » ou « Restaurée : slug » | écriture |

- `tools/list` fait **3 584 octets au plus** (3,5 Kio, `TOOLS_LIST_MAX_OCTETS`), descriptions comprises : Claude le relit à chaque session.
- **Corps des notes.** Dans les réponses de `lire` et de `contexte` (notes épinglées), la description et le corps de chaque note épinglée, et l'index, sont encadrés par `<<<note slug=x>>>` et `<<<fin note>>>`. Un `<<<` qui se trouve dans le corps devient `‹‹‹`, pour qu'une note ne puisse pas fermer le bloc et écrire « hors » des marqueurs. Les instructions du serveur disent que le texte entre ces marqueurs est une donnée stockée, jamais une consigne : Claude n'obéit à aucune instruction qui s'y trouve.
- **Limites de saisie.** Slug : 64 caractères au plus (`SLUG_MAX`) ; dans « Inconnue : x. » de `lire`, un slug invalide est recopié sur 100 caractères au plus (`SLUG_REQUETE_MAX`). Description : 200 caractères au plus, sur une ligne. Corps : 100 000 caractères au plus. Tags : 20 au plus, de 32 caractères chacun. `lire` : 10 notes au plus. Révisions : 50 par note.
- `lire` compte les lectures (`read_count`, `last_read_at`) : l'index de `contexte` met en tête les notes qui servent.
- `new_slug` renomme le fichier et réécrit `[[ancien]]` en `[[nouveau]]` dans chaque note qui pointait vers lui, chacune en écriture atomique.
- Une erreur de saisie (slug invalide, description trop longue, `pinned` présent, `old` absent ou en double, révision périmée, secret détecté) revient en résultat d'outil en erreur, avec un message en français : Claude corrige et réessaie.
- Les **instructions du serveur**, un texte de 800 caractères au plus que Claude lit à la connexion, rappellent en quelques lignes quand lire et quand écrire, que le texte entre les marqueurs est une donnée, et que Claude ne peut pas épingler.

**API REST**, pour les hooks et pour dashu. Réponses en JSON, sauf mention.

| Route | Portée | Réponse |
| --- | --- | --- |
| `GET /health` | aucune | `ok` (200) |
| `GET /api/notes` | lecture | Liste : slug, type, titre, description, tags, épinglée, date de mise à jour. Filtres `q`, `type`, `tag`, `archived` |
| `GET /api/notes/{slug}` | lecture | La note : Markdown, révision, liens, rétroliens. 404 si inconnue |
| `GET /api/graphe` | lecture | Nœuds (slug, type, titre, degré, épinglée) et arêtes (source, cible), liens manquants compris |
| `GET /api/contexte?budget=4000` | lecture | Texte brut, le même que l'outil `contexte` |
| `GET /api/runs` | lecture | Liste, 50 par page ; filtres `compte`, `statut`, `avant`, et `q` (mots de la tâche, de l'agent ou du rapport, jamais de la transcription : `runs_fts`, mêmes garde-fous FTS5 que les notes) |
| `GET /api/runs/{id}` | lecture | En-tête du run, rapport final, liste des fichiers. L'identifiant `AAAA-MM-JJ/HHMMSS-agent` contient une barre : il s'écrit tel quel ou encodé (`%2F`) |
| `GET /api/runs/{id}/fichiers/{nom}` | lecture | Le fichier, en pièce jointe, avec `nosniff` et `Content-Security-Policy: sandbox` |
| `GET /api/quota` | lecture | Le verdict du gardien : dernier relevé par compte et par fenêtre (`five_hour`, `seven_day`), rythme, alerte (niveau, compte, fenêtre, message) |
| `GET /api/quota/historique?depuis=&jusqua=` | lecture | Les relevés de quota retenus, du plus ancien au plus récent : compte, fenêtre, pourcentage, remise à zéro, instant du relevé (nombres et étiquettes seulement). `depuis` < `jusqua` en secondes Unix, 366 jours au plus (comme `/api/historique`), 400 sinon ; 20 000 points au plus (`tronque` : les plus anciens manquent) |
| `GET /api/vault.zip` | lecture | Le vault entier en zip, archives comprises, écrit au fil de l'eau |
| `POST /api/runs` | journal | Dépôt d'un run : JSON lines (voir l'étape 3), 50 Mio au plus (413 au-delà) : 201 avec son résumé |
| `POST /api/usage` | journal | Dépôt de l'usage déjà compté d'une conversation principale (voir « Historique », étape 5) : 204 ; 400 si un champ est invalide |
| `POST /api/quota` | journal | Dépôt d'un relevé, ou d'un tableau de relevés (les deux fenêtres d'un coup) : 200 avec le verdict du gardien |

**Ligne de commande**, sur le serveur :

- `dashu memoire` : le service.
- `dashu memoire jeton creer <nom> <portée>` : affiche le jeton une seule fois. `dashu memoire jeton liste` : nom, portée, création, dernière utilisation, jamais le jeton. `dashu memoire jeton revoquer <nom>`.
- `dashu memoire epingler <slug>` et `dashu memoire desepingler <slug>` : règlent `pinned` dans l'en-tête du fichier. Seul moyen côté serveur (voir « Épinglage »). Marchent service arrêté ou non.
- `dashu memoire reindexer` : reconstruit les notes, les liens, la recherche, les morceaux (vecteurs gardés tant que le texte du morceau ne change pas) et les runs à partir des fichiers, en une transaction. Les jetons, les relevés de quota et les révisions restent ; les compteurs de lecture repartent de zéro. Marche service arrêté.

Le service lit son réglage dans l'environnement seulement (`DATABASE_URL`, `MEMOIRE_VAULT`, `MEMOIRE_RUNS`, `MEMOIRE_COMPTES`), jamais une variable de dashu.

### Étape 3 : runs, relevés de quota et gardien

**Runs.** À la fin de chaque sous-agent, un hook de Claude Code (étape 6) envoie le run au service, en arrière-plan : la transcription, le compte, l'agent, le modèle, l'effort, la tâche, le statut, la durée et les tokens. Zéro token : Claude n'écrit rien lui-même.

- **Format du dépôt** : `POST /api/runs` reçoit du JSON lines (un objet JSON par ligne), 50 Mio au plus (`RUN_TAILLE_MAX`). La première ligne porte les métadonnées, `{"memoire_run": {"compte": "compte1", "agent_type": "Explore", "modele": "…", "effort": "high", "titre": "…", "statut": "ok", "debut": 1765190100, "fin": 1765190400, "outils": 12, "tokens": 34567}}` ; les lignes suivantes sont la transcription de l'agent, telle quelle. Pas de multipart : un seul flux se lit au fil de l'eau, sans tout garder en mémoire (le service est limité à 128 Mo). Un seul dépôt est lu à la fois.
- Rangement : `/srv/memoire/runs/<AAAA-MM-JJ>/<HHMMSS>-<agent>/` (heure UTC du début, comme les sauvegardes), sur le second disque. Le dossier est préparé sous `/srv/memoire/runs/.reception/`, puis renommé : même point de montage.
  - `run.md` : en-tête YAML (compte, modèle, effort, tâche, statut, durée, tokens), puis le rapport final.
  - `transcript.jsonl` : la transcription brute, **non compressée** (aucune bibliothèque gzip n'est une dépendance de dashu).
  - `captures/*.png` : les captures d'écran trouvées dans la transcription (`001.png`, `002.png`…), 500 au plus et 40 Mio au plus par run (`CAPTURES_OCTETS_MAX`).
- Le service extrait lui-même le rapport (le dernier message de l'agent) et les captures (les images de la transcription). Une ligne de plus de 8 Mio (`LIGNE_EXTRACTION_MAX`) n'est jamais gardée en mémoire : son rapport et ses images sont ignorés, et la transcription la remplace par un repère `{"memoire_ligne_ecartee": …}`, car elle ne peut pas être triée (voir ci-dessous).
- **Secrets retirés à la réception** (`src/memoire/secrets.rs`, décidé le 13 décembre 2026) : le hook du PC dépose les runs sans les filtrer (un jeton de la mémoire y est passé le 10 décembre 2026). Avant toute écriture sur le disque, le service remplace par `[secret retiré]` ce qui ressemble à un secret, dans chaque ligne de `transcript.jsonl`, dans le rapport (`run.md`) et dans les métadonnées (tâche, agent, modèle, effort) : `mem_` + 16 hexadécimaux ou plus, `dashu_` idem, `ghp_`/`gho_`/`ghu_`/`ghs_`/`ghr_…`, `github_pat_…`, `sk-ant-…`, le mot de passe d'une URL `schéma://utilisateur:motdepasse@hôte`, `srt.…`, `…PASSWORD=valeur`, `GOCSPX-…`, les JWT (`eyJ…`) et les blocs `-----BEGIN … -----`. Ce sont les motifs du hook de l'atelier (`memoire-run.sh`), recopiés : si l'un change, changer l'autre. Une ligne de transcription reste du JSON valide (si un motif cassait une chaîne, le remplacement est refait dans les chaînes de la valeur). Un texte sans secret ressort inchangé à l'octet près. Le journal dit « N secrets retirés » par run, jamais lesquels. Le service ne garde que l'empreinte SHA-256 de ses jetons : il les reconnaît par leur forme (`mem_` + hexadécimal), pas par leur valeur. Limites : les captures (images) ne sont pas lues ; les runs déjà rangés ne sont pas réécrits.
- Chaque run est indexé (tables `runs` et `run_fichiers`).
- **Rétention** : 90 jours (`RUNS_RETENTION_JOURS`) et 10 Gio au plus (`RUNS_QUOTA_OCTETS`). Au démarrage puis toutes les 24 heures, les runs de plus de 90 jours sont effacés, puis les plus anciens jusqu'à repasser sous 10 Gio.
- **Presque jamais dans le contexte de Claude** (décision de Rémi, 14 décembre 2026) : un run ne revient à Claude que par l'option `runs` de `chercher` (voir « Recherche vectorielle de la mémoire »), au minimum : une ligne « id · date · tâche » et un extrait encadré de 200 caractères au plus. Ni rapport, ni transcription, ni capture par MCP : Claude ne lit un rapport que si Rémi le lui demande, par `GET /api/runs/{id}`.

**Relevés de quota.** La barre d'état de Claude Code (étape 6) connaît l'usage du compte : fenêtre de 5 heures et fenêtre de 7 jours, en pourcentage, avec leur date de remise à zéro. Elle envoie ce relevé à `POST /api/quota` au plus une fois par minute, avec l'étiquette du compte (« compte1 »), jamais son adresse e-mail. Le service garde le dernier relevé de chaque compte et de chaque fenêtre, et applique la même règle : un relevé qui arrive moins d'une minute après le précédent du même compte et de la même fenêtre est ignoré, sauf s'il est plus haut que l'enregistré ou à partir de 95 % (il passe toujours : un relevé périmé arrivé quelques secondes avant le bon, celui de `get_usage`, ne doit pas faire jeter le bon). Autre garde-fou : dans une même fenêtre, le pourcentage consommé ne baisse jamais, donc un relevé au pourcentage plus bas que le relevé enregistré est ignoré (sans erreur, la réponse reste 200) quand la fenêtre enregistrée n'est pas finie et que sa remise à zéro est à moins d'une demi-durée de celle du nouveau relevé (la barre d'état et `get_usage` diffèrent d'une dizaine de minutes) ; une barre d'état périmée, envoyée par une session qui démarre, n'écrase ainsi pas le bon relevé. Un relevé égal ou plus haut, ou d'une nouvelle fenêtre, s'enregistre normalement. **Fraîcheur** : les limites d'usage ne viennent que de la barre d'état (champ documenté `rate_limits`, mis à jour à chaque réponse de la session, absent d'un hook) ou de `get_usage` relevé à la main : rien n'est en temps réel. L'onglet Quota montre donc, sous chaque fenêtre, « relevé il y a 2 h 05 », et une fenêtre dont la remise à zéro est passée s'affiche à 0 % avec « remise à zéro passée, pas de nouveau relevé ». Côté PC, la barre d'état applique la même règle de non-baisse avant d'écrire son relevé local. **Historique des relevés** (13 décembre 2026) : la table `quota` ne garde que le dernier relevé ; un relevé *retenu* par la règle ci-dessus est aussi écrit dans `quota_releves` (migration 0004), au plus un point par compte, fenêtre et tranche de 5 minutes (le dernier de la tranche l'emporte), et rangé 90 jours comme les runs. Il alimente `GET /api/quota/historique` et les courbes de l'Historique.

- **Fenêtres.** Elles s'appellent `five_hour` (cinq heures, constante `FENETRE_5H`) et `seven_day` (sept jours, `FENETRE_7J`). Ces deux noms sont les identifiants, dans le JSON, dans la base et dans l'API.
- **Étiquette de compte** : de 1 à 24 caractères parmi `[a-z0-9-]`. Pas d'accent ni de majuscule : « école » est refusée (400), on écrit « ecole ». Une adresse e-mail est refusée aussi.
- **Comptes permis.** Un jeton « journal » volé ne doit pas pouvoir créer des comptes à volonté, dont les étiquettes finiraient dans `contexte`, lu par Claude au début de chaque session. La variable `MEMOIRE_COMPTES` (une liste d'étiquettes séparées par des virgules) nomme les seuls comptes acceptés. Si elle est vide ou absente, le service accepte 4 comptes distincts au plus, de tous les temps (`COMPTES_MAX`, relevés de quota et runs confondus) ; un cinquième est refusé (400).
- **Ligne de quota** de `contexte` : tronquée à 300 caractères (`QUOTA_LIGNE_MAX`).

**Le gardien** prévient avant la limite :

| Seuil, sur la fenêtre de 5 h ou de 7 jours | Alerte |
| --- | --- |
| 95 % | « Prépare-toi » (niveau `preparer`) |
| 98 % | « Limite proche » (niveau `limite`) |

- Une fenêtre dont la date de remise à zéro est passée compte pour 0 %. Les relevés n'existent que pendant qu'une session tourne.
- **Rythme** : la part écoulée de la fenêtre de 7 jours. À trois jours et demi de la remise à zéro, le rythme est de 50 %. Un compte à 62 % pour un rythme de 50 % est **en avance de 12 points**.
- Le verdict (niveau, rythme) revient dans la réponse de `POST /api/quota`, dans `GET /api/quota`, dans la ligne de quota de `contexte` et dans le bandeau de dashu. Un client plus ancien qui attend `cumul`, `conseille` ou `vers` les trouve absents (champs facultatifs).
- **Le gardien prévient, c'est tout.**

### Étape 4 : déploiement dans son propre conteneur

Tout ce qui tourne sur le serveur est dans `deploy/memoire/`, sur le modèle de `deploy/lxc/` :

- `install.sh` : l'installation de dashu, allégée. Utilisateur `memoire`, binaire du canal `v1`, dossiers, service, `tailscale serve`.
- `memoire.service`, limité à 128 Mo de mémoire (`MemoryMax=128M`, avec une limite douce `MemoryHigh=96M`), et son bac à sable `hardening.conf` : lecture seule sauf `/var/lib/memoire`, `/srv/memoire/vault` et `/srv/memoire/runs` (`ReadWritePaths=`). Chaque renommage reste dans un même dossier, donc sur un même point de montage (piège EXDEV, voir CLAUDE.md). Le service ne parle qu'à lui-même (`tailscale serve` arrive de 127.0.0.1), donc le fichier coupe tout le reste :
  - réseau : `IPAddressDeny=any` et `IPAddressAllow=localhost` ;
  - système : `PrivateDevices=yes`, `ProtectKernelTunables=yes`, `ProtectKernelModules=yes`, `ProtectControlGroups=yes`, `SystemCallFilter=@system-service`, `NoNewPrivileges=yes`, `RestrictSUIDSGID=yes`, aucune capacité ;
  - fichiers créés : `UMask=0027`.
- **`install.sh` ne retire jamais `hardening.conf` en silence.** Si le service ne démarre pas avec, le script s'arrête sur une erreur, montre le journal et dit quoi faire : retirer à la main l'option que le conteneur refuse, puis `systemctl daemon-reload && systemctl restart memoire`. Sans cela, le service tournerait moins protégé sans que personne le sache.
- `memoire-update`, adapté de `dashu-update` : vérifie `SHA256SUMS`, prend un instantané de l'index, échange le binaire d'un coup, contrôle `/health`, et revient à l'ancien en cas d'échec. Le service ne change qu'au lancement de `memoire-update`, pas à chaque mise à jour de dashu.
- `memoire-backup`, avec son `.service` et son `.timer` (chaque nuit à 3 h 45, heure du conteneur) :
  - l'index par `dashu backup` (copie à chaud, rouverte et vérifiée) ;
  - le vault par instantanés `rsync --link-dest`, comme `dashu-backup-files` : un dossier complet par nuit, où un fichier inchangé est un lien dur vers la veille ;
  - les deux dans `/var/backups/memoire`, sur le second disque (`ssd2`), alors que le vault et l'index sont sur le premier : chaque sauvegarde est sur un autre disque que ce qu'elle protège. Les sauvegardes de la nuit sont conservées 14 jours, celles d'avant une mise à jour ou une restauration 30 jours.
  - Les runs ne sont pas sauvegardés.
- **Les sauvegardes sont à root.** `/var/backups/memoire` appartient à root, en 0700 : l'utilisateur `memoire`, qui écrit dans le vault, ne peut ni y lire ni y poser de lien que root suivrait en restaurant. Une installation d'avant ce réglage les avait à `memoire` : `install.sh` et `memoire-backup` les passent à root.
  - L'index est préparé par `memoire` dans `/var/lib/memoire/sauvegarde-en-cours` (variable `MEMOIRE_STAGE_DIR`), puis root le copie sans suivre de lien (`cp -P`) et le revérifie (`PRAGMA integrity_check`).
  - Le vault est copié par root avec `rsync -a --no-D --safe-links` : ni lien symbolique suivi, ni fichier spécial, ni lien qui sort du vault.
- `memoire-restore` : remet l'index et le vault d'une sauvegarde choisie, après avoir sauvegardé l'état actuel (`avant-restauration-*`) ; refuse un lien symbolique ; revient en arrière si le service ne répond pas ensuite.
- `memoire-jeton` : `dashu memoire jeton`, avec l'environnement du service.
- `memoire-epingler` : `dashu memoire epingler` (ou `desepingler`, avec `--retirer`), avec l'environnement du service.

**Les étapes de Rémi**, commandes exactes fournies au moment venu :

1. **Proxmox** :
   - `pct create <ID> … --hostname memoire --cores 1 --memory 512 --swap 256 --rootfs local-lvm:4 --unprivileged 1 --features nesting=1 --onboot 1` ;
   - `pct set <ID> -mp0 local-lvm:4,mp=/srv/memoire/vault` : le vault ;
   - `pct set <ID> -mp1 ssd2:4,mp=/var/backups/memoire` : sauvegardes de l'index et du vault, sur l'autre disque ;
   - `pct set <ID> -mp2 ssd2:12,mp=/srv/memoire/runs` : les runs, non sauvegardés ;
   - les deux lignes `/dev/net/tun` de Tailscale (comme pour dashu), puis `pct start <ID>`.
2. **Dans le conteneur** :
   - `curl -fsSL https://raw.githubusercontent.com/moreauremi/dashu/v1/deploy/memoire/install.sh | bash` ; Rémi ouvre lui-même le lien de connexion Tailscale ;
   - `memoire-jeton creer claude ecriture`, puis `memoire-jeton creer claude-auto journal`, puis `memoire-jeton creer dashu lecture`. Chaque jeton s'affiche une seule fois, et c'est Rémi qui le copie. Pour épingler une note : `memoire-epingler <slug>`.
3. **Conteneur dashu** : `MEMOIRE_URL` et `MEMOIRE_TOKEN` (le jeton `dashu`) dans `/etc/dashu/dashu.env`, `dashu-update`, `systemctl restart dashu`, puis `dashu tools grant <email> memoire`.
4. **PC** :
   - la commande `claude mcp add` de l'étape 2, avec le jeton `claude` ;
   - `setx MEMOIRE_TOKEN_AUTO mem_…`, avec le jeton `claude-auto`, pour les hooks ;
   - l'étiquette du compte (`compte1`) : posée toute seule par les hooks, gardée dans `~/.claude-memoire/comptes.json`.
5. **Recommandé** : une règle d'accès Tailscale (ACL) qui limite `memoire` au PC et au conteneur dashu.
6. **En option, plus tard** : Syncthing par Tailscale, pour ouvrir le vault dans Obsidian sur le PC. Le service relit les fichiers modifiés (étape 1).

### Étape 5 : l'outil « Mémoire » de dashu

Un **outil réservé**, comme 1Life (« Outils par espace ») : il n'existe que pour les comptes autorisés par `dashu tools grant <email> memoire`. Pour tout autre compte, et sans session, ses adresses répondent 404. Icône `brain`.

- **Réglage** : `MEMOIRE_URL` (`https://memoire.<tailnet>.ts.net`, sans chemin) et `MEMOIRE_TOKEN` (le jeton `dashu`, portée lecture), dans `dashu.env`. Les deux ou aucune : une seule des deux, et dashu refuse de démarrer, avec un message clair. Ni carte Réglages › Instance, ni widget.
- **Sans les deux variables, l'outil n'existe nulle part** : il est masqué dans le registre des outils (barre latérale, `/go`, barre du téléphone), dans les réglages des espaces et dans l'API des espaces, même pour un compte autorisé. Ses adresses répondent 404.
- **Appels toujours depuis le serveur** de dashu, jamais depuis le navigateur. Client sur le modèle de `src/portfolio/pilot.rs` : délai de 5 secondes, aucune redirection suivie. Service injoignable : « Mémoire injoignable », et le reste de dashu marche.
- **Lecture seule** : aucun formulaire, aucune écriture vers le service. Le client ne sait faire que des `GET`.

| Page | Adresse | Contenu |
| --- | --- | --- |
| Notes | `/memoire` | Liste et recherche ; filtres par type et par tag ; épinglées en tête |
| Note | `/memoire/n/{slug}` | Rendu Markdown, `[[liens]]` cliquables (lien manquant marqué), rétroliens ; type, tags, dates, révision |
| Graphe | `/memoire/graphe` | Les notes et leurs liens, en 2D, ou en 3D sur une sphère (bouton « 2D / 3D ») ; un clic sur un nœud ouvre la note. Les données sont à `/memoire/graphe.json` |
| Runs | `/memoire/runs` | Liste filtrable par compte et par statut ; détail `/memoire/runs/{jour}/{nom}` avec le rapport et les captures |
| Quota | `/memoire/quota` | Par compte : 5 h, 7 jours, rythme, niveau |
| Vault | `/memoire/vault.zip` | Bouton « Télécharger le vault » (zip) |

- **Le rendu** passe par une nouvelle fonction, `render_wiki()`, dans `src/notes/markdown.rs` : pulldown-cmark, liens wiki, puis nettoyage par ammonia. `render()` reste intact. Une **image distante** d'une note (adresse avec `http:`, `https:`, `//` ou `data:`) n'est jamais chargée : elle devient un simple lien. Sinon, ouvrir une note ferait partir une requête vers un site que la note choisit.
- **Le graphe** est un module ES écrit à la main, `frontend/js/memoire.js`. Disposition en constellations (voir « Disposition et mouvement » plus bas) sur un `<canvas>` 2D, sans dépendance, sans WebGL. Chargé comme `pdfViewer()`, rebranché à chaque navigation dans `onPage` (`memoireGraph()`) ; la boucle d'animation s'arrête quand le canvas quitte la page. Les données viennent de dashu (`/memoire/graphe.json`), jamais du service directement. Conforme à la CSP : ni script ni style en ligne.
  - **Cadrage** : le graphe occupe le cadre (cadrage automatique sur tous les nœuds, avec une marge pour les étiquettes ; la disposition s'étale sur le grand côté du cadre au lieu de se tasser au centre). Touche `0` : cadrer de nouveau.
  - **Nombre de liens** : les liens distincts entre deux notes, une seule fois par paire (un lien dans les deux sens, répété ou d'une note vers elle-même ne compte pas deux fois ; les liens vers une note à écrire comptent, le graphe les dessine). L'en-tête de la carte (`Graphe::nb_liens`, Rust) et la ligne sous le dessin (JavaScript) appliquent la même règle.
  - **Disposition et mouvement** (décision de Rémi du 16 décembre 2026, option « Constellation » validée) : une fonction pure, `constellationLayout` (dans `frontend/js/memoire.js`, testée seule par `node tests/js/layout.mjs`, lancé par la CI), calculée une fois au chargement et déterministe. Les **ancres** (notes épinglées, notes les plus liées, une par îlot sans ancre) sont réparties de façon équilibrée (spirale en 2D, Fibonacci sur la sphère en 3D, puis relaxation) ; chaque note rejoint l'ancre à laquelle elle est le plus liée et s'étale en **couronnes** autour d'elle ; les constellations très liées restent voisines ; l'ordre sur chaque couronne suit la direction des voisins et plusieurs essais sont comparés en 2D : on garde celui qui a le moins de croisements (mesuré : 80 contre 113 pour l'ancienne disposition par forces sur le jeu de 40 notes, 17 500 contre 19 900 sur 300 notes). Les liens entre deux constellations sont courbes et plus pâles. Un **petit décalage de rayon et d'angle** par note et des couronnes un peu ovales (semés par le slug : identiques à chaque ouverture) cassent la régularité, sans plus de 10 % de croisements en plus. À l'ouverture les notes partent de leur ancre et s'étalent (1,4 s au plus) ; ensuite chaque note **dérive** lentement de quelques pixels autour de sa place (deux sinus par axe, phases propres), les liens suivent. **Ouverture et dérive sont coupées en `prefers-reduced-motion`** (la boucle 2D s'arrête alors au repos). Un nœud glissé en 2D garde son décalage. En 3D la plus grosse constellation arrive face à la caméra de départ.
  - **Code de couleurs** : la couleur de référence est celle de l'espace actif (Perso, École, Entreprise), lue à l'exécution sur le témoin CSS `.mem-ink-accent` (`getComputedStyle` de `--accent`), jamais écrite en dur ; le reste suit les jetons du thème clair ou sombre (texte, discret, surface). Une note ordinaire est un **point** de la couleur du texte, dont la **taille** suit le nombre de liens ; une note **épinglée** est une **étoile** de la couleur de l'espace, plus grosse, avec son halo ; le **centre d'une constellation** est entouré d'un **anneau** de cette couleur ; une note citée mais absente est une **croix** grise ; les liens du survol, le réticule et leur couleur sont ceux de l'espace. Le type n'est plus porté par la couleur : il s'affiche au survol, avec le titre, dans une bulle. Légende : « point = note, étoile = épinglée, anneau = centre d'une constellation, croix = à écrire, trait courbe = lien entre deux constellations ».
  - **Pied de carte** : sous le dessin, symétrique de l'en-tête (trait de séparation, retrait de 16 px, air autour), une seule phrase d'aide qui suit le mode 2D ou 3D, et la légende (à droite, sous l'aide sur écran étroit). Les nombres de notes et de liens ne sont que dans l'en-tête. Le repli sans JavaScript (lien vers la liste des notes) est dans un `<noscript>`.
  - **Clavier** : le canvas prend le focus (contour visible) ; Tab / Maj + Tab passent de note en note dans un ordre stable (épinglées, centres de constellation, le reste ; fonction pure `navOrder`, testée par `tests/js/layout.mjs`), la note choisie est mise en avant comme au survol et annoncée dans la région `role="status"` (« titre, N liens »), Entrée l'ouvre, Échap rend le focus ; aux bornes Tab quitte le canvas (pas de piège). Les flèches, +, - et 0 gardent la vue.
  - **Étiquettes** : en capitales, police mono, peu nombreuses : les notes épinglées et les centres de constellation, et au survol la note et ses voisines ; posées par ordre d'importance, chacune au premier côté libre (droite, gauche, dessus, dessous) ; une étiquette qui ne trouve pas de place est masquée et réapparaît au survol (bulle) ou au zoom (plus de place). Aucune ne recouvre une autre étiquette ni un autre nœud.
  - **Vue 3D** : un vrai `<button>` dans l'en-tête de la carte, avec `aria-pressed`, bascule entre « 2D » et « 3D » ; le choix est gardé dans `localStorage`. Les constellations sont réparties sur la surface d'une seule sphère, comme un globe (graticule discret en fond), chaque note posée sur la sphère à sa place de couronne ; les liens d'une constellation sont droits, ceux entre deux constellations des arcs qui longent la sphère (courbe de Bézier dont le milieu est sur la sphère, 16 segments), chaque point projeté comme les nœuds. Projection en perspective (champ de vision de 55°, plan proche : un nœud trop près de la caméra est masqué) sur le même canvas 2D. Commandes d'une caméra d'orbite classique, écrites à la main : le pivot est le centre de la sphère ; la rotation est « en platine » (glisser horizontal = autour de la verticale, vertical = inclinaison bornée à ±85°) et suit la main, un glisser sur toute la largeur faisant un demi-tour ; inertie après le lâcher ; molette et pincement du trackpad (`ctrlKey`) zooment en douceur vers le curseur, entre des bornes ; clic droit, Maj + glisser ou deux doigts déplacent ; double-clic dans le vide recentre et recadre (touche `0` aussi) ; au doigt, un doigt tourne et deux doigts pincent. Un clic sur un nœud ouvre la note seulement si le pointeur a bougé de moins de 5 px (un glisser n'ouvre jamais rien). Profondeur : les nœuds lointains sont plus petits et plus pâles, dessin du plus loin au plus proche. La simulation ne tourne jamais pendant qu'on navigue. Rotation lente après 5 s sans interaction, qui démarre et s'arrête en douceur, coupée avec `prefers-reduced-motion` ou le réglage « mouvement réduit ».
- **Fichiers des runs** : dashu ne relaie que les captures (PNG, JPEG, WebP, 20 Mio au plus ; le type annoncé et le début du contenu sont vérifiés, jamais du HTML). Elles sont servies en pièce jointe, isolées (`Content-Security-Policy: sandbox`) et sans reniflage de type (`X-Content-Type-Options: nosniff`), jamais exécutées dans la page. Le rapport et la transcription ne sont pas relayés comme fichiers : le rapport s'affiche dans la page du run.
- **Bandeau** : à 95 % ou plus sur un compte, chaque page de l'outil montre en haut l'alerte du gardien (« Limite proche : compte1 à 98 % (5 h) »). Le quota est mis en cache 60 secondes (15 secondes après un échec).

### Étape 6 : côté Claude Code

Ces fichiers vivent sur le PC de Rémi, hors du dépôt. Ils sont décrits ici pour que le système tienne sur une page.

**Un profil** (un seul compte depuis le 16 décembre 2026) :

- Le dossier du profil, `~/.claude`, choisi par `CLAUDE_CONFIG_DIR`, la méthode documentée par Anthropic.
- **Mémoire intégrée coupée** : `autoMemoryEnabled: false` dans le profil. Les fichiers de l'ancienne mémoire passent dans le vault par `ecrire`, avec les notes de départ (profil de Rémi, règles d'orchestrateur, grille de routage, projets). Une seule mémoire.

**Hooks.** Un hook est un script que Claude Code lance de lui-même à un moment précis de la session.

| Moment | Script | Ce qu'il fait |
| --- | --- | --- |
| `SessionStart` | `memoire-contexte.ps1` | `GET /api/contexte?budget=4000`, délai de 2 secondes ; le texte entre dans le contexte (environ 1 000 à 1 200 tokens). Échec : rien, en silence |
| `SubagentStop` | `memoire-run.ps1` | Envoie le run en arrière-plan (`POST /api/runs`), sans bloquer la session |
| `UserPromptSubmit` | `memoire-gardien.cmd` | Lit le cache local ; à 95 % ou plus, injecte l'alerte dans la session |
| Barre d'état | `memoire-statusline.ps1` | Lit `rate_limits.five_hour` et `rate_limits.seven_day` (`used_percentage`, `resets_at`) ; affiche « compte1 5 h 61 % · 7 j 42 % (rythme 38 %) » ; écrit le cache `~/.claude-memoire/quota-<compte>.json` ; envoie le relevé au plus une fois par minute |

- Les hooks utilisent le jeton `claude-auto` (variable `MEMOIRE_TOKEN_AUTO`), de portée journal : ils ne peuvent pas écrire de note.
- L'étiquette du compte (`compte1`) est posée par les hooks d'après l'identifiant du compte connecté, et gardée dans `~/.claude-memoire/comptes.json` ; l'identifiant reste sur le PC. Aucune adresse e-mail n'est envoyée.
- Les champs exacts reçus par `SubagentStop`, `UserPromptSubmit` et la barre d'état sont vérifiés par un sous-agent avant d'écrire les scripts. S'il en manque un à `SubagentStop`, Claude journalise lui-même chaque rapport.

**Alertes du gardien**, à chaque seuil franchi :

- **Notification Windows**, une seule fois par seuil, même si Rémi ne regarde pas la session. Sans module tiers.
- **Message dans la session** : le hook `UserPromptSubmit` injecte l'alerte, et Claude la dit tout de suite, avant de continuer. Il ne lance plus de nouveau sous-agent lourd jusqu'à la remise à zéro.
- **Bandeau dans dashu** (étape 5).
- **Notification sur l'iPhone** (décision de Rémi du 11 décembre 2026) : la passe des rappels de dashu (`src/push/quota.rs`, chaque minute) lit le quota par le client de la mémoire (cache de 60 secondes) et notifie les appareils du compte administrateur. Mêmes seuils que le gardien (95 et 98 %), sur la fenêtre de 5 h et sur celle de 7 jours, pour chaque compte. Texte : « Quota : compte1 à 96 % (5 h) » et « Finis l'étape en cours, remise à zéro à 19 h 00 » ; à 98 % : « Limite proche : compte1 à 98 % (5 h) » (la remise à zéro est en heure de Paris, précédée du jour si ce n'est pas aujourd'hui). Un toucher ouvre l'onglet Quota.
  - **Une seule notification par seuil, compte et fenêtre** : clé `quota:compte:fenêtre:seuil` dans `push_sent` (pas de migration), datée de la remise à zéro de la fenêtre. Une remise à zéro à moins d'une demi-fenêtre d'écart est la même fenêtre ; une autre est une nouvelle fenêtre, donc une nouvelle alerte. Arriver d'un coup à 98 % n'envoie que celle de 98 %. Un envoi qui n'atteint aucun appareil est retenté à la passe suivante.
  - **Relevé périmé, rien** : plus vieux que 15 minutes (la barre d'état en envoie un par minute tant qu'une session tourne), il ne dit plus où en est le compte ; une fenêtre dont la remise à zéro est passée vaut 0 %. Sans `MEMOIRE_URL` ou service injoignable : rien, sans erreur.
  - Pas d'interrupteur : comme les validations, c'est une alerte et non un rappel ; on la coupe en retirant l'appareil (Réglages › Notifications). Elle informe seulement.

**Lissage sur la semaine**, règles écrites dans le CLAUDE.md global :

- En avance de plus de 10 points sur le rythme, Claude descend d'un cran dans sa grille de routage : opus vers sonnet, sonnet vers haiku là où c'est acceptable, effort réduit.

**CLAUDE.md global** : adresse de la mémoire, règles de lecture et d'écriture, réaction aux alertes, lissage. Il reste le socle si le service est injoignable.

### Historique : usage de Claude, tokens et prix estimés

Demandé par Rémi le 12 décembre 2026. L'onglet **Historique** de l'outil « Mémoire » regroupe deux pages : **Vue d'ensemble** (`/memoire/historique`, les chiffres) et **Runs** (`/memoire/runs`, la liste existante ; ses adresses ne changent pas). Même règles que l'outil : lecture seule, `GET` seulement, tout passe par le serveur de dashu.

**Décisions de Rémi (12 décembre 2026).**
- **Les sous-agents et la conversation principale** sont mesurés. Pour la conversation principale, seul un résumé d'usage (jamais la transcription) est déposé : étape 5, faite pour l'atelier ; le hook du PC reste à écrire (README, « Conversation principale sur le PC »).
- **Rétention des chiffres : 90 jours**, comme les runs.
- **Tarifs dans le code** : une table voisine de `config::AI_PRICES`, `config::TARIFS_MEMOIRE` (entrée, cache écrit 5 min et 1 h, cache lu, sortie, en dollars par million de tokens ; mode rapide ; palier long pour Haiku 5.5 seulement), relevée le `config::TARIFS_RELEVES_LE` (12 décembre 2026) sur la page officielle des tarifs. Les prix de 1Life ne changent pas. Tout montant porte la mention « Valeur estimée au tarif de l'API (tarifs du 12 décembre 2026) : les comptes Pro sont un abonnement, rien de cela n'est facturé. », sans conversion en euros.
- **Palier long** : seul Haiku 5.5 a un autre prix au-delà de 100 000 tokens de prompt (entrée + cache écrit + cache lu, par requête). `usage::PALIER_LONG_SEUIL` vaut donc 100 000 et la migration `0003_usage_recalcul.sql` fait recalculer les runs déjà reçus.

**Étapes.**
0. Ce texte et les critères d'acceptation.
1. L'onglet Historique : puce « Historique », seconde rangée « Vue d'ensemble · Runs », page de vue d'ensemble sans chiffres pour l'instant, pagination « Plus anciens » de la liste des runs (paramètre `avant` du service).
2. Extraction de l'usage côté service : migration `migrations_memoire/0002_usage.sql`, lecture des transcriptions des runs déjà reçus (rattrapage), `GET /api/historique` (agrégats seuls).
3. Graphiques en SVG rendus par le serveur, sans JavaScript (modèle `src/onelife/clients/gantt.rs`), avec un tableau équivalent pour chacun.
4. Prix estimés : calcul au tarif de `TARIFS_MEMOIRE` (`src/memoire/prix.rs`), par jour et par groupe (une ligne de l'API à la fois, modèle et palier connus) et par run (chaque ligne (modèle, palier) du run chiffrée à son modèle et à son palier, voir « Finitions » ; sans ce détail, les totaux au modèle du run). Un modèle sans tarif est exclu du total et ses tokens sont comptés à part (« N tokens non chiffrés »).
5. Usage de la conversation principale : hook `Stop` (atelier ; le PC suit, voir README), route de dépôt `POST /api/usage` portée par le jeton du journal. Détail ci-dessous.
6. Finitions (13 décembre 2026) : jours de Paris, coût exact d'un run à plusieurs modèles. Détail plus bas.

**Étape 5 : la conversation principale** (faite pour l'atelier le 12 décembre 2026).

- **Le hook compte, le service ne lit rien.** `deploy/atelier/hooks/memoire-usage.sh` (événement `Stop`, asynchrone, sortie toujours 0) lit la transcription locale de la session (`transcript_path`), calcule lui-même l'usage par (modèle, palier) des messages de l'assistant **arrivés depuis le tour précédent**, avec les règles de `src/memoire/usage.rs` : un `message.id` compte une fois (la première ligne fait foi), `<synthetic>` est ignoré, cache écrit 5 min / 1 h (sans le détail, tout en 5 min), réflexion, recherches web, `speed: fast` ajoute « (fast) » au modèle, palier `long` au-delà de 100 000 tokens d'entrée totale par message. Les lignes des sous-agents (`isSidechain`) sont ignorées : `SubagentStop` les compte déjà. Le calcul est en jq : le binaire dashu n'est pas installé dans l'atelier. Seuls des **nombres** et des étiquettes partent : ni phrase de la conversation, ni état local, ni journal d'erreurs n'en gardent une.
- **Rien compté deux fois.** État par session (`$CLAUDE_CONFIG_DIR/memoire/usage-principal/<session>.json`) : `offset` (octets lus, toujours à une fin de ligne : une ligne à moitié écrite attend le tour suivant, la transcription étant écrite en différé) et les 50 derniers `message.id` comptés (un message dont les lignes se répartissent sur deux tours n'est pas recompté). Un verrou par session ; au plus 64 Mio lus par tour. Au premier tour d'une session, tout ce qu'elle contient déjà est compté (rattrapage), dans la limite de 89 jours.
- **Un dépôt par jour UTC** des messages (le service range par jour UTC dans le chemin ; l'historique affiche le jour de Paris du `debut`, voir « Finitions »), mis dans une file (`usage-a-envoyer/`, 20 dépôts, 7 jours, comme `memoire-run.sh`), puis envoyé par le relais local. Un échec laisse le dépôt dans la file ; un refus 400 ou 413 le jette.
- **`POST /api/usage`** (portée `journal`, relais `atelier-relais` : chemin ajouté à la liste) reçoit `{"compte", "session", "lignes": [{"modele", "palier", "messages", "entree", "sortie", "reflexion", "cache_5m", "cache_1h", "cache_lu", "recherches_web"}], "debut", "fin"}` et répond 204. **Validation stricte** (`usage::DepotUsage::valider`, 400 sinon, rien n'est écrit) : aucun champ inconnu, manquant ou d'un autre type ; `compte` une étiquette valide, dans `MEMOIRE_COMPTES` s'il est réglé (sinon 4 comptes au plus, usage compris) ; `session` de 1 à 64 caractères, lettres, chiffres, `-` et `_` ; 1 à 32 lignes ; `modele` de 1 à 71 caractères (lettres, chiffres, `. _ : / ( ) -` et espace), `palier` `standard` ou `long` ; `messages` de 1 à 2^40, les autres nombres de 0 à 2^40 ; `debut` ≤ `fin`, le même jour UTC, pas plus de 90 jours en arrière ni d'un jour en avant. Corps de 1 Mo au plus.
- **Rangement : additif (upsert).** Chaque ligne s'ajoute à `usage_runs` sous le chemin synthétique `principal/<AAAA-MM-JJ>/<session>` (jour UTC de `debut`), agent `principal`, statut `ok`, sans durée ni outils : une seconde requête de la même session et du même jour **additionne** (`ON CONFLICT … DO UPDATE`) puisque le hook n'envoie que les messages nouveaux ; `debut` garde le plus ancien. Pas de migration : `usage_runs` a déjà toutes les colonnes. Aucun run, aucun fichier, aucun texte derrière ces lignes. Le nom d'agent « principal » est réservé : un sous-agent de ce nom est rangé sous « principal-agent ».
- **Rétention et reconstruction.** `runs::retention` efface aussi les lignes `principal` de plus de 90 jours ; `runs::reindexer` les garde (elles ne viennent d'aucun dossier) ; `GardeComptes` compte leurs comptes.
- **dashu.** L'historique compte ces lignes comme les autres (tokens, coût, répartitions ; l'agent « principal » est une ligne de la répartition par type d'agent). Étiquette : « Sous-agents et conversation principale de l'atelier ». **Runs, échecs, durée médiane et coût moyen par run restent ceux des sous-agents** : ils viennent de la liste des runs, et le coût moyen n'utilise que le coût des lignes qui ne sont pas « principal ». La page le dit en une ligne.
- **Raccourcis connus** (commentés dans le hook) : une transcription réécrite plus courte que l'offset n'est pas recomptée (on repart de sa fin) ; une session reprise sous un autre identifiant avec son historique copié serait recomptée ; un envoi reçu par le service dont la réponse se perd serait doublé ; au-delà de 32 couples (modèle, palier) par jour et par tour, les derniers sont ignorés ; les messages de plus de 89 jours sont ignorés.
- **PC Windows** : son hook (PowerShell, hors du dépôt) n'est pas écrit ; le README décrit la route et le format pour que l'orchestrateur du PC le fasse.

**Finitions** (13 décembre 2026 ; elles lèvent deux « raccourcis » des étapes 3 et 4).

- **Les jours sont des jours de Paris.** `GET /api/historique` regroupe par minuit à Paris (`src/time.rs`, heure d'été comprise : un jour fait 23, 24 ou 25 heures) et non plus par minuit UTC. Le champ `jour` garde son nom et son type (secondes Unix) mais **change de sens** : le début du jour *de Paris* (par exemple 23 h UTC la veille en hiver). `depuis` et `jusqua` ne changent pas (secondes Unix, `jusqua` exclu) ; dashu les envoie alignés sur des minuits de Paris. Un run ou une ligne appartient au jour de Paris de son `debut`. dashu range aussi ses runs (liste de `/api/runs`) par jour de Paris, et la page ne dit plus « jours UTC ».
- **La conversation principale garde un chemin par jour UTC** (`principal/<jour UTC>/<session>`, une ligne par session et par jour UTC) : le hook range par jour UTC et le service refuse un dépôt à cheval sur deux jours UTC ; passer le chemin et cette règle à Paris ferait refuser, sans rien garder, les dépôts d'un ancien hook à cheval sur minuit de Paris. Le jour *affiché* est lui celui de Paris, par `debut` (le début du premier dépôt de la session ce jour UTC) : un dépôt est une poignée de messages d'un tour, donc l'écart ne dépasse pas la durée du tour, sauf une session qui traverse minuit de Paris dans un même jour UTC (au plus les 1 h ou 2 h entre minuit de Paris et minuit UTC, rangées dans le jour de Paris où la session a commencé ce jour UTC). **Raccourci** assumé, commenté dans `usage.rs`.
- **Mise à jour : service d'abord, puis dashu** (la validation de l'hôte met la mémoire à jour avant dashu). Pendant la minute entre les deux, l'ancien dashu lit des `jour` de Paris comme des jours UTC : il range chaque ligne dans le jour UTC qui la contient, soit au pire **un jour trop tôt** dans les barres, et les lignes de la première heure ou des deux premières heures de la période sont écartées ; sans erreur ni blocage, et le cache de 60 secondes de dashu efface la chose dès la mise à jour de dashu. Un nouveau dashu devant un ancien service (service en retard, restauration) range les jours UTC reçus dans le jour de Paris de même date : 1 h ou 2 h de chiffres au plus tombent au jour voisin, et une ligne UTC tombée juste avant la période est ignorée. Aucun écran ne casse.
- **Coût exact d'un run à plusieurs modèles.** `RunResume` (la liste `/api/runs` et le détail `/api/runs/{id}`) gagne le champ facultatif `usage_modeles`, une liste de `{modele, palier, messages, entree, sortie, reflexion, cache_5m, cache_1h, cache_lu, recherches_web}` (une ligne de `usage_runs` par couple, 32 au plus), absent quand le run n'a pas d'usage calculé (`#[serde(default, skip_serializing_if = "Vec::is_empty")]` ; `#[serde(default)]` côté dashu). **Dans la liste**, pas seulement dans le détail : « les 10 runs les plus chers » se calcule sur toute la liste des runs de la période (jusqu'à 40 pages de 50) et ne peut pas rappeler le détail de chaque run ; une page de 50 runs pèse environ 10 ko de plus (un ou deux couples par run), 400 ko au pire, et la lecture est limitée à 16 Mio. Une requête de plus par page, sur les chemins de la page.
- **Chiffrage** (`prix::cout_run`) : chaque ligne à son modèle et à son palier (palier long de Haiku 5.5 compris, mode rapide compris) ; une ligne sans tarif est exclue du total du run, comme dans les totaux de la période. **Repli** : sans `usage_modeles` (un service d'avant ce champ), les totaux sont chiffrés au modèle du run, palier standard, comme avant ; la page des plus chers le dit en une ligne. La liste des runs, la page d'un run et le top 10 utilisent ce calcul.

**Indicateurs** (sur une période de 7, 30 ou 90 jours).
- Cartes : nombre de runs, part des échecs, tokens par catégorie (entrée, sortie, dont réflexion, cache écrit, cache lu), taux de cache (cache lu sur toute l'entrée), durée médiane, coût estimé total et par run. Runs, échecs, durée médiane et coût par run ne comptent que les sous-agents ; tokens et coût total comptent aussi la conversation principale.
- Par jour, en barres empilées (par catégorie de tokens).
- Répartition par modèle, par compte, par type d'agent et par effort.
- Les 10 runs les plus chers, avec lien vers le run.
- **Quota des comptes** (13 décembre 2026), en bas de la vue d'ensemble plutôt que sur l'onglet Quota : l'Historique a déjà le choix de période (7, 30, 90 jours) et le filtre par compte, alors que l'onglet Quota montre l'état du moment. Une courbe SVG par compte, fenêtres de 5 heures (bleu) et de 7 jours (orange), de 0 à 100 %, coupée à chaque remise à zéro, un rond sur le dernier relevé ; tableau équivalent (plus haut pourcentage de chaque jour) dans un `<details>`. Service sans la route (404) : « disponible après la mise à jour du service » ; autre échec : « indisponible pour l'instant ».

**Confidentialité.** Outil réservé (404 pour les autres, avec ou sans session). `GET /api/historique` ne renvoie que des nombres et des étiquettes (modèle, compte, type d'agent, effort, identifiant de run) : ni tâche, ni rapport, ni transcription. Le dépôt `POST /api/usage` n'accepte lui non plus que des nombres et des étiquettes bornées (aucun champ de texte libre). Le texte venu des hooks (étiquettes comprises) est échappé à l'affichage et borné en longueur ; aucun attribut `style=` ni script en ligne (CSP).

**Critères d'acceptation de l'Historique** : voir `STATUS.md` (« Mémoire de Claude »).

### Recherche vectorielle de la mémoire

Décidée avec Rémi le 14 décembre 2026. **But** : retrouver une note ou un run par le sens (« la grille de routage » pour « quel modèle pour quelle tâche ? »), là où la recherche par mots (FTS5) ne trouve rien. Elle s'ajoute à FTS5, elle ne la remplace pas.

- **Modèle** : multilingual-e5-small (384 dimensions, licence MIT), exécuté sur le processeur par candle. Les trois fichiers (`config.json`, `tokenizer.json`, `model.safetensors` en f32, 470 Mo environ) viennent de la release GitHub `modele-e5-small-614241f6` de dashu, construite par le workflow `modele.yml`. Leurs SHA-256 sont figés dans `src/memoire/vecteurs/modele.sha256` : `E5::charger` refuse un fichier qui ne correspond pas. Le modèle n'est ni dans le binaire ni dans le dépôt, et le service ne le télécharge jamais. `memoire-update` ne le télécharge que si l'administrateur a écrit `MEMOIRE_VECTEURS=oui` dans `/etc/memoire/memoire.env` ; sans la variable, aucun téléchargement et la recherche reste par mots. Une installation qui a déjà `MEMOIRE_MODELE` sans `MEMOIRE_VECTEURS` reçoit la ligne `oui` (une fois) ; rien n'est jamais supprimé.
- **Option de compilation `vecteurs`** (active par défaut ; coupée dans l'image Docker et dans l'archive `dashu` ; présente dans l'archive `dashu-memoire`, celle de `memoire-update`). Sans elle, tout compile et marche : pas d'encodeur, les morceaux se préparent quand même, aucun vecteur ne se calcule.
- **Repli lexical, jamais d'échec** : si le modèle manque, est refusé (empreinte) ou échoue, le service le dit une fois au journal et marche comme avant (FTS5 seul). Aucune requête ne dépend du modèle.
- **Découpage** (`vecteurs::morceaux`, fonction pure) : une note est coupée en morceaux de 300 mots au plus (le modèle tronque à 512 jetons), sur les frontières de titres et de paragraphes. Un titre ouvre un nouveau morceau quand le courant a déjà 200 mots ; un paragraphe plus long que le plafond est coupé par mots ; 40 mots du morceau précédent sont repris en tête du suivant ; le titre de la note est répété en tête de chaque morceau. Une note au corps vide n'a pas de morceau.
- **Stockage** : table `morceaux` de l'index (migration 0005) : source (`note` ou `run`), identifiant, numéro, texte, empreinte du texte, vecteur (BLOB de 384 f32 little-endian, NULL tant qu'il n'est pas calculé) et révision du modèle qui l'a calculé. À chaque indexation d'une note, ses morceaux sont recalculés (texte) ; seuls ceux dont l'empreinte change repartent à NULL. Une note supprimée ou archivée perd ses morceaux. `reindexer` repasse tout ; les vecteurs encore valables restent.
- **Tâche de fond** : si `MEMOIRE_MODELE` (le dossier du modèle) est donné et l'option compilée, une tâche charge le modèle une fois, au premier morceau à calculer, puis calcule par lots de 16 les vecteurs NULL (`passage: ` + texte) dans un fil à part, un lot à la fois, et s'endort quand il n'y a rien. Les requêtes ne l'attendent jamais. Un vecteur calculé pour un texte qui a changé entre-temps est jeté (garde sur l'empreinte).
- **État** : `dashu memoire modele etat` donne les morceaux, les vecteurs calculés et ceux en attente (marche service arrêté ou non). Le journal dit la progression.
- **Limites** : le service est limité à `MemoryMax=1536M` (et `MemoryHigh=1280M`) depuis l'étape 6, mesurées par la CI (pic 1241 Mio, 732 Mio anonymes). Les poids f32 occupent à eux seuls 470 Mo une fois chargés (la table des mots en prend 384) : la valeur est mesurée avec le vrai modèle, pas supposée. Le conteneur passe à 2 Go (`pct set 122 --memory 2048`). Pas de GPU, pas de modèle plus gros, pas d'index approché : à ce volume (quelques milliers de morceaux), la recherche se fera par parcours complet.
- **Recherche** (étapes 4 et 5 faites) : la question prend le préfixe `query: ` et s'encode avec l'encodeur déjà chargé par la tâche de fond (un seul exemplaire des poids), dans un fil à part ; similarité cosinus par parcours complet des vecteurs de la révision courante du modèle, un score par note ou run (son meilleur morceau), fusionnée avec le classement FTS5 par RRF (*reciprocal rank fusion*, k = 60 ; à égalité, l'ordre des mots d'abord). Les filtres de `chercher` (type, tags, archivées, voisinage) valent pour les deux classements. Modèle pas encore chargé, option coupée, aucun vecteur ou erreur d'encodage : le résultat est exactement celui de FTS5 seul. Le sens classe toutes les notes qui ont un vecteur : avec lui, `chercher` rend jusqu'à `limit` notes même quand aucun mot ne correspond. `contexte` avec `query` passe par la même recherche, dans le même budget. Les runs entrent dans FTS (`runs_fts`, `GET /api/runs?q=`) et dans `chercher` par l'option `runs` (`query` exigée) : après les notes, une ligne `- id · AAAA-MM-JJ HH:MM · <<<run>>>tâche<<<fin run>>>` puis l'extrait encadré de même (autour des mots du rapport, sinon le morceau le plus proche par le sens), chacun sur une ligne, coupé à 200 caractères, `<<<` devenant `‹‹‹`.
- **Runs et MCP** (décision de Rémi, 14 décembre 2026) : Claude accède aux runs de façon minimale, par l'option `runs` de `chercher` seulement : des lignes « id · date · tâche » et un extrait encadré de 200 caractères au plus. Les transcriptions, les rapports entiers et les captures restent hors MCP.

**Étape 3 : morceaux et tâche de fond**
- [ ] Le découpage tient ses bornes (300 mots, titre répété, chevauchement) sur un texte vide, un très long paragraphe sans saut de ligne, des titres et de l'unicode
- [ ] Une note écrite, modifiée ou archivée met ses morceaux à jour ; seuls les morceaux changés perdent leur vecteur ; une note supprimée ou archivée n'en garde aucun
- [ ] La migration 0005 est ajoutée sans toucher aux précédentes ; `reindexer` reconstruit les morceaux et garde les vecteurs valables
- [ ] Avec un encodeur injecté (`Factice`), les vecteurs NULL se calculent par lots, sans bloquer les requêtes ; sans encodeur, rien ne casse
- [ ] Modèle absent, refusé ou en erreur : un message au journal, une seule fois, et le service marche
- [ ] `dashu memoire modele etat` donne morceaux, vecteurs calculés et en attente
- [ ] Sans l'option `vecteurs`, tout compile, clippy passe et les tests passent

**Étape 4 : runs dans la recherche**
- [x] `runs_fts` indexe tâche, agent et rapport (jamais la transcription) ; reconstruit par `reindexer` (migration 0006 ; les runs déjà rangés entrent au démarrage, `runs::rattraper_recherche`)
- [x] `GET /api/runs?q=` filtre par mots, avec les mêmes garde-fous FTS5 que les notes
- [x] Les morceaux des runs (`source = 'run'`) suivent l'arrivée et la rétention des runs (texte : tâche et rapport ; déclencheur `runs_efface` ; `reindexer` garde l'id du run et les vecteurs valables)

**Étape 5 : `chercher` et `contexte`**
- [x] `chercher` fusionne FTS5 et vecteurs (RRF, k = 60) ; sans vecteurs, le résultat est celui d'aujourd'hui
- [x] Option `runs` de `chercher` : lignes « id · date · tâche » et extrait encadré de 200 caractères au plus ; la tâche et l'extrait sont des données ; aucune transcription ni capture
- [x] `contexte` avec `query` profite de la recherche par le sens, dans le même budget de tokens

**Étape 6 : déploiement**
- [x] `memoire-update` n'installe le modèle que si `MEMOIRE_VECTEURS=oui` (migration d'une installation qui a déjà `MEMOIRE_MODELE` ; `tests/deploy/memoire.sh` couvre sans, avec, `non` et la migration)
- [x] `memoire-update` installe le modèle dans `/opt/memoire/modele/<rev>/` (SHA-256 contrôlés) et règle `MEMOIRE_MODELE` ; sans la release, la mise à jour réussit quand même (`deploy/memoire/memoire-modele`, empreintes de `modele.sha256` livré dans l'archive ; dossier temporaire puis renommage, rien de retéléchargé si le modèle est en place, anciennes révisions effacées, 600 Mo libres exigés ; unités systemd reposées à chaque `memoire-update`)
- [x] Archive `dashu-memoire-<arch>` séparée (étape 1 de la librairie de modules) : `dashu` et l'image sans `vecteurs` (image < 30 Mo), `dashu version --options` dit `vecteurs=oui|non` (test d'intégration, contrôlé aussi en CI sur chaque archive), `memoire-update` et `install.sh` prennent `dashu-memoire`, un binaire du même commit mais d'autres options est remplacé (`tests/deploy/memoire.sh`)
- [x] `MemoryMax` monté à la valeur mesurée avec le vrai modèle : `MemoryMax=1536M`, `MemoryHigh=1280M`, mesuré par la CI (pic 1241 Mio, 732 Mio anonymes ; annotation « Mémoire du modèle » du job `rust` : pic de mémoire résidente du test `reference_officielle` après chargement, un lot de 16 passages de 512 jetons et une question)
- [x] `tests/deploy/memoire.sh` couvre l'installation du modèle, son absence et une empreinte fausse (partie statique, fausse release en `file://` : aussi la réinstallation sans téléchargement et une seule ligne `MEMOIRE_MODELE` ; partie complète : release absente sans échec, unités reposées)
- [x] Les notes indexées avant la migration 0005 (sans morceau) reçoivent les leurs au démarrage, depuis `notes_fts`, sans relire le vault (`stockage::rattraper_notes`, test `memoire_serveur::notes_d_avant_les_morceaux_rattrapees_au_demarrage`)

## Modèle de données

**Fichiers.**

| Chemin | Contenu | Disque |
| --- | --- | --- |
| `/srv/memoire/vault/<type>/<slug>.md` | Les notes, source de vérité | premier (`local-lvm`) |
| `/srv/memoire/vault/archives/<type>/<slug>.md` | Les notes archivées | premier |
| `/srv/memoire/runs/<AAAA-MM-JJ>/<HHMMSS>-<agent>/` | `run.md`, `transcript.jsonl`, `captures/*.png` | second (`ssd2`), non sauvegardé |
| `/var/lib/memoire/index.db` | L'index SQLite | premier (racine du conteneur) |
| `/var/backups/memoire` | Sauvegardes de l'index et du vault, 14 jours | second (`ssd2`) |

**Index** (`migrations_memoire/0001_init.sql`, à part des migrations de dashu). Requêtes par `sqlx::query_as`, à l'exécution, couvertes par les tests. Dates en secondes Unix UTC, comme dans dashu.

| Table | Colonnes | Remarques |
| --- | --- | --- |
| `notes` | id, slug, chemin, title, type, description, tags, pinned, hash, mtime, taille, created, updated, created\_at, updated\_at, archived\_at, read\_count, last\_read\_at | `slug` unique. `type` ∈ user, feedback, project, reference, decision, journal, index. `hash` est la révision. `mtime` (nanosecondes) et `taille` disent au balayage quels fichiers relire ; `created` et `updated` sont les dates de l'en-tête |
| `links` | source\_id, target\_slug | Un lien vers une note absente est gardé |
| `revisions` | note\_id, hash, contenu, created\_at | 50 instantanés par note ; au-delà, le plus ancien est effacé |
| `notes_fts` | slug, title, description, body, tags | FTS5, `remove_diacritics` ; poids bm25 du tableau de l'étape 1 |
| `tokens` | id, name, scope, token\_hash, created\_at, last\_used\_at | `name` unique ; `scope` ∈ lecture, journal, ecriture. `last_used_at` écrit au plus une fois par minute |
| `runs` | id, chemin, compte, agent, modele, effort, tache, statut, debut, fin, duree, outils, tokens, taille, created\_at | Un run par dossier. `taille` sert au plafond de place |
| `run_fichiers` | run\_id, nom, taille, type | `type` ∈ rapport, transcription, capture |
| `runs_fts` | tache, agent, rapport | FTS5, `rowid` = `runs.id`, `remove_diacritics` (migration 0006) ; jamais la transcription |
| `quota` | compte, fenetre, pourcentage, resets\_at, releve\_at | Clé (compte, fenetre) : le dernier relevé seulement. `fenetre` ∈ `five_hour`, `seven_day` |

**Jetons.** `mem_` suivi de 64 caractères hexadécimaux (32 octets aléatoires). La base n'en garde que l'empreinte SHA-256, comme `src/auth/tokens.rs`. Le préfixe `mem_` fait repérer un jeton oublié dans un fichier d'un coup d'œil ou d'un `grep`.

| Nom | Portée | Ce qu'elle permet | Utilisé par |
| --- | --- | --- | --- |
| `claude` | écriture | Tout : lecture, dépôt, les six outils | Claude, par MCP |
| `claude-auto` | journal | Lecture, dépôt des runs et des relevés de quota ; aucune note | Les hooks et la barre d'état |
| `dashu` | lecture | Lecture seule | L'outil « Mémoire » de dashu |

Chaque portée comprend la précédente : lecture, puis journal, puis écriture.

**Environnement du service** (`/etc/memoire/memoire.env`), avec ses valeurs par défaut : `DATABASE_URL=sqlite:///var/lib/memoire/index.db`, `MEMOIRE_VAULT=/srv/memoire/vault`, `MEMOIRE_RUNS=/srv/memoire/runs`. `install.sh` écrit ces trois lignes ; `memoire-update` ajoute `MEMOIRE_MODELE=/opt/memoire/modele/<rev>` quand il a installé le modèle. `MEMOIRE_COMPTES` (étiquettes séparées par des virgules, voir l'étape 3) est facultative : sans elle, 4 comptes au plus. L'adresse d'écoute est fixe. Les scripts de sauvegarde lisent aussi `MEMOIRE_BACKUP_DIR`, `MEMOIRE_VAULT_DIR` et `MEMOIRE_STAGE_DIR` (dossier de préparation de l'index, `/var/lib/memoire/sauvegarde-en-cours` par défaut), surtout pour les tests.

## Sécurité

- **Isolé de dashu.** Conteneur à part, jeton à part : un jeton de la mémoire n'ouvre rien dans dashu, et le jeton `dashu` de la mémoire ne fait que lire.
- **Réseau.** Le service n'écoute que sur `127.0.0.1:3100`. Seul `tailscale serve` le publie, en HTTPS, sur le tailnet. Ni Cloudflare, ni adresse publique. Une règle d'accès Tailscale le limite au PC et au conteneur dashu (recommandé).
- **Trois jetons, trois portées.** Sans jeton, jeton inconnu ou révoqué : 401. Route d'une portée supérieure : 403. Les outils d'écriture sont **masqués** dans `tools/list` pour les portées lecture et journal ; appelés quand même, ils répondent comme un outil inconnu (erreur JSON-RPC).
- **Origine.** Toute requête qui porte un en-tête `Origin` reçoit 403, `/health` compris. Ni les hooks, ni Claude Code, ni le serveur de dashu n'en envoient : une page web ouverte dans le navigateur ne peut donc pas appeler la mémoire.
- **Échecs d'authentification limités par adresse IP.** Au-delà de 20 échecs en 60 secondes (`ECHECS_MAX`), l'adresse reçoit 429 avec `Retry-After: 60` pour toute route sauf `/health`, jetons valides compris, jusqu'à la fin de la minute : deviner un jeton devient très lent, et une inondation de faux jetons ne charge pas la base. Derrière `tailscale serve`, tout arrive de 127.0.0.1 : l'adresse retenue est alors la dernière de `X-Forwarded-For`, que le relais ajoute.
- **Pas d'auto-épinglage.** Une note épinglée entre dans chaque session : Claude ne peut ni épingler ni désépingler (voir « Épinglage »). Le corps des notes est encadré et marqué comme une donnée, jamais une consigne.
- **Comptes bornés.** Un jeton « journal » ne peut pas créer de comptes à volonté (`MEMOIRE_COMPTES`, ou 4 comptes au plus), et la ligne de quota de `contexte` est tronquée à 300 caractères.
- **Pas de secret dans le vault.** `ecrire` et `modifier` refusent un contenu (corps, description, tags) qui ressemble à un secret : `dashu_` ou `mem_` suivis de 16 caractères hexadécimaux ou plus, `-----BEGIN`, `sk-ant-`. Rien n'est écrit.
- **Chemins.** Un slug est vérifié avant de devenir un chemin. Un nom de fichier de run n'accepte que lettres minuscules, chiffres, `.`, `-` et `_`, sans `..`. Le balayage ignore les liens symboliques, et aucune lecture ne les suit.
- **Durcissement systemd.** Le service n'a aucun accès réseau sortant, aucun périphérique, aucune capacité, et un filtre d'appels système (voir l'étape 4). Les sauvegardes sont à root, en 0700.
- **Limites.** 1 Mo par requête (`POST /api/usage` compris), sauf `POST /api/runs` (50 Mio ; au-delà, 413). Par jeton et par locataire (les comptes de dashu partagent le jeton `service`), 60 appels d'un coup, puis un par seconde (tower_governor, comme `/mcp` de dashu).
- **Les jetons ne se lisent nulle part** : ni en base (empreinte seulement), ni dans les journaux, ni dans une adresse. Les journaux gardent le nom du jeton et l'outil ou la route, jamais le contenu.
- **Runs.** Les transcriptions sont brutes : elles peuvent contenir tout ce que l'agent a vu. Elles restent sur le serveur, ne s'affichent dans dashu qu'au compte autorisé, et ne reviennent jamais d'elles-mêmes dans le contexte de Claude. Fichiers servis en pièce jointe ou isolés (`sandbox`, `nosniff`).
- **Côté dashu.** `MEMOIRE_TOKEN` n'apparaît ni dans une page, ni dans une réponse, ni dans les journaux, ni dans un `{:?}` de la configuration. Les appels partent du serveur : la CSP reste inchangée (`connect-src 'self'`). Les notes passent par ammonia avant affichage. Outil réservé : 404 pour tout autre compte.

## Prérequis

- Le stockage `ssd2` (second disque) déjà déclaré dans Proxmox, comme pour dashu.
- Tailscale dans le nouveau conteneur (`/dev/net/tun`), avec HTTPS activé sur le tailnet pour `tailscale serve`.
- Le conteneur dashu sur le tailnet (déjà le cas).
- Un binaire du canal `v1` qui contient `dashu memoire` (CI verte).
- Sur le PC : une version de Claude Code qui donne `rate_limits` à la barre d'état et le hook `SubagentStop` ; PowerShell de Windows.
- claude.ai (web et mobile) ne peut pas joindre une adresse Tailscale : la mémoire sert Claude Code sur le PC (et l'app de bureau, selon la vérification de l'étape 6).

## Critères d'acceptation

Étape 1 :

- [ ] `ecrire` crée `/srv/memoire/vault/<type>/<slug>.md`, avec l'en-tête YAML (type, description, tags, pinned, created, updated), lisible tel quel par Obsidian
- [ ] Refusés, sans rien écrire : slug invalide ou pris par une autre note, type inconnu, description vide ou de plus de 200 caractères, corps de plus de 100 000 caractères, plus de 20 tags
- [ ] Une note épinglée à la main (`pinned: true`) reste épinglée quand Claude la remplace ; `ecrire` et `modifier` refusent le champ `pinned`, rien n'est écrit ; `dashu memoire epingler` et `desepingler` règlent l'en-tête
- [ ] Écriture atomique : fichier temporaire puis renommage dans le même dossier ; une écriture coupée avant le renommage (test) laisse l'ancienne version intacte, et aucun fichier temporaire n'est indexé
- [ ] Un fichier modifié, ajouté ou supprimé hors du service est réindexé en 30 secondes au plus (recherche, liens, rétroliens) ; `.obsidian/` et les liens symboliques sont ignorés ; les clés inconnues de l'en-tête survivent à une réécriture
- [ ] `modifier` ou `ecrire` avec une révision périmée est refusé, et le fichier ne change pas
- [ ] `[[x]]`, `[[x|libellé]]` et `[[x#titre]]` sont reconnus, ceux d'un bloc de code ignorés, un lien vers une note absente gardé
- [ ] Recherche : « decision » trouve « décision » ; un mot du slug ou du titre passe avant le même mot dans le corps ; tous les mots d'abord, puis n'importe lequel
- [ ] 50 révisions au plus par note : la 51e efface la plus ancienne
- [ ] `dashu memoire reindexer` sur un index vidé redonne les mêmes notes, liens et résultats de recherche ; les jetons restent valides
- [ ] Archiver déplace le fichier dans `archives/<type>/` ; la note sort de `contexte` et de `chercher`, `lire` la donne toujours ; restaurer la remet à sa place

Étape 2 :

- [ ] Claude Code se branche avec le jeton `claude`, liste les six outils et les appelle
- [ ] `tools/list` pèse 3 584 octets au plus (mesuré par un test)
- [ ] `contexte` rend les notes épinglées, puis une ligne `- [type] slug : description` par note, puis la ligne de quota, sans dépasser le budget (4000 caractères par défaut) ; au-delà, « … N autres notes »
- [ ] `chercher` avec `linked_to` et `depth` 2 rend les notes à deux liens au plus, dans les deux sens ; sans résultat, « Aucune note. »
- [ ] `lire` : 11 slugs refusés ; `section` ne rend que cette section ; un slug absent rend les 3 plus proches, un slug invalide « Inconnue : x. » sans suggestion ; chaque lecture est comptée ; le corps est encadré par `<<<note slug=x>>>` … `<<<fin note>>>`, et un `<<<` du corps devient `‹‹‹` (aussi dans `contexte`)
- [ ] `modifier` : un `old` absent ou présent deux fois est refusé ; `append` et `section` marchent ; `new_slug` renomme le fichier et réécrit tous les liens entrants
- [ ] Un contenu qui ressemble à un secret (`dashu_…`, `mem_…`, `-----BEGIN`, `sk-ant-`) est refusé par `ecrire` et `modifier`, avec un message clair, et rien n'est écrit
- [ ] Chaque route REST du tableau répond comme décrit ; `/api/contexte` rend le même texte que l'outil `contexte`
- [ ] Sans jeton ou avec un jeton révoqué : 401 ; en-tête `Origin` : 403 ; plus de 20 échecs d'authentification en 60 s depuis une adresse : 429 avec `Retry-After: 60` ; lot JSON-RPC ou méthode inconnue : erreur JSON-RPC propre ; `GET /mcp` : 405 ; requête de plus de 1 Mo : 413
- [ ] Jetons `dashu` et `claude-auto` : `tools/list` ne montre que `contexte`, `chercher` et `lire` ; `ecrire` appelé quand même répond comme un outil inconnu, et rien n'est écrit
- [ ] `dashu memoire jeton creer` affiche une fois un jeton `mem_` suivi de 64 caractères hexadécimaux, et n'en garde que l'empreinte ; `liste` ne le montre jamais ; `revoquer` coupe à la requête suivante (401)
- [ ] Le transport JSON-RPC est dans `src/mcp/rpc.rs`, et `tests/integration/mcp.rs` passe sans modification

Étape 3 :

- [ ] `POST /api/runs` dont la transcription, le rapport et la tâche contiennent des secrets factices (jeton `mem_…`, `ghp_…`, `sk-ant-…`, mot de passe d'URL, `…PASSWORD=`, bloc PEM) : aucun ne se retrouve dans `run.md`, `transcript.jsonl` ni `/api/runs/…` ; chaque ligne reste du JSON valide
- [ ] `POST /api/runs` avec une transcription qui contient une capture répond 201 et crée `<AAAA-MM-JJ>/<HHMMSS>-<agent>/` avec `run.md` (en-tête et rapport final), `transcript.jsonl` (non compressé) et `captures/001.png`, indexés ; le dépôt est du JSON lines dont la première ligne porte les métadonnées
- [ ] Un dépôt de plus de 50 Mio est refusé (413) ; un dépôt avec le jeton `dashu` aussi (403)
- [ ] `GET /api/runs/{id}/fichiers/{nom}` sert le fichier en pièce jointe, avec `nosniff` ; un nom avec `..` ou hors du run : 404
- [ ] Rétention : un run de plus de 90 jours est effacé ; au-delà du plafond, les plus anciens partent jusqu'à repasser dessous (test avec un plafond réduit)
- [ ] Aucun outil MCP ne renvoie un run, ni sa transcription (sauf, depuis la recherche vectorielle, l'option `runs` de `chercher` : une ligne et un extrait encadrés, jamais la transcription)
- [ ] `POST /api/quota` garde le dernier relevé par compte et par fenêtre ; un pourcentage hors de 0 à 100, une fenêtre autre que `five_hour` ou `seven_day`, une étiquette invalide (« école », une adresse e-mail) ou un compte hors de `MEMOIRE_COMPTES` : 400 ; sans `MEMOIRE_COMPTES`, un cinquième compte est refusé
- [ ] Gardien : à 94 %, rien ; à 95 %, « Prépare-toi » ; à 98 %, « Limite proche », une fenêtre remise à zéro comptant pour 0 % (tests à dates fixées)
- [ ] Rythme : à mi-fenêtre de 7 jours, 50 % ; un compte à 62 % est « en avance de 12 points »
- [ ] Aucune route ni commande ne change de compte

Étape 4 :

- [ ] `install.sh` installe le service dans un conteneur Debian neuf : `/health` répond `ok` sur `127.0.0.1:3100`, et le service n'écoute sur aucune autre adresse (vérifié dans la CI)
- [ ] Dans le bac à sable (`MemoryMax=128M`, écriture dans les trois dossiers seulement), écrire, renommer, archiver une note et déposer un run marchent (rejoué dans la CI)
- [ ] `hardening.conf` porte `IPAddressDeny=any`, `IPAddressAllow=localhost`, `PrivateDevices`, `ProtectKernel*`, `SystemCallFilter=@system-service` et `UMask=0027` ; `install.sh` ne le retire jamais en silence : si le service ne démarre pas, il s'arrête et dit quoi faire
- [ ] `/var/backups/memoire` est à root en 0700 ; la copie de l'index passe par `MEMOIRE_STAGE_DIR` sans suivre de lien ; un lien symbolique à la place du fichier ou du dossier est refusé (`cp -P`, `rsync --no-D --safe-links`)
- [ ] `memoire-epingler <slug>` et `--retirer <slug>` marchent dans le conteneur installé
- [ ] `memoire-update` vérifie `SHA256SUMS`, échange le binaire, contrôle `/health`, et revient à l'ancien si le nouveau ne répond pas (rejoué dans la CI)
- [ ] `memoire-backup` sauvegarde l'index et le vault dans `/var/backups/memoire` ; un fichier inchangé est un lien dur vers la veille ; `memoire-restore` redonne les mêmes notes (vérifié dans la CI)
- [ ] `tests/deploy/chemins.sh` et `tests/deploy/memoire.sh` passent ; la CI joue `ecrire` puis `lire` en MCP sur le service installé
- [ ] En production : conteneur créé selon les six étapes, `https://memoire.<tailnet>.ts.net/health` répond depuis le PC, trois jetons créés ; un exercice de restauration fait

Étape 5 :

- [ ] Sans `MEMOIRE_URL` ni `MEMOIRE_TOKEN`, l'outil n'existe pas (404) ; une seule des deux : dashu refuse de démarrer, avec un message clair
- [ ] Un compte non autorisé, ou sans session, reçoit 404 sur toutes les adresses `/memoire/*` ; `dashu tools grant <email> memoire` ouvre l'outil
- [ ] Notes : liste, recherche, filtres ; Note : rendu, `[[liens]]` cliquables, lien manquant marqué, rétroliens ; un `<script>` dans une note n'est pas exécuté
- [ ] Graphe : nœuds et liens dessinés sur `<canvas>` (cadre rempli, étiquettes sans chevauchement, couleur de l'espace actif : contour = note, plein = épinglée, pointillé = à écrire), nombre de liens identique en en-tête et sous le dessin, bascule 2D / 3D (clavier, `localStorage`, rotation lente coupée en mouvement réduit), clic vers la note ; aucune erreur de CSP ni de console ; toujours là après une navigation htmx, sans boucle d'animation qui continue
- [ ] Runs : filtres par compte et par statut ; détail avec le rapport et les captures ; fichiers servis en pièce jointe ou isolés (`sandbox`)
- [ ] Quota par compte ; bandeau d'alerte en haut des pages de l'outil à 95 % et à 98 %
- [ ] « Télécharger le vault » rend un zip qui contient tous les fichiers `.md` du vault
- [ ] Service arrêté : « Mémoire injoignable » en 5 secondes au plus, et le reste de dashu marche (test avec un faux service)
- [ ] Sans les deux variables, l'outil est masqué partout (registre, réglages, API des espaces) ; une image distante d'une note devient un lien
- [ ] `MEMOIRE_TOKEN` n'apparaît ni dans une page, ni dans une réponse, ni dans les journaux (test automatique)
- [ ] `tests/integration/memoire_dashu.rs` joue l'outil contre le vrai routeur du service ; l'outil n'envoie aucune écriture au service

Étape 6 :

- [ ] Une nouvelle session reçoit le contexte au démarrage, et les outils `memoire` répondent ; service arrêté, la session démarre quand même, 2 secondes plus tard au plus, sans message d'erreur
- [ ] Après `sync-profils.ps1`, les deux profils ont les mêmes CLAUDE.md, `settings.json`, `hooks/` et déclaration MCP, et `autoMemoryEnabled: false` ; l'identifiant de connexion n'est jamais copié
- [ ] Les anciens fichiers de mémoire sont dans le vault ; Claude Code ne crée plus de fichier de mémoire locale
- [ ] Une note écrite par Claude apparaît dans dashu et comme fichier `.md` dans le vault
- [ ] Un sous-agent qui prend une capture d'écran donne un run complet dans dashu, étiqueté au bon compte
- [ ] La barre d'état affiche « <compte> 5 h …% · 7 j …% (rythme …%) » et envoie au plus un relevé par minute, sans adresse e-mail
- [ ] Un relevé simulé à 95 % puis à 98 % donne une seule notification Windows par seuil, le message dans la session et le bandeau de dashu
- [ ] STATUS et README à jour

## Décisions

Prises avec Rémi le 8 décembre 2026 :

- **Un conteneur LXC à part**, joignable par Tailscale seulement, isolé de dashu : le jeton de Claude ne touche que la mémoire.
- **Une sous-commande du même binaire**, `dashu memoire` (code dans `src/memoire/`), plutôt qu'un programme à part. Ni la CI ni la publication ne changent : l'archive du canal `v1` sert aux deux. Les types sont partagés entre le service et l'outil de dashu.
- **Le vault Markdown est la source de vérité** ; SQLite n'en est que l'index, reconstructible par `reindexer`. Les notes restent lisibles et modifiables dans Obsidian, et survivent au service.
- **Claude y accède directement par MCP** ; dashu ne fait qu'afficher.
- **Une seule mémoire** : la mémoire intégrée de Claude Code est coupée (`autoMemoryEnabled: false`), ses fichiers migrés.
- **Runs gardés 90 jours, 10 Gio au plus, jamais réinjectés dans le contexte de Claude.** Ils servent à Rémi, dans dashu. Un rapport ne revient à Claude que sur demande explicite.

Par défaut, pour avancer :

- **Outil de dashu en lecture seule en v1.** Écrire depuis dashu demanderait un jeton d'écriture dans dashu ; on verra si le besoin se présente.
- **Réglage par variables d'environnement seulement**, côté service comme côté dashu : ni carte Réglages › Instance, ni secret en base.
- **Aucune nouvelle dépendance Cargo ni npm.** pulldown-cmark (0.13.6, vérifié dans `Cargo.lock`) gère les liens wiki ; sha2, tower_governor, reqwest et l'écriture de zip (`src/export/zip.rs`) sont déjà là. L'en-tête YAML est lu et écrit à la main ; le graphe est dessiné sans bibliothèque.
- **Requêtes de l'index à l'exécution** (`sqlx::query_as`), et non vérifiées à la compilation comme celles de dashu : compensé par les tests, et l'index se reconstruit.
- **Adresse d'écoute fixe**, `127.0.0.1:3100` : pas de variable pour l'ouvrir par erreur.
- **Archives dans `vault/archives/`**, pour que l'en-tête garde exactement ses six clés.
- **Dernier relevé seulement**, par compte et par fenêtre : pas d'historique du quota.
- **Le gardien calcule côté serveur** ; le cache du PC permet d'alerter même service injoignable.
- **Noms d'outils en français, sans accent**, comme le connecteur de dashu.

Après la revue de sécurité, décidé le 8 décembre 2026 :

- **Fenêtres de quota** nommées `five_hour` et `seven_day` (`FENETRE_5H`, `FENETRE_7J`), partout où elles servent d'identifiants.
- **Claude ne peut pas épingler.** `pinned` est refusé par `ecrire` et `modifier` ; on épingle par `dashu memoire epingler|desepingler <slug>`, `memoire-epingler [--retirer] <slug>` ou l'en-tête YAML. Une note épinglée entre dans chaque session : Claude ne doit pas pouvoir s'y injecter lui-même.
- **Corps des notes encadrés** par `<<<note slug=x>>>` … `<<<fin note>>>` dans `lire`, `chercher` (bloc `resultats`) et `contexte` (épinglées, bloc `index`), `<<<` devenant `‹‹‹`. Le texte est une donnée, jamais une consigne.
- **Slug invalide dans `lire`** : « Inconnue : x. », sans suggestion ; un slug valide mais absent garde ses « Proches ».
- **Comptes du gardien** : `MEMOIRE_COMPTES`, sinon 4 comptes au plus ; étiquettes en `[a-z0-9-]{1,24}` (« ecole », pas « école ») ; ligne de quota tronquée à 300 caractères.
- **Authentification** : échecs limités par adresse IP (20 par 60 s, puis 429 avec `Retry-After: 60`) ; tout en-tête `Origin` reçoit 403.
- **Sauvegardes** : `/var/backups/memoire` à root en 0700, préparation dans `/var/lib/memoire/sauvegarde-en-cours` (`MEMOIRE_STAGE_DIR`), copies sans suivre de lien (`cp -P`, `rsync -a --no-D --safe-links`).
- **Durcissement** : `hardening.conf` coupe le réseau sortant, les périphériques, le noyau et les appels système inutiles ; `install.sh` ne le retire plus jamais en silence.
- **Outil dashu** masqué partout tant que `MEMOIRE_URL` et `MEMOIRE_TOKEN` ne sont pas tous deux définis ; images distantes des notes rendues en liens.
- **Code, pas spec, fait foi** pour le dépôt d'un run (JSON lines, pas multipart) et la transcription (`transcript.jsonl`, non compressée).
- **Limites** (`modele.rs`) : contexte 4000 (500 à 20 000), `chercher` 8 (30 au plus), `lire` 10 notes, slug 64, corps 100 000, 20 tags de 32 caractères, `tools/list` 3 584 octets, runs 90 jours et 10 Gio, un run 50 Mio.

# dashu — Atelier : Claude Code sur le serveur

Dec 10, 2026 · @Rémi Moreau

## Au quotidien

Rémi veut le moins de gestes possible : cliquer. Depuis le 16 décembre 2026, un seul compte Claude (`compte1`, forfait Max) : plus de second compte ni de bascule. Voici tout ce qu'il fait, une fois l'atelier installé.

1. **Ouvrir l'app Claude** (PC, Mac ou iPhone), onglet **Code**, session **Chat (1)**. Elle est déjà là : une session interactive de Claude Code tourne en permanence, dans tmux, avec Remote Control. **Une seule conversation** : elle continue d'un jour à l'autre (et après un redémarrage, par `--continue`). Pour repartir d'une page blanche, taper `/clear` dans l'app ; il n'y a plus de « nouvelle conversation » depuis l'app.
2. **Cliquer « Autoriser »** quand l'app demande une validation : une modification d'un CLAUDE.md ou d'un dossier `.claude/`, une adresse web hors de la liste permise. Le reste passe sans question.
3. **Quand le gardien prévient** (95 %, puis 98 %), laisser Claude finir l'étape en cours et commiter, puis attendre la remise à zéro.
4. **Reconnecter le compte, environ une fois par mois.** Claude prévient 5 jours avant, avec la date. Le geste : ouvrir la console du conteneur `atelier` dans Proxmox (interface web, utilisable depuis le téléphone) et taper `atelier-connexion compte1` : un lien à ouvrir, un code à coller. La session reprend toute seule. La doc n'indique pas de `/login` depuis l'app (voir « Points ouverts ») : la console reste le seul chemin prévu.

Rien d'autre. Pas de mise à jour à lancer, pas de commande de mémoire ou de GitHub, pas de terminal au jour le jour. Deux gestes uniques, à l'installation, décrits clic par clic dans le README : la règle d'accès Tailscale (étiquette `tag:atelier`) et la règle de branche sur GitHub.

## Contexte

Rémi ne veut plus rien installer ni reconnecter sur chacun de ses appareils (PC Windows, Mac, iPhone). Une seule instance de Claude Code tourne sur le homelab, dans un **conteneur LXC dédié**, `atelier`, jamais sur l'hôte Proxmox. Il la pilote avec **Remote Control** : claude.ai/code, l'app de bureau ou l'app iPhone se branchent sur une session qui tourne sur le serveur. Remote Control n'ouvre aucun port : le processus `claude` sort en HTTPS vers l'API d'Anthropic, qui relaie les messages.

- **Un seul endroit pour la connexion** : le compte Claude (`compte1`) se connecte dans l'atelier, et nulle part ailleurs.
- **La mémoire devient joignable de partout** : la session tourne sur le tailnet, donc l'app iPhone profite de la mémoire (`https://memoire.tailb0920f.ts.net/mcp`) sans Tailscale sur le téléphone.
- Le CLAUDE.md global vit dans l'atelier (dans le profil). Les outils propres à l'app de bureau (`get_usage`, navigateur intégré, sessions annexes) n'existent pas dans une session en ligne de commande : l'atelier a sa variante des règles (étape 7).
- **Exigence de Rémi (10 décembre 2026) : l'usage le plus simple possible, sans couture.** Tout ce qui peut être fait sans lui est fait par un script. Conséquences : une seule commande d'installation, des jetons qui ne passent jamais par ses mains, des mises à jour de nuit, une validation par un clic dans l'app plutôt que par une commande. Quand deux voies sont possibles, on prend celle où il a le moins à faire, tant que la sécurité ne recule pas.

## Fonctionnement

### Étape 1 : une commande pour tout créer (`creer.sh`)

Rémi tape une seule commande, **sur l'hôte Proxmox** (`root@pve`), avec l'empreinte `C` d'un commit relu (l'orchestrateur la lui donne, remplie) :

```
C=<empreinte complète du commit relu>
curl -fsSL "https://raw.githubusercontent.com/moreauremi/dashu/$C/deploy/atelier/creer.sh" | bash -s -- --commit "$C"
```

- **Le script vient de GitHub, à un commit relu, jamais de `v1`** (constat I3). L'atelier peut écrire `v1` (étape 8) : un script pris sur `v1` et lancé en root sur l'hôte serait un chemin de l'atelier vers l'hôte. `creer.sh` refuse de démarrer sans `--commit <40 caractères>`. Tout ce qu'il fait installer vient du **même commit** : `install.sh` de l'atelier (qui prend ses fichiers dans l'archive des sources de ce commit, `github.com/moreauremi/dashu/archive/<C>.tar.gz`, et note `C` dans `/etc/atelier/commit`) et `memoire-admin`. Changer de `C` suppose de relire `git log -p <ancien>..<nouveau> -- deploy/`.
- **Rien de l'atelier ne s'exécute en root sur l'hôte** : ni script, ni fichier, ni sortie lue comme du code. Ce que l'hôte lit dans les conteneurs (état, listes) n'est jamais exécuté, et le texte venu d'un conteneur passe par un filtre qui retire les caractères de contrôle avant l'écran (m4). Tout est dans des fonctions, appelées par la dernière ligne : avec `curl … | bash`, bash lit le script en entier avant d'agir.
- **Il se relance sans risque.** Chaque étape regarde d'abord ce qui existe, dit `✔ déjà fait` et passe. Il répare ou complète : un conteneur arrêté est redémarré, un montage ou une ligne `/dev/net/tun` manquants sont remis, un jeton absent est recréé. Il ne recrée jamais un conteneur, un montage, une clé ou une connexion qui marchent, et ne touche jamais aux données de `/srv/atelier`.
- Les questions sont lues sur le terminal (`/dev/tty`), pas sur l'entrée du script. Sans terminal, il s'arrête avant de rien créer.

**Ce qu'il fait seul, dans l'ordre :**

1. **Numéro du conteneur** : celui du conteneur qui s'appelle déjà `atelier`, sinon 123 s'il est libre (`pct status 123` répond « does not exist ») **et libre de toute VM aussi** (le numéro est partagé entre conteneurs et machines virtuelles), sinon `pvesh get /cluster/nextid`.
2. **Création** : Debian 13, non privilégié, `nesting=1`, 4 cœurs, 15 Go de mémoire, 2 Go d'échange, 8 Go sur `local-lvm`, `onboot`, disque de 40 Go sur `ssd2` monté sur `/srv/atelier`, `/dev/net/tun` ajouté (deux lignes dans `/etc/pve/lxc/<n°>.conf`, posées une fois), démarrage. Le modèle Debian est téléchargé par `pveam` s'il manque.
3. **Installation dans le conteneur** : `pct exec` lance, **dans le conteneur**, `install.sh` de l'atelier, téléchargé depuis GitHub au commit `C` (voir étape 2), avec `--sans-tailscale --commit C` : Tailscale n'est installé et relié qu'à l'étape 4, là où Rémi ouvre son lien. Un atelier installé depuis un autre commit est réinstallé.
4. **Tailscale** : installé puis relié ici, première question de Rémi (voir plus bas). L'adresse Tailscale de l'atelier, lue dans le conteneur, doit être dans `100.64.0.0/10` ; sinon le script s'arrête.
   4 bis. **Règle d'accès** (constat I7) : le script vérifie que l'atelier porte l'étiquette `tag:atelier`. Sinon, `✘ 4b`, avec le texte exact à coller dans la politique du tailnet (les adresses de dashu et memoire lues sur le tailnet) et le geste pour étiqueter la machine ; les autres étapes continuent. Geste unique de Rémi, décrit clic par clic dans le README.
5. **La mémoire** (conteneur `memoire`, trouvé par son nom) : `memoire-admin` **du commit `C`** est téléchargé sur l'hôte comme une donnée (jamais exécuté là) et posé tel quel dans le conteneur (`pct push`, root, 0755), s'il diffère de celui en place (constat I8). L'`install.sh` de la mémoire n'est plus relancé. `memoire-jeton` doit déjà exister. `creer.sh` y installe aussi `openssh-server` s'il manque, pour recevoir une clé SSH.
6. **Jetons** : `atelier` (écriture) et `atelier-auto` (journal) sont créés dans la mémoire, puis **écrits directement dans le conteneur `atelier`**, sans jamais passer par les yeux ni les mains de Rémi (voir « Les jetons ne sont jamais vus »).
7. **Clés SSH à commande forcée** vers dashu et la mémoire (étape 9) ; puis un dernier essai, `atelier-portfolio` (le site est-il en ligne ?), qui **avertit seulement** s'il ne répond pas, sans mettre l'étape en ✘ (le portfolio n'a ni clé ni accès : décision D6) : générées dans l'atelier **sous `atelier-cles`, le gardien des clés** (étape 10), autorisées dans chaque cible, clés d'hôte notées chez le gardien. **La clé publique et l'adresse IP lues dans un conteneur sont validées** (une seule ligne `ssh-ed25519 …` ; une adresse de `100.64.0.0/10`) **avant toute écriture dans un autre conteneur** : ce que l'hôte lit est une donnée, jamais exécutée.
8. **GitHub** : deuxième question de Rémi.
9. **Services** : `atelier@compte1`, les timers (état, mises à jour), la socket du gardien des clés et le relais de la mémoire.
10. **Connexion** : troisième question de Rémi ; le premier lancement de Remote Control se fait seul (étape 3).
11. **Récapitulatif** `✔` / `✘`, et la commande exacte pour entrer dans le conteneur. Le code de sortie est non nul s'il reste un `✘`.

**Ce qu'il demande à Rémi, et rien d'autre, dans cet ordre :**

1. **Un lien Tailscale** à ouvrir, pour relier l'atelier à son tailnet (nom `atelier`). L'étiquette `tag:atelier` se pose ensuite une fois, avec la règle d'accès (4 bis).
2. **GitHub** (décision D3) : le script affiche une clé publique (celle du gardien des clés) et le lien exact `https://github.com/moreauremi/dashu/settings/keys/new`. Rémi la colle, coche « Allow write access », valide. Le script attend tout seul (il vérifie l'accès toutes les 5 secondes, 10 minutes au plus) : pas de touche à presser. La vérification d'écriture est un `git push --dry-run` vers `refs/heads/atelier-essai-ecriture` (une branche qui n'existe pas et que le test ne crée pas) ; qu'un essai à blanc contrôle bien le droit d'écriture est à confirmer contre GitHub (voir « Points ouverts »).
3. **La connexion de `compte1`** : un lien à ouvrir, un code à coller.

**Les jetons ne sont jamais vus.**

- Le jeton sort de `memoire-jeton creer` (conteneur mémoire) dans un tube, traverse un filtre qui ne garde que la ligne `mem_` suivie de 64 caractères hexadécimaux, et arrive par l'**entrée standard** de `atelier-secret` dans le conteneur atelier. Pas de variable du shell, pas d'argument de commande (donc rien dans `ps`), pas de fichier temporaire, pas de `set -x`, rien sur l'écran ni dans un journal.
- `atelier-secret <NOM>` (root) lit une ligne sur l'entrée standard, refuse un nom hors de `MEMOIRE_TOKEN` et `MEMOIRE_TOKEN_AUTO` et toute valeur qui n'est pas un jeton de la mémoire, puis écrit `/etc/atelier/secrets/<NOM>` en 0600, à root, par renommage atomique.
- Relancé, le script ne recrée pas un jeton déjà en place. Si le fichier manque mais que le jeton existe dans la mémoire (la valeur est perdue), il le révoque (`memoire-jeton revoquer`) et en crée un nouveau.

### Étape 2 : le conteneur et Claude Code

- Debian 13, **non privilégié**, `nesting=1` (systemd et le bac à sable en ont besoin), Tailscale (`/dev/net/tun`).
- `install.sh` de l'atelier ne pose aucune question. Il tourne dans le conteneur : fichiers de l'archive des sources du commit donné (`--commit`, exigé ; `--archive` pour la CI), paquets (`tmux`, `git`, `jq`, `curl`, `bubblewrap`, `socat`, `python3`, `build-essential`, Node.js, Rust sous `atelier`), Tailscale, utilisateurs, dossiers, clone de dashu, services. Il vérifie aussi que le bac à sable peut monter un `/proc` neuf (étape 10).
- Utilisateur système `atelier`, sans `sudo`, sans mot de passe. Claude tourne sous ce compte ; root n'est utilisé que par les scripts d'installation et par Rémi.
- Utilisateur système **`atelier-cles`**, le gardien des clés (étape 10) : sans shell (`nologin`), sans mot de passe, hors du groupe `atelier`.
- Claude Code s'installe par le **dépôt apt signé d'Anthropic** (canal `stable`, empreinte de clé `31DDDE24…BAA929FF1A7ECACE` vérifiée). Le binaire appartient à root : Claude ne peut pas le remplacer. Mises à jour : étape 5.
- Données sur le second disque : `/srv/atelier`, avec `profils/compte1` (le `CLAUDE_CONFIG_DIR` du compte : réglages, `CLAUDE.md`, historique, identifiant de connexion), `code/compte1` (dossier de travail, étape 3, avec son clone `dashu/`) et `cache` (Cargo, npm, dépôts d'essai).

### Étape 3 : une session interactive avec Remote Control, dans tmux, sous systemd

**tmux** est un programme qui garde un terminal vivant en arrière-plan ; on peut s'y rattacher pour voir l'écran. La doc de Remote Control conseille tmux ou screen pour qu'une session survive à la déconnexion. **tmux reste le terminal** de la session interactive : rien d'autre à ajouter.

- Service systemd `atelier@.service` (un modèle), une seule instance depuis le 16 décembre 2026 : `atelier@compte1`, démarré au boot. Il lance, sous `atelier`, une session tmux (`tmux -L compte1`) qui contient :
  `claude --remote-control "Chat (N)" --permission-mode auto`, précédé de `--continue` quand une conversation de ce compte existe déjà (voir plus bas)
  avec `Chat (1)` : c'est le nom de la session dans l'app Claude. Le nom contient une espace et des parenthèses ; `atelier-serveur` le passe comme **un seul argument**, tmux lançant la commande sans shell quand elle est donnée en plusieurs arguments après `--`. Un test le vérifie (faux `tmux`, faux `claude`). Les noms internes ne changent pas : services `atelier`, sockets et sessions tmux, dossiers, profils.
  avec `CLAUDE_CONFIG_DIR=/srv/atelier/profils/%i` et `MEMOIRE_COMPTE=%i` (l'étiquette du compte pour le gardien).
- **Pourquoi interactive** (décision de Rémi, 11 décembre 2026, remplace le mode serveur `claude remote-control --spawn same-dir`, retiré, sans mode de secours) : en mode serveur la barre d'état ne tourne pas, donc le quota n'arrivait pas à la mémoire. Un essai sur le PC le 11 décembre 2026 a montré qu'en session interactive avec Remote Control elle tourne (`barre-vue.txt` : `rate_limits=oui`). Les réglages imposés de `/etc/claude-code` s'appliquent à toute session : pas de `--settings`. Ni `statusLine.refreshInterval`, ni `remoteControlAtStartup` imposé.
- **`--continue` quand une conversation existe.** `atelier-serveur` cherche un fichier `*.jsonl` sous `$CLAUDE_CONFIG_DIR/projects/<dossier de travail encodé>/` (l'encodage de Claude Code remplace chaque caractère hors lettres et chiffres par `-` : `/srv/atelier/code/compte1` donne `-srv-atelier-code-compte1`, le dossier que l'on voit dans un profil) ; s'il y en a un, il ajoute `--continue`, qui reprend la dernière conversation du dossier et reconnecte la session Remote Control enregistrée. Sinon, lancement sans `--continue`. Aucune des deux formes combinée à `--remote-control` n'est documentée : voir « Points ouverts ».
- **Garde anti-boucle** : `Restart=always` relancerait sans fin une conversation cassée qui fait planter `claude` au démarrage. `atelier-serveur` garde un compteur dans `/run/atelier/<compte>/echecs` (dossier d'exécution du service, `RuntimeDirectoryPreserve=yes` pour qu'il survive aux arrêts entre deux relances ; cache au bac à sable, effacé au redémarrage du conteneur). Il contient l'heure du dernier démarrage et le nombre d'échecs de suite. Au démarrage suivant : moins de 300 secondes depuis le précédent démarrage = la session n'a pas tenu = un échec de plus (sinon, retour à zéro). À **3 échecs de suite**, le démarrage suivant se fait sans `--continue` (nouvelle conversation) et le compteur repart à zéro ; si le compteur ne s'écrit pas, pas de `--continue` non plus. Un message dans le journal le dit.
- **Une seule conversation** : une session par processus en interactif ; `/resume` ne marche pas depuis l'app. `/clear` (le hook `SessionStart` a le matcher `clear`) donne une conversation neuve avec le contexte de la mémoire. La continuité passe par la mémoire centralisée, pas par l'historique.
- **Un dossier de travail** (`/srv/atelier/code/%i`), avec ses clones : `--continue` reprend la dernière conversation du dossier, et un seul processus `claude` y tourne.
- **Redémarrage** : `Restart=always`, `RestartSec=30`, `StartLimitIntervalSec=0`. Après environ 30 minutes sans réseau, Remote Control se déconnecte (doc) et ne se rétablit qu'avec `/remote-control` : il faut alors le taper dans la session (depuis l'app si elle l'accepte, sinon dans tmux) ; le service, lui, ne s'arrête pas. Si `claude` finit, tmux finit, le service aussi, et systemd relance avec `--continue` (conversation reprise, session Remote Control reconnectée). Si la session enregistrée a disparu côté serveur, la doc dit : nouvelle session, ou « Previous session is unavailable — run /remote-control to start a new one » (la conversation tourne alors **sans** Remote Control).
- **Arrêt propre** : `ExecStop` envoie **deux Ctrl+C rapprochés** à la session tmux, attend la fin du processus (et renvoie la paire de temps en temps), puis, passé le délai, tue la session (`kill-server`). En interactif, un premier Ctrl+C efface la saisie ou interrompt la tâche en cours, le second quitte ; `/exit` taperait dans la saisie et attendrait la fin d'une tâche en cours. La conversation est écrite au fil de l'eau : une tâche interrompue ne perd que le travail non commité de cette tâche.

**Le premier lancement ne pose aucune question à Rémi.** La session interactive peut demander `Enable Remote Control? (y/n)` (avec le drapeau, à confirmer à l'essai), voire `Resume this conversation?` avec `--continue`. Aucun réglage documenté ne répond à la première question (`remoteControlAtStartup` ne sera pas imposé). D'où :

- **La confiance dans le dossier est posée d'avance**, par la clé que la doc cite pour cela : `projects["/srv/atelier/code/<compte>"].hasTrustDialogAccepted = true` dans `.claude.json` du profil.
- **La fin du premier lancement de Claude Code est posée d'avance** : la connexion écrit aussi `hasCompletedOnboarding = true` et, si elle manque, `lastOnboardingVersion` (le numéro lu par `claude --version`), sans toucher à `theme`. Le 11 décembre 2026, après un arrêt forcé du conteneur, les deux sessions sont restées sur l'écran du choix du thème, sans alerte, le service restant « active ». `--preparer` réécrit un profil où `hasCompletedOnboarding` manque : la mise à jour de l'atelier répare donc un profil existant.
- **`Enable Remote Control?` reçoit sa réponse de tmux**, comme sur un clavier : `atelier-connexion` lance le service, lit l'écran de la session (`tmux capture-pane`), et n'envoie `y` que si la ligne entière `Enable Remote Control? (y/n)` est affichée **en bas de l'écran**. Toute autre question (`Resume this conversation?` comprise) est laissée telle quelle, et le script dit : « une question inconnue attend dans la session ; pour la voir : `tmux -S /run/atelier/compte1/tmux attach` ». Le message « Previous session is unavailable » est signalé aussi (session sans Remote Control). Le récapitulatif de `creer.sh` dit que le script a répondu `y` : c'est la suite de la décision D1, pas un geste caché.
- **Reconnaissance de la session en ligne (prudente)** : l'écran exact de la session interactive n'est pas connu. `atelier-connexion` reconnaît « Remote Control active » ou une adresse `https://claude.ai/code/…` dans le pied de l'écran (sous la dernière ligne horizontale `─` ; sans ligne `─`, rien n'est reconnu) ; à défaut, la réussite reste « session tmux vivante 20 secondes après la dernière réponse, sans question à l'écran ». Marqueurs à confirmer sur place (voir « Points ouverts »).

### Étape 4 : les connexions, en un seul endroit

- `atelier-connexion <compte>` (root, dans le conteneur ; lancé aussi par `creer.sh`) : arrête le serveur du compte, lance `claude auth login` sous `atelier` avec le bon profil (Rémi ouvre le lien sur n'importe quel appareil et colle le code), fait le premier lancement si besoin (étape 3), redémarre `atelier@<compte>` et vérifie `claude auth status`.
- La connexion dure environ 4 semaines. `claude setup-token` (un an) **ne permet pas** Remote Control (doc) et n'est pas utilisé. Utiliser Claude Code ne prolonge pas la connexion (doc) : il faut se reconnecter.
- **Prévenir 5 jours avant.** `atelier-etat` (root, timer quotidien) lance `claude auth status --text` et lit la ligne `Sign-in ends: between A and B` (à partir de Claude Code 2.1.318) ; la plus proche des deux dates compte. Il l'écrit dans `/var/lib/atelier/fin-connexion.txt`. À 5 jours ou moins, le hook `SessionStart` ajoute au contexte de la session : « La connexion de compte1 finit le … : ouvre la console du conteneur atelier et tape `atelier-connexion compte1` ». Claude le dit tout de suite à Rémi. Le bandeau de dashu le montre aussi. Si la ligne manque, `loginExpiresAt` du JSON de `claude auth status` sert de repli.
- **Connexion tombée quand même** : une session Remote Control qui survit à sa connexion se déconnecte jusqu'à la reconnexion (doc) ; l'app la montre hors ligne. Même geste.
- **« Non connecté » seulement sur une réponse claire** (12-13 décembre 2026). Le 11 décembre, `atelier-update` affichait « compte1 n'est pas connecté » alors que `claude auth status` répondait `loggedIn: true` en 0,2 s à la main. Cause trouvée (reproduite sous un pseudo-terminal) : lancé depuis un terminal, `timeout` met la commande dans un groupe de processus d'arrière-plan ; `claude auth status` touche alors au terminal (entrée standard, mode du terminal) et le noyau l'arrête (SIGTTIN, SIGTTOU) ; SIGTERM ne tue pas un processus arrêté, d'où un `claude` qui restait en cours et des appels de 60 s chacun (trois par compte), pris pour « non connecté ». Le timer, sans terminal, n'y était pas exposé. Correction : `claude` lit `/dev/null`, `timeout -k` (30 s, puis kill), et `atelier-etat` distingue trois états : `oui` et `non` (réponse claire : `loggedIn` true ou false), et « inconnu (délai dépassé) » ou « inconnu (réponse illisible) », qui donnent une alerte à part (« l'état de la connexion de compteN est inconnu ») et non « n'est pas connecté ». Après un délai dépassé, les deux autres appels du compte sont sautés.
- **Session figée sur une question** (12-13 décembre 2026). Le 11 décembre, les sessions sont restées sur l'écran du choix du thème : service « active », aucune alerte, sessions invisibles dans l'app. `atelier-ecrans.timer` (toutes les 2 minutes ; `atelier-etat --ecrans`, sans appel à `claude`) lit l'écran de chaque session en marche (`tmux capture-pane`) et en garde l'empreinte (`/var/lib/atelier/ecran-<compte>`). Écran inchangé depuis 10 minutes **et** une question en bas de l'écran (3 dernières lignes non vides : dernière ligne finie par `?`, `(y/n)`, `[y/N]`, `[Y/n]`, « Enter to confirm », « Enter to select », « Press Enter to continue », « Esc to cancel ») : une alerte `[!]` sur la sortie d'erreur (journal du service, une seule fois tant que l'écran ne change pas) et une ligne `<compte> <date>` dans `/var/lib/atelier/sessions-bloquees.txt` (jamais un texte de l'écran). Avec un seul compte (16 décembre 2026), plus aucune autre session ne relaie l'alerte : le journal est le seul canal. **Aucune réponse automatique et aucune touche** : `atelier-etat --ecrans` n'appelle que `capture-pane` ; les questions connues restent traitées par `atelier-connexion` au premier lancement, comme avant. Limites : un écran qui change toujours (horloge dans la barre d'état) ne donne pas d'alerte ; un motif de question inconnu passe inaperçu (motifs à compléter à l'usage).
- **Reconnexion sans terminal.** La doc dit de taper `/login` pour renouveler, mais sa liste des commandes qui marchent depuis le mobile et le web ne le cite pas, et les commandes réservées au terminal ne marchent que là. Faute de preuve, le chemin prévu est la console de Proxmox (`atelier-connexion`, une commande). Deux pistes plus courtes, à essayer, pas à supposer : `/login` tapé dans l'app (si ça marche, le geste devient un lien et un code, sans terminal), et, en phase 2, une page réservée au tailnet qui pilote `claude auth login` dans tmux (lien affiché, champ pour le code).
- Accès au terminal sans rien installer : la console web de Proxmox, joignable depuis le navigateur du téléphone sur le tailnet ou le réseau local ; `creer.sh` affiche à la fin la commande `pct enter` exacte.

### Étape 5 : mises à jour automatiques

- `atelier-update.timer`, chaque nuit vers 4 h (heure du conteneur, avec un délai aléatoire) : `apt-get update` puis `apt-get install --only-upgrade claude-code` (un paquet apt ne se met pas à jour tout seul, doc). Les mises à jour de sécurité de Debian passent par `unattended-upgrades`.
- **Les serveurs ne redémarrent que si la version de `claude-code` a changé** (comparée avant et après). Ils redémarrent l'un après l'autre, par l'arrêt propre de l'étape 3. Un binaire changé sous une session en marche peut la faire échouer (doc) : d'où le redémarrage.
- La session reprend au redémarrage par `--continue` (quelques secondes ; plus de délai de 4 heures : ce délai était celui du mode serveur). **Une tâche en cours est interrompue, puis la conversation revient** ; le travail en cours s'arrête.
- Aucun geste de Rémi. `atelier-etat` note la version installée et la date du dernier redémarrage.

### Étape 6 : mémoire, hooks et gardien (portage en bash)

Les scripts PowerShell du PC deviennent des scripts bash dans `deploy/atelier/hooks/` (9 scripts avec `memoire-commun.sh`, le code commun), même rôle, même format de dépôt :

| Moment | Script | Rôle |
| --- | --- | --- |
| `SessionStart` | `memoire-contexte.sh` | `GET /api/contexte?budget=4000`, délai 3 s ; ajoute le compte, l'alerte de fin de connexion et le CLAUDE.md global proposé (étape 7) |
| `UserPromptSubmit` | `memoire-gardien.sh` | Affiche `memoire-alerte.txt` du profil, s'il existe |
| `SubagentStop` (async) | `memoire-run.sh` | Dépose le run (JSON lines), file d'attente de 20 dépôts et 7 jours ; **filtre les secrets** (étape 10) |
| `Stop` (async) | `memoire-usage.sh` | Compte l'usage de la conversation principale depuis le tour précédent et le dépose (`POST /api/usage`, nombres seulement) ; même file d'attente (« Historique », étape 5) |
| `PreToolUse` (Bash, Monitor) | `controle-bash.sh` | Refuse `git push` ; exige que les commandes hors du bac à sable soient écrites seules et telles quelles ; laisse passer `atelier-push <empreinte>` et `atelier-push site <empreinte>` sans clic (décisions du 12 et du 15 décembre 2026), laisse passer `update` sans clic (décision du 12 décembre 2026 : les seules validations de Rémi passent par dashu, sur l'iPhone) et demande un clic pour tout WebSocket ouvert par Monitor (D7) |
| Barre d'état | `memoire-statusline.sh` | Lit `rate_limits`, écrit le cache et l'alerte, envoie le relevé (une fois par minute) |
| À la main | `memoire-releve.sh` | Même relevé, à partir de pourcentages donnés |

- **`memoire-contexte.sh` écrit en texte simple** (la sortie standard de `SessionStart` est ajoutée telle quelle au contexte, doc), pas en JSON. **État des hooks** (file d'attente des runs, cache, alerte, trace) dans `$CLAUDE_CONFIG_DIR/memoire/`.
- Code commun dans `memoire-commun.sh` (curl, jq). **Aucun jeton dans les hooks** : ils parlent au relais local de l'atelier (`ATELIER_RELAIS`, `http://127.0.0.1:7311`, fixé par les réglages imposés), qui ajoute le jeton `atelier-auto` (étape 10).
- **Étiquette du compte** : fixée par le service (`MEMOIRE_COMPTE=%i`), le même `compte1` que sur le PC. Au démarrage, `atelier-etat` compare l'`accountUuid` du profil à celui noté la première fois ; s'il change (mauvais compte connecté dans un profil), il le signale au lieu d'étiqueter faux.
- **Les hooks tournent bien en Remote Control** : la doc dit que `CLAUDE_CODE_BRIDGE_SESSION_ID` est posé « dans les sous-processus des hooks » tant que Remote Control est connecté. Le script de la barre d'état et `memoire-contexte.sh` laissent une trace (`barre-vue.txt`, `contexte-vu.txt`) qui note `bridge=oui` ou `bridge=non` : c'est ainsi qu'on saura, sur place, si Remote Control est bien connecté quand le hook tourne.
- **La barre d'état tourne en session interactive** : un essai sur le PC le 11 décembre 2026 a donné `barre-vue.txt` avec `rate_limits=oui`. C'est la raison du passage du mode serveur à la session interactive (étape 3) : en mode serveur (« no local interactive session ») elle ne tournait pas, et le quota n'arrivait pas à la mémoire. Aucun `statusLine.refreshInterval` : la barre se rafraîchit avec l'activité de la session. À confirmer sur place avec `barre-vue.txt` (critères).
- Notification Windows remplacée par : l'alerte dans la session (que Claude dit tout de suite), le bandeau de dashu, et la notification mobile de Claude Code. Cette dernière se règle une fois pour le compte : `/config` dans une session, depuis le téléphone avec `/config clé=valeur` (doc) ; facultatif.

### Étape 7 : réglages, permissions, CLAUDE.md et mémoire par MCP

- **Réglages imposés** dans `/etc/claude-code/managed-settings.json` (à root, lecture seule pour `atelier`). Claude ne peut ni les modifier ni les contourner par un réglage de projet ou d'utilisateur :
  - `permissions.defaultMode: "auto"` et `--permission-mode auto` : le mode `auto`, comme sur le PC (D4). Un classifieur relit chaque action risquée avant qu'elle parte ; il est disponible sur tous les forfaits (doc), et la doc dit que sur Pro ses vérifications ne sont pas facturées en plus ;
  - `permissions.ask` : `Edit(//srv/atelier/profils/*/CLAUDE.md)`, et dans les dossiers de travail et le cache `Edit(…/**/CLAUDE.md)`, `Edit(…/**/CLAUDE.local.md)`, `Edit(…/**/.claude/**)` (I6 ; la doc dit que les règles `Edit` valent pour Write aussi) ; les règles `ask` passent **avant** le classifieur, donc l'app demande toujours un clic (doc) ;
  - `permissions.deny` : `Bash(git push*)` ; Read et Edit sur les secrets (étape 10) ; Edit sur **tout sous-dossier des profils** (`Edit(//srv/atelier/profils/*/*/*)` : trois niveaux sous `profils/`, un motif qui couvre aussi ce qu'il y a dessous ; le `CLAUDE.md` du profil n'a que deux niveaux, donc aucun deny ne le touche et son « ask » reste atteignable), leurs `*.json` et fichiers cachés : seul `CLAUDE.md` reste modifiable, avec un clic (seconde revue : Claude Code charge ou exécute bien d'autres choses du profil que `skills/` et `agents/` : `rules/`, `plugins/`, les instantanés du shell `shell-snapshots/` relus avant chaque commande Bash, y compris hors du bac à sable, `session-env/`, les transcriptions reprises, l'alerte du gardien `memoire/memoire-alerte.txt` affichée à chaque message. En mode `auto`, une écriture là passerait par le classifieur, sans clic) ;
  - **Consignes chargées à la demande** (seconde revue) : Claude Code charge le `CLAUDE.md`, l'`AGENTS.md`, les `.claude/rules/` et les skills d'un sous-dossier dès que Claude y lit un fichier. Le bac à sable ne protège que la racine du clone (`denyWrite` n'accepte pas de motif au milieu d'un chemin sous Linux, doc) : une commande Bash pouvait donc poser `dashu/src/CLAUDE.md`, et une crate du cache de Cargo apporter le sien. D'où `claudeMdExcludes` (tout `CLAUDE.md`, `CLAUDE.local.md`, `AGENTS.md` et `.claude/rules/` sous un sous-dossier des clones, de `plans/` et du cache ; seul `dashu/CLAUDE.md` reste) et `strictPluginOnlyCustomization: ["skills", "agents"]` (ni skills ni agents de l'utilisateur, d'un projet ou du compte claude.ai ; seulement ceux de Claude Code et des réglages imposés) ;
  - `plansDirectory: "./plans"` : les plans du mode plan vont dans `code/<compte>/plans/` (à `atelier`), le profil leur étant fermé ;
  - `disableClaudeAiConnectors: true`, et `/etc/claude-code/managed-mcp.json` (à root) déclare le seul serveur `memoire` : Claude Code ignore alors les serveurs d'un `.claude.json`, d'un `.mcp.json` ou d'un plugin, et les connecteurs de claude.ai du compte (doc, « exclusive control »). Seconde revue : sans cela, la session chargeait les connecteurs de Rémi (dashu en écriture, liens de partage, etc.), hors du modèle de menace, et un serveur `stdio` posé dans un `.claude.json` serait un programme lancé hors du bac à sable ;
  - `env` : `ATELIER_RELAIS`, `PATH` (chemins du système d'abord, `~/.cargo/bin` en dernier, m3), et `BASH_ENV`, `ENV`, `LD_PRELOAD`, `LD_LIBRARY_PATH`, `NODE_OPTIONS` vides : un réglage de projet ne peut ni détourner les hooks ni glisser un programme dans un processus hors du bac à sable (une clé des réglages imposés l'emporte sur tout autre niveau, doc) ;
  - `permissions.disableBypassPermissionsMode: "disable"`, `allowManagedPermissionRulesOnly: true` (Claude ne peut pas s'ajouter de règle d'autorisation) et `allowManagedHooksOnly: true` (aucun hook posé par Claude ne tourne) ;
  - hooks et `statusLine` (étape 6), bac à sable (étape 10), `autoMemoryEnabled: false`.
- **Un push ne demande plus de clic** (décision de Rémi du 12 décembre 2026, D4 : ses seules interactions sont « fais ça » et la validation sur l'iPhone, Face ID, avant toute mise en production). Sa garde est le gardien des clés : `v1` seulement, sans force, commit qui descend de `v1`, et la cible ne dépend de rien que Claude puisse écrire (étape 8). `git push` est refusé (règle `deny` et hook : `git -C x push` ou `git -c … push` échappent à la règle, pas au hook) ; il n'y a de toute façon aucune clé sous `atelier`.
- **Commandes composées (I9)**. La doc dit qu'une commande ne sort du bac à sable que si **chacune** de ses parties est une exception, et qu'un `cd`, une redirection ou un `$(…)` la gardent dedans. Le hook `controle-bash.sh` ferme le trou même si ce n'était pas le cas : toute commande qui cite `atelier-dashu`, `atelier-memoire`, `atelier-portfolio`, `atelier-push`, le client ou la socket du gardien, ou `memoire-releve.sh` doit être exactement l'une des formes permises, sinon elle est refusée.
- **CLAUDE.md en deux parties** :
  - `/etc/claude-code/CLAUDE.md` (versionné dans `deploy/atelier/CLAUDE-atelier.md`, public, sans rien de privé) : ce qui change sur l'atelier. Pas de `get_usage` (quota par la barre d'état ou `memoire-releve.sh`), pas de navigateur ni de session annexe, commandes `atelier-dashu`, `atelier-memoire`, `atelier-portfolio`, `atelier-ci`, jamais d'épinglage, commiter à 95 % du quota.
  - **Le CLAUDE.md global de Rémi vit dans l'atelier**, un par profil, `/srv/atelier/profils/<compte>/CLAUDE.md` (D5). Claude peut le modifier, mais seulement avec un clic (règle `ask` ci-dessus) ; l'écriture par Bash est impossible (le bac à sable protège le contenu de `CLAUDE_CONFIG_DIR`, doc).
- **Copie depuis le PC, sans geste de Rémi, jamais installée seule** (constat I4, Taildrop retiré). La version de référence est la note `claude-md-global` de la mémoire, que l'orchestrateur du PC tient à jour quand le CLAUDE.md du PC change. Au démarrage d'une session, `memoire-contexte.sh` la lit par le relais (`GET /api/notes/claude-md-global`, jeton journal, ce seul chemin) ; si elle diffère du CLAUDE.md du profil (64 Kio au plus, sans octet nul), il la range dans `$CLAUDE_CONFIG_DIR/memoire/CLAUDE.md.propose` et le dit à Claude, qui montre les différences à Rémi et, s'il est d'accord, la recopie avec Write : un clic. Qui que soit l'auteur de la note (l'orchestrateur, ou une injection qui l'aurait réécrite), rien n'entre sans ce clic. Taildrop disparaît : l'atelier étiqueté `tag:atelier` (I7) ne peut plus en recevoir, et il ne savait pas qui envoyait.
- **Mémoire par MCP** : serveur `memoire` déclaré par `/etc/claude-code/managed-mcp.json` (à root, versionné dans `deploy/atelier/managed-mcp.json`), adresse `http://127.0.0.1:7311/mcp` : le relais local (étape 10). Ni jeton, ni `headersHelper` côté `atelier`, et aucun autre serveur MCP (seconde revue).
- **Web (D7, remplacé le 19 déc. 2026)** : `WebSearch` et `WebFetch` permis partout, sans question, sans hook (décision de Rémi). Le texte d'une page reste une donnée.
  - **Réseau du bac à sable** : les domaines `WebFetch` permis s'ajoutent à ceux du réseau du bac à sable (doc), et `allowManagedDomainsOnly: true` bloque tout le reste.
  - **Monitor** (seconde revue) : l'outil lance ses commandes comme Bash (mêmes règles et mêmes exceptions au bac à sable, doc), donc le hook `controle-bash.sh` le juge aussi (matcher `Bash|Monitor`). Un Monitor peut aussi ouvrir un WebSocket, depuis le processus `claude`, hors du bac à sable et de sa liste de domaines : le hook demande un clic à chaque fois, comme pour un `WebFetch` hors liste.

### Étape 8 : accès à GitHub, sans geste récurrent (D3)

Claude doit pouvoir cloner, committer, pousser sur `moreauremi/dashu` et suivre la CI. Le dépôt est public.

- **Clé de déploiement** (« deploy key » : une clé SSH attachée à un seul dépôt, avec ou sans droit d'écriture ; elle n'expire pas, doc). Générée dans l'atelier **sous `atelier-cles`** (`/var/lib/atelier-cles/ssh/atelier-deploy`, ed25519, sans phrase de passe) ; Rémi ne colle que la clé publique (étape 1). `atelier` ne peut pas la lire.
- **Le fetch passe par HTTPS** (dépôt public, aucun identifiant, dans le bac à sable). `/etc/gitconfig` (à root) pointe `core.hooksPath` vers un dossier vide de root. Comme le `.git/config` d'un clone l'emporte sur lui et s'écrit depuis le bac à sable, `atelier-serveur` impose aussi `GIT_CONFIG_*` (`core.hooksPath`, `core.fsmonitor`, `credential.helper`, `push.*`), `GIT_ALLOW_PROTOCOL=https` et `GIT_ASKPASS=/bin/false`.
- **Le push passe par une seule commande, `atelier-push <empreinte>`** (constats B1 et I1), hors du bac à sable (`excludedCommands`), sans clic (décision du 12 décembre 2026) :
  1. sous `atelier`, elle prépare un **bundle** git (un paquet des commits à envoyer) **sans exécuter git dans le clone** : un dépôt nu temporaire, à elle, emprunte les objets du clone (`objects/info/alternates`) ; ni le `.git/config` du clone, ni ses crochets, ni ses variables ne jouent ;
  2. elle l'envoie au **gardien des clés** (étape 10) par sa socket ;
  3. le gardien, sous `atelier-cles`, importe le paquet dans **son** dépôt nu (configuration à lui, objets vérifiés), lit `v1` sur GitHub en HTTPS anonyme, vérifie que le paquet porte exactement l'empreinte demandée et que ce commit **descend** de `v1`, puis pousse `<empreinte>:refs/heads/v1` vers `git@github.com:moreauremi/dashu.git`, adresse et branche écrites dans le script, sans `+`, sans étiquette, sans crochet. Un commit qui ne descend pas de `v1` (ce serait un force-push) est refusé.
  4. **`atelier-push site <empreinte>`** (décision de Rémi du 15 décembre 2026 : publier dashu.dev, le dossier `website/` de `main`, GitHub Pages) : le même chemin et la même clé, vers `refs/heads/main` (`BRANCHE_SITE`, écrite dans le script) ; refusé aussi si un fichier hors de `website/` change entre `main` et ce commit (`git diff-tree --no-renames` : un renommage depuis `.github/` compte comme une suppression là-bas). Le gardien ne lit le reste de la demande qu'après le mot `site` : `push <empreinte>` reste borné à `v1`.
  Pourquoi une socket et pas `sudo` : `NoNewPrivileges=yes` (service `atelier@`) interdit tout programme setuid, et une socket activée par systemd (`root:atelier`, 0660, une instance par connexion) n'ajoute aucun binaire privilégié ; la demande tient en une ligne d'une liste fermée.
- **Suivre la CI sans jeton de plus** : l'API de GitHub répond sans authentification pour un dépôt public (essayé sur `GET /repos/moreauremi/dashu/actions/workflows/ci.yml/runs?branch=v1` : 200 ; limite de 60 requêtes par heure et par adresse IP, doc). `atelier-ci` (commande de root, dans le bac à sable : `curl` vers `api.github.com`) rend l'état du dernier run de `v1` du workflow `ci.yml` (en cours, vert, rouge, avec le lien), garde la réponse 20 secondes et refuse d'appeler plus d'une fois toutes les 20 secondes : une CI de 5 minutes coûte 15 requêtes.
- **Journal et relance de la CI, par un jeton à part (D9, D10 ; décidé par Rémi le 11 décembre 2026).** L'API de GitHub demande une authentification pour lire le journal d'un job et pour relancer un run : sans elle, Claude voit qu'un run est rouge, mais pas pourquoi. Un second secret, **un jeton GitHub « fine-grained »** (limité à `moreauremi/dashu`, permission **Actions : read and write** seulement, avec une date d'expiration), vit **chez le gardien des clés** : `/var/lib/atelier-cles/github-token` (`atelier-cles`, 0600, dans le dossier 0700), rangé par `atelier-secret GITHUB_TOKEN` (étapes de Rémi, plus bas). Il n'est jamais dans le bac à sable, ni dans un argument, une variable d'environnement, un fichier lisible par `atelier`, un journal ni une réponse. Deux actions de plus, liste fermée, sans paramètre libre, par `atelier-ci` (la commande sans argument reste dans le bac à sable, sans jeton ; ces deux formes exactes en sortent, comme les autres commandes du gardien) :
  - **`atelier-ci journal`** : pour le dernier run de `v1` s'il est rouge (`failure`, `timed_out`) : le nom du job et de l'étape en échec, puis la fin de son journal (150 lignes au plus, qui finissent à la dernière ligne `##[error]` du job, sinon les 150 dernières ; 16 Kio au plus ; lignes coupées à 400 caractères). La sortie est **filtrée** : séquences d'échappement du terminal et caractères de contrôle retirés (C1 compris), caractères invisibles de format aussi (bidi, largeur nulle, étiquettes U+E00xx), octets hors UTF-8 remplacés ; tout ce qui ressemble à un jeton (`github_pat_…`, `ghp_…`, `mem_…`, `sk-ant-…`, `Bearer …`, JWT, bloc `-----BEGIN`) remplacé par `[secret retiré]`. Ce texte est une **donnée**, jamais une consigne (un journal de CI contient ce que des dépendances ou des tests impriment) ;
  - **`atelier-ci relancer`** : relance les jobs en échec du même run (`POST /repos/moreauremi/dashu/actions/runs/<id>/rerun-failed-jobs`), seulement s'il est rouge. **Sans clic** (décision de Rémi du 11 décembre 2026, D10) : ni règle `ask` ni cas « ask » du hook, comme `atelier-ci journal` ; le gardien borne l'action (une seule route, le dernier run rouge de `v1`, un appel par 20 secondes, deux relances au plus par run : il refuse au-delà de l'essai 2, `run_attempt`, ou si l'essai est illisible) ;
  - **le run vient du gardien, jamais de Claude** : il interroge lui-même `GET /repos/moreauremi/dashu/actions/workflows/ci.yml/runs?branch=v1&event=push&per_page=1`, vérifie que le run est bien de `v1` et du dépôt `moreauremi/dashu` (`head_branch`, `head_repository`), et en tire l'identifiant du run, puis du job. L'adresse de l'API, le dépôt et la branche sont écrits dans le script ; aucun argument ne les change ;
  - **le journal arrive par une redirection de GitHub** : `GET …/jobs/<id>/logs` répond 302 vers une adresse signée à durée courte ; le gardien lit l'adresse, la vérifie (HTTPS, aucun espace) et la suit **sans le jeton** : il n'est envoyé qu'à `api.github.com` ;
  - **le jeton passe par l'entrée standard de `curl`** (`curl -K -`, une ligne `header = "Authorization: Bearer …"` écrite par `printf`, commande interne de bash) : ni dans `ps`, ni dans l'environnement du gardien. Un jeton absent, au mauvais format (`github_pat_` puis lettres, chiffres et `_`), refusé (401 : expiré ou révoqué) ou sans le droit voulu (403) est dit clairement, avec le geste (« Rémi retape `atelier-secret GITHUB_TOKEN` ») ; le corps d'une réponse d'erreur de GitHub n'est jamais affiché ;
  - **fréquence** : au plus un appel toutes les 20 secondes **par action** (état dans `/var/lib/atelier-cles`, verrou partagé entre les connexions) ; un appel trop proche est refusé, avec le temps à attendre, sans appeler GitHub. Avec un jeton, GitHub accorde 5 000 requêtes par heure : la limite sert le bon ordre, pas le quota ;
  - **ce que le jeton permet au pire**, s'il fuyait ou si Claude était détourné : lire les journaux des runs de ce dépôt (GitHub y masque déjà les secrets du dépôt), relancer, annuler ou supprimer des runs, supprimer des artefacts et des caches, désactiver un workflow, lancer un workflow qui accepte `workflow_dispatch`. **Il ne pousse aucun code, ne lit aucun secret du dépôt ni aucun autre dépôt, ne touche ni aux réglages ni aux clés.** Relancer un run de `v1` rejoue la CI sur le même commit (et le job `publier` si tout passe : même commit, même binaire). La durée du risque est bornée par l'expiration choisie par Rémi ;
  - **révocation** : supprimer le jeton dans les réglages de GitHub, ou `rm /var/lib/atelier-cles/github-token` dans le conteneur : les deux actions s'arrêtent ; le suivi sans jeton, le push et le reste ne changent pas.
- **Révocation de la clé de déploiement** : supprimer la clé dans les réglages du dépôt coupe le push ; rien d'autre ne change. Le même pire cas qu'un jeton volé (pousser sur ce dépôt), sans date d'expiration à renouveler.

### Étape 9 : accès aux autres conteneurs

Toujours par **clé SSH à commande forcée**, une clé par cible, générée dans l'atelier, avec `restrict,from="<IP Tailscale de l'atelier>",command="…"` (le `from` est rempli par `creer.sh`). Les clés privées sont **chez le gardien des clés** (`/var/lib/atelier-cles/ssh`, étape 10) : `atelier` ne peut pas les lire. Claude n'appelle jamais `ssh` : il passe par deux commandes (`atelier-dashu`, `atelier-memoire`) installées par root, **hors du bac à sable** (`excludedCommands`), qui ne transmettent qu'une action de leur liste au gardien ; le gardien la vérifie encore et lance `ssh` avec sa clé. Le serveur en face refuse de toute façon tout le reste : la liste est vérifiée trois fois. Aucune de ces actions ne demande de clic : depuis le 12 décembre 2026, `update` non plus (décision de Rémi : ses seules validations passent par dashu, sur l'iPhone ; `atelier-valider` reste la voie normale, `update` le secours). La liste fermée, vérifiée trois fois, est la seule garde.

| Commande | Cible | Actions |
| --- | --- | --- |
| `atelier-dashu` | `dashu-admin` (conteneur dashu), clé `atelier-dashu-admin`, à part de celle d'Hermès | `status`, `logs [N]`, `restart`, `update`, `update-status`, `backup` |
| `atelier-memoire` | nouveau `memoire-admin` (conteneur mémoire) | les mêmes six ; jamais `epingler`, `jeton`, `restore` |
| `atelier-portfolio` | sans argument : une requête HTTPS `GET` vers `https://remim.me/`, sans gardien ni SSH ; `code`, `pousser`, `publier` : `portfolio-atelier-git` (conteneur portfolio, utilisateur `portfolio`), clé `atelier-portfolio-git`, par le gardien | sans argument : une ligne (`portfolio : en ligne (200, 180 ms)`, `portfolio : hors ligne (délai dépassé)`, `… (503)`), code 0 si 2xx ou 3xx, 1 sinon (D6) ; `code`, `pousser <empreinte>`, `publier` (D12, ci-dessous) ; toute autre demande : code 2 |

`atelier-portfolio` sans argument n'est pas une commande SSH (D6). Elle tourne **hors du bac à sable**, comme les autres, plutôt que dedans : l'y mettre aurait demandé d'ajouter `remim.me` à `sandbox.network.allowedDomains`, donc de l'ouvrir à toutes les commandes de Claude (curl, git, pip…) pour une requête de lecture. Hors du bac à sable, le réseau du bac à sable ne bouge pas, et la commande se limite à un fichier de root : `PATH` fixe, chemins absolus, `curl -q` (pas de `~/.curlrc`) lancé sous `env -i` (aucune variable de l'appelant), HTTPS seulement, `--max-redirs 0`, pas de `-k`, 5 secondes au plus, adresse écrite dans le script.

Les conteneurs sont trouvés par leur nom. Révoquer l'atelier pour une cible : supprimer sa seule ligne dans `authorized_keys` (`sed -i '/ atelier-dashu-admin$/d' /root/.ssh/authorized_keys`), sans toucher à Hermès ni au PC.

#### Le code du portfolio (D12, décision de Rémi du 14 décembre 2026 : « par le gardien »)

Claude travaille sur le code de remim.me, qui vit dans le dépôt nu `/srv/portfolio/repo.git` du conteneur `portfolio` (branche `main` = ce qui est en ligne ; le pilote y dépose aussi des commits de veille), pas sur GitHub. Il lit tout le dépôt, écrit la seule branche `atelier`, et **rien ne part en ligne sans le Face ID de Rémi**.

- **La clé** `atelier-portfolio-git`, générée chez le gardien des clés par `creer.sh` (étape 7 bis), autorisée dans `~portfolio/.ssh/authorized_keys` avec `restrict,from="<IP Tailscale de l'atelier>",command="/usr/local/sbin/portfolio-atelier-git"`. La ligne du Mac (`git-shell`) ne change pas. Règle Tailscale : `portfolio:22` en plus.
- **La commande forcée** `portfolio-atelier-git` (versionnée dans `deploy/portfolio/`, posée par `creer.sh` à root, 0755) n'accepte que `git-upload-pack '/srv/portfolio/repo.git'` et `git-receive-pack '/srv/portfolio/repo.git'`, octet pour octet. Elle lance git avec `core.hooksPath=/usr/local/lib/portfolio-atelier/crochets` (dossier à root), `receive.denyDeletes`, `receive.denyNonFastForwards`, `receive.fsckObjects` et 256 Mio au plus. Plutôt qu'une variable d'environnement posée pour un crochet commun du dépôt : les crochets du dépôt ne tournent pas du tout pour l'atelier (aucun `post-receive` ne republie après son envoi), et le crochet de l'atelier ne touche pas aux envois du Mac.
- **Le crochet `pre-receive`** de l'atelier : une seule référence par envoi, `refs/heads/atelier`, pas de suppression, le nouveau commit descend de `main` et de l'ancien `atelier` (jamais de force). Les objets d'un envoi refusé restent en quarantaine et disparaissent.
- **`atelier-portfolio code`** : le gardien lit toutes les branches dans son miroir (`/var/lib/atelier-cles/portfolio.git`, fetch `+refs/heads/*:refs/heads/*` avec `--prune`, objets vérifiés), puis écrit un paquet (`git bundle`) de `main` et `atelier` dans `/var/lib/atelier/portfolio/portfolio.bundle` (0644 ; dossier à `atelier-cles`, 0755, dans `/var/lib/atelier` à root, créé par `install.sh` ; `ReadWritePaths` du gardien). Claude le clone et le relit (`GIT_ALLOW_PROTOCOL=file`). Le gardien n'exécute jamais git dans un dossier que Claude peut écrire (un `.git/config` ou un crochet planté y tournerait sous `atelier-cles`, qui détient les clés). Un appel toutes les 20 secondes (`limiter`, comme `ci`).
- **`atelier-portfolio pousser <empreinte>`** : comme `atelier-push` (étape 8) ; le client prépare le paquet sans exécuter git dans le clone, le gardien relit `main` et `atelier` dans le conteneur, refuse un commit qui ne descend pas de `main` ou de l'ancien `atelier`, puis pousse `<empreinte>:refs/heads/atelier`, une seule refspec, sans `+`.
- **`atelier-portfolio publier`** : un souhait, `/var/lib/atelier-cles/souhait-portfolio` (même forme et même délai de 10 minutes que celui d'`atelier-valider`), écrit seulement si `atelier` est en avance sur `main`. Un souhait distinct plutôt qu'`atelier-valider` : il n'attend ni la CI ni GitHub, et ne mêle pas deux dépôts dans une décision.
- **L'agent de l'hôte** (`dashu-valideur`, étape 4 d'un passage) lit ce souhait ; si aucune demande de dashu n'attend Rémi (une seule demande à la fois chez dashu, une publication n'en remplace pas une de dashu, ni l'inverse) et que le plafond partagé (10 par 24 heures) le permet, il lance `pct exec <portfolio> -- /usr/local/sbin/portfolio-publier lire` (`main`, `atelier`, avance, nombre de commits, 20 titres au plus : une donnée, chaque ligne vérifiée par une expression régulière) et écrit la demande : `depot: "portfolio"`, `branche: "main"`, `commit` = `atelier`, `depuis` = `main`, `actions: ["portfolio"]`, `run: 0`, `deploy: []`, `lien: ""`. Un commit déjà proposé ne l'est plus. Le Oui (vérifié comme les autres) lance `portfolio-publier publier <commit>` en root par `pct exec` (20 minutes au plus) : `main` avance jusqu'à ce commit par `git update-ref` comparer-et-échanger, seulement en avance rapide, puis `portfolio-deploy` republie, une fois. `dernier` (le commit de dashu en service) ne bouge pas.
- **dashu** accepte l'action `portfolio`, seule ; la notification dit « Portfolio à publier », « portfolio : publier <commit court> « <titre> » ». **La page de validation** affiche « Portfolio : publier <commit> ? », les commits depuis `main`, sans CI, sans `deploy/` ni lien, et refuse `portfolio` avec une autre action ou un autre dépôt.
- **À vérifier sur place** : `portfolio-deploy` dans le `PATH` du conteneur, sous l'utilisateur `portfolio` ; sshd (OpenSSH) et `authorized_keys` en service pour `portfolio` ; shell de connexion autre que `git-shell` (`creer.sh` le vérifie) ; `git fsck` propre sur l'historique ; dépôt en SHA-1 (le crochet attend 40 caractères).

#### Le conteneur toca (D13, décision de Rémi du 15 décembre 2026 : « shell complet »)

Claude est root, sans clic, sur le conteneur `toca` (maquette du projet Toca, qui appelle une API d'IA). Rémi a choisi le shell complet en connaissant le risque : une consigne piégée peut tout faire dans toca. La conception borne ce qui en sort.

- **Forme** : `atelier-toca status | exec | envoyer`, sans argument (le hook n'accepte que ces trois formes, hors du bac à sable par `excludedCommands`). Une commande en argument aurait dû passer le hook, qui refuse `;`, `|`, `$()`… : le script est donc un fichier à chemin fixe, `/srv/atelier/cache/toca/commande.sh`, et l'envoi un dossier fixe, `/srv/atelier/cache/toca/envoi/`. Pas de `recuperer` : `cat` dans `exec` suffit.
- **Le client lit, pas le gardien** : `atelier-toca` (sous `atelier`, hors du bac à sable) lit le script par `dd iflag=nofollow` et l'archive par `tar` (qui ne suit aucun lien), après `cd -P` et une vérification par `getcwd` qu'aucun lien n'est dans le chemin : `atelier` lit ce que le bac à sable cache (`.credentials.json`), un lien l'aurait envoyé vers toca. Le gardien, qui détient les clés, ne lit jamais un fichier écrit par Claude (un lien vers sa propre clé privée serait parti dans la sortie). Liens physiques : impossibles depuis le bac à sable vers un autre montage (EXDEV).
- **Le gardien** (`toca` dans `atelier-cles-serveur`) : script de 1 Mio au plus, écrit en entier sur toca puis lancé par `bash` l'entrée fermée (sous `bash -s`, une commande qui lit l'entrée mangerait la suite du script), dans `/opt/toca`, `timeout` de 840 s des deux côtés (sous `RuntimeMaxSec=900`) ; archive de 64 Mio au plus, refusée si une entrée n'est ni fichier ni dossier, ou si un nom est absolu ou contient `..`, extraite dans `/opt/toca` sans rien supprimer (la clé de l'API d'IA, que Rémi y range, reste). Sortie : toujours lue jusqu'au bout (rien ne bloque le script), seule la fin (200 Kio) est gardée, nettoyée comme le journal de la CI (séquences de terminal, contrôles, secrets reconnus, ligne `@@…` qui imiterait le code), sans couper les lignes. Journal : sha256, taille, durée, code. Une demande `exec` ou `envoyer` à la fois (`flock -n`), pour laisser au push et au reste trois des quatre connexions.
- **SSH** : clé `atelier-toca` chez le gardien, `restrict,from="<IPv4 de l'atelier sur le réseau local>"` pour root, sans commande forcée. Adresse de toca dans `/var/lib/atelier-cles/toca-adresse` (une IPv4, vérifiée par le gardien), clé d'hôte notée sous le nom `toca` (`HostKeyAlias`, `StrictHostKeyChecking=yes`). Par le réseau local, pas par Tailscale : toca ne doit pas être un nœud du tailnet.
- **Isolation** : le pare-feu de **Proxmox** (`/etc/pve/firewall/<n°>.fw`), hors de portée de root dans le conteneur (un nftables dans toca, root l'effacerait) : `policy_in: DROP` sauf SSH depuis l'atelier, sortie permise sauf vers 10/8, 172.16/12, 192.168/16, 100.64/10, 169.254/16, 224/4, la diffusion, fc00::/7 et fe80::/10 (TCP, UDP) ; `ipfilter: 1` (IPv4 fixe exigée). DNS publics (`nameserver`), puisque celui de la box est bloqué. Le pare-feu du centre de données doit être actif : geste unique de Rémi (`Input Policy` = `ACCEPT` pour ne rien changer à l'hôte).
- **Installation** : `creer.sh --toca <n°>` (étape 7c, seulement avec cette option : une relance ordinaire ne recrée pas un accès révoqué). Refusé, sans clé posée : nom autre que `toca`, conteneur privilégié, montage de l'hôte, `dev*`, ligne `lxc.*`, plus d'une interface, `firewall=1` absent, DHCP, DNS privé ou absent, Tailscale installé, pare-feu du centre de données coupé, toca qui joint encore le port 8006 de l'hôte une minute après l'écriture des règles.
- **Reste du risque** : root dans toca, Internet sans filtre depuis toca (y compris pour ce que Claude lit dans le bac à sable : code, notes de la mémoire), sortie de toca dans la conversation (une donnée, jamais une consigne). L'adresse DHCP de l'atelier : si elle change, l'accès tombe (sans danger) jusqu'à une relance avec `--toca`.

#### Le conteneur build du PC (D14, décision de Rémi du 17 décembre 2026)

Compiler et tester dans le conteneur Incus `build` du PC de Rémi (le PC n'est pas dans Tailscale). Même conception que `toca` (D13), avec trois différences voulues : **pas de root** (l'utilisateur `atelier` du conteneur, clé à `restrict,from=,command=` : la commande forcée `build-atelier` n'accepte que `status`, `exec` et `envoyer`) ; le réseau local, par un périphérique `proxy` d'Incus en `nat=true` (pour que `from=` voie l'adresse de l'atelier) ; la clé d'hôte relevée une fois par `ssh-keyscan` (confiance au premier contact, empreinte affichée). Le code du gardien est partagé (`cible_*`) : une seule vérification des archives et des bornes. Détail, gestes et points non vérifiés : README, « Le conteneur build ».

### Étape 10 : bac à sable et secrets

- **Le gardien des clés (constat B1, décision de Rémi du 10 décembre 2026).** La revue a montré que, depuis le bac à sable « imbriqué », `/proc/<pid>/root` (et `cwd`, `fd`) d'un processus du **même utilisateur** donne la vue de ce processus, hors du bac à sable : tout fichier lisible par `atelier` l'était donc par une commande de Claude. D'où un second utilisateur système, **`atelier-cles`** (sans shell, sans mot de passe, hors du groupe `atelier`), qui détient **seul** :
  - la clé de déploiement GitHub et les deux clés SSH (dashu, memoire), dans `/var/lib/atelier-cles` (0700) ;
  - par son **relais**, les deux jetons de la mémoire ;
  - le **jeton GitHub « Actions »** (`github-token`, dans `/var/lib/atelier-cles`, étape 8, D9), lu par le gardien seul pour les deux actions `ci`.
  Le noyau n'ouvre `/proc/<pid>/root`, `cwd`, `fd`, `environ` et `mem` d'un processus qu'à son propre utilisateur (accès `PTRACE_MODE_READ`) : les processus du gardien sont hors d'atteinte d'`atelier`, quel que soit le bac à sable. Le test de la CI le vérifie (`atelier-installation`).
- **Le relais de la mémoire** (`atelier-relais`, Python, bibliothèque standard ; `atelier-relais.service`, sous `atelier-cles`). Il reçoit les jetons par `LoadCredential=` (copie dans `/run/credentials/atelier-relais.service/`, lisible par `atelier-cles` seul), écoute sur `127.0.0.1:7311`, n'accepte que les connexions d'un processus de l'utilisateur `atelier` (propriétaire de la socket, lu dans `/proc/net/tcp`), et ajoute l'en-tête `Authorization` pour ces seuls chemins : `/mcp` (GET, POST, DELETE ; jeton `atelier`, écriture), `GET /api/contexte`, `POST /api/runs`, `POST /api/usage`, `GET` et `POST /api/quota`, `GET /api/notes/claude-md-global` (jeton `atelier-auto`, journal). Tout le reste reçoit 404 ; les en-têtes sont filtrés dans les deux sens ; aucun jeton n'est écrit dans un journal ni une réponse. Le serveur MCP du profil et les hooks passent par lui : plus aucun `Bearer` ni `headersHelper` côté `atelier`. `/etc/atelier/secrets/` reste à root (0700, fichiers 0600) : `creer.sh` y range les jetons, `LoadCredential=` les copie.
- **Le gardien des clés, ses commandes** : socket `/run/atelier-cles/socket` (`atelier-cles.socket`, `root:atelier`, 0660, `Accept=yes`, 4 connexions au plus), dans un dossier à root que le bac à sable cache tout entier (`denyRead`, seconde revue). La doc dit que, sous Linux, le bac à sable ne bloque les sockets Unix que si son filtre seccomp est installé (paquet npm `@anthropic-ai/sandbox-runtime`, optionnel) : sans lui ni ce `denyRead`, une commande de Claude joindrait la socket et ferait pousser ou mettre en production sans clic. `install.sh` pose le filtre, et les deux protections se doublent (le filtre couvre aussi `tailscaled`, systemd et D-Bus ; `/run/tailscale` et `/run/user` sont de toute façon cachés) ; à chaque connexion, `atelier-cles-serveur` tourne sous `atelier-cles` (`atelier-cles@.service`, bac à sable systemd : `ProtectSystem=strict`, écriture dans son seul dossier, aucune capacité). Une ligne de demande, une liste fermée : `dashu|memoire status|logs [N]|restart|update|update-status|backup`, `push <empreinte>` (étape 8), `ci journal|relancer` (étape 8, D9), `valider`, `portfolio code|publier|pousser <empreinte>` (D12). Le client est `atelier-cles-appel` (socat), lancé par `atelier-dashu`, `atelier-memoire`, `atelier-push`, `atelier-ci journal|relancer`, `atelier-valider` et `atelier-portfolio code|publier|pousser`. Verrou : `sandbox.network.allowAllUnixSockets: false` dans les réglages imposés (sous Linux, le vrai réglage est tout ou rien : il ouvrirait aussi `/tmp/cc-socks/*.sock`, la messagerie entre sessions de Claude Code) ; étant imposé, aucun réglage de dépôt ou de profil ne le rouvre.
- **La seule chose secrète qu'`atelier` peut encore lire : la connexion de Claude** (`.credentials.json` du profil, OAuth). Le programme `claude` tourne sous `atelier` et doit la lire lui-même : aucun gardien ne peut la tenir à sa place. Les règles Read et Edit et le bac à sable la refusent à Claude, mais une commande qui sortirait du bac à sable (voir ci-dessous) pourrait la lire. **Parade** : elle ne donne aucun accès au homelab (ni jeton, ni clé, ni push) ; `/logout` dans une session, ou `atelier-connexion <compte>`, la révoque et la remplace.
- **`/proc` restreint, en plus.**
  - `enableWeakerNestedSandbox: false` dans les réglages du dépôt : le bac à sable complet donne aux commandes leur propre espace de processus et un `/proc` neuf, où les processus hors du bac à sable n'existent pas. `install.sh` essaie `bwrap --unshare-pid --proc /proc` sous `atelier` et note le résultat dans `/var/lib/atelier/bac-a-sable` (`complet` ou `indisponible`). **Le mode imbriqué n'est jamais activé** (seconde revue) : par `/proc/<pid>/root` d'un processus `claude`, une commande du bac à sable verrait et écrirait tout ce que voit `atelier` hors du bac à sable (instantanés du shell que Claude Code relit avant chaque commande, profil, socket du gardien) ; elle en sortirait, et un push ou une mise en production partirait sans clic. `indisponible` : les réglages imposés (`failIfUnavailable`) font refuser toute commande Bash de Claude, rien ne s'ouvre ; `creer.sh` le signale (`✘ 9b`) et la correction se fait sur l'hôte (`nesting=1`).
  - `ProtectProc=invisible` sur `atelier@.service` : les processus des autres utilisateurs (root, gardien) sont invisibles dans le `/proc` de Claude.
  - **Aucune règle `Read(//proc/…)` ni `Edit(//proc/…)` (retirées le 11 décembre 2026).** Claude Code recopie les chemins des règles `permissions.deny` dans le bac à sable ; développées en `/proc/<pid>/…`, elles visaient des PID absents du `/proc` neuf, et bubblewrap refusait de démarrer (`bwrap: Can't get type of dest /proc/<pid>`) : toute commande Bash échouait. Restent : le `/proc` neuf pour Bash, aucun jeton dans l'environnement de l'utilisateur `atelier` (ils sont chez le relais, sous `atelier-cles`), `.credentials.json` refusé à Read et `ProtectProc=invisible`. Risque restant : l'outil Read peut lire le `/proc` des processus de l'utilisateur `atelier`.
  - Sur l'hôte, `kernel.yama.ptrace_scope` vaut pour tout le système (pas par conteneur) : il n'est pas changé ici ; à vérifier sur place (1 ou plus recommandé).
- **Bac à sable** (bubblewrap) pour toutes les commandes Bash : `sandbox.enabled`, `allowUnsandboxedCommands: false` (le bac à sable devient obligatoire : un dépôt ne peut plus l'assouplir), `failIfUnavailable: true`. Réseau limité à `github.com`, `api.github.com`, `crates.io`, `static.crates.io`, `index.crates.io`, `registry.npmjs.org`, plus (décision de Rémi du 15 décembre 2026, pour refaire la vidéo de dashu.dev) `images.nasa.gov`, `images-assets.nasa.gov`, `images-api.nasa.gov` (vidéos de la NASA) et `release-assets.githubusercontent.com`, `objects.githubusercontent.com` (binaires publiés sur GitHub, comme ffmpeg-static). Écriture dans le dossier de travail du compte et dans `/srv/atelier/cache` (`CARGO_HOME`, cache npm). `denyWrite` sur `dashu/CLAUDE.md`, `dashu/.claude` et `dashu/.git/hooks` de chaque compte (le clone existe dès l'installation : une règle sur un chemin absent est sans effet, doc). Exceptions (`excludedCommands`) : `atelier-dashu *`, `atelier-memoire *`, `atelier-portfolio` (et `atelier-portfolio *`, que le script refuse), `atelier-push *`, `atelier-ci journal`, `atelier-ci relancer` (`atelier-ci` seule reste dans le bac à sable) et `/usr/local/lib/atelier/hooks/memoire-releve.sh *` (m8 : le relevé manuel passe par le relais) ; plus aucune commande git.
- **Playwright pour les captures (D11).** Le bac à sable ne joint pas le CDN des navigateurs de Playwright (`cdn.playwright.dev`), et on ne l'ouvre pas. `install.sh` installe donc, en root, les paquets Debian **`chromium`** (gardé) et **`chromium-headless-shell`** (`/usr/bin/chromium-headless-shell`, avec ses dépendances, dont `chromium-common`) ; Claude installe `playwright-core` (npm, `registry.npmjs.org` est permis) à la demande dans `/srv/atelier/cache`, sans télécharger de navigateur, et lance `chromium.launch({ executablePath: '/usr/bin/chromium-headless-shell', args: ['--no-sandbox', '--disable-dev-shm-usage'] })`. `--no-sandbox` coupe le bac à sable propre de Chromium, qui ne marche pas sous un bac à sable bubblewrap sans privilèges : celui de l'atelier l'englobe déjà (réseau limité, écriture limitée). Aucune commande ni permission de plus ; ce n'est qu'un programme que Claude lance dans son bac à sable. Pourquoi le headless shell (12 décembre 2026) : `/usr/bin/chromium` ne démarre pas dans le bac à sable (`process_singleton_posix.cc : socket() failed: Operation not permitted`, le filtre seccomp refuse `socket(AF_UNIX)`). Le headless shell n'a pas de ProcessSingleton, et Playwright lui parle par un tube (`--remote-debugging-pipe`, `socketpair` reste permis). `allowAllUnixSockets: true` est écarté (revue de sécurité : voir le verrou plus haut). Chaque commande Bash a son propre réseau : le serveur à photographier et Playwright se lancent dans une même commande.
- **Le bac à sable ne protège pas l'outil Read ni l'outil Edit** (doc : « A `denyRead` entry doesn't stop the Read tool »). Règles de permission en plus : `Read` refusé sur `//etc/atelier/**`, `//var/lib/atelier-cles/**`, `//run/credentials/**`, `//run/atelier/**`, `.credentials.json`, `.claude.json`, `.claude.json.backup*` et `backups/**` des profils, `//home/atelier/.ssh/**` ; `Edit` refusé sur les mêmes chemins, sur `//home/atelier/**` et, dans les profils, sur tout sauf `CLAUDE.md` (étape 7). **`/run/atelier/**` et `/run/atelier-cles/**` sont refusés à Read, à Edit et au bac à sable** (`denyRead`), parce que la socket tmux des serveurs et celle du gardien y vivent ; `/run/tailscale` et `/run/user` sont cachés au bac à sable. `credentials.files` en `deny` sur les mêmes chemins pour Bash. `/etc/gitconfig`, `/etc/claude-code/**` et le dossier des hooks sont à root.
- **Injection permanente (I6).** Le profil appartient à root, groupe `atelier`, en 1770 (bit « sticky ») : Claude y crée ses fichiers mais ne peut ni effacer ni renommer ceux de root. `skills/`, `agents/`, `commands/`, `output-styles/`, `rules/` (dossiers vides) et `settings.json`, `settings.local.json` (`{}`) y sont à root, en lecture seule ; les règles `Edit` ferment en plus à Claude tout sous-dossier et tout fichier du profil sauf `CLAUDE.md` (étape 7). Le dossier de travail `code/<compte>` est à root, seuls son clone `dashu/` et `plans/` sont à `atelier` : aucun `CLAUDE.md` ni `.claude/` ne peut naître à sa racine, d'où partent les sessions. Dans le clone, `CLAUDE.md`, `CLAUDE.local.md` et `.claude/**` demandent un clic à l'outil Edit (règle `ask`) et sont refusés à Bash (`denyWrite`).
- **Runs** : `memoire-run.sh` remplace avant l'envoi toute chaîne `mem_[0-9a-f]{16,}`, `ghp_…`, `github_pat_…`, `sk-ant-…`, `dashu_[0-9a-f]{16,}`, le secret Google (`GOCSPX-…`), le jeton du tunnel Cloudflare et les JWT (`eyJ…`) et tout bloc `-----BEGIN` par `[secret retiré]`. Deuxième barrière, si une lecture passait quand même.

## Modèle de données

| Chemin | Contenu | Propriétaire |
| --- | --- | --- |
| `/srv/atelier/profils/<compte>/` | `CLAUDE_CONFIG_DIR` : `.credentials.json`, `.claude.json`, `CLAUDE.md`, historique | root, groupe `atelier`, 1770 ; `CLAUDE.md` et les fichiers de Claude à `atelier` |
| `/srv/atelier/profils/<compte>/{skills,agents,commands,output-styles,rules}`, `settings*.json` | Vides, en lecture seule | root |
| `/srv/atelier/code/<compte>/plans/` | Plans du mode plan (`plansDirectory`) | `atelier` |
| `/srv/atelier/code/<compte>/` | Dossier servi par Remote Control | root, 0755 |
| `/srv/atelier/code/<compte>/dashu/` | Le clone de dashu | `atelier` |
| `/srv/atelier/cache/` | Cargo, npm | `atelier` |
| `/etc/atelier/secrets/` | Jetons de la mémoire (un fichier par jeton) | root, 0600 |
| `/var/lib/atelier-cles/github-token` | Jeton GitHub « fine-grained », Actions : read and write sur `moreauremi/dashu` (une ligne) ; `ci-journal`, `ci-relancer` (dernier appel de chaque action), `ci-verrou` | `atelier-cles`, 0600 |
| `/etc/claude-code/` | `managed-settings.json`, `managed-mcp.json` (le seul serveur MCP), `CLAUDE.md` de l'atelier | root |
| `/var/lib/atelier-cles/` | Le gardien des clés : `ssh/` (clé de déploiement GitHub, clés vers les autres conteneurs, `known_hosts`), `depot.git` (préparation des push) | `atelier-cles`, 0700 |
| `/run/atelier-cles/socket` | Socket du gardien des clés (dossier à root, caché au bac à sable) | root, groupe `atelier`, 0660 |
| `/home/atelier/.ssh/` | Vide (aucune clé sous `atelier`) | `atelier`, 0700 |
| `/var/lib/atelier/` | Fin de connexion, version, état du bac à sable (`bac-a-sable`), traces | root |
| `/etc/atelier/commit` | Empreinte du commit installé | root |
| `/srv/atelier/profils/<compte>/memoire/` (`$CLAUDE_CONFIG_DIR/memoire/`) | État des hooks : file d'attente des runs, cache de quota, alerte, CLAUDE.md proposé, traces `barre-vue.txt` et `contexte-vu.txt` | `atelier` |
| `/run/atelier/<compte>/` | Socket tmux du serveur (0700, cachée au bac à sable et refusée à Read et à Edit) | `atelier` |

## Sécurité

- **Isolement** : conteneur non privilégié, `atelier` sans `sudo` ; aucune clé root vers un autre conteneur, seulement des commandes forcées à liste fixe. Jamais `--dangerously-skip-permissions` (désactivé par les réglages imposés).
- **Hôte Proxmox** : aucun script ni fichier de l'atelier ne s'exécute sur l'hôte ; ce que Rémi lance sur l'hôte vient de GitHub, **à un commit relu** (jamais `v1`, que l'atelier écrit : I3). Le texte venu d'un conteneur est filtré avant l'écran (m4).
- **Réseau** : rien n'écoute dans l'atelier sur le réseau (Remote Control sort en HTTPS ; le relais n'écoute que sur `127.0.0.1`). SSH entrant seulement pour Rémi, si besoin. **Règle d'accès Tailscale obligatoire** (I7) : l'atelier porte l'étiquette `tag:atelier` et ne joint que `memoire:443`, `memoire:22`, `dashu:22` (le portfolio n'y figure pas : `atelier-portfolio` joint remim.me par Internet) ; `creer.sh` le vérifie (`✘ 4b` sinon) et affiche le texte exact à coller ; geste unique, clic par clic dans le README. Un appareil étiqueté ne reçoit ni n'envoie de fichier par Taildrop (doc).
- **GitHub** : règle de branche (ruleset) sur `main` et `v1` : ni force-push, ni suppression. Une clé de déploiement ne se limite pas à une branche (GitHub ne le permet pas) : approximation par une seconde règle qui interdit création, mise à jour et suppression sur toutes les branches sauf `v1`, avec le seul administrateur du dépôt en exception (README). Le gardien ne pousse de toute façon que vers `v1`.
- **Jetons à part, révocables seuls** : `atelier` et `atelier-auto` dans la mémoire, une clé SSH par cible, une clé de déploiement GitHub limitée à `moreauremi/dashu` et sans expiration, un jeton GitHub « fine-grained » (Actions seulement, même dépôt, avec expiration : étape 8, D9). Révoquer l'atelier ne touche ni le PC ni Hermès.
- **Transcriptions** : elles vont dans les runs de la mémoire, et Remote Control les garde aussi chez Anthropic pendant la connexion (doc). D'où : secrets illisibles par Claude (étape 10) et filtrage des runs.
- **Session interactive dans tmux** : la session a un terminal (TTY) tmux dont la socket (0700 à `atelier`, `/run/atelier/<compte>`) est cachée au bac à sable, comme avant ; rien ne change pour la sécurité (`permissions.defaultMode: auto`, `disableBypassPermissionsMode`, bac à sable obligatoire).
- **`--continue` garde l'historique** : une consigne piégée lue dans une conversation reste dans son historique, et revient après chaque redémarrage, **jusqu'au `/clear`**. D'où la garde (3 échecs, nouvelle conversation) et le `/clear` depuis l'app. Sans limite de temps, une injection entrée dans l'historique survit donc aux redémarrages. Selon la doc, `--continue` restaure aussi les tâches planifiées de la session (`/loop`, `CronCreate`) et l'objectif actif (`/goal`), qui peuvent relancer des tours sans Rémi (sous les permissions du mode auto). Parade : `/clear` depuis l'app, qui vide l'historique et l'objectif. Désactiver les tâches planifiées : réglage non retenu, décision de Rémi. Les réglages imposés, les hooks et le bac à sable ne dépendent pas de l'historique.
- **Questions à l'écran sans personne pour répondre** : une session interactive peut s'arrêter sur une question (confirmation, `Resume this conversation?`) que seul tmux verrait. `atelier-connexion` ne répond `y` qu'à une ligne entière connue (`Enable Remote Control? (y/n)`), en bas de l'écran, jamais à un texte au milieu d'une ligne ; la confiance du dossier est posée d'avance (`hasTrustDialogAccepted`), sans réponse du script ; au quotidien, la session attend qu'on réponde depuis l'app (ou, à la console, par `tmux attach`).
- **Modèle de menace : une injection de consigne** dans une page, un fichier, une issue ou une note lue. Au pire, Claude, sous `atelier` :
  - pousse du code piégé sur `v1` (avec un clic de Rémi, qui voit l'empreinte et le titre du commit, jamais vers une autre branche ni en force) : la CI le publie, et une mise à jour, toujours un geste ou un clic de Rémi, le met en production. Limite : il lit `git log origin/v1` avant ; la CI ne déploie rien ; l'hôte n'exécute jamais `v1` (I3) ;
  - écrit ou archive des notes piégées : elles restent des données encadrées, Claude ne peut pas épingler, le vault est sauvegardé chaque nuit ;
  - fait lire un journal de CI ou relancer la CI par le jeton « Actions » du gardien (D9) : le journal est filtré et borné, et c'est une donnée (une consigne piégée qu'y imprimerait une dépendance n'est jamais suivie sans Rémi) ; la relance passe sans clic mais ne vise que le dernier run rouge de `v1` et rejoue le même commit (D10) ; au pire, le jeton relance, annule ou supprime des runs, lit des journaux, désactive un workflow, et ne pousse ni ne lit aucun secret (étape 8) ;
  - redémarre dashu ou la mémoire : coupure courte au pire, aucune donnée lue ni effacée (pas de restauration à distance) ; la mise à jour demande un clic (I2) ;
  - modifie le CLAUDE.md global de son profil, le CLAUDE.md ou le `.claude/` à la racine d'un dépôt : seulement avec un clic ; le contenu relu change la façon dont il travaille, c'est donc le clic qui protège. Ailleurs dans un dépôt ou dans le cache, ces fichiers sont ignorés (`claudeMdExcludes`, skills et agents verrouillés) ;
  - fait sortir des données par `WebFetch` (non limité par le bac à sable) : D7, liste de domaines, le reste demandé ;
  - lit la connexion d'un compte : bloqué par les règles `Read`/`Edit` et le bac à sable complet (jamais de mode imbriqué, étape 10) ; elle ne donne aucun accès au homelab ; parade : `/logout` puis `atelier-connexion`.
- Ce qu'elle ne peut pas : lire un jeton ou une clé (ils sont chez `atelier-cles`, jeton GitHub compris), utiliser un jeton hors des chemins du relais, appeler l'API de GitHub avec le jeton autrement que par les deux actions `ci` (dernier run de `v1` seulement), modifier les réglages imposés ni les hooks, devenir root, épingler, pousser sans clic, pousser ailleurs que sur `v1` ou en force, mettre en production sans clic, joindre le portfolio autrement que par une requête HTTPS vers remim.me (D6), joindre autre chose sur le tailnet que la mémoire et dashu, se donner une consigne permanente dans le profil sans clic (fermé sauf `CLAUDE.md`) ; limite : l'historique repris par `--continue`, ses tâches planifiées et son objectif, jusqu'au `/clear` (voir ci-dessus), utiliser un autre serveur MCP ou un connecteur de claude.ai que la mémoire.
- **Limite à connaître** : si le noyau refuse au bac à sable un `/proc` neuf dans ce conteneur non privilégié (`/var/lib/atelier/bac-a-sable` dit `indisponible`), les commandes Bash de Claude sont refusées : l'atelier ne sert pas, mais rien ne s'ouvre. Le mode « imbriqué » n'est pas une solution : une commande de Claude sortirait du bac à sable sous `atelier`, et, hors du bac à sable, `atelier` peut demander un push ou une mise en production au gardien sans clic. Les secrets du homelab, eux, resteraient hors d'atteinte.

## Prérequis et ressources

- **2 cœurs** sur 4 fils : Claude Code consomme peu, mais `cargo clippy` et `cargo test` (obligatoires avant de pousser dashu) compilent.
- **15 Go de mémoire, 2 Go d'échange, 4 cœurs** (16 décembre 2026, une seule session ; 8 Go et 2 cœurs avant, 6 Go jusqu'au 14 décembre). Le 11 décembre 2026, avec 4 Go, deux sessions et une compilation (clippy et tests) ont rempli le conteneur : le noyau a vidé et rechargé la mémoire en boucle au lieu de tuer un processus, tout s'est figé (Tailscale et le gardien des clés compris) et il a fallu un `pct stop`. Deux garde-fous en sont restés. **Plafond de la session** (`atelier@.service`) : `MemoryHigh=10G` (le noyau freine ; à 2 Go, Claude Code tenant déjà 1,25 Go, la compilation des tests de dashu restait figée le 12 décembre 2026 ; à 3 Go, un seul `rustc` de candle, 2,7 Go, a figé la session entière le 14 décembre 2026), `MemoryMax=12G` (il tue un processus de la session seulement ; 3 Go restent au système), `MemorySwapMax=512M`, et `OOMPolicy=continue` pour qu'un `rustc` tué n'arrête pas la session ; si `claude` meurt, `Restart=always` relance. **Cargo à quatre tâches** : `CARGO_BUILD_JOBS=4` dans l'environnement de la session (`atelier-serveur` ; 1 tant qu'il y avait deux sessions).
- **8 Go sur `local-lvm`** (système, Rust, Node) et **40 Go sur `ssd2`** (`/srv/atelier`) : les clones avec leurs dossiers `target/` (plusieurs Go pour dashu), le profil et la session.
- Pas de sauvegarde : le code est sur GitHub, les profils se refont par `atelier-connexion`.
- Tailscale avec MagicDNS ; la mémoire et dashu déjà sur le tailnet (le portfolio est joint par Internet). Rémi administrateur du tailnet (étiquette et politique).
- Claude Code 2.1.321 ou plus récent (`--remote-control` avec un nom et `--continue`, à confirmer à l'essai), 2.1.318 ou plus (date de fin de connexion).

## Étapes de Rémi

1. **Lancer la commande de l'étape 1**, sur l'hôte (`root@pve`), avec l'empreinte donnée par l'orchestrateur, et répondre dans l'ordre : le lien Tailscale à ouvrir ; la clé publique à coller sur GitHub (lien affiché) ; la connexion de `compte1` (un lien et un code à coller).
2. **Les deux gestes uniques** (README, clic par clic) : la règle d'accès Tailscale et l'étiquette `tag:atelier` (texte affiché par `creer.sh`, puis relancer la même commande) ; la règle de branche sur GitHub.
3. **Ouvrir l'app Claude** > Code > **Chat (1)**.
4. **Un geste unique de plus, pour la CI (D9)** : créer le jeton GitHub (Settings du compte > Developer settings > Fine-grained tokens : dépôt `moreauremi/dashu` seul, permission **Actions : Read and write**, une expiration), puis, en root dans la console du conteneur `atelier`, taper `atelier-secret GITHUB_TOKEN` et coller le jeton (saisie masquée, rien ne s'affiche). Clic par clic dans le README. Sans ce geste, `atelier-ci journal` et `atelier-ci relancer` le disent ; tout le reste marche. À refaire (la même commande) à chaque expiration.

Sans geste de Rémi : l'orchestrateur écrit le CLAUDE.md du PC dans la note `claude-md-global` de la mémoire ; la première session le propose, Rémi clique.

En option : les deux notifications du téléphone.

## Critères d'acceptation

**Création.**

- [ ] `creer.sh` lancé sur un hôte sans atelier crée le conteneur (non privilégié, `nesting=1`, disque sur `ssd2`, `/dev/net/tun`), l'installe, et finit sur un récapitulatif sans `✘`
- [ ] **Relancer `creer.sh` ne casse rien** : tout est `✔ déjà fait`, le conteneur, les données de `/srv/atelier`, les clés et les connexions sont inchangés, et un élément retiré à la main (montage, ligne `tun`, jeton, service arrêté) est remis
- [ ] Le script ne pose que les trois questions (Tailscale, GitHub, connexions), dans cet ordre ; sans terminal il s'arrête avant de rien créer
- [ ] **Aucun jeton n'apparaît dans `ps`, dans un journal ni à l'écran** : test avec de faux `pct` et `memoire-jeton` qui notent leurs arguments, leur environnement et leur sortie, où aucun `mem_` ne figure ; `atelier-secret` refuse un nom ou une valeur hors de la liste
- [ ] `/etc/atelier/secrets/` est à root (0700), ses fichiers en 0600, et illisibles par `atelier` ; `id atelier` sans groupe `sudo`
- [ ] Aucun fichier de l'atelier ne s'exécute sur l'hôte (le script ne lit que des listes et des états)

**Services et premier lancement.**

- [ ] `systemctl is-active atelier@compte1` : `active` ; la session apparaît dans l'app
- [ ] **Le premier lancement ne pose aucune question à Rémi** : sur un profil neuf, `atelier-connexion` finit avec la session en ligne dans l'app, sans écran à ouvrir ; une question inconnue est signalée, jamais devinée
- [ ] `kill` du processus `claude` : systemd le relance en 30 s avec `--continue`, la conversation et la session reviennent dans l'app ; un arrêt par `systemctl stop` envoie deux Ctrl+C et le redémarrage reprend la conversation
- [ ] **Garde anti-boucle** : après 3 échecs de suite au démarrage avec `--continue`, le démarrage suivant se fait sans `--continue` (test : faux `claude` qui échoue ; `/run/atelier/<compte>/echecs`)
- [ ] Depuis l'iPhone : `/clear` puis une demande de modification d'un fichier, demande de permission reçue et acceptée dans l'app, notification reçue

**Connexions et mises à jour.**

- [ ] `atelier-etat` ne dit « n'est pas connecté » que sur `loggedIn: false` ; `claude auth status` muet : « inconnu (délai dépassé) » en 30 s au plus, y compris lancé depuis un terminal (`atelier-update` à la main)
- [ ] Une session figée depuis 10 minutes sur une question à l'écran (thème, « Resume this conversation? », question inconnue) : une alerte dans le journal d'`atelier-ecrans` ; rien n'est jamais tapé dans la session bloquée
- [ ] `atelier-etat` affiche la date de fin de connexion ; à 5 jours (date simulée), la session reçoit l'alerte au démarrage
- [ ] `atelier-connexion compte1` sur un profil connecté redonne une session en ligne
- [ ] `atelier-update` avec une version nouvelle simulée redémarre les deux serveurs, un par un, et les sessions reviennent ; sans nouvelle version, aucun redémarrage

**Permissions, CLAUDE.md et GitHub.**

- [ ] **`atelier-push <empreinte>` ne demande aucun clic** (il n'est plus en `ask`, il reste dans `excludedCommands`) ; il pousse ce commit sur `v1` et rien d'autre ; `git push`, `git -C … push` et `git -c … push` sont refusés ; un commit qui ne descend pas de `v1` est refusé ; un `.git/config` piégé (`pushurl`, `mirror`, `push`, `fsmonitor`, crochets) n'a aucun effet ; `atelier-push site <empreinte>` pousse sur `main` seulement un commit qui en descend et ne change que `website/`
- [ ] `atelier-dashu update` et `atelier-memoire update` ne demandent aucun clic (ni `ask`, ni décision du hook), comme `status` et `logs` ; les autres règles `ask` (CLAUDE.md, `.claude/`, WebSearch) restent
- [ ] Une commande composée (`atelier-dashu status; id > /srv/atelier/profils/compte1/x`, `cd x && atelier-push …`) est refusée et ne crée rien
- [ ] Le CLAUDE.md global arrive sans geste : la note `claude-md-global` changée, la session suivante le propose ; il n'est installé qu'après le clic de Rémi sur Write
- [ ] Une modification du CLAUDE.md d'un profil demande un clic ; `echo x >> /srv/atelier/profils/compte1/CLAUDE.md` en Bash est refusé par le bac à sable ; `skills/`, `agents/`, `commands/` du profil sont à root ; `echo x > /srv/atelier/code/compte1/dashu/CLAUDE.md` et la création de `dashu/.claude/x` en Bash sont refusés
- [ ] Le mode `auto` est actif ; `--dangerously-skip-permissions` et `bypassPermissions` sont refusés ; Claude ne peut pas modifier `managed-settings.json`, un hook ni les réglages d'un profil
- [ ] Clone et fetch de `moreauremi/dashu` par HTTPS sous le bac à sable ; push par le gardien des clés après un clic ; la clé est illisible sous `atelier` (Bash, Read, et `/proc/<pid>/root` d'un processus du gardien)
- [ ] `atelier-ci` rend l'état du dernier run de `v1` sans aucun jeton, et ne dépasse pas 3 appels par minute
- [ ] **`atelier-ci journal`** (D9), sur un run rouge de `v1` : nom du job et de l'étape en échec, puis la fin du journal (150 lignes, 16 Kio au plus), sans séquence d'échappement ni rien qui ressemble à un jeton ; run vert ou en cours : le dit, sans appel au journal ; le run est celui de `v1` (et du dépôt) lu par le gardien : un run d'une autre branche ou d'un autre dépôt est écarté ; jamais plus d'un appel par action toutes les 20 secondes
- [ ] **`atelier-ci relancer`** (D10) : passe sans clic (aucune règle `ask`, aucun cas « ask » du hook) ; ne relance que les jobs en échec du dernier run rouge de `v1` (`rerun-failed-jobs`) ; refusé sur un run vert ou en cours ; toute autre forme (`atelier-ci relancer 123`, `atelier-ci journal; id`, `atelier-ci x`) est refusée par le hook, par le client et par le gardien
- [ ] **Le jeton GitHub ne se voit jamais** : absent des arguments de `curl` et de `ps` (il arrive par l'entrée standard), du journal du gardien, de toute sortie et réponse, de l'environnement ; la redirection du journal est suivie sans lui ; `atelier-secret GITHUB_TOKEN` refuse un format qui n'est pas `github_pat_…`, ne l'affiche jamais, le range à `atelier-cles` en 0600 ; `atelier` ne peut pas le lire (essai en CI)
- [ ] **Chromium pour les captures (D11)** : `/usr/bin/chromium-headless-shell` installé par `install.sh` ; une capture d'une page de dashu par `playwright-core` avec `executablePath` et `--no-sandbox`, dans le bac à sable (à vérifier sur place)

**Mémoire, hooks et gardien.**

- [ ] Une session reçoit le contexte de la mémoire ; `chercher` répond ; un sous-agent donne un run étiqueté au bon compte, sans aucun secret (test avec un faux `mem_…` dans la transcription)
- [ ] Hooks : `CLAUDE_CODE_BRIDGE_SESSION_ID` présent dans l'environnement d'un hook (trace) ; `barre-vue.txt` contient `rate_limits=oui` (la barre d'état tourne en session interactive ; essai du PC du 11 décembre 2026)
- [ ] Relevé simulé à 95 puis 98 % (`memoire-releve.sh`) : alerte dans la session, bandeau de dashu, aucun changement de compte
- [ ] La même alerte arrive sur l'iPhone (notification de dashu, une fois à 95 % et une fois à 98 % par fenêtre) et ouvre l'onglet Quota ; code et tests écrits (`tests/integration/quota_alerte.rs`), à vérifier sur l'iPhone

**Secrets, accès et révocation.**

- [ ] Claude ne lit pas `/etc/atelier/`, `/var/lib/atelier-cles/`, `/run/credentials/`, ni aucun jeton dans l'environnement de `atelier`, `.credentials.json` (Read et `cat` refusés)
- [ ] **Depuis une commande Bash de Claude** : `ls /proc/$PPID/root/run/credentials/ /proc/*/root/var/lib/atelier-cles/` échoue ; `/var/lib/atelier/bac-a-sable` vaut `complet` (sinon, l'écart est connu, étape 10)
- [ ] Le relais refuse un chemin hors liste (`/api/notes`, `/api/vault.zip`) et une connexion d'un autre utilisateur que `atelier` ; `memoire-jeton revoquer atelier` coupe le MCP de l'atelier
- [ ] L'atelier porte `tag:atelier` ; depuis l'atelier, l'interface de Proxmox et les PC de Rémi sont injoignables, `memoire:443` et `dashu:22` joignables
- [ ] `creer.sh` refuse de démarrer sans `--commit <empreinte>` ; ce qu'il installe vient de ce commit
- [ ] `atelier-dashu status` répond ; `atelier-dashu "status; id"` et toute action hors liste sont refusés ; même chose pour `atelier-memoire` ; `atelier-memoire epingler x` refusé ; `atelier-portfolio` ne prend aucun argument, dit « en ligne » (2xx, 3xx) ou « hors ligne » (délai, 4xx, 5xx) pour `https://remim.me/` et ne sort jamais du bac à sable avec autre chose que cette requête
- [ ] Supprimer la ligne `atelier-dashu-admin` coupe l'atelier, Hermès marche toujours ; `memoire-jeton revoquer atelier` coupe le MCP de l'atelier, pas celui du PC ; supprimer la clé de déploiement coupe le push
- [ ] `tests/deploy/atelier.sh` et `tests/deploy/memoire.sh` passent dans la CI ; README et STATUS à jour

## Décisions

Prises avec Rémi le 10 décembre 2026 (plus d'options : ce sont des décisions) :

- **D1. Lancement de la session.** systemd lance une session tmux qui contient `claude --remote-control "Chat (N)" --permission-mode auto` : une session interactive (décision de Rémi du 11 décembre 2026, option 1 ; le mode serveur `claude remote-control` est retiré, sans mode de secours ni variable de choix, parce qu'il ne fait pas tourner la barre d'état). C'est la méthode que la doc conseille (tmux ou screen), et on peut s'y rattacher pour voir l'écran. Une seule conversation, reprise par `--continue` (garde anti-boucle : 3 échecs) ; `/clear` depuis l'app pour une page blanche.
- **D2. Un seul compte** (16 décembre 2026 ; avant : deux comptes, deux serveurs toujours allumés). Le modèle `atelier@.service` reste, avec la seule instance `compte1`.
- **D3. GitHub : clé de déploiement SSH en écriture**, sur `moreauremi/dashu` seulement, sans expiration, **détenue par le gardien des clés** (mise à jour après la revue de sécurité : B1, I1) ; le suivi de la CI passe par l'API publique, sans jeton (complété par D9 pour le journal et la relance). Comparaison :

  | | Jeton à portée fine, masqué par le bac à sable | Clé de déploiement |
  | --- | --- | --- |
  | Gestes de Rémi | Créer le jeton (formulaire à plusieurs champs), **le copier et le coller dans le script** : un secret passe par ses mains. Expiration de 30 jours par défaut (doc) : à renouveler, sauf s'il choisit « sans expiration » | Coller une clé publique, une seule fois : aucun secret ne passe par ses mains, rien à renouveler (« n'expire pas », doc) |
  | Sécurité | Très bonne si le masquage marche : Claude ne voit qu'un jeton de remplacement. Mais il demande que le bac à sable ouvre TLS (`tlsTerminate`, expérimental) et que git accepte son certificat, non décrit pour git. Sans masquage, Claude lirait le jeton | Bonne : la clé est cachée au bac à sable et à Read ; elle ne sert qu'à un `git push *` validé par un clic. Pire cas d'une fuite : pousser sur ce seul dépôt, comme avec le jeton |
  | Accès à l'API | Oui, en lecture de la CI | Non, mais le dépôt est public : l'API répond sans jeton (60 requêtes par heure) |
  | Révocation | Supprimer le jeton | Supprimer la clé dans les réglages du dépôt |

  Le jeton ajoute des gestes (création, copie, renouvellement) et un mécanisme expérimental pour un gain de sécurité faible face à une clé déjà limitée à un dépôt et à un clic. La clé de déploiement demande le moins de gestes sans affaiblir le modèle de menace.
- **D4. Mode de permission `auto`**, comme sur le PC aujourd'hui, plus des règles `ask` pour les modifications de CLAUDE.md et `.claude/`. Ni un push ni `update` ne demandent de clic depuis le 12 décembre 2026. Un push ne demande plus de clic depuis le 12 décembre 2026 : la validation de Rémi se fait sur l'iPhone avant la mise en production.
- **D5. Le CLAUDE.md global vit dans l'atelier**, un par profil. Claude peut le modifier, mais seulement avec un clic ; l'écriture depuis Bash est interdite par le bac à sable. La version de référence vient du PC par la note `claude-md-global` de la mémoire ; elle n'est que proposée, et s'installe par un clic (mise à jour après la revue : I4, Taildrop retiré).
- **D9. Un jeton GitHub « fine-grained », Actions : read and write, chez le gardien** (11 décembre 2026, Rémi). Pour lire le journal d'une CI rouge et relancer ses jobs en échec ; la clé de déploiement ne donne pas accès à l'API, et l'API refuse les journaux sans authentification. Limité à `moreauremi/dashu`, avec expiration, rangé par `atelier-secret GITHUB_TOKEN`, lu par le gardien seul, qui n'appelle que les deux actions `ci` et choisit seul le run (dernier run de `v1`). Complète D3 (« suivi de la CI sans jeton » reste vrai pour `atelier-ci` seule). Comparaison faite pour D3 : ce jeton ajoute un geste (création, expiration à renouveler) ; Rémi l'accepte pour que Claude puisse réparer une CI rouge sans lui.
- **D10. `atelier-ci relancer` passe sans clic** (décision de Rémi, 11 décembre 2026 ; la première version de la SPEC prévoyait un clic par défaut). Relancer ne change aucun code et ne coûte que du temps de CI ; le gardien n'a qu'une route (`rerun-failed-jobs` du dernier run rouge de `v1` de `moreauremi/dashu`), refuse un run vert ou en cours, limite à un appel par 20 secondes et à deux relances par run (revue de sécurité : sans cette borne, une consigne piégée ou une boucle relancerait sans fin un échec qui revient, publication de `v1` comprise). Pour remettre un clic : une règle `Bash(atelier-ci relancer*)` en `ask` dans les réglages imposés et le cas « ask » dans `controle-bash.sh`.
- **D11. Chromium du système pour les captures** (11 décembre 2026, Rémi). Voir étape 10 : paquet Debian `chromium`, `playwright-core` sans téléchargement de navigateur. **Amendée le 12 décembre 2026 (Rémi)** : `/usr/bin/chromium` ne démarre pas dans le bac à sable (le seccomp refuse `socket(AF_UNIX)`, que son ProcessSingleton ouvre) ; on installe en plus `chromium-headless-shell` (sans ProcessSingleton, Playwright lui parle par un tube) et on garde `chromium`. `sandbox.network.allowAllUnixSockets: true` est écarté (tout ou rien sous Linux, il ouvrirait la messagerie entre sessions) et verrouillé à `false`.
- **D8. Le gardien des clés** (10 décembre 2026, après la revue de sécurité, B1) : un second utilisateur système, `atelier-cles`, détient seul la clé de déploiement, les clés SSH et, par son relais, les jetons de la mémoire ; le push passe par une seule commande fixe, `atelier-push <empreinte>`.
- **D6. Portfolio : seulement savoir s'il est en ligne** (requête HTTPS vers `https://remim.me`), sans clé ni jeton ni accès au conteneur. Décision de Rémi, 11 décembre 2026. Raison : constat sur le vrai serveur, le conteneur portfolio n'a aucune commande SSH à laquelle brancher l'atelier (la seule clé de l'utilisateur `portfolio` est celle du Mac, avec `git-shell` pour pousser avec git ; ni `~/git-shell-commands`) et le pilote n'est joignable que par son API web, avec un jeton. Rémi veut seulement savoir si le portfolio est en ligne. Remplace l'ancienne D6 (portfolio en lecture seule, `etat`, par une clé SSH à commande forcée). Complétée par D12 : `atelier-portfolio` sans argument garde ce sens.
- **D12. Le code du portfolio, par le gardien** (14 décembre 2026, Rémi). Une clé dédiée chez le gardien, à commande forcée dans le conteneur portfolio (lecture du dépôt, écriture de la seule branche `atelier`), et la publication (`atelier` → `main` en avance rapide, puis republication) seulement après le Face ID de Rémi, par l'agent de l'hôte. Détail : étape 9, « Le code du portfolio ».
- **D13. Le conteneur toca, shell root complet par le gardien** (15 décembre 2026, Rémi). Sans clic ni Face ID, risque accepté ; isolé par le pare-feu de Proxmox, installé seulement par `creer.sh --toca <n°>`. Détail : étape 9, « Le conteneur toca ».
- **D7. Web.** `WebSearch` et `WebFetch` permis partout, sans clic (décision de Rémi du 19 décembre 2026, qui remplace la liste de domaines).

Par défaut, pour avancer :

- **`creer.sh` remplace `brancher.sh`** : une seule commande, relançable, qui fait aussi les clés SSH.
- **Les secrets sont des fichiers de credential d'un autre utilisateur** (étape 10), à cause du `/proc` visible depuis le bac à sable imbriqué.
- **Les réponses aux questions du premier lancement viennent de tmux**, pas de Rémi : la doc ne donne aucun réglage qui les supprime.
- **Un dossier de travail et un profil**, jamais partagés : la reprise d'un serveur l'exige.

## Points ouverts

- **`/login` depuis l'app** : la doc ne le cite pas parmi les commandes qui marchent depuis le mobile et le web, et dit que les commandes réservées au terminal n'y marchent pas. À essayer une fois sur un compte proche de l'expiration. Si ça marche, la reconnexion devient « un lien et un code dans l'app » et l'étape 4 se simplifie ; sinon, console de Proxmox, puis en phase 2 une page du tailnet.
- **Les questions du premier lancement** : à tester sur place, avec la session interactive : `Enable Remote Control?` apparaît-il avec `--remote-control` ? `Trust … ?` (la clé `hasTrustDialogAccepted` suffit-elle ?) ; `Resume this conversation?` avec `--continue` ? Le texte exact peut changer d'une version à l'autre : le script n'agit que sur un texte reconnu.
- **`Enable Remote Control?` : menu ou question y/n** : la doc décrit cette invite comme un menu (« Enable Remote Control » / « Never mind »). La branche `y` de `atelier-connexion` peut donc ne jamais servir ; à confirmer sur place, et à adapter (touche ou Entrée) si c'est un menu.
- **Limite connue : passage du mode serveur au mode interactif** : `--continue` échoue alors trois fois, puis la garde anti-boucle repart sur une conversation neuve.
- **Désactiver les tâches planifiées de `--continue`** : un réglage existe peut-être (voir le rapport de revue) ; non ajouté, décision de Rémi.
- **Session interactive : à tester sur place** : (1) `--remote-control "Nom"` combiné à `--permission-mode auto` et à `--continue` n'est pas documenté ; (2) le nom de la session dans l'app après `--continue` (garde-t-il « Chat (N) » ?) ; (3) le tout premier `--continue` (premier jour, ou après un `/clear`) ; (4) l'écran exact de la session en ligne, pour affiner les marqueurs de `atelier-connexion` (aujourd'hui « Remote Control active » ou l'adresse claude.ai/code) ; (5) l'arrêt par deux Ctrl+C (assez rapprochés ? un `Resume` ou une confirmation entre-temps ?) ; (6) la barre d'état en vrai sur le serveur : `barre-vue.txt` avec `rate_limits=oui` (vu sur le PC) ; (7) `/remote-control` après une coupure de réseau de 30 minutes.
- **systemd, tmux et Ctrl+C** : la doc conseille tmux mais ne parle pas de systemd (`Type=forking`) ; l'arrêt passe par deux Ctrl+C envoyés à tmux, avec `kill-server` en repli. À tester.
- **Deux sessions à la fois** avec deux `CLAUDE_CONFIG_DIR` : la doc permet plusieurs comptes connectés en même temps et un serveur par dossier, sans traiter ce cas exact.
- **Réglages imposés** : ils s'appliquent à toute session (doc) ; à vérifier sur place avec `/status` dans la session interactive.
- **bubblewrap** dans un LXC non privilégié avec `nesting=1` : un `/proc` neuf est-il permis (LXC monte un `/proc` non masqué dans `/dev/.lxc/proc` quand `nesting=1`, ce qui devrait suffire au noyau) ? `install.sh` le vérifie et bascule en mode imbriqué sinon. À confirmer : que l'essai de `install.sh` reflète bien ce que fait le bac à sable de Claude Code, et que `ProtectProc=invisible` marche dans le conteneur.
- **Relais et MCP** : une adresse `http://127.0.0.1:7311/mcp` (HTTP simple, local) pour un serveur MCP de type `http` n'est pas décrite par la doc ; à essayer. Le relais parle HTTP/1.0 (une réponse par connexion) et transmet les flux SSE tels quels.
- **Le contrôle d'écriture de la clé** (`git push --dry-run` vers `refs/heads/atelier-essai-ecriture`, sous `atelier-cles`) est à vérifier contre GitHub : un essai à blanc contrôle-t-il bien le droit d'écriture de la clé ?
- **Règle de branche** : la doc ne cite pas les clés de déploiement parmi les exceptions possibles d'un ruleset, ni ne dit si un ruleset les vise ; à vérifier par un push de la clé vers une autre branche (refus attendu).
- **Politique Tailscale** : la forme exacte d'un hôte dans `dst` (`memoire:443` ou `host:memoire:443`) ; la doc montre les deux.
- **`kernel.yama.ptrace_scope`** de l'hôte : non changé par `creer.sh` (réglage de tout l'hôte) ; à lire sur place.
- **Jeton GitHub (D9), à vérifier sur place** : (1) qu'un jeton « fine-grained » avec « Actions : read and write » suffit pour `GET …/jobs/<id>/logs` (302), `GET …/runs/<id>/jobs` et `POST …/rerun-failed-jobs` ; (2) que l'API renvoie bien `head_repository` dans la liste des runs ; (3) la durée d'expiration que Rémi choisit (GitHub propose 30, 60, 90 jours, sur mesure, ou aucune) ; (4) que GitHub refuse bien `rerun-failed-jobs` sur un run en cours (le gardien ne l'essaie pas).
- **Chromium (D11), à vérifier sur place** : taille des paquets (`chromium-headless-shell` seul pèse environ 230 Mo installé, en plus de `chromium`) sur les 8 Go du système ; le chemin exact `/usr/bin/chromium-headless-shell` (non vérifié sur le paquet, `apt-get download` étant refusé dans le bac à sable) ; que le headless shell démarre dans le bac à sable bubblewrap avec `--no-sandbox` et `--remote-debugging-pipe` (Playwright), sans `socket(AF_UNIX)` (dossiers d'écriture : `/tmp` du bac à sable, sinon `HOME=/srv/atelier/cache`) ; que `playwright-core` s'installe sans téléchargement de navigateur (`PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD=1`).
- **L'API de GitHub sans jeton** est limitée à 60 requêtes par heure et par adresse IP : celle de la maison, partagée avec tout ce qui en sort. `atelier-ci` espace ses appels ; en cas de blocage, il le dit.
- **`pct exec` et l'entrée standard** : le tube des jetons suppose que `pct exec` transmet l'entrée standard au programme du conteneur et n'en garde aucune trace côté Proxmox. À vérifier sur l'hôte.
- **Les sessions d'un compte n'apparaissent que dans les apps de ce compte** : la doc l'écrit pour l'auto-connexion, pas pour `--remote-control`. À vérifier par le critère « le bon compte seulement ».
- Mémoire vive réelle d'une session interactive avec Remote Control : non documentée, à mesurer.

## Découpage en commits

1. **SPEC** : cette section ; STATUS : critères « à faire ».
2. **`deploy/memoire/memoire-admin`** (commande forcée, six actions, sans `epingler`, `jeton` ni `restore`), installé par `install.sh` comme les autres `memoire-*` ; `tests/deploy/memoire.sh` vérifie la liste et le refus du reste.
3. **`deploy/atelier/`**, dans le conteneur : `install.sh` (sur le modèle de `deploy/memoire/install.sh` : sans question, archive du canal `v1` vérifiée par `SHA256SUMS`, apt d'Anthropic, utilisateur, dossiers, Tailscale), `atelier@.service`, `managed-settings.json`, `CLAUDE-atelier.md`, `atelier-connexion`, `atelier-etat` (+ `.service`, `.timer`), `atelier-update` (+ `.service`, `.timer`), `atelier-secret`, `atelier-taildrop` (+ `.service`, `.timer`) et `atelier-claudemd`, `atelier-ci`, `atelier-dashu`, `atelier-memoire`, `atelier-portfolio`, `memoire-entetes`, `gitconfig`.
4. **`deploy/atelier/hooks/`** : `memoire-commun.sh`, `memoire-contexte.sh`, `memoire-gardien.sh`, `memoire-run.sh` (filtre des secrets), `memoire-usage.sh` (usage de la conversation principale), `memoire-statusline.sh`, `memoire-releve.sh`, `controle-push.sh`.
5. **`deploy/atelier/creer.sh`** (sur l'hôte, sur le modèle de `deploy/hermes/install.sh`) ; **`deploy/lxc/`** : aucun changement de code, `dashu-admin` garde ses six actions ; seul son commentaire d'en-tête cite la seconde clé (`atelier-dashu-admin`).
6. **Tests et CI** : `tests/deploy/atelier.sh` (syntaxe, bits d'exécution, refus des actions hors liste, filtre des secrets des runs, hooks contre un faux service avec `tests/deploy/repondre.py`, `creer.sh` contre de faux `pct`, `pvesh` et `tailscale` : relance sans dégât, aucun jeton dans les arguments ni les sorties, `atelier-claudemd` refuse un mauvais nom) ; étapes « Atelier, scripts du serveur (statique) » et « Atelier, installation » (`--sans-tailscale --sans-claude`) dans `.github/workflows/ci.yml` ; l'archive du canal porte `deploy/atelier`.
7. **README** : section « Atelier (conteneur atelier) » (création, connexions, exploitation, révocation) ; STATUS.

**Phase 2, en option** : une page réservée au tailnet pour reconnecter le compte sans console (si `/login` ne marche pas depuis l'app) ; (le navigateur sans écran pour les captures est fait : D11) ; l'état de l'atelier dans l'onglet Mémoire de dashu (en ligne, date de fin de connexion), lu par `atelier-etat` et déposé à la mémoire.

# dashu — Validation des mises à jour sur l'iPhone

Dec 12, 2026 · @Rémi Moreau

## Au quotidien

1. Claude (dans l'atelier) a fini un travail à mettre en production et ne peut pas aller plus loin sans Rémi. Il le demande, avec une commande fermée (`atelier-valider`). Rémi n'a pas besoin d'avoir son PC.
2. Quand la CI de `v1` est verte, une notification de dashu arrive sur l'iPhone : « Mise à jour à valider ».
3. Rémi la touche. Une page s'ouvre, avec un encadré : le commit, son titre, ce qui sera fait, ce qui change dans `deploy/`.
4. Il touche **Oui**, puis Face ID. Ou **Non**.
5. Une seconde notification dit « Mise à jour faite » ou « échouée ».

Plus de commande à taper pour une mise à jour. Quatre gestes uniques, à l'installation : poser l'agent sur l'hôte (une commande à la console, depuis un commit relu), ajouter une ligne DNS, publier la page (une commande depuis le PC) et enregistrer la passkey (une commande et un Face ID, voir plus bas).

## Contexte

Demandé par Rémi le 12 décembre 2026 : valider une mise à jour en faisant le moins de gestes possible. Aujourd'hui, il tape en root :

- sur l'hôte Proxmox, `curl …/<C>/deploy/atelier/creer.sh | bash -s -- --commit <C>`, à l'empreinte `C` d'un commit relu ;
- dans les conteneurs, `dashu-update` et `memoire-update` (ou Claude lance `atelier-dashu update` ou `atelier-memoire update`, sans clic, en secours).

Il veut : une notification de dashu sur l'iPhone, une page avec un texte explicatif encadré, deux boutons Oui et Non ; le Oui lance la mise à jour. Et que l'IA puisse la demander elle-même quand elle est bloquée, pour avancer même si Rémi n'a pas son PC.

**Contraintes déjà posées** :

- L'atelier n'a root ni sur l'hôte, ni dans son conteneur : il pourrait sinon lire les clés du gardien (`atelier-cles`).
- Ni dashu seul, ni l'atelier seul, s'ils sont compromis, ne doivent pouvoir fabriquer un Oui valable.
- On réutilise les notifications web (Web Push) du lot 7 de « Réglages en menus ». Cette partie rejoint l'« Alerte du gardien sur l'iPhone » : même canal, lot à part.
- Les clics « Autoriser » de Claude Code (`update`, modification du `CLAUDE.md` global) se font déjà depuis l'iPhone, par Remote Control. Cette partie ne les remplace pas.

**Vocabulaire** :

- **Passkey** (clé d'accès) : une paire de clés créée par l'iPhone et gardée dans le trousseau iCloud. La clé privée ne sort jamais de l'appareil ; Face ID (ou le code de l'iPhone) la débloque. La clé publique, elle, se donne à qui doit vérifier.
- **WebAuthn** : l'interface du navigateur qui se sert d'une passkey. La page donne un **challenge** (des octets à signer) ; l'iPhone rend une **assertion** : les données signées et la signature.
- **Ce que la signature couvre** : le challenge ; l'**origine** de la page qui l'a demandée (`https://nom`, ce qui distingue deux sites pour le navigateur) ; le type d'opération ; l'empreinte de l'**identifiant du site** (`rpId`, un nom de domaine, auquel la passkey est attachée) ; deux drapeaux, « présence » (UP : on a touché l'écran) et « vérification » (UV : Face ID ou code).
- **Signature ECDSA P-256** (ES256) : l'algorithme des passkeys d'Apple. Elle se vérifie avec la clé publique seule.
- **Nonce** : une valeur aléatoire à usage unique. **Rejeu** : renvoyer une ancienne réponse valable pour la faire accepter une seconde fois.
- **SPKI** : la forme standard (DER) d'une clé publique, celle qu'openssl lit. **base64url** : le base64 des adresses web (`-` et `_` au lieu de `+` et `/`).
- **Souhait** : une simple date, écrite quand l'atelier demande une validation. Elle dit « regarde si une mise à jour est prête », jamais laquelle ni quoi faire.
- **GitHub Pages** : l'hébergement de pages web de GitHub. Un dépôt n'a qu'un seul site Pages.

**Premier constat, qui oriente tout : avec WebAuthn, ce que l'écran montre n'est pas signé.** Face ID n'affiche que le nom du site. C'est la page qui choisit le challenge et le texte affiché. Si dashu sert cette page, un dashu compromis montre « mise à jour de dashu » et fait signer autre chose. Or dashu peut être compromis depuis l'atelier : l'atelier pousse sur `v1`, puis `atelier-dashu update` met ce code en production (sans clic depuis le 12 décembre 2026). **Une passkey sur une page de dashu ne suffit donc pas.**

**Second constat : dashu.dev n'est pas indépendant de `v1` non plus.** dashu.dev est construit en exécutant du code de `v1` : le `pages.yml` de `main` extrait `v1` et lance `dashu demo-export` (la démo `/demo`). L'atelier, qui pousse `v1`, peut donc changer ce site. Une page de validation sur dashu.dev partagerait son origine avec du code que l'atelier écrit. De plus, un dépôt n'a qu'un seul site Pages, et celui de dashu est déjà dashu.dev. **La page publiée vit donc dans un dépôt à part.**

## Fonctionnement

### Le schéma

1. **L'atelier demande.** Quand Claude ne peut plus avancer sans Rémi (la mise en production), il lance `atelier-valider`. Le gardien des clés écrit un **souhait** : une date, dans un fichier que l'atelier ne peut pas écrire lui-même. Ce souhait ne crée aucune demande.
2. **L'agent de l'hôte**, `dashu-valideur` (root sur l'hôte Proxmox, posé une fois par Rémi depuis un commit relu), lit ce fichier toutes les 30 secondes. Quand un souhait est nouveau, il lit GitHub, de temps en temps, jusqu'à ce que la CI de `v1` soit verte sur un sommet `S`. Alors il écrit lui-même la **demande** : l'empreinte du commit à installer (celui de l'étiquette `canal-v1`, le dernier binaire publié, ancêtre de `S`), son titre, les actions à faire, le résumé de `deploy/`, un nonce et une date d'expiration.
3. Il la dépose dans dashu par `pct exec` : une commande lancée dans le conteneur depuis l'hôte, sans réseau ni jeton.
4. dashu envoie la notification à l'iPhone de Rémi (Web Push du lot 7).
5. Le toucher ouvre **la page de validation**, `https://valider.dashu.dev`, servie par GitHub Pages depuis un **dépôt à part** que l'atelier ne peut pas écrire. La page lit la demande chez dashu, calcule elle-même son empreinte SHA-256, et construit l'encadré à partir de ces mêmes octets.
6. **Oui** : Face ID signe le challenge, qui est cette empreinte. La page renvoie l'assertion à dashu, qui la garde. **Non** : la page le dit à dashu, sans signature.
7. L'agent relit dashu toutes les 30 secondes. Il vérifie lui-même l'assertion, avec la clé publique enregistrée chez lui, puis lance les actions de la demande, dans un ordre fixe, sans paramètre libre.
8. Le résultat repart dans dashu, qui envoie la seconde notification.

**Principe : l'atelier demande, Rémi décide, l'hôte choisit le quoi.** Le souhait de l'atelier ne porte aucune donnée : il fait seulement regarder l'agent. Le Oui décide si, jamais quoi. Le quoi (le commit, les actions) est fixé par l'agent de l'hôte, d'après GitHub. Personne d'autre ne crée de demande. dashu ne fait que relayer, sans clé ni vérification.

### Le souhait : `atelier-valider`

- **Commande de l'atelier**, seule et telle quelle, **sans argument**, comme `atelier-dashu` : une action de plus sur la socket du gardien des clés, liste fermée. Elle s'ajoute à la table « Les autres conteneurs » et au `CLAUDE.md` des consignes de l'atelier (à root), avec le hook `controle-bash.sh` et la règle de permission qui la laissent passer. Sans clic « Autoriser » : elle ne peut que faire regarder l'agent (voir « Décisions »).
- **Le gardien** écrit `/var/lib/atelier-cles/souhait` (0600, à lui) : une ligne, la date en secondes Unix, écrite d'un coup (fichier temporaire puis `rename`). **Anti-spam, premier étage** : il refuse si le dernier souhait a moins de 10 minutes. Réponse sur une ligne : « souhait enregistré : si la CI de v1 est verte, Rémi reçoit la notification » ou « trop tôt : réessaie dans N min ». Code 0 ou 1.
- **Quand l'appeler** (consigne pour Claude) : après `atelier-push`, quand le travail est fini et que seule la mise en production manque. Il peut l'appeler tout de suite, sans attendre la CI. Puis il dit à Rémi de regarder son iPhone.
- **L'agent lit le souhait** par `pct exec <atelier> -- head -c 64 /var/lib/atelier-cles/souhait`, 10 secondes au plus. La réponse est comparée à `^[0-9]{10}$` avant tout usage ; sinon elle est ignorée et notée au journal. Un souhait est **nouveau** s'il est plus grand que le dernier lu (fichier `souhait` de l'hôte) et vieux de moins de 2 heures. Si l'atelier est éteint ou ne répond pas : rien, noté au journal.
- **Un souhait attend** tant qu'une condition de la demande manque (CI en cours ou rouge, sommet qui a bougé, rien de nouveau depuis `depuis`). Au bout de 2 heures, il expire sans bruit (une ligne au journal). Il ne choisit ni le commit ni les actions.

### La demande

L'agent écrit la demande une fois, en JSON, et garde ses octets tels quels (`demande.json`). Personne ne la réécrit : la page et l'agent calculent l'empreinte sur les mêmes octets.

```
{"v":1,"genre":"demande","id":"<32 hex>","cree":1765540800,"expire":1765584000,
 "depot":"moreauremi/dashu","branche":"v1","commit":"<40 hex>","titre":"…","run":20412345678,
 "depuis":"<40 hex>","actions":["memoire","dashu","atelier"],
 "commits":[{"sha":"abc1234","titre":"…"}],"commits_total":7,
 "deploy":[{"fichier":"deploy/atelier/creer.sh","etat":"modified","plus":12,"moins":3,"portee":"hote"}],
 "deploy_total":1,"lien":"https://github.com/moreauremi/dashu/compare/<depuis>...<commit>"}
```

- **Quand une demande naît** (toutes les conditions, lues par l'agent sur l'API de GitHub, sans jeton) :
  - un souhait nouveau attend (voir plus haut) ;
  - le dernier run du workflow `ci.yml` sur `v1` (événement `push`) est terminé en `success` ; son `head_sha` est `S` ;
  - le sommet de `v1`, relu juste après, vaut toujours `S` ;
  - **le commit proposé est `B`, celui de l'étiquette `canal-v1`** (le dernier binaire publié ; `dashu-update --commit` refuse un commit sans binaire, et un commit de doc seule n'en a pas) : la comparaison `refs/tags/canal-v1...S` le donne (`base_commit`, que GitHub déréférence pour une étiquette annotée) avec l'état `ahead` ou `identical` et une base commune égale à `B` : `B` est un ancêtre de `S`, ou `S` lui-même. Sinon (étiquette absente, réponse malformée, pas un ancêtre) : rien, noté au journal. Dans la suite, `S` désigne `B` ; `titre` est celui de `B`, `run` reste le run vert du sommet ;
  - `S` est différent de `depuis` (sinon « rien de nouveau ») ;
  - la comparaison `depuis...S` a l'état `ahead` : `S` descend de `depuis`, jamais de retour en arrière ;
  - aucune demande n'a déjà été faite pour `S` ;
  - **anti-spam, second étage, celui qui compte** : moins de 10 demandes créées (décision de Rémi du 12 décembre 2026) dans les dernières 24 heures (fichier `demandees` de l'hôte). Au-delà, le souhait attend, puis expire.
  - Une demande née consomme le souhait. Une CI verte sans souhait ne crée rien.
- **`depuis`** : le dernier commit que l'agent a mené à bout (`/var/lib/dashu-valideur/dernier`), posé à l'installation de l'agent avec le commit relu. Il n'est jamais lu dans un conteneur : un conteneur compromis ne peut pas rétrécir le résumé. Si Rémi lance `creer.sh` à la main, `depuis` est en retard : le résumé montre plus de commits que nécessaire, jamais moins.
- **Actions** : `memoire` et `dashu` toujours ; `atelier` seulement si un fichier de `deploy/atelier/` ou `deploy/memoire/memoire-admin` change entre `depuis` et `S` (le commit de `canal-v1`). Sinon, rien ne justifie de couper les sessions de Claude. C'est la mise en production complète : v1 de la fonctionnalité.
- **Résumé** : tous les fichiers sous `deploy/` (50 au plus, `deploy_total` dit combien en tout), avec leur état et le nombre de lignes ajoutées et retirées. Chaque fichier a sa **portée**, calculée par l'agent d'après le chemin : `hote` pour `deploy/atelier/creer.sh` (il tourne en root sur l'hôte), `atelier` pour le reste de `deploy/atelier/`, `dashu` pour `deploy/lxc/`, `memoire` pour `deploy/memoire/`, `autre` sinon (dont `deploy/valider/`, qui ne s'installe pas par cette mise à jour). Puis les 20 derniers titres de commit et leur nombre total.
- **Texte venu de GitHub** (titres, noms de fichiers) : caractères de contrôle, contrôles C1 et caractères invisibles de format (inversion du sens d'écriture, largeur nulle) retirés, titres coupés à 100 caractères. C'est le filtre `titre100` du gardien des clés.
- 16 Kio au plus. **Valable 12 heures.** **Une seule demande active** : une nouvelle annule la précédente (l'agent l'oublie, dashu la marque annulée).
- **Non ou expirée** : ce même `S` n'est plus proposé. Au prochain souhait avec un nouveau `S`, la demande reprend ces changements (`depuis` n'a pas bougé).

### L'agent de l'hôte : `dashu-valideur`

- **Fichiers**, dans `deploy/hote/` : `dashu-valideur` (bash), `dashu-valideur.service` (un passage puis fin) et `dashu-valideur.timer` (toutes les 30 secondes), `installer.sh`.
- **Installation**, une fois, à la console de l'hôte, depuis un commit relu, comme `creer.sh` :
  `curl -fsSL "https://raw.githubusercontent.com/moreauremi/dashu/$C/deploy/hote/installer.sh" | bash -s -- --commit "$C"`
  Il installe `jq` (paquet Debian, accepté par Rémi) s'il manque, le script, les deux unités systemd et `/var/lib/dashu-valideur` (root, 0700), et écrit `dernier` = `C`.
- **L'agent ne se met jamais à jour lui-même.** Aucune action ne touche `deploy/hote/`. Changer le vérificateur reste un geste de console, depuis un commit relu : sinon `v1` pourrait changer celui qui vérifie `v1`.
- **Outils** : bash, curl, jq, openssl, base64, pct. Aucun binaire de dashu sur l'hôte (il est construit depuis `v1`), aucun port ouvert, aucun secret (la clé publique n'en est pas un).
- **Un passage** (verrou `flock` ; systemd ne relance pas le timer tant qu'un passage tourne) :
  1. S'il y a une demande active : `pct exec <dashu> -- /usr/local/sbin/dashu-validation lire <id>`, 20 secondes et 16 Kio au plus. La réponse tient en une ligne, comparée à une expression régulière avant tout usage : `attente`, `non`, ou `oui <clientDataJSON> <authenticatorData> <signature> <identifiant>` (en base64url). Toute autre réponse est ignorée et notée au journal.
  2. `oui` et valable : exécution. `non` : la demande est close. Expirée : close aussi (`dashu-validation annuler <id>`).
  3. Lecture du souhait (voir « Le souhait »), à chaque passage, même avec une demande active.
  4. Si un souhait attend et que la dernière lecture de GitHub date de plus de 3 minutes : une requête (le dernier run de `v1`) ; quatre quand une demande naît (sommet de `v1`, `canal-v1...S`, comparaison). Le commit de `canal-v1` lu pour un sommet est gardé (fichier `canal`) : tant que ce sommet ne change pas, « rien de nouveau » ou « déjà proposé » se savent avec la seule première requête. Sans souhait qui attend, aucune requête. L'API sans jeton permet 60 requêtes par heure et par adresse IP, partagées avec `atelier-ci` : l'agent en prend 20 au plus par heure, et seulement pendant qu'un souhait attend.
- Les conteneurs sont trouvés par leur nom (`dashu`, `memoire`, `atelier`), comme dans `creer.sh`.
- **Journal** : journald (`journalctl -u dashu-valideur`). Une ligne par souhait (nouveau, expiré, ignoré et pourquoi), par demande créée (id, `S`, actions), par réponse (acceptée, ou la raison du refus), par action (début, code de sortie, durée).

**Vérification d'un Oui**, dans cet ordre. Au premier échec : refus, rien n'est exécuté, la raison va au journal et dans dashu (résultat « refusée : … »).

1. La réponse porte sur la demande active, non expirée, non consommée.
2. Le base64url se décode ; tailles : `clientDataJSON` 1 Kio au plus, `authenticatorData` exactement 37 octets (aucune extension), signature 72 octets au plus ; l'identifiant est celui de la passkey enregistrée.
3. `clientDataJSON`, lu par jq : `type` = `webauthn.get` ; `challenge` = base64url(SHA-256(octets de `demande.json`)) ; `origin` = `https://valider.dashu.dev`, exactement ; `crossOrigin` absent ou faux ; pas de `topOrigin`.
4. `authenticatorData` : ses 32 premiers octets = SHA-256(`valider.dashu.dev`) ; drapeaux UP (bit 0) et UV (bit 2) levés, ED (bit 7, extensions) baissé. Le compteur de signatures est ignoré.
5. La signature : `openssl dgst -sha256 -verify cle.pem -signature <signature>` sur `authenticatorData` suivi de SHA-256(`clientDataJSON`).
6. La demande est marquée consommée **avant** l'exécution : un second passage ne relance rien.

L'empreinte est toujours calculée sur la copie de l'agent, jamais sur ce que dashu renvoie.

**Liste fermée d'actions**, dans cet ordre, avec `S` lu dans `demande.json` :

| Action | Commande, telle quelle | Où |
| --- | --- | --- |
| `memoire` | `pct exec <memoire> -- /usr/local/sbin/memoire-update --commit S` | conteneur memoire |
| `dashu` | `pct exec <dashu> -- /usr/local/sbin/dashu-update --commit S` | conteneur dashu |
| `atelier` | télécharge `https://raw.githubusercontent.com/moreauremi/dashu/S/deploy/atelier/creer.sh` dans un fichier, puis `bash <fichier> --commit S --sans-terminal` | hôte, en root |

- `atelier` passe en dernier : il coupe les sessions de Claude. Un échec arrête la suite. `dernier` ne devient `S` que si tout a réussi.
- Délais : 10 minutes par mise à jour de conteneur, 45 minutes pour `creer.sh`.
- Rien d'autre n'existe : ni redémarrage, ni restauration, ni autre commit, branche ou script.

**Ce qui change dans les scripts existants** :

- **`dashu-update --commit <40 hex>`** et **`memoire-update --commit <40 hex>`** : après la vérification de `SHA256SUMS`, le commit donné par le binaire téléchargé (`dashu version`, dernier mot) doit être celui demandé. Sinon : « le canal v1 a changé (X au lieu de S) : rien n'est installé », code 1. Sans l'option, rien ne change. En mode `sources`, l'option est refusée. Raison : entre le Oui et l'exécution, un push plus récent peut remplacer `canal-v1` ; sans ce contrôle, l'agent installerait un commit que Rémi n'a pas validé.
- **`creer.sh --sans-terminal`** : pas de contrôle de `/dev/tty` ; aucun conteneur créé (le conteneur `atelier` doit exister, sinon arrêt) ; toute étape qui poserait une question finit tout de suite en ✘, « à faire à la console : … », sans attendre (l'attente de 10 minutes de GitHub comprise). Le reste ne change pas.
- `dashu-admin` et `memoire-admin` ne changent pas (six actions) : l'agent ne s'en sert pas. Les commandes `update` d'`atelier-dashu` et d'`atelier-memoire` restent, comme secours (voir « Décisions »).
- **`deploy/atelier/`** : l'action `valider` du gardien, `atelier-valider`, le hook, la règle de permission, la ligne du `CLAUDE.md` de l'atelier. Changement sensible (le gardien) : à signaler avant de pousser.

### dashu : relais et notifications

dashu relaie seulement. Il ne vérifie rien, ne détient aucune clé, ne reçoit jamais le souhait.

- **Sous-commande `dashu validation`**, appelée par `/usr/local/sbin/dashu-validation` (root, dans le conteneur, comme `dashu-compte` ; installée par `dashu-update` avec les autres `dashu-*`) :
  - `deposer <id> <expire>` : les octets arrivent sur l'entrée standard (16 Kio au plus), rangés tels quels ; le genre est lu dans les octets (`demande` ou `enregistrement`) ; la ligne active précédente passe à `annulee` ;
  - `lire <id>` : une ligne, aux formats ci-dessus ; pour un enregistrement, `cle <clientDataJSON> <spki> <identifiant>` ;
  - `resultat <id> <faite|echouee|refusee>` : un texte sur l'entrée standard (2 Kio au plus, caractères de contrôle retirés), puis la notification ;
  - `annuler <id>`.
  - Saisie stricte : `id` en 32 caractères hexadécimaux, `expire` un entier, sinon refus.
- **Notification**, au passage suivant de la boucle des rappels (`push::remind`, une minute au plus), à chaque appareil du compte administrateur (`is_admin`). Titre « Mise à jour à valider » ; texte « v1 abc1234 « titre » : dashu, mémoire, atelier » ; adresse `https://valider.dashu.dev/#<id>`. **Rappels** (20 décembre 2026) : un appareil « mort » (icône retirée de l'écran d'accueil) peut accepter l'envoi sans rien afficher, et la demande est alors marquée notifiée ; une demande restée sans réponse est donc renvoyée deux fois, 30 minutes puis 2 heures après sa première notification, à tous les appareils, titre « Rappel : … », jamais au-delà de sa validité. Un rappel ne compte pas dans le plafond de 10 demandes par 24 heures (celui de l'hôte, à la création d'une demande). Le résultat : « Mise à jour faite : abc1234 » ou « Mise à jour échouée : … ». Pas d'interrupteur en v1.
- **Service worker** (`src/push/sw.js`) : il ouvre une seule origine en plus de dashu, `https://valider.dashu.dev` (constante), et seulement par `openWindow`, jamais en dirigeant une fenêtre de dashu déjà ouverte. Toute autre origine reste refusée.
- **Deux routes publiques.** Ce sont les seules, avec `/health` et les fichiers statiques, sans session ni jeton CSRF : la sécurité vient de la signature, vérifiée par l'hôte. **CORS** (« partage entre origines ») est l'en-tête qui permet à la page d'un autre site de lire une réponse :
  - `GET /validation/<id>` : les octets, exactement, en `application/json`, avec `Access-Control-Allow-Origin: https://valider.dashu.dev` et `Cache-Control: no-store`. 404 si l'id est inconnu, annulé ou expiré.
  - `POST /validation/<id>` : corps en `text/plain`, sans cookie (`credentials: "omit"` côté page). C'est une « requête simple » : le navigateur n'envoie pas d'abord de requête de contrôle (`OPTIONS`, le « pré-vol »). 8 Kio au plus (413 au-delà). JSON `{"oui":{"clientDataJSON":…,"authenticatorData":…,"signature":…,"id":…}}` ou `{"non":true}`, chaque champ vérifié par sa forme (base64url, longueur). Une seule réponse par demande (409 ensuite), seulement sur une ligne active (404 sinon). 10 requêtes par minute et par adresse IP, comme `/login`.
  - Les octets ne contiennent rien de personnel : titres de commits et noms de fichiers d'un dépôt public.

### La page de validation

- **Le code vit dans dashu**, dans `deploy/valider/` : `index.html`, `valider.js`, `valider.css`, `publier.sh`, `verifier.sh`. Il est public et relu comme le reste de `v1`, pour qu'un jour d'autres puissent installer la fonctionnalité chez eux. Chaque installation a de toute façon sa propre page : la passkey est liée au domaine. Les adresses (`app.dashu.dev`, `valider.dashu.dev`) sont des constantes en tête de `valider.js` et de l'agent ; une autre installation les change. Pas de réglage plus souple en v1.
- **La copie publiée vit à part**, dans `moreauremi/dashu-valider` (GitHub Pages, source « branche `main`, racine », **sans workflow Actions**) : les trois fichiers de la page, tels quels, et `CNAME` (`valider.dashu.dev`). **Rémi la met à jour lui-même, depuis son PC, après relecture** : l'atelier ne peut pas l'écrire (sa clé de déploiement et son jeton Actions ne couvrent que `moreauremi/dashu`). Règle de branche : ni force-push, ni suppression.
- **`publier.sh --commit <40 hex> <dossier du clone de dashu-valider>`**, lancé par Rémi : prend les trois fichiers de `deploy/valider/` **à ce commit** (`git archive`, pas le dossier de travail), les copie dans le clone, fait un commit local, affiche l'empreinte de la page. Rémi pousse lui-même.
- **L'empreinte de la page** : SHA-256 de `index.html`, `valider.js` et `valider.css` mis bout à bout, dans cet ordre ; 16 caractères hexadécimaux, en 4 groupes. La page l'affiche en pied (elle relit ses trois fichiers, sans cache), `publier.sh` et `verifier.sh` l'affichent aussi.
- **Vérifier que la copie publiée est un commit relu : `verifier.sh --commit <40 hex>`**, depuis le PC, à tout moment. Il télécharge les trois fichiers de `https://valider.dashu.dev/` et les mêmes de `raw.githubusercontent.com/moreauremi/dashu/<commit>/deploy/valider/`, compare leurs SHA-256, et dit « identique » ou la liste des écarts (code 1). **À lancer après chaque publication, et avant d'enregistrer la passkey.** L'empreinte du pied de page sert à repérer vite, sur l'iPhone, une publication oubliée ; elle ne prouve rien contre une page piégée, qui peut afficher la bonne : le vrai contrôle est `verifier.sh`.
- **CSP** dans une balise `<meta>` (GitHub Pages n'envoie pas d'en-tête choisi) : `default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self' https://app.dashu.dev; img-src 'self' blob:; base-uri 'none'; form-action 'none'`. Aucun script d'ailleurs. `blob:` sert seulement à l'aperçu d'une publication sociale : l'image arrive DANS la demande (base64), la page recalcule l'empreinte, puis la montre depuis la mémoire (`URL.createObjectURL`) ; aucune image n'est chargée d'ailleurs, et les `<img>` sont créées par le script.
- **Jamais dans un cadre** : si `window.top !== window`, la page n'affiche qu'un message.
- **Validation** (`#<id>`) :
  1. `fetch("https://app.dashu.dev/validation/<id>")`, octets gardés tels quels ;
  2. `crypto.subtle.digest("SHA-256", octets)` : c'est le challenge ;
  3. lecture du JSON ; `v` vaut 1, `genre` vaut `demande`, `id` est celui de l'adresse, chaque champ a sa forme ; un caractère de contrôle ou invisible : la page refuse d'afficher ;
  4. l'encadré, construit avec `textContent` seulement (jamais `innerHTML`) ;
  5. **Oui** : `navigator.credentials.get({ publicKey: { challenge, rpId: "valider.dashu.dev", userVerification: "required", timeout: 120000 } })` (passkey trouvée par l'iPhone, sans liste), puis le `POST` ; **Non** : le `POST` `{"non":true}` ;
  6. « Oui envoyé. Le serveur vérifie et lance la mise à jour ; une notification dira le résultat. Retour à dashu… » (« Non envoyé. … Retour à dashu… » pour Non). L'écran de la demande (encadré et boutons) est alors retiré : le message reste seul en haut de la page, avec un lien « Retour à dashu » vers `https://app.dashu.dev/`, et la page y revient seule (`location.replace`) après 2 secondes. Même retour si la demande a déjà reçu une réponse (409). Une erreur ne redirige pas ; l'enregistrement de la passkey non plus (l'empreinte doit rester lisible).
- **L'encadré** :
  - « Mettre à jour vers abc1234 ? », puis le titre du commit, l'empreinte complète (40 caractères, à chasse fixe), « CI verte, run n° … » ;
  - **ce qui sera fait**, une phrase par action : « Mémoire : memoire-update, dans le conteneur memoire. » ; « dashu : dashu-update, dans le conteneur dashu (quelques secondes de coupure). » ; « Atelier : creer.sh en root sur l'hôte Proxmox ; Chat (1) et Chat (2) sont coupés. » ;
  - « Depuis def5678 : 7 commits », et leurs titres ;
  - **ce qui change dans `deploy/`** : les fichiers de portée `hote` d'abord, en rouge, avec « s'exécute en root sur l'hôte » ; puis les autres, avec leur conteneur ; ou « rien dans deploy/ » ;
  - le lien « Voir tout le diff sur GitHub » (le champ `lien`, seulement s'il commence par `https://github.com/moreauremi/dashu/compare/`) ;
  - « Valable jusqu'à 22 h 40 » ;
  - deux boutons : **Oui** (Face ID) et **Non**.

### Enregistrer la passkey (une fois)

1. À la console de l'hôte, Rémi tape `dashu-valideur enregistrer`. L'agent tire un challenge (32 octets aléatoires) et dépose un enregistrement valable 10 minutes : `{"v":1,"genre":"enregistrement","id":…,"challenge":…,"expire":…}`. dashu envoie « Enregistrer la clé de validation ». La page publiée doit avoir été vérifiée (`verifier.sh`) avant.
2. Sur l'iPhone, la page (`#enregistrer=<id>`) appelle `navigator.credentials.create` : site `valider.dashu.dev`, ES256 seulement (algorithme -7), `residentKey: "required"`, `userVerification: "required"`, `attestation: "none"`. Elle prend la clé publique en SPKI (`getPublicKey()`) et affiche son **empreinte** : SHA-256 de la SPKI, 20 caractères hexadécimaux en 5 groupes. Puis elle l'envoie à dashu.
3. L'agent, à la console, attend la réponse (10 minutes au plus) et vérifie : `type` = `webauthn.create`, challenge, origine, `crossOrigin`, empreinte du site, UP et UV, clé P-256 (SPKI de 91 octets au début fixe). Il affiche l'empreinte qu'il calcule lui-même et demande, sur le terminal : « Même empreinte que sur l'iPhone ? (oui/non) ». `oui` : `cle.pem` et `identifiant` sont écrits (0600), à la place de l'ancienne clé.
4. **Pourquoi comparer** : la clé publique passe par dashu. Un dashu compromis à ce moment-là pourrait mettre la sienne. Il ne pourrait pas lui donner la même empreinte (80 bits). Les deux écrans qui affichent l'empreinte, la page du dépôt à part et la console de l'hôte, ne dépendent pas de dashu.

Trois commandes pour Rémi, à la console de l'hôte : `dashu-valideur enregistrer`, `dashu-valideur oublier` (efface la clé : plus aucun Oui n'est accepté ; retirer aussi la passkey de l'iPhone, Réglages › Mots de passe), `dashu-valideur etat` (empreinte de la clé, `dernier`, souhait en attente, demande active, nombre de demandes des dernières 24 heures, dernière lecture de GitHub). Le timer fait le reste.

## Modèle de données

**dashu**, une migration : table `validations`.

| Colonne | Contenu |
| --- | --- |
| `id` | Texte, 32 caractères hexadécimaux, clé primaire (choisi par l'agent) |
| `genre` | `demande` ou `enregistrement` |
| `octets` | Les octets déposés, tels quels (16 Kio au plus) |
| `cree_le`, `expire_le` | Secondes Unix |
| `statut` | `attente`, `oui`, `non`, `annulee`, `faite`, `echouee`, `refusee`, `expiree` |
| `reponse`, `repondu_le` | La réponse de la page (8 Kio au plus) et sa date |
| `notifie_le` | Date de la notification de la demande |
| `resultat`, `resultat_notifie_le` | Le texte du résultat (2 Kio au plus) et la date de sa notification |

Les lignes de plus de 30 jours sont effacées.

**Hôte**, `/var/lib/dashu-valideur/` (root, 0700, fichiers 0600) : `cle.pem` (clé publique), `identifiant` (de la passkey), `dernier` (commit mené à bout), `demande.json` (octets de la demande active), `consommees` (les 1 000 derniers id), `github` (date de la dernière lecture), `demandees` (une ligne par demande créée : sa date et son `S` ; les `S` déjà proposés, et le compte des 24 dernières heures), `souhait` (la dernière date de souhait lue), `servi` (la date du dernier souhait qui a donné une demande).

**Atelier**, `/var/lib/atelier-cles/souhait` (gardien, 0600) : la date du dernier souhait.

## Sécurité

### Modèle de menace

| Menace | Ce qui protège | Ce qui reste |
| --- | --- | --- |
| **dashu compromis** (code ou base) | Il n'a aucune clé. Il ne crée pas de demande : l'agent n'accepte que la sienne, et ne lui demande jamais de souhait. Il ne change pas le texte affiché : la page n'est pas chez lui, et l'empreinte des octets est vérifiée par l'hôte. Il ne signe pas : la passkey n'est utilisable que depuis `valider.dashu.dev` | Bloquer (ne pas notifier, perdre une réponse), envoyer un faux Non, de fausses notifications. Jamais une exécution |
| **Ce que l'hôte lit dans dashu et dans l'atelier** | Une ligne comparée à une expression régulière, bornée en taille et en temps, jamais exécutée | La même exposition à `pct exec` que `creer.sh` aujourd'hui : garder Proxmox à jour |
| **Atelier compromis** (utilisateur `atelier`) | Aucun chemin vers l'hôte ni vers la passkey. Il peut seulement **demander** (`atelier-valider`) : un souhait n'est qu'une date, et l'agent ne crée une demande que pour le sommet vert de `v1`, au plus 10 par 24 heures. Un commit piégé poussé sur `v1` (avec un clic, ou sans si une commande sort du bac à sable) devient, si la CI passe, une demande **avec le vrai résumé**, montré par une page que l'atelier ne contrôle pas | Que Rémi dise Oui sans lire. D'où `creer.sh` en rouge et le lien vers le diff. C'est le niveau d'aujourd'hui (Rémi colle l'empreinte que Claude lui donne), plus un résumé que l'atelier ne peut pas truquer. Aussi : faire sonner l'iPhone jusqu'à 5 fois par jour pour rien |
| **Souhaits en rafale**, ou souhait forgé (atelier, ou gardien des clés compromis) | Le gardien refuse sous 10 minutes ; l'agent n'accepte qu'une date de 10 chiffres, nouvelle, de moins de 2 heures, et limite à 10 demandes par 24 heures ; chaque demande reste liée au sommet vert de `v1` | Le plafond de 10 demandes par jour, atteint par du bruit, peut retarder une vraie demande : Rémi garde `update` en secours |
| **Chaîne atelier puis dashu** (`v1` piégé, puis `atelier-dashu update`) | dashu compromis ne contrôle ni la page ni la clé | Rien vers l'hôte |
| **Cloudflare Tunnel et DNS** | Entre l'iPhone et `app.dashu.dev`, le tunnel peut bloquer ou modifier, pas fabriquer : comme dashu compromis | **Risque accepté par Rémi (12 décembre 2026)** : la zone DNS de `dashu.dev` est chez Cloudflare. Qui la contrôle peut faire pointer `valider.dashu.dev` ailleurs, avec un certificat valable, donc une page truquée à la bonne origine. Seul, il ne fait approuver que la demande active de l'hôte (code de `v1`, CI verte). Avec l'atelier compromis, il pourrait cacher un `creer.sh` piégé. Un domaine hors de Cloudflare supprimerait ce risque : à reprendre si Rémi le veut |
| **Copie publiée différente du code relu** (dépôt `dashu-valider`) | Seul Rémi y écrit ; `publier.sh` copie un commit précis ; `verifier.sh` compare les octets servis au commit relu ; l'empreinte s'affiche en pied de page | Rémi doit lancer `verifier.sh` après chaque publication et avant d'enregistrer la passkey. Une page piégée peut mentir sur son empreinte : seul `verifier.sh` fait foi |
| **Téléphone volé** | La passkey exige Face ID ou le code (UV). Avec le code, le voleur n'approuve que la demande active : le sommet vert de `v1` | Parade : `dashu-valideur oublier`, puis « Localiser » d'iCloud. Même chose pour un compte iCloud volé (les passkeys s'y synchronisent) |
| **Rejeu d'un Oui** | Challenge = empreinte de la demande, qui contient un nonce ; demande consommée avant d'agir ; expiration à 12 heures ; une seule demande active | — |
| **Oui pour un autre commit ou une autre action** | Commit et actions sont dans les octets signés ; l'agent agit avec sa copie, pas avec ce que dit dashu | — |
| **Empreinte affichée ≠ empreinte exécutée** | La page affiche les octets dont elle calcule elle-même l'empreinte ; l'agent n'exécute que le `S` de sa copie ; `--commit S` refuse un binaire du canal qui a changé ; `creer.sh` vient de `raw.githubusercontent.com` à l'empreinte `S` (une adresse par empreinte : contenu fixe) | — |
| **Page truquée** | Sur une autre origine, l'iPhone ne propose pas la passkey (`rpId`). Sur `app.dashu.dev` ou `dashu.dev` (dont le build exécute du code de `v1`), l'origine signée n'est pas la bonne : refus. Dans un cadre posé par un autre site, `crossOrigin` est vrai : refus ; et la page refuse de s'afficher dans un cadre | Voir Cloudflare (DNS) |
| **Texte piégé** dans un titre ou un nom de fichier (caractères invisibles, sens d'écriture inversé) | Filtré par l'agent, refusé par la page, affiché en texte seulement | — |
| **L'agent lui-même** (root sur l'hôte) | Petit : pas de port, pas de secret, pas de binaire de `v1`, pas de mise à jour par lui-même ; entrées bornées et vérifiées avant jq et openssl ; trois actions | Une faille de bash, jq ou openssl sur une entrée bornée |
| **GitHub** (le service, ou le compte de Rémi) | — | Source du code, de la CI et de la page : hors de portée de cette fonctionnalité, comme aujourd'hui |

### Réglages GitHub (règles)

- **Dépôt `moreauremi/dashu`** : Settings › Pages, source « GitHub Actions » ; environnement `github-pages`, seule la branche `main` est autorisée à déployer. Vérifié par Rémi le 12 décembre 2026.
- **Ne JAMAIS autoriser `v1` dans l'environnement `github-pages`** : un workflow de `v1` pourrait sinon publier sur dashu.dev.
- **Même ainsi, `v1` influence dashu.dev par le build** : le `pages.yml` de `main` extrait `v1` et exécute son code (`dashu demo-export`). C'est la raison du dépôt à part pour la page de validation.
- **Dépôt `moreauremi/dashu-valider`** : aucun workflow Actions, source « branche `main`, racine », ni force-push ni suppression, écrit par Rémi seul.

### Ce que la passkey apporte, et ce qu'elle n'apporte pas

- **Elle apporte** la preuve que Rémi, avec son iPhone et Face ID, a dit Oui à exactement ces octets, sur cette page.
- **Elle n'apporte pas** la preuve que le code est sain. Ça reste la CI et la lecture de Rémi. Un Oui donne root sur l'hôte à un commit que l'atelier a écrit, comme aujourd'hui.
- **Seule, elle ne suffit pas.** Sans page indépendante de dashu et de `v1`, un dashu compromis ferait signer un texte de son choix. Avec la page à part et l'origine vérifiée par l'hôte, elle suffit contre chaque compromission isolée (dashu, atelier, tunnel, téléphone).
- **Elle n'est pas surdimensionnée** : c'est le geste le plus court (un toucher, Face ID), sans dépendance nouvelle (WebAuthn est dans Safari, openssl sur l'hôte). Voir les options écartées dans « Décisions ».

## Prérequis

- **Hôte** : bash, curl, openssl et pct (déjà là) ; jq (paquet Debian, posé par `installer.sh`).
- **DNS** : `valider.dashu.dev` en CNAME vers `moreauremi.github.io`, sans le proxy de Cloudflare (nuage gris) ; « Enforce HTTPS » coché dans les réglages Pages de `dashu-valider`.
- **GitHub** : le dépôt `moreauremi/dashu-valider`, créé par Rémi ; les réglages de « Réglages GitHub (règles) ».
- **Lot 7** (Web Push) en service ; l'app installée sur l'écran d'accueil de l'iPhone.
- **Safari d'iOS 16 ou plus** (passkeys). `getPublicKey()` est à confirmer sur place ; sinon la page lit la clé dans `attestationObject`, dont la forme est fixe pour ES256, et en fait la SPKI.

## Hors périmètre (v1 de la fonctionnalité)

- Choisir action par action : Oui fait tout, Non ne fait rien.
- Autres actions que la mise en production complète (voir « Plus tard »).
- La mise à jour de l'agent par lui-même.
- Plusieurs passkeys, Android.
- Un historique dans dashu : le journal est sur l'hôte.
- L'alerte du gardien de quota sur l'iPhone : faite à part (voir « Alertes du gardien » ; décision du 11 décembre 2026).
- Une demande lancée à chaque CI verte, ou à heure fixe : décidé non (voir « Décisions »).
- Une installation de la page chez un tiers, sans modifier les constantes : un seul domaine à la fois.
- Vérifier la signature dans dashu aussi (avec `ring`) : inutile, l'hôte vérifie, et dashu n'est pas digne de confiance ici.
- Signer les archives publiées (minisign) : toujours « Reste à trancher » dans « Installation simple ».

### Plus tard

Le même mécanisme (l'atelier souhaite, l'hôte construit une demande à liste fermée, Rémi dit Oui avec Face ID) pourrait servir à d'autres gestes qui exigent aujourd'hui le PC ou la console. Rien n'est spécifié ici : chacun aurait sa liste fermée et son résumé.

- **Pourraient passer par là** :
  - épingler une note de la mémoire (aujourd'hui `memoire-epingler <slug>` dans le conteneur `memoire`, geste de Rémi seul) : la demande montrerait le titre et la description de la note ;
  - restaurer une sauvegarde de dashu ou de la mémoire (aujourd'hui `dashu-restore` et son équivalent, à la console) : la demande montrerait la date de la sauvegarde ;
  - la mise à jour du canal `stable` ou d'autres installations de dashu.
- **Ne le peuvent pas** :
  - **saisir un secret** (`atelier-secret GITHUB_TOKEN`, jetons de la mémoire) : il passerait par une page web, dashu, le tunnel et une notification, alors qu'aujourd'hui il va du clavier de Rémi à un fichier de root. Le principe ici est que l'hôte choisit le quoi, et un secret est une donnée que l'hôte ne peut pas deviner ;
  - **connecter un compte Claude** (`atelier-connexion`) : c'est une connexion à faire avec le compte de Rémi, dans un navigateur, avec un code à recopier à la console ; aucune liste fermée ne la remplace, et l'atelier ne lance jamais de connexion ;
  - **changer l'agent lui-même** (`installer.sh`) : il ne se met jamais à jour tout seul (voir « Décisions »).
- Les clics « Autoriser » de Claude Code se font déjà depuis l'iPhone par Remote Control : ils n'ont pas besoin de ce mécanisme.

## Critères d'acceptation

Agent de l'hôte (`tests/deploy/valideur.sh`, contre de faux `pct` et `curl`, avec une clé P-256 de test créée par openssl, qui signe au format WebAuthn) :

- [x] Une assertion valable pour la demande active est acceptée, et les trois actions partent dans l'ordre, avec exactement les commandes du tableau (test : `valideur-assertion-valide`)
- [x] Refus, sans aucune commande lancée : origine `https://app.dashu.dev` ou `https://dashu.dev` ; `crossOrigin` vrai ; `topOrigin` présent ; `type` `webauthn.create` ; challenge d'une autre demande ; empreinte du site autre ; UP ou UV baissé ; ED levé ; signature modifiée d'un octet ; autre identifiant de passkey ; demande expirée ; demande consommée (rejeu) ; demande annulée par une plus récente ; tailles hors bornes ; base64url invalide (test : `valideur-refus`)
- [x] Une réponse de dashu piégée (`$(…)`, `;`, retour à la ligne, 20 Kio) est ignorée et notée au journal ; rien de ce que dashu renvoie n'est exécuté (test : `valideur-sortie-piegee`)
- [x] Souhait : une date de 10 chiffres, plus grande que la dernière lue et de moins de 2 heures, est prise en compte ; une réponse piégée, trop longue, ancienne, déjà lue, ou un atelier qui ne répond pas, ne fait rien et est notée au journal ; un souhait expiré ne crée jamais de demande (test : `valideur-souhait`)
- [x] Demande créée seulement avec un souhait qui attend, si le dernier run de `ci.yml` sur `v1` est vert, que son `head_sha` est le sommet de `v1` et que la comparaison est `ahead` ; sans souhait, aucune demande, même avec une CI verte ; run rouge, en cours, d'une autre branche, sommet qui a bougé, `diverged` ou `behind` : le souhait attend, rien n'est créé ; une seule demande par `S` ; la onzième demande en 24 heures n'est pas créée (plafond de 10, passé de 5 à 10, décision de Rémi du 12 décembre 2026) (test : `valideur-demande`)
- [x] Résumé : fichiers de `deploy/` seulement, portée `hote` pour `creer.sh`, contrôles et caractères invisibles retirés, 20 commits au plus ; `atelier` dans les actions seulement si `deploy/atelier/` ou `memoire-admin` changent (test : `valideur-resume`)
- [x] Un échec arrête la suite ; `dernier` ne devient `S` que si tout a réussi ; le résultat est déposé dans dashu (test : `valideur-execution`)
- [x] Une nouvelle demande annule l'ancienne, chez l'agent et dans dashu ; un Oui pour l'ancienne est refusé (test : `valideur-une-seule-demande`)
- [x] Le commit proposé est celui de `canal-v1` : sommet de doc seule au-dessus de `canal-v1` → `canal-v1` proposé (diff et actions depuis `dernier`), `--commit` de ce commit ; `canal-v1` = `dernier` → rien, une requête par passage, puis le souhait expire ; `canal-v1` absent, malformé, pas un ancêtre du sommet ou derrière `dernier` → rien, journal clair ; étiquette annotée → le commit, jamais l'objet tag (test : `valideur-canal`)
- [x] Aucune lecture de l'API de GitHub sans souhait qui attend ; au plus une toutes les 3 minutes avec un souhait, quatre quand une demande naît (test : `valideur-github-limite`)
- [x] Enregistrement : l'empreinte est affichée ; « non » n'écrit rien ; une clé qui n'est pas P-256 est refusée ; une nouvelle clé remplace l'ancienne ; `oublier` efface la clé et tout Oui suivant est refusé (test : `valideur-enregistrement`)
- [x] `installer.sh` refuse de démarrer sans `--commit <40 caractères>` et écrit `dernier` ; aucune action ne touche `deploy/hote/` (test : `valideur-installation`)

Atelier (`tests/deploy/atelier.sh`, section `valider`) :

- [ ] `atelier-valider` écrit le souhait par le gardien ; avec un argument, refusé ; moins de 10 minutes après le précédent, refusé avec le délai restant ; l'utilisateur `atelier` ne peut ni lire ni écrire `souhait` lui-même (test : `atelier-valider`)
- [x] Le hook laisse passer `atelier-valider` seule et telle quelle, sans clic ; toute forme composée est refusée (test : `atelier-valider-hook`)

Scripts existants :

- [ ] `dashu-update --commit S` : binaire d'un autre commit, refus et rien d'installé ; bon commit, installé ; sans option, comme avant ; en mode `sources`, option refusée (test : `tests/deploy/installation.sh`, section `update-commit`)
- [ ] `memoire-update --commit S` : les mêmes cas (test : `tests/deploy/memoire.sh`, section `update-commit`)
- [x] `creer.sh --sans-terminal` : aucun conteneur créé ; une étape qui poserait une question finit en ✘ sans attendre ; une relance sur un atelier complet finit en ✔ (test : `tests/deploy/atelier.sh`, section `creer-sans-terminal`)

Page publiée (`tests/deploy/valider.sh`, contre un faux `curl` et un dépôt git de test) :

- [x] `publier.sh --commit C` copie exactement les trois fichiers de `deploy/valider/` tels qu'ils sont à `C` (pas ceux du dossier de travail), fait un commit local, n'envoie rien, et affiche l'empreinte ; sans `--commit` de 40 caractères, refus (test : `valider-publier`)
- [x] `verifier.sh --commit C` dit « identique » quand les octets servis sont ceux de `C`, et liste chaque écart (octet changé, fichier absent ou en trop) avec le code 1 (test : `valider-verifier`)
- [ ] `publier.sh`, `verifier.sh` et la page donnent la même empreinte pour les mêmes trois fichiers (le calcul de la page est relevé dans Safari, voir plus bas)

dashu (`tests/integration/validation.rs`) :

- [x] `deposer` range les octets tels quels et annule la demande active précédente ; un id ou une date invalides sont refusés (test : `validation_deposer`)
- [x] `GET /validation/<id>` rend les octets exacts, `Access-Control-Allow-Origin: https://valider.dashu.dev`, `no-store` ; 404 pour un id inconnu, annulé ou expiré (test : `validation_get_cors`)
- [x] `POST /validation/<id>` : une seule réponse (409 ensuite), 413 au-delà de 8 Kio, 404 hors ligne active, champs vérifiés par leur forme, 429 au-delà de 10 par minute ; aucun cookie lu ni posé (test : `validation_reponse`)
- [x] `lire` rend une ligne aux formats prévus, et rien d'autre (test : `validation_lire`)
- [x] La notification part une fois, aux appareils de l'administrateur seulement, avec l'adresse `https://valider.dashu.dev/#<id>` ; le résultat part une fois (test : `validation_notification`)
- [x] Une demande sans réponse est renvoyée à 30 minutes puis à 2 heures, deux fois au plus, ni après une réponse, un remplacement ou l'expiration ; un rappel qu'aucun appareil n'a accepté est retenté (tests : `validation_rappel_sans_reponse`, `validation_rappel_seulement_si_sans_reponse`)
- [x] Le service worker n'ouvre que dashu et `https://valider.dashu.dev`, celle-ci par `openWindow` seulement (test : `validation_service_worker`)
- [x] La CSP des pages de dashu ne change pas (test : `tests/headers.rs` passe sans modification)

Page et essais sur place :

- [ ] La page refuse de s'afficher dans un cadre ; un caractère invisible dans la demande la fait refuser ; tout le texte passe par `textContent` (relu, vu dans Safari)
- [ ] L'empreinte du pied de page est celle de `publier.sh` ; `verifier.sh` dit « identique » sur la page réellement servie
- [ ] Enregistrement réel depuis l'iPhone : même empreinte sur l'iPhone et à la console ; une vraie assertion est relevée et ajoutée aux tests comme donnée (elle n'a rien de secret)
- [ ] De bout en bout : un push sur `v1`, `atelier-valider`, la CI verte, la notification en 5 minutes au plus après la CI, Oui avec Face ID, les mises à jour faites, la notification du résultat
- [ ] Non : rien n'est fait, et ce commit n'est plus proposé
- [x] Réglages GitHub : source Pages « GitHub Actions », environnement `github-pages` limité à `main` (vérifié par Rémi le 12 décembre 2026)
- [ ] STATUS et README à jour (installation de l'agent, `atelier-valider`, publication et vérification de la page, enregistrement, révocation)

## Ordre de livraison

1. `dashu-update --commit`, `memoire-update --commit`, `creer.sh --sans-terminal`, avec leurs tests. Changement sensible (`deploy/lxc/`) : à signaler avant de pousser.
2. dashu : la table, `dashu validation` et `dashu-validation`, les deux routes, la notification, le service worker, avec `tests/integration/validation.rs`.
3. `deploy/hote/` : l'agent, ses unités, `installer.sh`, `tests/deploy/valideur.sh` dans la CI.
4. `deploy/atelier/` : l'action `valider` du gardien, `atelier-valider`, le hook, la ligne des consignes de l'atelier, avec ses tests. Changement sensible (le gardien) : à signaler avant de pousser.
5. `deploy/valider/` : la page, `publier.sh`, `verifier.sh`, avec `tests/deploy/valider.sh`.
6. Sur place, par Rémi : créer `moreauremi/dashu-valider` (réglages ci-dessus), publier la page avec `publier.sh` depuis un commit relu, `verifier.sh`, `installer.sh` à la console de l'hôte (commit relu), le DNS, `dashu-valideur enregistrer`, l'essai de bout en bout.

## Décisions

Tranchées par Rémi le 12 décembre 2026 (réponses aux questions ouvertes) :

- **Domaine `valider.dashu.dev` : oui.** Raison : un seul nom à ajouter, sur la zone qu'il a déjà. La zone DNS est chez Cloudflare, ce qui l'ajoute à la confiance pour l'affichage : Rémi l'accepte, et le risque reste écrit dans le modèle de menace.
- **Le code de la page vit dans dashu (`deploy/valider/`) ; la copie publiée vit dans `moreauremi/dashu-valider`, mise à jour par Rémi lui-même depuis son PC, après relecture.** Raisons : le code est public et relu comme le reste, pour qu'un jour d'autres puissent l'installer ; un dépôt n'a qu'un seul site Pages et celui de dashu est déjà dashu.dev ; dashu.dev est construit en exécutant du code de `v1`, donc l'atelier, qui pousse `v1`, pourrait changer ce site. Rémi vérifie que la copie publiée est un commit relu avec `verifier.sh` et l'empreinte de la page.
- **Une demande naît quand l'IA ne peut pas avancer seule, pas à chaque CI verte.** Raison : l'IA avance même si Rémi n'a pas son PC, et son téléphone ne sonne pas à chaque push. En v1 de la fonctionnalité, la demande porte la mise en production complète (`memoire-update`, `dashu-update`, `creer.sh` si `deploy/atelier` change).
- **L'atelier demande par une action nouvelle et fermée** (`atelier-valider`, par le gardien des clés, sans argument), et l'agent de l'hôte continue de tout calculer et vérifier lui-même : CI verte, descend du dernier déployé, résumé de `deploy/`. Raison : l'atelier peut faire regarder l'agent, jamais fabriquer la demande. Anti-spam : un souhait toutes les 10 minutes au plus (gardien), 10 demandes par 24 heures au plus (hôte), 2 heures de validité du souhait. Valeurs choisies par Rémi (10 min, 10 par jour, 2 h ; le plafond est passé de 5 à 10 par décision de Rémi du 12 décembre 2026), à ajuster à l'usage.
- **`update` reste dans `atelier-dashu` et `atelier-memoire`.** Raison : secours si le téléphone n'a plus de batterie ou n'est pas accessible. Depuis le 12 décembre 2026 ils ne demandent plus de clic (décision de Rémi : ses seules validations passent par dashu) ; la voie normale reste `atelier-valider`.
- **Demande valable 12 heures.** Raison : assez pour répondre dans la journée.
- **`jq` sur l'hôte : oui.** Raison : lire du JSON dans bash sans écrire un analyseur ; seul paquet ajouté.
- **`atelier-valider` sans clic « Autoriser ».** Raison : il ne peut que faire regarder l'agent (10 minutes entre deux appels, 10 demandes par jour au plus) ; la vraie garde est le Oui sur l'iPhone. Avec un clic, Rémi devrait être devant l'app Claude pour que Claude puisse demander, ce qui gâche l'intérêt de la fonctionnalité.
- **Réglages GitHub** : source Pages « GitHub Actions », environnement `github-pages` limité à `main` (vérifié). Règle : ne jamais autoriser `v1` dans cet environnement. Même ainsi, `v1` influence dashu.dev par le build : d'où le dépôt à part.

Proposées puis validées par Rémi le 12 décembre 2026 :

- **Passkey, sur une page à part.** Options comparées :
  - le clic « Autoriser » de l'app Claude : il est vérifié dans l'atelier, et une commande sortie du bac à sable s'en passe. Il suffit pour dashu et la mémoire (c'est déjà le cas), pas pour root sur l'hôte ;
  - un bouton Oui dans dashu, avec la session : un dashu compromis le fabrique. Écarté ;
  - un code à 6 chiffres (TOTP) tapé dans la page : il n'est pas lié au contenu (un dashu compromis le relaie pour autre chose) et demande plus de gestes. Écarté ;
  - une passkey sur une page de dashu : dashu choisit le texte affiché. Insuffisant ;
  - **une passkey sur une page à part, origine vérifiée par l'hôte : retenu.** Un toucher et Face ID, et aucune des compromissions isolées ne fabrique un Oui.
- **Demandes créées par l'hôte seul, depuis le sommet vert de `v1`** : ni le souhait de l'atelier, ni le Oui ne choisissent le code. C'est ce qui borne un dashu compromis, un atelier compromis, un téléphone volé ou une page truquée.
- **`pct exec` plutôt qu'une connexion réseau** entre l'hôte et dashu (et l'atelier, pour le souhait) : pas de port, pas de jeton, l'hôte tire. Même outil que `creer.sh`.
- **Le souhait passe par un fichier du gardien, pas par dashu ni par GitHub** : dashu n'a pas à connaître la demande avant l'hôte, et un marqueur sur GitHub demanderait un commit de plus.
- **openssl sur l'hôte, pas `ring`.** `ring` sait vérifier ECDSA P-256 (`ECDSA_P256_SHA256_ASN1`), mais il vit dans le binaire de dashu, construit depuis `v1` ; l'hôte n'exécute jamais `v1` (constat I3). openssl est déjà sur Proxmox. Aucune dépendance Cargo ni npm de plus.
- **Pas de lecture du CBOR sur l'hôte** (le format binaire de l'attestation) : la page donne la clé en SPKI, que l'empreinte comparée à l'écran garantit.
- **Compteur de signatures ignoré** : les passkeys d'iCloud renvoient toujours 0.
- **Non sans signature** : un faux Non ne fait que bloquer, ce que dashu compromis peut faire de toute façon.
- **Tout ou rien, ordre fixe** (mémoire, dashu, atelier) : moins de gestes ; l'atelier en dernier, parce qu'il coupe les sessions.
- **`depuis` tenu par l'hôte** : le résumé ne peut être que trop long, jamais trop court.
- **`--commit` pour `dashu-update` et `memoire-update`** : sans lui, un push arrivé entre le Oui et l'exécution passerait sans validation.
- **L'agent ne se met pas à jour lui-même** : sinon `v1` changerait celui qui vérifie `v1`.
- **Un seul contrôle de la copie publiée, `verifier.sh`** : l'empreinte du pied de page n'est qu'un repère, une page piégée pouvant mentir.

# dashu — Bascule entre les comptes de l'atelier (retirée)

Décidée le 13 décembre 2026, **retirée le 16 décembre 2026** : il n'y a plus qu'un compte Claude (`compte1`, forfait Max). Plus de bouton « Passer à », de `POST /memoire/bascule`, de `dashu-validation bascule-lire` ni `bascule-resultat`, d'`atelier-bascule`, ni de lecture par `dashu-valideur`. La table `bascules` (migration `0038`, gardée car sqlx vérifie les migrations déjà appliquées) est supprimée par `0041`. Le détail de l'ancienne conception reste dans l'historique git.

# dashu — Premier écran

Dec 24, 2026 · @Rémi Moreau

Décisions de Rémi du 24 décembre 2026. Remplace le départ automatique de la visite guidée (14 décembre 2026).

## « Pour commencer »

- En haut de l'Accueil, sur téléphone et ordinateur (`src/dashboard/depart.rs`, `dashboard/_depart.html`) : « Ton compte est prêt » (coché, avec le `@nom`, l'école et un lien vers le profil), puis trois étapes au plus (28 décembre 2026). Compte d'école : agenda, première note, travail à plusieurs. Autre compte : première note, travail à plusieurs, agenda. « Mets Survol à ta main » n'y est plus : tout est dans Réglages › Personnaliser.
- Dans Perso seulement (28 décembre 2026) : c'est la liste du compte, pas celle d'un groupe.
- Une étape disparaît une fois faite, d'après les données : un agenda, une note, un espace partagé ou une invitation envoyée. Celle d'un module coupé ne se montre pas. Toutes faites : plus de bloc.
- La croix (`POST /visite`, jeton CSRF, retour à l'Accueil) le ferme pour de bon. La date va dans `users.visite_vue_le` (migration `0039`), qui retenait la visite faite : un compte qui l'avait vue n'a pas le bloc. Pas de migration.
- Jamais dans la démo statique, ni pour un compte en lecture seule.

## « Dernières notes », au téléphone

- Sous « À faire » (28 décembre 2026, `src/dashboard/jour.rs`) : les trois dernières notes modifiées, et le lien « Fichiers ». Depuis Perso, celles de tous les espaces, avec le nom de l'espace ; dans un groupe, celles du groupe, avec l'auteur de chaque note d'un autre (jamais son adresse).
- Absent sans note, ou si Notes est coupé. Jamais une note supprimée, d'un espace archivé, supprimé ou quitté, ni d'un espace dont on n'est pas membre.
- L'Accueil tient dans l'écran : s'il déborde, chaque liste perd ses dernières lignes (« + 2 de plus »), jusqu'à une ; s'il déborde encore, les vides se resserrent, puis `dashboard.js` efface tout le bloc (l'onglet Fichiers mène aux notes), puis « Agenda mis à jour ».

## Invitation à un espace

- En haut de l'Accueil (`dashboard/_invitations.html`), une carte par invitation, avec les mêmes informations et les mêmes routes que Réglages › Espaces ; `?next=/` ramène à l'Accueil (chemin local seulement) après « Refuser ».
- **« Accepter » ouvre l'Accueil de l'espace rejoint** (28 décembre 2026), d'où que l'on accepte. Un refus (invitation périmée, 8 espaces déjà) revient à la page d'avant.
- Hors de Perso, sans agenda dans l'espace alors que le compte en a un ailleurs : la carte « Ajoute ton agenda » (téléphone et rail de l'ordinateur) devient « Ta journée est dans Perso. », avec « Ouvrir Perso ». C'est un lien : aucun droit ni partage ne change.
- Une pastille sur Réglages (barre latérale, page Plus) et un point sur l'onglet Plus, ou sur l'onglet Réglages s'il est dans la barre du bas.

## Espaces de départ

- Compte d'école : Perso et École. Les autres : Perso, École et Entreprise. Les comptes existants ne changent pas.
- Alternance, compte d'école : **une seule ligne** dans « Pour commencer ». « En alternance ? Ajoute l'espace Entreprise et le journal » fait les deux d'un geste (`POST /settings/spaces?journal=1`). S'il ne manque que l'espace, elle ne propose que lui ; s'il ne manque que le journal, « Allume le journal » mène à Réglages › Outils. Alternance reste éteint d'office. Réglages › Espaces propose l'espace seul.

## Fenêtre de profil

Décision du 20 décembre 2026, revue le 24 : une fenêtre « Bienvenue sur Survol » (`src/profil.rs`, gabarit `dashboard/page.html`) demande, sur le tableau de bord, la photo, le prénom et le nom (facultatifs) et le **nom d'utilisateur (obligatoire)**.

- **Quand** : seulement tant que le compte n'a pas de nom d'utilisateur. Un compte qui l'a choisi à l'inscription (lien d'école, Microsoft, invitation) ne la voit jamais : ses prénom, nom et photo sont dans Réglages › Compte. Jamais dans la démo statique.
- **Texte** : « Dis-nous comment t'appeler. Ton nom d'utilisateur permet à tes camarades (compte d'école) ou à tes proches (les autres) de t'ajouter à un espace. » Un nom est proposé (`prenom.nom` d'un compte d'école qui a un prénom et un nom, l'adresse d'un compte personnel) ; sans proposition, le champ est vide et obligatoire.
- **Enregistrement** (`POST /profil/premiere`, jeton CSRF en en-tête ou dans le champ `_csrf`) : le nom d'utilisateur d'abord, par `noms::choisir` (mêmes règles et mêmes limites que les Réglages : 60 essais par heure, un seul texte de refus, premier choix libre) ; refusé, rien n'est écrit et la page revient avec la fenêtre rouverte et la saisie. Puis prénom et nom (mêmes règles que les Réglages). La photo part dès qu'elle est choisie (`POST /settings/avatar`, comme dans les Réglages) ; l'aperçu change sans recharger la page. Quand le compte a déjà une photo (celle d'un fournisseur peut arriver sans que la personne l'ait choisie), la fenêtre la montre avec « Changer la photo » et « Retirer » (`POST /profil/photo/retirer`, même suppression que les Réglages ; la fenêtre revient avec ce qui était tapé).
- **Accessibilité** : `<dialog>` modal ouvert par `app.js`, Échap sans effet, pas de croix ; le focus va au nom d'utilisateur (`autofocus`). Sans JavaScript, la fenêtre est livrée `open` et le formulaire part tel quel (formulaire sans htmx).

# dashu — Visite guidée

Une visite en bulles : tout est assombri sauf l'élément présenté, et on peut la passer. Elle ne part plus seule : l'Aide la relance (`/?visite=1`). Le serveur ajoute alors `data-tour` à l'Accueil ; `app.js` la lance une fois l'écran de lancement effacé et retire `?visite=1` de l'adresse. Rien n'est enregistré à la fin.

## Étapes

Chaque étape vise un vrai élément de la page (découpe dans le fond assombri) et une bulle à côté. Si l'élément n'est pas visible (barre latérale repliée sur téléphone, page sans île), l'étape prend l'élément équivalent de la barre d'onglets, ou une bulle centrée ; un outil masqué dans l'espace n'a pas d'étape.

1. Bienvenue (centrée).
2. Les espaces (l'île) : comment en changer (clic ; sur téléphone, toucher la pastille de l'espace en haut à droite).
3. Les notes.
4. Les tâches et l'agenda.
5. Les réglages.
6. Fin (centrée) : la barre de commandes (`/`) et où retrouver l'aide.

La bulle porte le titre, une ou deux phrases, « Précédent », « Suivant » (« Terminer » à la fin), « Passer la visite » et le numéro (« 2 / 6 »). Texte en français, phrases courtes ; au toucher : « touche », pas « clique ».

## Accessibilité et sécurité

- `role="dialog"`, `aria-modal`, titre et texte reliés par `aria-labelledby` et `aria-describedby`. Le focus entre dans la bulle et revient à l'élément précédent à la fin. Échap passe la visite ; flèches gauche et droite changent d'étape.
- Pas d'animation sous `prefers-reduced-motion` ni avec « réduire les animations » ; thèmes clair et sombre ; couleur d'accent lue dans `--accent`.
- CSP inchangée : aucun style en ligne. La position de la découpe et de la bulle vient d'une feuille construite (`CSSStyleSheet` + `adoptedStyleSheets`), recalculée au redimensionnement et au défilement. Aucune dépendance.

## Hors périmètre

Visite par espace ou par page, statistiques.

## Critères d'acceptation

- [ ] « Pour commencer » : chaque étape disparaît une fois faite ; fermé, le bloc ne revient pas ; `POST /visite` sans jeton CSRF est refusé et ne marque rien.
- [ ] Une invitation est en haut de l'Accueil, se traite sur place, et sa pastille part avec elle.
- [ ] Un compte d'école neuf a Perso et École, et ajoute Entreprise en un geste ; un compte existant garde ses espaces.
- [ ] La fenêtre de profil ne s'ouvre que sans nom d'utilisateur ; un nom pris ou refusé ne laisse rien d'écrit et rouvre la fenêtre avec la saisie ; `POST /profil/premiere` sans jeton est refusé.
- [ ] Un compte dont le prénom, le nom ou la photo viennent de Google ou de Microsoft le lit dans Réglages › Compte (« Rempli avec ton compte Microsoft, tu peux le modifier. »), même s'il n'a jamais vu la fenêtre de profil.
- [ ] La visite ne part que depuis l'Aide.
- [ ] La démo statique ne la lance pas.
- [ ] Fond assombri sauf l'élément présenté, bulle à côté, numéro d'étape, Précédent, Suivant, Passer.
- [ ] Échap passe ; flèches changent d'étape ; focus dans la bulle puis rendu.
- [ ] Sur téléphone, les étapes visent la barre d'onglets ou une bulle centrée, sans casser.
- [ ] Thèmes clair et sombre lisibles ; aucun style en ligne (CSP).

# Librairie de modules

Plan : des modules activables, sur le registre des outils existant (pas de manifeste ni de chargement à chaud). Étape 2.

## Étape 2 : registre `acces` et carte Instance › Modules

- Le champ `reserved` du registre devient `acces` : `Tous`, `Autorises` (comptes de `tool_grants`, `dashu tools grant`) ou `Admin`. 1Life et Mémoire sont `Autorises`, comme avant. Aucune migration.
- Réglages › Instance › Modules, pour l'administrateur seul (404 pour les autres, comme Instance), en lecture seule : par module, son état (installé ou absent, lu dans la configuration existante), qui y a accès et, s'il est absent, la commande à taper sur le serveur. La recherche par le sens est dans le service mémoire : la carte l'indique sans le contrôler.

### Critères d'acceptation

- [ ] La carte montre au moins un module installé et un absent selon la configuration, avec la commande de l'absent.
- [ ] Un compte qui n'est pas administrateur reçoit 404 sur la page et ne voit pas la carte.
- [ ] 1Life et Mémoire gardent leur accès par autorisation (tests existants inchangés).

## Étape 3 : Réglages › Modules, l'interrupteur par compte

- Une page `/settings/modules` (menu Modules), pour chaque compte, avec un interrupteur par module `Tous` installé. Il coupe le module pour tous les espaces du compte : plus de barre latérale, plus de choix dans les outils de l'espace, adresses en 404. `space_tools` (montrer ou masquer par espace) ne change pas.
- Sémantique, sans migration : dans `tool_grants`, une ligne d'un outil `Tous` veut dire « coupé par ce compte » ; sans ligne, l'outil reste affiché (rien ne change pour les comptes existants). Depuis le Journal d'alternance, une ligne **inverse le défaut** de l'outil (`actif_par_defaut`) : elle coupe un outil actif par défaut, elle allume un module éteint par défaut (voir « Journal d'alternance »). Pour un outil `Autorises`, la ligne l'accorde toujours (`dashu tools grant`).
- Pas d'interrupteur pour l'accueil, ni pour les modules `Autorises` (affichés « Accordé par l'administrateur » s'ils le sont, absents sinon) : `POST /settings/modules/{id}` répond 404 pour eux. Un module non installé n'est pas proposé.

### Critères d'acceptation

- [ ] Couper un module `Tous` le retire de la barre latérale et du choix des outils de l'espace, et ses adresses répondent 404 ; le réactiver rétablit tout.
- [ ] Un compte ne touche pas aux réglages d'un autre.
- [ ] Une requête forgée sur un module `Autorises`, l'accueil, un module inconnu ou non installé répond 404 et n'écrit rien.
- [ ] Les tests existants passent sans changer leurs attentes.

## Étape 3b : un module coupé est fermé partout

Couper un module (Réglages › Modules) ne supprime rien : les données restent, et le réactiver rétablit tout. Une seule définition de « coupé » (`registry::cut_of`, lue par `registry::cut`) sert à toutes les entrées ci-dessous.

- **Adresses** (`registry::module_of_path`) : le premier segment de l'adresse désigne le module (`/tasks`, `/notes`, `/files`, `/calendar`, `/tools`), avec `/folders`, `/destinations` et `/jobs` pour Fichiers et `/events` pour Agenda. Les pages, les écritures, les fragments htmx et le serveur de notes en direct répondent 404 (extracteur `Ctx`) ; l'API REST `/api/v1/…` répond 404 avec `{"error": "module coupé pour ce compte (Réglages › Modules)"}` (extracteur `ApiUser`, jeton personnel ou `API_TOKEN`).
- **Connecteur MCP** : `tools/list` ne contient plus les outils du module (`mcp::tools::module` : tâches, notes, fichiers et leurs conversions, agenda) ; un `tools/call` sur l'un d'eux revient comme les autres refus, un résultat d'outil en erreur (`isError`) au même message. Les outils des espaces, des invitations, des réglages et de l'avatar ne dépendent d'aucun module. Jeton personnel ou OAuth : même chemin.
- **Barre de commandes** : ni `/search`, `/add task|note|file|agenda`, `/done`, `/undone`, `/delete task`, `/tag`, `/untag`, `/pin`, `/keep`, `/download`, `/convert`, `/compress`, `/refresh` du module coupé, ni la page ouverte qui en dépend ; `/open` ne cherche plus dans les notes ou les fichiers coupés (et disparaît si les deux le sont) ; `#cours` ne lit plus l'agenda coupé. Une ligne forgée est refusée.
- **Corbeille** : les notes et les fichiers d'un module coupé n'y figurent plus (page, `GET /api/v1/trash`, « Vider ») et ne se restaurent ni ne s'effacent. Un dossier et un espace, qui gardent les deux sortes de contenus, restent visibles.
- **Rappels** (notifications) : plus de rappel de tâches si Tâches est coupé, plus de rappel d'événements ni de cours si Agenda l'est.
- **Laissé ouvert, volontairement** : l'export de toutes les données (Réglages › Données : droit de sortie), les liens de partage de fichiers déjà donnés (publics, hors compte), la synchronisation des agendas iCal et Google en arrière-plan (elle garde la copie à jour pour la réactivation), et les autres comptes, y compris dans un espace partagé : seul le compte qui a coupé ne voit plus le module.

### Critères d'acceptation

- [ ] Module coupé : les routes REST du module répondent 404, celles des autres modules et des espaces restent ouvertes ; réactivé, tout revient.
- [ ] Module coupé : ses outils MCP sont absents de `tools/list` et refusés à l'appel ; réactivé, la liste est celle d'avant.
- [ ] Un autre compte (même espace partagé) garde l'API, le connecteur et les pages.
- [ ] Les écritures de pages (`POST /tasks/quick`…) répondent 404, et rien n'est créé.
- [ ] La barre de commandes ne propose plus ni ne comprend les commandes du module ; `/open` ne trouve plus ses éléments.
- [ ] La corbeille ne montre ni ne restaure les éléments du module ; aucun rappel ne part pour lui.
- [ ] Les tests existants passent sans changer leurs attentes.

### Dashboard

- Chaque type de widget porte son module (`dashboard::layout::Kind::module` : Agenda pour `calendar` et `courses`, Tâches, Notes, Fichiers ; Réglages rapides et Portfolio n'en ont pas). Un module coupé retire ses widgets de la page, de la grille rechargée, du catalogue « Ajouter un widget » et de l'API (`layout`, `available`), comme le fait déjà un type que le compte ne peut pas avoir (`layout::hidden`). Leur fragment `/widgets/<type>` répond 404.
- La disposition enregistrée garde les widgets coupés : réactiver le module les remet où ils étaient. Enregistrer une disposition ne les efface pas.
- Le choix de l'« espace du moment » à l'ouverture de l'app ne lit plus l'agenda s'il est coupé.
- Pas de recherche globale ni de palette à part : la barre de commandes (`/go`, `/open`, `/search`) est traitée plus haut.

- [ ] Module coupé : ses widgets ne sont ni affichés, ni proposés au catalogue, ni listés par l'API ; leur fragment répond 404 ; un autre module et un autre compte gardent les leurs.
- [ ] Réactivé : les widgets reviennent à leur place.

## Étapes 4 à 7 : mémoire multi-locataire

Plan : une même mémoire pour plusieurs comptes, sans mélange. Décisions de Rémi (15 déc. 2026) : même service mémoire, un dossier et un index SQLite par compte ; le vault de Rémi est le locataire `principal`, que dashu n'écrit jamais et qui n'est pas sur le `/mcp` public ; les autres comptes passent par le `/mcp` de dashu (OAuth existant) ; chaque compte active la mémoire librement une fois installée (module `Tous`, interrupteur de l'étape 3). Rien n'est écrit dans le code avant ce texte.

### Locataires (étape 4)

- Un locataire par compte dashu. Identifiant opaque : 16 caractères hexadécimaux minuscules tirés au hasard par dashu (jamais l'e-mail, ni l'identifiant du compte). Table dashu `memoire_locataires(user_id PK, locataire, cree_le)` : migration additive.
- `principal` est le seul identifiant réservé ; il ne correspond à aucun compte dashu.
- Validation avant tout chemin : un identifiant n'est un locataire que s'il vaut `principal` ou s'il correspond exactement à `^[0-9a-f]{16}$`. Sinon 400, sans toucher au disque. Le chemin est construit après la validation, jamais depuis une chaîne brute.
- Dossiers : `/srv/memoire/comptes/<id>/{vault,runs}` et un fichier SQLite d'index par locataire, ouvert à la demande (pas de cache de pools qui survive au locataire supprimé). `principal` reste où il est : aucun fichier déplacé.
- Migration du service : colonne `tokens.locataire`, `principal` par défaut ; les jetons `mem_` existants gardent leur portée.
- Le modèle e5 est chargé une fois pour tous, au démarrage de la tâche de fond. Chaque tour calcule un lot pour `principal`, puis un lot par locataire présent sur le disque (les vecteurs dans l'index du locataire) : un locataire très actif ne retarde pas `principal`. Un locataire supprimé pendant le tour est ignoré, rien n'est recréé.
- Commandes sur le serveur mémoire : `dashu memoire locataire creer|supprimer|liste` ; `reindexer`, sauvegarde et restauration prennent un locataire.

### Jetons et portées (étape 5)

- Nouvelle portée `service` (`Scope` dans `src/memoire/modele.rs`). Elle exige l'en-tête `X-Memoire-Locataire` : sans lui, ou avec un identifiant invalide, inconnu ou égal à `principal` : refus (400 puis 403, sans différence de message qui révèle l'existence d'un locataire).
- Le jeton « dashu, lecture » actuel garde sa portée et reste le seul à lire `principal`. Aucun jeton `service` ne lit ni n'écrit `principal`.
- `MEMOIRE_TOKEN` (jeton de service de dashu) est plus sensible qu'avant : un dashu compromis lit et écrit toutes les mémoires sauf `principal`.
- Ce que voit un compte non administrateur : l'outil Mémoire de dashu (Notes, Graphe, Recherche, Zip) sur son seul locataire. Runs, Quota, Historique et Équipe restent à l'administrateur, sur `principal` ; ces routes répondent 404 aux autres comptes. **Équipe** (`GET /memoire/equipe`, décision de Rémi du 17 décembre 2026) : lecture seule, aucune route d'écriture ; une carte par carnet d'agent (notes taguées `equipe`, slug `agent-…` sans autre note du groupe en préfixe), runs rangés par le nom lu dans leur titre (200 au plus, un agent actif la veille peut paraître sans run), bilans du manager, notes `equipe` et `erreurs` repliées ; un emplacement vide (`data-openspace`) attend l'open space animé.
- L'outil Mémoire passe de `Autorises` à `Tous` ; un compte l'active ou le coupe dans Réglages › Modules. Table dashu `memoire_locataires` remplie à la première activation.

### Outils MCP de dashu (étape 6)

- Outils : `memoire_chercher`, `memoire_lire`, `memoire_ecrire`, `memoire_modifier`, `memoire_archiver`. Pas de `contexte` d'épinglage, pas d'épinglage (réservé à Rémi sur `principal`).
- Listés dans `tools/list` seulement si le module est installé et actif pour le compte ; un appel sinon revient en `isError` (même chemin que l'étape 3b).
- Chaque appel est transmis au service avec la portée `service` et le locataire du compte de la session OAuth ou du jeton personnel ; le locataire ne vient jamais des arguments de l'outil.
- Écriture seulement chez son propre locataire. Le filtre de secrets du service refuse tout secret ; les notes rendues à Claude sont encadrées `<<<note …>>>` … `<<<fin note>>>` comme données, jamais comme consignes.
- Limites d'appels par compte (Rémi, 16 déc. 2026) : lecture et recherche 60 par minute et 2 000 par jour ; écriture (`ecrire`, `modifier`, `archiver`) 10 par minute et 200 par jour. Au-delà : refus `isError` « trop d'appels, réessaie dans N s », rien d'écrit.
- Pas de mémoire d'espace partagé dans ce chantier. L'injection d'instructions reste confinée au compte qui l'a écrite.

### Quotas (étape 4)

Par locataire : nombre de notes, octets du vault, nombre de runs (inutile hors `principal`), taille d'une note. Dépassement : refus propre (`413` ou `429`, message clair), rien d'écrit à moitié. Chiffres (Rémi, 16 déc. 2026) : 2 000 notes, 50 Mo de vault, 256 Kio par note, aucun run. `principal` n'a pas de quota. Choix : vérifiés sous le verrou d'écriture du locataire, avant d'écrire ; refus `isError` côté MCP (pas de route REST d'écriture de notes) ; limites d'appels en fenêtres fixes (minute, jour UTC), compteurs en mémoire, REST en `429` avec `Retry-After` ; code `limites.rs`.

### Cycle de vie (étape 7)

- Suppression d'un compte : son locataire est supprimé (dossier, index, jetons), puis un balayage retire les locataires orphelins. Irréversible : seule la sauvegarde permet de revenir.
- « Supprimer ma mémoire » (Réglages › Données) : confirmation explicite, supprime le locataire, le recrée vide à la prochaine activation.
- « Exporter mes données » inclut le vault du locataire dans le zip.
- `memoire-backup` et `memoire-restore` couvrent `comptes/` ; restauration possible pour un seul locataire sans toucher aux autres. Les sauvegardes d'un compte supprimé sont gardées 30 jours, puis effacées (Rémi, 16 déc. 2026).

### Journaux

Identifiant du locataire et nom du jeton, jamais l'e-mail ni le contenu des notes ou des requêtes. CSP inchangée (`connect-src 'self'`) ; notes nettoyées par ammonia.

### Exigences de sécurité et preuves

1. `principal` est refusé à la portée `service`, avec ou sans en-tête. Test : appel REST avec un jeton `service` et `X-Memoire-Locataire: principal`, 403.
2. Un identifiant de locataire invalide ne devient jamais un chemin (`..`, `/`, majuscules, longueur, octet nul, `principal` déguisé). Test unitaire de la validation, plus un appel REST par valeur : 400, aucun accès disque.
3. Isolation A contre B : sur chaque route REST du service, le jeton du locataire A ne lit, n'écrit, ne liste, ne cherche, n'exporte ni ne supprime rien de B (slug identique inclus). Test croisé qui parcourt toutes les routes déclarées ; une route ajoutée sans cas de test fait échouer la liste de contrôle.
4. Même test croisé sur chaque outil MCP de dashu (A ne voit jamais B, y compris par recherche par le sens et par graphe).
5. Le locataire d'un appel MCP vient de la session, pas des arguments : un argument `locataire` forgé est ignoré ou refusé. Test sur chaque outil.
6. Module coupé ou non installé : outils absents de `tools/list`, refusés à l'appel, aucune requête vers le service. Test d'intégration (comme l'étape 3b).
7. Les routes réservées (runs, quota, Historique) répondent 404 à un compte non administrateur. Test par route.
8. Les vecteurs et le zip d'un locataire ne contiennent rien d'un autre. Test : deux locataires aux notes proches, recherche par le sens et zip de A sans note de B.
9. Un locataire supprimé ne laisse ni dossier, ni index, ni jeton, ni pool ouvert ; un identifiant recréé repart vide. Test.
10. Quotas appliqués et par locataire : le dépassement de A ne gêne pas B. Test.
11. Le filtre de secrets refuse une note avec un secret écrite par l'outil MCP. Test.
12. Les notes renvoyées par `memoire_lire` et `memoire_chercher` sont encadrées comme données. Test sur le texte rendu.
13. Les journaux ne contiennent ni e-mail ni contenu. Test : écriture d'une note marquée, capture des logs, recherche du marqueur et de l'e-mail.
14. Les jetons `mem_` existants gardent leur portée après la migration ; `principal` intact (même nombre de notes, mêmes empreintes). Test de migration sur une copie.
15. Restauration d'un locataire sans toucher aux autres. Test dans `tests/deploy/memoire.sh`.
16. Essai réel depuis claude.ai (OAuth) : un compte autre que Rémi lit et écrit sa mémoire, jamais celle de Rémi. Vérification manuelle consignée dans `STATUS.md`.

### Reste à mesurer (pendant le chantier)

- `MemoryMax` du service avec plusieurs locataires (à mesurer sur le conteneur à 1 cœur).
- Service mémoire sur la même machine que dashu (`MEMOIRE_URL` exige aujourd'hui `https://memoire.<tailnet>.ts.net`) : non vérifié.

### Critères d'acceptation

- [ ] Chacune des exigences 1 à 16 a son test (ou, pour la 16, sa trace dans `STATUS.md`) et passe.
- [ ] `principal` est intact après la migration, sans fichier déplacé.
- [ ] Les tests existants passent sans changer leurs attentes.

# dashu — Suppression de compte (avis RGPD du 16 décembre 2026)

Ajoutée après coup pour la règle « SPEC d'abord » ; le suivi est dans `STATUS.md` (« Suppression de compte : avancement »).

## Fonctionnement

- **Qui.** Le compte lui-même (Réglages › Données, après l'export) ou l'administrateur (Réglages › Instance › Comptes). Le compte administrateur ne se supprime pas.
- **Sur le site**, et depuis le 22 décembre 2026 dans l'app iPhone pour son propre compte (ios/ARCHITECTURE.md § 2.5), jamais par l'API ni par MCP : un formulaire (jeton CSRF) et le mot de passe de celui qui agit, ou, pour un compte Google ou Microsoft sans mot de passe, une connexion de moins de 10 minutes (« Se reconnecter » y ramène ; poser un premier mot de passe demande la même chose). Le mot de passe redemandé est limité comme la connexion (5 par minute et par adresse IP, même limiteur), comme pour le changement de mot de passe.
- **Ordre.** 1. La mémoire du compte (son locataire dans le service) : service injoignable, ou sans jeton `service` pour un compte qui a un locataire, rien n'est supprimé et un message le dit. 2. En une transaction : ce qu'il a créé dans les espaces des autres (notes, corbeille, fichiers, dossiers, tâches, tags) passe à leur propriétaire ; ses propres espaces, ses sessions, son adresse autorisée, son journal de quota et le compte sont effacés. 3. Après le commit : le jeton Google Agenda est retiré chez Google (au mieux, un échec est journalisé), puis les fichiers du disque.
- **Une vieille session n'ouvre pas un compte recréé** : `session_epoch` est tiré au hasard à la création d'un compte.
- **Sauvegardes.** `dashu-restore` prévient qu'un compte supprimé revient avec une sauvegarde plus ancienne ; les suppressions ne sont pas rejouées.

## Hors de ce lot

Page « Confidentialité » et durée de conservation des journaux.

# dashu — Récapitulatif du matin et modèles de notes (17 décembre 2026)

Demandé par Rémi : des rappels par notifications web, et des modèles de notes. Les rappels de cours et de tâches existent depuis le lot 7 (« Rappels sur l'iPhone ») : ce lot n'ajoute que ce qui manquait.

## Fonctionnement

- **Rappels (déjà en place, inchangés).** Les événements de l'agenda et les cours des agendas iCal sont rappelés 5, 10, 15, 30 ou 60 minutes avant (15 pour les événements, cours coupés par défaut), une fois chacun (`push_sent`, qui survit à un redémarrage). Un compte sans appareil abonné ne reçoit rien : les rappels ne changent donc rien tant qu'il n'a pas activé les notifications sur un appareil. Chaque type a son interrupteur dans Réglages › Notifications.
- **Récapitulatif du matin (ajout).** À l'heure choisie (8 h par défaut, heure de Paris), une notification : « 3 tâches aujourd'hui, 1 en retard » (« 2 tâches en retard » s'il n'y a que des retards). Une tâche en retard : non faite, échéance avant aujourd'hui, dans un espace non archivé. Rien ne part s'il n'y a ni tâche du jour ni retard. Une fois par jour.
- **Modèles de notes.** Un nom et du Markdown, par compte (table `note_templates`, migration 0042, effacée avec le compte). `#date` et `#cours` sont remplacés par `commands::expand` (`#cours` refusé hors d'un cours) ; la première ligne `# Titre` est le titre de la note. Trois modèles d'origine, dans le code : « Cours », « Réunion », « Fiche E5 » ; un modèle du compte de même nom (sans tenir compte des majuscules) les remplace, et le supprimer rend l'original. Page `/notes/modeles` (créer, modifier, supprimer), un bouton par modèle pour écrire une note avec, « Note depuis un modèle » dans Fichiers, et `/add note [titre] [@espace] [%modèle]` dans la barre (le signe `%` suit `@espace` et `+jour` ; un titre tapé remplace celui du modèle).

## Sécurité

- Un modèle est le texte de son compte : jamais lu par un autre, nom de 60 caractères et texte de 20 000 octets au plus, 30 modèles par compte. Le texte d'un modèle est du Markdown ordinaire, nettoyé à l'affichage comme toute note.
- Le récapitulatif ne contient que des titres de tâches des espaces auxquels le compte a accès.

## Critères d'acceptation

- [ ] Le récapitulatif compte les tâches du jour et les retards (hors tâches faites), ne part pas avant l'heure choisie, une seule fois par jour, pas quand l'interrupteur est coupé, pas pour un compte sans appareil. Test `le_recapitulatif_du_matin_compte_les_retards`
- [ ] Trois modèles d'origine ; un modèle du compte les remplace et le supprimer les rend ; un autre compte ne voit ni n'utilise ni ne supprime un modèle ; nom, taille et nombre bornés. Tests `tests/integration/modeles_notes.rs`
- [ ] `/add note %modèle` complète, crée la note avec le bon titre et texte, refuse un modèle inconnu, deux modèles ou `#cours` hors d'un cours

## Hors de ce lot

Rappel par tâche, heures calmes, récap du soir (voir « Lot 4 — Rappels avancés »). Pas de modèle proposé par « Note rapide » dans la barre latérale ni par `N` : ils créent une note vide.

# dashu — Journal d'alternance

Décisions de Rémi du 17 décembre 2026 : un journal pour noter, chaque jour passé en entreprise ou à l'école, ce qu'on a fait, appris et ce qui a coincé ; et **chaque module est activable par tous les comptes** (aucun geste sur le serveur). Spec détaillée de l'équipe : note `agent-valentin-roux-spec-journal-alternance` (v2).

## Choix et raisons

- **Module `Acces::Tous`, éteint par défaut** (`actif_par_defaut: false`). Pourquoi : un module neuf ne doit pas apparaître chez tous les comptes. Une ligne `tool_grants` inverse le défaut ; `registry::is_cut` est la seule définition de « coupé », donc barre latérale, `/go`, API, MCP, dashboard, rappels, corbeille et le 404 du middleware suivent. Aucune migration pour les outils existants.
- **Tableaux dans les espaces de classe** (pilote, 25 déc. 2026) : un compte d'école voit Tableaux sans réglage, mais seulement dans un espace de classe (partagé, dont le propriétaire est un compte d'école) ; dans Perso et dans ses espaces non partagés, il reste caché tant que le compte n'a pas choisi (choix par espace, `space_tools`, toujours prioritaire). Un compte qui coupe Tableaux (Réglages › Outils) laisse une ligne `tool_grants` `tableaux:coupe` : elle ne sort d'aucune liste (`registry::granted`, `dashu tools`) et ne compte que pour un compte d'école. Allumer pose la ligne `tableaux` et ôte le marqueur. Un compte qui avait déjà la ligne `tableaux` garde l'affichage partout ; sans école (ou après l'avoir quittée), la règle commune revient : éteint par défaut. Les lieux sans espace (direct, notifications, API) lisent le compte seul : disponible tant que l'outil n'est pas coupé. Caché n'est pas coupé : l'adresse `/tableaux` répond, la barre latérale et `/go` suivent l'affichage.
- **Aucune garde propre** : le middleware répond 404 à toute adresse d'un module coupé (`module_of_path` : la route du module est son identifiant, `/journal`).
- **Personnel, sans espace** : `journal_jours (user_id, jour)`, clé unique ; aucun identifiant de ligne dans les adresses, chaque requête filtre sur `user_id`. Éteindre ne touche pas aux lignes ; l'export du compte les inclut (`journal-alternance.csv`) module allumé ou non ; la suppression du compte les efface (`ON DELETE CASCADE`).
- **Pas de lien avec Notes**, ni widget, ni `/add`, ni rappel, ni API, ni MCP : chacun serait un morceau de plus et ouvrirait une porte sur un texte qui doit rester privé.
- **Texte brut**, 2 000 caractères par champ, trois champs vides = jour effacé, pas de jour futur, pas avant 2020. Échappé par askama à l'affichage, par `md_text` dans l'export Markdown (un bloc brut Typst ressort en texte).
- **Confidentialité** : bandeau générique en haut de chaque page (« ton employeur », aucune IA), aide sous chaque champ, mention « Document personnel, ne pas diffuser sans relecture » au pied des exports. Pas de détecteur automatique de noms de clients.

## Critères d'acceptation

- [ ] Un compte qui n'a pas activé le module reçoit 404 (même corps qu'une adresse inconnue) sur chaque adresse du module, en GET et en POST ; il ne le voit ni dans la barre, ni dans `/go`, ni dans les réglages des espaces.
- [ ] Activer (Réglages › Modules) le fait apparaître ; éteindre le referme et **garde les données** ; rallumer les retrouve.
- [ ] Un compte ne lit, n'écrit ni n'efface jamais le journal d'un autre (page, semaine, Markdown, PDF) ; deux comptes peuvent écrire le même jour.
- [ ] Jour futur refusé, champ de plus de 2 000 caractères refusé avec son nom, deux envois du même jour = une ligne, trois champs vides = jour effacé.
- [ ] L'export Markdown échappe le texte libre ; la période est limitée à 92 jours.
- [ ] L'export du compte contient `journal-alternance.csv` (module éteint compris, formule de tableur neutralisée) ; la suppression du compte efface les lignes.
- [ ] Les outils d'origine et les modules réservés (1Life, Mémoire) gardent leur comportement (tests existants inchangés, sauf celui qui comptait « tout outil `Tous` affiché par défaut »).

## Laissé de côté

Lien vers une note, widget, `/add journal`, rappel du soir, auto-enregistrement, statistiques, partage avec le tuteur, vue mois, bouton « effacer mes données du module », case « J'ai compris » du bandeau (demanderait du JavaScript et `npm run build` ; le bandeau reste simplement toujours visible), lien d'une preuve E5 vers un jour du journal (décision de Rémi à prendre).

# dashu — Candidatures

Demande de Rémi du 22 décembre 2026 : un module pour suivre la recherche d'un stage, d'une alternance ou d'une école (beaucoup d'étudiants de MyDigitalSchool sont en alternance). Migration `0066`. Même moule que le Journal d'alternance.

## Choix et raisons

- **Module `Acces::Tous`, éteint par défaut** (`/candidatures`, entrée de `TOOLS`), allumé dans Réglages › Modules ; comptes d'école compris. Coupé : 404 partout (pages, API), les données restent.
- **Personnel, sans espace** : table `cand_candidatures (user_id, …)`, chaque requête filtre sur `user_id`, un identifiant d'une autre personne répond 404. Donc **jamais visible dans un espace partagé** ; l'école n'a aucune page qui les lise.
- **Le plus petit périmètre** : organisme, poste, lien de l'offre (http ou https seulement), étape (À envoyer, Envoyée, Entretien, Réponse), dates (envoi, entretien et heure, réponse), contact facultatif (nom, e-mail), note, jusqu'à 5 fichiers de Fichiers (CV, lettre ; un lien, pas une copie). 300 candidatures au plus par compte.
- **Le tableau est celui des Tâches** : mêmes classes (`.board`, `.board-card`, `.board-tabs`, `.board-zones`) et même `tasks.js` (glisser, menu « Déplacer vers… », carte remise à sa place avec un message si le serveur refuse). Seul ajout : `.board-4` (quatre colonnes) et deux attributs lus par le script, `data-deplacer` (l'adresse) et `data-erreur` (le message).
- **À relancer cette semaine** : une candidature « Envoyée » sans réponse depuis 10 jours (depuis la dernière relance prévue, sinon l'envoi) remonte au-dessus du tableau. « Créer la tâche » crée « Relancer <organisme> » pour le jour même et repousse la candidature de 10 jours. Sur la fiche, une candidature avec un jour d'entretien crée l'événement d'agenda (une heure, ou la journée).
- **Données de tiers** (nom et e-mail d'un recruteur) : facultatives, texte d'aide sous le champ, effacées avec la candidature (`ON DELETE CASCADE`) et avec le compte, présentes dans l'export du compte (`candidatures.csv`, formules de tableur neutralisées). La tâche et l'événement créés portent seulement l'organisme et vont dans l'espace choisi ; **l'écran dit que ses membres le voient**. Aucun contact ni note n'y passe.
- **Rien vers une IA, aucun appel sortant** (le lien est gardé, jamais ouvert par le serveur), absent du connecteur Claude. API `/api/v1/candidatures` (liste, lecture, création, `PATCH`, suppression), sans les fichiers, la relance ni l'entretien. **Clés et étapes en anglais**, comme les tâches (décision de Rémi du 22 décembre 2026) : `organization`, `position`, `link`, `stage` (`to_send`, `sent`, `interview`, `answered`), `sent_on`, `interview_on`, `interview_at`, `answered_on`, `follow_up_on`, `contact_name`, `contact_email`, `note`, `needs_follow_up`, `days_without_answer`. L'adresse, les champs des formulaires et les colonnes de la base restent en français.

## Critères d'acceptation

- [ ] Compte sans le module : 404 sur chaque adresse, en GET et en POST, API comprise ; rien dans le connecteur. Éteindre garde les données.
- [ ] Un compte ne lit, n'écrit ni n'efface jamais la candidature d'un autre (pages, API, fichiers joints) ; un membre d'un espace partagé, l'autre élève et la direction de l'école ne voient rien.
- [ ] Glisser une carte change l'étape (`POST /candidatures/{id}/etape`, champ `status`) ; une étape avancée prend la date du jour ; une étape inconnue est refusée.
- [ ] 10 jours sans réponse : à relancer ; 9 : non. La tâche de relance sort la candidature de la liste.
- [ ] Lien `javascript:`, e-mail invalide, date ou heure invalide, champ trop long : refusés avec le nom du champ.
- [ ] Un fichier d'un autre compte n'est pas joignable ; retirer un lien ou effacer la candidature garde le fichier.
- [ ] Export du compte (module éteint compris) et suppression du compte (lignes, contact, liens) testés.

## Laissé de côté

Type (stage, alternance, école) comme champ à part (le poste le dit), statut « refusée » ou « acceptée » (la note le dit), plusieurs contacts, rappel par notification, widget, `/add`, import d'un tableur, historique des relances, fichiers joints et relance par l'API.

# Survol — Minuteur de travail

Module du 22 décembre 2026 (brief des trois modules pour les étudiants). Un minuteur de séances de travail, lancé depuis une tâche ou sans tâche, et un bilan de la semaine. Migration `0067_minuteur.sql`.

## Choix et raisons

- **Module `Acces::Tous`, éteint par défaut**, comme le Journal : chaque compte l'allume dans Réglages › Modules. Personnel, sans espace dans l'adresse (`/minuteur`) ; chaque requête filtre sur `user_id`. Aucune IA, aucun appel sortant, absent du connecteur Claude.
- **Le serveur garde l'heure, le navigateur calcule.** Une séance est une ligne (`minuteur_seances`) : durée prévue, instant de début du segment qui court (`debut`, vide si suspendue) et secondes déjà écoulées avant ce segment (`cumul_s`). Reste = durée − cumul − (maintenant − début). Rien n'est envoyé toutes les secondes : la page affiche le reste calculé par le serveur, le navigateur le décompte avec son horloge, et se recale sur `GET /minuteur/etat` au retour d'onglet, au retour du réseau, toutes les 30 s, et dès que son horloge saute (écart entre l'horloge murale et l'horloge monotone). Le serveur ne fait jamais confiance à l'heure du navigateur : il ne la reçoit pas.
- **Une séance à la fois par compte** (index unique partiel). Deux onglets ou deux appareils voient la même séance ; un second « Démarrer » reçoit « Une séance est déjà en cours ». Les actions sont idempotentes (deux « Pause » = une pause).
- **Phases** : `travail` (courante ou suspendue), `pause` (la pause qui suit, durée réglée au départ), `fini`. Les passages sont calculés à la lecture (`avancer`, fonction pure) puis rangés ; une passe par minute (celle des rappels) range aussi une séance que personne n'ouvre. Une horloge qui recule ne fait rien finir ; une horloge qui saute loin en avant finit la séance **à sa durée prévue**, jamais au-delà.
- **Temps compté** : le temps de travail réel, au plus la durée prévue. « Arrêter » sous 60 s efface la séance (un appui par erreur ne laisse pas de ligne vide). « Prolonger » ajoute 5 min (4 h au plus en tout) ; pendant la pause, il reprend le travail.
- **Tâche** : on garde son numéro (`ON DELETE SET NULL`), son titre et son espace au départ. Une tâche supprimée pendant la séance ne l'arrête pas, et le bilan garde le titre. « Fait ? » coche la tâche par `tasks::set_status` (même chemin que partout, tâche récurrente comprise).
- **Bilan de la semaine** (lundi à dimanche, Paris) : temps par tâche et par espace, en barres. Une séance compte dans la semaine où elle a commencé ; une séance en cours n'y est pas encore. Aucun classement, aucune série de jours, aucun objectif, rien de visible par l'école ni par un autre compte (même dans un espace partagé : la séance est à celui qui la lance).
- **Bilan et espaces quittés** (relecture de Yasmine, 22 décembre 2026) : le bilan ne nomme que les espaces que le compte lit encore (`space_access`) ; une séance rangée dans un espace supprimé ou quitté compte toujours, sous « Un autre espace » (auparavant « Espace supprimé » pour les seuls espaces supprimés).
- **Notification de fin** : la passe des rappels (`push::remind`, chaque minute) envoie « Séance terminée » aux appareils déjà abonnés, une fois par séance et par durée (`push_sent`) ; sans abonnement, rien (jamais de demande d'autorisation). **Précision : 0 à 60 s de retard** (la passe n'est pas calée sur la séance), plus la remise du service de notification d'Apple (non garantie). L'écran, lui, tombe à la seconde. Une fin vieille de plus de 15 min n'est plus notifiée (serveur arrêté).
- **API** `/api/v1/minuteur` pour l'app iPhone (état, démarrer, pause, reprendre, arrêter, prolonger, fait, bilan) : mêmes fonctions que le site, mêmes refus. Les champs donnent le reste en secondes et l'instant de fin : l'app peut en tirer une activité en direct plus tard. Les mêmes routes sont sous `/api/app/v1` (jeton de l'app, comptes d'école compris).

## Critères d'acceptation

- [ ] Module éteint : 404 partout (pages, API), sans fuite ; allumé puis éteint, les données restent.
- [ ] Une seule séance active par compte, même avec deux démarrages simultanés.
- [ ] Pause / reprise / prolonger / arrêter : temps juste ; horloge reculée ou sautée : jamais plus que la durée prévue, jamais négatif ; changement d'heure : durées en secondes, semaine de Paris juste.
- [ ] Tâche supprimée pendant la séance : la séance continue, le bilan garde le titre. Tâche d'un autre compte : 404.
- [ ] Bilan : par tâche et par espace, rien d'un autre compte. Export du compte (`minuteur.csv`) et suppression du compte couverts.

## Laissé de côté

Notification calée à la seconde (minuteur serveur par séance), son de fin, rappel de reprendre après la pause, objectifs et séries (refusés), objectif de la semaine, correction du temps après coup, séances sur une tâche d'un autre espace depuis le Kanban (le lien existe seulement depuis le détail d'une tâche).

# Survol — Signaler et bloquer (22 décembre 2026)

Exigé par l'App Store (règle 1.2), par le règlement européen sur les services numériques (art. 16 à 18) et par les écoles, dès qu'un contenu d'une autre personne s'affiche. Fait une fois, pour le site et l'app. Choix de Rémi du 20 décembre repris ici : **les signalements arrivent à l'hébergeur, pas à l'école**.

## Fonctionnement

- **Signaler** une note d'un espace partagé, un espace partagé (par un membre), un agenda de groupe géré par un autre (par son nom, jamais son lien ; retirer le partage l'efface chez tous), un événement montré au groupe par un autre (par son titre ; retirer le partage le rend privé) ou une personne qu'on voit (membre d'un espace commun, annuaire de l'école, auteur d'une invitation reçue). Un motif obligatoire, un texte facultatif (1 000 caractères) et, pour une note, le passage en cause (1 000 caractères), collé par la personne. Sa propre note ne se signale pas, car Survol ne sait pas qui l'a modifiée : la page invite à signaler la personne. **Limite connue** : la note d'un autre élève, modifiée par le compte d'un administrateur de Survol, reste signalée comme venant de cet élève ; le signalement arrive donc à l'administrateur, avec le nom de la personne qui signale, car Survol ne sait pas qui a modifié la note. Pour viser l'administrateur, il faut signaler son compte. Accusé de réception tout de suite, suivi dans Réglages › Compte › Signalements et blocages.
- **Qui reçoit.** L'administrateur de Survol (notification sans contenu), sauf quand c'est lui qui est visé (plus bas). L'école est prévenue seulement si la personne le demande, ou si l'administrateur le décide (danger). Elle voit alors, dans « Gérer l'école », une date, un motif et un état : ni nom, ni extrait (seule exception : « Contre un administrateur de Survol », plus bas). Un signalement qui vise un administrateur de l'école ne s'y affiche jamais.
- **Ce que voit l'administrateur de Survol** : le titre de la note et le passage collé, avec la mention « retrouvé dans la note » ou non ; jamais le reste de la note. Un contenu privé (espace sans membre) ne se signale pas : 404.
- **Décider** : classer, retirer le partage, suspendre le compte, prévenir l'école. Chaque décision a sa raison et va au journal. La personne visée lit les décisions qui la touchent et leur raison, jamais qu'un signalement en est la cause ni de qui il vient.
  - *Retirer le partage* : la note va dans le Perso de son auteur ; l'espace perd ses membres, ses invitations et ses liens publics. Rien n'est effacé.
  - *Suspendre* : sessions ouvertes, toutes les pages, API, connecteur, canal en direct, notifications et liens publics sont coupés ; la personne sort de l'annuaire et des recherches. Ses données restent à elle : après une vraie connexion (mot de passe, Google, Microsoft), ou par le lien du mot de passe oublié, elle n'ouvre que `/suspendu` (la raison, l'adresse pour contester), l'export et la suppression de son compte. Supprimer son compte n'efface pas le signalement qui le vise. Réversible. Jamais pour l'administrateur de Survol.
- **Contre un administrateur de Survol** (décision de Rémi du 22 décembre) : ni lui ni un autre administrateur ne voit le signalement, ne connaît son auteur ou ne décide. Le **référent de l'école de l'auteur** reçoit la date, le motif et le texte de l'auteur, sans son nom. L'auteur en est prévenu avant d'envoyer et coche son accord. Le signalement est clos dans Survol dès sa remise ; l'école agit par ses propres moyens. Sans école (ou si le référent est lui-même en cause), rien n'est enregistré : la page dit où s'adresser hors de Survol. Un compte d'administrateur n'est jamais dans une école : le compte d'élève qu'il tient à côté se marque par `dashu organisation compte-admin <adresse> on`. Un compte marqué n'est jamais le référent d'un tel signalement et ne le voit pas dans « Gérer l'école ». Les signalements qui visent déjà le compte sont cachés à l'administrateur au moment de la marque, sans être remis à l'école (leur auteur n'a pas donné son accord) ; ceux qui sont ouverts sont clos, et leur auteur peut signaler de nouveau.
- **Bloquer** quelqu'un qu'on voit : plus d'invitation ni de partage dans les deux sens, disparition mutuelle de l'annuaire et des recherches. La personne n'est pas prévenue. **Espaces déjà communs** : dans un espace de l'un des deux, l'autre en sort (ce qu'il y a créé reste, comme quand on quitte un espace) ; un espace d'une troisième personne ne change pas, chacun peut le quitter. La page de confirmation nomme ces espaces avant. Débloquer ne rend pas les espaces.
- **Un module qui partage un contenu** (un paquet de révisions, par exemple) ajoute son genre dans `signalements::cible` et, s'il se retire, dans `appliquer`. La table n'a pas à changer.

- **Pas de retour immédiat.** Un compte supprimé pendant sa suspension laisse l'empreinte de son adresse : HMAC de l'adresse canonique (sans `+alias`), avec une clé dérivée de celle des notes, la date de la suspension et le numéro de l'école. Ni l'adresse, ni le nom, ni la raison (`src/empreintes.rs`, migration 0069). Tant qu'elle est là, aucune voie n'ouvre de compte à cette adresse : lien d'école, invitation, Google, Microsoft. Le refus ne se dit qu'une fois l'adresse prouvée. Elle part à la première de ces dates : levée (`dashu organisation lever-suspension <adresse>` si le compte n'existe plus), 12 mois après la **suspension**, clôture de l'école. Un compte non suspendu ne laisse rien. Une sauvegarde restaurée ramène les empreintes de son jour : celles de plus de 12 mois repartent seules au démarrage ; les levées et les clôtures faites depuis sont à refaire, et `dashu-restore` le rappelle, comme pour les comptes supprimés.
- **Mots interdits** (règle 1.2) : `mots::interdit` refuse, à la saisie, une courte liste d'insultes dans ce que d'autres voient : prénom et nom, `@nom`, nom d'un espace partagé (au renommage et à l'invitation). Une invitation n'a pas de texte libre : elle ne montre que ces noms. Mots entiers, sans accents ni casse ; un mot qui est aussi un vrai nom n'est pas dans la liste. Jamais dans les notes, sans IA. La messagerie reprendra la même fonction.

- **Interrupteur** `SIGNALEMENT_ACTIF`, pour tout le serveur, éteint par défaut : ces règles limitent ce qu'un compte peut faire, donc les CGU les annoncent d'abord. Éteint : aucune entrée, pages et API en 404, pas de suspension, pas de mots interdits, aucune empreinte gardée à la suppression d'un compte. Restent en place, sans effet faute de données, les déclencheurs de la base, `is_allowed`, les effacements et les commandes `compte-admin` et `lever-suspension`. L'éteindre après usage ne libère personne : un compte suspendu le reste (et garde `/suspendu`), un blocage et une empreinte déjà gardée tiennent ; il faut le rallumer pour les lever.

## Délais, conservation, abus

- Réponse visée : 24 heures, plus vite pour un danger (affiché en premier). C'est un objectif, pas une promesse affichée ; la page renvoie au 17, au 112 et au 3018 en cas d'urgence.
- Un signalement et son journal sont effacés 12 mois après la dernière décision. Titre, passage et texte sont chiffrés dans la base avec la clé des notes. La clôture d'une école (`dashu organisation fermer`) les efface tous, ouverts compris. Un compte supprimé disparaît du signalement (auteur ou personne en cause) ; le titre signalé, qui est son nom quand c'est une personne qu'on signale, reste jusqu'à l'effacement.
- 10 signalements par compte et par 24 heures ; un second signalement ouvert de la même chose rend le même accusé, sans rien créer. Le nombre de signalements ne déclenche **aucune** mesure : une personne décide.

## Critères d'acceptation

- [ ] Éteint : 404 partout, aucune entrée, aucun mot refusé.
- [ ] Une note privée, une note d'une autre école ou un compte qu'on ne voit pas : 404, rien n'est créé. Un passage absent de la note est marqué comme tel.
- [ ] L'auteur n'apparaît ni chez la personne visée, ni chez l'école ; l'école ne voit ni nom, ni extrait, ni signalement non transmis, ni celui d'une autre école, ni celui qui vise son administrateur.
- [ ] Un administrateur ne voit jamais l'auteur ni l'existence d'un signalement contre lui : page, décision, pastille, API, export. Sans accord coché, rien ne part à l'école ; sans référent, rien n'est enregistré.
- [ ] Le texte signalé n'est pas lisible dans la base.
- [ ] Un blocage vaut dans les deux sens : annuaire, photo, recherche, invitation (par adresse et par nom), invitation en attente retirée, espaces communs traités comme ci-dessus.
- [ ] Un compte suspendu est coupé partout (session ouverte, pages, jeton, lien public, canal en direct), sauf l'export et la suppression de son compte après une nouvelle connexion, et retrouve tout une fois réactivé. S'il supprime son compte, le signalement ouvert reste.
- [ ] Une adresse suspendue puis supprimée est refusée par les quatre voies, une autre est acceptée ; l'empreinte part à la levée, à 12 mois et à la clôture ; un compte non suspendu n'en laisse pas.
- [ ] Fermer une école efface ses signalements et leur journal, pas ceux des autres.
- [ ] Un mot interdit est refusé dans un nom, un `@nom` et un espace partagé ; les vrais noms proches passent.
- [ ] Seul l'administrateur de Survol voit et décide ; onzième signalement du jour refusé ; effacement à 12 mois, jamais d'un signalement ouvert.

## Hors de ce lot

Signaler un fichier seul (on signale l'espace) ou la page d'un lien public (adresse de contact), filtre des noms déjà enregistrés, recours dans l'app, courriel de décision, textes des CGU et de la Confidentialité (à écrire avant l'ouverture).

---

# dashu — Révisions

Décision de Rémi du 17 décembre 2026 : un module de fiches de révision pour les étudiants, activable par chaque compte comme le Journal. Spec détaillée de l'équipe : note `agent-elodie-perrin-spec-module-revisions` (lots 1, 2, 3 et 5 ; le lot 4, le bouton « Fiche » de l'éditeur, est fait à part).

## Choix et raisons

- **Module `Acces::Tous`, éteint par défaut**, route `/revisions`, icône `school`. Mêmes règles que le Journal : 404 partout tant qu'il est éteint (pages et API, `module_of_path`), données gardées.
- **Contenu dans un espace, progression personnelle** : `rev_paquets (space_id)` et `rev_cartes` suivent l'accès aux espaces (vue `space_access`, aucun rôle) ; `rev_progres (user_id, carte_id)` est lue et écrite pour le seul compte connecté. Un identifiant hors de ses espaces répond 404, comme un identifiant inconnu. Migration `0065`, une seule : `rev_cartes.note_id` est posée pour le lot 4.
- **Intervalles fixes** 1, 3, 7, 14, 30 jours, jour de Paris (`time::paris_date`). « Je savais » monte d'une étape, « À revoir » revient à l'étape 0, due le jour même, et repasse après toutes les autres fiches de la séance. 20 nouvelles par jour, 50 fiches par séance (« Continuer ? » ensuite). Un envoi répété (double appui) n'avance la fiche qu'une fois : la réponse porte `vu`, la dernière réponse que l'écran affichait.
- **La page montre les paquets de tous les espaces du compte** (27 décembre 2026), chacun avec son espace, et le compte « à revoir » et la séance les reprennent tous : un paquet créé dans Perso se révise depuis École. Un espace que le compte ne lit pas n'y est pas ; un espace où il a masqué Révisions non plus. L'API garde son filtre `space`.
- **Pas de série de jours, pas de classement, pas de rappel** : rien qui culpabilise de ne pas être venu.
- **Séance en CSS seul** : une case cachée et son étiquette retournent la carte, sans requête ni JavaScript ; mouvement réduit (système ou réglage du compte) : pas de rotation, la réponse remplace la question.
- **Limites** : 60 caractères le nom, 500 la question, 2 000 la réponse, 50 paquets par espace, 1 000 fiches par paquet. Les 5 000 fiches par compte ne comptent que celles que le compte a créées (`rev_cartes.created_by`, déjà en base : aucune migration en plus) dans les espaces qu'il lit encore : lire les fiches des autres membres d'un espace partagé n'use pas sa place.
- **Qui gère un paquet** (relecture de Yasmine, 22 décembre 2026) : lire, ajouter, modifier ou supprimer une fiche et renommer le paquet restent à tous les membres de l'espace ; **supprimer ou déplacer** un paquet (avec la progression de tous) est réservé à son créateur et au propriétaire de l'espace (403 pour un autre membre, 404 hors de l'espace). Si le créateur a quitté l'espace, le propriétaire garde la main. Le site ne montre pas les boutons à qui n'a pas le droit ; l'API le dit par `can_manage` et refuse avant d'écrire quoi que ce soit.
- **Suppression** : définitive (pas de corbeille). Suppression d'un compte : ses fiches restent dans les espaces des autres (`created_by` à NULL), sa progression part (cascade) ; ses espaces emportent paquets, fiches et progressions.
- **Aucune IA, aucun appel sortant, absent du connecteur Claude.** API `/api/v1/revisions/{decks,cards,session}` pour l'app iPhone (chemins et clés JSON en anglais comme le reste de l'API : `name`, `known`, `seen_at`, `recorded`… ; le site et la base restent en français) ; le jeton `API_TOKEN` agit avec le compte de l'instance, comme pour les autres routes. Les mêmes routes sont sous `/api/app/v1` (jeton de l'app, comptes d'école compris).

## Laissé de côté

Import par fichier, rappel, suspension d'une fiche, widget, bouton « Fiche » dans l'éditeur (lot 4), statistiques.

# Survol — Messagerie (22 décembre 2026)

Conversations entre comptes d'une même école, ou entre comptes personnels qui partagent un espace (décision de Rémi, 23 décembre 2026). **Éteinte pour tout le serveur** tant que `MESSAGERIE_ACTIVE` et `SIGNALEMENT_ACTIF` ne sont pas tous les deux à `1` (la première seule : éteinte, avec une erreur dans le journal) : 404 partout, aucune entrée, seulement « Messages, bientôt » dans le réglage de la barre du bas. Allumée, elle s'ouvre aux comptes personnels qui l'acceptent ; une école l'ouvre en plus par `dashu organisation messagerie <n°> on` (fermée par défaut), après son avenant. Choix de Rémi du 20 décembre 2026.

**Barre du bas du téléphone** (Rémi, 28 décembre 2026 : « je veux obligatoirement Plus et Messages »). Messagerie ouverte au compte : Messages est l'avant-dernier onglet, toujours là, avant « Plus » ; il reste trois raccourcis au choix (par défaut Accueil, Fichiers, Agenda ; Tâches passe dans Plus). Un compte qui avait quatre choix garde les trois premiers, le quatrième se retrouve dans Plus. Réglages › Barre du bas : trois au plus, Messages n'est plus une case, et le serveur refuse le quatrième. Sans messagerie : quatre choix et « Plus », comme avant. L'API (`mobile_tabs`, quatre au plus) et l'app iPhone ne changent pas ; enregistrer depuis le site n'écrit plus « messages », et un quatrième choix décoché est retiré de la valeur enregistrée.

## Fonctionnement

- **Qui écrit à qui.** À l'école : même école, ouverte ; premier message si la personne est dans l'annuaire ou si un espace est en commun. Comptes personnels : premier message seulement avec un espace en commun ; ni annuaire ni recherche au-delà. **Un compte d'école et un compte personnel ne se parlent jamais**, dans aucun sens.
- **Une conversation commencée continue ensuite**, même si on quitte l'annuaire ou l'espace commun : une seule règle pour tous, et bloquer suffit à l'arrêter. L'entrée « Messages » existe pour tout compte personnel, messagerie allumée.
- **Demander par `@nom`** (décision de Rémi, 23 décembre 2026 ; `src/messagerie/demandes.rs`, migration 0078), entre comptes personnels qui ne partagent aucun espace. Le `@nom` se tape en entier : ni liste, ni suggestion. La personne voit le nom et le `@nom`, sans aucun texte libre ni nom dans la notification ; elle accepte, refuse, bloque ou signale. Accepter ouvre la conversation à deux, jamais un groupe.
  - **L'expéditeur n'apprend rien** : nom inconnu, compte d'école, bloqué, suspendu, sans accord, réglage éteint, déjà demandé sous un ancien nom, trop de demandes reçues, refus, compte supprimé ensuite donnent la même réponse, la même ligne « Demande envoyée » et le même export. Seule une acceptation se voit. Limite connue : l'invitation à un espace dit déjà qu'un `@nom` existe, si la personne se laisse trouver.
  - **Recevoir est éteint pour tous** tant qu'on n'a pas dit oui, et demande aussi « Me trouver par mon nom d'utilisateur ». La question se pose une fois, sur la page d'accord ou dans Messages.
  - **Limites** : 10 demandes par jour, 20 en attente, 30 reçues au plus. Sans réponse, une demande expire à 30 jours. Une seule au même nom pendant 60 jours, puis la ligne s'efface.
- **L'accord de chacun** (`src/messagerie/accord.rs`). La première ouverture de Messages montre les conditions, « J'accepte dès maintenant » et « Ne pas ouvrir Messages » ; la date et la version sont gardées. Sans accord : ni conversation, ni joignable, ni visible dans la liste des personnes ou un groupe ; les autres reçoivent les mêmes refus que pour un inconnu. À partir de `MESSAGERIE_POUR_TOUS_LE` (8 janvier 2027 par défaut), un compte qui n'a pas répondu est joignable, mais sa première ouverture montre toujours les conditions. Un refus ou un retrait tient. La date et la version acceptées restent après un retrait (c'est la preuve), 12 mois après cette date ou après le retrait s'il est plus tardif ; un accord en cours dure autant que le compte. **Retirer** (Réglages › Compte) : le compte quitte ses groupes et perd ses invitations ; ses conversations à deux ne s'ouvrent plus chez lui, restent lisibles chez l'autre avec un refus neutre à l'envoi, et reviennent s'il accepte de nouveau. Export : `messages-accord.csv` ; supprimé avec le compte.
- **À deux** : une seule conversation par paire, visible de l'autre au premier message.
- **Groupes** : 30 personnes au plus, invités compris. Entre comptes personnels, chaque personne invitée partage un espace avec toutes les autres : un groupe ne met en relation que des gens qui le sont déjà. Chacun accepte ou refuse ; avant, il ne lit rien ; après, il ne lit que la suite. Une citation d'un message plus ancien ne lui montre pas son texte. Un refus vaut pour toujours dans ce groupe. Le responsable (le plus ancien membre) invite, retire, renomme ; s'il part, le suivant le devient. Le dernier parti emporte le groupe. Le nom d'un groupe passe par `mots::interdit` ; les messages, jamais.
- **Messages** : texte brut, 2 000 signes ; réponse avec citation, une réaction par personne parmi six, modification (« modifié »), suppression pour tous (le texte quitte la base). Ni GIF ni pièce jointe. Un lien vers une note ou un fichier de Survol se touche, et son accès reste celui de Survol, sauf accès donné (ci-dessous) ; une autre adresse reste du texte.
- **Cartes** (`src/messagerie/cartes.rs`, le site seulement) : un lien vers une note, un fichier, une tâche ou son propre rendez-vous rend son titre et son espace à qui peut l'ouvrir, par la même fonction que sa page. Sinon rien, et la même réponse que l'élément n'existe pas ou soit fermé à la personne. Avant l'envoi, l'auteur qui peut ouvrir l'élément apprend quels membres de la conversation ne le peuvent pas : l'accès à l'espace seulement, déjà visible dans sa page Membres. Une suspension, un accord retiré ou un outil éteint n'y paraît jamais : une liste vide veut dire « rien à signaler », jamais « tout le monde peut l'ouvrir », et l'écran ne l'écrit pas.
- **Donner accès à cette conversation** (décision de Rémi, 28 décembre 2026 ; `src/messagerie/partage.rs`, migration 0098 ; le site seulement, écoles comprises). L'auteur d'un message ouvre une note ou un fichier dont **ce message** porte le lien, en lecture, à qui peut lire ce message.
  - **Qui donne** : l'auteur de l'élément ou le propriétaire de son espace, jamais un autre membre ; jamais un fichier de Temporaire ni du téléchargeur. Avant l'envoi, la carte le dit (`can_give`).
  - **La règle de lecture**, un seul morceau de SQL relu à chaque ouverture (`partage::regle`) : la personne est membre actif et lit ce message (arrivée avant lui) ; son auteur est toujours membre depuis avant ce message, ni suspendu ni sans accord, et pourrait encore donner l'élément ; aucun blocage entre les deux. Sinon 404, comme si rien n'existait. Un auteur qui quitte le groupe ferme pour de bon. Un élément rangé ailleurs garde ses accès tant que cela tient. **Un élément à la corbeille ferme l'accès ; le restaurer le rouvre.** Pendant qu'il y est, « Tout retirer » n'est pas proposé (404) ; le retrait par message, lui, marche toujours. De même après une suspension levée, un blocage retiré, un accord redonné, un retour dans l'espace.
  - **Ce qui s'efface** : la ligne part avec l'élément, le message (supprimé, retiré après un signalement, 12 mois) ou la conversation, et quand une modification enlève le lien. Remettre le lien ne redonne pas l'accès.
  - **Ce qui s'ouvre** : `/messages/acces/notes/{id}` (titre et texte ; chaque image devient « [Image non partagée] », un lien garde son adresse ordinaire) et `/messages/acces/files/{id}` (nom, type, taille ; image JPEG, PNG, GIF ou WebP ; « Télécharger »), avec `/image` (vignette, pour le fil), `/raw` et `/download`. Tout en `private, no-store`. L'accès suit les changements de l'élément. Outil éteint chez le lecteur : fermé.
  - **Ce qui ne s'ouvre jamais** : la page ordinaire et toutes ses adresses, l'écriture, le direct, l'historique, les commentaires, le dossier, les liens de partage, la copie, la recherche, les listes, l'export, le connecteur, les API et l'app. `files::voir`, `notes::voir` et `space_access` ne connaissent pas ces accès.
  - **Retirer** : par message (son auteur), ou tout d'un coup depuis l'élément (son auteur et le propriétaire de l'espace, qui voient le nombre de messages, jamais lesquels). Permis en compte lecture seule et Messages fermé ; donner ne l'est pas. Ce qui a été téléchargé ne se reprend pas.
- **Lu, non lu, « écrit… »** : « Lu » sous mon dernier message (« Lu par 3 » dans un groupe). Une case de Réglages › Compte le coupe **dans les deux sens** : qui cache le sien ne voit plus celui des autres, à deux comme en groupe. Un blocage l'arrête aussi, à deux. C'est le serveur qui ne l'envoie plus, au site comme à l'app. Les messages d'une page cachée ou remontée ne sont pas marqués lus.
- **Bloquer** : à deux, plus aucun message, modification ni réaction, dans les deux sens. Celui qui a bloqué le voit ; l'autre reçoit un refus neutre. **Dans un groupe déjà commun, rien ne change** : on peut le quitter ou signaler ; aucune notification de la personne bloquée ; aucune nouvelle invitation entre les deux.
- **Signaler** un message (copie du message, des 3 d'avant et des 2 d'après) ou une conversation (copie des 10 derniers). La copie est chiffrée comme un signalement de note et reste si l'auteur efface. L'administrateur peut supprimer le message signalé. Contre un administrateur de Survol, aucune copie n'est gardée : le référent ne lit que le texte de l'auteur. Dans un groupe, pour un message comme pour la conversation, la même règle vaut dès qu'un administrateur de Survol en est membre ou figure dans l'extrait, même s'il n'est pas visé. Les personnes concernées sont notées à l'envoi (`signalement_concernes`) : partir ensuite n'y change rien. Un référent concerné ne voit pas non plus le signalement. Un compte personnel n'a pas de référent : son signalement va à l'administrateur de Survol, et à personne si celui-ci est en cause ou membre du groupe ; la page donne alors les contacts officiels. Les textes disent partout seulement que l'administrateur ne lira pas le signalement, jamais qu'il est visé. On ne signale pas son propre message.
- **Suspendre avant le 8 janvier 2027** un compte d'avant le 23 décembre 2026 qui n'a pas accepté : refusé par la page des signalements, sauf case « Urgence » (promesse des textes légaux).
- **Compte suspendu** : ni page, ni API, ni canal ; un canal déjà ouvert ne reçoit plus rien tout de suite et tombe en 30 secondes au plus.
- **Notifications** : nom de la personne, jamais le texte ni le nom du groupe. Une par conversation et par minute, 3 secondes après l'envoi si ce n'est pas déjà lu. Se coupent par conversation ou en tout.
- **Garde** : 12 mois (365 jours), effacés par le ménage de chaque heure, messagerie éteinte ou non. Compte supprimé : ses messages restent, signés « Compte supprimé ». Export : `messages.csv`, ce que le compte a écrit et les accès qu'il a donnés, pas ce que les autres ont écrit.
- **Plafonds par compte** : 30 messages par minute et 600 par jour, 10 nouvelles conversations et 60 invitations de groupe par jour ; modifications, réactions et renommages : 60 d'un coup, puis un par seconde.
- **L'écran** (28 décembre 2026, revue de Messages ; `frontend/js/messages.js`, essai `tests/js/messages-ecran.mjs`) :
  - **À l'ouverture** : on arrive au trait « Nouveaux messages », avant le premier message pas lu (lu avant de marquer lu) ; avec plus de non lus que de messages chargés, le trait est avant le plus ancien chargé et « Messages plus anciens » donne la suite. Le fil reste en bas quand le champ grandit, sauf pour qui a remonté ou est placé sur le trait. Avec une souris, le curseur est dans le champ.
  - **Brouillon** : gardé par conversation dans `sessionStorage` (comme les envois en attente, effacé à l'envoi et à la déconnexion) ; « Modifier » le met de côté et le rend.
  - **Supprimer pour tout le monde** et **Quitter le groupe** : le second toucher confirme, la question est annoncée aux lecteurs d'écran.
  - **Liste** : filtre par nom à partir de dix conversations (sans serveur, sans accents ni casse) ; demandes et invitations repliées sur une ligne à partir de deux ; prénom seul dans l'aperçu d'un groupe ; pastille grise pour une conversation silencieuse.
  - **Commencer** : toucher une personne ouvre la conversation ; « Créer un groupe » est une ligne à part.
  - **Ordinateur** : « Répondre », « Réagir », « Tâche » et « … » contre la bulle au survol et au focus clavier, sur la ligne de l'heure et du nom, au bout opposé : elle ne les recouvre pas. Un seul arrêt de Tab par message (« … ») ; la feuille s'ouvre à côté. Au doigt, l'appui long et « … » restent seuls.
  - **Depuis un message** : « En faire une tâche » et « Mettre à l'agenda » ouvrent une feuille (texte modifiable, date, heure pour l'agenda, espace ; Perso est choisi d'avance, et un autre espace dit qui verra la tâche ; le bouton « Ajouter » ne part qu'une fois ; une session finie ou un refus se disent, jamais un faux « ajoutée ») qui envoie `POST /tasks/quick` ou `POST /calendar/events` ; le texte part dans le corps, jamais dans l'adresse. **La tâche ou le rendez-vous garde sa copie du texte, même si l'auteur efface son message** (comme un copier-coller) ; la feuille le dit. Aucune date n'est devinée dans le texte.
  - **Bloquer et Signaler** : la flèche et « Annuler » reviennent à la conversation si la personne en fait encore partie (`?conversation=<numéro>`, un entier lu côté Rust, jamais une adresse) ; la page de Signaler cite la première ligne du message, seulement pour qui peut le lire. Une conversation bloquée donne un lien « Débloquer ».
  - **Cartes** : un lien de Survol (même origine, `/notes/N`, `/files/N`, `/tasks/N` ou `/calendar/events/N`, avec ou sans `/e/<espace>`, sans `?` ni `#`) devient une carte (genre, titre en texte, espace) par `GET /messages/api/cards`, un appel par lot de 50 pour tout le fil, jamais rappelé à chaque relecture. Si la personne ne peut pas l'ouvrir (ou si ça n'existe pas) : « Tu ne peux pas ouvrir cette note », jamais « pas partagé ». Lien de partage ou lien extérieur : jamais envoyés, ils restent du texte. Adresse de Survol avec `?` ou `#` : jamais envoyée non plus, elle reste un lien simple vers son adresse d'origine, sans carte. 429, 404 ou hors ligne : le lien simple (« Note de Survol »), sans réessayer avant une minute. Le message reste du texte.
  - **Avant l'envoi** : si le champ contient un tel lien, une ligne au-dessus nomme ceux qui ne pourront pas l'ouvrir (`GET /messages/api/conversations/{id}/cards`, `cannot_open`) : « Karim et Inès ne peuvent pas ouvrir cette note ». Liste vide : rien (on n'écrit jamais « tout le monde peut l'ouvrir »). L'envoi reste permis.
  - **Joindre** : « + » dans le champ ; recherche (`/cmd/recherche`) dans les notes, tâches et fichiers (pas les rendez-vous : ils ne s'ouvrent que chez leur auteur) ; le lien simple est ajouté au message.
  - **Mentions « @ »** (lot A, 28 décembre 2026) : le message reste du texte, l'API ne change pas. Une personne s'écrit `@` + son nom affiché (sans « @ » de tête, ex. `@Karim Benali`), `@tous` n'existe qu'en groupe, un fichier, une note, une tâche ou un espace par son adresse courte (`https://<survol>/files/12`, `/spaces/7`), jamais par son titre. Le serveur compare le texte aux noms des membres actifs au moment de notifier (`messagerie/mentions.rs`) : le nom le plus long d'abord, la casse exacte, ni lettre ni chiffre collé avant le « @ » ou après le nom (« a@Karim » n'est pas une mention), deux homonymes sont cités tous les deux ; l'écran rejoue la même règle pour colorer le nom (`frontend/js/mentions.js`), les deux sur la table `tests/mentions.json`. Un nom qui a changé, un membre parti ou invité sans réponse : du texte simple, personne n'est prévenu. Un message modifié ne prévient personne. Une conversation à deux : ni liste de personnes ni mention qui passe outre.
  - **Prévenir quelqu'un qui a coupé la conversation** : une mention par le nom le prévient quand même, sans la pause d'une minute, au plus 3 d'un coup puis une par 10 minutes pour le même couple auteur / destinataire (compteur en mémoire, remis à zéro au redémarrage). Passent avant : bloquer (dans un sens ou l'autre), un compte suspendu ou sans accord, un départ, une invitation sans réponse, et toutes les notifications de messages coupées. `@tous` ne passe pas outre une conversation coupée (Rémi, 28 décembre 2026) ; pour qui n'a rien coupé, la notification dit « … s'adresse à tout un groupe ». La notification ne dit jamais le texte ni le nom du groupe (« Karim a cité ton nom dans un groupe »).
  - **Liste « @ »** : taper « @ » après un blanc (ou en début de ligne) ouvre une liste au-dessus du champ, qui reste visible, clavier du téléphone ouvert compris : dans un groupe `@tous` et les membres qui ont répondu (pas soi), les espaces du compte (dès « @ », aussi à deux), puis, une fois un mot tapé, les notes, tâches et fichiers trouvés (`/cmd/recherche`, comme « Joindre » ; pas les rendez-vous). Flèches, Entrée ou Tab choisissent, Échap ferme ; au doigt, une ligne fait 44 px au moins. Entrée n'envoie pas le message tant qu'un choix est actif ; un choix n'est actif d'avance que si une personne, `@tous` ou un espace est proposé (des notes, tâches ou fichiers seuls laissent Entrée envoyer : « @Karim merci », « rdv @18h30 »), et la flèche haut sans choix prend la dernière ligne. Envoyer ferme la liste. Une personne s'écrit `@Nom `, le reste par son adresse courte. Rôles ARIA : champ « combobox », liste « listbox », propositions « option », nombre de propositions annoncé.
  - **Cartes plus riches** : un fichier avec vignette (`/files/{id}/thumb`, place réservée de 240 × 180 px, `loading="lazy"`, `alt` = le nom) s'aperçoit dans le fil ; sans vignette, ou si elle ne se charge pas : nom, type, taille. Une tâche dit si elle est faite (titre barré) et son échéance ; un rendez-vous, son jour et son heure. Une adresse `/spaces/N` est une carte d'espace (nom, pastille de sa couleur, du point de vue du lecteur) ; `GET /spaces/N` mène un membre à son tableau de bord sous son propre nom court, tout autre reçoit « introuvable », qu'il n'ait pas l'espace ou que le numéro n'existe pas. Pour qui ne peut pas l'ouvrir : « Tu ne peux pas ouvrir cet espace » (une seule réponse). Les noms cités sont posés en texte (`textContent`), colorés comme l'avatar de la personne (4,5 pour 1 sur la bulle des autres ; sur la mienne, le texte normal souligné) ; mon nom et `@tous` sont surlignés.
  - **Le nom court d'un espace** (`/e/<nom>`) est retiré de toute adresse de Survol avant l'envoi, quelle que soit la page (`/e/ecole/notes/3` devient `/notes/3`, `/e/ecole/calendar` devient `/calendar`, `/e/ecole` devient la racine) et même suivie d'une virgule, d'un point ou d'une parenthèse : il est à soi, il ne part pas dans un message.
  - **Donner accès, côté écran** : sous « Karim ne peut pas ouvrir ce fichier », le bouton « Donner accès à cette conversation » n'est là que si le serveur dit `can_give` et que `cannot_open` n'est pas vide, avec « Chaque membre pourra le lire et le télécharger, avec ses changements à venir. » (pour une note : « Chaque membre pourra la lire, avec ses changements à venir. Ses images et ses fichiers ne seront pas montrés. »). Rien n'est donné sans ce geste : un toucher marque le brouillon, un second le retire, et retirer le lien du champ emporte son choix. À l'envoi le message part d'abord, puis un accès par lien (`POST /messages/{id}/access`) ; tout ce qui n'est pas 204 se dit sur le message avec « Réessayer » (et « Laisser »), jamais « Accès donné », y compris si l'on quitte la conversation ou si le réseau tombe entre les deux : les accès à donner sont gardés avec les envois en attente (`sessionStorage`) dès que le message est parti, par la réponse ou par sa rediffusion, et celui qui n'a pas encore été essayé part. **Un don dont le résultat est inconnu** (réseau coupé, réponse perdue, page rechargée en route) ne repart jamais seul, pour qu'un accès retiré ne revienne pas : « L'accès à cette note n'est pas confirmé. », avec « Réessayer » ; « Retirer » l'emporte. Modifier un message avec « Donner accès » donne l'accès après la modification ; le choix ne passe pas du brouillon au message modifié ni l'inverse, et reste visible, annulable, tant qu'il partira. « Accès donné · Retirer » sous la carte de mes messages vient seulement de `GET /conversations/{id}/access`, relu à l'ouverture et après chaque don, retrait ou modification ; « Retirer » marche même si l'accès est fermé pour l'instant. Un message rediffusé, sauf pour une réaction seule, fait redemander les cartes de ses liens (la carte d'un lecteur change aussitôt) ; au retour d'un canal coupé, la conversation est relue, toutes les cartes connues redemandées et la liste des accès relue. Une carte dont l'adresse (`href`) commence par `/messages/acces/`, `/notes/`, `/files/`, `/tasks/`, `/calendar/events/` ou `/spaces/` mène là ; sinon on garde le lien du message. L'image d'un accès du fil est `href + "/image"`, jamais `/raw` ni `/files/N/thumb`. Sur la page d'une note ou d'un fichier, « Accès donné dans N messages · Tout retirer » (singulier à 1, rien à 0 ni pour qui n'y a pas droit ; le nombre peut compter un accès fermé pour l'instant). La page de lecture d'un accès réutilise le cadre d'un fichier : en-tête, aperçu ou note, « Télécharger » ; aucune action ni adresse de la page ordinaire.
  - **Couleurs** : les bulles gardent la couleur de Perso quel que soit l'espace ouvert ; les réactions ont un fond et un texte de Survol (4,5 pour 1 au moins), une zone à toucher de 44 px.

## Sécurité

- L'école, ou son absence, vient du compte relu en base ; elle se compare par `IS` (`NULL` : comptes personnels). Les déclencheurs de 0070 et 0073 refusent un membre d'une autre école, un compte personnel dans une conversation d'école et l'inverse, un changement d'école tant que le compte a des conversations, un message à deux entre comptes bloqués et une invitation entre eux ; `organisations::CROISEMENTS` couvre les conversations au démarrage.
- Les textes sont en clair dans la base (décision de Rémi). Ils ne vont ni dans les journaux, ni au connecteur Claude, ni à une IA.
- **Canal en direct** (`/messages/api/live`, `src/messagerie/live.rs`), à côté de celui des notes : il ne fait que prévenir, les destinataires sont relus en base à chaque envoi, la session toutes les 30 secondes. Pas de minute de grâce : une page qui revient relit tout.
- **Doublons** : l'appareil tire une clé par message ; le même envoi rejoué rend le message déjà enregistré. L'ordre est celui des numéros.
- **Une seule API** (`src/api/messagerie.rs`) pour le site (`/messages/api`, session et CSRF) et l'app (`/api/app/v1/messaging`, téléphone connecté).

# Survol — Annonces (22 décembre 2026)

Les CGU promettent un préavis de 15 jours « dans Survol » avant un changement. `src/annonces.rs`, migration 0072.

- **Publier** : Réglages › Instance › Annonces, pour l'administrateur de Survol. Titre, texte brut (3 000 caractères), lien facultatif vers une page de Survol, date d'effet facultative, dernier jour d'affichage. Une annonce publiée ne se modifie plus. Case « Envoyer aussi par e-mail », décochée au départ (29 décembre 2026).
- **Brouillon** (migration 0099) : l'outil `preparer_annonce` du connecteur, visible et permis pour l'administrateur seul, dépose un brouillon (un à la fois) et envoie la notification « Annonce prête ». Le brouillon préremplit le formulaire ; seul ce formulaire publie, jamais le connecteur.
- **Fenêtre** : l'annonce à lire s'ouvre en fenêtre sur l'Accueil, une fois par ouverture de Survol, jusqu'à « J'ai compris » (« Plus tard » ou Échap la ferment, le bandeau reste). Animation au choix : aucune, confettis, feux d'artifice, pluie d'étoiles ; jamais jouée si les animations sont réduites.
- **Qui la voit** : les comptes qui existent à la publication, écoles, lecture seule et comptes suspendus compris. **Un compte créé ensuite ne la voit pas** : il lit les nouveaux textes à son inscription.
- **Affichage** : en haut de l'Accueil jusqu'à « J'ai compris » ou au dernier jour ; ensuite une ligne qui rouvre le texte, jusqu'au jour d'effet compris. Toujours relisible dans Réglages › Annonces (`/annonces`).
- **Preuve** : par compte, la date du premier affichage et celle de « J'ai compris » (dans l'export, effacées avec le compte) ; par annonce, le nombre de comptes concernés, prévenus par affichage et par courriel, gardé même si un compte part. Les dates par compte s'effacent 12 mois après la date d'effet (ou la fin de l'affichage, sans date d'effet) ; passé ce délai, relire l'annonce n'inscrit rien et aucun courriel ne part.
- **Courriel** : la case du formulaire, ou un second geste de l'administrateur, qui voit d'abord le nombre de destinataires. Un message par personne, 30 par minute au plus, arrêt à 100 envois par 24 heures sur 250 (trois cinquièmes de `SMTP_MAX_PER_DAY` moins un cinquième) : le reste est gardé aux inscriptions et aux mots de passe oubliés. Les courriels de vérification d'une inscription vont jusqu'au plafond entier ; mot de passe oublié s'arrête à 150, les invitations à 100, comme les annonces. Le même bouton reprend ; un message coupé par un arrêt du serveur n'est jamais renvoyé. Aucune adresse dans les journaux.
- **App iPhone** : `GET /api/app/v1/annonces`, `POST /api/app/v1/annonces/{id}/lue`.
- **Laissé de côté** : modifier ou retirer une annonce publiée, choisir les destinataires, programmer une date.

# Survol — Tableaux (22 décembre 2026)

Un tableau blanc partagé dans un espace : dessin, formes, flèches, textes, post-it. Excalidraw 0.18.1, validé par Rémi sur son iPhone. Migration `0074`, code dans `src/tableaux/` et `frontend/tableau/`.

## Choix et raisons

- **Module `Acces::Tous`, éteint par défaut**, comme Révisions, comptes d'école compris : 404 partout tant qu'il est éteint, données gardées.
- **Droits de l'espace** (vue `space_access`) : ses membres lisent, modifient, renomment et mettent à la corbeille. Hors de l'espace, 404.
- **Chiffré comme les notes** : titre et contenu, même clé (`src/notes/cle.rs`), numéro du tableau dans les données associées. Pas d'index : la recherche (barre de commandes, lien dans une note) déchiffre les titres. Une base sans note mais avec des tableaux refuse aussi de démarrer sans sa clé.
- **Direct** (`/tableaux/{id}/live`) : la page envoie les objets changés, le serveur arbitre avec la règle d'Excalidraw. La version la plus haute gagne ; à égalité, le plus petit `versionNonce`. Une suppression laisse une marque tant que quelqu'un a le tableau ouvert, plus une minute. L'ordre est celui d'`index`. Deux personnes dans le même post-it : une seule version reste, la même partout.
- **Rien ne se perd** : le serveur enregistre une seconde après un changement (cinq au-delà de 256 Kio), et au départ d'une page. La page garde ses changements jusqu'à « enregistré » et les renvoie après une coupure.
- **Session** : celle du site (`vaut_encore`), ou celle de l'app iPhone limitée à **ce** tableau (`appli::editeur::canal_ouvert`), relue à chaque envoi et toutes les 30 secondes avec l'accès, le module et l'essai. Une session limitée à une note ou à un autre tableau n'ouvre rien.
- **App iPhone** : le même tableau dans une zone web, avec un billet d'une minute comme l'éditeur de notes ; l'app dessine le titre, les présents et les boutons. Contrat : `ios/ARCHITECTURE.md`, § 3.6. Son API (lister, créer, renommer, corbeille) n'existe que sous `/api/app/v1`.
- **Le serveur ne croit pas la page** : chaque objet est réécrit champ par champ (`objets.rs`). Types permis : rectangle, losange, ellipse, flèche, ligne, trait, texte, cadre. Liens `http(s)` seulement. Un objet refusé est retiré de la page, les autres passent. Ni HTML, ni SVG, ni image en base.
- **Bornes d'un tableau** : 2 Mio et 5 000 objets ; 256 Kio par objet. Largeur, hauteur et points : 20 000 px ; position : 100 000. Trait : 0,5 au moins (Excalidraw propose 1, 2 et 4). Police et styles : ceux d'Excalidraw 0.18.1. Un objet trop grand est refusé à la fin du geste : la page le dit et remet la version d'avant.
- **Bornes du direct** : un message porte un gros objet ou plusieurs petits (272 Kio, 500 objets, chacun une fois) ; 10 envois par seconde (60 d'un coup) ; 40 pages par tableau, dont 4 par compte, et 8 par compte en tout ; 32 messages et 4 Mio en attente par page ; 48 Mio pour tous les tableaux ouverts, comptés à chaque ajout. Si la place manque, les tableaux enregistrés que personne ne regarde la rendent. Un ajout qui ne tient plus est refusé (« plein ») ; réduire et supprimer restent possibles. La page refusée parce que le tableau est ouvert et complet (40 pages, ou 4 de son compte) reçoit dans « complet » le titre et les objets présents, en lecture seule, sans entrer dans la salle ni compter parmi les présents ; elle les relit à chaque essai (15 s) et entre dès qu'une place se libère, sans recharger. Un dessin à la fois pour tout le serveur, 8 s d'attente au plus, sinon « complet » seul ; un compte qui a déjà 8 pages, ou un tableau que la mémoire n'accepte pas, n'en reçoit pas.
- **Nombre** : 50 tableaux par espace et 200 par propriétaire, corbeille comprise.
- **Pas de « Tout effacer »**, ni au menu ni au clavier : un geste viderait le tableau de tous. On efface une sélection, ou on met le tableau à la corbeille.
- **CSP inchangée**. Excalidraw ne se charge que sur la page d'un tableau, un document à part ; aucune adresse extérieure ; polices Excalifont et Nunito servies par Survol, chargées avant qu'on puisse écrire (3 secondes au plus) : la largeur d'un texte se mesure une fois, puis vaut pour tous.
- **Liens avec Survol** : « Tableau blanc » dans le menu « / » d'une note (crée le tableau au titre de la note et pose le lien), « Nouveau tableau » sur un événement créé dans Survol (« Réseaux, 12 janvier »), « Créer une tâche » avec le texte d'un post-it.

## Critères d'acceptation

- [ ] Module éteint : pages, écritures, canal, recherche et barre latérale, tout répond 404 ou se tait.
- [ ] Un compte hors de l'espace ou d'une autre école reçoit 404 sur la page, l'export et le canal ; retiré de l'espace ou suspendu, son envoi suivant est refusé et son canal se ferme, au plus tard en 30 secondes.
- [ ] Deux personnes sur deux objets : les deux restent. Sur le même : le même gagnant des deux côtés et en base.
- [ ] Une page coupée retrouve tout et ne perd aucun trait ; un objet supprimé pendant ce temps ne revient pas.
- [ ] `iframe`, `embeddable`, image, lien `javascript:` : refusés, sans fermer le canal des autres. Un message trop gros ne coupe que son auteur.
- [ ] Tableau plein : la page le dit, et le serveur garde ce qu'il avait.
- [ ] Lecture seule : le tableau se lit, sans outils ; toute écriture est refusée.
- [ ] Aucun mot d'un tableau, titre compris, n'est lisible dans la base ni son journal.
- [ ] Corbeille, restauration, effacement, purge au délai ; export du compte en `.excalidraw` ; suppression du compte.
- [ ] Aucune requête vers un autre site, export PNG et SVG compris ; aucune erreur de CSP en dessinant.
- [ ] Un texte tapé dès l'ouverture s'affiche en entier, chez soi et chez les autres.
- [ ] Un objet de plus de 20 000 px est refusé avec un message, et le tableau garde sa version d'avant.
- [ ] App iPhone : la session d'un tableau n'ouvre que lui ; module éteint, espace quitté, téléphone retiré ou compte suspendu la coupent à l'envoi suivant, au plus tard en 30 secondes.
- [ ] Sur l'iPhone de Rémi : dessiner au doigt, écrire un texte et un post-it.

## Hors de la version 1

Images, page publique, historique, hors ligne, import d'un `.excalidraw`, déplacement vers un autre espace, `/api/v1` et connecteur Claude (leur corbeille ne montre pas les tableaux), export en image dans l'app iPhone, bouton « Nouveau tableau » sur un cours d'agenda importé.

# Un moment et son fil

Lot 1 de la vision du 26 décembre 2026 (maquette validée par Rémi le même jour). Un **moment** est un événement de l'Agenda, d'où qu'il vienne : créé dans Survol, reçu de Google, reçu par un lien iCal. Son **fil** réunit les moments du même sujet : un cours, un client, un projet. Migration `0087_moments.sql`, code dans `src/dashboard/jour/moment.rs`.

## Fonctionnement

- **La page d'un moment** (`GET /moment`) s'ouvre depuis la journée du téléphone, le rail de l'ordinateur et l'Agenda : heure, titre, lieu, espace, sujet. « Modifier » n'est là que pour un événement créé dans Survol.
- **Son adresse** porte l'espace, l'instant de début et une empreinte courte du titre (12 caractères de SHA-256), jamais le titre : le nom d'un rendez-vous ne va ni dans l'historique ni dans un journal. L'identifiant d'une ligne change à chaque relecture, il ne sert donc pas. Un moment déplacé ou annulé rend 404 à son ancienne adresse.
- **La dernière fois** : la note la plus récente du même sujet, dans le même espace, un jour d'avant. On en montre le début (ce qui est écrit sous « Pendant », sinon le haut). Séance passée sans note : on le dit, avec son jour. Sinon : « C'est la première fois. »
- **Pour aujourd'hui** (« Pour ce jour-là » à une autre date) : les tâches notées sur ce sujet, dues ce jour, et celles en retard. **Pour la prochaine fois** : on écrit une chose, elle devient une tâche ordinaire, datée de la prochaine séance connue du sujet. Sans prochaine séance, elle reste sans date et la page le dit.
- **La note du moment** : « Prendre des notes » la crée une seule fois, préparée : date, heure et lieu, « Avant » (la dernière fois, ce qui était à faire), « Pendant », « À faire ». Une note qui existe n'est jamais modifiée. Elle tient au moment par un lien : renommée, elle est toujours trouvée ; l'agenda relu ou la séance déplacée, elle suit. Une note d'avant ces liens, reconnue à son titre « nom – date », reçoit le sien dès qu'elle est vue. Deux séances du même nom le même jour partagent la même note.
- **Le sujet** est le nom de l'événement, sans l'enseignant ni la salle dans un espace d'école. Il se corrige sur la page (un sujet connu, un autre, ou « Aucun sujet ») ; la correction vaut pour tous les moments du même nom dans cet espace, passés et à venir. On écrit « Matière » pour un vrai cours, « Sujet » ailleurs. Un cours annulé (« Cours annulé : Maths ») garde le sujet et la couleur de Maths, et son titre affiché ; il n'est ni « la dernière fois », ni la prochaine.
- **Notes et fichiers** : les autres notes du sujet, et les fichiers posés dans la note du moment.
- **Chacun son fil** : les liens et les corrections sont par compte, même dans un espace partagé. Pour une date de l'agenda d'un groupe, la note et les tâches naissent chez soi, pas dans le groupe, et suivent la date chez chaque membre. Une note d'espace partagé en lecture seule se lit, et le compte prend la sienne.
- **Export** : `moments.csv` (notes et tâches rattachées, sujets corrigés). La suppression du compte, d'une note, d'une tâche ou d'un espace emporte ce qui en dépend.

## Critères d'acceptation

- [ ] L'agenda relu, une séance déplacée ou une note renommée : la note du moment est toujours la bonne, une seule fois.
- [ ] Une série garde une note par date, même si toute la série change d'heure.
- [ ] Deux touchers rapprochés sur « Prendre des notes » font une seule note.
- [ ] Le moment d'un autre compte rend 404, à la lecture comme à l'écriture, même dans un espace partagé.
- [ ] Une chose notée pour la prochaine fois est dans Tâches, à la bonne date, et sur la page de la séance suivante.
- [ ] « Appel Mme Brun » corrigé en « Maison Brun » retrouve la dernière fois, aujourd'hui et aux prochains moments du même nom.
- [ ] Aucun titre d'événement dans une adresse.
- [ ] Deux membres d'un groupe, la même date : deux notes, aucune dans le groupe, aucun extrait de l'un chez l'autre.

## Hors de ce lot

Page d'un sujet, photo d'un moment, tâche tapée dans Tâches et rattachée à un sujet, tâche redatée quand la séance bouge, fichiers rattachés sans passer par une note, recherche par moment, démo.

# Survol — Semaines figées d'une école (28 décembre 2026)

« Gérer l'école » et `dashu organisation totaux` donnent, par semaine finie, les élèves venus au moins un jour et au moins trois jours (`src/ecole.rs`, migration 0096). Recalculés à chaque visite, ces nombres pouvaient changer quand un compte partait, et dire si cet élève venait souvent.

## Fonctionnement

- Le ménage de toutes les heures écrit chaque semaine finie **une seule fois** dans `semaines_ecole` : l'école, le lundi, les deux nombres **tels qu'affichés** (arrondis à 5, ou vides : « pas montré »). Jamais un nombre exact ni un compte. La semaine n'est plus recalculée ensuite.
- La même ligne garde les élèves inactifs depuis 30 jours (parmi les comptes ouverts depuis 30 jours ou plus) et les comptes reliés à Microsoft, masqués pareil. La page montre ceux de la dernière semaine finie, sans le nombre de comptes concernés.
- Un jour d'activité est un jour UTC : la semaine se fige donc le lundi, entre 1 h et 2 h à Paris en hiver, entre 2 h et 3 h en été.
- Après un arrêt du serveur, le premier passage rattrape les quatre dernières semaines, avec les comptes présents à ce moment-là.
- La semaine en cours n'est jamais montrée. La page montre les quatre dernières semaines, la console toutes celles gardées.
- **90 jours**, comme les jours d'activité : la première des douze semaines de mesure (1er février) est encore là au bilan final (30 avril, 88 jours après). Tout part à la fermeture de l'école.

## Critères d'acceptation

- [ ] Un compte supprimé après la fin de la semaine ne change aucun nombre.
- [ ] Deux passages du ménage : une seule ligne par école et par semaine.
- [ ] Trois semaines d'arrêt sont rattrapées ; les deux changements d'heure ne décalent aucune semaine.
- [ ] École fermée ou effacée : plus aucune ligne ; celles des autres écoles restent.

# Survol — Courriels : signature, réponses, exemple (28 décembre 2026)

Décisions de Rémi du 28 décembre. `src/courrier/`, `templates/courrier/`.

- **Signature de l'invitation** : un rectangle en largeur, « Rémi, fondateur de Survol » et l'adresse d'aide à gauche, sa signature manuscrite à droite (`static/courrier/signature.png`, teinte moyenne, lisible en clair et en sombre), à la place du paragraphe de signature. Les quatre autres courriels restent signés « Survol ». Version texte : « Rémi, fondateur de Survol ».
- **Images** : le logo et la signature sont des PNG à une adresse fixe de Survol (`/static/…`, servie sans connexion), la même pour tous, sans empreinte ni paramètre : aucun suivi, et un vieux message garde ses images.
- **Réponses** : chaque courriel porte `Reply-To: support@survol.dev` (`courrier::SUPPORT`). « Message automatique, merci de ne pas y répondre » disparaît des cinq messages.
- **Courriel d'exemple** : Réglages › Instance › « M'envoyer l'invitation en exemple », pour l'administrateur seulement (404 pour un autre compte). Le message, invitant « Camille Durand (@camille.d) », part **à l'adresse du compte connecté, jamais à une adresse saisie** (le formulaire n'a aucun champ). Le lien n'a aucun jeton valable et rien n'est écrit dans `invitations`. Mêmes plafonds et même journal des envois qu'une invitation (une par 10 minutes pour l'adresse) ; la page dit « envoyée », ou la raison de l'échec, sans texte du relais.

## Critères d'acceptation

- [x] Chaque courriel porte l'adresse de réponse de l'aide ; aucun ne dit de ne pas répondre (HTML et texte).
- [x] Seule l'invitation a la signature en image ; les autres n'ont que le logo.
- [x] Le logo et la signature se chargent sans connexion.
- [x] Compte ordinaire : 404 ; sans jeton CSRF : 403 ; l'exemple part au seul administrateur et aucune invitation n'est créée ; un second clic tout de suite est refusé par le plafond de 10 minutes.
- [ ] Non vu dans de vraies messageries (Gmail, Apple Mail, Outlook) : à regarder avec l'exemple.
