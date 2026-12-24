#!/bin/bash
# Contrôle l'app compilée (exigence 15 et mode d'essai) ; ios.yml et le Mac lancent ceci :
#
#   ios/Config/controler.sh <chemin de Survol.app> [livree]
#
# « livree » : la version Release, qui ne doit contenir ni faux serveur ni coffre en mémoire.
set -uo pipefail
app=$1 sorte=${2:-essai}
plist="$app/Info.plist"

refuser() { echo "::error::$1"; exit 1; }

[ -f "$plist" ] || refuser "pas d'Info.plist dans $app"
for cle in NSAppTransportSecurity CFBundleURLTypes; do
  # CFBundleURLTypes : le retour de connexion passe par la fenêtre du système. Un schéma
  # déclaré ouvrirait l'app à n'importe quel lien.
  if plutil -extract "$cle" json -o - "$plist" >/dev/null 2>&1; then refuser "$cle dans Info.plist"; fi
done
hote=$(plutil -extract SurvolHote raw -o - "$plist")
[[ "$hote" =~ ^[a-z0-9]([a-z0-9.-]*[a-z0-9])?$ ]] || refuser "SurvolHote doit être un nom d'hôte seul, pas « $hote »"
minimum=$(plutil -extract MinimumOSVersion raw -o - "$plist")
[ "$minimum" = "26.0" ] || refuser "MinimumOSVersion vaut « $minimum », attendu 26.0"
# Deux Info.plist à tenir : sans cette clé, le Minuteur disparaît de l'écran verrouillé sans rien dire.
[ "$(plutil -extract NSSupportsLiveActivities raw -o - "$plist" 2>/dev/null)" = true ] || refuser "NSSupportsLiveActivities absent"

if [ "$sorte" = livree ]; then
  # TransportReseau doit s'y trouver : sinon, c'est la recherche elle-même qui ne marche plus.
  LC_ALL=C grep -rq TransportReseau "$app" || refuser "TransportReseau introuvable : le contrôle ne lit plus le binaire"
  for nom in TransportEssai CoffreMemoire EssaiFichiers EcranReunion; do
    if LC_ALL=C grep -rlq "$nom" "$app"; then refuser "« $nom » dans la version livrée"; fi
  done
  # L'essai du module Réunion : ni son micro ni son écoute en arrière-plan.
  for cle in NSMicrophoneUsageDescription NSSpeechRecognitionUsageDescription UIBackgroundModes; do
    if plutil -extract "$cle" json -o - "$plist" >/dev/null 2>&1; then refuser "$cle dans la version livrée"; fi
  done
fi
echo "app conforme ($sorte) : hôte $hote, iOS $minimum"
