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
#    atelier-push, atelier-toca, atelier-build, atelier-social, atelier-ci, atelier-valider, atelier-cles-appel, la socket du gardien ou
#    memoire-releve.sh (les commandes hors du bac à sable, ou leur client) doit
#    être EXACTEMENT l'une de ces formes, sans « ; », « & », « | », « $ »,
#    accent grave, parenthèse, redirection ni retour à la ligne :
#      atelier-dashu|atelier-memoire status|restart|update-status|backup|logs [N]
#                                                        → rien (la suite décide)
#      atelier-dashu|atelier-memoire update              → rien (sans clic, décision de
#                                                          Rémi du 12 décembre 2026 : ses
#                                                          seules validations passent par
#                                                          dashu, sur l'iPhone ; secours
#                                                          de atelier-valider)
#      atelier-portfolio [code|publier]                  → rien
#      atelier-portfolio pousser <40 caractères hexadécimaux>
#                                                        → rien (sans clic, décision de
#                                                          Rémi du 14 décembre 2026 : le
#                                                          gardien n'écrit que la branche
#                                                          atelier du portfolio, sans
#                                                          force ; publier n'est qu'un
#                                                          souhait : Face ID sur l'iPhone)
#      atelier-push <40 caractères hexadécimaux>         → rien (sans clic, décision de
#                                                          Rémi du 12 décembre 2026 : le
#                                                          gardien borne le push à v1, sans
#                                                          force ; Rémi valide la mise en
#                                                          production sur l'iPhone)
#      atelier-push site <40 caractères hexadécimaux>    → rien (sans clic, décision de
#                                                          Rémi du 15 décembre 2026 : le
#                                                          gardien borne ce push à main,
#                                                          sans force, website/ seul)
#      atelier-ci | atelier-ci journal | atelier-ci relancer | atelier-ci attendre
#                                                        → rien (D10 : sans clic ; le
#                                                          gardien borne l'action)
#      atelier-toca status|exec|envoyer                  → rien (sans clic, décision de
#                                                          Rémi du 15 décembre 2026 : shell
#                                                          root complet du conteneur toca ;
#                                                          le script et le dossier sont à
#                                                          des chemins fixes, jamais en
#                                                          argument)
#      atelier-build status|exec|envoyer                 → rien (sans clic, décision de
#                                                          Rémi du 17 décembre 2026 : le
#                                                          conteneur build du PC, sans root ;
#                                                          le script et le dossier sont à
#                                                          des chemins fixes, jamais en
#                                                          argument)
#      atelier-social etat|stats|commentaires|preparer|publier
#                                                        → rien (sans clic, décision de
#                                                          Rémi du 17 décembre 2026 : lire,
#                                                          préparer ; publier n'est qu'un
#                                                          souhait : Face ID sur l'iPhone)
#      atelier-valider                                   → rien (sans clic : un souhait
#                                                          n'est qu'une date ; le gardien
#                                                          en refuse deux en 10 minutes)
#      /usr/local/lib/atelier/hooks/memoire-releve.sh --cinq … --sept-reset …
#                                                        → rien
#    Toute autre forme est REFUSÉE (deny), y compris un nom coupé par des
#    guillemets ou un antislash (« atelier-portfoli''o » : les mots se cherchent
#    sur une copie sans eux). La doc dit qu'une commande composée
#    ne sort du bac à sable que si chacune de ses parties est une exception :
#    ce hook ferme le trou même si ce n'était pas le cas.
# 3. Le reste : rien, les règles et le classifieur décident.
#
# Sort toujours avec 0. Si le JSON est illisible,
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
  : # la commande seule suffit
elif printf '%s' "$entree" | jq -e '(.tool_input | type) == "object" and (.tool_input | has("ws"))' >/dev/null 2>&1; then
  ws="$(printf '%s' "$entree" | jq -r '.tool_input.ws.url? // empty | strings' 2>/dev/null | tr -cd 'A-Za-z0-9:/._?=&%-' | cut -c1-120)"
  decider ask "Monitor ouvre un WebSocket vers « ${ws:-adresse illisible} » : hors du bac à sable et de la liste permise, il demande ton clic (contrôle de l'atelier)."
elif printf '%s' "$entree" | jq -e . >/dev/null 2>&1; then
  exit 0 # JSON lisible, mais pas de commande : rien à juger
else
  commande="$entree"
fi
[ -n "$commande" ] || exit 0

# Les mots se cherchent sans antislash ni guillemets : « atelier-portfoli''o »
# ou « atelier-da\shu » sont la commande pour bash, et refusés plus bas (seules
# les formes exactes, sans guillemets, passent).
mots="${commande//[\\\'\"]/}"
# Un mot entier : ni lettre, ni chiffre, ni « _ » de chaque côté.
mot() { [[ $mots =~ (^|[^[:alnum:]_])$1([^[:alnum:]_]|$) ]]; }

if mot git && mot push; then
  decider deny "git push direct est refusé dans l'atelier (aucune clé ici). Pour pousser le commit courant sur v1 : atelier-push <empreinte complète> (git rev-parse HEAD), seule et telle quelle, depuis le clone ; le gardien le pousse sans clic, seulement sur v1. Pour le site (website/ seul, sur main) : atelier-push site <empreinte complète>."
fi

sensible=""
for m in atelier-dashu atelier-memoire atelier-portfolio atelier-push atelier-toca atelier-build atelier-social atelier-cles-appel atelier-cles 'memoire-releve\.sh'; do
  if mot "$m"; then
    sensible=1
    break
  fi
done
[[ $mots == *atelier-cles* ]] && sensible=1
# atelier-ci, atelier-valider : un mot entier que ne suit pas un tiret (atelier-ci-journal est une branche).
[[ $mots =~ (^|[^[:alnum:]_])atelier-(ci|valider)([^[:alnum:]_-]|$) ]] && sensible=1
[ -n "$sensible" ] || exit 0

# Espaces de tête et de fin écartés ; rien d'autre n'est toléré.
c="$commande"
c="${c#"${c%%[![:blank:]]*}"}"
c="${c%"${c##*[![:blank:]]}"}"

ADMIN='^atelier-(dashu|memoire) (status|restart|update-status|backup|logs( [0-9]{1,3})?)$'
MAJ='^atelier-(dashu|memoire) update$'
PORTFOLIO='^atelier-portfolio( code| publier| pousser [0-9a-f]{40})?$'
PUSH='^atelier-push (site )?[0-9a-f]{40}$'
CI='^atelier-ci( journal| relancer| attendre)?$'
VALIDER='^atelier-valider$'
TOCA='^atelier-(toca|build) (status|exec|envoyer)$'
SOCIAL='^atelier-social (etat|stats|commentaires|preparer|publier)$'
RELEVE='^/usr/local/lib/atelier/hooks/memoire-releve\.sh( --(cinq|sept)(-reset)? [0-9][0-9TZ:.+-]{0,30}){1,4}$'

if [[ $c =~ $ADMIN ]] || [[ $c =~ $PORTFOLIO ]] || [[ $c =~ $RELEVE ]] || [[ $c =~ $CI ]] || [[ $c =~ $VALIDER ]] || [[ $c =~ $PUSH ]] || [[ $c =~ $MAJ ]] || [[ $c =~ $TOCA ]] || [[ $c =~ $SOCIAL ]]; then
  exit 0
fi

decider deny "Commande refusée par le contrôle de l'atelier : atelier-dashu, atelier-memoire, atelier-portfolio, atelier-push, atelier-toca, atelier-build, atelier-social, atelier-ci, atelier-valider et memoire-releve.sh s'écrivent seules et telles quelles (ni cd, ni ;, &&, |, \$(), redirection, chemin ou variable). Formes permises : « atelier-dashu status », « atelier-dashu logs 100 », « atelier-dashu update », « atelier-portfolio », « atelier-portfolio code », « atelier-portfolio pousser <empreinte de 40 caractères> », « atelier-portfolio publier », « atelier-push <empreinte de 40 caractères> », « atelier-push site <empreinte de 40 caractères> », « atelier-toca status », « atelier-toca exec », « atelier-toca envoyer », « atelier-build status », « atelier-build exec », « atelier-build envoyer », « atelier-social etat|stats|commentaires|preparer|publier », « atelier-ci », « atelier-ci journal », « atelier-ci relancer », « atelier-ci attendre », « atelier-valider »."
