#!/usr/bin/env bash
# Ouvre au panneau du homelab le conteneur « build » du PC (README, « Le panneau du homelab ») :
# voir ce que Claude y lance, l'arrêter, rien d'autre. En root sur le PC, avec la commande toute
# prête qu'affiche `installer.sh --pc` sur l'hôte Proxmox :
#
#   curl -fsSL "https://raw.githubusercontent.com/moreauremi/dashu/$C/deploy/panneau/installer-pc.sh" | sudo bash -s -- --commit "$C" --ligne '<ligne>'
#   … | sudo bash -s -- --retirer
#
# La ligne ne contient que la clé PUBLIQUE de l'hôte, liée à son adresse et à une seule commande,
# sous l'utilisateur atelier du conteneur (ni root, ni sudo). Relançable.
set -euo pipefail
export PATH="/usr/local/bin:/usr/bin:/usr/sbin:/bin" LC_ALL=C
umask 022

BRUT=https://raw.githubusercontent.com/moreauremi/dashu
CT=build
ACL=build-sortie
AGENT=/usr/local/sbin/panneau-agent
# Le fichier de l'atelier reste le premier : installer-build.sh en est seul maître.
CLES="/etc/ssh/atelier_authorized_keys /etc/ssh/panneau_authorized_keys"
# Avant 10-atelier-build.conf : sshd garde la première valeur lue.
CONF=/etc/ssh/sshd_config.d/05-panneau.conf
OCTET='(25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])'
LIGNE_RE='^restrict,from="(192\.168\.'"$OCTET\.$OCTET"')",command="'"$AGENT"' build" ssh-ed25519 AAAAC3NzaC1lZDI1NTE5[A-Za-z0-9+/]+={0,2} panneau$'

die() {
  printf '[x] %s\n' "$*" >&2
  exit 1
}
ct() { incus exec "$CT" -- "$@" </dev/null; }
regle() { incus network acl rule "$1" "$ACL" ingress action=allow protocol=tcp "source=$2/32" destination_port=22 </dev/null; }
# L'adresse de la clé déjà posée (vide sinon).
posee() { ct cat /etc/ssh/panneau_authorized_keys 2>/dev/null | sed -nE 's/^restrict,from="([0-9.]+)".*/\1/p' | head -n 1; }

retirer() {
  local ip
  ip="$(posee || true)"
  [ -z "$ip" ] || regle remove "$ip" >/dev/null 2>&1 || true
  ct rm -f "$CONF" /etc/ssh/panneau_authorized_keys "$AGENT"
  ct systemctl reload ssh
}

main() {
  local commit="" ligne="" enlever="" ip
  while [ $# -gt 0 ]; do
    case "$1" in
      --commit | --ligne)
        [ $# -ge 2 ] || die "$1 : une valeur est attendue."
        if [ "$1" = --commit ]; then commit="$2"; else ligne="$2"; fi
        shift
        ;;
      --retirer) enlever=oui ;;
      *) die "option inconnue : $1 (--commit, --ligne, --retirer)." ;;
    esac
    shift
  done
  [ "$(id -u)" = 0 ] || die "À lancer avec sudo, sur le PC."
  incus info "$CT" 2>/dev/null </dev/null | grep -i '^Status: running' >/dev/null || die "Le conteneur $CT n'est pas démarré (incus start $CT)."
  if [ -n "$enlever" ]; then
    retirer
    echo "✔ le panneau n'entre plus dans $CT."
    return
  fi
  [[ "$commit" =~ ^[0-9a-f]{40}$ ]] || die "Empreinte du commit relu exigée (--commit)."
  [[ "$ligne" != *$'\n'* && "$ligne" =~ $LIGNE_RE ]] || die "Ligne refusée : recopie la commande affichée par l'hôte, telle quelle."
  ip="${BASH_REMATCH[1]}"

  TRAVAIL="$(mktemp -d)"
  trap 'rm -rf "$TRAVAIL"' EXIT
  curl -fsSL --proto '=https' --max-time 60 -o "$TRAVAIL/agent" "$BRUT/$commit/deploy/panneau/panneau-agent" ||
    die "Téléchargement impossible : rien n'est changé."
  ct sh -c 'command -v python3 >/dev/null || { apt-get update -q && DEBIAN_FRONTEND=noninteractive apt-get install -y -q python3; } >/dev/null' ||
    die "python3 manque dans $CT."

  retirer
  incus file push "$TRAVAIL/agent" "$CT$AGENT" --uid 0 --gid 0 --mode 755
  printf '%s\n' "$ligne" >"$TRAVAIL/cle"
  printf 'AuthorizedKeysFile %s\n' "$CLES" >"$TRAVAIL/conf"
  incus file push "$TRAVAIL/cle" "$CT/etc/ssh/panneau_authorized_keys" --uid 0 --gid 0 --mode 644
  incus file push "$TRAVAIL/conf" "$CT$CONF" --uid 0 --gid 0 --mode 644
  # sshd accepte et applique, sinon tout est retiré : l'atelier ne perd pas son accès.
  if ! ct sshd -t || ! ct sshd -T | grep -xi "authorizedkeysfile $CLES" >/dev/null; then
    retirer
    die "sshd n'applique pas les réglages : tout est retiré, l'accès de l'atelier est inchangé."
  fi
  ct systemctl reload ssh
  regle add "$ip" || die "La règle d'entrée de $ip dans l'ACL $ACL n'a pas pu être posée."
  echo "✔ le panneau ($ip) voit et arrête les travaux de $CT. Suite : relance l'installation sur l'hôte Proxmox."
}

main "$@"
