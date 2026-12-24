"""Muse Code (Meta): leitura do `muse exec --json`, comandos, login e lista de modelos.

fixtures/muse-ferramentas.ndjson: saída real (Muse Code 1.0.1, captura do projeto muse-codes,
Apache-2.0), só com os eventos que o parser usa. Consumo e limite vêm do formato relatado na 1.4.11.
"""
from pathlib import Path
import json
import sys
import tempfile
import unittest
from unittest import mock

AQUI = Path(__file__).resolve().parent
sys.path.insert(0, str(AQUI.parents[1] / "pacotes/simba-apps/raiz/usr/share/simba-apps/agentes"))

from parser import AgentStreamParser  # noqa: E402
import motor as M  # noqa: E402

FIXTURE = (AQUI / "fixtures/muse-ferramentas.ndjson").read_text()


def rodar(texto):
    ev = {"passos": {}, "fim": []}

    def evento(e):
        if e["ev"] == "passo":
            ev["passos"].setdefault(e["id"], {}).update(e)
    p = AgentStreamParser(lambda s: None, lambda t: None, ev["fim"].append, agente="muse", on_evento=evento)
    for i in range(0, len(texto), 97):
        p.feed(texto[i:i + 97])
    p.finish()
    return p, ev


def linha(tipo, **payload):
    return json.dumps({"payload_type": tipo, "stream": {"kind": "session", "id": "s1"}, "payload": payload}) + "\n"


class Parser(unittest.TestCase):
    def test_captura_real(self):
        p, ev = rodar("muse: workspace root: /tmp/x (cwd default)\n" + FIXTURE)
        self.assertEqual(p.texto, "Byte count: 5 (`5 probe.txt`)")
        self.assertEqual(ev["fim"], [p.texto])
        self.assertEqual(p.modelo, "muse-spark-1.2-contributor")
        self.assertEqual(p.sessao, json.loads(FIXTURE.splitlines()[0])["stream"]["id"])
        self.assertFalse(p.erro)
        self.assertTrue(p.fim_rodada)
        escrita, leitura, comando = ev["passos"].values()
        self.assertEqual((escrita["tipo"], escrita["entrada"]), ("edicao", {"arquivo": "probe.txt", "mais": 1, "menos": 0}))
        self.assertEqual((leitura["tipo"], leitura["entrada"]), ("leitura", {"arquivo": "probe.txt"}))
        self.assertEqual((comando["tipo"], comando["entrada"]["comando"]), ("comando", "wc -c probe.txt"))
        self.assertEqual(comando["saida"], "5 probe.txt")
        self.assertEqual({x["estado"] for x in ev["passos"].values()}, {"ok"})

    def test_ferramenta_que_falha(self):
        _, ev = rodar(linha("tool.result", call_id="c1", text="tool failed: invalid type"))
        self.assertEqual(ev["passos"]["c1"]["estado"], "erro")
        _, ev = rodar(linha("tool.result", call_id="c2", correlation_facts={"tool_name": "bash", "outcome": "success"},
                            text=json.dumps({"command": "false", "exit_code": 1, "output": ""})))
        self.assertEqual(ev["passos"]["c2"]["estado"], "erro")

    def test_consumo_e_limite(self):
        uso = linha("run.usage", calls=2, models=[{"input_tokens": 900, "output_tokens": 40}, {"input_tokens": 100}],
                    allowance={"window": {"used_percent": 100, "resets_at_ms": 2000000000000},
                               "weekly": {"used_percent": 12.5, "resets_at_ms": 2000300000000}})
        p, _ = rodar(uso + linha("run.terminal.failed", terminal="failed", reason="usage limit reached", text=""))
        self.assertEqual((p.uso["entrada"], p.uso["saida"]), (1000, 40))
        self.assertEqual(p.janelas, {"5h": 1.0, "7d": 0.125})
        self.assertTrue(p.limite)
        self.assertEqual(p.limite_ate, 2000000000)
        self.assertIn("usage limit", p.erro)
        p, _ = rodar(linha("run.usage", calls=1, models=[{"input_tokens": 5}], allowance=None)
                     + linha("run.terminal.completed", text="ok"))
        self.assertEqual((p.texto, p.limite, p.contexto), ("ok", False, 5))


class Motor(unittest.TestCase):
    def test_comandos(self):
        cfg = {"modelos": {"muse": "muse-spark-1.3"}}
        with mock.patch.object(M, "_ler_cache_modelos", return_value={}):
            livre = M.montar_comando("muse", "oi", cfg, sessao="s1")
            seguro = M.montar_comando("muse", "oi", cfg, seguro=True)
        self.assertEqual(livre[-4:], ["--session-id", "s1", "--allow-workspace-switch", "oi"])
        self.assertIn("muse-spark-1.3", livre)
        self.assertNotIn("--yolo", seguro)
        self.assertLessEqual({"--disable-write", "--disable-shell"}, set(seguro))
        for cmd in (livre, seguro):   # nada do que o usuário envia vira treino
            self.assertEqual(cmd[cmd.index("--contributor-mode") + 1], "off")

    def test_modelos(self):
        saida = "muse: refreshing catalog\nmuse-spark-1.3\nmuse-wonder-1.0\n\nerror: sign in\n"
        self.assertEqual([o["valor"] for o in M._parsear_modelos("muse", saida)], ["muse-spark-1.3", "muse-wonder-1.0"])

    def test_login(self):
        with tempfile.TemporaryDirectory() as d, mock.patch.object(M, "HOME", Path(d)), \
                mock.patch.dict("os.environ"):
            M.os.environ.pop("META_API_KEY", None)
            self.assertFalse(M.conectado("muse"))
            f = Path(d, ".config/muse/auth.json")
            f.parent.mkdir(parents=True)
            f.write_text('{"schema_version": 1, "providers": {}}')   # depois de `muse logout`
            self.assertFalse(M.conectado("muse"))
            f.write_text('{"schema_version": 1, "providers": {"meta": {"mechanism": "oauth"}}}')
            self.assertTrue(M.conectado("muse"))

    def test_muse_gratis(self):
        lista = [{"valor": f"opencode/{m}"} for m in ("muse-ember-1.1", "muse-ember-1.1-free", "muse-ember-1.10-free",
                                                      "glm-5.3-flash-free")]
        with mock.patch.object(M, "modelos", return_value=lista), mock.patch.object(M.shutil, "which", return_value="/x"):
            cmd = M.montar_comando("muse-gratis", "oi", {"modelos": {}}, sessao="s1")
            self.assertEqual(cmd[-5:], ["--model", "opencode/muse-ember-1.10-free", "-s", "s1", "oi"])
            self.assertTrue(M._achar("muse-gratis"))
        with mock.patch.object(M, "modelos", return_value=lista[:1]):   # nunca cai no modelo pago
            self.assertFalse(M._achar("muse-gratis"))

    def test_passagem_nao_leva_json_cru(self):
        t = "\n".join(M.transcricao_muse(FIXTURE))
        self.assertIn("probe.txt", t)
        self.assertNotIn("payload_type", t)


if __name__ == "__main__":
    unittest.main()
