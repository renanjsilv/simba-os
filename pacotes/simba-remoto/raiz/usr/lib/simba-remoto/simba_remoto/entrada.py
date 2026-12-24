"""Injeção de mouse/teclado no compositor.

- posição do cursor: dispatcher Lua `simba.dsp.cursor.move` pelo socket do compositor (absoluto, exato)
- botões e rolagem: dispositivo virtual /dev/uinput (python-evdev)
- teclado: simba-digitar (protocolo virtual-keyboard: respeita qualquer layout e acentos)
"""
import collections
import json
import logging
import os
import queue
import socket
import subprocess
import threading
import time

from .detector import POSTOS, DetectorLocal

log = logging.getLogger("simba-remoto.entrada")

NOMES_TECLAS = {
    "Enter": "Return", "Backspace": "BackSpace", "Tab": "Tab", "Escape": "Escape",
    "Delete": "Delete", "Home": "Home", "End": "End", "PageUp": "Prior", "PageDown": "Next",
    "Up": "Up", "Down": "Down", "Left": "Left", "Right": "Right", "Insert": "Insert",
    "Space": "space", "Print": "Print", "Menu": "Menu", "Super": "Super_L",
    "CapsLock": "Caps_Lock", "Pause": "Pause", "NumLock": "Num_Lock", "ScrollLock": "Scroll_Lock",
    **{f"F{i}": f"F{i}" for i in range(1, 13)},
}
# pontuação do teclado de PC do celular (com Ctrl/Alt vai como tecla, não como texto)
NOMES_SIMBOLOS = {
    "-": "minus", "=": "equal", "[": "bracketleft", "]": "bracketright", "\\": "backslash",
    ";": "semicolon", "'": "apostrophe", "`": "grave", ",": "comma", ".": "period", "/": "slash",
    " ": "space", "+": "plus", "*": "asterisk",
}
MODS = {"ctrl": "ctrl", "alt": "alt", "shift": "shift", "super": "logo", "altgr": "altgr"}


def _socket_compositor():
    return f"{os.environ.get('XDG_RUNTIME_DIR')}/compositor/{os.environ.get('SIMBA_INSTANCIA')}/.socket.sock"


# Teclas do teclado virtual: as que ficam no mesmo lugar em qualquer layout, mais letras e números
TECLAS_EVDEV = {
    "Enter": "ENTER", "Backspace": "BACKSPACE", "Tab": "TAB", "Escape": "ESC", "Delete": "DELETE", "Home": "HOME",
    "End": "END", "PageUp": "PAGEUP", "PageDown": "PAGEDOWN", "Up": "UP", "Down": "DOWN", "Left": "LEFT",
    "Right": "RIGHT", "Insert": "INSERT", "Space": "SPACE", " ": "SPACE", "Print": "SYSRQ", "Menu": "COMPOSE",
    "Super": "LEFTMETA", "Pause": "PAUSE",
    **{f"F{i}": f"F{i}" for i in range(1, 13)},
    **{c: c.upper() for c in "abcdefghijklmnopqrstuvwxyz0123456789"},
}
TECLAS_DE_TEXTO = {"Space", "Enter", "Backspace", "Tab", "Delete", "Home", "End", "PageUp", "PageDown", "Up", "Down",
                   "Left", "Right"}
MODS_EVDEV = {"ctrl": "LEFTCTRL", "alt": "LEFTALT", "shift": "LEFTSHIFT", "super": "LEFTMETA", "altgr": "RIGHTALT"}

_aparelhos = {}
_aparelhos_trava = threading.Lock()


def _aparelho(nome, capacidades):
    """Um aparelho uinput, um só enquanto o programa roda. O UInput do evdev espera até 2 s para abrir
    de volta o próprio aparelho, que aqui nunca é lido; isso parava o servidor inteiro (e a conexão)
    em cada acesso."""
    with _aparelhos_trava:
        if nome not in _aparelhos:
            from evdev import UInput

            class _SemEspera(UInput):
                def _find_device(self, fd):
                    return None

            _aparelhos[nome] = _SemEspera(capacidades, name=nome)
        return _aparelhos[nome]


def mouse_virtual():
    from evdev import ecodes as e
    return _aparelho("Simba Remoto (mouse)", {
        e.EV_KEY: [e.BTN_LEFT, e.BTN_RIGHT, e.BTN_MIDDLE],
        e.EV_REL: [e.REL_X, e.REL_Y, e.REL_WHEEL, e.REL_HWHEEL, e.REL_WHEEL_HI_RES, e.REL_HWHEEL_HI_RES]})


def teclado_virtual():
    from evdev import ecodes as e
    nomes = set(TECLAS_EVDEV.values()) | set(MODS_EVDEV.values())
    return _aparelho("Simba Remoto (teclado)", {e.EV_KEY: sorted(e.ecodes[f"KEY_{n}"] for n in nomes)})


def teclas_evdev(k, mods):
    """Teclas (na ordem de apertar) para mandar pelo teclado virtual, ou None para ir pelo simba-digitar.
    O simba-digitar entrega direto ao programa em foco: atalhos do sistema (Super+V, Super, Alt+Tab) não
    disparam por ele. Ctrl+letra continua no simba-digitar, que acerta a letra em qualquer layout, e as teclas de
    escrever também: elas se misturam ao texto, e com o fcitx5 ligado o compositor até a 1.0.0-6 perdia
    toda tecla de aparelho que viesse depois de um simba-digitar (as letras chegavam e os espaços não). Vale também
    com Shift: Shift+Enter pula linha, Shift+setas seleciona."""
    if not {"super", "alt"} & set(mods) and (len(k) == 1 or (not set(mods) - {"shift", "ctrl"} and k in TECLAS_DE_TEXTO)):
        return None
    t = TECLAS_EVDEV.get(k if len(k) > 1 else k.lower())
    return [MODS_EVDEV[m] for m in mods if m in MODS_EVDEV] + [t] if t else None


class Entrada:
    def __init__(self, posicao, tamanho):
        self.x0, self.y0 = posicao
        self.w, self.h = tamanho
        self.ui = self.teclas = None
        self._apertados = set()              # botões que esta sessão deixou apertados
        # teclado: uma fila só, executada em ordem (antes cada letra abria um simba-digitar em paralelo
        # e elas chegavam embaralhadas)
        self._fila_teclado = queue.Queue()
        threading.Thread(target=self._laco_teclado, daemon=True, name="teclado").start()
        self._vigia = None
        self._vigia_ativa = False
        self._roda = [0.0, 0.0]              # resto da rolagem fina (alta resolução) até 1 "dente"
        try:
            from evdev import ecodes
            self.e = ecodes
            self.ui = mouse_virtual()
            self.teclas = teclado_virtual()
        except Exception as ex:
            log.warning("uinput indisponível (%s): cliques desativados", ex)
        # mouse: fila própria, fora do laço da rede. Quando a internet entrega os movimentos em
        # rajada, só o mais novo é aplicado: o cursor não fica "correndo atrás".
        self._fila_mouse = collections.deque()
        self._tem_mouse = threading.Event()
        self._fechada = False
        threading.Thread(target=self._laco_mouse, daemon=True, name="mouse").start()

    # ------------------------------------------------ dono mexendo no mouse (igual ao AnyDesk)
    def vigiar_local(self, ao_mudar, folga=1.0):
        """Se alguém mexer no mouse do computador, pausa o remoto e libera de novo `folga` segundos
        depois que a pessoa parar. ao_mudar(bool) numa thread."""
        if self._vigia:
            return
        self._vigia_ativa = True

        def laco():
            pausado = False
            ultimo_local = 0.0
            detector = DetectorLocal()
            while self._vigia_ativa:
                time.sleep(0.08)
                r = self._cursor()
                if r is None:
                    continue
                agora = time.monotonic()
                if detector.ler(r[0], r[1], agora):
                    ultimo_local = agora
                    if not pausado:
                        pausado = True
                        ao_mudar(True)
                elif pausado and agora - ultimo_local > folga:
                    pausado = False
                    ao_mudar(False)
        self._vigia = threading.Thread(target=laco, daemon=True, name="mouse-local")
        self._vigia.start()

    def _cursor(self):
        """((x, y), ms desde que um mouse de verdade se moveu ou None)."""
        try:
            s = socket.socket(socket.AF_UNIX)
            s.settimeout(0.5)
            s.connect(_socket_compositor())
            s.sendall(b"j/cursorpos")
            r = s.recv(256)
            s.close()
            d = json.loads(r)
            f = d.get("fisico_ms")
            return (int(d["x"]), int(d["y"])), (None if f is None else int(f))
        except (OSError, ValueError, KeyError):
            return None

    def fechar(self):
        self._vigia_ativa = False
        self._fechada = True
        self._tem_mouse.set()
        self._fila_teclado.put(None)

    def _laco_mouse(self):
        while not self._fechada:
            self._tem_mouse.wait()
            self._tem_mouse.clear()
            while self._fila_mouse and not self._fechada:
                f, args = self._fila_mouse.popleft()
                if f == self._mover and self._fila_mouse and self._fila_mouse[0][0] == self._mover:
                    continue                 # já há um movimento mais novo esperando
                try:
                    f(*args)
                except Exception as ex:
                    log.debug("mouse: %s", ex)
        # caiu no meio de um arrasto: não deixa o botão preso
        for q in list(self._apertados):
            self._botao(q, "sobe")

    def _mouse(self, f, *args):
        self._fila_mouse.append((f, args))
        self._tem_mouse.set()

    def _laco_teclado(self):
        while True:
            args = self._fila_teclado.get()
            if args is None:
                return
            if args[0] == "evdev":
                try:
                    self._apertar(args[1])
                except Exception as e:
                    log.debug("teclado virtual: %s", e)
                continue
            # junta textos seguidos num simba-digitar só (digitação rápida)
            if args[1] == "--":
                texto = args[2]
                while not self._fila_teclado.empty():
                    prox = self._fila_teclado.queue[0]
                    if prox is None or prox[0] != "simba-digitar" or prox[1] != "--":
                        break
                    texto += self._fila_teclado.get()[2]
                args = ["simba-digitar", "--", texto]
            try:
                subprocess.run(args, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=10)
            except Exception as e:
                log.debug("simba-digitar: %s", e)

    def _compositor(self, cmd):
        try:
            s = socket.socket(socket.AF_UNIX)
            s.settimeout(1)
            s.connect(_socket_compositor())
            s.sendall(cmd.encode())
            s.recv(64)
            s.close()
        except OSError as ex:
            log.debug("compositor: %s", ex)

    def mover(self, nx, ny):
        self._mouse(self._mover, nx, ny)

    def _mover(self, nx, ny):
        nx = min(max(float(nx), 0.0), 1.0)
        ny = min(max(float(ny), 0.0), 1.0)
        x = round(self.x0 + nx * (self.w - 1))
        y = round(self.y0 + ny * (self.h - 1))
        POSTOS.append((time.monotonic(), x, y))
        # "dispatch" e não "eval": o eval faz o compositor reaplicar a configuração inteira a cada movimento
        self._compositor(f"dispatch simba.dsp.cursor.move({{x={x},y={y}}})")

    def botao(self, qual, acao):
        self._mouse(self._botao, qual, acao)

    def _botao(self, qual, acao):
        if not self.ui:
            return
        e = self.e
        b = {"esq": e.BTN_LEFT, "dir": e.BTN_RIGHT, "meio": e.BTN_MIDDLE}.get(qual)
        if b is None:
            return
        if acao in ("desce", "clique"):
            self._apertados.add(qual)
            self.ui.write(e.EV_KEY, b, 1)
            self.ui.syn()
        if acao in ("sobe", "clique"):
            self._apertados.discard(qual)
            self.ui.write(e.EV_KEY, b, 0)
            self.ui.syn()

    def rolar_fino(self, hx, hy):
        self._mouse(self._rolar_fino, hx, hy)

    def _rolar_fino(self, hx, hy):
        """Rolagem suave (celular com 2 dedos): unidades de 1/120 de "dente" da roda. Os apps
        com roda de alta resolução rolam pixel a pixel; os outros recebem o dente inteiro quando
        a soma passa de 120."""
        if not self.ui:
            return
        e = self.e
        for i, (v, fino, dente) in enumerate(((hy, e.REL_WHEEL_HI_RES, e.REL_WHEEL),
                                              (hx, e.REL_HWHEEL_HI_RES, e.REL_HWHEEL))):
            v = int(v)
            if not v:
                continue
            self.ui.write(e.EV_REL, fino, v)
            self._roda[i] += v
            n = int(self._roda[i] / 120)
            if n:
                self.ui.write(e.EV_REL, dente, n)
                self._roda[i] -= n * 120
        self.ui.syn()

    def rolar(self, dx, dy):
        self._mouse(self._rolar, dx, dy)

    def _rolar(self, dx, dy):
        if not self.ui:
            return
        e = self.e
        if dy:
            self.ui.write(e.EV_REL, e.REL_WHEEL, int(dy))
            self.ui.write(e.EV_REL, e.REL_WHEEL_HI_RES, int(dy) * 120)
        if dx:
            self.ui.write(e.EV_REL, e.REL_HWHEEL, int(dx))
            self.ui.write(e.EV_REL, e.REL_HWHEEL_HI_RES, int(dx) * 120)
        self.ui.syn()

    def texto(self, s):
        if s:
            self._fila_teclado.put(["simba-digitar", "--", s])

    def _apertar(self, nomes):
        cods = [self.e.ecodes[f"KEY_{n}"] for n in nomes]
        for v, lista in ((1, cods), (0, cods[::-1])):
            for c in lista:
                self.teclas.write(self.e.EV_KEY, c, v)
                self.teclas.syn()
            time.sleep(0.02)

    def tecla(self, k, mods=()):
        direto = teclas_evdev(k, mods) if self.teclas else None
        if direto:
            self._fila_teclado.put(["evdev", direto])
            return
        nome = NOMES_TECLAS.get(k) or NOMES_SIMBOLOS.get(k) or (k if len(k) == 1 else None)
        if not nome:
            return
        args = ["simba-digitar"]
        ms = [MODS[m] for m in mods if m in MODS]
        for m in ms:
            args += ["-M", m]
        args += ["-k", nome]
        for m in reversed(ms):
            args += ["-m", m]
        self._fila_teclado.put(args)

    def tratar(self, msg: dict):
        t = msg.get("t")
        if t == "mover":
            self.mover(msg.get("x", 0), msg.get("y", 0))
        elif t == "botao":
            if "x" in msg:
                self.mover(msg["x"], msg["y"])
            self.botao(msg.get("b", "esq"), msg.get("acao", "clique"))
        elif t == "rolar":
            if "hy" in msg or "hx" in msg:
                self.rolar_fino(msg.get("hx", 0), msg.get("hy", 0))
            else:
                self.rolar(msg.get("dx", 0), msg.get("dy", 0))
        elif t == "texto":
            self.texto(str(msg.get("s", ""))[:2000])
        elif t == "tecla":
            self.tecla(str(msg.get("k", "")), msg.get("mods", []))
