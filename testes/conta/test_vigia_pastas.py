"""Vigia das pastas da Conta (simba-residente vigiar-pastas): sincroniza quando um arquivo muda.
Pasta pessoal temporária e `systemctl` falso: nada chega ao serviço nem ao Drive de verdade.
Uso: RESIDENTE=<binário> test_vigia_pastas.py"""
import concurrent.futures
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

BIN = os.environ.get("RESIDENTE", "/usr/lib/simba-residente/simba-residente")
FALSO = """#!/bin/sh
case "$*" in
  "--user is-active conta-sync.timer") cat "$HOME/timer" ;;
  "--user is-active conta-sync.service") cat "$HOME/servico" ;;
  "--user start conta-sync.service") date +%s.%N >> "$HOME/envios"; sleep "$(cat "$HOME/demora")"; exit "$(cat "$HOME/codigo")" ;;
  *) echo "inesperado: $*" >> "$HOME/erros" ;;
esac
"""


class Casa:
    def __enter__(self):
        self.h = Path(tempfile.mkdtemp(prefix="vigia-"))
        (self.h / "bin").mkdir(); (self.h / "Simba Conta").mkdir()
        f = self.h / "bin/systemctl"; f.write_text(FALSO); f.chmod(0o755)
        self.por(timer="active", servico="inactive", demora="0", codigo="0", envios="", erros="")
        self.docs = self.pasta("Documentos"); (self.docs / "Sub").mkdir(); (self.docs / "node_modules").mkdir()
        self.p = subprocess.Popen([BIN, "vigiar-pastas"], env={"HOME": str(self.h), "PATH": f"{self.h}/bin:/usr/bin"})
        time.sleep(.5)
        return self

    def __exit__(self, *a):
        self.p.kill(); self.p.wait(); shutil.rmtree(self.h)

    def por(self, **k):
        for n, v in k.items(): (self.h / n).write_text(v)

    def pasta(self, n):
        d = self.h / n; d.mkdir(); (self.h / "Simba Conta" / n).symlink_to(d); return d

    def envios(self): return len((self.h / "envios").read_text().split())

    def espera(self, n, seg):
        """Chega a n envios em até `seg` segundos; devolve quanto levou."""
        t = time.time()
        while self.envios() < n:
            assert time.time() - t < seg, f"{self.envios()} de {n} envios em {seg}s"
            time.sleep(.1)
        return time.time() - t

    def nada(self, seg, n=0):
        time.sleep(seg); assert self.envios() == n, f"{self.envios()} envios, esperado {n}"


def arquivo_novo_na_hora():
    with Casa() as c:
        c.nada(4); (c.docs / "nota.txt").write_text("oi"); t = c.espera(1, 6); c.nada(7, 1)
        assert t >= 2.5, t
        with open(c.docs / "nota.txt", "a") as f: f.write("mais")
        c.espera(2, 6); (c.docs / "nota.txt").unlink(); c.espera(3, 12)

def copia_grande_vira_um_envio():
    with Casa() as c:
        for i in range(40): (c.docs / f"foto {i}.jpg").write_text("x"); time.sleep(.1)
        c.espera(1, 6); c.nada(7, 1)

def subpastas_novas_e_movidas():
    with Casa() as c:
        (c.docs / "Sub/a.txt").write_text("a"); c.espera(1, 6)
        (c.docs / "Nova/Funda").mkdir(parents=True); c.espera(2, 12)
        (c.docs / "Nova/Funda/b.txt").write_text("b"); c.espera(3, 12)
        (c.docs / "Nova").rename(c.docs / "Outra"); c.espera(4, 12)
        (c.docs / "Outra/Funda/c.txt").write_text("c"); c.espera(5, 12)

def ignora_temporarios():
    with Casa() as c:
        for n in ("filme.mkv.part", "x.crdownload", ".~lock.a.odt#", "node_modules/x.js"): (c.docs / n).write_text("x")
        c.nada(7); (c.docs / "filme.mkv.part").rename(c.docs / "filme.mkv"); c.espera(1, 6)

def mudanca_durante_o_envio_vai_no_seguinte():
    with Casa() as c:
        c.por(demora="5"); (c.docs / "a").write_text("a"); c.espera(1, 6)
        time.sleep(1); (c.docs / "b").write_text("b"); c.nada(3, 1); c.espera(2, 12)

def espera_rodada_do_timer():
    with Casa() as c:
        c.por(servico="activating"); (c.docs / "a").write_text("a"); c.nada(8); c.por(servico="inactive"); c.espera(1, 5)

def automatico_desligado_nao_envia():
    with Casa() as c:
        c.por(timer="inactive"); (c.docs / "a").write_text("a"); c.nada(8)

def falha_nao_insiste():
    with Casa() as c:
        c.por(codigo="1"); (c.docs / "a").write_text("a"); c.espera(1, 6); (c.docs / "b").write_text("b"); c.nada(15, 1); c.por(codigo="0"); c.espera(2, 25)

def gravacao_sem_fim_nao_segura():
    with Casa() as c:
        t = time.time()
        while time.time() - t < 63 and not c.envios(): (c.docs / "log.txt").write_text(str(time.time())); time.sleep(.5)
        assert c.envios() == 1

def pasta_escolhida_depois():
    with Casa() as c:
        f = c.pasta("Fotos"); time.sleep(62); (f / "a.jpg").write_text("a"); c.espera(1, 8)

def parado_nao_gasta():
    with Casa() as c:
        time.sleep(10); s = open(f"/proc/{c.p.pid}/stat").read().rsplit(")", 1)[1].split(); assert int(s[11]) + int(s[12]) <= 2, s[11:13]
        rss = int(next(l for l in open(f"/proc/{c.p.pid}/status") if l.startswith("VmRSS")).split()[1]); assert rss < 8000, rss

if __name__ == "__main__":
    l = [v for k, v in list(globals().items()) if callable(v) and getattr(v, "__module__", "") == "__main__" and k != "Casa"]
    ruim = 0
    with concurrent.futures.ThreadPoolExecutor(len(l)) as ex:
        for f, r in [(f, ex.submit(f)) for f in l]:
            e = r.exception(); ruim += bool(e); print("FALHOU" if e else "ok    ", f.__name__, repr(e) if e else "", flush=True)
    print(f"{len(l) - ruim}/{len(l)}"); sys.exit(bool(ruim))
