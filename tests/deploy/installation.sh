#!/usr/bin/env bash
# Test de deploy/lxc/install.sh et de dashu-update, lancé par la CI sur une
# machine jetable, en root, avec l'archive que la CI vient de construire :
#
#   sudo bash tests/deploy/installation.sh dashu-x86_64-linux.tar.gz
#
# 1. Installation avec les questions (dans un terminal simulé, tests/deploy/repondre.py) :
#    accès local, fichiers. Le script affiche l'adresse et le code
#    d'installation ; le premier lancement se fait comme dans un navigateur
#    (code, puis compte), et dashu se relance.
# 2. Connexion avec ce compte ; ancienne forme du script relancée : la
#    configuration et la base ne bougent pas.
# 3. dashu-update : « déjà à jour », archive abîmée refusée, nouvelle version
#    installée, version qui ne démarre pas remplacée par la précédente ;
#    puis --commit (section update-commit) : autre commit refusé, format
#    invalide et mode sources refusés, bon commit installé, sans option comme avant.
# 4. Menu du script relancé : changer le mot de passe.
#
# Les versions sont servies par un petit serveur HTTP local
# (DASHU_TELECHARGEMENT), comme les publie la CI : archive et SHA256SUMS.
# À ne pas lancer sur une vraie machine : le test installe dashu pour de bon.
set -euo pipefail

ICI="$(cd "$(dirname "$0")/../.." && pwd)"
INSTALL="$ICI/deploy/lxc/install.sh"
ARCHIVE="$(realpath "${1:?usage : installation.sh <archive dashu-<arch>-linux.tar.gz>}")"
[ "$(id -u)" -eq 0 ] || {
  echo "à lancer en root, sur une machine jetable" >&2
  exit 1
}
case "$(uname -m)" in x86_64) ARCH=x86_64 ;; *) ARCH=aarch64 ;; esac
NOM="dashu-$ARCH-linux.tar.gz"
EMAIL=essai@example.test
MDP="un mot de passe d'essai"
MDP2="un autre mot de passe"
MDP3="un troisième mot de passe"

TMP="$(mktemp -d)"
DEPOT="$TMP/depot"
mkdir -p "$DEPOT"
python3 -m http.server 8765 --bind 127.0.0.1 --directory "$DEPOT" >/dev/null 2>&1 &
SERVEUR=$!
trap 'kill $SERVEUR 2>/dev/null || true; rm -rf "$TMP"' EXIT
export DASHU_TELECHARGEMENT=http://127.0.0.1:8765

fail() {
  echo "ÉCHEC : $*" >&2
  journalctl -u dashu -n 20 --no-pager >&2 || true
  exit 1
}
etape() { printf '\n----- %s\n' "$*"; }

# Publie une archive dans le faux dépôt, avec son empreinte.
publier() {
  cp "$1" "$DEPOT/$NOM"
  (cd "$DEPOT" && sha256sum "$NOM" >SHA256SUMS)
}

# Archive dont le binaire est un petit script : il répond « dashu <version> »
# à `dashu version` et, sauf s'il doit échouer, lance le vrai binaire.
archive_modifiee() { # archive_modifiee <version> <démarre: oui|non> <sortie>
  local d="$TMP/modif"
  rm -rf "$d" && mkdir -p "$d"
  tar -xzf "$ARCHIVE" -C "$d"
  # Une seule fois : ensuite, ce binaire tourne (on ne remplace pas un
  # programme en cours d'exécution).
  [ -x /opt/dashu-essai-reel ] || install -m 755 "$d/dashu/dashu" /opt/dashu-essai-reel
  if [ "$2" = oui ]; then
    printf '#!/bin/sh\n[ "$1" = version ] && { echo "dashu %s"; exit 0; }\nexec /opt/dashu-essai-reel "$@"\n' "$1" >"$d/dashu/dashu"
  else
    printf '#!/bin/sh\n[ "$1" = version ] && { echo "dashu %s"; exit 0; }\n[ "$1" = backup ] && exec /opt/dashu-essai-reel "$@"\nexit 1\n' "$1" >"$d/dashu/dashu"
  fi
  chmod 755 "$d/dashu/dashu"
  tar -czf "$3" -C "$d" dashu
}

# Connexion par le formulaire, avec son jeton CSRF : 303 vers / si c'est bon.
connexion() { # connexion <email> <mot de passe>
  local jar="$TMP/cookies" csrf code
  rm -f "$jar"
  csrf="$(curl -fsS -c "$jar" http://127.0.0.1:3000/login | grep -o 'name="_csrf" value="[^"]*"' | cut -d'"' -f4)"
  [ -n "$csrf" ] || fail "pas de jeton CSRF sur /login"
  code="$(curl -s -o /dev/null -w '%{http_code}' -b "$jar" -c "$jar" \
    --data-urlencode "_csrf=$csrf" --data-urlencode "email=$1" --data-urlencode "password=$2" \
    http://127.0.0.1:3000/login)"
  [ "$code" = 303 ]
}

# Premier lancement, comme dans un navigateur : le code, puis le compte.
premier_lancement() { # premier_lancement <code> <email> <mot de passe>
  local jar="$TMP/setup" csrf code
  rm -f "$jar"
  csrf="$(curl -fsS -c "$jar" -b "$jar" http://127.0.0.1:3000/setup | grep -o 'name="_csrf" value="[^"]*"' | cut -d'"' -f4)"
  [ -n "$csrf" ] || fail "pas de jeton CSRF sur /setup"
  code="$(curl -s -o /dev/null -w '%{http_code}' -b "$jar" -c "$jar" \
    --data-urlencode "_csrf=$csrf" --data-urlencode "code=$1" http://127.0.0.1:3000/setup/code)"
  [ "$code" = 303 ] || fail "code d'installation refusé ($code)"
  csrf="$(curl -fsS -c "$jar" -b "$jar" http://127.0.0.1:3000/setup | grep -o 'name="_csrf" value="[^"]*"' | cut -d'"' -f4)"
  code="$(curl -s -o "$TMP/setup.html" -w '%{http_code}' -b "$jar" -c "$jar" \
    --data-urlencode "_csrf=$csrf" --data-urlencode "email=$2" \
    --data-urlencode "password=$3" --data-urlencode "password2=$3" http://127.0.0.1:3000/setup)"
  [ "$code" = 200 ] || {
    cat "$TMP/setup.html"
    fail "premier lancement ($code)"
  }
  grep -q "C'est prêt" "$TMP/setup.html" || fail "pas de page de fin"
  # dashu se relance : il cesse de répondre un instant, puis revient.
  sleep 3
  for _ in $(seq 1 20); do
    curl -fsS --max-time 2 http://127.0.0.1:3000/health >/dev/null 2>&1 && return 0
    sleep 1
  done
  fail "dashu ne répond plus après la relance"
}

# Répond aux questions du script comme une personne au clavier : chaque
# réponse part quand sa question est affichée (le mot de passe, donc, une
# fois l'écho coupé). Le script tourne dans un terminal simulé
# (tests/deploy/repondre.py) ; une question imprévue fait échouer le test.
repondre() { # repondre <journal> <réponses…>
  local journal="$1" code=0
  shift
  python3 "$ICI/tests/deploy/repondre.py" "$journal" "$@" -- bash "$INSTALL" || code=$?
  if [ "$code" != 0 ]; then
    sed 's/\x1b\[[0-9;]*m//g' "$journal" | tail -40
    fail "le script s'est arrêté en erreur ($code)"
  fi
}

publier "$ARCHIVE"
VERSION="$(tar -xzOf "$ARCHIVE" dashu/dashu >"$TMP/bin" && chmod +x "$TMP/bin" && "$TMP/bin" version)"
echo "Version essayée : $VERSION"

etape "1. Installation avec les questions"
# Accès 1 (réseau local), fichiers oui, conversions non. Le compte se crée
# ensuite dans le navigateur, avec le code affiché à la fin. La session
# annonce une langue que la machine n'a pas, comme souvent en SSH sur un
# conteneur neuf : le script ne doit pas laisser apt ni perl s'en plaindre.
LANG=xx_XX.UTF-8 repondre "$TMP/installation.log" 1 o n
if grep -qE 'Setting locale failed|Cannot set LC_' "$TMP/installation.log"; then
  fail "avertissements de langue pendant l'installation"
fi
sed 's/\x1b\[[0-9;]*m//g' "$TMP/installation.log" | tail -25
grep -q "C'est prêt" "$TMP/installation.log" || fail "pas de résumé final"
CODE="$(sed 's/\x1b\[[0-9;]*m//g' "$TMP/installation.log" | grep -oE '[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}' | tail -1)"
[ -n "$CODE" ] || fail "le code d'installation n'est pas affiché"
[ "$(curl -fsS http://127.0.0.1:3000/health)" = ok ] || fail "/health"
[ "$(curl -s -o /dev/null -w '%{redirect_url}' http://127.0.0.1:3000/)" = http://127.0.0.1:3000/setup ] ||
  fail "sans compte, l'accueil doit mener à /setup"
if grep -q '^ALLOWED_EMAILS=' /etc/dashu/dashu.env; then fail "ALLOWED_EMAILS écrit sans email"; fi

# Changer l'accès avant d'avoir créé le compte : dashu redémarre, son code
# change, et le menu donne tout de suite le nouveau.
repondre "$TMP/menu-acces.log" 2 1 6
NOUVEAU="$(sed 's/\x1b\[[0-9;]*m//g' "$TMP/menu-acces.log" | grep -oE '[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}-[2-9A-HJ-NP-Z]{4}' | tail -1)"
[ -n "$NOUVEAU" ] || fail "le menu ne redonne pas le code"
[ "$NOUVEAU" != "$CODE" ] || fail "le menu redonne l'ancien code après le redémarrage"
CODE="$NOUVEAU"
premier_lancement "$CODE" "$EMAIL" "$MDP"
[ "$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:3000/setup)" = 404 ] || fail "/setup après l'installation"
[ "$(sqlite3 /var/lib/dashu/dashu.db "SELECT is_admin FROM users WHERE email = '$EMAIL'")" = 1 ] ||
  fail "le compte n'est pas administrateur"
[ "$(dashu version)" = "$VERSION" ] || fail "version installée : $(dashu version)"
[ "$(stat -c '%a %U %G' /etc/dashu/dashu.env)" = "640 root dashu" ] || fail "droits de dashu.env"
grep -qx 'BIND_ADDR=0.0.0.0:3000' /etc/dashu/dashu.env || fail "accès local : BIND_ADDR"
grep -qx 'FILES_DIR=/srv/dashu/fichiers' /etc/dashu/dashu.env || fail "fichiers non activés"
systemctl is-active --quiet dashu-worker || fail "service de conversion arrêté"
systemctl is-enabled --quiet dashu-backup.timer || fail "sauvegarde nocturne non programmée"
[ "$(cat /etc/dashu/source)" = binaire ] || fail "mode de mise à jour"
# Page Confidentialité : « journaux techniques : 14 jours ».
grep -qx 'MaxRetentionSec=14day' /etc/systemd/journald.conf.d/dashu.conf || fail "durée des journaux (journald) non réglée par install.sh"
# Clé des notes : créée par dashu au premier démarrage, lisible par lui seul,
# copiée dans /var/backups/dashu-cle (root seul ; dashu-backup le refait
# chaque nuit, voir tests/deploy/cle-notes.sh).
[ "$(stat -c '%a %U' /var/lib/dashu/cle-notes)" = "600 dashu" ] || fail "clé des notes absente ou mal protégée"
# install.sh l'a déjà copiée, sans attendre la nuit.
cmp -s /var/lib/dashu/cle-notes /var/backups/dashu-cle/cle-notes || fail "install.sh ne copie pas la clé des notes"
[ "$(stat -c '%a %U' /var/backups/dashu-cle/cle-notes)" = "600 root" ] || fail "copie de la clé mal protégée"
[ "$(stat -c '%a %U' /var/backups/dashu-cle)" = "700 root" ] || fail "dossier des copies de la clé ouvert"
for s in dashu-update dashu-backup dashu-restore dashu-cle-notes dashu-admin dashu-compte dashu-quota dashu-tools dashu-validation; do
  [ -x "/usr/local/sbin/$s" ] || fail "$s non installé"
done
# dashu-validation, comme l'agent de l'hôte le lance : dépôt (octets sur
# l'entrée standard), lecture, annulation, puis plus rien à lire.
VID=abababababababababababababababab
printf '{"v":1,"genre":"enregistrement","id":"%s"}' "$VID" |
  dashu-validation deposer "$VID" "$(($(date +%s) + 600))" >/dev/null || fail "dashu-validation deposer"
[ "$(dashu-validation lire "$VID")" = attente ] || fail "dashu-validation lire"
dashu-validation annuler "$VID" >/dev/null || fail "dashu-validation annuler"
if dashu-validation lire "$VID" >/dev/null 2>&1; then fail "dashu-validation lit une demande annulée"; fi
[ "$(grep -cF '# PATH ajouté par dashu' /root/.bashrc)" = 1 ] || fail "PATH de root non ajouté (ou doublé) dans /root/.bashrc"
[ -f /opt/dashu/share/deploy/hermes/SKILL.md ] || fail "fichiers d'Hermès absents de /opt/dashu/share"
# Sortie lue en entier : un grep -q dans le tube couperait dashu-admin
# (écriture refusée), et pipefail compterait l'échec.
STATUT="$(dashu-admin status)"
grep -qF "version : ${VERSION#dashu }" <<<"$STATUT" || fail "dashu-admin status : $STATUT"

etape "2. Connexion, puis relance sans question"
connexion "$EMAIL" "$MDP" || fail "connexion avec le compte créé"
if connexion "$EMAIL" "mauvais mot de passe"; then fail "un mauvais mot de passe passe"; fi
AVANT="$(sha256sum /etc/dashu/dashu.env)"
bash "$INSTALL" "$EMAIL" http://exemple.invalid >/dev/null
[ "$(sha256sum /etc/dashu/dashu.env)" = "$AVANT" ] || fail "la relance a modifié dashu.env"
connexion "$EMAIL" "$MDP" || fail "connexion après la relance"

etape "3. Mises à jour"
dashu-update | tee "$TMP/maj.log"
grep -q "Déjà à jour" "$TMP/maj.log" || fail "même version : « déjà à jour » attendu"

# Archive abîmée (empreinte d'une autre) : refusée, rien ne change.
archive_modifiee "9.9.9 essai" oui "$TMP/nouvelle.tar.gz"
publier "$ARCHIVE"
cp "$TMP/nouvelle.tar.gz" "$DEPOT/$NOM"
if dashu-update >"$TMP/maj.log" 2>&1; then fail "une archive abîmée est passée"; fi
grep -q "ne correspond pas à son empreinte" "$TMP/maj.log" || fail "message de l'archive abîmée"
[ "$(dashu version)" = "$VERSION" ] || fail "la version a changé malgré l'archive abîmée"

# Nouvelle version : installée, notée, dashu répond ; le réglage de journald
# (retiré d'abord) revient.
rm -f /etc/systemd/journald.conf.d/dashu.conf
publier "$TMP/nouvelle.tar.gz"
dashu-update | tee "$TMP/maj.log"
grep -q "Mise à jour terminée" "$TMP/maj.log" || fail "mise à jour"
[ "$(dashu version)" = "dashu 9.9.9 essai" ] || fail "nouvelle version non installée"
[ "$(cat /etc/dashu/deployed-commit)" = essai ] || fail "deployed-commit"
grep -qx 'MaxRetentionSec=14day' /etc/systemd/journald.conf.d/dashu.conf || fail "durée des journaux (journald) non remise par dashu-update"
connexion "$EMAIL" "$MDP" || fail "connexion après la mise à jour"

# Version qui ne démarre pas : retour à la précédente, base comprise.
archive_modifiee "9.9.10 casse" non "$TMP/casse.tar.gz"
publier "$TMP/casse.tar.gz"
if dashu-update >"$TMP/maj.log" 2>&1; then fail "une version qui ne démarre pas est restée"; fi
grep -q "retour à la précédente" "$TMP/maj.log" || fail "pas de retour arrière"
grep -q "L'ancienne version répond de nouveau" "$TMP/maj.log" || fail "dashu-update ne dit pas que l'ancienne version répond"
[ "$(dashu version)" = "dashu 9.9.9 essai" ] || fail "ancienne version non remise"
[ "$(curl -fsS http://127.0.0.1:3000/health)" = ok ] || fail "/health après le retour arrière"
connexion "$EMAIL" "$MDP" || fail "connexion après le retour arrière"

etape "3 bis. dashu-update --commit (section update-commit)"
C1=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
C2=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
# Le canal porte le commit C1 ; Rémi avait validé C2 : refus, rien n'est installé.
archive_modifiee "9.9.11 $C1" oui "$TMP/c1.tar.gz"
publier "$TMP/c1.tar.gz"
AVANT_SHA="$(sha256sum /usr/local/bin/dashu)"
CODE=0
dashu-update --commit "$C2" >"$TMP/maj.log" 2>&1 || CODE=$?
[ "$CODE" = 1 ] || fail "--commit d'un autre commit : code 1 attendu, reçu $CODE"
grep -qF "a changé ($C1 au lieu de $C2) : rien n'est installé" "$TMP/maj.log" || fail "message du refus : $(cat "$TMP/maj.log")"
[ "$(sha256sum /usr/local/bin/dashu)" = "$AVANT_SHA" ] || fail "le binaire a changé malgré le refus"
[ "$(dashu version)" = "dashu 9.9.9 essai" ] || fail "la version a changé malgré le refus"
[ "$(cat /etc/dashu/deployed-commit)" = essai ] || fail "deployed-commit a changé malgré le refus"
# Un format invalide est refusé avant tout téléchargement.
for mauvais in v1 "${C1:0:12}" "${C1^^}" "${C1}0"; do
  if dashu-update --commit "$mauvais" >"$TMP/maj.log" 2>&1; then fail "--commit « $mauvais » accepté"; fi
  [ "$(dashu version)" = "dashu 9.9.9 essai" ] || fail "--commit « $mauvais » : la version a changé"
done
# Une faute de frappe sur l'option ne doit jamais installer sans le contrôle.
if dashu-update --comit "$C1" >"$TMP/maj.log" 2>&1; then fail "option inconnue acceptée"; fi
[ "$(dashu version)" = "dashu 9.9.9 essai" ] || fail "option inconnue : la version a changé"
# Mode sources : l'option est refusée, sans rien toucher.
echo sources >/etc/dashu/source
CODE=0
dashu-update --commit "$C1" >"$TMP/maj.log" 2>&1 || CODE=$?
echo binaire >/etc/dashu/source
[ "$CODE" = 1 ] || fail "mode sources : code 1 attendu, reçu $CODE"
grep -qF -- "--commit n'existe qu'en mode binaire" "$TMP/maj.log" || fail "mode sources : message : $(cat "$TMP/maj.log")"
[ "$(dashu version)" = "dashu 9.9.9 essai" ] || fail "mode sources : la version a changé"
# Le bon commit : installé.
dashu-update --commit "$C1" | tee "$TMP/maj.log"
grep -q "Mise à jour terminée" "$TMP/maj.log" || fail "--commit du bon commit : pas de mise à jour"
[ "$(dashu version)" = "dashu 9.9.11 $C1" ] || fail "--commit : version non installée"
[ "$(cat /etc/dashu/deployed-commit)" = "$C1" ] || fail "--commit : deployed-commit"
connexion "$EMAIL" "$MDP" || fail "connexion après dashu-update --commit"
# Déjà en service : « déjà à jour », code 0.
dashu-update --commit "$C1" | tee "$TMP/maj.log"
grep -q "Déjà à jour" "$TMP/maj.log" || fail "--commit du commit en service : « déjà à jour » attendu"
# Sans l'option : comme avant.
archive_modifiee "9.9.12 $C2" oui "$TMP/c2.tar.gz"
publier "$TMP/c2.tar.gz"
dashu-update | tee "$TMP/maj.log"
[ "$(dashu version)" = "dashu 9.9.12 $C2" ] || fail "sans --commit : version non installée"
connexion "$EMAIL" "$MDP" || fail "connexion après dashu-update sans option"

etape "3 ter. Restauration, puis retour à la version précédente (README, « Sauvegardes et restauration »)"
# Le vrai dashu-backup et le vrai dashu-restore, avec la clé des notes et le service. Le « second disque » des
# fichiers est ici un tmpfs. Un mot de passe changé après la sauvegarde sert de témoin : la restauration le remet.
changer_mdp() { # changer_mdp <mot de passe>
  # shellcheck disable=SC2016 # $0 est celui de sh -c : l'adresse, donnée en dernier
  printf '%s\n' "$1" | runuser -u dashu -- sh -c 'set -a; . /etc/dashu/dashu.env; exec /usr/local/bin/dashu set-password "$0"' "$EMAIL" >/dev/null 2>&1
}
mountpoint -q /var/backups/dashu-fichiers || { install -d /var/backups/dashu-fichiers && mount -t tmpfs tmpfs /var/backups/dashu-fichiers; }
CLE_AVANT="$(cat /var/lib/dashu/cle-notes)"
printf "fichier d'essai\n" >/srv/dashu/fichiers/zz-essai && chown dashu:dashu /srv/dashu/fichiers/zz-essai
dashu-backup >"$TMP/sauvegarde.log" 2>&1 || { cat "$TMP/sauvegarde.log"; fail "dashu-backup"; }
SAUV="$(find /var/backups/dashu -maxdepth 1 -name 'dashu-*.db' -printf '%f\n' | sort | tail -1)"
[ -n "$SAUV" ] || fail "dashu-backup n'a pas écrit de sauvegarde"
STAMP="${SAUV#dashu-}"
[ -d "/var/backups/dashu-fichiers/fichiers-${STAMP%.db}" ] || fail "dashu-backup n'a pas copié les fichiers avec la base ($SAUV)"
changer_mdp "$MDP3" || fail "mot de passe changé après la sauvegarde"
rm -f /srv/dashu/fichiers/zz-essai
sleep 1
dashu-restore "$SAUV" >"$TMP/restauration.log" 2>&1 || { cat "$TMP/restauration.log"; fail "dashu-restore"; }
grep -q "Restauration terminée" "$TMP/restauration.log" || fail "dashu-restore ne conclut pas"
connexion "$EMAIL" "$MDP" || fail "après la restauration : l'ancien mot de passe doit revenir"
if connexion "$EMAIL" "$MDP3"; then fail "après la restauration : le mot de passe d'après la sauvegarde passe encore"; fi
[ "$(cat /srv/dashu/fichiers/zz-essai 2>/dev/null)" = "fichier d'essai" ] || fail "après la restauration : le fichier supprimé n'est pas revenu"
[ "$(cat /var/lib/dashu/cle-notes)" = "$CLE_AVANT" ] || fail "la restauration a changé la clé des notes"
ls /var/backups/dashu/avant-restauration-*.db >/dev/null 2>&1 || fail "pas de copie avant-restauration"
# Retour à la version précédente après une mise à jour réussie : l'ancien binaire (dashu.prev) d'abord, puis la base
# d'avant la mise à jour (avant-maj-*). Dans l'autre ordre, la nouvelle version remonterait la base.
[ "$(/usr/local/bin/dashu.prev version)" = "dashu 9.9.11 $C1" ] || fail "dashu.prev n'est pas la version d'avant la dernière mise à jour"
AM="$(find /var/backups/dashu -maxdepth 1 -name 'avant-maj-*.db' -printf '%f\n' | sort | tail -1)"
[ -n "$AM" ] || fail "pas d'instantané avant-maj"
sleep 1
changer_mdp "$MDP3" || fail "mot de passe changé après la mise à jour"
# Les commandes du README, mot pour mot : le test et la marche à suivre ne divergent pas.
grep -qF 'install -m 755 /usr/local/bin/dashu.prev /usr/local/bin/dashu' "$ICI/docs/SAUVEGARDES.md" || fail "README : retour, première commande"
grep -qF "dashu-restore \"\$(ls /var/backups/dashu | grep '^avant-maj-' | tail -1)\"" "$ICI/docs/SAUVEGARDES.md" || fail "README : retour, deuxième commande"
install -m 755 /usr/local/bin/dashu.prev /usr/local/bin/dashu
dashu-restore "$AM" >"$TMP/retour.log" 2>&1 || { cat "$TMP/retour.log"; fail "retour à la version précédente"; }
[ "$(dashu version)" = "dashu 9.9.11 $C1" ] || fail "retour : version $(dashu version)"
connexion "$EMAIL" "$MDP" || fail "après le retour : l'ancien mot de passe doit revenir"
if connexion "$EMAIL" "$MDP3"; then fail "après le retour : le mot de passe d'après la mise à jour passe encore"; fi
[ "$(curl -fsS http://127.0.0.1:3000/health)" = ok ] || fail "/health après le retour"
rm -f /srv/dashu/fichiers/zz-essai

etape "4. Menu : changer le mot de passe"
repondre "$TMP/menu.log" 5 "$EMAIL" "$MDP2" "$MDP2" 6
if grep -qF "$MDP2" "$TMP/menu.log"; then fail "le nouveau mot de passe s'est affiché"; fi
connexion "$EMAIL" "$MDP2" || fail "connexion avec le nouveau mot de passe"
if connexion "$EMAIL" "$MDP"; then fail "l'ancien mot de passe marche encore"; fi

echo
echo "Installation et mises à jour : tout est bon."
