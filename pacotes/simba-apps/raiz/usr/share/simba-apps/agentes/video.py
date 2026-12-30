"""Vídeo (e GIF animado) tocando dentro da conversa e no painel ao lado.

Parado é só uma capa (um quadro tirado pelo ffmpeg); o GTK só abre o vídeo quando a pessoa aperta
o play, para uma conversa cheia deles não pesar. Se este computador não souber tocar o formato,
sobra o botão que abre no programa padrão.
"""
from pathlib import Path
import subprocess
import threading

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gdk, GLib, Gtk  # noqa: E402

import anexos  # noqa: E402
from simba_i18n import t as _t  # noqa: E402

_tocando = None     # um de cada vez: começar outro pausa este


def eh_animado(caminho):
    """GIF com mais de um quadro."""
    gi.require_version("GdkPixbuf", "2.0")
    from gi.repository import GdkPixbuf
    if Path(str(caminho)).suffix.lower() != ".gif":
        return False
    try:
        return not GdkPixbuf.PixbufAnimation.new_from_file(str(caminho)).is_static_image()
    except GLib.Error:
        return False


def medidas(caminho):
    """(largura, altura) do vídeo, já girado como aparece; None se não der para ler."""
    try:
        r = subprocess.run(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
                            "stream=width,height:stream_side_data=rotation", "-of", "default=nw=1", str(caminho)],
                           capture_output=True, text=True, timeout=5)
        d = dict(li.split("=", 1) for li in r.stdout.splitlines() if "=" in li)
        l, a = int(d["width"]), int(d["height"])
        return (a, l) if abs(int(float(d.get("rotation") or 0))) % 180 == 90 else (l, a)
    except (OSError, subprocess.SubprocessError, KeyError, ValueError):
        return None


def _capa(caminho):
    """PNG de um quadro perto do começo (o primeiro costuma ser preto); b"" se não der."""
    for ponto in ("1", "0"):
        try:
            r = subprocess.run(["ffmpeg", "-v", "error", "-ss", ponto, "-i", str(caminho), "-frames:v", "1", "-vf",
                                "scale='min(1280,iw)':-2", "-f", "image2pipe", "-c:v", "png", "-"],
                               capture_output=True, stdin=subprocess.DEVNULL, timeout=15)
        except (OSError, subprocess.SubprocessError):
            return b""
        if r.stdout:
            return r.stdout
    return b""


class QuadroVideo(Gtk.Box):
    """Capa → play → vídeo com barra de tempo e volume. `larg`×`alt` é o teto; None = usa o espaço todo."""

    def __init__(self, arq, larg=None, alt=None, nome=None):
        super().__init__(orientation=Gtk.Orientation.VERTICAL)
        self.add_css_class("video")
        self.set_overflow(Gtk.Overflow.HIDDEN)
        self.arq, self.nome = Path(arq), nome or Path(arq).name
        self.media = None
        self.repete = self.arq.suffix.lower() == ".gif"

        self.foto = Gtk.Picture(can_shrink=True, content_fit=Gtk.ContentFit.CONTAIN)
        self.foto.add_css_class("video-foto")
        self.vazio = None
        palco = Gtk.Overlay(child=self.foto, vexpand=not larg)
        if larg:
            w, h = medidas(self.arq) or (16, 9)
            e = min(larg / w, alt / h)
            w, h = max(int(w * e), 280), max(int(h * e), 90)
            # guarda o lugar já no tamanho certo: a conversa não pula quando a capa chega
            self.vazio = Gdk.Paintable.new_empty(w, h)
            # altura fixa: a área rolável dá só o mínimo; a largura encolhe com a janela
            self.foto.set_size_request(280, h)
            self.foto.set_paintable(self.vazio)
            self.set_halign(Gtk.Align.START)
        else:
            self.foto.set_vexpand(True)
        toque = Gtk.GestureClick()
        toque.connect("released", lambda *_: self.alternar())
        self.foto.add_controller(toque)
        self.foto.set_cursor(Gdk.Cursor.new_from_name("pointer"))
        self.botao = Gtk.Button(icon_name="media-playback-start-symbolic", halign=Gtk.Align.CENTER,
                                valign=Gtk.Align.CENTER, tooltip_text=f"{_t('Reproduzir')}: {self.nome}")
        self.botao.add_css_class("video-play")
        self.botao.connect("clicked", lambda _b: self.alternar())
        palco.add_overlay(self.botao)
        self.append(Adw.Clamp(child=palco, maximum_size=w, tightening_threshold=w) if larg else palco)

        barra = Gtk.Box(spacing=4)
        barra.add_css_class("video-barra")
        self.aviso = Gtk.Label(xalign=0, hexpand=True, ellipsize=3, label=self.nome)
        self.aviso.add_css_class("video-aviso")
        barra.append(self.aviso)
        self.controles = Gtk.MediaControls(hexpand=True, visible=False)
        barra.append(self.controles)
        abrir = Gtk.Button(icon_name="window-new-symbolic", tooltip_text=_t("Abrir no player"))
        abrir.add_css_class("flat")
        abrir.connect("clicked", lambda _b: self.abrir_fora())
        self.btn_abrir = abrir
        barra.append(abrir)
        self.append(barra)
        self.connect("unmap", lambda _w: self.pausar())     # trocou de conversa: não toca escondido
        self.connect("unrealize", lambda _w: self.soltar())
        self._pedir_capa()

    def _pedir_capa(self):
        def pronto(dados):
            if dados and self.media is None:
                try:
                    self.foto.set_paintable(Gdk.Texture.new_from_bytes(GLib.Bytes.new(dados)))
                except GLib.Error:
                    pass
            return False
        threading.Thread(target=lambda: GLib.idle_add(pronto, _capa(self.arq)), daemon=True).start()

    # -- tocar
    def alternar(self):
        if self.media is not None and self.media.get_playing():
            self.pausar()
        else:
            self.tocar()

    def tocar(self):
        global _tocando
        if not self.arq.is_file():
            return self._falhou()
        if _tocando is not None and _tocando is not self:
            _tocando.pausar()
        _tocando = self
        if self.media is None:
            m = self.media = Gtk.MediaFile.new_for_filename(str(self.arq))
            m.set_loop(self.repete)
            m.connect("notify::error", lambda *_: self._falhou() if m.get_error() else None)
            m.connect("notify::playing", lambda *_: self._mudou())
            m.connect("notify::prepared", lambda *_: self._preparado())
            self._preparado()
        elif self.media.get_ended():
            self.media.seek(0)
        self.media.play()

    def _preparado(self):
        # a capa só sai quando há quadro para pôr no lugar: sem piscar
        m = self.media
        if m is None or not m.is_prepared() or m.get_error():
            return
        self.foto.set_paintable(m)
        self.controles.set_media_stream(m)
        self._sem_roda(self.controles)
        self.controles.set_visible(True)
        self.aviso.set_visible(False)

    def _sem_roda(self, w):
        """Rolar a conversa com o mouse sobre a barra não pode pular o vídeo nem mexer no volume."""
        for c in list(w.observe_controllers()):
            if isinstance(c, Gtk.EventControllerScroll):
                w.remove_controller(c)
        f = w.get_first_child()
        while f is not None:
            self._sem_roda(f)
            f = f.get_next_sibling()

    def _mudou(self):
        self.botao.set_visible(not (self.media is not None and self.media.get_playing()))

    def pausar(self):
        if self.media is not None and self.media.get_playing():
            self.media.pause()

    def soltar(self):
        """Fecha o arquivo e o som; o próximo play recomeça do zero."""
        global _tocando
        if _tocando is self:
            _tocando = None
        m, self.media = self.media, None
        if m is not None:
            m.pause()
            self.controles.set_media_stream(None)
            self.foto.set_paintable(self.vazio)
            m.clear()

    def _falhou(self):
        self.soltar()
        self._pedir_capa()
        self.botao.set_visible(True)
        self.controles.set_visible(False)
        self.aviso.set_label(_t("Não deu para tocar aqui. Abra no player."))
        self.aviso.set_visible(True)

    def abrir_fora(self):
        self.pausar()
        anexos.abrir(self.arq)
