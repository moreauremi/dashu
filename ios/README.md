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

Pour récupérer les mises à jour : `cd ~/survol && git pull`. Dans Xcode, choisis un iPhone (par exemple « iPhone 17 ») en haut de la fenêtre et appuie sur ▶ pour voir l'app dans le simulateur.

## 9. Plus tard : ton iPhone, avec le compte Apple gratuit
1. Xcode > Settings > Accounts (ou « Apple Accounts » selon la version) > **+** > ajoute ton identifiant Apple. L'équipe apparaît comme « Personal Team ».
2. Dans Xcode : le projet Survol > la cible Survol > Signing & Capabilities > « Automatically manage signing » > Team : ta Personal Team.
3. Pour ne pas modifier le projet versionné, recopie l'équipe dans un fichier local (jamais envoyé), puis remets le projet à l'identique :

       cd ~/survol/ios
       echo "DEVELOPMENT_TEAM = $(grep -m1 -o 'DEVELOPMENT_TEAM = [A-Z0-9]*' Survol.xcodeproj/project.pbxproj | sed 's/.*= //')" > Config/Local.xcconfig
       git checkout Survol.xcodeproj

   Si Apple refuse l'identifiant `dev.survol.app` (déjà pris), ajoute dans ce fichier une ligne `SURVOL_BUNDLE_ID = dev.survol.app.remi`.
4. Branche l'iPhone par câble, déverrouille-le, touche « Trust » (Se fier). Active le mode développeur : Settings > Privacy & Security > Developer Mode (il n'apparaît qu'après une première connexion à Xcode ; l'iPhone redémarre).
5. Choisis ton iPhone en haut de la fenêtre Xcode et appuie sur ▶. Si l'iPhone refuse d'ouvrir l'app (« Développeur non approuvé ») : Settings > General > VPN & Device Management > ton identifiant > Trust.

Si Xcode refuse le groupe d'apps (« App Groups ») à ta Personal Team, ajoute une ligne `SURVOL_DROITS =` (rien après le signe égal) dans `Config/Local.xcconfig` : l'app marche pareil, seul le widget reste sans données.

Avec le compte gratuit, l'app cesse de s'ouvrir au bout de 7 jours (relance ▶ pour la réinstaller), et il n'y a ni notifications à distance, ni TestFlight, ni App Store : cela demande le programme à 99 €.

## Si ça ne va pas
- `claude: command not found` : étape 3 (rouvre le Terminal).
- La session n'apparaît pas dans l'app Claude : `claude doctor`, puis vérifie que tu es connecté avec ton compte claude.ai (étape 3).
- Les captures et le journal de la vérification de GitHub : onglet Actions du dépôt > « iOS » > artefacts `ios-captures` et `ios-resultats`.
