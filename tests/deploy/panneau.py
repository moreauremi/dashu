#!/usr/bin/env python3
"""Essai de deploy/panneau : l'agent sur de vrais processus (un faux conteneur « atelier »,
un faux claude) et la page derrière de vraies requêtes. Sans root ni réseau.

    python3 tests/deploy/panneau.py
"""
import hashlib
import http.client
import importlib.machinery
import importlib.util
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import unittest.mock

sys.dont_write_bytecode = True
ICI = pathlib.Path(__file__).resolve().parents[2] / "deploy/panneau"


def charger(nom):
    chargeur = importlib.machinery.SourceFileLoader(nom.replace("-", "_"), str(ICI / nom))
    module = importlib.util.module_from_spec(importlib.util.spec_from_loader(chargeur.name, chargeur))
    chargeur.exec_module(module)
    return module


agent, web = charger("panneau-agent"), charger("panneau-web")
COMPTE, HOTE, APPAREIL = "remi@example.test", "pve.exemple.ts.net:8443", "100.64.0.7"


class Panneau(unittest.TestCase):
    def setUp(self):
        self.t = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.t)
        agent.CGROUP, agent.LXC = str(self.t / "cg"), str(self.t / "lxc")
        (self.t / "lxc").mkdir()
        (self.t / "cg/123/ns/init.scope").mkdir(parents=True)
        (self.t / "lxc/123.conf").write_text("hostname: atelier\nmemory: 8192\ncores: 4\n[avant]\nmemory: 1\n")
        (self.t / "lxc/100.conf").write_text("hostname: hermes\nmemory: 2048\n")
        (self.t / "cg/123/memory.current").write_text("3000000\n")
        (self.t / "cg/123/memory.stat").write_text("anon 5\ninactive_file 1000000\n")
        (self.t / "cg/123/cpu.stat").write_text("usage_usec 1000\n")
        agent.MESURES = agent.Mesures()
        agent.AGE_MIN = 0
        agent.PC = str(self.t / "pc")
        # Un faux claude qui lance un travail : un shell, un « cargo » sourd à SIGTERM et son enfant.
        for nom in ("claude", "cargo"):
            shutil.copy("/bin/bash", self.t / nom)
        (self.t / "travail.sh").write_text(f"{self.t}/cargo -c 'trap \"\" TERM; sleep 300 & while :; do sleep 0.1; done' test --locked\ntrue\n")
        self.claude = subprocess.Popen([self.t / "claude", "-c", f"bash {self.t}/travail.sh & wait; sleep 300; true"], start_new_session=True)
        self.addCleanup(self.finir)
        self.attendre(lambda: any(p["nom"] == "sleep" for p in self.relever().values()))

    def finir(self):
        for p in self.relever().values():
            try:
                os.kill(p["pid"], 9)
            except ProcessLookupError:
                pass
        self.claude.kill()
        self.claude.wait()

    def relever(self):
        """Les processus du faux conteneur : ceux de la session du faux claude."""
        r = []
        for n in filter(str.isdigit, os.listdir("/proc")):
            try:
                if os.getsid(int(n)) == self.claude.pid:
                    r.append(n)
            except OSError:
                pass
        (self.t / "cg/123/ns/cgroup.procs").write_text("\n".join(r))
        return agent.du_conteneur("123")

    def attendre(self, vrai):
        for _ in range(100):
            if vrai():
                return
            time.sleep(0.05)
        self.fail("rien au bout de 5 secondes")

    def test_etat(self):
        self.relever()
        e = agent.etat()
        json.dumps(e)
        hermes, atelier = e["conteneurs"]
        self.assertEqual((hermes["nom"], hermes["allume"]), ("hermes", False))
        self.assertEqual((atelier["allume"], atelier["memoire"], atelier["memoire_max"]), (True, 2000000, 8 << 30))
        self.assertGreater(e["hote"]["memoire_max"], e["hote"]["memoire"])
        self.assertIsNone(e["pc"])
        time.sleep(0.1)
        self.assertIsNotNone(agent.etat()["hote"]["cpu"])
        travail, session = e["travaux"]
        self.assertEqual((travail["nom"], travail["session"]), ("Essais", False))
        self.assertTrue(travail["commande"].startswith("cargo "), travail["commande"])
        self.assertEqual((session["nom"], session["session"]), ("Session Claude", True))

    def test_arreter_le_travail_garde_la_session(self):
        avant = self.relever()
        travail, session = agent.travaux(avant)
        self.assertEqual(agent.arreter(travail["id"], self.relever), {"ok": True})
        noms = [p["nom"] for p in self.relever().values()]
        self.assertNotIn("cargo", noms)
        self.assertIn("claude", noms)
        self.assertIsNone(self.claude.poll())
        # Déjà fini : rien à faire, et rien d'autre n'est touché.
        self.assertEqual(agent.arreter(travail["id"]), {"ok": True, "deja": True})
        self.assertEqual(agent.arreter(session["id"], self.relever, attente=0.5), {"ok": True})
        self.assertIsNotNone(self.claude.wait(2))

    def test_seuls_les_travaux_de_la_liste(self):
        self.relever()
        moi = agent.processus(os.getpid())
        for piege in (f"{moi['pid']}-{moi['debut']}", f"{self.claude.pid}-1"):
            self.assertEqual(agent.arreter(piege), {"ok": True, "deja": True})
        for piege in ("", "1", "-1-5", "1-1;ls", "1-1\n"):
            self.assertEqual(agent.arreter(piege), {"erreur": "travail inconnu"})
        for ordre in ("", "etat x", "arreter", "arreter 1 2", "redemarrer 101"):
            self.assertEqual(agent.repondre(ordre), {"erreur": "ordre inconnu"})
        self.assertIsNone(self.claude.poll())

    def test_rien_ne_survit(self):
        """Un travail sourd à SIGTERM qui lance sans cesse, détaché et orphelin compris."""
        self.finir()
        (self.t / "travail.sh").write_text("trap '' TERM\nwhile :; do (sleep 301 &); setsid sleep 302 & sleep 0.02; done\n")
        self.claude = subprocess.Popen([self.t / "claude", "-c", f"setsid bash {self.t}/travail.sh & wait; sleep 300; true"], start_new_session=True)
        # Le vrai conteneur a son groupe de contrôle ; ici, tout ce qui descend de l'essai ou porte sa marque.
        def relever():
            tous = {int(n): agent.processus(int(n)) for n in os.listdir("/proc") if n.isdigit()}
            return {n: p for n, p in tous.items() if p and n != os.getpid() and p["debut"] >= debut}
        debut = agent.processus(self.claude.pid)["debut"]
        self.relever = relever
        self.attendre(lambda: sum(p["nom"] == "sleep" for p in relever().values()) > 20)
        (travail, _), = [r for r in ((p, s) for s, e in agent.racines_claude(relever()) for p in e)]
        cible = agent.identifiant(travail)
        self.assertEqual(agent.arreter(cible, relever, lambda: {cible: (travail, False)}), {"ok": True})
        avant = {n for n, p in relever().items() if p["nom"] == "bash"}
        self.assertNotIn(travail["pid"], avant)
        self.assertIsNone(self.claude.poll())

    def test_une_ligne_de_commande_sans_fin(self):
        lu = []
        self.addCleanup(setattr, agent, "lire", agent.lire)
        agent.lire = lambda chemin, defaut="", limite=0: lu.append(limite) or "x" * limite
        self.assertEqual(len(agent.commande({"pid": 1, "debut": 2, "nom": "x"})), 160)
        self.assertEqual(lu, [4096])

    def test_atelier_introuvable(self):
        (self.t / "lxc/123.conf").unlink()
        with self.assertRaises(RuntimeError):
            agent.arreter("1-1")

    def test_un_numero_reattribue_n_est_pas_touche(self):
        faux = dict(agent.processus(self.claude.pid), debut=1)
        self.assertEqual(agent.signaler([faux], 9), [])
        self.assertIsNone(self.claude.poll())


    def test_le_pc(self):
        """L'hôte passe par un faux ssh qui lance la vraie commande forcée, sur les vrais processus."""
        (self.t / "pc").write_text("192.168.1.76\n")
        ssh = self.t / "ssh"
        ssh.write_text(f"""#!/bin/sh
echo "$*" >>{self.t}/appels
shift
SSH_ORIGINAL_COMMAND="$2" exec python3 -I {ICI}/panneau-agent build
""")
        ssh.chmod(0o755)
        agent.SSH, agent.PC_DISTANT = [str(ssh)], agent.PcDistant()
        self.attendre(lambda: agent.PC_DISTANT.lire()[0]["joignable"])
        pc, liste = agent.PC_DISTANT.lire()
        self.assertGreater(pc["memoire_max"], 0)
        self.assertTrue(all(t["lieu"] == "pc" and t["id"].startswith("pc-") for t in liste))
        self.assertEqual((self.t / "appels").read_text().splitlines()[0], "-- 192.168.1.76 etat")
        self.assertEqual(agent.repondre("arreter pc-1-1"), {"ok": True})
        self.assertEqual(agent.repondre("arreter pc-1;ls"), {"erreur": "travail inconnu"})
        # Un travail du PC : ce que lance l'utilisateur, sans la commande du panneau elle-même.
        self.assertFalse(any("panneau-agent" in t["commande"] for t in liste))
        # Un PC éteint, ou qui répond n'importe quoi.
        for reponse in ("exit 255", "echo '[1]'", "yes", "echo '{\"machine\": {\"cpu\": 1, \"fils\": 1e999}}'", "echo '{\"machine\": {\"cpu\": null}, \"travaux\": []}'"):
            ssh.write_text("#!/bin/sh\n" + reponse + "\n")
            agent.PC_DISTANT = agent.PcDistant()
            self.attendre(lambda: agent.PC_DISTANT.lire()[0]["joignable"] is False)
            self.assertEqual(agent.repondre("arreter pc-1-1")["erreur"][:5], "le PC")

    def test_travaux_du_build(self):
        """Le faux claude, orphelin du point de vue de l'utilisateur, est un travail qui s'arrête."""
        vrais = agent.PROC, agent.processus
        self.addCleanup(lambda: setattr(agent, "processus", vrais[1]))
        ceux = set(self.relever())
        agent.processus = lambda n: vrais[1](n) if n in ceux else None
        travail, = agent.racines_build()
        self.assertEqual(agent.arreter(travail, agent.miens, agent.racines_build), {"ok": True})
        self.assertIsNotNone(self.claude.wait(2))


class Gestes(unittest.TestCase):
    """Une action ne part que signée par la clé acceptée, pour elle seule, une seule fois."""

    def setUp(self):
        self.t = pathlib.Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.t)
        agent.LXC, agent.ORIGINE = str(self.t / "lxc"), "https://" + HOTE
        agent.CLE, agent.CLE_ATTENTE = str(self.t / "face.json"), str(self.t / "attente.json")
        (self.t / "lxc").mkdir()
        for numero, nom in ((101, "dashu"), (123, "atelier")):
            (self.t / f"lxc/{numero}.conf").write_text(f"hostname: {nom}\n")
        agent.GESTES = agent.Gestes()
        self.lances, agent.GESTES.lancer = [], lambda *a: self.lances.append(a) or {"ok": True}
        self.cle = self.nouvelle_cle("cle")

    def nouvelle_cle(self, nom):
        pem = self.t / nom
        subprocess.run(["openssl", "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256", "-out", pem], check=True, capture_output=True)
        return pem

    def spki(self, pem):
        return subprocess.run(["openssl", "pkey", "-in", pem, "-pubout", "-outform", "DER"], check=True, capture_output=True).stdout

    def client(self, defi, genre, origine=None, **plus):
        return json.dumps({"type": genre, "challenge": defi, "origin": origine or agent.ORIGINE, "crossOrigin": False, **plus}).encode()

    def activer(self, reponse="oui"):
        defi = agent.repondre("cle-defi")["defi"]
        mots = map(agent.b64u, (self.client(defi, "webauthn.create"), self.spki(self.cle), b"identifiant"))
        r = agent.repondre("cle " + " ".join(mots))
        self.assertFalse(os.path.exists(agent.CLE), "la page seule n'active rien")
        with unittest.mock.patch("builtins.input", return_value=reponse), unittest.mock.patch("builtins.print") as dit:
            agent.accepter()
        self.assertIn(r["empreinte"], str(dit.call_args_list))

    def signer(self, defi, pem=None, site="pve.exemple.ts.net", drapeaux=0x1D, genre="webauthn.get", origine=None, **plus):
        cdj = self.client(defi, genre, origine, **plus)
        ad = hashlib.sha256(site.encode()).digest() + bytes([drapeaux]) + b"\0\0\0\0"
        (self.t / "signe").write_bytes(ad + hashlib.sha256(cdj).digest())
        sig = subprocess.run(["openssl", "dgst", "-sha256", "-sign", pem or self.cle, self.t / "signe"], check=True, capture_output=True).stdout
        return "signer " + " ".join(map(agent.b64u, (cdj, ad, sig)))

    def test_action_signee_une_seule_fois(self):
        self.activer()
        self.assertEqual(os.stat(agent.CLE).st_mode & 0o777, 0o600)
        d = agent.repondre("defi redemarrer 101")
        self.assertEqual(agent.de_b64u(d["cle"]), b"identifiant")
        ordre = self.signer(d["defi"])
        self.assertLess(len(ordre), 5000)
        self.assertEqual(agent.repondre(ordre), {"ok": True})
        self.assertEqual(self.lances, [("redemarrer", "101", "dashu")])
        self.assertIn("erreur", agent.repondre(ordre), "rejouée")
        self.assertEqual(len(self.lances), 1)

    def test_signatures_refusees(self):
        self.activer()
        pieges = ({"pem": self.nouvelle_cle("autre")}, {"site": "piege.test"}, {"drapeaux": 0x01}, {"drapeaux": 0x04}, {"drapeaux": 0x85},
                  {"genre": "webauthn.create"}, {"origine": "https://piege.test"}, {"crossOrigin": True})
        for piege in pieges:
            defi = agent.repondre("defi redemarrer 101")["defi"]
            self.assertIn("erreur", agent.repondre(self.signer(defi, **piege)), piege)
        perime = agent.repondre("defi redemarrer 101")["defi"]
        agent.GESTES.defis[perime] = agent.GESTES.defis[perime][0], 0
        for defi in (perime, "inconnu", agent.GESTES.defier("cle", 60)):
            self.assertIn("erreur", agent.repondre(self.signer(defi)), defi)
        for ordre in ("signer a b c", "signer é b c", "signer e30 e30 e30", "signer W10 e30 e30"):
            self.assertIn("erreur", agent.repondre(ordre))
        self.assertEqual(self.lances, [])

    def test_seulement_les_actions_prevues(self):
        self.assertIn("erreur", agent.repondre("defi redemarrer 101"), "sans clé")
        self.activer()
        for ordre in ("defi mettre-a-jour 123", "defi redemarrer 999", "defi effacer 101", "defi redemarrer 101;ls"):
            self.assertEqual(agent.repondre(ordre), {"erreur": "action inconnue"})
        self.assertEqual(agent.commande_action("sauvegarder", "101", "dashu"),
                         ["/usr/sbin/pct", "exec", "101", "--", "/usr/local/sbin/dashu-admin", "backup"])

    def test_cle_refusee_ou_deja_la(self):
        with self.assertRaises(SystemExit):
            self.activer("non")
        self.assertFalse(os.path.exists(agent.CLE) or os.path.exists(agent.CLE_ATTENTE))
        self.activer()
        self.assertIn("erreur", agent.repondre("cle-defi"))
        with self.assertRaises(SystemExit):
            agent.accepter()

    def test_une_action_a_la_fois_et_son_resultat(self):
        g = agent.Gestes()
        faux = self.t / "systemd-run"
        faux.write_text("#!/bin/sh\nsleep 0.3\nprintf 'debut\\nSauvegarde faite\\033[0m\\n\\n'\nexit ${CODE:-0}\n")
        faux.chmod(0o755)
        for code, ok in (("0", True), ("1", False)):
            with unittest.mock.patch.dict(os.environ, {"PATH": f"{self.t}:{os.environ['PATH']}", "CODE": code}):
                self.assertEqual(g.lancer("sauvegarder", "101", "dashu"), {"ok": True})
                self.assertIn("erreur", g.lancer("redemarrer", "123", "atelier"))
                for _ in range(100):
                    if not g.dernier["en_cours"]:
                        break
                    time.sleep(0.05)
            self.assertEqual((g.dernier["en_cours"], g.dernier["ok"], g.dernier["message"]), (False, ok, "Sauvegarde faite [0m"))


class Page(unittest.TestCase):
    def setUp(self):
        web.Page.compte, web.Page.origine, web.ICI = COMPTE, "https://" + HOTE, str(ICI)
        web.Page.appareils = frozenset({APPAREIL})
        self.ordres = []
        web.agent = lambda o: self.ordres.append(o) or {"ok": True}
        self.s = web.ThreadingHTTPServer(("127.0.0.1", 0), web.Page)
        threading.Thread(target=self.s.serve_forever, daemon=True).start()
        self.addCleanup(self.s.server_close)
        self.addCleanup(self.s.shutdown)

    def demander(self, methode, chemin, compte=COMPTE, hote=HOTE, origine=None, appareil=APPAREIL, corps=None):
        c = http.client.HTTPConnection("127.0.0.1", self.s.server_port, timeout=5)
        c.putrequest(methode, chemin, skip_host=True)
        for nom, valeur in (("Host", hote), ("Tailscale-User-Login", compte), ("X-Forwarded-For", appareil), ("Origin", origine)):
            if valeur is not None:
                c.putheader(nom, valeur)
        if corps is not None:
            c.putheader("Content-Length", str(len(corps)))
        c.endheaders(corps)
        r = c.getresponse()
        r.read()
        c.close()
        return r

    def test_un_seul_compte_une_seule_adresse(self):
        self.assertEqual(self.demander("GET", "/").status, 200)
        self.assertEqual(self.demander("GET", "/etat").status, 200)
        self.assertIn("default-src 'none'", self.demander("GET", "/panneau.js").getheader("Content-Security-Policy"))
        self.ordres.clear()
        for refus in ({"compte": None}, {"compte": ""}, {"compte": "autre@example.test"}, {"hote": "piege.test"}, {"hote": None},
                      {"appareil": None}, {"appareil": "100.64.0.9"}, {"appareil": APPAREIL + ", 100.64.0.9"}):
            for methode, chemin in (("GET", "/"), ("GET", "/etat"), ("POST", "/arreter/12-34")):
                self.assertEqual(self.demander(methode, chemin, origine="https://" + HOTE, **refus).status, 403, refus)
        self.assertEqual(self.ordres, [])

    def test_l_arret_ne_vient_que_de_la_page(self):
        for origine in (None, "null", "https://piege.test"):
            self.assertEqual(self.demander("POST", "/arreter/12-34", origine=origine).status, 403)
        for chemin in ("/arreter/", "/arreter/12", "/arreter/12-34%0Aetat", "/arreter/12-34/x", "/etat", "/../etc/passwd"):
            self.assertEqual(self.demander("POST", chemin, origine="https://" + HOTE).status, 404)
        self.assertEqual(self.demander("GET", "/arreter/12-34").status, 404)
        self.assertEqual(self.ordres, [])
        self.assertEqual(self.demander("POST", "/arreter/12-34", origine="https://" + HOTE).status, 200)
        self.assertEqual(self.ordres, ["arreter 12-34"])
        self.assertEqual(self.demander("POST", "/arreter/pc-12-34", origine="https://" + HOTE).status, 200)
        self.assertEqual(self.ordres[1:], ["arreter pc-12-34"])

    def test_les_actions(self):
        ici = {"origine": "https://" + HOTE}
        self.assertEqual(self.demander("POST", "/defi/redemarrer/101", **ici).status, 200)
        self.assertEqual(self.demander("POST", "/signer", corps=b'["a", "b-_", "c"]', **ici).status, 200)
        self.assertEqual(self.ordres, ["defi redemarrer 101", "signer a b-_ c"])
        self.ordres.clear()
        for chemin in ("/defi/effacer/101", "/defi/redemarrer/101%0Aetat", "/defi/redemarrer/", "/defi/redemarrer/101/x"):
            self.assertEqual(self.demander("POST", chemin, **ici).status, 404, chemin)
        for corps in (None, b"", b"{}", b'["a", "b"]', b'["a", "b", "c d"]', b'["a", "b", 1]', b'["a", "b", "c\\n"]', b"[" * 4000, b'"' + b"a" * 5000):
            self.assertEqual(self.demander("POST", "/signer", corps=corps, **ici).status, 400, corps)
        for chemin in ("/defi/redemarrer/101", "/signer", "/cle", "/cle-defi"):
            self.assertEqual(self.demander("POST", chemin, corps=b'["a", "b", "c"]', origine="https://piege.test").status, 403)
        self.assertEqual(self.ordres, [])


if __name__ == "__main__":
    unittest.main()
