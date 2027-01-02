"""Andamento de uma instalação na Loja: anel em volta do ícone do app, barra que desliza e etapas.

Tudo é desenhado pelo GTK (Gsk) e só anda enquanto está à vista e há algo mudando: parado, nada
roda. O valor nunca pula: vai até o novo devagar, e sem porcentagem conhecida um brilho passeia.
Com as animações do sistema desligadas, mostra direto o valor final."""
import math
import sys

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gdk, Graphene, Gsk, Gtk  # noqa: E402

sys.path.insert(0, "/usr/share/simba-apps/idiomas")
try:
    from simba_i18n import t as _t  # noqa: E402
except ImportError:
    def _t(s, *a):
        return s

FESTA = 1.1   # s da comemoração (anel fecha, ✓ aparece)


def _cor(rgba, alfa=1.0):
    c = rgba.copy()
    c.alpha *= alfa
    return c


def _verde():
    c = Gdk.RGBA()
    c.parse("#2ec27e")
    return c


def _ret(x, y, w, h):
    return Graphene.Rect().init(x, y, w, h)


class _Vivo(Gtk.Widget):
    """Base: `estado(fracao)` com None = sem porcentagem; `v` persegue o valor quadro a quadro."""

    def __init__(self, **k):
        super().__init__(**k)
        self.v, self.alvo, self.t = 0.0, 0.0, 0.0
        self.ativo = self.solto = False
        self.festa = None        # s desde que terminou
        self._tick, self._ult = 0, 0

    def animar(self):
        return Gtk.Settings.get_default().get_property("gtk-enable-animations")

    def estado(self, fracao):
        if not self.ativo:
            self.ativo, self.v, self.t, self.festa = True, 0.0, 0.0, None
        self.solto = fracao is None
        if fracao is not None:
            self.alvo = min(max(fracao, 0.0), 1.0)
        self._ligar()

    def concluir(self):
        if self.ativo:
            self.solto, self.alvo, self.festa = False, 1.0, 0.0
            self._ligar()

    def parar(self):
        self.ativo, self.festa = False, None
        self.queue_draw()

    def _ligar(self):
        if not self._tick:
            self._ult = 0
            self._tick = self.add_tick_callback(self._quadro)
        self.queue_draw()

    def _quadro(self, _w, relogio):
        agora = relogio.get_frame_time() / 1e6
        dt = min(agora - self._ult, 0.1) if self._ult else 0.0
        self._ult = agora
        self.t += dt
        anima = self.animar()
        self.v = self.v + (self.alvo - self.v) * min(dt * 5.0, 1.0) if anima else self.alvo
        if self.festa is not None:
            self.festa += dt if anima else FESTA
            if self.festa >= FESTA:
                self.parar()
        self.queue_draw()
        if self.ativo and anima and (self.solto or self.festa is not None or abs(self.alvo - self.v) > 0.001):
            return True
        self._tick = 0
        return False


class Barra(_Vivo):
    __gtype_name__ = "SimbaLojaBarra"

    def __init__(self, largura=200):
        super().__init__(width_request=largura, height_request=6, valign=Gtk.Align.CENTER)

    def do_snapshot(self, s):
        w, h = self.get_width(), self.get_height()
        cor, ac = self.get_color(), Adw.StyleManager.get_default().get_accent_color_rgba()
        r = Gsk.RoundedRect()
        r.init_from_rect(_ret(0, 0, w, h), h / 2)
        s.push_rounded_clip(r)
        s.append_color(_cor(cor, 0.16), _ret(0, 0, w, h))
        if self.solto and self.animar():
            k = 0.5 - 0.5 * math.cos(self.t * 2 * math.pi / 1.8)
            lw = w * (0.26 + 0.14 * abs(math.sin(self.t * 2 * math.pi / 1.8)))
            x = (w - lw) * k
        else:
            x, lw = 0, max(h, w * self.v) if self.ativo else 0
        c = Gsk.RoundedRect()
        c.init_from_rect(_ret(x, 0, lw, h), h / 2)
        s.push_rounded_clip(c)
        s.append_color(ac, _ret(x, 0, lw, h))
        if not self.solto and self.animar() and self.ativo:   # brilho que corre pela parte cheia
            b = ((self.t / 1.6) % 1.0) * (lw + 60) - 60
            claro, nada = Gdk.RGBA(red=1, green=1, blue=1, alpha=0.45), Gdk.RGBA(red=1, green=1, blue=1, alpha=0)
            pts = []
            for o, cc in ((0, nada), (0.5, claro), (1, nada)):
                p = Gsk.ColorStop()
                p.offset, p.color = o, cc
                pts.append(p)
            s.append_linear_gradient(_ret(b, 0, 60, h), Graphene.Point().init(b, 0), Graphene.Point().init(b + 60, 0), pts)
        s.pop()
        s.pop()


class Anel(_Vivo):
    """Anel de progresso em volta do ícone; ao terminar fecha em verde e solta um ✓."""
    __gtype_name__ = "SimbaLojaAnel"

    def __init__(self, tamanho):
        super().__init__(can_target=False, width_request=tamanho, height_request=tamanho,
                         halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER)
        self.esp = max(3.0, tamanho / 26)

    def _arco(self, s, m, raio, de, ate, cor):
        if ate - de < 0.002:
            return
        b = Gsk.PathBuilder()
        if ate - de >= 0.999:
            b.add_circle(Graphene.Point().init(m, m), raio)
        else:
            a0, a1 = (2 * math.pi * k - math.pi / 2 for k in (de, ate))
            b.move_to(m + raio * math.cos(a0), m + raio * math.sin(a0))
            b.svg_arc_to(raio, raio, 0, ate - de > 0.5, True, m + raio * math.cos(a1), m + raio * math.sin(a1))
        t = Gsk.Stroke.new(self.esp)
        t.set_line_cap(Gsk.LineCap.ROUND)
        s.append_stroke(b.to_path(), t, cor)

    def do_snapshot(self, s):
        if not self.ativo:
            return
        lado = min(self.get_width(), self.get_height())
        m, raio = lado / 2, lado / 2 - self.esp / 2 - 1
        ac = Adw.StyleManager.get_default().get_accent_color_rgba()
        f = self.festa
        some = 1.0 if f is None else min(1.0, max(0.0, (FESTA - f) / 0.25))
        nasce = min(self.t / 0.25, 1.0) if f is None and self.animar() else 1.0
        s.push_opacity(some * nasce)
        self._arco(s, m, raio, 0, 1, _cor(self.get_color(), 0.18))
        if self.solto and self.animar():
            g = self.t / 1.5
            lw = 0.22 + 0.12 * math.sin(self.t * 2.4)
            s.save()
            s.translate(Graphene.Point().init(m, m))
            s.rotate((g % 1.0) * 360)
            s.translate(Graphene.Point().init(-m, -m))
            self._arco(s, m, raio, 0, lw, ac)
            s.restore()
        else:
            self._arco(s, m, raio, 0, self.v, ac if f is None else _verde())
        if f is not None:
            k = min(f / 0.4, 1.0) - 1
            esc = max(0.0, 1 + 2.7 * k ** 3 + 1.7 * k ** 2)   # passa um pouco do tamanho e volta
            q = lado * 0.17 * esc
            cx = cy = m + raio * 0.70
            b = Gsk.PathBuilder()
            b.add_circle(Graphene.Point().init(cx, cy), q)
            s.append_fill(b.to_path(), Gsk.FillRule.WINDING, _verde())
            b = Gsk.PathBuilder()
            b.move_to(cx - q * 0.42, cy + q * 0.02)
            b.line_to(cx - q * 0.10, cy + q * 0.34)
            b.line_to(cx + q * 0.44, cy - q * 0.30)
            t = Gsk.Stroke.new(max(q * 0.2, 0.1))
            t.set_line_cap(Gsk.LineCap.ROUND)
            t.set_line_join(Gsk.LineJoin.ROUND)
            s.append_stroke(b.to_path(), t, Gdk.RGBA(red=1, green=1, blue=1, alpha=1))
        s.pop()


class IconeVivo(Gtk.Overlay):
    """O ícone do app com o anel em volta: segue sozinho a operação em andamento na Loja."""
    __gtype_name__ = "SimbaLojaIconeVivo"

    def __init__(self, loja, app, img, tamanho):
        super().__init__(halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER)
        self.loja, self.app = loja, app
        folga = round(tamanho * 0.34)
        self.set_size_request(tamanho + folga, tamanho + folga)
        img.set_halign(Gtk.Align.CENTER)
        img.set_valign(Gtk.Align.CENTER)
        self.set_child(img)
        self.anel = Anel(tamanho + folga)
        self.add_overlay(self.anel)
        self._antes = None
        # só acompanha enquanto está à vista (e a referência forte o mantém vivo nesse tempo)
        self.connect("map", lambda w: (w.loja.icones.add(w), w.atualizar()))
        self.connect("unmap", lambda w: (w.loja.icones.discard(w), w.sumiu()))

    def atualizar(self):
        op = self.loja.op(self.app)
        if op:
            self._antes = op.acao
            self.anel.estado(None if op.acao == "remover" else op.fracao)
        elif self._antes:
            # instalou: comemora; removido, cancelado ou falhou: só some
            acao, self._antes = self._antes, None
            if acao != "remover" and self.loja.instalado(self.app) and not self.loja.falhou(self.app):
                self.anel.concluir()
            else:
                self.anel.parar()

    def sumiu(self):
        self._antes = None
        self.anel.parar()


class Etapas(Gtk.Box):
    """Preparar › Baixar › Instalar, com a de agora em destaque."""
    __gtype_name__ = "SimbaLojaEtapas"

    def __init__(self):
        super().__init__(spacing=6, css_classes=["loja-etapas"])
        self.rot = []
        for i, n in enumerate((_t("Preparar"), _t("Baixar"), _t("Instalar"))):
            if i:
                self.append(Gtk.Label(label="›", css_classes=["loja-etapa-seta"]))
            l = Gtk.Label(label=n, css_classes=["loja-etapa"])
            self.append(l)
            self.rot.append(l)

    def ir(self, n):
        for i, l in enumerate(self.rot):
            l.set_css_classes(["loja-etapa"] + (["agora"] if i == n else ["feita"] if i < n else []))
