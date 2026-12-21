#!/usr/bin/env bash
# Test de deploy/hote (l'agent de validation des mises à jour sur l'iPhone,
# SPEC « dashu — Validation des mises à jour sur l'iPhone », critères
# « Agent de l'hôte »). Lancé par la CI (job `rust`) et à la main :
#
#   bash tests/deploy/valideur.sh                 toutes les sections
#   bash tests/deploy/valideur.sh --section <nom> une section
#
# Contre de faux pct (conteneurs dashu, memoire, atelier), curl (API de
# GitHub, raw.githubusercontent.com) et id, dans un dossier temporaire, avec
# une vraie clé P-256 créée par openssl, qui signe au format WebAuthn
# (authenticatorData || SHA-256(clientDataJSON), ECDSA en DER). Aucun réseau,
# aucun root. L'agent testé est une copie de deploy/hote/dashu-valideur dont
# seules les constantes changent (dossier d'état, PATH, horloge, terminal).
#
# Prérequis : bash, jq, openssl, flock, coreutils.
set -euo pipefail

ICI="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ICI"
AGENT="$ICI/deploy/hote/dashu-valideur"
INSTALLER="$ICI/deploy/hote/installer.sh"
SECTIONS=(valideur-statique valideur-assertion-valide valideur-refus valideur-sortie-piegee valideur-souhait
  valideur-demande valideur-canal valideur-resume valideur-execution valideur-une-seule-demande valideur-github-limite
  valideur-verrou valideur-enregistrement valideur-installation valideur-portfolio valideur-social)
CHOIX=("${SECTIONS[@]}")
while [ $# -gt 0 ]; do
  case "$1" in
    --section) CHOIX=("${2:?--section <nom>}") && shift ;;
    *) echo "option inconnue : $1" >&2 && exit 2 ;;
  esac
  shift
done

fail() { echo "ÉCHEC : $*" >&2 && exit 1; }
etape() { printf '\n----- %s\n' "$*"; }
ok() { printf '  ok : %s\n' "$*"; }
contient() { grep -qF -- "$2" <<<"$1" || fail "$3 : « $2 » manque dans : $1"; }

for o in jq openssl flock base64 sha256sum od timeout; do
  command -v "$o" >/dev/null || fail "$o est nécessaire"
done

T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT

ORIGINE=https://valider.dashu.dev
NOW=1765540800
DEPUIS=1111111111111111111111111111111111111111
S1=2222222222222222222222222222222222222222
S2=3333333333333333333333333333333333333333
CRED=Y3JlZC1pZC1kZS10ZXN0  # base64url de « cred-id-de-test »

b64u() { base64 -w0 | tr -- '+/' '-_' | tr -d '='; }

# La clé de test (celle de « l'iPhone ») et une autre.
openssl ecparam -name prime256v1 -genkey -noout -out "$T/cle.key" 2>/dev/null
openssl pkey -in "$T/cle.key" -pubout -out "$T/cle.pem"
openssl pkey -in "$T/cle.key" -pubout -outform DER -out "$T/cle.spki"
openssl ecparam -name prime256v1 -genkey -noout -out "$T/autre.key" 2>/dev/null
openssl pkey -in "$T/autre.key" -pubout -outform DER -out "$T/autre.spki"

# ====================================================================
# Le faux monde : pct, curl, id ; une copie de l'agent
# ====================================================================

# preparer <nom> : un monde neuf dans $W, avec la clé de test enregistrée et
# dernier = DEPUIS.
preparer() {
  W="$T/$1"
  rm -rf "$W"
  mkdir -p "$W/bin" "$W/etat" "$W/gh" "$W/dashu" "$W/atelier"
  chmod 700 "$W/etat"
  echo "$NOW" >"$W/maintenant"
  sed -e "s#^ETAT=.*#ETAT=$W/etat#" \
    -e "s#^export PATH=.*#export PATH=\"$W/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\"#" \
    -e "s#^TERMINAL=.*#TERMINAL=$W/terminal#" -e "s#^PAUSE=.*#PAUSE=0#" \
    -e "s#^maintenant() .*#maintenant() { cat $W/maintenant; }#" "$AGENT" >"$W/dashu-valideur"
  for m in "^ETAT=$W/etat\$" "^export PATH=\"$W/bin:" "^TERMINAL=$W/terminal\$" '^PAUSE=0$' "^maintenant() { cat $W/maintenant; }\$"; do
    grep -q "$m" "$W/dashu-valideur" || fail "la copie de l'agent n'a pas pris : $m"
  done
  printf '#!/usr/bin/env bash\necho 0\n' >"$W/bin/id"
  # Le faux pct : trois conteneurs ; chaque appel noté tel quel (pct.log),
  # les actions à part (actions.log), dans l'ordre.
  cat >"$W/bin/pct" <<EOF
#!/usr/bin/env bash
W="$W"
EOF
  cat >>"$W/bin/pct" <<'EOF'
printf 'pct %s\n' "$*" >>"$W/pct.log"
case "$1" in
  list)
    printf 'VMID       Status     Lock         Name\n101        running                 dashu\n102        running                 memoire\n104        running                 portfolio\n123        running                 atelier\n'
    exit 0 ;;
  exec) ;;
  *) exit 2 ;;
esac
ct="$2"
[ "$3" = -- ] || exit 2
shift 3
case "$ct:$1" in
  123:head)
    case "$*" in
      "head -c 64 /var/lib/atelier-cles/souhait") f=souhait ;;
      "head -c 64 /var/lib/atelier-cles/souhait-portfolio") f=souhait-portfolio ;;
      "head -c 64 /var/lib/atelier-cles/souhait-social") f=souhait-social ;;
      "head -c 8492 /var/lib/atelier-cles/social/apercu") f=apercu ;;
      # L'image et la photo de profil, rangées par le gardien sous l'empreinte.
      "head -c 4000001 /var/lib/atelier-cles/social/"*/image.jpg | "head -c 200001 /var/lib/atelier-cles/social/"*/profil.jpg)
        f="social/${4#/var/lib/atelier-cles/social/}" ;;
      *) exit 98 ;;
    esac
    [ ! -f "$W/atelier/code" ] || exit "$(cat "$W/atelier/code")"
    exec head -c "$3" "$W/atelier/$f" 2>/dev/null ;;
  # La publication sociale : le gardien sous son utilisateur, par systemd-run, noté tel quel.
  123:/usr/bin/systemd-run)
    printf 'pct exec %s -- %s\n' "$ct" "$*" >>"$W/actions.log"
    exit "$(cat "$W/code-social" 2>/dev/null || echo 0)" ;;
  # Le portfolio : « lire » rend ce que le test a écrit ; « publier » est noté.
  104:/usr/local/sbin/portfolio-publier)
    case "$2" in
      lire) [ $# -eq 2 ] || exit 2
        cat "$W/portfolio-lire"
        exit "$(cat "$W/code-portfolio-lire" 2>/dev/null || echo 0)" ;;
      publier) [ $# -eq 3 ] || exit 2
        printf 'pct exec %s -- %s\n' "$ct" "$*" >>"$W/actions.log"
        exit "$(cat "$W/code-portfolio" 2>/dev/null || echo 0)" ;;
    esac ;;
  101:/usr/local/sbin/dashu-validation)
    case "$2" in
      deposer) cat >"$W/dashu/depot-$3" && echo "$3" >"$W/dashu/actif" && echo "$4" >"$W/dashu/expire-$3"
        exit "$(cat "$W/dashu/code-deposer" 2>/dev/null || echo 0)" ;;
      lire) echo "$3" >>"$W/dashu/lectures"
        if [ -x "$W/dashu/lire.sh" ]; then exec "$W/dashu/lire.sh" "$3"; fi
        cat "$W/dashu/lire" 2>/dev/null
        exit 0 ;;
      resultat) cat >"$W/dashu/resultat-$4" && echo "$3" >"$W/dashu/resultat-id"; exit 0 ;;
      annuler) echo "$3" >>"$W/dashu/annulees"; exit 0 ;;
    esac ;;
  102:/usr/local/sbin/memoire-update | 101:/usr/local/sbin/dashu-update)
    printf 'pct exec %s -- %s\n' "$ct" "$*" >>"$W/actions.log"
    n="${1##*/}"
    exit "$(cat "$W/code-${n%-update}" 2>/dev/null || echo 0)" ;;
esac
echo "faux pct : commande inattendue : $ct $*" >&2
exit 99
EOF
  # Le faux curl : l'API de GitHub et raw.githubusercontent.com, depuis $W/gh.
  cat >"$W/bin/curl" <<EOF
#!/usr/bin/env bash
W="$W"
EOF
  cat >>"$W/bin/curl" <<'EOF'
out="" url=""
while [ $# -gt 0 ]; do
  case "$1" in
    -o) out="$2" && shift ;;
    -H | --max-time | --max-filesize | --proto) shift ;;
    -*) ;;
    *) url="$1" ;;
  esac
  shift
done
echo "$url" >>"$W/curl.log"
case "$url" in
  "https://api.github.com/repos/moreauremi/dashu/actions/workflows/ci.yml/runs?branch=v1&event=push&per_page=1") src=runs.json ;;
  https://api.github.com/repos/moreauremi/dashu/branches/v1) src=branche.json ;;
  https://api.github.com/repos/moreauremi/dashu/compare/refs/tags/canal-v1...*) src=canal.json ;;
  https://api.github.com/repos/moreauremi/dashu/compare/*) src=compare.json ;;
  https://raw.githubusercontent.com/moreauremi/dashu/*/deploy/atelier/creer.sh) src=creer.sh ;;
  *) exit 22 ;;
esac
[ -f "$W/gh/$src" ] || exit 22
cp "$W/gh/$src" "$out"
EOF
  # creer.sh tel que « GitHub » le sert : il note ses arguments.
  cat >"$W/gh/creer.sh" <<EOF
#!/usr/bin/env bash
printf 'creer.sh %s\n' "\$*" >>"$W/actions.log"
exit "\$(cat "$W/code-atelier" 2>/dev/null || echo 0)"
EOF
  chmod +x "$W/bin/"*
  echo "$DEPUIS" >"$W/etat/dernier"
  cp "$T/cle.pem" "$W/etat/cle.pem"
  echo "$CRED" >"$W/etat/identifiant"
  chmod 600 "$W/etat/"*
  github_vert "$S1"
}

# agent <commande> : lance la copie ; sortie dans $W/sortie, code dans CODE.
agent() {
  CODE=0
  bash "$W/dashu-valideur" "$@" >"$W/sortie" 2>&1 </dev/null || CODE=$?
  SORTIE="$(cat "$W/sortie")"
}
passe() { agent passe; [ "$CODE" = 0 ] || fail "passage : code $CODE : $SORTIE"; }
avancer() { echo $(($(cat "$W/maintenant") + $1)) >"$W/maintenant"; }
souhait() { printf '%s\n' "$1" >"$W/atelier/souhait"; }

# github <S> <statut> <conclusion> [branche] [sommet] [comparaison] : l'état
# de GitHub vu par le faux curl. canal-v1 pointe sur S, sauf si le test l'a
# fixé (fichier canal.fixe).
github() {
  jq -n --arg s "$1" --arg st "$2" --arg c "$3" --arg b "${4:-v1}" '{workflow_runs: [{id: 20412345678,
    head_branch: $b, event: "push", status: $st, conclusion: (if $c == "null" then null else $c end), head_sha: $s,
    head_repository: {full_name: "moreauremi/dashu"}, head_commit: {message: "Titre du commit\n\nCorps du message"}}]}' \
    >"$W/gh/runs.json"
  jq -n --arg s "${5:-$1}" '{commit: {sha: $s}}' >"$W/gh/branche.json"
  [ -f "$W/gh/canal.fixe" ] || canal "$1"
  [ ! -f "$W/gh/fichiers.json" ] || return 0
  jq -n --arg st "${6:-ahead}" --arg s "$1" '{status: $st, total_commits: 2,
    commits: [{sha: "4444444444444444444444444444444444444444", commit: {message: "Premier"}},
              {sha: $s, commit: {message: "Titre du commit\n\nCorps"}}],
    files: [{filename: "src/main.rs", status: "modified", additions: 3, deletions: 1},
            {filename: "deploy/atelier/creer.sh", status: "modified", additions: 12, deletions: 3}]}' \
    >"$W/gh/compare.json"
}
github_vert() { github "$1" completed success; }
# canal <B> [comparaison] [base commune] : la réponse de compare/refs/tags/canal-v1...<sommet>.
canal() {
  jq -n --arg b "$1" --arg st "${2:-identical}" --arg m "${3:-$1}" '{status: $st,
    base_commit: {sha: $b, commit: {message: "Titre du commit\n\nCorps"}}, merge_base_commit: {sha: $m}}' >"$W/gh/canal.json"
}

# nouvelle_demande [S] : un souhait, une CI verte sur S, un passage ; l'id
# de la demande dans ID.
nouvelle_demande() {
  local s="${1:-$S1}"
  avancer 300
  souhait $(($(cat "$W/maintenant") - 30))
  github_vert "$s"
  passe
  [ -f "$W/etat/demande.json" ] || fail "nouvelle_demande : aucune demande créée : $SORTIE"
  ID="$(jq -r .id "$W/etat/demande.json")"
  [ "$(cat "$W/dashu/actif")" = "$ID" ] || fail "nouvelle_demande : la demande n'est pas déposée dans dashu"
  cmp -s "$W/etat/demande.json" "$W/dashu/depot-$ID" || fail "nouvelle_demande : octets déposés ≠ copie de l'agent"
}

# signer <octets de la demande> : la ligne `oui …` d'une assertion WebAuthn.
# Réglages par variables : TYPE, ORIG, CROSS (texte JSON), EXTRA (champs en
# plus), CHAL, RP, FLAGS (hexadécimal), CLE (fichier .key), ID_CRED,
# BOURRE (espaces ajoutés au clientDataJSON), SIG_PLUS, AD_PLUS, ABIME.
signer() {
  local d="$T/signer" chal
  mkdir -p "$d"
  chal="${CHAL:-$(openssl dgst -sha256 -binary "$1" | b64u)}"
  printf '{"type":"%s","challenge":"%s","origin":"%s","crossOrigin":%s%s}%*s' \
    "${TYPE:-webauthn.get}" "$chal" "${ORIG:-$ORIGINE}" "${CROSS:-false}" "${EXTRA:-}" "${BOURRE:-0}" "" >"$d/cdj"
  printf '%s' "${RP:-valider.dashu.dev}" | openssl dgst -sha256 -binary >"$d/ad"
  printf "\\x${FLAGS:-05}\\x00\\x00\\x00\\x00" >>"$d/ad"
  [ -z "${AD_PLUS:-}" ] || printf 'x' >>"$d/ad"
  { cat "$d/ad" && openssl dgst -sha256 -binary "$d/cdj"; } >"$d/signe"
  openssl dgst -sha256 -sign "${CLE:-$T/cle.key}" -out "$d/sig" "$d/signe"
  [ -z "${SIG_PLUS:-}" ] || printf 'xxx' >>"$d/sig"
  if [ -n "${ABIME:-}" ]; then
    # Un octet de la signature changé (le dernier, dans s).
    local n
    n="$(wc -c <"$d/sig")"
    { head -c $((n - 1)) "$d/sig" && printf '\x01'; } >"$d/sig2"
    cmp -s "$d/sig" "$d/sig2" && { head -c $((n - 1)) "$d/sig" && printf '\x02'; } >"$d/sig2"
    mv "$d/sig2" "$d/sig"
  fi
  printf 'oui %s %s %s %s\n' "$(b64u <"$d/cdj")" "$(b64u <"$d/ad")" "$(b64u <"$d/sig")" "${ID_CRED:-$CRED}"
}

# rien_lance <cas> : aucune action, aucun creer.sh téléchargé.
rien_lance() {
  [ ! -s "$W/actions.log" ] || fail "$1 : une action est partie : $(cat "$W/actions.log")"
  ! grep -q creer.sh "$W/curl.log" 2>/dev/null || fail "$1 : creer.sh téléchargé"
}

# ====================================================================
# Sections
# ====================================================================

section_valideur_statique() {
  local s u lignes
  etape "Statique : syntaxe, bits d'exécution, unités, aucune donnée exécutée"
  for s in deploy/hote/dashu-valideur deploy/hote/installer.sh tests/deploy/valideur.sh; do
    [ -f "$s" ] || fail "$s manque"
    bash -n "$s" || fail "$s : erreur de syntaxe"
    [ "$(head -1 "$s")" = '#!/usr/bin/env bash' ] || fail "$s : première ligne"
    grep -q '^set -euo pipefail$' "$s" || fail "$s : pas de « set -euo pipefail »"
  done
  for u in deploy/hote/dashu-valideur.service deploy/hote/dashu-valideur.timer; do [ -f "$u" ] || fail "$u manque"; done
  if git rev-parse --git-dir >/dev/null 2>&1 && git ls-files --error-unmatch deploy/hote/dashu-valideur >/dev/null 2>&1; then
    for s in deploy/hote/dashu-valideur deploy/hote/installer.sh tests/deploy/valideur.sh; do
      [ "$(git ls-files -s "$s" | cut -c1-6)" = 100755 ] || fail "$s n'est pas exécutable dans git"
    done
    for u in deploy/hote/dashu-valideur.service deploy/hote/dashu-valideur.timer; do
      [ "$(git ls-files -s "$u" | cut -c1-6)" = 100644 ] || fail "$u ne doit pas être exécutable"
    done
  fi
  grep -qxF 'ExecStart=/usr/local/sbin/dashu-valideur passe' deploy/hote/dashu-valideur.service || fail "service : ExecStart"
  grep -qxF 'Type=oneshot' deploy/hote/dashu-valideur.service || fail "service : Type=oneshot"
  grep -qxF 'OnUnitActiveSec=30s' deploy/hote/dashu-valideur.timer || fail "timer : 30 s"
  grep -qxF 'WantedBy=timers.target' deploy/hote/dashu-valideur.timer || fail "timer : WantedBy"
  # Rien n'est évalué : ni eval, ni source, ni sh -c / bash -c (le seul bash
  # lancé est creer.sh, rangé dans un fichier).
  lignes="$(grep -nE '(^|[^a-z_])(eval|source)([^a-z_]|$)|(sh|bash) -c|\| *(ba)?sh( |$)' deploy/hote/dashu-valideur | grep -vE '^[0-9]+:\s*#' || true)"
  [ -z "$lignes" ] || fail "dashu-valideur évalue quelque chose : $lignes"
  [ "$(grep -c 'bash "\$f"' deploy/hote/dashu-valideur)" = 1 ] || fail "un seul bash lancé : creer.sh rangé dans un fichier"
  # L'agent ne touche jamais deploy/hote/ ni lui-même.
  lignes="$(grep -nE 'deploy/hote|/usr/local/sbin/dashu-valideur|systemd/system' deploy/hote/dashu-valideur | grep -vE '^[0-9]+:\s*#' || true)"
  [ -z "$lignes" ] || fail "dashu-valideur se toucherait lui-même : $lignes"
  # Les commandes du tableau du SPEC, telles quelles, et rien d'autre.
  grep -qF -- '-- /usr/local/sbin/memoire-update --commit "$S"' deploy/hote/dashu-valideur || fail "commande memoire"
  grep -qF -- '-- /usr/local/sbin/dashu-update --commit "$S"' deploy/hote/dashu-valideur || fail "commande dashu"
  grep -qF -- '"$BRUT/$DEPOT/$S/deploy/atelier/creer.sh"' deploy/hote/dashu-valideur || fail "adresse de creer.sh"
  grep -qF -- 'bash "$f" --commit "$S" --sans-terminal' deploy/hote/dashu-valideur || fail "commande atelier"
  ok "syntaxe, bits, unités, rien d'évalué, l'agent ne se met pas à jour"
  if command -v shellcheck >/dev/null 2>&1; then
    shellcheck -s bash deploy/hote/dashu-valideur deploy/hote/installer.sh || fail "shellcheck"
    ok "shellcheck"
  elif [ -n "${CI:-}" ]; then
    fail "shellcheck manque en CI"
  else
    echo "  (shellcheck absent : ignoré)"
  fi
}

section_valideur_assertion_valide() {
  local id f
  etape "valideur-assertion-valide : un Oui valable lance les trois actions dans l'ordre"
  preparer valide
  nouvelle_demande
  id="$ID"
  jq -e '.actions == ["memoire","dashu","atelier"]' "$W/etat/demande.json" >/dev/null || fail "actions de la demande"
  signer "$W/etat/demande.json" >"$W/dashu/lire"
  : >"$W/curl.log"
  passe
  printf '%s\n' "pct exec 102 -- /usr/local/sbin/memoire-update --commit $S1" \
    "pct exec 101 -- /usr/local/sbin/dashu-update --commit $S1" \
    "creer.sh --commit $S1 --sans-terminal" | diff - "$W/actions.log" >/dev/null ||
    fail "actions : $(cat "$W/actions.log")"
  [ "$(cat "$W/curl.log")" = "https://raw.githubusercontent.com/moreauremi/dashu/$S1/deploy/atelier/creer.sh" ] ||
    fail "creer.sh : adresse : $(cat "$W/curl.log")"
  [ "$(cat "$W/etat/dernier")" = "$S1" ] || fail "dernier n'est pas S"
  [ -f "$W/dashu/resultat-faite" ] && [ "$(cat "$W/dashu/resultat-id")" = "$id" ] || fail "résultat « faite » non déposé"
  [ ! -f "$W/etat/demande.json" ] || fail "la demande reste active"
  grep -qxF "$id" "$W/etat/consommees" || fail "id non consommé"
  contient "$SORTIE" "Oui accepté" "journal"
  contient "$SORTIE" "action atelier : code 0" "journal"
  for f in "$W/etat/"*; do
    [ "$(stat -c %a "$f")" = 600 ] || fail "$f : droits $(stat -c %a "$f") (0600 attendus)"
  done
  ok "memoire-update, dashu-update, creer.sh --sans-terminal, avec --commit S ; dernier = S ; fichiers 0600"

  etape "valideur-refus (rejeu) : la même réponse, demande consommée, rien ne repart"
  : >"$W/actions.log"
  : >"$W/curl.log"
  passe
  rien_lance "rejeu sans demande"
  # Même la copie remise en place (passage coupé, sauvegarde) : consommée.
  cp "$W/dashu/depot-$id" "$W/etat/demande.json"
  rm -f "$W/dashu/resultat-refusee"
  passe
  rien_lance "rejeu"
  contient "$SORTIE" "déjà consommée (rejeu)" "rejeu"
  [ -f "$W/dashu/resultat-refusee" ] || fail "rejeu : refus non déposé"
  ok "rejeu refusé"
}

# refus <cas> <raison attendue> : une demande neuve, la réponse préparée par
# l'appelant dans $W/dashu/lire (après REP=…), un passage, aucune action.
refus() {
  local cas="$1" raison="$2"
  : >"$W/actions.log"
  : >"$W/curl.log"
  rm -f "$W/dashu/resultat-"*
  passe
  rien_lance "$cas"
  contient "$SORTIE" "Oui refusé : $raison" "$cas"
  contient "$(cat "$W/dashu/resultat-refusee" 2>/dev/null)" "refusée : $raison" "$cas (résultat dans dashu)"
  [ ! -f "$W/etat/demande.json" ] || fail "$cas : la demande reste active après un refus"
  [ "$(cat "$W/etat/dernier")" = "$DEPUIS" ] || fail "$cas : dernier a bougé"
  ok "$cas"
}

# un_refus <cas> <raison> <variables pour signer…> : une demande neuve, une
# réponse signée avec ces réglages.
un_refus() {
  local cas="$1" raison="$2"
  shift 2
  preparer "refus"
  nouvelle_demande
  (export "$@" && signer "$W/etat/demande.json") >"$W/dashu/lire"
  refus "$cas" "$raison"
}

section_valideur_refus() {
  etape "valideur-refus : chaque contrôle refuse, sans aucune commande lancée"
  un_refus "origine https://app.dashu.dev" "origine autre" ORIG=https://app.dashu.dev
  un_refus "origine https://dashu.dev" "origine autre" ORIG=https://dashu.dev
  un_refus "origine voisine (sans https)" "origine autre" ORIG=http://valider.dashu.dev
  un_refus "crossOrigin vrai" "crossOrigin vrai" CROSS=true
  un_refus "topOrigin présent" "topOrigin présent" EXTRA=',"topOrigin":"https://evil.example"'
  un_refus "type webauthn.create" "type autre que webauthn.get" TYPE=webauthn.create
  un_refus "challenge d'une autre demande" "challenge d'une autre demande" CHAL=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA
  un_refus "empreinte du site autre" "empreinte du site autre" RP=app.dashu.dev
  un_refus "UP baissé" "drapeau UP baissé" FLAGS=04
  un_refus "UV baissé" "drapeau UV baissé" FLAGS=01
  un_refus "ED levé" "drapeau ED levé" FLAGS=85
  un_refus "signature modifiée d'un octet" "signature invalide" ABIME=1
  un_refus "signature d'une autre clé" "signature invalide" CLE="$T/autre.key"
  un_refus "autre identifiant de passkey" "autre passkey" ID_CRED=YXV0cmU
  un_refus "clientDataJSON de plus d'1 Kio" "clientDataJSON : " BOURRE=1000
  un_refus "authenticatorData de 38 octets" "authenticatorData : 38 octets" AD_PLUS=1
  un_refus "signature de 73 octets" "signature : " SIG_PLUS=1

  # base64url invalide : longueur impossible, caractère non canonique.
  preparer refus
  nouvelle_demande
  signer "$W/etat/demande.json" | awk '{print $1, $2, $3 "AAA", $4, $5}' >"$W/dashu/lire"
  refus "base64url invalide (longueur)" "authenticatorData : base64url invalide"
  preparer refus
  nouvelle_demande
  # « AAB » : le dernier caractère laisse des bits non nuls (non canonique).
  signer "$W/etat/demande.json" | awk '{print $1, $2, $3, $4, "AAB"}' >"$W/dashu/lire"
  refus "base64url non canonique" "identifiant : base64url invalide"

  # Demande expirée : close, rien n'est lu ni lancé.
  preparer refus
  nouvelle_demande
  signer "$W/etat/demande.json" >"$W/dashu/lire"
  avancer 43200
  : >"$W/actions.log"
  rm -f "$W/dashu/lectures"
  passe
  rien_lance "demande expirée"
  [ ! -f "$W/dashu/lectures" ] || fail "demande expirée : la réponse a été lue"
  grep -qxF "$ID" "$W/dashu/annulees" || fail "demande expirée : non annulée dans dashu"
  [ ! -f "$W/etat/demande.json" ] || fail "demande expirée : encore active"
  contient "$SORTIE" "expirée" "demande expirée"
  ok "demande expirée"

  # Clé oubliée : plus aucun Oui.
  preparer refus
  nouvelle_demande
  signer "$W/etat/demande.json" >"$W/dashu/lire"
  agent oublier
  [ ! -f "$W/etat/cle.pem" ] && [ ! -f "$W/etat/identifiant" ] || fail "oublier : la clé reste"
  refus "Oui après oublier" "aucune clé enregistrée"
}

section_valideur_sortie_piegee() {
  local rep
  etape "valideur-sortie-piegee : une réponse de dashu piégée est ignorée, rien n'est exécuté"
  preparer piege
  nouvelle_demande
  for rep in 'attente; touch PIEGE' 'oui $(touch PIEGE) a b c' "oui a b c d; touch PIEGE" $'attente\ntouch PIEGE' \
    $'oui AAAA AAAA AAAA AAAA\noui AAAA AAAA AAAA AAAA' 'oui `touch PIEGE` a b c' 'non ' ' oui a b c d' 'OUI a b c d' \
    'oui a b c' 'oui a b c d e' 'cle a b c'; do
    printf '%s\n' "${rep//PIEGE/$W/piege}" >"$W/dashu/lire"
    : >"$W/actions.log"
    passe
    rien_lance "réponse piégée « $rep »"
    [ ! -e "$W/piege" ] || fail "réponse piégée « $rep » : exécutée"
    contient "$SORTIE" "réponse de dashu ignorée" "réponse piégée « $rep »"
    [ -f "$W/etat/demande.json" ] || fail "réponse piégée « $rep » : la demande a été close"
    [ ! -f "$W/dashu/resultat-refusee" ] || fail "réponse piégée « $rep » : prise pour un Oui"
  done
  head -c 20480 /dev/zero | tr '\0' A | sed 's/^/oui /' >"$W/dashu/lire"
  passe
  rien_lance "réponse de 20 Kio"
  contient "$SORTIE" "plus de 16384 octets" "réponse de 20 Kio"
  ok "\$(…), ;, \`…\`, retour à la ligne, 20 Kio, formes voisines : ignorés et notés"
  # Une réponse vide (dashu arrêté, ligne close) : ignorée, la demande reste.
  : >"$W/dashu/lire"
  passe
  contient "$SORTIE" "réponse de dashu ignorée (forme inconnue, 0 octets)" "réponse vide"
  ok "réponse vide ignorée"
  # Un Non : la demande est close, rien n'est lancé.
  echo non >"$W/dashu/lire"
  passe
  rien_lance "Non"
  [ ! -f "$W/etat/demande.json" ] || fail "Non : la demande reste active"
  contient "$SORTIE" "Non de Rémi" "Non"
  ok "Non : close, rien lancé"
}

section_valideur_souhait() {
  local s
  etape "valideur-souhait : seule une date de 10 chiffres, nouvelle, de moins de 2 h, compte"
  preparer souhait
  github "$S1" in_progress null
  # Pas encore de souhait (fichier absent, head sort en 1) : rien, silence.
  echo 1 >"$W/atelier/code"
  passe
  [ -z "$SORTIE" ] || fail "pas de souhait : rien attendu au journal, reçu : $SORTIE"
  # Atelier arrêté (pct sort en 255) ou délai dépassé (124) : noté.
  for c in 255 124; do
    echo "$c" >"$W/atelier/code"
    passe
    contient "$SORTIE" "l'atelier ne répond pas (code $c)" "atelier muet ($c)"
  done
  rm "$W/atelier/code"
  for s in "1765540700; touch PIEGE" '$(touch PIEGE)' $'1765540700\n1765540701' "17655407001" "176554070" \
    "0765540700" "abcdefghij" " 1765540700" "$(head -c 200 /dev/zero | tr '\0' 1)"; do
    printf '%s\n' "${s//PIEGE/$W/piege}" >"$W/atelier/souhait"
    passe
    contient "$SORTIE" "souhait ignoré : forme inconnue" "souhait piégé « ${s:0:40} »"
    [ ! -e "$W/piege" ] || fail "souhait piégé exécuté"
    [ ! -f "$W/etat/souhait" ] || fail "souhait piégé « ${s:0:40} » : noté comme lu"
  done
  [ ! -f "$W/curl.log" ] || fail "souhait piégé : GitHub lu"
  ok "pas de souhait : silence ; atelier muet, souhaits piégés, trop longs, mal formés : ignorés et notés, GitHub jamais lu"
  souhait $((NOW - 7200))
  passe
  contient "$SORTIE" "souhait ignoré : plus de 2 heures" "souhait ancien"
  [ ! -f "$W/curl.log" ] || fail "souhait ancien : GitHub lu"
  souhait $((NOW + 60))
  passe
  contient "$SORTIE" "date dans le futur" "souhait futur"
  souhait $((NOW - 60))
  passe
  contient "$SORTIE" "souhait nouveau : $((NOW - 60))" "souhait valable"
  [ "$(wc -l <"$W/curl.log")" = 1 ] || fail "souhait valable : une lecture de GitHub attendue"
  avancer 30
  passe
  [ -z "$SORTIE" ] || fail "souhait déjà lu : rien attendu, reçu : $SORTIE"
  souhait $((NOW - 120))
  passe
  contient "$SORTIE" "plus ancien que le dernier lu" "souhait plus ancien"
  ok "ancien, futur, déjà lu, plus ancien : rien ; nouveau de moins de 2 h : pris en compte"
  # Un souhait qui attend expire sans demande, même si la CI devient verte.
  souhait $((NOW - 60))
  echo $((NOW + 7200)) >"$W/maintenant"
  github_vert "$S1"
  passe
  contient "$SORTIE" "expiré sans demande" "souhait expiré"
  avancer 600
  passe
  [ ! -f "$W/etat/demande.json" ] || fail "souhait expiré : une demande est née"
  ok "souhait expiré : une ligne au journal, jamais de demande"
}

# pas_de_demande <cas> : le passage ne crée rien et le souhait attend encore.
pas_de_demande() {
  [ ! -f "$W/etat/demande.json" ] || fail "$1 : une demande est née"
  [ ! -f "$W/dashu/actif" ] || fail "$1 : déposée dans dashu"
  contient "$SORTIE" "souhait en attente" "$1"
  ok "$1 : rien, le souhait attend"
}

section_valideur_demande() {
  local i s
  etape "valideur-demande : une demande seulement avec un souhait et le sommet vert de v1, qui descend de dernier"
  preparer demande
  passe
  [ ! -f "$W/curl.log" ] && [ ! -f "$W/etat/demande.json" ] || fail "CI verte sans souhait : quelque chose s'est fait"
  ok "CI verte sans souhait : aucune requête, aucune demande"
  souhait $((NOW - 30))
  for c in "in_progress null:CI en cours" "completed failure:CI failure" "completed cancelled:CI cancelled" \
    "completed timed_out:CI timed_out"; do
    # shellcheck disable=SC2086 # deux mots voulus
    github "$S1" ${c%%:*}
    avancer 180
    passe
    contient "$SORTIE" "${c#*:}" "run « ${c%%:*} »"
    pas_de_demande "run « ${c%%:*} »"
  done
  github "$S1" completed success main
  avancer 180 && passe
  contient "$SORTIE" "aucun run lisible" "run d'une autre branche"
  pas_de_demande "run d'une autre branche"
  github_vert "$S1"
  jq '.workflow_runs[0].head_repository.full_name = "pirate/dashu"' "$W/gh/runs.json" >"$W/x" && mv "$W/x" "$W/gh/runs.json"
  avancer 180 && passe
  pas_de_demande "run d'un autre dépôt"
  github "$S1" completed success v1 "$S2"
  avancer 180 && passe
  contient "$SORTIE" "le sommet de v1 a bougé" "sommet qui a bougé"
  pas_de_demande "sommet qui a bougé"
  for c in diverged behind identical; do
    rm -f "$W/gh/compare.json"
    github "$S1" completed success v1 "$S1" "$c"
    avancer 180 && passe
    contient "$SORTIE" "ne descend pas de ${DEPUIS:0:7} ($c)" "comparaison $c"
    pas_de_demande "comparaison $c"
  done
  rm -f "$W/gh/compare.json"
  github "$DEPUIS" completed success
  avancer 180 && passe
  contient "$SORTIE" "rien de nouveau" "S = dernier"
  pas_de_demande "S = dernier"
  # Champs piégés venus de GitHub : jamais utilisés.
  github "$S1;touch $W/piege" completed success
  avancer 180 && passe
  pas_de_demande "head_sha piégé"
  github "\$(touch $W/piege)" completed success
  avancer 180 && passe
  pas_de_demande "head_sha \$(…)"
  github "$S1" "completed;touch" success
  avancer 180 && passe
  pas_de_demande "statut piégé"
  [ ! -e "$W/piege" ] || fail "champ piégé exécuté"

  github_vert "$S1"
  avancer 180 && passe
  [ -f "$W/etat/demande.json" ] || fail "conditions réunies : pas de demande : $SORTIE"
  contient "$SORTIE" "demande créée" "demande"
  jq -e --arg s "$S1" --arg d "$DEPUIS" '.v == 1 and .genre == "demande" and .commit == $s and .depuis == $d
    and .branche == "v1" and .depot == "moreauremi/dashu" and .run == 20412345678 and .titre == "Titre du commit"
    and .expire - .cree == 43200 and (.id | test("^[0-9a-f]{32}$"))
    and .lien == "https://github.com/moreauremi/dashu/compare/\($d)...\($s)"' "$W/etat/demande.json" >/dev/null ||
    fail "demande : champs : $(cat "$W/etat/demande.json")"
  [ "$(cat "$W/dashu/expire-$(jq -r .id "$W/etat/demande.json")")" = "$(jq -r .expire "$W/etat/demande.json")" ] ||
    fail "deposer : date d'expiration"
  [ "$(tail -c1 "$W/etat/demande.json" | od -An -c | tr -d ' ')" = "}" ] || fail "demande : octets après le JSON"
  ok "demande créée, champs du SPEC, octets déposés = copie de l'agent"
  # Le souhait est consommé ; une seule demande par S.
  avancer 600 && passe
  [ "$(wc -l <"$W/etat/demandees")" = 1 ] || fail "souhait consommé : seconde demande"
  souhait $(($(cat "$W/maintenant") - 10))
  avancer 180 && passe
  contient "$SORTIE" "déjà proposé" "même S"
  [ "$(wc -l <"$W/etat/demandees")" = 1 ] || fail "même S : seconde demande"
  ok "souhait consommé ; une seule demande par S"

  etape "valideur-demande : plafond de 10 demandes par 24 heures"
  preparer plafond
  for i in 1 2 3 4 5 6 7 8 9 10 11; do
    s="$(printf '%040x' "$((0xabc000 + i))")"
    nouvelle_demande_essai "$s"
    if [ "$i" -le 10 ]; then
      contient "$SORTIE" "demande créée" "demande n° $i"
    else
      contient "$SORTIE" "plafond de 10 demandes en 24 heures atteint" "onzième demande"
      [ "$(wc -l <"$W/etat/demandees")" = 10 ] || fail "onzième demande créée"
      [ "$(jq -r .commit "$W/etat/demande.json")" != "$s" ] || fail "onzième demande active"
    fi
  done
  # 24 heures plus tard, la place se libère.
  avancer 86400
  souhait $(($(cat "$W/maintenant") - 10))
  passe
  contient "$SORTIE" "demande créée" "après 24 heures"
  ok "dix demandes, la onzième attend ; 24 h plus tard, une de plus"
}
# nouvelle_demande_essai <S> : un souhait neuf, une CI verte sur S, un passage.
nouvelle_demande_essai() {
  avancer 700
  souhait $(($(cat "$W/maintenant") - 10))
  github_vert "$1"
  passe
}

# canal_essai <nom> : un monde neuf, le sommet de v1 = SD (vert), canal-v1
# fixé par l'appelant ensuite (canal …), un souhait, sans passage.
SD=5555555555555555555555555555555555555555
canal_essai() {
  preparer "$1"
  touch "$W/gh/canal.fixe"
  rm "$W/gh/canal.json"
  github_vert "$SD"
  souhait $((NOW - 30))
}

section_valideur_canal() {
  local u
  etape "valideur-canal : le commit proposé est celui de canal-v1, ancêtre du sommet vert de v1"
  # Le sommet SD est un commit de doc seule au-dessus de S1 = canal-v1.
  canal_essai canal-doc
  canal "$S1" ahead "$S1"
  touch "$W/gh/fichiers.json"
  jq -n --arg s "$S1" '{status: "ahead", total_commits: 1, commits: [{sha: $s, commit: {message: "Code"}}],
    files: [{filename: "deploy/lxc/dashu-update", status: "modified", additions: 1, deletions: 1}]}' >"$W/gh/compare.json"
  passe
  [ -f "$W/etat/demande.json" ] || fail "doc seule au-dessus de canal-v1 : pas de demande : $SORTIE"
  jq -e --arg b "$S1" --arg d "$DEPUIS" '.commit == $b and .depuis == $d and .titre == "Titre du commit"
    and .lien == "https://github.com/moreauremi/dashu/compare/\($d)...\($b)" and .actions == ["memoire", "dashu"]' \
    "$W/etat/demande.json" >/dev/null || fail "doc seule : demande : $(cat "$W/etat/demande.json")"
  printf '%s\n' "https://api.github.com/repos/moreauremi/dashu/actions/workflows/ci.yml/runs?branch=v1&event=push&per_page=1" \
    "https://api.github.com/repos/moreauremi/dashu/branches/v1" \
    "https://api.github.com/repos/moreauremi/dashu/compare/refs/tags/canal-v1...$SD" \
    "https://api.github.com/repos/moreauremi/dashu/compare/$DEPUIS...$S1" | diff - "$W/curl.log" >/dev/null ||
    fail "doc seule : requêtes : $(cat "$W/curl.log")"
  [ "$(awk '{print $2}' "$W/etat/demandees")" = "$S1" ] || fail "doc seule : demandees : $(cat "$W/etat/demandees")"
  ID="$(jq -r .id "$W/etat/demande.json")"
  signer "$W/etat/demande.json" >"$W/dashu/lire"
  passe
  printf '%s\n' "pct exec 102 -- /usr/local/sbin/memoire-update --commit $S1" \
    "pct exec 101 -- /usr/local/sbin/dashu-update --commit $S1" | diff - "$W/actions.log" >/dev/null ||
    fail "doc seule : actions : $(cat "$W/actions.log")"
  [ "$(cat "$W/etat/dernier")" = "$S1" ] || fail "doc seule : dernier"
  ok "sommet de doc seule au-dessus de canal-v1 : canal-v1 proposé (diff depuis...canal-v1), --commit canal-v1, dernier = canal-v1"

  # Ensuite, canal-v1 = dernier : rien à proposer, avec une seule requête par
  # passage (canal-v1 déjà lu pour ce sommet), jusqu'à l'expiration du souhait.
  avancer 300
  souhait $(($(cat "$W/maintenant") - 30))
  : >"$W/curl.log"
  passe
  contient "$SORTIE" "rien de nouveau depuis ${S1:0:7} (canal-v1 ; ${SD:0:7} sans nouveau binaire)" "canal-v1 = dernier"
  [ "$(wc -l <"$W/curl.log")" = 1 ] || fail "canal-v1 = dernier, déjà lu : une requête attendue : $(cat "$W/curl.log")"
  [ ! -f "$W/etat/demande.json" ] || fail "canal-v1 = dernier : demande"
  ok "canal-v1 = dernier, déjà lu pour ce sommet : rien, une requête"
  canal_essai canal-egal
  canal "$DEPUIS" ahead "$DEPUIS"
  passe
  contient "$SORTIE" "rien de nouveau depuis ${DEPUIS:0:7} (canal-v1 ; ${SD:0:7} sans nouveau binaire)" "canal-v1 = dernier"
  pas_de_demande "canal-v1 = dernier"
  [ "$(wc -l <"$W/curl.log")" = 3 ] || fail "canal-v1 = dernier : trois requêtes attendues : $(cat "$W/curl.log")"
  for u in 1 2 3; do avancer 180 && passe; done
  [ "$(wc -l <"$W/curl.log")" = 6 ] || fail "canal-v1 = dernier : une requête par passage ensuite : $(cat "$W/curl.log")"
  pas_de_demande "canal-v1 = dernier, passages suivants"
  # Un fichier canal abîmé n'est pas cru : tout est relu.
  printf 'x%s\n' "$SD $DEPUIS" >"$W/etat/canal"
  avancer 180 && passe
  [ "$(wc -l <"$W/curl.log")" = 9 ] || fail "fichier canal abîmé : trois requêtes attendues"
  pas_de_demande "fichier canal abîmé"
  avancer 7200 && passe
  contient "$SORTIE" "expiré sans demande" "canal-v1 = dernier : expiration"
  [ ! -f "$W/etat/demande.json" ] || fail "canal-v1 = dernier : demande après expiration"
  ok "canal-v1 = dernier : rien, une requête par passage, fichier abîmé relu, puis le souhait expire"

  # canal-v1 absent (404) ou réponse malformée : rien, journal clair.
  canal_essai canal-absent
  passe
  contient "$SORTIE" "canal-v1 introuvable" "canal-v1 absent"
  pas_de_demande "canal-v1 absent"
  for u in "{}" "pas du json" '{"status":"ahead","base_commit":{"sha":"ABCDEF0123456789ABCDEF0123456789ABCDEF01"},"merge_base_commit":{"sha":"ABCDEF0123456789ABCDEF0123456789ABCDEF01"}}' \
    '{"status":"ahead","base_commit":{"sha":"'"${S1:1}"'"},"merge_base_commit":{"sha":"'"${S1:1}"'"}}' \
    '{"status":"ahead","base_commit":{"sha":"'"$S1"';touch '"$W"'/piege"},"merge_base_commit":{"sha":"'"$S1"'"}}' \
    '{"status":"ahead","base_commit":{"sha":"$(touch '"$W"'/piege)"},"merge_base_commit":{"sha":"'"$S1"'"}}' \
    '{"status":"ahead","base_commit":"'"$S1"'","merge_base_commit":{"sha":"'"$S1"'"}}' \
    '{"status":"ahead","base_commit":{"sha":["'"$S1"'"]},"merge_base_commit":{"sha":"'"$S1"'"}}' \
    '{"status":"ahead behind","base_commit":{"sha":"'"$S1"'"},"merge_base_commit":{"sha":"'"$S1"'"}}'; do
    canal_essai canal-malforme
    printf '%s' "$u" >"$W/gh/canal.json"
    passe
    contient "$SORTIE" "canal-v1 illisible" "canal-v1 malformé « ${u:0:60} »"
    pas_de_demande "canal-v1 malformé « ${u:0:60} »"
    [ ! -e "$W/etat/canal" ] || fail "canal-v1 malformé : noté"
  done
  [ ! -e "$W/piege" ] || fail "canal-v1 piégé exécuté"
  ok "canal-v1 malformé (vide, non JSON, majuscules, 39 caractères, ;, \$(…), mauvais types, espace) : rien"

  # canal-v1 qui n'est pas un ancêtre du sommet ; ou qui ne descend pas de dernier.
  for u in "behind:$SD" "diverged:$DEPUIS" "ahead:$DEPUIS" "identical:$DEPUIS" "inconnu:$S1"; do
    canal_essai canal-ancetre
    canal "$S1" "${u%%:*}" "${u#*:}"
    passe
    contient "$SORTIE" "canal-v1 (${S1:0:7}) n'est pas un ancêtre de ${SD:0:7} (${u%%:*})" "canal-v1 ${u%%:*}"
    pas_de_demande "canal-v1 ${u%%:*}, base commune $(cut -c1-7 <<<"${u#*:}")"
  done
  canal_essai canal-arriere
  canal "$S2" ahead "$S2"
  jq -n '{status: "behind", total_commits: 0, commits: [], files: []}' >"$W/gh/compare.json"
  touch "$W/gh/fichiers.json"
  passe
  contient "$SORTIE" "${S2:0:7} ne descend pas de ${DEPUIS:0:7} (behind)" "canal-v1 derrière dernier"
  pas_de_demande "canal-v1 derrière dernier"
  ok "canal-v1 derrière ou à côté du sommet, base commune incohérente, ou derrière dernier : rien"

  # Étiquette annotée : GitHub déréférence dans la comparaison (base_commit
  # est le commit, jamais l'objet tag) ; l'agent ne lit que base_commit.
  canal_essai canal-annotee
  jq -n --arg b "$S1" --arg t "$(printf '%040x' 0x7a9)" '{status: "ahead",
    url: "https://api.github.com/repos/moreauremi/dashu/compare/refs/tags/canal-v1...x",
    object: {sha: $t, type: "tag"}, sha: $t,
    base_commit: {sha: $b, commit: {message: "Titre du commit"}}, merge_base_commit: {sha: $b}}' >"$W/gh/canal.json"
  passe
  [ "$(jq -r .commit "$W/etat/demande.json" 2>/dev/null)" = "$S1" ] || fail "étiquette annotée : $SORTIE"
  ok "étiquette annotée : le commit (base_commit), jamais l'objet tag"
}

section_valideur_resume() {
  local d
  etape "valideur-resume : fichiers de deploy/ seulement, portées, texte nettoyé, 20 commits"
  preparer resume
  touch "$W/gh/fichiers.json"
  jq -n --arg s "$S1" '{status: "ahead", total_commits: 25,
    commits: ([range(25) | {sha: ("5" * 39 + (. % 10 | tostring)), commit: {message: "Commit \(.)\nsuite"}}]
      + [{sha: $s, commit: {message: ("Dernier \u202etxt.exe\u200b titre\u0007 \u0085" + ("x" * 200))}}]),
    files: [
      {filename: "src/main.rs", status: "modified", additions: 1, deletions: 1},
      {filename: "deploy/atelier/creer.sh", status: "modified", additions: 12, deletions: 3},
      {filename: "deploy/atelier/hooks/x.sh", status: "added", additions: 5, deletions: 0},
      {filename: "deploy/lxc/dashu-update", status: "modified", additions: 2, deletions: 2},
      {filename: "deploy/memoire/memoire-update", status: "modified", additions: 1, deletions: 0},
      {filename: "deploy/valider/index.html", status: "added", additions: 9, deletions: 0},
      {filename: "deploy/lxc/pi\u202ege\u0000;$(x)\n.sh", status: "bizarre", additions: "12", deletions: -4},
      {filename: "ailleurs/x.sh", previous_filename: "deploy/memoire/memoire-admin", status: "renamed", additions: 0, deletions: 0}
    ]}' >"$W/gh/compare.json"
  nouvelle_demande
  d="$W/etat/demande.json"
  jq -e '[.deploy[].fichier] == ["deploy/atelier/creer.sh", "deploy/atelier/hooks/x.sh", "deploy/lxc/dashu-update",
      "deploy/memoire/memoire-update", "deploy/valider/index.html", "deploy/lxc/pige;$(x).sh", "ailleurs/x.sh"]' "$d" >/dev/null ||
    fail "fichiers : $(jq -c '[.deploy[].fichier]' "$d")"
  jq -e '[.deploy[].portee] == ["hote", "atelier", "dashu", "memoire", "autre", "dashu", "memoire"]' "$d" >/dev/null ||
    fail "portées : $(jq -c '[.deploy[].portee]' "$d")"
  jq -e '.deploy[5] == {fichier: "deploy/lxc/pige;$(x).sh", etat: "autre", plus: 0, moins: 0, portee: "dashu"}' "$d" >/dev/null ||
    fail "fichier piégé : $(jq -c '.deploy[5]' "$d")"
  jq -e '.deploy[0] == {fichier: "deploy/atelier/creer.sh", etat: "modified", plus: 12, moins: 3, portee: "hote"} and .deploy_total == 7' "$d" >/dev/null ||
    fail "creer.sh : $(jq -c '.deploy[0]' "$d")"
  jq -e '.commits | length == 20' "$d" >/dev/null || fail "20 commits au plus"
  jq -e '.commits_total == 25 and (.commits[-1].titre | startswith("Dernier txt.exe titre ") and length == 100)' "$d" >/dev/null ||
    fail "titre nettoyé et coupé : $(jq -c '.commits[-1]' "$d")"
  ! jq -e '[.. | strings] | any(test("[\\x{00}-\\x{1f}\\x{7f}-\\x{9f}\\x{200b}-\\x{200f}\\x{202a}-\\x{202e}\\x{2066}-\\x{2069}\\x{feff}]"))' "$d" >/dev/null ||
    fail "un caractère de contrôle ou invisible reste dans la demande"
  jq -e '.actions == ["memoire", "dashu", "atelier"]' "$d" >/dev/null || fail "actions avec deploy/atelier"
  ok "portées hote, atelier, dashu, memoire, autre ; contrôles et invisibles retirés ; 20 commits sur 25"

  # Sans deploy/atelier/ : pas d'atelier ; avec memoire-admin seul : atelier.
  preparer resume2
  touch "$W/gh/fichiers.json"
  jq -n '{status: "ahead", total_commits: 1, commits: [], files: [
    {filename: "deploy/lxc/dashu-update", status: "modified", additions: 1, deletions: 1},
    {filename: "deploy/memoire/memoire-update", status: "modified", additions: 1, deletions: 1}]}' >"$W/gh/compare.json"
  nouvelle_demande
  jq -e '.actions == ["memoire", "dashu"]' "$W/etat/demande.json" >/dev/null || fail "actions sans deploy/atelier"
  preparer resume3
  touch "$W/gh/fichiers.json"
  jq -n '{status: "ahead", total_commits: 1, commits: [], files: [
    {filename: "deploy/memoire/memoire-admin", status: "modified", additions: 1, deletions: 1}]}' >"$W/gh/compare.json"
  nouvelle_demande
  jq -e '.actions == ["memoire", "dashu", "atelier"]' "$W/etat/demande.json" >/dev/null || fail "actions avec memoire-admin"
  preparer resume4
  touch "$W/gh/fichiers.json"
  jq -n '{status: "ahead", total_commits: 1, commits: [], files: [{filename: "README.md", status: "modified"}]}' >"$W/gh/compare.json"
  nouvelle_demande
  jq -e '.actions == ["memoire", "dashu"] and .deploy == [] and .deploy_total == 0' "$W/etat/demande.json" >/dev/null ||
    fail "rien dans deploy/"
  ok "atelier seulement si deploy/atelier/ ou memoire-admin changent"

  # 60 fichiers sous deploy/ : 50 listés, 60 comptés ; 300 fichiers : pas de demande.
  preparer resume5
  touch "$W/gh/fichiers.json"
  jq -n '{status: "ahead", total_commits: 1, commits: [],
    files: [range(60) | {filename: "deploy/lxc/f\(.)", status: "added", additions: 1, deletions: 0}]}' >"$W/gh/compare.json"
  nouvelle_demande
  jq -e '(.deploy | length) == 50 and .deploy_total == 60' "$W/etat/demande.json" >/dev/null || fail "50 fichiers au plus"
  preparer resume6
  touch "$W/gh/fichiers.json"
  jq -n '{status: "ahead", total_commits: 1, commits: [],
    files: [range(300) | {filename: "src/f\(.)", status: "added"}]}' >"$W/gh/compare.json"
  avancer 300
  souhait $(($(cat "$W/maintenant") - 30))
  passe
  [ ! -f "$W/etat/demande.json" ] || fail "300 fichiers : demande créée"
  contient "$SORTIE" "300 fichiers changés ou plus" "300 fichiers"
  ok "50 fichiers listés sur 60 ; liste de GitHub coupée (300) : pas de demande"
}

section_valideur_execution() {
  etape "valideur-execution : un échec arrête la suite, dernier ne bouge pas"
  for cas in memoire dashu atelier telechargement; do
    preparer "exec-$cas"
    nouvelle_demande
    signer "$W/etat/demande.json" >"$W/dashu/lire"
    case "$cas" in
      telechargement) rm "$W/gh/creer.sh" ;;
      *) echo 3 >"$W/code-$cas" ;;
    esac
    passe
    case "$cas" in
      memoire) [ "$(wc -l <"$W/actions.log")" = 1 ] || fail "memoire en échec : la suite est partie" ;;
      dashu)
        [ "$(wc -l <"$W/actions.log")" = 2 ] || fail "dashu en échec : actions"
        ! grep -q creer.sh "$W/actions.log" || fail "dashu en échec : la suite est partie"
        ;;
      *) [ "$(wc -l <"$W/actions.log")" = "$([ "$cas" = atelier ] && echo 3 || echo 2)" ] || fail "$cas : actions" ;;
    esac
    [ "$(cat "$W/etat/dernier")" = "$DEPUIS" ] || fail "$cas en échec : dernier a bougé"
    [ -f "$W/dashu/resultat-echouee" ] || fail "$cas en échec : résultat non déposé"
    [ ! -f "$W/dashu/resultat-faite" ] || fail "$cas en échec : « faite »"
    [ "$cas" = telechargement ] || contient "$(cat "$W/dashu/resultat-echouee")" "$cas a échoué (code 3)" "$cas en échec"
    ok "échec à $cas : la suite n'est pas lancée, dernier inchangé, « échouée » déposée"
  done
  # Sans deploy/atelier/ : deux actions, puis dernier = S.
  preparer exec-deux
  touch "$W/gh/fichiers.json"
  jq -n '{status: "ahead", total_commits: 1, commits: [], files: []}' >"$W/gh/compare.json"
  nouvelle_demande
  signer "$W/etat/demande.json" >"$W/dashu/lire"
  passe
  [ "$(wc -l <"$W/actions.log")" = 2 ] || fail "deux actions attendues : $(cat "$W/actions.log")"
  ! grep -q creer.sh "$W/curl.log" 2>/dev/null || fail "deux actions : creer.sh téléchargé"
  [ "$(cat "$W/etat/dernier")" = "$S1" ] || fail "deux actions : dernier"
  ok "sans deploy/atelier/ : memoire et dashu seulement, dernier = S"
}

section_valideur_une_seule_demande() {
  local ancien ancienne_rep
  etape "valideur-une-seule-demande : une nouvelle demande annule l'ancienne ; un Oui pour l'ancienne est refusé"
  preparer une-seule
  nouvelle_demande "$S1"
  ancien="$ID"
  ancienne_rep="$(signer "$W/etat/demande.json")"
  echo attente >"$W/dashu/lire"
  rm -f "$W/gh/compare.json"
  nouvelle_demande "$S2"
  [ "$ID" != "$ancien" ] || fail "même id"
  grep -qxF "$ancien" "$W/dashu/annulees" || fail "l'ancienne n'est pas annulée dans dashu"
  contient "$SORTIE" "demande $ancien annulée par $ID" "journal"
  [ "$(jq -r .commit "$W/etat/demande.json")" = "$S2" ] || fail "la demande active n'est pas la nouvelle"
  [ "$(awk '{print $2}' "$W/etat/demandees" | tr '\n' ' ')" = "$S1 $S2 " ] || fail "demandees : $(cat "$W/etat/demandees")"
  printf '%s\n' "$ancienne_rep" >"$W/dashu/lire"
  refus "Oui pour la demande annulée" "challenge d'une autre demande"
}

section_valideur_github_limite() {
  local n
  etape "valideur-github-limite : aucune lecture sans souhait ; une par 3 minutes ; quatre quand une demande naît"
  preparer github
  for n in 1 2 3 4 5; do avancer 200 && passe; done
  [ ! -f "$W/curl.log" ] || fail "sans souhait : GitHub lu"
  souhait $(($(cat "$W/maintenant") - 10))
  github "$S1" in_progress null
  passe
  [ "$(wc -l <"$W/curl.log")" = 1 ] || fail "souhait : une requête attendue"
  for n in 1 2 3 4 5; do avancer 30 && passe; done
  [ "$(wc -l <"$W/curl.log")" = 1 ] || fail "moins de 3 minutes : une seule requête attendue, $(wc -l <"$W/curl.log")"
  avancer 30 && passe
  [ "$(wc -l <"$W/curl.log")" = 2 ] || fail "après 3 minutes : une seconde requête attendue"
  github_vert "$S1"
  : >"$W/curl.log"
  avancer 180 && passe
  [ "$(wc -l <"$W/curl.log")" = 4 ] || fail "demande née : quatre requêtes attendues, $(cat "$W/curl.log")"
  : >"$W/curl.log"
  for n in 1 2 3 4 5 6 7 8; do avancer 200 && passe; done
  [ ! -s "$W/curl.log" ] || fail "souhait consommé : GitHub encore lu"
  ok "0 sans souhait, 1 par 3 minutes, 4 à la naissance, 0 ensuite"
}

section_valideur_verrou() {
  etape "verrou : un passage en cours, le second ne fait rien"
  preparer verrou
  souhait $((NOW - 10))
  flock "$W/etat/verrou" sh -c ": > '$W/etat/tenu'; sleep 3" &
  for _ in $(seq 1 100); do [ -e "$W/etat/tenu" ] && break; sleep 0.1; done # le verrou est pris quand « tenu » existe
  [ -e "$W/etat/tenu" ] || fail "verrou : jamais pris par le processus de fond"
  passe
  contient "$SORTIE" "déjà en cours" "verrou"
  [ ! -f "$W/pct.log" ] || fail "verrou : pct lancé"
  wait
  passe
  [ -f "$W/pct.log" ] || fail "après le verrou : rien lu"
  ok "flock : un seul passage à la fois"
  agent passe en-trop
  [ "$CODE" = 2 ] || fail "argument en trop : code 2 attendu"
  agent mettre-a-jour
  [ "$CODE" = 2 ] || fail "commande inconnue : code 2 attendu"
  ok "commandes inconnues et arguments en trop refusés (code 2)"
}

# lire.sh pour l'enregistrement : répond `cle …` à partir du dépôt.
ecrire_lire_cle() { # ecrire_lire_cle <spki> [type] [origine] [challenge forcé]
  cat >"$W/dashu/lire.sh" <<EOF
#!/usr/bin/env bash
set -euo pipefail
b64u() { base64 -w0 | tr -- '+/' '-_' | tr -d '='; }
ch="\$(jq -r .challenge "$W/dashu/depot-\$1")"
[ -z "${4:-}" ] || ch="${4:-}"
printf 'cle %s %s %s\n' "\$(printf '{"type":"%s","challenge":"%s","origin":"%s","crossOrigin":false}' "${2:-webauthn.create}" "\$ch" "${3:-$ORIGINE}" | b64u)" \
  "\$(b64u <"$1")" "$CRED"
EOF
  chmod +x "$W/dashu/lire.sh"
}

section_valideur_enregistrement() {
  local emp id c f mode raison
  etape "valideur-enregistrement : empreinte affichée, « oui » écrit la clé, « non » rien"
  preparer enregistrement
  rm "$W/etat/cle.pem" "$W/etat/identifiant"
  ecrire_lire_cle "$T/cle.spki"
  echo non >"$W/terminal"
  agent enregistrer
  [ "$CODE" = 1 ] || fail "« non » : code 1 attendu"
  [ ! -f "$W/etat/cle.pem" ] && [ ! -f "$W/etat/identifiant" ] || fail "« non » : une clé est écrite"
  emp="$(sha256sum "$T/cle.spki" | cut -c1-20 | sed -E 's/(....)/\1 /g; s/ $//')"
  contient "$SORTIE" "Empreinte de la clé reçue : $emp" "empreinte"
  id="$(cat "$W/dashu/actif")"
  jq -e --arg id "$id" '.v == 1 and .genre == "enregistrement" and .id == $id and (.challenge | test("^[A-Za-z0-9_-]{43}$"))' \
    "$W/dashu/depot-$id" >/dev/null || fail "enregistrement déposé : $(cat "$W/dashu/depot-$id")"
  [ "$(cat "$W/dashu/expire-$id")" = $((NOW + 600)) ] || fail "enregistrement : 10 minutes"
  grep -qxF "$id" "$W/dashu/annulees" || fail "« non » : l'enregistrement n'est pas annulé dans dashu"
  ok "empreinte $emp affichée ; « non » : rien d'écrit"
  echo oui >"$W/terminal"
  agent enregistrer
  [ "$CODE" = 0 ] || fail "« oui » : code $CODE : $SORTIE"
  cmp -s <(openssl pkey -pubin -in "$W/etat/cle.pem" -outform DER) "$T/cle.spki" || fail "« oui » : clé écrite"
  [ "$(cat "$W/etat/identifiant")" = "$CRED" ] || fail "« oui » : identifiant"
  [ "$(stat -c %a "$W/etat/cle.pem")" = 600 ] && [ "$(stat -c %a "$W/etat/identifiant")" = 600 ] || fail "droits de la clé"
  agent etat
  contient "$SORTIE" "clé : $emp" "etat"
  contient "$SORTIE" "dernier : $DEPUIS" "etat"
  ok "« oui » : clé et identifiant écrits (0600) ; etat montre l'empreinte"
  # Une nouvelle clé remplace l'ancienne.
  ecrire_lire_cle "$T/autre.spki"
  agent enregistrer
  [ "$CODE" = 0 ] || fail "nouvelle clé : code $CODE : $SORTIE"
  cmp -s <(openssl pkey -pubin -in "$W/etat/cle.pem" -outform DER) "$T/autre.spki" || fail "nouvelle clé : pas remplacée"
  ok "une nouvelle clé remplace l'ancienne"
  # Refus : clé qui n'est pas P-256, point hors courbe, type, challenge, origine.
  openssl ecparam -name secp256k1 -genkey -noout 2>/dev/null | openssl pkey -pubout -outform DER >"$T/k1.spki"
  [ "$(wc -c <"$T/k1.spki")" = 88 ] || fail "secp256k1 : SPKI de 88 octets attendue"
  { head -c 26 "$T/cle.spki" && printf '\x04' && head -c 64 /dev/zero; } >"$T/hors-courbe.spki"
  # Le même point, une autre courbe (dernier octet de l'OID changé).
  { head -c 22 "$T/cle.spki" && printf '\x08' && tail -c +24 "$T/cle.spki"; } >"$T/autre-courbe.spki"
  for c in "k1.spki::P-256" "hors-courbe.spki::point hors de la courbe" "autre-courbe.spki::P-256" \
    "cle.spki:webauthn.get:type autre que webauthn.create" "cle.spki:origine:origine autre" "cle.spki:challenge:challenge autre"; do
    IFS=: read -r f mode raison <<<"$c"
    case "$mode" in
      webauthn.get) ecrire_lire_cle "$T/$f" webauthn.get ;;
      origine) ecrire_lire_cle "$T/$f" webauthn.create https://app.dashu.dev ;;
      challenge) ecrire_lire_cle "$T/$f" webauthn.create "$ORIGINE" AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA ;;
      *) ecrire_lire_cle "$T/$f" ;;
    esac
    agent enregistrer
    [ "$CODE" = 1 ] || fail "enregistrement $f/$mode : refus attendu : $SORTIE"
    contient "$SORTIE" "$raison" "enregistrement $f/$mode"
    cmp -s <(openssl pkey -pubin -in "$W/etat/cle.pem" -outform DER) "$T/autre.spki" || fail "enregistrement $f/$mode : la clé a changé"
  done
  ok "secp256k1, autre courbe, point hors courbe, webauthn.get, autre origine, autre challenge : refusés, clé inchangée"
  # oublier, puis tout Oui est refusé (voir aussi valideur-refus).
  agent oublier
  [ ! -f "$W/etat/cle.pem" ] && [ ! -f "$W/etat/identifiant" ] || fail "oublier"
  agent etat
  contient "$SORTIE" "clé : aucune" "etat après oublier"
  ok "oublier efface la clé"
}

section_valideur_installation() {
  local I C=0123456789abcdef0123456789abcdef01234567 a f
  etape "valideur-installation : --commit de 40 caractères exigé, dernier = C, rien d'autre"
  I="$T/installation"
  mkdir -p "$I/bin" "$I/racine" "$I/brut/$C/deploy/hote"
  cp deploy/hote/dashu-valideur deploy/hote/dashu-valideur.service deploy/hote/dashu-valideur.timer "$I/brut/$C/deploy/hote/"
  printf '#!/usr/bin/env bash\necho 0\n' >"$I/bin/id"
  printf '#!/usr/bin/env bash\nexit 0\n' >"$I/bin/pct"
  printf '#!/usr/bin/env bash\necho "systemctl $*" >>"%s/appels.log"\n' "$I" >"$I/bin/systemctl"
  printf '#!/usr/bin/env bash\necho "apt-get $*" >>"%s/appels.log"\n' "$I" >"$I/bin/apt-get"
  cat >"$I/bin/curl" <<EOF
#!/usr/bin/env bash
out="" url=""
while [ \$# -gt 0 ]; do case "\$1" in -o) out="\$2" && shift ;; --max-time | --proto) shift ;; -*) ;; *) url="\$1" ;; esac; shift; done
echo "curl \$url" >>"$I/appels.log"
f="$I/brut/\${url#https://raw.githubusercontent.com/moreauremi/dashu/}"
[ -f "\$f" ] || exit 22
cp "\$f" "\$out"
EOF
  chmod +x "$I/bin/"*
  sed -e "s#^RACINE=.*#RACINE=$I/racine#" \
    -e "s#^export PATH=.*#export PATH=\"$I/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin\"#" \
    "$INSTALLER" >"$I/installer.sh"
  grep -q "^RACINE=$I/racine\$" "$I/installer.sh" || fail "copie de installer.sh"
  for a in "" "--commit" "--commit v1" "--commit ${C:0:39}" "--commit ${C}0" "--commit ${C^^}" "--comit $C" "$C"; do
    CODE=0
    # shellcheck disable=SC2086 # le découpage de $a en mots est voulu
    bash "$I/installer.sh" $a >"$I/sortie" 2>&1 </dev/null || CODE=$?
    [ "$CODE" = 2 ] || fail "installer.sh « $a » : code 2 attendu, reçu $CODE"
    [ ! -f "$I/appels.log" ] && [ -z "$(ls -A "$I/racine")" ] || fail "installer.sh « $a » : quelque chose a été fait"
  done
  ok "sans --commit de 40 caractères hexadécimaux minuscules : refus (code 2), rien de fait"
  CODE=0
  bash "$I/installer.sh" --commit "$C" >"$I/sortie" 2>&1 </dev/null || CODE=$?
  [ "$CODE" = 0 ] || fail "installer.sh --commit C : code $CODE : $(cat "$I/sortie")"
  [ "$(cat "$I/racine/var/lib/dashu-valideur/dernier")" = "$C" ] || fail "dernier ≠ C"
  [ "$(stat -c %a "$I/racine/var/lib/dashu-valideur")" = 700 ] || fail "dossier d'état : 0700"
  [ "$(stat -c %a "$I/racine/var/lib/dashu-valideur/dernier")" = 600 ] || fail "dernier : 0600"
  [ "$(stat -c %a "$I/racine/usr/local/sbin/dashu-valideur")" = 755 ] || fail "agent : 0755"
  cmp -s "$I/racine/usr/local/sbin/dashu-valideur" deploy/hote/dashu-valideur || fail "agent installé ≠ celui du commit"
  for f in dashu-valideur.service dashu-valideur.timer; do
    cmp -s "$I/racine/etc/systemd/system/$f" "deploy/hote/$f" || fail "$f installé"
  done
  for a in "curl https://raw.githubusercontent.com/moreauremi/dashu/$C/deploy/hote/dashu-valideur" \
    "systemctl daemon-reload" "systemctl enable --now dashu-valideur.timer"; do
    grep -qxF "$a" "$I/appels.log" || fail "installer.sh : « $a » manque"
  done
  if command -v jq >/dev/null; then ! grep -q apt-get "$I/appels.log" || fail "jq présent : apt-get lancé"; fi
  ok "agent, unités, dossier d'état 0700, dernier = C (0600), timer démarré, fichiers pris au commit C"
}

# portfolio_etat <main> <atelier> <avance> <total> [lignes « <empreinte> <titre> »…] :
# ce que rend `portfolio-publier lire` dans le faux conteneur portfolio.
portfolio_etat() {
  {
    printf 'main %s\natelier %s\navance %s\ntotal %s\n' "$1" "$2" "$3" "$4"
    shift 4
    [ $# -eq 0 ] || printf '%s\n' "$@"
  } >"$W/portfolio-lire"
}
souhait_portfolio() { printf '%s\n' "$(($(cat "$W/maintenant") - 10))" >"$W/atelier/souhait-portfolio"; }

section_valideur_portfolio() {
  local M=5555555555555555555555555555555555555555 P=6666666666666666666666666666666666666666
  local P0=7777777777777777777777777777777777777777 brut d
  etape "valideur-portfolio : souhait de publication, demande « portfolio », Oui → portfolio-publier publier"
  preparer portfolio
  # Rien à publier : pas de branche atelier, ou pas en avance sur main.
  for brut in "$M - non 0" "$M $M non 0" "$M $P non 0"; do
    # shellcheck disable=SC2086 # quatre mots voulus
    portfolio_etat $brut
    avancer 60
    souhait_portfolio
    passe
    contient "$SORTIE" "souhait-portfolio : rien à publier" "rien à publier ($brut)"
    [ ! -f "$W/etat/demande.json" ] || fail "rien à publier ($brut) : une demande est née"
  done
  # Sorties piégées ou abîmées du conteneur : ignorées, aucune demande, rien exécuté.
  for brut in "main $M; touch $W/piege\natelier $P\navance oui\ntotal 1\n$P x" \
    "main $M\natelier \$(touch $W/piege)\navance oui\ntotal 1\n$P x" \
    "main $M\natelier $P\navance oui\ntotal 1" \
    "main $M\natelier $P\navance oui\ntotal 1\n$P0 pas le sommet" \
    "main $M\natelier $P\navance oui\ntotal 2\n$P x\npas une empreinte"; do
    printf '%b\n' "$brut" >"$W/portfolio-lire"
    avancer 60
    souhait_portfolio
    passe
    [ ! -f "$W/etat/demande.json" ] || fail "sortie piégée : une demande est née : $brut"
    [ ! -e "$W/piege" ] || fail "sortie piégée exécutée"
    contient "$SORTIE" "souhait-portfolio : " "sortie piégée"
  done
  [ ! -f "$W/curl.log" ] || fail "portfolio : GitHub lu"
  rien_lance "portfolio, rien à publier"
  ok "rien à publier, sorties piégées ou abîmées : aucune demande, rien lancé, GitHub jamais lu"

  # Atelier en avance : la demande, écrite par l'agent, titres nettoyés.
  portfolio_etat "$M" "$P" oui 2 "$P Nouvelle page $(printf '\033[31m')rouge" "$P0 Premier"
  avancer 60
  souhait_portfolio
  passe
  d="$W/etat/demande.json"
  [ -f "$d" ] || fail "portfolio en avance : aucune demande : $SORTIE"
  jq -e --arg m "$M" --arg p "$P" '.genre == "demande" and .depot == "portfolio" and .branche == "main"
    and .commit == $p and .depuis == $m and .actions == ["portfolio"] and .run == 0 and .lien == ""
    and .deploy == [] and .deploy_total == 0 and .commits_total == 2 and (.commits | length) == 2
    and .commits[0].sha == "6666666" and .titre == "Nouvelle page [31mrouge"' "$d" >/dev/null ||
    fail "demande du portfolio : $(cat "$d")"
  ID="$(jq -r .id "$d")"
  cmp -s "$d" "$W/dashu/depot-$ID" || fail "portfolio : octets déposés ≠ copie de l'agent"
  [ "$(awk '{print $2}' "$W/etat/demandees")" = "$P" ] || fail "portfolio : demandees"
  ok "demande « portfolio : publier 6666666 » : dépôt portfolio, action seule, sans lien ni CI, titres nettoyés, comptée"

  # Le Oui : portfolio-publier publier <P>, rien d'autre ; dernier (dashu) ne bouge pas.
  signer "$d" >"$W/dashu/lire"
  passe
  [ "$(cat "$W/actions.log")" = "pct exec 104 -- /usr/local/sbin/portfolio-publier publier $P" ] ||
    fail "Oui du portfolio : actions : $(cat "$W/actions.log")"
  [ "$(cat "$W/etat/dernier")" = "$DEPUIS" ] || fail "Oui du portfolio : dernier a bougé"
  [ "$(cat "$W/dashu/resultat-faite")" = "portfolio : 6666666 publié." ] || fail "Oui du portfolio : résultat"
  # Le même commit, redemandé : déjà proposé.
  avancer 60
  souhait_portfolio
  passe
  contient "$SORTIE" "6666666 déjà proposé" "même commit"
  [ ! -f "$d" ] || fail "même commit : une demande est née"
  ok "Oui : portfolio-publier publier P seulement, dernier inchangé, « faite » ; le même commit n'est pas reproposé"

  # Échec de la publication : « échouée ».
  preparer portfolio-echec
  portfolio_etat "$M" "$P" oui 1 "$P Nouvelle page"
  souhait_portfolio
  passe
  echo 3 >"$W/code-portfolio"
  signer "$W/etat/demande.json" >"$W/dashu/lire"
  passe
  contient "$(cat "$W/dashu/resultat-echouee")" "portfolio a échoué (code 3)" "échec du portfolio"
  ok "échec de portfolio-publier : « échouée » déposée"

  # Une seule demande à la fois : celle de dashu n'est pas remplacée par la publication, ni l'inverse.
  preparer portfolio-dashu
  nouvelle_demande "$S1"
  portfolio_etat "$M" "$P" oui 1 "$P Nouvelle page"
  souhait_portfolio
  passe
  [ "$(jq -r '.actions | join(",")' "$W/etat/demande.json")" != portfolio ] || fail "la publication a remplacé la demande de dashu"
  [ ! -f "$W/etat/servi-portfolio" ] || fail "le souhait de publication n'attend plus"
  preparer portfolio-avant
  portfolio_etat "$M" "$P" oui 1 "$P Nouvelle page"
  souhait_portfolio
  passe
  rm -f "$W/curl.log"
  avancer 300
  souhait $(($(cat "$W/maintenant") - 30))
  passe
  [ "$(jq -r '.actions | join(",")' "$W/etat/demande.json")" = portfolio ] || fail "la demande de dashu a remplacé la publication"
  [ ! -f "$W/curl.log" ] || fail "publication active : GitHub lu"
  agent etat
  contient "$SORTIE" "demande active : $(jq -r .id "$W/etat/demande.json"), 6666666, portfolio" "etat"
  ok "une demande de dashu active : la publication attend ; une publication active : dashu attend"

  # Plafond partagé : 10 demandes en 24 heures, quelles qu'elles soient.
  preparer portfolio-plafond
  for d in 1 2 3 4 5 6 7 8 9 10; do printf '%s %s\n' "$((NOW - d))" "$S1" >>"$W/etat/demandees"; done
  portfolio_etat "$M" "$P" oui 1 "$P Nouvelle page"
  souhait_portfolio
  passe
  contient "$SORTIE" "souhait-portfolio : plafond de 10 demandes en 24 heures atteint" "plafond"
  [ ! -f "$W/etat/demande.json" ] || fail "plafond : une demande est née"
  ok "plafond de 10 demandes en 24 heures, partagé avec dashu"
}

# apercu_social <texte> [octets annoncés de l'image] [reprise] : l'aperçu du
# gardien, avec son image et sa photo de profil rangées sous l'empreinte,
# calculée ici comme le fait le gardien (empreinte_pub) ; dans E_SOC.
apercu_social() {
  local t="$W/atelier/texte-social" i="$W/atelier/image-social.jpg"
  printf '%s' "$1" >"$t"
  # Plus de 16 Kio une fois en base64 : la borne d'une demande sociale est la sienne.
  [ -f "$i" ] || { printf '\377\330\377\340' && head -c 20000 /dev/urandom && printf '\377\331'; } >"$i"
  E_SOC="$({ printf '%s  image.jpg\n' "$(sha256sum <"$i" | cut -c1-64)" && printf '%s  texte.txt\n' "$(sha256sum <"$t" | cut -c1-64)"; } | sha256sum | cut -c1-64)"
  mkdir -p "$W/atelier/social/$E_SOC"
  cp "$i" "$W/atelier/social/$E_SOC/image.jpg"
  printf '\377\330\377\340profil' >"$W/atelier/social/$E_SOC/profil.jpg"
  {
    printf 'empreinte %s\nimage %s\ntexte %s\ncompte dashu.app\nprofil %s\nreprise %s\n' "$E_SOC" "${2:-$(wc -c <"$i")}" \
      "$(wc -c <"$t")" "$(wc -c <"$W/atelier/social/$E_SOC/profil.jpg")" "${3:-0}"
    cat "$t"
  } >"$W/atelier/apercu"
}
souhait_social() { printf '%s\n' "$(($(cat "$W/maintenant") - 10))" >"$W/atelier/souhait-social"; }

section_valideur_social() {
  local E=abababababababababababababababababababababababababababababababab
  local T1 brut d t l E1
  T1="$(printf '\nNouveau menu d\342\200\231hiver !\n\n\t#dashu \360\237\221\250\342\200\215\360\237\215\263')"
  etape "valideur-social : souhait de publication, demande « social » avec le texte et l'image entiers (empreinte recalculée), Oui → le gardien publie l'empreinte par systemd-run"
  preparer social
  # Aucun aperçu (rien de préparé) : rien.
  souhait_social
  passe
  contient "$SORTIE" "souhait-social : aperçu illisible" "sans aperçu"
  [ ! -f "$W/etat/demande.json" ] || fail "sans aperçu : une demande est née"
  # Aperçus de forme piégée ou abîmée : ignorés, aucune demande, rien exécuté.
  for brut in "empreinte ${E:0:40}|10|abc|dashu.app" "empreinte $E; touch $W/piege|10|abc|dashu.app" "empreinte $E|0|abc|dashu.app" \
    "empreinte $E|10|abc|dashu.app|4" "empreinte $E|10|abc|dashu.app|99999" "empreinte $E|10|abc|dashu app" "empreinte $E|10|abc|\$(touch $W/piege)" \
    "empreinte $E|4000001|abc|dashu.app"; do
    IFS='|' read -r -a P <<<"$brut"
    printf '%s\nimage %s\ntexte %s\ncompte %s\nprofil 0\nreprise 0\n%s' "${P[0]}" "${P[1]}" "${P[4]:-$(printf '%s' "${P[2]}" | wc -c)}" "${P[3]}" "${P[2]}" >"$W/atelier/apercu"
    avancer 60
    souhait_social
    passe
    [ ! -f "$W/etat/demande.json" ] || fail "aperçu piégé : une demande est née : $brut"
    [ ! -e "$W/piege" ] || fail "aperçu piégé exécuté"
    grep -qE "souhait-social : (aperçu illisible|texte de l'aperçu coupé|image [0-9a-f]{12} illisible)" <<<"$SORTIE" || fail "aperçu piégé ($brut) : $SORTIE"
  done
  # Textes refusés par construire_social (le gardien les refuse déjà) : contrôle, sens inversé, usage privé.
  for t in "$(printf 'a\033[31mb')" "$(printf 'a\342\200\256b')" "$(printf 'a\356\200\200b')"; do
    apercu_social "$t"
    avancer 60
    souhait_social
    passe
    [ ! -f "$W/etat/demande.json" ] || fail "texte piégé : une demande est née"
    contient "$SORTIE" "demande impossible à construire" "texte piégé"
  done
  rien_lance "social, aperçus piégés"
  [ ! -f "$W/curl.log" ] || fail "social : GitHub lu"
  ok "sans aperçu, aperçus piégés ou abîmés (empreinte courte, injection, taille fausse, compte, image > 4 Mo, contrôle, sens inversé, usage privé) : aucune demande, rien lancé"

  # L'image modifiée après la préparation, absente, ou d'une autre taille : jamais de demande (pas de validation à l'aveugle).
  apercu_social "abc"
  printf 'x' >>"$W/atelier/social/$E_SOC/image.jpg"
  avancer 60
  souhait_social
  passe
  contient "$SORTIE" "image ${E_SOC:0:12} illisible ou d'une autre taille" "image agrandie"
  apercu_social "abc"
  printf '\377' | dd of="$W/atelier/social/$E_SOC/image.jpg" bs=1 seek=100 conv=notrunc status=none
  avancer 60
  souhait_social
  passe
  contient "$SORTIE" "ne donnent pas l'empreinte ${E_SOC:0:12}" "image modifiée, même taille"
  apercu_social "abc"
  rm "$W/atelier/social/$E_SOC/image.jpg"
  avancer 60
  souhait_social
  passe
  contient "$SORTIE" "image ${E_SOC:0:12} illisible" "image absente"
  [ ! -f "$W/etat/demande.json" ] || fail "image modifiée ou absente : une demande est née"
  rien_lance "social, image modifiée"
  ok "image modifiée après la préparation (taille ou contenu) ou absente : l'empreinte ne tient plus, aucune demande"

  # Un aperçu correct : la demande, écrite par l'agent, texte et image entiers.
  apercu_social "$T1"
  E1="$E_SOC"
  avancer 60
  souhait_social
  passe
  d="$W/etat/demande.json"
  [ -f "$d" ] || fail "aperçu correct : aucune demande : $SORTIE"
  jq -e --arg e "$E1" --arg t "$T1" --argjson n "$(wc -c <"$W/atelier/image-social.jpg")" '.genre == "demande" and .depot == "social" and .branche == "instagram-facebook"
    and .commit == $e and .depuis == "" and .actions == ["social"] and .run == 0 and .lien == ""
    and .deploy == [] and .deploy_total == 0 and .commits == [] and .commits_total == 0
    and .texte == $t and .image_octets == $n and .compte == "dashu.app" and .reprise == false
    and .titre == "Nouveau menu d\u2019hiver !"' "$d" >/dev/null ||
    fail "demande sociale : $(head -c 2000 "$d")"
  # L'image de la demande est, à l'octet près, celle du gardien : même empreinte.
  jq -j .image "$d" | base64 -d >"$W/image-demande.jpg"
  cmp -s "$W/image-demande.jpg" "$W/atelier/image-social.jpg" || fail "social : image de la demande ≠ image rangée"
  [ "$({ printf '%s  image.jpg\n' "$(sha256sum <"$W/image-demande.jpg" | cut -c1-64)" && printf '%s  texte.txt\n' "$(jq -j .texte "$d" | sha256sum | cut -c1-64)"; } | sha256sum | cut -c1-64)" = "$E1" ] ||
    fail "social : l'image et le texte de la demande ne donnent pas l'empreinte"
  [ "$(jq -j .profil "$d" | base64 -d | od -An -tx1 | tr -d ' \n' | cut -c1-6)" = ffd8ff ] || fail "social : photo de profil"
  [ "$(wc -c <"$d")" -gt 16384 ] || fail "social : la demande devait dépasser 16 Kio (image de 20 ko)"
  ID="$(jq -r .id "$d")"
  cmp -s "$d" "$W/dashu/depot-$ID" || fail "social : octets déposés ≠ copie de l'agent"
  [ "$(awk '{print $2}' "$W/etat/demandees")" = "$E1" ] || fail "social : demandees"
  agent etat
  contient "$SORTIE" "demande active : $ID, ${E1:0:7}, social" "etat"
  ok "demande « social : publier … » : texte et image entiers (même empreinte, > 16 Kio), compte et photo de profil, comptée"

  # Le Oui : le gardien, sous atelier-cles, par systemd-run avec les protections de son service.
  signer "$d" >"$W/dashu/lire"
  passe
  l="$(cat "$W/actions.log")"
  [[ "$l" == "pct exec 123 -- /usr/bin/systemd-run --pipe --wait --collect --quiet --uid=atelier-cles --gid=atelier-cles "*" /usr/local/lib/atelier/atelier-cles-serveur --social-publier $E1" ]] ||
    fail "Oui social : actions : $l"
  # Chaque protection d'atelier-cles@.service (hors identité, entrées et sorties, chemin du portfolio) est passée.
  while IFS= read -r t; do
    case "$t" in "" | "#"* | "["* | Description=* | RuntimeMaxSec=* | Type=* | User=* | Group=* | ExecStart=* | Standard*=* | ReadWritePaths=-*) continue ;; esac
    [[ " $l " == *" -p $t "* ]] || fail "Oui social : protection absente de systemd-run : $t"
  done <deploy/atelier/atelier-cles@.service
  [[ "$l" == *" -p RuntimeMaxSec=840 "* ]] || fail "Oui social : RuntimeMaxSec=840 (sous le délai de 900 s)"
  [ "$(cat "$W/etat/dernier")" = "$DEPUIS" ] || fail "Oui social : dernier a bougé"
  [ "$(cat "$W/dashu/resultat-faite")" = "social : ${E1:0:12} publié (Instagram et page Facebook)." ] || fail "Oui social : résultat"
  avancer 60
  souhait_social
  passe
  contient "$SORTIE" "souhait-social : ${E1:0:12} déjà proposé" "même empreinte"
  [ ! -f "$d" ] || fail "même empreinte : une demande est née"
  ok "Oui : systemd-run avec toutes les protections d'atelier-cles@.service, l'empreinte E seulement, dernier inchangé, « faite » ; la même empreinte n'est pas reproposée"

  # Reprise de la page Facebook seule (Instagram fait) : la même empreinte, une fois de plus, annoncée.
  apercu_social "$T1" "" "1 instagram a-verifier facebook inconnu"
  [ "$E_SOC" = "$E1" ] || fail "reprise : autre empreinte"
  avancer 60
  souhait_social
  passe
  jq -e '.reprise == {instagram: "a-verifier", facebook: "inconnu"}' "$d" >/dev/null || fail "reprise : demande : $SORTIE"
  rm -f "$d"
  avancer 60
  souhait_social
  passe
  contient "$SORTIE" "souhait-social : ${E1:0:12} déjà proposé" "reprise, deuxième fois"
  [ ! -f "$d" ] || fail "reprise : une troisième demande pour la même empreinte"
  ok "reprise (page Facebook seule) : une demande de plus pour la même empreinte, annoncée, et pas davantage"

  # Échec du gardien (fichier changé depuis la validation, Meta en panne…) : « échouée ».
  preparer social-echec
  apercu_social "abc"
  souhait_social
  passe
  echo 2 >"$W/code-social"
  signer "$W/etat/demande.json" >"$W/dashu/lire"
  passe
  contient "$(cat "$W/dashu/resultat-echouee")" "social a échoué (code 2)" "échec social"
  ok "refus ou échec du gardien : « échouée » déposée"

  # Une demande forgée : social avec un commit de 40, ou une mise à jour avec 64 : illisible, oubliée, rien lancé.
  preparer social-forge
  jq -nc --arg s "${E:0:40}" '{id: "0123456789abcdef0123456789abcdef", expire: 1999999999, commit: $s, actions: ["social"]}' >"$W/etat/demande.json"
  passe
  contient "$SORTIE" "demande.json illisible : oubliée" "social + 40"
  jq -nc --arg s "$E" '{id: "0123456789abcdef0123456789abcdef", expire: 1999999999, commit: $s, actions: ["dashu"]}' >"$W/etat/demande.json"
  passe
  contient "$SORTIE" "demande.json illisible : oubliée" "dashu + 64"
  rien_lance "demande forgée"
  ok "empreinte de 64 seulement pour social, commit de 40 seulement pour le reste"

  # Une seule demande à la fois.
  preparer social-dashu
  nouvelle_demande "$S1"
  apercu_social "abc"
  souhait_social
  passe
  [ "$(jq -r '.actions | join(",")' "$W/etat/demande.json")" = memoire,dashu,atelier ] || fail "la publication sociale a remplacé la demande de dashu"
  [ ! -f "$W/etat/servi-social" ] || fail "le souhait social n'attend plus"
  preparer social-avant
  apercu_social "abc"
  souhait_social
  passe
  avancer 300
  souhait $(($(cat "$W/maintenant") - 30))
  printf 'main 5555555555555555555555555555555555555555\natelier 6666666666666666666666666666666666666666\navance oui\ntotal 1\n6666666666666666666666666666666666666666 x\n' >"$W/portfolio-lire"
  souhait_portfolio
  rm -f "$W/curl.log"
  passe
  [ "$(jq -r '.actions | join(",")' "$W/etat/demande.json")" = social ] || fail "la publication sociale a été remplacée"
  [ ! -f "$W/curl.log" ] || fail "publication sociale active : GitHub lu"
  ok "une demande de dashu active : la publication sociale attend ; une publication sociale active : dashu et le portfolio attendent"

  # Plafond partagé.
  preparer social-plafond
  for d in 1 2 3 4 5 6 7 8 9 10; do printf '%s %s\n' "$((NOW - d))" "$S1" >>"$W/etat/demandees"; done
  apercu_social "abc"
  souhait_social
  passe
  contient "$SORTIE" "souhait-social : plafond de 10 demandes en 24 heures atteint" "plafond"
  [ ! -f "$W/etat/demande.json" ] || fail "plafond : une demande est née"
  ok "plafond de 10 demandes en 24 heures, partagé avec dashu et le portfolio"
}

for s in "${CHOIX[@]}"; do
  printf '%s\n' "${SECTIONS[@]}" | grep -qxF -- "$s" || fail "section inconnue : $s"
  "section_${s//-/_}"
done
printf '\nvalideur.sh : tout passe (%s)\n' "${CHOIX[*]}"
