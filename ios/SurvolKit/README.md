# SurvolKit

Le cœur de l'app iPhone de Survol, **sans interface** : modèles, client de l'API, connexion (PKCE), cache en fichiers, logique (sections de tâches, agenda, semaines, fuseaux). Il se teste sous Linux comme sous macOS. Il ne connaît ni `URLSession`, ni le trousseau, ni CryptoKit : l'app les injecte (`Transport`, `Coffre`).

## Contrat avec l'app

- `ClientAPI(base:transport:coffre:cache:)` : `base` est **la racine du serveur** (`https://…`), sans `/api/app/v1` ; les chemins de `lire`, `ecrire` et `supprimer` sont relatifs à `/api/app/v1`.
- **Modèles** : mêmes noms de champs que l'API (`due_date`, `body_md`, `all_day`…), sans conversion de clés. Jours : `Jour`, heures : `Heure`, instants : `Horodatage` (garde le décalage du serveur). Jamais une `Date` pour une échéance.
- **Seul `invalid_grant` déconnecte** (`ErreurSurvol.deconnecte`). Réseau absent, 429, 503 et 5xx : `horsLigne` ou `indisponible`, jamais de déconnexion.
- `-essai` : `ClientAPI(base: …, transport: TransportEssai(), coffre: CoffreMemoire(renouvellement: "essai"), cache: …)`. Les JSON de `Sources/SurvolKit/Essai/` sont décrits par `Essai/index.json` ; les écritures restent en mémoire jusqu'au redémarrage.
- **SHA-256** (PKCE) : écrit en Swift pur dans le paquet (`Connexion/PKCE.swift`), vérifié par les vecteurs du NIST et celui de la RFC 7636. L'app n'a rien à injecter.
- **Fichiers** (lot F) : `ArbreFichiers` (cinq niveaux, noms voisins, déplacements permis), `NomsFichiers` (mêmes règles que `clean_name` et `renamed` du serveur), `Stockage` (plafond et taille maximale, `GET /files/stockage` à ajouter), `Televerseur` (envoi en morceaux de 8 Mio, reprise là où le serveur en est : `ClientAPI` fait les appels, `ServeurEnvoi` les rend jouables en test), `JournalEnvois` et `FichiersLocaux` (copies à envoyer et fichiers ouverts, **dans le dossier du cache du compte** : `Cache.effacer()` les emporte à la déconnexion, et `ClientAPI.init` efface les fichiers ouverts à chaque lancement). `ClientAPI.requeteAuthentifiee` prépare un téléchargement en flux que l'app fait avec `URLSession.download`.
- **Cache** : `Cache(dossier: Cache.dossier(racine: applicationSupport, compte: "<id>"))`. `effacer()` à la déconnexion, `effacerSiPerime(maintenant:)` à l'ouverture (30 jours sans contact réussi). Protection `completeUnlessOpen` : sous iOS seulement.

## Tester

```sh
cd ios/SurvolKit && swift test
```

Sous Linux, dans l'atelier : voir ci-dessous.

## Swift sous Linux, dans le conteneur `build` du PC (état du 22 déc. 2026, **non abouti**)

Swift 6.4.4 (archive Debian 12 de download.swift.org, extraite sans root) est dans `/home/atelier/travail/swift` (installé par Bastien). Le conteneur est en **Debian 13**, et `swift` s'arrête avec :

```
swift: error while loading shared libraries: libncurses.so.6: cannot open shared object file
```

Il manque `libncurses6` (sans root, pas de `apt install`). Pistes non essayées : récupérer le `.deb` de `libncurses6` et `libtinfo6` (`apt-get download`, ou deb.debian.org), l'extraire avec `dpkg-deb -x` dans un dossier et lancer `LD_LIBRARY_PATH=<dossier>/usr/lib/x86_64-linux-gnu swift test`. Le coordinateur a décidé de compiler et tester sur le Mac de Rémi et dans `ios.yml` (Ubuntu 24.04) plutôt que sur le PC.

```sh
export PATH=/home/atelier/travail/swift/usr/bin:$PATH
cd ios/SurvolKit && swift test
```
