#!/usr/bin/env bash
# Prépare la machine virtuelle Incus « ci » du PC : le runner GitHub Actions
# qui fait tourner le job « rust » de la CI de dashu à la place des machines de
# GitHub (README, « La CI sur le PC »). Lancé par la session Claude du PC, SANS
# sudo : seulement la commande `incus` (l'utilisateur du PC est dans incus-admin).
#
#   installer-ci.sh installer     crée la machine « ci » si elle manque, prouve son
#                                 isolation, y met les outils et le runner (rien
#                                 n'est encore relié à GitHub)
#   installer-ci.sh enregistrer   TOI, dans un terminal : te demande le jeton
#                                 d'enregistrement (saisie masquée), relie le
#                                 runner au dépôt, lance son service
#   installer-ci.sh etat          la machine, le runner, le service
#   installer-ci.sh retirer       supprime la machine « ci » (et son jeton avec)
#
# Pourquoi une machine virtuelle et pas un conteneur : la CI y rejoue des
# installations pour de vrai, en root (systemd-run, IPAddressDeny, nftables,
# useradd) ; un conteneur non privilégié n'applique pas IPAddressDeny (ci.yml,
# étape « Pare-feu nftables »). Pourquoi pas « build » : l'identifiant du runner
# (dossier du runner dans « ci ») ne doit pas être lisible par les agents qui
# lancent des commandes dans « build ». « ci » n'écoute sur aucun port.
#
# Le jeton d'enregistrement ne passe JAMAIS par un argument, un fichier, un
# message ni une variable de la session : il se tape au clavier (/dev/tty, sans
# écho), traverse l'entrée standard d'incus, et n'atteint config.sh que par sa
# variable d'environnement (ACTIONS_RUNNER_INPUT_TOKEN, lue par le runner), jamais
# par un argument (visible dans `ps`). Sans terminal, la commande refuse : la
# session de Claude ne peut pas la lancer.
#
# Chaque sous-commande peut être relancée : ce qui est déjà fait est dit, rien
# n'est refait.
#
# Non vérifié (pas d'Incus où ce script a été écrit) : que /dev/kvm soit utilisable,
# que « incus init » accepte ces options, que le SHA-256 des paquets Debian suffise
# (liste PAQUETS : le premier run dit ce qui manque), que systemctl is-active
# accepte le motif du service. Les tests (tests/deploy/atelier.sh, section pc-ci)
# remplacent INCUS, IPROUTE et TTY (sed) par des faux.
set -euo pipefail
export PATH="/usr/local/bin:/usr/bin:/bin"
# Incus traduit ses sorties (« État : RUNNING » en français) : tourne() cherche l'anglais.
export LC_ALL=C
umask 077

INCUS=incus
IPROUTE=/usr/sbin/ip
TTY=/dev/tty
CT=ci
IMAGE=images:debian/13
# Même ACL de sortie que « build » (pas de réseau local ni Tailscale, Internet oui).
ACL=build-sortie
# Plafonds de la machine : à comparer à `incus config show build --expanded`.
CPU=6
MEMOIRE=12GiB
DISQUE=60GiB
UTIL=runner
DOSSIER=/home/runner/actions-runner
# Le garde de chaque job (debut-job.sh, à côté de ce script) : à root dans la machine.
GARDE=/usr/local/lib/pc-ci/debut-job.sh
GARDE_LIGNE="ACTIONS_RUNNER_HOOK_JOB_STARTED=$GARDE"
ICI="$(cd "$(dirname "$0")" && pwd)"
DEPOT=https://github.com/moreauremi/dashu
# Le nom qu'on donne au runner, et l'étiquette que CI_RUNNER (variable du dépôt) doit valoir.
NOM_RUNNER=pc-ci
ETIQUETTE=pc-ci
# Version et empreinte relevées sur la release GitHub actions/runner le 18 décembre 2026
# (le runner se met à jour seul ensuite : GitHub l'exige).
VERSION=2.339.1
SHA256=54f810059f43463d2caf9d57fec2fc04fab8f57fd207c6d77be57ff7f07ba11f
# Ce que le job « rust » attend de la machine (ubuntu-latest les a déjà) : compilateur C
# (ring, SQLite), Node et npm (static/), gh (release du modèle), outils des scripts de
# tests/deploy, nftables et openssl. Rust lui-même vient de dtolnay/rust-toolchain.
PAQUETS="ca-certificates curl git sudo build-essential pkg-config libssl-dev jq shellcheck nodejs npm python3 openssl xz-utils unzip nftables gh"

erreur() {
  echo "installer-ci : $1" >&2
  exit 1
}
dit() { printf '  %s\n' "$*"; }

# Une commande dans la machine, entrée standard fermée (sauf redirection explicite).
ct() { "$INCUS" exec "$CT" -- "$@"; }

est_la() { "$INCUS" info "$CT" </dev/null >/dev/null 2>&1; }
tourne() { "$INCUS" info "$CT" 2>/dev/null </dev/null | grep -qi '^Status: running'; }

# Le job « rust » exécute du code du dépôt : « ci » ne doit joindre ni la box ni le
# réseau local. Essai réel (comme installer-build.sh) : Internet passe, la passerelle
# du PC ne répond sur aucun de ses ports 53, 80, 443.
verifier_isolation() {
  local passerelle p
  passerelle="$("$IPROUTE" -4 route show default </dev/null 2>/dev/null | awk '{print $3; exit}' || true)"
  [[ "$passerelle" =~ ^[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+$ ]] || erreur "passerelle du PC illisible (« $passerelle ») : l'isolation de $CT n'est pas vérifiable."
  # shellcheck disable=SC2016 # $1, $2 sont pour le shell de la machine
  joint() { ct timeout 4 bash -c 'exec 3<>"/dev/tcp/$1/$2"' sh "$1" "$2" </dev/null >/dev/null 2>&1; }
  joint deb.debian.org 80 || erreur "$CT ne joint pas deb.debian.org:80 : sans Internet, l'isolation n'est pas vérifiable."
  for p in 53 80 443; do
    ! joint "$passerelle" "$p" ||
      erreur "$CT joint $passerelle:$p (réseau local) : l'ACL $ACL n'est pas appliquée ; rien n'est installé, aucun jeton demandé."
  done
  dit "isolation : $CT joint Internet, pas la box ($passerelle : ports 53, 80, 443)"
}

installer() {
  local i voulu
  if ! est_la; then
    "$INCUS" network acl show "$ACL" </dev/null >/dev/null 2>&1 ||
      erreur "l'ACL $ACL n'existe pas : pose-la d'abord (c'est elle qui coupe le réseau local, README « Le conteneur build »)."
    "$INCUS" init "$IMAGE" "$CT" --vm -c "limits.cpu=$CPU" -c "limits.memory=$MEMOIRE" -c boot.autostart=true \
      -d "root,size=$DISQUE" -d "eth0,security.acls=$ACL" </dev/null
    dit "machine $CT créée ($IMAGE, $CPU cœurs, $MEMOIRE, $DISQUE, ACL $ACL)"
  else
    dit "machine $CT : déjà fait"
  fi
  tourne || {
    "$INCUS" start "$CT" </dev/null
    dit "machine $CT démarrée"
  }
  # L'agent d'incus et le réseau mettent un moment à répondre après le démarrage.
  for i in $(seq 1 60); do
    ct getent hosts deb.debian.org </dev/null >/dev/null 2>&1 && break
    [ "$i" -lt 60 ] || erreur "$CT ne répond pas ou n'a pas de réseau après 2 minutes (incus console $CT --show-log)."
    sleep 2
  done
  verifier_isolation

  # Outils, utilisateur du runner (sudo sans mot de passe : le job lance sudo, comme sur
  # les machines de GitHub ; la machine est jetable et isolée).
  # shellcheck disable=SC2016 # $1, $2 sont pour le shell de la machine
  ct sh -c 'export DEBIAN_FRONTEND=noninteractive
    apt-get update -q >/dev/null && apt-get install -y -q $2 >/dev/null
    id "$1" >/dev/null 2>&1 || useradd -m -s /bin/bash "$1"
    printf "%s ALL=(ALL) NOPASSWD:ALL\n" "$1" > "/etc/sudoers.d/$1.new" && chmod 440 "/etc/sudoers.d/$1.new" &&
      visudo -cf "/etc/sudoers.d/$1.new" >/dev/null && mv -f "/etc/sudoers.d/$1.new" "/etc/sudoers.d/$1"' sh "$UTIL" "$PAQUETS" </dev/null
  dit "outils, utilisateur $UTIL (sudo sans mot de passe) : en place"

  # Le garde : refuse tout job qui n'est pas un envoi ou un lancement à la main de ce dépôt.
  "$INCUS" file push "$ICI/debut-job.sh" "$CT$GARDE" --create-dirs --uid 0 --gid 0 --mode 755 </dev/null
  dit "garde des jobs ($GARDE) : posé"

  # Le runner, vérifié par son empreinte avant d'être ouvert.
  if ct test -x "$DOSSIER/config.sh" </dev/null; then
    dit "runner : déjà fait"
  else
    voulu="https://github.com/actions/runner/releases/download/v$VERSION/actions-runner-linux-x64-$VERSION.tar.gz"
    # shellcheck disable=SC2016 # pour le shell de la machine
    ct sh -c 'set -e; t=$(mktemp)
      curl -fsSL -o "$t" "$1"
      echo "$2  $t" | sha256sum -c - >/dev/null
      runuser -u "$4" -- mkdir -p "$3"
      runuser -u "$4" -- tar xzf "$t" -C "$3"
      rm -f "$t"
      "$3/bin/installdependencies.sh" >/dev/null' sh "$voulu" "$SHA256" "$DOSSIER" "$UTIL" </dev/null ||
      erreur "le runner $VERSION n'a pas pu être posé (téléchargement ou empreinte refusés)."
    dit "runner $VERSION posé dans $DOSSIER (empreinte vérifiée)"
  fi
  echo
  dit "Suite : toi, dans un terminal du PC : installer-ci.sh enregistrer (README, « La CI sur le PC »)."
}

enregistrer() {
  local jeton redemarrer=""
  tourne || erreur "la machine $CT n'existe pas ou n'est pas démarrée : lance d'abord installer."
  ct test -x "$DOSSIER/config.sh" </dev/null || erreur "le runner n'est pas posé : lance d'abord installer."
  ct test -x "$GARDE" </dev/null || erreur "le garde des jobs n'est pas posé : relance d'abord installer."
  verifier_isolation
  if ct test -e "$DOSSIER/.runner" </dev/null; then
    dit "runner : déjà enregistré"
  else
    # Saisie masquée, au clavier seulement : sans terminal, on s'arrête (la session de Claude n'en a pas).
    printf "Jeton d'enregistrement du runner (GitHub, Settings, Actions, Runners, New self-hosted runner) : " >&2
    IFS= read -rs jeton <"$TTY" || {
      echo >&2
      erreur "pas de terminal : le jeton se tape toi-même, au clavier."
    }
    echo >&2
    [[ "$jeton" =~ ^[A-Za-z0-9]{20,64}$ ]] || erreur "jeton refusé : 20 à 64 lettres et chiffres attendus."
    # Le jeton traverse l'entrée standard, puis la variable que lit config.sh : jamais un argument.
    # shellcheck disable=SC2016 # pour le shell de la machine
    printf '%s\n' "$jeton" | ct runuser -u "$UTIL" -- bash -c 'IFS= read -r ACTIONS_RUNNER_INPUT_TOKEN && export ACTIONS_RUNNER_INPUT_TOKEN &&
      cd "$1" && ./config.sh --unattended --url "$2" --name "$3" --labels "$4" --replace' bash "$DOSSIER" "$DEPOT" "$NOM_RUNNER" "$ETIQUETTE" >/dev/null ||
      erreur "config.sh a refusé l'enregistrement (jeton expiré après une heure ou déjà utilisé ? en demander un autre)."
    jeton=""
    dit "runner $NOM_RUNNER enregistré sur $DEPOT (étiquette $ETIQUETTE)"
  fi
  # Le garde, déclaré au runner par son .env (lu au démarrage du service), avant tout job.
  # shellcheck disable=SC2016 # pour le shell de la machine
  if ct sh -c 'grep -qxF "$2" "$1/.env"' sh "$DOSSIER" "$GARDE_LIGNE" </dev/null >/dev/null 2>&1; then
    dit "garde des jobs déclaré au runner : déjà fait"
  else
    # shellcheck disable=SC2016 # pour le shell de la machine
    ct runuser -u "$UTIL" -- sh -c 'printf "%s\n" "$2" >>"$1/.env"' sh "$DOSSIER" "$GARDE_LIGNE" </dev/null ||
      erreur "le garde des jobs n'a pas pu être déclaré au runner ($DOSSIER/.env)."
    redemarrer=1
    dit "garde des jobs déclaré au runner"
  fi
  # Le service (systemd, au démarrage de la machine), redémarré s'il doit relire le .env.
  # shellcheck disable=SC2016 # pour le shell de la machine
  ct sh -c 'cd "$1" && { ls /etc/systemd/system/actions.runner.*.service >/dev/null 2>&1 || ./svc.sh install "$2" >/dev/null; } &&
    { [ -z "$3" ] || ./svc.sh stop >/dev/null 2>&1 || true; } && ./svc.sh start >/dev/null' sh "$DOSSIER" "$UTIL" "$redemarrer" </dev/null ||
    erreur "le service du runner ne démarre pas (incus exec $CT -- journalctl -u 'actions.runner.*' -n 30)."
  etat_service || erreur "le service du runner n'est pas actif."
  dit "service actif : le runner attend des jobs"
  dit "Suite : sur GitHub, variable CI_RUNNER = $ETIQUETTE (README, « La CI sur le PC »)."
}

etat_service() { ct systemctl is-active 'actions.runner.*' </dev/null >/dev/null 2>&1; }

etat() {
  est_la || {
    dit "machine $CT : absente (installer-ci.sh installer)"
    return 0
  }
  tourne || {
    dit "machine $CT : arrêtée ($INCUS start $CT)"
    return 0
  }
  dit "machine $CT : démarrée"
  if ct test -e "$DOSSIER/.runner" </dev/null; then dit "runner : enregistré"; else dit "runner : pas enregistré (installer-ci.sh enregistrer)"; fi
  if etat_service; then dit "service du runner : actif"; else dit "service du runner : arrêté"; fi
  dit "disque : $(ct df -h --output=avail / </dev/null 2>/dev/null | tail -n 1 | tr -d ' ' || echo illisible) libres"
}

retirer() {
  est_la || {
    dit "machine $CT : déjà absente"
    return 0
  }
  "$INCUS" delete -f "$CT" </dev/null
  dit "machine $CT supprimée, avec le jeton du runner"
  dit "Reste, sur GitHub : supprimer le runner (Settings, Actions, Runners) et la variable CI_RUNNER."
}

case "$#:${1:-}" in
  1:installer) installer ;;
  1:enregistrer) enregistrer ;;
  1:etat) etat ;;
  1:retirer) retirer ;;
  *) erreur "usage : installer | enregistrer | etat | retirer" ;;
esac
