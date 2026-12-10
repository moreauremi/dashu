#!/usr/bin/env bash
# Hook SessionStart : injecte le contexte de la mémoire dans la session.
# Le texte écrit sur la sortie standard est ajouté au contexte de Claude
# (doc des hooks : la sortie texte d'un hook SessionStart entre dans le contexte).
#
# Ajoute à ce que la mémoire répond :
#   * le compte Claude de la session (étiquette fixée par le service) ;
#   * l'alerte de fin de connexion : à 5 jours ou moins de la fin, pour
#     n'importe quel compte, d'après /var/lib/atelier/fin-connexion.txt
#     (une ligne par compte : « compte1 2027-01-05T10:00:00Z », écrite par
#     atelier-etat ; ATELIER_FIN_CONNEXION remplace le chemin, pour les tests) ;
#   * le CLAUDE.md global proposé (SPEC, étape 7, constat I4) : la note
#     `claude-md-global` de la mémoire porte la version de référence, écrite
#     par l'orchestrateur du PC. Si elle diffère du CLAUDE.md du profil, elle
#     est rangée dans $CLAUDE_CONFIG_DIR/memoire/CLAUDE.md.propose et la
#     session le dit. Rien n'est installé ici : Claude la recopie avec l'outil
#     Write, et la règle `ask` demande le clic de Rémi.
#
# GET /api/contexte?budget=4000, délai de 3 s. Mémoire injoignable : une ligne
# courte. Sort toujours avec 0. Aucun jeton ici : le relais de l'atelier l'ajoute.
set -uo pipefail

# shellcheck source=memoire-commun.sh
source "$(dirname "${BASH_SOURCE[0]}")/memoire-commun.sh" || exit 0

ALERTE_JOURS=5

# alerte_connexion : une phrase par compte dont la connexion finit dans 5 jours
# ou moins (ou a déjà fini).
alerte_connexion() {
  local f="${ATELIER_FIN_CONNEXION:-/var/lib/atelier/fin-connexion.txt}"
  local now compte iso fin reste
  [ -r "$f" ] || return 0
  now="$(mc_maintenant)"
  while read -r compte iso _; do
    [[ $compte =~ ^[a-z0-9-]{1,24}$ ]] || continue
    fin="$(mc_epoch_iso "$iso")" || continue
    [[ $fin =~ ^[0-9]+$ ]] || continue
    reste=$((fin - now))
    if [ "$reste" -le $((ALERTE_JOURS * 86400)) ]; then
      if [ "$reste" -ge 0 ]; then
        # shellcheck disable=SC2016 # les accents graves sont du texte, pas une substitution
        printf 'La connexion de %s finit le %s : ouvre la console du conteneur atelier et tape `atelier-connexion %s`. Préviens Rémi tout de suite.\n' \
          "$compte" "$(mc_date_paris_longue "$fin")" "$compte"
      else
        # shellcheck disable=SC2016 # idem
        printf 'La connexion de %s a fini le %s : ouvre la console du conteneur atelier et tape `atelier-connexion %s`. Préviens Rémi tout de suite.\n' \
          "$compte" "$(mc_date_paris_longue "$fin")" "$compte"
      fi
    fi
  done < "$f"
}

# proposition_claudemd : la note claude-md-global, si elle diffère du
# CLAUDE.md du profil (64 Kio au plus, texte sans octet nul).
proposition_claudemd() {
  local propose="$MC_ETAT/CLAUDE.md.propose" actuel="$MC_PROFIL/CLAUDE.md" tmp taille date
  mc_requete GET /api/notes/claude-md-global "" "" 3 || { rm -f "$propose"; return 0; }
  tmp="$propose.tmp"
  printf '%s' "$MC_TEXTE" | jq -j '.body_md // empty' 2>/dev/null | tr -d '\r' > "$tmp" || { rm -f "$tmp"; return 0; }
  taille="$(wc -c < "$tmp")"
  if [ "$taille" -eq 0 ] || [ "$taille" -gt 65536 ] || [ "$(tr -d '\000' < "$tmp" | wc -c)" -ne "$taille" ]; then
    rm -f "$tmp"
    return 0
  fi
  # Mêmes textes au retour à la ligne final près : rien à proposer.
  if [ -f "$actuel" ] && [ "$(cat "$tmp")" = "$(cat "$actuel")" ]; then
    rm -f "$tmp" "$propose"
    return 0
  fi
  mv -f "$tmp" "$propose"
  date="$(printf '%s' "$MC_TEXTE" | jq -r '.updated // empty' 2>/dev/null | tr -cd '0-9T:Z.+-' | cut -c1-25)"
  {
    printf 'Le CLAUDE.md global de référence (note claude-md-global de la mémoire%s) diffère de celui de ton profil. ' "${date:+, mise à jour $date}"
    printf 'Dis-le à Rémi et montre-lui les différences entre %s et %s. ' "$propose" "$actuel"
    printf "Seulement s'il est d'accord, recopie le fichier proposé tel quel avec l'outil Write dans %s : il cliquera « Autoriser ».\n" "$actuel"
  }
}

# trace_hook : une trace que le hook tourne, et si Remote Control est connecté
# (CLAUDE_CODE_BRIDGE_SESSION_ID posé dans les sous-processus des hooks, d'après
# la doc). Aucun secret : oui ou non.
trace_hook() {
  local pont=non
  [ -n "${CLAUDE_CODE_BRIDGE_SESSION_ID:-}" ] && pont=oui
  printf '%s bridge=%s compte=%s\n' "$(date +%Y-%m-%dT%H:%M:%S%z)" "$pont" "$MC_COMPTE" |
    mc_ecrire_atomique "$MC_ETAT/contexte-vu.txt"
}

main() {
  local texte
  mc_init
  cat > /dev/null 2>&1 || true   # on vide l'entrée, son contenu ne sert pas ici
  trace_hook 2>/dev/null || true
  if mc_requete GET '/api/contexte?budget=4000' "" "" 3 && [ -n "$MC_TEXTE" ]; then
    texte="$MC_TEXTE"
    printf '%s\n\nCompte Claude de cette session : %s.\n' "$texte" "$MC_COMPTE"
  else
    mc_erreur contexte "HTTP $MC_CODE $MC_ERREUR"
    printf "Mémoire injoignable : s'en tenir au CLAUDE.md.\n"
    printf 'Compte Claude de cette session : %s.\n' "$MC_COMPTE"
  fi
  alerte_connexion 2>/dev/null || true
  proposition_claudemd 2>/dev/null || true
}

main || true
exit 0
