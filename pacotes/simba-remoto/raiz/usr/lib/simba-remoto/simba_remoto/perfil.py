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
from pathlib import Path

log = logging.getLogger("simba-remoto.perfil")

LADO_FOTO = 96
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
    """Foto da conta do Windows: o registro aponta os arquivos ImageNNN (JPG) do usuário."""
    try:
        import winreg
        import ctypes
        from ctypes import wintypes
        # SID do usuário atual
        tok = wintypes.HANDLE()
        adv = ctypes.windll.advapi32
        k32 = ctypes.windll.kernel32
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
        with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, chave) as k:
            for nome in ("Image192", "Image240", "Image448", "Image208", "Image96", "Image424"):
                try:
                    caminho, _ = winreg.QueryValueEx(k, nome)
                    if caminho and os.path.isfile(caminho):
                        return Path(caminho).read_bytes()
                except OSError:
                    continue
    except Exception as e:
        log.debug("foto do Windows: %s", e)
    # sem foto própria: a pasta de fotos da conta (copiadas pelo Windows)
    try:
        pasta = Path(os.environ.get("APPDATA", "")) / "Microsoft" / "Windows" / "AccountPictures"
        for f in sorted(pasta.glob("*.jpg")) + sorted(pasta.glob("*.png")):
            return f.read_bytes()
    except OSError:
        pass
    return None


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


def foto_conta():
    if "foto" not in _cache:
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
