# Survol : le design

Ce que Rémi a validé, où ça vit dans le code, et ce qu'il a refusé. À lire avant de toucher un écran. L'app iPhone a son propre dossier : [ios/DESIGN.md](../ios/DESIGN.md). Si `SPEC.md` ou `README.md` disent autre chose sur l'apparence, le code et ce document sont plus récents.

## L'idée

Survol, c'est prendre de la hauteur sur sa semaine. Trois signes le disent, et **chacun fait un travail**. Aucun n'est un décor.

| Signe | Ce qu'il dit | Où |
| --- | --- | --- |
| **L'aile** | « maintenant » (heure en cours) et « c'est fait » (note « À jour », plus rien à faire) | `static/logo.svg`, `.aile` et `.aile-fin` dans `static/css/app.css` |
| **La courbe** | la charge de chaque jour de la semaine | `src/calendar/courbe.rs`, `templates/_courbe.html`, `templates/_courbe_dessin.html` |
| **Le ciel de l'heure** | l'accueil hors de l'app : connexion, lien d'école, inscription, mot de passe oublié, erreurs | `templates/_ciel.html` (`.auth-porte`), `ciel` dans `src/web/error.rs` |
| **Le hublot** | une page entièrement vide : le ciel de l'heure dans un rond, avec l'aile (elle vole : rien ici ; posée : tout est fait) | `templates/_hublot.html`, « Le hublot » dans `static/css/app.css` |

Mettre l'aile ailleurs, « pour faire joli », lui enlève son sens. **Le logo est figé** (aile et mot en Sora vectorisé) : pas de nouvelle variante sans demande de Rémi. Il passe toujours par `assets::logo()`, `assets::logo_mark()` et `assets::APP_NAME` (`src/assets.rs`).

## L'aile et le hublot (Rémi, 27 décembre 2026)

**Petit, l'aile ; grand, le hublot. Le ciel dit l'heure, l'aile dit l'état. Jamais l'inverse.**

- **Sous 64 px, l'aile seule** : logo, icône, « maintenant », « c'est fait ». Rien n'y change.
- **Le hublot** (96 px sur téléphone, 112 px sur ordinateur) prend la place de l'icône grise **seulement quand la page entière est vide** : Fichiers (compte neuf ou dossier d'espace vide), Tâches (aucune tâche : elle vole ; tout est coché : elle est posée, en 240 ms quand la dernière vient d'être cochée), Agenda sans agenda ni événement, Messages sans conversation. Les textes et les boutons ne changent pas.
- **Trois états, pas cinq** : elle vole, elle est posée, ou le ciel est éteint (gris, aile posée : la page hors ligne, `src/push/sw.js`, seul cas où le ciel ne dit plus l'heure).
- **Où jamais** : une recherche ou un filtre sans résultat, la corbeille, un widget, le rail, une case de semaine ou de mois, l'aperçu d'un fichier, la connexion, les erreurs (elles ont déjà le grand ciel), le premier écran (la liste « Pour commencer » prend la place). **Un seul hublot par écran**, jamais à côté du grand ciel ; sur Tâches en colonnes, la colonne « À faire » seule.
- **Un compte neuf le voit partout les premiers jours** ; il s'efface quand l'app se remplit. Jamais de soleil, de nuage ni de visage : le rond bleu seul fait déjà penser à la météo. La nuit seulement, quatre points d'un pixel (pas une étoile dessinée) servent « allumé » ; ils restent loin de l'aile.
- **Les couleurs du ciel sont celles de la connexion**, écrites une fois (`.erreur-ciel`, `.hublot`, `data-ciel`). La colline est découpée, pas peinte : dessous, c'est le fond réel de la page ou de la carte, dans les six thèmes. En sombre, le bleu du jour n'est voilé qu'à 15 %, le soir à 30 % (il était terne) et la nuit à 35 % : l'aile y garde plus de 3 pour 1.
- **Il est allumé et il vit, lentement** (Rémi, 27 décembre 2026). Rien n'y dépasse 5 px par seconde : on voit que ça bouge en le regardant, ça n'attire pas l'œil quand on lit à côté.
  - **L'aile est au centre du rond**, à l'œil (Rémi, 27 décembre 2026) : elle est plus lourde à droite, donc un rien décalée. La colline est une bande basse, sous 80 % de la hauteur : un horizon, qui ne pousse pas l'aile vers le haut.
  - **L'aile survole** : la colline défile sous elle en 45 s (deux largeurs de rond), en boucle sans raccord visible ; le dégradé du ciel reste en place, seule la colline passe ; la colline reste découpée (transparente) à tout instant, et passe toujours sous l'aile (elle ne monte jamais plus haut que le sommet d'aujourd'hui). L'aile flotte de moins d'un pixel et d'un demi-degré, sans changer de forme (le logo est figé).
  - **Le ciel vit, sans jamais s'agiter** (Rémi, 27 décembre 2026 : « un peu animé », puis « de bonne qualité » : pas de bruit ni de grain, un flou qui garde les écarts de couleur) : trois grandes nappes de couleur floues, deux ou trois teintes de la palette du ciel à l'écart franc (jour : bleu, turquoise, un rien de lavande ; soir : pêche, rose, or ; aube : mauve, rose, abricot ; nuit : indigo, violet, bleu-vert), dérivent en allers-retours (41, 53 et 67 s), montent et descendent un peu, respirent ; elles s'écartent, se croisent et se fondent l'une dans l'autre, et ne descendent jamais jusqu'à la colline. Ce sont des dégradés CSS (le flou est dans la pente de l'opacité, en dix paliers), pas une texture ni un `filter: blur` : nets à toute taille d'écran, aucun fichier, aucun grain. L'aile garde au moins 3,2 pour 1 à tout instant (mesuré). Autour : un halo de la couleur du ciel (à peine là en clair, présent en sombre) et une clarté qui tombe du haut.
  - **Rien ne coupe** : les couleurs du ciel, du halo, des nappes, des étoiles et de l'aile sont des propriétés enregistrées (`@property`) : changer `data-ciel` ou passer de clair à sombre est un fondu de 1,5 s, pendant que tout continue de bouger (l'aile change de teinte en 120 ms, au moment où le ciel passe par son gris : un fondu plus long la ferait disparaître). Chaque animation en boucle est sans raccord (allers-retours qui ralentissent aux bouts, défilement d'un tour entier). Poser l'aile sur place (aperçu) : le paysage finit sa route puis freine jusqu'au point où l'aile touche la colline, et l'aile se pose ; la rallumer : le paysage accélère de zéro à sa vitesse. Dans l'app, la page est remplacée : le hublot neuf est dessiné dans l'état voulu (sans fondu s'il est d'une autre heure) ; d'une page vide à l'autre, ses mouvements reprennent là où ils en étaient (`frontend/js/atelier.js`, 7) et il ne se rallume pas. Limite : pour une aile qui passe de vol à posée **sur place**, le code est dans l'aperçu seulement, l'app n'en ayant pas besoin.
  - **À l'apparition** il s'allume, une fois, en 600 ms : du gris de la page hors ligne à son ciel, le halo avec.
  - **Posée (tout est fait)** : le paysage s'arrête, au point exact où l'aile touche la colline ; il n'y a plus que la lumière qui respire. « Posée » reste ainsi lisible comme « fini ».
  - **Seuls `transform` et `opacity` bougent** (aucune mise en page recalculée ; vérifié : 0 mise en page, 0 recalcul de style en 6 s de boucle). Un `from` et un `to` écrits dans chaque animation, et jamais deux animations sur la même propriété d'un même élément, sinon Chrome quitte le compositeur. Une animation de `transform` ne se met pas dans le pseudo-élément d'un élément lui-même animé en `transform` (Chrome la sort du compositeur) : les nappes sont de vrais `<span>`. Un rond masqué (`display: none`) n'est pas animé.
  - **Sans animation** (« Réduire les animations », système et réglage de Survol) : l'image fixe, belle et complète, halo et nappes immobiles compris, et l'aile posée touche toujours la colline. La page hors ligne reste éteinte et immobile ; la petite aile et le logo ne bougent pas.

## La courbe de la semaine

- **Elle ne ment pas** : elle passe par les sept valeurs, et une semaine légère reste basse. Les chiffres exacts sont écrits dans le libellé de chaque jour.
- **Téléphone** : de l'air au-dessus des dates, un fondu long qui s'arrête **au-dessus** d'elles. La couleur ne descend jamais derrière les dates.
- **Ordinateur** : en tête de l'Accueil et au-dessus des jours de l'Agenda, le même fondu, avec les chiffres sous chaque jour.

## Le rail du jour (ordinateur)

À droite de l'Accueil, de Fichiers, de l'Agenda et des Tâches. Code : `src/dashboard/jour/rail.rs`, `templates/dashboard/_rail*.html`, « Rail du jour » dans `static/css/app.css`.

- **Chaque chose une seule fois** : le rail dit aujourd'hui, la courbe dit la semaine, les widgets disent le reste. Avant d'ajouter une information, vérifier qu'elle n'est pas déjà à l'écran.
- **Toujours le même ordre** : maintenant, la suite, à rendre. Un seul bloc teinté, un seul grand titre : « maintenant ».
- **Il s'adapte à la page** : pas de tâches à rendre à côté des Tâches, pas de journée à côté de l'Agenda ; dans la note d'un cours, les autres séances de ce cours.
- `J` ou le bouton l'ouvre et le replie ; le choix est gardé. Sans place, il passe par-dessus la page au lieu de la serrer.
- **Replié, il parle en mots** : « Fin 15:30 » ou « Début 13:30 », « Retard 2 » ou « Tâches 2 ». Un mot au-dessus de chaque chiffre, aucun dessin à deviner ; rien à dire, rien d'affiché.

## Les pages, sur ordinateur

- **L'en-tête tient sur une ligne** : le titre, puis ce qui l'accompagne à sa droite (la phrase de l'Agenda et du Journal, la recherche de Fichiers), qui passe dessous si la place manque.
- **Pas de rappel de l'espace au-dessus du titre** quand l'île le dit déjà ; il reste pour un espace archivé, absent de l'île.
- **Le nom d'abord** : dans un cours de la semaine, trois lignes au plus, puis l'heure, puis la salle ; dans une liste de l'Accueil, le nom, puis l'espace et la date dessous.
- **Deux colonnes selon la largeur du widget** (760 px), jamais celle de la fenêtre.
- **Rien ne transparaît derrière l'île** : une bande de papier passe sous elle.
- **L'île coule d'un espace à l'autre** (Rémi, 29 décembre 2026) : la pastille s'étire vers le nouvel espace puis se referme, suit le geste au trackpad, et un second clic la détourne sans la couper (`frontend/js/ile.js`).

## Fichiers

Notes et fichiers dans une seule liste. Code : `src/files/liste.rs`, `templates/files/_sections.html` et `_rangees.html`, « La liste d'un endroit » dans `static/css/app.css`.

- **Des tuiles pour les dossiers, des lignes pour le contenu** : une tuile s'ouvre et reçoit ce qu'on glisse ; elle porte un nombre, jamais une phrase.
- **Une ligne dit ce que la page ne dit pas** : pas le nom de l'espace où l'on est, pas le dossier ouvert, pas soi-même comme auteur.
- **Peu d'éléments, peu d'interface** : à 8 ou moins, ni filtres ni périodes ; un compte neuf n'a qu'une invitation.
- « Note », jamais « .md ».
- **Un seul endroit pour les notes** : le filtre « Notes », pas un onglet. Ce qui a déménagé se dit une fois, dans un bandeau, avec un bouton « Compris ».

**Note rapide** (`frontend/editor/neuve.js`, `.note-ou` et `.gbtn-note`) : on écrit d'abord, on range ensuite.

- Une question tient sur une ligne, à la place de la puce de l'endroit : jamais une fenêtre, et le texte ne bouge pas quand elle s'en va.
- Un choix ne prend pas le curseur au texte.
- Sur téléphone, le bouton de l'Accueil porte ses mots : un crayon seul ne dit pas ce qu'il fait. Dans Fichiers, un seul bouton, « + », et « Note rapide » en tête de sa feuille (Rémi, 27 décembre 2026).

**Envoyer des fichiers** (`frontend/js/files.js`, `templates/files/_meme_nom.html`, `.upload-bilan`, `.meme-nom`, `.file-reste`) :

- Une question seulement quand un nom est déjà pris, une seule pour un lot, le choix qui ne perd rien en premier. Chaque choix dit ce qu'il fait ; ses phrases ne sont jamais coupées.
- Après un envoi, un résumé à la place des lignes arrivées ; un envoi refusé garde la sienne.
- Un `.md` resté fichier dit pourquoi et ce qu'on peut faire.

## Couleurs

- Une couleur s'écrit une fois, en variable, avec `light-dark(clair, sombre)`, en tête de `static/css/app.css`. Jamais de code couleur dans une règle ou un gabarit.
- Thème d'office, « Atelier » : noirs chauds et papier crème. Sur téléphone, noir pur et cartes en sombre.
- **Six thèmes au choix** (Rémi, 26 décembre 2026), chacun en clair et en sombre : Atelier, Nuit, Forêt, Prune, Pêche, Lagon. Francs, reconnaissables d'un coup d'œil. Pas de thème libre, pas de fond d'écran.
  - Un thème **ne règle que des jetons** (« Les autres thèmes » dans `static/css/app.css`) : fonds, textes, barre latérale (`--cote`), bouton principal (`--btn`), carte « En cours » (`--now`), courbe (`--courbe`) et les six couleurs d'espace, accordées. Un écran nouveau suit s'il n'écrit aucune couleur en dur.
  - **La couleur de l'espace garde son sens** : sur la carte « En cours », elle reste le trait, l'aile et l'heure ; sur la courbe, ce qui est passé.
  - Nuit et Forêt ont une barre latérale et une carte « En cours » **foncées même en clair** (`--fonce`, lu par `color-scheme`) : ce qu'on y pose passe tout seul aux jetons sombres.
  - Ce qui ne suit pas : la connexion et les pages sans compte (Atelier), le code, le tableau blanc, les PDF, les teintes des cours dans l'Agenda.
- **L'accent est celui de l'espace** (`--accent`), rare : où je suis et maintenant (aile, jour, sélection, liens, focus). Dans Réglages, il est neutre.
- **Des filtres au choix ont l'habit du sélecteur « Jour | Semaine »** sur ordinateur (Rémi, 27 décembre 2026) : le choisi en clair sur une bande grise, en gras. Le noir reste à l'île et à l'action principale.
- **Un seul bouton principal** (Rémi, 27 décembre 2026) : l'habit du thème (`--btn`, noir dans Atelier), écrit en 15 px sur téléphone. Jamais la couleur de l'espace.
- **Le rouge (`--danger`) veut dire** retard, erreur ou suppression. « Aujourd'hui » s'écrit en gras et en encre, jamais en couleur (dans Perso, l'orange se confondrait avec le rouge) ; une date du jour est dans une pastille pleine, couleur du texte.

## Typographie

- **Ordinateur : Inter partout.** La chasse fixe (IBM Plex Mono) ne sert qu'au code, aux touches et au choix « Chasse fixe » des notes.
- **Téléphone : la police du système**, qui suit la taille de texte réglée sur l'iPhone (`--font-sys`, `--f-body`).
- Une note se lit sur **76 signes** par ligne, quelle que soit la largeur de l'écran ; son titre tient sur deux lignes. Titres de page : 32 px.

## Le ton des textes

- On tutoie. Phrases courtes, mots de tous les jours, aucun jargon : « Ajoute ton emploi du temps », pas « Configurer une source iCal ».
- Un message d'erreur dit ce qui s'est passé et quoi faire. La saisie reste.
- **Pas de question avant la corbeille** : elle garde l'élément, et le message dit ce qui est parti, avec « Annuler ». La question reste pour ce qui est définitif, et pour une note ou un fichier d'un groupe, qui disparaît chez tout le monde.
- Un écran vide propose la première action.
- **Messages (28 déc. 2026)** : un geste définitif demande un second toucher, annoncé aux lecteurs d'écran (« Supprimer pour tout le monde », « Quitter le groupe ») ; un brouillon ne se perd pas en changeant d'écran ; une conversation n'est dans aucun espace : ses bulles gardent la couleur de Perso. Sur ordinateur, les gestes d'un message (répondre, réagir, tâche, « … ») sont contre la bulle au survol et au focus clavier ; au doigt, l'appui long. Un lien de Survol dans un message est une carte (genre, titre, espace ; refusée, une phrase en pointillés) ; avant l'envoi, une ligne dit qui ne pourra pas l'ouvrir ; « + » dans le champ joint une note, une tâche ou un fichier. Taper « @ » ouvre au-dessus du champ une liste de personnes, d'espaces et d'éléments (flèches et Entrée, ou au doigt, lignes de 44 px ; le champ reste visible) ; un nom cité est en couleur dans le message (4,5 pour 1 sur la bulle des autres, texte souligné sur la mienne) et le mien est surligné ; une image s'aperçoit dans le fil sur une place réservée, une carte de tâche ou de rendez-vous dit l'essentiel, une carte d'espace porte la pastille de sa couleur. La barre du survol est sur la ligne de l'heure et du nom, au bout opposé. « Donner accès à cette conversation » est un bouton ordinaire sous la ligne d'avertissement, marqué d'une coche et du fond de l'accent quand il est touché, avec sa phrase en 12 px dessous ; « Accès donné · Retirer » est une ligne de 12 px sous la carte, « Retirer » souligné (44 px de haut au doigt). Sur la page d'une note ou d'un fichier, « Accès donné dans N messages · Tout retirer » tient sur une ligne de 13 px sous l'en-tête.
- Porte d'entrée : une phrase avant le premier champ ; ce qu'il faut savoir avant de valider se lit près du bouton.
- L'aide parle de l'appareil qu'on a en main : pas de molette ni de clavier au doigt.
- Typographie française : espaces insécables, « guillemets », pas d'emoji dans l'interface.

## Téléphone et ordinateur

La limite est à **861 px**, une seule. Au-dessous, une app de téléphone ; au-dessus, un poste de travail. Une retouche d'un côté ne change pas l'autre : les essais `tests/js/*-ios.mjs` le vérifient.

**Téléphone** (« Interface du téléphone » dans `static/css/app.css`, `frontend/js/verre.js`) :

- **L'Accueil dit chaque chose une seule fois**, comme le rail : la carte « En cours », puis la suite, sur deux lignes de texte par cours ; ce qui est fini tient en une ligne à déplier. « Modifier l'Accueil » est en bas de page.
- **Une tâche a le même visage partout** : la ligne de l'Accueil (case ronde, liste groupée, date en texte), aussi dans Tâches et sur la page d'un moment. Une seule écriture dans `static/css/app.css` ; les échéances y sont des titres de groupe.
- Barre du bas : quatre raccourcis au choix (Accueil, Fichiers, Agenda, Tâches d'office), puis « Plus » ; **messagerie ouverte : trois au choix (Accueil, Fichiers, Agenda), puis Messages, toujours là, puis « Plus »** (Rémi, 28 décembre 2026 : « je veux obligatoirement Plus et Messages »), qui ne montre que ce qui n'y est pas : Messages d'abord, « Se déconnecter » en dernier. Retour par « < » ou le geste du bord, laissé à iOS.
- On prend **le langage d'iOS** (listes en cartes, feuilles, verre, grands titres), jamais ses écrans signatures, ses couleurs ni ses icônes.
- Le verre va aux barres et aux boutons, jamais au contenu.
- Cibles de 44 px au moins, champs de 16 px au moins (sinon iOS zoome).
- L'Agenda a Jour et Mois ; la semaine est pour l'ordinateur.

**Ordinateur** : le clavier va partout, et la largeur sert à montrer la suite, pas à étirer le texte.

- **Très grands écrans : un zoom par palier de largeur** (`--zoom` dans `app.css`, section 4) : ×1,1 dès 1 680 px, ×1,15 dès 1 920, ×1,5 dès 2 400 ; la mise en page garde toujours 1 527 px de large au moins (1 600 px en référence), donc rien d'autre ne change (note à 76 signes, rail, grilles). La taille d'interface de l'utilisateur multiplie encore (90 % et 112 %) ; `--zoom` reste un nombre, `tasks.js` le lit.
- Sous 1 680 px, rien ne change. Au-dessus de 3 200 px (4K sans mise à l'échelle) : pas de palier, à ajouter si on le demande.
- **L'Agenda a Jour, Semaine et Mois** (Rémi, 27 décembre 2026). Le Mois de l'ordinateur (`src/calendar/mois.rs`, `templates/calendar/_mois.html`) n'est pas celui du téléphone étiré : des semaines entières qui tiennent dans l'écran, l'heure et le nom dans chaque jour, puis « + 3 autres », qui mène au Jour. Dans un jour, l'ordre de la Semaine : ce qui prend la journée, les tâches à faire, les heures.
- **Un formulaire long se remplit sur deux colonnes** (événement, détail d'une tâche), dans l'ordre du clavier, sur une seule quand la carte fait moins de 560 px. « Enregistrer » se voit sans défiler, et une erreur s'écrit sous son champ.

## Mouvement

Un mouvement dit d'où vient une chose et où elle va. Une seule courbe (`--ease`, 120 et 240 ms) sur ordinateur ; les valeurs d'iOS sur téléphone (`--push` 420 ms, `--morph` 360 ms). Un onglet change sans animation. Rien ne bouge pendant qu'on lit ou qu'on navigue. Avec `prefers-reduced-motion` ou le réglage de Survol (`data-motion="reduced"`), tout apparaît d'un coup : prévoir **les deux**.

## Accessibilité : fait partie du dessin

- Contraste WCAG AA dans les six thèmes, clair et sombre (vérifié sur les valeurs du CSS par `src/settings/palette.rs`) ; contour des champs à 3 pour 1.
- Tout se fait au clavier, le focus se voit, Échap ferme et rend le focus au bouton d'origine.
- **Une touche se montre** dans sa capsule (`kbd`) à droite de la ligne du menu, cachée au lecteur d'écran ; « ? » ouvre l'Aide en fenêtre (feuille sur téléphone), qui liste les commandes du compte, les touches et les questions, avec un champ pour chercher. Une nouvelle touche va aux deux endroits : le menu et `_aide_touches.html`. La fenêtre n'ouvre jamais une commande : elle l'écrit dans la barre.
- Une couleur ou l'aile ne porte jamais seule une information : le texte la dit aussi.
- **Trois tailles d'interface : Petite, Normale, Grande** (Normale au départ) : 90, 100 et 112 %, partout. Réduites un jour sur ordinateur, puis remises (Rémi, 28 décembre 2026). Téléphone et tablette : sans jamais passer sous 44 px sous le doigt (`--cible`) ni 16 px dans un champ (`--champ`, sinon iOS zoome). Une largeur en `vw` se divise par `var(--zoom, 1)`.

## Ce que Rémi a refusé

- Un pied de carte serré, un texte en double : **il faut aérer**.
- Un motif derrière du texte ; une trame de points large et vive. La bonne : des points minuscules, à peine visibles, dans une zone vide.
- Sur téléphone : le tiroir et le glissé entre espaces.
- « Comme l'iPhone » pour le thème : on écrit « Automatique ».
- Une navigation 3D « pas naturelle » dans le graphe : elle tourne autour du centre et zoome vers le curseur.
- Une maquette à la place du rendu : **montrer une capture de la vraie page**.

## Avant d'ajouter un écran

Partir de `/styleguide` (`templates/styleguide.html`) et des composants existants (`_ios_en_tete.html`, `_ios_ligne.html`). Un composant nouveau s'y ajoute d'abord. Ensuite, regarder la capture en relisant la demande, pas le code : voir [VERIFIER.md](VERIFIER.md).
