""""Sem censura (nuvem)": assistente de boas-vindas, painel da conta e barra de pausa no chat.

O assistente leva a pessoa do zero até a 1ª conversa:
  boas-vindas → entrar no Kaggle (site dentro da janela) → verificar o telefone →
  chave de acesso (o token é pego sozinho da página ou da área de transferência) →
  escolher o modelo → pronto.
Com a conta ligada, a mesma janela vira o painel: cota da semana, ligar/pausar a GPU,
trocar de modelo e desconectar. No chat, a barra da nuvem mostra o estado e pausa a GPU
(são só ~30 h por semana).
"""
import re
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
JS_TOKEN = r"""(() => {
  const re = /KGAT_[A-Za-z0-9_-]{16,}/;
  let m = (document.body && document.body.innerText || '').match(re);
  if (m) return m[0];
  for (const el of document.querySelectorAll('input, textarea, code, pre')) {
    const k = String(el.value || el.textContent || '').match(re);
    if (k) return k[0];
  }
  return '';
})()"""


def _gb(b):
    return f"{b / 1e9:.0f} GB"


def _horas(h):
    return f"{h:.1f}".replace(".", ",").replace(",0", "")


class NuvemMixin:
    nuvem_dialog = None

    # ── janela: assistente ou painel ─────────────────────────────────────────
    def _abrir_nuvem(self, refazer=False):
        if self.nuvem_dialog:
            self.nuvem_dialog.present(self)
            return
        d = Adw.Dialog()
        d.set_title(_t("Sem censura na nuvem"))
        d.set_content_width(980)
        d.set_content_height(760)
        d.connect("closed", self._nuvem_fechou)
        self.nuvem_nav = Adw.NavigationView()
        self.nuvem_toast = Adw.ToastOverlay()
        self.nuvem_toast.set_child(self.nuvem_nav)
        d.set_child(self.nuvem_toast)
        self.nuvem_dialog = d
        self.nuvem_web = None
        self.nuvem_vigia = 0
        self.nuvem_usuario = N.config().get("usuario", "")
        self.nuvem_token = {}
        self.nuvem_modelo = N.config().get("modelo", "")
        if N.configurado() and not refazer:
            self.nuvem_nav.add(self._nuvem_pg_painel())
        else:
            self.nuvem_nav.add(self._nuvem_pg_inicio())
        self.nuvem_nav.connect("notify::visible-page", lambda *_a: self._nuvem_pagina_mudou())
        d.present(self)
        self._nuvem_pagina_mudou()

    def _nuvem_fechou(self, *_a):
        if self.nuvem_vigia:
            GLib.source_remove(self.nuvem_vigia)
            self.nuvem_vigia = 0
        self.nuvem_dialog = None
        self.nuvem_web = None
        self._atualizar_barra_nuvem()

    def _toast_nuvem(self, texto):
        if self.nuvem_dialog and texto:
            self.nuvem_toast.add_toast(Adw.Toast.new(texto))

    def _nuvem_pagina(self, tag, titulo, corpo, passo=None):
        tv = Adw.ToolbarView()
        h = Adw.HeaderBar()
        sub = _t("Passo %1 de 5", passo) if passo else ""
        h.set_title_widget(Adw.WindowTitle(title=titulo, subtitle=sub))
        tv.add_top_bar(h)
        tv.set_content(corpo)
        return Adw.NavigationPage(child=tv, title=titulo, tag=tag)

    def _nuvem_rodape(self, *botoes):
        b = Gtk.Box(spacing=8)
        b.set_halign(Gtk.Align.END)
        for m in ("top", "bottom", "start", "end"):
            getattr(b, f"set_margin_{m}")(12)
        for x in botoes:
            b.append(x)
        return b

    def _nuvem_botao(self, rotulo, acao, destaque=False):
        b = Gtk.Button(label=rotulo)
        b.add_css_class("pill")
        if destaque:
            b.add_css_class("suggested-action")
        b.connect("clicked", lambda _b: acao())
        return b

    def _nuvem_pagina_mudou(self):
        if not self.nuvem_dialog:
            return
        pg = self.nuvem_nav.get_visible_page()
        tag = pg.get_tag() if pg else ""
        if self.nuvem_vigia:
            GLib.source_remove(self.nuvem_vigia)
            self.nuvem_vigia = 0
        conteudo = pg.get_child().get_content() if pg else None
        if getattr(conteudo, "_moldura", None) is not None and self.nuvem_web is not None:
            self._nuvem_mostrar_site(conteudo)    # voltou um passo: o site vem junto
        if tag == "token":
            self.nuvem_vigia = GLib.timeout_add(1300, self._nuvem_procurar_token)
        elif tag == "painel":
            self._nuvem_painel_atualizar()

    # ── 1. boas-vindas ───────────────────────────────────────────────────────
    def _nuvem_pg_inicio(self):
        st = Adw.StatusPage(icon_name="weather-overcast-symbolic", title=_t("IA sem censura, de graça, na nuvem"))
        st.set_description(_t(
            "Modelos grandes e sem filtros rodando numa GPU grátis do Kaggle (do Google), mesmo que este "
            "computador seja fraco. Você ganha cerca de 30 horas de GPU por semana; a GPU liga na 1ª mensagem, "
            "se desliga sozinha depois de 30 min parada e você pode pausar quando quiser.\n\n"
            "Vamos preparar em 5 passos: entrar no Kaggle, verificar o telefone, pegar a chave de acesso e "
            "escolher o modelo. Leva uns 3 minutos."))
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        st.set_vexpand(True)
        caixa.append(st)
        lista = Gtk.ListBox()
        lista.add_css_class("boxed-list")
        lista.set_selection_mode(Gtk.SelectionMode.NONE)
        lista.set_margin_start(60)
        lista.set_margin_end(60)
        for icone, titulo, sub in (
                ("security-high-symbolic", _t("Privado"), _t("O notebook fica privado na sua conta e só aceita a senha "
                                                              "gerada neste computador.")),
                ("utilities-terminal-symbolic", _t("Mesmo poder dos outros agentes"),
                 _t("Comandos e arquivos continuam rodando aqui; só o modelo fica na nuvem.")),
                ("dialog-warning-symbolic", _t("Responsabilidade"),
                 _t("Sem filtros: você é responsável pelo que pede.")),):
            r = Adw.ActionRow(title=titulo, subtitle=sub)
            r.add_prefix(Gtk.Image.new_from_icon_name(icone))
            lista.append(r)
        caixa.append(lista)
        caixa.append(self._nuvem_rodape(self._nuvem_botao(_t("Começar"), self._nuvem_ir_login, True)))
        return self._nuvem_pagina("inicio", _t("Boas-vindas"), caixa)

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
            self.nuvem_web = web
        return self.nuvem_web

    def _nuvem_caixa_site(self, passos, url, extra=None, botoes=()):
        """Página com as instruções em cima, o site no meio e os botões embaixo."""
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        topo = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        for m in ("top", "start", "end"):
            getattr(topo, f"set_margin_{m}")(14)
        topo.set_margin_bottom(8)
        for i, p in enumerate(passos, 1):
            lbl = Gtk.Label(label=f"{i}. {p}", xalign=0, wrap=True)
            lbl.set_wrap_mode(Pango.WrapMode.WORD_CHAR)
            topo.append(lbl)
        caixa.append(topo)
        web = self._nuvem_webview()
        moldura = Gtk.Frame()
        moldura.add_css_class("nuvem-site")
        moldura.set_margin_start(14)
        moldura.set_margin_end(14)
        moldura.set_vexpand(True)
        if web is None:
            aviso = Adw.StatusPage(icon_name="web-browser-symbolic", title=_t("Abra o site no navegador"),
                                   description=_t("Use o botão abaixo e volte para cá."))
            moldura.set_child(aviso)
        caixa.append(moldura)
        if extra is not None:
            extra.set_margin_start(14)
            extra.set_margin_end(14)
            extra.set_margin_top(10)
            caixa.append(extra)
        externo = Gtk.Button(label=_t("Abrir no navegador"))
        externo.add_css_class("flat")
        externo.set_tooltip_text(_t("Se o login com o Google não funcionar aqui dentro"))
        externo.connect("clicked", lambda _b: Gtk.UriLauncher.new(self._nuvem_url_atual(url)).launch(self, None))
        rod = self._nuvem_rodape(externo, *botoes)
        caixa.append(rod)
        caixa._url = url
        caixa._moldura = moldura
        return caixa

    def _nuvem_url_atual(self, padrao):
        if self.nuvem_web is not None and self.nuvem_web.get_uri():
            return self.nuvem_web.get_uri()
        return padrao

    def _nuvem_mostrar_site(self, caixa):
        """O WebView é um só: muda de moldura a cada passo."""
        web = self._nuvem_webview()
        if web is None:
            return
        pai = web.get_parent()
        if pai is not caixa._moldura:
            if pai is not None:
                pai.set_child(None)
            caixa._moldura.set_child(web)
        if caixa._url and not (web.get_uri() or "").startswith(caixa._url.split("?")[0]):
            web.load_uri(caixa._url)

    # ── 2. entrar no Kaggle ──────────────────────────────────────────────────
    def _nuvem_ir_login(self):
        self.nuvem_lbl_login = Gtk.Label(xalign=0, wrap=True)
        self.nuvem_lbl_login.add_css_class("dim-label")
        self.nuvem_lbl_login.set_label(_t("Esperando você entrar…"))
        def ja_entrei():
            if self.nuvem_web is not None:
                self.nuvem_web.load_uri(KAGGLE + "/me")     # o /me diz o usuário e o assistente segue
            else:
                self._nuvem_ir_telefone()
        prox = self._nuvem_botao(_t("Já entrei"), ja_entrei, True)
        caixa = self._nuvem_caixa_site(
            [_t("Entre no Kaggle aqui embaixo (ou crie uma conta grátis em “Register”)."),
             _t("Pode usar e-mail ou a conta Google. Ao terminar, o assistente segue sozinho.")],
            URL_LOGIN, extra=self.nuvem_lbl_login, botoes=(prox,))
        self.nuvem_nav.push(self._nuvem_pagina("login", _t("Entrar no Kaggle"), caixa, 1))
        self._nuvem_mostrar_site(caixa)

    def _nuvem_carregou(self, web, evento):
        if evento != WebKit.LoadEvent.FINISHED or not self.nuvem_dialog:
            return
        pg = self.nuvem_nav.get_visible_page()
        tag = pg.get_tag() if pg else ""
        u = urlparse(web.get_uri() or "")
        if "kaggle.com" not in u.netloc:
            return
        partes = [x for x in u.path.split("/") if x]
        if tag == "login":
            if len(partes) == 1 and partes[0].lower() not in RESERVADOS and N.USUARIO_RE.match(partes[0]):
                self.nuvem_usuario = partes[0]
                self._toast_nuvem(_t("Conta %1 conectada", partes[0]))
                self._nuvem_ir_telefone()
            elif not partes or partes[0] in ("code", "datasets", "competitions", "models"):
                # entrou e caiu na página inicial: o /me diz quem é
                web.load_uri(KAGGLE + "/me")
            elif partes[:1] == ["account"]:
                self.nuvem_lbl_login.set_label(_t("Esperando você entrar…"))

    # ── 3. telefone ──────────────────────────────────────────────────────────
    def _nuvem_ir_telefone(self):
        if self.nuvem_nav.get_visible_page().get_tag() != "login":
            return
        prox = self._nuvem_botao(_t("Já verifiquei"), self._nuvem_ir_token, True)
        caixa = self._nuvem_caixa_site(
            [_t("O Kaggle só libera GPU para contas com o celular verificado (é grátis e feito uma vez só)."),
             _t("Na página abaixo, procure “Phone verification” e clique em “Not verified” para receber o código "
                "por SMS."),
             _t("Se já aparecer “Verified”, é só seguir.")],
            URL_CONTA, botoes=(prox,))
        self.nuvem_nav.push(self._nuvem_pagina("telefone", _t("Verificar o telefone"), caixa, 2))
        self._nuvem_mostrar_site(caixa)

    # ── 4. chave de acesso ───────────────────────────────────────────────────
    def _nuvem_ir_token(self):
        grupo = Adw.PreferencesGroup()
        self.nuvem_row_usuario = Adw.EntryRow(title=_t("Seu usuário no Kaggle"))
        self.nuvem_row_usuario.set_text(self.nuvem_usuario)
        grupo.add(self.nuvem_row_usuario)
        self.nuvem_row_token = Adw.PasswordEntryRow(title=_t("Chave de acesso (começa com KGAT_)"))
        self.nuvem_row_token.connect("changed", lambda r: self._nuvem_token_digitado(r.get_text()))
        grupo.add(self.nuvem_row_token)
        self.nuvem_lbl_token = Gtk.Label(xalign=0, wrap=True)
        self.nuvem_lbl_token.add_css_class("dim-label")
        self.nuvem_lbl_token.set_label(_t("Procurando a chave na página… (ou cole aqui em cima)"))
        extra = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        extra.append(grupo)
        extra.append(self.nuvem_lbl_token)
        self.nuvem_btn_conferir = self._nuvem_botao(_t("Conferir e continuar"), self._nuvem_conferir, True)
        caixa = self._nuvem_caixa_site(
            [_t("Na mesma página de configurações, desça até a seção “API”."),
             _t("Clique em “Generate New Token” (gerar novo token) e confirme."),
             _t("O assistente pega a chave sozinho assim que ela aparecer. Ela fica guardada só neste computador.")],
            URL_CONTA, extra=extra, botoes=(self.nuvem_btn_conferir,))
        self.nuvem_nav.push(self._nuvem_pagina("token", _t("Chave de acesso"), caixa, 3))
        self._nuvem_mostrar_site(caixa)

    def _nuvem_token_digitado(self, texto):
        achado = N.ler_token(texto)
        if achado:
            self.nuvem_token = achado
            if achado.get("usuario") and not self.nuvem_row_usuario.get_text().strip():
                self.nuvem_row_usuario.set_text(achado["usuario"])
            self.nuvem_lbl_token.set_label(_t("Chave encontrada ✓"))

    def _nuvem_procurar_token(self):
        """Olha a página (e a área de transferência) atrás do token recém-gerado."""
        if not self.nuvem_dialog:
            self.nuvem_vigia = 0
            return False
        if self.nuvem_token:
            return True
        web = self.nuvem_web
        if web is not None:
            def fim(w, res, _d=None):
                try:
                    v = w.evaluate_javascript_finish(res)
                    txt = v.to_string() if v is not None else ""
                except GLib.Error:
                    txt = ""
                if txt and txt.startswith("KGAT_") and not self.nuvem_token:
                    self.nuvem_row_token.set_text(txt)
                    self._toast_nuvem(_t("Chave encontrada na página"))
            web.evaluate_javascript(JS_TOKEN, -1, None, None, None, fim, None)
        clip = Gdk.Display.get_default().get_clipboard()

        def colado(c, res):
            try:
                txt = c.read_text_finish(res) or ""
            except GLib.Error:
                return
            if N.ler_token(txt) and not self.nuvem_token and self.nuvem_dialog:
                self.nuvem_row_token.set_text(txt.strip())
                self._toast_nuvem(_t("Chave copiada encontrada"))
        clip.read_text_async(None, colado)
        return True

    def _nuvem_conferir(self):
        usuario = self.nuvem_row_usuario.get_text().strip().lstrip("@")
        tok = self.nuvem_token or N.ler_token(self.nuvem_row_token.get_text())
        if not N.USUARIO_RE.match(usuario):
            self.nuvem_lbl_token.set_label(_t("Escreva o seu usuário do Kaggle (aparece no endereço do seu perfil)."))
            return
        if not tok and not N.configurado():
            self.nuvem_lbl_token.set_label(_t("Falta a chave: clique em “Generate New Token” na página."))
            return
        self.nuvem_btn_conferir.set_sensitive(False)
        self.nuvem_lbl_token.set_label(_t("Conferindo com o Kaggle…"))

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
        if not self.nuvem_dialog:
            return False
        self.nuvem_btn_conferir.set_sensitive(True)
        if erro:
            self.nuvem_token = {}
            self.nuvem_lbl_token.set_label(erro)
            return False
        self.nuvem_cota = info
        self.nuvem_usuario = N.config().get("usuario", "")
        self._nuvem_ir_modelo()
        return False

    # ── 5. modelo ────────────────────────────────────────────────────────────
    def _nuvem_ir_modelo(self):
        pagina = Adw.PreferencesPage()
        self.nuvem_g_modelos = Adw.PreferencesGroup(
            title=_t("Escolha o modelo"),
            description=_t("Os melhores modelos sem censura do Hugging Face que cabem na GPU grátis (até 22 GB). "
                           "O primeiro é o recomendado; dá para trocar depois."))
        r = Adw.ActionRow(title=_t("Consultando o Hugging Face…"))
        r.add_suffix(Adw.Spinner())
        self.nuvem_g_modelos.add(r)
        self.nuvem_linhas_modelo = [r]
        pagina.add(self.nuvem_g_modelos)
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        pagina.set_vexpand(True)
        caixa.append(pagina)
        caixa.append(self._nuvem_rodape(self._nuvem_botao(_t("Continuar"), self._nuvem_ir_pronto, True)))
        self.nuvem_nav.push(self._nuvem_pagina("modelo", _t("Modelo"), caixa, 4))

        def worker():
            try:
                rec = N.recomendados().get("livre") or []
            except Exception:  # noqa: BLE001
                rec = []
            GLib.idle_add(self._nuvem_mostrar_modelos, rec)

        threading.Thread(target=worker, daemon=True).start()

    def _nuvem_mostrar_modelos(self, rec):
        if not self.nuvem_dialog:
            return False
        for r in self.nuvem_linhas_modelo:
            self.nuvem_g_modelos.remove(r)
        self.nuvem_linhas_modelo = []
        grupo_radio = None
        atual = self.nuvem_modelo
        opcoes = []
        for d in rec[:6]:
            a = next((x for x in d["arquivos"] if x["quant"] == d["indicado"]), None)
            if a:
                opcoes.append((a["nome"], L.rotulo(a["nome"]),
                               " · ".join(p for p in (f"{d['params']:g} bi".replace(".", ",") if d.get("params") else "",
                                                       a["quant"], _gb(a["tamanho"]),
                                                       _t("%1 downloads", f"{d.get('downloads', 0):,}".replace(",", ".")))
                                          if p)))
        if not opcoes:
            opcoes = [("", _t("Automático"), _t("O melhor modelo sem censura do momento, escolhido ao ligar"))]
        if atual and atual not in [o[0] for o in opcoes]:
            opcoes.insert(0, (atual, L.rotulo(atual), _t("Escolhido antes")))
        if not atual:
            self.nuvem_modelo = opcoes[0][0]
        for i, (nome, rotulo, sub) in enumerate(opcoes):
            r = Adw.ActionRow(title=rotulo, subtitle=sub)
            r.set_title_lines(1)
            ck = Gtk.CheckButton()
            ck.set_group(grupo_radio)
            grupo_radio = grupo_radio or ck
            ck.set_active(nome == self.nuvem_modelo)
            ck.connect("toggled", lambda c, n=nome: c.get_active() and setattr(self, "nuvem_modelo", n))
            r.add_prefix(ck)
            r.set_activatable_widget(ck)
            if i == 0 and nome != atual:
                selo = Gtk.Label(label="★ " + _t("Recomendado"))
                selo.add_css_class("ia-selo")
                selo.add_css_class("ia-selo-melhor")
                selo.set_valign(Gtk.Align.CENTER)
                r.add_suffix(selo)
            self.nuvem_g_modelos.add(r)
            self.nuvem_linhas_modelo.append(r)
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
        st = Adw.StatusPage(icon_name="emblem-ok-symbolic", title=_t("Tudo pronto!"))
        livre = max(0.0, (cota.get("total") or 30) - (cota.get("usadas") or 0))
        st.set_description(_t(
            "Conta %1 ligada. Você tem %2 h de GPU nesta semana.\n\nA 1ª mensagem liga a GPU (leva de 3 a 8 "
            "minutos na primeira vez, para baixar o modelo). Use “Pausar” na barra acima da caixa de mensagem "
            "para parar de gastar horas quando terminar.", self.nuvem_usuario, _horas(livre)))
        st.set_vexpand(True)
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        caixa.append(st)
        self.nuvem_sw_ligar = Adw.SwitchRow(title=_t("Já ir ligando a GPU agora"),
                                            subtitle=_t("Adianta a espera da 1ª mensagem"))
        self.nuvem_sw_ligar.set_active(True)
        g = Gtk.ListBox()
        g.add_css_class("boxed-list")
        g.set_selection_mode(Gtk.SelectionMode.NONE)
        g.set_margin_start(80)
        g.set_margin_end(80)
        g.append(self.nuvem_sw_ligar)
        caixa.append(g)
        caixa.append(self._nuvem_rodape(self._nuvem_botao(_t("Começar a conversar"), self._nuvem_concluir, True)))
        self.nuvem_nav.push(self._nuvem_pagina("pronto", _t("Pronto"), caixa, 5))

    def _nuvem_concluir(self):
        ligar = self.nuvem_sw_ligar.get_active()
        if self.nuvem_dialog:
            self.nuvem_dialog.close()
        self._abrir_sessao_nuvem()
        if ligar:
            self._nuvem_ligar()

    def _abrir_sessao_nuvem(self):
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
        pagina = Adw.PreferencesPage()
        g = Adw.PreferencesGroup(title=_t("GPU grátis"))
        self.nuvem_row_gpu = Adw.ActionRow(title=_t("Conferindo…"))
        self.nuvem_row_gpu.add_prefix(Gtk.Image.new_from_icon_name("weather-overcast-symbolic"))
        self.nuvem_btn_gpu = Gtk.Button(label=_t("Ligar"))
        self.nuvem_btn_gpu.set_valign(Gtk.Align.CENTER)
        self.nuvem_btn_gpu.connect("clicked", lambda _b: self._nuvem_alternar())
        self.nuvem_row_gpu.add_suffix(self.nuvem_btn_gpu)
        g.add(self.nuvem_row_gpu)
        self.nuvem_row_cota = Adw.ActionRow(title=_t("Horas desta semana"))
        self.nuvem_row_cota.add_prefix(Gtk.Image.new_from_icon_name("alarm-symbolic"))
        self.nuvem_barra_cota = Gtk.LevelBar()
        self.nuvem_barra_cota.set_size_request(160, -1)
        self.nuvem_barra_cota.set_valign(Gtk.Align.CENTER)
        self.nuvem_row_cota.add_suffix(self.nuvem_barra_cota)
        g.add(self.nuvem_row_cota)
        pagina.add(g)

        g2 = Adw.PreferencesGroup(title=_t("Modelo"))
        ops = [{"valor": "", "rotulo": _t("Automático (melhor sem censura)")}] + N.opcoes_modelo()
        atual = N.config().get("modelo", "")
        combo = Adw.ComboRow(title=_t("Modelo na nuvem"),
                             subtitle=_t("Trocar vale na próxima vez que a GPU ligar"))
        combo.set_model(Gtk.StringList(strings=[o["rotulo"] for o in ops]))
        combo.set_selected(next((i for i, o in enumerate(ops) if o["valor"] == atual), 0))
        combo.connect("notify::selected", lambda c, _p: self._nuvem_trocar_modelo(ops[c.get_selected()]["valor"]))
        g2.add(combo)
        mais = Adw.ActionRow(title=_t("Ver outros modelos recomendados"))
        mais.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
        mais.set_activatable(True)
        mais.connect("activated", lambda _r: self._nuvem_ir_modelo_painel())
        g2.add(mais)
        pagina.add(g2)

        g3 = Adw.PreferencesGroup(title=_t("Conta do Kaggle"))
        conta = Adw.ActionRow(title=N.config().get("usuario", ""), subtitle=_t("Conectada"))
        conta.add_prefix(Gtk.Image.new_from_icon_name("avatar-default-symbolic"))
        sair = Gtk.Button(label=_t("Desconectar"))
        sair.add_css_class("destructive-action")
        sair.set_valign(Gtk.Align.CENTER)
        sair.connect("clicked", lambda _b: self._nuvem_confirmar_desconectar())
        conta.add_suffix(sair)
        g3.add(conta)
        refazer = Adw.ActionRow(title=_t("Refazer o passo a passo"),
                                subtitle=_t("Trocar de conta ou gerar uma chave nova"))
        refazer.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
        refazer.set_activatable(True)
        refazer.connect("activated", lambda _r: (self.nuvem_nav.push(self._nuvem_pg_inicio())))
        g3.add(refazer)
        pagina.add(g3)

        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        pagina.set_vexpand(True)
        caixa.append(pagina)
        caixa.append(self._nuvem_rodape(self._nuvem_botao(_t("Abrir a sessão"), lambda: (
            self.nuvem_dialog.close(), self._abrir_sessao_nuvem()), True)))
        return self._nuvem_pagina("painel", _t("Sem censura na nuvem"), caixa)

    def _nuvem_ir_modelo_painel(self):
        self.nuvem_modelo = N.config().get("modelo", "")
        self._nuvem_ir_modelo()
        pg = self.nuvem_nav.get_visible_page()
        caixa = pg.get_child().get_content()
        rod = caixa.get_last_child()
        caixa.remove(rod)
        caixa.append(self._nuvem_rodape(self._nuvem_botao(_t("Usar este modelo"), lambda: (
            self._nuvem_trocar_modelo(self.nuvem_modelo), self.nuvem_nav.pop()), True)))

    def _nuvem_trocar_modelo(self, valor):
        c = N.config()
        if valor:
            c["modelo"] = valor
        else:
            c.pop("modelo", None)
        N.gravar_config(c)
        self._toast_nuvem(_t("Modelo trocado: vale na próxima vez que a GPU ligar"))

    def _nuvem_painel_atualizar(self):
        def worker():
            e = N.estado()
            GLib.idle_add(self._nuvem_painel_preencher, e, self.barra_nuvem_cota[0])   # o estado já aparece
            try:
                cota = N.cota()
                self.barra_nuvem_cota = (cota, time.time())
            except (N.ErroNuvem, OSError):
                cota = None
            GLib.idle_add(self._nuvem_painel_preencher, e, cota)

        threading.Thread(target=worker, daemon=True).start()

    def _nuvem_painel_preencher(self, e, cota):
        if not self.nuvem_dialog or not hasattr(self, "nuvem_row_gpu"):
            return False
        if e["ligado"]:
            self.nuvem_row_gpu.set_title(_t("GPU ligada"))
            self.nuvem_row_gpu.set_subtitle(L.rotulo(e["modelo"]) if e.get("modelo") else "")
            self.nuvem_btn_gpu.set_label(_t("Pausar"))
        elif e.get("ligando"):
            self.nuvem_row_gpu.set_title(_t("Ligando a GPU…"))
            self.nuvem_row_gpu.set_subtitle(_t("Leva alguns minutos"))
            self.nuvem_btn_gpu.set_label(_t("Pausar"))
        else:
            self.nuvem_row_gpu.set_title(_t("GPU desligada"))
            self.nuvem_row_gpu.set_subtitle(_t("Não gasta horas. Liga sozinha na próxima mensagem."))
            self.nuvem_btn_gpu.set_label(_t("Ligar"))
        if cota:
            self.nuvem_row_cota.set_subtitle(_t("%1 de %2 h usadas", _horas(cota["usadas"]), _horas(cota["total"])))
            self.nuvem_barra_cota.set_max_value(max(1.0, cota["total"]))
            self.nuvem_barra_cota.set_value(min(cota["usadas"], cota["total"] or 1))
        else:
            self.nuvem_row_cota.set_subtitle(_t("Não deu para ler a cota agora"))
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
                GLib.idle_add(lambda: (self.nuvem_dialog and self.nuvem_dialog.close(), self._carregar_agentes(),
                                       self._atualizar_barra_nuvem(), False)[-1])

            threading.Thread(target=worker, daemon=True).start()

        a.connect("response", resp)
        a.present(self.nuvem_dialog)

    # ── ligar / pausar ───────────────────────────────────────────────────────
    def _nuvem_ligar(self):
        """Liga em segundo plano (o chat também liga sozinho na 1ª mensagem)."""
        import subprocess
        subprocess.Popen(["simba-ia-local", "nuvem", "ligar"], stdin=subprocess.DEVNULL,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        self._toast_nuvem(_t("Ligando a GPU… pode conversar enquanto isso"))
        GLib.timeout_add(1500, lambda: (self._atualizar_barra_nuvem(), self.nuvem_dialog
                                        and self._nuvem_painel_atualizar(), False)[-1])

    def _nuvem_pausar(self):
        self.nuvem_pausando = True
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
        if self.nuvem_dialog:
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
            self._barra_nuvem_mostrar(_t("Ligando a GPU…") + horas, "pausar", ocupado=True)
        else:
            self._barra_nuvem_mostrar(_t("GPU desligada: liga na próxima mensagem") + horas, "ligar")
        return False


CSS = """
.nuvem-site { border-radius: 12px; }
.nuvem-site > * { border-radius: 12px; }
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
