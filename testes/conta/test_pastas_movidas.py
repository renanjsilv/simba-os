"""Pasta arrumada em subpastas não trava o backup (o bisync conta movido como apagado).
Usa o rclone de verdade entre duas pastas temporárias; nada vai para a rede."""
import atexit
import os
from pathlib import Path
import shutil
import sys
import tempfile
import unittest

CONTA = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr/share/simba-apps/conta"
_TMP = Path(tempfile.mkdtemp(prefix="conta-movidas-"))
atexit.register(shutil.rmtree, _TMP, True)
os.environ["CONTA_HOME"] = str(_TMP / "home")
os.environ["CONTA_REMOTO"] = str(_TMP / "remoto")
os.environ["CONTA_RCLONE"] = shutil.which("rclone") or ""
# sem a configuração real: nenhum remoto do Drive existe para este teste
os.environ["RCLONE_CONFIG"] = str(_TMP / "rclone.conf")
(_TMP / "rclone.conf").write_text("")
sys.path.insert(0, str(CONTA))
sys.path.insert(0, str(CONTA.parents[0] / "idiomas"))

import conta as C  # noqa: E402

assert C.remoto_base().startswith(str(_TMP)), "teste não isolado"


@unittest.skipUnless(shutil.which("rclone"), "sem rclone")
class PastasMovidas(unittest.TestCase):
    def setUp(self):
        shutil.rmtree(C.HOME, True)
        shutil.rmtree(_TMP / "remoto", True)
        self.local = C.HOME / "Área de trabalho"
        self.local.mkdir(parents=True)
        self.remoto = Path(C.remoto_base()) / "dados/pastas/Área de trabalho"
        for i in range(10):
            (self.local / f"atalho {i}.desktop").write_text("x" * (i + 1))
        C.combinar_lista_pastas = lambda c: [{"nome": "Área de trabalho"}]
        C._caminho_local = lambda p: self.local
        self.assertEqual(self.rodar(), (True, ""))

    def rodar(self, silencioso=True):
        return C.sincronizar_pastas({}, silencioso)

    def nomes(self, raiz):
        return {str(p.relative_to(raiz)) for p in raiz.rglob("*") if p.is_file()}

    def mover(self, raiz, n):
        (raiz / "All").mkdir()
        for i in range(n):
            (raiz / f"atalho {i}.desktop").rename(raiz / "All" / f"atalho {i}.desktop")

    def test_movidos_aqui(self):
        self.mover(self.local, 9)
        (self.local / "atalho 9.desktop").unlink()
        self.assertEqual(self.rodar(), (True, ""))
        self.assertEqual(self.nomes(self.local), self.nomes(self.remoto))
        self.assertIn("All/atalho 0.desktop", self.nomes(self.remoto))
        self.assertNotIn("atalho 9.desktop", self.nomes(self.remoto))
        self.assertEqual(self.rodar(), (True, ""))

    def test_movidos_na_nuvem(self):
        self.mover(self.remoto, 10)
        self.assertEqual(self.rodar(), (True, ""))
        self.assertEqual(self.nomes(self.local), self.nomes(self.remoto))
        self.assertIn("All/atalho 0.desktop", self.nomes(self.local))

    def test_apagados_aqui_continuam_protegidos_ate_pedir(self):
        for i in range(9):
            (self.local / f"atalho {i}.desktop").unlink()
        self.assertFalse(self.rodar()[0])
        self.assertIn("atalho 0.desktop", self.nomes(self.remoto))
        self.assertEqual(self.rodar(silencioso=False), (True, ""))
        self.assertNotIn("atalho 0.desktop", self.nomes(self.remoto))
        lixeira = Path(C.remoto_base()) / "dados/lixeira"
        self.assertTrue(list(lixeira.rglob("atalho 0.desktop")))

    def test_apagados_na_nuvem_nunca_apagam_aqui(self):
        for i in range(9):
            (self.remoto / f"atalho {i}.desktop").unlink()
        self.assertFalse(self.rodar()[0])
        self.assertFalse(self.rodar(silencioso=False)[0])
        self.assertIn("atalho 0.desktop", self.nomes(self.local))


if __name__ == "__main__":
    unittest.main()
