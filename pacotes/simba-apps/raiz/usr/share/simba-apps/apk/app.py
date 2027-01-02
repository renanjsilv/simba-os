#!/usr/bin/env python3
"""Instalador de apps Android (.apk) do Simba OS.

Duplo clique num .apk abre esta janela: mostra ícone, nome e versão lidos do próprio APK,
prepara o Android (Waydroid) na primeira vez, instala, e no fim pergunta se quer um atalho
na área de trabalho. O app instalado aparece no Menu Iniciar como qualquer outro, abre em
janela própria e se desinstala pelo botão direito no menu (simba-apk remover).

    simba-apk <arquivo.apk>          instalar (janela)
    simba-apk remover <pacote>       desinstalar (usado pelo Menu Iniciar)
    simba-apk preparar               só preparar o Android (janela)
    simba-apk info <arquivo.apk>     dados do APK em JSON
"""
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

BASE = Path(__file__).resolve().parent
sys.path.insert(0, str(BASE))
sys.path.insert(0, "/usr/share/simba-apps/idiomas")
try:
    from simba_i18n import t as _t, DECIMAL as _DEC  # noqa: E402
except ImportError:  # fora do Simba (testes)
    def _t(s, *a):
        for i, v in enumerate(a, 1):
            s = s.replace(f"%{i}", str(v))
        return s
    _DEC = ","

import apk_info  # noqa: E402

APP_ID = "com.simba.InstaladorApk"
ROOT = BASE / "android-root"
APPS = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share")) / "applications"
ICONES_WD = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share")) / "waydroid/data/icons"
ANDROID_SDK = 33  # LineageOS 20 = Android 13
UNIDADE_SESSAO = "simba-android-sessao"   # a mesma do janelas.ligar_android


# ---------------------------------------------------------------- Android (sem interface)

def estado_android():
    try:
        out = subprocess.run([str(ROOT), "estado"], capture_output=True, text=True, timeout=10).stdout
    except (OSError, subprocess.TimeoutExpired):
        return {}
    return dict(p.split("=", 1) for p in out.split() if "=" in p)


def precisa_migrar(est=None):
    """Preparado antes do microG, com o Google Play oficial e sem a Aurora Store: o preparo troca por
    microG + Aurora (android-root migrar_microg). Pede o Android ligado (ver _comecar).
    Play oficial com a Aurora funciona inteiro: trocar seria pedir a senha à toa."""
    est = est if est is not None else estado_android()
    return est.get("google") == "sim" and est.get("aurora") != "sim"


def android_pronto(est=None):
    est = est if est is not None else estado_android()
    lojas = est.get("microg") == "sim" or est.get("google") == "sim"   # quem serve o Google aos apps
    return all(est.get(k) == "sim" for k in ("pacote", "sistema", "servico")) and lojas and not precisa_migrar(est)


def sessao_ativa():
    try:
        out = subprocess.run(["waydroid", "status"], capture_output=True, text=True, timeout=15).stdout
    except (OSError, subprocess.TimeoutExpired):
        return False
    return any(l.split(":")[0].strip() == "Session" and "RUNNING" in l for l in out.splitlines())


def lista_apps():
    """{pacote: nome} dos apps do Android; None se o Android ainda não respondeu."""
    try:
        out = subprocess.run(["waydroid", "app", "list"], capture_output=True, text=True, timeout=30).stdout
    except (OSError, subprocess.TimeoutExpired):
        return None
    apps, nome = {}, None
    for l in out.splitlines():
        if l.startswith("Name: "):
            nome = l[6:]
        elif l.startswith("packageName: "):
            apps[l[13:].strip()] = nome
    return apps or None


def garantir_sessao(cancelado=lambda: False, aviso=lambda s: None, limite=240):
    """Liga o Android do usuário (se preciso) e espera ele terminar de iniciar."""
    import janelas   # noqa: PLC0415
    if janelas.ligar_android():
        aviso(_t("Iniciando o Android…"))
    adb, fim = janelas.Adb(), time.time() + limite
    while time.time() < fim:
        if cancelado():
            return False
        if janelas.sessao_dbus() not in ("STOPPED", None) or sessao_ativa():
            janelas.descongelar()
            # pelo adb é bem mais rápido; no 1º preparo ele ainda não foi autorizado
            if (adb.sh("getprop", "sys.boot_completed", timeout=5) or "").strip() == "1" or lista_apps():
                return True
        time.sleep(0.5)
    return False


def descongelar():
    """Acorda o Android (o Waydroid congela o contêiner quando nenhum app está aberto; congelado,
    ele não avisa o Linux de app instalado/removido e o atalho do menu não aparece)."""
    subprocess.run(["gdbus", "call", "--system", "-d", "id.waydro.Container", "-o", "/ContainerManager",
                    "-m", "id.waydro.ContainerManager.Unfreeze"], capture_output=True, timeout=15)


def criar_atalho_menu(pacote, nome, icone_png=None):
    """Atalho do menu no mesmo formato do Waydroid (ele reescreve este arquivo quando o Android
    avisa; isto só garante o atalho se o aviso não vier)."""
    ic = ICONES_WD / f"{pacote}.png"
    if icone_png and not ic.exists():
        try:
            ic.parent.mkdir(parents=True, exist_ok=True)
            ic.write_bytes(icone_png)
        except OSError:
            pass
    APPS.mkdir(parents=True, exist_ok=True)
    desktop_de(pacote).write_text(
        "[Desktop Entry]\nType=Application\n"
        f"Name={nome}\nExec=simba-android-abrir {pacote}\nIcon={ic}\n"
        "Categories=X-WayDroid-App;\nX-Purism-FormFactor=Workstation;Mobile;\n")
    # sem a ação "App Settings" do Waydroid: ela abre as Configurações do Android inteiras
    subprocess.run(["simba-nomes-apps", str(APPS)], capture_output=True)


def garantir_adb():
    """Chave adb do usuário autorizada no Android (uma vez; pede a senha) e o serviço que ajusta
    escala/janelas ligado. Sem isso os apps abrem gigantes, mas funcionam: falha não é erro."""
    import shutil as _sh
    if not _sh.which("adb"):
        return False
    chave = Path.home() / ".android/adbkey"
    if not chave.exists():
        chave.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(["adb", "keygen", str(chave)], capture_output=True, timeout=30)
    try:
        import janelas
        if not janelas.Adb().conectar():
            subprocess.run(["pkexec", str(ROOT), "autorizar-adb"], capture_output=True, timeout=180)
            subprocess.run(["adb", "kill-server"], capture_output=True, timeout=20)
        # tela inicial preta do Simba no lugar do launcher (só o app aparece; ver janelas.py)
        try:
            janelas.inicio(janelas.Adb())
        except Exception:  # noqa: BLE001
            pass
        subprocess.run(["systemctl", "--user", "start", "simba-android-janelas.service"], capture_output=True, timeout=20)
        return janelas.Adb().conectar()
    except Exception:
        return False


def desktop_de(pacote):
    return APPS / f"waydroid.{pacote}.desktop"


def instalar_apk(caminho, pacote=None, progresso=None, cancelado=lambda: False, ja_instalado=None,
                nome=None, icone_png=None):
    """Instala um .apk no Android (que já precisa estar ligado: veja garantir_sessao) e espera o
    atalho do menu aparecer. Sem interface; usado pela janela deste instalador e pela Loja.

    progresso(texto) recebe avisos curtos; devolve (ok, saida_do_waydroid)."""
    aviso = progresso or (lambda _s: None)
    if not pacote or nome is None:
        try:
            info = apk_info.Apk(caminho).info()
        except Exception:  # noqa: BLE001
            info = {}
        pacote = pacote or info.get("pacote")
        nome = nome or info.get("nome")
    if not pacote:
        return False, "pacote desconhecido"
    if ja_instalado is None:
        ja_instalado = desktop_de(pacote).exists() or pacote in (lista_apps() or {})
    d = desktop_de(pacote)
    antes = d.stat().st_mtime if d.exists() else 0
    aviso(_t("Instalando no Android…"))
    try:
        r = subprocess.run(["waydroid", "app", "install", str(caminho)], capture_output=True, text=True, timeout=600)
    except subprocess.TimeoutExpired:
        return False, "timeout"
    saida = (r.stdout + r.stderr).strip()
    aviso(_t("Colocando o app no Menu Iniciar…"))
    fim = time.time() + 60
    instalado_em = None
    while time.time() < fim and not cancelado():
        descongelar()
        if d.exists() and d.stat().st_mtime > antes:
            time.sleep(0.6)  # o ícone é gravado logo depois
            # "App Settings" do atalho do Waydroid no idioma da pessoa
            subprocess.run(["simba-nomes-apps", str(APPS)], capture_output=True)
            return True, saida
        apps = lista_apps() or {}
        if pacote in apps and instalado_em is None:
            instalado_em = time.time()
        # o Android já tem o app mas o atalho não veio: espera um pouco e cria o nosso
        if instalado_em and time.time() - instalado_em > 5:
            if _tem_tela_inicial(caminho):
                if icone_png is None:
                    try:
                        icone_png = apk_info.Apk(caminho).icone_png(256)
                    except Exception:  # noqa: BLE001
                        icone_png = None
                criar_atalho_menu(pacote, apps.get(pacote) or nome or pacote, icone_png)
            return True, saida
        time.sleep(0.4)
    if ja_instalado and pacote in (lista_apps() or {}):
        return True, saida
    return False, saida


def _tem_tela_inicial(caminho):
    try:
        return apk_info.Apk(caminho).tem_lancador()
    except Exception:  # noqa: BLE001
        return True


def remover(pacote, nome=None):
    nome = nome or pacote
    if not garantir_sessao():
        notificar(_t("Não foi possível desinstalar"), _t("O Android não iniciou."))
        return 1
    descongelar()
    if pacote in (lista_apps() or {}) and not _desinstalar_android(pacote):
        notificar(_t("Não foi possível desinstalar"), nome)
        return 1
    _limpar_atalhos(pacote)
    notificar(_t("App desinstalado"), _t("%1 foi removido.", nome))
    return 0


def _esperar_sumir(pacote, segundos):
    fim = time.time() + segundos
    while time.time() < fim:
        descongelar()
        if pacote not in (lista_apps() or {}):
            return True
        time.sleep(1)
    return pacote not in (lista_apps() or {})


def _desinstalar_android(pacote):
    """Tira o app de dentro do Android.

    O "waydroid app remove" do Waydroid 1.6.3 falha no Android 13 (o serviço dele cria o
    PendingIntent sem FLAG_IMMUTABLE e o Android recusa com o código -3), então o plano B é o
    android-root, que roda "pm uninstall" com a permissão estreita de /etc/sudoers.d/simba-android.
    """
    subprocess.run(["waydroid", "app", "remove", pacote], capture_output=True, timeout=120)
    if _esperar_sumir(pacote, 8):
        return True
    descongelar()
    try:
        r = subprocess.run(["sudo", "-n", str(ROOT), "desinstalar", pacote],
                           capture_output=True, text=True, timeout=300)
        if r.returncode != 0 and "password" in (r.stderr or "").lower():
            r = subprocess.run(["pkexec", str(ROOT), "desinstalar", pacote],
                               capture_output=True, text=True, timeout=300)
    except (OSError, subprocess.TimeoutExpired):
        return False
    return r.returncode == 0 and _esperar_sumir(pacote, 30)


def _limpar_atalhos(pacote):
    desktop_de(pacote).unlink(missing_ok=True)
    try:
        (ICONES_WD / f"{pacote}.png").unlink(missing_ok=True)
    except OSError:
        pass
    # atalhos na área de trabalho que apontam para o app
    area = _area_de_trabalho()
    if area.is_dir():
        for f in area.glob("*.desktop"):
            try:
                t = f.read_text(errors="replace") + "\n"
                if f"waydroid app launch {pacote}\n" in t or f"simba-android-abrir {pacote}\n" in t:
                    f.unlink()
            except OSError:
                pass


def _area_de_trabalho():
    try:
        p = subprocess.run(["xdg-user-dir", "DESKTOP"], capture_output=True, text=True, timeout=5).stdout.strip()
    except (OSError, subprocess.TimeoutExpired):
        p = ""
    return Path(p or Path.home() / "Desktop")


def notificar(titulo, texto=""):
    subprocess.Popen(["notify-send", "-a", _t("Apps Android"), "-i", "simba-android", titulo, texto],
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def idioma_android():
    lg = (os.environ.get("SIMBA_IDIOMA") or os.environ.get("LC_ALL") or os.environ.get("LC_MESSAGES")
          or os.environ.get("LANG") or "pt_BR").split(".")[0]
    return lg.replace("_", "-") if lg not in ("C", "POSIX") else "en-US"


def tamanho_celular():
    """Tela do Android = janela de celular 9:16 com 92% da altura útil do monitor (LxA)."""
    try:
        import janelas
        mon = janelas.monitor()
    except Exception:
        mon = None
    h = (mon[3] if mon else 736) * 92 // 100
    return f"{h * 9 // 16}x{h}"


def tamanho(n):
    for u in ("B", "KB", "MB", "GB"):
        if n < 1024 or u == "GB":
            return (f"{n:.1f} {u}" if u != "B" else f"{n} {u}").replace(".", _DEC)
        n /= 1024


# ---------------------------------------------------------------- janela

def rodar_janela(apk=None, so_preparar=False):
    import gi
    gi.require_version("Gtk", "4.0")
    gi.require_version("Adw", "1")
    from gi.repository import Adw, Gdk, GdkPixbuf, Gio, GLib, Gtk, Pango

    ETAPAS = [
        ("pacote", _t("Instalar o suporte a Android")),
        ("sistema", _t("Baixar o sistema Android (só na primeira vez)")),
        ("servico", _t("Ligar o serviço do Android")),
        ("rede", _t("Liberar a internet para os apps")),
        ("arm", _t("Instalar a compatibilidade com apps de celular (ARM)")),
        ("google", _t("Instalar o microG e a Aurora Store")),
        ("janelas", _t("Abrir os apps em janela de celular")),
        ("sessao", _t("Iniciar o Android")),
        ("instalar", _t("Instalar o app")),
    ]

    CSS = b"""
    .apk-nome { font-size: 22pt; font-weight: 800; }
    .apk-sub { opacity: .7; }
    .apk-chip { border-radius: 99px; padding: 3px 12px; background: alpha(currentColor, .08); font-size: 9.5pt; }
    .apk-aviso { border-radius: 12px; padding: 12px 14px; background: alpha(@accent_bg_color, .12); }
    .apk-erro { border-radius: 12px; padding: 12px 14px; background: alpha(@error_bg_color, .14); }
    .apk-etapa-feita { opacity: .55; }
    .apk-pergunta { font-size: 13pt; font-weight: 600; }
    .apk-ponto { min-width: 0; min-height: 0; padding: 8px 5px; }
    .apk-bolinha { min-width: 7px; min-height: 7px; border-radius: 99px; background: alpha(currentColor, .25);
                   transition: min-width 250ms ease, background 250ms ease; }
    .atual .apk-bolinha { min-width: 22px; background: alpha(currentColor, .8); }
    """

    class Janela(Adw.ApplicationWindow):
        def __init__(self, app):
            titulo = _t("Preparando o Android") if so_preparar else _t("Instalar app Android")
            super().__init__(application=app, title=titulo)
            self.set_default_size(560, 600)
            self.apk = apk
            self.info = None
            self.icone_bytes = None
            self.cancelado = False
            self.proc = None
            self.ja_instalado = False
            self.pacote = None

            import simba_canto  # noqa: F401  (o canto da janela fecha)
            prov = Gtk.CssProvider()
            prov.load_from_data(CSS)
            Gtk.StyleContext.add_provider_for_display(Gdk.Display.get_default(), prov,
                                                      Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION)

            tv = Adw.ToolbarView()
            hb = Adw.HeaderBar()
            hb.set_title_widget(Adw.WindowTitle(title=titulo))
            tv.add_top_bar(hb)
            self.pilha = Gtk.Stack(transition_type=Gtk.StackTransitionType.CROSSFADE, vexpand=True)
            tv.set_content(self.pilha)
            self.set_content(tv)

            self._pagina_info()
            self._pagina_progresso()
            self._pagina_pronto()
            self._pagina_erro()

            if so_preparar:
                self.info = {"nome": _t("Android"), "pacote": "", "versao": ""}
                self._comecar()
            else:
                self._carregar_apk()

        # ------------------------------------------------ montagem
        def _cabeca(self, tam=128):
            img = Gtk.Image(pixel_size=tam, halign=Gtk.Align.CENTER)
            img.set_from_icon_name("simba-android")
            return img

        def _botoes(self, *bs):
            caixa = Gtk.Box(spacing=10, halign=Gtk.Align.END, margin_top=6)
            for b in bs:
                caixa.append(b)
            return caixa

        def _pagina_info(self):
            c = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10, margin_start=32, margin_end=32,
                        margin_top=24, margin_bottom=24)
            self.i_icone = self._cabeca(128)
            self.i_nome = Gtk.Label(css_classes=["apk-nome"], wrap=True, justify=Gtk.Justification.CENTER)
            self.i_sub = Gtk.Label(css_classes=["apk-sub"], wrap=True, justify=Gtk.Justification.CENTER,
                                   ellipsize=Pango.EllipsizeMode.MIDDLE, selectable=True)
            self.i_chips = Gtk.Box(spacing=6, halign=Gtk.Align.CENTER, margin_top=4)
            c.append(self.i_icone)
            c.append(self.i_nome)
            c.append(self.i_sub)
            c.append(self.i_chips)
            self.i_aviso = Gtk.Label(wrap=True, xalign=0, css_classes=["apk-aviso"], margin_top=14, visible=False)
            c.append(self.i_aviso)
            c.append(Gtk.Box(vexpand=True))
            self.b_cancelar = Gtk.Button(label=_t("Cancelar"))
            self.b_cancelar.connect("clicked", lambda *_: self.close())
            self.b_abrir_info = Gtk.Button(label=_t("Abrir"), visible=False)
            self.b_abrir_info.connect("clicked", lambda *_: self._abrir_app())
            self.b_instalar = Gtk.Button(label=_t("Instalar"), css_classes=["suggested-action", "pill"])
            self.b_instalar.connect("clicked", lambda *_: self._comecar())
            self.b_cancelar.add_css_class("pill")
            self.b_abrir_info.add_css_class("pill")
            c.append(self._botoes(self.b_cancelar, self.b_abrir_info, self.b_instalar))
            self.pilha.add_named(c, "info")

        def _pagina_progresso(self):
            c = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10, margin_start=32, margin_end=32,
                        margin_top=20, margin_bottom=24)
            # primeira vez: enquanto o Android se prepara, a apresentação dele no lugar da lista
            import apresentacao   # noqa: PLC0415
            self.p_apresenta = apresentacao.criar(Gtk)
            self.p_apresenta.set_visible(False)
            self.p_apresenta.set_vexpand(True)
            self.p_apresenta.set_valign(Gtk.Align.CENTER)
            c.append(self.p_apresenta)
            topo = self.p_topo = Gtk.Box(spacing=14)
            self.p_icone = self._cabeca(64)
            topo.append(self.p_icone)
            tx = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, valign=Gtk.Align.CENTER, spacing=2)
            self.p_titulo = Gtk.Label(xalign=0, css_classes=["title-2"], wrap=True)
            self.p_status = Gtk.Label(xalign=0, css_classes=["apk-sub"], wrap=True)
            tx.append(self.p_titulo)
            tx.append(self.p_status)
            topo.append(tx)
            c.append(topo)
            self.p_barra = Gtk.ProgressBar(margin_top=8)
            c.append(self.p_barra)
            self.p_agora = Gtk.Label(css_classes=["apk-sub"], wrap=True, visible=False, justify=Gtk.Justification.CENTER)
            c.append(self.p_agora)
            self.p_lista = Gtk.ListBox(css_classes=["boxed-list"], selection_mode=Gtk.SelectionMode.NONE, margin_top=10)
            self.linhas = {}
            for eid, titulo in ETAPAS:
                r = Adw.ActionRow(title=titulo)
                est = Gtk.Stack(transition_type=Gtk.StackTransitionType.CROSSFADE, transition_duration=180)
                est.add_named(Gtk.Image(icon_name="content-loading-symbolic", opacity=.35), "espera")
                est.add_named(Adw.Spinner(), "rodando")
                est.add_named(Gtk.Image(icon_name="object-select-symbolic", css_classes=["success"]), "feito")
                est.add_named(Gtk.Image(icon_name="dialog-warning-symbolic", css_classes=["warning"]), "aviso")
                est.add_named(Gtk.Image(icon_name="window-close-symbolic", css_classes=["error"]), "erro")
                r.add_prefix(est)
                r.estado = est
                self.p_lista.append(r)
                self.linhas[eid] = r
            sc = Gtk.ScrolledWindow(child=self.p_lista, vexpand=True, hscrollbar_policy=Gtk.PolicyType.NEVER)
            self.p_rolo = sc
            c.append(sc)
            self.b_parar = Gtk.Button(label=_t("Cancelar"), css_classes=["pill"])
            self.b_parar.connect("clicked", lambda *_: self._cancelar())
            self.b_etapas = Gtk.ToggleButton(label=_t("Ver etapas"), css_classes=["pill", "flat"], visible=False)
            self.b_etapas.connect("toggled", lambda b: self._mostrar_etapas(b.get_active()))
            c.append(self._botoes(self.b_etapas, self.b_parar))
            self.pilha.add_named(c, "progresso")

        def _apresentar(self):
            """Troca a lista de etapas pela apresentação (a lista fica no botão "Ver etapas")."""
            self.b_etapas.set_visible(True)
            self._mostrar_etapas(self.b_etapas.get_active())

        def _mostrar_etapas(self, sim):
            self.p_apresenta.set_visible(not sim)
            self.p_agora.set_visible(not sim)
            self.p_topo.set_visible(sim)
            self.p_rolo.set_visible(sim)

        def _pagina_pronto(self):
            c = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10, margin_start=32, margin_end=32,
                        margin_top=28, margin_bottom=24)
            self.f_icone = self._cabeca(128)
            self.f_titulo = Gtk.Label(css_classes=["apk-nome"], wrap=True, justify=Gtk.Justification.CENTER)
            self.f_sub = Gtk.Label(css_classes=["apk-sub"], wrap=True, justify=Gtk.Justification.CENTER)
            c.append(self.f_icone)
            c.append(self.f_titulo)
            c.append(self.f_sub)
            c.append(Gtk.Box(vexpand=True))
            # pergunta do atalho
            self.f_pergunta = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=12, css_classes=["apk-aviso"])
            self.f_pergunta.append(Gtk.Label(label=_t("Deseja criar um atalho na área de trabalho?"),
                                             css_classes=["apk-pergunta"], wrap=True))
            b_nao = Gtk.Button(label=_t("Não, obrigado"), css_classes=["pill"])
            b_sim = Gtk.Button(label=_t("Criar atalho"), css_classes=["pill", "suggested-action"])
            b_nao.connect("clicked", lambda *_: self._respondeu_atalho(False))
            b_sim.connect("clicked", lambda *_: self._respondeu_atalho(True))
            linha = Gtk.Box(spacing=10, halign=Gtk.Align.CENTER)
            linha.append(b_nao)
            linha.append(b_sim)
            self.f_pergunta.append(linha)
            c.append(self.f_pergunta)
            # depois de responder
            self.b_fechar = Gtk.Button(label=_t("Fechar"), css_classes=["pill"])
            self.b_fechar.connect("clicked", lambda *_: self.close())
            self.b_abrir = Gtk.Button(label=_t("Abrir"), css_classes=["pill", "suggested-action"])
            self.b_abrir.connect("clicked", lambda *_: (self._abrir_app(), self.close()))
            self.f_finais = self._botoes(self.b_fechar, self.b_abrir)
            self.f_finais.set_visible(False)
            c.append(self.f_finais)
            self.pilha.add_named(c, "pronto")

        def _pagina_erro(self):
            c = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=10, margin_start=32, margin_end=32,
                        margin_top=28, margin_bottom=24)
            img = Gtk.Image(icon_name="dialog-error-symbolic", pixel_size=96, css_classes=["error"])
            self.e_titulo = Gtk.Label(css_classes=["title-1"], wrap=True, justify=Gtk.Justification.CENTER)
            self.e_texto = Gtk.Label(wrap=True, justify=Gtk.Justification.CENTER, css_classes=["apk-sub"])
            c.append(img)
            c.append(self.e_titulo)
            c.append(self.e_texto)
            self.e_det = Gtk.Expander(label=_t("Detalhes"), margin_top=10)
            self.e_log = Gtk.Label(wrap=True, xalign=0, selectable=True, css_classes=["monospace", "caption"])
            self.e_det.set_child(Gtk.ScrolledWindow(child=self.e_log, min_content_height=140))
            c.append(self.e_det)
            c.append(Gtk.Box(vexpand=True))
            b = Gtk.Button(label=_t("Fechar"), css_classes=["pill"])
            b.connect("clicked", lambda *_: self.close())
            c.append(self._botoes(b))
            self.pilha.add_named(c, "erro")

        # ------------------------------------------------ APK
        def _definir_icone(self):
            if not self.icone_bytes:
                return
            try:
                tex = Gdk.Texture.new_from_bytes(GLib.Bytes.new(self.icone_bytes))
            except GLib.Error:
                return
            for img in (self.i_icone, self.p_icone, self.f_icone):
                img.set_from_paintable(tex)

        def _carregar_apk(self):
            self.pilha.set_visible_child_name("info")
            try:
                a = apk_info.Apk(self.apk)
                self.info = a.info()
                self.icone_bytes = a.icone_png(256)
            except Exception as e:  # APK corrompido / não é APK
                self._erro(_t("Não foi possível ler o arquivo"),
                           _t("“%1” não parece ser um app Android válido.", Path(self.apk).name), str(e))
                return
            self.pacote = self.info["pacote"]
            self._definir_icone()
            inf = self.info
            self.i_nome.set_label(inf["nome"])
            self.set_title(_t("Instalar %1", inf["nome"]))
            partes = []
            if inf["versao"]:
                partes.append(_t("Versão %1", inf["versao"]))
            partes.append(inf["pacote"])
            self.i_sub.set_label(" · ".join(partes))
            chips = [_t("App Android"), tamanho(os.path.getsize(self.apk))]
            if inf["abis"] and not any(x.startswith("x86") for x in inf["abis"]):
                chips.append(_t("Feito para celular (ARM)"))
            for ch in chips:
                self.i_chips.append(Gtk.Label(label=ch, css_classes=["apk-chip"]))

            avisos = []
            sdk = inf.get("sdk_minimo")
            if isinstance(sdk, int) and sdk > ANDROID_SDK:
                self._erro(_t("App não compatível"),
                           _t("%1 precisa do Android %2 ou mais novo. O Android do Simba é o 13.", inf["nome"], _versao_android(sdk)))
                return
            if inf.get("split"):
                avisos.append(_t("Este arquivo é só uma parte de um app dividido (split APK). Ele provavelmente não vai instalar sozinho."))
            est = estado_android()
            if precisa_migrar(est):
                avisos.append(_t("Antes, o Simba troca o Google Play do Android pelo microG e a Aurora Store: os apps da Google Play continuam instalando, sem precisar de conta Google. Seus apps continuam instalados."))
            elif not android_pronto(est):
                avisos.append(_t("Primeira vez: o Simba vai preparar o Android com o microG e a Aurora Store, o que baixa cerca de 1 GB e leva alguns minutos. Isso só acontece uma vez."))
            if desktop_de(self.pacote).exists():
                self.ja_instalado = True
                self.b_instalar.set_label(_t("Atualizar"))
                self.b_abrir_info.set_visible(True)
                avisos.insert(0, _t("Este app já está instalado. Instalar de novo atualiza para a versão deste arquivo e mantém os dados."))
            if avisos:
                self.i_aviso.set_label("\n\n".join(avisos))
                self.i_aviso.set_visible(True)
            self.b_instalar.grab_focus()

        # ------------------------------------------------ fluxo
        def _etapa(self, eid, estado, sub=None):
            r = self.linhas.get(eid)
            if not r:
                return
            r.estado.set_visible_child_name(estado)
            if sub is not None:
                r.set_subtitle(sub)
            if estado == "rodando":
                self.p_status.set_label(r.get_title())
                self.p_agora.set_label(f"{r.get_title()} · {sub}" if sub else r.get_title())

        def _comecar(self):
            self.cancelado = False
            self.log = []
            nome = self.info["nome"]
            self.p_titulo.set_label(_t("Preparando o Android") if so_preparar else _t("Instalando %1", nome))
            self.pilha.set_visible_child_name("progresso")
            self.p_barra.set_fraction(0)
            if so_preparar:
                self.linhas["instalar"].set_visible(False)
            est = estado_android()
            if android_pronto(est):
                for eid, _ in ETAPAS[:7]:
                    self.linhas[eid].set_visible(False)
                self._sessao()
                return
            self._apresentar()
            self._pulsar = GLib.timeout_add(120, self._pulso)
            if precisa_migrar(est) and not getattr(self, "_ligou_antes", False):
                # a troca do Google Play pelo microG desfaz, com o Android LIGADO, as atualizações
                # do Google em /data (senão o Android manteria o GMS do Google): liga antes
                self._ligou_antes = True
                self._etapa("google", "rodando", _t("Ligando o Android para trocar o Google Play…"))
                self._em_fundo(lambda: garantir_sessao(lambda: self.cancelado), lambda _ok: None if self.cancelado else self._comecar())
                return
            argv = ["pkexec", str(ROOT), "preparar", idioma_android(), tamanho_celular()]
            if os.environ.get("SIMBA_APK_SUDO"):
                argv = ["sudo", "-A", str(ROOT), "preparar", idioma_android(), tamanho_celular()]
            try:
                self.proc = Gio.Subprocess.new(argv, Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_MERGE)
            except GLib.Error as e:
                self._erro(_t("Não foi possível preparar o Android"), str(e))
                return
            self.etapa_atual = None
            self.saida = Gio.DataInputStream.new(self.proc.get_stdout_pipe())
            self.saida.read_line_async(GLib.PRIORITY_DEFAULT, None, self._linha)
            self.proc.wait_async(None, self._preparou)

        def _pulso(self):
            if self.etapa_atual == "sistema" and getattr(self, "_baixando", False):
                return True
            self.p_barra.pulse()
            return self.pilha.get_visible_child_name() == "progresso" and self.proc is not None

        def _linha(self, s, res):
            try:
                l, _n = s.read_line_finish_utf8(res)
            except GLib.Error:
                return
            if l is None:
                return
            if l.startswith("ETAPA "):
                if self.etapa_atual and self.linhas[self.etapa_atual].estado.get_visible_child_name() == "rodando":
                    self._etapa(self.etapa_atual, "feito")
                self.etapa_atual = l.split()[1]
                self._baixando = False
                self._etapa(self.etapa_atual, "rodando")
            elif l.startswith("PROGRESSO "):
                try:
                    n, tot = (int(x) for x in l.split()[1:3])
                except ValueError:
                    n, tot = 0, 0
                if tot:
                    self._baixando = True
                    self.p_barra.set_fraction(min(n / tot, 1))
                    self._etapa("sistema", "rodando", _t("%1 de %2 MB", n, tot))
            elif l.startswith("AVISO "):
                self.log.append(l)
                if self.etapa_atual:
                    self._etapa(self.etapa_atual, "aviso", l[6:])
            elif l.startswith("ERRO "):
                self.log.append(l)
                self.erro_root = l[5:]
            else:
                self.log.append(l)
            s.read_line_async(GLib.PRIORITY_DEFAULT, None, self._linha)

        def _preparou(self, proc, res):
            try:
                proc.wait_finish(res)
            except GLib.Error:
                pass
            self.proc = None
            self._pulsar = None
            if self.cancelado:
                return
            ok = proc.get_if_exited() and proc.get_exit_status() == 0
            if not ok:
                if self.etapa_atual:
                    self._etapa(self.etapa_atual, "erro")
                st = proc.get_exit_status() if proc.get_if_exited() else -1
                if st in (126, 127) and not getattr(self, "erro_root", None):
                    self._erro(_t("Instalação cancelada"),
                               _t("É preciso a senha de administrador para preparar o Android."))
                else:
                    self._erro(_t("Não foi possível preparar o Android"),
                               getattr(self, "erro_root", None) or _t("Veja os detalhes."), "\n".join(self.log[-80:]))
                return
            if self.etapa_atual and self.linhas[self.etapa_atual].estado.get_visible_child_name() == "rodando":
                self._etapa(self.etapa_atual, "feito")
            self._sessao()

        def _em_fundo(self, func, fim):
            def corre():
                r = func()
                GLib.idle_add(fim, r)
            import threading
            threading.Thread(target=corre, daemon=True).start()

        def _sessao(self):
            self._etapa("sessao", "rodando")
            if not getattr(self, "_pulsar", None):
                self._pulsar = GLib.timeout_add(120, self._pulso_simples)
            self._em_fundo(lambda: garantir_sessao(lambda: self.cancelado), self._sessao_ok)

        def _pulso_simples(self):
            if self.pilha.get_visible_child_name() != "progresso":
                self._pulsar = None
                return False
            self.p_barra.pulse()
            return True

        def _sessao_ok(self, ok):
            if self.cancelado:
                return
            if not ok:
                self._etapa("sessao", "erro")
                self._erro(_t("O Android não iniciou"),
                           _t("Tente de novo. Se continuar, reinicie o computador."),
                           _log_sessao())
                return
            self._etapa("sessao", "feito")
            if not getattr(self, "_adb_visto", False):
                self._adb_visto = True
                self._em_fundo(garantir_adb, lambda _r: self._sessao_ok(True))
                return
            if so_preparar:
                self._concluir_preparo()
                return
            self._etapa("instalar", "rodando")
            self.inicio = time.time()
            self._em_fundo(self._instalar, self._instalou)

        def _instalar(self):
            return instalar_apk(self.apk, self.pacote, cancelado=lambda: self.cancelado,
                                ja_instalado=self.ja_instalado, nome=self.info["nome"],
                                icone_png=self.icone_bytes)

        def _instalou(self, r):
            ok, saida = r
            if self.cancelado:
                return
            if not ok:
                self._etapa("instalar", "erro")
                motivos = [_t("O Android recusou este app.")]
                abis = self.info.get("abis") or []
                if abis and not any(x.startswith("x86") for x in abis) and estado_android().get("arm") != "sim":
                    motivos.append(_t("Ele é feito só para celulares ARM e a compatibilidade ARM não está instalada."))
                elif self.ja_instalado:
                    motivos.append(_t("A versão instalada pode ser de outra origem (assinatura diferente) ou mais nova que esta."))
                else:
                    motivos.append(_t("Pode ser um app que exige os serviços do Google ou um app dividido (split APK)."))
                self._erro(_t("Não foi possível instalar %1", self.info["nome"]), " ".join(motivos), saida)
                return
            self._etapa("instalar", "feito")
            self.p_barra.set_fraction(1)
            # ícone final: o que o próprio Android desenhou
            ic = ICONES_WD / f"{self.pacote}.png"
            if ic.exists():
                try:
                    self.icone_bytes = ic.read_bytes()
                    self._definir_icone()
                except OSError:
                    pass
            nome = self.info["nome"]
            self.f_titulo.set_label(_t("%1 foi atualizado", nome) if self.ja_instalado else _t("%1 foi instalado", nome))
            tem_menu = desktop_de(self.pacote).exists()
            self.f_sub.set_label(_t("Ele já está no Menu Iniciar, como os outros apps.") if tem_menu
                                 else _t("Este app não tem ícone para abrir (é um serviço ou extensão)."))
            self.b_abrir.set_visible(tem_menu)
            atalho_existe = self._atalho_existente() is not None
            if not tem_menu or atalho_existe:
                self.f_pergunta.set_visible(False)
                self.f_finais.set_visible(True)
            self.pilha.set_visible_child_name("pronto")
            if self.f_finais.get_visible():
                self.b_abrir.grab_focus()
            if not self.is_active():
                notificar(self.f_titulo.get_label(), self.f_sub.get_label())

        def _concluir_preparo(self):
            self.f_titulo.set_label(_t("O Android está pronto"))
            self.f_sub.set_label(_t("Agora é só dar dois cliques em qualquer arquivo .apk para instalar."))
            self.f_pergunta.set_visible(False)
            self.b_abrir.set_visible(False)
            self.f_finais.set_visible(True)
            self.pilha.set_visible_child_name("pronto")

        def _atalho_existente(self):
            area = _area_de_trabalho()
            if not area.is_dir():
                return None
            for f in area.glob("*.desktop"):
                try:
                    t = f.read_text(errors="replace") + "\n"
                    if f"waydroid app launch {self.pacote}\n" in t or f"simba-android-abrir {self.pacote}\n" in t:
                        return f
                except OSError:
                    pass
            return None

        def _respondeu_atalho(self, sim):
            self.f_pergunta.set_visible(False)
            self.f_finais.set_visible(True)
            if sim:
                r = subprocess.run(["atalho-area", f"waydroid.{self.pacote}"], capture_output=True, text=True)
                if r.returncode == 0:
                    self.f_sub.set_label(_t("Atalho criado na área de trabalho."))
                else:
                    self.f_sub.set_label(_t("Não foi possível criar o atalho."))
            self.b_abrir.grab_focus()

        def _abrir_app(self):
            # direto pelo lançador do Simba (o atalho pode ainda ter o Exec do Waydroid)
            subprocess.Popen(["simba-android-abrir", self.pacote], start_new_session=True,
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

        def _cancelar(self):
            self.cancelado = True
            if self.proc:
                self.proc.force_exit()
            self.close()

        def _erro(self, titulo, texto, detalhes=""):
            self.e_titulo.set_label(titulo)
            self.e_texto.set_label(texto)
            self.e_log.set_label(detalhes or "")
            self.e_det.set_visible(bool(detalhes))
            self.pilha.set_visible_child_name("erro")

    class App(Adw.Application):
        def __init__(self):
            super().__init__(application_id=APP_ID, flags=Gio.ApplicationFlags.NON_UNIQUE)

        def do_activate(self):
            Janela(self).present()

    return App().run([sys.argv[0]])


def _versao_android(sdk):
    tabela = {24: "7", 25: "7.1", 26: "8", 27: "8.1", 28: "9", 29: "10", 30: "11", 31: "12", 32: "12L",
              33: "13", 34: "14", 35: "15", 36: "16", 37: "17"}
    return tabela.get(sdk, str(sdk))


def _log_sessao():
    try:
        return subprocess.run(["journalctl", "--user", "-u", UNIDADE_SESSAO, "-n", "40", "--no-pager", "-o", "cat"],
                              capture_output=True, text=True, timeout=10).stdout
    except (OSError, subprocess.TimeoutExpired):
        return ""


def main(argv):
    if len(argv) >= 2 and argv[0] == "remover":
        return remover(argv[1], argv[2] if len(argv) > 2 else None)
    if argv and argv[0] == "info":
        print(json.dumps(apk_info.ler(argv[1]), ensure_ascii=False, indent=1))
        return 0
    if argv and argv[0] == "preparar":
        return rodar_janela(so_preparar=True)
    if not argv or argv[0] in ("-h", "--help"):
        print(__doc__.strip())
        return 0
    caminho = argv[0]
    if caminho.startswith("file://"):
        from urllib.parse import unquote, urlparse
        caminho = unquote(urlparse(caminho).path)
    caminho = os.path.abspath(caminho)
    if not os.path.isfile(caminho):
        print(f"arquivo não encontrado: {caminho}", file=sys.stderr)
        return 1
    return rodar_janela(apk=caminho)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
