"""Tela de login de cada agente, dentro do chat.

Em vez de abrir um terminal solto, roda o login oficial de cada CLI num terminal embutido
(VTE) com os passos explicados ao lado. Quando o login termina, confere a conta e avisa.
Sem o VTE (pacote vte4), cai no terminal externo de antes (`agentes entrar`).
"""
import os
from pathlib import Path
import subprocess
import sys
import threading

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, GLib, Gtk, Pango  # noqa: E402

try:
    gi.require_version("Vte", "3.91")
    from gi.repository import Vte  # noqa: E402
except (ValueError, ImportError):
    Vte = None

sys.path.insert(0, "/usr/share/simba-apps/idiomas")
from simba_i18n import t as _t  # noqa: E402

import marcas  # noqa: E402
import motor as M  # noqa: E402

HOME = Path.home()

# Passo a passo mostrado acima do terminal (o comando vem de motor.AGENTES[id]["login"]).
DICAS = {
    "claude": ["O navegador abre na página da Anthropic.",
               "Entre com a sua conta Claude (Pro ou Max) ou com uma chave de API.",
               "Clique em Autorizar. O login termina sozinho aqui."],
    "codex": ["O navegador abre no login da OpenAI.",
              "Entre com a conta do ChatGPT (Plus, Pro ou Business).",
              "Quando aparecer “Signed in”, pode voltar: termina sozinho."],
    "opencode": ["Opcional: o OpenCode já funciona grátis sem conta.",
                 "Use as setas para escolher o provedor e tecle Enter.",
                 "Siga o que aparecer (login no navegador ou chave de API)."],
    "copilot": ["Aparece um código de 8 letras. Ele abre a página do GitHub.",
                "Cole o código, entre na conta GitHub com Copilot e autorize.",
                "Volte aqui: termina sozinho."],
    "agy": ["Escolha entrar com a conta Google (setas e Enter).",
            "Conclua no navegador e volte para cá.",
            "Depois de entrar, digite /exit e tecle Enter."],
    "grok": ["O navegador abre na página da xAI.",
             "Entre com a sua conta do Grok e autorize.",
             "O login termina sozinho aqui."],
    "cursor-agent": ["O navegador abre na página do Cursor.",
                     "Entre na sua conta e autorize o acesso.",
                     "O login termina sozinho aqui."],
    "muse": ["Aparece um endereço e um código. Abra o endereço no navegador.",
             "Entre com a sua conta Meta, confira o código e aprove.",
             "O login termina sozinho aqui."],
    "crush": ["Escolha o provedor e informe a conta ou a chave de API.",
              "Depois de configurar, tecle Ctrl+C para sair."],
    "pi": ["Digite /login e tecle Enter para escolher o provedor.",
           "Conclua no navegador ou cole a chave de API.",
           "Depois, tecle Ctrl+C para sair."],
}


def _ambiente():
    env = dict(os.environ)
    caminho = f"{HOME}/.local/share/mise/shims:{HOME}/.local/bin:" + env.get("PATH", "/usr/bin")
    env.update(PATH=caminho, TERM="xterm-256color", COLORTERM="truecolor")
    for k in ("SIMBA_NAVEGADOR", "SIMBA_CHAT"):
        env.pop(k, None)
    return [f"{k}={v}" for k, v in env.items()]


class LoginMixin:
    login_dialog = None

    def _entrar_agente(self, aid):
        info = M.AGENTES.get(aid) or {}
        cmd = info.get("login") or []
        if not cmd:
            return
        if Vte is None:
            subprocess.Popen(["/usr/bin/agentes", "entrar", aid], stdin=subprocess.DEVNULL,
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
            return
        if self.login_dialog:
            self.login_dialog.close()
        nome = info.get("nome", aid)
        d = Adw.Dialog()
        d.set_title(_t("Entrar no %1", nome))
        d.set_content_width(760)
        d.set_content_height(600)
        d.connect("closed", self._login_fechou)

        tv = Adw.ToolbarView()
        header = Adw.HeaderBar()
        header.set_title_widget(Adw.WindowTitle(title=_t("Entrar no %1", nome),
                                                subtitle=_t("Login oficial do agente, sem sair do chat")))
        tv.add_top_bar(header)

        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        for m in ("top", "bottom", "start", "end"):
            getattr(caixa, f"set_margin_{m}")(16)

        topo = Gtk.Box(spacing=14)
        logo = marcas.imagem(marcas.icone_agente(aid, ""), 40)
        if logo:
            logo.set_valign(Gtk.Align.START)
            topo.append(logo)
        passos = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=4)
        for i, p in enumerate(DICAS.get(aid) or [_t("Siga as instruções abaixo.")], 1):
            lbl = Gtk.Label(label=f"{i}. {_t(p)}", xalign=0, wrap=True)
            lbl.set_wrap_mode(Pango.WrapMode.WORD_CHAR)
            passos.append(lbl)
        passos.set_hexpand(True)
        topo.append(passos)
        caixa.append(topo)

        term = Vte.Terminal()
        term.set_vexpand(True)
        term.set_hexpand(True)
        term.set_scrollback_lines(2000)
        term.set_font(Pango.FontDescription.from_string("JetBrainsMono Nerd Font 10.5"))
        term.set_mouse_autohide(True)
        term.connect("child-exited", lambda _t_, st: self._login_saiu(aid, st))
        moldura = Gtk.Frame()
        moldura.add_css_class("login-terminal")
        moldura.set_child(term)
        caixa.append(moldura)

        rodape = Gtk.Box(spacing=10)
        self.login_spinner = Adw.Spinner()
        rodape.append(self.login_spinner)
        self.login_status = Gtk.Label(label=_t("Aguardando o login…"), xalign=0, hexpand=True, wrap=True)
        rodape.append(self.login_status)
        self.login_btn_repetir = Gtk.Button(label=_t("Tentar de novo"))
        self.login_btn_repetir.set_visible(False)
        self.login_btn_repetir.connect("clicked", lambda _b: self._login_iniciar(aid))
        rodape.append(self.login_btn_repetir)
        self.login_btn_fim = Gtk.Button(label=_t("Concluir"))
        self.login_btn_fim.add_css_class("suggested-action")
        self.login_btn_fim.set_visible(False)
        self.login_btn_fim.connect("clicked", lambda _b: d.close())
        rodape.append(self.login_btn_fim)
        caixa.append(rodape)

        tv.set_content(caixa)
        d.set_child(tv)
        self.login_dialog = d
        self.login_term = term
        self.login_aid = aid
        d.present(self)
        self._login_iniciar(aid)

    def _login_iniciar(self, aid):
        cmd = list(M.AGENTES[aid]["login"])
        self.login_term.reset(True, True)
        self.login_status.set_label(_t("Aguardando o login…"))
        self.login_spinner.set_visible(True)
        self.login_btn_repetir.set_visible(False)
        self.login_btn_fim.set_visible(False)
        (M.ESTADO / f"login-{aid}").unlink(missing_ok=True)
        # o PATH do app pode não ter os atalhos do mise: procura o comando no PATH do ambiente novo
        self.login_term.spawn_async(Vte.PtyFlags.DEFAULT, str(HOME), cmd, _ambiente(),
                                    GLib.SpawnFlags.SEARCH_PATH_FROM_ENVP, None, None, -1, None,
                                    self._login_iniciou, aid)
        self.login_term.grab_focus()

    def _login_iniciou(self, _term, _pid, erro, aid=None):
        if erro is not None and self.login_dialog and self.login_aid == aid:
            self.login_spinner.set_visible(False)
            self.login_status.set_label(_t("Não deu para abrir o login: %1", erro.message))
            self.login_btn_repetir.set_visible(True)

    def _login_saiu(self, aid, _status):
        if not self.login_dialog or self.login_aid != aid:
            return
        self.login_status.set_label(_t("Conferindo a conta…"))

        def worker():
            try:
                ok = M.conectado(aid)
            except Exception:  # noqa: BLE001
                ok = None
            GLib.idle_add(self._login_conferido, aid, ok)

        threading.Thread(target=worker, daemon=True).start()

    def _login_conferido(self, aid, ok):
        if not self.login_dialog or self.login_aid != aid:
            return False
        nome = M.AGENTES[aid]["nome"]
        self.login_spinner.set_visible(False)
        if ok is False:
            self.login_status.set_label(_t("O login não foi concluído. Tente de novo."))
            self.login_btn_repetir.set_visible(True)
            self.login_btn_fim.set_visible(False)
        else:
            self.login_status.set_label(_t("Pronto: %1 conectado.", nome) if ok
                                        else _t("Login encerrado. Se entrou, %1 já pode ser usado.", nome))
            self.login_btn_fim.set_visible(True)
            self.login_btn_repetir.set_visible(not ok)
            self.login_btn_fim.grab_focus()
            if ok:
                M.ativar_agente(aid)
        self._carregar_agentes()
        self._verificar_alertas_ambiente()
        if getattr(self, "central_dialog", None):
            self._carregar_estado_central(forcar=True)
        return False

    def _login_fechou(self, *_a):
        term = getattr(self, "login_term", None)
        if term is not None:
            # login abandonado: encerra o processo do terminal
            pty = term.get_pty()
            if pty:
                try:
                    os.killpg(os.tcgetpgrp(pty.get_fd()), 15)
                except OSError:
                    pass
        self.login_dialog = None
        self.login_term = None
        self.login_aid = None


CSS = """
.login-terminal { border-radius: 12px; padding: 8px; background-color: #1e1e1e; }
"""
