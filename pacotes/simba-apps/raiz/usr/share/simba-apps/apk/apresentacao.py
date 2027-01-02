"""Apresentação do Android: quatro cenas curtas que passam enquanto ele se prepara na primeira vez.
O desenho é só cairo (`desenhar`), sem imagens: vale para tema claro, escuro e qualquer escala."""
import math
import sys

sys.path.insert(0, "/usr/share/simba-apps/idiomas")
try:
    from simba_i18n import t as _t  # noqa: E402
except ImportError:  # fora do Simba (testes)
    def _t(s, *a):
        return s

DURA = 5.4   # segundos de cada cena
TROCA = 0.4
CORES = [(0.24, 0.86, 0.52), (0.29, 0.56, 0.98), (0.98, 0.45, 0.40), (0.99, 0.74, 0.22), (0.66, 0.46, 0.96), (0.20, 0.78, 0.84)]


def textos():
    return [
        (_t("Seus apps do celular, no computador"), _t("O Simba traz um Android de verdade junto com ele.")),
        (_t("Abrem como qualquer programa"), _t("Clique no ícone e o app aparece numa janela.")),
        (_t("Baixe tudo pela Loja"), _t("Apps do Android e do Linux ficam no mesmo lugar.")),
        (_t("Dorme quando você não usa"), _t("E acorda no instante em que você abre um app.")),
    ]


def _k(t, ini, dura):
    return min(max((t - ini) / dura, 0.0), 1.0)


def _suave(k):
    return 1 - (1 - k) ** 3


def _vai(k):
    return k * k * (3 - 2 * k)


def _mola(k):
    k -= 1
    return 1 + 2.4 * k ** 3 + 1.4 * k * k


def _caixa(cr, x, y, w, h, r):
    r = max(min(r, w / 2, h / 2), 0)
    cr.new_sub_path()
    for cx, cy, a in ((x + w - r, y + r, -90), (x + w - r, y + h - r, 0), (x + r, y + h - r, 90), (x + r, y + r, 180)):
        cr.arc(cx, cy, r, math.radians(a), math.radians(a + 90))
    cr.close_path()


def _traco(cr, fg, k, comprimento, largura=3, alfa=0.85):
    """Contorno que se desenha sozinho, de 0 a 1."""
    cr.set_line_width(largura)
    cr.set_line_cap(1)
    cr.set_line_join(1)
    cr.set_source_rgba(*fg, alfa if k > 0 else 0)
    cr.set_dash([comprimento * max(k, 0.001), comprimento * 2] if k < 1 else [])
    cr.stroke()
    cr.set_dash([])


def celular(cr, fg, cx, cy, h, k, brilho=1.0):
    w = h * 0.52
    x, y = cx - w / 2, cy - h / 2
    _caixa(cr, x, y, w, h, h * 0.09)
    cr.set_source_rgba(*fg, 0.06 * k * brilho)
    cr.fill_preserve()
    _traco(cr, fg, k, 2 * (w + h))
    if k > 0.6:
        cr.move_to(cx - w * 0.11, y + h * 0.055)
        cr.line_to(cx + w * 0.11, y + h * 0.055)
        _traco(cr, fg, 1, 1, 3, 0.5 * _k(k, 0.6, 0.4))
    return x, y, w, h


def notebook(cr, fg, cx, cy, w, k):
    h = w * 0.60
    x, y = cx - w / 2, cy - h / 2
    _caixa(cr, x, y, w, h, 12)
    cr.set_source_rgba(*fg, 0.06 * k)
    cr.fill_preserve()
    _traco(cr, fg, k, 2 * (w + h))
    b = _suave(_k(k, 0.5, 0.5))
    if b > 0:
        cr.move_to(cx - w * 0.60 * b, y + h + 13)
        cr.line_to(cx + w * 0.60 * b, y + h + 13)
        _traco(cr, fg, 1, 1, 5)
    return x, y, w, h


def app(cr, i, cx, cy, lado, alfa=1.0):
    """Ícone de app inventado: quadrado colorido com um desenho simples."""
    if lado < 1 or alfa <= 0:
        return
    c = CORES[i % len(CORES)]
    _caixa(cr, cx - lado / 2, cy - lado / 2, lado, lado, lado * 0.26)
    cr.set_source_rgba(*c, alfa)
    cr.fill()
    cr.save()
    cr.translate(cx, cy)
    cr.scale(lado / 48, lado / 48)
    cr.set_source_rgba(1, 1, 1, 0.95 * alfa)
    cr.set_line_width(3.6)
    cr.set_line_cap(1)
    cr.set_line_join(1)
    j = i % 6
    if j == 0:      # conversa
        _caixa(cr, -12, -11, 24, 17, 7)
        cr.fill()
        cr.move_to(-7, 4), cr.line_to(-7, 12), cr.line_to(2, 5), cr.close_path()
        cr.fill()
    elif j == 1:    # vídeo
        cr.move_to(-7, -10), cr.line_to(11, 0), cr.line_to(-7, 10), cr.close_path()
        cr.fill_preserve(), cr.stroke()
    elif j == 2:    # foto
        _caixa(cr, -12, -12, 24, 24, 7)
        cr.stroke()
        cr.arc(0, 0, 5, 0, math.tau)
        cr.stroke()
    elif j == 3:    # jogo
        cr.move_to(-11, 0), cr.line_to(-1, 0), cr.move_to(-6, -5), cr.line_to(-6, 5)
        cr.stroke()
        cr.arc(6, 4, 2.8, 0, math.tau), cr.fill()
        cr.arc(11, -3, 2.8, 0, math.tau), cr.fill()
    elif j == 4:    # música
        cr.arc(-6, 8, 4.5, 0, math.tau), cr.fill()
        cr.move_to(-2, 8), cr.line_to(-2, -11), cr.line_to(9, -7)
        cr.stroke()
    else:           # mapa
        cr.arc(0, -4, 8, math.pi * 0.85, math.pi * 0.15)
        cr.line_to(0, 14), cr.close_path()
        cr.fill()
    cr.restore()


def _cena_viagem(cr, w, h, t, fg):
    cy, e = h * 0.5, min(w / 496, h / 250)
    ax, bx = w * 0.20, w * 0.66
    celular(cr, fg, ax, cy, 196 * e, _vai(_k(t, 0.0, 0.9)))
    notebook(cr, fg, bx, cy - 6 * e, 258 * e, _vai(_k(t, 0.35, 0.9)))
    lado = 32 * e
    for i in range(6):
        nasce = _mola(_k(t, 0.75 + i * 0.07, 0.45)) if t > 0.75 + i * 0.07 else 0
        k = _vai(_k(t, 1.75 + i * 0.2, 0.75))
        x0, y0 = ax + (i % 2 - 0.5) * 44 * e, cy + (i // 2 - 1) * 46 * e + 4 * e
        x1, y1 = bx + (i % 3 - 1) * 66 * e, cy - 6 * e + (i // 3 - 0.5) * 60 * e
        x, y = x0 + (x1 - x0) * k, y0 + (y1 - y0) * k - math.sin(k * math.pi) * 46 * e
        pouso = math.sin(_k(t, 2.5 + i * 0.2, 0.35) * math.pi) * 0.14
        app(cr, i, x, y, lado * max(nasce, 0) * (1 + 0.30 * k + pouso))


def _cena_janela(cr, w, h, t, fg):
    e = min(w / 496, h / 250)
    cx, cy = w / 2, h * 0.47
    x, y, nw, nh = notebook(cr, fg, cx, cy, 322 * e, 1)
    by = y + nh - 20 * e
    clique = 1.0
    for i in range(4):
        px = cx + (i - 1.5) * 34 * e
        s = 1.0
        if i == 1:
            s = 1 - 0.22 * math.sin(_k(t, 0.95, 0.28) * math.pi)
            clique = _k(t, 0.95, 0.5)
        app(cr, i, px, by, 24 * e * s)
    px = cx - 17 * e
    if 0 < clique < 1:
        cr.arc(px, by, (14 + 20 * clique) * e, 0, math.tau)
        cr.set_source_rgba(*CORES[1], 0.6 * (1 - clique))
        cr.set_line_width(2.5)
        cr.stroke()
    k = _mola(_k(t, 1.2, 0.55)) if t > 1.2 else 0
    if k > 0.01:
        jw, jh = 92 * e * k, 138 * e * k
        m = min(k, 1)
        jx, jy = px + (cx - px) * m, by + (y + 84 * e - by) * m
        _caixa(cr, jx - jw / 2, jy - jh / 2, jw, jh, 10 * e * m)
        cr.set_source_rgb(*CORES[1])
        cr.fill()
        if t > 1.7:   # o app já aberto: um vídeo e duas linhas
            a = _suave(_k(t, 1.7, 0.4))
            cr.set_source_rgba(1, 1, 1, 0.22 * a)
            _caixa(cr, jx - 37 * e, jy - 52 * e, 74 * e, 50 * e, 7 * e)
            cr.fill()
            cr.set_source_rgba(1, 1, 1, a)
            cr.move_to(jx - 6 * e, jy - 36 * e), cr.line_to(jx + 9 * e, jy - 27 * e), cr.line_to(jx - 6 * e, jy - 18 * e), cr.close_path()
            cr.fill()
            for n, larg in enumerate((74, 50)):
                q = _suave(_k(t, 1.95 + n * 0.14, 0.4))
                _caixa(cr, jx - 37 * e, jy + (12 + n * 15) * e, max(larg * e * q, 1), 7 * e, 3.5 * e)
                cr.set_source_rgba(1, 1, 1, 0.75 * min(q * 3, 1))
                cr.fill()
            _caixa(cr, jx - 37 * e, jy + 50 * e, 74 * e, 4 * e, 2 * e)
            cr.set_source_rgba(1, 1, 1, 0.3 * a)
            cr.fill()
            _caixa(cr, jx - 37 * e, jy + 50 * e, max(74 * e * _k(t, 2.2, 3.2), 4 * e), 4 * e, 2 * e)
            cr.set_source_rgba(1, 1, 1, a)
            cr.fill()
    # a seta do mouse chega, clica e fica
    m = _vai(_k(t, 0.15, 0.75))
    sx, sy = px + 120 * e * (1 - m) + 3 * e, by - 76 * e * (1 - m) + 2 * e
    sai = 1 - _k(t, 1.3, 0.4)
    if sai > 0:
        cr.save()
        cr.translate(sx, sy)
        cr.scale(e * 1.25, e * 1.25)
        for n, (a, b) in enumerate(((0, 0), (0, 15), (4, 11.5), (6.8, 17.4), (9.4, 16.2), (6.6, 10.4), (11.6, 10.2))):
            (cr.line_to if n else cr.move_to)(a, b)
        cr.close_path()
        cr.set_source_rgba(1, 1, 1, sai)
        cr.fill_preserve()
        cr.set_source_rgba(0.1, 0.1, 0.1, sai)
        cr.set_line_width(1.4)
        cr.stroke()
        cr.restore()


def _cena_loja(cr, w, h, t, fg):
    e = min(w / 496, h / 250)
    cy = h * 0.5
    for i, (idx, atraso) in enumerate(((2, 0.15), (3, 0.0), (4, 0.3))):
        cx = w / 2 + (i - 1) * 138 * e
        chega = _suave(_k(t, atraso, 0.5))
        lado = (84 if i == 1 else 66) * e
        y = cy + 26 * e * (1 - chega)
        raio = lado * 0.80
        k = _vai(_k(t, 0.75 + atraso * 1.5, 1.7 + atraso))
        pronto = _k(t, 2.5 + atraso * 2.6, 0.4)
        app(cr, idx, cx, y, lado * (1 + 0.10 * math.sin(pronto * math.pi)), chega * (0.45 + 0.55 * k))
        cr.set_line_cap(1)
        cr.set_line_width(5 * e)
        some = 1 - _k(t, 2.5 + atraso * 2.6, 0.25)
        cr.arc(cx, y, raio, 0, math.tau)
        cr.set_source_rgba(*fg, 0.12 * chega * some)
        cr.stroke()
        if k > 0 and some > 0:
            cr.arc(cx, y, raio, -math.pi / 2, -math.pi / 2 + math.tau * k)
            cr.set_source_rgba(*CORES[0], some)
            cr.stroke()
        if pronto > 0:
            s = max(_mola(pronto), 0)
            bx, bl = cx + lado * 0.44, 13 * e * s
            cr.arc(bx, y + lado * 0.44, bl, 0, math.tau)
            cr.set_source_rgb(*CORES[0])
            cr.fill()
            cr.set_source_rgb(1, 1, 1)
            cr.set_line_width(3 * e)
            cr.move_to(bx - 5 * e * s, y + lado * 0.44), cr.line_to(bx - 1.2 * e * s, y + lado * 0.44 + 4 * e * s)
            cr.line_to(bx + 5.5 * e * s, y + lado * 0.44 - 4 * e * s)
            cr.stroke()
            for n in range(8):   # faísca
                a, d = n * math.tau / 8 + i, (raio * 0.9 + 22 * e * _suave(pronto))
                cr.arc(cx + math.cos(a) * d, y + math.sin(a) * d, 2.6 * e, 0, math.tau)
                cr.set_source_rgba(*CORES[(n + i) % 6], 1 - pronto)
                cr.fill()


def _cena_sono(cr, w, h, t, fg):
    e = min(w / 496, h / 250)
    cx, cy = w / 2, h * 0.5
    acorda = _suave(_k(t, 3.0, 0.45))
    dorme = _vai(_k(t, 0.35, 0.7)) * (1 - acorda)
    balanco = math.sin(t * 2.0) * 2.2 * e * dorme
    celular(cr, fg, cx, cy + balanco, 196 * e, 1, 1 + acorda)
    for i in range(6):
        pulo = math.sin(_k(t, 3.05 + i * 0.07, 0.4) * math.pi) * 0.25
        app(cr, i, cx + (i % 2 - 0.5) * 44 * e, cy + balanco + (i // 2 - 1) * 46 * e + 4 * e, 32 * e * (1 + pulo), 1 - 0.80 * dorme)
    # lua que sobe e desce
    mx, my = cx + 112 * e, cy - 46 * e + 46 * e * (1 - dorme)
    if dorme > 0.01:
        cr.push_group()
        cr.arc(mx, my, 21 * e, 0, math.tau)
        cr.set_source_rgba(0.99, 0.80, 0.36, 1)
        cr.fill()
        cr.set_operator(0)   # apaga: sobra a lua minguante
        cr.arc(mx + 10 * e, my - 7 * e, 18 * e, 0, math.tau)
        cr.fill()
        cr.set_operator(2)
        cr.pop_group_to_source()
        cr.paint_with_alpha(dorme)
        for n in range(3):
            k = ((t * 0.5) + n / 3) % 1
            s = (7 + 7 * k) * e
            zx, zy = cx - 78 * e - 34 * e * k + math.sin(k * 5 + n) * 4 * e, cy - 28 * e - 62 * e * k
            cr.move_to(zx - s / 2, zy - s / 2), cr.line_to(zx + s / 2, zy - s / 2), cr.line_to(zx - s / 2, zy + s / 2), cr.line_to(zx + s / 2, zy + s / 2)
            cr.set_line_width(2.6 * e)
            cr.set_source_rgba(*fg, 0.65 * math.sin(k * math.pi) * dorme)
            cr.stroke()
    if 0 < _k(t, 3.0, 0.6) < 1:
        k = _k(t, 3.0, 0.6)
        cr.arc(cx, cy, (70 + 60 * k) * e, 0, math.tau)
        cr.set_source_rgba(*CORES[0], 0.5 * (1 - k))
        cr.set_line_width(3 * e)
        cr.stroke()


CENAS = [_cena_viagem, _cena_janela, _cena_loja, _cena_sono]


def desenhar(cr, w, h, cena, t, fg):
    """Um quadro. t em segundos dentro da cena; fg = cor do texto (r, g, b)."""
    a = min(_k(t, 0, TROCA * 0.6), 1 - _k(t, DURA - TROCA, TROCA)) if t < DURA else 0
    cr.push_group()
    CENAS[cena % len(CENAS)](cr, w, h, t, fg)
    cr.pop_group_to_source()
    cr.paint_with_alpha(max(a, 0))


def criar(Gtk):
    """Peça pronta para pôr numa janela: cena, título, explicação e as bolinhas (clicáveis)."""
    import cairo  # noqa: F401  (o GTK precisa do cairo do Python para o desenho)

    class Apresentacao(Gtk.Box):
        def __init__(self):
            super().__init__(orientation=Gtk.Orientation.VERTICAL, spacing=6)
            self.cena, self.t, self.ultimo = 0, 0.0, None
            self.textos = textos()
            self.tela = Gtk.DrawingArea(content_height=250, hexpand=True)
            self.tela.set_draw_func(self._pintar)
            self.append(self.tela)
            self.falas = Gtk.Stack(transition_type=Gtk.StackTransitionType.CROSSFADE, transition_duration=300)
            self.pontos = Gtk.Box(spacing=0, halign=Gtk.Align.CENTER)
            for i, (titulo, texto) in enumerate(self.textos):
                c = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
                c.append(Gtk.Label(label=titulo, css_classes=["title-2"], wrap=True, justify=Gtk.Justification.CENTER))
                c.append(Gtk.Label(label=texto, css_classes=["apk-sub"], wrap=True, justify=Gtk.Justification.CENTER))
                self.falas.add_named(c, str(i))
                b = Gtk.Button(css_classes=["flat", "apk-ponto"], child=Gtk.Box(css_classes=["apk-bolinha"], valign=Gtk.Align.CENTER),
                               tooltip_text=titulo, valign=Gtk.Align.CENTER)
                b.connect("clicked", lambda _b, n: self.ir(n), i)
                self.pontos.append(b)
            self.append(self.falas)
            self.append(self.pontos)
            self.ir(0)
            self.tela.add_tick_callback(self._quadro)   # só corre com a peça na tela

        def ir(self, n):
            self.cena, self.t = n % len(CENAS), 0.0
            self.falas.set_visible_child_name(str(self.cena))
            b = self.pontos.get_first_child()
            i = 0
            while b:
                (b.add_css_class if i == self.cena else b.remove_css_class)("atual")
                b, i = b.get_next_sibling(), i + 1
            self.tela.queue_draw()

        def _quadro(self, _w, relogio):
            agora = relogio.get_frame_time() / 1e6
            if self.ultimo is not None and self.get_mapped():
                self.t += min(agora - self.ultimo, 0.1)
                if self.t >= DURA:
                    self.ir(self.cena + 1)
                elif self.get_settings().get_property("gtk-enable-animations"):
                    self.tela.queue_draw()
            self.ultimo = agora
            return True

        def _pintar(self, area, cr, w, h):
            c = area.get_color()
            # animações desligadas: a cena fica parada no melhor momento
            t = self.t if self.get_settings().get_property("gtk-enable-animations") else (4.4, 3.6, 4.0, 2.0)[self.cena]
            desenhar(cr, w, h, self.cena, t, (c.red, c.green, c.blue))

    return Apresentacao()
