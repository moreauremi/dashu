#!/usr/bin/env bash
# Crée l'atelier (Claude Code sur le serveur) en une commande, et le répare
# (SPEC, « Atelier », étape 1). En root, SUR L'HÔTE PROXMOX (root@pve), avec
# l'empreinte d'un commit RELU (constats I3 et I8 : jamais la branche v1, que
# l'atelier peut écrire ; voir le README, « Atelier », pour choisir C) :
#
#   C=<empreinte complète du commit relu>
#   curl -fsSL "https://raw.githubusercontent.com/moreauremi/dashu/$C/deploy/atelier/creer.sh" | bash -s -- --commit "$C"
#
# Tout ce que le script fait installer vient de ce même commit : install.sh de
# l'atelier (qui prend ses fichiers dans l'archive des sources de ce commit)
# et memoire-admin, posé dans le conteneur memoire tel quel (un fichier, lu
# comme une donnée sur l'hôte et jamais exécuté ici).
#
# Ce qu'il fait seul, dans l'ordre :
#    1. numéro du conteneur : celui qui s'appelle déjà « atelier », sinon 123
#       s'il est libre, sinon `pvesh get /cluster/nextid` ;
#    2. création : Debian 13, non privilégié, nesting=1, 4 cœurs, 15 Go de
#       mémoire, 2 Go d'échange, 8 Go sur local-lvm, onboot, 40 Go sur ssd2
#       montés sur /srv/atelier, /dev/net/tun, démarrage ;
#    3. installation dans le conteneur (install.sh de l'atelier, depuis GitHub) ;
#    4. Tailscale (QUESTION 1 : un lien à ouvrir) ; puis l'étiquette
#       tag:atelier et la règle d'accès (constat I7) : vérifiées ici, posées
#       une fois par Rémi dans la console (le script affiche le texte exact) ;
#    5. la mémoire (conteneur « memoire ») : memoire-admin de ce commit posé ;
#    6. les jetons de la mémoire, du conteneur memoire au conteneur atelier,
#       sans jamais passer par l'écran ;
#    7. les clés SSH à commande forcée vers dashu et la mémoire,
#       générées sous atelier-cles (le gardien des clés), jamais sous atelier ;
#       7 bis : le code du portfolio (conteneur « portfolio ») : commande
#       forcée, crochet pre-receive et portfolio-publier de ce commit posés,
#       clé atelier-portfolio-git autorisée pour l'utilisateur portfolio ;
#       7 ter (seulement avec --toca <n°>) : le conteneur toca, shell root
#       pour Claude par le gardien, isolé par le pare-feu de Proxmox ;
#       7 quater (seulement avec --build <IPv4 du PC>) : le conteneur build du
#       PC de Rémi (compilations, sans root) : clé et adresse chez le gardien,
#       clé d'hôte relevée, et la ligne authorized_keys À POSER CÔTÉ PC, affichée.
#       Deux passages de la même commande : le premier finit en ✘ tant que la
#       session du PC n'a pas posé la ligne ;
#    8. GitHub (QUESTION 2 : une clé publique à coller, le script attend seul) ;
#    9. les services et les timers ; 9 bis : le bac à sable complet (jamais
#       le mode « imbriqué », qui laisserait Claude en sortir) ;
#   10. la connexion (QUESTION 3 : compte1, un lien et un code) ;
#   11. le récapitulatif ✔ / ✘ et la commande pour entrer dans le conteneur.
#
# Il se relance sans risque : chaque étape regarde d'abord ce qui existe, dit
# « déjà fait » et passe, ou répare ce qui manque. Il ne recrée jamais un
# conteneur, un montage, une clé, un jeton ou une connexion qui marchent, et ne
# touche jamais aux données de /srv/atelier. Code de sortie non nul s'il
# reste un ✘.
#
# Sécurité (SPEC, « Sécurité ») :
#   - rien de l'atelier ne s'exécute ici : ce que l'hôte lit dans un conteneur
#     (état, liste, clé publique, adresse) est une donnée, comparée ou validée,
#     jamais évaluée (ni eval, ni source, ni nom de fichier venu d'un conteneur) ;
#   - une clé publique lue dans l'atelier doit être une seule ligne
#     « ssh-ed25519 <base64> [commentaire] », son IP Tailscale une adresse
#     100.64.0.0/10 : sinon rien n'est écrit chez dashu ou la mémoire ;
#   - les jetons vont de `memoire-jeton creer` à `atelier-secret` par un seul
#     tube : ni variable, ni argument, ni fichier, ni écran.
#
# Option --sans-terminal (SPEC, « Validation des mises à jour sur l'iPhone ») :
# pour l'agent de l'hôte, qui n'a pas de terminal. Pas de contrôle de /dev/tty ;
# aucun conteneur créé (« atelier » doit exister, sinon arrêt) ; une étape qui
# poserait une question (Tailscale, clé GitHub, connexion d'un compte) finit
# tout de suite en ✘, « à faire à la console : … », sans attendre. Le reste ne
# change pas : une relance sur un atelier complet finit en ✔.
#
# Réglages possibles (variables d'environnement, pour un homelab différent) :
#   ATELIER_PONT          pont réseau du conteneur (vmbr0)
#
# Tout le script est dans des fonctions, appelées par la dernière ligne : avec
# « curl … | bash », bash lit ainsi tout le script avant d'agir.
set -euo pipefail
set +x
umask 077

# Les commandes de Proxmox tournent avec umask 022, pas 077. `pct create` d'un
# conteneur non privilégié crée /var/lib/lxc/<n°> avec les droits de l'umask
# reçu ; en 0700 (réservé à root), le `tar` lancé sous l'utilisateur décalé du
# conteneur (uid 100000) n'y entre pas et échoue (code 2). Le reste du script
# garde 077. Chaque enveloppe est un sous-shell : l'umask ne déborde pas, et
# l'entrée standard, la sortie et le code de sortie passent tels quels (tubes
# des jetons compris : rien n'est lu ni écrit en plus).
pct() { (umask 022 && command pct "$@"); }
pveam() { (umask 022 && command pveam "$@"); }
pvesm() { (umask 022 && command pvesm "$@"); }
pvesh() { (umask 022 && command pvesh "$@"); }

# Lance une commande de Proxmox, muette si tout va bien. En cas d'échec, ses 30
# dernières lignes (c'est là que Proxmox écrit les messages de tar, de lvm…)
# passent sur la sortie d'erreur, puis le code de sortie est rendu. Jamais pour
# une commande qui touche aux jetons (memoire-jeton, atelier-secret) : leur
# sortie n'est ni capturée ni affichée.
lancer() { # lancer <commande…>
  local t rc=0
  t="$(mktemp)" || return 1
  "$@" >"$t" 2>&1 || rc=$?
  [ "$rc" -eq 0 ] || tail -n 30 "$t" >&2
  rm -f "$t"
  return "$rc"
}

# ---------- Constantes ----------

NOM=atelier
NUMERO_PREFERE=123
STOCKAGE_SYSTEME=local-lvm
TAILLE_SYSTEME=8
STOCKAGE_DONNEES=ssd2
TAILLE_DONNEES=40
STOCKAGE_MODELES=local
PONT="${ATELIER_PONT:-vmbr0}"
COMPTES=(compte1)
# DEPOT_BRUT : https://raw.githubusercontent.com/moreauremi/dashu/<empreinte>,
# fixé par --commit (main).
DEPOT_BRUT=""
SANS_TERMINAL=0
GITHUB_DEPOT="moreauremi/dashu"
GITHUB_LIEN_CLE="https://github.com/moreauremi/dashu/settings/keys/new"
TUN_1="lxc.cgroup2.devices.allow: c 10:200 rwm"
TUN_2="lxc.mount.entry: /dev/net/tun dev/net/tun none bind,create=file"
# Les clés vivent chez le gardien des clés (utilisateur atelier-cles, 0700),
# jamais sous atelier, l'utilisateur de Claude (SPEC, étape 10, constat B1).
SSH_CLES=/var/lib/atelier-cles/ssh
# Une clé publique acceptée : une ligne, ed25519, commentaire facultatif sans
# espace ni guillemet.
CLE_RE='^ssh-ed25519 [A-Za-z0-9+/]+={0,2}( [A-Za-z0-9@._-]+)?$'

# ---------- Affichage ----------

if [ -t 1 ]; then
  GRAS=$'\033[1m' JAUNE=$'\033[33m' ROUGE=$'\033[31m' VERT=$'\033[32m' NORMAL=$'\033[0m'
else
  GRAS="" JAUNE="" ROUGE="" VERT="" NORMAL=""
fi
titre() { printf '\n%s==> %s%s\n' "$GRAS" "$*" "$NORMAL"; }
info() { printf '    %s\n' "$*"; }
ok() { printf '    %s✔%s %s\n' "$VERT" "$NORMAL" "$*"; }
deja() { printf '    %s✔%s %s : déjà fait\n' "$VERT" "$NORMAL" "$*"; }
warn() { printf '%s[!]%s %s\n' "$JAUNE" "$NORMAL" "$*" >&2; }
die() {
  printf '%s[x]%s %s\n' "$ROUGE" "$NORMAL" "$*" >&2
  exit 1
}
# Dans une étape (sous-shell) : le message, puis l'étape s'arrête en ✘.
echec() {
  printf '    %s✘%s %s\n' "$ROUGE" "$NORMAL" "$*" >&2
  exit 1
}
# Pour --sans-terminal : une question qu'on ne peut pas poser. Écrit le ✘ ; à
# l'appelant de sortir de l'étape (exit 1) ou de passer au suivant.
a_la_console() { # a_la_console <ce qui manque> <le geste>
  printf '    %s✘%s %s : à faire à la console : %s\n' "$ROUGE" "$NORMAL" "$1" "$2" >&2
}
question() { printf '\n%s%s>>> %s%s\n' "$GRAS" "$JAUNE" "$*" "$NORMAL"; }
# Le texte venu d'un conteneur, sans caractère de contrôle (ni séquence
# d'échappement, ni effacement de ligne) : un conteneur compromis ne peut pas
# maquiller l'écran de l'hôte (m4). Garde les retours à la ligne et les
# tabulations.
nettoyer_ecran() { LC_ALL=C tr -d '\000-\010\013-\037\177'; }

# ---------- Outils ----------

# Commande dans le conteneur atelier (stdin fermé, sauf redirection explicite).
dans() { pct exec "$CTID" -- "$@"; }

# Commande sous l'utilisateur atelier, dans un environnement vide.
sous_atelier() {
  pct exec "$CTID" -- runuser -u atelier -- env -i HOME=/home/atelier USER=atelier LANG=C.UTF-8 \
    PATH=/usr/local/bin:/usr/bin:/bin "$@"
}

# Commande sous le gardien des clés (atelier-cles), dans un environnement vide.
sous_cles() {
  pct exec "$CTID" -- runuser -u atelier-cles -- env -i HOME=/var/lib/atelier-cles USER=atelier-cles LANG=C.UTF-8 \
    PATH=/usr/bin:/bin "$@"
}

# Numéro d'un conteneur par son nom (dernière colonne de `pct list`), ou rien.
par_nom() {
  local n
  n="$(pct list 2>/dev/null | awk -v nom="$1" 'NR > 1 && $NF == nom {print $1; exit}')"
  [[ "$n" =~ ^[0-9]{3,9}$ ]] && printf '%s' "$n"
  return 0
}

en_marche() { pct status "$1" 2>/dev/null | grep -x 'status: running' >/dev/null; }

# Clé publique valide ? (une seule ligne, motif CLE_RE, longueur raisonnable)
cle_valide() {
  local l="$1"
  [ "${#l}" -le 300 ] && [[ "$l" != *$'\n'* ]] && [[ "$l" != *$'\r'* ]] && [[ "$l" =~ $CLE_RE ]]
}

# Les deux premiers champs d'une clé déjà validée (le commentaire est
# toujours remplacé par un commentaire fixe choisi ici).
cle_nue() {
  local type b64 _reste
  read -r type b64 _reste <<<"$1"
  printf '%s %s' "$type" "$b64"
}

# IPv4 Tailscale valide : 100.64.0.0/10 (100.64.x.x à 100.127.x.x).
ip_tailscale_valide() {
  local ip="$1" o='(0|[1-9][0-9]{0,2})'
  [[ "$ip" =~ ^100\.$o\.$o\.$o$ ]] || return 1
  local b="${BASH_REMATCH[1]}" c="${BASH_REMATCH[2]}" d="${BASH_REMATCH[3]}"
  [ "$b" -ge 64 ] && [ "$b" -le 127 ] && [ "$c" -le 255 ] && [ "$d" -le 255 ]
}

# Script de pose d'une ligne dans un fichier d'un conteneur (authorized_keys,
# known_hosts). Il tourne dans le conteneur cible ; la ligne arrive sur
# l'entrée standard, le fichier, le motif et le mode sont des constantes de ce
# script. Une ligne identique : rien ne change. Les lignes qui correspondent
# au motif (le commentaire fixe de l'atelier, ou le nom d'hôte) sont
# remplacées, et seulement elles. Écrit par renommage ; répond deja, ajoute
# ou remplace.
# shellcheck disable=SC2016 # $1… sont pour le shell du conteneur
POSER_LIGNE='set -eu
f="$1"; motif="$2"; mode="$3"
IFS= read -r ligne
d="${f%/*}"
[ -d "$d" ] || mkdir -m 700 "$d"
[ -e "$f" ] || { : >"$f"; chmod "$mode" "$f"; }
if grep -qxF -- "$ligne" "$f"; then echo deja; exit 0; fi
if grep -qE -- "$motif" "$f"; then etat=remplace; else etat=ajoute; fi
tmp="$(mktemp "$f.XXXXXX")"
grep -vE -- "$motif" "$f" >"$tmp" || true
printf "%s\n" "$ligne" >>"$tmp"
chmod "$mode" "$tmp"
mv -f "$tmp" "$f"
echo "$etat"'

# Lance une étape dans un sous-shell (set -e y joue pleinement). Code 0 :
# fait ; 3 : déjà fait ; autre : ✘. Les étapes dont elle dépend doivent être ✔.
declare -A ETAT=()
RECAP=()
etape() { # etape <n> <libellé> <fonction> [n° des étapes requises…]
  local n="$1" lib="$2" f="$3" p rc
  shift 3
  for p in "$@"; do
    if [ "${ETAT[$p]:-}" != ok ]; then
      ETAT[$n]=ko
      RECAP+=("✘ $n. $lib : non tentée (l'étape $p n'a pas abouti)")
      return 0
    fi
  done
  titre "$n. $lib"
  set +e
  (
    set -eE
    trap 'printf "    ✘ commande en échec (ligne %s)\n" "$LINENO" >&2' ERR
    "$f"
  )
  rc=$?
  set -e
  case "$rc" in
    0) ETAT[$n]=ok && RECAP+=("✔ $n. $lib") ;;
    3) ETAT[$n]=ok && RECAP+=("✔ $n. $lib (déjà fait)") ;;
    *) ETAT[$n]=ko && RECAP+=("✘ $n. $lib") ;;
  esac
}

# ---------- Avant tout ----------

verifier_hote() {
  [ "$(id -u)" -eq 0 ] || die "À lancer en root, sur l'hôte Proxmox."
  local c
  for c in pct pvesh pveam pvesm; do
    [ -n "$(type -P "$c")" ] || die "$c introuvable : ce script tourne sur l'hôte Proxmox (root@pve), pas dans un conteneur."
  done
  # Les trois questions se font sur le terminal, jamais sur l'entrée du
  # script (curl | bash). Sans terminal : arrêt avant de rien créer (sauf
  # --sans-terminal, qui ne pose aucune question).
  if [ "$SANS_TERMINAL" = 0 ] && ! { : </dev/tty; } 2>/dev/null; then
    die "Aucun terminal (/dev/tty) : lance la commande depuis la console ou une session SSH de l'hôte. Rien n'a été créé."
  fi
}

# ---------- 1. Numéro du conteneur ----------

choisir_numero() {
  titre "1. Numéro du conteneur"
  EXISTE=""
  CTID="$(par_nom "$NOM")"
  if [ -n "$CTID" ]; then
    EXISTE=1
    deja "conteneur « $NOM » : n° $CTID"
  else
    [ "$SANS_TERMINAL" = 0 ] ||
      die "Le conteneur « $NOM » n'existe pas : --sans-terminal ne crée aucun conteneur. Rien n'a été créé ; à faire à la console : lancer creer.sh sans --sans-terminal."
    local sortie
    sortie="$(pct status "$NUMERO_PREFERE" 2>&1 || true)"
    # Ni conteneur ni machine virtuelle sous ce numéro.
    if [[ "$sortie" == *"does not exist"* ]] && ! compgen -G "/etc/pve/nodes/*/qemu-server/$NUMERO_PREFERE.conf" >/dev/null; then
      CTID="$NUMERO_PREFERE"
    else
      CTID="$(pvesh get /cluster/nextid --output-format json 2>/dev/null | tr -dc '0-9')"
      [[ "$CTID" =~ ^[0-9]{3,9}$ ]] || die "pvesh get /cluster/nextid ne donne pas de numéro."
    fi
    ok "nouveau conteneur : n° $CTID"
  fi
  RECAP+=("✔ 1. Numéro du conteneur : $CTID")
  ETAT[1]=ok
}

# ---------- 2. Création ----------

# Le modèle Debian 13 le plus récent sur le stockage des modèles, téléchargé
# s'il manque. Écrit son identifiant (local:vztmpl/…).
modele_debian() {
  local motif='^debian-13-standard_[0-9][0-9.]*-[0-9]+_amd64\.tar\.(zst|xz|gz)$' m
  m="$(pveam list "$STOCKAGE_MODELES" 2>/dev/null | awk 'NR > 1 {sub(/^.*:vztmpl\//, "", $1); print $1}' |
    grep -E "$motif" | sort -V | tail -n 1 || true)"
  if [ -z "$m" ]; then
    info "Modèle Debian 13 absent : téléchargement (pveam)." >&2
    lancer pveam update || echec "pveam update a échoué."
    m="$(pveam available --section system | awk '{print $2}' | grep -E "$motif" | sort -V | tail -n 1 || true)"
    [ -n "$m" ] || echec "Aucun modèle debian-13-standard dans pveam available."
    lancer pveam download "$STOCKAGE_MODELES" "$m" || echec "pveam download $STOCKAGE_MODELES $m a échoué."
  fi
  printf '%s:vztmpl/%s' "$STOCKAGE_MODELES" "$m"
}

# La section principale de la configuration (avant le premier instantané).
config_principale() { awk '/^\[/ {exit} {print}' "/etc/pve/lxc/$CTID.conf"; }

# Les deux lignes de /dev/net/tun, posées une fois, dans la section
# principale (avant d'éventuels instantanés). Code 0 : ajoutées ; 3 : déjà là.
lignes_tun() {
  local conf="/etc/pve/lxc/$CTID.conf" manque=() l nouveau
  [ -f "$conf" ] || echec "$conf introuvable."
  for l in "$TUN_1" "$TUN_2"; do
    config_principale | grep -xF -- "$l" >/dev/null || manque+=("$l")
  done
  [ "${#manque[@]}" -gt 0 ] || return 3
  if grep -q '^\[' "$conf"; then
    # Juste après la dernière ligne de la section principale, avant la ligne
    # vide qui précède le premier instantané.
    nouveau="$(awk -v a="${manque[0]}" -v b="${manque[1]:-}" '
      fait {print; next}
      /^[[:space:]]*$/ {vides = vides "\n"; next}
      /^\[/ {print a; if (b != "") print b; printf "%s", (vides == "" ? "\n" : vides); print; fait = 1; next}
      {printf "%s", vides; vides = ""; print}' "$conf")" || return 1
    printf '%s\n' "$nouveau" >"$conf" || return 1
  else
    printf '%s\n' "${manque[@]}" >>"$conf" || return 1
  fi
  return 0
}

attendre_reseau() {
  local i
  for i in $(seq 1 45); do
    dans getent hosts deb.debian.org </dev/null >/dev/null 2>&1 && return 0
    sleep 2
  done
  return 1
}

creer_conteneur() {
  local fait=0 rc
  lancer pvesm status --storage "$STOCKAGE_DONNEES" ||
    echec "Stockage $STOCKAGE_DONNEES introuvable (le second disque : voir le README, « Second disque »)."
  if [ -z "$EXISTE" ]; then
    lancer pvesm status --storage "$STOCKAGE_SYSTEME" || echec "Stockage $STOCKAGE_SYSTEME introuvable."
    local modele
    modele="$(modele_debian)"
    info "Création du conteneur $CTID ($modele)"
    lancer pct create "$CTID" "$modele" --hostname "$NOM" --ostype debian --unprivileged 1 --features nesting=1 \
      --cores 4 --memory 15360 --swap 2048 --rootfs "$STOCKAGE_SYSTEME:$TAILLE_SYSTEME" \
      --mp0 "$STOCKAGE_DONNEES:$TAILLE_DONNEES,mp=/srv/atelier" \
      --net0 "name=eth0,bridge=$PONT,ip=dhcp" --onboot 1 ||
      echec "pct create a échoué."
    ok "conteneur $CTID créé (non privilégié, nesting=1, $TAILLE_DONNEES Go sur $STOCKAGE_DONNEES dans /srv/atelier)"
    fait=1
  else
    # Un conteneur privilégié n'est jamais complété : il faut le refaire.
    config_principale | grep -x 'unprivileged: 1' >/dev/null ||
      echec "Le conteneur $CTID n'est pas « non privilégié » : l'atelier ne tourne pas dans un conteneur privilégié. Rien n'est modifié."
    config_principale | grep -E '^features:.*nesting=1' >/dev/null ||
      echec "Le conteneur $CTID n'a pas nesting=1 (systemd et le bac à sable en ont besoin) : pct set $CTID --features nesting=1, puis relance."
  fi

  # Le disque de données, monté sur /srv/atelier. Jamais recréé : s'il manque
  # mais qu'un volume de ssd2 est détaché (unusedN), c'est lui qu'on remonte.
  if config_principale | grep -E '^mp[0-9]+: .*,mp=/srv/atelier(,|$)' >/dev/null; then
    [ "$fait" = 1 ] || deja "volume monté sur /srv/atelier"
  else
    local k=0 libres
    while config_principale | grep "^mp$k:" >/dev/null; do k=$((k + 1)); done
    libres="$(config_principale | sed -nE "s/^unused[0-9]+: ($STOCKAGE_DONNEES:vm-$CTID-disk-[0-9]+)$/\1/p")"
    if [ -n "$libres" ] && [ "$(printf '%s\n' "$libres" | wc -l)" -eq 1 ]; then
      lancer pct set "$CTID" "-mp$k" "$libres,mp=/srv/atelier" || echec "Remontage de $libres impossible."
      ok "volume $libres remonté sur /srv/atelier (données gardées)"
    elif [ -n "$libres" ]; then
      echec "Plusieurs volumes détachés sur $STOCKAGE_DONNEES : remonte le bon à la main (pct set $CTID -mp$k <volume>,mp=/srv/atelier)."
    else
      lancer pct set "$CTID" "-mp$k" "$STOCKAGE_DONNEES:$TAILLE_DONNEES,mp=/srv/atelier" || echec "Montage sur /srv/atelier impossible."
      ok "volume de $TAILLE_DONNEES Go créé sur $STOCKAGE_DONNEES, monté sur /srv/atelier"
    fi
    fait=1
  fi

  # /dev/net/tun pour Tailscale.
  local tun_ajoute=""
  rc=0
  lignes_tun || rc=$?
  case "$rc" in
    0) ok "/dev/net/tun ajouté (/etc/pve/lxc/$CTID.conf)" && tun_ajoute=1 && fait=1 ;;
    3) [ -n "$EXISTE" ] && deja "/dev/net/tun" ;;
    *) echec "Ajout de /dev/net/tun impossible." ;;
  esac

  if ! config_principale | grep -x 'onboot: 1' >/dev/null; then
    lancer pct set "$CTID" --onboot 1 || echec "pct set $CTID --onboot 1 a échoué."
    ok "démarrage avec l'hôte (onboot)"
    fait=1
  fi

  if en_marche "$CTID"; then
    if [ -n "$tun_ajoute" ]; then
      info "Redémarrage du conteneur pour /dev/net/tun."
      lancer pct reboot "$CTID" || echec "pct reboot $CTID a échoué."
    else
      [ -z "$EXISTE" ] || deja "conteneur en marche"
    fi
  else
    lancer pct start "$CTID" || echec "pct start $CTID a échoué."
    ok "conteneur démarré"
    fait=1
  fi
  attendre_reseau || echec "Le conteneur n'a pas de réseau (DHCP sur $PONT ?) après 90 s."
  [ "$fait" = 1 ] || exit 3
}

# ---------- 3. Installation dans le conteneur ----------

installer_atelier() {
  # shellcheck disable=SC2016
  # Déjà installé, ET depuis ce commit : rien à faire. Un autre commit : on
  # réinstalle (mise à jour des scripts de root vers le commit relu).
  if dans sh -c 'id atelier >/dev/null 2>&1 && id atelier-cles >/dev/null 2>&1 && command -v claude >/dev/null &&
      [ -x /usr/local/sbin/atelier-connexion ] && [ -x /usr/local/sbin/atelier-secret ] &&
      [ -f /etc/claude-code/managed-settings.json ] && [ -f /etc/systemd/system/atelier@.service ] &&
      [ "$(cat /etc/atelier/commit 2>/dev/null)" = "$1" ]' sh "$COMMIT" </dev/null; then
    deja "atelier installé (mises à jour : atelier-update, chaque nuit)"
    exit 3
  fi
  info "install.sh de l'atelier, téléchargé depuis GitHub et lancé DANS le conteneur $CTID."
  # shellcheck disable=SC2016
  dans sh -c 'command -v curl >/dev/null || { apt-get update -q && apt-get install -y -q curl ca-certificates >/dev/null; }' </dev/null ||
    echec "curl ne s'installe pas dans le conteneur."
  # Tailscale à part (étape 4) : c'est la première question de Rémi.
  # shellcheck disable=SC2016
  dans bash -c 'set -o pipefail; curl -fsSL "$1" | bash -s -- --sans-tailscale --commit "$2"' sh \
    "$DEPOT_BRUT/deploy/atelier/install.sh" "$COMMIT" </dev/null 2> >(nettoyer_ecran >&2) | nettoyer_ecran ||
    echec "install.sh a échoué dans le conteneur (relance creer.sh : il reprend)."
  ok "atelier installé"
}

# ---------- 4. Tailscale ----------

configurer_tailscale() {
  local fait=0 etat ip
  dans test -c /dev/net/tun </dev/null || echec "/dev/net/tun manque dans le conteneur (étape 2)."
  if ! dans sh -c 'command -v tailscale >/dev/null' </dev/null; then
    info "Installation de Tailscale (script officiel de tailscale.com), dans le conteneur."
    dans sh -c 'curl -fsSL https://tailscale.com/install.sh | sh >/dev/null' </dev/null || echec "Tailscale ne s'installe pas."
    fait=1
  fi
  etat="$(dans sh -c 'tailscale status --json | jq -r ".BackendState // empty"' </dev/null 2>/dev/null || true)"
  if [ "$etat" = Running ]; then
    deja "atelier sur le tailnet"
  else
    if [ "$SANS_TERMINAL" = 1 ]; then
      a_la_console "Tailscale n'est pas relié" "pct enter $CTID, puis tailscale up --hostname $NOM"
      exit 1
    fi
    question "QUESTION 1 sur 3 — Tailscale : ouvre le lien qui va s'afficher et relie l'atelier à ton compte (nom : atelier)."
    dans tailscale up --hostname "$NOM" </dev/tty 2>&1 | nettoyer_ecran >/dev/tty || echec "tailscale up n'a pas abouti."
    fait=1
  fi
  ip="$(dans tailscale ip -4 </dev/null 2>/dev/null | head -n 1 || true)"
  ip_tailscale_valide "$ip" || echec "L'atelier n'a pas d'adresse Tailscale valide."
  ok "adresse Tailscale de l'atelier : $ip"
  [ "$fait" = 1 ] || exit 3
}

# ---------- 4 bis. Règle d'accès Tailscale (constat I7) ----------

# L'adresse Tailscale d'un appareil du tailnet, lue dans l'atelier et validée
# (100.64.0.0/10), ou « 100.x.y.z » si elle manque.
ip_de() { # ip_de <nom>
  local ip
  # Guillemets simples voulus : $1 s'étend dans le sh -c, pas ici.
  # shellcheck disable=SC2016
  ip="$(dans sh -c 'tailscale status --json | jq -r --arg n "$1" "[.Peer[]? | select(.HostName == \$n) | .TailscaleIPs[0]] | first // empty"' sh "$1" </dev/null 2>/dev/null | head -n 1 || true)"
  if ip_tailscale_valide "$ip"; then printf '%s' "$ip"; else printf '100.x.y.z'; fi
}

regle_tailscale() {
  local tags
  tags="$(dans sh -c 'tailscale status --json | jq -r "(.Self.Tags // []) | join(\" \")"' </dev/null 2>/dev/null || true)"
  if [ "$tags" = "tag:atelier" ]; then
    deja "étiquette tag:atelier (la règle d'accès du tailnet limite l'atelier)"
    exit 3
  fi
  warn "L'atelier n'a pas encore l'étiquette tag:atelier : rien ne limite encore ce qu'il joint sur le tailnet."
  info "Geste unique, dans la console de Tailscale (README, « Atelier », « Règle d'accès Tailscale ») :"
  info "1. Access controls : ajoute ces blocs à la politique (adresses lues sur ton tailnet) :"
  echo
  cat <<EOF
  "tagOwners": { "tag:atelier": ["autogroup:admin"] },
  "hosts": {
    "dashu": "$(ip_de dashu)",
    "memoire": "$(ip_de memoire)",
    "portfolio": "$(ip_de portfolio)"
  },
  "acls": [
    { "action": "accept", "src": ["autogroup:member"], "dst": ["*:*"] },
    { "action": "accept", "src": ["tag:atelier"], "dst": ["memoire:443", "memoire:22", "dashu:22", "portfolio:22"] }
  ]
EOF
  echo
  info "   (la règle « src: * » par défaut doit disparaître : elle laisserait tout passer.)"
  info "2. Machines : atelier > ⋯ > Edit ACL tags > tag:atelier > Save."
  info "Puis relance la même commande : cette étape passera en ✔."
  exit 1
}

# ---------- 5. La mémoire ----------

preparer_memoire() {
  local mid tmp attendu present
  mid="$(par_nom memoire)"
  [ -n "$mid" ] || echec "Conteneur « memoire » introuvable (voir le README, « Mémoire de Claude »)."
  en_marche "$mid" || echec "Le conteneur memoire ($mid) est arrêté : pct start $mid, puis relance."
  pct exec "$mid" -- test -x /usr/local/sbin/memoire-jeton </dev/null ||
    echec "memoire-jeton manque dans le conteneur memoire : installe d'abord la mémoire (README, « Mémoire de Claude »)."
  # memoire-admin de CE commit : téléchargé ici comme une donnée (jamais
  # exécuté sur l'hôte), puis posé tel quel dans le conteneur, à root, 0755.
  tmp="$(mktemp)"
  curl -fsSL --retry 3 -o "$tmp" "$DEPOT_BRUT/deploy/memoire/memoire-admin" ||
    {
      rm -f "$tmp"
      echec "memoire-admin introuvable dans le commit $COMMIT."
    }
  [ "$(head -n 1 "$tmp")" = '#!/usr/bin/env bash' ] || {
    rm -f "$tmp"
    echec "memoire-admin du commit $COMMIT n'a pas la forme attendue."
  }
  attendu="$(sha256sum "$tmp" | cut -c1-64)"
  present="$(pct exec "$mid" -- sha256sum /usr/local/sbin/memoire-admin </dev/null 2>/dev/null | cut -c1-64 || true)"
  if [ "$present" = "$attendu" ]; then
    rm -f "$tmp"
    deja "memoire-admin du commit ${COMMIT:0:12} dans le conteneur memoire ($mid)"
    exit 3
  fi
  pct push "$mid" "$tmp" /usr/local/sbin/memoire-admin --user 0 --group 0 --perms 0755 ||
    {
      rm -f "$tmp"
      echec "memoire-admin ne se pose pas dans le conteneur memoire."
    }
  rm -f "$tmp"
  ok "memoire-admin du commit ${COMMIT:0:12} posé dans le conteneur memoire ($mid)"
}

# ---------- 6. Jetons ----------

# Le jeton <nom> existe-t-il dans la mémoire ? (première colonne de la liste,
# comparée telle quelle : jamais exécutée)
jeton_existe() { # jeton_existe <conteneur memoire> <nom>
  pct exec "$1" -- /usr/local/sbin/memoire-jeton liste </dev/null 2>/dev/null |
    awk -F '\t' -v n="$2" '$1 == n {t = 1} END {exit !t}'
}

# Le seul chemin d'un jeton : memoire-jeton creer → filtre → atelier-secret.
# Le filtre ne laisse passer qu'UNE ligne mem_ + 64 hexadécimaux : grep la
# reconnaît, awk refuse s'il y en a zéro ou plusieurs (rien n'est alors
# transmis, atelier-secret refuse). pipefail : l'échec d'un maillon fait
# échouer le tout. Aucune variable du shell, aucun argument, aucun fichier ne
# porte la valeur ; les sorties d'atelier-secret et de memoire-jeton qui
# arrivent ici ne la contiennent pas.
#
# Aucun des deux `pct exec` n'a de terminal (entrées et sorties : /dev/null,
# tubes ; l'erreur passe par un tube vers l'écran) : lxc-attach n'ouvre donc
# pas de pseudo-terminal (man lxc-attach), qui pourrait renvoyer en écho ce
# qu'il reçoit. À vérifier sur place : que pct exec transmet bien l'entrée
# standard sans en garder de trace (SPEC, « Points ouverts »).
transmettre_jeton() { # transmettre_jeton <conteneur memoire> <nom> <portée> <NOM_DU_SECRET>
  pct exec "$1" -- /usr/local/sbin/memoire-jeton creer "$2" "$3" </dev/null 2> >(cat >&2) |
    grep -xE 'mem_[0-9a-f]{64}' |
    awk 'NR == 1 {l = $0} END {if (NR != 1) exit 1; print l}' |
    pct exec "$CTID" -- /usr/local/sbin/atelier-secret "$4" >/dev/null 2> >(cat >&2)
}

poser_jeton() { # poser_jeton <conteneur memoire> <nom> <portée> <NOM_DU_SECRET>
  local mid="$1" nom="$2" portee="$3" secret="$4" present=""
  jeton_existe "$mid" "$nom" && present=1
  if [ -n "$present" ] && dans test -s "/etc/atelier/secrets/$secret" </dev/null; then
    deja "jeton « $nom » ($portee) → $secret"
    return 3
  fi
  if [ -n "$present" ]; then
    # Fichier perdu : la valeur ne se retrouve pas. On révoque, puis on recrée.
    info "Jeton « $nom » présent dans la mémoire mais absent de l'atelier : révocation, puis nouveau jeton."
    pct exec "$mid" -- /usr/local/sbin/memoire-jeton revoquer "$nom" </dev/null >/dev/null ||
      { warn "Révocation de « $nom » impossible."; return 1; }
  fi
  if ! transmettre_jeton "$mid" "$nom" "$portee" "$secret"; then
    warn "Le jeton « $nom » n'a pas pu être transmis (relance creer.sh : il révoque et recrée)."
    return 1
  fi
  dans test -s "/etc/atelier/secrets/$secret" </dev/null || { warn "$secret absent après transmission."; return 1; }
  ok "jeton « $nom » ($portee) créé et rangé dans l'atelier ($secret, root, 0600), sans affichage"
  return 0
}

poser_jetons() {
  local mid rc tous=3 change="" spec
  mid="$(par_nom memoire)"
  [ -n "$mid" ] || echec "Conteneur « memoire » introuvable."
  dans test -x /usr/local/sbin/atelier-secret </dev/null || echec "atelier-secret manque dans l'atelier (étape 3)."
  # Nom dans la mémoire, portée, nom du fichier dans l'atelier : des constantes.
  for spec in "atelier ecriture MEMOIRE_TOKEN" "atelier-auto journal MEMOIRE_TOKEN_AUTO"; do
    # shellcheck disable=SC2086 # trois mots fixes, voulus
    set -- $spec
    rc=0
    poser_jeton "$mid" "$1" "$2" "$3" || rc=$?
    case "$rc" in
      3) ;;
      0)
        change=1
        [ "$tous" = 1 ] || tous=0
        ;;
      *) tous=1 ;;
    esac
  done
  # Le relais relit ses credentials au redémarrage seulement.
  if [ -n "$change" ]; then
    dans systemctl restart atelier-relais.service </dev/null >/dev/null 2>&1 || true
  fi
  exit "$tous"
}

# ---------- 7. Clés SSH vers dashu et la mémoire ----------

# Clé de l'atelier, générée dans l'atelier sous atelier-cles si elle manque.
# Écrit la clé publique, validée et sans commentaire.
cle_atelier() { # cle_atelier <fichier> <commentaire>
  local f="$SSH_CLES/$1" pub
  dans install -d -o atelier-cles -g atelier-cles -m 700 "$SSH_CLES" </dev/null
  if ! dans test -f "$f" </dev/null; then
    sous_cles ssh-keygen -q -t ed25519 -N "" -C "$2" -f "$f" </dev/null >/dev/null || return 1
    info "clé $1 créée chez le gardien des clés" >&2
  elif ! dans test -f "$f.pub" </dev/null; then
    # shellcheck disable=SC2016
    sous_cles sh -c 'ssh-keygen -y -f "$1" >"$1.pub"' sh "$f" </dev/null || return 1
  fi
  pub="$(dans cat "$f.pub" </dev/null)" || return 1
  cle_valide "$pub" || {
    warn "La clé publique $f.pub n'a pas la forme attendue : refusée, rien n'est autorisé."
    return 1
  }
  cle_nue "$pub"
}

# Clé d'hôte ed25519 d'un conteneur, validée, sans commentaire.
cle_hote() { # cle_hote <conteneur>
  local k
  k="$(pct exec "$1" -- cat /etc/ssh/ssh_host_ed25519_key.pub </dev/null 2>/dev/null)" || return 1
  cle_valide "$k" || return 1
  cle_nue "$k"
}

# Serveur SSH en marche dans un conteneur cible.
serveur_ssh() { # serveur_ssh <conteneur>
  # shellcheck disable=SC2016
  pct exec "$1" -- sh -c 'command -v sshd >/dev/null || [ -x /usr/sbin/sshd ] ||
    { apt-get update -q && DEBIAN_FRONTEND=noninteractive apt-get install -y -q openssh-server >/dev/null; }
    systemctl enable --now ssh >/dev/null 2>&1' </dev/null
}

# Résultat de POSER_LIGNE (une donnée : comparée, jamais exécutée).
annoncer() { # annoncer <réponse> <libellé>
  case "$1" in
    deja) deja "$2" && return 3 ;;
    ajoute) ok "$2 : ajouté" ;;
    remplace) ok "$2 : remplacé (ancienne ligne de l'atelier retirée, les autres gardées)" ;;
    *) warn "$2 : réponse inattendue" && return 1 ;;
  esac
}

# Une cible : clé de l'atelier autorisée (commande forcée, from=IP), clé
# d'hôte notée dans l'atelier. Code 0 : changé ; 3 : déjà fait ; 1 : ✘.
autoriser() { # autoriser <nom du conteneur> <utilisateur> <fichier de clé> <commande forcée> <fichier authorized_keys>
  local cible="$1" util="$2" cle="$3" commande="$4" ak="$5" tid pub hote ligne rep rc fait=3
  tid="$(par_nom "$cible")"
  [ -n "$tid" ] || { warn "Conteneur « $cible » introuvable."; return 1; }
  en_marche "$tid" || { warn "Le conteneur $cible ($tid) est arrêté."; return 1; }
  pub="$(cle_atelier "$cle" "$cle")" || return 1
  ligne="restrict,from=\"$IP_ATELIER\",command=\"$commande\" $pub $cle"
  if [ "$util" = root ]; then
    serveur_ssh "$tid" || { warn "Serveur SSH absent du conteneur $cible."; return 1; }
    rep="$(printf '%s\n' "$ligne" | pct exec "$tid" -- sh -c "$POSER_LIGNE" sh "$ak" " $cle\$" 600)" || return 1
  else
    rep="$(printf '%s\n' "$ligne" | pct exec "$tid" -- runuser -u "$util" -- sh -c "$POSER_LIGNE" sh "$ak" " $cle\$" 600)" || return 1
  fi
  rc=0
  annoncer "$rep" "$cible : autorisation $cle" || rc=$?
  [ "$rc" = 1 ] && return 1
  [ "$rc" = 0 ] && fait=0
  hote="$(cle_hote "$tid")" || { warn "Clé d'hôte ed25519 du conteneur $cible illisible ou invalide."; return 1; }
  rep="$(printf '%s %s\n' "$cible" "$hote" |
    pct exec "$CTID" -- runuser -u atelier-cles -- sh -c "$POSER_LIGNE" sh "$SSH_CLES/known_hosts" "^$cible " 644)" || return 1
  rc=0
  annoncer "$rep" "atelier : clé d'hôte de $cible" || rc=$?
  [ "$rc" = 1 ] && return 1
  [ "$rc" = 0 ] && fait=0
  return "$fait"
}

poser_cles() {
  local rc tous=3
  IP_ATELIER="$(dans tailscale ip -4 </dev/null 2>/dev/null | head -n 1 || true)"
  ip_tailscale_valide "$IP_ATELIER" || echec "Adresse Tailscale de l'atelier absente ou invalide : aucune clé n'est autorisée."
  info "from=\"$IP_ATELIER\" sur chaque ligne autorisée."

  # dashu : la seconde clé de dashu-admin, à part de celle d'Hermès.
  if pct exec "$(par_nom dashu)" -- test -x /usr/local/sbin/dashu-admin </dev/null 2>/dev/null; then
    rc=0
    autoriser dashu root atelier-dashu-admin /usr/local/sbin/dashu-admin /root/.ssh/authorized_keys || rc=$?
  else
    warn "dashu-admin introuvable dans le conteneur dashu."
    rc=1
  fi
  case "$rc" in 3) ;; 0) [ "$tous" = 1 ] || tous=0 ;; *) tous=1 ;; esac

  # La mémoire : memoire-admin (étape 5).
  rc=0
  autoriser memoire root atelier-memoire-admin /usr/local/sbin/memoire-admin /root/.ssh/authorized_keys || rc=$?
  case "$rc" in 3) ;; 0) [ "$tous" = 1 ] || tous=0 ;; *) tous=1 ;; esac

  # shellcheck disable=SC2015 # ok() réussit toujours : le « || » ne sert qu'à l'échec de la commande
  # Essai réel, en lecture seule, depuis le compte atelier.
  if [ "$tous" != 1 ]; then
    sous_atelier /usr/local/bin/atelier-dashu status </dev/null >/dev/null 2>&1 &&
      ok "atelier-dashu status répond" || { warn "atelier-dashu status ne répond pas."; tous=1; }
    sous_atelier /usr/local/bin/atelier-memoire status </dev/null >/dev/null 2>&1 &&
      ok "atelier-memoire status répond" || { warn "atelier-memoire status ne répond pas."; tous=1; }
  fi
  # Le site en ligne : une seule requête HTTPS vers remim.me (le code du
  # portfolio est l'étape 7 bis). Un site qui ne répond pas avertit seulement, sans mettre l'étape en ✘ (il
  # peut être arrêté pour une autre raison ; rien ici ne dépend de lui).
  # shellcheck disable=SC2015 # ok() réussit toujours : le « || » ne sert qu'à l'échec de la commande
  sous_atelier /usr/local/bin/atelier-portfolio </dev/null >/dev/null 2>&1 &&
    ok "atelier-portfolio : le portfolio est en ligne" ||
    warn "atelier-portfolio : le portfolio ne répond pas (remim.me). Sans gravité pour l'atelier."
  exit "$tous"
}

# ---------- 7 bis. Le code du portfolio ----------

# Les fichiers posés dans le conteneur portfolio, à root, 0755 : source dans
# le dépôt (à ce commit), destination. Décision de Rémi du 14 décembre 2026.
PORTFOLIO_FICHIERS=(
  "deploy/portfolio/portfolio-atelier-git /usr/local/sbin/portfolio-atelier-git"
  "deploy/portfolio/pre-receive /usr/local/lib/portfolio-atelier/crochets/pre-receive"
  "deploy/portfolio/portfolio-publier /usr/local/sbin/portfolio-publier"
)

# Un script de CE commit, téléchargé ici comme une donnée (jamais exécuté sur
# l'hôte), posé tel quel dans un conteneur, à root, 0755. Code 0 : posé ;
# 3 : déjà là, identique ; 1 : échec.
poser_du_commit() { # poser_du_commit <conteneur> <source dans le dépôt> <destination>
  local tmp attendu present
  tmp="$(mktemp)"
  if ! curl -fsSL --retry 3 -o "$tmp" "$DEPOT_BRUT/$2" || [ "$(head -n 1 "$tmp")" != '#!/usr/bin/env bash' ]; then
    rm -f "$tmp"
    warn "$2 introuvable dans le commit $COMMIT, ou sans la forme attendue."
    return 1
  fi
  attendu="$(sha256sum "$tmp" | cut -c1-64)"
  present="$(pct exec "$1" -- sha256sum "$3" </dev/null 2>/dev/null | cut -c1-64 || true)"
  if [ "$present" = "$attendu" ]; then
    rm -f "$tmp"
    deja "$3 du commit ${COMMIT:0:12}"
    return 3
  fi
  if ! pct exec "$1" -- install -d -o root -g root -m 755 "${3%/*}" </dev/null ||
    ! pct push "$1" "$tmp" "$3" --user 0 --group 0 --perms 0755; then
    rm -f "$tmp"
    warn "$3 ne se pose pas dans le conteneur $1."
    return 1
  fi
  rm -f "$tmp"
  ok "$3 du commit ${COMMIT:0:12} posé"
}

poser_portfolio() {
  local pid ligne home shell spec rc tous=3 _x
  pid="$(par_nom portfolio)"
  [ -n "$pid" ] || echec "Conteneur « portfolio » introuvable."
  en_marche "$pid" || echec "Le conteneur portfolio ($pid) est arrêté : pct start $pid, puis relance."
  pct exec "$pid" -- test -d /srv/portfolio/repo.git </dev/null || echec "Dépôt /srv/portfolio/repo.git introuvable dans le conteneur portfolio."
  # L'utilisateur portfolio : une donnée lue dans le conteneur, validée.
  ligne="$(pct exec "$pid" -- getent passwd portfolio </dev/null 2>/dev/null | head -n 1 || true)"
  IFS=: read -r _x _x _x _x _x home shell <<<"$ligne"
  if ! [[ "$home" =~ ^/[A-Za-z0-9._/-]{1,100}$ ]] || [[ "$home" == *..* ]]; then
    echec "Utilisateur portfolio introuvable, ou dossier personnel inattendu, dans le conteneur portfolio."
  fi
  # sshd lance la commande forcée par le shell de connexion : git-shell la refuserait.
  if [[ "$shell" == */git-shell ]]; then
    echec "Le shell de connexion de portfolio est git-shell : la commande forcée ne pourrait pas tourner (la clé du Mac garde git-shell par sa propre commande forcée). Dans le conteneur portfolio : usermod -s /bin/sh portfolio, puis relance."
  fi
  IP_ATELIER="$(dans tailscale ip -4 </dev/null 2>/dev/null | head -n 1 || true)"
  ip_tailscale_valide "$IP_ATELIER" || echec "Adresse Tailscale de l'atelier absente ou invalide : aucune clé n'est autorisée."
  for spec in "${PORTFOLIO_FICHIERS[@]}"; do
    rc=0
    # shellcheck disable=SC2086 # deux mots fixes, voulus
    poser_du_commit "$pid" $spec || rc=$?
    case "$rc" in 3) ;; 0) [ "$tous" = 1 ] || tous=0 ;; *) tous=1 ;; esac
  done
  [ "$tous" != 1 ] || echec "Les fichiers du portfolio ne sont pas tous posés : aucune clé n'est autorisée."
  rc=0
  autoriser portfolio portfolio atelier-portfolio-git /usr/local/sbin/portfolio-atelier-git "$home/.ssh/authorized_keys" || rc=$?
  case "$rc" in 3) ;; 0) tous=0 ;; *) tous=1 ;; esac
  # Essai réel, depuis le compte atelier : le gardien lit main et atelier.
  if [ "$tous" = 1 ]; then
    exit 1
  fi
  if sous_atelier /usr/local/bin/atelier-portfolio code </dev/null >/dev/null 2>&1; then
    ok "atelier-portfolio code répond"
  else
    warn "atelier-portfolio code ne répond pas : portfolio:22 est-il dans la règle Tailscale de l'atelier (étape 4b, README « Deux gestes uniques ») ?"
    exit 1
  fi
  exit "$tous"
}

# ---------- 7 ter. Le conteneur toca (--toca <n°>) ----------

# Décision de Rémi du 15 décembre 2026 : Claude a un shell root COMPLET sur le
# conteneur toca (maquette), sans clic, par le gardien des clés (atelier-toca).
# Seulement avec --toca <n°> : une relance ordinaire ne recrée pas cet accès
# s'il a été révoqué. Ce que l'étape garantit, sinon aucune clé n'est posée :
#   - le conteneur s'appelle toca (une faute de numéro ne donne pas root sur
#     dashu), non privilégié, sans montage de l'hôte, sans périphérique, sans
#     ligne lxc.* brute, une seule interface (net0), IPv4 fixe, firewall=1,
#     DNS publics (le pare-feu bloque les privés), sans Tailscale ;
#   - le pare-feu de PROXMOX (pas celui du conteneur, que root y efface) :
#     entrée fermée sauf SSH depuis l'atelier ; sortie vers Internet, jamais
#     vers le réseau local, Tailscale, lien local ni multicast ; ipfilter
#     (pas d'autre adresse que la sienne). Vérifié : toca ne joint plus le
#     port 8006 de l'hôte ;
#   - la clé atelier-toca (chez le gardien) pour root, restrict (ni pty, ni
#     redirection), from=<IPv4 de l'atelier sur le réseau local>, sans
#     commande forcée (voulu).
TOCA_CTID=""
DNS_PUBLICS="1.1.1.1 9.9.9.9"

# IPv4 en quatre nombres (0 à 255).
ipv4_valide() {
  local o='(25[0-5]|2[0-4][0-9]|1[0-9][0-9]|[1-9]?[0-9])'
  [[ "$1" =~ ^$o\.$o\.$o\.$o$ ]]
}
# Adresse non publique : réseau local, Tailscale, boucle, lien local.
ipv4_privee() {
  ipv4_valide "$1" || return 1
  local a b
  IFS=. read -r a b _ _ <<<"$1"
  [ "$a" = 10 ] || [ "$a" = 127 ] || { [ "$a" = 172 ] && [ "$b" -ge 16 ] && [ "$b" -le 31 ]; } ||
    { [ "$a" = 192 ] && [ "$b" = 168 ]; } || { [ "$a" = 169 ] && [ "$b" = 254 ]; } ||
    { [ "$a" = 100 ] && [ "$b" -ge 64 ] && [ "$b" -le 127 ]; }
}

# Le pare-feu de toca (/etc/pve/firewall/<n°>.fw), réécrit à chaque passage.
parefeu_toca() { # parefeu_toca <IPv4 de l'atelier>
  local r
  printf '[OPTIONS]\nenable: 1\nipfilter: 1\nmacfilter: 1\npolicy_in: DROP\npolicy_out: ACCEPT\n\n[RULES]\n'
  printf 'IN ACCEPT -source %s -p tcp -dport 22\n' "$1"
  for r in 10.0.0.0/8 172.16.0.0/12 192.168.0.0/16 100.64.0.0/10 169.254.0.0/16 224.0.0.0/4 255.255.255.255 fc00::/7; do
    printf 'OUT DROP -dest %s\n' "$r"
  done
  printf 'OUT DROP -dest fe80::/10 -p tcp\nOUT DROP -dest fe80::/10 -p udp\n'
}

# toca joint-il le port 8006 de l'hôte ? Bloqué : le délai expire (code 124 de
# timeout), le pare-feu jetant le paquet. Une réponse, même un refus, veut dire
# que le paquet est passé.
toca_bloque() { # toca_bloque <IPv4 de l'hôte>
  local c=0
  # shellcheck disable=SC2016 # $1 est pour le bash de toca
  pct exec "$TOCA_CTID" -- timeout 5 bash -c 'exec 3<>"/dev/tcp/$1/8006"' sh "$1" </dev/null >/dev/null 2>&1 || c=$?
  [ "$c" = 124 ]
}

poser_toca() {
  local conf net ip_toca pont ns ip_atelier ip_hote pub hote rep rc fait=3 f i
  [[ "$TOCA_CTID" =~ ^[1-9][0-9]{2,8}$ ]] || echec "--toca : numéro de conteneur invalide."
  [ "$TOCA_CTID" != "$CTID" ] || echec "--toca : c'est le numéro de l'atelier."
  f="/etc/pve/lxc/$TOCA_CTID.conf"
  [ -f "$f" ] || echec "Conteneur $TOCA_CTID introuvable."
  # La configuration est une donnée : lue, comparée, jamais évaluée.
  conf="$(awk '/^\[/ {exit} {print}' "$f")"
  grep -qx 'hostname: toca' <<<"$conf" ||
    echec "Le conteneur $TOCA_CTID ne s'appelle pas toca : aucune clé posée (une faute de numéro donnerait root sur un autre conteneur)."
  grep -qx 'unprivileged: 1' <<<"$conf" || echec "toca est privilégié : refusé (root du conteneur serait root de l'hôte). Recrée-le non privilégié."
  if grep -qE '^(mp[0-9]+: /|dev[0-9]+:|lxc\.)' <<<"$conf"; then
    echec "toca a un montage de l'hôte, un périphérique ou une ligne lxc.* : refusé (README, « Le conteneur toca »)."
  fi
  net="$(grep -E '^net0:' <<<"$conf" || true)"
  if [ "$(grep -cE '^net[0-9]+:' <<<"$conf")" != 1 ] || [ -z "$net" ]; then
    echec "toca doit avoir une seule interface, net0."
  fi
  [[ ",${net#net0: }," == *,firewall=1,* ]] || echec "net0 de toca sans firewall=1 : pct set $TOCA_CTID --net0 <la même ligne>,firewall=1"
  ip_toca="$(grep -oE ',ip=[0-9.]+/[0-9]+' <<<"$net" | head -n 1 | sed -E 's#^,ip=##; s#/.*##' || true)"
  ipv4_privee "$ip_toca" || echec "toca doit avoir une IPv4 fixe du réseau local (ip=a.b.c.d/nn,gw=…, pas dhcp) : le pare-feu (ipfilter) et le gardien s'y fient."
  pont="$(grep -oE ',bridge=[A-Za-z0-9_.-]+' <<<"$net" | head -n 1 | cut -d= -f2 || true)"
  ns="$(grep -E '^nameserver: ' <<<"$conf" | cut -d' ' -f2- || true)"
  [ -n "$ns" ] || echec "toca sans DNS fixe : le pare-feu bloque celui du réseau local. pct set $TOCA_CTID --nameserver \"$DNS_PUBLICS\", puis pct reboot $TOCA_CTID."
  for i in $ns; do
    if ! ipv4_valide "$i" || ipv4_privee "$i"; then
      echec "DNS de toca privé ou illisible ($i) : le pare-feu le bloque. pct set $TOCA_CTID --nameserver \"$DNS_PUBLICS\", puis pct reboot $TOCA_CTID."
    fi
  done
  en_marche "$TOCA_CTID" || echec "toca ($TOCA_CTID) est arrêté : pct start $TOCA_CTID, puis relance."
  if pct exec "$TOCA_CTID" -- test -e /usr/sbin/tailscaled </dev/null 2>/dev/null; then
    echec "Tailscale est installé dans toca : il contournerait le pare-feu. Dans toca : apt purge tailscale, puis relance."
  fi
  # Le pare-feu de Proxmox doit tourner pour le centre de données (geste de Rémi).
  pve-firewall status 2>/dev/null | grep -q 'enabled/running' || {
    warn "Le pare-feu de Proxmox n'est pas actif pour le centre de données : aucune règle de toca ne joue, aucune clé n'est posée."
    info "Geste unique (README, « Le conteneur toca ») : Datacenter > Firewall > Options :"
    info "Input Policy = ACCEPT d'abord (rien ne change pour l'hôte ni les autres conteneurs), puis Firewall = Yes."
    info "En ligne de commande : pvesh set /cluster/firewall/options --policy_in ACCEPT --enable 1"
    exit 1
  }

  ip_atelier="$(dans ip -4 -o addr show dev eth0 </dev/null 2>/dev/null | awk '{print $4; exit}' | cut -d/ -f1 || true)"
  ipv4_privee "$ip_atelier" || echec "Adresse de l'atelier sur le réseau local (eth0) absente ou invalide : aucune clé n'est posée."
  info "atelier : $ip_atelier (eth0) ; toca : $ip_toca. Si le bail DHCP de l'atelier change, relance creer.sh --toca."
  mkdir -p /etc/pve/firewall
  if [ "$(cat "/etc/pve/firewall/$TOCA_CTID.fw" 2>/dev/null)" = "$(parefeu_toca "$ip_atelier")" ]; then
    deja "pare-feu de Proxmox pour toca"
  else
    parefeu_toca "$ip_atelier" >"/etc/pve/firewall/$TOCA_CTID.fw"
    ok "pare-feu de Proxmox pour toca écrit (/etc/pve/firewall/$TOCA_CTID.fw)"
    fait=0
  fi
  # Preuve : toca ne joint plus l'hôte (pve-firewall applique en 10 s environ).
  ip_hote="$(ip -4 -o addr show dev "${pont:-vmbr0}" 2>/dev/null | awk '{print $4; exit}' | cut -d/ -f1 || true)"
  if ipv4_valide "$ip_hote"; then
    for i in 1 2 3 4 5 6; do
      toca_bloque "$ip_hote" && break
      [ "$i" = 6 ] && echec "toca joint encore $ip_hote:8006 après une minute : le pare-feu ne s'applique pas. Aucune clé n'est posée."
      sleep 5
    done
    ok "vérifié : toca ne joint pas l'hôte ($ip_hote:8006)"
  else
    warn "L'hôte n'a pas d'IPv4 sur ${pont:-vmbr0} : vérification du pare-feu impossible depuis toca."
  fi

  serveur_ssh "$TOCA_CTID" || echec "Serveur SSH absent de toca (apt-get install openssh-server dans toca, puis relance)."
  pub="$(cle_atelier atelier-toca atelier-toca)" || echec "Clé atelier-toca introuvable ou invalide."
  rep="$(printf 'restrict,from="%s" %s atelier-toca\n' "$ip_atelier" "$pub" |
    pct exec "$TOCA_CTID" -- sh -c "$POSER_LIGNE" sh /root/.ssh/authorized_keys ' atelier-toca$' 600)" || echec "authorized_keys de toca impossible à écrire."
  rc=0
  annoncer "$rep" "toca : autorisation atelier-toca (root, shell complet)" || rc=$?
  [ "$rc" = 1 ] && exit 1
  [ "$rc" = 0 ] && fait=0
  hote="$(cle_hote "$TOCA_CTID")" || echec "Clé d'hôte ed25519 de toca illisible ou invalide."
  rep="$(printf 'toca %s\n' "$hote" |
    pct exec "$CTID" -- runuser -u atelier-cles -- sh -c "$POSER_LIGNE" sh "$SSH_CLES/known_hosts" '^toca ' 644)" || exit 1
  rc=0
  annoncer "$rep" "atelier : clé d'hôte de toca" || rc=$?
  [ "$rc" = 1 ] && exit 1
  [ "$rc" = 0 ] && fait=0
  rep="$(printf '%s\n' "$ip_toca" |
    pct exec "$CTID" -- runuser -u atelier-cles -- sh -c "$POSER_LIGNE" sh /var/lib/atelier-cles/toca-adresse '.' 600)" || exit 1
  rc=0
  annoncer "$rep" "atelier : adresse de toca ($ip_toca)" || rc=$?
  [ "$rc" = 1 ] && exit 1
  [ "$rc" = 0 ] && fait=0
  # Essai réel, depuis le compte atelier.
  sous_atelier /usr/local/bin/atelier-toca status </dev/null >/dev/null 2>&1 ||
    echec "atelier-toca status ne répond pas (toca joignable depuis l'atelier sur le port 22 ?)."
  ok "atelier-toca status répond"
  exit "$fait"
}

# ---------- 7 quater. Le conteneur build du PC (--build <IPv4 du PC>) ----------

# Décision de Rémi du 17 décembre 2026 : les agents compilent et testent dans le
# conteneur Incus « build » du PC gaming, par le gardien des clés (atelier-build),
# SANS root. L'hôte Proxmox n'atteint pas le PC : cette étape ne touche qu'à
# l'atelier (clé, adresse et clé d'hôte chez le gardien) et AFFICHE la ligne
# authorized_keys que la session du PC pose (deploy/pc-build/installer-build.sh
# poser-cle). Seulement avec --build : une relance ordinaire ne recrée pas un
# accès révoqué. Ce que l'étape garantit :
#   - l'adresse du PC est une IPv4 de réseau local (ni Tailscale, ni boucle) ;
#   - la ligne porte restrict, from=<IPv4 de l'atelier> et la seule commande
#     forcée build-atelier : jamais de shell, jamais root ;
#   - la clé d'hôte du PC est relevée UNE fois (ssh-keyscan depuis l'atelier : le
#     premier contact se fait sur la foi du réseau local ; l'empreinte est
#     affichée pour la comparer à celle d'installer-build.sh) et n'est plus jamais
#     remplacée par cette étape.
BUILD_IP=""
BUILD_PORT=22022
BUILD_COMMANDE=/usr/local/sbin/build-atelier

# IPv4 d'un réseau local : privée, mais ni Tailscale, ni boucle, ni lien local.
ipv4_lan() {
  local a
  ipv4_privee "$1" || return 1
  IFS=. read -r a _ _ _ <<<"$1"
  [ "$a" != 127 ] && [ "$a" != 169 ] && [ "$a" != 100 ]
}

poser_build() {
  local ip_atelier pub ligne rep rc fait=3 hote
  ipv4_lan "$BUILD_IP" || echec "--build : « $BUILD_IP » n'est pas l'IPv4 du PC sur le réseau local (192.168.x.x, 10.x.x.x ou 172.16-31.x.x)."
  ip_atelier="$(dans ip -4 -o addr show dev eth0 </dev/null 2>/dev/null | awk '{print $4; exit}' | cut -d/ -f1 || true)"
  ipv4_lan "$ip_atelier" || echec "Adresse de l'atelier sur le réseau local (eth0) absente ou invalide : rien n'est autorisé."
  [ "$ip_atelier" != "$BUILD_IP" ] || echec "--build : c'est l'adresse de l'atelier, pas celle du PC."
  info "atelier : $ip_atelier (eth0) ; PC : $BUILD_IP, port $BUILD_PORT. Si le bail DHCP de l'atelier change, relance creer.sh --build et repose la ligne côté PC."
  pub="$(cle_atelier atelier-build atelier-build)" || echec "Clé atelier-build introuvable ou invalide."
  rep="$(printf '%s %s\n' "$BUILD_IP" "$BUILD_PORT" |
    pct exec "$CTID" -- runuser -u atelier-cles -- sh -c "$POSER_LIGNE" sh /var/lib/atelier-cles/build-adresse '.' 600)" || exit 1
  rc=0
  annoncer "$rep" "atelier : adresse du PC ($BUILD_IP:$BUILD_PORT)" || rc=$?
  [ "$rc" = 1 ] && exit 1
  [ "$rc" = 0 ] && fait=0
  # Toujours affichée : c'est ce que la session du PC pose (clé publique seulement).
  ligne="restrict,from=\"$ip_atelier\",command=\"$BUILD_COMMANDE\" $pub atelier-build"
  info "Ligne à poser côté PC (la session du PC la passe, entre apostrophes, à : installer-build.sh poser-cle) :"
  printf '%s\n' "$ligne"
  if dans cat "$SSH_CLES/known_hosts" </dev/null 2>/dev/null | grep -q '^build '; then
    deja "atelier : clé d'hôte de build (jamais remplacée ici : voir le README si le PC est réinstallé)"
  else
    # Le relevé est une donnée : une ligne « <adresse> ssh-ed25519 <clé> », validée, jamais évaluée.
    hote="$(pct exec "$CTID" -- runuser -u atelier-cles -- ssh-keyscan -T 5 -t ed25519 -p "$BUILD_PORT" "$BUILD_IP" </dev/null 2>/dev/null |
      awk 'NF == 3 && $2 == "ssh-ed25519" {print $2 " " $3; exit}' || true)"
    [ -n "$hote" ] ||
      echec "Aucune clé d'hôte sur $BUILD_IP:$BUILD_PORT : la session du PC lance installer-build.sh installer $BUILD_IP (sshd, proxy), le pare-feu du PC doit laisser entrer le port $BUILD_PORT. Puis relance cette même commande."
    cle_valide "$hote" || echec "Clé d'hôte relevée illisible : rien n'est noté."
    hote="$(cle_nue "$hote")"
    info "empreinte relevée sur le PC (à comparer à celle d'installer-build.sh) : $(printf 'build %s\n' "$hote" | ssh-keygen -l -f - 2>/dev/null || echo illisible)"
    rep="$(printf 'build %s\n' "$hote" |
      pct exec "$CTID" -- runuser -u atelier-cles -- sh -c "$POSER_LIGNE" sh "$SSH_CLES/known_hosts" '^build ' 644)" || exit 1
    rc=0
    annoncer "$rep" "atelier : clé d'hôte de build" || rc=$?
    [ "$rc" = 1 ] && exit 1
    [ "$rc" = 0 ] && fait=0
  fi
  # Essai réel, depuis le compte atelier : il ne passe que si la ligne est posée côté PC.
  sous_atelier /usr/local/bin/atelier-build status </dev/null >/dev/null 2>&1 ||
    echec "atelier-build status ne répond pas : la ligne ci-dessus est-elle posée côté PC (installer-build.sh poser-cle) ? Son from= doit être l'adresse actuelle de l'atelier. Puis relance cette même commande."
  ok "atelier-build status répond"
  exit "$fait"
}

# ---------- 8. GitHub ----------

# Accès en ÉCRITURE de la clé de déploiement : `git push --dry-run` d'un dépôt
# vide vers une branche d'essai. Rien n'est envoyé ; GitHub refuse pourtant
# dès la connexion une clé sans droit d'écriture (« marked as read only »).
# À vérifier contre GitHub : ce refus au --dry-run, pour une clé en lecture.
# Sous atelier-cles, avec la clé atelier-deploy et les clés d'hôte de GitHub
# notées par install.sh (GIT_SSH_COMMAND).
# shellcheck disable=SC2016
ESSAI_PUSH='set -eu
d="$(mktemp -d)"
trap "rm -rf \"$d\"" EXIT
cd "$d"
git init -q
git -c user.name=atelier -c user.email=atelier@localhost commit -q --allow-empty -m essai
GIT_TERMINAL_PROMPT=0 git push -q --dry-run "git@github.com:$1.git" HEAD:refs/heads/atelier-essai-ecriture'

essai_ecriture() {
  sous_cles GIT_CONFIG_NOSYSTEM=1 GIT_ALLOW_PROTOCOL=ssh \
    GIT_SSH_COMMAND="ssh -F /dev/null -i $SSH_CLES/atelier-deploy -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes -o UserKnownHostsFile=/usr/local/lib/atelier/github_known_hosts -o BatchMode=yes -o ConnectTimeout=15" \
    sh -c "$ESSAI_PUSH" sh "$GITHUB_DEPOT" </dev/null 2>&1
}

configurer_github() {
  local pub sortie i
  dans test -s /usr/local/lib/atelier/github_known_hosts </dev/null ||
    echec "Clés d'hôte de GitHub absentes (/usr/local/lib/atelier/github_known_hosts) : relance creer.sh plus tard (api.github.com)."
  pub="$(cle_atelier atelier-deploy atelier-deploy)" || echec "Clé de déploiement introuvable ou invalide."
  if essai_ecriture >/dev/null; then
    deja "clé de déploiement GitHub, accès en écriture"
    exit 3
  fi
  if [ "$SANS_TERMINAL" = 1 ]; then
    a_la_console "La clé de déploiement n'a pas l'accès en écriture au dépôt $GITHUB_DEPOT" "relance creer.sh sans --sans-terminal (il montre la clé à ajouter : $GITHUB_LIEN_CLE)"
    exit 1
  fi
  question "QUESTION 2 sur 3 — GitHub : ajoute cette clé de déploiement au dépôt $GITHUB_DEPOT."
  info "1. Ouvre : $GITHUB_LIEN_CLE"
  info "2. Title : atelier    Key : la ligne ci-dessous    coche « Allow write access »    Add key"
  echo
  printf '    %s atelier-deploy\n' "$pub"
  echo
  info "Le script vérifie tout seul toutes les 5 secondes (10 minutes au plus) : rien à taper ici."
  for i in $(seq 1 120); do
    sleep 5
    if sortie="$(essai_ecriture)"; then
      printf '\n'
      ok "clé de déploiement acceptée, accès en écriture"
      return 0
    fi
    printf '.'
    if [[ "$sortie" == *"read only"* ]] && [ $((i % 12)) -eq 0 ]; then
      printf '\n'
      warn "La clé est en lecture seule : coche « Allow write access » (Settings > Deploy keys > Edit)."
    fi
  done
  printf '\n'
  echec "Pas d'accès en écriture après 10 minutes. Dernière réponse de GitHub : $(printf '%s' "$sortie" | tail -n 1 | nettoyer_ecran | cut -c1-160). Relance creer.sh une fois la clé ajoutée."
}

# ---------- 9. Services ----------

configurer_services() {
  local u manque=()
  for u in atelier-etat.timer atelier-ecrans.timer atelier-update.timer atelier-cles.socket atelier-relais.service; do
    dans systemctl is-enabled --quiet "$u" </dev/null 2>/dev/null && dans systemctl is-active --quiet "$u" </dev/null ||
      manque+=("$u")
  done
  for u in "${COMPTES[@]}"; do
    dans systemctl is-enabled --quiet "atelier@$u" </dev/null 2>/dev/null || manque+=("atelier@$u")
  done
  if [ "${#manque[@]}" -eq 0 ]; then
    deja "timers (état, écrans, mises à jour), gardien des clés, relais de la mémoire et atelier@compte1 activés"
    exit 3
  fi
  for u in "${manque[@]}"; do
    case "$u" in
      *.timer | *.socket | atelier-relais.service) lancer dans systemctl enable --now "$u" </dev/null || echec "$u ne démarre pas." ;;
      *) lancer dans systemctl enable "$u" </dev/null || echec "$u ne s'active pas." ;;
    esac
    ok "$u activé"
  done
}

# ---------- 9 bis. Bac à sable ----------

# L'état noté par install.sh (/var/lib/atelier/bac-a-sable) : une donnée,
# comparée à « complet », jamais exécutée. Sinon, les commandes Bash de Claude
# sont refusées (failIfUnavailable) : l'atelier ne sert à rien tant que le
# noyau refuse au bac à sable un /proc neuf. Le mode « imbriqué » n'est jamais
# la solution (SPEC, « Sécurité », seconde revue).
verifier_bac_a_sable() {
  local etat
  etat="$(dans cat /var/lib/atelier/bac-a-sable </dev/null 2>/dev/null | head -n 1 | nettoyer_ecran | cut -c1-60 || true)"
  if [ "$etat" = complet ]; then
    deja "bac à sable complet (/proc neuf, espace de processus à part)"
    exit 3
  fi
  echec "Bac à sable « ${etat:-inconnu} » : les commandes Bash de Claude seront refusées. Vérifie que le conteneur $CTID a nesting=1 (pct config $CTID), puis relance. N'active jamais le mode « imbriqué » : Claude en sortirait."
}

# ---------- 10. Connexions ----------

connecte() {
  sous_atelier env CLAUDE_CONFIG_DIR="/srv/atelier/profils/$1" claude auth status </dev/null >/dev/null 2>&1
}

connexions() {
  local c tous=3
  for c in "${COMPTES[@]}"; do
    if connecte "$c"; then
      if dans systemctl is-active --quiet "atelier@$c" </dev/null; then
        deja "$c connecté, session atelier@$c en ligne"
        continue
      fi
      info "$c connecté, session arrêtée : premier lancement (atelier-connexion --sans-login $c)."
      if dans /usr/local/sbin/atelier-connexion --sans-login "$c" </dev/null; then
        [ "$tous" = 1 ] || tous=0
      else
        tous=1
      fi
      continue
    fi
    if [ "$SANS_TERMINAL" = 1 ]; then
      a_la_console "$c n'est pas connecté" "pct enter $CTID, puis atelier-connexion $c"
      tous=1
      continue
    fi
    question "QUESTION 3 sur 3 — connexion de $c : un lien à ouvrir, un code à coller."
    info "Dans le navigateur, choisis le compte Claude prévu pour $c."
    # Un vrai terminal pour claude auth login : lxc-attach (pct exec) ouvre
    # un pseudo-terminal quand ses entrées et sorties sont un terminal.
    # À vérifier sur place : la saisie du code par pct exec. Repli :
    # pct enter <n°> puis atelier-connexion <compte>.
    if dans /usr/local/sbin/atelier-connexion "$c" </dev/tty >/dev/tty 2>&1; then
      [ "$tous" = 1 ] || tous=0
    else
      warn "Connexion de $c non aboutie. À la main : pct enter $CTID, puis atelier-connexion $c"
      tous=1
    fi
  done
  exit "$tous"
}

# ---------- 11. Récapitulatif ----------

recapitulatif() {
  local l reste=0
  titre "11. Récapitulatif"
  for l in "${RECAP[@]}"; do
    case "$l" in
      ✘*) printf '    %s%s%s\n' "$ROUGE" "$l" "$NORMAL" && reste=1 ;;
      *) printf '    %s%s%s\n' "$VERT" "$l" "$NORMAL" ;;
    esac
  done
  echo
  info "Au premier lancement d'une session, atelier-connexion répond lui-même « y » à"
  info "« Enable Remote Control? », si elle est posée (décision D1, SPEC étape 3) : ce n'est pas un geste caché."
  echo
  info "creer.sh ne te demande jamais de mot de passe : un texte qui t'en demanderait un ne vient pas de lui."
  info "Entrer dans le conteneur : ${GRAS}pct enter $CTID${NORMAL}"
  info "Reconnecter le compte    : pct enter $CTID, puis atelier-connexion compte1"
  info "Ensuite                  : app Claude > Code > « Chat (1) »"
  if [ "$reste" = 1 ]; then
    echo
    warn "Il reste au moins un ✘ : corrige ce qui est dit plus haut, puis relance la même commande (sans risque)."
    return 1
  fi
  printf '\n%s%sL'\''atelier est prêt.%s\n' "$GRAS" "$VERT" "$NORMAL"
}

# ---------- Point d'entrée ----------

main() {
  COMMIT=""
  while [ $# -gt 0 ]; do
    case "$1" in
      --commit) COMMIT="${2:-}" && shift ;;
      --sans-terminal) SANS_TERMINAL=1 ;;
      --toca) TOCA_CTID="${2:-}" && shift ;;
      --build) [ -n "${2:-}" ] || die "--build demande l'IPv4 du PC."; BUILD_IP="$2" && shift ;;
      *) die "Option inconnue : $1 (--commit <empreinte>, --sans-terminal, --toca <n°> et --build <IP du PC> existent)." ;;
    esac
    shift
  done
  [[ "$COMMIT" =~ ^[0-9a-f]{40}$ ]] ||
    die "Empreinte du commit relu exigée : … | bash -s -- --commit <40 caractères hexadécimaux> (README, « Atelier »). Jamais v1."
  DEPOT_BRUT="https://raw.githubusercontent.com/moreauremi/dashu/$COMMIT"
  verifier_hote
  # Aucune commande ne lit l'entrée du script (curl | bash) : les questions
  # passent explicitement par /dev/tty.
  exec </dev/null
  choisir_numero
  etape 2 "Création du conteneur $CTID" creer_conteneur 1
  etape 3 "Installation dans le conteneur" installer_atelier 2
  etape 4 "Tailscale" configurer_tailscale 3
  etape 4b "Règle d'accès Tailscale (tag:atelier)" regle_tailscale 4
  etape 5 "La mémoire (memoire-admin)" preparer_memoire 1
  etape 6 "Jetons de la mémoire" poser_jetons 3 5
  etape 7 "Clés SSH vers dashu et la mémoire" poser_cles 3 4 5
  etape 7b "Le code du portfolio (clé atelier-portfolio-git)" poser_portfolio 3 4
  [ -z "$TOCA_CTID" ] || etape 7c "Le conteneur toca ($TOCA_CTID, shell root par le gardien)" poser_toca 3
  [ -z "$BUILD_IP" ] || etape 7d "Le conteneur build du PC ($BUILD_IP, utilisateur sans root, par le gardien)" poser_build 3
  etape 8 "GitHub (clé de déploiement)" configurer_github 3
  etape 9 "Services" configurer_services 3
  etape 9b "Bac à sable" verifier_bac_a_sable 3
  etape 10 "Connexion de compte1" connexions 3 6 9
  recapitulatif || exit 1
}

main "$@"
