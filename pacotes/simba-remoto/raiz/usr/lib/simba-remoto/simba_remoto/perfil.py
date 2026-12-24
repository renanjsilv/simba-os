"""Nome e foto da conta de quem está neste computador (Simba OS, outro Linux ou Windows).

Vai no início da conexão: quem pede acesso manda o seu (o PC mostra no pedido) e o PC manda o
do dono (o outro lado mostra enquanto espera o aceite). A foto viaja como PNG pequeno (96 px),
que o GTK, o Tk e o Flutter desenham sem bibliotecas extras.
"""
import base64
import getpass
import io
import logging
import os
import socket
import sys
import threading
from pathlib import Path

log = logging.getLogger("simba-remoto.perfil")

LADO_FOTO = 96
EXT_FOTO = (".jpg", ".jpeg", ".png", ".bmp")
MAX_FOTO = 48_000          # bytes do PNG; acima disso a foto não vai (cabe folgado numa mensagem)


def sistema():
    if sys.platform == "win32":
        return "windows"
    try:
        if Path("/usr/share/simba").is_dir():
            return "simba"
    except OSError:
        pass
    return "linux"


def nome_aparelho():
    try:
        return socket.gethostname()[:40]
    except OSError:
        return ""


# ------------------------------------------------------------------ nome
def _nome_windows():
    try:
        import ctypes
        tam = ctypes.c_ulong(0)
        secur = ctypes.windll.secur32
        secur.GetUserNameExW(3, None, ctypes.byref(tam))          # 3 = NameDisplay ("Nome Sobrenome")
        if tam.value:
            buf = ctypes.create_unicode_buffer(tam.value)
            if secur.GetUserNameExW(3, buf, ctypes.byref(tam)) and buf.value.strip():
                return buf.value.strip()
    except Exception:
        pass
    return ""


def _nome_linux():
    usuario = getpass.getuser()
    # Simba OS: nome da conta publicado para a tela de entrada (simba-usuarios publicar)
    try:
        n = Path(f"/var/lib/simba/entrada/{usuario}.nome").read_text().strip()
        if n:
            return n
    except OSError:
        pass
    try:
        import pwd
        n = pwd.getpwnam(usuario).pw_gecos.split(",")[0].strip()
        if n:
            return n
    except Exception:
        pass
    return ""


def nome_pessoa():
    n = _nome_windows() if sys.platform == "win32" else _nome_linux()
    if not n:
        try:
            n = getpass.getuser().replace(".", " ").replace("_", " ").title()
        except Exception:
            n = ""
    return n[:60]


# ------------------------------------------------------------------ foto
def _foto_windows():
    """Foto da conta do Windows. O registro (simba-remoto.log) diz de onde veio, para dar para diagnosticar."""
    global motivo
    vistos = []
    for origem, ler in (("conta", _foto_registro), ("pasta de fotos", _foto_pasta), ("perfil do Windows", _foto_winrt),
                        ("sistema", _foto_shell)):
        try:
            b = ler()
            if b and reduzir(b):
                log.info("foto do Windows: %s", origem)
                motivo = ""
                return b
            vistos.append(f"{origem}: " + ("imagem que não abre" if b else "nada"))
        except Exception as e:
            vistos.append(f"{origem}: {type(e).__name__} {str(e)[:60]}")
    motivo = "O Windows não entregou a foto desta conta (" + "; ".join(vistos) + "). Escolha uma ao lado."
    log.info("foto do Windows: %s", motivo)
    return None


def _no_wine():
    import ctypes
    return hasattr(ctypes.windll.ntdll, "wine_get_version")


def _padrao(b):
    """É a silhueta que o Windows usa para quem não tem foto?"""
    padroes = Path(os.environ.get("ProgramData", r"C:\ProgramData")) / "Microsoft" / "User Account Pictures"
    return any(_parecidas(b, p.read_bytes()) for p in padroes.glob("*") if p.suffix.lower() in (".bmp", ".png"))


def _foto_winrt():
    """A foto que o menu Iniciar mostra, também em conta da empresa ou da Microsoft (Windows.System.User)."""
    import asyncio
    import winrt.windows.foundation  # noqa: F401
    import winrt.windows.foundation.collections  # noqa: F401
    from winrt.windows.storage.streams import DataReader
    from winrt.windows.system import User, UserPictureSize
    if _no_wine():
        return None

    async def ler():
        for u in list(await User.find_all_async())[:1]:
            ref = await u.get_picture_async(UserPictureSize.SIZE208X208)
            if not ref:
                return None
            fluxo = await ref.open_read_async()
            leitor = DataReader(fluxo)
            n = await leitor.load_async(fluxo.size)
            b = bytearray(n)
            leitor.read_bytes(b)
            return bytes(b)

    async def com_prazo():
        return await asyncio.wait_for(ler(), 5)
    # laço próprio numa thread: quem chama pode já estar dentro de um asyncio
    r = {}

    def rodar():
        try:
            r["b"] = asyncio.run(com_prazo())
        except Exception as e:
            r["e"] = e
    t = threading.Thread(target=rodar, daemon=True)
    t.start()
    t.join(7)
    if "e" in r:
        raise r["e"]
    b = r.get("b")
    return None if b and _padrao(b) else b


def _foto_shell():
    """A imagem que o próprio Windows usa para a conta (SHGetUserPicturePath). A silhueta padrão não conta."""
    import ctypes
    if _no_wine():        # no Wine o 261 é outra função e aborta o programa
        return None
    f = ctypes.windll.shell32[261]
    f.argtypes = [ctypes.c_wchar_p, ctypes.c_uint32, ctypes.c_wchar_p, ctypes.c_uint32]
    f.restype = ctypes.c_long
    buf = ctypes.create_unicode_buffer(520)
    if f(None, 0x80000000, buf, 520) != 0 or not os.path.isfile(buf.value):      # 0x80000000 = criar o arquivo
        return None
    b = Path(buf.value).read_bytes()
    return None if _padrao(b) else b


def _parecidas(a, b):
    """Mesma imagem em tamanhos ou formatos diferentes."""
    from PIL import Image

    def miudo(x):
        im = Image.open(io.BytesIO(x)).convert("RGBA")
        fundo = Image.new("RGBA", im.size, (128, 128, 128, 255))
        return Image.alpha_composite(fundo, im).convert("L").resize((12, 12)).tobytes()
    try:
        return sum(abs(x - y) for x, y in zip(miudo(a), miudo(b))) / 144 < 12
    except Exception:
        return False


def _foto_registro():
    """O registro aponta os arquivos ImageNNN do usuário; eles ficam em Public\\AccountPictures."""
    try:
        import winreg
        import ctypes
        from ctypes import wintypes
        # SID do usuário atual
        tok = wintypes.HANDLE()
        adv = ctypes.windll.advapi32
        k32 = ctypes.windll.kernel32
        # sem os tipos, em 64 bits os identificadores eram cortados pela metade e a foto nunca era achada
        k32.GetCurrentProcess.restype = wintypes.HANDLE
        adv.OpenProcessToken.argtypes = [wintypes.HANDLE, wintypes.DWORD, ctypes.POINTER(wintypes.HANDLE)]
        adv.GetTokenInformation.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD,
                                            ctypes.POINTER(wintypes.DWORD)]
        if not adv.OpenProcessToken(k32.GetCurrentProcess(), 0x0008, ctypes.byref(tok)):
            return None
        tam = wintypes.DWORD(0)
        adv.GetTokenInformation(tok, 1, None, 0, ctypes.byref(tam))
        buf = ctypes.create_string_buffer(tam.value)
        if not adv.GetTokenInformation(tok, 1, buf, tam, ctypes.byref(tam)):
            return None
        psid = ctypes.cast(buf, ctypes.POINTER(ctypes.c_void_p))[0]
        texto = ctypes.c_wchar_p()
        if not adv.ConvertSidToStringSidW(ctypes.c_void_p(psid), ctypes.byref(texto)):
            return None
        sid = texto.value
        chave = rf"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users\{sid}"
        try:
            with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, chave) as k:
                for nome in ("Image192", "Image240", "Image448", "Image208", "Image96", "Image424"):
                    try:
                        caminho, _ = winreg.QueryValueEx(k, nome)
                        if caminho and os.path.isfile(caminho):
                            return Path(caminho).read_bytes()
                    except OSError:
                        continue
        except OSError:
            pass
        publica = Path(os.environ.get("PUBLIC", r"C:\Users\Public")) / "AccountPictures" / sid
        fotos = sorted((f for f in publica.glob("*") if f.suffix.lower() in EXT_FOTO), key=lambda f: f.stat().st_size)
        if fotos:
            return fotos[-1].read_bytes()
    except Exception as e:
        log.info("foto do Windows (conta): %s", e)
    return None


def _foto_pasta():
    """A pasta de fotos da conta no perfil (copiadas pelo Windows)."""
    try:
        pasta = Path(os.environ.get("APPDATA", "")) / "Microsoft" / "Windows" / "AccountPictures"
        for f in sorted(pasta.glob("*.jpg")) + sorted(pasta.glob("*.png")):
            return f.read_bytes()
        for f in sorted(pasta.glob("*.accountpicture-ms"), key=lambda f: -f.stat().st_mtime):
            b = _imagem_embutida(f.read_bytes())
            if b:
                return b
    except OSError:
        pass
    return None


def _imagem_embutida(b):
    """A maior imagem dentro de um .accountpicture-ms (guarda a foto em dois tamanhos, JPEG ou PNG)."""
    achadas = []
    for ini, fim in ((b"\xff\xd8\xff", b"\xff\xd9"), (b"\x89PNG\r\n\x1a\n", b"IEND\xaeB`\x82")):
        i = b.find(ini)
        while i >= 0:
            prox = b.find(ini, i + 8)
            f = b.rfind(fim, i, prox if prox > 0 else len(b))
            if f > 0:
                achadas.append(b[i:f + len(fim)])
            i = prox
    return max(achadas, key=len, default=None)


def arquivo_foto():
    from .config import CONFIG
    return CONFIG / "minha-foto.png"


def definir_foto(caminho):
    """Foto escolhida no programa (vale mais que a da conta). None volta para a da conta. Devolve se deu."""
    alvo = arquivo_foto()
    if caminho is None:
        alvo.unlink(missing_ok=True)
    else:
        try:
            b = reduzir(Path(caminho).read_bytes())
        except OSError:
            b = None
        if not b:
            return False
        alvo.parent.mkdir(parents=True, exist_ok=True)
        alvo.write_bytes(b)
    _cache.pop("foto", None)
    return True


def _foto_linux():
    casa = Path.home()
    for f in (casa / ".face", casa / ".local/state/simba/foto.jpg", casa / ".local/state/conta/foto.jpg",
              casa / ".face.icon"):
        try:
            if f.is_file():
                return f.read_bytes()
        except OSError:
            continue
    try:
        f = Path(f"/var/lib/AccountsService/icons/{getpass.getuser()}")
        if f.is_file():
            return f.read_bytes()
    except OSError:
        pass
    return None


def reduzir(dados):
    """Qualquer imagem → PNG quadrado de 96 px (recorte central). None se não der."""
    if not dados:
        return None
    try:
        from PIL import Image
        im = Image.open(io.BytesIO(dados))
        im = im.convert("RGB")
        lado = min(im.size)
        x0, y0 = (im.width - lado) // 2, (im.height - lado) // 2
        im = im.crop((x0, y0, x0 + lado, y0 + lado)).resize((LADO_FOTO, LADO_FOTO), Image.LANCZOS)
        out = io.BytesIO()
        im.save(out, "PNG", optimize=True)
        b = out.getvalue()
        return b if len(b) <= MAX_FOTO else None
    except Exception:
        pass
    try:                                      # Linux sem Pillow: GdkPixbuf
        import gi
        gi.require_version("GdkPixbuf", "2.0")
        from gi.repository import GdkPixbuf, GLib
        ld = GdkPixbuf.PixbufLoader()
        ld.write(dados)
        ld.close()
        pb = ld.get_pixbuf()
        lado = min(pb.get_width(), pb.get_height())
        pb = pb.new_subpixbuf((pb.get_width() - lado) // 2, (pb.get_height() - lado) // 2, lado, lado)
        pb = pb.scale_simple(LADO_FOTO, LADO_FOTO, GdkPixbuf.InterpType.BILINEAR)
        ok, b = pb.save_to_bufferv("png", [], [])
        b = bytes(b)
        return b if ok and len(b) <= MAX_FOTO else None
    except Exception as e:
        log.debug("reduzir foto: %s", e)
    return dados if dados[:8] == b"\x89PNG\r\n\x1a\n" and len(dados) <= MAX_FOTO else None


_cache = {}
_trava = threading.Lock()
motivo = ""                # Windows: por que não há foto (aparece em Nome e foto)


def foto_conta():
    with _trava:
        if "foto" not in _cache:
            try:
                bruto = arquivo_foto().read_bytes()
            except OSError:
                bruto = _foto_windows() if sys.platform == "win32" else _foto_linux()
            _cache["foto"] = reduzir(bruto)
        return _cache["foto"]


def meu_perfil(nome=None):
    """{"t":..., "nome", "so", "ap", "foto"(base64 PNG, opcional)} para mandar ao outro lado."""
    d = {"nome": (nome or nome_pessoa() or nome_aparelho())[:60], "so": sistema(), "ap": nome_aparelho()}
    f = foto_conta()
    if f:
        d["foto"] = base64.b64encode(f).decode()
    return d


def ler_foto(perfil):
    """bytes da foto de um perfil recebido (validado: PNG ou JPEG, tamanho limitado) ou None."""
    try:
        b = base64.b64decode(str(perfil.get("foto") or ""), validate=True)
    except Exception:
        return None
    if len(b) > 200_000 or not (b[:8] == b"\x89PNG\r\n\x1a\n" or b[:3] == b"\xff\xd8\xff"):
        return None
    return b


NOMES_SO = {"windows": "Windows", "simba": "Simba OS", "linux": "Linux", "android": "Android",
            "ios": "iPhone", "mac": "Mac"}


def descricao_aparelho(perfil):
    """'Simba OS · Renan-notebook' (o que aparece embaixo do nome)."""
    so = NOMES_SO.get(str(perfil.get("so", "")).lower(), "")
    ap = str(perfil.get("ap", ""))[:40]
    return " · ".join(x for x in (so, ap) if x)


def iniciais(nome):
    partes = [p for p in str(nome).split() if p[:1].isalnum()]
    if not partes:
        return "?"
    return (partes[0][0] + (partes[-1][0] if len(partes) > 1 else "")).upper()
