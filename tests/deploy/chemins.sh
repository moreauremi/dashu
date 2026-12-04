#!/usr/bin/env bash
# Test des commandes du serveur (deploy/lxc), lancé par la CI (et à la
# main) : qu'aucune ne dépende du PATH de celui qui la lance. Le shell de
# `pct enter` n'a pas toujours /usr/local/bin ni /usr/local/sbin, et runuser
# remet son propre PATH : « dashu: not found » (dashu-quota, 4 décembre
# 2026). Trois règles :
#   1. chaque script bash de deploy/lxc pose un PATH complet au début ;
#   2. une commande lancée par `runuser -u dashu` appelle le binaire par son
#      chemin complet, /usr/local/bin/dashu (scripts et README) ;
#   3. chaque commande de deploy/lxc est installée par dashu-update et par
#      install.sh, qui prennent tous les fichiers dashu-* exécutables et sans
#      extension : la commande doit l'être (sinon elle n'existe pas sur le
#      serveur), et un fichier qui n'est pas une commande doit avoir une
#      extension.
set -euo pipefail

cd "$(dirname "$0")/../.."
fail() { echo "ÉCHEC : $*" >&2; exit 1; }

# 1. PATH complet dans les premières lignes de code de chaque script bash.
commandes=()
for f in deploy/lxc/*; do
  head -1 "$f" | grep -q '^#!.*bash' || continue
  [ "$f" = deploy/lxc/install.sh ] || commandes+=("$(basename "$f")")
  grep -m1 -n '^export PATH=' "$f" | grep -q '/usr/local/sbin:/usr/local/bin:' ||
    fail "$f ne pose pas de PATH complet (export PATH=\"/usr/local/sbin:/usr/local/bin:…\")"
  # Le PATH doit précéder la première commande : entre « set -euo pipefail »
  # et lui, seulement des commentaires, des lignes vides et des variables (export, unset).
  set_e="$(grep -m1 -n '^set -euo pipefail' "$f" | cut -d: -f1)"
  path="$(grep -m1 -n '^export PATH=' "$f" | cut -d: -f1)"
  [ -n "$set_e" ] && [ "$path" -gt "$set_e" ] || fail "$f : PATH avant « set -euo pipefail » ou absent"
  if [ "$path" -gt $((set_e + 1)) ] && sed -n "$((set_e + 1)),$((path - 1))p" "$f" | grep -qvE '^\s*(#.*)?$|^(export )?[A-Z_]+=|^unset '; then
    fail "$f : une commande passe avant le PATH (ligne $path)"
  fi
done
[ "${#commandes[@]}" -ge 8 ] || fail "trop peu de scripts trouvés : ${commandes[*]}"

# 2. Sous runuser -u dashu : jamais « dashu » tout court.
while IFS= read -r ligne; do
  reste="${ligne//runuser -u dashu/}"
  reste="${reste//\/usr\/local\/bin\/dashu/}"
  if grep -qE "(^|[ ;'\"])dashu( |$|')" <<<"$reste"; then
    fail "binaire appelé sans chemin complet : $ligne"
  fi
done < <(grep -rn 'runuser -u dashu' deploy README.md)

# 3. Installées par les deux scripts : exécutables, sans extension ; et les
#    installeurs prennent bien tout dashu-* du dossier.
for c in "${commandes[@]}"; do
  [[ "$c" != *.* ]] || fail "$c : une commande n'a pas d'extension"
  [ -x "deploy/lxc/$c" ] || fail "$c n'est pas exécutable (chmod 755, et git le garde)"
done
for f in deploy/lxc/dashu-*; do
  n="$(basename "$f")"
  [[ "$n" == *.* ]] && continue
  head -1 "$f" | grep -q '^#!.*bash' || fail "$n serait installé comme commande sans être un script bash"
done
for installeur in deploy/lxc/dashu-update deploy/lxc/install.sh; do
  grep -qE 'for f in "\$(1|SHARE/deploy/lxc|SHARE)"/(deploy/lxc/)?dashu-\*; do' "$installeur" ||
    fail "$installeur n'installe plus toutes les commandes dashu-*"
done

echo "chemins des commandes : ok"
