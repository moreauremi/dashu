#!/usr/bin/env bash
# Prépare la publication de la page de validation (SPEC, « La page de
# validation »). À lancer par Rémi, depuis son clone de dashu (bash : Git Bash
# sous Windows, ou le Mac) :
#
#   bash deploy/valider/publier.sh --commit <40 caractères> <clone de dashu-valider>
#
# Il prend les trois fichiers de deploy/valider/ À CE COMMIT (leurs octets
# dans git, pas le dossier de travail), les copie dans le clone de
# moreauremi/dashu-valider avec CNAME, fait un commit local et affiche
# l'empreinte de la page. Il n'envoie rien sur GitHub : Rémi relit, envoie
# lui-même, puis lance verifier.sh.
set -euo pipefail

FICHIERS=(index.html valider.js valider.css)
DOMAINE=valider.dashu.dev

die() {
  printf 'publier.sh : %s\n' "$*" >&2
  exit 1
}
usage() {
  printf 'usage : bash deploy/valider/publier.sh --commit <40 caractères hexadécimaux> <clone de dashu-valider>\n' >&2
  exit 2
}

# L'empreinte de la page : SHA-256 des trois fichiers bout à bout, 16
# caractères hexadécimaux en 4 groupes (la page affiche la même en pied).
empreinte() {
  local h
  if command -v sha256sum >/dev/null 2>&1; then
    h="$(cat "$@" | sha256sum)"
  else
    h="$(cat "$@" | shasum -a 256)"
  fi
  printf '%s %s %s %s\n' "${h:0:4}" "${h:4:4}" "${h:8:4}" "${h:12:4}"
}

commit="" clone=""
while [ $# -gt 0 ]; do
  case "$1" in
    --commit)
      [ $# -ge 2 ] || usage
      commit="$2"
      shift 2
      ;;
    -*) usage ;;
    *)
      [ -z "$clone" ] || usage
      clone="$1"
      shift
      ;;
  esac
done
[[ "$commit" =~ ^[0-9a-f]{40}$ ]] || usage
[ -n "$clone" ] || usage

# Le dépôt de dashu : celui de ce script.
source_git="$(cd "$(dirname "$0")" && git rev-parse --show-toplevel)" || die "ce script doit rester dans un clone de dashu"
git -C "$source_git" cat-file -e "$commit^{commit}" 2>/dev/null ||
  die "le commit $commit est inconnu de ce clone (git fetch ?)"

# Le clone de dashu-valider : un autre dépôt, propre, sur main.
[ -d "$clone" ] || die "$clone n'est pas un dossier"
cible="$(cd "$clone" && git rev-parse --show-toplevel 2>/dev/null)" || die "$clone n'est pas un clone git"
[ "$(cd "$cible" && pwd -P)" = "$(cd "$clone" && pwd -P)" ] || die "$clone doit être la racine du clone de dashu-valider"
[ "$(cd "$cible" && pwd -P)" != "$(cd "$source_git" && pwd -P)" ] || die "$clone est le clone de dashu lui-même : il faut celui de dashu-valider"
[ "$(git -C "$cible" symbolic-ref --short HEAD 2>/dev/null)" = main ] || die "le clone de dashu-valider doit être sur la branche main"
[ -z "$(git -C "$cible" status --porcelain)" ] || die "le clone de dashu-valider a des changements non commités : rien n'est copié"

# Les octets de git à ce commit, d'abord dans un dossier à part : rien n'est
# copié si un fichier manque.
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
for f in "${FICHIERS[@]}"; do
  git -C "$source_git" cat-file blob "$commit:deploy/valider/$f" >"$tmp/$f" 2>/dev/null ||
    die "deploy/valider/$f n'existe pas au commit $commit"
done
printf '%s\n' "$DOMAINE" >"$tmp/CNAME"

for f in "${FICHIERS[@]}" CNAME; do cp "$tmp/$f" "$cible/$f"; done
git -C "$cible" add -- "${FICHIERS[@]}" CNAME
em="$(cd "$cible" && empreinte "${FICHIERS[@]}")"
if git -C "$cible" diff --cached --quiet; then
  echo "Rien à publier : la copie est déjà celle du commit ${commit:0:7}."
else
  git -C "$cible" commit -q -m "Page de validation : dashu ${commit:0:7}, empreinte $em" -m "Copie exacte de deploy/valider/ au commit $commit." ||
    die "le commit local a échoué (identité git à régler ?)"
  echo "Commit local fait dans $clone."
fi
echo "Empreinte de la page : $em"
echo "Relis le commit, puis envoie-le toi-même sur GitHub (commande d'envoi de git, dans $clone)."
echo "Ensuite : bash deploy/valider/verifier.sh --commit $commit"
