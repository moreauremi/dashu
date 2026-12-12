#!/usr/bin/env bash
# Installe l'agent de validation (SPEC, « dashu — Validation des mises à jour
# sur l'iPhone »). Une fois, en root, À LA CONSOLE DE L'HÔTE PROXMOX, avec
# l'empreinte d'un commit RELU (jamais la branche v1, que l'atelier peut
# écrire) :
#
#   C=<empreinte complète du commit relu>
#   curl -fsSL "https://raw.githubusercontent.com/moreauremi/dashu/$C/deploy/hote/installer.sh" | bash -s -- --commit "$C"
#
# Il installe jq s'il manque (paquet Debian), puis, pris à ce même commit :
# /usr/local/sbin/dashu-valideur, dashu-valideur.service et .timer ; crée
# /var/lib/dashu-valideur (root, 0700) et y écrit `dernier` = C (le dernier
# commit mené à bout : le résumé des demandes part de lui). Puis il démarre
# le timer. Relancé avec un autre commit relu, il remplace l'agent : c'est la
# seule façon de le changer (il ne se met jamais à jour lui-même).
#
# Tout le script est dans des fonctions, appelées par la dernière ligne : avec
# « curl … | bash », bash lit ainsi tout le script avant d'agir.
set -euo pipefail
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
umask 077

# Préfixe des chemins installés (vide sur l'hôte ; un dossier pour les tests).
RACINE=""
BRUT=https://raw.githubusercontent.com/moreauremi/dashu

die() {
  printf '[x] %s\n' "$*" >&2
  exit 1
}

main() {
  local commit="" f
  while [ $# -gt 0 ]; do
    case "$1" in
      --commit)
        commit="${2:-}"
        [ $# -lt 2 ] || shift
        ;;
      *)
        printf 'Option inconnue : %q (--commit <empreinte> seulement).\n' "$1" >&2
        exit 2
        ;;
    esac
    shift
  done
  [[ "$commit" =~ ^[0-9a-f]{40}$ ]] || {
    echo "Empreinte du commit relu exigée : … | bash -s -- --commit <40 caractères hexadécimaux, minuscules>. Jamais v1." >&2
    exit 2
  }
  [ "$(id -u)" = 0 ] || die "À lancer en root, à la console de l'hôte Proxmox."
  command -v pct >/dev/null || die "pct introuvable : ce n'est pas un hôte Proxmox."
  command -v openssl >/dev/null || die "openssl est nécessaire."
  command -v curl >/dev/null || die "curl est nécessaire."
  if ! command -v jq >/dev/null; then
    echo "==> jq (paquet Debian)"
    apt-get update -q || die "apt-get update a échoué."
    apt-get install -y -q jq || die "Installation de jq impossible."
  fi

  echo "==> Fichiers de deploy/hote/ au commit $commit"
  TRAVAIL="$(mktemp -d)"
  trap 'rm -rf "$TRAVAIL"' EXIT
  for f in dashu-valideur dashu-valideur.service dashu-valideur.timer; do
    curl -fsSL --proto '=https' --max-time 60 -o "$TRAVAIL/$f" "$BRUT/$commit/deploy/hote/$f" ||
      die "Téléchargement de $f impossible : rien n'est installé."
  done
  bash -n "$TRAVAIL/dashu-valideur" || die "dashu-valideur illisible : rien n'est installé."

  install -d -m 0700 "$RACINE/var/lib/dashu-valideur"
  install -d -m 0755 "$RACINE/usr/local/sbin" "$RACINE/etc/systemd/system"
  install -m 0755 "$TRAVAIL/dashu-valideur" "$RACINE/usr/local/sbin/dashu-valideur"
  install -m 0644 "$TRAVAIL/dashu-valideur.service" "$TRAVAIL/dashu-valideur.timer" "$RACINE/etc/systemd/system/"
  printf '%s\n' "$commit" >"$TRAVAIL/dernier"
  install -m 0600 "$TRAVAIL/dernier" "$RACINE/var/lib/dashu-valideur/dernier"

  echo "==> Timer"
  systemctl daemon-reload
  systemctl enable --now dashu-valideur.timer

  echo
  echo "✔ dashu-valideur installé (commit $commit), dernier = $commit."
  echo "  Puis, une fois la page publiée et vérifiée (verifier.sh) : dashu-valideur enregistrer"
  echo "  État : dashu-valideur etat ; journal : journalctl -u dashu-valideur"
}

main "$@"
