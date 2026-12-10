#!/usr/bin/env bash
# Relevé manuel de quota : à utiliser quand la barre d'état ne tourne pas dans
# une session (mode serveur de Remote Control : voir la SPEC, « Points
# ouverts »). Claude lit le quota (la commande /usage dans l'app, ou ce que
# Rémi lui dit), puis appelle :
#
#   memoire-releve.sh --cinq 12 --cinq-reset 2026-12-10T15:30:00Z \
#                     --sept 2 --sept-reset 2026-12-14T09:00:00Z
#
# Le script construit le même relevé que la barre d'état reçoit (pourcentage
# consommé et remise à zéro de chaque fenêtre), puis passe par la même
# fonction (mc_releve de memoire-commun.sh) : cache local, memoire-alerte.txt,
# envoi au service (ici avant de rendre la main : rien ne survit à la commande
# dans le bac à sable). Affiche la même ligne que la barre d'état.
# Compte : celui du service (MEMOIRE_COMPTE). Sort avec 0, sauf 2 si l'appel est mal écrit.
set -uo pipefail

# shellcheck source=memoire-commun.sh
source "$(dirname "${BASH_SOURCE[0]}")/memoire-commun.sh" || { echo "mémoire : relevé en erreur"; exit 0; }

usage() {
  printf 'usage : memoire-releve.sh [--cinq <pourcentage> --cinq-reset <date ISO 8601>] [--sept <pourcentage> --sept-reset <date ISO 8601>]\n' >&2
  exit 2
}

cinq=-; cinq_reset=-; sept=-; sept_reset=-
while [ $# -gt 0 ]; do
  [ $# -ge 2 ] || usage
  case "$1" in
    --cinq) cinq="$2" ;;
    --cinq-reset) cinq_reset="$2" ;;
    --sept) sept="$2" ;;
    --sept-reset) sept_reset="$2" ;;
    *) usage ;;
  esac
  shift 2
done

e5=-; e7=-
if [ "$cinq_reset" != - ]; then e5="$(mc_epoch_iso "$cinq_reset")" || e5=-; fi
if [ "$sept_reset" != - ]; then e7="$(mc_epoch_iso "$sept_reset")" || e7=-; fi
# Une fenêtre sans pourcentage valide ou sans date lisible est ignorée.
mc_nombre "$cinq" && [ "$e5" != - ] || { cinq=-; e5=-; }
mc_nombre "$sept" && [ "$e7" != - ] || { sept=-; e7=-; }

main() {
  mc_init
  mc_releve direct "$cinq" "$e5" "$sept" "$e7" -
}

if ! main; then
  printf 'mémoire : relevé en erreur\n'
fi
exit 0
