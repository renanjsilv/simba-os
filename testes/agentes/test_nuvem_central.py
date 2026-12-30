"""Nuvem (credenciais/pausa) e CLI da Central (estado rápido, progresso, remoção) sem rede."""
import importlib.machinery
import importlib.util
import json
import os
from pathlib import Path
import sys
import tempfile
import time
import unittest
from unittest import mock

AQUI = Path(__file__).resolve().parent
RAIZ = AQUI.parents[1] / "pacotes/simba-apps/raiz"
LIB = RAIZ / "usr/share/simba-apps/agentes"
sys.path.insert(0, str(LIB))
os.environ["AGENTES_LIB"] = str(LIB)


def carregar_cli(home):
    with mock.patch.dict(os.environ, {"HOME": str(home)}):
        with mock.patch("pathlib.Path.home", return_value=home):
            ld = importlib.machinery.SourceFileLoader("agentes_cli_teste", str(RAIZ / "usr/bin/agentes"))
            spec = importlib.util.spec_from_loader("agentes_cli_teste", ld)
            mod = importlib.util.module_from_spec(spec)
            ld.exec_module(mod)
    return mod


class TestNuvem(unittest.TestCase):
    def setUp(self):
        self.home = Path(tempfile.mkdtemp())
        import ia_local as L
        import ia_nuvem as N
        self.N = N
        self.p = [mock.patch.object(L, "HOME", self.home),
                  mock.patch.object(N, "CONFIG", self.home / ".config/agentes/nuvem.json"),
                  mock.patch.object(N, "ESTADO", self.home / "estado"),
                  mock.patch.object(N, "ARQ_ESTADO", self.home / "estado/servidor.json")]
        for x in self.p:
            x.start()

    def tearDown(self):
        for x in self.p:
            x.stop()

    def test_ler_token(self):
        self.assertEqual(self.N.ler_token("copie: KGAT_abcdefghijklmnop12345 ok"), {"token": "KGAT_abcdefghijklmnop12345"})
        self.assertEqual(self.N.ler_token('{"username": "ana", "key": "x1"}')["usuario"], "ana")
        self.assertEqual(self.N.ler_token("senha qualquer"), {})

    def test_salvar_e_desconectar_so_apaga_o_proprio(self):
        self.N.salvar_credenciais("ana_1", "KGAT_abcdefghijklmnop12345")
        tok = self.home / ".kaggle/access_token"
        self.assertEqual(tok.read_text(), "KGAT_abcdefghijklmnop12345")
        self.assertEqual(oct(tok.stat().st_mode & 0o777), "0o600")
        self.assertTrue(self.N.configurado())
        with mock.patch.object(self.N, "desligar", return_value=False):
            self.N.desconectar()
        self.assertFalse(tok.exists())
        self.assertFalse(self.N.configurado())
        # chave que a pessoa já tinha (não criada pelo assistente) fica
        (self.home / ".kaggle/kaggle.json").write_text('{"username":"bia","key":"k"}')
        with mock.patch.object(self.N, "desligar", return_value=False):
            self.N.desconectar()
        self.assertTrue((self.home / ".kaggle/kaggle.json").exists())

    def test_usuario_invalido(self):
        with self.assertRaises(self.N.ErroNuvem):
            self.N.salvar_credenciais("a b/c", "KGAT_abcdefghijklmnop12345")

    def test_ligando_e_pausa_durante_a_espera(self):
        filho = os.fork()
        if filho == 0:
            time.sleep(30)
            os._exit(0)
        try:
            self.N._gravar_estado({"modelo": "m", "pedido": time.time(), "pid": filho})
            self.assertTrue(self.N.estado()["ligando"])
            self.assertTrue(self.N.desligar())
            os.waitpid(filho, 0)       # a pausa encerrou quem esperava a GPU
            self.assertFalse(self.N.estado()["ligando"])
        finally:
            try:
                os.kill(filho, 9)
            except OSError:
                pass

    def test_ligando_sem_processo_e_resto(self):
        self.N._gravar_estado({"modelo": "m", "pedido": time.time(), "pid": 999999})
        self.assertFalse(self.N.estado()["ligando"])

    def test_etapa_e_falha_ficam_guardadas(self):
        vistas = []

        def ligar(_modelo, avisar, _esperar):
            self.N._gravar_estado({"modelo": "m", "pedido": time.time(), "pid": os.getpid()})
            avisar("Baixando o modelo na nuvem…", 30)
            vistas.append(self.N.estado())
            raise self.N.ErroNuvem("A cota acabou.")
        with mock.patch.object(self.N, "_ligar", ligar), self.assertRaises(self.N.ErroNuvem):
            self.N.ligar("m")
        self.assertEqual((vistas[0]["ligando"], vistas[0]["etapa"], vistas[0]["pct"]), (True, "Baixando o modelo na nuvem…", 30))
        self.assertEqual((self.N.estado()["ligando"], self.N.estado()["erro"]), (False, "A cota acabou."))

    def test_pausa_nao_vira_falha(self):
        def ligar(_modelo, _avisar, _esperar):
            self.N._gravar_estado({"modelo": "m", "pedido": time.time(), "pid": os.getpid(), "pausado": True})
            raise self.N.ErroNuvem("GPU da nuvem pausada.")
        with mock.patch.object(self.N, "_ligar", ligar), self.assertRaises(self.N.ErroNuvem):
            self.N.ligar("m")
        self.assertEqual(self.N.estado()["erro"], "")

    def test_notebook_compila(self):
        compile(self.N.script("hf.co/x/y:Q4_K_M", "senha"), "notebook", "exec")


class TestCliCentral(unittest.TestCase):
    def setUp(self):
        self.home = Path(tempfile.mkdtemp())
        self.cli = carregar_cli(self.home)
        self.cli.ESTADO = self.home / ".local/state/agentes"
        self.cli.ESTADO.mkdir(parents=True)

    def test_progresso_da_instalacao(self):
        (self.cli.ESTADO / "instalar-claude.log").write_text(
            "mise claude@2.1 \x1b[32mdownload\x1b[0m 37%\r mise claude@2.1 download 64%\n")
        p = self.cli.progresso("claude", "instalar")
        self.assertEqual(p["pct"], 64.0)
        self.assertIn("Baixando", p["texto"])
        self.assertEqual(self.cli.progresso("codex", "instalar"), {})

    def test_removivel_so_o_da_pessoa(self):
        with mock.patch.object(self.cli, "_achar", return_value="/usr/bin/opencode"):
            self.assertFalse(self.cli.removivel("opencode"))
            self.assertEqual(self.cli.remover("opencode"), 3)
        with mock.patch.object(self.cli, "_achar", return_value=f"{self.cli.HOME}/.local/share/mise/shims/codex"):
            self.assertTrue(self.cli.removivel("codex"))

    def test_padrao_respeita_quem_removeu(self):
        self.cli.CONFIG = self.home / "config.json"
        self.cli.CONFIG.write_text(json.dumps({"ordem": ["opencode"], "inativos": []}))
        with mock.patch.object(self.cli, "_achar", return_value=None), \
                mock.patch.object(self.cli, "instalar", return_value=0) as inst:
            self.cli.padrao()
        inst.assert_not_called()

    def test_padrao_instala_claude_no_primeiro_uso(self):
        self.cli.CONFIG = self.home / "nao-existe.json"
        with mock.patch.object(self.cli, "_achar", return_value=None), \
                mock.patch.object(self.cli, "instalar", return_value=0) as inst:
            self.cli.padrao()
            self.cli.padrao()            # 2ª vez não faz nada
        inst.assert_called_once_with("claude", avisar=False)


if __name__ == "__main__":
    unittest.main()
