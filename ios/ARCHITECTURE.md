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
- **Mois de l'agenda** : couvert, une grille fait 42 jours. Le téléphone a Jour et Mois, pas Semaine (décision de Rémi, 21 déc.).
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

### 2.1 Déroulé
Nouveau module `src/appli/`. On garde le principe d'OAuth (code, PKCE S256, `etat`), pas les routes du connecteur : sans `client_id`, `resource` ni enregistrement, aucun croisement avec Claude n'est possible (J3).

1. L'app ouvre `GET /app/connexion?defi&etat&canal` dans `ASWebAuthenticationSession`, session de Safari partagée (pas de Microsoft à retaper).
2. Le handler prend `Ctx`. Sans session, `Ctx` retient l'adresse, montre `/login` et y ramène (`src/auth/session.rs:705`, `src/auth/mod.rs:54`). Mot de passe, Google et Microsoft marchent sans formulaire nouveau, et **toutes** les règles de `Ctx` valent.
3. Page « Ouvrir Survol sur cet iPhone » : adresse du compte, Continuer, Changer de compte. **Jamais sautée** (exigence 3).
4. `POST /app/connexion` crée un code (60 s, usage unique) et renvoie à `dev.survol.app:/retour?code&etat`. L'adresse est une constante du serveur, jamais un paramètre.
5. L'app vérifie `etat`, puis `POST /app/jeton` rend `{acces, renouvellement, expire_dans}`.

- **Moyens de connexion choisis par le serveur** : `canal` vaut `essai` (Xcode) ou `store`. Pour `store`, `/login` cache Google (4.8) ; un réglage du serveur le change sans nouvelle version. Aucun prix ni lien vers les tarifs dans ce parcours.
- La CSP de la page permet `form-action 'self' dev.survol.app:`. Essai Chromium du 22 déc. : bloqué sans cela, non bloqué avec. WebKit : à prouver.
- `/app/connexion` entre dans `essai::ecriture_permise` (`src/essai.rs:53`) : un compte en lecture seule doit pouvoir se connecter.
- Schéma privé et non lien `https` : `Callback.https` exige un domaine associé (doc Apple), capacité non confirmée avec un compte gratuit. Lien universel plus tard.

### 2.2 Les jetons
- Préfixe `survolapp_`, empreintes SHA-256 seules en base, migration `0062` (J1) :
  - `app_autorisations` : `id, user_id (cascade), nom, cree_le, vu_le, expire_le, fin_le, connecte_le, session_epoch, par_microsoft` ;
  - `app_jetons` : `hash, autorisation_id (cascade), sorte (code, acces, renouvellement), defi, expire_le, utilise_le` ;
  - `organisations.app_ouverte`, **0 par défaut** : une école s'ouvre par `dashu organisation app <n> on` (J6). `APP_IOS=off` coupe tout.
- Accès : 1 h, en mémoire. Renouvellement : changé à chaque usage, trousseau `AfterFirstUnlockThisDeviceOnly`, non synchronisable. Tous les renouvellements déjà utilisés sont gardés : un ancien qui revient coupe l'autorisation, sauf le dernier pendant 30 s (réponse perdue en route).
- Durée proposée par Yasmine : 30 jours sans usage ; fin absolue à 90 jours pour une école (question 2).
- À chaque requête, la même règle que `Ctx` (fonction partagée, pas recopiée) : compte autorisé, école non fermée et app ouverte, `session_epoch`, « Microsoft seul », essai, modules coupés (J5).
- L'usage de l'app note `activite_jour` (`src/settings/appareils.rs:86`) : sinon un élève qui n'a que l'app compte comme inactif dans les chiffres du pilote.
- **J7 (requêtes signées), pas dans ce lot.** Il s'insérera à deux endroits : `appli::garde` côté serveur (avec une colonne `cle` sur `app_autorisations`), et la méthode unique de `ClientAPI` qui prépare chaque requête.

### 2.3 La frontière exacte
Un routeur à part, `/api/app/v1`, sous le middleware `appli::garde`. Celui-ci vérifie le jeton et dépose un `ApiUser` dans la requête ; l'extracteur `ApiUser` le prend s'il est là. **Les handlers sont ceux de `/api/v1`, réutilisés, pas recopiés.** Sur `/api/v1`, personne ne dépose rien : le jeton d'app y reçoit 401. La liste blanche est le routeur lui-même (J2).

| Présent dans `/api/app/v1` | Absent |
|---|---|
| `/tasks` et sous-tâches, `/notes`, `/calendar`, `/calendar/refresh`, `/events` | `/mcp`, Mémoire, 1Life, Portfolio, Journal |
| `/files` (liste, contenu, vignette, envoi, modification, suppression), `/folders`, `/trash` | liens de partage, conversions, `/jobs`, sources d'agenda |
| `GET /spaces`, `GET /spaces/{slug}`, `/dashboard`, `GET …/tools` | créer, archiver, quitter ou supprimer un espace ; membres ; invitations |
| `/settings`, `/settings/avatar`, `/moi`, `/deconnexion`, `/notes/{id}/editeur` | jetons, connexions, mot de passe, export complet, instance |

**Tests qui la prouvent** (`tests/integration/app_connexion.rs`) :
1. Comptes d'école ouverte, Basic paiement allumé et personnel : chacun se connecte et lit `/tasks`.
2. **Inventaire** : les routes de `/api/app/v1` sont comparées à une liste écrite en dur ; une route ajoutée sans la liste fait échouer le test.
3. Jeton d'app sur **chaque** route de `/api/v1` et sur `/mcp` (`initialize`, `tools/list`, `tools/call`) → 401. Sur `/memoire`, `/1life`, `/settings/connexions` → `/login`.
4. Jeton personnel, jeton de Claude et `API_TOKEN` sur `/api/app/v1` → 401. Code de Claude sur `/app/jeton`, code d'app sur `/oauth/token` → refus.
5. Compte d'école : toujours refusé par l'API, `/mcp` et `/oauth/authorize`. Les tests actuels (`organisations.rs:715`) ne changent pas dans les commits de l'app (J10).
6. Pas d'échelle (J4) : créer un jeton, autoriser une application, changer le mot de passe, lier un compte → refus, 0 ligne de plus dans `access_tokens` et `oauth_grants`.
7. Coupures → 401 à la requête suivante : appareil retiré, « déconnecter les autres », mot de passe changé, compte retiré, école fermée ou app coupée (l'école voisine continue), « Microsoft seul » activé après coup.
8. Renouvellement : R0 → R1 → R2 puis R0 → tout tombe ; deux demandes en parallèle ; grâce de 30 s.
9. Deux comptes, deux écoles : même 404 pour une ressource d'autrui et une ressource inconnue.

Toute requête nouvelle sur `users` s'ajoute à `tests/requetes_comptes.txt`, avec sa raison.

### 2.4 Révoquer, être coupé
- Site : Réglages › Compte › Appareils connectés liste aussi les `app_autorisations`, avec « Déconnecter ». Pas dans Connexions, qui rend 404 à une école (`src/settings/connexions.rs:275`).
- « Déconnecter les autres », mot de passe changé ou réinitialisé : ces lignes tombent aussi.
- App : « Se déconnecter » révoque, puis efface trousseau, cache, brouillons et données web, **même sans réseau** (révocation retentée ensuite). Le trousseau est vidé au premier lancement après une installation.
- **Seul un refus du renouvellement déconnecte.** Réseau absent, 429 et 5xx : jamais.
- Sans contact réussi depuis 30 jours, l'app efface ses copies à l'ouverture.

## 3. L'éditeur de notes (lots S1 et N)

### 3.1 Embarqué ou servi par Survol : servi
**Raison** : 2.5.2 vise le code téléchargé qui change les fonctions *de l'app* ; une page affichée par WebKit est prévue par 2.5.6, et 4.7 admet du HTML5 et du JavaScript hors du paquet. Page et serveur sont livrés ensemble : jamais un vieil éditeur face à un nouveau schéma, et le contrôle d'origine du direct reste tel quel.
**Risque** : un relecteur peut l'entendre autrement, comme Antoine ; 4.7.2 interdit d'ouvrir des fonctions natives à ces pages, d'où un pont minimal.
**Repli, si Apple le demande** : le même paquet JavaScript copié dans l'app. Il faudra alors une version de schéma à l'ouverture du direct (refus `perime` → l'app reste en lecture) et une origine admise dans `live.rs`. Dès maintenant, la page annonce `version` et `schema` dans `pret` : le repli ne changera pas le pont.

### 3.2 Ouvrir la zone web sans exposer le jeton (exigences 9 et 10)
1. `POST /api/app/v1/notes/{id}/editeur` rend `{"url":"/app/notes/12?billet=…"}` : 60 s, usage unique, lié à l'autorisation et à la note, gardé en mémoire du serveur.
2. La `WKWebView` (`WKWebsiteDataStore.nonPersistent()`) ouvre l'adresse. Le serveur consomme le billet, pose une session et redirige vers `/app/notes/12`.
3. Cette session est **bridée** : le compte est rangé sous `uid_app`, jamais `uid`, sans `SIGNED_IN_AT`. Tout code qui ne connaît pas cette clé (`/login`, `/oauth/authorize`, Google, Microsoft) voit un visiteur anonyme : fermé par défaut.
4. `Ctx` n'accepte `uid_app` que sur : `GET /app/notes/{id}`, `GET /notes/{id}/live`, `POST /notes/{id}`, `GET /files/{id}/raw`, `/thumb`, `/preview`, `POST /files/uploads`, `PUT /files/uploads/{id}`. Elle meurt avec l'autorisation, ou après 12 h sans activité. Le battement du direct la revérifie.
5. Seuls l'origine exacte de Survol et `/app/notes/` s'ouvrent dans la vue. `https` part dans Safari après un geste, `mailto` après confirmation, tout autre schéma est refusé.

### 3.3 La page `/app/notes/{id}`
Gabarit seul (sans `layout.html`, htmx ni `app.js`) : titre, éditeur, champs que lit `frontend/editor.js`. Même `editor.js`, plus `frontend/editor/pont.js`. `runFormat` de `mobile.js` est exporté, pas recopié. CSP du site, avec `img-src 'self' data:` : aucune image distante ne se charge (exigence 24). Rien de payant sur la page. Largeur fluide : elle change quand un iPhone Duo s'ouvre, sans rechargement.

### 3.4 Le pont (version 1)
| Sens | Message |
|---|---|
| page → app, `messageHandlers.survol` | `{type:"pret",version:1,schema:1}` |
| | `{type:"etat",valeur:"enregistre"\|"en_cours"\|"hors_ligne"\|"conflit"\|"partie"\|"complet"}` |
| | `{type:"selection",actifs:["strong","h1",…],annuler:bool,retablir:bool}` |
| | `{type:"pairs",liste:[{nom,initiales,couleur}]}` |
| | `{type:"brouillon",titre,md,revision}`, au plus 1 par seconde, tant que tout n'est pas enregistré |
| app → page, `callAsyncJavaScript` avec arguments | `survolEditeur.format("h1"\|"strong"\|"em"\|"bullet"\|"ordered"\|"task"\|"code")`, `.annuler()`, `.retablir()`, `.terminer()` (promesse tenue une fois enregistré) |

Cadre principal et origine vérifiés ; types et tailles bornés (1 Mio) ; message inconnu ignoré ; aucun message ne lit un jeton ou un fichier.

**Clavier** : une sous-classe de `WKWebView` rend `inputAccessoryView` nul ; la barre de format est une vue SwiftUI en `safeAreaInset(edge: .bottom)`, donc en vrai Liquid Glass. À prouver en premier, sur iOS 26 **et** 27.3 : des défauts du clavier avec `WKWebView` sont signalés sur iOS 26 (forum Apple 802159), leur sort dans iOS 27 n'est pas connu. Repli : la barre `.fmt-bar` du site.

### 3.5 Lecture, réseau, perte
- Lecture **native** depuis `body_md` en cache : immédiate, hors ligne, sans HTML brut ni image distante (exigence 12). « Modifier » ouvre la zone web et demande le réseau.
- Coupure : `live.js` garde les étapes et reconnecte (1 à 15 s). L'app affiche « hors ligne » et range chaque `brouillon` dans un fichier.
- Arrière-plan : `terminer()` sous `beginBackgroundTask`. Processus web tué : nouveau billet, puis rechargement.
- Au retour, un brouillon non confirmé part par `PATCH` avec sa `revision`. Sur 409, l'app crée une note « Titre (copie de l'iPhone) ». **Rien n'est écrasé ni perdu en silence.**

## 4. Les données dans l'app
- **Modèles** : `struct` `Codable, Sendable`, mêmes noms de champs que l'API. `Jour` et `Heure` sont des types à part, calculés à Paris : jamais une `Date` pour une échéance.
- **Cache : des fichiers.** Un JSON par réponse dans `Application Support/cache-v1/<compte>/`, écriture atomique, protection `completeUnlessOpen`, hors sauvegarde iCloud ; `URLCache` sans disque (exigence 13). SwiftData ne se teste pas sous Linux et demande des migrations ; SQLite demande un schéma et une liaison C. Les volumes sont petits (500 tâches, 100 notes). Changer de format : `cache-v2`, et on efface l'ancien.
- **Lecture** : le cache, puis le réseau, puis la mise à jour. Chaque écran sait la date des données et s'il est hors ligne.
- **Hors ligne en v1, en lecture** : tâches, 100 notes récentes (textes chargés en Wi-Fi), agenda du mois et du suivant, listes de fichiers.
- **Écriture en v1** : en ligne. L'écran change tout de suite, et revient en arrière avec un message si le serveur refuse.
- **Plus tard** : une file d'écritures dans un fichier, rejouée dans l'ordre. Tâches et événements : un `PATCH` n'envoie que les champs changés, le dernier gagne. Notes : `revision` et copie. Avant cette file, `POST` devra accepter une clé d'unicité.

## 5. Le projet

### 5.1 SDK 27, iOS 26 minimum
- Rémi a Xcode 27.3 et le simulateur iOS 27.3. Côté CI, l'image GitHub avec Xcode 27 est disponible depuis octobre 2026, étiquette `xcode-27` (annoncée en préversion, à confirmer par A0). `macos-26` n'a que Xcode 26, donc un autre SDK : ne pas l'utiliser.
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
public protocol Coffre: Sendable { func lire() throws -> String?; func ecrire(_ renouvellement: String?) throws }
public enum Methode: String, Sendable { case post = "POST", patch = "PATCH", put = "PUT" }
public struct Lu<T: Sendable>: Sendable { public let valeur: T; public let date: Date; public let horsLigne: Bool }
public enum ErreurSurvol: Error, Equatable {
  case deconnecte, horsLigne, lectureSeule(String), conflit, refus(code: Int, message: String), illisible
}
public actor ClientAPI {
  public init(base: URL, transport: any Transport, coffre: any Coffre, cache: Cache)
  /// Émet le cache s'il existe, puis la réponse du serveur.
  public nonisolated func lire<T: Codable & Sendable>(_ chemin: String, _ query: [String: String]) -> AsyncThrowingStream<Lu<T>, Error>
  public func ecrire<C: Encodable & Sendable, T: Decodable & Sendable>(_ methode: Methode, _ chemin: String, _ corps: C) async throws -> T
  public func supprimer(_ chemin: String) async throws
}
```
Les chemins sont relatifs à `/api/app/v1`. L'acteur est seul à renouveler le jeton. Chaque écran a un modèle `@Observable @MainActor` qui reçoit `ClientAPI`. L'argument `-essai` (Debug seulement) branche `TransportEssai`, qui sert les JSON de `Essai/` : **tous les écrans se construisent sans serveur ni compte**.

### 5.5 Vérifier
- **SurvolKit** : `swift test` sur Linux, dans la CI. Le PC de Rémi joint `download.swift.org` (vérifié, archive de 1 Go), mais Swift n'y est pas installé ; l'installer sans root est à prouver.
- **App** : workflow séparé `ios.yml`, sans signature : compilation, tests, captures en clair, en sombre et en grand texte, sur les tailles du § 5.2 que l'image propose.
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

**Trois règles** : on n'écrit que dans ses fichiers ; un besoin ailleurs se demande au propriétaire ; une seule migration, `0062`, au lot S1.

**Hors de ces lots, avant S1** : les défauts D1 à D7 (Mathieu). Deux autres, trouvés ici, sont à lui confier :
- le bouton Microsoft est un `POST` qui redirige vers `login.microsoftonline.com`, absent de `form-action` (`src/web/headers.rs:31`). Chromium **bloque** ce cas (essai sur une page réduite, même règle) : la connexion Microsoft ne partirait pas ;
- `src/auth/microsoft.rs:1050` renvoie à `/` après une création de compte, au lieu de `after_sign_in` : l'élève resterait sur le site au lieu de revenir dans l'app.

| Lot | Fichiers réservés | Attend | Accepté quand |
|---|---|---|---|
| **S1** Porte de l'app | `src/appli/` (sauf `note.rs`), `templates/appli/connexion.html`, `templates/login.html`, `migrations/0062_*`, `src/auth/`, `src/oauth/` (visibilité seulement), `src/settings/appareils.rs`, `src/settings/mod.rs`, `src/reinit.rs`, `src/essai.rs`, `src/organisations.rs`, `src/web/headers.rs`, `src/notes/live.rs`, `src/lib.rs`, bloc `ApiUser` de `src/api/mod.rs`, `tests/integration/app_connexion.rs` | Mathieu ; **bloque tout écran réel** | les 9 tests du § 2.3 ; tests des exigences 2, 3, 6 et 9 ; relu par Yasmine et Nicolas |
| **S2** API complétée | `src/api/` (sauf le bloc `ApiUser`), `src/tasks/`, `src/files/mod.rs`, `tests/integration/app_contrat.rs`, `ios/SurvolKit/Sources/SurvolKit/Essai/*.json` | rien ; se fusionne après S1 | routes du § 6.1 ; un test compare les champs de chaque JSON d'essai à la vraie réponse |
| **A0** Socle et CI | `Survol.xcodeproj`, `Config/`, `Survol/App`, `Survol/Commun`, `SurvolUITests/`, `.github/workflows/`, `.gitignore` | rien | l'app démarre avec `-essai` ; barre selon `mobile_tabs`, sans plantage quand un onglet disparaît ; `ios.yml` vert en SDK 27 ; captures lisibles ; un commit `ios/Survol` ne lance pas la CI Rust ; `Info.plist` contrôlé (exigence 15) |
| **K** SurvolKit | `ios/SurvolKit/` (sauf `Essai/*.json`) | rien | `swift test` vert sous Linux et macOS : décodage, erreurs, 20 appels en 401 → 1 renouvellement, réseau coupé → toujours connecté, cache, PKCE (vecteur de la RFC 7636), jours aux changements d'heure, sections de tâches |
| **T** Connexion, Tâches, Agenda | `Survol/Connexion`, `Taches`, `Agenda` | § 5.4 ; réel : S1 | créer, cocher, déplacer, supprimer avec confirmation ; Jour et Mois ; hors ligne lisible ; VoiceOver, très grand texte, Duo ouvert et fermé ; exigences 1, 7, 8 et 14 |
| **N** Notes | `Survol/Notes`, `templates/appli/note.html`, `src/appli/note.rs`, `frontend/editor/`, `static/js/editor.js`, `tests/js` | § 5.4 ; réel : S1 | deux clients écrivent ensemble ; coupure de 60 s puis reprise sans perte ; Duo ouvert en pleine écriture sans perte ; barre au-dessus du clavier ; exigences 10, 11, 12 et 24 |

**Vague 2**, une fois T et N relus : **H** Accueil et Recherche ; **F** Fichiers (`QuickLook`) ; **R** Réglages, avec Confidentialité, CGU et licences. L'export s'ouvre dans Safari (`/settings/donnees`) : Yasmine l'exclut du jeton.

**S3, avant le premier élève** (serveur) : J9, débit par compte (exigence 18), exigences 19 à 26 ; **suppression du compte depuis l'app**, école comprise : `POST /api/app/v1/compte/suppression`, mêmes gardes que `src/settings/suppression.rs:199` (mot de passe, ou `connecte_le` de moins de 10 minutes), à relire par Yasmine.

**S4, avant l'App Store, pas avant l'essai de Rémi** : signaler, bloquer, suspendre (1.2) : rien n'existe dans le code. À faire une fois, pour le site et l'app. J8 (App Attest) avec le compte payant.

**Vague 3** : écritures hors ligne, rappels locaux, widget ; notifications distantes, sans contenu.

**Tout de suite, en parallèle** : S2, A0, K, T et N ; S1 dès que Mathieu a fini. T et N écrivent sur les signatures du § 5.4 et compilent dès que A0 et K sont fusionnés. N essaie sa page avec une session ordinaire du site. **Ordre de fusion** : A0, K, Mathieu, S1, S2, T, N.

### 6.1 Contrat des routes nouvelles
Les trois premières sont à la racine du site, les autres sous `/api/app/v1`.

| Route | Corps → réponse | Lot |
|---|---|---|
| `GET` et `POST /app/connexion` | voir § 2.1 | S1 |
| `POST /app/jeton` | `{sorte:"code",code,verificateur}` ou `{sorte:"renouvellement",jeton}` → `{acces, renouvellement, expire_dans}` ; 400 `{"error":"invalid_grant"}` | S1 |
| `GET /app/notes/{id}?billet` | la page de l'éditeur (contenu : N ; billet et session : S1) | S1, N |
| `POST /deconnexion` | → 204 | S1 |
| `POST /notes/{id}/editeur` | → `{url, expire_dans: 60}` ; 403 en lecture seule | S1 |
| `GET /moi` | → `{id, email, nom, ecole: string?, lecture_seule, message: string?, modules_coupes: [string], version_min}` | S2 |
| `POST /tasks/{id}/items`, `PATCH` et `DELETE …/items/{item}` | `{title}`, `{title?, done?}` → la tâche entière ; 50 au plus | S2 |
| `PATCH /tasks/{id}` | `due_date: null` retire le jour et l'heure ; `TaskOut` gagne `done_at` | S2 |
| `PATCH /notes/{id}` | `revision` facultative : 409 si dépassée ; `NoteOut` gagne `revision`, `folder` | S2 |
| `GET /files/{id}/thumb`, `/preview` | JPEG, 404 s'il n'existe pas | S2 |

Les handlers étant partagés, les champs ajoutés apparaissent aussi dans `/api/v1` et le connecteur. L'app ignore un champ inconnu ; un champ ne change jamais de sens ni de type ; `version_min` permet de demander une mise à jour.

## 7. Risques, du plus grave au moins grave
1. **Une porte nouvelle vers les comptes d'école.** Parade : préfixe, tables et routeur à part, fermée école par école par défaut, tests du § 2.3, relecture de Yasmine et Nicolas. On ne dira jamais « impossible d'envoyer des données à une IA ».
2. **La connexion Microsoft** : bloquée par la CSP dans notre essai, et jamais utilisée en vrai (secret non créé). C'est la première minute de la démonstration.
3. **Clavier et `WKWebView`** : la partie la plus fragile de l'app. N commence par là, sur un vrai iPhone.
4. **Compiler tard** : les agents n'ont pas de Swift dans l'atelier, et la CI ne voit que `v1`. Parades : petits commits, A0 et K d'abord, le Mac de Rémi.
5. **Perte de texte** en arrière-plan ou en tunnel : brouillon, `revision`, copie, et un essai en mode avion à chaque version.
6. **Relecture d'Apple** : éditeur servi par le site (repli au § 3.1), app trop web (4.2), contenu entre utilisateurs (1.2), Google (4.8).
7. **7 jours** : l'app de Rémi expire. La réinstaller la veille d'une démonstration.

## 8. Questions pour Rémi
1. **Ouvrir l'app aux comptes d'école et gratuits**, avec ce jeton à part ? Recommandation : oui, école par école. Sans cela, aucun étudiant du pilote n'a d'app. Le connecteur Claude leur reste fermé.
2. **Durée de connexion** : 30 jours sans usage, et reconnexion obligatoire tous les 90 jours pour une école ? Recommandation : oui.
3. **Réserver `dev.survol.app`** pour l'App Store ? L'identifiant est définitif après la première publication. Recommandation : oui.

Laissés de côté : Accueil du téléphone différent de celui de l'ordinateur, notes au-delà de 100, iPad, partage de fichiers, gestion des membres, conversions.
