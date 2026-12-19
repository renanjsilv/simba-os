"""Pedido de acesso e painel de conexões ativas (GTK4 + libadwaita).

Janelas próprias (não diálogos da janela principal): aparecem mesmo com o Simba Remoto só na
bandeja. No Hyprland, regras aplicadas na hora deixam o pedido no centro e o painel fixo no canto.
"""
import subprocess
import time

from gi.repository import Adw, Gdk, GLib, Gtk

from .perfil import descricao_aparelho

TITULO_PEDIDO = "Simba Remoto - pedido de acesso"
TITULO_PAINEL = "Simba Remoto - acesso ativo"
TITULO_PILULA = "Simba Remoto - conectado"
RECOLHER_EM = 8          # segundos até o painel virar a pílula do canto (se o mouse não estiver nele)
PRAZO = 60

CSS = b"""
.pedido-nome { font-size: 22px; font-weight: 800; }
.pedido-sub { color: alpha(white, 0.62); font-size: 14px; }
.chip { background: #2B2D32; border-radius: 99px; padding: 4px 11px; font-size: 12px; color: #CFCFCB; }
.linha-opcao { background: #222428; border-radius: 10px; padding: 10px 14px; }
.botao-aceitar { background: #2F9E57; color: white; font-weight: 700; font-size: 15px;
                 border-radius: 10px; padding: 12px; }
.botao-aceitar:hover { background: #36B064; }
.botao-recusar { background: #D9443F; color: white; font-weight: 700; font-size: 15px;
                 border-radius: 10px; padding: 12px; }
.botao-recusar:hover { background: #E5524D; }
.botao-desconectar { background: #D9443F; color: white; font-weight: 600; border-radius: 8px;
                     padding: 6px 12px; font-size: 13px; }
.nota { color: alpha(white, 0.45); font-size: 12px; }
.cartao-sessao { background: #222428; border-radius: 12px; padding: 10px 12px; }
.estado-pausa { color: #E0A84F; font-size: 12px; }
.estado-ok { color: #6FCF8F; font-size: 12px; }
.estado-ver { color: #9FB8E8; font-size: 12px; }
.pilula { background: #222428; border-radius: 99px; padding: 5px 14px 5px 6px; }
.pilula-texto { font-weight: 700; font-size: 13px; }
.ponto-ok { color: #6FCF8F; } .ponto-pausa { color: #E0A84F; } .ponto-ver { color: #9FB8E8; }
"""

_css_ok = False


def _css():
    global _css_ok
    if _css_ok:
        return
    prov = Gtk.CssProvider()
    prov.load_from_data(CSS)
    Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), prov,
                                              Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION + 1)
    _css_ok = True


_regras = set()


def _regra_hypr(lua):
    if lua in _regras:
        return
    _regras.add(lua)
    try:
        subprocess.Popen(["hyprctl", "eval", lua], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    except OSError:
        pass


def avatar(nome, foto, tamanho):
    a = Adw.Avatar(size=tamanho, text=nome or "?", show_initials=True)
    if foto:
        try:
            a.set_custom_image(Gdk.Texture.new_from_bytes(GLib.Bytes.new(foto)))
        except GLib.Error:
            pass
    return a


def _icone_so(so):
    return "phone-symbolic" if so in ("android", "ios") else "computer-symbolic"


def _chip(icone, texto):
    b = Gtk.Box(spacing=6, css_classes=["chip"], valign=Gtk.Align.CENTER)
    b.append(Gtk.Image(icon_name=icone, pixel_size=14))
    b.append(Gtk.Label(label=texto))
    return b


class DialogoPedido(Gtk.Window):
    """responder(dict) é chamado uma vez: {aceito, controle, sempre}."""

    def __init__(self, app, info, responder):
        _css()
        super().__init__(application=app, title=TITULO_PEDIDO, resizable=False, default_width=560)
        _regra_hypr(f'hl.window_rule({{ match = {{ title = "^{TITULO_PEDIDO}$" }}, float = true, '
                    f'center = true, pin = true }})')
        self.sid = info.get("sid")
        self._responder = responder
        self._respondido = False
        self.restante = PRAZO

        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0, margin_top=26, margin_bottom=22,
                        margin_start=26, margin_end=26)
        topo = Gtk.Box(spacing=20)
        topo.append(avatar(info.get("nome"), info.get("foto"), 104))
        textos = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4, valign=Gtk.Align.CENTER)
        textos.append(Gtk.Label(label=info.get("nome") or "Alguém", xalign=0, css_classes=["pedido-nome"],
                                wrap=True))
        textos.append(Gtk.Label(label="quer acessar este computador", xalign=0, css_classes=["pedido-sub"]))
        chips = Gtk.Box(spacing=8, margin_top=10)
        desc = descricao_aparelho(info)
        if desc:
            chips.append(_chip(_icone_so(info.get("so")), desc))
        chips.append(_chip("channel-secure-symbolic", "Criptografado"))
        textos.append(chips)
        topo.append(textos)
        caixa.append(topo)

        opcoes = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8, margin_top=22)
        self.sw_controle = self._opcao(opcoes, "input-mouse-symbolic", "Controlar mouse e teclado",
                                       "Desligado: a pessoa só vê a tela", True)
        self.sw_sempre = self._opcao(opcoes, "starred-symbolic", "Sempre aceitar deste aparelho",
                                     "Entra direto nas próximas vezes", False)
        self.sw_sempre.set_sensitive(bool(info.get("v2", True)))
        caixa.append(opcoes)

        botoes = Gtk.Box(spacing=10, margin_top=20, homogeneous=False)
        aceitar = Gtk.Button(label="Aceitar", css_classes=["botao-aceitar"], hexpand=True)
        recusar = Gtk.Button(label="Recusar", css_classes=["botao-recusar"])
        recusar.set_size_request(170, -1)
        aceitar.connect("clicked", lambda *_: self.responder(True))
        recusar.connect("clicked", lambda *_: self.responder(False))
        botoes.append(aceitar)
        botoes.append(recusar)
        caixa.append(botoes)
        self.nota = Gtk.Label(css_classes=["nota"], margin_top=12, wrap=True, justify=Gtk.Justification.CENTER)
        caixa.append(self.nota)
        self._atualizar_nota()
        self.set_child(caixa)
        self.connect("close-request", self._fechar)
        self._timer = GLib.timeout_add_seconds(1, self._tique)
        self.set_default_widget(None)
        aceitar.grab_focus()

    def _opcao(self, pai, icone, titulo, sub, ativo):
        linha = Gtk.Box(spacing=12, css_classes=["linha-opcao"])
        linha.append(Gtk.Image(icon_name=icone, pixel_size=18))
        t = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, hexpand=True)
        t.append(Gtk.Label(label=titulo, xalign=0))
        t.append(Gtk.Label(label=sub, xalign=0, css_classes=["nota"]))
        linha.append(t)
        sw = Gtk.Switch(active=ativo, valign=Gtk.Align.CENTER)
        linha.append(sw)
        pai.append(linha)
        return sw

    def _atualizar_nota(self):
        m, s = divmod(max(self.restante, 0), 60)
        self.nota.set_label(f"Só aceite se você conhece esta pessoa. O pedido é recusado sozinho em {m}:{s:02d}.")

    def _tique(self):
        self.restante -= 1
        if self.restante <= 0:
            self.responder(False)
            return False
        self._atualizar_nota()
        return True

    def responder(self, aceito):
        if self._respondido:
            return
        self._respondido = True
        if self._timer:
            GLib.source_remove(self._timer)
            self._timer = None
        self._responder({"aceito": aceito, "controle": self.sw_controle.get_active(),
                         "sempre": aceito and self.sw_sempre.get_active()})
        self.destroy()

    def cancelar(self):
        """Quem pediu desistiu (ou o prazo do servidor acabou): fecha sem responder."""
        self._respondido = True
        if self._timer:
            GLib.source_remove(self._timer)
            self._timer = None
        self.destroy()

    def _fechar(self, *_):
        if not self._respondido:
            self.responder(False)
            return True
        return False


class PainelSessoes(Gtk.Window):
    """Quem está conectado agora, com Desconectar para cada um. desconectar(sid|None)."""

    def __init__(self, app, desconectar):
        _css()
        super().__init__(application=app, title=TITULO_PAINEL, resizable=False, default_width=390)
        canto = 'move = { "(monitor_w-window_w-24)", "(monitor_h-window_h-24)" }'
        for t in (TITULO_PAINEL, TITULO_PILULA):     # não rouba o foco de quem está digitando
            _regra_hypr(f'hl.window_rule({{ match = {{ title = "^{t}$" }}, float = true, pin = true, '
                        f'no_initial_focus = true, {canto} }})')
        self._desconectar = desconectar
        self._app = app
        self._pilula = None
        self._dentro = False
        self._timer = 0
        self._sids = set()
        mov = Gtk.EventControllerMotion()
        mov.connect("enter", lambda *_: self._mouse(True))
        mov.connect("leave", lambda *_: self._mouse(False))
        self.add_controller(mov)
        self.caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10, margin_top=14, margin_bottom=14,
                             margin_start=14, margin_end=14)
        self.lista = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10)
        self.caixa.append(self.lista)
        self.todos = Gtk.Button(label="Desconectar todos")
        self.todos.connect("clicked", lambda *_: self._desconectar(None))
        self.caixa.append(self.todos)
        self.set_child(self.caixa)
        self.sessoes = []
        self.connect("close-request", lambda *_: (self.set_visible(False), True)[1])
        GLib.timeout_add_seconds(1, self._tique)

    def atualizar(self, lista):
        self.sessoes = list(lista)
        filho = self.lista.get_first_child()
        while filho:
            prox = filho.get_next_sibling()
            self.lista.remove(filho)
            filho = prox
        self._tempos = []
        for s in self.sessoes:
            self.lista.append(self._cartao(s))
        self.todos.set_visible(len(self.sessoes) > 1)
        sids = {x.get("sid") for x in self.sessoes}
        novos = sids - self._sids
        self._sids = sids
        if not self.sessoes:
            self._parar_timer()
            self.set_visible(False)
            if self._pilula:
                self._pilula.set_visible(False)
            return
        if novos:
            self.expandir()                 # alguém entrou: mostra completo e recolhe depois
        elif self._pilula and self._pilula.get_visible():
            self._pilula.atualizar(self.sessoes)

    # ---- recolher na pílula do canto
    def expandir(self):
        if self._pilula:
            self._pilula.set_visible(False)
        self.present()
        self._agendar()

    def recolher(self):
        self._parar_timer()
        if not self.sessoes:
            return
        if self._pilula is None:
            self._pilula = PilulaSessoes(self._app, self.expandir)
        self._pilula.atualizar(self.sessoes)
        self.set_visible(False)
        self._pilula.present()

    def _agendar(self):
        self._parar_timer()
        self._timer = GLib.timeout_add_seconds(RECOLHER_EM, self._tempo_acabou)

    def _parar_timer(self):
        if self._timer:
            GLib.source_remove(self._timer)
            self._timer = 0

    def _tempo_acabou(self):
        self._timer = 0
        if self._dentro:
            self._agendar()                 # a pessoa está com o mouse no painel: espera mais
        else:
            self.recolher()
        return False

    def _mouse(self, dentro):
        self._dentro = dentro
        if not dentro and self.get_visible() and not self._timer:
            self._agendar()

    def _cartao(self, s):
        c = Gtk.Box(spacing=12, css_classes=["cartao-sessao"])
        c.append(avatar(s.get("nome"), s.get("foto"), 46))
        t = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, hexpand=True, valign=Gtk.Align.CENTER, spacing=1)
        t.append(Gtk.Label(label=s.get("nome") or "?", xalign=0, css_classes=["heading"],
                           ellipsize=3, max_width_chars=18))
        sub = Gtk.Label(xalign=0, css_classes=["nota"], ellipsize=3, max_width_chars=26)
        self._tempos.append((sub, s))
        self._texto_tempo(sub, s)
        t.append(sub)
        if s.get("pausado"):
            t.append(Gtk.Label(label="Pausado enquanto você usa o mouse", xalign=0, css_classes=["estado-pausa"]))
        elif not s.get("controle", True):
            t.append(Gtk.Label(label="Só vendo a tela", xalign=0, css_classes=["estado-ver"]))
        else:
            t.append(Gtk.Label(label="Vendo e controlando", xalign=0, css_classes=["estado-ok"]))
        c.append(t)
        b = Gtk.Button(label="Desconectar", css_classes=["botao-desconectar"], valign=Gtk.Align.CENTER)
        b.connect("clicked", lambda *_, sid=s.get("sid"): self._desconectar(sid))
        c.append(b)
        return c

    def _texto_tempo(self, lbl, s):
        desc = descricao_aparelho(s)
        ini = s.get("inicio")
        tempo = ""
        if ini:
            d = int(time.time() - ini)
            h, r = divmod(d, 3600)
            m, seg = divmod(r, 60)
            tempo = f"há {h}:{m:02d}:{seg:02d}" if h else f"há {m:02d}:{seg:02d}"
        lbl.set_label(" · ".join(x for x in (desc, tempo) if x))

    def _tique(self):
        for lbl, s in getattr(self, "_tempos", []):
            self._texto_tempo(lbl, s)
        return True


class PilulaSessoes(Gtk.Window):
    """Painel recolhido: fotos de quem está conectado + resumo. Clique abre o painel completo."""

    def __init__(self, app, abrir):
        _css()
        super().__init__(application=app, title=TITULO_PILULA, resizable=False, decorated=False)
        self.add_css_class("pilula")
        self.caixa = Gtk.Box(spacing=8)
        self.set_child(self.caixa)
        clique = Gtk.GestureClick()
        clique.connect("released", lambda *_: abrir())
        self.add_controller(clique)
        self.set_cursor(Gdk.Cursor.new_from_name("pointer"))
        self.connect("close-request", lambda *_: (abrir(), True)[1])

    def atualizar(self, sessoes):
        filho = self.caixa.get_first_child()
        while filho:
            prox = filho.get_next_sibling()
            self.caixa.remove(filho)
            filho = prox
        fotos = Gtk.Box(spacing=0)
        for i, x in enumerate(sessoes[:3]):
            a = avatar(x.get("nome"), x.get("foto"), 28)
            if i:
                a.set_margin_start(-8)
            fotos.append(a)
        self.caixa.append(fotos)
        if len(sessoes) == 1:
            texto = f"{sessoes[0].get('nome') or 'Alguém'} conectado"
        else:
            texto = f"{len(sessoes)} pessoas conectadas"
        self.caixa.append(Gtk.Label(label=texto, css_classes=["pilula-texto"], ellipsize=3, max_width_chars=24))
        if any(x.get("pausado") for x in sessoes):
            estado, cls = "pausado", "ponto-pausa"
        elif all(not x.get("controle", True) for x in sessoes):
            estado, cls = "vendo", "ponto-ver"
        else:
            estado, cls = "controlando", "ponto-ok"
        self.caixa.append(Gtk.Label(label=f"● {estado}", css_classes=["nota", cls]))
        self.caixa.append(Gtk.Image(icon_name="pan-up-symbolic", opacity=0.6))
