#!/usr/bin/env bash
# Hook UserPromptSubmit : affiche l'alerte de quota préparée par la barre
# d'état (ou par memoire-releve.sh), si elle existe. Le texte écrit sur la
# sortie standard est ajouté au contexte de Claude à chaque message.
# Pas de réseau, démarrage rapide. Sort toujours avec 0.
set -uo pipefail

# shellcheck source=memoire-commun.sh
source "$(dirname "${BASH_SOURCE[0]}")/memoire-commun.sh" || exit 0

mc_init
f="$MC_ETAT/memoire-alerte.txt"
if [ -r "$f" ]; then
  cat "$f" 2>/dev/null || true
fi

exit 0
