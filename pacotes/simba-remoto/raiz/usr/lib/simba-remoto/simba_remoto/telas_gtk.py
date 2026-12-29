"""Pedido de acesso e painel de conexões ativas (GTK4 + libadwaita).

Janelas próprias (não diálogos da janela principal): aparecem mesmo com o Simba Remoto só na
bandeja. No compositor, regras aplicadas na hora deixam o pedido no centro e o painel fixo no canto.
"""
import json
import subprocess
import threading
import time

from gi.repository import Adw, Gdk, GLib, Gtk

from .perfil import descricao_aparelho

TITULO_PEDIDO = "Simba Remoto - pedido de acesso"
TITULO_PAINEL = "Simba Remoto - acesso ativo"
TITULO_PILULA = "Simba Remoto - conectado"
TITULO_CONVERSA = "Simba Remoto - conversa"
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
.conversa-fundo { background: #16171A; }
.bolha { border-radius: 14px; padding: 8px 12px; }
.bolha-eu { background: #2E5E9E; color: white; border-bottom-right-radius: 4px; }
.bolha-outro { background: #2A2C31; color: #ECECEA; border-bottom-left-radius: 4px; }
.bolha-hora { font-size: 10.5px; color: alpha(white, 0.5); }
.arq-nome { font-weight: 700; }
.arq-estado { font-size: 12px; color: alpha(white, 0.65); }
.arq-erro { font-size: 12px; color: #FF8A80; }
.barra-msg { background: #1E1F23; padding: 8px; border-top: 1px solid alpha(white, 0.06); }
.entrada-msg { border-radius: 99px; padding: 4px 12px; background: #2A2C31; }
.aviso-conversa { background: #2A2C31; color: alpha(white, 0.7); border-radius: 99px; padding: 4px 12px;
                  font-size: 12px; }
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


def _regra_compositor(lua):
    if lua in _regras:
        return
    _regras.add(lua)
    try:
        subprocess.Popen(["simbactl", "eval", lua], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    except OSError:
        pass


MARGEM = 16


def _por_no_canto(janela, titulo):
    """Encosta a janela no canto inferior direito, acima da barra de tarefas. O compositor coloca pela
    regra "move" ao abrir; aqui é para quando a janela muda de tamanho já aberta (e para o compositor
    anterior à regra, que abria no centro)."""
    def tentar(vez=0):
        if not janela.get_visible():
            return False
        threading.Thread(target=_mover_para_canto, args=(titulo,), daemon=True).start()
        if vez < 2:
            GLib.timeout_add(120 if vez == 0 else 400, tentar, vez + 1)
        return False
    GLib.idle_add(tentar)


def _mover_para_canto(titulo):
    try:
        ler = lambda c: json.loads(subprocess.check_output(["simbactl", "-j", c], timeout=2))  # noqa: E731
        j = next((c for c in ler("clients") if c.get("title") == titulo and c.get("mapped", True)), None)
        if j is None:
            return
        mons = ler("monitors")
        m = next((m for m in mons if m.get("id") == j.get("monitor")), mons[0])
        escala = m.get("scale") or 1
        larg, alt = m["width"], m["height"]
        if m.get("transform", 0) % 2:
            larg, alt = alt, larg
        esq, topo, dir_, base = (list(m.get("reserved") or []) + [0] * 4)[:4]
        x = int(m["x"] + larg / escala - dir_ - j["size"][0] - MARGEM)
        y = int(m["y"] + alt / escala - base - j["size"][1] - MARGEM)
        if abs(j["at"][0] - x) > 1 or abs(j["at"][1] - y) > 1:
            subprocess.run(["simbactl", "dispatch", "simba.dsp.window.move({ window = 'address:%s', x = %d, y = %d })"
                            % (j["address"], x, y)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=2)
    except (OSError, ValueError, KeyError, IndexError, subprocess.SubprocessError):
        pass


def avatar(nome, foto, tamanho):
    a = Adw.Avatar(size=tamanho, text=nome or "?", show_initials=True)
    if foto:
        try:
            a.set_custom_image(Gdk.Texture.new_from_bytes(GLib.Bytes.new(foto)))
        except GLib.Error:
            pass
    return a


def _tem_icone(nome):
    return Gtk.IconTheme.get_for_display(Gdk.Display.get_default()).has_icon(nome)


def _icone_so(so):
    return "phone-symbolic" if so in ("android", "ios") else "computer-symbolic"


def _chip(icone, texto):
    b = Gtk.Box(spacing=6, css_classes=["chip"], valign=Gtk.Align.CENTER)
    b.append(Gtk.Image(icon_name=icone, pixel_size=14))
    b.append(Gtk.Label(label=texto))
    return b


class DialogoPedido(Gtk.Window):
    """responder(dict) é chamado uma vez: {aceito, controle, sempre}."""
    TITULO = TITULO_PEDIDO
    FRASE = "quer acessar este computador"
    ACEITAR = "Aceitar"

    def __init__(self, app, info, responder):
        _css()
        super().__init__(application=app, title=self.TITULO, resizable=False, default_width=560)
        _regra_compositor(f'simba.window_rule({{ match = {{ title = "^{self.TITULO}$" }}, float = true, '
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
        textos.append(Gtk.Label(label=self.FRASE, xalign=0, css_classes=["pedido-sub"]))
        chips = Gtk.Box(spacing=8, margin_top=10)
        desc = descricao_aparelho(info)
        if desc:
            chips.append(_chip(_icone_so(info.get("so")), desc))
        chips.append(_chip("channel-secure-symbolic", "Criptografado"))
        textos.append(chips)
        topo.append(textos)
        caixa.append(topo)

        opcoes = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8, margin_top=22)
        self._opcoes(opcoes, info)
        caixa.append(opcoes)

        botoes = Gtk.Box(spacing=10, margin_top=20, homogeneous=False)
        aceitar = Gtk.Button(label=self.ACEITAR, css_classes=["botao-aceitar"], hexpand=True)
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

    def _opcoes(self, opcoes, info):
        self.sw_controle = self._opcao(opcoes, "input-mouse-symbolic", "Controlar mouse e teclado",
                                       "Desligado: a pessoa só vê a tela", True)
        self.sw_sempre = self._opcao(opcoes, "starred-symbolic", "Sempre aceitar deste aparelho",
                                     "Entra direto nas próximas vezes", False)
        self.sw_sempre.set_sensitive(bool(info.get("v2", True)))

    def _resposta(self, aceito):
        return {"aceito": aceito, "controle": self.sw_controle.get_active(),
                "sempre": aceito and self.sw_sempre.get_active()}

    def _opcao(self, pai, icone, titulo, sub, ativo):
        linha = Gtk.Box(spacing=12, css_classes=["linha-opcao"])
        linha.append(Gtk.Image(icon_name=icone, pixel_size=18))
        t = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, hexpand=True)
        t.append(Gtk.Label(label=titulo, xalign=0))
        t.append(Gtk.Label(label=sub, xalign=0, css_classes=["nota"]))
        linha.append(t)
        pai.append(linha)
        if ativo is None:                  # só informa
            return None
        sw = Gtk.Switch(active=ativo, valign=Gtk.Align.CENTER)
        linha.append(sw)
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
        self._responder(self._resposta(aceito))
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


class DialogoArquivos(DialogoPedido):
    """Pedido para ver os arquivos deste computador. responder(dict): {aceito, gravar, sempre, respondeu}."""
    TITULO = "Simba Remoto - pedido de arquivos"
    FRASE = "quer acessar os arquivos deste computador"
    ACEITAR = "Permitir"

    def _opcoes(self, opcoes, info):
        self._opcao(opcoes, "folder-open-symbolic", "Ver e copiar arquivos",
                    ", ".join(info.get("pastas") or []) or "Nenhuma pasta escolhida", None)
        self.sw_gravar = self._opcao(opcoes, "folder-download-symbolic", "Enviar arquivos para cá",
                                     "Desligado: a pessoa só vê e copia", True)
        self.sw_sempre = self._opcao(opcoes, "starred-symbolic", "Nunca mais perguntar para este aparelho",
                                     "Entra direto nas próximas vezes", False)

    def _resposta(self, aceito):
        return {"aceito": aceito, "gravar": self.sw_gravar.get_active(), "respondeu": self.restante > 0,
                "sempre": aceito and self.sw_sempre.get_active()}


class PainelSessoes(Gtk.Window):
    """Quem está conectado agora, com Desconectar para cada um. desconectar(sid|None)."""

    def __init__(self, app, desconectar, conversa=None):
        _css()
        super().__init__(application=app, title=TITULO_PAINEL, resizable=False, default_width=390)
        canto = 'move = { "(monitor_w-window_w-16)", "(monitor_h-window_h-16)" }'
        for t in (TITULO_PAINEL, TITULO_PILULA):     # não rouba o foco de quem está digitando
            _regra_compositor(f'simba.window_rule({{ match = {{ title = "^{t}$" }}, float = true, pin = true, '
                        f'no_initial_focus = true, {canto} }})')
        self._desconectar = desconectar
        self._conversa = conversa                 # fn(info da sessão): abre a conversa
        self._app = app
        self._pilula = None
        self._dentro = False
        self._timer = 0
        self._saiu_em = None
        self._pessoas = set()
        self._desenho = None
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
        # um botão só, minimizar: vira a barrinha do canto (igual ao automático). O minimizar
        # padrão do GTK pedia ao compositor para esconder a janela, e ela sumia de vez.
        barra = Gtk.HeaderBar(show_title_buttons=False)
        barra.set_title_widget(Gtk.Label(label=TITULO_PAINEL, css_classes=["title"]))
        mini = Gtk.Button(icon_name="window-minimize-symbolic", tooltip_text="Minimizar",
                          css_classes=["flat", "circular"])
        mini.connect("clicked", lambda *_: self.recolher())
        barra.pack_end(mini)
        self.set_titlebar(barra)
        self.connect("close-request", lambda *_: (self.recolher(), True)[1])
        GLib.timeout_add_seconds(1, self._tique)

    def atualizar(self, lista):
        self.sessoes = list(lista)
        # só redesenha quando algo que aparece mudou: refazer os cartões a cada aviso trocava o botão
        # debaixo do mouse no meio do clique
        desenho = [(x.get("sid"), x.get("nome"), x.get("ap"), bool(x.get("foto")), x.get("pausado"),
                    x.get("controle"), x.get("chat"), x.get("inicio")) for x in self.sessoes]
        if desenho == self._desenho:
            return
        self._desenho = desenho
        filho = self.lista.get_first_child()
        while filho:
            prox = filho.get_next_sibling()
            self.lista.remove(filho)
            filho = prox
        self._tempos = []
        for s in self.sessoes:
            self.lista.append(self._cartao(s))
        self.todos.set_visible(len(self.sessoes) > 1)
        # por pessoa+aparelho, não por conexão: quem só reconectou não faz o painel abrir de novo
        pessoas = {x.get("chave") or x.get("sid") for x in self.sessoes}
        novos = pessoas - self._pessoas
        if self.sessoes:
            self._pessoas = pessoas
            self._saiu_em = None
        elif self._saiu_em is None:
            self._saiu_em = time.monotonic()
        if not self.sessoes:
            self._parar_timer()
            self.set_visible(False)
            if self._pilula:
                self._pilula.set_visible(False)
            return
        if novos:
            self.expandir(pedido=False)     # alguém entrou: mostra completo e recolhe depois
        elif self.get_visible():
            _por_no_canto(self, TITULO_PAINEL)      # o tamanho pode ter mudado
        else:
            self._mostrar_pilula()

    # ---- recolher na pílula do canto
    def expandir(self, pedido=True):
        """pedido: a pessoa clicou para abrir. Só aí a janela pode receber o foco."""
        if self._pilula:
            self._pilula.set_visible(False)
        self._dentro = False
        self.present() if pedido else self.set_visible(True)
        _por_no_canto(self, TITULO_PAINEL)
        self._agendar()

    def recolher(self):
        self._parar_timer()
        if not self.sessoes:
            return
        self._dentro = False                # a janela some debaixo do mouse sem avisar que ele saiu
        self.set_visible(False)
        self._mostrar_pilula()

    def _mostrar_pilula(self):
        if self._pilula is None:
            self._pilula = PilulaSessoes(self._app, self.expandir)
        self._pilula.atualizar(self.sessoes)
        # nunca present(): ele pede o foco, e isto roda a cada pausa e retomada do controle; quem estava
        # digitando em outro programa perdia o campo um segundo depois de soltar o mouse
        self._pilula.set_visible(True)
        _por_no_canto(self._pilula, TITULO_PILULA)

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
        if s.get("chat") and self._conversa:
            a = Gtk.Button(icon_name="chat-symbolic" if _tem_icone("chat-symbolic") else "mail-unread-symbolic",
                           tooltip_text="Conversa: mensagens e arquivos",
                           css_classes=["flat", "circular"], valign=Gtk.Align.CENTER)
            a.connect("clicked", lambda *_, x=s: self._conversa(x))
            c.append(a)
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
        if self._saiu_em is not None and time.monotonic() - self._saiu_em > 120:
            self._pessoas, self._saiu_em = set(), None     # saiu de vez: a próxima entrada mostra o painel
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
            texto = sessoes[0].get('nome') or 'Alguém'
        else:
            texto = f"{len(sessoes)} pessoas"
        self.caixa.append(Gtk.Label(label=texto, css_classes=["pilula-texto"], ellipsize=3, max_width_chars=24))
        if any(x.get("pausado") for x in sessoes):
            estado, cls = "pausado", "ponto-pausa"
        elif all(not x.get("controle", True) for x in sessoes):
            estado, cls = "vendo", "ponto-ver"
        else:
            estado, cls = "controlando", "ponto-ok"
        self.caixa.append(Gtk.Label(label=f"● {estado}", css_classes=["nota", cls]))
        self.caixa.append(Gtk.Image(icon_name="pan-up-symbolic", opacity=0.6))


# ------------------------------------------------------------------------------------- conversa
def _hora(t):
    return time.strftime("%H:%M", time.localtime(t or time.time()))


def _tam(n):
    from .arquivos import tamanho_legivel
    return tamanho_legivel(n)


class ConversaJanela(Gtk.Window):
    """Conversa com quem está conectado: mensagens e arquivos (cada arquivo espera o aceite, e
    quem recebe escolhe onde salvar). `acoes`: dict de funções (texto, arquivo, responder, cancelar)
    que recebem a chave da conversa."""

    def __init__(self, app, chave, nome, foto, so, acoes):
        _css()
        super().__init__(application=app, title=f"Conversa com {nome}", default_width=420, default_height=580)
        _regra_compositor('simba.window_rule({ match = { title = "^Conversa com .*", class = "^com.simba.Remoto$" }, '
                    'float = true, size = { 420, 580 } })')
        self.chave, self.nome, self.acoes = chave, nome, acoes
        self.bolhas = {}                      # id -> (Gtk.Box linha, msg)
        self.conectado = True
        barra = Gtk.HeaderBar()
        cab = Gtk.Box(spacing=10)
        self.av = avatar(nome, foto, 30)
        cab.append(self.av)
        tt = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, valign=Gtk.Align.CENTER)
        self.lbl_nome = Gtk.Label(label=nome, xalign=0, css_classes=["heading"])
        self.lbl_estado = Gtk.Label(label="conectado", xalign=0, css_classes=["nota", "ponto-ok"])
        tt.append(self.lbl_nome)
        tt.append(self.lbl_estado)
        cab.append(tt)
        barra.set_title_widget(cab)
        self.set_titlebar(barra)

        raiz = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, css_classes=["conversa-fundo"])
        self.rolagem = Gtk.ScrolledWindow(vexpand=True, hscrollbar_policy=Gtk.PolicyType.NEVER)
        self.lista = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8, margin_top=12, margin_bottom=12,
                             margin_start=12, margin_end=12)
        self.vazio = Gtk.Label(label="Mande mensagens e arquivos para quem está conectado.\n"
                                     "Cada arquivo só é salvo depois que a pessoa aceitar.",
                               css_classes=["nota"], justify=Gtk.Justification.CENTER, wrap=True,
                               vexpand=True, valign=Gtk.Align.CENTER)
        self.lista.append(self.vazio)
        self.rolagem.set_child(self.lista)
        raiz.append(self.rolagem)

        baixo = Gtk.Box(spacing=8, css_classes=["barra-msg"])
        self.bt_anexo = Gtk.Button(icon_name="mail-attachment-symbolic", tooltip_text="Enviar arquivo",
                                   css_classes=["flat", "circular"], valign=Gtk.Align.CENTER)
        self.bt_anexo.connect("clicked", lambda *_: self._escolher())
        self.entrada = Gtk.Entry(hexpand=True, placeholder_text="Mensagem", css_classes=["entrada-msg"])
        self.entrada.connect("activate", lambda *_: self._enviar())
        self.bt_enviar = Gtk.Button(icon_name="paper-plane-symbolic", tooltip_text="Enviar",
                                    css_classes=["suggested-action", "circular"], valign=Gtk.Align.CENTER)
        if not Gtk.IconTheme.get_for_display(Gdk.Display.get_default()).has_icon("paper-plane-symbolic"):
            self.bt_enviar.set_icon_name("mail-send-symbolic")
        self.bt_enviar.connect("clicked", lambda *_: self._enviar())
        for w in (self.bt_anexo, self.entrada, self.bt_enviar):
            baixo.append(w)
        raiz.append(baixo)
        self.set_child(raiz)
        # arrastar arquivos do gerenciador de arquivos para a conversa
        alvo = Gtk.DropTarget.new(Gdk.FileList, Gdk.DragAction.COPY)
        alvo.connect("drop", self._soltou)
        self.add_controller(alvo)
        self.connect("close-request", lambda *_: (self.set_visible(False), True)[1])

    # ---- estado
    def definir_conectado(self, sim):
        self.conectado = sim
        self.lbl_estado.set_label("conectado" if sim else "desconectado")
        self.lbl_estado.set_css_classes(["nota", "ponto-ok" if sim else "estado-pausa"])
        for w in (self.bt_anexo, self.entrada, self.bt_enviar):
            w.set_sensitive(sim)
        for id, (linha, msg) in list(self.bolhas.items()):
            self._redesenhar(id)

    def atualizar_perfil(self, nome, foto):
        if foto:
            try:
                self.av.set_custom_image(Gdk.Texture.new_from_bytes(GLib.Bytes.new(foto)))
            except GLib.Error:
                pass

    def mensagem(self, msg):
        """Acrescenta ou atualiza (mesmo id) uma mensagem."""
        if self.vazio.get_parent():
            self.lista.remove(self.vazio)
        id = msg["id"]
        if id in self.bolhas:
            self.bolhas[id] = (self.bolhas[id][0], msg)
            self._redesenhar(id)
            return
        linha = Gtk.Box(halign=Gtk.Align.END if msg.get("de") == "eu" else Gtk.Align.START)
        self.lista.append(linha)
        self.bolhas[id] = (linha, msg)
        self._redesenhar(id)
        GLib.timeout_add(60, self._rolar_fim)

    def _rolar_fim(self):
        adj = self.rolagem.get_vadjustment()
        adj.set_value(adj.get_upper())
        return False

    def _redesenhar(self, id):
        linha, msg = self.bolhas[id]
        filho = linha.get_first_child()
        if filho:
            linha.remove(filho)
        eu = msg.get("de") == "eu"
        b = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4,
                    css_classes=["bolha", "bolha-eu" if eu else "bolha-outro"])
        b.set_size_request(-1, -1)
        if msg.get("tipo") == "texto":
            b.append(Gtk.Label(label=msg.get("texto", ""), wrap=True, wrap_mode=2, xalign=0, selectable=True,
                               max_width_chars=38))
        else:
            self._arquivo(b, msg, eu)
        b.append(Gtk.Label(label=_hora(msg.get("hora")), xalign=1, css_classes=["bolha-hora"]))
        linha.append(b)

    def _arquivo(self, b, msg, eu):
        topo = Gtk.Box(spacing=10)
        topo.append(Gtk.Image(icon_name="text-x-generic-symbolic", pixel_size=30))
        info = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=1)
        info.append(Gtk.Label(label=msg.get("nome", "arquivo"), xalign=0, css_classes=["arq-nome"], ellipsize=2,
                              max_width_chars=28))
        info.append(Gtk.Label(label=_tam(msg.get("tam")), xalign=0, css_classes=["arq-estado"]))
        topo.append(info)
        b.append(topo)
        est = msg.get("estado")
        tam = msg.get("tam") or 0
        textos = {
            "oferta": "Quer enviar este arquivo. Aceita?" if not eu else "",
            "aguardando": f"Aguardando {self.nome} aceitar…",
            "aceito": "Aceito, começando…",
            "recusado": "Recusado" if eu else "Você recusou",
            "cancelado": "Cancelado",
            "entregue": f"Entregue para {self.nome}",
        }
        if est in ("enviando", "recebendo"):
            pb = Gtk.ProgressBar(fraction=min(1.0, (msg.get("feito") or 0) / tam) if tam else 0.0)
            b.append(pb)
            b.append(Gtk.Label(label=("Enviando" if est == "enviando" else "Recebendo") +
                               f" · {_tam(msg.get('feito'))} de {_tam(tam)}", xalign=0, css_classes=["arq-estado"]))
        elif est == "salvo":
            b.append(Gtk.Label(label=f"Salvo em {msg.get('caminho', '')}", xalign=0, wrap=True, wrap_mode=2,
                               max_width_chars=34, css_classes=["arq-estado"]))
        elif est == "erro":
            b.append(Gtk.Label(label=msg.get("motivo") or "Não foi possível transferir.", xalign=0, wrap=True,
                               css_classes=["arq-erro"]))
        elif textos.get(est):
            b.append(Gtk.Label(label=textos[est], xalign=0, css_classes=["arq-estado"]))
        bts = Gtk.Box(spacing=6, halign=Gtk.Align.END)
        id = msg["id"]
        if est == "oferta" and not eu and self.conectado:
            r = Gtk.Button(label="Recusar")
            r.connect("clicked", lambda *_: self.acoes["responder"](self.chave, id, None))
            sv = Gtk.Button(label="Salvar como…", css_classes=["suggested-action"])
            sv.connect("clicked", lambda *_: self._salvar_como(msg))
            bts.append(r)
            bts.append(sv)
        elif est in ("aguardando", "aceito", "enviando", "recebendo") and self.conectado:
            c = Gtk.Button(label="Cancelar", css_classes=["flat"])
            c.connect("clicked", lambda *_: self.acoes["cancelar"](self.chave, id))
            bts.append(c)
        elif est == "salvo" and msg.get("caminho"):
            ab = Gtk.Button(label="Abrir", css_classes=["suggested-action"])
            ab.connect("clicked", lambda *_: _abrir(msg["caminho"]))
            pa = Gtk.Button(label="Mostrar na pasta")
            pa.connect("clicked", lambda *_: _mostrar_na_pasta(msg["caminho"]))
            bts.append(pa)
            bts.append(ab)
        if bts.get_first_child():
            b.append(bts)

    # ---- ações
    def _enviar(self):
        t = self.entrada.get_text().strip()
        if t and self.conectado:
            self.acoes["texto"](self.chave, t)
            self.entrada.set_text("")

    def _escolher(self):
        dlg = Gtk.FileDialog(title="Enviar arquivo", modal=True)

        def _fim(d, res):
            try:
                arqs = d.open_multiple_finish(res)
            except GLib.Error:
                return
            for i in range(arqs.get_n_items()):
                c = arqs.get_item(i).get_path()
                if c:
                    self.acoes["arquivo"](self.chave, c)
        dlg.open_multiple(self, None, _fim)

    def _soltou(self, alvo, valor, x, y):
        if not self.conectado:
            return False
        for f in valor.get_files():
            c = f.get_path()
            if c:
                self.acoes["arquivo"](self.chave, c)
        return True

    def _salvar_como(self, msg):
        from gi.repository import Gio
        from .arquivos import pasta_downloads
        dlg = Gtk.FileDialog(title="Salvar arquivo", modal=True, initial_name=msg.get("nome", "arquivo"))
        try:
            dlg.set_initial_folder(Gio.File.new_for_path(str(pasta_downloads())))
        except Exception:
            pass

        def _fim(d, res):
            try:
                f = d.save_finish(res)
            except GLib.Error:
                return
            if f and f.get_path():
                self.acoes["responder"](self.chave, msg["id"], f.get_path())
        dlg.save(self, None, _fim)


def _abrir(caminho):
    try:
        subprocess.Popen(["xdg-open", caminho])
    except OSError:
        pass


def _mostrar_na_pasta(caminho):
    from pathlib import Path
    try:          # gerenciador com o arquivo selecionado (FileManager1); senão só abre a pasta
        subprocess.Popen(["gdbus", "call", "--session", "--dest", "org.freedesktop.FileManager1",
                          "--object-path", "/org/freedesktop/FileManager1", "--method",
                          "org.freedesktop.FileManager1.ShowItems", f"['{Path(caminho).as_uri()}']", ""],
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    except OSError:
        _abrir(str(Path(caminho).parent))
