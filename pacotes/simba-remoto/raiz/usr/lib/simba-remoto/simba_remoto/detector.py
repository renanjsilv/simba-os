"""Quem mexeu no mouse: o controle remoto ou o dono do computador?"""
import collections

# Posições onde o controle remoto pôs o cursor nos últimos segundos, de todas as sessões: (quando, x, y).
# Uma só para o programa todo: com duas pessoas conectadas (ou a sessão velha ainda fechando numa
# reconexão), o movimento de uma não pode parecer o dono do computador para a outra.
POSTOS = collections.deque(maxlen=400)
VALE_POSTO = 3.0


class DetectorLocal:
    """Decide se quem mexeu no mouse foi o dono do computador. `ler` recebe a posição do cursor e há
    quantos ms um mouse de verdade se moveu (None: o compositor não informa) e devolve True se foi."""

    def __init__(self, postos=POSTOS):
        self.postos = postos
        self.anterior = None
        self.suspeita = None                 # (quando começou, quanto andou, leituras)

    def _foi_remoto(self, pos, agora):
        return any(agora - t < VALE_POSTO and abs(pos[0] - x) <= 2 and abs(pos[1] - y) <= 2
                   for t, x, y in reversed(self.postos))

    def ler(self, pos, fisico_ms, agora):
        ant, self.anterior = self.anterior, pos
        if fisico_ms is not None:
            return fisico_ms < 250
        if ant is None:
            return False
        andou = abs(pos[0] - ant[0]) + abs(pos[1] - ant[1])
        if andou <= 2:
            if self.suspeita and agora - self.suspeita[0] > 0.5:
                self.suspeita = None
            return False
        if self._foi_remoto(pos, agora):
            self.suspeita = None
            return False
        # posição que o remoto nunca pediu: só vale como "dono mexendo" se continuar (mão no mouse gera
        # várias leituras seguidas; um pulo só pode ser janela abrindo ou tela mudando)
        t0, soma, n = self.suspeita or (agora, 0, 0)
        if agora - t0 > 0.5:
            t0, soma, n = agora, 0, 0
        self.suspeita = (t0, soma + andou, n + 1)
        return self.suspeita[1] >= 12 and self.suspeita[2] >= 2
