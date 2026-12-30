""""Sem censura (nuvem)": assistente de boas-vindas, painel da conta e barra de pausa no chat.

O assistente leva a pessoa do zero até a 1ª conversa:
  boas-vindas → entrar no Kaggle (site dentro da janela) → verificar o telefone →
  chave de acesso (pega sozinha da página ou da área de transferência) →
  escolher o modelo → pronto.
Com a conta ligada, a mesma janela vira o painel: cota da semana, ligar/pausar a GPU,
trocar de modelo e desconectar. No chat, a barra da nuvem mostra o estado e pausa a GPU
(são só ~30 h por semana).
"""
from datetime import datetime
import json
import sys
import threading
import time
from urllib.parse import urlparse

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gdk, GLib, Gtk, Pango  # noqa: E402

try:
    gi.require_version("WebKit", "6.0")
    from gi.repository import WebKit  # noqa: E402
except (ValueError, ImportError):
    WebKit = None

sys.path.insert(0, "/usr/share/simba-apps/idiomas")
from simba_i18n import t as _t  # noqa: E402

import guia  # noqa: E402
import ia_local as L  # noqa: E402
import ia_nuvem as N  # noqa: E402
import motor as M  # noqa: E402

KAGGLE = "https://www.kaggle.com"
URL_LOGIN = KAGGLE + "/account/login?phase=startSignInTab&returnUrl=%2Fme"
URL_CONTA = KAGGLE + "/settings"
# caminhos do site que não são perfis (o /me redireciona para /<usuário>)
RESERVADOS = {"account", "settings", "code", "datasets", "competitions", "models", "discussions", "learn",
              "me", "docs", "organizations", "search", "static", "api", "c", "d", "m", "work", "notebooks",
              "benchmarks", "contact", "terms", "privacy", "about", "rankings", "kernels", "discussion",
              "progression", "host", "careers", "general", "product-feedback", "getting-started", "games"}
# Roda na página de configurações do Kaggle a cada segundo: só lê o estado do telefone e a chave, e
# contorna o botão do passo (rola até ele uma vez). Nada é clicado nem enviado.
JS_GUIA = r"""((passo) => {
  const visivel = e => e.getClientRects().length > 0;
  const curto = e => (e.textContent || '').trim();
  const achar = re => [...document.querySelectorAll('button, a, [role=button], h1, h2, h3, h4, h5, h6, p, span, label, div')]
    .filter(e => curto(e).length < 60 && re.test(curto(e)) && visivel(e)).pop();
  const marcar = e => {
    if (!e || e.dataset.simbaGuia) return;
    document.querySelectorAll('[data-simba-guia]').forEach(o => { o.style.outline = ''; delete o.dataset.simbaGuia; });
    e.dataset.simbaGuia = '1';
    e.style.outline = '3px solid #f5a623';
    e.style.outlineOffset = '4px';
    e.scrollIntoView({block: 'center', behavior: 'smooth'});
  };
  const r = {telefone: '', token: ''};
  if (passo === 'telefone') {
    const titulo = achar(/^phone verification/i);
    let e = titulo;
    for (let i = 0; e && i < 5 && !r.telefone; i++, e = e.parentElement) {
      const t = e.innerText || '';     // separa os blocos; textContent grudaria "statusVerified"
      if (/not verified|unverified/i.test(t)) r.telefone = 'nao';
      else if (/\bverified\b/i.test(t)) r.telefone = 'sim';
    }
    marcar(r.telefone === 'nao' ? achar(/^not verified$/i) || titulo : titulo);
  } else {
    marcar(achar(/^(generate|create)( new)?( api)? token$/i));
    const re = /KGAT_[A-Za-z0-9_-]{16,}/;
    const m = (document.body && document.body.innerText || '').match(re);
    if (m) r.token = m[0];
    for (const el of r.token ? [] : document.querySelectorAll('input, textarea, code, pre')) {
      const k = String(el.value || el.textContent || '').match(re);
      if (k) { r.token = k[0]; break; }
    }
  }
  return JSON.stringify(r);
})('__PASSO__')"""


def _gb(b):
    return f"{b / 1e9:.0f} GB"


def _horas(h):
    return f"{h:.1f}".replace(".", ",").replace(",0", "")


def _etapa(e):
    """(texto para a pessoa, fração do caminho) da etapa em que o ligar está."""
    t, pct = (e.get("etapa") or "").lower(), e.get("pct")
    if t.startswith("baixando"):
        return (_t("Baixando o modelo na nuvem: %1%", pct) if pct is not None else _t("Baixando o modelo na nuvem…"),
                0.3 + 0.5 * (pct or 0) / 100)
    for chave, texto, fracao in (("fila", _t("Esperando uma GPU livre no Kaggle…"), 0.12),
                                 ("instalando", _t("Preparando o computador da nuvem…"), 0.22),
                                 ("carregando", _t("Abrindo o modelo na GPU…"), 0.86),
                                 ("túnel", _t("Conectando a este computador…"), 0.94),
                                 ("problema", _t("Preparando o computador da nuvem…"), 0.22)):
        if chave in t:
            return texto, fracao
    return _t("Pedindo uma GPU grátis ao Kaggle…"), 0.05


def _renova(quando):
    try:
        d = datetime.fromisoformat(quando.replace("Z", "+00:00")).astimezone()
    except (AttributeError, ValueError):
        return ""
    return _t("Volta a encher em %1", d.strftime("%d/%m"))


class NuvemMixin:
    nuvem_aberta = False   # a tela existe (Central › Sem censura na nuvem)

    # ── janela: assistente ou painel ─────────────────────────────────────────
    def _abrir_nuvem(self):
        self._abrir_central("nuvem")

    def _nuvem_montar(self):
        self.nuvem_nav = Adw.NavigationView()
        self.nuvem_toast = Adw.ToastOverlay()
        self.nuvem_toast.set_child(self.nuvem_nav)
        self.nuvem_aberta = True
        self.nuvem_web = None
        self.nuvem_externo = WebKit is None     # a pessoa preferiu fazer no navegador dela
        self.nuvem_vigia = 0
        self.nuvem_usuario = N.config().get("usuario", "")
        self.nuvem_token = {}
        self.nuvem_recusados = set()            # chaves que o Kaggle não aceitou: não tentar em laço
        self.nuvem_modelo = N.config().get("modelo", "")
        if N.configurado():
            self.nuvem_nav.add(self._nuvem_pg_painel())
        else:
            self.nuvem_nav.add(self._nuvem_pg_inicio())
        self.nuvem_nav.connect("notify::visible-page", lambda *_a: self._nuvem_pagina_mudou())
        return self.nuvem_toast

    def _nuvem_parar_vigia(self):
        if self.nuvem_aberta and self.nuvem_vigia:
            GLib.source_remove(self.nuvem_vigia)
            self.nuvem_vigia = 0

    def _nuvem_fechou(self, *_a):
        self._nuvem_parar_vigia()
        self.nuvem_aberta = False
        self.nuvem_web = None
        self._atualizar_barra_nuvem()

    def _toast_nuvem(self, texto):
        if self.nuvem_aberta and texto:
            self.nuvem_toast.add_toast(Adw.Toast.new(texto))

    def _nuvem_tag(self):
        pg = self.nuvem_nav.get_visible_page() if self.nuvem_aberta else None
        return pg.get_tag() if pg else ""

    def _nuvem_avancar(self, pg):
        """Quem volta e avança depressa encontra a página antiga ainda saindo da tela: com o mesmo nome, o
        Adw recusaria a nova e o passo não abriria."""
        antiga = self.nuvem_nav.find_page(pg.get_tag())
        if antiga is not None:
            antiga.set_tag(None)
        self.nuvem_nav.push(pg)

    def _nuvem_trilha(self, atual):
        return guia.Trilha([_t("Conta"), _t("Telefone"), _t("Chave"), _t("Modelo"), _t("Pronto")], atual)

    def _nuvem_pagina_mudou(self):
        if not self.nuvem_aberta:
            return
        pg = self.nuvem_nav.get_visible_page()
        self._nuvem_parar_vigia()
        if pg is None:
            return
        # a 1ª tela já tem o título da Central; as outras, a trilha e o voltar
        pg.barra.set_reveal_top_bars(self.nuvem_nav.get_previous_page(pg) is not None)
        if getattr(pg.corpo, "moldura", None) is not None:
            self._nuvem_mostrar_site(pg.corpo)    # voltou um passo: o site vem junto
        if pg.get_tag() in ("telefone", "token"):
            self.nuvem_vigia = GLib.timeout_add(1300, self._nuvem_vigiar)
        elif pg.get_tag() == "painel":
            self._nuvem_painel_atualizar()

    # ── 1. boas-vindas ───────────────────────────────────────────────────────
    def _nuvem_pg_inicio(self):
        icone = Gtk.Image(icon_name="weather-overcast-symbolic", pixel_size=40, halign=Gtk.Align.CENTER)
        icone.add_css_class("guia-icone")
        topo = guia.coluna(
            icone,
            guia.texto(_t("IA sem censura, de graça, na nuvem"), "central-titulo", centro=True),
            guia.texto(_t("Modelos grandes e sem filtros, rodando num computador potente emprestado pelo Kaggle, um site "
                          "do Google. Funciona mesmo que este computador seja fraco. São cerca de 30 horas grátis "
                          "por semana."), "central-sub", centro=True))
        precisa = Adw.PreferencesGroup(title=_t("O que você vai precisar"))
        for ic, titulo, sub in (
                ("mail-unread-symbolic", _t("Um e-mail ou conta Google"), _t("Para entrar no Kaggle ou criar a conta grátis")),
                ("phone-symbolic", _t("Seu celular por perto"),
                 _t("O Kaggle manda um código por SMS, uma vez só. Não pede cartão de crédito.")),
                ("alarm-symbolic", _t("Uns 3 minutos"),
                 _t("Mostramos onde clicar em cada tela, e o Simba faz sozinho o que der"))):
            r = Adw.ActionRow(title=titulo, subtitle=sub)
            r.add_prefix(Gtk.Image.new_from_icon_name(ic))
            precisa.add(r)
        comecar = guia.botao(_t("Começar"), self._nuvem_ir_login, True)
        comecar.set_halign(Gtk.Align.CENTER)
        comecar.set_size_request(220, -1)
        saber = Adw.PreferencesGroup(title=_t("Bom saber"))
        for ic, titulo, sub in (
                ("security-high-symbolic", _t("Fica privado na sua conta"),
                 _t("Só este computador tem a senha para falar com a sua IA.")),
                ("utilities-terminal-symbolic", _t("Seus arquivos continuam aqui"),
                 _t("Os comandos rodam neste computador. A conversa, com os trechos de arquivo que a IA ler, "
                    "vai para a nuvem.")),
                ("dialog-warning-symbolic", _t("Sem filtros"), _t("Você é responsável pelo que pede."))):
            r = Adw.ActionRow(title=titulo, subtitle=sub)
            r.add_prefix(Gtk.Image.new_from_icon_name(ic))
            saber.add(r)
        return guia.pagina("inicio", _t("Preparar a IA na nuvem"),
                           guia.rolavel(self._pagina_central(640, topo, precisa, comecar, saber)))

    # ── navegador dentro do assistente ───────────────────────────────────────
    def _nuvem_webview(self):
        if WebKit is None:
            return None
        if self.nuvem_web is None:
            sessao = None
            nav = getattr(self, "navegador", None)
            if nav is not None and getattr(nav, "web", None) is not None:
                sessao = nav.web.get_network_session()   # mesmos logins do navegador do chat
            web = WebKit.WebView(network_session=sessao) if sessao else WebKit.WebView()
            web.set_vexpand(True)
            web.set_hexpand(True)
            web.connect("load-changed", self._nuvem_carregou)
            web.connect("load-failed", self._nuvem_falhou)
            web.connect("create", self._nuvem_janelinha)
            for prop in ("uri", "is-loading"):
                web.connect("notify::" + prop, lambda *_a: self._nuvem_endereco())
            self.nuvem_web = web
        return self.nuvem_web

    def _nuvem_janelinha(self, web, _acao):
        """Janela que o site abre (o "Entrar com o Google", por exemplo): por cima, ligada à página."""
        nova = WebKit.WebView(related_view=web)
        nova.set_vexpand(True)
        tv = Adw.ToolbarView()
        titulo = Adw.WindowTitle(title=_t("Janela do site"))
        tv.add_top_bar(Adw.HeaderBar(title_widget=titulo))
        tv.set_content(nova)
        d = Adw.Dialog(content_width=560, content_height=660, child=tv)
        nova.connect("notify::uri", lambda v, _p: titulo.set_subtitle(urlparse(v.get_uri() or "").netloc))
        nova.connect("ready-to-show", lambda _v: self.nuvem_aberta and d.present(self))
        nova.connect("close", lambda _v: d.close())
        return nova

    def _nuvem_endereco(self):
        pg = self.nuvem_nav.get_visible_page() if self.nuvem_aberta else None
        if pg and getattr(pg.corpo, "endereco", None) is not None and self.nuvem_web is not None:
            u = urlparse(self.nuvem_web.get_uri() or pg.corpo.url)
            pg.corpo.endereco.set_label(u.netloc.removeprefix("www.") + u.path.rstrip("/"))
            pg.corpo.carregando.set_visible(self.nuvem_web.is_loading())

    def _nuvem_passo_site(self, tag, atual, titulo, porque, passos, url, situacao, principal, extra=None, ajuda=()):
        """Um passo feito no site: à esquerda o que fazer agora, à direita o site (janela estreita: em cima e
        embaixo)."""
        ajudas = guia.coluna(*[guia.texto("• " + a, "central-sub") for a in ajuda], espaco=8)
        if WebKit is not None:
            fora = Gtk.Button(label=_t("Fazer no meu navegador"), halign=Gtk.Align.START)
            fora.connect("clicked", lambda _b: self._nuvem_usar_externo(True))
            ajudas.append(fora)
        ajudas.set_margin_top(10)
        problema = Gtk.Expander(label=_t("Deu problema?"), child=ajudas)
        lado = guia.coluna(
            guia.coluna(guia.texto(titulo, "central-titulo"), guia.texto(porque, "central-sub"), espaco=6),
            guia.coluna(guia.texto(_t("O que fazer agora"), "central-nome"), guia.instrucoes(passos),
                        espaco=14, classe="guia-cartao"),
            extra, problema, espaco=16)
        for m in ("top", "bottom", "start", "end"):
            getattr(lado, f"set_margin_{m}")(18)
        rol = guia.rolavel(lado)
        rol.set_hexpand(False)
        acoes = guia.coluna(situacao, principal, espaco=12)
        situacao.set_hexpand(True)

        # o site, com uma barra que deixa claro que é uma página de fora
        def acao(icone, dica, faz):
            b = Gtk.Button(icon_name=icone, tooltip_text=dica)
            b.add_css_class("flat")
            b.connect("clicked", lambda _b: faz())
            return b

        def na_web(metodo):
            return lambda: self.nuvem_web is not None and getattr(self.nuvem_web, metodo)()
        endereco = Gtk.Label(xalign=0, hexpand=True, ellipsize=Pango.EllipsizeMode.END)
        selo = Gtk.Label(label=_t("Site externo"), valign=Gtk.Align.CENTER)
        selo.add_css_class("ia-selo")
        carregando = Adw.Spinner(visible=False, valign=Gtk.Align.CENTER, tooltip_text=_t("Abrindo o site…"))
        carregando.set_size_request(16, 16)
        barra = Gtk.Box(spacing=6)
        barra.add_css_class("nuvem-endereco")
        for w in (acao("go-previous-symbolic", _t("Página anterior do site"), na_web("go_back")),
                  acao("view-refresh-symbolic", _t("Recarregar o site"), na_web("reload")), endereco, carregando, selo):
            barra.append(w)
        moldura = Adw.Bin(vexpand=True, hexpand=True)
        site = guia.coluna(barra, moldura, espaco=0, classe="nuvem-site")
        site.set_overflow(Gtk.Overflow.HIDDEN)
        site.set_hexpand(True)
        for m in ("top", "bottom", "end"):
            getattr(site, f"set_margin_{m}")(14)

        caixa = Gtk.Box()
        guia_lado = guia.coluna(rol, espaco=0)
        guia_lado.set_hexpand(False)
        caixa.append(guia_lado)
        caixa.append(site)
        caixa.url, caixa.moldura, caixa.barra = url, moldura, barra
        caixa.endereco, caixa.carregando = endereco, carregando

        def estreitar(sim):
            caixa.set_orientation(Gtk.Orientation.VERTICAL if sim else Gtk.Orientation.HORIZONTAL)
            rol.set_vexpand(not sim)
            rol.set_size_request(-1 if sim else 370, 210 if sim else -1)
            # estreita: a situação e o botão ficam fora da rolagem, sempre à vista
            if acoes.get_parent() is not None:
                acoes.get_parent().remove(acoes)
            if sim:
                guia_lado.append(acoes)
            else:
                lado.insert_child_after(acoes, problema.get_prev_sibling())
            acoes.set_orientation(Gtk.Orientation.HORIZONTAL if sim else Gtk.Orientation.VERTICAL)
            for m, v in (("top", 8), ("bottom", 12), ("start", 14), ("end", 14)):
                getattr(acoes, f"set_margin_{m}")(v if sim else 0)
            site.set_margin_start(14 if sim else 0)
            site.set_margin_top(0 if sim else 14)
        estreitar(False)
        self._nuvem_avancar(guia.pagina(tag, titulo, caixa, self._nuvem_trilha(atual), estreitar))

    def _nuvem_usar_externo(self, sim):
        self.nuvem_externo = sim
        corpo = self.nuvem_nav.get_visible_page().corpo
        self._nuvem_mostrar_site(corpo)
        if sim:
            self._nuvem_abrir_fora(corpo.url)

    def _nuvem_abrir_fora(self, url):
        Gtk.UriLauncher.new(url).launch(self, None)

    def _nuvem_mostrar_site(self, caixa):
        """O WebView é um só: muda de moldura a cada passo."""
        caixa.barra.set_visible(not self.nuvem_externo)
        if hasattr(caixa, "ao_externo"):
            caixa.ao_externo()
        if self.nuvem_externo:
            st = Adw.StatusPage(icon_name="web-browser-symbolic", title=_t("Continue no seu navegador"),
                                description=_t("Faça lá os passos ao lado e volte para esta janela."))
            bts = guia.coluna(guia.botao(_t("Abrir a página"), lambda: self._nuvem_abrir_fora(caixa.url)))
            if WebKit is not None:
                bts.append(guia.botao(_t("Voltar a fazer por aqui"), lambda: self._nuvem_usar_externo(False), False, "flat"))
            bts.set_halign(Gtk.Align.CENTER)
            st.set_child(bts)
            caixa.moldura.set_child(st)
            return
        web = self._nuvem_webview()
        pai = web.get_parent()
        if pai is not caixa.moldura:
            if pai is not None:
                pai.set_child(None)
            caixa.moldura.set_child(web)
        # voltou ao login já com a conta: recarregar a página de entrada empurraria para a frente de novo
        voltou = caixa.url == URL_LOGIN and not self.nuvem_esperando_login
        if not voltou and not (web.get_uri() or "").startswith(caixa.url.split("?")[0]):
            web.load_uri(caixa.url)
        self._nuvem_endereco()

    # ── 2. entrar no Kaggle ──────────────────────────────────────────────────
    def _nuvem_ir_login(self):
        self.nuvem_esperando_login = True
        self.nuvem_st_login = guia.Situacao(_t("Esperando você entrar. Depois disso seguimos sozinhos."))

        def ja_entrei():
            if self.nuvem_externo:
                self._nuvem_ir_telefone()
                return
            self.nuvem_esperando_login = True
            self.nuvem_st_login.dizer(_t("Conferindo se você entrou…"))
            self.nuvem_web.load_uri(KAGGLE + "/me")     # o /me diz o usuário e o assistente segue
        self._nuvem_passo_site(
            "login", 0, _t("Entre no Kaggle"),
            _t("É o site que empresta o computador potente. A conta é grátis."),
            [_t("Já tem conta? Clique em <b>Sign in</b>. Se não tem, clique em <b>Register</b>."),
             _t("Escolha <b>Google</b> ou <b>Email</b> e siga o que o site pedir."),
             _t("Entrou? Passamos para o próximo passo sozinhos.")],
            URL_LOGIN, self.nuvem_st_login, guia.botao(_t("Já entrei"), ja_entrei, True),
            ajuda=(_t("O site é em inglês: Sign in é entrar e Register é criar conta."),
                   _t("O Google às vezes não aceita entrar por aqui. Use o e-mail ou faça no seu navegador."),
                   _t("Quer usar outra conta? Saia da atual pela foto no canto do site e entre com a outra.")))
        corpo = self.nuvem_nav.get_visible_page().corpo

        def ao_externo():
            if self.nuvem_externo:
                self.nuvem_st_login.dizer(_t("Entrou pelo seu navegador? Clique em Já entrei."), "info")
            elif self.nuvem_esperando_login:
                self.nuvem_st_login.dizer(_t("Esperando você entrar. Depois disso seguimos sozinhos."))
        corpo.ao_externo = ao_externo
        ao_externo()

    def _nuvem_carregou(self, web, evento):
        if evento != WebKit.LoadEvent.FINISHED or not self.nuvem_aberta:
            return
        tag = self._nuvem_tag()
        u = urlparse(web.get_uri() or "")
        if u.netloc != "kaggle.com" and not u.netloc.endswith(".kaggle.com"):
            return
        partes = [x for x in u.path.split("/") if x]
        inicial = not partes or partes[0] in ("code", "datasets", "competitions", "models")
        if tag == "login" and self.nuvem_esperando_login:
            if len(partes) == 1 and partes[0].lower() not in RESERVADOS and N.USUARIO_RE.match(partes[0]):
                self.nuvem_usuario = partes[0]
                self.nuvem_esperando_login = False
                self.nuvem_st_login.dizer(_t("Você entrou como %1", partes[0]), "ok")
                self._nuvem_ir_telefone()
            elif inicial:
                # entrou e caiu na página inicial: o /me diz quem é
                web.load_uri(KAGGLE + "/me")
            elif partes[0] == "account":
                self.nuvem_st_login.dizer(_t("Esperando você entrar. Depois disso seguimos sozinhos."))
        elif tag in ("telefone", "token") and inicial:
            web.load_uri(URL_CONTA)      # entrou de novo no meio do caminho: volta para as configurações

    def _nuvem_falhou(self, _web, _evento, _uri, erro):
        st = {"login": "nuvem_st_login", "telefone": "nuvem_st_tel", "token": "nuvem_lbl_token"}.get(self._nuvem_tag())
        # cancelada = outra página começou a abrir no lugar; não é falha
        if st and not erro.matches(WebKit.NetworkError.quark(), WebKit.NetworkError.CANCELLED):
            getattr(self, st).dizer(_t("O site não abriu. Verifique a internet e use o botão de recarregar."), "erro")
        return False

    # ── 3. telefone ──────────────────────────────────────────────────────────
    def _nuvem_ir_telefone(self):
        if self._nuvem_tag() != "login":
            return
        self.nuvem_tel = ""
        self.nuvem_st_tel = guia.Situacao(_t("Quando terminar no site, continue por aqui."), "info")

        def seguir():
            if self.nuvem_tel == "nao":      # avisa uma vez; a leitura da página pode se enganar
                self.nuvem_tel = "avisado"
                self.nuvem_st_tel.dizer(_t("O site ainda mostra o telefone como não verificado. Sem isso a GPU "
                                           "não liga."), "erro")
                self.nuvem_btn_tel.set_label(_t("Continuar mesmo assim"))
                return
            self._nuvem_ir_token()
        self.nuvem_btn_tel = guia.botao(_t("Já verifiquei"), seguir, True)
        self._nuvem_passo_site(
            "telefone", 1, _t("Confirme seu celular"),
            _t("O Kaggle só empresta a GPU para contas com celular confirmado. É grátis e uma vez só."),
            [_t("Na página, ache <b>Phone verification</b>. Quando ela aparece, marcamos com um contorno colorido."),
             _t("Clique em <b>Not verified</b>, escolha <b>Brazil (+55)</b> e digite o número com DDD."),
             _t("Digite no site o código que chegar por SMS.")],
            URL_CONTA, self.nuvem_st_tel, self.nuvem_btn_tel,
            ajuda=(_t("Se já aparecer Verified, está pronto: é só continuar."),
                   _t("O SMS pode levar alguns minutos. Confira o número e peça outro código."),
                   _t("O mesmo número não serve para duas contas do Kaggle.")))

    # ── 4. chave de acesso ───────────────────────────────────────────────────
    def _nuvem_ir_token(self):
        self.nuvem_token = {}
        if N.configurado():      # refazendo: a chave de antes, ainda copiada, não é a nova
            self.nuvem_recusados.add(N._credenciais()[0].removeprefix("Bearer "))
        self.nuvem_row_usuario = Adw.EntryRow(title=_t("Seu usuário no Kaggle"))
        self.nuvem_row_usuario.set_text(self.nuvem_usuario)
        self.nuvem_row_token = Adw.PasswordEntryRow(title=_t("Chave (começa com KGAT_)"))
        self.nuvem_row_token.connect("changed", lambda r: self._nuvem_token_digitado(r.get_text()))
        mao = Adw.ExpanderRow(title=_t("Colar a chave à mão"))
        grupo = Adw.PreferencesGroup()
        if self.nuvem_usuario:
            mao.add_row(self.nuvem_row_usuario)
        else:
            grupo.add(self.nuvem_row_usuario)
        mao.add_row(self.nuvem_row_token)
        grupo.add(mao)
        self.nuvem_lbl_token = guia.Situacao(_t("Esperando a chave aparecer na página…"))
        self.nuvem_btn_conferir = guia.botao(_t("Conferir e continuar"), self._nuvem_conferir, True)
        self._nuvem_passo_site(
            "token", 2, _t("Crie a chave de acesso"),
            _t("É a senha que deixa o Simba ligar e desligar a GPU para você. Fica guardada só neste computador."),
            [_t("Na mesma página, desça até <b>API</b>."),
             _t("Clique em <b>Generate New Token</b>, dê um nome qualquer e confirme."),
             _t("Pronto. Quando a chave aparecer, pegamos e conferimos sozinhos.")],
            URL_CONTA, self.nuvem_lbl_token, self.nuvem_btn_conferir, extra=grupo,
            ajuda=(_t("A chave apareceu e nada aconteceu? Copie no site: pegamos da área de transferência."),
                   _t("Seu usuário é o nome que aparece no endereço do seu perfil: kaggle.com/usuario.")))
        corpo = self.nuvem_nav.get_visible_page().corpo

        def ao_externo():
            if self.nuvem_externo and not self.nuvem_token:
                self.nuvem_lbl_token.dizer(_t("Copie a chave no site: pegamos sozinhos da área de transferência."))
        corpo.ao_externo = ao_externo
        ao_externo()

    def _nuvem_token_digitado(self, texto):
        achado = N.ler_token(texto)
        if achado:
            self.nuvem_token = achado
            if achado.get("usuario") and not self.nuvem_row_usuario.get_text().strip():
                self.nuvem_row_usuario.set_text(achado["usuario"])
            self.nuvem_lbl_token.dizer(_t("Chave encontrada"), "ok")

    def _nuvem_achou_token(self, texto):
        """Chave vinda da página ou da área de transferência: confere sozinho, uma vez por chave."""
        achado = N.ler_token(texto)
        chave = achado.get("token") or (achado.get("kaggle_json") or {}).get("key")
        if not chave or self.nuvem_token or chave in self.nuvem_recusados or self._nuvem_tag() != "token":
            return
        self.nuvem_row_token.set_text(texto.strip())
        if self.nuvem_row_usuario.get_text().strip():
            self._nuvem_conferir()
        else:
            self.nuvem_lbl_token.dizer(_t("Chave encontrada. Falta só escrever o seu usuário do Kaggle."), "ok")
            self.nuvem_row_usuario.grab_focus()

    def _nuvem_vigiar(self):
        """Olha a página: marca onde clicar, lê se o telefone está verificado e pega a chave recém-criada."""
        if not self.nuvem_aberta:
            self.nuvem_vigia = 0
            return False
        tag = self._nuvem_tag()
        web = self.nuvem_web
        if web is not None and not self.nuvem_externo and "kaggle.com" in urlparse(web.get_uri() or "").netloc:
            def fim(w, res, _d=None):
                try:
                    v = w.evaluate_javascript_finish(res)
                    achado = json.loads(v.to_string()) if v is not None else {}
                except (GLib.Error, ValueError):
                    return
                if self._nuvem_tag() != tag:
                    return
                if tag == "telefone":
                    self._nuvem_leu_telefone(achado.get("telefone", ""))
                elif achado.get("token"):
                    self._nuvem_achou_token(achado["token"])
            web.evaluate_javascript(JS_GUIA.replace("__PASSO__", tag), -1, None, None, None, fim, None)
        if tag == "token" and not self.nuvem_token:
            def colado(c, res):
                try:
                    txt = c.read_text_finish(res) or ""
                except GLib.Error:
                    return
                if self.nuvem_aberta:
                    self._nuvem_achou_token(txt)
            Gdk.Display.get_default().get_clipboard().read_text_async(None, colado)
        return True

    def _nuvem_leu_telefone(self, estado):
        if not estado or estado == self.nuvem_tel or (self.nuvem_tel == "avisado" and estado == "nao"):
            return
        self.nuvem_tel = estado
        if estado == "sim":
            self.nuvem_st_tel.dizer(_t("Celular confirmado. Pode continuar."), "ok")
            self.nuvem_btn_tel.set_label(_t("Continuar"))
        else:
            self.nuvem_st_tel.dizer(_t("Falta confirmar: clique em Not verified, na página."))

    def _nuvem_conferir(self):
        usuario = self.nuvem_row_usuario.get_text().strip().lstrip("@")
        tok = self.nuvem_token or N.ler_token(self.nuvem_row_token.get_text())
        if not self.nuvem_btn_conferir.get_sensitive():
            return
        if not N.USUARIO_RE.match(usuario):
            self.nuvem_lbl_token.dizer(_t("Escreva o seu usuário do Kaggle (aparece no endereço do seu perfil)."), "erro")
            return
        if not tok and not N.configurado():
            self.nuvem_lbl_token.dizer(_t("Falta a chave: clique em Generate New Token, na página."), "erro")
            return
        self.nuvem_btn_conferir.set_sensitive(False)
        self.nuvem_lbl_token.dizer(_t("Conferindo a chave com o Kaggle…"))

        def worker():
            try:
                if tok:
                    info = N.validar(tok.get("token", ""), tok.get("kaggle_json"))   # confere antes de gravar
                    N.salvar_credenciais(usuario, tok.get("token", ""), tok.get("kaggle_json"))
                else:
                    N.salvar_credenciais(usuario)          # só trocou o usuário: a chave de antes vale
                    info = N.cota()
                erro = None
            except N.ErroNuvem as e:
                info, erro = None, str(e)
            except OSError:
                info, erro = None, _t("Sem conexão com o Kaggle. Verifique a internet.")
            GLib.idle_add(self._nuvem_conferido, info, erro)

        threading.Thread(target=worker, daemon=True).start()

    def _nuvem_conferido(self, info, erro):
        if not self.nuvem_aberta:
            return False
        self.nuvem_btn_conferir.set_sensitive(True)
        if erro:
            t = self.nuvem_token
            self.nuvem_recusados.add(t.get("token") or (t.get("kaggle_json") or {}).get("key"))
            self.nuvem_token = {}
            self.nuvem_lbl_token.dizer(_t(erro), "erro")
            return False
        self.nuvem_lbl_token.dizer(_t("Chave conferida"), "ok")
        self.nuvem_cota = info
        self.nuvem_usuario = N.config().get("usuario", "")
        if self._nuvem_tag() == "token":     # a pessoa pode ter voltado um passo enquanto conferia
            self._nuvem_ir_modelo()
        return False

    # ── 5. modelo ────────────────────────────────────────────────────────────
    def _nuvem_ir_modelo(self, painel=False):
        """No passo a passo, o 4º passo; no painel, a troca de modelo."""
        self.nuvem_g_modelos = Adw.PreferencesGroup()
        r = Adw.ActionRow(title=_t("Procurando os melhores modelos do momento…"))
        r.add_suffix(Adw.Spinner())
        self.nuvem_g_modelos.add(r)
        self.nuvem_linhas_modelo = [r]
        if painel:
            seguir = guia.botao(_t("Usar este modelo"), lambda: (
                self._nuvem_trocar_modelo(self.nuvem_modelo), self.nuvem_nav.pop()), True)
        else:
            seguir = guia.botao(_t("Continuar"), self._nuvem_ir_pronto, True)
        seguir.set_halign(Gtk.Align.CENTER)
        seguir.set_size_request(220, -1)
        corpo = self._pagina_central(
            680, self._abertura(_t("Escolha o modelo"),
                                _t("É o cérebro da sua IA. Na dúvida, fique com o recomendado: dá para trocar "
                                   "quando quiser.")), self.nuvem_g_modelos, seguir)
        self._nuvem_avancar(guia.pagina("modelo", _t("Escolha o modelo"), guia.rolavel(corpo),
                                        None if painel else self._nuvem_trilha(3)))

        def worker():
            try:
                rec = N.recomendados().get("livre") or []
            except Exception:  # noqa: BLE001
                rec = []
            GLib.idle_add(self._nuvem_mostrar_modelos, rec)

        threading.Thread(target=worker, daemon=True).start()

    def _nuvem_mostrar_modelos(self, rec):
        if not self.nuvem_aberta:
            return False
        for r in self.nuvem_linhas_modelo:
            self.nuvem_g_modelos.remove(r)
        self.nuvem_linhas_modelo = []
        atual = self.nuvem_modelo
        opcoes = []       # (nome, título, subtítulo, detalhes técnicos)
        for d in rec[:6]:
            a = next((x for x in d["arquivos"] if x["quant"] == d["indicado"]), None)
            if a:
                p = d.get("params") or 0
                jeito = (_t("Grande: respostas mais caprichadas") if p >= 25 else
                         _t("Médio: equilíbrio entre qualidade e rapidez") if p >= 10 else
                         _t("Pequeno: liga e responde mais rápido"))
                opcoes.append((a["nome"], L.rotulo(a["nome"]).split(" · ")[0], jeito,
                               " · ".join(x for x in (d["id"], f"{p:g} bi".replace(".", ",") if p else "", a["quant"],
                                                      _gb(a["tamanho"])) if x)))
        if not opcoes:
            opcoes = [("", _t("Automático"), _t("O melhor modelo sem censura do momento, escolhido ao ligar"), "")]
        if atual and atual not in [o[0] for o in opcoes]:
            opcoes.insert(1, (atual, L.rotulo(atual).split(" · ")[0], _t("O que você usa hoje"), atual))
        if not atual:
            self.nuvem_modelo = opcoes[0][0]
        grupo_radio = outras = None
        for i, (nome, rotulo, sub, tecnico) in enumerate(opcoes):
            r = Adw.ActionRow(title=GLib.markup_escape_text(rotulo), subtitle=GLib.markup_escape_text(sub))
            r.set_title_lines(1)
            r.set_tooltip_text(tecnico or None)
            ck = Gtk.CheckButton()
            ck.set_group(grupo_radio)
            grupo_radio = grupo_radio or ck
            ck.set_active(nome == self.nuvem_modelo)
            ck.connect("toggled", lambda c, n=nome: c.get_active() and setattr(self, "nuvem_modelo", n))
            r.add_prefix(ck)
            r.set_activatable_widget(ck)
            if i == 0:
                selo = Gtk.Label(label="★ " + _t("Recomendado"), valign=Gtk.Align.CENTER)
                selo.add_css_class("ia-selo")
                selo.add_css_class("ia-selo-melhor")
                r.add_suffix(selo)
                self.nuvem_g_modelos.add(r)
                self.nuvem_linhas_modelo.append(r)
                continue
            if outras is None:
                outras = Adw.ExpanderRow(title=_t("Outras opções"))
                self.nuvem_g_modelos.add(outras)
                self.nuvem_linhas_modelo.append(outras)
            outras.add_row(r)
            if nome == self.nuvem_modelo:
                outras.set_expanded(True)
        return False

    # ── 6. pronto ────────────────────────────────────────────────────────────
    def _nuvem_ir_pronto(self):
        c = N.config()
        if self.nuvem_modelo:
            c["modelo"] = self.nuvem_modelo
        else:
            c.pop("modelo", None)
        N.gravar_config(c)
        M.ativar_ia_nuvem()
        cota = getattr(self, "nuvem_cota", None) or {}
        livre = max(0.0, (cota.get("total") or 30) - (cota.get("usadas") or 0))
        icone = Gtk.Image(icon_name="object-select-symbolic", pixel_size=40, halign=Gtk.Align.CENTER)
        icone.add_css_class("guia-icone")
        icone.add_css_class("ok")
        topo = guia.coluna(icone, guia.texto(_t("Tudo pronto!"), "central-titulo", centro=True),
                           guia.texto(_t("Você tem %1 h grátis de GPU nesta semana.", _horas(livre)),
                                      "central-sub", centro=True))
        como = guia.coluna(guia.texto(_t("Como funciona no dia a dia"), "central-nome"), guia.instrucoes([
            _t("Mande uma mensagem e a GPU liga sozinha. A primeira vez leva de 3 a 8 minutos."),
            _t("Terminou? Clique em <b>Pausar</b>, acima da caixa de mensagem, para não gastar horas."),
            _t("Se esquecer, ela se desliga depois de 30 minutos parada.")]), espaco=14, classe="guia-cartao")
        self.nuvem_sw_ligar = Adw.SwitchRow(title=_t("Já ir ligando a GPU agora"),
                                            subtitle=_t("Adianta a espera da 1ª mensagem"))
        self.nuvem_sw_ligar.set_active(True)
        g = Adw.PreferencesGroup()
        g.add(self.nuvem_sw_ligar)
        fim = guia.botao(_t("Começar a conversar"), self._nuvem_concluir, True)
        fim.set_halign(Gtk.Align.CENTER)
        self._nuvem_avancar(guia.pagina("pronto", _t("Pronto"), guia.rolavel(self._pagina_central(600, topo, como, g, fim)),
                                        self._nuvem_trilha(4)))

    def _nuvem_concluir(self):
        ligar = self.nuvem_sw_ligar.get_active()
        self._central_descartar("nuvem")   # na próxima vez abre o painel, não o passo a passo
        self._abrir_sessao_nuvem()
        if ligar:
            self._nuvem_ligar()

    def _abrir_sessao_nuvem(self):
        self._fechar_central()
        if not N.configurado():
            self._abrir_nuvem()
            return
        M.ativar_ia_nuvem()
        if self._rodando():
            self._adicionar_sistema(_t("Espere a resposta atual terminar para abrir a sessão na nuvem."))
            return
        self._limpar_chat()
        self._carregar_agentes()
        if self.dropdown.selecionar_id("nuvem"):
            self._on_agente_selecionado(None, self.dropdown.atual())
        self.text_input.grab_focus()

    # ── painel (conta já ligada) ─────────────────────────────────────────────
    def _nuvem_pg_painel(self):
        # o estado da GPU e o que dá para fazer agora
        self.nuvem_icone = Gtk.Image(icon_name="weather-overcast-symbolic", pixel_size=32, valign=Gtk.Align.START)
        self.nuvem_icone.add_css_class("guia-icone")
        self.nuvem_lbl_gpu = guia.texto(_t("Conferindo…"), "central-titulo")
        self.nuvem_sub_gpu = guia.texto("", "central-sub")
        self.nuvem_barra_gpu = Gtk.ProgressBar(visible=False)
        self.nuvem_barra_gpu.add_css_class("guia-barra")
        self.nuvem_btn_gpu = guia.botao(_t("Ligar agora"), self._nuvem_alternar)
        self.nuvem_btn_gpu.set_sensitive(False)
        botoes = Adw.WrapBox(child_spacing=10, line_spacing=10)
        botoes.append(guia.botao(_t("Conversar"), self._abrir_sessao_nuvem, True))
        botoes.append(self.nuvem_btn_gpu)
        meio = guia.coluna(guia.coluna(self.nuvem_lbl_gpu, self.nuvem_sub_gpu, espaco=4), self.nuvem_barra_gpu, botoes,
                           espaco=16)
        meio.set_hexpand(True)
        heroi = Gtk.Box(spacing=18)
        heroi.add_css_class("guia-cartao")
        heroi.append(self.nuvem_icone)
        heroi.append(meio)

        g = Adw.PreferencesGroup(title=_t("Horas grátis desta semana"))
        self.nuvem_row_cota = Adw.ActionRow(title=_t("Conferindo…"))
        self.nuvem_row_cota.add_prefix(Gtk.Image.new_from_icon_name("alarm-symbolic"))
        self.nuvem_barra_cota = Gtk.ProgressBar(valign=Gtk.Align.CENTER)
        self.nuvem_barra_cota.add_css_class("guia-barra")
        self.nuvem_barra_cota.set_size_request(140, -1)
        self.nuvem_row_cota.add_suffix(self.nuvem_barra_cota)
        g.add(self.nuvem_row_cota)

        g2 = Adw.PreferencesGroup(title=_t("Modelo"))
        self.nuvem_row_modelo = Adw.ActionRow(title=_t("Modelo em uso"), activatable=True)
        self.nuvem_row_modelo.set_subtitle_lines(1)
        trocar = Gtk.Label(label=_t("Trocar"))
        trocar.add_css_class("central-sub")
        self.nuvem_row_modelo.add_suffix(trocar)
        self.nuvem_row_modelo.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
        self.nuvem_row_modelo.connect("activated", lambda _r: self._nuvem_ir_modelo_painel())
        g2.add(self.nuvem_row_modelo)
        self._nuvem_mostrar_em_uso()

        g3 = Adw.PreferencesGroup(title=_t("Conta do Kaggle"))
        conta = Adw.ActionRow(title=N.config().get("usuario", ""), subtitle=_t("Conectada"))
        conta.add_prefix(Gtk.Image.new_from_icon_name("avatar-default-symbolic"))
        sair = Gtk.Button(label=_t("Desconectar"), valign=Gtk.Align.CENTER)
        sair.connect("clicked", lambda _b: self._nuvem_confirmar_desconectar())
        conta.add_suffix(sair)
        g3.add(conta)
        refazer = Adw.ActionRow(title=_t("Refazer o passo a passo"), activatable=True,
                                subtitle=_t("Para trocar de conta ou criar uma chave nova"))
        refazer.add_prefix(Gtk.Image.new_from_icon_name("view-refresh-symbolic"))
        refazer.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
        refazer.connect("activated", lambda _r: self._nuvem_avancar(self._nuvem_pg_inicio()))
        g3.add(refazer)

        como = guia.coluna(guia.texto(_t("Como funciona no dia a dia"), "central-nome"), guia.instrucoes([
            _t("Mande uma mensagem e a GPU liga sozinha, em alguns minutos."),
            _t("Terminou? Pause para não gastar horas. Parada por 30 minutos, ela se desliga."),
            _t("As horas grátis voltam toda semana.")]), espaco=14, classe="guia-cartao")
        corpo = self._pagina_central(760, self._abertura(
            _t("Sua IA sem censura na nuvem"), _t("Roda num computador potente do Kaggle, de graça.")),
            heroi, g, g2, g3, como)
        return guia.pagina("painel", _t("Sem censura na nuvem"), guia.rolavel(corpo))

    def _nuvem_mostrar_em_uso(self):
        atual = N.config().get("modelo", "")
        self.nuvem_row_modelo.set_subtitle(GLib.markup_escape_text(
            L.rotulo(atual).split(" · ")[0] if atual else _t("Automático (melhor sem censura)")))

    def _nuvem_ir_modelo_painel(self):
        self.nuvem_modelo = N.config().get("modelo", "")
        self._nuvem_ir_modelo(painel=True)

    def _nuvem_trocar_modelo(self, valor):
        c = N.config()
        if valor:
            c["modelo"] = valor
        else:
            c.pop("modelo", None)
        N.gravar_config(c)
        self._nuvem_mostrar_em_uso()
        self._toast_nuvem(_t("Modelo trocado: vale na próxima vez que a GPU ligar"))

    def _nuvem_painel_atualizar(self, com_cota=True):
        def worker():
            e = N.estado()
            GLib.idle_add(self._nuvem_painel_preencher, e, self.barra_nuvem_cota[0], not com_cota)
            if not com_cota:
                return
            try:
                cota = N.cota()
                self.barra_nuvem_cota = (cota, time.time())
            except (N.ErroNuvem, OSError):
                cota = None
            GLib.idle_add(self._nuvem_painel_preencher, e, cota, True)

        threading.Thread(target=worker, daemon=True).start()

    def _nuvem_painel_preencher(self, e, cota, cota_lida=True):
        if not self.nuvem_aberta or not hasattr(self, "nuvem_lbl_gpu") or getattr(self, "nuvem_pausando", False):
            return False
        ligando = not e["ligado"] and e.get("ligando")
        self.nuvem_btn_gpu.set_sensitive(True)
        self.nuvem_barra_gpu.set_visible(bool(ligando))
        (self.nuvem_icone.add_css_class if e["ligado"] else self.nuvem_icone.remove_css_class)("ok")
        if e["ligado"]:
            self.nuvem_lbl_gpu.set_label(_t("Ligada e pronta"))
            self.nuvem_sub_gpu.set_label(_t("Está gastando as horas grátis. Pause quando terminar."))
            self.nuvem_btn_gpu.set_label(_t("Pausar"))
        elif ligando:
            texto, fracao = _etapa(e)
            self.nuvem_lbl_gpu.set_label(_t("Ligando…"))
            self.nuvem_sub_gpu.set_label(texto + "\n" + _t("Leva alguns minutos. Pode sair desta tela, ela continua."))
            self.nuvem_barra_gpu.set_fraction(fracao)
            self.nuvem_btn_gpu.set_label(_t("Cancelar"))
        elif e.get("erro"):
            self.nuvem_lbl_gpu.set_label(_t("Não deu para ligar"))
            self.nuvem_sub_gpu.set_label(_t(e["erro"]))
            self.nuvem_btn_gpu.set_label(_t("Tentar de novo"))
        else:
            self.nuvem_lbl_gpu.set_label(_t("Pronta para usar"))
            self.nuvem_sub_gpu.set_label(_t("A GPU está desligada e não gasta horas. Ela liga sozinha na próxima "
                                            "mensagem, ou adiante aqui."))
            self.nuvem_btn_gpu.set_label(_t("Ligar agora"))
        if cota:
            total = cota["total"] or 0
            resta = max(0.0, total - cota["usadas"])
            self.nuvem_row_cota.set_title(_t("Restam %1 de %2 h", _horas(resta), _horas(total)))
            self.nuvem_row_cota.set_subtitle(_renova(cota.get("renova")))
            self.nuvem_barra_cota.set_visible(total > 0)
            self.nuvem_barra_cota.set_fraction(resta / total if total else 0)
        elif cota_lida:
            self.nuvem_row_cota.set_title(_t("Não deu para ler as horas agora"))
            self.nuvem_barra_cota.set_visible(False)
        # ligando: acompanha as etapas de perto
        if ligando and not self.nuvem_vigia and self._nuvem_tag() == "painel" and self.central_atual == "nuvem":
            self.nuvem_vigia = GLib.timeout_add(2500, self._nuvem_painel_tique)
        return False

    def _nuvem_painel_tique(self):
        self.nuvem_vigia = 0
        self._nuvem_painel_atualizar(com_cota=False)
        return False

    def _nuvem_alternar(self):
        e = N.estado()
        if e["ligado"] or e.get("ligando"):
            self._nuvem_pausar()
        else:
            self._nuvem_ligar()

    def _nuvem_confirmar_desconectar(self):
        a = Adw.AlertDialog.new(_t("Desconectar o Kaggle?"),
                                _t("A GPU é desligada e a chave de acesso é apagada deste computador."))
        a.add_response("cancelar", _t("Cancelar"))
        a.add_response("sair", _t("Desconectar"))
        a.set_response_appearance("sair", Adw.ResponseAppearance.DESTRUCTIVE)
        a.set_close_response("cancelar")

        def resp(_d, r):
            if r != "sair":
                return

            def worker():
                N.desconectar()
                c = M.ler_config(verificar=False)
                c["inativos"] = list(dict.fromkeys(c["inativos"] + ["nuvem"]))
                M.gravar_config(c)
                GLib.idle_add(lambda: (self._central_descartar("nuvem"), self._carregar_agentes(),
                                       self._atualizar_barra_nuvem(), False)[-1])

            threading.Thread(target=worker, daemon=True).start()

        a.connect("response", resp)
        a.present(self)

    # ── ligar / pausar ───────────────────────────────────────────────────────
    def _nuvem_ligar(self):
        """Liga em segundo plano (o chat também liga sozinho na 1ª mensagem)."""
        import subprocess
        subprocess.Popen(["simba-ia-local", "nuvem", "ligar"], stdin=subprocess.DEVNULL,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        self._toast_nuvem(_t("Ligando a GPU… pode conversar enquanto isso"))
        GLib.timeout_add(1500, lambda: (self._atualizar_barra_nuvem(), self.nuvem_aberta
                                        and self._nuvem_painel_atualizar(), False)[-1])

    def _nuvem_pausar(self):
        self.nuvem_pausando = True
        if self.nuvem_aberta and hasattr(self, "nuvem_btn_gpu"):
            self.nuvem_btn_gpu.set_sensitive(False)
            self.nuvem_lbl_gpu.set_label(_t("Pausando a GPU…"))
        self._barra_nuvem_mostrar(_t("Pausando a GPU…"), None, ocupado=True)

        def worker():
            ok = N.desligar()
            GLib.idle_add(self._nuvem_pausado, ok)

        threading.Thread(target=worker, daemon=True).start()

    def _nuvem_pausado(self, ok):
        self.nuvem_pausando = False
        self._toast_nuvem(_t("GPU pausada: não gasta mais horas") if ok else _t("A GPU já estava desligada"))
        if hasattr(self, "_adicionar_sistema") and getattr(self, "agente_atual", None) == "nuvem" and ok:
            self._adicionar_sistema(_t("GPU da nuvem pausada. A próxima mensagem liga de novo."))
        self._atualizar_barra_nuvem()
        if self.nuvem_aberta:
            self._nuvem_painel_atualizar()
        return False

    # ── barra da nuvem no chat ───────────────────────────────────────────────
    def _criar_barra_nuvem(self):
        rev = Gtk.Revealer()
        rev.set_transition_type(Gtk.RevealerTransitionType.SLIDE_UP)
        caixa = Gtk.Box(spacing=8)
        caixa.add_css_class("barra-nuvem")
        self.barra_nuvem_icone = Gtk.Image.new_from_icon_name("weather-overcast-symbolic")
        caixa.append(self.barra_nuvem_icone)
        self.barra_nuvem_spinner = Adw.Spinner()
        self.barra_nuvem_spinner.set_visible(False)
        caixa.append(self.barra_nuvem_spinner)
        self.barra_nuvem_lbl = Gtk.Label(xalign=0, hexpand=True, ellipsize=Pango.EllipsizeMode.END)
        caixa.append(self.barra_nuvem_lbl)
        self.barra_nuvem_btn = Gtk.Button()
        self.barra_nuvem_btn.add_css_class("pill")
        self.barra_nuvem_btn.add_css_class("barra-nuvem-btn")
        self.barra_nuvem_btn.connect("clicked", lambda _b: self._barra_nuvem_clicou())
        caixa.append(self.barra_nuvem_btn)
        conf = Gtk.Button(icon_name="emblem-system-symbolic")
        conf.add_css_class("flat")
        conf.add_css_class("circular")
        conf.set_tooltip_text(_t("Conta, cota e modelo da nuvem"))
        conf.connect("clicked", lambda _b: self._abrir_nuvem())
        caixa.append(conf)
        rev.set_child(caixa)
        self.barra_nuvem = rev
        self.barra_nuvem_acao = None
        self.barra_nuvem_tique = 0
        self.barra_nuvem_cota = (None, 0)
        self.nuvem_pausando = False
        return rev

    def _barra_nuvem_mostrar(self, texto, acao, ocupado=False):
        if not hasattr(self, "barra_nuvem"):
            return
        self.barra_nuvem_lbl.set_label(texto)
        self.barra_nuvem_spinner.set_visible(ocupado)
        self.barra_nuvem_icone.set_visible(not ocupado)
        self.barra_nuvem_acao = acao
        rotulos = {"pausar": _t("Pausar"), "ligar": _t("Ligar"), "configurar": _t("Configurar")}
        self.barra_nuvem_btn.set_visible(acao in rotulos)
        if acao in rotulos:
            self.barra_nuvem_btn.set_label(rotulos[acao])
            (self.barra_nuvem_btn.add_css_class if acao == "configurar" else
             self.barra_nuvem_btn.remove_css_class)("suggested-action")

    def _barra_nuvem_clicou(self):
        acao = self.barra_nuvem_acao
        if acao == "pausar":
            self._nuvem_pausar()
        elif acao == "ligar":
            self._nuvem_ligar()
        elif acao == "configurar":
            self._abrir_nuvem()

    def _atualizar_barra_nuvem(self):
        """Mostra a barra só com o agente da nuvem escolhido; estado lido em segundo plano."""
        if not hasattr(self, "barra_nuvem"):
            return False
        aid = self.dropdown.atual().get("id") if getattr(self, "dropdown", None) else None
        visivel = aid == "nuvem"
        self.barra_nuvem.set_reveal_child(visivel)
        if not visivel:
            if self.barra_nuvem_tique:
                GLib.source_remove(self.barra_nuvem_tique)
                self.barra_nuvem_tique = 0
            return False
        if not N.configurado():
            self._barra_nuvem_mostrar(_t("Ligue uma conta grátis do Kaggle para usar a GPU da nuvem"), "configurar")
            return False
        if getattr(self, "barra_nuvem_lendo", False):
            return False
        self.barra_nuvem_lendo = True

        def worker():
            e = N.estado()
            cota, quando = self.barra_nuvem_cota
            GLib.idle_add(self._barra_nuvem_preencher, e, cota)    # estado na hora; a cota vem depois
            if time.time() - quando > 300:      # a cota muda devagar: no máximo a cada 5 min
                self.barra_nuvem_cota = (cota, time.time())
                try:
                    cota = N.cota()
                except (N.ErroNuvem, OSError):
                    cota = None
                self.barra_nuvem_cota = (cota, time.time())
                GLib.idle_add(self._barra_nuvem_preencher, e, cota, False)

        threading.Thread(target=worker, daemon=True).start()
        if not self.barra_nuvem_tique:
            self.barra_nuvem_tique = GLib.timeout_add_seconds(20, self._barra_nuvem_tique)
        return False

    def _barra_nuvem_tique(self):
        self.barra_nuvem_tique = 0
        self._atualizar_barra_nuvem()
        return False

    def _barra_nuvem_preencher(self, e, cota, fim_leitura=True):
        if fim_leitura:
            self.barra_nuvem_lendo = False
        if getattr(self, "nuvem_pausando", False):
            return False
        horas = ""
        if cota:
            horas = " · " + _t("%1 de %2 h usadas na semana", _horas(cota["usadas"]), _horas(cota["total"]))
        if e["ligado"]:
            ocioso = int(e.get("ocioso") or 0) // 60
            extra = (" · " + _t("parada há %1 min", ocioso)) if ocioso >= 2 else ""
            self._barra_nuvem_mostrar(_t("GPU ligada") + extra + horas, "pausar")
        elif e.get("ligando"):
            self._barra_nuvem_mostrar(_etapa(e)[0] + horas, "pausar", ocupado=True)
        elif e.get("erro"):
            self._barra_nuvem_mostrar(_t("Não deu para ligar") + ": " + _t(e["erro"]), "ligar")
        else:
            self._barra_nuvem_mostrar(_t("GPU desligada: liga na próxima mensagem") + horas, "ligar")
        return False


CSS = """
.nuvem-site { border-radius: 14px; border: 1px solid alpha(@window_fg_color, 0.14); }
.nuvem-endereco { padding: 5px 12px 5px 6px; background-color: alpha(@window_fg_color, 0.05); }
.barra-nuvem {
  margin: 0 4px 6px 4px;
  padding: 6px 8px 6px 14px;
  border-radius: 14px;
  background-color: alpha(@error_bg_color, 0.08);
  border: 1px solid alpha(@error_color, 0.25);
  font-size: 0.92em;
}
.barra-nuvem-btn { min-height: 26px; padding: 0 14px; }
"""
