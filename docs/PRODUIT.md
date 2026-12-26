# Survol : le produit

À lire avant de proposer, d'accepter ou de refuser une fonction. Le détail de chaque fonction est dans [SPEC.md](../SPEC.md), l'état vérifié dans [STATUS.md](../STATUS.md).

## Pour qui

1. **L'étudiant ou l'alternant**, d'abord : ses cours, ses notes, ce qu'il doit rendre. En cas de conflit entre deux publics, c'est lui qui gagne.
2. L'ancien étudiant qui garde son compte.
3. La personne qui sépare travail et vie perso.

Une école n'est pas un quatrième public à servir au détriment de l'élève : elle ouvre l'accès, elle ne voit pas ce qu'il contient ([SECURITE.md](SECURITE.md)).

## La promesse

**« Toute ta semaine, au même endroit. »** (survol.dev)

En ouvrant Survol, on doit savoir en un regard : où j'en suis maintenant, ce qui vient, ce que je dois rendre. Et pouvoir écrire la note du cours en un geste. Une idée qui n'aide ni à voir sa semaine, ni à travailler dedans, passe après.

## Ce que Survol fait

- **Le cœur, allumé pour tous** : Accueil, Notes, Agenda, Tâches, Fichiers (avec Convertir, dans les actions de chaque fichier). Rangé par espaces (Perso, École, Entreprise au départ ; Perso et École pour un compte d'école).
- **Les outils au choix, éteints au départ** : Journal d'alternance, Candidatures, Minuteur, Révisions, Tableaux. Chacun les allume dans Réglages › Outils.
- **À plusieurs** : espaces partagés sur invitation, notes et tableaux en direct, messagerie.
- **Partir avec ses données** : un export ZIP, les notes en Markdown.

La liste fait foi dans `src/registry.rs` (`acces`, `actif_par_defaut`).

## Ce que Survol ne fait pas

- **Ni publicité, ni profilage, ni suivi des pages vues.** On le promet dans `templates/confidentialite.html`. La page `/administration` ne montre que des nombres sur toute l'installation (`src/administration.rs`). Une école reçoit des nombres masqués et arrondis, jamais une activité par élève (`src/ecole.rs`).
- **Pas d'IA qui lit les contenus des comptes.** Aucune fonction d'IA n'est ouverte aux comptes d'école.
- **Pas d'outils privés pour les autres.** Mémoire, 1Life, Portfolio et le téléchargeur de liens ne sont pas le produit : pour un compte sans accès, ils n'existent pas (404, pas un message « interdit »).
- **Pas d'installation à part pour l'école.** Tout le monde est sur le même Survol ; l'isolation se fait dans le code.
- **Pas d'APK Android pour l'instant** : Survol s'installe depuis Chrome.

## Le calendrier

| Date | Règle |
| --- | --- |
| Jusqu'au 15 janvier 2027 | Les nouvelles fonctions sont possibles, si elles servent le pilote ou l'usage de tous les jours. |
| À partir du 15 janvier 2027 | **Gel** : corrections et préparation du pilote seulement. Une bonne idée se note, elle ne se code pas. |
| Début février 2027 | **Pilote école** : une promotion. La stabilité passe avant tout le reste. |

**App iPhone : gelée en version 14** (`ios/`). Pas de nouvel écran ni de nouvelle fonction. Le travail pour téléphone se fait sur le site, qui sert iPhone et Android. Un changement du serveur ne doit pas casser l'app installée : `tests/integration/app_contrat.rs` garde le contrat.

## Comment on tranche

Dans cet ordre. Le premier point qui s'applique décide.

1. **Une donnée peut être perdue, abîmée ou vue par quelqu'un d'autre** : on arrête le reste et on corrige.
2. **Une CI rouge sur `v1`** : elle bloque toute mise en production, donc aussi les corrections.
3. **Un geste de tous les jours est cassé** (se connecter, ouvrir son agenda, écrire une note, cocher une tâche) sur téléphone ou sur ordinateur.
4. **Le pilote en a besoin.**
5. **Un geste de tous les jours devient plus court ou plus clair.**
6. **Une nouvelle fonction**, avant le gel seulement.

Quand deux solutions se valent :

- **Enlever ou réunir plutôt qu'ajouter.** Si un écran répond déjà à la question, on améliore cet écran.
- **Un réglage n'est pas une réponse à une hésitation.** On choisit un bon défaut. On ajoute un réglage quand deux usages réels s'opposent (exemple : l'Accueil du téléphone et celui de l'ordinateur se règlent à part).
- **Un nouvel outil naît éteint** (`actif_par_defaut: false`) et ne prend pas de place chez ceux qui ne l'ont pas demandé.
- **Ce que la personne a réglé ne bouge pas.** Une nouvelle disposition par défaut ne touche que les comptes qui n'ont rien réglé (exemple : `DEFAULT` dans `src/dashboard/layout.rs`).
- **Le même mot partout.** « Outil » à l'écran, pas « module » ; « Inviter sur Survol » n'est pas « inviter dans un espace ».
- **Le serveur est petit** : 256 Mo pour le service. Un traitement lourd va dans un service à part, ou ne se fait pas.

## Ce qu'on refuse

- Une fonction qui oblige à affaiblir l'isolation entre comptes ou une phrase de la page Confidentialité.
- Une dépendance front sans raison écrite dans le README (« Choix techniques à connaître »).
- Copier l'écran d'une autre app parce qu'elle est connue ([DESIGN.md](DESIGN.md)).
- Annoncer une fonction avant qu'elle soit en production, ou un texte public qu'aucun test ni aucune ligne de code ne prouve.
- Une fonction « presque finie » à l'approche du gel : on la livre entière, ou on la laisse éteinte.

## Quand demander à Rémi

Le public visé, une date de ce document, l'ouverture d'un outil à une école, tout ce qui se paie, un texte public, et le retrait d'une fonction dont quelqu'un se sert. Pour le reste : choisir, et le dire en une ligne.
