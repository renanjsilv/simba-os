"""Arquivos pela conversa: um canal de dados "arquivos", aberto pelo PC, usado nos dois sentidos.

Na conversa (canal `controle`) quem envia oferece `arq{id,nome,tam}`; quem recebe decide e
escolhe onde salvar, e responde `arq_resp{id,ok}`. Aceito, os bytes vão por aqui:
  {"t":"ini","id","tam"}  →  pedaços binários de 16 KB  →  {"t":"fim","id"}
e quem recebe confirma {"t":"salvo","id"} ou {"t":"erro","id","motivo"}. {"t":"cancelar","id"} vale
dos dois lados. Os binários que chegam são sempre do arquivo que o outro lado está mandando
(um de cada vez por sentido), então os dois sentidos podem correr juntos.
"""
import asyncio
import json
import logging
import os
import re
import subprocess
import sys
import time
from pathlib import Path

log = logging.getLogger("simba-remoto.arquivos")
PEDACO = 16 * 1024
FILA_MAX = 1 << 20          # bytes esperando no canal: acima disso, espera (o mouse não engasga)


def pasta_downloads():
    if os.environ.get("SIMBA_REMOTO_PASTA"):
        return Path(os.environ["SIMBA_REMOTO_PASTA"])
    if sys.platform != "win32":
        try:
            r = subprocess.run(["xdg-user-dir", "DOWNLOAD"], capture_output=True, text=True, timeout=3)
            p = r.stdout.strip()
            if r.returncode == 0 and p and p != str(Path.home()):
                return Path(p)
        except Exception:
            pass
    return Path.home() / "Downloads"


def nome_seguro(nome):
    nome = os.path.basename(str(nome).replace("\\", "/"))
    nome = re.sub(r'[\x00-\x1f<>:"/\\|?*]', "_", nome).strip(" .")
    return nome[:180] or "arquivo"


def tamanho_legivel(n):
    n = float(n or 0)
    for u in ("B", "KB", "MB", "GB"):
        if n < 1024 or u == "GB":
            return f"{n:.0f} {u}" if u == "B" else f"{n:.1f} {u}".replace(".", ",")
        n /= 1024


class CanalArquivos:
    def __init__(self, canal, avisar):
        """avisar(id, **campos): estado/progresso de uma transferência (para a conversa)."""
        self.canal = canal
        self.avisar = avisar
        self.aceitos = {}           # id -> (Path destino, tam): esperando os bytes
        self.atual = None           # recebendo agora: dict
        self.respostas = {}         # id -> Future (salvo/erro) dos que enviamos
        self.cancelados = set()
        self.trava = asyncio.Lock()
        self._ultimo = 0.0
        canal.on("message", self._msg)
        canal.on("close", self._fechou)

    @property
    def aberto(self):
        return self.canal.readyState == "open"

    def _mandar(self, d):
        try:
            if self.aberto:
                self.canal.send(json.dumps(d))
        except Exception as e:
            log.debug("arquivos: %s", e)

    def _progresso(self, id, estado, feito, tam):
        agora = time.monotonic()
        if agora - self._ultimo > 0.3 or feito >= tam:
            self._ultimo = agora
            self.avisar(id, estado=estado, feito=feito)

    # ---------------------------------------------------------------- recebendo
    def aceitar(self, id, destino, tam):
        self.aceitos[id] = (Path(destino), int(tam))

    def _msg(self, m):
        if isinstance(m, (bytes, bytearray)):
            a = self.atual
            if a is None:
                return
            a["recebido"] += len(m)
            if a["recebido"] > a["tam"]:
                self._descartar("tamanho errado")
                return
            try:
                a["f"].write(m)
            except OSError as e:
                self._descartar("sem espaço no computador" if e.errno == 28 else "não deu para gravar")
                return
            self._progresso(a["id"], "recebendo", a["recebido"], a["tam"])
            return
        try:
            d = json.loads(m)
        except Exception:
            return
        t, id = d.get("t"), str(d.get("id", ""))
        if t == "ini":
            self._descartar(None)
            alvo = self.aceitos.pop(id, None)
            if alvo is None:
                self._mandar({"t": "erro", "id": id, "motivo": "não aceito"})
                return
            destino, tam = alvo
            parte = destino.with_name(destino.name + ".parte")
            try:
                destino.parent.mkdir(parents=True, exist_ok=True)
                f = open(parte, "wb")
            except OSError as e:
                log.warning("arquivo: %s", e)
                self._mandar({"t": "erro", "id": id, "motivo": "não deu para gravar no computador"})
                self.avisar(id, estado="erro", motivo="Não deu para gravar nessa pasta.")
                return
            self.atual = {"id": id, "f": f, "parte": parte, "destino": destino, "tam": tam, "recebido": 0}
            self.avisar(id, estado="recebendo", feito=0)
        elif t == "fim":
            a = self.atual
            if a is None or a["id"] != id:
                return
            self.atual = None
            a["f"].close()
            if a["recebido"] != a["tam"]:
                a["parte"].unlink(missing_ok=True)
                self._mandar({"t": "erro", "id": id, "motivo": "arquivo incompleto"})
                self.avisar(id, estado="erro", motivo="O arquivo chegou incompleto.")
                return
            os.replace(a["parte"], a["destino"])
            log.info("arquivo recebido: %s (%d B)", a["destino"], a["tam"])
            self._mandar({"t": "salvo", "id": id})
            self.avisar(id, estado="salvo", caminho=str(a["destino"]), feito=a["tam"])
        elif t == "cancelar":
            if self.atual and self.atual["id"] == id:
                self._descartar(None)
            self.aceitos.pop(id, None)
            self.cancelados.add(id)
            r = self.respostas.get(id)
            if r and not r.done():
                r.set_result({"t": "cancelar"})
            self.avisar(id, estado="cancelado")
        elif t in ("salvo", "erro"):
            r = self.respostas.get(id)
            if r and not r.done():
                r.set_result(d)

    def _descartar(self, motivo):
        a, self.atual = self.atual, None
        if a is None:
            return
        try:
            a["f"].close()
            a["parte"].unlink(missing_ok=True)
        except OSError:
            pass
        if motivo:
            self._mandar({"t": "erro", "id": a["id"], "motivo": motivo})
            self.avisar(a["id"], estado="erro", motivo=motivo[:1].upper() + motivo[1:] + ".")

    def cancelar(self, id):
        """Desiste de um arquivo (enviando ou recebendo)."""
        self.cancelados.add(id)
        self.aceitos.pop(id, None)
        if self.atual and self.atual["id"] == id:
            self._descartar(None)
        r = self.respostas.get(id)
        if r and not r.done():
            r.set_result({"t": "cancelar"})
        self._mandar({"t": "cancelar", "id": id})

    def _fechou(self):
        a = self.atual
        self._descartar(None)
        if a:
            self.avisar(a["id"], estado="erro", motivo="A conexão caiu.")
        for id, r in self.respostas.items():
            if not r.done():
                r.set_result({"t": "erro", "motivo": "a conexão caiu"})

    # ---------------------------------------------------------------- enviando
    async def enviar(self, id, caminho):
        caminho = Path(caminho)
        fut = self.respostas[id] = asyncio.get_running_loop().create_future()
        try:
            async with self.trava:
                if id in self.cancelados:
                    return
                tam = caminho.stat().st_size
                self._mandar({"t": "ini", "id": id, "tam": tam})
                self.avisar(id, estado="enviando", feito=0)
                feito = 0
                with open(caminho, "rb") as f:
                    while not fut.done():
                        b = f.read(PEDACO)
                        if not b:
                            break
                        while self.canal.bufferedAmount > FILA_MAX and self.aberto and not fut.done():
                            await asyncio.sleep(0.02)
                        if not self.aberto:
                            raise ConnectionError("a conexão caiu")
                        if fut.done():
                            break
                        self.canal.send(b)
                        feito += len(b)
                        self._progresso(id, "enviando", feito, tam)
                if not fut.done():
                    self._mandar({"t": "fim", "id": id})
                r = await asyncio.wait_for(fut, 180)
            if r.get("t") == "salvo":
                self.avisar(id, estado="entregue", feito=tam)
            elif r.get("t") == "cancelar":
                self.avisar(id, estado="cancelado")
            else:
                self.avisar(id, estado="erro", motivo=f"Não chegou: {r.get('motivo') or 'erro no outro lado'}.")
        except Exception as e:
            log.warning("envio de arquivo: %s", e)
            self.avisar(id, estado="erro", motivo="A conexão caiu durante o envio." if isinstance(
                e, ConnectionError) else "Não foi possível enviar.")
        finally:
            self.respostas.pop(id, None)
