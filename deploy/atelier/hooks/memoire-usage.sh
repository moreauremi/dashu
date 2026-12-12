#!/usr/bin/env bash
# Hook Stop (asynchrone) : compte l'usage de la conversation principale et
# l'envoie au service mémoire (POST /api/usage, SPEC « Historique », étape 5).
#
# Il lit la transcription de la session (transcript_path), calcule LUI-MÊME
# l'usage par (modèle, palier) des messages de l'assistant arrivés depuis le
# dernier tour, avec les règles de src/memoire/usage.rs :
#   * un message (même message.id sur plusieurs lignes) compte une fois, la
#     première ligne faisant foi ; « <synthetic> » est ignoré ; les lignes des
#     sous-agents (isSidechain) aussi : SubagentStop les compte déjà ;
#   * cache écrit 5 min / 1 h (sans le détail, tout en 5 min), réflexion
#     (output_tokens_details.thinking_tokens), recherches web, « (fast) » ajouté
#     au modèle en mode rapide ;
#   * palier « long » quand entrée + cache écrit + cache lu dépasse 100 000.
# Il ne part que des NOMBRES et des étiquettes (nom du modèle nettoyé, palier,
# compte, session) : jamais une ligne de la conversation, ni dans ce qui est
# envoyé, ni dans l'état local, ni dans le journal d'erreurs (les erreurs de jq
# sont jetées : elles pourraient citer l'entrée).
#
# Un envoi par jour UTC de message (le service range par jour) :
#   {"compte","session","lignes":[{"modele","palier","messages","entree",
#    "sortie","reflexion","cache_5m","cache_1h","cache_lu","recherches_web"}],
#    "debut","fin"}
#
# État local, par session ($CLAUDE_CONFIG_DIR/memoire/usage-principal/<session>.json) :
# {"offset": octets déjà lus (toujours à une fin de ligne), "ids": les derniers
# message.id comptés}. Les ids évitent de recompter un message dont les lignes
# se répartissent sur deux tours (la transcription s'écrit en différé). Plusieurs
# Stop par session : chacun reprend à l'offset du précédent.
#
# File d'attente comme memoire-run.sh (usage-a-envoyer/, 20 dépôts, 7 jours) :
# un échec laisse le dépôt, réessayé au tour suivant. Ne bloque jamais, sort
# toujours avec 0.
#
# raccourci : une transcription réécrite plus courte que l'offset (compactage ?)
#   n'est pas recomptée, on repart de sa fin (on perd, on ne double pas) ;
#   une session reprise sous un autre identifiant avec l'historique copié serait
#   recomptée ; un envoi parti mais dont la réponse s'est perdue serait doublé.
#   À revoir si l'écart se voit dans l'Historique.
# raccourci : au plus 64 Mio lus par tour, le reste au tour suivant ; une ligne
#   de plus de 64 Mio sans retour à la ligne est sautée.
set -uo pipefail

# shellcheck source=memoire-commun.sh
source "$(dirname "${BASH_SOURCE[0]}")/memoire-commun.sh" || exit 0

LIGNE_MAX=8000000                  # au-delà, une ligne n'est pas analysée
LOT_MAX=$((64 * 1024 * 1024))      # octets lus par tour
JOURS_MAX=89                       # le service refuse au-delà de 90 jours
LIGNES_MAX=32                      # lignes (modèle, palier) par dépôt
IDS_GARDES=50
FILE_MAX=20
FILE_JOURS=7
ENVOIS_PAR_PASSE=10

# Le programme jq : lit les lignes de la transcription (jq -nR), rend
# {"depots":[{debut,fin,lignes}],"ids":[…]}. Arguments : now, max, jours,
# lignes, gardes (nombres), deja (les ids déjà comptés).
PROGRAMME_JQ="$(cat << 'JQ'
def n: if type == "number" then (floor | if . < 0 then 0 elif . > 1099511627776 then 1099511627776 else . end) else 0 end;
def plafond: if . > 1099511627776 then 1099511627776 else . end;
def epoch: try (sub("\\.[0-9]+Z$"; "Z") | fromdateiso8601) catch null;
reduce (inputs
    | select(length < $max and contains("\"usage\""))
    | fromjson?
    | select(type == "object" and .type == "assistant" and .isSidechain != true)
    | select((.message | type) == "object" and (.message.id | type) == "string" and (.message.model | type) == "string" and (.message.usage | type) == "object")
    | select(.message.model != "<synthetic>" and .message.model != "")
  ) as $l ({vus: ($deja | map({(.): true}) | add // {}), ids: $deja, msgs: []};
    if .vus[$l.message.id] then .
    else
      ($l.message.usage) as $u
      | ($u.input_tokens | n) as $e
      | ($u.cache_creation_input_tokens | n) as $ce
      | ($u.cache_read_input_tokens | n) as $cl
      | (($u.cache_creation | type) == "object") as $detail
      | .vus[$l.message.id] = true
      | .ids += [$l.message.id]
      | .msgs += [{
          ts: ((($l.timestamp | if type == "string" then epoch else null end) // $now) | if . > $now then $now else . end),
          modele: (($l.message.model[0:64] | gsub("[^A-Za-z0-9._:/() -]"; "_")) + (if $u.speed == "fast" then " (fast)" else "" end)),
          palier: (if $e + $ce + $cl > 100000 then "long" else "standard" end),
          messages: 1,
          entree: $e,
          sortie: ($u.output_tokens | n),
          reflexion: ((($u.output_tokens_details // {}) | if type == "object" then .thinking_tokens else null end) | n),
          cache_5m: (if $detail then ($u.cache_creation.ephemeral_5m_input_tokens | n) else $ce end),
          cache_1h: (if $detail then ($u.cache_creation.ephemeral_1h_input_tokens | n) else 0 end),
          cache_lu: $cl,
          recherches_web: ((($u.server_tool_use // {}) | if type == "object" then .web_search_requests else null end) | n)
        }]
    end)
| {
    depots: (.msgs
      | map(select(.ts >= $now - $jours * 86400))
      | group_by(.ts / 86400 | floor)
      | map({
          debut: (map(.ts) | min),
          fin: (map(.ts) | max),
          lignes: (group_by([.modele, .palier]) | map(. as $g | {
              modele: $g[0].modele, palier: $g[0].palier,
              messages: ($g | map(.messages) | add | plafond),
              entree: ($g | map(.entree) | add | plafond),
              sortie: ($g | map(.sortie) | add | plafond),
              reflexion: ($g | map(.reflexion) | add | plafond),
              cache_5m: ($g | map(.cache_5m) | add | plafond),
              cache_1h: ($g | map(.cache_1h) | add | plafond),
              cache_lu: ($g | map(.cache_lu) | add | plafond),
              recherches_web: ($g | map(.recherches_web) | add | plafond)
            }) | .[0:$lignes])
        })),
    ids: (.ids | .[-$gardes:])
  }
JQ
)"

# envoyer_file <dossier> : vide la file, du plus ancien au plus récent.
envoyer_file() {
  local dossier="$1" f pris envoyes=0
  # Dépôts « en cours » abandonnés depuis plus de 10 minutes : retour dans la file.
  find "$dossier" -maxdepth 1 -name '*.json.en-cours' -mmin +10 2>/dev/null | while read -r pris; do
    mv -f "$pris" "${pris%.en-cours}" 2>/dev/null
  done
  while IFS= read -r f; do
    [ "$envoyes" -ge "$ENVOIS_PAR_PASSE" ] && break
    f="$dossier/$f"
    pris="$f.en-cours"
    mv "$f" "$pris" 2>/dev/null || continue
    envoyes=$((envoyes + 1))
    if mc_requete POST /api/usage "$pris" application/json 15; then
      rm -f "$pris"
    elif [ "$MC_CODE" -eq 400 ] || [ "$MC_CODE" -eq 413 ]; then
      # Refus définitif : le réessayer ne servirait à rien.
      mc_erreur usage "refusé HTTP $MC_CODE $MC_TEXTE"
      rm -f "$pris"
    else
      mc_erreur usage "HTTP $MC_CODE $MC_ERREUR : gardé pour plus tard"
      mv -f "$pris" "$f" 2>/dev/null
      [ "$MC_CODE" -eq 0 ] && break   # réseau coupé : inutile d'insister
    fi
  done < <(find "$dossier" -maxdepth 1 -name '*.json' -printf '%f\n' 2>/dev/null | sort)
}

# plafonner_file <dossier> : 7 jours, puis 20 dépôts (les plus récents restent).
plafonner_file() {
  local dossier="$1" tous n
  find "$dossier" -maxdepth 1 \( -name '*.json' -o -name '*.part' \) -mtime +"$FILE_JOURS" -delete 2>/dev/null
  tous="$(find "$dossier" -maxdepth 1 -name '*.json' -printf '%f\n' 2>/dev/null | sort)"
  n="$(printf '%s' "$tous" | grep -c . || true)"
  if [ "${n:-0}" -gt "$FILE_MAX" ]; then
    printf '%s\n' "$tous" | head -n $((n - FILE_MAX)) | while read -r f; do rm -f "$dossier/$f"; done
  fi
}

# compter <transcription> <état> <session> <file> : lit les lignes nouvelles,
# range un dépôt par jour dans la file, puis avance l'état. Rend 0 même si rien
# n'est à faire.
compter() {
  local transcription="$1" etat="$2" session="$3" file="$4"
  local offset=0 ids='[]' taille lot complet partiel n sortie now i depot nom neuf
  now="$(mc_maintenant)"
  taille="$(stat -c %s "$transcription" 2>/dev/null)" || return 0
  [[ $taille =~ ^[0-9]+$ ]] || return 0
  if [ -f "$etat" ]; then
    # État illisible : on repart de la fin (perdre vaut mieux que doubler).
    offset="$(jq -r '.offset | if type == "number" and . >= 0 then floor else -1 end' "$etat" 2>/dev/null)"
    [[ $offset =~ ^-?[0-9]+$ ]] || offset=-1
    ids="$(jq -c '(.ids // []) | if type == "array" then map(select(type == "string")) else [] end' "$etat" 2>/dev/null)"
    [ -n "$ids" ] || ids='[]'
    if [ "$offset" -lt 0 ] || [ "$offset" -gt "$taille" ]; then
      printf '{"offset":%s,"ids":[]}\n' "$taille" | mc_ecrire_atomique "$etat"
      return 0
    fi
  fi
  [ "$taille" -gt "$offset" ] || return 0

  lot="$(umask 077; mktemp "$MC_ETAT/.usage-lot.XXXXXX")" || return 0
  n=$((taille - offset))
  [ "$n" -le "$LOT_MAX" ] || n="$LOT_MAX"
  if ! dd if="$transcription" of="$lot" bs=1M iflag=skip_bytes,count_bytes skip="$offset" count="$n" status=none 2>/dev/null; then
    rm -f "$lot"; mc_erreur usage "lecture de la transcription impossible"; return 0
  fi
  n="$(wc -c < "$lot" 2>/dev/null || echo 0)"
  # Seulement les lignes entières : la dernière, si elle n'est pas finie, attend le tour suivant.
  partiel=0
  if [ -n "$(tail -c 1 "$lot")" ]; then partiel="$(tail -n 1 "$lot" | wc -c)"; fi
  complet=$((n - partiel))
  if [ "$complet" -le 0 ] && [ "$n" -ge "$LOT_MAX" ]; then complet="$n"; fi   # ligne géante : sautée
  if [ "$complet" -le 0 ]; then rm -f "$lot"; return 0; fi

  sortie="$(umask 077; mktemp "$MC_ETAT/.usage-calcul.XXXXXX")" || { rm -f "$lot"; return 0; }
  if ! { head -c "$complet" "$lot" | { LC_ALL=C grep -a -F '"usage"' || true; } |
    timeout 60 jq -nRc --argjson now "$now" --argjson max "$LIGNE_MAX" --argjson jours "$JOURS_MAX" \
      --argjson lignes "$LIGNES_MAX" --argjson gardes "$IDS_GARDES" --argjson deja "$ids" "$PROGRAMME_JQ" > "$sortie" 2>/dev/null; }; then
    rm -f "$lot" "$sortie"
    mc_erreur usage "calcul impossible (jq ou délai) : on réessaiera au tour suivant"
    return 0
  fi
  rm -f "$lot"

  # Un dépôt par jour : la file d'abord, puis l'état (un arrêt entre les deux double au pire un tour).
  i=0
  while IFS= read -r depot; do
    i=$((i + 1))
    nom="$now-$(printf '%02d' "$i")-$(od -An -N3 -tx1 /dev/urandom 2>/dev/null | tr -d ' \n')"
    printf '%s\n' "$depot" > "$file/$nom.part" 2>/dev/null && mv -f "$file/$nom.part" "$file/$nom.json" 2>/dev/null
  done < <(jq -c --arg compte "$MC_COMPTE" --arg session "$session" '.depots[] | {compte: $compte, session: $session, lignes, debut, fin}' "$sortie" 2>/dev/null)
  neuf="$(jq -c --argjson offset $((offset + complet)) '{offset: $offset, ids}' "$sortie" 2>/dev/null)"
  if [ -n "$neuf" ]; then printf '%s\n' "$neuf" | mc_ecrire_atomique "$etat"; fi
  rm -f "$sortie"
  return 0
}

main() {
  local entree session transcription dossier file etat verrou
  mc_init
  entree="$(cat 2>/dev/null)" || entree=""
  [ -n "$entree" ] || return 0
  command -v jq > /dev/null 2>&1 || { mc_erreur usage "jq introuvable"; return 0; }
  session="$(printf '%s' "$entree" | jq -r '.session_id // empty | if type == "string" then . else empty end' 2>/dev/null)" || return 0
  transcription="$(printf '%s' "$entree" | jq -r '.transcript_path // empty | if type == "string" then . else empty end' 2>/dev/null)"
  [[ $session =~ ^[A-Za-z0-9_-]{1,64}$ ]] || return 0
  # shellcheck disable=SC2088 # « ~/ » est reçu tel quel dans le JSON : on compare le texte, on ne le développe pas
  case "$transcription" in "~/"*) transcription="${HOME:-}/${transcription#\~/}" ;; esac
  [ -f "$transcription" ] || return 0

  mc_assurer_etat || return 0
  dossier="$MC_ETAT/usage-principal"
  file="$MC_ETAT/usage-a-envoyer"
  ( umask 077; mkdir -p "$dossier" "$file" ) 2>/dev/null || return 0
  etat="$dossier/$session.json"
  # Un seul tour à la fois par session ; l'autre attend (le hook est asynchrone).
  verrou="$dossier/$session.lock"
  if command -v flock > /dev/null 2>&1; then
    exec 9> "$verrou" || return 0
    flock -w 30 9 || return 0
  fi
  # Les états d'une session muette depuis plus que la fenêtre de comptage ne servent plus.
  find "$dossier" -maxdepth 1 \( -name '*.json' -o -name '*.lock' \) -mtime +95 -delete 2>/dev/null

  compter "$transcription" "$etat" "$session" "$file"
  plafonner_file "$file"
  envoyer_file "$file"
  return 0
}

main || true
exit 0
