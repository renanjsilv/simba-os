"""Motor do plugin Higgsfield e o comando simba-plugins, com o programa de mentira e sem rede."""
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import hashlib
import tempfile
import unittest
from unittest import mock

AQUI = Path(__file__).resolve().parent
RAIZ = AQUI.parents[1] / "pacotes/simba-apps/raiz/usr"
sys.path.insert(0, str(RAIZ / "share/simba-apps/agentes"))
import login_motor as L  # noqa: E402
import plugins as P  # noqa: E402
import skills as S  # noqa: E402


class Resposta(io.BytesIO):
    def __init__(self, dados, tam=None):
        super().__init__(dados)
        self.headers = {"Content-Length": str(len(dados) if tam is None else tam)}


class Base(unittest.TestCase):
    def setUp(self):
        self.t = tempfile.TemporaryDirectory()
        self.casa = Path(self.t.name)
        h = self.h = P.Higgsfield()
        h.PASTA = self.casa / ".local/share/agentes/plugins/higgsfield"
        h.PROGRAMA, h.TRABALHOS = h.PASTA / "higgsfield", h.PASTA / "trabalhos.json"
        env = {k: v for k, v in os.environ.items() if not k.startswith("SIMBA_")}
        env.update(HOME=str(self.casa))
        for p in (mock.patch.object(P, "HOME", self.casa), mock.patch.object(P, "CONFIG", self.casa / "plugins.json"),
                  mock.patch.object(S, "BASE", self.casa / "skills"), mock.patch.object(S, "REGISTRO", self.casa / "skills/r.json"),
                  mock.patch.object(S, "HOME", self.casa), mock.patch.dict(os.environ, env, clear=True)):
            p.start()
            self.addCleanup(p.stop)
        self.addCleanup(self.t.cleanup)

    def programa(self, **estado):
        self.h.PASTA.mkdir(parents=True, exist_ok=True)
        shutil.copy(AQUI / "higgsfield_falso.py", self.h.PROGRAMA)
        self.estado(**estado)

    def estado(self, **e):
        arq = self.casa / "hf.json"
        d = json.loads(arq.read_text()) if arq.exists() else {}
        arq.write_text(json.dumps(dict(d, **e)))

    def pedidos(self):
        return [json.loads(x) for x in (self.casa / "hf.log").read_text().splitlines()]


class Conta(Base):
    def test_etapas(self):
        self.assertEqual(self.h.estado()["etapa"], "instalar")
        self.programa()
        self.assertEqual(self.h.estado()["etapa"], "entrar")
        self.assertFalse(self.h.disponivel())
        self.estado(login=True)
        r = self.h.estado()       # um espaço só: escolhido sozinho
        self.assertEqual((r["etapa"], r["conta"]), ("pronto", {"email": "ana@exemplo.com", "creditos": 0.0, "plano": "free"}))
        self.assertTrue(self.h.disponivel())
        self.h.ligar(False)
        self.assertFalse(self.h.disponivel())
        self.h.ligar(True)
        self.h.sair()
        self.assertFalse(self.h.disponivel())
        self.assertEqual(self.h.estado()["etapa"], "entrar")

    def test_varios_espacos(self):
        self.programa(login=True, espacos=[{"id": "a", "name": "Casa", "plan_type": "pro", "credits": 5}, {"id": "b", "name": None}])
        self.assertEqual(self.h.estado()["etapa"], "espaco")
        self.assertEqual([e["nome"] for e in self.h.espacos()], ["Casa", ""])
        self.h.escolher_espaco("b")
        self.assertEqual(self.h.estado()["etapa"], "pronto")

    def test_erros_em_portugues(self):
        for txt, tipo in (("Error: Session expired.", "login"), ("Insufficient credits", "creditos"), ("HTTP 429", "espera"),
                          ('Job ended with status "nsfw"', "conteudo"), ("dial tcp: no such host", "rede"),
                          ("Error: No workspace selected.", "espaco"), ("Invalid values: x", "pedido"), ('Error: {"error_type":"job_minimum_basic_plan_required"}', "plano"),
                          ('{"error_type":"not_enough_credits"}', "creditos"), ("???", "outro")):
            self.assertEqual(P.explicar(txt).tipo, tipo, txt)

    def test_remover_guarda_o_que_nao_e_nosso(self):
        self.programa(login=True, espaco="e")
        meu = self.casa / ".local/bin/higgsfield"
        meu.parent.mkdir(parents=True)
        meu.write_text("da pessoa")
        self.h._atalho(True)
        self.h.remover()
        self.assertEqual(meu.read_text(), "da pessoa")
        self.assertFalse(self.h.PASTA.exists())


class Instalar(Base):
    def baixar(self, estraga=False):
        b = io.BytesIO()
        with tarfile.open(fileobj=b, mode="w:gz") as t:
            i = tarfile.TarInfo("hf")
            i.size = 11
            t.addfile(i, io.BytesIO(b"#!/bin/true"))
        dados = b.getvalue()
        soma = hashlib.sha256(b"outro" if estraga else dados).hexdigest()
        arqs = {"checksums.txt": f"{soma}  hf_9.9.9_linux_amd64.tar.gz\n".encode(), "hf_9.9.9_linux_amd64.tar.gz": dados}
        with mock.patch.object(P.Higgsfield, "versao_nova", lambda s: "9.9.9"), \
                mock.patch.object(P.platform, "machine", lambda: "x86_64"), \
                mock.patch.object(P, "_baixar", lambda u, *a: arqs[u.rsplit("/", 1)[1]]):
            return self.h.instalar()

    def test_instala_e_confere(self):
        with self.assertRaises(P.Erro):
            self.baixar(estraga=True)
        self.assertFalse(self.h.instalado())
        self.assertEqual(self.baixar(), "9.9.9")
        self.assertEqual((self.h.instalado(), self.h.versao()), (True, "9.9.9"))
        self.assertEqual(os.readlink(self.casa / ".local/bin/higgsfield"), str(self.h.PROGRAMA))


class Criar(Base):
    def test_do_pedido_ao_arquivo(self):
        self.programa(login=True, espaco="e", creditos=50)
        op = {"duracao": 5, "formato": "9:16", "resolucao": "720p", "imagem": None}
        self.assertEqual(self.h.custo("seedance_2_5", "um gato", **op), 35)
        t = self.h.criar("seedance_2_5", "Um gato/no ../espaço", **op)
        self.assertIn("t2v", self.pedidos()[-1])
        self.assertEqual([x["id"] for x in self.h.pendentes()], [t["id"]])
        with mock.patch.object(P.urllib.request, "urlopen", lambda *a, **k: Resposta(b"video", 99)):
            self.h.acompanhar(t["id"])
            self.h.acompanhar(t["id"])
            with self.assertRaises(P.Erro):         # veio pela metade
                self.h.acompanhar(t["id"])
        self.assertEqual(len(self.h.pendentes()), 1)   # continua na lista: baixa na próxima
        with mock.patch.object(P.urllib.request, "urlopen", lambda *a, **k: Resposta(b"video")):
            t = self.h.acompanhar(t["id"])
        arq = Path(t["arquivo"])
        self.assertEqual((arq.read_bytes(), arq.parent.name, self.h.pendentes()), (b"video", "Higgsfield", []))
        self.assertEqual([x.name for x in arq.parent.iterdir()], [arq.name])

    def test_imagem_e_recusa(self):
        self.programa(login=True, espaco="e", fim="nsfw")
        foto = self.casa / "f.png"
        foto.write_bytes(b"x")
        t = self.h.criar("seedance_2_5", "anda", imagem=str(foto))
        self.assertEqual(self.pedidos()[-1][-3:], ["--start-image", str(foto), "--json"])
        self.assertIn("omni_reference", self.pedidos()[-1])
        for _ in range(3):
            t = self.h.acompanhar(t["id"])
        self.assertIn("recusou", t["erro"])
        self.assertEqual(self.h.pendentes(), [])


class Comando(Base):
    """simba-plugins de verdade, em outro processo."""
    def rodar(self, *args, resposta=None):
        chat = self.casa / "chat"
        chat.write_text(f'#!/bin/sh\necho "$@" >> "{self.casa}/chat.log"\n[ "$1" = perguntar ] && {f"echo {resposta!r}" if resposta else "exit 1"}\nexit 0\n')
        chat.chmod(0o755)
        env = dict(os.environ, SIMBA_CHAT_BIN=str(chat), SIMBA_CHAT="x", AGENTES_LIB=str(RAIZ / "share/simba-apps/agentes"),
                   PYTHONDONTWRITEBYTECODE="1")
        return subprocess.run([sys.executable, str(RAIZ / "bin/simba-plugins"), *args], env=env, capture_output=True, text=True, timeout=30)

    def criou(self):
        return any(p[:2] == ["generate", "create"] for p in self.pedidos())

    def test_so_gasta_com_sim(self):
        self.programa(login=True, espaco="e", creditos=99)
        for resp in ("Cancelar", "talvez", None):
            r = self.rodar("higgsfield", "video", "a cat", resposta=resp)
            self.assertNotEqual(r.returncode, 0)
            self.assertIn("Nada foi criado", r.stderr)
        self.assertFalse(self.criou())
        self.assertIn("35 créditos", (self.casa / "chat.log").read_text())
        self.estado(fim="failed")
        r = self.rodar("higgsfield", "video", "a cat", "--modelo", "kling3_0_turbo", resposta="Criar agora")
        self.assertTrue(self.criou())
        self.assertIn("Não deu certo", r.stderr)

    def test_conta_e_sem_login(self):
        self.programa(login=True, espaco="e", creditos=12.5)
        self.assertIn("Créditos: 12,5", self.rodar("higgsfield", "conta").stdout)
        self.assertIn("7,5 créditos", self.rodar("higgsfield", "custo", "x", "--modelo", "kling3_0_turbo").stdout)
        self.estado(login=False)
        r = self.rodar("higgsfield", "video", "x", resposta="Criar agora")
        self.assertIn("Plugins › Higgsfield", r.stderr)
        self.assertNotIn("Traceback", r.stderr)


class Login(Base):
    def test_pagina_local_vira_endereco(self):
        self.programa()
        ev = []
        s = L.Sessao(self.h.comando_login(), dict(self.h.ambiente(), PATH="/usr/bin"), lambda t, v: ev.append((t, v))).iniciar()
        espera(lambda: ev)
        self.assertEqual(ev[0], ("url", "https://clerk.higgsfield.ai/oauth/authorize?a=1&b=2"))
        (self.casa / "aprovado").touch()
        espera(lambda: ev[-1][0] == "fim")
        self.assertEqual(ev[-1][1][0], 0)
        self.assertEqual(list(self.casa.glob("higgsfield-auth-*")), [])
        s.parar()


def espera(cond, limite=8):
    import time
    fim = time.monotonic() + limite
    while not cond() and time.monotonic() < fim:
        time.sleep(0.05)
    assert cond()


if __name__ == "__main__":
    unittest.main()
