#!/usr/bin/env bash
# Vérifie que la page servie est celle d'un commit relu (SPEC, « La page de
# validation »). À lancer par Rémi, depuis son PC (bash : Git Bash sous
# Windows, ou le Mac), après chaque publication et AVANT d'enregistrer la
# passkey :
#
#   bash deploy/valider/verifier.sh --commit <40 caractères>
#
# Il télécharge les trois fichiers de https://valider.dashu.dev/ et les mêmes
# de raw.githubusercontent.com à ce commit, compare leurs SHA-256 et dit
# « identique » (code 0) ou liste les écarts (code 1). Le pied de page de la
# page affiche une empreinte, mais une page piégée peut mentir : seul ce
# script fait foi.
set -euo pipefail

PAGE=https://valider.dashu.dev
BRUT=https://raw.githubusercontent.com/moreauremi/dashu
# Chemin servi, puis fichier du dépôt. « / » est index.html : ce que charge l'iPhone.
SERVIS=(/ /valider.js /valider.css)
NOMS=(index.html valider.js valider.css)

usage() {
  printf 'usage : bash deploy/valider/verifier.sh --commit <40 caractères hexadécimaux>\n' >&2
  exit 2
}

# sha <fichier ou entrée standard> : le SHA-256 en hexadécimal.
sha() {
  local h
  if command -v sha256sum >/dev/null 2>&1; then h="$(sha256sum "$@")"; else h="$(shasum -a 256 "$@")"; fi
  printf '%s\n' "${h%% *}"
}

if ! { [ $# -eq 2 ] && [ "$1" = --commit ] && [[ "$2" =~ ^[0-9a-f]{40}$ ]]; }; then usage; fi
commit="$2"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

# telecharger <adresse> <fichier> : sans suivre de redirection.
telecharger() {
  curl -fsS --proto '=https' --max-time 30 --max-filesize 1000000 -o "$2" "$1" 2>/dev/null
}

ecarts=0
for i in 0 1 2; do
  n="${NOMS[$i]}"
  s="" v=""
  # Une valeur changeante au bout de l'adresse contourne le cache de GitHub Pages.
  if telecharger "$PAGE${SERVIS[$i]}?verif=$(date +%s)" "$tmp/servi-$n"; then s="$(sha "$tmp/servi-$n")"; fi
  if telecharger "$BRUT/$commit/deploy/valider/$n" "$tmp/commit-$n"; then v="$(sha "$tmp/commit-$n")"; fi
  if [ -z "$v" ]; then
    echo "écart : $n : introuvable au commit $commit"
    ecarts=$((ecarts + 1))
  elif [ -z "$s" ]; then
    echo "écart : $n : absent de $PAGE (ou inaccessible)"
    ecarts=$((ecarts + 1))
  elif [ "$s" != "$v" ]; then
    echo "écart : $n : servi ${s:0:12}…, commit ${v:0:12}…"
    ecarts=$((ecarts + 1))
  fi
done

if [ "$ecarts" -ne 0 ]; then
  echo "La page servie n'est PAS le commit ${commit:0:7} ($ecarts écart(s)). N'enregistre pas la passkey."
  exit 1
fi
h="$(cat "$tmp/servi-index.html" "$tmp/servi-valider.js" "$tmp/servi-valider.css" | sha)"
echo "identique : la page servie est celle du commit ${commit:0:7}."
printf 'Empreinte de la page : %s %s %s %s\n' "${h:0:4}" "${h:4:4}" "${h:8:4}" "${h:12:4}"
