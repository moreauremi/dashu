#!/usr/bin/env bash
# Essai de deploy/panneau/installer.sh : de faux tailscale, systemctl, ssh… dans un dossier
# temporaire, et la vraie page derrière de vraies requêtes. Sans root ni réseau.
#
#   bash tests/deploy/panneau-installer.sh
set -euo pipefail
cd "$(dirname "$0")/../.."
T="$(mktemp -d)"
finir() {
  # shellcheck disable=SC2046 # des numéros de processus
  [ ! -s "$T/pids" ] || kill $(cat "$T/pids") 2>/dev/null || true
  rm -rf "$T"
}
trap finir EXIT
fail() { echo "ÉCHEC : $*" >&2 && cat "$T/sortie" >&2 && exit 1; }
C=0123456789012345678901234567890123456789

mkdir -p "$T/bin" "$T/etc/systemd" "$T/run"
faux() { printf '#!/usr/bin/env bash\n%s\n' "$2" >"$T/bin/$1" && chmod +x "$T/bin/$1"; }
faux id '[ "$1" = -u ] && echo 0 || exit 0'
faux pct ''
faux userdel ''
faux ip 'echo "192.168.1.76 dev vmbr0 src 192.168.1.201 uid 0"'
faux ssh-keyscan 'echo "[192.168.1.76]:22022 ssh-ed25519 AAAA"'
faux ssh "[ -f $T/pc-pret ] && echo '{\"machine\": {}}'"
# Seuls les fichiers du dépôt viennent de « GitHub » ; le reste va à la vraie page.
faux curl "for a; do case \"\$a\" in https://raw*) u=\"\${a#*/$C/}\" ;; esac; done
[ -n \"\${u:-}\" ] || exec /usr/bin/curl \"\$@\"
while [ \"\$1\" != -o ]; do shift; done; cp \"$PWD/\$u\" \"\$2\""
faux tailscale "echo \"\$*\" >>$T/tailscale.log
case \"\$*\" in
  'status --json') cat $T/status.json ;;
  'serve status --json') cat $T/serve.json ;;
esac"
faux systemctl "echo \"\$*\" >>$T/systemctl.log
[ \"\$*\" = 'restart panneau-agent panneau-web' ] || exit 0
[ -z \"\$(cat $T/pids 2>/dev/null)\" ] || kill \$(cat $T/pids) 2>/dev/null
sleep 0.3
sed -i -e 's#^SOCKET = .*#SOCKET = \"$T/run/agent.sock\"#' -e 's#^LXC = .*#LXC = \"$T/lxc\"#' -e 's#^PC = .*#PC = \"$T/rien\"#' -e 's#^UTILISATEUR = .*#UTILISATEUR = \"$(command id -un)\"#' $T/lib/panneau-agent
python3 -I $T/lib/panneau-agent >$T/agent.log 2>&1 & echo \$! >$T/pids
( set -a; . $T/etc/panneau.env; exec python3 -I $T/lib/panneau-web >/dev/null 2>&1 ) & echo \$! >>$T/pids"
# Le vrai agent, sous l'utilisateur de l'essai, avec un faux conteneur « atelier ».
mkdir "$T/lxc"
echo 'hostname: atelier' >"$T/lxc/123.conf"
python3 - >"$T/status.json" <<'E'
import json
def pair(nom, os_, ip, tags=None, uid=7):
    return {"HostName": nom, "OS": os_, "UserID": uid, "TailscaleIPs": [ip, "fd7a::" + ip[-1]], **({"Tags": tags} if tags else {})}
print(json.dumps({"BackendState": "Running", "Self": {"DNSName": "pve.exemple.ts.net.", "UserID": 7},
    "User": {"7": {"LoginName": "remi@example.test"}},
    "Peer": {"a": pair("iphone", "iOS", "100.64.0.1"), "b": pair("dashu", "linux", "100.64.0.2"),
             "c": pair("pc", "windows", "100.64.0.3", ["tag:pc"]), "d": pair("ami", "iOS", "100.64.0.4", uid=8)}}))
E
echo null >"$T/serve.json"
sed -e "s#^export PATH=.*#export PATH=$T/bin:/usr/bin:/bin#" -e "s#^LIB=.*#LIB=$T/lib#" -e "s#^UNITES=.*#UNITES=$T/etc/systemd#" \
  -e "s#/etc/panneau#$T/etc/panneau#g" deploy/panneau/installer.sh >"$T/installer.sh"
grep -q "$T/etc/panneau.env" "$T/installer.sh" || fail "la copie d'essai écrit dans le vrai /etc"
installer() { bash "$T/installer.sh" "$@" >"$T/sortie" 2>&1; }
# La page installée parle à la fausse socket.
sed -i "s#install -m 0644 \"\$TRAVAIL/index.html\"#sed -i 's|/run/panneau|$T/run|' \"\$LIB/panneau-web\"; &#" "$T/installer.sh"

! installer || fail "sans commit"
echo '{"TCP": {"8443": {"HTTPS": true}}, "Web": {"pve.exemple.ts.net:8443": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:9"}}}}}' >"$T/serve.json"
! installer --commit "$C" || fail "port déjà pris"
[ ! -e "$T/lib" ] || fail "port pris : rien ne doit être installé"
echo null >"$T/serve.json"

installer --commit "$C" --pc 192.168.1.76 || fail "installation"
curl -fsS -X POST -H 'Host: pve.exemple.ts.net:8443' -H 'Origin: https://pve.exemple.ts.net:8443' -H 'Tailscale-User-Login: remi@example.test' \
  -H 'X-Forwarded-For: 100.64.0.1' http://127.0.0.1:8091/arreter/1-1 | grep -qF '"deja": true' || fail "ordre d'arrêt, de la page à l'agent"
grep -qx 'PANNEAU_APPAREILS=100.64.0.1,fd7a::1' "$T/etc/panneau.env" || fail "appareils : $(cat "$T/etc/panneau.env")"
grep -qF 'iphone (iOS)' "$T/sortie" || fail "liste des appareils"
grep -qF 'https://pve.exemple.ts.net:8443' "$T/sortie" || fail "adresse"
grep -qx 'serve --bg --https=8443 http://127.0.0.1:8091' "$T/tailscale.log" || fail "publication"
# La commande du PC : sa ligne passe le contrôle d'installer-pc.sh.
ligne="$(sed -n "s/.*--ligne '\(.*\)'$/\1/p" "$T/sortie")"
bash -c "$(grep -E '^(AGENT|OCTET|LIGNE_RE)=' deploy/panneau/installer-pc.sh)"'; [[ "$1" =~ $LIGNE_RE ]] && [ "${BASH_REMATCH[1]}" = 192.168.1.201 ]' _ "$ligne" ||
  fail "ligne pour le PC : $ligne"
[ ! -e "$T/etc/panneau/pc" ] || fail "PC relié trop tôt"

touch "$T/pc-pret"
installer --commit "$C" --pc 192.168.1.76 || fail "second passage"
grep -qF 'PC gaming relié' "$T/sortie" || fail "PC non relié"
grep -qx 'IPAddressAllow=192.168.1.76' "$T/etc/systemd/panneau-agent.service.d/pc.conf" || fail "réseau de l'agent"

echo '{"TCP": {"8443": {"HTTPS": true}}, "Web": {"pve.exemple.ts.net:8443": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:8091"}}}}}' >"$T/serve.json"
installer --retirer || fail "retrait"
grep -qx 'serve --https=8443 off' "$T/tailscale.log" || fail "publication gardée"
[ ! -e "$T/lib" ] && [ ! -e "$T/etc/panneau" ] && [ ! -e "$T/etc/panneau.env" ] || fail "restes après le retrait"
echo "installation du panneau : ok"
