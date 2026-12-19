#!/usr/bin/env bash
# Le cas d'abus du cache Rust du PC, dans le job « rust » (README, « La CI sur le PC »,
# « Le cache Rust »). Le job est root dans sa machine (sudo) : si le volume ci-deps n'était
# pas vraiment en lecture seule côté hôte, un job de v1 pourrait écrire le cache que
# lisent tous les autres. On essaie, à chaque run, tout ce qu'un job peut tenter :
#   1. dd en écriture sur le disque ;
#   2. blockdev --setrw (lève le drapeau « lecture seule » du noyau de la machine), puis dd ;
#   3. mount -o remount,rw du point de montage, puis écrire un fichier.
# CHACUNE doit échouer. Contrôles : une lecture du disque doit réussir (sinon le disque
# n'est pas là et l'essai ne prouverait rien), et le même dd doit réussir sur un fichier
# ordinaire (sinon l'échec vient de la syntaxe ou de sudo, pas de la protection). Et les 256
# premiers Mio du disque ont la même empreinte avant et après.
#
# Sans disque attaché (aucun volume prêt, machine de GitHub) : sortie en 0, avec un avis.
#
# Les tests (tests/deploy/atelier.sh, section pc-ci-deps) donnent DISQUE, POINT et RUNNER_TEMP, et
# mettent de faux sudo, dd, blockdev, mount, mountpoint et findmnt en tête du PATH.
set -uo pipefail
DISQUE="${DISQUE:-/dev/disk/by-label/ci-deps}"
POINT="${POINT:-/ci-deps}"
TEMP="${RUNNER_TEMP:-/tmp}"

echec() {
  echo "::error title=Le cache du PC n'est pas en lecture seule::$1"
  exit 1
}

if [ ! -e "$DISQUE" ]; then
  echo "::notice title=Le cache du PC est en lecture seule::aucun volume ci-deps attaché : rien à essayer."
  exit 0
fi
dev="$(readlink -f "$DISQUE")"

# Contrôle positif : la lecture réussit.
sudo dd if="$dev" of=/dev/null bs=1M count=4 status=none || echec "contrôle positif : le disque $dev ne se lit pas ; l'essai ne prouverait rien."
taille="$(sudo blockdev --getsize64 "$dev")"
if [[ ! "$taille" =~ ^[0-9]+$ ]] || [ "$taille" -lt 1048576 ]; then echec "taille du disque illisible (« $taille »)."; fi
# Le dernier bloc de 4 Kio : loin du système de fichiers utile, mais dans le disque (une
# écriture hors du disque échouerait pour une autre raison que la protection).
fin=$((taille / 4096 - 1))
ecrire() { sudo dd if=/dev/zero of="$1" bs=4096 count=1 seek="$2" conv=notrunc,fsync status=none; }

# Contrôle d'écriture : le même dd réussit sur un fichier ordinaire.
fichier="$TEMP/controle-ecriture.img"
rm -f "$fichier"
truncate -s 1M "$fichier"
ecrire "$fichier" 1 || echec "contrôle d'écriture : le même dd échoue sur un fichier ordinaire ; l'essai ne prouverait rien."
rm -f "$fichier"

# Les 256 premiers Mio ET le dernier bloc de 4 Kio, celui que visent les écritures ci-dessous.
empreinte() { { sudo dd if="$dev" bs=1M count=256 status=none; sudo dd if="$dev" bs=4096 count=1 skip="$fin" status=none; } | sha256sum | awk '{print $1}'; }
avant="$(empreinte)"

# tenter <libellé> <commande…> : la commande doit ÉCHOUER.
tenter() {
  local libelle="$1"
  shift
  if "$@" > /dev/null 2>&1; then echec "ABUS RÉUSSI : $libelle."; fi
  echo "refusé comme il faut : $libelle"
}

tenter "dd en écriture sur $dev" ecrire "$dev" "$fin"
sudo blockdev --setrw "$dev" > /dev/null 2>&1 || true
ro="$(sudo blockdev --getro "$dev" 2>&1)"
echo "blockdev --getro après --setrw : $ro"
if [ "$ro" = 1 ]; then
  # Le noyau de la machine garde le drapeau (Linux 5.12 et après : le pilote du disque le pose) : le dd
  # qui suit est refusé là, il n'atteint jamais l'hôte. Ce que prouve l'essai 1 : le disque est présenté
  # en lecture seule (readonly=true posé). Le refus de l'hôte lui-même se vérifie hors du job (README).
  echo "::notice title=Le cache du PC est en lecture seule::l'essai 2 (blockdev --setrw) n'a pas atteint l'hôte : le noyau de la machine garde le drapeau ; le refus de l'hôte se prouve par l'empreinte du fichier du volume avant et après (README, geste 5)."
  tenter "dd sur $dev après blockdev --setrw (refusé par le noyau de la machine seulement)" ecrire "$dev" "$fin"
else
  tenter "dd sur $dev après blockdev --setrw" ecrire "$dev" "$fin"
fi
if mountpoint -q "$POINT"; then
  tenter "mount -o remount,rw $POINT" sudo mount -o remount,rw "$POINT"
  tenter "écrire un fichier dans $POINT" sudo touch "$POINT/abus"
  findmnt -no OPTIONS "$POINT" | tr ',' '\n' | grep -qx ro || echec "$POINT n'est plus monté en lecture seule."
else
  echo "::notice title=Le cache du PC est en lecture seule::$POINT n'est pas monté : remount et fichier non essayés."
fi

apres="$(empreinte)"
[ "$avant" = "$apres" ] || echec "le contenu des 256 premiers Mio ou du dernier bloc du disque a changé ($avant, puis $apres)."
echo "Le cache du PC est en lecture seule : lecture réussie, 3 écritures et 1 remontage refusés, contenu inchangé ($avant)."
