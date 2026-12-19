#!/usr/bin/env bash
# Le cache Rust du PC, côté job « rust » (ci.yml ; README, « La CI sur le PC », « Le cache
# Rust »). Le pilote a attaché à la machine, en lecture seule, le dernier volume ci-deps
# prêt (système de fichiers ext4, étiquette « ci-deps ») : ce script le monte en lecture
# seule (ro,noload,noexec), vérifie que rustc est le même que celui de l'écrivain, puis
# COPIE registry et target (cp -a : les dates sont gardées, cargo s'en sert pour juger si un
# artefact est à jour). Il ne lance pas cargo et ne modifie jamais le volume.
#
# Il sort toujours en 0 : pas de volume, volume illisible, autre rustc ou copie en échec,
# c'est une compilation à froid (un avertissement le dit), jamais un job rouge. Le disque
# reste monté : l'étape suivante (verifier-lecture-seule.sh) essaie de le réécrire.
#
# Les tests (tests/deploy/atelier.sh, section pc-ci-deps) donnent DISQUE, POINT et HOME, et
# mettent de faux sudo, mount et rustc en tête du PATH.
set -euo pipefail
DISQUE="${DISQUE:-/dev/disk/by-label/ci-deps}"
POINT="${POINT:-/ci-deps}"

# Machines de 5 Gio : au plus 3 caisses compilées en même temps par les étapes cargo qui suivent.
[ -z "${GITHUB_ENV:-}" ] || echo "CARGO_BUILD_JOBS=3" >>"$GITHUB_ENV"

avertit() { echo "::warning title=Cache Rust du PC::$1 : compilation à froid."; }

if [ ! -e "$DISQUE" ]; then
  echo "::notice title=Cache Rust du PC::aucun volume ci-deps attaché (première nuit, écriture ratée, ou machine de GitHub) : compilation à froid."
  exit 0
fi
sudo install -d -m 755 "$POINT"
sudo mount -o ro,noload,nodev,nosuid,noexec "$DISQUE" "$POINT" || {
  avertit "le volume ne se monte pas"
  exit 0
}
if [ ! -f "$POINT/rustc-vV" ] || [ "$(rustc -vV)" != "$(cat "$POINT/rustc-vV")" ]; then
  avertit "rustc diffère de celui du volume ($(sed -n 's/^release: //p' "$POINT/rustc-vV" 2>/dev/null | head -n 1) à la construction, $(rustc -V) ici)"
  exit 0
fi
debut="$(date +%s)"
if mkdir -p "$HOME/.cargo" && cp -a "$POINT/registry" "$HOME/.cargo/" && cp -a "$POINT/target" ./; then
  echo "Cache Rust du PC copié en $(($(date +%s) - debut)) s ($(du -sh target | awk '{print $1}')), construit sur le commit $(head -c 40 "$POINT/COMMIT" 2>/dev/null)."
else
  rm -rf "$HOME/.cargo/registry" ./target
  avertit "la copie a échoué"
fi
