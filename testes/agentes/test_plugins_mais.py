"""Motores de GitHub, Telegram, Google Drive e Canva, com servidores de mentira.  python3 test_plugins_mais.py [Classe]"""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.request

CASA = tempfile.mkdtemp(prefix="simba-plugins-")
os.environ.update(HOME=CASA, XDG_CONFIG_HOME=CASA + "/.config", XDG_DATA_HOME=CASA + "/.local/share")
RAIZ = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr"
sys.path[:0] = [str(RAIZ / "share/simba-apps/agentes"), str(Path(__file__).parent)]
import plugins as P  # noqa: E402
import plugins_mais as X  # noqa: E402
import servicos_falsos as F  # noqa: E402

assert str(P.BASE).startswith(CASA)
F.ligar(X)
CHAVE = "123456:" + "A" * 35


def entrar(login, **extra):
    """Login completo; devolve (código, motivo, endereço)."""
    fim, urls = [], []
    pronto = threading.Event()

    def avisar(tipo, v):
        if tipo == "url":
            urls.append(v)
            threading.Thread(target=F.aprovar, args=(v,), kwargs=extra).start()
        else:
            fim.append(v)
            pronto.set()
    login(avisar).iniciar()
    assert pronto.wait(8)
    return (*fim[0], urls[0])


class Telegram(unittest.TestCase):
    def setUp(self):
        self.t = X.TELEGRAM
        F.T.update(updates=[], enviados=[])
        novo = self.t.conferir_chave(f"Use this token to access the HTTP API:\n{CHAVE}\nKeep your token secure")
        F.T["updates"] += [F.mensagem(1, "/start", 99), F.mensagem(2, "/start errado", 99), F.mensagem(3, "/start " + novo["codigo"])]
        self.assertEqual(self.t.parear(novo)["nome"], "Ana")

    def test_chave(self):
        for ruim, tipo in (("oi", "chave"), ("999999:" + "B" * 35, "login")):
            with self.assertRaises(P.Erro) as e:
                self.t.conferir_chave(ruim)
            self.assertEqual(e.exception.tipo, tipo)
            self.assertNotIn("BBBB", str(e.exception) + e.exception.detalhe)
        self.assertEqual(os.stat(self.t.PASTA / "login.json").st_mode & 0o777, 0o600)
        self.assertEqual(self.t.estado()["etapa"], "pronto")

    def test_rede_nao_mostra_chave(self):
        api, X.Telegram.API = X.Telegram.API, "http://127.0.0.1:9"
        try:
            r = self.t.estado()
        finally:
            X.Telegram.API = api
        self.assertEqual(r["tipo"], "rede")
        self.assertNotIn(CHAVE, str(r))

    def test_enviar(self):
        img, ruim, mp4 = Path(CASA, "a.png"), Path(CASA, "ruim.png"), Path(CASA, "v.mp4")
        for a in (img, ruim, mp4):
            a.write_bytes(b"dados")
        F.T["enviados"].clear()
        self.t.enviar("x" * 4500)
        for a in (img, mp4, ruim):
            self.t.enviar("legenda", a)
        self.assertEqual([m for m, _ in F.T["enviados"]], ["sendMessage", "sendMessage", "sendPhoto", "sendVideo", "sendPhoto", "sendDocument"])
        self.assertEqual(F.T["enviados"][0][1]["chat_id"], "42")

    def test_recebidas_so_da_pessoa(self):
        F.T["updates"] += [F.mensagem(4, "sou outro", 99), F.mensagem(5, "olá"), F.mensagem(6, photo=[{"file_id": "p", "file_size": 9}]),
                           F.mensagem(7, document={"file_id": "d", "file_name": "../../fora.txt"}), F.mensagem(8, video={"file_id": "g", "file_size": 10 ** 9})]
        r = self.t.recebidas(Path(CASA, "rec"))
        self.assertEqual([m["texto"] for m in r], ["olá", "", "", ""])
        self.assertTrue(all(Path(m["arquivo"]).resolve().parent == Path(CASA, "rec").resolve() for m in r[1:3]))
        self.assertIn("20 MB", r[3]["erro"])
        self.assertEqual(self.t.recebidas(CASA), [])

    def test_perguntar(self):
        def clicar(de):
            while not (k := [d for m, d in F.T["enviados"] if "reply_markup" in d]):
                time.sleep(0.02)
            import json
            dado = json.loads(k[-1]["reply_markup"])["inline_keyboard"][1][0]["callback_data"]
            F.T["updates"].append({"update_id": 20 + de, "callback_query": {"id": "c", "from": {"id": de}, "data": dado}})
        F.T["enviados"].clear()
        threading.Thread(target=lambda: (clicar(10), time.sleep(0.3), clicar(42))).start()
        F.T["updates"].clear()
        self.assertEqual(self.t.perguntar("Apagar?", ["Não", "Sim"], lambda: False), "Sim")
        self.assertIn("➡️ Sim", F.T["enviados"][-1][1]["text"])

    def test_recado_durante_pergunta_nao_se_perde(self):
        F.T["updates"].append(F.mensagem(30, "recado solto"))
        ini = time.monotonic()
        self.assertIsNone(self.t.perguntar("E aí?", ["A"], lambda: time.monotonic() - ini > 1.2))
        self.assertIn("no computador", F.T["enviados"][-1][1]["text"])
        self.assertEqual([m["texto"] for m in self.t.recebidas(CASA)], ["recado solto"])

    def test_duas_perguntas(self):
        import json
        F.T["enviados"].clear()
        F.T["max_leitores"] = 0
        out = {}
        ts = [threading.Thread(target=lambda n=n: out.update({n: self.t.perguntar(n, [n + "1", n + "2"], lambda: False, 12)})) for n in "AB"]
        for t in ts:
            t.start()
        while len(k := [d for m, d in F.T["enviados"] if "reply_markup" in d]) < 2:
            time.sleep(0.02)
        for i, d in enumerate(k):
            F.T["updates"].append({"update_id": 50 + i, "callback_query": {"id": "c", "from": {"id": 42}, "data": json.loads(d["reply_markup"])["inline_keyboard"][0][0]["callback_data"]}})
        for t in ts:
            t.join(15)
        self.assertEqual(out, {"A": "A1", "B": "B1"})
        self.assertEqual(F.T["max_leitores"], 1)


class Drive(unittest.TestCase):
    def setUp(self):
        self.d = X.DRIVE
        self.d.sair()
        F.G.update(arquivos={}, email="ana@exemplo.com", revogado=False, pedidos=[])
        F.arquivo("backup-simba-conta", "Simba Conta.tar")
        F.arquivo("escolhido-0001", "Contrato", "application/vnd.google-apps.document")
        F.arquivo("so-leitura-0001", "Ler.txt", edita=False)
        F.arquivo("dos-agentes-001", "Relatorio.txt", marca=True, dados=b"relatorio")
        self.assertEqual(entrar(self.d.login)[0], 0)

    def erro(self, f, *a):
        with self.assertRaises(P.Erro) as e:
            f(*a)
        return e.exception

    def test_backup_invisivel(self):
        self.assertEqual([f["name"] for f in self.d.arquivos()], ["Relatorio.txt"])
        for f in (lambda: self.d.baixar("backup-simba-conta", CASA), lambda: self.d.atualizar("backup-simba-conta", __file__)):
            self.assertEqual(self.erro(f).tipo, "arquivo")
        self.assertEqual(F.G["arquivos"]["backup-simba-conta"]["_d"], b"oi")
        self.erro(self.d.baixar, "x' or '1'='1", CASA)

    def test_seletor(self):
        rc, _m, url = entrar(lambda a: self.d.login(a, escolher=True), picked_file_ids="escolhido-0001,so-leitura-0001")
        self.assertEqual(rc, 0)
        self.assertIn("trigger_onepick=true", url)
        self.assertIn("login_hint=ana", url)
        self.assertEqual({f["name"]: f["origem"] for f in self.d.arquivos()}, {"Relatorio.txt": "criado", "Contrato": "escolhido", "Ler.txt": "escolhido"})
        self.assertEqual([f["name"] for f in self.d.arquivos("contr")], ["Contrato"])
        self.assertEqual(self.d.baixar("escolhido-0001", CASA).name, "Contrato.docx")
        self.assertEqual(self.d.baixar("escolhido-0001", CASA, "pdf").read_bytes(), b"exportado application/pdf")
        self.assertIn("leitura", str(self.erro(self.d.atualizar, "so-leitura-0001", __file__)))
        self.d._escolhidos(tirar=["escolhido-0001"])
        self.assertEqual(self.erro(self.d.baixar, "escolhido-0001", CASA).tipo, "arquivo")

    def test_outra_conta_e_recusa(self):
        F.G["email"] = "bia@exemplo.com"
        rc, motivo, _u = entrar(lambda a: self.d.login(a, escolher=True), picked_file_ids="escolhido-0001")
        self.assertEqual((rc, "outra conta" in motivo), (1, True))
        self.assertEqual(self.d._login()["email"], "ana@exemplo.com")
        self.assertEqual(entrar(self.d.login, error="access_denied")[0], 1)

    def test_enviar_atualizar(self):
        p, q = Path(CASA, "planilha.csv"), Path(CASA, "nota.txt")
        p.write_text("a,b")
        q.write_text("novo")
        r = self.d.enviar(p, google=True)
        self.assertEqual((r["name"], r["mimeType"]), ("planilha", "application/vnd.google-apps.spreadsheet"))
        self.d.enviar(q)
        self.assertEqual(sum(f["mimeType"].endswith("folder") for f in F.G["arquivos"].values()), 1)
        self.d.atualizar("dos-agentes-001", q)
        self.assertEqual(F.G["arquivos"]["dos-agentes-001"]["_d"], b"novo")
        a, b = self.d.baixar("dos-agentes-001", CASA + "/b"), self.d.baixar("dos-agentes-001", CASA + "/b")
        self.assertNotEqual(a, b)
        self.assertFalse([1 for m, _c in F.G["pedidos"] if m == "DELETE"])

    def test_renovar(self):
        self.d._guardar(dict(self.d._login(), ate=0))
        n = F.G["tokens"]
        self.d.conta()
        self.assertEqual(F.G["tokens"], n + 1)
        F.G["revogado"] = True
        self.d._guardar(dict(self.d._login(), ate=0))
        self.assertEqual(self.d.estado()["etapa"], "entrar")
        self.assertFalse(self.d.disponivel())


class Canva(unittest.TestCase):
    def setUp(self):
        self.c = X.CANVA
        self.c.sair()
        F.C.update(chamadas=[], sse=True, registros=[])
        self.assertEqual(entrar(self.c.login)[0], 0)

    def test_usar(self):
        self.assertEqual(self.c.estado()["conta"]["acoes"], 3)
        for sse in (True, False):
            F.C["sse"] = sse
            self.assertIn("feito", self.c.usar("generate-design", {"q": "festa"})["content"][0]["text"])
        with self.assertRaises(P.Erro) as e:
            self.c.usar("generate-design", {"ruim": 1})
        self.assertEqual(e.exception.detalhe, "Invalid params")
        self.assertEqual([self.c.delicada(f) for f in F.FERRAMENTAS], [False, False, True])
        self.assertNotIn("@", str(F.C["registros"]))

    def test_renovar_ao_mesmo_tempo(self):
        F.C["valido"] = "mudou"      # venceu antes da hora: 401
        n, erros = F.C["n"], []

        def um():
            try:
                self.c.usar("search-designs", {})
            except P.Erro as e:
                erros.append(e)
        ts = [threading.Thread(target=um) for _ in range(6)]
        for t in ts:
            t.start()
        for t in ts:
            t.join(10)
        self.assertEqual((erros, F.C["n"]), ([], n + 1))

    def test_venceu(self):
        F.C.update(valido="x", renova="y")
        self.assertEqual(self.c.estado()["etapa"], "entrar")


class Login(unittest.TestCase):
    def test_volta_falsa_nao_vale(self):
        fim, urls = [], []
        s = X.LoginWeb(lambda v, d, e: f"{v}?s={e}", lambda *_a: None, lambda t, v: (urls if t == "url" else fim).append(v)).iniciar()
        while not urls:
            time.sleep(0.01)
        volta = urls[0].split("?")[0]
        for ruim in ("?code=1&state=errado", "?code=1"):
            with self.assertRaises(urllib.error.HTTPError):
                urllib.request.urlopen(volta + ruim)
        time.sleep(0.4)
        self.assertEqual(fim, [])
        s.parar()
        time.sleep(0.5)
        self.assertEqual(fim, [])

    def test_instrucoes(self):
        for p in P.TODOS:
            p.esquecer_tudo()
        self.assertEqual((P.instrucoes(), P.lembretes()), ([], []))
        X.DRIVE._lembrar(conectado=True)
        self.assertIn("Google Drive", P.instrucoes()[0])
        self.assertEqual(len(P.lembretes()), 1)
        X.DRIVE.ligar(False)
        self.assertEqual(P.instrucoes(), [])


class Comando(unittest.TestCase):
    """O comando dos agentes de verdade, em outro processo, apontado para os serviços de mentira."""
    def cmd(self, *a, resposta="Pode fazer"):
        chat = Path(CASA, "chat")
        chat.write_text(f"#!/bin/sh\necho \"$@\" >> {CASA}/perguntas\necho '{resposta}'\n")
        chat.chmod(0o755)
        lig = (f"import sys,runpy;sys.path[:0]=[{str(RAIZ / 'share/simba-apps/agentes')!r}];import plugins_mais as X;"
               f"X.Telegram.API={X.Telegram.API!r};X.GoogleDrive.API={X.GoogleDrive.API!r};X.GoogleDrive.TOKEN={X.GoogleDrive.TOKEN!r};"
               f"X.GoogleDrive._credencial=lambda s:{{'client_id':'i','client_secret':'s'}};X.Canva.BASE={X.Canva.BASE!r};X.Canva.MCP={X.Canva.MCP!r};"
               f"sys.argv=['simba-plugins']+sys.argv[1:];runpy.run_path({str(RAIZ / 'bin/simba-plugins')!r},run_name='__main__')")
        return subprocess.run([sys.executable, "-B", "-c", lig, *a], capture_output=True, text=True, cwd=CASA, timeout=30,
                              env=dict(os.environ, AGENTES_LIB=str(RAIZ / "share/simba-apps/agentes"), SIMBA_CHAT_BIN=str(chat)))

    def test_tudo(self):
        X.CANVA.sair()      # os testes do Canva deixam a conta de mentira conectada
        r = self.cmd("canva", "ferramentas")
        self.assertIn("Plugins › Canva", r.stderr)
        F.arquivo("dos-agentes-001", "Relatorio.txt", marca=True)
        entrar(X.DRIVE.login)
        entrar(X.CANVA.login)
        Path(CASA, "n.txt").write_text("novo")
        self.assertIn("dos-agentes-001", self.cmd("google-drive", "lista").stdout)
        self.assertIn("Baixado:", self.cmd("google-drive", "baixar", "dos-agentes-001").stdout)
        self.assertIn("Nada foi alterado", self.cmd("google-drive", "atualizar", "dos-agentes-001", "n.txt", resposta="Cancelar").stderr)
        self.assertEqual(F.G["arquivos"]["dos-agentes-001"]["_d"], b"oi")
        self.assertEqual(self.cmd("google-drive", "atualizar", "dos-agentes-001", "n.txt", resposta="Trocar").returncode, 0)
        self.assertEqual(F.G["arquivos"]["dos-agentes-001"]["_d"], b"novo")
        self.assertIn("[pede confirmação]", self.cmd("canva", "ferramentas").stdout)
        self.assertIn("feito: generate-design", self.cmd("canva", "usar", "generate-design", '{"a":1}').stdout)
        n = len(F.C["chamadas"])
        self.assertIn("não aprovou", self.cmd("canva", "usar", "delete-asset", "{}", resposta="Cancelar").stderr)
        self.assertEqual(len(F.C["chamadas"]), n)
        self.assertIn("feito: delete-asset", self.cmd("canva", "usar", "delete-asset", "{}").stdout)
        self.assertIn("JSON", self.cmd("canva", "usar", "generate-design", "[1]").stderr)
        X.CANVA.ligar(False)
        self.assertIn("desligado", self.cmd("canva", "ferramentas").stderr)
        r = self.cmd()
        self.assertIn("google-drive: pronto", r.stdout)


if __name__ == "__main__":
    unittest.main()
