# État de la v1

Mis à jour le 7 décembre 2026, branche `v1`. Version en service sur le serveur : b1830f0 (Réglages en menus, lots 1 à 7), mise à jour par Rémi le 4 décembre 2026 ; avant, la dernière de `v1` (a8c6654, PR #105) ; le même jour, le connecteur claude.ai de dashu répond et propose les outils des dernières PR (dossiers, outils par espace). Binaire téléchargé (mode `binaire`, canal `v1`) depuis le 24 novembre 2026. « Pas encore essayé » veut dire qu'il reste à s'en servir en vrai.

**Façon de livrer, depuis le 4 décembre 2026** (demandé par Rémi) : plus de PR. Les commits vont directement sur `v1` ; la CI de `v1` ne publie le binaire du canal `v1` que si tout passe, puis Rémi lance `dashu-update`. Ce qui est sur `v1` est donc en service au premier `dashu-update` après une CI verte. La dernière PR est la #106.

**En bref.** La v1 est terminée : **tous les critères d'acceptation sont vérifiés**, la plupart sur le serveur réel. dashu tourne sur le homelab, dans un conteneur LXC Debian du serveur Proxmox, joignable sur `https://app.dashu.dev` (tunnel Cloudflare) et sur le réseau Tailscale. Il sert au quotidien, sur ordinateur et sur iPhone (en app sur l'écran d'accueil). La CI GitHub tourne à chaque PR.

Une case cochée veut dire « vérifié », et la ligne dit où : sur le serveur réel, par les tests, ou les deux.

## À faire par Rémi (récapitulatif du 7 décembre 2026)

Le code ne fermera plus ces cases : il faut le serveur, l'iPhone ou une décision. 46 cases sont vides ; voici où elles mènent, regroupées. Cette liste n'a pas de cases : on coche dans la section de chaque point.

**Une décision ou un accord**

- **1Life, accord écrit de l'entreprise** avant le premier audit réel (section « 1Life — Fiche client, réglages et Audit »).

**Des commandes sur le serveur**

- `dashu-tools` présent dans `/usr/local/sbin`, puis `dashu-quota list` et `dashu-tools list` (« Ce qu'il reste »).
- `dashu-compte basculer` une fois, puis autoriser une adresse depuis Réglages › Instance (« Ce qu'il reste »).
- 1Life Audit : `ANTHROPIC_API_KEY`, dossier des modèles, `modele-audit.md` et le `.docx` de référence, après l'accord ci-dessus.
- Portfolio : jeton, joignabilité de `portfolio.<tailnet>.ts.net` depuis le bac à sable, critères 1, 2 et 6 (« Module Portfolio »).
- Uptime Kuma sur l'hôte ; second disque toujours monté après un redémarrage de l'hôte (« v2 : avancement »).

**Des essais en vrai, sur ordinateur et sur iPhone**

- Fichiers : tags et recherche, partage par lien, un vrai `.md` en PDF, renommer, menu « … », retour, un PDF scanné, télécharger une note en PDF (« v2 : avancement »).
- Éditeur de notes sur l'iPhone, et Lighthouse de la page éditeur sur le serveur.
- À deux comptes réels : espaces partagés, notes en temps réel par le tunnel et par Tailscale.
- Connecteur Claude : Claude Code avec un jeton personnel, puis claude.ai et l'app iPhone.
- Installation : chaque mode d'accès, `docker run` de l'image publiée, la commande de la page sur une machine neuve.
- Outils par espace, Parcours et espaces, cinq niveaux de dossiers, 1Life Clients : sur le serveur et sur l'iPhone.
- Réglages en menus et Tâches : animations et correcteur sur l'iPhone, vrai flux Pronote, vrais fichiers, un vrai export ZIP, appareils connectés, un vrai rappel reçu, une invitation, une carte glissée au doigt.
- La démo dashu.dev/demo sur l'iPhone.

## Critères d'acceptation

### Fonctionnel

- [x] **Connexion par identifiants et par Google sur le même compte**
  - Identifiants : en service sur le serveur, et tests `tests/auth.rs`.
  - Google : vérifié sur le serveur le 11 novembre 2026. « Continuer avec Google » avec l'adresse du compte ouvre le même compte (mêmes notes). Client OAuth « Application Web » d'un projet Google dédié, en mode Test jusqu'au 17 novembre 2026, publié (en production) depuis.
- [x] **Un email absent de `ALLOWED_EMAILS` est refusé, avec les deux méthodes**
  - Identifiants : test `email_hors_liste_refuse_meme_avec_le_bon_mot_de_passe` ; `dashu set-password` refuse aussi un email hors liste.
  - Google : vérifié sur le serveur avec un second compte Google, hors liste : retour à la page de connexion, refusé. Le message dit maintenant « Ce compte Google n'a pas accès à dashu. » (test `compte_google_refuse_message_clair`).
- [x] **6 tentatives de login ratées en une minute déclenchent un blocage temporaire** : test `sixieme_tentative_en_une_minute_bloquee` (5 refus, puis 429, par adresse IP). Derrière le tunnel, l'adresse vient de `CF-Connecting-IP`.
- [x] **Les 3 espaces existent à la première connexion et le changement d'espace filtre dashboard, notes et agenda** : en usage sur le serveur, et tests `trois_espaces_des_la_premiere_connexion`, `le_changement_d_espace_filtre_le_contenu`, `vue_semaine`.
- [x] **Une note créée, modifiée, taguée, retrouvée par la recherche, déplacée, puis supprimée** : test `cycle_de_vie_d_une_note`, et en usage.
- [x] **Le flux iCal Pronote Campus s'affiche correctement en vue semaine, heure d'été comprise** : le vrai flux Pronote Campus est branché sur l'espace École et s'affiche ; l'agenda de Perso réunit ceux de tous les espaces. L'heure d'été est vérifiée par les tests (`heure_d_ete_et_heure_d_hiver`, `vue_semaine_en_heure_d_ete`, avec `tests/fixtures/pronote.ics`) ; le prochain passage réel est le 28 mars 2027.
- [x] **La palette `Ctrl+K` trouve une note et ouvre une page** : vu dans le navigateur. Remplacée le 13 novembre 2026 par la barre de commandes `/`, qui fait de même avec `/open` et `/go` (voir plus bas).
- [x] **Tout fonctionne sur téléphone** : utilisé sur iPhone, dans Safari et en app sur l'écran d'accueil (sans zoom, icône, barre de raccourcis en bas, changement d'espace par balayage).

### Technique

- [x] **`cargo clippy` sans avertissement, `cargo test` vert en CI** : GitHub Actions (`.github/workflows/ci.yml`) à chaque PR : `cargo fmt --check`, `clippy -D warnings`, 96 tests, puis l'image Docker. Vert sur les PR 1 à 9.
- [x] **Tests d'intégration sur : login, isolation des données entre deux utilisateurs, CRUD des notes, parsing iCal avec un `.ics` d'exemple** : `tests/auth.rs` (18), `tests/isolation.rs` (4), `tests/notes.rs` (5), `tests/calendar.rs` (12), plus `tests/api.rs` (9) et `tests/tabbar.rs` (4).
- [x] **Cibles de performance atteintes** : mesurées sur le serveur réel, via Cloudflare, en 4G simulée. Lighthouse mobile : 99 (dashboard, médiane de 3), 100 (notes), 100 (agenda), 99 (éditeur). Mémoire 7,6 Mo, réponse du serveur 0,5 ms, image Docker 7 Mo. Détail dans le tableau plus bas.
- [x] **Aucune injection de script possible via le contenu d'une note** : tests du nettoyage (`src/notes/markdown.rs`), test `une_note_ne_peut_pas_injecter_de_script` sur toutes les pages où une note apparaît, et CSP sans `unsafe-inline` en seconde barrière.
- [x] **Sauvegarde nocturne vérifiée par une restauration réelle** : faite sur le serveur le 11 novembre 2026.
  - Sauvegarde lancée par le service de la sauvegarde nocturne (`systemctl start dashu-backup`), puis une note créée.
  - `dashu-restore` de cette sauvegarde : la note a disparu.
  - `dashu-restore` du fichier `avant-restauration-*.db` : la note est revenue.
  - `dashu-backup.timer` la lance chaque nuit à 3 h 30 (heure du conteneur, UTC). Copie vérifiée par `PRAGMA integrity_check`. Elle tourne seule : dernière sauvegarde `dashu-2026-11-23_033014.db`, relevée le 23 novembre 2026.
  - Cas d'échec testés hors du serveur avec le vrai binaire : fichier corrompu, base qui n'est pas dashu, base avec laquelle dashu ne démarre pas (retour automatique).
- [x] **README complet** : installation locale, variables d'environnement, déploiement tel qu'il tourne (LXC, systemd, Tailscale, tunnel Cloudflare), mise à jour, sauvegarde et restauration, identifiants Google. Les scripts du serveur sont versionnés dans `deploy/lxc/`.

## Ce qu'il reste

Rien pour la v1. À garder en tête :

- **Commandes du serveur indépendantes du `PATH`** (4 décembre 2026) : `dashu-quota list` répondait « dashu: not found » sur le serveur, parce que `runuser` lançait le binaire par son nom seul ; le même défaut touchait `dashu-compte mot-de-passe` et les commandes `dashu tools` du README. Corrigé : chaque script de `deploy/lxc` pose un `PATH` complet au début et appelle `/usr/local/bin/dashu` par son chemin complet ; nouvelle commande `dashu-tools` (comme `dashu-quota`, pour `dashu tools`) ; `dashu-update` et `install.sh` installent toutes les commandes `dashu-*` du dossier (plus de liste à tenir) et ajoutent une fois le `PATH` complet au `~/.bashrc` de root. Test `tests/deploy/chemins.sh` (CI), qui échoue sur l'ancienne version ; `tests/deploy/installation.sh` vérifie `dashu-quota`, `dashu-tools` et la ligne du `.bashrc`. Le serveur est à jour (4 décembre 2026). Reste à vérifier : `dashu-tools` est bien dans `/usr/local/sbin` (l'ancien `dashu-update` ne le connaissait pas ; sinon, relancer `dashu-update` une fois, la nouvelle version installe toutes les commandes), puis essayer `dashu-quota list` et `dashu-tools list`.
- **Ajouter un compte depuis dashu** (signalé par Rémi le 4 décembre 2026) : Réglages › Instance montrait les adresses autorisées sans le bouton « Autoriser ». `ALLOWED_EMAILS` est dans `/etc/dashu/dashu.env` (serveur installé à la main, avant l'assistant), l'environnement prime sur la base, et la table `allowed_emails` de ce serveur est vide (la migration 0021 n'y a rien recopié). Corrigé par `dashu-compte basculer` (PR #106, voir « Adresses autorisées depuis le site : avancement »). Reste, après `dashu-update` : lancer `dashu-compte basculer` une fois, puis autoriser une adresse depuis la carte.

Fait le 11 novembre : script de mesure injecté par Cloudflare désactivé (Web Analytics), client OAuth Google créé, `BASE_URL` passé à `https://app.dashu.dev`. Le soir, les sauvegardes sont passées sur le second disque, comme le demandait la spec (voir « v2 : avancement »).

## v2 : avancement

Le cahier des charges et ses critères sont dans `SPEC.md`, partie v2. Faits : l'étape 1 (prérequis), l'étape 2 (fichiers), l'envoi par morceaux, la compression et l'aperçu (début de l'étape 3), avancés à la demande de Rémi. Une case reste vide tant que le critère n'est pas vérifié sur le serveur réel.

- [ ] **Le second disque est monté dans le conteneur et le reste après un redémarrage de l'hôte**
  - Fait le 11 novembre 2026 : l'ancien contenu du disque de 465 Go est effacé, et le disque est déclaré comme stockage LVM-thin `ssd2`. Deux volumes y sont pris : `mp0` de 45 Go sur `/srv/dashu`, `mp1` de 5 Go sur `/var/backups/dashu`.
  - Vérifié sur le serveur après un redémarrage du conteneur : les deux volumes sont montés, et dashu, cloudflared et Tailscale répondent.
  - Relevé le 23 novembre 2026 (`findmnt -T`) : `/srv/dashu` sur `ssd2` (44 Go, 41,7 Go libres), `/var/backups/dashu` sur `ssd2` (4,8 Go, 4,6 Go libres).
  - Reste à vérifier au prochain redémarrage de l'hôte.
- [x] **La base est sauvegardée sur le second disque, les fichiers sur le premier**
  - La base : vérifié sur le serveur. Les 12 sauvegardes existantes ont été recopiées sur le volume, avec les mêmes empreintes SHA-256. Une sauvegarde lancée par `dashu-backup` y a été écrite.
  - Les fichiers (étape 6, écrite le 15 novembre 2026) : chaque nuit après la base, `dashu-backup-files` fait un instantané incrémental (liens durs, 14 jours) sur un volume du premier disque, `mp2` sur `/var/backups/dashu-fichiers` ; `dashu-restore` remet les fichiers absents avec la base de la même nuit. Vérifié par un test du script dans la CI (`tests/deploy/sauvegarde-fichiers.sh` : lien dur pour un fichier inchangé, envois en cours exclus, purge, restauration d'un fichier supprimé).
  - En service, relevé sur le serveur le 23 novembre 2026 : `mp2` est sur le premier disque (`pve`, 48,9 Go, 46,3 Go libres), `rsync` est installé, et l'instantané de la nuit (`fichiers-2026-11-23_033014`) a été fait avec la base de la même heure.
  - Exercice de restauration fait sur le serveur, et il marche (Rémi, signalé le 4 décembre 2026) : critère « Restauration réelle » de la spec.
- [x] **Le conteneur a 4 Go de mémoire** : appliqué à chaud le 11 novembre 2026 (`pct set --memory 4096`).

**Fichiers, envoi par morceaux, compression** (déployés le 11 novembre 2026, version 43a7b21)

- Sur le serveur :
  - `FILES_DIR=/srv/dashu/fichiers` et `WORK_DIR=/srv/dashu/tmp` ;
  - `dashu-worker` actif, sous le compte `dashu-worker` (groupe `dashu-jobs`) ;
  - ffmpeg 7.1.5 (avec `zscale`), Ghostscript 10.05.1, libheif.
- Vérifié sur le serveur, en passant par le service de conversion réel :
  - une photo HEIC de 4032 × 3024 devient un JPEG de 2560 × 1920 (816 Ko → 391 Ko, 7 s) ;
  - un PDF avec une photo passe de 626 Ko à 57 Ko (7 s) ;
  - une vidéo 4K HDR (HLG) de 10 s devient un MP4 1080p en couleurs SDR (bt709), de 54,8 Mo à 3,7 Mo, en 45 s : une vidéo d'une minute prendra environ 4 à 5 minutes ;
  - mémoire du service au plus haut : 1086 Mo, pour une limite de 1536 Mo.
- Isolement vérifié pendant une conversion :
  - le service ne voit que l'interface réseau `lo` ;
  - la base, les fichiers rangés et `dashu.env` lui sont invisibles.
- Vérifié par les tests et dans un navigateur, sur un dashu local : envoi par morceaux d'un fichier de 120 Mo, identique à l'arrivée ; compression d'une vidéo ; vignettes ; aperçu, lecture et avance rapide d'une vidéo.
- **Corrigé le 13 novembre 2026 : le bouton « Compresser » échouait sur le serveur** (« Une erreur est survenue de notre côté »). Deux causes, propres au bac à sable systemd de dashu (`deploy/lxc/hardening.conf`), absent en local comme dans les tests :
  - dashu ouvrait le dossier de la tâche en `chmod 2770`, et `RestrictSUIDSGID=yes` refuse tout `chmod` qui pose le bit setgid. Les vignettes échouaient pour la même raison (la liste montrait des icônes). Le dossier passe maintenant en `770`, après la création des fichiers, qui ont déjà hérité du groupe `dashu-jobs`.
  - Chaque `ReadWritePaths=` est un point de montage à part : ranger le résultat de `/srv/dashu/tmp` vers `/srv/dashu/fichiers` par `rename` aurait échoué (EXDEV). dashu copie puis efface quand `rename` échoue.
  - La CI rejoue ce bac à sable (`systemd-run` avec les mêmes options) pour le test `bac_a_sable_du_serveur` : il vérifie que le bit setgid est bien refusé et les deux dossiers bien séparés, puis qu'une tâche se prépare et que son résultat se range.
  - Après `dashu-update`, dashu demande au démarrage les vignettes manquantes (200 fichiers au plus à la fois).
- Reste à faire par Rémi, sur `app.dashu.dev` : envoyer une vraie vidéo d'iPhone, la compresser et l'ouvrir dans l'aperçu.

**Suite de la v2, demandée le 15 novembre 2026** (« fait tout » : la suite annoncée sur le portfolio). Écrite, vérifiée par les tests et en service sur le serveur (version 61c8738) ; sauf mention, pas encore essayée en vrai.

- [ ] **Tags et recherche dans les fichiers** (étape 3) : les mêmes tags que les notes, posés depuis l'aperçu d'un fichier, montrés dans la liste, avec un filtre par tag (nombre de fichiers par tag) ; recherche sur le nom (FTS5, accents ignorés, début de mot) dans l'endroit montré et tout ce qu'il contient (à la racine : tous les espaces), chaque résultat avec son dossier. Le nettoyage des tags inutilisés tient compte des fichiers (il ne regardait que les notes). La barre de commandes trouvait déjà un fichier par son nom (`/open`). Migration 0014, tests `tests/fichiers_tags.rs` (4). Vu dans Chrome (instance locale) : tag posé depuis l'aperçu, recherche pendant la frappe, résultat avec son dossier.
- [ ] **Partage par lien temporaire** (étape 4) : depuis l'aperçu d'un fichier rangé, un lien de 1 heure, 1 jour ou 7 jours (32 octets aléatoires, seule l'empreinte SHA-256 en base, lien entier affiché une seule fois, bouton « Copier »), révocable ; la liste marque les fichiers partagés. Page publique `/s/<jeton>` sans connexion : nom, taille, téléchargement (`attachment`, CSP `sandbox`, `nosniff`, `noindex`) ; expiré, révoqué ou inconnu : la même page 404 ; limitée à 20 requêtes d'un coup puis une toutes les 3 s par adresse, avec un compteur à part de celui de la connexion. Les liens finis depuis 30 jours sont effacés. Migration 0015, tests `tests/partage.rs` (4). Vu dans Chrome : lien créé, ouvert dans une session vierge, téléchargé.
- [ ] **Conversion des documents** (étape 8, en partie) : Markdown et texte vers PDF, HTML ou DOCX, dans le menu « Convertir » ; pandoc en `--sandbox` dans le service de conversion isolé, ses fichiers de travail (et ceux de Typst) dans le dossier de la tâche ; le résultat arrive à côté de l'original. Tests : arguments de pandoc (`arguments_de_pandoc`), menu et circuit complet avec le faux service (`tests/documents.rs`). Le service de conversion ne voit pas non plus les sauvegardes des fichiers.
  - Premier essai sur le serveur (15 novembre 2026) : un `.md` en PDF échoue (« fichier illisible ou abîmé »), le HTML et le DOCX non. Cause : pour un PDF, pandoc 3.1 (celui de Debian 13) écrit le source Typst dans le dossier courant, sans regarder `TMPDIR`, et sous systemd ce dossier est `/`, en lecture seule. Corrigé : pandoc tourne dans le dossier de la tâche (`pandoc_tourne_dans_le_dossier_de_la_tache`). Au passage, une image du Markdown faisait aussi échouer le PDF (Typst ne lit que des fichiers présents) : elle devient son texte de remplacement.
  - La CI fait maintenant la vraie conversion, PDF, HTML et DOCX, avec pandoc 3.1.11.1 et Typst 0.11.1, dans le bac à sable du service (étape « Documents dans le bac à sable du service de conversion », test `documents_dans_le_bac_a_sable`). Vérifié sur le serveur le 15 novembre 2026 : le `.md` sort en PDF.
  - Mise en page du PDF façon Notion (demandée le 15 novembre 2026, celle de pandoc faisait daté) : notre gabarit Typst (`src/tools/pdf/gabarit.typst`), A4, police Inter (`fonts-inter`), texte en français aligné à gauche, titres en demi-gras, code et tableaux sur fond gris clair, vraies cases à cocher (`src/tools/pdf/images.lua`). La CI garde le PDF de l'exemple `tests/fixtures/document.md` (artefact `document-pdf`), regardé page par page. Sur le serveur (relevé le 23 novembre 2026) : `fonts-inter` installé, Typst dans `/usr/local/bin` depuis le 15 novembre. Reste : un essai.
- [ ] **Renommer un fichier** (demandé le 15 novembre 2026) : depuis son aperçu ou sa ligne dans la liste ; on change la partie avant l'extension, l'extension (et donc le type, tiré d'elle) ne change jamais, une extension retapée n'est pas doublée ; le nom est nettoyé comme à l'envoi. La recherche et le téléchargement suivent le nouveau nom. Tests : `renommer_garde_l_extension` (unitaire), `tests/renommer.rs`.
- [ ] **Menu « … » sur chaque ligne de l'onglet Fichiers** (demandé le 15 novembre 2026) : à la place des icônes à droite d'un dossier, d'une note ou d'un fichier, un seul bouton « … » ; son menu présente chaque action en icône et texte (Télécharger, Renommer, Ranger ailleurs, Convertir…, Supprimer en rouge après un trait). Un choix qui demande une saisie ouvre sa fenêtre à la place du menu, sous le même bouton ; le nom à renommer est déjà sélectionné. Test `tests/menu_actions.rs` ; vu dans Chrome sur ordinateur et téléphone (instance locale).
- [ ] **Retour depuis la page d'un fichier** (demandé le 15 novembre 2026) : le lien de retour ramenait toujours au dossier du fichier. Il ramène maintenant à la page d'où on l'a ouvert (app.js lui passe l'adresse quittée, espace compris, paramètre `depuis`), avec son nom : « École / Réseaux · « vlan » » pour une recherche, « Fichiers » pour la racine de Perso, « Dashboard », le titre d'une note. L'origine survit à renommer, convertir, ranger ; supprimer y ramène. Une adresse d'un autre site, trop longue ou d'un dossier disparu est ignorée (retour au dossier, comme avant). Par ce lien comme par le retour du navigateur, la page retrouve son défilement (noté par onglet, sessionStorage). Tests `tests/retour.rs` ; vu dans Chrome sur l'instance locale (dossier qui défile, recherche, racine de Perso, dashboard, retour du navigateur).
- [ ] **Ajouter un compte sans ouvrir la configuration** (demandé le 16 novembre 2026) : `dashu-compte ajouter | retirer | liste | mot-de-passe` (`deploy/lxc/dashu-compte`), en root dans le conteneur. Il réécrit la ligne `ALLOWED_EMAILS` de `/etc/dashu/dashu.env` (reste du fichier, droits et propriétaire inchangés), redémarre dashu et remet l'ancien fichier s'il ne répond plus. Refuse une adresse mal formée, le retrait de `API_USER_EMAIL` (dashu ne démarrerait plus) et celui de la dernière adresse. Hors de `dashu-admin` : Hermès n'y a pas accès. Test `tests/deploy/comptes.sh`, rejoué par la CI. Installé sur le serveur (`/usr/local/sbin/dashu-compte`, relevé le 23 novembre 2026). Reste : l'essayer.
- [ ] **Télécharger une note en Markdown ou en PDF** (demandé le 17 novembre 2026) : bouton « Télécharger » dans l'éditeur, à côté de « Ranger ». Markdown servi par dashu (le titre en `# Titre`, puis le texte enregistré) ; PDF par le service de conversion, même gabarit que « Convertir › En PDF », titre et date en tête, envoyé dès qu'il est prêt sans rien ranger dans l'espace (tâche sans ligne dans `jobs`, numéro de dossier au-dessus de `EXPORT_BASE`, prise en premier par le service). Le nom du fichier est le titre de la note. Les modifications pas encore enregistrées partent avant le téléchargement (app.js). Service arrêté : page 503 au bout de 30 s. Tests `tests/notes_telechargement.rs` (6, avec un faux service), unitaires `attente_d_un_pdf`, `pdf_d_une_note_en_premier` et ceux de `src/notes/export.rs` (titre lu tel quel par pandoc). Vu dans le navigateur sur une instance locale, avec un faux service (pandoc et Typst absents du Mac) : menu, message « PDF en préparation », modification envoyée avant le téléchargement, page d'erreur sans service. Reste : un vrai PDF sur le serveur, et l'essai sur l'iPhone en app.
  - Options du PDF (demandées le 17 novembre 2026) : taille du texte (80 à 150 %, toute autre valeur refusée) et « Garder les titres avec leur texte », cochée d'office : un titre qui serait coupé de son paragraphe en bas d'une page passe en haut de la suivante, avec lui (bloc plus long qu'une page : le titre ne part que s'il n'a pas trois lignes sous lui). Fait dans le gabarit Typst (`titre-garde`) et le filtre `images.lua` ; une première version qui lisait la position sur la page ne se stabilisait pas (« layout did not converge »), d'où des mesures seules. Vérifié avec pandoc 3.1.11.1 et Typst 0.11.1 (ceux du serveur) en local : positions des titres relevées avec et sans l'option (identiques quand le titre a la place, en haut de page sinon), pages regardées, zoom de 80 à 150 % sans avertissement, liste de cases à cocher et tableau sous un titre, zoom farfelu venu de la note écarté. Puis vu dans le navigateur avec le vrai service de conversion : menu « PDF… », focus sur la taille, largeur téléphone, PDF à 125 % en 2,4 s. Tests `options_du_pdf`, `le_filtre_connait_chaque_zoom`, `une_taille_de_texte_inconnue_est_refusee`, et la CI convertit la fiche d'exemple avec les deux options (`note.pdf` dans l'artefact `document-pdf`).
  - Au passage (signalé par Rémi le 17 novembre 2026) : la flèche des listes déroulantes, dessinée par le navigateur, collait au bord droit. Toutes les listes de l'app ont maintenant le chevron des icônes, à 12 px du bord, gris dans les deux thèmes (thème forcé compris). Vu dans le navigateur, clair et sombre.
- [ ] **Lire un PDF en entier dans dashu** (demandé le 18 novembre 2026 ; seule la première page s'affichait, en image) : la page d'un PDF montre toutes ses pages l'une sous l'autre, dessinées par pdf.js (Mozilla, version « legacy », choix noté dans `SPEC.md` et justifié dans le README). Barre collée sous l'île (sous la barre du haut sur téléphone) : page en cours, zoom de 50 à 400 % et « ajuster à la largeur » (zoom d'ouverture, 125 % au plus), qui suit la largeur de la fenêtre. Texte sélectionnable. Seules les pages à moins d'un écran et demi sont dessinées, les autres rendent leur mémoire. Le PDF arrive par `/files/{id}/raw` comme une donnée (`application/octet-stream`, `attachment`, CSP `sandbox`, demandes partielles) : le navigateur ne l'affiche jamais lui-même. pdf.js (1,8 Mo, environ 0,55 Mo compressé) n'est chargé qu'à l'ouverture d'un PDF, une fois, et le lecteur se ferme quand on quitte la page (navigation htmx comprise). Tests `un_pdf_se_lit_dans_la_page` et `une_photo_heic_attend_son_apercu` (`tests/preview.rs`). Vu dans le navigateur intégré (Chromium) sur une instance locale : un PDF de 16 pages (texte sélectionné exactement sur le dessin, compteur, pages lointaines effacées), un PDF aux pages de tailles différentes (paysage, page tournée de 90°, A5), zoom et « ajuster » en largeur ordinateur et téléphone, aller-retour par la navigation de dashu, thèmes clair et sombre, aucune erreur ni violation de CSP en console. Reste : l'essai sur l'iPhone en app (Safari pas essayé ici) et avec un vrai PDF scanné.
- [x] **Téléchargeur de liens** (étape 9, demandé le 25 novembre 2026) : un lien YouTube, Instagram ou TikTok devient un MP4 ou un MP3, en haut de l'onglet Outils, pour le seul compte `DOWNLOADER_EMAIL` (404 pour les autres ; ni API ni connecteur). Lien lu et réécrit (hôte exact, `https`, sans identifiant ni port), revérifié par le service ; résultat dans Temporaire, nommé d'après le titre, marqué `files.from_link` : ni lui ni ses conversions ne se partagent par lien (site et API). Service `dashu-download` : Internet mais pas la machine, le réseau de la maison ni Tailscale (`IPAddressDeny`), DNS publics, un téléchargement à la fois, 30 minutes, trois en attente au plus. Il vérifie lui-même son pare-feu (un envoi UDP vers `127.0.0.1`, `192.168.0.1` et `100.100.100.100` doit être refusé sur-le-champ ; en TCP, le filtre jette le paquet sans refuser la connexion, ce que la CI a montré au premier essai) et ne télécharge rien sans lui ; l'onglet Outils dit s'il est arrêté ou sans pare-feu. yt-dlp et Deno (moteur JavaScript que YouTube impose à yt-dlp) en binaires officiels vérifiés par SHA-256, yt-dlp remis à jour chaque semaine (`dashu-telechargeur-maj.timer`). Activé par `dashu-telechargeur activer <email>`, pas par l'installateur. Migration 0022. Tests `tests/telechargeur.rs` (6, dont un lien symbolique posé à la place du résultat, jamais rangé : Linux seulement) et tests unitaires de `src/tools/telechargeur.rs` (liens acceptés et refusés, arguments de yt-dlp, progression, messages d'erreur, noms). La CI rejoue la vérification du pare-feu avec et sans le filtre de l'unité. Vu dans le navigateur, sur une instance locale avec un service simulé : avertissement quand le service ne tourne pas, lien d'un autre site refusé, lien YouTube accepté et suivi (« Son depuis un lien », en attente), puis fichier rangé dans Temporaire sous le titre de la vidéo (« / » remplacé) ; largeur ordinateur et téléphone (champ en 16 px, pas de débordement), thèmes clair et sombre. Essayé sur le serveur le 25 novembre 2026 : `dashu-telechargeur activer` installe yt-dlp 2026.11.23 et Deno 2.9.8, le service démarre, mais le conteneur LXC non privilégié n'applique pas `IPAddressDeny`, et le service l'a détecté (« sans pare-feu ») : il refuse tout. D'où une seconde couche, des règles nftables pour le seul compte `dashu-download` (`deploy/lxc/dashu-telechargeur.nft`, chargées par `dashu-download-parefeu.service`, sans lesquelles le téléchargeur ne démarre pas), que la CI charge pour de vrai : la vérification passe pour ce compte, pas pour un autre. L'avertissement « pas dans ALLOWED_EMAILS » du script était faux ; il lit maintenant la liste par `dashu-compte liste`. Sur le serveur, les règles nftables se chargent, et `etat` dit « Pare-feu : actif ». Premier vrai téléchargement : le MP3 arrive ; le MP4 (159 Mo) aussi, mais dashu a été tué par le noyau (« oom-kill », limite de 256 Mo) en le rangeant, d'où une erreur 502 de Cloudflare pendant 3 secondes. Cause : deux copies d'un coup (vers les fichiers, puis vers le dossier de sa vignette), dont les pages en attente d'écriture comptent dans la mémoire de dashu. Corrigé : les copies se font par morceaux de 1 Mo, avec une écriture forcée sur le disque tous les 32 Mo (`copy_file`, test `copie_par_morceaux`), comme les envois, qui forçaient déjà l'écriture après chaque morceau ; l'unité gagne une limite douce, `MemoryHigh=192M`, que `dashu-update` ne pose pas (il ne réinstalle pas les `.service`) : sur le serveur, `systemctl set-property dashu MemoryHigh=192M`, une fois. Vérifié sur le serveur le 25 novembre 2026, après la mise à jour (`27273c2`) et cette commande : un MP4 de 151 Mo est rangé dans Temporaire avec sa vignette, et dashu n'a pas été arrêté (`memory.events` : `max 0`, `oom_kill 0` ; rien dans le journal). Mémoire au plus haut : 193 Mo, la limite douce. Ce sont les pages du fichier copié, déjà écrites sur le disque (`memory.stat` : `anon` 4,9 Mo, `file` 181 Mo, dont 76 Ko en attente d'écriture), que le noyau reprend en arrivant à 192 Mo (`high` 377 fois). Le service `dashu-download` est monté à 496 Mo pour cette vidéo, sous sa limite de 1 Go : à surveiller avec une vidéo plus grosse. Écart connu : le MP4 rangé pendant l'incident n'a pas de vignette. Sa tâche, coupée avant d'être prête, échoue au bout de 24 heures sans être relancée, et le rattrapage du démarrage ne reprend que les fichiers sans aucune tâche de vignette. Panne vue le 4 décembre 2026 : un lien YouTube échoue avec « yt-dlp n'est plus à jour », alors que yt-dlp est à sa dernière version (2026.11.23). Le journal dit `Failed to resolve 'www.youtube.com'` : le service n'avait plus ses DNS. Le fichier `/etc/resolv.conf` du conteneur est remplacé toutes les 9 à 10 heures (Tailscale le réécrit, 52 fois depuis le 25 novembre), et le noyau décroche alors le fichier que l'unité posait par-dessus (`BindReadOnlyPaths`) : le service voyait `100.100.100.100`, bloqué par son pare-feu. Il ne téléchargeait donc presque plus rien depuis le 25 novembre. Réparé sur le serveur par `systemctl restart dashu-download` (le service voit de nouveau 1.1.1.1 et 9.9.9.9, `www.youtube.com` se résout depuis son compte), puis corrigé dans le code : le service relit le fichier entre deux téléchargements et toutes les 2 secondes, et s'arrête s'il a changé depuis son démarrage, sans prendre la tâche qui arrive ; systemd le relance (`Restart=on-failure`) avec ses résolveurs (`Dns`, test `sans_ses_dns_le_service_s_arrete_sans_prendre_de_tache`). Un échec de DNS de yt-dlp a son propre message (test `messages_d_erreur`). Rien ne change dans `deploy/lxc/`. Reste à vérifier sur le serveur, après la mise à jour : après la prochaine réécriture du fichier, la ligne « DNS du service remplacés » dans le journal, et un téléchargement qui passe.
- [ ] **Quota de stockage par compte** (demandé le 25 novembre 2026) : 30 Gio par défaut (`FILES_QUOTA`), plafond personnel dans `users.quota_bytes` (NULL : le défaut), changé seulement par `dashu quota list | show | set | reset` (sur le serveur : `dashu-quota`, qui la lance sous l'utilisateur dashu), chaque changement journalisé (`quota_changes`). Compte tous les fichiers du compte, corbeille comprise, sans Temporaire, d'après les tailles en base. Envoi vérifié trois fois : taille annoncée à l'ouverture (413, « Espace plein : … »), octets comptés pendant la réception (fichier partiel supprimé), puis dans la transaction d'enregistrement, ouverte en `BEGIN IMMEDIATE` pour que deux envois en parallèle ne passent pas ensemble. Même règle pour l'API, le connecteur Claude, un fichier de Temporaire gardé et un résultat de conversion rangé. Jauge sur la page Fichiers, en alerte à 90 %. Migration 0023. Tests `tests/quota.rs` (11, dont la vraie commande lancée sur la base de test, et un garde-fou : `quota_bytes` ne s'écrit que dans `src/files/quota.rs`) et unitaires de `src/files/quota.rs` (tailles lues et refusées, affichage, message). Le test des envois en parallèle échoue bien si l'on retire la vérification de la transaction. **En service, pas encore essayé** : lancer `dashu-quota list` (avec deux comptes à 30 Gio et le volume de 45 Go, l'avertissement doit apparaître).
- [ ] **Uptime Kuma** : hors de dashu, dans son propre conteneur ; installation décrite dans le README (« Supervision et accès d'un assistant »), à faire sur l'hôte.

## Espaces et outils : avancement

Cahier des charges dans `SPEC.md` (« Espaces et outils »), accepté en entier le 13 novembre 2026. Tout est écrit, vérifié par les tests d'intégration et en service sur le serveur (version 61c8738) ; **pas encore essayé point par point** depuis le téléphone et l'ordinateur.

- [x] **B. Ranger après coup** : espace au choix pour une tâche et un envoi, « Déplacer vers… » pour les tâches et les fichiers (la vignette suit). Tests `tests/ranger.rs`.
- [x] **D. Savoir où on est** : titre de l'onglet, rappel au-dessus du titre des pages, liseré de la couleur de l'espace. Test `on_sait_toujours_dans_quel_espace_on_est`.
- [x] **G. Menu « Convertir » et onglet Outils** : sorties possibles selon le type, refus de toute autre ; fichiers de l'onglet Outils hors des listes, gardés ou effacés au bout de 24 heures. Tests `tests/conversions.rs`, tests unitaires des formats d'image et des arguments ffmpeg et Ghostscript.
  - Les vraies conversions (ffmpeg, Ghostscript, libheif) ne sont vérifiées que par les tests unitaires de leurs arguments : à essayer sur le serveur avec une photo HEIC, une vidéo `.mov` et un PDF.
- [x] **H. Suivi partout** : « 1 conversion en cours » dans la barre latérale de toutes les pages, puis « Prêt : … ». Test `une_conversion_va_jusqu_au_resultat`.
- [x] **A. Perso montre tout** : dashboard, notes, fichiers et agenda de tous les espaces, filtre « Seulement Perso ». Test `perso_montre_tous_les_espaces`. Depuis les dossiers (13 novembre 2026), l'onglet Fichiers de Perso s'ouvre sur la racine, un dossier par espace ; le filtre « Seulement Perso » des fichiers est devenu le dossier Perso.
- [x] **C. L'espace dans l'adresse** : `/e/<slug>/…`, en-tête `X-Espace` par onglet, redirections et historique qui gardent l'espace. Tests `tests/adresse.rs`.
- [x] **E. Archiver un espace** ; **I. règles par espace** ; **J. remplacer l'original** ; **F. espace du moment**. Tests `tests/espaces_suite.rs`.
- [x] **K. Déposer partout, coller une image dans une note** ; **L. la palette connaît la page** (aujourd'hui la barre de commandes). Tests `deposer_partout_et_coller_une_image`, `la_barre_connait_la_page`. Le glisser-déposer et le collage eux-mêmes (JavaScript) se vérifient dans le navigateur.
- Migrations 0011 (`files.expires_at`, `uploads.for_tools`, `jobs.target`) et 0012 (`spaces.archived_at`, `auto_mp4`, `auto_heic_jpeg`, `users.moment_space`).
- **Barre latérale détachée** (13 novembre 2026) : le glissement était saccadé ; elle a maintenant sa propre couche (`will-change`) et une courbe par sens. Mesuré dans le navigateur de la démo : une image toutes les 16 ms à l'arrivée comme au départ.

## Barre de commandes : avancement

Cahier des charges dans `SPEC.md` (« Barre de commandes »), accepté le 13 novembre 2026. En service sur le serveur (version 61c8738), pas encore essayé point par point.

Lot 1 : fait, tests `tests/commandes.rs` (6), tests unitaires de la lecture d'une ligne et des jours (`src/commands/`).

- [x] `/` ouvre la barre hors d'un champ, effacer le `/` la ferme ; `Ctrl+K` et `/search/palette` n'existent plus. Test `la_barre_remplace_la_palette`.
- [x] `Tab` complète une commande, un espace, une page ; `Tab` encore passe à la suivante. Vu dans le navigateur (instance locale), au clavier et au toucher (largeur téléphone).
- [x] `/go agenda demain` ouvre l'agenda du lendemain ; `/g ag` est compris ; un début de mot ambigu est refusé. Test `aller_a_une_page`.
- [x] `/add task Réviser @ecole` depuis Perso ; `/add note Idée` ouvre l'éditeur sur une note titrée. Test `ajouter_une_tache_ou_une_note`.
- [x] `/open` trouve une note par un mot de son texte et un fichier par son nom, jamais ceux d'un autre compte ; espace archivé compris. Tests `ouvrir_une_note_ou_un_fichier`, `archiver_puis_restaurer_un_espace`, `les_notes_d_alice_sont_invisibles_et_intouchables_pour_bob`.
- [x] Sur un fichier : ses conversions et les espaces où le déplacer ; `/move` d'une note ; une commande de fichier tapée ailleurs est refusée avec un message. Tests `la_barre_connait_la_page`, `agir_sur_la_note_ou_le_fichier_ouvert`.
- [x] Depuis l'éditeur, une commande n'y perd pas la dernière frappe (envoi de secours avant la commande). Vu dans le navigateur.
- [ ] `/add file` ouvre le sélecteur de fichiers : vérifié jusqu'à l'ouverture (le sélecteur du système ne se pilote pas) ; l'envoi lui-même est celui du bouton.
- Poids : `app.js` passe de 8,6 à 14,3 Ko compressé (gzip, mesuré en local ; 14,6 Ko avec le lot 2) ; une page hors éditeur reste sous la cible de 60 Ko (environ 48 Ko). La police à chasse fixe de la barre ne se charge qu'à sa première ouverture.

Lot 2 : fait, tests `les_taches_au_clavier`, `la_note_au_clavier`, `le_fichier_au_clavier`, `les_reglages_au_clavier` (`tests/commandes.rs`).

- [x] `/add task Rendre le DM +demain` crée une tâche visible demain, pas aujourd'hui ; un jour se tape aussi par son début (`+dem`, `+mar`).
- [x] `/done` puis `/undone` cochent et décochent une tâche choisie par son titre ; `/delete task` la supprime. La confirmation (second `Entrée`) vue dans le navigateur.
- [x] `/tag`, `/untag`, `/pin`, `/delete` sur une note ; `/download` (vraie navigation, `HX-Redirect`), `/keep`, `/delete` sur un fichier.
- [x] `/theme`, `/size`, `/sidebar`, `/refresh`, `/logout`, `/add space` (on entre dans le nouvel espace), `/add agenda` (mêmes vérifications d'adresse que Réglages) font ce que font leurs boutons.
- La première synchro d'un agenda ajouté par `/add agenda` n'est testée que dans son refus (adresse non HTTPS) : les tests n'ont pas de réseau.
- [x] Variables `#date` et `#cours` (demandées le 13 novembre 2026) dans les titres, tags, noms et recherches ; `#cours` refusé hors d'un cours ; « Exercice #3 » intact. Test `date_et_cours_dans_les_textes`, test unitaire `variables`. Pas encore essayé pendant un vrai cours Pronote.
- [x] Un espace se tape par son nom actuel, plus par son identifiant d'adresse (signalé par Rémi le 13 novembre 2026 : Perso renommé « Général », puis un nouvel espace « Perso » ; `/space perso` menait à Général). Tests `les_espaces_suivent_leur_nom`, `les_espaces_par_leur_nom`.

## Éditeur de notes en une seule vue : avancement

Demandé par Rémi le 13 novembre 2026 : plus d'éditeur et d'aperçu côte à côte, mais une seule vue mise en forme, comme dans Notion, avec le menu `/`. Fait sur ProseMirror (à la place de CodeMirror) ; le Markdown reste le format enregistré. En service sur le serveur (version 61c8738) ; reste à l'essayer sur l'ordinateur et sur l'iPhone.

- [x] Une seule vue : titre, tags et texte défilent ensemble ; l'ancien aperçu (`POST /notes/preview`) n'existe plus. Le serveur met le texte en forme en attendant le script. Test `l_editeur_est_une_seule_vue` (page, script sans `eval`, icônes du menu dans le sprite).
- [x] Menu `/` : texte, titres 1 à 3, listes à puces, numérotées et à cocher, tableau, citation, séparateur, bloc de code, lien, image, fichier, date du jour ; filtre à la frappe, `↑` `↓` `Entrée`, `Échap` le ferme. Vu dans le navigateur (instance locale), au clavier, en largeur ordinateur et téléphone, thèmes clair et sombre.
- [x] Raccourcis Markdown pendant la frappe (`##`, `-`, `[]`, `**gras**`…), `Entrée` qui continue une liste et en sort sur une ligne vide, retour arrière qui rend un titre en texte, annuler. Vu dans le navigateur.
- [x] Tableau : `Tab` d'une cellule à l'autre, ligne ajoutée au bout, barre pour ajouter ou retirer ligne et colonne ; un « | » tapé dans une cellule est échappé dans le Markdown. Vu dans le navigateur.
- [x] Lien : barre de mise en forme sur une sélection, `Ctrl+K`, recherche des notes et fichiers (`/cmd/suggest`), fiche Ouvrir / Modifier / Retirer. Case à cocher cliquée : `- [x]` dans le Markdown. Vu dans le navigateur.
- [x] Collage : du Markdown collé devient des blocs ; une image collée part dans les fichiers de l'espace et s'affiche dans la note. Vu dans le navigateur.
- [x] `Échap` sort de l'éditeur, puis `/` ouvre la barre de commandes (ProseMirror retenait `Échap` : corrigé). Vu dans le navigateur.
- [x] Aucune erreur dans la console, donc rien de bloqué par la CSP (menus placés par une feuille construite, pas de style en ligne).
- [x] Aller-retour Markdown -> éditeur -> Markdown identique sur titres, listes, cases, tableaux alignés, code, liens, images (script de vérification lancé en local, pas versionné). Différences connues, sans effet sur le rendu : des échappements en plus (`\[`), un retour à la ligne simple devient une espace (l'aperçu l'affichait déjà ainsi), `_italique_` devient `*italique*`. Elles n'apparaissent qu'à la première modification d'une ancienne note.
- [ ] Essayé sur l'iPhone (clavier, menu `/` au toucher, sélection et barre de mise en forme sous le menu d'iOS).
- [ ] Lighthouse de la page éditeur sur le serveur réel. En local : `editor.js` pèse 100,7 Ko en brotli (CodeMirror : 96,9 Ko), page éditeur environ 155 Ko de HTML + CSS + JS, sous la cible de 250 Ko.
- Limites : le code n'est pas coloré pendant l'édition (il l'est dans le rendu du serveur) ; pas de bloc dépliable ni d'encadré (Notion en a, le Markdown non) ; une entité HTML rare (`&hearts;`) reste écrite telle quelle dans l'éditeur.

## Mesures de performance

### Sur le serveur réel

Le 11 novembre 2026, via Cloudflare. Lighthouse en mode mobile (Moto G Power émulé, 4G lente simulée) : version 13.5 dans Chrome, fenêtre Invité, pour les pages connectées ; Lighthouse 12 en ligne de commande pour la page de connexion.

| Mesure | Cible | Mesuré |
| --- | --- | --- |
| Poids d'une page hors éditeur (HTML + CSS + JS, compressés) | < 60 Ko | 42 Ko sur `/login` (HTML 2 Ko, CSS 15 Ko, htmx 17 Ko, `app.js` 7 Ko) ; plus la police, 35 Ko |
| Poids de la page éditeur | < 250 Ko | 157 Ko de HTML + CSS + JS, 240 Ko avec les deux polices (mêmes fichiers mesurés en local) |
| Temps de réponse serveur d'une page | < 20 ms | 0,5 ms (`/login`, 20 requêtes depuis le conteneur, un pic à 3,4 ms) |
| Score Lighthouse Performance (mobile) | ≥ 95 | dashboard 98, 99, 99 ; notes 100 ; agenda 100 ; éditeur 99 ; connexion 97 à 99 |
| Mémoire du binaire au repos | < 50 Mo | 7,6 Mo (`systemctl show dashu -p MemoryCurrent`) |
| Taille de l'image Docker | < 30 Mo | 7 Mo (CI) |

Une première mesure du dashboard, dans le profil Chrome habituel avec ses extensions, donnait environ 94 : les extensions ajoutent du travail au chargement et faussent le temps de blocage.

### En local

Mesures du 10 novembre 2026, avant les ajouts qui ont fait passer `app.js` de 3 à 7 Ko. Binaire `release` (LTO) sous Windows 11, base de test, 200 requêtes par page. Ce ne sont pas les conditions de la spec (homelab, Cloudflare, 4G) : elles donnent un ordre de grandeur.

| Mesure | Cible | Mesuré en local |
| --- | --- | --- |
| Poids d'une page hors éditeur (HTML + CSS + JS, brotli) | < 60 Ko | 34 à 36 Ko, dont htmx 17 Ko, CSS 12 Ko, `app.js` 3 Ko |
| Poids de la page éditeur | < 250 Ko | 149 Ko, dont CodeMirror 114 Ko |
| Temps de réponse serveur d'une page | < 20 ms | 3 à 6 ms en moyenne selon la page |
| Score Lighthouse Performance (mobile) | ≥ 95 | 98 (dashboard), 100 (notes), 100 (agenda), 98 (éditeur) |
| Mémoire du binaire | < 50 Mo | 22 Mo au démarrage, 34 Mo après 2 000 requêtes |
| Taille de l'image Docker | < 30 Mo | non mesurée ; le binaire fait 15,6 Mo et l'image ne contient que lui |

Hors cible mais téléchargés : la police de l'interface (36 Ko) et le sprite d'icônes (2 Ko). La police de l'éditeur (40 Ko) n'est chargée que par les pages qui affichent du code.

Moyens imposés par la spec : compilation `release` avec LTO (fait), empreinte dans le nom des fichiers statiques et cache d'un an (fait, testé), compression brotli/gzip (fait), CodeMirror uniquement sur la page éditeur (fait), SQLite en mode WAL (fait).

## Dossiers : avancement

Demandé par Rémi le 13 novembre 2026, cahier des charges dans `SPEC.md` (« Dossiers »). Il revient sur la décision du 11 novembre (fichiers sans dossiers). Tout est vérifié par les tests d'intégration (`tests/dossiers.rs`, 14 tests), dans le navigateur sur une instance locale, puis **sur le serveur** : en service depuis les PR #30 et #31, Rémi l'a essayé sur `app.dashu.dev` le 15 novembre 2026, depuis son iPhone et son ordinateur, et tout marche.

- [x] La racine de Fichiers montre un dossier par espace (pas les archivés) et Temporaire ; renommer un espace renomme son dossier. Test `la_racine_montre_les_espaces_et_temporaire`.
- [x] Un dossier se crée dans un espace et dans un dossier ; deux voisins ne portent pas le même nom (« Math » et « math », « Économie » et « économie »). Test `des_dossiers_et_des_sous_dossiers` (avant le 26 novembre 2026 : `des_dossiers_sur_trois_niveaux_au_plus`, qui refusait un troisième niveau ; la limite est maintenant de cinq niveaux, voir « Dossiers : cinq niveaux »).
- [x] Un fichier envoyé depuis un dossier y arrive ; sa copie convertie aussi, et « Remplacer l'original » lui donne le dossier de l'original. Test `un_fichier_envoye_dans_un_dossier_y_arrive_avec_sa_copie`.
- [x] Temporaire montre un fichier déposé dans Outils ; la fenêtre « Ranger » le garde dans le dossier choisi. Test `temporaire_puis_range_dans_un_dossier`.
- [x] Le sélecteur de l'éditeur, à côté des tags, propose la racine et les dossiers du premier niveau de l'espace de la note ; une note sans choix est à la racine. Test `le_selecteur_de_l_editeur_range_la_note`. Vu dans le navigateur : le choix met à jour le sélecteur sans recharger l'éditeur.
- [x] « Voir plus… » ouvre la fenêtre « Ranger » (tous les espaces, dossiers et sous-dossiers) ; un dossier d'un autre espace y déplace la note, qui s'ouvre dans cet espace. Test `voir_plus_range_dans_un_autre_espace`. Vu dans le navigateur.
- [x] Une note rangée apparaît dans son dossier de Fichiers ; l'onglet Notes la montre dans la section de son dossier du premier niveau. Test `une_note_rangee_se_voit_dans_fichiers_et_dans_notes`.
- [x] Supprimer un dossier non vide : avertissement, puis « Transférer » (tout monte d'un niveau, un nom pris devient « Exercices (2) ») ou « Tout supprimer » (notes, fichiers, disque compris, sous-dossiers) ; sans choix, refus. Test `supprimer_un_dossier_vide_ou_non`. Vu dans le navigateur.
- [x] Un second compte ne voit, ne remplit, ne renomme ni ne supprime les dossiers du premier ; ranger dans un dossier d'un autre espace que celui demandé est refusé. Test `un_autre_compte_ne_touche_pas_aux_dossiers`.
- [x] Supprimer un espace en gardant son contenu emmène ses dossiers (« MATH (2) » si le nom est pris). Test `supprimer_un_espace_emmene_ses_dossiers`. L'API range une note qui change d'espace à la racine du nouveau. Test `l_api_range_a_la_racine_du_nouvel_espace`.
- [x] Déplacer un dossier entier (ajouté le même jour) : avec ses notes, ses fichiers, ses sous-dossiers et ses conversions en cours, vers un autre dossier ou un autre espace ; pas dans lui-même, ni dans un de ses sous-dossiers, ni à côté d'un homonyme. Test `deplacer_un_dossier_entier`. Vu dans le navigateur. Depuis le 26 novembre 2026, un dossier qui a des sous-dossiers va aussi dans un dossier, tant que l'ensemble tient dans cinq niveaux (voir « Dossiers : cinq niveaux »).
- [x] Glisser-déposer dans l'onglet Fichiers (ajouté le même jour) : un fichier, une note ou un dossier lâché sur un dossier, le dossier d'un espace ou un pas du fil d'Ariane y est rangé ; des fichiers de l'ordinateur lâchés sur un dossier y arrivent. Test `glisser_deposer_dans_l_onglet_fichiers` (adresses et cibles dans la page, rangements). Vu dans le navigateur à la souris (note, dossier, fichier sur le fil d'Ariane) ; le dépôt de fichiers de l'ordinateur sur un dossier, par un événement simulé (l'automatisation ne glisse pas un vrai fichier du bureau).
- [x] « Nouvelle note » dans le dossier d'un espace et dans un dossier (ajouté le même jour) : la note naît dans le dossier ouvert. Test `creer_une_note_depuis_fichiers`. Vu dans le navigateur.
- [x] Aucune erreur dans la console (rien de bloqué par la CSP) ; largeur téléphone sans défilement horizontal.
- [x] Essayé sur le serveur, depuis l'iPhone et l'ordinateur (Rémi, 15 novembre 2026). Au doigt, le glisser-déposer de Safari n'est pas visé : la fenêtre « Ranger » fait la même chose.
- Migration 0013 (`folders`, `folder_id` sur `notes`, `files` et `uploads`). Les tests existants ont été adaptés là où Perso montrait la liste des fichiers (`/files?dossier=espace`).

## Espaces partagés : avancement

Demandé par Rémi le 16 novembre 2026, cahier des charges dans `SPEC.md` (« Espaces partagés »). Tout est vérifié par les tests d'intégration (29 tests dans `tests/espaces_partages_membres.rs`, `_notes.rs`, `_taches.rs` et `_fichiers.rs`). La partie visible a été essayée dans le navigateur, sur une instance locale avec deux comptes : invitation, acceptation, page Membres, note commune et garde-fou de version, en taille ordinateur et téléphone, sans erreur bloquée par la CSP. En service sur le serveur (version 61c8738), **pas encore essayé avec un second compte réel**.

- [x] Le propriétaire invite un compte existant ; une adresse sans compte ou non autorisée, soi-même, un membre, un doublon, Perso et un espace archivé sont refusés, sans rien créer. Tests `inviter_puis_accepter`, `refus_d_invitation_sans_rien_creer`.
- [x] L'invité voit l'invitation en haut de Réglages ; accepter ajoute l'espace à son île (« Partagé par … »), refuser la fait disparaître, le propriétaire peut l'annuler ; l'invitation d'un autre compte répond 404. Tests `inviter_puis_accepter`, `refuser_et_annuler_une_invitation`, `invitation_d_un_autre_compte`. Vu dans le navigateur.
- [x] Accepter au-delà de 8 espaces est refusé. Test `limite_de_huit_espaces`.
- [x] Un membre voit, crée, modifie, range et supprime les notes, fichiers, dossiers et tâches de l'espace ; un espace non partagé répond 404. Tests `le_membre_lit_modifie_epingle_et_deplace`, `les_membres_partagent_les_taches`, `un_membre_voit_telecharge_et_previsualise`, `un_membre_renomme_range_et_supprime`, `un_membre_envoie_dans_l_espace_partage`, `les_dossiers_sont_communs`, `un_espace_non_partage_repond_404`, `un_dossier_non_partage_est_refuse`.
- [x] Les tags sont communs ; deux tags de même nom ne s'affichent qu'une fois, sur une note comme sur un fichier. Tests `tags_de_meme_nom_communs`, `deux_tags_de_meme_nom_n_en_font_qu_un`.
- [x] Les agendas et Temporaire d'un membre restent invisibles aux autres. Tests `un_agenda_de_bob_reste_invisible_a_alice`, `le_temporaire_reste_a_son_auteur`.
- [x] Un membre ne renomme, n'archive, ne supprime l'espace ni n'invite (403). Test `un_membre_ne_gere_pas_l_espace`. La suppression ne transfère le contenu que vers un espace du propriétaire. Test `le_transfert_n_accepte_que_les_espaces_du_proprietaire`.
- [x] Quitter ou être retiré coupe l'accès à la requête suivante, laisse le contenu, ramène ses agendas dans son Perso, révoque ses liens de partage et remet son espace « moment » au défaut. Tests `quitter_un_espace`, `retirer_un_membre`, et pour la suppression `supprimer_un_espace_partage_en_gardant_le_contenu`, `supprimer_un_espace_partage_avec_son_contenu`.
- [x] Un membre qui a déjà un espace du même identifiant ouvre le partagé à sa propre adresse (`/e/ecole-2/`). Test `inviter_puis_accepter`.
- [x] Le Perso d'un membre réunit le contenu de l'espace partagé ; l'API et `/open` le trouvent aussi ; le tableau de bord d'un espace partagé est commun. Tests `le_membre_lit_modifie_epingle_et_deplace`, `open_trouve_les_notes_des_espaces_partages`, `l_api_voit_les_espaces_partages`, `un_membre_modifie_le_tableau_de_bord_partage`.
- [x] Un enregistrement de note sur une version dépassée est refusé (409) sans rien écraser ; l'indicateur d'état le dit. Test `numero_de_version_contre_les_ecrasements`. Vu dans le navigateur : la base garde le texte de l'autre, l'indicateur affiche « Modifiée ailleurs entre-temps ». Il a fallu corriger l'éditeur, qui remplaçait ce message par « Échec de l'enregistrement ».
- [x] Liens de partage : tout membre voit et révoque ceux de l'espace ; un lien ne sert plus un fichier dont l'espace n'est plus accessible à son créateur (fichier rangé dans l'espace privé d'un autre membre). Tests `un_membre_voit_et_revoque_un_lien_d_alice`, `un_lien_ne_sert_plus_un_fichier_sorti_de_l_espace_partage`.
- [ ] Essayé sur le serveur, avec un second compte réel.
- Migration 0016 (`space_members`, `space_invitations`, vue `space_access`, `notes.revision`). La colonne `user_id` des contenus garde l'auteur ; l'accès passe par l'espace. Une centaine de requêtes ont changé de filtre ; restent par compte les agendas, Temporaire, les envois en cours et les conversions.

## Notes en temps réel : avancement

Demandé par Rémi le 16 novembre 2026, cahier des charges dans `SPEC.md` (« Notes en temps réel »). Le serveur est vérifié par les tests d'intégration (`tests/notes_direct.rs`, 8 tests sur un vrai serveur local avec un vrai client WebSocket, et un test de l'origine dans `src/notes/live.rs`). L'éditeur a été essayé dans le navigateur, sur une instance locale, avec la même note ouverte dans deux onglets. En service sur le serveur (version 61c8738), **pas encore essayé** à travers le tunnel Cloudflare et Tailscale.

- [x] Ce qu'un onglet tape apparaît dans l'autre dans la seconde. Vu dans le navigateur. Deux ajouts au même endroit au même moment (l'envoi du premier retardé exprès de 1,5 s) : les deux onglets finissent avec le même texte, les deux ajouts gardés, et la base l'enregistre. Tests `les_etapes_sont_numerotees_et_diffusees` (numérotation, version dépassée ignorée, page arrivée en retard).
- [x] Le curseur de l'autre s'affiche avec son prénom et sa couleur, et suit le texte ; ses avatars sont en haut de la note. Vu dans le navigateur. Le nom et la couleur viennent du profil, jamais de la page. Test `curseurs_titre_et_presents_viennent_du_serveur`.
- [x] Le titre suit en direct. Test `curseurs_titre_et_presents_viennent_du_serveur`.
- [x] Seul le Markdown de la dernière version est enregistré ; l'API le lit ; l'indicateur affiche « Enregistré à » dans les deux onglets. Test `seule_la_derniere_version_est_enregistree`. Vu dans le navigateur.
- [x] Coupure courte : la session est retrouvée (test `une_reconnexion_retrouve_la_session`). Coupure longue (serveur arrêté puis relancé) : le texte tapé pendant la coupure est enregistré par le repli classique, avec le garde-fou de version. Vu dans le navigateur. Cet essai a montré un trou, corrigé : quitter la page pendant une coupure perdait ce qui n'était pas parti, et le repli (`sendBeacon`) part maintenant.
- [x] Sans WebSocket (pas de réponse en 4 secondes, navigateur trop ancien, note trop fréquentée), l'éditeur enregistre comme avant. C'est le même chemin que le repli ci-dessus, et les tests de l'enregistrement classique passent toujours.
- [x] Refus sans session, d'une autre origine (dont `dashu.dev`), sans en-tête `Origin`, ou sur une note inaccessible ; un membre retiré perd le canal à son envoi suivant, ou au signe de vie suivant (30 s au plus). Tests `refus_sans_session_d_une_autre_origine_ou_sans_acces`, `un_membre_retire_perd_le_canal`, `une_note_supprimee_ferme_la_session`, `origine_de_dashu_seulement`.
- [x] Une note modifiée par l'API pendant l'édition n'est pas écrasée : les présents voient « Modifiée ailleurs entre-temps ». Test `une_modification_exterieure_n_est_pas_ecrasee`.
- [x] Ctrl+Z n'annule que ses propres modifications. Vu dans le navigateur (une saisie annulée, celle de l'autre onglet gardée).
- [x] Aucune erreur bloquée par la CSP : `connect-src 'self'` laisse passer la WebSocket de la même adresse.
- [ ] Essayé sur le serveur, à travers le tunnel Cloudflare et Tailscale, avec deux comptes réels et sur l'iPhone. À vérifier en particulier : que Tailscale transmet l'hôte d'origine (sinon l'origine est refusée et l'éditeur reste en enregistrement classique, sans rien perdre).
- Dépendances : `prosemirror-collab` 1.3.1 côté éditeur (justifié dans le README), fonction `ws` d'axum côté serveur ; `tokio-tungstenite` et `futures-util` pour les tests seulement. Aucune migration : les étapes ne vivent qu'en mémoire.

## Événements et Google Agenda : avancement

Demandé par Rémi le 17 novembre 2026, cahier des charges dans `SPEC.md` (« Événements et Google Agenda »). Vérifié par les tests (`tests/agenda_evenements.rs`, 7 tests, dont 4 contre un faux Google local qui imite l'échange du code, l'adresse du compte et l'API Agenda ; 2 tests unitaires dans `src/calendar/google.rs`) et dans le navigateur sur une instance locale, sans le vrai Google. En service sur le serveur (version 61c8738), essayé avec le vrai Google le 23 novembre 2026.

- [x] Créer, modifier, supprimer un événement depuis l'Agenda (« Nouvel événement »), en heures ou sur la journée entière ; titre vide, date invalide, fin avant le début, heure manquante, espace d'un autre compte refusés (422, ce qui a été tapé reste). Tests `creer_modifier_supprimer_un_evenement`, `un_formulaire_invalide_est_refuse`. Vu dans le navigateur.
- [x] L'événement apparaît dans l'Agenda (cliquable), les widgets Calendrier et Prochains cours, Perso, la barre de commandes et l'API ; il reste à son auteur, même dans un espace partagé (404 pour les autres) ; il revient dans le Perso d'un membre qui quitte l'espace. Test `un_evenement_reste_a_son_auteur`. Tout l'agenda lit une vue `agenda_items` (flux iCal et événements de dashu).
- [x] Relier Google Agenda : `state` vérifié, PKCE, permission « agenda » exigée (décochée chez Google : refusé), jeton chiffré en base, adresse affichée ; déconnecter retire la permission chez Google. Test `relier_google_agenda`.
- [x] Un événement coché arrive dans Google Agenda (heures avec le fuseau de Paris), suit ses modifications et sa suppression. Test `un_evenement_suit_dans_google_agenda`.
- [x] Google indisponible : l'événement est marqué en attente (formulaire et Réglages le disent), et part au passage suivant (toutes les cinq minutes). Une modification faite pendant un envoi n'est pas perdue (compteur de changements). Test `google_indisponible_puis_reprise`.
- [x] Pas de doublon quand l'agenda Google est aussi importé en iCal (UID `<id>@google.com`). Test `un_evenement_suit_dans_google_agenda`.
- [x] Essai réel sur le serveur avec le vrai Google, après avoir activé **Google Calendar API** dans le projet Google de dashu (README, « Créer les identifiants Google », étape 5). Fait par Rémi le 23 novembre 2026 : API activée, agenda relié depuis Réglages, l'événement créé dans dashu arrive dans Google Agenda.
- Migration 0017 (`events`, `google_accounts`, `google_deletions`, vue `agenda_items`). Dépendances : `ring` et `base64` en direct (déjà tirées par rustls et axum), fonction `json` de reqwest. Le champ de date et d'heure suivent maintenant le style des autres champs (16 px sur écran tactile, sinon iOS zoome).

## Connecteur Claude et API complète : avancement

Demandés par Rémi le 20 novembre 2026, cahiers des charges dans `SPEC.md` (« Connecteur Claude (MCP) » et « API complète et corbeille »), livrés une PR par étape.

**Étape 1, jetons par compte** (23 novembre 2026). Vérifiée par les tests (`tests/jetons.rs`, 5 tests ; `tests/api.rs` ; tests unitaires de `src/auth/tokens.rs`) et dans le navigateur, sur une instance locale : carte Connexions, jeton créé et copié, appel de l'API avec lui depuis la page. En service sur le serveur ; pas encore essayée en vrai.

- [x] Réglages › Connexions crée un jeton (nom, durée de 30 jours, 90 jours ou 1 an), l'affiche une fois avec un bouton Copier et n'en garde que l'empreinte SHA-256 ; un nom vide ou trop long, une durée inconnue ou un 21e jeton sont refusés. Tests `un_jeton_s_affiche_une_fois_et_seule_son_empreinte_est_gardee`, `nom_vide_duree_inconnue_et_vingt_et_unieme_jeton_refuses`.
- [x] Un jeton agit sur `/api/v1` au nom de son compte : ses espaces et les espaces partagés rejoints, 404 ailleurs. Test `un_jeton_agit_au_nom_de_son_compte`.
- [x] Jeton révoqué, expiré (toujours listé, « expiré », à supprimer), « Tout révoquer » ou compte retiré de `ALLOWED_EMAILS` : 401 à la requête suivante ; un autre compte ne révoque pas le jeton (404). Test `revoque_expire_tout_revoquer_ou_compte_retire_coupent_l_acces`.
- [x] `API_TOKEN` d'Hermès marche comme avant (tous les tests de `tests/api.rs`). Sans `API_TOKEN`, l'API n'est plus désactivée : elle n'accepte que les jetons personnels (test `sans_api_token_seuls_les_jetons_personnels_ouvrent_l_api`).
- Dernière utilisation notée au plus une fois par minute, affichée dans la carte. Les logs disent qu'un jeton a été créé ou révoqué (compte et nom), jamais le jeton.
- Migration 0018 (`access_tokens`). La colonne `grant_id` servira à l'étape 3 (OAuth).

**Étape 2, route `/mcp`** (23 novembre 2026). Vérifiée par les tests (`tests/mcp.rs`, 6 tests). En service sur le serveur. **Pas encore essayée avec un vrai Claude Code.**

- [ ] Claude Code se branche avec un jeton personnel, liste les outils et les appelle. Le protocole est vérifié par les tests (`initialize`, notification `notifications/initialized` en 202, `ping`, `tools/list`, `tools/call`) ; reste l'essai avec Claude Code lui-même (commande donnée par la carte Connexions).
- [x] Chaque outil suit les règles et les limites de l'API : ils appellent les mêmes fonctions (`src/api/mod.rs`, séparées de leurs routes pour cela). Une erreur de saisie (espace inconnu, titre trop long, date invalide, argument manquant, période de plus de 62 jours) revient en résultat d'erreur lisible. Tests `les_outils_font_ce_que_fait_l_api`, `une_erreur_de_saisie_revient_en_resultat_lisible`, `un_jeton_n_agit_que_sur_son_compte`.
- [x] Sans jeton, avec `API_TOKEN` ou un cookie de session : 401 et `WWW-Authenticate` ; `Origin` étranger : 403 ; lot JSON-RPC, JSON illisible, méthode ou outil inconnus : erreur JSON-RPC propre ; `GET /mcp` : 405. Test `refus_du_protocole`.
- [x] Les annotations (lecture, écriture, destruction) et les instructions du serveur sont présentes. Test `initialisation_et_liste_des_outils`.
- [x] Une note modifiée par MCP pendant qu'on l'édite n'est pas écrasée (l'éditeur reçoit 409, « Modifiée ailleurs »). Test `une_note_modifiee_par_mcp_pendant_l_edition_n_est_pas_ecrasee`.
- La carte Connexions donne, à la création d'un jeton, la commande `claude mcp add` prête à coller. Limite de 60 appels d'un coup par jeton puis un par seconde (tower_governor, compteur par empreinte du jeton) ; 15 Mo par requête.
- Protocole écrit à la main (JSON-RPC avec serde), sans SDK, comme le prévoit la spec. Versions acceptées : 2025-06-18, 2025-03-26, 2024-11-05.

**Étape 3, OAuth pour claude.ai et l'iPhone** (23 novembre 2026). Vérifiée par les tests (`tests/oauth.rs`, 10 tests qui jouent le flux complet ; tests unitaires de `src/oauth/mod.rs`) et dans le navigateur sur une instance locale : page « Autoriser », puis retour vers une autre origine (`127.0.0.1`) avec le code et le `state`, sans blocage de la CSP. En service sur le serveur, et **branchée sur le vrai claude.ai** (voir plus bas).

- [x] Les deux documents `/.well-known/` sont servis et pointent vers `BASE_URL` (et la variante `/.well-known/oauth-protected-resource/mcp`) ; `/mcp` sans jeton répond 401 avec leur adresse. Test `documents_de_decouverte`.
- [ ] Depuis claude.ai : ajout du connecteur, connexion, autorisation, puis outils dans claude.ai et l'app iPhone ; Claude Code sans jeton collé. Le parcours est joué de bout en bout par le test `de_l_enregistrement_aux_outils` (enregistrement, connexion qui revient à l'autorisation, page « Autoriser », code, jetons, `/mcp`) ; reste l'essai réel.
  - Le 4 décembre 2026 : le connecteur « dashu » de claude.ai est ajouté et autorisé ; depuis une session Claude Code reliée à claude.ai, il liste les outils et `lister_espaces` répond (lecture seule). Restent l'app iPhone et une écriture.
- [x] Un second compte branche son propre Claude et ne voit que ses espaces. Test `un_second_compte_branche_son_propre_claude`.
- [x] Refusés : adresse de retour hors de Claude à l'enregistrement, client ou adresse de retour inconnus (page d'erreur, jamais de redirection), PKCE absent, en `plain` ou faux, ressource étrangère, code réutilisé, expiré, d'un autre client ou d'une autre adresse de retour, jeton OAuth présenté à `/api/v1`, consentement sans jeton CSRF. Tests `enregistrement_limite_aux_adresses_de_claude`, `autorisation_stricte`, `refuser_renvoie_une_erreur_a_claude`, `de_l_enregistrement_aux_outils`.
- [x] Un jeton de renouvellement réutilisé révoque toute l'autorisation ; un autre client ne le renouvelle pas ; un compte retiré de `ALLOWED_EMAILS` ne renouvelle plus. Tests `un_jeton_de_renouvellement_reutilise_revoque_tout`, `un_compte_retire_ne_renouvelle_plus`.
- [x] Révoquer dans Réglages › Connexions (ou « Tout révoquer ») coupe Claude à la requête suivante ; un autre compte ne révoque pas (404) ; Claude peut se déconnecter par `/oauth/revoke`. Tests `revoquer_dans_reglages_coupe_claude`, `claude_se_deconnecte_par_la_revocation`.
- La page « Autoriser » a sa propre CSP : son formulaire ne peut partir que vers l'origine de l'adresse de retour de cette demande-là. La demande en attente est gardée dans la session (10 minutes), jamais dans l'adresse ; la connexion par mot de passe ou par Google y revient.
- Migration 0019 (`oauth_clients`, `oauth_codes`, `oauth_grants`, et un déclencheur qui efface les jetons d'accès d'une autorisation supprimée). Ménage à chaque échange de jeton (codes, jetons d'accès et autorisations expirés) et à chaque enregistrement (clients jamais autorisés depuis 24 heures).
- À vérifier à l'essai réel (étape 3) : que Cloudflare ne pose pas de défi anti-robot sur `/mcp`, `/.well-known/` et `/oauth/` ; et que la fenêtre ouverte par claude.ai revient bien (dashu envoie `Cross-Origin-Opener-Policy: same-origin` sur ses pages, ce qui coupe le lien avec la fenêtre qui l'a ouverte ; si claude.ai en dépendait, il faudrait l'assouplir sur les pages du parcours).

**Étape 4, corbeille** (23 novembre 2026). Vérifiée par les tests (`tests/corbeille.rs`, 8 tests ; les anciens tests de suppression adaptés : ils vérifient maintenant la disparition partout, puis l'effacement depuis la corbeille). En service sur le serveur ; pas encore essayée en vrai.

- [x] Supprimer une note, un fichier, un dossier (avec son contenu) ou un espace, depuis le site, le met dans la corbeille ; il disparaît de partout. Une note : sa page, les listes, la recherche, Perso, le dossier, le filtre par tag, le widget, la barre de commandes (`/open`, suggestions), l'API. Un fichier : sa page, son téléchargement, la liste, la recherche, le widget. Un espace : son adresse, chez le propriétaire et chez les membres, l'API, la recherche de Perso. Tests `une_note_supprimee_disparait_de_partout_puis_revient_a_sa_place`, `un_fichier_supprime_perd_ses_liens_de_partage`, `un_dossier_part_avec_son_contenu_et_revient_avec_lui`, `un_espace_supprime_ne_se_restaure_que_par_son_proprietaire`. La suppression par l'API arrive à l'étape 5.
- [x] La page Corbeille montre qui a supprimé, quand et par où, et dans combien de jours l'élément s'efface ; restaurer remet l'élément à sa place (dossier, tags), à la racine si son dossier n'existe plus, sous un nom libre si le sien a été repris (« Math (2) », « Taff (2) »). Tests ci-dessus et `sans_son_dossier_un_element_revient_a_la_racine`.
- [x] Supprimer définitivement et vider la corbeille : sur le site seulement, avec confirmation ; l'API n'a pas de route pour ça. Test `supprimer_definitivement_et_vider_sur_le_site_seulement`.
- [x] Après 30 jours, l'élément est effacé, fichier du disque compris (vérifié toutes les heures). Test `apres_trente_jours_tout_s_efface`.
- [x] Dans un espace partagé, tout membre voit et restaure ce qui y a été supprimé ; un autre compte reçoit 404 ; un espace supprimé ne se voit et ne se restaure que par son propriétaire. Tests `la_corbeille_d_un_espace_partage_est_commune`, `un_espace_supprime_ne_se_restaure_que_par_son_proprietaire`.
- [x] Les liens de partage d'un fichier supprimé ne marchent plus, même s'il est restauré. Test `un_fichier_supprime_perd_ses_liens_de_partage`. Une note supprimée ferme son canal en direct : le test existant `une_note_supprimee_ferme_la_session` passe toujours (l'accès est refusé dès que la note est dans la corbeille).
- « Remplacer l'original » met l'original dans la corbeille. Les tâches, les événements et les fichiers de Temporaire restent supprimés pour de bon, comme le prévoit la spec pour les deux premiers.
- Migration 0020 : colonnes de la corbeille, espace corbeille par espace (`spaces.trash_of`), vues `space_access` (sans les espaces corbeille ni supprimés), `trash_access` et `agenda_items` (sans l'agenda d'un espace supprimé). Choix technique noté dans `SPEC.md` (« API complète et corbeille », décisions du 23 novembre).

**Étape 5, API des notes, fichiers, dossiers, liens de partage et de la corbeille** (23 novembre 2026). Vérifiée par les tests (`tests/api_contenu.rs`, 7 tests). En service sur le serveur ; pas encore essayée en vrai.

- [x] Chaque ligne du tableau a sa route : notes (ranger dans un dossier, retirer un tag, supprimer, télécharger en Markdown), fichiers (lister et chercher, informations, téléchargement, envoi par morceaux, renommer, ranger, garder de Temporaire, tags, supprimer), liens de partage (créer, lister, révoquer), dossiers (arborescence, créer, renommer, déplacer, supprimer), corbeille (lister, restaurer). Tests : cas normal, élément d'un autre compte (404), saisie invalide (nom vide ou pris, espace inconnu, troisième niveau, durée inconnue, taille trop grande, ni espace ni dossier). Le téléchargement d'une note en PDF passe par la même fonction que le site, mais n'est pas testé ici (il attend le service de conversion).
- [x] Les routes appellent les mêmes fonctions que le site : les handlers des fichiers, dossiers, liens et notes ont été séparés de leur travail (`files::rename_to`, `move_into`, `keep_in`, `open_upload`, `receive`, `folders::create_in`, `rename_to`, `move_to`, `share::create_link`, `revoke_link`, `notes::file_in_folder`, `export::markdown_download`…), sans changement de comportement du site (tous ses tests passent).
- [x] Un fichier envoyé par l'API arrive identique, en morceaux (un morceau hors d'ordre répond 409 avec l'octet où reprendre) ; un fichier téléchargé est servi en pièce jointe, avec la CSP `sandbox`. Test `fichiers_envoi_lecture_rangement_et_suppression`.
- [x] Une suppression par l'API part dans la corbeille, avec le nom du jeton comme trace (« Hermès » pour `API_TOKEN`) ; un membre supprime dans un espace partagé, le propriétaire restaure. Tests `notes_ranger_detaguer_telecharger_supprimer`, `un_membre_supprime_dans_l_espace_partage_et_le_proprietaire_restaure`. Vider et effacer n'ont toujours pas de route (test de l'étape 4).
- [x] Les outils MCP suivent : 16 de plus (29 en tout), dont `envoyer_fichier` et `lire_fichier` jusqu'à 10 Mo en base64 ; suppressions et création de lien marquées destructrices. Test `les_outils_mcp_du_contenu`.
- [x] La commande `dashu` d'Hermès et son skill suivent (fichiers, dossiers, liens, corbeille ; envoi par morceaux) ; la règle « pas de commande pour supprimer une note » devient « une suppression part dans la corbeille », et la confirmation couvre toute suppression et la création d'un lien. Vérifié par une relecture et `python -m py_compile`, pas contre un vrai dashu.
- Chaque appel d'API est journalisé avec le compte, le jeton et l'action (méthode et chemin), jamais le contenu.

**Étape 6, API des conversions** (23 novembre 2026). Vérifiée par les tests (`tests/api_outils.rs`, 3 tests, avec le faux service de conversion des tests du site). En service sur le serveur ; pas encore essayée en vrai.

- [x] Formats possibles d'un fichier, convertir, compresser, suivre une conversion (en file, terminée avec le fichier produit), remplacer l'original par le résultat (l'original part dans la corbeille, avec le nom du jeton). Refus : sortie inconnue ou impossible pour ce type, pages manquantes ; un autre compte reçoit 404 ; sans service de conversion (`WORK_DIR`), les routes répondent 404. Test `formats_convertir_suivre_remplacer`, `sans_service_de_conversion_les_routes_n_existent_pas`.
- [x] Mêmes fonctions que le site : `tools::queue` rend maintenant le numéro de la tâche ; « Remplacer l'original » est devenu `tools::replace_with_result`, partagé (le test du site passe toujours).
- [x] Connecteur Claude : `formats_possibles`, `convertir`, `lister_conversions`, `suivre_conversion`, `remplacer_original` (destructeur). Test `les_outils_mcp_des_conversions`. Hermès : `formats`, `convert`, `jobs`, `job`, `replace` ; skill 1.2.0.

**Étape 7, API des événements et des sources iCal** (23 novembre 2026). Vérifiée par les tests (`tests/api_agenda.rs`, 3 tests ; ceux du site, `tests/agenda_evenements.rs`, passent toujours, Google compris). En service sur le serveur ; pas encore essayée en vrai.

- [x] Créer, lire, modifier (les champs absents restent), supprimer un événement ; il apparaît dans `GET /api/v1/calendar` avec son identifiant (`event`). Refus : titre vide, date invalide, fin avant le début, heure manquante, espace inconnu. Un autre compte reçoit 404. Mêmes fonctions que le site (`events::validate_in`, `insert`, `save`, `remove`), donc même copie dans Google Agenda. Test `evenements_creer_lire_modifier_supprimer`.
- [x] Une source iCal vers une adresse privée, la machine elle-même, un nom local ou en HTTP est refusée ; l'adresse complète n'est jamais redonnée (le domaine seul). Même vérification que Réglages (`settings::add_source`). La première synchronisation part en arrière-plan. Test `sources_ical_adresses_publiques_seulement`.
- [x] Connecteur Claude : `creer_evenement`, `modifier_evenement`, `supprimer_evenement` (destructeur), `lister_sources_agenda`, `ajouter_source_agenda`, `retirer_source_agenda` (destructeur). Test `les_outils_mcp_de_l_agenda`. Hermès : `event-add`, `event-edit`, `event-rm`, `sources`, `source-add`, `source-rm` ; skill 1.3.0. La décision du 17 novembre « pas d'action API pour créer un événement » est remplacée, comme le dit la spec du 20 novembre.

**Étape 8, API des espaces, des membres et des réglages** (23 novembre 2026). Vérifiée par les tests (`tests/api_espaces.rs`, 8 tests ; ceux du site passent toujours) et, pour la commande d'Hermès, sur un vrai dashu local avec deux comptes et une base jetable. En service sur le serveur ; pas encore essayée en vrai.

- [x] Espaces : créer, lire, renommer, couleur, icône, règles automatiques, archiver, désarchiver, supprimer (corbeille, ou en transférant le contenu : le choix est obligatoire). Refus : nom vide, pris ou trop long, couleur ou icône inconnue, 9e espace, Perso archivé ou supprimé. Test `espaces_creer_modifier_archiver_supprimer`, `huit_espaces_au_plus`.
- [x] Membres : voir, inviter, annuler, retirer, quitter ; invitations reçues, accepter, refuser. Un espace d'un autre compte répond 404, une action de propriétaire tentée par un membre 403, même avec une saisie invalide. Un membre ne voit pas les invitations en attente. Test `membres_inviter_accepter_retirer_quitter`.
- [x] Tableau de bord de chaque espace : lire, remplacer, vider, revenir à la disposition par défaut ; commun dans un espace partagé ; un corps sans `layout` est refusé au lieu de tout effacer. Test `tableau_de_bord_d_un_espace`.
- [x] Réglages : prénom, nom, avatar, thème, taille, barre latérale, raccourcis du téléphone, espace « moment ». Tout est vérifié avant la première écriture. Un champ inconnu (`password`, `email`) est refusé. Test `reglages_du_compte`, `ce_qui_protege_le_compte_n_a_pas_de_route`.
- [x] Tâches : changer d'espace (`space` dans `PATCH /tasks/{id}`). Cette ligne du tableau de la spec n'avait pas été faite aux lots précédents. Test `changer_une_tache_d_espace`.
- [x] Mêmes fonctions que le site : les handlers de `src/spaces/mod.rs`, `src/settings/` et `dashboard::move_task` sont séparés de leur travail, sans changement de comportement (tous les tests du site passent).
- [x] Connecteur Claude : 20 outils de plus (60 en tout). Archiver, supprimer, inviter, retirer, quitter, refuser et déplacer une tâche sont marqués destructeurs. Test `les_outils_mcp_des_espaces`.
- [x] Hermès : `space-add`, `space-edit`, `space-archive`, `space-unarchive`, `space-rm`, `members`, `invite`, `invite-cancel`, `member-rm`, `space-leave`, `invitations`, `invitation-accept`, `invitation-decline`, `dashboard`, `dashboard-set`, `settings`, `settings-set`, `avatar-set`, `avatar-rm`, `task-edit --move` ; skill 1.4.0. Chacune jouée contre un dashu local, refus compris. Les commandes des lots 5 à 7 restent vérifiées par une relecture seulement.

**Critères « API » de la spec :**

- [x] Chaque ligne du tableau a sa route et ses tests. Une exception : le téléchargement d'une note en PDF par l'API passe par la fonction du site, mais n'a pas de test d'API (il attend le service de conversion).
- [x] Les actions « Hors de l'API » n'ont pas de route (tests `supprimer_definitivement_et_vider_sur_le_site_seulement`, `ce_qui_protege_le_compte_n_a_pas_de_route`).
- [x] Un fichier envoyé par l'API arrive identique ; un fichier téléchargé est servi en pièce jointe (étape 5).
- [x] Une source iCal vers une adresse privée est refusée (étape 7).
- [x] La commande `dashu` d'Hermès, son skill et les outils MCP couvrent chaque nouvelle route.
- [x] STATUS et README à jour à chaque lot.

**Pour qui reprend :**

- **Où en sont les PR** : lots 1 à 7 fusionnés (#63 à #66, #68 à #70). Lot 8 : PR #71. Tous en service.
- **Reste** : essayer les lots 4 à 8 en vrai, avec Claude (le connecteur claude.ai répond, voir l'étape 3) et Hermès ; la page d'accueil si Rémi le veut.
- **Pièges rencontrés** : `cargo test` échoue sur `arguments_de_pandoc` sous Windows seulement (chemin `/j\gabarit.typst`), sans lien avec ce chantier ; sous Windows, un binaire `target/debug/dashu.exe` lancé bloque la compilation (lancer une copie) ; un long script Python passé en heredoc au shell Bash échoue (l'écrire dans un fichier) ; après une requête SQL nouvelle, `cargo sqlx prepare` sur une base jetable (`DATABASE_URL=sqlite://target/prepare.db`), puis versionner `.sqlx/`.

## Installation simple : avancement

Demandée par Rémi le 23 novembre 2026, cahier des charges dans `SPEC.md` (« Installation simple »), livrée une PR par étape.

**Étape 1, binaires publiés** (24 novembre 2026). Vérifiée par la CI de la branche (run 45354327899), par le test `tests/version.rs`, puis par la première publication après la fusion (run 45400215372 sur `v1`, commit 3316ca1) et par la bascule du serveur.

- [x] `LICENSE` contient l'AGPL-3.0 (texte officiel), `Cargo.toml` la déclare (`AGPL-3.0-or-later`), le README le dit.
- [x] `dashu version` affiche « dashu 1.0.0 <commit> » ; le commit vient de `DASHU_COMMIT` à la compilation, « inconnu » sinon. Test `version_affiche_la_version_et_le_commit` ; en CI, le binaire de l'archive affiche bien le commit du push.
- [x] Un push sur `v1` crée ou remplace la pré-version `canal-v1` : archives x86_64 (10,8 Mo) et aarch64 (10,1 Mo), `SHA256SUMS`. Archive x86_64 retéléchargée depuis l'adresse publique : l'empreinte correspond.
- [x] Un tag `vX.Y.Z` crée une version (canal stable) : `v1.0.0`, le 24 novembre (run 45405233082), marquée « dernière version » ; `releases/latest/download/…` sert ses archives (empreinte de l'archive aarch64 vérifiée), et les images `:1.0.0` et `:latest` se lisent sans identifiant.
- [x] Le binaire aarch64 est compilé sur un runner ARM, statique (`file` : « ARM aarch64, statically linked »), et son image répond à `/health` et `/login`.
- [x] L'image `ghcr.io/moreauremi/dashu:v1` existe pour amd64 et arm64 (une image par architecture, réunies sous un même nom). Construites et testées en CI : 10 Mo (x86_64) et 21 Mo (aarch64), sous les 30 Mo. Rendue publique le 24 novembre : son manifeste se lit sans identifiant (amd64 et arm64).
- [x] Le binaire musl mesuré contre le binaire compilé, le 24 novembre, sur le serveur, `/login` interrogé 20 fois depuis le conteneur (commande du README, « Mise à jour ») :

  | | Compilé sur place (glibc) | Téléchargé (musl) |
  | --- | --- | --- |
  | Médiane | 0,55 ms | 0,66 ms |
  | Moyenne | 0,56 ms | 0,93 ms |
  | Pire | 0,70 ms | 3,3 ms (la première requête après le démarrage : 2,7 ms) |
  | Mémoire | 10,4 Mo (après 11 min) | 5,8 Mo (juste après le démarrage) |

  Environ 0,1 ms de plus en médiane, attendu avec musl (allocateur de mémoire plus simple) ; plus de 20 fois sous la cible de 20 ms. Binaire téléchargé gardé. La mémoire est à remesurer après quelques heures de marche pour une comparaison juste.
- Un test unitaire, `tools::worker::tests::arguments_de_pandoc`, échoue sous Windows (chemins Linux assemblés avec `\`) ; il passe sur la CI Linux. Sans rapport avec cette étape.

**Étapes 2 et 3, installateur et mise à jour par binaires** (24 novembre 2026), dans la même PR. Vérifiées par la CI de la branche (run 45370369395), qui installe dashu pour de vrai sur une machine x86_64 et une machine ARM avec l'archive qu'elle vient de construire (`tests/deploy/installation.sh`) : questions dans un terminal simulé (`tests/deploy/repondre.py`), connexion, relance, mises à jour, retour arrière, menu. **Pas encore essayé sur une Debian neuve, ni sur le serveur.**

- [x] Sur une Debian 13 neuve, `curl … | sudo bash` installe dashu en posant les questions, sans rien compiler : essayé le 24 novembre sur un conteneur LXC tout neuf du Proxmox (`dashu-test`, version 1.0.0 du canal stable), en plus des machines Ubuntu de la CI. Trois défauts vus à cet essai, corrigés depuis : des avertissements de langue d'apt et de perl sur une machine neuve, Tailscale qui reliait la machine sous le nom `dashu` (pris par le vrai serveur), et le menu qui ne redonnait pas le code après un changement d'accès. Le test de la CI a aussi trouvé que « Changer l'accès » arrêtait le script en erreur sans Google configuré ; corrigé.
- [ ] Chaque mode d'accès marche de bout en bout. Le mode local est vérifié en CI et sur le conteneur de test (joignable seulement depuis le réseau de la maison, comme prévu) ; Tailscale essayé sur le conteneur de test, joint depuis un PC du réseau Tailscale ; restent Funnel et Cloudflare.
- [x] Le mot de passe ne s'affiche pas : la CI tape les réponses quand les questions sont posées et vérifie que le mot de passe n'apparaît pas dans ce qui s'affiche. Il passe à dashu par un tube (`printf`, commande interne de bash), jamais en argument ; le jeton du tunnel va dans `/etc/dashu/tunnel.env` (root seulement), lu par l'unité `dashu-tunnel.service`.
- [x] Une archive dont l'empreinte ne correspond pas est refusée, et rien ne change (test « archive abîmée » de la CI).
- [x] Relancé, le script ne touche ni à la base ni à `dashu.env` (empreinte du fichier comparée en CI) ; le menu change le mot de passe (vérifié en CI) ; un changement de configuration qui empêche dashu de démarrer est annulé (`changer_env`, même mécanisme que `dashu-compte`).
- [x] `install.sh <email> <adresse>` marche comme avant (relance sans question en CI) ; `--non-interactif` installe sans question.
- [x] x86_64 et aarch64 : toute la séquence passe sur les deux machines de la CI. Typst est choisi selon l'architecture (archive `aarch64-unknown-linux-musl` vérifiée sur GitHub), mais les conversions ne sont pas installées en CI (600 Mo).
- [x] `tests/deploy/installation.sh` tourne dans la CI, avec une limite de 20 minutes.
- [x] `dashu-update` télécharge, vérifie et installe la version du canal ; « déjà à jour » si rien n'a changé ; une version qui ne démarre pas est remplacée par l'ancienne, base restaurée, et il attend que l'ancienne réponde (vérifié en CI avec une fausse version qui s'arrête aussitôt). Le temps (1 à 2 minutes) est à mesurer sur le serveur.
- [x] `dashu-admin` garde exactement ses six actions ; `status` donne la version du binaire et le mode de mise à jour (vérifié en CI).
- [x] Hermès met à jour dashu comme avant ; son installation lit `/opt/dashu/share` : relancée le 24 novembre depuis l'hôte Proxmox, commande et skill réinstallés, API et `dashu-admin status` vérifiés depuis le compte d'Hermès.
- [x] Le serveur de Rémi est passé aux binaires le 24 novembre : `echo binaire > /etc/dashu/source && dashu-update` a téléchargé `canal-v1` (93d540a), vérifié son empreinte, fait l'instantané de la base (27 notes) et installé le binaire. Avant, deux mises à jour compilées (504a4c5, puis 3316ca1 avec le nouveau `dashu-update`, qui note le commit). Rust et `/opt/dashu/src` restent en place quelques jours, au cas où.
- Trouvé en route : l'ancien `dashu-update` ne vérifiait pas que l'ancienne version répondait après un retour arrière ; c'est corrigé dans les deux modes.

**Étape 4, premier lancement dans le navigateur** (24 novembre 2026). Vérifiée par les tests (`tests/installation.rs`, 7 tests ; tests unitaires de `src/setup.rs`), par la CI de la branche (run 45370406005 : installation, code lu dans ce qu'affiche le script, assistant joué comme un navigateur, relance par re-exec sous systemd, connexion, sur x86_64 et ARM) et dans le navigateur sur une base neuve, sous Windows. **Pas encore essayé avec l'image Docker publiée ni sur une Debian neuve.**

- [x] Sans compte, toute page mène à `/setup` ; l'API, `/mcp` et OAuth répondent 503 en JSON ; sans le bon code, rien ne se crée ; le formulaire final sans code renvoie au code ; les essais sont limités (429 après 5). Tests `sans_compte_tout_mene_au_premier_lancement`, `sans_le_bon_code_rien_ne_se_cree`.
- [x] Le code n'apparaît ni dans la page ni dans une adresse (il se tape dans un formulaire avec jeton CSRF ; `?code=` ne compte pas) ; il change à chaque démarrage (test `le_code_change_a_chaque_demarrage`). Il n'est écrit que dans le journal du service.
- [x] L'assistant crée le compte administrateur, enregistre l'adresse et Google (secret chiffré, vérifié en base), ouvre la session et demande la relance ; après la relance, la configuration vient de la base et le compte se connecte. Test `l_assistant_cree_l_administrateur_et_relance_dashu`. Dans le navigateur : la session a survécu à la relance (tableau de bord de Perso), adresse proposée d'après `location.origin`, adresse de retour Google à jour, aucune erreur de CSP.
- [x] Une fois un compte créé, `/setup` et `/setup/code` répondent 404, l'API reste ouverte. Test `une_fois_un_compte_cree_setup_repond_404`, et en CI.
- [x] Sans `SESSION_SECRET`, le secret est créé une fois (fichier `secret`, 600), gardé au redémarrage ; une variable donnée l'emporte sans toucher au fichier. Test `sans_session_secret_le_secret_est_cree_une_fois`. `dashu-backup` le copie avec la base (relu, pas essayé).
- [x] Une variable d'environnement prime sur la base (adresse, adresses autorisées, Google). Test `l_environnement_prime_sur_la_base`. Tous les tests existants, écrits comme le serveur de Rémi (tout dans l'environnement), passent sans changement.
- [ ] `docker run` de l'image mène au même assistant : à vérifier sur l'image publiée (le binaire est le même que celui testé).
- [x] L'installateur ne pose plus que les questions du système, puis affiche l'adresse et le code (vérifié en CI, le code est lu dans ce qu'il affiche).
- Sous Windows (développement), dashu ne peut pas se remplacer lui-même : après l'assistant, il s'arrête et demande d'être relancé.
- Migration 0021 : `instance_settings`, `allowed_emails`, `users.is_admin` (le plus ancien compte devient administrateur).

**Étape 5, carte Instance dans Réglages** (24 novembre 2026). Vérifiée par les tests (`tests/instance.rs`, 4 tests ; toute la suite passe) et dans le navigateur, sur une instance installée par l'assistant : carte en trois parties, adresse autorisée ajoutée, message « redémarre », liste à jour avant même la relance. En service sur le serveur, en lecture seule (voir ci-dessous).

- [x] La carte n'apparaît que pour l'administrateur ; ses cinq routes répondent 404 aux autres comptes, sans rien changer. Test `seul_l_administrateur_voit_et_change_l_instance`.
- [x] Adresse, Google et adresses autorisées s'y changent, puis dashu se relance ; après la relance, tout vient de la base et une adresse retirée ne se connecte plus. Une valeur de l'environnement s'affiche verrouillée et ne se change pas (message « défini sur le serveur », rien en base, pas de relance). Tests `adresse_google_et_adresses_se_changent_puis_dashu_se_relance`, `l_environnement_verrouille_ses_reglages`.
- [x] Ni sa propre adresse, ni celle de l'API, ni la dernière ne se retirent ; adresse, email ou client Google invalides sont refusés sans relance. Test `garde_fous`.
- [x] Le secret Google n'est jamais réaffiché, ni dans la carte ni dans la page (vérifié par le test), et il est chiffré en base.
- Sur le serveur de Rémi (tout dans `dashu.env`), la carte est en lecture seule : adresse, Google et adresses « définis sur le serveur ». Pour y autoriser une adresse : `dashu-compte basculer`, une fois (voir « Adresses autorisées depuis le site : avancement »).

**Étape 6, page d'accueil** (24 novembre 2026, PR #78 vers `main`). La section Installer de dashu.dev donne la commande du script et l'image Docker, avec le premier lancement et la licence.

- [x] Publiée sur dashu.dev (vérifié en ligne). La publication échouait depuis le 23 novembre : `deploy-pages` ne retrouvait plus le site envoyé dans le même job (« Found 0 artifact(s) »), alors qu'il était bien dans le run. Corrigé en deux jobs, envoi puis publication, comme le modèle de GitHub (PR #81) ; le droit `actions: read` ajouté avant (PR #80) ne suffisait pas.
- [ ] La commande et l'image de la page marchent telles quelles chez un visiteur : la version stable existe (ce qu'elles téléchargent répond) ; reste un essai sur une machine neuve.

## Outils par espace : avancement

Cahier des charges dans `SPEC.md` (« Outils par espace »), demandé par Rémi le 25 novembre 2026. PR 1 (outils par espace) : PR #91 ; PR 2 (1Life) : PR #92. Fusionnées le 26 novembre 2026, en service ; pas encore essayées point par point.

- [x] Registre unique `src/registry.rs` : la barre latérale, `/go`, les réglages et l'API en sont tirés ; la barre du téléphone le suit. Tests unitaires `registre_coherent`, `valeurs_par_defaut_et_reglages`, et test `chaque_outil_du_registre_apparait_partout`, qui parcourt le registre.
- [x] Masquer Fichiers dans École le retire de la barre latérale et de `/go` d'École seulement ; réaffiché, il revient avec ses fichiers. Test `masquer_puis_reafficher_un_outil_sans_rien_perdre`. Notes masqué retire aussi « Nouvelle note » et les raccourcis du téléphone qui en dépendent : `notes_masquees_retirent_aussi_les_raccourcis_qui_en_dependent`.
- [x] Adresse d'un outil masqué : retour à l'accueil de l'espace, message « Cet outil est masqué dans cet espace. » et lien vers les réglages (le message reste 8 secondes au lieu de 4 quand il porte un lien). Test `adresse_d_un_outil_masque_ramene_a_l_accueil`.
- [x] Réglages indépendants d'un espace à l'autre et d'un compte à l'autre, espace partagé compris : `reglages_independants_d_un_espace_et_d_un_compte_a_l_autre`.
- [x] Le dashboard ne se masque pas, un outil inconnu est refusé : `l_accueil_ne_se_masque_pas_et_un_outil_inconnu_est_refuse`. Interrupteur htmx (bloc de l'espace et barre latérale par `hx-swap-oob`) : `interrupteur_htmx_renvoie_le_bloc_et_la_barre_laterale`.
- [x] Migration 0024 (`space_tools`) : elle n'écrit rien, tout reste affiché. Test `la_migration_ne_masque_rien`.
- [x] API : notes créées et listées dans un espace où Notes est masqué ; `GET` et `PUT /api/v1/spaces/{slug}/tools`, refus sans rien écrire. Test `l_api_travaille_sur_un_outil_masque_et_regle_les_outils`. Connecteur Claude : `lire_outils_espace`, `modifier_outils_espace` (62 outils en tout), test `le_connecteur_claude_lit_et_regle_les_outils`. Hermès : `tools`, `tools-set`, skill 1.5.0, vérifiés par une relecture seulement.
- [x] Vu dans le navigateur, sur ordinateur, avec une copie locale du binaire : l'interrupteur s'enregistre, la barre latérale perd Fichiers sans rechargement, `/e/perso/files` ramène à l'accueil avec le message et son lien, aucune erreur dans la console.
- [ ] Sur iPhone, et sur le serveur.

**PR 2, 1Life réservé :**

- [x] Compte non autorisé, ou sans session : 404 sur `/1life`, `/1life/cr`, `/1life/audit`, `/1life/clients`, avec ou sans l'espace dans l'adresse, la même page qu'une adresse inconnue ; 1Life absent des réglages, de `/go` et de la barre latérale ; le formulaire des réglages répond 404. Test `un_compte_non_autorise_recoit_404_partout`.
- [x] `dashu tools grant`, `revoke` et `list`, joués avec le vrai binaire sur la base du test ; compte inconnu, outil non réservé ou inconnu refusés. Test `grant_puis_revoke_par_la_commande`.
- [x] Compte autorisé : 1Life masqué par défaut, affiché dans Taff seulement ; l'accueil, ses trois cartes et les trois pages des modules s'ouvrent. Test `un_compte_autorise_active_1life_par_espace`. Depuis le 26 novembre 2026, Clients n'est plus « Bientôt » (voir « 1Life — Clients ») : le test vérifie que Compte rendu et Audit restent « Module à venir » et que Clients ouvre la liste.
- [x] Aucune route ne donne l'accès ; l'API traite 1Life comme un outil inconnu pour un compte non autorisé. Test `l_api_ne_donne_pas_l_acces_et_traite_1life_comme_un_outil_inconnu`.
- [x] Module Tâches (27 novembre 2026) : quatrième carte « Bientôt », `/1life/taches` en « Module à venir », 404 pour un compte non autorisé. Tests `un_compte_autorise_active_1life_par_espace`, `un_compte_non_autorise_recoit_404_partout`, `cr_et_audit_restent_bientot_et_clients_reste_hors_de_l_api`.
- Migration 0025 (`tool_grants`). Aucune logique métier, aucun nom de client.
- Icône de 1Life (25 novembre 2026) : le logo fourni par Rémi, redessiné comme les icônes Lucide (grille de 24, deux traits ronds sans remplissage), symbole `1life` du sprite, ajouté par `scripts/build-assets.mjs`. Le `npm run build` local s'arrête avant le sprite (paquets ProseMirror absents de `node_modules`) : le symbole a été posé dans `static/icons.svg` à l'identique de ce que produit le script.
- Barre latérale : le logo en icône (`assets::logo_mark`, « H/ » à l'époque, le symbole Morse depuis le 8 décembre 2026), au lieu du mot entier, demandé le même jour. Vu dans le navigateur.
- [x] Sur le serveur : `dashu tools grant` pour le compte de Rémi. Relevé le 4 décembre 2026 par le connecteur claude.ai : l'outil 1Life est autorisé et affiché dans l'espace `taff` (renommé « 1Life »).

## Parcours et espaces : avancement

Cahier des charges dans `SPEC.md` (« Parcours et espaces »), demandé par Rémi le 26 novembre 2026. Cinq lots. Lot 1 : PR #93, fusionnée le 26 novembre 2026, en service ; pas encore essayée en vrai.

**Lot 1, l'espace ne se perd plus :**

- [x] Changer d'espace depuis l'île (htmx) répond par un `HX-Location` qui porte le nouvel espace : `/tools` reste `/tools` mais sur Taff, `/notes?q=…` devient `/e/taff/notes?q=…`. Test `changer_d_espace_emmene_l_onglet`. La fonction est partagée avec la barre de commandes (`spaces::url::hx_location`).
- [x] Dans un dossier, changer d'espace mène à la racine du nouvel espace ; `racine`, `temporaire` et la recherche restent. Test `changer_d_espace_dans_un_dossier_mene_au_nouvel_espace`.
- [x] Vers un outil masqué : l'accueil du nouvel espace, sans message d'erreur. Test `changer_d_espace_vers_un_outil_masque_mene_a_l_accueil_sans_erreur`. Un fichier de Temporaire ramène à l'onglet Outils : `un_fichier_de_temporaire_ramene_a_l_onglet_outils`.
- [x] Créer un espace y fait passer l'onglet, un refus le laisse en place. Test `creer_un_espace_y_emmene_l_onglet`. Archiver, supprimer ou quitter l'espace actif fait aussi passer l'onglet sur un espace qui reste.
- [x] Un espace archivé garde ses fragments et ses écritures (en-tête de l'onglet et session acceptent un archivé). Test `un_espace_archive_garde_ses_fragments_et_ses_ecritures`.
- [x] Un onglet sur un espace disparu : écriture refusée (409, `HX-Redirect: /`, message sur l'accueil), page rabattue sur le dernier espace. Les redirections prennent le préfixe de l'espace reconnu par `Ctx` (`spaces::url::ResolvedSpace`), jamais celui d'un en-tête périmé. Test `un_onglet_sur_un_espace_disparu_n_ecrit_nulle_part`.
- [x] Bandeau d'un espace archivé : « Restaurer » pour le propriétaire seulement, retour sur la page de l'espace. Test `un_membre_ne_voit_pas_le_bouton_restaurer`.
- [x] Un espace archivé se supprime même avec Perso seul en service. Test `un_espace_archive_se_supprime_meme_avec_perso_seul_en_service`.
- [x] Vu dans le navigateur (instance locale, ordinateur) : sur `/e/ecole/tools`, un clic sur Taff dans l'île laisse `/tools` et passe l'onglet sur Taff ; dans le dossier Math d'École, un clic sur Taff mène aux fichiers de Taff ; dans Taff archivé, le widget propose Taff et la tâche ajoutée y reste. Aucune erreur dans la console.
- [ ] Essayé sur le serveur, sur ordinateur et sur iPhone.

**Lots 2 à 5** : une seule PR, #101 (un commit par lot), fusionnée le 27 novembre 2026, en service ; pas encore essayée en vrai.

**Lot 2, on revient d'où l'on vient :**

- [x] Le retour de l'éditeur mène à la page d'où l'on a ouvert la note (paramètre `depuis`, posé par `app.js` comme pour les fichiers) ; une note supprimée y ramène ; une note créée depuis un dossier de Fichiers revient au dossier ; une adresse d'un autre site est ignorée. Test `une_note_ramene_a_la_page_d_ou_on_l_a_ouverte`.
- [x] Depuis Perso, une note, un fichier ou un événement d'un autre espace s'ouvre sur place, avec la pastille de son espace ; depuis un autre espace, dans le sien. Une image collée part dans l'espace de la note (`data-note-space`). Tests `perso_ouvre_les_autres_espaces_sur_place`, `un_evenement_cree_depuis_perso_y_ramene` ; anciens tests mis à jour (`adresse`, `notes`, `retour`, `ranger`, `commandes`, `espaces_partages_notes`, `agenda_evenements`).
- [x] Une action de la liste des fichiers pendant une recherche garde la recherche et le tag. Test `une_action_garde_la_recherche_des_fichiers`.
- [x] La reconnexion ouvre la page demandée, espace compris, une seule fois. Test `la_connexion_ramene_a_la_page_demandee`. Refuser une invitation ramène à la carte des espaces : `refuser_une_invitation_ramene_aux_espaces`. Compresser (`POST /files/{id}/compress`) revient à `next`.

**Lot 3, la corbeille dans Fichiers :**

- [x] Dossier « Corbeille » à la racine de Fichiers, à côté de Temporaire (`/files?dossier=corbeille`, `src/trash/page.rs`, `templates/files/trash.html`) : dans un espace, ce qui en vient ; depuis Perso, tout ; origine « École / Math » ; filtre par sorte. `/settings/trash` y mène ; Réglages garde un lien. Test `la_corbeille_est_un_dossier_de_fichiers` ; les tests de `corbeille.rs` lisent le nouveau dossier.
- [x] Confirmations « Mettre à la corbeille » ; messages de suppression avec le lien « Ouvrir la corbeille » ; une suppression dans Temporaire dit qu'elle ne passe pas par la corbeille.
- [x] Restaurer dit où l'élément revient (« dans École / Math », ou « à la racine d'École : son dossier n'existe plus »), avec « Ouvrir », et prévient si ses liens de partage avaient été révoqués. Test `restaurer_dit_ou_l_element_revient`.
- [x] « Vider » n'efface que ce qu'on a supprimé soi-même, dans la corbeille ouverte ; la confirmation dit ce qui reste. Test `vider_ne_touche_pas_aux_suppressions_des_autres`.
- [x] « R&D » n'est plus échappé deux fois (`notes::plain_title`). Test `un_titre_n_est_echappe_qu_une_fois_dans_la_corbeille`.

**Lot 4, Perso, Notes et Fichiers parlent la même langue :**

- [x] Widgets de Perso : « Aucune note, dans aucun espace », « N fichiers, tous espaces confondus » ; épinglées avec leur pastille et dans la limite du widget. Test `les_widgets_de_perso_parlent_de_tous_les_espaces`.
- [x] Pas de lien de widget vers un outil masqué ; l'interrupteur d'un outil remplace aussi la barre du téléphone (`_tabbar.html`, hors bande). Test `un_widget_ne_mene_pas_a_un_outil_masque`.
- [x] Notes : titre de section cliquable vers `/notes?dossier=N` (chemin, « Voir dans Fichiers ») ; menu de ligne (ranger, épingler, corbeille) ; « #BTS » trouve « bts ». Test `les_sections_de_dossier_des_notes_s_ouvrent`.
- [x] La recherche de Fichiers trouve aussi les notes de l'endroit (« Trouvé dans École / Math : 1 note »). Test `la_recherche_de_fichiers_trouve_aussi_les_notes`.
- [x] L'indicateur des conversions mène aux fichiers de l'espace de la conversion. Test `l_indicateur_mene_a_l_espace_de_la_conversion`.

**Lot 5, ranger ne casse rien :**

- [x] Les images qu'une note affiche la suivent dans un autre espace (site, API, commande `/move`, dossier déplacé), sauf celles qu'une autre note de l'ancien espace affiche ou qui sont ailleurs ; le message le dit. Tests `les_images_suivent_leur_note`, `un_dossier_deplace_emmene_les_images_de_ses_notes`, test unitaire `fichiers_cites_par_une_note`.
- [x] Une conversion en cours suit son fichier déplacé. Test `une_conversion_en_cours_suit_son_fichier`.
- [x] Un lien de partage dont l'auteur n'a plus accès est affiché « Inutilisable », n'est plus compté comme partagé, et le déplacement le dit ; la fenêtre « Ranger » marque les espaces partagés et prévient quand on sort un élément de l'un d'eux. Test `un_lien_devenu_inutilisable_le_dit`.
- [x] Vu dans le navigateur (instance locale, ordinateur) : une session expirée sur `/e/ecole/notes` y revient après la connexion ; « Nouvelle note » dans le dossier Math, puis retour « École / Math » ; depuis Perso, la note d'École s'ouvre sur place, pastille « École », retour à Perso ; le menu d'une ligne de Notes met la note à la corbeille, le message mène au dossier Corbeille d'École (origine « École / Math »), et la restaurer dit « est revenu dans École / Math », avec « Ouvrir » ; la racine de Fichiers montre Temporaire et Corbeille. Aucune erreur dans la console.
- [ ] Essayé sur le serveur, sur ordinateur et sur iPhone.

## Dossiers : cinq niveaux : avancement

Cahier des charges dans `SPEC.md` (« Dossiers : cinq niveaux »), demandé par Rémi le 26 novembre 2026, réécrit le même jour : **cinq niveaux de dossiers sous l'espace**. La PR #94 (fusionnée) en comptait quatre, l'espace compris ; la PR #96, repartie de `v1`, passe à cinq. Fusionnée le 26 novembre 2026, en service ; pas encore essayée en vrai. Tests d'intégration dans `tests/dossiers.rs` (ceux de `tests/dossiers_cinq_niveaux.rs`, de la PR #94, y sont passés et adaptés), tests unitaires `niveaux_hauteurs_et_descendants` et `une_boucle_dans_la_base_ne_bloque_rien` (`src/folders/mod.rs`).

- [x] Un dossier se crée jusqu'au 5e niveau sous l'espace (École / Math / Analyse / Chapitre 1 / Exercices / Corrigés) ; le 6e est refusé par le serveur (400, « Cinq niveaux de dossiers au plus : pas de dossier dans « Corrigés ». ») et « Nouveau dossier » n'est pas proposé au 5e. Test `cinq_niveaux_de_dossiers_au_plus`.
- [x] L'API et le connecteur Claude créent jusqu'au 5e niveau et refusent le 6e avec le même message ; Hermès passe par l'API. Test `l_api_et_le_connecteur_suivent_les_cinq_niveaux`.
- [x] Un dossier se déplace là où lui et ses sous-dossiers tiennent (profondeur de la destination plus hauteur ≤ 5) ; sinon refus, avec un message qui dit pourquoi, et rien ne bouge ; ni dans lui-même ni dans un de ses sous-dossiers. Test `deplacer_un_dossier_avec_tous_ses_niveaux`.
- [x] La fenêtre « Ranger » montre les cinq niveaux, indentés (`dest-d1` à `dest-d5`), et ne propose que des destinations valides. Tests `cinq_niveaux_de_dossiers_au_plus` (note) et `deplacer_un_dossier_avec_tous_ses_niveaux` (dossier).
- [x] « Transférer dans le dossier parent » monte les sous-dossiers d'un niveau dans le parent (« Chapitre 1 (2) » si le nom y est pris) ; « Tout supprimer » met tout dans la corbeille, à tous les niveaux. Test `transferer_et_supprimer_au_milieu_de_l_arborescence`. La restauration respecte la limite : test `restaurer_un_dossier_profond`. La suppression d'un espace avec transfert garde les cinq niveaux : test `supprimer_un_espace_garde_les_cinq_niveaux`.
- [x] Déplacer un dossier dans un autre espace emmène tout, à tous les niveaux. Test `changer_d_espace_emmene_tous_les_niveaux`. Le résumé d'un dossier, la recherche dans un dossier et l'onglet Notes comptent tous les niveaux. Test `le_contenu_compte_tous_les_niveaux`.
- [x] Fil d'Ariane d'un dossier du 5e niveau : six pas ; au-delà de quatre pas, ceux du milieu portent la classe `crumb-mid` et « … » les remplace sous 640 px. Test `cinq_niveaux_de_dossiers_au_plus`.
- [x] Le sélecteur de l'éditeur et l'onglet Notes ne changent pas : tests existants `le_selecteur_de_l_editeur_range_la_note` et `une_note_rangee_se_voit_dans_fichiers_et_dans_notes`, inchangés.
- [x] Un second compte ne crée, n'ouvre ni ne range rien dans les dossiers profonds du premier (404). Test `un_autre_compte_ne_touche_pas_aux_dossiers_profonds`.
- [x] `folders::MAX_DEPTH = 5` est la seule valeur de la limite ; `grep -rni "trois niveaux"` sur `src`, `templates`, `deploy`, `tests` et `README.md` ne trouve plus rien. Skill d'Hermès (`deploy/hermes/SKILL.md`, version 1.5.1) corrigé : il disait encore « un sous-dossier au plus ».
- [x] Vu dans le navigateur (instance locale jetable) : 5e niveau créé par le formulaire, 6e refusé (400) ; en largeur téléphone (375 px), le fil d'Ariane de Corrigés tient sur une ligne, « Fichiers › École › … › Exercices », sans défilement horizontal, et « Nouveau dossier » n'est pas proposé.
- Aucune migration : la limite est dans le code. Le commentaire de la migration 0013 parle encore de trois niveaux : une migration fusionnée ne se modifie pas.
- [ ] Essayé sur le serveur, sur ordinateur et sur iPhone.

## 1Life — Clients : avancement

Cahier des charges dans `SPEC.md` (« 1Life — Clients »), demandé par Rémi le 26 novembre 2026 et réécrit le même jour : **un client est un dossier de Fichiers**. Le carnet de la PR #95 (table `onelife_clients`, fusionné) est remplacé, comme Rémi l'a validé. PR #97, fusionnée le 26 novembre 2026 (après la PR #96), en service ; pas encore essayée en vrai. Tests d'intégration dans `tests/outil_1life_clients.rs` (15 tests, qui remplacent les 7 du carnet), tests unitaires dans `src/onelife/clients/` (`mod.rs`, `journees.rs`, `gantt.rs`) et `les_adresses_des_evenements_se_reecrivent` (`src/calendar/view.rs`). Tous les noms des tests sont inventés.

- [x] Sans dossier choisi, le module explique ce qu'est le dossier des clients et ouvre la fenêtre « Ranger » en mode clients (`/destinations?clients=1`) : dossiers des niveaux 1 à 3, espaces grisés. Un espace seul ou un dossier trop bas est refusé ; « Changer » remplace le choix. Test `sans_dossier_le_module_explique_puis_la_fenetre_le_choisit`.
- [x] Les clients sont les sous-dossiers directs, lus en direct : créé, renommé, déplacé hors du dossier ou mis à la corbeille dans Fichiers, le dossier apparaît, change ou disparaît du module ; le dossier des clients à la corbeille donne « n'est plus accessible ». Test `les_clients_sont_les_sous_dossiers_en_direct`.
- [x] « Nouveau client » crée le dossier, puis Audit, CR et Fichiers, et ouvre la fiche ; un nom pris (majuscules mises à part) ou vide est refusé (422, nom tapé gardé). Test `nouveau_client_cree_le_dossier_et_ses_sous_dossiers`.
- [x] La liste donne la prochaine journée et le nombre de fichiers, sous-dossiers compris ; recherche par nom, accents et majuscules ignorés. Test `la_liste_montre_la_prochaine_journee_et_les_fichiers`.
- [x] Infos : enregistrées par htmx une seconde après la dernière frappe et à la sortie du champ (« Enregistré à HH:MM »), rendues comme les notes (pulldown-cmark puis ammonia) ; un `<script>` ou un `onerror` injecté est retiré ; 20 000 caractères au plus. Test `les_infos_s_enregistrent_toutes_seules_et_s_affichent_rendues`.
- [x] Une journée ajoutée est un événement de l'Agenda (« Atelier Test — Paramétrage », « Sur site · Lyon », espace du dossier) : elle est dans la grille de la fiche (lien vers le formulaire du module), dans l'Agenda (formulaire habituel) et dans le Gantt ; case cochée, elle est marquée pour Google. Test `une_journee_ajoutee_va_dans_la_fiche_l_agenda_le_gantt_et_google`.
- [x] Matin 9 h – 12 h 30 et après-midi 13 h 30 – 17 h, chacun sur la moitié de sa colonne dans le Gantt ; trois jours ouvrés depuis un jeudi donnent jeudi, vendredi, lundi ; horaires libres ; un premier jour un week-end, plus de 20 jours ou une fin avant le début sont refusés sans rien écrire. Test `demi_journees_et_plusieurs_jours_ouvres`.
- [x] Une journée se modifie (le titre reprend le nom actuel du client) et se supprime depuis la fiche ; un événement ordinaire n'est pas une journée du client (404). Test `une_journee_se_modifie_et_se_supprime_depuis_la_fiche`.
- [x] « Prochaine journée » : date, horaires (« 13 h 30 – 17 h ») et délai (« dans 7 jours », « demain », « aujourd'hui » pour une journée en cours) ; une journée finie ne compte pas. Test `la_prochaine_journee_donne_la_date_les_horaires_et_le_delai`, et le test unitaire `prochaine_journee_en_toutes_lettres`.
- [x] Gantt : 4 semaines ou 3 mois, précédent, suivant, « Aujourd'hui », « Seulement les clients qui ont des journées », clic vers la fiche, week-ends grisés, trait sur aujourd'hui ; aucun `style=` ni script. Test `le_gantt_navigue_et_filtre_sans_style_en_ligne`, et le test unitaire `barres_placees_dans_leur_colonne`.
- [x] L'encart Fichiers navigue dans le client et ses sous-dossiers (un dossier extérieur ramène au client), avec un fil d'Ariane qui part du nom du client ; un fichier s'ouvre avec `depuis` et ramène à la fiche ; la zone de dépôt de Fichiers y envoie dans le dossier montré. Test `l_encart_fichiers_reste_dans_le_dossier_du_client`.
- [x] Un second compte autorisé ne choisit pas le dossier du premier et reçoit 404 sur ses fiches, infos et journées ; dans un espace partagé, s'il choisit le même dossier, il voit les mêmes clients et infos, mais pas les journées du premier. Test `un_autre_compte_autorise_ne_voit_rien_du_premier`.
- [x] Compte non autorisé ou sans session : la même 404 qu'une adresse inconnue sur toutes les pages et tous les formulaires du module, avec ou sans l'espace, numéro illisible et corps mal formé compris ; 1Life masqué dans École : retour à l'accueil, rien d'écrit. Test `sans_autorisation_le_module_repond_404_partout`.
- [x] Un client mis à la corbeille disparaît (liste, Gantt, fiche en 404), sa journée reste dans l'Agenda ; restauré, il revient avec ses infos et ses journées. Test `un_client_en_corbeille_disparait_puis_revient_avec_ses_infos_et_ses_journees`.
- [x] Compte rendu et Audit restent « Bientôt » ; rien de Clients dans l'API, le connecteur, la barre de commandes ni Hermès. Test `cr_et_audit_restent_bientot_et_clients_reste_hors_de_l_api`.
- [x] STATUS et README à jour ; aucun vrai nom de client dans le code, les tests et les docs.
- [x] Vu dans le navigateur (instance locale jetable, compte autorisé par `dashu tools grant`) : choix du dossier par la fenêtre (espaces grisés), trois clients, journées sur plusieurs jours et demi-journées, infos rendues sans le `<script>` saisi, samedi refusé (422) ; le Gantt place les demi-barres (12 px) à gauche le matin, à droite l'après-midi. En largeur téléphone (375 px) : page sans défilement horizontal, le Gantt défile dans son cadre, encarts empilés, tous les champs à 16 px au doigt (`input[type="number"]` ajouté aux règles des champs). Aucune erreur CSP dans la console. Le volet du navigateur était masqué : vérifié par le texte, le DOM et les mesures, pas par capture d'écran.
- Migration 0027 (`onelife_settings`, `onelife_client_infos`, `onelife_client_days`). La table `onelife_clients` du carnet reste en base sans être lue ; une migration la supprimera quand Rémi aura recopié ce qui compte.
- Choix fait pendant la réalisation : à l'ajout, un **premier jour un samedi ou un dimanche est refusé** (« jours ouvrés »), plutôt que décalé au lundi sans le dire. Dans le formulaire de modification, un seul jour, et un week-end reste possible.
- Test existant adapté : `un_compte_autorise_active_1life_par_espace` (`tests/outil_1life.rs`) attendait « Nouveau client » sur la page Clients ; sans dossier choisi, elle montre maintenant l'état vide « Choisir le dossier des clients ».
- [ ] Sur le serveur (le compte de Rémi est déjà autorisé), sur ordinateur et sur iPhone.

## 1Life — Fiche client, réglages et Audit : avancement

Cahier des charges dans `SPEC.md` (« 1Life — Fiche client et réglages », « 1Life — Audit », « 1Life — Audit en Word »), demandé par Rémi le 27 novembre 2026, livré **en une seule PR** à sa demande : PR #102, fusionnée le 27 novembre 2026, en service ; pas encore essayée en vrai. Migration 0028. Tests d'intégration dans `tests/outil_1life_audit.rs` (16 tests, avec un faux serveur Anthropic local : aucun appel réel) et `tests/outil_1life_clients.rs` (2 tests de plus) ; tests unitaires dans `src/onelife/generation/mod.rs`, `src/onelife/fields.rs`, `src/onelife/settings.rs` et `src/tools/worker.rs`. Tous les noms des tests sont inventés.

**Fiche client et réglages :**

- [x] L'encart Identité, en tête de la fiche, s'enregistre tout seul (htmx) ; la raison sociale vide montre le nom du dossier ; une valeur trop longue est refusée (422) sans rien écrire ; une clé inconnue est ignorée ; sans htmx, retour à la fiche. Test `l_encart_identite_s_enregistre_tout_seul_et_suit_le_dossier`, qui parcourt le registre `FIELDS` (chaque champ a sa saisie), et les tests unitaires `registre_coherent`, `raison_sociale_par_defaut`.
- [x] Les champs suivent le dossier : corbeille (404), restauration (ils reviennent), effacement (ils partent). Même test.
- [x] Réglages de 1Life (`/1life/reglages`, lien sur l'accueil) : consultant (vide : le nom du profil, en indication), fonction, e-mail, approbateur par défaut, modèle et modèle d'IA par défaut ; un modèle non proposé n'est pas gardé ; le dossier des clients ne bouge pas ; le dossier des modèles se choisit par la fenêtre « Ranger » (`/destinations?modeles=1`, espaces grisés, tous les niveaux). Test `les_reglages_de_1life`, et le test unitaire `modele_d_ia_par_defaut`.
- [x] Un second compte autorisé ne touche ni aux champs ni au dossier des modèles du premier (404) ; un compte non autorisé reçoit 404 sur l'encart et les réglages. Tests `l_encart_identite_s_enregistre_tout_seul_et_suit_le_dossier`, `les_reglages_de_1life`, `sans_autorisation_le_module_repond_404_partout` (`tests/outil_1life_audit.rs`).

**Audit :**

- [x] Commencer un audit (page Audit, ou fiche client, client présélectionné) crée « Notes d'audit — Atelier Test — 27 novembre 2026 » dans le sous-dossier Audit du client, le crée s'il manque, et ouvre l'éditeur, qui propose « Générer l'audit ». La page Audit et la fiche client listent l'audit, « Notes en cours » ; filtre par client. Test `commencer_un_audit_cree_les_notes_dans_le_dossier_audit`.
- [x] Générer de bout en bout : clé dans `x-api-key`, `anthropic-version: 2026-10-21`, modèle choisi, `max_tokens` 16 000, `effort: low`, consigne système, modèle rempli et notes ; aucun outil. La note « Audit — … » est créée dans le même dossier, avec le document seul ; la version garde modèle, tokens et coût (407 millionièmes de dollar pour 1 234 + 567 tokens de Haiku 5.5) ; la page l'affiche, la liste dit « Généré ». Test `generer_de_bout_en_bout`.
- [x] Régénérer crée v2 (« (v2) ») sans toucher v1, même retouchée, ni les notes. Test `regenerer_cree_v2_sans_toucher_v1_ni_les_notes`.
- [x] Points non repris coupés à la ligne séparatrice : jamais dans la note, en cases sur la page, état enregistré (cocher, décocher) ; un point inconnu répond 404 ; sans la ligne, tout est le document et la page le signale. Test `les_points_non_repris_restent_hors_de_la_note`, et le test unitaire `points_non_repris_separes`.
- [x] Consignes envoyées à l'IA, puis retirées du document, même recopiées (gras compris) ; une vraie citation reste. Test `les_consignes_sont_retirees_meme_recopiees`, et le test unitaire `consignes_retirees_meme_recopiees`.
- [x] Variables remplies par le serveur ; vide ou inconnue : « [À compléter : Adresse] », « [À compléter : client.siret] », et la page les liste avant même de générer ; le nom du consultant vient du profil. Test `variables_vides_et_inconnues`, et le test unitaire `variables_remplies_par_le_serveur`.
- [x] Le modèle d'IA choisi est celui envoyé (Sonnet 5.5, coût 0,0081 $) ; un modèle hors de `ONELIFE_AI_MODELS` est refusé (400) sans rien envoyer ; celui des réglages est présélectionné. Test `le_modele_d_ia_choisi_est_celui_envoye`.
- [x] Sans clé : « IA non configurée », bouton grisé (page et éditeur), rien n'est envoyé ni enregistré. Test `sans_cle_rien_n_est_envoye`.
- [x] Réponse coupée (`max_tokens`), 401, 402, 429, 529, 404 et délai dépassé : un message clair, rien de créé (ni note, ni version, ni point), la clé jamais dans la page. Test `reponse_coupee_et_erreurs_de_l_api_sans_rien_creer`.
- [x] Plus de 80 000 tokens estimés : rien n'est envoyé ; une génération en cours bloque la suivante (index unique) et la page la suit toutes les deux secondes ; au redémarrage, une génération coupée est marquée échouée ; la 21e du jour n'est pas envoyée. Test `limites_de_taille_par_jour_et_une_a_la_fois`.
- [x] Le modèle intégré sert sans dossier des modèles ; rien de 1Life ni dans lui ni dans la consigne système ; l'aide (`/1life/audit/modeles`) montre les variables du registre, les marqueurs et ce modèle. Test `le_modele_integre_sert_sans_dossier_des_modeles`.
- [x] Un fichier `.md` déposé dans le dossier des modèles est proposé et sert de modèle ; mis à la corbeille, le modèle intégré le remplace et la page le dit. Test `un_fichier_md_du_dossier_des_modeles_sert_de_modele` ; un modèle en note : `variables_vides_et_inconnues`.
- [x] Deux comptes autorisés ne voient pas les audits l'un de l'autre (404 sur la page, la génération, les points, Word ; pas d'audit sur le client de l'autre). Test `deux_comptes_ne_voient_pas_les_audits_l_un_de_l_autre`.
- [x] Compte non autorisé ou sans session : 404 sur toutes les adresses d'Audit et des réglages, avec ou sans l'espace ; rien dans l'API. Test `sans_autorisation_le_module_repond_404_partout`.
- [x] Corbeille : les notes à la corbeille, l'audit disparaît (page, liste, fiche) puis revient à la restauration ; une version à la corbeille ne compte plus (« Notes en cours ») ; le client entier à la corbeille puis restauré. Test `corbeille_et_restauration`.

**Audit en Word :**

- [x] « Exporter en Word » sur la page de l'audit et dans l'en-tête de l'éditeur d'une note d'audit ; le `.docx` passe par le service de conversion (`application/vnd.openxmlformats-officedocument.wordprocessingml.document`) ; sans dossier des modèles, pas de référence ; avec un `.docx` fabriqué par le test dans le dossier, il arrive tel quel dans le dossier de la tâche (`reference.docx`) ; une note qui n'est pas de l'audit répond 404, une note ordinaire n'a pas les boutons. Test `exporter_en_word_avec_le_document_de_reference`.
- [x] Le service passe `--reference-doc` à pandoc, avant la sortie et l'entrée, toujours avec `--sandbox`, et seulement pour Word. Test unitaire `document_de_reference_word`.
- [x] `--sandbox` et `--reference-doc` ensemble dans le vrai bac à sable du service : vérifié par la CI de `v1`, verte depuis la fusion de la PR #102 (relevé le 7 décembre 2026 sur le run du 4 décembre). Ajouté au test `documents_dans_le_bac_a_sable` (étape de la CI « Documents dans le bac à sable du service de conversion », avec le document de référence par défaut de pandoc). Pas de pandoc sous Windows : vérifié par la CI seulement.
- [x] Vu dans le navigateur (instance locale jetable, faux serveur Anthropic local, aucun appel réel) : encart Identité enregistré pendant la frappe (« Enregistré à 16:18 ») ; « Commencer un audit » depuis la fiche, prérempli, ouvre l'éditeur dans « Taff / Clients / Atelier Test / Audit » ; notes tapées puis « Générer l'audit » tout de suite depuis l'en-tête (les notes partent d'abord) ; la page de l'audit se recharge seule sur la v1 (Haiku 5.5, 2 310 + 640 tokens, 0,0006 $), les points non repris en cases et « Nom du consultant » à compléter ; la note générée n'a ni la consigne recopiée ni la ligne séparatrice ; fenêtre « Ranger » du dossier des modèles avec tous les niveaux. En largeur téléphone (375 px) : fiche, page de l'audit, liste, réglages, aide et formulaire sans défilement horizontal, champs à 16 px, aucun `style=`. Aucune erreur CSP dans la console. Le volet du navigateur était masqué : vérifié surtout par le DOM et les mesures. L'export Word n'a pas été essayé en local (pas de pandoc sous Windows).
- Tests existants adaptés : `un_compte_autorise_active_1life_par_espace` (`tests/outil_1life.rs`) et `cr_et_taches_restent_bientot_et_clients_reste_hors_de_l_api` (renommé) : Audit n'est plus « Bientôt », Compte rendu et Tâches le restent.
- [ ] **Accord écrit de l'entreprise avant le premier audit réel** (relevé le 7 décembre 2026, rien dans la spec à ce sujet) : les notes prises chez un client (raison sociale, SIRET, contact, constats) partent vers l'API d'Anthropic depuis le serveur de la maison, et y restent avec leurs sauvegardes ; le modèle d'audit et la méthode du cabinet sont dans un dépôt public (AGPL). À faire valider : l'envoi à un service d'IA, le stockage hors du système de l'entreprise, ce que disent les contrats des clients (confidentialité, RGPD), et la publication du code de 1Life.
- [ ] Sur le serveur : taper `ANTHROPIC_API_KEY` dans `/etc/dashu/dashu.env`, choisir le dossier des modèles, déposer `modele-audit.md` et le `.docx` de référence, puis un premier audit réel, sur ordinateur et sur iPhone.

## Démo statique de dashu.dev/demo : avancement

Demandée par Rémi le 26 novembre 2026 (bouton « Tester » de dashu.dev), option A : une démo figée, sans compte ni serveur. PR #98, fusionnée le 26 novembre 2026 ; la publication (workflow et boutons) est fusionnée dans `main` (PR #99). Détail dans le README, « Démo statique ».

- [x] `dashu demo-export <dossier>` (feature `demo`, absente du binaire du serveur) : l'application complète, base jetable, fixtures inventées chargées par l'API, pages lues comme un visiteur connecté. Environ 760 pages et 33 Mo, en 40 s environ. Test `export_de_la_demo` (`tests/demo.rs`), tests unitaires `correspondance_des_adresses`, `reecriture_des_balises`, `fichiers_fabriques`.
- [x] Aucune donnée réelle : compte `camille@demo.invalid`, entreprises inventées, fichiers dessinés par le code, adresse iCal en `.invalid` jamais demandée, jeton CSRF remplacé par `demo`, mot de passe tiré au sort et jamais écrit. Le test cherche `app.dashu.dev`, Tailscale, les tunnels, une adresse Gmail, le réseau local.
- [x] Bandeau permanent « Mode démo — données fictives », lien vers dashu.dev, « Réinitialiser la démo ». 1Life et l'administration absents ; envoi de fichiers, conversions et téléchargeur visibles, avec « Disponible dans la version complète ».
- [x] Toute écriture est arrêtée dans le navigateur (`static/js/demo.js`) avec ce message ; l'éditeur affiche « Démo : non enregistré ». Thème et taille de l'interface gardés dans le navigateur.
- [x] Vu dans le navigateur (export servi en local) : dashboard et widgets, changement d'espace par l'île, notes et filtre par tag, éditeur, dossiers de fichiers, lecteur PDF, agenda et emploi du temps, Outils, Réglages (thème clair gardé de page en page), remise à zéro ; en 375 px, sans défilement horizontal. Aucune requête hors de `/demo`, aucune erreur CSP.
- Limites voulues : la recherche libre et la barre de commandes n'exécutent rien (message) ; les dates relatives (« à l'instant ») sont celles de la construction, refaite chaque nuit.
- [x] Publiée sur dashu.dev/demo, vue le 7 décembre 2026 sur ordinateur et en largeur téléphone (375 px, émulée) : dashboard, Tâches, Notes, Fichiers, Agenda.
- [x] **Reconstruction de chaque nuit réparée** (7 décembre 2026). La démo était figée au 4 décembre (« Bon après-midi » à 9 h 39) : le cron était dans le `pages.yml` de `main`, alors que GitHub ne lance un `schedule` que depuis la branche par défaut du dépôt, ici `v1`. Aucun lancement planifié n'existait dans l'historique. Le `pages.yml` de `v1`, une copie de novembre qui aurait publié l'ancien dossier `website/` de `v1` à la place du site (« Run workflow » propose `v1` par défaut), est devenu un relais : chaque nuit à 4 h UTC, ou lancé à la main, il relance celui de `main`. Le dossier `website/` de `v1` est supprimé. Reste à voir le premier lancement de la nuit dans l'onglet Actions.
- [x] Bandeau en bas à droite sur ordinateur (7 décembre 2026) : en haut à droite, il recouvrait l'île entre 860 et environ 1 100 px de large ; sur téléphone, la fin de page défile au-dessus de lui.
- [x] Salutation du dashboard à l'heure de la visite (7 décembre 2026) : écrite la nuit, elle disait « Bon après-midi » à 9 h 39 ; `demo.js` la recalcule à l'heure de Paris (`data-greeting`), avec les tranches du serveur.
- [ ] Essai sur l'iPhone.

## Module Portfolio : avancement

Cahier des charges dans `SPEC.md` (« Module Portfolio »), demandé par Rémi le 1er décembre 2026 (phase 6 du plan homelab du portfolio, décision D5). PR #103, fusionnée le 1er décembre 2026, en service ; **pas encore essayée contre le vrai pilote**. Aucune migration. Tests d'intégration dans `tests/portfolio.rs` (13 tests, avec un faux pilote local qui suit le contrat `pilot.openapi.yaml`, aucun appel réel), et tests unitaires dans `src/portfolio`.

**Vérifié par les tests :**

- [x] Critère 3 — **le jeton n'est jamais exposé** : ni dans le HTML (dashboard, widget, page « Synthèses », confirmation, Réglages), ni dans les réponses (corps et en-têtes, catalogue des commandes, réponses des commandes, erreurs 401, 500 avec sortie et réponse illisible du pilote), ni dans les journaux de dashu (tous niveaux, jusqu'à TRACE, capturés pendant les tests), ni dans un `{:?}` de la configuration ; il part bien vers le pilote, dans l'en-tête `Authorization` seulement. Test `le_jeton_n_est_jamais_expose` ; vérifié aussi par mutation (journaliser le jeton fait échouer le test). Le message d'erreur d'une configuration incomplète ne le cite pas non plus (`variables_d_environnement`).
- [x] Critère 4 — **pilote arrêté** (adresse où rien n'écoute) : le dashboard s'affiche avec ses autres widgets, le widget et la page disent « Portfolio injoignable », les commandes répondent un message (400), pas une erreur 500. Pilote trop lent : même message avant 3 secondes (délai de lecture réduit dans les tests, 5 s en vrai), et l'échec est gardé 15 s (un seul appel pour deux affichages). Tests `pilote_arrete_portfolio_injoignable`, `pilote_trop_lent_portfolio_injoignable_sans_attendre`.
- [x] Critère 5 — **confirmations** : « Publier » mène à une page « Publier la synthèse ? » et rien ne part avant « Oui, publier » ; un onglet resté sur un autre brouillon ne publie rien ; « Retirer » et « Abandonner » portent un `hx-confirm` ; `/portfolio republier` et `/portfolio retour` demandent un second Entrée. Tests `ecrire_et_publier_une_synthese`, `retirer_abandonner_et_relancer`, `commandes_republier_et_revenir_en_arriere`.
- [x] Widget : version en ligne (« En ligne · version du 7 déc. 07:04 »), dernière et prochaine collecte, sujets avec « N à traiter · synthèse 17 nov. » ou « aucune synthèse », mise en avant au-delà de 21 jours (même règle que `rappel-syntheses.mjs`, 21 jours pile ne sont pas en retard), visites des 30 jours, ou « GoatCounter non configuré » (503) sans cacher le reste ; résumé en petit carré ; état en cache 60 s (un seul appel pour trois affichages). Tests `le_widget_affiche_l_etat_du_pilote`, `visites_indisponibles_sans_goatcounter`, tests unitaires `version_et_heures_de_systemd`, `regle_des_21_jours`.
- [x] Page « Synthèses » de bout en bout : actualités à traiter (`a_traiter=true`) en cases à cocher ; préparation refusée sans case cochée (rien n'est envoyé, l'avis est gardé) ; refus du pilote (avis trop court) affiché, cases et avis gardés ; sujet, actualités et avis envoyés tels quels ; brouillon gardé en session ; reformulation du passage sélectionné (en caractères, fins de ligne du navigateur ramenées à `\n`), puis « Remplacer la sélection » ; publication du titre et du texte relus ; retrait d'une actualité, abandon, relance de la collecte. Un identifiant qui sortirait de l'adresse (`../../etat`) n'est pas envoyé. Ce que répond le pilote est échappé ; un lien `javascript:` n'est pas rendu. Tests `ecrire_et_publier_une_synthese`, `retirer_abandonner_et_relancer`, test unitaire `morceaux_d_adresse`.
- [x] Réservé à l'administrateur : Bob reçoit 404 partout (pages, widget, actions), ne voit ni le widget au catalogue ni les commandes, et rien ne part vers le pilote ; s'il réorganise un dashboard qui porte le widget, celui-ci reste. Sans réglage, le module n'existe pas (ni catalogue, ni commande, ni API). Tests `reserve_a_l_administrateur`, `sans_reglage_le_module_n_existe_pas`.
- [x] Réglage : Réglages › Instance › Portfolio (jeton refusé s'il n'en est pas un, rangé chiffré en base, jamais réaffiché, pris après la relance, retrait) ; `PORTFOLIO_URL` et `PORTFOLIO_TOKEN` verrouillent la carte ; l'une sans l'autre, dashu refuse de démarrer. Jeton refusé par le pilote (401) : « Portfolio injoignable : Jeton manquant ou invalide. ». Tests `reglage_dans_reglages_instance`, `variables_d_environnement`, `jeton_refuse_par_le_pilote`.
- [x] Critère 6, première moitié : `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` (avec et sans la feature `demo`), `cargo test` et le test de la démo passent en local (macOS), tests existants compris. Les étapes Linux de la CI (bac à sable, Docker, installation) : sur la PR.
- [x] Vu dans le navigateur (instance locale jetable, faux pilote local, aucun appel réel), sur ordinateur en thème sombre et à 375 px (mobile) en thème clair : widget sur le dashboard (version, collecte, sujets en retard, visites) ; page « Synthèses » ouverte depuis le widget ; changement de sujet par la liste (htmx, adresse mise à jour) ; deux actualités cochées, avis tapé, « Préparer le brouillon » ; vrai passage sélectionné dans le texte, « Reformuler la sélection », puis « Remplacer la sélection » (seul le passage choisi change) ; « Publier… », page de confirmation, « Oui, publier », brouillon effacé. À 375 px : aucun défilement horizontal, champs à 16 px. Aucune erreur CSP.
- Défauts vus dans le navigateur et corrigés : carte « Sujet » trop haute ; « (4) » rendu en chiffre cerclé par la police (devenu « · 4 ») ; « 17 nov.. » (double point) ; zones de texte sans le style des autres champs et à 14 px sur écran tactile (l'iPhone aurait zoomé).
- [ ] Pas vu dans le navigateur : la barre de commandes (`/portfolio republier`, second Entrée), couverte par les tests seulement ; l'app iPhone en vrai (seulement simulée par l'émulation mobile).

**Reste à vérifier (avec Rémi) :**

- [ ] Critère 1 — le widget montre l'état réel : à comparer à `ssh portfolio@portfolio etat`, après déploiement et réglage du jeton.
- [ ] Critère 2 — une synthèse écrite depuis l'iPhone est en ligne sur remim.me/veille moins de 2 minutes après « Publier », avec un commit d'auteur « Tableau de bord ». Côté dashu, la publication attend la réponse du pilote (jusqu'à 15 minutes) ; le pilote répond dès son commit fait.
- [ ] Critère 6, seconde moitié — Lighthouse mobile du dashboard ≥ 95 avec le widget : à mesurer sur le serveur (le widget est un fragment chargé à part, sans script ni image en plus).
- [ ] Le conteneur de dashu (CT 101) joint `portfolio.<tailnet>.ts.net` par Tailscale (MagicDNS), depuis le bac à sable systemd de dashu.
- [ ] Étapes restantes, dans l'ordre, chacune avec l'accord de Rémi (fusion et `dashu-update` faits) : Rémi crée le jeton (`runuser -u portfolio -- node pilot/tokens.mjs creer dashu lecture,veille,publication` dans le CT 102) et le tape dans Réglages › Instance › Portfolio (ou `dashu.env`) ; ajout du widget dans Taff ou École ; une première synthèse réelle, sur ordinateur et sur iPhone.

## Module Portfolio : l'IA travaille : avancement

Demandé par Rémi le 1er décembre 2026 (`SPEC.md`, « Module Portfolio : l'IA travaille ») : pendant l'appel à l'IA du pilote, rien ne bougeait. PR #104, fusionnée le 1er décembre 2026, en service.

- [x] Pendant « Préparer le brouillon » et « Reformuler la sélection », une vague de pointillés et le libellé (« L'IA rédige le brouillon… », « L'IA reformule… ») couvrent le champ concerné ; `aria-busy="true"` sur la zone, libellé répété dans la zone `role="status"` ; tous les boutons du formulaire désactivés ; tout disparaît à la réponse. Vu dans le navigateur contre un faux pilote qui répond en 6 secondes, en thème clair (l'avis) et sombre (le brouillon) ; aucune erreur CSP.
- [x] Défaut vu dans le navigateur et corrigé : `hx-disabled-elt="find …"` ne désactivait que le premier bouton du brouillon ; un sélecteur CSS les désactive tous.
- [x] Mouvement réduit : pas de vague, le libellé seul. Vu dans le navigateur en appliquant au document les règles du bloc `prefers-reduced-motion` de la feuille de style (le navigateur intégré n'émule pas cette préférence) ; pas encore vu avec le réglage « Réduire les animations » du système.
- [x] Test de gabarit `l_ia_travaille_surcouche_et_boutons` (`tests/portfolio.rs`) : surcouche et zone `role="status"` sur l'avis puis sur le brouillon, libellé sur les seuls boutons qui appellent l'IA, `hx-disabled-elt`, rien d'occupé au repos. `cargo fmt`, clippy et `cargo test` passent en local.
- [ ] Sur le serveur, avec l'accord de Rémi : une vraie préparation et une vraie reformulation, sur ordinateur et sur iPhone.

## Adresses autorisées depuis le site : avancement

Demandé par Rémi le 4 décembre 2026, cahier des charges dans `SPEC.md` (« Adresses autorisées depuis le site »). PR #106, fusionnée le 4 décembre 2026 sans attendre la fin de sa CI, à la demande de Rémi (la publication du binaire attend, elle, la CI verte de `v1`). **Pas encore essayée sur le serveur.** Aucune migration.

- [x] Avec `ALLOWED_EMAILS` posée, la carte reste verrouillée et indique `dashu-compte basculer`. Test `l_environnement_verrouille_ses_reglages`.
- [x] `dashu allowed-emails from-env` recopie la liste telle que dashu la lit (minuscules, espaces retirés) et remplace celle de la base : une adresse retirée du fichier entre deux bascules ne revient pas. Sans la variable, ou avec une configuration que dashu refuserait (compte de l'API hors liste), rien n'est écrit. Test `basculer_range_les_adresses_du_fichier_dans_la_base` (`tests/instance.rs`).
- [x] Après la bascule et la relance, la carte n'est plus verrouillée : l'administratrice autorise une adresse, dashu se relance et l'adresse est en base (même test).
- [x] `dashu-compte basculer` : la ligne `ALLOWED_EMAILS` quitte `dashu.env`, le reste du fichier et ses droits ne bougent pas, dashu redémarre une fois ; recopie ratée : rien ne change ; redémarrage raté : l'ancien fichier revient ; seconde fois : « déjà dans la base » ; liste vide : refus. `tests/deploy/comptes.sh` (CI), qui échoue sur l'ancienne version du script ; `tests/deploy/chemins.sh` passe (binaire appelé par son chemin complet sous `runuser`).
- [x] `cargo fmt`, `cargo clippy --all-targets -- -D warnings` et `cargo test` passent en local (macOS). Les étapes Linux de la CI : sur `v1`.
- Pas vu dans le navigateur : seule une phrase de la carte verrouillée change ; la carte déverrouillée est celle de l'étape 5 de « Installation simple », déjà vue.
- [x] Sur le serveur de Rémi : `dashu-update` puis `dashu-compte basculer`, faits le 4 décembre 2026 (« ok c'est bon », Rémi). Reste à noter : une adresse autorisée depuis la carte sur iPhone.

## Réglages en menus : avancement

Demandé par Rémi le 4 décembre 2026, cahier des charges dans `SPEC.md` (« Réglages en menus, et nouveaux réglages »), sept lots poussés un par un sur `v1`.

**Lot 1, menus** (4 décembre 2026). Réglages passe d'une page de 13 cartes à huit menus en sous-pages (`/settings/<menu>`) ; Notifications arrivera avec le lot 7.

- [x] `/settings` liste les menus (Instance seulement pour l'administrateur) et montre Compte ; une sous-page a « Réglages » au-dessus de son titre. Test `l_accueil_liste_les_menus_et_montre_compte` (`tests/reglages_menus.rs`).
- [x] Chaque carte est dans son menu, et seulement là ; le menu courant est marqué. Test `chaque_carte_est_dans_son_menu_et_seulement_la`.
- [x] `/settings/instance` répond 404 à un compte non administrateur, un menu inconnu aussi. Tests `instance_et_menu_inconnu`, `seul_l_administrateur_voit_et_change_l_instance`.
- [x] Chaque formulaire revient à la page de son menu (profil, mot de passe, thème, raccourcis, ouverture, agendas, espaces, Instance, Google Agenda). Test `chaque_formulaire_revient_a_son_menu`, et les tests existants, passés aux nouvelles adresses.
- [x] Les invitations en attente se signalent par un nombre sur Espaces, et se trouvent dans Espaces. Test `les_invitations_se_signalent_sur_espaces`.
- [x] Les liens vers Réglages (barre latérale, dashboard, widget des réglages, agenda, pages d'un espace) mènent au bon menu ; plus aucune ancre `/settings#…`. Test `les_liens_vers_reglages_menent_au_bon_menu`.
- [x] Vu dans Chrome sans écran, sur une instance locale : accueil, Apparence et Espaces sur ordinateur (1 280 px), accueil et Agenda et tâches en taille iPhone (390 px), clair et sombre ; pas de débordement. Une description coupée sur téléphone (Espaces) raccourcie.
- [ ] Sur l'iPhone, en app, après `dashu-update`.

**Lot 2, affichage** (4 décembre 2026). Dans Apparence, une carte « Animations et notes ». Migration 0029 (colonnes de `users`, valeurs d'avant par défaut).

- [x] Par défaut, rien ne change : pas de `data-motion`, View Transition et écran de lancement comme avant, correcteur allumé. Test `par_defaut_rien_ne_change` (`tests/reglages_affichage.rs`).
- [x] Les réglages s'enregistrent (une case décochée vaut « non ») et l'habillage les porte sur toutes les pages : `data-motion="reduced"` coupe les animations et la View Transition (hx-swap sans `transition:true`) et l'écran de lancement ; `data-note-width`, `data-note-font` ; l'éditeur lit `data-spellcheck` (et `autocorrect` pour Safari). Réduire les animations l'emporte sur l'écran de lancement. Test `les_reglages_s_enregistrent_et_changent_l_affichage`.
- [x] Une largeur ou une police inconnue : 400, rien ne change. Test `une_valeur_inconnue_est_refusee` et test unitaire `seules_les_valeurs_connues_passent`.
- [x] L'API (`GET`, `PATCH /api/v1/settings`) et le connecteur (`lire_reglages`, `modifier_reglages`) lisent et changent ces réglages ; une valeur inconnue ne change rien d'autre. Test `l_api_lit_et_change_l_affichage`.
- [x] Éditeur reconstruit (`npm run build`, `static/js/editor.js`).
- [x] Vu dans Chrome sans écran (instance locale) : la carte en sombre sur ordinateur et en clair sur téléphone ; une note avec empattement et en largeur large.
- Correction : la question posée à Rémi disait le correcteur coupé ; l'éditeur l'allumait déjà. Il reste allumé par défaut.
- [ ] Sur l'iPhone, en app : animations réduites et correcteur coupé.

**Lot 3, agenda et tâches** (4 décembre 2026). Dans Agenda et tâches, une carte « Affichage ». Migration 0030 (colonnes de `users`, valeurs d'avant par défaut).

- [x] Tâches cochées : tout de suite (plus aucune dans le widget), à minuit (comme avant), jamais (même celle d'hier, barrée, en bas). La barre de commandes garde au moins celles du jour, pour qu'un `/undone` retrouve la tâche qu'on vient de cocher. Test `les_taches_cochees_suivent_le_reglage` (`tests/reglages_agenda.rs`).
- [x] Semaine : 5 jours en automatique sans week-end, 7 si on le demande ; un événement le samedi donne 7 jours en automatique ; en 5 jours il n'est pas dans la grille, « + 1 ce week-end » mène à la page du samedi, qui le montre. Tests `semaine_de_cinq_ou_sept_jours`, `le_widget_calendrier_suit_la_semaine`.
- [x] Heures de la grille : 8 h à 18 h en automatique, 7 h à 20 h réglées ; un cours à 6 h élargit la grille ; retour à automatique. Test `les_heures_de_la_grille_ne_cachent_rien`, test unitaire `heures_de_la_grille`.
- [x] Des heures qui ne vont pas ensemble : le message, rien ne change ; une valeur inconnue : 400 ; la carte montre le réglage enregistré. Test `les_saisies_refusees_ne_changent_rien`.
- [x] L'API et le connecteur lisent et changent ces réglages (`null` : automatique ; les heures vérifiées avec celle qui reste). Test `l_api_lit_et_change_l_agenda`.
- [x] Vu dans Chrome sans écran (instance locale) : la carte en clair, et une semaine de 5 jours de 7 h à 20 h avec « + 1 ce week-end », en sombre.
- [ ] Sur le serveur, avec le vrai flux Pronote.

**Lot 4, données** (4 décembre 2026). Dans Données, une carte « Stockage » et la durée dans la carte « Corbeille ». Migration 0031 (`users.trash_days`, 30 par défaut).

- [x] Durée de la corbeille : 7, 30 ou 90 jours ; une autre valeur, 400, rien ne change. Test `la_duree_se_regle_et_les_valeurs_inconnues_sont_refusees` (`tests/reglages_donnees.rs`), test unitaire `seules_les_durees_connues_passent`.
- [x] La purge suit le propriétaire de l'espace : une note de l'espace d'Alice (7 jours) supprimée par Bob (90 jours) il y a 10 jours part ; celle de Bob reste ; un fichier et un espace entier d'Alice partent à 8 jours ; à 90 jours, 60 jours restent et 100 partent. Test `la_purge_suit_le_proprietaire_de_l_espace` (avec `trash::purge_at`).
- [x] Le message après une suppression, la page Corbeille (« reste 7 jours », « effacé dans 7 jours »), la ligne Corbeille de Fichiers et la page de suppression d'un espace donnent la vraie durée ; Bob qui supprime chez Alice voit celle d'Alice. Les confirmations ne citent plus de durée (« Tu pourras l'y restaurer »). Test `les_messages_et_la_corbeille_donnent_la_vraie_duree`.
- [x] Stockage : chaque espace du plus lourd au plus léger, puis la corbeille, avec leur part ; le total suit la jauge de Fichiers (corbeille comprise, sans Temporaire, montré à part) ; les fichiers d'un autre compte n'y sont pas ; sans `FILES_DIR`, la carte le dit. Tests `le_stockage_par_espace`, `sans_fichiers_la_carte_le_dit`.
- [x] L'API (`trash_days`) et le connecteur suivent ; leurs descriptions de la corbeille ne promettent plus 30 jours. Test `l_api_lit_et_change_la_corbeille`.
- [x] Vu dans Chrome sans écran (instance locale), ordinateur en clair et téléphone en sombre. Défaut vu et corrigé : les barres `<progress>` comptaient sur `accent-color`, que Safari ignore ; elles sont maintenant dessinées par la feuille, la jauge de Fichiers comprise. Le total ne passe plus à la ligne sur téléphone.
- [ ] Sur le serveur, avec les vrais fichiers.

**Lot 6, exporter mes données** (4 décembre 2026). Dans Données, « Télécharger l'archive » (`GET /settings/donnees/export.zip`). Fait avant le lot 5, qui touche aux sessions et sera présenté à Rémi avant d'être poussé. Aucune migration, aucune dépendance : l'écrivain ZIP est dans `src/export/zip.rs`.

- [x] L'archive se lit avec un outil standard : Python `zipfile` (avec la vérification de chaque CRC-32) dans les tests, et à la main `unzip -t` et `ditto -x -k` (l'utilitaire d'archive de macOS) sur une archive d'une instance locale. Tests `l_archive_contient_ce_qu_elle_annonce_et_rien_d_un_autre` (`tests/export.rs`), tests unitaires du CRC-32 (valeur de référence), de l'heure DOS, de la structure ZIP64 et d'une entrée plus grosse que le tampon.
- [x] Elle contient ce qu'elle annonce : notes en Markdown rangées par espace et par dossier (`notes/École/Réseaux _ TD/VLAN.md`, noms nettoyés, doublons « (2) »), fichiers tels quels, `taches.csv` (séparateur `;`, champs entre guillemets, pas de formule exécutable), `agenda.ics` (texte échappé, lignes pliées à 75 octets), `LISEZMOI.txt`.
- [x] Rien d'un autre compte : ni les notes de Bob, ni celles de l'espace de Bob qu'Alice a rejoint ; l'export de Bob, lui, les contient. Ni la corbeille, ni Temporaire. Même test.
- [x] Écrite au fil de l'eau (tampon de 64 Kio entre l'écriture et la réponse), jamais recompressée (`Content-Disposition`) ; un export à la fois par compte (sinon le message, et retour à Données) ; un fichier absent du disque est noté dans `erreurs.txt`, l'export continue. Test `un_export_a_la_fois_et_un_fichier_absent_est_signale`. Sans connexion : vers la page de connexion (`il_faut_etre_connecte`).
- [x] Vu dans Chrome sans écran (instance locale) : la carte, en sombre.
- [ ] Sur le serveur : un vrai export (taille, durée, mémoire du service pendant l'export) et l'ouverture de l'archive sur l'iPhone (app Fichiers).

**Lot 5, appareils connectés** (4 décembre 2026). Dans Compte, une carte « Appareils connectés ». Migration 0032 : `user_sessions`, `users.session_epoch`, et la table `sessions` de tower-sessions déclarée à l'identique (`CREATE TABLE IF NOT EXISTS`, sans effet sur une base existante) pour que ses requêtes soient vérifiées à la compilation. **Touche aux sessions : présenté à Rémi avant d'être poussé.**

- [x] La liste montre les sessions du compte seulement (appareil et navigateur, depuis quand, dernière activité), « cet appareil » marqué, un bouton par autre appareil ; aucun identifiant de session dans la page. Test `les_appareils_du_compte_et_seulement_eux` (`tests/appareils.rs`), test unitaire `appareil_et_navigateur`.
- [x] « Déconnecter » coupe vraiment la session : la page suivante de cet appareil redemande la connexion, les autres restent. Une ligne d'un autre compte : 404, rien ne change ; sa propre session : refusé, avec le message. Test `deconnecter_un_appareil_coupe_vraiment_sa_session`.
- [x] « Déconnecter tous les autres » coupe toutes les autres sessions du compte, même une session jamais notée (d'avant la mise à jour) ; celle qui demande reste, les autres comptes ne bougent pas, une nouvelle connexion marche. Test `tous_les_autres_meme_ceux_pas_encore_vus`.
- [x] Changer son mot de passe coupe les autres appareils ; un mot de passe refusé ne coupe rien. Test `changer_son_mot_de_passe_coupe_les_autres` ; `changement_de_mot_de_passe` (`tests/auth.rs`) suit le nouveau message.
- [x] Les lignes des sessions disparues s'effacent toutes les heures. Test `le_menage_efface_les_sessions_disparues`.
- [x] Une session d'avant la mise à jour (sans génération) vaut 0, comme `users.session_epoch` au départ : personne n'est déconnecté par la mise à jour elle-même (lu dans le code, `auth::session`).
- [x] Vu dans Chrome sans écran (instance locale), avec une session iPhone ajoutée par curl.
- [ ] Sur le serveur, avec l'iPhone et le Mac.

**Lot 7, rappels sur l'iPhone** (4 décembre 2026). Nouveau menu Notifications. Migration 0033 (`push_subscriptions`, `push_sent`, réglages des rappels sur `users`). Ses points sensibles (requêtes sortantes vers les services de notification, clés en base, pas de changement de CSP : le service worker de `/sw.js` est déjà permis par `script-src 'self'`) ont été annoncés à Rémi avant de l'écrire (« pousse vas y »). Aucune dépendance de plus : `ring` fait le chiffrement et la signature.

- [x] Le chiffrement suit la RFC 8291 : ses vecteurs de test (annexe A, relus sur rfc-editor.org) sont reproduits octet pour octet (IKM, PRK, CEK, nonce, message entier). Aller-retour avec une vraie clé ECDH, déchiffré comme le ferait l'appareil ; deux envois du même texte diffèrent. Tests `vecteurs_de_la_rfc_8291`, `aller_retour_avec_une_vraie_cle`, `refus` (`src/push/crypto.rs`).
- [x] La signature VAPID (JWT ES256) se vérifie avec la clé publique que reçoit le navigateur ; la clé gardée en base redonne la même. Tests `jeton_vapid_signe_et_verifiable`, et `essai_chiffre_pour_l_appareil_et_signe_par_le_serveur` (`tests/notifications.rs`, faux service local : en-têtes, audience, signature, message déchiffré).
- [x] Un abonnement hors des services connus (http, adresse IP, réseau local, faux sous-domaine, identifiant, autre port) est refusé sans aucune requête ; des clés invalides aussi ; l'adresse n'est jamais montrée. Tests `seuls_les_services_connus` (unitaire, douze cas) et `seuls_les_services_connus_sont_acceptes`.
- [x] Un rappel part une seule fois : tâches du jour à l'heure choisie (urgence normale), un événement 10 min avant (urgence haute), pas celui dans 30 min, rien vers l'appareil d'un autre compte ; cours iCal coupés par défaut, puis envoyés une fois réglés. Test `un_rappel_part_une_seule_fois`.
- [x] Un appareil qui répond « disparu » (410) est effacé ; on ne retire ni ne désabonne que ses propres appareils (404 sinon). Tests `un_appareil_disparu_est_efface`, `retirer_et_desabonner_seulement_les_siens`.
- [x] Réglages des rappels : valeurs connues seulement (400 sinon, rien ne change), « Coupé » partout possible. Test `reglages_des_rappels`. Le service worker est servi à `/sw.js`, sans connexion, et n'ouvre que des pages du site. Test `le_service_worker_est_servi_a_la_racine`.
- [x] Vu dans Chrome sans écran (instance locale), clair et sombre, ordinateur et téléphone. **De bout en bout avec un vrai service** : permission accordée par le protocole DevTools, Chrome s'abonne auprès de Google (FCM), « Envoyer une notification d'essai » part, acceptée par Google (« dernier envoi à l'instant »).
- Écart : les réglages des rappels ne sont pas dans l'API ni le connecteur (rien n'y déclenche de notification, comme le veut la spec ; les réglages pourront y entrer si Hermès en a besoin).
- [x] Sur l'iPhone, dans l'app installée, après `dashu-update` (version b1830f0) : activé et notification d'essai reçue par le service d'Apple, le 4 décembre 2026 (« niquel ça marche », Rémi).
- [ ] Un vrai rappel (tâches du jour, événement, cours) reçu sur l'iPhone.

## Tâches avancées et rappels : avancement

Demandé par Rémi le 4 décembre 2026, cahier des charges dans `SPEC.md` (« Tâches avancées et rappels »), cinq lots poussés un par un sur `v1`.

**Lot 1, invitations, outils, interrupteurs** (4 décembre 2026). Migration 0034 (`notify_invitations`, `notify_jobs`, allumés par défaut). La carte « Rappels » de Notifications devient « Ce qui est notifié ».

- [x] Une invitation faite depuis le site prévient l'invité (« Invitation dans « École » », vers Réglages › Espaces) ; l'acceptation prévient le propriétaire (« … a rejoint « École » », vers la page Membres) ; rien vers les autres. L'envoi part en tâche de fond, la page ne l'attend pas. Test `une_invitation_previent_l_invite_puis_le_proprietaire` (`tests/notifications.rs`).
- [x] Un outil (compression, conversion, téléchargement) qui finit ou échoue après plus de 20 secondes est notifié une fois, avec le fichier obtenu ou l'erreur ; pas un outil court, ni une vignette, ni une tâche en cours. Le relevé des outils ne notifie que les branches où la tâche se termine. Test `un_outil_long_est_notifie_pas_un_court`.
- [x] Chaque interrupteur coupe son type et lui seul. Tests `l_interrupteur_des_invitations_les_coupe`, `un_outil_long_est_notifie_pas_un_court`.
- Comme le veut la spec, une invitation faite par l'API ou le connecteur ne notifie pas.
- [ ] Sur l'iPhone : une vraie invitation et une vraie compression.

**Lot 2, page Tâches en Kanban** (4 décembre 2026). Migration 0035 (`tasks.doing`, `due_time`, `priority`, `note`, table `task_items`). Module `src/tasks/`, gabarits `templates/tasks/`, glisser dans `static/js/tasks.js`. Tests `tests/taches.rs`.

- [x] Un outil Tâches dans le registre (barre latérale, `/go taches`, `g t`, barre du téléphone au choix, masquable par espace), à `/e/<espace>/tasks`. Test `un_outil_masque_ramene_a_l_accueil` ; les tests de `tests/outils_par_espace.rs` le comptent parmi les outils.
- [x] Trois colonnes, À faire, En cours, Fait ; Fait montre les sept derniers jours, puis « Voir les plus anciennes ». Le glisser et le menu « Déplacer vers… » envoient le même formulaire (`POST /tasks/{id}/status`). Tests `trois_colonnes_et_le_glisser`, `filtres_tri_et_fait_sur_sept_jours`.
- [x] Le glisser, vérifié dans Chrome (instance locale) : à la souris en tenant la carte, vers En cours ; au doigt (écran tactile émulé, 390 px) par la poignée, vers l'onglet Fait, sans faire défiler la page ; un simple clic sur la poignée ouvre toujours le menu ; aucune erreur de console. Au doigt, la copie de la carte passe sous le doigt pour laisser voir la cible.
- [x] Filtres (toutes, aujourd'hui, en retard, à venir, sans date) ; dans une colonne, priorité haute d'abord, puis l'échéance. Test `filtres_tri_et_fait_sur_sept_jours`.
- [x] Perso réunit les espaces, avec leur pastille, et choisit l'espace d'une tâche ajoutée. Test `perso_reunit_les_espaces_avec_leur_pastille` ; ajout rapide : `ajout_rapide`.
- [x] Le détail (`/tasks/{id}`) : titre, colonne, priorité, jour et heure, espace, note, sous-tâches (50 au plus). Une saisie refusée (une heure sans jour) revient avec le message et ce qui était tapé. Tests `le_detail_enregistre_tout`, `sous_taches`.
- [x] Cochée depuis le widget, la barre de commandes, l'API ou le Kanban, une tâche quitte « En cours ».
- [x] Un autre compte ne voit ni ne change une tâche, une sous-tâche, un statut qui n'est pas à lui (404). Test `un_autre_compte_ne_voit_ni_ne_change`.
- [x] L'API et le connecteur lisent et changent `status`, `due_time`, `priority`, `note`, et lisent `items` ; `done` et `status` ensemble sont refusés, une heure sans jour aussi. Tests `l_api_lit_et_change_les_nouveaux_champs`, `le_connecteur_change_la_colonne`.
- [x] La démo de dashu.dev/demo a son Kanban (tâches en cours, priorités, heures, sous-tâches). Test `tests/demo.rs`.
- [ ] Sur l'iPhone, dans l'app installée : glisser une carte au doigt.

**Lot 3, tâches récurrentes** (4 décembre 2026). Migration 0036 (`tasks.repeat`, `tasks.next_id`). Règles et dates dans `src/tasks/repeat.rs`. Toutes les coches (Kanban, détail, widget, barre de commandes, API, connecteur) passent par `tasks::set_status`, qui crée ou retire la suivante.

- [x] Chaque jour, en semaine, chaque semaine (jours choisis, sinon le jour de l'échéance), chaque mois (le jour de l'échéance). La suivante tombe au bon jour pour chaque règle, fin de mois comprise (31 janvier, 28 février, 31 mars ; 29 février les années bissextiles). Tests unitaires `prochaines_dates`, test `chaque_regle_au_bon_jour`.
- [x] Cocher garde la tâche cochée et crée la suivante (titre, espace, note, priorité, heure, règle, sous-tâches décochées) ; sans échéance, après aujourd'hui. Cocher deux fois ne la double pas. Test `cocher_une_tache_recurrente_cree_la_suivante_une_fois`.
- [x] Décocher retire la suivante si personne n'y a touché ; modifiée (texte, colonne, sous-tâche cochée…), elle reste, et recocher ne la double pas. Même test.
- [x] Le détail règle la répétition (jours de la semaine en cases, montrées pour « Chaque semaine » seulement) ; ne plus répéter ne supprime rien. Test `le_detail_regle_la_repetition`. La carte du Kanban montre la règle (« chaque jour », « lun., jeu. »).
- [x] L'API et le connecteur lisent et changent `repeat` (forme courte ; `""` l'arrête) ; une règle inconnue est refusée. Test `chaque_regle_au_bon_jour`.
- Le rappel par tâche (lot 4) sera recopié sur la suivante quand il existera.

**Lots 4 et 5** : à venir.

## Mémoire de Claude : avancement

Demandé par Rémi le 8 décembre 2026, cahier des charges dans `SPEC.md` (« Mémoire de Claude »). Le service (`dashu memoire`), le déploiement (`deploy/memoire/`) et l'outil de dashu sont écrits et testés sur le poste de travail (état du 8 décembre 2026, revue de sécurité faite). La partie Claude Code (étape 6) vit sur le PC de Rémi, hors du dépôt, et n'est pas commencée.

Légende : une case cochée cite le test qui la couvre (`fichier::test`). « À confirmer en CI » : ne se vérifie que dans la CI (`tests/deploy/memoire.sh`, bac à sable systemd, rsync), pas coché. « À confirmer en production » : ne se vérifie que dans le conteneur ou sur le PC de Rémi, pas coché.

**Écarts connus.**

- `tools::worker::tests::arguments_de_pandoc` échoue sous Windows seulement : il utilise des chemins Unix. Sans lien avec la mémoire ; la CI (Linux) le passe.
- La partie PC n'est pas encore faite : hooks, profils `CLAUDE_CONFIG_DIR`, barre d'état, gardien côté Windows (notification, cache local).
- Les parties de tests qui posent un lien symbolique (`modifications_hors_du_service_reindexees`, `les_liens_symboliques_ne_sont_jamais_suivis`) ne tournent que sous Unix : sous Windows elles sont sautées, la CI les joue.
- Le dépôt d'un run est du JSON lines et la transcription reste en `transcript.jsonl`, non compressée (la spec de départ disait multipart et `.gz`) ; la spec a été alignée sur le code.

**Étape 1, le vault et son index** : fait, testé en local.

- [x] `ecrire` crée `/srv/memoire/vault/<type>/<slug>.md`, avec l'en-tête YAML (type, description, tags, pinned, created, updated), lisible tel quel par Obsidian. Test `memoire_vault::ecrire_cree_le_fichier_avec_son_entete` ; relecture de styles Obsidian : `modele::tests::frontmatter_reads_obsidian_and_claude_code_styles`.
- [x] Refusés, sans rien écrire : slug invalide ou pris, type inconnu, description vide ou de plus de 200 caractères, corps de plus de 100 000 caractères, plus de 20 tags. Test `memoire_vault::refus_sans_rien_ecrire`.
- [x] Écriture atomique ; un fichier temporaire n'est jamais indexé. Test `memoire_vault::ecriture_atomique_et_temporaires_ignores`.
- [x] Un fichier modifié, ajouté ou supprimé hors du service est réindexé ; `.obsidian/`, la racine et les liens symboliques sont ignorés ; les clés inconnues survivent. Tests `memoire_vault::modifications_hors_du_service_reindexees` (balayage accéléré à 200 ms ; la constante de production est 30 s, `RESCAN_SECONDES`) et `memoire_serveur::les_liens_symboliques_ne_sont_jamais_suivis` (Unix seulement).
- [x] `modifier` ou `ecrire` avec une révision périmée est refusé. Test `memoire_vault::revision_perimee_refusee`.
- [x] `[[x]]`, `[[x|libellé]]`, `[[x#titre]]`, code ignoré, lien manquant gardé. Tests `memoire_vault::liens_wiki`, `liens::tests::trois_formes_de_liens`, `liens::tests::code_ignore_et_doublons`.
- [x] Recherche sans accents, slug et titre avant le corps, tous les mots puis n'importe lequel. Test `memoire_vault::recherche_accents_poids_et_repli`.
- [x] 50 révisions au plus. Test `memoire_vault::cinquante_revisions_au_plus`.
- [x] `dashu memoire reindexer` redonne les mêmes notes, liens et recherches ; les jetons restent valides. Test `memoire_vault::reindexer_redonne_le_meme_index`.
- [x] Archiver et restaurer. Test `memoire_vault::archiver_puis_restaurer`.
- [x] Épinglage : `pinned` refusé par `ecrire` et `modifier`, gardé quand Claude remplace la note, réglé par `dashu memoire epingler|desepingler` ou dans l'en-tête. Tests `memoire_serveur::pinned_est_refuse_par_mcp_et_garde_au_remplacement`, `memoire_serveur::epingler_dans_obsidian_et_en_ligne_de_commande`.

**Étape 2, MCP et API REST** : fait, testé en local.

- [ ] Claude Code se branche avec le jeton `claude`, liste les six outils et les appelle. À confirmer en production (le protocole est couvert par `memoire_serveur::initialisation_et_six_outils`).
- [x] `tools/list` pèse 3 584 octets au plus. Test `memoire_serveur::initialisation_et_six_outils`.
- [x] `contexte` : épinglées, index, ligne de quota, budget, « … N autres notes ». Test `memoire_serveur::contexte_epinglees_index_quota_et_budget`.
- [x] `chercher` avec `linked_to` et `depth` 2 ; « Aucune note. ». Test `memoire_serveur::chercher_voisinage_deux_liens`.
- [x] `lire` : 11 slugs refusés, `section`, trois proches, lectures comptées. Test `memoire_serveur::lire_limites_section_proches_et_compteur` ; bornes d'entrée : `lire_et_chercher_bornent_leurs_entrees`.
- [x] Corps encadré par `<<<note slug=x>>>` … `<<<fin note>>>`, `<<<` devenu `‹‹‹`. Test `memoire_serveur::contexte_et_lire_bornent_le_corps_des_notes`.
- [x] `modifier` : `old` absent ou en double refusé, `append`, `section`, `new_slug`. Test `memoire_serveur::modifier_editions_ajout_section_et_renommage`.
- [x] Secrets refusés (`dashu_…`, `mem_…`, `-----BEGIN`, `sk-ant-`). Test `memoire_serveur::secrets_refuses`.
- [x] Chaque route REST répond comme décrit ; `/api/contexte` rend le texte de l'outil. Test `memoire_serveur::routes_rest`.
- [x] 401, `Origin` 403, lot et méthode inconnue, `GET /mcp` 405, 413 au-delà de 1 Mo. Test `memoire_serveur::authentification_origine_et_protocole`.
- [x] Échecs d'authentification limités par adresse (429, `Retry-After`). Test `memoire_serveur::les_echecs_d_authentification_sont_limites_par_adresse`. Limite de débit par jeton : `limite_de_debit_par_jeton`.
- [x] Jetons `dashu` et `claude-auto` : seuls `contexte`, `chercher`, `lire` ; `ecrire` répond comme un outil inconnu. Test `memoire_serveur::portees_lecture_et_journal`.
- [x] `jeton creer` affiche un jeton `mem_` + 64 hexadécimaux une fois, n'en garde que l'empreinte ; `liste` ne le montre pas ; `revoquer` coupe. Test `memoire_serveur::jetons_en_ligne_de_commande`.
- [x] Le transport JSON-RPC est dans `src/mcp/rpc.rs`, `tests/mcp.rs` est inchangé (`git status` : ni lui ni `src/mcp/` ne sont modifiés). Non rejoué dans cette session : la CI le rejoue.

**Étape 3, runs, relevés de quota et gardien** : fait, testé en local.

- [x] `POST /api/runs` (JSON lines) répond 201 et crée `run.md`, `transcript.jsonl` et `captures/001.png`, indexés. Test `memoire_serveur::depot_d_un_run_avec_capture` ; plafonds de lecture : `runs::tests::depot_captures_ecrites_au_fil_de_l_eau_et_plafonnees`.
- [x] Plus de 50 Mio : 413 ; jeton `dashu` : 403 ; dépôt mal formé : 400. Test `memoire_serveur::depot_refuse_trop_gros_mauvaise_portee_ou_mal_forme`.
- [x] Fichier d'un run en pièce jointe, `nosniff`, `..` et hors du run : 404. Test `memoire_serveur::fichiers_d_un_run`.
- [x] Rétention (90 jours, plafond réduit). Test `memoire_serveur::retention_des_runs`.
- [x] Aucun outil MCP ne renvoie un run (la liste des outils ne parle pas de run). Test `memoire_serveur::initialisation_et_six_outils`.
- [x] `POST /api/quota` : dernier relevé par compte et fenêtre ; pourcentage, fenêtre ou étiquette invalide : 400 ; comptes permis. Tests `memoire_serveur::releves_de_quota`, `au_plus_quatre_comptes_sans_liste`, `memoire_comptes_limite_aux_comptes_nommes`, `la_ligne_de_quota_de_contexte_est_plafonnee`.
- [x] Gardien : 94 %, 95 %, 98 %, fenêtre remise à zéro. Test `memoire_serveur::gardien_seuils_et_compte_vers_qui_basculer`.
- [x] Rythme, cumul et compte conseillé. Tests `memoire_serveur::rythme_cumule_et_compte_conseille`, `modele::tests::rythme_is_elapsed_share`.
- [ ] Aucune route ni commande ne change de compte. Vrai à la lecture du code (aucune route de ce genre), mais aucun test ne le vérifie.

**Étape 4, déploiement dans son propre conteneur** : écrit ; la partie complète est jouée par la CI.

- [ ] `install.sh` installe le service dans un conteneur Debian neuf, `/health` répond, le service n'écoute que sur `127.0.0.1:3100`. À confirmer en CI (`tests/deploy/memoire.sh`, partie complète).
- [ ] Bac à sable (`MemoryMax=128M`, trois dossiers en écriture) : écrire, renommer, archiver, déposer un run. À confirmer en CI.
- [ ] `hardening.conf` (`IPAddressDeny=any`, `PrivateDevices`, `ProtectKernel*`, `SystemCallFilter`, `UMask=0027`) accepté par le conteneur ; `install.sh` ne le retire jamais en silence. À confirmer en CI pour le script, à confirmer en production pour les options dans le conteneur LXC.
- [ ] `memoire-update` : empreinte, échange, `/health`, retour arrière. À confirmer en CI.
- [ ] `memoire-backup` et `memoire-restore` : instantanés rsync en liens durs, dossier à root en 0700, aucun lien suivi. À confirmer en CI.
- [ ] `memoire-epingler` dans le conteneur installé. À confirmer en CI.
- [ ] `tests/deploy/chemins.sh` et `tests/deploy/memoire.sh` passent. À confirmer en CI.
- [ ] En production : conteneur créé, `https://memoire.<tailnet>.ts.net/health` répond depuis le PC, trois jetons créés, un exercice de restauration fait. À confirmer en production.

**Étape 5, l'outil « Mémoire » de dashu** : fait, testé en local.

- [x] Sans `MEMOIRE_URL` ni `MEMOIRE_TOKEN`, l'outil n'existe pas ; une seule des deux : refus de démarrer. Tests `memoire_dashu::sans_reglage_l_outil_n_existe_pas`, `la_configuration_veut_les_deux_variables_sans_rien_reveler`.
- [x] Compte non autorisé ou sans session : 404 partout ; `grant` ouvre, `revoke` referme. Tests `un_compte_non_autorise_recoit_404_partout`, `grant_ouvre_l_outil_et_revoke_le_referme`.
- [x] Notes : liste, recherche, filtres ; note rendue, liens wiki, `<script>` neutralisé. Tests `la_liste_les_epinglees_en_tete_et_la_recherche`, `la_note_rend_les_liens_wiki_et_nettoie_le_contenu` ; image distante devenue lien : `notes::markdown::tests::images_distantes_deviennent_des_liens_dans_la_memoire`.
- [ ] Graphe dessiné sur `<canvas>` (retravaillé le 8 décembre 2026), sans erreur de CSP ni de console, toujours là après une navigation htmx. Fait : le nombre de liens est le même en en-tête et sous le dessin (liens distincts entre deux notes, sans doublon ni double sens ; `Graphe::nb_liens`) ; cadrage automatique sur tout le graphe, étiquettes posées sans chevauchement (une étiquette sans place est masquée, elle revient au survol ou au zoom) ; couleur de l'espace actif lue sur `--accent` (note = rond blanc cerclé, épinglée = pleine, à écrire = pointillé gris ; le type s'affiche au survol) ; bascule 2D / 3D (`<button aria-pressed>`, choix gardé dans `localStorage`), 3D en perspective sans bibliothèque (glisser = tourner, molette = zoom, profondeur par la taille et la pâleur, rotation lente coupée en mouvement réduit). Les données, la page, le bouton, la légende, le nombre de liens et le branchement sont testés (`le_graphe_json_et_la_page_du_canvas`, `le_graphe_se_rebranche_a_chaque_navigation`, `le_service_reel_et_dashu_de_bout_en_bout`, `modele::tests`), le dessin a été regardé dans Edge (2D et 3D, thèmes clair et sombre, espaces Perso et École, 21 notes dont 3 épinglées) ; reste à confirmer en production avec un vrai trackpad (glisser, molette, pincement) et sur téléphone.
- [x] Runs : filtres, détail avec rapport et captures, fichiers isolés. Tests `les_runs_se_filtrent_par_compte_et_par_statut`, `le_detail_d_un_run_montre_le_rapport_et_les_captures`, `les_fichiers_des_runs_sont_relayes_isoles_et_jamais_en_html`.
- [x] Quota par compte et cumulé ; bandeau à 95 % et 98 % ; cumul et compte conseillé repris du service. Tests `le_quota_par_compte_et_cumule`, `le_bandeau_previent_a_95_et_dit_ou_basculer_a_98`, `le_quota_prend_le_cumul_et_le_conseil_du_service`.
- [x] Zip du vault relayé en continu. Tests `le_vault_se_telecharge_en_zip`, `le_zip_du_vault_est_relaye_en_continu`, `un_zip_coupe_par_le_service_n_est_pas_pris_pour_un_zip_complet`.
- [x] Service arrêté : « Mémoire injoignable » en 5 secondes au plus, le reste marche. Tests `service_arrete_memoire_injoignable_et_le_reste_de_dashu_marche`, `service_lent_le_delai_est_respecte`.
- [x] `MEMOIRE_TOKEN` n'apparaît ni dans une page, ni dans une réponse, ni dans les journaux. Tests `le_jeton_n_est_jamais_expose`, `un_refus_du_service_est_dit_sans_secret`, `client::tests::le_jeton_n_est_pas_dans_le_debug`.
- [x] `tests/memoire_dashu.rs` joue l'outil contre le vrai routeur ; aucune écriture vers le service. Tests `l_outil_n_envoie_que_des_lectures_et_n_a_aucune_route_d_ecriture`, `memoire_bout_en_bout::le_service_reel_et_dashu_de_bout_en_bout`.
- [x] Outil masqué partout (registre, `/go`, réglages des espaces) sans les deux variables. Test `memoire_dashu::sans_reglage_l_outil_n_existe_pas`.

**Étape 6, côté Claude Code** : pas commencée (PC de Rémi).

- [ ] Une nouvelle session reçoit le contexte au démarrage ; service arrêté, elle démarre quand même en 2 secondes au plus. À confirmer en production.
- [ ] `sync-profils.ps1` : mêmes CLAUDE.md, `settings.json`, `hooks/`, déclaration MCP, `autoMemoryEnabled: false`, sans identifiant de connexion. À confirmer en production.
- [ ] Anciens fichiers de mémoire passés dans le vault. À confirmer en production.
- [ ] Une note écrite par Claude apparaît dans dashu et dans le vault. À confirmer en production (le service et l'outil sont testés ensemble par `memoire_bout_en_bout::le_service_reel_et_dashu_de_bout_en_bout`).
- [ ] Un sous-agent avec capture donne un run complet, au bon compte. À confirmer en production.
- [ ] Barre d'état : « <compte> 5 h …% · 7 j …% (rythme …%) », un relevé par minute. À confirmer en production.
- [ ] Relevés simulés à 95 % puis 98 % : une notification Windows par seuil, message dans la session, bandeau, aucun changement de compte. À confirmer en production.
- [ ] Après la bascule à la main, même contexte et bons comptes. À confirmer en production.
- [x] STATUS et README à jour (8 décembre 2026).

## Atelier : avancement

Demandé par Rémi le 10 décembre 2026, cahier des charges dans `SPEC.md` (« Atelier : Claude Code sur le serveur »), avec l'exigence d'un usage sans couture : une commande d'installation, des jetons jamais vus, un geste par validation. État du 10 décembre 2026 : **le code de `deploy/atelier/` est écrit et testé avec de faux outils ; rien n'a encore tourné dans un vrai conteneur ni sur l'hôte Proxmox, et aucun critère n'est vérifié.**

Légende. « Testé avec de faux outils » : `tests/deploy/atelier.sh`, lancé sous Git Bash avec de faux `pct`, `pvesh`, `tailscale`, `ssh`, `curl` et un faux service de mémoire, la section de test est citée. Ce test ne prouve que la logique des scripts, pas leur effet réel. « À vérifier sur place » : ne se vérifie que sur l'hôte de Rémi, dans le conteneur `atelier` ou dans l'app Claude. « À faire » : rien d'écrit pour ce critère. La section `atelier-installation` (installation pour de vrai, en root, dans la CI) est écrite mais n'a pas encore tourné.

**Écarts connus.**

- Fait : `deploy/memoire/memoire-admin`, six actions, testé dans `tests/deploy/memoire.sh` (CI incluse). Fait aussi : `deploy/atelier/` (scripts du conteneur, `creer.sh`, hooks bash), `tests/deploy/atelier.sh`, les étapes de CI et la section du README.
- **Revue de sécurité du 10 décembre 2026** (1 bloquant, 9 importants, 12 mineurs) : corrigée dans le code le même jour, pas encore relue une seconde fois ni essayée sur place. Le bloquant (B1, `/proc/<pid>/root` depuis le bac à sable imbriqué) a conduit au **gardien des clés** : l'utilisateur `atelier-cles` détient seul la clé GitHub, les clés SSH et, par son relais, les jetons de la mémoire ; le push passe par `atelier-push <empreinte>` ; Taildrop est retiré ; `creer.sh` exige l'empreinte d'un commit relu ; deux gestes uniques (règle d'accès Tailscale, règle de branche GitHub) sont décrits dans le README. Mineurs restés ouverts : m2 (quota : compte pris dans le corps, `resets_at` sans borne haute), m5 (`claude auth login` sans nouveau pseudo-terminal), m9, m10 (`deploy/hermes/install.sh` lu dans le conteneur dashu), m11, m12 (réserve sur le pilote du portfolio), et le PATH reçu en tête dans `atelier-etat`, `atelier-update` et `atelier-connexion` (lancés par root ou systemd seulement).
- Plusieurs points de la doc de Claude Code restent à éprouver (voir « Points ouverts » de la spec) : un `/proc` neuf pour le bac à sable dans le LXC (`/var/lib/atelier/bac-a-sable`), un serveur MCP en `http://127.0.0.1`, `/login` depuis l'app, la barre d'état en session interactive sur le serveur, les questions du premier lancement, `--continue` avec `--remote-control`, systemd avec tmux, les réglages imposés dans la session, `pct exec` et l'entrée standard, `git push --dry-run` contre GitHub.

**Création, `creer.sh`** : code écrit, testé avec de faux outils ; à vérifier sur place.

- [ ] `creer.sh` crée le conteneur (non privilégié, `nesting=1`, disque sur `ssd2`, `/dev/net/tun`), l'installe, et finit sur un récapitulatif sans `✘`. Testé avec de faux outils (section `creer`) ; à vérifier sur place (hôte).
- [ ] Relancer `creer.sh` ne casse rien : tout est `✔ déjà fait` ; un élément retiré à la main est remis ; les données de `/srv/atelier` ne bougent pas. Testé avec de faux outils (section `creer`, faux `pct`) ; à vérifier sur place.
- [ ] Trois questions seulement (Tailscale, GitHub, connexions), dans cet ordre ; sans terminal, arrêt avant de rien créer. Testé avec de faux outils (section `creer`) ; à vérifier sur place.
- [ ] Aucun jeton dans `ps`, un journal ou à l'écran ; `atelier-secret` refuse un nom ou une valeur hors liste. Testé avec de faux outils (sections `creer` et `atelier-secret`) ; à vérifier sur place (`pct exec` transmet-il bien l'entrée standard ?).
- [ ] `/etc/atelier/secrets/` à root en 0700 (fichiers en 0600), illisible par `atelier` ; `atelier` sans groupe `sudo`. Testé avec de faux outils (section `atelier-secret`, droits simulés sans root) ; la section `atelier-installation` (vrai root, CI) n'a pas encore tourné ; à vérifier sur place.
- [ ] Rien de l'atelier ne s'exécute sur l'hôte ; ce que l'hôte lance vient d'un commit relu (`--commit` exigé), jamais de `v1` ; `memoire-admin` de ce commit posé tel quel. Testé avec de faux outils (section `creer` : arrêt sans empreinte, `memoire-admin` identique, rien lu sur `v1`, texte des conteneurs filtré) ; à vérifier sur place.
- [ ] L'atelier porte `tag:atelier` et la règle d'accès le limite à `memoire:443`, `memoire:22`, `dashu:22` (le portfolio n'y figure plus depuis le 11 décembre 2026). `creer.sh` le vérifie et affiche le texte exact (section `creer`, étiquette absente) ; à vérifier sur place (console Tailscale, essai de connexion vers Proxmox qui doit échouer).

**Services et premier lancement** : code écrit (`atelier@.service`, `atelier-serveur`, `atelier-connexion`), sans test de comportement ; à vérifier sur place.

- [ ] `atelier@compte1` et `atelier@compte2` actifs, chaque session dans l'app du bon compte seulement. À vérifier sur place.
- [ ] Le premier lancement ne pose aucune question à Rémi ; une question inconnue est signalée, jamais devinée. À vérifier sur place.
- [ ] `kill` de `claude` : relance en 30 s, session de retour ; arrêt par Ctrl+C envoyé à tmux, sessions remises en service. À vérifier sur place.
- [ ] Depuis l'iPhone : nouvelle session, modification de fichier, permission acceptée dans l'app, notification reçue. À vérifier sur place.

**Connexions et mises à jour.**

- [ ] `atelier-etat` donne la fin de connexion de chaque compte ; alerte à 5 jours dans la session des deux comptes. Code écrit, testé avec de faux outils (sections `atelier-etat` et `hooks`, date simulée) ; à vérifier sur place.
- [ ] `atelier-connexion <compte>` redonne une session en ligne sans toucher à l'autre compte. Code écrit ; à vérifier sur place.
- [ ] `atelier-update` : redémarrage des deux serveurs, un par un, seulement si la version a changé. Code écrit, testé avec de faux outils (section `atelier-update`, version simulée) ; à vérifier sur place.

**Permissions, CLAUDE.md et GitHub.**

- [ ] `atelier-push <empreinte>` demande un clic (empreinte et titre) et pousse ce commit sur `v1`, rien d'autre ; `git push` sous toutes ses formes est refusé ; un commit qui ne descend pas de `v1`, un paquet d'un autre commit, une autre cible sont refusés ; un `.git/config` piégé n'a aucun effet. Testé contre de faux dépôts GitHub locaux (section `gardien`) et décisions du hook (section `hooks`) ; le clic dans l'app et le push réel sont à vérifier sur place.
- [ ] `atelier-dashu update` et `atelier-memoire update` demandent un clic ; une commande composée qui cite une commande hors du bac à sable est refusée (I9). Règles `ask` (section `atelier-statique`) et hook `controle-bash.sh` (section `hooks`, 25 formes refusées ; seconde revue : Monitor jugé comme Bash, WebSocket de Monitor en « ask ») ; à vérifier sur place.
- [ ] Le CLAUDE.md global arrive sans geste par la note `claude-md-global`, proposé, jamais installé seul. Testé avec de faux outils (section `hooks`) ; à vérifier sur place.
- [ ] Modifier le CLAUDE.md d'un profil, ou un `CLAUDE.md` ou `.claude/` de dépôt, demande un clic ; l'écriture par Bash est refusée ; un `CLAUDE.md`, `AGENTS.md`, `.claude/rules/` ou une skill dans un sous-dossier d'un clone ou du cache n'est pas chargé (seconde revue : `claudeMdExcludes`, `strictPluginOnlyCustomization`, motifs vérifiés par la section `atelier-statique`, à vérifier sur place avec `/memory`) ; `skills/`, `agents/`, `commands/` et réglages du profil sont à root. Règles écrites (section `atelier-statique`), propriétaires vérifiés par la section `atelier-installation` (CI, pas encore tournée) ; à vérifier sur place.
- [ ] Seul le serveur MCP `memoire` est chargé (`claude mcp list`), aucun connecteur de claude.ai ; `claude mcp add` est refusé ; dans un profil, Edit refuse tout sauf `CLAUDE.md` (`shell-snapshots/`, `rules/`, `memoire/`…) ; le mode plan écrit dans `code/<compte>/plans`. Seconde revue : `managed-mcp.json`, règles et `plansDirectory` contrôlés (section `atelier-statique`), dossiers vérifiés par la section `atelier-installation` ; à vérifier sur place.
- [ ] Mode `auto` actif ; `bypassPermissions` refusé ; réglages imposés, hooks et réglages de profil hors d'atteinte de Claude. Réglages écrits et contrôlés par la section `atelier-statique` (contenu seulement) ; à vérifier sur place.
- [ ] Clone et fetch par HTTPS sous le bac à sable ; push par le gardien des clés après un clic ; clé illisible sous `atelier`. Code écrit (`atelier-push`, `atelier-cles-serveur`, `creer.sh`) ; la séparation des utilisateurs est vérifiée par la section `atelier-installation` (CI) ; à vérifier sur place.
- [ ] `atelier-ci` rend l'état du dernier run de `v1` sans jeton, au plus 3 appels par minute. Code écrit, testé avec de faux outils (section `atelier-ci`, faux `curl`) ; à vérifier sur place.
- [ ] `atelier-ci journal` (D9) : job et étape en échec, fin du journal (150 lignes, 16 Kio), sans séquence de terminal ni jeton ; run vert ou en cours dit sans appel au journal ; run de `v1` et du dépôt lu par le gardien ; un appel par action toutes les 20 s. Code écrit, testé avec un faux `curl` (section `atelier-ci-journal`) ; à vérifier sur place (jeton réel : « Actions : read and write » suffit-il aux routes `jobs/<id>/logs`, `runs/<id>/jobs` ?).
- [ ] `atelier-ci relancer` (D10, sans clic depuis le 11 décembre 2026) : relance les jobs en échec du dernier run rouge de `v1` seulement ; refusé sur un run vert ou en cours, ou déjà relancé deux fois (`run_attempt`) ; toute autre forme refusée par le hook, le client et le gardien. Code écrit, testé avec un faux `curl` ; à vérifier sur place (GitHub refuse-t-il `rerun-failed-jobs` sur un run en cours ?).
- [ ] Le jeton GitHub ne se voit jamais (arguments, `ps`, journal du gardien, sorties) ; `atelier-secret GITHUB_TOKEN` refuse un autre format, le range chez le gardien en 0600 ; `atelier` ne le lit pas. Testé avec de faux outils ; la lecture refusée à `atelier` est vérifiée par la section `atelier-installation` (CI) ; à vérifier sur place.
- [ ] Chromium (D11) : `/usr/bin/chromium-headless-shell` installé par `install.sh` (`/usr/bin/chromium` ne démarre pas dans le bac à sable : socket Unix refusée, constat du 12 décembre 2026) ; capture d'une page de dashu par `playwright-core` avec `executablePath` et `--no-sandbox`, dans le bac à sable. Écrit ; à vérifier sur place (taille des paquets, chemin du binaire, démarrage sous bubblewrap).

**Mémoire, hooks et gardien.**

- [ ] Contexte reçu au démarrage, `chercher` répond, un sous-agent donne un run au bon compte et sans secret. Hooks écrits, testés contre un faux service (section `hooks`, faux secrets filtrés) ; à vérifier sur place.
- [ ] `CLAUDE_CODE_BRIDGE_SESSION_ID` présent dans un hook ; `barre-vue.txt` doit contenir `rate_limits=oui` (la barre d'état tourne en session interactive : essai du PC du 11 décembre 2026). Traces écrites (`barre-vue.txt`, `contexte-vu.txt`) et testées avec de faux outils (section `hooks`) ; à vérifier sur place, c'est la seule façon de le savoir.
- [ ] Relevé simulé à 95 puis 98 % : alerte dans la session, bandeau, aucun changement de compte. Testé avec de faux outils (section `hooks`, barre d'état, `memoire-releve.sh`, `memoire-gardien.sh`) ; à vérifier sur place.
- [ ] Après une bascule, même contexte de mémoire ; un commit de `code/compte1/dashu` se récupère dans `code/compte2/dashu` sans push. À vérifier sur place.

**Secrets, accès et révocation.**

- [ ] Claude ne lit ni jeton ni clé : ni par chemin (`/etc/atelier/`, `/var/lib/atelier-cles/`, `/run/credentials/`), ni par `/proc/<pid>/root|cwd|fd|environ|mem` d'un processus du gardien ; `.credentials.json` refusé à Read. Aucune règle `/proc` dans les réglages (retirées le 11 décembre 2026 : bubblewrap refusait de démarrer ; section `atelier-statique`) ; la séparation d'uid est éprouvée par la section `atelier-installation` (CI, root) ; à vérifier sur place, avec `/var/lib/atelier/bac-a-sable` qui doit valoir `complet` (seconde revue : le mode imbriqué n'est jamais activé ; `indisponible` donne `✘ 9b` dans `creer.sh`, section `creer`).
- [ ] Depuis une commande Bash de Claude, ni la socket du gardien des clés (`/run/atelier-cles/socket`), ni celle de tmux, ni aucune autre socket Unix ne répond (`socat - UNIX-CONNECT:/run/atelier-cles/socket` échoue), et `/sandbox` n'a pas d'onglet Dependencies (filtre seccomp présent). Seconde revue : dossier caché au bac à sable et filtre posé par `install.sh` (section `atelier-statique`) ; à vérifier sur place.
- [ ] Le relais de la mémoire : jeton choisi selon le chemin, chemins hors liste refusés, rien qui fuit, flux SSE de `/mcp` transmis. Testé avec le vrai relais contre un faux service (section `hooks`) ; le contrôle de l'appelant (`/proc/net/tcp`) et le MCP réel sont à vérifier sur place.
- [ ] `atelier-dashu` et `atelier-memoire` : actions de la liste seulement, vérifiées par la commande et par le gardien ; refus de `"status; id"` et d'`epingler`. Testé jusqu'au gardien (section `atelier-commandes`, faux `socat` et `ssh`) ; à vérifier sur place.
- [ ] `atelier-portfolio` (décision D6 du 11 décembre 2026) : sans argument (refusé, code 2), une requête HTTPS vers `https://remim.me/`, « portfolio : en ligne (200, 180 ms) » (code 0 pour 2xx et 3xx) ou « hors ligne (…) » (code 1) ; ni clé, ni SSH, ni gardien ; hors du bac à sable, `curl -q` sous `env -i`. Testé avec un faux `curl` (section `atelier-commandes`) et par `creer.sh` (étape 7 : avertit seulement si le site ne répond pas, ne touche plus au conteneur portfolio) ; à vérifier sur place : `atelier-portfolio` depuis une session de l'atelier, et que l'exception `excludedCommands` couvre bien la commande sans argument.
- [ ] Les sessions s'appellent **Chat (1)** (compte1) et **Chat (2)** (compte2) dans l'app Claude (Code) : `claude --remote-control "Chat (N)"` (session interactive, plus le mode serveur `claude remote-control`), un seul argument à travers tmux, avec `--continue` quand une conversation existe et une garde anti-boucle de 3 échecs. Testé avec un faux `tmux` et un faux `claude` (section `atelier-serveur`) ; à vérifier sur place : nom après `--continue`, premier `--continue`, questions du premier lancement, arrêt par deux Ctrl+C (voir « Points ouverts » de la spec).
- [ ] Révoquer une clé de l'atelier coupe l'atelier, pas Hermès ni le PC ; supprimer la clé de déploiement coupe le push. À vérifier sur place.
- [ ] Règle de branche GitHub : ni force-push ni suppression sur `main` et `v1` ; la clé de déploiement ne crée ni ne met à jour d'autre branche que `v1`. Geste unique décrit dans le README ; à vérifier sur place (GitHub ne permet pas de limiter une clé de déploiement à une branche : approximation par ruleset).
- [ ] `tests/deploy/atelier.sh` et `tests/deploy/memoire.sh` passent ; README à jour. Écrits ; `atelier.sh` passe sous Git Bash avec de faux outils, pas encore vu en CI ; README à jour (section « Atelier »).

## Validation des mises à jour sur l'iPhone : avancement

Demandée par Rémi le 12 décembre 2026, cahier des charges dans `SPEC.md` (« Validation des mises à jour sur l'iPhone »). **Étape 1 de l'ordre de livraison faite** (12 décembre 2026) : `dashu-update --commit`, `memoire-update --commit`, `creer.sh --sans-terminal`. Changement sensible (`deploy/lxc/`) : à relire avant de pousser. **Étape 2 faite** (12 décembre 2026) : la table, `dashu validation` et `dashu-validation`, les deux routes, la notification et le service worker, avec `tests/validation.rs`. **Étape 3 faite** (12 décembre 2026) : l'agent de l'hôte (`deploy/hote/` : `dashu-valideur`, ses deux unités, `installer.sh`) et `tests/deploy/valideur.sh` dans la CI. **Étape 4 faite** (12 décembre 2026) : l'action `valider` du gardien des clés, `atelier-valider`, le hook, l'exception du bac à sable et la ligne des consignes de l'atelier, avec la section `valider` de `tests/deploy/atelier.sh`. Changement sensible (le gardien) : à relire avant de pousser. Rien n'a tourné sur le vrai Proxmox ni avec une vraie passkey. Les étapes 5 et 6 restent à faire (page publiée, mise en place sur place).

- [ ] `dashu-update --commit S` : autre commit refusé (code 1, rien d'installé), bon commit installé, « déjà à jour » si c'est celui en service, sans option comme avant, mode `sources` refusé, format et option inconnue refusés (code 2). Test : `tests/deploy/installation.sh`, étape « 3 bis » (section `update-commit`), qui tourne en root dans la CI. Vérifié ici seulement en local, sans root : les refus (format, option inconnue, mode `sources`, autre commit) contre une fausse archive servie en `file://`, et l'arrivée du bon commit jusqu'à « Mise à jour : … » ; l'installation elle-même est à confirmer en CI.
- [ ] `memoire-update --commit S` : les mêmes cas, sauf le mode `sources` (il n'existe pas pour la mémoire). Test : `tests/deploy/memoire.sh`, étape « 7 bis » (partie complète, root, CI) ; les refus de format et d'option passent aussi dans la partie statique. Même réserve : le reste est à confirmer en CI.
- [x] `creer.sh --sans-terminal` : aucun conteneur créé ; une étape qui poserait une question finit en ✘ sans attendre ; une relance sur un atelier complet finit en ✔. Testé avec de faux outils : `tests/deploy/atelier.sh --section creer-sans-terminal` (Tailscale non relié, clé GitHub sans écriture, compte non connecté, conteneur absent, atelier complet sans `/dev/tty`) ; la section `creer` passe toujours. À vérifier sur place, comme le reste de `creer.sh` : l'agent de l'hôte (étape 3).

Étape 4, la commande de l'atelier (`tests/deploy/atelier.sh --section valider`, contre un faux `socat` qui lance la copie du vrai gardien ; toutes les sections de `atelier.sh` passent ici, sans root ; shellcheck et la section `atelier-installation` ne tournent qu'en CI, pas encore vue) :

- [ ] `atelier-valider` écrit le souhait par le gardien : `/var/lib/atelier-cles/souhait`, une ligne (la date en secondes Unix, 10 chiffres, la forme que lit `dashu-valideur`), écrite d'un coup (fichier temporaire puis `rename`), 0600 ; réponse « souhait enregistré : si la CI de v1 est verte, Rémi reçoit la notification » (code 0). Moins de 10 minutes après : « trop tôt : réessaie dans N min » (arrondi à la minute au-dessus), code 1, rien d'écrit. Un argument (`x`, vide, `--force`, une date, `x; id`, `$(id)`, deux arguments) : code 2 chez le client, le gardien jamais joint ; `valider x`, `valider <date>`, `VALIDER`… envoyés au gardien en direct : code 2. Vérifié ici (test : `atelier-valider`, section `valider`). Reste à voir en CI (section `atelier-installation`, root, vraie socket) : sous l'utilisateur `atelier`, le souhait est écrit par `atelier-cles` (0600), `atelier` ne peut ni le lire ni l'écrire, et un second appel répond « trop tôt ».
- [x] Le hook `controle-bash.sh` laisse passer `atelier-valider` seule et telle quelle (espaces autour compris, et sous Monitor), sans aucun « ask » ; il refuse 22 formes composées ou modifiées (argument, `;`, `&&`, `||`, tube, redirection, `cd …&&`, chemin, variable, `$(…)`, accent grave, retour à la ligne, `&`, `bash -c`, `echo`, `.sh`…) ; un nom de branche `atelier-valider-…` passe. Exception du bac à sable : `atelier-valider` (forme exacte), aucune règle `ask` ni `deny`. Test : `atelier-valider-hook` (section `valider`) et `atelier-statique`. À vérifier sur place : que la commande passe vraiment sans clic dans une session (mode `auto` : le classifieur relit encore la commande, comme `atelier-ci relancer`).

Choix faits là où le cahier des charges est muet (étape 4) :

- **Préfixe** : la réponse commence par « gardien des clés : », comme toutes celles du gardien ; le texte du SPEC suit.
- **Dernier souhait illisible** (fichier abîmé) ou **dans le futur** (horloge reculée) : le nouveau souhait est accepté, comme la limite de fréquence de `atelier-ci` ; sinon un fichier abîmé bloquerait `atelier-valider` pour toujours. L'agent de l'hôte ignore de toute façon une date plus petite que la dernière lue.
- **Verrou** : deux appels en même temps (la socket en accepte quatre) passent l'un après l'autre (`souhait-verrou`, chez le gardien), pour que les 10 minutes tiennent.
- **Exception du bac à sable** : seulement la forme exacte `atelier-valider` (pas de `atelier-valider *`) : une forme avec argument reste dans le bac à sable, où le client la refuse avant tout (et la socket y est cachée).
- **Installation** : `install.sh` pose `atelier-valider` dans `/usr/local/bin` ; rien d'autre (le gardien crée le fichier au premier souhait). Pour l'atelier en place, il faut un `creer.sh` (ou `install.sh --commit`) depuis un commit relu qui le contient.

Étape 3, l'agent de l'hôte (`tests/deploy/valideur.sh`, treize sections, contre de faux `pct`, `curl` et `id`, avec une vraie clé P-256 créée par openssl qui signe au format WebAuthn ; toutes passent ici, sans root, en une minute ; shellcheck n'est pas installé ici : il ne tourne qu'en CI, pas encore vue) :

- [x] Un Oui valable pour la demande active : `memoire-update --commit S`, `dashu-update --commit S`, puis `creer.sh --commit S --sans-terminal` téléchargé à l'adresse de `S`, dans cet ordre, exactement ; `dernier` = `S`, « faite » déposée, fichiers d'état en 0600. Test : `valideur-assertion-valide`.
- [x] Refus sans aucune commande, la raison au journal et dans dashu (« refusée : … ») : origine `https://app.dashu.dev`, `https://dashu.dev` ou `http://valider.dashu.dev` ; `crossOrigin` vrai ; `topOrigin` ; `webauthn.create` ; challenge d'une autre demande ; empreinte du site autre ; UP, UV baissés ; ED levé ; signature modifiée d'un octet ; signature d'une autre clé ; autre identifiant ; `clientDataJSON` de plus d'1 Kio, `authenticatorData` de 38 octets, signature de plus de 72 octets ; base64url de longueur impossible ou non canonique ; demande expirée (close, la réponse n'est même pas lue) ; rejeu (même réponse, et même copie de la demande remise en place) ; Oui après `oublier`. Tests : `valideur-refus`, `valideur-assertion-valide`.
- [x] Réponses de dashu piégées (`$(…)`, `` `…` ``, `;`, deux lignes, 20 Kio, champs en trop ou en moins, `OUI`, espace en tête ou en fin, `cle …` pour une demande, réponse vide) : ignorées, notées, la demande reste active, rien n'est exécuté. Test : `valideur-sortie-piegee`.
- [x] Souhait : seule une date de 10 chiffres (sans zéro en tête), plus grande que la dernière lue, pas dans le futur et de moins de 2 h compte ; souhait piégé (`;`, `$(…)`, deux lignes), trop long, ancien, futur, plus ancien, atelier qui ne répond pas : rien, noté, GitHub jamais lu ; un souhait qui attend expire en une ligne, sans demande. Test : `valideur-souhait`.
- [x] Demande : jamais sans souhait ; run en cours, rouge, annulé, en dépassement, d'une autre branche ou d'un autre dépôt, sommet qui a bougé, comparaison `diverged`, `behind` ou `identical`, `S` = `dernier`, `head_sha` ou statut piégés : le souhait attend ; une seule demande par `S` ; la sixième en 24 h attend, une place se libère 24 h plus tard ; octets déposés = copie de l'agent, à l'octet. Test : `valideur-demande`.
- [x] Résumé : fichiers de `deploy/` seulement (un renommage depuis `deploy/` compte), portées `hote`, `atelier`, `dashu`, `memoire`, `autre`, état inconnu en `autre`, nombres faux à 0, contrôles C0 et C1, sens d'écriture et largeur nulle retirés, titres coupés à 100 caractères, 20 commits sur 25, 50 fichiers sur 60 ; `atelier` dans les actions seulement avec `deploy/atelier/` ou `memoire-admin` ; liste de GitHub coupée (300 fichiers) : pas de demande. Test : `valideur-resume`.
- [x] Un échec (mémoire, dashu, atelier, téléchargement de `creer.sh`) arrête la suite ; `dernier` ne bouge pas ; « échouée » déposée avec l'action et son code. Test : `valideur-execution`.
- [x] Une nouvelle demande annule l'ancienne chez l'agent et dans dashu ; un Oui signé pour l'ancienne est refusé (challenge). Test : `valideur-une-seule-demande`.
- [x] GitHub : aucune requête sans souhait ; une toutes les 3 minutes au plus avec un souhait ; trois quand une demande naît ; plus rien une fois le souhait consommé. Test : `valideur-github-limite`.
- [x] Verrou : un passage pendant qu'un autre tient le verrou ne fait rien ; commande inconnue ou argument en trop : code 2. Test : `valideur-verrou`.
- [x] Enregistrement : empreinte affichée (celle de la SPKI, calculée par l'agent) ; « non » n'écrit rien ; « oui » écrit `cle.pem` et `identifiant` (0600) ; une nouvelle clé remplace l'ancienne ; secp256k1, autre courbe, point hors de la courbe, `webauthn.get`, autre origine, autre challenge refusés, clé inchangée ; `oublier` efface la clé. Test : `valideur-enregistrement`.
- [x] `installer.sh` : sans `--commit` de 40 caractères hexadécimaux minuscules, code 2 et rien de fait ; sinon l'agent et les unités pris à ce commit, `/var/lib/dashu-valideur` en 0700, `dernier` = C en 0600, timer activé. L'agent ne cite ni `deploy/hote/` ni son propre chemin, n'évalue rien (ni `eval`, ni `source`, ni `sh -c`) et ne lance qu'un bash, sur `creer.sh` rangé dans un fichier (contrôle statique). Tests : `valideur-installation`, `valideur-statique`.

À vérifier sur place (étape 6) : `pct exec` qui transmet l'entrée standard (`deposer`, `resultat`) ; le nom des conteneurs dans `pct list` ; `pct exec` sous le timer (umask, PATH, `HOME=/root`) ; une mise à jour coupée par le délai (`timeout` arrête `pct exec`, pas forcément la commande dans le conteneur) ; une vraie assertion de l'iPhone (format DER, drapeaux, `crossOrigin` absent ou faux) ; une vraie SPKI de passkey ; `creer.sh --sans-terminal` lancé par l'agent.

Choix faits là où le cahier des charges est muet (étape 3) :

- **Commande du timer** : `dashu-valideur passe` (le SPEC nomme seulement `enregistrer`, `oublier`, `etat`). Sans argument ou avec un argument en trop : code 2.
- **`servi`** garde la date du dernier souhait **traité** : une demande née, ou un souhait expiré (sans quoi l'expiration serait notée à chaque passage).
- **Pas encore de souhait** (le fichier du gardien n'existe pas : `head` sort avec le code 1, sans rien écrire) : silencieux, sinon le journal noterait « l'atelier ne répond pas » toutes les 30 secondes jusqu'au premier `atelier-valider`. Tout autre échec de `pct exec` (conteneur arrêté, délai de 10 s) est noté.
- **Souhait déjà lu** (la même date) : silencieux, c'est l'état normal entre deux souhaits ; une date plus petite que la dernière lue, ou dans le futur, est notée. Un souhait de plus de 2 h est noté une fois.
- **Un Oui refusé close la demande** (dashu passe la ligne à `refusee` ; elle ne peut plus recevoir de réponse) ; une réponse de forme inconnue, elle, est ignorée et la demande reste active.
- **Liste de fichiers de GitHub coupée** (300 fichiers ou plus dans la comparaison) : pas de demande, le souhait attend puis expire (un résumé coupé pourrait cacher un fichier de `deploy/`) ; mise à jour à la console. Avec plus de 250 commits, GitHub ne rend pas tous les commits : `commits_total` reste juste, les 20 titres peuvent ne pas être les derniers.
- **Renommage** : un fichier qui quitte ou rejoint `deploy/` compte (ancien ou nouveau nom) ; noms de fichiers coupés à 200 caractères. Une demande de plus de 16 Kio n'est pas créée (notée au journal).
- **Enregistrement** : la réponse `cle` (étape 2) n'a pas d'`authenticatorData` : l'agent ne peut pas y vérifier l'empreinte du site ni UP et UV (le SPEC les demande). Ces trois contrôles sont faits à chaque Oui ; à l'enregistrement, c'est la comparaison des empreintes qui garantit la clé. Il vérifie le reste (type, challenge, origine, `crossOrigin`, `topOrigin`), la SPKI (91 octets, début fixe de P-256) et le point (openssl). Empreinte affichée en 5 groupes de 4 séparés par une espace. Pendant l'enregistrement, une demande active est annulée (dashu n'a qu'une ligne en attente).
- **Délai du service** : 80 minutes (10 + 10 + 45 pour les trois mises à jour, plus les lectures) ; une commande de la console attend la fin d'un passage en cours (verrou).
- **umask** : 077 pour l'agent, 022 pour `pct` (comme `creer.sh`), pour ne pas changer les droits de ce que les scripts des conteneurs installent.

Étape 2, côté dashu (`tests/validation.rs`, neuf tests, plus trois tests unitaires dans `src/validation/mod.rs`) :

- [x] `deposer` range les octets tels quels (comparés à l'octet près, 16 384 octets acceptés, 16 385 refusés) et annule la ligne en attente précédente ; un id (longueur, majuscules, hors hexadécimal, chemin), une date (texte, signe, vide, passée, au-delà de 24 h, notation `1e10`), des octets (pas du JSON, version, autre id, genre, commit, branche, action inconnue) ou un id déjà pris sont refusés sans rien créer ni annuler. Test : `validation_deposer` ; `validation_commande_du_binaire` joue les mêmes commandes avec le vrai binaire (entrée standard, code de sortie, sortie d'erreur).
- [x] `GET /validation/<id>` rend les octets exacts en `application/json`, avec `Access-Control-Allow-Origin: https://valider.dashu.dev` et `no-store`, sans cookie lu ni posé ; 404 (lisible par la page) pour un id inconnu, mal formé, annulé ou expiré. Test : `validation_get_cors`.
- [x] `POST /validation/<id>` : une seule réponse (409 ensuite), 413 au-delà de 8 Kio, 404 hors ligne active (annulée, expirée, inconnue), 400 pour chaque champ qui n'a pas la forme (taille, base64 classique ou avec remplissage, champ en trop ou manquant, deux réponses à la fois, `{"non":false}`, Oui pour un enregistrement ou clé pour une demande), 429 à la onzième requête d'une même adresse en une minute, toutes ces réponses lisibles par la page. Tests : `validation_reponse`, `validation_reponse_limitee_par_adresse`.
- [x] `lire` rend une ligne au format prévu (`attente`, `non`, `oui …`, `cle …`) et rien d'autre : une ligne annulée, expirée, close ou inconnue est un refus, sans rien sur la sortie standard. `resultat` (une fois, après un Oui seulement, contrôles retirés, 2 Kio au plus) et `annuler` (une ligne close ne bouge pas) ont leur test. Tests : `validation_lire`, `validation_resultat_et_annuler`.
- [x] La notification part une fois, aux appareils de l'administrateur seulement (Bob, abonné lui aussi, ne reçoit rien), avec l'adresse `https://valider.dashu.dev/#<id>` (`#enregistrer=<id>` pour un enregistrement) et un titre nettoyé des caractères invisibles ; le résultat part une fois ; une notification qu'aucun appareil n'a reçue est retentée ; une demande expirée ne part jamais ; les lignes de plus de 30 jours sont effacées. Test : `validation_notification`.
- [x] Le service worker n'ouvre que dashu et `https://valider.dashu.dev`, celle-ci par `openWindow` seulement : le vrai `sw.js` est joué par `node` avec de faux `clients` (neuf adresses voisines refusées : autre domaine, sous-domaine piégé, `http`, autre port, identifiants). Le test saute (message sur la sortie d'erreur) si `node` manque ; la CI (ubuntu) l'a. Test : `validation_service_worker`.
- [x] La CSP des pages de dashu ne change pas : `src/web/headers.rs` n'est pas touché et les tests de CSP existants (`tests/auth.rs` et les autres) passent. Il n'y a pas de `tests/headers.rs` dans le dépôt.
- [ ] `dashu-validation` installé et appelé comme l'agent le fera (`pct exec`, root, entrée standard) : `tests/deploy/installation.sh` le vérifie en CI (installé, dépôt, lecture, annulation, plus rien à lire). Écrit, pas encore vu en CI.

Choix faits là où le cahier des charges est muet (étape 2) :

- **Réponse d'un enregistrement** : `{"cle":{"clientDataJSON":…,"spki":…,"id":…}}` (SPEC : « elle l'envoie à dashu », sans forme). Rangée comme un Oui (`statut` `oui`), lue par `lire` en `cle <clientDataJSON> <spki> <identifiant>`. Seul un enregistrement reçoit une clé, seule une demande reçoit un Oui ou un Non (400 sinon).
- **En-têtes CORS aussi sur le `POST`** (et sur toutes les erreurs des deux routes) : sans eux, la page ne pourrait pas lire le code de réponse (409, 429…). Les deux routes sont ajoutées après la couche des pages d'erreur, comme l'API : une erreur reste une ligne de texte.
- **Limite de 10 par minute** : un seul compteur par adresse IP pour les deux routes (le SPEC ne la donne que pour le `POST`).
- **Un `POST` sur une ligne déjà répondue** (`oui`, `non`, `faite`, `echouee`, `refusee`) : 409 ; sur une ligne `annulee` ou `expiree`, ou expirée par la date : 404. Le dépôt d'une nouvelle ligne n'annule que la ligne en attente (`attente`) : une ligne qui a déjà son Oui reste lisible par l'agent.
- **Dépôt** : la date d'expiration doit tomber dans les 24 heures (la demande vaut 12 heures, l'enregistrement 10 minutes) ; les octets doivent être du JSON avec `v` à 1, l'`id` de la commande, un genre connu et, pour une demande, `commit` (40 hexadécimaux), `branche`, `titre` et `actions` (parmi `memoire`, `dashu`, `atelier`) : de quoi écrire la notification. Le reste de la demande n'est lu que par la page et l'hôte.
- **Résultat** : refusé au-delà de 2 Kio (pas tronqué), et seulement pour une demande qui a reçu un Oui. Un Non ou une expiration se closent par `annuler`.
- **Notification** : le résultat est envoyé par le service au passage suivant (le binaire de la ligne de commande n'a ni clés VAPID ni état) ; titre « Mise à jour faite : abc1234 » (ou « échouée », « refusée »), texte = le résultat, adresse `/`.
- **Pas de page « en attente » dans dashu** : la demande ne s'ouvre que par la notification (`https://valider.dashu.dev/#<id>`) ; une notification manquée n'a pas de second chemin avant la page publiée (étape 5).

## Écarts par rapport au cahier des charges

- **Déploiement sans Docker.** La spec prévoyait Docker Compose (dashu + `cloudflared`). dashu tourne en binaire natif sous systemd dans un LXC, avec `cloudflared` installé comme service à côté : une couche de moins sur un vieux serveur. Le `Dockerfile` et le `docker-compose.yml` restent maintenus (l'image est construite par la CI) et décrits dans le README comme variante.
- **L'application est sur `app.dashu.dev`**, pas sur `dashu.dev` : `dashu.dev` garde la page d'accueil publique du projet (GitHub Pages).
- **Accès supplémentaire par Tailscale** (`tailscale serve`), qui marche même si Cloudflare tombe.
- **Google publié** (17 novembre 2026, par Rémi) : le projet Google de dashu est passé du mode Test à la production. N'importe quel compte Google passe désormais l'écran de Google, et `ALLOWED_EMAILS` reste la seule barrière (le mode Test en ajoutait une seconde, la liste des utilisateurs tests). C'est le préalable à l'écriture dans Google Agenda, envisagée : en mode Test, le jeton d'accès à l'agenda expirerait au bout de 7 jours. `dashu-compte ajouter` ne demande plus d'ajouter l'adresse aux utilisateurs tests.
- **Ajouts hors spec**, faits à la demande après la v1 de base : API JSON pour un assistant (Hermès) avec une administration SSH limitée à six actions, agenda de Perso qui réunit tous les espaces, événements de plus de 24 h dans le bandeau « journée », « île » de changement d'espace avec balayage, barre de raccourcis sur téléphone, app installable sur l'écran d'accueil.
- **Nom affiché « Dashu »** depuis le 8 décembre 2026 (« Hermes Dashboard » du 12 novembre au 8 décembre) : onglets, app installée, notifications, messages, connecteur Claude, archive d'export (`dashu-AAAA-MM-JJ.zip`). Nouveau logo « Morse » le même jour (le D en morse, un tiret et deux points, puis le mot en Inter Display) : barre latérale (symbole seul), connexion où il se déplie une fois (les lettres sortent du symbole en coulant), écran de lancement, favicon, icônes de l'iPhone et de l'app installée. Le code, le binaire et les commandes gardent le nom dashu.
  - **Écran de lancement** (12 novembre 2026) : au chargement complet d'une page connectée (ouverture de l'app, adresse tapée, rechargement), fond noir et logo dont les lettres fondent dans le symbole (morphing : chaque lettre glisse et rétrécit vers le tiret ou un point, un filtre SVG « goo », flou puis seuil, les fait couler comme des gouttes ; depuis le 8 décembre 2026), puis l'écran s'efface sur la page en 1,5 s. Rendu par le serveur et animé en CSS, il s'affiche dès le premier rendu sans attendre le JavaScript. Jamais pendant une navigation htmx (en-tête `HX-Request`), caché si le système demande de réduire les animations. Test `ecran_de_lancement_au_chargement_seulement`. Vérifié dans le navigateur, sur ordinateur et en taille téléphone ; pas encore sur le serveur ni sur l'iPhone.
- **Espaces libres** (12 novembre 2026) : on crée un espace (8 au plus, couleur et icône au choix), on le renomme, on le supprime depuis Réglages. Avant la suppression, une page dit ce que l'espace contient (fichiers, notes, tâches, agendas) et propose de tout transférer dans un autre espace ; sinon tout disparaît, fichiers effacés du disque. Le slug d'un espace renommé ne change pas (API, Hermès). Tests `tests/spaces.rs`.
  - La migration 0007 reconstruit la table `spaces` (ses contraintes limitaient le slug et la couleur). SQLite l'exige clés étrangères coupées, sinon tout le contenu partirait en cascade : dashu lance donc ses migrations sur une connexion à part, sans clés étrangères, puis vérifie `foreign_key_check` (`src/db.rs`). Test `migration_0007_garde_tout_le_contenu` sur une base en service simulée.
  - Un espace supprimé ne revient plus à la connexion suivante : les trois espaces de départ ne sont créés que pour un compte qui n'en a aucun.
  - Perso ne se supprime pas (13 novembre 2026) : c'est la vue d'ensemble, son agenda réunit ceux de tous les espaces, sur la page Agenda, dans le widget « Prochains cours » et dans l'API (`space=perso`). Renommé, il garde ce rôle. La migration 0008 le rend, vide, à un compte qui l'avait supprimé.
- **Dashboard modulaire** (12 novembre 2026) : grille bento propre à chaque espace (colonne `spaces.dashboard`, migration 0009). Six widgets : Agenda en grille (calendrier : aujourd'hui, trois jours ou la semaine selon la largeur, ouvert sur l'heure en cours) et en liste (prochains cours), Tâches, Notes, Fichiers, Réglages rapides, en S, M, L ou toute taille jusqu'à 4 × 4 cases ; on les déplace, agrandit, ajoute et retire en mode édition (`static/js/dashboard.js`, sans bibliothèque ni style en ligne : la taille passe par des classes). La disposition est enregistrée à chaque changement (`POST /dashboard/layout`). Le balayage entre espaces est coupé pendant l'édition. Tests `tests/dashboard.rs`.
- **Taille de l'interface déplacée, trame de points** (11 décembre 2026, demandé par Rémi) : les trois « A » quittent la barre latérale ; la taille ne se change plus que dans Réglages › Apparence (même mécanisme `POST /settings/size`). Le fond de la barre latérale gagne une trame de points (`--accent`) qui s'efface vers le haut, en CSS seul. Test `barre_laterale_reglages_en_bas_sans_theme`.
- **Profil et affichage** (12 novembre 2026) : prénom, nom, photo de profil (initiales sur un fond tiré au hasard sans photo), taille de l'interface (zoom de toute l'app, les unités d'écran divisées par `--zoom`), barre latérale ancrée ou détachée (façon mode compact de Zen : cachée à gauche, visible au survol du bord). Réglages passe en bas de la barre latérale, le thème ne se choisit plus que dans Réglages. Migration 0010, tests `tests/profile.rs`. Les widgets du dashboard ne défilent plus : ce qui dépasse est retiré à l'arrivée ; le widget Calendrier montre les heures qui tiennent autour de l'heure en cours. Corrigé le 15 novembre 2026 : un petit widget qui a son propre compteur (Fichiers récents : « 5 fichiers dans cet espace ») perdait tous ses éléments, le compteur et « + N de plus » prenant la place ; au moins un élément reste maintenant, et le compteur du widget remplace « + N de plus ». Vérifié dans le navigateur (instance locale), sans erreur de console.
- **Réglages communs à tous les espaces** (17 novembre 2026, demandé par Rémi) : dans Réglages (page principale, Membres, suppression d'un espace), plus d'île pour changer d'espace, donc plus de balayage non plus, et un accent neutre (le texte : noir en thème clair, blanc en thème sombre) au lieu de la couleur de l'espace actif. Les espaces gardent leur couleur dans la liste. Test `tests/reglages_neutres.rs` ; les tests de `tests/spaces.rs` vérifient l'espace actif sur le dashboard. Vu dans le navigateur (instance locale), sombre et clair, ordinateur et téléphone.
- **L'île centrée sur la fenêtre** (17 novembre 2026, demandé par Rémi) : avec la barre latérale ancrée, l'île se centrait sur la colonne du contenu, donc 120 px à droite du centre de l'écran ; avec la barre détachée ou sur téléphone, elle était au centre. Elle s'étend maintenant sur les deux colonnes de la grille et se centre sur toute la fenêtre dans tous les cas. Changement de CSS seul, sans test automatique possible (pas de mise en page dans `cargo test`). Mesuré dans le navigateur (instance locale) : écart de 0 px entre le centre de l'île et celui de la fenêtre sur le dashboard, Notes, Fichiers, Agenda et Outils, barre ancrée ou détachée, aux trois tailles d'interface, à 1 280 px, à 900 px (126 px d'écart avec la barre latérale) et sur téléphone ; elle reste collée en haut au défilement.
- **Le dépôt n'était pas vide.** Il contenait la page d'accueil (`website/`) et son workflow GitHub Pages : ils sont laissés tels quels. Le README, qui décrivait un autre projet (équipes, domotique, connecteurs), a été remplacé.
- **Pas de page d'inscription.** Un compte naît à la première connexion Google ou avec `dashu set-password`. Raison dans le README : sans vérification d'email, un formulaire public permettrait de créer le compte d'une adresse autorisée à la place de son propriétaire.
- **Un commit pour toute l'application**, puis un par lot (tests, déploiement et documentation), au lieu d'un commit par étape : les sept étapes ont été écrites d'un seul tenant avant la première compilation. Les évolutions suivantes passent chacune par une PR.
- **Versions** : sqlx 0.8 et reqwest 0.12 plutôt que les dernières, pour rester compatibles avec `tower-sessions-sqlx-store` et `openidconnect`. Une crate hors liste, `syntect`, colore le code des notes côté serveur.
- **Colonnes ajoutées au modèle** pour des comportements demandés : `tasks.done_at` (une tâche cochée reste visible jusqu'à minuit), `calendar_sources.last_error` et `last_attempt_at` (afficher l'échec de synchro), `users.theme`, `users.mobile_tabs`, `calendar_events.all_day`, `spaces.icon`, `spaces.dashboard` et le profil (`users.first_name`, `last_name`, `avatar`, `avatar_color`, `avatar_version`, `ui_size`, `sidebar_floating`).
- **Récurrences iCal (`RRULE`) non développées** : Pronote n'en produit pas.

Les autres limites connues sont dans le README.

## Pour la grille d'évaluation

- **Interventions** : une seule question posée (comment compiler, la machine n'ayant ni Rust, ni compilateur C, ni Docker). Rust et GCC ont été installés avec winget.
- **Bugs trouvés pendant le développement** par les tests et les essais, tous corrigés : un `<input type="password">` survivait au nettoyage d'une note ; une adresse comme `/notes/abc` répondait 400 au lieu d'une page 404 ; les couleurs des matières se répartissaient mal (quatre matières sur neuf de la même teinte) ; un retour arrière sur `/notes/new` aurait recréé une note.
- **Prix** : le nombre de jetons consommés n'est pas lisible depuis la session elle-même. Il se lit dans l'écran d'usage de l'application.
