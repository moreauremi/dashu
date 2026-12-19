#!/usr/bin/env bash
# Test de deploy/valider (la page de validation des mises à jour sur l'iPhone,
# SPEC « dashu — Validation des mises à jour sur l'iPhone », critères « Page
# publiée » et « Page et essais sur place »). Lancé par la CI (job `rust`) et
# à la main :
#
#   bash tests/deploy/valider.sh                 toutes les sections
#   bash tests/deploy/valider.sh --section <nom> une section
#
# La page (valider.js) tourne sous node contre un faux DOM, un faux fetch et de
# fausses passkeys (tests/deploy/valider-page.cjs). publier.sh tourne contre un
# faux clone de dashu et un faux clone de dashu-valider (dépôts git locaux),
# verifier.sh contre un faux curl qui sert deux dossiers. Aucun réseau.
#
# Prérequis : bash, git, node, openssl, sha256sum, coreutils.
set -euo pipefail

ICI="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ICI"
V=deploy/valider
SECTIONS=(valider-statique valider-page valider-publier valider-verifier valider-empreinte)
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

for o in git node openssl sha256sum; do
  command -v "$o" >/dev/null || fail "$o est nécessaire"
done

T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT

# L'empreinte de la page, comme la calculent publier.sh, verifier.sh et la page.
empreinte() {
  local h
  h="$(cat "$@" | sha256sum)"
  printf '%s %s %s %s' "${h:0:4}" "${h:4:4}" "${h:8:4}" "${h:12:4}"
}

# Les identités git d'un commit de test.
export GIT_AUTHOR_NAME=Test GIT_AUTHOR_EMAIL=test@exemple.org GIT_COMMITTER_NAME=Test GIT_COMMITTER_EMAIL=test@exemple.org

# ====================================================================
# valider-statique
# ====================================================================
section_valider_statique() {
  local f lignes csp
  etape "Statique : syntaxe, droits, CSP stricte, aucun innerHTML, aucune ressource externe"
  for f in "$V/publier.sh" "$V/verifier.sh" tests/deploy/valider.sh; do
    [ -f "$f" ] || fail "$f manque"
    bash -n "$f" || fail "$f : erreur de syntaxe"
    [ "$(head -1 "$f")" = '#!/usr/bin/env bash' ] || fail "$f : première ligne"
    grep -q '^set -euo pipefail$' "$f" || fail "$f : pas de « set -euo pipefail »"
  done
  node --check "$V/valider.js" || fail "valider.js : erreur de syntaxe"
  node --check tests/deploy/valider-page.cjs || fail "valider-page.cjs : erreur de syntaxe"
  if git rev-parse --git-dir >/dev/null 2>&1 && git ls-files --error-unmatch "$V/publier.sh" >/dev/null 2>&1; then
    for f in "$V/publier.sh" "$V/verifier.sh" tests/deploy/valider.sh; do
      [ "$(git ls-files -s "$f" | cut -c1-6)" = 100755 ] || fail "$f n'est pas exécutable dans git"
    done
    for f in "$V/index.html" "$V/valider.js" "$V/valider.css"; do
      [ "$(git ls-files -s "$f" | cut -c1-6)" = 100644 ] || fail "$f ne doit pas être exécutable"
    done
  fi
  # La CSP du SPEC, mot pour mot, dans la balise <meta>.
  csp="default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self' https://app.dashu.dev; img-src 'self' blob:; base-uri 'none'; form-action 'none'"
  grep -qF "<meta http-equiv=\"Content-Security-Policy\" content=\"$csp\">" "$V/index.html" || fail "index.html : CSP du SPEC"
  # Ni script ni style en ligne, ni gestionnaire d'événement, ni attribut style.
  if ! { [ "$(grep -c '<script' "$V/index.html")" = 1 ] && grep -qF '<script src="valider.js" defer></script>' "$V/index.html"; }; then fail "index.html : un seul script, externe"; fi
  ! grep -qiE '<style|[[:space:]]style=|[[:space:]]on[a-z]+=|javascript:|<iframe|<form|<img|<object|<embed' "$V/index.html" || fail "index.html : élément ou attribut interdit"
  # Ressources : seulement les deux fichiers de la page ; rien d'externe.
  lignes="$(grep -oE '(src|href)="[^"]*"' "$V/index.html" | sort -u | tr '\n' ' ')"
  [ "$lignes" = 'href="valider.css" src="valider.js" ' ] || fail "index.html : ressources inattendues : $lignes"
  ! grep -qE '@import|url\(|@font-face|https?://' "$V/valider.css" || fail "valider.css : ressource externe ou @import"
  # Oui et Non sont inactifs tant que la page n'a pas affiché l'encadré.
  grep -qE '<button id="oui"[^>]* disabled' "$V/index.html" || fail "index.html : Oui doit être désactivé au départ"
  grep -qE '<button id="non"[^>]* disabled' "$V/index.html" || fail "index.html : Non doit être désactivé au départ"
  grep -qE '<button id="creer"[^>]* disabled' "$V/index.html" || fail "index.html : Créer doit être désactivé au départ"
  grep -q '<html lang="fr">' "$V/index.html" || fail "index.html : lang=fr"
  grep -qF 'name="viewport"' "$V/index.html" || fail "index.html : viewport"
  # Le thème suit le système ; texte et boutons assez grands pour un doigt.
  grep -qF 'prefers-color-scheme: dark' "$V/valider.css" || fail "valider.css : thème sombre"
  if ! { grep -qE 'font: 17px' "$V/valider.css" && grep -qE 'min-height: 52px' "$V/valider.css"; }; then fail "valider.css : tailles tactiles"; fi
  # Rien qui interprète du texte comme du HTML ou du code.
  lignes="$(grep -nE 'innerHTML|outerHTML|insertAdjacent|document\.write|createContextualFragment|DOMParser|[^a-zA-Z.]eval\(|new Function|setTimeout\(["'\'']|importScripts|localStorage|sessionStorage|document\.cookie|XMLHttpRequest|\.src *=|\.href *=|location *=|location\.(assign|href)' "$V/valider.js" | grep -vE '^[0-9]+:\s*//' || true)"
  [ -z "$lignes" ] || fail "valider.js : appel interdit : $lignes"
  # Une seule image possible : celle des octets vérifiés, en mémoire (blob:), jamais une adresse.
  if [ "$(grep -c 'setAttribute("src"' "$V/valider.js")" != 1 ] ||
    ! grep -qF 'img.setAttribute("src", URL.createObjectURL(new Blob([octets], { type: "image/jpeg" })));' "$V/valider.js"; then
    fail "valider.js : une image ne vient que de URL.createObjectURL"
  fi
  # Les seules adresses : celle de dashu, le dépôt (lien), le domaine de la page.
  lignes="$(grep -oE 'https?://[A-Za-z0-9./_-]+' $V/valider.js | sort -u | tr '\n' ' ')"
  [ "$lignes" = 'https://app.dashu.dev https://github.com/ https://valider.dashu.dev ' ] || fail "valider.js : adresses inattendues : $lignes"
  if [ "$(grep -c 'location\.replace' "$V/valider.js")" != 1 ] || ! grep -qF 'location.replace(APP + "/")' "$V/valider.js"; then
    fail "valider.js : seule la redirection vers APP est permise"
  fi
  grep -qF 'credentials: "omit"' "$V/valider.js" || fail "valider.js : credentials omit"
  ! grep -q 'cookie' "$V/valider.js" || fail "valider.js : cookie"
  # Les constantes du SPEC.
  grep -qF 'const RPID = "valider.dashu.dev";' "$V/valider.js" || fail "valider.js : rpId"
  grep -qF 'const APP = "https://app.dashu.dev";' "$V/valider.js" || fail "valider.js : adresse de dashu"
  ok "syntaxe, droits, CSP du SPEC, un seul script externe, aucun innerHTML ni ressource externe, boutons inactifs au départ"
  if command -v shellcheck >/dev/null 2>&1; then
    shellcheck -s bash "$V/publier.sh" "$V/verifier.sh" tests/deploy/valider.sh || fail "shellcheck"
    ok "shellcheck"
  elif [ -n "${CI:-}" ]; then
    fail "shellcheck manque en CI"
  else
    echo "  (shellcheck absent : ignoré)"
  fi
}

# La clé de test et son empreinte, calculée comme l'agent de l'hôte : la
# fonction empreinte_spki est prise telle quelle dans deploy/hote/dashu-valideur.
cle_de_test() {
  [ -f "$T/cle.spki" ] && return 0
  openssl ecparam -name prime256v1 -genkey -noout -out "$T/cle.key" 2>/dev/null
  openssl pkey -in "$T/cle.key" -pubout -outform DER -out "$T/cle.spki"
  local ligne
  ligne="$(grep '^empreinte_spki()' deploy/hote/dashu-valideur)"
  [ -n "$ligne" ] || fail "empreinte_spki() introuvable dans deploy/hote/dashu-valideur"
  eval "$ligne"
  EMPREINTE_AGENT="$(empreinte_spki "$T/cle.spki")"
}

# ====================================================================
# valider-page : la vraie valider.js sous node
# ====================================================================
section_valider_page() {
  etape "Page : demande, Oui, Non, refus, enregistrement, empreinte, pied de page (node, faux DOM)"
  command -v node >/dev/null || fail "node est nécessaire"
  cle_de_test
  SPKI="$T/cle.spki" EMPREINTE_AGENT="$EMPREINTE_AGENT" node tests/deploy/valider-page.cjs || fail "valider-page.cjs"
  ok "valider-page.cjs : toutes les sections passent (empreinte de la clé = celle de dashu-valideur : $EMPREINTE_AGENT)"
}

# ====================================================================
# Le faux dépôt de dashu et le faux clone de dashu-valider
# ====================================================================

# faux_dashu : un clone de dashu dans $T/dashu, avec publier.sh et deux
# commits de la page (C1, puis C2 où valider.js change). Le dossier de travail
# diffère des deux (publier.sh ne doit pas le lire).
faux_dashu() {
  rm -rf "$T/dashu"
  mkdir -p "$T/dashu/$V"
  git -C "$T/dashu" init -q -b v1
  cp "$V/publier.sh" "$T/dashu/$V/publier.sh"
  printf '<!doctype html>\n<title>un</title>\n<script src="valider.js" defer></script>\n' >"$T/dashu/$V/index.html"
  printf '"use strict";\nconsole.log(1);\n' >"$T/dashu/$V/valider.js"
  printf 'body { margin: 0 }\n' >"$T/dashu/$V/valider.css"
  git -C "$T/dashu" add -A && git -C "$T/dashu" commit -q -m un
  C1="$(git -C "$T/dashu" rev-parse HEAD)"
  printf '"use strict";\nconsole.log(2);\n' >"$T/dashu/$V/valider.js"
  git -C "$T/dashu" commit -q -am deux
  C2="$(git -C "$T/dashu" rev-parse HEAD)"
  git -C "$T/dashu" rm -q "$V/valider.css" && git -C "$T/dashu" commit -q -m "sans css"
  C3="$(git -C "$T/dashu" rev-parse HEAD)"
  git -C "$T/dashu" reset -q --hard "$C2"
  echo 'travail non commité' >"$T/dashu/$V/valider.js"
}

# faux_valider : le clone de dashu-valider (dépôt « origine » nu à côté, pour
# prouver que rien n'est envoyé).
faux_valider() {
  rm -rf "$T/origine.git" "$T/valider"
  git init -q --bare -b main "$T/origine.git"
  git init -q -b main "$T/valider"
  git -C "$T/valider" remote add origin "$T/origine.git"
  echo "# dashu-valider" >"$T/valider/README.md"
  git -C "$T/valider" add -A && git -C "$T/valider" commit -q -m init
}

publier() { (cd "$T/dashu" && bash "$V/publier.sh" "$@"); }

# ====================================================================
# valider-publier
# ====================================================================
section_valider_publier() {
  local code sortie em tete
  etape "publier.sh : les octets du commit, un commit local, rien d'envoyé, empreinte"
  faux_dashu
  faux_valider
  # Refus de la forme, sans rien toucher.
  tete="$(git -C "$T/valider" rev-parse HEAD)"
  for a in "" "$T/valider" "--commit" "--commit $C1" "--commit ${C1:0:39} $T/valider" "--commit ${C1}0 $T/valider" \
    "--commit ${C1^^} $T/valider" "--commit abc $T/valider" "--commit $C1 $T/valider autre" "--force $T/valider" "--commit main $T/valider"; do
    code=0
    # shellcheck disable=SC2086 # le découpage de $a en mots est voulu
    publier $a >"$T/sortie" 2>&1 || code=$?
    [ "$code" = 2 ] || fail "publier.sh « $a » : code 2 attendu, reçu $code : $(cat "$T/sortie")"
  done
  if ! { [ "$(git -C "$T/valider" rev-parse HEAD)" = "$tete" ] && [ -z "$(git -C "$T/valider" status --porcelain)" ]; }; then fail "un refus de forme a touché le clone"; fi
  ok "sans --commit de 40 caractères hexadécimaux minuscules, ou sans clone, ou avec un argument en trop : refus (code 2), rien de touché"

  # Un vrai passage : C1, alors que le dossier de travail et HEAD sont ailleurs.
  publier --commit "$C1" "$T/valider" >"$T/sortie" 2>&1 || fail "publier.sh --commit C1 : $(cat "$T/sortie")"
  for f in index.html valider.js valider.css; do
    git -C "$T/dashu" cat-file blob "$C1:$V/$f" | cmp -s - "$T/valider/$f" || fail "$f : ce n'est pas l'octet du commit C1"
  done
  [ "$(cat "$T/valider/CNAME")" = valider.dashu.dev ] || fail "CNAME"
  [ "$(git -C "$T/valider" rev-list --count HEAD)" = 2 ] || fail "un seul commit local attendu"
  [ -z "$(git -C "$T/valider" status --porcelain)" ] || fail "le clone doit être propre après le commit"
  [ "$(git -C "$T/valider" diff-tree --no-commit-id --name-only -r HEAD | sort | tr '\n' ' ')" = 'CNAME index.html valider.css valider.js ' ] || fail "le commit contient autre chose que les trois fichiers et CNAME"
  [ -z "$(git -C "$T/origine.git" for-each-ref)" ] || fail "quelque chose a été envoyé !"
  em="$(empreinte "$T/valider/index.html" "$T/valider/valider.js" "$T/valider/valider.css")"
  contient "$(cat "$T/sortie")" "Empreinte de la page : $em" "empreinte affichée"
  git -C "$T/valider" log -1 --format=%s | grep -qF "empreinte $em" || fail "message du commit local sans l'empreinte"
  git -C "$T/dashu" cat-file blob "$C1:$V/valider.js" | cmp -s - "$T/valider/valider.js" || fail "valider.js : pas l'octet du commit"
  ! cmp -s "$T/dashu/$V/valider.js" "$T/valider/valider.js" || fail "le dossier de travail a été lu"
  ok "copie exacte des octets de C1 (pas le dossier de travail), CNAME, un commit local, rien envoyé, empreinte $em"

  # Un second passage : rien à publier ; puis C2 remplace valider.js.
  publier --commit "$C1" "$T/valider" >"$T/sortie" 2>&1 || fail "second passage : $(cat "$T/sortie")"
  contient "$(cat "$T/sortie")" "Rien à publier" "second passage"
  [ "$(git -C "$T/valider" rev-list --count HEAD)" = 2 ] || fail "second passage : un commit de trop"
  publier --commit "$C2" "$T/valider" >"$T/sortie" 2>&1 || fail "C2 : $(cat "$T/sortie")"
  git -C "$T/dashu" cat-file blob "$C2:$V/valider.js" | cmp -s - "$T/valider/valider.js" || fail "C2 : valider.js"
  [ "$(git -C "$T/valider" rev-list --count HEAD)" = 3 ] || fail "C2 : un commit attendu"
  ok "même commit : « rien à publier » ; autre commit : un nouveau commit local"

  # Refus sans rien copier.
  faux_valider
  tete="$(git -C "$T/valider" rev-parse HEAD)"
  code=0
  publier --commit "$(printf '9%.0s' {1..40})" "$T/valider" >"$T/sortie" 2>&1 || code=$?
  [ "$code" = 1 ] || fail "code 1 attendu, reçu $code"
  contient "$(cat "$T/sortie")" "inconnu" "commit inconnu"
  code=0
  publier --commit "$C3" "$T/valider" >"$T/sortie" 2>&1 || code=$?
  [ "$code" = 1 ] || fail "code 1 attendu, reçu $code"
  contient "$(cat "$T/sortie")" "valider.css n'existe pas" "fichier absent au commit"
  [ ! -e "$T/valider/index.html" ] || fail "fichier absent d'un commit : rien ne devait être copié"
  code=0
  publier --commit "$C1" "$T/dashu" >"$T/sortie" 2>&1 || code=$?
  [ "$code" = 1 ] || fail "code 1 attendu, reçu $code"
  contient "$(cat "$T/sortie")" "clone de dashu lui-même" "clone de dashu"
  code=0
  publier --commit "$C1" "$T" >"$T/sortie" 2>&1 || code=$?
  [ "$code" = 1 ] || fail "dossier qui n'est pas un clone : code $code"
  code=0
  publier --commit "$C1" "$T/n-existe-pas" >"$T/sortie" 2>&1 || code=$?
  [ "$code" = 1 ] || fail "dossier absent : code $code"
  git -C "$T/valider" checkout -q -b autre
  code=0
  publier --commit "$C1" "$T/valider" >"$T/sortie" 2>&1 || code=$?
  [ "$code" = 1 ] || fail "code 1 attendu, reçu $code"
  contient "$(cat "$T/sortie")" "branche main" "autre branche"
  git -C "$T/valider" checkout -q main
  echo sale >>"$T/valider/README.md"
  code=0
  publier --commit "$C1" "$T/valider" >"$T/sortie" 2>&1 || code=$?
  [ "$code" = 1 ] || fail "code 1 attendu, reçu $code"
  contient "$(cat "$T/sortie")" "changements non commités" "clone sale"
  if ! { [ "$(git -C "$T/valider" rev-parse HEAD)" = "$tete" ] && [ ! -e "$T/valider/valider.js" ]; }; then fail "un refus a copié ou commité quelque chose"; fi
  ok "refus (code 1), rien de copié : commit inconnu, fichier absent du commit, clone de dashu lui-même, pas un clone, autre branche, changements non commités"
}

# ====================================================================
# valider-verifier : un faux curl qui sert la page et raw.githubusercontent.com
# ====================================================================
faux_curl() {
  mkdir -p "$T/bin" "$T/servi" "$T/raw"
  rm -f "$T/appels.log"
  cat >"$T/bin/curl" <<EOF
#!/usr/bin/env bash
T="$T"
EOF
  cat >>"$T/bin/curl" <<'EOF'
printf '%s\n' "$*" >>"$T/appels.log"
sortie="" url="" proto=""
while [ $# -gt 0 ]; do
  case "$1" in
    -o) sortie="$2" && shift ;;
    --proto) proto="$2" && shift ;;
    -L | --location) exit 97 ;;
    -*) ;;
    *) url="$1" ;;
  esac
  shift
done
[ "$proto" = "=https" ] || exit 96
url="${url%%\?*}"
case "$url" in
  https://valider.dashu.dev/) f="$T/servi/index.html" ;;
  https://valider.dashu.dev/*) f="$T/servi/${url#https://valider.dashu.dev/}" ;;
  https://raw.githubusercontent.com/moreauremi/dashu/*/deploy/valider/*)
    r="${url#https://raw.githubusercontent.com/moreauremi/dashu/}"
    f="$T/raw/${r%%/*}/${r##*/}" ;;
  *) exit 99 ;;
esac
[ -f "$f" ] || exit 22
cp "$f" "$sortie"
EOF
  chmod +x "$T/bin/curl"
}

verifier() { PATH="$T/bin:$PATH" bash "$V/verifier.sh" "$@"; }

section_valider_verifier() {
  local C code sortie f
  etape "verifier.sh : « identique » ou la liste des écarts (code 1)"
  faux_curl
  C="$(printf 'a%.0s' {1..40})"
  mkdir -p "$T/raw/$C"
  for f in index.html valider.js valider.css; do
    cp "$V/$f" "$T/raw/$C/$f"
    cp "$V/$f" "$T/servi/$f"
  done
  # Refus de la forme.
  for a in "" "--commit" "--commit abc" "--commit ${C^^}" "--commit $C autre" "$C" "--tag $C"; do
    code=0
    # shellcheck disable=SC2086 # le découpage de $a en mots est voulu
    verifier $a >"$T/sortie" 2>&1 || code=$?
    [ "$code" = 2 ] || fail "verifier.sh « $a » : code 2 attendu, reçu $code"
  done
  [ ! -s "$T/appels.log" ] || fail "verifier.sh a téléchargé avec une commande mal formée"
  ok "sans --commit de 40 caractères hexadécimaux minuscules : refus (code 2), rien de téléchargé"

  sortie="$(verifier --commit "$C" 2>&1)" || fail "page identique : code ≠ 0 : $sortie"
  contient "$sortie" "identique : la page servie est celle du commit aaaaaaa" "identique"
  contient "$sortie" "Empreinte de la page : $(empreinte $V/index.html $V/valider.js $V/valider.css)" "empreinte"
  # Six téléchargements, tous en HTTPS, sans suivre de redirection.
  [ "$(wc -l <"$T/appels.log")" = 6 ] || fail "six téléchargements attendus : $(cat "$T/appels.log")"
  ! grep -qE 'http://|(^| )-L( |$)' "$T/appels.log" || fail "http ou redirection suivie"
  grep -q -- '--proto =https' "$T/appels.log" || fail "--proto =https manque"
  grep -qF 'https://valider.dashu.dev/?verif=' "$T/appels.log" || fail "index.html demandé à « / » avec une valeur contre le cache"
  ok "page servie = commit : « identique » et l'empreinte (code 0) ; six téléchargements HTTPS sans redirection"

  # Un octet changé.
  cp "$V/valider.js" "$T/servi/valider.js"
  printf ' ' >>"$T/servi/valider.js"
  code=0
  sortie="$(verifier --commit "$C" 2>&1)" || code=$?
  [ "$code" = 1 ] || fail "un octet de plus : code 1 attendu, reçu $code"
  contient "$sortie" "écart : valider.js : servi" "octet changé"
  ! grep -q "identique" <<<"$sortie" || fail "« identique » affiché malgré un écart"
  ! grep -q 'écart : index.html\|écart : valider.css' <<<"$sortie" || fail "écart inventé"
  contient "$sortie" "N'enregistre pas la passkey" "consigne"
  # Un octet de MOINS dans le commit relu (la page servie est la bonne : la différence est la même).
  cp "$V/valider.js" "$T/servi/valider.js"
  head -c -1 "$V/valider.js" >"$T/raw/$C/valider.js"
  code=0
  sortie="$(verifier --commit "$C" 2>&1)" || code=$?
  [ "$code" = 1 ] || fail "code 1 attendu, reçu $code"
  contient "$sortie" "écart : valider.js" "octet de moins"
  cp "$V/valider.js" "$T/raw/$C/valider.js"
  ok "un seul octet de différence : code 1, le fichier en cause, aucun autre écart"

  # Fichier absent de la page, absent du commit, tout différent.
  rm "$T/servi/valider.css"
  code=0
  sortie="$(verifier --commit "$C" 2>&1)" || code=$?
  [ "$code" = 1 ] || fail "code 1 attendu, reçu $code"
  contient "$sortie" "écart : valider.css : absent de https://valider.dashu.dev" "absent de la page"
  cp "$V/valider.css" "$T/servi/valider.css"
  rm "$T/raw/$C/index.html"
  code=0
  sortie="$(verifier --commit "$C" 2>&1)" || code=$?
  [ "$code" = 1 ] || fail "code 1 attendu, reçu $code"
  contient "$sortie" "écart : index.html : introuvable au commit" "absent du commit"
  cp "$V/index.html" "$T/raw/$C/index.html"
  for f in index.html valider.js valider.css; do echo "autre $f" >"$T/servi/$f"; done
  code=0
  sortie="$(verifier --commit "$C" 2>&1)" || code=$?
  if ! { [ "$code" = 1 ] && [ "$(grep -c '^écart' <<<"$sortie")" = 3 ]; }; then fail "trois écarts attendus : $sortie"; fi
  code=0
  sortie="$(verifier --commit "$(printf 'b%.0s' {1..40})" 2>&1)" || code=$?
  if ! { [ "$code" = 1 ] && [ "$(grep -c 'introuvable au commit' <<<"$sortie")" = 3 ]; }; then fail "commit inconnu : trois « introuvable » attendus : $sortie"; fi
  ok "fichier absent de la page, absent du commit, tout différent, commit inconnu : chaque écart listé, code 1"
}

# ====================================================================
# valider-empreinte : publier.sh, verifier.sh et la page, la même
# ====================================================================
section_valider_empreinte() {
  local C ep ev ref
  etape "Empreinte : publier.sh, verifier.sh et le pied de la page donnent la même"
  cle_de_test
  faux_dashu
  faux_valider
  # Les vrais trois fichiers de la page, committés dans le faux dashu.
  cp "$V/index.html" "$V/valider.js" "$V/valider.css" "$T/dashu/$V/"
  git -C "$T/dashu" add -A && git -C "$T/dashu" commit -q -m "vraie page"
  C="$(git -C "$T/dashu" rev-parse HEAD)"
  ep="$(publier --commit "$C" "$T/valider" 2>&1 | sed -n 's/^Empreinte de la page : //p')"
  faux_curl
  mkdir -p "$T/raw/$C"
  for f in index.html valider.js valider.css; do cp "$V/$f" "$T/raw/$C/$f" && cp "$V/$f" "$T/servi/$f"; done
  ev="$(verifier --commit "$C" 2>&1 | sed -n 's/^Empreinte de la page : //p')"
  ref="$(empreinte $V/index.html $V/valider.js $V/valider.css)"
  if ! { [ -n "$ep" ] && [ "$ep" = "$ev" ] && [ "$ep" = "$ref" ]; }; then fail "publier « $ep », verifier « $ev », calcul « $ref »"; fi
  [[ "$ep" =~ ^[0-9a-f]{4}\ [0-9a-f]{4}\ [0-9a-f]{4}\ [0-9a-f]{4}$ ]] || fail "forme : 16 caractères hexadécimaux en 4 groupes : $ep"
  # La page, sous node : le pied relit ses trois fichiers (fetch) et calcule la même.
  SPKI="$T/cle.spki" EMPREINTE_AGENT="$EMPREINTE_AGENT" EMPREINTE_PAGE="$ep" node tests/deploy/valider-page.cjs >/dev/null || fail "le pied de la page n'a pas la même empreinte que publier.sh"
  ok "publier.sh, verifier.sh, le calcul indépendant et le pied de page : $ep"
}

for s in "${CHOIX[@]}"; do
  printf '%s\n' "${SECTIONS[@]}" | grep -qxF -- "$s" || fail "section inconnue : $s"
  "section_${s//-/_}"
done
printf '\nvalider.sh : tout passe (%s)\n' "${CHOIX[*]}"
