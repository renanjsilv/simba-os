"""Tela de entrar na conta de cada agente: nativa, sem terminal à vista.

O login continua sendo o oficial de cada programa, rodando escondido (`login_motor.Sessao`); aqui a
pessoa só vê o que importa: abrir o navegador, conferir o código, colar um código ou uma chave, e o fim.
"""
import os
from pathlib import Path
import re
import subprocess
import sys
import threading

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gio, GLib, Gtk  # noqa: E402

sys.path.insert(0, "/usr/share/simba-apps/idiomas")
from simba_i18n import t as _t  # noqa: E402

from animacoes import Halo  # noqa: E402
import guia  # noqa: E402
import login_motor as L  # noqa: E402
import marcas  # noqa: E402
import motor as M  # noqa: E402

HOME = Path.home()

QUAL_CONTA = {
    "claude": "Use a mesma conta do site claude.ai. Vale para os planos Pro, Max, Team e Enterprise.",
    "codex": "Use a mesma conta do ChatGPT. Vale para os planos Plus, Pro e Business.",
    "agy": "Use a sua conta Google.",
    "grok": "Use a mesma conta do Grok (xAI).",
    "opencode": "O OpenCode já funciona grátis, sem conta. Entre só se quiser usar uma conta ou uma chave sua.",
}
# outras formas de entrar: (forma, título, explicação, ícone)
OUTRAS = {
    "claude": [("console", "Conta de desenvolvedor", "Claude Console, paga pelo uso", "claude")],
    "codex": [("aparelho", "Entrar por outro aparelho", "Digite um código no celular ou em outro computador", "codex"),
              ("chave", "Chave de API da OpenAI", "Paga pelo uso", "openai-symbolic")],
    "opencode": [("openai", "Conta do ChatGPT", "Usa o seu plano Plus, Pro ou Business", "codex"),
                 ("xai", "Conta do Grok", "Usa o seu plano SuperGrok", "grok-symbolic"),
                 ("chave:openrouter", "OpenRouter", "Chave de API", "openrouter-symbolic"),
                 ("chave:anthropic", "Anthropic", "Chave de API", "anthropic-symbolic"),
                 ("chave:openai", "OpenAI", "Chave de API", "openai-symbolic"),
                 ("chave:google", "Google Gemini", "Chave de API", "gemini"),
                 ("chave:groq", "Groq", "Chave de API", "groq-symbolic"),
                 ("chave:deepseek", "DeepSeek", "Chave de API", "deepseek"),
                 ("chave:mistral", "Mistral", "Chave de API", "mistral"),
                 ("chave:xai", "xAI", "Chave de API", "xai-symbolic")],
}
ONDE_CHAVE = {
    "openrouter": "https://openrouter.ai/keys", "anthropic": "https://console.anthropic.com/settings/keys",
    "openai": "https://platform.openai.com/api-keys", "google": "https://aistudio.google.com/apikey",
    "groq": "https://console.groq.com/keys", "deepseek": "https://platform.deepseek.com/api_keys",
    "mistral": "https://console.mistral.ai/api-keys", "xai": "https://console.x.ai",
}


def _ambiente(aid):
    env = dict(os.environ, **M.contas.ambiente(aid))
    env["PATH"] = f"{HOME}/.local/share/mise/shims:{HOME}/.local/bin:" + env.get("PATH", "/usr/bin")
    for k in ("SIMBA_NAVEGADOR", "SIMBA_CHAT"):
        env.pop(k, None)
    return env


def abrir_no_navegador(url):
    Gio.AppInfo.launch_default_for_uri(url, None)


class LoginMixin:
    login_dialog = None
    login_sessao = None
    login_aid = None
    conta_nova = None   # conta a mais recém-criada, ainda sem login: some se a pessoa desistir

    def _adicionar_conta(self, aid, nome):
        self.conta_nova = M.adicionar_conta(aid, nome)
        self._entrar_agente(self.conta_nova)

    # -- janela
    def _entrar_agente(self, aid):
        info = M.AGENTES.get(aid) or {}
        base = M.base(aid)
        if base not in L.FORMAS:
            return
        if velho := self.login_dialog:
            self._login_fechou(velho)
            velho.force_close()
        nome = info.get("nome", aid)
        d = Adw.Dialog(title=_t("Entrar no %1", nome), content_width=520, content_height=600)
        d.connect("closed", self._login_fechou)
        self.login_dialog, self.login_aid, self.login_forma, self.login_chave = d, aid, "conta", None
        self.login_nav = Adw.NavigationView()

        self.login_halo = Halo(marcas.icone_agente(aid, ""))
        self.login_titulo = guia.texto("", "title-2", centro=True)
        self.login_texto = guia.texto("", "login-texto", centro=True)

        # código para conferir no site
        self.login_codigo = Gtk.Label()
        self.login_codigo.add_css_class("login-codigo")
        copia = Gtk.Button(icon_name="edit-copy-symbolic", tooltip_text=_t("Copiar código"), valign=Gtk.Align.CENTER)
        copia.add_css_class("flat")
        copia.connect("clicked", lambda _b: self._login_copiar(self.login_codigo.get_label(), copia))
        linha = Gtk.Box(spacing=8, halign=Gtk.Align.CENTER)
        linha.append(self.login_codigo)
        linha.append(copia)
        self.login_dica_codigo = guia.texto("", "login-texto", centro=True)
        self.login_cx_codigo = guia.coluna(self.login_dica_codigo, linha, espaco=6, classe="guia-cartao")

        self.login_btn_abrir = guia.botao("", self._login_abrir, True)
        self.login_btn_abrir.set_halign(Gtk.Align.CENTER)
        self.login_status = guia.Situacao()

        # o site mostrou um código para trazer de volta
        self.login_campo = Adw.EntryRow(title=_t("Cole o código aqui"), show_apply_button=True)
        self.login_campo.connect("apply", lambda _e: self._login_enviar_codigo())
        self.login_campo.connect("entry-activated", lambda _e: self._login_enviar_codigo())
        lista = Gtk.ListBox(selection_mode=Gtk.SelectionMode.NONE)
        lista.add_css_class("boxed-list")
        lista.append(self.login_campo)
        self.login_abrir_codigo = guia.botao(_t("Abrir a página que mostra o código"), self._login_abrir_codigo, False, "flat")
        cx = guia.coluna(self.login_abrir_codigo, lista, espaco=8)
        cx.set_margin_top(8)
        self.login_cx_colar = Gtk.Expander(label=_t("O site mostrou um código?"), child=cx)

        self.login_btn_copiar = guia.botao(_t("Copiar endereço"), lambda: self._login_copiar(self.login_url, self.login_btn_copiar), False, "flat")
        self.login_btn_copiar.set_tooltip_text(_t("Para abrir em outra janela, como uma anônima"))
        self.login_btn_outras = guia.botao(_t("Outras formas de entrar"), self._login_outras, False, "flat")
        self.login_btn_repetir = guia.botao(_t("Tentar de novo"), lambda: self._login_iniciar(self.login_aid), True)
        self.login_btn_fim = guia.botao(_t("Concluir"), d.close)
        self.login_btn_conversar = guia.botao(_t("Conversar"), self._login_conversar, True)
        rodape = Adw.WrapBox(child_spacing=8, line_spacing=4, align=0.5)
        for b in (self.login_btn_copiar, self.login_btn_outras, self.login_btn_repetir, self.login_btn_fim, self.login_btn_conversar):
            rodape.append(b)

        corpo = guia.coluna(self.login_halo, self.login_titulo, self.login_texto, self.login_cx_codigo, self.login_btn_abrir,
                            self.login_status, self.login_cx_colar, rodape, espaco=14)
        self._login_margens(corpo)
        corpo.set_valign(Gtk.Align.CENTER)
        self.login_nav.add(self._login_pagina("entrar", "", corpo))
        d.set_child(self.login_nav)
        d.present(self)
        self._login_iniciar(aid)

    @staticmethod
    def _login_margens(w):
        for m, v in (("top", 6), ("bottom", 24), ("start", 28), ("end", 28)):
            getattr(w, f"set_margin_{m}")(v)

    @staticmethod
    def _login_pagina(tag, titulo, corpo):
        tv = Adw.ToolbarView()
        h = Adw.HeaderBar()
        h.set_show_title(bool(titulo))
        tv.add_top_bar(h)
        tv.set_content(guia.rolavel(corpo))
        return Adw.NavigationPage(child=tv, title=titulo or _t("Entrar"), tag=tag)

    # -- andamento
    def _login_iniciar(self, aid):
        """Começa (ou recomeça) o login na forma escolhida."""
        self._login_parar()
        base, nome = M.base(aid), M.AGENTES[aid]["nome"]
        self.login_url = self.login_url_codigo = None
        self.login_quer_abrir = False      # clicou antes de o endereço ficar pronto
        self.login_abriu = False
        por_chave = self.login_chave is not None
        (M.ESTADO / f"login-{aid}").unlink(missing_ok=True)
        self.login_halo.mudar("espera")
        self.login_titulo.set_label(_t("Entrar no %1", nome))
        txt = _t(QUAL_CONTA[base])
        if self.login_forma != "conta":
            txt = next((_t(x[2]) for x in OUTRAS.get(base, ()) if x[0] == self.login_forma), "")
        elif M.contas.eh_extra(aid):
            txt = _t("Confira o e-mail na página: se aparecer a conta que você já usa, saia dela e entre com a outra.")
        self.login_texto.set_label(txt)
        self.login_texto.set_visible(bool(txt))
        self.login_btn_abrir.set_label(_t("Abrir o navegador"))
        self.login_btn_abrir.add_css_class("suggested-action")
        self.login_btn_abrir.set_visible(not por_chave)
        self.login_btn_abrir.set_sensitive(True)
        self.login_btn_abrir.grab_focus()
        self.login_dica_codigo.set_label(_t("Digite este código no site") if self.login_forma == "aparelho"
                                         else _t("Confira se o site mostra este código"))
        self.login_status.set_visible(por_chave)
        self.login_status.dizer(_t("Guardando a chave…"))
        self.login_campo.set_text("")
        self.login_cx_colar.set_expanded(False)
        self.login_abrir_codigo.set_visible(False)
        self.login_btn_outras.set_visible(base in OUTRAS and not por_chave)
        for w in (self.login_cx_codigo, self.login_cx_colar, self.login_btn_copiar, self.login_btn_repetir,
                  self.login_btn_fim, self.login_btn_conversar):
            w.set_visible(False)
        if not M._achar(L.FORMAS[base]["conta"][0]):
            self._login_instalar(aid, base)
            return
        self._login_rodar(aid, base)

    def _login_rodar(self, aid, base):
        conferir = None
        if base == "agy":
            def conferir():
                return bool(M._verificar(aid, M.AGENTES[aid]))
        s = None

        def avisar(tipo, valor):
            GLib.idle_add(lambda: (self._login_evento(s, aid, tipo, valor), False)[1])
        s = L.Sessao(L.comando(base, self.login_forma), _ambiente(aid), avisar, self.login_chave, conferir)
        self.login_sessao = s
        s.iniciar()

    def _login_instalar(self, aid, base):
        """O programa do agente ainda não está no computador: instala antes, na mesma tela."""
        dlg = self.login_dialog
        self.login_btn_abrir.set_visible(False)
        self.login_btn_outras.set_visible(False)
        self.login_status.set_visible(True)
        self.login_status.dizer(_t("Preparando o %1. Pode levar alguns minutos…", M.AGENTES[base]["nome"]))

        def pronto(ok):
            if self.login_dialog is not dlg or self.login_aid != aid:
                return False
            if ok:
                self._login_iniciar(aid)
            else:
                self._login_erro(_t("Não deu para instalar o %1. Confira a internet e tente de novo.", M.AGENTES[base]["nome"]))
            return False

        def worker():
            try:
                subprocess.run(["/usr/bin/agentes", "instalar", base], stdin=subprocess.DEVNULL,
                               capture_output=True, timeout=1800)
            except (OSError, subprocess.SubprocessError):
                pass
            GLib.idle_add(pronto, bool(M._achar(L.FORMAS[base]["conta"][0])))
        threading.Thread(target=worker, daemon=True).start()

    def _login_evento(self, sessao, aid, tipo, valor):
        if sessao is not self.login_sessao or not self.login_dialog:
            return
        if tipo == "url":
            self.login_url = valor
            self.login_btn_copiar.set_visible(True)
            if self.login_quer_abrir:
                self._login_abrir()
        elif tipo == "url_codigo":
            self.login_url_codigo = valor
            self.login_abrir_codigo.set_visible(True)
        elif tipo == "codigo":
            self.login_codigo.set_label(valor)
            self.login_cx_codigo.set_visible(True)
        elif tipo == "pede_codigo":
            self.login_cx_colar.set_visible(self.login_abriu)
            self.login_pede_codigo = True
        elif tipo == "codigo_ruim":
            self.login_status.dizer(_t("Esse código está incompleto. Copie tudo o que o site mostrou."), "erro")
        elif tipo == "conectado":
            self._login_saiu(aid, 0)
        elif tipo == "fim" and self.login_conferindo is not sessao:
            self._login_saiu(aid, valor[0], valor[1])

    login_conferindo = None
    login_pede_codigo = False

    def _login_abrir(self):
        if not self.login_url:
            self.login_quer_abrir = True
            self.login_btn_abrir.set_sensitive(False)
            self.login_status.set_visible(True)
            self.login_status.dizer(_t("Preparando a página…"))
            return
        self.login_quer_abrir = False
        try:
            abrir_no_navegador(self.login_url)
        except GLib.Error:
            self.login_status.set_visible(True)
            self.login_status.dizer(_t("Não deu para abrir o navegador. Copie o endereço e abra você mesmo."), "erro")
            return
        self.login_abriu = True
        self.login_btn_abrir.set_sensitive(True)
        self.login_btn_abrir.set_label(_t("Abrir de novo"))
        self.login_btn_abrir.remove_css_class("suggested-action")
        self.login_status.set_visible(True)
        self.login_status.dizer(_t("Entre na página que abriu. Esta tela avisa quando terminar."))
        self.login_cx_colar.set_visible(self.login_pede_codigo)

    def _login_abrir_codigo(self):
        if self.login_url_codigo:
            abrir_no_navegador(self.login_url_codigo)
            self.login_campo.grab_focus()

    def _login_enviar_codigo(self):
        txt = self.login_campo.get_text().strip()
        if txt and self.login_sessao:
            self.login_status.dizer(_t("Conferindo o código…"))
            self.login_sessao.enviar(txt)

    def _login_copiar(self, txt, botao):
        if not txt:
            return
        self.get_clipboard().set(txt)
        antes = botao.get_label()
        if antes:
            botao.set_label(_t("Copiado"))
            GLib.timeout_add(1500, lambda: (botao.set_label(antes), False)[1])
            botao.set_sensitive(False)
            GLib.timeout_add(1500, lambda: (botao.set_sensitive(True), False)[1])
        else:
            botao.set_icon_name("object-select-symbolic")
            GLib.timeout_add(1500, lambda: (botao.set_icon_name("edit-copy-symbolic"), False)[1])

    # -- outras formas
    def _login_outras(self):
        base = M.base(self.login_aid)
        g = Adw.PreferencesGroup()
        for forma, titulo, sub, icone in OUTRAS[base]:
            g.add(self._login_linha(_t(titulo), _t(sub), icone, lambda f=forma, n=titulo: self._login_forma(f, _t(n))))
        if base == "opencode":
            g.add(self._login_linha(_t("Outro provedor"), _t("Escreva o nome dele e a chave"), "opencode-symbolic",
                                    lambda: self._login_pedir_chave("chave:", _t("Outro provedor"))))
        corpo = guia.coluna(g)
        self._login_margens(corpo)
        self.login_nav.push(self._login_pagina("outras", _t("Outras formas de entrar"), corpo))

    @staticmethod
    def _login_linha(titulo, sub, icone, acao):
        r = Adw.ActionRow(title=titulo, subtitle=sub, activatable=True)
        r.add_prefix(marcas.imagem(f"simba-ia-{icone}", 24))
        r.add_suffix(Gtk.Image.new_from_icon_name("go-next-symbolic"))
        r.connect("activated", lambda _r: acao())
        return r

    def _login_forma(self, forma, titulo):
        if forma.startswith("chave"):
            self._login_pedir_chave(forma, titulo)
            return
        self.login_forma, self.login_chave = forma, None
        self.login_nav.pop_to_tag("entrar")
        self._login_iniciar(self.login_aid)

    def _login_pedir_chave(self, forma, titulo):
        prov = "openai" if forma == "chave" else forma[6:]
        g = Adw.PreferencesGroup(description=_t("A chave fica só neste computador, guardada pelo próprio agente."))
        qual = None
        if not prov:
            qual = Adw.EntryRow(title=_t("Nome do provedor (ex.: together)"))
            g.add(qual)
        campo = Adw.PasswordEntryRow(title=_t("Cole a chave aqui"))
        g.add(campo)
        ok = guia.botao(_t("Entrar"), lambda: usar(), True)
        ok.set_halign(Gtk.Align.CENTER)
        ok.set_sensitive(False)

        def valida(*_a):
            ok.set_sensitive(len(campo.get_text().strip()) >= 8 and (qual is None or bool(
                re.fullmatch(r"[a-z0-9][a-z0-9._-]*", qual.get_text().strip().lower()))))

        def usar():
            if not ok.get_sensitive():
                return
            self.login_chave = re.sub(r"[\s\x00-\x1f]", "", campo.get_text())
            self.login_forma = forma if qual is None else "chave:" + qual.get_text().strip().lower()
            campo.set_text("")
            self.login_nav.pop_to_tag("entrar")
            self._login_iniciar(self.login_aid)
        for c in (campo, qual):
            if c is not None:
                c.connect("changed", valida)
                c.connect("entry-activated", lambda _e: usar())
        onde = None
        if url := ONDE_CHAVE.get(prov):
            onde = guia.botao(_t("Criar uma chave no site"), lambda: abrir_no_navegador(url), False, "flat")
            onde.set_halign(Gtk.Align.CENTER)
        corpo = guia.coluna(g, ok, onde, espaco=18)
        self._login_margens(corpo)
        self.login_campo_chave, self.login_btn_chave = campo, ok
        self.login_nav.push(self._login_pagina("chave", titulo, corpo))
        (qual or campo).grab_focus()

    # -- fim
    def _login_saiu(self, aid, status, motivo=""):
        if not self.login_dialog or self.login_aid != aid:
            return
        self.login_conferindo = sessao = self.login_sessao
        if status != 0:      # o programa desistiu: uma conta antiga guardada não conta como sucesso
            self._login_conferido(sessao, aid, False, None, motivo)
            return
        self.login_status.set_visible(True)
        self.login_status.dizer(_t("Conferindo a conta…"))
        self.login_btn_abrir.set_sensitive(False)

        def worker():
            try:
                ok = M.conectado(aid)
            except Exception:  # noqa: BLE001
                ok = None
            igual = M.contas.repetida(aid, list(M.AGENTES)) if ok else None
            GLib.idle_add(self._login_conferido, sessao, aid, ok, igual)

        threading.Thread(target=worker, daemon=True).start()

    def _login_erro(self, txt, detalhe=""):
        self.login_halo.mudar("erro")
        self.login_titulo.set_label(_t("Ainda não deu certo"))
        self.login_texto.set_label(detalhe)
        self.login_texto.set_visible(bool(detalhe))
        self.login_status.set_visible(True)
        self.login_status.dizer(txt, "erro")
        for w in (self.login_btn_abrir, self.login_cx_codigo, self.login_cx_colar, self.login_btn_copiar):
            w.set_visible(False)
        self.login_btn_outras.set_visible(M.base(self.login_aid) in OUTRAS)
        self.login_btn_repetir.set_visible(True)

    def _login_conferido(self, sessao, aid, ok, igual=None, motivo=""):
        if not self.login_dialog or self.login_aid != aid or sessao is not self.login_sessao:
            return False
        nome = M.AGENTES[aid]["nome"]
        if not ok:
            if self.login_chave is not None:
                self._login_erro(_t("A chave não foi aceita. Confira se copiou tudo e tente de novo."), motivo)
                # tentar de novo volta ao começo, sem guardar a chave recusada
                self.login_forma, self.login_chave = "conta", None
            else:
                self._login_erro(_t("O login não foi concluído. Tente de novo."), motivo)
        elif igual:
            self._login_erro(_t("Você entrou de novo na mesma conta de “%1” (%2). No navegador, saia dela, "
                                "entre com a outra e tente de novo.",
                                M.AGENTES[igual]["nome"], M.contas.identidade(aid)[0]))
        else:
            self.conta_nova = self.login_chave = None
            self.login_halo.mudar("ok")
            self.login_titulo.set_label(_t("Tudo pronto!"))
            email = M.contas.identidade(aid)[0]
            self.login_texto.set_label(email or "")
            self.login_texto.set_visible(bool(email))
            self.login_status.set_visible(True)
            self.login_status.dizer(_t("Pronto: %1 conectado.", nome), "ok")
            for w in (self.login_btn_abrir, self.login_cx_codigo, self.login_cx_colar, self.login_btn_copiar,
                      self.login_btn_outras):
                w.set_visible(False)
            self.login_btn_fim.set_visible(True)
            self.login_btn_conversar.set_visible(True)
            self.login_btn_conversar.grab_focus()
            M.ativar_agente(aid)
            self._esquecer_uso(aid)
        self._carregar_agentes()
        self._verificar_alertas_ambiente()
        if self.central_aberta:
            self._carregar_estado_central(forcar=True)
        self._boas_vindas_contas()
        return False

    def _login_conversar(self):
        """Fecha tudo e deixa o chat pronto com o agente que acabou de entrar."""
        aid = self.login_aid
        self.login_dialog.close()
        self._fechar_boas_vindas()
        if self.central_aberta:
            self._fechar_central()
        i = next((i for i, x in enumerate(self.dropdown_items) if x["id"] == aid), None)
        if i is not None:
            self.dropdown.escolher(i)
        self.text_input.grab_focus()

    def _login_parar(self):
        s, self.login_sessao = self.login_sessao, None
        self.login_conferindo = None
        self.login_pede_codigo = False
        if s is not None:
            s.parar()

    def _login_fechou(self, d):
        if d is not self.login_dialog:
            return
        self._login_parar()
        aid = self.login_aid
        self.login_dialog = self.login_aid = self.login_chave = None
        if aid and aid == self.conta_nova:
            self.conta_nova = None
            M.remover_conta(aid)
            self._carregar_agentes()
            if self.central_aberta:
                self._carregar_estado_central(rapido=True, depois_completo=True)


CSS = """
.login-texto { font-size: 14px; color: alpha(@window_fg_color, 0.72); }
.login-codigo { font-size: 28px; font-weight: 800; letter-spacing: 3px; font-feature-settings: "tnum"; }
"""
