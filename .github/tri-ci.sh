#!/usr/bin/env bash
# Le tri des fichiers changés (job « changements » de ci.yml) : quels jobs lancer.
#
#   git diff --no-renames --name-only A B | bash .github/tri-ci.sh
#   bash .github/tri-ci.sh tout | rien
#
# Une ligne « nom=true|false » par décision :
#   code     l'image et le binaire de la mémoire (jobs binaires, memoire, publier) ;
#   rust     fmt, clippy (job à part), tests, essais navigateur ;
#   scripts  les scripts du serveur (tests/deploy/) ;
#   demo     l'export de la démo ;
#   complet  ce que `rust` ne rejoue sinon que la nuit (clippy sans vecteurs).
# Un fichier que rien ne nomme ici, ou une liste vide : tout. La nuit rejoue tout.
# Testé par tests/deploy/tri-ci.sh.
set -euo pipefail

decider() { # decider <true|false> : la même réponse partout
  code=$1 rust=$1 scripts=$1 demo=$1 complet=$1
}

case "${1:-}" in
  tout) decider true ;;
  rien) decider false ;;
  "")
    decider false
    vide=oui
    while IFS= read -r f || [ -n "$f" ]; do
      vide=non
      case "$f" in
        # Les JSON d'essai de SurvolKit, que les tests Rust comparent à l'API ;
        # le reste de l'app iPhone n'entre dans aucun de ces jobs.
        ios/SurvolKit/Sources/SurvolKit/Essai/*) rust=true ;;
        ios/*) ;;
        # Ces scripts rejouent aussi l'installation dans « binaires » et « memoire ».
        deploy/* | tests/deploy/*) code=true rust=true scripts=true ;;
        tests/demo.rs) rust=true demo=true ;;
        tests/*) rust=true ;;
        src/demo/* | migrations/*) code=true rust=true demo=true ;;
        # Lus par tests/deploy/.
        src/main.rs | src/memoire/* | templates/confidentialite.html) code=true rust=true scripts=true ;;
        docs/*.md) ;;
        src/* | templates/* | static/* | frontend/* | .sqlx/* | migrations_memoire/* | docs/*) code=true rust=true ;;
        */*) decider true ;;
        # La doc à la racine ne change aucun binaire.
        *.md) ;;
        *) decider true ;;
      esac
    done
    [ "$vide" = non ] || decider true
    ;;
  *)
    echo "tri-ci.sh : « tout », « rien », ou la liste des fichiers sur l'entrée standard" >&2
    exit 2
    ;;
esac
printf '%s\n' "code=$code" "rust=$rust" "scripts=$scripts" "demo=$demo" "complet=$complet"
