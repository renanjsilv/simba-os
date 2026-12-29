"""Windows: instalar o próprio executável (opcional). Copia para Arquivos de Programas (pede a permissão de
administrador) ou, sem ela, para a pasta de programas da pessoa; cria os atalhos e aparece em Aplicativos
instalados, de onde também se desinstala.

A parte de administrador é o próprio .exe chamado com --instalar-arquivos/--remover-arquivos: só mexe na pasta
fixa do programa e no registro. Atalhos e "iniciar com o Windows" ficam com o processo da pessoa."""
import ctypes
from ctypes import wintypes as W
import logging
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time
import winreg

from .config import CONFIG

log = logging.getLogger("simba-remoto")
NOME, EXE = "Simba Remoto", "SimbaRemoto.exe"
CHAVE = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\SimbaRemoto"
DECIDIDO = CONFIG / "instalar-decidido"            # já respondeu à pergunta da 1ª abertura
CANCELADO = 1223                                    # ERROR_CANCELLED: recusou a permissão


def _versao():
    from .versao import VERSAO
    return VERSAO


# ------------------------------------------------------------------ onde
def pasta(todos):
    if todos:
        return Path(os.environ.get("ProgramW6432") or os.environ.get("ProgramFiles") or r"C:\Program Files") / NOME
    return Path(os.environ["LOCALAPPDATA"]) / "Programs" / NOME


def _raiz(todos):
    return winreg.HKEY_LOCAL_MACHINE if todos else winreg.HKEY_CURRENT_USER


def existente():
    """(todos, versão) da instalação que há neste computador, ou None."""
    for todos in (True, False):
        try:
            with winreg.OpenKey(_raiz(todos), CHAVE, 0, winreg.KEY_READ | winreg.KEY_WOW64_64KEY) as k:
                v = winreg.QueryValueEx(k, "DisplayVersion")[0]
            if (pasta(todos) / EXE).is_file():
                return todos, v
        except OSError:
            continue
    return None


def rodando_instalado():
    aqui = os.path.normcase(os.path.dirname(os.path.abspath(sys.executable)))
    return any(aqui == os.path.normcase(str(pasta(t))) for t in (True, False))


def disponivel():
    """Dá para oferecer a instalação? (só o .exe avulso; a versão da loja e a instalada não)"""
    return bool(getattr(sys, "frozen", False)) and not rodando_instalado() and "WindowsApps" not in sys.executable


def perguntar():
    return disponivel() and not DECIDIDO.exists() and not existente()


def decidir():
    try:
        CONFIG.mkdir(parents=True, exist_ok=True)
        DECIDIDO.write_text("1")
    except OSError:
        pass


def _numeros(v):
    return [int(x) for x in str(v).split(".") if x.isdigit()]


# ------------------------------------------------------------------ Windows
class _EXECUTAR(ctypes.Structure):
    _fields_ = [("cbSize", W.DWORD), ("fMask", W.ULONG), ("hwnd", W.HWND), ("lpVerb", W.LPCWSTR),
                ("lpFile", W.LPCWSTR), ("lpParameters", W.LPCWSTR), ("lpDirectory", W.LPCWSTR), ("nShow", ctypes.c_int),
                ("hInstApp", W.HINSTANCE), ("lpIDList", W.LPVOID), ("lpClass", W.LPCWSTR), ("hkeyClass", W.HKEY),
                ("dwHotKey", W.DWORD), ("hIcon", W.HANDLE), ("hProcess", W.HANDLE)]


def _como_administrador(argumento):
    """Roda este .exe com permissão de administrador e espera. Devolve 0 se deu certo."""
    s = ctypes.WinDLL("shell32", use_last_error=True)
    k = ctypes.WinDLL("kernel32")
    s.ShellExecuteExW.argtypes = [ctypes.POINTER(_EXECUTAR)]
    k.WaitForSingleObject.argtypes = [W.HANDLE, W.DWORD]
    k.GetExitCodeProcess.argtypes = [W.HANDLE, ctypes.POINTER(W.DWORD)]
    k.CloseHandle.argtypes = [W.HANDLE]
    i = _EXECUTAR()
    i.cbSize, i.fMask, i.nShow = ctypes.sizeof(i), 0x40 | 0x100, 0          # NOCLOSEPROCESS | NOASYNC, escondido
    i.lpVerb, i.lpFile, i.lpParameters = "runas", sys.executable, argumento
    if not s.ShellExecuteExW(ctypes.byref(i)):
        return ctypes.get_last_error() or 1
    if not i.hProcess:
        return 1
    k.WaitForSingleObject(i.hProcess, 180_000)
    cod = W.DWORD(1)
    k.GetExitCodeProcess(i.hProcess, ctypes.byref(cod))
    k.CloseHandle(i.hProcess)
    return cod.value


class _GUID(ctypes.Structure):
    _fields_ = [("b", ctypes.c_ubyte * 16)]

    def __init__(self, texto):
        import uuid
        super().__init__((ctypes.c_ubyte * 16)(*uuid.UUID(texto).bytes_le))


AREA_DE_TRABALHO, MENU_INICIAR = "B4BFCC3A-DB2C-424C-B029-7FE99A87C641", "A77F5D77-2E2B-44C3-A6A2-ABA601054A51"


def _pasta_conhecida(qual):
    """A pasta de verdade, mesmo quando o OneDrive a mudou de lugar."""
    s, o = ctypes.WinDLL("shell32"), ctypes.WinDLL("ole32")
    s.SHGetKnownFolderPath.argtypes = [ctypes.POINTER(_GUID), W.DWORD, W.HANDLE, ctypes.POINTER(ctypes.c_void_p)]
    o.CoTaskMemFree.argtypes = [ctypes.c_void_p]
    p = ctypes.c_void_p()
    if s.SHGetKnownFolderPath(ctypes.byref(_GUID(qual)), 0, None, ctypes.byref(p)) != 0:
        raise OSError("pasta não encontrada")
    try:
        return Path(ctypes.wstring_at(p.value))
    finally:
        o.CoTaskMemFree(p)


def _metodo(obj, indice, *tipos):
    tabela = ctypes.cast(ctypes.cast(obj, ctypes.POINTER(ctypes.c_void_p))[0], ctypes.POINTER(ctypes.c_void_p))
    f = ctypes.WINFUNCTYPE(ctypes.c_long, ctypes.c_void_p, *tipos)(tabela[indice])

    def chamar(*a):
        r = f(obj, *a)
        if r < 0:
            raise OSError(f"atalho: 0x{r & 0xFFFFFFFF:08x}")
    return chamar


def _atalho(onde, alvo, args="", icone=None):
    """Cria o .lnk pela interface do próprio Windows (IShellLinkW + IPersistFile)."""
    o = ctypes.WinDLL("ole32")
    o.CoCreateInstance.argtypes = [ctypes.POINTER(_GUID), W.LPVOID, W.DWORD, ctypes.POINTER(_GUID),
                                   ctypes.POINTER(ctypes.c_void_p)]
    o.CoInitializeEx.argtypes = [W.LPVOID, W.DWORD]
    iniciou = o.CoInitializeEx(None, 2) >= 0
    link, arq = ctypes.c_void_p(), ctypes.c_void_p()
    try:
        r = o.CoCreateInstance(ctypes.byref(_GUID("00021401-0000-0000-C000-000000000046")), None, 1,
                               ctypes.byref(_GUID("000214F9-0000-0000-C000-000000000046")), ctypes.byref(link))
        if r < 0:
            raise OSError(f"atalho: 0x{r & 0xFFFFFFFF:08x}")
        _metodo(link, 20, W.LPCWSTR)(str(alvo))                              # SetPath
        _metodo(link, 9, W.LPCWSTR)(str(alvo.parent))                        # SetWorkingDirectory
        if args:
            _metodo(link, 11, W.LPCWSTR)(args)                               # SetArguments
        _metodo(link, 7, W.LPCWSTR)("Acesse seus computadores de qualquer lugar")
        _metodo(link, 17, W.LPCWSTR, ctypes.c_int)(icone or str(alvo), 0)    # SetIconLocation
        _metodo(link, 0, ctypes.POINTER(_GUID), ctypes.POINTER(ctypes.c_void_p))(
            ctypes.byref(_GUID("0000010B-0000-0000-C000-000000000046")), ctypes.byref(arq))
        onde.parent.mkdir(parents=True, exist_ok=True)
        _metodo(arq, 6, W.LPCWSTR, W.BOOL)(str(onde), True)                  # IPersistFile::Save
    finally:
        for x in (arq, link):
            if x.value:
                _metodo(x, 2)()                                              # Release
        if iniciou:
            o.CoUninitialize()


def _atalhos():
    r = []
    for qual in (AREA_DE_TRABALHO, MENU_INICIAR):
        try:
            r.append(_pasta_conhecida(qual) / f"{NOME}.lnk")
        except OSError as e:
            log.info("atalhos: %s", e)
    return r


# ------------------------------------------------------------------ instalar
def _por_no_lugar(destino, tentativas):
    """Este .exe passa a ser `destino`, mesmo que o antigo ainda esteja terminando de fechar."""
    novo = destino.with_suffix(".novo")
    shutil.copyfile(sys.executable, novo)
    for _ in range(tentativas):
        try:
            os.replace(novo, destino)
            return
        except OSError:
            time.sleep(0.25)
    # ainda aberto: um .exe em uso não pode ser trocado, mas pode mudar de nome
    os.replace(destino, destino.with_name(f"{int(time.time())}.antigo"))
    os.replace(novo, destino)


def _copiar(todos):
    """Copia o .exe e registra o programa (com permissão de administrador se for para todos)."""
    destino = pasta(todos) / EXE
    destino.parent.mkdir(parents=True, exist_ok=True)
    for velho in destino.parent.glob("*.antigo"):
        try:
            velho.unlink()
        except OSError:
            pass
    _por_no_lugar(destino, 8)
    with winreg.CreateKeyEx(_raiz(todos), CHAVE, 0, winreg.KEY_WRITE | winreg.KEY_WOW64_64KEY) as k:
        for n, v in (("DisplayName", NOME), ("DisplayVersion", _versao()), ("Publisher", "Simba OS"),
                     ("DisplayIcon", str(destino)), ("InstallLocation", str(destino.parent)),
                     ("UninstallString", f'"{destino}" --desinstalar'), ("URLInfoAbout", "https://simba-os.pages.dev")):
            winreg.SetValueEx(k, n, 0, winreg.REG_SZ, v)
        for n, v in (("NoModify", 1), ("NoRepair", 1), ("EstimatedSize", destino.stat().st_size // 1024)):
            winreg.SetValueEx(k, n, 0, winreg.REG_DWORD, v)


def instalar(todos=True, area_de_trabalho=True):
    """Instala e devolve o caminho do programa instalado. PermissionError se a permissão foi recusada."""
    if todos:
        cod = _como_administrador("--instalar-arquivos")
        if cod == CANCELADO:
            raise PermissionError("permissão recusada")
        if cod:
            raise OSError(f"não foi possível copiar os arquivos (código {cod})")
    else:
        _copiar(False)
    alvo = pasta(todos) / EXE
    if not alvo.is_file():
        raise OSError("o arquivo instalado não apareceu")
    for a in _atalhos():
        if a.parent == _pasta_conhecida(AREA_DE_TRABALHO) and not area_de_trabalho:
            continue
        try:
            _atalho(a, alvo)
        except OSError as e:
            log.warning("atalho %s: %s", a.name, e)
    decidir()
    log.info("instalado em %s", alvo)
    return alvo


def _abrir_exe(exe, *args):
    """Abre outro .exe nosso, independente deste. O Windows passa adiante a pasta de bibliotecas do processo: sem
    limpar, o outro usaria as nossas, em pasta temporária, e este ficaria preso sem conseguir apagá-la ao sair."""
    k = ctypes.WinDLL("kernel32")
    k.SetDllDirectoryW.argtypes = [W.LPCWSTR]
    k.SetDllDirectoryW(None)
    try:
        amb = dict(os.environ, PYINSTALLER_RESET_ENVIRONMENT="1")
        subprocess.Popen([str(exe), *args], env=amb, cwd=str(Path(exe).parent), close_fds=True)
    finally:
        k.SetDllDirectoryW(getattr(sys, "_MEIPASS", None))


def abrir_instalado(alvo):
    """Abre o programa instalado; ele espera este processo sair (só um Simba Remoto por vez)."""
    _abrir_exe(alvo, f"--aguardar={os.getpid()}")


# ------------------------------------------------------------------ atualizar
def precisa_permissao():
    """Instalado em Arquivos de Programas: só um administrador troca o programa."""
    return os.path.normcase(os.path.dirname(os.path.abspath(sys.executable))) == os.path.normcase(str(pasta(True)))


def aplicar_atualizacao(exe, *como):
    """Abre o .exe novo, já conferido, para ele tomar o lugar deste. Quem chama encerra o programa em seguida."""
    _abrir_exe(exe, f"--atualizar={os.path.abspath(sys.executable)}", f"--aguardar={os.getpid()}", *como)


def _tomar_o_lugar(alvo, args):
    aqui = os.path.normcase(str(alvo.parent))
    try:
        if aqui == os.path.normcase(str(pasta(True))):
            cod = _como_administrador("--instalar-arquivos")
            if cod:
                raise OSError(f"código {cod}")
        elif aqui == os.path.normcase(str(pasta(False))):
            _copiar(False)
        else:                                            # usado sem instalar: troca o arquivo onde ele está
            _por_no_lugar(alvo, 40)
        log.info("atualizado para %s", _versao())
    except OSError as e:
        log.warning("atualização: %s", e)                # a antiga continua lá e abre de novo
    if "--nao-abrir" not in args:
        _abrir_exe(alvo, f"--aguardar={os.getpid()}", *(a for a in args if a == "--segundo-plano"))


# ------------------------------------------------------------------ desinstalar
def _apagar_depois(todos):
    """O .exe não apaga a si mesmo: um cmd espera ele fechar e tira os arquivos e a pasta."""
    try:
        winreg.DeleteKeyEx(_raiz(todos), CHAVE, winreg.KEY_WOW64_64KEY, 0)
    except OSError:
        pass
    p = pasta(todos)
    sistema = Path(os.environ.get("SystemRoot", r"C:\Windows")) / "System32"
    linha = (f'"{sistema / "cmd.exe"}" /d /s /c "for /l %i in (1,1,60) do @if exist "{p}" '
             f'(del /q "{p / EXE}" "{p}\\*.antigo" "{p}\\*.novo" & rmdir "{p}" & "{sistema / "ping.exe"}" -n 2 127.0.0.1)"')
    subprocess.Popen(linha, cwd=str(sistema), creationflags=0x08000000, stdin=subprocess.DEVNULL,
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)          # CREATE_NO_WINDOW


def _mensagem(texto, tipo):
    return ctypes.windll.user32.MessageBoxW(None, texto, NOME, tipo | 0x10000)      # MB_SETFOREGROUND


def desinstalar():
    ha = existente()
    if not ha:
        _mensagem("O Simba Remoto não está instalado neste computador.", 0x40)
        return
    if _mensagem("Desinstalar o Simba Remoto?\n\nSeu endereço, sua senha e os computadores recentes continuam "
                 "guardados, caso você instale de novo.", 0x24) != 6:               # Sim/Não
        return
    from .bandeja_windows import pedir_para_sair
    pedir_para_sair()
    if ha[0]:
        cod = _como_administrador("--remover-arquivos")
        if cod:
            if cod != CANCELADO:
                _mensagem(f"Não foi possível desinstalar (código {cod}).", 0x10)
            return
    else:
        _apagar_depois(False)
    for a in _atalhos():
        a.unlink(missing_ok=True)
    try:
        from .pasta_windows import desfazer
        desfazer()
    except Exception:
        log.exception("pasta do Explorador")
    from . import inicio
    try:
        if inicio.ligado():
            inicio.definir(False)
        inicio.DECIDIDO.unlink(missing_ok=True)
        DECIDIDO.unlink(missing_ok=True)
    except OSError:
        pass
    _mensagem("O Simba Remoto foi desinstalado.", 0x40)


# ------------------------------------------------------------------ início do programa
def _aguardar(pid):
    k = ctypes.WinDLL("kernel32")
    k.OpenProcess.restype = W.HANDLE
    k.WaitForSingleObject.argtypes = [W.HANDLE, W.DWORD]
    h = k.OpenProcess(0x100000, False, pid)              # SYNCHRONIZE
    if h:
        k.WaitForSingleObject(h, 20_000)


def ao_iniciar(args, segundo_plano=False):
    """Trata os pedidos de instalação na linha de comando. True = este processo já fez o que devia."""
    if not getattr(sys, "frozen", False):
        return False
    if "--instalar-arquivos" in args or "--remover-arquivos" in args:
        try:
            _copiar(True) if "--instalar-arquivos" in args else _apagar_depois(True)
        except Exception:
            log.exception("instalação")
            sys.exit(2)
        return True
    if "--desinstalar" in args:
        desinstalar()
        return True
    for a in args:
        if a.startswith("--aguardar=") and a[11:].isdigit():
            _aguardar(int(a[11:]))
    for a in args:
        if a.startswith("--atualizar="):
            _tomar_o_lugar(Path(a[12:]), args)
            return True
    if rodando_instalado():
        from . import inicio                             # o "iniciar com o Windows" passa a apontar para cá
        if inicio.ligado():
            try:
                inicio.definir(True)
            except OSError:
                pass
        return False
    ha = existente()
    if ha and disponivel() and not segundo_plano and _numeros(_versao()) > _numeros(ha[1]):
        if _mensagem(f"O Simba Remoto {ha[1]} está instalado neste computador.\n\n"
                     f"Atualizar para a versão {_versao()}?", 0x24) == 6:
            from .bandeja_windows import pedir_para_sair
            pedir_para_sair()
            try:
                alvo = instalar(ha[0], any(a.is_file() for a in _atalhos()[:1]))
            except PermissionError:
                return False
            except OSError as e:
                _mensagem(f"Não foi possível atualizar: {e}", 0x10)
                return False
            abrir_instalado(alvo)
            return True
    return False
