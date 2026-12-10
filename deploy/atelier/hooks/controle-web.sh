#!/usr/bin/env bash
# Hook PreToolUse (matcher « WebFetch ») : un domaine hors de la liste demande un clic (décision D7).
#
# Pourquoi un hook : les réglages imposés permettent WebFetch sans question
# vers neuf domaines (`allow`). Une règle `ask` générale sur WebFetch
# annulerait cette liste, car `ask` passe avant `allow` ; sans elle, en mode
# « auto », un autre domaine passerait par le classifieur, sans clic. Ce hook
# ne refuse jamais : « ask » seulement.
#
# Lit le JSON de l'événement sur l'entrée standard (tool_input.url) et en
# extrait l'hôte : schéma, « user@ », port, casse, point final et tout ce qui
# suit l'hôte (« / », « ? », « # », « \ ») sont écartés. Si l'hôte est exactement
# l'un de ces domaines, ou l'un de leurs sous-domaines, le hook ne dit rien et
# laisse faire :
#   code.claude.com, platform.claude.com, support.claude.com, github.com,
#   docs.github.com, raw.githubusercontent.com, crates.io, docs.rs,
#   doc.rust-lang.org
# Sinon, y compris pour une URL illisible (ni http ni https, caractère
# inattendu, adresse IPv6, pas d'hôte), décision « ask » avec l'hôte cité.
# Pièges écartés : github.com.evil.net, evil.net/github.com, github.com@evil.net,
# GITHUB.COM. Sort toujours avec 0.
set -uo pipefail

DOMAINES=(code.claude.com platform.claude.com support.claude.com github.com docs.github.com
  raw.githubusercontent.com crates.io docs.rs doc.rust-lang.org)

# demander <raison> : la raison ne contient ni guillemet ni antislash (l'hôte
# cité a déjà été validé : lettres, chiffres, points et tirets).
demander() {
  printf '{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"ask","permissionDecisionReason":"%s"}}\n' "$1"
  exit 0
}

# hote_de <url> : l'hôte en minuscules, sans point final ; échec si l'URL est illisible.
hote_de() {
  local reste="$1" autorite hote
  [[ $reste =~ ^[Hh][Tt][Tt][Pp][Ss]?:// ]] || return 1
  [[ $reste =~ [[:space:][:cntrl:]] ]] && return 1
  reste="${reste#*://}"
  autorite="${reste%%[/?#\\]*}"
  autorite="${autorite##*@}"            # « user:mot@ » : tout ce qui précède le dernier @
  [[ $autorite == \[* ]] && return 1     # adresse IPv6 : jamais dans la liste
  hote="${autorite%%:*}"                 # le port
  hote="${hote,,}"
  while [[ $hote == *. ]]; do hote="${hote%.}"; done
  [[ $hote =~ ^[a-z0-9]([a-z0-9.-]*[a-z0-9])?$ ]] || return 1
  [[ $hote == *..* ]] && return 1
  printf '%s' "$hote"
}

entree="$(cat 2> /dev/null)" || entree=""
url=""
if [ -n "$entree" ]; then
  url="$(printf '%s' "$entree" | jq -r '.tool_input.url // empty' 2> /dev/null)" || url=""
fi

if ! hote="$(hote_de "$url")"; then
  demander "WebFetch vers une adresse que le contrôle n'a pas su lire : il demande ton clic (contrôle de l'atelier)."
fi

for d in "${DOMAINES[@]}"; do
  if [ "$hote" = "$d" ] || [[ $hote == *".$d" ]]; then
    exit 0
  fi
done

demander "WebFetch vers « $hote » : ce domaine n'est pas dans la liste permise, donc il demande ton clic (contrôle de l'atelier)."
