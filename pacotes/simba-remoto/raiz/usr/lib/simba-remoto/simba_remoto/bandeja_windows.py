"""Ícone do Simba Remoto na bandeja do Windows (área de notificação), só com ctypes.

Roda numa thread com o próprio laço de mensagens; os cliques viram chamadas em `ao_comando(nome)`,
que o app Tk repassa para a fila de eventos (thread-safe). Também garante uma instância só: a 2ª
abertura acha a janela oculta da bandeja, pede para mostrar o app e sai."""
import ctypes
from ctypes import wintypes as W
import logging
import threading

log = logging.getLogger("simba-remoto")

CLASSE = "SimbaRemotoBandeja"
WM_DESTROY, WM_COMMAND, WM_CLOSE = 0x0002, 0x0111, 0x0010
WM_LBUTTONUP, WM_RBUTTONUP, WM_LBUTTONDBLCLK, WM_CONTEXTMENU = 0x0202, 0x0205, 0x0203, 0x007B
WM_APP = 0x8000
WM_BANDEJA, WM_MOSTRAR, WM_AVISO, WM_SAIR = WM_APP + 1, WM_APP + 2, WM_APP + 3, WM_APP + 4
NIM_ADD, NIM_MODIFY, NIM_DELETE = 0, 1, 2
NIF_MESSAGE, NIF_ICON, NIF_TIP, NIF_INFO = 1, 2, 4, 0x10
NIIF_INFO = 1
MF_STRING, MF_SEPARATOR, MF_CHECKED, MF_GRAYED = 0, 0x800, 0x8, 0x1
TPM_RIGHTBUTTON, TPM_RETURNCMD, TPM_NONOTIFY = 0x2, 0x100, 0x80
IMAGE_ICON, LR_LOADFROMFILE, LR_DEFAULTSIZE = 1, 0x10, 0x40
ERROR_ALREADY_EXISTS = 183
CMD_ABRIR, CMD_COPIAR, CMD_AUTO, CMD_SAIR = 1, 2, 3, 4

LRESULT = ctypes.c_ssize_t
WNDPROC = ctypes.WINFUNCTYPE(LRESULT, W.HWND, W.UINT, W.WPARAM, W.LPARAM)


class WNDCLASSW(ctypes.Structure):
    _fields_ = [("style", W.UINT), ("lpfnWndProc", WNDPROC), ("cbClsExtra", ctypes.c_int),
                ("cbWndExtra", ctypes.c_int), ("hInstance", W.HINSTANCE), ("hIcon", W.HICON),
                ("hCursor", W.HANDLE), ("hbrBackground", W.HBRUSH), ("lpszMenuName", W.LPCWSTR),
                ("lpszClassName", W.LPCWSTR)]


class GUID(ctypes.Structure):
    _fields_ = [("a", ctypes.c_ulong), ("b", ctypes.c_ushort), ("c", ctypes.c_ushort), ("d", ctypes.c_ubyte * 8)]


class NOTIFYICONDATAW(ctypes.Structure):
    _fields_ = [("cbSize", W.DWORD), ("hWnd", W.HWND), ("uID", W.UINT), ("uFlags", W.UINT),
                ("uCallbackMessage", W.UINT), ("hIcon", W.HICON), ("szTip", W.WCHAR * 128),
                ("dwState", W.DWORD), ("dwStateMask", W.DWORD), ("szInfo", W.WCHAR * 256),
                ("uVersion", W.UINT), ("szInfoTitle", W.WCHAR * 64), ("dwInfoFlags", W.DWORD),
                ("guidItem", GUID), ("hBalloonIcon", W.HICON)]


def _api():
    u, s, k = ctypes.windll.user32, ctypes.windll.shell32, ctypes.windll.kernel32
    u.DefWindowProcW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]
    u.DefWindowProcW.restype = LRESULT
    u.CreateWindowExW.argtypes = [W.DWORD, W.LPCWSTR, W.LPCWSTR, W.DWORD, ctypes.c_int, ctypes.c_int,
                                  ctypes.c_int, ctypes.c_int, W.HWND, W.HMENU, W.HINSTANCE, W.LPVOID]
    u.CreateWindowExW.restype = W.HWND
    u.FindWindowW.argtypes = [W.LPCWSTR, W.LPCWSTR]
    u.FindWindowW.restype = W.HWND
    u.PostMessageW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]
    u.LoadImageW.argtypes = [W.HINSTANCE, W.LPCWSTR, W.UINT, ctypes.c_int, ctypes.c_int, W.UINT]
    u.LoadImageW.restype = W.HANDLE
    u.LoadIconW.argtypes = [W.HINSTANCE, W.LPVOID]
    u.LoadIconW.restype = W.HICON
    u.CreatePopupMenu.restype = W.HMENU
    u.AppendMenuW.argtypes = [W.HMENU, W.UINT, ctypes.c_size_t, W.LPCWSTR]
    u.TrackPopupMenu.argtypes = [W.HMENU, W.UINT, ctypes.c_int, ctypes.c_int, ctypes.c_int, W.HWND, W.LPVOID]
    u.DestroyMenu.argtypes = [W.HMENU]
    u.SetForegroundWindow.argtypes = [W.HWND]
    u.DestroyWindow.argtypes = [W.HWND]
    u.RegisterWindowMessageW.argtypes = [W.LPCWSTR]
    u.RegisterWindowMessageW.restype = W.UINT
    s.Shell_NotifyIconW.argtypes = [W.DWORD, ctypes.POINTER(NOTIFYICONDATAW)]
    k.GetModuleHandleW.argtypes = [W.LPCWSTR]
    k.GetModuleHandleW.restype = W.HMODULE
    k.CreateMutexW.argtypes = [W.LPVOID, W.BOOL, W.LPCWSTR]
    k.CreateMutexW.restype = W.HANDLE
    return u, s, k


def ja_aberto():
    """True se outro Simba Remoto já roda nesta sessão (e já pediu a ele para aparecer)."""
    try:
        u, _s, k = _api()
        global _MUTEX
        _MUTEX = k.CreateMutexW(None, False, "Local\\SimbaRemoto")   # vivo enquanto o processo roda
        if ctypes.GetLastError() != ERROR_ALREADY_EXISTS:
            return False
        hwnd = u.FindWindowW(CLASSE, None)
        if hwnd:
            u.PostMessageW(hwnd, WM_MOSTRAR, 0, 0)
        return True
    except Exception:  # noqa: BLE001
        log.exception("instância única")
        return False


def pedir_para_sair(prazo=12):
    """Fecha o Simba Remoto que estiver aberto nesta sessão e espera ele sair."""
    import time
    u, _s, k = _api()
    k.OpenMutexW.argtypes, k.OpenMutexW.restype = [W.DWORD, W.BOOL, W.LPCWSTR], W.HANDLE
    k.CloseHandle.argtypes = [W.HANDLE]
    fim = time.monotonic() + prazo
    while time.monotonic() < fim:
        h = k.OpenMutexW(0x100000, False, "Local\\SimbaRemoto")
        if not h:
            return True
        k.CloseHandle(h)
        hwnd = u.FindWindowW(CLASSE, None)
        if hwnd:
            u.PostMessageW(hwnd, WM_SAIR, 0, 0)
        time.sleep(0.4)
    return False


_MUTEX = None


class Bandeja:
    """`ao_comando(nome)` recebe: "abrir", "copiar", "auto", "sair" (chamado na thread da bandeja)."""

    def __init__(self, icone, ao_comando, rotulo_endereco, auto_ligado):
        self.icone_arq = icone
        self.ao_comando = ao_comando
        self.rotulo_endereco = rotulo_endereco      # função -> texto do item de endereço
        self.auto_ligado = auto_ligado              # função -> bool
        self.hwnd = None
        self.pronta = threading.Event()
        threading.Thread(target=self._rodar, daemon=True, name="bandeja").start()
        self.pronta.wait(5)

    # ------------------------------------------------------------- API (qualquer thread)
    def avisar(self, titulo, texto):
        if self.hwnd:
            self._aviso = (titulo, texto)
            self.u.PostMessageW(self.hwnd, WM_AVISO, 0, 0)

    def fechar(self):
        if self.hwnd:
            self.u.PostMessageW(self.hwnd, WM_CLOSE, 0, 0)

    # ------------------------------------------------------------- thread da bandeja
    def _dados(self, flags=0):
        n = NOTIFYICONDATAW()
        n.cbSize = ctypes.sizeof(NOTIFYICONDATAW)
        n.hWnd = self.hwnd
        n.uID = 1
        n.uFlags = flags
        return n

    def _adicionar(self):
        n = self._dados(NIF_MESSAGE | NIF_ICON | NIF_TIP)
        n.uCallbackMessage = WM_BANDEJA
        n.hIcon = self.hicon
        n.szTip = "Simba Remoto"
        self.s.Shell_NotifyIconW(NIM_ADD, ctypes.byref(n))

    def _menu(self):
        m = self.u.CreatePopupMenu()
        self.u.AppendMenuW(m, MF_STRING, CMD_ABRIR, "Abrir Simba Remoto")
        rot = self.rotulo_endereco()
        self.u.AppendMenuW(m, MF_STRING if rot else MF_GRAYED, CMD_COPIAR, rot or "Endereço: preparando…")
        self.u.AppendMenuW(m, MF_SEPARATOR, 0, None)
        self.u.AppendMenuW(m, MF_STRING | (MF_CHECKED if self.auto_ligado() else 0), CMD_AUTO,
                           "Iniciar junto com o Windows")
        self.u.AppendMenuW(m, MF_STRING, CMD_SAIR, "Sair do Simba Remoto")
        pt = W.POINT()
        self.u.GetCursorPos(ctypes.byref(pt))
        self.u.SetForegroundWindow(self.hwnd)       # sem isso o menu não fecha ao clicar fora
        cmd = self.u.TrackPopupMenu(m, TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY, pt.x, pt.y, 0,
                                    self.hwnd, None)
        self.u.DestroyMenu(m)
        nome = {CMD_ABRIR: "abrir", CMD_COPIAR: "copiar", CMD_AUTO: "auto", CMD_SAIR: "sair"}.get(cmd)
        if nome:
            self.ao_comando(nome)

    def _proc(self, hwnd, msg, wp, lp):
        try:
            if msg == WM_BANDEJA:
                ev = lp & 0xFFFF
                if ev in (WM_LBUTTONUP, WM_LBUTTONDBLCLK):
                    self.ao_comando("abrir")
                elif ev in (WM_RBUTTONUP, WM_CONTEXTMENU):
                    self._menu()
                return 0
            if msg == WM_MOSTRAR:
                self.ao_comando("abrir")
                return 0
            if msg == WM_SAIR:                          # instalação, atualização ou desinstalação
                self.ao_comando("sair")
                return 0
            if msg == WM_AVISO:
                n = self._dados(NIF_INFO)
                n.szInfoTitle, n.szInfo = self._aviso
                n.dwInfoFlags = NIIF_INFO
                self.s.Shell_NotifyIconW(NIM_MODIFY, ctypes.byref(n))
                return 0
            if msg == self.msg_barra_criada:          # o Explorer reiniciou: põe o ícone de volta
                self._adicionar()
                return 0
            if msg == WM_CLOSE:
                self.s.Shell_NotifyIconW(NIM_DELETE, ctypes.byref(self._dados()))
                self.u.DestroyWindow(hwnd)
                return 0
            if msg == WM_DESTROY:
                self.u.PostQuitMessage(0)
                return 0
        except Exception:  # noqa: BLE001
            log.exception("bandeja")
        return self.u.DefWindowProcW(hwnd, msg, wp, lp)

    def _rodar(self):
        try:
            self.u, self.s, k = _api()
            inst = k.GetModuleHandleW(None)
            self._wndproc = WNDPROC(self._proc)      # referência viva: o Windows chama isto
            wc = WNDCLASSW()
            wc.lpfnWndProc = self._wndproc
            wc.hInstance = inst
            wc.lpszClassName = CLASSE
            self.u.RegisterClassW(ctypes.byref(wc))
            self.msg_barra_criada = self.u.RegisterWindowMessageW("TaskbarCreated")
            self.hwnd = self.u.CreateWindowExW(0, CLASSE, "Simba Remoto", 0, 0, 0, 0, 0, None, None, inst, None)
            self.hicon = self.u.LoadImageW(None, self.icone_arq, IMAGE_ICON, 0, 0,
                                           LR_LOADFROMFILE | LR_DEFAULTSIZE) or self.u.LoadIconW(None, 32512)
            self._adicionar()
        except Exception:  # noqa: BLE001
            log.exception("bandeja: não deu para criar o ícone")
            self.hwnd = None
            self.pronta.set()
            return
        self.pronta.set()
        msg = W.MSG()
        while self.u.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            self.u.TranslateMessage(ctypes.byref(msg))
            self.u.DispatchMessageW(ctypes.byref(msg))
        self.hwnd = None
