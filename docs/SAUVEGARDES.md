# Sauvegardes

[Retour au README](../README.md)

## Sauvegardes et restauration

### Jour de panne (à lire en premier)

Rejoué le 25 décembre 2026 avec le vrai binaire et les vrais scripts, sur une instance jetable et des données inventées (compte, notes chiffrées, tâches, fichiers, tableau) : sauvegarde, modifications, restauration sur place, restauration dans une machine neuve, clé absente ou fausse, mise à jour et retour en arrière. **Pas rejoué** : Proxmox (`pct`), restic et Scaleway pour de vrai, Tailscale, Cloudflare, les propriétaires des fichiers dans le conteneur.

| Ce qui arrive | Quoi faire |
| --- | --- |
| Une note, un fichier ou un espace supprimé par erreur | La corbeille (30 jours par défaut), pas la sauvegarde. |
| Un mauvais changement, serveur vivant | **A.** |
| Une mise à jour qui marche mal | **B.** |
| Le serveur est perdu (disque, incendie, vol) | **C.** |

**À avoir hors du serveur, avant d'en avoir besoin** :

1. La fiche « Survol, sauvegarde hors site » : le mot de passe du dépôt, le nom du seau, la clé d'accès, la clé secrète. Sans le mot de passe, la sauvegarde est illisible, pour tout le monde.
2. La fiche « Survol, clé des notes » : 64 caractères hexadécimaux, en minuscules, sans espace. Sans elle, les notes restent chiffrées : `dashu-restore` s'arrête et dashu refuse de démarrer.
3. L'empreinte (40 caractères) d'un commit de Survol déjà relu : la commande d'installation de la sauvegarde hors site en a besoin, et elle n'est dans aucune des deux fiches. À noter dans la fiche 1 après chaque mise à jour validée. À défaut, `git ls-remote https://github.com/moreauremi/dashu refs/tags/canal-v1` donne le dernier binaire publié : à relire avant de s'en servir.
4. De quoi ouvrir les comptes Scaleway, Cloudflare et Tailscale, et le support d'installation de Proxmox.

**A. Restaurer sur place** (console du conteneur dashu, en root ; durée : quelques secondes avec une base de 150 Mio) :

1. `dashu-restore` liste les sauvegardes, la plus récente en premier.
2. `dashu-restore dashu-AAAA-MM-JJ_HHMMSS.db` (le nom choisi). Le script met la base actuelle de côté, arrête dashu, remplace la base, redémarre et le dit.
3. Vérifier : se connecter, ouvrir une note et un fichier. Si ce n'est pas bon : `dashu-restore avant-restauration-….db` (le nom est affiché à la fin) remet l'état d'avant.
4. Refaire les suppressions de comptes faites depuis la sauvegarde (elles reviennent avec elle). Les iPhone connectés à l'app se reconnectent.

**B. Revenir à la version précédente** (console du conteneur dashu, en root). Si `dashu-update` a dit « La nouvelle version ne démarre pas : retour à la précédente », tout est déjà remis : rien à faire. Après une mise à jour qui a démarré mais qui est mauvaise :

1. L'ancien programme **d'abord**, puis la base d'avant la mise à jour :

```bash
install -m 755 /usr/local/bin/dashu.prev /usr/local/bin/dashu
```

```bash
dashu-restore "$(ls /var/backups/dashu | grep '^avant-maj-' | tail -1)"
```

2. Vérifier : `dashu version`, se connecter. **Tout ce qui a été écrit depuis la mise à jour est perdu** (la base revient à celle d'avant). L'ancien programme seul ne démarre pas : une migration déjà appliquée (la 0091, les liens d'agenda chiffrés, ou la 0051, les notes chiffrées) lui est inconnue (« migration 91 was previously applied but is missing »). Dans l'autre ordre, la nouvelle version remonte la base.
3. `dashu.prev` n'est que la version d'avant la **dernière** mise à jour : un seul pas en arrière. Ne pas relancer `dashu-update`, ni dire Oui à une mise à jour sur l'iPhone, avant d'avoir un correctif : elle remettrait la version qu'on vient de quitter.

**C. Machine neuve** (durée : surtout le téléchargement de la sauvegarde hors site, au débit de la maison ; les étapes 3 et 4 ne prennent que quelques secondes à quelques minutes, 3 secondes mesurées pour 150 Mio de base et 2 Gio de fichiers sur un SSD du PC) :

1. Proxmox, puis la commande de l'étape 10 de « Sauvegarde hors site » (elle a besoin de l'empreinte du point 3 et des deux fiches).
2. `dashu-horsite restaurer /root/survol` (le dossier reçoit la base, les fichiers et la configuration **en clair** : l'effacer à la fin).
3. Recréer le conteneur et installer dashu en répondant **oui à la question sur les fichiers** (sans elle, la restauration des fichiers s'arrête et le dit).
4. Copier la sauvegarde dans le conteneur, remettre la clé, restaurer : les commandes sont dans « Sauvegarde hors site › Restaurer › Sur une machine neuve », étapes 3 et 4. La clé, une seule ligne, sans espace.
5. Vérifier comme en A, reconnecter Tailscale, relancer la commande de l'étape 10, effacer `/root/survol`.

**Si la clé des notes manque ou est fausse** : `dashu-restore` s'arrête avant de toucher à la base en service (« Aucune clé des notes … n'ouvre cette base »), dashu continue de tourner. Une copie de la clé mal collée (espace, fin de ligne Windows, majuscules) est nommée (« Copie ignorée : … ») : la refaire. Une base copiée à la main sans la bonne clé : dashu refuse de démarrer et ne crée jamais une autre clé.

**Export par compte.** Chacun télécharge ses propres données dans Réglages › Données (une archive ZIP écrite au fil de l'eau, sans compression, ZIP64 au-delà de 4 Go ; un export à la fois par compte ; un fichier absent du disque est noté dans `erreurs.txt`). Ce n'est pas une sauvegarde du serveur : la base et les fichiers se sauvegardent chaque nuit (ci-dessous).

**Corbeille.** Avant la sauvegarde, il y a la corbeille : supprimer une note, un fichier, un dossier (avec son contenu) ou un espace le met de côté (30 jours par défaut ; 7 ou 90 dans Réglages › Données) au lieu de l'effacer. Il disparaît de partout (listes, recherche, barre de commandes, Perso, widgets, API), ses liens de partage sont révoqués, et le dossier **Corbeille**, à la racine de l'onglet Fichiers (dans un espace, ce qui en vient ; depuis Perso, tout ; Réglages y mène aussi), dit d'où il vient, qui l'a supprimé, quand et par où (le site, ou le nom du jeton). **Restaurer** le remet à sa place, ou à la racine de son espace si son dossier n'existe plus ; **Supprimer définitivement** et **Vider la corbeille** ne se font que sur le site, avec confirmation ; « Vider » n'efface que ce qu'on a supprimé soi-même. Au bout de cette durée, dashu efface tout seul, fichiers du disque compris (vérifié toutes les heures). La corbeille d'un espace suit la durée de son propriétaire, y compris pour ce qu'un membre y supprime. Dans un espace partagé, la corbeille est commune à ses membres ; un espace supprimé ne se restaure que par son propriétaire, sans ses membres (ils sont retirés à la suppression, comme avant). Les tâches, les événements et les fichiers de Temporaire ne passent pas par la corbeille. Ce qui est dans la corbeille compte toujours dans la place occupée sur le disque.

Chaque nuit à 3 h 30 (heure du conteneur, UTC par défaut : 4 h 30 ou 5 h 30 à Paris), `dashu-backup.timer` lance [`dashu-backup`](../deploy/lxc/dashu-backup) : copie à chaud de la base (commande SQLite `VACUUM INTO`, par `dashu backup`), sans arrêter le service. La copie est **rouverte et vérifiée** (`PRAGMA integrity_check`) avant d'être gardée. Les copies vont dans `/var/backups/dashu` :

| Fichier | Fait par | Gardé |
| --- | --- | --- |
| `dashu-AAAA-MM-JJ_HHMMSS.db` | la sauvegarde de la nuit, ou `dashu-admin backup` | 14 jours |
| `avant-maj-*.db` | `dashu-update`, juste avant de remplacer le binaire | 30 jours |
| `avant-restauration-*.db` | `dashu-restore`, juste avant de remplacer la base | 30 jours |

Sauvegarder tout de suite : `systemctl start dashu-backup`.

**Les fichiers envoyés** (v2) sont copiés juste après la base, avec le même horodatage, par [`dashu-backup-files`](../deploy/lxc/dashu-backup-files) : un instantané `fichiers-AAAA-MM-JJ_HHMMSS` dans `/var/backups/dashu-fichiers`, un volume du **premier** disque (`mp2`, voir « Le conteneur »), alors que les fichiers sont sur le second. Chaque instantané est un dossier complet mais incrémental : un fichier déjà sauvegardé la veille n'est pas recopié, il est relié au précédent (lien dur, `rsync --link-dest`). Un fichier ne change jamais sous sa clé : chaque nuit ne copie donc que les nouveaux. Les instantanés de plus de 14 jours sont effacés. Les envois en cours (`.envois`) ne sont pas copiés.

Il faut `rsync` (installé par `install.sh` ; sur un serveur déjà en place : `apt-get install rsync`) et le volume monté : sans lui, la sauvegarde des fichiers est sautée avec un message, pour ne pas remplir le disque système du conteneur. `dashu-admin status` affiche la dernière sauvegarde des fichiers.

**Restaurer.** [`dashu-restore`](../deploy/lxc/dashu-restore) sans argument liste les sauvegardes, la plus récente en premier :

```bash
dashu-restore
```

```bash
dashu-restore dashu-2026-11-12_033000.db
```

Une sauvegarde de la nuit marquée « + fichiers » a son instantané : après la base, les fichiers envoyés absents reviennent avec elle (rien n'est remplacé ni effacé : un fichier arrivé depuis reste sur le disque, la base restaurée ne le connaît simplement plus).

Le script vérifie que le fichier est une base dashu saine (sinon il ne touche à rien), met la base actuelle de côté dans `avant-restauration-*.db`, arrête dashu, remplace la base, redémarre et vérifie que `/health` répond. Si dashu ne démarre pas avec la sauvegarde, la base d'avant est remise en place automatiquement. Une restauration se défait donc en restaurant le fichier `avant-restauration-*.db` qu'elle indique. Les sessions étant dans la base, revenir à la veille peut déconnecter les appareils connectés depuis. **Un compte supprimé depuis la sauvegarde revient avec elle** (le script le rappelle) : refaire sa suppression (Réglages › Instance › Comptes) juste après.

Une sauvegarde n'est fiable que si on a déjà réussi à la restaurer. L'exercice, sans rien perdre :

1. `systemctl start dashu-backup` (le service que lance la minuterie chaque nuit), puis créer une note « test restauration » dans dashu.
2. `dashu-restore dashu-….db` avec la sauvegarde qui vient d'être faite : la note doit avoir disparu.
3. `dashu-restore avant-restauration-….db` avec le fichier indiqué à la fin de l'étape 2 : la note doit être revenue.

Le même exercice avec un fichier : `systemctl start dashu-backup`, supprimer un fichier dans dashu, puis `dashu-restore dashu-….db` avec la sauvegarde qui vient d'être faite. Le fichier doit revenir dans la liste, et s'ouvrir (« 1 fichier(s) remis en place »). Puis `dashu-restore avant-restauration-….db` pour revenir à l'état d'avant : le fichier y est supprimé, mais son contenu reste sur le disque.

> `/var/backups/dashu` est un volume du second disque (`mp1`, voir « Le conteneur ») : une panne du disque de la base n'emporte pas ses sauvegardes. Sans second disque, les sauvegardes restent sur le disque du conteneur : elles protègent alors d'une erreur ou d'une mise à jour ratée, pas d'une panne du disque.

### Clé des notes

Les notes sont **chiffrées au repos avec une clé du serveur** (titre et texte, corbeille comprise ; AES-256-GCM, `src/notes/cle.rs`). La clé est le fichier `/var/lib/dashu/cle-notes` (64 caractères hexadécimaux, lisible par l'utilisateur `dashu` seul), **à côté de la base, sur le même disque** : elle n'est jamais dans la base ni dans ses sauvegardes, mais une copie du disque du conteneur emporte les deux. dashu la crée au premier démarrage, seulement s'il n'existe encore rien de chiffré ; au démarrage qui suit la mise à jour qui l'apporte, il chiffre les notes existantes par lots (une coupure ne perd rien : le démarrage suivant reprend), compacte l'index de recherche, puis `VACUUM` pour que l'ancien clair ne reste pas dans les pages libres de la base (`secure_delete` met ensuite à zéro tout ce qui est réécrit ou effacé).

**La même clé protège les tableaux et le lien iCal de chaque agenda** (`src/calendar/liens.rs`, migration 0091) : `calendar_sources.ical_url` est chiffré et lié au numéro de l'agenda ; `ical_empreinte`, une empreinte à clé (HMAC), sert seule à comparer deux liens. Les liens d'avant sont chiffrés au démarrage, en une transaction, puis le même `VACUUM` ; coupé entre les deux, il est refait au démarrage suivant (table `clair_a_effacer`, trois essais au plus). Un lien qui ne s'ouvre pas met son seul agenda en échec, avec ses dates gardées : le retirer, puis coller le lien à nouveau. S'il est la seule chose chiffrée de la base, rien ne le distingue d'une mauvaise clé : dashu refuse de démarrer.

**Perdre la clé, c'est perdre les notes, les tableaux et les liens des agendas** : celles de la base et de toutes les sauvegardes faites depuis. [`dashu-cle-notes sauver`](../deploy/lxc/dashu-cle-notes) la copie dans `/var/backups/dashu-cle` (dossier de root, `700`) : à l'installation, après chaque mise à jour (et avant l'instantané), et chaque nuit avant la base (`dashu-backup`). Une copie différente n'est jamais remplacée : une autre clé est gardée à côté, datée (`cle-notes-AAAA-MM-JJ_HHMMSS`). Seul un fichier ordinaire de 64 caractères hexadécimaux est copié (jamais un lien symbolique, ni à la source ni à la destination).

> `/var/backups/dashu-cle` est sur le disque du conteneur, comme la base : la copie protège d'une erreur (clé effacée), **pas d'une panne de ce disque**. Pour la mettre sur le second disque, comme les sauvegardes de la base (sur l'hôte Proxmox, conteneur 101) : `pct set 101 -mp3 ssd2:1,mp=/var/backups/dashu-cle`, puis `pct reboot 101`. Le conteneur est non privilégié : le nouveau volume appartient au root de l'hôte (vu `nobody` dedans) et la copie y échoue. Le donner au root du conteneur, puis copier : `pid=$(lxc-info -n 101 -p -H) && chown 100000:100000 /proc/$pid/root/var/backups/dashu-cle && chmod 700 /proc/$pid/root/var/backups/dashu-cle && pct exec 101 -- bash -lc 'dashu-cle-notes sauver'` (fait le 17 déc. 2026). Dans tous les cas, **garder une copie hors du serveur** (gestionnaire de mots de passe) : `cat /var/lib/dashu/cle-notes`, en root, dans la console du conteneur.

Sans clé alors que la base a des notes, des tableaux ou des liens d'agenda chiffrés, dashu **refuse de démarrer** (« clé des notes absente ») au lieu d'en créer une autre ; avec une clé qui ne les ouvre pas, de même (« n'ouvre pas les notes chiffrées ni les liens d'agenda »).

**Restaurer** (`dashu-restore`, ou après un conteneur refait) : avant de toucher à la base, `dashu-restore` lance `dashu-cle-notes pour <sauvegarde>`, qui garde la clé en place si elle ouvre les notes de la sauvegarde (`dashu cle-notes verifier`, lecture seule), sinon remet la copie la plus récente qui les ouvre (la clé en place est d'abord copiée à côté). Si aucune ne les ouvre, rien n'est touché et la restauration s'arrête. Il faut alors remettre la clé gardée hors du serveur, en root, en saisie masquée (rien ne reste à l'écran ni dans l'historique) : `read -rs CLE && printf '%s\n' "$CLE" | install -o dashu -g dashu -m 600 /dev/stdin /var/lib/dashu/cle-notes; unset CLE`, coller la clé quand le curseur attend, Entrée ; puis relancer `dashu-restore`. Si dashu ne répond pas avec la sauvegarde, la base d'avant revient avec sa clé. Si la clé en place est abîmée (pas 64 caractères hexadécimaux), `dashu-cle-notes` s'arrête sans y toucher : la mettre de côté à la main (`mv /var/lib/dashu/cle-notes /root/cle-notes-abimee`), puis relancer `dashu-restore`.

Ce qui reste lisible sans la clé, à dire franchement :
- **l'index de recherche** (`notes_fts`, FTS5 sans contenu, `detail=column`) garde les mots de chaque note, sans leur position : **avec une copie de la base, on peut voir quels mots contient une note** (qu'elle contient « vlan » et « routeur »), sans pouvoir relire ses phrases dans l'ordre. Les mots d'une note modifiée ou supprimée peuvent rester dans l'index jusqu'à la fusion de ses segments ; dashu le compacte après le chiffrement, la purge de la corbeille et la suppression d'un compte ;
- les étiquettes, les noms des dossiers, des fichiers et des espaces, les modèles de notes, les tâches, les dates, le nombre et la taille des notes ; les infos clients et les points non repris de 1Life ; les fichiers envoyés (images collées comprises) ;
- l'empreinte des liens d'agenda : elle ne donne pas le lien, mais montre que deux agendas ont le même ;
- **les sauvegardes faites avant le chiffrement** gardent les notes (avant 0051) et les liens d'agenda (avant 0091) en clair jusqu'à leur purge (14 jours, 30 pour `avant-maj-*` et `avant-restauration-*`) ;
- le chiffrement protège d'une copie de la base ou de ses sauvegardes seules (export, envoi hors site, erreur de manipulation), pas de qui a le disque du conteneur, ni de l'administrateur : **l'administrateur peut techniquement accéder aux notes** ; il s'engage à ne le faire que pour le support demandé ou une obligation légale.

Retour à une version d'avant le chiffrement : l'ancien programme refuse de démarrer sur une base qui a une migration qu'il ne connaît pas (0051 pour les notes, 0091 pour les liens d'agenda). La marche à suivre est « Jour de panne », B. `dashu-update` qui échoue remet l'instantané d'avant la mise à jour avec l'ancien binaire : rien n'est perdu.

### Sauvegarde hors site

Les sauvegardes ci-dessus sont dans la même machine que Survol : un incendie, un vol ou une surtension emporte tout. [`dashu-horsite`](../deploy/hote/dashu-horsite) en envoie chaque nuit une copie **chiffrée avant l'envoi** (restic) chez Scaleway, à Paris. Il tourne sur l'**hôte Proxmox**, pas dans le conteneur : dashu, exposé sur Internet, n'a ni la clé du stockage ni le mot de passe. `dashu-update` n'y touche jamais.

| Quoi | Quand |
| --- | --- |
| Envoi de la dernière copie de la nuit (base, secret de session, `dashu.env`, `tunnel.env`, réglages du conteneur, fichiers envoyés), 2 Mio/s au plus, un seul passage à la fois | chaque nuit, 5 h UTC |
| Rétention en jours réels : une par jour pendant 14 jours, une par semaine jusqu'à 28 ; puis 10 jours de versions effacées dans le seau | après chaque envoi |
| Contrôle du dépôt et d'un dixième des données | chaque semaine |
| Restauration d'essai : la base, la présence de tous ses fichiers, l'empreinte de 20 fichiers tirés au hasard | le 2 du mois |
| Courriel si un envoi ou un essai échoue, si la dernière sauvegarde a plus de 36 heures, ou sans essai réussi depuis 40 jours | vérifié toutes les heures, redit une fois par jour |

Le courriel part par le relais `SMTP_*` de `dashu.env`, depuis l'hôte : il part même si le conteneur est arrêté. **Si l'hôte entier est éteint ou sans Internet, aucune alerte ne part** : c'est Survol en panne qui le dira.

**Durée réelle d'une donnée supprimée** : 28 jours, puis 10 dans les versions effacées, puis le passage quotidien de la purge chez Scaleway (compté 2 jours) : environ 40 jours, pour 45 promis. **La rétention ne tourne qu'avec un envoi : une panne de plus de 5 jours environ demande un ménage à la main** pour tenir la promesse. Réparer, lancer `systemctl start --no-block dashu-horsite` (il oublie ce qui a plus de 28 jours), puis, dans la console Scaleway, recréer la règle de purge avec 1 jour au lieu de 10 ; deux jours après, la remettre à 10. Si l'envoi ne peut pas repartir, la sauvegarde hors site est peut-être la seule copie : décider avant d'effacer.

**À garder hors du homelab, dans l'app Mots de passe (iPhone et Mac)**, en deux fiches :
1. « Survol, sauvegarde hors site » : le mot de passe du dépôt, le nom du seau, la clé d'accès et la clé secrète. **Sans ce mot de passe, la sauvegarde est illisible, pour tout le monde.**
2. « Survol, clé des notes » : voir « Clé des notes ». Elle n'est **pas** dans la sauvegarde hors site, exprès : qui aurait le dépôt et son mot de passe ne pourrait pas lire les notes. Sans elle, les notes restaurées sont illisibles.

#### Mise en place, écran par écran

> **Ne pas installer avant l'heure.** L'étape 10 allume l'envoi de chaque nuit. La page Confidentialité en ligne promet des sauvegardes effacées en 30 jours et ne cite pas Scaleway : le premier envoi attend la publication du nouveau texte, **puis 15 jours de préavis**.

Vérifié dans la documentation de Scaleway le 22 décembre 2026 ; les boutons sont cités en anglais.

1. **Compte** : le créer sur `console.scaleway.com`, activer la double authentification.
2. **Seau** : **Object Storage** › **Create bucket**. Région **Paris** ; un nom en minuscules, chiffres et tirets ; **Private** ; cocher **Enable bucket versioning** (pas **Enable object lock**). Un nouveau compte peut cocher **Activate 90-day free trial** (750 Go pendant 90 jours, puis facturation normale). L'estimateur de la page donne le prix du jour ; **Create bucket**.
3. **Purge des versions effacées** : le seau › **Lifecycle rules** › **Create Lifecycle rule**, sur tous les objets : supprimer les versions non courantes **10 jours** après, supprimer les marqueurs sans version, abandonner les envois incomplets après 3 jours. Ne **jamais** y faire expirer la version courante : la sauvegarde serait détruite.
4. **Un compte de machine** : **IAM & API keys** › **Applications** › **Create application**, nommé `survol-horsite`.
5. **Ses droits** : **Policies** › **Create policy**, principal : l'application. Une règle sur le projet du seau, avec quatre droits seulement : `ObjectStorageBucketsRead`, `ObjectStorageObjectsRead`, `ObjectStorageObjectsWrite`, `ObjectStorageObjectsDelete`.
6. **Interdire d'effacer l'historique** : **Object Storage** › **Bucket policies** › **Create bucket policy**, le seau, **policy generator**. Laisser **Maintain access to bucket** coché (tes propres droits). Une déclaration pour l'application, ressources : le seau et `*`, actions : `s3:ListBucket`, `s3:GetBucketLocation`, `s3:GetBucketVersioning`, `s3:ListBucketMultipartUploads`, `s3:GetObject`, `s3:PutObject`, `s3:DeleteObject`, `s3:AbortMultipartUpload`, `s3:ListMultipartUploadParts`. **Pas `s3:DeleteObjectVersion`** : c'est toute la protection. Une clé volée peut masquer des objets, pas détruire leurs versions, que tu peux remettre pendant 10 jours.
7. **La clé** : **IAM & API keys** › **API keys** › **Generate API key**, porteur : l'application ; expiration **Never** (une clé expirée arrête les sauvegardes) ; Object Storage : **Yes**, le projet du seau. Copier les deux clés dans la fiche 1 : la secrète n'est montrée qu'une fois.
8. **Mot de passe du dépôt** : dans l'app Mots de passe, en faire générer un d'au moins 20 caractères, sans espace, dans la fiche 1.
9. **Vérifier la fiche 2** (clé des notes) : l'installation la demande et la compare.
10. **Installer** : console de l'**hôte Proxmox**, en root. `C` est l'empreinte du commit relu, donnée avec la livraison :

```bash
curl -fsSL "https://raw.githubusercontent.com/moreauremi/dashu/$C/deploy/hote/installer-horsite.sh" | bash -s -- --commit "$C"
```

Il demande le seau, les deux clés, le mot de passe (deux fois), l'adresse des alertes, puis la clé des notes. Ce qui est secret ne s'affiche pas : coller, puis Entrée. Ne jamais coller ces valeurs ailleurs. Les réglages vont dans `/etc/dashu-horsite` (root seul). Mettre à jour : la même commande avec un autre commit relu, sans nouvelle question.

#### Vérifier que ça marche

Toujours sur l'hôte. Le premier envoi peut durer des heures (45 Go : environ 6 h) ; il continue console fermée.

```bash
systemctl start --no-block dashu-horsite
```

```bash
journalctl -u dashu-horsite -n 5
```

Quand « Envoi hors site fait » s'affiche, l'essai de restauration (il doit dire « base saine »), puis un courriel d'essai :

```bash
dashu-horsite essai
```

```bash
dashu-horsite courriel-essai
```

`dashu-horsite etat` donne le dernier envoi ; `dashu-horsite liste`, les sauvegardes. Si la clé des notes change, une alerte part jusqu'à `dashu-horsite cle`.

#### Restaurer

**À côté, sans toucher à dashu**, sur l'hôte. Le dossier doit être neuf ; il reçoit la base, les fichiers et la configuration **en clair** : l'effacer ensuite.

```bash
dashu-horsite restaurer /root/survol
```

Une sauvegarde plus ancienne : la même commande suivie de l'identifiant d'une ligne `base` de `dashu-horsite liste`.

**Sur une machine neuve**, après un sinistre, avec les deux fiches :

1. Installer Proxmox, puis la commande de l'étape 10 : elle ouvre le dépôt existant et, sans conteneur dashu, laisse les minuteries éteintes. Puis `dashu-horsite restaurer /root/survol`.
2. Recréer le conteneur et installer dashu (« Déploiement », 1 et 2), nommé `dashu` ; l'ancien réglage est dans `/root/survol/configuration/conteneur.conf`. À la question sur les fichiers, répondre **oui** : sans le dossier `/srv/dashu/fichiers`, la restauration des fichiers s'arrête (code 5) après celle de la base.
3. Sur l'hôte, copier la sauvegarde dans le conteneur :

```bash
CT=$(pct list | awk '$NF == "dashu" {print $1}'); cd /root/survol
pct exec $CT -- mkdir -p /var/backups/dashu /var/backups/dashu-fichiers
for f in dashu-*.db; do pct push $CT $f /var/backups/dashu/$f; done
for d in fichiers-*; do tar --owner=dashu:0 --group=dashu:0 -cf - $d | pct exec $CT -- tar -C /var/backups/dashu-fichiers -xf -; done
pct push $CT configuration/dashu.env /etc/dashu/dashu.env --user root --group dashu --perms 640
[ ! -f configuration/tunnel.env ] || pct push $CT configuration/tunnel.env /etc/dashu/tunnel.env --perms 600
[ ! -f configuration/secret ] || pct push $CT configuration/secret /var/lib/dashu/secret --user dashu --group dashu --perms 600
```

4. Dans le conteneur (`pct enter`), remettre la clé des notes (64 caractères hexadécimaux en minuscules, sans espace), en saisie masquée (coller, puis Entrée), puis restaurer la base et ses fichiers :

```bash
mkdir -p -m 700 /var/backups/dashu-cle; read -rs CLE; (umask 077; printf '%s\n' "$CLE" > /var/backups/dashu-cle/cle-notes-secours); unset CLE
```

```bash
dashu-restore "$(ls /var/backups/dashu | grep '^dashu-' | tail -1)"
```

5. Reconnecter Tailscale, vérifier Survol, relancer la commande de l'étape 10 (elle rallume les minuteries), effacer `/root/survol`, et refaire la suppression des comptes supprimés depuis la sauvegarde.

**Si une clé volée a masqué des objets** (le dépôt ne s'ouvre plus) : supprimer la clé dans la console, puis, avec ton propre compte, supprimer les marqueurs de suppression du seau dans les 10 jours : les versions d'avant reviennent.

Tests : `bash tests/deploy/horsite.sh` (il faut `restic`, `sqlite3`, `jq`, `shellcheck`), sans réseau : un dossier tient lieu de seau.
