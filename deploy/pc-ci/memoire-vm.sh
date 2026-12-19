#!/usr/bin/env bash
# La mémoire des machines de CI du PC (README, « La CI sur le PC », « Ressources »). Chaque
# machine a 5 Gio de RAM (le PC en a 16, deux machines tournent en même temps) : un `cargo
# test` à froid y a déjà été tué. Deux gestes, appelés par les jobs du PC seulement :
#   memoire-vm.sh preparer : un fichier d'échange de 4 Gio dans la machine, et le plafond des
#     compilations (CARGO_BUILD_JOBS) et des tests (RUST_TEST_THREADS) pour les étapes
#     suivantes (GITHUB_ENV). Tout passe par le job : aucune mise à jour du pilote requise.
#   memoire-vm.sh etat : l'état de la mémoire (free, swap, disque, dmesg), pour comprendre
#     un échec ; ne fait jamais échouer le job.
# Un fichier d'échange qui ne se crée pas n'arrête pas le job : avertissement, et la CI continue
# sans (comme sans le cache Rust).
# Variables pour les tests : SWAP (le fichier), SWAP_GIO, DISQUE_MIN_GIO.
set -euo pipefail
SWAP="${SWAP:-/swapfile-ci}"
SWAP_GIO="${SWAP_GIO:-4}"
# Ce qu'il doit rester de libre après le fichier d'échange (le dépôt, target/ et les images Docker).
DISQUE_MIN_GIO="${DISQUE_MIN_GIO:-20}"

avertit() { echo "::warning title=Mémoire de la machine::$1 : la CI continue sans fichier d'échange."; }

preparer() {
  # Caisses compilées en même temps et tests en parallèle : moins que les 5 cœurs, pour le pic de mémoire.
  if [ -n "${GITHUB_ENV:-}" ]; then
    printf 'CARGO_BUILD_JOBS=2\nRUST_TEST_THREADS=3\n' >>"$GITHUB_ENV"
  fi
  if [ -n "$(swapon --noheadings --show=NAME 2>/dev/null || true)" ]; then
    echo "::notice title=Mémoire de la machine::un échange est déjà actif : rien à créer."
    return 0
  fi
  local libre
  libre="$(df --output=avail -BG "$(dirname "$SWAP")" 2>/dev/null | tail -n 1 | tr -dc '0-9' || true)"
  if [ -z "$libre" ] || [ "$libre" -lt $((SWAP_GIO + DISQUE_MIN_GIO)) ]; then
    avertit "disque trop juste (${libre:-?} Gio libres, $((SWAP_GIO + DISQUE_MIN_GIO)) Gio demandés)"
    return 0
  fi
  # Un fichier ordinaire en root, lisible de lui seul : swapon le refuse sinon. fallocate ne
  # marche pas partout (btrfs, certains systèmes de fichiers) : dd en repli.
  if sudo rm -f "$SWAP" && { sudo fallocate -l "${SWAP_GIO}G" "$SWAP" 2>/dev/null || sudo dd if=/dev/zero of="$SWAP" bs=1M count=$((SWAP_GIO * 1024)) status=none; } &&
    sudo chmod 600 "$SWAP" && sudo mkswap "$SWAP" >/dev/null && sudo swapon "$SWAP"; then
    echo "Échange de ${SWAP_GIO} Gio actif sur $SWAP."
  else
    sudo rm -f "$SWAP" 2>/dev/null || true
    avertit "le fichier d'échange ne s'est pas créé"
  fi
}

etat() {
  echo "--- free -m"; free -m || true
  echo "--- swapon"; swapon --show || true
  echo "--- df"; df -h / || true
  echo "--- dmesg (oom, killed)"; { sudo dmesg 2>&1 | grep -i -E 'oom|killed' | tail -n 20; } || true
  return 0
}

case "${1:-}" in
  preparer) preparer ;;
  etat) etat ;;
  *) echo "usage : memoire-vm.sh preparer|etat" >&2; exit 2 ;;
esac
