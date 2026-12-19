"""Captura da tela pelo portal ScreenCast (xdg-desktop-portal-hyprland) + PipeWire + GStreamer.

A primeira vez o Hyprland pergunta qual tela compartilhar; o portal devolve um
"restore token" que guardamos para as próximas conexões não perguntarem de novo.
"""
import logging
import os
import threading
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


class Cancelado(Exception):
    pass


class PortalQuebrado(Exception):
    """O portal aceitou a tela mas não abriu o vídeo (ex.: PipeWire reiniciou e o xdph ficou com a
    conexão morta: "[pipewire] Failed to initialize stream: timed out")."""


def reiniciar_portal():
    import subprocess
    import time
    log.warning("reiniciando xdg-desktop-portal-hyprland (portal sem PipeWire)")
    subprocess.run(["systemctl", "--user", "restart", "xdg-desktop-portal-hyprland.service"],
                   timeout=20, check=False)
    time.sleep(1.5)


class Captura:
    def __init__(self, ao_quadro, ao_h264=None):
        """ao_quadro(bytes_i420, largura, altura) é chamado na thread do GStreamer.
        ao_h264(bytes_annexb, chave) idem, com o H.264 já codificado pela GPU (só se houver
        VA-API; aí ao_quadro só recebe quadros enquanto bruto(True), para clientes VP8)."""
        self.ao_quadro = ao_quadro
        self.ao_h264 = ao_h264
        self.va = codificador_va() if ao_h264 else None
        self.kbps = 4000
        self.pipeline = None
        self.loop = None
        self.thread = None
        self.erro = None
        self.pronto = threading.Event()
        self.posicao = (0, 0)
        self.tamanho = (0, 0)     # tamanho lógico do monitor capturado
        self.largura = self.altura = 0
        self._vinfo = None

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
                raise PortalQuebrado("o portal de tela do Hyprland não conseguiu abrir o vídeo (PipeWire)")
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
        # O xdph abre o seletor já no SelectSources, por isso o aviso vem antes.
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
        r = self.con.call_with_unix_fd_list_sync(
            "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.ScreenCast", "OpenPipeWireRemote",
            GLib.Variant("(oa{sv})", (self.sessao, {})), None, Gio.DBusCallFlags.NONE, 10000, None, None)
        fd = r[1].get(r[0].unpack()[0])
        return fd, no

    # ---------- GStreamer ----------
    def _rodar(self):
        self.ctx = GLib.MainContext.new()
        self.ctx.push_thread_default()
        try:
            fd, no = self._iniciar_portal()
            w, h = self.tamanho or (1920, 1080)
            # descobrir tamanho real em pixels pelo monitor do Hyprland (escala)
            w_px, h_px = _pixels_monitor(self.posicao, (w, h))
            larg = min(LARGURA_MAX_GPU if self.va else LARGURA_MAX, w_px)
            larg -= larg % 2
            alt = int(round(h_px * larg / w_px / 4)) * 4      # I420 sem padding precisa de altura múltipla de 4
            self.largura, self.altura = larg, alt
            # banda inicial proporcional aos pixels (4 Mb/s era para 720p); a rede ajusta depois
            self.kbps = max(4000, min(self.kbps_max(), 4000 * larg * alt // (1280 * 720)))
            fonte = (f"pipewiresrc fd={fd} path={no} do-timestamp=true keepalive-time=250 always-copy=true ! "
                     f"videorate ! video/x-raw,framerate=30/1 ! ")
            self._montar(fonte, larg, alt)
            log.info("capturando %sx%s (monitor %s em %s, %s)", larg, alt, self.tamanho, self.posicao,
                     self.va or "codificação por software")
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

    def _montar(self, fonte, larg, alt):
        bruto = (f"videoconvert n-threads=4 ! videoscale ! video/x-raw,format=I420,width={larg},height={alt} ! "
                 "appsink name=saida emit-signals=true max-buffers=1 drop=true sync=false")
        if self.va:
            # GPU: converte/reduz (NV12 na memória da placa) e codifica o H.264. O ramo bruto
            # (I420 pela CPU, para clientes VP8) fica fechado na válvula até alguém precisar;
            # async=false: com a válvula fechada esse appsink nunca recebe nada e travaria o resto.
            # VBR: tela parada gasta quase nada; o teto (bitrate) segue a estimativa da rede.
            fila = "queue max-size-buffers=1 max-size-bytes=0 max-size-time=0 leaky=downstream"
            desc = (fonte + "tee name=t "
                    f"t. ! {fila} ! vapostproc ! video/x-raw(memory:VAMemory),format=NV12,width={larg},height={alt} ! "
                    f"{self.va} name=enc rate-control=vbr bitrate={self.kbps} cpb-size={max(200, self.kbps // 3)} "
                    f"key-int-max=60 b-frames=0 ref-frames=1 target-usage=7 ! "
                    f"video/x-h264,profile=constrained-baseline ! h264parse config-interval=-1 ! "
                    f"video/x-h264,stream-format=byte-stream,alignment=au ! "
                    f"appsink name=h264 emit-signals=true max-buffers=4 drop=false sync=false "
                    f"t. ! {fila} ! valve name=valvula drop=true ! " + bruto + " async=false")
        else:
            desc = fonte + bruto
        self.pipeline = Gst.parse_launch(desc)
        self.pipeline.get_by_name("saida").connect("new-sample", self._amostra)
        if self.va:
            self.enc = self.pipeline.get_by_name("enc")
            self.valvula = self.pipeline.get_by_name("valvula")
            self.saida_h264 = self.pipeline.get_by_name("h264")
            self.saida_h264.connect("new-sample", self._amostra_h264)
        self.pipeline.set_state(Gst.State.PLAYING)

    def _amostra_h264(self, sink):
        amostra = sink.emit("pull-sample")
        buf = amostra.get_buffer()
        ok, info = buf.map(Gst.MapFlags.READ)
        if ok:
            try:
                self.ao_h264(bytes(info.data), not buf.has_flags(Gst.BufferFlags.DELTA_UNIT))
            finally:
                buf.unmap(info)
        return Gst.FlowReturn.OK

    # ---------- controle do codificador da GPU (qualquer thread) ----------
    def bruto(self, ligado):
        """Liga/desliga os quadros I420 (clientes VP8) quando a GPU codifica o H.264."""
        if self.va and getattr(self, "valvula", None):
            self.valvula.set_property("drop", not ligado)

    def pedir_chave(self):
        """Próximo quadro H.264 será um quadro-chave (cliente novo, PLI/FIR, perda)."""
        sink = getattr(self, "saida_h264", None)
        if sink:
            ev = GstVideo.video_event_new_upstream_force_key_unit(Gst.CLOCK_TIME_NONE, True, 0)
            sink.send_event(ev)

    def kbps_max(self):
        return 12000 if self.largura * self.altura > 1280 * 720 else 8000

    def banda(self, bps):
        """Teto de banda do H.264 (estimativa REMB do cliente); só muda se variar mais de 25%."""
        kbps = max(500, min(self.kbps_max(), int(bps) // 1000))
        enc = getattr(self, "enc", None)
        if enc and abs(kbps - self.kbps) > self.kbps / 4:
            self.kbps = kbps
            enc.set_property("bitrate", kbps)
            enc.set_property("cpb-size", max(200, kbps // 3))

    def _amostra(self, sink):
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
            raise Cancelado("o compartilhamento de tela não respondeu (seletor do Hyprland?)")
        if self.erro:
            raise self.erro

    def _teste(self):
        self.posicao, self.tamanho = (0, 0), (1280, 720)
        self.largura, self.altura = 1280, 720
        self._montar("videotestsrc is-live=true pattern=ball ! video/x-raw,width=1280,height=720,framerate=30/1 ! ",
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
        mons = json.loads(subprocess.check_output(["hyprctl", "-j", "monitors"], timeout=3))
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
        for m in json.loads(subprocess.check_output(["hyprctl", "-j", "monitors"], timeout=3)):
            if (m["x"], m["y"]) == tuple(posicao):
                w, h = m["width"], m["height"]
                if m.get("transform", 0) % 2:
                    w, h = h, w
                return w, h
    except Exception:
        pass
    return tamanho_logico
