#!/usr/bin/env bash
# Installe (ou met à jour) le panneau du homelab (README, « Le panneau du homelab »).
# En root, À LA CONSOLE DE L'HÔTE PROXMOX, avec l'empreinte d'un commit RELU (jamais la
# branche v1, que l'atelier peut écrire) :
#
#   C=<empreinte complète du commit relu>
#   curl -fsSL "https://raw.githubusercontent.com/moreauremi/dashu/$C/deploy/panneau/installer.sh" | bash -s -- --commit "$C"
#
#   --compte <adresse>   le compte Tailscale autorisé (sinon : le propriétaire de cette machine)
#   --pc <IPv4>          voir aussi le PC gaming (son adresse sur le réseau local). En deux passages :
#                        le premier affiche la commande à lancer sur le PC, le second relie les deux
#   --retirer            retire tout
#
# Il pose /usr/local/lib/panneau, deux services (l'agent en root, la page sous l'utilisateur
# « panneau ») et publie la page sur le tailnet par `tailscale serve`, port 8443. Rien n'est
# ouvert sur le réseau local ni sur Internet. Il ne se met jamais à jour lui-même.
#
# Tout est dans des fonctions, appelées par la dernière ligne : avec « curl … | bash », bash lit
# ainsi tout le script avant d'agir.
set -euo pipefail
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
umask 022

BRUT=https://raw.githubusercontent.com/moreauremi/dashu
LIB=/usr/local/lib/panneau
UNITES=/etc/systemd/system
PORT=8443
CIBLE=http://127.0.0.1:8091

die() {
  printf '[x] %s\n' "$*" >&2
  exit 1
}

# json <expression> : une valeur de `tailscale status --json` (d).
json() { tailscale status --json | python3 -Ic "import json, sys; d = json.load(sys.stdin); print($1)"; }

# Ce que le port sert déjà : « libre », « panneau » ou « autre ».
port_servi() {
  tailscale serve status --json | python3 -Ic '
import json, sys
port, cible = sys.argv[1:]
d = json.loads(sys.stdin.read() or "{}") or {}
web = [h for n, s in (d.get("Web") or {}).items() if n.endswith(":" + port) for h in (s.get("Handlers") or {}).values()]
pris = port in (d.get("TCP") or {})
print("libre" if not pris else "panneau" if web and all(h.get("Proxy") == cible for h in web) else "autre")' "$PORT" "$CIBLE"
}

retirer() {
  local servi
  servi="$(port_servi 2>/dev/null || true)"
  case "$servi" in
    panneau) tailscale serve --https="$PORT" off ;;
    "") echo "[!] Tailscale ne répond pas : une fois rallumé, lance « tailscale serve --https=$PORT off »." >&2 ;;
  esac
  systemctl disable --now panneau-web panneau-agent 2>/dev/null || true
  rm -rf "$LIB"
  rm -rf /etc/panneau "$UNITES/panneau-agent.service.d"
  rm -f "$UNITES/panneau-web.service" "$UNITES/panneau-agent.service" /etc/panneau.env
  systemctl daemon-reload
  ! id panneau >/dev/null 2>&1 || userdel panneau
  echo "✔ panneau retiré."
}

# relier <IPv4 du PC> <commit> : la clé de l'hôte, celle du PC, puis un essai réel.
relier() {
  local pc="$1" moi ligne
  local options=(-F none -T -p 22022 -l atelier -i /etc/panneau/cle -o IdentitiesOnly=yes -o BatchMode=yes
    -o StrictHostKeyChecking=yes -o UserKnownHostsFile=/etc/panneau/connus -o ConnectTimeout=5)
  install -d -m 0700 /etc/panneau
  # Une autre adresse : l'ancienne clé du PC ne vaut plus.
  [ "$(cat /etc/panneau/adresse 2>/dev/null)" = "$pc" ] || rm -f /etc/panneau/connus /etc/panneau/pc
  printf '%s\n' "$pc" >/etc/panneau/adresse
  [ -f /etc/panneau/cle ] || ssh-keygen -q -t ed25519 -N "" -C panneau -f /etc/panneau/cle
  if [ ! -s /etc/panneau/connus ]; then
    # Même réseau local : la clé du PC est gardée au premier contact, puis exigée à chaque fois.
    ssh-keyscan -T 5 -t ed25519 -p 22022 "$pc" 2>/dev/null >"$TRAVAIL/connus" || true
    [ ! -s "$TRAVAIL/connus" ] || install -m 0600 "$TRAVAIL/connus" /etc/panneau/connus
  fi
  if ssh "${options[@]}" -- "$pc" etat </dev/null 2>/dev/null | grep '"machine"' >/dev/null; then
    install -d -m 0755 "$UNITES/panneau-agent.service.d"
    printf '[Service]\nIPAddressAllow=%s\n' "$pc" >"$UNITES/panneau-agent.service.d/pc.conf"
    printf '%s\n' "$pc" >/etc/panneau/pc
    systemctl daemon-reload
    systemctl restart panneau-agent
    echo "✔ PC gaming relié ($pc)."
    return
  fi
  moi="$(ip -4 route get "$pc" | sed -nE 's/.* src ([0-9.]+).*/\1/p')"
  ligne="restrict,from=\"$moi\",command=\"/usr/local/sbin/panneau-agent build\" $(cat /etc/panneau/cle.pub)"
  echo
  echo "Le PC n'est pas encore relié. Sur le PC, dans un terminal de ta session :"
  echo
  echo "curl -fsSL $BRUT/$2/deploy/panneau/installer-pc.sh | sudo bash -s -- --commit $2 --ligne '$ligne'"
  echo
  echo "Puis relance ici la même commande qu'à l'instant."
  echo "(Si elle revient sans fin après une réinstallation du PC : rm /etc/panneau/connus, puis relance.)"
}

main() {
  local commit="" compte="" enlever="" pc="" f nom appareils
  while [ $# -gt 0 ]; do
    case "$1" in
      --commit | --compte | --pc)
        [ $# -ge 2 ] || die "$1 : une valeur est attendue."
        case "$1" in
          --commit) commit="$2" ;;
          --compte) compte="$2" ;;
          --pc) pc="$2" ;;
        esac
        shift
        ;;
      --retirer) enlever=oui ;;
      *) die "option inconnue : $1 (--commit, --compte, --pc, --retirer)." ;;
    esac
    shift
  done
  [ "$(id -u)" = 0 ] || die "À lancer en root, à la console de l'hôte Proxmox."
  command -v pct >/dev/null || die "pct introuvable : ce n'est pas un hôte Proxmox."
  command -v tailscale >/dev/null || die "Tailscale est nécessaire sur l'hôte."
  command -v openssl >/dev/null || die "openssl est nécessaire sur l'hôte."
  if ! command -v python3 >/dev/null; then
    { apt-get update -q && apt-get install -y -q python3; } || die "Installation de python3 impossible."
  fi
  if [ -n "$enlever" ]; then
    retirer
    return
  fi
  [[ "$commit" =~ ^[0-9a-f]{40}$ ]] || die "Empreinte du commit relu exigée : --commit <40 caractères hexadécimaux>. Jamais v1."
  [ -z "$pc" ] || [[ "$pc" =~ ^192\.168\.[0-9]{1,3}\.[0-9]{1,3}$ ]] || die "--pc : une adresse 192.168.x.x est attendue."

  [ "$(json 'd.get("BackendState")')" = Running ] || die "Tailscale n'est pas connecté sur l'hôte (tailscale up)."
  nom="$(json 'd["Self"]["DNSName"].rstrip(".")')"
  [[ "$nom" =~ ^[a-z0-9.-]+\.ts\.net$ ]] || die "Nom Tailscale de l'hôte illisible : $nom"
  [ -n "$compte" ] || compte="$(json 'd.get("User", {}).get(str(d["Self"].get("UserID")), {}).get("LoginName", "")')"
  [[ "$compte" =~ ^[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+$ ]] ||
    die "Compte Tailscale de l'hôte introuvable (machine étiquetée ?) : relance avec --compte <ton adresse Tailscale>."
  # Ses appareils à lui : ni une machine étiquetée, ni un Linux (les conteneurs du serveur,
  # dont celui qui est ouvert sur Internet, sont souvent branchés sous le même compte).
  appareils="$(json '",".join(ip for p in (d.get("Peer") or {}).values() if p.get("UserID") == d["Self"].get("UserID") and not p.get("Tags") and p.get("OS", "linux").lower() != "linux" for ip in p.get("TailscaleIPs") or [])')"
  [[ "$appareils" =~ ^[0-9a-f.:,]+$ ]] || die "Aucun téléphone ni ordinateur trouvé sous le compte de cette machine dans Tailscale."
  [ "$(port_servi)" != autre ] || die "Le port $PORT de tailscale serve sert déjà autre chose : rien n'est installé."

  echo "==> Fichiers au commit $commit"
  TRAVAIL="$(mktemp -d)"
  trap 'rm -rf "$TRAVAIL"' EXIT
  for f in deploy/panneau/{panneau-agent,panneau-web,panneau-agent.service,panneau-web.service,index.html,panneau.css,panneau.js} \
    static/fonts/{inter-latin,ibm-plex-mono-400}.woff2; do
    curl -fsSL --proto '=https' --max-time 60 -o "$TRAVAIL/${f##*/}" "$BRUT/$commit/$f" ||
      die "Téléchargement de $f impossible : rien n'est installé."
  done

  echo "==> Installation"
  id panneau >/dev/null 2>&1 || useradd --system --no-create-home --shell /usr/sbin/nologin panneau
  install -d -m 0755 "$LIB"
  install -m 0755 "$TRAVAIL/panneau-agent" "$TRAVAIL/panneau-web" "$LIB/"
  install -m 0644 "$TRAVAIL/index.html" "$TRAVAIL/panneau.css" "$TRAVAIL/panneau.js" "$LIB/"
  install -m 0644 "$TRAVAIL/inter-latin.woff2" "$LIB/inter.woff2"
  install -m 0644 "$TRAVAIL/ibm-plex-mono-400.woff2" "$LIB/plex.woff2"
  install -m 0644 "$TRAVAIL/panneau-agent.service" "$TRAVAIL/panneau-web.service" "$UNITES/"
  printf 'PANNEAU_COMPTE=%s\nPANNEAU_ORIGINE=https://%s:%s\nPANNEAU_APPAREILS=%s\n' "$compte" "$nom" "$PORT" "$appareils" >"$TRAVAIL/env"
  install -m 0600 "$TRAVAIL/env" /etc/panneau.env
  install -d -m 0700 /etc/panneau
  systemctl daemon-reload
  systemctl enable panneau-agent panneau-web
  systemctl restart panneau-agent panneau-web

  # La page répond, au bon compte seulement, et l'agent lui parle : essayé avant de publier.
  local t="http://127.0.0.1:8091/etat" ok=""
  for _ in $(seq 1 20); do
    if curl -fsS --max-time 20 -H "Host: $nom:$PORT" -H "Tailscale-User-Login: $compte" -H "X-Forwarded-For: ${appareils%%,*}" "$t" 2>/dev/null |
      grep '"conteneurs"' >/dev/null; then
      ok=oui && break
    fi
    sleep 1
  done
  [ -n "$ok" ] || die "Le panneau ne répond pas : journalctl -u panneau-agent -u panneau-web -n 50"
  if [ "$(curl -s -o /dev/null -w '%{http_code}' -H "Host: $nom:$PORT" "$t")" != 403 ]; then
    tailscale serve --https="$PORT" off >/dev/null 2>&1 || true
    die "La page répond sans compte : elle n'est pas publiée."
  fi
  tailscale serve --bg --https="$PORT" "$CIBLE" >/dev/null || die "tailscale serve a refusé (HTTPS activé dans la console Tailscale ?)."

  echo
  echo "✔ Panneau installé (commit $commit), réservé à $compte, depuis :"
  json '"\n".join("    " + p.get("HostName", "?") + " (" + p.get("OS", "?") + ")" for p in (d.get("Peer") or {}).values() if set(p.get("TailscaleIPs") or []) & set("'"$appareils"'".split(",")))'
  echo "  Adresse, avec Tailscale allumé : https://$nom:$PORT"
  [ -f /etc/panneau/face.json ] ||
    echo "  Pour redémarrer, sauvegarder et mettre à jour : touche « Activer Face ID » dans la page, puis lance ici : $LIB/panneau-agent cle"
  # Sans --pc : le PC déjà relié le reste.
  [ -z "$pc" ] || relier "$pc" "$commit"
}

main "$@"
