"""Servidor do Simba Remoto: espera conexões (LAN + DHT), pede aprovação e transmite a tela por WebRTC."""
import asyncio
import base64
import collections
import fractions
import hmac
import json
import logging
import os
import random
import socket
import sys
import threading
import time
from pathlib import Path

import av
import numpy as np
from aiortc import (RTCConfiguration, RTCIceServer, RTCPeerConnection,
                    RTCSessionDescription, VideoStreamTrack)
from aiortc.codecs import vpx

from . import nat
from .ritmo import Ritmo
from .dht import DHT
from .sinal import (PORTA_LAN, SAL_ENDERECOS, CanalDHT, CanalLAN, Chaves, chave_senha,
                    enderecos_locais, prova_senha)

log = logging.getLogger("simba-remoto")
STUN = "stun:stun.l.google.com:19302"

# Tela tem muito texto: codificador afinado (preset rápido, CRF, sem recriar a cada variação de banda)
from . import codificador  # noqa: E402
codificador.instalar()

# Uma interface sem internet (rede do Android, VPN) segurava a resposta até 5 s esperando o STUN; quando
# ele responde é em ~50 ms, e o caminho pela rede local e por IPv6 nem depende dele.
import aioice.ice  # noqa: E402
aioice.ice.Connection.get_component_candidates.__defaults__ = (0.8,)
vpx.DEFAULT_BITRATE = 3_000_000
vpx.MAX_BITRATE = 6_000_000


from .config import (CONFIG, carregar_config, salvar_config, novo_codigo, definir_senha,  # noqa: E402,F401
                     salvar_recente, remover_recente, obter_recentes, salvar_senha_remota,
                     obter_senha_remota, remover_senha_remota)


def _sem_fotos(d):
    """Para o log: as fotos (bytes) viram só o tamanho; antes cada evento gravava a foto inteira."""
    if isinstance(d, dict):
        return {k: (f"<foto {len(v)} B>" if k == "foto" and v else _sem_fotos(v)) for k, v in d.items()}
    if isinstance(d, list):
        return [_sem_fotos(x) for x in d]
    return d


class TrackTela(VideoStreamTrack):
    def __init__(self):
        super().__init__()
        self.loop = asyncio.get_running_loop()
        self.novo = asyncio.Event()
        self.ultimo = None
        # GPU (captura.va): a trilha entrega o H.264 já pronto (av.Packet) em vez de quadros
        self.ramal = None                   # captura.Ramal: codificador só desta conexão
        self.ritmo = Ritmo()
        self.ultimo_pts = 0
        self.aus = collections.deque()
        self.esperando_chave = True
        self.ultima_chave = 0.0
        self.t0 = time.monotonic()
        self.liberada = asyncio.Event()     # só há vídeo depois do aceite e com a captura pronta

    @property
    def h264(self):
        return self.ramal is not None

    def usar_h264(self, captura):
        self.largar_ramal()
        self.ritmo.teto = captura.bps_max()
        self.ritmo.alvo = min(self.ritmo.alvo, self.ritmo.teto)
        self.ramal = captura.ramal(self.au, self.ritmo.alvo)
        self.recomecar()

    def largar_ramal(self):
        r, self.ramal = self.ramal, None
        if r:
            r.fechar()

    def ajustar_banda(self):
        if self.ramal:
            self.ramal.banda(self.ritmo.alvo)

    def recomecar(self):
        """Próximo quadro enviado será um completo (quem acabou de conectar não tem a imagem anterior)."""
        self.aus.clear()
        self.esperando_chave = True
        self.ultima_chave = time.monotonic()
        if self.ramal:
            self.ramal.pedir_chave()

    def pedir_chave(self):                  # PLI/FIR do cliente (codificador.instalar)
        agora = time.monotonic()
        if self.ramal and agora - self.ultima_chave > 0.5:
            self.ultima_chave = agora
            self.ramal.pedir_chave()

    def au(self, dados, chave):             # thread do GStreamer
        self.loop.call_soon_threadsafe(self._au, dados, chave)

    def _au(self, dados, chave):
        if self.esperando_chave and not chave:
            return                          # sem o quadro-chave o resto não decodifica
        self.esperando_chave = False
        self.aus.append(dados)
        if len(self.aus) > 20:              # 1/3 s: a rede não está dando conta: recomeça de um quadro-chave
            self.recomecar()
        self.novo.set()

    def quadro(self, dados, w, h):          # thread do GStreamer
        self.ultimo = (dados, w, h)
        self.loop.call_soon_threadsafe(self.novo.set)

    async def recv(self):
        # antes: um quadro preto de 640x360 ia na frente, codificado por software
        await self.liberada.wait()
        if self.h264:
            while not self.aus:
                self.novo.clear()
                await self.novo.wait()
            pacote = av.Packet(self.aus.popleft())
            pacote.pts = self._agora()
            pacote.time_base = fractions.Fraction(1, 90000)
            pacote.opaque = self            # codificador.instalar: repassa a banda à captura
            return pacote
        if self.ultimo is None or not self.novo.is_set():
            try:
                await asyncio.wait_for(self.novo.wait(), 1.0)
            except asyncio.TimeoutError:
                pass
        self.novo.clear()
        if self.ultimo is None:
            quadro = av.VideoFrame(640, 360, "yuv420p")
            for p in quadro.planes:
                p.update(bytes(p.buffer_size))
        else:
            dados, w, h = self.ultimo
            arr = np.frombuffer(dados, np.uint8)[: w * h * 3 // 2].reshape(h * 3 // 2, w)
            quadro = av.VideoFrame.from_ndarray(arr, format="yuv420p")
        quadro.pts = self._agora()
        quadro.time_base = fractions.Fraction(1, 90000)
        return quadro

    def _agora(self):
        self.ultimo_pts = max(self.ultimo_pts + 1, int((time.monotonic() - self.t0) * 90000))
        return self.ultimo_pts


def _espacar(sender, ritmo):
    """Os pacotes do vídeo desta conexão saem no ritmo dela, sem rajadas (ver ritmo.vez)."""
    transporte = sender.transport
    enviar = transporte._send_rtp

    async def _send_rtp(dados):
        await ritmo.vez(len(dados))
        await enviar(dados)
    transporte._send_rtp = _send_rtp


def separar_som(sdp: str) -> str:
    """Põe o som num "stream" próprio. No mesmo do vídeo, o Android sincroniza boca e voz como num filme:
    a imagem espera o som passar pelo alto-falante (até 0,5 s de atraso no controle do computador)."""
    saida, som = [], False
    for l in sdp.split("\r\n"):
        if l.startswith("m="):
            som = l.startswith("m=audio")
        elif som and l.startswith("a=msid:"):
            l = "a=msid:som-do-pc " + l.split(" ", 1)[-1]
        elif som and l.startswith("a=ssrc:") and " cname:" in l:
            l = l.split(" cname:")[0] + " cname:som-do-pc"
        elif som and l.startswith("a=ssrc:") and " msid:" in l:
            l = l.split(" msid:")[0] + " msid:som-do-pc " + l.rsplit(" ", 1)[-1]
        saida.append(l)
    return "\r\n".join(saida)


def codec_video(sdp: str) -> str:
    """Codec escolhido na resposta SDP (o 1º do m=video), em minúsculas: "h264", "vp8"…"""
    pt = None
    for l in sdp.replace("\r\n", "\n").split("\n"):
        if l.startswith("m=video"):
            p = l.split()
            pt = p[3] if len(p) > 3 else None
        elif pt and l.startswith(f"a=rtpmap:{pt} "):
            return l.split(" ", 1)[1].split("/")[0].lower()
    return ""


def consertar_oferta(sdp: str) -> str:
    """Conserta e otimiza a oferta SDP:
    1. Seções de áudio sem Opus recebem Opus (evita recusa pelo aiortc).
    2. Prioriza H264 sobre VP8 no m=video: o aiortc escolhe o primeiro codec compatível
       ao gerar a resposta. O H264 usa nosso codificador afinado (zerolatency/ultrafast)
       e decodificação acelerada por hardware no cliente, enquanto o VP8 consome muito mais CPU."""
    linhas = sdp.replace("\r\n", "\n").split("\n")
    h264_pts = set()
    for l in linhas:
        if l.startswith("a=rtpmap:") and "h264" in l.lower():
            pt = l[9:].split(" ", 1)[0]
            h264_pts.add(pt)

    saida = []
    i = 0
    while i < len(linhas):
        l = linhas[i]
        if l.startswith("m=video"):
            partes = l.split(" ")
            cab = partes[:3]
            pts = partes[3:]
            h264 = [p for p in pts if p in h264_pts]
            outros = [p for p in pts if p not in h264_pts]
            saida.append(" ".join(cab + h264 + outros))
            # o aiortc escolhe pela ordem das linhas a=rtpmap (não pela do m=video): sem isto
            # a resposta saía sempre em VP8. Os rtpmap de H264 vão para as primeiras posições.
            fim = i + 1
            while fim < len(linhas) and not linhas[fim].startswith("m="):
                fim += 1
            secao = linhas[i + 1:fim]
            mapas = [x for x in secao if x.startswith("a=rtpmap:")]
            mapas = ([x for x in mapas if x[9:].split(" ", 1)[0] in h264_pts]
                     + [x for x in mapas if x[9:].split(" ", 1)[0] not in h264_pts])
            saida += [mapas.pop(0) if x.startswith("a=rtpmap:") else x for x in secao if x]
            i = fim
            continue
        if l.startswith("m=audio"):
            fim = i + 1
            while fim < len(linhas) and not linhas[fim].startswith("m="):
                fim += 1
            secao = linhas[i + 1:fim]
            if not any(x.lower().startswith("a=rtpmap:") and "opus/" in x.lower() for x in secao):
                saida.append(" ".join(l.split(" ")[:3] + ["111"]))
                saida += [x for x in secao if x and not x.startswith(("a=rtpmap:", "a=fmtp:", "a=rtcp-fb:"))]
                saida += ["a=rtpmap:111 opus/48000/2", "a=fmtp:111 minptime=10;useinbandfec=1"]
                i = fim
                continue
        if l:
            saida.append(l)
        i += 1
    return "\r\n".join(saida) + "\r\n"


class _EntradaTeste:
    def tratar(self, msg):
        log.info("entrada (teste): %s", msg)

    def fechar(self):
        pass


class Sessao:
    def __init__(self, servidor, cab, sdp_oferta, responder, autorizado=False):
        self.s = servidor
        self.autorizado = autorizado        # senha, ficha de reconexão ou aparelho confiável conferidos
        self.aprovacao = None               # tarefa esperando o clique no PC
        self.ficha = None
        self.encerrada = False
        self.conectado = False
        self.aceita = False                 # só depois do aceite a tela e o mouse/teclado passam
        self.controle = True                # False = só ver a tela
        self.pausado = False                # o dono está mexendo no mouse
        self.inicio = None
        self.cab = cab
        self.sdp_oferta = sdp_oferta
        self.responder = responder          # async fn(selado)
        self.pc = None
        self.track = None
        self.entrada = None
        self.canal = None
        self.captura = None
        self.codec = ""
        self.fim = asyncio.Event()
        self.ola = asyncio.Event()
        # v2: a resposta vai na hora e o aceite acontece dentro da conexão (com nome e foto)
        self.v2 = bool(cab.get("v2"))
        self.perfil = {"nome": str(cab.get("nome", "?"))[:60] or "?",
                       "so": str(cab.get("so", ""))[:12], "ap": str(cab.get("ap", ""))[:40]}
        self.foto = None
        self.chave_aparelho = None          # aparelho confiável: chave enviada depois do aceite
        self.recursos = set()               # o que o cliente sabe fazer além da tela: clip, arq, som
        self.som = None                     # TrackSom (só se a oferta pediu áudio e o PC tem som)
        self.arq = None                     # arquivos.CanalArquivos (aberto pelo PC, nos dois sentidos)
        self.saindo = {}                    # id -> caminho: arquivos oferecidos daqui, esperando o aceite

    @property
    def nome(self):
        return self.perfil["nome"]

    def info(self):
        return {"sid": self.cab.get("sid", ""), "nome": self.nome, "so": self.perfil.get("so", ""),
                "ap": self.perfil.get("ap", ""), "foto": self.foto, "inicio": self.inicio,
                "controle": self.controle, "pausado": self.pausado, "conectado": self.conectado,
                "chat": "chat" in self.recursos, "chave": self.chave_conversa}

    @property
    def chave_conversa(self):
        """A conversa continua a mesma quando o aparelho reconecta."""
        return f"{self.perfil.get('nome', '')}|{self.perfil.get('ap', '')}"

    def enviar(self, msg):
        c = self.canal
        if c is not None and c.readyState == "open":
            try:
                c.send(json.dumps(msg))
            except Exception as e:
                log.debug("canal: %s", e)

    # ------------------------------------------------------------ canal de dados
    def _ao_canal(self, canal):
        s = self.s
        if canal.label != "controle":       # (a 1.13.5 do celular abria um canal "arquivos" próprio)
            return
        self.canal = canal

        @canal.on("message")
        def _msg(m):
            try:
                d = json.loads(m)
            except Exception:
                return
            t = d.get("t")
            if t == "ola":
                p = d.get("perfil") if isinstance(d.get("perfil"), dict) else d
                from . import perfil as P
                self.perfil.update({k: str(p.get(k, self.perfil.get(k, "")))[:60 if k == "nome" else 40]
                                    for k in ("nome", "so", "ap") if p.get(k)})
                self.foto = P.ler_foto(p)
                rec = d.get("rec")
                if isinstance(rec, list):
                    self.recursos = {str(x) for x in rec[:10]}
                self.ola.set()
                self._garantir_arquivos()
                if getattr(self, "_avisado", False):
                    # aparelho já autorizado: o painel do canto abriu antes de o nome e a foto chegarem
                    s.evento("sessoes", lista=s.lista_sessoes())
                return
            if not self.aceita or not self.entrada:
                return                       # nada de mouse/teclado antes do aceite
            if t == "ping":                  # o celular voltou do segundo plano: a conexão ainda vale?
                self.enviar({"t": "pong", "n": d.get("n")})
                return
            if t == "chave":                 # conectou e a imagem não apareceu
                if self.track:
                    self.track.pedir_chave()
                return
            if t == "som":
                if self.som:
                    self.som.ligado = bool(d.get("v"))
                return
            if t in ("chat", "arq", "arq_resp"):   # conversa: vale também só vendo a tela
                s.conversa_recebida(self, d)
                return
            if not self.controle:
                return
            if t == "clip":
                texto = d.get("s")
                if isinstance(texto, str) and s.area:
                    s.area_definir(texto)
                return
            if self.pausado and t != "botao":
                return
            if self.pausado and t == "botao" and d.get("acao") != "sobe":
                return                       # só deixa soltar um botão que já estava apertado
            try:
                self.entrada.tratar(d)
            except Exception as e:
                log.debug("mensagem ruim: %s", e)

        # quem espera o aceite vê o nome e a foto do dono deste computador
        try:
            from .perfil import meu_perfil
            canal.send(json.dumps({"t": "dono", **meu_perfil(s.cfg.get("dono") or None),
                                   "pc": s.cfg["nome"]}))
        except Exception as e:
            log.debug("perfil do dono: %s", e)
        if self.aceita:
            self._comecar_canal()

    def _comecar_canal(self):
        """Depois do aceite: tamanho da tela, ficha de reconexão e (se pedido) chave do aparelho."""
        cap = self.captura
        if cap is None or self.canal is None:
            return
        self.enviar({"t": "tela", "w": cap.largura, "h": cap.altura, "nome": self.s.cfg["nome"],
                     "controle": self.controle, "rec": ["clip", "chat", "ping"] + (["som"] if self.som else [])})
        self._garantir_arquivos()
        # ficha de reconexão: só trafega aqui dentro (DTLS). Se a conexão cair (celular
        # minimizado, troca de rede), o cliente volta sem precisar de aceite/senha.
        fid, chave = os.urandom(8).hex(), os.urandom(32)
        self.s.fichas[fid] = {"chave": chave, "nome": self.nome, "expira": None}
        self.ficha = fid
        self.enviar({"t": "ficha", "id": fid, "k": chave.hex()})
        if self.chave_aparelho:
            self.enviar({"t": "aparelho", "id": self.chave_aparelho[0], "k": self.chave_aparelho[1]})
        if self.pausado:
            self.enviar({"t": "pausado", "v": True})

    def _pausa(self, pausado):              # chamado pelo vigia de mouse local (no loop)
        if self.pausado == pausado or self.encerrada:
            return
        self.pausado = pausado
        self.enviar({"t": "pausado", "v": pausado})
        self.s.evento("sessoes", lista=self.s.lista_sessoes(), pausa=pausado, nome=self.nome)

    # ------------------------------------------------------------ principal
    async def rodar(self):
        s = self.s
        self.pc = pc = RTCPeerConnection(RTCConfiguration(iceServers=[RTCIceServer(STUN)]))
        track = TrackTela()
        self.track = track
        await pc.setRemoteDescription(RTCSessionDescription(consertar_oferta(self.sdp_oferta), "offer"))
        _espacar(pc.addTrack(track), track.ritmo)
        if "m=audio" in self.sdp_oferta and await asyncio.get_running_loop().run_in_executor(None, s.som_disponivel):
            from .som import TrackSom
            self.som = TrackSom()
            pc.addTrack(self.som)
        await pc.setLocalDescription(await pc.createAnswer())
        sdp = separar_som(pc.localDescription.sdp)
        pc.on("datachannel", self._ao_canal)

        @pc.on("connectionstatechange")
        async def _estado():
            st = pc.connectionState
            log.info("conexão: %s", st)
            if st == "connected":
                self.conectado = True
                if "local" not in _par_escolhido(pc):
                    track.ritmo.comecar_devagar()
                    track.ajustar_banda()
                if track.h264 and len(track.aus) > 3:      # fila velha: recomeça da imagem de agora
                    track.recomecar()
                if self.aceita:
                    self._avisar_conectado()
            elif st in ("failed", "closed"):
                if self.aprovacao is not None and not self.aprovacao.done():
                    self.aprovacao.cancel()      # quem pediu desistiu: fecha o pedido no PC
                self.fim.set()

        respondido = False

        async def responder_sdp(**extra):
            nonlocal sdp
            sdp = await asyncio.get_running_loop().run_in_executor(None, nat.acrescentar_upnp, sdp, s.upnp)
            await self.responder(s.chaves.selar(self._cab("resposta", **extra), sdp))

        opcoes = {"controle": True, "sempre": False}
        s.preaquecer_captura()               # em paralelo com a conexão e o aceite
        if self.autorizado:
            s.evento("reconectado" if getattr(self, "reconexao", False) else
                     ("aparelho_confiavel" if getattr(self, "confiavel", False) else "autonomo"), nome=self.nome)
            # já autorizado: a resposta sai agora e a conexão abre enquanto a captura liga (antes a
            # resposta esperava captura, mouse virtual e som: mais de 2 s)
            await responder_sdp()
            respondido = True
        else:
            if self.v2:
                # resposta já: a conexão abre enquanto a pessoa decide; nada da tela passa antes do aceite
                await responder_sdp(aguardar=1, **({"senha": 1} if s.cfg.get("autonomo")
                                                    and s.cfg.get("senha_chave") else {}))
                respondido = True
                try:                         # nome e foto chegam pelo canal; sem eles, usa o cabeçalho
                    await asyncio.wait_for(self.ola.wait(), 6)
                except asyncio.TimeoutError:
                    pass
                if self.fim.is_set():
                    await self.encerrar()
                    return
            elif s.cfg.get("autonomo") and s.cfg.get("senha_chave"):
                # avisa quem conecta que dá para entrar com a senha (sem esperar alguém no PC).
                # Só se o pedido continuar esperando: o aviso e a resposta vão para o mesmo item da
                # DHT, e um aviso gravado depois apagaria a resposta.
                async def avisar_senha():
                    await asyncio.sleep(0.8)
                    if self.aprovacao is not None and not self.aprovacao.done():
                        await self.responder(s.chaves.selar(self._cab("senha"), ""))
                asyncio.ensure_future(avisar_senha())
            s.evento("pedido", **self.info())
            self.aprovacao = asyncio.ensure_future(s.aprovar(self))
            try:
                r = await self.aprovacao
            except asyncio.CancelledError:
                # outro pedido com a senha certa chegou, ou quem pediu desistiu
                s.evento("pedido_cancelado", sid=self.cab.get("sid", ""))
                await self.encerrar()
                return
            finally:
                self.aprovacao = None
            if isinstance(r, dict):
                opcoes.update(r)
                aceito = bool(r.get("aceito"))
            else:
                aceito = bool(r)
            if not aceito:
                if respondido:
                    self.enviar({"t": "recusa", "motivo": "A conexão foi recusada no computador remoto."})
                    await asyncio.sleep(0.3)
                else:
                    await self.responder(s.chaves.selar(self._cab("recusa"), ""))
                s.evento("recusado", nome=self.nome)
                await self.encerrar()
                return
            self.controle = bool(opcoes.get("controle", True))
            if opcoes.get("sempre") and self.v2:
                aid, chave = os.urandom(8).hex(), os.urandom(32).hex()
                s.lembrar_aparelho(aid, chave, self.perfil)
                self.chave_aparelho = (aid, chave)

        # captura compartilhada da tela
        try:
            captura = await s.obter_captura()
        except Exception as e:
            log.error("captura falhou: %s", e)
            motivo = "não foi possível compartilhar a tela do computador. Tente novamente em instantes."
            if respondido:
                for _ in range(50):          # a conexão pode ainda estar abrindo
                    if (self.canal is not None and self.canal.readyState == "open") or self.fim.is_set():
                        break
                    await asyncio.sleep(0.1)
                self.enviar({"t": "recusa", "motivo": motivo})
                await asyncio.sleep(0.3)
            else:
                await self.responder(s.chaves.selar(self._cab("recusa", motivo=motivo), ""))
            s.evento("erro", texto="Não foi possível compartilhar a tela para um acesso remoto. Tente novamente.")
            await self.encerrar()
            return
        self.captura = captura

        log.info("codec de vídeo: %s", codec_video(sdp) or "?")
        self.codec = codec_video(sdp)
        if s.ultimo_quadro:
            track.quadro(*s.ultimo_quadro)

        if os.environ.get("SIMBA_REMOTO_TELA_TESTE"):
            self.entrada = _EntradaTeste()       # testes: não mexe no mouse/teclado de verdade
        else:
            if sys.platform == "win32":
                from .entrada_windows import Entrada
            else:
                from .entrada import Entrada
            self.entrada = await asyncio.get_running_loop().run_in_executor(
                None, Entrada, captura.posicao, captura.tamanho)
        loop = asyncio.get_running_loop()
        if hasattr(self.entrada, "vigiar_local"):
            self.entrada.vigiar_local(lambda p: loop.call_soon_threadsafe(self._pausa, p))
        if self.fim.is_set():                # caiu enquanto a captura abria
            await self.encerrar()
            return
        self.aceita = True
        self.inicio = time.time()
        # depois de "aceita": o quadro completo pedido aqui é entregue (antes era pedido cedo demais,
        # jogado fora, e a imagem só aparecia no próximo, até 2 s depois)
        self.ligar_video(captura)
        s.atualizar_bruto()
        if self.som:
            self.som.ligado = True
            s.som_ouvir(self.som)
        s.atualizar_area()
        if self.canal is not None:
            self._comecar_canal()

        if not respondido:
            await responder_sdp()
            s.evento("conectando", nome=self.nome)
        elif self.conectado:
            self._avisar_conectado()
        try:
            await asyncio.wait_for(self._esperar_conectar(), 45)
        except asyncio.TimeoutError:
            s.evento("erro", texto=f"{self.nome} não conseguiu alcançar este PC (tempo esgotado).")
            self.fim.set()
        await self.fim.wait()
        await self.encerrar()

    def ligar_video(self, captura):
        """Liga (ou religa, se a captura foi reaberta) a trilha de vídeo à captura."""
        trocou = self.captura is not captura
        self.captura = captura
        if getattr(captura, "va", None) and self.codec == "h264":
            self.track.usar_h264(captura)
            log.info("vídeo H.264 codificado pela GPU (%s)", captura.va)
        self.track.liberada.set()
        if trocou:
            self.enviar({"t": "tela", "w": captura.largura, "h": captura.altura, "nome": self.s.cfg["nome"],
                         "controle": self.controle,
                         "rec": ["clip", "chat", "ping"] + (["som"] if self.som else [])})

    def _garantir_arquivos(self):
        """O canal de arquivos é aberto pelo PC (os dois sentidos usam ele)."""
        if self.arq is not None or not self.aceita or self.encerrada or "chat" not in self.recursos or not self.pc:
            return
        from .arquivos import CanalArquivos
        canal = self.pc.createDataChannel("arquivos", ordered=True)
        self.arq = CanalArquivos(canal, lambda id, **c: self.s.conversa_atualizar(self, id, **c))
        if os.environ.get("SIMBA_REMOTO_TESTE_OFERTA"):            # testes: oferece um arquivo
            canal.on("open", lambda: self.s.oferecer_arquivo(self.chave_conversa,
                                                             os.environ["SIMBA_REMOTO_TESTE_OFERTA"]))

    def _avisar_conectado(self):
        if getattr(self, "_avisado", False):
            return
        self._avisado = True
        s = self.s
        par = _par_escolhido(self.pc)
        conectados = len([x for x in s.sessoes.values() if x.conectado and x.aceita])
        s.evento("conectado", nome=self.nome, caminho=par, total=conectados, controle=self.controle)
        s.evento("sessoes", lista=s.lista_sessoes())

    async def _esperar_conectar(self):
        while self.pc.connectionState not in ("connected", "failed", "closed"):
            await asyncio.sleep(0.2)

    def _cab(self, t, **extra):
        return {"v": 1, "t": t, "sid": self.cab.get("sid", ""), "ts": int(time.time()),
                "nome": self.s.cfg["nome"], **extra}

    async def encerrar(self, motivo=None):
        if self.encerrada:
            return
        self.encerrada = True
        if motivo:
            self.enviar({"t": "fim", "motivo": motivo})
            await asyncio.sleep(0.2)
        self.s.remover_sessao(self)
        if self.track:
            self.track.largar_ramal()
        if self.som:
            self.s.som_largar(self.som)
        if self.ficha and self.ficha in self.s.fichas:
            self.s.fichas[self.ficha]["expira"] = time.time() + 600
        if self.entrada:
            try:
                self.entrada.fechar()
            except Exception as e:
                log.debug("erro ao fechar entrada: %s", e)
        if self.pc:
            try:
                await self.pc.close()
            except Exception:
                pass
        self.fim.set()


def _par_escolhido(pc):
    try:
        sctp = pc.sctp
        ice = (sctp.transport.transport if sctp else pc.getTransceivers()[0].receiver.transport.transport)
        par = ice._connection._nominated.get(1)
        if par:
            tipo = par.remote_candidate.type
            ip = par.remote_candidate.host
            if tipo == "host":
                return "direto (IPv6)" if ":" in ip else "direto (rede local)"
            if par.local_candidate.foundation.startswith("upnp") or tipo in ("srflx", "prflx"):
                return "direto pela internet (P2P, NAT atravessado)"
            return "retransmitido"
    except Exception:
        pass
    return "direto (P2P)"


class Preparo:
    """Caminho até outro PC já aquecido: canal DHT com nós/tokens localizados e endereços diretos."""

    def __init__(self, servidor, codigo):
        self.codigo = codigo
        self.criado = time.time()
        self.chaves = Chaves(codigo)
        self.canal = CanalDHT(servidor.dht, self.chaves, "cliente")
        self.enderecos = []
        self.pronto = asyncio.ensure_future(self._rodar(servidor))

    async def _rodar(self, s):
        async def ends():
            try:
                _, v, _ = await s.dht.obter(self.chaves.publica, SAL_ENDERECOS)
                if v:
                    cab, _ = self.chaves.abrir(v)
                    if cab.get("t") == "end" and time.time() - cab.get("ts", 0) < 3 * 3600:
                        self.enderecos = [tuple(a[:2]) for a in cab.get("a", [])][:8]
                        nos = [tuple(n[:2]) for n in cab.get("n", [])][:12]
                        if nos:
                            k = await self.canal.tokens_de(self.canal.meus[0], nos)
                            log.debug("tokens nos nós sondados por %s: %d", self.codigo, k)
            except Exception as e:
                log.debug("endereços de %s: %s", self.codigo, e)
        await asyncio.gather(self.canal.aquecer(escrita=True), ends(), return_exceptions=True)
        log.info("preparado %s: endereços %s", self.codigo, self.enderecos)


class Servidor:
    """Roda num loop asyncio. `aprovar(info)` -> dict {aceito, controle, sempre} ou bool (async) e
    `evento(tipo, dados)` vêm da interface. `info` = Sessao.info() (nome, so, ap, foto em bytes)."""

    def __init__(self, aprovar=None, evento=None):
        self.cfg = carregar_config()
        self.chaves = Chaves(self.cfg["codigo"])
        self._aprovar = aprovar
        self._evento = evento
        self.upnp = nat.UPnP()
        self.dht = DHT()
        self.sessoes = {}                   # sid -> Sessao
        self.captura = None
        self.captura_iniciando = None
        self.ultimo_quadro = None
        self.vistos = set()
        self.tarefas = []
        self.estado_rede = {}
        self.inicio = time.time()
        try:                                # aberto pelo simba-remoto-vigia: vale desde quando ele começou
            self.inicio = min(self.inicio, float(os.environ.get("SIMBA_REMOTO_INICIO") or self.inicio))
        except ValueError:
            pass
        self.falhas = []
        self.fichas = {}                    # id -> {chave, nome, expira}
        self.vizinhos = {}                  # código -> {nome, so, ip, visto}: PCs nesta rede
        self.preparados = {}                # código -> Preparo (caminho até outro PC já aquecido)
        self.lan = None
        self.area = None                    # área de transferência compartilhada (enquanto há quem use)
        self.captura_som = None
        self._som_ok = None
        self.conversas = {}                 # chave do aparelho -> mensagens (texto e arquivos)

    def evento(self, tipo, **dados):
        # a conversa não vai para o log (texto das pessoas; e o progresso dos arquivos é frequente)
        (log.debug if tipo == "conversa" else log.info)("%s %s", tipo, _sem_fotos(dados))
        if self._evento:
            self._evento(tipo, dados)

    async def aprovar(self, sessao):
        if self._aprovar is None:
            return False
        r = self._aprovar(sessao.info())
        if asyncio.iscoroutine(r) or isinstance(r, asyncio.Future):
            r = await r
        return r

    def lista_sessoes(self):
        return [x.info() for x in self.sessoes.values() if x.aceita and not x.encerrada]

    # ------------------------------------------------ aparelhos confiáveis ("sempre aceitar")
    def lembrar_aparelho(self, aid, chave, perfil):
        cfg = carregar_config()
        aps = dict(cfg.get("aparelhos") or {})
        aps[aid] = {"chave": chave, "nome": perfil.get("nome", ""), "so": perfil.get("so", ""),
                    "ap": perfil.get("ap", ""), "desde": int(time.time())}
        cfg["aparelhos"] = aps
        salvar_config(cfg)
        self.cfg = cfg
        self.evento("aparelhos", total=len(aps))

    def esquecer_aparelhos(self):
        cfg = carregar_config()
        cfg["aparelhos"] = {}
        salvar_config(cfg)
        self.cfg = cfg
        self.evento("aparelhos", total=0)

    async def iniciar(self):
        loop = asyncio.get_running_loop()
        loop.run_in_executor(None, self._aquecer)
        # rede local primeiro: é instantânea (a DHT leva alguns segundos para entrar)
        self.lan = CanalLAN(self.chaves, host=True, ao_anuncio=self._anuncio_recebido,
                            ao_consulta=self._consulta_recebida)
        try:
            await self.lan.iniciar()
            self.tarefas.append(asyncio.ensure_future(self._laco_lan()))
            self.tarefas.append(asyncio.ensure_future(self._laco_anuncio()))
        except OSError as e:
            log.warning("LAN indisponível: %s", e)
            self.lan = None
        await self.dht.iniciar()
        self.canal = CanalDHT(self.dht, self.chaves, "host")
        self.tarefas.append(asyncio.ensure_future(self._laco_dht()))
        self.tarefas.append(asyncio.ensure_future(self._diagnostico(loop)))
        self.tarefas.append(asyncio.ensure_future(self._ofertas_da_vigia()))
        self.tarefas.append(asyncio.ensure_future(self._laco_saude()))

    def _aquecer(self):
        """Numa thread, ao abrir: o que demora na primeira conexão (GStreamer, som, mouse virtual)."""
        try:
            self.som_disponivel()
            if sys.platform != "win32" and not os.environ.get("SIMBA_REMOTO_TELA_TESTE"):
                from .captura import codificador_va
                from .entrada import mouse_virtual, teclado_virtual
                codificador_va()
                mouse_virtual()
                teclado_virtual()
        except Exception as e:
            log.debug("aquecer: %s", e)

    async def _laco_saude(self):
        """Com alguém conectado, confere se a tela continua chegando; parou, reabre a captura."""
        while True:
            await asyncio.sleep(1.5)
            cap = self.captura
            usando = [x for x in self.sessoes.values() if x.aceita and not x.encerrada]
            if not usando or cap is None or self.captura_iniciando or getattr(cap, "viva", lambda: True)():
                continue
            log.warning("a imagem da tela parou de chegar: reabrindo a captura")
            try:
                nova = await self.obter_captura()
            except Exception as e:
                log.warning("não consegui reabrir a captura: %s", e)
                await asyncio.sleep(4)
                continue
            for x in usando:
                if not x.encerrada:
                    x.ligar_video(nova)
            self.atualizar_bruto()

    async def _diagnostico(self, loop):
        upnp = await loop.run_in_executor(None, self.upnp.descobrir)
        v6 = await loop.run_in_executor(None, nat.ipv6_global)
        for _ in range(30):
            if self.dht.ip_externo:
                break
            await asyncio.sleep(0.5)
        self.estado_rede = {
            "upnp": bool(upnp and self.upnp.disponivel),
            "ipv6": v6,
            "ip_externo": (self.dht.ip_externo or ("",))[0],
            "dht": len(self.dht.bons),
        }
        self.evento("rede", **self.estado_rede)

    async def parar(self):
        for t in self.tarefas:
            t.cancel()
        for s in list(self.sessoes.values()):
            await s.encerrar()
        self.sessoes.clear()
        if self.area:
            self.area.parar()
            self.area = None
        if self.captura:
            try:
                self.captura.parar()
            except Exception:
                pass
            self.captura = None
        self.ultimo_quadro = None
        self.dht.fechar()
        if getattr(self, "lan", None):
            self.lan.fechar()

    def atualizar_bruto(self):
        """Com a GPU codificando, os quadros I420 só são gerados se alguma sessão usa VP8."""
        if self.captura and hasattr(self.captura, "bruto"):
            self.captura.bruto(any(s.track and not s.track.h264 and s.aceita and not s.encerrada
                                   for s in self.sessoes.values()))

    def _ao_quadro_captura(self, dados, w, h):
        self.ultimo_quadro = (dados, w, h)
        for s in list(self.sessoes.values()):
            if s.track and s.aceita and not s.encerrada:
                s.track.quadro(dados, w, h)

    # ------------------------------------------------ área de transferência, som e arquivos
    def atualizar_area(self):
        """Vigia a área de transferência só enquanto alguém com controle (e cliente que entende) está conectado."""
        quer = any(x.aceita and x.controle and not x.encerrada and "clip" in x.recursos
                   for x in self.sessoes.values())
        if quer and self.area is None:
            from .area_transferencia import AreaTransferencia
            loop = asyncio.get_running_loop()
            self.area = AreaTransferencia(lambda t: loop.call_soon_threadsafe(self._copiado_aqui, t))
            self.area.iniciar()
        elif not quer and self.area is not None:
            self.area.parar()
            self.area = None

    def _copiado_aqui(self, texto):
        for x in list(self.sessoes.values()):
            if x.aceita and x.controle and not x.encerrada and "clip" in x.recursos:
                x.enviar({"t": "clip", "s": texto})

    def area_definir(self, texto):
        area = self.area
        if area is not None and texto != area.ultimo:
            asyncio.get_running_loop().run_in_executor(None, area.definir, texto)

    def som_disponivel(self):
        if self._som_ok is None:
            if sys.platform == "win32" or os.environ.get("SIMBA_REMOTO_SEM_SOM"):
                self._som_ok = False
            else:
                from .som import disponivel
                self._som_ok = disponivel()
        return self._som_ok

    def som_ouvir(self, track):
        try:
            if self.captura_som is None:
                from .som import CapturaSom
                self.captura_som = CapturaSom()
                self.captura_som.iniciar()
            with self.captura_som.trava:
                self.captura_som.ouvintes.add(track)
        except Exception as e:
            log.warning("som do PC indisponível: %s", e)
            self.captura_som = None

    def som_largar(self, track):
        c = self.captura_som
        if c is None:
            return
        with c.trava:
            c.ouvintes.discard(track)
            vazio = not c.ouvintes
        if vazio:
            c.parar()
            self.captura_som = None

    # ------------------------------------------------ conversa (texto e arquivos)
    def _sessao_da_conversa(self, chave):
        for x in self.sessoes.values():
            if x.chave_conversa == chave and x.aceita and not x.encerrada and "chat" in x.recursos:
                return x
        return None

    def _msg_conversa(self, sessao, msg):
        lista = self.conversas.setdefault(sessao.chave_conversa, [])
        for m in lista:
            if m["id"] == msg["id"]:
                m.update(msg)
                msg = m
                break
        else:
            lista.append(msg)
            del lista[:-200]
        self.evento("conversa", chave=sessao.chave_conversa, nome=sessao.nome, foto=sessao.foto,
                    so=sessao.perfil.get("so", ""), msg=dict(msg))

    def conversa_atualizar(self, sessao, id, **campos):
        for m in self.conversas.get(sessao.chave_conversa, []):
            if m["id"] == id:
                m.update(campos)
                self.evento("conversa", chave=sessao.chave_conversa, nome=sessao.nome, foto=sessao.foto,
                            so=sessao.perfil.get("so", ""), msg=dict(m))
                return

    def conversa_recebida(self, sessao, d):
        t = d.get("t")
        id = str(d.get("id") or os.urandom(6).hex())[:32]
        if t == "chat":
            texto = str(d.get("s") or "")[:5000]
            if texto.strip():
                self._msg_conversa(sessao, {"id": id, "de": "outro", "tipo": "texto", "texto": texto,
                                            "hora": time.time()})
        elif t == "arq":
            from .arquivos import nome_seguro
            self._msg_conversa(sessao, {"id": id, "de": "outro", "tipo": "arquivo", "hora": time.time(),
                                        "nome": nome_seguro(d.get("nome", "arquivo")),
                                        "tam": max(0, int(d.get("tam") or 0)), "estado": "oferta", "feito": 0})
            if os.environ.get("SIMBA_REMOTO_TESTE_ACEITAR"):      # testes: aceita sem perguntar
                from .arquivos import nome_seguro
                self.responder_arquivo(sessao.chave_conversa, id, Path(os.environ["SIMBA_REMOTO_TESTE_ACEITAR"])
                                       / nome_seguro(d.get("nome", "arquivo")))
        elif t == "arq_resp":
            caminho = sessao.saindo.pop(id, None)
            if caminho is None:
                return
            if d.get("ok") and sessao.arq is not None:
                asyncio.ensure_future(sessao.arq.enviar(id, caminho))
            else:
                self.conversa_atualizar(sessao, id, estado="recusado")

    def enviar_texto(self, chave, texto):
        x = self._sessao_da_conversa(chave)
        texto = (texto or "").strip()[:5000]
        if x is None or not texto:
            return
        id = os.urandom(6).hex()
        x.enviar({"t": "chat", "id": id, "s": texto})
        self._msg_conversa(x, {"id": id, "de": "eu", "tipo": "texto", "texto": texto, "hora": time.time()})

    def oferecer_arquivo(self, chave, caminho):
        x = self._sessao_da_conversa(chave)
        try:
            tam = Path(caminho).stat().st_size
        except OSError:
            return
        if x is None:
            return
        id = os.urandom(6).hex()
        x.saindo[id] = caminho
        x.enviar({"t": "arq", "id": id, "nome": Path(caminho).name, "tam": tam})
        self._msg_conversa(x, {"id": id, "de": "eu", "tipo": "arquivo", "nome": Path(caminho).name, "tam": tam,
                               "caminho": str(caminho), "estado": "aguardando", "feito": 0, "hora": time.time()})

    def responder_arquivo(self, chave, id, destino):
        """destino: onde salvar (aceita) ou None (recusa)."""
        x = self._sessao_da_conversa(chave)
        msg = next((m for m in self.conversas.get(chave, []) if m["id"] == id), None)
        if msg is None or msg.get("estado") != "oferta":
            return
        if x is None or x.arq is None:
            msg.update(estado="erro", motivo="A pessoa desconectou.")
            self.evento("conversa", chave=chave, msg=dict(msg))
            return
        if destino:
            x.arq.aceitar(id, destino, msg.get("tam", 0))
            x.enviar({"t": "arq_resp", "id": id, "ok": True})
            self.conversa_atualizar(x, id, estado="aceito", caminho=str(destino))
        else:
            x.enviar({"t": "arq_resp", "id": id, "ok": False})
            self.conversa_atualizar(x, id, estado="recusado")

    def cancelar_arquivo(self, chave, id):
        x = self._sessao_da_conversa(chave)
        if x is None:
            return
        x.saindo.pop(id, None)
        if x.arq is not None:
            x.arq.cancelar(id)
        x.enviar({"t": "arq_resp", "id": id, "ok": False})
        self.conversa_atualizar(x, id, estado="cancelado")

    def _conversa_encerrada(self, sessao):
        """Quem caiu no meio: transferências e ofertas abertas viram erro."""
        for m in self.conversas.get(sessao.chave_conversa, []):
            if m.get("tipo") == "arquivo" and m.get("estado") in ("oferta", "aguardando", "aceito",
                                                                  "recebendo", "enviando"):
                m["estado"] = "erro"
                m["motivo"] = "A conexão foi encerrada."
                self.evento("conversa", chave=sessao.chave_conversa, nome=sessao.nome, foto=sessao.foto,
                            so=sessao.perfil.get("so", ""), msg=dict(m), fim=True)

    # A captura fica aberta um tempo depois que a última pessoa sai: o celular cai ao ser minimizado
    # e volta em segundos; reabrir pelo portal deixava a tela preta nesse meio-tempo.
    FOLGA_CAPTURA = 45

    def preaquecer_captura(self):
        """Começa a captura em paralelo com a conexão (o portal leva ~1–2 s); nada é enviado antes do aceite."""
        async def _ir():
            try:
                await self.obter_captura()
            except Exception as e:
                log.debug("pré-captura: %s", e)
        asyncio.ensure_future(_ir())

    def _parar_captura_depois(self):
        t = getattr(self, "_tarefa_parar", None)
        if t and not t.done():
            t.cancel()

        async def _esperar():
            await asyncio.sleep(self.FOLGA_CAPTURA)
            if not any(x.aceita or x.aprovacao is not None for x in self.sessoes.values()) and self.captura:
                log.info("captura encerrada (ninguém voltou em %d s)", self.FOLGA_CAPTURA)
                try:
                    self.captura.parar()
                except Exception as e:
                    log.warning("erro ao parar captura: %s", e)
                self.captura = None
                self.ultimo_quadro = None
        self._tarefa_parar = asyncio.ensure_future(_esperar())

    async def obter_captura(self):
        t = getattr(self, "_tarefa_parar", None)
        if t and not t.done():
            t.cancel()                      # alguém voltou: continua com a mesma captura
        if self.captura_iniciando:
            await self.captura_iniciando
        loop = asyncio.get_running_loop()
        if self.captura and self.captura.largura > 0:
            if getattr(self.captura, "viva", lambda: True)():
                return self.captura
            log.info("captura parada: abrindo outra")
            velha, self.captura, self.ultimo_quadro = self.captura, None, None
            try:
                velha.parar()
            except Exception as e:
                log.debug("parar captura: %s", e)
        fut = loop.create_future()
        self.captura_iniciando = fut
        try:
            if sys.platform == "win32":
                from .captura_windows import Captura
            else:
                from .captura import Captura
            cap = Captura(self._ao_quadro_captura)
            await loop.run_in_executor(None, cap.iniciar)
            self.captura = cap
            fut.set_result(cap)
            return cap
        except Exception as e:
            fut.set_exception(e)
            raise
        finally:
            self.captura_iniciando = None

    def remover_sessao(self, sessao):
        sid = sessao.cab.get("sid")
        if sid in self.sessoes:
            del self.sessoes[sid]
        elif sessao in self.sessoes.values():
            for k, v in list(self.sessoes.items()):
                if v is sessao:
                    del self.sessoes[k]
                    break
        self.evento("sessoes", lista=self.lista_sessoes())
        self.atualizar_area()
        if sessao.aceita and not any(x.chave_conversa == sessao.chave_conversa and x is not sessao
                                     for x in self.sessoes.values()):
            self._conversa_encerrada(sessao)
        if not any(x.aceita for x in self.sessoes.values()):
            if self.captura:
                self._parar_captura_depois()
            threading.Thread(target=self.upnp.liberar, daemon=True).start()
            if sessao.aceita:
                self.evento("desconectado", nome=sessao.nome)
        else:
            self.atualizar_bruto()
            conectados = [s for s in self.sessoes.values() if s.conectado]
            nomes = [s.nome for s in conectados]
            self.evento("sessao_encerrada", nome=sessao.nome,
                        restantes=len(conectados), nomes=nomes)

    # ------------------------------------------------ presença na rede local
    def _meu_anuncio(self):
        return {"c": self.cfg["codigo"], "n": self.cfg["nome"][:40],
                "s": "windows" if sys.platform == "win32" else "linux"}

    def _anuncio_recebido(self, d, addr):
        cod = str(d.get("c", ""))
        if len(cod) != 9 or not cod.isdigit() or cod == self.cfg["codigo"]:
            return
        novo = cod not in self.vizinhos
        self.vizinhos[cod] = {"nome": str(d.get("n", ""))[:40] or cod, "so": str(d.get("s", ""))[:10],
                              "ip": addr[0], "visto": time.time()}
        if novo:
            self.evento("vizinhos", lista=self.lista_vizinhos())

    def _consulta_recebida(self, addr):
        if self.lan:
            self.lan.anunciar(self._meu_anuncio(), addr)

    def lista_vizinhos(self):
        agora = time.time()
        return sorted(({"codigo": c, **v} for c, v in self.vizinhos.items() if agora - v["visto"] < 75),
                      key=lambda v: v["nome"].lower())

    async def _laco_anuncio(self):
        """Anuncia este PC e pergunta quem mais está na rede (ao abrir) e depois a cada 20 s."""
        self.lan.consultar()
        n = 0
        while True:
            self.lan.anunciar(self._meu_anuncio())
            await asyncio.sleep(0.5 if n < 2 else 20)
            n += 1
            antes = len(self.vizinhos)
            agora = time.time()
            self.vizinhos = {c: v for c, v in self.vizinhos.items() if agora - v["visto"] < 75}
            if len(self.vizinhos) != antes:
                self.evento("vizinhos", lista=self.lista_vizinhos())

    # ------------------------------------------------ endereços diretos na DHT (campainha)
    async def _laco_enderecos(self):
        ultimo = None
        while True:
            try:
                v4, v6 = await asyncio.get_running_loop().run_in_executor(None, enderecos_locais)
                lista = [[ip, PORTA_LAN] for ip in v6 + v4]
                # nós da DHT que este PC sonda: quem conecta grava o pedido neles também, e o pedido
                # é achado na próxima sondagem (~1 s) em vez de depender de os dois verem os mesmos nós
                sal_c = self.canal.deles[0]
                nos = [list(n) for n in (self.canal.nos.get(sal_c) or []) if ":" not in n[0]][:12]
                anteriores = self.canal.fixos.get(sal_c, [])[:12]
                self.canal.fixos[sal_c] = [tuple(n) for n in nos] + [n for n in anteriores
                                                                      if list(n) not in nos]
                if lista or nos:
                    selado = self.chaves.selar({"v": 1, "t": "end", "ts": int(time.time()), "a": lista,
                                                "n": nos}, "")
                    alvos = await self.dht.preparar(self.chaves.publica, SAL_ENDERECOS)
                    n, _ = await self.dht.gravar(self.chaves.privada, SAL_ENDERECOS, selado,
                                                 int(time.time() * 1000), alvos)
                    log.info("endereços publicados na DHT (%d nós): %s", n, lista)
                    ultimo = lista
            except Exception as e:
                log.debug("publicar endereços: %s", e)
            await asyncio.sleep(240)           # itens na DHT duram ~2 h; renovar mantém o IP atual

    # ------------------------------------------------ preparar conexão de saída
    def preaquecer(self, codigo):
        """Chamado quando a pessoa termina de digitar um código (ou para os recentes): já acha os
        nós da DHT e os endereços diretos daquele PC, para o Conectar sair na hora."""
        cod = "".join(c for c in codigo if c.isdigit())
        if len(cod) != 9 or cod == self.cfg["codigo"]:
            return None
        p = self.preparados.get(cod)
        if p and time.time() - p.criado < 240:
            return p
        p = Preparo(self, cod)
        self.preparados[cod] = p
        return p

    async def _laco_lan(self):
        while True:
            selado, addr = await self.lan.receber()
            async def responder(dados, addr=addr):
                for _ in range(3):
                    self.lan.enviar(dados, addr)
                    await asyncio.sleep(0.05)
            await self._tratar(selado, responder, "lan")

    async def _laco_dht(self):
        await self.canal.aquecer()
        self.evento("pronto")
        # publica endereços e nós sondados depois do aquecimento (a lista de nós já existe)
        self.tarefas.append(asyncio.ensure_future(self._laco_enderecos()))
        ultimo_aquecer = time.monotonic()
        while True:
            try:
                # ofertas valem 40 s; 2 min de folga para relógios desacertados entre os PCs
                selado = await self.canal.receber(desde_ms=int((time.time() - 160) * 1000))
                if selado:
                    async def responder(dados):
                        ok = await self.canal.enviar(dados)
                        log.info("resposta gravada na DHT: %s", ok)
                    await self._tratar(selado, responder, "dht")
            except Exception as e:
                log.debug("sondagem DHT: %s", e)
            if time.monotonic() - ultimo_aquecer > 30:
                ultimo_aquecer = time.monotonic()
                asyncio.ensure_future(self.canal.aquecer())
            await asyncio.sleep(0.5)          # sondagem mais frequente = pedido achado mais cedo

    async def _ofertas_da_vigia(self):
        """Pedidos que o simba-remoto-vigia (Rust, residente leve) recebeu e que fizeram este
        processo abrir: $XDG_RUNTIME_DIR/simba-remoto/ofertas/*.json {origem, selado, addr}."""
        pasta = Path(os.environ.get("XDG_RUNTIME_DIR") or "/tmp") / "simba-remoto" / "ofertas"
        try:
            arquivos = sorted(pasta.glob("*.json"))
        except OSError:
            return
        for arq in arquivos:
            try:
                d = json.loads(arq.read_text())
                arq.unlink()
                selado = bytes.fromhex(d["selado"])
            except (OSError, ValueError, KeyError):
                continue
            if time.time() - float(d.get("recebido", 0)) > 40:
                continue
            origem = "lan" if d.get("origem") == "lan" else "dht"
            # nós e tokens de escrita da resposta que o vigia já tinha: responde sem buscar de novo
            idade = time.time() - float(d.get("tokens_ts") or 0)
            if d.get("tokens") and idade < 280 and not self.canal.tokens.get(self.canal.meus[0]):
                try:
                    alvos = [((ip, int(porta)), bytes.fromhex(tok)) for ip, porta, tok in d["tokens"]]
                    self.canal.tokens[self.canal.meus[0]] = (time.monotonic() - idade, alvos)
                except (TypeError, ValueError):
                    pass
            addr = tuple(d["addr"]) if origem == "lan" and d.get("addr") else None
            if addr and self.lan:
                async def responder(dados, addr=addr):
                    for _ in range(3):
                        self.lan.enviar(dados, addr)
                        await asyncio.sleep(0.05)
            else:
                origem = "dht"

                async def responder(dados):
                    ok = await self.canal.enviar(dados)
                    log.info("resposta gravada na DHT: %s", ok)
            log.info("pedido recebido pelo vigia (%s)", origem)
            await self._tratar(selado, responder, origem)

    async def _tratar(self, selado, responder, origem):
        try:
            cab, sdp = self.chaves.abrir(selado)
        except Exception:
            return
        sid = cab.get("sid")
        if cab.get("t") != "oferta" or not sid or sid in self.vistos:
            return
        # ofertas velhas ficam na DHT por até 2 h: só vale o que for recente
        ts = cab.get("ts", 0)
        if abs(time.time() - ts) > 40 or ts < self.inicio - 5:
            return
        self.vistos.add(sid)
        log.info("oferta %s via %s de %s", sid, origem, cab.get("nome"))

        def recusar(motivo):
            return responder(self.chaves.selar({"v": 1, "t": "recusa", "sid": sid, "ts": int(time.time()),
                                                "nome": self.cfg["nome"], "motivo": motivo}, ""))
        autorizado = False
        reconexao = False
        agora = time.time()
        self.fichas = {k: v for k, v in self.fichas.items() if v["expira"] is None or v["expira"] > agora}
        ficha = self.fichas.get(str(cab.get("ficha_id", "")))
        if ficha and cab.get("prova_ficha"):
            esperado = prova_senha(ficha["chave"], sid, sdp)
            if hmac.compare_digest(esperado, str(cab["prova_ficha"])):
                autorizado = reconexao = True
                del self.fichas[cab["ficha_id"]]        # uma ficha por reconexão; a sessão nova emite outra
                log.info("reconexão de %s com ficha", cab.get("nome"))
                for s in list(self.sessoes.values()):
                    if s.ficha == cab.get("ficha_id") or s.cab.get("sid") == sid:
                        if s.aprovacao:
                            s.aprovacao.cancel()
                        await s.encerrar()
        confiavel = False
        ap = (self.cfg.get("aparelhos") or {}).get(str(cab.get("aparelho_id", "")))
        if not autorizado and ap and cab.get("prova_aparelho"):
            esperado = prova_senha(bytes.fromhex(ap["chave"]), sid, sdp)
            if hmac.compare_digest(esperado, str(cab["prova_aparelho"])):
                autorizado = confiavel = True
                log.info("aparelho confiável: %s", ap.get("nome"))
        if not autorizado and cab.get("prova"):
            agora = time.time()
            self.falhas = [t for t in self.falhas if agora - t < 300]
            if len(self.falhas) >= 5:
                await recusar("muitas senhas erradas; tente em 5 minutos")
                return
            chave = self.cfg.get("senha_chave")
            if not (self.cfg.get("autonomo") and chave):
                await recusar("acesso com senha desativado neste PC")
                return
            esperado = prova_senha(bytes.fromhex(chave), sid, sdp)
            if not hmac.compare_digest(esperado, str(cab["prova"])):
                self.falhas.append(agora)
                self.evento("senha_errada", nome=cab.get("nome", "?"))
                await recusar("senha incorreta")
                return
            autorizado = True
            # pedido anterior com mesmo sid ainda esperando o clique no PC: cancela
            for s in list(self.sessoes.values()):
                if s.cab.get("sid") == sid and s.aprovacao:
                    s.aprovacao.cancel()
        if len(self.sessoes) >= 16:
            await recusar("muitas conexões ativas no momento")
            return
        tokens_cliente = None
        if origem == "dht" and cab.get("nh"):
            # o cliente disse quais nós sonda: pega tokens deles já (em paralelo com a sessão)
            import base64
            import struct
            try:
                b = base64.b64decode(cab["nh"])[:8 * 6]
                nos = [(socket.inet_ntoa(b[i:i + 4]), struct.unpack("!H", b[i + 4:i + 6])[0])
                       for i in range(0, len(b) - 5, 6)]
                tokens_cliente = asyncio.ensure_future(self.canal.tokens_de(self.canal.meus[0], nos))
            except Exception:
                tokens_cliente = None
        if tokens_cliente is not None:
            resp_original = responder

            async def responder(dados, _r=resp_original, _t=tokens_cliente):
                # grava já nos nós conhecidos; quando os tokens dos nós que o cliente sonda
                # chegarem, grava de novo lá (antes esperava até 1,5 s para gravar uma vez só)
                if _t.done():
                    await _r(dados)
                    return
                await _r(dados)
                try:
                    await asyncio.wait_for(asyncio.shield(_t), 2.0)
                    await _r(dados)
                except Exception:
                    pass
        responder = self._responder_tambem_direto(responder, cab, sdp, origem)
        sessao = Sessao(self, cab, sdp, responder, autorizado)
        sessao.reconexao = reconexao
        sessao.confiavel = confiavel
        self.sessoes[sid] = sessao
        asyncio.ensure_future(self._rodar_sessao(sessao))

    def _responder_tambem_direto(self, responder, cab, sdp, origem):
        """Além do caminho por onde a oferta chegou, manda a resposta por UDP direto para os IPs que o
        cliente pôs no SDP (IPv6 global, rede local), na porta que ele informou em "pl". O cliente já
        mandou pacotes dessa porta para cá, então o roteador dele deixa a resposta entrar: com IPv6
        isso evita esperar a DHT."""
        portas = cab.get("pl")
        if not self.lan or not isinstance(portas, list) or len(portas) != 2:
            return responder
        destinos = []
        for linha in sdp.splitlines():
            if not linha.startswith("a=candidate:"):
                continue
            p = linha.split()
            if len(p) < 8 or p[2].lower() != "udp" or p[7] not in ("host", "srflx"):
                continue
            ip = p[4]
            porta = portas[1] if ":" in ip else portas[0]
            if porta and isinstance(porta, int) and (ip, porta) not in destinos and not ip.endswith(".local"):
                destinos.append((ip, porta))
        destinos = destinos[:8]
        if not destinos:
            return responder

        async def ambos(dados):
            for _ in range(3):
                for d in destinos:
                    self.lan.enviar(dados, d)
                await asyncio.sleep(0.05)
            await responder(dados)
        return ambos

    async def _rodar_sessao(self, sessao):
        try:
            await sessao.rodar()
        except Exception as e:
            log.exception("sessão falhou")
            # guarda a oferta para diagnóstico e avisa o celular (senão ele fica esperando à toa)
            try:
                d = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "simba-remoto"
                d.mkdir(parents=True, exist_ok=True)
                (d / "ultima-oferta-com-erro.sdp").write_text(sessao.sdp_oferta)
                await sessao.responder(self.chaves.selar(sessao._cab("recusa", motivo="o computador não conseguiu iniciar a conexão. Tente novamente."), ""))
            except Exception:
                pass
            self.evento("erro", texto=f"Falha ao abrir a conexão: {e}")
            await sessao.encerrar()

    def recarregar_config(self):
        self.cfg = carregar_config()

    def desconectar(self, sid=None):
        """Encerra uma conexão (sid) ou todas; quem estava conectado vê o aviso."""
        for s in list(self.sessoes.values()):
            if sid is None or s.cab.get("sid") == sid:
                asyncio.ensure_future(s.encerrar("O dono do computador encerrou a conexão."))
