#!/usr/bin/env bash
# Hook UserPromptSubmit : affiche l'alerte de quota préparée par la barre
# d'état (ou par memoire-releve.sh), si elle existe, et celle d'une session de
# l'autre compte figée sur une question (sessions-bloquees.txt). Le texte écrit sur la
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

# Session de l'AUTRE compte figée sur une question à l'écran (atelier-etat --ecrans :
# « <compte> <date ISO> » par ligne, jamais un texte de l'écran). Rémi ne la voit
# plus dans l'app : Claude le lui dit à chaque message tant qu'elle attend.
# ATELIER_SESSIONS_BLOQUEES remplace le chemin (tests).
b="${ATELIER_SESSIONS_BLOQUEES:-/var/lib/atelier/sessions-bloquees.txt}"
if [ -r "$b" ]; then
  while read -r compte iso _; do
    [[ $compte =~ ^[a-z0-9-]{1,24}$ ]] || continue
    [ "$compte" != "$MC_COMPTE" ] || continue
    depuis="$(mc_epoch_iso "$iso")" || continue
    [[ $depuis =~ ^[0-9]+$ ]] || continue
    printf "[Atelier] La session de %s attend une réponse à une question à l'écran depuis le %s : Rémi ne la voit plus dans l'app. Préviens-le tout de suite : console du conteneur atelier, \`runuser -u atelier -- tmux -S /run/atelier/%s/tmux attach\` (Ctrl+B puis d pour sortir).\n" \
      "$compte" "$(mc_date_paris_longue "$depuis")" "$compte"
  done < "$b"
fi
exit 0
