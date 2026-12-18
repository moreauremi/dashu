#!/usr/bin/env bash
# sunshine.sh : Sunshine sur le PC, pour Moonlight (Mac, iPhone) par Tailscale seulement.
# Lancé en root par `sudo pc-root sunshine-installer` (la session Claude du PC), depuis
# la copie de /usr/local/lib/pc-root. Relançable : chaque étape refait l'état voulu.
#
# 1. Le paquet de la release GitHub de Sunshine pour Fedora 45, empreinte SHA-256 figée
#    ci-dessous (celle que GitHub publie pour ce fichier, relue le 18 décembre 2026),
#    installé SANS ses capacités (tsflags=nocaps) : le binaire n'est jamais
#    exécutable par tous avec cap_sys_admin. Si dnf l'ignore : binaire fermé, processus
#    de claude à capacités tués, arrêt (la course a existé : le dire).
# 2. Le binaire : root:sunshine, 750, PUIS les capacités du paquet (un chown efface les
#    capacités d'un fichier). Le groupe sunshine n'a qu'un membre, astro_station :
#    claude ne peut ni le lancer (prouvé par runuser) ni le lire. Sans cette
#    barrière, claude lancerait /usr/bin/sunshine avec sa propre configuration (prep-cmd,
#    modules) et ses capacités : cap_sys_admin vaut presque root (GHSA-fp6g-27w5-489j).
# 3. Pas de groupe input (n'importe quel programme d'astro_station lirait alors tous les
#    claviers) : les règles udev du paquet (uaccess) donnent uinput et uhid à la session
#    active du poste, et Sunshine demande de toute façon une session ouverte.
# 4. Le service utilisateur du paquet, activé pour astro_station seul (le lien posé
#    SOUS astro_station, jamais par root dans son dossier) ; il démarre avec sa session.
# 5. Le pare-feu : les ports de Sunshine dans la zone pc-tailscale (tailscale0, posée par
#    installer-pc.sh), refusés dans toutes les autres par une règle riche prioritaire ;
#    et une table nftables qui refuse ces ports à l'utilisateur claude, même en local
#    (sans elle, claude créerait le compte de la page d'administration avant Rémi, puis
#    lancerait des commandes sous astro_station par ses « applications »).
# 6. sunshine.conf de Rémi : system_tray et csrf_allowed_origins, ajoutées si elles manquent.
# Aucun identifiant : Rémi crée celui de la page d'administration lui-même.
#
# Les tests (tests/deploy/atelier.sh, section pc-root) remplacent R, CURL, KILL et CHEMIN
# (sed) et mettent de faux outils en tête de CHEMIN.
set -euo pipefail
CHEMIN="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"
export PATH="$CHEMIN"
export LC_ALL=C
umask 022

R=""
CURL=/usr/bin/curl
KILL=/usr/bin/kill
REMI=astro_station
SESSION=claude
GROUPE=sunshine
ZONE=pc-tailscale
VERSION=2026.914.233613
PAQUET="Sunshine-$VERSION-1.fc45.x86_64.rpm"
# Le dépôt LizardByte/Sunshine redirige vers SunshineStream/Sunshine (API GitHub, 18 déc. 2026).
URL="https://github.com/SunshineStream/Sunshine/releases/download/v$VERSION/$PAQUET"
EMPREINTE=a46b83e8c8e6c8fc2e0601464b43e9c3fd2f67907a23b537ea64ff58ba4fadf3
BINAIRE=/usr/bin/sunshine
# Les capacités que pose le paquet (%caps du .spec de Sunshine, relu dans le RPM).
CAPS=cap_sys_admin,cap_sys_nice+p
UNITE=app-dev.lizardbyte.app.Sunshine.service
# Ports par défaut (port = 47989) : HTTPS 47984, HTTP 47989, page d'administration 47990,
# RTSP 48010 en TCP ; vidéo 47998, contrôle 47999, audio 48000 en UDP (code de Sunshine relu).
TCP="47984 47989 47990 48010"
UDP=47998-48000
NFT="$R/etc/pc-root/sunshine.nft"
NFT_UNITE=pc-sunshine-claude.service

erreur() {
  echo "sunshine : $1" >&2
  exit 1
}
dit() { printf '  %s\n' "$*"; }

# Les ports de Sunshine, un par ligne, sous la forme de firewalld (47990/tcp, 47998-48000/udp).
ports() {
  local p
  for p in $TCP; do echo "$p/tcp"; done
  echo "$UDP/udp"
}
refus() { printf 'rule priority="-100" port port="%s" protocol="%s" reject' "${1%/*}" "${1#*/}"; }

paquet() {
  local t
  { [ "$(rpm -E %fedora)" = 45 ] && [ "$(uname -m)" = x86_64 ]; } || erreur "ce paquet est celui de Fedora 45 x86_64."
  if [ "$(rpm -q --qf '%{VERSION}-%{RELEASE}' Sunshine 2>/dev/null || true)" = "$VERSION-1.fc45" ]; then
    dit "Sunshine $VERSION : déjà installé"
    return 0
  fi
  t="$(mktemp -d)"
  "$CURL" -fsSL --proto =https --proto-redir =https -o "$t/$PAQUET" "$URL" || erreur "téléchargement de $PAQUET en échec."
  [ "$(sha256sum "$t/$PAQUET" | cut -d' ' -f1)" = "$EMPREINTE" ] || erreur "$PAQUET : empreinte inattendue, rien n'est installé."
  dnf -y --setopt=tsflags=nocaps install "$t/$PAQUET" >/dev/null || erreur "dnf install $PAQUET en échec."
  rm -rf "$t"
  if [ -n "$(getcap "$R$BINAIRE")" ]; then
    # nocaps ignoré : le binaire a été 755 avec ses capacités, au moment choisi par claude
    # (c'est lui qui lance cette action). Fermé sans capacités, et ce qu'il a pu en tirer tué.
    chown root:"$GROUPE" "$R$BINAIRE"
    chmod 750 "$R$BINAIRE"
    tuer_capables
    erreur "dnf a ignoré tsflags=nocaps : binaire fermé, processus de $SESSION à capacités tués ; dis-le à Claude (l'atelier), puis relance."
  fi
  dit "Sunshine $VERSION : installé (empreinte vérifiée)"
}

# Tout processus de claude qui détient une capacité (CapPrm non nul) : tué, jusqu'à ce
# qu'il n'en reste aucun (un fils hérite des capacités de son père).
tuer_capables() {
  local p n=0 vus
  while :; do
    vus=0
    for p in $(pgrep -u "$SESSION" || true); do
      if [ -r "$R/proc/$p/status" ] && ! grep -qE '^CapPrm:[[:space:]]*0+$' "$R/proc/$p/status"; then
        "$KILL" -KILL "$p" 2>/dev/null || true
        vus=$((vus + 1))
      fi
    done
    [ "$vus" != 0 ] || return 0
    n=$((n + 1))
    [ "$n" -lt 20 ] || erreur "des processus de $SESSION à capacités renaissent : redémarre le PC."
  done
}

groupes() {
  local g
  getent group "$GROUPE" >/dev/null || groupadd -r "$GROUPE"
  # Exactement un membre (gpasswd -M remplace la liste), et le groupe principal de personne.
  gpasswd -M "$REMI" "$GROUPE" >/dev/null
  g="$(getent group "$GROUPE" | cut -d: -f3)"
  [ "$(getent group "$GROUPE" | cut -d: -f4)" = "$REMI" ] || erreur "le groupe $GROUPE a d'autres membres que $REMI."
  [ -z "$(getent passwd | awk -F: -v g="$g" '$4 == g')" ] || erreur "le groupe $GROUPE est le groupe principal d'un utilisateur."
  ! id -nG "$SESSION" | tr ' ' '\n' | grep -qxE "input|$GROUPE" || erreur "$SESSION est dans input ou $GROUPE."
  dit "groupes : $REMI seul membre de $GROUPE ; $SESSION ni dans input ni dans $GROUPE"
}

binaire() {
  local c
  [ -f "$R$BINAIRE" ] || erreur "$BINAIRE manque."
  # Dans cet ordre : chown efface les capacités ; setcap seulement une fois le binaire fermé.
  chown root:"$GROUPE" "$R$BINAIRE"
  chmod 750 "$R$BINAIRE"
  setcap "$CAPS" "$R$BINAIRE"
  [ "$(stat -c '%U:%G %a' "$R$BINAIRE")" = "root:$GROUPE 750" ] || erreur "$BINAIRE : droits inattendus."
  # getcap écrit « chemin cap_sys_admin,cap_sys_nice=p » (libcap récente) ou « chemin = …+p ».
  c="$(getcap "$R$BINAIRE" | awk '{ print $NF }')"
  [ "$c" = cap_sys_admin,cap_sys_nice=p ] || [ "$c" = cap_sys_admin,cap_sys_nice+p ] || erreur "$BINAIRE : capacités « $c »."
  # La preuve, par le noyau (access(2) avec les groupes de chacun) : ce qui compte, pas les droits lus.
  ! runuser -u "$SESSION" -- test -x "$BINAIRE" || erreur "$SESSION peut lancer $BINAIRE."
  runuser -u "$REMI" -- test -x "$BINAIRE" || erreur "$REMI ne peut pas lancer $BINAIRE."
  dit "$BINAIRE : root:$GROUPE 750, $c ; refusé à $SESSION, permis à $REMI"
}

unite() {
  local h w
  [ -f "$R/usr/lib/systemd/user/$UNITE" ] || erreur "$UNITE manque."
  # Pas pour tous (claude compris) : aucun lien global.
  w="$R/etc/systemd/user/graphical-session.target.wants/$UNITE"
  { [ ! -e "$w" ] && [ ! -L "$w" ]; } || erreur "$UNITE est activée pour tous (/etc/systemd/user)."
  h="$R$(getent passwd "$REMI" | cut -d: -f6)"
  { [ "$h" != "$R" ] && [ -d "$h" ]; } || erreur "dossier de $REMI introuvable."
  w="$h/.config/systemd/user/graphical-session.target.wants"
  runuser -u "$REMI" -- mkdir -p "$w"
  runuser -u "$REMI" -- ln -sfn "/usr/lib/systemd/user/$UNITE" "$w/$UNITE"
  dit "service : $UNITE activé pour $REMI (démarre avec sa session graphique)"
}

# sunshine.conf de Rémi : seulement les clés qui manquent, tout sous astro_station (root
# n'écrit ni ne lit rien dans son dossier, lien ou pas). Relevé sur le vrai PC (18 déc.) :
# sans zone d'icônes (GNOME), Sunshine meurt en SIGABRT après « Starting system tray » ;
# sans son origine Tailscale, la page d'administration refuse le compte (« CSRF Protection Error »).
configuration() {
  local h f ip k v
  ip="$(tailscale ip -4 2>/dev/null | head -n 1)"
  [[ "$ip" =~ ^100\.(6[4-9]|[7-9][0-9]|1[01][0-9]|12[0-7])\.[0-9]{1,3}\.[0-9]{1,3}$ ]] || erreur "IP Tailscale du PC illisible (« $ip »)."
  h="$R$(getent passwd "$REMI" | cut -d: -f6)"
  f="$h/.config/sunshine/sunshine.conf"
  runuser -u "$REMI" -- mkdir -p "${f%/*}"
  for k in system_tray csrf_allowed_origins; do
    if runuser -u "$REMI" -- grep -qE "^[[:space:]]*${k}[[:space:]]*=" "$f" 2>/dev/null; then
      dit "sunshine.conf : $k déjà posée, inchangée"
      continue
    fi
    case "$k" in system_tray) v=disabled ;; csrf_allowed_origins) v="https://$ip:47990" ;; esac
    # Une dernière ligne sans fin de ligne : la nôtre commence sur une ligne neuve.
    if [ -n "$(runuser -u "$REMI" -- tail -c 1 "$f" 2>/dev/null)" ]; then
      printf '\n%s = %s\n' "$k" "$v" | runuser -u "$REMI" -- tee -a "$f" >/dev/null
    else
      printf '%s = %s\n' "$k" "$v" | runuser -u "$REMI" -- tee -a "$f" >/dev/null
    fi
    dit "sunshine.conf : $k = $v"
  done
}

pare_feu() {
  local z p
  firewall-cmd --permanent --zone="$ZONE" --query-interface=tailscale0 >/dev/null 2>&1 ||
    erreur "la zone $ZONE (tailscale0) manque : Rémi lance d'abord sa commande (README)."
  for p in $(ports); do
    firewall-cmd --permanent --zone="$ZONE" --add-port="$p" >/dev/null
  done
  for z in $(firewall-cmd --permanent --get-zones); do
    [ "$z" != "$ZONE" ] || continue
    for p in $(ports); do
      firewall-cmd --permanent --zone="$z" --remove-port="$p" >/dev/null 2>&1 || true
      firewall-cmd --permanent --zone="$z" --query-rich-rule="$(refus "$p")" >/dev/null 2>&1 ||
        firewall-cmd --permanent --zone="$z" --add-rich-rule="$(refus "$p")" >/dev/null
    done
  done
  firewall-cmd --reload >/dev/null
  # Vérification sur les zones actives (« zone (default) » : le premier mot seul). Le port
  # seul se cherche dans --list-ports (--query-port répond oui pour une plage qui le contient).
  for z in $(firewall-cmd --get-active-zones | awk '!/^[[:space:]]/ { print $1 }'); do
    for p in $(ports); do
      if [ "$z" = "$ZONE" ]; then
        firewall-cmd --zone="$z" --list-ports | tr ' ' '\n' | grep -qxF "$p" || erreur "la zone $ZONE n'ouvre pas $p."
      else
        ! firewall-cmd --zone="$z" --list-ports | tr ' ' '\n' | grep -qxF "$p" || erreur "la zone $z ouvre encore $p."
        firewall-cmd --zone="$z" --query-rich-rule="$(refus "$p")" >/dev/null || erreur "la zone $z n'a pas la règle qui refuse $p."
      fi
    done
  done
  dit "pare-feu : $(ports | tr '\n' ' ')seulement par tailscale0 (zone $ZONE) ; refusés dans les autres zones"
}

# Les ports de Sunshine refusés à claude, par son uid, en sortie : 127.0.0.1, l'adresse
# du PC, tout. Une table à part (firewalld ne recharge que la sienne), reposée au démarrage.
refus_claude() {
  local u l
  u="$(id -u "$SESSION")"
  { [[ "$u" =~ ^[0-9]+$ ]] && [ "$u" != 0 ]; } || erreur "uid de $SESSION illisible."
  install -d -m 755 "${NFT%/*}"
  printf '%s\n' 'table inet pc_sunshine' 'delete table inet pc_sunshine' 'table inet pc_sunshine {' '  chain sortie {' \
    '    type filter hook output priority filter; policy accept;' \
    "    meta skuid $u tcp dport { ${TCP// /, } } reject" "    meta skuid $u udp dport $UDP reject" '  }' '}' >"$NFT"
  chmod 644 "$NFT"
  printf '%s\n' '[Unit]' "Description=Sunshine : ports refusés à $SESSION (pc-root)" 'After=firewalld.service' '' \
    '[Service]' 'Type=oneshot' 'RemainAfterExit=yes' "ExecStart=/usr/sbin/nft -f ${NFT#"$R"}" '' \
    '[Install]' 'WantedBy=multi-user.target' >"$R/etc/systemd/system/$NFT_UNITE"
  chmod 644 "$R/etc/systemd/system/$NFT_UNITE"
  systemctl daemon-reload
  systemctl enable "$NFT_UNITE" >/dev/null 2>&1 || erreur "systemctl enable $NFT_UNITE en échec."
  systemctl restart "$NFT_UNITE" || erreur "$NFT_UNITE ne démarre pas (règles nftables refusées ?)."
  l="$(nft list chain inet pc_sunshine sortie 2>/dev/null || true)"
  { grep -q 'skuid.*47990.*reject' <<<"$l" && grep -q 'skuid.*udp dport 47998-48000 reject' <<<"$l"; } ||
    erreur "la table pc_sunshine ne refuse pas les ports à $SESSION : $l"
  dit "nftables : ports de Sunshine refusés à $SESSION (uid $u), même en local ($NFT_UNITE)"
}

modeset() {
  if [ "$(cat "$R/sys/module/nvidia_drm/parameters/modeset" 2>/dev/null)" = Y ]; then
    dit "nvidia_drm.modeset : Y (capture KMS possible)"
  else
    dit "attention : nvidia_drm.modeset n'est pas à Y : pas de capture KMS (README, « Sunshine »)"
  fi
}

[ "$(id -u)" = 0 ] || erreur "en root seulement (sudo pc-root sunshine-installer)."
[ "$#" = 0 ] || erreur "aucun argument."
groupes
paquet
binaire
refus_claude
pare_feu
unite
configuration
modeset
# Relevé sur le vrai PC : un systemd --user lancé avant l'ajout au groupe sunshine échoue en 203/EXEC.
dit "Fini. Rémi : redémarre le PC (ou ferme toutes tes sessions) avant le premier usage, puis ouvre"
dit "ta session devant le PC et la page d'administration (README, « Sunshine »)."
