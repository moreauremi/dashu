#!/usr/bin/env bash
# Mémoire de Claude sur l'atelier : fonctions communes aux hooks et à la barre
# d'état. Chargé avec « source » par les autres scripts, depuis leur propre
# dossier (${BASH_SOURCE[0]}). Ce fichier ne fait rien tout seul.
#
# Portage de memoire-commun.ps1 (le PC de Rémi). Règles :
# * le jeton ne passe jamais par un argument de processus (visible dans `ps`),
#   ni par une variable exportée, ni par l'écran, ni par un journal : il est lu
#   dans le fichier de credential du service (builtin `read`) et transmis à
#   curl par son entrée standard (builtin `printf`, `curl --config -`) ;
# * aucun accès réseau ailleurs que vers le service mémoire ;
# * les scripts appelants sortent toujours avec 0 (le code 2 bloquerait Rémi) ;
# * pas de « set -x » ici ni ailleurs.
#
# Environnement reçu du service systemd :
#   CLAUDE_CONFIG_DIR   /srv/atelier/profils/<compte>
#   MEMOIRE_COMPTE      compte1 ou compte2
#   CREDENTIALS_DIRECTORY   contient MEMOIRE_TOKEN et MEMOIRE_TOKEN_AUTO
#   MEMOIRE_URL         (facultatif) remplace l'adresse du service, pour les tests
# L'état des hooks vit dans $CLAUDE_CONFIG_DIR/memoire/ (0700).

# Un PATH complet à la fin, sans toucher à l'ordre de celui qu'on reçoit.
export PATH="${PATH:-/usr/bin:/bin}:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"

MC_URL="${MEMOIRE_URL:-https://memoire.tailb0920f.ts.net}"
MC_URL="${MC_URL%/}"
# shellcheck disable=SC2034 # lu par les scripts qui sourcent ce fichier
MC_FENETRE_5H=$((5 * 3600))
MC_FENETRE_7J=$((7 * 24 * 3600))

# ---------------------------------------------------------------------
# Dossiers et compte
# ---------------------------------------------------------------------

# mc_init : pose MC_PROFIL, MC_ETAT et MC_COMPTE. Ne crée rien.
mc_init() {
  MC_PROFIL="${CLAUDE_CONFIG_DIR:-${HOME:-/tmp}/.claude}"
  MC_PROFIL="${MC_PROFIL%/}"
  MC_ETAT="$MC_PROFIL/memoire"
  MC_COMPTE="$(mc_compte)"
}

# mc_compte : l'étiquette du compte. Fixée par le service (MEMOIRE_COMPTE) ;
# à défaut, le nom du dossier du profil (compte1, compte2) ; sinon compte1.
mc_compte() {
  local base
  if [[ ${MEMOIRE_COMPTE:-} =~ ^[a-z0-9-]{1,24}$ ]]; then
    printf '%s' "$MEMOIRE_COMPTE"
    return
  fi
  base="${CLAUDE_CONFIG_DIR:-}"
  base="${base%/}"
  base="${base##*/}"
  if [[ $base =~ ^[a-z0-9-]{1,24}$ ]]; then
    printf '%s' "$base"
  else
    printf 'compte1'
  fi
}

# mc_assurer_etat : crée le dossier d'état (0700) s'il manque.
mc_assurer_etat() {
  [ -d "$MC_ETAT" ] && return 0
  ( umask 077; mkdir -p "$MC_ETAT" ) 2>/dev/null
}

# mc_ecrire_atomique <fichier> : écrit l'entrée standard (fichier temporaire,
# puis renommage).
mc_ecrire_atomique() {
  local f="$1" tmp
  mc_assurer_etat
  tmp="$(umask 077; mktemp "$f.XXXXXX" 2>/dev/null)" || return 1
  if cat > "$tmp" 2>/dev/null; then
    mv -f "$tmp" "$f" 2>/dev/null || { rm -f "$tmp"; return 1; }
  else
    rm -f "$tmp"
    return 1
  fi
}

# ---------------------------------------------------------------------
# Journal d'erreurs (jamais de jeton)
# ---------------------------------------------------------------------

# mc_masquer : retire de l'entrée standard tout ce qui ressemble à un jeton.
mc_masquer() {
  sed -E 's/mem_[0-9a-fA-F]{16,}/***/g'
}

# mc_erreur <source> <message> : une ligne dans erreurs.log (300 lignes au plus).
mc_erreur() {
  local log ligne n
  mc_assurer_etat || return 0
  log="$MC_ETAT/erreurs.log"
  ligne="$(printf '%s' "$2" | tr '\r\n\t' '   ' | mc_masquer | cut -c1-300)"
  printf '%s %s %s\n' "$(date +%Y-%m-%dT%H:%M:%S)" "$1" "$ligne" >> "$log" 2>/dev/null || return 0
  n="$(wc -c < "$log" 2>/dev/null || echo 0)"
  if [ "${n:-0}" -gt 81920 ]; then
    tail -n 300 "$log" | mc_ecrire_atomique "$log"
  fi
  return 0
}

# ---------------------------------------------------------------------
# Réseau (service mémoire seulement)
# ---------------------------------------------------------------------

# mc_jeton_fichier : le fichier de credential du jeton « journal ».
mc_jeton_fichier() {
  [ -n "${CREDENTIALS_DIRECTORY:-}" ] || return 1
  printf '%s/MEMOIRE_TOKEN_AUTO' "${CREDENTIALS_DIRECTORY%/}"
}

# mc_requete <méthode> <chemin> [fichier-corps] [type] [délai]
# Résultat : MC_CODE (0 : pas de réponse), MC_TEXTE (corps), MC_ERREUR.
# Rend 0 si le service a répondu 2xx. Le jeton est lu ici, dans une variable
# locale non exportée, et n'est écrit que sur le tube de curl.
mc_requete() {
  local methode="$1" chemin="$2" corps="${3:-}" type="${4:-application/json}" delai="${5:-5}"
  local f jeton="" sortie code rc
  local -a opts
  MC_CODE=0
  MC_TEXTE=""
  MC_ERREUR=""
  f="$(mc_jeton_fichier)" || { MC_ERREUR="jeton absent"; return 1; }
  { IFS= read -r jeton < "$f"; } 2>/dev/null || true
  jeton="${jeton%$'\r'}"
  if [ -z "$jeton" ]; then
    MC_ERREUR="jeton absent ou illisible"
    return 1
  fi
  # Le jeton entre dans une ligne de configuration de curl : on refuse tout
  # ce qui ne ressemble pas à un jeton (pas de guillemet, pas de retour à la ligne).
  if ! [[ $jeton =~ ^[A-Za-z0-9_.-]{8,200}$ ]]; then
    MC_ERREUR="jeton illisible"
    return 1
  fi
  mc_assurer_etat
  sortie="$(umask 077; mktemp "${MC_ETAT:-/tmp}/.reponse.XXXXXX" 2>/dev/null || mktemp 2>/dev/null)" || {
    MC_ERREUR="pas de fichier temporaire"
    return 1
  }
  opts=(-s --connect-timeout 3 --max-time "$delai" -o "$sortie" -w '%{http_code}'
    -A memoire-claude-atelier -H 'Accept: application/json, text/plain' -H 'Expect:')
  if [ "$methode" = POST ]; then
    opts+=(-X POST -H "Content-Type: $type")
    if [ -n "$corps" ]; then opts+=(--data-binary "@$corps"); else opts+=(--data-binary ''); fi
  fi
  code="$(printf 'header = "Authorization: Bearer %s"\n' "$jeton" |
    curl --config - "${opts[@]}" "$MC_URL$chemin" 2>/dev/null)"
  rc=$?
  jeton=""
  if [[ $code =~ ^[0-9]{3}$ ]]; then
    MC_CODE=$((10#$code))
  else
    MC_CODE=0
  fi
  if [ "$MC_CODE" -eq 0 ]; then
    MC_ERREUR="pas de réponse (curl $rc)"
  fi
  MC_TEXTE="$(cat "$sortie" 2>/dev/null)"
  rm -f "$sortie"
  [ "$MC_CODE" -ge 200 ] && [ "$MC_CODE" -lt 300 ]
}

# ---------------------------------------------------------------------
# Heures (Europe/Paris) et nombres
# ---------------------------------------------------------------------

mc_maintenant() { date +%s; }

# mc_epoch_iso <date ISO 8601> : secondes Unix, ou rien si illisible.
mc_epoch_iso() {
  local iso="$1"
  [[ $iso =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}[T\ ][0-9:.]+(Z|[+-][0-9]{2}(:?[0-9]{2})?)?$ ]] || return 1
  # Sans fuseau, la date est en UTC (comme AssumeUniversal sur le PC).
  [[ $iso =~ (Z|[+-][0-9]{2}(:?[0-9]{2})?)$ ]] || iso="${iso}Z"
  date -d "$iso" +%s 2>/dev/null
}

MC_JOURS=(dimanche lundi mardi mercredi jeudi vendredi samedi)
MC_JOURS_COURTS=(dim. lun. mar. mer. jeu. ven. sam.)
MC_MOIS=(x janvier février mars avril mai juin juillet août septembre octobre novembre décembre)

# mc_date_paris <epoch> : « AAAA-M-J H MM W » en heure de Paris.
mc_date_paris() {
  TZ=Europe/Paris date -d "@$1" '+%Y %-m %-d %-H %M %w'
}

# mc_heure_paris <epoch> : « 14 h 30 », précédé du jour (« lun. 14 h 30 ») si
# ce n'est pas aujourd'hui.
mc_heure_paris() {
  local a m j h mi w a2 m2 j2 txt
  read -r a m j h mi w <<< "$(mc_date_paris "$1")"
  read -r a2 m2 j2 _ <<< "$(mc_date_paris "$(mc_maintenant)")"
  txt="$h h $mi"
  if [ "$a-$m-$j" != "$a2-$m2-$j2" ]; then
    txt="${MC_JOURS_COURTS[$w]} $txt"
  fi
  printf '%s' "$txt"
}

# mc_date_paris_longue <epoch> : « jeudi 15 décembre 2026 à 14 h 30 ».
mc_date_paris_longue() {
  local a m j h mi w
  read -r a m j h mi w <<< "$(mc_date_paris "$1")"
  printf '%s %s %s %s à %s h %s' "${MC_JOURS[$w]}" "$j" "${MC_MOIS[$m]}" "$a" "$h" "$mi"
}

# mc_arrondi <x> : arrondi « loin de zéro », comme f64::round de Rust.
mc_arrondi() {
  awk -v x="$1" 'BEGIN { printf "%d", (x >= 0) ? int(x + 0.5) : -int(-x + 0.5) }'
}

# mc_rythme <resets_at> <maintenant> <fenêtre en secondes> : la part écoulée
# d'une fenêtre, de 0 à 100 (comme `rythme` de modele.rs).
mc_rythme() {
  awk -v r="$1" -v n="$2" -v f="$3" 'BEGIN {
    if (f <= 0) { print 0; exit }
    reste = r - n; if (reste < 0) reste = 0; if (reste > f) reste = f
    printf "%.4f", (f - reste) * 100.0 / f
  }'
}

# mc_ge <a> <b> : vrai si a >= b (décimaux).
mc_ge() { awk -v a="$1" -v b="$2" 'BEGIN { exit !(a >= b) }'; }
mc_gt() { awk -v a="$1" -v b="$2" 'BEGIN { exit !(a > b) }'; }

# mc_nombre <texte> : vrai si c'est un nombre décimal positif.
mc_nombre() { [[ ${1:-} =~ ^[0-9]+(\.[0-9]+)?$ ]]; }

# ---------------------------------------------------------------------
# Dernier relevé de quota d'un compte (état local, sans réseau)
# ---------------------------------------------------------------------

# mc_lire_quota <compte> : pose Q5P Q5R Q7P Q7R (« - » : inconnu).
mc_lire_quota() {
  local f="$MC_ETAT/quota-$1.json" l
  Q5P=-; Q5R=-; Q7P=-; Q7R=-
  [ -r "$f" ] || return 0
  l="$(jq -r '[.five_hour.pourcentage, .five_hour.resets_at, .seven_day.pourcentage, .seven_day.resets_at] | map(if . == null then "-" else tostring end) | join(" ")' "$f" 2>/dev/null)" || return 0
  read -r Q5P Q5R Q7P Q7R <<< "$l"
  : "${Q5P:=-}" "${Q5R:=-}" "${Q7P:=-}" "${Q7R:=-}"
}

# mc_autre_compte <compte> : le compte vers lequel basculer. Celui que le
# service conseille (cache-etat.json, écrit par l'envoi), sinon l'autre étiquette.
mc_autre_compte() {
  local compte="$1" f="$MC_ETAT/cache-etat.json" v=""
  if [ -r "$f" ]; then
    v="$(jq -r --arg c "$compte" 'if (.alerte.compte // "") == $c and (.alerte.vers // "") != "" then .alerte.vers elif (.conseille // "") != "" and .conseille != $c then .conseille else empty end' "$f" 2>/dev/null)" || v=""
  fi
  if [[ $v =~ ^[a-z0-9-]{1,24}$ ]] && [ "$v" != "$compte" ]; then
    printf '%s' "$v"
  elif [ "$compte" = compte1 ]; then
    printf 'compte2'
  else
    printf 'compte1'
  fi
}

# ---------------------------------------------------------------------
# Alerte pour Claude : texte prêt, affiché par memoire-gardien.sh
# ---------------------------------------------------------------------

# mc_texte_alerte <compte> <maintenant> <5P> <5R> <7P> <7R> : le texte que
# Claude doit lire à chaque message : alerte de quota (95 % et plus) et
# lissage (plus de 10 points d'avance sur la semaine). Rien s'il n'y a rien à dire.
mc_texte_alerte() {
  local compte="$1" now="$2" p5="$3" r5="$4" p7="$5" r7="$6"
  local nom="" pc="" resets="" fen vers pcn heure rythme ecart
  if [ "$p5" != - ] && [ "$r5" -gt "$now" ] && mc_ge "$p5" 95; then
    nom=5; pc="$p5"; resets="$r5"
  fi
  if [ "$p7" != - ] && [ "$r7" -gt "$now" ] && mc_ge "$p7" 95; then
    if [ -z "$nom" ] || mc_gt "$p7" "$pc"; then nom=7; pc="$p7"; resets="$r7"; fi
  fi
  if [ -n "$nom" ]; then
    vers="$(mc_autre_compte "$compte")"
    pcn="$(mc_arrondi "$pc")"
    heure="$(mc_heure_paris "$resets")"
    [ "$nom" = 5 ] && fen='5 h' || fen='7 j'
    if mc_ge "$pc" 98; then
      printf '[Gardien de quota] %s : fenêtre de %s à %s %% (remise à zéro %s). Préviens Rémi tout de suite, avant de continuer, et dis-lui « bascule maintenant vers %s ».\n' "$compte" "$fen" "$pcn" "$heure" "$vers"
    else
      printf '[Gardien de quota] %s : fenêtre de %s à %s %% (remise à zéro %s). Préviens Rémi tout de suite, avant de continuer. À 98 %% : dis-lui « bascule maintenant vers %s ».\n' "$compte" "$fen" "$pcn" "$heure" "$vers"
    fi
    printf 'Ne lance plus de sous-agent lourd.\n'
  fi
  if [ "$p7" != - ] && [ "$r7" -gt "$now" ]; then
    rythme="$(mc_rythme "$r7" "$now" "$MC_FENETRE_7J")"
    ecart="$(awk -v p="$p7" -v r="$rythme" 'BEGIN { printf "%.4f", p - r }')"
    if mc_gt "$ecart" 10; then
      printf "[Lissage] %s en avance de %s points sur la semaine : descends d'un cran dans la grille de routage.\n" "$compte" "$(mc_arrondi "$ecart")"
    fi
  fi
}

# mc_maj_alerte : lit le texte sur l'entrée standard et écrit
# memoire-alerte.txt (atomique), ou le supprime s'il est vide.
mc_maj_alerte() {
  local f="$MC_ETAT/memoire-alerte.txt" texte
  texte="$(cat)"
  if [ -z "$texte" ]; then
    rm -f "$f" 2>/dev/null
  else
    printf '%s\n' "$texte" | mc_ecrire_atomique "$f"
  fi
}

# ---------------------------------------------------------------------
# Envoi du relevé au service
# ---------------------------------------------------------------------

# mc_envoyer <compte> : POST /api/quota avec le dernier relevé, puis
# GET /api/quota dont l'état (compte conseillé, alertes) va dans cache-etat.json.
mc_envoyer() {
  local compte="$1" now corps="" sep=""
  [[ $compte =~ ^[a-z0-9-]{1,24}$ ]] || return 0
  now="$(mc_maintenant)"
  mc_lire_quota "$compte"
  if [ "$Q5P" != - ] && [ "$Q5R" -gt "$now" ]; then
    corps="$corps$sep{\"compte\":\"$compte\",\"fenetre\":\"five_hour\",\"pourcentage\":$Q5P,\"resets_at\":$Q5R}"
    sep=,
  fi
  if [ "$Q7P" != - ] && [ "$Q7R" -gt "$now" ]; then
    corps="$corps$sep{\"compte\":\"$compte\",\"fenetre\":\"seven_day\",\"pourcentage\":$Q7P,\"resets_at\":$Q7R}"
    sep=,
  fi
  [ -n "$corps" ] || return 0
  printf '[%s]' "$corps" > "$MC_ETAT/.corps-quota.$$" 2>/dev/null || return 0
  mc_requete POST /api/quota "$MC_ETAT/.corps-quota.$$" application/json 8 ||
    mc_erreur envoi-quota "POST HTTP $MC_CODE $MC_ERREUR"
  rm -f "$MC_ETAT/.corps-quota.$$"
  if mc_requete GET /api/quota "" "" 8 && [ -n "$MC_TEXTE" ]; then
    printf '%s\n' "$MC_TEXTE" | mc_ecrire_atomique "$MC_ETAT/cache-etat.json"
  else
    mc_erreur etat-quota "GET HTTP $MC_CODE $MC_ERREUR"
  fi
  return 0
}

# mc_releve <mode> <5P> <5R> <7P> <7R> <ctx> : commun à la barre d'état et à
# memoire-releve.sh. Les valeurs sont « - » quand la session ne les donne pas.
# Mode « fond » : l'envoi part dans un processus détaché (la barre d'état ne
# doit pas attendre) ; mode « direct » : l'envoi se fait avant de rendre la main
# (memoire-releve.sh, lancé dans le bac à sable : rien ne survit à la commande).
# Écrit le cache, memoire-alerte.txt, et affiche la ligne de la barre d'état.
mc_releve() {
  local mode="$1" p5="$2" r5="$3" p7="$4" r7="$5" ctx="$6"
  local now compte esc parts="" pc pire="" nom stamp dernier rythme7 vers pcn fen
  local n5p=- n5r=- n7p=- n7r=-
  now="$(mc_maintenant)"
  compte="$MC_COMPTE"
  mc_assurer_etat

  # --- Le relevé : ce que la session donne, complété par le dernier connu ---
  mc_lire_quota "$compte"
  r5="${r5%%.*}"; r7="${r7%%.*}"
  if mc_nombre "$p5" && [[ $r5 =~ ^[0-9]+$ ]]; then
    n5p="$p5"; n5r="$r5"
  elif [ "$Q5P" != - ] && [ "$Q5R" -gt "$now" ]; then
    n5p="$Q5P"; n5r="$Q5R"
  fi
  if mc_nombre "$p7" && [[ $r7 =~ ^[0-9]+$ ]]; then
    n7p="$p7"; n7r="$r7"
  elif [ "$Q7P" != - ] && [ "$Q7R" -gt "$now" ]; then
    n7p="$Q7P"; n7r="$Q7R"
  fi
  # Une fenêtre déjà remise à zéro n'est pas gardée ; un pourcentage reste entre 0 et 100.
  if [ "$n5p" != - ]; then
    if [ "$n5r" -gt "$now" ]; then n5p="$(awk -v p="$n5p" 'BEGIN { if (p > 100) p = 100; printf "%.1f", p }')"; else n5p=-; n5r=-; fi
  fi
  if [ "$n7p" != - ]; then
    if [ "$n7r" -gt "$now" ]; then n7p="$(awk -v p="$n7p" 'BEGIN { if (p > 100) p = 100; printf "%.1f", p }')"; else n7p=-; n7r=-; fi
  fi
  if [ "$n5p" != - ] || [ "$n7p" != - ]; then
    {
      printf '{"compte":"%s","at":%s' "$compte" "$now"
      [ "$n5p" != - ] && printf ',"five_hour":{"pourcentage":%s,"resets_at":%s}' "$n5p" "$n5r"
      [ "$n7p" != - ] && printf ',"seven_day":{"pourcentage":%s,"resets_at":%s}' "$n7p" "$n7r"
      printf '}\n'
    } | mc_ecrire_atomique "$MC_ETAT/quota-$compte.json"
  fi

  # --- L'affichage ---
  esc=$'\033'
  parts="$compte"
  if [ "$n5p" != - ]; then
    parts="$parts · 5 h $(mc_arrondi "$n5p") %"
  fi
  if [ "$n7p" != - ]; then
    rythme7="$(mc_rythme "$n7r" "$now" "$MC_FENETRE_7J")"
    parts="$parts · 7 j $(mc_arrondi "$n7p") % (rythme $(mc_arrondi "$rythme7") %)"
  fi
  if [ "$n5p" = - ] && [ "$n7p" = - ]; then
    parts="$parts · quota en attente"
  fi
  if mc_nombre "$ctx"; then
    parts="$parts · ctx $(mc_arrondi "$ctx") %"
  fi

  # --- Alerte : la fenêtre la plus haute, à partir de 95 % ---
  if [ "$n5p" != - ] && mc_ge "$n5p" 95; then pire=5; pc="$n5p"; fi
  if [ "$n7p" != - ] && mc_ge "$n7p" 95; then
    if [ -z "$pire" ] || mc_gt "$n7p" "$pc"; then pire=7; pc="$n7p"; fi
  fi
  if [ -n "$pire" ]; then
    vers="$(mc_autre_compte "$compte")"
    pcn="$(mc_arrondi "$pc")"
    [ "$pire" = 5 ] && fen='5 h' || fen='7 j'
    if mc_ge "$pc" 98; then
      parts="$parts · ${esc}[31mALERTE $fen à $pcn % → bascule vers $vers${esc}[0m"
    else
      parts="$parts · ${esc}[33mALERTE $fen à $pcn %, prépare-toi${esc}[0m"
    fi
  fi

  # --- Le texte d'alerte pour Claude, lu par memoire-gardien.sh ---
  # Écrit s'il y a une alerte, supprimé sinon (au plus une minute de retard).
  mc_texte_alerte "$compte" "$now" "$n5p" "$n5r" "$n7p" "$n7r" | mc_maj_alerte ||
    mc_erreur alerte "écriture de memoire-alerte.txt impossible"

  # --- Envoi au service, au plus une fois par minute et par compte ---
  if [ "$n5p" != - ] || [ "$n7p" != - ]; then
    stamp="$MC_ETAT/envoi-$compte.stamp"
    dernier=0
    if [ -r "$stamp" ]; then
      read -r dernier < "$stamp" 2>/dev/null || dernier=0
      [[ $dernier =~ ^[0-9]+$ ]] || dernier=0
    fi
    if [ $((now - dernier)) -ge 60 ]; then
      printf '%s\n' "$now" > "$stamp" 2>/dev/null
      if [ "$mode" = direct ]; then
        mc_envoyer "$compte"
      else
        # Détaché : le parent rend la main tout de suite, sans garder les tubes
        # de Claude Code ouverts (sinon il attendrait la fin de l'envoi).
        ( mc_envoyer "$compte" ) < /dev/null > /dev/null 2>&1 &
        disown 2>/dev/null || true
      fi
    fi
  fi
  printf '%s\n' "$parts"
}
