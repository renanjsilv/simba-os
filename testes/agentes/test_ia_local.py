"""IA local: saída real do simba-ia-local no parser do chat, <think>, quantização e hardware."""
import contextlib
import importlib.machinery
import importlib.util
import io
import json
from pathlib import Path
import sys
import unittest

AQUI = Path(__file__).resolve().parent
PACOTE = AQUI.parents[1] / "pacotes/simba-apps/raiz"
RAIZ = PACOTE / "usr/share/simba-apps/agentes"
sys.path.insert(0, str(RAIZ))

import ia_local as L  # noqa: E402
import motor as M  # noqa: E402
from test_parser import rodar  # noqa: E402

_carregador = importlib.machinery.SourceFileLoader("simba_ia_local", str(PACOTE / "usr/bin/simba-ia-local"))
_spec = importlib.util.spec_from_loader("simba_ia_local", _carregador)
CLI = importlib.util.module_from_spec(_spec)
_carregador.exec_module(CLI)

HW_NOTEBOOK = {"ram": 19.4, "cabe": 10.7, "banda": 18.0, "gpu": None, "vramUtil": 0.0, "gpus": [],
               "cpu": "Intel Core i5-8250U", "nucleos": 8, "avx2": True}


class Parser(unittest.TestCase):
    def test_saida_real_vira_resposta_com_sessao_e_modelo(self):
        p, ev = rodar("ia-local-livre.ndjson", "livre")
        self.assertEqual(p.texto.strip(), "A capital da Austrália é Canberra.")
        self.assertFalse(p.erro)
        metas = {k: v for m in ev["meta"] for k, v in m.items()}
        self.assertEqual(metas.get("sessao"), "bd960990-67cf-461d-b124-926a7daafa2b")
        self.assertIn("Qwen3.5-4B", metas.get("modelo", ""))


    def test_ferramentas_viram_passos_e_resposta(self):
        p, ev = rodar("ia-local-ferramentas.ndjson", "livre")
        self.assertIn("linha dois", p.texto)
        self.assertNotIn("FERRAMENTA", p.texto)
        self.assertFalse(p.erro)


class Ferramentas(unittest.TestCase):
    def setUp(self):
        import tempfile
        self.pasta = Path(tempfile.mkdtemp(prefix="ia-local-teste-"))
        self.arq = self.pasta / "a.txt"
        self.arq.write_text("um\ndois\n")

    def test_bash_le_edita_escreve(self):
        saida, erro = CLI.executar("Bash", {"command": f"wc -l < {self.arq}"})
        self.assertEqual((saida.strip(), erro), ("2", False))
        self.assertIn("2\tdois", CLI.executar("Read", {"file_path": str(self.arq)})[0])
        self.assertFalse(CLI.executar("Edit", {"file_path": str(self.arq), "old_string": "dois",
                                               "new_string": "três"})[1])
        self.assertEqual(self.arq.read_text(), "um\ntrês\n")
        novo = self.pasta / "sub/b.txt"
        CLI.executar("Write", {"file_path": str(novo), "content": "oi"})
        self.assertEqual(novo.read_text(), "oi")

    def test_erros_e_somente_leitura(self):
        self.assertTrue(CLI.executar("Bash", {"command": "exit 3"})[1])
        self.assertTrue(CLI.executar("Edit", {"file_path": str(self.arq), "old_string": "nada",
                                              "new_string": "x"})[1])
        saida, erro = CLI.executar("Write", {"file_path": str(self.arq), "content": "x"}, seguro=True)
        self.assertTrue(erro)
        self.assertEqual(self.arq.read_text(), "um\ndois\n")

    def test_janela_nao_comeca_em_resposta_de_ferramenta(self):
        msgs = [{"role": "user", "content": "a" * 100}, {"role": "assistant", "content": ""},
                {"role": "tool", "content": "x" * 30000}, {"role": "user", "content": "b"},
                {"role": "assistant", "content": "c"}, {"role": "user", "content": "d"}]
        jan = L.janela_mensagens(msgs, limite_chars=20000)
        self.assertEqual(jan[0]["role"], "user")
        self.assertEqual(jan[-1]["content"], "d")


class Pensamento(unittest.TestCase):
    def separar(self, pedacos):
        out = io.StringIO()
        with contextlib.redirect_stdout(out):
            s = CLI.SeparaPensamento()
            for p in pedacos:
                s(p)
            s.fim()
        texto, pensou = "", ""
        for linha in out.getvalue().splitlines():
            d = json.loads(linha)["event"]["delta"]
            texto += d.get("text", "")
            pensou += d.get("thinking", "")
        return texto, pensou

    def test_think_partido_entre_pedacos(self):
        texto, pensou = self.separar(["<th", "ink>vou pen", "sar</thi", "nk>Olá", "!"])
        self.assertEqual(pensou, "vou pensar")
        self.assertEqual(texto, "Olá!")

    def test_sem_think(self):
        self.assertEqual(self.separar(["a < b", " e c"]), ("a < b e c", ""))


class Quantizacao(unittest.TestCase):
    def arquivos(self, tamanhos):
        out = []
        for q, gb in tamanhos.items():
            n, tps = L.nota(gb, HW_NOTEBOOK)
            out.append({"quant": q, "tamanho": gb * 1e9, "nota": n, "tps": tps})
        return out

    def test_4b_indica_q4_k_m(self):
        self.assertEqual(L.indicar(self.arquivos({"Q8_0": 4.5, "Q6_K": 3.5, "Q4_K_M": 2.7})), "Q4_K_M")

    def test_9b_lento_ainda_indica_q4(self):
        arqs = self.arquivos({"Q8_0": 9.5, "Q5_K_M": 6.5, "Q4_K_M": 5.6, "IQ4_XS": 5.1, "Q2_K": 3.6})
        self.assertEqual(L.indicar(arqs), "IQ4_XS")

    def test_grande_demais_nao_indica(self):
        self.assertEqual(L.nota(40, HW_NOTEBOOK)[0], "nao_cabe")
        self.assertEqual(L.indicar(self.arquivos({"Q4_K_M": 40})), "")

    def test_moe_roda_mais_rapido(self):
        self.assertGreater(L.velocidade(8, HW_NOTEBOOK, ativo=3 / 30), L.velocidade(8, HW_NOTEBOOK) * 5)

    def test_quant_do_nome_do_arquivo(self):
        self.assertEqual(L._quant("Q4_K_M/Modelo-UD-Q4_K_XL-00001-of-00002.gguf"), "Q4_K_XL")
        self.assertEqual(L._quant("Huihui-Qwen3.5-9B-abliterated.IQ4_XS.gguf"), "IQ4_XS")
        self.assertTrue(L.AUX_RE.search("mtp-Qwen3.8-Flash-Next-Q4_0.gguf"))
        self.assertTrue(L.AUX_RE.search("mmproj-F16.gguf"))


class Nomes(unittest.TestCase):
    def test_rotulo_e_livre(self):
        n = "hf.co/HauhauCS/Qwen3.5-4B-Uncensored-HauhauCS-Aggressive-GGUF:Q4_K_M"
        self.assertEqual(L.rotulo(n), "Qwen3.5-4B-Uncensored-HauhauCS-Aggressive · Q4_K_M")
        self.assertTrue(L.eh_livre(n))
        self.assertTrue(L.eh_livre("mradermacher/Huihui-Qwen3.5-9B-abliterated-GGUF"))
        self.assertFalse(L.eh_livre("unsloth/Qwen3-4B-Instruct-2507-GGUF"))


class Motor(unittest.TestCase):
    def test_local_fora_da_cascata(self):
        c = {"ordem": ["livre", "local"], "inativos": []}
        orig = M._achar
        M._achar = lambda a: "/usr/bin/simba-ia-local"
        try:
            self.assertEqual(M.candidatos(c, verificar=False), ["livre", "local"])
            self.assertEqual(M.candidatos(c, verificar=False, cascata=True), [])
        finally:
            M._achar = orig

    def test_comando_com_modelo_e_sessao(self):
        cmd = M.montar_comando("livre", "oi", {"modelos": {}}, sessao="abc")
        self.assertEqual(cmd[:2], ["simba-ia-local", "--livre"])
        seguro = M.montar_comando("livre", "oi", {"modelos": {}}, seguro=True)
        self.assertIn("--seguro", seguro)
        self.assertEqual(cmd[-4:], ["--resume", "abc", "-p", "oi"])


if __name__ == "__main__":
    unittest.main()
