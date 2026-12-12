#!/usr/bin/env bash
# Hook SubagentStop (asynchrone) : dépose le run d'un sous-agent au service.
#
# Format (src/memoire/runs.rs) : du JSONL. Première ligne
#   {"memoire_run":{"compte","agent_type","modele","effort","titre","statut",
#                   "debut","fin","outils","tokens"}}
# puis les lignes de la transcription de l'agent (agent_transcript_path), telles
# quelles, MAIS avec les secrets retirés : avant tout envoi, ce qui ressemble à
# un jeton ou à une clé est remplacé par « [secret retiré] » (SPEC, étape 10 :
# deuxième barrière, si une lecture interdite passait quand même) :
#   mem_<16 hexa ou plus>, ghp_… (et gho_, ghu_, ghs_, ghr_), github_pat_…,
#   sk-ant-…, dashu_<16 hexa ou plus>, le mot de passe de toute URL
#   scheme://utilisateur:motdepasse@hôte (les proxys du bac à sable de Claude
#   sont dans HTTP_PROXY, ALL_PROXY… avec un utilisateur « srt.… »), tout jeton
#   « srt.… », et tout bloc -----BEGIN … -----END …-----.
#
# Le dépôt est d'abord rangé dans la file « a-envoyer » de l'état local
# ($CLAUDE_CONFIG_DIR/memoire/), puis la file est vidée (du plus ancien au
# plus récent). Un échec laisse le dépôt dans la file, réessayé au run suivant :
# 20 dépôts et 7 jours au plus. Ne bloque jamais, sort toujours avec 0.
#
# Tokens : somme, par message de l'assistant (compté une seule fois, même si la
# transcription le répète par bloc), de input + output + cache créé + cache lu.
set -uo pipefail

# shellcheck source=memoire-commun.sh
source "$(dirname "${BASH_SOURCE[0]}")/memoire-commun.sh" || exit 0

TAILLE_MAX=$((49 * 1024 * 1024))   # le service refuse au-delà de 50 Mio
LIGNE_MAX=$((2 * 1024 * 1024))     # trop gros : on écarte d'abord ces lignes (images)
LIGNE_ANALYSE_MAX=8000000          # au-delà, une ligne n'est pas analysée
FILE_MAX=20
FILE_JOURS=7
ENVOIS_PAR_PASSE=6

# filtrer_secrets : lit l'entrée standard, écrit la sortie standard sans secret.
# Une transcription est du JSONL : un bloc PEM y tient sur une ligne, ses retours
# à la ligne sont les deux caractères « \n ».
filtrer_secrets() {
  sed -E \
    -e 's/mem_[0-9a-fA-F]{16,}/[secret retiré]/g' \
    -e 's/dashu_[0-9a-fA-F]{16,}/[secret retiré]/g' \
    -e 's/gh[pousr]_[A-Za-z0-9]{10,}/[secret retiré]/g' \
    -e 's/github_pat_[A-Za-z0-9_]{10,}/[secret retiré]/g' \
    -e 's/sk-ant-[A-Za-z0-9_-]{10,}/[secret retiré]/g' \
    -e 's#(://[^:@/[:space:]"\\]+):[^@/[:space:]"\\]+@#\1:[secret retiré]@#g' \
    -e 's/srt\.[A-Za-z0-9_=-]{20,}/[secret retiré]/g' \
    -e 's/([A-Z0-9_]*PASSWORD=)[^[:space:]"\\]+/\1[secret retiré]/g' \
    -e 's/GOCSPX-[A-Za-z0-9_-]{20,}/[secret retiré]/g' \
    -e 's/eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}/[secret retiré]/g' \
    -e 's/eyJ[A-Za-z0-9+\/_=-]{30,}/[secret retiré]/g' \
    -e 's/-----BEGIN [A-Z0-9 ]+-----(([^-]|-{1,4}[^-])*)-----END [A-Z0-9 ]+-----/[secret retiré]/g' \
    -e 's/-----BEGIN [A-Z0-9 ]+-----([A-Za-z0-9+\/=]|\\)*/[secret retiré]/g'
}

# preparer_transcription <source> <destination> : copie filtrée, qui tient dans
# la limite du service (lignes énormes écartées, puis lignes les plus anciennes).
preparer_transcription() {
  local src="$1" dst="$2" taille budget
  taille="$(wc -c < "$src" 2>/dev/null || echo 0)"
  budget=$((TAILLE_MAX - 8192))
  if [ "${taille:-0}" -le "$budget" ]; then
    filtrer_secrets < "$src" > "$dst"
  else
    awk -v max="$LIGNE_MAX" 'length($0) > 0 && length($0) <= max' "$src" | filtrer_secrets > "$dst.gros"
    taille="$(wc -c < "$dst.gros" 2>/dev/null || echo 0)"
    if [ "${taille:-0}" -le "$budget" ]; then
      mv -f "$dst.gros" "$dst"
    else
      # Encore trop gros : les lignes les plus anciennes partent (et la première,
      # coupée en deux, aussi).
      tail -c "$budget" "$dst.gros" | sed '1d' > "$dst"
      rm -f "$dst.gros"
    fi
  fi
  # La dernière ligne doit finir par un retour à la ligne.
  if [ -s "$dst" ] && [ -n "$(tail -c 1 "$dst")" ]; then printf '\n' >> "$dst"; fi
}

# analyser <fichier> : pose A_TITRE A_MODELE A_TOKENS A_OUTILS A_DEBUT A_FIN A_ASSISTANT
# à partir de la transcription (déjà filtrée).
analyser() {
  local f="$1" an ts
  A_TITRE=""; A_MODELE=""; A_TOKENS=0; A_OUTILS=0; A_DEBUT=0; A_FIN=0; A_ASSISTANT=0
  an="$(umask 077; mktemp "$MC_ETAT/.analyse.XXXXXX")" || return 0
  jq -rR --argjson max "$LIGNE_ANALYSE_MAX" 'select(length < $max) | fromjson? | select(type == "object") | if .type == "user" then (.message.content | if type == "string" then . elif type == "array" then ([.[] | select(type == "object" and .type == "text") | .text] | join(" ")) else "" end | gsub("\\s+"; " ") | gsub("^ | $"; "") | select(length > 0) | "T\t" + .[0:80]) elif .type == "assistant" then ((.message.model // "" | select(length > 0 and . != "<synthetic>") | "M\t" + .), ("U\t" + (.message.id // "") + "\t" + ((.message.usage // {}) | ((.input_tokens // 0) + (.output_tokens // 0) + (.cache_creation_input_tokens // 0) + (.cache_read_input_tokens // 0)) | tostring)), ((.message.content // []) | arrays | .[] | select(type == "object" and .type == "tool_use") | "O\t" + (.id // ""))) else empty end' "$f" > "$an" 2>/dev/null
  A_TITRE="$(awk -F'\t' '$1 == "T" { print substr($0, 3); exit }' "$an")"
  A_MODELE="$(awk -F'\t' '$1 == "M" { m = $2 } END { print m }' "$an")"
  A_TOKENS="$(awk -F'\t' '$1 == "U" { id = $2; if (id == "" || !(id in vu)) { vu[id] = 1; t += $3 } } END { printf "%.0f", t }' "$an")"
  A_OUTILS="$(awk -F'\t' '$1 == "O" { id = $2; if (id == "") n++; else if (!(id in vo)) { vo[id] = 1; n++ } } END { printf "%.0f", n }' "$an")"
  A_ASSISTANT="$(awk -F'\t' '$1 == "U" { n++ } END { print n + 0 }' "$an")"
  rm -f "$an"
  # Horodatages : le plus ancien et le plus récent (ISO 8601 UTC : l'ordre du texte est l'ordre du temps).
  ts="$(grep -oE '"timestamp" ?: ?"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:.]+Z"' "$f" 2>/dev/null | sed -E 's/.*"([^"]+)"$/\1/' | sort)"
  if [ -n "$ts" ]; then
    A_DEBUT="$(mc_epoch_iso "$(printf '%s\n' "$ts" | head -n 1)")" || A_DEBUT=0
    A_FIN="$(mc_epoch_iso "$(printf '%s\n' "$ts" | tail -n 1)")" || A_FIN=0
  fi
  [[ $A_DEBUT =~ ^[0-9]+$ ]] || A_DEBUT=0
  [[ $A_FIN =~ ^[0-9]+$ ]] || A_FIN=0
  [[ $A_TOKENS =~ ^[0-9]+$ ]] || A_TOKENS=0
  [[ $A_OUTILS =~ ^[0-9]+$ ]] || A_OUTILS=0
  return 0
}

# envoyer_file <dossier> : vide la file, du plus ancien au plus récent.
envoyer_file() {
  local dossier="$1" f pris envoyes=0
  # Dépôts « en cours » abandonnés depuis plus de 10 minutes : on les remet dans la file.
  find "$dossier" -maxdepth 1 -name '*.jsonl.en-cours' -mmin +10 2>/dev/null | while read -r pris; do
    mv -f "$pris" "${pris%.en-cours}" 2>/dev/null
  done
  while IFS= read -r f; do
    [ "$envoyes" -ge "$ENVOIS_PAR_PASSE" ] && break
    f="$dossier/$f"
    pris="$f.en-cours"
    mv "$f" "$pris" 2>/dev/null || continue
    envoyes=$((envoyes + 1))
    if mc_requete POST /api/runs "$pris" application/x-ndjson 60; then
      rm -f "$pris"
    elif [ "$MC_CODE" -eq 400 ] || [ "$MC_CODE" -eq 413 ]; then
      # Refus définitif : le réessayer ne servirait à rien.
      mc_erreur run "refusé HTTP $MC_CODE $MC_TEXTE"
      rm -f "$pris"
    else
      mc_erreur run "HTTP $MC_CODE $MC_ERREUR : gardé pour plus tard"
      mv -f "$pris" "$f" 2>/dev/null
      [ "$MC_CODE" -eq 0 ] && break   # réseau coupé : inutile d'insister
    fi
  done < <(find "$dossier" -maxdepth 1 -name '*.jsonl' -printf '%f\n' 2>/dev/null | sort)
}

# plafonner_file <dossier> : 7 jours, puis 20 dépôts (les plus récents restent).
plafonner_file() {
  local dossier="$1" tous n
  find "$dossier" -maxdepth 1 \( -name '*.jsonl' -o -name '*.part' \) -mtime +"$FILE_JOURS" -delete 2>/dev/null
  tous="$(find "$dossier" -maxdepth 1 -name '*.jsonl' -printf '%f\n' 2>/dev/null | sort)"
  n="$(printf '%s' "$tous" | grep -c . || true)"
  if [ "${n:-0}" -gt "$FILE_MAX" ]; then
    printf '%s\n' "$tous" | head -n $((n - FILE_MAX)) | while read -r f; do rm -f "$dossier/$f"; done
  fi
}

main() {
  local entree agent_type transcription dernier_msg effort now meta
  local dossier nom depot tmp filtree titre debut fin statut
  mc_init
  entree="$(cat 2>/dev/null)" || entree=""
  [ -n "$entree" ] || return 0
  command -v jq > /dev/null 2>&1 || { mc_erreur run "jq introuvable"; return 0; }
  agent_type="$(printf '%s' "$entree" | jq -r '.agent_type // empty' 2>/dev/null)" || return 0
  transcription="$(printf '%s' "$entree" | jq -r '.agent_transcript_path // empty' 2>/dev/null)"
  dernier_msg="$(printf '%s' "$entree" | jq -r '.last_assistant_message // empty' 2>/dev/null)"
  effort="$(printf '%s' "$entree" | jq -r '(.effort // "") | if type == "string" then . elif type == "object" then (.level // .value // .name // "") else "" end' 2>/dev/null)"
  # shellcheck disable=SC2088 # « ~/ » est reçu tel quel dans le JSON : on compare le texte, on ne le développe pas
  case "$transcription" in "~/"*) transcription="${HOME:-}/${transcription#\~/}" ;; esac
  [ -f "$transcription" ] || transcription=""

  # Un SubagentStop sans type d'agent ni transcription utilisable (agent interne,
  # conversation principale) : rien à envoyer.
  if [ -z "$agent_type" ] && [ -z "$transcription" ]; then return 0; fi

  now="$(mc_maintenant)"
  mc_assurer_etat || return 0
  dossier="$MC_ETAT/a-envoyer"
  ( umask 077; mkdir -p "$dossier" ) 2>/dev/null || return 0
  nom="$now-$(od -An -N4 -tx1 /dev/urandom 2>/dev/null | tr -d ' \n')"
  depot="$dossier/$nom.jsonl"
  tmp="$depot.part"
  filtree="$(umask 077; mktemp "$dossier/.filtree.XXXXXX")" || return 0

  if [ -n "$transcription" ]; then
    preparer_transcription "$transcription" "$filtree"
    analyser "$filtree"
  else
    # Pas de transcription : le dernier message de l'agent sert de rapport.
    A_TITRE=""; A_MODELE=""; A_TOKENS=0; A_OUTILS=0; A_DEBUT=0; A_FIN=0; A_ASSISTANT=0
    if [ -n "$dernier_msg" ]; then
      printf '%s' "$dernier_msg" | filtrer_secrets |
        jq -Rsc '{type: "assistant", message: {role: "assistant", content: .}}' > "$filtree" 2>/dev/null
    fi
  fi

  titre="$A_TITRE"
  [ -n "$titre" ] || titre="$agent_type"
  debut="$A_DEBUT"; [ "$debut" -gt 0 ] || debut="$now"
  fin="$A_FIN"; [ "$fin" -gt 0 ] || fin="$now"
  statut=echec
  if [ "$A_ASSISTANT" -gt 0 ] || [ -n "$dernier_msg" ]; then statut=ok; fi
  meta="$(jq -nc --arg compte "$MC_COMPTE" --arg agent_type "$agent_type" --arg modele "$A_MODELE" \
    --arg effort "$effort" --arg titre "$titre" --arg statut "$statut" \
    --argjson debut "$debut" --argjson fin "$fin" --argjson outils "$A_OUTILS" --argjson tokens "$A_TOKENS" \
    '{memoire_run: {compte: $compte, agent_type: $agent_type, modele: $modele, effort: $effort, titre: $titre, statut: $statut, debut: $debut, fin: $fin, outils: $outils, tokens: $tokens}}' 2>/dev/null)" ||
    { rm -f "$filtree"; mc_erreur run "construction du dépôt impossible"; return 0; }
  # Le titre vient de la transcription déjà filtrée, mais le type d'agent non : un seul passage de plus.
  { printf '%s\n' "$meta" | filtrer_secrets; cat "$filtree"; } > "$tmp"
  rm -f "$filtree"
  mv -f "$tmp" "$depot" 2>/dev/null || { rm -f "$tmp"; return 0; }

  plafonner_file "$dossier"
  envoyer_file "$dossier"
  return 0
}

main || true
exit 0
