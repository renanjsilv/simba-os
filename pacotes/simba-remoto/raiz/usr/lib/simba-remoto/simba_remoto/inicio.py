"""Iniciar o Simba Remoto junto com o sistema (Linux: ~/.config/autostart; Windows: Run do registro).

Na 1ª vez que o app abre já fica ligado (pode desligar pelo ícone da bandeja). Sem GTK aqui: a
janela GTK 4, a bandeja GTK 3 e o app do Windows importam este módulo."""
import os
from pathlib import Path
import sys

from .config import CONFIG

APP_ID = "com.simba.Remoto"
DECIDIDO = CONFIG / "autostart-decidido"
AUTOSTART = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config")) / "autostart" / f"{APP_ID}.desktop"
ENTRADA = """[Desktop Entry]
Type=Application
Name=Simba Remoto
Comment=Deixa este computador pronto para receber acesso remoto
Exec=simba-remoto --segundo-plano
Icon=com.simba.Remoto
NoDisplay=true
X-GNOME-Autostart-enabled=true
"""
CHAVE_RUN = r"Software\Microsoft\Windows\CurrentVersion\Run"


def _comando_windows():
    exe = sys.executable if getattr(sys, "frozen", False) else f'{sys.executable}" "{sys.argv[0]}'
    return f'"{exe}" --segundo-plano'


def ligado():
    if sys.platform == "win32":
        import winreg
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, CHAVE_RUN) as k:
                winreg.QueryValueEx(k, "Simba Remoto")
            return True
        except OSError:
            return False
    return AUTOSTART.exists()


def definir(ligar):
    if sys.platform == "win32":
        import winreg
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, CHAVE_RUN, 0, winreg.KEY_SET_VALUE) as k:
            if ligar:
                winreg.SetValueEx(k, "Simba Remoto", 0, winreg.REG_SZ, _comando_windows())
            else:
                try:
                    winreg.DeleteValue(k, "Simba Remoto")
                except OSError:
                    pass
    elif ligar:
        AUTOSTART.parent.mkdir(parents=True, exist_ok=True)
        AUTOSTART.write_text(ENTRADA)
    else:
        AUTOSTART.unlink(missing_ok=True)
    CONFIG.mkdir(parents=True, exist_ok=True)
    DECIDIDO.write_text("1")


def padrao():
    if not DECIDIDO.exists():
        try:
            definir(True)
        except OSError:
            pass
