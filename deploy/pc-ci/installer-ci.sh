#!/usr/bin/env bash
# Prépare l'image Incus « ci-base » du PC : la machine virtuelle neuve de chaque
# job de la CI de dashu (README, « La CI sur le PC »). Rémi le lance, avec sudo,
# depuis un clone à lui (jamais celui de la session Claude du PC, qui n'a plus
# accès à Incus) : « image » refuse un appelant ni root ni dans incus-admin.
# Le pilote (ci-pilote, service systemd posé par Rémi) crée une machine par job
# depuis cette image, puis la détruit : rien ne survit d'un job à l'autre.
#
#   installer-ci.sh image     construit (ou reconstruit) ci-base dans une machine
#                             modèle : isolation prouvée, outils, utilisateur
#                             runner, runner vérifié par son empreinte, garde des
#                             jobs, service du runner ; publiée, puis le modèle
#                             est supprimé. Aucun secret dans l'image.
#   installer-ci.sh etat      l'image et les machines de job
#   installer-ci.sh retirer   l'image, le modèle, les machines de job et le cache Rust (ci-deps) supprimés
#
# Une VM et pas un conteneur : les jobs rejouent des installations pour de vrai
# en root (systemd-run, IPAddressDeny, nftables, useradd, Docker) ; un conteneur
# non privilégié n'applique pas IPAddressDeny (ci.yml, « Pare-feu nftables »).
#
# Non vérifié (pas d'Incus où ce script a été écrit) : /dev/kvm, que « incus
# publish » d'une VM marche tel quel, la liste PAQUETS (le premier run dit ce
# qui manque). Les tests (tests/deploy/atelier.sh, section pc-ci) remplacent
# INCUS et IPROUTE (sed) par des faux.
set -euo pipefail
export PATH="/usr/local/bin:/usr/bin:/bin"
# Incus traduit ses sorties (« État : RUNNING » en français) : on lit l'anglais.
export LC_ALL=C
umask 077

INCUS=incus
IPROUTE=/usr/sbin/ip
ID=id
MODPROBE=/usr/sbin/modprobe
R=""
PYTHON=python3
MODELE=ci-modele
IMAGE=ci-base
SOURCE=images:debian/13
PREFIXE=ci-job-
# L'ACL de sortie des machines de la CI, posée telle quelle depuis ci-sortie.yaml
# (Internet en IPv4 ; ni réseau local, ni Tailscale, ni le PC, ni build, ni IPv6).
ACL=ci-sortie
UTIL=runner
DOSSIER=/home/runner/actions-runner
GARDE=/usr/local/lib/pc-ci/debut-job.sh
ICI="$(cd "$(dirname "$0")" && pwd)"
# Version et empreinte relevées sur la release GitHub actions/runner le 18 décembre 2026.
# Un runner trop vieux est refusé par GitHub, ou se met à jour à chaque job :
# reconstruire l'image chaque mois (README).
VERSION=2.339.1
SHA256=54f810059f43463d2caf9d57fec2fc04fab8f57fd207c6d77be57ff7f07ba11f
# Ce que les jobs attendent de la machine (ubuntu-latest les a déjà) : compilateur C
# (ring, SQLite), Node et npm (static/), gh, outils des scripts de tests/deploy,
# nftables, openssl, Docker et buildx (job binaires). Rust vient de dtolnay/rust-toolchain.
# rsync (premier run sur le PC, « rsync manque ») : tests/deploy/sauvegarde-fichiers.sh et
# memoire.sh ; file : « Binaires et archives » de ci.yml. Liste contrôlée par la section pc-ci.
# libicu : installdependencies.sh du runner essaie libicu80 à 52 et pose libicu76 (trixie).
PAQUETS="ca-certificates curl git sudo build-essential pkg-config libssl-dev jq shellcheck nodejs npm python3 openssl xz-utils unzip nftables gh docker.io docker-buildx rsync file"

erreur() {
  echo "installer-ci : $1" >&2
  exit 1
}
dit() { printf '  %s\n' "$*"; }

# Une commande dans le modèle, entrée standard fermée (sauf redirection explicite).
ct() { "$INCUS" exec "$MODELE" -- "$@"; }
est_la() { "$INCUS" info "$1" </dev/null >/dev/null 2>&1; }

# Les jobs exécutent du code du dépôt et de ses dépendances : la machine ne doit
# joindre ni la box, ni le PC, ni rien en IPv6. Essai réel, avec des services qui
# répondent vraiment : Internet passe en IPv4 ; ne répondent pas la box (passerelle
# du PC : 53, 80, 443), un écouteur que ce script ouvre sur l'adresse du PC côté
# pont (10/8 : sans lui, rien n'écoute là et l'essai ne prouverait rien), ni
# deb.debian.org en IPv6.
# raccourci : build (même pont) n'est pas essayé : son sshd refuse déjà l'entrée
# (ACL de build) ; le filtrage d'une VM à l'autre repose sur la doc d'Incus (ACL
# sur la carte). À améliorer avec un écouteur dans build si Rémi le veut.
verifier_isolation() {
  local passerelle pont port i
  passerelle="$("$IPROUTE" -4 route show default </dev/null 2>/dev/null | awk '{print $3; exit}' || true)"
  [[ "$passerelle" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ ]] || erreur "passerelle du PC illisible (« $passerelle ») : l'isolation n'est pas vérifiable."
  pont="$(ct ip -4 route show default </dev/null 2>/dev/null | awk '{print $3; exit}' || true)"
  [[ "$pont" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ ]] || erreur "adresse du PC sur le pont illisible (« $pont ») : l'isolation n'est pas vérifiable."
  # shellcheck disable=SC2016 # $1, $2 sont pour le shell de la machine
  joint() { ct timeout 4 bash -c 'exec 3<>"/dev/tcp/$1/$2"' sh "$1" "$2" </dev/null >/dev/null 2>&1; }
  # En IPv6 : la première adresse IPv6 (pas une IPv4 déguisée) ; aucune, c'est aussi « non ».
  # shellcheck disable=SC2016
  joint6() { ct timeout 4 bash -c 'getent ahostsv6 "$1" | grep -v "^::ffff:" | { read -r a _ && exec 3<>"/dev/tcp/$a/$2"; }' sh "$1" "$2" </dev/null >/dev/null 2>&1; }

  # L'écouteur : python3 (Fedora l'a), port 0 = un port libre choisi par le noyau,
  # sans accept (le noyau finit la poignée de main), 10 min au plus. Arrêté dans
  # tous les cas (trap). nc n'est pas pris : ses variantes n'ont pas la même syntaxe.
  ECOUTE="$(mktemp)"
  "$PYTHON" -c 'import socket, sys, time
s = socket.socket()
s.bind((sys.argv[1], 0))
s.listen(16)
print(s.getsockname()[1], flush=True)
time.sleep(600)' "$pont" >"$ECOUTE" 2>/dev/null </dev/null &
  ECOUTEUR=$!
  trap 'kill "$ECOUTEUR" 2>/dev/null || true; rm -f "$ECOUTE"' EXIT
  port=""
  for i in $(seq 1 50); do
    read -r port <"$ECOUTE" 2>/dev/null || true
    [ -z "$port" ] || break
    kill -0 "$ECOUTEUR" 2>/dev/null || break
    sleep 0.1
  done
  [[ "$port" =~ ^[0-9]{1,5}$ ]] || erreur "écouteur impossible sur $pont (adresse du PC côté pont ?) : l'isolation n'est pas vérifiable."
  # Contrôle positif : l'écouteur répond depuis le PC.
  # shellcheck disable=SC2016 # $1, $2 sont pour ce bash-là
  timeout 4 bash -c 'exec 3<>"/dev/tcp/$1/$2"' sh "$pont" "$port" </dev/null >/dev/null 2>&1 ||
    erreur "l'écouteur $pont:$port ne répond pas depuis le PC : l'isolation n'est pas vérifiable."
  dit "écouteur de contrôle : $pont:$port (répond depuis le PC)"

  joint deb.debian.org 80 || erreur "$MODELE ne joint pas deb.debian.org:80 : sans Internet, l'isolation n'est pas vérifiable."
  for p in "box $passerelle 53" "box $passerelle 80" "box $passerelle 443" "PC $pont $port"; do
    read -r qui h i <<<"$p"
    ! joint "$h" "$i" ||
      erreur "$MODELE joint $h:$i ($qui, réseau local) : l'ACL $ACL n'est pas appliquée ; rien n'est publié."
  done
  ! joint6 deb.debian.org 80 || erreur "$MODELE joint deb.debian.org:80 en IPv6 : l'ACL $ACL n'est pas appliquée ; rien n'est publié."
  kill "$ECOUTEUR" 2>/dev/null || true
  dit "isolation : $MODELE joint Internet en IPv4 ; pas la box ($passerelle : 53, 80, 443), ni le PC ($pont:$port, qui répond au PC), ni l'IPv6"
}

# L'ACL ci-sortie, posée telle que le dépôt la décrit (une règle ajoutée à la main disparaît).
poser_acl() {
  if "$INCUS" network acl show "$ACL" </dev/null >/dev/null 2>&1; then
    "$INCUS" network acl edit "$ACL" <"$ICI/ci-sortie.yaml" || erreur "l'ACL $ACL n'a pas pu être remise à l'état de ci-sortie.yaml."
  else
    "$INCUS" network acl create "$ACL" <"$ICI/ci-sortie.yaml" || erreur "l'ACL $ACL n'a pas pu être créée depuis ci-sortie.yaml."
  fi
  dit "ACL $ACL : posée depuis ci-sortie.yaml"
}

# security.ipv6_filtering (machines de CI) exige br_netfilter : chargé maintenant et à
# chaque démarrage (Fedora ne le charge pas ; sur le PC : « Failed to start device
# "eth0": security.ipv6_filtering requires bridge netfilter »).
filtrage_pont() {
  if [ "$(cat "$R/etc/modules-load.d/pc-ci.conf" 2>/dev/null)" != br_netfilter ]; then
    printf 'br_netfilter\n' >"$R/etc/modules-load.d/pc-ci.conf" || erreur "/etc/modules-load.d/pc-ci.conf impossible à écrire (root seulement)."
  fi
  [ -d "$R/proc/sys/net/bridge" ] || "$MODPROBE" br_netfilter </dev/null ||
    erreur "br_netfilter ne se charge pas : security.ipv6_filtering en a besoin."
  dit "noyau : br_netfilter chargé, et à chaque démarrage (/etc/modules-load.d/pc-ci.conf)"
}

image() {
  local i f
  # L'image construit ce qui publie les binaires de production (H2) : root ou incus-admin seulement.
  [ "$("$ID" -u)" = 0 ] || "$ID" -nG | tr ' ' '\n' | grep -qx incus-admin ||
    erreur "image : Rémi lance, avec sudo (root ou groupe incus-admin) ; $("$ID" -un) n'a pas accès à Incus."
  filtrage_pont
  poser_acl
  # Un modèle resté d'un essai interrompu : jamais réutilisé.
  if est_la "$MODELE"; then
    "$INCUS" delete -f "$MODELE" </dev/null
    dit "ancien modèle $MODELE supprimé"
  fi
  "$INCUS" launch "$SOURCE" "$MODELE" --vm -c limits.cpu=4 -c limits.memory=8GiB -d "eth0,security.acls=$ACL" \
    -d eth0,security.mac_filtering=true -d eth0,security.ipv4_filtering=true -d eth0,security.ipv6_filtering=true </dev/null >/dev/null
  dit "modèle $MODELE démarré ($SOURCE, ACL $ACL)"
  # L'agent d'incus et le réseau mettent un moment à répondre après le démarrage.
  for i in $(seq 1 60); do
    ct getent hosts deb.debian.org </dev/null >/dev/null 2>&1 && break
    [ "$i" -lt 60 ] || erreur "$MODELE ne répond pas ou n'a pas de réseau après 2 minutes (incus console $MODELE --show-log)."
    sleep 2
  done
  verifier_isolation

  # Outils ; l'utilisateur du runner (sudo sans mot de passe et Docker : les jobs
  # en ont besoin, comme sur les machines de GitHub ; la machine ne sert qu'à un job).
  # sudo garde CI (env_reset l'effacerait) : sous sudo, un test sauté faute d'outil échoue en CI.
  # shellcheck disable=SC2016 # $1, $2 sont pour le shell de la machine
  ct sh -c 'set -e; export DEBIAN_FRONTEND=noninteractive
    apt-get update -q >/dev/null && apt-get install -y -q $2 >/dev/null
    id "$1" >/dev/null 2>&1 || useradd -m -s /bin/bash "$1"
    usermod -aG docker "$1"
    printf "Defaults:%s env_keep += \"CI\"\n%s ALL=(ALL) NOPASSWD:ALL\n" "$1" "$1" > "/etc/sudoers.d/$1.new" && chmod 440 "/etc/sudoers.d/$1.new" &&
      visudo -cf "/etc/sudoers.d/$1.new" >/dev/null && mv -f "/etc/sudoers.d/$1.new" "/etc/sudoers.d/$1"' sh "$UTIL" "$PAQUETS" </dev/null ||
    erreur "outils ou utilisateur $UTIL impossibles à poser dans $MODELE."
  dit "outils, utilisateur $UTIL (sudo, docker) : en place"

  # Le runner, vérifié par son empreinte avant d'être ouvert. L'archive (mktemp : 600, à
# root) est lue par root et passée à tar sous runner par l'entrée standard.
  # shellcheck disable=SC2016 # pour le shell de la machine
  ct sh -c 'set -e; t=$(mktemp)
    curl -fsSL -o "$t" "$1"
    echo "$2  $t" | sha256sum -c - >/dev/null
    runuser -u "$4" -- mkdir -p "$3"
    runuser -u "$4" -- tar xzf - -C "$3" <"$t"
    rm -f "$t"
    "$3/bin/installdependencies.sh" >/dev/null' sh \
    "https://github.com/actions/runner/releases/download/v$VERSION/actions-runner-linux-x64-$VERSION.tar.gz" \
    "$SHA256" "$DOSSIER" "$UTIL" </dev/null ||
    erreur "le runner $VERSION n'a pas pu être posé (téléchargement, empreinte ou extraction refusés)."
  dit "runner $VERSION posé dans $DOSSIER (empreinte vérifiée)"

  # Le garde des jobs et le service du runner, à root.
  "$INCUS" file push "$ICI/debut-job.sh" "$MODELE$GARDE" --create-dirs --uid 0 --gid 0 --mode 755 </dev/null
  for f in ci-runner.service ci-runner.path; do
    "$INCUS" file push "$ICI/$f" "$MODELE/etc/systemd/system/$f" --uid 0 --gid 0 --mode 644 </dev/null
  done
  # Chaque machine de job doit avoir sa propre identité (bail DHCP, journal) : machine-id vidé.
  ct sh -c 'set -e; printf "d /run/ci 0700 root root -\n" >/etc/tmpfiles.d/ci.conf
    systemctl daemon-reload && systemctl enable ci-runner.path >/dev/null 2>&1
    apt-get clean; : >/etc/machine-id; rm -f /var/lib/dbus/machine-id' </dev/null ||
    erreur "service du runner impossible à poser dans $MODELE."
  dit "garde des jobs ($GARDE) et service du runner (ci-runner.path) : en place"

  # Publiée sous le nom ci-base (l'ancienne est remplacée), puis le modèle est supprimé.
  "$INCUS" stop "$MODELE" </dev/null
  "$INCUS" image delete "$IMAGE" </dev/null >/dev/null 2>&1 || true
  "$INCUS" publish "$MODELE" --alias "$IMAGE" </dev/null >/dev/null
  "$INCUS" delete "$MODELE" </dev/null
  dit "image $IMAGE publiée ; modèle supprimé"
  echo
  dit "Suite : Rémi pose le pilote (README, « La CI sur le PC ») ; à refaire chaque mois (runner, mises à jour Debian)."
}

etat() {
  if "$INCUS" image info "$IMAGE" </dev/null >/dev/null 2>&1; then dit "image $IMAGE : présente"; else dit "image $IMAGE : absente (installer-ci.sh image)"; fi
  dit "machines de job : $("$INCUS" list --format csv -c n "$PREFIXE" </dev/null 2>/dev/null | grep -c . || true)"
}

retirer() {
  local nom
  "$INCUS" list --format csv -c n "$PREFIXE" </dev/null 2>/dev/null | while IFS= read -r nom; do
    [[ "$nom" =~ ^${PREFIXE}[0-9]+-[0-9a-f]{8}$ ]] || continue
    "$INCUS" delete -f "$nom" </dev/null
    dit "machine $nom supprimée"
  done
  if est_la "$MODELE"; then "$INCUS" delete -f "$MODELE" </dev/null; fi
  # Le cache Rust : machines d'écriture et volumes ci-deps-* inutilisés (si le script est posé à côté).
  if [ -f "$ICI/ci-deps" ]; then bash "$ICI/ci-deps" retirer || dit "cache Rust : ménage en échec (sudo pc-root deps-retirer)"; fi
  "$INCUS" image delete "$IMAGE" </dev/null >/dev/null 2>&1 || true
  "$INCUS" network acl delete "$ACL" </dev/null >/dev/null 2>&1 || true
  dit "image $IMAGE, modèle et ACL $ACL supprimés"
  dit "Reste : sudo systemctl disable --now ci-pilote, révoquer le jeton sur GitHub, supprimer la variable CI_RUNNER (README)."
}

case "$#:${1:-}" in
  1:image) image ;;
  1:etat) etat ;;
  1:retirer) retirer ;;
  *) erreur "usage : image | etat | retirer" ;;
esac
