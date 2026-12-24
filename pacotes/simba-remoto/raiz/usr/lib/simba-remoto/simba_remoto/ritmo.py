"""Banda e ritmo de envio do vídeo, por conexão.

A estimativa que o celular manda (REMB) só cresce até 1,5x do que está chegando: com a tela parada chega
quase nada, ela cai para o mínimo, e quando algo se mexia a imagem ficava borrada por muitos segundos.
Aqui a banda desce só com sinal de rede cheia (perda, atraso subindo ou REMB caindo enquanto se envia
bastante) e volta a subir sozinha.
"""
import asyncio
import collections
import time

MINIMO = 800_000


class Ritmo:
    def __init__(self, inicio=8_000_000, teto=16_000_000):
        self.teto = teto
        self.piso_volta = min(inicio, teto)      # sem aperto, volta pelo menos até aqui
        self.alvo = float(self.piso_volta)
        self.rtts = collections.deque(maxlen=150)
        self.enviado = collections.deque()       # (instante, bytes) do último segundo
        self.soma = 0
        self.ultimo_corte = 0.0
        self.ultimo_remb = None
        self.reenviados = {}                     # nº do pacote -> quando foi reenviado
        self.verba = 30_000.0                    # bytes de reenvio disponíveis
        self.t_verba = time.monotonic()
        self.limite = None                       # quanto a rede entregou no último aperto
        self.janela = None                       # (instante, último nº, perdidos) do relatório anterior
        self.rtt_janela = 9.0
        self.credito = 64_000.0                  # bytes que podem sair de uma vez
        self.t_credito = time.monotonic()

    # ---------- medidas
    def saiu(self, n, agora=None):
        agora = time.monotonic() if agora is None else agora
        self.enviado.append((agora, n))
        self.soma += n
        self._limpar(agora)

    def _limpar(self, agora):
        while self.enviado and agora - self.enviado[0][0] > 1.0:
            self.soma -= self.enviado.popleft()[1]

    def enviando(self, agora):
        self._limpar(agora)
        return self.soma * 8

    # ---------- sinais da rede
    def _cortar(self, para, agora, folga=1.0):
        if agora - self.ultimo_corte < folga:    # o efeito do último corte ainda não apareceu
            return
        self.ultimo_corte = agora
        self.alvo = max(MINIMO, min(self.alvo, para))

    def _apertou(self, entregue, agora):
        """Fica 25% abaixo do que a rede entregou: no limite, cada quadro completo virava congelamento."""
        if agora - self.ultimo_corte >= 1.0:
            self.limite = max(MINIMO, entregue)
        self._cortar(max(self.alvo * 0.4, min(self.alvo * 0.85, entregue * 0.75)), agora)

    def relatorio(self, perdidos, seq, rtt, agora=None):
        """Relatório do receptor: total de pacotes perdidos, último número recebido, ida e volta (s ou None).
        Chegam até 5 por segundo, alguns cobrindo 2 pacotes: a perda é medida por janelas de ~1 s."""
        agora = time.monotonic() if agora is None else agora
        if rtt is not None and rtt >= 0:
            self.rtts.append(rtt)
            self.rtt_janela = min(rtt, self.rtt_janela)
        if self.janela is None or seq < self.janela[1]:
            self.janela = (agora, seq, perdidos)
            return
        t0, seq0, perdidos0 = self.janela
        if agora - t0 < 0.9 or (seq - seq0 < 30 and agora - t0 < 3):
            return
        perda = max(0, perdidos - perdidos0) / max(1, seq - seq0)
        rtt, self.rtt_janela, self.janela = self.rtt_janela, 9.0, (agora, seq, perdidos)
        # o menor atraso da janela: um relatório só pode ser soluço do programa, não fila na rede
        fila = rtt < 9 and rtt > min(self.rtts) * 1.8 + 0.06
        usando = self.enviando(agora)
        if perda > 0.08:
            self._apertou(usando * (1 - perda), agora)
        elif fila and usando > self.alvo * 0.3:
            self._apertou(min(usando, self.alvo), agora)
        elif perda < 0.04 and not fila and agora - self.ultimo_corte > 2.0:
            # subindo além do início só enquanto a banda é de fato usada (tela parada não prova nada)
            if self.alvo < self.piso_volta or usando > self.alvo * 0.4:
                # perto de onde já entupiu sobe bem devagar; sem aperto por 30 s, esquece o limite
                if self.limite and agora - self.ultimo_corte > 30:
                    self.limite = None
                perto = self.limite and self.alvo * 1.12 > self.limite * 0.8
                self.alvo = min(self.teto, self.alvo * (1.01 if perto else 1.12))

    def comecar_devagar(self):
        """Pela internet (fora da rede local) começa mais baixo, para não entupir o celular na entrada."""
        self.piso_volta = min(self.piso_volta, 5_000_000)
        self.alvo = min(self.alvo, self.piso_volta)

    def remb(self, bps, agora=None):
        agora = time.monotonic() if agora is None else agora
        antes, self.ultimo_remb = self.ultimo_remb, bps
        usando = self.enviando(agora)
        if antes and bps < antes * 0.95 and usando > MINIMO and bps < usando * 0.95:
            self._apertou(bps, agora)

    # ---------- reenvio de pacotes perdidos
    def pode_reenviar(self, seq, n, agora=None):
        """Na rede cheia, reenviar tudo que falta (e várias vezes) só a enche mais: cada pacote no máximo
        uma vez por ida e volta, e no total até 1/4 da banda."""
        agora = time.monotonic() if agora is None else agora
        self.verba = min(max(30_000.0, self.alvo / 32), self.verba + (agora - self.t_verba) * self.alvo / 32)
        self.t_verba = agora
        espera = max(0.03, (min(self.rtts) if self.rtts else 0.05) * 1.2)
        if self.verba < n or agora - self.reenviados.get(seq, -9.0) < espera:
            return False
        self.verba -= n
        if len(self.reenviados) > 2000:
            self.reenviados = {s: t for s, t in self.reenviados.items() if agora - t < 1}
        self.reenviados[seq] = agora
        self.saiu(n, agora)
        return True

    # ---------- envio espaçado
    async def vez(self, n):
        """Um quadro completo são ~100 pacotes: de uma vez só, estouravam a fila do Wi-Fi."""
        taxa = self.alvo * (1.8 if self.limite else 3) / 8
        agora = time.monotonic()
        self.credito = min(64_000.0, self.credito + (agora - self.t_credito) * taxa) - n
        self.t_credito = agora
        if self.credito < 0:
            await asyncio.sleep(min(0.03, -self.credito / taxa))
