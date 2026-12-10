#!/usr/bin/env bash
# Installe l'atelier : Claude Code sur le serveur, piloté par Remote Control
# (SPEC, « Atelier », étape 2). Tourne DANS le conteneur atelier (Debian 13,
# non privilégié, nesting=1), lancé par creer.sh depuis l'hôte Proxmox, ou à
# la main :
#
#   curl -fsSL https://raw.githubusercontent.com/moreauremi/dashu/v1/deploy/atelier/install.sh | bash
#
# Le script ne pose aucune question. Il installe :
#   - les paquets (tmux, git, jq, curl, bubblewrap, socat, build-essential,
#     Node.js, unattended-upgrades) ;
#   - Claude Code par le dépôt apt signé d'Anthropic (canal stable), après
#     vérification de l'empreinte de la clé ; le binaire appartient à root ;
#   - Rust (rustup) sous l'utilisateur atelier ;
#   - les fichiers de deploy/atelier, pris dans l'archive du canal v1 (la même
#     que celle de dashu), vérifiée par SHA256SUMS : réglages imposés
#     (/etc/claude-code), hooks, commandes atelier-*, services et timers ;
#   - l'utilisateur atelier (sans sudo, sans mot de passe) et ses dossiers ;
#   - Tailscale : la première fois, un lien à ouvrir s'affiche (creer.sh le
#     présente comme la première question).
#
# Il ne touche jamais aux jetons (atelier-secret), aux clés SSH (creer.sh),
# aux connexions des comptes (atelier-connexion) ni aux données de
# /srv/atelier. Relancé, il met tout à jour et remet en place ce qui manque.
#
#   bash install.sh [options]
#
#   --canal stable|v1       suite de versions suivie (v1 par défaut)
#   --archive <fichier>     installe cette archive au lieu de la télécharger
#                           (tests de la CI)
#   --sans-tailscale        n'installe ni ne configure Tailscale (tests de la CI)
#   --sans-claude           n'installe pas Claude Code (tests de la CI)
#   --sans-rust             n'installe pas Rust (tests de la CI)
#
# DASHU_TELECHARGEMENT remplace l'adresse du dossier qui contient les
# archives et SHA256SUMS (tests de la CI, tests/deploy/atelier.sh).
#
# Tout le script est dans des fonctions, appelées par la dernière ligne :
# avec « curl … | bash », bash lit ainsi tout le script avant d'exécuter quoi
# que ce soit, et aucune commande ne peut avaler la suite du téléchargement.
set -euo pipefail

REPO_URL="https://github.com/moreauremi/dashu"
SHARE=/opt/atelier/share
LIB=/usr/local/lib/atelier
COMPTES=(compte1 compte2)
# Dépôt apt d'Anthropic (doc : code.claude.com/docs/en/setup, « Install with
# Linux package managers »).
CLE_URL="https://downloads.claude.ai/keys/claude-code.asc"
CLE_EMPREINTE="31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE"
APT_DEPOT="https://downloads.claude.ai/claude-code/apt/stable stable main"
# Versions minimales (SPEC, « Prérequis ») : --settings après remote-control
# (2.1.321), date de fin de connexion (2.1.318).
CLAUDE_MIN="2.1.321"
export DEBIAN_FRONTEND=noninteractive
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
  [ "$(id -u)" -eq 0 ] || die "À lancer en root (dans le conteneur atelier)."
  [ "$(uname -s)" = Linux ] || die "Ce script installe l'atelier sur Linux (Debian)."
  [ -d /run/systemd/system ] || die "systemd est nécessaire et ne tourne pas ici."
  command -v apt-get >/dev/null || die "Ce script vise Debian et ses dérivées (apt)."
  case "$(uname -m)" in
    x86_64 | amd64) ARCH=x86_64 ;;
    aarch64 | arm64) ARCH=aarch64 ;;
    *) die "Processeur $(uname -m) non pris en charge : x86_64 ou aarch64 (ARM 64 bits) seulement." ;;
  esac
}

paquets_de_base() {
  say "Paquets du système"
  apt-get update -q
  # bubblewrap et socat : le bac à sable de Claude Code sous Linux (doc).
  apt-get install -y -q curl ca-certificates gnupg tmux git jq bubblewrap socat \
    build-essential pkg-config nodejs npm openssh-client unattended-upgrades \
    tar gzip util-linux procps tzdata >/dev/null
  # Mises à jour de sécurité de Debian chaque jour (unattended-upgrades).
  # claude-code n'y passe pas : atelier-update s'en charge, avec le
  # redémarrage des serveurs.
  cat >/etc/apt/apt.conf.d/20auto-upgrades <<'EOF'
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
EOF
}

# ---------- Version à installer ----------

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

# Télécharge l'archive, la vérifie et l'extrait dans $TRAVAIL/dashu.
obtenir_archive() {
  local nom="dashu-$ARCH-linux.tar.gz" base
  if [ -n "$ARCHIVE" ]; then
    say "Archive locale $ARCHIVE"
    cp "$ARCHIVE" "$TRAVAIL/$nom"
  else
    base="$(url_versions)"
    say "Téléchargement des fichiers de l'atelier ($CANAL, $ARCH)"
    curl -fsSL --retry 3 -o "$TRAVAIL/SHA256SUMS" "$base/SHA256SUMS" ||
      die "Téléchargement impossible : $base/SHA256SUMS (pas encore de version publiée sur ce canal ?)."
    curl -fsSL --retry 3 -o "$TRAVAIL/$nom" "$base/$nom" || die "Téléchargement impossible : $base/$nom."
    (cd "$TRAVAIL" && grep "  $nom\$" SHA256SUMS | sha256sum -c --quiet -) ||
      die "L'archive ne correspond pas à son empreinte (SHA256SUMS) : rien n'est installé."
    info "Empreinte SHA-256 vérifiée."
  fi
  tar -xzf "$TRAVAIL/$nom" -C "$TRAVAIL"
  [ -d "$TRAVAIL/dashu/deploy/atelier" ] ||
    die "Archive trop ancienne : deploy/atelier manque (le canal ne porte pas encore l'atelier)."
}

# Le contenu de l'archive (sans le binaire dashu, inutile ici) dans
# /opt/atelier/share, remplacé d'un coup.
installer_archive() {
  install -d -m 755 /opt/atelier
  rm -rf "$SHARE.new" "$SHARE.old"
  cp -a "$TRAVAIL/dashu" "$SHARE.new"
  rm -f "$SHARE.new/dashu"
  chown -R root:root "$SHARE.new"
  [ -d "$SHARE" ] && mv "$SHARE" "$SHARE.old"
  mv "$SHARE.new" "$SHARE"
  rm -rf "$SHARE.old"
  install -d -m 755 /etc/atelier
  printf '%s\n' "$CANAL" >/etc/atelier/branch
}

# ---------- Utilisateur et dossiers ----------

utilisateur_et_dossiers() {
  say "Utilisateur atelier et dossiers"
  if ! id atelier >/dev/null 2>&1; then
    # Compte système, sans mot de passe (verrouillé), sans sudo. bash comme
    # shell : Claude Code lance ses commandes avec.
    useradd --system --create-home --home-dir /home/atelier --shell /bin/bash atelier
  fi
  if id -nG atelier | tr ' ' '\n' | grep -xE 'sudo|wheel|adm' >/dev/null; then
    die "L'utilisateur atelier appartient à un groupe d'administration (sudo, wheel ou adm) : retire-le (gpasswd -d atelier <groupe>), puis relance."
  fi
  passwd -l atelier >/dev/null 2>&1 || true
  install -d -o atelier -g atelier -m 750 /home/atelier
  install -d -o atelier -g atelier -m 700 /home/atelier/.ssh

  # /srv/atelier : le second disque (ssd2), monté par creer.sh.
  if ! mountpoint -q /srv/atelier; then
    warn "Rien n'est monté sur /srv/atelier : profils et clones sont sur le disque du système (Proxmox : pct set <ID> -mp0 …)."
  fi
  install -d -o root -g root -m 755 /srv/atelier /srv/atelier/profils /srv/atelier/code
  install -d -o atelier -g atelier -m 755 /srv/atelier/cache
  install -d -o atelier -g atelier -m 755 /srv/atelier/cache/cargo /srv/atelier/cache/npm /srv/atelier/cache/ci
  local c
  for c in "${COMPTES[@]}"; do
    install -d -o atelier -g atelier -m 700 "/srv/atelier/profils/$c"
    install -d -o atelier -g atelier -m 755 "/srv/atelier/code/$c"
  done

  # Secrets : à root, fermés (atelier-secret les écrit).
  install -d -o root -g root -m 755 /etc/atelier
  install -d -o root -g root -m 700 /etc/atelier/secrets
  # État lisible par atelier et ses hooks ; Taildrop fermé.
  install -d -o root -g root -m 755 /var/lib/atelier
  install -d -o root -g root -m 700 /var/lib/atelier/taildrop
}

# ---------- Claude Code ----------

depot_anthropic() {
  local cle=/etc/apt/keyrings/claude-code.asc tmp empreintes
  install -d -m 755 /etc/apt/keyrings
  tmp="$(mktemp)"
  curl -fsSL --retry 3 -o "$tmp" "$CLE_URL" || die "Clé du dépôt d'Anthropic introuvable ($CLE_URL)."
  # Une seule empreinte, et la bonne (doc : « The only fingerprint gpg prints
  # should be 31DDDE24…BAA929FF1A7ECACE »).
  empreintes="$(gpg --show-keys --with-colons "$tmp" 2>/dev/null | awk -F: '$1=="fpr" {print $10}' | sort -u)"
  if [ "$empreintes" != "$CLE_EMPREINTE" ]; then
    rm -f "$tmp"
    die "La clé téléchargée n'a pas l'empreinte attendue ($CLE_EMPREINTE) : rien n'est installé."
  fi
  install -m 644 "$tmp" "$cle"
  rm -f "$tmp"
  printf 'deb [signed-by=%s] %s\n' "$cle" "$APT_DEPOT" >/etc/apt/sources.list.d/claude-code.list
  info "Dépôt apt d'Anthropic (canal stable), clé $CLE_EMPREINTE vérifiée."
}

installer_claude() {
  say "Claude Code (dépôt apt d'Anthropic)"
  depot_anthropic
  apt-get update -q
  apt-get install -y -q claude-code >/dev/null
  local v
  v="$(dpkg-query -W -f='${Version}' claude-code 2>/dev/null || true)"
  [ -n "$v" ] || die "Le paquet claude-code ne s'est pas installé."
  info "Claude Code $v ($(command -v claude), à root)"
  if ! dpkg --compare-versions "$v" ge "$CLAUDE_MIN"; then
    warn "Claude Code $v est plus ancien que $CLAUDE_MIN (SPEC, « Prérequis ») : certaines fonctions manqueront."
  fi
}

# Rust sous atelier : chaîne d'outils dans /home/atelier (hors d'atteinte du
# bac à sable), registre de Cargo dans /srv/atelier/cache/cargo (voir
# atelier-serveur). rustup vient de son script officiel, comme Tailscale.
# À vérifier sur place : cargo avec CARGO_HOME=/srv/atelier/cache/cargo et les
# proxys de rustup dans /home/atelier/.cargo/bin.
installer_rust() {
  say "Rust (rustup, sous atelier)"
  local env_rust=(env -i HOME=/home/atelier USER=atelier PATH=/home/atelier/.cargo/bin:/usr/local/bin:/usr/bin:/bin
    RUSTUP_HOME=/home/atelier/.rustup CARGO_HOME=/home/atelier/.cargo LANG=C.UTF-8)
  if [ -x /home/atelier/.cargo/bin/rustup ]; then
    runuser -u atelier -- "${env_rust[@]}" rustup update stable >/dev/null 2>&1 ||
      warn "rustup update n'a pas abouti."
  else
    curl -fsSL --proto '=https' --tlsv1.2 https://sh.rustup.rs -o "$TRAVAIL/rustup-init.sh" ||
      die "Script d'installation de Rust introuvable (sh.rustup.rs)."
    chmod 755 "$TRAVAIL" "$TRAVAIL/rustup-init.sh"
    runuser -u atelier -- "${env_rust[@]}" sh "$TRAVAIL/rustup-init.sh" -y --no-modify-path \
      --profile minimal --default-toolchain stable -c clippy -c rustfmt >/dev/null
  fi
  info "$(runuser -u atelier -- "${env_rust[@]}" rustc --version 2>/dev/null || echo 'rustc introuvable')"
}

# ---------- Fichiers de l'atelier ----------

# install <mode> <source> <destination>, par renommage (jamais de fichier à
# moitié écrit).
poser() {
  local mode="$1" src="$2" dst="$3"
  install -o root -g root -m "$mode" "$src" "$(dirname "$dst")/.$(basename "$dst").new"
  mv -f "$(dirname "$dst")/.$(basename "$dst").new" "$dst"
}

installer_fichiers() {
  say "Réglages imposés, hooks et commandes"
  local d="$SHARE/deploy/atelier" f

  # Commandes de root (sbin) et commandes que Claude appelle (bin), à root.
  for f in atelier-connexion atelier-etat atelier-update atelier-secret atelier-taildrop atelier-claudemd; do
    poser 755 "$d/$f" "/usr/local/sbin/$f"
  done
  for f in atelier-ci atelier-dashu atelier-memoire atelier-portfolio; do
    poser 755 "$d/$f" "/usr/local/bin/$f"
  done

  # /usr/local/lib/atelier : à root, comme tous ses parents.
  install -d -o root -g root -m 755 "$LIB" "$LIB/git-hooks"
  poser 755 "$d/memoire-entetes" "$LIB/memoire-entetes"
  poser 755 "$d/atelier-serveur" "$LIB/atelier-serveur"
  # Le dossier des hooks git reste vide : core.hooksPath y pointe.
  find "$LIB/git-hooks" -mindepth 1 -delete

  # Hooks de Claude Code (deploy/atelier/hooks/*.sh), remplacés d'un coup.
  rm -rf "$LIB/hooks.new" "$LIB/hooks.old"
  install -d -o root -g root -m 755 "$LIB/hooks.new"
  local n=0
  for f in "$d"/hooks/*.sh; do
    [ -f "$f" ] || continue
    install -o root -g root -m 755 "$f" "$LIB/hooks.new/"
    n=$((n + 1))
  done
  [ -d "$LIB/hooks" ] && mv "$LIB/hooks" "$LIB/hooks.old"
  mv "$LIB/hooks.new" "$LIB/hooks"
  rm -rf "$LIB/hooks.old"
  if [ "$n" -eq 0 ]; then
    warn "Aucun hook dans l'archive (deploy/atelier/hooks) : mémoire et gardien inactifs dans les sessions."
  else
    info "$n hooks dans $LIB/hooks"
  fi

  # Réglages imposés et CLAUDE.md de l'atelier : à root, lisibles par tous.
  install -d -o root -g root -m 755 /etc/claude-code
  jq empty "$d/managed-settings.json" || die "managed-settings.json n'est pas du JSON valide : rien n'est remplacé."
  poser 644 "$d/managed-settings.json" /etc/claude-code/managed-settings.json
  poser 644 "$d/CLAUDE-atelier.md" /etc/claude-code/CLAUDE.md

  # git : push par SSH, hooks de dépôt coupés.
  poser 644 "$d/gitconfig" /etc/gitconfig
  cles_github
}

# Clés SSH publiées par GitHub (api.github.com/meta), pour
# StrictHostKeyChecking=yes au push. Gardées telles quelles si l'API ne
# répond pas.
cles_github() {
  local tmp="$TRAVAIL/github_known_hosts"
  if curl -fsSL --retry 3 --max-time 20 -H 'Accept: application/vnd.github+json' https://api.github.com/meta |
    jq -r '.ssh_keys[]? | select(test("^(ssh-ed25519|ecdsa-sha2-nistp256|ssh-rsa) [A-Za-z0-9+/=]+$")) | "github.com " + .' >"$tmp" &&
    [ -s "$tmp" ]; then
    poser 644 "$tmp" "$LIB/github_known_hosts"
    info "Clés SSH de GitHub notées ($(wc -l <"$tmp") clés)."
  elif [ -s "$LIB/github_known_hosts" ]; then
    warn "api.github.com/meta ne répond pas : clés SSH de GitHub gardées telles quelles."
  else
    warn "api.github.com/meta ne répond pas : pas de clé SSH de GitHub, le push échouera. Relance ce script plus tard."
  fi
}

# Le shell ouvert par `pct enter` n'a pas toujours /usr/local/sbin dans son
# PATH : atelier-connexion n'y serait pas trouvé. Une ligne ajoutée une fois.
chemin_root() {
  local rc=/root/.bashrc marque='# PATH ajouté par atelier'
  grep -qF "$marque" "$rc" 2>/dev/null && return 0
  # shellcheck disable=SC2016 # le $PATH écrit dans .bashrc doit rester littéral
  printf '\n%s\nexport PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/sbin:$PATH"\n' "$marque" >>"$rc" || true
}

# ---------- Services ----------

installer_services() {
  say "Services"
  local d="$SHARE/deploy/atelier" f c
  for f in atelier@.service atelier-etat.service atelier-etat.timer atelier-update.service \
    atelier-update.timer atelier-taildrop.service atelier-taildrop.timer; do
    poser 644 "$d/$f" "/etc/systemd/system/$f"
  done
  systemctl daemon-reload
  systemctl enable --now atelier-etat.timer atelier-update.timer atelier-taildrop.timer >/dev/null 2>&1
  for c in "${COMPTES[@]}"; do
    systemctl enable "atelier@$c" >/dev/null 2>&1
  done
  chemin_root

  # Les serveurs ne démarrent que s'ils peuvent marcher : Claude Code, les
  # deux jetons, un compte connecté. Sinon creer.sh (ou atelier-connexion)
  # s'en charge plus tard.
  [ -z "$SANS_CLAUDE" ] || return 0
  for c in "${COMPTES[@]}"; do
    if [ ! -s /etc/atelier/secrets/MEMOIRE_TOKEN ] || [ ! -s /etc/atelier/secrets/MEMOIRE_TOKEN_AUTO ]; then
      info "atelier@$c : pas encore démarré (jetons de la mémoire absents : creer.sh les pose)."
      continue
    fi
    if ! runuser -u atelier -- env -i HOME=/home/atelier PATH=/usr/local/bin:/usr/bin:/bin \
      CLAUDE_CONFIG_DIR="/srv/atelier/profils/$c" claude auth status >/dev/null 2>&1; then
      info "atelier@$c : pas encore démarré ($c n'est pas connecté : atelier-connexion $c)."
      continue
    fi
    # Profil prêt (confiance, MCP) : ne redémarre que s'il a changé.
    atelier-connexion --preparer "$c" || warn "Profil de $c : préparation incomplète."
    systemctl start "atelier@$c" || warn "atelier@$c ne démarre pas : journalctl -u atelier@$c -n 50"
  done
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
      info "puis redémarre le conteneur (pct reboot <numéro>) et relance ce script (creer.sh le fait seul)."
    fi
    return 1
  fi
  if ! command -v tailscale >/dev/null; then
    info "Installation de Tailscale (script officiel de tailscale.com)."
    curl -fsSL https://tailscale.com/install.sh | sh >/dev/null
  fi
  if ! tailscale status >/dev/null 2>&1; then
    # Jamais d'étiquette (--advertise-tags) : Taildrop ne livre pas à un
    # appareil étiqueté (doc de Tailscale).
    info "Ouvre le lien qui va s'afficher pour relier l'atelier à ton compte Tailscale (nom : atelier)."
    tailscale up --hostname atelier
  fi
  TS_NOM="$(tailscale status --json | jq -r '.Self.DNSName // empty' | sed 's/\.$//')"
  [ -n "$TS_NOM" ] || {
    warn "Tailscale ne donne pas de nom à cette machine."
    return 1
  }
  if [ "$(tailscale status --json | jq -r '.CurrentTailnet.MagicDNSEnabled // false')" != true ]; then
    warn "MagicDNS est coupé : active-le dans la console Tailscale (DNS > MagicDNS) ; l'atelier trouve dashu, memoire et portfolio par leur nom."
  fi
  if [ "$(tailscale status --json | jq -r '(.Self.Tags // []) | length')" != 0 ]; then
    warn "L'atelier porte une étiquette Tailscale : Taildrop ne lui livrera rien (CLAUDE.md depuis le PC)."
  fi
  info "Atelier sur le tailnet : $TS_NOM ($(tailscale ip -4 2>/dev/null | head -1))"
}

# ---------- Fin ----------

resume() {
  say "${VERT}Atelier installé${NORMAL}"
  info "Claude Code    : $(dpkg-query -W -f='${Version}' claude-code 2>/dev/null || echo 'non installé')"
  info "Tailscale      : ${TS_NOM:-non configuré}"
  info "Réglages       : /etc/claude-code/managed-settings.json, /etc/claude-code/CLAUDE.md"
  info "Serveurs       : atelier@compte1, atelier@compte2 (systemctl status 'atelier@*')"
  echo
  info "Jetons de la mémoire : posés par creer.sh (atelier-secret), jamais à la main."
  info "Connecter un compte  : atelier-connexion compte1   (puis compte2)"
  info "État                 : atelier-etat"
  info "Voir un serveur      : runuser -u atelier -- tmux -S /run/atelier/compte1/tmux attach"
  info "Journal              : journalctl -u atelier@compte1"
}

# ---------- Point d'entrée ----------

usage() {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" 2>/dev/null | sed '$d; s/^# \{0,1\}//'
  exit 2
}

main() {
  CANAL=v1 CANAL_DONNE="" ARCHIVE="" SANS_TAILSCALE="" SANS_CLAUDE="" SANS_RUST="" TS_NOM=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --canal) CANAL="${2:?--canal stable|v1}" CANAL_DONNE=1 && shift ;;
      --archive) ARCHIVE="$(realpath "${2:?--archive <fichier>}")" && shift ;;
      --sans-tailscale) SANS_TAILSCALE=1 ;;
      --sans-claude) SANS_CLAUDE=1 ;;
      --sans-rust) SANS_RUST=1 ;;
      -h | --help) usage ;;
      *) die "Option inconnue : $1 (voir --help)." ;;
    esac
    shift
  done
  [ -z "$ARCHIVE" ] || [ -f "$ARCHIVE" ] || die "Archive introuvable : $ARCHIVE"

  verifier_machine
  # Aucune commande lancée ensuite ne lit l'entrée du script (curl | bash).
  exec </dev/null
  # Relance : le canal noté la première fois, sauf --canal.
  [ -n "$CANAL_DONNE" ] || [ ! -f /etc/atelier/branch ] || CANAL="$(cat /etc/atelier/branch)"

  TRAVAIL="$(mktemp -d)"
  trap 'rm -rf "$TRAVAIL"' EXIT

  paquets_de_base
  utilisateur_et_dossiers
  obtenir_archive
  installer_archive
  [ -n "$SANS_CLAUDE" ] || installer_claude
  [ -n "$SANS_RUST" ] || installer_rust
  installer_fichiers
  if [ -z "$SANS_TAILSCALE" ] && ! configurer_tailscale; then
    warn "Tailscale n'est pas en place : ni mémoire, ni dashu, ni Taildrop. Corrige, puis relance ce script."
  fi
  installer_services
  resume
}

main "$@"
