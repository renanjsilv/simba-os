"""Janela do Simba Remoto (GTK4 + libadwaita). O servidor (asyncio) roda numa thread."""
import asyncio
import logging
import os
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

import gi
gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gdk, Gio, GLib, Gtk  # noqa: E402

from .config import (carregar_config, definir_senha, novo_codigo,  # noqa: E402
                     obter_recentes, remover_recente, salvar_config)
from .sinal import formatar_codigo  # noqa: E402
from .versao import VERSAO  # noqa: E402

log = logging.getLogger("simba-remoto")

SLOGAN = "Acesse seus computadores de qualquer lugar"

# Mesmas cores do app do celular
CSS = b"""
:root {
  --window-bg-color: #16171A; --window-fg-color: #E8E8E6;
  --view-bg-color: #16171A; --headerbar-bg-color: #16171A; --headerbar-shade-color: transparent;
  --card-bg-color: #222428; --dialog-bg-color: #222428; --popover-bg-color: #222428;
  --accent-bg-color: #E8E8E6; --accent-fg-color: #000000; --accent-color: #E8E8E6;
}
headerbar { box-shadow: none; }
.titulo-app { font-size: 22px; font-weight: 700; }
.apagado { color: alpha(white, 0.6); }
.apagado-2 { color: alpha(white, 0.38); }
.cartao { background: #222428; border-radius: 14px; padding: 18px; }
.secao { font-weight: 600; color: alpha(white, 0.6); }
.secao-viva { font-weight: 600; }
.entrada-codigo { font-size: 28px; letter-spacing: 3px; font-feature-settings: "tnum";
                  background: rgba(0,0,0,0.26); border-radius: 12px; min-height: 60px; }
.codigo { font-size: 34px; font-weight: 800; letter-spacing: 3px; font-feature-settings: "tnum"; }
.botao-grande { padding: 12px; font-size: 15px; border-radius: 12px; }
.ponto { min-width: 8px; min-height: 8px; border-radius: 99px; background: #2EC27E; }
.ponto.espera { background: #E0A060; }
.verde { color: #2EC27E; }
.icone-recurso { color: #B8BCC4; }
/* o botao fechar vai ate o canto da janela: jogar o mouse na ponta da tela e clicar basta */
headerbar > windowhandle > box { padding-top: 0; padding-right: 0; padding-bottom: 0; }
windowcontrols.end > button.close:last-child { margin: 0; padding: 0 7px 0 5px; border-radius: 0; }
.abas-topo windowcontrols.end > button.close:last-child { padding-right: 9px; }
.abas-topo { padding: 0 0 0 6px; min-height: 46px; background: #0F1012; }
.estado { background: rgba(0,0,0,0.26); border-radius: 12px; padding: 10px 14px; }
"""


def _rotulo(texto, *classes, **kw):
    kw.setdefault("xalign", 0)
    return Gtk.Label(label=texto, css_classes=list(classes), wrap=True, **kw)


def _cartao(spacing=10):
    return Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=spacing, css_classes=["cartao"])


class Janela(Adw.ApplicationWindow):
    def __init__(self, app, codigo_inicial=None):
        super().__init__(application=app, title="Simba Remoto", default_width=1240, default_height=700)
        self.app = app
        self.loop = None
        self.servidor = None
        self._formatando_codigo = False

        Adw.StyleManager.get_default().set_color_scheme(Adw.ColorScheme.FORCE_DARK)
        prov = Gtk.CssProvider()
        prov.load_from_data(CSS)
        Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), prov,
                                                  Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)

        menu = Gio.Menu()
        menu.append("Nome deste computador", "app.nome")
        menu.append("Gerar novo endereço", "app.novo-codigo")
        menu.append("Esquecer aparelhos confiáveis", "app.esquecer-aparelhos")
        menu.append("Sobre o Simba Remoto", "app.sobre")
        bt_menu = Gtk.MenuButton(icon_name="open-menu-symbolic", menu_model=menu, tooltip_text="Menu",
                                 valign=Gtk.Align.CENTER, css_classes=["flat"])

        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0,
                        margin_top=14, margin_bottom=20, margin_start=28, margin_end=28)

        # --- cabeçalho (igual ao celular)
        cab = Gtk.Box(spacing=14)
        try:
            from pathlib import Path
            logo = Gtk.Picture.new_for_filename(str(Path(__file__).with_name("simba.png")))
            logo.set_size_request(46, 46)
            logo.set_can_shrink(True)
            logo.set_content_fit(Gtk.ContentFit.CONTAIN)
            logo.set_valign(Gtk.Align.CENTER)
            cab.append(logo)
        except Exception:
            cab.append(Gtk.Image(icon_name="com.simba.Remoto", pixel_size=52))
        tit = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, valign=Gtk.Align.CENTER)
        tit.append(_rotulo("Simba Remoto", "titulo-app"))
        tit.append(_rotulo(SLOGAN, "apagado"))
        cab.append(tit)
        self.aviso_versao = Adw.Banner(button_label="Reiniciar")
        self.aviso_versao.connect("button-clicked", lambda *_: self.app.reiniciar_atualizado())
        caixa.append(self.aviso_versao)
        caixa.append(cab)

        # duas colunas (janela 16:9): acessar à esquerda, este computador à direita
        colunas = Gtk.Box(spacing=24, homogeneous=True, margin_top=18)
        esq = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        dir_ = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        colunas.append(esq)
        colunas.append(dir_)
        caixa.append(colunas)

        # --- acessar outro computador
        c = _cartao(4)
        c.set_vexpand(False)
        c.append(_rotulo("Endereço do computador", "heading"))
        c.append(_rotulo("Os 9 dígitos que aparecem no Simba Remoto do outro computador.", "apagado", "caption"))
        self.entrada_conectar = Gtk.Entry(placeholder_text="000 000 000", xalign=0.5, margin_top=12,
                                          input_purpose=Gtk.InputPurpose.DIGITS, css_classes=["entrada-codigo"])
        self.entrada_conectar.connect("changed", self._ao_mudar_entrada_conectar)
        self.entrada_conectar.connect("activate", lambda *_: self._conectar())
        c.append(self.entrada_conectar)
        bt = Gtk.Button(css_classes=["suggested-action", "botao-grande"], margin_top=12)
        bt.set_child(Adw.ButtonContent(icon_name="computer-symbolic", label="Conectar"))
        bt.connect("clicked", lambda *_: self._conectar())
        c.append(bt)
        esq.append(c)

        # --- nesta rede / recentes
        self.caixa_vizinhos = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, visible=False, margin_top=20)
        tv = Gtk.Box(spacing=8, margin_start=4, margin_bottom=8)
        tv.append(Gtk.Box(css_classes=["ponto"], valign=Gtk.Align.CENTER))
        tv.append(_rotulo("Nesta rede", "secao-viva"))
        self.caixa_vizinhos.append(tv)
        self.lista_vizinhos = Gtk.ListBox(css_classes=["boxed-list"], selection_mode=Gtk.SelectionMode.NONE)
        self.caixa_vizinhos.append(self.lista_vizinhos)
        esq.append(self.caixa_vizinhos)
        self.vizinhos = []

        self.caixa_recentes = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, visible=False, margin_top=20)
        self.caixa_recentes.append(_rotulo("Recentes", "secao", margin_start=4, margin_bottom=8))
        self.lista_recentes = Gtk.ListBox(css_classes=["boxed-list"], selection_mode=Gtk.SelectionMode.NONE)
        self.caixa_recentes.append(self.lista_recentes)
        esq.append(self.caixa_recentes)

        # --- este computador
        c = _cartao(4)
        c.set_vexpand(False)
        c.append(_rotulo("Este computador", "heading"))
        c.append(_rotulo("Passe este endereço para quem vai acessar.", "apagado", "caption"))
        linha = Gtk.Box(spacing=6, halign=Gtk.Align.CENTER, margin_top=10, margin_bottom=10)
        self.rotulo_codigo = Gtk.Label(css_classes=["codigo"], selectable=True)
        linha.append(self.rotulo_codigo)
        copiar = Gtk.Button(icon_name="edit-copy-symbolic", valign=Gtk.Align.CENTER, tooltip_text="Copiar",
                            css_classes=["flat", "circular"])
        copiar.connect("clicked", self._copiar)
        linha.append(copiar)
        c.append(linha)
        est = Gtk.Box(spacing=12, css_classes=["estado"])
        self.ponto_estado = Gtk.Box(css_classes=["ponto", "espera"], valign=Gtk.Align.CENTER)
        est.append(self.ponto_estado)
        tx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, hexpand=True, valign=Gtk.Align.CENTER)
        self.lbl_estado = _rotulo("Preparando…", "heading")
        self.lbl_sub_estado = _rotulo("Só um instante", "apagado", "caption")
        tx.append(self.lbl_estado)
        tx.append(self.lbl_sub_estado)
        est.append(tx)
        self.botao_desconectar = Gtk.Button(label="Desconectar", valign=Gtk.Align.CENTER,
                                            css_classes=["destructive-action"], visible=False)
        self.botao_desconectar.connect("clicked", lambda *_: self.servidor and self._no_loop(self.servidor.desconectar))
        est.append(self.botao_desconectar)
        c.append(est)
        dir_.append(c)

        # --- acesso sem supervisão
        lista = Gtk.ListBox(css_classes=["boxed-list"], selection_mode=Gtk.SelectionMode.NONE, margin_top=20)
        self.linha_auto = Adw.SwitchRow(title="Acesso sem supervisão",
                                        subtitle="Entre neste computador com uma senha, sem precisar que alguém aceite.")
        self.linha_auto.add_prefix(Gtk.Image(icon_name="dialog-password-symbolic"))
        self.linha_auto.connect("notify::active", self._alternar_autonomo)
        lista.append(self.linha_auto)
        self.linha_senha = Adw.ActionRow(title="Senha", activatable=True)
        self.linha_senha.add_suffix(Gtk.Image(icon_name="go-next-symbolic"))
        self.linha_senha.connect("activated", lambda *_: self._dialogo_senha())
        lista.append(self.linha_senha)
        dir_.append(lista)

        # --- como funciona (mesmos textos do celular)
        c = _cartao(12)
        c.set_margin_top(20)
        for icone, t, sub in (
                ("weather-storm-symbolic", "Conexão Instantânea",
                 "Acesse e controle outros computadores com alta velocidade e baixa latência."),
                ("video-display-symbolic", "Multiplataforma",
                 "Conecte com computadores Linux e Windows, e também pelo celular."),
                ("channel-secure-symbolic", "Criptografia de ponta a ponta",
                 "Sua transmissão de tela e comandos de mouse e teclado são totalmente protegidos.")):
            ln = Gtk.Box(spacing=12, hexpand=True)
            ln.append(Gtk.Image(icon_name=icone, pixel_size=20, valign=Gtk.Align.START, css_classes=["icone-recurso"]))
            col = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, hexpand=True)
            col.append(_rotulo(t, "heading"))
            col.append(_rotulo(sub, "apagado", "caption"))
            ln.append(col)
            c.append(ln)
        dir_.append(c)

        clamp = Adw.Clamp(maximum_size=1240, child=caixa)
        rolagem = Gtk.ScrolledWindow(vexpand=True, hscrollbar_policy=Gtk.PolicyType.NEVER, child=clamp)
        self.toasts = Adw.ToastOverlay(child=rolagem)

        # tudo numa janela só: a aba Início e uma aba por conexão
        self.abas = Adw.TabView(shortcuts=Adw.TabViewShortcuts.NONE)     # Ctrl+Tab etc. vão para o outro PC
        self.aba_inicio = self.abas.append_pinned(self.toasts)
        self.aba_inicio.set_title("Início")
        self.aba_inicio.set_tooltip("Início")
        self.aba_inicio.set_icon(Gio.ThemedIcon.new("go-home-symbolic"))
        self.abas.connect("close-page", self._ao_fechar_aba)
        self.abas.connect("notify::selected-page", self._ao_trocar_aba)
        self._aba_antes = None
        nova = Gtk.Button(icon_name="tab-new-symbolic", tooltip_text="Conectar a outro computador",
                          css_classes=["flat"])
        nova.connect("clicked", lambda *_: self.ir_para_inicio())
        nova.set_valign(Gtk.Align.CENTER)
        # caixa própria em vez de HeaderBar, que centraliza o título e empurrava as abas para o meio
        topo = Gtk.Box(spacing=4, css_classes=["abas-topo"])
        for w in (Gtk.WindowControls(side=Gtk.PackType.START),
                  Adw.TabBar(view=self.abas, autohide=False, expand_tabs=False, hexpand=True, css_classes=["inline"]),
                  nova, bt_menu, Gtk.WindowControls(side=Gtk.PackType.END)):
            topo.append(w)
        self.barra = Gtk.WindowHandle(child=topo)
        vista = Gtk.Box(orientation=Gtk.Orientation.VERTICAL)
        vista.append(self.barra)
        self.abas.set_vexpand(True)
        vista.append(self.abas)
        self.set_content(vista)
        self.connect("notify::fullscreened", self._ao_mudar_tela_cheia)

        self.cfg = carregar_config()
        self.rotulo_codigo.set_label(formatar_codigo(self.cfg["codigo"]))
        self._mudando = False
        self._atualizar_autonomo()
        self._atualizar_recentes()
        self.connect("close-request", self._fechar)
        self._iniciar_servidor()

        if codigo_inicial:
            GLib.idle_add(self._conectar, codigo_inicial)

    # ------------------------------------------------------------- cliente
    def _ao_mudar_entrada_conectar(self, entry):
        if self._formatando_codigo:
            return
        t = "".join(c for c in entry.get_text() if c.isdigit())[:9]
        if len(t) == 9:
            fmt = formatar_codigo(t)
        elif len(t) > 6:
            fmt = f"{t[:3]} {t[3:6]} {t[6:]}"
        elif len(t) > 3:
            fmt = f"{t[:3]} {t[3:]}"
        else:
            fmt = t
        if fmt != entry.get_text():
            self._formatando_codigo = True
            entry.set_text(fmt)
            entry.set_position(len(fmt))
            self._formatando_codigo = False
        if len(t) == 9:
            self._preaquecer(t)       # prepara o caminho enquanto a pessoa vai até o botão

    def _servidor_pronto(self):
        return bool(self.loop and self.servidor and getattr(self.servidor, "canal", None))

    def _preaquecer(self, codigo):
        if self._servidor_pronto():
            self.loop.call_soon_threadsafe(self.servidor.preaquecer, codigo)

    def _conectar(self, codigo=None):
        if codigo is None:
            codigo = self.entrada_conectar.get_text()
        digitos = "".join(c for c in codigo if c.isdigit())
        if len(digitos) != 9:
            self.toasts.add_toast(Adw.Toast(title="O endereço deve ter 9 dígitos.", timeout=3))
            return
        if digitos == self.cfg.get("codigo"):
            self.toasts.add_toast(Adw.Toast(title="Este é o endereço do próprio PC local.", timeout=3))
            return
        self.entrada_conectar.set_text("")
        aberto = next((v for v in self.conexoes() if v.codigo == digitos), None)
        if aberto:                         # já tem aba para este computador
            self.abas.set_selected_page(self.abas.get_page(aberto))
            if aberto.estado == "parado":
                aberto.tentar_de_novo()
            return
        from .visualizador import Visualizador
        pronto = self._servidor_pronto()
        vis = Visualizador(self.app, self, digitos, self.cfg.get("nome"),
                           servidor=self.servidor if pronto else None, loop=self.loop if pronto else None)
        pagina = self.abas.append(vis)
        self.aba_mudou(vis)
        self.abas.set_selected_page(pagina)
        GLib.timeout_add(1500, self._atualizar_recentes)

    # ------------------------------------------------------------- abas
    def conexoes(self):
        paginas = [self.abas.get_nth_page(i).get_child() for i in range(self.abas.get_n_pages())]
        return [c for c in paginas if c is not self.toasts]

    def ir_para_inicio(self):
        self.abas.set_selected_page(self.aba_inicio)
        self.entrada_conectar.grab_focus()

    def aba_ativa(self, vis):
        p = self.abas.get_selected_page()
        return p is not None and p.get_child() is vis

    def aba_mudou(self, vis):
        """Nome e estado da conexão na aba."""
        if vis not in self.conexoes():
            return
        p = self.abas.get_page(vis)
        p.set_title(vis.nome)
        p.set_loading(vis.estado == "conectando")
        p.set_icon(Gio.ThemedIcon.new("network-offline-symbolic" if vis.estado == "parado" else "computer-symbolic"))
        if self.aba_ativa(vis):
            self.set_title(f"{vis.nome} — Simba Remoto")

    def fechar_aba(self, vis):
        """Desconectar/Cancelar/Fechar dentro da conexão: volta para o Início."""
        if vis in self.conexoes():
            self.ir_para_inicio()
            self.abas.close_page(self.abas.get_page(vis))

    def _ao_fechar_aba(self, abas, pagina):
        if pagina is self.aba_inicio:
            abas.close_page_finish(pagina, False)
            return True
        vis = pagina.get_child()
        vis.encerrar()
        abas.close_page_finish(pagina, True)
        self._atualizar_recentes()
        return True

    def _fechar_conexoes(self, esperar=False):
        for v in self.conexoes():
            v.encerrar(esperar)
            self.abas.close_page(self.abas.get_page(v))

    def _ao_trocar_aba(self, *_):
        p = self.abas.get_selected_page()
        filho = p.get_child() if p else None
        vis = filho if filho is not None and filho is not self.toasts else None
        if self._aba_antes is not None and self._aba_antes is not vis:
            self._aba_antes.mostrada(False)
        self._aba_antes = vis
        self.set_title(f"{vis.nome} — Simba Remoto" if vis else "Simba Remoto")
        if vis:
            vis.tela_cheia_mudou(self.is_fullscreen())
            vis.mostrada(True)
        elif self.is_fullscreen():
            self.unfullscreen()

    def tela_cheia(self, sim):
        self.fullscreen() if sim else self.unfullscreen()

    def _ao_mudar_tela_cheia(self, *_):
        sim = self.is_fullscreen() and self._aba_antes is not None
        self.barra.set_visible(not sim)
        if self._aba_antes is not None:
            self._aba_antes.tela_cheia_mudou(sim)

    def _linha_pc(self, lista, titulo, subtitulo, icone, codigo, remover=False, senha=False):
        row = Adw.ActionRow(title=GLib.markup_escape_text(titulo), subtitle=subtitulo or "", activatable=True)
        ic = Gtk.Image(icon_name=icone)
        if icone == "network-wired-symbolic":
            ic.add_css_class("verde")
        row.add_prefix(ic)
        if senha:
            row.add_suffix(Gtk.Image(icon_name="dialog-password-symbolic", tooltip_text="Senha salva",
                                     css_classes=["apagado"]))
        if remover:
            b = Gtk.Button(icon_name="user-trash-symbolic", valign=Gtk.Align.CENTER, tooltip_text="Remover dos recentes",
                           css_classes=["flat", "circular"])
            b.connect("clicked", lambda *_: self._remover_recente(codigo))
            row.add_suffix(b)
        row.add_suffix(Gtk.Image(icon_name="go-next-symbolic"))
        row.connect("activated", lambda *_: self._conectar(codigo))
        lista.append(row)

    def _atualizar_vizinhos(self, lista):
        self.vizinhos = lista
        self.lista_vizinhos.remove_all()
        for v in lista[:8]:
            self._linha_pc(self.lista_vizinhos, v["nome"],
                           f"{formatar_codigo(v['codigo'])} · {'Windows' if v.get('so') == 'windows' else 'Linux'}",
                           "network-wired-symbolic", v["codigo"])
        self.caixa_vizinhos.set_visible(bool(lista))
        self._atualizar_recentes()

    def _atualizar_recentes(self):
        from .config import obter_senha_remota
        na_rede = {v["codigo"] for v in getattr(self, "vizinhos", [])}
        recentes = [r for r in obter_recentes() if r.get("codigo") not in na_rede]
        self.lista_recentes.remove_all()
        for r in recentes:
            cod = r.get("codigo", "")
            nome = r.get("nome") or cod
            tem_nome = nome != cod
            self._linha_pc(self.lista_recentes, nome if tem_nome else formatar_codigo(cod),
                           formatar_codigo(cod) if tem_nome else None, "computer-symbolic", cod, remover=True,
                           senha=bool(obter_senha_remota(cod)))
        self.caixa_recentes.set_visible(bool(recentes))
        return False

    def _remover_recente(self, codigo):
        remover_recente(codigo)
        self._atualizar_recentes()

    # ------------------------------------------------------------- servidor
    def _iniciar_servidor(self):
        """Não bloqueia: aiortc/av/numpy são importados na thread, a janela já aparece pronta."""
        def rodar():
            from .host import Servidor
            loop = asyncio.new_event_loop()
            asyncio.set_event_loop(loop)
            self.servidor = Servidor(aprovar=self._aprovar, evento=self._evento)
            self.loop = loop
            try:
                loop.run_until_complete(self.servidor.iniciar())
            except Exception as e:
                log.exception("servidor")
                self._evento("erro", {"texto": f"Falha ao iniciar: {e}"})
            loop.run_forever()
        threading.Thread(target=rodar, daemon=True, name="servidor").start()

    def _no_loop(self, f, *a):
        if self.loop:
            self.loop.call_soon_threadsafe(f, *a)

    def _parar_servidor(self):
        self._fechar_conexoes(esperar=True)        # usam o mesmo loop
        if self.loop and self.servidor:
            fut = asyncio.run_coroutine_threadsafe(self.servidor.parar(), self.loop)
            try:
                fut.result(5)
            except Exception:
                pass
            self.loop.call_soon_threadsafe(self.loop.stop)
        self.loop = self.servidor = None

    def _fechar(self, *_):
        """O X só esconde: o servidor continua e o ícone fica na bandeja (Sair encerra de vez)."""
        app = self.get_application()
        if app is None or not getattr(app, "bandeja", None):
            self._parar_servidor()
            return False
        self._fechar_conexoes()
        self.set_visible(False)
        if not getattr(app, "avisou_bandeja", False):
            app.avisou_bandeja = True
            _notificar("O Simba Remoto continua ligado",
                       "Este PC segue pronto para acesso. Abra ou saia pelo ícone na bandeja.")
        return True

    # chamado na thread do asyncio
    async def _aprovar(self, info):
        fut = self.loop.create_future()
        loop = self.loop

        def responder(r):
            loop.call_soon_threadsafe(lambda: fut.done() or fut.set_result(r))
        GLib.idle_add(self._dialogo_pedido, info, responder)
        try:
            return await asyncio.wait_for(fut, 62)
        except asyncio.TimeoutError:
            GLib.idle_add(self._fechar_dialogo, info.get("sid"))
            return False
        except asyncio.CancelledError:
            GLib.idle_add(self._fechar_dialogo, info.get("sid"))
            raise

    def _evento(self, tipo, dados):
        GLib.idle_add(self._tratar_evento, tipo, dados)

    # ------------------------------------------------------------- interface
    def _dialogo_pedido(self, info, responder):
        from .telas_gtk import DialogoPedido
        if not hasattr(self, "_dialogos"):
            self._dialogos = {}
        d = DialogoPedido(self.get_application(), info, responder)
        self._dialogos[info.get("sid")] = d
        d.connect("destroy", lambda *_: self._dialogos.pop(info.get("sid"), None))
        d.present()
        return False

    def _fechar_dialogo(self, sid=None):
        for k, d in list(getattr(self, "_dialogos", {}).items()):
            if sid is None or k == sid:
                d.cancelar()
        return False

    def _painel(self, lista):
        if not hasattr(self, "_painel_sessoes"):
            if not lista:
                return
            from .telas_gtk import PainelSessoes
            self._painel_sessoes = PainelSessoes(
                self.get_application(), lambda sid: self.servidor and self._no_loop(self.servidor.desconectar, sid),
                lambda x: self._abrir_conversa(x.get("chave"), x.get("nome"), x.get("foto"), x.get("so")))
        self._painel_sessoes.atualizar(lista)          # mostra, recolhe e reabre sozinho

    # ---- conversa (mensagens e arquivos com quem está conectado)
    def _abrir_conversa(self, chave, nome, foto, so, mostrar=True):
        if not chave:
            return None
        if not hasattr(self, "_conversas"):
            self._conversas = {}
        j = self._conversas.get(chave)
        if j is None:
            from .telas_gtk import ConversaJanela
            s = lambda f: (lambda *a: self.servidor and self._no_loop(f, *a))  # noqa: E731
            j = ConversaJanela(self.get_application(), chave, nome or "?", foto, so, {
                "texto": s(self.servidor.enviar_texto), "arquivo": s(self.servidor.oferecer_arquivo),
                "responder": s(self.servidor.responder_arquivo), "cancelar": s(self.servidor.cancelar_arquivo)})
            self._conversas[chave] = j
        elif foto:
            j.atualizar_perfil(nome, foto)
        if mostrar:
            j.present()
        return j

    def _conversa(self, d):
        msg = d.get("msg") or {}
        j = getattr(self, "_conversas", {}).get(d.get("chave"))
        nova = j is None or msg.get("id") not in j.bolhas
        de_fora = msg.get("de") == "outro" and nova
        j = self._abrir_conversa(d.get("chave"), d.get("nome"), d.get("foto"), d.get("so"), mostrar=de_fora)
        if j is None:
            return
        j.mensagem(msg)
        if de_fora and not j.is_active():
            nome = d.get("nome") or "Alguém"
            if msg.get("tipo") == "arquivo":
                titulo, texto = f"{nome} quer enviar um arquivo", f"{msg.get('nome')} — escolha onde salvar na conversa."
            else:
                titulo, texto = nome, msg.get("texto", "")[:200]
            _notificar(titulo, texto, ao_clicar=lambda: GLib.idle_add(j.present))

    def _conversas_conectadas(self, lista):
        ativas = {x.get("chave") for x in lista if x.get("chat")}
        for chave, j in getattr(self, "_conversas", {}).items():
            j.definir_conectado(chave in ativas)

    def esquecer_aparelhos(self):
        if self.servidor:
            self._no_loop(self.servidor.esquecer_aparelhos)
        else:
            cfg = carregar_config()
            cfg["aparelhos"] = {}
            salvar_config(cfg)
        self.toasts.add_toast(Adw.Toast(title="Aparelhos confiáveis esquecidos: todos vão precisar de aceite de novo",
                                        timeout=4))

    def _estado(self, titulo, sub, pronto=True, conectado=False):
        self.lbl_estado.set_label(titulo)
        self.lbl_sub_estado.set_label(sub)
        if pronto:
            self.ponto_estado.remove_css_class("espera")
        else:
            self.ponto_estado.add_css_class("espera")
        self.botao_desconectar.set_visible(conectado)

    def _tratar_evento(self, tipo, d):
        seguro = "Criptografia de ponta a ponta"
        if tipo == "vizinhos":
            self._atualizar_vizinhos(d.get("lista", []))
        elif tipo == "pronto":
            for r in obter_recentes()[:3]:
                self._preaquecer(r.get("codigo", ""))
            self._estado("Pronto para receber conexões", "Aguardando um pedido pelo endereço acima")
        elif tipo == "pedido":
            self._estado(f"Pedido de {d['nome']}", "Aguardando você aceitar ou recusar", False)
        elif tipo == "pedido_cancelado":
            self._fechar_dialogo(d.get("sid"))
            self._estado("Pronto para receber conexões", "O pedido foi cancelado")
        elif tipo == "sessoes":
            self._painel(d.get("lista", []))
            self._conversas_conectadas(d.get("lista", []))
        elif tipo == "conversa":
            self._conversa(d)
        elif tipo == "aparelho_confiavel":
            self._estado(f"{d['nome']} entrou (aparelho confiável)", seguro, True, True)
            _notificar("Simba Remoto", f"{d['nome']} entrou neste computador por um aparelho confiável.")
        elif tipo == "conectando":
            self._estado(f"Conectando com {d['nome']}…", "Iniciando transmissão segura…", False)
        elif tipo == "conectado":
            total = d.get("total", 1)
            titulo = f"{total} conexões ativas" if total > 1 else f"{d['nome']} está conectado"
            self._estado(titulo, seguro, True, True)
        elif tipo == "sessao_encerrada":
            restantes = d.get("restantes", 0)
            _notificar("Simba Remoto", f"{d.get('nome', 'Dispositivo')} desconectou.")
            if restantes > 0:
                self._estado(f"{restantes} conexões ativas", ", ".join(d.get("nomes", [])), True, True)
            else:
                self._estado("Pronto para receber conexões", "Conexão encerrada")
        elif tipo in ("desconectado", "recusado"):
            self._estado("Pronto para receber conexões",
                         "Conexão encerrada" if tipo == "desconectado" else "Pedido recusado")
        elif tipo == "autonomo":
            self._estado(f"{d['nome']} entrou com a senha", seguro, True, True)
            _notificar("Simba Remoto", f"{d['nome']} entrou neste computador com a senha de acesso.")
        elif tipo == "reconectado":
            self._estado(f"{d['nome']} reconectou", seguro, True, True)
        elif tipo == "senha_errada":
            self.toasts.add_toast(Adw.Toast(title=f"Senha errada vinda de {d['nome']}", timeout=5))
            _notificar("Simba Remoto", f"Tentativa com senha errada: {d['nome']}")
        elif tipo == "erro":
            self.toasts.add_toast(Adw.Toast(title=d.get("texto", "Algo deu errado"), timeout=6))
            _notificar("Simba Remoto", d.get("texto", "Algo deu errado"))
        return False

    def _copiar(self, *_):
        self.get_clipboard().set(self.cfg["codigo"])
        self.toasts.add_toast(Adw.Toast(title="Endereço copiado", timeout=2))

    # ------------------------------------------------------------- senha
    def _atualizar_autonomo(self):
        self._mudando = True
        tem = bool(self.cfg.get("senha_chave"))
        self.linha_auto.set_active(bool(self.cfg.get("autonomo")) and tem)
        self.linha_senha.set_subtitle("Definida — clique para trocar" if tem else "Clique para definir")
        self._mudando = False

    def _alternar_autonomo(self, row, _p):
        if self._mudando:
            return
        if row.get_active() and not self.cfg.get("senha_chave"):
            self._dialogo_senha()
            return
        if not row.get_active():
            self.cfg = definir_senha(None)
            if self.servidor:
                self.servidor.cfg = self.cfg
            self._atualizar_autonomo()
            self.toasts.add_toast(Adw.Toast(title="Acesso com senha desligado", timeout=3))
        else:
            self.cfg["autonomo"] = True
            salvar_config(self.cfg)
            if self.servidor:
                self.servidor.cfg = self.cfg

    def _dialogo_senha(self):
        d = Adw.AlertDialog(heading="Senha de acesso",
                            body="Com ela, você entra neste computador de qualquer lugar sem precisar que alguém aceite. "
                                 "Use pelo menos 8 caracteres.")
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8)
        lista = Gtk.ListBox(css_classes=["boxed-list"], selection_mode=Gtk.SelectionMode.NONE)
        e1 = Adw.PasswordEntryRow(title="Senha")
        e2 = Adw.PasswordEntryRow(title="Repita a senha")
        lista.append(e1)
        lista.append(e2)
        caixa.append(lista)
        aviso = Gtk.Label(css_classes=["error", "caption"], xalign=0)
        caixa.append(aviso)
        d.set_extra_child(caixa)
        d.add_response("cancelar", "Cancelar")
        d.add_response("salvar", "Salvar")
        d.set_response_appearance("salvar", Adw.ResponseAppearance.SUGGESTED)
        d.set_response_enabled("salvar", False)
        d.set_close_response("cancelar")

        def validar(*_):
            a, b = e1.get_text(), e2.get_text()
            ok = len(a) >= 8 and a == b
            aviso.set_label("" if ok or not b else ("mínimo 8 caracteres" if len(a) < 8 else "as senhas não batem"))
            d.set_response_enabled("salvar", ok)
        e1.connect("changed", validar)
        e2.connect("changed", validar)

        def resposta(_d, r):
            if r == "salvar":
                self.cfg = definir_senha(e1.get_text())
                if self.servidor:
                    self.servidor.cfg = self.cfg
                self.toasts.add_toast(Adw.Toast(title="Senha salva. Acesso sem supervisão ligado.", timeout=3))
            self._atualizar_autonomo()
        d.connect("response", resposta)
        d.present(self)

    def dialogo_nome(self):
        d = Adw.AlertDialog(heading="Nome deste computador",
                            body="É o nome que aparece para quem se conecta a você.")
        e = Gtk.Entry(text=self.cfg.get("nome", ""), activates_default=True)
        d.set_extra_child(e)
        d.add_response("cancelar", "Cancelar")
        d.add_response("salvar", "Salvar")
        d.set_response_appearance("salvar", Adw.ResponseAppearance.SUGGESTED)
        d.set_default_response("salvar")
        d.set_close_response("cancelar")

        def resposta(_d, r):
            nome = e.get_text().strip()
            if r == "salvar" and nome:
                self.cfg["nome"] = nome
                salvar_config(self.cfg)
                if self.servidor:
                    self.servidor.cfg = self.cfg
        d.connect("response", resposta)
        d.present(self)

    def trocar_codigo(self):
        self._parar_servidor()
        tinha_senha = bool(self.cfg.get("senha_chave"))
        self.cfg = carregar_config()
        self.cfg["codigo"] = novo_codigo()
        self.cfg = carregar_config()
        self.rotulo_codigo.set_label(formatar_codigo(self.cfg["codigo"]))
        self._atualizar_autonomo()
        if tinha_senha:
            self.toasts.add_toast(Adw.Toast(title="Endereço novo: defina a senha de novo", timeout=5))
        self._estado("Preparando…", "Novo endereço", False)
        self._iniciar_servidor()


def vigia_pid():
    """PID do simba-remoto-vigia (Rust) desta sessão, se estiver rodando: ele cuida da bandeja e
    de escutar pedidos com o app fechado, então o app pode sair quando fica ocioso."""
    try:
        pasta = Path(os.environ.get("XDG_RUNTIME_DIR") or "/tmp") / "simba-remoto"
        pid = int((pasta / "vigia.pid").read_text().strip())
        if "vigia" in Path(f"/proc/{pid}/cmdline").read_bytes().decode(errors="replace") or \
                "remoto-vigia" in Path(f"/proc/{pid}/comm").read_text():
            return pid
    except (OSError, ValueError):
        pass
    return None


class _BandejaDoVigia:
    """No lugar do Popen da bandeja: o ícone é do vigia."""
    returncode = None

    def poll(self):
        return None if vigia_pid() else 0

    def terminate(self):
        pass


def _notificar(titulo, texto, ao_clicar=None):
    """ao_clicar: chamado (numa thread) se a pessoa clicar na notificação ("Ver")."""
    from pathlib import Path
    png = Path(__file__).with_name("simba.png")
    icone = str(png) if png.is_file() else "com.simba.Remoto"
    cmd = ["notify-send", "-a", "Simba Remoto", "-i", icone, titulo, texto]
    if not ao_clicar:
        try:
            subprocess.Popen(cmd)
        except OSError:
            pass
        return

    def _esperar():
        try:
            r = subprocess.run(cmd + ["-A", "default=Ver", "-A", "ver=Ver conversa"],
                               capture_output=True, text=True, timeout=600)
        except (OSError, subprocess.TimeoutExpired):
            return
        if r.stdout.strip() in ("default", "ver"):
            ao_clicar()
    threading.Thread(target=_esperar, daemon=True).start()


class App(Adw.Application):
    def __init__(self, codigo_inicial=None, segundo_plano=False):
        super().__init__(application_id="com.simba.Remoto", flags=Gio.ApplicationFlags.HANDLES_COMMAND_LINE)
        self.janela = None
        self.codigo_inicial = codigo_inicial
        self.segundo_plano = segundo_plano
        self.bandeja = None
        self.reabrir = False
        for nome, f in (("mostrar", lambda *_: self.activate()), ("sair", lambda *_: self._sair())):
            a = Gio.SimpleAction.new(nome, None)
            a.connect("activate", f)
            self.add_action(a)

    def _iniciar_bandeja(self):
        """Ícone na bandeja (processo GTK 3 à parte). Sem AyatanaAppIndicator, o X fecha como antes."""
        from . import inicio
        inicio.padrao()
        if vigia_pid():
            self.bandeja = _BandejaDoVigia()
            GLib.timeout_add_seconds(30, self._sair_se_ocioso)
            return
        try:
            # simba-remoto-bandeja: versão nativa do simba-apps (~1 MB contra ~30 MB do GTK 3)
            import shutil
            nativa = shutil.which("simba-remoto-bandeja")
            self.bandeja = subprocess.Popen([nativa] if nativa else [sys.executable, "-m", "simba_remoto", "--bandeja"],
                                            stdin=subprocess.DEVNULL)
        except OSError:
            log.exception("bandeja")
            self.bandeja = None
            return
        GLib.timeout_add_seconds(3, self._conferir_bandeja)

    def _conferir_bandeja(self):
        if self.bandeja and self.bandeja.poll() is not None:
            log.warning("bandeja indisponível (código %s): o X volta a fechar o app", self.bandeja.returncode)
            self.bandeja = None
            if self.janela and not self.janela.get_visible():
                self.janela.present()
        return False

    def _sair(self, vigia_tambem=True):
        if vigia_tambem:             # "Sair" desliga o acesso remoto de vez (o vigia junto)
            pid = vigia_pid()
            if pid:
                try:
                    os.kill(pid, signal.SIGTERM)
                except OSError:
                    pass
        if self.janela:
            self.janela._parar_servidor()
        self.quit()

    def _sair_se_ocioso(self):
        """Com o vigia rodando, o app (≈200 MB) não precisa ficar aberto: sem janela visível, sem
        conexão e sem pedido esperando por SIMBA_REMOTO_OCIOSO minutos (padrão 2), ele sai e o
        vigia volta a escutar."""
        try:
            limite = float(os.environ.get("SIMBA_REMOTO_OCIOSO", "2")) * 60
        except ValueError:
            limite = 120
        srv = getattr(self.janela, "servidor", None) if self.janela else None
        ocupado = (any(w.get_visible() for w in self.get_windows())
                   or (srv is not None and srv.sessoes)
                   or getattr(self.janela, "_dialogos", None)
                   or not vigia_pid())
        agora = time.monotonic()
        if ocupado or limite <= 0:
            self._ocioso_desde = None
        elif getattr(self, "_ocioso_desde", None) is None:
            self._ocioso_desde = agora
        elif agora - self._ocioso_desde >= limite:
            log.info("ocioso: saindo (o simba-remoto-vigia continua escutando pedidos)")
            self._sair(vigia_tambem=False)
            return False
        return True

    def _versao_pronta(self, r):
        if self.janela:
            self.janela.aviso_versao.set_title(f"A versão {r['versao']} está pronta")
            self.janela.aviso_versao.set_margin_bottom(12)
            self.janela.aviso_versao.set_revealed(True)

    def reiniciar_atualizado(self):
        srv = self.janela.servidor
        if self.janela.conexoes() or (srv is not None and srv.sessoes):
            self.janela.aviso_versao.set_title("Encerre a conexão atual e clique em Reiniciar para atualizar")
            return
        self.reabrir = True
        self._sair(vigia_tambem=False)

    def do_shutdown(self):
        if self.bandeja and self.bandeja.poll() is None:
            self.bandeja.terminate()
        Adw.Application.do_shutdown(self)

    def do_command_line(self, cl):
        """Roda na instância já aberta também: `simba-remoto 123456789` conecta mesmo com o app na bandeja."""
        args = cl.get_arguments()[1:]
        alvo = next((d for d in ("".join(c for c in a if c.isdigit()) for a in args) if len(d) == 9), None)
        if self.janela is None:
            self.codigo_inicial = alvo
            self.segundo_plano = "--segundo-plano" in args
            self.activate()
        elif "--segundo-plano" not in args:
            self.activate()
            if alvo:
                self.janela._conectar(alvo)
        return 0

    def do_activate(self):
        if not self.janela:
            self.hold()          # janela escondida não encerra o app
            self._iniciar_bandeja()
            self.janela = Janela(self, self.codigo_inicial)
            from . import atualizar
            GLib.timeout_add_seconds(3, lambda: atualizar.abriu_bem())      # None: roda uma vez só
            atualizar.vigiar(lambda r: GLib.idle_add(self._versao_pronta, r))
            a = Gio.SimpleAction.new("novo-codigo", None)
            a.connect("activate", lambda *_: self.janela.trocar_codigo())
            self.add_action(a)
            n = Gio.SimpleAction.new("nome", None)
            n.connect("activate", lambda *_: self.janela.dialogo_nome())
            self.add_action(n)
            e = Gio.SimpleAction.new("esquecer-aparelhos", None)
            e.connect("activate", lambda *_: self.janela.esquecer_aparelhos())
            self.add_action(e)
            s = Gio.SimpleAction.new("sobre", None)
            s.connect("activate", self._sobre)
            self.add_action(s)
            if self.segundo_plano:
                return
        self.janela.present()

    def _sobre(self, *_):
        Adw.AboutDialog(application_name="Simba Remoto", application_icon="com.simba.Remoto", version=VERSAO,
                        comments=f"{SLOGAN}. Rápido, gratuito e com criptografia de ponta a ponta "
                                 "— no Linux, no Windows e no celular.",
                        developer_name="Simba OS").present(self.janela)


def main(codigo_alvo=None, segundo_plano=False):
    from .__main__ import configurar_log
    configurar_log()
    app = App(codigo_inicial=codigo_alvo, segundo_plano=segundo_plano)
    codigo = app.run(sys.argv)
    from . import atualizar
    atualizar.abriu_bem()               # também quando só entregou o pedido à janela já aberta
    if app.reabrir:
        os.environ.pop("PYTHONPATH", None)
        os.execvp("simba-remoto", ["simba-remoto"])
    sys.exit(codigo)
