# Faire tourner Survol sur un serveur

[Retour au README](../README.md)

## Déploiement : homelab, Tailscale et tunnel Cloudflare

dashu tourne **sans Docker**, dans un conteneur LXC Debian du serveur Proxmox de la maison (c'est l'instance de Rémi ; l'installation est la même ailleurs) : le binaire publié par la CI est téléchargé, vérifié et lancé par systemd. Il n'écoute que sur `127.0.0.1:3000`. Deux chemins y mènent, sans ouvrir un seul port sur la box :

```text
                  ┌───────────────────── conteneur LXC « dashu » ──────────────────────┐
partout ──HTTPS──> Cloudflare ══tunnel══> cloudflared ──┐
                  │                                     ├──HTTP──> dashu 127.0.0.1:3000 ──> /var/lib/dashu/dashu.db
tailnet ──HTTPS──> tailscale serve ─────────────────────┘
                  └─────────────────────────────────────────────────────────────────────┘
```

| Adresse | Sert à |
| --- | --- |
| `https://app.survol.dev` | L'application, depuis n'importe où (tunnel Cloudflare). C'est le `BASE_URL`. |
| `https://dashu.<tailnet>.ts.net` | La même application, pour les appareils du réseau Tailscale. Reste joignable si Cloudflare tombe. |
| `https://survol.dev` | La page d'accueil publique du projet (dossier `website/` de la branche `main`, GitHub Pages). |

Une autre méthode, avec Docker, est décrite plus bas : [Variante : Docker](#variante--docker).

### 1. Le conteneur

Sur l'hôte Proxmox, un conteneur Debian 13 non privilégié : 2 cœurs, 4 Go de mémoire (la compilation en demande environ 1,2 Go, les conversions de la v2 davantage ; dashu seul tient dans 50 Mo), 16 Go de disque. Trouver puis télécharger le modèle Debian 13 :

```bash
pveam update && pveam available --section system | grep debian-13
```

```bash
pveam download local debian-13-standard_<version>_amd64.tar.zst
```

Puis créer le conteneur (ici le numéro 120 ; `pvesh get /cluster/nextid` donne le prochain libre) :

```bash
pct create 120 local:vztmpl/debian-13-standard_<version>_amd64.tar.zst --hostname dashu --cores 2 --memory 4096 --swap 1024 --rootfs local-lvm:16 --net0 name=eth0,bridge=vmbr0,ip=dhcp --unprivileged 1 --features nesting=1 --onboot 1
```

Tailscale a besoin de `/dev/net/tun` : ajouter ces deux lignes à `/etc/pve/lxc/120.conf`, puis démarrer le conteneur (`pct start 120`) :

```ini
lxc.cgroup2.devices.allow: c 10:200 rwm
lxc.mount.entry: /dev/net/tun dev/net/tun none bind,create=file
```

**Second disque.** Les sauvegardes, et à partir de la v2 les fichiers, vont sur un autre disque physique que la base. Sur l'hôte, le disque est déclaré comme stockage LVM-thin (ici `ssd2` ; dans l'interface : **Disques > LVM-Thin > Créer**, ou la commande ci-dessous), puis deux volumes en sont montés dans le conteneur. Proxmox les crée, les formate et gère leurs droits dans un conteneur non privilégié ; ils se branchent même à chaud.

```bash
pvesh create /nodes/<nœud>/disks/lvmthin --device /dev/disk/by-id/<disque> --name ssd2 --add_storage 1
```

```bash
pct set 120 -mp0 ssd2:45,mp=/srv/dashu
```

```bash
pct set 120 -mp1 ssd2:5,mp=/var/backups/dashu
```

`/srv/dashu` (45 Go) accueille les fichiers de la v2. `/var/backups/dashu` (5 Go) reçoit les sauvegardes de la base : les scripts écrivent déjà là, rien d'autre à changer.

Les fichiers, eux, sont sauvegardés dans l'autre sens : sur le **premier** disque (`local-lvm`, celui du système), dans un troisième volume. Vérifier d'abord la place libre sur `local-lvm` (`pvesm status`), puis, sur l'hôte (50 Go, autant que les fichiers ; à réduire si la place manque) :

```bash
pct set 120 -mp2 local-lvm:50,mp=/var/backups/dashu-fichiers
``` Sur un conteneur déjà installé, copier d'abord le contenu de `/var/backups/dashu` ailleurs, monter le volume, puis remettre les fichiers (propriétaire `dashu:dashu`, droits `750`). Un volume s'agrandit à chaud : `pct resize 120 mp0 +10G`.

### 2. dashu

Dans le conteneur (`pct enter 120`), en root :

```bash
apt-get update && apt-get install -y curl
```

```bash
curl -fsSL https://raw.githubusercontent.com/moreauremi/dashu/v1/deploy/lxc/install.sh | bash
```

[`deploy/lxc/install.sh`](../deploy/lxc/install.sh) pose les questions décrites dans [Installer dashu en une commande](INSTALLER.md#installer-dashu-en-une-commande) : pour ce serveur, Tailscale et le nom de domaine (étapes 3 et 4 ci-dessous, que le script fait lui-même). Il télécharge le binaire, crée l'utilisateur système `dashu`, écrit la configuration dans `/etc/dashu/dashu.env` (un `SESSION_SECRET` est généré), installe le service, la sauvegarde nocturne et les scripts d'exploitation, puis affiche l'adresse et le code du [premier lancement](INSTALLER.md#premier-lancement), où se crée le compte. L'ancienne forme, sans question, marche toujours : `bash -s -- toi@example.com https://app.survol.dev` (dashu n'écoute alors que sur la machine, `ALLOWED_EMAILS` contient cette adresse, et le compte se crée au premier lancement ou avec `dashu-compte mot-de-passe`). `--depuis-les-sources` compile le code au lieu de télécharger le binaire (Rust, 10 à 20 minutes).

Ce qui est installé :

| Élément | Rôle |
| --- | --- |
| `/usr/local/bin/dashu` | Le binaire. |
| `/opt/dashu/share` | Le reste de la version installée : services, scripts, fichiers d'Hermès (`deploy/`), licence. |
| `/etc/dashu/dashu.env` | Les variables d'environnement (lisible par root et le groupe `dashu` seulement). |
| `/etc/dashu/branch`, `/etc/dashu/source` | Le canal suivi (`stable` ou `v1`) et le mode de mise à jour (`binaire` ou `sources`). |
| `/var/lib/dashu/dashu.db` | La base SQLite. |
| `dashu.service` | Le service, sous l'utilisateur `dashu`, 512 Mo de mémoire au plus (ralenti au-delà de 384 Mo plutôt que tué), durci (`deploy/lxc/hardening.conf` : système en lecture seule sauf `/var/lib/dashu`, aucune capacité). |
| `dashu-tunnel.service` | Le tunnel Cloudflare, si cet accès est choisi. Son jeton est dans `/etc/dashu/tunnel.env` (root seulement). |
| `dashu-backup.timer` | La sauvegarde, chaque nuit à 3 h 30. |
| `dashu-update`, `dashu-backup`, `dashu-restore`, `dashu-admin`, `dashu-compte`, `dashu-quota`, `dashu-tools`, `dashu-telechargeur`, `dashu-reunion`, `dashu-validation` | Les scripts d'exploitation, dans `/usr/local/sbin` : tous les fichiers `dashu-*` sans extension de `deploy/lxc`, remis à jour par `dashu-update`. |

Après une modification de `/etc/dashu/dashu.env` : `systemctl restart dashu`.

`dashu-update` remplace le binaire et les scripts, pas les fichiers `.service` déjà installés. Sur un serveur installé avant le 27 décembre 2026 (256 Mo), les limites de 384 et 512 Mo se posent une fois, à chaud et sans redémarrage : `systemctl set-property dashu MemoryHigh=384M MemoryMax=512M` (systemd la garde dans `/etc/systemd/system.control/`).

Le shell ouvert par `pct enter` n'a pas toujours `/usr/local/sbin` ni `/usr/local/bin` dans son `PATH` (la liste des dossiers où le shell cherche les commandes). `install.sh` et `dashu-update` les ajoutent une fois au `~/.bashrc` de root (ligne marquée « PATH ajouté par dashu ») : rouvrir le shell après la première mise à jour. Les scripts, eux, ne dépendent pas de ce `PATH` : chacun pose le sien, et appelle le binaire par son chemin complet sous `runuser`, qui remet son propre `PATH`. Le test `tests/deploy/chemins.sh`, rejoué par la CI, le vérifie. Les services de dashu ne sont pas concernés : systemd leur donne un `PATH` complet.

### 3. Tailscale

Dans le conteneur :

```bash
curl -fsSL https://tailscale.com/install.sh | sh
```

```bash
tailscale up --hostname dashu
```

```bash
tailscale serve --bg 3000
```

`tailscale serve` publie dashu en HTTPS sur le réseau Tailscale, avec un certificat valide. Il faut MagicDNS et HTTPS activés dans la console Tailscale.

### 4. Tunnel Cloudflare

1. Le domaine `survol.dev` utilise les serveurs DNS de Cloudflare (offre gratuite).
2. Dans **Zero Trust > Réseaux > Tunnels**, créer un tunnel de type **Cloudflared**, choisir Debian et lancer dans le conteneur les commandes affichées (elles installent `cloudflared` comme service). Le jeton du tunnel est un secret : il ne quitte pas le conteneur.
3. Dans les **routes publiées** du tunnel, ajouter `app.survol.dev` vers `http://localhost:3000`.
4. Dans **Analytics & Logs > Web Analytics**, désactiver l'injection automatique pour `survol.dev` (**Manage Site**, réglage **Disable** ; il faut parfois d'abord ajouter le site à Web Analytics pour voir ce réglage). Sinon Cloudflare ajoute un script de mesure à chaque page, que la CSP de dashu bloque, avec une erreur dans la console. Vérification : `curl -s https://app.survol.dev/login | grep -c beacon` doit répondre `0`.

**Changement de domaine (de `app.dashu.dev` à `app.survol.dev`).** Garder la route `app.dashu.dev` sur le même tunnel : la page de validation (`valider.dashu.dev`) lit encore `https://app.dashu.dev/validation/<id>` (constante de `deploy/valider/valider.js`). Dans la zone `dashu.dev`, une règle de redirection (Rules > Redirect Rules, enregistrement proxifié) renvoie en 308 tout le reste vers `https://app.survol.dev` en gardant chemin et paramètres, sauf `/validation/`. Les sessions ne suivent pas (le cookie `__Host-dashu` est propre à l'hôte) : on se reconnecte ; ajouter aussi la nouvelle adresse de retour dans la console Google ; refaire le connecteur MCP de claude.ai avec la nouvelle adresse.

### 5. Mise à jour

```bash
dashu-update
```

Le script télécharge la dernière version du canal (noté dans `/etc/dashu/branch` : `stable` ou `v1`), vérifie son empreinte et la compare à `dashu version`. S'il y a du nouveau, il sauvegarde la base (`avant-maj-*.db`), remplace le binaire et redémarre : une à deux minutes. Si la nouvelle version ne répond pas sur `/health` dans les 20 secondes, il remet l'ancien binaire et la base d'avant. Une archive qui ne correspond pas à son empreinte ne change rien en service. La version en service est notée dans `/etc/dashu/deployed-commit`. Les scripts de `deploy/lxc/` et `/opt/dashu/share` sont remis à jour en même temps que le binaire. Les migrations de la base s'appliquent au démarrage. Revenir à la version précédente après une mise à jour qui a démarré : « Sauvegardes et restauration › Jour de panne », B.

Le mode est noté dans `/etc/dashu/source`. En mode `sources` (un serveur installé avant les binaires, avec le code dans `/opt/dashu/src`), le script récupère la branche et recompile, comme avant : 10 à 20 minutes ; si la compilation échoue, rien ne change en service. `dashu-update --depuis-les-sources` force ce mode une fois.

`dashu-update --commit <empreinte>` (40 caractères hexadécimaux, en minuscules) n'installe que ce commit : après la vérification de `SHA256SUMS`, le commit du binaire téléchargé (dernier mot de `dashu version`) doit être celui demandé, sinon le script écrit « le canal v1 a changé (X au lieu de S) : rien n'est installé » et sort avec le code 1, sans rien changer. Une empreinte mal formée sort avec le code 2, et l'option est refusée en mode `sources`. Toute autre option est refusée (code 2) : une faute de frappe ne doit jamais installer sans ce contrôle. Sans l'option, rien ne change. C'est ce que l'agent de validation utilisera (SPEC, « Validation des mises à jour sur l'iPhone ») pour qu'une version poussée entre le « Oui » de Rémi et la mise à jour ne passe pas sans validation. Un `dashu-update` d'avant cette version ignore l'option : une première mise à jour normale, sans option, doit d'abord l'apporter.

**Validation des mises à jour sur l'iPhone, côté dashu** (SPEC, « Validation des mises à jour sur l'iPhone » ; étape 2 de la livraison : l'agent de l'hôte, la commande de l'atelier et la page publiée sont décrits plus bas). dashu **relaie seulement** : il range ce que l'agent de l'hôte (`dashu-valideur`) dépose, le rend à la page de validation (`https://valider.dashu.dev`), garde sa réponse pour l'agent et envoie les notifications. Il ne crée jamais une demande, ne modifie jamais ses octets, n'a aucune clé et ne vérifie aucune signature : c'est l'hôte qui vérifie. Un dashu compromis peut bloquer ou envoyer un faux Non, jamais faire exécuter quelque chose.

- **`dashu-validation`** (root, dans le conteneur, installé par `dashu-update` avec les autres `dashu-*` ; l'agent l'appelle par `pct exec`) lance `dashu validation …` sous l'utilisateur `dashu` : `deposer <id> <expire>` (les octets sur l'entrée standard, 16 Kio au plus ; la ligne en attente précédente passe à `annulee`), `lire <id>` (une ligne : `attente`, `non`, `oui <clientDataJSON> <authenticatorData> <signature> <identifiant>` ou `cle <clientDataJSON> <spki> <identifiant>` ; rien d'autre, un refus pour une ligne close, expirée ou inconnue), `resultat <id> <faite|echouee|refusee>` (le texte sur l'entrée standard, 2 Kio au plus, contrôles et caractères invisibles retirés ; une seule fois, et seulement après un Oui) et `annuler <id>`. Un refus sort avec le code 1 et le motif sur la sortie d'erreur.
- **Ce que dashu accepte au dépôt** : un identifiant de 32 caractères hexadécimaux minuscules ; une date d'expiration en secondes Unix, dans les 24 heures qui viennent ; des octets en JSON, `v` à 1, `id` égal à l'identifiant donné, `genre` `demande` ou `enregistrement` ; pour une demande, de quoi écrire la notification (`commit` de 40 hexadécimaux, `branche`, `titre`, `actions` parmi `memoire`, `dashu`, `atelier`). Tout le reste est refusé, sans rien créer ni annuler. Les octets sont rangés tels quels dans la table `validations` (migration 0037) ; les lignes de plus de 30 jours sont effacées.
- **Deux routes publiques** (avec `/health` et les fichiers statiques, les seules sans session ni jeton CSRF ; aucun cookie lu ni posé) : `GET /validation/<id>` rend les octets exacts en `application/json` (404 pour un id inconnu, mal formé, annulé ou expiré) et `POST /validation/<id>` reçoit la réponse de la page en `text/plain` (une requête « simple » : pas de pré-vol `OPTIONS`). Réponses lisibles par la page (`Access-Control-Allow-Origin: https://valider.dashu.dev`, jamais en cache), erreurs comprises. Le `POST` porte `{"oui":{"clientDataJSON":…,"authenticatorData":…,"signature":…,"id":…}}`, `{"non":true}` ou, pour l'enregistrement de la passkey, `{"cle":{"clientDataJSON":…,"spki":…,"id":…}}` ; chaque champ est vérifié par sa forme (base64url sans remplissage ; `authenticatorData` de 37 octets exactement, signature de 8 à 72 octets, `clientDataJSON` d'1 Kio au plus, `spki` de 91 octets, identifiant de 1 à 1 023 octets), sinon 400. 8 Kio au plus (413), une seule réponse par ligne (409 ensuite), 404 hors ligne active, 10 requêtes par minute et par adresse IP pour les deux routes (429).
- **Notifications** : au passage suivant des rappels (une minute au plus), une notification « Mise à jour à valider » (`v1 abc1234 « titre » : mémoire, dashu, atelier`, qui ouvre `https://valider.dashu.dev/#<id>`) ou « Enregistrer la clé de validation », puis « Mise à jour faite : abc1234 » (ou « échouée », « refusée ») avec le texte du résultat, une fois chacune, à chaque appareil du compte administrateur. Pas d'interrupteur. Une notification qu'aucun appareil n'a reçue est retentée à chaque passage, jusqu'à l'expiration de la demande. Le service worker (`/sw.js`) ouvre, en plus de dashu, cette seule origine, et seulement par `openWindow`.

**Validation des mises à jour sur l'iPhone, l'agent de l'hôte** (`deploy/hote/`, étape 3 de la livraison ; la page publiée est décrite plus bas). L'agent ne fait rien tant qu'aucun souhait n'est écrit : c'est `atelier-valider` qui l'écrit, depuis l'atelier (étape 4, voir « Atelier »). `dashu-valideur` tourne **en root sur l'hôte Proxmox**, toutes les 30 secondes (`dashu-valideur.timer`). Il lit le souhait de l'atelier (une date, par `pct exec`), regarde GitHub tant qu'un souhait attend (une requête toutes les 3 minutes au plus, sans jeton), écrit lui-même la demande quand la CI de `v1` est verte, la dépose dans dashu, puis relit la réponse. Le commit proposé, `S`, est celui de l'étiquette `canal-v1` (le dernier binaire publié), et seulement s'il est un ancêtre du sommet vert de `v1` (ou ce sommet), descend du dernier commit mené à bout et en diffère (10 demandes par 24 heures au plus, décision de Rémi du 12 décembre 2026). Un sommet de doc seule n'a pas de binaire : l'agent propose alors le commit du binaire publié en dessous, ou rien si c'est déjà celui en service (« rien de nouveau », le souhait attend puis expire). Un Oui est vérifié sur l'hôte (challenge = SHA-256 des octets de la demande, origine `https://valider.dashu.dev`, ni cadre ni `crossOrigin`, empreinte du site, Face ID ou code, signature ECDSA P-256 avec la clé enregistrée ici, usage unique) ; alors seulement partent, dans cet ordre, `memoire-update --commit S`, `dashu-update --commit S` et, si `deploy/atelier/` ou `memoire-admin` changent, `creer.sh --commit S --sans-terminal`. Un échec arrête la suite. L'agent n'a ni port, ni secret, ni binaire de dashu, et **ne se met jamais à jour lui-même** : le changer reste un geste de console, depuis un commit relu.

Installation, une fois, à la console de l'hôte (`root@pve`), avec l'empreinte complète `C` d'un commit relu (jamais `v1`) ; elle installe `jq` s'il manque, l'agent et ses deux unités pris à ce commit, crée `/var/lib/dashu-valideur` (root, 0700) et y note `dernier` = `C` :

```bash
C=<empreinte complète du commit relu>
curl -fsSL "https://raw.githubusercontent.com/moreauremi/dashu/$C/deploy/hote/installer.sh" | bash -s -- --commit "$C"
```

Les commandes de Rémi, à la console de l'hôte :

| Commande | Ce qu'elle fait |
| --- | --- |
| `dashu-valideur enregistrer` | Enregistre la passkey de l'iPhone : une notification « Enregistrer la clé de validation », la page crée la passkey et montre son empreinte ; l'agent montre la sienne et demande « Même empreinte que sur l'iPhone ? (oui/non) ». Seul `oui` écrit la clé (elle remplace l'ancienne). La page publiée doit avoir été vérifiée (`verifier.sh`) avant. |
| `dashu-valideur oublier` | Efface la clé : plus aucun Oui n'est accepté. Retirer aussi la passkey de l'iPhone (Réglages › Mots de passe). |
| `dashu-valideur etat` | Empreinte de la clé, `dernier`, souhait en attente, demande active, demandes des dernières 24 heures, dernière lecture de GitHub. |
| `journalctl -u dashu-valideur` | Le journal : souhaits (nouveau, ignoré et pourquoi, expiré), demandes créées, réponses (acceptée, ou la raison du refus), actions (début, code, durée). |

Mettre l'agent à jour : relancer `installer.sh` avec un nouveau commit relu (`dernier` repart de ce commit). L'agent ne se met jamais à jour lui-même : un changement de `deploy/hote/` n'agit qu'après cette réinstallation. C'est le cas du choix de `canal-v1` au lieu du sommet (12 décembre 2026) : **relancer `installer.sh` avec un commit qui le contient**, avant que la CI cesse de reconstruire sur `v1` pour la doc seule (voir « Versions publiées ») ; sinon l'ancien agent proposerait un sommet sans binaire, et `memoire-update --commit` le refuserait (demande échouée, rien d'installé).

**Un seul compte Claude** (depuis le 16 décembre 2026). Un agent installé avant cette date sert encore le changement de compte de l'atelier, retiré : le réinstaller avec `installer.sh` et un commit qui contient ce retrait (même commande que ci-dessus). D'ici là, il ne trouve plus rien à lire et ne fait rien.

**Validation des mises à jour sur l'iPhone, la page** (`deploy/valider/`, étape 5 de la livraison). Une page web sans dépendance (`index.html`, `valider.js`, `valider.css`), servie à `https://valider.dashu.dev` par GitHub Pages **depuis un dépôt à part**, `moreauremi/dashu-valider`, que seul Rémi écrit : ni dashu ni l'atelier ne peuvent changer ce qu'elle affiche. Elle lit la demande chez dashu (`https://app.dashu.dev/validation/<id>`), calcule elle-même le SHA-256 des octets reçus (c'est le challenge de la passkey), affiche l'encadré (commit, titre, empreinte, actions, `deploy/` avec `creer.sh` en rouge, lien vers le diff) et n'active **Oui** qu'après l'avoir affiché ; Oui demande Face ID, Non n'envoie qu'un refus. Une demande du portfolio (depuis le 14 décembre 2026) s'affiche « Portfolio : publier <commit> ? », avec ses commits depuis `main`, sans CI, sans `deploy/` ni lien vers GitHub ; la page refuse l'action `portfolio` mêlée à une mise à jour. Elle refuse de s'afficher dans un cadre, et refuse une demande mal formée ou qui contient un caractère invisible. Son pied de page montre l'**empreinte de la page** (SHA-256 des trois fichiers, 16 caractères en 4 groupes) : un repère contre une publication oubliée, pas une preuve (une page piégée peut afficher la bonne). Le seul contrôle qui fait foi est `verifier.sh`. Les adresses (`app.dashu.dev`, `valider.dashu.dev`, le dépôt) sont des constantes en tête de `valider.js` et de l'agent de l'hôte ; une autre installation les change.

Les deux scripts sont en **bash** : sous Windows, les lancer dans **Git Bash** (pas dans PowerShell 5.1, ni dans le `bash` de WSL, qui ne voit pas les mêmes dossiers) ; le Mac convient aussi. Les commandes `git` ordinaires peuvent se lancer dans PowerShell, une par ligne (pas de `&&` en PowerShell 5.1).

Mise en place, une fois :

1. Sur GitHub, créer le dépôt public `moreauremi/dashu-valider`, sans workflow Actions. Settings › Pages : source « Deploy from a branch », branche `main`, dossier `/ (root)`, « Enforce HTTPS » coché une fois le certificat prêt. Règle de branche sur `main` : ni force-push ni suppression. Ne **jamais** autoriser `v1` dans l'environnement `github-pages` de `moreauremi/dashu`.
2. Chez Cloudflare, un enregistrement DNS `valider` de type CNAME vers `moreauremi.github.io`, **sans le proxy** (nuage gris).
3. Cloner le dépôt à côté de dashu (PowerShell ou Git Bash) : `git clone https://github.com/moreauremi/dashu-valider.git`.

À chaque publication de la page (et la première fois), avec `C` = l'empreinte complète (40 caractères) du commit de dashu **relu** :

1. Dans le clone de dashu, récupérer le commit et relire ce qui change dans la page :
   ```
   git fetch origin
   git diff <ancien commit publié> C -- deploy/valider
   ```
2. **Dans Git Bash**, depuis le clone de dashu, préparer la publication. `publier.sh` prend les trois fichiers de `deploy/valider/` **tels qu'ils sont dans le commit `C`** (pas ceux du dossier de travail), les copie dans le clone de `dashu-valider` avec le fichier `CNAME`, fait un commit local, **n'envoie rien** et affiche l'empreinte de la page. Il refuse un clone sale, une autre branche que `main`, ou le clone de dashu lui-même :
   ```
   bash deploy/valider/publier.sh --commit C ../dashu-valider
   ```
3. Relire le commit local, puis l'envoyer toi-même (PowerShell ou Git Bash) :
   ```
   git -C ../dashu-valider show --stat
   git -C ../dashu-valider push origin main
   ```
4. Attendre une ou deux minutes que GitHub Pages publie, puis, **dans Git Bash**, vérifier. `verifier.sh` télécharge les trois fichiers de `https://valider.dashu.dev/` et les mêmes à `raw.githubusercontent.com/moreauremi/dashu/C/deploy/valider/`, compare les SHA-256 et dit « identique » (code 0) ou liste les écarts (code 1) :
   ```
   bash deploy/valider/verifier.sh --commit C
   ```
5. Sur l'iPhone, ouvrir `https://valider.dashu.dev` : le pied de page doit montrer la même empreinte que `publier.sh` et `verifier.sh`.

**Lancer `verifier.sh` après chaque publication et avant d'enregistrer la passkey** (`dashu-valideur enregistrer`). Pour voir la page sans demande, ouvrir l'adresse sans `#` : elle dit « Ouvre cette page depuis la notification de dashu » et montre son empreinte.

Tests : `bash tests/deploy/valider.sh` (node, git, openssl ; une section à la fois avec `--section`) : la vraie `valider.js` sous node avec un faux DOM et de fausses passkeys, `publier.sh` contre de faux clones, `verifier.sh` contre un faux `curl`.

**Passer un serveur qui compile aux binaires.** Avant, relever les mesures (temps de réponse et mémoire, comme dans STATUS) pour les comparer après :

```bash
for i in $(seq 20); do curl -s -o /dev/null -w '%{time_total}\n' http://127.0.0.1:3000/login; done; systemctl show dashu -p MemoryCurrent
```

```bash
echo binaire > /etc/dashu/source && dashu-update
```

La première fois, sur une installation d'avant le 24 novembre 2026, le binaire téléchargé remplace celui compilé sur place (même retour arrière s'il ne répond pas). Revenir en arrière : `echo sources > /etc/dashu/source && dashu-update`. Une fois validé, Rust et le code ne servent plus : `rm -rf /opt/rust /opt/dashu/src`.

### 6. Supervision et accès d'un assistant

- `https://app.survol.dev/health` répond `ok` sans authentification : [Uptime Kuma](https://github.com/louislam/uptime-kuma) l'interroge et prévient si dashu ne répond plus (voir ci-dessous).
- Logs : `journalctl -u dashu -f`. Ajouter `LOG_FORMAT=json` dans `/etc/dashu/dashu.env` pour un format exploitable par un collecteur.
- Un assistant (Hermès) peut administrer dashu en SSH sans avoir la main sur le conteneur : sa clé est limitée à [`dashu-admin`](../deploy/lxc/dashu-admin) dans `/root/.ssh/authorized_keys` (`restrict,command="/usr/local/sbin/dashu-admin" ssh-ed25519 …`). Six actions existent : `status`, `logs [N]`, `restart`, `update`, `update-status`, `backup`. La restauration n'en fait pas partie.
- Côté Hermès, tout est versionné dans [`deploy/hermes/`](../deploy/hermes) : la commande `dashu` (Python, sans dépendance) qui appelle l'API avec l'adresse et le jeton rangés dans `~/.config/dashu/`, et le skill qui dit à Hermès quand et comment s'en servir. [`install.sh`](../deploy/hermes/install.sh) installe ou met à jour les deux, et met en place l'accès d'admin s'il manque. Sans danger à relancer, il se lance en root sur l'hôte Proxmox après un `dashu-update` (remplacer `<n>` par le numéro du conteneur dashu) :

```bash
bash <(pct exec <n> -- cat /opt/dashu/share/deploy/hermes/install.sh)
```

(Sur un serveur qui compile encore dashu lui-même : `/opt/dashu/src/deploy/hermes/install.sh`.)

**Uptime Kuma.** Un outil de supervision (monitoring) : il interroge une adresse à intervalle régulier et envoie une alerte quand elle ne répond plus. Il tourne à part de dashu, dans son propre conteneur : si dashu ou son conteneur tombe, la supervision reste debout. Sur l'hôte Proxmox, un petit conteneur Debian 13 (le numéro 121 et l'adresse sont des exemples) :

```bash
pct create 121 local:vztmpl/debian-13-standard_<version>_amd64.tar.zst --hostname kuma --cores 1 --memory 512 --swap 512 --rootfs local-lvm:4 --net0 name=eth0,bridge=vmbr0,ip=dhcp --unprivileged 1 --onboot 1 && pct start 121
```

Puis dans ce conteneur (`pct enter 121`), l'installation sans Docker décrite par Uptime Kuma (Node.js de Debian, version 20 ou plus) :

```bash
apt-get update && apt-get -y install git nodejs npm
```

```bash
git clone https://github.com/louislam/uptime-kuma.git /opt/uptime-kuma && cd /opt/uptime-kuma && npm run setup
```

Le service, pour qu'il redémarre avec le conteneur (`/etc/systemd/system/uptime-kuma.service`) :

```ini
[Unit]
Description=Uptime Kuma
After=network-online.target

[Service]
WorkingDirectory=/opt/uptime-kuma
ExecStart=/usr/bin/node server/server.js
Restart=on-failure
StateDirectory=uptime-kuma
Environment=DATA_DIR=/var/lib/uptime-kuma

[Install]
WantedBy=multi-user.target
```

```bash
systemctl daemon-reload && systemctl enable --now uptime-kuma
```

L'interface répond sur le port 3001 du conteneur (réseau local, ou Tailscale si on l'y installe ; ne pas la publier sur Internet). On y crée le compte administrateur, puis deux sondes HTTP, toutes les minutes :

- `https://app.survol.dev/health` : le chemin complet (Cloudflare, tunnel, dashu) ;
- si le conteneur d'Uptime Kuma est aussi sur Tailscale (mêmes réglages `/dev/net/tun` que dashu, puis `tailscale up`) : `https://dashu.<tailnet>.ts.net/health`, qui ne passe pas par Cloudflare. dashu n'écoute que sur lui-même (127.0.0.1) : le réseau local ne le joint pas directement.

Pour être prévenu, ajouter une notification (e-mail, Telegram, ntfy…) dans les réglages d'Uptime Kuma. Deux sondes en panne ensemble : dashu est tombé ; seule celle de Cloudflare : c'est le tunnel ou Cloudflare.

### 7. Fichiers (v2)

Le contenu des fichiers va dans `FILES_DIR`, sur le second disque (`/srv/dashu/fichiers`) ; la base n'en garde que le nom, la taille, le type et l'empreinte SHA-256. Sur le disque, un fichier porte une clé aléatoire, jamais le nom choisi par l'utilisateur : un nom piégé comme `../../etc/passwd` ne peut désigner aucun autre fichier.

- **Envoi, par morceaux** : l'offre gratuite de Cloudflare refuse toute requête de plus de 100 Mo. `frontend/js/files.js` découpe donc chaque fichier en morceaux de 50 Mo (deux gros fichiers ou quatre de 16 Mo au plus à la fois, une barre de progression par fichier) :
  1. `POST /files/uploads?name=…&size=…` ouvre l'envoi ; une taille au-delà de `MAX_UPLOAD_MB` est refusée tout de suite ;
  2. chaque morceau part dans un `PUT /files/uploads/{id}?offset=…`, et dashu l'ajoute au fichier partiel `FILES_DIR/.envois/<id>.part`, au fil de l'eau, en comptant les octets ;
  3. au dernier morceau, le fichier rejoint la liste.

  La mémoire de dashu ne dépend donc pas de la taille du fichier. Un morceau raté est renvoyé (trois essais). Si dashu attend un autre morceau, il répond 409 avec l'en-tête `x-upload-received`, et le navigateur reprend de là. Un envoi en cours survit à un redémarrage de dashu ; abandonné, il est effacé au bout de 24 heures.
- **Téléchargement** : toujours en pièce jointe (`Content-Disposition: attachment`), avec `Content-Security-Policy: sandbox` et `nosniff` : un fichier HTML ou SVG piégé ne s'exécute jamais dans la page de dashu.
- **Vignettes** : à l'arrivée d'une photo (HEIC comprise), d'une vidéo ou d'un PDF, le service de conversion (voir [Compression](#8-compression-et-conversions-v2)) fabrique une vignette de 256 px, rangée à côté du fichier (`<clé>.thumb.jpg`), et un grand aperçu pour une photo HEIC, la première page d'un PDF ou l'image d'une vidéo avant lecture (`<clé>.preview.jpg`). Les fichiers arrivés avant, ou pendant que le service était arrêté, sont rattrapés au démarrage de dashu. Sans vignette, la liste montre l'icône du type.
- **Aperçu** (`/files/{id}`, en cliquant sur le nom) : la photo en grand, la vidéo ou le son avec un lecteur, le PDF en entier, le texte d'un fichier texte (le Markdown mis en forme et nettoyé comme une note). Seuls les types sans code (images bitmap, vidéos, sons) sont servis tels quels au navigateur (`/files/{id}/raw`), avec les demandes partielles (`Range`) qui permettent à Safari de lire une vidéo et d'avancer dedans. Un HTML ou un SVG s'affiche comme du texte, jamais comme une page.
- **Lecteur de PDF** : toutes les pages l'une sous l'autre, dessinées dans la page par pdf.js, la bibliothèque de Mozilla (celle du lecteur de Firefox), avec une barre qui reste visible : numéro de la page, zoom (de 50 à 400 %, et « ajuster à la largeur », le zoom d'ouverture). Le texte se sélectionne et se copie. Le PDF n'est pas affiché par le navigateur lui-même : `/files/{id}/raw` l'envoie comme une simple donnée (`application/octet-stream`, `attachment`, CSP `sandbox`), que pdf.js lit dans un worker (un fil d'exécution à part). pdf.js ne lance pas le JavaScript d'un PDF ni ses formulaires XFA, et la CSP de dashu lui interdit `eval` et WebAssembly. Seules les pages proches de l'écran sont dessinées, pour qu'un long PDF tienne dans la mémoire d'un iPhone. Le tout (environ 1,8 Mo, 0,5 Mo compressé) n'est chargé qu'à l'ouverture d'un PDF, puis gardé en cache. Le service de conversion n'y est pour rien : la première page en image (le grand aperçu ci-dessus) n'est plus montrée que le temps que le lecteur se charge. Limites connues : les liens d'un PDF ne sont pas cliquables, et un PDF chinois, japonais ou coréen sans ses polices peut mal s'afficher (les tables de caractères de pdf.js ne sont pas embarquées).

**Quota de stockage.** Chaque compte a un plafond : 2 Gio par défaut (`FILES_QUOTA`) ; la migration 0059 y a ramené les comptes qui avaient 30 Gio ou aucun plafond à eux (un plafond choisi à la main reste). Pour monter un compte à 5 ou 10 Go en attendant les abonnements : `dashu-quota set <email> 5G`. Il compte tous ses fichiers, tous espaces confondus : envoyés, collés dans une note, résultats de conversion rangés, et ceux de la corbeille jusqu'à leur suppression définitive. La jauge ne compte pas les fichiers de Temporaire (page Convertir) tant qu'ils ne sont pas gardés, ni les sauvegardes, ni les liens de partage ; mais tout nouvel envoi, téléchargement ou conversion doit tenir avec Temporaire et la taille annoncée des envois encore ouverts, pour que le disque ne se remplisse pas au-delà du plafond. L'usage est la somme des tailles en base : le disque n'est jamais parcouru. Un envoi trop gros pour la place restante est refusé à l'ouverture (413, « Espace plein : … ») ; les octets sont aussi comptés pendant la réception, et le quota revérifié dans la transaction qui enregistre le fichier, pour que deux envois en parallèle ne dépassent pas le plafond. La page Fichiers montre une jauge (« 12,4 Go / 30 Go »), rouge à partir de 90 %.

Le plafond d'un compte ne se change **que sur le serveur**, en root dans le conteneur, par [`dashu-quota`](../deploy/lxc/dashu-quota) : il lance `dashu quota` sous l'utilisateur dashu, avec sa configuration. Ni le site, ni l'API, ni Hermès ne peuvent le changer.

```bash
dashu-quota list
```

```bash
dashu-quota set toi@example.com 50G
```

- `list` : usage, plafond et pourcentage de chaque compte ; puis le total des plafonds, les fichiers stockés et la place libre du disque des fichiers, avec un avertissement (sans rien bloquer) si les plafonds dépassent la place réelle (stocké + libre). Avec le volume de 45 Go du serveur, la place se compte en comptes à 2 Gio, pas à 30.
- `show <email>` : usage, plafond et dix derniers changements.
- `set <email> <taille>` : `50G`, `500M`, `1,5T` (unités binaires ; l'unité est obligatoire). Affiche l'ancien et le nouveau plafond. Un plafond baissé sous l'usage ne supprime rien : seuls les nouveaux envois sont refusés.
- `reset <email>` : retour à la valeur par défaut.

Chaque changement est journalisé dans la table `quota_changes` (date, compte, avant, après). Hors du conteneur (installation locale), la commande est `cargo run -- quota list`, qui lit `.env`.

`install.sh` crée le dossier et renseigne `FILES_DIR` quand `/srv/dashu` est monté. Sur un serveur déjà installé, en root dans le conteneur :

```bash
install -d -o dashu -g dashu -m 750 /srv/dashu/fichiers
```

```bash
echo 'FILES_DIR=/srv/dashu/fichiers' >> /etc/dashu/dashu.env
```

Le service n'écrit que dans les dossiers listés par `ReadWritePaths` ([`hardening.conf`](../deploy/lxc/hardening.conf)). `dashu-update` ne réinstalle pas ce fichier : après la mise à jour, le recopier depuis le code récupéré, recharger systemd et redémarrer dashu :

```bash
install -m 644 /opt/dashu/src/deploy/lxc/hardening.conf /etc/systemd/system/dashu.service.d/ && systemctl daemon-reload && systemctl restart dashu
```

### 8. Compression et conversions (v2)

Le menu « Convertir » d'un fichier (sur sa ligne, sur son aperçu, ou `/convert` dans la barre de commandes) ne propose que ce que son type permet. Chaque sortie est une copie, dans le même espace ; l'original est gardé, sauf si on choisit ensuite « Remplacer l'original » (la copie prend alors son nom).

| Fichier | Conversions |
| --- | --- |
| Photo JPEG, PNG, WebP, GIF, HEIC | Compresser (ci-dessous), en JPEG, en PNG, en WebP (sans perte), dans sa définition d'origine |
| Vidéo | Compresser, en MP4 (H.264 et AAC, définition d'origine, HDR ramené en SDR), le son en MP3 |
| Son | En MP3 |
| PDF | Compresser, extraire des pages (« 2-4 ») |
| Markdown, texte | En PDF (pandoc, moteur Typst), en page web HTML (autonome, servie en téléchargement comme tout HTML), en Word (DOCX) |

Les documents passent par pandoc, en bac à sable (`--sandbox` : il ne lit que le fichier donné), dans le même service isolé que le reste, ses fichiers de travail dans le dossier de la tâche. Le PDF a sa propre mise en page, façon Notion ([`src/tools/pdf/gabarit.typst`](../src/tools/pdf/gabarit.typst)) : A4, police Inter (paquet `fonts-inter` ; à défaut, une police de remplacement), texte aligné à gauche, vraies cases à cocher. Une image du Markdown y devient son texte de remplacement : Typst ne lit que des fichiers présents. La CI garde un PDF d'exemple (artefact `document-pdf`) pour juger la mise en page. Une règle par espace (Réglages > Espaces) peut convertir à l'arrivée : vidéos en MP4, photos HEIC doublées d'un JPEG.

**PDF d'une note.** Le bouton « Télécharger › PDF » de l'éditeur passe par le même service, avec le même gabarit : le titre et la date de modification en tête de la première page. dashu dépose la tâche sans l'inscrire dans la liste des conversions, le service la prend avant les autres (quelqu'un attend), et le PDF part en téléchargement dès qu'il est prêt : rien n'est rangé dans l'espace, le dossier de travail est effacé. Si le service n'a pas pris la tâche au bout de 30 secondes (arrêté, ou occupé par deux conversions), une page le dit ; le Markdown, lui, ne dépend pas du service. Comme pour un fichier `.md`, une image de la note devient son texte de remplacement.

Deux options, passées au gabarit par l'en-tête YAML que dashu écrit en tête de la note :
- **Taille du texte** (`zoom`) : 80, 90, 100, 110, 125 ou 150 %. Le serveur refuse toute autre valeur, et le filtre (`images.lua`) écarte un zoom inconnu, au cas où la note porterait son propre en-tête YAML (pandoc garde le dernier). Titres, code et espacements sont en em : tout suit.
- **Garder les titres avec leur texte** (`garder-titres`) : le filtre passe chaque titre, ou suite de titres, et le bloc qui le suit à la fonction `titre-garde` du gabarit. S'ils tiennent ensemble sur une page, ils forment un bloc insécable, qui part en haut de la page suivante quand il ne tient pas dans ce qui reste. Un bloc plus long qu'une page sera coupé de toute façon : le titre ne part alors que s'il n'a pas la place de trois lignes sous lui. Tout se décide par des mesures, sans lire la position sur la page : avec une lecture de position, Typst ne trouvait pas de mise en page stable au-delà de quelques titres. Typst 0.11, celui du serveur, n'a pas encore les blocs « sticky » (0.12), qui feraient la même chose.

La page **Convertir** (elle n'est plus dans le menu : lien « Convertir un fichier sans le ranger » au bas de Fichiers, sur ordinateur) reçoit un fichier pas encore rangé : il y reste 24 heures, hors des listes, le temps de le convertir, puis de le garder dans un espace ou de le télécharger. Passé ce délai, le nettoyage horaire l'efface.

La compression crée une copie plus légère, « nom (compressé) » :

| Fichier | Résultat | Outil |
| --- | --- | --- |
| Vidéo | MP4 H.264, 1080p au plus (verticale comprise), qualité CRF 23, son AAC 128 kb/s. Une vidéo HDR d'iPhone est ramenée en couleurs standard. | ffmpeg |
| Photo (JPEG, PNG, WebP) | JPEG, 2560 px au plus sur le grand côté, qualité 82, orientation de l'appareil appliquée | crate `image` (Rust) |
| Photo HEIC (iPhone) | Pareil, après décodage | libheif (`heif-dec`), puis `image` |
| PDF | Réglage « ebook » : images à 150 dpi | Ghostscript (`-dSAFER`) |

Si la copie n'est pas plus petite, elle n'est pas gardée et la page le dit.

**Pourquoi un service à part.** Lire un fichier envoyé par quelqu'un d'autre, c'est confier des octets inconnus à un programme complexe. dashu ne le fait donc jamais lui-même. Il dépose une tâche dans `WORK_DIR/jobs/<id>/` (une copie du fichier et `job.json`), et c'est `dashu worker`, lancé par [`dashu-worker.service`](../deploy/lxc/dashu-worker.service), qui fait le travail :

- son propre compte (`dashu-worker`), aucun réseau, 1,5 Go de mémoire au plus, priorité basse ;
- il ne voit que `/srv/dashu/tmp` : ni la base, ni `dashu.env` et ses secrets, ni les fichiers rangés, ni les sauvegardes ;
- deux conversions à la fois au plus, chacune avec sa limite de temps (1 h pour une vidéo, 10 min pour un PDF, 2 min pour une photo HEIC) ;
- après un arrêt brutal, les conversions commencées reprennent de zéro.

dashu relève le travail quatre fois par seconde tant qu'une tâche est en cours (toutes les 2 secondes sinon ; le service de conversion regarde son dossier cinq fois par seconde) : progression, résultat (rangé parmi les fichiers), ou message d'échec. La page suit l'avancement et recharge la liste à la fin. Le dossier de travail est partagé par le groupe `dashu-jobs`, dont dashu fait partie : `jobs/` est en `2770` (ce qui s'y crée prend ce groupe), et chaque tâche y a son dossier en `770`.

`install.sh` installe tout quand `/srv/dashu` est monté. Sur un serveur déjà installé, en root dans le conteneur, après le `dashu-update` qui apporte cette version :

```bash
apt-get install -y ffmpeg ghostscript libheif-examples
```

```bash
groupadd --system dashu-jobs && useradd --system --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin --gid dashu-jobs dashu-worker && usermod -a -G dashu-jobs dashu
```

```bash
install -d -o dashu -g dashu-jobs -m 2770 /srv/dashu/tmp /srv/dashu/tmp/jobs && echo 'WORK_DIR=/srv/dashu/tmp' >> /etc/dashu/dashu.env
```

```bash
cd /opt/dashu/src/deploy/lxc && install -m 644 dashu-worker.service /etc/systemd/system/ && install -m 644 hardening.conf /etc/systemd/system/dashu.service.d/ && systemctl daemon-reload && systemctl enable --now dashu-worker && systemctl restart dashu
```

Vérifier : `systemctl status dashu-worker`, puis `journalctl -u dashu-worker -n 20`. La ligne « service de conversion démarré » dit aussi si le filtre `zscale` (couleurs des vidéos HDR) est présent. `dashu-update` redémarre le service de conversion avec dashu.

**Documents (pandoc et Typst), sur un serveur où le service de conversion tourne déjà.** En root dans le conteneur, après le `dashu-update` qui apporte cette version : pandoc depuis Debian, puis Typst, le moteur PDF de pandoc, en binaire officiel (version fixée, contemporaine du pandoc de Debian 13 ; `install.sh` fait la même chose) :

```bash
apt-get install -y pandoc xz-utils
```

```bash
curl -fsSL https://github.com/typst/typst/releases/download/v0.11.1/typst-x86_64-unknown-linux-musl.tar.xz | tar -xJ -C /tmp && install -m 755 /tmp/typst-x86_64-unknown-linux-musl/typst /usr/local/bin/typst && typst --version
```

Puis le service de conversion à jour (il ne voit plus non plus les sauvegardes des fichiers) :

```bash
install -m 644 /opt/dashu/src/deploy/lxc/dashu-worker.service /etc/systemd/system/ && systemctl daemon-reload && systemctl restart dashu-worker
```

La police des PDF (sans elle, le PDF sort quand même, dans une police de remplacement) :

```bash
apt-get install -y fonts-inter
```

Essai : envoyer un fichier `.md`, « Convertir » > « En PDF ». Si le PDF échoue (`journalctl -u dashu-worker -n 20` montre l'erreur de Typst), c'est sans doute l'écart de version entre pandoc et Typst : essayer une autre version de Typst dans la commande ci-dessus.

### 9. Téléchargeur de liens (v2)

Un lien YouTube, Instagram ou TikTok devient une vidéo MP4 ou un son MP3, depuis le haut de la page Convertir. Les conditions d'utilisation de ces plateformes interdisent le téléchargement. L'outil est donc réservé à un seul compte (`DOWNLOADER_EMAIL`) : pour les autres, il n'existe pas, et il n'est ni dans l'API ni dans le connecteur Claude. Un fichier qui en vient, et toute conversion de ce fichier, ne se partage jamais par lien. `install.sh` ne le propose pas, et la page d'accueil n'en parle pas.

- Seuls les liens `https` vers `youtube.com` (`www.`, `m.`, `music.`), `youtu.be`, `instagram.com` (`www.`) et `tiktok.com` (`www.`, `m.`, `vm.`, `vt.`) sont acceptés. dashu lit l'adresse (l'hôte exact, sans identifiant ni port), la réécrit, et le service la revérifie.
- Le résultat arrive dans Temporaire, avec le titre de la vidéo pour nom : 24 heures pour le garder dans un espace ou le télécharger.
- Une seule vidéo par lien (pas de liste de lecture), pas de direct, la taille maximale des envois, 30 minutes au plus, un téléchargement à la fois et trois en attente au plus. La vidéo est en H.264, en 1080p au plus quand la plateforme le propose.

**Pourquoi un service à part.** yt-dlp va chercher des fichiers sur Internet à partir d'une adresse tapée dans dashu. Mal isolé, il pourrait servir à joindre le homelab. C'est donc `dashu download`, lancé par [`dashu-download.service`](../deploy/lxc/dashu-download.service), qui fait le travail, dans `WORK_DIR/downloads/<id>/` :

- son propre compte (`dashu-download`), 1 Go de mémoire au plus, priorité basse ;
- Internet, mais ni la machine elle-même, ni le réseau de la maison, ni Tailscale (pare-feu, ci-dessous) ;
- ses propres résolveurs DNS (publics, dans `/etc/dashu-telechargeur/resolv.conf`), car celui de la maison est une adresse locale, que ce pare-feu bloque ;
- il ne voit que son dossier : ni la base, ni `dashu.env`, ni les fichiers rangés, ni les conversions.

Ces résolveurs sont posés par l'unité sur `/etc/resolv.conf`. Quand ce fichier du conteneur est remplacé, ce que Tailscale fait toutes les 9 à 10 heures, le service perd les siens et retombe sur celui de Tailscale, que son pare-feu bloque. Il relit donc le fichier entre deux téléchargements : s'il a changé depuis le démarrage, le service s'arrête, et systemd le relance dix secondes plus tard avec ses résolveurs. Une tâche en attente part après la relance. Dans le journal : « DNS du service remplacés ». Devant un téléchargement en échec, lire `journalctl -u dashu-download -n 30` avant d'accuser yt-dlp.

**Le pare-feu, en deux couches.** `IPAddressDeny`, dans l'unité, là où systemd sait le poser (machine virtuelle, machine nue). Dans un conteneur LXC non privilégié, comme celui du serveur, systemd l'ignore : des règles [nftables](../deploy/lxc/dashu-telechargeur.nft) (le pare-feu de Linux) font la même chose pour le seul compte `dashu-download`, dans le réseau propre au conteneur. dashu, Tailscale et le tunnel ne sont pas touchés. `dashu-download-parefeu.service` les charge, et le téléchargeur ne démarre pas sans elles.

Le service vérifie en plus lui-même, au démarrage et avant chaque téléchargement, qu'un envoi (UDP) vers `127.0.0.1`, `192.168.0.1` et `100.100.100.100` est refusé sur-le-champ. Sinon il ne télécharge rien, et la page Convertir le dit. La CI rejoue cette vérification avec et sans `IPAddressDeny`, puis avec les règles nftables, pour leur compte et pour un autre.

YouTube impose désormais à yt-dlp un moteur JavaScript, et Deno est celui qu'il recommande. Les deux viennent de GitHub, en binaires officiels vérifiés par leur empreinte SHA-256 : yt-dlp en dernière version, Deno en version figée dans le script. Chaque semaine, la minuterie `dashu-telechargeur-maj.timer` remet yt-dlp à jour, de la même façon : il casse quand les plateformes changent.

**Activer**, en root dans le conteneur, après le `dashu-update` qui apporte cette version (il faut les fichiers et les conversions : `install.sh`, choix 3) :

```bash
dashu-telechargeur activer toi@example.com
```

Il installe yt-dlp et Deno, le compte et le dossier du service, nftables et ses règles, le service et sa minuterie, vérifie le pare-feu, puis pose `DOWNLOADER_EMAIL` et redémarre dashu (l'ancienne configuration revient si dashu ne repart pas). Pour vérifier ensuite :

```bash
dashu-telechargeur etat
```

La ligne « Pare-feu » doit dire `actif`, et « Règles » `chargées (nftables)`. Si elle dit `sans pare-feu`, ni `IPAddressDeny` ni les règles ne s'appliquent : le téléchargeur refuse alors tout. `journalctl -u dashu-download-parefeu -n 20` dit pourquoi les règles n'ont pas été chargées. Un serveur où l'outil était déjà activé reprend la commande `activer` après la mise à jour qui apporte les règles. `dashu-telechargeur desactiver` arrête le service et retire l'outil.

**Cookie de session.** Instagram et TikTok, et parfois YouTube (« confirm you're not a bot »), demandent d'être connecté. Exporter les cookies du site depuis un navigateur connecté (format Netscape, `cookies.txt`, par une extension), de préférence avec un compte secondaire : ce fichier donne accès au compte. Puis, en root :

```bash
install -m 400 -o dashu-download cookies.txt /etc/dashu-telechargeur/cookies.txt && systemctl restart dashu-download
```

Le service n'en lit qu'une copie, le temps d'un téléchargement ; dashu ne le voit pas et ne l'affiche jamais.

### Variante : Docker

Le dépôt contient aussi un `Dockerfile` (image `scratch` de 7 Mo : le binaire seul) et un `docker-compose.yml` qui lance dashu et `cloudflared` côte à côte. L'image est compilée sans l'option `vecteurs` : pas de recherche vectorielle dans la mémoire (les commandes `dashu memoire modele …` le disent). La CI construit l'image à chaque push et la publie pour x86_64 et ARM (voir [Versions publiées](INSTALLER.md#versions-publiées)). Pour l'essayer sans rien compiler, sur n'importe quelle machine avec Docker :

```bash
docker run -d --name dashu -p 3000:3000 -v dashu:/data ghcr.io/moreauremi/dashu:latest
```

```bash
docker logs dashu
```

Le journal donne l'adresse et le code d'installation : ouvrir `http://localhost:3000/setup` et suivre le [premier lancement](INSTALLER.md#premier-lancement). Le secret de session est créé dans le volume (`/data/secret`) : sauvegarder le volume entier. Avant la première version stable, prendre l'image `:v1`. Les outils de conversion (ffmpeg, pandoc…) ne sont pas dans l'image : Fichiers et Outils restent désactivés.

Pour construire l'image soi-même, dans un conteneur LXC avec Docker (options `nesting=1` et `keyctl=1`) :

```bash
git clone -b v1 https://github.com/moreauremi/dashu.git /opt/dashu && cd /opt/dashu && cp .env.example .env
```

Remplir `.env` (avec `DATABASE_URL=sqlite:///data/dashu.db`, `TUNNEL_TOKEN` et `BACKUP_DIR`). Dans Cloudflare, la route du tunnel vise `http://localhost:3000` (`cloudflared` partage le réseau de dashu ; une ancienne route `http://dashu:3000` est à changer, sinon tous les visiteurs partagent le même compteur de tentatives). Puis :

```bash
docker compose up -d --build
```

```bash
docker compose exec dashu /dashu set-password toi@example.com
```

Le `Dockerfile` compile d'abord les dépendances dans leur propre couche (sources factices, puis `COPY . .` et la vraie compilation) : une reconstruction qui ne touche pas `Cargo.toml`, `Cargo.lock` ni `build.rs` ne les recompile pas. Mise à jour : `git pull && docker compose up -d --build`. Sauvegarde : planifier [`scripts/backup.sh`](../scripts/backup.sh) (`30 3 * * *` dans `crontab -e`) ; il explique aussi la restauration dans le volume.

## Le panneau du homelab

Une page à part de Survol (`deploy/panneau`) : l'état du serveur, des conteneurs et du PC, ce que Claude fait tourner, un bouton pour l'arrêter, des boutons pour redémarrer, sauvegarder et mettre à jour (Face ID), et les commandes utiles.

- **Accès** : Tailscale seulement, un seul compte, et seulement ses téléphones et ordinateurs (pas une machine étiquetée ni un Linux : Claude et les conteneurs n'entrent pas). Un appareil neuf : relancer l'installation.
- **Deux services sur l'hôte Proxmox** : la page (`panneau-web`, aucun droit) et l'agent (`panneau-agent`, root), qui ne connaît que « état », « arrêter un travail de la liste » et les actions signées ci-dessous.
- **Installer ou mettre à jour**, en root sur l'hôte, avec l'empreinte d'un commit relu : `C=<commit>; curl -fsSL "https://raw.githubusercontent.com/moreauremi/dashu/$C/deploy/panneau/installer.sh" | bash -s -- --commit "$C" --pc 192.168.1.76`. Le premier passage affiche la commande à lancer sur le PC ; relancer ensuite la même.
- **Actions avec Face ID** : redémarrer (tout conteneur allumé), sauvegarder et mettre à jour (Survol et la mémoire). L'agent donne un défi pour une action sur un conteneur, valable 3 minutes et une seule fois ; il vérifie la signature, le site et la présence de Face ID, puis lance une commande écrite d'avance, une à la fois. La page ne peut rien lancer seule.
- **Activer Face ID**, une fois : « Activer Face ID » dans la page, puis `/usr/local/lib/panneau/panneau-agent cle` en root sur l'hôte, après avoir comparé l'empreinte. Une seule clé, dans `/etc/panneau/face.json` ; en changer (appareil perdu) : supprimer ce fichier et recommencer.
- **Limite** : sur le PC, l'arrêt tourne sous le même utilisateur que les travaux ; un programme hostile pourrait le saboter. Recours : `incus stop build --force` sur le PC, `pct stop 123` sur l'hôte pour l'atelier.
- **Retirer** : la même commande avec `--retirer` seul (et `installer-pc.sh --retirer` sur le PC).

## Sécurité

- **Mots de passe** hachés en Argon2id, un sel par hachage, 12 caractères minimum. La vérification prend le même temps que le compte existe ou non, et le message d'erreur est le même.
- **Google** : OpenID Connect « authorization code » avec PKCE, vérification du `state`, du `nonce` et de la signature du jeton ; seul un email vérifié par Google est accepté. Google demande toujours quel compte ouvrir.
- **Sessions** stockées côté serveur (SQLite). Cookie signé, `HttpOnly`, `Secure`, `SameSite=Lax`, 30 jours glissants ; l'identifiant de session change à la connexion. Une session effacée le reste : l'enregistrement n'écrit que sur une ligne existante (`db::Sessions`). « Se déconnecter » vide aussi le cache du navigateur (`Clear-Site-Data`).
- **Ordinateur partagé** (case de la page de connexion, décochée d'office ; `src/auth/partage.rs`) : cookie sans durée, et session finie par le serveur 2 heures après le dernier geste (touche, clic, molette). Une page laissée ouverte, un canal en direct ou le service worker ne la prolongent pas. Pas de notifications, réponses en `no-store`, stockage du navigateur vidé à la première page qui n'est plus à ce compte, et connexion suivante à l'Accueil. Restent sur l'ordinateur : l'historique du navigateur, les téléchargements, la session Google ou Microsoft. L'app iPhone et les applications autorisées (OAuth) ont leurs propres jetons : la case n'y change rien.
- **Appareils connectés** (Réglages › Compte) : chaque session connectée est notée (appareil et navigateur d'après le User-Agent, première fois vue, dernière activité ; pas d'adresse IP), au plus toutes les cinq minutes. « Déconnecter » efface la session de cet appareil ; « Déconnecter tous les autres » et un changement de mot de passe augmentent la génération des sessions du compte (`users.session_epoch`, retenue par chaque session à la connexion) : toutes les autres sont refusées, même celles d'avant la mise à jour. On ne voit et ne coupe que ses propres sessions ; le formulaire porte un numéro de ligne, jamais l'identifiant de session.
- **Notifications** (Réglages › Notifications) : rappels des tâches du jour (à l'heure choisie, 8 h par défaut : « 3 tâches aujourd'hui, 1 en retard », seulement s'il y en a une des deux), des événements de dashu (15 min avant par défaut) et des cours iCal (coupés par défaut), des invitations aux espaces (reçue, acceptée) et des compressions, conversions et téléchargements terminés ou en échec (s'ils ont duré plus de 20 secondes), envoyés par les notifications web ; chaque type a son interrupteur. Sur iPhone, seulement dans l'app installée sur l'écran d'accueil (iOS 16.4 et plus) : Réglages › Notifications › « Activer sur cet appareil ». Un service worker (`/sw.js`, servi par dashu) les reçoit et n'ouvre que des pages du site, et la page de validation des mises à jour (`https://valider.dashu.dev`, par `openWindow` seulement). Le message est chiffré pour l'appareil (RFC 8291) et l'envoi signé (VAPID, RFC 8292), avec `ring`, sans dépendance de plus ; les clés VAPID sont créées au premier besoin et rangées en base, la privée chiffrée comme le secret Google (si le secret de session change, de nouvelles clés sont créées et les appareils doivent se réabonner). Seules les adresses `https` des services d'Apple, Google, Mozilla et Microsoft sont acceptées, à l'abonnement et à chaque envoi, et aucune redirection n'est suivie : un abonnement truqué ne peut pas faire viser le réseau de la maison. **Alerte du gardien de quota** (si `MEMOIRE_URL` et `MEMOIRE_TOKEN` sont réglés) : à 95 % puis à 98 % d'une fenêtre de 5 h ou de 7 jours, les appareils du compte administrateur reçoivent « Quota : compte1 à 96 % (5 h) · Finis l'étape en cours, remise à zéro à 19 h 00 », puis « Limite proche : compte1 à 98 % (5 h) » ; un toucher ouvre l'onglet Quota de l'outil Mémoire. Une fois par seuil, compte et fenêtre ; rien si le dernier relevé a plus de 15 minutes. Pas d'interrupteur (retirer l'appareil la coupe). Elle informe seulement. Ni l'API, ni le connecteur, ni Hermès n'envoient de notification ; les réglages des rappels ne sont pas dans l'API.
- **CSRF** : jeton par session exigé sur toute requête qui modifie des données, dans l'en-tête `X-CSRF-Token` (htmx) ou le champ `_csrf` (formulaires classiques).
- **Anti-bruteforce** : sur la page de connexion, 5 essais par minute pour un même compte depuis une même adresse IP, 50 essais d'un coup puis un par seconde pour un compte depuis partout, et 60 essais d'un coup puis 30 par minute pour une adresse IP (une classe entière se connecte derrière la même). « Mot de passe oublié » a les mêmes limites, comptées à part, avec en plus 1 courriel par 10 minutes et 3 par jour et par adresse e-mail. Les formulaires qui redemandent le mot de passe (changement de mot de passe, suppression de compte) : 5 par minute et par adresse IP. Les allers-retours Google et Microsoft et les liens reçus par courriel (inscription, invitation, nouveau mot de passe) n'essaient aucun mot de passe : 100 d'un coup, puis 2 par seconde. En IPv6, un réseau /64 compte pour une adresse. Derrière le tunnel, l'adresse est lue dans `CF-Connecting-IP`, que Cloudflare écrit lui-même, mais seulement si la connexion vient du bouclage (`cloudflared`, `tailscale serve` sur la même machine) ; sinon c'est l'adresse de la connexion, pour qu'un visiteur qui atteint le port directement ne change pas d'adresse à chaque essai. Avec Tailscale Funnel, l'en-tête reste falsifiable.
- **Content-Security-Policy stricte** : ni script ni style en ligne, pas d'`eval`. Même si une balise `<script>` survivait dans une note, le navigateur ne l'exécuterait pas.
- **Notes** : le HTML issu du Markdown passe toujours par ammonia (liste blanche de balises et d'attributs). Titre et texte sont chiffrés au repos (AES-256-GCM, nonce aléatoire, données associées : l'identifiant de la note et le champ ; format `c1:` versionné) avec une clé du serveur à part de la base : voir « Clé des notes », dont ce qui reste lisible.
- **Isolation** : toutes les requêtes SQL filtrent sur les espaces auxquels le compte connecté a accès (les siens et les espaces partagés qu'il a rejoints, vue `space_access`) ; agendas, Temporaire et envois en cours, sur le compte lui-même. Des tests vérifient qu'un second compte ne peut ni lire ni modifier les données du premier hors d'un espace partagé, et qu'un membre retiré perd l'accès à la requête suivante.
- **Google Agenda** : seulement la permission `calendar.events`, demandée à part de la connexion, avec `state` et PKCE. Le jeton de rafraîchissement est chiffré en base (ChaCha20-Poly1305, clé dérivée de `SESSION_SECRET` par HKDF) : une copie de la base ou d'une sauvegarde ne suffit pas à écrire dans l'agenda.
- **Flux iCal** : l'URL Pronote contient un jeton d'accès. Elle n'est jamais réaffichée en entier ni écrite dans les logs. Seules les URL `https` publiques sont acceptées.
- **API** : désactivée tant que `API_TOKEN` est vide. Le jeton (32 caractères minimum) est comparé en temps constant et n'apparaît jamais dans les logs. L'API n'agit que sur le compte `API_USER_EMAIL` et ne peut ni supprimer une note, ni toucher aux réglages, au mot de passe ou aux sources iCal. Débit limité par compte : 600 appels d'un coup, puis 10 par seconde ; au-delà, 429 avec `Retry-After` (secondes).
- **IA de 1Life** : la clé d'Anthropic (`ANTHROPIC_API_KEY`) ne part que dans l'en-tête de la requête ; elle n'apparaît ni dans les pages, ni dans les logs, ni dans un affichage de la configuration. L'IA n'a aucun outil, et sa réponse devient une note ordinaire, nettoyée par ammonia comme les autres. Voir « Confidentialité » dans « IA de 1Life ».
- **Module Portfolio** : le pilote est appelé par le serveur de dashu, jamais par le navigateur (la CSP reste `connect-src 'self'`) ; aucune redirection n'est suivie. Le jeton `dashu` ne part que dans l'en-tête `Authorization` ; il n'apparaît ni dans les pages, ni dans les réponses, ni dans les logs, ni dans un affichage de la configuration (test `le_jeton_n_est_jamais_expose`). Rangé en base, il est chiffré comme le secret Google. Ce que répond le pilote est échappé ; un lien d'actualité n'est rendu que s'il est en `http(s)`.
- **Service** : utilisateur système sans shell, écoute sur `127.0.0.1` seulement, système en lecture seule sauf `/var/lib/dashu`, aucune capacité Linux (`deploy/lxc/hardening.conf`). Configuration lisible par root et le groupe `dashu` seulement.
- **Image Docker** (variante) : image `scratch` (le binaire seul), utilisateur sans privilège, système de fichiers en lecture seule, aucune capacité Linux, aucun port publié.
