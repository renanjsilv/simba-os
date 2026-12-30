"""Desenhos animados do app (tela de entrar e boas-vindas), feitos na placa de vídeo pelo GTK.

`Cena` cuida do relógio: só anima enquanto está na tela e respeita "reduzir animações" do sistema
(nesse caso desenha o quadro final, parado). Nunca animar box-shadow/filter por CSS: derruba o GTK."""
import math

import gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, Graphene, Gsk, Gtk, Pango  # noqa: E402

PARADO = 1e6   # "tempo" do quadro final, com as animações desligadas


def suave(x):
    """0→1 desacelerando no fim; fora do intervalo fica nas pontas."""
    x = min(1.0, max(0.0, x))
    return 1 - (1 - x) ** 3


def mola(x):
    """0→1 passando um pouquinho do ponto."""
    x = min(1.0, max(0.0, x))
    return 1 + 2.4 * (x - 1) ** 3 + 1.4 * (x - 1) ** 2


def cor(c, alfa=1.0):
    n = Gdk.RGBA()
    n.red, n.green, n.blue, n.alpha = c.red, c.green, c.blue, c.alpha * min(1.0, max(0.0, alfa))
    return n


def hexa(txt):
    c = Gdk.RGBA()
    c.parse(txt)
    return c


def mistura(a, b, x):
    n = Gdk.RGBA()
    n.red, n.green, n.blue, n.alpha = (p + (q - p) * x for p, q in
                                       zip((a.red, a.green, a.blue, a.alpha), (b.red, b.green, b.blue, b.alpha)))
    return n


class Cena(Gtk.Widget):
    LARGURA, ALTURA = 560, 300     # medidas do desenho; ele se ajusta ao espaço
    MINIMO = 120

    def __init__(self, **k):
        super().__init__(**k)
        self._tick = self._inicio = self._ultimo = 0
        self.t = 0.0
        self.animando = True
        self.connect("map", lambda _w: self.recomecar())
        self.connect("unmap", lambda _w: self._parar())

    # -- relógio
    def recomecar(self):
        self._inicio = 0
        self.t = 0.0
        self._parar()
        if self.animando and self.get_settings().get_property("gtk-enable-animations"):
            self._tick = self.add_tick_callback(self._tique)
        else:
            self.t = PARADO
        self.queue_draw()

    def _parar(self):
        if self._tick:
            self.remove_tick_callback(self._tick)
            self._tick = 0

    def _tique(self, _w, relogio):
        agora = relogio.get_frame_time()
        self._inicio = self._inicio or agora
        if agora - self._ultimo >= 15000:     # no máximo ~60 quadros por segundo
            self._ultimo = agora
            self.t = (agora - self._inicio) / 1e6
            self.queue_draw()
        return True

    # -- tamanho e desenho
    def do_measure(self, orientacao, _outro):
        nat = self.LARGURA if orientacao == Gtk.Orientation.HORIZONTAL else self.ALTURA
        return min(nat, self.MINIMO), nat, -1, -1

    def do_snapshot(self, s):
        larg, alt = self.get_width(), self.get_height()
        if larg <= 0 or alt <= 0:
            return
        e = min(larg / self.LARGURA, alt / self.ALTURA)
        s.save()
        s.translate(Graphene.Point().init((larg - self.LARGURA * e) / 2, (alt - self.ALTURA * e) / 2))
        s.scale(e, e)
        self.desenhar(s, self.t)
        s.restore()

    def desenhar(self, s, t):
        raise NotImplementedError

    # -- peças
    def tema(self, nome, reserva):
        ok, c = self.get_style_context().lookup_color(nome)
        return c if ok else hexa(reserva)

    @property
    def destaque(self):
        return self.tema("accent_bg_color", "#3584e4")

    @property
    def verde(self):
        return self.tema("success_color", "#26a269")

    @property
    def ambar(self):
        return self.tema("warning_color", "#e5a50a")

    @property
    def cartao(self):
        """Fundo opaco dos cartões, um passo acima do fundo da janela."""
        fundo, tinta = self.tema("window_bg_color", "#242424"), self.get_color()
        escuro = tinta.red + tinta.green + tinta.blue > 1.5
        return mistura(fundo, cor(tinta), 0.08) if escuro else hexa("#ffffff")

    @staticmethod
    def forma(x, y, w, h, r):
        f = Gsk.RoundedRect()
        f.init_from_rect(Graphene.Rect().init(x, y, w, h), r)
        return f

    def caixa(self, s, x, y, w, h, r, c, borda=None, grossura=1.0):
        if w <= 0 or h <= 0:
            return
        f = self.forma(x, y, w, h, min(r, w / 2, h / 2))
        if c is not None:
            s.push_rounded_clip(f)
            s.append_color(c, Graphene.Rect().init(x, y, w, h))
            s.pop()
        if borda is not None:
            s.append_border(f, [grossura] * 4, [borda] * 4)

    def sombra(self, s, x, y, w, h, r, forca=1.0):
        s.append_outset_shadow(self.forma(x, y, w, h, r), cor(hexa("#000000"), 0.16 * forca), 0, 5, 0, 16)

    def bola(self, s, x, y, raio, c, borda=None, grossura=1.0):
        self.caixa(s, x - raio, y - raio, 2 * raio, 2 * raio, raio, c, borda, grossura)

    def elipse(self, s, x, y, rx, ry, c, grossura=1.0):
        if rx <= 0 or ry <= 0:
            return
        f, canto = Gsk.RoundedRect(), Graphene.Size().init(rx, ry)
        f.init(Graphene.Rect().init(x - rx, y - ry, 2 * rx, 2 * ry), canto, canto, canto, canto)
        s.append_border(f, [grossura] * 4, [c] * 4)

    def icone(self, s, nome, x, y, tam, c=None):
        """Ícone do tema centrado em (x, y); os simbólicos usam a cor pedida."""
        tema = Gtk.IconTheme.get_for_display(self.get_display())
        p = tema.lookup_icon(nome, None, int(tam), max(1, self.get_scale_factor()), Gtk.TextDirection.NONE, 0)
        s.save()
        s.translate(Graphene.Point().init(x - tam / 2, y - tam / 2))
        if p.is_symbolic():
            p.snapshot_symbolic(s, tam, tam, [c or self.get_color()])
        else:
            p.snapshot(s, tam, tam)
        s.restore()

    def _letras(self, txt, tam, peso):
        lay = self.create_pango_layout(txt)
        d = self.get_pango_context().get_font_description().copy()
        d.set_absolute_size(tam * Pango.SCALE)
        d.set_weight(Pango.Weight(peso))
        lay.set_font_description(d)
        return lay

    def medida(self, txt, tam=13, peso=400):
        return self._letras(txt, tam, peso).get_pixel_size()[0]

    def escrita(self, s, txt, x, y, tam=13, peso=400, c=None, largura=None, centro=False, meio=True):
        """Texto a partir de x (ou centrado nele); `meio`: y é o meio da linha. Devolve a largura."""
        lay = self._letras(txt, tam, peso)
        if largura:
            lay.set_width(int(largura * Pango.SCALE))
            lay.set_ellipsize(Pango.EllipsizeMode.END)
        w, h = lay.get_pixel_size()
        s.save()
        s.translate(Graphene.Point().init(x - w / 2 if centro else x, y - h / 2 if meio else y))
        s.append_layout(lay, c or self.get_color())
        s.restore()
        return w

    def certo(self, s, x, y, raio, x01, c):
        """Marca de certo sendo riscada (x01: 0→1)."""
        pontos = [(-0.42, 0.02), (-0.10, 0.34), (0.46, -0.30)]
        b = Gsk.PathBuilder()
        b.move_to(x + pontos[0][0] * raio, y + pontos[0][1] * raio)
        p1 = min(1.0, x01 / 0.4)
        b.line_to(x + (pontos[0][0] + (pontos[1][0] - pontos[0][0]) * p1) * raio,
                  y + (pontos[0][1] + (pontos[1][1] - pontos[0][1]) * p1) * raio)
        if x01 > 0.4:
            p2 = (x01 - 0.4) / 0.6
            b.line_to(x + (pontos[1][0] + (pontos[2][0] - pontos[1][0]) * p2) * raio,
                      y + (pontos[1][1] + (pontos[2][1] - pontos[1][1]) * p2) * raio)
        tr = Gsk.Stroke.new(raio * 0.2)
        tr.set_line_cap(Gsk.LineCap.ROUND)
        tr.set_line_join(Gsk.LineJoin.ROUND)
        s.append_stroke(b.to_path(), tr, c)


class Halo(Cena):
    """Logo do agente no centro de ondas que se abrem; vira um certo verde (ou um aviso) no fim."""
    LARGURA, ALTURA, MINIMO = 240, 150, 100

    def __init__(self, icone):
        super().__init__(halign=Gtk.Align.CENTER, can_target=False)
        self.nome = icone
        self.estado = "espera"
        self.set_accessible_role(Gtk.AccessibleRole.PRESENTATION)

    def mudar(self, estado):
        if estado != self.estado:
            self.estado = estado
            self.recomecar()

    def desenhar(self, s, t):
        x, y = self.LARGURA / 2, self.ALTURA / 2
        c = {"ok": self.verde, "erro": self.ambar}.get(self.estado, self.destaque)
        if self.estado == "espera" and t != PARADO:
            for i in range(3):
                f = ((t / 2.8) + i / 3) % 1.0 if t > i * 0.93 else 0
                if f:
                    self.bola(s, x, y, 40 + 34 * suave(f), cor(c, 0.13 * (1 - f)), cor(c, 0.45 * (1 - f)), 1.2)
        elif self.estado == "ok" and t != PARADO:
            for i in range(12):       # confete curto
                f = suave(t / 0.9)
                a = i * math.tau / 12
                self.bola(s, x + math.cos(a) * (38 + 36 * f), y + math.sin(a) * (38 + 30 * f), 3 * (1 - f) + 0.01,
                          c if i % 2 else self.destaque)
        else:
            self.bola(s, x, y, 52, cor(c, 0.10))
        self.sombra(s, x - 38, y - 38, 76, 76, 38, 0.8)
        self.bola(s, x, y, 38, self.cartao, cor(c, 0.55), 1.5)
        self.icone(s, self.nome, x, y, 42)
        if self.estado in ("ok", "erro"):
            f = mola(t / 0.45)
            if f > 0.02:
                bx, by = x + 28, y + 26
                self.bola(s, bx, by, 15 * f, c, self.cartao, 2)
                if self.estado == "ok":
                    self.certo(s, bx, by, 13, min(1.0, max(0.0, (t - 0.25) / 0.35)), hexa("#ffffff"))
                else:
                    self.escrita(s, "!", bx, by, 17, 800, hexa("#ffffff"), centro=True)
