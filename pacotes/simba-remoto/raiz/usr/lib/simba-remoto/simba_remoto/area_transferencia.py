"""Área de transferência compartilhada (só texto) entre este PC e quem está conectado.

`AreaTransferencia(ao_mudar)`: `ao_mudar(texto)` é chamado (numa thread) quando algo é copiado
aqui; `definir(texto)` coloca o texto que veio do outro lado. O texto que nós mesmos colocamos
não volta (sem eco). Senhas copiadas de gerenciadores de senha não são enviadas.
"""
import base64
import logging
import os
import shutil
import subprocess
import sys
import threading
import time

log = logging.getLogger("simba-remoto.area")
LIMITE = 1_000_000          # caracteres; mais que isso não é "texto copiado"


class _Base:
    def __init__(self, ao_mudar):
        self.ao_mudar = ao_mudar
        self.ultimo = None          # último texto visto/colocado (evita eco e repetição)
        self.ativo = False
        self.desde = 0.0

    def _visto(self, texto):
        if not texto or len(texto) > LIMITE or texto == self.ultimo:
            return
        self.ultimo = texto
        if time.monotonic() - self.desde < 0.8:
            return                  # o que já estava copiado antes da conexão não é enviado
        try:
            self.ao_mudar(texto)
        except Exception as e:
            log.debug("ao_mudar: %s", e)


class _Wayland(_Base):
    """wl-paste --watch (protocolo data-control: funciona sem a janela ter foco)."""
    # cada mudança vira uma linha em base64; CLIPBOARD_STATE=sensitive = senha de um gerenciador
    _CMD = ('if [ "$CLIPBOARD_STATE" = data ]; then base64 -w0 | head -c 1400000; '
            'else cat >/dev/null; fi; echo')

    def iniciar(self):
        if self.ativo or not shutil.which("wl-paste"):
            return
        self.ativo = True
        self.desde = time.monotonic()
        try:
            self.proc = subprocess.Popen(
                ["wl-paste", "--no-newline", "--type", "text", "--watch", "sh", "-c", self._CMD],
                stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL)
        except OSError as e:
            log.info("área de transferência indisponível: %s", e)
            self.ativo = False
            return
        threading.Thread(target=self._ler, args=(self.proc,), daemon=True).start()

    def _ler(self, proc):
        for linha in proc.stdout:
            linha = linha.strip()
            if not linha:
                continue
            try:
                self._visto(base64.b64decode(linha).decode("utf-8"))
            except Exception:
                pass

    def parar(self):
        self.ativo = False
        p = getattr(self, "proc", None)
        if p and p.poll() is None:
            p.terminate()
        self.proc = None

    def definir(self, texto):
        if not texto or len(texto) > LIMITE or not shutil.which("wl-copy"):
            return
        self.ultimo = texto
        try:
            subprocess.run(["wl-copy", "--type", "text/plain;charset=utf-8"], input=texto.encode("utf-8"),
                           timeout=5, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        except Exception as e:
            log.debug("wl-copy: %s", e)


class _Windows(_Base):
    """Vigia o número de sequência da área de transferência (barato) e lê CF_UNICODETEXT."""
    CF_UNICODETEXT = 13

    def __init__(self, ao_mudar):
        super().__init__(ao_mudar)
        import ctypes
        from ctypes import wintypes as w
        self.c = ctypes
        u, k = ctypes.windll.user32, ctypes.windll.kernel32
        u.OpenClipboard.argtypes = [w.HWND]
        u.GetClipboardData.restype = w.HANDLE
        u.GetClipboardData.argtypes = [w.UINT]
        u.SetClipboardData.restype = w.HANDLE
        u.SetClipboardData.argtypes = [w.UINT, w.HANDLE]
        u.IsClipboardFormatAvailable.argtypes = [w.UINT]
        u.RegisterClipboardFormatW.argtypes = [w.LPCWSTR]
        u.RegisterClipboardFormatW.restype = w.UINT
        u.GetClipboardSequenceNumber.restype = w.DWORD
        k.GlobalLock.restype = ctypes.c_void_p
        k.GlobalLock.argtypes = [w.HGLOBAL]
        k.GlobalUnlock.argtypes = [w.HGLOBAL]
        k.GlobalAlloc.restype = w.HGLOBAL
        k.GlobalAlloc.argtypes = [w.UINT, ctypes.c_size_t]
        k.GlobalFree.argtypes = [w.HGLOBAL]
        self.u, self.k = u, k
        # gerenciadores de senha marcam o que não deve ser espalhado
        self.privado = [u.RegisterClipboardFormatW(n) for n in
                        ("ExcludeClipboardContentFromMonitorProcessing", "CanUploadToCloudClipboard")]

    def _abrir(self):
        for _ in range(10):
            if self.u.OpenClipboard(None):
                return True
            time.sleep(0.03)
        return False

    def _ler(self):
        if not self._abrir():
            return None
        try:
            if self.u.IsClipboardFormatAvailable(self.privado[0]):
                return None
            h = self.u.GetClipboardData(self.CF_UNICODETEXT)
            if not h:
                return None
            p = self.k.GlobalLock(h)
            if not p:
                return None
            try:
                return self.c.wstring_at(p)
            finally:
                self.k.GlobalUnlock(h)
        finally:
            self.u.CloseClipboard()

    def _vigiar(self):
        seq = None
        while self.ativo:
            n = self.u.GetClipboardSequenceNumber()
            if n != seq:
                seq = n
                try:
                    t = self._ler()
                except Exception as e:
                    log.debug("ler área: %s", e)
                    t = None
                if t:
                    self._visto(t)
            time.sleep(0.4)

    def iniciar(self):
        if self.ativo:
            return
        self.ativo = True
        self.desde = time.monotonic()
        threading.Thread(target=self._vigiar, daemon=True).start()

    def parar(self):
        self.ativo = False

    def definir(self, texto):
        if not texto or len(texto) > LIMITE:
            return
        self.ultimo = texto
        dados = (texto + "\0").encode("utf-16-le")
        if not self._abrir():
            return
        try:
            self.u.EmptyClipboard()
            h = self.k.GlobalAlloc(0x0002, len(dados))     # GMEM_MOVEABLE
            p = self.k.GlobalLock(h)
            self.c.memmove(p, dados, len(dados))
            self.k.GlobalUnlock(h)
            if not self.u.SetClipboardData(self.CF_UNICODETEXT, h):
                self.k.GlobalFree(h)
        finally:
            self.u.CloseClipboard()


class _Nada(_Base):
    def iniciar(self):
        pass

    def parar(self):
        pass

    def definir(self, texto):
        pass


def AreaTransferencia(ao_mudar):
    if os.environ.get("SIMBA_REMOTO_TELA_TESTE") and not os.environ.get("SIMBA_REMOTO_AREA_TESTE"):
        return _Nada(ao_mudar)      # testes: não mexe na área de transferência de verdade
    if sys.platform == "win32":
        return _Windows(ao_mudar)
    if os.environ.get("WAYLAND_DISPLAY"):
        return _Wayland(ao_mudar)
    return _Nada(ao_mudar)
