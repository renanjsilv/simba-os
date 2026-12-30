"""Telas de GitHub, Google Drive, Canva e Telegram na área Plugins: entrar na conta → usar.

A parte comum fica em TelaServico; cada serviço diz só o que é dele.
"""
import subprocess
import threading
import time

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gdk, GLib, Gtk  # noqa: E402

import guia  # noqa: E402
import login_motor as L  # noqa: E402
import plugins_mais as X  # noqa: E402
import plugins_ui as U  # noqa: E402
from plugins_ui import _botao, _fora, _linha, _rotulo  # noqa: E402
from simba_i18n import t as _t  # noqa: E402


def _centro(w):
    w.set_halign(Gtk.Align.CENTER)
    return w


def imagem_qr(texto, tam=190):
    """Código QR do endereço, ou None se o programa que desenha não estiver instalado."""
    try:
        r = subprocess.run(["qrencode", "-t", "PNG", "-s", "8", "-m", "3", "-o", "-", "--", texto], capture_output=True, timeout=10)
        tex = Gdk.Texture.new_from_bytes(GLib.Bytes.new(r.stdout)) if r.returncode == 0 else None
    except (OSError, subprocess.SubprocessError, GLib.Error):
        return None
    if tex is None:
        return None
    img = Gtk.Picture(paintable=tex, can_shrink=True, halign=Gtk.Align.CENTER, width_request=tam, height_request=tam)
    img.add_css_class("plugin-qr")
    img.update_property([Gtk.AccessibleProperty.LABEL], [_t("Código para ler com a câmera do celular")])
    return img


class TelaServico(Gtk.Box):
    motor = None
    ultimo_passo = ""

    def __init__(self, dona):
        super().__init__(orientation=Gtk.Orientation.VERTICAL)
        self.dona, self.m = dona, self.motor
        self.viva, self.etapa, self.sessao, self.conta = True, None, None, {}
        self.url = None
        self.lido = 0.0
        voltar = Gtk.Button(halign=Gtk.Align.START, margin_top=6, margin_start=12)
        voltar.set_child(Adw.ButtonContent(icon_name="go-previous-symbolic", label=_t("Plugins")))
        voltar.add_css_class("flat")
        voltar.connect("clicked", lambda _b: dona.voltar())
        self.append(voltar)
        self.corpo = guia.coluna(espaco=22)
        dona._margens(self.corpo)
        self.corpo.set_margin_top(6)
        self.rolagem = guia.rolavel(dona._clamp(self.corpo))
        self.append(self.rolagem)

    # ── em que ponto a pessoa está ───────────────────────────────────────────
    def abrir(self):
        if self.sessao is not None or self.etapa == "instalando":
            return      # foi ao navegador e voltou: o login continua de onde estava
        if self.etapa is None:
            self._partes(Adw.Spinner(halign=Gtk.Align.CENTER, width_request=36, height_request=36))
        self.atualizar()

    def atualizar(self):
        self.lido = time.monotonic()

        def pronto(r, erro):
            if not self.viva or self.sessao is not None:
                return
            r = r or {"etapa": "erro", "erro": str(erro), "detalhe": erro.detalhe}
            if self.etapa == "pronto" and r["etapa"] == "erro":
                self.dona.avisar(_t(r["erro"]))
                return
            if r["etapa"] == "pronto":
                self.conta = r["conta"]
                if self.etapa == "pronto":
                    self.linha_conta.set_title(GLib.markup_escape_text(self.conta["nome"]))
                    self.linha_conta.set_subtitle(GLib.markup_escape_text(self.conta["detalhe"]))
                    self._novidades()
                    return
            elif self.etapa == r["etapa"] == "entrar":
                return      # não apaga o que a pessoa já preencheu
            self.etapa = r["etapa"]
            getattr(self, f"_tela_{self.etapa}")(r)
        _fora(self.m.estado, pronto)

    def _recomecar(self):
        self.etapa = None
        self.abrir()

    def mudou(self):
        pass

    def _partes(self, *partes):
        U._limpar(self.corpo)
        for p in partes:
            if p is not None:
                self.corpo.append(p)

    def _abertura(self, passo, titulo, texto, ok=False):
        return guia.coluna(guia.Trilha([_t("Entrar na conta"), _t(self.ultimo_passo)], passo), U._icone(34, ok, self.m.id),
                           guia.texto(titulo, "title-2", centro=True), guia.texto(texto, "login-texto", centro=True), espaco=14)

    def _tela_erro(self, r):
        s = guia.Situacao(_t(r["erro"]), "erro")
        s.set_tooltip_text(r.get("detalhe") or None)
        self._partes(U._icone(34, False, self.m.id), s, _centro(guia.botao(_t("Tentar de novo"), self._recomecar, True)))

    # ── entrar ───────────────────────────────────────────────────────────────
    def _tela_entrar(self, _r=None):
        self.url = self.codigo = None
        self.quer_abrir = False
        self.btn_abrir = guia.botao(self.TXT_ABRIR(), self._abrir_login, True)
        self.btn_copiar = guia.botao(_t("Copiar endereço"), self._copiar, False, "flat")
        self.btn_cancelar = guia.botao(_t("Cancelar"), self._cancelar, False, "flat")
        botoes = Adw.WrapBox(child_spacing=8, line_spacing=6, halign=Gtk.Align.CENTER)
        for b in (self.btn_abrir, self.btn_copiar, self.btn_cancelar):
            botoes.append(b)
        self.btn_copiar.set_visible(False)
        self.btn_cancelar.set_visible(False)
        self.situacao = guia.Situacao()
        self.situacao.set_visible(False)
        self.cx_codigo = guia.coluna(espaco=6)
        self.cx_codigo.set_visible(False)
        self._partes(self._abertura(0, *self.ABERTURA()), guia.coluna(guia.instrucoes(self.PASSOS()), classe="guia-cartao"),
                     self.cx_codigo, botoes, self.situacao, self._saber())

    def _saber(self):
        g = Adw.PreferencesGroup(title=_t("O que você precisa saber"))
        for icone, tit, sub in self.SABER():
            li = _linha(tit, sub)
            li.add_prefix(Gtk.Image.new_from_icon_name(icone))
            g.add(li)
        return g

    def _nova_sessao(self, avisar):
        return self.m.login(avisar)

    def _comecar(self, criar):
        """Inicia uma sessão de login; só os avisos dela contam (os de uma cancelada são ignorados)."""
        s = None

        def avisar(tipo, valor=None):
            GLib.idle_add(lambda: (self._evento(tipo, valor) if s is self.sessao and self.viva else None, False)[1])
        s = self.sessao = criar(avisar)
        s.iniciar()

    def _abrir_login(self):
        if self.url:
            self._ao_navegador()
            return
        if self.sessao is not None:
            return
        self.quer_abrir = True
        self.btn_abrir.set_sensitive(False)
        self.btn_cancelar.set_visible(True)
        self.situacao.set_visible(True)
        self.situacao.dizer(_t("Preparando a página…"))
        self._comecar(self._nova_sessao)

    def _evento(self, tipo, valor):
        if tipo == "url":
            self.url = valor
            self.btn_copiar.set_visible(True)
            if self.quer_abrir and self._pode_abrir():
                self.quer_abrir = False
                self._ao_navegador()
        elif tipo == "fim":
            self.sessao = self.url = None
            if valor[0] == 0:
                self.situacao.dizer(_t("Conferindo a conta…"))
                self._entrou()
            else:
                self._soltar(_t("Tentar de novo"))
                self.situacao.dizer(_t(valor[1]) if valor[1] and self._explica(valor[1]) else
                                    _t("O login não foi concluído. Tente de novo."), "erro")

    def _explica(self, _txt):
        return True

    def _pode_abrir(self):
        return True

    def _soltar(self, rotulo):
        self.btn_abrir.set_sensitive(True)
        self.btn_abrir.set_label(rotulo)
        self.btn_copiar.set_visible(False)
        self.btn_cancelar.set_visible(False)
        self.cx_codigo.set_visible(False)

    def _ao_navegador(self):
        self.btn_abrir.set_sensitive(True)
        if U._abrir_site(self.url):
            self.btn_abrir.set_label(_t("Abrir de novo"))
            self.situacao.dizer(_t("Esperando você entrar na página que abriu…"))
        else:
            self.situacao.dizer(_t("Não deu para abrir o navegador. Copie o endereço e abra você mesmo."), "erro")

    def _copiar(self):
        if self.url:
            self.get_clipboard().set(self.url)
            self.dona.avisar(_t("Endereço copiado"))

    def _cancelar(self):
        self.parar_login()
        self.url = self.codigo = None
        self._soltar(self.TXT_ABRIR())
        self.situacao.set_visible(False)

    def _entrou(self):
        self.dona.trazer_janela()
        self.etapa = None
        self.atualizar()

    def parar_login(self):
        s, self.sessao = self.sessao, None
        if s is not None:
            s.parar()

    # ── pronto ───────────────────────────────────────────────────────────────
    def _tela_pronto(self, _r=None):
        g = Adw.PreferencesGroup()
        self.linha_conta = _linha(self.conta["nome"], self.conta["detalhe"], _botao(_t("Sair"), self._perguntar_sair))
        self.linha_conta.add_prefix(Gtk.Image.new_from_icon_name("object-select-symbolic"))
        g.add(self.linha_conta)
        chat = Adw.PreferencesGroup(title=_t("Peça na conversa"),
                                    description=_t("Escolha um exemplo para começar, ou peça com as suas palavras."))
        for txt in self.EXEMPLOS():
            chat.add(_linha(txt.strip().rstrip(":") + "…", acao=lambda x=txt: self.dona.usar(x)))
        aj = Adw.PreferencesGroup(title=_t("Ajustes"))
        usar = Adw.SwitchRow(title=_t("Usar nos agentes"), subtitle=self.TXT_USAR(), active=self.m.ligado())
        usar.connect("notify::active", lambda s, _p: _fora(lambda v=s.get_active(): self.m.ligar(v), lambda *_: None))
        aj.add(usar)
        for li in self._mais_ajustes():
            aj.add(li)
        self._partes(self._abertura(1, *self.PRONTO(), ok=True), g, self._area(), chat, aj)
        self._novidades()

    def _area(self):
        return None

    def _novidades(self):
        pass

    def _mais_ajustes(self):
        return []

    def _perguntar_sair(self):
        d = Adw.AlertDialog(heading=_t("Sair desta conta?"), body=self.TXT_SAIR())
        d.add_response("nao", _t("Cancelar"))
        d.add_response("sim", _t("Sair"))
        d.set_response_appearance("sim", Adw.ResponseAppearance.DESTRUCTIVE)
        d.connect("response", lambda _d, r: self._sair() if r == "sim" else None)
        d.present(self.get_root())

    def _sair(self):
        _fora(self.m.sair, lambda _r, erro: self.dona.avisar(_t(str(erro))) if erro else self._recomecar())


class TelaGitHub(TelaServico):
    motor = X.GITHUB
    ultimo_passo = "Usar os projetos"
    TXT_ABRIR = staticmethod(lambda: _t("Abrir a página do GitHub"))
    TXT_USAR = staticmethod(lambda: _t("Os agentes podem ver, criar e enviar projetos quando você pedir."))
    TXT_SAIR = staticmethod(lambda: _t("O login do GitHub vale para o computador todo: outros programas que usam esta conta também "
                                       "vão pedir para entrar de novo. Seus projetos não são apagados."))
    ABERTURA = staticmethod(lambda: (_t("Conecte o seu GitHub"), _t("Guarde e publique os projetos que os agentes fazem com você.")))
    PRONTO = staticmethod(lambda: (_t("GitHub conectado"), _t("Os agentes já podem trabalhar com os seus projetos.")))
    PASSOS = staticmethod(lambda: [
        _t("Clique em <b>Abrir a página do GitHub</b>. O código aparece aqui e já fica copiado."),
        _t("Entre na sua conta. Se ainda não tem, clique em <b>Create an account</b> para criar uma grátis."),
        _t("Cole o código e clique em <b>Continue</b>; depois em <b>Authorize github</b>."),
        _t("Volte para cá. Esta tela percebe sozinha e segue em frente.")])
    SABER = staticmethod(lambda: (
        ("channel-secure-symbolic", _t("Sua senha fica no site deles"), _t("O login acontece no navegador. O Simba não vê a sua senha.")),
        ("system-lock-screen-symbolic", _t("Projetos novos são privados"), _t("Os agentes pedem a sua confirmação antes de deixar algo público ou apagar."))))
    EXEMPLOS = staticmethod(lambda: [_t("Guarde este projeto no meu GitHub, em um repositório privado"),
                                     _t("Baixe o meu projeto do GitHub e me explique o que ele faz: "),
                                     _t("Veja se há avisos ou erros abertos nos meus projetos do GitHub")])

    def _tela_instalar(self, _r=None):
        self.situacao = guia.Situacao()
        self.situacao.set_visible(False)
        self.btn_instalar = _centro(guia.botao(_t("Começar"), self._instalar, True))
        self._partes(self._abertura(0, *self.ABERTURA()), self.btn_instalar, self.situacao, self._saber())

    def _instalar(self):
        self.etapa = "instalando"
        self.btn_instalar.set_sensitive(False)
        self.situacao.set_visible(True)
        self.situacao.dizer(_t("Baixando o programa oficial…"))

        def pronto(_r, erro):
            if not self.viva:
                return
            if erro:
                self.etapa = "instalar"
                self.btn_instalar.set_sensitive(True)
                self.btn_instalar.set_label(_t("Tentar de novo"))
                self.situacao.dizer(_t(str(erro)), "erro")
            else:
                self._recomecar()
        _fora(self.m.instalar, pronto)

    def _nova_sessao(self, avisar):
        return L.Sessao(self.m.comando_login(), self.m.ambiente(), avisar)

    def _explica(self, _txt):
        return False        # o programa fala inglês: fica a frase nossa

    def _pode_abrir(self):
        return bool(self.codigo)

    def _evento(self, tipo, valor):
        if tipo == "codigo":
            self.codigo = valor
            U._limpar(self.cx_codigo)
            self.cx_codigo.append(guia.texto(_t("O seu código (já copiado):"), "central-sub", centro=True))
            c = guia.texto(valor, "title-1", centro=True)
            c.set_selectable(True)
            self.cx_codigo.append(c)
            self.cx_codigo.append(_centro(_botao(_t("Copiar o código"), self._copiar_codigo, "flat")))
            self.cx_codigo.set_visible(True)
            self.get_clipboard().set(valor)
            if self.url and self.quer_abrir:
                self.quer_abrir = False
                self._ao_navegador()
            return
        super()._evento(tipo, valor)

    def _copiar_codigo(self):
        self.get_clipboard().set(self.codigo or "")
        self.dona.avisar(_t("Código copiado"))

    def _entrou(self):
        _fora(self.m.entrou, lambda *_: super(TelaGitHub, self)._entrou())

    def _area(self):
        self.projetos = Adw.PreferencesGroup(title=_t("Projetos recentes"))
        self.linhas = []
        return self.projetos

    def _novidades(self):
        def pronto(r, erro):
            if not self.viva or self.etapa != "pronto" or erro:
                return
            for li in self.linhas:
                self.projetos.remove(li)
            self.linhas = [_linha(p["nameWithOwner"].split("/", 1)[-1], " · ".join(x for x in (
                _t("Público") if p["visibility"] == "PUBLIC" else _t("Privado"), p.get("description") or "") if x),
                _botao(_t("Usar no chat"), lambda p=p: self.dona.usar(_t("No meu projeto %1 do GitHub: ", p["nameWithOwner"])), "flat"),
                acao=lambda p=p: U._abrir_site(p["url"])) for p in r]
            if not self.linhas:
                self.linhas = [_linha(_t("Nenhum projeto ainda"), _t("Peça a um agente para criar o primeiro."))]
            for li in self.linhas:
                li.set_subtitle_lines(1)
                self.projetos.add(li)
        _fora(self.m.projetos, pronto)


class TelaDrive(TelaServico):
    motor = X.DRIVE
    ultimo_passo = "Escolher arquivos"
    TXT_ABRIR = staticmethod(lambda: _t("Abrir a página do Google"))
    TXT_USAR = staticmethod(lambda: _t("Os agentes podem ler os arquivos escolhidos e guardar novos quando você pedir."))
    TXT_SAIR = staticmethod(lambda: _t("Os agentes deixam de acessar os arquivos. Nada é apagado do seu Google Drive."))
    ABERTURA = staticmethod(lambda: (_t("Conecte o seu Google Drive"), _t("Os agentes leem os documentos que você escolher e guardam lá o que fizerem.")))
    PRONTO = staticmethod(lambda: (_t("Google Drive conectado"), _t("Escolha os arquivos que os agentes podem usar.")))
    PASSOS = staticmethod(lambda: [
        _t("Clique em <b>Abrir a página do Google</b>."),
        _t("Escolha a sua conta e clique em <b>Continuar</b> ou <b>Permitir</b>."),
        _t("Volte para cá. Esta tela percebe sozinha e segue em frente.")])
    SABER = staticmethod(lambda: (
        ("system-lock-screen-symbolic", _t("Só o que você escolher"), _t("Os agentes não veem o resto do seu Drive, nem o backup da Conta do Simba.")),
        ("channel-secure-symbolic", _t("Sua senha fica no site deles"), _t("O login acontece no navegador. O Simba não vê a sua senha.")),
        ("document-save-symbolic", _t("Nada é apagado"), _t("Os agentes não apagam arquivos do Drive e pedem a sua confirmação antes de alterar um."))))
    EXEMPLOS = staticmethod(lambda: [_t("Faça um resumo deste arquivo do meu Google Drive: "),
                                     _t("Crie uma planilha de gastos do mês e guarde no meu Google Drive"),
                                     _t("Guarde o resultado desta conversa como documento no meu Google Drive")])

    def _area(self):
        self.escolhendo = False
        self.linhas = []
        self.grupo = Adw.PreferencesGroup(title=_t("Arquivos que os agentes podem usar"))
        self.btn_escolher = _botao(_t("Escolher arquivos"), self._escolher, "suggested-action")
        self.btn_escolher.set_valign(Gtk.Align.CENTER)
        self.grupo.set_header_suffix(self.btn_escolher)
        self.sit_escolher = guia.Situacao()
        self.sit_escolher.set_visible(False)
        return guia.coluna(self.grupo, self.sit_escolher)

    def _escolher(self):
        if self.escolhendo:
            self.parar_login()
            self._parou()
            return
        self.escolhendo = True
        self.btn_escolher.set_label(_t("Cancelar"))
        self.sit_escolher.set_visible(True)
        self.sit_escolher.dizer(_t("Escolha os arquivos na página do Google que abriu e confirme…"))
        self._comecar(lambda avisar: self.m.login(avisar, escolher=True))

    def _parou(self, erro=None):
        self.escolhendo = False
        self.btn_escolher.set_label(_t("Escolher arquivos"))
        self.sit_escolher.set_visible(bool(erro))
        if erro:
            self.sit_escolher.dizer(_t(erro), "erro")

    def parar_login(self):
        super().parar_login()
        self.escolhendo = False

    def _evento(self, tipo, valor):
        if not getattr(self, "escolhendo", False):
            super()._evento(tipo, valor)
        elif tipo == "url":
            if not U._abrir_site(valor):
                self.get_clipboard().set(valor)
                self.sit_escolher.dizer(_t("Não deu para abrir o navegador. O endereço foi copiado: cole em um navegador."), "erro")
        elif tipo == "fim":
            self.sessao = None
            self._parou(None if valor[0] == 0 else valor[1] or "O login não foi concluído. Tente de novo.")
            if valor[0] == 0:
                self.dona.trazer_janela()
                self._novidades()

    def _novidades(self):
        def pronto(r, erro):
            if not self.viva or self.etapa != "pronto":
                return
            if erro:
                self.dona.avisar(_t(str(erro)))
                return
            for li in self.linhas:
                self.grupo.remove(li)
            self.linhas = []
            for f in r[:30]:
                bs = [_botao(_t("Usar no chat"), lambda f=f: self.dona.usar(_t("Sobre o arquivo “%1” do meu Google Drive: ", f["name"])), "flat")]
                if f["origem"] == "escolhido":
                    tirar = Gtk.Button(icon_name="window-close-symbolic", tooltip_text=_t("Tirar o acesso dos agentes"))
                    tirar.add_css_class("flat")
                    tirar.connect("clicked", lambda _b, f=f: _fora(lambda: self.m._escolhidos(tirar=[f["id"]]), lambda *_: self._novidades()))
                    bs.append(tirar)
                li = _linha(f["name"], _t("Escolhido por você") if f["origem"] == "escolhido" else _t("Criado pelos agentes"), *bs,
                            acao=(lambda f=f: U._abrir_site(f["webViewLink"])) if f.get("webViewLink") else None)
                li.set_title_lines(1)
                self.linhas.append(li)
            if not self.linhas:
                self.linhas = [_linha(_t("Nenhum arquivo ainda"), _t("Clique em Escolher arquivos, ou peça a um agente para guardar algo no Drive."))]
            for li in self.linhas:
                self.grupo.add(li)
        _fora(self.m.arquivos, pronto)


class TelaCanva(TelaServico):
    motor = X.CANVA
    ultimo_passo = "Criar designs"
    TXT_ABRIR = staticmethod(lambda: _t("Abrir a página do Canva"))
    TXT_USAR = staticmethod(lambda: _t("Os agentes podem buscar, criar e exportar designs quando você pedir."))
    TXT_SAIR = staticmethod(lambda: _t("Os agentes deixam de acessar o Canva. Seus designs não são apagados."))
    ABERTURA = staticmethod(lambda: (_t("Conecte o seu Canva"), _t("Peça uma arte na conversa e termine de editar no Canva.")))
    PRONTO = staticmethod(lambda: (_t("Canva conectado"), _t("Peça uma apresentação, um post ou um cartaz, e abra no Canva para editar.")))
    PASSOS = staticmethod(lambda: [
        _t("Clique em <b>Abrir a página do Canva</b>."),
        _t("Entre com a sua conta. Se ainda não tem, crie uma grátis com Google ou e-mail."),
        _t("Clique em <b>Permitir</b> para os agentes usarem o Canva."),
        _t("Volte para cá. Esta tela percebe sozinha e segue em frente.")])
    SABER = staticmethod(lambda: (
        ("avatar-default-symbolic", _t("Funciona com a conta grátis"), _t("Alguns recursos, como redimensionar e modelos da marca, exigem um plano pago do Canva.")),
        ("channel-secure-symbolic", _t("Sua senha fica no site deles"), _t("O login acontece no navegador. O Simba não vê a sua senha."))))
    EXEMPLOS = staticmethod(lambda: [_t("Crie no Canva um post para Instagram sobre "), _t("Crie no Canva uma apresentação de 5 páginas sobre "),
                                     _t("Procure nos meus designs do Canva e exporte em PDF: ")])

    def _mais_ajustes(self):
        return [_linha(_t("Seus designs"), _t("Abre o site do Canva"), acao=lambda: U._abrir_site("https://www.canva.com/projects"))]


class _Pareando:
    """Espera a pessoa tocar em Iniciar no Telegram; mesma forma de uma sessão de login."""

    def __init__(self, motor, novo, avisar):
        self.motor, self.novo, self.avisar, self.parado = motor, novo, avisar, False

    def iniciar(self):
        threading.Thread(target=self._rodar, daemon=True).start()

    def parar(self):
        self.parado = True

    def _rodar(self):
        falhas = 0
        while not self.parado:
            try:
                r = self.motor.parear(self.novo, lambda: self.parado)
                self.avisar("fim", (0, "") if r else (1, "O tempo para entrar acabou. Tente de novo."))
                return
            except X.Erro as e:
                falhas += 1
                if e.tipo not in ("rede", "ocupado", "espera") or falhas > 20:
                    self.avisar("fim", (1, str(e)))
                    return
                time.sleep(3)       # internet oscilou: continua esperando


class TelaTelegram(TelaServico):
    motor = X.TELEGRAM
    ultimo_passo = "Receber no celular"
    TXT_USAR = staticmethod(lambda: _t("Os agentes podem mandar mensagens e arquivos para o seu celular quando você pedir."))
    TXT_SAIR = staticmethod(lambda: _t("Os agentes deixam de falar com você no Telegram. O robô continua existindo: para apagar, use /deletebot no BotFather."))
    ABERTURA = staticmethod(lambda: (_t("Crie o seu robô no Telegram"), _t("Ele é só seu: avisa no celular, manda arquivos e deixa você responder aos agentes de longe.")))
    PRONTO = staticmethod(lambda: (_t("Telegram conectado"), _t("Os agentes já podem falar com você no celular.")))
    SABER = staticmethod(lambda: (
        ("system-lock-screen-symbolic", _t("Só você fala com ele"), _t("Mensagens de outras pessoas para o robô são ignoradas.")),
        ("channel-secure-symbolic", _t("A chave é como uma senha"), _t("Ela fica guardada só neste computador. Não mostre para ninguém."))))
    EXEMPLOS = staticmethod(lambda: [_t("Quando terminar, me avise no Telegram"), _t("Mande este arquivo para o meu Telegram: "),
                                     _t("Veja o que eu mandei para o robô do Telegram e me ajude com isso")])

    def _tela_entrar(self, _r=None):
        self.novo = None
        self.campo = Adw.PasswordEntryRow(title=_t("Chave do robô"))
        self.campo.connect("entry-activated", lambda _e: self._conferir())
        g = Adw.PreferencesGroup()
        g.add(self.campo)
        self.btn_continuar = guia.botao(_t("Continuar"), self._conferir, True)
        botoes = Adw.WrapBox(child_spacing=8, line_spacing=6, halign=Gtk.Align.CENTER)
        botoes.append(guia.botao(_t("Abrir o BotFather"), lambda: U._abrir_site("https://t.me/BotFather")))
        botoes.append(self.btn_continuar)
        self.situacao = guia.Situacao()
        self.situacao.set_visible(False)
        passos = guia.instrucoes([
            _t("No Telegram, abra o <b>@BotFather</b> (o robô oficial que cria robôs) e envie <b>/newbot</b>."),
            _t("Ele pergunta o nome: escreva o que quiser, por exemplo <b>Meus agentes</b>."),
            _t("Depois pede um endereço, que precisa terminar em <b>bot</b>, por exemplo <b>agentes_da_maria_bot</b>."),
            _t("Ele responde com uma chave. Copie a mensagem inteira, cole aqui embaixo e clique em <b>Continuar</b>.")])
        self._partes(self._abertura(0, *self.ABERTURA()), guia.coluna(passos, classe="guia-cartao"), g, botoes, self.situacao, self._saber())

    def _conferir(self):
        if not self.btn_continuar.get_sensitive():
            return
        self.btn_continuar.set_sensitive(False)
        self.situacao.set_visible(True)
        self.situacao.dizer(_t("Conferindo a chave…"))
        txt = self.campo.get_text()

        def pronto(novo, erro):
            if not self.viva or self.etapa != "entrar":
                return
            self.btn_continuar.set_sensitive(True)
            if erro:
                self.situacao.dizer(_t(str(erro)), "erro")
                return
            self.campo.set_text("")
            self._parear(novo)
        _fora(lambda: self.m.conferir_chave(txt), pronto)

    def _parear(self, novo):
        self.novo, self.url = novo, self.m.endereco(novo)
        self.situacao = guia.Situacao(_t("Esperando você tocar em Iniciar…"))
        qr = imagem_qr(self.url)
        botoes = Adw.WrapBox(child_spacing=8, line_spacing=6, halign=Gtk.Align.CENTER)
        botoes.append(guia.botao(_t("Abrir neste computador"), lambda: U._abrir_site(self.url), qr is None))
        botoes.append(guia.botao(_t("Copiar endereço"), self._copiar, False, "flat"))
        botoes.append(guia.botao(_t("Cancelar"), self._cancelar, False, "flat"))
        passos = guia.instrucoes(([_t("Aponte a câmera do celular para o código e abra o endereço no Telegram.")] if qr else
                                  [_t("Clique em <b>Abrir neste computador</b>.")]) +
                                 [_t("Na conversa que abrir, toque em <b>Iniciar</b> (ou <b>Start</b>).")])
        self._partes(self._abertura(0, _t("Agora conecte o seu celular"), _t("O robô @%1 vai falar só com quem usar este código.", novo["robo"])),
                     qr, guia.coluna(passos, classe="guia-cartao"), botoes, self.situacao)
        self._comecar(lambda avisar: _Pareando(self.m, novo, avisar))

    def _cancelar(self):
        self.parar_login()
        self._tela_entrar()

    def _evento(self, tipo, valor):
        if tipo != "fim":
            return
        self.sessao = None
        if valor[0] == 0:
            self._entrou()
        else:
            self._tela_entrar()
            self.situacao.set_visible(True)
            self.situacao.dizer(_t(valor[1]), "erro")

    def _mais_ajustes(self):
        out = []
        for nome, tit, sub in (
                ("perguntas", _t("Perguntas dos agentes no celular"),
                 _t("Quando um agente precisa da sua decisão e você não está nesta janela, a pergunta também chega no Telegram, com botões.")),
                ("avisos", _t("Avisar respostas demoradas"),
                 _t("Quando uma resposta leva mais de 2 minutos e você não está nesta janela."))):
            s = Adw.SwitchRow(title=tit, subtitle=sub, active=self.m.opcao(nome))
            s.connect("notify::active", lambda w, _p, n=nome: _fora(lambda v=w.get_active(): self.m._lembrar(**{n: v}), lambda *_: None))
            out.append(s)
        self.btn_teste = _botao(_t("Enviar"), self._testar)
        out.append(_linha(_t("Mensagem de teste"), _t("Confere se está chegando no celular."), self.btn_teste))
        return out

    def _testar(self):
        self.btn_teste.set_sensitive(False)

        def pronto(_r, erro):
            self.btn_teste.set_sensitive(True)
            self.dona.avisar(_t(str(erro)) if erro else _t("Mensagem enviada"))
        _fora(lambda: self.m.enviar(_t("👋 Mensagem de teste dos seus Agentes de IA.")), pronto)


TELAS = {"github": TelaGitHub, "google-drive": TelaDrive, "canva": TelaCanva, "telegram": TelaTelegram}


# ── o chat falando com o celular ─────────────────────────────────────────────
def pergunta_no_celular(w, p, pergunta, opcoes, respondida):
    """Leva a pergunta do agente ao Telegram quando a pessoa não está na janela. O que vier primeiro vale."""
    m = X.TELEGRAM
    if not (m.disponivel() and m.opcao("perguntas")):
        return
    cid = w.conversa_id

    def rodar():
        fim = time.monotonic() + 45         # está com a janela à vista: dá um tempo antes de incomodar no celular
        while w.is_active() and time.monotonic() < fim:
            if respondida():
                return
            time.sleep(0.5)
        if respondida():
            return
        try:
            r = m.perguntar(pergunta, opcoes, respondida)
        except Exception:  # noqa: BLE001 — é um extra: a pergunta continua na tela
            return
        if r is not None:
            GLib.idle_add(lambda: (w._na_conversa(cid, lambda: p["concluir"](r)), False)[1])
    threading.Thread(target=rodar, daemon=True).start()


def avisar_no_celular(nome, titulo, segundos):
    m = X.TELEGRAM
    if segundos < 120 or not (m.disponivel() and m.opcao("avisos")):
        return

    def rodar():
        try:
            m.enviar("🔔 " + _t("%1 concluiu a resposta em “%2”.", nome, titulo))
        except Exception:  # noqa: BLE001
            pass
    threading.Thread(target=rodar, daemon=True).start()


CSS = """
.plugin-qr { background-color: white; border-radius: 16px; padding: 8px; }
"""
