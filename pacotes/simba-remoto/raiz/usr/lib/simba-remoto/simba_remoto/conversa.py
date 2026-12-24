"""Conversa vista por quem conecta de um computador (mensagens e arquivos). O lado de quem é acessado fica
em host.py; o protocolo é o mesmo do celular: `chat`, `arq` e `arq_resp` no canal `controle`, e os bytes no
canal "arquivos", que o computador acessado abre."""
import asyncio
import logging
import os
import time
from pathlib import Path

from .arquivos import CanalArquivos, nome_seguro

log = logging.getLogger("simba-remoto.conversa")
ABERTOS = ("oferta", "aguardando", "aceito", "recebendo", "enviando")


class Conversa:
    """Uma por janela: continua a mesma quando a conexão cai e volta. Tudo roda no loop da conexão;
    `avisar(msg)` leva cada mensagem nova ou alterada para a interface."""

    def __init__(self, avisar):
        self.avisar = avisar
        self.msgs = {}
        self.enviar = None                  # manda no canal `controle` (None: desconectado)
        self.arq = None
        self.saindo = {}                    # id -> caminho, esperando o aceite

    def conectada(self, enviar):
        self.enviar = enviar

    def canal(self, canal):
        self.arq = CanalArquivos(canal, self._atualizar)

    def _msg(self, id, **campos):
        m = self.msgs.setdefault(id, {"id": id, "hora": time.time()})
        m.update(campos)
        self.avisar(dict(m))

    def _atualizar(self, id, **campos):
        if id in self.msgs:
            self._msg(id, **campos)

    def recebida(self, d):
        t = d.get("t")
        id = str(d.get("id") or os.urandom(6).hex())[:32]
        if t == "chat":
            texto = str(d.get("s") or "")[:5000]
            if texto.strip():
                self._msg(id, de="outro", tipo="texto", texto=texto)
        elif t == "arq":
            self._msg(id, de="outro", tipo="arquivo", nome=nome_seguro(d.get("nome", "arquivo")),
                      tam=max(0, int(d.get("tam") or 0)), estado="oferta", feito=0)
        elif t == "arq_resp":
            caminho = self.saindo.pop(id, None)
            if caminho is None:
                if not d.get("ok") and self.msgs.get(id, {}).get("estado") in ABERTOS:
                    self._atualizar(id, estado="cancelado")
            elif d.get("ok") and self.arq is not None:
                asyncio.ensure_future(self.arq.enviar(id, caminho))
            else:
                self._atualizar(id, estado="recusado")

    # ---- pedidos da interface
    def texto(self, s):
        s = (s or "").strip()[:5000]
        if s and self.enviar:
            id = os.urandom(6).hex()
            self.enviar({"t": "chat", "id": id, "s": s})
            self._msg(id, de="eu", tipo="texto", texto=s)

    def oferecer(self, caminho):
        try:
            tam = Path(caminho).stat().st_size
        except OSError:
            return
        if self.enviar:
            id, nome = os.urandom(6).hex(), Path(caminho).name
            self.saindo[id] = caminho
            self.enviar({"t": "arq", "id": id, "nome": nome, "tam": tam})
            self._msg(id, de="eu", tipo="arquivo", nome=nome, tam=tam, caminho=str(caminho),
                      estado="aguardando", feito=0)

    def responder(self, id, destino):
        m = self.msgs.get(id)
        if m is None or m.get("estado") != "oferta":
            return
        if destino and (self.arq is None or not self.enviar):
            self._atualizar(id, estado="erro", motivo="A conexão foi encerrada.")
            return
        if destino:
            self.arq.aceitar(id, destino, m.get("tam", 0))
        if self.enviar:
            self.enviar({"t": "arq_resp", "id": id, "ok": bool(destino)})
        self._atualizar(id, **({"estado": "aceito", "caminho": str(destino)} if destino else {"estado": "recusado"}))

    def cancelar(self, id):
        self.saindo.pop(id, None)
        if self.arq is not None:
            self.arq.cancelar(id)
        if self.enviar:
            self.enviar({"t": "arq_resp", "id": id, "ok": False})
        self._atualizar(id, estado="cancelado")

    def encerrada(self):
        self.enviar = self.arq = None
        self.saindo.clear()
        for id, m in list(self.msgs.items()):
            if m.get("estado") in ABERTOS:
                self._atualizar(id, estado="erro", motivo="A conexão foi encerrada.")

    def acoes(self, loop):
        """Para a ConversaJanela: funções chamadas da interface, com a chave da conversa na frente."""
        no = lambda f: (lambda _chave, *a: loop.call_soon_threadsafe(f, *a))  # noqa: E731
        return {"texto": no(self.texto), "arquivo": no(self.oferecer), "responder": no(self.responder),
                "cancelar": no(self.cancelar)}
