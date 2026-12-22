#!/bin/bash
# Les tests de l'app sur un simulateur, dans les deux thèmes. L'app est déjà
# compilée (xcodebuild build-for-testing) ; ios.yml et le Mac lancent ceci :
#
#   ios/Config/tester.sh <udid du simulateur> <DerivedData> <dossier des résultats>
#
# Le thème se règle par simctl : l'argument -AppleInterfaceStyle n'a pas d'effet
# sur une app iOS. Chaque test reçoit THEME et échoue si l'écran n'est pas dans
# ce thème : jamais de captures « sombres » restées claires.
set -uo pipefail
cd "$(dirname "$0")/.."
simulateur=$1 derive=$2 resultats=$3
mkdir -p "$resultats"

lancer() { # <thème> <thème de simctl> <arguments de xcodebuild…>
  local theme=$1 apparence=$2
  shift 2
  xcrun simctl ui "$simulateur" appearance "$apparence" || return 1
  rm -rf "$resultats/Survol-$theme.xcresult"
  TEST_RUNNER_THEME=$theme xcodebuild test-without-building \
    -project Survol.xcodeproj -scheme Survol \
    -destination "platform=iOS Simulator,id=$simulateur" \
    -derivedDataPath "$derive" \
    -resultBundlePath "$resultats/Survol-$theme.xcresult" "$@"
}

echec=0
lancer sombre dark -only-testing:SurvolUITests/CapturesUITests/testEcrans || echec=1
lancer clair light || echec=1
exit $echec
