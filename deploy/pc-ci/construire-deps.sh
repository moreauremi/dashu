#!/usr/bin/env bash
# Le cache Rust du PC, construit dans la machine d'écriture de « ci-deps »
# (deploy/pc-ci/ci-deps, README « La CI sur le PC », « Le cache Rust »). Tourne en
# root dans une machine neuve, sans jeton ni secret, avec l'ACL ci-sortie. Le seul
# disque en écriture est le volume neuf `ci-deps-<date>`, vide, que ce script formate.
#
# Il ne lit du dépôt que Cargo.toml et Cargo.lock (téléchargés à l'empreinte du sommet
# de v1) : pas de build.rs, pas de .cargo/, pas de code du dépôt. Les crates sont
# compilées sur un squelette vide (src/lib.rs, src/main.rs, tests/demo.rs). Un
# Cargo.lock qui tire autre chose que crates.io, ou un Cargo.toml qui lance un script de
# build, qui vise un chemin, un dépôt git ou un autre registre, est refusé : le cache ne
# fait tourner que le code que chaque job de la CI fait déjà tourner (crates de
# Cargo.lock, scripts de build compris).
#
#   construire-deps.sh              construit, copie dans le volume, démonte (0 : prêt)
#   construire-deps.sh verifier <Cargo.toml> <Cargo.lock>
#                                   les seuls contrôles (sans root ni disque), pour les tests
set -euo pipefail
export LC_ALL=C DEBIAN_FRONTEND=noninteractive
umask 022

DEPOT=moreauremi/dashu
BRANCHE=v1
UTIL=runner
# Le même chemin et le même HOME que ceux des jobs (le dossier de travail du runner de
# ci-base) : cargo range des chemins absolus dans ses empreintes.
TRAVAIL=/home/$UTIL/actions-runner/_work/dashu/dashu
MONTAGE=/mnt/ci-deps
META=/root/meta
SOURCE_OK='source = "registry+https://github.com/rust-lang/crates.io-index"'

erreur() {
  echo "construire-deps : $1" >&2
  exit 1
}
dit() { printf '  %s\n' "$*"; }

# verifier <Cargo.toml> <Cargo.lock>
verifier() {
  local toml="$1" lock="$2" s l
  { [ -f "$toml" ] && [ ! -L "$toml" ] && [ -f "$lock" ] && [ ! -L "$lock" ]; } ||
    erreur "Cargo.toml et Cargo.lock doivent être des fichiers ordinaires."
  s="$(grep -E '^source = ' "$lock" | sort -u || true)"
  [ "$s" = "$SOURCE_OK" ] || erreur "Cargo.lock : une source autre que crates.io (ou aucune) : $(printf '%s' "$s" | head -c 300 | tr '\n' ' ')"
  # En TOML, une clé entre guillemets vaut la clé nue ("build" = build) et « package.build = » vaut « build = » dans [package] :
  # le motif les refuse aussi, ainsi que toute ligne ou clé de tableau qui COMMENCE par un guillemet.
  l="$(grep -nE '^[[:space:]]*(build|links|cargo-features)[[:space:]]*=|^[[:space:]]*\[+[[:space:]]*(patch|replace|workspace)|(^|[ ,{.])(git|path|registry|index)[[:space:]]*=|^[[:space:]]*["'"'"']|[{,][[:space:]]*["'"'"'][^"'"'"']*["'"'"'][[:space:]]*=|\.[[:space:]]*["'"'"']?(build|links|cargo-features)["'"'"']?[[:space:]]*=' "$toml" || true)"
  [ -z "$l" ] || erreur "Cargo.toml : script de build, chemin, git, autre registre ou patch refusés : $(printf '%s' "$l" | head -c 300 | tr '\n' ' ')"
}

# cibles_ok <metadata.json> <dossier> : ce que cargo voit (cargo metadata --no-deps) ne comporte
# aucun script de build et aucune cible hors du squelette (lib, bin, tests/demo.rs). Défense en
# profondeur du motif de verifier : si un Cargo.toml en trompait la lecture, cargo, lui, dirait vrai.
cibles_ok() {
  local json="$1" dir="$2" mal
  mal="$(jq -r --arg d "$dir" '[.packages[].targets[]
      | select((.kind | index("custom-build")) or (.src_path as $p | [$d + "/src/lib.rs", $d + "/src/main.rs", $d + "/tests/demo.rs"] | index($p) | not))
      | "\(.name) (\(.kind | join(","))) \(.src_path)"] | join("; ")' "$json")" || erreur "cargo metadata illisible."
  [ -z "$mal" ] || erreur "cargo metadata : cible refusée (script de build ou hors du squelette) : ${mal:0:300}"
}

# Le seul disque sans table de partitions ni système de fichiers : le volume (le disque
# racine de l'image a des partitions). Exactement un, sinon rien n'est formaté.
disque() {
  local d n=0 trouve=""
  while read -r d; do
    [ -z "$(lsblk -nro NAME "$d" | sed 1d)" ] || continue
    [ -z "$(blkid -p -o value -s TYPE "$d" 2>/dev/null || true)" ] || continue
    trouve="$d"
    n=$((n + 1))
  done < <(lsblk -dnpo NAME,TYPE | awk '$2 == "disk" {print $1}')
  [ "$n" = 1 ] || erreur "$n disque(s) vierge(s) au lieu d'un seul : $(lsblk -dnpo NAME,TYPE,SIZE | tr '\n' ';')"
  printf '%s' "$trouve"
}

# Une commande comme l'utilisateur du runner, environnement vidé.
en_runner() {
  runuser -u "$UTIL" -- env -i HOME="/home/$UTIL" PATH="/home/$UTIL/.cargo/bin:/usr/local/bin:/usr/bin:/bin" LC_ALL=C \
    SQLX_OFFLINE=true CARGO_PROFILE_DEV_DEBUG=line-tables-only CARGO_INCREMENTAL=0 CARGO_TERM_COLOR=never CARGO_BUILD_JOBS=3 "$@"
}

# La toolchain, puis ce que cargo voit du squelette (cibles_ok), avant tout build.
preparer() {
  local json
  # shellcheck disable=SC2016 # pour le shell de l'utilisateur
  en_runner bash -c 'set -euo pipefail
      if ! command -v rustup >/dev/null; then
        curl -fsSL --proto "=https" --tlsv1.2 https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain 1.100.1 -c rustfmt -c clippy --no-modify-path
      fi' || erreur "rustup ne s'installe pas."
  json="$(mktemp)"
  en_runner cargo metadata --no-deps --offline --format-version 1 --manifest-path "$TRAVAIL/Cargo.toml" >"$json" ||
    erreur "cargo metadata a échoué sur le squelette."
  cibles_ok "$json" "$TRAVAIL"
  rm -f "$json"
}

# Les commandes du job « rust » de ci.yml, sur le squelette, comme l'utilisateur du runner. Puis
# tout ce qui vient de la caisse dashu s'en va : le vrai code la refait. Par cargo, qui connaît
# le rangement de target/ (il a changé avec Rust 1.100, et le cache échouait chaque nuit).
compiler() {
  # shellcheck disable=SC2016 # pour le shell de l'utilisateur
  en_runner bash -c 'set -euo pipefail
      cd "$1"
      cargo fetch --locked
      cargo clippy --all-targets --no-default-features --locked -- -D warnings
      cargo test --locked --no-run
      cargo clippy --all-targets --all-features --locked -- -D warnings
      cargo test --locked --features demo --no-run
      cargo clean --locked -p dashu' sh "$TRAVAIL"
}

construire() {
  local dev sha lock rustc
  [ "$(id -u)" = 0 ] || erreur "à lancer en root, dans la machine d'écriture."
  dev="$(disque)"
  mkfs.ext4 -q -L ci-deps -m 0 "$dev"
  install -d -m 755 "$MONTAGE"
  mount -o noatime "$dev" "$MONTAGE"
  dit "volume $dev formaté (ext4, ci-deps) et monté"

  # Cargo.toml et Cargo.lock du sommet de v1 : l'empreinte vient de GitHub, les deux
  # fichiers de l'adresse brute à cette empreinte, rien d'autre du dépôt.
  sha="$(git ls-remote "https://github.com/$DEPOT.git" "refs/heads/$BRANCHE" </dev/null | awk '{print $1; exit}')"
  [[ "$sha" =~ ^[0-9a-f]{40}$ ]] || erreur "le sommet de $BRANCHE est illisible (« $sha »)."
  install -d -m 755 -o "$UTIL" -g "$UTIL" "/home/$UTIL/actions-runner" "/home/$UTIL/actions-runner/_work" \
    "/home/$UTIL/actions-runner/_work/dashu" "$TRAVAIL" "$TRAVAIL/src" "$TRAVAIL/tests"
  for f in Cargo.toml Cargo.lock; do
    curl -fsSL --proto '=https' --tlsv1.2 --max-filesize 2000000 -o "$TRAVAIL/$f" "https://raw.githubusercontent.com/$DEPOT/$sha/$f" ||
      erreur "$f de $sha illisible."
  done
  verifier "$TRAVAIL/Cargo.toml" "$TRAVAIL/Cargo.lock"
  : >"$TRAVAIL/src/lib.rs"
  echo 'fn main() {}' >"$TRAVAIL/src/main.rs"
  : >"$TRAVAIL/tests/demo.rs"
  chown -R "$UTIL:$UTIL" "$TRAVAIL"
  dit "squelette posé pour $sha (Cargo.toml et Cargo.lock vérifiés)"

  preparer
  compiler || erreur "la compilation du squelette a échoué : aucun cache."

  [ -z "$(find "$TRAVAIL/target" -regextype posix-extended -regex '.*/(lib)?dashu(-[0-9a-f]{16})?(\..*)?' -print -quit)" ] ||
    erreur "le squelette est encore dans target/ après cargo clean."
  cp -a "/home/$UTIL/.cargo/registry" "$MONTAGE/registry"
  cp -a "$TRAVAIL/target" "$MONTAGE/target"
  rustc="$(runuser -u "$UTIL" -- env -i HOME="/home/$UTIL" PATH="/home/$UTIL/.cargo/bin:/usr/bin:/bin" rustc -vV)"
  printf '%s\n' "$rustc" >"$MONTAGE/rustc-vV"
  printf '%s\n' "$sha" >"$MONTAGE/COMMIT"
  lock="$(sha256sum "$TRAVAIL/Cargo.lock" | awk '{print $1}')"
  printf 'commit=%s\nlock=%s\nrustc=%s\n' "$sha" "$lock" "$(sed -n 's/^rustc //p' <<<"$rustc")" >"$META"
  dit "taille du cache : $(du -sh "$MONTAGE" | awk '{print $1}')"
  sync
  umount "$MONTAGE"
  fsck.ext4 -fn "$dev" >/dev/null || erreur "le système de fichiers du volume n'est pas sain après la copie."
  dit "volume démonté et vérifié"
}

case "$#:${1:-}" in
  0:) construire ;;
  3:verifier) verifier "$2" "$3" ;;
  3:cibles) cibles_ok "$2" "$3" ;;
  *) erreur "usage : construire-deps.sh | verifier <Cargo.toml> <Cargo.lock> | cibles <metadata.json> <dossier>" ;;
esac
