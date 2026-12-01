#!/usr/bin/env python3
"""Testes do Android na Loja do Simba — sem Android, sem Hyprland, sem notificações de verdade.

Isolamento (o revisor pegou a suíte anterior mudando o tamanho das janelas no Hyprland ao vivo):
  - PATH começa numa pasta de comandos FALSOS (hyprctl, adb, waydroid, notify-send, gdbus, gio,
    xdg-user-dir, systemctl, pkexec, sudo, gtk-launch). Eles só registram a chamada e falham;
    nada de verdade é executado mesmo que um teste esqueça um dublê. O último teste confere o
    registro: nenhuma chamada a hyprctl "dispatch" pode ter escapado sem dublê.
  - XDG_STATE_HOME / XDG_DATA_HOME / XDG_RUNTIME_DIR temporários.
  - Dublês com unittest.mock.patch, desfeitos ao fim de cada teste (nada vaza entre testes).

Roda com: python3 -I testes/android/test_integracao.py
"""
import json
import os
import stat
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

RAIZ = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr/share/simba-apps"
sys.path.insert(0, str(RAIZ / "apk"))

_TMP = Path(tempfile.mkdtemp(prefix="simba-teste-android-"))
os.environ["XDG_STATE_HOME"] = str(_TMP / "estado")
os.environ["XDG_DATA_HOME"] = str(_TMP / "dados")
os.environ["XDG_RUNTIME_DIR"] = str(_TMP / "run")
(_TMP / "run").mkdir()

# comandos falsos: registram e falham
BIN = _TMP / "bin"
BIN.mkdir()
REGISTRO = _TMP / "chamadas.log"
FALSO = f'#!/bin/sh\necho "$(basename "$0") $*" >> "{REGISTRO}"\nexit 1\n'
for nome in ("hyprctl", "adb", "waydroid", "notify-send", "gdbus", "gio", "xdg-user-dir",
             "systemctl", "pkexec", "sudo", "gtk-launch", "simba-android-abrir"):
    p = BIN / nome
    p.write_text(FALSO)
    p.chmod(p.stat().st_mode | stat.S_IEXEC)
os.environ["PATH"] = f"{BIN}:{os.environ.get('PATH', '/usr/bin')}"

import janelas  # noqa: E402
import play  # noqa: E402

LAUNCHER = "com.android.launcher3/.uioverrides.QuickstepLauncher"


class FakeAdb:
    """adb falso: respostas por prefixo de comando (valor ou função); registra tudo."""

    def __init__(self, respostas=None):
        self.alvo = "10.0.0.2:5555"
        self.respostas = respostas or {}
        self.cmds = []
        self.taps = []

    def conectar(self):
        return True

    def sh(self, *cmd, timeout=30):
        chave = " ".join(cmd)
        self.cmds.append(chave)
        if cmd[:2] == ("input", "tap"):
            self.taps.append((cmd[2], cmd[3]))
            return ""
        for prefixo, valor in self.respostas.items():
            if chave.startswith(prefixo):
                return valor(chave) if callable(valor) else valor
        return ""


class Base(unittest.TestCase):
    """Estado zerado e dublês comuns, todos desfeitos no fim do teste."""

    def setUp(self):
        janelas.PASTA.mkdir(parents=True, exist_ok=True)
        for f in janelas.PASTA.glob("*"):
            if f.is_file():
                f.unlink()
        janelas._faxina["t"] = 0
        janelas._home.update(v=None, t=0)
        janelas.vigiar_tela_unica.__defaults__[0].update(t=0, vezes=0)
        self.modos = []
        self.patch(janelas, "definir_modo_waydroid", lambda v: self.modos.append(v) or True)
        self.patch(play, "modo", lambda v: self.modos.append(v) or True)
        self.patch(janelas, "descongelar", lambda: None)
        self.patch(play, "descongelar", lambda: None)
        self.patch(janelas, "publicar_tamanho", lambda a=None: None)
        self.patch(janelas, "aplicar_todas", lambda forcar_posicao=False: None)
        self.patch(janelas, "_disp", lambda cmd: None)
        self.patch(time, "sleep", lambda s: None)
        self.patch(play, "pronto", lambda adb, espera=120: True)
        self.patch(play, "legado_fechar", lambda: None)
        self.janelas = []   # janelas Android "abertas" no Hyprland falso
        self.patch(janelas, "janelas_android", lambda estrito=False: list(self.janelas))
        self.patch(janelas, "topo", lambda adb: None)

    def patch(self, alvo, nome, valor):
        p = mock.patch.object(alvo, nome, valor)
        p.start()
        self.addCleanup(p.stop)


# ======================================================================== atalhos

class Atalhos(Base):
    def setUp(self):
        super().setUp()
        self.pasta = Path(tempfile.mkdtemp(prefix="atalho-", dir=_TMP))

    def _keyfile(self, f):
        from gi.repository import GLib
        k = GLib.KeyFile()
        k.load_from_file(str(f), GLib.KeyFileFlags.KEEP_TRANSLATIONS)   # não pode dar GLib.Error
        return k

    def test_acao_com_traducao_nao_corrompe(self):
        f = self.pasta / "waydroid.com.pou.desktop"
        f.write_text("[Desktop Entry]\nType=Application\nName=Pou\nName[pt_BR]=Pou\n"
                     "Exec=waydroid app launch com.pou\nActions=app-settings;\n\n"
                     "[Desktop Action app-settings]\nName=App Settings\nName[pt_BR]=Configurações do app\n"
                     "Exec=waydroid app intent android.settings.APPLICATION_DETAILS_SETTINGS package:com.pou\n")
        self.assertTrue(janelas.corrigir_atalho(f))
        k = self._keyfile(f)
        self.assertEqual(k.get_string("Desktop Entry", "Exec"), "simba-android-abrir com.pou")
        self.assertEqual(k.get_locale_string("Desktop Entry", "Name", "pt_BR"), "Pou")
        self.assertFalse(k.has_group("Desktop Action app-settings"))
        self.assertNotIn("app intent", f.read_text())
        from gi.repository import Gio
        self.assertIsNotNone(Gio.DesktopAppInfo.new_from_filename(str(f)))

    def test_repara_arquivo_ja_corrompido(self):
        f = self.pasta / "waydroid.com.pou.desktop"
        f.write_text("[Desktop Entry]\nType=Application\nName=Pou\nName[pt_BR]=Pou\n"
                     "Exec=waydroid app launch com.pou\nX-Purism-FormFactor=Workstation;Mobile;\n"
                     "[pt_BR]=Configurações do app\n"
                     "Exec=waydroid app intent android.settings.APPLICATION_DETAILS_SETTINGS package:com.pou\n")
        self.assertTrue(janelas.corrigir_atalho(f))
        k = self._keyfile(f)
        self.assertEqual(k.get_string("Desktop Entry", "Exec"), "simba-android-abrir com.pou")
        self.assertNotIn("\n[pt_BR]=", f.read_text())

    def test_nao_mexe_em_atalho_de_outro_app(self):
        f = self.pasta / "firefox.desktop"
        original = "[Desktop Entry]\nType=Application\nName=Firefox\nExec=firefox %u\n"
        f.write_text(original)
        self.assertFalse(janelas.corrigir_atalho(f))
        self.assertEqual(f.read_text(), original)

    def test_migra_copia_da_area_de_trabalho(self):
        area = self.pasta / "Area"
        area.mkdir()
        copia = area / "waydroid.com.pou.desktop"
        copia.write_text("[Desktop Entry]\nType=Application\nName=Pou\nExec=waydroid app launch com.pou\n")
        outro = area / "notas.desktop"
        outro.write_text("[Desktop Entry]\nType=Application\nName=Notas\nExec=notas\n")
        self.patch(janelas, "_area_dir", [area])
        self.patch(janelas, "APPS", self.pasta / "nao-existe")
        janelas.esconder_sistema({"mtime": None, "area": None})
        self.assertEqual(self._keyfile(copia).get_string("Desktop Entry", "Exec"), "simba-android-abrir com.pou")
        self.assertTrue(os.access(copia, os.X_OK))
        self.assertIn("Exec=notas", outro.read_text())

    def test_apps_de_sistema_saem_do_menu_e_play_fica(self):
        apps = self.pasta / "apps"
        apps.mkdir()
        (apps / "waydroid.com.android.settings.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=Configurações\nExec=waydroid app launch com.android.settings\n")
        (apps / "waydroid.com.android.vending.desktop").write_text(
            "[Desktop Entry]\nType=Application\nName=Play Store\nExec=waydroid app launch com.android.vending\n")
        self.patch(janelas, "APPS", apps)
        self.patch(janelas, "_area_dir", [self.pasta / "sem-area"])
        janelas.esconder_sistema({"mtime": None, "area": None})
        self.assertIn("NoDisplay=true", (apps / "waydroid.com.android.settings.desktop").read_text())
        play_txt = (apps / "waydroid.com.android.vending.desktop").read_text()
        self.assertNotIn("NoDisplay=true", play_txt)
        self.assertIn("simba-android-abrir com.android.vending", play_txt)


# ======================================================================== tela da Play

PLAY_XML = ('<?xml version="1.0"?><hierarchy rotation="0">'
            '<node package="com.whatsapp" text="Instalar" clickable="true" enabled="true" bounds="[0,0][100,100]"/>'
            '<node package="com.android.vending" text="{texto}" clickable="true" enabled="true" '
            'bounds="[10,10][110,110]"/></hierarchy>')


class TelaPlay(Base):
    def test_tela_so_da_play(self):
        adb = FakeAdb({"uiautomator dump": "", "cat ": PLAY_XML.format(texto="Instalar")})
        elems = play.tela(adb)
        self.assertEqual([e["centro"] for e in elems], [(60, 60)])

    def test_tocar_so_com_play_na_frente(self):
        adb = FakeAdb()
        play.esconder(True)
        self.patch(janelas, "topo", lambda a: "com.whatsapp/.Main")
        self.assertFalse(play.tocar(adb, {"centro": (50, 50)}))
        self.patch(janelas, "topo", lambda a: "com.android.vending/.AssetBrowserActivity")
        self.assertTrue(play.tocar(adb, {"centro": (50, 50)}))
        self.assertEqual(adb.taps, [("50", "50")])

    def test_sem_play_oculta_nao_toca(self):
        adb = FakeAdb()
        self.patch(janelas, "topo", lambda a: "com.android.vending/.AssetBrowserActivity")
        self.assertFalse(play.tocar(adb, {"centro": (50, 50)}))   # a pessoa abriu um app: a tela é dela
        self.assertEqual(adb.taps, [])


# ======================================================================== instalar

class Instalar(Base):
    def setUp(self):
        super().setUp()
        self.patch(play, "conta", lambda adb=None, estrito=False: "pessoa@exemplo.com")
        self.patch(play, "mostrar_janela", lambda espera=6: True)
        self.patch(janelas, "topo", lambda a: "com.android.vending/.AssetBrowserActivity")
        self.progresso = []

    def _instalar(self, adb, **k):
        self.patch(play, "Adb", lambda: adb)
        return play.instalar("com.exemplo.app", lambda f, t: self.progresso.append(t), **k)

    def test_finally_limpa_estado_mesmo_com_erro(self):
        def quebrado(valor):
            raise RuntimeError("prop set travou")
        self.patch(play, "modo", quebrado)
        adb = FakeAdb({"am start": "Starting: Intent"})
        with self.assertRaises(RuntimeError):
            self._instalar(adb, limite=5)
        self.assertFalse(play.OCULTO.exists())
        self.assertTrue(janelas.trava_livre())
        self.assertFalse(janelas.DONO.exists())

    def test_espera_app_minimizado_e_avisa(self):
        seq = [[{"class": "Waydroid", "workspace": {"name": "special:minimizadas"}}]]
        self.patch(janelas, "janelas_android", lambda estrito=False: seq.pop(0) if seq else [])
        adb = FakeAdb({"pm path": lambda c: "package:/x" if self.progresso.count("Instalado") else ""})
        cancelar = iter([False, True])
        ok, det = self._instalar(adb, cancelado=lambda: next(cancelar, True), limite=5)
        self.assertIn("Feche o app Android minimizado para instalar…", self.progresso)
        self.assertEqual(det, "cancelado")

    def test_watchdog_mostra_play_e_nao_fecha_janela(self):
        self.patch(play, "SEM_RECONHECER", -1)
        fechou = []
        self.patch(play, "fechar_janelas", lambda espera=8: fechou.append(True))
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "", "cat ": "<hierarchy/>"})
        ok, det = self._instalar(adb, limite=60)
        self.assertEqual((ok, det), (False, "play-visivel"))
        self.assertFalse(play.OCULTO.exists())   # a Play aparece para a pessoa
        self.assertEqual(fechou, [])             # e não é fechada no finally
        self.assertTrue(janelas.trava_livre())

    def test_pessoa_abre_app_depois_do_toque_segue_so_acompanhando(self):
        tocado = []
        instal = {"n": 0}

        def pm_path(_):
            instal["n"] += 1
            return "package:/data/app/x" if instal["n"] > 4 else ""

        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "",
                       "cat ": PLAY_XML.format(texto="Instalar"), "pm path": pm_path,
                       "dumpsys package installer": ""})
        orig_tocar = play.tocar

        def tocar(a, e):
            r = orig_tocar(a, e)
            tocado.append(r)
            janelas.pedir_vez()   # a pessoa abriu um app logo depois do toque
            return r
        self.patch(play, "tocar", tocar)
        fechou = []
        self.patch(play, "fechar_janelas", lambda espera=8: fechou.append(True))
        ok, det = self._instalar(adb, limite=60)
        self.assertEqual(tocado, [True])          # um toque só, no "Instalar" da Play
        self.assertTrue(ok)
        self.assertEqual(len(adb.taps), 1)        # depois do pedido, nunca mais toca
        self.assertTrue(janelas.trava_livre())    # a trava foi para quem abriu o app
        self.assertFalse(play.OCULTO.exists())

    def test_antes_do_toque_nao_aceita_permissoes(self):
        xml = ('<hierarchy><node package="com.android.vending" text="Aceitar" clickable="true" enabled="true" '
               'bounds="[0,0][10,10]"/></hierarchy>')
        self.patch(play, "SEM_RECONHECER", 0.0001)
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "", "cat ": xml})
        self._instalar(adb, limite=60)
        self.assertEqual(adb.taps, [])            # "Aceitar" sem ser dos Termos da Play: não toca

    def test_antes_do_toque_aceita_termos_da_play(self):
        xml = ('<hierarchy><node package="com.android.vending" text="Termos de Serviço do Google Play" '
               'clickable="false" enabled="true" bounds="[0,0][10,10]"/>'
               '<node package="com.android.vending" text="Aceitar" clickable="true" enabled="true" '
               'bounds="[0,20][10,30]"/></hierarchy>')
        self.patch(play, "SEM_RECONHECER", 0.0001)
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "", "cat ": xml})
        self._instalar(adb, limite=60)
        self.assertIn(("5", "25"), adb.taps)


# ======================================================================== abrir um app

class Lancar(Base):
    def setUp(self):
        super().setUp()
        self.patch(play, "_sessao", lambda: True)
        self.patch(play, "nome_app", lambda pkg: "Pou")
        self.mostrou = []
        self.patch(play, "mostrar_janela", lambda espera=6: self.mostrou.append(True) or True)
        self.patch(janelas, "imersao", lambda adb: None)
        self.avisos = []
        aviso = self

        class Aviso:
            def mostrar(self, titulo, corpo="", urgente=False):
                aviso.avisos.append((titulo, corpo, urgente))

            def fechar(self):
                aviso.avisos.append("fechado")
        self.Aviso = Aviso

    def test_app_sobe_antes_da_janela(self):
        ordem = []
        adb = FakeAdb({"cmd package resolve-activity": "priority=0\ncom.pou/.Main\n",
                       "am start": lambda c: ordem.append("am") or "Starting: Intent"})
        self.patch(play, "Adb", lambda: adb)
        self.patch(play, "modo", lambda v: ordem.append(v) or True)
        play.esconder(True)   # sobra de uma instalação: o app não pode nascer escondido
        self.assertTrue(play.lancar("com.pou", self.Aviso()))
        self.assertEqual(ordem, ["am", "Waydroid"])
        self.assertTrue(any("-n com.pou/.Main" in c for c in adb.cmds))
        self.assertFalse(play.OCULTO.exists())
        self.assertTrue(janelas.trava_livre())
        self.assertEqual(self.avisos, ["fechado"])

    def test_android_sem_resposta_nao_diz_desinstalado(self):
        adb = FakeAdb({"cmd package resolve-activity": None})
        self.patch(play, "Adb", lambda: adb)
        self.assertFalse(play.lancar("com.pou", self.Aviso()))
        self.assertEqual(self.avisos[-1][1], "O Android não respondeu. Tente de novo.")
        self.assertTrue(self.avisos[-1][2])

    def test_app_desinstalado(self):
        adb = FakeAdb({"cmd package resolve-activity": "No activity found\n"})
        self.patch(play, "Adb", lambda: adb)
        self.assertFalse(play.lancar("com.pou", self.Aviso()))
        self.assertEqual(self.avisos[-1][1], "Este app não está mais instalado no Android.")

    def test_duplo_clique_abre_uma_vez(self):
        import fcntl
        run = Path(os.environ["XDG_RUNTIME_DIR"]) / "simba-android"
        run.mkdir(parents=True, exist_ok=True)
        f = open(run / "abrir-com.pou.lock", "a+")
        fcntl.flock(f, fcntl.LOCK_EX)
        try:
            adb = FakeAdb()
            self.patch(play, "Adb", lambda: adb)
            self.assertTrue(play.lancar("com.pou", self.Aviso()))
            self.assertEqual(adb.cmds, [])   # o primeiro clique é quem abre
        finally:
            f.close()

    def test_pacote_invalido(self):
        self.assertFalse(play.lancar("rm -rf /", self.Aviso()))


# ======================================================================== login

class Entrar(Base):
    def setUp(self):
        super().setUp()
        self.patch(play, "janela_ativa", lambda: ("0xloja", False))
        self.patch(play, "devolver_foco", lambda e: self.foco.append(e))
        self.patch(play, "mostrar_janela", lambda espera=6: True)
        self.patch(janelas, "gravar_modo", lambda m: self.gravados.append(m))
        self.foco, self.gravados = [], []

    def test_login_concluido_fecha_e_devolve_foco(self):
        contas = iter([None, None, "pessoa@exemplo.com"])
        self.patch(play, "conta", lambda adb=None, estrito=False: next(contas, "pessoa@exemplo.com"))
        adb = FakeAdb({"am start": "Starting: Intent"})
        self.patch(play, "Adb", lambda: adb)
        self.patch(janelas, "modo", lambda: {"orientacao": "retrato", "max": False})

        def modo(v):
            self.modos.append(v)
            self.janelas = [{"class": "Waydroid"}] if v == "Waydroid" else []
            return True
        self.patch(play, "modo", modo)
        self.patch(janelas, "definir_modo_waydroid", modo)
        avisos = []
        self.assertEqual(play.entrar(aviso=avisos.append), "pessoa@exemplo.com")
        self.assertEqual(avisos, ["login"])
        self.assertEqual(self.modos, ["Waydroid", "none"])      # abriu só o login e fechou sozinho
        self.assertEqual(self.foco, ["0xloja"])                  # foco de volta à Loja
        self.assertFalse(janelas.ANTES.exists())
        self.assertFalse(janelas.LOGIN_ANDROID.exists())
        self.assertIn({"orientacao": "retrato", "max": False}, self.gravados)
        self.assertTrue(any(c.startswith("ime enable") for c in adb.cmds))
        self.assertTrue(any(c.startswith("ime set") for c in adb.cmds))
        self.assertTrue(janelas.trava_livre())

    def test_ja_tem_conta_nao_abre_nada(self):
        self.patch(play, "conta", lambda adb=None, estrito=False: "pessoa@exemplo.com")
        adb = FakeAdb()
        self.patch(play, "Adb", lambda: adb)
        self.assertEqual(play.entrar(), "pessoa@exemplo.com")
        self.assertEqual(self.modos, [])

    def test_android_fora_levanta_android(self):
        self.patch(play, "pronto", lambda adb, espera=120: False)
        self.patch(play, "Adb", lambda: FakeAdb())
        with self.assertRaises(play.ErroPlay) as c:
            play.entrar()
        self.assertEqual(str(c.exception), "android")


# ======================================================================== vigia e trava

class Vigia(Base):
    def _vigiar(self, top, home=LAUNCHER, vezes=2):
        self.patch(janelas, "topo", lambda a: top)
        janelas._home.update(v=home, t=10 ** 12)
        for _ in range(vezes):
            janelas.vigiar_tela_unica.__defaults__[0]["t"] = 0
            janelas.vigiar_tela_unica(FakeAdb(), [{"class": "Waydroid"}])

    def test_tela_inicial_fecha_na_segunda_leitura(self):
        self._vigiar(LAUNCHER, vezes=1)
        self.assertEqual(self.modos, [])       # um relance (app trocando de tarefa) não fecha
        self._vigiar(LAUNCHER, vezes=1)
        self.assertEqual(self.modos, ["none"])

    def test_tela_inicial_do_simba_fecha(self):
        self._vigiar("com.simba.inicio/.Inicio", home="com.simba.inicio/.Inicio")
        self.assertEqual(self.modos, ["none"])

    def test_launcher_instalado_pela_pessoa(self):
        self._vigiar("app.lawnchair/.LawnchairLauncher", home="app.lawnchair/.LawnchairLauncher")
        self.assertEqual(self.modos, ["none"])

    def test_casca_entre_dois_apps_nao_acumula(self):
        self._vigiar(LAUNCHER, vezes=1)
        self._vigiar("com.pou/.Main", vezes=1)
        self._vigiar(LAUNCHER, vezes=1)
        self.assertEqual(self.modos, [])

    def test_topo_desconhecido_nao_fecha(self):
        self._vigiar(None)
        self.assertEqual(self.modos, [])

    def test_app_na_frente_nao_fecha(self):
        self._vigiar("com.instagram.lite/.MainActivity")
        self.assertEqual(self.modos, [])

    def test_home_ambigua_nao_fecha_compartilhar(self):
        self._vigiar("android/com.android.internal.app.ChooserActivity",
                     home="android/com.android.internal.app.ResolverActivity")
        self.assertEqual(self.modos, [])

    def test_trava_segurada_nao_fecha(self):
        t = janelas.Trava("abrir com.pou")
        self.assertTrue(t.tentar())
        try:
            self._vigiar(LAUNCHER, vezes=3)
            self.assertEqual(self.modos, [])   # app abrindo: o dono cuida da janela
        finally:
            t.soltar()
        self._vigiar(LAUNCHER)
        self.assertEqual(self.modos, ["none"])

    def test_e_casca_abreviada_ou_completa(self):
        janelas._home.update(v="com.exemplo.home/.Casa", t=10 ** 12)
        self.assertTrue(janelas.e_casca(FakeAdb(), "com.exemplo.home/com.exemplo.home.Casa"))
        self.assertFalse(janelas.e_casca(FakeAdb(), "com.exemplo.home/.Configuracoes"))


class Trava(Base):
    def test_abrir_pede_a_vez_e_dono_ve_o_pedido(self):
        dono = janelas.Trava("instalar")
        self.assertTrue(dono.tentar())
        try:
            outro = janelas.Trava("abrir")
            self.assertFalse(outro.esperar(limite=0.0001, furar=True))
            self.assertFalse(janelas.PEDIDO.exists())   # desistiu: retira o pedido
            janelas.pedir_vez()
            self.assertTrue(janelas.pedido())
        finally:
            dono.soltar()
        self.assertTrue(janelas.trava_livre())


# ======================================================================== faxina (dono morto)

class Faxina(Base):
    def _login_abandonado(self):
        janelas.ANTES.write_text(json.dumps({"orientacao": "retrato", "max": False}))
        janelas.LOGIN_ANDROID.write_text("0")
        self.patch(janelas, "gravar_modo", lambda m: None)

    def test_instalacao_escondida_abandonada_fecha(self):
        play.OCULTO.write_text("0")
        janelas.DONO.write_text(json.dumps({"pid": 999999}))
        self.janelas = [{"class": "Waydroid"}]
        self.assertTrue(janelas.faxina(FakeAdb()))
        self.assertIn("none", self.modos)
        self.assertFalse(play.OCULTO.exists())
        self.assertFalse(janelas.DONO.exists())

    def test_login_abandonado_com_app_da_pessoa_nao_fecha(self):
        self._login_abandonado()
        self.janelas = [{"class": "Waydroid"}]
        self.patch(janelas, "topo", lambda a: "com.pou/.Main")
        janelas.faxina(FakeAdb())
        self.assertEqual(self.modos, [])                 # o app da pessoa continua aberto
        self.assertTrue(janelas.ANTES.exists())          # restaura depois
        self.assertFalse(janelas.LOGIN_ANDROID.exists())  # teclado/barras já voltaram

    def test_login_abandonado_com_janela_do_login_fecha(self):
        self._login_abandonado()
        self.janelas = [{"class": "Waydroid"}]
        self.patch(janelas, "topo", lambda a: "com.google.android.gms/.auth.uiflows.minutemaid.MinuteMaidActivity")

        def fechar(v):
            self.modos.append(v)
            self.janelas = []
            return True
        self.patch(janelas, "definir_modo_waydroid", fechar)
        janelas.faxina(FakeAdb())
        self.assertEqual(self.modos, ["none"])
        self.assertFalse(janelas.ANTES.exists())

    def test_hyprctl_falhando_nao_fecha(self):
        self._login_abandonado()
        self.patch(janelas, "janelas_android", lambda estrito=False: None)
        janelas.faxina(FakeAdb())
        self.assertEqual(self.modos, [])
        self.assertTrue(janelas.ANTES.exists())

    def test_dono_vivo_nao_mexe(self):
        play.OCULTO.write_text("0")
        t = janelas.Trava("instalar")
        self.assertTrue(t.tentar())
        try:
            self.assertFalse(janelas.faxina(FakeAdb()))
            self.assertTrue(play.OCULTO.exists())
            self.assertEqual(self.modos, [])
        finally:
            t.soltar()


# ======================================================================== ✕ da janela

class Fechar(Base):
    def test_x_no_login_nao_mata_gms(self):
        adb = FakeAdb()
        self.patch(janelas, "Adb", lambda: adb)
        self.patch(janelas, "topo", lambda a: "com.google.android.gms/.auth.Login")
        self.janelas = [{"class": "Waydroid", "address": "0x1"}]
        janelas.fechar("Waydroid")
        self.assertFalse(any("force-stop" in c for c in adb.cmds))
        self.assertIn("none", self.modos)


# ======================================================================== adb

class AdbOffline(Base):
    def test_offline_reconecta_com_disconnect(self):
        import subprocess
        estado = {"v": "offline"}
        feitos = []

        def run(argv, timeout=20):
            feitos.append(" ".join(argv))
            if argv[:2] == ["waydroid", "status"]:
                return subprocess.CompletedProcess(argv, 0, "IP address:\t10.0.0.2\n", "")
            if argv[1:2] == ["connect"]:
                return subprocess.CompletedProcess(argv, 0, "already connected to 10.0.0.2:5555\n", "")
            if argv[1:2] == ["disconnect"]:
                estado["v"] = "device"
                return subprocess.CompletedProcess(argv, 0, "disconnected\n", "")
            if argv[-1] == "get-state":
                ok = estado["v"] == "device"
                return subprocess.CompletedProcess(argv, 0 if ok else 1, "device\n" if ok else "",
                                                   "" if ok else "error: device offline")
            return None
        self.patch(janelas, "_run", run)
        self.assertTrue(janelas.Adb().conectar())
        self.assertIn("adb disconnect 10.0.0.2:5555", feitos)


    def test_lento_nao_desconecta(self):
        import subprocess
        feitos = []

        def run(argv, timeout=20):
            feitos.append(" ".join(argv))
            if argv[:2] == ["waydroid", "status"]:
                return subprocess.CompletedProcess(argv, 0, "IP address:\t10.0.0.2\n", "")
            if argv[1:2] == ["connect"]:
                return subprocess.CompletedProcess(argv, 0, "already connected to 10.0.0.2:5555\n", "")
            return None   # get-state esgotou o tempo (Android lento)
        self.patch(janelas, "_run", run)
        self.assertFalse(janelas.Adb().conectar())
        self.assertFalse([c for c in feitos if "disconnect" in c])   # não derruba os outros processos

    def test_voltar_usa_endereco_guardado(self):
        import subprocess
        feitos = []
        janelas.ALVO.write_text("10.0.0.2:5555")
        self.patch(janelas, "_run", lambda argv, timeout=20: feitos.append(argv) or
                   subprocess.CompletedProcess(argv, 0, "", ""))
        self.assertTrue(janelas.voltar())
        self.assertEqual(feitos, [["adb", "-s", "10.0.0.2:5555", "shell", "input", "keyevent", "4"]])


# ======================================================================== tela inicial preta

RECENTS_ANTIGO = ("  * Recent #0: Task{6cdde62 #125 type=standard A=10089:com.android.vending}\n"
                  "  * Recent #1: Task{efb860e #122 type=home I=com.android.launcher3/.uioverrides.QuickstepLauncher}\n"
                  "  * Recent #3: Task{e2163dd #2 type=home A=1000:com.android.settings.FallbackHome}\n")
RECENTS_NOVO = ("  * Recent #0: Task{1 #130 type=home A=10150:com.simba.inicio}\n"
                "  * Recent #2: Task{efb860e #122 type=home I=com.android.launcher3/.uioverrides.QuickstepLauncher}\n")


class TelaInicial(Base):
    def setUp(self):
        super().setUp()
        janelas._home.update(v=janelas.INICIO, t=10 ** 12)
        self.installs = []
        self.patch(janelas, "_run", lambda argv, timeout=20: self.installs.append(argv) or None)

    def _adb(self, recents, versao="versionCode=1 minSdk=30"):
        return FakeAdb({"dumpsys package com.simba.inicio": versao, "dumpsys activity recents": recents})

    def test_troca_tarefa_home_antiga_sem_janela(self):
        adb = self._adb(RECENTS_ANTIGO)
        self.assertTrue(janelas.garantir_inicio(adb))
        self.assertIn("am force-stop com.android.launcher3", adb.cmds)
        self.assertTrue(any(c.startswith("am start") and "category.HOME" in c for c in adb.cmds))
        self.assertFalse([c for c in adb.cmds if "force-stop com.android.settings" in c])   # FallbackHome fica

    def test_com_janela_aberta_nao_mexe_na_pilha(self):
        self.janelas = [{"class": "Waydroid"}]
        adb = self._adb(RECENTS_ANTIGO)
        self.assertFalse(janelas.garantir_inicio(adb))   # tenta de novo depois
        self.assertFalse([c for c in adb.cmds if c.startswith(("am start", "am force-stop"))])

    def test_ja_certa_nao_faz_nada(self):
        adb = self._adb(RECENTS_NOVO)
        self.assertTrue(janelas.garantir_inicio(adb))
        self.assertFalse([c for c in adb.cmds if c.startswith(("am ", "cmd package set-home"))])
        self.assertEqual(self.installs, [])

    def test_versao_antiga_reinstala(self):
        adb = self._adb(RECENTS_NOVO, versao="versionCode=0")
        janelas.garantir_inicio(adb)
        self.assertTrue(any(a[3:4] == ["install"] for a in self.installs))

    def test_inicio_respeita_a_trava(self):
        janelas._inicio.update(ok=False, t=0, falhas=0)
        self.patch(janelas, "ip_android", lambda: "10.0.0.2")
        chamou = []
        self.patch(janelas, "garantir_inicio", lambda adb: chamou.append(True) or True)
        t = janelas.Trava("abrir com.pou")
        self.assertTrue(t.tentar())
        try:
            janelas.inicio(FakeAdb({"getprop sys.boot_completed": "1"}))
            self.assertEqual(chamou, [])   # um app abrindo: não troca a HOME agora
        finally:
            t.soltar()
        janelas._inicio["t"] = 0
        janelas.inicio(FakeAdb({"getprop sys.boot_completed": "1"}))
        self.assertEqual(chamou, [True])
        self.assertTrue(janelas._inicio["ok"])


class Tarefas(Base):
    def test_app_e_play_abrem_por_cima_da_tela_inicial(self):
        src = (RAIZ / "apk/play.py").read_text()
        import re
        starts = re.findall(r'adb\.sh\("am", "start",[^)]*\)', src, re.S)
        self.assertTrue(starts)
        for s in starts:
            self.assertTrue("TAREFA_NA_HOME" in s or "0x10204000" in s, s)


# ======================================================================== orientação por app

class Orientacao(Base):
    def setUp(self):
        super().setUp()
        self.lidos = []
        self.ori = {"com.jogo": "paisagem", "com.chat": "retrato", "com.calc": "livre"}
        for pkg in self.ori:
            d = janelas.DADOS_ANDROID / f"~~x==/{pkg}-y==" / "base.apk"
            d.parent.mkdir(parents=True, exist_ok=True)
            d.write_bytes(b"apk")
        self.patch(janelas, "_orientacao_apk",
                   lambda c: self.lidos.append(c) or self.ori[Path(c).parent.name.split("-")[0]])
        self.patch(janelas, "gravar_modo", lambda m: self.gravados.append(m) or janelas.MODO.write_text(json.dumps(m)))
        self.gravados = []

    def test_como_o_desenvolvedor_pensou(self):
        self.assertEqual(janelas.orientacao_do_app("com.jogo"), "paisagem")
        self.assertEqual(janelas.orientacao_do_app("com.chat"), "retrato")
        self.assertEqual(janelas.orientacao_do_app("com.calc"), "retrato")   # livre: em pé, como celular
        self.assertEqual(janelas.orientacao_do_app("nao.instalado"), "retrato")

    def test_cache_ate_o_app_mudar(self):
        janelas.orientacao_do_app("com.jogo")
        janelas.orientacao_do_app("com.jogo")
        self.assertEqual(len(self.lidos), 1)
        apk = next(janelas.DADOS_ANDROID.glob("*/com.jogo-*/base.apk"))
        os.utime(apk, (1, 1))   # app atualizado
        janelas.orientacao_do_app("com.jogo")
        self.assertEqual(len(self.lidos), 2)

    def test_escolha_da_pessoa_vale_mais(self):
        janelas.lembrar_orientacao("com.jogo", "retrato")
        self.assertEqual(janelas.orientacao_do_app("com.jogo"), "retrato")

    def test_abre_deitado_sem_janela_aberta(self):
        janelas.MODO.write_text(json.dumps({"orientacao": "retrato", "max": False}))
        self.assertTrue(janelas.preparar_orientacao("com.jogo"))
        self.assertEqual(self.gravados, [{"orientacao": "paisagem", "max": False}])
        self.assertEqual(self.modos, [])   # sem janela: nada a fechar

    def test_com_outro_app_aberto_fecha_antes_de_mudar(self):
        janelas.MODO.write_text(json.dumps({"orientacao": "retrato", "max": False}))
        self.janelas = [{"class": "Waydroid"}]

        def fechar(v):
            self.modos.append(v)
            self.janelas = []
            return True
        self.patch(janelas, "definir_modo_waydroid", fechar)
        self.assertTrue(janelas.preparar_orientacao("com.jogo"))
        self.assertEqual(self.modos, ["none"])   # tamanho só muda com a janela fechada

    def test_mesma_orientacao_nao_mexe(self):
        janelas.MODO.write_text(json.dumps({"orientacao": "paisagem", "max": True}))
        self.janelas = [{"class": "Waydroid"}]
        self.assertFalse(janelas.preparar_orientacao("com.jogo"))   # maximizado deitado serve
        self.assertEqual((self.modos, self.gravados), ([], []))

    def test_app_em_pe_sai_do_maximizado(self):
        janelas.MODO.write_text(json.dumps({"orientacao": "paisagem", "max": True}))
        self.assertTrue(janelas.preparar_orientacao("com.chat"))
        self.assertEqual(self.gravados, [{"orientacao": "retrato", "max": False}])

    def test_girar_lembra_do_app_da_frente(self):
        janelas.MODO.write_text(json.dumps({"orientacao": "paisagem", "max": False}))
        self.janelas = [{"class": "Waydroid"}]
        self.patch(janelas, "topo", lambda a: "com.jogo/.Main")
        self.patch(janelas, "Adb", FakeAdb)
        self.patch(janelas, "reabrir_unica", lambda mudar: mudar() or True)
        janelas.girar()
        self.assertEqual(janelas.orientacao_do_app("com.jogo"), "retrato")

    def test_lancar_prepara_antes_do_app(self):
        ordem = []
        self.patch(janelas, "preparar_orientacao", lambda pkg: ordem.append(("ori", pkg)))
        adb = FakeAdb({"cmd package resolve-activity": "com.jogo/.Main\n",
                       "am start": lambda c: ordem.append(("am",)) or "Starting: Intent"})
        self.patch(play, "Adb", lambda: adb)
        self.patch(play, "_sessao", lambda: True)
        self.patch(play, "nome_app", lambda p: "Jogo")
        self.patch(play, "mostrar_janela", lambda espera=6: True)
        self.patch(janelas, "imersao", lambda a: None)

        class Aviso:
            def mostrar(self, *a, **k):
                pass

            def fechar(self):
                pass
        self.assertTrue(play.lancar("com.jogo", Aviso()))
        self.assertEqual(ordem, [("ori", "com.jogo"), ("am",)])


# ======================================================================== isolamento

class ZZIsolamento(unittest.TestCase):
    def test_nada_chegou_ao_hyprland(self):
        chamadas = REGISTRO.read_text().splitlines() if REGISTRO.exists() else []
        self.assertFalse([c for c in chamadas if c.startswith("hyprctl") and "dispatch" in c], chamadas)


if __name__ == "__main__":
    unittest.main(verbosity=2)
