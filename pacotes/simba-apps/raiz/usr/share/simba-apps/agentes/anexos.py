"""Imagens e arquivos anexados ao pedido (prints colados, arrastados ou escolhidos).

Prints colados viram PNG em ~/.cache/simba/agentes/anexos (apagados depois de
30 dias). Os agentes recebem os caminhos no texto do pedido: Claude Code, Codex,
Grok e os demais abrem a imagem com a própria ferramenta de leitura.
"""
from datetime import datetime
import os
from pathlib import Path
import re
import subprocess
import time
import uuid

PASTA = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache") / "simba/agentes/anexos"
VALIDADE = 30 * 24 * 3600
EXT_IMAGEM = {".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".svg", ".avif", ".heic"}
EXT_VIDEO = {".mp4", ".webm", ".mkv", ".mov", ".avi", ".m4v", ".ogv", ".mpg", ".mpeg", ".wmv"}
RESULTADO_MAX = 25 * 1024 * 1024
VIDEO_MAX = 500 * 1024 * 1024
_CAMINHO_IMAGEM = re.compile(r"([^\s`\"'()\[\]<>*|]+\.(?:png|jpe?g|webp|gif|bmp|svg|avif|mp4|webm|mkv|mov|avi|m4v|ogv))\b", re.I)


def eh_imagem(caminho):
    return Path(str(caminho)).suffix.lower() in EXT_IMAGEM


def eh_video(caminho):
    return Path(str(caminho)).suffix.lower() in EXT_VIDEO


def abrir(caminho):
    """Abre no programa padrão do sistema (imagens: Simba Fotos).

    Direto pelo GIO, sem o portal: o Gtk.FileLauncher passa pelo portal, que perguntava qual
    programa usar (ou não abria nada) mesmo com o padrão já definido.
    """
    import gi
    gi.require_version("Gdk", "4.0")
    from gi.repository import Gdk, Gio, GLib
    caminho = Path(str(caminho)).expanduser()
    if not caminho.exists():
        return False
    tela = Gdk.Display.get_default()
    try:
        return Gio.AppInfo.launch_default_for_uri(caminho.resolve().as_uri(),
                                                  tela.get_app_launch_context() if tela else None)
    except GLib.Error:
        try:
            subprocess.Popen(["xdg-open", str(caminho)], start_new_session=True, stdin=subprocess.DEVNULL,
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            return True
        except OSError:
            return False


def guardar_resultado(origem, pasta):
    """Copia a imagem ou o vídeo do que foi criado para junto da conversa (a original pode sumir). None se não der."""
    origem = Path(str(origem)).expanduser()
    try:
        teto = VIDEO_MAX if eh_video(origem) else RESULTADO_MAX if eh_imagem(origem) else 0
        if not teto or not origem.is_file() or origem.stat().st_size > teto:
            return None
        pasta.mkdir(parents=True, exist_ok=True, mode=0o700)
        destino = pasta / f"{uuid.uuid4().hex[:8]}{origem.suffix.lower()}"
        # reflink: no Btrfs a cópia de um vídeo grande é instantânea e não ocupa espaço
        subprocess.run(["cp", "--reflink=auto", "--", str(origem), str(destino)], check=True, capture_output=True)
        return destino
    except (OSError, subprocess.SubprocessError):
        return None


def imagens_citadas(texto, base, desde):
    """Imagens e vídeos citados no texto da resposta que nasceram durante ela (mtime ≥ `desde`)."""
    achadas = []
    for m in _CAMINHO_IMAGEM.finditer(str(texto or "")):
        p = Path(m.group(1).removeprefix("file://")).expanduser()
        p = p if p.is_absolute() else Path(base) / p
        try:
            if p not in achadas and p.is_file() and p.stat().st_mtime >= desde - 1:
                achadas.append(p)
        except OSError:
            continue
    return achadas


def novo_caminho(ext="png"):
    PASTA.mkdir(parents=True, exist_ok=True, mode=0o700)
    nome = f"print-{datetime.now():%Y%m%d-%H%M%S}-{uuid.uuid4().hex[:4]}.{ext}"
    return PASTA / nome


def salvar_textura(textura):
    """Grava uma Gdk.Texture (print da área de transferência) e devolve o caminho."""
    destino = novo_caminho("png")
    textura.save_to_png(str(destino))
    os.chmod(destino, 0o600)
    return destino


def miniatura(caminho, largura, altura):
    """Gdk.Texture reduzida (proporção mantida) para mostrar o anexo; None se não abrir."""
    import gi
    gi.require_version("Gdk", "4.0")
    gi.require_version("GdkPixbuf", "2.0")
    from gi.repository import Gdk, GdkPixbuf, GLib
    try:
        pb = GdkPixbuf.Pixbuf.new_from_file_at_scale(str(caminho), largura, altura, True)
        return Gdk.Texture.new_for_pixbuf(pb)
    except GLib.Error:
        return None


def limpar_antigos():
    try:
        limite = time.time() - VALIDADE
        for arq in PASTA.glob("*"):
            if arq.is_file() and arq.stat().st_mtime < limite:
                arq.unlink(missing_ok=True)
    except OSError:
        pass


def texto_para_agente(texto, caminhos):
    """Pedido com os anexos: o agente recebe os caminhos para abrir os arquivos."""
    if not caminhos:
        return texto
    imagens = [c for c in caminhos if eh_imagem(c)]
    outros = [c for c in caminhos if not eh_imagem(c)]
    linhas = []
    if imagens:
        linhas.append("Imagens anexadas pelo usuário (abra e analise cada uma antes de responder):")
        linhas += [f"- {c}" for c in imagens]
    if outros:
        linhas.append("Arquivos anexados pelo usuário:")
        linhas += [f"- {c}" for c in outros]
    anexo = "\n".join(linhas)
    return f"{texto}\n\n{anexo}" if texto else anexo
