"""Plano da tarefa (Detalhes › Plano) e imagem do resultado: a parte sem janela."""
import os
from pathlib import Path
import sys
import tempfile
import time
import unittest

RAIZ = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr/share/simba-apps/agentes"
sys.path.insert(0, str(RAIZ))
import anexos  # noqa: E402
from integracoes import avancar_plano, novo_plano  # noqa: E402
from parser import AgentStreamParser, descrever_ferramenta, ler_plano  # noqa: E402


def estados(itens):
    return [i["estado"] for i in itens]


class Plano(unittest.TestCase):
    def test_criar_avancar_concluir(self):
        p = novo_plano(["Definindo a linguagem", "Criando o  layout", " ", "Testando"])
        self.assertEqual([i["texto"] for i in p], ["Definindo a linguagem", "Criando o layout", "Testando"])
        self.assertEqual(estados(p), ["fazendo", "pendente", "pendente"])
        p = avancar_plano(p, "3")
        self.assertEqual(estados(p), ["feito", "feito", "fazendo"])
        self.assertEqual(estados(avancar_plano(p, "fim")), ["feito"] * 3)

    def test_replanejar_mantem_o_feito(self):
        p = avancar_plano(novo_plano(["A", "B"]), 2)
        self.assertEqual(estados(novo_plano(["A", "C", "B"], p)), ["feito", "fazendo", "pendente"])

    def test_etapa_invalida(self):
        p = novo_plano(["A", "B"])
        for n in ("0", "9", "x", None):
            self.assertIsNone(avancar_plano(p, n))
        self.assertIsNone(avancar_plano([], 1))

    def test_listas_dos_agentes(self):
        r = ler_plano({"todos": [{"content": "Ler", "status": "completed"},
                                 {"content": "Criar", "activeForm": "Criando", "status": "in_progress"},
                                 {"content": "Testar", "status": "pending"}]})
        self.assertEqual([(i["texto"], i["estado"]) for i in r],
                         [("Ler", "feito"), ("Criando", "fazendo"), ("Testar", "pendente")])
        r = ler_plano({"items": [{"text": "A", "completed": True}, {"text": "B", "completed": False},
                                 {"text": "C", "completed": False}]})
        self.assertEqual(estados(r), ["feito", "fazendo", "pendente"])
        self.assertIsNone(ler_plano({"command": "ls"}))

    def test_codex_emite_plano(self):
        ev = []
        p = AgentStreamParser(lambda s: None, lambda t: None, lambda d: None, agente="codex", on_evento=ev.append)
        p.feed('{"type":"item.updated","item":{"id":"i1","type":"todo_list","items":[{"text":"A","completed":true},'
               '{"text":"B","completed":false}]}}\n')
        planos = [e for e in ev if e["ev"] == "plano"]
        self.assertEqual(estados(planos[-1]["itens"]), ["feito", "fazendo"])

    def test_descricao_dos_comandos(self):
        self.assertNotIn("simba-chat", descrever_ferramenta("Bash", {"command": 'simba-chat plano "A" "B"'}))
        self.assertIn("ls", descrever_ferramenta("Bash", {"command": "ls"}))


class Resultado(unittest.TestCase):
    def test_guardar_e_citadas(self):
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            nova, velha = d / "tela nova.png", d / "velha.png"
            nova = d / "nova.png"
            for f in (nova, velha):
                f.write_bytes(b"x")
            os.utime(velha, (1, 1))
            agora = time.time()
            texto = f"Pronto! Veja `nova.png`, [foto]({nova}) e {velha}. Também nada.png."
            self.assertEqual(anexos.imagens_citadas(texto, d, agora), [nova])
            copia = anexos.guardar_resultado(nova, d / "imagens")
            nova.unlink()
            self.assertTrue(copia.is_file())
            (d / "a.txt").write_text("x")
            self.assertIsNone(anexos.guardar_resultado(d / "a.txt", d / "imagens"))
            self.assertIsNone(anexos.guardar_resultado(d / "sumiu.png", d / "imagens"))


if __name__ == "__main__":
    unittest.main()
