#!/usr/bin/env bash
# Hook PreToolUse (matcher « Bash|Monitor ») : les commandes qui sortent du bac
# à sable s'écrivent seules et telles quelles, et `git push` direct est refusé
# (SPEC, « Atelier », étapes 7 et 8 ; constats I1, I2 et I9).
#
# Lit le JSON de l'événement sur l'entrée standard (tool_input.command, cwd).
# Monitor lance ses commandes comme Bash (mêmes règles, mêmes exceptions au
# bac à sable, doc) : il passe par les mêmes contrôles (seconde revue). Un
# Monitor qui ouvre un WebSocket (tool_input.ws) tourne dans le processus
# claude, hors du bac à sable et de sa liste de domaines : « ask », toujours,
# comme un WebFetch hors liste (D7).
#
# 1. Une commande qui contient les mots « git » et « push » (« git push »,
#    « git -C x push », « a && git push »…) : REFUSÉE (deny). Sous atelier, il
#    n'existe aucune clé GitHub ; le seul push est `atelier-push <empreinte>`.
# 2. Une commande qui cite atelier-dashu, atelier-memoire, atelier-portfolio,
#    atelier-push, atelier-ci, atelier-valider, atelier-cles-appel, la socket du gardien ou
#    memoire-releve.sh (les commandes hors du bac à sable, ou leur client) doit
#    être EXACTEMENT l'une de ces formes, sans « ; », « & », « | », « $ »,
#    accent grave, parenthèse, redirection ni retour à la ligne :
#      atelier-dashu|atelier-memoire status|restart|update-status|backup|logs [N]
#                                                        → rien (la suite décide)
#      atelier-dashu|atelier-memoire update              → « ask » : un clic (I2)
#      atelier-portfolio                                 → rien
#      atelier-push <40 caractères hexadécimaux>         → « ask », avec le titre
#                                                          du commit (I1)
#      atelier-ci | atelier-ci journal | atelier-ci relancer
#                                                        → rien (D10 : sans clic ; le
#                                                          gardien borne l'action)
#      atelier-valider                                   → rien (sans clic : un souhait
#                                                          n'est qu'une date ; le gardien
#                                                          en refuse deux en 10 minutes)
#      /usr/local/lib/atelier/hooks/memoire-releve.sh --cinq … --sept-reset …
#                                                        → rien
#    Toute autre forme est REFUSÉE (deny). La doc dit qu'une commande composée
#    ne sort du bac à sable que si chacune de ses parties est une exception :
#    ce hook ferme le trou même si ce n'était pas le cas.
# 3. Le reste : rien, les règles et le classifieur décident.
#
# Le titre du commit est lu sans exécuter git dans le clone : un dépôt nu
# temporaire emprunte ses objets (objects/info/alternates) ; la configuration
# du clone n'est jamais lue. Sort toujours avec 0. Si le JSON est illisible,
# ou si jq manque, le texte reçu est jugé tel quel. « atelier-ci » ou
# « atelier-valider » suivis d'un tiret (le nom d'une branche, par exemple)
# ne sont pas la commande.
set -uo pipefail
export PATH="/usr/local/bin:/usr/bin:/bin:${PATH:-}"

# decider <deny|ask> <raison>
decider() {
  if command -v jq >/dev/null 2>&1; then
    jq -nc --arg d "$1" --arg r "$2" \
      '{hookSpecificOutput: {hookEventName: "PreToolUse", permissionDecision: $d, permissionDecisionReason: $r}}'
  else
    printf '{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"%s","permissionDecisionReason":"%s"}}\n' \
      "$1" "$(printf '%s' "$2" | tr -d '"\134' | tr -cd '[:print:]')"
  fi
  exit 0
}

entree="$(cat 2>/dev/null)" || entree=""
[ -n "$entree" ] || exit 0

if commande="$(printf '%s' "$entree" | jq -er '.tool_input.command | strings' 2>/dev/null)"; then
  dossier="$(printf '%s' "$entree" | jq -r '.cwd // empty' 2>/dev/null)" || dossier=""
elif printf '%s' "$entree" | jq -e '(.tool_input | type) == "object" and (.tool_input | has("ws"))' >/dev/null 2>&1; then
  ws="$(printf '%s' "$entree" | jq -r '.tool_input.ws.url? // empty | strings' 2>/dev/null | tr -cd 'A-Za-z0-9:/._?=&%-' | cut -c1-120)"
  decider ask "Monitor ouvre un WebSocket vers « ${ws:-adresse illisible} » : hors du bac à sable et de la liste permise, il demande ton clic (contrôle de l'atelier)."
elif printf '%s' "$entree" | jq -e . >/dev/null 2>&1; then
  exit 0 # JSON lisible, mais pas de commande : rien à juger
else
  commande="$entree"
  dossier=""
fi
[ -n "$commande" ] || exit 0

# Un mot entier : ni lettre, ni chiffre, ni « _ » de chaque côté.
mot() { [[ $commande =~ (^|[^[:alnum:]_])$1([^[:alnum:]_]|$) ]]; }

if mot git && mot push; then
  decider deny "git push direct est refusé dans l'atelier (aucune clé ici). Pour pousser le commit courant sur v1 : atelier-push <empreinte complète> (git rev-parse HEAD), seule et telle quelle, depuis le clone ; Rémi cliquera « Autoriser »."
fi

sensible=""
for m in atelier-dashu atelier-memoire atelier-portfolio atelier-push atelier-cles-appel atelier-cles 'memoire-releve\.sh'; do
  if mot "$m"; then
    sensible=1
    break
  fi
done
[[ $commande == *atelier-cles* ]] && sensible=1
# atelier-ci, atelier-valider : un mot entier que ne suit pas un tiret (atelier-ci-journal est une branche).
[[ $commande =~ (^|[^[:alnum:]_])atelier-(ci|valider)([^[:alnum:]_-]|$) ]] && sensible=1
[ -n "$sensible" ] || exit 0

# Espaces de tête et de fin écartés ; rien d'autre n'est toléré.
c="$commande"
c="${c#"${c%%[![:blank:]]*}"}"
c="${c%"${c##*[![:blank:]]}"}"

ADMIN='^atelier-(dashu|memoire) (status|restart|update-status|backup|logs( [0-9]{1,3})?)$'
MAJ='^atelier-(dashu|memoire) update$'
PORTFOLIO='^atelier-portfolio$'
PUSH='^atelier-push ([0-9a-f]{40})$'
CI='^atelier-ci( journal| relancer)?$'
VALIDER='^atelier-valider$'
RELEVE='^/usr/local/lib/atelier/hooks/memoire-releve\.sh( --(cinq|sept)(-reset)? [0-9][0-9TZ:.+-]{0,30}){1,4}$'

if [[ $c =~ $ADMIN ]] || [[ $c =~ $PORTFOLIO ]] || [[ $c =~ $RELEVE ]] || [[ $c =~ $CI ]] || [[ $c =~ $VALIDER ]]; then
  exit 0
fi
if [[ $c =~ $MAJ ]]; then
  decider ask "« $c » met en production le canal v1 : la mise à jour reste ta décision (contrôle de l'atelier)."
fi
if [[ $c =~ $PUSH ]]; then
  sha="${BASH_REMATCH[1]}"
  titre=""
  # Le clone : cwd de la session ou l'un de ses parents.
  d="$dossier"
  while [ -n "$d" ] && [ ! -d "$d/.git/objects" ]; do
    parent="$(dirname "$d")"
    if [ "$parent" = "$d" ]; then d=""; else d="$parent"; fi
  done
  if [ -n "$d" ] && [ -d "$d/.git/objects" ] && t="$(mktemp -d 2>/dev/null)"; then
    if env -i PATH="$PATH" HOME="$t" GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null git init -q --bare "$t/r" >/dev/null 2>&1; then
      printf '%s\n' "$d/.git/objects" >"$t/r/objects/info/alternates"
      titre="$(env -i PATH="$PATH" HOME="$t" GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null \
        git --git-dir="$t/r" log -1 --format=%s "$sha" 2>/dev/null | tr -d '\000-\037\177' | jq -Rr 'gsub("[\\x{80}-\\x{9f}]|\\p{Cf}"; "") | .[0:100]')"
    fi
    rm -rf "$t"
  fi
  if [ -n "$titre" ]; then
    decider ask "Pousser ${sha:0:7} « $titre » sur v1 de moreauremi/dashu (sans force, par le gardien des clés) ?"
  fi
  decider ask "Pousser le commit $sha sur v1 de moreauremi/dashu (sans force, par le gardien des clés) ? Titre illisible ici : vérifie-le."
fi

decider deny "Commande refusée par le contrôle de l'atelier : atelier-dashu, atelier-memoire, atelier-portfolio, atelier-push, atelier-ci, atelier-valider et memoire-releve.sh s'écrivent seules et telles quelles (ni cd, ni ;, &&, |, \$(), redirection, chemin ou variable). Formes permises : « atelier-dashu status », « atelier-dashu logs 100 », « atelier-dashu update », « atelier-portfolio », « atelier-push <empreinte de 40 caractères> », « atelier-ci », « atelier-ci journal », « atelier-ci relancer », « atelier-valider »."
