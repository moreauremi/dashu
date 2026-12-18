#!/usr/bin/env bash
# La commande unique de Rémi sur le PC (README, « Le PC : la séance unique »).
# Lancée depuis son compte astro_station, SANS sudo, depuis un clone neuf :
#
#   C=<empreinte complète du commit relu>
#   export GIT_CONFIG_GLOBAL=/dev/null && d="$(/usr/bin/mktemp -d)" && /usr/bin/git clone -q --no-checkout https://github.com/moreauremi/dashu.git "$d" && /usr/bin/git -C "$d" merge-base --is-ancestor "$C" origin/v1 && /usr/bin/git -C "$d" checkout -q --detach "$C" && /usr/bin/env -i HOME="$HOME" /usr/bin/bash "$d/deploy/pc-root/installer-pc.sh" --commit "$C"
#
# 0. La commande elle-même (sans extraire aucun fichier) vérifie par git que C est
#    dans v1, puis extrait C : aucun script n'est lancé avant, ni celui du sommet de
#    v1, ni un commit de fork (raw.githubusercontent les servirait). Ce script
#    revérifie, et refuse un clone qui n'est pas à C.
# 1. Sans sudo : l'audit du compte (ce que l'ancienne session, qui y avait sudo,
#    a pu laisser pour capter un mot de passe ou relancer du code) ; la clé de la
#    GitHub App (un seul ~/Téléchargements/*.private-key.pem) ; l'App ID. Le
#    moindre doute : tout s'arrête, avant le premier mot de passe.
# 2. /usr/bin/sudo (chemin complet, environnement vidé) : en root, le pc-root du
#    clone (à C) pose ses scripts depuis GitHub (git vérifie de nouveau que C est
#    dans v1) ; la suite tourne depuis cette copie à root :
#    audit root (sudoers.d, polkit, paquets sudo/polkit/incus, Incus sur le réseau) ;
#    ancienne connexion de Claude déconnectée (claude auth logout sous astro_station) ;
#    migration de la session vers l'utilisateur claude (groupes vérifiés) ;
#    /etc/sudoers.d/90-claude supprimé ; pc-root et sa seule règle sudoers ;
#    la clé de l'App chiffrée par systemd-creds, l'original supprimé (sur btrfs,
#    shred n'écrase rien : voir ranger_cle) ; APP_ID ;
#    Tailscale (dépôt officiel), RDP du système (GNOME Remote Login ; ses identifiants
#    posés par Rémi dans Paramètres, vérifiés ici) ouvert seulement sur tailscale0 ; enfin une connexion de Claude NEUVE sous claude
#    (claude auth login, en interactif), puis la session démarrée et vérifiée.
# Relançable : chaque étape faite dit « déjà fait ».
#
# Les tests (tests/deploy/atelier.sh, section pc-root) remplacent R, ID, SUDO,
# CURL, TTY, PROC et CHEMIN (sed), lancent ce script depuis le clone d'un faux dépôt, et mettent de faux outils en tête de CHEMIN.
set -euo pipefail
CHEMIN="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export PATH="$CHEMIN"
export LC_ALL=C
umask 077

R=""
ID=id
SUDO=/usr/bin/sudo
CURL=/usr/bin/curl
TTY=/dev/tty
PROC=/proc
DEPOT_LOCAL="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd -P)"
REMI=astro_station
SESSION=claude
UNITE=claude-remote-control
LIB="$R/usr/local/lib/pc-root"
REGLE='claude ALL=(root) NOPASSWD: /usr/local/sbin/pc-root'
ZONE=pc-tailscale
TS_DEPOT=https://pkgs.tailscale.com/stable/fedora
# L'empreinte de la clé du dépôt de Tailscale, figée ici. NON VÉRIFIÉE : écrite de
# mémoire (aucune source de Tailscale lisible depuis l'atelier ne la publie) ; une
# autre clé arrête la commande avant toute installation (README).
TS_EMPREINTE=2596A99EAAB33821893C0A79458CA832957F5868
TS_CLE="$R/etc/pki/rpm-gpg/tailscale-stable.gpg"
# L'adresse Tailscale de l'atelier (fixe) : le PC ne doit pas la joindre.
ATELIER_TS=100.76.232.27
HR="$R/home/$REMI"
HC="$R/home/$SESSION"
ALERTES=0

erreur() {
  echo "installer-pc : $1" >&2
  exit 1
}
dit() { printf '  %s\n' "$*"; }
# IPv4 d'un réseau local (10/8, 172.16/12, 192.168/16), comme installer-build.sh.
ipv4_lan() {
  local o='(25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])' a b
  [[ "$1" =~ ^$o\.$o\.$o\.$o$ ]] || return 1
  IFS=. read -r a b _ _ <<<"$1"
  [ "$a" = 10 ] || { [ "$a" = 172 ] && [ "$b" -ge 16 ] && [ "$b" -le 31 ]; } || { [ "$a" = 192 ] && [ "$b" = 168 ]; }
}
alerte() {
  echo "  ✘ $*" >&2
  ALERTES=$((ALERTES + 1))
}
arreter_si_alertes() {
  [ "$ALERTES" = 0 ] ||
    erreur "$1 : $ALERTES point(s) à voir ; rien de plus n'a été changé. Montre cette sortie à Claude (l'atelier) avant de relancer."
}

# ======== 1. Sans sudo, sous astro_station.

# Déjà migré : l'unité est chez claude, plus chez astro_station. Sous astro_station,
# /home/claude (700) est illisible : l'audit se contente de claude et de son dossier ;
# root (migrer) revérifie l'unité, et refuse un claude d'avant.
deja_migre() {
  [ ! -f "$HR/.config/systemd/user/$UNITE.service" ] || return 1
  if [ "$("$ID" -u)" = 0 ]; then
    [ -f "$HC/.config/systemd/user/$UNITE.service" ]
  else
    [ -d "$HC" ] && "$ID" "$SESSION" >/dev/null 2>&1
  fi
}

audit_compte() {
  local d n f attendu trouve
  # Une commande courante masquée dans un dossier du PATH du compte.
  for d in "$HR/.local/bin" "$HR/bin"; do
    for n in sudo su pkexec bash sh env ls cat cp mv git ssh curl python3 systemctl id passwd; do
      { [ ! -e "$d/$n" ] && [ ! -L "$d/$n" ]; } || alerte "$d/$n masque la commande $n"
    done
  done
  # Les fichiers du shell, tels que Fedora les pose.
  for f in .bashrc .bash_profile .bash_logout; do
    if [ -e "$HR/$f" ] && ! cmp -s "$R/etc/skel/$f" "$HR/$f"; then
      alerte "$HR/$f diffère de /etc/skel/$f :"
      diff "$R/etc/skel/$f" "$HR/$f" | head -n 40 >&2 || true
    fi
  done
  [ -z "$(ls -A "$HR/.bashrc.d" 2>/dev/null)" ] || alerte "$HR/.bashrc.d n'est pas vide : $(find "$HR/.bashrc.d" -mindepth 1 -printf '%f ')"
  [ ! -e "$HR/.profile" ] || alerte "$HR/.profile existe (Fedora n'en pose pas)"
  [ -z "$(ls -A "$HR/.config/environment.d" 2>/dev/null)" ] || alerte "$HR/.config/environment.d n'est pas vide : $(find "$HR/.config/environment.d" -mindepth 1 -printf '%f ')"
  for f in "$HR/.config/autostart"/*.desktop; do
    [ -f "$f" ] || continue
    dit "démarrage automatique : ${f##*/} ($(sed -n 's/^Exec=//p' "$f" | head -n 1))"
    ! grep -qiE '^Exec=.*(/home/|/tmp/|curl|wget|bash |sh -c|python|base64|LD_PRELOAD)' "$f" || alerte "autostart : ${f##*/} lance une commande suspecte"
  done
  # Unités utilisateur : seulement celle de la session (avant migration).
  attendu="$(deja_migre || printf '%s\n' default.target.wants default.target.wants/$UNITE.service $UNITE.service)"
  # Et le service de Sunshine (pc-root sunshine-installer), s'il pointe vers l'unité du paquet.
  f=graphical-session.target.wants/app-dev.lizardbyte.app.Sunshine.service
  [ "$(readlink "$HR/.config/systemd/user/$f" 2>/dev/null)" != "/usr/lib/systemd/user/${f#*/}" ] ||
    attendu="${attendu:+$attendu$'\n'}${f%/*}"$'\n'"$f"
  trouve="$({ cd "$HR/.config/systemd/user" 2>/dev/null && find . -mindepth 1 | sed 's#^\./##' | sort; } || true)"
  [ "$trouve" = "$(printf '%s' "$attendu" | sort)" ] || alerte "unités utilisateur inattendues dans ~/.config/systemd/user : $(printf '%s' "$trouve" | tr '\n' ' ')"
  if crontab -l 2>/dev/null | grep -q .; then alerte "une crontab existe (crontab -l)"; fi
  # Les hooks de Claude sous ce compte : affichés (aucune session n'y tournera plus).
  for f in "$HR/.claude/settings.json" "$HR/.claude/settings.local.json"; do
    if [ -f "$f" ] && grep -q '"command"' "$f"; then
      dit "hooks de ${f#"$HR"/} : $(grep -o '"command": *"[^"]*"' "$f" | head -n 5 | tr '\n' ' ')"
    fi
  done
  deja_migre || [ -f "$HR/.config/systemd/user/$UNITE.service" ] || alerte "unité $UNITE introuvable dans ~/.config/systemd/user (systemctl --user list-unit-files | grep -i claude)"
  arreter_si_alertes "audit du compte $REMI"
  dit "audit du compte $REMI : rien de suspect"
}

# La clé de la GitHub App : un seul fichier *.private-key.pem téléchargé.
trouver_pem() {
  local p=() f
  for f in "$HR/Téléchargements"/*.private-key.pem "$HR/Downloads"/*.private-key.pem; do
    [ -f "$f" ] && [ ! -L "$f" ] && p+=("$f")
  done
  # /etc/credstore.encrypted (700) est illisible sous astro_station : /etc/ci-pilote/app
  # (644, posé avec la clé) le signale ; root revérifie la clé chiffrée (ranger_cle).
  if [ "${#p[@]}" = 0 ] && { [ -f "$R/etc/credstore.encrypted/ci-pilote-github-app" ] || [ -f "$R/etc/ci-pilote/app" ]; }; then
    printf 'deja'
    return 0
  fi
  [ "${#p[@]}" = 1 ] || erreur "${#p[@]} clé(s) *.private-key.pem dans ~/Téléchargements : une seule est attendue (celle de l'App créée au geste a)."
  printf '%s' "${p[0]}"
}

# C dans v1 et le clone à C : déjà vérifié par la commande collée, revérifié ici.
verifier_commit() {
  local c="$1" g=(env GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1 git -C "$DEPOT_LOCAL")
  { "${g[@]}" cat-file -e "$c^{commit}" 2>/dev/null && "${g[@]}" merge-base --is-ancestor "$c" refs/remotes/origin/v1; } ||
    erreur "$c n'est pas dans v1 de moreauremi/dashu : rien n'est lancé. Demande à Claude (l'atelier) le bon commit."
  [ "$("${g[@]}" rev-parse HEAD)" = "$c" ] ||
    erreur "le clone n'est pas à $c : colle la commande du README telle quelle, rien n'a été lancé en root."
  dit "commit $c : dans v1 (vérifié par git)"
}

utilisateur() {
  local c="$1" pem app ip
  [ "$("$ID" -un)" = "$REMI" ] || erreur "à lancer depuis le compte $REMI, sans sudo."
  verifier_commit "$c"
  audit_compte
  pem="$(trouver_pem)"
  if [ "$pem" = deja ]; then dit "clé de l'App : déjà rangée"; else dit "clé de l'App : $pem"; fi
  printf "App ID de la GitHub App (le nombre en haut de sa page) : " >&2
  IFS= read -r -u 3 app || true
  [[ "$app" =~ ^[0-9]{1,12}$ ]] || erreur "App ID : un nombre est attendu."
  printf "Adresse de l'atelier sur le réseau local (192.168.…, README) ; Entrée : plus tard : " >&2
  IFS= read -r -u 3 ip || true
  [ -z "$ip" ] || ipv4_lan "$ip" || erreur "adresse de l'atelier : une IPv4 du réseau local est attendue (10.…, 172.16-31.…, 192.168.…)."
  dit "Maintenant, ton mot de passe (sudo) :"
  # Le reste en root : le pc-root du clone (à C), copié à root, pose ses scripts depuis
  # GitHub (C de nouveau vérifié dans v1), puis cette commande continue depuis sa copie.
  # shellcheck disable=SC2016 # pour le bash de sudo
  exec "$SUDO" /usr/bin/env -i PATH="$CHEMIN" LC_ALL=C TERM="${TERM:-xterm-256color}" /usr/bin/bash -c 'set -euo pipefail; umask 077
    t="$(mktemp -d)"; trap '"'"'rm -rf "$t"'"'"' EXIT
    install -m 700 "$1/deploy/pc-root/pc-root" "$t/pc-root"
    /usr/bin/bash "$t/pc-root" maj "$2"
    /usr/bin/bash "$5/deploy/pc-root/installer-pc.sh" --root "$2" "$3" "$4" "$6"' sh \
    "$DEPOT_LOCAL" "$c" "$pem" "$app" "$LIB" "$ip"
}

# ======== 2. En root.

audit_root() {
  local f n l
  for f in "$R/etc/sudoers.d"/*; do
    [ -e "$f" ] || continue
    n="${f##*/}"
    case "$n" in
      90-claude)
        dit "sudoers.d/90-claude (les droits de l'ancienne session, supprimés plus bas) :"
        sed 's/^/      /' "$f"
        ;;
      50-pc-root) ;;
      *) rpm -qf "$f" >/dev/null 2>&1 || alerte "sudoers.d/$n n'appartient à aucun paquet" ;;
    esac
  done
  for f in "$R/etc/polkit-1/rules.d"/*; do
    [ -e "$f" ] || continue
    rpm -qf "$f" >/dev/null 2>&1 || alerte "polkit-1/rules.d/${f##*/} n'appartient à aucun paquet"
  done
  # Un programme de sudo, polkit ou incus modifié (« c » : fichier de configuration).
  for n in sudo polkit incus; do
    rpm -q "$n" >/dev/null 2>&1 || continue
    while IFS= read -r l; do
      [[ "$l" =~ ^[^[:space:]]+[[:space:]]+c[[:space:]] ]] || alerte "rpm -V $n : $l"
    done < <(rpm -V "$n" 2>/dev/null || true)
  done
  l="$(incus config get core.https_address 2>/dev/null || true)"
  [ -z "$l" ] || alerte "Incus écoute sur le réseau (core.https_address = $l)"
  arreter_si_alertes "audit root"
  dit "audit root : sudoers.d, polkit, sudo/polkit/incus, Incus : rien de suspect"
}

# en_utilisateur <compte> <commande…> : dans la session systemd de ce compte.
en_utilisateur() {
  local u="$1" n
  n="$("$ID" -u "$u")"
  shift
  runuser -u "$u" -- env XDG_RUNTIME_DIR="/run/user/$n" DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$n/bus" "$@"
}

# chez_claude <commande…> : sous l'utilisateur claude. Tout ce qui s'écrit dans
# /home/claude passe par là : root n'y suit jamais un lien posé par une session.
chez_claude() { runuser -u "$SESSION" -- "$@"; }

# claude_de <compte> <arguments…> : la commande claude de ce compte, environnement propre.
# --pty : un terminal à part, pour la seule commande interactive (claude auth login) :
# un programme lancé sous claude ne peut pas injecter de frappes dans celui de root (TIOCSTI).
claude_de() {
  local o=() u
  [ "$1" != --pty ] || { o=(--pty); shift; }
  u="$1"
  shift
  runuser "${o[@]}" -u "$u" -- env -i HOME="/home/$u" USER="$u" LOGNAME="$u" TERM="${TERM:-xterm-256color}" LANG=C.UTF-8 \
    PATH="/home/$u/.local/bin:$CHEMIN" XDG_RUNTIME_DIR="/run/user/$("$ID" -u "$u")" claude "$@"
}

# L'ancienne connexion (celle d'une session qui a pu être détournée) : déconnectée,
# jamais recopiée ; claude aura la sienne, neuve (connexion_claude).
deconnecter_ancienne() {
  if claude_de "$REMI" auth logout >/dev/null 2>&1; then
    dit "ancienne connexion de Claude (sous $REMI) : déconnectée (claude auth logout)"
  else
    dit "ancienne connexion de Claude (sous $REMI) : claude auth logout en échec ; README : la révoquer depuis ton compte"
  fi
  rm -f "$HR/.claude/.credentials.json"
}

migrer() {
  local u=".config/systemd/user/$UNITE.service"
  if deja_migre; then
    dit "migration de la session vers $SESSION : déjà faite"
    return 0
  fi
  # Un claude d'avant (migration à la main de l'ancien README) a pu y laisser des liens.
  if "$ID" "$SESSION" >/dev/null 2>&1 || [ -e "$HC" ] || [ -L "$HC" ]; then
    erreur "l'utilisateur $SESSION ou /home/$SESSION existe déjà : rien n'est écrit. Montre cette sortie à Claude (l'atelier)."
  fi
  en_utilisateur "$REMI" systemctl --user disable --now "$UNITE" >/dev/null 2>&1 || true
  loginctl disable-linger "$REMI" || true
  deconnecter_ancienne
  useradd -m -s /bin/bash -c "Session Claude du PC" "$SESSION"
  [ "$("$ID" -nG "$SESSION")" = "$SESSION" ] || erreur "$SESSION est dans d'autres groupes que le sien : $("$ID" -nG "$SESSION")"
  loginctl enable-linger "$SESSION"
  chez_claude chmod 700 "$HC"
  chez_claude install -d -m 700 "$HC/pc-gaming" "$HC/.claude" "$HC/.config/systemd/user" "$HC/.local/bin" "$HC/.local/share"
  tar -C "$HR/pc-gaming" -cf - . | chez_claude tar -C "$HC/pc-gaming" -xf -
  [ ! -f "$HR/.claude/CLAUDE.md" ] || chez_claude tee "$HC/.claude/CLAUDE.md" <"$HR/.claude/CLAUDE.md" >/dev/null
  sed "s#/home/$REMI#/home/$SESSION#g" "$HR/$u" | chez_claude tee "$HC/$u" >/dev/null
  # Les réglages de Claude Code (dossiers acceptés ; pas de jeton : il est dans
  # .credentials.json, jamais recopié).
  if [ -f "$HR/.claude.json" ]; then
    sed "s#/home/$REMI/#/home/$SESSION/#g" "$HR/.claude.json" | chez_claude tee "$HC/.claude.json" >/dev/null
  fi
  regle_deny
  rm -f "$HR/$u" "$HR/.config/systemd/user/default.target.wants/$UNITE.service"
  rmdir "$HR/.config/systemd/user/default.target.wants" 2>/dev/null || true
  dit "session Claude du PC : migrée vers $SESSION (sans l'ancienne connexion)"
}

# Claude Code installé dans le dossier de Rémi (installeur officiel, ~/.local) :
# recopié chez claude, quel que soit l'ExecStart de l'unité (sur le PC :
# « /bin/sh -c 'claude remote-control …' ») ; et ~/.local/bin dans le PATH de
# l'unité (le gestionnaire systemd de claude, lancé par linger, ne l'a pas).
# Aussi à la relance (migration déjà faite).
outiller_claude() {
  local i d="$HC/.config/systemd/user/$UNITE.service.d"
  if [ ! -L "$HC/.local/bin/claude" ] && [ ! -e "$HC/.local/bin/claude" ] && [ -d "$HR/.local/share/claude" ]; then
    chez_claude install -d -m 700 "$HC/.local/bin" "$HC/.local/share"
    tar -C "$HR/.local/share" -cf - claude | chez_claude tar -C "$HC/.local/share" -xf -
    i="$(readlink "$HR/.local/bin/claude" 2>/dev/null || true)"
    [ -z "$i" ] || chez_claude ln -sfn "${i//\/home\/$REMI\//\/home\/$SESSION\/}" "$HC/.local/bin/claude"
  fi
  [ -L "$HC/.local/bin/claude" ] || [ -e "$HC/.local/bin/claude" ] || erreur "Claude Code introuvable pour $SESSION (ni $HC/.local/bin/claude ni $HR/.local/share/claude)."
  chez_claude install -d -m 700 "$d"
  printf '[Service]\nEnvironment=PATH=/home/%s/.local/bin:/usr/local/bin:/usr/bin:/bin\n' "$SESSION" | chez_claude tee "$d/path.conf" >/dev/null
  dit "Claude Code pour $SESSION : $(readlink "$HC/.local/bin/claude" 2>/dev/null || echo "$HC/.local/bin/claude")"
}

# Une connexion neuve sous claude : Rémi la fait ici, une fois (lien à ouvrir).
connexion_claude() {
  if claude_de "$SESSION" auth status >/dev/null 2>&1; then
    dit "connexion de Claude sous $SESSION : déjà faite"
    return 0
  fi
  dit "Connexion de Claude pour la session du PC (une connexion neuve, sous $SESSION) : suis ce qui s'affiche."
  claude_de --pty "$SESSION" auth login <"$TTY" || true
  claude_de "$SESSION" auth status >/dev/null 2>&1 || erreur "pas de connexion de Claude sous $SESSION : relance la commande."
}

demarrer_session() {
  local i
  # Le gestionnaire systemd de claude (linger) : sa socket, puis la session.
  for i in $(seq 1 20); do
    [ -S "$R/run/user/$("$ID" -u "$SESSION")/bus" ] && break
    [ "$i" -lt 20 ] || erreur "la session systemd de $SESSION ne démarre pas (loginctl enable-linger $SESSION)."
    sleep 1
  done
  en_utilisateur "$SESSION" systemctl --user daemon-reload
  en_utilisateur "$SESSION" systemctl --user enable --now "$UNITE" >/dev/null 2>&1 || erreur "la session ne démarre pas sous $SESSION."
}

# La règle deny « Bash(tailscale *) » reste dans le projet de la session (lue et
# écrite sous claude).
regle_deny() {
  # shellcheck disable=SC2016 # les $ sont ceux du sh lancé sous claude
  chez_claude sh -c 'f="$1/.claude/settings.json"; mkdir -p "$1/.claude"; [ -s "$f" ] || printf "{}\n" >"$f"
    jq ".permissions.deny = (((.permissions.deny // []) + [\"Bash(tailscale *)\"]) | unique)" "$f" >"$f.tmp" && mv -f "$f.tmp" "$f"' sh "$HC/pc-gaming" ||
    erreur "$HC/pc-gaming/.claude/settings.json n'est pas du JSON : règle deny non posée."
}

verifier_session() {
  local pid g gid p
  pid="$(en_utilisateur "$SESSION" systemctl --user show -p MainPID --value "$UNITE" 2>/dev/null || true)"
  [[ "$pid" =~ ^[1-9][0-9]*$ ]] || erreur "la session ne tourne pas sous $SESSION (MainPID « $pid »)."
  [ "$(ps -o user= -p "$pid" | tr -d ' ')" = "$SESSION" ] || erreur "le processus $pid ne tourne pas sous $SESSION."
  gid="$("$ID" -g "$SESSION")"
  for p in $(pgrep -u "$SESSION" || true); do
    g="$(awk '/^Groups:/ { $1 = ""; print }' "$PROC/$p/status" 2>/dev/null | xargs)"
    [ -z "$g" ] || [ "$g" = "$gid" ] || erreur "le processus $p de $SESSION a d'autres groupes : $g"
  done
  ! pgrep -u "$REMI" -x claude >/dev/null || erreur "une session Claude tourne encore sous $REMI."
  ! getent group wheel incus-admin | cut -d: -f4 | tr ',' '\n' | grep -qx "$SESSION" || erreur "$SESSION est dans wheel ou incus-admin."
  dit "vérifié : la session tourne sous $SESSION, groupes = $gid seul ; rien sous $REMI ; ni wheel ni incus-admin"
}

poser_sudoers() {
  local t
  rm -f "$R/etc/sudoers.d/90-claude"
  t="$(mktemp)"
  printf '%s\n' "$REGLE" >"$t"
  visudo -cf "$t" >/dev/null || erreur "règle sudoers de pc-root refusée par visudo."
  install -m 440 "$t" "$R/etc/sudoers.d/50-pc-root"
  rm -f "$t"
  visudo -c >/dev/null || erreur "visudo -c : sudoers invalide."
  dit "sudoers : 90-claude supprimé ; $SESSION n'a que « sudo pc-root » (50-pc-root)"
}

ranger_cle() {
  local pem="$1" app="$2"
  install -d -m 755 "$R/etc/ci-pilote"
  printf 'APP_ID=%s\n' "$app" >"$R/etc/ci-pilote/app"
  chmod 644 "$R/etc/ci-pilote/app"
  if [ "$pem" = deja ]; then
    [ -f "$R/etc/credstore.encrypted/ci-pilote-github-app" ] ||
      erreur "clé de l'App absente de /etc/credstore.encrypted : remets un .pem de l'App dans Téléchargements, puis relance."
    dit "clé de l'App : déjà rangée"
    return 0
  fi
  { [ -f "$pem" ] && [ ! -L "$pem" ] && [ "$(stat -c %s "$pem")" -le 16384 ] && openssl pkey -in "$pem" -noout 2>/dev/null; } ||
    erreur "$pem n'est pas une clé privée lisible."
  install -d -m 700 "$R/etc/credstore.encrypted"
  systemd-creds encrypt --name=github-app "$pem" "$R/etc/credstore.encrypted/ci-pilote-github-app" ||
    erreur "systemd-creds encrypt en échec : la clé reste dans Téléchargements."
  # Sur btrfs (Fedora), shred n'écrase pas les blocs (copie à l'écriture) : la clé en clair
  # reste lisible par root sur le disque jusqu'à leur réutilisation. Le dire, pas « effacée ».
  shred -u "$pem"
  dit "clé de l'App : chiffrée (systemd-creds) ; l'original supprimé, mais sur btrfs ses blocs restent lisibles par root (README) ; APP_ID=$app"
}

tailscale_poser() {
  local t e
  if ! command -v tailscale >/dev/null 2>&1; then
    # Le dépôt officiel, écrit ici comme Tailscale l'écrit (clientupdate de son code :
    # métadonnées signées, repo_gpgcheck=1 ; paquets non signés, gpgcheck=0 : leurs
    # sommes sont dans les métadonnées signées). La clé : son empreinte comparée à la
    # valeur figée, puis posée en fichier (dnf la lit là, jamais par le réseau).
    t="$(mktemp -d)"
    "$CURL" -fsSL --proto =https "$TS_DEPOT/repo.gpg" -o "$t/repo.gpg" || erreur "clé du dépôt de Tailscale illisible."
    e="$(gpg --homedir "$t" --show-keys --with-colons "$t/repo.gpg" 2>/dev/null | awk -F: '$1 == "fpr" { print $10; exit }')"
    [ "$e" = "$TS_EMPREINTE" ] ||
      erreur "clé du dépôt de Tailscale : empreinte « $e », attendue « $TS_EMPREINTE » : rien n'est installé. Montre cette sortie à Claude (l'atelier)."
    install -d -m 755 "${TS_CLE%/*}"
    install -m 644 "$t/repo.gpg" "$TS_CLE"
    rm -rf "$t"
    printf '%s\n' '[tailscale-stable]' 'name=Tailscale stable' "baseurl=$TS_DEPOT/\$basearch" 'enabled=1' 'type=rpm' \
      'repo_gpgcheck=1' 'gpgcheck=0' "gpgkey=file://${TS_CLE#"$R"}" >"$R/etc/yum.repos.d/tailscale.repo"
    chmod 644 "$R/etc/yum.repos.d/tailscale.repo"
    dit "dépôt de Tailscale : clé $e (empreinte figée), métadonnées signées exigées"
    dnf -y install tailscale >/dev/null || erreur "dnf install tailscale en échec."
  fi
  systemctl enable --now tailscaled >/dev/null 2>&1 || erreur "tailscaled ne démarre pas."
  if [ "$(tailscale status --json 2>/dev/null | jq -r '.BackendState // empty')" = Running ]; then
    dit "Tailscale : déjà relié"
  else
    dit "Tailscale : ouvre le lien qui suit (sur l'iPhone ou ici), connecte-toi :"
    tailscale up --hostname=pc-gaming --advertise-tags=tag:pc-gaming --ssh=false \
      --advertise-exit-node=false --advertise-routes= --accept-routes=false --exit-node= ||
      erreur "tailscale up en échec : la règle tagOwners de tag:pc-gaming est-elle posée (geste a, README) ?"
  fi
  [ "$(tailscale status --json 2>/dev/null | jq -r '(.Self.Tags // []) | join(" ")')" = tag:pc-gaming ] ||
    erreur "le PC n'a pas l'étiquette tag:pc-gaming : la règle d'accès ne le protège pas."
  dit "Tailscale : pc-gaming, tag:pc-gaming ; ni SSH, ni exit node, ni routes"
}

# injoignable <ip> <port> : vrai seulement si la connexion expire (paquet jeté par la
# règle du tailnet). « Refusée » (rien n'écoute, mais le chemin existe) ou ouverte : faux.
injoignable() {
  local c=0
  # shellcheck disable=SC2016 # les $ sont ceux du bash lancé par timeout
  timeout 5 bash -c 'exec 3<>"/dev/tcp/$1/$2"' sh "$1" "$2" 2>/dev/null || c=$?
  [ "$c" = 124 ]
}

# La règle du tailnet, prouvée depuis le PC : ni l'atelier, ni la mémoire (une session
# du PC détournée ne doit rien joindre sur le tailnet ; le réseau ne distingue pas claude).
verifier_tailnet() {
  local m
  injoignable "$ATELIER_TS" 22 ||
    erreur "le PC joint l'atelier ($ATELIER_TS) par Tailscale : corrige la règle d'accès (README, geste a), puis relance."
  m="$(tailscale status --json 2>/dev/null | jq -r '[.Peer[]? | select(.HostName == "memoire") | .TailscaleIPs[0]] | first // empty')"
  if [ -n "$m" ]; then
    injoignable "$m" 443 || erreur "le PC joint la mémoire ($m) par Tailscale : corrige la règle d'accès (README, geste a), puis relance."
    dit "tailnet : ni l'atelier ($ATELIER_TS:22) ni la mémoire ($m:443) ne répondent au PC"
  else
    dit "tailnet : l'atelier ($ATELIER_TS:22) ne répond pas au PC ; la mémoire lui est invisible"
  fi
}

# Les identifiants RDP sont-ils posés pour le service ? grdctl --system status lit les
# réglages du service (pkexec --user gnome-remote-desktop) et, sans --show-credentials,
# écrit « (hidden) » s'ils existent, « (empty) » sinon : jamais le secret (grd-ctl.c relu).
rdp_identifiants_poses() {
  [ "$(grdctl --system status 2>/dev/null | awk '/^RDP:/ { r = 1; next } /^[^[:space:]]/ { r = 0 }
    r && /^[[:space:]]*(Username|Password): \(hidden\)$/ { n++ } END { print n + 0 }')" = 2 ]
}

# Les identifiants ne sont plus saisis ici : `grdctl --system rdp set-credentials` les
# lisait sur l'entrée standard et n'a rien laissé au service sur le vrai PC (« Credentials
# are not set », 18 déc. 2026 ; grdctl --system répond 0 même si son fils échoue). Rémi les
# pose dans Paramètres ; la commande vérifie seulement.
rdp_poser() {
  local d
  command -v grdctl >/dev/null 2>&1 || dnf -y install gnome-remote-desktop >/dev/null || erreur "gnome-remote-desktop ne s'installe pas."
  d="$(getent passwd gnome-remote-desktop | cut -d: -f6)"
  { [ -n "$d" ] && [ -d "$R$d" ]; } || erreur "utilisateur gnome-remote-desktop introuvable."
  if [ ! -f "$R$d/rdp-tls.key" ]; then
    openssl req -new -newkey rsa:4096 -days 3650 -nodes -x509 -subj "/CN=pc-gaming" \
      -keyout "$R$d/rdp-tls.key" -out "$R$d/rdp-tls.crt" >/dev/null 2>&1 || erreur "certificat RDP impossible."
    chown gnome-remote-desktop:gnome-remote-desktop "$R$d/rdp-tls.key" "$R$d/rdp-tls.crt"
    chmod 600 "$R$d/rdp-tls.key"
  fi
  grdctl --system rdp set-tls-key "$d/rdp-tls.key"
  grdctl --system rdp set-tls-cert "$d/rdp-tls.crt"
  grdctl --system rdp enable
  systemctl enable --now gnome-remote-desktop.service >/dev/null 2>&1 || erreur "gnome-remote-desktop ne démarre pas."
  if rdp_identifiants_poses; then
    dit "RDP du système : actif ; empreinte du certificat (à comparer au premier essai sur l'iPhone) :"
  else
    dit "✘ RDP du système : service lancé, mais SANS identifiants (grdctl --system status) : pose-les dans"
    dit "  Paramètres › Système › Bureau à distance › Connexion à distance, puis vérifie : sudo pc-root rdp-journal."
    dit "  Empreinte du certificat (à comparer au premier essai sur l'iPhone) :"
  fi
  dit "$(openssl x509 -in "$R$d/rdp-tls.crt" -noout -fingerprint -sha256 2>/dev/null)"
}

# 3389 seulement sur tailscale0 : une zone à part ; partout ailleurs, refusé par
# une règle riche prioritaire (elle passe avant les ports, les plages et la cible
# ACCEPT d'une zone « trusted », celle d'incusbr0 par exemple).
pare_feu() {
  local z zones r
  firewall-cmd --permanent --get-zones | tr ' ' '\n' | grep -qx "$ZONE" || firewall-cmd --permanent --new-zone="$ZONE" >/dev/null
  firewall-cmd --permanent --zone="$ZONE" --query-interface=tailscale0 >/dev/null 2>&1 ||
    firewall-cmd --permanent --zone="$ZONE" --add-interface=tailscale0 >/dev/null
  firewall-cmd --permanent --zone="$ZONE" --add-port=3389/tcp --add-port=3389/udp >/dev/null
  zones="$(firewall-cmd --permanent --get-zones)"
  for z in $zones; do
    [ "$z" != "$ZONE" ] || continue
    firewall-cmd --permanent --zone="$z" --remove-service=rdp --remove-port=3389/tcp --remove-port=3389/udp >/dev/null 2>&1 || true
    for r in tcp udp; do
      firewall-cmd --permanent --zone="$z" --query-rich-rule="rule priority=\"-100\" port port=\"3389\" protocol=\"$r\" reject" >/dev/null 2>&1 ||
        firewall-cmd --permanent --zone="$z" --add-rich-rule="rule priority=\"-100\" port port=\"3389\" protocol=\"$r\" reject" >/dev/null
    done
  done
  firewall-cmd --reload >/dev/null
  # Vérification : aucune autre zone active n'ouvre 3389 (service, port, plage).
  # Une ligne par zone active, parfois suivie de « (default) » : le premier mot seul.
  for z in $(firewall-cmd --get-active-zones | awk '!/^[[:space:]]/ { print $1 }'); do
    [ "$z" != "$ZONE" ] || continue
    # --query-port répond oui pour un port compris dans une plage (1025-65535 de
    # FedoraWorkstation) : le port seul se cherche dans --list-ports, la plage plus bas.
    { ! firewall-cmd --zone="$z" --query-service=rdp >/dev/null 2>&1 &&
      ! firewall-cmd --zone="$z" --list-ports | tr ' ' '\n' | grep -qxE '3389/(tcp|udp)'; } ||
      erreur "la zone $z ouvre encore 3389."
    for r in $(firewall-cmd --zone="$z" --list-ports); do
      if [[ "$r" =~ ^([0-9]+)-([0-9]+)/ ]] && [ "${BASH_REMATCH[1]}" -le 3389 ] && [ 3389 -le "${BASH_REMATCH[2]}" ]; then
        dit "zone $z : la plage $r contient 3389 ; la règle riche prioritaire la refuse"
      fi
    done
    firewall-cmd --zone="$z" --query-rich-rule='rule priority="-100" port port="3389" protocol="tcp" reject' >/dev/null ||
      erreur "la zone $z n'a pas la règle qui refuse 3389."
  done
  dit "pare-feu : 3389 seulement par tailscale0 (zone $ZONE) ; refusé dans les autres zones"
}

# L'IP de l'atelier, la seule que pc-root build-poser-cle acceptera dans from=.
noter_atelier() {
  if [ -z "$1" ]; then
    dit "adresse de l'atelier : pas notée (pc-root build-poser-cle refusé jusqu'à une relance avec elle)"
    return 0
  fi
  install -d -m 755 "$R/etc/pc-root"
  printf '%s\n' "$1" >"$R/etc/pc-root/atelier-ip"
  chmod 644 "$R/etc/pc-root/atelier-ip"
  dit "adresse de l'atelier : $1 (seul from= accepté par pc-root build-poser-cle)"
}

racine() {
  local c="$1" pem="$2" app="$3" ip="$4"
  [ "$("$ID" -u)" = 0 ] || erreur "--root : en root seulement."
  { [[ "$c" =~ ^[0-9a-f]{40}$ ]] && [[ "$app" =~ ^[0-9]{1,12}$ ]]; } || erreur "--root : arguments illisibles."
  [ -z "$ip" ] || ipv4_lan "$ip" || erreur "--root : adresse de l'atelier illisible."
  [ "$pem" = deja ] || [[ "$pem" =~ ^$HR/(Téléchargements|Downloads)/[^/]+\.private-key\.pem$ ]] || erreur "--root : chemin de clé inattendu."
  [ "$(cat "$LIB/COMMIT" 2>/dev/null)" = "$c" ] || erreur "pc-root n'est pas posé à $c."
  audit_root
  command -v jq >/dev/null 2>&1 || dnf -y install jq >/dev/null || erreur "jq ne s'installe pas."
  migrer
  poser_sudoers
  ranger_cle "$pem" "$app"
  noter_atelier "$ip"
  tailscale_poser
  verifier_tailnet
  rdp_poser
  pare_feu
  outiller_claude
  connexion_claude
  demarrer_session
  verifier_session
  echo
  dit "Fini. La session Claude du PC fait la suite (sudo pc-root image, pilote-installer)."
}

exec 3<"$TTY"
case "$#:${1:-}" in
  2:--commit)
    [[ "$2" =~ ^[0-9a-f]{40}$ ]] || erreur "--commit : une empreinte complète (40 caractères hexadécimaux) est attendue."
    utilisateur "$2"
    ;;
  5:--root) racine "$2" "$3" "$4" "$5" ;;
  *) erreur "usage : --commit <empreinte complète> (depuis le compte $REMI, sans sudo)" ;;
esac
