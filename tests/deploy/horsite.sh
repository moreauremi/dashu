#!/usr/bin/env bash
# Test de deploy/hote/dashu-horsite et installer-horsite.sh (la sauvegarde hors
# site), lancé par la CI et à la main : bash tests/deploy/horsite.sh
#
# Le vrai restic, contre un dépôt dans un dossier temporaire qui tient lieu de
# seau ; de faux pct, lxc-info, systemctl, curl et id. Aucun réseau, aucun
# root. Le script testé est une copie dont seules les constantes changent.
#
# Prérequis : bash, restic, sqlite3, jq, shellcheck, coreutils, util-linux.
set -euo pipefail

ICI="$(cd "$(dirname "$0")/../.." && pwd)"
HOTE="$ICI/deploy/hote"
fail() { echo "ÉCHEC : $*" >&2 && exit 1; }
etape() { printf '\n----- %s\n' "$*"; }
N=0
ok() { N=$((N + 1)) && printf '  ok : %s\n' "$*"; }
contient() { grep -qF -- "$2" <<<"$1" || fail "$3 : « $2 » manque dans : $1"; }
absent() { if grep -qF -- "$2" <<<"$1"; then fail "$3 : « $2 » ne devrait pas être là"; fi; }
for o in restic sqlite3 jq flock shellcheck; do
  command -v "$o" >/dev/null || fail "$o est nécessaire"
done

W="$(mktemp -d)"
trap 'rm -rf "$W"' EXIT
CLE=00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff
SECRET='cle-secrete-de-test-0123456789'
PASSE='mot-de-passe-du-depot-de-test'
SMTP_MDP='pa"ss\wd-smtp-de-test'

# ==================== Le faux monde ====================

preparer() {
  chmod -R u+w "$W" && find "$W" -mindepth 1 -delete
  mkdir -p "$W/bin" "$W/tmp" "$W/pve" "$W/proc/4242" "$W/etat-systemd" "$W/ct/etc/dashu" "$W/ct/var/lib/dashu" \
    "$W/ct/var/backups/dashu" "$W/ct/var/backups/dashu-fichiers"
  ln -s "$W/ct" "$W/proc/4242/root"
  export TMPDIR="$W/tmp"
  sed -e "s#^export PATH=.*#export PATH=\"$W/bin:$PATH\"#" -e "s#^ETAT=.*#ETAT=$W/etat#" -e "s#^CONF=.*#CONF=$W/conf#" \
    -e "s#^S3=.*#S3=$W/s3#" -e "s#^PROC=.*#PROC=$W/proc#" -e "s#^PVE_LXC=.*#PVE_LXC=$W/pve#" \
    -e "s#^TERMINAL=.*#TERMINAL=$W/terminal#" -e "s#^maintenant() .*#maintenant() { cat $W/maintenant; }#" \
    -e "s#^UID_MIN=[0-9]*#UID_MIN=$(id -u)#" "$HOTE/dashu-horsite" >"$W/dashu-horsite"
  [ "$(diff "$HOTE/dashu-horsite" "$W/dashu-horsite" | grep -c '^>')" = 9 ] || fail "la copie testée n'a pas pris ses 9 constantes"
  printf '#!/bin/sh\necho 0\n' >"$W/bin/id"
  printf '#!/bin/sh\necho 4242\n' >"$W/bin/lxc-info"
  cat >"$W/bin/systemctl" <<FIN
#!/bin/sh
echo "systemctl \$*" >>"$W/systemctl.log"
[ "\$1" != is-failed ] || [ -e "$W/etat-systemd/\$3" ]
FIN
  # pct exec : les chemins absolus sont ceux du faux conteneur.
  cat >"$W/bin/pct" <<FIN
#!/usr/bin/env bash
if [ "\$1" = list ]; then
  echo 'VMID       Status     Lock         Name'
  [ -e "$W/sans-conteneur" ] || echo '101        running                 dashu'
  exit 0
fi
[ "\$1 \$2 \$3" = "exec 101 --" ] || exit 2
shift 3
a=()
[ ! -e "$W/flux" ] || [ "\$*" != "cat \$(cat "$W/flux")" ] || exec yes
for x in "\$@"; do case "\$x" in /*) x="$W/ct\$x" ;; esac; a+=("\$x"); done
exec "\${a[@]}"
FIN
  # curl : la configuration reçue et le message, notés ; un refus sur demande.
  cat >"$W/bin/curl" <<FIN
#!/usr/bin/env bash
printf '%s\n' "\$*" >>"$W/curl-arguments"
case "\$*" in *versioning*) cat >/dev/null; echo "<Status>\$(cat "$W/versionnage")</Status>"; exit 0 ;; esac
[ ! -e "$W/courriel-en-panne" ] || exit 67
cat >"$W/curl-config"
cat "\$(sed -n 's/^upload-file = "\(.*\)"/\1/p' "$W/curl-config")" >"$W/message"
echo x >>"$W/courriels"
FIN
  chmod +x "$W/bin/"*
  echo Enabled >"$W/versionnage"
  echo "arch: amd64" >"$W/pve/101.conf"
  printf '%s' "$CLE" >"$W/ct/var/lib/dashu/cle-notes"
  echo secret-de-session >"$W/ct/var/backups/dashu/secret"
  # `$(touch …)` : la preuve que dashu.env n'est jamais exécuté.
  {
    echo "PIEGE=\$(touch $W/execute)"
    echo 'SMTP_HOST=smtp.exemple.test'
    echo 'SMTP_USER=relais@exemple.test'
    echo "SMTP_PASSWORD='$SMTP_MDP'"
    echo "SMTP_FROM='Survol <ne-pas-repondre@exemple.test>'"
  } >"$W/ct/etc/dashu/dashu.env"
  : >"$W/courriels"
}

horsite() { bash "$W/dashu-horsite" "$@" 2>&1; }
refuse() { # refuse <texte attendu> <arguments…>
  local s
  if s="$(horsite "${@:2}")"; then fail "« ${*:2} » aurait dû échouer : $s"; fi
  contient "$s" "$1" "refus de ${*:2}"
}
courriels() { wc -l <"$W/courriels" | tr -d ' '; }

# nuit <AAAA-MM-JJ> [fichier=contenu…] : ce que dashu-backup laisse, et l'heure.
nuit() {
  local h="${1}_033000" db f contenu cle s
  db="$W/ct/var/backups/dashu/dashu-$h.db"
  rm -rf "$db" "$W/ct/var/backups/dashu-fichiers/fichiers-$h"
  sqlite3 "$db" "CREATE TABLE users (id INTEGER PRIMARY KEY);
    CREATE TABLE files (storage_key TEXT, size INTEGER, sha256 TEXT);
    INSERT INTO users VALUES (1), (2);"
  s="$W/ct/var/backups/dashu-fichiers/fichiers-$h"
  mkdir -p "$s"
  for f in "${@:2}"; do
    cle="${f%%=*}" contenu="${f#*=}"
    mkdir -p "$s/${cle:0:2}"
    printf '%s' "$contenu" >"$s/${cle:0:2}/$cle"
    sqlite3 "$db" "INSERT INTO files VALUES ('$cle', ${#contenu}, '$(printf '%s' "$contenu" | sha256sum | cut -c1-64)');"
  done
  touch -d "$1 03:30:00 UTC" "$db"
  date -d "$1 05:00:00 UTC" +%s >"$W/maintenant"
}

regler() {
  printf '%s\n' survol-essai SCWACCESDETEST0123 "$SECRET" "$PASSE" "$PASSE" remi@exemple.test "${1:-$CLE}" >"$W/terminal"
  horsite configurer
}

depot() { RESTIC_REPOSITORY="$W/s3/survol-essai" RESTIC_PASSWORD="$PASSE" RESTIC_CACHE_DIR="$W/cache" restic "$@"; }

# ==================== Les cas ====================

etape "Statique"
shellcheck "$HOTE/dashu-horsite" "$HOTE/installer-horsite.sh" "$ICI/tests/deploy/horsite.sh" || fail "shellcheck"
for u in "$HOTE"/dashu-horsite*.timer; do [ -f "${u%.timer}.service" ] || fail "$u sans service"; done
ok "shellcheck sans exclusion, chaque minuterie a son service"

etape "Réglage"
preparer
nuit 2025-12-01 abcd1=cours cdef2=tp
refuse "pas encore réglé" passe
refuse "pas encore réglé" surveiller
S="$(regler)" || fail "configurer : $S"
contient "$S" "Dépôt chiffré créé" "réglage"
contient "$S" "ta copie est la bonne" "clé des notes"
absent "$S" "ATTENTION" "versionnage activé"
for x in "$SECRET" "$PASSE" "$CLE"; do
  absent "$S" "$x" "secret à l'écran"
  absent "$(cat "$W/curl-arguments")" "$x" "secret dans les arguments de curl"
done
[ "$(stat -c %a "$W/conf")" = 700 ] || fail "dossier des secrets lisible"
[ -z "$(find "$W/conf" -type f ! -perm 600)" ] || fail "un secret n'est pas en 600"
if grep -rq "$CLE" "$W/conf" "$W/etat"; then fail "la clé des notes est écrite sur l'hôte"; fi
ok "dépôt créé, secrets en 600, jamais affichés, clé des notes jamais gardée"

cp -r "$W/conf" "$W/conf.avant"
printf '%s\n' survol-essai SCWACCESDETEST0123 "$SECRET" "un-mauvais-mot-de-passe-long" "un-mauvais-mot-de-passe-long" remi@exemple.test >"$W/terminal"
refuse "rien n'est changé" configurer
diff -r "$W/conf" "$W/conf.avant" || fail "un réglage raté a changé les secrets"
ok "mauvais mot de passe : les anciens réglages restent"

echo Suspended >"$W/versionnage"
S="$(regler "${CLE//0/1}")" || fail "reconfigurer : $S"
contient "$S" "Dépôt existant ouvert" "second réglage"
contient "$S" "ATTENTION : le versionnage" "versionnage coupé"
contient "$S" "ce n'est pas la clé en service" "mauvaise clé des notes"
ok "versionnage coupé et mauvaise clé des notes : dits"
regler >/dev/null

etape "Passage"
S="$(horsite passe)" || fail "passe : $S"
contient "$S" "Envoi hors site fait : 2025-12-01_033000" "passe"
[ ! -e "$W/execute" ] || fail "dashu.env a été exécuté"
[ ! -e "$W/etat/base" ] || fail "la base en clair est restée sur l'hôte"
[ "$(depot snapshots --json | jq 'length')" = 2 ] || fail "deux instantanés attendus"
if grep -rqaE "cours|secret-de-session|SMTP_HOST|CREATE TABLE" "$W/s3"; then fail "du clair est dans le stockage"; fi
if depot dump --tag base latest / | grep -qa "$CLE"; then fail "la clé des notes est partie hors site"; fi
ok "base et fichiers envoyés, chiffrés, sans la clé des notes"

avant="$(find "$W/s3" -type f | wc -l)"
nuit 2025-12-02 abcd1=cours cdef2=tp eeee3=nouveau
horsite passe >/dev/null || fail "deuxième nuit"
S="$(depot restore --tag fichiers --target "$W/verif" latest && ls "$W/verif")"
contient "$S" ee "le nouveau fichier"
[ $(($(find "$W/s3" -type f | wc -l) - avant)) -lt 12 ] || fail "la deuxième nuit a tout renvoyé"
ok "deuxième nuit : seul le nouveau part"

etape "Jamais deux passages à la fois"
sed -i 's/verrouiller 3600/verrouiller 1/' "$W/dashu-horsite"
exec 8>"$W/etat/verrou"
flock 8
refuse "un autre passage est en cours" passe
exec 8>&-
ok "le second s'arrête"

etape "Refus"
echo "x" >>"$W/ct/var/backups/dashu/dashu-2025-12-02_033000.db"
touch -d "2025-12-02 03:30:00 UTC" "$W/ct/var/backups/dashu/dashu-2025-12-02_033000.db"
sed -i 's/SQLite format 3/SQLite abimee!!/' "$W/ct/var/backups/dashu/dashu-2025-12-02_033000.db"
touch -d "2025-12-02 03:30:00 UTC" "$W/ct/var/backups/dashu/dashu-2025-12-02_033000.db"
refuse "la base copiée n'est pas saine" passe
nuit 2025-12-03 abcd1=cours
rm -r "$W/ct/var/backups/dashu-fichiers/fichiers-2025-12-03_033000"
refuse "pas d'instantané des fichiers" passe
ln -s /etc "$W/ct/var/backups/dashu-fichiers/fichiers-2025-12-03_033000"
refuse "lien symbolique" passe
date -d "2025-12-05 05:00:00 UTC" +%s >"$W/maintenant"
refuse "plus de 36 heures" passe
# Le mtime ne compte pas : seul le nom date une copie.
touch -d "2025-12-05 03:30:00 UTC" "$W/ct/var/backups/dashu/"*
refuse "plus de 36 heures" passe
touch "$W/sans-conteneur"
refuse "introuvable" passe
rm "$W/sans-conteneur"
ok "base abîmée, fichiers absents, lien symbolique, sauvegarde locale vieille, conteneur absent"
nuit 2025-12-06 abcd1=cours
printf '%s' "${CLE//0/2}" >"$W/ct/var/lib/dashu/cle-notes"
refuse "la clé des notes en service n'est pas celle confirmée" passe
[ "$(cut -d' ' -f2 "$W/etat/envoye")" = 2025-12-06_033000 ] || fail "l'envoi devait quand même partir"
printf '%s\n' "${CLE//0/2}" >"$W/terminal"
horsite cle >/dev/null || fail "confirmer la nouvelle clé"
horsite passe >/dev/null || fail "après la nouvelle clé"
ok "clé des notes changée : l'envoi part, et l'échec le dit"

etape "Conteneur compromis"
nuit 2025-12-06 abcd1=cours
avec() { # avec <constante> <valeur> <texte attendu> <arguments…>
  cp "$W/dashu-horsite" "$W/original"
  sed -i "s/^$1=[0-9]*/$1=$2/" "$W/dashu-horsite"
  refuse "${@:3}"
  mv "$W/original" "$W/dashu-horsite"
}
avec PLAFOND_BASE 100 "dépasse le plafond" passe
avec MARGE 999999999999999 "pas assez de place" passe
[ ! -e "$W/etat/base" ] || fail "la copie a commencé malgré le refus"
for x in /var/backups/dashu/dashu-2025-12-06_033000.db /etc/dashu/dashu.env /var/backups/dashu/secret; do
  echo "$x" >"$W/flux"
  refuse "$x dépasse la taille attendue" passe
done
echo /var/lib/dashu/cle-notes >"$W/flux"
refuse "la clé des notes en service n'est pas celle confirmée" passe
rm "$W/flux"
ok "base trop grosse, disque trop plein, flux sans fin : coupés"

cp "$W/ct/var/backups/dashu/dashu-2025-12-06_033000.db" "$W/ct/var/backups/dashu/dashu-2030-01-01_033000.db"
touch -d "2025-12-06 03:30:00 UTC" "$W/ct/var/backups/dashu/dashu-2030-01-01_033000.db"
refuse "datée du futur" passe
mv "$W/ct/var/backups/dashu/dashu-2030-01-01_033000.db" "$W/ct/var/backups/dashu/dashu-2025-13-45_033000.db"
refuse "date impossible" passe
rm "$W/ct/var/backups/dashu/dashu-2025-13-45_033000.db"
ok "un nom daté du futur, ou impossible, arrête tout"

avec UID_MIN 4000000000 "n'appartient pas au conteneur" passe
ok "un dossier qui n'est pas au conteneur est refusé"

etape "Restauration"
nuit 2025-12-07 abcd1=cours cdef2=tp
horsite passe >/dev/null
S="$(horsite restaurer "$W/retour")" || fail "restaurer : $S"
contient "$S" "Sauvegarde du 2025-12-07_033000 : base saine, 2 compte(s), 2 fichier(s)" "restaurer"
cmp "$W/retour/dashu-2025-12-07_033000.db" "$W/ct/var/backups/dashu/dashu-2025-12-07_033000.db" || fail "base différente"
diff -r "$W/retour/fichiers-2025-12-07_033000" "$W/ct/var/backups/dashu-fichiers/fichiers-2025-12-07_033000" || fail "fichiers différents"
diff "$W/retour/configuration/dashu.env" "$W/ct/etc/dashu/dashu.env" || fail "configuration différente"
[ "$(cat "$W/retour/configuration/secret")" = secret-de-session ] || fail "secret de session"
refuse "existe déjà" restaurer "$W/retour"
refuse "chemin complet" restaurer relatif
refuse "aucune sauvegarde hors site" restaurer "$W/rien" 0000000
ID="$(depot snapshots --json --tag base | jq -r 'sort_by(.time)[0].short_id')"
S="$(horsite restaurer "$W/ancien" "$ID")" || fail "restaurer une ancienne : $S"
contient "$S" "Sauvegarde du 2025-12-01_033000" "ancienne sauvegarde"
ok "la dernière et une ancienne, identiques à l'original ; rien n'est écrasé"

S="$(horsite essai)" || fail "essai : $S"
[ "$(cat "$W/etat/essaye")" = "$(cat "$W/maintenant")" ] || fail "essai non daté"
[ ! -e "$W/etat/essai" ] || fail "l'essai laisse la base en clair"
nuit 2025-12-08 abcd1=cours cdef2=tp
printf 'xx' >"$W/ct/var/backups/dashu-fichiers/fichiers-2025-12-08_033000/ab/abcd1"
horsite passe >/dev/null
refuse "manquent hors site" essai
# La base attend un fichier rangé ailleurs, ou remplacé par un lien.
nuit 2025-12-08 abcd1=cours cdef2=tp
mv "$W/ct/var/backups/dashu-fichiers/fichiers-2025-12-08_033000/ab" "$W/ct/var/backups/dashu-fichiers/fichiers-2025-12-08_033000/zz"
horsite passe >/dev/null
refuse "manquent hors site" essai
nuit 2025-12-08 abcd1=cours cdef2=tp
rm -r "$W/ct/var/backups/dashu-fichiers/fichiers-2025-12-08_033000/ab"
ln -s cd "$W/ct/var/backups/dashu-fichiers/fichiers-2025-12-08_033000/ab"
horsite passe >/dev/null
refuse "manquent hors site" essai
# restic rend moins que demandé : jamais « tous présents ».
nuit 2025-12-08 abcd1=cours cdef2=tp
horsite passe >/dev/null
cat >"$W/bin/restic" <<FIN
#!/usr/bin/env bash
"$(command -v restic)" "\$@" || exit
case "\$*" in *--include-file*) find "$W/etat/essai" -name abcd1 -delete ;; esac
FIN
chmod +x "$W/bin/restic"
refuse "n'a pas été restauré : abcd1" essai
rm "$W/bin/restic"
horsite essai >/dev/null || fail "essai après remise en ordre"
sqlite3 "$W/ct/var/backups/dashu/dashu-2025-12-08_033000.db" "INSERT INTO files VALUES ('../../etc/passwd', 1, 'x');"
horsite passe >/dev/null
refuse "3 fichier(s) dans la base, dont 2 seulement de forme attendue" essai
# Cinq passages la même nuit : seul le dernier reste, base et fichiers.
[ "$(depot snapshots --json | jq '[.[] | select(.time | startswith("2025-12-08"))] | length')" = 2 ] ||
  fail "un passage refait doit remplacer le précédent"
nuit 2025-12-09 abcd1=cours cdef2=tp
printf 'COURS' >"$W/ct/var/backups/dashu-fichiers/fichiers-2025-12-09_033000/ab/abcd1"
horsite passe >/dev/null
refuse "ne correspond pas à son empreinte" essai
ok "essai mensuel : réussi, puis fichier tronqué, déplacé, lié, non restauré, mal nommé et abîmé vus"

etape "Alerte"
nuit 2025-12-10 abcd1=cours
horsite passe >/dev/null
horsite surveiller || fail "surveiller sans raison"
[ "$(courriels)" = 0 ] || fail "un courriel sans raison"
echo $(($(date -d "2025-12-10 03:30:00 UTC" +%s) + 129600)) >"$W/maintenant"
horsite surveiller
[ "$(courriels)" = 0 ] || fail "alerte à 36 heures pile"
echo $(($(cat "$W/maintenant") + 1)) >"$W/maintenant"
touch "$W/sans-conteneur" # l'alerte part même sans le conteneur
horsite surveiller >/dev/null || fail "surveiller à plus de 36 heures"
[ "$(courriels)" = 1 ] || fail "pas d'alerte après 36 heures"
contient "$(cat "$W/message")" "plus de 36 heures" "message"
contient "$(cat "$W/message")" "To: <remi@exemple.test>" "destinataire"
contient "$(cat "$W/curl-config")" 'url = "smtp://smtp.exemple.test:587"' "relais"
contient "$(cat "$W/curl-config")" 'mail-from = "ne-pas-repondre@exemple.test"' "expéditeur"
contient "$(cat "$W/curl-config")" 'user = "relais@exemple.test:pa\"ss\\wd-smtp-de-test"' "mot de passe échappé"
absent "$(cat "$W/curl-arguments")" "wd-smtp" "mot de passe SMTP en argument"
contient "$(cat "$W/curl-arguments")" "--ssl-reqd" "chiffrement du courrier"
horsite surveiller
[ "$(courriels)" = 1 ] || fail "alerte répétée dans la journée"
touch "$W/etat-systemd/dashu-horsite.service"
horsite surveiller >/dev/null
[ "$(courriels)" = 2 ] || fail "une nouvelle raison doit repartir tout de suite"
echo $(($(cat "$W/maintenant") + 86400)) >"$W/maintenant"
touch "$W/courriel-en-panne"
refuse "n'est pas parti" surveiller
rm "$W/courriel-en-panne"
horsite surveiller >/dev/null
[ "$(courriels)" = 3 ] || fail "un courriel raté doit être retenté"
rm "$W/sans-conteneur" "$W/etat-systemd/dashu-horsite.service"
nuit 2026-01-25 abcd1=cours
horsite passe >/dev/null
horsite surveiller >/dev/null
contient "$(cat "$W/message")" "restauration d'essai réussie depuis plus de 40 jours" "essai trop vieux"
horsite essai >/dev/null
horsite surveiller
[ ! -e "$W/etat/alerte" ] || fail "l'alerte devait s'effacer"
ok "36 heures, échec, essai trop vieux, une fois par jour, relance si le courriel échoue"

etape "Rétention"
for i in $(seq 1 36); do
  nuit "$(date -d "2026-01-25 +$i days" +%F)" abcd1=cours "jour$i=contenu-du-jour-$i"
  horsite passe >/dev/null || fail "nuit $i"
done
S="$(depot snapshots --json --tag base | jq -r '.[].time' | sort)"
AGE=$((($(cat "$W/maintenant") - $(date -d "$(head -1 <<<"$S")" +%s)) / 86400))
NB="$(wc -l <<<"$S" | tr -d ' ')"
[[ "$NB" =~ ^1[6-9]$ ]] || fail "$NB sauvegardes gardées"
[ "$AGE" -ge 22 ] || fail "la plus vieille n'a que $AGE jours"
[ "$AGE" -le 28 ] || fail "la plus vieille a $AGE jours"
[ "$NB" = "$(depot snapshots --json --tag fichiers | jq length)" ] || fail "bases et fichiers dépareillés"
S="$(depot check --read-data 2>&1)" || fail "dépôt abîmé : $S"
ok "$NB sauvegardes, la plus vieille a $AGE jours, dépôt sain"
# Une panne de 20 jours, puis tous les fichiers supprimés : rien ne traîne.
nuit 2026-03-22
S="$(horsite passe)" || fail "nuit sans aucun fichier : $S"
for x in base fichiers; do
  S="$(depot snapshots --json --tag "$x" | jq -r '.[].time' | sort)"
  AGE=$((($(cat "$W/maintenant") - $(date -d "$(head -1 <<<"$S")" +%s)) / 86400))
  [ "$AGE" -le 28 ] || fail "après la panne, la plus vieille ($x) a $AGE jours"
  [ "$(tail -1 <<<"$S" | cut -c1-10)" = 2026-03-22 ] || fail "pas d'instantané $x du jour"
done
horsite essai >/dev/null || fail "essai sans aucun fichier"
ok "après 20 jours de panne et sans aucun fichier : 28 jours au plus"
paquet="$(find "$W/s3/survol-essai/data" -type f | head -1)"
chmod u+w "$paquet"
printf 'abime' | dd of="$paquet" conv=notrunc status=none
rm -rf "$W/etat/cache" "$W/etat/controle"
sed -i 's#--read-data-subset="[^"]*"#--read-data#' "$W/dashu-horsite"
if S="$(horsite passe)"; then fail "un paquet abîmé n'est pas vu"; fi
ok "un paquet abîmé dans le stockage fait échouer le contrôle"

etape "Installation"
preparer
nuit 2025-12-01 abcd1=cours
C=1111111111111111111111111111111111111111
sed -e "s#^export PATH=.*#export PATH=\"$W/bin:$PATH\"#" -e "s#^RACINE=.*#RACINE=$W/hote#" \
  "$HOTE/installer-horsite.sh" >"$W/installer"
cat >"$W/bin/curl" <<FIN
#!/usr/bin/env bash
while [ \$# -gt 1 ]; do [ "\$1" != -o ] || o="\$2"; shift; done
case "\$1" in
  https://raw.githubusercontent.com/moreauremi/dashu/$C/deploy/hote/dashu-horsite)
    printf '#!/bin/sh\necho "horsite \$*" >>$W/horsite.log\nmkdir -p $W/hote/etc/dashu-horsite\necho x >$W/hote/etc/dashu-horsite/depot\n' >"\$o" ;;
  https://raw.githubusercontent.com/moreauremi/dashu/$C/*) cp "$ICI/\${1#*/$C/}" "\$o" ;;
  *) exit 22 ;;
esac
FIN
installer_refuse() { if bash "$W/installer" "$@" >/dev/null 2>&1; then fail "installer accepte « $* »"; fi; }
installer_refuse
installer_refuse --commit v1
installer_refuse --commit "${C}1"
installer_refuse --commit "$C" --autre
[ ! -e "$W/hote" ] || fail "un refus a installé quelque chose"
S="$(bash "$W/installer" --commit "$C" 2>&1)" || fail "installer : $S"
[ "$(find "$W/hote/etc/systemd/system" -type f | wc -l | tr -d ' ')" = 6 ] || fail "six unités attendues"
contient "$(cat "$W/systemctl.log")" "enable --now dashu-horsite.timer dashu-horsite-essai.timer dashu-horsite-surveille.timer" "minuteries"
bash "$W/installer" --commit "$C" >/dev/null
[ "$(cat "$W/horsite.log")" = "horsite configurer" ] || fail "relancé, il ne doit pas redemander les secrets"
: >"$W/systemctl.log"
touch "$W/sans-conteneur"
S="$(bash "$W/installer" --commit "$C")"
contient "$S" "minuteries éteintes" "machine neuve"
absent "$(cat "$W/systemctl.log")" "enable" "machine neuve"
ok "commit exigé, réglages gardés, minuteries éteintes sur une machine neuve"

printf '\nsauvegarde hors site : ok (%s vérifications)\n' "$N"
