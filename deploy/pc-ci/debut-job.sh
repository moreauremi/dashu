#!/usr/bin/env bash
# Le garde du runner « pc-ci » (ACTIONS_RUNNER_HOOK_JOB_STARTED, déclaré dans le
# .env du runner par installer-ci.sh, posé à root dans la machine « ci »). Le
# runner le lance avant chaque job ; un code non nul fait échouer le job avant
# sa première étape.
#
# Pourquoi : le dépôt est public, et une pull request (d'une fork, même
# approuvée par erreur) tourne avec SON ci.yml : elle peut écrire
# « runs-on: pc-ci » et viser ce runner, quoi que dise le ci.yml de v1. Ici,
# seuls un envoi de branche (compte qui écrit dans le dépôt) et un lancement à
# la main de moreauremi/dashu passent.
#
# Les variables GITHUB_* du job : relevées dans la doc de GitHub (« Running
# scripts before or after a job »), non essayées ; absentes, tout est refusé
# (le premier run le montre, rien ne tourne en attendant).
set -u
case "${GITHUB_REPOSITORY:-}:${GITHUB_EVENT_NAME:-}" in
  moreauremi/dashu:push | moreauremi/dashu:workflow_dispatch) exit 0 ;;
esac
echo "pc-ci : job refusé (dépôt « ${GITHUB_REPOSITORY:-?} », événement « ${GITHUB_EVENT_NAME:-?} ») : seuls push et workflow_dispatch de moreauremi/dashu tournent sur le PC de Rémi." >&2
exit 1
