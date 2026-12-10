#!/usr/bin/env bash
# Hook PreToolUse (matcher « Bash ») : un push demande toujours un clic.
#
# Lit le JSON de l'événement sur l'entrée standard (tool_input.command). Dès
# que la commande contient « git » et « push » (mots entiers : « git push »,
# « git -C x push », « git -c a=b push », « a ; git push », « a && git push »…),
# répond par une décision « ask » : l'app affiche la commande et demande
# « Autoriser ». Sinon, ne dit rien : la suite des permissions décide.
#
# Doublon voulu de la règle `Bash(git push *)` des réglages imposés, qui ne
# reconnaît que les commandes écrites ainsi (SPEC, étape 7). Ce hook ne
# refuse jamais : « ask » seulement. Si le JSON est illisible, ou si jq manque,
# il juge le texte reçu tel quel (plus de demandes plutôt que moins).
# Sort toujours avec 0.
set -uo pipefail

entree="$(cat 2>/dev/null)" || entree=""
[ -n "$entree" ] || exit 0

if commande="$(printf '%s' "$entree" | jq -r '.tool_input.command // empty' 2>/dev/null)"; then
  :
else
  commande="$entree"
fi
[ -n "$commande" ] || exit 0

# Un mot entier : ni lettre, ni chiffre, ni « _ » de chaque côté.
mot() { [[ $commande =~ (^|[^[:alnum:]_])$1([^[:alnum:]_]|$) ]]; }

if mot git && mot push; then
  printf '%s\n' '{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"ask","permissionDecisionReason":"Cette commande contient « git » et « push » : un push part vers GitHub, donc il demande ton clic (contrôle de l'\''atelier)."}}'
fi
exit 0
