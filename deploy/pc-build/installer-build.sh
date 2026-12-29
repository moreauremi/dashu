#!/usr/bin/env bash
# Prépare le conteneur Incus « build » du PC pour la liaison de l'atelier
# (README, « Le conteneur build »). Rémi le lance, avec sudo, depuis un clone à
# lui : la session Claude du PC (utilisateur claude) n'a plus accès à Incus.
#
#   installer-build.sh installer <IPv4 du PC sur le réseau local>
#       sshd dans « build », utilisateur « atelier » (sans root), la commande forcée
#       build-atelier, le proxy Incus <IP du PC>:22022 vers le sshd du conteneur
#       (nat=true : l'adresse de l'atelier reste visible, donc from= joue).
#   installer-build.sh poser-cle '<ligne authorized_keys>'
#       la ligne que creer.sh --build affiche, validée, posée comme SEULE ligne
#       de /etc/ssh/atelier_authorized_keys (à root : voir AUTORISEES), et la règle
#       d'entrée de l'ACL (source = le from= de la ligne, port 22) posée si elle manque.
#   installer-build.sh retirer-cle     la clé et sa règle d'entrée sont retirées (l'atelier n'entre plus)
#   installer-build.sh retirer         la clé et le proxy sont retirés
#
# Chaque sous-commande peut être relancée : ce qui est déjà fait est dit, rien
# n'est refait. Aucun secret ici : la ligne ne contient que la clé PUBLIQUE.
#
# Non vérifié (pas d'Incus où ce script a été écrit) : les contraintes exactes de
# nat=true, la mise à jour à chaud de ipv4.address, et le transfert du pare-feu
# de Fedora vers incusbr0. Si l'atelier n'entre pas, voir le README.
#
# Les tests (tests/deploy/atelier.sh, section pc-build) remplacent INCUS et
# IPROUTE (sed) par des faux.
set -euo pipefail
export PATH="/usr/local/bin:/usr/bin:/bin"
# Incus traduit ses sorties (« État : RUNNING » en français) : les lectures plus bas
# cherchent l'anglais.
export LC_ALL=C
umask 077

INCUS=incus
IPROUTE=/usr/sbin/ip
CT=build
# L'ACL de sortie du conteneur (posée à la main, README) : dès qu'elle a une règle
# d'entrée ou de sortie, tout le trafic de ce sens sans règle est refusé.
ACL=build-sortie
UTIL=atelier
CARTE=eth0
PORT=22022
PROXY=atelier-ssh
COMMANDE=/usr/local/sbin/build-atelier
# À root, hors du dossier de l'utilisateur : un script lancé par « exec » (sous
# atelier) ne peut pas réécrire sa propre ligne (from=, command=, restrict).
AUTORISEES=/etc/ssh/atelier_authorized_keys
SSHD_CONF=/etc/ssh/sshd_config.d/10-atelier-build.conf
ICI="$(cd "$(dirname "$0")" && pwd)"
# La ligne que creer.sh --build affiche (une seule, cette forme exacte).
LIGNE_RE='^restrict,from="([0-9.]+)",command="'"$COMMANDE"'" ssh-ed25519 [A-Za-z0-9+/]+={0,2} atelier-build$'

erreur() {
  echo "installer-build : $1" >&2
  exit 1
}
dit() { printf '  %s\n' "$*"; }

# IPv4 d'un réseau local (10/8, 172.16/12, 192.168/16) : ni Tailscale, ni boucle, ni lien local.
ipv4_lan() {
  local o='(25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])' a b
  [[ "$1" =~ ^$o\.$o\.$o\.$o$ ]] || return 1
  IFS=. read -r a b _ _ <<<"$1"
  [ "$a" = 10 ] || { [ "$a" = 172 ] && [ "$b" -ge 16 ] && [ "$b" -le 31 ]; } || { [ "$a" = 192 ] && [ "$b" = 168 ]; }
}

# Une commande dans le conteneur, entrée standard fermée (sauf redirection explicite).
ct() { "$INCUS" exec "$CT" -- "$@"; }
# Le contenu d'un fichier du conteneur (vide si absent).
lire() { ct cat "$1" 2>/dev/null </dev/null || true; }
# ecrire <utilisateur> <fichier> <umask> : l'entrée standard devient le fichier, par renommage.
ecrire() {
  # shellcheck disable=SC2016 # $1, $2 sont pour le shell du conteneur
  ct runuser -u "$1" -- sh -c 'umask "$2"; cat >"$1.new" && mv -f "$1.new" "$1"' sh "$2" "$3"
}

verifier_conteneur() {
  "$INCUS" info "$CT" 2>/dev/null </dev/null | grep -qi '^Status: running' ||
    erreur "le conteneur $CT n'existe pas ou n'est pas démarré (incus start $CT)."
}

# Une ACL qui a des règles refuse en entrée tout ce qui n'a pas de règle, même par
# la redirection nat : l'atelier (from= de sa clé) doit être autorisé vers le port 22.
# Lue dans « incus network acl show » : une règle ingress qui a les quatre champs.
regle_entree_presente() {
  "$INCUS" network acl show "$ACL" </dev/null 2>/dev/null | awk -v src="$1/32" '
    function fin() { if (a && p && s && d) trouve = 1; a = p = s = d = 0 }
    /^[a-z_]+:/ { fin(); dir = $1 }
    dir == "ingress:" && /^- / { fin() }
    dir == "ingress:" {
      if ($0 ~ /action: allow$/) a = 1
      if ($0 ~ /protocol: tcp$/) p = 1
      if ($0 ~ ("source: " src "$")) s = 1
      if ($0 ~ /destination_port: "?22"?$/) d = 1
    }
    END { fin(); exit !trouve }'
}
ouvrir_entree() {
  "$INCUS" network acl show "$ACL" </dev/null >/dev/null 2>&1 ||
    erreur "l'ACL $ACL est introuvable : la règle d'entrée de $1 ne peut pas être posée (README, « Le conteneur build »)."
  if regle_entree_presente "$1"; then
    dit "ACL $ACL : entrée de $1 vers le port 22 : déjà fait"
  else
    "$INCUS" network acl rule add "$ACL" ingress action=allow protocol=tcp "source=$1/32" destination_port=22 </dev/null ||
      erreur "la règle d'entrée de $1 n'a pas pu être posée dans l'ACL $ACL."
    dit "ACL $ACL : entrée de $1 vers le port 22 : posée"
  fi
}
fermer_entree() {
  "$INCUS" network acl rule remove "$ACL" ingress action=allow protocol=tcp "source=$1/32" destination_port=22 </dev/null >/dev/null 2>&1 || true
  dit "ACL $ACL : entrée de $1 retirée"
}
# L'adresse du from= de la ligne posée (vide s'il n'y en a pas).
ip_autorisee() {
  local ip
  ip="$(lire "$AUTORISEES" | sed -n 's/^restrict,from="\([0-9.]*\)".*/\1/p' | head -n 1)"
  ! ipv4_lan "$ip" || printf '%s' "$ip"
}

installer() {
  local ip="$1" ipct voulu actuel passerelle p
  ipv4_lan "$ip" || erreur "« $ip » n'est pas une IPv4 de réseau local (192.168.x.x, 10.x.x.x ou 172.16-31.x.x)."
  verifier_conteneur

  # 0. Isolation (README : l'ACL de sortie du conteneur) prouvée par un essai réel,
  # avant d'ouvrir quoi que ce soit : Internet passe (sinon l'essai ne prouve
  # rien), la box du réseau local (passerelle du PC) ne répond pas.
  passerelle="$("$IPROUTE" -4 route show default </dev/null 2>/dev/null | awk '{print $3; exit}' || true)"
  ipv4_lan "$passerelle" || erreur "passerelle du PC illisible (« $passerelle ») : l'isolation de $CT n'est pas vérifiable."
  # shellcheck disable=SC2016 # $1, $2 sont pour le shell du conteneur
  joint() { ct timeout 4 bash -c 'exec 3<>"/dev/tcp/$1/$2"' sh "$1" "$2" </dev/null >/dev/null 2>&1; }
  joint deb.debian.org 80 || erreur "$CT ne joint pas deb.debian.org:80 : sans Internet, l'isolation n'est pas vérifiable."
  for p in 53 80 443; do
    ! joint "$passerelle" "$p" ||
      erreur "$CT joint $passerelle:$p (réseau local) : pose d'abord l'ACL de sortie (README, « Le conteneur build ») ; rien n'est installé."
  done
  dit "isolation : $CT joint Internet, pas la box ($passerelle : ports 53, 80, 443)"

  # 1. sshd, l'utilisateur, le dossier de travail. Le dossier est créé SOUS
  # l'utilisateur : en root, « install -d » suivrait un lien posé là par un
  # script « exec » (travail -> /etc) et donnerait /etc à atelier.
  # shellcheck disable=SC2016 # pour le shell du conteneur
  ct sh -c 'command -v sshd >/dev/null || [ -x /usr/sbin/sshd ] ||
    { apt-get update -q && DEBIAN_FRONTEND=noninteractive apt-get install -y -q openssh-server >/dev/null; }
    id "$1" >/dev/null 2>&1 || useradd -m -s /bin/bash "$1"
    runuser -u "$1" -- mkdir -p -m 700 "/home/$1/travail"' sh "$UTIL" </dev/null
  dit "sshd, utilisateur $UTIL (sans root, sans sudo) et /home/$UTIL/travail : en place"

  # 2. La commande forcée : poussée seulement si elle a changé.
  voulu="$(sha256sum <"$ICI/build-atelier" | cut -c1-64)"
  actuel="$(ct sha256sum "$COMMANDE" 2>/dev/null </dev/null | cut -c1-64 || true)"
  if [ "$actuel" = "$voulu" ]; then
    dit "$COMMANDE : déjà fait"
  else
    "$INCUS" file push "$ICI/build-atelier" "$CT$COMMANDE" --uid 0 --gid 0 --mode 755
    dit "$COMMANDE : posée"
  fi

  # 3. sshd : clé seulement, un seul utilisateur, ni root ni redirection.
  voulu="AllowUsers $UTIL
AuthorizedKeysFile $AUTORISEES
PermitRootLogin no
PasswordAuthentication no
KbdInteractiveAuthentication no
AuthenticationMethods publickey
AllowTcpForwarding no
X11Forwarding no
PermitTunnel no"
  if [ "$(lire "$SSHD_CONF")" = "$voulu" ]; then
    dit "sshd : réglages déjà fait"
  else
    printf '%s\n' "$voulu" | ecrire root "$SSHD_CONF" 022
    ct sshd -t </dev/null || erreur "sshd refuse les réglages écrits ($SSHD_CONF) : retire ce fichier dans $CT."
    dit "sshd : réglages écrits"
  fi
  ct systemctl enable --now ssh </dev/null >/dev/null 2>&1 || erreur "le service ssh ne démarre pas dans $CT."
  ct systemctl reload ssh </dev/null >/dev/null 2>&1 || true
  # Preuve que les réglages sont ceux de sshd (sshd_config.d lu ?), pas seulement écrits.
  actuel="$(ct sshd -T </dev/null 2>/dev/null || true)"
  for voulu in "allowusers $UTIL" "authorizedkeysfile $AUTORISEES( /etc/ssh/panneau_authorized_keys)?" "permitrootlogin no" "passwordauthentication no"; do
    grep -qxE -- "$voulu" <<<"$actuel" || erreur "sshd n'applique pas « $voulu » : sshd_config n'inclut pas sshd_config.d ?"
  done

  # 4. IP fixe du conteneur (nat=true la demande), puis le proxy.
  ipct="$(ct ip -4 -o addr show dev "$CARTE" </dev/null 2>/dev/null | awk '{print $4; exit}' | cut -d/ -f1 || true)"
  ipv4_lan "$ipct" || erreur "adresse de $CT sur $CARTE illisible ($ipct)."
  if "$INCUS" config show --expanded "$CT" </dev/null | grep -qx "[[:space:]]*ipv4.address: $ipct"; then
    dit "IP fixe $ipct : déjà fait"
  else
    "$INCUS" config device override "$CT" "$CARTE" "ipv4.address=$ipct" </dev/null 2>/dev/null ||
      "$INCUS" config device set "$CT" "$CARTE" ipv4.address "$ipct" </dev/null ||
      erreur "IP fixe de $CT impossible (incus config device override $CT $CARTE ipv4.address=$ipct)."
    dit "IP fixe $ipct : posée"
  fi
  voulu="tcp:$ip:$PORT tcp:$ipct:22 true"
  actuel="$("$INCUS" config device get "$CT" "$PROXY" listen </dev/null 2>/dev/null || true) $("$INCUS" config device get "$CT" "$PROXY" connect </dev/null 2>/dev/null || true) $("$INCUS" config device get "$CT" "$PROXY" nat </dev/null 2>/dev/null || true)"
  if [ "$actuel" = "$voulu" ]; then
    dit "proxy $PROXY ($ip:$PORT vers $ipct:22) : déjà fait"
  else
    "$INCUS" config device remove "$CT" "$PROXY" </dev/null >/dev/null 2>&1 || true
    "$INCUS" config device add "$CT" "$PROXY" proxy "listen=tcp:$ip:$PORT" "connect=tcp:$ipct:22" nat=true </dev/null
    dit "proxy $PROXY ($ip:$PORT vers $ipct:22, nat) : posé"
  fi

  # 5. À comparer avec ce que creer.sh --build affiche (clé d'hôte relevée depuis l'atelier).
  echo
  dit "clé d'hôte de $CT : $(ct ssh-keygen -l -f /etc/ssh/ssh_host_ed25519_key.pub </dev/null 2>/dev/null || echo illisible)"
  # Lecture seule, sans sudo, meilleur effort : le port doit être ouvert en entrée.
  if command -v firewall-cmd >/dev/null 2>&1; then
    dit "pare-feu de Fedora, zone par défaut : $(firewall-cmd --get-default-zone 2>/dev/null || echo illisible) (le port $PORT doit être ouvert en entrée ; non vérifié ici)"
  fi
  dit "Suite : creer.sh --build $ip sur l'hôte Proxmox affiche la ligne à poser ici (poser-cle)."
}

poser_cle() {
  local ligne="$1" ip_from ancien
  if [ "${#ligne}" -gt 400 ] || [[ "$ligne" == *$'\n'* ]] || [[ "$ligne" == *$'\r'* ]] || [[ ! "$ligne" =~ $LIGNE_RE ]]; then
    erreur "ligne refusée : une seule ligne « restrict,from=\"<IPv4>\",command=\"$COMMANDE\" ssh-ed25519 <clé> atelier-build » est attendue."
  fi
  ip_from="${BASH_REMATCH[1]}"
  ipv4_lan "$ip_from" || erreur "ligne refusée : from=\"$ip_from\" n'est pas une IPv4 de réseau local."
  verifier_conteneur
  # Une autre adresse que l'ancienne : l'ancienne règle d'entrée est retirée.
  ancien="$(ip_autorisee)"
  [ -z "$ancien" ] || [ "$ancien" = "$ip_from" ] || fermer_entree "$ancien"
  ouvrir_entree "$ip_from"
  if [ "$(lire "$AUTORISEES")" = "$ligne" ]; then
    dit "clé de l'atelier : déjà fait"
    return 0
  fi
  printf '%s\n' "$ligne" | ecrire root "$AUTORISEES" 022
  dit "clé de l'atelier posée dans $AUTORISEES (seule ligne du fichier)"
}

retirer_cle() {
  local ancien
  verifier_conteneur
  ancien="$(ip_autorisee)"
  [ -z "$ancien" ] || fermer_entree "$ancien"
  ct rm -f "$AUTORISEES" </dev/null
  dit "clé de l'atelier retirée : l'atelier n'entre plus dans $CT"
}

case "$#:${1:-}" in
  2:installer) installer "$2" ;;
  2:poser-cle) poser_cle "$2" ;;
  1:retirer-cle) retirer_cle ;;
  1:retirer)
    retirer_cle
    "$INCUS" config device remove "$CT" "$PROXY" </dev/null >/dev/null 2>&1 || true
    dit "proxy $PROXY retiré"
    ;;
  *) erreur "usage : installer <IPv4 du PC> | poser-cle '<ligne>' | retirer-cle | retirer" ;;
esac
