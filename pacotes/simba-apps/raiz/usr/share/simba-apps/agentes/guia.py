"""Peças dos passo a passo da Central (IA local e Sem censura na nuvem): a trilha de passos, as
instruções numeradas, a linha "o que está acontecendo agora" e a página que se adapta à largura."""
import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gtk, Pango  # noqa: E402


def texto(txt, *classes, centro=False):
    w = Gtk.Label(label=txt, xalign=0.5 if centro else 0, wrap=True, wrap_mode=Pango.WrapMode.WORD_CHAR)
    if centro:
        w.set_justify(Gtk.Justification.CENTER)
    for c in classes:
        w.add_css_class(c)
    return w


def coluna(*filhos, espaco=12, classe=None):
    cx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=espaco)
    for f in filhos:
        if f is not None:
            cx.append(f)
    if classe:
        cx.add_css_class(classe)
    return cx


def botao(rotulo, acao, destaque=False, *classes):
    b = Gtk.Button(label=rotulo)
    b.add_css_class("pill")
    if destaque:
        b.add_css_class("suggested-action")
    for c in classes:
        b.add_css_class(c)
    b.connect("clicked", lambda _b: acao())
    return b


def _bolinha(txt, classe):
    n = Gtk.Label(label=txt, valign=Gtk.Align.CENTER, halign=Gtk.Align.CENTER)
    n.add_css_class("guia-num")
    n.add_css_class(classe)
    return n


class Trilha(Gtk.Box):
    """① Conta ── ② Telefone ── ③ Chave…: o que já foi, onde a pessoa está e o que falta."""

    def __init__(self, passos, atual):
        super().__init__(spacing=8, halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER)
        self.nomes = []
        for i, nome in enumerate(passos):
            if i:
                risco = Gtk.Box(valign=Gtk.Align.CENTER)
                risco.add_css_class("guia-risco")
                if i <= atual:
                    risco.add_css_class("feito")
                self.append(risco)
            classe = "feito" if i < atual else "atual" if i == atual else "falta"
            self.append(_bolinha("✓" if i < atual else str(i + 1), classe))
            lbl = Gtk.Label(label=nome)
            lbl.add_css_class("guia-nome")
            lbl.add_css_class(classe)
            self.append(lbl)
            if i != atual:
                self.nomes.append(lbl)
        self.update_property([Gtk.AccessibleProperty.LABEL], [f"{atual + 1}/{len(passos)}: {passos[atual]}"])

    def estreita(self, sim):
        for n in self.nomes:
            n.set_visible(not sim)


def instrucoes(passos):
    cx = coluna(espaco=12)
    for i, p in enumerate(passos, 1):
        linha = Gtk.Box(spacing=12)
        n = _bolinha(str(i), "passo")
        n.set_valign(Gtk.Align.START)
        linha.append(n)
        t = texto(p)
        t.set_use_markup(True)
        t.set_hexpand(True)
        t.set_valign(Gtk.Align.CENTER)
        linha.append(t)
        cx.append(linha)
    return cx


class Situacao(Gtk.Box):
    """O que está acontecendo agora: esperando (girando), certo ou problema."""
    ICONES = {"ok": "object-select-symbolic", "erro": "dialog-warning-symbolic", "info": "dialog-information-symbolic"}

    def __init__(self, txt="", tipo="espera"):
        super().__init__(spacing=10)
        self.add_css_class("guia-situacao")
        self.girando = Adw.Spinner(valign=Gtk.Align.CENTER)
        self.girando.set_size_request(18, 18)
        self.icone = Gtk.Image(valign=Gtk.Align.CENTER)
        self.rotulo = texto(txt)
        self.rotulo.set_hexpand(True)
        for w in (self.girando, self.icone, self.rotulo):
            self.append(w)
        self.dizer(txt, tipo)

    def dizer(self, txt, tipo="espera"):
        self.tipo = tipo
        self.rotulo.set_label(txt)
        self.girando.set_visible(tipo == "espera")
        self.icone.set_visible(tipo != "espera")
        if tipo != "espera":
            self.icone.set_from_icon_name(self.ICONES[tipo])
        for c in ("ok", "erro"):
            (self.add_css_class if c == tipo else self.remove_css_class)(c)

    def get_label(self):
        return self.rotulo.get_label()


def escolha(opcoes, atual, ao_mudar):
    """Botões lado a lado: [(valor, rótulo)]."""
    tg = Adw.ToggleGroup(valign=Gtk.Align.CENTER)
    for valor, rotulo in opcoes:
        tg.add(Adw.Toggle(name=valor, label=rotulo))
    tg.set_active_name(atual)
    tg.connect("notify::active-name", lambda t, _p: ao_mudar(t.get_active_name()))
    return tg


def rolavel(filho):
    r = Gtk.ScrolledWindow(vexpand=True, hscrollbar_policy=Gtk.PolicyType.NEVER)
    r.set_child(filho)
    return r


def pagina(tag, titulo, corpo, trilha=None, ao_estreitar=None, limite=820):
    """Página de um NavigationView. A trilha fica no cabeçalho; `ao_estreitar(bool)` arruma o corpo."""
    tv = Adw.ToolbarView()
    h = Adw.HeaderBar(show_start_title_buttons=False, show_end_title_buttons=False)
    h.set_title_widget(trilha or Adw.WindowTitle(title=titulo))
    tv.add_top_bar(h)
    tv.set_content(corpo)
    bin_ = Adw.BreakpointBin(child=tv)
    bin_.set_size_request(320, 240)

    def mudou(estreito):
        if trilha is not None:
            trilha.estreita(estreito)
        if ao_estreitar:
            ao_estreitar(estreito)
    bp = Adw.Breakpoint.new(Adw.BreakpointCondition.parse(f"max-width: {limite}px"))
    bp.connect("apply", lambda _b: mudou(True))
    bp.connect("unapply", lambda _b: mudou(False))
    bin_.add_breakpoint(bp)
    pg = Adw.NavigationPage(child=bin_, title=titulo, tag=tag)
    pg.barra, pg.corpo = tv, corpo
    return pg


CSS = """
.guia-num { min-width: 24px; min-height: 24px; border-radius: 999px; font-size: 12px; font-weight: 700; }
.guia-num.passo { background-color: alpha(@accent_bg_color, 0.20); color: @simba_destaque; }
.guia-num.atual { background-color: @accent_bg_color; color: @accent_fg_color; }
.guia-num.feito { background-color: alpha(@success_color, 0.20); color: @success_color; }
.guia-num.falta { background-color: alpha(@window_fg_color, 0.09); color: alpha(@window_fg_color, 0.6); }
.guia-nome { font-size: 13px; }
.guia-nome.atual { font-weight: 700; }
.guia-nome.feito, .guia-nome.falta { color: alpha(@window_fg_color, 0.6); }
.guia-risco { min-width: 18px; min-height: 2px; border-radius: 2px; background-color: alpha(@window_fg_color, 0.14); }
.guia-risco.feito { background-color: alpha(@success_color, 0.45); }
.guia-cartao {
  background-color: alpha(@window_fg_color, 0.045);
  border: 1px solid alpha(@window_fg_color, 0.09);
  border-radius: 16px;
  padding: 20px 22px;
}
.guia-situacao { padding: 10px 14px; border-radius: 12px; background-color: alpha(@window_fg_color, 0.06); }
.guia-situacao.ok { background-color: alpha(@success_color, 0.13); }
.guia-situacao.ok image { color: @success_color; }
.guia-situacao.erro { background-color: alpha(@warning_color, 0.14); }
.guia-situacao.erro image { color: @warning_color; }
.guia-icone { padding: 14px; border-radius: 18px; background-color: alpha(@accent_bg_color, 0.14); color: @simba_destaque; }
.guia-icone.ok { background-color: alpha(@success_color, 0.14); color: @success_color; }
progressbar.guia-barra trough, progressbar.guia-barra progress { min-height: 8px; border-radius: 99px; }
"""
