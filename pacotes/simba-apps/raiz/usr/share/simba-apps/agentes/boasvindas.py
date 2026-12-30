"""Boas-vindas do Agentes de IA: a apresentação animada da primeira vez que o app abre.

Cinco telas que passam para o lado: o que é, a fila que continua quando um limite acaba, o chat que
mostra o plano e o resultado, os recursos, e por onde começar. As cenas são desenhos (animacoes.Cena).
"""
import math

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gdk, GLib, Graphene, Gsk, Gtk  # noqa: E402

import sys
sys.path.insert(0, "/usr/share/simba-apps/idiomas")
from simba_i18n import t as _t  # noqa: E402

from animacoes import PARADO, Cena, cor, hexa, mola, suave  # noqa: E402
import guia  # noqa: E402
import marcas  # noqa: E402
import motor as M  # noqa: E402

BRANCO = hexa("#ffffff")


class Aurora(Cena):
    """Fundo da apresentação: três manchas de luz andando devagar."""

    def __init__(self):
        super().__init__(can_target=False, hexpand=True, vexpand=True)

    def do_measure(self, *_a):
        return 0, 0, -1, -1

    def do_snapshot(self, s):
        larg, alt = self.get_width(), self.get_height()
        t = 0 if self.t == PARADO else self.t
        area = Graphene.Rect().init(0, 0, larg, alt)
        for i, (c, x, y) in enumerate(((self.destaque, 0.2, 0.15), (hexa("#9141ac"), 0.85, 0.3), (self.verde, 0.55, 1.0))):
            cx = larg * (x + 0.10 * math.sin(t * 0.21 + i * 2.1))
            cy = alt * (y + 0.09 * math.cos(t * 0.17 + i * 1.3))
            raio = max(larg, alt) * 0.45
            paradas = []
            for pos, a in ((0.0, 0.17), (0.5, 0.07), (1.0, 0.0)):
                p = Gsk.ColorStop()
                p.offset, p.color = pos, cor(c, a)
                paradas.append(p)
            s.append_radial_gradient(area, Graphene.Point().init(cx, cy), raio, raio, 0, 1, paradas)


class Orbita(Cena):
    """O app no centro e as IAs girando em volta."""
    LOGOS = ("claude", "codex", "gemini", "grok-symbolic", "opencode-symbolic", "ollama-symbolic", "mistral", "deepseek")

    def desenhar(self, s, t):
        x, y = 280, 150
        parado = t == PARADO
        giro = 0 if parado else t * 0.32
        for rx, ry, a in ((205, 104, 0.16), (150, 74, 0.10)):
            f = suave(t / 0.9)
            self.elipse(s, x, y, rx * f, ry * f, cor(self.get_color(), a), 1.2)
        bichos = []
        for i, nome in enumerate(self.LOGOS):
            entra = mola((t - 0.25 - i * 0.09) / 0.6)
            ang = giro + i * math.tau / len(self.LOGOS)
            bichos.append((math.sin(ang), math.cos(ang), entra, nome))

        def meio():
            f = mola(t / 0.6)
            pulso = 0 if parado else (t % 2.6) / 2.6
            self.bola(s, x, y, 52 + 26 * pulso, cor(self.destaque, 0.16 * (1 - pulso)))
            self.sombra(s, x - 50 * f, y - 50 * f, 100 * f, 100 * f, 28 * f)
            self.caixa(s, x - 50 * f, y - 50 * f, 100 * f, 100 * f, 28 * f, self.cartao, cor(self.destaque, 0.5), 1.5)
            if f > 0.05:
                self.icone(s, "simba-agente", x, y, 64 * f)
        feito = False
        for fundo, lado, entra, nome in sorted(bichos):    # os de trás primeiro
            if fundo >= 0 and not feito:
                meio()
                feito = True
            if entra <= 0.02:
                continue
            perto = 0.80 + 0.20 * (fundo + 1) / 2
            r = 25 * perto * entra
            px, py = x + 205 * lado * min(1, entra), y + 104 * fundo * min(1, entra)
            s.push_opacity(0.55 + 0.45 * (fundo + 1) / 2)
            self.sombra(s, px - r, py - r, 2 * r, 2 * r, r, 0.7)
            self.bola(s, px, py, r, self.cartao, cor(self.get_color(), 0.14))
            self.icone(s, "simba-ia-" + nome, px, py, 26 * perto * entra)
            s.pop()


class Fila(Cena):
    """O limite de uma IA acaba e a próxima continua a mesma conversa."""
    CICLO = 9.0
    IAS = (("claude", "Claude"), ("codex", "ChatGPT"), ("gemini", "Gemini"))

    def desenhar(self, s, t):
        c = 7.2 if t == PARADO else t % self.CICLO
        # cada IA responde por um trecho; ao encher, passa a vez
        vez = 0 if c < 3.2 else 1 if c < 6.4 else 2
        passa = (c - 2.6) / 0.6 if vez == 0 else (c - 5.8) / 0.6 if vez == 1 else -1
        for i, (icone, nome) in enumerate(self.IAS):
            entra = suave((t - i * 0.12) / 0.5)
            x, y = 24 + i * 180, 78 + 24 * (1 - entra)
            s.push_opacity(entra)
            ativo = i == vez and not 0 <= passa
            acabou = i < vez or (i == vez and passa >= 0)
            tom = self.verde if ativo else self.ambar if acabou else cor(self.get_color(), 0.25)
            y -= 5 if ativo else 0
            self.sombra(s, x, y, 152, 150, 20, 1.0 if ativo else 0.5)
            self.caixa(s, x, y, 152, 150, 20, self.cartao, tom, 2 if ativo else 1)
            self.icone(s, "simba-ia-" + icone, x + 76, y + 40, 38)
            self.escrita(s, nome, x + 76, y + 76, 15, 700, centro=True)
            uso = (min(1.0, 0.45 + 0.55 * c / 2.6) if i == 0 else min(1.0, max(0.0, (c - 3.2) / 2.6)) if i == 1
                   else min(0.35, max(0.0, (c - 6.4) / 6)))
            self.caixa(s, x + 22, y + 98, 108, 7, 4, cor(self.get_color(), 0.12))
            self.caixa(s, x + 22, y + 98, max(7, 108 * uso), 7, 4, self.ambar if uso > 0.85 else self.verde)
            txt = _t("Limite atingido") if acabou else _t("Respondendo") if ativo else _t("Na fila")
            self.escrita(s, txt, x + 76, y + 124, 12, 600, cor(tom, 1) if ativo or acabou else cor(self.get_color(), 0.6),
                         centro=True, largura=None)
            s.pop()
        # a conversa pula de uma para a outra
        de = min(vez, 1)
        if 0 <= passa <= 1:
            f = suave(passa)
            bx, by = 24 + 76 + 180 * (de + f), 66 - 38 * math.sin(math.pi * f)
        else:
            bx, by = 24 + 76 + 180 * vez, 60
        if t > 0.5:
            self.bola(s, bx, by, 17, self.destaque)
            self.icone(s, "chat-message-new-symbolic", bx, by, 16, BRANCO)


class Conversa(Cena):
    """Um pedido sendo digitado, o plano andando e o resultado aparecendo."""
    CICLO = 10.0

    def desenhar(self, s, t):
        c = self.CICLO - 1.5 if t == PARADO else t % self.CICLO
        some = 1 - suave((c - 9.4) / 0.6)
        tinta = self.get_color()
        self.sombra(s, 20, 14, 520, 272, 20)
        self.caixa(s, 20, 14, 520, 272, 20, self.cartao, cor(tinta, 0.12))
        s.push_opacity(some)
        pedido = _t("Crie um convite para a minha festa")
        n = int(min(1.0, c / 1.5) * len(pedido))
        if n:
            larg = min(400, self.medida(pedido, 13.5, 500) + 36)
            self.caixa(s, 520 - larg, 32, larg, 38, 19, self.destaque)
            self.escrita(s, pedido[:n], 520 - larg + 16, 51, 13.5, 500, self.tema("accent_fg_color", "#ffffff"), largura=larg - 30)
        if c > 1.8:
            self.bola(s, 54, 104, 15, cor(tinta, 0.08))
            self.icone(s, "simba-ia-claude", 54, 104, 18)
        for i, (nome, ini) in enumerate(((_t("Escolher as cores"), 2.1), (_t("Escrever o texto"), 3.4), (_t("Montar a imagem"), 4.7))):
            f = suave((c - ini + 0.2) / 0.4)
            if f <= 0:
                continue
            s.push_opacity(f)
            y = 104 + i * 40 + 8 * (1 - f)
            pronto = (c - ini - 1.0) / 0.4
            if pronto > 0:
                self.bola(s, 98, y, 10 * mola(pronto), self.verde)
                self.certo(s, 98, y, 9, min(1.0, pronto), BRANCO)
            else:
                self.bola(s, 98, y, 9, None, cor(tinta, 0.2), 2)
                a = c * 5
                self.bola(s, 98 + 8 * math.cos(a), y + 8 * math.sin(a), 2.6, self.destaque)
            self.escrita(s, nome, 120, y, 14, 600 if pronto <= 0 else 400, cor(tinta, 1 if pronto <= 0 else 0.65), largura=170)
            s.pop()
        # o resultado
        f = mola((c - 6.2) / 0.6)
        if f > 0.02:
            s.save()
            s.translate(Graphene.Point().init(412, 178))
            s.rotate(-3 * f)
            s.scale(f, f)
            self.sombra(s, -92, -78, 184, 156, 14)
            forma = self.forma(-92, -78, 184, 156, 14)
            s.push_rounded_clip(forma)
            paradas = []
            for pos, x in ((0.0, "#7b2ff7"), (0.55, "#f107a3"), (1.0, "#ff9a3c")):
                p = Gsk.ColorStop()
                p.offset, p.color = pos, hexa(x)
                paradas.append(p)
            s.append_linear_gradient(Graphene.Rect().init(-92, -78, 184, 156), Graphene.Point().init(-92, -78),
                                     Graphene.Point().init(92, 78), paradas)
            for i in range(16):          # confetes do convite
                a, d = i * 2.4, 34 + (i * 37) % 62
                self.bola(s, d * 1.1 * math.cos(a), d * 0.85 * math.sin(a), 2 + i % 3, cor(BRANCO, 0.55))
            self.escrita(s, _t("É festa!"), 0, -8, 27, 800, BRANCO, centro=True)
            self.escrita(s, _t("Sábado, 20h"), 0, 20, 14, 600, cor(BRANCO, 0.9), centro=True)
            s.pop()
            s.restore()
        s.pop()


RECURSOS = (
    ("computer-symbolic", "IA no seu computador", "Baixe um modelo e converse sem internet e sem limite."),
    ("weather-overcast-symbolic", "IA potente na nuvem", "Modelos grandes na placa de vídeo grátis do Kaggle."),
    ("image-x-generic-symbolic", "Imagens e arquivos", "Arraste, cole ou capture a tela para mostrar à IA."),
    ("web-browser-symbolic", "Navegador integrado", "A IA abre páginas ao lado da conversa, e você acompanha."),
    ("starred-symbolic", "Habilidades", "Ensine tarefas prontas, como planilhas e apresentações."),
    ("security-high-symbolic", "Você no controle", "No modo somente leitura, ela lê e responde sem mexer em nada."),
)
CONTAS = (("claude", "Claude"), ("codex", "ChatGPT"), ("agy", "Google"), ("grok", "Grok"))


class BoasVindasMixin:
    bv = None           # a página, enquanto está aberta

    def _boas_vindas_se_primeira(self):
        if not self._pref("boasVindasVista"):
            self._abrir_boas_vindas()

    def _abrir_boas_vindas(self):
        if self.bv:
            return
        if self.central_aberta:
            self._fechar_central()
        carrossel = Adw.Carousel(hexpand=True, vexpand=True, allow_scroll_wheel=True, spacing=24)
        self.bv_carrossel = carrossel
        self.bv_cenas = []
        for cena, titulo, texto in (
                (Orbita(), _t("Boas-vindas aos Agentes de IA"),
                 _t("As melhores inteligências artificiais em um só lugar. Peça com as suas palavras: elas escrevem, "
                    "pesquisam, criam imagens e programam para você.")),
                (Fila(), _t("O limite acabou? A próxima continua"),
                 _t("Conecte uma ou várias contas. No Automático, quando uma chega ao limite, a seguinte assume "
                    "a mesma conversa. A ordem é você quem escolhe.")),
                (Conversa(), _t("Acompanhe cada passo"),
                 _t("Você vê o plano sendo cumprido e recebe o resultado pronto, com imagem, dentro da conversa."))):
            cena.set_vexpand(True)
            cena.set_valign(Gtk.Align.FILL)
            self.bv_cenas.append(cena)
            carrossel.append(self._bv_pagina(cena, titulo, texto))
        carrossel.append(self._bv_pagina(self._bv_recursos(), _t("Muito mais do que conversar"), None))
        carrossel.append(self._bv_pagina(self._bv_comecar(), _t("Escolha por onde começar"),
                                         _t("Dá para conectar outras depois, na Central de agentes.")))
        carrossel.connect("page-changed", self._bv_mudou)

        cab = Adw.HeaderBar(show_title=False)
        cab.set_decoration_layout("appmenu:minimize,maximize,close")
        cab.add_css_class("flat")
        self.bv_pular = Gtk.Button(label=_t("Pular"))
        self.bv_pular.add_css_class("flat")
        self.bv_pular.connect("clicked", lambda _b: self._fechar_boas_vindas())
        cab.pack_end(self.bv_pular)

        self.bv_voltar = guia.botao(_t("Voltar"), lambda: self._bv_ir(-1), False, "flat")
        self.bv_proximo = guia.botao(_t("Próximo"), lambda: self._bv_ir(1), True)
        base = Gtk.CenterBox(margin_top=8, margin_bottom=24, margin_start=24, margin_end=24)
        base.set_start_widget(self.bv_voltar)
        base.set_center_widget(Adw.CarouselIndicatorDots(carousel=carrossel))
        base.set_end_widget(self.bv_proximo)

        tv = Adw.ToolbarView(content=carrossel)
        tv.add_top_bar(cab)
        tv.add_bottom_bar(base)
        tv.add_css_class("bv")
        self.bv = Gtk.Overlay(child=Aurora())
        self.bv.add_overlay(tv)
        self.bv.set_measure_overlay(tv, True)
        self.pilha.add_named(self.bv, "boasvindas")
        self.pilha.set_visible_child_name("boasvindas")
        self._bv_mudou(carrossel, 0)
        self.bv_proximo.grab_focus()

    def _bv_pagina(self, cena, titulo, texto):
        cx = guia.coluna(cena, espaco=12)
        for m, v in (("top", 4), ("bottom", 8), ("start", 24), ("end", 24)):
            getattr(cx, f"set_margin_{m}")(v)
        cx.append(guia.texto(titulo, "title-1", "bv-titulo", centro=True))
        if texto:
            t = guia.texto(texto, "bv-texto", centro=True)
            t.set_max_width_chars(62)
            cx.append(t)
        if not isinstance(cena, Cena):      # cartões e contas: o título vem antes e a altura é a deles
            cx.remove(cena)
            cx.append(cena)
            cx.set_valign(Gtk.Align.CENTER)
        limite = Adw.Clamp(maximum_size=860, child=cx)
        limite.set_hexpand(True)
        pagina = guia.rolavel(limite)
        pagina.set_hexpand(True)       # cada tela ocupa a largura toda
        return pagina

    def _bv_recursos(self):
        grade = Adw.WrapBox(child_spacing=14, line_spacing=14, align=0.5, margin_top=14)
        for i, (icone, titulo, texto) in enumerate(RECURSOS):
            img = Gtk.Image(icon_name=icone, pixel_size=22, halign=Gtk.Align.START)
            img.add_css_class("bv-icone")
            cartao = guia.coluna(img, guia.texto(_t(titulo), "heading"), guia.texto(_t(texto), "bv-sub"),
                                 espaco=8, classe="bv-cartao")
            cartao.add_css_class(f"e{i}")
            cartao.set_size_request(250, -1)
            for t in list(cartao)[1:]:
                t.set_max_width_chars(28)
                t.set_width_chars(28)
            grade.append(cartao)
        self.bv_grade = grade
        return grade

    def _bv_comecar(self):
        lista = Gtk.ListBox(selection_mode=Gtk.SelectionMode.NONE)
        lista.add_css_class("boxed-list")
        self.bv_linhas = {}
        for aid, nome in CONTAS:
            r = Adw.ActionRow(title=_t("Entrar com a conta do %1", nome))
            r.add_prefix(marcas.imagem(marcas.icone_agente(aid, ""), 28))
            r.fim = Gtk.Image()
            r.add_suffix(r.fim)
            r.set_activatable(True)
            r.connect("activated", lambda _r, a=aid: self._entrar_agente(a))
            self.bv_linhas[aid] = r
            lista.append(r)
        gratis = Adw.ActionRow(title=_t("Começar grátis, sem conta"), activatable=True,
                               subtitle=_t("Usa o OpenCode com modelos gratuitos. O que você escreve pode ser usado para treinar esses modelos."))
        gratis.add_prefix(marcas.imagem(marcas.icone_agente("opencode", ""), 28))
        gratis.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
        gratis.connect("activated", lambda _r: self._bv_gratis())
        lista.append(gratis)
        self._boas_vindas_contas()
        cx = Adw.Clamp(maximum_size=520, child=lista, margin_top=14)
        return cx

    def _boas_vindas_contas(self):
        """Marca quais contas já entraram (chamado também quando um login termina)."""
        for aid, r in getattr(self, "bv_linhas", {}).items():
            ok = any(M.conectado(a, verificar=False) is True for a in M.AGENTES if M.base(a) == aid and M._achar(aid))
            r.set_subtitle(_t("Conectado") if ok else "")
            r.fim.set_from_icon_name("object-select-symbolic" if ok else "go-next-symbolic")
            (r.fim.add_css_class if ok else r.fim.remove_css_class)("success")

    def _bv_gratis(self):
        self._fechar_boas_vindas()
        if M._achar("opencode"):
            i = next((i for i, x in enumerate(self.dropdown_items) if x["id"] == "opencode"), None)
            if i is not None:
                self.dropdown.escolher(i)
                return
        self._comecar_gratis()

    def _bv_ir(self, passo):
        i = round(self.bv_carrossel.get_position()) + passo
        if i >= self.bv_carrossel.get_n_pages():
            self._fechar_boas_vindas()
        elif i >= 0:
            self.bv_carrossel.scroll_to(self.bv_carrossel.get_nth_page(i), True)

    def _bv_mudou(self, carrossel, i):
        ultima = i == carrossel.get_n_pages() - 1
        self.bv_voltar.set_opacity(1 if i else 0)
        self.bv_voltar.set_sensitive(i > 0)
        self.bv_pular.set_visible(not ultima)
        self.bv_proximo.set_label(_t("Começar a conversar") if ultima else _t("Próximo"))
        for j, c in enumerate(self.bv_cenas):      # só a cena à vista se mexe
            c.animando = j == i
            if j == i:
                c.recomecar()
            else:
                c._parar()
        (self.bv_grade.add_css_class if i == 3 else self.bv_grade.remove_css_class)("entra")

    def _bv_tecla(self, keyval):
        if keyval == Gdk.KEY_Escape:
            self._fechar_boas_vindas()
        elif keyval in (Gdk.KEY_Right, Gdk.KEY_Page_Down):
            if round(self.bv_carrossel.get_position()) < self.bv_carrossel.get_n_pages() - 1:
                self._bv_ir(1)
        elif keyval in (Gdk.KEY_Left, Gdk.KEY_Page_Up):
            self._bv_ir(-1)
        else:
            return False
        return True

    def _fechar_boas_vindas(self):
        if not self.bv:
            return
        velho, self.bv = self.bv, None
        self.bv_linhas = {}
        self._gravar_pref("boasVindasVista", True)
        self.pilha.set_visible_child_name("chat")
        GLib.timeout_add(250, lambda: (self.pilha.remove(velho), False)[1])   # depois do esmaecer
        self.text_input.grab_focus()


CSS = """
.bv, .bv headerbar, .bv .top-bar, .bv .bottom-bar { background: none; box-shadow: none; border: none; }
.bv undershoot { background: none; box-shadow: none; }
.bv-titulo { font-size: 30px; font-weight: 800; }
.bv-texto { font-size: 16px; color: alpha(@window_fg_color, 0.78); }
.bv-sub { font-size: 13px; color: alpha(@window_fg_color, 0.7); }
.bv-cartao { padding: 18px; border-radius: 18px; background-color: alpha(@window_bg_color, 0.72);
  border: 1px solid alpha(@window_fg_color, 0.10); }
.bv-icone { padding: 10px; border-radius: 12px; background-color: alpha(@accent_bg_color, 0.18); color: @simba_destaque; }
@keyframes bv-sobe { from { opacity: 0; transform: translateY(26px) scale(0.95); } to { opacity: 1; transform: none; } }
.entra .bv-cartao { animation: bv-sobe 420ms cubic-bezier(0.2, 0.9, 0.3, 1.1) both; }
""" + "".join(f".entra .bv-cartao.e{i} {{ animation-delay: {i * 90}ms; }}\n" for i in range(len(RECURSOS)))
