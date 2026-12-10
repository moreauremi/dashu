#!/usr/bin/env bash
# Test de deploy/atelier (Claude Code sur le serveur, conteneur « atelier »).
#
#   bash tests/deploy/atelier.sh                      toutes les sections
#   bash tests/deploy/atelier.sh --section hooks      une section (voir SECTIONS)
#   sudo bash tests/deploy/atelier.sh --archive <tar.gz>   installation pour de vrai (CI)
#
# Le fichier est découpé en sections, une fonction chacune. Une section ajoutée
# plus tard (scripts du serveur, installation, creer.sh contre de faux pct) se
# déclare en trois lignes : sa fonction, son nom dans SECTIONS, et c'est tout.
#
# Section « hooks-statique » : deploy/atelier/hooks/*.sh : syntaxe, bits
# d'exécution dans git, pas de « set -x », pas de « set -e » (un échec ne doit
# jamais casser la session), le jeton ne passe que par l'entrée standard de
# curl, shellcheck quand il existe.
#
# Section « hooks » : chaque hook contre un faux service mémoire (un petit
# serveur HTTP en Python, écrit ici ; il vérifie le jeton « atelier-auto » et
# note chaque requête), avec un faux CREDENTIALS_DIRECTORY et un faux
# CLAUDE_CONFIG_DIR :
#   * contexte reçu, compte, alerte de fin de connexion (date simulée à 5 jours) ;
#   * jeton absent, faux ou service coupé : le hook sort à 0 avec une ligne courte ;
#   * décisions de controle-push.sh sur une vingtaine de commandes ;
#   * barre d'état : ligne affichée, cache, envoi au plus une fois par minute,
#     alerte à 95 % puis 98 %, lissage, retour à la normale ;
#   * memoire-releve.sh ; memoire-gardien.sh ;
#   * runs : transcription avec de faux secrets (aucun n'arrive au service),
#     jetons, outils, titre ; file d'attente (20 dépôts, 7 jours, réessai) ;
#   * aucun « mem_ » dans les arguments ni dans l'environnement des processus
#     (un faux curl sur le PATH les note), ni dans un fichier d'état ou de sortie.
#
# Sections des scripts du serveur (deploy/atelier) :
#   atelier-statique     bash -n, bits d'exécution, shellcheck, managed-settings.json
#                        (six hooks par chemin absolu, excludedCommands, réglages imposés) ;
#   atelier-commandes    atelier-dashu, -memoire, -portfolio contre un faux ssh ;
#   atelier-secret       noms, valeurs, entrée, droits (jamais de « mem_ » affiché) ;
#   memoire-entetes      JSON d'en-têtes, refus d'un fichier invalide sans l'afficher ;
#   atelier-claudemd     seul un CLAUDE.md sain entre dans les profils ;
#   atelier-ci           en cours / vert / rouge, cache de 20 s, 403 (faux curl) ;
#   atelier-etat         fin de connexion, fichiers, changement d'accountUuid ;
#   atelier-update       redémarrage seulement si la version change ;
#   creer                creer.sh contre de faux pct, pvesh, pveam, pvesm, tailscale,
#                        memoire-jeton (copie dont /etc/pve et /dev/tty pointent dans
#                        le dossier du test) : relance, réparations, jetons, pièges ;
#   atelier-installation install.sh --archive pour de vrai (CI, root, Linux) :
#                        sudo bash tests/deploy/atelier.sh --archive <archive>.
# Sans root, id, chown et install sont simulés (les droits et propriétaires ne
# sont alors vérifiés qu'en CI). Une section dont un outil manque (jq) est
# sautée et le dit ; en CI (variable CI), c'est un échec.
#
# Prérequis : bash, curl, jq, python3 (le faux service). Aucun jeton réel : tout
# est fabriqué ici. N'écrit que dans un dossier temporaire.
set -euo pipefail

# Un poste de travail peut porter de vrais jetons de la mémoire dans son environnement
# (le PC de Rémi) : aucun test ne doit les voir, ni les afficher.
unset MEMOIRE_TOKEN MEMOIRE_TOKEN_AUTO MEMOIRE_URL MEMOIRE_COMPTE CLAUDE_CONFIG_DIR CREDENTIALS_DIRECTORY

ICI="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ICI"
HOOKS="$ICI/deploy/atelier/hooks"
SECTIONS=(hooks-statique hooks atelier-statique atelier-commandes atelier-secret memoire-entetes
  atelier-claudemd atelier-ci atelier-etat atelier-update creer)
# atelier-installation : seulement avec --archive (CI, root).
TOUTES=("${SECTIONS[@]}" atelier-installation)

fail() { echo "ÉCHEC : $*" >&2; exit 1; }
etape() { printf '\n----- %s\n' "$*"; }
ok() { printf '  ok : %s\n' "$*"; }

contient() { grep -qF -- "$2" <<< "$1" || fail "$3 : « $2 » manque dans : $1"; }
absent() { ! grep -qF -- "$2" <<< "$1" || fail "$3 : « $2 » ne devrait pas figurer dans : $1"; }

# ====================================================================
# Section : hooks-statique
# ====================================================================

section_hooks_statique() {
  local SCRIPTS=(memoire-commun.sh memoire-contexte.sh memoire-gardien.sh memoire-run.sh
    memoire-statusline.sh memoire-releve.sh controle-push.sh controle-web.sh)
  local s f
  etape "Hooks, statique : syntaxe, bits d'exécution, règles du jeton"
  for s in "${SCRIPTS[@]}"; do
    f="deploy/atelier/hooks/$s"
    [ -f "$f" ] || fail "$f manque"
    bash -n "$f" || fail "$f : erreur de syntaxe"
    [ "$(head -1 "$f")" = '#!/usr/bin/env bash' ] || fail "$f : première ligne"
    if [ "$s" != memoire-commun.sh ]; then
      grep -q '^set -uo pipefail$' "$f" || fail "$f : pas de « set -uo pipefail »"
    fi
    # Jamais « set -e » (un échec ne casse pas la session), jamais « set -x » (le jeton).
    ! grep -nE '^\s*set +-[a-zA-Z]*[ex]' "$f" || fail "$f : « set -e » ou « set -x » interdit"
    ! grep -nE '^#!.* -[a-zA-Z]*x' "$f" || fail "$f : « bash -x » interdit"
    ! grep -nE '\bxtrace\b' "$f" || fail "$f : xtrace interdit"
    if git rev-parse --git-dir > /dev/null 2>&1; then
      [ "$(git ls-files -s "$f" | cut -c1-6)" = 100755 ] ||
        fail "$f n'est pas exécutable dans git (git update-index --chmod=+x)"
    fi
  done
  # Le jeton n'apparaît que dans une ligne : le printf (builtin) qui nourrit `curl --config -`.
  local lignes
  lignes="$(grep -n 'Bearer' deploy/atelier/hooks/*.sh | grep -v "printf 'header = " || true)"
  [ -z "$lignes" ] || fail "« Bearer » hors du printf de memoire-commun.sh : $lignes"
  grep -q 'curl --config -' deploy/atelier/hooks/memoire-commun.sh || fail "curl doit lire sa configuration sur l'entrée standard"
  ! grep -nE '(^|[^a-z_])export [A-Za-z_]*(TOKEN|jeton)' deploy/atelier/hooks/*.sh || fail "le jeton ne doit jamais être exporté"
  ! grep -nE 'curl[^|#]*\$\{?jeton' deploy/atelier/hooks/*.sh || fail "le jeton ne doit pas figurer dans les arguments de curl"
  ok "syntaxe, bits, règles du jeton"
  if command -v shellcheck > /dev/null 2>&1; then
    # SC1091 : le fichier sourcé est suivi à la main (« source= »).
    shellcheck -x -e SC1091 -s bash "${SCRIPTS[@]/#/deploy/atelier/hooks/}" || fail "shellcheck"
    ok "shellcheck"
  else
    echo "  (shellcheck absent : ignoré)"
  fi
}

# ====================================================================
# Section : hooks
# ====================================================================

# Python qui marche vraiment (sous Windows, « python3 » peut n'être qu'un raccourci du Store).
trouver_python() {
  local c p
  for c in python3 python py; do
    p="$(command -v "$c" 2> /dev/null)" || continue
    if "$p" -c 'import http.server' > /dev/null 2>&1; then echo "$p"; return 0; fi
  done
  for p in "${LOCALAPPDATA:-/nonexistent}"/Python/pythoncore-*/python.exe; do
    if [ -x "$p" ] && "$p" -c 'import http.server' > /dev/null 2>&1; then echo "$p"; return 0; fi
  done
  return 1
}

# Le faux service : GET /api/contexte, GET et POST /api/quota, POST /api/runs.
# Il refuse (401) tout jeton autre que celui de $2 (le fichier MEMOIRE_TOKEN_AUTO),
# note chaque requête dans requetes.jsonl et garde chaque corps dans corps-NNN.
# Un fichier « panne » dans son dossier le fait répondre 503.
ecrire_faux_service() {
  cat > "$1" << 'PY'
import http.server, json, os, sys, threading, time

dossier, fichier_jeton, fichier_port = sys.argv[1:4]
jeton = open(fichier_jeton).read().strip()
journal = os.path.join(dossier, "requetes.jsonl")
verrou = threading.Lock()
compteur = [0]


class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def repondre(self, code, corps=b"", type="text/plain; charset=utf-8"):
        self.send_response(code)
        self.send_header("Content-Type", type)
        self.send_header("Content-Length", str(len(corps)))
        self.end_headers()
        self.wfile.write(corps)

    def traiter(self, methode):
        n = int(self.headers.get("Content-Length") or 0)
        corps = self.rfile.read(n) if n else b""
        auth = self.headers.get("Authorization", "")
        bon = auth == "Bearer " + jeton
        with verrou:
            compteur[0] += 1
            numero = compteur[0]
            fichier = ""
            if corps:
                fichier = "corps-%03d" % numero
                with open(os.path.join(dossier, fichier), "wb") as f:
                    f.write(corps)
            with open(journal, "a") as j:
                j.write(json.dumps({"n": numero, "methode": methode, "chemin": self.path, "auth": bon,
                                    "type": self.headers.get("Content-Type", ""), "corps": fichier}) + "\n")
        if not bon:
            return self.repondre(401, b"jeton refuse")
        if os.path.exists(os.path.join(dossier, "panne")):
            return self.repondre(503, b"panne")
        chemin = self.path.split("?")[0]
        if methode == "GET" and chemin == "/api/contexte":
            return self.repondre(200, "# Contexte factice\nDécision : le gardien ne bascule jamais.\n".encode("utf-8"))
        if chemin == "/api/quota":
            return self.repondre(200, b'{"comptes":[],"alerte":null,"conseille":"compte2"}', "application/json")
        if methode == "POST" and chemin == "/api/runs":
            if os.path.exists(os.path.join(dossier, "refus400")):
                return self.repondre(400, b"refuse")
            return self.repondre(201, b'{"id":"essai"}', "application/json")
        return self.repondre(404, b"inconnu")

    def do_GET(self):
        self.traiter("GET")

    def do_POST(self):
        self.traiter("POST")


serveur = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
with open(fichier_port + ".tmp", "w") as f:
    f.write(str(serveur.server_address[1]))
os.replace(fichier_port + ".tmp", fichier_port)
threading.Thread(target=lambda: (time.sleep(600), os._exit(0)), daemon=True).start()
serveur.serve_forever()
PY
}

section_hooks() {
  local PY SERVICE FAUXBIN CREDS PROFIL URL FIN TOKEN TOKEN_ENTREE REAL_CURL
  local SORTIE="" CODE=0 ENTREE="" COMPTE="compte1"

  # Un poste de travail peut porter de vrais jetons dans son environnement (le PC de
  # Rémi) : les hooks de l'atelier ne les lisent jamais, et le contrôle de
  # l'environnement ci-dessous ne doit voir que ce que les hooks y mettent.
  unset MEMOIRE_TOKEN MEMOIRE_TOKEN_AUTO MEMOIRE_URL MEMOIRE_COMPTE CLAUDE_CONFIG_DIR CREDENTIALS_DIRECTORY
  besoin jq hooks || return 0
  command -v curl > /dev/null 2>&1 || fail "curl est nécessaire"
  PY="$(trouver_python)" || fail "python3 est nécessaire (faux service mémoire)"
  REAL_CURL="$(command -v curl)"

  # TMP et PID_SERVICE restent globaux : le nettoyage tourne à la sortie du script.
  TMP="$(mktemp -d "${TMPDIR:-/tmp}/atelier-test.XXXXXX")"
  PID_SERVICE=""
  # shellcheck disable=SC2064
  trap "kill \$PID_SERVICE 2>/dev/null || true; rm -rf '$TMP'; nettoyer_tout" EXIT
  SERVICE="$TMP/service"
  FAUXBIN="$TMP/bin"
  CREDS="$TMP/credentials"
  mkdir -p "$SERVICE" "$FAUXBIN" "$CREDS" "$TMP/profils" "$TMP/sorties"
  # Deux jetons différents : celui des hooks (atelier-auto) et celui du MCP.
  TOKEN="mem_$(printf 'a1b2c3d4%.0s' 1 2 3 4 5 6 7 8)"
  TOKEN_ENTREE="mem_$(printf '0f1e2d3c%.0s' 1 2 3 4 5 6 7 8)"
  printf '%s\n' "$TOKEN_ENTREE" > "$CREDS/MEMOIRE_TOKEN"
  printf '%s\n' "$TOKEN" > "$CREDS/MEMOIRE_TOKEN_AUTO"
  chmod 600 "$CREDS"/*

  # Faux curl : note les arguments et le nombre de variables d'environnement qui
  # ressemblent à un jeton, puis passe la main au vrai curl (entrée standard comprise).
  cat > "$FAUXBIN/curl" << EOF
#!/usr/bin/env bash
printf '%s\n' "\$*" >> "$TMP/curl-arguments.log"
env | grep -cE 'mem_[0-9a-fA-F]{16}' >> "$TMP/curl-environnement.log" || true
exec "$REAL_CURL" "\$@"
EOF
  chmod +x "$FAUXBIN/curl"

  ecrire_faux_service "$TMP/service.py"
  "$PY" -I "$TMP/service.py" "$SERVICE" "$CREDS/MEMOIRE_TOKEN_AUTO" "$TMP/port" > "$TMP/service.log" 2>&1 &
  PID_SERVICE=$!
  local i
  for i in $(seq 1 50); do [ -s "$TMP/port" ] && break; sleep 0.2; done
  [ -s "$TMP/port" ] || fail "le faux service ne démarre pas : $(cat "$TMP/service.log")"
  URL="http://127.0.0.1:$(cat "$TMP/port")"
  FIN="$TMP/fin-connexion.txt"   # absent au départ

  nouveau_profil() { PROFIL="$TMP/profils/$1"; rm -rf "$PROFIL"; mkdir -p "$PROFIL"; COMPTE="${2:-compte1}"; }

  # lancer <script> [argument…] : lance un hook avec l'environnement du service.
  # Entrée standard : $ENTREE. Sortie : $SORTIE, code : $CODE, erreurs : $TMP/stderr.
  lancer() {
    local s="$1"; shift
    SORTIE="$(env CLAUDE_CONFIG_DIR="$PROFIL" MEMOIRE_COMPTE="$COMPTE" CREDENTIALS_DIRECTORY="$CREDS" \
      MEMOIRE_URL="$URL" ATELIER_FIN_CONNEXION="$FIN" PATH="$FAUXBIN:$PATH" \
      bash "$HOOKS/$s" "$@" 2> "$TMP/stderr" <<< "$ENTREE")" && CODE=0 || CODE=$?
    ENTREE=""
    cat "$TMP/stderr" >> "$TMP/sorties/stderr.log"
    printf '%s\n' "$SORTIE" >> "$TMP/sorties/stdout.log"
  }

  nb_requetes() {
    local n
    n="$(grep -cF -- "$1" "$SERVICE/requetes.jsonl" 2> /dev/null || true)"
    echo "${n:-0}"
  }
  attendre_requetes() {  # attendre_requetes <motif> <nombre> : jusqu'à 10 s
    local k
    for k in $(seq 1 50); do
      [ "$(nb_requetes "$1")" -ge "$2" ] && return 0
      sleep 0.2
    done
    return 1
  }
  dernier_corps() {  # dernier_corps <motif> : le fichier du corps de la dernière requête qui correspond
    grep -F -- "$1" "$SERVICE/requetes.jsonl" | tail -n 1 | jq -r '.corps'
  }
  maintenant() { date +%s; }
  iso() { date -u -d "@$1" +%Y-%m-%dT%H:%M:%SZ; }

  # -------------------------------------------------------------- contexte
  etape "Hooks : memoire-contexte.sh"
  nouveau_profil contexte
  lancer memoire-contexte.sh
  [ "$CODE" = 0 ] || fail "contexte : code $CODE"
  contient "$SORTIE" "# Contexte factice" "contexte"
  contient "$SORTIE" "Décision : le gardien ne bascule jamais." "contexte (accents)"
  contient "$SORTIE" "Compte Claude de cette session : compte1." "contexte"
  absent "$SORTIE" "Mémoire injoignable" "contexte"
  [ "$(nb_requetes '"chemin": "/api/contexte?budget=4000", "auth": true')" -ge 1 ] ||
    fail "contexte : requête /api/contexte?budget=4000 avec le bon jeton introuvable : $(cat "$SERVICE/requetes.jsonl")"
  [ -f "$PROFIL/memoire/contexte-vu.txt" ] || fail "contexte : pas de trace contexte-vu.txt"
  case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*) ;;   # pas de droits Unix sous Windows
    *) [ "$(stat -c %a "$PROFIL/memoire")" = 700 ] || fail "dossier d'état pas en 0700" ;;
  esac
  ok "contexte, compte et accents, jeton atelier-auto accepté"

  etape "Hooks : alerte de fin de connexion (date simulée à 5 jours)"
  local maintenant_s
  maintenant_s="$(maintenant)"
  {
    printf 'compte1 %s\n' "$(iso $((maintenant_s + 4 * 86400 + 23 * 3600)))"
    printf 'compte2 %s\n' "$(iso $((maintenant_s + 20 * 86400)))"
  } > "$FIN"
  lancer memoire-contexte.sh
  contient "$SORTIE" "La connexion de compte1 finit le " "fin de connexion"
  contient "$SORTIE" 'atelier-connexion compte1`' "fin de connexion"
  contient "$SORTIE" "ouvre la console du conteneur atelier et tape" "fin de connexion"
  absent "$SORTIE" "La connexion de compte2" "fin de connexion (compte2 est à 20 jours)"
  # Les deux comptes, quel que soit celui de la session (compte2 à 3 jours, session de compte1).
  printf 'compte1 %s\ncompte2 %s\n' "$(iso $((maintenant_s + 20 * 86400)))" "$(iso $((maintenant_s + 3 * 86400)))" > "$FIN"
  lancer memoire-contexte.sh
  contient "$SORTIE" "La connexion de compte2 finit le " "fin de connexion de l'autre compte"
  contient "$SORTIE" 'atelier-connexion compte2`' "fin de connexion de l'autre compte"
  absent "$SORTIE" "La connexion de compte1" "fin de connexion"
  # Déjà finie.
  printf 'compte1 %s\n' "$(iso $((maintenant_s - 3600)))" > "$FIN"
  lancer memoire-contexte.sh
  contient "$SORTIE" "La connexion de compte1 a fini le " "connexion déjà finie"
  # Lignes bizarres : ignorées.
  printf 'n importe quoi\ncompte1 pas-une-date\n../x 2026-01-01T00:00:00Z\n' > "$FIN"
  lancer memoire-contexte.sh
  absent "$SORTIE" "La connexion de" "lignes illisibles"
  rm -f "$FIN"
  lancer memoire-contexte.sh
  absent "$SORTIE" "La connexion de" "pas de fichier"
  # La date est en heure de Paris (si le fuseau est installé).
  if [ "$(TZ=Europe/Paris date -d 2026-07-01T12:00:00Z +%H 2> /dev/null)" = 14 ]; then
    local d
    d="$(bash -c 'source "$1"; mc_date_paris_longue "$2"' _ "$HOOKS/memoire-commun.sh" "$(date -u -d 2026-07-01T12:00:00Z +%s)")"
    [ "$d" = "mercredi 1 juillet 2026 à 14 h 00" ] || fail "date de Paris : « $d »"
    d="$(bash -c 'source "$1"; mc_date_paris_longue "$2"' _ "$HOOKS/memoire-commun.sh" "$(date -u -d 2026-12-10T10:00:00Z +%s)")"
    [ "$d" = "jeudi 10 décembre 2026 à 11 h 00" ] || fail "date de Paris (hiver) : « $d »"
    ok "alerte de fin de connexion, dates en heure de Paris"
  else
    ok "alerte de fin de connexion (fuseau Europe/Paris absent ici : heure de Paris non vérifiée)"
  fi

  etape "Hooks : jeton absent, faux, service coupé"
  local creds_ok="$CREDS"
  CREDS="$TMP/vide"; mkdir -p "$CREDS"
  lancer memoire-contexte.sh
  [ "$CODE" = 0 ] || fail "jeton absent : code $CODE"
  contient "$SORTIE" "Mémoire injoignable" "jeton absent"
  absent "$SORTIE" "Contexte factice" "jeton absent"
  CREDS=""
  lancer memoire-contexte.sh
  [ "$CODE" = 0 ] || fail "CREDENTIALS_DIRECTORY vide : code $CODE"
  contient "$SORTIE" "Mémoire injoignable" "CREDENTIALS_DIRECTORY vide"
  CREDS="$TMP/illisible"; mkdir -p "$CREDS"
  printf 'pas un jeton "; header = "X: y\n' > "$CREDS/MEMOIRE_TOKEN_AUTO"
  lancer memoire-contexte.sh
  [ "$CODE" = 0 ] || fail "jeton illisible : code $CODE"
  contient "$SORTIE" "Mémoire injoignable" "jeton illisible"
  CREDS="$TMP/faux"; mkdir -p "$CREDS"
  printf 'mem_%s\n' "$(printf 'ff%.0s' $(seq 1 32))" > "$CREDS/MEMOIRE_TOKEN_AUTO"
  lancer memoire-contexte.sh
  [ "$CODE" = 0 ] || fail "jeton refusé : code $CODE"
  contient "$SORTIE" "Mémoire injoignable" "jeton refusé (401)"
  CREDS="$creds_ok"
  local url_ok="$URL" debut fin_s
  URL="http://127.0.0.1:1"
  debut="$(date +%s)"
  lancer memoire-contexte.sh
  fin_s="$(date +%s)"
  [ "$CODE" = 0 ] || fail "service coupé : code $CODE"
  contient "$SORTIE" "Mémoire injoignable" "service coupé"
  [ $((fin_s - debut)) -le 15 ] || fail "service coupé : trop long ($((fin_s - debut)) s)"
  URL="$url_ok"
  [ -s "$PROFIL/memoire/erreurs.log" ] || fail "erreurs.log vide"
  local refus_avant
  refus_avant="$(nb_requetes '"auth": false')"
  ok "jeton absent, vide, illisible, refusé et service coupé : sortie 0, une ligne courte"

  # -------------------------------------------------------------- controle-push
  etape "Hooks : controle-push.sh"
  nouveau_profil push
  local cmd attendu json
  verifier_push() {  # verifier_push <ask|rien> <commande>
    attendu="$1"; cmd="$2"
    json="$(jq -nc --arg c "$cmd" '{hook_event_name: "PreToolUse", tool_name: "Bash", tool_input: {command: $c, description: "essai"}}')"
    ENTREE="$json"; lancer controle-push.sh
    [ "$CODE" = 0 ] || fail "controle-push « $cmd » : code $CODE"
    if [ "$attendu" = ask ]; then
      [ -n "$SORTIE" ] || fail "controle-push : « $cmd » devrait demander un clic"
      [ "$(jq -r '.hookSpecificOutput.permissionDecision' <<< "$SORTIE")" = ask ] || fail "controle-push « $cmd » : pas « ask » : $SORTIE"
      [ "$(jq -r '.hookSpecificOutput.hookEventName' <<< "$SORTIE")" = PreToolUse ] || fail "controle-push « $cmd » : hookEventName : $SORTIE"
      [ -n "$(jq -r '.hookSpecificOutput.permissionDecisionReason // empty' <<< "$SORTIE")" ] || fail "controle-push « $cmd » : raison manquante"
    else
      [ -z "$SORTIE" ] || fail "controle-push : « $cmd » devrait passer sans rien dire, a dit : $SORTIE"
    fi
  }
  local c
  for c in 'git push' 'git push origin v1' 'git push --force-with-lease origin v1' 'git -C /srv/atelier/code/compte1/dashu push' \
    'git -c core.sshCommand=ssh push origin v1' 'cd /srv/x; git push' 'cargo test && git push origin v1' \
    '/usr/bin/git push origin v1' 'echo ok | git push' 'git add -A && git commit -m x && git push' \
    "git --git-dir=/x/.git -c a=b push" $'git status\ngit push'; do
    verifier_push ask "$c"
  done
  for c in 'git status' 'ls -la' 'cargo test' 'cargo clippy --all-targets -- -D warnings' 'echo pushing the button' 'npm run push' \
    'git commit -m "mise a jour du gitignore"' 'git log --oneline' 'git pull origin v1' 'git fetch --all' 'gitpush' \
    'echo upstream' 'git diff HEAD~1'; do
    verifier_push rien "$c"
  done
  # Un « push » dans la description seulement ; pas de commande ; JSON illisible.
  ENTREE='{"tool_name":"Bash","tool_input":{"command":"ls","description":"git push plus tard"}}'; lancer controle-push.sh
  [ -z "$SORTIE" ] || fail "controle-push : la description ne compte pas : $SORTIE"
  ENTREE='{"tool_name":"Bash","tool_input":{}}'; lancer controle-push.sh
  [ -z "$SORTIE" ] && [ "$CODE" = 0 ] || fail "controle-push : pas de commande : $SORTIE"
  ENTREE='git push origin v1'; lancer controle-push.sh
  contient "$SORTIE" '"permissionDecision":"ask"' "controle-push : texte brut (JSON illisible)"
  ENTREE=''; lancer controle-push.sh
  [ -z "$SORTIE" ] && [ "$CODE" = 0 ] || fail "controle-push : entrée vide"
  ok "25 commandes jugées comme attendu, sortie 0 partout"

  # -------------------------------------------------------------- controle-web
  etape "Hooks : controle-web.sh (D7 : un domaine hors liste demande un clic)"
  local url hote_attendu
  verifier_web() {  # verifier_web <ask|rien> <url> [hôte cité dans la raison]
    attendu="$1"; url="$2"; hote_attendu="${3:-}"
    json="$(jq -nc --arg u "$url" '{hook_event_name: "PreToolUse", tool_name: "WebFetch", tool_input: {url: $u, prompt: "résume"}}')"
    ENTREE="$json"; lancer controle-web.sh
    [ "$CODE" = 0 ] || fail "controle-web « $url » : code $CODE"
    if [ "$attendu" = ask ]; then
      [ -n "$SORTIE" ] || fail "controle-web : « $url » devrait demander un clic"
      [ "$(jq -r '.hookSpecificOutput.permissionDecision' <<< "$SORTIE")" = ask ] || fail "controle-web « $url » : pas « ask » : $SORTIE"
      [ "$(jq -r '.hookSpecificOutput.hookEventName' <<< "$SORTIE")" = PreToolUse ] || fail "controle-web « $url » : hookEventName : $SORTIE"
      [ -n "$(jq -r '.hookSpecificOutput.permissionDecisionReason // empty' <<< "$SORTIE")" ] || fail "controle-web « $url » : raison manquante"
      if [ -n "$hote_attendu" ]; then contient "$SORTIE" "« $hote_attendu »" "controle-web « $url » : l'hôte cité"; fi
    else
      [ -z "$SORTIE" ] || fail "controle-web : « $url » devrait passer sans rien dire, a dit : $SORTIE"
    fi
  }
  for url in 'https://github.com/moreauremi/dashu' 'https://docs.rs/serde/latest/serde/' 'https://code.claude.com/docs/en/hooks' \
    'https://crates.io/crates/jq' 'https://doc.rust-lang.org/std/' 'https://raw.githubusercontent.com/moreauremi/dashu/v1/README.md' \
    'https://api.github.com/meta' 'https://GITHUB.COM./x' 'https://github.com:443/x' 'https://user:mot@github.com/x' \
    'http://platform.claude.com/docs?x=1#a' 'https://support.claude.com' 'https://docs.github.com/en/rest'; do
    verifier_web rien "$url"
  done
  verifier_web ask 'https://github.com.evil.net/x' github.com.evil.net
  verifier_web ask 'https://evil.net/github.com' evil.net
  verifier_web ask 'https://github.com@evil.net/' evil.net
  verifier_web ask 'https://github.com:mot@evil.net:8443/x' evil.net
  verifier_web ask 'https://evil.net?u=https://github.com' evil.net
  verifier_web ask 'https://evil.net#@github.com/' evil.net
  verifier_web ask 'https://evil.net\@github.com/' evil.net
  verifier_web ask 'https://notgithub.com/' notgithub.com
  verifier_web ask 'https://githubusercontent.com/x' githubusercontent.com
  verifier_web ask 'https://EVIL.NET./x' evil.net
  verifier_web ask 'https://example.org/page' example.org
  verifier_web ask 'https://93.184.216.34/x' 93.184.216.34
  verifier_web ask 'ftp://github.com/x'
  verifier_web ask 'github.com/x'
  verifier_web ask 'https://[::1]/x'
  verifier_web ask 'https://git hub.com/x'
  verifier_web ask 'https://github..com/x'
  verifier_web ask ''
  ENTREE='{"tool_name":"WebFetch","tool_input":{}}'; lancer controle-web.sh
  contient "$SORTIE" '"permissionDecision":"ask"' "controle-web : pas d'URL"
  ENTREE='pas du json'; lancer controle-web.sh
  [ "$CODE" = 0 ] || fail "controle-web : entrée illisible : code $CODE"
  contient "$SORTIE" '"permissionDecision":"ask"' "controle-web : JSON illisible"
  ok "13 URL de la liste passent, hôtes étrangers et pièges demandent un clic, sortie 0 partout"

  # -------------------------------------------------------------- barre d'état, alerte, gardien
  etape "Hooks : memoire-statusline.sh, alerte à 95 % et 98 %, memoire-gardien.sh"
  nouveau_profil barre
  local now r5 r7 json_barre
  now="$(maintenant)"
  r5=$((now + 3600)); r7=$((now + 3 * 86400))
  barre() {  # barre <% 5 h> <% 7 j> <% contexte>
    jq -nc --argjson p5 "$1" --argjson p7 "$2" --argjson c "$3" --argjson r5 "$r5" --argjson r7 "$r7" \
      '{model: {display_name: "Essai"}, context_window: {used_percentage: $c}, rate_limits: {five_hour: {used_percentage: $p5, resets_at: $r5}, seven_day: {used_percentage: $p7, resets_at: $r7}}}'
  }
  ENTREE="$(barre 50 10 45)"; lancer memoire-statusline.sh
  [ "$CODE" = 0 ] || fail "barre : code $CODE"
  contient "$SORTIE" "compte1 · 5 h 50 % · 7 j 10 % (rythme " "barre"
  contient "$SORTIE" " %) · ctx 45 %" "barre"
  absent "$SORTIE" "ALERTE" "barre à 50 %"
  [ ! -e "$PROFIL/memoire/memoire-alerte.txt" ] || fail "barre à 50 % : alerte présente"
  grep -q 'rate_limits=oui' "$PROFIL/memoire/barre-vue.txt" || fail "barre-vue.txt : $(cat "$PROFIL/memoire/barre-vue.txt" 2> /dev/null)"
  [ -s "$PROFIL/memoire/quota-compte1.json" ] || fail "cache du quota absent"
  jq -e '.five_hour.pourcentage == 50 and .seven_day.pourcentage == 10 and .compte == "compte1"' "$PROFIL/memoire/quota-compte1.json" > /dev/null || fail "cache du quota : $(cat "$PROFIL/memoire/quota-compte1.json")"
  attendre_requetes '"methode": "POST", "chemin": "/api/quota"' 1 || fail "le relevé n'est pas parti : $(cat "$SERVICE/requetes.jsonl")"
  attendre_requetes '"methode": "GET", "chemin": "/api/quota"' 1 || fail "l'état du quota n'est pas lu"
  local corps
  corps="$SERVICE/$(dernier_corps '"methode": "POST", "chemin": "/api/quota"')"
  [ "$(jq -c '[.[] | [.compte, .fenetre, (.pourcentage | floor)]]' "$corps")" = '[["compte1","five_hour",50],["compte1","seven_day",10]]' ] || fail "corps du relevé : $(cat "$corps")"
  jq -e '[.[] | select(.resets_at > 0)] | length == 2' "$corps" > /dev/null || fail "resets_at manquant : $(cat "$corps")"
  [ "$(nb_requetes '"auth": false')" -eq "$refus_avant" ] || fail "une requête sans bon jeton est partie"
  for i in $(seq 1 50); do [ -s "$PROFIL/memoire/cache-etat.json" ] && break; sleep 0.2; done
  [ -s "$PROFIL/memoire/cache-etat.json" ] || fail "cache-etat.json absent"
  ok "ligne, trace, cache, envoi du relevé (compte conseillé gardé)"

  # Au plus une fois par minute.
  ENTREE="$(barre 96 10 45)"; lancer memoire-statusline.sh
  sleep 1
  [ "$(nb_requetes '"methode": "POST", "chemin": "/api/quota"')" = 1 ] || fail "deuxième envoi dans la minute : $(cat "$SERVICE/requetes.jsonl")"
  contient "$SORTIE" "ALERTE 5 h à 96 %, prépare-toi" "alerte 95 %"
  [ -s "$PROFIL/memoire/memoire-alerte.txt" ] || fail "alerte à 96 % : fichier absent"
  local alerte
  alerte="$(cat "$PROFIL/memoire/memoire-alerte.txt")"
  contient "$alerte" "[Gardien de quota] compte1 : fenêtre de 5 h à 96 %" "alerte 95 %"
  contient "$alerte" "À 98 % : dis-lui « bascule maintenant vers compte2 »" "alerte 95 %"
  contient "$alerte" "Ne lance plus de sous-agent lourd." "alerte 95 %"
  lancer memoire-gardien.sh
  [ "$SORTIE" = "$alerte" ] || fail "gardien : « $SORTIE » au lieu de « $alerte »"
  ok "une seule requête par minute, alerte à 96 %, gardien"

  ENTREE="$(barre 98.4 10 45)"; lancer memoire-statusline.sh
  contient "$SORTIE" "ALERTE 5 h à 98 % → bascule vers compte2" "alerte 98 %"
  alerte="$(cat "$PROFIL/memoire/memoire-alerte.txt")"
  contient "$alerte" "à 98 % (remise à zéro" "alerte 98 %"
  contient "$alerte" "Préviens Rémi tout de suite, avant de continuer, et dis-lui « bascule maintenant vers compte2 »." "alerte 98 %"
  absent "$alerte" "À 98 % : dis-lui" "alerte 98 % : plus de conditionnel"
  lancer memoire-gardien.sh
  contient "$SORTIE" "bascule maintenant vers compte2" "gardien à 98 %"
  ok "alerte à 98 %"

  # La fenêtre de 7 jours peut donner l'alerte aussi, et le lissage s'ajoute.
  ENTREE="$(barre 20 96.5 45)"; lancer memoire-statusline.sh
  contient "$SORTIE" "ALERTE 7 j à 97 %" "alerte sur 7 j"
  contient "$(cat "$PROFIL/memoire/memoire-alerte.txt")" "fenêtre de 7 j à 97 %" "alerte sur 7 j"
  contient "$(cat "$PROFIL/memoire/memoire-alerte.txt")" "[Lissage] compte1 en avance de " "lissage"
  ENTREE="$(barre 40 20 45)"; lancer memoire-statusline.sh
  absent "$SORTIE" "ALERTE" "retour à la normale"
  [ ! -e "$PROFIL/memoire/memoire-alerte.txt" ] || fail "alerte encore là après retour sous 95 %"
  lancer memoire-gardien.sh
  [ -z "$SORTIE" ] || fail "gardien sans alerte : « $SORTIE »"
  ok "alerte sur 7 j, lissage, retour à la normale"

  # Session sans rate_limits : le dernier relevé connu sert encore ; entrée vide ou illisible : pas d'erreur.
  ENTREE='{"model":{"display_name":"Essai"},"context_window":{"used_percentage":12}}'; lancer memoire-statusline.sh
  contient "$SORTIE" "compte1 · 5 h 40 % · 7 j 20 %" "dernier relevé conservé"
  contient "$SORTIE" "ctx 12 %" "contexte seul"
  ENTREE=''; lancer memoire-statusline.sh
  [ "$CODE" = 0 ] || fail "barre : entrée vide : code $CODE"
  contient "$SORTIE" "compte1" "entrée vide"
  ENTREE='{pas du json'; lancer memoire-statusline.sh
  [ "$CODE" = 0 ] || fail "barre : JSON illisible : code $CODE"
  contient "$SORTIE" "compte1" "JSON illisible"
  nouveau_profil neuf
  ENTREE='{}'; lancer memoire-statusline.sh
  contient "$SORTIE" "compte1 · quota en attente" "aucun relevé"
  grep -q 'rate_limits=non' "$PROFIL/memoire/barre-vue.txt" || fail "barre-vue.txt sans rate_limits"
  ok "barre sans relevé, entrée vide ou illisible"

  # -------------------------------------------------------------- relevé manuel
  etape "Hooks : memoire-releve.sh"
  nouveau_profil releve compte2
  local nb_avant
  nb_avant="$(nb_requetes '"methode": "POST", "chemin": "/api/quota"')"
  lancer memoire-releve.sh --cinq 95.5 --cinq-reset "$(iso $((now + 7200)))" --sept 30 --sept-reset "$(iso $((now + 5 * 86400)))"
  [ "$CODE" = 0 ] || fail "releve : code $CODE : $(cat "$TMP/stderr")"
  contient "$SORTIE" "compte2 · 5 h 96 % · 7 j 30 % (rythme " "releve"
  contient "$SORTIE" "ALERTE 5 h à 96 %, prépare-toi" "releve"
  contient "$(cat "$PROFIL/memoire/memoire-alerte.txt")" "[Gardien de quota] compte2 : fenêtre de 5 h à 96 %" "releve : alerte"
  contient "$(cat "$PROFIL/memoire/memoire-alerte.txt")" "vers compte1" "releve : bascule vers l'autre compte"
  # L'envoi est fait avant la fin de la commande (pas de poll : le bac à sable tuerait un processus détaché).
  [ "$(nb_requetes '"methode": "POST", "chemin": "/api/quota"')" -eq $((nb_avant + 1)) ] || fail "releve : l'envoi n'est pas fini à la sortie : $(cat "$SERVICE/requetes.jsonl")"
  corps="$SERVICE/$(dernier_corps '"methode": "POST", "chemin": "/api/quota"')"
  [ "$(jq -c '[.[] | [.compte, .fenetre, (.pourcentage * 10 | round)]]' "$corps")" = '[["compte2","five_hour",955],["compte2","seven_day",300]]' ] || fail "releve : corps : $(cat "$corps")"
  lancer memoire-releve.sh --cinq 99 --cinq-reset "$(iso $((now + 7200)))"
  contient "$SORTIE" "ALERTE 5 h à 99 % → bascule vers compte1" "releve : 99 %"
  contient "$SORTIE" "7 j 30 %" "releve : fenêtre de 7 j gardée"
  lancer memoire-releve.sh --cinq 99 --cinq-reset pas-une-date
  [ "$CODE" = 0 ] || fail "releve : date illisible : code $CODE"
  lancer memoire-releve.sh --truc 3
  [ "$CODE" = 2 ] || fail "releve : option inconnue : code $CODE"
  lancer memoire-releve.sh --cinq
  [ "$CODE" = 2 ] || fail "releve : option sans valeur : code $CODE"
  ok "relevé manuel : alerte, envoi avant la sortie, mauvais appels refusés"

  # -------------------------------------------------------------- runs
  etape "Hooks : memoire-run.sh (secrets, jetons, file d'attente)"
  nouveau_profil runs
  local S_MEM S_MEM2 S_GHP S_PAT S_ANT S_DASHU debut_t fin_t transcription
  S_MEM="mem_$(printf '9a8b7c6d%.0s' 1 2 3 4 5 6 7 8)"
  S_MEM2="mem_$(printf 'beef%.0s' 1 2 3 4 5 6 7 8)"
  S_GHP="ghp_$(printf 'Ab3dE%.0s' 1 2 3 4 5 6 7 8)"
  S_PAT="github_pat_11ABCDEFG0abcdefgh_$(printf 'Zy9xW%.0s' 1 2 3 4 5 6)"
  S_ANT="sk-ant-api03-$(printf 'Qq7rS-_%.0s' 1 2 3 4 5 6)"
  S_DASHU="dashu_$(printf 'c0ffee11%.0s' 1 2 3 4)"
  transcription="$TMP/agent-essai.jsonl"
  cat > "$transcription" << EOF
{"type":"user","timestamp":"2026-12-10T10:00:00.000Z","message":{"role":"user","content":"Clé $S_MEM dans le dépôt : explore-le et dis-moi ce que fait X"}}
{"type":"assistant","timestamp":"2026-12-10T10:00:05.000Z","message":{"id":"msg_1","model":"claude-sonnet-5-5","role":"assistant","usage":{"input_tokens":10,"output_tokens":20,"cache_creation_input_tokens":30,"cache_read_input_tokens":40},"content":[{"type":"text","text":"Je lis. $S_GHP puis $S_PAT puis $S_ANT puis $S_DASHU"},{"type":"tool_use","id":"toolu_1","name":"Read","input":{"file_path":"/x"}}]}}
{"type":"assistant","timestamp":"2026-12-10T10:00:06.000Z","message":{"id":"msg_1","model":"claude-sonnet-5-5","role":"assistant","usage":{"input_tokens":10,"output_tokens":20,"cache_creation_input_tokens":30,"cache_read_input_tokens":40},"content":[{"type":"tool_use","id":"toolu_2","name":"Grep","input":{"pattern":"$S_MEM2"}}]}}
{"type":"user","timestamp":"2026-12-10T10:00:07.000Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"toolu_1","content":"ok"}]}}
{"type":"assistant","timestamp":"2026-12-10T10:00:30.000Z","message":{"id":"msg_2","model":"claude-sonnet-5-5","role":"assistant","usage":{"input_tokens":1,"output_tokens":2},"content":[{"type":"text","text":"Fin. Voici une clé : -----BEGIN OPENSSH PRIVATE KEY-----\\nb3BlbnNzaC1rZXktdjEAAAAA+/==\\nAAAA\\n-----END OPENSSH PRIVATE KEY-----\\nvoilà, bonne journée"}]}}
EOF
  debut_t="$(date -u -d 2026-12-10T10:00:00Z +%s)"
  fin_t="$(date -u -d 2026-12-10T10:00:30Z +%s)"
  ENTREE="$(jq -nc --arg t "$transcription" '{hook_event_name: "SubagentStop", agent_id: "def456", agent_type: "Explore", agent_transcript_path: $t, last_assistant_message: "Fin.", effort: {level: "high"}}')"
  nb_avant="$(nb_requetes '"methode": "POST", "chemin": "/api/runs"')"
  lancer memoire-run.sh
  [ "$CODE" = 0 ] || fail "run : code $CODE"
  [ "$(nb_requetes '"methode": "POST", "chemin": "/api/runs"')" -eq $((nb_avant + 1)) ] || fail "run : pas de dépôt : $(cat "$SERVICE/requetes.jsonl")"
  grep -F '"chemin": "/api/runs"' "$SERVICE/requetes.jsonl" | tail -n 1 | grep -qF '"type": "application/x-ndjson"' || fail "run : Content-Type"
  grep -F '"chemin": "/api/runs"' "$SERVICE/requetes.jsonl" | tail -n 1 | grep -qF '"auth": true' || fail "run : jeton refusé"
  corps="$SERVICE/$(dernier_corps '"methode": "POST", "chemin": "/api/runs"')"
  local meta
  meta="$(head -n 1 "$corps")"
  [ "$(jq -r '.memoire_run.compte' <<< "$meta")" = compte1 ] || fail "run : compte : $meta"
  [ "$(jq -r '.memoire_run.agent_type' <<< "$meta")" = Explore ] || fail "run : agent_type : $meta"
  [ "$(jq -r '.memoire_run.modele' <<< "$meta")" = claude-sonnet-5-5 ] || fail "run : modèle : $meta"
  [ "$(jq -r '.memoire_run.effort' <<< "$meta")" = high ] || fail "run : effort : $meta"
  [ "$(jq -r '.memoire_run.statut' <<< "$meta")" = ok ] || fail "run : statut : $meta"
  [ "$(jq -r '.memoire_run.tokens' <<< "$meta")" = 103 ] || fail "run : tokens (100 + 3, le message répété compté une fois) : $meta"
  [ "$(jq -r '.memoire_run.outils' <<< "$meta")" = 2 ] || fail "run : outils : $meta"
  [ "$(jq -r '.memoire_run.debut' <<< "$meta")" = "$debut_t" ] || fail "run : début : $meta (attendu $debut_t)"
  [ "$(jq -r '.memoire_run.fin' <<< "$meta")" = "$fin_t" ] || fail "run : fin : $meta (attendu $fin_t)"
  contient "$(jq -r '.memoire_run.titre' <<< "$meta")" "Clé [secret retiré] dans le dépôt" "run : titre sans secret"
  [ "$(jq -c . "$corps" | wc -l)" -eq 6 ] || fail "run : 1 ligne de méta + 5 de transcription, reçu : $(wc -l < "$corps") lignes"
  local secret
  for secret in "$S_MEM" "$S_MEM2" "$S_GHP" "$S_PAT" "$S_ANT" "$S_DASHU" "${S_MEM#mem_}" "${S_GHP#ghp_}" "b3BlbnNzaC1rZXktdjEAAAAA" "BEGIN OPENSSH" "END OPENSSH" "$TOKEN" "$TOKEN_ENTREE"; do
    ! grep -qF -- "$secret" "$corps" || fail "run : un secret est arrivé au service : ${secret:0:12}…"
  done
  [ "$(grep -o '\[secret retiré\]' "$corps" | wc -l)" -ge 8 ] || fail "run : « [secret retiré] » attendu au moins 8 fois, vu $(grep -o '\[secret retiré\]' "$corps" | wc -l)"
  grep -qF 'voilà, bonne journée' "$corps" || fail "run : le texte autour d'un bloc PEM a disparu"
  [ -z "$(find "$PROFIL/memoire/a-envoyer" -name '*.jsonl*' 2> /dev/null)" ] || fail "run : la file n'est pas vide : $(ls "$PROFIL/memoire/a-envoyer")"
  ok "run : méta, tokens (message répété compté une fois), outils, titre ; 13 secrets absents du dépôt"

  # Sans transcription : le dernier message sert de rapport (et il est filtré aussi).
  ENTREE="$(jq -nc --arg m "Rapport : la clé $S_MEM est dans X" '{hook_event_name: "SubagentStop", agent_type: "Plan", last_assistant_message: $m}')"
  lancer memoire-run.sh
  corps="$SERVICE/$(dernier_corps '"methode": "POST", "chemin": "/api/runs"')"
  [ "$(wc -l < "$corps")" -eq 2 ] || fail "run sans transcription : 2 lignes attendues"
  [ "$(head -n 1 "$corps" | jq -r '.memoire_run.statut + " " + .memoire_run.titre')" = "ok Plan" ] || fail "run sans transcription : $(head -n 1 "$corps")"
  ! grep -qF -- "$S_MEM" "$corps" || fail "run sans transcription : secret envoyé"
  contient "$(tail -n 1 "$corps")" "Rapport : la clé [secret retiré] est dans X" "run sans transcription"
  # Événement de la conversation principale : ni type d'agent ni transcription, rien à envoyer.
  nb_avant="$(nb_requetes '"methode": "POST", "chemin": "/api/runs"')"
  ENTREE='{"hook_event_name":"SubagentStop","agent_type":"","last_assistant_message":"ok"}'; lancer memoire-run.sh
  [ "$CODE" = 0 ] && [ "$(nb_requetes '"methode": "POST", "chemin": "/api/runs"')" -eq "$nb_avant" ] || fail "run : un agent interne ne doit rien envoyer"
  ENTREE='pas du json'; lancer memoire-run.sh
  [ "$CODE" = 0 ] || fail "run : entrée illisible : code $CODE"
  ok "run sans transcription, agent interne, entrée illisible"

  etape "Hooks : file d'attente des runs (panne, 20 dépôts, 7 jours, refus définitif)"
  nouveau_profil file
  local file_dir="$PROFIL/memoire/a-envoyer" k
  touch "$SERVICE/panne"
  local entree_file
  entree_file="$(jq -nc --arg t "$transcription" '{agent_type: "Explore", agent_transcript_path: $t, last_assistant_message: "Fin."}')"
  lancer_run() { ENTREE="$entree_file"; lancer memoire-run.sh; }   # lancer vide ENTREE à chaque appel
  lancer_run
  [ "$CODE" = 0 ] || fail "file : code $CODE pendant la panne"
  [ "$(find "$file_dir" -name '*.jsonl' | wc -l)" -eq 1 ] || fail "file : le dépôt doit rester dans la file pendant la panne"
  grep -q 'HTTP 503' "$PROFIL/memoire/erreurs.log" || fail "file : panne non journalisée"
  rm -f "$SERVICE/panne"
  nb_avant="$(nb_requetes '"methode": "POST", "chemin": "/api/runs"')"
  lancer_run
  [ "$(nb_requetes '"methode": "POST", "chemin": "/api/runs"')" -eq $((nb_avant + 2)) ] || fail "file : les deux dépôts devaient partir (réessai du premier)"
  [ "$(find "$file_dir" -name '*.jsonl*' | wc -l)" -eq 0 ] || fail "file : doit être vide après réessai"
  # Plafonds : 25 anciens dépôts, un vieux de 9 jours, pendant une panne.
  touch "$SERVICE/panne"
  for k in $(seq 1 25); do printf '{"memoire_run":{"compte":"compte1"}}\n' > "$file_dir/$(printf '%010d' "$k")-aa.jsonl"; done
  printf '{"memoire_run":{"compte":"compte1"}}\n' > "$file_dir/0000000099-vieux.jsonl"
  touch -d '9 days ago' "$file_dir/0000000099-vieux.jsonl"
  lancer_run
  [ "$(find "$file_dir" -name '*.jsonl' | wc -l)" -eq 20 ] || fail "file : 20 dépôts au plus, vu $(find "$file_dir" -name '*.jsonl' | wc -l)"
  [ ! -e "$file_dir/0000000099-vieux.jsonl" ] || fail "file : le dépôt de 9 jours doit partir"
  [ ! -e "$file_dir/0000000001-aa.jsonl" ] || fail "file : les plus anciens partent d'abord"
  ls "$file_dir" | grep -q '^1' || fail "file : le dépôt le plus récent doit rester"
  rm -f "$SERVICE/panne"
  # Refus définitif (400) : le dépôt part de la file.
  rm -f "$file_dir"/*
  touch "$SERVICE/refus400"
  lancer_run
  [ "$(find "$file_dir" -name '*.jsonl*' | wc -l)" -eq 0 ] || fail "file : un refus 400 ne se réessaie pas"
  grep -q 'refusé HTTP 400' "$PROFIL/memoire/erreurs.log" || fail "file : refus non journalisé"
  rm -f "$SERVICE/refus400"
  # Jeton absent : le dépôt reste, le hook sort à 0.
  creds_ok="$CREDS"; CREDS="$TMP/vide"
  lancer_run
  [ "$CODE" = 0 ] && [ "$(find "$file_dir" -name '*.jsonl' | wc -l)" -eq 1 ] || fail "file : jeton absent"
  CREDS="$creds_ok"
  ok "file : panne, réessai, 20 dépôts, 7 jours, refus 400, jeton absent"

  # -------------------------------------------------------------- aucun jeton visible
  etape "Hooks : aucun jeton dans les arguments, l'environnement, les sorties ni les fichiers d'état"
  [ -s "$TMP/curl-arguments.log" ] || fail "le faux curl n'a rien noté (il n'est pas sur le PATH ?)"
  grep -q -- '--config -' "$TMP/curl-arguments.log" || fail "curl doit lire sa configuration sur l'entrée standard : $(head -n 3 "$TMP/curl-arguments.log")"
  ! grep -qE 'mem_|Bearer|Authorization' "$TMP/curl-arguments.log" || fail "un jeton ou un en-tête figure dans les arguments de curl : $(grep -E 'mem_|Bearer|Authorization' "$TMP/curl-arguments.log" | head -n 2)"
  [ -s "$TMP/curl-environnement.log" ] || fail "le faux curl n'a rien noté de l'environnement"
  ! grep -qvx '0' "$TMP/curl-environnement.log" || fail "un jeton figure dans l'environnement d'un processus"
  ! grep -rqF -- "$TOKEN" "$TMP/sorties" "$TMP/profils" || fail "le jeton figure dans une sortie ou un fichier d'état : $(grep -rlF -- "$TOKEN" "$TMP/sorties" "$TMP/profils" | head -n 3)"
  ! grep -rqF -- "$TOKEN_ENTREE" "$TMP/sorties" "$TMP/profils" || fail "le jeton du MCP figure dans une sortie ou un fichier d'état"
  ! grep -rqE 'mem_[0-9a-fA-F]{16}' "$TMP/sorties" "$TMP/profils" || fail "un « mem_… » figure dans une sortie ou un fichier d'état"
  ok "$(wc -l < "$TMP/curl-arguments.log") appels de curl : arguments, environnement, sorties et état sans jeton"
}

# ====================================================================
# Aides communes aux sections « scripts du serveur »
# ====================================================================

# Dossiers temporaires créés par nouveau_tmp, effacés à la sortie.
DOSSIERS_TMP=()
nettoyer_tout() {
  local d
  for d in "${DOSSIERS_TMP[@]}"; do rm -rf "$d"; done
}
trap nettoyer_tout EXIT
nouveau_tmp() {
  local d
  d="$(mktemp -d "${TMPDIR:-/tmp}/atelier-test.XXXXXX")"
  DOSSIERS_TMP+=("$d")
  printf '%s' "$d"
}

EST_ROOT=""
[ "$(id -u)" -eq 0 ] && EST_ROOT=1
LINUX=""
[ "$(uname -s)" = Linux ] && LINUX=1
REAL_ID="$(command -v id)"
REAL_INSTALL="$(command -v install)"

# Résultat de la dernière commande lancée par executer().
SORTIE="" CODE=0
executer() {
  CODE=0
  SORTIE="$("$@" 2>&1)" || CODE=$?
}
attendu_code() { # attendu_code <code> <libellé>
  [ "$CODE" = "$1" ] || fail "$2 : code $CODE au lieu de $1 : $SORTIE"
}

# Une commande manque : la section est sautée, et dite sautée (en CI, c'est un échec).
besoin() { # besoin <commande> <section> : 0 si elle existe
  command -v "$1" > /dev/null 2>&1 && return 0
  [ -z "${CI:-}" ] || fail "$1 est nécessaire à la section $2 (CI)"
  echo "  $1 absent : section $2 sautée"
  return 1
}

# Ce poste n'est pas root : de faux id, chown et install (sans -o ni -g) dans
# le dossier donné, à mettre en tête du PATH, laissent tourner la logique des
# scripts de root. Les droits et les propriétaires ne sont alors pas vérifiés.
faux_root() { # faux_root <dossier>
  [ -z "$EST_ROOT" ] || return 0
  cat > "$1/id" << EOF
#!/usr/bin/env bash
if [ "\${1:-}" = -u ] && [ \$# -eq 1 ]; then echo 0; else exec "$REAL_ID" "\$@"; fi
EOF
  printf '#!/usr/bin/env bash\nexit 0\n' > "$1/chown"
  cat > "$1/install" << EOF
#!/usr/bin/env bash
a=()
while [ \$# -gt 0 ]; do
  case "\$1" in -o | -g) shift 2 ;; *) a+=("\$1"); shift ;; esac
done
"$REAL_INSTALL" "\${a[@]}" && exit 0
# Git Bash refuse certains chmod (« install -d -m 700 ») : nouvel essai sans -m.
b=()
set -- "\${a[@]}"
while [ \$# -gt 0 ]; do
  case "\$1" in -m) shift 2 ;; *) b+=("\$1"); shift ;; esac
done
exec "$REAL_INSTALL" "\${b[@]}"
EOF
  chmod +x "$1/id" "$1/chown" "$1/install"
}
# flock manque sous Git Bash : un faux qui réussit.
faux_flock() { # faux_flock <dossier>
  command -v flock > /dev/null 2>&1 && return 0
  printf '#!/usr/bin/env bash\nexit 0\n' > "$1/flock"
  chmod +x "$1/flock"
}
# Le script d'origine si on est root ; sinon une copie dont les lignes données
# (expressions sed) sont modifiées. Écrit le chemin à utiliser.
script_a_tester() { # script_a_tester <source> <copie> [expressions sed…]
  local src="$1" copie="$2" e args=()
  shift 2
  for e in "$@"; do args+=(-e "$e"); done
  if [ -n "$EST_ROOT" ] || [ ${#args[@]} -eq 0 ]; then
    printf '%s' "$src"
  else
    sed "${args[@]}" "$src" > "$copie"
    printf '%s' "$copie"
  fi
}

# ====================================================================
# Section : atelier-statique
# ====================================================================

# Contrôle de managed-settings.json (python : jq manque sous Git Bash).
ecrire_controle_reglages() {
  cat > "$1" << 'PY'
import json, os, sys

fichier, dossier_hooks = sys.argv[1:3]
d = json.load(open(fichier, encoding="utf-8"))
LIB = "/usr/local/lib/atelier/hooks/"
erreurs = []


def exige(cond, message):
    if not cond:
        erreurs.append(message)


def commandes(evenement, matcher):
    sortie = []
    for entree in d.get("hooks", {}).get(evenement, []):
        if entree.get("matcher") == matcher:
            sortie.extend(entree.get("hooks", []))
    return sortie


attendus = [
    ("SessionStart", "startup|resume|clear|compact", "memoire-contexte.sh", False),
    ("UserPromptSubmit", None, "memoire-gardien.sh", False),
    ("SubagentStop", None, "memoire-run.sh", True),
    ("PreToolUse", "Bash", "controle-push.sh", False),
    ("PreToolUse", "WebFetch", "controle-web.sh", False),
]
vus = []
for evenement, matcher, script, asynchrone in attendus:
    hooks = commandes(evenement, matcher)
    exige(len(hooks) == 1, "%s (%s) : un seul hook attendu, %d vus" % (evenement, matcher, len(hooks)))
    for h in hooks:
        exige(h.get("type") == "command", "%s : type command" % evenement)
        exige(h.get("command") == LIB + script, "%s : commande %r au lieu de %s%s" % (evenement, h.get("command"), LIB, script))
        exige(bool(h.get("async", False)) == asynchrone, "%s : async doit valoir %s" % (evenement, asynchrone))
        vus.append(h.get("command"))
sl = d.get("statusLine", {})
exige(sl.get("type") == "command" and sl.get("command") == LIB + "memoire-statusline.sh", "statusLine : %r" % sl)
vus.append(sl.get("command"))

# Rien d'autre que ces six commandes, toutes par chemin absolu, toutes présentes.
tous = [h.get("command") for liste in d.get("hooks", {}).values() for e in liste for h in e.get("hooks", [])]
tous.append(sl.get("command"))
exige(len(tous) == 6 and sorted(tous) == sorted(vus), "six commandes de hook attendues, vues : %r" % tous)
for c in tous:
    exige(isinstance(c, str) and c.startswith(LIB) and "/" not in c[len(LIB):], "chemin de hook inattendu : %r" % c)
    if isinstance(c, str):
        exige(os.path.isfile(os.path.join(dossier_hooks, c[len(LIB):])), "le hook %s n'existe pas dans deploy/atelier/hooks" % c)

attendu = sorted(["git push *", "atelier-dashu *", "atelier-memoire *", "atelier-portfolio *"])
exclues = d.get("sandbox", {}).get("excludedCommands")
exige(isinstance(exclues, list) and sorted(exclues) == attendu and len(exclues) == 4, "excludedCommands : %r" % exclues)
p = d.get("permissions", {})
exige(p.get("disableBypassPermissionsMode") == "disable", "permissions.disableBypassPermissionsMode")
exige(d.get("allowManagedPermissionRulesOnly") is True, "allowManagedPermissionRulesOnly")
exige(d.get("allowManagedHooksOnly") is True, "allowManagedHooksOnly")
exige("Bash(git push *)" in p.get("ask", []), "Bash(git push *) doit être en « ask »")
exige("Bash(git push *)" not in p.get("allow", []), "Bash(git push *) ne doit pas être en « allow »")
exige(d.get("sandbox", {}).get("allowUnsandboxedCommands") is False, "sandbox.allowUnsandboxedCommands doit valoir false")

if erreurs:
    for e in erreurs:
        print("ERREUR : " + e)
    sys.exit(1)
print("ok")
PY
}

section_atelier_statique() {
  local f s PY T lignes
  etape "Atelier, statique : syntaxe, bits d'exécution, réglages imposés"
  local SCRIPTS=()
  for f in deploy/atelier/* deploy/atelier/hooks/*; do
    [ -f "$f" ] || continue
    s="$(head -n 1 "$f")"
    case "$s" in '#!'*) SCRIPTS+=("$f") ;; esac
  done
  [ ${#SCRIPTS[@]} -ge 20 ] || fail "trop peu de scripts trouvés dans deploy/atelier (${#SCRIPTS[@]})"
  for f in "${SCRIPTS[@]}"; do
    bash -n "$f" || fail "$f : erreur de syntaxe"
    if git rev-parse --git-dir > /dev/null 2>&1; then
      [ "$(git ls-files -s "$f" | cut -c1-6)" = 100755 ] ||
        fail "$f n'est pas exécutable dans git (git update-index --chmod=+x)"
    fi
  done
  ok "${#SCRIPTS[@]} scripts : syntaxe et bit d'exécution"
  if command -v shellcheck > /dev/null 2>&1; then
    # SC1091 : fichiers sourcés suivis à la main ; SC2016 : les $ de scripts envoyés à sh -c.
    shellcheck -x -e SC1091 -s bash "${SCRIPTS[@]}" || fail "shellcheck"
    ok "shellcheck"
  else
    echo "  (shellcheck absent : ignoré)"
  fi

  PY="$(trouver_python)" || {
    [ -z "${CI:-}" ] || fail "python3 est nécessaire (CI)"
    echo "  python absent : contrôle de managed-settings.json sauté"
    return 0
  }
  T="$(nouveau_tmp)"
  ecrire_controle_reglages "$T/controle.py"
  lignes="$("$PY" -I "$T/controle.py" deploy/atelier/managed-settings.json deploy/atelier/hooks 2>&1)" ||
    fail "managed-settings.json : $lignes"
  ok "managed-settings.json : JSON valide, six hooks (chemins absolus, scripts présents), excludedCommands, réglages imposés, git push en « ask »"
}

# ====================================================================
# Section : atelier-commandes
# ====================================================================

section_atelier_commandes() {
  local T FAUX n a L k
  etape "Commandes : atelier-dashu, atelier-memoire, atelier-portfolio (faux ssh)"
  T="$(nouveau_tmp)"
  FAUX="$T/bin"
  mkdir -p "$FAUX" "$T/cles"
  # Le faux ssh note chaque argument, un par ligne, et réussit.
  cat > "$FAUX/ssh" << 'EOF'
#!/usr/bin/env bash
{ echo APPEL; for a in "$@"; do printf '%s\n' "$a"; done; } >> "$(dirname "$0")/appels.log"
exit 0
EOF
  chmod +x "$FAUX/ssh"
  # Les scripts fixent /usr/bin/ssh, la clé et known_hosts en chemins absolus, et
  # ne lisent aucune variable : on les teste par une copie où ces trois chemins
  # sont remplacés (sed), jamais en ajoutant un point d'entrée qui affaiblirait
  # la commande en production.
  for n in atelier-dashu atelier-memoire atelier-portfolio; do
    sed -e "s#/usr/bin/ssh#$FAUX/ssh#" -e "s#^CLE=/home/atelier/.ssh/#CLE=$T/cles/#" \
      -e "s#UserKnownHostsFile=/home/atelier/.ssh/known_hosts#UserKnownHostsFile=$T/known_hosts#" \
      "deploy/atelier/$n" > "$T/$n"
    ! grep -E '^[^#]*(/usr/bin/ssh|/home/atelier)' "$T/$n" > /dev/null || fail "$n : chemin absolu non remplacé dans la copie de test"
  done
  : > "$T/cles/atelier-dashu-admin"
  : > "$T/cles/atelier-memoire-admin"
  : > "$T/cles/atelier-portfolio"

  refuse() { # refuse <script> [arguments…]
    : > "$FAUX/appels.log"
    executer bash "$T/$1" "${@:2}"
    [ "$CODE" = 2 ] || fail "$1 « ${*:2} » : refus attendu (code 2), code $CODE : $SORTIE"
    [ ! -s "$FAUX/appels.log" ] || fail "$1 « ${*:2} » : un ssh a été lancé malgré le refus"
  }
  accepte() { # accepte <script> <envoi attendu> <hôte> <utilisateur> [arguments…]
    local s="$1" envoi="$2" hote="$3" util="$4"
    shift 4
    : > "$FAUX/appels.log"
    executer bash "$T/$s" "$@"
    [ "$CODE" = 0 ] || fail "$s « $* » : accepté attendu, code $CODE : $SORTIE"
    [ "$(grep -c '^APPEL$' "$FAUX/appels.log")" = 1 ] || fail "$s « $* » : un seul ssh attendu"
    mapfile -t L < "$FAUX/appels.log"
    k=${#L[@]}
    [ "${L[k - 1]}" = "$envoi" ] || fail "$s « $* » : le ssh a reçu « ${L[k - 1]} » au lieu de « $envoi »"
    [ "${L[k - 2]}" = "$hote" ] && [ "${L[k - 3]}" = "$util" ] && [ "${L[k - 4]}" = -l ] ||
      fail "$s : hôte ou utilisateur inattendus (${L[k - 3]}@${L[k - 2]})"
    for a in BatchMode=yes StrictHostKeyChecking=yes IdentitiesOnly=yes; do
      grep -qx -- "$a" "$FAUX/appels.log" || fail "$s : option $a absente"
    done
  }

  for n in atelier-dashu atelier-memoire; do
    local hote=dashu
    [ "$n" = atelier-memoire ] && hote=memoire
    # Refus : code 2, aucun ssh.
    refuse "$n" "status; id"
    refuse "$n" "logs 0"
    refuse "$n" "logs 501"
    refuse "$n" "logs 99999"
    refuse "$n" "logs abc"
    refuse "$n" "logs -5"
    refuse "$n" "logs 1 2"
    refuse "$n" "status x"
    refuse "$n" "restart now"
    refuse "$n" "STATUS"
    refuse "$n" "Status"
    refuse "$n" ""
    refuse "$n"
    refuse "$n" epingler
    refuse "$n" jeton
    refuse "$n" restore
    refuse "$n" 'status$(id)'
    refuse "$n" 'status`id`'
    refuse "$n" 'status|id'
    refuse "$n" $'status\nid'
    refuse "$n" status ';' id
    # Les six actions : le faux ssh reçoit exactement l'action.
    for a in status restart update update-status backup; do
      accepte "$n" "$a" "$hote" root "$a"
    done
    accepte "$n" "logs 50" "$hote" root logs
    accepte "$n" "logs 1" "$hote" root logs 1
    accepte "$n" "logs 500" "$hote" root logs 500
    accepte "$n" "logs 7" "$hote" root logs 007
    accepte "$n" "logs 12" "$hote" root "logs  12"
    ok "$n : 21 demandes refusées sans ssh, six actions transmises telles quelles"
  done

  refuse atelier-portfolio
  refuse atelier-portfolio ""
  refuse atelier-portfolio status
  refuse atelier-portfolio ETAT
  refuse atelier-portfolio "etat; id"
  refuse atelier-portfolio etat x
  refuse atelier-portfolio logs
  refuse atelier-portfolio restart
  refuse atelier-portfolio backup
  accepte atelier-portfolio etat portfolio portfolio etat
  ok "atelier-portfolio : seul « etat » passe, lu en lecture seule"
}

# ====================================================================
# Section : atelier-secret
# ====================================================================

# Lance un script avec une entrée standard donnée : lancer_entree <entrée> <commande…>.
lancer_entree() {
  CODE=0
  SORTIE="$(printf '%s\n' "$1" | "${@:2}" 2>&1)" || CODE=$?
}

section_atelier_secret() {
  local T FAUX S DOSSIER TOK TOK2 n v
  etape "atelier-secret : noms, valeurs, entrée, droits"
  T="$(nouveau_tmp)"
  FAUX="$T/bin"
  mkdir -p "$FAUX"
  faux_root "$FAUX"
  DOSSIER="$T/etc/secrets"
  # Le script place /usr/local/... avant le PATH reçu : sans root, une copie sans
  # cette ligne laisse passer les faux outils.
  S="$(script_a_tester deploy/atelier/atelier-secret "$T/atelier-secret" '/^export PATH=/d')"
  [ -n "$EST_ROOT" ] || echo "  (pas root : id, chown et install simulés ; droits et propriétaires non vérifiés ici, ils le sont en CI)"
  TOK="mem_$(printf 'a1b2c3d4%.0s' 1 2 3 4 5 6 7 8)"
  TOK2="mem_$(printf '0f1e2d3c%.0s' 1 2 3 4 5 6 7 8)"
  secret() { # secret <entrée> <paramètres…> : le script, avec l'entrée donnée
    lancer_entree "$1" env PATH="$FAUX:$PATH" ATELIER_SECRETS="$DOSSIER" bash "$S" "${@:2}"
  }

  # Mauvais nom.
  for n in FOO memoire_token MEMOIRE_TOKEN2 MEMOIRE_TOKEN_AUTO2 "MEMOIRE_TOKEN MEMOIRE_TOKEN_AUTO" ""; do
    # shellcheck disable=SC2086 # deux noms voulus pour le cas « deux paramètres »
    secret "$TOK" $n
    attendu_code 2 "nom refusé « $n »"
    [ ! -e "$DOSSIER/$n" ] || fail "un fichier a été écrit pour « $n »"
  done
  secret "$TOK"
  attendu_code 2 "sans nom"
  ok "mauvais nom : refusé, code 2"

  # Mauvaise valeur : jamais écrite, jamais affichée.
  for v in "" "mem_" "mem_$(printf 'a%.0s' $(seq 1 63))" "mem_$(printf 'a%.0s' $(seq 1 65))" \
    "mem_$(printf 'A%.0s' $(seq 1 64))" "mem_$(printf 'g%.0s' $(seq 1 64))" "xmem_$(printf 'a%.0s' $(seq 1 64))" \
    "mem_$(printf 'a%.0s' $(seq 1 64)) " "${TOK}x" "pas un jeton"; do
    secret "$v" MEMOIRE_TOKEN
    attendu_code 2 "valeur refusée"
    ! grep -qF 'mem_' <<< "$SORTIE" || fail "la sortie contient « mem_ » : $SORTIE"
    [ ! -e "$DOSSIER/MEMOIRE_TOKEN" ] || fail "une valeur refusée a été écrite"
  done
  # Entrée vide : rien du tout sur l'entrée standard.
  CODE=0
  SORTIE="$(env PATH="$FAUX:$PATH" ATELIER_SECRETS="$DOSSIER" bash "$S" MEMOIRE_TOKEN 2>&1 < /dev/null)" || CODE=$?
  attendu_code 2 "entrée vide"
  [ ! -e "$DOSSIER/MEMOIRE_TOKEN" ] || fail "une entrée vide a créé un fichier"
  ok "valeurs refusées (63 et 65 caractères, majuscules, hors hexadécimal, espace, vide) : rien d'écrit ni d'affiché"

  # Un terminal : refusé (seulement si `script` fournit un pseudo-terminal).
  if [ -n "$LINUX" ] && command -v script > /dev/null 2>&1; then
    CODE=0
    SORTIE="$(env PATH="$FAUX:$PATH" ATELIER_SECRETS="$DOSSIER" script -qec "bash '$S' MEMOIRE_TOKEN" /dev/null < /dev/null 2>&1)" || CODE=$?
    if grep -q 'jamais au clavier' <<< "$SORTIE"; then
      [ ! -e "$DOSSIER/MEMOIRE_TOKEN" ] || fail "un terminal a créé un fichier"
      ok "terminal refusé (« jamais au clavier »)"
    else
      echo "  (refus du terminal non vérifié : « script » n'a pas fourni de pseudo-terminal ici)"
    fi
  else
    echo "  (refus du terminal : sauté, il faut Linux et la commande « script »)"
  fi

  # Une bonne valeur : fichier, droits, contenu, aucun affichage.
  for n in MEMOIRE_TOKEN MEMOIRE_TOKEN_AUTO; do
    secret "$TOK" "$n"
    attendu_code 0 "$n accepté"
    ! grep -qF 'mem_' <<< "$SORTIE" || fail "la sortie contient « mem_ »"
    printf '%s\n' "$TOK" | cmp -s - "$DOSSIER/$n" || fail "$n : contenu différent du jeton donné"
    if [ -n "$LINUX" ]; then
      [ "$(stat -c %a "$DOSSIER/$n")" = 600 ] || fail "$n : droits $(stat -c %a "$DOSSIER/$n") au lieu de 600"
      [ "$(stat -c %a "$DOSSIER")" = 700 ] || fail "dossier des secrets : droits $(stat -c %a "$DOSSIER") au lieu de 700"
      if [ -n "$EST_ROOT" ]; then
        [ "$(stat -c %U:%G "$DOSSIER/$n")" = root:root ] || fail "$n n'est pas à root"
      fi
    fi
  done
  # Remplacement : le nouveau jeton, aucun fichier temporaire laissé.
  secret "$TOK2" MEMOIRE_TOKEN
  attendu_code 0 "remplacement"
  printf '%s\n' "$TOK2" | cmp -s - "$DOSSIER/MEMOIRE_TOKEN" || fail "le jeton n'a pas été remplacé"
  [ "$(ls -A "$DOSSIER" | wc -l)" -eq 2 ] || fail "fichiers en trop dans le dossier des secrets : $(ls -A "$DOSSIER")"
  ok "jeton rangé (0600 dans un dossier 0700 sous Linux), remplacé sans reste, jamais affiché"
}

# ====================================================================
# Section : memoire-entetes
# ====================================================================

section_memoire_entetes() {
  local T TOK ATTENDU D
  etape "memoire-entetes : JSON d'en-têtes, refus d'un fichier invalide sans l'afficher"
  T="$(nouveau_tmp)"
  D="$T/credentials"
  mkdir -p "$D"
  TOK="mem_$(printf 'a1b2c3d4%.0s' 1 2 3 4 5 6 7 8)"
  entetes() { # entetes <CREDENTIALS_DIRECTORY>
    CODE=0
    SORTIE="$(env -u MEMOIRE_COMPTE CREDENTIALS_DIRECTORY="$1" bash deploy/atelier/memoire-entetes 2>&1)" || CODE=$?
  }
  printf '%s\n' "$TOK" > "$D/MEMOIRE_TOKEN"
  entetes "$D"
  attendu_code 0 "jeton valide"
  ATTENDU="{\"Authorization\":\"Bearer $TOK\"}"
  [ "$SORTIE" = "$ATTENDU" ] || fail "sortie différente du JSON attendu (longueur ${#SORTIE})"
  if PY="$(trouver_python)"; then
    printf '%s' "$SORTIE" | "$PY" -I -c 'import json,sys; d=json.load(sys.stdin); assert list(d)==["Authorization"] and d["Authorization"].startswith("Bearer mem_")' ||
      fail "la sortie n'est pas un objet JSON d'en-têtes"
  fi
  # Sans retour à la ligne final : lu quand même.
  printf '%s' "$TOK" > "$D/MEMOIRE_TOKEN"
  entetes "$D"
  attendu_code 0 "jeton sans retour à la ligne"
  [ "$SORTIE" = "$ATTENDU" ] || fail "jeton sans retour à la ligne : sortie différente"
  ok "JSON {\"Authorization\":\"Bearer …\"} attendu"

  # Fichiers invalides : refus, code 1, contenu jamais affiché.
  local contenu
  for contenu in "SECRET-MARQUEUR-0001" "mem_court" "mem_$(printf 'a%.0s' $(seq 1 63))" "mem_$(printf 'A%.0s' $(seq 1 64))" \
    "$TOK SECRET-MARQUEUR-0002" ""; do
    printf '%s\n' "$contenu" > "$D/MEMOIRE_TOKEN"
    entetes "$D"
    attendu_code 1 "fichier invalide « ${contenu:0:12} »"
    ! grep -qF 'SECRET-MARQUEUR' <<< "$SORTIE" || fail "le contenu du fichier invalide est affiché"
    ! grep -qF 'mem_' <<< "$SORTIE" || fail "« mem_ » est affiché : $SORTIE"
    ! grep -qF 'Authorization' <<< "$SORTIE" || fail "un en-tête est sorti malgré un fichier invalide"
  done
  # Fichier absent, dossier absent, ni dossier ni compte.
  rm -f "$D/MEMOIRE_TOKEN"
  entetes "$D"
  attendu_code 1 "fichier absent"
  entetes "$T/inexistant"
  attendu_code 1 "dossier absent"
  CODE=0
  SORTIE="$(env -u CREDENTIALS_DIRECTORY -u MEMOIRE_COMPTE bash deploy/atelier/memoire-entetes 2>&1)" || CODE=$?
  attendu_code 1 "ni dossier ni compte"
  contient "$SORTIE" "lancé hors du service" "ni dossier ni compte"
  ok "fichier invalide, vide, absent, ou hors service : refusé (code 1), contenu jamais affiché"
}

# ====================================================================
# Section : atelier-claudemd
# ====================================================================

section_atelier_claudemd() {
  local T FAUX S PROFILS RECUS f ancien nouveau
  etape "atelier-claudemd : seul un CLAUDE.md sain entre dans les profils"
  if [ -n "$EST_ROOT" ] && ! id atelier > /dev/null 2>&1; then
    echo "  utilisateur atelier absent : section atelier-claudemd sautée (elle suit atelier-installation)"
    return 0
  fi
  T="$(nouveau_tmp)"
  FAUX="$T/bin"
  RECUS="$T/recus"
  PROFILS="$T/profils"
  mkdir -p "$FAUX" "$RECUS" "$PROFILS/compte1" "$PROFILS/compte2"
  faux_root "$FAUX"
  S="$(script_a_tester deploy/atelier/atelier-claudemd "$T/atelier-claudemd" '/^export PATH=/d')"
  [ -n "$EST_ROOT" ] || echo "  (pas root : id, chown et install simulés ; propriétaires non vérifiés ici, ils le sont en CI)"
  claudemd() { executer env PATH="$FAUX:$PATH" ATELIER_PROFILS="$PROFILS" bash "$S" "$RECUS"; }
  vider() {
    rm -rf "$RECUS"
    mkdir -p "$RECUS"
  }
  for f in compte1 compte2; do printf 'ancien %s\n' "$f" > "$PROFILS/$f/CLAUDE.md"; done
  intacts() { # les profils n'ont pas bougé
    for f in compte1 compte2; do
      [ "$(cat "$PROFILS/$f/CLAUDE.md")" = "ancien $f" ] || fail "$1 : le profil $f a changé"
      [ ! -e "$PROFILS/$f/CLAUDE.md.avant-taildrop" ] || fail "$1 : $f/CLAUDE.md.avant-taildrop ne devrait pas exister"
    done
  }
  refuse() { # refuse <libellé> <texte attendu dans la sortie> : un fichier est déjà dans RECUS
    claudemd
    attendu_code 0 "$1"
    contient "$SORTIE" "$2" "$1"
    [ -z "$(ls -A "$RECUS")" ] || fail "$1 : le fichier reçu n'est pas effacé"
    intacts "$1"
  }

  # Refusés : effacés et notés, les profils intacts.
  vider
  printf 'texte\n' > "$RECUS/autre.md"
  refuse "autre nom" "fichier refusé et effacé : autre.md"
  vider
  printf 'texte\n' > "$RECUS/claude.md"
  refuse "casse différente" "fichier refusé et effacé : claude.md"
  vider
  mkdir "$RECUS/CLAUDE.md"
  refuse "dossier" "pas un fichier ordinaire"
  vider
  printf 'texte\n' > "$T/cible.md"
  ln -s "$T/cible.md" "$RECUS/CLAUDE.md" 2> /dev/null || true
  if [ -L "$RECUS/CLAUDE.md" ]; then
    refuse "lien" "lien symbolique"
    [ -f "$T/cible.md" ] || fail "la cible du lien a été effacée"
  else
    echo "  (lien symbolique : sauté, ce système n'en crée pas)"
    vider
  fi
  head -c 65537 /dev/zero | tr '\0' 'a' > "$RECUS/CLAUDE.md"
  refuse "65537 octets" "trop gros"
  vider
  printf 'a\0b\n' > "$RECUS/CLAUDE.md"
  refuse "octet nul" "binaire (octet nul)"
  vider
  : > "$RECUS/CLAUDE.md"
  refuse "vide" "vide"
  vider
  if command -v iconv > /dev/null 2>&1; then
    printf 'abc \377\376 def\n' > "$RECUS/CLAUDE.md"
    refuse "texte non UTF-8" "pas du texte UTF-8"
  else
    echo "  (iconv absent : texte non UTF-8 sauté)"
  fi
  ok "autre nom, casse, dossier, lien, 65537 octets, octet nul, vide, non UTF-8 : effacés et notés, profils intacts"

  # Un bon fichier : les deux profils, l'ancien gardé, rien d'affiché du contenu.
  vider
  printf '# Règles\nÉcrire en français. MARQUEUR-CONTENU\n' > "$RECUS/CLAUDE.md"
  nouveau="$(cat "$RECUS/CLAUDE.md")"
  claudemd
  attendu_code 0 "installation"
  contient "$SORTIE" "installé" "installation"
  ! grep -qF 'MARQUEUR-CONTENU' <<< "$SORTIE" || fail "le contenu du fichier est affiché"
  [ -z "$(ls -A "$RECUS")" ] || fail "le fichier reçu n'est pas effacé après installation"
  for f in compte1 compte2; do
    [ "$(cat "$PROFILS/$f/CLAUDE.md")" = "$nouveau" ] || fail "$f : CLAUDE.md différent de celui reçu"
    [ "$(cat "$PROFILS/$f/CLAUDE.md.avant-taildrop")" = "ancien $f" ] || fail "$f : l'ancien CLAUDE.md n'est pas gardé"
    if [ -n "$LINUX" ]; then
      [ "$(stat -c %a "$PROFILS/$f/CLAUDE.md")" = 644 ] || fail "$f : droits de CLAUDE.md"
      [ -z "$EST_ROOT" ] || [ "$(stat -c %U "$PROFILS/$f/CLAUDE.md")" = atelier ] || fail "$f : CLAUDE.md n'est pas à atelier"
    fi
  done
  ok "bon fichier : installé dans les deux profils, ancien gardé sous CLAUDE.md.avant-taildrop"

  # Le même fichier : rien ne change.
  vider
  printf '%s\n' "$nouveau" > "$RECUS/CLAUDE.md"
  ancien="$(cat "$PROFILS/compte1/CLAUDE.md.avant-taildrop")"
  claudemd
  attendu_code 0 "fichier identique"
  contient "$SORTIE" "déjà à jour" "fichier identique"
  [ "$(cat "$PROFILS/compte1/CLAUDE.md.avant-taildrop")" = "$ancien" ] || fail "fichier identique : l'ancien gardé a changé"
  [ "$(cat "$PROFILS/compte1/CLAUDE.md")" = "$nouveau" ] || fail "fichier identique : CLAUDE.md a changé"

  # Un fichier différent : l'ancien gardé devient le précédent CLAUDE.md.
  vider
  printf '# Autre version\n' > "$RECUS/CLAUDE.md"
  claudemd
  attendu_code 0 "nouvelle version"
  [ "$(cat "$PROFILS/compte1/CLAUDE.md")" = "# Autre version" ] || fail "nouvelle version non installée"
  [ "$(cat "$PROFILS/compte1/CLAUDE.md.avant-taildrop")" = "$nouveau" ] || fail "la copie gardée n'est pas la version précédente"
  ok "fichier identique : rien ne change ; nouvelle version : la précédente est gardée"

  # 64 Kio exactement : accepté.
  vider
  head -c 65536 /dev/zero | tr '\0' 'a' > "$RECUS/CLAUDE.md"
  claudemd
  attendu_code 0 "65536 octets"
  [ "$(wc -c < "$PROFILS/compte1/CLAUDE.md")" -eq 65536 ] || fail "65536 octets : non installé"
  # Dossier des reçus absent : sortie à 0, sans bruit.
  rm -rf "$RECUS"
  claudemd
  attendu_code 0 "dossier des reçus absent"
  ok "64 Kio exactement accepté ; dossier des reçus absent : rien à faire"
}

# ====================================================================
# Section : atelier-ci
# ====================================================================

section_atelier_ci() {
  local T FAUX CACHE
  etape "atelier-ci : en cours, vert, rouge, cache de 20 s, limite de l'API"
  besoin jq atelier-ci || return 0
  T="$(nouveau_tmp)"
  FAUX="$T/bin"
  mkdir -p "$FAUX"
  faux_flock "$FAUX"
  # Faux curl : lit reponse.json, entetes.txt et code dans son dossier, note ses appels.
  cat > "$FAUX/curl" << 'EOF'
#!/usr/bin/env bash
D="$(dirname "$0")"
echo "curl $*" >> "$D/curl.log"
sortie="" entetes=""
while [ $# -gt 0 ]; do
  case "$1" in -o) sortie="$2"; shift ;; -D) entetes="$2"; shift ;; esac
  shift
done
cat "$D/reponse.json" > "$sortie" 2> /dev/null || : > "$sortie"
if [ -f "$D/entetes.txt" ]; then cp "$D/entetes.txt" "$entetes"; else : > "$entetes"; fi
printf '%s' "$(cat "$D/code")"
EOF
  chmod +x "$FAUX/curl"

  run_json() { # run_json <status> <conclusion|null> : le corps de l'API
    local concl="$2"
    [ "$concl" = null ] || concl="\"$concl\""
    printf '{"workflow_runs":[{"status":"%s","conclusion":%s,"head_sha":"abcdef1234567890","display_title":"Atelier : essai","name":"CI","run_number":42,"run_started_at":"2026-12-10T10:00:00Z","html_url":"https://github.com/moreauremi/dashu/actions/runs/1"}]}' "$1" "$concl"
  }
  ci() { executer env PATH="$FAUX:$PATH" ATELIER_CI_CACHE="$CACHE" ATELIER_CI_API="http://api.invalide.test" bash deploy/atelier/atelier-ci; }
  appels() { if [ -f "$FAUX/curl.log" ]; then wc -l < "$FAUX/curl.log" | tr -d ' '; else echo 0; fi; }
  neuf() { # neuf : cache et journal vides
    CACHE="$T/cache-$RANDOM$RANDOM"
    rm -f "$FAUX/curl.log" "$FAUX/entetes.txt"
  }

  neuf
  echo 200 > "$FAUX/code"
  run_json in_progress null > "$FAUX/reponse.json"
  ci
  attendu_code 0 "en cours"
  contient "$SORTIE" "état    : en cours (in_progress)" "en cours"
  contient "$SORTIE" "commit  : abcdef1 Atelier : essai" "en cours"
  contient "$SORTIE" "https://github.com/moreauremi/dashu/actions/runs/1" "en cours"
  absent "$SORTIE" "gardée" "premier appel"
  grep -q 'api.invalide.test/repos/moreauremi/dashu/actions/runs?branch=v1&per_page=1' "$FAUX/curl.log" || fail "adresse de l'API : $(cat "$FAUX/curl.log")"
  ! grep -qiE 'authorization|token|bearer' "$FAUX/curl.log" || fail "atelier-ci ne doit envoyer aucun jeton"
  ok "en cours : état, commit, lien ; aucun jeton envoyé"

  # Cache de 20 s : un second appel tout de suite ne rappelle pas l'API, même si la réponse a changé.
  run_json completed failure > "$FAUX/reponse.json"
  ci
  attendu_code 0 "cache"
  contient "$SORTIE" "en cours (in_progress)" "cache : l'ancienne réponse"
  contient "$SORTIE" "réponse gardée depuis" "cache"
  [ "$(appels)" = 1 ] || fail "cache : $(appels) appels de curl au lieu de 1"
  # Passé 20 s : un nouvel appel, la nouvelle réponse.
  printf '%s\n' "$(($(date +%s) - 30))" > "$CACHE/dernier-appel"
  ci
  attendu_code 0 "après 20 s"
  contient "$SORTIE" "rouge (failure)" "après 20 s"
  [ "$(appels)" = 2 ] || fail "après 20 s : $(appels) appels au lieu de 2"
  ci
  [ "$(appels)" = 2 ] || fail "un troisième appel est parti avant 20 s"
  ok "cache de 20 s : un appel, puis la réponse gardée ; après 20 s, un nouvel appel (rouge)"

  # Vert, annulé.
  neuf
  run_json completed success > "$FAUX/reponse.json"
  ci
  attendu_code 0 "vert"
  contient "$SORTIE" "état    : vert" "vert"
  neuf
  run_json completed cancelled > "$FAUX/reponse.json"
  ci
  contient "$SORTIE" "état    : annulé" "annulé"
  neuf
  printf '{"workflow_runs":[]}' > "$FAUX/reponse.json"
  ci
  contient "$SORTIE" "aucun run sur cette branche" "aucun run"
  ok "vert, annulé, aucun run"

  # 403 : dit clairement, et jamais plus d'un appel toutes les 20 s, même raté.
  neuf
  echo 403 > "$FAUX/code"
  printf '{"message":"API rate limit exceeded"}' > "$FAUX/reponse.json"
  printf 'HTTP/2 403\r\nx-ratelimit-remaining: 0\r\nx-ratelimit-reset: %s\r\n\r\n' "$(($(date +%s) + 1800))" > "$FAUX/entetes.txt"
  ci
  attendu_code 1 "403 avec limite"
  contient "$SORTIE" "limite de l'API de GitHub atteinte" "403"
  contient "$SORTIE" "se lève à" "403"
  ci
  attendu_code 1 "second appel après un 403"
  contient "$SORTIE" "un appel a eu lieu il y a" "second appel"
  [ "$(appels)" = 1 ] || fail "403 : $(appels) appels de curl au lieu de 1 en 20 s"
  neuf
  ci
  attendu_code 1 "403 sans en-tête de limite"
  contient "$SORTIE" "l'API de GitHub refuse (HTTP 403)" "403 sans en-tête"
  neuf
  echo 000 > "$FAUX/code"
  ci
  attendu_code 1 "réseau coupé"
  contient "$SORTIE" "ne répond pas" "réseau coupé"
  ok "403 : limite et heure dites, pas de nouvel appel avant 20 s ; sans en-tête et réseau coupé : messages clairs"
}

# ====================================================================
# Section : atelier-etat
# ====================================================================

section_atelier_etat() {
  local T FAUX VAR PROFILS SCEN S
  etape "atelier-etat : fin de connexion, droits, changement de compte"
  besoin jq atelier-etat || return 0
  T="$(nouveau_tmp)"
  FAUX="$T/bin"
  VAR="$T/var"
  PROFILS="$T/profils"
  SCEN="$FAUX/scen"
  mkdir -p "$FAUX" "$SCEN" "$PROFILS/compte1" "$PROFILS/compte2"
  faux_root "$FAUX"
  # Faux runuser : retire « -u atelier -- env -i VAR=… », garde CLAUDE_CONFIG_DIR, lance la suite.
  cat > "$FAUX/runuser" << 'EOF'
#!/usr/bin/env bash
shift 3
if [ "${1:-}" = env ]; then
  shift
  [ "${1:-}" = -i ] && shift
  while [ $# -gt 0 ] && [[ "$1" == *=* ]]; do
    case "$1" in CLAUDE_CONFIG_DIR=*) export "$1" ;; esac
    shift
  done
fi
[ "${1:-}" != tmux ] || exit 0
exec "$@"
EOF
  # Faux claude : « auth status [--text] », d'après scen/<compte>.{connecte,text,json}.
  cat > "$FAUX/claude" << 'EOF'
#!/usr/bin/env bash
c="$(basename "$CLAUDE_CONFIG_DIR")"
S="$(dirname "$0")/scen"
[ -f "$S/$c.connecte" ] || exit 1
if [ "${3:-}" = --text ]; then cat "$S/$c.text" 2> /dev/null; else cat "$S/$c.json" 2> /dev/null; fi
exit 0
EOF
  printf '#!/usr/bin/env bash\necho active\n' > "$FAUX/systemctl"
  printf '#!/usr/bin/env bash\nprintf 2.1.400\n' > "$FAUX/dpkg-query"
  chmod +x "$FAUX/runuser" "$FAUX/claude" "$FAUX/systemctl" "$FAUX/dpkg-query"
  S="$(script_a_tester deploy/atelier/atelier-etat "$T/atelier-etat")"
  etat() { executer env PATH="$FAUX:$PATH" ATELIER_VAR="$VAR" ATELIER_PROFILS="$PROFILS" bash "$S" "$@"; }
  scenario() { # scenario <compte> <texte de « auth status --text »> <json de « auth status »>
    : > "$SCEN/$1.connecte"
    printf '%s' "$2" > "$SCEN/$1.text"
    printf '%s' "$3" > "$SCEN/$1.json"
  }
  [ -n "$EST_ROOT" ] || echo "  (pas root : id, chown et install simulés ; propriétaires non vérifiés ici)"

  # « between A and B » (la plus proche), « any day now ».
  scenario compte1 "Signed in as x
Sign-in ends: between 2099-06-15 and 2099-06-22 (2099-06-22 is certain)" ''
  scenario compte2 "Sign-in ends: any day now" ''
  etat
  attendu_code 0 "atelier-etat"
  contient "$SORTIE" "compte1 : service active" "affichage"
  contient "$SORTIE" "Claude Code : 2.1.400" "version"
  [ "$(sed -n 1p "$VAR/fin-connexion.txt")" = "compte1 2099-06-15T00:00:00Z" ] || fail "compte1 : $(cat "$VAR/fin-connexion.txt")"
  local l2 now fin
  l2="$(sed -n 2p "$VAR/fin-connexion.txt")"
  [[ "$l2" =~ ^compte2\ ([0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z)$ ]] || fail "compte2 « any day now » : $l2"
  fin="$(date -u -d "${BASH_REMATCH[1]}" +%s)"
  now="$(date -u +%s)"
  [ $((now - fin)) -ge -5 ] && [ $((now - fin)) -le 120 ] || fail "« any day now » doit donner maintenant : $l2"
  [ "$(wc -l < "$VAR/fin-connexion.txt" | tr -d ' ')" = 2 ] || fail "fin-connexion.txt : deux lignes attendues"
  grep -qxE 'compte[12] [0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z' "$VAR/fin-connexion.txt" || fail "format de fin-connexion.txt"
  [ "$(cat "$VAR/version.txt")" = 2.1.400 ] || fail "version.txt : $(cat "$VAR/version.txt")"
  if [ -n "$LINUX" ]; then
    [ "$(stat -c %a "$VAR/fin-connexion.txt")" = 644 ] || fail "fin-connexion.txt : droits $(stat -c %a "$VAR/fin-connexion.txt")"
    [ "$(stat -c %a "$VAR")" = 755 ] || fail "dossier d'état : droits $(stat -c %a "$VAR")"
    [ -z "$EST_ROOT" ] || [ "$(stat -c %U "$VAR/fin-connexion.txt")" = root ] || fail "fin-connexion.txt n'est pas à root"
  fi
  ok "« between A and B », « any day now » : fichier « <compte> <ISO 8601 UTC> » (0644 sous Linux)"

  # Repli : loginExpiresAt du JSON ; compte2 connecté mais sans date : aucune ligne.
  scenario compte1 "" '{"loggedIn":true,"loginExpiresAt":"2099-03-01T12:00:00Z"}'
  scenario compte2 "" '{"loggedIn":true}'
  etat
  attendu_code 0 "repli loginExpiresAt"
  [ "$(cat "$VAR/fin-connexion.txt")" = "compte1 2099-03-01T12:00:00Z" ] || fail "repli : $(cat "$VAR/fin-connexion.txt")"
  contient "$SORTIE" "fin de connexion : inconnue" "compte2 sans date"
  ok "repli sur loginExpiresAt ; date inconnue : pas de ligne"

  # Fin proche : alerte sur la sortie d'erreur, même en mode silencieux.
  scenario compte1 "Sign-in ends: between $(date -u -d '+2 days' +%F) and $(date -u -d '+3 days' +%F)" ''
  etat --silencieux
  attendu_code 0 "fin proche"
  contient "$SORTIE" "[!] La connexion de compte1 finit le" "alerte"
  contient "$SORTIE" "atelier-connexion compte1" "alerte"
  absent "$SORTIE" "service active" "mode silencieux"
  ok "fin dans moins de 5 jours : alerte, et le mode silencieux n'affiche que l'alerte"

  # Changement d'accountUuid.
  scenario compte1 "Sign-in ends: between 2099-06-15 and 2099-06-22" ''
  scenario compte2 "Sign-in ends: between 2099-06-15 and 2099-06-22" ''
  printf '{"oauthAccount":{"accountUuid":"11111111-aaaa-bbbb-cccc-000000000001"}}' > "$PROFILS/compte1/.claude.json"
  etat
  attendu_code 0 "premier relevé de l'identifiant"
  [ "$(cat "$VAR/uuid-compte1")" = "11111111-aaaa-bbbb-cccc-000000000001" ] || fail "identifiant non noté"
  [ ! -e "$VAR/comptes-douteux.txt" ] || fail "compte douteux alors que rien n'a changé"
  printf '{"oauthAccount":{"accountUuid":"22222222-aaaa-bbbb-cccc-000000000002"}}' > "$PROFILS/compte1/.claude.json"
  etat
  attendu_code 0 "identifiant changé"
  contient "$SORTIE" "autre compte Claude" "identifiant changé"
  [ -s "$VAR/comptes-douteux.txt" ] || fail "comptes-douteux.txt absent"
  grep -q '^compte1 ' "$VAR/comptes-douteux.txt" || fail "comptes-douteux.txt : $(cat "$VAR/comptes-douteux.txt")"
  [ "$(cat "$VAR/uuid-compte1")" = "11111111-aaaa-bbbb-cccc-000000000001" ] || fail "l'identifiant noté a été écrasé"
  printf '{"oauthAccount":{"accountUuid":"11111111-aaaa-bbbb-cccc-000000000001"}}' > "$PROFILS/compte1/.claude.json"
  etat
  [ ! -e "$VAR/comptes-douteux.txt" ] || fail "comptes-douteux.txt reste alors que le compte est revenu"
  ok "changement d'accountUuid signalé (message et comptes-douteux.txt), retour à la normale effacé"
}

# ====================================================================
# Section : atelier-update
# ====================================================================

section_atelier_update() {
  local T FAUX S VAR
  etape "atelier-update : redémarrage seulement si la version change"
  T="$(nouveau_tmp)"
  FAUX="$T/bin"
  VAR="$T/var"
  mkdir -p "$FAUX/etat" "$VAR"
  faux_root "$FAUX"
  faux_flock "$FAUX"
  # État des faux outils : version, services actifs, nouvelle version à « installer ».
  printf '2.1.400' > "$FAUX/etat/version"
  cat > "$FAUX/dpkg-query" << 'EOF'
#!/usr/bin/env bash
cat "$(dirname "$0")/etat/version" 2> /dev/null
EOF
  cat > "$FAUX/apt-get" << 'EOF'
#!/usr/bin/env bash
D="$(dirname "$0")/etat"
echo "apt-get $*" >> "$D/journal"
case "$1" in install) [ ! -f "$D/nouvelle" ] || cp "$D/nouvelle" "$D/version" ;; esac
exit 0
EOF
  cat > "$FAUX/systemctl" << 'EOF'
#!/usr/bin/env bash
D="$(dirname "$0")/etat"
echo "systemctl $*" >> "$D/journal"
case "$1" in
  is-active) [ -f "$D/actif-${@: -1}" ] ;;
  *) exit 0 ;;
esac
EOF
  cat > "$FAUX/runuser" << 'EOF'
#!/usr/bin/env bash
echo "runuser $*" >> "$(dirname "$0")/etat/journal"
exit 0
EOF
  cat > "$FAUX/atelier-etat" << 'EOF'
#!/usr/bin/env bash
echo "atelier-etat $*" >> "$(dirname "$0")/etat/journal"
exit 0
EOF
  chmod +x "$FAUX"/dpkg-query "$FAUX"/apt-get "$FAUX"/systemctl "$FAUX"/runuser "$FAUX"/atelier-etat
  # Le verrou est dans /run : une copie le déplace quand on n'est pas root.
  S="$(script_a_tester deploy/atelier/atelier-update "$T/atelier-update" "s#/run/atelier-update.lock#$T/verrou#")"
  maj() { executer env PATH="$FAUX:$PATH" ATELIER_VAR="$VAR" bash "$S" "$@"; }
  journal() { cat "$FAUX/etat/journal" 2> /dev/null || true; }
  numero() { # numero <motif> : numéro de la première ligne du journal qui le contient (0 sinon)
    local n
    n="$(journal | grep -nF -- "$1" | head -n 1 | cut -d: -f1 || true)"
    echo "${n:-0}"
  }
  : > "$FAUX/etat/actif-atelier@compte1"
  : > "$FAUX/etat/actif-atelier@compte2"

  # Même version : aucun redémarrage.
  maj
  attendu_code 0 "déjà à jour"
  contient "$SORTIE" "déjà à jour, aucun redémarrage" "déjà à jour"
  ! journal | grep -q 'systemctl restart' || fail "redémarrage sans nouvelle version : $(journal)"
  journal | grep -q 'apt-get install .*--only-upgrade.* claude-code' || fail "apt-get install --only-upgrade claude-code non lancé : $(journal)"
  journal | grep -q '^atelier-etat --silencieux' || fail "atelier-etat --silencieux non lancé"
  [ ! -e "$VAR/dernier-redemarrage.txt" ] || fail "dernier-redemarrage.txt écrit sans redémarrage"
  ok "même version : apt-get, aucun redémarrage"

  # Nouvelle version, deux serveurs actifs : l'un après l'autre.
  : > "$FAUX/etat/journal"
  printf '2.1.401' > "$FAUX/etat/nouvelle"
  maj
  attendu_code 0 "nouvelle version"
  contient "$SORTIE" "2.1.400 → 2.1.401" "nouvelle version"
  local r1 r2 v1
  r1="$(numero 'systemctl restart atelier@compte1')"
  r2="$(numero 'systemctl restart atelier@compte2')"
  v1="$(numero 'runuser -u atelier -- tmux')"
  [ "$r1" -gt 0 ] && [ "$r2" -gt "$r1" ] || fail "redémarrages : compte1 ligne $r1, compte2 ligne $r2 ($(journal | tr '\n' '|'))"
  [ "$v1" -gt "$r1" ] && [ "$v1" -lt "$r2" ] || fail "compte1 doit être revenu (session tmux vérifiée) avant le redémarrage de compte2"
  [ "$(journal | grep -c 'systemctl restart')" = 2 ] || fail "deux redémarrages attendus"
  grep -qE '^20[0-9]{2}-[0-9]{2}-[0-9]{2}T[0-9:]{8}Z claude-code 2\.1\.401$' "$VAR/dernier-redemarrage.txt" || fail "dernier-redemarrage.txt : $(cat "$VAR/dernier-redemarrage.txt")"
  ok "nouvelle version : compte1 redémarre et revient, puis compte2"

  # Un serveur arrêté reste arrêté.
  : > "$FAUX/etat/journal"
  printf '2.1.400' > "$FAUX/etat/version"
  rm -f "$FAUX/etat/actif-atelier@compte2"
  maj
  attendu_code 0 "serveur arrêté"
  contient "$SORTIE" "atelier@compte2 : arrêté, laissé tel quel" "serveur arrêté"
  [ "$(journal | grep -c 'systemctl restart')" = 1 ] || fail "un seul redémarrage attendu (compte1) : $(journal | grep restart)"
  ! journal | grep -q 'systemctl restart atelier@compte2' || fail "compte2 était arrêté : il ne devait pas redémarrer"
  ok "un serveur arrêté n'est pas redémarré"

  # Paquet absent.
  : > "$FAUX/etat/version"
  maj
  attendu_code 1 "paquet absent"
  contient "$SORTIE" "n'est pas installé" "paquet absent"
  ok "paquet claude-code absent : arrêt net"
}

# ====================================================================
# Section : creer (creer.sh contre de faux pct, pvesh, pveam, pvesm, tailscale, memoire-jeton)
# ====================================================================

# Écrit les faux outils de l'hôte Proxmox dans <dossier>. Ils lisent et écrivent
# dans $FAUX_ST (l'état d'un scénario) : un journal des appels (arguments), un
# journal d'environnement (jamais de valeurs : le nombre de variables qui
# contiennent un « mem_ » suivi de 16 hexadécimaux, et les NOMS des variables
# MEMOIRE*, ATELIER*, PORTFOLIO*). `pct exec` simule le conteneur visé.
ecrire_faux_proxmox() { # ecrire_faux_proxmox <dossier>
  local d="$1"
  cat > "$d/noter.sh" << 'EOF'
# Note un appel et un résumé filtré de l'environnement (sans aucune valeur).
noter() { # noter <outil> <arguments…>
  local outil="$1" v n=0 noms="" args
  shift
  args="$*"
  printf '%s %s\n' "$outil" "${args//$'\n'/ }" >> "$FAUX_ST/appels.log"
  for v in $(compgen -e); do
    case "${!v}" in *mem_[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]*) n=$((n + 1)) ;; esac
    case "$v" in MEMOIRE* | ATELIER* | PORTFOLIO*) noms="$noms $v" ;; esac
  done
  printf '%s mem=%s vars=%s\n' "$outil" "$n" "$noms" >> "$FAUX_ST/env.log"
}
EOF
  # pct : list, status, create/set/start/reboot, exec (dispatch par commande).
  cat > "$d/pct" << 'EOF'
#!/usr/bin/env bash
ST="${FAUX_ST:?}"
FAUX="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=/dev/null
. "$FAUX/noter.sh"
noter pct "$@"

sh_c() { # sh_c <ctid> <utilisateur> -c <script> sh [arguments…]
  local c="$1" script mapped
  shift 3
  script="$1"
  shift
  case "$script" in
    *'IFS= read -r ligne'*)
      mapped="$ST/ct-$c$2"
      mkdir -p "$(dirname "$mapped")"
      exec sh -c "$script" sh "$mapped" "$3" "$4"
      ;;
    *BackendState*) echo Running; exit 0 ;;
    *Self.Tags*) echo 0; exit 0 ;;
    *'id atelier'*) [ ! -f "$ST/non-installe" ]; exit $? ;;
    *memoire-admin*) exit 0 ;;
    *'git init'*) [ ! -f "$ST/pas-ecriture" ]; exit $? ;;
    *'command -v'*) exit 0 ;;
  esac
  echo "faux pct : script non prévu : ${script:0:80}" >&2
  exit 99
}

runuser_cmd() { # runuser_cmd <ctid> -u <utilisateur> -- <commande…>
  local c="$1" u="$3" nom="" f="" comm="" a
  shift 4
  while :; do
    case "${1:-}" in env | -i) shift ;; *=*) shift ;; *) break ;; esac
  done
  case "${1:-}" in
    ssh-keygen)
      shift
      while [ $# -gt 0 ]; do
        case "$1" in -f) f="$2"; shift ;; -C) comm="$2"; shift ;; esac
        shift
      done
      nom="$(basename "$f")"
      : > "$ST/key-$nom"
      printf 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI%sXx0123456789 %s\n' "$(printf '%s' "$nom" | tr -cd 'A-Za-z0-9')" "$comm" > "$ST/pub-$nom"
      echo "ssh-keygen $nom" >> "$ST/appels.log"
      exit 0
      ;;
    sh) shift; sh_c "$c" "$u" "$@" ;;
    /usr/local/bin/atelier-* | claude) exit 0 ;;
  esac
  echo "faux pct : commande runuser non prévue : $*" >&2
  exit 99
}

dans() { # dans <ctid> <commande…>
  local c="$1" n
  shift
  case "${1:-}" in
    getent)
      case "${2:-}" in
        hosts) exit 0 ;;
        passwd) echo "$3:x:1001:1001::/home/$3:/bin/bash"; exit 0 ;;
      esac
      ;;
    test)
      case "${2:-}" in
        -c | -x) exit 0 ;;
        -s)
          case "${3:-}" in
            /etc/atelier/secrets/*) [ -f "$ST/secret-$(basename "$3")" ]; exit $? ;;
            *) exit 0 ;;
          esac
          ;;
        -f)
          n="$(basename "$3")"
          case "$n" in
            *.pub) [ -f "$ST/pub-${n%.pub}" ]; exit $? ;;
            *) [ -f "$ST/key-$n" ]; exit $? ;;
          esac
          ;;
      esac
      ;;
    install) exit 0 ;;
    cat)
      case "${2:-}" in
        /home/atelier/.ssh/*.pub) n="$(basename "$2")"; cat "$ST/pub-${n%.pub}"; exit $? ;;
        /etc/ssh/ssh_host_ed25519_key.pub) cat "$ST/host-$c"; exit $? ;;
        *) cat "$ST/ct-$c$2"; exit $? ;;
      esac
      ;;
    tailscale) shift; exec "$FAUX/tailscale" "$@" ;;
    systemctl) exit 0 ;;
    /usr/local/sbin/memoire-jeton) shift; exec "$FAUX/memoire-jeton" "$@" ;;
    /usr/local/sbin/atelier-secret) shift; exec "$FAUX/atelier-secret" "$@" ;;
    /usr/local/sbin/atelier-connexion | bash) exit 0 ;;
    sh) shift; sh_c "$c" root "$@" ;;
    runuser) shift; runuser_cmd "$c" "$@" ;;
  esac
  echo "faux pct : commande non prévue dans le conteneur $c : $*" >&2
  exit 99
}

cmd="${1:-}"
shift || true
case "$cmd" in
  list) printf 'VMID       Status     Lock         Name\n123        running                 atelier\n124        running                 memoire\n125        running                 dashu\n126        running                 portfolio\n' ;;
  status)
    case "${1:-}" in
      123 | 124 | 125 | 126) echo "status: running" ;;
      *) echo "Configuration file 'nodes/pve/lxc/${1:-}.conf' does not exist" >&2; exit 2 ;;
    esac
    ;;
  create | set | start | reboot | stop | enter) exit 0 ;;
  exec)
    c="$1"
    shift
    [ "${1:-}" != -- ] || shift
    dans "$c" "$@"
    ;;
  *) echo "faux pct : commande inconnue : $cmd" >&2; exit 99 ;;
esac
EOF
  # Les autres outils de l'hôte : ils réussissent et notent leurs appels.
  local o
  for o in pvesh pveam pvesm; do
    cat > "$d/$o" << EOF
#!/usr/bin/env bash
ST="\${FAUX_ST:?}"
. "\$(dirname "\$0")/noter.sh"
noter $o "\$@"
exit 0
EOF
  done
  # tailscale (lancé dans l'atelier par pct exec) : l'adresse est dans $ST/ip.
  cat > "$d/tailscale" << 'EOF'
#!/usr/bin/env bash
ST="${FAUX_ST:?}"
. "$(dirname "$0")/noter.sh"
noter tailscale "$@"
case "${1:-}" in ip) cat "$ST/ip" ;; *) ;; esac
exit 0
EOF
  # memoire-jeton (lancé dans le conteneur memoire) : liste, creer, revoquer.
  cat > "$d/memoire-jeton" << 'EOF'
#!/usr/bin/env bash
ST="${FAUX_ST:?}"
. "$(dirname "$0")/noter.sh"
noter memoire-jeton "$@"
case "${1:-}" in
  liste) cat "$ST/jetons-liste" 2> /dev/null || true ;;
  revoquer)
    grep -v -P "^$2\t" "$ST/jetons-liste" > "$ST/jetons-liste.new" || true
    mv -f "$ST/jetons-liste.new" "$ST/jetons-liste"
    echo "Jeton « $2 » révoqué."
    ;;
  creer)
    mode="$(cat "$ST/mode-creer" 2> /dev/null || echo ok)"
    echo "Jeton « $2 » créé (portée $3). La valeur ne s'affichera plus." >&2
    case "$mode" in
      ok) cat "$FAUX_FIX/token" ;;
      deux) cat "$FAUX_FIX/token" "$FAUX_FIX/token" ;;
      aucune) ;;
    esac
    printf '%s\t%s\t2026-12-10\n' "$2" "$3" >> "$ST/jetons-liste"
    ;;
esac
exit 0
EOF
  # atelier-secret (lancé dans l'atelier) : une seule ligne en forme de jeton, sinon refus ;
  # ne garde qu'un marqueur (jamais la valeur).
  cat > "$d/atelier-secret" << 'EOF'
#!/usr/bin/env bash
ST="${FAUX_ST:?}"
. "$(dirname "$0")/noter.sh"
noter atelier-secret "$@"
n=0 bonnes=0
while IFS= read -r ligne || [ -n "$ligne" ]; do
  n=$((n + 1))
  [[ "$ligne" =~ ^mem_[0-9a-f]{64}$ ]] && bonnes=$((bonnes + 1))
done
echo "atelier-secret $1 lignes=$n valides=$bonnes" >> "$ST/appels.log"
if [ "$n" -eq 1 ] && [ "$bonnes" -eq 1 ]; then
  : > "$ST/secret-$1"
  echo "atelier-secret : $1 rangé."
  exit 0
fi
echo "atelier-secret : valeur refusée." >&2
exit 2
EOF
  chmod +x "$d"/*
  cat > "$d/id" << EOF
#!/usr/bin/env bash
if [ "\${1:-}" = -u ] && [ \$# -eq 1 ]; then echo 0; else exec "$REAL_ID" "\$@"; fi
EOF
  chmod +x "$d/id"
}

# L'état de départ d'un hôte où l'atelier existe, installé, sur le tailnet,
# sans jetons ni clés (creer.sh les crée).
etat_initial_creer() { # etat_initial_creer <dossier d'état>
  local st="$1" k
  mkdir -p "$st/pve/lxc"
  cat > "$st/pve/lxc/123.conf" << 'EOF'
arch: amd64
cores: 2
features: nesting=1
hostname: atelier
memory: 4096
mp0: ssd2:vm-123-disk-0,mp=/srv/atelier,size=40G
net0: name=eth0,bridge=vmbr0,ip=dhcp
onboot: 1
ostype: debian
rootfs: local-lvm:vm-123-disk-0,size=8G
swap: 1024
unprivileged: 1
lxc.cgroup2.devices.allow: c 10:200 rwm
lxc.mount.entry: /dev/net/tun dev/net/tun none bind,create=file
EOF
  : > "$st/tty"
  echo 100.64.0.7 > "$st/ip"
  echo ok > "$st/mode-creer"
  : > "$st/jetons-liste"
  for k in 124 125 126; do
    printf 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIhote%s0123456789abcdef hote@ct\n' "$k" > "$st/host-$k"
  done
  mkdir -p "$st/ct-125/root/.ssh" "$st/ct-124/root/.ssh" "$st/ct-126/home/portfolio/.ssh"
  # La ligne d'Hermès : à ne jamais toucher.
  printf 'command="/usr/local/sbin/dashu-admin",restrict ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIhermes0123456789abcdef hermes-dashu-admin\n' > "$st/ct-125/root/.ssh/authorized_keys"
  printf 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIautre0123456789abcdef moi@pc\n' > "$st/ct-124/root/.ssh/authorized_keys"
  printf 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIautre0123456789abcdef moi@pc\n' > "$st/ct-126/home/portfolio/.ssh/authorized_keys"
}

section_creer() {
  local T FAUX FIX ST0 ST TOK n
  etape "creer.sh contre de faux pct, pvesh, pveam, pvesm, tailscale et memoire-jeton"
  T="$(nouveau_tmp)"
  FAUX="$T/bin"
  FIX="$T/fixture"
  mkdir -p "$FAUX" "$FIX"
  ecrire_faux_proxmox "$FAUX"
  TOK="mem_$(printf 'c0ffee11%.0s' 1 2 3 4 5 6 7 8)"
  printf '%s\n' "$TOK" > "$FIX/token"

  # Lance creer.sh dans l'état $1 : une copie où /etc/pve et /dev/tty pointent dans
  # l'état (creer.sh ne les paramètre pas), les faux outils en tête du PATH.
  lancer_creer() { # lancer_creer <état> [VARIABLE=valeur…]
    local st="$1"
    shift
    sed -e "s#/etc/pve#$st/pve#g" -e "s#/dev/tty#$st/tty#g" deploy/atelier/creer.sh > "$st/creer.sh"
    CODE=0
    env FAUX_ST="$st" FAUX_FIX="$FIX" PATH="$FAUX:$PATH" PORTFOLIO_PILOTE=/opt/portfolio/pilote "$@" \
      bash "$st/creer.sh" > "$st/ecran.txt" 2>&1 < /dev/null || CODE=$?
    SORTIE="$(cat "$st/ecran.txt")"
  }
  journal() { cat "$ST/appels.log" 2> /dev/null || true; }
  nouvel_etat() { # nouvel_etat <nom> : copie de l'état de départ (ST0), répertoire courant ST
    ST="$T/$1"
    rm -rf "$ST"
    cp -a "$ST0" "$ST"
    : > "$ST/appels.log"
    : > "$ST/env.log"
  }
  sans_jeton() { # sans_jeton <libellé> : aucun jeton dans l'écran, les appels, l'environnement noté ni l'état
    ! grep -rqE 'mem_[0-9a-f]{16}' "$ST" || fail "$1 : un jeton figure dans l'état, les journaux ou l'écran : $(grep -rlE 'mem_[0-9a-f]{16}' "$ST" | head -n 3)"
    [ -s "$ST/env.log" ] || fail "$1 : les faux outils n'ont rien noté de l'environnement"
    ! grep -qv ' mem=0 ' "$ST/env.log" || fail "$1 : un jeton figure dans l'environnement d'un faux outil : $(grep -v ' mem=0 ' "$ST/env.log" | head -n 2)"
    ! grep -q 'MEMOIRE_TOKEN' "$ST/env.log" || fail "$1 : une variable MEMOIRE_TOKEN* est exportée"
  }
  compte() { journal | grep -c -- "$1" || true; }
  recap_ko() { # recap_ko <n> : le récapitulatif porte « ✘ n. »
    contient "$SORTIE" "✘ $1." "récapitulatif"
  }
  lignes_cle() { grep -c "$1" "$2" || true; }

  ST0="$T/etat0"
  etat_initial_creer "$ST0"

  # -------- Sans terminal : arrêt avant toute création.
  nouvel_etat sans-tty
  rm -f "$ST/tty"
  lancer_creer "$ST"
  [ "$CODE" != 0 ] || fail "sans terminal : creer.sh doit s'arrêter"
  contient "$SORTIE" "Aucun terminal" "sans terminal"
  contient "$SORTIE" "Rien n'a été créé" "sans terminal"
  ! journal | grep -qE '^pct (create|set|start|reboot)|^pct exec' || fail "sans terminal : des commandes ont été lancées : $(journal | head -n 3)"
  # Le vrai script, sans terminal de contrôle (setsid) : seulement sous Linux.
  if [ -n "$LINUX" ] && command -v setsid > /dev/null 2>&1; then
    CODE=0
    SORTIE="$(env FAUX_ST="$ST" FAUX_FIX="$FIX" PATH="$FAUX:$PATH" setsid -w bash deploy/atelier/creer.sh 2>&1 < /dev/null)" || CODE=$?
    [ "$CODE" != 0 ] || fail "sans terminal (setsid, script d'origine) : creer.sh doit s'arrêter"
    contient "$SORTIE" "Aucun terminal" "setsid"
    ! journal | grep -qE '^pct (create|set|start|reboot)|^pct exec' || fail "setsid : des commandes ont été lancées"
    ok "sans /dev/tty : arrêt avant toute création (script d'origine sous setsid, et copie à terminal absent)"
  else
    ok "sans terminal : arrêt avant toute création (copie à terminal absent ; setsid absent ou hors Linux)"
  fi

  # -------- Premier passage sur un atelier installé : clés, jetons, autorisations.
  nouvel_etat premier
  lancer_creer "$ST"
  [ "$CODE" = 0 ] || fail "premier passage : code $CODE : $SORTIE"
  ! grep -q '✘' <<< "$SORTIE" || fail "premier passage : un ✘ dans le récapitulatif : $SORTIE"
  contient "$SORTIE" "pct enter 123" "récapitulatif"
  contient "$SORTIE" "L'atelier est prêt" "premier passage"
  contient "$SORTIE" "atelier-dashu status répond" "essai réel"
  sans_jeton "premier passage"
  [ "$(compte 'pct create')" = 0 ] || fail "premier passage : pct create alors que le conteneur existe"
  [ "$(compte '^memoire-jeton creer atelier ecriture')" = 1 ] || fail "jeton atelier : un seul « creer » attendu"
  [ "$(compte '^memoire-jeton creer atelier-auto journal')" = 1 ] || fail "jeton atelier-auto : un seul « creer » attendu"
  [ -f "$ST/secret-MEMOIRE_TOKEN" ] && [ -f "$ST/secret-MEMOIRE_TOKEN_AUTO" ] || fail "les deux jetons devaient être rangés par atelier-secret"
  journal | grep -qx 'atelier-secret MEMOIRE_TOKEN lignes=1 valides=1' || fail "atelier-secret n'a pas reçu une ligne valide"
  local ak
  ak="$ST/ct-125/root/.ssh/authorized_keys"
  grep -q 'hermes-dashu-admin' "$ak" || fail "la ligne d'Hermès a disparu"
  grep -qE '^restrict,from="100\.64\.0\.7",command="/usr/local/sbin/dashu-admin" ssh-ed25519 [A-Za-z0-9+/]+ atelier-dashu-admin$' "$ak" || fail "authorized_keys de dashu : $(cat "$ak")"
  grep -qE '^restrict,from="100\.64\.0\.7",command="/usr/local/sbin/memoire-admin" ssh-ed25519 [A-Za-z0-9+/]+ atelier-memoire-admin$' "$ST/ct-124/root/.ssh/authorized_keys" || fail "authorized_keys de la mémoire"
  grep -qE '^restrict,from="100\.64\.0\.7",command="env SSH_ORIGINAL_COMMAND=etat /opt/portfolio/pilote etat" ssh-ed25519 [A-Za-z0-9+/]+ atelier-portfolio$' "$ST/ct-126/home/portfolio/.ssh/authorized_keys" || fail "authorized_keys du portfolio"
  grep -q 'moi@pc' "$ST/ct-124/root/.ssh/authorized_keys" || fail "la clé de Rémi dans la mémoire a disparu"
  for n in dashu memoire portfolio; do
    grep -q "^$n ssh-ed25519 " "$ST/ct-123/home/atelier/.ssh/known_hosts" || fail "known_hosts : $n manque"
  done
  ok "premier passage : clés créées, jetons rangés sans affichage, trois cibles autorisées (from=IP, commande forcée), ligne d'Hermès intacte, aucun ✘"

  # -------- Relance sur un atelier complet : tout est « déjà fait », rien ne bouge.
  local base="$ST"
  ST0="$base" # les scénarios suivants partent de cet atelier complet
  : > "$base/appels.log"
  : > "$base/env.log"
  nouvel_etat relance
  local avant apres
  avant="$(cat "$ST/ct-125/root/.ssh/authorized_keys" "$ST/ct-124/root/.ssh/authorized_keys" "$ST/ct-126/home/portfolio/.ssh/authorized_keys" "$ST/ct-123/home/atelier/.ssh/known_hosts")"
  lancer_creer "$ST"
  [ "$CODE" = 0 ] || fail "relance : code $CODE : $SORTIE"
  ! grep -q '✘' <<< "$SORTIE" || fail "relance : un ✘ : $SORTIE"
  for n in 2 3 4 5 6 7 8 9 10; do
    grep -qE "✔ $n\\. .*\(déjà fait\)" <<< "$SORTIE" || fail "relance : l'étape $n n'est pas « déjà fait » : $SORTIE"
  done
  [ "$(compte 'pct create')" = 0 ] && [ "$(compte '^memoire-jeton creer')" = 0 ] && [ "$(compte '^memoire-jeton revoquer')" = 0 ] &&
    [ "$(compte 'ssh-keygen')" = 0 ] || fail "relance : create, creer, revoquer ou ssh-keygen lancés : $(journal | grep -E 'pct create|creer|revoquer|ssh-keygen' | head -n 3)"
  ! journal | grep -qE '^pct (set|start|reboot)' || fail "relance : le conteneur a été modifié : $(journal | grep -E '^pct (set|start|reboot)')"
  apres="$(cat "$ST/ct-125/root/.ssh/authorized_keys" "$ST/ct-124/root/.ssh/authorized_keys" "$ST/ct-126/home/portfolio/.ssh/authorized_keys" "$ST/ct-123/home/atelier/.ssh/known_hosts")"
  [ "$avant" = "$apres" ] || fail "relance : authorized_keys ou known_hosts modifiés"
  [ "$(lignes_cle atelier-dashu-admin "$ST/ct-125/root/.ssh/authorized_keys")" = 1 ] || fail "relance : ligne dupliquée"
  sans_jeton "relance"
  ok "relance sur un atelier complet : étapes 2 à 10 « déjà fait », aucun create / creer / revoquer / ssh-keygen, authorized_keys identiques, code 0"

  # -------- authorized_keys : une ligne de l'atelier qui change est remplacée, Hermès reste.
  nouvel_etat cle-changee
  printf 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAInouvelle0123456789abcdef atelier-dashu-admin\n' > "$ST/pub-atelier-dashu-admin"
  lancer_creer "$ST"
  [ "$CODE" = 0 ] || fail "clé changée : code $CODE : $SORTIE"
  ak="$ST/ct-125/root/.ssh/authorized_keys"
  [ "$(wc -l < "$ak" | tr -d ' ')" = 2 ] || fail "clé changée : deux lignes attendues (Hermès et l'atelier) : $(cat "$ak")"
  grep -q 'AAAAIhermes0123456789abcdef hermes-dashu-admin' "$ak" || fail "clé changée : Hermès modifié"
  grep -q 'AAAAInouvelle0123456789abcdef atelier-dashu-admin' "$ak" || fail "clé changée : la nouvelle clé n'est pas posée"
  ! grep -q 'AAAAIatelierdashuadmin' "$ak" || fail "clé changée : l'ancienne ligne de l'atelier reste"
  contient "$SORTIE" "remplacé" "clé changée"
  sans_jeton "clé changée"
  ok "authorized_keys : ligne de l'atelier changée remplacée, ligne d'Hermès intacte"

  # -------- Réparations.
  nouvel_etat montage-absent
  sed -i '/^mp0:/d' "$ST/pve/lxc/123.conf"
  lancer_creer "$ST"
  [ "$CODE" = 0 ] || fail "montage absent : code $CODE : $SORTIE"
  journal | grep -qF 'pct set 123 -mp0 ssd2:40,mp=/srv/atelier' || fail "montage absent : pct set -mp0 non lancé : $(journal | grep 'pct set')"
  [ "$(compte 'pct create')" = 0 ] || fail "montage absent : pct create"
  ! grep -qE '✔ 2\. .*déjà fait' <<< "$SORTIE" || fail "montage absent : l'étape 2 dit « déjà fait »"

  nouvel_etat volume-detache
  sed -i '/^mp0:/d' "$ST/pve/lxc/123.conf"
  printf 'unused0: ssd2:vm-123-disk-1\n' >> "$ST/pve/lxc/123.conf"
  lancer_creer "$ST"
  [ "$CODE" = 0 ] || fail "volume détaché : code $CODE : $SORTIE"
  journal | grep -qF 'pct set 123 -mp0 ssd2:vm-123-disk-1,mp=/srv/atelier' || fail "volume détaché : non remonté : $(journal | grep 'pct set')"
  ! journal | grep -qF 'ssd2:40' || fail "volume détaché : un nouveau volume a été créé"
  ok "réparations : montage absent recréé, volume « unused » remonté sans nouveau volume"

  nouvel_etat tun-absent
  sed -i '/^lxc\./d' "$ST/pve/lxc/123.conf"
  lancer_creer "$ST"
  [ "$CODE" = 0 ] || fail "tun absent : code $CODE : $SORTIE"
  [ "$(lignes_cle '^lxc.cgroup2.devices.allow: c 10:200 rwm$' "$ST/pve/lxc/123.conf")" = 1 ] &&
    [ "$(lignes_cle '^lxc.mount.entry: /dev/net/tun dev/net/tun none bind,create=file$' "$ST/pve/lxc/123.conf")" = 1 ] || fail "tun absent : lignes à poser une seule fois : $(cat "$ST/pve/lxc/123.conf")"
  [ "$(compte 'pct reboot 123')" = 1 ] || fail "tun absent : le conteneur doit redémarrer une fois"
  lancer_creer "$ST"
  [ "$CODE" = 0 ] || fail "tun, second passage : code $CODE"
  [ "$(lignes_cle '^lxc.mount.entry' "$ST/pve/lxc/123.conf")" = 1 ] || fail "tun : ligne ajoutée une seconde fois"
  [ "$(compte 'pct reboot 123')" = 1 ] || fail "tun : redémarrage inutile au second passage"
  # Avec un instantané : les lignes vont dans la section principale, avant « [ … ] ».
  nouvel_etat tun-instantane
  sed -i '/^lxc\./d' "$ST/pve/lxc/123.conf"
  printf '\n[avant]\narch: amd64\nlxc.cgroup2.devices.allow: c 10:200 rwm\nlxc.mount.entry: /dev/net/tun dev/net/tun none bind,create=file\nsnaptime: 1\n' >> "$ST/pve/lxc/123.conf"
  lancer_creer "$ST"
  [ "$CODE" = 0 ] || fail "tun avec instantané : code $CODE : $SORTIE"
  local principale
  principale="$(awk '/^\[/ {exit} {print}' "$ST/pve/lxc/123.conf")"
  [ "$(grep -c '^lxc.mount.entry' <<< "$principale")" = 1 ] && [ "$(grep -c '^lxc.cgroup2.devices.allow' <<< "$principale")" = 1 ] || fail "tun avec instantané : section principale : $principale"
  [ "$(grep -c 'snaptime: 1' "$ST/pve/lxc/123.conf")" = 1 ] || fail "tun avec instantané : l'instantané a été abîmé"
  ok "réparations : lignes tun posées une seule fois (un redémarrage), y compris avant un instantané"

  nouvel_etat secret-absent
  rm -f "$ST/secret-MEMOIRE_TOKEN"
  lancer_creer "$ST"
  [ "$CODE" = 0 ] || fail "secret absent : code $CODE : $SORTIE"
  [ "$(compte '^memoire-jeton revoquer atelier$')" = 1 ] || fail "secret absent : un seul « revoquer atelier » attendu : $(journal | grep revoquer)"
  [ "$(compte '^memoire-jeton creer atelier ecriture')" = 1 ] || fail "secret absent : un seul « creer atelier » attendu"
  [ "$(compte 'revoquer atelier-auto')" = 0 ] && [ "$(compte 'creer atelier-auto')" = 0 ] || fail "secret absent : atelier-auto ne devait pas être touché"
  [ -f "$ST/secret-MEMOIRE_TOKEN" ] || fail "secret absent : fichier non reposé"
  [ "$(journal | grep -nF 'revoquer atelier' | head -n 1 | cut -d: -f1)" -lt "$(journal | grep -nF 'creer atelier ecriture' | head -n 1 | cut -d: -f1)" ] || fail "secret absent : revoquer doit précéder creer"
  sans_jeton "secret absent"
  ok "réparations : fichier de secret absent avec jeton listé : revoquer puis creer, l'autre jeton intact"

  # -------- Jetons : deux lignes mem_ ou aucune en sortie de « creer » : rien d'écrit, étape ✘.
  for n in deux aucune; do
    nouvel_etat "jeton-$n"
    rm -f "$ST/secret-MEMOIRE_TOKEN"
    : > "$ST/jetons-liste"
    printf '%s\n' "$n" > "$ST/mode-creer"
    lancer_creer "$ST"
    [ "$CODE" != 0 ] || fail "jeton ($n lignes) : creer.sh doit finir en erreur"
    recap_ko 6
    [ ! -e "$ST/secret-MEMOIRE_TOKEN" ] || fail "jeton ($n) : un fichier de secret a été écrit"
    ! journal | grep -q 'valides=1' || fail "jeton ($n) : atelier-secret a reçu une ligne valide"
    sans_jeton "jeton ($n)"
    contient "$SORTIE" "pct enter 123" "récapitulatif"
  done
  ok "jetons : deux lignes mem_ ou aucune : rien d'écrit, étape 6 en ✘, code non nul, aucun jeton à l'écran"

  # -------- Clés publiques piégées : refusées, rien d'écrit chez dashu, la mémoire ou le portfolio.
  local piege i=0 trop
  trop="ssh-ed25519 $(printf 'A%.0s' $(seq 1 300)) c"
  for piege in $'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIpiege0123456789abc piege\nssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIsecond0123456789abc deux' \
    "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQC0123456789 piege" \
    'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIpiege0123456789abc pi"ege' \
    'command="id" ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIpiege0123456789abc piege' \
    "$trop"; do
    i=$((i + 1))
    nouvel_etat "cle-piegee-$i"
    for n in atelier-dashu-admin atelier-memoire-admin atelier-portfolio atelier-deploy; do
      : > "$ST/key-$n"
      printf '%s\n' "$piege" > "$ST/pub-$n"
    done
    : > "$ST/jetons-liste"
    lancer_creer "$ST"
    [ "$CODE" != 0 ] || fail "clé piégée $i : creer.sh doit finir en erreur"
    recap_ko 7
    [ "$(cat "$ST/ct-125/root/.ssh/authorized_keys")" = "$(cat "$ST0/ct-125/root/.ssh/authorized_keys")" ] || fail "clé piégée $i : dashu modifié"
    [ "$(cat "$ST/ct-124/root/.ssh/authorized_keys")" = "$(cat "$ST0/ct-124/root/.ssh/authorized_keys")" ] || fail "clé piégée $i : la mémoire modifiée"
    [ "$(cat "$ST/ct-126/home/portfolio/.ssh/authorized_keys")" = "$(cat "$ST0/ct-126/home/portfolio/.ssh/authorized_keys")" ] || fail "clé piégée $i : le portfolio modifié"
    [ ! -e "$ST/ct-123/home/atelier/.ssh/known_hosts" ] || [ "$(cat "$ST/ct-123/home/atelier/.ssh/known_hosts")" = "$(cat "$ST0/ct-123/home/atelier/.ssh/known_hosts")" ] || fail "clé piégée $i : known_hosts modifié"
  done
  ok "clé publique piégée (seconde ligne, ssh-rsa, guillemet, options, plus de 300 caractères) : refusée, aucune écriture chez dashu, la mémoire ou le portfolio"

  # -------- IP piégées : refusées, rien n'est autorisé.
  i=0
  for piege in "100.128.0.1" "10.0.0.1" "100.64.0.256" "100.64.0.01" "100.64.0.1 100.64.0.2" $'\n100.64.0.9'; do
    i=$((i + 1))
    nouvel_etat "ip-piegee-$i"
    printf '%s\n' "$piege" > "$ST/ip"
    lancer_creer "$ST"
    [ "$CODE" != 0 ] || fail "IP piégée « $piege » : creer.sh doit finir en erreur"
    recap_ko 4
    [ "$(cat "$ST/ct-125/root/.ssh/authorized_keys")" = "$(cat "$ST0/ct-125/root/.ssh/authorized_keys")" ] || fail "IP « $piege » : dashu modifié"
    [ "$(cat "$ST/ct-124/root/.ssh/authorized_keys")" = "$(cat "$ST0/ct-124/root/.ssh/authorized_keys")" ] || fail "IP « $piege » : la mémoire modifiée"
    [ "$(cat "$ST/ct-126/home/portfolio/.ssh/authorized_keys")" = "$(cat "$ST0/ct-126/home/portfolio/.ssh/authorized_keys")" ] || fail "IP « $piege » : le portfolio modifié"
    grep -qE '✘ 7. .*non tentée' <<< "$SORTIE" || fail "IP « $piege » : l'étape 7 (clés) devait être non tentée"
  done
  # Une première ligne valable suivie d'autre chose : seule la première ligne compte.
  nouvel_etat ip-deux-lignes
  printf '100.64.0.7\nligne-en-plus; rm -rf /\n' > "$ST/ip"
  lancer_creer "$ST"
  [ "$CODE" = 0 ] || fail "IP suivie d'une ligne en trop : code $CODE : $SORTIE"
  ! grep -rqF 'rm -rf' "$ST/ct-125" "$ST/ct-124" "$ST/ct-126" "$ST/ct-123" || fail "la ligne en trop est arrivée dans un fichier d'un conteneur"
  ok "IP piégée (100.128, 10.x, octet 256, zéro de tête, deux adresses, ligne vide en tête) : refusée, rien d'autorisé ; ligne en trop jamais utilisée"

  # -------- Code de sortie non nul s'il reste un ✘ : déjà vu ci-dessus ; une étape qui n'a pas abouti saute les suivantes.
  nouvel_etat conteneur-prive
  sed -i 's/^unprivileged: 1/unprivileged: 0/' "$ST/pve/lxc/123.conf"
  lancer_creer "$ST"
  [ "$CODE" != 0 ] || fail "conteneur privilégié : creer.sh doit finir en erreur"
  recap_ko 2
  contient "$SORTIE" "non tentée" "étapes suivantes"
  contient "$SORTIE" "pct enter 123" "récapitulatif"
  [ "$(compte 'pct create')" = 0 ] || fail "conteneur privilégié : pct create"
  ok "un conteneur privilégié n'est jamais complété : ✘ à l'étape 2, étapes suivantes non tentées, code non nul"
}

# ====================================================================
# Section : atelier-installation (CI : --archive, en root)
# ====================================================================

section_atelier_installation() {
  local ARCHIVE_TEST="$1" f d c
  etape "atelier-installation : install.sh --archive pour de vrai (CI, root)"
  [ -n "$LINUX" ] || fail "atelier-installation : Linux seulement (elle installe l'atelier pour de bon)"
  [ -n "$EST_ROOT" ] || fail "atelier-installation : à executer en root (sudo bash tests/deploy/atelier.sh --archive <archive>)"
  [ -f "$ARCHIVE_TEST" ] || fail "archive introuvable : $ARCHIVE_TEST"
  # grep sans -q : il lit toute la liste (avec pipefail, -q ferait échouer tar par SIGPIPE).
  tar -tzf "$ARCHIVE_TEST" | grep '^dashu/deploy/atelier/hooks/controle-push.sh$' > /dev/null || fail "l'archive ne porte pas deploy/atelier/hooks"
  tar -tzf "$ARCHIVE_TEST" | grep '^dashu/deploy/atelier/install.sh$' > /dev/null || fail "l'archive ne porte pas deploy/atelier"
  bash deploy/atelier/install.sh --archive "$ARCHIVE_TEST" --sans-tailscale --sans-claude --sans-rust > /dev/null ||
    fail "install.sh --archive a échoué"
  # Relancé : met à jour sans rien casser.
  bash deploy/atelier/install.sh --archive "$ARCHIVE_TEST" --sans-tailscale --sans-claude --sans-rust > /dev/null ||
    fail "install.sh relancé a échoué"

  verifier() { # verifier <chemin> <propriétaire:groupe> <droits>
    [ -e "$1" ] || fail "$1 manque"
    [ "$(stat -c %U:%G "$1")" = "$2" ] || fail "$1 : propriétaire $(stat -c %U:%G "$1") au lieu de $2"
    [ "$(stat -c %a "$1")" = "$3" ] || fail "$1 : droits $(stat -c %a "$1") au lieu de $3"
  }
  # Le « Modèle de données » de la SPEC.
  verifier /srv/atelier root:root 755
  verifier /srv/atelier/profils root:root 755
  verifier /srv/atelier/code root:root 755
  verifier /srv/atelier/cache atelier:atelier 755
  for d in cargo npm ci; do verifier "/srv/atelier/cache/$d" atelier:atelier 755; done
  for c in compte1 compte2; do
    verifier "/srv/atelier/profils/$c" atelier:atelier 700
    verifier "/srv/atelier/code/$c" atelier:atelier 755
  done
  verifier /etc/atelier root:root 755
  verifier /etc/atelier/secrets root:root 700
  verifier /etc/claude-code root:root 755
  verifier /etc/claude-code/managed-settings.json root:root 644
  verifier /etc/claude-code/CLAUDE.md root:root 644
  verifier /home/atelier/.ssh atelier:atelier 700
  verifier /var/lib/atelier root:root 755
  verifier /var/lib/atelier/taildrop root:root 700
  verifier /usr/local/lib/atelier root:root 755
  verifier /usr/local/lib/atelier/hooks root:root 755
  ok "dossiers et propriétaires du « Modèle de données »"

  # atelier existe, sans sudo.
  id atelier > /dev/null 2>&1 || fail "l'utilisateur atelier n'existe pas"
  ! id -nG atelier | tr ' ' '\n' | grep -xE 'sudo|wheel|adm|root' > /dev/null || fail "atelier appartient à un groupe d'administration : $(id -nG atelier)"
  ! grep -rsE '(^|[[:space:]])atelier([[:space:]]|$)' /etc/sudoers /etc/sudoers.d > /dev/null || fail "atelier figure dans la configuration de sudo"
  [ "$(id -u atelier)" -ne 0 ] || fail "atelier a l'identifiant 0"
  ok "atelier : utilisateur ordinaire, sans sudo"

  # Les hooks : copiés en 0755 à root, tous ceux du dépôt, et les chemins du réglage imposé existent.
  for f in deploy/atelier/hooks/*.sh; do
    verifier "/usr/local/lib/atelier/hooks/$(basename "$f")" root:root 755
    cmp -s "$f" "/usr/local/lib/atelier/hooks/$(basename "$f")" || fail "$f : copie installée différente"
  done
  verifier /usr/local/lib/atelier/memoire-entetes root:root 755
  while IFS= read -r f; do
    [ -x "$f" ] || fail "le réglage imposé appelle $f, absent ou non exécutable"
  done < <(jq -r '[.statusLine.command, (.hooks[][].hooks[].command)] | .[]' /etc/claude-code/managed-settings.json)
  jq empty /etc/claude-code/managed-settings.json || fail "managed-settings.json installé : JSON invalide"
  # Les commandes.
  for f in atelier-connexion atelier-etat atelier-update atelier-secret atelier-taildrop atelier-claudemd; do
    verifier "/usr/local/sbin/$f" root:root 755
  done
  for f in atelier-ci atelier-dashu atelier-memoire atelier-portfolio; do
    verifier "/usr/local/bin/$f" root:root 755
  done
  ok "hooks copiés en 0755 à root, appelés par chemin absolu ; managed-settings.json à root, lisible ; commandes en place"

  # Les unités.
  for f in atelier@.service atelier-etat.service atelier-etat.timer atelier-update.service atelier-update.timer \
    atelier-taildrop.service atelier-taildrop.timer; do
    verifier "/etc/systemd/system/$f" root:root 644
    cmp -s "deploy/atelier/$f" "/etc/systemd/system/$f" || fail "$f : unité installée différente"
  done
  for f in atelier-etat.timer atelier-update.timer atelier-taildrop.timer; do
    systemctl is-enabled --quiet "$f" || fail "$f n'est pas activée"
  done
  for c in compte1 compte2; do
    systemctl is-enabled --quiet "atelier@$c" || fail "atelier@$c n'est pas activée"
  done
  [ "$(cat /etc/atelier/branch)" = v1 ] || fail "/etc/atelier/branch : $(cat /etc/atelier/branch)"
  ok "sept unités en place, trois minuteries et deux serveurs activés"
}

# ====================================================================
# Lancement
# ====================================================================

CHOISIES=()
ARCHIVE=""
while [ $# -gt 0 ]; do
  case "$1" in
    --section) CHOISIES+=("${2:?--section <nom>}"); shift ;;
    --archive) ARCHIVE="$(realpath "${2:?--archive <fichier>}")" && shift ;;
    *) echo "option inconnue : $1" >&2; exit 2 ;;
  esac
  shift
done
# --archive seule : l'installation pour de vrai (sections ordinaires : sans option).
if [ ${#CHOISIES[@]} -eq 0 ]; then
  if [ -n "$ARCHIVE" ]; then CHOISIES=(atelier-installation); else CHOISIES=("${SECTIONS[@]}"); fi
fi

for s in "${CHOISIES[@]}"; do
  case " ${TOUTES[*]} " in *" $s "*) ;; *) fail "section inconnue : $s (sections : ${TOUTES[*]})" ;; esac
  if [ "$s" = atelier-installation ]; then
    [ -n "$ARCHIVE" ] || fail "atelier-installation demande --archive <archive>"
    section_atelier_installation "$ARCHIVE"
  else
    "section_${s//-/_}"
  fi
done

printf '
OK : tests/deploy/atelier.sh (%s)
' "${CHOISIES[*]}"
