"""Captura da tela pelo portal ScreenCast (simba-portal) + PipeWire + GStreamer.

A primeira vez o compositor pergunta qual tela compartilhar; o portal devolve um
"restore token" que guardamos para as próximas conexões não perguntarem de novo.
"""
import logging
import os
import threading
import time
from pathlib import Path

import gi
gi.require_version("Gst", "1.0")
gi.require_version("GstVideo", "1.0")
from gi.repository import Gio, GLib, Gst, GstVideo  # noqa: E402
import numpy as np  # noqa: E402

log = logging.getLogger("simba-remoto.captura")
CONFIG = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config")) / "simba-remoto"
TOKEN = CONFIG / "token-tela"
LARGURA_MAX = 1280   # sem GPU (x264/VP8 pela CPU): 720p, texto legível e leve em Wi-Fi 2.4GHz
FPS = 60
MEDIA = 66            # o "bitrate" do codificador é a média; o teto é ele / MEDIA%
QUALIDADE = 22        # 0 (perfeito) a 51: texto nítido, sem gastar banda à toa
LARGURA_MAX_GPU = 1920   # com VA-API: resolução nativa até 1080p (celular deitado/zoom sem borrão)

Gst.init(None)


def codificador_va():
    """Nome do codificador H.264 da placa de vídeo (VA-API), ou None (sem placa/plugin, ou
    SIMBA_REMOTO_SEM_VA=1). Com ele a tela é convertida, reduzida e codificada na GPU: a CPU
    só empacota os bytes (antes: videoconvert + x264 por software, ~40% de um i5)."""
    if os.environ.get("SIMBA_REMOTO_SEM_VA"):
        return None
    for nome in ("vah264enc", "vah264lpenc"):
        if Gst.ElementFactory.find(nome) and Gst.ElementFactory.find("vapostproc"):
            return nome
    return None


def _modo_va(nome):
    """qvbr (qualidade constante com teto) se a placa tiver; senão vbr."""
    try:
        tipo = Gst.ElementFactory.make(nome).find_property("rate-control").enum_class
        if any(v.value_nick == "qvbr" for v in tipo.__enum_values__.values()):
            return "qvbr"
    except Exception as e:
        log.debug("modos do codificador: %s", e)
    return "vbr"


class Cancelado(Exception):
    pass


class PortalQuebrado(Exception):
    """O portal aceitou a tela mas não abriu o vídeo (ex.: PipeWire reiniciou e o simba-portal ficou com a
    conexão morta: "[pipewire] Failed to initialize stream: timed out")."""


def reiniciar_portal():
    import subprocess
    log.warning("reiniciando o simba-portal (portal sem PipeWire)")
    subprocess.run(["systemctl", "--user", "restart", "simba-portal.service"],
                   timeout=20, check=False)
    time.sleep(1.5)


# Memória da placa na disposição que o vapostproc lê (o simba-portal a oferece nas placas Intel).
NA_PLACA = "video/x-raw(memory:DMABuf),format=DMA_DRM,drm-format=(string)AR24:0x0100000000000002"


_direto_falhou = False


def direto_da_placa():
    """O vapostproc desta placa lê a imagem da tela sem ela passar pela CPU? (SIMBA_REMOTO_SEM_DIRETO=1 desliga)"""
    if _direto_falhou or os.environ.get("SIMBA_REMOTO_SEM_DIRETO"):
        return False
    try:
        entrada = Gst.ElementFactory.find("vapostproc").get_static_pad_templates()[0].get_caps()
        return entrada.can_intersect(Gst.Caps.from_string(NA_PLACA))
    except Exception as e:
        log.debug("caminho direto da placa: %s", e)
        return False


class Ramal:
    """Um codificador da GPU só para uma pessoa. Antes todos dividiam um: a conexão mais fraca baixava a
    qualidade da outra, e cada perda de um mandava um quadro completo (e pesado) para os dois."""

    def __init__(self, captura, ao_h264, bps):
        """ao_h264(bytes_annexb, chave) é chamado na thread do GStreamer."""
        self.captura = captura
        self.ao_h264 = ao_h264
        self.kbps = max(500, int(bps) // 1000)
        self.trocou_em = 0.0
        self.trava = threading.Lock()
        # qvbr: qualidade constante, gastando só o que a imagem pede; "bitrate" é o teto da rede.
        # Quadro completo a cada 5 s (e quando alguém pede): a cada 1–2 s a imagem "pulsava".
        controle = f"rate-control={captura.modo_va} "
        if captura.modo_va == "qvbr":
            controle += f"qpi={QUALIDADE} "
        self.bin = Gst.parse_bin_from_description(
            "queue max-size-buffers=1 max-size-bytes=0 max-size-time=0 leaky=downstream ! "
            f"{captura.va} name=enc {controle}bitrate={self.kbps * MEDIA // 100} target-percentage={MEDIA} cpb-size={max(200, self.kbps // 5)} "
            f"key-int-max={FPS * 5} b-frames=0 ref-frames=1 target-usage=4 ! "
            "video/x-h264,profile=constrained-baseline ! h264parse config-interval=-1 ! "
            "video/x-h264,stream-format=byte-stream,alignment=au ! "
            "appsink name=h264 emit-signals=true max-buffers=4 drop=false sync=false async=false", True)
        self.enc = self.bin.get_by_name("enc")
        self.saida = self.bin.get_by_name("h264")
        self.saida.connect("new-sample", self._amostra)
        captura.pipeline.add(self.bin)
        self.pad = captura.divisor.request_pad_simple("src_%u")
        self.bin.sync_state_with_parent()
        self.pad.link(self.bin.get_static_pad("sink"))

    def _amostra(self, sink):
        buf = sink.emit("pull-sample").get_buffer()
        ok, info = buf.map(Gst.MapFlags.READ)
        if ok:
            try:
                if self.ao_h264:
                    self.ao_h264(bytes(info.data), not buf.has_flags(Gst.BufferFlags.DELTA_UNIT))
            finally:
                buf.unmap(info)
        return Gst.FlowReturn.OK

    def pedir_chave(self):
        """O próximo quadro será completo (cliente novo, PLI/FIR, perda)."""
        if self.bin:
            self.saida.send_event(GstVideo.video_event_new_upstream_force_key_unit(Gst.CLOCK_TIME_NONE, True, 0))

    def banda(self, bps):
        """Teto de banda. Cada troca reinicia o codificador (quadro completo): desce na hora, sobe com calma."""
        kbps = max(500, int(bps) // 1000)
        agora = time.monotonic()
        if self.bin and (kbps < self.kbps * 0.8 or (kbps > self.kbps * 1.3 and agora - self.trocou_em > 3)):
            self.kbps, self.trocou_em = kbps, agora
            self.enc.set_property("bitrate", kbps * MEDIA // 100)
            self.enc.set_property("cpb-size", max(200, kbps // 5))

    def fechar(self):
        with self.trava:
            b, self.bin, self.ao_h264 = self.bin, None, None
        if not b:
            return
        divisor, pipeline = self.captura.divisor, self.captura.pipeline

        def tirar(pad, _info):
            pad.unlink(b.get_static_pad("sink"))

            def limpar():                   # fora da thread do vídeo, que não pode parar a si mesma
                b.set_state(Gst.State.NULL)
                pipeline.remove(b)
                divisor.release_request_pad(pad)
            threading.Thread(target=limpar, daemon=True, name="fechar-ramal").start()
            return Gst.PadProbeReturn.REMOVE
        self.pad.add_probe(Gst.PadProbeType.IDLE, tirar)


class Captura:
    def __init__(self, ao_quadro):
        """ao_quadro(bytes_i420, largura, altura) é chamado na thread do GStreamer. Com VA-API ele só
        recebe quadros enquanto bruto(True) (clientes VP8); o H.264 sai pelos ramais (ver ramal())."""
        self.ao_quadro = ao_quadro
        self.va = codificador_va()
        self.modo_va = _modo_va(self.va) if self.va else None
        self.divisor = None
        self.pipeline = None
        self.loop = None
        self.thread = None
        self.erro = None
        self.pronto = threading.Event()
        self.posicao = (0, 0)
        self.tamanho = (0, 0)     # tamanho lógico do monitor capturado
        self.largura = self.altura = 0
        self._vinfo = None
        self.ultima_amostra = time.monotonic()
        self.falhou = False
        self.direto = False
        self.ladrilho = False               # o portal oferece a imagem como a placa Intel lê
        self.chegou = threading.Event()     # já passou algum quadro pelo divisor

    # ---------- portal ----------
    def _chamar(self, metodo, params, assinatura):
        return self.con.call_sync(
            "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.ScreenCast", metodo,
            GLib.Variant(assinatura, params), None, Gio.DBusCallFlags.NONE, 60000, None)

    def _pedido(self, metodo, args_antes, opcoes, assinatura):
        """Faz uma chamada do portal e espera o sinal Response do Request."""
        self._n += 1
        token = f"simbaremoto{os.getpid()}_{self._n}"
        remetente = self.con.get_unique_name()[1:].replace(".", "_")
        caminho = f"/org/freedesktop/portal/desktop/request/{remetente}/{token}"
        resultado = {}
        fim = GLib.MainLoop(self.ctx)

        def resposta(_c, _s, _p, _i, _n, params):
            codigo, res = params.unpack()
            resultado["codigo"] = codigo
            resultado["res"] = res
            fim.quit()

        sub = self.con.signal_subscribe("org.freedesktop.portal.Desktop", "org.freedesktop.portal.Request",
                                        "Response", caminho, None, Gio.DBusSignalFlags.NO_MATCH_RULE, resposta)
        opcoes = dict(opcoes, handle_token=GLib.Variant("s", token))
        self._chamar(metodo, tuple(args_antes) + (opcoes,), assinatura)
        fim.run()
        self.con.signal_unsubscribe(sub)
        codigo = resultado.get("codigo")
        if codigo != 0:
            log.warning("portal: %s respondeu %s", metodo, codigo)
            if metodo == "Start" and codigo == 2:
                raise PortalQuebrado("o portal de tela do compositor não conseguiu abrir o vídeo (PipeWire)")
            raise Cancelado("o compartilhamento de tela foi cancelado")
        return resultado["res"]

    def _iniciar_portal(self):
        self._n = 0
        endereco = Gio.dbus_address_get_for_bus_sync(Gio.BusType.SESSION, None)
        self.con = Gio.DBusConnection.new_for_address_sync(
            endereco, Gio.DBusConnectionFlags.AUTHENTICATION_CLIENT | Gio.DBusConnectionFlags.MESSAGE_BUS_CONNECTION,
            None, None)
        res = self._pedido("CreateSession", (), {
            "session_handle_token": GLib.Variant("s", f"simbaremoto{os.getpid()}")}, "(a{sv})")
        self.sessao = res["session_handle"]
        opc = {
            "types": GLib.Variant("u", 1),          # monitor
            "multiple": GLib.Variant("b", False),
            "cursor_mode": GLib.Variant("u", 2),    # cursor embutido no vídeo
            "persist_mode": GLib.Variant("u", 2),   # lembrar a escolha
        }
        try:
            opc["restore_token"] = GLib.Variant("s", TOKEN.read_text().strip())
        except OSError:
            pass
        # sem ninguém no PC: o seletor do Simba (simba-seletor-tela) escolhe o monitor sozinho.
        # O simba-portal abre o seletor já no SelectSources, por isso o aviso vem antes.
        aviso = _aviso_seletor()
        try:
            self._pedido("SelectSources", (self.sessao,), opc, "(oa{sv})")
            res = self._pedido("Start", (self.sessao, ""), {}, "(osa{sv})")
        finally:
            if aviso:
                aviso.unlink(missing_ok=True)
        if "restore_token" in res:
            CONFIG.mkdir(parents=True, exist_ok=True)
            TOKEN.write_text(res["restore_token"])
        no, props = res["streams"][0]
        self.posicao = tuple(props.get("position", (0, 0)))
        self.tamanho = tuple(props.get("size", (0, 0)))
        self.ladrilho = bool(props.get("simba_ladrilho"))
        r = self.con.call_with_unix_fd_list_sync(
            "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.ScreenCast", "OpenPipeWireRemote",
            GLib.Variant("(oa{sv})", (self.sessao, {})), None, Gio.DBusCallFlags.NONE, 10000, None, None)
        return r[1].get(r[0].unpack()[0]), no

    # ---------- GStreamer ----------
    def _rodar(self):
        self.ctx = GLib.MainContext.new()
        self.ctx.push_thread_default()
        try:
            fd, no = self._iniciar_portal()
            w, h = self.tamanho or (1920, 1080)
            # descobrir tamanho real em pixels pelo monitor do compositor (escala)
            w_px, h_px = _pixels_monitor(self.posicao, (w, h))
            larg = min(LARGURA_MAX_GPU if self.va else LARGURA_MAX, w_px)
            larg -= larg % 2
            alt = int(round(h_px * larg / w_px / 4)) * 4      # I420 sem padding precisa de altura múltipla de 4
            self.largura, self.altura = larg, alt
            # Quem limita a 60 é o portal (max-framerate): o videorate descartava quadros bons por
            # variação de milissegundos e 60 viravam 40. O keepalive repete a tela parada 12 vezes por
            # segundo, para cobrir pacotes perdidos no último quadro.
            fonte = f"pipewiresrc fd={fd} path={no} do-timestamp=true keepalive-time=80 "
            direto = bool(self.va) and self.ladrilho and direto_da_placa()
            if direto and not self._tentar_direto(fonte, larg, alt):
                direto = False
                # o portal encerra a transmissão que falhou: pede outra (a escolha está lembrada)
                fd, no = self._iniciar_portal()
                fonte = f"pipewiresrc fd={fd} path={no} do-timestamp=true keepalive-time=80 "
            if not direto:
                self._montar(fonte + f"always-copy=true ! video/x-raw,max-framerate={FPS}/1 ! ", larg, alt)
            self.direto = direto
            log.info("capturando %sx%s (monitor %s em %s, %s%s)", larg, alt, self.tamanho, self.posicao,
                     self.va or "codificação por software", ", direto da placa" if direto else "")
        except Exception as e:
            self.erro = e
            self.pronto.set()
            return
        self.pronto.set()
        self.loop = GLib.MainLoop(self.ctx)
        self.loop.run()
        self.pipeline.set_state(Gst.State.NULL)
        try:
            self.con.call_sync("org.freedesktop.portal.Desktop", self.sessao,
                               "org.freedesktop.portal.Session", "Close", None, None,
                               Gio.DBusCallFlags.NONE, 2000, None)
        except Exception:
            pass

    def _tentar_direto(self, fonte, larg, alt):
        """A imagem vai da tela ao codificador sem sair da placa: converter na CPU gastava metade de um núcleo.
        Se nenhum quadro chegar em 3 s (placa ou driver sem suporte), volta para o caminho comum."""
        try:
            self._montar(fonte + f"! {NA_PLACA},"
                         f"max-framerate={FPS}/1 ! ", larg, alt, direto=True)
            if self.chegou.wait(3) and not self.falhou:
                return True
            log.warning("captura direto da placa não funcionou: usando a conversão comum")
        except GLib.Error as e:
            log.warning("captura direto da placa indisponível: %s", e.message)
        global _direto_falhou
        _direto_falhou = True
        if self.pipeline:
            self.pipeline.set_state(Gst.State.NULL)
            self.pipeline = None
        self.falhou = False
        self.chegou.clear()
        return False

    def _montar(self, fonte, larg, alt, direto=False):
        bruto = (f"videoconvert n-threads=4 ! videoscale ! video/x-raw,format=I420,width={larg},height={alt} ! "
                 "appsink name=saida emit-signals=true max-buffers=1 drop=true sync=false")
        if direto:
            fila = "queue max-size-buffers=1 max-size-bytes=0 max-size-time=0 leaky=downstream"
            desc = (fonte + f"{fila} ! vapostproc ! "
                    f"video/x-raw(memory:VAMemory),format=NV12,width={larg},height={alt} ! "
                    "tee name=divisor allow-not-linked=true "
                    # quem não aceita H.264: é o único ramo que traz a imagem para a CPU
                    f"divisor. ! {fila} ! valve name=valvula drop=true ! vapostproc ! video/x-raw,format=NV12 ! " + bruto + " async=false")
        elif self.va:
            # Converte uma vez e o "divisor" entrega a cada ramal, já na memória da placa. O NV12 sai da
            # CPU: mandar o BGRx inteiro para a placa levava ~20 ms por quadro (teto de 47 por segundo).
            # O ramo bruto (I420 pela CPU, para clientes VP8) fica fechado na válvula até alguém precisar;
            # async=false: com a válvula fechada esse appsink nunca recebe nada e travaria o resto.
            fila = "queue max-size-buffers=1 max-size-bytes=0 max-size-time=0 leaky=downstream"
            desc = (fonte + "tee name=t "
                    f"t. ! {fila} ! videoconvert n-threads=2 ! video/x-raw,format=NV12 ! {fila} ! vapostproc ! video/x-raw(memory:VAMemory),format=NV12,width={larg},height={alt} ! "
                    "tee name=divisor allow-not-linked=true "
                    f"t. ! {fila} ! valve name=valvula drop=true ! " + bruto + " async=false")
        else:
            desc = fonte + bruto
        self.pipeline = Gst.parse_launch(desc)
        self.pipeline.get_by_name("saida").connect("new-sample", self._amostra)
        if self.va:
            self.valvula = self.pipeline.get_by_name("valvula")
            self.divisor = self.pipeline.get_by_name("divisor")
            self.divisor.get_static_pad("sink").add_probe(Gst.PadProbeType.BUFFER, self._passou)
            self.divisor.get_static_pad("sink").add_probe(Gst.PadProbeType.EVENT_UPSTREAM, self._segurar)
        self.ultima_amostra = time.monotonic()
        self.pipeline.get_bus().set_sync_handler(self._aviso_gst)
        self.pipeline.set_state(Gst.State.PLAYING)

    def _aviso_gst(self, _bus, msg):
        if msg.type in (Gst.MessageType.ERROR, Gst.MessageType.EOS):
            self.falhou = True
            self.chegou.set()               # quem espera o primeiro quadro não precisa esperar mais
            log.warning("captura parou: %s", msg.parse_error()[0].message
                        if msg.type == Gst.MessageType.ERROR else "fim do vídeo")
        return Gst.BusSyncReply.DROP

    def viva(self):
        """O vídeo da tela continua chegando? (tela apagada, PipeWire reiniciado ou portal que caiu
        deixavam a captura aberta sem mandar nada: imagem preta em toda conexão seguinte)"""
        return not self.falhou and time.monotonic() - self.ultima_amostra < 3.0

    def _segurar(self, _pad, info):
        """Ligar mais uma pessoa manda "reconfigure" fonte acima: o pipewiresrc negociava tudo de novo com o
        portal e a tela parava para todos. O formato é o mesmo para todos os ramais; não há o que refazer."""
        return (Gst.PadProbeReturn.DROP if info.get_event().type == Gst.EventType.RECONFIGURE
                else Gst.PadProbeReturn.OK)

    def _passou(self, _pad, _info):
        self.ultima_amostra = time.monotonic()
        self.chegou.set()
        return Gst.PadProbeReturn.OK

    # ---------- controle do codificador da GPU (qualquer thread) ----------
    def bruto(self, ligado):
        """Liga/desliga os quadros I420 (clientes VP8) quando a GPU codifica o H.264."""
        if self.va and getattr(self, "valvula", None):
            self.valvula.set_property("drop", not ligado)

    def ramal(self, ao_h264, bps):
        return Ramal(self, ao_h264, bps)

    def bps_max(self):
        """Teto por pessoa: ~0,2 bit por pixel a 60 quadros (12,6 Mb/s em 1366x768, 25 em 1080p)."""
        return int(max(10e6, min(25e6, self.largura * self.altura * FPS * 0.2)))

    def _amostra(self, sink):
        self.ultima_amostra = time.monotonic()
        amostra = sink.emit("pull-sample")
        buf = amostra.get_buffer()
        if self._vinfo is None:
            self._vinfo = GstVideo.VideoInfo.new_from_caps(amostra.get_caps())
        ok, info = buf.map(Gst.MapFlags.READ)
        if ok:
            try:
                self.ao_quadro(_i420_compacto(info.data, self._vinfo, self.largura, self.altura),
                               self.largura, self.altura)
            finally:
                buf.unmap(info)
        return Gst.FlowReturn.OK

    def iniciar(self):
        """Bloqueia até a captura começar (ou falhar). Portal sem PipeWire: reinicia e tenta 1x."""
        if os.environ.get("SIMBA_REMOTO_TELA_TESTE"):
            return self._teste()
        try:
            self._iniciar_uma_vez()
        except PortalQuebrado:
            reiniciar_portal()
            self.erro = None
            self.pronto.clear()
            self._iniciar_uma_vez()

    def _iniciar_uma_vez(self):
        self.thread = threading.Thread(target=self._rodar, daemon=True, name="captura")
        self.thread.start()
        if not self.pronto.wait(30):
            raise Cancelado("o compartilhamento de tela não respondeu (seletor do compositor?)")
        if self.erro:
            raise self.erro

    def _teste(self):
        self.posicao, self.tamanho = (0, 0), (1280, 720)
        self.largura, self.altura = 1280, 720
        padrao = os.environ["SIMBA_REMOTO_TELA_TESTE"]
        padrao = "ball" if padrao == "1" else padrao        # ex.: smpte, para ver se a imagem chegou
        self._montar(f"videotestsrc is-live=true pattern={padrao} ! video/x-raw,width=1280,height=720,framerate={FPS}/1 ! ",
                     1280, 720)

    def parar(self):
        if self.pipeline and not self.loop:
            self.pipeline.set_state(Gst.State.NULL)
        if self.loop:
            self.loop.quit()


def _i420_compacto(dados, vinfo, w, h):
    """Tira o preenchimento (stride) das linhas: larguras como 1366 vêm com bytes extras por linha."""
    st, off = vinfo.stride, vinfo.offset
    if st[0] == w and st[1] == w // 2 and off[1] == w * h:
        return bytes(dados[: w * h * 3 // 2])
    b = np.frombuffer(dados, np.uint8)
    y = b[off[0]: off[0] + st[0] * h].reshape(h, st[0])[:, :w]
    u = b[off[1]: off[1] + st[1] * (h // 2)].reshape(h // 2, st[1])[:, : w // 2]
    v = b[off[2]: off[2] + st[2] * (h // 2)].reshape(h // 2, st[2])[:, : w // 2]
    return y.tobytes() + u.tobytes() + v.tobytes()


def _aviso_seletor():
    """Diz ao simba-seletor-tela qual monitor compartilhar (o que tem foco)."""
    try:
        import json
        import subprocess
        mons = json.loads(subprocess.check_output(["simbactl", "-j", "monitors"], timeout=3))
        nome = next((m["name"] for m in mons if m.get("focused")), mons[0]["name"])
        d = Path(os.environ.get("XDG_RUNTIME_DIR", "/tmp")) / "simba-remoto"
        d.mkdir(parents=True, exist_ok=True)
        arq = d / "escolher-tela"
        arq.write_text(nome + "\n")
        return arq
    except Exception as e:
        log.warning("aviso ao seletor falhou: %s", e)
        return None


def _pixels_monitor(posicao, tamanho_logico):
    try:
        import json
        import subprocess
        for m in json.loads(subprocess.check_output(["simbactl", "-j", "monitors"], timeout=3)):
            if (m["x"], m["y"]) == tuple(posicao):
                w, h = m["width"], m["height"]
                if m.get("transform", 0) % 2:
                    w, h = h, w
                return w, h
    except Exception:
        pass
    return tamanho_logico
