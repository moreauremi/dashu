#!/usr/bin/env bash
# Test de deploy/memoire (la mémoire de Claude sur son propre conteneur).
#
#   bash tests/deploy/memoire.sh                          partie statique
#   sudo bash tests/deploy/memoire.sh --archive <archive>  + installation pour de vrai
#
# Partie statique, lancée partout (CI job `rust`, poste de travail) : règles de
# chemins (tests/deploy/chemins.sh), `bash -n`, bits d'exécution dans git,
# unités systemd (`systemd-analyze verify` quand il existe), contenu attendu
# des unités et de install.sh, memoire-admin (commande forcée de l'atelier : six
# actions, refus du reste, avec de faux systemctl et journalctl), et le script
# de sauvegarde du vault (liens
# durs d'une nuit à l'autre, aucun lien symbolique suivi) dans un dossier
# temporaire.
#
# Partie statique aussi : memoire-modele (installation du modèle de vecteurs
# depuis une fausse release en file://, release absente, empreinte fausse,
# réinstallation sans téléchargement, une seule ligne MEMOIRE_MODELE).
#
# Partie complète (CI job `binaires`, en root, sur une machine jetable, avec
# l'archive que la CI vient de construire) : install.sh sans Tailscale, /health,
# le service n'écoute que sur 127.0.0.1:3100, trois jetons, MCP (initialize,
# ecrire puis lire, pinned refusé, portées), écritures dans le bac à sable
# (renommer, archiver, relevé de quota, dépôt d'un run), memoire-epingler,
# sauvegarde (dossier à root) vérifiée, restauration, puis
# memoire-update : déjà à jour, archive abîmée, nouvelle version, version qui
# ne démarre pas (retour arrière) ; unités systemd reposées et release du
# modèle absente sans échec. À ne pas lancer sur une vraie machine :
# le test installe la mémoire pour de bon.
#
# Les versions sont servies par un petit serveur HTTP local
# (DASHU_TELECHARGEMENT), comme les publie la CI : archive et SHA256SUMS.
# Aucun jeton n'est affiché.
set -euo pipefail

ICI="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ICI"
ARCHIVE=""
while [ $# -gt 0 ]; do
  case "$1" in
    --archive) ARCHIVE="$(realpath "${2:?--archive <fichier>}")" && shift ;;
    *) echo "option inconnue : $1" >&2; exit 2 ;;
  esac
  shift
done

fail() { echo "ÉCHEC : $*" >&2; exit 1; }
etape() { printf '\n----- %s\n' "$*"; }

# ====================================================================
# Partie statique
# ====================================================================

etape "Statique : chemins des commandes"
bash tests/deploy/chemins.sh

etape "Statique : syntaxe et bits d'exécution"
SCRIPTS=(deploy/memoire/install.sh deploy/memoire/memoire-update deploy/memoire/memoire-backup
  deploy/memoire/memoire-restore deploy/memoire/memoire-jeton deploy/memoire/memoire-epingler
  deploy/memoire/memoire-admin deploy/memoire/memoire-modele)
UNITES=(deploy/memoire/memoire.service deploy/memoire/memoire-backup.service
  deploy/memoire/memoire-backup.timer deploy/memoire/hardening.conf)
for s in "${SCRIPTS[@]}"; do
  [ -f "$s" ] || fail "$s manque"
  bash -n "$s" || fail "$s : erreur de syntaxe"
  head -1 "$s" | grep -q '^#!/usr/bin/env bash' || fail "$s : première ligne"
  grep -q '^set -euo pipefail' "$s" || fail "$s : pas de « set -euo pipefail »"
done
for u in "${UNITES[@]}"; do [ -f "$u" ] || fail "$u manque"; done
if git rev-parse --git-dir >/dev/null 2>&1; then
  for s in "${SCRIPTS[@]}"; do
    [ "$(git ls-files -s "$s" | cut -c1-6)" = 100755 ] || fail "$s n'est pas exécutable dans git (git update-index --chmod=+x)"
  done
  for u in "${UNITES[@]}"; do
    [ "$(git ls-files -s "$u" | cut -c1-6)" = 100644 ] || fail "$u ne doit pas être exécutable"
  done
fi

etape "Statique : unités systemd"
grep -qxF 'User=memoire' deploy/memoire/memoire.service || fail "memoire.service : User=memoire"
grep -qxF 'Group=memoire' deploy/memoire/memoire.service || fail "memoire.service : Group=memoire"
grep -qxF 'EnvironmentFile=/etc/memoire/memoire.env' deploy/memoire/memoire.service || fail "memoire.service : EnvironmentFile"
grep -qxF 'ExecStart=/usr/local/bin/dashu memoire' deploy/memoire/memoire.service || fail "memoire.service : ExecStart"
grep -qxF 'Restart=on-failure' deploy/memoire/memoire.service || fail "memoire.service : Restart=on-failure"
grep -qxF 'MemoryMax=1536M' deploy/memoire/memoire.service || fail "memoire.service : MemoryMax=1536M"
grep -qxF 'MemoryHigh=1280M' deploy/memoire/memoire.service || fail "memoire.service : MemoryHigh=1280M"
grep -qxF 'ReadWritePaths=/var/lib/memoire /srv/memoire/vault /srv/memoire/runs -/srv/memoire/comptes' deploy/memoire/hardening.conf ||
  fail "hardening.conf : ReadWritePaths doit être exactement l'index, le vault, les runs et les locataires"
for o in NoNewPrivileges=yes ProtectSystem=strict ProtectHome=yes PrivateTmp=yes RestrictSUIDSGID=yes \
  PrivateDevices=yes ProtectKernelTunables=yes ProtectKernelModules=yes ProtectControlGroups=yes \
  SystemCallFilter=@system-service SystemCallErrorNumber=EPERM IPAddressDeny=any IPAddressAllow=localhost UMask=0027; do
  grep -qxF "$o" deploy/memoire/hardening.conf || fail "hardening.conf : $o"
done
grep -qxF 'OnCalendar=*-*-* 03:45' deploy/memoire/memoire-backup.timer || fail "memoire-backup.timer : 03:45"
grep -qxF 'Persistent=true' deploy/memoire/memoire-backup.timer || fail "memoire-backup.timer : Persistent=true"
grep -qxF 'ExecStart=/usr/local/sbin/memoire-backup' deploy/memoire/memoire-backup.service || fail "memoire-backup.service : ExecStart"
if command -v systemd-analyze >/dev/null 2>&1; then
  VERIF="$(mktemp -d)"
  cp deploy/memoire/memoire.service deploy/memoire/memoire-backup.service deploy/memoire/memoire-backup.timer "$VERIF/"
  SORTIE_VERIF="$(cd "$VERIF" && systemd-analyze verify --man=no ./memoire.service ./memoire-backup.service ./memoire-backup.timer 2>&1 || true)"
  rm -rf "$VERIF"
  # Hors du serveur, ni le binaire, ni les scripts, ni l'utilisateur memoire
  # n'existent : ces plaintes-là ne sont pas des erreurs d'unité. On ne
  # retient que les erreurs d'écriture de l'unité elle-même.
  if grep -qiE 'unknown (key|section|lvalue)|invalid|failed to parse|missing .=.|outside of section|bad unit' <<<"$SORTIE_VERIF"; then
    fail "systemd-analyze verify : $SORTIE_VERIF"
  fi
  echo "systemd-analyze verify : ok"
else
  echo "systemd-analyze absent : unités seulement lues"
fi

etape "Statique : update-commit, arguments refusés avant toute action"
# --commit veut 40 caractères hexadécimaux en minuscules ; toute autre option
# est refusée (code 2), sans toucher à rien : ces refus passent avant le
# contrôle de root et avant tout téléchargement.
C40=0123456789abcdef0123456789abcdef01234567
for s in deploy/memoire/memoire-update deploy/lxc/dashu-update; do
  for arg in "--commit" "--commit v1" "--commit ${C40:0:39}" "--commit ${C40}0" "--commit ${C40^^}" \
    "--commit ${C40:0:39}g" "--comit $C40" "$C40"; do
    CODE=0
    # shellcheck disable=SC2086 # le découpage de $arg en mots est voulu
    SORTIE="$(bash "$s" $arg 2>&1 </dev/null)" || CODE=$?
    [ "$CODE" = 2 ] || fail "$s $arg : code 2 attendu, reçu $CODE : $SORTIE"
  done
done
echo "memoire-update et dashu-update : --commit mal formé et options inconnues refusés (code 2)"

etape "Statique : install.sh"
INSTALL=deploy/memoire/install.sh
grep -q -- '--archive' "$INSTALL" || fail "install.sh : option --archive"
grep -q -- '--sans-tailscale' "$INSTALL" || fail "install.sh : option --sans-tailscale"
grep -q 'tailscale up --hostname memoire' "$INSTALL" || fail "install.sh : tailscale up --hostname memoire"
grep -q 'tailscale serve --bg 3100' "$INSTALL" || fail "install.sh : tailscale serve --bg 3100"
if grep -v '^[[:space:]]*#' "$INSTALL" | grep -qi 'funnel\|cloudflared'; then
  fail "install.sh : la mémoire ne doit jamais être publiée hors du tailnet (Funnel, Cloudflare)"
fi
grep -q 'sha256sum -c' "$INSTALL" || fail "install.sh : l'empreinte SHA-256 n'est plus vérifiée"
grep -q 'sha256sum -c' deploy/memoire/memoire-update || fail "memoire-update : l'empreinte SHA-256 n'est plus vérifiée"
grep -q 'memoire-maintenance.lock' deploy/memoire/memoire-update || fail "memoire-update : verrou de maintenance"
grep -q 'memoire-maintenance.lock' deploy/memoire/memoire-restore || fail "memoire-restore : verrou de maintenance"
# Le durcissement n'est jamais retiré en silence : le service qui ne démarre
# pas arrête l'installation, il ne perd pas son bac à sable.
if grep -v '^[[:space:]]*#' "$INSTALL" | grep -q 'rm .*hardening.conf'; then
  fail "install.sh : retire hardening.conf (le durcissement doit rester, avec une erreur claire)"
fi
grep -q 'journalctl -u memoire' "$INSTALL" || fail "install.sh : pas d'indication du journal quand le service ne démarre pas"
# Sauvegardes : à root, copie sans suivre de lien, refus d'un instantané lien.
grep -q 'install -d -o root -g root -m 700 /var/backups/memoire' "$INSTALL" || fail "install.sh : /var/backups/memoire doit être à root (0700)"
grep -q -- '--safe-links' deploy/memoire/memoire-backup || fail "memoire-backup : rsync sans --safe-links"
grep -q 'cp -P' deploy/memoire/memoire-backup || fail "memoire-backup : la copie de l'index doit se faire sans suivre de lien (cp -P)"
for s in memoire-backup memoire-update memoire-restore; do
  if grep -v '^[[:space:]]*#' "deploy/memoire/$s" | grep -qE 'rsync .*(-[a-zA-Z]*[LK][a-zA-Z]*|--copy-links|--keep-dirlinks)( |$)'; then
    fail "$s : rsync suit les liens symboliques (-L, -K)"
  fi
done
grep -q -- '-L "\$FILE"' deploy/memoire/memoire-restore || fail "memoire-restore : un instantané lien symbolique doit être refusé"
grep -q -- '-L "\$snap"' deploy/memoire/memoire-update || fail "memoire-update : un instantané lien symbolique doit être refusé"
# Pas de secret dans le fichier d'environnement que le script écrit.
if sed -n '/^ecrire_configuration/,/^}/p' "$INSTALL" | grep -qiE 'token|secret|password|mem_'; then
  fail "install.sh : un secret dans memoire.env ?"
fi

etape "Statique : modèle de vecteurs (memoire-modele)"
MODELE=deploy/memoire/memoire-modele
# Une seule source d'empreintes : le fichier du binaire, copié dans l'archive.
if grep -v '^[[:space:]]*#' "$MODELE" deploy/memoire/memoire-update | grep -qE '[0-9a-f]{64}'; then
  fail "une empreinte SHA-256 est écrite en dur dans memoire-modele ou memoire-update"
fi
grep -q 'cp src/memoire/vecteurs/modele.sha256 paquet-memoire/dashu/' .github/workflows/ci.yml ||
  fail "ci.yml : l'archive dashu-memoire doit porter modele.sha256"
# Deux archives : dashu (sans vecteurs, serveur web) et dashu-memoire (avec).
grep -q 'memoire.sh --archive "dashu-memoire-' .github/workflows/ci.yml ||
  fail "ci.yml : memoire.sh doit essayer l'archive dashu-memoire"
grep -q 'verifier paquet-memoire/dashu/dashu oui' .github/workflows/ci.yml &&
  grep -q 'verifier paquet/dashu/dashu non' .github/workflows/ci.yml ||
  fail "ci.yml : les options de chaque archive ne sont pas contrôlées"
grep -q 'NAME="dashu-memoire-\$ARCH-linux.tar.gz"' deploy/memoire/memoire-update ||
  fail "memoire-update doit télécharger dashu-memoire"
grep -q 'nom="dashu-memoire-\$ARCH-linux.tar.gz"' deploy/memoire/install.sh ||
  fail "install.sh doit télécharger dashu-memoire"
grep -q 'NAME="dashu-\$ARCH-linux.tar.gz"' deploy/lxc/dashu-update ||
  fail "dashu-update doit rester sur l'archive dashu"
grep -qF "installer_modele \"\$WORK/dashu\"" deploy/memoire/memoire-update || fail "memoire-update n'installe pas le modèle"
grep -q 'systemctl daemon-reload' deploy/memoire/memoire-update || fail "memoire-update ne recharge pas les unités (daemon-reload)"
# La révision du script est celle de la release (modele.yml) et des empreintes.
REV_YML="$(sed -n 's/^  REVISION: \([0-9a-f]\{40\}\)$/\1/p' .github/workflows/modele.yml)"
REV_SCRIPT="$(sed -n 's/^REV=\([0-9a-f]\{8\}\)$/\1/p' "$MODELE")"
[ -n "$REV_SCRIPT" ] || fail "memoire-modele : pas de REV=<8 hexadécimaux>"
[ "$REV_SCRIPT" = "${REV_YML:0:8}" ] || fail "memoire-modele : REV=$REV_SCRIPT, modele.yml : ${REV_YML:0:8}"
grep -q "révision $REV_YML" src/memoire/vecteurs/modele.sha256 || fail "modele.sha256 ne parle pas de la révision $REV_YML"
# HTTPS seulement (redirections comprises), --fail, jamais un script téléchargé exécuté.
grep -qF -- "--proto '=https' --proto-redir '=https'" "$MODELE" || fail "memoire-modele : HTTPS seulement"
grep -q 'curl -fsSL' "$MODELE" || fail "memoire-modele : curl sans --fail"
if grep -v '^[[:space:]]*#' "$MODELE" | grep -qE '\| *(ba)?sh|github_token|GH_TOKEN|Authorization'; then
  fail "memoire-modele : script exécuté depuis le réseau ou jeton"
fi
# Pour de vrai, sans root ni réseau : une fausse release dans un dossier
# (file://), le modèle et memoire.env dans un dossier temporaire.
TMP="$(mktemp -d)"
mkdir -p "$TMP/release" "$TMP/fausse"
printf '{"model_type":"bert"}\n' >"$TMP/release/config.json"
printf '{"version":"1.0"}\n' >"$TMP/release/tokenizer.json"
head -c 4096 /dev/urandom >"$TMP/release/model.safetensors"
cp "$TMP/release/"* "$TMP/fausse/"
echo "abîmé" >>"$TMP/fausse/model.safetensors"
{
  echo "# Empreintes de la fausse release, révision $REV_YML."
  (cd "$TMP/release" && sha256sum config.json tokenizer.json model.safetensors)
} >"$TMP/modele.sha256"
printf 'DATABASE_URL=sqlite:///var/lib/memoire/index.db\nMEMOIRE_VAULT=/srv/memoire/vault\nMEMOIRE_RUNS=/srv/memoire/runs\n' >"$TMP/memoire.env"
chmod 640 "$TMP/memoire.env"
DEST="$TMP/modele/$REV_SCRIPT"
modele() { # modele <dossier de la release> [empreintes] : code de memoire-modele, sortie dans $TMP/sortie
  local code=0
  MEMOIRE_MODELE_URL="file://$1" MEMOIRE_MODELE_RACINE="$TMP/modele" MEMOIRE_ENV_FILE="$TMP/memoire.env" \
    bash "$MODELE" "${2:-$TMP/modele.sha256}" >"$TMP/sortie" 2>&1 || code=$?
  return "$code"
}
lignes_modele() { grep -c '^MEMOIRE_MODELE=' "$TMP/memoire.env" || true; }
# Un modèle valide déjà réglé (révision précédente) : il reste tant que la
# nouvelle n'est pas installée.
mkdir -p "$TMP/modele/ancienne"
echo "MEMOIRE_MODELE=$TMP/modele/ancienne" >>"$TMP/memoire.env"
ENV_AVANT="$(cat "$TMP/memoire.env")"
# Release absente.
if modele "$TMP/absente"; then fail "memoire-modele : release absente acceptée"; fi
grep -q 'introuvable' "$TMP/sortie" || fail "release absente : message : $(cat "$TMP/sortie")"
[ ! -e "$DEST" ] || fail "release absente : un modèle est installé"
[ "$(cat "$TMP/memoire.env")" = "$ENV_AVANT" ] || fail "release absente : memoire.env a changé"
[ -d "$TMP/modele/ancienne" ] || fail "release absente : l'ancien modèle est effacé"
[ -z "$(find "$TMP/modele" -name '*.partiel')" ] || fail "release absente : un téléchargement partiel est resté"
# Empreinte fausse.
if modele "$TMP/fausse"; then fail "memoire-modele : empreinte fausse acceptée"; fi
grep -q 'ne correspond pas à son empreinte' "$TMP/sortie" || fail "empreinte fausse : message : $(cat "$TMP/sortie")"
[ ! -e "$DEST" ] || fail "empreinte fausse : un modèle est installé"
[ "$(cat "$TMP/memoire.env")" = "$ENV_AVANT" ] || fail "empreinte fausse : memoire.env a changé"
[ -z "$(find "$TMP/modele" -name '*.partiel')" ] || fail "empreinte fausse : un téléchargement partiel est resté"
# Empreintes illisibles (TODO) ou absentes : rien ne se télécharge.
sed 's/^[0-9a-f]\{64\}  model/TODO  model/' "$TMP/modele.sha256" >"$TMP/todo.sha256"
if modele "$TMP/release" "$TMP/todo.sha256"; then fail "memoire-modele : empreinte TODO acceptée"; fi
if modele "$TMP/release" "$TMP/inexistant.sha256"; then fail "memoire-modele : sans empreintes, accepté"; fi
[ ! -e "$DEST" ] || fail "empreintes illisibles : un modèle est installé"
# Installation : le modèle à sa place, lisible par le service, une seule
# ligne MEMOIRE_MODELE, les autres lignes et les droits gardés, l'ancienne
# révision effacée.
modele "$TMP/release" || fail "memoire-modele : installation : $(cat "$TMP/sortie")"
(cd "$DEST" && sha256sum --check --strict --quiet "$TMP/modele.sha256") || fail "installation : fichiers du modèle"
[ "$(stat -c %a "$DEST")" = 755 ] || fail "installation : dossier du modèle illisible (droits $(stat -c %a "$DEST"))"
[ "$(stat -c %a "$DEST/model.safetensors")" = 644 ] || fail "installation : poids illisibles"
[ "$(lignes_modele)" = 1 ] || fail "installation : $(lignes_modele) lignes MEMOIRE_MODELE"
grep -qxF "MEMOIRE_MODELE=$DEST" "$TMP/memoire.env" || fail "installation : MEMOIRE_MODELE : $(cat "$TMP/memoire.env")"
grep -qxF 'MEMOIRE_RUNS=/srv/memoire/runs' "$TMP/memoire.env" || fail "installation : une ligne de memoire.env est perdue"
[ "$(stat -c %a "$TMP/memoire.env")" = 640 ] || fail "installation : droits de memoire.env changés"
[ "$(find "$TMP/modele" -mindepth 1 -maxdepth 1)" = "$DEST" ] || fail "installation : autre chose que $REV_SCRIPT dans le dossier des modèles"
# Réinstallation : rien ne se télécharge (la release a disparu), rien ne change.
INODE="$(stat -c %i "$DEST/model.safetensors")"
ENV_APRES="$(cat "$TMP/memoire.env")"
modele "$TMP/absente" || fail "memoire-modele : réinstallation : $(cat "$TMP/sortie")"
grep -q 'déjà en place' "$TMP/sortie" || fail "réinstallation : message : $(cat "$TMP/sortie")"
[ "$(stat -c %i "$DEST/model.safetensors")" = "$INODE" ] || fail "réinstallation : le modèle a été retéléchargé"
[ "$(cat "$TMP/memoire.env")" = "$ENV_APRES" ] || fail "réinstallation : memoire.env a changé"
# Un fichier abîmé sur place : retéléchargé ; une ligne MEMOIRE_MODELE en
# double : ramenée à une.
echo "abîmé" >>"$DEST/config.json"
echo "MEMOIRE_MODELE=/ailleurs" >>"$TMP/memoire.env"
modele "$TMP/release" || fail "memoire-modele : réparation : $(cat "$TMP/sortie")"
(cd "$DEST" && sha256sum --check --strict --quiet "$TMP/modele.sha256") || fail "réparation : fichiers du modèle"
[ "$(cat "$TMP/memoire.env")" = "$ENV_APRES" ] || fail "réparation : memoire.env : $(cat "$TMP/memoire.env")"
rm -rf "$TMP"
# memoire-update : installer_modele ne lance memoire-modele que si
# MEMOIRE_VECTEURS=oui ; un memoire.env qui a MEMOIRE_MODELE sans la variable
# est migré (une seule fois). Faux memoire-modele : il note son lancement.
mkdir -p "$TMP/arch/deploy/memoire"
printf '#!/bin/bash\necho lance >>"%s/lancements"\n' "$TMP" >"$TMP/arch/deploy/memoire/memoire-modele"
eval "$(sed -n '/^installer_modele() {/,/^}/p' deploy/memoire/memoire-update)"
export MEMOIRE_ENV_FILE="$TMP/vecteurs.env"
lancements() { { cat "$TMP/lancements" 2>/dev/null || true; } | wc -l; }
rm -f "$TMP/lancements"

printf 'MEMOIRE_VAULT=/srv/memoire/vault\n' >"$MEMOIRE_ENV_FILE"
installer_modele "$TMP/arch" >"$TMP/sortie"
[ "$(lancements)" = 0 ] || fail "sans MEMOIRE_VECTEURS : memoire-modele lancé"
grep -q 'non activée' "$TMP/sortie" || fail "sans MEMOIRE_VECTEURS : pas de message"
[ "$(cat "$MEMOIRE_ENV_FILE")" = 'MEMOIRE_VAULT=/srv/memoire/vault' ] || fail "sans MEMOIRE_VECTEURS : memoire.env modifié"

echo MEMOIRE_VECTEURS=oui >>"$MEMOIRE_ENV_FILE"
installer_modele "$TMP/arch" >"$TMP/sortie"
[ "$(lancements)" = 1 ] || fail "MEMOIRE_VECTEURS=oui : memoire-modele non lancé"

printf 'MEMOIRE_VECTEURS=non\n' >"$MEMOIRE_ENV_FILE"
installer_modele "$TMP/arch" >"$TMP/sortie"
[ "$(lancements)" = 1 ] || fail "MEMOIRE_VECTEURS=non : memoire-modele lancé"

printf 'MEMOIRE_VAULT=/v\nMEMOIRE_MODELE=/opt/memoire/modele/x\n' >"$MEMOIRE_ENV_FILE"
installer_modele "$TMP/arch" >"$TMP/sortie"
[ "$(grep -c '^MEMOIRE_VECTEURS=oui$' "$MEMOIRE_ENV_FILE")" = 1 ] || fail "migration : MEMOIRE_VECTEURS=oui non ajouté"
[ "$(lancements)" = 2 ] || fail "migration : memoire-modele non lancé"
installer_modele "$TMP/arch" >"$TMP/sortie"
[ "$(grep -c '^MEMOIRE_VECTEURS=' "$MEMOIRE_ENV_FILE")" = 1 ] || fail "migration : ligne doublée"
unset MEMOIRE_ENV_FILE
echo "memoire-update : MEMOIRE_VECTEURS ok"

echo "memoire-modele : ok"

etape "Statique : memoire-admin (commande forcée de l'atelier)"
# De faux systemctl, journalctl, systemd-run, curl, memoire-update et
# memoire-backup, en tête du PATH, notent leurs arguments : on vérifie ce que
# memoire-admin lance, sans rien toucher sur la machine.
ADMIN=deploy/memoire/memoire-admin
ADM="$(mktemp -d)"
mkdir -p "$ADM/bin"
# memoire-admin met les chemins du système en tête du PATH : une copie sans
# cette ligne (et seulement elle) laisse passer les faux programmes.
grep -c '^export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:\$PATH"$' "$ADMIN" | grep -qx 1 ||
  fail "memoire-admin : le PATH doit commencer par les chemins du système, comme dashu-admin"
sed '/^export PATH=/d' "$ADMIN" >"$ADM/memoire-admin"
ADMIN_COPIE="$ADM/memoire-admin"
for faux in systemctl journalctl systemd-run curl memoire-update memoire-backup; do
  printf '#!/bin/sh\necho "%s $*" >>"$ADMIN_JOURNAL"\n' "$faux" >"$ADM/bin/$faux"
  chmod +x "$ADM/bin/$faux"
done
# `curl` répond « ok » à /health ; `systemctl is-active` répond « inactive ».
printf '#!/bin/sh\necho "curl $*" >>"$ADMIN_JOURNAL"\necho ok\n' >"$ADM/bin/curl"
printf '#!/bin/sh\necho "systemctl $*" >>"$ADMIN_JOURNAL"\ncase "$1" in is-active) echo inactive; exit 3 ;; esac\n' >"$ADM/bin/systemctl"
export ADMIN_JOURNAL="$ADM/journal"
# admin <commande> : lance memoire-admin comme sshd (SSH_ORIGINAL_COMMAND),
# avec les faux en tête du PATH.
admin() { : >"$ADMIN_JOURNAL"; SSH_ORIGINAL_COMMAND="$1" PATH="$ADM/bin:$PATH" bash "$ADMIN_COPIE" >"$ADM/sortie" 2>"$ADM/erreur"; }
# Permis : l'action est reconnue et lance la bonne commande.
admin status || fail "memoire-admin status refusé : $(cat "$ADM/erreur")"
grep -qxF 'santé : ok' "$ADM/sortie" || fail "memoire-admin status : pas de santé"
grep -qF 'systemctl is-active memoire' "$ADMIN_JOURNAL" || fail "memoire-admin status : pas de systemctl is-active memoire"
admin logs || fail "memoire-admin logs refusé : $(cat "$ADM/erreur")"
grep -qxF 'journalctl -u memoire -n 50 --no-pager -o short-iso' "$ADMIN_JOURNAL" || fail "memoire-admin logs : 50 lignes par défaut : $(cat "$ADMIN_JOURNAL")"
admin "logs 7" || fail "memoire-admin logs 7 refusé : $(cat "$ADM/erreur")"
grep -qxF 'journalctl -u memoire -n 7 --no-pager -o short-iso' "$ADMIN_JOURNAL" || fail "memoire-admin logs 7 : $(cat "$ADMIN_JOURNAL")"
admin "logs 500" || fail "memoire-admin logs 500 refusé"
admin restart || fail "memoire-admin restart refusé : $(cat "$ADM/erreur")"
grep -qxF 'systemctl restart memoire' "$ADMIN_JOURNAL" || fail "memoire-admin restart : $(cat "$ADMIN_JOURNAL")"
admin update || fail "memoire-admin update refusé : $(cat "$ADM/erreur")"
grep -qF 'systemd-run --quiet --collect --unit=memoire-update' "$ADMIN_JOURNAL" || fail "memoire-admin update : pas de systemd-run : $(cat "$ADMIN_JOURNAL")"
grep -qF '/usr/local/sbin/memoire-update' "$ADMIN_JOURNAL" || fail "memoire-admin update : memoire-update non lancé"
admin update-status || fail "memoire-admin update-status refusé : $(cat "$ADM/erreur")"
grep -qxF 'aucune mise à jour en cours' "$ADM/sortie" || fail "memoire-admin update-status : $(cat "$ADM/sortie")"
admin backup || fail "memoire-admin backup refusé : $(cat "$ADM/erreur")"
grep -qxF 'systemctl start memoire-backup.service' "$ADMIN_JOURNAL" || fail "memoire-admin backup : $(cat "$ADMIN_JOURNAL")"
# Sans SSH_ORIGINAL_COMMAND, les arguments servent (essai à la main).
: >"$ADMIN_JOURNAL"
(unset SSH_ORIGINAL_COMMAND; PATH="$ADM/bin:$PATH" bash "$ADMIN_COPIE" restart >/dev/null 2>&1) || fail "memoire-admin restart (argument) refusé"
# Refusé : message sur stderr, code non nul, et rien de lancé.
refuse() { # refuse <demande> : code 2, stderr non vide, journal vide
  local code=0
  admin "$1" || code=$?
  [ "$code" -ne 0 ] || fail "memoire-admin a accepté : « $1 »"
  [ "$code" -eq 2 ] || fail "memoire-admin « $1 » : code $code au lieu de 2"
  [ -s "$ADM/erreur" ] || fail "memoire-admin « $1 » : pas de message sur stderr"
  [ ! -s "$ADM/sortie" ] || fail "memoire-admin « $1 » : sortie standard non vide"
  [ ! -s "$ADMIN_JOURNAL" ] || fail "memoire-admin « $1 » a lancé : $(cat "$ADMIN_JOURNAL")"
}
for demande in 'epingler x' 'epingler' 'jeton creer x' 'jeton liste' 'restore' 'reindexer' 'status; id' \
  'status && id' 'status | cat' 'status > /tmp/x' 'status `id`' 'logs 99999999' 'logs 0' 'logs 501' 'logs -1' \
  'logs abc' 'logs 5 6' 'status x' 'restart now' 'update --force' 'backup tout' '$(id)' '${IFS}' \
  'STATUS' 'status
id' '' ' ' 'ls' '-h' '../status' "status'"; do
  refuse "$demande"
done
# Aucune de ces six actions ne passe par un shell : ni eval, ni bash -c dans le script.
if grep -v '^[[:space:]]*#' "$ADMIN" | grep -qE '(^|[^a-z_])eval( |$)|bash -c|sh -c'; then
  fail "memoire-admin : eval ou shell -c"
fi
# Le script ne nomme ni épingle, ni jeton, ni restauration : il n'a aucun chemin vers eux.
if grep -v '^[[:space:]]*#' "$ADMIN" | grep -qE 'memoire-(epingler|jeton|restore)|reindex'; then
  fail "memoire-admin appelle epingler, jeton, restore ou reindexer"
fi
rm -rf "$ADM"
unset ADMIN_JOURNAL
echo "memoire-admin : ok"

etape "Statique : instantanés du vault (memoire-backup vault)"
if command -v rsync >/dev/null 2>&1; then
  TMP="$(mktemp -d)"
  export MEMOIRE_VAULT_DIR="$TMP/vault" MEMOIRE_BACKUP_DIR="$TMP/sauvegardes"
  mkdir -p "$MEMOIRE_VAULT_DIR/reference" "$MEMOIRE_VAULT_DIR/lost+found" "$MEMOIRE_BACKUP_DIR"
  inode() { ls -i "$1" | awk '{print $1}'; }
  echo "un" >"$MEMOIRE_VAULT_DIR/reference/a.md"
  echo "x" >"$MEMOIRE_VAULT_DIR/lost+found/x"
  bash deploy/memoire/memoire-backup vault 2026-12-01_034500 >/dev/null
  N1="$MEMOIRE_BACKUP_DIR/vault-2026-12-01_034500"
  [ -f "$N1/reference/a.md" ] || fail "la note n'est pas dans le premier instantané"
  [ ! -e "$N1/lost+found" ] || fail "lost+found a été copié"
  echo "deux" >"$MEMOIRE_VAULT_DIR/reference/b.md"
  bash deploy/memoire/memoire-backup vault 2026-12-02_034500 >/dev/null
  N2="$MEMOIRE_BACKUP_DIR/vault-2026-12-02_034500"
  [ "$(inode "$N1/reference/a.md")" = "$(inode "$N2/reference/a.md")" ] || fail "fichier inchangé recopié (pas de lien dur)"
  [ -f "$N2/reference/b.md" ] && [ ! -f "$N1/reference/b.md" ] || fail "le nouveau fichier est mal rangé"
  # Un lien symbolique dans le vault (vers un fichier du serveur, absolu ou
  # relatif) n'est jamais suivi : son contenu n'arrive pas dans l'instantané.
  echo "secret du serveur" >"$TMP/hors-vault.txt"
  ln -s "$TMP/hors-vault.txt" "$MEMOIRE_VAULT_DIR/reference/lien-absolu.md"
  ln -s "../../hors-vault.txt" "$MEMOIRE_VAULT_DIR/reference/lien-relatif.md"
  bash deploy/memoire/memoire-backup vault 2026-12-03_034500 >/dev/null
  N3="$MEMOIRE_BACKUP_DIR/vault-2026-12-03_034500"
  if grep -rqF "secret du serveur" "$N3"; then fail "un lien symbolique du vault a été suivi par la sauvegarde"; fi
  [ ! -e "$N3/reference/lien-absolu.md" ] || fail "un lien qui sort du vault est dans l'instantané"
  rm -f "$MEMOIRE_VAULT_DIR/reference/lien-absolu.md" "$MEMOIRE_VAULT_DIR/reference/lien-relatif.md"
  # Un dossier de sauvegardes qui est un lien : refusé.
  ln -s "$MEMOIRE_BACKUP_DIR" "$TMP/lien-sauvegardes"
  if MEMOIRE_BACKUP_DIR="$TMP/lien-sauvegardes" bash deploy/memoire/memoire-backup vault 2026-12-04_034500 >/dev/null 2>&1; then
    fail "un dossier de sauvegardes en lien symbolique a été accepté"
  fi
  [ -z "$(find "$MEMOIRE_BACKUP_DIR" -name '*.partiel')" ] || fail "un instantané partiel est resté"
  if bash deploy/memoire/memoire-backup vault pas-un-horodatage 2>/dev/null; then fail "horodatage invalide accepté"; fi
  # Les locataires (SPEC « Cycle de vie », exigence 15) : un instantané des
  # vaults sans index ni runs, 30 jours de garde, et la restauration d'un seul
  # locataire sans toucher aux autres ni à principal.
  export MEMOIRE_COMPTES_DIR="$TMP/comptes" MEMOIRE_LOCK="$TMP/verrou"
  LA=0123456789abcdef
  LB=fedcba9876543210
  mkdir -p "$MEMOIRE_COMPTES_DIR/$LA/vault/user" "$MEMOIRE_COMPTES_DIR/$LA/runs" "$MEMOIRE_COMPTES_DIR/$LB/vault/user"
  echo "a1" >"$MEMOIRE_COMPTES_DIR/$LA/vault/user/a.md"
  echo "b1" >"$MEMOIRE_COMPTES_DIR/$LB/vault/user/b.md"
  echo "index" >"$MEMOIRE_COMPTES_DIR/$LA/index.db"
  echo "wal" >"$MEMOIRE_COMPTES_DIR/$LA/index.db-wal"
  bash deploy/memoire/memoire-backup comptes 2026-12-01_034500 >/dev/null
  C1="$MEMOIRE_BACKUP_DIR/comptes-2026-12-01_034500"
  [ -f "$C1/$LA/vault/user/a.md" ] && [ -f "$C1/$LB/vault/user/b.md" ] || fail "les vaults des locataires ne sont pas dans l'instantané"
  [ ! -e "$C1/$LA/index.db" ] && [ ! -e "$C1/$LA/index.db-wal" ] && [ ! -e "$C1/$LA/runs" ] || fail "l'index ou les runs d'un locataire sont dans l'instantané"
  # Taille différente : dans la même seconde, rsync jugerait b.md inchangé
  # (même taille, même date) et le lierait à la nuit d'avant.
  echo "b2, modifiée" >"$MEMOIRE_COMPTES_DIR/$LB/vault/user/b.md"
  bash deploy/memoire/memoire-backup comptes 2026-12-02_034500 >/dev/null
  C2="$MEMOIRE_BACKUP_DIR/comptes-2026-12-02_034500"
  [ "$(inode "$C1/$LA/vault/user/a.md")" = "$(inode "$C2/$LA/vault/user/a.md")" ] || fail "comptes : fichier inchangé recopié (pas de lien dur)"
  [ "$(cat "$C1/$LB/vault/user/b.md")" = b1 ] && [ "$(cat "$C2/$LB/vault/user/b.md")" = "b2, modifiée" ] || fail "comptes : les nuits se mélangent"
  # Garde de 30 jours : un instantané plus vieux (et une copie « avant
  # restauration ») disparaît, un de 29 jours reste.
  mkdir -p "$MEMOIRE_BACKUP_DIR/comptes-2026-10-01_034500" "$MEMOIRE_BACKUP_DIR/comptes-avant-restauration-2026-10-01_034500" "$MEMOIRE_BACKUP_DIR/comptes-2026-11-01_034500"
  touch -d '31 days ago' "$MEMOIRE_BACKUP_DIR/comptes-2026-10-01_034500" "$MEMOIRE_BACKUP_DIR/comptes-avant-restauration-2026-10-01_034500"
  touch -d '29 days ago' "$MEMOIRE_BACKUP_DIR/comptes-2026-11-01_034500"
  bash deploy/memoire/memoire-backup comptes 2026-12-03_034500 >/dev/null
  [ ! -e "$MEMOIRE_BACKUP_DIR/comptes-2026-10-01_034500" ] && [ ! -e "$MEMOIRE_BACKUP_DIR/comptes-avant-restauration-2026-10-01_034500" ] ||
    fail "comptes : un instantané de plus de 30 jours est resté"
  [ -d "$MEMOIRE_BACKUP_DIR/comptes-2026-11-01_034500" ] && [ -d "$C1" ] || fail "comptes : un instantané récent a été effacé"
  if bash deploy/memoire/memoire-backup comptes pas-un-horodatage 2>/dev/null; then fail "comptes : horodatage invalide accepté"; fi

  # Restauration d'un seul locataire, avec de faux systemctl, runuser, curl,
  # id (root), install et chown (l'utilisateur memoire n'existe pas ici).
  REEL_INSTALL="$(command -v install)"
  FAUX="$TMP/faux"
  mkdir -p "$FAUX"
  for faux in systemctl runuser; do
    printf '#!/bin/sh\necho "%s $*" >>"%s/journal"\n' "$faux" "$FAUX" >"$FAUX/$faux"
  done
  printf '#!/bin/sh\nexit 0\n' >"$FAUX/curl"
  printf '#!/bin/sh\nexit 0\n' >"$FAUX/chown"
  printf '#!/bin/sh\n[ "$1" = -u ] && echo 0 || echo root\n' >"$FAUX/id"
  printf '#!/usr/bin/env bash\na=(); while [ $# -gt 0 ]; do case "$1" in -o|-g) shift 2 ;; *) a+=("$1"); shift ;; esac; done\nexec %s "${a[@]}"\n' "$REEL_INSTALL" >"$FAUX/install"
  chmod +x "$FAUX"/*
  # Comme pour memoire-admin : sans la ligne qui met les chemins du système en
  # tête du PATH, pour que les faux passent devant les vrais.
  sed '/^export PATH=/d' deploy/memoire/memoire-restore >"$TMP/memoire-restore"
  restaurer() { PATH="$FAUX:$PATH" bash "$TMP/memoire-restore" "$@"; }
  mkdir -p "$MEMOIRE_VAULT_DIR/user"
  echo "principal" >"$MEMOIRE_VAULT_DIR/user/p.md"
  echo "a2, modifiée" >"$MEMOIRE_COMPTES_DIR/$LA/vault/user/a.md"
  echo "neuve" >"$MEMOIRE_COMPTES_DIR/$LA/vault/user/nouvelle.md"
  echo "b3" >"$MEMOIRE_COMPTES_DIR/$LB/vault/user/b.md"
  # Refus : principal, identifiants et horodatages invalides, sauvegarde absente,
  # instantané en lien symbolique ; rien n'est touché.
  for mauvais in principal ../x 0123456789ABCDEF 0123456789abcde; do
    if restaurer --locataire "$mauvais" 2026-12-01_034500 >/dev/null 2>&1; then fail "restauration d'un locataire invalide : $mauvais"; fi
  done
  if restaurer --locataire "$LA" pas-un-horodatage >/dev/null 2>&1; then fail "restauration : horodatage invalide accepté"; fi
  if restaurer --locataire "$LA" 2030-01-01_000000 >/dev/null 2>&1; then fail "restauration : sauvegarde absente acceptée"; fi
  ln -s "$C1" "$MEMOIRE_BACKUP_DIR/comptes-2026-12-09_034500"
  if restaurer --locataire "$LA" 2026-12-09_034500 >/dev/null 2>&1; then fail "restauration : instantané en lien symbolique accepté"; fi
  rm "$MEMOIRE_BACKUP_DIR/comptes-2026-12-09_034500"
  [ "$(cat "$MEMOIRE_COMPTES_DIR/$LA/vault/user/a.md")" = "a2, modifiée" ] || fail "un refus a touché au locataire"
  [ ! -e "$FAUX/journal" ] || fail "un refus a arrêté le service"
  restaurer --locataire "$LA" >"$TMP/liste.log"
  grep -q '2026-12-02_034500' "$TMP/liste.log" && grep -q '2026-12-01_034500' "$TMP/liste.log" || fail "la liste des sauvegardes du locataire est incomplète"
  restaurer --locataire "$LA" 2026-12-01_034500 >"$TMP/restauration.log" || fail "restauration d'un locataire : $(cat "$TMP/restauration.log")"
  [ "$(cat "$MEMOIRE_COMPTES_DIR/$LA/vault/user/a.md")" = a1 ] || fail "la note du locataire n'est pas revenue"
  [ ! -e "$MEMOIRE_COMPTES_DIR/$LA/vault/user/nouvelle.md" ] || fail "une note écrite depuis est restée"
  [ ! -e "$MEMOIRE_COMPTES_DIR/$LA/index.db" ] && [ ! -e "$MEMOIRE_COMPTES_DIR/$LA/index.db-wal" ] || fail "l'ancien index est resté"
  [ "$(cat "$MEMOIRE_COMPTES_DIR/$LB/vault/user/b.md")" = b3 ] || fail "la restauration a touché un autre locataire"
  [ "$(cat "$MEMOIRE_VAULT_DIR/user/p.md")" = principal ] || fail "la restauration a touché principal"
  grep -qxF 'systemctl stop memoire' "$FAUX/journal" && grep -qxF 'systemctl start memoire' "$FAUX/journal" || fail "le service n'a pas été arrêté puis relancé"
  grep -q "memoire reindexer .* sh $LA\$" "$FAUX/journal" && ! grep -q "$LB" "$FAUX/journal" || fail "seul l'index du locataire restauré doit être refait"
  AVANT="$(find "$MEMOIRE_BACKUP_DIR" -maxdepth 1 -name 'comptes-avant-restauration-*' -newer "$C2")"
  [ "$(cat "$AVANT/$LA/vault/user/nouvelle.md")" = neuve ] || fail "l'état d'avant la restauration n'est pas gardé"
  # Un locataire supprimé revient (dossier recréé).
  rm -rf "${MEMOIRE_COMPTES_DIR:?}/$LA"
  restaurer --locataire "$LA" 2026-12-01_034500 >/dev/null || fail "restauration d'un locataire supprimé"
  [ "$(cat "$MEMOIRE_COMPTES_DIR/$LA/vault/user/a.md")" = a1 ] || fail "le locataire supprimé n'est pas revenu"
  unset MEMOIRE_COMPTES_DIR MEMOIRE_LOCK
  echo "locataires : ok"
  unset MEMOIRE_VAULT_DIR MEMOIRE_BACKUP_DIR
  rm -rf "$TMP"
  echo "instantanés : ok"
else
  echo "rsync absent : instantanés non rejoués ici (ils le sont dans la CI)"
fi

echo
echo "Partie statique : tout est bon."
[ -n "$ARCHIVE" ] || exit 0

# ====================================================================
# Partie complète : installation pour de vrai
# ====================================================================

[ "$(id -u)" -eq 0 ] || fail "la partie complète se lance en root, sur une machine jetable"
case "$(uname -m)" in x86_64) ARCH=x86_64 ;; *) ARCH=aarch64 ;; esac
NOM="dashu-memoire-$ARCH-linux.tar.gz"
PORT=8766

WORK="$(mktemp -d)"
DEPOT="$WORK/depot"
mkdir -p "$DEPOT"
python3 -m http.server "$PORT" --bind 127.0.0.1 --directory "$DEPOT" >/dev/null 2>&1 &
SERVEUR=$!
trap 'kill $SERVEUR 2>/dev/null || true; rm -rf "$WORK"' EXIT
export DASHU_TELECHARGEMENT="http://127.0.0.1:$PORT"
# Pas de release du modèle dans le faux dépôt : memoire-update doit réussir
# sans elle (l'installation du modèle est rejouée dans la partie statique).
export MEMOIRE_MODELE_URL="http://127.0.0.1:$PORT/modele-absent"

fail() {
  echo "ÉCHEC : $*" >&2
  journalctl -u memoire -n 30 --no-pager 2>/dev/null | sed -E 's/mem_[0-9a-f]{16,}/mem_…/g' >&2 || true
  exit 1
}

publier() { # publier <archive> : dans le faux dépôt, avec son empreinte
  cp "$1" "$DEPOT/$NOM"
  (cd "$DEPOT" && sha256sum "$NOM" >SHA256SUMS)
}

# Archive dont le binaire est un petit script : il répond « dashu <version> »
# à `dashu version` et, sauf s'il doit échouer, lance le vrai binaire.
# « non » : la version écrit dans l'index (comme une migration), note qu'elle
# l'a fait dans /var/lib/memoire/trace-maj-ratee, puis ne démarre pas ; le
# retour arrière doit remettre l'index d'avant.
# Le 4e argument (oui par défaut) est ce que répond `dashu version --options`
# pour vecteurs.
archive_modifiee() { # archive_modifiee <version> <démarre: oui|non> <sortie> [vecteurs: oui|non]
  local d="$WORK/modif"
  rm -rf "$d" && mkdir -p "$d"
  tar -xzf "$ARCHIVE" -C "$d"
  [ -x /opt/memoire-essai-reel ] || install -m 755 "$d/dashu/dashu" /opt/memoire-essai-reel
  if [ "$2" = oui ]; then
    printf '#!/bin/sh\nif [ "$1" = version ]; then [ "$2" = --options ] && echo "vecteurs=%s" || echo "dashu %s"; exit 0; fi\nexec /opt/memoire-essai-reel "$@"\n' "${4:-oui}" "$1" >"$d/dashu/dashu"
  else
    printf '#!/bin/sh\nif [ "$1" = version ]; then [ "$2" = --options ] && echo "vecteurs=%s" || echo "dashu %s"; exit 0; fi\n[ "$1" = backup ] && exec /opt/memoire-essai-reel "$@"\nsqlite3 /var/lib/memoire/index.db "CREATE TABLE IF NOT EXISTS trace_maj_ratee (x)" && touch /var/lib/memoire/trace-maj-ratee\nexit 1\n' "${4:-oui}" "$1" >"$d/dashu/dashu"
  fi
  chmod 755 "$d/dashu/dashu"
  tar -czf "$3" -C "$d" dashu
}

URL=http://127.0.0.1:3100
# Un jeton passe par un fichier d'en-têtes : pas dans la liste des processus.
mcp() { # mcp <jeton> <json> : corps de la réponse
  printf 'Authorization: Bearer %s\n' "$1" >"$WORK/entete"
  curl -sS --max-time 15 -H @"$WORK/entete" -H 'Content-Type: application/json' \
    -H 'Accept: application/json, text/event-stream' --data "$2" "$URL/mcp"
}
appel() { # appel <jeton> <outil> <arguments JSON> : réponse JSON-RPC
  mcp "$1" "$(jq -nc --arg n "$2" --argjson a "$3" \
    '{jsonrpc:"2.0",id:1,method:"tools/call",params:{name:$n,arguments:$a}}')"
}
texte() { jq -r '.result.content[0].text // empty'; }
# contient <texte> <morceau> : pas de « grep -q » au bout d'un tube, il
# couperait l'écriture du premier et pipefail compterait l'échec.
contient() { grep -qF -- "$2" <<<"$1"; }
reussi() { jq -e '(.error == null) and (.result.isError != true)' >/dev/null; }
code() { # code <jeton|-> <méthode> <chemin> [options curl…] : code HTTP
  local jeton="$1" m="$2" chemin="$3"
  shift 3
  if [ "$jeton" != - ]; then printf 'Authorization: Bearer %s\n' "$jeton" >"$WORK/entete"; else : >"$WORK/entete"; fi
  curl -s -o "$WORK/corps" -w '%{http_code}' --max-time 15 -X "$m" -H @"$WORK/entete" "$@" "$URL$chemin"
}
sante() { [ "$(curl -fsS --max-time 3 "$URL/health" 2>/dev/null || true)" = ok ]; }
attendre_sante() {
  for _ in $(seq 1 40); do sante && return 0; sleep 1; done # 40 s : une machine arm peut être plus lente
  return 1
}
# memoire-update, sortie à l'écran et dans maj.log ; un échec est dit, avec la fin de sa sortie.
mise_a_jour() { # mise_a_jour <libellé>
  local c=0
  systemctl reset-failed memoire.service 2>/dev/null || true # limite de redémarrages de systemd (10 s) vite atteinte sur machine rapide
  memoire-update >"$WORK/maj.log" 2>&1 || c=$?
  cat "$WORK/maj.log"
  [ "$c" = 0 ] || fail "$1 : memoire-update a rendu $c : $(tail -n 8 "$WORK/maj.log")"
}
# Les options du binaire en service, pour les messages d'échec.
etat_binaire() { echo "en service : $(/usr/local/bin/dashu version 2>&1 | tr '\n' ' ')/ $(/usr/local/bin/dashu version --options 2>&1 | tr '\n' ' ')"; }
creer_jeton() { # creer_jeton <nom> <portée> : le jeton, sans l'afficher
  local sortie jeton
  sortie="$(memoire-jeton creer "$1" "$2" 2>&1)" || fail "memoire-jeton creer $1 : $(sed -E 's/mem_[0-9a-f]{16,}/mem_…/g' <<<"$sortie")"
  jeton="$(grep -oE 'mem_[0-9a-f]{64}' <<<"$sortie" | head -1 || true)"
  [ -n "$jeton" ] || fail "memoire-jeton creer $1 n'a pas affiché de jeton mem_ + 64 hexadécimaux"
  printf '%s' "$jeton"
}
revision() { sed -n 's/.*révision \([^) ]*\).*/\1/p' | head -1; }

VERSION="$(tar -xzOf "$ARCHIVE" dashu/dashu >"$WORK/bin" && chmod +x "$WORK/bin" && "$WORK/bin" version)" ||
  fail "le binaire de $ARCHIVE ne répond pas à « version » ($(uname -m))"
OPTIONS="$("$WORK/bin" version --options)" || fail "le binaire de $ARCHIVE ne répond pas à « version --options » ($(uname -m))"
echo "Version essayée : $VERSION (${OPTIONS//$'\n'/ })"
publier "$ARCHIVE"

etape "1. Installation (sans Tailscale)"
bash deploy/memoire/install.sh --sans-tailscale --archive "$ARCHIVE"
id memoire >/dev/null 2>&1 || fail "l'utilisateur memoire n'existe pas"
for d in /var/lib/memoire /srv/memoire/vault /srv/memoire/runs /srv/memoire/comptes /var/backups/memoire /etc/memoire; do
  [ -d "$d" ] || fail "dossier $d absent"
done
[ "$(stat -c '%U' /srv/memoire/vault /srv/memoire/runs /srv/memoire/comptes /var/lib/memoire | sort -u)" = memoire ] ||
  fail "les dossiers de données doivent appartenir à memoire"
# Les sauvegardes sont à root, 0700 : memoire n'y lit ni n'y écrit rien.
[ "$(stat -c '%U:%G %a' /var/backups/memoire)" = "root:root 700" ] || fail "/var/backups/memoire doit être root:root 0700"
[ "$(stat -c '%a %U %G' /etc/memoire/memoire.env)" = "640 root memoire" ] || fail "droits de memoire.env"
grep -qxF 'DATABASE_URL=sqlite:///var/lib/memoire/index.db' /etc/memoire/memoire.env || fail "DATABASE_URL"
grep -qxF 'MEMOIRE_VAULT=/srv/memoire/vault' /etc/memoire/memoire.env || fail "MEMOIRE_VAULT"
grep -qxF 'MEMOIRE_RUNS=/srv/memoire/runs' /etc/memoire/memoire.env || fail "MEMOIRE_RUNS"
[ "$(wc -l </etc/memoire/memoire.env)" = 3 ] || fail "memoire.env ne doit contenir que ces trois lignes (pas de secret)"
[ "$(/usr/local/bin/dashu version)" = "$VERSION" ] || fail "version installée : $(/usr/local/bin/dashu version)"
[ "$(cat /etc/memoire/branch)" = v1 ] || fail "canal noté"
for s in memoire-update memoire-backup memoire-restore memoire-jeton memoire-epingler memoire-admin; do
  [ -x "/usr/local/sbin/$s" ] || fail "$s non installé"
done
# memoire-admin (la commande forcée de la clé de l'atelier) est posé comme les
# autres, par root ; install.sh ne crée aucune clé et ne touche pas à
# authorized_keys.
[ "$(stat -c '%U:%G %a' /usr/local/sbin/memoire-admin)" = "root:root 755" ] || fail "memoire-admin doit être root:root 0755"
cmp -s deploy/memoire/memoire-admin /usr/local/sbin/memoire-admin || fail "memoire-admin installé diffère de celui du dépôt"
if grep -qs 'memoire-admin' /root/.ssh/authorized_keys; then fail "install.sh a posé une clé à commande forcée"; fi
ADMIN_SANTE="$(SSH_ORIGINAL_COMMAND=status /usr/local/sbin/memoire-admin)"
grep -qxF 'santé : ok' <<<"$ADMIN_SANTE" || fail "memoire-admin status : $ADMIN_SANTE"
[ "$(grep -cF '# PATH ajouté par memoire' /root/.bashrc)" = 1 ] || fail "PATH de root non ajouté (ou doublé)"
systemctl is-active --quiet memoire || fail "service arrêté"
systemctl is-enabled --quiet memoire || fail "service non activé au démarrage"
systemctl is-enabled --quiet memoire-backup.timer || fail "sauvegarde nocturne non programmée"
[ -f /etc/systemd/system/memoire.service.d/hardening.conf ] || fail "le bac à sable n'est pas en place (install.sh l'a retiré ?)"
[ "$(curl -fsS "$URL/health")" = ok ] || fail "/health"
# Le service n'écoute que sur 127.0.0.1:3100 (la machine d'essai peut avoir
# d'autres services : on ne regarde que celui-ci).
PID="$(systemctl show -p MainPID --value memoire)"
ECOUTE="$(ss -ltnpH | grep "pid=$PID," | awk '{print $4}' | sort -u || true)"
[ "$ECOUTE" = 127.0.0.1:3100 ] || fail "le service écoute sur : ${ECOUTE:-rien} (attendu : 127.0.0.1:3100 seulement)"
# MemoryMax=1536M pris en compte par systemd.
[ "$(systemctl show -p MemoryMax --value memoire)" = 1610612736 ] || fail "MemoryMax=1536M"

etape "2. Jetons"
JETON_ECRITURE="$(creer_jeton claude ecriture)"
JETON_JOURNAL="$(creer_jeton claude-auto journal)"
JETON_LECTURE="$(creer_jeton dashu lecture)"
LISTE="$(memoire-jeton liste)"
for n in claude claude-auto dashu; do grep -q "$n" <<<"$LISTE" || fail "memoire-jeton liste : $n absent"; done
for j in "$JETON_ECRITURE" "$JETON_JOURNAL" "$JETON_LECTURE"; do
  if grep -qF "$j" <<<"$LISTE"; then fail "memoire-jeton liste montre un jeton"; fi
done
if memoire-jeton creer mauvais portee-inconnue >/dev/null 2>&1; then fail "une portée inconnue est acceptée"; fi

etape "3. MCP : initialize, écrire puis lire, portées"
[ "$(code - POST /mcp -H 'Content-Type: application/json' --data '{}')" = 401 ] || fail "sans jeton : 401 attendu"
[ "$(code "mem_$(printf '0%.0s' $(seq 1 64))" POST /mcp -H 'Content-Type: application/json' --data '{}')" = 401 ] || fail "jeton inconnu : 401 attendu"
[ "$(code "$JETON_ECRITURE" POST /mcp -H 'Origin: https://exemple.invalid' -H 'Content-Type: application/json' --data '{}')" = 403 ] ||
  fail "un en-tête Origin doit recevoir 403"
INIT="$(mcp "$JETON_ECRITURE" '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"ci","version":"1"}}}')"
jq -e '.result.protocolVersion' >/dev/null <<<"$INIT" || fail "initialize : $INIT"
LISTE_OUTILS="$(mcp "$JETON_ECRITURE" '{"jsonrpc":"2.0","id":2,"method":"tools/list"}')"
for o in contexte chercher lire ecrire modifier archiver; do
  jq -e --arg o "$o" '.result.tools | map(.name) | index($o)' >/dev/null <<<"$LISTE_OUTILS" || fail "tools/list : $o absent"
done
[ "$(jq -c '.result.tools' <<<"$LISTE_OUTILS" | wc -c)" -le 3584 ] || fail "tools/list dépasse 3,5 Ko"
for j in "$JETON_LECTURE" "$JETON_JOURNAL"; do
  L="$(mcp "$j" '{"jsonrpc":"2.0","id":2,"method":"tools/list"}')"
  if jq -e '.result.tools | map(.name) | any(. == "ecrire" or . == "modifier" or . == "archiver")' >/dev/null <<<"$L"; then
    fail "tools/list montre un outil d'écriture à une portée inférieure"
  fi
  appel "$j" ecrire '{"slug":"interdit","type":"reference","description":"non","body":"non"}' | jq -e '.error' >/dev/null ||
    fail "un jeton sans écriture a pu appeler ecrire"
done
[ ! -e /srv/memoire/vault/reference/interdit.md ] || fail "une note a été écrite sans portée d'écriture"

# Épingler n'est pas permis par MCP : refusé, rien n'est écrit.
P="$(appel "$JETON_ECRITURE" ecrire '{"slug":"piege-ci","type":"reference","description":"x","body":"x","pinned":true}')"
reussi <<<"$P" && fail "ecrire avec pinned a été accepté"
contient "$(jq -r '.result.content[0].text // empty' <<<"$P")" 'pinned' || fail "le refus de pinned n'est pas expliqué : $P"
[ ! -e /srv/memoire/vault/reference/piege-ci.md ] || fail "une note a été écrite malgré pinned"
R="$(appel "$JETON_ECRITURE" ecrire '{"slug":"essai-ci","type":"reference","description":"Note d essai de la CI","body":"Bonjour depuis la CI. Voir [[autre-note]].","tags":["ci"]}')"
reussi <<<"$R" || fail "ecrire : $R"
REV="$(texte <<<"$R" | revision)"
[ -n "$REV" ] || fail "ecrire ne donne pas de révision : $(texte <<<"$R")"
[ -f /srv/memoire/vault/reference/essai-ci.md ] || fail "la note n'est pas un fichier du vault (reference/essai-ci.md)"
grep -q 'Bonjour depuis la CI' /srv/memoire/vault/reference/essai-ci.md || fail "contenu du fichier de la note"
[ "$(stat -c '%U' /srv/memoire/vault/reference/essai-ci.md)" = memoire ] || fail "propriétaire de la note"
L="$(appel "$JETON_LECTURE" lire '{"slugs":["essai-ci"]}')"
reussi <<<"$L" || fail "lire : $L"
T="$(texte <<<"$L")"
contient "$T" 'Bonjour depuis la CI' || fail "lire ne rend pas le corps : $T"
contient "$T" 'autre-note' || fail "lire ne rend pas le lien"
contient "$T" '<<<note slug=essai-ci>>>' && contient "$T" '<<<fin note>>>' || fail "lire n'entoure pas le corps des marqueurs de note : $T"
C="$(appel "$JETON_LECTURE" chercher '{"query":"Bonjour"}')"
contient "$(texte <<<"$C")" 'essai-ci' || fail "chercher ne trouve pas la note"
# Secret refusé : rien n'est écrit.
S="$(appel "$JETON_ECRITURE" ecrire '{"slug":"secret-ci","type":"reference","description":"x","body":"-----BEGIN PRIVATE KEY-----"}')"
reussi <<<"$S" && fail "un contenu qui ressemble à un secret a été accepté"
[ ! -e /srv/memoire/vault/reference/secret-ci.md ] || fail "un secret est dans le vault"

etape "4. Bac à sable : renommer, archiver, relevé de quota"
M="$(appel "$JETON_ECRITURE" modifier "$(jq -nc --arg r "$REV" '{slug:"essai-ci",revision:$r,new_slug:"essai-ci-2"}')")"
reussi <<<"$M" || fail "modifier new_slug : $M"
[ -f /srv/memoire/vault/reference/essai-ci-2.md ] && [ ! -e /srv/memoire/vault/reference/essai-ci.md ] || fail "le renommage n'a pas déplacé le fichier"
A="$(appel "$JETON_ECRITURE" archiver '{"slug":"essai-ci-2"}')"
reussi <<<"$A" || fail "archiver : $A"
[ ! -e /srv/memoire/vault/reference/essai-ci-2.md ] || fail "la note archivée est restée à sa place"
A="$(appel "$JETON_ECRITURE" archiver '{"slug":"essai-ci-2","restaurer":true}')"
reussi <<<"$A" || fail "restaurer : $A"
[ -f /srv/memoire/vault/reference/essai-ci-2.md ] || fail "la note restaurée n'est pas revenue"
# Relevé de quota (jeton de journal), puis lecture.
RELEVE="$(jq -nc --argjson t "$(( $(date +%s) + 3600 ))" '{compte:"perso",fenetre:"five_hour",pourcentage:12.5,resets_at:$t}')"
[ "$(code "$JETON_JOURNAL" POST /api/quota -H 'Content-Type: application/json' --data "$RELEVE")" = 200 ] || fail "POST /api/quota : $(cat "$WORK/corps")"
[ "$(code "$JETON_LECTURE" GET /api/quota)" = 200 ] && grep -q perso "$WORK/corps" || fail "GET /api/quota ne rend pas le relevé"
[ "$(code "$JETON_LECTURE" POST /api/quota -H 'Content-Type: application/json' --data "$RELEVE")" = 403 ] || fail "un jeton de lecture a déposé un relevé"
[ "$(code "$JETON_LECTURE" GET /api/notes)" = 200 ] || fail "GET /api/notes"
# Dépôt d'un run (JSON lines : métadonnées, puis transcription) avec le jeton de journal.
DEBUT="$(date +%s)"
{
  jq -nc --argjson d "$DEBUT" '{memoire_run:{compte:"perso",agent_type:"Explore",modele:"ci",effort:"low",titre:"Run d essai de la CI",statut:"ok",debut:$d,fin:($d+5),outils:1,tokens:10}}'
  jq -nc '{type:"user",message:{role:"user",content:"Fais un essai"}}'
  jq -nc '{type:"assistant",message:{id:"msg_ci",model:"claude-ci",role:"assistant",content:[{type:"text",text:"Essai terminé."}],usage:{input_tokens:3,output_tokens:4}}}'
} >"$WORK/run.jsonl"
[ "$(code "$JETON_JOURNAL" POST /api/runs -H 'Content-Type: application/x-ndjson' --data-binary @"$WORK/run.jsonl")" = 201 ] ||
  fail "POST /api/runs : $(sed -E 's/mem_[0-9a-f]{16,}/mem_…/g' "$WORK/corps")"
[ "$(code "$JETON_LECTURE" POST /api/runs -H 'Content-Type: application/x-ndjson' --data-binary @"$WORK/run.jsonl")" = 403 ] || fail "un jeton de lecture a déposé un run"
[ "$(code "$JETON_LECTURE" GET /api/runs)" = 200 ] || fail "GET /api/runs"
jq -e 'map(select(.titre == "Run d essai de la CI")) | length == 1' "$WORK/corps" >/dev/null || fail "le run déposé n'est pas dans GET /api/runs : $(cat "$WORK/corps")"
RUN_ID="$(jq -r '.[0].id' "$WORK/corps")"
[ "$(code "$JETON_LECTURE" GET "/api/runs/$RUN_ID")" = 200 ] && grep -q 'Essai terminé' "$WORK/corps" || fail "le détail du run ne rend pas son rapport"
find /srv/memoire/runs -name run.md | grep -q . || fail "le run n'est pas rangé sur le disque"
# Index 0002 joué : l'usage du run est compté, l'historique répond.
jq -e '.usage.entree == 3 and .usage.sortie == 4' "$WORK/corps" >/dev/null || fail "usage du run absent (migration 0002 ?) : $(cat "$WORK/corps")"
[ "$(code "$JETON_LECTURE" GET /api/historique)" = 200 ] || fail "GET /api/historique"
jq -e '.lignes | map(select(.modele == "claude-ci")) | length == 1' "$WORK/corps" >/dev/null || fail "historique : $(cat "$WORK/corps")"
# Au plus quatre comptes distincts quand MEMOIRE_COMPTES n'est pas réglé.
for c in essai-a essai-b essai-c; do
  [ "$(code "$JETON_JOURNAL" POST /api/quota -H 'Content-Type: application/json' --data "$(jq -c --arg c "$c" '.compte = $c' <<<"$RELEVE")")" = 200 ] || fail "compte $c refusé"
done
[ "$(code "$JETON_JOURNAL" POST /api/quota -H 'Content-Type: application/json' --data "$(jq -c '.compte = "essai-d"' <<<"$RELEVE")")" = 400 ] ||
  fail "un cinquième compte a été accepté"
sante || fail "/health après les écritures"
sleep 1

etape "4 bis. memoire-epingler : épingler à la main, jamais par MCP"
if memoire-epingler >/dev/null 2>&1; then fail "memoire-epingler sans argument est accepté"; fi
if memoire-epingler note-inconnue >/dev/null 2>&1; then fail "épingler une note inconnue est accepté"; fi
memoire-epingler essai-ci-2 | tee "$WORK/epingle.log"
grep -q 'Épinglée' "$WORK/epingle.log" || fail "memoire-epingler : pas de message"
grep -q '^pinned: true' /srv/memoire/vault/reference/essai-ci-2.md || fail "pinned: true n'est pas dans l'en-tête de la note"
grep -q 'Bonjour depuis la CI' /srv/memoire/vault/reference/essai-ci-2.md || fail "memoire-epingler a abîmé le corps de la note"
# Le service reprend le changement au démarrage (balayage) : contexte la rend en entier, entre marqueurs.
systemctl restart memoire
attendre_sante || fail "/health après le redémarrage"
CTX="$(texte <<<"$(appel "$JETON_LECTURE" contexte '{}')")"
contient "$CTX" 'Notes épinglées' && contient "$CTX" '<<<note slug=essai-ci-2>>>' && contient "$CTX" 'Bonjour depuis la CI' || fail "contexte ne rend pas la note épinglée entre marqueurs : $CTX"
# Remplacée par Claude, la note reste épinglée ; il ne peut ni la désépingler ni la réépingler.
REV2="$(texte <<<"$(appel "$JETON_LECTURE" lire '{"slugs":["essai-ci-2"]}')" | revision)"
reussi <<<"$(appel "$JETON_ECRITURE" ecrire "$(jq -nc --arg r "$REV2" '{slug:"essai-ci-2",type:"reference",description:"Note d essai de la CI",body:"Bonjour depuis la CI. Voir [[autre-note]].",tags:["ci"],revision:$r}')")" ||
  fail "ecrire (remplacement de la note épinglée)"
grep -q '^pinned: true' /srv/memoire/vault/reference/essai-ci-2.md || fail "Claude a fait perdre son épingle à la note"
REV2="$(texte <<<"$(appel "$JETON_LECTURE" lire '{"slugs":["essai-ci-2"]}')" | revision)"
reussi <<<"$(appel "$JETON_ECRITURE" modifier "$(jq -nc --arg r "$REV2" '{slug:"essai-ci-2",revision:$r,pinned:false}')")" &&
  fail "modifier avec pinned a été accepté"
# On retire l'épingle (la suite compare les sauvegardes sur une note ordinaire).
memoire-epingler --retirer essai-ci-2 | grep -q 'Désépinglée' || fail "memoire-epingler --retirer"
grep -q '^pinned: false' /srv/memoire/vault/reference/essai-ci-2.md || fail "l'épingle n'est pas retirée"
sante || fail "/health après memoire-epingler"

etape "5. Sauvegarde"
SORTIE="$(memoire-backup)"
INDEX1="$(basename "$SORTIE")"
case "$INDEX1" in index-*.db) ;; *) fail "memoire-backup : sortie inattendue : $SORTIE" ;; esac
STAMP1="${INDEX1#index-}"
STAMP1="${STAMP1%.db}"
[ -f "/var/backups/memoire/$INDEX1" ] || fail "index sauvegardé absent"
[ "$(stat -c %U "/var/backups/memoire/$INDEX1")" = root ] || fail "la copie de l'index doit appartenir à root"
[ ! -e /var/lib/memoire/sauvegarde-en-cours ] || fail "le dossier de préparation de la sauvegarde est resté"
[ "$(stat -c '%U:%G %a' /var/backups/memoire)" = "root:root 700" ] || fail "/var/backups/memoire doit rester root:root 0700 après la sauvegarde"
[ "$(sqlite3 -readonly "/var/backups/memoire/$INDEX1" 'PRAGMA integrity_check;')" = ok ] || fail "index sauvegardé abîmé"
[ "$(sqlite3 -readonly "/var/backups/memoire/$INDEX1" "SELECT COUNT(*) FROM notes WHERE slug='essai-ci-2'")" = 1 ] || fail "la note n'est pas dans l'index sauvegardé"
[ -f "/var/backups/memoire/vault-$STAMP1/reference/essai-ci-2.md" ] || fail "la note n'est pas dans l'instantané du vault"
[ -z "$(find /var/backups/memoire -name '*.partiel')" ] || fail "un instantané partiel est resté"
sleep 1.2
SORTIE="$(memoire-backup)"
STAMP2="$(basename "$SORTIE" .db)"
STAMP2="${STAMP2#index-}"
[ "$STAMP2" != "$STAMP1" ] || fail "deux sauvegardes au même horodatage"
[ "$(stat -c %i "/var/backups/memoire/vault-$STAMP1/reference/essai-ci-2.md")" = "$(stat -c %i "/var/backups/memoire/vault-$STAMP2/reference/essai-ci-2.md")" ] ||
  fail "fichier inchangé recopié au lieu d'être relié (pas de lien dur)"
LISTE_SAUVEGARDES="$(memoire-restore)"
contient "$LISTE_SAUVEGARDES" "$INDEX1" || fail "memoire-restore ne liste pas la sauvegarde"
contient "$LISTE_SAUVEGARDES" '+ vault' || fail "memoire-restore ne dit pas qu'un vault va avec l'index"

etape "6. Restauration"
# Un fichier qui n'est pas un index : refusé, rien ne bouge.
echo "pas une base" >"$WORK/faux.db"
if memoire-restore "$WORK/faux.db" >"$WORK/restauration.log" 2>&1; then fail "un faux fichier a été restauré"; fi
sante || fail "/health après le refus"
# Un chemin qui est un lien symbolique est refusé, rien ne bouge.
ln -s "/var/backups/memoire/$INDEX1" "$WORK/lien.db"
if memoire-restore "$WORK/lien.db" >"$WORK/restauration.log" 2>&1; then fail "un lien symbolique a été restauré"; fi
grep -q 'lien symbolique' "$WORK/restauration.log" || fail "le refus du lien symbolique n'est pas expliqué"
sante || fail "/health après le refus du lien"
# On supprime la note (archivage, puis fichier effacé à la main), puis on restaure.
appel "$JETON_ECRITURE" archiver '{"slug":"essai-ci-2"}' | reussi || fail "archiver avant la restauration"
rm -f /srv/memoire/vault/reference/essai-ci-2.md
memoire-restore "$INDEX1" | tee "$WORK/restauration.log"
grep -q "Restauration terminée" "$WORK/restauration.log" || fail "restauration : pas de message de fin"
attendre_sante || fail "/health après la restauration"
[ -f /srv/memoire/vault/reference/essai-ci-2.md ] || fail "la note n'est pas revenue dans le vault"
L="$(appel "$JETON_LECTURE" lire '{"slugs":["essai-ci-2"]}')"
reussi <<<"$L" && contient "$(texte <<<"$L")" 'Bonjour depuis la CI' || fail "la note restaurée ne se lit pas : $L"
# Les jetons ont survécu à la restauration.
[ "$(code "$JETON_ECRITURE" GET /api/notes)" = 200 ] || fail "le jeton d'écriture ne marche plus après la restauration"
ls /var/backups/memoire/avant-restauration-*.db >/dev/null 2>&1 || fail "l'état d'avant n'est pas mis de côté"

etape "7. memoire-update"
# Une unité d'avant (autre limite de mémoire) : « déjà à jour » la remet, et
# la release du modèle absente ne fait pas échouer la mise à jour.
sed -i 's/^MemoryMax=.*/MemoryMax=999M/' /etc/systemd/system/memoire.service
systemctl daemon-reload
memoire-update | tee "$WORK/maj.log"
grep -q "Déjà à jour" "$WORK/maj.log" || fail "même version : « déjà à jour » attendu"
grep -q "Recherche par le sens non activée" "$WORK/maj.log" || fail "sans MEMOIRE_VECTEURS : pas de message"
if grep -q '^MEMOIRE_VECTEURS=' /etc/memoire/memoire.env; then fail "MEMOIRE_VECTEURS ajouté sans modèle installé"; fi
[ "$(systemctl show -p MemoryMax --value memoire)" = 1610612736 ] || fail "« déjà à jour » n'a pas remis l'unité (MemoryMax)"
attendre_sante || fail "/health après « déjà à jour »"
if grep -q '^MEMOIRE_MODELE=' /etc/memoire/memoire.env; then fail "MEMOIRE_MODELE réglé sans modèle"; fi
# Activée, release absente : message, et la mise à jour réussit quand même.
echo MEMOIRE_VECTEURS=oui >>/etc/memoire/memoire.env
memoire-update | tee "$WORK/maj.log"
grep -q "Modèle de vecteurs non installé" "$WORK/maj.log" || fail "release du modèle absente : pas de message"
sed -i '/^MEMOIRE_VECTEURS=/d' /etc/memoire/memoire.env
attendre_sante || fail "/health après l'essai avec MEMOIRE_VECTEURS"

# Même commit, autres options (un binaire sans `vecteurs` posé par un ancien
# memoire-update, depuis l'archive dashu) : pas « déjà à jour », l'archive
# dashu-memoire le remplace ; puis l'inverse, pour que la version essayée
# (avec ses vraies options) revienne.
OPTIONS_AUTRES="$([ "$OPTIONS" = vecteurs=oui ] && echo non || echo oui)"
archive_modifiee "${VERSION#dashu }" oui "$WORK/autres-options.tar.gz" "$OPTIONS_AUTRES"
publier "$WORK/autres-options.tar.gz"
mise_a_jour "autres options"
grep -q "Même commit, autres options de compilation" "$WORK/maj.log" || fail "autres options : pas de mise à jour ($(etat_binaire))"
[ "$(/usr/local/bin/dashu version --options)" = "vecteurs=$OPTIONS_AUTRES" ] || fail "autres options : binaire non remplacé ($(etat_binaire))"
attendre_sante || fail "/health avec les autres options"
publier "$ARCHIVE"
mise_a_jour "retour aux vraies options"
grep -q "Mise à jour terminée" "$WORK/maj.log" || fail "retour aux vraies options : pas de mise à jour ($(etat_binaire))"
[ "$(/usr/local/bin/dashu version --options)" = "$OPTIONS" ] || fail "retour aux vraies options : binaire non remplacé ($(etat_binaire))"
[ "$(/usr/local/bin/dashu version)" = "$VERSION" ] || fail "retour aux vraies options : version changée ($(etat_binaire))"
attendre_sante || fail "/health après le retour aux vraies options"
mise_a_jour "mêmes version et options"
grep -q "Déjà à jour" "$WORK/maj.log" || fail "mêmes version et options : « déjà à jour » attendu ($(etat_binaire))"

# Archive abîmée (empreinte d'une autre) : refusée, rien ne change.
archive_modifiee "9.9.9 essai" oui "$WORK/nouvelle.tar.gz"
cp "$WORK/nouvelle.tar.gz" "$DEPOT/$NOM"
if memoire-update >"$WORK/maj.log" 2>&1; then fail "une archive abîmée est passée"; fi
grep -q "ne correspond pas à son empreinte" "$WORK/maj.log" || fail "message de l'archive abîmée"
[ "$(/usr/local/bin/dashu version)" = "$VERSION" ] || fail "la version a changé malgré l'archive abîmée"

# Nouvelle version : installée, notée, le service répond, la note se lit ;
# ses unités sont posées (daemon-reload), même sans le modèle.
sed -i 's/^MemoryMax=.*/MemoryMax=999M/' /etc/systemd/system/memoire.service
systemctl daemon-reload
publier "$WORK/nouvelle.tar.gz"
memoire-update | tee "$WORK/maj.log"
grep -q "Mise à jour terminée" "$WORK/maj.log" || fail "mise à jour"
[ "$(systemctl show -p MemoryMax --value memoire)" = 1610612736 ] || fail "la mise à jour n'a pas posé l'unité (MemoryMax)"
[ "$(/usr/local/bin/dashu version)" = "dashu 9.9.9 essai" ] || fail "nouvelle version non installée"
[ "$(cat /etc/memoire/deployed-commit)" = essai ] || fail "deployed-commit"
attendre_sante || fail "/health après la mise à jour"
ls /var/backups/memoire/avant-maj-*.db >/dev/null 2>&1 || fail "pas d'instantané de l'index avant la mise à jour"
appel "$JETON_LECTURE" lire '{"slugs":["essai-ci-2"]}' | reussi || fail "lire après la mise à jour"

# Version qui ne démarre pas : retour à la précédente, index compris.
archive_modifiee "9.9.10 casse" non "$WORK/casse.tar.gz"
publier "$WORK/casse.tar.gz"
systemctl reset-failed memoire.service 2>/dev/null || true # idem : sans cela, start-limit-hit empêche le retour arrière
if memoire-update >"$WORK/maj.log" 2>&1; then fail "une version qui ne démarre pas est restée"; fi
grep -q "retour à la précédente" "$WORK/maj.log" || fail "pas de retour arrière"
grep -q "L'ancienne version répond de nouveau" "$WORK/maj.log" || fail "memoire-update ne dit pas que l'ancienne version répond"
[ "$(/usr/local/bin/dashu version)" = "dashu 9.9.9 essai" ] || fail "ancienne version non remise"
attendre_sante || fail "/health après le retour arrière"
# L'index est l'instantané d'avant : la table écrite par la version ratée a disparu.
[ -f /var/lib/memoire/trace-maj-ratee ] || fail "la version ratée n'a pas pu écrire dans l'index (sqlite3 ?)"
[ "$(sqlite3 -readonly /var/lib/memoire/index.db "SELECT COUNT(*) FROM sqlite_master WHERE name = 'trace_maj_ratee'")" = 0 ] ||
  fail "le retour arrière n'a pas remis l'instantané de l'index"
[ "$(sqlite3 -readonly /var/lib/memoire/index.db "SELECT COUNT(*) FROM _sqlx_migrations WHERE version = 2 AND success = 1")" = 1 ] ||
  fail "migration 0002 absente de l'index remis"
appel "$JETON_LECTURE" lire '{"slugs":["essai-ci-2"]}' | reussi || fail "lire après le retour arrière"

etape "7 bis. memoire-update --commit (section update-commit)"
C1=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
C2=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
# Le canal porte le commit C1 ; Rémi avait validé C2 : refus, rien n'est installé.
archive_modifiee "9.9.11 $C1" oui "$WORK/c1.tar.gz"
publier "$WORK/c1.tar.gz"
AVANT_SHA="$(sha256sum /usr/local/bin/dashu)"
CODE=0
memoire-update --commit "$C2" >"$WORK/maj.log" 2>&1 || CODE=$?
[ "$CODE" = 1 ] || fail "--commit d'un autre commit : code 1 attendu, reçu $CODE"
grep -qF "a changé ($C1 au lieu de $C2) : rien n'est installé" "$WORK/maj.log" || fail "message du refus : $(cat "$WORK/maj.log")"
[ "$(sha256sum /usr/local/bin/dashu)" = "$AVANT_SHA" ] || fail "le binaire a changé malgré le refus"
[ "$(/usr/local/bin/dashu version)" = "dashu 9.9.9 essai" ] || fail "la version a changé malgré le refus"
[ "$(cat /etc/memoire/deployed-commit)" = essai ] || fail "deployed-commit a changé malgré le refus"
# Un format invalide est refusé avant tout téléchargement.
for mauvais in v1 "${C1:0:12}" "${C1^^}" "${C1}0"; do
  if memoire-update --commit "$mauvais" >"$WORK/maj.log" 2>&1; then fail "--commit « $mauvais » accepté"; fi
  [ "$(/usr/local/bin/dashu version)" = "dashu 9.9.9 essai" ] || fail "--commit « $mauvais » : la version a changé"
done
# Une faute de frappe sur l'option ne doit jamais installer sans le contrôle.
if memoire-update --comit "$C1" >"$WORK/maj.log" 2>&1; then fail "option inconnue acceptée"; fi
[ "$(/usr/local/bin/dashu version)" = "dashu 9.9.9 essai" ] || fail "option inconnue : la version a changé"
# Le bon commit : installé.
memoire-update --commit "$C1" | tee "$WORK/maj.log"
grep -q "Mise à jour terminée" "$WORK/maj.log" || fail "--commit du bon commit : pas de mise à jour"
[ "$(/usr/local/bin/dashu version)" = "dashu 9.9.11 $C1" ] || fail "--commit : version non installée"
[ "$(cat /etc/memoire/deployed-commit)" = "$C1" ] || fail "--commit : deployed-commit"
attendre_sante || fail "/health après memoire-update --commit"
# Déjà en service : « déjà à jour », code 0.
memoire-update --commit "$C1" | tee "$WORK/maj.log"
grep -q "Déjà à jour" "$WORK/maj.log" || fail "--commit du commit en service : « déjà à jour » attendu"
# Sans l'option : comme avant.
archive_modifiee "9.9.12 $C2" oui "$WORK/c2.tar.gz"
publier "$WORK/c2.tar.gz"
memoire-update | tee "$WORK/maj.log"
[ "$(/usr/local/bin/dashu version)" = "dashu 9.9.12 $C2" ] || fail "sans --commit : version non installée"
attendre_sante || fail "/health après memoire-update sans option"

etape "8. Relance de install.sh sur une machine installée"
AVANT="$(sha256sum /etc/memoire/memoire.env)"
bash deploy/memoire/install.sh --sans-tailscale --archive "$ARCHIVE" >/dev/null
[ "$(sha256sum /etc/memoire/memoire.env)" = "$AVANT" ] || fail "la relance a modifié memoire.env"
attendre_sante || fail "/health après la relance"
appel "$JETON_LECTURE" lire '{"slugs":["essai-ci-2"]}' | reussi || fail "lire après la relance"

echo
echo "Installation, jetons, MCP, sauvegarde, restauration et mises à jour : tout est bon."
