"""Agentes que saíram do app."""
from pathlib import Path
import json
import sys
import tempfile
import unittest
from unittest import mock

RAIZ = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr"
sys.path.insert(0, str(RAIZ / "share/simba-apps/agentes"))

import motor as M  # noqa: E402


class Aposentados(unittest.TestCase):
    def test_somem_da_lista_guardada_e_mantem_o_nome(self):
        with tempfile.TemporaryDirectory() as d:
            f = Path(d, "config.json")
            f.write_text(json.dumps({"ordem": ["claude", "copilot", "muse", "muse-gratis", "pi", "grok"], "inativos": ["pi", "grok"]}))
            with mock.patch.object(M, "CONFIG", f), mock.patch.object(M, "_achar", return_value=None):
                c = M.ler_config(verificar=False)
        self.assertEqual((c["ordem"], c["inativos"]), (["claude", "grok"], ["grok"]))
        self.assertFalse(set(M.APOSENTADOS) & (set(M.AGENTES) | set(M.INSTALAR)))
        self.assertEqual(M.nome_agente("cursor-agent"), "Cursor")   # conversas antigas


if __name__ == "__main__":
    unittest.main()
