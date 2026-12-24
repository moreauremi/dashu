# App iPhone de Survol : architecture et contrat

Thomas Lefèvre, 22 décembre 2026. Lignes citées à `8766afc` (branche `v1`). « À prouver » : pas encore essayé, le lot nommé commence par là.
À lire avec ce document : `agent-yasmine-haddad-menaces-app-ios` (exigences J1 à J10 et n° 1 à 26, avec leurs tests), `agent-antoine-rousseau-app-store-ios` (règles d'Apple), `agent-valentin-roux-app-ios-pilote` (périmètre).

## 0. Les décisions, en bref

| Sujet | Choix |
|---|---|
| Système | compilée avec **Xcode 27.3 (SDK iOS 27)**, installable à partir d'**iOS 26.0**, sans repli. Un iPhone plus ancien garde le site mobile |
| Connexion | page web de Survol dans `ASWebAuthenticationSession`, PKCE, puis un **jeton d'app** à part |
| Droits | des routes à part, `/api/app/v1`, pour tout compte, école et gratuit compris. `/mcp`, Mémoire, 1Life : jamais |
| Connecteur et API personnels | **inchangés** : `src/auth/tokens.rs`, `api_permise`, `src/oauth/` |
| Éditeur de notes | `WKWebView` sur une page servie par Survol, session web bridée |
| Cache | fichiers JSON, un par réponse. Ni SwiftData ni SQLite |
| Projet | `.xcodeproj` à dossiers synchronisés et paquet `SurvolKit`. **Aucune dépendance tierce** |

## 1. Ce que le serveur offre vraiment

### 1.1 Règles communes de l'API (`src/api/mod.rs`)
- Erreurs : `{"error": "message en français"}`, à afficher tel quel. 400 saisie, 401 jeton, 403 lecture seule ou refus, 404 introuvable **ou module coupé** (`:245`), 409 morceau d'envoi, 413, 503, 500.
- Essai terminé : toute écriture rend 403 (`:339`). Corps en JSON, `Content-Type` exigé (`:184`).
- Un espace se désigne par son **slug**. `perso` est la vue d'ensemble (`src/spaces/mod.rs:75`).
- **Aucune pagination** : des plafonds, sans dire qu'il y a une suite. Pas d'`ETag` sur le JSON.
- Instants en ISO 8601 à l'heure de Paris ; jours en `AAAA-MM-JJ`, heures en `HH:MM`.

### 1.2 Les routes utiles (sous `/api/v1` aujourd'hui)

| Route | Champs et limites | Où |
|---|---|---|
| `GET /tasks?space&status` | `id title done status due_date due_time priority note items[] repeat space` ; 500 au plus ; `status` : `open` (défaut), `todo`, `doing`, `done`, `all` | `mod.rs:444`, `:511` |
| `POST /tasks`, `PATCH`, `DELETE /tasks/{id}` | sans `due_date`, la création met **aujourd'hui** ; `done` ou `status`, pas les deux ; `DELETE` est **définitif** (pas de corbeille) | `:669`, `:744`, `:880` |
| `GET /notes?q&space&tag&limit` | `id title space pinned tags excerpt updated_at` ; 20 par défaut, **100 au plus** ; épinglées d'abord | `:900`, `:933` |
| `GET`, `PATCH`, `DELETE /notes/{id}`, `POST /notes` | `body_md` (200 000 caractères), `append`, `pinned`, `space`, `folder`, tags ; `DELETE` va à la corbeille ; **ni `revision` ni `folder` en lecture** | `:912`, `:1162` |
| `GET /calendar?from&to&space` | `title subject details location start end all_day space event` ; **62 jours au plus**, 1 000 lignes ; `event` nul : cours d'un flux, non modifiable | `:1339`, `:1369` |
| `POST /calendar/refresh` | rend `sources`, `failures` | `mod.rs` |
| `POST /events`, `GET`, `PATCH`, `DELETE /events/{id}` | `title date start end all_day location space` | `agenda.rs:39`, `:84` |
| `GET /files?space&folder&tag&q&limit`, `/files/{id}/download` | 50 par défaut, 200 au plus ; pas de vignette | `contenu.rs:101`, `:188` |
| `POST /files/uploads`, `PUT …/{id}?offset` | morceaux de 50 Mo ; 409 avec `received` pour reprendre | `contenu.rs:36` |
| `GET /folders?space`, `GET /trash`, `POST /trash/{kind}/{id}/restore` | arbre par `parent` ; `kind` : `note`, `fichier`, `dossier`, `espace` | `contenu.rs:48-54` |
| `GET /spaces`, `GET` et `PUT /spaces/{slug}/dashboard`, `GET …/tools` | nom, couleur, icône, `archived`, `mine` ; widgets de l'Accueil ; outils affichés | `espaces.rs:73`, `:317` |
| `GET`, `PATCH /settings`, `/settings/avatar` | nom, thème, `mobile_tabs`, notes, agenda ; champ inconnu refusé | `espaces.rs:54` |

### 1.3 Ce que l'on croyait manquer, et ce qui manque
- **Accueil** : pas de route à faire. Disposition par `/dashboard`, contenu par `/calendar`, `/tasks`, `/notes`, `/files`. L'app montre `calendar`, `courses`, `month`, `tasks`, `notes`, `files` et ignore les autres widgets (`src/dashboard/layout.rs:31`).
- **Mois de l'agenda** : couvert, une grille fait 42 jours. Le téléphone a Jour, Mois et la semaine en liste (décision de Rémi, 23 déc.), pas la grille de la semaine.
- **Recherche globale** : `/notes?q` et `/files?q` ; tâches et événements filtrés dans le cache.
- **Barre du bas** : `mobile_tabs` (`src/tabbar.rs:24`), 4 au plus, plus « Plus ». `new-note` et `search` sont des actions : l'app les range dans « Plus ».
- **À ajouter (lot S2)** : sous-tâches, `due_date: null`, `done_at`, `revision` et `folder` d'une note, garde de `revision`, vignettes, `GET /moi`.
- Sans `space`, tâches, notes et agenda **incluent les espaces archivés**, que le site cache dans Perso : l'app les filtre avec `archived`.

### 1.4 Notes en direct (`src/notes/live.rs`)
WebSocket `GET /notes/{id}/live` (`:311`), **session par cookie** (`Ctx`), même origine exigée (`:355`), 20 personnes, 1 Mio par message, accès revérifié toutes les 30 s. Le serveur arbitre les étapes de ProseMirror ; le Markdown est enregistré avec la garde `notes.revision`.

### 1.5 Pourquoi l'app ne peut pas se connecter aujourd'hui
- `tokens::authenticate` exige `organisation_id IS NULL` (`src/auth/tokens.rs:71`) ; `api_permise` ferme l'API aux écoles et, paiement allumé, aux comptes Basic (`src/abonnement.rs:211`).
- `src/oauth/` : retours de Claude ou `localhost` seulement (`mod.rs:81`), 404 pour une école (`:245`), jeton refusé par l'API (`src/api/mod.rs:312`).

**Ces refus sont voulus et restent.** L'app est Survol lui-même : elle a sa propre porte.

## 2. La connexion (lot S1)

Relu par Nicolas : `agent-nicolas-girard-revue-architecture-ios`. Ses points sont repris ici ; ses tests 10 à 24 sont obligatoires, détail dans sa note.

### 2.1 Déroulé
Nouveau module `src/appli/`. On garde le principe d'OAuth (code, PKCE S256, `etat`), pas les routes du connecteur : sans `client_id`, `resource` ni enregistrement, aucun croisement avec Claude n'est possible (J3).

1. L'app ouvre `GET /app/connexion?defi&etat&canal` dans `ASWebAuthenticationSession`, session de Safari partagée (pas de Microsoft à retaper). `defi` mal formé → 400 ; Windows, Android ou Linux au User-Agent → refus.
2. Le handler retient la demande sous **sa propre clé de session** (défi, état, canal, heure ; 10 min), puis prend `Ctx`. L'ordre compte : `Ctx` en paramètre redirigerait vers `/login` avant que la demande soit retenue ; le handler prend `Session`, puis extrait `Ctx` lui-même. `after_sign_in` lit cette clé **en premier**, avant une attente de Claude, et ignore une attente expirée. Même retour après la liaison Microsoft, `rejoindre.rs:408`, `parrainage.rs:450` et `reinit.rs:226`.
3. Page « Ouvrir Survol sur cet iPhone », **jamais sautée** : adresse du compte, Continuer, Changer de compte (vide la session, puis repose la clé). Texte : « Continue seulement si tu viens de toucher Se connecter dans l'app. Ne copie jamais l'adresse de cette page. »
4. Le formulaire porte `defi`, `etat` et le numéro du compte affiché. `POST /app/connexion` les revalide ; compte différent de la session → la page est remontrée, sans code. La clé de session sert à retrouver la page, jamais à décider.
5. Un code (60 s, usage unique, 5 vivants au plus par compte) part vers `dev.survol.app:/retour?code&etat`, une constante du serveur.
6. L'app vérifie `etat`, puis `POST /app/jeton`. Le serveur relit compte, école, génération et « Microsoft seul ». Un code rejoué retire l'autorisation qu'il a créée.

- **Schéma jamais déclaré** dans `CFBundleURLTypes` : `ASWebAuthenticationSession` n'en a pas besoin. Lien universel avec le compte payant.
- **Moyens de connexion choisis par le serveur** : `canal` vaut `essai` (Xcode) ou `store`. Pour `store`, `/login` cache Google (4.8). Aucun prix ni lien vers les tarifs dans ce parcours.
- CSP de la page : `form-action 'self' dev.survol.app:`. Bon dans Chromium (22 déc.) ; WebKit à prouver. `no-store` sur `/app/connexion`, `/app/jeton` et le retour.
- `/app/connexion` entre dans `essai::ecriture_permise` (`src/essai.rs:53`). `/app/jeton` a son compteur, large par IP, hors de `login_limit`.

### 2.2 Les jetons
- Préfixe `survolapp_`, empreintes SHA-256 seules en base, migration **`0063`** (`0062` est à Mathieu ; revérifier `origin/v1` avant l'envoi) :
  - `app_autorisations` : `id INTEGER PRIMARY KEY AUTOINCREMENT` (un numéro n'est jamais redonné), `user_id (cascade), nom, cree_le, vu_le, connecte_le, session_epoch, par_microsoft` ; les durées se calculent depuis `cree_le` et `vu_le` (dernier échange de jetons, un par heure d'usage) ;
  - `app_jetons` : `hash, autorisation_id (cascade), sorte (code, acces, renouvellement), defi, issu_de, expire_le, utilise_le, remplace_le` ; **index unique partiel : un seul renouvellement vivant par autorisation** ;
  - `organisations.app_ouverte`, **0 par défaut**.
- `connecte_le` copie `SIGNED_IN_AT` de la session (absent → 0), pas l'heure de Continuer. `session_epoch` et `par_microsoft` viennent de la session. `nom` vient du User-Agent.
- Accès : 1 h, en mémoire. Renouvellement : trousseau `AfterFirstUnlockThisDeviceOnly`, non synchronisable, changé à chaque usage par `UPDATE … WHERE hash = ? AND utilise_le IS NULL`, dans une transaction.
- **Réponse perdue** (tunnel, iPhone verrouillé) : R0 est repris **une fois, dans les 24 heures**, si **ni R1 ni son accès n'ont servi**. R1 est marqué remplacé, son accès effacé, et R1' est créé. Tout autre retour d'un jeton utilisé ou remplacé coupe l'autorisation. Un vol reste donc détecté : dès que l'un des deux s'en est servi, l'autre coupe tout en revenant. Les anciens sont effacés après 30 jours. L'app ne doit donc renvoyer R0 qu'une fois le réseau revenu : deux réponses perdues de suite déconnectent.
- Débit : `/app/jeton` 600 demandes d'un coup puis 10 par seconde, par adresse IP ; jetons inconnus (là et sous `/api/app/v1`) 100 puis un toutes les 2 secondes. Ce second compteur n'arrête jamais un jeton valable ; sur `/app/jeton`, le premier compte tout le monde.
- Durée : 30 jours sans usage. Pour une école, fin à 90 jours, **calculée à chaque requête** depuis `cree_le` et l'école actuelle (question 2).
- Une autorisation jamais échangée n'apparaît pas dans Appareils et s'efface avec son code.
- **Couper n'est pas refuser** :
  - `APP_IOS=off` → **503** sur `/app/jeton` et `/api/app/v1`, lignes gardées ; les éditeurs ouverts se ferment (401). **C'est le retour en arrière normal** : l'ancien binaire refuse une base plus récente ;
  - `dashu organisation app <n> off` **supprime** les autorisations de l'école : rallumer ne ranime aucun téléphone ;
  - `dashu-restore` vide `app_jetons` et `app_autorisations` si elles existent : les téléphones se reconnectent une fois.
- L'usage de l'app note `activite_jour` (`src/settings/appareils.rs:86`) : sinon un élève qui n'a que l'app compte comme inactif.
- **J7 (requêtes signées), pas dans ce lot.** Il s'insérera dans `appli::garde` (colonne `cle` sur `app_autorisations`) et dans la méthode unique de `ClientAPI` qui prépare chaque requête.

### 2.3 La frontière exacte
Un routeur à part, monté par `nest` sur `/api/app/v1` (les handlers et `module_of_path` voient `/tasks`), sous le middleware `appli::garde`. **Les handlers sont ceux de `/api/v1`, réutilisés, pas recopiés.** Aucune route n'est ajoutée après `.layer(garde)`.

- Le garde dépose une **identité** (compte, autorisation), pas un `ApiUser`. L'extracteur choisit seulement d'où vient l'identité ; débit, chargement, lecture seule et module coupé restent communs.
- `ApiUser::load` garde `api_permise` pour l'API et `/mcp`. Une variante sans ce contrôle n'a qu'un appelant : le chemin de l'app.
- Les règles d'un compte (autorisé, école ouverte, génération, « Microsoft seul ») sont dans une fonction interne, partagée par `session::compte()` de Mathieu, `compte_app()` (§ 3.2) et le garde. Le garde ajoute `app_ouverte` et les durées.
- Sur `/api/v1`, personne ne dépose d'identité : le jeton d'app y reçoit 401.

| Présent dans `/api/app/v1` | Absent |
|---|---|
| `/tasks` et sous-tâches, `/notes`, `/calendar`, `/calendar/refresh`, `/events` | `/mcp`, Mémoire, 1Life, Portfolio, Journal |
| `/files` (liste, stockage, contenu, vignette, aperçu, envoi et abandon d'un envoi, modification, suppression), `/folders`, `/trash` (restaurer un `espace` : refusé) | liens de partage, conversions, `/jobs`, sources d'agenda |
| `GET /spaces`, `GET` et `PATCH /spaces/{slug}` (couleur, nom, icône de ses propres espaces), `GET …/dashboard`, `GET …/tools` | créer, archiver, quitter ou supprimer un espace ; membres ; invitations |
| `/revisions`, `/candidatures`, `/minuteur` : 404 tant que le compte ne les a pas allumés ; `PUT /settings/modules/{id}` | import et export CSV des fiches ; fichiers, relance et entretien d'une candidature ; Mémoire et 1Life, même par l'interrupteur |
| `/tableaux` et `/tableaux/{id}/editeur` (§ 3.6) : 404 tant que le compte n'a pas allumé le module. **Dans l'app seulement** : ni `/api/v1`, ni `/mcp` | import et export d'un tableau, déplacement vers un autre espace |
| `/settings`, `/settings/avatar`, `/moi`, `/notes/{id}/editeur` | jetons, connexions, export complet, instance |
| `/compte…`, `/appareils` (§ 2.5) | premier mot de passe d'un compte qui n'en a pas, adresse e-mail |
| `/reports`, `/blocks` (§ 6.1), `/annonces` | décider d'un signalement, publier une annonce |

**Tests** (`tests/integration/app_connexion.rs`), avec les tests 10 à 24 de Nicolas :
1. Comptes d'école ouverte, Basic paiement allumé et personnel : chacun se connecte et lit `/tasks`.
2. **Inventaire** : le test lit le source de `src/appli/` ; chaque `.route(` et ses méthodes contre une liste écrite en dur ; aucun `.merge(`, `.nest(` extérieur ni `.fallback` ouvert ; chaque ligne sans jeton → 401.
3. Jeton d'app sur **chaque** route de `/api/v1`, tirée de la même façon de `src/api/`, et sur `/mcp` (`initialize`, `tools/list`, `tools/call`) → 401. Sur `/memoire`, `/1life`, `/settings/connexions` → `/login`.
4. Jeton personnel, jeton de Claude et `API_TOKEN` sur `/api/app/v1` → 401. Code de Claude sur `/app/jeton`, code d'app sur `/oauth/token` → refus.
5. Compte d'école : toujours refusé par l'API, `/mcp` et `/oauth/authorize`. Les tests actuels (`organisations.rs:715`) ne changent pas dans les commits de l'app (J10).
6. Pas d'échelle (J4) : créer un jeton, autoriser une application, changer le mot de passe sans l'actuel, lier un compte → refus, 0 ligne de plus dans `access_tokens` et `oauth_grants`.
7. Coupures → 401 à la requête suivante : appareil retiré, « déconnecter les autres », mot de passe changé, compte retiré, école fermée ou app coupée (l'école voisine continue), « Microsoft seul » activé après coup.
8. Renouvellement : R0 → R1 → R2 puis R0 → tout tombe ; deux demandes en parallèle ; grâce (test 14).
9. Deux comptes, deux écoles : même 404 pour une ressource d'autrui et une ressource inconnue.

Toute requête nouvelle sur `users` s'ajoute à `tests/requetes_comptes.txt`, avec sa raison.

### 2.4 Révoquer, être coupé
- Site : Réglages › Compte › Appareils connectés liste aussi les `app_autorisations`, avec « Déconnecter ». Pas dans Connexions, qui rend 404 à une école (`src/settings/connexions.rs:275`).
- « Déconnecter les autres », mot de passe changé ou réinitialisé : ces lignes tombent aussi.
- **`POST /app/revoquer` `{jeton}`**, avec le renouvellement, sans autre droit, toujours 200 : il marche aussi en lecture seule. L'app déplace ce seul jeton vers l'entrée « à révoquer » du trousseau, efface tout le reste (cache, brouillons, données web), même sans réseau, et réessaie jusqu'à la réponse. S'il reste un brouillon non envoyé, elle prévient avant.
- **Seul `invalid_grant` déconnecte.** Réseau absent, 429, 503 et 5xx : jamais. À `invalid_grant`, l'app efface jetons et cache, mais **garde les brouillons non envoyés**, rendus seulement au même compte.
- Le trousseau est vidé au premier lancement après une installation. Sans contact réussi depuis 30 jours, l'app efface ses copies à l'ouverture.
- « Se déconnecter » laisse Safari connecté : l'app le dit.

### 2.5 Le compte, réglé depuis l'app (`src/appli/compte.rs`)
Sous `/api/app/v1`, y compris en **lecture seule** (extracteur `Titulaire`, à la place d'`ApiUser`). Un compte suspendu y reçoit 401 : il exporte et supprime son compte sur le site. Un mot de passe faux rend **403, jamais 401** : 401 veut dire « renouvelle le jeton ».

| Route | Corps | Réponse |
|---|---|---|
| `GET /compte` | | `{nom_utilisateur, nom_modifiable_le, visibilite: {trouvable, photo_annuaire, messages_lus}}`. `nom_modifiable_le` : `null` = tout de suite. `photo_annuaire`, `messages_lus` : `null` = ligne à ne pas montrer |
| `PUT /compte/nom-utilisateur` | `{nom}` | comme `GET /compte`. 400 : pris, interdit, changé il y a moins de 30 jours, 60 essais par heure |
| `PATCH /compte/visibilite` | un ou plusieurs des trois booléens | comme `GET /compte`. 404 : réglage absent pour ce compte, rien n'est changé |
| `POST /compte/mot-de-passe` | `{actuel, nouveau}` | `{acces, renouvellement, expire_dans}`. 400 : 12 caractères au moins ; 403 : actuel incorrect ; 409 : compte sans mot de passe |
| `GET /appareils` | | `[{id, sorte: "telephone" ou "navigateur", nom, courant, cree_le, vu_le}]` |
| `DELETE /appareils/{id}` | | 204. 404 : inconnu ; 409 : ce téléphone ; 429 : 10 retraits d'un coup par compte, puis un toutes les 6 minutes |
| `POST /compte/suppression` | `{compte, mot_de_passe?}` | 204. 403 : preuve refusée, ou compte administrateur ; 409 : `compte` n'est pas celui du jeton ; 503 : à réessayer |

- **Mot de passe changé** : tout est coupé, ce téléphone compris, puis il reçoit une autorisation neuve (nouveau numéro, mêmes dates). Il reste connecté et une copie de ses anciens jetons ne vaut plus rien. L'app range les jetons neufs avant toute autre requête et ne renouvelle pas pendant l'appel. Réponse perdue : `invalid_grant`, on se reconnecte.
- **Essais de mot de passe** : comptés avec ceux de `/login` (5 par compte et par adresse IP, puis 5 par minute), 429 ensuite.
- **Compte sans mot de passe** : la suppression demande une connexion de moins de 10 minutes (`connecte_le`, que le renouvellement ne change pas). L'app ouvre `/app/connexion?defi&etat&canal&reauth=1` ; la page montre « Se reconnecter », et c'est ce bouton, pas l'adresse, qui ferme la session du navigateur. Une connexion de moins de 10 minutes suffit : « Continuer » s'affiche alors tout de suite. Microsoft redemande le mot de passe (`prompt=login`, `max_age=0`) ; si son jeton dit quand la personne s'est connectée (`auth_time`), c'est cette heure qui compte. L'app échange le code, compare `GET /moi` au compte affiché, supprime avec le jeton neuf et retire l'ancien.
- **Avant « Supprimer mon compte »**, l'app demande Face ID ou le code de l'iPhone.
- **Suppression, réponse perdue** : 401 puis `invalid_grant`. Dans tous les cas, l'app efface ses données locales.
- **Pas dans l'app** : changer d'adresse e-mail (le site ne le permet pas) et l'export (renvoi vers le site).

## 3. L'éditeur de notes (lots S1 et N)

### 3.1 Embarqué ou servi par Survol : servi
**Raison** : 2.5.2 vise le code téléchargé qui change les fonctions *de l'app* ; une page affichée par WebKit est prévue par 2.5.6, et 4.7 admet du HTML5 et du JavaScript hors du paquet. Page et serveur sont livrés ensemble : jamais un vieil éditeur face à un nouveau schéma, et le contrôle d'origine du direct reste tel quel.
**Risque** : un relecteur peut l'entendre autrement, comme Antoine ; 4.7.2 interdit d'ouvrir des fonctions natives à ces pages, d'où un pont minimal.
**Repli, si Apple le demande** : le même paquet JavaScript copié dans l'app. Il faudra alors une version de schéma à l'ouverture du direct (refus `perime` → l'app reste en lecture) et une origine admise dans `live.rs`. Dès maintenant, la page annonce `version` et `schema` dans `pret` : le repli ne changera pas le pont.

### 3.2 Ouvrir la zone web sans exposer le jeton (exigences 9 et 10)
1. `POST /api/app/v1/notes/{id}/editeur` rend `{url:"/app/notes/12", billet, expire_dans:60}`. Billet à usage unique, gardé en mémoire du serveur, lié à l'autorisation, **au compte** et à la note ; 10 vivants au plus par autorisation.
2. La `WKWebView` (`WKWebsiteDataStore.nonPersistent()`, neuf à chaque note ouverte) charge l'adresse avec l'en-tête **`X-Survol-Billet`**, jamais dans l'adresse : un lien piégé ne peut pas poser la session d'un autre. Clara l'a vérifié dans le code de WebKit ; rien n'est essayé sur iPhone, N commence par là.
3. `GET /app/notes/{id}` décide dans **cet ordre**, et ne redirige jamais :
   1. `uid` présent → 403, rien n'est posé ni effacé ;
   2. session `uid_app` valable pour cette note → **200, la page**. Un billet usé ou inconnu est ignoré, car un rechargement le renvoie. Un billet encore vivant est consommé ; s'il vient d'une **autre autorisation**, la session est effacée → 401 ;
   3. billet vivant pour cette note → consommé ; l'ancienne session est vidée, puis `cycle_id`, jeton CSRF neuf, `uid_app`, autorisation, compte, note et heure → 200, la page ;
   4. sinon → 401.

   Le point 2 ne rouvre pas le mélange de sessions : `uid` est contrôlé avant, un site tiers ne peut pas envoyer cet en-tête (ni lien, ni formulaire ; aucun CORS), et la session n'est jamais complétée, seulement gardée ou remplacée en entier. `sign_in` retire `uid_app` ; `Ctx` refuse une session qui porte les deux clés.
4. **`session::compte()` ne connaît jamais `uid_app`** : OAuth, `/login`, Google et Microsoft voient un anonyme. Une fonction à part, `compte_app()`, a deux appelants seulement : `Ctx`, après le contrôle de la route, et `session_ouverte` de `live.rs`.
5. Routes ouvertes, comparées par méthode **et** `MatchedPath`, jamais par préfixe : `GET /app/notes/{id}`, `GET /notes/{id}/live`, `GET /files/{id}/raw`, `/thumb`, `/preview`. **`{id}` d'une note est celle du billet** ; les fichiers lus sont les images de l'espace de cette note. Sinon 404. Aucune écriture par formulaire ni envoi de fichier : la page de Clara n'en fait pas, tout passe par le direct.
6. Fin après 12 h sans activité : heure gardée dans la session, contrôlée par `compte_app`, reposée avec `set_expiry` à chaque page ou image demandée (une minute d'écart au moins). Le direct ne la repousse pas : après 12 h d'écriture sans rien recharger, l'app reprend un billet. Elle meurt aussi avec l'autorisation (numéro **et** compte relus) ; le direct le voit à l'étape suivante, ou au battement. Session morte → **401**, jamais une redirection vers `/login`.
7. Elle n'a pas de `SIGNED_IN_AT` et n'entre pas dans `user_sessions` : l'iPhone serait listé deux fois.
8. L'app traite un 401 et la mort du processus web par un **billet neuf et un nouveau `load(_:)`, jamais `reload()`**, deux essais au plus, puis elle revient à la lecture native. Repli si l'iPhone dément l'en-tête : échange du billet par `URLSession`, puis cookie posé par `WKHTTPCookieStore.setCookie` avant `load`.
9. Seuls l'origine exacte de Survol et `/app/notes/` s'ouvrent dans la vue. `https` part dans Safari après un geste, `mailto` après confirmation, tout autre schéma est refusé.

Un membre retiré d'une note partagée ne peut plus écrire tout de suite ; il peut encore lire 30 s au plus. Accepté.

### 3.3 La page `/app/notes/{id}`
Gabarit seul (sans `layout.html`, htmx ni `app.js`) : titre, éditeur, champs que lit `frontend/editor.js`. Même `editor.js`, plus `frontend/editor/pont.js`. `runFormat` de `mobile.js` est exporté, pas recopié. Sans htmx, l'enregistrement classique n'existe pas : restent le direct, l'envoi en quittant la page et le brouillon. La recherche de liens (`/cmd/suggest`, `frontend/editor/ui.js:736`) est retirée de cette page. CSP du site, avec `form-action 'self'` seul et `img-src 'self' data:` : aucune image distante ne se charge (exigence 24). Rien de payant. Largeur fluide : elle change quand un iPhone Duo s'ouvre, sans rechargement.

### 3.4 Le pont (version 1)
| Sens | Message |
|---|---|
| page → app, `messageHandlers.survol` | `{type:"pret",version:1,schema:1}` |
| | `{type:"etat",valeur:"enregistre"\|"en_cours"\|"hors_ligne"\|"conflit"\|"partie"\|"complet"}` |
| | `{type:"selection",actifs:["strong","h1",…],annuler:bool,retablir:bool}` |
| | `{type:"pairs",liste:[{nom,initiales,couleur}]}` |
| | `{type:"brouillon",titre,md,revision}`, au plus 1 par seconde, tant que tout n'est pas enregistré |
| | `{type:"menu",genre:"blocs",ouvert:true,requete,choix:[{id,titre,detail,icone,raccourci,groupe}]}` à l'ouverture et à chaque changement de la requête ; `{type:"menu",genre:"blocs",ouvert:false}` à la fermeture. Seulement après `menusNatifs()` |
| | `{type:"photo",action:"choisir"}` : « Image » choisie dans le menu « / » ; `{type:"photo",action:"reessayer"\|"retirer",cle}` : sur un envoi raté. Seulement après `photosNatives()` |
| | `{type:"image",fichier,legende}` : à montrer en grand. Seulement après `photosNatives()` |
| app → page, `callAsyncJavaScript` avec arguments | `survolEditeur.format("h1"\|"strong"\|"em"\|"bullet"\|"ordered"\|"task"\|"code")`, `.annuler()`, `.retablir()`, `.terminer()` (promesse tenue une fois enregistré) |
| | `survolEditeur.menusNatifs()`, `.choisir(id)`, `.fermerMenu()`, `.ouvrirMenu()` : le menu « / », ci-dessous |
| | `survolEditeur.photosNatives()`, `.photo(cle, nom)`, `.photoEnvoyee(cle, fichier, largeur, hauteur)`, `.photoEchouee(cle)` : les photos, ci-dessous |

**Menu « / » dessiné par l'app** : elle appelle `menusNatifs()` au plus tard en recevant `pret` ; sans cet appel, la page montre le sien. La page garde la logique (ouverture, filtre, fermeture) ; `choix` arrive filtré et trié, parfois vide. `id` est figé et sans espace, `icone` est un nom de `static/icons.svg`, `detail` et `raccourci` peuvent être vides. `choisir` efface « /requête » et applique le bloc ; `fermerMenu` ferme et laisse le texte. Tous deux rendent un booléen, faux si l'`id` est inconnu ou le menu fermé. `ouvrirMenu` est le bouton « + » de la barre : la page écrit « / » au curseur (précédé d'une espace en milieu de mot) et ouvre le menu ; faux s'il est déjà ouvert ou si le bloc n'est ni un paragraphe ni un titre ; `fermerMenu` retire alors la barre oblique si rien n'a été tapé. L'app ne montre le bouton que si `typeof survolEditeur.ouvrirMenu === 'function'`. La zone web garde le focus : si elle le perd, le menu se ferme. La touche Entrée applique le premier choix.

**Photos** : l'app envoie la photo elle-même (`POST /files/uploads`, avec son jeton, dans l'espace de la note), en JPEG redressé, 2 048 px au plus, **sans métadonnées ni position GPS**. La page ne reçoit que le numéro du fichier ; sa session n'envoie rien. `photosNatives()` au plus tard en recevant `pret`. `photo` pose un repère au curseur, ou à la fin si personne n'a touché le texte ; `photoEnvoyee` le remplace par l'image, une seule fois par fichier ; `photoEchouee` montre l'échec, « Réessayer » et « Retirer ». Faux : la note n'accepte pas l'écriture, ou la clé est inconnue. Tout marche après « OK » et sans « Modifier ». Un rechargement perd les repères : l'app les repose. La note garde `/files/12/raw#1600x1200` : la taille réserve la place, elle vient du texte et se borne (20 000 px, 8 pour 1). La légende est le titre Markdown, recopiée dans le texte de remplacement.

**Barres et marges** : la page ajoute elle-même `env(safe-area-inset-top)` au-dessus du titre et garde la ligne en cours entre les zones sûres du haut et du bas, au-dessus du clavier. L'app ne pose donc pas en plus un `contentInset` pour la même barre. Marge de côté : 16 px, comme `LectureNote.swift` ; les deux changent ensemble.

Cadre principal et origine vérifiés ; types et tailles bornés (1 Mio) ; message inconnu ignoré ; aucun message ne lit un jeton ou un fichier.

**Clavier** : une sous-classe de `WKWebView` rend `inputAccessoryView` nul ; la barre de format est une vue SwiftUI en `safeAreaInset(edge: .bottom)`, donc en vrai Liquid Glass. À prouver en premier, sur iOS 26 **et** 27.3 : des défauts du clavier avec `WKWebView` sont signalés sur iOS 26 (forum Apple 802159), leur sort dans iOS 27 n'est pas connu. Repli : la barre `.fmt-bar` du site.

### 3.5 Lecture, réseau, perte
- Lecture **native** depuis `body_md` en cache : immédiate, hors ligne, sans HTML brut ni image distante (exigence 12) ; les images du compte (`/files/<n>/raw`) passent par `/files/<n>/download`, avec le jeton de l'app. « Modifier » ouvre la zone web et demande le réseau. « Rechercher dans la note » (`RechercheNote`) : la barre d'iOS (`UIFindInteraction`) sur ces blocs, sans réseau ; si la page est affichée, celle de la zone web, éteinte pendant l'écriture.
- Coupure : `live.js` garde les étapes et reconnecte (1 à 15 s). L'app affiche « hors ligne » et range chaque `brouillon` dans un fichier.
- Arrière-plan : `terminer()` sous `beginBackgroundTask`. Processus web tué ou 401 : § 3.2, point 8.
- Au retour, un brouillon non confirmé part par `PATCH` avec sa `revision`. Sur 409, l'app crée une note « Titre (copie de l'iPhone) ». **Rien n'est écrasé ni perdu en silence.**

### 3.6 Un tableau, dans la même zone web
Même modèle que la note, à la lettre : § 3.2 vaut mot pour mot, avec `POST /tableaux/{id}/editeur` et `GET /app/tableaux/{id}`. La session garde **une seule cible**, une note **ou** un tableau (`appli::editeur::Cible`). Celle d'un tableau n'ouvre que `GET /app/tableaux/{id}`, `GET /tableaux/{id}/live` et `GET /tableaux/{id}/export` (ce que lit la page en lecture seule), et rien d'une note ni d'un fichier. Le direct relit à chaque envoi et toutes les 30 s la session, l'autorisation, l'espace, le module et l'essai.

**Deux différences avec la note** :
- **Lecture seule** : l'app n'a pas de lecture native d'un dessin. `POST …/editeur` reste donc permis, la page s'affiche sans outils et n'ouvre pas le direct, qui répond 403.
- **Coupure** : on continue de dessiner. Ce qui n'est pas enregistré est gardé par la page, en mémoire, et repart au retour. Il survit à un nouveau `load(_:)` **dans la même `WKWebView`** (billet neuf, processus web tué), par le stockage local de son `WKWebsiteDataStore` non persistant : à vérifier sur un iPhone. Fermer la vue le perd : si `terminer()` rend faux, l'app prévient avant de fermer.

**La vue web** : une `WKWebView` neuve par tableau, avec son propre `WKWebsiteDataStore.nonPersistent()`, jamais partagé avec une note ou un autre tableau. L'app la garde pour un billet neuf, et la **détruit, stockage compris**, à la fermeture du tableau, à la déconnexion et au changement de compte : aucun trait d'un compte ne reste pour le suivant. À `partie`, la page efface elle-même ce qu'elle gardait ; elle ne le garde que pour `session`.

**Liens touchés** : les mêmes refus que pour une note (`LienNote.swift`). Une adresse de Survol qui commence par `/app/` ou `/oauth/` ne s'ouvre jamais, sous aucune écriture ; `http(s)` seulement, dans Safari, après un geste. Le tableau est écrit par d'autres : l'app refait ce contrôle, sans se fier à la page.

La page n'a ni titre, ni retour, ni bouton. Même `tableau.js` que le site, plus `frontend/tableau/pont.js`. CSP de la page d'une note. Marges : `env(safe-area-inset-*)`, lues par Excalidraw ; l'app n'ajoute pas de `contentInset`.

**Le pont (version 1)**

| Sens | Message |
|---|---|
| page → app, `messageHandlers.survol` | `{type:"pret",version:1,schema:1}`, une fois le tableau affiché |
| | `{type:"etat",valeur,fige}` : `enregistre`, `en_cours`, `hors_ligne`, `partie`, `complet` (la page réessaie seule), `session` (prendre un billet neuf), `lecture_seule`. `fige` : on ne peut pas dessiner. Peut arriver sans `pret` si l'ouverture échoue |
| | `{type:"titre",titre}` à l'ouverture et à chaque changement, d'où qu'il vienne |
| | `{type:"pairs",liste:[{nom,initiales,couleur}]}` |
| | `{type:"selection",texte}` : celui des objets choisis, vide sinon ; pendant la frappe, 300 ms après la dernière lettre. Pour « Créer une tâche », par `POST /tasks` |
| | `{type:"clavier",ouvert}` : on écrit dans un texte |
| | `{type:"lien",url}` : lien touché, `http` ou `https` seulement ; l'app le contrôle comme celui d'une note, puis l'ouvre dans Safari |
| | `{type:"message",texte}` : à montrer en bref (objet refusé, tableau plein) |
| app → page, `callAsyncJavaScript` | `survolTableau.postit()` → booléen, faux si `fige` |
| | `survolTableau.enregistrer()`, `.terminer()` → promesse d'un booléen, vrai si tout est au serveur, 8 s au plus. `terminer` ferme aussi le clavier |

Mêmes gardes que pour la note : cadre principal, origine, 1 Mio au plus, type inconnu ignoré. La page n'a pas le menu d'Excalidraw : une zone web ne télécharge pas ses images.

## 4. Les données dans l'app
- **Modèles** : `struct` `Codable, Sendable`, mêmes noms de champs que l'API. `Jour` et `Heure` sont des types à part, calculés à Paris : jamais une `Date` pour une échéance.
- **Cache : des fichiers.** Un JSON par réponse dans `Application Support/cache-v1/<compte>/`, écriture atomique, protection `completeUnlessOpen`, hors sauvegarde iCloud ; `URLCache` sans disque (exigence 13). SwiftData ne se teste pas sous Linux et demande des migrations ; SQLite demande un schéma et une liaison C. Les volumes sont petits (500 tâches, 100 notes). Changer de format : `cache-v2`, et on efface l'ancien.
- **Lecture** : le cache, puis le réseau, puis la mise à jour. Chaque écran sait la date des données et s'il est hors ligne.
- **Hors ligne en v1, en lecture** : tâches, 100 notes récentes (textes chargés en Wi-Fi), agenda du mois et du suivant, listes de fichiers.
- **Écriture en v1** : en ligne. L'écran change tout de suite, et revient en arrière avec un message si le serveur refuse. Du widget (iOS 27), c'est l'app qui coche (`CocherUneTache`) : le widget n'a jamais le jeton ; sans réponse du serveur, la tâche reste à cocher.
- **Réponses d'une séance de révision** : gardées dans `reponses/`, un fichier par fiche (numéro de fiche, `seen_at`, su ou non ; jamais le texte), envoyées aussitôt ou au retour du réseau, au plus une fois par `seen_at`. Effacées à la déconnexion voulue seulement. **La dernière réponse d'une séance attend** (`ReponseRetenue`, en mémoire seulement) : écrite sur le disque comme les autres, mais aucun envoi ne la prend, pour que « Annuler » la reprenne (le serveur n'a pas d'annulation). Elle part à la réponse suivante, à la fin de la séance, à la sortie de l'écran et à l'arrière-plan ; app tuée, la mémoire est vide et elle part avec les autres.
- **Séance de révision quittée en route** (`SeanceGardee`) : fiches et compte gardés dans `reponses/seance/`, un fichier par compte, pour le jour et l'espace où elle a commencé. À la reprise, elle se croise avec ce que le serveur attend encore.
- **Tâches ajoutées sans réseau** (`AjoutsDeTaches`) : gardées dans le dossier des brouillons, un fichier `tache-<compte>-<n>` par tâche, visibles et modifiables. Chaque fichier porte sa clé d'envoi (§ 6.1). Une réponse perdue repart seule si `task_keys` était vrai au moment de l'envoi ; sinon elle attend « Réessayer », même après la mise à jour du serveur, qui n'a pas retenu la clé. Sous-tâches : une fois arrivées.
- **Notes écrites sans réseau** (`Brouillons`) : la clé du fichier `nouvelle-<clé>` est aussi la clé d'envoi (`note_keys`, § 6.1). Réponse perdue : le même envoi rend la note déjà créée, puis le texte tapé depuis la remplace. Partie sans que le serveur connaisse les clés, elle se reconnaît à son texte exact.
- **Minuteur** : la notification de fin est locale (`Systeme`), posée à la réponse du serveur ; l'app décompte sans réseau (`Compteur`). Écran verrouillé : une activité en direct (`SeanceEnDirect`), sans notification distante ; app fermée, elle finit sur « Terminé », sans passer à la pause.
- **Plus tard** : une file d'écritures dans un fichier, rejouée dans l'ordre. Tâches et événements : un `PATCH` n'envoie que les champs changés, le dernier gagne. Notes : `revision` et copie. Avant cette file, `POST` devra accepter une clé d'unicité.

### 4.1 La messagerie (`Survol/Messages/`)
- **Onglet** : montré seulement si `GET /messaging/conversations` répond ; un 404 (messagerie éteinte, compte sans école) le retire et efface la copie. `EspaceActif.messagerie` le dit à la barre, à Plus et aux réglages.
- **Direct** : `ModeleMessages.vivre` tient un seul `URLSessionWebSocketTask` (`wss`, jeton dans l'en-tête) tant que l'app est à l'écran. Il ne fait que prévenir : à chaque `ready`, la liste et la conversation ouverte se relisent.
- **Fil et envois** : `FilMessages` et `FileMessages` (SurvolKit). Un envoi à la fois ; sa clé ne change pas d'un essai à l'autre. Réseau coupé : tout attend, dans l'ordre. Refus : la personne décide.
- **Sur l'iPhone** : la liste et la dernière page de chaque conversation dans le cache ; envois en attente et brouillons à côté de ceux des notes, effacés par « Se déconnecter » seulement.
- **Signaler, bloquer** (contrat : § 6.1) : montrés seulement si `GET /reports/reasons` répond. `FormulaireSignalement` (SurvolKit) n'envoie `school_reads` qu'après le texte du serveur et la case cochée. Notes et espaces : encore sur le site.

## 5. Le projet

### 5.1 SDK 27, iOS 26 minimum
- Rémi a Xcode 27.3, le simulateur et un iPhone en iOS 27.3. Côté CI, l'image GitHub avec Xcode 27 est disponible depuis octobre 2026, étiquette `xcode-27` (annoncée en préversion, à confirmer par A0). `macos-26` n'a que Xcode 26, donc un autre SDK : ne pas l'utiliser.
- Liquid Glass n'existe qu'à partir d'iOS 26 : descendre plus bas doublerait chaque écran. 79 % des iPhone étaient sous iOS 26 en juin 2026 (chiffres d'Apple repris par MacRumors, 9 juin) ; iOS 27 garde les mêmes modèles, à partir de l'iPhone 11 (MacRumors, 14 sept.).
- Une API propre à iOS 27 passe par `if #available`, et seulement si l'écran reste complet sans elle.
- **Ce que le SDK 27 impose** (notes de version d'Apple) :
  - cycle de vie par scènes obligatoire : `App` et `WindowGroup`, sinon l'app ne démarre pas ;
  - **un `TabView` peut planter si sa sélection vise un onglet caché ou absent.** Notre barre dépend de `mobile_tabs` et des modules coupés : la sélection est corrigée *avant* que la liste change, avec un test ;
  - `@State` est une macro : ne pas donner à la fois une valeur à la déclaration et une autre dans `init`.

### 5.2 Tailles d'écran et iPhone Duo
D'après Apple (« Prepare your app for iPhone Duo ») : l'écran intérieur a des classes de taille **régulières** en largeur et en hauteur ; l'extérieur se comporte comme les autres iPhone. L'app change de taille quand on ouvre ou ferme l'appareil, quelles que soient ses orientations.
- Aucune largeur en dur, aucun test de modèle ni d'orientation : seules les classes de taille comptent.
- Notes, Tâches et Fichiers sont écrits dès le départ en `NavigationSplitView` : une pile sur un écran étroit, deux colonnes sur l'écran ouvert. `TabView` s'adapte seul. Le reste garde une colonne, limitée à une largeur lisible.
- Ouvrir ou fermer ne perd ni l'écran, ni la sélection, ni le texte en cours : l'état vit dans le modèle, et la `WKWebView` n'est pas recréée.
- `ReservedRegion` (iOS 27.1) : laissé de côté. iPad : pas visé.
- Essais : iPhone 17e, iPhone 18 Pro Max, iPhone Duo fermé puis ouvert.

### 5.3 Arborescence
```
ios/
  ARCHITECTURE.md
  Survol.xcodeproj/project.pbxproj   dossiers synchronisés ; seul le lot A0 y touche
  Config/Survol.xcconfig             adresse du serveur (fixe en version livrée), identifiant ;
                                     inclut Local.xcconfig (ignoré par git : équipe de Rémi)
  SurvolKit/                         paquet Swift 6, sans interface, testable sous Linux
    Sources/SurvolKit/{Modeles,API,Connexion,Cache,Logique,Essai}/
    Tests/SurvolKitTests/
  Survol/                            app SwiftUI
    App/  Commun/  Connexion/  Taches/  Agenda/  Notes/  Accueil/  Fichiers/  Reglages/  Recherche/
  SurvolUITests/                     parcours et captures, sur données d'essai
```
- **Dossiers synchronisés** (Xcode 16 et plus) : le projet nomme le dossier, pas les fichiers. Ajouter un écran ne modifie pas `project.pbxproj`, donc ni conflit ni XcodeGen. À prouver par A0 : un premier projet validé par la CI ou le Mac de Rémi.
- `SurvolKit` ne connaît ni `URLSession`, ni trousseau, ni CryptoKit : l'app les injecte.
- Dès le premier commit : `PrivacyInfo.xcprivacy`, aucune exception ATS, journaux sans titre, corps ni adresse complète.

### 5.4 Les signatures partagées (figées : les lots s'appuient dessus)
```swift
public protocol Transport: Sendable { func envoyer(_ r: URLRequest) async throws -> (Data, HTTPURLResponse) }
public enum Entree: String, Sendable { case renouvellement, aRevoquer }
public protocol Coffre: Sendable { func lire(_ e: Entree) throws -> String?; func ecrire(_ jeton: String?, _ e: Entree) throws }
public enum Methode: String, Sendable { case post = "POST", patch = "PATCH", put = "PUT" }
public struct Lu<T: Sendable>: Sendable { public let valeur: T; public let date: Date; public let horsLigne: Bool }
public enum ErreurSurvol: Error, Equatable {
  case deconnecte, horsLigne, indisponible(String), lectureSeule(String), conflit, refus(code: Int, message: String), illisible
}
public actor ClientAPI {
  public init(base: URL, transport: any Transport, coffre: any Coffre, cache: Cache)
  /// Émet le cache s'il existe, puis la réponse du serveur.
  public nonisolated func lire<T: Codable & Sendable>(_ chemin: String, _ query: [String: String]) -> AsyncThrowingStream<Lu<T>, Error>
  public func ecrire<C: Encodable & Sendable, T: Decodable & Sendable>(_ methode: Methode, _ chemin: String, _ corps: C) async throws -> T
  public func supprimer(_ chemin: String) async throws
  /// Échange le code reçu au retour de Safari.
  public func connecter(code: String, verificateur: String) async throws
  /// Efface d'abord ici, révoque ensuite ; réessayé au lancement et au retour du réseau.
  public func deconnecter() async
}
```
Les chemins sont relatifs à `/api/app/v1`. L'acteur est seul à renouveler le jeton : une demande à la fois, jamais annulée par l'écran qui l'a lancée, le nouveau jeton écrit au trousseau **avant** le premier usage ; réponse perdue → **aucun renvoi dans la foulée** (le serveur n'accepte l'ancien jeton qu'une fois de plus) : l'app reste connectée sur ses copies, et réessaie au retour du réseau ou de l'app (`reseauRevenu()`), sinon à la première demande après 10 s. `deconnecte` ne vient que d'`invalid_grant` ; `indisponible` couvre 429 (avec `Retry-After`), 503 et 5xx. Chaque écran a un modèle `@Observable @MainActor` qui reçoit `ClientAPI`. L'argument `-essai` (Debug seulement) branche `TransportEssai`, qui sert les JSON de `Essai/` : **tous les écrans se construisent sans serveur ni compte**.

### 5.5 Vérifier
- **SurvolKit** : `swift test` sur Linux, dans la CI. Le PC de Rémi joint `download.swift.org` (vérifié, archive de 1 Go), mais Swift n'y est pas installé ; l'installer sans root est à prouver.
- **App** : workflow séparé `ios.yml`, signature locale (« - », sans certificat, pour que le trousseau marche) : compilation, tests (`ios/Config/tester.sh`, le même sur le Mac), captures en clair, en sombre et en grand texte, sur les tailles du § 5.2 que l'image propose.
- **Captures** : un artefact GitHub n'est pas lisible depuis l'atelier. Un job à part, seul à pouvoir écrire, les pousse sur une branche `captures-ios` (données inventées).
- **CI existante** : aujourd'hui, un commit sous `ios/` reconstruit tout le serveur et peut proposer une mise en production. A0 ajoute `ios/Survol/**`, `ios/SurvolUITests/**`, `ios/Survol.xcodeproj/**` et `ios/*.md` à `paths-ignore`, et classe `ios/` hors du binaire dans le job `changements` (`Essai/` garde les tests Rust).
- **Avant le premier envoi**, A0 fait vérifier que le suivi de la CI et la validation sur iPhone visent le workflow `CI`, pas « le dernier run de `v1` ». Sinon, un run iOS peut cacher l'état du serveur.

### 5.6 Compte Apple gratuit
| Point | État |
|---|---|
| 3 apps par iPhone, 3 appareils, 10 identifiants, profils de 7 jours | vérifié (Apple, « Compare memberships ») |
| Notifications distantes, TestFlight, App Store | non |
| App Groups, trousseau partagé, widget, domaines associés | **non vérifié** : les coches du tableau d'Apple n'ont pas pu être lues. A0 le regarde dans Xcode |

La v1 n'utilise donc aucune capacité particulière. Un widget lira plus tard un extrait local, jamais le jeton. Identifiant d'essai `dev.survol.app.essai` ; `dev.survol.app` est gardé pour le compte payant, car un identifiant pris par une équipe gratuite peut ne pas être réutilisable (doc Microsoft, ancienne).

## 6. Le découpage

**Trois règles** : on n'écrit que dans ses fichiers ; un besoin ailleurs se demande au propriétaire ; une seule migration, `0063`, au lot S1.

**Avant S1** : la branche de Mathieu (D1 à D7, `0062`, CSP du bouton Microsoft, retour après création de compte). S1 part d'elle et relit `session::compte()` une fois fusionnée.

| Lot | Fichiers réservés | Attend | Accepté quand |
|---|---|---|---|
| **S1** Porte de l'app | `src/appli/` (sauf `note.rs`), `templates/appli/connexion.html`, `templates/login.html`, `migrations/0063_*`, `.sqlx/`, `src/config.rs`, `src/rejoindre.rs`, `src/parrainage.rs`, `templates/settings/page.html`, `templates/confidentialite.html`, `deploy/lxc/dashu-restore`, `src/auth/`, `src/oauth/` (visibilité seulement), `src/settings/appareils.rs`, `src/settings/mod.rs`, `src/reinit.rs`, `src/essai.rs`, `src/organisations.rs`, `src/web/headers.rs`, `src/notes/live.rs`, `src/lib.rs`, bloc `ApiUser` de `src/api/mod.rs`, `tests/integration/app_connexion.rs` | Mathieu ; **bloque tout écran réel** | les 9 tests du § 2.3 et les tests 10 à 24 de Nicolas (le 23 est à A0) ; `GET /app/notes/{id}` : billet usé avec session valable → 200, sans session → 401, vivant d'une autre autorisation → 401 et session effacée, aucun 3xx ; tests des exigences 2, 3, 6 et 9 ; relu par Yasmine et Nicolas |
| **S2** API complétée | `src/api/` (sauf le bloc `ApiUser`), `src/tasks/`, `src/files/mod.rs`, `tests/integration/app_contrat.rs`, `ios/SurvolKit/Sources/SurvolKit/Essai/*.json` | rien ; se fusionne après S1 | routes du § 6.1 ; un test compare les champs de chaque JSON d'essai à la vraie réponse |
| **A0** Socle et CI | `Survol.xcodeproj`, `Config/`, `Survol/App`, `Survol/Commun`, `SurvolUITests/`, `.github/workflows/`, `.gitignore` | rien | l'app démarre avec `-essai` ; barre selon `mobile_tabs`, sans plantage quand un onglet disparaît ; `ios.yml` vert en SDK 27 ; captures lisibles ; un commit `ios/Survol` ne lance pas la CI Rust ; `Info.plist` contrôlé (exigence 15), sans `CFBundleURLTypes` |
| **K** SurvolKit | `ios/SurvolKit/` (sauf `Essai/*.json`) | rien | `swift test` vert sous Linux et macOS : décodage, erreurs, 20 appels en 401 → 1 renouvellement, réseau coupé, 429 et 503 → toujours connecté, révocation retentée, brouillons gardés à `invalid_grant`, cache, PKCE (vecteur de la RFC 7636), jours aux changements d'heure, sections de tâches |
| **T** Connexion, Tâches, Agenda | `Survol/Connexion`, `Taches`, `Agenda` | § 5.4 ; réel : S1 | créer, cocher, déplacer, supprimer avec confirmation ; Jour et Mois ; hors ligne lisible ; VoiceOver, très grand texte, Duo ouvert et fermé ; exigences 1, 7, 8 et 14 |
| **N** Notes | `Survol/Notes`, `templates/appli/note.html`, `src/appli/note.rs`, `frontend/editor/`, `static/js/editor.js`, `tests/js` | § 5.4 ; réel : S1 | deux clients écrivent ensemble ; coupure de 60 s puis reprise sans perte ; Duo ouvert en pleine écriture sans perte ; barre au-dessus du clavier ; exigences 10, 11, 12 et 24 |

**Vague 2**, une fois T et N relus : **H** Accueil et Recherche ; **F** Fichiers (`QuickLook`) ; **R** Réglages, avec Confidentialité, CGU et licences. L'export s'ouvre dans Safari (`/settings/donnees`) : Yasmine l'exclut du jeton.

**S3, avant le premier élève** (serveur) : J9, débit par compte (exigence 18), exigences 19 à 26 ; **suppression du compte depuis l'app**, école comprise : `POST /api/app/v1/compte/suppression`, mêmes gardes que `src/settings/suppression.rs:199` (mot de passe, ou `connecte_le` de moins de 10 minutes), à relire par Yasmine.

**S4, avant l'App Store, pas avant l'essai de Rémi** : signaler, bloquer, suspendre (1.2) : le serveur est fait, pour le site et l'app (§ 6.1) ; reste l'écran. J8 (App Attest) avec le compte payant.

**Vague 3** : écritures hors ligne, rappels locaux, widget ; notifications distantes, sans contenu.

**Tout de suite, en parallèle** : S2, A0, K, T et N ; S1 dès que Mathieu a fini. T et N écrivent sur les signatures du § 5.4 et compilent dès que A0 et K sont fusionnés. N essaie sa page avec une session ordinaire du site. **Ordre de fusion** : A0, K, Mathieu, S1, S2, T, N.

### 6.1 Contrat des routes nouvelles
Les quatre premières sont à la racine du site, les autres sous `/api/app/v1`.

| Route | Corps → réponse | Lot |
|---|---|---|
| `GET` et `POST /app/connexion` | voir § 2.1 | S1 |
| `POST /app/jeton` | `{sorte:"code",code,verificateur}` ou `{sorte:"renouvellement",jeton}` → `{acces, renouvellement, expire_dans}` ; 400 `{"error":"invalid_grant"}` ; 503 si l'app est coupée | S1 |
| `POST /app/revoquer` | `{jeton}` → toujours 200 | S1 |
| `GET /app/notes/{id}` | en-tête `X-Survol-Billet`, puis cookie → 200, la page, sans redirection (contenu : N ; billet et session : S1) ; 401, 403 : ordre au § 3.2, point 3 | S1, N |
| `POST /notes/{id}/editeur` | → `{url, billet, expire_dans: 60}` ; 403 en lecture seule | S1 |
| `GET /moi` | → `{id, email, nom, a_mot_de_passe, ecole: string?, lecture_seule, message: string?, modules_coupes: [string], version_min, task_keys, note_keys}` | S2 |
| `POST /tasks/{id}/items`, `PATCH` et `DELETE …/items/{item}` | `{title}`, `{title?, done?}` → la tâche entière ; 50 au plus | S2 |
| `PATCH /tasks/{id}` | `due_date: null` retire le jour et l'heure ; `TaskOut` gagne `done_at` | S2 |
| `PATCH /notes/{id}` | `revision` facultative : 409 si dépassée ; `NoteOut` gagne `revision`, `folder` | S2 |
| `GET /files/{id}/thumb`, `/preview` | JPEG, 404 s'il n'existe pas | S2 |
| `POST /files/{id}/note` | fichier `.md` → note (même espace et dossier), original en corbeille ; 201 `{note, corbeille_jours, deja_fait}`, 200 si rejouée ; 400, 403, 404, 409 (utilisé ailleurs : message), 413 ; `FileOut` gagne `has_thumb` | S2 |
| `PUT /settings/modules/{id}` | `{enabled: bool}` → `{modules_coupes: [string]}`, la liste de `/moi` ; 404 pour un outil inconnu, réservé ou absent du serveur | modules |
| `GET` et `POST /revisions/decks`, `PATCH` et `DELETE …/{id}` | `{id, name, space, cards, due, new, can_manage}` ; corps `{name, space}` ; supprimer et déplacer : `can_manage` seulement (403) | modules |
| `GET` et `POST /revisions/decks/{id}/cards`, `PATCH` et `DELETE /revisions/cards/{id}` | `{id, deck, question, answer, step: 0 à 5 ou null, due_on}` ; corps `{question, answer}` | modules |
| `GET /revisions/session?space&limit` | `{due, new, cards: [{id, deck, question, answer, seen_at}]}` ; 50 au plus, `deck` est le nom | modules |
| `POST /revisions/cards/{id}/answer` | `{known, seen_at}` → `{recorded}` ; faux si la fiche a déjà eu une réponse depuis ce `seen_at` : renvoyer est sans effet. Une réponse compte le jour où elle arrive | modules |
| `GET /minuteur`, `POST …/start`, `pause`, `resume`, `stop`, `extend?minutes`, `done` | → `{now, session: null ou {id, phase: work, paused ou break, title, task_id, space_id, duration_s, break_s, remaining_s, elapsed_s, phase_s, ends_at}}` ; `start` : `{task_id?, space?, minutes?, break_minutes?}`, 409 si une séance court ; `GET …/week?date` : le bilan | modules |
| `GET` et `POST /candidatures`, `GET`, `PATCH`, `DELETE …/{id}` | comme `/api/v1` ; écran natif dans `Survol/Candidatures` ; fichiers joints, relance et événement d'entretien : sur le site | modules |
| `GET /tableaux?space` et `POST /tableaux` | → `{id, title, space, updated_at}`, le dernier modifié d'abord ; corps `{title?, space}`, `title` rendu jamais vide (« Sans titre ») ; 400 au-delà de 50 par espace ou 200 en tout, corbeille comprise | modules |
| `PATCH` et `DELETE /tableaux/{id}` | `{title}` → le tableau ; 204, dans la corbeille : `kind: "tableau"` dans `GET /trash`, `POST /trash/tableau/{id}/restore` | modules |
| `POST /tableaux/{id}/editeur` | → `{url, billet, expire_dans: 60}`, permis en lecture seule (§ 3.6) | modules |
| `GET /app/tableaux/{id}` | à la racine du site, comme `/app/notes/{id}` | modules |

#### Renvoyer une tâche sans la créer deux fois
`POST /tasks` accepte `key`, facultatif : 8 à 64 lettres sans accent, chiffres ou tirets (un UUID convient). Une clé par tâche, tirée avant le premier essai et gardée jusqu'à une réponse.

- **`GET /moi` rend `task_keys: true`** quand le serveur connaît `key`. Absent, le lire comme faux : un serveur plus ancien ignore la clé et créerait un doublon.
- **201** : la tâche. Même clé rejouée : la tâche du premier envoi, telle qu'elle est maintenant ; le corps du second envoi est ignoré, même différent ou invalide.
- **410** : la tâche a été créée, puis supprimée, ou son espace n'est plus accessible (quitté, à la corbeille). Rien n'est recréé : retirer l'envoi de la file, ne pas réessayer.
- **400** : clé mal formée, ou corps refusé. Après un refus du corps, la clé reste libre : corriger et renvoyer avec la même.
- 401, 403, 429, 5xx ou coupure : comme ailleurs, garder l'envoi et sa clé.
- La clé est propre au compte, et gardée tant que le compte existe : un envoi très en retard reste sans danger.

**Une note, de même** : `POST /notes` accepte `key`, avec les mêmes règles et les mêmes codes ; `GET /moi` rend alors `note_keys: true`. Une note à la corbeille compte comme supprimée : 410, et elle revient avec son texte si on la restaure. Les tags se posent juste après la note : si la coupure tombe entre les deux, la note rejouée revient sans eux.

#### Redemander la fin d'un envoi de fichier
Si la réponse au dernier morceau se perd, **renvoyer le même `PUT /files/uploads/{upload}?offset=…`**, jamais ouvrir un nouvel envoi. Le corps peut alors être vide : le serveur sait que l'envoi est fini.

- **201** et le fichier : la fin a bien eu lieu, une seule fois. Vrai pendant 24 heures.
- **200** ou **409** `{received}` : l'envoi n'était pas fini, reprendre à `received`.
- **503** : une demande sur ce même envoi est encore en cours (le serveur range peut-être le fichier). Attendre quelques secondes et refaire le même `PUT`.
- **410** : le fichier a été reçu, puis supprimé, ou son espace n'est plus accessible. Rien n'est recréé : retirer l'envoi de la file.
- **404** : envoi inconnu, abandonné, ou fini depuis plus de 24 heures. Avant de tout renvoyer, regarder si le fichier est déjà dans la liste.

Un corps vide sur un envoi **pas** fini ne perd rien : le serveur rend `received`. `DELETE` sur un envoi fini répond 404 et ne touche pas au fichier.

#### Signaler et bloquer (S4)
Les mêmes handlers que `/api/v1` (`src/api/signalements.rs`). Tout répond **404 tant que `SIGNALEMENT_ACTIF` est éteint** : l'app cache alors l'entrée (`GET /reports/reasons` suffit pour le savoir). Permis en lecture seule. Un compte suspendu reçoit 401, comme partout.

| Route | Corps → réponse |
|---|---|
| `GET /reports/reasons` | → `[{id, label}]`, dans l'ordre d'affichage |
| `GET /reports` | → les signalements du compte : `[{id, target, reason, date, status}]` ; `reason`, `date` et `status` sont des textes prêts à afficher |
| `POST /reports` | `{type, id, reason, excerpt?, text?, notify_school?, school_reads?}` → 201 sans corps, même si c'était déjà signalé |
| `GET /blocks` | → `[{id, name}]` |
| `GET /blocks/{user}` | → `{name, spaces: {mine: [nom], theirs: [nom], unchanged: [nom]}}`, à montrer avant de confirmer : l'autre sort de `mine`, on sort de `theirs`, `unchanged` ne bouge pas |
| `PUT` et `DELETE /blocks/{user}` | → 204 |

- `type` : `note`, `space`, `person` (numéro du compte), `message` ou `conversation`. `excerpt` ne sert que pour une note ; pour un message ou une conversation, le serveur copie lui-même l'extrait. `excerpt` et `text` : 1 000 caractères au plus. `notify_school` : prévenir aussi l'école (date et motif seulement), pour un compte d'école.
- 404 : la chose n'existe pas **ou** le compte ne la voit pas ; ne pas faire la différence à l'écran. 400 : montrer `error` tel quel (motif absent, sa propre note, 10 signalements en 24 heures, personne pour lire ce signalement).
- **L'accord.** Si le signalement ne peut pas aller à l'administrateur de Survol, le référent de l'école le lira. Le premier envoi répond alors 400, rien n'est enregistré, et la réponse porte ce qu'il faut montrer :
  `{"error": "…", "school_reads": {"title": "…", "paragraphs": ["…", "…"], "agree": "…"}}`
  L'app affiche `title`, les deux `paragraphs` et `error` **mot pour mot, en entier**, laisse modifier le texte, puis renvoie le même corps avec `"school_reads": true` seulement si la personne a coché `agree`. Case jamais cochée d'avance, accord jamais gardé pour le signalement suivant. Ne pas envoyer `true` au premier essai : l'accord serait donné sans avoir lu. Un 400 sans `school_reads` est un refus simple.
- En haut de l'écran, comme sur le site : « Danger immédiat ? Appelle le 17 ou le 112. Harcèlement en ligne : le 3018, gratuit et confidentiel. », avec les liens `tel:`.
- Avant l'envoi : « Ton signalement est lu par l'administrateur de Survol. Survol ne dit pas à la personne concernée qui a signalé. » Pour un message : « Une copie de ce message et de ceux qui l'entourent (3 avant, 2 après) part avec ton signalement. Le reste de la conversation n'est pas ouvert. » Pour une conversation : « Une copie des 10 derniers messages part avec ton signalement. Le reste de la conversation n'est pas ouvert. » Quand `school_reads` arrive, ces phrases disparaissent, sauf « Survol ne dit pas… » : c'est l'école qui lit, sans copie.

#### Annonces
`GET /annonces` → `{annonces: [{id, titre, texte, lien: string?, publiee_le, effet_le: date?, fin_le, lue_le: date?, a_lire, reduite}]}` ; vaut affichage, donc à n'appeler que pour les montrer. `POST /annonces/{id}/lue` → `{lue_le}`. `a_lire` : bandeau avec « J'ai compris » ; `reduite` : une ligne qui rouvre le texte ; sinon, historique. Texte brut. Permis en lecture seule.

#### Messages : l'accord, et les comptes personnels
- **Sans accord** : `GET /messaging/conversations` répond 200, `{"conversations": [], "unread": int, "agreement": {version, title, paragraphs: [string], agree, decline: string?}}`. Montrer les textes tels quels. `unread` peut dépasser 0 : après le 8 janvier, on peut recevoir un message avant d'avoir ouvert Messages ; toujours 0 après un refus. `decline` nul : la personne a déjà refusé ; ne pas remettre l'écran en avant. Toutes les autres routes de `/messaging` répondent 404, réglages compris.
- `PUT /messaging/agreement` `{version}` → 204 ; 409 si les conditions ont changé (relire, montrer de nouveau). `DELETE /messaging/agreement` → 204, pour refuser comme pour retirer. Les deux sont permis en lecture seule.
- **Avec accord** : pas d'`agreement` dans la liste ; `GET /messaging/settings` → `{read_receipts, agreement: {accepted_at: int, withdraw}}`. `accepted_at` est en secondes Unix ; `withdraw` dit ce que fait le retrait. `PUT /messaging/settings` ne change pas : `{read_receipts}`.
- **404 sur la liste** : pas de messagerie pour ce compte (éteinte, ou école qui ne l'a pas ouverte). Tout compte personnel l'a.
- **Demandes par `@nom`** (comptes personnels). `GET /messaging/conversations` gagne `requests`, `null` pour une école : `{enabled, question: {title, help, yes, no}?, note, received: [{id, from: {id, name, initials, color}, username, at}], sent: [{username, at}]}`. `at` en secondes Unix. Les demandes reçues comptent dans `unread`.
  - `question` présente : la montrer une fois, avec deux boutons de même poids ; répondre par `PUT /messaging/settings` `{requests: true|false}`. Sans réponse, c'est non. `agreement` porte la même question dans `requests`, facultative ; `PUT /messaging/agreement` accepte alors `{version, requests?}`.
  - `POST /messaging/requests` `{username}` → 200 `{conversation: int?}`. `null` : montrer « Demande envoyée » et `note`, **sans rien supposer d'autre** ; un numéro : on pouvait déjà lui écrire, ouvrir la conversation. 400 : montrer `error` (nom mal formé, déjà demandé, plafond) ; il ne dépend que de l'expéditeur.
  - `POST /messaging/requests/{id}/answer` `{accept}` → `{conversation: int?}`. 404 : la demande n'est plus là, relire.
  - Montrer « Nom (@nom) voudrait t'écrire », toujours avec le `@nom` et sans photo, puis Accepter, Refuser, Bloquer (`/blocks/{from.id}`) et Signaler (`/reports`, `type: person`). « Si tu refuses, cette personne n'en est pas prévenue. »
  - Ne jamais proposer ni compléter un `@nom` : une ligne « Envoyer une demande à @… » dès que la saisie commence par `@` et compte 3 signes au moins, qu'il existe ou non.
  - Canal en direct : `{"type": "request"}`, relire la liste. À deux, l'événement `rejoint` veut dire « a accepté la demande ».
  - `GET /messaging/settings` gagne `requests: bool?` ; dans le `PUT`, un champ absent ne change rien.
- **Aucun nouvel état** : une conversation reste `open` quand on ne partage plus d'espace, et quand l'autre retire son accord ; l'envoi rend alors un 400 à montrer tel quel.

Les handlers étant partagés, les champs ajoutés apparaissent aussi dans `/api/v1` et le connecteur. L'app ignore un champ inconnu ; un champ ne change jamais de sens ni de type ; `version_min` permet de demander une mise à jour.

## 7. Risques, du plus grave au moins grave
1. **Une porte nouvelle vers les comptes d'école.** Parade : préfixe, tables et routeur à part, fermée école par école par défaut, tests du § 2.3, relecture de Yasmine et Nicolas. On ne dira jamais « impossible d'envoyer des données à une IA ».
2. **La connexion Microsoft** n'a jamais servi en vrai : la CSP est corrigée par Mathieu, le secret reste à créer. C'est la première minute de la démonstration.
3. **Clavier et `WKWebView`** : la partie la plus fragile de l'app. N commence par là, sur un vrai iPhone.
4. **Compiler tard** : les agents n'ont pas de Swift dans l'atelier, et la CI ne voit que `v1`. Parades : petits commits, A0 et K d'abord, le Mac de Rémi.
5. **Perte de texte** en arrière-plan ou en tunnel : brouillon, `revision`, copie, et un essai en mode avion à chaque version.
6. **Relecture d'Apple** : éditeur servi par le site (repli au § 3.1), app trop web (4.2), contenu entre utilisateurs (1.2), Google (4.8).
7. **Une autre app du téléphone peut imiter Survol** au retour de connexion, jusqu'au lien universel (compte payant). Parades : page jamais sautée, PKCE, texte d'avertissement.
8. **7 jours** : l'app de Rémi expire. La réinstaller la veille d'une démonstration.

## 8. Questions pour Rémi
1. **Ouvrir l'app aux comptes d'école et gratuits**, avec ce jeton à part ? Recommandation : oui, école par école. Sans cela, aucun étudiant du pilote n'a d'app. Le connecteur Claude leur reste fermé.
2. **Durée de connexion** : 30 jours sans usage, et reconnexion obligatoire tous les 90 jours pour une école ? Recommandation : oui.
3. **Réserver `dev.survol.app`** pour l'App Store ? L'identifiant est définitif après la première publication. Recommandation : oui.

Laissés de côté : Accueil du téléphone différent de celui de l'ordinateur, notes au-delà de 100, iPad, partage de fichiers, gestion des membres, conversions.
