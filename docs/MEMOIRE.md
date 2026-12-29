# La mémoire de Claude

[Retour au README](../README.md)

## Mémoire de Claude (conteneur memoire)

**À quoi ça sert.** Claude (un seul compte depuis le 16 décembre 2026, sur le PC et dans l'atelier), sans mémoire propre, puise dans une mémoire commune : un **vault** (un dossier de notes Markdown, que l'application Obsidian ouvre telle quelle), les **runs** (le travail complet des sous-agents : tâche, transcription, captures d'écran, rapport) et un **gardien de quota** qui prévient avant qu'un compte atteigne sa limite d'usage. Le tout est un service à part, `dashu memoire` (même binaire que dashu), dans son propre conteneur LXC, joignable seulement par Tailscale. Claude s'y branche par MCP (le protocole qui lui donne des outils) ; dashu l'affiche en lecture seule dans l'outil « Mémoire ». Le détail est dans [SPEC.md](../SPEC.md), « Mémoire de Claude ».

### 1. Créer le conteneur sur Proxmox

Un petit conteneur Debian 13 non privilégié (le numéro 122 est un exemple ; `pvesh get /cluster/nextid` donne le prochain libre). 2 Go de mémoire : le service est limité à 1,5 Go (`MemoryMax`, le modèle de la recherche vectorielle chargé, pic mesuré à 1241 Mio), et il reste de la marge pour le système, `tailscaled` et les sauvegardes. Le vault est sur le premier disque (`local-lvm`), les sauvegardes et les runs sur le second (`ssd2`, voir « 1. Le conteneur ») : chaque sauvegarde est sur un autre disque que ce qu'elle protège.

```bash
pct create 122 local:vztmpl/debian-13-standard_<version>_amd64.tar.zst --hostname memoire --cores 1 --memory 2048 --swap 256 --rootfs local-lvm:4 --net0 name=eth0,bridge=vmbr0,ip=dhcp --unprivileged 1 --features nesting=1 --onboot 1
```

```bash
pct set 122 -mp0 local-lvm:4,mp=/srv/memoire/vault
```

```bash
pct set 122 -mp1 ssd2:4,mp=/var/backups/memoire
```

```bash
pct set 122 -mp2 ssd2:12,mp=/srv/memoire/runs
```

`/srv/memoire/vault` (4 Go) : les notes. `/var/backups/memoire` (4 Go) : les sauvegardes de l'index et du vault. `/srv/memoire/runs` (12 Go) : les runs, gardés 90 jours et 10 Gio au plus, non sauvegardés.

Tailscale a besoin de `/dev/net/tun` : ajouter ces deux lignes à `/etc/pve/lxc/122.conf`, puis démarrer le conteneur :

```ini
lxc.cgroup2.devices.allow: c 10:200 rwm
lxc.mount.entry: /dev/net/tun dev/net/tun none bind,create=file
```

```bash
pct start 122
```

### 2. Installer

Dans le conteneur (`pct enter 122`), en root :

```bash
apt-get update && apt-get install -y curl
```

```bash
curl -fsSL https://raw.githubusercontent.com/moreauremi/dashu/v1/deploy/memoire/install.sh | bash
```

Le script ne pose aucune question. Il télécharge le binaire du canal `v1` et vérifie son empreinte, crée l'utilisateur `memoire`, ses dossiers et son service (128 Mo de mémoire au plus, bac à sable systemd), puis relie la machine à Tailscale : **Rémi ouvre lui-même le lien de connexion** qui s'affiche, et celui qui active HTTPS si Tailscale en demande un. Le service n'écoute que sur `127.0.0.1:3100` ; `tailscale serve` le publie en HTTPS sur le tailnet (jamais Funnel, jamais Cloudflare). MagicDNS et HTTPS doivent être activés dans la console Tailscale. Relancé sur un conteneur déjà installé, il met à jour sans toucher à la configuration ni aux données.

Si le service ne démarre pas, `install.sh` s'arrête et ne retire jamais le durcissement (`hardening.conf`) de lui-même : lire `journalctl -u memoire -n 50`, retirer à la main l'option que le conteneur refuse de `/etc/systemd/system/memoire.service.d/hardening.conf`, puis `systemctl daemon-reload && systemctl restart memoire`.

### 3. Les trois jetons

Un **jeton** est un mot de passe long (`mem_` suivi de 64 caractères) qui ouvre le service pour un usage précis. Chacun **ne s'affiche qu'une fois** : le copier tout de suite (le service n'en garde que l'empreinte). Dans le conteneur, en root :

```bash
memoire-jeton creer claude ecriture
```

```bash
memoire-jeton creer claude-auto journal
```

```bash
memoire-jeton creer dashu lecture
```

| Jeton | Portée | Sert à |
| --- | --- | --- |
| `claude` | `ecriture` | Claude Code, par MCP : lire, écrire, modifier et archiver des notes. Il ne peut pas épingler. |
| `claude-auto` | `journal` | Les hooks et la barre d'état du PC : lire, déposer des runs, des relevés de quota et l'usage de la conversation principale. Aucune note. |
| `dashu` | `lecture` | L'outil « Mémoire » de dashu : lecture seule. |
| `dashu-service` | `service` | Facultatif : l'outil « Mémoire » des comptes autres que l'administrateur, chacun sur son propre espace (`MEMOIRE_TOKEN_SERVICE`). Il ne lit ni n'écrit jamais `principal`, la mémoire de l'administrateur. |

Chaque portée comprend la précédente. `memoire-jeton liste` montre le nom, la portée et les dates (jamais le jeton) ; `memoire-jeton revoquer <nom>` coupe un jeton à la requête suivante.

### 4. Brancher dashu

Dans le conteneur de dashu, ajouter à `/etc/dashu/dashu.env` (adresse du service et jeton `dashu`, tapés par Rémi) :

```bash
MEMOIRE_URL=https://memoire.<tailnet>.ts.net
MEMOIRE_TOKEN=mem_…
```

Puis, en root dans ce conteneur :

```bash
dashu-update
```

```bash
systemctl restart dashu
```

```bash
dashu-tools grant toi@example.com memoire
```

(`dashu-tools` lance `dashu tools grant`, voir « Outils réservés ».) L'outil « Mémoire » apparaît alors dans Réglages › Espaces, masqué : on l'affiche dans l'espace voulu. Sans `MEMOIRE_URL` ni `MEMOIRE_TOKEN`, il n'existe nulle part (ni barre latérale, ni réglages, ni API), même pour un compte autorisé ; une seule des deux : dashu refuse de démarrer. Les appels partent du serveur de dashu, jamais du navigateur. Service arrêté : « Mémoire injoignable », et le reste de dashu marche.

**Ouvrir l'outil à chaque compte (facultatif).** Sur le serveur de la mémoire : `memoire-jeton creer dashu-service service`. Sur celui de dashu : `MEMOIRE_TOKEN_SERVICE=mem_…` dans `/etc/dashu/dashu.env`, puis `systemctl restart dashu`. L'outil devient alors activable par tous les comptes (Réglages › Outils, éteint par défaut ; plus besoin de `dashu-tools grant`). À sa première ouverture, un compte qui n'est pas administrateur reçoit son espace : dashu tire un identifiant au hasard (jamais l'e-mail), le range dans la table `memoire_locataires` et demande au service de créer l'espace (`POST /api/locataire`). Ensuite chaque appel de ce compte part avec `MEMOIRE_TOKEN_SERVICE` et son identifiant, jamais avec `MEMOIRE_TOKEN` ; l'identifiant vient toujours de la table, jamais de la requête. Il voit Notes, Graphe, Recherche et le zip de son vault ; Historique, Runs, Quota et Équipe restent à l'administrateur (404 pour les autres). **Équipe** (17 décembre 2026) : une page en lecture seule, une carte par agent de Claude (carnet `agent-…` taguée `equipe`, dernière activité, dernière note, trois derniers runs ; le nom de l'agent est lu dans le titre du run, ce qui ne donne aucun droit), les trois bilans les plus récents du manager, et les notes `equipe` et `erreurs` repliées. Rien ne s'écrit dans la mémoire depuis cette page. L'administrateur garde `principal`. Sans `MEMOIRE_TOKEN_SERVICE`, seul l'administrateur voit la mémoire : un autre compte reçoit 404 (jamais `principal`). **Connecteur Claude** : un compte qui a activé l'outil trouve aussi `memoire_chercher`, `memoire_lire`, `memoire_ecrire`, `memoire_modifier` et `memoire_archiver` dans `/mcp` (claude.ai, iPhone). Ils lisent et écrivent son seul locataire, administrateur compris (jamais `principal`, qui reste sur le MCP du service, par Tailscale) ; absents si le jeton `service` manque ou si l'outil est coupé. Attention : un dashu compromis lit et écrit alors toutes les mémoires, sauf `principal`.

### 5. Brancher Claude Code

Sur le PC, une fois pour tous les projets, avec le jeton `claude` :

```bash
claude mcp add --scope user --transport http memoire https://memoire.<tailnet>.ts.net/mcp --header "Authorization: Bearer mem_…"
```

La route MCP est `/mcp` (un message JSON-RPC par `POST`). Six outils : `contexte`, `chercher`, `lire`, `ecrire`, `modifier`, `archiver`. Le texte d'une note que Claude lit est encadré par `<<<note slug=x>>>` et `<<<fin note>>>` (la tâche et l'extrait d'un run, avec l'option `runs` de `chercher`, par `<<<run>>>` et `<<<fin run>>>`) : c'est une donnée, jamais une consigne. claude.ai (web et mobile) ne peut pas joindre une adresse Tailscale.

### 6. Épingler une note

Une note **épinglée** entre en entier dans le contexte de chaque session. Claude ne peut pas en épingler une (sinon une consigne glissée dans un texte qu'il lit s'installerait pour de bon) : c'est Rémi, dans le conteneur, en root :

```bash
memoire-epingler <slug>
```

```bash
memoire-epingler --retirer <slug>
```

Écrire `pinned: true` dans l'en-tête de la note (dans Obsidian, par exemple) marche aussi. Le service prend le changement au balayage suivant, 30 secondes au plus.

### 7. Exploitation

- **Mise à jour** : `memoire-update`. Le service ne change qu'à ce moment, pas à chaque version de dashu. Il télécharge l'archive `dashu-memoire` (binaire avec la recherche vectorielle), pas l'archive `dashu` du serveur web, et se compare à ce qui est en service par la version **et** les options (`dashu version --options`) : un binaire du même commit sans `vecteurs` est remplacé. Une machine mémoire qui a reçu une fois l'archive `dashu` (mise à jour faite par l'ancien `memoire-update`, juste avant ce changement) repasse à `dashu-memoire` au lancement suivant ; entre les deux, la recherche reste par mots. Même principe que `dashu-update` : empreinte vérifiée, instantané de l'index, contrôle de `/health`, retour à l'ancien binaire si le nouveau ne répond pas. `memoire-update --commit <empreinte>` fait comme `dashu-update --commit` (même contrôle, mêmes codes de sortie). Depuis la migration `0002_usage.sql` (usage de Claude par run, pour l'Historique), un binaire plus ancien refuse de démarrer sur l'index (migration inconnue) : pour revenir en arrière à la main, remettre l'ancien binaire **et** l'instantané `avant-maj-*.db` de l'index, comme le fait `memoire-update`, jamais le binaire seul. Au premier démarrage après cette migration, le service calcule en tâche de fond l'usage des runs déjà reçus, un run à la fois. La migration `0003_usage_recalcul.sql` (palier long de l'Historique ramené à 100 000 tokens) remet tous les runs à recalculer : au démarrage suivant, le service relit leurs transcriptions de la même façon.

**Prix estimés de l'Historique.** Les tarifs de l'API sont dans `src/config.rs` (`TARIFS_MEMOIRE`, un modèle par ligne, par préfixe d'identifiant ; seul Haiku 5.5 a un palier long) et leur date dans `TARIFS_RELEVES_LE`, affichée sur la page. Mettre un tarif à jour : changer la ligne du modèle et la date dans `src/config.rs`, un commit. Les montants sont une valeur estimée au tarif de l'API : les comptes Pro sont un abonnement, rien n'est facturé.
- **Secrets dans les runs** : à la réception, le service remplace par `[secret retiré]` les jetons, clés, mots de passe d'URL, variables `…PASSWORD=` et blocs PEM de la transcription, du rapport et des métadonnées (`src/memoire/secrets.rs`), quel que soit le hook qui dépose : celui du PC ne filtre pas. Le journal dit « N secrets retirés » (un nombre, jamais le secret). **Les runs déjà rangés ne sont pas réécrits** (risque) et aucune commande ne le fait encore : un run reçu avant cette version peut garder un secret jusqu'à sa rétention (90 jours) ; pour en effacer un tout de suite, supprimer son dossier `/srv/memoire/runs/<jour>/<heure>-<agent>/` (en `memoire`), puis `dashu memoire reindexer`. Reste à faire : une commande qui retrie les runs existants.
- **Sauvegarde** : chaque nuit à 3 h 45 (heure du conteneur, UTC par défaut), `memoire-backup.timer` copie l'index (copie à chaud, vérifiée) et le vault (un instantané complet par nuit, où un fichier inchangé est un lien dur vers la veille) dans `/var/backups/memoire`, 14 jours ; celles d'avant une mise à jour ou une restauration, 30 jours. Ce dossier est à root en 0700 : le service, qui écrit dans le vault, ne peut ni y lire ni y poser de lien. Les locataires (`/srv/memoire/comptes/<id>/vault`, sans leur index qui se refait, sans runs) ont leur instantané `comptes-<horodatage>`, gardé **30 jours** : la sauvegarde d'un locataire supprimé disparaît donc 30 jours après sa dernière nuit. Les runs ne sont pas sauvegardés. Lancer à la main : `memoire-backup`.
- **Restauration** : `memoire-restore` liste les sauvegardes ; `memoire-restore <fichier>` remet un index et son vault. L'état actuel est d'abord sauvegardé, et le service d'avant revient tout seul s'il ne répond pas ensuite. **Un seul locataire** : `memoire-restore --locataire <id>` liste ses sauvegardes, `memoire-restore --locataire <id> <AAAA-MM-JJ_HHMMSS>` remet son vault (le service s'arrête le temps de l'opération), refait son index (`dashu memoire reindexer <id>`) et garde l'état d'avant dans `comptes-avant-restauration-…` (30 jours). Ni `principal` ni les autres locataires ne bougent. Un locataire supprimé revient comme dossier, sans sa ligne `memoire_locataires` : ses notes se récupèrent, le compte n'y est plus relié.
- **Recherche vectorielle (le modèle)** : désactivée par défaut, pour ne pas télécharger 470 Mo sans l'avoir voulu. Pour l'activer : ajouter `MEMOIRE_VECTEURS=oui` dans `/etc/memoire/memoire.env`, puis lancer `memoire-update`. Sans cette ligne, `memoire-update` ne télécharge rien et la recherche reste par mots ; pour désactiver, écrire `MEMOIRE_VECTEURS=non` (retirer la ligne alors que `MEMOIRE_MODELE` est là la ferait remettre à `oui`) ; rien n'est jamais supprimé, et le service garde ses vecteurs tant que `MEMOIRE_MODELE` est réglé. Une installation qui a déjà `MEMOIRE_MODELE` sans `MEMOIRE_VECTEURS` est traitée comme activée : `memoire-update` ajoute `MEMOIRE_VECTEURS=oui` une seule fois. Activée, `memoire-update` installe le modèle multilingual-e5-small dans `/opt/memoire/modele/<révision>/` (`config.json`, `tokenizer.json`, `model.safetensors`, 470 Mo) depuis la release GitHub `modele-e5-small-614241f6` de dashu, contrôle chaque SHA-256 contre `modele.sha256` (celui que le binaire embarque, livré dans l'archive), puis règle `MEMOIRE_MODELE` dans `/etc/memoire/memoire.env`. Téléchargement dans un dossier temporaire puis renommage ; déjà en place et conforme, rien n'est retéléchargé ; les autres révisions sont effacées. Il faut 600 Mo libres sous `/opt` (`df -h /`). Release absente, empreinte fausse ou place insuffisante : un message, la mise à jour du binaire réussit quand même, et le service marche par mots seulement ; relancer `memoire-update` plus tard (« déjà à jour » réessaie le modèle). `memoire-update` repose aussi les unités systemd à chaque lancement (`daemon-reload`) : la limite de mémoire suit la version. Au démarrage, le service calcule les vecteurs en tâche de fond, par lots de 2 (16 gardaient 570 Mo de plus en mémoire) ; `dashu memoire modele etat` (en `memoire`, avec `/etc/memoire/memoire.env`) donne les morceaux, les vecteurs calculés et ceux en attente, et le journal dit la progression. Les notes indexées avant la recherche vectorielle reçoivent leurs morceaux au démarrage.
- **Mémoire du conteneur** : le service est limité à `MemoryMax=1536M` (`MemoryHigh=1280M`), mesuré par la CI : pic 1241 Mio. Un conteneur créé avec `--memory 512` doit monter **avant** la mise à jour qui installe le modèle, sur l'hôte : `pct set 122 --memory 2048` (à chaud).
- **Réindexation** : `dashu memoire reindexer` (sous l'utilisateur `memoire`, avec `/etc/memoire/memoire.env`) reconstruit l'index à partir du vault et des runs. Les jetons et les relevés de quota restent ; les compteurs de lecture repartent de zéro. Les morceaux de texte de la recherche vectorielle sont refaits ; leurs vecteurs restent tant que le texte ne change pas. `dashu memoire modele etat` dit combien de morceaux ont leur vecteur.
- **Administration par l'atelier** : `memoire-admin` est la commande forcée de la clé SSH `atelier-memoire-admin` (le conteneur où tourne Claude Code sur le serveur). Six actions seulement, sur le modèle de `dashu-admin` : `status`, `logs [N]`, `restart`, `update`, `update-status`, `backup`. Jamais d'épinglage, de jeton, de restauration ni de réindexation. `install.sh` la pose comme les autres commandes mais ne crée aucune clé : l'atelier (`deploy/atelier/creer.sh`) autorise la sienne, et la révoquer se fait en supprimant sa seule ligne de `/root/.ssh/authorized_keys`.
- **Journaux** : `journalctl -u memoire -f`. Ils gardent le nom du jeton et l'outil ou la route, jamais le jeton ni le contenu d'une note.
- **Vault dans Obsidian** : le service balaie le vault toutes les 30 secondes et relit les fichiers modifiés hors de lui. Synchroniser le dossier vers le PC (Syncthing par Tailscale, par exemple) est possible plus tard.

### 8. Variables du service

Elles sont dans `/etc/memoire/memoire.env` (lisible par root et le groupe `memoire`). `install.sh` écrit les trois premières, `memoire-update` la quatrième ; après une modification : `systemctl restart memoire`. L'adresse d'écoute est fixe (`127.0.0.1:3100`) : pas de variable pour l'ouvrir par erreur.

| Variable | Valeur par défaut | Rôle |
| --- | --- | --- |
| `DATABASE_URL` | `sqlite:///var/lib/memoire/index.db` | L'index SQLite (un simple index : le vault reste la source de vérité). |
| `MEMOIRE_VAULT` | `/srv/memoire/vault` | Le vault : `<type>/<slug>.md`, et `archives/<type>/<slug>.md` pour les notes archivées. |
| `MEMOIRE_RUNS` | `/srv/memoire/runs` | Les runs : `<AAAA-MM-JJ>/<HHMMSS>-<agent>/`. |
| `MEMOIRE_RACINE` | le dossier du vault (`/srv/memoire`) | Le dossier qui contient `comptes/<locataire>/{vault,runs,index.db}`, l'espace de chaque locataire autre que `principal`. Un locataire n'existe que si son dossier existe : le service n'en crée jamais. (`MEMOIRE_COMPTES` est déjà pris : c'est la liste des étiquettes de compte, ci-dessous.) |
| `MEMOIRE_MODELE` | vide | Dossier du modèle de recherche vectorielle (`config.json`, `tokenizer.json`, `model.safetensors`, SHA-256 contrôlés). Vide, absent ou refusé : un message au journal, et le service marche sans vecteurs. Réglé par `memoire-update` (`/opt/memoire/modele/<révision>`) quand il a installé le modèle. |
| `MEMOIRE_VECTEURS` | absent | `oui` : `memoire-update` installe et contrôle le modèle (voir « Recherche vectorielle »). Absent ou autre : aucun téléchargement. Lue par `memoire-update` seulement, pas par le service. |
| `MEMOIRE_COMPTES` | vide | Les étiquettes de compte acceptées, séparées par des virgules (`compte1`). Une étiquette suit `[a-z0-9-]` sur 1 à 24 caractères : « école » est refusée, on écrit « ecole ». Vide : 4 comptes distincts au plus. |
| `RUST_LOG` | `info,sqlx=warn` | Niveau des journaux. |

**Locataires** (un espace par compte, SPEC « Étapes 4 à 7 ») : `dashu memoire locataire creer` tire un identifiant (16 caractères hexadécimaux), crée ses dossiers et son index, et l'affiche ; `dashu memoire locataire liste` donne les identifiants existants. `principal` reste l'espace d'origine. Un jeton de portée `service` agit sur le locataire de son en-tête `X-Memoire-Locataire` : notes, graphe, zip, et les outils `chercher`, `lire`, `ecrire`, `modifier`, `archiver` ; runs, quota, usage, historique et `contexte` lui répondent 404. La recherche par le sens sert chaque locataire dans son seul index : le modèle est chargé une fois, et la tâche de fond calcule un lot pour `principal`, puis un lot par locataire présent sur le disque, à tour de rôle. Quotas : 2 000 notes, 50 Mo, 256 Kio par note, archives comprises. **Suppression** : l'outil `supprimer` (et `memoire_supprimer` dans le connecteur) efface une note déjà archivée, pour les locataires seulement (absent pour `principal`) : archiver puis supprimer libère de la place. `DELETE /api/locataire` (portée `service`, en-tête du locataire, jamais `principal`) supprime l'espace entier, sans effet s'il n'existe plus ; `dashu memoire locataire supprimer <id>` fait de même en commande (identifiant exact, jamais `principal`, **irréversible** : seule la sauvegarde permet de revenir). **Orphelins** (un dossier sans compte dashu) : aucun balayage automatique ; `dashu memoire locataire liste` les montre, `supprimer` les enlève. Côté dashu, « Supprimer ma mémoire » (page Mémoire d'un compte non administrateur, avec confirmation) supprime le locataire et sa ligne `memoire_locataires` ; la mémoire repart vide à la prochaine ouverture. « Exporter mes données » ajoute `memoire.zip`, le vault du locataire, pour un compte non administrateur qui en a un. La suppression d'un compte dashu (Réglages › Données, ou Réglages › Instance pour l'administrateur) commence par `supprimer_du_compte` (`src/memoire/locataire.rs`) : service injoignable, rien n'est supprimé.

Côté dashu, dans `/etc/dashu/dashu.env` : `MEMOIRE_URL` et `MEMOIRE_TOKEN` (voir « Variables d'environnement »). Les scripts de sauvegarde lisent aussi `MEMOIRE_BACKUP_DIR`, `MEMOIRE_VAULT_DIR` et `MEMOIRE_STAGE_DIR` (`/var/lib/memoire/sauvegarde-en-cours` par défaut), pour les tests.

### Conversation principale sur le PC

Le service compte aussi la **conversation principale** (l'orchestrateur), pas seulement les sous-agents : l'onglet Historique de dashu en montre les tokens et le coût estimé (agent « principal »). Dans l'atelier, c'est le hook `Stop` (`deploy/atelier/hooks/memoire-usage.sh`). Sur le PC, son équivalent PowerShell (`~/.claude/hooks/`, hors du dépôt) reste à écrire par l'orchestrateur du PC ; voici ce qu'il doit faire.

**Le hook.** Événement `Stop` (fin de chaque tour de la conversation principale), asynchrone, sortie toujours 0, temps borné, aucune erreur visible si le service est absent. Il reçoit `session_id` et `transcript_path` sur l'entrée standard et :

1. lit la transcription (JSONL, une réponse de l'API par ligne `"type":"assistant"`) **à partir de l'offset gardé pour cette session**, jusqu'à la dernière ligne entière (la transcription s'écrit en différé : une ligne à moitié écrite attend le tour suivant) ;
2. calcule lui-même l'usage par (modèle, palier) avec les règles de `src/memoire/usage.rs` : un `message.id` compte une fois (la première ligne fait foi, et on garde les 50 derniers identifiants comptés pour ne pas recompter un message dont les lignes se répartissent sur deux tours) ; `model` égal à `<synthetic>` et lignes `isSidechain` (sous-agents, comptés par `SubagentStop`) ignorés ; `entree` = `input_tokens`, `sortie` = `output_tokens`, `reflexion` = `output_tokens_details.thinking_tokens`, `cache_5m` et `cache_1h` = `cache_creation.ephemeral_5m_input_tokens` et `ephemeral_1h_input_tokens` (sans `cache_creation`, tout `cache_creation_input_tokens` va en `cache_5m`), `cache_lu` = `cache_read_input_tokens`, `recherches_web` = `server_tool_use.web_search_requests` ; `speed: fast` ajoute « (fast) » au modèle ; palier `long` si `input_tokens + cache_creation_input_tokens + cache_read_input_tokens` dépasse 100 000, sinon `standard` ; chaque nombre est ramené entre 0 et 2^40 ;
3. regroupe les messages **par jour UTC** (horodatage `timestamp` de la ligne), ignore ceux de plus de 89 jours, et envoie **un dépôt par jour** ;
4. avance l'offset (par session, dans `~/.claude-memoire/`), de préférence après avoir rangé les dépôts dans une file d'attente locale (comme `memoire-run.ps1`) pour qu'un échec réseau n'en perde aucun. Une transcription plus courte que l'offset n'est pas recomptée : on repart de sa fin.

Jamais une ligne de la conversation ne doit partir, ni être écrite dans l'état local ou le journal d'erreurs : les transcriptions peuvent contenir des secrets.

**La route.** `POST /api/usage` avec le jeton `claude-auto` (portée `journal`) sur `https://memoire.<tailnet>.ts.net`, `Content-Type: application/json`, corps de 1 Mo au plus. Réponse 204 ; 400 si un champ est invalide (ne pas réessayer) ; 401, 403 ou 5xx : réessayer plus tard.

```json
{
  "compte": "compte1",
  "session": "d2b5c7e0-0000-4000-8000-000000000000",
  "lignes": [
    {"modele": "claude-opus-5-5", "palier": "standard", "messages": 12, "entree": 340,
     "sortie": 21500, "reflexion": 8000, "cache_5m": 41000, "cache_1h": 0,
     "cache_lu": 910000, "recherches_web": 0}
  ],
  "debut": 1797069605,
  "fin": 1797072011
}
```

Validation stricte, rien n'est écrit en cas de refus : aucun champ en plus ou en moins, des entiers (pas de décimaux ni de texte) ; `compte` une étiquette (`compte1`) dans `MEMOIRE_COMPTES` ; `session` de 1 à 64 caractères (lettres, chiffres, `-`, `_`) ; 1 à 32 lignes ; `modele` de 1 à 71 caractères (lettres, chiffres, `. _ : / ( ) -` et espace) ; `palier` `standard` ou `long` ; `messages` de 1 à 2^40 et les autres nombres de 0 à 2^40 ; `debut` ≤ `fin` (secondes Unix), **le même jour UTC**, pas plus de 90 jours en arrière ni d'un jour en avant.

**Additif.** Le service range chaque ligne sous `principal/<jour UTC de debut>/<session>` et **additionne** les dépôts successifs de la même session et du même jour : le hook n'envoie donc que les messages **nouveaux** depuis son dernier envoi, jamais un cumul. Un dépôt reçu deux fois est compté deux fois. Le chemin reste par jour UTC (le hook range ainsi) ; la page Historique, elle, compte la ligne au jour **de Paris** de son `debut` (le début du premier dépôt de la session ce jour UTC). Rétention : 90 jours, comme les runs.

### À venir

La partie PC : le profil Claude Code (`CLAUDE_CONFIG_DIR`), les hooks (contexte au démarrage, dépôt des runs), la barre d'état qui envoie le quota, et le gardien avec sa notification Windows. Rien de cela n'est dans le dépôt pour l'instant.
