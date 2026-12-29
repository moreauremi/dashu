#!/usr/bin/env bash
# Test de deploy/lxc/dashu-cle-notes, lancé par la CI (et à la main) : copie
# de la clé des notes dans un dossier de root, jamais d'écrasement d'une autre
# clé, ni lien ni contenu étranger, choix de la clé qui ouvre une base. Tout se passe dans un dossier
# temporaire ; rien ne touche au système.
set -euo pipefail

cd "$(dirname "$0")/../.."
SCRIPT="$PWD/deploy/lxc/dashu-cle-notes"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
export DASHU_CLE_NOTES="$TMP/vif/cle-notes" DASHU_CLE_DIR="$TMP/copies" DASHU_PROPRIETAIRE=""
# Faux `dashu cle-notes verifier <base> <clé>` : une « base » est un fichier qui
# contient la clé qui l'ouvre, ou « en clair » (aucune note chiffrée).
export DASHU_BIN="$TMP/dashu"
cat >"$DASHU_BIN" <<'FAUX'
#!/usr/bin/env bash
[ "$(cat "$3")" = "en clair" ] && exit 0
[ -f "$4" ] && [ "$(cat "$4")" = "$(cat "$3")" ]
FAUX
chmod +x "$DASHU_BIN"
mkdir -p "$TMP/vif"
DIR="$DASHU_CLE_DIR"

fail() { echo "ÉCHEC : $*" >&2; exit 1; }
mode() { stat -c %a "$1"; }
cle() { printf '%064d\n' "$1"; }

# Pas encore de clé : rien à copier, sans erreur.
"$SCRIPT" sauver
[ ! -e "$DIR" ] || fail "une copie sans clé"

# La clé est copiée dans un dossier fermé (700), lisible par son propriétaire
# seul ; une seconde fois, rien.
cle 1 >"$DASHU_CLE_NOTES"
"$SCRIPT" sauver >/dev/null
cmp -s "$DASHU_CLE_NOTES" "$DIR/cle-notes" || fail "clé non copiée"
[ "$(mode "$DIR/cle-notes")" = 600 ] || fail "copie lisible par d'autres"
[ "$(mode "$DIR")" = 700 ] || fail "dossier des copies ouvert"
"$SCRIPT" sauver >/dev/null
[ "$(ls "$DIR" | wc -l)" = 1 ] || fail "copie en double"

# Une autre clé ne remplace jamais la copie : elle est gardée à côté, datée.
cle 2 >"$DASHU_CLE_NOTES"
"$SCRIPT" sauver >/dev/null
grep -q '0001$' "$DIR/cle-notes" || fail "l'ancienne copie a été remplacée"
ls "$DIR"/cle-notes-* >/dev/null 2>&1 || fail "la nouvelle clé n'est pas gardée"
"$SCRIPT" sauver >/dev/null
[ "$(ls "$DIR" | wc -l)" = 2 ] || fail "nouvelle clé copiée deux fois"

# Ni lien ni contenu étranger : un lien vers un fichier de root n'est pas
# copié, un fichier qui n'est pas une clé non plus, un dossier lien est refusé.
printf 'secret de root\n' >"$TMP/root"
mv "$DASHU_CLE_NOTES" "$TMP/cle2"
ln -s "$TMP/root" "$DASHU_CLE_NOTES"
if "$SCRIPT" sauver 2>/dev/null; then fail "une clé lien est copiée"; fi
rm "$DASHU_CLE_NOTES"
cp "$TMP/root" "$DASHU_CLE_NOTES"
if "$SCRIPT" sauver 2>/dev/null; then fail "un fichier qui n'est pas une clé est copié"; fi
grep -rq 'secret de root' "$DIR" && fail "contenu étranger copié"
mv "$TMP/cle2" "$DASHU_CLE_NOTES"
mkdir "$TMP/ailleurs"
if DASHU_CLE_DIR="$TMP/lien-dossier" bash -c 'ln -s "$0" "$DASHU_CLE_DIR"; "$1" sauver' "$TMP/ailleurs" "$SCRIPT" 2>/dev/null; then
  fail "un dossier lien est accepté"
fi
[ -z "$(ls "$TMP/ailleurs")" ] || fail "copie écrite à travers un lien"

# Pour une base : la clé en place si elle l'ouvre, rien ne change.
cle 2 >"$TMP/base2"
"$SCRIPT" pour "$TMP/base2" >/dev/null
grep -q '0002$' "$DASHU_CLE_NOTES" || fail "clé en place remplacée sans raison"
# Une base d'avant : la copie qui l'ouvre revient, la clé en place est gardée.
cle 1 >"$TMP/base1"
"$SCRIPT" pour "$TMP/base1" >/dev/null
grep -q '0001$' "$DASHU_CLE_NOTES" || fail "la copie qui ouvre la base n'est pas remise"
[ "$(mode "$DASHU_CLE_NOTES")" = 600 ] || fail "clé remise lisible par d'autres"
grep -lq '0002$' "$DIR"/cle-notes* || fail "la clé remplacée n'est pas gardée"
# Aucune clé ne l'ouvre : code 1, rien n'est touché ; un lien dans les copies
# n'est jamais suivi.
cle 3 >"$TMP/cle3"
ln -s "$TMP/cle3" "$DIR/cle-notes-lien"
cle 3 >"$TMP/base3"
if "$SCRIPT" pour "$TMP/base3" 2>/dev/null; then fail "une base sans sa clé est acceptée"; fi
# Une copie mal collée (la bonne clé, avec une espace en fin de ligne) n'est pas prise :
# le message la nomme, au lieu de faire croire que la clé est fausse (essai du 25 décembre 2026).
printf '%s \n' "$(cat "$TMP/cle3")" >"$DIR/cle-notes-secours"
MSG="$("$SCRIPT" pour "$TMP/base3" 2>&1 >/dev/null)" && fail "une copie mal collée est acceptée"
grep -q "Copie ignorée : $DIR/cle-notes-secours " <<<"$MSG" || fail "la copie mal collée n'est pas nommée : $MSG"
grep -q '[0-9a-f]\{64\}' <<<"$MSG" && fail "le message montre une clé"
grep -q 'Copie ignorée' docs/SAUVEGARDES.md || fail "le README ne parle plus du message « Copie ignorée »"
rm -f "$DIR/cle-notes-secours"
grep -q '0001$' "$DASHU_CLE_NOTES" || fail "clé touchée alors qu'aucune n'ouvre la base"
# Une base sans note chiffrée convient même sans clé (dashu en créera une).
rm "$DASHU_CLE_NOTES"
printf 'en clair\n' >"$TMP/base0"
"$SCRIPT" pour "$TMP/base0" >/dev/null || fail "base en clair refusée"
[ ! -e "$DASHU_CLE_NOTES" ] || fail "clé créée par le script"
# Une clé en place abîmée n'est jamais écrasée : arrêt, à mettre de côté à la main.
printf 'abîmée\n' >"$DASHU_CLE_NOTES"
if "$SCRIPT" pour "$TMP/base1" 2>/dev/null; then fail "une clé abîmée est remplacée"; fi
grep -q 'abîmée' "$DASHU_CLE_NOTES" || fail "clé abîmée touchée"
if "$SCRIPT" pour 2>/dev/null; then fail "pour sans base est accepté"; fi
if "$SCRIPT" 2>/dev/null; then fail "une action vide est acceptée"; fi

# Les scripts du serveur l'appellent : sauvegarde (avant la base), mise à
# jour (avant l'instantané), restauration.
grep -q 'dashu-cle-notes sauver' deploy/lxc/dashu-backup || fail "dashu-backup ne copie pas la clé"
grep -q 'dashu-cle-notes sauver' deploy/lxc/dashu-update || fail "dashu-update ne copie pas la clé"
grep -q 'dashu-cle-notes pour "$FILE"' deploy/lxc/dashu-restore || fail "dashu-restore ne choisit pas la clé"
grep -q 'dashu-cle-notes.*|| true' deploy/lxc/dashu-restore && fail "dashu-restore masque un échec de la clé"
# La base actuelle est mise de côté avant que la clé change.
[ "$(grep -n 'dashu backup "\$SAFE"' deploy/lxc/dashu-restore | cut -d: -f1)" -lt \
  "$(grep -n 'dashu-cle-notes pour "\$FILE"' deploy/lxc/dashu-restore | cut -d: -f1)" ] ||
  fail "dashu-restore change la clé avant de mettre la base actuelle de côté"
[ "$(grep -c '^ *sauver_cle$' deploy/lxc/dashu-update)" = 2 ] || fail "dashu-update ne copie pas la clé après la mise à jour"
grep -q 'dashu-cle-notes sauver' deploy/lxc/install.sh || fail "install.sh ne copie pas la clé"
[ "$(grep -n 'dashu-cle-notes sauver' deploy/lxc/dashu-backup | cut -d: -f1)" -lt \
  "$(grep -n 'dashu backup "\$DEST"' deploy/lxc/dashu-backup | cut -d: -f1)" ] ||
  fail "dashu-backup sauve la base avant la clé"

echo "clé des notes : ok"
