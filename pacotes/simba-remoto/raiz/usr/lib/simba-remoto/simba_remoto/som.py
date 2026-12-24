"""Som do computador para quem está conectado (Linux: monitor da saída padrão via PulseAudio/PipeWire).

Uma captura só (compartilhada); cada sessão tem a sua `TrackSom`, que entrega quadros de 20 ms
para o Opus do aiortc. Sem som tocando (ou antes do aceite) vai silêncio — o Opus quase não
gasta banda com ele.
"""
import asyncio
import fractions
import logging
import threading
import time

import av
from aiortc import MediaStreamTrack

log = logging.getLogger("simba-remoto.som")
TAXA = 48000
CANAIS = 2
AMOSTRAS = 960                      # 20 ms
BYTES = AMOSTRAS * CANAIS * 2       # s16
ATRASO_MAX = BYTES * 10             # mais que 200 ms na fila: descarta o mais antigo (latência)


def disponivel():
    try:
        import gi
        gi.require_version("Gst", "1.0")
        from gi.repository import Gst
        Gst.init(None)
        return bool(Gst.ElementFactory.find("pulsesrc"))
    except Exception:
        return False


class CapturaSom:
    def __init__(self):
        self.pipe = None
        self.ouvintes = set()       # TrackSom
        self.trava = threading.Lock()

    def iniciar(self):
        if self.pipe:
            return
        import gi
        gi.require_version("Gst", "1.0")
        from gi.repository import Gst
        Gst.init(None)
        self.pipe = Gst.parse_launch(
            "pulsesrc device=@DEFAULT_MONITOR@ buffer-time=40000 latency-time=10000 "
            "client-name=\"Simba Remoto\" ! audioconvert ! audioresample ! "
            f"audio/x-raw,format=S16LE,rate={TAXA},channels={CANAIS},layout=interleaved ! "
            "appsink name=s emit-signals=true sync=false max-buffers=20 drop=true")
        self.pipe.get_by_name("s").connect("new-sample", self._amostra)
        self.pipe.set_state(Gst.State.PLAYING)
        log.info("som do PC: captura iniciada")

    def _amostra(self, sink):
        from gi.repository import Gst
        s = sink.emit("pull-sample")
        if s is None:
            return Gst.FlowReturn.OK
        b = s.get_buffer()
        ok, m = b.map(Gst.MapFlags.READ)
        if ok:
            dados = bytes(m.data)
            b.unmap(m)
            with self.trava:
                for t in list(self.ouvintes):
                    t.dados(dados)
        return Gst.FlowReturn.OK

    def parar(self):
        if self.pipe:
            from gi.repository import Gst
            self.pipe.set_state(Gst.State.NULL)
            self.pipe = None
            log.info("som do PC: captura encerrada")


class TrackSom(MediaStreamTrack):
    kind = "audio"

    def __init__(self):
        super().__init__()
        self.fila = bytearray()
        self.trava = threading.Lock()
        self.ligado = False         # só depois do aceite (e se a pessoa não desligou o som)
        self._t0 = None
        self._pts = 0

    def dados(self, b):             # thread do GStreamer
        if not self.ligado:
            return
        with self.trava:
            self.fila += b
            if len(self.fila) > ATRASO_MAX:
                del self.fila[:len(self.fila) - BYTES * 3]

    async def recv(self):
        if self._t0 is None:
            self._t0 = time.monotonic()
        alvo = self._t0 + self._pts / TAXA
        espera = alvo - time.monotonic()
        if espera > 0:
            await asyncio.sleep(espera)
        elif espera < -0.5:         # ficou para trás (loop ocupado): recomeça o relógio
            self._t0 = time.monotonic() - self._pts / TAXA
        with self.trava:
            if len(self.fila) >= BYTES:
                pedaco = bytes(self.fila[:BYTES])
                del self.fila[:BYTES]
            else:
                pedaco = bytes(BYTES)
        q = av.AudioFrame(format="s16", layout="stereo", samples=AMOSTRAS)
        q.planes[0].update(pedaco)
        q.sample_rate = TAXA
        q.pts = self._pts
        q.time_base = fractions.Fraction(1, TAXA)
        self._pts += AMOSTRAS
        return q
