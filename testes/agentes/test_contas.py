"""Mais de uma conta do Claude e do ChatGPT: pastas, atalhos, lista e remoção (pasta pessoal falsa)."""
import base64
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

RAIZ = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr"
_CASA = tempfile.TemporaryDirectory()
CASA = Path(_CASA.name)
os.environ["HOME"] = str(CASA)          # antes do import: nunca encosta nos logins de verdade
sys.path.insert(0, str(RAIZ / "share/simba-apps/agentes"))
import motor as M  # noqa: E402

C = M.contas


def entrar_claude(a, uuid, email):
    raiz = C.PASTA / a if C.eh_extra(a) else CASA / ".claude"
    arq = raiz / ".claude.json" if C.eh_extra(a) else CASA / ".claude.json"
    d = json.loads(arq.read_text()) if arq.exists() else {}
    d["oauthAccount"] = {"accountUuid": uuid, "organizationUuid": "o" + uuid, "emailAddress": email}
    arq.write_text(json.dumps(d))
    (raiz / ".credentials.json").write_text('{"claudeAiOauth": {"accessToken": "x"}}')


class Contas(unittest.TestCase):
    def setUp(self):
        assert M.HOME == CASA and C.HOME == CASA
        subprocess.run(["find", str(CASA), "-mindepth", "1", "-delete"], check=True)
        (CASA / ".claude/projects").mkdir(parents=True)
        (CASA / ".claude/projects/sessao.jsonl").write_text("oi")
        (CASA / ".claude/settings.json").write_text("{}")
        (CASA / ".codex").mkdir()
        entrar_claude("claude", "1", "um@x.com")
        falso = CASA / ".local/bin"
        falso.mkdir(parents=True)
        for n in ("claude", "codex"):
            (falso / n).write_text("#!/bin/sh\n")
            (falso / n).chmod(0o755)
        M.ler_config(verificar=False)

    def test_base(self):
        self.assertEqual([C.base(x) for x in ("claude", "claude-2", "codex-13", "cursor-agent", None, "claude-x")],
                         ["claude", "claude", "codex", "cursor-agent", None, "claude-x"])

    def test_ciclo(self):
        a = M.adicionar_conta("claude", "Trabalho")
        self.assertEqual(a, "claude-2")
        self.assertEqual(M.AGENTES[a]["nome"], "Claude Code · Trabalho")
        ordem = M.ler_config(verificar=False)["ordem"]
        self.assertEqual(ordem.index(a), ordem.index("claude") + 1)
        self.assertIs(M.conectado(a), False)                       # não herda o login da principal
        self.assertNotIn("oauthAccount", json.loads((C.PASTA / a / ".claude.json").read_text()))
        self.assertEqual(M.contas.ambiente(a), {"CLAUDE_CONFIG_DIR": str(C.PASTA / a)})
        self.assertEqual(M.contas.ambiente("claude"), {})
        self.assertTrue((C.PASTA / a / "projects/sessao.jsonl").exists())
        self.assertEqual((C.PASTA / a).stat().st_mode & 0o777, 0o700)

        entrar_claude(a, "1", "um@x.com")
        self.assertEqual(C.repetida(a, list(M.AGENTES)), "claude")
        entrar_claude(a, "2", "dois@x.com")
        self.assertIsNone(C.repetida(a, list(M.AGENTES)))
        self.assertIs(M.conectado(a), True)
        self.assertEqual(C.identidade(a)[0], "dois@x.com")
        self.assertEqual(C.identidade("claude")[0], "um@x.com")

        M.ativar_agente(a)
        c = M.ler_config(verificar=False)
        self.assertIn(a, M.candidatos(c))
        self.assertNotIn(a, M.candidatos(c, cascata=True))         # só entra na fila se a pessoa colocar
        for entra in ("1", "0", "1"):
            subprocess.run([sys.executable, str(RAIZ / "bin/agentes"), "cascata", a, entra], check=True,
                           env=dict(os.environ, AGENTES_LIB=str(RAIZ / "share/simba-apps/agentes")))
            c = M.ler_config(verificar=False)
            self.assertEqual(a in M.candidatos(c, cascata=True), entra == "1")
            self.assertIn(a, M.candidatos(c))                      # fora da fila, continua no seletor
        M.definir_cascata(c, "claude", False)
        self.assertNotIn("claude", M.candidatos(c, cascata=True))
        self.assertIn("claude", M.candidatos(c))
        M.marcar_esgotado(a)
        self.assertTrue(M.esgotado_ate(a))
        self.assertFalse(M.esgotado_ate("claude"))                 # limite por conta
        c["modelos"] = {a: "opus"}
        self.assertIn("opus", M.montar_comando(a, "oi", c))
        self.assertNotIn("opus", M.montar_comando("claude", "oi", c))

        r = subprocess.run([sys.executable, str(RAIZ / "bin/agentes"), "estado", "--rapido"], capture_output=True,
                           text=True, env=dict(os.environ, AGENTES_LIB=str(RAIZ / "share/simba-apps/agentes")))
        e = {x["id"]: x for x in json.loads(r.stdout)["agentes"]}
        self.assertEqual((e[a]["contaExtra"], e[a]["contaEmail"], e[a]["instalavel"]), ("Trabalho", "dois@x.com", False))
        self.assertEqual(e["claude"]["contaExtra"], "")

        self.assertTrue(M.remover_conta(a))
        self.assertNotIn(a, M.AGENTES)
        self.assertNotIn(a, M.ler_config(verificar=False)["ordem"])
        self.assertFalse((C.PASTA / a).exists())
        self.assertEqual((CASA / ".claude/projects/sessao.jsonl").read_text(), "oi")   # atalhos, não cópias
        self.assertTrue((CASA / ".claude/.credentials.json").exists())
        self.assertEqual(M.adicionar_conta("claude"), "claude-3")  # número não é reaproveitado

    def test_principal_nunca_some(self):
        self.assertFalse(M.remover_conta("claude"))
        self.assertTrue((CASA / ".claude/.credentials.json").exists())

    def test_nomes(self):
        a, b = M.adicionar_conta("claude", "X"), M.adicionar_conta("claude", "X")
        self.assertNotEqual(C._ler()["contas"][a], C._ler()["contas"][b])
        C.renomear(b, "Casa")
        M.ler_config(verificar=False)
        self.assertEqual(M.AGENTES[b]["nome"], "Claude Code · Casa")

    def test_codex(self):
        a = M.adicionar_conta("codex", "Empresa")
        corpo = base64.urlsafe_b64encode(json.dumps({"email": "e@x.com"}).encode()).decode().rstrip("=")
        (C.PASTA / a / "auth.json").write_text(json.dumps({"tokens": {"id_token": f"h.{corpo}.s", "account_id": "9"}}))
        self.assertEqual(C.identidade(a), ("e@x.com", "e@x.com/9"))
        self.assertIs(M.conectado(a), True)
        self.assertIs(M.conectado("codex"), False)
        self.assertEqual(M.contas.ambiente(a), {"CODEX_HOME": str(C.PASTA / a)})


if __name__ == "__main__":
    unittest.main()
