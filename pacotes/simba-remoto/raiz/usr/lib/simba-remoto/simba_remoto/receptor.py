"""Recepção do vídeo no visualizador de PC: ajustes no aiortc, que foi feito para webcam.

- Um pacote perdido de vez travava a imagem até encher a fila (512 pacotes): agora, depois de 0,3 s, pula
  para o quadro seguinte e pede um completo.
- O pedido de reenvio era feito uma vez só; se ele (ou o reenvio) se perdesse, não havia outro.
- O quadro só era entregue quando chegava o próximo; com a tela parada, a última mudança atrasava ~80 ms.
"""
import time

import aioice.ice
from aiortc import rtcrtpreceiver
from aiortc.jitterbuffer import JitterBuffer, JitterFrame
from aiortc.utils import uint16_add


class FilaTela(JitterBuffer):
    ESPERA = 0.3

    def __init__(self, capacity, prefetch=0, is_video=False):
        super().__init__(max(capacity, 2048) if is_video else capacity, prefetch, is_video)
        self._ultimo_numero = None
        self._parada = None

    def add(self, packet):
        pli, quadro = super().add(packet)
        if not self._is_video:
            return pli, quadro
        agora = time.monotonic()
        if quadro is not None:
            self._parada = None
            return pli, quadro
        falta = self._packets[self._origin % self._capacity] is None or self._tem_buraco(packet.sequence_number)
        if not falta:
            self._parada = None
        elif self._parada is None:
            self._parada = agora
        elif agora - self._parada > self.ESPERA:
            self._parada = None
            self._pular(packet.sequence_number)
            pli = True
        return pli, quadro

    def _tem_buraco(self, ultimo):
        n = (ultimo - self._origin) & 0xFFFF
        return n < self._capacity and any(
            self._packets[(self._origin + i) % self._capacity] is None for i in range(n))

    def _pular(self, ultimo):
        """Joga fora até o começo do último quadro recebido."""
        fim = self._packets[ultimo % self._capacity]
        if fim is None:
            return
        while self._origin != ultimo:
            p = self._packets[self._origin % self._capacity]
            if p is not None and p.timestamp == fim.timestamp:
                break
            self.remove(1)

    def _remove_frame(self, sequence_number):
        if not self._is_video:
            return super()._remove_frame(sequence_number)
        pacotes, n = [], self._origin
        while len(pacotes) < self._capacity:
            p = self._packets[n % self._capacity]
            if p is None or p.sequence_number != n:
                return None
            if pacotes and p.timestamp != pacotes[0].timestamp:
                break                           # quadro sem a marca de fim: acabou onde começa o outro
            pacotes.append(p)
            n = uint16_add(n, 1)
            if p.marker:
                break
        self.remove(len(pacotes))
        return JitterFrame(data=b"".join(p._data for p in pacotes), timestamp=pacotes[0].timestamp)


class PedidosReenvio(rtcrtpreceiver.NackGenerator):
    def __init__(self):
        super().__init__()
        self._pedido = 0.0

    def add(self, packet):
        novo = super().add(packet)
        agora = time.monotonic()
        if novo or (self.missing and agora - self._pedido > 0.08):
            self._pedido = agora
            return True
        return False


def instalar():
    # sem internet (ou com uma rede que não responde) a conexão esperava 5 s pelo STUN
    aioice.ice.Connection.get_component_candidates.__defaults__ = (0.8,)
    rtcrtpreceiver.JitterBuffer = FilaTela
    rtcrtpreceiver.NackGenerator = PedidosReenvio
    rtcrtpreceiver.RTP_HISTORY_SIZE = 512
