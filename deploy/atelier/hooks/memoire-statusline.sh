#!/usr/bin/env bash
# Barre d'état de Claude Code + gardien de quota.
#
# Reçoit le JSON de la session sur l'entrée standard (rate_limits.five_hour et
# seven_day : used_percentage, resets_at en secondes Unix ; context_window.
# used_percentage) et affiche une ligne :
#   compte1 · 5 h 61 % · 7 j 42 % (rythme 38 %) · ctx 45 %
# Garde le dernier relevé du compte dans l'état local, écrit memoire-alerte.txt
# (alerte à 95 % puis 98 %, lissage), et lance, au plus une fois par minute et
# par compte, un processus détaché qui envoie le relevé au service.
#
# Le gardien ne change jamais de compte et ne lance aucune connexion : il
# prévient, c'est tout. Il n'y a plus de notification Windows : l'alerte passe
# par la session (memoire-gardien.sh), le bandeau de dashu et la notification
# mobile de Claude Code.
#
# Trace : barre-vue.txt (une ligne, écrasée à chaque appel) dit si la barre
# tourne dans cette session, si rate_limits est présent et si Remote Control
# est connecté. Sort toujours avec 0.
set -uo pipefail

# shellcheck source=memoire-commun.sh
source "$(dirname "${BASH_SOURCE[0]}")/memoire-commun.sh" || { echo "mémoire : barre d'état en erreur"; exit 0; }

main() {
  local entree champs p5 r5 p7 r7 ctx a_rl pont cfg
  mc_init
  entree="$(cat 2>/dev/null)" || entree=""
  p5=-; r5=-; p7=-; r7=-; ctx=-; a_rl=non
  if [ -n "$entree" ]; then
    champs="$(printf '%s' "$entree" | jq -r '[.rate_limits.five_hour.used_percentage, .rate_limits.five_hour.resets_at, .rate_limits.seven_day.used_percentage, .rate_limits.seven_day.resets_at, .context_window.used_percentage] | map(if . == null then "-" else tostring end) | join(" ")' 2>/dev/null)" || champs=""
    if [ -n "$champs" ]; then
      read -r p5 r5 p7 r7 ctx <<< "$champs"
      : "${p5:=-}" "${r5:=-}" "${p7:=-}" "${r7:=-}" "${ctx:=-}"
    else
      mc_erreur statusline "entrée illisible"
    fi
    if [ "$p5" != - ] || [ "$p7" != - ]; then a_rl=oui; fi
  fi

  # --- Trace : la barre d'état tourne-t-elle, et Remote Control est-il connecté ? ---
  pont=non
  [ -n "${CLAUDE_CODE_BRIDGE_SESSION_ID:-}" ] && pont=oui
  cfg=vide
  [ -n "${CLAUDE_CONFIG_DIR:-}" ] && cfg=renseigné
  printf '%s rate_limits=%s CLAUDE_CONFIG_DIR=%s bridge=%s\n' "$(date +%Y-%m-%dT%H:%M:%S%z)" "$a_rl" "$cfg" "$pont" |
    mc_ecrire_atomique "$MC_ETAT/barre-vue.txt" 2>/dev/null || true

  mc_releve fond "$p5" "$r5" "$p7" "$r7" "$ctx"
}

if ! main; then
  printf "mémoire : barre d'état en erreur\n"
fi
exit 0
