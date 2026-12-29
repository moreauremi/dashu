#!/usr/bin/env bash
# Test du tri des fichiers changés (.github/tri-ci.sh) et des conditions de
# `publier` et de `demo` (ci.yml), chaque cas joué. Lancé par la CI et à la main.
set -euo pipefail
cd "$(dirname "$0")/../.."
fail() { echo "ÉCHEC : $*" >&2; exit 1; }

# cas <jobs attendus> <fichier...>
cas() {
  local attendu="$1" obtenu
  shift
  obtenu="$(printf '%s\n' "$@" | bash .github/tri-ci.sh | sed -n 's/=true$//p' | paste -sd' ')"
  [ "$obtenu" = "$attendu" ] || fail "$* : « $obtenu » au lieu de « $attendu »"
}
TOUT="code rust scripts demo complet"
cas "" README.md docs/SERVEUR.md
cas "" ios/Survol/App.swift SPEC.md
cas "rust" ios/SurvolKit/Sources/SurvolKit/Essai/notes.json
cas "rust" tests/integration/annonces.rs README.md
cas "rust demo" tests/demo.rs
cas "code rust" src/notes/mod.rs static/css/app.css templates/base.html .sqlx/query-0.json README.md
cas "code rust demo" src/demo/seed.rs
cas "code rust demo" migrations/0001_a.sql
cas "code rust scripts" deploy/lxc/dashu-update
cas "code rust scripts" deploy/hermes/SKILL.md
cas "code rust scripts" tests/deploy/memoire.sh
cas "code rust scripts" src/memoire/vecteurs/modele.sha256
cas "code rust scripts" src/main.rs
cas "code rust scripts demo" src/notes/mod.rs src/demo/mod.rs deploy/lxc/install.sh
# Dans le doute, tout.
for f in Cargo.toml Cargo.lock build.rs Dockerfile .dockerignore rust-toolchain.toml .cargo/config.toml \
  .github/workflows/ci.yml .github/tri-ci.sh package.json scripts/build-assets.mjs inconnu nouveau/dossier.rs "" '"src/\303\251.rs"'; do
  cas "$TOUT" "$f"
  cas "$TOUT" src/notes/mod.rs "$f" README.md
done
[ "$(bash .github/tri-ci.sh </dev/null | grep -c '=true$')" = 5 ] || fail "liste vide : tout"
[ "$(bash .github/tri-ci.sh tout | grep -c '=true$')" = 5 ] || fail "tout"
[ "$(bash .github/tri-ci.sh rien | grep -c '=false$')" = 5 ] || fail "rien"
! bash .github/tri-ci.sh autre 2>/dev/null || fail "argument inconnu : refusé"
[ "$(printf 'src/a.rs\nCargo.toml' | bash .github/tri-ci.sh | grep -c '=true$')" = 5 ] || fail "dernière ligne sans fin de ligne"

# Les conditions de publier et de demo, lues dans ci.yml et jouées pour chaque
# résultat possible de chaque job. Jamais après un échec, une annulation ou un
# saut que le tri n'a pas voulu ; jamais hors d'un envoi.
python3 - <<'P'
import itertools, re, sys
texte = open(".github/workflows/ci.yml", encoding="utf-8").read()
def condition(job):
    bloc = re.search(rf"^  {job}:\n(.*?)(?=^  [a-z][a-z-]*:\n|\Z)", texte, re.S | re.M).group(1)
    besoins = re.search(r"^    needs: \[(.*)\]$", bloc, re.M).group(1).replace(" ", "").split(",")
    cond = re.search(r"^    if: >-\n((?:      .*\n)+)", bloc, re.M).group(1)
    cond = " ".join(cond.split())
    lus = set(re.findall(r"needs\.([a-z-]+)\.", cond))
    assert lus == set(besoins), f"{job} : needs {sorted(besoins)}, condition {sorted(lus)}"
    py = cond.replace("!cancelled()", "(not annule)").replace("&&", " and ").replace("||", " or ")
    py = re.sub(r"needs\.([a-z-]+)\.result", r"R['\1']", py)
    py = re.sub(r"needs\.changements\.outputs\.([a-z]+)", r"S['\1']", py)
    py = py.replace("startsWith(github.ref, 'refs/tags/v')", "ref.startswith('refs/tags/v')")
    py = py.replace("github.event_name", "evt").replace("github.ref", "ref")
    return compile(py, job, "eval"), besoins
ETATS = ["success", "skipped", "failure", "cancelled"]
n = 0
for job in ("publier", "demo"):
    code, besoins = condition(job)
    for etats in itertools.product(ETATS, repeat=len(besoins)):
        R = dict(zip(besoins, etats))
        for c, s, d in itertools.product(["true", "false"], repeat=3):
            for evt, ref, annule in (("push", "refs/heads/v1", False), ("push", "refs/tags/v1.2.3", False),
                                     ("push", "refs/heads/autre", False), ("schedule", "refs/heads/v1", False),
                                     ("workflow_dispatch", "refs/heads/v1", False), ("pull_request", "refs/pull/1/merge", False),
                                     ("push", "refs/heads/v1", True)):
                S = {"code": c, "scripts": s, "demo": d}
                permis = ("refs/heads/v1", "refs/tags/v1.2.3") if job == "publier" else ("refs/heads/v1",)
                attendu = evt == "push" and ref in permis and not annule
                if job == "publier":
                    attendu = attendu and c == "true"
                for b in besoins:
                    voulu = {"scripts": s, "demo-statique": d}.get(b) == "false"
                    attendu = attendu and (R[b] == "success" or (voulu and R[b] == "skipped"))
                obtenu = eval(code, {}, {"R": R, "S": S, "evt": evt, "ref": ref, "annule": annule})
                n += 1
                if bool(obtenu) != attendu:
                    sys.exit(f"ÉCHEC : {job} {R} {S} {evt} {ref} annulé={annule} : {obtenu} au lieu de {attendu}")
print(f"ok : conditions de publier et de demo, {n} cas")
P
echo "ok : tri des fichiers changés"
