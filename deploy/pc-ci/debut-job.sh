#!/usr/bin/env bash
# Le garde des runners « pc-ci » (ACTIONS_RUNNER_HOOK_JOB_STARTED, déclaré par
# ci-runner.service, posé à root dans l'image ci-base par installer-ci.sh). Le
# runner le lance avant chaque job ; un code non nul fait échouer le job avant
# sa première étape (doc GitHub, « Running scripts before or after a job »).
#
# Pourquoi : le dépôt est public, et une pull request (d'une fork, même
# approuvée par erreur) tourne avec SON workflow : elle peut écrire
# « runs-on: pc-ci » et viser ces runners, quoi que dise le ci.yml de v1. Ici,
# seuls passent un envoi de branche (compte qui écrit dans le dépôt), un
# lancement à la main et une tâche planifiée (pages.yml) de moreauremi/dashu.
#
# Variables GITHUB_* absentes : tout est refusé (le premier run le montre).
set -u
case "${GITHUB_REPOSITORY:-}:${GITHUB_EVENT_NAME:-}" in
  moreauremi/dashu:push | moreauremi/dashu:workflow_dispatch | moreauremi/dashu:schedule) exit 0 ;;
esac
echo "pc-ci : job refusé (dépôt « ${GITHUB_REPOSITORY:-?} », événement « ${GITHUB_EVENT_NAME:-?} ») : seuls push, workflow_dispatch et schedule de moreauremi/dashu tournent sur le PC de Rémi." >&2
exit 1
