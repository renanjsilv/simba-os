"""Ícone do Simba Remoto na bandeja do Simba OS (junto do Bluetooth, Agentes de IA…).

Processo à parte (`simba-remoto --bandeja`) porque o AyatanaAppIndicator usa GTK 3 e a janela é
GTK 4. Fala com o app pelas ações do GApplication no D-Bus (com.simba.Remoto) e sai sozinho
quando o app fecha."""
import json
import os
from pathlib import Path
import subprocess
import sys

import gi
gi.require_version("Gtk", "3.0")
gi.require_version("AyatanaAppIndicator3", "0.1")
from gi.repository import AyatanaAppIndicator3 as AI, Gio, GLib, Gtk  # noqa: E402

from . import inicio  # noqa: E402
from .config import CONFIG  # noqa: E402
from .sinal import formatar_codigo  # noqa: E402

APP_ID = "com.simba.Remoto"
_SIMBA_PNG = Path(__file__).with_name("simba.png")
ICONE = str(_SIMBA_PNG) if _SIMBA_PNG.is_file() else APP_ID


def _codigo():
    try:
        return json.loads((CONFIG / "config.json").read_text()).get("codigo", "")
    except (OSError, ValueError):
        return ""


class Bandeja:
    def __init__(self):
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        self.ind = AI.Indicator.new("simba-remoto", ICONE, AI.IndicatorCategory.APPLICATION_STATUS)
        self.ind.set_title("Simba Remoto")
        self.ind.set_status(AI.IndicatorStatus.ACTIVE)

        menu = Gtk.Menu()
        abrir = Gtk.MenuItem(label="Abrir Simba Remoto")
        abrir.connect("activate", lambda *_: self._acao("mostrar"))
        menu.append(abrir)
        self.item_codigo = Gtk.MenuItem(label="")
        self.item_codigo.connect("activate", self._copiar)
        menu.append(self.item_codigo)
        menu.append(Gtk.SeparatorMenuItem())
        self.item_auto = Gtk.CheckMenuItem(label="Iniciar junto com o sistema")
        self.item_auto.set_active(inicio.ligado())
        self.item_auto.connect("toggled", self._alternar_auto)
        menu.append(self.item_auto)
        sair = Gtk.MenuItem(label="Sair do Simba Remoto")
        sair.connect("activate", lambda *_: self._acao("sair"))
        menu.append(sair)
        menu.show_all()
        self.menu = menu
        self.ind.set_menu(menu)
        self.ind.set_secondary_activate_target(abrir)

        self._atualizar()
        GLib.timeout_add_seconds(5, self._atualizar)
        # o app fechou (Sair, falha): o ícone some junto
        Gio.bus_watch_name(Gio.BusType.SESSION, APP_ID, Gio.BusNameWatcherFlags.NONE,
                           None, lambda *_: Gtk.main_quit())

    def _atualizar(self):
        cod = _codigo()
        self.codigo = cod
        texto = f"Endereço: {formatar_codigo(cod)}  (copiar)" if cod else "Endereço: preparando…"
        self.item_codigo.set_label(texto)
        self.item_codigo.set_sensitive(bool(cod))
        self.ind.set_title(f"Simba Remoto — {formatar_codigo(cod)}" if cod else "Simba Remoto")
        if self.item_auto.get_active() != inicio.ligado():
            self.item_auto.handler_block_by_func(self._alternar_auto)
            self.item_auto.set_active(inicio.ligado())
            self.item_auto.handler_unblock_by_func(self._alternar_auto)
        return True

    def _copiar(self, *_):
        if self.codigo:
            try:
                subprocess.run(["wl-copy", self.codigo], timeout=3)
                subprocess.Popen(["notify-send", "-a", "Simba Remoto", "-i", ICONE,
                                  "Endereço copiado", formatar_codigo(self.codigo)])
            except (OSError, subprocess.SubprocessError):
                pass

    def _alternar_auto(self, item):
        try:
            inicio.definir(item.get_active())
        except OSError:
            pass

    def _acao(self, nome):
        try:
            self.bus.call_sync(APP_ID, "/" + APP_ID.replace(".", "/"), "org.gtk.Actions", "Activate",
                               GLib.Variant("(sava{sv})", (nome, [], {})), None,
                               Gio.DBusCallFlags.NONE, 5000, None)
        except GLib.Error:
            # app não está rodando: abre de novo
            if nome == "mostrar":
                subprocess.Popen(["simba-remoto"], start_new_session=True)
            else:
                Gtk.main_quit()


def main():
    Bandeja()
    Gtk.main()
    sys.exit(0)
