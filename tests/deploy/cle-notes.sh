#!/usr/bin/env bash
# Test de deploy/lxc/dashu-cle-notes, lancé par la CI (et à la main) : copie
# de la clé des notes sur le disque des sauvegardes, jamais d'écrasement d'une
# autre clé, remise en place quand elle manque. Tout se passe dans un dossier
# temporaire ; rien ne touche au système.
set -euo pipefail

cd "$(dirname "$0")/../.."
SCRIPT="$PWD/deploy/lxc/dashu-cle-notes"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
export DASHU_CLE_NOTES="$TMP/vif/cle-notes" DASHU_BACKUP_DIR="$TMP/sauvegardes" DASHU_PROPRIETAIRE=""
mkdir -p "$TMP/vif" "$DASHU_BACKUP_DIR"

fail() { echo "ÉCHEC : $*" >&2; exit 1; }
mode() { stat -c %a "$1"; }

# Pas encore de clé : rien à copier, sans erreur.
"$SCRIPT" sauver
[ -z "$(ls "$DASHU_BACKUP_DIR")" ] || fail "une copie sans clé"

# La clé est copiée, lisible par son propriétaire seul ; une seconde fois, rien.
printf '%064d\n' 1 >"$DASHU_CLE_NOTES"
"$SCRIPT" sauver >/dev/null
cmp -s "$DASHU_CLE_NOTES" "$DASHU_BACKUP_DIR/cle-notes" || fail "clé non copiée"
[ "$(mode "$DASHU_BACKUP_DIR/cle-notes")" = 600 ] || fail "copie lisible par d'autres"
"$SCRIPT" sauver >/dev/null
[ "$(ls "$DASHU_BACKUP_DIR" | wc -l)" = 1 ] || fail "copie en double"

# Une autre clé ne remplace jamais la copie : elle est gardée à côté, datée.
printf '%064d\n' 2 >"$DASHU_CLE_NOTES"
"$SCRIPT" sauver >/dev/null
grep -q '0001$' "$DASHU_BACKUP_DIR/cle-notes" || fail "l'ancienne copie a été remplacée"
ls "$DASHU_BACKUP_DIR"/cle-notes-* >/dev/null 2>&1 || fail "la nouvelle clé n'est pas gardée"
"$SCRIPT" sauver >/dev/null
[ "$(ls "$DASHU_BACKUP_DIR" | wc -l)" = 2 ] || fail "nouvelle clé copiée deux fois"

# Remettre : jamais par-dessus une clé présente ; la copie revient si elle manque.
"$SCRIPT" remettre >/dev/null
grep -q '0002$' "$DASHU_CLE_NOTES" || fail "une clé présente a été remplacée"
rm "$DASHU_CLE_NOTES"
"$SCRIPT" remettre >/dev/null
cmp -s "$DASHU_CLE_NOTES" "$DASHU_BACKUP_DIR/cle-notes" || fail "clé non remise en place"
[ "$(mode "$DASHU_CLE_NOTES")" = 600 ] || fail "clé remise lisible par d'autres"
rm "$DASHU_CLE_NOTES" "$DASHU_BACKUP_DIR"/cle-notes*
if "$SCRIPT" remettre 2>/dev/null; then fail "remettre sans copie réussit"; fi
if "$SCRIPT" 2>/dev/null; then fail "une action vide est acceptée"; fi

# Les scripts du serveur l'appellent : sauvegarde (avant la base), mise à
# jour (avant l'instantané), restauration.
grep -q 'dashu-cle-notes sauver' deploy/lxc/dashu-backup || fail "dashu-backup ne copie pas la clé"
grep -q 'dashu-cle-notes sauver' deploy/lxc/dashu-update || fail "dashu-update ne copie pas la clé"
grep -q 'dashu-cle-notes remettre' deploy/lxc/dashu-restore || fail "dashu-restore ne remet pas la clé"
[ "$(grep -n 'dashu-cle-notes sauver' deploy/lxc/dashu-backup | cut -d: -f1)" -lt \
  "$(grep -n 'dashu backup "\$DEST"' deploy/lxc/dashu-backup | cut -d: -f1)" ] ||
  fail "dashu-backup sauve la base avant la clé"

echo "clé des notes : ok"
