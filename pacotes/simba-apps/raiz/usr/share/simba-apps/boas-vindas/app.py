#!/usr/bin/env python3
"""Boas-vindas ao Simba OS — tela da primeira inicialização.

  boas-vindas                 abre sempre (para rever pelo menu)
  boas-vindas --primeira-vez  só abre se ~/.local/state/simba/boas-vindas-vista não existe

O marcador é criado ao terminar, pular ou fechar a janela. A ISO nunca o leva
(.local/state/simba está em gerar-iso/excluir-home.txt), então cada instalação nova
mostra a tela uma vez.
"""
import json
import os
import pwd
import shutil
import subprocess
import sys
import threading
import time

import gi
import sys as _sys, os as _os  # noqa: E401
_sys.path.insert(0, _os.path.expanduser("/usr/share/simba-apps/idiomas"))
from simba_i18n import t as _t  # noqa: E402  (traduções: /usr/share/simba-apps/idiomas)

gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
gi.require_version("Pango", "1.0")
from gi.repository import Adw, Gdk, Gio, GLib, Gtk, Pango  # noqa: E402
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cenas as K  # noqa: E402
import simba_canto  # noqa: E402,F401  (o canto da janela fecha)

APP_ID = "com.simba.BoasVindas"
HOME = os.path.expanduser("~")
AQUI = os.path.dirname(os.path.abspath(__file__))
MARCADOR = os.path.join(HOME, ".local/state/simba/boas-vindas-vista")
ESTADO_TEMA = os.path.join(HOME, ".local/state/simba/current")
BIN = os.path.join(HOME, ".local/bin")
os.environ["PATH"] = BIN + ":" + os.environ.get("PATH", "")


# ───────────────────────────────────────────────────────────── utilidades
def marcar_visto():
    os.makedirs(os.path.dirname(MARCADOR), exist_ok=True)
    open(MARCADOR, "a").close()


def rodar(cmd):
    """Dispara um comando solto (não espera, não herda a sessão do app)."""
    try:
        subprocess.Popen(cmd, start_new_session=True, stdin=subprocess.DEVNULL,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        return True
    except OSError:
        return False


def em_segundo_plano(func, pronto):
    """func() numa thread; pronto(resultado) no thread da interface."""
    def alvo():
        try:
            r = func()
        except Exception:  # noqa: BLE001
            r = None
        GLib.idle_add(pronto, r)
    threading.Thread(target=alvo, daemon=True).start()


def primeiro_nome():
    try:
        nome = pwd.getpwuid(os.getuid()).pw_gecos.split(",")[0].strip()
    except KeyError:
        nome = ""
    nome = nome or os.environ.get("USER", "")
    return nome.split()[0].capitalize() if nome else ""


def ler_cores():
    cores = {}
    try:
        with open(os.path.join(ESTADO_TEMA, "theme/colors.toml")) as f:
            for linha in f:
                if "=" in linha:
                    k, v = linha.split("=", 1)
                    cores[k.strip()] = v.strip().strip("\"'")
    except OSError:
        pass
    return cores


def rgb(hexa):
    hexa = (hexa or "#000000").lstrip("#")
    return tuple(int(hexa[i:i + 2], 16) / 255 for i in (0, 2, 4))


def luminancia(hexa):
    def c(v):
        return v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4
    r, g, b = rgb(hexa)
    return 0.2126 * c(r) + 0.7152 * c(g) + 0.0722 * c(b)


def saturacao(hexa):
    r, g, b = rgb(hexa)
    mx, mn = max(r, g, b), min(r, g, b)
    return 0 if mx == 0 else (mx - mn) / mx


def achar_desktop(*nomes):
    """Primeiro .desktop cujo nome de arquivo contém um dos nomes (sem diferenciar maiúsculas)."""
    dirs = [os.path.join(HOME, ".local/share")] + os.environ.get(
        "XDG_DATA_DIRS", "/usr/local/share:/usr/share").split(":")
    dirs += [os.path.join(HOME, ".local/share/flatpak/exports/share"), "/var/lib/flatpak/exports/share"]
    for d in dirs:
        apps = os.path.join(d, "applications")
        try:
            arquivos = sorted(os.listdir(apps))
        except OSError:
            continue
        for n in nomes:
            for a in arquivos:
                if a.endswith(".desktop") and n in a.lower():
                    return a[:-len(".desktop")]
    return None


# ───────────────────────────────────────────────────────────── ilustrações
# SVGs próprios, desenhados com as cores do tema (fg = texto, bg = fundo, ac = realce).
def internet_ok_rapido():
    """Há rede (sem esperar o teste de conectividade do NetworkManager)."""
    try:
        with open("/proc/net/route") as f:
            return any(l.split()[1] == "00000000" for l in f.readlines()[1:] if len(l.split()) > 1)
    except OSError:
        return False


def nmcli(*args, timeout=20):
    return subprocess.run(["nmcli", *args], capture_output=True, text=True, timeout=timeout)


def internet_ok():
    try:
        return nmcli("-t", "networking", "connectivity", "check", timeout=10).stdout.strip() == "full"
    except (OSError, subprocess.SubprocessError):
        return False


def redes_wifi():
    """[(ssid, sinal, protegida, em_uso)] — uma por nome, a de sinal mais forte."""
    try:
        out = nmcli("-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "device", "wifi", "list", "--rescan", "auto").stdout
    except (OSError, subprocess.SubprocessError):
        return []
    vistas = {}
    for linha in out.splitlines():
        partes = linha.replace("\\:", "\0").split(":")
        if len(partes) < 4:
            continue
        uso, ssid, sinal, seg = [x.replace("\0", ":") for x in partes[:4]]
        if not ssid:
            continue
        sinal = int(sinal or 0)
        if ssid not in vistas or sinal > vistas[ssid][1]:
            vistas[ssid] = (ssid, sinal, bool(seg and seg != "--"), uso == "*")
    return sorted(vistas.values(), key=lambda r: (not r[3], -r[1]))


def formatar_bytes(b):
    if b is None or b <= 0:
        return "0 B"
    if b >= 1099511627776:
        return f"{b / 1099511627776:.1f}".replace(".", ",") + " TB"
    if b >= 1073741824:
        return f"{b / 1073741824:.1f}".replace(".", ",") + " GB"
    if b >= 1048576:
        return f"{b / 1048576:.1f}".replace(".", ",") + " MB"
    if b >= 1024:
        return f"{b / 1024:.1f}".replace(".", ",") + " KB"
    return f"{b} B"


def stats_diretorio(caminho, max_arqs=10000):
    if not os.path.isdir(caminho):
        return 0, 0
    total_tam = 0
    total_arq = 0
    try:
        for raiz, _dirs, arqs in os.walk(caminho):
            total_arq += len(arqs)
            for a in arqs:
                try:
                    total_tam += os.path.getsize(os.path.join(raiz, a))
                except OSError:
                    pass
            if total_arq >= max_arqs:
                break
    except Exception:
        pass
    return total_arq, total_tam


class ModalPacotes(Adw.Window):
    def __init__(self, parent, on_save_callback):
        super().__init__(transient_for=parent, modal=True, title=_t("Escolher programas para backup"))
        self.set_default_size(580, 540)
        self.on_save_callback = on_save_callback
        self.itens = []
        self.itens_widgets = []
        self.filtro_tipo = "todos"
        self.filtro_texto = ""

        view = Adw.ToolbarView()
        header = Adw.HeaderBar()
        header.set_title_widget(Gtk.Label(label=_t("Programas em backup"), css_classes=["heading"]))
        btn_cancelar = Gtk.Button(label=_t("Cancelar"))
        btn_cancelar.connect("clicked", lambda *_: self.close())
        header.pack_start(btn_cancelar)

        btn_salvar = Gtk.Button(label=_t("Salvar seleção"))
        btn_salvar.add_css_class("suggested-action")
        btn_salvar.connect("clicked", lambda *_: self.salvar())
        header.pack_end(btn_salvar)
        view.add_top_bar(header)

        vbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10,
                       margin_start=16, margin_end=16, margin_top=12, margin_bottom=14)

        self.search_entry = Gtk.SearchEntry(placeholder_text=_t("Pesquisar programas…"))
        self.search_entry.connect("search-changed", self.ao_mudar_busca)
        vbox.append(self.search_entry)

        chips_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self.btn_chips = {}
        primeiro_chip = None
        for f_id, f_nome in [("todos", _t("Todos")), ("pacman", _t("Nativo (Pacman)")), ("aur", "AUR"), ("flatpak", "Flatpak")]:
            b = Gtk.ToggleButton(label=f_nome)
            b.add_css_class("pill")
            if primeiro_chip is None:
                primeiro_chip = b
                b.set_active(True)
            else:
                b.set_group(primeiro_chip)
            b.connect("toggled", self.ao_mudar_filtro_chip, f_id)
            self.btn_chips[f_id] = b
            chips_box.append(b)
        vbox.append(chips_box)

        stats_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self.lbl_stats = Gtk.Label(label=_t("Carregando programas…"), halign=Gtk.Align.START)
        self.lbl_stats.add_css_class("dim-label")
        stats_box.append(self.lbl_stats)

        sp = Gtk.Box(hexpand=True)
        stats_box.append(sp)

        btn_todos = Gtk.Button(label=_t("Selecionar todos"))
        btn_todos.add_css_class("flat")
        btn_todos.connect("clicked", lambda *_: self.selecionar_tudo(True))
        stats_box.append(btn_todos)

        btn_nenhum = Gtk.Button(label=_t("Nenhum"))
        btn_nenhum.add_css_class("flat")
        btn_nenhum.connect("clicked", lambda *_: self.selecionar_tudo(False))
        stats_box.append(btn_nenhum)
        vbox.append(stats_box)

        scrolled = Gtk.ScrolledWindow(hexpand=True, vexpand=True)
        scrolled.set_has_frame(True)
        scrolled.add_css_class("card")
        self.listbox = Gtk.ListBox(selection_mode=Gtk.SelectionMode.NONE)
        self.listbox.set_filter_func(self.filtro_listbox)
        scrolled.set_child(self.listbox)
        vbox.append(scrolled)

        view.set_content(vbox)
        self.set_content(view)

        self.carregar_pacotes()

    def ao_mudar_busca(self, entry):
        self.filtro_texto = entry.get_text().strip().lower()
        self.listbox.invalidate_filter()

    def ao_mudar_filtro_chip(self, btn, f_id):
        if btn.get_active():
            self.filtro_tipo = f_id
            self.listbox.invalidate_filter()

    def filtro_listbox(self, row):
        item = getattr(row, "_item", None)
        if not item:
            return True
        if self.filtro_tipo != "todos":
            if item.get("tipo", "pacman") != self.filtro_tipo:
                return False
        if self.filtro_texto:
            txt = self.filtro_texto
            nome = (item.get("nome") or item.get("id") or "").lower()
            desc = (item.get("desc") or "").lower()
            if txt not in nome and txt not in desc:
                return False
        return True

    def selecionar_tudo(self, valor):
        for r in self.itens_widgets:
            if self.filtro_listbox(r):
                r._cb.set_active(valor)
        self.atualizar_contagem()

    def atualizar_contagem(self):
        total = len(self.itens_widgets)
        marcados = sum(1 for r in self.itens_widgets if r._cb.get_active())
        self.lbl_stats.set_label(f"{marcados} " + _t("de") + f" {total} " + _t("selecionados"))

    def carregar_pacotes(self):
        def ler():
            r = subprocess.run(["conta", "pacotes-listar"], capture_output=True, text=True, timeout=15)
            if r.returncode == 0 and r.stdout.strip():
                return json.loads(r.stdout)
            return None

        def pronto(dados):
            if not dados:
                self.lbl_stats.set_label(_t("Não foi possível carregar a lista de programas."))
                return
            self.itens = dados.get("itens", [])
            for item in self.itens:
                row = Gtk.ListBoxRow()
                card = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12,
                               margin_top=8, margin_bottom=8, margin_start=12, margin_end=12)
                cb = Gtk.CheckButton(active=item.get("selecionado", True))
                cb.set_valign(Gtk.Align.CENTER)
                cb.set_can_target(False)

                vbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True)
                lbl_nome = Gtk.Label(label=item.get("nome") or item.get("id"), halign=Gtk.Align.START)
                lbl_nome.add_css_class("cartao-titulo")
                lbl_desc = Gtk.Label(label=item.get("desc", ""), halign=Gtk.Align.START)
                lbl_desc.set_ellipsize(Pango.EllipsizeMode.END)
                lbl_desc.set_max_width_chars(42)
                lbl_desc.add_css_class("cartao-subtitulo")
                vbox.append(lbl_nome)
                vbox.append(lbl_desc)

                tipo = item.get("tipo", "pacman")
                badge = Gtk.Label(label="Nativo" if tipo == "pacman" else ("AUR" if tipo == "aur" else "Flatpak"))
                badge.add_css_class("badge-tag")
                badge.add_css_class(f"badge-{tipo}")
                badge.set_valign(Gtk.Align.CENTER)

                card.append(cb)
                card.append(vbox)
                card.append(badge)

                click = Gtk.GestureClick()
                def on_card_click(_g, _n, _x, _y, check=cb):
                    check.set_active(not check.get_active())
                click.connect("released", on_card_click)
                card.add_controller(click)

                cb.connect("toggled", lambda *_: self.atualizar_contagem())

                row.set_child(card)
                row._item = item
                row._cb = cb
                self.itens_widgets.append(row)
                self.listbox.append(row)

            self.atualizar_contagem()

        em_segundo_plano(ler, pronto)

    def salvar(self):
        selecionados = [r._item["id"] for r in self.itens_widgets if r._cb.get_active()]
        total = len(self.itens_widgets)
        if len(selecionados) == total:
            subprocess.run(["conta", "pacotes-modo", "todos"], capture_output=True, timeout=10)
        else:
            ids_str = ",".join(selecionados)
            subprocess.run(["conta", "pacotes-selecionar", "--modo", "escolher", "--ids", ids_str],
                           capture_output=True, timeout=10)
        if self.on_save_callback:
            self.on_save_callback(len(selecionados), total)
        self.close()


# ───────────────────────────────────────────────────────────── janela
class Janela(Adw.ApplicationWindow):
    def __init__(self, app):
        super().__init__(application=app, title=_t("Boas-vindas ao Simba OS"))
        self.set_default_size(1000, 640)
        self.set_resizable(False)
        self.desktop_office = {}
        self.qtd_pacotes = 217
        self.cota_total_bytes = 5497558138880
        self.cota_usado_bytes = 27940618868
        self.css = Gtk.CssProvider()
        Gtk.StyleContext.add_provider_for_display(
            Gdk.Display.get_default(), self.css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION + 1)

        self.toasts = Adw.ToastOverlay()
        vista = Adw.ToolbarView()
        topo = Adw.HeaderBar(show_title=False)
        topo.add_css_class("flat")
        self.pular = Gtk.Button(label=_t("Pular"))
        self.pular.add_css_class("flat")
        self.pular.set_tooltip_text(_t("Pular a apresentação (dá para rever pelo menu Iniciar)"))
        self.pular.connect("clicked", lambda *_: self.concluir())
        topo.pack_start(self.pular)
        vista.add_top_bar(topo)

        # Sem arrasto pelo mouse: o gesto de arrastar do carrossel disputava o clique com os
        # interruptores e cartões da página da conta (o clique "não pegava" ou demorava).
        # Toque na tela e as setas/botões continuam trocando de página.
        self.carrossel = Adw.Carousel(allow_scroll_wheel=False, allow_mouse_drag=False, spacing=0,
                                      hexpand=True, vexpand=True)
        self.carrossel.connect("page-changed", self.pagina_mudou)
        self.surgem = []       # por página: o que entra animado
        self.cenas = []
        self.aquecida, self.acordadas = False, set()
        self.PAG = {}
        for nome in ("inicio", "wifi", "conta", "explorador", "roda", "remoto", "draco", "agentes",
                     "loja", "escritorio", "atalhos", "pronto"):
            self.PAG[nome] = len(self.PAG)
            self.surgem.append([])
            self.cenas.append([])
            self.carrossel.append(getattr(self, "p_" + nome)())
        vista.set_content(self.carrossel)

        base = Gtk.CenterBox(margin_start=28, margin_end=28, margin_top=10, margin_bottom=22)
        self.voltar = Gtk.Button(label=_t("Voltar"))
        self.voltar.add_css_class("pill")
        self.voltar.connect("clicked", lambda *_: self.ir(-1))
        self.proximo = Gtk.Button(label=_t("Próximo"))
        self.proximo.add_css_class("pill")
        self.proximo.add_css_class("suggested-action")
        self.proximo.connect("clicked", lambda *_: self.ir(1))
        base.set_start_widget(self.voltar)
        base.set_center_widget(Adw.CarouselIndicatorDots(carousel=self.carrossel))
        base.set_end_widget(self.proximo)
        vista.add_bottom_bar(base)

        self.toasts.set_child(vista)
        self.set_content(self.toasts)

        teclas = Gtk.EventControllerKey(propagation_phase=Gtk.PropagationPhase.CAPTURE)
        teclas.connect("key-pressed", self.tecla)
        self.add_controller(teclas)
        self.connect("close-request", lambda *_: (marcar_visto(), False)[1])

        # Acompanha trocas de tema para recolorir tudo.
        self.monitor_tema = Gio.File.new_for_path(os.path.join(ESTADO_TEMA, "theme.name")).monitor_file(
            Gio.FileMonitorFlags.NONE, None)
        self.monitor_tema.connect("changed", lambda *_: GLib.timeout_add(250, self.aplicar_tema))
        self.connect("notify::is-active", self._janela_ativa)
        self.aplicar_tema()
        for s in self.surgem[0]:
            s.esconder()
        self.pagina_mudou(self.carrossel, 0)
        self.carrossel.connect("notify::position", self._posicao_mudou)
        self._mapa = self.connect("map", lambda *_: (self.disconnect(self._mapa), self._comecar()))
        inicio = int(os.environ.get("BOAS_VINDAS_PAGINA", "0") or 0)  # para testes/capturas
        if 0 < inicio < self.carrossel.get_n_pages():
            GLib.timeout_add(200, lambda: (self.carrossel.scroll_to(self.carrossel.get_nth_page(inicio), False), False)[1])
        captura = os.environ.get("BOAS_VINDAS_CAPTURA")  # testes: salva a janela em PNG e fecha
        if captura:
            GLib.timeout_add(1500, self._capturar, captura)

    def _capturar(self, caminho):
        w, h = self.get_width(), self.get_height()
        snap = Gtk.Snapshot()
        Gtk.WidgetPaintable.new(self).snapshot(snap, w, h)
        no = snap.to_node()
        if no is not None:
            self.get_renderer().render_texture(no, None).save_to_png(caminho)
        self.get_application().quit()
        return False

    # ── estrutura de página ───────────────────────────────────────────
    def entra(self, w, atraso):
        """Embrulha `w` para ele surgir quando a página atual do laço de montagem aparecer."""
        s = K.Surge(w, atraso, halign=w.get_halign(), valign=w.get_valign())
        self.surgem[-1].append(s)
        return s

    def pagina(self, titulo, texto, cena=None, extra=None, tamanho=(460, 250)):
        """Página centrada: cena em cima, título, texto e o que mais houver."""
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0, valign=Gtk.Align.CENTER,
                        halign=Gtk.Align.CENTER, hexpand=True, vexpand=True, margin_start=48, margin_end=48)
        caixa.add_css_class("pagina")
        if cena is not None:
            self.cenas[-1].append(cena)
            cena.set_size_request(*tamanho)
            cena.set_halign(Gtk.Align.CENTER)
            cena.set_margin_bottom(18)
            caixa.append(cena)
        t = Gtk.Label(label=titulo, wrap=True, justify=Gtk.Justification.CENTER)
        t.add_css_class("titulo")
        caixa.append(self.entra(t, 0.10))
        d = Gtk.Label(label=texto, wrap=True, justify=Gtk.Justification.CENTER, max_width_chars=62, margin_top=10)
        d.add_css_class("descricao")
        caixa.append(self.entra(d, 0.20))
        if extra is not None:
            extra.set_margin_top(22)
            extra.set_halign(Gtk.Align.CENTER)
            caixa.append(self.entra(extra, 0.32))
        return caixa

    def lado(self, titulo, texto, cena, extra=None, pontos=()):
        """Página de recurso: texto à esquerda, cena à direita."""
        caixa = Gtk.Box(spacing=28, valign=Gtk.Align.CENTER, halign=Gtk.Align.CENTER, hexpand=True, vexpand=True,
                        margin_start=44, margin_end=36)
        caixa.add_css_class("pagina")
        col = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, valign=Gtk.Align.CENTER, width_request=392)
        t = Gtk.Label(label=titulo, wrap=True, xalign=0, max_width_chars=22)
        t.add_css_class("titulo")
        col.append(self.entra(t, 0.10))
        d = Gtk.Label(label=texto, wrap=True, xalign=0, max_width_chars=44, margin_top=10)
        d.add_css_class("descricao")
        col.append(self.entra(d, 0.20))
        for i, (icone, frase) in enumerate(pontos):
            li = Gtk.Box(spacing=12, margin_top=18 if i == 0 else 10)
            im = Gtk.Image(icon_name=icone, pixel_size=16)
            im.add_css_class("ponto")
            li.append(im)
            li.append(Gtk.Label(label=frase, wrap=True, xalign=0, max_width_chars=40))
            col.append(self.entra(li, 0.30 + 0.09 * i))
        if extra is not None:
            extra.set_margin_top(24)
            extra.set_halign(Gtk.Align.START)
            col.append(self.entra(extra, 0.34 + 0.09 * len(pontos)))
        caixa.append(col)
        self.cenas[-1].append(cena)
        cena.set_size_request(484, 400)
        cena.set_valign(Gtk.Align.CENTER)
        caixa.append(cena)
        return caixa

    def botao(self, rotulo, acao, principal=False, icone=None):
        b = Gtk.Button()
        if icone:
            b.set_child(Adw.ButtonContent(label=rotulo, icon_name=icone))
        else:
            b.set_label(rotulo)
        b.add_css_class("pill")
        b.add_css_class("acao")
        b.set_halign(Gtk.Align.CENTER)
        if principal:
            b.add_css_class("suggested-action")
        b.connect("clicked", lambda *_: acao())
        return b

    # ── páginas ───────────────────────────────────────────────────────
    def p_inicio(self):
        nome = primeiro_nome()
        return self.pagina(_t("Olá%1! Bem-vindo ao Simba OS", ', ' + nome if nome else ''),
                           _t("Rápido, bonito e feito para o seu dia a dia. Em um minuto "
                              "mostramos o que dá para fazer por aqui."), K.Retrato(), tamanho=(460, 270))

    def p_wifi(self):
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10, width_request=440)
        self.wifi_estado = Gtk.Label(label=_t("Procurando redes…"))
        self.wifi_estado.add_css_class("estado")
        self.wifi_lista = Gtk.ListBox(selection_mode=Gtk.SelectionMode.NONE)
        self.wifi_lista.add_css_class("boxed-list")
        self.wifi_lista.connect("row-activated", lambda _l, linha: self.wifi_escolher(linha.ssid, linha.protegida))
        rolagem = Gtk.ScrolledWindow(hscrollbar_policy=Gtk.PolicyType.NEVER, min_content_height=150,
                                     max_content_height=170, propagate_natural_height=True)
        rolagem.set_child(self.wifi_lista)
        self.wifi_rolagem = rolagem
        atualizar = Gtk.Button(label=_t("Procurar de novo"), halign=Gtk.Align.CENTER)
        atualizar.add_css_class("flat")
        atualizar.connect("clicked", lambda *_: self.wifi_atualizar())
        caixa.append(self.wifi_estado)
        caixa.append(rolagem)
        caixa.append(atualizar)
        GLib.timeout_add(400, lambda: (self.wifi_atualizar(), False)[1])
        return self.pagina(_t("Conecte-se à internet"),
                           _t("Escolha a sua rede Wi-Fi. Com internet, o próximo passo já traz a sua conta Google."),
                           K.Wifi(), caixa, tamanho=(240, 130))

    def wifi_atualizar(self, manter_aviso=False):
        # manter_aviso: depois de uma falha a lista se atualiza, mas a mensagem de erro fica
        # (antes era trocada por "Escolha a sua rede:" em 1,5 s e a pessoa nunca via o motivo)
        if not manter_aviso:
            self.wifi_estado.set_label(_t("Procurando redes…"))

        def ler():
            return internet_ok(), redes_wifi()

        def pronto(r):
            if not r:
                return
            ok, redes = r
            while (linha := self.wifi_lista.get_row_at_index(0)) is not None:
                self.wifi_lista.remove(linha)
            for ssid, sinal, protegida, uso in redes[:12]:
                linha = Adw.ActionRow(title=GLib.markup_escape_text(ssid), activatable=not uso)
                linha.ssid, linha.protegida = ssid, protegida
                barras = "network-wireless-signal-" + ("excellent" if sinal > 75 else "good" if sinal > 50 else "ok" if sinal > 25 else "weak") + "-symbolic"
                linha.add_prefix(Gtk.Image(icon_name=barras))
                if uso:
                    linha.set_subtitle(_t("Conectado"))
                    linha.add_suffix(Gtk.Image(icon_name="object-select-symbolic"))
                elif protegida:
                    linha.add_suffix(Gtk.Image(icon_name="system-lock-screen-symbolic"))
                self.wifi_lista.append(linha)
            self.wifi_rolagem.set_visible(bool(redes))
            if ok:
                self.wifi_estado.set_label(_t("✓  Você está conectado à internet. Pode seguir."))
            elif manter_aviso:
                pass
            elif not redes:
                self.wifi_estado.set_label(_t("Nenhuma rede Wi-Fi encontrada. Use um cabo de rede ou procure de novo."))
            else:
                self.wifi_estado.set_label(_t("Escolha a sua rede:"))
        em_segundo_plano(ler, pronto)

    def wifi_escolher(self, ssid, protegida):
        if not protegida:
            self.wifi_conectar(ssid, "")
            return
        d = Adw.AlertDialog(heading=_t("Senha do Wi-Fi"), body=ssid)
        campo = Gtk.PasswordEntry(show_peek_icon=True, activates_default=True)
        d.set_extra_child(campo)
        d.add_response("cancelar", _t("Cancelar"))
        d.add_response("conectar", _t("Conectar"))
        d.set_response_appearance("conectar", Adw.ResponseAppearance.SUGGESTED)
        d.set_default_response("conectar")
        d.set_close_response("cancelar")
        d.connect("response", lambda _d, r: r == "conectar" and self.wifi_conectar(ssid, campo.get_text()))
        d.present(self)
        # uma vez só: grab_focus devolve True e o GLib repetia sem parar, selecionando o texto
        # inteiro a cada volta — cada tecla substituía a anterior (só ficava 1 caractere)
        GLib.idle_add(lambda: (campo.grab_focus(), False)[1])

    def wifi_conectar(self, ssid, senha):
        self.wifi_estado.set_label(_t("Conectando a %1…", ssid))

        def ligar():
            args = ["device", "wifi", "connect", ssid] + (["password", senha] if senha else [])
            try:
                r = nmcli(*args, timeout=45)
            except subprocess.TimeoutExpired:
                subprocess.run(["nmcli", "connection", "down", "id", ssid], capture_output=True, timeout=15)
                return ("tempo", "")
            if r.returncode != 0:
                return ("erro", (r.stderr or "") + (r.stdout or ""))
            # conectado: sem IPv4 não há internet (roteador que aceita a senha mas não entrega endereço)
            for _ in range(8):
                ip = subprocess.run(["ip", "-4", "-o", "addr", "show", "scope", "global"], capture_output=True, text=True)
                if "inet " in ip.stdout:
                    return ("ok", "")
                time.sleep(1.5)
            return ("sem-ip", "")

        def pronto(r):
            tipo, erro = r if r else ("erro", "")
            e = erro.lower()
            if tipo == "ok":
                self.toast(_t("Conectado a %1", ssid))
            elif tipo == "sem-ip":
                self.wifi_estado.set_label(_t("Conectado a %1, mas o roteador não entregou um endereço: sem internet. "
                                              "Tente de novo; se repetir, reinicie o roteador.", ssid))
            elif tipo == "tempo":
                self.wifi_estado.set_label(_t("%1 não respondeu em 45 segundos. A senha pode estar certa, mas o roteador "
                                              "não liberou a conexão. Tente de novo ou reinicie o roteador.", ssid))
            elif "secrets" in e or "psk" in e or "password" in e or "senha" in e or "authentication" in e:
                self.wifi_estado.set_label(_t("Senha incorreta. Confira (maiúsculas contam) e tente de novo."))
            elif "no network with ssid" in e or "nenhuma rede" in e or "not found" in e:
                self.wifi_estado.set_label(_t("%1 está fora de alcance. Chegue mais perto do roteador.", ssid))
            elif "ip configuration" in e or "configuração ip" in e or "dhcp" in e:
                self.wifi_estado.set_label(_t("A senha está certa, mas o roteador não entregou um endereço (DHCP). "
                                              "Tente de novo; se repetir, reinicie o roteador."))
            else:
                self.wifi_estado.set_label(_t("Não deu para conectar a %1. Tente de novo.", ssid))
            GLib.timeout_add(1500, lambda: (self.wifi_atualizar(manter_aviso=tipo != "ok"), False)[1])
        em_segundo_plano(ligar, pronto)
        return True

    def p_conta(self):
        self.p_conta_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0,
                                   valign=Gtk.Align.CENTER, halign=Gtk.Align.CENTER,
                                   hexpand=True, vexpand=True)

        # ── 1. Caixa quando desconectado (login) ──
        self.conta_desconectada_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0,
                                              valign=Gtk.Align.CENTER, halign=Gtk.Align.CENTER)
        self.conta_desconectada_box.add_css_class("pagina")
        ilustracao = K.Conta(halign=Gtk.Align.CENTER, margin_bottom=20)
        ilustracao.set_size_request(520, 215)
        self.cenas[-1].append(ilustracao)
        self.conta_desconectada_box.append(ilustracao)

        t_desc = Gtk.Label(label=_t("Sua conta, em todo lugar"), wrap=True, justify=Gtk.Justification.CENTER)
        t_desc.add_css_class("titulo")
        self.conta_desconectada_box.append(t_desc)

        d_desc = Gtk.Label(label=_t("Entre com sua conta Google e o Simba OS guarda no seu Drive as configurações, "
                                     "o papel de parede e os documentos. O navegador já abre conectado com ela. "
                                     "Formatou ou trocou de computador? "
                                     "É só entrar de novo e tudo volta."),
                           wrap=True, justify=Gtk.Justification.CENTER, max_width_chars=58, margin_top=10)
        d_desc.add_css_class("descricao")
        self.conta_desconectada_box.append(d_desc)

        caixa_btn = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12, halign=Gtk.Align.CENTER, margin_top=26)
        self.conta_botao = self.botao(_t("Entrar com Google"), self.entrar_google, True, "avatar-default-symbolic")
        self.conta_estado = Gtk.Label(visible=False)
        self.conta_estado.add_css_class("estado")
        caixa_btn.append(self.conta_botao)
        caixa_btn.append(self.conta_estado)

        d_nota = Gtk.Label(label=_t("O Simba OS só acessa a pasta “Simba Conta” que ele mesmo cria no seu Drive."),
                           wrap=True, justify=Gtk.Justification.CENTER, margin_top=8)
        d_nota.add_css_class("estado")
        caixa_btn.append(d_nota)
        self.conta_desconectada_box.append(caixa_btn)

        # ── 2. Caixa quando conectado (seleção sincronizacao-v2) ──
        self.conta_conectada_box = self._montar_escolha_conectado()

        self.p_conta_box.append(self.conta_desconectada_box)
        self.p_conta_box.append(self.conta_conectada_box)

        # Inicialmente oculta a conectada até verificar status
        self.conta_conectada_box.set_visible(False)

        return self.p_conta_box

    def _montar_escolha_conectado(self):
        box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=0, width_request=640, halign=Gtk.Align.CENTER)

        # Cabeçalho: Conectado como renan@gmail.com · Trocar conta
        header_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8, margin_bottom=6)
        dot = Gtk.Label(label="●")
        dot.add_css_class("status-dot-ok")
        self.lbl_conectado_email = Gtk.Label(label=_t("Conectado como"), halign=Gtk.Align.START)
        self.lbl_conectado_email.add_css_class("estado")
        header_box.append(dot)
        header_box.append(self.lbl_conectado_email)

        sp = Gtk.Box(hexpand=True)
        header_box.append(sp)

        btn_trocar = Gtk.Button(label=_t("Trocar conta"))
        btn_trocar.add_css_class("link-botao")
        btn_trocar.add_css_class("flat")
        btn_trocar.connect("clicked", lambda *_: self.confirmar_sair_conta())
        header_box.append(btn_trocar)
        box.append(header_box)

        # Título e subtítulo
        tit = Gtk.Label(label=_t("O que vai para o Drive?"), halign=Gtk.Align.START)
        tit.add_css_class("titulo-selecao")
        box.append(tit)

        sub = Gtk.Label(label=_t("Dá para mudar depois em Configurações › Contas."), halign=Gtk.Align.START, margin_bottom=14)
        sub.add_css_class("descricao-selecao")
        box.append(sub)

        # Grade 2 colunas x 3 linhas
        self.grade_pastas = Gtk.Grid(column_spacing=12, row_spacing=8, hexpand=True)
        self.escolha_pastas = {}

        # PASTAS: (xdg, rotulo, padrao, col, linha)
        pastas_def = [
            ("DOCUMENTS", "Documentos", True, 0, 0),
            ("MUSIC", "Músicas", False, 1, 0),
            ("PICTURES", "Imagens", True, 0, 1),
            ("VIDEOS", "Vídeos", False, 1, 1),
            ("DESKTOP", "Área de trabalho", True, 0, 2),
            ("DOWNLOAD", "Downloads", False, 1, 2),
        ]
        casa = os.path.expanduser("~")

        for xdg, rotulo, padrao, col, lin in pastas_def:
            try:
                d = subprocess.run(["xdg-user-dir", xdg], capture_output=True, text=True, timeout=3).stdout.strip()
            except (OSError, subprocess.SubprocessError):
                d = ""
            if not d or not os.path.isdir(d):
                d = os.path.join(casa, rotulo)
            rel = os.path.relpath(d, casa)

            card = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12)
            card.add_css_class("cartao-pasta")

            cb = Gtk.CheckButton(active=padrao)
            cb.set_valign(Gtk.Align.CENTER)
            cb.set_can_target(False)

            vbox = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True)
            lbl_nome = Gtk.Label(label=_t(rotulo), halign=Gtk.Align.START)
            lbl_nome.add_css_class("cartao-titulo")
            lbl_det = Gtk.Label(label=_t("Calculando…"), halign=Gtk.Align.START)
            lbl_det.add_css_class("cartao-subtitulo")
            vbox.append(lbl_nome)
            vbox.append(lbl_det)

            card.append(cb)
            card.append(vbox)

            click = Gtk.GestureClick()
            def on_card_click(_g, _n, _x, _y, check=cb):
                check.set_active(not check.get_active())
            click.connect("released", on_card_click)
            card.add_controller(click)

            def on_toggle(check, c=card):
                self._escolha_mudou()
                if check.get_active():
                    c.add_css_class("ativo")
                else:
                    c.remove_css_class("ativo")
                self.atualizar_cota_estimada()

            cb.connect("toggled", on_toggle)
            if padrao:
                card.add_css_class("ativo")

            self.escolha_pastas[rel] = {
                "cb": cb,
                "card": card,
                "lbl_detalhe": lbl_det,
                "bytes": 0,
                "arqs": 0,
                "caminho": d,
            }

            self.grade_pastas.attach(card, col, lin, 1, 1)

        box.append(self.grade_pastas)

        # Cartão 1: Papel de parede sincronizado entre máquinas
        self.card_fundo = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12, margin_top=8)
        self.card_fundo.add_css_class("cartao-pasta")
        self.card_fundo.add_css_class("ativo")

        vbox_fundo = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True)
        lbl_fundo_tit = Gtk.Label(label=_t("Papel de parede sincronizado entre máquinas"), halign=Gtk.Align.START)
        lbl_fundo_tit.add_css_class("cartao-titulo")
        vbox_fundo.append(lbl_fundo_tit)

        lbl_fundo_sub = Gtk.Label(label=_t("Ao trocar o papel de parede aqui, muda na hora nos seus outros computadores."), halign=Gtk.Align.START)
        lbl_fundo_sub.add_css_class("cartao-subtitulo")
        vbox_fundo.append(lbl_fundo_sub)

        self.card_fundo.append(vbox_fundo)

        self.escolha_fundo = Gtk.Switch(active=True, valign=Gtk.Align.CENTER)
        self.escolha_fundo.connect("notify::active", lambda *_: self.ao_alternar_fundo())
        self.card_fundo.append(self.escolha_fundo)
        self._cartao_alterna(self.card_fundo, self.escolha_fundo)
        box.append(self.card_fundo)

        # Cartão 2: Programas e aplicativos
        self.card_pacotes = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=12, margin_top=8)
        self.card_pacotes.add_css_class("cartao-pasta")
        self.card_pacotes.add_css_class("ativo")

        vbox_pacotes = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=2, hexpand=True)
        lbl_pacotes_tit = Gtk.Label(label=_t("Programas instalados"), halign=Gtk.Align.START)
        lbl_pacotes_tit.add_css_class("cartao-titulo")
        vbox_pacotes.append(lbl_pacotes_tit)

        box_pacotes_sub = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=2, halign=Gtk.Align.START)
        self.lbl_pacotes_desc = Gtk.Label(label=_t(f"{self.qtd_pacotes} programas instalados para backup · "), halign=Gtk.Align.START)
        self.lbl_pacotes_desc.add_css_class("cartao-subtitulo")
        box_pacotes_sub.append(self.lbl_pacotes_desc)

        self.btn_escolher_pacotes = Gtk.Button(label=_t("Escolher…"))
        self.btn_escolher_pacotes.add_css_class("link-botao")
        self.btn_escolher_pacotes.add_css_class("flat")
        self.btn_escolher_pacotes.connect("clicked", lambda *_: self.abrir_modal_pacotes())
        box_pacotes_sub.append(self.btn_escolher_pacotes)

        vbox_pacotes.append(box_pacotes_sub)
        self.card_pacotes.append(vbox_pacotes)

        self.escolha_pacotes = Gtk.Switch(active=True, valign=Gtk.Align.CENTER)
        self.escolha_pacotes.connect("notify::active", lambda *_: self.ao_alternar_pacotes())
        self.card_pacotes.append(self.escolha_pacotes)
        self._cartao_alterna(self.card_pacotes, self.escolha_pacotes, self.btn_escolher_pacotes)
        box.append(self.card_pacotes)

        # Barra de cota
        cota_box = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=6, margin_top=14)
        labels_box = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=8)
        self.lbl_vai_usar = Gtk.Label(label=_t("Vai usar 0 MB no Drive"), halign=Gtk.Align.START)
        self.lbl_vai_usar.add_css_class("cota-uso-texto")
        labels_box.append(self.lbl_vai_usar)

        sp_cota = Gtk.Box(hexpand=True)
        labels_box.append(sp_cota)

        self.lbl_cota_total = Gtk.Label(label=_t("de 5,0 TB"), halign=Gtk.Align.END)
        self.lbl_cota_total.add_css_class("cota-total-texto")
        labels_box.append(self.lbl_cota_total)
        cota_box.append(labels_box)

        self.barra_cota = Gtk.ProgressBar(hexpand=True)
        self.barra_cota.add_css_class("barra-cota")
        self.barra_cota.set_fraction(0.015)
        cota_box.append(self.barra_cota)
        box.append(cota_box)

        return box

    def _cartao_alterna(self, cartao, chave, *proprios):
        """Clique no cartão (fora do interruptor e dos botões dele) alterna o interruptor."""
        clique = Gtk.GestureClick()

        def soltou(_g, _n, x, y):
            alvo = cartao.pick(x, y, Gtk.PickFlags.DEFAULT)
            while alvo is not None and alvo is not cartao:
                if alvo is chave or alvo in proprios:
                    return        # o próprio interruptor/botão já tratou o clique
                alvo = alvo.get_parent()
            chave.set_active(not chave.get_active())
        clique.connect("released", soltou)
        cartao.add_controller(clique)
        cartao.set_cursor(Gdk.Cursor.new_from_name("pointer"))

    def _escolha_mudou(self, *_a):
        if not getattr(self, "_preenchendo", False):
            self._escolha_alterada = True

    def _montar_escolha(self):
        return Gtk.Box(visible=False)

    def _mostrar_escolha(self, mostrar):
        if getattr(self, "conta_conectada_box", None) is not None:
            self.conta_conectada_box.set_visible(mostrar)
        if getattr(self, "conta_desconectada_box", None) is not None:
            self.conta_desconectada_box.set_visible(not mostrar)

    def ao_alternar_fundo(self):
        self._escolha_mudou()
        ativo = self.escolha_fundo.get_active()
        if ativo:
            self.card_fundo.add_css_class("ativo")
        else:
            self.card_fundo.remove_css_class("ativo")
        self.atualizar_cota_estimada()

    def ao_alternar_pacotes(self):
        self._escolha_mudou()
        ativo = self.escolha_pacotes.get_active()
        if ativo:
            self.card_pacotes.add_css_class("ativo")
            self.btn_escolher_pacotes.set_sensitive(True)
        else:
            self.card_pacotes.remove_css_class("ativo")
            self.btn_escolher_pacotes.set_sensitive(False)
        self.atualizar_cota_estimada()

    def abrir_modal_pacotes(self):
        modal = ModalPacotes(self, self.ao_salvar_pacotes)
        modal.present()

    def ao_salvar_pacotes(self, selecionados, total):
        self.qtd_pacotes = selecionados
        self.lbl_pacotes_desc.set_label(_t(f"{selecionados} programas instalados para backup · "))
        self.atualizar_cota_estimada()
        self.toast(_t(f"{selecionados} programas selecionados para backup"))

    def confirmar_sair_conta(self):
        dialog = Adw.AlertDialog(
            heading=_t("Sair da conta Google?"),
            body=_t("A sincronização será desativada neste computador. "
                    "Os arquivos já sincronizados continuarão salvos no Google Drive.")
        )
        dialog.add_response("cancelar", _t("Cancelar"))
        dialog.add_response("sair", _t("Sair da conta"))
        dialog.set_response_appearance("sair", Adw.ResponseAppearance.DESTRUCTIVE)

        def resposta(dlg, resp):
            escolha = dlg.choose_finish(resp)
            if escolha == "sair":
                subprocess.run(["conta", "sair"], capture_output=True, timeout=30)
                self.conectado = False
                self.atualizar_conta()
                self.toast(_t("Você saiu da conta."))

        dialog.choose(self, None, resposta)

    def atualizar_cota_estimada(self):
        total_bytes = 0
        for info in self.escolha_pastas.values():
            if info["cb"].get_active():
                total_bytes += info.get("bytes", 0)
        if hasattr(self, "escolha_fundo") and self.escolha_fundo.get_active():
            total_bytes += 10 * 1024 * 1024
        if hasattr(self, "escolha_pacotes") and self.escolha_pacotes.get_active():
            total_bytes += 70 * 1024 * 1024

        tam_str = formatar_bytes(total_bytes)
        if hasattr(self, "lbl_vai_usar"):
            self.lbl_vai_usar.set_label(_t(f"Vai usar {tam_str} no Drive"))

        cota_total = getattr(self, "cota_total_bytes", 5497558138880)
        cota_usado = getattr(self, "cota_usado_bytes", 27940618868)
        cota_total_str = formatar_bytes(cota_total)
        if hasattr(self, "lbl_cota_total"):
            self.lbl_cota_total.set_label(_t(f"de {cota_total_str}"))

        frac = max(0.015, min(1.0, (cota_usado + total_bytes) / cota_total))
        if hasattr(self, "barra_cota"):
            self.barra_cota.set_fraction(frac)

    def atualizar_pastas_info(self, pastas_remotas=None):
        def calcular():
            res = {}
            for rel, info in self.escolha_pastas.items():
                cam = info["caminho"]
                arqs, tam = stats_diretorio(cam)
                res[rel] = (arqs, tam)
            return res

        def pronto(res):
            if not res:
                return
            for rel, (arqs, tam) in res.items():
                if rel in self.escolha_pastas:
                    info = self.escolha_pastas[rel]
                    info["arqs"] = arqs
                    info["bytes"] = tam
                    if arqs == 0:
                        txt = _t("0 arquivos · Vazio")
                    elif arqs == 1:
                        txt = f"{formatar_bytes(tam)} · 1 " + _t("arquivo")
                    else:
                        txt = f"{formatar_bytes(tam)} · {arqs} " + _t("arquivos")
                    info["lbl_detalhe"].set_label(txt)
            self.atualizar_cota_estimada()

        em_segundo_plano(calcular, pronto)

    def confirmar_escolha(self):
        pastas = [rel for rel, info in self.escolha_pastas.items() if info["cb"].get_active()]
        fundo = "liga" if self.escolha_fundo.get_active() else "desliga"
        # As configurações dos apps (aparência, navegador, terminal, Draco) vão junto, como diz a
        # página; antes o "escolher --pastas" desligava todas. Documentos/Imagens entram pelas
        # pastas marcadas (categoria "pastas"), não pelas categorias fixas.
        cats = ["config", "brave", "terminal", "draco"]
        if self.escolha_pacotes.get_active():
            cats.append("pacotes")
        self._salvando_escolha = True
        self.proximo.set_sensitive(False)
        self.proximo.set_label(_t("Salvando…"))

        def escolher():
            # conta escolher já liga o backup automático, o papel de parede entre máquinas
            # e dispara a 1ª sincronização (em segundo plano)
            return subprocess.run(["conta", "escolher", "--categorias", ",".join(cats),
                                   "--pastas", ",".join(pastas), "--fundo", fundo],
                                  capture_output=True, timeout=90).returncode

        def pronto(rc):
            self._salvando_escolha = False
            self.proximo.set_sensitive(True)
            self.pagina_mudou(self.carrossel, round(self.carrossel.get_position()))
            if rc != 0:
                self.toast(_t("Não foi possível salvar a escolha. Tente de novo."))
                return
            self._escolha_salva = True
            self._escolha_alterada = False
            self.toast(_t("Sincronizando — acompanhe pela nuvem na barra de tarefas") if pastas or cats
                       else _t("Configuração salva"))
            self.ir(1)

        em_segundo_plano(escolher, pronto)

    def p_explorador(self):
        return self.lado(_t("Um só lugar para todos os arquivos"),
                         _t("O Explorador de Arquivos é novo: feito do zero, abre na hora e junta o computador, "
                            "o celular e as nuvens."),
                         K.Explorador(),
                         self.botao(_t("Abrir o Explorador"), lambda: self.abrir(["explorador"]), True, "folder-symbolic"),
                         ((("view-dual-symbolic"), _t("Abas e pesquisa sempre à vista")),
                          ("phone-symbolic", _t("Fotos e arquivos do celular, sem cabo")),
                          ("weather-overcast-symbolic", _t("Google Drive, OneDrive, Dropbox e outras nuvens")),
                          ("network-server-symbolic", _t("Servidores SFTP e FTP"))))

    def p_roda(self):
        return self.lado(_t("Converta qualquer arquivo num gesto"),
                         _t("Segure Shift e clique com o botão direito num arquivo, no Explorador ou na área de "
                            "trabalho: abre a Roda de Arquivos."),
                         K.Roda(), None,
                         (("emblem-synchronizing-symbolic", _t("Foto em PDF, vídeo em MP3, Word em PDF…")),
                          ("applications-utilities-symbolic", _t("Comprimir, girar, reduzir e tirar metadados de fotos")),
                          ("security-high-symbolic", _t("Tudo é feito no seu computador"))))

    def p_draco(self):
        return self.lado(_t("Conheça o Draco, seu assistente de voz"),
                         _t("Segure F10, peça o que quiser e solte."), K.Draco(),
                         self.botao(_t("Configurar o Draco"), lambda: self.abrir(["draco", "config"]), True,
                                    "audio-input-microphone-symbolic"),
                         (("view-app-grid-symbolic", _t("Abre apps e pesquisa na web")),
                          ("audio-headphones-symbolic", _t("Controla a música")),
                          ("mail-send-symbolic", _t("Manda mensagens")),
                          ("alarm-symbolic", _t("Cria lembretes"))))

    def p_agentes(self):
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        # OpenCode já vem instalado: aqui a pessoa confere se há versão nova (1ª inicialização)
        self.oc_status = Gtk.Label(label=_t("Conferindo o OpenCode…"), wrap=True, xalign=0, max_width_chars=44)
        self.oc_status.add_css_class("dim-label")
        caixa.append(self.oc_status)
        botoes = Gtk.Box(spacing=10, halign=Gtk.Align.START)
        self.oc_atualizar = self.botao(_t("Atualizar o OpenCode"), self.opencode_atualizar, False,
                                       "software-update-available-symbolic")
        self.oc_atualizar.set_visible(False)
        botoes.append(self.oc_atualizar)
        botoes.append(self.botao(_t("Abrir os Agentes"), lambda: self.abrir(["simba-agentes"]), True,
                                 "user-available-symbolic"))
        caixa.append(botoes)
        return self.lado(_t("Agentes de IA: peça, eles fazem"),
                         _t("Claude, Codex, OpenCode e outros trabalham por você: criam programas e documentos, "
                            "pesquisam e resolvem problemas do computador."),
                         K.Agentes(), caixa,
                         (("object-select-symbolic", _t("Você acompanha cada passo e vê o resultado")),
                          ("starred-symbolic", _t("O OpenCode já vem pronto, grátis e sem conta"))))

    def opencode_conferir(self):
        if getattr(self, "oc_conferindo", False):
            return
        self.oc_conferindo = True

        def ler():
            # 1º uso: o Claude Code já vai sendo instalado (só falta entrar na conta depois)
            subprocess.Popen(["/usr/bin/agentes", "padrao"], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL, start_new_session=True)
            r = subprocess.run(["/usr/bin/agentes", "versao", "opencode"], capture_output=True, text=True, timeout=60)
            return json.loads(r.stdout) if r.returncode == 0 and r.stdout.strip() else None

        def pronto(info):
            self.oc_conferindo = False
            if not info:                       # consulta falhou (sem internet etc.): não afirma nada
                self.oc_status.set_label("")
                self.oc_atualizar.set_visible(False)
                return False
            if not info.get("instalado"):
                self.oc_status.set_label(_t("O OpenCode não está instalado: abra os Agentes para instalar."))
                self.oc_atualizar.set_visible(False)
            elif info.get("pendente"):
                self.oc_status.set_label(_t("OpenCode %1 instalado · versão nova disponível: %2",
                                            info.get("versao_atual", ""), info.get("versao_nova", "")))
                self.oc_atualizar.set_visible(True)
            else:
                v = info.get("versao_atual", "")
                self.oc_status.set_label(_t("OpenCode %1 instalado e em dia", v) if v else _t("OpenCode instalado"))
                self.oc_atualizar.set_visible(False)
            return False
        em_segundo_plano(ler, pronto)

    def opencode_atualizar(self):
        self.oc_atualizar.set_sensitive(False)
        self.oc_status.set_label(_t("Atualizando o OpenCode… pode seguir, avisamos quando terminar."))

        def atualizar():
            return subprocess.run(["/usr/bin/agentes", "atualizar", "opencode"], capture_output=True,
                                  timeout=900).returncode

        def pronto(rc):
            self.oc_atualizar.set_sensitive(True)
            if rc == 0:
                self.oc_atualizar.set_visible(False)
            self.opencode_conferir()
            return False
        em_segundo_plano(atualizar, pronto)

    def p_remoto(self):
        repo = "https://github.com/renanjsilv/simba-remoto/releases/latest/download/"
        caixa = Gtk.Box(spacing=16)
        try:
            r = subprocess.run(["qrencode", "-s", "4", "-m", "2", "-o", "-", repo + "Simba-Remoto.apk"],
                               capture_output=True, check=True)
            pic = Gtk.Picture.new_for_paintable(Gdk.Texture.new_from_bytes(GLib.Bytes.new(r.stdout)))
            pic.set_size_request(104, 104)
            pic.add_css_class("qr-code-img")
            pic.set_tooltip_text(_t("Escaneie para baixar o app Android"))
            caixa.append(pic)
        except Exception:  # noqa: BLE001  (sem qrencode: a página segue sem o código)
            pass
        acoes = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=8, valign=Gtk.Align.CENTER)
        b_abrir = self.botao(_t("Abrir o Simba Remoto"), lambda: self.abrir(["simba-remoto"]), True,
                             "network-workgroup-symbolic")
        b_win = self.botao(_t("Baixar para Windows"), lambda: self.abrir(["xdg-open", repo + "SimbaRemoto.exe"]),
                           False, "folder-download-symbolic")
        nota = Gtk.Label(label=_t("Aponte a câmera para baixar no Android"), xalign=0)
        nota.add_css_class("estado")
        for b in (b_abrir, b_win):
            b.set_halign(Gtk.Align.FILL)
            acoes.append(b)
        acoes.append(nota)
        caixa.append(acoes)
        return self.lado(_t("Simba Remoto: seus aparelhos, juntos"),
                         _t("Controle o computador pelo celular e passe arquivos de um para o outro."),
                         K.Remoto(), caixa,
                         (("input-mouse-symbolic", _t("Controle a tela de onde estiver, com um endereço de 9 dígitos")),
                          ("folder-symbolic", _t("Celular e PCs da rede aparecem no Explorador")),
                          ("security-high-symbolic", _t("Conexão direta, com criptografia de ponta a ponta"))))

    def p_loja(self):
        return self.lado(_t("Apps de Linux e de Android, na mesma Loja"),
                         _t("Navegadores, jogos, edição de fotos e vídeo, estudo e muito mais, a um clique."),
                         K.Loja(), self.botao(_t("Abrir a Loja"), self.abrir_loja, True, "system-software-install-symbolic"),
                         (("security-high-symbolic", _t("Apps verificados do Flathub")),
                          ("phone-symbolic", _t("Apps de celular abrem em janela, como os outros")),
                          ("emblem-synchronizing-symbolic", _t("Atualizações numa tela só"))))

    def p_escritorio(self):
        caixa = Gtk.Box(spacing=10, halign=Gtk.Align.CENTER)
        self.caixa_office = caixa
        for chave, rotulo, icone in (("wordcraft", _t("WordCraft"), "x-office-document-symbolic"),
                                     ("gridcraft", _t("GridCraft"), "x-office-spreadsheet-symbolic"),
                                     ("deckcraft", _t("DeckCraft"), "x-office-presentation-symbolic"),
                                     ("pdfcraft", _t("PdfCraft"), "x-office-document-symbolic")):
            b = self.botao(rotulo, lambda c=chave: self.abrir_office(c), icone=icone)
            self.desktop_office[chave] = b
            caixa.append(b)
        self.office_aviso = Gtk.Label(label=_t("Os apps de escritório ainda estão sendo instalados."), visible=False)
        self.office_aviso.add_css_class("estado")
        fora = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12)
        fora.append(caixa)
        fora.append(self.office_aviso)
        return self.pagina(_t("Escritório completo, já instalado"),
                           _t("Textos, planilhas, apresentações e PDFs. Abre e salva arquivos do Word, "
                           "Excel e PowerPoint. Gratuito, leve e sem precisar de conta."),
                           K.Escritorio(), fora, tamanho=(520, 215))

    def p_atalhos(self):
        grade = Gtk.Grid(column_spacing=48, row_spacing=20, halign=Gtk.Align.CENTER)
        atalhos = (
            ([_t("Super")], _t("Menu Iniciar")),
            ([_t("Super"), "E"], _t("Explorador de Arquivos")),
            ([_t("Ctrl"), _t("Shift"), _t("Esc")], _t("Gerenciador de Tarefas")),
            ([_t("Super"), "←", "→"], _t("Encaixar janela nos lados")),
            ([_t("Super"), "↑"], _t("Maximizar janela")),
            ([_t("Super"), "L"], _t("Bloquear a tela")),
            ([_t("Super"), "P"], _t("Projetar em outra tela")),
            (["F10"], _t("Falar com o Draco")),
            ([_t("Shift"), _t("botão direito")], _t("Roda de Arquivos")),
            ([_t("Print")], _t("Capturar a tela")),
        )
        self.linhas_teclas = []
        for i, (teclas, descricao) in enumerate(atalhos):
            linha = Gtk.Box(spacing=12)
            tecs = Gtk.Box(spacing=5)
            tecs.set_size_request(172, -1)
            for t in teclas:
                k = Gtk.Label(label=t)
                k.add_css_class("tecla")
                tecs.append(k)
            self.linhas_teclas.append(tecs)
            linha.append(tecs)
            d = Gtk.Label(label=descricao, xalign=0)
            d.add_css_class("atalho")
            linha.append(d)
            grade.attach(self.entra(linha, 0.25 + 0.06 * i), i % 2, i // 2, 1, 1)
        self.tecla_vez = 0
        caixa = self.pagina(_t("Atalhos que valem ouro"),
                            _t("Tudo também funciona com o mouse, mas estes atalhos deixam o dia bem mais rápido."),
                            None, grade)
        return caixa

    def acordar(self, indice):
        """A página `indice` está chegando: liga a cena dela e faz os textos entrarem."""
        if not self.aquecida or indice in self.acordadas:
            return
        self.acordadas.add(indice)
        for c in self.cenas[indice]:
            c.ligar(True)
        for s in self.surgem[indice]:
            s.tocar()
        if indice == self.PAG["atalhos"]:
            self._apertar_teclas()

    def _posicao_mudou(self, *_a):
        """Botão, tecla ou dedo na tela: a página começa a animar assim que a beirada dela aparece."""
        pos = self.carrossel.get_position()
        for i in {int(pos), min(int(pos) + 1, len(self.cenas) - 1)}:
            if abs(pos - i) < 0.97:
                self.acordar(i)

    def _aquecer(self):
        """Desenha cada página uma vez, sem mostrar: na primeira abertura (sistema recém-instalado) a placa de
        vídeo ainda não tem os efeitos prontos, e a troca de tela travava cerca de 1 s."""
        cores = dict(K.CORES)
        outras = dict(fundo="#ffffff", texto="#1c1c1e", realce="#1c1c1e", sobre="#ffffff", escuro=False) if cores["escuro"] \
            else dict(fundo="#121212", texto="#ececec", realce="#ececec", sobre="#121212", escuro=True)
        # imita a chegada de cada página: (deslocamento, instante da cena; None = pronta)
        chegada = ((500.5, 0.03), (300.5, 0.08), (230.5, 0.14), (60.5, 0.25), (0, 0.4), (0, 0.65), (0, 1.0), (0, 1.8),
                   (0, None), (-600.5, None))
        ordem = [(i, cores, m) for i in range(1, len(self.cenas)) for m in chegada]
        ordem += [(i, outras, m) for i in range(1, len(self.cenas)) for m in chegada[4:9:2]]   # se trocar claro/escuro
        for i, paleta, (lado, quando) in ordem:
            while abs(self.carrossel.get_position() % 1) > 0.001:
                yield               # página deslizando: não atrapalha
            if i in self.acordadas or self.get_renderer() is None:
                continue
            atuais = dict(K.CORES)
            K.CORES.update(paleta)
            for c in self.cenas[i]:
                c.fixo = c.QUADRO if quando is None else quando
            for s in self.surgem[i]:
                s.f = 1.0 if quando is None else K.suave(K.fase(quando, s.atraso, 0.5))
            try:
                foto = Gtk.Snapshot()
                Gtk.WidgetPaintable.new(self.carrossel.get_nth_page(i)).snapshot(foto, 1000, 540)
                no = foto.to_node()
                if no is not None:
                    # o canto redondo e a beirada da janela cortam o desenho: cada corte tem efeito próprio
                    foto = Gtk.Snapshot()
                    foto.push_rounded_clip(K.Cena.forma(0, 0, 1000, 540, 15))
                    foto.push_clip(K.ret(0, 0, 1000, 540))
                    foto.translate(K.ponto(lado, 0))
                    foto.append_node(no)
                    foto.pop()
                    foto.pop()
                    no = foto.to_node()
                    if no is not None:      # com a página quase toda para fora pode não sobrar nada
                        self.get_renderer().render_texture(no, K.ret(0, 0, 1000, 540))
            finally:
                K.CORES.update(atuais)
                for c in self.cenas[i]:
                    c.fixo = None
                for s in self.surgem[i]:
                    s.f = 0.0
            yield

    def _comecar(self):
        self.aquecida = True
        self.acordar(round(self.carrossel.get_position()))
        if not self.get_settings().get_property("gtk-enable-animations"):
            return
        passos = self._aquecer()

        def anda():
            try:
                next(passos)
                return True
            except StopIteration:
                pass
            except Exception as e:  # noqa: BLE001  (preparo é só capricho: a apresentação segue)
                print("boas-vindas: preparo dos efeitos:", e, file=sys.stderr)
            self.preparada = True
            return False
        # o retrato leva 2 s para se montar; depois só pisca, e o preparo não aparece
        GLib.timeout_add(2100, lambda: (GLib.timeout_add(12, anda), False)[1])

    def _apertar_teclas(self):
        """Um atalho de cada vez se aperta sozinho, enquanto a página está à vista."""
        if not self.get_settings().get_property("gtk-enable-animations") or getattr(self, "teclas_id", 0):
            return

        def passo():
            for c in self.linhas_teclas:
                c.remove_css_class("apertada")
            self.linhas_teclas[self.tecla_vez % len(self.linhas_teclas)].add_css_class("apertada")
            self.tecla_vez += 1
            return True
        self.teclas_id = GLib.timeout_add(700, passo)

    def _soltar_teclas(self):
        if getattr(self, "teclas_id", 0):
            GLib.source_remove(self.teclas_id)
        self.teclas_id = self.tecla_vez = 0
        for c in self.linhas_teclas:
            c.remove_css_class("apertada")

    def p_pronto(self):
        return self.pagina(_t("Tudo pronto!"),
                           _t("Aproveite o Simba OS. Para rever esta apresentação, procure "
                              "“Boas-vindas” no menu Iniciar."), K.Pronto(), tamanho=(460, 250))

    # ── navegação ─────────────────────────────────────────────────────
    def ir(self, passo):
        # Durante a animação conta a partir do DESTINO (a posição ainda está na página anterior e
        # um clique rápido "voltava"); fora dela, a partir da página REAL. Antes o destino valia
        # sempre: se a animação parava no meio (a lista do Wi-Fi mudando o tamanho da página),
        # um clique não avançava e o seguinte pulava duas páginas.
        if (passo > 0 and getattr(self, "destino", 0) == self.PAG["conta"] and getattr(self, "conectado", False)
                and round(self.carrossel.get_position()) == self.PAG["conta"]
                and (not getattr(self, "_escolha_salva", False) or getattr(self, "_escolha_alterada", False))):
            if not getattr(self, "_salvando_escolha", False):
                self.confirmar_escolha()
            return
        n = self.carrossel.get_n_pages()
        animando = time.monotonic() - getattr(self, "ultimo_ir", 0) < 0.5
        base = self.destino if animando and hasattr(self, "destino") else round(self.carrossel.get_position())
        alvo = base + passo
        if alvo >= n:
            self.concluir()
            return
        if 0 <= alvo < n:
            self.destino = alvo
            self.ultimo_ir = time.monotonic()
            self.carrossel.scroll_to(self.carrossel.get_nth_page(alvo), True)
            if getattr(self, "conferir_id", 0):
                GLib.source_remove(self.conferir_id)
            self.conferir_id = GLib.timeout_add(700, self._conferir_pagina)

    def _conferir_pagina(self):
        """A animação foi interrompida no caminho: termina sem animar, na página pedida."""
        self.conferir_id = 0
        alvo = getattr(self, "destino", 0)
        if abs(self.carrossel.get_position() - alvo) > 0.01:
            self.carrossel.scroll_to(self.carrossel.get_nth_page(alvo), False)
        return False

    def pagina_mudou(self, carrossel, indice):
        self.acordar(indice)
        for i, cs in enumerate(self.cenas):      # as que saíram da tela param e voltam ao começo
            if i != indice:
                self.acordadas.discard(i)
                for c in cs:
                    c.ligar(False)
                for s in self.surgem[i]:
                    s.esconder()
        if indice != self.PAG["atalhos"]:
            self._soltar_teclas()
        self.destino = indice  # também quando a pessoa arrasta o carrossel
        n = carrossel.get_n_pages()
        ultima = indice >= n - 1
        self.voltar.set_sensitive(indice > 0)
        self.voltar.set_opacity(1 if indice > 0 else 0)
        if indice == self.PAG["conta"] and getattr(self, "conectado", False):
            self.proximo.set_label(_t("Começar a sincronizar"))
        else:
            self.proximo.set_label(_t("Começar a usar") if ultima else (_t("Vamos lá") if indice == 0 else _t("Próximo")))
        self.pular.set_visible(not ultima)
        if indice == self.PAG["wifi"]:
            self.wifi_atualizar()
        if indice == self.PAG["conta"]:
            self.atualizar_conta()
        if indice in (self.PAG["wifi"], self.PAG["conta"]) and internet_ok_rapido():
            self.aquecer_navegador()
        if indice == self.PAG["agentes"]:
            self.opencode_conferir()
        if indice == self.PAG["escritorio"]:
            self.atualizar_office()
        self.proximo.grab_focus()

    def tecla(self, _c, keyval, _code, estado):
        if estado & (Gdk.ModifierType.CONTROL_MASK | Gdk.ModifierType.ALT_MASK):
            return False
        foco = self.get_focus()
        if isinstance(foco, Gtk.Editable) or isinstance(getattr(foco, "get_parent", lambda: None)(), Gtk.Editable):
            return False   # digitando (senha do Wi-Fi): as setas movem o cursor, não a página
        if keyval in (Gdk.KEY_Right, Gdk.KEY_Page_Down):
            self.ir(1)
            return True
        if keyval in (Gdk.KEY_Left, Gdk.KEY_Page_Up):
            self.ir(-1)
            return True
        return False

    def concluir(self):
        marcar_visto()
        self.close()

    # ── ações ─────────────────────────────────────────────────────────
    def toast(self, texto):
        self.toasts.add_toast(Adw.Toast(title=texto, timeout=3))

    def abrir(self, cmd):
        if not shutil.which(cmd[0]) or not rodar(cmd):
            self.toast(_t("Não foi possível abrir agora."))

    def entrar_google(self):
        # Já conectado: o botão vira "Gerenciar a conta" e leva às Configurações.
        if getattr(self, "conectado", False) or not shutil.which("conta"):
            self.abrir(["configuracoes", "contas"])
            return
        # `conta entrar` abre o login do Google numa janela própria, flutuante e na frente
        # (antes abria uma aba comum, escondida atrás desta janela).
        if not rodar(["conta", "entrar"]):
            self.toast(_t("Não foi possível abrir agora."))
            return
        self.conta_botao.set_sensitive(False)
        self.conta_estado.set_label(_t("Abrindo o login do Google…"))
        self.conta_estado.set_visible(True)
        GLib.timeout_add(4000, self._login_aberto)
        # Confere o login a cada 1 s (consulta leve) por até 10 min, o mesmo prazo do
        # `conta entrar`; ao voltar para esta janela confere na hora (ver _janela_ativa).
        self.tentativas_conta = 600
        if not getattr(self, "vigia_conta_id", 0):
            self.vigia_conta_id = GLib.timeout_add(1000, self._vigiar_conta)

    def _login_aberto(self):
        if not getattr(self, "conectado", False):
            self.conta_estado.set_label(_t("Termine o login na janela do Google…"))
            self.conta_botao.set_sensitive(True)
        return False

    def aquecer_navegador(self):
        """Deixa o navegador padrão já carregado (sem janela) enquanto a pessoa lê a página:
        num sistema recém-instalado a 1ª abertura do navegador leva alguns segundos."""
        if getattr(self, "_navegador_aquecido", False) or getattr(self, "conectado", False):
            return
        self._navegador_aquecido = True

        def aquecer():
            nav = subprocess.run(["simba-cmd-default-browser"], capture_output=True, text=True,
                                 timeout=3).stdout.strip()
            perfis = {"simba-web": "simba-web", "brave": "BraveSoftware/Brave-Browser", "chromium": "chromium",
                      "google-chrome": "google-chrome", "microsoft-edge": "microsoft-edge"}
            perfil = next((v for k, v in perfis.items() if nav.startswith(k)), None)
            if not perfil:
                return
            sock = os.path.join(os.environ.get("XDG_CONFIG_HOME", os.path.expanduser("~/.config")),
                                perfil, "SingletonSocket")
            if os.path.exists(sock):
                return    # já está aberto
            exe = None
            for base in (os.path.expanduser("~/.local/share/applications"), "/usr/share/applications"):
                try:
                    with open(os.path.join(base, nav)) as f:
                        for linha in f:
                            if linha.startswith("Exec="):
                                exe = linha[5:].split()[0]
                                break
                except OSError:
                    continue
                if exe:
                    break
            if exe and shutil.which(exe):
                subprocess.Popen(["systemd-run", "--user", "--quiet", "--collect",
                                  f"--unit=simba-navegador-pronto-{int(time.time())}",
                                  "--property=StandardOutput=null", "--property=StandardError=null",
                                  "simba-app", "--", exe,
                                  "--so-carregar" if nav.startswith("simba-web") else "--no-startup-window"],
                                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
        em_segundo_plano(aquecer, lambda _r: None)

    def _vigiar_conta(self):
        self.tentativas_conta -= 1
        self.atualizar_conta(rapido=True)
        continua = self.tentativas_conta > 0 and not getattr(self, "conectado", False)
        if not continua:
            self.vigia_conta_id = 0
        return continua

    def _janela_ativa(self, *_a):
        # voltou do navegador para as boas-vindas: confere o login na hora
        if self.is_active() and getattr(self, "tentativas_conta", 0) > 0 and not getattr(self, "conectado", False):
            self.atualizar_conta(rapido=True)

    def atualizar_conta(self, rapido=False):
        if not shutil.which("conta"):
            return
        if getattr(self, "_lendo_conta", False):
            return        # a consulta anterior ainda não voltou: não empilha outra
        self._lendo_conta = True

        def ler():
            r = subprocess.run(["conta", "status", *(["--rapido"] if rapido else [])],
                               capture_output=True, text=True, timeout=20)
            return json.loads(r.stdout) if r.returncode == 0 and r.stdout.strip() else None

        def pronto(st):
            self._lendo_conta = False
            if not st:
                return
            estava = getattr(self, "conectado", False)
            self.conectado = bool(st.get("conectado"))
            if self.conectado:
                quem = st.get("email") or st.get("nome") or _t("sua conta Google")
                if hasattr(self, "lbl_conectado_email"):
                    self.lbl_conectado_email.set_markup(
                        _t("Conectado como") + f" <b>{GLib.markup_escape_text(quem)}</b>")
                if st.get("cota_total"):
                    self.cota_total_bytes = st["cota_total"]
                    self.cota_usado_bytes = st.get("cota_usado") or 0
                if st.get("qtd_pacotes"):
                    self.qtd_pacotes = st.get("qtd_pacotes_selecionados") or st["qtd_pacotes"]
                    self.lbl_pacotes_desc.set_label(_t(f"{self.qtd_pacotes} programas instalados para backup · "))

                # A escolha na tela vem do que está salvo UMA vez só: depois é da pessoa (antes
                # cada atualização desfazia o interruptor que ela tinha acabado de mudar).
                if not getattr(self, "_escolha_preenchida", False):
                    self._escolha_preenchida = True
                    self._preencher_escolha(st)

                self.conta_desconectada_box.set_visible(False)
                self.conta_conectada_box.set_visible(True)
                self.conta_botao.set_sensitive(True)
                if round(self.carrossel.get_position()) == self.PAG["conta"] and not getattr(self, "_salvando_escolha", False):
                    self.proximo.set_label(_t("Começar a sincronizar"))

                if not getattr(self, "_stats_pastas", False):
                    self._stats_pastas = True
                    self.atualizar_pastas_info()
                self.atualizar_cota_estimada()
                if not estava:
                    self.present()     # login concluído: volta para a frente
                    if rapido:         # a leve não traz cota nem número de programas
                        GLib.idle_add(lambda: (self.atualizar_conta(), False)[1])

                if not getattr(self, "_sync_auto", False) and not st.get("precisa_escolher"):
                    # conta já configurada antes (outra máquina/rever a apresentação)
                    self._sync_auto = True
                    self._escolha_salva = True

                    def sincronizar_inicial():
                        subprocess.run(["systemctl", "--user", "enable", "--now", "conta-fundo.service"],
                                       capture_output=True, timeout=10)
                        subprocess.run(["conta", "sincronizar", "--silencioso"], capture_output=True, timeout=600)
                    em_segundo_plano(sincronizar_inicial, lambda _: None)
            else:
                self._escolha_preenchida = False
                self.conta_desconectada_box.set_visible(True)
                self.conta_conectada_box.set_visible(False)
                if round(self.carrossel.get_position()) == self.PAG["conta"]:
                    self.proximo.set_label(_t("Próximo"))
                if st.get("erro") and not st.get("entrando") and getattr(self, "tentativas_conta", 0):
                    self.conta_estado.set_label(st["erro"])
                    self.conta_estado.set_visible(True)
                    self.conta_botao.set_sensitive(True)
                elif st.get("boas_vindas") and not getattr(self, "tentativas_conta", 0):
                    self.conta_estado.set_label(_t("Tem um backup no Drive? Entre para trazer tudo de volta."))
                    self.conta_estado.set_visible(True)

        def falhou_ou_pronto(st):
            try:
                pronto(st)
            finally:
                self._lendo_conta = False
        em_segundo_plano(ler, falhou_ou_pronto)

    def _preencher_escolha(self, st):
        """Marca na tela o que já está salvo na conta (quando ela já foi configurada)."""
        self._preenchendo = True
        try:
            self.escolha_fundo.set_active(st.get("sincronizar_fundo", True))
            cats = st.get("categorias", {})
            self.escolha_pacotes.set_active(cats.get("pacotes", True) if st.get("precisa_escolher") is False
                                            else True)
            if not st.get("precisa_escolher"):
                salvas = set(st.get("pastas_sincronizadas") or [])
                if salvas:
                    for rel, info in self.escolha_pastas.items():
                        info["cb"].set_active(rel in salvas)
        finally:
            self._preenchendo = False

    def abrir_loja(self):
        if shutil.which("simba-loja") and rodar(["simba-loja"]):
            return
        self.toast(_t("Não foi possível abrir a Loja."))

    def atualizar_office(self):
        algum = False
        for chave, b in self.desktop_office.items():
            ident = achar_desktop(chave)
            b.ident = ident
            b.set_visible(bool(ident))
            algum = algum or bool(ident)
        self.office_aviso.set_visible(not algum)

    def abrir_office(self, chave):
        ident = getattr(self.desktop_office[chave], "ident", None) or achar_desktop(chave)
        if not ident or not rodar(["gtk-launch", ident]):
            self.toast(_t("Este app ainda não está instalado."))

    # ── tema ──────────────────────────────────────────────────────────
    def aplicar_tema(self):
        cores = ler_cores()
        fundo = cores.get("background", "#000000")
        texto = cores.get("foreground", "#ffffff")
        acento = cores.get("accent", texto)
        escuro = luminancia(fundo) < 0.45
        # Temas monocromáticos (black/white): acento cinza parece desabilitado,
        # então o destaque vira a própria cor do texto (preto-e-branco puro).
        lf, la = luminancia(fundo), luminancia(acento)
        contraste = (max(lf, la) + 0.05) / (min(lf, la) + 0.05)
        realce = acento if saturacao(acento) > 0.18 and contraste > 2.2 else texto
        sobre = fundo if luminancia(realce) > 0.45 else "#ffffff"
        if luminancia(realce) <= 0.45 and not escuro:
            sobre = "#ffffff"
        Adw.StyleManager.get_default().set_color_scheme(
            Adw.ColorScheme.FORCE_DARK if escuro else Adw.ColorScheme.FORCE_LIGHT)

        def mix(a, b, k):
            ra, rb = rgb(a), rgb(b)
            return "#" + "".join(f"{round((x + (y - x) * k) * 255):02x}" for x, y in zip(ra, rb))

        superficie = mix(fundo, texto, 0.06 if escuro else 0.045)
        superficie2 = mix(fundo, texto, 0.11 if escuro else 0.09)
        linha = mix(fundo, texto, 0.16 if escuro else 0.14)
        texto2 = mix(texto, fundo, 0.32)
        self.css.load_from_string(f"""
          window, window.background {{ background-color: {fundo}; color: {texto}; }}
          headerbar {{ background: transparent; box-shadow: none; }}
          .titulo {{ font-size: 28px; font-weight: 800; letter-spacing: -0.4px; }}
          .descricao {{ font-size: 15px; color: {texto2}; line-height: 1.35; }}
          .estado {{ font-size: 13px; color: {texto2}; }}
          button.pill {{ padding: 10px 26px; font-weight: 600; }}
          button.suggested-action {{ background-color: {realce}; color: {sobre}; }}
          button.suggested-action:hover {{ background-color: {mix(realce, fundo, 0.08)}; }}
          button.acao:not(.suggested-action) {{ background-color: {superficie}; border: 1px solid {linha}; }}
          button.acao:not(.suggested-action):hover {{ background-color: {superficie2}; }}
          .chip {{ padding: 7px 14px; border-radius: 999px; background-color: {superficie};
                   border: 1px solid {linha}; color: {texto2}; font-size: 13px; }}
          .tecla {{ padding: 4px 10px; min-width: 18px; border-radius: 8px; font-weight: 700; font-size: 13px;
                    background-color: {superficie2}; border: 1px solid {linha};
                    box-shadow: inset 0 -3px 0 {linha}; }}
          .tecla {{ transition: background-color 160ms ease, color 160ms ease; }}
          .apertada .tecla {{ background-color: {realce}; color: {sobre}; }}
          .ponto {{ color: {texto}; padding: 7px; border-radius: 9px; background-color: {superficie2}; }}
          .atalho {{ font-size: 14px; }}
          .previa {{ border-radius: 12px; }}
          .link-acao {{ color: {texto2}; font-weight: 600; }}
          .link-acao:hover {{ color: {texto}; }}
          carouselindicatordots {{ color: {texto}; }}
          .titulo-selecao {{ font-size: 24px; font-weight: 800; letter-spacing: -0.3px; }}
          .descricao-selecao {{ font-size: 13.5px; color: {texto2}; }}
          .status-dot-ok {{ color: #2ecc71; font-size: 11px; }}
          .cartao-pasta {{
            background-color: {superficie};
            border: 1px solid {linha};
            border-radius: 9px;
            padding: 8px 12px;
            min-height: 44px;
            transition: background-color 120ms ease, border-color 120ms ease;
          }}
          .cartao-pasta:hover {{
            background-color: {superficie2};
            border-color: {mix(linha, realce, 0.4)};
          }}
          .cartao-pasta.ativo {{
            border-color: {realce};
            background-color: {mix(superficie, realce, 0.05)};
          }}
          .cartao-titulo {{ font-size: 13.5px; font-weight: 700; color: {texto}; }}
          .cartao-subtitulo {{ font-size: 11.5px; color: {texto2}; }}
          .cota-uso-texto {{ font-size: 13px; font-weight: 600; color: {texto}; }}
          .cota-total-texto {{ font-size: 13px; color: {texto2}; }}
          .barra-cota progress {{ background-color: {realce}; border-radius: 3px; min-height: 6px; }}
          .barra-cota trough {{ background-color: {superficie2}; border-radius: 3px; min-height: 6px; }}
          .link-botao {{
            color: {realce};
            font-size: 12px;
            font-weight: 600;
            padding: 2px 6px;
            border-radius: 4px;
          }}
          .link-botao:hover {{ background-color: {mix(realce, fundo, 0.85)}; }}
          .badge-tag {{
            font-size: 10.5px;
            font-weight: 700;
            padding: 2px 8px;
            border-radius: 10px;
          }}
          .badge-pacman {{ background-color: {mix(realce, fundo, 0.8)}; color: {realce}; }}
          .badge-aur {{ background-color: {mix("#f5a623", fundo, 0.8)}; color: #f5a623; }}
          .badge-flatpak {{ background-color: {mix("#26a69a", fundo, 0.8)}; color: #26a69a; }}
          .cartao-remoto {{
            background-color: {superficie};
            border: 1px solid {linha};
            border-radius: 14px;
            padding: 16px 20px;
          }}
          .qr-code-img {{
            border-radius: 8px;
            background-color: #ffffff;
            padding: 6px;
          }}
        """)
        K.CORES.update(fundo=fundo, texto=texto, realce=realce, sobre=sobre, escuro=escuro)
        for cs in self.cenas:
            for c in cs:
                c.queue_draw()
        return False


class App(Adw.Application):
    def __init__(self):
        super().__init__(application_id=APP_ID, flags=Gio.ApplicationFlags.DEFAULT_FLAGS)

    def do_activate(self):
        win = self.get_active_window() or Janela(self)
        win.present()


def main():
    if "--primeira-vez" in sys.argv:
        if os.path.exists(MARCADOR):
            return 0
        sys.argv.remove("--primeira-vez")
    return App().run(sys.argv[:1])


if __name__ == "__main__":
    sys.exit(main())
