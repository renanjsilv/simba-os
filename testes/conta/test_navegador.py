"""Backup do navegador: do Simba Web vão favoritos, histórico e ajustes, nunca cookies nem sessões;
o que veio do Brave entra no Simba Web. Tudo com HOME temporário e rclone falso."""
import atexit
import json
import os
from pathlib import Path
import shutil
import sqlite3
import sys
import tempfile
import unittest

CONTA = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr/share/simba-apps/conta"
_TMP = Path(tempfile.mkdtemp(prefix="conta-teste-"))
atexit.register(shutil.rmtree, _TMP, True)
os.environ["CONTA_HOME"] = str(_TMP / "home")
os.environ["CONTA_REMOTO"] = str(_TMP / "remoto")
(_TMP / "rclone").write_text("#!/bin/sh\nexit 99\n")
(_TMP / "rclone").chmod(0o755)
os.environ["CONTA_RCLONE"] = str(_TMP / "rclone")
sys.path[:0] = [str(CONTA), str(CONTA.parent / "idiomas")]
import conta as C  # noqa: E402

assert str(C.SIMBA_WEB).startswith(str(_TMP)) and str(C.ESTADO).startswith(str(_TMP)), "teste não isolado"


def favoritos():
    con = sqlite3.connect(C.SIMBA_WEB / "simba.db")
    try:
        return dict(con.execute("SELECT f.url, coalesce(p.titulo,'') FROM favoritos f LEFT JOIN favoritos p ON p.id=f.pai WHERE f.url IS NOT NULL"))
    finally:
        con.close()


def sql(cmd, *a):
    con = sqlite3.connect(C.SIMBA_WEB / "simba.db")
    with con:
        r = con.execute(cmd, a).fetchall()
    con.close()
    return r


class Navegador(unittest.TestCase):
    def setUp(self):
        shutil.rmtree(C.HOME, True)
        C.SIMBA_WEB.mkdir(parents=True)
        C.ESTADO.parent.mkdir(parents=True, exist_ok=True)

    def test_sessoes_ficam_fora(self):
        for a in ("Default/Cookies", "Default/Local Storage/leveldb/1.ldb", "simba.db", "simba.json"):
            p = C.SIMBA_WEB / a
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text("x")
        (C.HOME / ".config/foot").mkdir()
        (C.HOME / ".config/foot/foot.ini").write_text("x")
        lista, _ = C.listar_arquivos({"categorias": {"config": True}, "pastas_personalizadas": []})
        self.assertEqual(lista, [".config/foot/foot.ini"])

    def test_navegador_que_sincroniza_sozinho(self):
        arvore, hist = [{"nome": "A", "url": "https://a.com/"}], [("https://a.com/", "A", 3, 1000)]
        (C.SIMBA_WEB / "conta.json").write_text(json.dumps({"origem": "sistema", "confirmada": True, "favoritos": True}))
        self.assertEqual(C._juntar_web(arvore, hist), 0)
        self.assertEqual(favoritos(), {})
        self.assertEqual(sql("SELECT vezes FROM historico"), [(3,)])   # o histórico continua vindo
        self.assertEqual(C._juntar_web(arvore, [], tudo=True), 1)      # restaurar a pedido traz tudo

    def test_vai_e_volta(self):
        C._juntar_web([{"nome": "P", "filhos": [{"nome": "A", "url": "https://a.com/"}]}, {"nome": "B", "url": "https://b.com/"}],
                      [("https://a.com/", "A", 3, 1000)], tudo=True)
        sql("CREATE TABLE baixas(caminho TEXT)")
        (C.SIMBA_WEB / "simba.json").write_text("{}")
        nuvem = _TMP / "nuvem"
        shutil.rmtree(nuvem, True)
        C.guardar_simba_web(nuvem)
        self.assertEqual(sorted(p.name for p in nuvem.iterdir()), ["simba.db", "simba.json"])
        # outra máquina, vazia: recebe tudo, na mesma pasta
        shutil.rmtree(C.HOME, True)
        C.ESTADO.parent.mkdir(parents=True, exist_ok=True)
        self.assertEqual(C.juntar_simba_web(nuvem), 2)
        self.assertEqual(favoritos(), {"https://a.com/": "P", "https://b.com/": ""})
        self.assertTrue((C.SIMBA_WEB / "simba.json").exists())
        # de novo não duplica; o que a pessoa apagou aqui não volta na sincronização, só ao restaurar
        self.assertEqual(C.juntar_simba_web(nuvem), 0)
        sql("DELETE FROM favoritos")
        sql("DELETE FROM historico")
        self.assertEqual(C.juntar_simba_web(nuvem), 0)
        self.assertEqual((favoritos(), sql("SELECT * FROM historico")), ({}, []))
        self.assertEqual(sql("SELECT count(*) FROM favoritos"), [(0,)], "sobrou pasta vazia")
        self.assertEqual(C.juntar_simba_web(nuvem, tudo=True), 2)
        self.assertEqual(sql("SELECT url,vezes FROM historico"), [("https://a.com/", 3)])

    def test_backup_do_brave_entra_no_simba_web(self):
        b = _TMP / "brave"
        shutil.rmtree(b, True)
        b.mkdir()
        (b / "Bookmarks").write_text(json.dumps({"roots": {"bookmark_bar": {"children": [
            {"type": "folder", "name": "Jogos", "children": [{"type": "url", "name": "X", "url": "https://x.com/"}]}]}, "sync": "1"}}))
        con = sqlite3.connect(b / "History")
        con.execute("CREATE TABLE urls(url,title,visit_count,last_visit_time,hidden)")
        con.execute("INSERT INTO urls VALUES('https://x.com/','X',4,?,0)", ((1700000000000 + 11644473600000) * 1000,))
        con.commit()
        con.close()
        self.assertEqual(C._brave_para_web(b), 1)
        self.assertEqual(favoritos(), {"https://x.com/": "Jogos"})
        self.assertEqual(sql("SELECT * FROM historico"), [("https://x.com/", "X", 4, 1700000000000)])


if __name__ == "__main__":
    unittest.main()
