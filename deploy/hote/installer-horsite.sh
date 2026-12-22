#!/usr/bin/env bash
# Installe la sauvegarde hors site (README, « Sauvegarde hors site »). En root,
# À LA CONSOLE DE L'HÔTE PROXMOX, avec l'empreinte d'un commit RELU (jamais la
# branche v1, que l'atelier peut écrire) :
#
#   C=<empreinte complète du commit relu>
#   curl -fsSL "https://raw.githubusercontent.com/moreauremi/dashu/$C/deploy/hote/installer-horsite.sh" | bash -s -- --commit "$C"
#
# Il installe restic, sqlite3 et jq s'ils manquent (paquets Debian), pose
# dashu-horsite et ses unités pris à ce commit, puis pose les questions du
# réglage s'il n'est pas fait. Relancé avec un autre commit relu, il met à jour
# le script et garde les réglages.
#
# Sur une machine neuve, sans conteneur dashu : les minuteries restent
# éteintes (rien n'est envoyé ni oublié), pour restaurer d'abord.
set -euo pipefail
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
umask 077

# Préfixe des chemins installés (vide sur l'hôte ; un dossier pour les tests).
RACINE=""
BRUT=https://raw.githubusercontent.com/moreauremi/dashu
UNITES=(dashu-horsite.service dashu-horsite.timer dashu-horsite-essai.service dashu-horsite-essai.timer
  dashu-horsite-surveille.service dashu-horsite-surveille.timer)

die() {
  printf '[x] %s\n' "$*" >&2
  exit 1
}

main() {
  local commit="" f manque=()
  if [ "${1:-}" = --commit ] && [ $# -eq 2 ]; then commit="$2"; fi
  [[ "$commit" =~ ^[0-9a-f]{40}$ ]] || {
    echo "Empreinte du commit relu exigée : … | bash -s -- --commit <40 caractères hexadécimaux, minuscules>. Jamais v1." >&2
    exit 2
  }
  [ "$(id -u)" = 0 ] || die "À lancer en root, à la console de l'hôte Proxmox."
  command -v pct >/dev/null || die "pct introuvable : ce n'est pas un hôte Proxmox."
  for f in restic sqlite3 jq curl; do
    command -v "$f" >/dev/null || manque+=("$f")
  done
  if [ "${#manque[@]}" -gt 0 ]; then
    echo "==> Paquets Debian : ${manque[*]}"
    apt-get -o DPkg::Lock::Timeout=300 update -q || die "apt-get update a échoué."
    apt-get -o DPkg::Lock::Timeout=300 install -y -q "${manque[@]}" || die "Installation des paquets impossible."
  fi

  echo "==> Fichiers de deploy/hote/ au commit $commit"
  TRAVAIL="$(mktemp -d)"
  trap 'rm -rf "$TRAVAIL"' EXIT
  for f in dashu-horsite "${UNITES[@]}"; do
    curl -fsSL --proto '=https' --max-time 60 -o "$TRAVAIL/$f" "$BRUT/$commit/deploy/hote/$f" ||
      die "Téléchargement de $f impossible : rien n'est installé."
  done
  bash -n "$TRAVAIL/dashu-horsite" || die "dashu-horsite illisible : rien n'est installé."
  install -d -m 0755 "$RACINE/usr/local/sbin" "$RACINE/etc/systemd/system"
  install -m 0755 "$TRAVAIL/dashu-horsite" "$RACINE/usr/local/sbin/dashu-horsite"
  for f in "${UNITES[@]}"; do
    install -m 0644 "$TRAVAIL/$f" "$RACINE/etc/systemd/system/$f"
  done
  systemctl daemon-reload

  if [ ! -s "$RACINE/etc/dashu-horsite/depot" ]; then
    echo "==> Réglage"
    "$RACINE/usr/local/sbin/dashu-horsite" configurer
  fi

  if pct list | awk 'NR > 1 && $NF == "dashu" {vu = 1} END {exit !vu}'; then
    systemctl enable --now dashu-horsite.timer dashu-horsite-essai.timer dashu-horsite-surveille.timer
    echo
    echo "✔ Sauvegarde hors site installée (commit $commit)."
    echo "  Premier envoi : systemctl start --no-block dashu-horsite ; le suivre : journalctl -fu dashu-horsite"
  else
    echo
    echo "✔ Installé pour restaurer : pas de conteneur dashu ici, minuteries éteintes."
    echo "  dashu-horsite restaurer /root/survol"
  fi
}

main "$@"
