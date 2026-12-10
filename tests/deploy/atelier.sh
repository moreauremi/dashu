#!/usr/bin/env bash
# Test de deploy/atelier (Claude Code sur le serveur, conteneur « atelier »).
#
#   bash tests/deploy/atelier.sh                      toutes les sections
#   bash tests/deploy/atelier.sh --section hooks      une section (voir SECTIONS)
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
# Prérequis : bash, curl, jq, python3 (le faux service). Aucun jeton réel : tout
# est fabriqué ici. N'écrit que dans un dossier temporaire.
set -euo pipefail

ICI="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ICI"
HOOKS="$ICI/deploy/atelier/hooks"
SECTIONS=(hooks-statique hooks)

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
  command -v jq > /dev/null 2>&1 || fail "jq est nécessaire (les hooks s'en servent)"
  command -v curl > /dev/null 2>&1 || fail "curl est nécessaire"
  PY="$(trouver_python)" || fail "python3 est nécessaire (faux service mémoire)"
  REAL_CURL="$(command -v curl)"

  # TMP et PID_SERVICE restent globaux : le nettoyage tourne à la sortie du script.
  TMP="$(mktemp -d "${TMPDIR:-/tmp}/atelier-test.XXXXXX")"
  PID_SERVICE=""
  # shellcheck disable=SC2064
  trap "kill \$PID_SERVICE 2>/dev/null || true; rm -rf '$TMP'" EXIT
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
  [ "$(jq -c '[.[] | [.compte, .fenetre, .pourcentage]]' "$corps")" = '[["compte1","five_hour",50],["compte1","seven_day",10]]' ] || fail "corps du relevé : $(cat "$corps")"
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
  [ "$(jq -c '[.[] | [.compte, .fenetre, .pourcentage]]' "$corps")" = '[["compte2","five_hour",95.5],["compte2","seven_day",30]]' ] || fail "releve : corps : $(cat "$corps")"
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
# Lancement
# ====================================================================

CHOISIES=()
while [ $# -gt 0 ]; do
  case "$1" in
    --section) CHOISIES+=("${2:?--section <nom>}"); shift ;;
    *) echo "option inconnue : $1" >&2; exit 2 ;;
  esac
  shift
done
[ ${#CHOISIES[@]} -gt 0 ] || CHOISIES=("${SECTIONS[@]}")

for s in "${CHOISIES[@]}"; do
  case " ${SECTIONS[*]} " in *" $s "*) ;; *) fail "section inconnue : $s (sections : ${SECTIONS[*]})" ;; esac
  "section_${s//-/_}"
done

printf '\nOK : tests/deploy/atelier.sh (%s)\n' "${CHOISIES[*]}"
