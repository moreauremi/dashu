#!/usr/bin/env bash
# Le garde des runners « pc-ci » (ACTIONS_RUNNER_HOOK_JOB_STARTED, déclaré par
# ci-runner.service, posé à root dans l'image ci-base par installer-ci.sh). Le
# runner le lance avant chaque job ; un code non nul fait échouer le job avant
# sa première étape (doc GitHub, « Running scripts before or after a job »).
#
# Pourquoi : le dépôt est public, et une pull request (d'une fork, même
# approuvée par erreur) tourne avec SON workflow : elle peut écrire
# « runs-on: pc-ci » et viser ces runners, quoi que dise le ci.yml de v1. Ici,
# seule passe la branche v1 de moreauremi/dashu (celle que seuls le gardien des
# clés et Rémi écrivent ; ni une autre branche, ni un tag), par un envoi, un
# lancement à la main ou une tâche planifiée (pages.yml). Le pages.yml de main
# reste chez GitHub : main n'a rien à faire ici.
#
# D'après la doc GitHub (« Variables », relue le 18 décembre 2026), un workflow
# ne peut pas réécrire les variables GITHUB_* ; que le garde voie bien les vraies
# valeurs n'est prouvé que par l'essai depuis une fork (README, « La CI sur le
# PC », geste 6, qui tente cette réécriture). Absentes : tout est refusé.
set -u
case "${GITHUB_REPOSITORY:-}|${GITHUB_REF:-}|${GITHUB_EVENT_NAME:-}" in
  "moreauremi/dashu|refs/heads/v1|push" | "moreauremi/dashu|refs/heads/v1|workflow_dispatch" | "moreauremi/dashu|refs/heads/v1|schedule") exit 0 ;;
esac
echo "pc-ci : job refusé (dépôt « ${GITHUB_REPOSITORY:-?} », ref « ${GITHUB_REF:-?} », événement « ${GITHUB_EVENT_NAME:-?} ») : seule la branche v1 de moreauremi/dashu (push, workflow_dispatch, schedule) tourne sur le PC de Rémi." >&2
exit 1
