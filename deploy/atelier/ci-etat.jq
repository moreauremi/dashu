# Le texte de l'état d'un run de la CI, commun à atelier-ci (sans jeton) et au
# gardien des clés (atelier-ci attendre) : un seul format.
#
# Entrée : le run (un objet de l'API de GitHub), ou null.
# $j      : [la réponse « jobs » du run], ou [] si elle n'a pas été lue (--slurpfile).
# $now    : l'heure, en secondes Unix.
# $gardee : « réponse gardée depuis N s », ou "".
#
# Tout texte venu de GitHub est une donnée : contrôles et caractères invisibles
# retirés, 100 caractères au plus.
def propre: tostring | gsub("[\\x{00}-\\x{1f}\\x{7f}-\\x{9f}]|\\p{Cf}"; "") | .[0:100];
def duree: if . < 60 then "\(.) s" elif . < 7200 then "\(. / 60 | floor) min" else "\(. / 3600 | floor) h \(. % 3600 / 60 | floor) min" end;
def depuis($t): ($t | strings | fromdateiso8601?) as $d | if $d then " depuis \([$now - $d, 0] | max | duree)" else "" end;
def etat_job:
  if .status == "completed" then
    if .conclusion == "success" then "vert"
    elif .conclusion == "skipped" then "sauté"
    elif .conclusion == "cancelled" then "annulé"
    else "rouge (\(.conclusion // "?" | propre))" end
  elif .status == "in_progress" then "en cours" + depuis(.started_at)
  elif .status == "queued" then
    "en file" + depuis(.created_at)
    + (if (.labels | length? // 0) > 0 then " (runner demandé : \(.labels | map(propre) | join(", ")))" else "" end)
  else "\(.status // "?" | propre)" + depuis(.created_at) end;

. as $r
| if $r == null then "aucun run sur cette branche"
  else
    (if $r.status != "completed" then "en cours (\($r.status | propre))"
     elif $r.conclusion == "success" then "vert"
     elif $r.conclusion == "cancelled" then "annulé"
     elif $r.conclusion == "skipped" then "sauté"
     else "rouge (\($r.conclusion | propre))" end) as $etat
    | "état    : \($etat)",
      "commit  : \(($r.head_sha // "")[0:7] | propre) \($r.display_title // "" | propre)",
      "workflow: \($r.name // "?" | propre) (run \($r.run_number // "?" | propre))",
      "depuis  : \($r.run_started_at // $r.created_at // "?" | propre)",
      "lien    : \($r.html_url // "?" | propre)",
      (if ($j | length) == 0 then "jobs    : non lus"
       elif ($j[0].jobs | length? // 0) == 0 then "jobs    : aucun pour l'instant"
       else "jobs    :", ($j[0].jobs[] | "  - \(.name // "?" | propre) : \(etat_job)") end)
  end,
  (if $gardee != "" then "(\($gardee))" else empty end)
