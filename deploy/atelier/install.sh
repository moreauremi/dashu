#!/usr/bin/env bash
# Installe l'atelier : Claude Code sur le serveur, piloté par Remote Control
# (SPEC, « Atelier », étape 2). Tourne DANS le conteneur atelier (Debian 13,
# non privilégié, nesting=1), lancé par creer.sh depuis l'hôte Proxmox, ou à
# la main, toujours avec l'empreinte d'un commit relu (constats I3 et I8 :
# jamais la branche v1, que l'atelier peut écrire) :
#
#   C=<empreinte complète du commit relu>
#   curl -fsSL "https://raw.githubusercontent.com/moreauremi/dashu/$C/deploy/atelier/install.sh" | bash -s -- --commit "$C"
#
# Le script ne pose aucune question. Il installe :
#   - les paquets (tmux, git, jq, curl, bubblewrap, socat, python3,
#     build-essential, Node.js, unattended-upgrades) ;
#   - Claude Code par le dépôt apt signé d'Anthropic (canal stable), après
#     vérification de l'empreinte de la clé ; le binaire appartient à root ;
#   - le filtre seccomp du bac à sable (npm : @anthropic-ai/sandbox-runtime),
#     qui refuse les sockets Unix aux commandes de Claude ;
#   - Chromium (paquets Debian chromium et chromium-headless-shell), pour les
#     captures d'écran de dashu ;
#   - Rust (rustup) sous l'utilisateur atelier ;
#   - les fichiers de deploy/atelier, pris dans l'archive des sources de CE
#     commit (github.com/moreauremi/dashu/archive/<empreinte>.tar.gz : le
#     contenu est celui du commit relu, quoi que devienne v1) : réglages
#     imposés (/etc/claude-code), hooks, commandes atelier-*, services ;
#   - l'utilisateur atelier (sans sudo, sans mot de passe) et ses dossiers ;
#   - le gardien des clés : l'utilisateur atelier-cles (sans shell ni
#     connexion), seul à détenir les clés SSH (GitHub, dashu et memoire)
#     et, par son relais, les jetons de la mémoire ;
#   - Tailscale : la première fois, un lien à ouvrir s'affiche (creer.sh le
#     présente comme la première question).
#
# Il ne touche jamais aux jetons (atelier-secret, jeton GitHub compris), aux
# clés SSH (creer.sh, qui les fait générer sous atelier-cles),
# aux connexions des comptes (atelier-connexion) ni aux données de
# /srv/atelier. Relancé, il met tout à jour et remet en place ce qui manque.
#
#   bash install.sh [options]
#
#   --commit <empreinte>    le commit relu dont viennent les fichiers (exigé,
#                           sauf avec --archive)
#   --archive <fichier>     installe cette archive (dashu/deploy/atelier) au
#                           lieu de la télécharger (tests de la CI)
#   --sans-tailscale        n'installe ni ne configure Tailscale (tests de la CI)
#   --sans-claude           n'installe ni Claude Code, ni son filtre seccomp, ni
#                           Chromium (tests de la CI : les paquets chromium
#                           n'existent pas sur Ubuntu)
#   --sans-rust             n'installe pas Rust (tests de la CI)
#
# Relancé sans --commit, il reprend l'empreinte notée la première fois
# (/etc/atelier/commit).
#
# Tout le script est dans des fonctions, appelées par la dernière ligne :
# avec « curl … | bash », bash lit ainsi tout le script avant d'exécuter quoi
# que ce soit, et aucune commande ne peut avaler la suite du téléchargement.
set -euo pipefail

REPO_URL="https://github.com/moreauremi/dashu"
SHARE=/opt/atelier/share
LIB=/usr/local/lib/atelier
COMPTES=(compte1)
# Dépôt apt d'Anthropic (doc : code.claude.com/docs/en/setup, « Install with
# Linux package managers »).
CLE_URL="https://downloads.claude.ai/keys/claude-code.asc"
CLE_EMPREINTE="31DDDE24DDFAB679F42D7BD2BAA929FF1A7ECACE"
APT_DEPOT="https://downloads.claude.ai/claude-code/apt/stable stable main"
# Versions minimales (SPEC, « Prérequis ») : --remote-control avec un nom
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
    x86_64 | amd64 | aarch64 | arm64) ;;
    *) die "Processeur $(uname -m) non pris en charge : x86_64 ou aarch64 (ARM 64 bits) seulement." ;;
  esac
}

paquets_de_base() {
  say "Paquets du système"
  apt-get update -q
  # bubblewrap et socat : le bac à sable de Claude Code sous Linux (doc).
  # Le paquet de l'analyseur de bash (shellcheck) : la CI le lance sur tout le
  # bash du dépôt ; sans lui ici, ses refus n'apparaissaient qu'après l'envoi.
  # DPkg::Lock::Timeout : un autre apt-get en cours (run 450 de la CI) fait attendre au lieu d'échouer.
  apt-get -o DPkg::Lock::Timeout=120 install -y -q curl ca-certificates gnupg tmux git jq shellcheck bubblewrap socat python3 \
    build-essential pkg-config nodejs npm openssh-client unattended-upgrades \
    tar gzip util-linux procps tzdata >/dev/null
  # Mises à jour de sécurité de Debian chaque jour (unattended-upgrades).
  # claude-code n'y passe pas : atelier-update s'en charge, avec le
  # redémarrage des sessions.
  cat >/etc/apt/apt.conf.d/20auto-upgrades <<'EOF'
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
EOF
}

# ---------- Fichiers à installer ----------

# Les fichiers de CE commit, dans $TRAVAIL/dashu : l'archive des sources que
# GitHub sert pour une empreinte donnée (son contenu ne change pas quand v1
# avance), ou une archive locale (CI).
obtenir_archive() {
  if [ -n "$ARCHIVE" ]; then
    say "Archive locale $ARCHIVE"
    tar -xzf "$ARCHIVE" -C "$TRAVAIL"
  else
    say "Téléchargement des fichiers de l'atelier (commit ${COMMIT:0:12})"
    curl -fsSL --retry 3 -o "$TRAVAIL/sources.tar.gz" "$REPO_URL/archive/$COMMIT.tar.gz" ||
      die "Téléchargement impossible : $REPO_URL/archive/$COMMIT.tar.gz (empreinte inconnue de GitHub ?)."
    tar -xzf "$TRAVAIL/sources.tar.gz" -C "$TRAVAIL"
    [ -d "$TRAVAIL/dashu-$COMMIT" ] || die "Archive des sources inattendue : dashu-$COMMIT manque."
    mv "$TRAVAIL/dashu-$COMMIT" "$TRAVAIL/dashu"
  fi
  [ -d "$TRAVAIL/dashu/deploy/atelier" ] ||
    die "deploy/atelier manque dans ces fichiers (commit trop ancien ?)."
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
  rm -f /etc/atelier/branch
  if [ -n "$COMMIT" ]; then printf '%s\n' "$COMMIT" >/etc/atelier/commit; fi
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

  # Le gardien des clés (SPEC, étape 10, constat B1) : un autre uid que Claude,
  # sans shell, sans mot de passe, hors de tout groupe d'atelier. Ses fichiers
  # (clés, dépôt nu) sont dans /var/lib/atelier-cles, en 0700.
  if ! id atelier-cles >/dev/null 2>&1; then
    useradd --system --no-create-home --home-dir /var/lib/atelier-cles --shell /usr/sbin/nologin atelier-cles
  fi
  passwd -l atelier-cles >/dev/null 2>&1 || true
  if id -nG atelier-cles | tr ' ' '\n' | grep -xE 'atelier|sudo|wheel|adm' >/dev/null; then
    die "L'utilisateur atelier-cles appartient au groupe atelier ou à un groupe d'administration : retire-le, puis relance."
  fi
  if id -nG atelier | tr ' ' '\n' | grep -xF atelier-cles >/dev/null; then
    die "L'utilisateur atelier appartient au groupe atelier-cles : retire-le (gpasswd -d atelier atelier-cles), puis relance."
  fi
  install -d -o atelier-cles -g atelier-cles -m 700 /var/lib/atelier-cles /var/lib/atelier-cles/ssh

  # /srv/atelier : le second disque (ssd2), monté par creer.sh.
  if ! mountpoint -q /srv/atelier; then
    warn "Rien n'est monté sur /srv/atelier : profils et clones sont sur le disque du système (Proxmox : pct set <ID> -mp0 …)."
  fi
  install -d -o root -g root -m 755 /srv/atelier /srv/atelier/profils /srv/atelier/code
  install -d -o atelier -g atelier -m 755 /srv/atelier/cache
  install -d -o atelier -g atelier -m 755 /srv/atelier/cache/cargo /srv/atelier/cache/npm /srv/atelier/cache/ci
  # Profils et dossiers de travail : la même forme que pose atelier-connexion
  # (SPEC, « Modèle de données », constat I6), une fois qu'il est installé.

  # Secrets : à root, fermés (atelier-secret les écrit).
  install -d -o root -g root -m 755 /etc/atelier
  install -d -o root -g root -m 700 /etc/atelier/secrets
  # État lisible par atelier et ses hooks.
  install -d -o root -g root -m 755 /var/lib/atelier
  # Le paquet du portfolio (atelier-portfolio code) : écrit par le gardien,
  # lu par Claude ; dans un parent à root, que Claude ne peut pas remplacer.
  install -d -o atelier-cles -g atelier-cles -m 755 /var/lib/atelier/portfolio
  # Taildrop n'est plus un chemin d'installation (constat I4) : l'ancien
  # dossier de réception part.
  rm -rf /var/lib/atelier/taildrop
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
  apt-get -o DPkg::Lock::Timeout=120 install -y -q claude-code >/dev/null
  local v
  v="$(dpkg-query -W -f='${Version}' claude-code 2>/dev/null || true)"
  [ -n "$v" ] || die "Le paquet claude-code ne s'est pas installé."
  info "Claude Code $v ($(command -v claude), à root)"
  if ! dpkg --compare-versions "$v" ge "$CLAUDE_MIN"; then
    warn "Claude Code $v est plus ancien que $CLAUDE_MIN (SPEC, « Prérequis ») : certaines fonctions manqueront."
  fi
}

# Chromium pour les captures d'écran de dashu (SPEC, D11) : les paquets Debian,
# parce que le bac à sable de Claude ne joint pas le CDN des navigateurs de
# Playwright. Claude installe `playwright-core` (npm) à la demande et lance
# /usr/bin/chromium-headless-shell avec --no-sandbox (le bac à sable de l'atelier
# l'englobe). Le paquet chromium (complet) ne démarre pas dans ce bac à sable :
# son ProcessSingleton ouvre un socket Unix, que le filtre seccomp refuse. Le
# headless shell n'en a pas besoin (Playwright lui parle par un tube) ; on garde
# chromium, qui amène aussi chromium-common. Sans les paquets recommandés
# (upower, udev, notification-daemon, system-config-printer : un bureau) ;
# fonts-liberation, seul recommandé utile, est demandé : le texte des captures.
# Un échec n'arrête pas l'installation : il se voit ici, et le reste marche.
installer_chromium() {
  say "Chromium (captures, Playwright)"
  if apt-get install -y -q --no-install-recommends chromium chromium-headless-shell fonts-liberation >/dev/null 2>&1 && [ -x /usr/bin/chromium-headless-shell ]; then
    info "Chromium headless shell $(dpkg-query -W -f='${Version}' chromium-headless-shell 2>/dev/null || echo '?') (/usr/bin/chromium-headless-shell)"
  else
    warn "Les paquets chromium et chromium-headless-shell ne s'installent pas (Debian seulement) : pas de captures d'écran. Relance ce script."
  fi
}

# Le filtre seccomp du bac à sable (doc, « Set up Linux and WSL2 » : paquet npm
# @anthropic-ai/sandbox-runtime). Sous Linux, c'est lui qui refuse aux
# commandes de Claude d'ouvrir une socket Unix ; sans lui, toute socket visible
# dans le bac à sable serait joignable (seconde revue). Les sockets de
# l'atelier (gardien des clés, tmux) sont en plus cachées au bac à sable
# (denyRead) : le filtre double cette protection et couvre les autres
# (tailscaled, systemd, D-Bus). Un échec n'arrête pas l'installation, mais
# se voit : l'avertissement ici, et /sandbox (onglet Dependencies) dans une session.
filtre_seccomp() {
  say "Filtre seccomp du bac à sable (sockets Unix)"
  if npm install -g --no-fund --no-audit --loglevel=error @anthropic-ai/sandbox-runtime >/dev/null 2>&1 &&
    npm ls -g --depth=0 @anthropic-ai/sandbox-runtime >/dev/null 2>&1; then
    info "@anthropic-ai/sandbox-runtime installé : les commandes de Claude n'ouvrent aucune socket Unix."
  else
    warn "Le filtre seccomp du bac à sable ne s'installe pas (npm install -g @anthropic-ai/sandbox-runtime) : relance ce script."
    warn "Sans lui, seules les règles denyRead cachent les sockets de l'atelier aux commandes de Claude."
  fi
}

# Rust sous atelier : chaîne d'outils dans /home/atelier (hors d'atteinte du
# bac à sable), registre de Cargo dans /srv/atelier/cache/cargo (voir
# atelier-serveur). rustup vient de son script officiel, comme Tailscale.
# La version est celle de rust-toolchain.toml : le bac à sable ne peut pas
# l'installer lui-même.
# À vérifier sur place : cargo avec CARGO_HOME=/srv/atelier/cache/cargo et les
# proxys de rustup dans /home/atelier/.cargo/bin.
installer_rust() {
  local version=1.100.1
  say "Rust $version (rustup, sous atelier)"
  local env_rust=(env -i HOME=/home/atelier USER=atelier PATH=/home/atelier/.cargo/bin:/usr/local/bin:/usr/bin:/bin
    RUSTUP_HOME=/home/atelier/.rustup CARGO_HOME=/home/atelier/.cargo LANG=C.UTF-8)
  if [ -x /home/atelier/.cargo/bin/rustup ]; then
    { runuser -u atelier -- "${env_rust[@]}" rustup toolchain install "$version" --profile minimal -c clippy -c rustfmt &&
      runuser -u atelier -- "${env_rust[@]}" rustup default "$version"; } >/dev/null 2>&1 ||
      warn "Rust $version ne s'installe pas."
  else
    curl -fsSL --proto '=https' --tlsv1.2 https://sh.rustup.rs -o "$TRAVAIL/rustup-init.sh" ||
      die "Script d'installation de Rust introuvable (sh.rustup.rs)."
    chmod 755 "$TRAVAIL" "$TRAVAIL/rustup-init.sh"
    runuser -u atelier -- "${env_rust[@]}" sh "$TRAVAIL/rustup-init.sh" -y --no-modify-path \
      --profile minimal --default-toolchain "$version" -c clippy -c rustfmt >/dev/null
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
  for f in atelier-connexion atelier-etat atelier-update atelier-secret; do
    poser 755 "$d/$f" "/usr/local/sbin/$f"
  done
  for f in atelier-ci atelier-dashu atelier-memoire atelier-portfolio atelier-push atelier-toca atelier-build atelier-social atelier-valider; do
    poser 755 "$d/$f" "/usr/local/bin/$f"
  done
  # Restes de l'ancienne installation (Taildrop, headersHelper) : retirés.
  rm -f /usr/local/sbin/atelier-taildrop /usr/local/sbin/atelier-claudemd "$LIB/memoire-entetes"
  # Restes du second compte (retiré le 16 déc. 2026) : la commande de bascule.
  rm -f /usr/local/sbin/atelier-bascule

  # /usr/local/lib/atelier : à root, comme tous ses parents.
  install -d -o root -g root -m 755 "$LIB" "$LIB/git-hooks"
  poser 755 "$d/atelier-serveur" "$LIB/atelier-serveur"
  # Le gardien des clés, son client et le relais de la mémoire.
  poser 755 "$d/atelier-cles-serveur" "$LIB/atelier-cles-serveur"
  poser 755 "$d/atelier-cles-appel" "$LIB/atelier-cles-appel"
  # Le format de l'état de la CI, commun à atelier-ci et au gardien.
  poser 644 "$d/ci-etat.jq" "$LIB/ci-etat.jq"
  poser 755 "$d/atelier-relais" "$LIB/atelier-relais"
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
  # Le seul serveur MCP des sessions (seconde revue) : avec ce fichier, Claude
  # Code ignore ceux du .claude.json d'un profil, des .mcp.json, des plugins,
  # et les connecteurs de claude.ai du compte (doc, « exclusive control »).
  jq -e '.mcpServers | keys == ["memoire"]' "$d/managed-mcp.json" >/dev/null ||
    die "managed-mcp.json doit déclarer le seul serveur memoire : rien n'est remplacé."
  poser 644 "$d/managed-mcp.json" /etc/claude-code/managed-mcp.json
  poser 644 "$d/CLAUDE-atelier.md" /etc/claude-code/CLAUDE.md

  # git : push par SSH, hooks de dépôt coupés.
  poser 644 "$d/gitconfig" /etc/gitconfig
  # DNS : le bail DHCP ne réécrit plus le resolv.conf de Tailscale (README, « DNS de l'atelier »).
  # Le fichier de Proxmox (il réécrit resolv.conf au démarrage du conteneur) s'y ajoute : geste de Rémi du 17 déc. 2026, repris ici.
  install -d -o root -g root -m 755 /etc/dhcp/dhclient-enter-hooks.d
  poser 644 "$d/dhclient-atelier" /etc/dhcp/dhclient-enter-hooks.d/atelier-tailscale
  touch /etc/.pve-ignore.resolv.conf
  cles_github
  dossiers_des_comptes
}

# Profils et dossiers de travail (atelier-connexion --dossiers), puis le clone
# de dashu, sous atelier, en HTTPS anonyme : son CLAUDE.md et son .claude/
# existent ainsi dès le premier démarrage, et les règles du bac à sable qui
# les protègent (denyWrite) s'appliquent (une règle sur un chemin absent est
# sans effet, doc). Le clone n'est jamais touché s'il existe déjà.
dossiers_des_comptes() {
  local c dest
  for c in "${COMPTES[@]}"; do
    /usr/local/sbin/atelier-connexion --dossiers "$c" || die "Dossiers de $c : échec."
    dest="/srv/atelier/code/$c/dashu"
    if [ -z "$SANS_CLAUDE" ] && [ ! -e "$dest/.git" ] && [ -z "$(ls -A "$dest" 2>/dev/null)" ]; then
      runuser -u atelier -- env -i HOME=/home/atelier PATH=/usr/bin:/bin GIT_ALLOW_PROTOCOL=https \
        git clone -q https://github.com/moreauremi/dashu.git "$dest" ||
        warn "Clone de dashu dans $dest impossible : Claude le refera (git clone https://github.com/moreauremi/dashu.git .)."
    fi
    [ ! -d "$dest/.git" ] || runuser -u atelier -- mkdir -p "$dest/.claude"
  done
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

# ---------- Bac à sable ----------

# Défense contre /proc/<pid>/root (constat B1). Le réglage imposé demande le
# bac à sable complet (enableWeakerNestedSandbox: false) : les commandes de
# Claude ont leur propre espace de processus et un /proc neuf, où les
# processus hors du bac à sable n'existent pas.
#
# Le mode « imbriqué » n'est JAMAIS activé par ce script (seconde revue) : par
# /proc/<pid>/root d'un processus claude, une commande du bac à sable verrait
# et écrirait tout ce que voit atelier, hors du bac à sable (instantanés du
# shell, profil, socket du gardien). Elle en sortirait, et un push ou une
# mise en production partirait sans clic. Si le noyau refuse le /proc neuf,
# l'état « indisponible » est noté dans /var/lib/atelier/bac-a-sable : les
# réglages imposés (failIfUnavailable) font alors refuser toute commande Bash
# de Claude, sans rien ouvrir. creer.sh le signale en ✘ ; la correction se
# fait sur l'hôte (conteneur non privilégié avec nesting=1), jamais en
# affaiblissant le bac à sable.
bac_a_sable() {
  local etat=complet
  if ! command -v bwrap >/dev/null; then
    etat="indisponible (bubblewrap absent)"
  elif ! runuser -u atelier -- bwrap --unshare-user --unshare-pid --unshare-net --die-with-parent \
    --ro-bind / / --proc /proc --dev /dev /bin/true >/dev/null 2>&1; then
    etat=indisponible
    warn "Le noyau refuse un /proc neuf au bac à sable dans ce conteneur : les commandes Bash de Claude seront refusées."
    warn "Le mode « imbriqué » n'est pas activé : il laisserait Claude sortir du bac à sable (SPEC, « Sécurité »)."
    warn "Vérifie sur l'hôte que le conteneur a nesting=1 (pct config <n°>), puis relance ce script."
  fi
  # Jamais de mode imbriqué, même posé à la main avant cette version.
  jq -e '.sandbox.enableWeakerNestedSandbox == false' /etc/claude-code/managed-settings.json >/dev/null ||
    die "/etc/claude-code/managed-settings.json n'impose pas enableWeakerNestedSandbox: false : rien ne démarre ainsi."
  printf '%s\n' "$etat" >/var/lib/atelier/bac-a-sable
  chmod 644 /var/lib/atelier/bac-a-sable
  info "Bac à sable : $etat"
}

# ---------- Services ----------

# Second compte retiré (16 déc. 2026, demande de Rémi : plus aucune trace) :
# session arrêtée, puis profil (identifiants compris) et dossier de travail
# effacés. Chemins littéraux ; sans effet si le compte n'existe plus.
# raccourci : managed-settings.json garde les refus de lecture des identifiants
# de compte2 (le bac à sable n'accepte pas les jokers) ; à retirer après la
# mise à jour du 17 déc. 2026, quand ce nettoyage a tourné.
retirer_compte2() {
  local d
  systemctl disable --now atelier@compte2 >/dev/null 2>&1 || true
  for d in /srv/atelier/profils/compte2 /srv/atelier/code/compte2; do
    [ -e "$d" ] || [ -L "$d" ] || continue
    rm -rf "$d" || { warn "$d : effacement impossible (point de montage ?)."; continue; }
    info "compte2 retiré : $d effacé."
  done
}

installer_services() {
  say "Services"
  local d="$SHARE/deploy/atelier" f c
  # Taildrop retiré (constat I4) : minuterie arrêtée, unités effacées.
  systemctl disable --now atelier-taildrop.timer >/dev/null 2>&1 || true
  rm -f /etc/systemd/system/atelier-taildrop.service /etc/systemd/system/atelier-taildrop.timer
  retirer_compte2
  for f in atelier@.service atelier-etat.service atelier-etat.timer atelier-ecrans.service \
    atelier-ecrans.timer atelier-update.service atelier-update.timer atelier-cles.socket atelier-cles@.service atelier-relais.service; do
    poser 644 "$d/$f" "/etc/systemd/system/$f"
  done
  systemctl daemon-reload
  systemctl enable --now atelier-etat.timer atelier-ecrans.timer atelier-update.timer atelier-cles.socket >/dev/null 2>&1
  systemctl enable atelier-relais.service >/dev/null 2>&1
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
    systemctl restart atelier-relais.service || warn "Le relais de la mémoire ne démarre pas : journalctl -u atelier-relais -n 50"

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
    # L'étiquette tag:atelier se pose dans la console de Tailscale (geste unique
    # de Rémi, README), après la règle d'accès qui la limite.
    info "Ouvre le lien qui va s'afficher pour relier l'atelier à ton compte Tailscale (nom : atelier)."
    tailscale up --hostname atelier
  fi
  TS_NOM="$(tailscale status --json | jq -r '.Self.DNSName // empty' | sed 's/\.$//')"
  [ -n "$TS_NOM" ] || {
    warn "Tailscale ne donne pas de nom à cette machine."
    return 1
  }
  if [ "$(tailscale status --json | jq -r '.CurrentTailnet.MagicDNSEnabled // false')" != true ]; then
    warn "MagicDNS est coupé : active-le dans la console Tailscale (DNS > MagicDNS) ; l'atelier trouve dashu et memoire par leur nom."
  fi
  info "Atelier sur le tailnet : $TS_NOM ($(tailscale ip -4 2>/dev/null | head -1))"
}

# ---------- Fin ----------

resume() {
  say "${VERT}Atelier installé${NORMAL}"
  info "Claude Code    : $(dpkg-query -W -f='${Version}' claude-code 2>/dev/null || echo 'non installé')"
  info "Tailscale      : ${TS_NOM:-non configuré}"
  info "Réglages       : /etc/claude-code/managed-settings.json, /etc/claude-code/CLAUDE.md"
  info "Session        : atelier@compte1 (systemctl status atelier@compte1)"
  echo
  info "Jetons de la mémoire : posés par creer.sh (atelier-secret), jamais à la main."
  info "Connecter le compte  : atelier-connexion compte1"
  info "État                 : atelier-etat"
  info "Voir une session     : runuser -u atelier -- tmux -S /run/atelier/compte1/tmux attach"
  info "Journal              : journalctl -u atelier@compte1"
}

# ---------- Point d'entrée ----------

usage() {
  sed -n '2,/^set -euo/p' "${BASH_SOURCE[0]}" 2>/dev/null | sed '$d; s/^# \{0,1\}//'
  exit 2
}

main() {
  COMMIT="" ARCHIVE="" SANS_TAILSCALE="" SANS_CLAUDE="" SANS_RUST="" TS_NOM=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --commit) COMMIT="${2:?--commit <empreinte>}" && shift ;;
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
  # Relance : l'empreinte notée la première fois, sauf --commit.
  if [ -z "$COMMIT" ] && [ -z "$ARCHIVE" ] && [ -f /etc/atelier/commit ]; then
    COMMIT="$(head -n 1 /etc/atelier/commit)"
  fi
  if [ -z "$ARCHIVE" ]; then
    [[ "$COMMIT" =~ ^[0-9a-f]{40}$ ]] ||
      die "Empreinte du commit relu exigée : --commit <40 caractères hexadécimaux> (jamais une branche : SPEC, I3)."
  fi

  TRAVAIL="$(mktemp -d)"
  trap 'rm -rf "$TRAVAIL"' EXIT

  paquets_de_base
  utilisateur_et_dossiers
  obtenir_archive
  installer_archive
  [ -n "$SANS_CLAUDE" ] || installer_claude
  [ -n "$SANS_CLAUDE" ] || filtre_seccomp
  [ -n "$SANS_CLAUDE" ] || installer_chromium
  [ -n "$SANS_RUST" ] || installer_rust
  installer_fichiers
  bac_a_sable
  if [ -z "$SANS_TAILSCALE" ] && ! configurer_tailscale; then
    warn "Tailscale n'est pas en place : ni mémoire, ni dashu, ni Taildrop. Corrige, puis relance ce script."
  fi
  installer_services
  resume
}

main "$@"
