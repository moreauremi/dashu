# App iPhone native de Survol : dossier de design

Paul Lemaire (designer), 22 décembre 2026. Pour les développeurs SwiftUI. Plan visuel : la maquette mobile v14 (`maquette.html`, `PLAN.md`, hors dépôt). Décisions du brief commun : tout natif, iPhone d'abord, vrai Liquid Glass, compte Apple gratuit pour l'instant, éditeur de notes = zone web (ProseMirror) dans un écran natif, on prend le langage d'iOS sans copier les écrans signatures d'Apple (guideline 4.1).

**Comment lire** : ✓ = page de la documentation Apple lue le 22 déc. 2026 (`developer.apple.com/tutorials/data/documentation/…`) ; ○ = nom connu, **non relu** (à compiler avant d'y croire). Aucun Swift n'a été compilé ici : la CI et le Mac de Rémi tranchent.

Images : `ios/design/ecrans/` (6 écrans × clair et sombre, 804×1748 = 402×874 pt @2x), `ios/design/icone/` (3 icônes 1024 px + planche). Sources et scripts de rendu : `ios/design/src/`. Les écrans sont des **dessins d'intention** : icônes Lucide du site à la place des SF Symbols, Inter à la place de SF Pro, verre simulé en CSS (le vrai Liquid Glass réfracte, pas ce dessin). Données inventées.

---

## 1. Cinq principes

1. **Le système décide, nous nommons.** Pas de rayon, de flou, de hauteur de barre ni de marge écrits en dur quand un composant les porte. Les chiffres de ce dossier ne servent qu'où le système ne décide pas (§4).
2. **L'accent est la seule couleur d'action, et c'est celui de l'espace où l'on est** (Rémi, 22 décembre 2026) : `Commun/Teinte.swift`, posé une fois dans `RacineView`, avec les variantes lisibles des six couleurs. Le bleu ci-dessous (§ 6.1) sert à la connexion et quand la couleur est inconnue. Rouge : supprimer, seulement. Les couleurs vives restent aux espaces.
3. **Le contenu n'est jamais en verre** : le verre est pour les barres, boutons flottants, feuilles et le segmenté. Les cartes sont opaques.
4. **Un geste du système vaut mieux qu'un geste à nous** : retour par le bord gauche, tirer pour actualiser, glisser une ligne, feuille qui se ferme en descendant. On ne les intercepte pas.
5. **Ce qui échoue se voit et se répare** : hors-ligne, erreur, suppression se disent en français simple et proposent une action (§5).

## 2. Correspondance maquette v14 → composants natifs

Cibles : iOS 26 (Liquid Glass), repli propre jusqu'à iOS 18 pour `Tab`. Si Rémi veut iOS 17, voir §9.

### 2.1 Coque (toute l'app)

| Maquette v14 | Natif | Ne pas refaire à la main |
|---|---|---|
| Barre d'onglets flottante en capsule, pastille qui glisse | `TabView(selection:)` + `Tab("Accueil", systemImage:, value:)` ✓ (iOS 18) ; la capsule, la pastille et le ressort sont ceux du système en iOS 26 | Pas de `HStack` de boutons en bas. Pas de pastille animée maison. |
| Barre qui se réduit en défilant | `.tabBarMinimizeBehavior(.onScrollDown)` ✓ (iOS 26 ; `automatic`, `never`, `onScrollDown`, `onScrollUp` ; iPhone seulement). À poser sur le `TabView`. Défaut conseillé : `.onScrollDown` sur Notes, Tâches, Accueil ; `.never` sur Agenda (la rangée « Aujourd'hui / + » reste fixe, comme en v10) | Pas d'observateur de défilement ni de `minibar` maison. |
| 5 onglets : Accueil, Notes, Tâches, Agenda, Plus. **Barre au choix** (4 au plus + Plus fixe, Réglages › Apparence › Barre du bas) | Le `TabView` est rempli depuis la liste de l'utilisateur : `ForEach` dans le contenu de `TabView` (○, à compiler) ; **Plus est toujours le dernier `Tab`**. Ne jamais dépasser 5 : le « Plus » automatique du système ferait deux « Plus ». | Pas de seconde barre. |
| Recherche (Accueil, Notes, Plus) | **Une loupe en haut à gauche, au même endroit sur tous les écrans racines qui ont une recherche** (`Commun/Loupe.swift`, retour de Rémi du 22 décembre 2026). Elle se déplie en champ sur place, les résultats arrivent pendant la frappe, la croix la replie. La droite reste à l'espace et au « + ». Un écran poussé garde sa flèche à gauche, sans loupe. Notes cherche dans les notes ; Accueil et Plus cherchent partout. `.searchable` + `DefaultToolbarItem(kind: .search)`. iPhone Duo replié : le système range la loupe en haut à droite, au même endroit partout. **Pas de `Tab(role: .search)`** ✓. | Pas de champ de recherche dessiné. |
| Choix de l'espace | Un `Menu` du système qui se déroule de la pastille, en haut à droite : point de couleur, nom, coche, puis « Gérer les espaces ». | Pas de feuille. |
| Pastille d'espace en haut à droite + feuille | `ToolbarItem(placement: .topBarTrailing)` avec un `Button` (point de couleur + nom + chevron) ; le verre est donné par la barre d'outils. Il ouvre `.sheet` (§2.2, feuille « Espaces »). | Pas de capsule de verre dessinée ; pas de `Menu` (on doit pouvoir gérer et créer). |
| En-tête : grand titre, titre centré lié au défilement | `NavigationStack` ✓ + `.navigationTitle` + `.navigationBarTitleDisplayMode(.large)` ○ ; le titre se réduit tout seul. Sous-titre (Agenda : « lundi · semaine 2 ») : `.navigationSubtitle` ○ | Pas de `--p` ni de titre qui s'anime à la main. |
| Boutons ronds de verre dans l'en-tête | `ToolbarItem` : le système les met en verre. `ToolbarSpacer(.fixed)` ✓ (iOS 26) pour séparer deux groupes. Bouton plein (« OK ») : `.buttonStyle(.glassProminent)` ✓ (cité par la page de `glass`, non détaillé). | Pas de `.glassEffect` sur un bouton de barre d'outils (déjà en verre). |
| Verre sur nos propres vues (bouton « + » flottant, rangée « Aujourd'hui / + », barre de mise en forme, bandeau hors-ligne) | `.glassEffect(_:in:)` ✓ ; **plusieurs éléments voisins dans un `GlassEffectContainer(spacing:)`** ✓ (sinon coût et rendu) ; morphing entre deux formes : `.glassEffectID(_:in:)` + `@Namespace` ✓, animé par `withAnimation`. Bouton seul : `.buttonStyle(.glass)` ✓ (`Glass.regular.interactive()` ○ si on veut la réaction au toucher). | Pas de `.ultraThinMaterial` + ombre simulée. Pas de verre sur verre. Pas de verre sur les cartes de contenu. |
| Morphing (pastille d'espace qui se réduit, recherche, segmenté) | Verre : `glassEffectID`. Segmenté : le contrôle système suffit (§2.3). Les `clip-path` et ressorts WAAPI de la v12 **ne se traduisent pas** : ils servent d'intention (durée ≈ 0,4 s), pas de code. | |
| Pile, retour, glissé du bord | `NavigationStack` + `NavigationLink(value:)` / `.navigationDestination(for:)` ✓. Le retour par le bord est gratuit : ne jamais le masquer (`.navigationBarBackButtonHidden`) sans le rétablir. | Pas de geste de retour à nous. |
| Feuilles (espaces, ajout de tâche, nouvel événement, menu « … » d'une note) | `.sheet(isPresented:)` + `.presentationDetents([.medium, .large])` ✓ (`.large` par défaut) + `.presentationDragIndicator(.visible)` ○. En iOS 26 une feuille partielle flotte, coins très arrondis, mais son fond est **le même partout, opaque** : `.fondDeFeuille()` (`Commun/Feuille.swift`, couleurs `feuille` et `carteFeuille`), pas le verre du système (décidé le 22 décembre 2026). `.presentationBackgroundInteraction(_:)` ✓ seulement si le fond doit rester actif (aucun cas prévu). | Pas de feuille faite d'un `ZStack` ni de geste de fermeture. |
| Toast (« Tâche supprimée · Annuler ») | Pas de composant système : vue à nous, en verre, **dans un `GlassEffectContainer`**, posée avec `.safeAreaInset(edge: .bottom)` au-dessus de la barre. Repli opaque sous `accessibilityReduceTransparency` ✓ (§6.4). | |
| Transitions rapides (fondu d'onglet 100 ms, pile 420 ms) | Celles du système (§2.3). Aucune courbe `cubic-bezier` à reporter. | Pas de `.animation(.timingCurve…)` sur les poussées. |

### 2.2 Écran par écran

**Connexion** (`ecrans/1-connexion-*.png`). Vue plein écran hors `TabView`. Bouton « Se connecter » : `Button` + `.buttonStyle(.glassProminent)` (ou `.borderedProminent` en repli) ; large (`.controlSize(.extraLarge)` ○). Le flux est OAuth 2.1 + PKCE (`src/oauth/`) : `@Environment(\.webAuthenticationSession)` ✓ (iOS 16.4, module `AuthenticationServices`) ouvre la page de connexion de Survol dans la fenêtre sécurisée du système. **Aucun champ mot de passe natif à la connexion** ; le mot de passe ne se saisit dans l'app que pour le changer ou supprimer le compte. « Utiliser un autre serveur » : feuille `[.medium]` avec un `TextField` (URL en `https`, validée avant l'envoi). Jeton dans le Trousseau (`Keychain`), jamais dans `UserDefaults`.

**Accueil** (`2-accueil-*`). `List` en `.listStyle(.insetGrouped)` ○ (cartes, séparateurs, rayon : au système) avec des `Section` (« Ton prochain cours », « Aujourd'hui », « Notes récentes »). « Modifier » (choisir et ordonner les sections) : `EditButton` ○ + `.onMove` ○ / `.onDelete` ○, poignées du système ; l'Accueil téléphone est indépendant de celui de l'ordinateur (décision de Rémi). La carte « prochain cours » est un `NavigationLink` vers l'événement, avec `matchedTransitionSource` + `.navigationTransition(.zoom(sourceID:in:))` ✓ (§3). Tirer pour actualiser : `.refreshable` ✓. Case des tâches : `Button` (pas `Toggle`) avec `Image(systemName: "checkmark.square.fill" / "square")` et `.sensoryFeedback(.success, trigger:)` ✓.

**Tâches** (`3-taches-*`). `Picker("État", selection:)` + `.pickerStyle(.segmented)` ✓ ○ (À faire / En cours / Fait, avec les nombres dans le libellé) : en iOS 26 le segmenté a la pastille de verre et le ressort **du système** ; ne pas rejouer la v12. `List` + `Section` (En retard, Cette semaine, Plus tard). Puces (échéance, priorité, sous-tâches, espace) : une `Label` dans un `Capsule` de fond `fill` ; elles passent à la ligne via `ViewThatFits` ou un `Layout` à nous (§6.2, texte très grand). « + » : bouton rond de verre (56 pt) posé en `.overlay(alignment: .bottomTrailing)` ; il ouvre la feuille d'ajout `[.medium, .large]`. Balayer : `.swipeActions(edge:allowsFullSwipe:)` ✓ (supprimer à droite avec `Button(role: .destructive)`, « En cours / Fait » à gauche). Glisser une carte d'une colonne à l'autre : `.draggable` + `.dropDestination(for:action:isTargeted:)` avec un type `Transferable` (`TaskRef`, représentation `Codable`). **Point de vigilance** : la doc lue le 22 déc. marque l'ancienne forme `dropDestination(for:action:isTargeted:)` comme *dépréciée à partir de 27.3* et décrit une nouvelle forme à `DropSession` ; pour iOS 26, utiliser l'ancienne (✓ introduite en iOS 16) et prévoir la migration. Les zones de dépôt (3 colonnes) n'ont pas de signal « le glisser commence » public : à prototyper tôt ; **la voie garantie reste `.contextMenu` « Déplacer vers… »** (même résultat, et VoiceOver, §6.4).

**Agenda** (`4-agenda-*`). Aucun composant système ne fait ce rendu : bande de 7 jours = `ScrollView(.horizontal)` + `.scrollTargetBehavior(.paging)` ○ ; journée = `ScrollView` + `ZStack` où l'heure vaut 64 pt (`@ScaledMetric`, §4) et les événements sont placés par `.offset`/`.frame` ; heures du premier au dernier événement avec 1 h de marge, 6 h au moins ; journée entière et événements de 7 h ou plus en en-tête fixe, trois lignes puis « et 2 autres » (`Agenda.journee`) ; chevauchements = colonnes côte à côte (algorithme à écrire et tester : un test sur « 14:00–16:00 chevauche 14:30–15:30 »). Mois : `Grid` à nous, car `DatePicker(.graphical)` ne montre pas d'événements. Titre : `.navigationTitle` + sous-titre. Rangée du bas « Aujourd'hui » + « + » : deux boutons de verre dans un `GlassEffectContainer`, fixe. Ouvrir un événement : zoom (§3). Nouvel événement : feuille avec `Form` : `DatePicker` ✓ ○, `Toggle` (journée entière), `Picker` (espace). **La semaine est une liste** (décision de Rémi du 23 décembre 2026 ; la grille hebdomadaire reste sur ordinateur) : `Picker` segmenté « Jour / Semaine » au-dessus de la frise, le dernier choix gardé ; sept jours, lundi d'abord, un jour vide sur une ligne. **Déplacer au doigt** (décision de Rémi du 23 décembre 2026) : appui long puis glisser un événement à soi dans sa journée, par quarts d'heure, durée gardée, fantôme à l'ancienne place, puis « Annuler » ; VoiceOver a « Un quart d'heure plus tôt / plus tard » ; un cours importé, une journée entière et un événement sur plusieurs jours ne bougent pas.

**Notes** (liste, puis note). Liste : `List` + `Section` par date, `.searchable` + `.searchToolbarBehavior(.minimize)` (§2.1), `.swipeActions` (supprimer, épingler), `.contextMenu` (partager, déplacer). `ContentUnavailableView.search` ✓ quand rien ne correspond. **Note (lecture)** : native (`Text` avec `AttributedString`, ou blocs `Text`/`Label`), pour le premier affichage immédiat. **Note (édition, `5-note-*`)** : `UIViewRepresentable` autour d'un `WKWebView` qui charge l'éditeur ProseMirror du site (temps réel : `src/notes/live.rs`, WebSocket, `prosemirror-collab`), ponts par `WKScriptMessageHandler`. Barre de mise en forme : `ToolbarItemGroup(placement: .keyboard)` ○ (le système la met en verre au-dessus du clavier ; on n'a pas à la dessiner). Barre d'onglets cachée pendant l'édition : `.toolbar(.hidden, for: .tabBar)` ○. Menu « … » : `Menu` dans la barre d'outils ; `ShareLink` ○ pour Partager ; « Supprimer » : `Button(role: .destructive)` → suppression avec annulation (§5.7, pas de `confirmationDialog` sur une note qu'on peut restaurer). Présence : pastilles (2 au plus + « +N ») dans `ToolbarItem(.topBarTrailing)`, libellé VoiceOver « Inès et Thomas sont dans la note ». Curseurs distants : dessinés **dans la zone web** (extension du site), pas en SwiftUI.

**Changement d'espace** (`6-espaces-*`). Feuille `[.medium]` ✓ : titre « Espaces », bouton fermer, une `List` (3 espaces : pastille ronde de la couleur, nom, « 7 tâches · 31 notes », coche d'accent pour l'espace courant), puis « Nouvel espace » et « Gérer les espaces ». Choisir un espace : `.sensoryFeedback(.selection, trigger:)` ✓, fermeture automatique après 0,2 s, l'écran dessous se recharge avec un `redacted` (§5.3). La couleur de l'espace est une **donnée du serveur** : l'app la reçoit, ne la calcule pas.

**Plus, Fichiers, Réglages, Mémoire, Recherche** (ordre de réalisation 4+). `List(.insetGrouped)` ou `Form` partout. Fichiers : `List`/`LazyVGrid` + `.fileImporter` ○ + `quickLookPreview` ○ (non relus). Réglages › Apparence › Barre du bas : `List` + `Toggle` + `.onMove` ; **« Messages » grisé « bientôt »** avec `.disabled(true)` et son motif lu par VoiceOver. Recherche globale : `.searchable` + `.searchScopes` ○ + `ContentUnavailableView.search` ✓ (iOS 17).

### 2.3 Ce qui ne doit pas être refait à la main (liste courte)
Barre d'onglets et sa réduction ; verre des barres d'outils, du segmenté, des feuilles ; pile, retour par le bord, zoom ; rayon des cartes `insetGrouped` ; Dynamic Type et `ScaledMetric` ; retours haptiques ; menus contextuels ; actions au balayage ; tirer pour actualiser ; états vides (`ContentUnavailableView`) ; connexion web (`webAuthenticationSession`) ; sélecteur de date ; texte de la barre d'état. **Tout ce qui est « clip-path / WAAPI / ressort `linear()` » de la maquette est de l'intention, pas du code à porter.**

## 3. Le natif en plus : ce qui marque une école en 10 secondes

Classé par **effet** (★★★ fort) puis **coût** (S = ½ jour, M = 1–2 jours, L = plus). « Gratuit » = marche avec le compte Apple gratuit.

| # | Idée | Effet | Coût | Compte | Notes |
|---|---|---|---|---|---|
| 1 | **L'Accueil s'ouvre sur « Ton prochain cours »** et la journée (cours + tâches du jour), avant tout menu | ★★★ | M | gratuit | L'API `/api/v1/calendar` existe. C'est la démonstration : ouvrir l'app, voir sa journée. Écran `2-accueil`. |
| 2 | **Ouverture d'une carte en zoom** (événement, tâche, note) | ★★★ | S | gratuit | `matchedTransitionSource(id:in:)` ✓ + `.navigationTransition(.zoom(sourceID:in:))` ✓ (iOS 18). Zéro code de mouvement. |
| 3 | **Note partagée en direct** : pastilles de présence, curseurs nommés | ★★★ | déjà décidé | gratuit | `5-note-*`. Le « wow » est dans l'éditeur web ; le natif donne la barre et les pastilles. |
| 4 | **Widget « Prochain cours »** (écran d'accueil, petit/moyen, et écran verrouillé `accessoryRectangular`) | ★★★ | M | gratuit, sauf partage de données (voir note) | `WidgetFamily` ✓ (`systemSmall`, `systemMedium`, `accessoryRectangular`…). Partager le jeton et les données entre l'app et le widget demande un groupe d'apps ou un trousseau partagé : **disponibilité avec un compte gratuit non vérifiée**, à tester avant de promettre. |
| 5 | **Retours haptiques** : cocher = succès, choisir un espace = sélection, dépôt de carte = alignement | ★★ | S | gratuit | `.sensoryFeedback(_:trigger:)` ✓ ; membres ✓ : `success`, `warning`, `error`, `selection`, `alignment`, `impact`. Discret, jamais sur chaque toucher. |
| 6 | **Raccourcis de l'icône** (appui long) : Nouvelle tâche, Nouvelle note, Aujourd'hui | ★★ | S | gratuit | `UIApplicationShortcutItem` ✓ ; statiques dans `Info.plist` (présents dès l'installation), dynamiques ensuite. La doc ne donne pas le plafond exact : 4 ou moins. |
| 7 | **Siri / Raccourcis : « Ajoute une tâche dans Survol »** (dictée vers une tâche) | ★★ | M | gratuit | `AppShortcutsProvider` ✓ + une `AppIntent` « AjouterTâche » (titre, espace facultatif, échéance facultative). La dictée est celle du système : aucun code de reconnaissance vocale. Prévoir les phrases en français. |
| 8 | **Rappels locaux** : « Tâche à 17:00 », « Cours dans 10 min » | ★★ | M | gratuit | `UNUserNotificationCenter` ○ (local seulement). **Pas de notification distante** avant le compte à 99 €. Permission demandée au **premier rappel créé**, pas au lancement. |
| 9 | **Saisie rapide d'une tâche** : champ en haut de la feuille d'ajout, clavier ouvert, micro du clavier | ★ | S | gratuit | Une ligne : titre ; le reste est facultatif. |
| 10 | **Bouton Action / Centre de contrôle** (« Nouvelle note ») | ★ | M | gratuit (○) | `ControlWidget` non relu. À faire en dernier. |

**Fait** (décision de Rémi, 23 décembre 2026) : Live Activity du Minuteur, lancée et mise à jour par l'app seule, sans notification distante ; la Dynamic Island n'a que l'icône et le temps.

**Ne pas faire** (gadgets ou hors périmètre) : autre Live Activity (mises à jour distantes = compte payant), Dynamic Island personnalisée, Apple Watch, iPad, widget interactif de glisser-déposer, animations de logo au lancement.

**Ordre conseillé pour la démonstration** : 1 → 2 → 3 → 4 → 6, soit environ 4 jours après la coque. Les n° 5, 7 et 8 s'ajoutent sans toucher aux écrans.

## 4. Les seuls chiffres à écrire (là où le système ne décide pas)

| Élément | Valeur | Pourquoi |
|---|---|---|
| Cible tactile minimale | 44 × 44 pt | HIG. Case de tâche : la case dessinée fait 24 pt, **la zone cliquable 44** (`.contentShape(Rectangle())` + `.frame(minWidth: 44, minHeight: 44)`). |
| Bouton « + » flottant | 56 pt, rond | Aucun composant système pour un bouton d'action flottant. |
| Marges de contenu | **celles du système** (`.padding(.horizontal)` ○ / `.scenePadding()` ○). Le dessin montre 16 pt. | Ne pas écrire 16. |
| Puce (échéance, espace) | hauteur 24 pt à taille normale, corps 13 pt (`.footnote`), `@ScaledMetric` | Grandit avec le texte. |
| Point d'espace | 9 pt (`@ScaledMetric`) | |
| Pastille d'espace (disque) | 38 pt dans la feuille | |
| Agenda : hauteur d'une heure | 64 pt (`@ScaledMetric`), de 40 à 96 en pinçant la journée, choix gardé (décision de Rémi du 23 décembre 2026) ; bloc d'événement rayon 10, barre de couleur 4 pt, 22 pt de haut au minimum | Rien ne le dicte. |
| Agenda : ligne « maintenant » | trait 1,5 pt + disque 9 pt, couleur `accent` | Pas en rouge : on ne copie pas Calendrier (Rémi, 22 décembre 2026) ; les dessins `4-agenda-*` la montrent encore en rouge. |
| Zone de dépôt (colonne) | plein cadre de la liste, jamais < 88 pt de haut | |
| Avatar de présence | 30 pt, anneau 1,5 pt, chevauchement −8 pt | |
| Durée d'un toast | 5 s (10 s si VoiceOver est actif) | |

Tout le reste (hauteur de barre, rayon, flou, ombre, ressort, durée de poussée) : système.

## 5. Les moments qui font une bonne app

Ton : **tutoiement**, comme le site (« tes données », « Tu les… »). Phrases courtes, un verbe d'action sur le bouton, pas de « Oups », pas de point d'exclamation, pas de code d'erreur à l'écran.

### 5.1 Premier lancement et connexion

- **Zéro écran d'introduction.** Le premier écran est la connexion (`1-connexion-*`) : l'app, une phrase (« Tes cours, tes tâches et tes notes, au même endroit. »), un bouton. L'école n'a pas à lire un diaporama.
- **Après la première connexion, un seul écran, facultatif** : « Choisis ton espace » *seulement s'il y en a plus d'un*. Sinon, on arrive directement sur l'Accueil.
- Pas de demande de notification au lancement (§3 n° 8). Pas de demande de photos, de micro ou de contacts avant un geste qui en a besoin.
- Connexion : `ASWebAuthenticationSession` (✓ via `webAuthenticationSession`). Si la personne ferme la fenêtre : **retour silencieux** à l'écran de connexion, sans message. Si la page échoue : « Impossible de joindre Survol. Vérifie ta connexion, puis réessaie. » [Réessayer].
- Session expirée : feuille « Reconnecte-toi pour continuer. Ce que tu as écrit est gardé. » [Se reconnecter]. Les brouillons ne sont jamais jetés.

### 5.2 États vides (`ContentUnavailableView` ✓ iOS 17)

| Écran | Titre | Phrase | Action |
|---|---|---|---|
| Tâches, « À faire » | Rien à faire | Profites-en, ou ajoute une tâche. | [Nouvelle tâche] |
| Tâches, « Fait » | Rien de terminé pour l'instant | Les tâches terminées apparaîtront ici. | — |
| Agenda, jour vide | Journée libre | Aucun événement aujourd'hui. | [Nouvel événement] |
| Notes | Aucune note | Écris ta première note, ou crée-en une pour ton équipe. | [Nouvelle note] |
| Recherche sans résultat | `ContentUnavailableView.search` ✓ | (texte du système) | — |
| Espace vide | Cet espace est vide | Ajoute une tâche, un événement ou une note. | [Ajouter] |
| Corbeille | La corbeille est vide | Les éléments supprimés restent ici 30 jours. | — |

*« 30 jours » : durée **non vérifiée** côté serveur ; à confirmer avant d'écrire ce texte.*

### 5.3 Chargement

- Premier affichage d'une liste : `.redacted(reason: .placeholder)` ○ sur 3 lignes factices, **jamais** une roue seule sur un écran blanc. Rien ne s'affiche avant 150 ms ; une roue (`ProgressView`) seulement au-delà de 400 ms.
- On garde toujours le dernier contenu connu à l'écran pendant l'actualisation (« stale-while-revalidate »). Tirer pour actualiser : `.refreshable` ✓.

### 5.4 Hors-ligne

- **Bandeau de verre discret** sous la barre d'outils (pas un bloc plein écran) : « Hors connexion. Tu vois la dernière version. » [pas de bouton]. Il disparaît seul au retour du réseau (`NWPathMonitor` ○).
- Lecture : tout ce qui a déjà été chargé reste lisible (cache local).
- Tâches et événements : **modifications mises en file** et envoyées au retour (« 2 modifications en attente »). Le serveur reste maître en cas de conflit (dernier écrit gagne, à confirmer).
- **Éditeur de notes : lecture seule hors-ligne** (le temps réel exige le réseau). Bouton « Modifier » grisé, motif lu : « Modifier est impossible hors connexion. » *À confirmer avec Rémi (§9).*
- Jamais d'alerte modale pour un simple manque de réseau.

### 5.5 Erreur

Trois cas seulement, trois textes :

| Cas | Texte | Action |
|---|---|---|
| Pas de réseau / délai dépassé | « Impossible de joindre Survol. Vérifie ta connexion. » | [Réessayer] |
| Serveur (5xx) | « Survol a un souci. Ce n'est pas de ta faute, réessaie dans un instant. » | [Réessayer] |
| Refus (401/403) | « Tu n'as plus accès à cet élément. » ou, si 401, la feuille de reconnexion (§5.1) | [OK] / [Se reconnecter] |

Un lien « Détails » (texte du serveur, repliable, copiable) pour le support de l'école ; jamais affiché d'office. Erreur de saisie : sous le champ, en `danger`, texte précis (« Adresse incorrecte : elle doit commencer par https:// »), jamais un cadre rouge seul.

### 5.6 Succès

Un succès se **sent** (haptique `.success` ✓) et se **voit** (la ligne se barre, la carte passe de colonne, la feuille se ferme). Pas de toast « Enregistré ». Exception : une action **différée** (envoi d'une modification mise en file) → ligne discrète « Synchronisé ».

### 5.7 Suppression avec annulation

- Supprimer une tâche, un événement ou une note : **pas de confirmation** (`confirmationDialog` seulement pour ce qui est définitif : vider la corbeille, supprimer un espace). La ligne sort par balayage, la valeur est conservée **5 s** et un toast de verre dit : « Tâche supprimée » + [Annuler].
- « Annuler » = restauration (la corbeille existe côté API : suppression logique, à vérifier pour tâches et événements). Le toast s'arrête si on quitte l'écran, **sans** perdre la possibilité de restaurer depuis la corbeille.
- VoiceOver : l'annonce « Tâche supprimée. Annuler disponible. » (`AccessibilityNotification.Announcement` ○) ; le toast reste 10 s.

## 6. Couleurs, typographie, icônes

### 6.1 Couleurs (jeu de ressources `Assets.xcassets`, noms en français ou anglais selon le dépôt)

Valeurs de la maquette v14 (`light-dark`). **À poser comme « Color Set » avec 4 variantes** (clair, sombre, clair + contraste renforcé, sombre + contraste renforcé) : le système choisit, aucun `if` dans le code.

| Jeton | Clair | Sombre | Rôle |
|---|---|---|---|
| `fond` | #efede8 | #000000 | arrière-plan des écrans (ne pas utiliser `systemBackground` : le clair est chaud, pas blanc pur) |
| `carte` | #ffffff | #1c1c1e | cartes opaques |
| `texte` | #141413 | #ffffff | |
| `texte2` | #5f5b55 | #98989f | secondaire (**≥ 4,5:1** partout) |
| `texte3` | #77726a | #7c7c82 | tertiaire : **voir ci-dessous** |
| `separateur` | #e4e1da | #38383a | |
| `accent` | #2f5fd0 | #7aa2ff | **seule couleur d'action** |
| `accentTexte` | #ffffff | #06122e | texte sur fond d'accent |
| `danger` | #d1342b | #ff453a | |
| `succes` | #1f7a36 | #4fd16b | |
| Espaces | Perso teal #0a6b74 / École orange #b83c0a / Entreprise violet #8a3fd6 | #58c6cf / #f0894a / #c48bff | pastilles : version « vive » (#10a3ae, #e8641c, #9b52e8) ; texte : version sombre |
| Présence | teal #087a83 / violet #8a3fd6 | #58c6cf / #c48bff | curseurs et pastilles : texte blanc (clair), #0b0b0f (sombre) |

Contrastes **mesurés le 22 déc.** (WCAG 2.x, calcul des luminances) : accent/fond clair 4,89 ; accent/carte clair 5,72 ; accent/noir 8,44 ; accent/carte sombre 6,84 ; texte2/fond clair 5,76 ; texte2/noir 7,33 ; blanc sur accent 5,72 ; #06122e sur accent sombre 7,44 ; danger/carte 4,96 (clair) et 4,99 (sombre) ; blanc sur présence teal 5,09, violet 5,58. **Constat : `texte3` ne passe pas 4,5:1** (4,08 sur le fond clair, 4,10 sur la carte sombre) : réservé aux éléments décoratifs ou grands (chevrons, séparateurs de légende), **jamais** pour un texte qu'on doit lire. Contraste renforcé : prévoir `accent` → #1f47a8 (7,11 sur le fond clair) et `texte3` ≥ 4,5.

Ne jamais coder la couleur d'un espace : elle vient du serveur ; l'app en dérive la version de texte et la teinte de bloc (`color-mix` du dessin = mélange 17 % clair, 26 % sombre).

### 6.2 Typographie et Dynamic Type

- Police : **SF Pro, jamais une police embarquée** ; styles sémantiques uniquement : `.largeTitle` (grand titre d'écran, 34 pt à la taille par défaut), `.title2` (en-têtes de section, 22 pt ; le dessin montre 20 en « cran Petit »), `.headline` (titre de ligne gras), `.body` (17), `.subheadline` (15), `.footnote` (13, puces et méta), `.caption2` (11, étiquettes de barre). Les tailles du dessin sont celles de la taille par défaut ; **l'iPhone de Rémi est au cran « Petit »** : ne rien caler dessus.
- Chiffres de l'agenda et heures : `.monospacedDigit()` ○ pour que les colonnes ne dansent pas.
- Tailles fixes (`.font(.system(size:))`) **interdites**, sauf le « + » flottant. Tailles dérivées de la police : `@ScaledMetric(relativeTo:)` ○.
- **Texte très grand** (tailles d'accessibilité AX1 à AX5) : à tester sur les 6 écrans. Règles : les puces et la rangée « échéance + espace » passent à la ligne (jamais tronquées) ; la bande des 7 jours passe en défilement ou en lettres seules ; les segments du `Picker` basculent en `Menu` au-delà de `.accessibility1` (`@Environment(\.dynamicTypeSize)` ○) ; la barre d'onglets est celle du système (elle se débrouille) ; les titres de ligne n'ont **pas** de `lineLimit(1)` ; l'Agenda garde la hauteur d'heure échelonnée mais le scroll vertical s'adapte.
- Gras (réglage « Texte en gras », `legibilityWeight`) : rien à faire si on reste sur les styles du système.

### 6.3 Icônes du site → SF Symbols

Le site utilise Lucide (`static/icons.svg`) ; l'app utilise **SF Symbols** (déjà licenciés pour les apps, et variables en poids avec le texte). ○ : **noms donnés de mémoire**, à vérifier dans l'app SF Symbols (aucun Mac ici). Garde-fou : un test unitaire qui parcourt la table et vérifie `UIImage(systemName:) != nil` (un nom faux ne casse pas la compilation, il affiche du vide).

| Site | SF Symbol | Site | SF Symbol |
|---|---|---|---|
| dashboard / home (Accueil) | `house` (ou `square.grid.2x2`) | notes | `text.book.closed` (ou `doc.text`) |
| tasks | `checklist` | calendar | `calendar` |
| more | `ellipsis` | plus | `plus` |
| search | `magnifyingglass` | check | `checkmark` |
| x | `xmark` | trash | `trash` |
| pin / pin-off | `pin` / `pin.slash` | pencil | `pencil` |
| chevron-left / right / down | `chevron.left` / `.right` / `.down` | clock | `clock` |
| map-pin | `mappin` (ou `mappin.and.ellipse`) | alert | `exclamationmark.triangle` |
| tag | `tag` | file / files | `doc` / `folder` |
| settings | `gearshape` | bell | `bell` |
| user / users | `person` / `person.2` | school | `graduationcap` |
| work / building | `briefcase` / `building.2` | book | `book` |
| link | `link` | image / camera | `photo` / `camera` |
| upload / download | `square.and.arrow.up` / `square.and.arrow.down` | logout | `rectangle.portrait.and.arrow.right` |
| refresh | `arrow.clockwise` | info | `info.circle` |
| sun / moon / monitor | `sun.max` / `moon` / `display` | key | `key` |
| bold / italic / strike | `bold` / `italic` / `strikethrough` | b-list / b-olist | `list.bullet` / `list.number` |
| b-quote / b-table | `text.quote` / `tablecells` | b-h1 (titre) | `textformat.size` |
| paperclip | `paperclip` | brain (Mémoire) | `brain` |
| chat (messagerie, plus tard) | `bubble.left` | 1life, panel-pin, panel-float, convert, replace… | **à décider** : symbole du système ou symbole personnalisé exporté depuis SF Symbols (sinon on supprime sur mobile) |

Règles : rendu `.symbolRenderingMode(.monochrome)` partout (la couleur est dans le style, pas dans le symbole) ; seule la coche de succès peut utiliser `.palette` ; pas de symbole rempli et contour mélangés sur une même barre ; « effets de symbole » (`.symbolEffect(.bounce)` ○) seulement sur la coche d'une tâche. **Ne jamais utiliser un symbole d'Apple d'une façon qui rappelle une de ses apps** (pas de carré rouge de Rappels, pas de « LUN 21 » de Calendrier).

### 6.4 Clair, sombre, contraste renforcé, VoiceOver

- **Clair / sombre** : le dessin livre les deux (`ecrans/*-clair.png`, `*-sombre.png`). Fond noir pur en sombre (écrans OLED), cartes #1c1c1e.
- **Contraste renforcé** (`colorSchemeContrast == .increased` ✓) : variantes de couleurs (§6.1), **bordures de 1 pt** sur les cartes et les puces, texte du segmenté en gras. Le verre est géré par le système.
- **Réduire la transparence** (`accessibilityReduceTransparency` ✓, « les fonds ne doivent pas être semi-transparents ») : nos vues de verre faites à la main (toast, bandeau, « + ») passent en fond **opaque** (`carte` + ombre).
- **Réduire les animations** : le zoom d'ouverture est géré par le système ; nos propres animations passent à un fondu de 100 ms (`accessibilityReduceMotion` ○) ; pas de rebond de coche.
- **VoiceOver** :
  - Une ligne de tâche = **un seul élément** (`.accessibilityElement(children: .combine)`) : « Relire le dossier E5, échéance aujourd'hui à 17 heures, priorité haute, espace École, à faire ». Action `Cocher` / `Décocher` en action rapide (`.accessibilityAction`), plus « Déplacer vers… » (remplace le glisser).
  - Case : `.accessibilityAddTraits(.isButton)` et `.accessibilityValue("cochée")`.
  - Agenda : chaque événement se lit « Développement web, de 10 h à 12 h, salle B12, École ». Ordre de lecture = ordre chronologique, pas l'ordre des colonnes. La ligne « maintenant » est masquée à VoiceOver.
  - Note en direct : au changement de présence, annonce « Thomas a rejoint la note ». La zone web expose son contenu (ProseMirror est lisible par VoiceOver : **à tester**, point de risque).
  - Pastilles d'espace : jamais la couleur seule : toujours le nom en texte.
  - Tous les boutons icône ont un `.accessibilityLabel` en français (« Fermer », « Nouvelle tâche »).
- **Cible tactile** : 44 pt partout (§4). **Tests à passer par écran** : clair, sombre, contraste renforcé, taille AX3, VoiceOver (parcours complet sans regarder), hors-ligne, réduire la transparence.

## 7. L'icône de l'app

Fichiers dans `ios/design/icone/`, 1024 × 1024 px, sans coins arrondis (le système les applique) :

| Fichier | Mode | Contenu | Alpha |
|---|---|---|---|
| `icone-1024-clair.png` | Par défaut (« Any ») | aile Survol noire #0B0B0F sur dégradé ivoire #FBFAF7 → #E9E6DE | **non** (le fichier est en RVB : l'App Store refuse l'alpha) |
| `icone-1024-sombre.png` | Sombre | aile blanche, **fond transparent** : le système met son fond | oui (c'est voulu pour cette variante) |
| `icone-1024-teinte.png` | Teinté | niveaux de gris : fond noir, aile en dégradé #F2F2F2 → #B8B8B8 ; le système colore la luminosité | non |
| `planche-icone.png` | — | les trois, grands et à 120/60/40/29 px, pour juger la lisibilité | — |

Source : le symbole figé de Camille (`/srv/atelier/cache/logo-survol/survol-symbole-noir.svg`, aile n° 1 de la v3), ici un seul tracé, sans mot (un mot sous 60 px est illisible). Taille : l'aile fait environ 58 % de la largeur ; centrage « à l'œil » (moyenne de la boîte et du centre de masse), car la masse de l'aile est à droite. Reproduction : `node ios/design/src/rendre-icones.mjs`.

**Installation (Xcode)** ✓ (« Configuring your app icon using an asset catalog ») : un seul 1024 px suffit pour iOS ; dans `AppIcon`, choisir « Single Size », puis poser les trois fichiers sur les apparences *Any*, *Dark*, *Tinted*. Dark : fond transparent recommandé ; Tinted : niveaux de gris. **Icon Composer (`.icon`, calques de verre d'iOS 26)** : non relu ; une v2 possible avec l'aile en un calque et un fond séparé, **après** avoir vu le rendu des trois variantes sur un vrai écran.

À savoir : la planche simule la teinte avec un filtre CSS (rendu indicatif) ; le rendu réel des trois modes n'a **pas** été vu sur iPhone. L'icône ne copie aucune icône d'Apple, mais Camille a signalé deux ressemblances possibles (le « swoosh » de Nike pour l'aile fine, un delta pour la pointe haute) et **aucune recherche d'antériorité n'a été faite** : à faire avant l'App Store (Antoine, classes 9 et 42).

## 8. Les 6 écrans de la démonstration à l'école

`ios/design/ecrans/`, 402×874 pt, clair et sombre. Données inventées (étudiants Inès et Thomas, cours « Développement web », « Réseaux », espaces Perso / École / Entreprise). L'heure est 9:41, la date lundi 11 janvier.

| # | Fichier | Montre | Composants (§2) |
|---|---|---|---|
| 1 | `1-connexion-*` | Logo, nom, une phrase, « Se connecter », « autre serveur » | vue simple, `glassProminent`, `webAuthenticationSession` |
| 2 | `2-accueil-*` | Prochain cours (dans 19 min), tâches du jour, notes récentes (Inès écrit en ce moment) | `List` insetGrouped, `TabView`, zoom |
| 3 | `3-taches-*` | Segmenté, sections En retard / Cette semaine / Plus tard, puces, « + » | `Picker(.segmented)`, `List`, `swipeActions` |
| 4 | `4-agenda-*` | Bande de la semaine, journée, ligne « maintenant », deux événements côte à côte | `ScrollView` à nous, `GlassEffectContainer` |
| 5 | `5-note-*` | Note partagée en direct : présence (IN, TH), curseurs nommés, sélection de Thomas, barre de mise en forme | `WKWebView`, barre clavier, pastilles |
| 6 | `6-espaces-*` | Feuille « Espaces » à mi-hauteur sur Tâches, École cochée | `.sheet` + `.presentationDetents([.medium])` |

**Ce que montre le dessin que le système ne ferait peut-être pas exactement** : la forme et la hauteur de la barre d'onglets et du segmenté (le système décide) ; la position du titre (le dessin met le titre sous le bouton d'espace, le système peut les placer sur la même ligne) ; la teinte du verre (réfraction réelle). C'est voulu : **le dessin sert l'intention, la CI et le Mac de Rémi servent la forme.**

Reproduction : `cd ios/design/src && node rendre-ecrans.mjs` (Chromium headless-shell, `playwright-core`, Inter en base64 : chemins par défaut de l'atelier, `PW` et `INTER` pour les changer).

## 9. Questions pour Rémi

1. **iOS minimum** : 26 seul (verre, minimisation de la barre, `searchToolbarBehavior`) ou 18 avec repli ? Recommandation : 26 seul pour la démonstration ; l'école a des iPhone récents ou prête des appareils.
2. **Notes hors-ligne** : lecture seule (recommandé, simple et honnête) ou brouillon local fusionné au retour (coûteux, risque de conflit avec ProseMirror) ?
3. **Tutoiement** dans toute l'app (comme le site) : ok ?
4. **Widget « Prochain cours »** : on le promet à l'école sans savoir s'il marche avec un compte gratuit (partage de données) : on le teste d'abord ?
5. **Corbeille** : durée de conservation réelle côté serveur (le texte « 30 jours » en dépend) ?
6. **Icône** : trois variantes livrées avec l'aile seule ; un mot « Survol » n'y figure pas. Valide-t-il ? Et la recherche d'antériorité de la marque avant l'App Store ?

## 10. Non vérifié, à savoir

- Aucun Swift compilé ; aucune capture sur iPhone ou simulateur. Les noms ○ ci-dessus sont de mémoire.
- La documentation Apple lue (`tutorials/data/documentation`) annonce des dépréciations « 27.3 » sur des formes de `draggable` / `dropDestination` : numéro de version **surprenant pour décembre 2026**, à recouper dans Xcode avant de s'y fier. Pour iOS 26, la forme `dropDestination(for:action:isTargeted:)` (introduite en iOS 16) est citée comme existante.
- `tabViewBottomAccessory(isEnabled:content:)` est ✓ en iOS **26.1** (pas 26.0) : on ne s'en sert pas dans ce dossier ; si on voulait y mettre « Prochain cours », ce serait un candidat (non retenu : il masquerait la rangée « Aujourd'hui / + » de l'Agenda).
- Le dessin approche le verre en CSS ; la réfraction, la lumière et la réponse au toucher du vrai verre ne sont pas représentées.
- Hauteur exacte du `.medium` sur iPhone 17 Pro : non mesurée (le dessin prend 420 pt).
- Contrastes mesurés sur les couleurs **de la maquette**, pas sur le verre réel (le contraste sur verre dépend du fond défilant : à mesurer sur appareil).
