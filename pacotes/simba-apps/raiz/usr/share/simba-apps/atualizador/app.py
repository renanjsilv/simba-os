#!/usr/bin/env python3
"""Atualizações — a janela do "Atualizar tudo" do Simba OS.

Mostra o que há para atualizar e, num clique, atualiza sistema, AUR, Loja (Flatpak), Escritório
e firmware sem pedir senha (polkit com.simba.atualizar, ver raiz-atualizar). A atualização roda
num serviço do sistema; esta janela só acompanha o registro (/var/log/simba-atualizar.log), então
dá para fechá-la e abrir de novo no meio que ela retoma de onde está.
"""
import glob
import json
import os
import re
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, "/usr/share/simba-apps/idiomas")
try:
    from simba_i18n import t as _t  # noqa: E402
except Exception:  # catálogo ausente: português
    def _t(s, *a):
        for i, v in enumerate(a, 1):
            s = s.replace(f"%{i}", str(v))
        return s

import gi  # noqa: E402

gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")
from gi.repository import Adw, Gio, GLib, Gtk, Pango  # noqa: E402
import simba_canto  # noqa: E402,F401  (o canto da janela fecha)

APP_ID = "com.simba.Atualizador"
RAIZ = "/usr/share/simba-apps/atualizador/raiz-atualizar"
LOG = Path("/var/log/simba-atualizar.log")
UNIT = "simba-atualizacao"
ESTADO = Path.home() / ".local/state/simba"

# peso de cada etapa na barra de progresso (o sistema é quase todo o tempo)
PESOS = {1: 3, 2: 58, 3: 15, 4: 12, 5: 4, 6: 4, 7: 4}
ANSI = re.compile(r"\x1b\[[0-9;?]*[A-Za-z]|\x1b\][^\x07]*\x07")
RE_TOTAL = re.compile(r"^Packages? \((\d+)\)")
# linha da tabela do pacman (VerbosePkgLists): "extra/nome  antiga  nova  …"
RE_TABELA = re.compile(r"^[\w-]+/(\S+)\s+\S+\s+(\S+)\s")
CACHE_PAC = "/var/cache/pacman/pkg"
# progresso do curl (fontes do AUR): "  27  379.9M   27  103.4M    0     0  589.2k …"
RE_CURL = re.compile(r"^\s*(\d{1,3})\s+[\d.]+[kMG]?\s+\d{1,3}\s+[\d.]+[kMG]?\s+\d")
RE_DOWNLOAD = re.compile(r"^Total Download Size:\s+([\d.]+) (KiB|MiB|GiB)")
UNIDADES = {"KiB": 1024, "MiB": 1024 ** 2, "GiB": 1024 ** 3}


def bytes_recebidos():
    """Bytes recebidos por todas as interfaces (menos a lo): o pacman não mostra o download sem terminal."""
    total = 0
    try:
        for linha in Path("/proc/net/dev").read_text().splitlines()[2:]:
            nome, dados = linha.split(":", 1)
            if nome.strip() != "lo":
                total += int(dados.split()[0])
    except Exception:
        pass
    return total
RE_INSTALA = re.compile(r"^(?:\(\s*\d+/\s*\d+\)\s+)?(upgrading|installing|reinstalling|removing) ")
RE_BAIXA = re.compile(r"^\s*(\S+) downloading\.\.\.|^:: Retrieving packages|^\s*\S+\s+[\d.]+ [KMG]i?B\s")

CATEGORIAS = [
    ("sistema", "Sistema", "Programas e o próprio Simba OS", "computer-symbolic"),
    ("aur", "Programas do AUR", "Instalados pela comunidade", "package-x-generic-symbolic"),
    ("loja", "Apps da Loja", "Flatpak", "system-software-install-symbolic"),
    ("craft", "Escritório", "WordCraft, GridCraft, DeckCraft e PdfCraft", "x-office-document-symbolic"),
    ("firmware", "Firmware", "BIOS e dispositivos", "application-x-firmware-symbolic"),
]


def rodar(cmd, timeout=180):
    try:
        return subprocess.run(cmd, capture_output=True, text=True, timeout=timeout).stdout
    except Exception:
        return ""


def servico_ativo():
    try:
        return subprocess.run(["systemctl", "is-active", "-q", UNIT], timeout=10).returncode == 0
    except Exception:
        return True  # na dúvida, continua acompanhando


class Janela(Adw.ApplicationWindow):
    def __init__(self, app):
        super().__init__(application=app, title=_t("Atualizações"), default_width=560, default_height=660)
        self.toasts = Adw.ToastOverlay()
        vista = Adw.ToolbarView()
        vista.add_top_bar(Adw.HeaderBar())
        self.pilha = Gtk.Stack(transition_type=Gtk.StackTransitionType.CROSSFADE)
        vista.set_content(self.pilha)
        self.toasts.set_child(vista)
        self.set_content(self.toasts)

        self._montar_verificando()
        self._montar_resumo()
        self._montar_progresso()
        self._montar_fim()

        self.atualizando = False
        if servico_ativo():
            self._acompanhar()
        else:
            self.verificar()

    # ---------- páginas ----------
    def _pagina(self, nome, filho):
        rolagem = Gtk.ScrolledWindow(hscrollbar_policy=Gtk.PolicyType.NEVER, vexpand=True)
        clamp = Adw.Clamp(maximum_size=520, child=filho, margin_top=12, margin_bottom=24,
                          margin_start=18, margin_end=18)
        rolagem.set_child(clamp)
        self.pilha.add_named(rolagem, nome)

    def _montar_verificando(self):
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=18, valign=Gtk.Align.CENTER, vexpand=True)
        sp = Adw.Spinner(width_request=48, height_request=48, halign=Gtk.Align.CENTER) if hasattr(Adw, "Spinner") \
            else Gtk.Spinner(spinning=True, width_request=48, height_request=48, halign=Gtk.Align.CENTER)
        caixa.append(sp)
        rot = Gtk.Label(label=_t("Procurando atualizações…"), css_classes=["title-3"])
        caixa.append(rot)
        caixa.append(Gtk.Label(label=_t("Isso leva alguns segundos."), css_classes=["dim-label"]))
        self.pilha.add_named(caixa, "verificando")

    def _montar_resumo(self):
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=18)
        self.r_status = Adw.StatusPage(icon_name="software-update-available-symbolic")
        self.r_status.add_css_class("compact")
        caixa.append(self.r_status)
        self.r_grupo = Adw.PreferencesGroup()
        caixa.append(self.r_grupo)
        self.r_linhas = []
        botoes = Gtk.Box(spacing=12, halign=Gtk.Align.CENTER, margin_top=6)
        self.b_atualizar = Gtk.Button(label=_t("Atualizar agora"), css_classes=["pill", "suggested-action"])
        self.b_atualizar.connect("clicked", lambda *_: self.atualizar())
        self.b_verificar = Gtk.Button(label=_t("Verificar de novo"), css_classes=["pill"])
        self.b_verificar.connect("clicked", lambda *_: self.verificar())
        botoes.append(self.b_verificar)
        botoes.append(self.b_atualizar)
        caixa.append(botoes)
        nota = Gtk.Label(label=_t("Não precisa de senha. Antes de atualizar, o Simba cria um ponto de restauração."),
                         wrap=True, justify=Gtk.Justification.CENTER, css_classes=["dim-label", "caption"])
        caixa.append(nota)
        self._pagina("resumo", caixa)

    def _montar_progresso(self):
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14, margin_top=24)
        icone = Gtk.Image(icon_name="software-update-available-symbolic", pixel_size=72, css_classes=["dim-label"])
        caixa.append(icone)
        caixa.append(Gtk.Label(label=_t("Atualizando o Simba OS"), css_classes=["title-1"]))
        self.p_etapa = Gtk.Label(label=_t("Começando…"), css_classes=["title-4"])
        caixa.append(self.p_etapa)
        self.p_barra = Gtk.ProgressBar(margin_top=6, show_text=True)
        caixa.append(self.p_barra)
        self.p_linha = Gtk.Label(label="", ellipsize=Pango.EllipsizeMode.MIDDLE, css_classes=["dim-label", "caption"])
        caixa.append(self.p_linha)
        caixa.append(Gtk.Label(
            label=_t("Pode continuar usando o computador. Se fechar esta janela, a atualização continua."),
            wrap=True, justify=Gtk.Justification.CENTER, css_classes=["dim-label"], margin_top=8))
        self.p_detalhes = self._caixa_detalhes()
        caixa.append(self.p_detalhes)
        self._pagina("progresso", caixa)

    def _caixa_detalhes(self):
        exp = Gtk.Expander(label=_t("Detalhes"), margin_top=8)
        self.buffer = Gtk.TextBuffer()
        tv = Gtk.TextView(buffer=self.buffer, editable=False, cursor_visible=False, monospace=True,
                          wrap_mode=Gtk.WrapMode.WORD_CHAR, top_margin=8, bottom_margin=8,
                          left_margin=8, right_margin=8, css_classes=["card"])
        self.log_rolagem = Gtk.ScrolledWindow(child=tv, min_content_height=220, max_content_height=220)
        exp.set_child(self.log_rolagem)
        return exp

    def _montar_fim(self):
        caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=18)
        self.f_status = Adw.StatusPage()
        caixa.append(self.f_status)
        self.f_botoes = Gtk.Box(spacing=12, halign=Gtk.Align.CENTER)
        caixa.append(self.f_botoes)
        self.f_detalhes = Gtk.Expander(label=_t("Detalhes"))
        caixa.append(self.f_detalhes)
        self._pagina("fim", caixa)

    # ---------- verificar ----------
    def verificar(self):
        self.pilha.set_visible_child_name("verificando")

        def trabalho():
            # tudo em paralelo (o "simba-atualizar verificar" faz em fila: ~18 s contra ~4 s)
            ignoradas = {}
            try:
                ignoradas = json.loads((Path.home() / ".config/simba/atualizacoes-ignoradas.json").read_text())
            except Exception:
                pass

            def aur():
                # versões do AUR que a pessoa mandou ignorar (Configurações › Sistema) não contam
                return [x for x in rodar(["yay", "-Qua"], 90).splitlines()
                        if len(x.split()) >= 4 and ignoradas.get(x.split()[0]) != x.split()[3]]

            def firmware():
                try:
                    j = json.loads(rodar(["fwupdmgr", "get-updates", "--json", "--no-unreported-check"], 60))
                    return [f"{d.get('Name', '?')} {r.get('Version', '')}" for d in j.get("Devices", [])
                            for r in d.get("Releases", [])]
                except Exception:
                    return []

            falhou = []

            def sistema():
                # checkupdates: 0 = há, 2 = nada, 1 = erro (sem internet, espelho fora)
                try:
                    p = subprocess.run(["checkupdates", "--nocolor"], capture_output=True, text=True, timeout=120)
                except Exception:
                    p = None
                if not p or p.returncode not in (0, 2):
                    falhou.append(1)
                    return []
                return p.stdout.splitlines()

            tarefas = {
                "sistema": sistema,
                "aur": aur,
                "loja": lambda: rodar(["flatpak", "remote-ls", "--updates", "--system", "--columns=name"], 90).splitlines(),
                "craft": lambda: [x.strip() for x in rodar(["/usr/bin/simba-craft-atualizar", "--verificar"], 90).splitlines()
                                  if "→" in x],
                "firmware": firmware,
            }
            with ThreadPoolExecutor(len(tarefas)) as ex:
                futuros = {k: ex.submit(f) for k, f in tarefas.items()}
                listas = {k: [x for x in f.result() if x.strip()] for k, f in futuros.items()}
            cont = {k: len(v) for k, v in listas.items()}
            cont["total"] = sum(cont.values())
            if falhou and not cont["total"]:
                cont = {}
            GLib.idle_add(self._mostrar_resumo, cont, listas)
            # contador da barra e novidades (Configurações › Sistema) em segundo plano
            subprocess.Popen(["simba-atualizar", "verificar"], stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL, start_new_session=True)

        threading.Thread(target=trabalho, daemon=True).start()

    def _mostrar_resumo(self, cont, listas):
        for linha in self.r_linhas:
            self.r_grupo.remove(linha)
        self.r_linhas = []
        total = int(cont.get("total", 0) or 0)
        if not cont:
            self.r_status.set_title(_t("Não deu para verificar"))
            self.r_status.set_description(_t("Confira a conexão com a internet. Você ainda pode tentar atualizar."))
        elif total == 0:
            self.r_status.set_icon_name("emblem-ok-symbolic")
            self.r_status.set_title(_t("Tudo em dia"))
            self.r_status.set_description(_t("Não há atualizações agora."))
        else:
            self.r_status.set_icon_name("software-update-available-symbolic")
            self.r_status.set_title(_t("1 atualização disponível") if total == 1
                                    else _t("%1 atualizações disponíveis", total))
            self.r_status.set_description(_t("Sistema, apps e firmware num clique só."))
        for chave, titulo, sub, icone in CATEGORIAS:
            n = int(cont.get(chave, 0) or 0)
            if not n:
                continue
            itens = [x for x in listas.get(chave, []) if x.strip()]
            if itens:
                linha = Adw.ExpanderRow(title=_t(titulo), subtitle=_t(sub))
                for item in itens[:300]:
                    partes = item.split()
                    if len(partes) >= 4 and partes[2] == "->":
                        r = Adw.ActionRow(title=partes[0], subtitle=f"{partes[1]} → {partes[3]}")
                    else:
                        r = Adw.ActionRow(title=item.strip())
                    r.set_title_lines(1)
                    linha.add_row(r)
            else:
                linha = Adw.ActionRow(title=_t(titulo), subtitle=_t(sub))
            linha.add_prefix(Gtk.Image(icon_name=icone))
            linha.add_suffix(Gtk.Label(label=str(n), css_classes=["dim-label", "numeric"]))
            self.r_grupo.add(linha)
            self.r_linhas.append(linha)
        self.r_grupo.set_visible(bool(self.r_linhas))
        self.b_atualizar.set_visible(total > 0 or not cont)
        self.b_verificar.set_visible(True)
        self.pilha.set_visible_child_name("resumo")
        return False

    # ---------- atualizar ----------
    def atualizar(self):
        self.b_atualizar.set_sensitive(False)
        try:
            proc = Gio.Subprocess.new(["pkexec", RAIZ, "iniciar"],
                                      Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_MERGE)
        except GLib.Error as e:
            self._erro(e.message)
            return
        proc.communicate_utf8_async(None, None, self._iniciou)

    def _iniciou(self, proc, res):
        self.b_atualizar.set_sensitive(True)
        try:
            _ok, saida, _err = proc.communicate_utf8_finish(res)
        except GLib.Error as e:
            return self._erro(e.message)
        if proc.get_exit_status() != 0:
            # 126/127: autenticação recusada ou cancelada (ex.: fora da sessão ativa)
            return self._erro(_t("A atualização não começou.") + (f"\n{saida.strip()}" if saida.strip() else ""))
        self._acompanhar()

    def _erro(self, texto):
        self.toasts.add_toast(Adw.Toast(title=texto, timeout=6))

    def _acompanhar(self):
        self.atualizando = True
        self.pos = 0
        self.resto = ""
        self.etapa = 0
        self.total_etapas = 7
        self.pac_total = 0
        self.pac_feitos = 0
        self.pac_baixados = 0
        self.pac_lista = []
        self.baixar_bytes = 0
        self.rede_inicio = None
        self.baixado = None
        self.conferido = 0.0
        self.sub = 0.0
        self.falhas = []
        self.reiniciar = set()
        self.fim = None
        self.inativo_desde = None
        self.buffer.set_text("")
        self.p_barra.set_fraction(0)
        self.p_barra.set_text("0%")
        self.pilha.set_visible_child_name("progresso")
        GLib.timeout_add(300, self._ler_log_seguro)

    def _ler_log_seguro(self):
        # um erro aqui (ex.: systemctl sem conseguir rodar enquanto a glibc é trocada) não pode
        # parar o acompanhamento: o GLib desliga o timer se a função levanta exceção
        try:
            return self._ler_log()
        except Exception as e:
            print("atualizador: leitura do registro:", e, file=sys.stderr)
            return True

    def _ler_log(self):
        try:
            with LOG.open("rb") as f:
                f.seek(self.pos)
                novo = f.read()
                self.pos = f.tell()
        except OSError:
            novo = b""
        if novo:
            texto = self.resto + novo.decode("utf-8", "replace")
            linhas = re.split(r"\r\n|\n|\r", texto)
            self.resto = linhas.pop()
            visiveis = []
            for linha in linhas:
                linha = ANSI.sub("", linha).rstrip()
                if self._interpretar(linha):
                    visiveis.append(linha)
            if visiveis:
                fim = self.buffer.get_end_iter()
                self.buffer.insert(fim, "\n".join(visiveis) + "\n")
                adj = self.log_rolagem.get_vadjustment()
                GLib.idle_add(lambda: adj.set_value(adj.get_upper()) and False)
                ultima = next((v for v in reversed(visiveis) if v.strip()), "")
                if ultima:
                    self.p_linha.set_label(ultima.strip()[:200])
            self._progresso()
        elif self.etapa == 2 and self.rede_inicio is not None and not self.pac_feitos \
                and time.monotonic() - self.conferido > 1:
            self.conferido = time.monotonic()
            total = self.pac_total or len(self.pac_lista) or 1
            if self.baixar_bytes:
                recebido = self.baixado if self.baixado is not None else max(0, bytes_recebidos() - self.rede_inicio)
                frac = min(1.0, recebido / self.baixar_bytes)
                self.p_linha.set_label(_t("Baixando: %1 de %2 MB", int(min(recebido, self.baixar_bytes) / 2 ** 20),
                                          int(self.baixar_bytes / 2 ** 20)))
            else:
                # tudo já estava no cache, ou não deu para ler o tamanho
                frac = sum(1 for n, v in self.pac_lista
                           if glob.glob(f"{CACHE_PAC}/{glob.escape(n)}-{glob.escape(v)}-*.pkg.tar.*[!g]")) / total
            self.sub = max(self.sub, 0.45 * frac)
            self._progresso()
        if self.fim is not None:
            self._finalizar()
            return False
        # serviço caiu sem dizer @@FIM (desligou, foi morto): mostra como erro
        if not servico_ativo():
            self.inativo_desde = self.inativo_desde or time.monotonic()
            if time.monotonic() - self.inativo_desde > 3:
                self.fim = "erro"
                self._finalizar()
                return False
        return True

    def _interpretar(self, linha):
        if linha.startswith("@@ETAPA "):
            _, n, total, nome = linha.split(" ", 3)
            self.etapa, self.total_etapas, self.sub = int(n), int(total), 0.0
            self.p_etapa.set_label(_t("Etapa %1 de %2 · %3", n, total, _t(nome)))
            return False
        if linha.startswith("@@FALHOU "):
            self.falhas.append(linha[9:])
            return False
        if linha.startswith("@@REINICIAR "):
            self.reiniciar.add(linha[12:])
            return False
        if linha.startswith("@@BAIXADO "):
            self.baixado = int(linha[10:] or 0)
            return False
        if linha.startswith("@@FIM "):
            self.fim = linha[6:]
            return False
        c = RE_CURL.match(linha)
        if c or linha.lstrip().startswith(("% Total", "Dload")):
            if c:
                self.p_linha.set_label(_t("Baixando… %1%", c.group(1)))
            return False
        if self.etapa == 2:
            m = RE_TOTAL.match(linha)
            t = RE_TABELA.match(linha)
            if m:
                self.pac_total = int(m.group(1))
            elif t:
                self.pac_lista.append((t.group(1), t.group(2)))
            elif RE_DOWNLOAD.match(linha):
                d = RE_DOWNLOAD.match(linha)
                self.baixar_bytes = float(d.group(1)) * UNIDADES[d.group(2)]
            elif linha.startswith(":: Retrieving packages"):
                self.rede_inicio = bytes_recebidos()
            elif RE_INSTALA.match(linha):
                self.pac_feitos += 1
            if self.pac_feitos:
                total = self.pac_total or len(self.pac_lista) or 1
                self.sub = max(self.sub, 0.45 + 0.55 * min(1.0, self.pac_feitos / total))
        elif self.etapa and linha:
            self.sub = min(0.9, self.sub + 0.03)
        return True

    def _progresso(self):
        if not self.etapa:
            return
        total = sum(PESOS.values())
        feito = sum(PESOS.get(i, 0) for i in range(1, self.etapa)) + PESOS.get(self.etapa, 0) * self.sub
        frac = max(self.p_barra.get_fraction(), min(0.99, feito / total))
        self.p_barra.set_fraction(frac)
        self.p_barra.set_text(f"{int(frac * 100)}%")

    # ---------- terminar ----------
    def _finalizar(self):
        self.p_etapa.set_label(_t("Finalizando…"))
        self.p_linha.set_label("")

        def trabalho():
            # passos da pessoa (não do root): migrações do Simba, ganchos, ferramentas do mise
            passos = [(["simba-migrate"], "Aplicando ajustes do Simba OS"),
                      (["simba-hook", "post-update"], "Aplicando ajustes do Simba OS"),
                      (["simba-update-mise"], "Atualizando ferramentas de programação (mise)")]
            if self.fim != "erro":
                for cmd, rotulo in passos:
                    GLib.idle_add(self.p_linha.set_label, _t(rotulo))
                    saida = rodar(cmd, 900)
                    if saida.strip():
                        GLib.idle_add(self._anexar, ANSI.sub("", saida))
            # contador da barra: em segundo plano (consulta a internet e demora)
            subprocess.Popen(["simba-atualizar", "verificar"], stdout=subprocess.DEVNULL,
                             stderr=subprocess.DEVNULL, start_new_session=True)
            GLib.idle_add(self._mostrar_fim)

        threading.Thread(target=trabalho, daemon=True).start()

    def _anexar(self, texto):
        self.buffer.insert(self.buffer.get_end_iter(), texto if texto.endswith("\n") else texto + "\n")
        return False

    def _precisa_reiniciar(self):
        if self.reiniciar or (ESTADO / "reboot-required").exists():
            return True
        try:
            pid = subprocess.run(["pidof", "Simba", "simba-compositor"], capture_output=True, text=True).stdout.split()[0]
            return os.readlink(f"/proc/{pid}/exe").endswith("(deleted)")
        except Exception:
            return False

    def _mostrar_fim(self):
        self.atualizando = False
        self.p_barra.set_fraction(1)
        nao_abre = "Área de trabalho" in self.falhas    # ver raiz-atualizar: conferir-bibliotecas
        reiniciar = self.fim != "erro" and not nao_abre and self._precisa_reiniciar()
        texto = self.buffer.get_text(self.buffer.get_start_iter(), self.buffer.get_end_iter(), False)
        sem_download = "failed to retrieve some files" in texto or "failed retrieving file" in texto
        if self.fim == "erro":
            self.f_status.set_icon_name("dialog-error-symbolic")
            self.f_status.set_title(_t("A atualização não terminou"))
            desc = _t("Nada foi perdido. Veja os detalhes abaixo e tente de novo.")
            if self.falhas:
                desc = _t("Parou em: %1", ", ".join(_t(f) for f in self.falhas)) + "\n" + desc
            if sem_download:
                desc = _t("Não deu para baixar as atualizações: a internet ou os servidores estão lentos. Nada foi alterado no sistema; tente de novo mais tarde.")
            self.f_status.set_description(desc)
        elif nao_abre:
            self.f_status.set_icon_name("dialog-warning-symbolic")
            self.f_status.set_title(_t("Não reinicie ainda"))
            self.f_status.set_description(_t("A área de trabalho ainda não funciona com esta atualização. Tente de novo mais tarde; se já reiniciou, escolha o ponto de restauração anterior no menu de boot."))
        elif self.falhas:
            self.f_status.set_icon_name("dialog-warning-symbolic")
            self.f_status.set_title(_t("O sistema não foi atualizado") if "Sistema" in self.falhas
                                    else _t("Atualizado, com avisos"))
            desc = _t("Não foi possível atualizar: %1. O resto está em dia.", ", ".join(_t(f) for f in self.falhas))
            if sem_download:
                desc = _t("Não deu para baixar as atualizações do sistema: a internet ou os servidores estão lentos. Nada foi alterado no sistema; tente de novo mais tarde.")
            self.f_status.set_description(desc)
        else:
            self.f_status.set_icon_name("emblem-ok-symbolic")
            self.f_status.set_title(_t("Tudo atualizado"))
            self.f_status.set_description(
                _t("Reinicie o computador para terminar de aplicar as atualizações.") if reiniciar
                else _t("Sistema, apps e firmware estão em dia."))
        filho = self.f_botoes.get_first_child()
        while filho:
            prox = filho.get_next_sibling()
            self.f_botoes.remove(filho)
            filho = prox
        if reiniciar:
            depois = Gtk.Button(label=_t("Depois"), css_classes=["pill"])
            depois.connect("clicked", lambda *_: self._sair())
            agora = Gtk.Button(label=_t("Reiniciar agora"), css_classes=["pill", "suggested-action"])
            agora.connect("clicked", lambda *_: subprocess.Popen(["simba-system-reboot"]))
            self.f_botoes.append(depois)
            self.f_botoes.append(agora)
        else:
            if self.fim == "erro" or self.falhas:
                de_novo = Gtk.Button(label=_t("Tentar de novo"), css_classes=["pill"])
                de_novo.connect("clicked", lambda *_: self.verificar())
                self.f_botoes.append(de_novo)
            fechar = Gtk.Button(label=_t("Fechar"), css_classes=["pill", "suggested-action"])
            fechar.connect("clicked", lambda *_: self._sair())
            self.f_botoes.append(fechar)
        # o registro vai junto para a página final
        self.p_detalhes.set_child(None)
        self.f_detalhes.set_child(self.log_rolagem)
        self.f_detalhes.set_expanded(self.fim == "erro")
        self.pilha.set_visible_child_name("fim")
        app = self.get_application()
        if not self.is_active():
            n = Gio.Notification.new(self.f_status.get_title())
            n.set_body(self.f_status.get_description())
            n.set_icon(Gio.ThemedIcon.new("system-software-update"))
            app.send_notification("fim", n)
        return False

    def _sair(self):
        # recarrega a barra (QML novo) e os serviços que as atualizações pediram, como o simba-update
        for f in ESTADO.glob("restart-*-required"):
            servico = f.name[len("restart-"):-len("-required")]
            f.unlink(missing_ok=True)
            subprocess.Popen(["simba-restart-" + servico], start_new_session=True)
        subprocess.Popen(["simba-restart-shell"], start_new_session=True,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.close()


class App(Adw.Application):
    def __init__(self):
        super().__init__(application_id=APP_ID, flags=Gio.ApplicationFlags.DEFAULT_FLAGS)

    def do_activate(self):
        win = self.get_active_window() or Janela(self)
        win.present()


if __name__ == "__main__":
    sys.exit(App().run(sys.argv[:1]))
