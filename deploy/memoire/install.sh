#!/usr/bin/env bash
# Installe la mémoire de Claude (le service `dashu memoire`) dans son propre
# conteneur (SPEC, « Mémoire de Claude », étape 4) :
#
#   curl -fsSL https://raw.githubusercontent.com/moreauremi/dashu/v1/deploy/memoire/install.sh | sudo bash
#
# Le script ne pose aucune question. Il télécharge le binaire tout fait du
# canal v1 (le même que celui de dashu), vérifie son empreinte SHA-256, crée
# l'utilisateur système memoire, ses dossiers et son service, puis relie la
# machine à Tailscale : tu ouvres toi-même le lien de connexion qui s'affiche.
# Le service n'écoute que sur 127.0.0.1:3100 ; `tailscale serve` le publie en
# HTTPS sur ton tailnet, et nulle part ailleurs (ni Funnel, ni Cloudflare).
#
# Les jetons se créent ensuite à la main, un par un (ils ne s'affichent
# qu'une fois) : memoire-jeton creer claude ecriture, etc.
#
# Relancé sur une machine déjà installée, il met à jour (memoire-update),
# remet les services et les scripts en place et reprend Tailscale. La
# configuration et les données ne sont jamais touchées.
#
#   bash install.sh [options]
#
#   --canal stable|v1       suite de versions suivie (v1 par défaut)
#   --archive <fichier>     installe cette archive au lieu de la télécharger
#                           (tests de la CI)
#   --sans-tailscale        n'installe ni ne configure Tailscale (tests de la CI)
#
# DASHU_TELECHARGEMENT remplace l'adresse du dossier qui contient les
# archives et SHA256SUMS (tests de la CI, tests/deploy/memoire.sh).
#
# Tout le script est dans des fonctions, appelées par la dernière ligne :
# avec « curl … | bash », bash lit ainsi tout le script avant d'exécuter quoi
# que ce soit, et aucune commande ne peut avaler la suite du téléchargement.
set -euo pipefail

REPO_URL="https://github.com/moreauremi/dashu"
ENV_FILE=/etc/memoire/memoire.env
SHARE=/opt/memoire/share
export DEBIAN_FRONTEND=noninteractive
# Une langue présente sur toute Debian ou Ubuntu : sur une machine neuve, la
# session SSH en annonce souvent une que le système n'a pas, et apt comme perl
# remplissent alors l'écran d'avertissements sans conséquence.
export LC_ALL=C.UTF-8 LANG=C.UTF-8
unset LANGUAGE
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:$PATH"

# ---------- Affichage ----------

if [ -t 1 ]; then
  GRAS=$'\033[1m' JAUNE=$'\033[33m' ROUGE=$'\033[31m' VERT=$'\033[32m' NORMAL=$'\033[0m'
else
  GRAS="" JAUNE="" ROUGE="" VERT="" NORMAL=""
fi
say() { printf '\n%s==> %s%s\n' "$GRAS" "$*" "$NORMAL"; }
info() { printf '    %s\n' "$*"; }
warn() { printf '%s[!]%s %s\n' "$JAUNE" "$NORMAL" "$*" >&2; }
die() {
  printf '%s[x]%s %s\n' "$ROUGE" "$NORMAL" "$*" >&2
  exit 1
}

# ---------- Machine ----------

verifier_machine() {
  [ "$(id -u)" -eq 0 ] || die "À lancer en root : curl -fsSL … | sudo bash"
  [ "$(uname -s)" = Linux ] || die "Ce script installe la mémoire sur Linux (Debian ou Ubuntu)."
  [ -d /run/systemd/system ] || die "systemd est nécessaire et ne tourne pas ici."
  command -v apt-get >/dev/null || die "Ce script vise Debian, Ubuntu et leurs dérivées (apt)."
  case "$(uname -m)" in
    x86_64 | amd64) ARCH=x86_64 ;;
    aarch64 | arm64) ARCH=aarch64 ;;
    *) die "Processeur $(uname -m) non pris en charge : x86_64 ou aarch64 (ARM 64 bits) seulement." ;;
  esac
}

# Le service répond-il sur la machine ?
repond() {
  for _ in $(seq 1 20); do
    curl -fsS --max-time 2 http://127.0.0.1:3100/health >/dev/null 2>&1 && return 0
    sleep 1
  done
  return 1
}

paquets_de_base() {
  say "Paquets du système"
  apt-get -o DPkg::Lock::Timeout=300 update -q
  apt-get -o DPkg::Lock::Timeout=300 install -y -q curl ca-certificates sqlite3 rsync jq tar gzip util-linux >/dev/null
}

# ---------- Version à installer ----------

# Adresse du dossier qui contient les archives du canal.
url_versions() {
  if [ -n "${DASHU_TELECHARGEMENT:-}" ]; then
    printf '%s' "${DASHU_TELECHARGEMENT%/}"
    return
  fi
  case "$CANAL" in
    stable) printf '%s/releases/latest/download' "$REPO_URL" ;;
    v1) printf '%s/releases/download/canal-v1' "$REPO_URL" ;;
    *) die "Canal inconnu : $CANAL (stable ou v1)." ;;
  esac
}

# Télécharge l'archive dashu-memoire (binaire avec la recherche vectorielle),
# la vérifie et l'extrait dans $TRAVAIL/dashu.
obtenir_archive() {
  local nom="dashu-memoire-$ARCH-linux.tar.gz" base
  if [ -n "$ARCHIVE" ]; then
    say "Archive locale $ARCHIVE"
    cp "$ARCHIVE" "$TRAVAIL/$nom"
  else
    base="$(url_versions)"
    say "Téléchargement du binaire ($CANAL, $ARCH)"
    curl -fsSL --retry 3 -o "$TRAVAIL/SHA256SUMS" "$base/SHA256SUMS" ||
      die "Téléchargement impossible : $base/SHA256SUMS (pas encore de version publiée sur ce canal ?)."
    curl -fsSL --retry 3 -o "$TRAVAIL/$nom" "$base/$nom" || die "Téléchargement impossible : $base/$nom."
    (cd "$TRAVAIL" && grep "  $nom\$" SHA256SUMS | sha256sum -c --quiet -) ||
      die "L'archive ne correspond pas à son empreinte (SHA256SUMS) : rien n'est installé."
    info "Empreinte SHA-256 vérifiée."
  fi
  tar -xzf "$TRAVAIL/$nom" -C "$TRAVAIL"
  [ -x "$TRAVAIL/dashu/dashu" ] || die "Archive incomplète : le binaire dashu manque."
  [ -d "$TRAVAIL/dashu/deploy/memoire" ] || die "Archive trop ancienne : deploy/memoire manque (le canal ne porte pas encore la mémoire)."
  info "$("$TRAVAIL/dashu/dashu" version)"
}

# Binaire dans /usr/local/bin, le reste de l'archive dans /opt/memoire/share
# (services, scripts), remplacé d'un coup.
installer_archive() {
  install -d /opt/memoire
  install -m 755 "$TRAVAIL/dashu/dashu" /usr/local/bin/.dashu.new
  mv -f /usr/local/bin/.dashu.new /usr/local/bin/dashu
  rm -rf "$SHARE.new" "$SHARE.old"
  cp -a "$TRAVAIL/dashu" "$SHARE.new"
  rm -f "$SHARE.new/dashu"
  [ -d "$SHARE" ] && mv "$SHARE" "$SHARE.old"
  mv "$SHARE.new" "$SHARE"
  rm -rf "$SHARE.old"
  printf '%s\n' "$CANAL" >/etc/memoire/branch
  /usr/local/bin/dashu version | awk '{print $3}' >/etc/memoire/deployed-commit
}

# ---------- Configuration ----------

utilisateur_et_dossiers() {
  id memoire >/dev/null 2>&1 || useradd --system --home-dir /var/lib/memoire --shell /usr/sbin/nologin memoire
  # /srv/memoire reste à root ; seuls les dossiers de données sont à memoire.
  install -d -m 755 /srv/memoire /etc/memoire
  install -d -o memoire -g memoire -m 750 /var/lib/memoire /srv/memoire/vault /srv/memoire/runs /srv/memoire/comptes
  # Les sauvegardes sont à root (0700) : memoire, qui écrit dans le vault, ne
  # doit ni y lire ni y poser de lien que root suivrait en restaurant. Une
  # installation d'avant ce réglage les avait à memoire : root les reprend
  # (chown -h : sans suivre de lien).
  if [ -d /var/backups/memoire ] && [ "$(stat -c %u /var/backups/memoire)" != 0 ]; then
    info "Les sauvegardes passent à root (elles étaient à memoire)."
    chown -hR root:root /var/backups/memoire
  fi
  install -d -o root -g root -m 700 /var/backups/memoire
  if ! mountpoint -q /var/backups/memoire; then
    warn "Rien n'est monté sur /var/backups/memoire : les sauvegardes resteraient sur le disque du système."
  fi
  if ! mountpoint -q /srv/memoire/vault; then
    warn "Rien n'est monté sur /srv/memoire/vault : le vault est sur le disque du système (Proxmox : pct set <ID> -mp0 …)."
  fi
}

# Aucun secret ici : les jetons se créent avec memoire-jeton, et seule leur
# empreinte est gardée.
ecrire_configuration() {
  if [ -f "$ENV_FILE" ]; then
    info "Configuration existante gardée ($ENV_FILE)."
    return
  fi
  (
    umask 027
    {
      echo "DATABASE_URL=sqlite:///var/lib/memoire/index.db"
      echo "MEMOIRE_VAULT=/srv/memoire/vault"
      echo "MEMOIRE_RUNS=/srv/memoire/runs"
    } >"$ENV_FILE"
  )
  chown root:memoire "$ENV_FILE"
  chmod 640 "$ENV_FILE"
}

# ---------- Services ----------

# Le shell ouvert par `pct enter` n'a pas toujours /usr/local/sbin ni
# /usr/local/bin dans son PATH : memoire-jeton, memoire-update… n'y seraient
# pas trouvés. On les ajoute une fois au ~/.bashrc de root, avec une marque
# pour ne jamais doubler la ligne.
chemin_root() {
  local rc=/root/.bashrc marque='# PATH ajouté par memoire'
  grep -qF "$marque" "$rc" 2>/dev/null && return 0
  printf '\n%s\nexport PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/sbin:$PATH"\n' "$marque" >>"$rc" || true
}

installer_scripts() {
  # Toutes les commandes memoire-* du dossier (sans extension : ni .service,
  # ni .timer), comme memoire-update.
  local f script
  for f in "$SHARE"/deploy/memoire/memoire-*; do
    script="$(basename "$f")"
    [ -f "$f" ] && [ -x "$f" ] && [[ "$script" != *.* ]] || continue
    install -m 755 "$f" "/usr/local/sbin/.$script.new"
    mv -f "/usr/local/sbin/.$script.new" "/usr/local/sbin/$script"
  done
  chemin_root
}

installer_services() {
  say "Services"
  local d="$SHARE/deploy/memoire"
  install -m 644 "$d/memoire.service" "$d/memoire-backup.service" "$d/memoire-backup.timer" /etc/systemd/system/
  install -d /etc/systemd/system/memoire.service.d
  install -m 644 "$d/hardening.conf" /etc/systemd/system/memoire.service.d/
  installer_scripts
  systemctl daemon-reload
  systemctl enable memoire memoire-backup.timer >/dev/null 2>&1
  systemctl start memoire-backup.timer
  systemctl restart memoire
  if ! repond; then
    # Le durcissement n'est jamais retiré en silence : sans lui, le service
    # tournerait moins protégé sans que personne le sache.
    journalctl -u memoire -n 30 --no-pager || true
    die "La mémoire ne démarre pas (le durcissement systemd, hardening.conf, est gardé). Lis le journal : journalctl -u memoire -n 50. Si le conteneur refuse une option, retire-la à la main de /etc/systemd/system/memoire.service.d/hardening.conf, puis : systemctl daemon-reload && systemctl restart memoire."
  fi
  info "La mémoire répond sur la machine (127.0.0.1:3100)."
}

# ---------- Tailscale ----------

configurer_tailscale() {
  say "Tailscale"
  if [ ! -c /dev/net/tun ]; then
    warn "/dev/net/tun manque : Tailscale ne peut pas tourner ici."
    if [ "$(systemd-detect-virt -c 2>/dev/null || true)" = lxc ]; then
      info "C'est un conteneur LXC. Sur l'hôte Proxmox, ajoute ces deux lignes à /etc/pve/lxc/<numéro>.conf :"
      info "  lxc.cgroup2.devices.allow: c 10:200 rwm"
      info "  lxc.mount.entry: /dev/net/tun dev/net/tun none bind,create=file"
      info "puis redémarre le conteneur (pct reboot <numéro>) et relance ce script."
    fi
    return 1
  fi
  if ! command -v tailscale >/dev/null; then
    info "Installation de Tailscale (script officiel de tailscale.com)."
    curl -fsSL https://tailscale.com/install.sh | sh >/dev/null
  fi
  if ! tailscale status >/dev/null 2>&1; then
    info "Ouvre le lien qui va s'afficher pour relier cette machine à ton compte Tailscale (nom : memoire)."
    tailscale up --hostname memoire
  fi
  TS_NOM="$(tailscale status --json | jq -r '.Self.DNSName // empty' | sed 's/\.$//')"
  [ -n "$TS_NOM" ] || {
    warn "Tailscale ne donne pas de nom à cette machine."
    return 1
  }
  if [ "$(tailscale status --json | jq -r '.CurrentTailnet.MagicDNSEnabled // false')" != true ]; then
    warn "MagicDNS est coupé : active-le dans la console Tailscale (DNS > MagicDNS), sinon $TS_NOM ne sera pas trouvé."
  fi
  info "Si Tailscale affiche un lien pour activer HTTPS, ouvre-le : le script attend."
  # Jamais Funnel : la mémoire ne doit être joignable que depuis le tailnet.
  tailscale serve --bg 3100
  info "La mémoire est publiée sur https://$TS_NOM (tailnet seulement)."
}

# ---------- Fin ----------

resume() {
  say "${VERT}C'est prêt${NORMAL}"
  if [ -n "${TS_NOM:-}" ]; then
    info "Adresse        : https://$TS_NOM  (MCP : https://$TS_NOM/mcp)"
  else
    info "Adresse        : http://127.0.0.1:3100 (sur la machine seulement : Tailscale n'est pas en place)"
  fi
  info "Version        : $(/usr/local/bin/dashu version)"
  echo
  info "Crée les trois jetons (chacun ne s'affiche qu'une fois : copie-le tout de suite) :"
  info "  memoire-jeton creer claude ecriture"
  info "  memoire-jeton creer claude-auto journal"
  info "  memoire-jeton creer dashu lecture"
  echo
  info "Mettre à jour         : memoire-update"
  info "Sauvegarde            : chaque nuit à 3 h 45 dans /var/backups/memoire ; restaurer : memoire-restore"
  info "Épingler une note     : memoire-epingler <slug>   (jamais par MCP ; retirer : memoire-epingler --retirer <slug>)"
  info "Administration (atelier) : memoire-admin, commande forcée de la clé atelier-memoire-admin (six actions ; aucune clé n'est créée ici)"
  info "Journal               : journalctl -u memoire"
}

installation_neuve() {
  paquets_de_base
  install -d /etc/memoire
  utilisateur_et_dossiers
  obtenir_archive
  installer_archive
  ecrire_configuration
  installer_services
  TS_NOM=""
  if [ -z "$SANS_TAILSCALE" ] && ! configurer_tailscale; then
    warn "Tailscale n'est pas en place : la mémoire ne répond que sur cette machine. Corrige, puis relance ce script."
  fi
  resume
}

# Machine déjà installée : binaire et scripts à jour (memoire-update, ou
# l'archive donnée), services remis en place, Tailscale repris ; la
# configuration et les données ne bougent pas.
relance() {
  say "La mémoire est déjà installée : mise à jour, configuration et données gardées"
  [ -n "$CANAL_DONNE" ] || [ ! -f /etc/memoire/branch ] || CANAL="$(cat /etc/memoire/branch)"
  paquets_de_base
  utilisateur_et_dossiers
  if [ -n "$ARCHIVE" ]; then
    obtenir_archive
    installer_archive
  else
    memoire-update || warn "La mise à jour n'a pas abouti (voir ci-dessus)."
  fi
  installer_services
  TS_NOM=""
  if [ -z "$SANS_TAILSCALE" ] && ! configurer_tailscale; then
    warn "Tailscale n'est pas en place : la mémoire ne répond que sur cette machine."
  fi
  resume
}

# ---------- Point d'entrée ----------

usage() {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" 2>/dev/null | sed '$d; s/^# \{0,1\}//'
  exit 2
}

main() {
  CANAL=v1 CANAL_DONNE="" ARCHIVE="" SANS_TAILSCALE="" TS_NOM=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --canal) CANAL="${2:?--canal stable|v1}" CANAL_DONNE=1 && shift ;;
      --archive) ARCHIVE="$(realpath "${2:?--archive <fichier>}")" && shift ;;
      --sans-tailscale) SANS_TAILSCALE=1 ;;
      -h | --help) usage ;;
      *) die "Option inconnue : $1 (voir --help)." ;;
    esac
    shift
  done
  [ -z "$ARCHIVE" ] || [ -f "$ARCHIVE" ] || die "Archive introuvable : $ARCHIVE"

  verifier_machine
  # Aucune commande lancée ensuite ne lit l'entrée du script (curl | bash).
  exec </dev/null

  TRAVAIL="$(mktemp -d)"
  trap 'rm -rf "$TRAVAIL"' EXIT

  if [ -f "$ENV_FILE" ] && [ -x /usr/local/bin/dashu ]; then
    relance
  else
    installation_neuve
  fi
}

main "$@"
