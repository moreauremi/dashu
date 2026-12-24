# Survol sur iPhone : le guide du Mac

Ce Mac sert à deux choses : faire tourner une session Claude qui construit et essaie l'app, et installer l'app sur ton iPhone. Claude y travaille dans un utilisateur à part, **sans droits d'administrateur et sans aucune clé d'envoi vers GitHub** : il lit le dépôt public et rend ses modifications sous forme de correctif, que l'orchestrateur relit et envoie.

Versions de référence : Xcode 27.3 (27C47), simulateur iOS 27.3. L'ordinateur de GitHub qui vérifie l'app à chaque envoi (`ios.yml`) a le même Xcode, mais son simulateur est en iOS 27.2 : une différence d'écran de ce genre n'est pas une erreur.

## 1. Xcode (déjà fait)
Dans le Terminal, avec ton compte administrateur :

    sudo xcode-select -s /Applications/Xcode.app/Contents/Developer
    sudo xcodebuild -license accept
    sudo xcodebuild -runFirstLaunch
    xcodebuild -version

La dernière commande doit répondre `Xcode 27.3` (c'est ce que le Mac a répondu). Les simulateurs : `xcrun simctl list devices available`.

## 2. Créer l'utilisateur de Claude
Menu Apple > System Settings > Users & Groups > Add User. Type de compte : **Standard** (jamais Administrator). Nom : `claude`. Ensuite, System Settings > Menu Bar > **Fast User Switching** : ajoute-le à la barre des menus. (Les noms de menus sont ceux de macOS en anglais ; en français, ce sont leurs traductions.) Il te servira à passer de ton compte à celui de Claude sans fermer l'un ni l'autre.

## 3. Installer Claude Code (dans l'utilisateur `claude`)
Passe sur `claude`, ouvre le Terminal. Aucun mot de passe d'administrateur n'est demandé :

    curl -fsSL https://claude.ai/install.sh | bash

Ouvre une nouvelle fenêtre de Terminal et tape `claude --version`. Si le Mac répond « command not found » :

    echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zshrc
    source ~/.zshrc

Puis `claude` et suis les pages du navigateur pour te connecter avec ton compte claude.ai (un abonnement, pas une clé d'API : le Remote Control n'accepte pas les clés). `claude doctor` vérifie l'installation.

## 4. Récupérer le projet
Toujours dans `claude` :

    git config --global user.name Claude
    git config --global user.email noreply@anthropic.com
    git clone https://github.com/moreauremi/dashu.git ~/survol

Le projet Xcode est `~/survol/ios/Survol.xcodeproj`. Il est versionné, aucun outil à installer.

## 5. Les droits de Claude
Claude demande sinon une permission à chaque commande (elle arrive sur ton téléphone). Pour les commandes sans risque de l'app, et pour qu'il ne puisse jamais envoyer sur GitHub, colle ceci dans le Terminal de `claude` :

    mkdir -p ~/.claude && cat > ~/.claude/settings.json <<'EOF'
    {
      "permissions": {
        "allow": ["Bash(xcodebuild *)", "Bash(xcrun *)", "Bash(swift *)",
                  "Bash(git status *)", "Bash(git diff *)", "Bash(git log *)", "Bash(git fetch *)",
                  "Bash(git add *)", "Bash(git commit *)", "Bash(git format-patch *)"],
        "deny": ["Bash(git push *)", "Bash(gh *)"]
      }
    }
    EOF

Il n'a aucune clé GitHub : même sans cette règle, un envoi échouerait. Ne lui en donne pas.

## 6. Ouvrir le Remote Control et le garder actif
Dans le Terminal de `claude` :

    cd ~/survol
    caffeinate -is claude --remote-control "Mac Survol"

`caffeinate` empêche le Mac de s'endormir tant que Claude tourne. La première fois, Claude Code demande de faire confiance au dossier et d'activer le Remote Control : réponds oui. La session « Mac Survol » apparaît ensuite dans l'app Claude et sur claude.ai/code.

- **Laisse cette fenêtre ouverte.** Si tu la fermes, la session s'arrête. Pour la reprendre : `claude --continue`.
- Pour revenir sur ton compte, utilise le Fast User Switching (barre des menus). **Ne choisis jamais « Log Out »** pour `claude` : cela arrête Claude.
- Après un redémarrage du Mac, il faut rouvrir la session `claude` (son mot de passe) et relancer la commande ci-dessus.

## 7. Empêcher la veille
- Mac de bureau : System Settings > **Energy** > activer « Prevent automatic sleeping when the display is off ».
- MacBook : System Settings > **Battery** > Options > activer « Prevent automatic sleeping on power adapter when the display is off », et le laisser branché, capot ouvert (l'aide d'Apple ne dit pas ce qui se passe capot fermé).

## 8. Ouvrir le projet toi-même
Dans ton compte (le dossier de `claude` ne t'est pas ouvert) :

    git clone https://github.com/moreauremi/dashu.git ~/survol
    open ~/survol/ios/Survol.xcodeproj

Pour récupérer les mises à jour, même si d'anciens correctifs ont été posés dans ce dossier :

    cd ~/survol && git fetch origin && git reset --hard origin/v1

**Cela efface tes modifications locales de ce dossier**, correctifs compris ; `ios/Config/Local.xcconfig` (ta signature) reste. L'app dit sa version tout en bas de Compte : « 0.1.0 (14) » est la version 14.

Dans Xcode, choisis un iPhone (par exemple « iPhone 17 ») en haut de la fenêtre et appuie sur ▶ pour voir l'app dans le simulateur.

## 9. Installer l'app sur ton iPhone (compte Apple gratuit)
Dans **ta** session du Mac, pas celle de Claude. Il faut un iPhone en iOS 26 ou plus, et un câble. Compte un quart d'heure la première fois.

1. **Le projet.** Dans le Terminal (s'il est déjà là, mets-le d'abord à jour : § 8) :

       [ -d ~/survol ] || git clone https://github.com/moreauremi/dashu.git ~/survol
       open ~/survol/ios/Survol.xcodeproj

2. **Ton compte.** Xcode > Settings > Apple Accounts (ou « Accounts ») > **+** > ton identifiant Apple. Ton équipe porte la mention « (Personal Team) » ; le nom devant peut ne pas être le tien.
3. **L'iPhone, avant la suite** : Apple ne prépare rien pour une équipe sans appareil. Branche-le, déverrouille-le, touche « Se fier ». Choisis-le en haut de la fenêtre de Xcode, à la place du simulateur.
4. **Le mode développeur**, sur l'iPhone : Réglages > Confidentialité et sécurité > Mode développeur (tout en bas ; il n'apparaît qu'une fois l'iPhone vu par Xcode). L'iPhone redémarre, puis demande de confirmer.
5. **La signature.** Dans Xcode, clique sur le projet Survol (icône bleue, en haut à gauche), puis sur la cible **Survol** > Signing & Capabilities > Team : ta Personal Team. Recopie ensuite ce choix dans un fichier local, jamais envoyé, qui vaut aussi pour le widget :

       cd ~/survol/ios
       equipe=$(grep -m1 -oE 'DEVELOPMENT_TEAM = [A-Z0-9]{10}' Survol.xcodeproj/project.pbxproj) && echo "$equipe" > Config/Local.xcconfig && git checkout Survol.xcodeproj; cat Config/Local.xcconfig

   Il doit répondre `DEVELOPMENT_TEAM = ` et dix caractères. Si Xcode dit que le projet a changé sur le disque, choisis la version du disque.
6. **Lance** avec ▶, après avoir vérifié que c'est bien ton iPhone qui est choisi en haut de la fenêtre : Xcode garde parfois un iPad ou un iPhone virtuel. Si le Mac demande un mot de passe pour « codesign », c'est celui de ta session : « Always Allow ».
7. **La première fois**, l'iPhone refuse d'ouvrir l'app (« Développeur non approuvé ») : Réglages > Général > VPN et gestion de l'appareil > ton identifiant > Faire confiance. Puis ▶ encore.
8. **Le widget** : ouvre l'app une fois et connecte-toi, puis appuie longtemps sur l'écran d'accueil > Modifier > Ajouter un widget > Survol.

### Si Xcode refuse
Chaque ligne s'ajoute à la fin de `Config/Local.xcconfig` ; relance ensuite ▶.

- **« App Groups » refusé** : `SURVOL_DROITS =` (rien après le signe égal). L'app marche pareil, le widget dit seulement d'ouvrir l'app. Pas nécessaire avec un compte gratuit : le widget marche ainsi sur un vrai iPhone (vérifié le 22 décembre 2026) ([tableau d'Apple](https://developer.apple.com/help/account/reference/supported-capabilities-ios)).
- **Identifiant `dev.survol.app.essai` indisponible** : `SURVOL_BUNDLE_ID = dev.survol.app.remi`.
- **« Your team has no devices »** : l'iPhone n'est pas branché ou pas déverrouillé ; reprends à l'étape 3.

### Ce que le compte gratuit limite
L'app cesse de s'ouvrir au bout de **7 jours** : rebranche l'iPhone et appuie sur ▶, tes données restent. Il permet 3 apps par iPhone et 10 identifiants par 7 jours (Survol en prend 2 : l'app et le widget). Ni notifications à distance, ni TestFlight, ni App Store : cela demande le programme à 99 €. Les rappels de Survol marchent, ils sont posés par l'iPhone lui-même.

## Si ça ne va pas
- `claude: command not found` : étape 3 (rouvre le Terminal).
- La session n'apparaît pas dans l'app Claude : `claude doctor`, puis vérifie que tu es connecté avec ton compte claude.ai (étape 3).
- Les captures et le journal de la vérification de GitHub : onglet Actions du dépôt > « iOS » > artefacts `ios-captures` et `ios-resultats`.
