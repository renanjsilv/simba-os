"""Windows: a tela remota desenhada direto na janela e o mouse lido à parte, fora da thread do Tk.

Pelo Tk cada quadro ocupava a interface por dezenas de ms; a 60 por segundo não sobrava tempo para ler o
mouse, que andava aos saltos."""
import ctypes
import logging
import struct
import threading
import time
from ctypes import wintypes as W

log = logging.getLogger("simba-remoto.tela_windows")
u, g = ctypes.WinDLL("user32"), ctypes.WinDLL("gdi32")
u.GetDC.argtypes, u.GetDC.restype = [W.HWND], W.HDC
u.ReleaseDC.argtypes = [W.HWND, W.HDC]
u.WindowFromPoint.argtypes, u.WindowFromPoint.restype = [W.POINT], W.HWND
u.ScreenToClient.argtypes = [W.HWND, ctypes.POINTER(W.POINT)]
u.GetCursorPos.argtypes = [ctypes.POINTER(W.POINT)]
g.SetDIBitsToDevice.argtypes = [W.HDC, ctypes.c_int, ctypes.c_int, W.DWORD, W.DWORD, ctypes.c_int, ctypes.c_int,
                                W.UINT, W.UINT, ctypes.c_char_p, ctypes.c_char_p, W.UINT]


class Tela:
    """Desenha quadros BGRA numa janela; pode ser chamada de qualquer thread."""

    def __init__(self, hwnd):
        self.hwnd = hwnd
        self.trava = threading.Lock()
        self.ultimo = None

    def desenhar(self, dados, w, h, x, y):
        with self.trava:
            self.ultimo = (dados, w, h)
            dc = u.GetDC(self.hwnd)
            if not dc:
                return False
            try:
                cab = struct.pack("<IiiHHIIiiII", 40, w, -h, 1, 32, 0, 0, 0, 0, 0, 0)
                return g.SetDIBitsToDevice(dc, x, y, w, h, 0, 0, 0, h, dados, cab, 0) > 0
            finally:
                u.ReleaseDC(self.hwnd, dc)


class LeitorMouse:
    """Chama mover(x, y) (pontos da janela) a cada movimento sobre ela, até 125 vezes por segundo."""

    def __init__(self, hwnd, mover):
        self.hwnd, self.mover = hwnd, mover
        self.parado = False
        threading.Thread(target=self._laco, daemon=True, name="leitor-mouse").start()

    def parar(self):
        self.parado = True

    def _laco(self):
        antes, p = None, W.POINT()
        while not self.parado:
            time.sleep(0.008)
            try:
                if not u.GetCursorPos(ctypes.byref(p)) or (p.x, p.y) == antes:
                    continue
                antes = (p.x, p.y)
                if u.WindowFromPoint(p) != self.hwnd:
                    continue
                c = W.POINT(p.x, p.y)
                u.ScreenToClient(self.hwnd, ctypes.byref(c))
                self.mover(c.x, c.y)
            except Exception as e:
                log.debug("mouse: %s", e)
