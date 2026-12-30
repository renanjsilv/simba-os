"""O canto superior direito da janela fecha: jogar o mouse na ponta da tela e clicar basta.

Basta `import simba_canto` depois do GTK. O X fica no mesmo lugar; só a área clicável cresce
até a borda. Vale para todas as janelas do processo (Adw.HeaderBar, Gtk.HeaderBar, WindowControls).
"""
import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, Gtk  # noqa: E402

CSS = """
headerbar > windowhandle > box { padding-top: 0; padding-right: 0; padding-bottom: 0; }
windowcontrols.end > button.close:last-child { margin: 0; padding: 0 7px 0 5px; border-radius: 0; }
/* com duas barras no topo (ex.: aviso embaixo do cabeçalho) a folga é da caixa, não do cabeçalho */
toolbarview > .top-bar .collapse-spacing { padding-top: 0; }
toolbarview > .top-bar .collapse-spacing > headerbar:first-child { min-height: 43px; }
"""

_tela = Gdk.Display.get_default()
if _tela:
    _css = Gtk.CssProvider()
    _css.load_from_string(CSS)
    Gtk.StyleContext.add_provider_for_display(_tela, _css, Gtk.STYLE_PROVIDER_PRIORITY_APPLICATION + 1)
