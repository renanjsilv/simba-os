"""Codificador afinado para tela (substitui os do aiortc, pensados para webcam).

- H.264: x264 `ultrafast` + `zerolatency`: latência mínima por quadro (~2-4ms)
- Qualidade constante (CRF 22) com teto de banda (VBV) = estimativa da rede
- keyint=300 (5 s a 60 quadros): perdas são refeitas por reenvio ou pedido de quadro completo
- NÃO recria o codificador (H.264 e VP8) a cada pequena variação de banda (o aiortc recria
  a cada 10%, cada vez mandando um quadro-chave enorme → engasgos); só se a banda mudar mais de 2x
"""
import fractions
import time

import av
from aiortc.codecs import h264, vpx

MAX_FPS = 60
CRF = "22"


def _encode_frame(self, frame, force_keyframe):
    agora = time.monotonic()
    alvo = self.target_bitrate
    if self.codec is not None:
        atual = getattr(self, "_sr_bitrate", alvo)
        mudou_muito = alvo > atual * 2 or alvo < atual / 2
        if (frame.width != self.codec.width or frame.height != self.codec.height
                or (mudou_muito and agora - getattr(self, "_sr_criado", 0) > 4)):
            self.buffer_data = b""
            self.buffer_pts = None
            self.codec = None

    frame.pict_type = av.video.frame.PictureType.I if force_keyframe else av.video.frame.PictureType.NONE

    if self.codec is None:
        kbps = max(500, alvo // 1000)
        c = av.CodecContext.create("libx264", "w")
        c.width = frame.width
        c.height = frame.height
        c.pix_fmt = "yuv420p"
        c.framerate = fractions.Fraction(MAX_FPS, 1)
        c.time_base = fractions.Fraction(1, 90000)     # 1/fps juntava quadros próximos no mesmo instante
        c.options = {
            "preset": "ultrafast",
            "tune": "zerolatency",
            "crf": CRF,
            "level": "41",
            # buffer de ~1/3 s: segura picos sem acumular atraso, quadro completo só a cada 5 s
            "x264-params": f"vbv-maxrate={kbps}:vbv-bufsize={max(200, kbps // 3)}:keyint=300:min-keyint=15:slice-max-size=1200",
        }
        c.profile = "Baseline"
        c.thread_count = 2
        self.codec = c
        self._sr_bitrate = alvo
        self._sr_criado = agora

    dados = b""
    for pacote in self.codec.encode(frame):
        dados += bytes(pacote)
    if dados:
        yield from self._split_bitstream(dados)


def _vpx_encode(self, frame, force_keyframe: bool = False):
    import multiprocessing
    agora = time.monotonic()
    alvo = self.target_bitrate
    if self.codec is not None:
        atual = getattr(self, "_sr_bitrate", alvo)
        mudou_muito = alvo > atual * 2 or alvo < atual / 2
        if (frame.width != self.codec.width or frame.height != self.codec.height
                or (mudou_muito and agora - getattr(self, "_sr_criado", 0) > 4)):
            self.codec = None

    if force_keyframe:
        frame.pict_type = av.video.frame.PictureType.I

    if self.codec is None:
        self.codec = av.CodecContext.create("libvpx", "w")
        self.codec.width = frame.width
        self.codec.height = frame.height
        self.codec.bit_rate = alvo
        self.codec.pix_fmt = "yuv420p"
        self.codec.gop_size = 60
        self.codec.qmin = 2
        self.codec.qmax = 56
        self.codec.options = {
            "bufsize": str(alvo),
            "cpu-used": "-8",
            "deadline": "realtime",
            "lag-in-frames": "0",
            "minrate": str(alvo),
            "maxrate": str(alvo),
            "noise-sensitivity": "4",
            "overshoot-pct": "15",
            "partitions": "0",
            "static-thresh": "1",
            "undershoot-pct": "100",
        }
        self.codec.thread_count = vpx.number_of_threads(
            frame.width * frame.height, multiprocessing.cpu_count()
        )
        self._sr_bitrate = alvo
        self._sr_criado = agora

    data_to_send = b""
    for package in self.codec.encode(frame):
        data_to_send += bytes(package)

    payloads = self._packetize(data_to_send, self.picture_id)
    timestamp = vpx.convert_timebase(frame.pts, frame.time_base, vpx.VIDEO_TIME_BASE)
    self.picture_id = (self.picture_id + 1) % (1 << 15)
    return payloads, timestamp


_pack_original = h264.H264Encoder.pack


def _pack(self, packet):
    """H.264 já codificado pela GPU (host.TrackTela): só empacota."""
    trilha = getattr(packet, "opaque", None)
    ritmo = getattr(trilha, "ritmo", None)
    if ritmo is not None:
        ritmo.saiu(packet.size)
    return _pack_original(self, packet)


def _tratar_rtcp(original):
    from aiortc.rtp import (RTCP_PSFB_APP, RtcpPsfbPacket, RtcpRrPacket, RtcpSrPacket, unpack_remb_fci)

    async def _handle_rtcp_packet(self, packet):
        ritmo = getattr(self.track, "ritmo", None)
        if ritmo is not None:
            try:
                if isinstance(packet, (RtcpRrPacket, RtcpSrPacket)):
                    for r in packet.reports:
                        if r.ssrc == self._ssrc:
                            rtt = None
                            if r.dlsr and r.lsr == self._RTCRtpSender__lsr:
                                rtt = time.time() - self._RTCRtpSender__lsr_time - r.dlsr / 65536
                            ritmo.relatorio(r.packets_lost, r.highest_sequence, rtt)
                            self.track.ajustar_banda()
                elif isinstance(packet, RtcpPsfbPacket) and packet.fmt == RTCP_PSFB_APP:
                    bps, ssrcs = unpack_remb_fci(packet.fci)
                    if self._ssrc in ssrcs:
                        ritmo.remb(bps)
                        self.track.ajustar_banda()
            except ValueError:
                pass
        await original(self, packet)
        cod = self._RTCRtpSender__encoder        # codificação por software usa a mesma banda
        if ritmo is not None and hasattr(cod, "target_bitrate"):
            cod.target_bitrate = int(ritmo.alvo)
    return _handle_rtcp_packet


def instalar():
    from aiortc import rtcrtpsender
    from aiortc.rtcrtpsender import RTCRtpSender
    # reenvio de pacotes perdidos: 128 não cobriam nem dois quadros completos a esta banda
    rtcrtpsender.RTP_HISTORY_SIZE = 1024
    reenviar = RTCRtpSender._retransmit

    async def _retransmit(self, seq):
        ritmo = getattr(self.track, "ritmo", None)
        if ritmo is not None:
            p = self._RTCRtpSender__rtp_history.get(seq % rtcrtpsender.RTP_HISTORY_SIZE)
            if not p or p.sequence_number != seq or not ritmo.pode_reenviar(seq, len(p.payload)):
                return
        await reenviar(self, seq)
    RTCRtpSender._retransmit = _retransmit
    RTCRtpSender._handle_rtcp_packet = _tratar_rtcp(RTCRtpSender._handle_rtcp_packet)
    enviar_chave = RTCRtpSender._send_keyframe

    def _send_keyframe(self):
        # PLI/FIR: com pacotes prontos o aiortc não tem codificador para pedir o quadro-chave
        enviar_chave(self)
        pedir = getattr(self.track, "pedir_chave", None)
        if pedir:
            pedir()

    RTCRtpSender._send_keyframe = _send_keyframe
    h264.H264Encoder.pack = _pack
    h264.H264Encoder._encode_frame = _encode_frame
    h264.MIN_BITRATE = 500_000
    h264.DEFAULT_BITRATE = 4_000_000
    h264.MAX_BITRATE = 25_000_000     # 1080p a 60 quadros (captura.bps_max)

    vpx.Vp8Encoder.encode = _vpx_encode
    vpx.MIN_BITRATE = 500_000
    vpx.DEFAULT_BITRATE = 3_000_000
    vpx.MAX_BITRATE = 6_000_000
