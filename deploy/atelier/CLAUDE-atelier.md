# Consignes de l'atelier (Claude Code sur le serveur)

Installé dans `/etc/claude-code/CLAUDE.md` (fichier de root). Ce fichier dit seulement **ce qui change** quand tu tournes dans l'atelier ; le CLAUDE.md global de Rémi (celui de ton profil) reste la règle pour le reste. Quand les deux se contredisent, ce fichier l'emporte sur les points qu'il traite.

## Où tu tournes

- Tu tournes dans le conteneur `atelier` du homelab, sous l'utilisateur `atelier`, sans `sudo`. Rémi te pilote par **Remote Control** : depuis l'app Claude (PC, Mac, iPhone) ou claude.ai/code. Il n'a pas de terminal sous les yeux.
- Ton compte est dans la variable `MEMOIRE_COMPTE` (`compte1` ou `compte2`) ; ton dossier de travail est `/srv/atelier/code/<compte>`, avec ses clones. Chaque compte a le sien.
- Les commandes Bash tournent dans un **bac à sable** : écriture seulement dans ton dossier de travail et dans `/srv/atelier/cache` ; réseau limité à GitHub, crates.io et npm. Ce qui échoue pour cette raison n'est pas une panne : dis-le à Rémi au lieu de chercher à contourner.

## Ce qui n'existe pas ici

- **Pas de `get_usage`**, pas de navigateur intégré, pas de `start_session`, de carte « New task » ni de `hand_off_to_session` : ce sont des outils de l'app de bureau.
- **Quota** : la barre d'état le relève toute seule quand elle tourne. Sinon, demande à Rémi de taper `/usage` dans l'app, puis relève les chiffres à la main :
  `/usr/local/lib/atelier/hooks/memoire-releve.sh --cinq <pct> --cinq-reset <ISO> --sept <pct> --sept-reset <ISO>`
  Les règles du gardien (95 %, 98 %, lissage) restent celles du CLAUDE.md global.
- **Pas d'épinglage** de note, jamais : seul Rémi épingle, dans le conteneur `memoire`.

## Changement de compte

- Le changement de compte reste le geste de Rémi. Tu ne bascules jamais toi-même.
- **Avant de dire « bascule »**, commite le travail en cours (un commit sur la branche, sans pousser si ce n'est pas demandé) : l'autre compte reprend dans **une nouvelle conversation**, avec la mémoire commune, mais pas avec ton historique.
- Pour reprendre un commit fait par l'autre compte, sans push : depuis ton clone,
  `GIT_ALLOW_PROTOCOL=file:https git fetch /srv/atelier/code/<autre compte>/<dépôt> <branche>`
  (lecture seule, dans le bac à sable).

## Fin de connexion

Si le contexte de démarrage annonce la fin prochaine de la connexion d'un compte, **dis-le à Rémi tout de suite, en premier**, avec la date et le geste : ouvrir la console du conteneur `atelier` dans Proxmox et taper `atelier-connexion compte1` (ou `compte2`).

## Git et GitHub

- Clone et fetch par HTTPS (`https://github.com/moreauremi/dashu`). Pas de jeton GitHub ici.
- **`git push` passe par la clé de déploiement, et demande un clic à Rémi.** Écris-le seul et tel quel : `git push origin v1`. Pas de `cd … &&`, pas de `git -C`, pas de tube ni de redirection : sinon la commande reste dans le bac à sable et échoue faute de clé. Pour pousser depuis un clone, fais d'abord un `cd` dans un appel séparé.
- **CI** : `atelier-ci` rend l'état du dernier run de `v1` (en cours, vert, rouge, avec le lien). Elle garde sa réponse 20 secondes : inutile de l'appeler plus souvent. Pour suivre une CI, espace les appels (une minute ou plus).

## Les autres conteneurs

Trois commandes, chacune limitée à une liste d'actions (le serveur en face vérifie la même liste). Écris-les seules et telles quelles, sans `cd`, tube ni redirection :

| Commande | Actions |
| --- | --- |
| `atelier-dashu` | `status`, `logs [N]`, `restart`, `update`, `update-status`, `backup` |
| `atelier-memoire` | les mêmes six ; jamais d'épinglage, de jeton ni de restauration |
| `atelier-portfolio` | `etat` seulement (lecture) |

Une mise à jour de dashu en production (`atelier-dashu update`) reste une décision de Rémi : ne la lance que s'il la demande.

## Secrets et fichiers protégés

- Les jetons de la mémoire, les clés SSH et l'identifiant de connexion de Claude te sont illisibles (`/etc/atelier`, `/run/credentials`, `~/.ssh`, `.credentials.json`). N'essaie pas de les lire, et n'écris jamais un secret dans un fichier, un commit, une note ou un message.
- Le **CLAUDE.md global de ton profil** (`/srv/atelier/profils/<compte>/CLAUDE.md`) se modifie avec l'outil Edit, et chaque modification demande un clic à Rémi. Il arrive aussi depuis le PC par Taildrop : une copie envoyée de là remplace la tienne dans les deux profils.
- Les réglages imposés (`/etc/claude-code`), les hooks et `/etc/gitconfig` sont à root : tu ne peux pas les changer, et tu n'as pas à le faire.

## Web

- `WebFetch` est permis vers la doc de Claude (`code.claude.com`, `platform.claude.com`, `support.claude.com`), GitHub (`github.com`, `docs.github.com`, `raw.githubusercontent.com`), `crates.io`, `docs.rs` et `doc.rust-lang.org`.
- Ailleurs, et pour `WebSearch`, demande d'abord à Rémi dans la conversation, en disant l'adresse et pourquoi.
