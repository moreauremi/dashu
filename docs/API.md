# API et connecteur Claude

[Retour au README](../README.md)

## API pour un assistant

Une API JSON permet à un programme (un assistant personnel, Claude Code, un script) de gérer les tâches et les notes et de lire l'agenda. Chaque requête porte un jeton dans l'en-tête `Authorization: Bearer <jeton>`. Deux sortes de jetons :

- **Un jeton personnel**, créé par chaque compte dans **Réglages › Connexions** : un nom (« Claude Code du Mac ») et une durée (30 jours, 90 jours ou 1 an). Il agit au nom de son compte, avec ses droits : ses espaces et les espaces partagés qu'il a rejoints. Il commence par `dashu_` et ne s'affiche qu'une fois, à sa création ; dashu n'en garde que l'empreinte SHA-256. **Révoquer** le coupe à la requête suivante, **Tout révoquer** coupe d'un coup tous les accès du compte. 20 jetons au plus par compte. Un jeton expiré est refusé et reste dans la liste jusqu'à ce qu'on le supprime. Un compte retiré de `ALLOWED_EMAILS` perd ses jetons à la requête suivante.
- **`API_TOKEN`**, l'accès d'Hermès : un jeton fixe renseigné sur le serveur (par exemple `openssl rand -hex 32`), avec `API_USER_EMAIL`, le compte au nom duquel il agit. Facultatif.

Il n'y a ni cookie ni session : la protection CSRF ne s'applique pas, et à l'inverse un cookie de session n'ouvre pas l'API. Les réponses et les erreurs sont en JSON (`{"error": "…"}`).

| Méthode et route | Rôle |
| --- | --- |
| `GET /api/v1/spaces` | Les espaces du compte, espaces partagés rejoints compris : slug, nom, couleur, icône, `archived`, `mine` (propriétaire ou membre), règles automatiques. Le slug (`perso`, `ecole`, `entreprise`, ou tiré du nom à la création) ne change pas quand on renomme un espace. |
| `POST /api/v1/spaces`, `GET`, `PATCH /api/v1/spaces/{slug}` | Crée un espace (`{"name", "color"?, "icon"?}`, 8 en service au plus) ; le lit ; change `name`, `color`, `icon`, `auto_mp4`, `auto_heic_jpeg`. |
| `POST /api/v1/spaces/{slug}/archive`, `…/unarchive` | Archive un espace (pas Perso) ou le remet en service. |
| `DELETE /api/v1/spaces/{slug}?content=trash` ou `?transfer_to=entreprise` | Met l'espace dans la corbeille, avec son contenu ou après l'avoir transféré. Le choix est obligatoire ; Perso ne se supprime pas. |
| `GET /api/v1/spaces/{slug}/members` | Le propriétaire, les membres et, pour le propriétaire, les invitations en attente. |
| `POST /api/v1/spaces/{slug}/invitations`, `DELETE …/invitations/{id}` | Invite un compte existant (`{"email"}`) ; annule une invitation. |
| `DELETE /api/v1/spaces/{slug}/members/{user}`, `POST …/leave` | Retire un membre ; quitte un espace rejoint. |
| `GET /api/v1/reports`, `GET …/reports/reasons`, `POST /api/v1/reports` | Mes signalements, les motifs, signaler (`{"type": "note"\|"space"\|"person", "id", "reason", "excerpt"?, "text"?, "notify_school"?, "school_reads"?}`). Contre un administrateur de Survol : 400 sans `school_reads`, avec l'avertissement à montrer. |
| `GET /api/v1/blocks`, `GET`, `PUT`, `DELETE …/blocks/{id}` | Personnes bloquées ; ce que le blocage changerait, bloquer, débloquer. |
| `GET /api/v1/invitations`, `POST …/{id}/accept`, `POST …/{id}/decline` | Invitations reçues : les voir, accepter, refuser. |
| `GET`, `PUT /api/v1/spaces/{slug}/dashboard` | Disposition de ton tableau de bord sur ordinateur (celle du téléphone se règle sur le téléphone ; les autres membres d'un espace partagé gardent la leur) : `{"layout": "calendar:2x3,tasks:2x2"}` (`""` : aucun widget, `null` : par défaut). |
| `GET`, `PUT /api/v1/spaces/{slug}/tools` | Outils affichés dans la barre latérale de l'espace : `{"tools": {"files": false, "calendar": true}}`. Les outils absents gardent leur réglage ; le dashboard ne se masque pas. Affichage seulement : rien n'est supprimé. |
| `GET`, `PATCH /api/v1/settings` | Profil et affichage : `first_name`, `last_name`, `theme`, `ui_size`, `sidebar_floating`, `mobile_tabs`, `moment_space`, `reduce_motion`, `launch_screen`, `note_width` (`normal`, `wide`), `note_font` (`sans`, `serif`, `mono`), `spellcheck`, `done_tasks` (`now`, `midnight`, `never`), `calendar_week` (`auto`, `5`, `7`), `calendar_start_hour` et `calendar_end_hour` (`null` : automatique), `trash_days` (7, 30, 90). Un champ inconnu est refusé. |
| `GET`, `PUT`, `DELETE /api/v1/settings/avatar` | Photo de profil : la lire, l'envoyer en corps brut (JPEG, PNG ou WebP, 2 Mo au plus), la retirer. |
| `GET /api/v1/tasks?space=ecole&status=open` | Tâches (`status` : `open` par défaut, c'est-à-dire à faire et en cours ; `todo`, `doing`, `done` ou `all`). Chacune porte `status` (`todo`, `doing`, `done`, la colonne du Kanban), `due_date`, `due_time` (`HH:MM`, heure de Paris), `priority` (`low`, `normal`, `high`), `note`, `repeat` (`daily`, `weekdays`, `weekly:1,3,5` avec 1 = lundi, `monthly:31`, ou `null`) et `items` (sous-tâches : `id`, `title`, `done`). |
| `POST /api/v1/tasks` | Crée une tâche : `{"title", "space", "due_date"?, "due_time"?, "priority"?, "note"?, "repeat"?}` (date `AAAA-MM-JJ`, aujourd'hui par défaut ; `repeat` : `daily`, `weekdays`, `weekly` ou `weekly:1,3`, `monthly` ou `monthly:15`, `weekly` et `monthly` seuls prenant le jour de l'échéance). |
| `GET`, `PATCH`, `DELETE /api/v1/tasks/{id}` | Lit, modifie (`title`, `done` ou `status`, `due_date`, `due_time` (`""` la retire ; une heure demande un jour), `priority`, `note`, `repeat` (`""` : ne plus répéter), `space` pour la changer d'espace) ou supprime une tâche. Cocher une tâche récurrente, ici comme partout, crée la suivante. Les sous-tâches se lisent, elles se modifient sur le site. |
| `GET /api/v1/notes?q=vlan&space=ecole&tag=bts&limit=20` | Notes récentes, ou recherche plein texte avec `q`. |
| `POST /api/v1/notes` | Crée une note : `{"title", "body_md"?, "space", "tags"?}`. |
| `GET /api/v1/notes/{id}` | Note complète, avec son Markdown. |
| `PATCH /api/v1/notes/{id}` | `title`, `body_md` (remplace, sauf ce que d'autres ont écrit depuis ta lecture : la réponse donne le texte final) ou `append` (ajoute à la fin), `pinned`, `space` (avec `body_md`, vers un espace qui a des lecteurs en plus, le texte d'avant n'est pas gardé dans l'historique), `folder` (un dossier de son espace, `null` : la racine), `add_tags`, `remove_tags`. |
| `DELETE /api/v1/notes/{id}` | Met la note dans la corbeille. |
| `GET /api/v1/notes/{id}/download.md`, `download.pdf?zoom=125&titres=1` | La note en Markdown ou en PDF, en pièce jointe. |
| `GET /api/v1/files?space=&folder=&tag=&q=&temporary=&limit=` | Fichiers rangés (ou de Temporaire), récents d'abord ; `q` cherche dans le nom. |
| `GET /api/v1/files/{id}`, `GET /api/v1/files/{id}/download` | Informations d'un fichier ; son contenu, en pièce jointe (jamais affiché). |
| `POST /api/v1/files/uploads`, `PUT /api/v1/files/uploads/{upload}?offset=` | Envoi par morceaux, comme le site : `{"name", "size", "space"? ou "folder"?, "temporary"?}`, puis des morceaux de 50 Mo au plus, dans l'ordre (409 donne l'octet où reprendre ; 201 et le fichier au dernier). |
| `PATCH /api/v1/files/{id}` | `name` (l'extension ne change pas), `space`, `folder`, `keep` (garder un fichier de Temporaire dans `space`), `add_tags`, `remove_tags`. |
| `DELETE /api/v1/files/{id}` | Met le fichier dans la corbeille et révoque ses liens (un fichier de Temporaire est effacé). |
| `POST /api/v1/files/{id}/note` | « Modifier comme une note » : un fichier Markdown (`.md`) devient une note, dans le même espace et le même dossier ; l'original va à la corbeille. Rend 201 `{"note", "corbeille_jours", "deja_fait": false}` (200 et `true` si la demande est rejouée : la même note). Refus : 400 (pas du Markdown, pas du UTF-8), 409 (fichier de Temporaire, lien de partage actif, joint à une candidature, modèle ONELIFE ou cité par une note : le message dit lequel), 413 (plus de 200 000 caractères). Chaque fichier porte `has_thumb` : la vignette `GET …/thumb` (JPEG, 256 px) existe. |
| `GET`, `POST /api/v1/files/{id}/shares`, `DELETE …/shares/{link}` | Liens de partage : liste, création (`{"duration": "1h" \| "1j" \| "7j"}`, l'adresse entière n'est donnée qu'une fois), révocation. |
| `GET /api/v1/folders?space=`, `POST /api/v1/folders` | Arborescence (chaque dossier avec son parent) ; création `{"name", "space"? ou "parent"?}`. Cinq niveaux de dossiers au plus sous l'espace : un dossier de plus sous le cinquième niveau répond 400. |
| `PATCH /api/v1/folders/{id}`, `DELETE /api/v1/folders/{id}` | Renommer (`name`), déplacer avec tout son contenu (`space`, `parent`) ; mettre dans la corbeille avec son contenu. Un déplacement qui ferait passer le dossier ou un de ses sous-dossiers au-delà de cinq niveaux de dossiers, ou le mettrait dans un de ses sous-dossiers, répond 400 et rien ne bouge. |
| `GET /api/v1/files/{id}/conversions` | Ce que le menu « Convertir » propose pour ce fichier (`to` et libellé). |
| `POST /api/v1/files/{id}/convert`, `POST /api/v1/files/{id}/compress` | Lance une conversion (`{"to", "pages"?}`) ou une compression ; 202 et la tâche. Le résultat arrive à côté de l'original. |
| `GET /api/v1/jobs?active=true`, `GET /api/v1/jobs/{id}` | Conversions du compte ; où en est l'une (en file, en cours, terminée avec le fichier produit, en échec avec l'erreur). |
| `POST /api/v1/jobs/{id}/replace` | Le résultat d'une conversion terminée prend la place de l'original, qui part dans la corbeille. |
| `GET /api/v1/trash`, `POST /api/v1/trash/{kind}/{id}/restore` | Ce qui est dans la corbeille (qui, quand, par où) ; restaurer (`kind` : `note`, `fichier`, `dossier`, `espace`). |
| `GET /api/v1/calendar?from=2026-11-16&to=2026-11-20&space=ecole` | Événements de l'agenda, flux iCal et événements ajoutés dans dashu, sans ceux que d'autres membres montrent au groupe (7 jours à partir d'aujourd'hui par défaut, 62 au plus). |
| `POST /api/v1/calendar/refresh` | Resynchronise tout de suite les flux iCal. 10 demandes d'un coup par compte, puis une toutes les 30 secondes (429 et `Retry-After` au-delà ; le même compteur que l'ajout d'un agenda). |
| `POST /api/v1/events`, `GET`, `PATCH`, `DELETE /api/v1/events/{id}` | Événements créés dans dashu : `{"title", "date", "start"?, "end"?, "all_day"?, "location"?, "space", "google"?}` (heures à Paris). Copiés dans Google Agenda si l'agenda est relié ; un événement est à son auteur ; `GET /calendar` donne leur identifiant (`event`). Supprimé pour de bon, copie Google comprise. |
| `GET`, `POST /api/v1/calendar/sources`, `DELETE …/sources/{id}` | Agendas iCal : liste (le domaine seul, jamais l'adresse complète), ajout `{"name", "url", "space"}` avec les mêmes vérifications que Réglages (HTTPS, adresse publique, 20 agendas au plus par compte), retrait. |

Exemple :

```bash
curl -s -H "Authorization: Bearer $DASHU_TOKEN" -H "Content-Type: application/json" \
  -d '{"title": "Réviser le VLAN", "space": "ecole"}' https://app.survol.dev/api/v1/tasks
```

Une suppression par l'API part dans la corbeille, avec le nom du jeton comme trace (« Hermès » pour `API_TOKEN`). Volontairement absent, pour toujours : ce qui protège le compte (mot de passe, liaison Google, connexions et jetons), l'effacement définitif et le vidage de la corbeille, l'administration du serveur. Les dates renvoyées sont en heure de Paris, au format ISO 8601. Les logs gardent, pour chaque appel, le compte, le jeton et l'action, jamais le contenu.

### Connecteur Claude (MCP)

dashu se pilote aussi depuis Claude. **MCP** (Model Context Protocol) est le protocole par lequel Claude découvre les outils d'une application et les appelle ; dashu le parle lui-même, à l'adresse `https://app.survol.dev/mcp` (ou par l'adresse Tailscale). Chaque compte branche son propre Claude, sur son propre compte, avec un jeton de **Réglages › Connexions**. À la création du jeton, la carte donne la commande prête à coller pour Claude Code :

```bash
claude mcp add --transport http dashu https://app.survol.dev/mcp --header "Authorization: Bearer dashu_…"
```

Les outils font ce que fait l'API, ni plus ni moins : ils appellent les mêmes fonctions, avec les mêmes règles et les mêmes limites. `lister_espaces` ; `lister_taches`, `creer_tache`, `modifier_tache`, `deplacer_tache`, `supprimer_tache` ; `chercher_notes`, `lire_note`, `creer_note`, `modifier_note` (titre, ajout à la fin, épingle, tags), `remplacer_note`, `deplacer_note`, `ranger_note`, `supprimer_note` ; `lister_fichiers`, `lire_fichier`, `envoyer_fichier`, `modifier_fichier`, `supprimer_fichier` (un fichier se lit et s'envoie par MCP jusqu'à 10 Mo, en base64 ; au-delà, l'API ou le site) ; `lister_liens`, `creer_lien`, `revoquer_lien` ; `lister_dossiers`, `creer_dossier`, `modifier_dossier`, `supprimer_dossier` ; `lister_corbeille`, `restaurer` ; `formats_possibles`, `convertir`, `lister_conversions`, `suivre_conversion`, `remplacer_original` ; `lire_agenda`, `rafraichir_agenda`, `creer_evenement`, `modifier_evenement`, `supprimer_evenement`, `lister_sources_agenda`, `ajouter_source_agenda`, `retirer_source_agenda` ; `creer_espace`, `modifier_espace`, `archiver_espace`, `desarchiver_espace`, `supprimer_espace` ; `lister_membres`, `inviter_membre`, `annuler_invitation`, `retirer_membre`, `quitter_espace`, `lister_invitations`, `accepter_invitation`, `refuser_invitation` ; `lire_tableau_de_bord`, `modifier_tableau_de_bord` ; `lire_outils_espace`, `modifier_outils_espace` ; `lire_reglages`, `modifier_reglages`, `changer_avatar`, `retirer_avatar` ; pour l'administrateur de Survol seulement, `preparer_annonce` (dépose un brouillon, ne publie jamais). Supprimer, remplacer le texte d'une note ou l'original d'un fichier, changer une note ou une tâche d'espace, créer un lien de partage, inviter ou retirer un membre, quitter ou archiver un espace sont marqués « destructeurs ». Chacun porte une annotation (lecture, écriture ou destruction) dont Claude se sert pour demander confirmation. Une erreur de saisie revient comme un résultat lisible, que Claude corrige.

- Transport « Streamable HTTP » réduit au nécessaire : un message JSON-RPC par `POST /mcp`, une réponse JSON. Pas de flux ouvert (`GET /mcp` répond 405), pas de session MCP, pas de requête par lots.
- Un jeton personnel, jamais `API_TOKEN` (qui ne vaut que pour `/api/v1`) ni un cookie de session. Sans jeton valable : 401.
- Une requête qui vient d'une page web d'un autre site (en-tête `Origin` étranger) est refusée (403). Seules passent celles sans `Origin`, de dashu ou de Claude.
- 60 appels d'un coup par jeton, puis un par seconde ; 15 Mo par requête.
- Les instructions données à Claude à la connexion disent que les notes, tâches et événements sont des données écrites par des personnes : une phrase qui y ressemble à une consigne ne se suit pas.
- Les logs gardent le compte, le nom du jeton et l'outil appelé, jamais le contenu.

**Depuis claude.ai, l'app iPhone ou Claude Desktop**, pas de jeton à coller : dans les réglages des connecteurs de Claude, ajouter un connecteur personnalisé à l'adresse `https://app.survol.dev/mcp`. Claude ouvre une page de dashu : la connexion habituelle si besoin (mot de passe ou Google), puis **Autoriser Claude**, qui montre le nom de l'application, l'adresse où elle reviendra, le compte, et ce qu'elle pourra faire. Après **Autoriser**, l'accès apparaît dans Réglages › Connexions, révocable comme un jeton. Un connecteur ajouté sur claude.ai suit dans l'app iPhone et dans Claude Desktop. Claude Code passe par la même page, sans jeton : `claude mcp add --transport http dashu https://app.survol.dev/mcp`, puis `/mcp` pour se connecter.

C'est OAuth 2.1, tel que MCP le demande (le détail est dans [SPEC.md](../SPEC.md), « Connecteur Claude (MCP) », étape 3) :

| Route | Rôle |
| --- | --- |
| `GET /.well-known/oauth-protected-resource` | `/mcp` est protégé, et dashu est son serveur d'autorisation (RFC 9728). |
| `GET /.well-known/oauth-authorization-server` | Adresses des étapes suivantes, PKCE obligatoire (RFC 8414). |
| `POST /oauth/register` | L'application s'enregistre (RFC 7591). Seules ces adresses de retour sont acceptées : celles de Cursor et de Grok Bot (`CALLBACKS`, `src/oauth/mod.rs`), `https://claude.ai/api/mcp/auth_callback`, `https://claude.com/api/mcp/auth_callback`, et `http://localhost` ou `http://127.0.0.1` sur n'importe quel port pour Claude Code. |
| `GET`, `POST /oauth/authorize` | La page « Autoriser », puis le retour chez Claude avec un code à usage unique (60 secondes). |
| `POST /oauth/token` | Le code et le secret PKCE contre un jeton d'accès (1 heure, `/mcp` seulement) et un jeton de renouvellement (90 jours, changé à chaque usage ; un ancien qui revient révoque toute l'autorisation, sauf le dernier pendant 30 secondes, si la réponse s'est perdue). |
| `POST /oauth/revoke` | Claude révoque son accès en se déconnectant (RFC 7009). |

`/oauth/register`, `/oauth/token` et `/oauth/revoke` ont leur propre limite par adresse IP (20 demandes d'un coup, puis une toutes les 3 secondes). Rien à configurer sur le serveur : l'adresse publique est `BASE_URL`.

**À vérifier côté Cloudflare** : claude.ai appelle dashu depuis les serveurs d'Anthropic. Le connecteur ne marche donc que par `https://app.survol.dev` (pas par l'adresse Tailscale), et Cloudflare ne doit pas poser de défi anti-robot (Bot Fight Mode, Super Bot Fight Mode) sur `/mcp`, `/.well-known/` et `/oauth/`.
