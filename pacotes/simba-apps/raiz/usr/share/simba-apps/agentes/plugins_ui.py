"""Área Plugins da Central: a lista de plugins e a tela do Higgsfield (os outros: plugins_mais_ui.py).

A tela leva a pessoa do zero ao vídeo pronto: preparar → entrar na conta → criar. Tudo que fala com
a internet roda fora da interface; o que já foi pedido continua mesmo com a tela fechada (plugins.Vigia).
"""
from pathlib import Path
import shutil
import subprocess
import threading
import time

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gio, GLib, Gtk, Pango  # noqa: E402

import anexos  # noqa: E402
import guia  # noqa: E402
import login_motor as L  # noqa: E402
import marcas  # noqa: E402
import plugins as P  # noqa: E402
import video  # noqa: E402
from simba_i18n import t as _t  # noqa: E402

ICONE = "camera-video-symbolic"
SOBRE = {
    "higgsfield": "Cria vídeos por IA a partir de um texto ou de uma foto, com Seedance, Kling, Veo e outros.",
    "github": "Guarda, publica e acompanha os projetos que os agentes fazem com você.",
    "google-drive": "Os agentes leem os documentos que você escolher e guardam lá o que fizerem.",
    "canva": "Cria posts, apresentações e cartazes que você termina de editar no Canva.",
    "telegram": "Avisos, arquivos e perguntas dos agentes no seu celular.",
}
IDEIAS = [
    ("Produto girando", "Uma garrafa de perfume girando devagar sobre pedra preta molhada, luz de estúdio, gotas de água, "
                        "câmera se aproximando, estilo comercial"),
    ("Cidade à noite", "Câmera voando baixo por uma rua de São Paulo à noite depois da chuva, reflexos de neon no asfalto, "
                       "estilo cinema"),
    ("Animal fofo", "Um gato cinza astronauta flutuando dentro de uma nave, olhando a Terra pela janela, luz suave, "
                    "movimento lento"),
]
NO_CHAT = [
    "Crie um vídeo de 5 segundos no Higgsfield mostrando ",
    "Anime esta foto no Higgsfield (vou anexar a imagem): ",
    "Escreva um roteiro curto e crie os vídeos de cada cena no Higgsfield sobre ",
]
ESTADOS = {"queued": "Na fila do Higgsfield…", "completed": "Baixando o vídeo…"}


def num(v):
    return f"{v:,.2f}".rstrip("0").rstrip(".").replace(",", " ").replace(".", ",")


def _fora(func, pronto):
    """Roda fora da interface e entrega (resultado, erro) nela."""
    def alvo():
        try:
            r, e = func(), None
        except P.Erro as x:
            r, e = None, x
        except Exception as x:  # noqa: BLE001 — a tela não pode ficar girando para sempre
            r, e = None, P.Erro("Aconteceu um erro inesperado. Tente de novo.", "outro", str(x))
        GLib.idle_add(lambda: (pronto(r, e), False)[1])
    threading.Thread(target=alvo, daemon=True).start()


def _abrir_site(url):
    try:
        Gio.AppInfo.launch_default_for_uri(url, None)
        return True
    except GLib.Error:
        return False


def _limpar(cx):
    while (f := cx.get_first_child()) is not None:
        cx.remove(f)


def _rotulo(txt, *classes, **props):
    w = Gtk.Label(label=txt, xalign=0, **props)
    for c in classes:
        w.add_css_class(c)
    return w


def _icone(tam=28, ok=False, marca=None):
    marcas.registrar()
    i = Gtk.Image(icon_name=ICONE if marca in (None, "higgsfield") else f"simba-plugin-{marca}-symbolic", pixel_size=tam, halign=Gtk.Align.CENTER, valign=Gtk.Align.CENTER)
    i.add_css_class("guia-icone")
    if ok:
        i.add_css_class("ok")
    return i


def _linha(titulo, sub="", *sufixos, acao=None):
    r = Adw.ActionRow(title=GLib.markup_escape_text(titulo), subtitle=GLib.markup_escape_text(sub))
    for s in sufixos:
        s.set_valign(Gtk.Align.CENTER)
        r.add_suffix(s)
    if acao:
        r.set_activatable(True)
        r.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
        r.connect("activated", lambda _r: acao())
    return r


def _botao(txt, acao, *classes):
    b = Gtk.Button(label=txt)
    for c in classes:
        b.add_css_class(c)
    b.connect("clicked", lambda _b: acao())
    return b


class TelaPlugins(Adw.Bin):
    """`usar(texto)` volta ao chat com o texto no campo; `vigia` acompanha os vídeos em andamento."""

    def __init__(self, usar, vigia, avisar):
        super().__init__()
        self.usar, self.vigia, self.avisar = usar, vigia, avisar
        self.pilha = Gtk.Stack(transition_type=Gtk.StackTransitionType.SLIDE_LEFT_RIGHT, transition_duration=160)
        self.lista = guia.coluna(espaco=18)
        self._margens(self.lista)
        self.pilha.add_named(guia.rolavel(self._clamp(self.lista)), "lista")
        import plugins_mais_ui      # aqui: ele usa as peças deste arquivo
        self.hf = TelaHiggsfield(self)
        self.telas = {"higgsfield": self.hf}
        self.telas.update((nome, tela(self)) for nome, tela in plugins_mais_ui.TELAS.items())
        for nome, tela in self.telas.items():
            self.pilha.add_named(tela, nome)
        self.set_child(self.pilha)
        self._montar_lista()

    @staticmethod
    def _margens(cx):
        for m, v in (("top", 26), ("bottom", 40), ("start", 24), ("end", 24)):
            getattr(cx, f"set_margin_{m}")(v)

    @staticmethod
    def _clamp(filho, largura=860):
        return Adw.Clamp(maximum_size=largura, tightening_threshold=largura - 100, child=filho)

    def _montar_lista(self):
        _limpar(self.lista)
        self.lista.append(guia.coluna(
            _rotulo(_t("Plugins"), "central-titulo"),
            guia.texto(_t("Serviços que dão novos poderes aos agentes. Conecte uma vez e use na conversa ou por aqui."),
                       "central-sub"), espaco=4))
        for p in P.TODOS:
            self.lista.append(self._cartao(p))

    def _cartao(self, p):
        b = Gtk.Button()
        b.add_css_class("central-cartao")
        cx = Gtk.Box(spacing=16)
        cx.append(_icone(26, marca=p.id))
        textos = guia.coluna(_rotulo(p.nome, "central-nome"), guia.texto(_t(SOBRE[p.id]), "central-sub"), espaco=2)
        textos.set_hexpand(True)
        textos.set_valign(Gtk.Align.CENTER)
        cx.append(textos)
        if p.disponivel():
            txt, classe = _t("Pronto"), "ok"
        elif p.instalado() and not p.ligado():
            txt, classe = _t("Desligado"), "neutro"
        elif p is P.HIGGSFIELD and p.instalado():
            txt, classe = _t("Falta entrar na conta"), "aviso"
        else:
            txt, classe = _t("Conectar"), "neutro"
        cx.append(_rotulo(txt, "central-pilula", classe, valign=Gtk.Align.CENTER))
        b.set_child(cx)
        b.connect("clicked", lambda _b: self.ir(p.id))
        return b

    def abrir(self):
        self._montar_lista()
        self.vigia.acordar()
        if (t := self.atual()) is not None:
            t.abrir()

    def atual(self):
        return self.telas.get(self.pilha.get_visible_child_name())

    def ir(self, nome):
        self.pilha.set_visible_child_name(nome)
        if nome in self.telas:
            self.telas[nome].abrir()
        else:
            self._montar_lista()

    def voltar(self):
        """Esc: do plugin para a lista. False se já estava na lista."""
        if self.pilha.get_visible_child_name() == "lista":
            return False
        self.ir("lista")
        return True

    def fechar(self):
        for t in self.telas.values():
            t.parar_login()
            t.viva = False


class TelaHiggsfield(Gtk.Box):
    def __init__(self, dona):
        super().__init__(orientation=Gtk.Orientation.VERTICAL)
        self.dona, self.h = dona, P.HIGGSFIELD
        self.viva = True
        self.etapa = None
        self.conta = {}
        self.sessao = None
        self.imagem = None
        self.custo_seq = self.custo_id = 0
        self.custo = None
        self.enviando = False
        self.cartoes = {}
        voltar = Gtk.Button(halign=Gtk.Align.START)
        voltar.set_child(Adw.ButtonContent(icon_name="go-previous-symbolic", label=_t("Plugins")))
        voltar.add_css_class("flat")
        voltar.connect("clicked", lambda _b: dona.voltar())
        for m, v in (("top", 6), ("start", 12)):
            getattr(voltar, f"set_margin_{m}")(v)
        self.append(voltar)
        self.corpo = guia.coluna(espaco=22)
        dona._margens(self.corpo)
        self.corpo.set_margin_top(6)
        self.rolagem = guia.rolavel(dona._clamp(self.corpo))
        self.append(self.rolagem)

    # ── em que ponto a pessoa está ───────────────────────────────────────────
    def abrir(self):
        if self.sessao is not None or self.etapa == "instalando":
            return      # no meio do login: não recomeça porque a pessoa foi ao navegador e voltou
        if self.etapa is None:
            self._partes(Adw.Spinner(halign=Gtk.Align.CENTER, width_request=36, height_request=36))
        self.atualizar()

    lido = 0.0

    def atualizar(self):
        self.lido = time.monotonic()

        def pronto(r, erro):
            if not self.viva or self.sessao is not None:
                return
            r = r or {"etapa": "erro", "erro": str(erro), "detalhe": erro.detalhe}
            if r["etapa"] == "pronto":
                self.conta = r["conta"]
                if self.etapa == "pronto":      # não desfaz o que a pessoa está escrevendo
                    self._por_conta()
                    self._galeria()
                    if not self.custo_id:
                        self._botao_criar(calculando=self.calculando)
                    return
            elif self.etapa == "pronto" and r["etapa"] == "erro":
                self.dona.avisar(_t(r["erro"]))
                return
            self._mostrar(r)
        _fora(self.h.estado, pronto)

    def _partes(self, *partes):
        _limpar(self.corpo)
        for p in partes:
            if p is not None:
                self.corpo.append(p)

    def _mostrar(self, r):
        self.etapa = r["etapa"]
        getattr(self, f"_tela_{self.etapa}")(r)

    def _abertura(self, passo, titulo, texto, ok=False):
        return guia.coluna(guia.Trilha([_t("Preparar"), _t("Entrar na conta"), _t("Criar vídeos")], passo), _icone(34, ok),
                           guia.texto(titulo, "title-2", centro=True), guia.texto(texto, "login-texto", centro=True), espaco=14)

    def _tela_erro(self, r):
        s = guia.Situacao(_t(r["erro"]), "erro")
        b = guia.botao(_t("Tentar de novo"), self._recomecar, True)
        b.set_halign(Gtk.Align.CENTER)
        s.set_tooltip_text(r.get("detalhe") or None)
        self._partes(_icone(34), s, b)

    def _recomecar(self):
        self.etapa = None
        self.abrir()

    # 1. preparar
    def _tela_instalar(self, _r=None):
        self.situacao = guia.Situacao()
        self.situacao.set_visible(False)
        self.btn_instalar = guia.botao(_t("Começar"), self._instalar, True)
        self.btn_instalar.set_halign(Gtk.Align.CENTER)
        g = Adw.PreferencesGroup(title=_t("O que você precisa saber"))
        for icone, tit, sub in (
                ("avatar-default-symbolic", _t("Uma conta do Higgsfield"), _t("Dá para criar na hora, com Google ou e-mail.")),
                ("starred-symbolic", _t("Um plano com créditos"), _t("Criar vídeos exige um plano pago do Higgsfield (Basic ou maior). O custo de cada vídeo aparece antes de criar.")),
                ("channel-secure-symbolic", _t("Sua senha fica no site deles"), _t("O login acontece no navegador. O Simba não vê a sua senha."))):
            li = _linha(tit, sub)
            li.add_prefix(Gtk.Image.new_from_icon_name(icone))
            g.add(li)
        self._partes(self._abertura(0, _t("Vídeos por IA com o Higgsfield"),
                                    _t("Descreva uma cena ou escolha uma foto, e receba o vídeo pronto aqui e na conversa.")),
                     self.btn_instalar, self.situacao, g)

    def _instalar(self):
        self.etapa = "instalando"
        self.btn_instalar.set_sensitive(False)
        self.situacao.set_visible(True)
        self.situacao.dizer(_t("Preparando…"))

        def pronto(_r, erro):
            if not self.viva:
                return
            if erro:
                self.etapa = "instalar"
                self.btn_instalar.set_sensitive(True)
                self.btn_instalar.set_label(_t("Tentar de novo"))
                self.situacao.dizer(_t(str(erro)), "erro")
                return
            self.etapa = None
            self.atualizar()
        _fora(lambda: self.h.instalar(lambda t: GLib.idle_add(lambda: (self.situacao.dizer(_t(t)), False)[1])), pronto)

    # 2. entrar
    def _tela_entrar(self, _r=None):
        self.url = None
        self.quer_abrir = False
        self.btn_abrir = guia.botao(_t("Abrir a página do Higgsfield"), self._abrir_login, True)
        self.btn_copiar = guia.botao(_t("Copiar endereço"), self._copiar, False, "flat")
        self.btn_copiar.set_visible(False)
        botoes = Gtk.Box(spacing=8, halign=Gtk.Align.CENTER)
        botoes.append(self.btn_abrir)
        botoes.append(self.btn_copiar)
        self.situacao = guia.Situacao()
        self.situacao.set_visible(False)
        passos = guia.coluna(guia.instrucoes([
            _t("Clique em <b>Abrir a página do Higgsfield</b>."),
            _t("Entre com a sua conta. Se ainda não tem, escolha Google ou digite o seu e-mail: ela é criada na hora."),
            _t("Se a página pedir permissão, clique em <b>Allow</b> (permitir)."),
            _t("Volte para cá. Esta tela percebe sozinha e segue em frente."),
        ]), classe="guia-cartao")
        self._partes(self._abertura(1, _t("Entre na sua conta"), _t("Leva cerca de um minuto e só precisa ser feito uma vez.")),
                     passos, botoes, self.situacao)

    def _abrir_login(self):
        if self.url:
            self._ao_navegador()
            return
        if self.sessao is not None:
            return
        self.quer_abrir = True
        self.btn_abrir.set_sensitive(False)
        self.situacao.set_visible(True)
        self.situacao.dizer(_t("Preparando a página…"))
        s = None

        def avisar(tipo, valor):
            GLib.idle_add(lambda: (self._login_evento(s, tipo, valor), False)[1])
        s = L.Sessao(self.h.comando_login(), self.h.ambiente(), avisar)
        self.sessao = s
        s.iniciar()

    def _login_evento(self, s, tipo, valor):
        if s is not self.sessao or not self.viva:
            return
        if tipo == "url":
            self.url = valor
            self.btn_copiar.set_visible(True)
            if self.quer_abrir:
                self.quer_abrir = False
                self._ao_navegador()
        elif tipo == "fim":
            self.sessao = self.url = None
            if valor[0] == 0:
                self.situacao.dizer(_t("Conferindo a conta…"))
                self._entrou()
            else:
                self.btn_abrir.set_sensitive(True)
                self.btn_abrir.set_label(_t("Tentar de novo"))
                self.btn_copiar.set_visible(False)
                self.situacao.dizer(_t("O login não foi concluído. Tente de novo."), "erro")
                self.situacao.set_tooltip_text(valor[1] or None)

    def _ao_navegador(self):
        self.btn_abrir.set_sensitive(True)
        if _abrir_site(self.url):
            self.btn_abrir.set_label(_t("Abrir de novo"))
            self.situacao.dizer(_t("Esperando você entrar na página que abriu…"))
        else:
            self.situacao.dizer(_t("Não deu para abrir o navegador. Copie o endereço e abra você mesmo."), "erro")

    def _copiar(self):
        if self.url:
            self.get_clipboard().set(self.url)
            self.dona.avisar(_t("Endereço copiado"))

    def _entrou(self):
        def guia_dos_agentes():
            try:
                self.h.instalar_skill()
            except Exception:  # noqa: BLE001 — é um extra: sem ele o plugin funciona igual
                pass
        threading.Thread(target=guia_dos_agentes, daemon=True).start()
        self.dona.trazer_janela()
        self.atualizar()

    def parar_login(self):
        s, self.sessao = self.sessao, None
        if s is not None:
            s.parar()

    # 2b. mais de um espaço de trabalho
    def _tela_espaco(self, _r=None):
        g = Adw.PreferencesGroup(title=_t("Seus espaços de trabalho"))
        s = guia.Situacao(_t("Carregando…"))
        self._partes(self._abertura(1, _t("De onde saem os créditos?"),
                                    _t("Sua conta tem mais de um espaço de trabalho. Escolha qual vai pagar os vídeos.")), s, g)

        def pronto(r, erro):
            if not self.viva or self.etapa != "espaco":
                return
            if erro or not r:
                s.dizer(_t(str(erro)) if erro else _t("Nenhum espaço encontrado. Abra o site do Higgsfield uma vez e tente de novo."), "erro")
                g.add(_linha(_t("Tentar de novo"), acao=self._recomecar))
                return
            s.set_visible(False)
            for e in r:
                sub = " · ".join(x for x in (e["plano"].capitalize(), _t("%1 créditos", num(e["creditos"]))
                                             if isinstance(e["creditos"], (int, float)) else "") if x)
                g.add(_linha(e["nome"] or _t("Pessoal"), sub, acao=lambda i=e["id"]: self._usar_espaco(i)))
        _fora(self.h.espacos, pronto)

    def _usar_espaco(self, ident):
        def pronto(_r, erro):
            if erro:
                self.dona.avisar(_t(str(erro)))
            self._recomecar()
        _fora(lambda: self.h.escolher_espaco(ident), pronto)

    # 3. criar
    def _tela_pronto(self, _r=None):
        self.cartoes = {}
        self.cx_conta = guia.coluna(espaco=10)
        self.cx_videos = guia.coluna(espaco=14)
        self._partes(self.cx_conta, self._formulario(), self.cx_videos, self._no_chat(), self._ajustes())
        self._por_conta()
        self._galeria()
        self._preco()

    def _por_conta(self):
        _limpar(self.cx_conta)
        c = self.conta
        topo = Gtk.Box(spacing=16)
        topo.append(_icone(28, True))
        nomes = guia.coluna(_rotulo("Higgsfield", "central-titulo"),
                            _rotulo(" · ".join(x for x in (c.get("email"), c.get("plano").capitalize() if c.get("plano") else "") if x)
                                    or _t("Conta conectada"), "central-sub", ellipsize=Pango.EllipsizeMode.END), espaco=2)
        nomes.set_hexpand(True)
        nomes.set_valign(Gtk.Align.CENTER)
        topo.append(nomes)
        cred = c.get("creditos")
        if cred is not None:
            q = guia.coluna(_rotulo(num(cred), "central-titulo", halign=Gtk.Align.END),
                            _rotulo(_t("créditos"), "central-sub", halign=Gtk.Align.END), espaco=0)
            q.set_valign(Gtk.Align.CENTER)
            topo.append(q)
        self.cx_conta.append(topo)
        gratis = c.get("plano", "").lower() == "free"
        if gratis or (cred is not None and cred <= 0):
            s = guia.Situacao(_t("A conta está conectada, mas o plano gratuito não cria vídeos por aqui. Assine o Basic ou um "
                                 "maior no site e volte: esta tela se atualiza sozinha.") if gratis else
                              _t("Sua conta está sem créditos. Compre mais no site para continuar criando."), "erro")
            s.append(_botao(_t("Ver planos"), lambda: _abrir_site(self.h.PRECOS), "suggested-action"))
            self.cx_conta.append(s)

    def _formulario(self):
        self.texto = Gtk.TextView(wrap_mode=Gtk.WrapMode.WORD_CHAR, top_margin=12, bottom_margin=12, left_margin=14,
                                  right_margin=14, accepts_tab=False)
        self.texto.add_css_class("plugin-texto")
        self.texto.update_property([Gtk.AccessibleProperty.LABEL], [_t("Descrição do vídeo")])
        self.texto.get_buffer().connect("changed", lambda _b: self._mudou())
        self.dica = _rotulo(_t("Descreva a cena: o que aparece, como a câmera se move, a luz e o estilo."), "central-sub",
                            valign=Gtk.Align.START, wrap=True, can_target=False)
        for m, v in (("top", 13), ("start", 15), ("end", 15)):
            getattr(self.dica, f"set_margin_{m}")(v)
        rol = Gtk.ScrolledWindow(hscrollbar_policy=Gtk.PolicyType.NEVER, min_content_height=104, max_content_height=220,
                                 propagate_natural_height=True, child=self.texto)
        campo = Gtk.Overlay(child=rol)
        campo.add_overlay(self.dica)
        campo.add_css_class("plugin-campo")
        campo.set_overflow(Gtk.Overflow.HIDDEN)
        ideias = Adw.WrapBox(child_spacing=8, line_spacing=8)
        for nome, txt in IDEIAS:
            ideias.append(_botao(_t(nome), lambda t=txt: self._por_texto(_t(t)), "pill", "plugin-ideia"))

        g = Adw.PreferencesGroup()
        self.linha_imagem = _linha(_t("Começar de uma foto"), _t("Opcional. O vídeo dá movimento à imagem."))
        self.btn_sem_imagem = Gtk.Button(icon_name="window-close-symbolic", valign=Gtk.Align.CENTER, visible=False,
                                         tooltip_text=_t("Tirar a foto"))
        self.btn_sem_imagem.add_css_class("flat")
        self.btn_sem_imagem.connect("clicked", lambda _b: self._por_imagem(None))
        self.linha_imagem.add_suffix(self.btn_sem_imagem)
        esc = _botao(_t("Escolher"), self._escolher_imagem)
        esc.set_valign(Gtk.Align.CENTER)
        self.linha_imagem.add_suffix(esc)
        g.add(self.linha_imagem)
        self.op_modelo = Adw.ComboRow(title=_t("Modelo"), model=Gtk.StringList(strings=[m["nome"] for m in P.MODELOS]))
        self.op_duracao = Adw.ComboRow(title=_t("Duração"))
        self.op_formato = Adw.ComboRow(title=_t("Formato"), subtitle=_t("Deitado para TV e YouTube, em pé para Reels e TikTok."))
        self.op_resolucao = Adw.ComboRow(title=_t("Qualidade da imagem"))
        for r in (self.op_modelo, self.op_duracao, self.op_formato, self.op_resolucao):
            g.add(r)
        self._por_modelo()
        self.op_modelo.connect("notify::selected", lambda *_: (self._por_modelo(), self._mudou()))
        for r in (self.op_duracao, self.op_formato, self.op_resolucao):
            r.connect("notify::selected", lambda *_: self._mudou())

        self.lbl_custo = guia.texto("", "central-sub")
        self.lbl_custo.set_hexpand(True)
        self.btn_criar = guia.botao(_t("Criar vídeo"), self._criar, True)
        self.btn_planos = guia.botao(_t("Ver planos"), lambda: _abrir_site(self.h.PRECOS))
        self.btn_planos.set_visible(False)
        fim = Gtk.Box(spacing=12)
        for w in (self.lbl_custo, self.btn_planos, self.btn_criar):
            fim.append(w)
        return guia.coluna(_rotulo(_t("Criar um vídeo"), "title-4"), campo, ideias, g, fim, espaco=14)

    @property
    def modelo(self):
        return P.MODELOS[self.op_modelo.get_selected()]

    def _por_modelo(self):
        m = self.modelo
        self.op_modelo.set_subtitle(_t(m["sobre"]))
        nomes = {"16:9": _t("Deitado (16:9)"), "9:16": _t("Em pé (9:16)"), "1:1": _t("Quadrado (1:1)")}
        self.op_duracao.set_model(Gtk.StringList(strings=[_t("%1 segundos", d) for d in m["duracao"]]))
        self.op_formato.set_model(Gtk.StringList(strings=[nomes[f] for f in m["formato"]]))
        self.op_resolucao.set_model(Gtk.StringList(strings=[r.upper() if r == "4k" else r for r in m["resolucao"]]))
        self.op_resolucao.set_visible(bool(m["resolucao"]))

    def _opcoes(self):
        m = self.modelo

        def de(linha, valores):
            i = linha.get_selected()
            return valores[i] if i < len(valores) else (valores[0] if valores else None)
        return {"duracao": de(self.op_duracao, m["duracao"]), "formato": de(self.op_formato, m["formato"]),
                "resolucao": de(self.op_resolucao, m["resolucao"]), "imagem": self.imagem}

    def _prompt(self):
        b = self.texto.get_buffer()
        return b.get_text(b.get_start_iter(), b.get_end_iter(), False).strip()

    def _por_texto(self, txt):
        self.texto.get_buffer().set_text(txt)
        self.texto.grab_focus()

    def _escolher_imagem(self):
        d = Gtk.FileDialog(title=_t("Escolher a foto"))
        f = Gtk.FileFilter(name=_t("Imagens"))
        for x in ("image/png", "image/jpeg", "image/webp"):
            f.add_mime_type(x)
        d.set_default_filter(f)

        def pronto(dlg, res):
            try:
                self._por_imagem(dlg.open_finish(res).get_path())
            except GLib.Error:
                pass
        d.open(self.get_root(), None, pronto)

    def _por_imagem(self, caminho):
        self.imagem = caminho
        self.linha_imagem.set_subtitle(GLib.markup_escape_text(Path(caminho).name if caminho else
                                                               _t("Opcional. O vídeo dá movimento à imagem.")))
        self.btn_sem_imagem.set_visible(bool(caminho))
        self._mudou()

    # preço antes de criar
    def _mudou(self):
        self.dica.set_visible(self.texto.get_buffer().get_char_count() == 0)
        if self.custo_id:
            GLib.source_remove(self.custo_id)
        self.custo_seq += 1      # o cálculo que estiver a caminho é do pedido antigo
        self.custo_id = GLib.timeout_add(900, self._preco)
        self._botao_criar(calculando=True)

    def _botao_criar(self, calculando=False):
        tem = bool(self._prompt())
        saldo = self.conta.get("creditos")
        falta = not calculando and self.custo is not None and saldo is not None and self.custo > saldo
        self.calculando = calculando
        self.btn_criar.set_sensitive(tem and not calculando and not self.enviando and not falta)
        self.btn_planos.set_visible(tem and falta)
        if self.enviando:
            self.lbl_custo.set_label(_t("Enviando o pedido…"))
        elif not tem:
            self.lbl_custo.set_label(_t("O custo aparece aqui antes de criar."))
        elif calculando:
            self.lbl_custo.set_label(_t("Calculando o custo…"))
        elif self.custo is None:
            self.lbl_custo.set_label(self.erro_custo or _t("O Higgsfield não informou o custo."))
        elif falta:
            self.lbl_custo.set_label(_t("Custa %1 créditos e você tem %2.", num(self.custo), num(saldo)))
        else:
            self.lbl_custo.set_label(_t("Vai gastar %1 créditos.", num(self.custo)))

    erro_custo = ""
    calculando = False

    def _preco(self):
        self.custo_id = 0
        prompt = self._prompt()
        if not prompt:
            self._botao_criar()
            return False
        self.custo_seq += 1
        seq, m, op = self.custo_seq, self.modelo["id"], self._opcoes()

        def pronto(r, erro):
            if not self.viva or seq != self.custo_seq:
                return
            self.custo, self.erro_custo = r, _t(str(erro)) if erro else ""
            if erro and erro.tipo in ("login", "espaco"):
                self._recomecar()
                return
            self._botao_criar()
        _fora(lambda: self.h.custo(m, prompt, **op), pronto)
        return False

    def _criar(self):
        if self.enviando or not self._prompt():
            return
        if self.custo is not None:
            self._enviar()
            return
        d = Adw.AlertDialog(heading=_t("Criar sem saber o custo?"),
                            body=_t("O Higgsfield não informou quantos créditos este vídeo gasta."))
        d.add_response("nao", _t("Cancelar"))
        d.add_response("sim", _t("Criar assim mesmo"))
        d.connect("response", lambda _d, r: self._enviar() if r == "sim" else None)
        d.present(self.get_root())

    def _enviar(self):
        self.enviando = True
        self._botao_criar()
        m, prompt, op = self.modelo["id"], self._prompt(), self._opcoes()

        def pronto(_r, erro):
            self.enviando = False
            if not self.viva:
                return
            if erro:
                self.custo, self.erro_custo = None, _t(str(erro))
                self._botao_criar()
                self.lbl_custo.set_tooltip_text(erro.detalhe or None)
                return
            self.dona.avisar(_t("Pedido enviado. Você pode fechar esta tela: eu aviso quando ficar pronto."))
            self.dona.vigia.acordar()
            self._botao_criar()
            self._galeria()
            self.atualizar()
        _fora(lambda: self.h.criar(m, prompt, **op), pronto)

    # ── vídeos ───────────────────────────────────────────────────────────────
    def mudou(self):
        """O vigia trouxe novidade de algum pedido."""
        if self.viva and self.etapa == "pronto":
            self._galeria()
            self.atualizar()

    def _galeria(self):
        todos = self.h.trabalhos()[:12]
        if not self.cx_videos.get_first_child():
            topo = Gtk.Box(spacing=8)
            topo.append(_rotulo(_t("Seus vídeos"), "title-4", hexpand=True))
            topo.append(_botao(_t("Abrir a pasta"), self._abrir_pasta, "flat"))
            self.cx_videos.append(topo)
            self.lista_videos = guia.coluna(espaco=14)
            self.cx_videos.append(self.lista_videos)
        self.cx_videos.set_visible(bool(todos))
        # só troca o cartão que mudou: um vídeo tocando não recomeça
        vivos = {}
        antes = None
        for t in todos:
            existe = bool(t.get("arquivo")) and Path(t["arquivo"]).is_file()
            marca = (t.get("status"), t.get("arquivo"), t.get("erro"), existe)
            velho = self.cartoes.get(t["id"])
            if velho and velho[0] == marca:
                w = velho[1]
                self.lista_videos.reorder_child_after(w, antes)
            else:
                if velho:
                    self.lista_videos.remove(velho[1])
                w = self._cartao(t, existe)
                self.lista_videos.insert_child_after(w, antes)
            vivos[t["id"]] = (marca, w)
            antes = w
        for jid, (_m, w) in self.cartoes.items():
            if jid not in vivos:
                self.lista_videos.remove(w)
        self.cartoes = vivos

    def _cartao(self, t, existe):
        cx = guia.coluna(espaco=10, classe="guia-cartao")
        m = P.modelo(t.get("modelo"))
        partes = [m["nome"] if m else t.get("modelo", ""), f"{t['duracao']} s" if t.get("duracao") else "", t.get("formato") or "",
                  time.strftime("%d/%m %H:%M", time.localtime(t.get("criado", 0)))]
        desc = guia.texto(t.get("prompt", ""))
        desc.set_lines(2)
        desc.set_ellipsize(Pango.EllipsizeMode.END)
        cx.append(desc)
        cx.append(_rotulo(" · ".join(x for x in partes if x), "central-sub"))
        if t.get("erro"):
            cx.append(guia.Situacao(_t(t["erro"]), "erro"))
        elif not t.get("arquivo"):
            cx.append(guia.Situacao(_t(ESTADOS.get(t.get("status"), "Criando o vídeo… Costuma levar alguns minutos."))))
            return cx
        elif not existe:
            cx.append(guia.Situacao(_t("O arquivo foi apagado ou mudou de lugar."), "info"))
        elif anexos.eh_video(t["arquivo"]):
            cx.append(video.QuadroVideo(t["arquivo"], 520, 340, nome=_t("Vídeo do Higgsfield")))
        acoes = Adw.WrapBox(child_spacing=6, line_spacing=4)
        if existe:
            acoes.append(_botao(_t("Usar no chat"), lambda: self.dona.usar(_t("Sobre o vídeo %1: ", t["arquivo"])), "flat"))
        acoes.append(_botao(_t("Usar a mesma descrição"), lambda: self._repetir(t), "flat"))
        acoes.append(_botao(_t("Tirar da lista"), lambda: (self.h.esquecer(t["id"]), self._galeria()), "flat"))
        cx.append(acoes)
        return cx

    def _repetir(self, t):
        i = next((i for i, m in enumerate(P.MODELOS) if m["id"] == t.get("modelo")), None)
        if i is not None:
            self.op_modelo.set_selected(i)
        self._por_texto(t.get("prompt", ""))
        self.rolagem.get_vadjustment().set_value(0)

    def _abrir_pasta(self):
        p = self.h.pasta_videos()
        p.mkdir(parents=True, exist_ok=True)
        _abrir_site(p.as_uri())

    # ── no chat, ajustes ─────────────────────────────────────────────────────
    def _no_chat(self):
        g = Adw.PreferencesGroup(title=_t("Também funciona na conversa"),
                                 description=_t("Peça com as suas palavras. O agente mostra o custo, espera você confirmar e entrega o vídeo na conversa."))
        for txt in NO_CHAT:
            g.add(_linha(_t(txt).strip().rstrip(":") + "…", acao=lambda x=txt: self.dona.usar(_t(x))))
        return g

    def _ajustes(self):
        g = Adw.PreferencesGroup(title=_t("Ajustes"))
        usar = Adw.SwitchRow(title=_t("Usar nos agentes"), subtitle=_t("Os agentes podem criar vídeos quando você pedir na conversa."),
                             active=self.h.ligado())
        usar.connect("notify::active", lambda s, _p: _fora(lambda v=s.get_active(): self.h.ligar(v), lambda *_: None))
        g.add(usar)
        self.linha_versao = _linha(_t("Programa do Higgsfield"), _t("Versão %1", self.h.versao() or "?"))
        self.btn_atualizar = _botao(_t("Atualizar"), self._atualizar_programa)
        self.btn_atualizar.set_valign(Gtk.Align.CENTER)
        self.btn_atualizar.set_visible(False)
        self.linha_versao.add_suffix(self.btn_atualizar)
        g.add(self.linha_versao)
        g.add(_linha(_t("Planos e créditos"), _t("Abre o site do Higgsfield"), acao=lambda: _abrir_site(self.h.PRECOS)))
        g.add(_linha(_t("Trocar de conta"), _t("Sai desta conta neste computador."), _botao(_t("Sair"), self._sair)))
        g.add(_linha(_t("Remover o plugin"), _t("Apaga o programa e o login. Seus vídeos ficam na pasta."),
                     _botao(_t("Remover"), self._remover, "destructive-action")))

        def pronto(nova, erro):
            if self.viva and not erro and nova != self.h.versao():
                self.linha_versao.set_subtitle(_t("Versão %1. A %2 está disponível.", self.h.versao() or "?", nova))
                self.btn_atualizar.set_visible(True)
        _fora(self.h.versao_nova, pronto)
        return g

    def _atualizar_programa(self):
        self.btn_atualizar.set_sensitive(False)

        def pronto(v, erro):
            if not self.viva:
                return
            self.btn_atualizar.set_sensitive(True)
            if erro:
                self.dona.avisar(_t(str(erro)))
                return
            self.btn_atualizar.set_visible(False)
            self.linha_versao.set_subtitle(_t("Versão %1", v))
        _fora(self.h.instalar, pronto)

    def _sair(self):
        _fora(self.h.sair, lambda _r, erro: self.dona.avisar(_t(str(erro))) if erro else self._recomecar())

    def _remover(self):
        d = Adw.AlertDialog(heading=_t("Remover o Higgsfield?"),
                            body=_t("Sai da conta e apaga o programa deste computador. A conta no site e os seus vídeos continuam."))
        d.add_response("nao", _t("Cancelar"))
        d.add_response("sim", _t("Remover"))
        d.set_response_appearance("sim", Adw.ResponseAppearance.DESTRUCTIVE)
        d.connect("response", lambda _d, r: _fora(self.h.remover, lambda *_: self._recomecar()) if r == "sim" else None)
        d.present(self.get_root())


class PluginsMixin:
    tela_plugins = None

    def _iniciar_plugins(self):
        self.vigia_plugins = P.Vigia(P.HIGGSFIELD, lambda t, e: GLib.idle_add(lambda: (self._plugin_mudou(t, e), False)[1]))
        self.connect("notify::is-active", lambda *_: self._plugins_foco())
        GLib.timeout_add_seconds(4, lambda: (self.vigia_plugins.acordar(), False)[1])

    def _plugins_montar(self):
        t = self.tela_plugins = TelaPlugins(self._usar_do_plugin, self.vigia_plugins, self._toast_central)
        t.trazer_janela = self.present
        return t

    def _plugins_foco(self):
        t = self.tela_plugins
        if t is not None and self.is_active() and self.central_aberta and self.central_atual == "plugins" \
                and (a := t.atual()) is not None and a.etapa == "pronto" and time.monotonic() - a.lido > 5:
            a.atualizar()

    def _plugins_fechou(self):
        if self.tela_plugins is not None:
            self.tela_plugins.fechar()
            self.tela_plugins = None

    def _usar_do_plugin(self, texto):
        self._fechar_central()
        self._usar_sugestao(texto)

    def _plugin_mudou(self, t, erro):
        """Um vídeo ficou pronto, falhou ou o login venceu (vem do vigia)."""
        if self.tela_plugins is not None:
            self.tela_plugins.hf.mudou()
        aviso = None
        if erro is not None:
            aviso = _t(str(erro))
        elif t.get("origem") == "app" and (t.get("arquivo") or t.get("erro")):
            aviso = _t("Seu vídeo do Higgsfield está pronto.") if t.get("arquivo") else _t(t["erro"])
        if not aviso:
            return
        if self.central_aberta and self.is_active():
            self._toast_central(aviso)
        elif shutil.which("notify-send"):
            subprocess.Popen(["notify-send", "-a", _t("Agentes de IA"), "-i", "simba-agente", "Higgsfield", aviso],
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)


CSS = """
.plugin-campo { border-radius: 14px; background-color: alpha(@window_fg_color, 0.045); border: 1px solid alpha(@window_fg_color, 0.12); }
.plugin-campo:focus-within { border-color: @simba_destaque; }
.plugin-texto, .plugin-texto text { background: none; }
.plugin-ideia { padding: 4px 14px; font-size: 13px; font-weight: 500; }
"""
