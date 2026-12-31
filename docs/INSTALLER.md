# Installer et régler Survol

[Retour au README](../README.md)

## Installer dashu en une commande

Sur une machine Linux avec systemd (Debian, Ubuntu et leurs dérivées ; un conteneur LXC de Proxmox convient), en x86_64 ou en ARM 64 bits :

```bash
curl -fsSL https://raw.githubusercontent.com/moreauremi/dashu/v1/deploy/lxc/install.sh | sudo bash
```

Dans un conteneur tout neuf où l'on est déjà root, sans `sudo` ni `curl` (un LXC Debian de Proxmox, par exemple) : `apt-get update && apt-get install -y curl`, puis la même commande avec `| bash` à la fin.

Le script télécharge le binaire de la dernière version, vérifie son empreinte, puis pose les questions au fur et à mesure :

1. **Comment accéder à dashu.** Un ou plusieurs choix, aucun nom de domaine n'est obligatoire.

   | Accès | Ce qu'il faut | Adresse | À savoir |
   | --- | --- | --- | --- |
   | Réseau de la maison | Rien | `http://<ip>:3000` | Pas de chiffrement : le mot de passe passe en clair sur le réseau. Pas de Google |
   | Tailscale | Un compte Tailscale gratuit | `https://dashu.<réseau>.ts.net` | Seulement tes appareils. Pas de connecteur Claude sur claude.ai |
   | Tailscale Funnel | Le même compte, Funnel activé | La même adresse, publique | Ouverte à tout Internet |
   | Nom de domaine | Un domaine chez Cloudflare et un tunnel | `https://app.mondomaine.fr` | Le script demande le jeton du tunnel, sans l'afficher |

2. **Les fichiers** (rangés dans `/srv/dashu`), puis **les conversions** (ffmpeg, pandoc, Typst… environ 600 Mo).

À la fin, il vérifie que dashu répond et affiche l'adresse avec le **code d'installation** : le compte et la connexion Google se règlent dans le navigateur ([Premier lancement](#premier-lancement)). **Relancé** sur une machine où dashu est installé, il propose un menu : mettre à jour, changer l'accès, activer les fichiers, régler Google, changer un mot de passe. La base n'est jamais touchée, et un changement qui empêche dashu de démarrer est annulé.

Sans question, pour automatiser : `bash install.sh --non-interactif --acces local` (et `--email toi@example.com` avec le mot de passe dans `DASHU_MOT_DE_PASSE` pour créer le compte sans passer par le navigateur), et `bash install.sh --help` pour les autres options. Sur macOS, Windows ou un NAS : l'image Docker ([Variante : Docker](SERVEUR.md#variante--docker)).

## Installation locale

Il faut [Rust](https://rustup.rs) (rustup installe tout seul la version de `rust-toolchain.toml`) et un compilateur C (gcc, clang ou MSVC : SQLite est compilé avec le projet). Node n'est pas nécessaire.

**Changer la version de Rust** : vérifier d'abord que l'image `rust:<version>-alpine` existe sur Docker Hub (elle sort après Rust ; sans elle, rien ne se publie), remplacer l'ancien numéro dans tous les fichiers que donne `git grep -lF 1.100.1` (`tests/deploy/atelier.sh` vérifie qu'ils disent tous le même), puis relancer l'installeur de l'atelier et `sudo pc-root maj <commit>` sur le PC, qui ont leur propre copie.

```bash
git clone -b v1 https://github.com/moreauremi/dashu.git
```

```bash
cd dashu
```

```bash
cp .env.example .env
```

Dans `.env`, renseigner au minimum :

```ini
SESSION_SECRET=<64 caractères, par exemple : openssl rand -hex 32>
ALLOWED_EMAILS=toi@example.com
BASE_URL=http://localhost:3000
DATABASE_URL=sqlite://dashu.db
```

Créer le compte (le mot de passe est demandé au clavier, 12 caractères minimum), puis lancer le serveur :

```bash
cargo run -- set-password toi@example.com
```

```bash
cargo run
```

dashu répond sur <http://localhost:3000>. La base `dashu.db` est créée et migrée au premier démarrage.

Lancer les tests :

```bash
cargo test
```

Les tests d'intégration (`tests/integration/`) sont un seul binaire, lié une fois. Pour n'en lancer qu'un fichier : `cargo test --test integration validation::` (le nom du fichier suivi de `::`).

## Variables d'environnement

En local elles sont lues dans le fichier `.env` ; en production dans `/etc/dashu/dashu.env`, que systemd transmet au service (ou `.env` avec Docker). Ces fichiers ne sont jamais versionnés, seul `.env.example` l'est.

Aucune n'est obligatoire : sans elles, l'[assistant du premier lancement](#premier-lancement) règle l'essentiel dans le navigateur et le range dans la base. Une variable donnée l'emporte toujours sur ce qui est en base, et ne se change alors pas depuis le site (Réglages › Instance l'affiche « définie sur le serveur »).

| Variable | Obligatoire | Rôle |
| --- | --- | --- |
| `SESSION_SECRET` | non | Clé de signature du cookie de session, 64 caractères minimum. La changer déconnecte tout le monde. Sans elle, dashu en crée une au premier démarrage, dans un fichier `secret` à côté de la base (lisible par dashu seul, sauvegardé par `dashu-backup`). |
| `ALLOWED_EMAILS` | non | Emails autorisés, séparés par des virgules. Retirer un email coupe l'accès de ce compte immédiatement. Sur le serveur, `dashu-compte` l'ajoute ou le retire sans ouvrir le fichier (voir « Comptes et connexion ») ; `dashu-compte basculer` la range dans la base, pour la gérer dans Réglages › Instance. Sans elle, la liste est rangée dans la base : l'assistant du premier lancement y met le premier compte, Réglages › Instance la tient à jour. |
| `BASE_URL` | non | URL publique, sans barre finale (`https://app.survol.dev`). Sert aussi d'adresse de retour à Google. En `https`, le cookie devient `Secure` et l'en-tête HSTS est envoyé. Sans elle : l'adresse donnée au premier lancement (Réglages › Instance), sinon `http://localhost:3000`. |
| `DATABASE_URL` | non | Emplacement de la base. Par défaut `sqlite://dashu.db` ; en production `sqlite:///var/lib/dashu/dashu.db` (Docker : `sqlite:///data/dashu.db`). |
| `NOTES_KEY_FILE` | non | Fichier de la clé des notes (voir « Clé des notes »). Par défaut `cle-notes` à côté de la base (`/var/lib/dashu/cle-notes` en production). |
| `MICROSOFT_CLIENT_ID`, `MICROSOFT_CLIENT_SECRET` | non | Application « Survol » (multi-locataire) de Microsoft Entra ID, pour la connexion des écoles. Les deux, sinon pas de bouton Microsoft. Voir « Connexion Microsoft des écoles ». |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | non | Identifiants OAuth de Google. Sans eux, le bouton « Continuer avec Google » n'est pas affiché, sauf s'ils sont donnés au premier lancement ou dans Réglages › Instance (rangés en base, le secret chiffré). |
| `API_TOKEN` | non | Jeton fixe de l'API JSON (`/api/v1`), pour Hermès : attendu dans `Authorization: Bearer …`, 32 caractères minimum. Sans lui, l'API n'accepte que les jetons personnels (Réglages › Connexions). |
| `API_USER_EMAIL` | avec `API_TOKEN` | Compte au nom duquel agit `API_TOKEN`. Doit figurer dans `ALLOWED_EMAILS`. |
| `FILES_DIR` | non | Active les fichiers : dossier où dashu range leur contenu (`/srv/dashu/fichiers` en production). Sans lui, la page Fichiers l'indique et n'accepte aucun envoi. |
| `MAX_UPLOAD_MB` | non | Taille maximale d'un fichier, en Mo. 2048 par défaut. |
| `FILES_QUOTA` | non | Plafond de stockage d'un compte sans plafond à lui : `2G` par défaut (2 × 1024³ octets), ou `500M`, `1T`… Un plafond personnel se change avec `dashu-quota` sur le serveur (voir « 7. Fichiers (v2) »). |
| `WORK_DIR` | non | Active la compression : dossier de travail partagé avec le service de conversion (`/srv/dashu/tmp` en production). Demande `FILES_DIR`. |
| `DOWNLOADER_EMAIL` | non | Le seul compte qui a le téléchargeur de liens (page Convertir). Sans elle, l'outil n'existe pas. Posée par `dashu-telechargeur activer` (voir « Téléchargeur de liens »). Demande `FILES_DIR` et `WORK_DIR`. |
| `ANTHROPIC_API_KEY` | non | Clé de l'API d'Anthropic, pour « Résumer la réunion » (outil Réunion) et « Générer l'audit » dans 1Life (voir « IA de 1Life »). Tapée sur le serveur, jamais affichée ni journalisée. Sans elle, le bouton est grisé : « IA non configurée ». |
| `ONELIFE_AI_MODELS` | non | Modèles d'IA proposés, séparés par des virgules ; le premier est le défaut. Par défaut `claude-haiku-5-5,claude-sonnet-5-5`. |
| `ANTHROPIC_BASE_URL` | non | Adresse de l'API d'Anthropic, `https://api.anthropic.com` par défaut. Ne sert qu'aux tests. |
| `PORTFOLIO_URL` | avec `PORTFOLIO_TOKEN` | Module Portfolio : adresse du pilote du portfolio, par Tailscale (`https://portfolio.<tailnet>.ts.net`, sans chemin). Sinon, Réglages › Instance. Voir « Module Portfolio ». |
| `PORTFOLIO_TOKEN` | avec `PORTFOLIO_URL` | Jeton `dashu` du pilote (portées `lecture`, `veille`, `publication`). Tapé sur le serveur, jamais affiché ni journalisé. Une seule des deux variables : dashu refuse de démarrer. |
| `MEMOIRE_URL` | avec `MEMOIRE_TOKEN` | Outil « Mémoire » : adresse du service de la mémoire de Claude, par Tailscale (`https://memoire.<tailnet>.ts.net`, sans chemin). Voir « Mémoire de Claude ». |
| `MEMOIRE_TOKEN` | avec `MEMOIRE_URL` | Jeton `dashu` du service (portée lecture, il commence par `mem_`). Tapé sur le serveur, jamais affiché ni journalisé. Une seule des deux variables : dashu refuse de démarrer. Sans les deux, l'outil n'existe pas. |
| `MEMOIRE_TOKEN_SERVICE` | non | Jeton de portée `service` du service mémoire (`mem_…`). Avec lui, l'outil « Mémoire » s'ouvre à chaque compte, sur sa propre mémoire (voir « Mémoire de Claude »). Demande `MEMOIRE_URL` et `MEMOIRE_TOKEN`. Tapé sur le serveur, jamais affiché ni journalisé. |
| `SIGNALEMENT_ACTIF` | non | `1` : signaler, bloquer, suspendre et mots interdits dans les noms. Éteint par défaut (aucune entrée, 404) : à allumer quand les CGU qui l'annoncent sont en vigueur. |
| `SMTP_HOST` | non | Courrier : relais SMTP des courriels de dashu (vérification d'une adresse…), en STARTTLS obligatoire. Sans lui, aucun courriel ne part (l'envoi répond « SMTP non configuré »). Avec lui, `SMTP_USER`, `SMTP_PASSWORD` et `SMTP_FROM` sont obligatoires : dashu refuse de démarrer sans eux. |
| `SMTP_PORT` | non | Port du relais, `587` par défaut. |
| `SMTP_USER`, `SMTP_PASSWORD`, `SMTP_FROM` | avec `SMTP_HOST` | Identifiant et clé SMTP du relais (pas la clé d'API), expéditeur (`Survol <ne-pas-repondre@survol.dev>`, domaine authentifié chez le relais) ; une réponse à un courriel va à `support@survol.dev` (en-tête `Reply-To`, `courrier::SUPPORT`). Le mot de passe est tapé sur le serveur, jamais affiché ni journalisé. |
| `MESSAGERIE_ACTIVE` | non | `1` allume la messagerie (`/messages`) : pour les comptes personnels qui partagent un espace, et pour les écoles qui l'ouvrent (`dashu organisation messagerie <n°> on`, fermée par défaut). Chaque compte l'accepte avant d'entrer. Demande aussi `SIGNALEMENT_ACTIF=1` : sans lui, elle reste éteinte et le journal le dit. Sans elle : ni page, ni route, ni bouton, seulement « Messages, bientôt » dans le réglage de la barre du bas. Une école ne l'ouvre qu'après son avenant et l'information de ses comptes. |
| `MESSAGERIE_POUR_TOUS_LE` | non | `AAAA-MM-JJ`, `2027-01-08` par défaut : à partir de ce jour, tous les comptes sont joignables dans la messagerie, sauf ceux qui l'ont refusée ; chacun lit quand même les conditions avant de l'ouvrir une première fois. Une date plus proche est refusée : le 8 janvier 2027 est gardé. Date illisible : l'accord reste demandé à chacun. Le journal le dit. |
| `SMTP_MAX_PER_DAY` | non | Plafond d'envois par 24 heures glissantes, `250` par défaut, dont les deux cinquièmes (100) sont gardés aux inscriptions. Par adresse : 1 courriel par 10 minutes et 3 par 24 heures. |
| `TUNNEL_TOKEN` | Docker seulement | Jeton du tunnel Cloudflare, lu par le conteneur `cloudflared`. |
| `BACKUP_DIR` | Docker seulement | Dossier de l'hôte où vont les sauvegardes. |
| `BIND_ADDR` | non | Adresse d'écoute, `0.0.0.0:3000` par défaut ; `127.0.0.1:3000` en production. |
| `LOG_FORMAT` | non | `json` pour des logs en JSON, une ligne par événement. |
| `APP_IOS` | non | `off` coupe l'app iPhone pour tout le monde (503) sans déconnecter personne. Vide ou `on` : ouverte aux comptes personnels, et école par école (`dashu organisation app <n°> on`). |
| `RUST_LOG` | non | Niveau de log, `info` par défaut. |

## Comptes et connexion

### Premier lancement

Tant qu'aucun compte n'existe, toute page mène à `/setup`. L'assistant demande d'abord le **code d'installation** que dashu écrit dans son journal au démarrage (`journalctl -u dashu` sur le serveur, `docker logs dashu` avec Docker ; l'installateur l'affiche aussi). Ce code change à chaque démarrage : sans lui, le premier venu qui tomberait sur la page ne prend pas l'instance. Puis, sur une page :

1. **Le compte** : email et mot de passe. Il devient l'administrateur de l'instance.
2. **L'adresse de dashu**, proposée d'après celle du navigateur (sauf si `BASE_URL` est donnée).
3. **La connexion avec Google**, facultative : l'adresse de retour à déclarer s'affiche, puis l'identifiant et le secret.

dashu enregistre, ouvre la session et se relance pour prendre ces réglages (quelques secondes). Dès qu'un compte existe, `/setup` répond 404 pour de bon. Pendant le premier lancement, l'API, le connecteur Claude et OAuth répondent 503.

### Créer un compte ensuite

Il n'y a volontairement **pas de page d'inscription**. Après le premier compte, un compte se crée de deux façons :

1. **Par Google** : la première connexion d'une adresse autorisée crée le compte. Un mot de passe peut ensuite être défini dans Réglages.
2. **En ligne de commande**, sur le serveur : `dashu set-password <email>` crée le compte ou remplace son mot de passe (c'est aussi la procédure en cas d'oubli) ; un mot de passe remplacé déconnecte tous les appareils et retire les applications autorisées. L'adresse doit être autorisée (`ALLOWED_EMAILS`, ou la liste de Réglages › Instance).

Pourquoi : un formulaire d'inscription sans vérification d'email laisserait quiconque connaît une adresse autorisée créer le compte avant son propriétaire. Google prouve que l'adresse appartient au visiteur ; la ligne de commande prouve qu'on a la main sur le serveur.

Les deux méthodes mènent au même compte : Google est rattaché par l'e-mail vérifié qu'il renvoie.

### Outils réservés

Certains outils n'existent que pour des comptes choisis : aujourd'hui **1Life**, l'outil de travail de Rémi. Son module **Clients** (`/1life/clients`) part d'un dossier de Fichiers, choisi une fois avec la fenêtre « Ranger » (le « dossier des clients », aux niveaux 1 à 3) : chacun de ses sous-dossiers est un client, avec ses notes et ses fichiers. « Nouveau client » crée le dossier et ses sous-dossiers Audit, CR et Fichiers. La fiche d'un client y ajoute des infos en Markdown, enregistrées pendant la frappe, et ses journées : des événements de l'Agenda (journée, matin, après-midi ou horaires libres, un par jour ouvré, envoyés à Google Agenda si on le demande). La vue globale (`?vue=globale`) les montre en Gantt, sur 4 semaines ou 3 mois. En tête de la fiche, l'encart **Identité** (raison sociale, adresse, contact principal, secteur, effectif, version d'Open-Prod) s'enregistre tout seul ; il remplit les variables des modèles d'audit. Le module **Audit** (`/1life/audit`) tire un document d'audit de notes prises chez le client, par l'IA d'Anthropic (voir « IA de 1Life »). Les **réglages** de 1Life (`/1life/reglages`) gardent le consultant, l'approbateur par défaut, le dossier des modèles d'audit, le modèle et le modèle d'IA par défaut. Ces modules restent hors de l'API, du connecteur et d'Hermès ; les journées restent des événements, visibles et modifiables par l'API de l'Agenda, et les notes d'audit des notes ordinaires. Les modules Compte rendu et Tâches sont encore vides. Pour tout autre compte, ses adresses (`/1life/…`) répondent 404, comme une page qui n'existe pas, et il n'apparaît nulle part : barre latérale, barre de commandes, réglages, API.

L'accès se donne **seulement en ligne de commande, sur le serveur**. Aucune page, aucune route de l'API ni du connecteur ne le permet, et Hermès n'a pas cette action.

```bash
dashu-tools list
```

```bash
dashu-tools grant toi@example.com 1life
```

```bash
dashu-tools revoke toi@example.com 1life
```

En root dans le conteneur. [`dashu-tools`](../deploy/lxc/dashu-tools) lance `dashu tools` sous le compte `dashu`, propriétaire de la base, avec sa configuration (`DATABASE_URL`). Le compte doit s'être connecté au moins une fois. Une fois autorisé, l'outil apparaît dans Réglages › Espaces, **masqué** : on l'affiche dans l'espace voulu (Entreprise, par exemple). Retirer l'accès le fait disparaître partout ; ses réglages par espace restent pour une autorisation future.

### Modules que chaque compte allume (Journal d'alternance)

Un module peut être **éteint au départ** pour tous les comptes (`actif_par_defaut: false` dans `src/registry.rs`) : chacun l'allume lui-même dans Réglages › Outils, sans geste sur le serveur (ni `dashu-tools grant`, ni redémarrage). Éteint, il n'a aucune adresse (404) ; ses données restent, reviennent quand on le rallume, figurent dans l'export du compte et partent avec le compte.

Le premier est le **Journal d'alternance** (`/journal`) : pour chaque jour, le lieu (entreprise, école, autre) et trois champs (ce que j'ai fait, ce que j'ai appris, ce qui a coincé), une vue de la semaine, et la sortie d'une période (92 jours au plus) en Markdown ou en PDF (le PDF demande le service de conversion, `WORK_DIR`). Personnel : lié au compte, jamais à un espace, sans API, sans connecteur Claude, sans IA. Un bandeau rappelle de ne rien y écrire de son employeur ni de ses clients. La table `journal_jours` est créée par la migration `0045`.

Le second est **Candidatures** (`/candidatures`) : un tableau à quatre colonnes (À envoyer, Envoyée, Entretien, Réponse) qui reprend celui des Tâches, une fiche par candidature (organisme, poste, lien de l'offre, dates, contact facultatif, note, jusqu'à 5 fichiers pris dans Fichiers), « À relancer cette semaine » (envoyée sans réponse depuis 10 jours, avec un bouton qui crée la tâche de relance) et un bouton qui crée l'événement d'entretien dans l'agenda. Personnel : lié au compte, jamais à un espace, sans connecteur Claude, sans IA ; l'API `/api/v1/candidatures` sert l'app iPhone. Les tables `cand_candidatures` et `cand_fichiers` sont créées par la migration `0066`.

Le troisième est **Révisions** (`/revisions`, migration `0065`) : des paquets de fiches question/réponse rangés dans un espace, et une séance du jour. Deux boutons (« À revoir », « Je savais »), des intervalles fixes de 1, 3, 7, 14 et 30 jours, 20 fiches nouvelles et 50 fiches par séance au plus ; une fiche ratée repasse en fin de séance. Un paquet appartient à un espace : dans un espace partagé, tous les membres le lisent et le modifient, comme une note ; la progression (étape, échéance) est celle de chaque compte, personne d'autre ne la lit. Import CSV collé (`question;réponse`, tabulation acceptée, 500 lignes au plus, tout ou rien) et export CSV par paquet ; l'export du compte ajoute `revisions.csv` (fiches des espaces dont le compte est propriétaire). Une API pour l'app iPhone, en anglais comme le reste de l'API : `/api/v1/revisions/decks` (paquets), `…/decks/{id}/cards`, `…/cards/{id}`, `…/session` (la séance du jour) et `…/cards/{id}/answer` (`{"known": true, "seen_at": 0}`, où `seen_at` est celui de la fiche dans la séance). Sans IA, sans appel sortant, hors du connecteur Claude. Éteint, le module n'a aucune adresse ; ses données restent.

**Tableaux** (`/tableaux`, migration `0074`) suit la même règle : des tableaux blancs (dessin, formes, flèches, textes, post-it) rangés dans un espace, que ses membres modifient ensemble en direct. L'écran est celui d'Excalidraw 0.18.1, chargé seulement sur la page d'un tableau. Titre et contenu sont chiffrés avec la clé des notes ; la recherche se fait par titre. On en crée un depuis la liste, une note (menu « / », « Tableau blanc ») ou un événement de l'agenda, et le texte d'un post-it devient une tâche. Limites : 2 Mio et 5 000 objets par tableau, 50 tableaux par espace et 200 par propriétaire (corbeille comprise), 40 pages ouvertes sur le même, dont 4 par compte (la suivante voit le dessin sans pouvoir y toucher, et entre dès qu'une place se libère). Ni image, ni page publique, ni API, ni connecteur Claude. L'export du compte range un fichier `.excalidraw` par tableau dans `tableaux/`.

### IA de 1Life

Le module Audit de 1Life appelle l'API d'Anthropic (Messages API) pour rédiger un document d'audit. C'est dashu qui l'appelle, pas le service de conversion, qui n'a pas de réseau.

**Le parcours.** « Commencer un audit » (page Audit ou fiche client) crée la note « Notes d'audit — client — date » dans le sous-dossier Audit du client et ouvre l'éditeur : une note ordinaire, sur ordinateur ou sur l'iPhone. « Générer l'audit » (page de l'audit, ou en-tête de l'éditeur des notes) envoie le modèle et les notes à l'IA, en tâche de fond ; le résultat devient la note « Audit — client — date », dans le même dossier, à relire et à modifier. Régénérer crée « (v2) », « (v3) »… sans toucher aux versions précédentes. Ce que l'IA n'a pas repris des notes s'affiche sur la page de l'audit, en cases à cocher, jamais dans la note. « Exporter en Word » sort la dernière version en `.docx`, avec le `.docx` du dossier des modèles comme document de référence (styles, en-tête et pied de page avec le logo) s'il y en a un.

**La clé.** Créer une clé dans la console d'Anthropic (console.anthropic.com), puis la taper sur le serveur, sans l'afficher ni la copier ailleurs :

```bash
nano /etc/dashu/dashu.env
```

Ajouter la ligne `ANTHROPIC_API_KEY=` suivie de la clé, enregistrer, puis relancer dashu :

```bash
systemctl restart dashu
```

Sans clé, rien n'est envoyé : le bouton est grisé et la page dit « IA non configurée ».

**Les modèles d'IA** se choisissent à chaque génération : `ONELIFE_AI_MODELS`, Haiku 5.5 par défaut, ou Sonnet 5.5. Réglages de 1Life › « Modèle d'IA par défaut » change celui qui est présélectionné.

**Le coût indicatif.** Haiku 5.5 coûte 0,10 $ par million de tokens envoyés et 0,50 $ par million de tokens reçus ; Sonnet 5.5, 2 $ et 10 $. Un audit (un modèle d'une page et quelques pages de notes, environ 10 000 tokens envoyés, 3 000 reçus) coûte donc moins d'un centime avec Haiku 5.5, quelques centimes avec Sonnet 5.5. Chaque version affiche son modèle d'IA, ses tokens et son coût estimé ; avant l'envoi, la page donne le coût « au plus ». Les tarifs sont dans `src/config.rs` (`AI_PRICES`).

**Les garde-fous.** Une génération à la fois par compte, 20 par jour. Une demande d'environ 80 000 tokens au plus : au-delà de 100 000, Haiku 5.5 coûte cinq fois plus, et rien n'est envoyé. 16 000 tokens de réponse au plus, 5 minutes au plus. Une réponse coupée, une clé refusée, un quota atteint ou une API en panne : un message clair sur la page de l'audit, et rien n'est créé.

**Confidentialité.** Ce qui part chez Anthropic : une consigne générique (dans le code), le modèle d'audit aux variables remplies (le nom et les coordonnées du client que porte la fiche, le nom du consultant) et le texte des notes de l'audit. Rien d'autre : ni fichiers, ni images (leurs liens restent tels quels dans le texte), ni les autres notes. Selon les conditions commerciales d'Anthropic, ce qui passe par l'API ne sert pas, par défaut, à entraîner ses modèles ; la durée de conservation dépend du compte (à vérifier dans la console d'Anthropic). Le document produit est rangé dans dashu, comme les autres notes. L'IA n'a aucun outil : elle reçoit du texte et renvoie du texte.

### Module Portfolio

Le module Portfolio pilote remim.me depuis le dashboard : un widget (état du site et de la veille, sujets à traiter, visites), la page « Synthèses » (`/portfolio/syntheses` : choisir des actualités, écrire son avis, préparer le brouillon par l'IA du pilote, le relire, le reformuler, le publier) et trois commandes (`/portfolio synthese`, `/portfolio republier`, `/portfolio retour`). dashu ne contient aucune logique du portfolio : il appelle l'API du **pilote**, qui tourne dans le conteneur du portfolio et n'est joignable que par Tailscale. Contrat : `docs/homelab/api/pilot.openapi.yaml` dans le dépôt du portfolio.

- **Pour l'administrateur seulement** (le compte qui règle le jeton). Pour les autres comptes, le widget n'est pas au catalogue, les commandes ne sont pas proposées et les adresses répondent 404.
- **Le jeton** se crée dans le conteneur du portfolio, par Rémi lui-même :

  ```bash
  runuser -u portfolio -- node pilot/tokens.mjs creer dashu lecture,veille,publication
  ```

  Puis, au choix : Réglages › Instance › Portfolio (adresse et jeton ; le jeton est rangé chiffré en base et n'est jamais réaffiché ; dashu redémarre), ou les deux lignes `PORTFOLIO_URL=` et `PORTFOLIO_TOKEN=` dans `/etc/dashu/dashu.env`, puis `systemctl restart dashu` (la carte est alors verrouillée).
- **Le widget** s'ajoute par le mode édition du dashboard, dans l'espace de son choix. Il est chargé à part : pilote lent ou arrêté, le reste du dashboard s'affiche, et le widget dit « Portfolio injoignable ». Délai de 5 secondes ; état gardé 60 secondes (un échec, 15 secondes).
- **Confirmations** : publier passe par une page « Publier la synthèse ? » ; retirer une actualité et abandonner un brouillon demandent une confirmation ; `/portfolio republier` et `/portfolio retour`, un second Entrée.
- **Le brouillon en cours** est gardé dans la session : on peut quitter la page et y revenir.

### Courrier (SMTP)

dashu peut envoyer des courriels (vérification de l'adresse d'une inscription). Sans `SMTP_HOST`, rien ne part et l'envoi répond « courrier non configuré : SMTP_HOST manque » : dashu reste utilisable à coût zéro. Le relais prévu est Brevo (plan gratuit, 300 courriels par jour, hébergé dans l'UE) ; n'importe quel relais SMTP à STARTTLS convient.

- **Réglage** : les variables `SMTP_*` du tableau ci-dessus, dans `/etc/dashu/dashu.env`. La clé SMTP (pas la clé d'API) est tapée par l'administrateur sur le serveur ; dashu ne l'affiche ni ne la journalise jamais. STARTTLS est obligatoire : un relais qui ne l'annonce pas ne reçoit ni message ni mot de passe. Le serveur doit pouvoir sortir en 587 (`nc -vz <relais> 587`).
- **Plafonds**, comptés en base (table `courrier_envois`) : `SMTP_MAX_PER_DAY` envois par 24 heures glissantes en tout (250), et par adresse 1 par 10 minutes et 3 par 24 heures. **Les deux cinquièmes du plafond (100 sur 250) sont gardés aux inscriptions** : le lien de vérification d'une inscription par le lien d'une école va jusqu'au plafond entier ; mot de passe oublié s'arrête à 150, les invitations et une annonce à tous à 100 (un cinquième du plafond de moins), pour ne pas prendre toute la part des mots de passe oubliés. Le partage se décide dans la même requête que le plafond, donc des envois simultanés ne le dépassent pas ; un petit plafond garde toujours une place aux autres courriels et une annonce part au moins une fois par 24 heures. Un courriel refusé ne change rien à ce que voit la personne (réponse unique, courriel parti en tâche de fond) ; le journal porte le code court (`plafond-reserve` ou `plafond-jour`), jamais l'adresse, avec une seule alerte (`part gardée aux inscriptions est atteinte`, `plafond du jour atteint`).
- **Échecs** : un échec temporaire (connexion, délai, 4xx) est réessayé deux fois (après 10 minutes, puis une heure). Un 5xx d'authentification (530, 534, 535, 538) ou de quota arrête tout l'envoi, avec une seule alerte (`envoi arrêté pour tous`) : corriger la clé ou attendre la remise à zéro du relais, puis relancer dashu. Un autre 5xx ne vaut que pour l'adresse concernée.
- **Jetons** : chaque lien porte un jeton de 64 caractères hexadécimaux. La base n'en garde que l'empreinte SHA-256 (table `email_tokens`), jamais le clair ; usage unique ; 24 heures pour une inscription, 1 heure pour une réinitialisation, 7 jours pour une invitation. Ouvrir le lien ne le consomme pas (les messageries l'ouvrent avant la personne) : seul le `POST` qui suit le consomme. Les lignes sont effacées 30 jours après leur usage ou leur expiration.
- **Premier envoi réel** (geste de l'administrateur, avec une boîte à lui) : dans la source du message reçu, le lien du texte brut et du HTML doit commencer par l'adresse publique de dashu (`BASE_URL/…`). Si le relais le réécrit (suivi des clics), couper le suivi chez lui, ou changer de relais ; à refaire après chaque changement de réglage chez le relais. Les tests (`tests/integration/courrier.rs`) parlent à un faux serveur sans TLS : STARTTLS et la chaîne de certificats ne s'essaient que là.

### Inscription par le lien d'une école (pilote)

Une école (organisation) a **un lien** `BASE_URL/rejoindre/<jeton>` : la personne y tape son adresse e-mail, reçoit un courriel de vérification, puis choisit son mot de passe. Aucun compte n'existe avant cette dernière étape. Il faut le courrier (`SMTP_*`) et une liste d'adresses **dans la base** : `ALLOWED_EMAILS` posée dans `dashu.env` fige la liste, et `lien creer` refuse alors (`dashu allowed-emails from-env` d'abord). La liste est relue à chaque connexion : un compte créé par le lien se connecte tout de suite, sans relancer dashu.

- **Console** (sur le serveur, comme `organisation creer`) :
  - `dashu organisation lien creer <n° d'école> [--jours 60] [--par-jour 150]` : crée le lien et l'affiche **une seule fois** (la base n'en garde que l'empreinte). Il remplace l'ancien : la rotation révoque le précédent.
  - `dashu organisation lien revoquer <n°>` ; `dashu organisation lien lister` (état, inscriptions, comptes sur plafond).
  - `dashu organisation totaux` : pour chaque école, le nombre d'élèves venus au moins un jour, et au moins trois jours, sur chaque semaine finie des 90 derniers jours, masqué sous 5 personnes et arrondi à 5 ; quand presque tous sont venus, un minimum (« 35 ou plus »). Un jour compte si l'élève a ouvert une page, pas si une page restée ouverte se relit seule. Chaque semaine est figée une fois, dans la nuit du dimanche au lundi, puis ne change plus. « Gérer l'école » montre les 4 dernières.
  - `dashu organisation groupe <n°> <n° de l'espace>` (ou `off`) : le groupe où entre tout nouveau compte, avec ce qui y est partagé (l'emploi du temps). L'espace est à un élève ou un enseignant de l'école, jamais à son administrateur ; son numéro se lit dans l'adresse de ses réglages.
  - `dashu organisation plafond <n°> <nombre>` : plafond de comptes de l'école (150 au départ, à relever par paliers selon le disque).
- **Le lien est public dès qu'il est diffusé** : sa défense n'est pas son secret. Elle tient en quatre points : le **domaine exact** de l'école (`organisation_domaines`, comparé après le dernier `@`, jamais `ends_with`) ; la **boîte mail** (le compte n'existe qu'après le clic dans le courriel) ; les **plafonds** en base (par adresse : 1 courriel par 10 minutes et 3 par jour ; par lien : `--par-jour` et 120 par heure ; global : `SMTP_MAX_PER_DAY` ; par école : `max_comptes`) ; la **réponse unique** du formulaire (domaine refusé, compte existant, courrier non parti : la même page, pour ne pas sonder qui a un compte). Seuls « complet » et « beaucoup d'inscriptions » se disent, car ils ne dépendent pas de l'adresse.
- **Adresses** : un alias `+tag` est la même boîte (`prenom+tp@…` donne `prenom@…`) ; le compte et le courriel portent l'adresse sans alias.
- **Parcours** : `GET /inscription/confirmer` vérifie le jeton sans le consommer (les messageries ouvrent les liens avant la personne) ; `POST` le consomme et crée le compte dans la même transaction (organisation **du jeton**, plafond de 2 Go, adresse autorisée, plafond `max_comptes` revérifié). Le mot de passe se choisit après la preuve ; deux hachages Argon2 au plus à la fois.
- **Limiteur par adresse IP** : très large (100 d'un coup, puis 2 par seconde), car tout un campus sort par la même adresse. Les vrais freins sont en base.
- **Non fait** : pas de page d'administration d'école, pas de courriel « compte activé », pas de file d'attente quand le plafond du jour est atteint (la personne voit la réponse unique et ne reçoit rien : diffuser le lien par vagues).

### Connexion Microsoft des écoles (pilote)

Une application **multi-locataire** inscrite dans le locataire Entra de Rémi ; chaque école a son locataire (`tid`), et l'informatique de l'école l'autorise une fois (`adminconsent`). Sans `MICROSOFT_CLIENT_ID` et `MICROSOFT_CLIENT_SECRET`, rien n'apparaît et rien ne change.

- **Adresses de retour** (déclarées dans l'application Entra, type Web) : `BASE_URL/auth/microsoft/callback` et `BASE_URL/auth/microsoft/consentement`. Elles se déduisent de `BASE_URL` : une par hôte servi.
- **Console** : `dashu organisation microsoft <n°> <tid>` (le GUID du champ `issuer` de `https://login.microsoftonline.com/<domaine de l'école>/v2.0/.well-known/openid-configuration` ; refusé une fois des comptes liés) ; `dashu organisation consentement <n°>` (l'adresse à donner à l'administrateur Entra de l'école) ; `dashu organisation microsoft-seul <n°> on|off`.
- **Sécurité** : un seul bouton « Se connecter avec Microsoft », sans champ : la connexion part de `https://login.microsoftonline.com/organizations` (comptes d'école seulement, jamais `common`), l'élève choisit son compte chez Microsoft. Au retour, le `tid` du jeton, lu sans lui faire confiance, ne sert qu'à trouver l'école (celle du lien ou des Réglages, sinon la seule école ouverte de ce locataire ; un `tid` inconnu, ou partagé par deux écoles ouvertes, est refusé sans lire les métadonnées de ce locataire) ; puis `openidconnect` vérifie le jeton avec les métadonnées de `https://login.microsoftonline.com/<tid de l'école>/v2.0` : émetteur exact de ce locataire, signature RS256, audience, expiration, `nonce`. PKCE, `state` et `nonce` à usage unique (10 minutes), retour en GET. Ensuite : `tid` de l'école, membre seulement (`acct` = 0, `idp` = émetteur, pas de `#EXT#` : demander le claim optionnel `acct` dans l'application), domaine exact de l'école pour `preferred_username` et `email`. Un compte Microsoft est le couple (`tid`, `oid`), jamais l'adresse : un compte existant ne se lie que depuis Réglages › Compte, connecté par mot de passe. Les métadonnées d'un locataire sont gardées 24 heures, relues si aucune clé ne correspond (rotation). Les journaux disent l'école, le `tid` et le code du refus, jamais l'adresse ni l'`oid`.
- **« Microsoft seul »** : plus d'inscription par e-mail ; mot de passe refusé à un compte lié ; un compte non lié n'a que la page de liaison. Panne de Microsoft : `microsoft-seul <n°> off`.
- **Profil pré-rempli** (prénom, nom, photo ; une seule fois par compte, `profil_externe_le`) : dans l'application Entra, **Token configuration › Add optional claim › ID › `given_name`, `family_name`**, et **API permissions › Microsoft Graph › Delegated › `User.Read`** (photo par `GET https://graph.microsoft.com/v1.0/me/photo/$value` ; 404 = pas de photo). La portée `User.Read` est nouvelle : **avant de déployer**, refaire le consentement de chaque école (`dashu organisation consentement <n°>`, adresse à redonner à son administrateur), sinon une école qui interdit le consentement des utilisateurs ne peut plus se connecter. Une photo qui échoue ne bloque jamais la connexion.
- **Heure de connexion (facultatif)** : dans l'application Entra, **Token configuration › Add optional claim › ID › `auth_time`**. Survol compte alors les 10 minutes demandées avant de supprimer un compte, ou de poser un premier mot de passe, depuis l'heure de connexion chez Microsoft, et non depuis le retour sur Survol. **À activer seulement une fois en production la version qui a le bouton « Se reconnecter »** (Réglages › Compte et « Supprimer mon compte ») : c'est lui qui demande à Microsoft une nouvelle connexion. Avant elle, un élève connecté chez Microsoft depuis plus de 10 minutes ne pourrait plus confirmer ces deux actions sur le site. Sans ce réglage, tout marche comme avant. Pas encore essayé avec un vrai compte.
- **Tests** : `tests/integration/microsoft.rs`, contre un faux émetteur local (`common/entra.rs`, avec un faux Graph) ; l'autorité et Graph ne se lisent jamais dans l'environnement.

### Prévenir tous les comptes

Réglages › Instance › **Prévenir tous les comptes** : publier l'annonce, puis, d'un second geste, envoyer le courriel (relais SMTP réglé). Au-delà de 100 envois par 24 heures sur 250 (le reste est gardé aux inscriptions et aux mots de passe oubliés, voir Courrier), l'envoi s'arrête : reprendre le lendemain avec le même bouton. Une mise à jour ou un redémarrage de Survol l'arrête aussi.

### Avant l'ouverture à une école

- [ ] **Marquer le compte d'élève de chaque administrateur de Survol** : `dashu organisation compte-admin <adresse> on`. Un compte administrateur n'est jamais dans une école ; l'administrateur qui y est aussi élève a donc un second compte. Sans cette marque, un signalement contre ce compte arrive à l'administrateur lui-même, **avec le nom de son auteur** ; avec elle, il va au référent de l'école seul. À faire dès que le compte existe, avant les autres élèves.
- [ ] Textes de la Confidentialité et des CGU à jour (signalement, suspension, 12 mois).
- [ ] `SIGNALEMENT_ACTIF=1` puis relancer, **après** ces textes et leur préavis de 15 jours. `compte-admin` se pose avant : la marque est gardée même éteint.
- [ ] Annuaire : avenant signé et préavis, voir ci-dessous.

### Lever la suspension d'un compte supprimé

Un compte supprimé pendant sa suspension ne peut pas se rouvrir avec la même adresse pendant 12 mois au plus après la suspension. Pour la lever avant : `dashu organisation lever-suspension <adresse>`. Un compte suspendu qui existe encore se réactive dans Réglages › Instance › Signalements. Changer de clé des notes rend ces empreintes sans effet.

### Annuaire « Mon école » (pilote)

**L'app iPhone** est fermée à chaque école par défaut : `dashu organisation app <n°> on` l'ouvre, `off` la ferme et déconnecte tous ses téléphones (rouvrir n'en ranime aucun). L'app a ses propres jetons (`src/appli`, [ios/ARCHITECTURE.md](../ios/ARCHITECTURE.md)) : ils n'ouvrent ni l'API ni le connecteur Claude, qui restent refusés aux écoles.

Les comptes d'une école se retrouvent dans « Mon école » (barre latérale, `/mon-ecole`) : prénom, nom, `@nom`, jamais l'adresse. Il est **fermé par défaut** : l'école signe l'avenant et les comptes existants sont prévenus 15 jours avant, puis `dashu organisation annuaire <n°> on` (et `off` pour le refermer ; fermé, `/mon-ecole` répond 404 et l'entrée disparaît). Chacun peut se retirer avec « Me montrer dans l'annuaire de mon école » (la case `trouvable`) ; la **photo** ne s'y montre que si la personne coche « Montrer ma photo dans l'annuaire de mon école » (décochée par défaut), sinon ses initiales. La page « Gérer l'école » (`/ecole`, l'administrateur) reste des nombres seulement ; l'administrateur figure dans l'annuaire comme un membre.

### Modèles d'audit

Un modèle est une note, ou un fichier `.md` déposé par glisser-déposer, dans le **dossier des modèles** choisi dans les réglages de 1Life (son contenu direct, pas ses sous-dossiers ; 200 Ko au plus). Le contenu de 1Life reste ainsi dans la base, jamais dans le dépôt. Sans dossier, un modèle générique intégré sert : Contexte, Périmètre, Constats, Recommandations, Prochaines étapes. La même aide est dans l'application : Audit › « Modèles d'audit » (`/1life/audit/modeles`).

- **Syntaxe** : du Markdown, titres de niveau 1 à 3, listes, cases à cocher, tableaux, citations. L'IA suit les titres et leur ordre.
- **Variables**, remplacées par dashu avant l'envoi : `{{client.raison_sociale}}` (le nom du dossier si elle est vide), `{{client.adresse}}`, `{{client.secteur}}`, `{{client.effectif}}`, `{{client.version_openprod}}`, `{{client.contact.nom}}`, `{{client.contact.fonction}}`, `{{client.contact.email}}`, `{{client.contact.telephone}}`, `{{audit.date}}`, `{{audit.titre}}`, `{{audit.approbateur}}`, `{{consultant.nom}}` (le nom du profil s'il est vide), `{{consultant.fonction}}`, `{{consultant.email}}`. Une variable vide ou inconnue devient « [À compléter : nom] », et la page de l'audit la signale. Un champ ajouté au registre (`src/onelife/fields.rs`) devient une variable de plus.
- **Consignes** : une citation qui commence par « Consigne : » (`> Consigne : une recommandation par constat, avec sa priorité.`). Elle guide l'IA, puis dashu la retire du document, même si l'IA l'a recopiée. Pas de commentaires HTML : l'éditeur de notes ne les garde pas.
- **Marqueurs des notes**, facultatifs, en début de ligne : `OP:` (réponse d'Open-Prod), `manque:` (information manquante), `statut:` (état d'avancement), `!!` (point bloquant). Les notes peuvent aussi être rangées par service, en tableaux « Besoin | Piste » : l'IA redistribue chaque élément dans le bon domaine, une seule fois, et renvoie ailleurs par « voir § X ».
- **Document de référence Word** : un `.docx` dans le même dossier (le plus récent, 10 Mo au plus). dashu le copie dans le dossier de travail du service de conversion, qui le passe à pandoc (`--reference-doc`), toujours en bac à sable.

### Réglages › Instance

L'administrateur (le compte créé au premier lancement ; sur une base plus ancienne, le plus ancien compte) a une carte de plus dans Réglages :

- **l'adresse publique** ;
- **la connexion avec Google** : l'identifiant et le secret du client, avec l'adresse de retour à déclarer. Le secret est chiffré en base et n'est jamais réaffiché. On peut le remplacer ou retirer la connexion ;
- **les adresses autorisées** : en ajouter, en retirer. Ni sa propre adresse, ni celle de l'API, ni la dernière ne se retirent. Une adresse retirée perd l'accès, ses données restent.

Un changement est rangé en base, puis dashu se relance pour le prendre : quelques secondes de coupure. Une valeur donnée par l'environnement (`BASE_URL`, `GOOGLE_CLIENT_ID`, `ALLOWED_EMAILS`) s'affiche « définie sur le serveur » et ne se change pas depuis le site : c'est le cas du serveur de Rémi, configuré par `dashu.env`. Pour les adresses autorisées, `dashu-compte basculer` range une fois la liste dans la base : elle se gère ensuite dans la carte (voir « Gérer les adresses depuis le site » plus bas). Les autres comptes ne voient pas la carte, et ses adresses leur répondent 404.

**Ajouter quelqu'un.** Chaque adresse autorisée a son propre compte, ses espaces, ses notes, ses fichiers et son agenda ; il ne voit rien des autres (isolement testé), sauf les espaces qu'on partage avec lui (voir plus bas). Il partage en revanche le disque (pas de quota par compte) et les sauvegardes. Sur le serveur, en root dans le conteneur, [`dashu-compte`](../deploy/lxc/dashu-compte) tient la liste à jour sans ouvrir `/etc/dashu/dashu.env` :

```bash
dashu-compte ajouter quelqu.un@gmail.com
```

Il autorise l'adresse, redémarre dashu et rappelle les deux façons de créer le compte. Par Google : le projet Google de dashu est publié (en production depuis le 17 novembre 2026), rien à faire côté Google ; un projet resté en mode Test demanderait d'ajouter aussi l'adresse dans **Google Auth Platform > Audience > Utilisateurs tests**. Par mot de passe, que tu tapes et transmets (la personne le change ensuite dans Réglages) :

```bash
dashu-compte mot-de-passe quelqu.un@gmail.com
```

`dashu-compte liste` montre les adresses autorisées ; `dashu-compte retirer <email>` coupe l'accès (les données restent dans la base). Le script refuse une adresse mal formée, le retrait de l'adresse de l'API (dashu ne démarrerait plus) et celui de la dernière adresse. Si dashu ne repart pas après le changement, l'ancien fichier est remis. Hermès n'y a pas accès.

**Gérer les adresses depuis le site.** Tant que `ALLOWED_EMAILS` est dans `dashu.env`, Réglages › Instance montre la liste sans pouvoir la changer. Pour autoriser une adresse depuis le site (ordinateur ou iPhone), une fois, en root dans le conteneur :

```bash
dashu-compte basculer
```

dashu recopie la liste du fichier dans sa base (`dashu allowed-emails from-env`, sous l'utilisateur dashu), puis la ligne `ALLOWED_EMAILS` quitte `dashu.env` et dashu redémarre ; s'il ne répond pas, l'ancien fichier est remis. Ensuite, la carte autorise et retire les adresses (compte administrateur seulement), `dashu-compte ajouter` et `retirer` y renvoient, `liste` et `mot-de-passe` marchent comme avant. Autoriser une adresse ne crée pas le compte : il naît à la première connexion Google, ou par `dashu-compte mot-de-passe`. Pour revenir au fichier, remettre la ligne `ALLOWED_EMAILS` à la main : elle reprend aussitôt la priorité.

Attention à une restauration (`dashu-restore`) d'une base sauvegardée **avant** la bascule : sa liste est vide, et dashu refuserait de démarrer (le compte de l'API n'y serait pas). Remettre alors la ligne `ALLOWED_EMAILS` dans `dashu.env`, redémarrer, puis relancer `dashu-compte basculer`.

La mise à jour qui apporte `dashu-compte` ne l'installe pas encore (c'est l'ancien `dashu-update` qui tourne) : une fois, après elle, `install -m 755 /opt/dashu/src/deploy/lxc/dashu-compte /usr/local/sbin/`. Les suivantes le tiennent à jour.

**Partager un espace.** Tout espace sauf Perso se partage avec d'autres comptes, depuis Réglages › Espaces › **Membres** : on invite une adresse, qui doit déjà avoir un compte (une première connexion suffit). L'invité accepte ou refuse dans Réglages › Espaces (un nombre le signale sur le menu). Une fois membre, il voit et modifie tout le contenu de l'espace (notes, fichiers, dossiers, tâches, tags), mais ne supprime et ne sort de l'espace que ce qui est à lui (le propriétaire, tout) ; les agendas, Temporaire et les envois en cours restent à chacun. Seul le propriétaire renomme, archive ou supprime l'espace et gère les membres ; un membre peut partir quand il veut. Le détail est dans [SPEC.md](../SPEC.md) (« Espaces partagés »).

**Écrire à plusieurs en direct.** Une note ouverte se connecte au serveur par une WebSocket (`/notes/{id}/live`), un canal ouvert en permanence entre la page et le serveur. Ce que tape quelqu'un d'autre apparaît dans la seconde, avec son curseur et son prénom, comme dans un Google Doc ; ses avatars s'affichent en haut de la note, et le titre suit aussi. Ça vaut pour toutes les notes, pas seulement les partagées : la même note ouverte sur l'ordinateur et sur l'iPhone reste à jour des deux côtés. Le serveur sert d'arbitre : il numérote les modifications (les « étapes » de ProseMirror) et les renvoie dans l'ordre à tous ; il garde la session d'une note en mémoire une minute après le départ de la dernière personne, et le Markdown enregistré reste la seule vérité. Rien à configurer : le tunnel Cloudflare et Tailscale laissent passer les WebSockets.

Quand le direct n'est pas possible (coupure de plus d'une minute, redémarrage de dashu, réseau qui bloque les WebSockets), l'éditeur enregistre comme avant, toutes les deux secondes, avec un **garde-fou de version** : chaque note a un numéro de version, et un enregistrement fait sur une version dépassée est refusé, sans rien écraser (l'indicateur d'état le dit). Le même garde-fou protège une note modifiée par Hermès pendant qu'on l'édite.

**Confidentialité.** `/confidentialite` est une page publique (sans connexion) qui dit ce que dashu garde, pour qui et combien de temps ; elle est liée sous le formulaire de connexion. Son texte est dans `templates/confidentialite.html`.

## Créer les identifiants Google

Gratuit, à faire une fois dans la [Google Cloud Console](https://console.cloud.google.com/).

1. Créer un projet (par exemple « dashu »).
2. Menu **Google Auth Platform** (ou **API et services > Écran de consentement OAuth**) : nom de l'application, adresse d'assistance, audience **Externe**. En mode **Test**, seules les adresses listées dans **Audience > Utilisateurs tests** passent l'écran de Google : y mettre ton adresse, et une seconde adresse Google absente de `ALLOWED_EMAILS` pour vérifier que dashu la refuse. Pour t'en passer, **Audience > Publier l'application** : dashu ne demande que l'identité, la publication est donc immédiate, sans vérification par Google (sans logo dans **Image de marque**, sinon Google vérifie d'abord la marque). Publiée, l'application laisse passer n'importe quel compte Google jusqu'à dashu, qui refuse toujours les adresses absentes de `ALLOWED_EMAILS`. C'est le cas de app.survol.dev depuis le 17 novembre 2026.
3. **Clients > Créer un client**, type **Application Web**. Dans **URI de redirection autorisés**, ajouter exactement :
   - `https://app.survol.dev/auth/google/callback`
   - `http://localhost:3000/auth/google/callback` (pour tester en local)
4. Copier l'ID client et le code secret dans la configuration (`GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` dans `/etc/dashu/dashu.env`, ou `.env` en local), vérifier que `BASE_URL` vaut `https://app.survol.dev`, puis redémarrer dashu.
5. Pour **Google Agenda** (copier les événements de dashu dans l'agenda) : **API et services > Bibliothèque > Google Calendar API > Activer**. Sans cela, Google refuse les envois (« accessNotConfigured ») et dashu le montre dans Réglages. Rien d'autre à configurer : la connexion de l'agenda passe par la même adresse de retour.

Pour se connecter, dashu demande à Google l'identité, l'adresse email et le profil (`openid email profile`) : le prénom, le nom et la photo pré-remplissent le profil une seule fois, s'il est vide (photo seulement depuis `*.googleusercontent.com`). Relier Google Agenda (Réglages › Agenda et tâches) demande en plus `calendar.events` : créer, modifier et supprimer des événements, sans lire les autres agendas. Le jeton de Google est gardé chiffré en base, avec une clé tirée de `SESSION_SECRET` : changer `SESSION_SECRET` oblige à relier l'agenda de nouveau. Tant que Google n'a pas vérifié l'application, sa page de consentement affiche « Google n'a pas validé cette application » ; on continue par « Paramètres avancés ». L'adresse de retour est construite à partir de `BASE_URL` : la connexion Google se fait donc depuis `https://app.survol.dev`, pas depuis l'adresse Tailscale (le mot de passe, lui, marche partout).

## Versions publiées

Pas besoin de compiler dashu pour l'installer : la CI publie des binaires tout faits pour Linux, en x86_64 (processeurs Intel et AMD) et en aarch64 (ARM 64 bits : Raspberry Pi 4 et 5, serveurs ARM). Chaque binaire est lié statiquement à **musl**, une bibliothèque C embarquée dans le binaire : il ne dépend pas de celle du système et tourne sur toute distribution Linux.

Deux **canaux**, c'est-à-dire deux suites de versions :

| Canal | Quand il change | Où |
| --- | --- | --- |
| `stable` | À chaque tag `vX.Y.Z` (numéro de `Cargo.toml`) | [Dernière version](https://github.com/moreauremi/dashu/releases/latest), image `ghcr.io/moreauremi/dashu:latest` et `:X.Y.Z` |
| `v1` | À chaque fusion sur la branche `v1` (CI verte) ; **x86_64 seulement** | Pré-version [`canal-v1`](https://github.com/moreauremi/dashu/releases/tag/canal-v1), image `ghcr.io/moreauremi/dashu:v1` (amd64) |

**aarch64 : seulement pour une version publiée** (décision de Rémi du 19 décembre 2026). La compilation ARM de GitHub prend 27 minutes : elle ne tourne plus à chaque envoi sur `v1`, seulement pour un tag `vX.Y.Z`. Le canal `v1` n'a donc que les archives et l'image x86_64 ; sur Raspberry Pi ou serveur ARM, suivre le canal `stable` (archives et image `latest`/`X.Y.Z` en x86_64 et aarch64). Un tag est donc le premier endroit où une panne propre à aarch64 se voit.

**Doc et tests seuls : pas de reconstruction.** Un envoi qui ne touche que des `*.md` à la racine et `tests/` (sauf `tests/deploy/`, rejoué par la CI) saute les jobs `binaires` et `publier` : le binaire ne change pas. Un envoi forcé, un premier envoi (dont un nouveau tag `vX.Y.Z`), une pull request ou un fichier que le tri ne connaît pas lance tout ; `deploy/` (même ses `.md`, que l'archive embarque) et le code construisent les binaires. Sur `v1`, la comparaison part du commit de `canal-v1` (le dernier binaire publié), pas de l'envoi précédent : un run annulé par un envoi plus récent ne laisse pas de code sans binaire. `canal-v1` reste alors sur le dernier commit construit (l'étiquette n'est déplacée qu'à la fin de `publier`, une fois tous les fichiers envoyés), et l'agent de validation de l'hôte propose ce commit-là, jamais un sommet de doc seule, que `dashu-update --commit` refuserait. **Ordre de mise en place** : l'agent qui lit `canal-v1` (`deploy/hote/`) doit être installé sur l'hôte (`installer.sh` avec un commit qui le contient) avant que ce `ci.yml` n'arrive sur `v1` ; l'ancien agent proposerait le sommet, sans binaire, et la mise à jour échouerait (rien d'installé).

**Chaque envoi ne lance que ce qu'il concerne ; la nuit rejoue tout** (décision de Rémi du 26 décembre 2026). La règle est dans [`.github/tri-ci.sh`](../.github/tri-ci.sh), testée par `tests/deploy/tri-ci.sh` :

| Ce qui change | Jobs lancés |
| --- | --- |
| Des `*.md` à la racine | aucun |
| `src/`, `templates/`, `static/`, `frontend/`, `.sqlx/`, `docs/` | `rust`, `binaires`, `memoire`, `publier` |
| `deploy/`, `tests/deploy/`, et ce que ces tests lisent (`src/main.rs`, `src/memoire/`, `templates/confidentialite.html`) | les mêmes, et `scripts` |
| `src/demo/`, `migrations/` | les mêmes que `src/`, et `demo-statique` |
| `tests/` (sauf `tests/deploy/`) | `rust` (et `demo-statique` pour `tests/demo.rs`) |
| `Cargo.*`, `Dockerfile`, `.github/`, `package.json`, tout fichier inconnu | tout |

- **Clippy** : `--all-features` (tout le code, `vecteurs` et `demo` compris) à chaque envoi, dans `rust` ; `--no-default-features` la nuit et dans le doute. Entre-temps, l'image de `binaires` compile déjà le code sans `vecteurs`, mais pas les tests.
- **La nuit** (2 h 07 à Paris l'hiver, 3 h 07 l'été) : un run complet de `v1`, sauté si ce commit a déjà eu une nuit verte. Il ne publie rien, ne relance pas dashu.dev, et son groupe de concurrence à part l'empêche d'annuler un envoi. Un envoi fait pendant ce run attend une machine du PC. L'agent de validation et le gardien des clés ne lisent que les runs d'un envoi (`event=push`) : une nuit, verte ou rouge, ne compte jamais pour la CI d'un envoi. `atelier-ci` sans argument, lui, montre le dernier run, nuit comprise.
- **`publier`** demande que `rust`, `binaires` et `memoire` aient réussi, et `scripts` et `demo-statique` aussi, sauf si le tri les a sautés. Un échec, une annulation ou un saut non voulu : rien n'est publié.
- **`memoire` reste à chaque envoi** : son binaire porte presque tout le code de Survol, et `memoire-update --commit` n'installe que le commit de `canal-v1`. Garder l'ancienne archive ferait échouer la mise à jour demandée par l'agent de validation, ou laisserait une correction hors de la mémoire.

**Ordre des jobs.** `binaires` (image et tests d'installation, un par architecture) tourne en même temps que `rust` (formatage, clippy, tests) : seul `publier` attend les deux, donc rien n'est publié ni `canal-v1` déplacé si un test échoue. L'image est construite par couches : les dépendances Rust, dans une couche à part (`Dockerfile`), ne se recompilent que si `Cargo.toml`, `Cargo.lock` ou `build.rs` changent ; le cache `type=gha` de la CI garde les couches, pas les montages `--mount=type=cache`. Le premier run après un tel changement (ou quand GitHub a vidé le cache) reste aussi long qu'avant. Le binaire de l'archive `dashu` est celui de l'image (extrait de l'image testée), sans l'option `vecteurs` (recherche vectorielle de la mémoire : candle, tokenizers), pour rester sous 50 Mo. L'archive `dashu-memoire` porte le même code compilé avec `vecteurs` (étape `binaire-memoire` du `Dockerfile`, cache à part) : c'est la seule compilation de plus par architecture. `cargo clippy --no-default-features` (la nuit) vérifie que le code et les tests compilent sans elle.

Chaque version (sur le canal `v1`, sans les archives aarch64) contient `dashu-x86_64-linux.tar.gz`, `dashu-aarch64-linux.tar.gz` (le serveur web), `dashu-memoire-x86_64-linux.tar.gz`, `dashu-memoire-aarch64-linux.tar.gz` (le service mémoire : même code, compilé avec la recherche vectorielle, plus `modele.sha256`) et `SHA256SUMS`, l'empreinte SHA-256 de chaque archive, qui permet de vérifier qu'elle est arrivée intacte. `dashu version --options` dit si un binaire a `vecteurs` (`vecteurs=oui` ou `vecteurs=non`). Une archive contient le binaire, le dossier `deploy/` (services et scripts du serveur) et la licence. Le nom des archives ne porte pas de numéro : l'adresse de téléchargement d'un canal ne change jamais.

```bash
curl -fsSLO https://github.com/moreauremi/dashu/releases/latest/download/dashu-x86_64-linux.tar.gz
```

```bash
curl -fsSL https://github.com/moreauremi/dashu/releases/latest/download/SHA256SUMS | sha256sum -c --ignore-missing
```

`dashu version` affiche la version et le commit dont le binaire est issu (`dashu 1.0.0 <commit>`).

**Publier une version stable.** Mettre le numéro à jour dans `Cargo.toml` (un commit sur `v1`), puis, une fois la CI de `v1` verte :

```bash
git tag v1.0.0 origin/v1 && git push origin v1.0.0
```

La CI refuse un tag qui ne correspond pas au numéro de `Cargo.toml`. À la première publication de l'image, la rendre publique une fois pour toutes : sur GitHub, **Packages > dashu > Package settings > Change visibility**.
