#!/usr/bin/env python3
"""Testes do Android na Loja do Simba — sem Android, sem Simba, sem notificações de verdade.

Isolamento (o revisor pegou a suíte anterior mudando o tamanho das janelas no compositor ao vivo):
  - PATH começa numa pasta de comandos FALSOS (simbactl, adb, waydroid, notify-send, gdbus, gio,
    xdg-user-dir, systemctl, pkexec, sudo, gtk-launch). Eles só registram a chamada e falham;
    nada de verdade é executado mesmo que um teste esqueça um dublê. O último teste confere o
    registro: nenhuma chamada a simbactl "dispatch" pode ter escapado sem dublê.
  - XDG_STATE_HOME / XDG_DATA_HOME / XDG_RUNTIME_DIR temporários.
  - Dublês com unittest.mock.patch, desfeitos ao fim de cada teste (nada vaza entre testes).

Roda com: python3 -I testes/android/test_integracao.py
"""
import hashlib
import json
import os
import stat
import subprocess
import sys
import zipfile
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
for nome in ("simbactl", "adb", "waydroid", "notify-send", "gdbus", "gio", "xdg-user-dir",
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
        self.patch(janelas, "ENDERECOS", janelas.PASTA / "nao-existe.leases")
        self.patch(janelas, "responde", lambda ip, porta=5555, limite=0.4: True)
        self.patch(time, "sleep", lambda s: None)
        self.patch(play, "pronto", lambda adb, espera=120: True)
        self.patch(play, "legado_fechar", lambda: None)
        self.patch(play, "cartao", lambda pkg: None)
        self.patch(play, "esperar_desenho", lambda adb, pkg, limite=4: None)
        self.janelas = []   # janelas Android "abertas" no compositor falso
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

    def test_apps_de_sistema_saem_do_menu_e_aurora_fica(self):
        apps = self.pasta / "apps"
        apps.mkdir()
        for pkg, nome in (("com.android.settings", "Configurações"), ("com.android.vending", "microG Companion"),
                          ("com.google.android.gms", "Configurações do microG"), ("com.aurora.store", "Aurora Store")):
            (apps / f"waydroid.{pkg}.desktop").write_text(
                f"[Desktop Entry]\nType=Application\nName={nome}\nExec=waydroid app launch {pkg}\n")
        self.patch(janelas, "APPS", apps)
        self.patch(janelas, "_area_dir", [self.pasta / "sem-area"])
        janelas.esconder_sistema({"mtime": None, "area": None})
        for pkg in ("com.android.settings", "com.android.vending", "com.google.android.gms"):
            self.assertIn("NoDisplay=true", (apps / f"waydroid.{pkg}.desktop").read_text(), pkg)
        aurora = (apps / "waydroid.com.aurora.store.desktop").read_text()
        self.assertNotIn("NoDisplay=true", aurora)
        self.assertIn("simba-android-abrir com.aurora.store", aurora)


# ======================================================================== tela da Play

AURORA_TOPO = "com.aurora.store/.ComposeActivity"
INSTALADOR_TOPO = "com.android.packageinstaller/.PackageInstallerActivity"


def xml(*nos):
    """Tela falsa do uiautomator: nos = (pacote, texto) ou (pacote, texto, clicável)."""
    out = ['<?xml version="1.0"?><hierarchy rotation="0">']
    for i, n in enumerate(nos):
        pkg, txt = n[0], n[1]
        cl = "true" if (n[2] if len(n) > 2 else True) else "false"
        out.append(f'<node package="{pkg}" text="{txt}" clickable="{cl}" enabled="true" '
                   f'bounds="[0,{i * 20}][10,{i * 20 + 10}]"/>')
    return "".join(out) + "</hierarchy>"


def centro(i):
    return ("5", str(i * 20 + 5))


AURORA_XML = xml(("com.whatsapp", "Instalar"), ("com.aurora.store", "Instalar"))


class TelaAurora(Base):
    def test_tela_so_da_aurora(self):
        adb = FakeAdb({"uiautomator dump": "", "cat ": AURORA_XML})
        elems = play.tela(adb)
        self.assertEqual([e["centro"] for e in elems], [(5, 25)])

    def test_tocar_so_com_aurora_na_frente(self):
        adb = FakeAdb()
        play.esconder(True)
        self.patch(janelas, "topo", lambda a: "com.whatsapp/.Main")
        self.assertFalse(play.tocar(adb, {"centro": (50, 50)}))
        self.patch(janelas, "topo", lambda a: "com.android.vending/.AssetBrowserActivity")   # nem o Companion
        self.assertFalse(play.tocar(adb, {"centro": (50, 50)}))
        self.patch(janelas, "topo", lambda a: AURORA_TOPO)
        self.assertTrue(play.tocar(adb, {"centro": (50, 50)}))
        self.assertEqual(adb.taps, [("50", "50")])

    def test_sem_instalacao_oculta_nao_toca(self):
        adb = FakeAdb()
        self.patch(janelas, "topo", lambda a: AURORA_TOPO)
        self.assertFalse(play.tocar(adb, {"centro": (50, 50)}))   # a pessoa abriu um app: a tela é dela
        self.assertEqual(adb.taps, [])


# ======================================================================== instalar (Aurora)

class Instalar(Base):
    def setUp(self):
        super().setUp()
        self.patch(play, "mostrar_janela", lambda espera=6: True)
        self.patch(janelas, "topo", lambda a: AURORA_TOPO)
        self.patch(janelas, "garantir_lojas", lambda adb: True)
        orig = play.instalado
        self.patch(play, "instalado", lambda adb, pkg: True if pkg == play.AURORA else orig(adb, pkg))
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

    def test_abre_a_pagina_na_aurora_sem_conta_google(self):
        adb = FakeAdb({"am start": "Starting: Intent", "pm path": lambda c: "package:/x" if adb.taps else "",
                       "uiautomator dump": "", "cat ": AURORA_XML})
        ok, det = self._instalar(adb, limite=60)
        self.assertTrue(ok)
        start = next(c for c in adb.cmds if c.startswith("am start"))
        # pelo componente da Aurora: sem o "Continuar na Aurora Store?" do market://
        self.assertIn("-n com.aurora.store/.ComposeActivity -a android.intent.action.SHOW_APP_INFO "
                      "--es android.intent.extra.PACKAGE_NAME com.exemplo.app", start)
        self.assertFalse(any("dumpsys account" in c or "ADD_ACCOUNT" in c for c in adb.cmds))
        self.assertEqual(adb.taps, [centro(1)])   # o "Instalar" da Aurora, nunca o do WhatsApp

    def test_sem_aurora_levanta(self):
        self.patch(play, "instalado", lambda adb, pkg: False)
        self.patch(play, "Adb", lambda: FakeAdb())
        with self.assertRaises(play.ErroPlay) as c:
            play.instalar("com.exemplo.app")
        self.assertEqual(str(c.exception), "sem-aurora")
        self.assertEqual(self.modos, [])

    def test_app_pago(self):
        tela = xml(("com.aurora.store", "Comprar em R$ 9,90"))
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "", "cat ": tela})
        with self.assertRaises(play.ErroPlay) as c:
            self._instalar(adb, limite=60)
        self.assertEqual(str(c.exception), "pago")
        self.assertEqual(adb.taps, [])
        self.assertTrue(janelas.trava_livre())

    def test_espera_app_minimizado_e_avisa(self):
        seq = [[{"class": "Waydroid", "workspace": {"name": "special:minimizadas"}}]]
        self.patch(janelas, "janelas_android", lambda estrito=False: seq.pop(0) if seq else [])
        adb = FakeAdb({"pm path": lambda c: "package:/x" if self.progresso.count("Instalado") else ""})
        cancelar = iter([False, True])
        ok, det = self._instalar(adb, cancelado=lambda: next(cancelar, True), limite=5)
        self.assertIn("Feche o app Android minimizado para instalar…", self.progresso)
        self.assertEqual(det, "cancelado")

    def test_watchdog_mostra_aurora_e_nao_fecha_janela(self):
        self.patch(play, "SEM_RECONHECER", -1)
        fechou = []
        self.patch(play, "fechar_janelas", lambda espera=8: fechou.append(True))
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "", "cat ": "<hierarchy/>"})
        ok, det = self._instalar(adb, limite=60)
        self.assertEqual((ok, det), (False, "aurora-visivel"))
        self.assertFalse(play.OCULTO.exists())   # a Aurora aparece para a pessoa
        self.assertEqual(fechou, [])             # e não é fechada no finally
        self.assertTrue(janelas.trava_livre())

    def test_pessoa_abre_app_depois_do_toque_segue_so_acompanhando(self):
        tocado = []
        instal = {"n": 0}

        def pm_path(_):
            instal["n"] += 1
            return "package:/data/app/x" if instal["n"] > 4 else ""

        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "",
                       "cat ": AURORA_XML, "pm path": pm_path, "dumpsys package installer": ""})
        orig_tocar = play.tocar

        def tocar(a, e, *k):
            r = orig_tocar(a, e, *k)
            tocado.append(r)
            janelas.pedir_vez()   # a pessoa abriu um app logo depois do toque
            return r
        self.patch(play, "tocar", tocar)
        fechou = []
        self.patch(play, "fechar_janelas", lambda espera=8: fechou.append(True))
        ok, det = self._instalar(adb, limite=60)
        self.assertEqual(tocado, [True])          # um toque só, no "Instalar" da Aurora
        self.assertTrue(ok)
        self.assertEqual(len(adb.taps), 1)        # depois do pedido, nunca mais toca
        self.assertTrue(janelas.trava_livre())    # a trava foi para quem abriu o app
        self.assertFalse(play.OCULTO.exists())

    def test_antes_do_toque_nao_aceita_avisos(self):
        self.patch(play, "SEM_RECONHECER", 0.0001)
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "",
                       "cat ": xml(("com.aurora.store", "OK"), ("com.aurora.store", "Pular"))})
        self._instalar(adb, limite=60)
        self.assertEqual(adb.taps, [])            # OK/Pular só depois do pedido (toque em Instalar)

    def test_primeiro_uso_avanca_e_escolhe_anonimo(self):
        telas = [xml(("com.aurora.store", "Boas-vindas", False), ("com.aurora.store", "Avançar")),
                 xml(("com.aurora.store", "Permissões", False), ("com.aurora.store", "Concluir")),
                 xml(("com.aurora.store", "Conectar-se com Google"), ("com.aurora.store", "Anônimo")),
                 AURORA_XML]
        atual = {"i": 0}

        def cat(_):
            return telas[min(atual["i"], len(telas) - 1)]
        orig_tocar = play.tocar

        def tocar(a, e, *k):
            r = orig_tocar(a, e, *k)
            atual["i"] += 1   # cada toque leva à próxima tela
            return r
        self.patch(play, "tocar", tocar)
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "", "cat ": cat,
                       "pm path": lambda c: "package:/x" if atual["i"] >= 4 else ""})
        ok, _ = self._instalar(adb, limite=60)
        self.assertTrue(ok)
        self.assertEqual(adb.taps, [centro(1), centro(1), centro(1), centro(1)])   # Avançar, Concluir, Anônimo, Instalar

    def test_nunca_toca_login_com_google(self):
        self.patch(play, "SEM_RECONHECER", 0.0001)
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "",
                       "cat ": xml(("com.aurora.store", "Conectar-se com Google"))})
        ok, det = self._instalar(adb, limite=60)
        self.assertEqual(adb.taps, [])
        self.assertEqual(det, "aurora-visivel")

    def test_confirma_link_externo(self):
        # Aurora 4.8: o pacote do link aparece no diálogo e o botão é "Abrir"
        telas = [xml(("com.aurora.store", "Continuar na Aurora Store?", False), ("com.aurora.store", "Cancelar"),
                     ("com.aurora.store", "Abrir"), ("com.aurora.store", "com.exemplo.app", False)), AURORA_XML]
        atual = {"i": 0}
        orig_tocar = play.tocar

        def tocar(a, e, *k):
            r = orig_tocar(a, e, *k)
            atual["i"] += 1
            return r
        self.patch(play, "tocar", tocar)
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "",
                       "cat ": lambda c: telas[min(atual["i"], 1)],
                       "pm path": lambda c: "package:/x" if atual["i"] >= 2 else ""})
        ok, _ = self._instalar(adb, limite=60)
        self.assertTrue(ok)
        self.assertEqual(adb.taps, [centro(2), centro(1)])   # Abrir (não Cancelar), depois Instalar

    def test_link_de_outro_app_nao_abre_nem_conta_como_instalando(self):
        # o "Abrir" do diálogo não é o "Abrir" de app instalado: o vigia dispara
        self.patch(play, "SEM_RECONHECER", 0.0001)
        tela = xml(("com.aurora.store", "Continuar na Aurora Store?", False), ("com.aurora.store", "Cancelar"),
                   ("com.aurora.store", "Abrir"), ("com.aurora.store", "com.outro.app", False))
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "", "cat ": tela})
        ok, det = self._instalar(adb, limite=60)
        self.assertEqual((ok, det), (False, "aurora-visivel"))
        self.assertEqual(adb.taps, [])

    def test_sem_conta_passa_pela_tela_inicial_e_volta_a_pagina(self):
        # página aberta direto sem a conta: erro → Aurora pela tela inicial → conta anônima →
        # tela inicial dela → reinicia a Aurora e abre a página → Instalar
        erro = xml(("com.aurora.store", "Attempt to invoke virtual method", False),
                   ("com.aurora.store", "Tentar novamente"))
        login = xml(("com.aurora.store", "Conecte-se à sua conta do Google Play", False),
                    ("com.aurora.store", "Google"), ("com.aurora.store", "Anônimo"))
        inicio = xml(("com.aurora.store", "Para você", False), ("com.aurora.store", "Instalar"))
        estado = {"tela": erro}

        def start(c):
            if "LAUNCHER" in c:
                estado["tela"] = login
            elif "SHOW_APP_INFO" in c and estado["tela"] is inicio:
                estado["tela"] = AURORA_XML
            return "Starting: Intent"
        orig_tocar = play.tocar

        def tocar(a, e, *k):
            r = orig_tocar(a, e, *k)
            if r and estado["tela"] is login:
                estado["tela"] = inicio
            return r
        self.patch(play, "tocar", tocar)
        adb = FakeAdb({"am start": start, "uiautomator dump": "", "cat ": lambda c: estado["tela"],
                       "pm path": lambda c: "package:/x" if len(adb.taps) >= 2 else ""})
        ok, _ = self._instalar(adb, limite=60)
        self.assertTrue(ok)
        self.assertEqual(adb.taps, [centro(2), centro(1)])   # Anônimo, depois o Instalar da página
        self.assertTrue(any(c == "am force-stop com.aurora.store" for c in adb.cmds))

    def _relogio(self, passo=0.25):
        """Relógio falso: cada time.monotonic() anda `passo` s (os vigias de 45 s/5 min em milissegundos)."""
        r = {"t": 1_000_000.0}

        def agora():
            r["t"] += passo
            return r["t"]
        self.patch(time, "monotonic", agora)
        return r

    def test_recua_para_market_se_o_componente_falha(self):
        def start(c):
            return "Error: Activity class {com.aurora.store/.ComposeActivity} does not exist." \
                if "ComposeActivity" in c else "Starting: Intent"
        adb = FakeAdb({"am start": start, "pm path": lambda c: "package:/x" if adb.taps else "",
                       "uiautomator dump": "", "cat ": AURORA_XML})
        ok, _ = self._instalar(adb, limite=60)
        self.assertTrue(ok)
        starts = [c for c in adb.cmds if c.startswith("am start")]
        self.assertIn("ComposeActivity", starts[0])
        self.assertIn("-d market://details?id=com.exemplo.app -p com.aurora.store", starts[1])

    def test_instalar_no_maximo_3_toques(self):
        self._relogio(1)
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "", "cat ": AURORA_XML})
        ok, det = self._instalar(adb, limite=1800)
        self.assertEqual((ok, det), (False, "aurora-visivel"))
        self.assertEqual(adb.taps, [centro(1)] * 3)

    def test_pagina_com_erro_desiste_depois_de_3_tentativas(self):
        rel = self._relogio()
        inicio = rel["t"]
        erro = xml(("com.aurora.store", "Falhou", False), ("com.aurora.store", "Tentar novamente"))
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "", "cat ": erro})
        ok, det = self._instalar(adb, limite=1800)
        self.assertEqual((ok, det), (False, "aurora-visivel"))
        self.assertEqual(adb.taps, [])
        self.assertEqual(sum("LAUNCHER" in c for c in adb.cmds), 1)   # 1º: tela inicial da Aurora
        self.assertEqual(sum(c == "am force-stop com.aurora.store" for c in adb.cmds), 2)
        self.assertEqual(sum("SHOW_APP_INFO" in c for c in adb.cmds), 3)
        self.assertLess(rel["t"] - inicio, 300)   # o vigia de 45 s, não os 30 min

    def test_login_que_volta_sempre_nao_gira_30_min(self):
        # serviço anônimo fora do ar: "Anônimo" volta sempre à mesma tela de login
        rel = self._relogio()
        inicio = rel["t"]
        login = xml(("com.aurora.store", "Conecte-se à sua conta do Google Play", False),
                    ("com.aurora.store", "Google"), ("com.aurora.store", "Anônimo"))
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "", "cat ": login})
        ok, det = self._instalar(adb, limite=1800)
        self.assertEqual((ok, det), (False, "aurora-visivel"))
        self.assertTrue(adb.taps)
        self.assertTrue(all(t == centro(2) for t in adb.taps))   # só "Anônimo", nunca "Google"
        self.assertLess(rel["t"] - inicio, 300)

    def test_download_sem_porcentagem_com_rede_andando_nao_dispara_vigia(self):
        # Aurora 4.8: só "Cancelar" na tela, sem % e sem sessão até o fim; a rede anda
        rel = self._relogio(1)
        inicio = rel["t"]
        baixando = xml(("com.aurora.store", "BTG", False), ("com.aurora.store", "Cancelar"))
        estado = {"tela": AURORA_XML, "rx": 0}
        orig_tocar = play.tocar

        def tocar(a, e, *k):
            r = orig_tocar(a, e, *k)
            if r:
                estado["tela"] = baixando
            return r
        self.patch(play, "tocar", tocar)

        def rede(c):
            estado["rx"] += 5_000_000   # rede rápida: MB por volta, muito acima de REDE_TAXA
            return f"Inter-|\n face |bytes\n    lo: 5 0\n  eth0: {estado['rx']} 10 0 0\n"
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "",
                       "cat /proc/net/dev": rede, "cat ": lambda c: estado["tela"],
                       "pm path": lambda c: "package:/x" if rel["t"] - inicio > 900 else ""})
        ok, _ = self._instalar(adb, limite=1800)
        self.assertTrue(ok)   # 15 min baixando sem % e sem o vigia de 5 min disparar
        self.assertEqual(adb.taps, [centro(1)])
        self.assertFalse(any("force-stop" in c for c in adb.cmds))

    def test_reabrir_a_pagina_tem_limite(self):
        # a conta "entra", mas a Aurora reiniciada volta sempre ao login: no máximo REABRIR_MAX
        # voltas à página, depois o vigia de 45 s mostra a Aurora
        rel = self._relogio()
        inicio = rel["t"]
        login = xml(("com.aurora.store", "Conecte-se à sua conta do Google Play", False),
                    ("com.aurora.store", "Google"), ("com.aurora.store", "Anônimo"))
        casa = xml(("com.aurora.store", "Para você", False), ("com.aurora.store", "Atualizações", False))
        estado = {"tela": login}

        def start(c):
            estado["tela"] = login   # a página reaberta cai de novo no login
            return "Starting: Intent"
        orig_tocar = play.tocar

        def tocar(a, e, *k):
            r = orig_tocar(a, e, *k)
            if r:
                estado["tela"] = casa
            return r
        self.patch(play, "tocar", tocar)
        adb = FakeAdb({"am start": start, "uiautomator dump": "", "cat ": lambda c: estado["tela"]})
        ok, det = self._instalar(adb, limite=1800)
        self.assertEqual((ok, det), (False, "aurora-visivel"))
        self.assertEqual(sum(c == "am force-stop com.aurora.store" for c in adb.cmds), play.REABRIR_MAX)
        self.assertLess(rel["t"] - inicio, 300)

    def _acompanhar(self, sessao, rx_por_leitura):
        rel = self._relogio(1)
        rx = {"n": 0}

        def rede(c):
            rx["n"] += rx_por_leitura
            return f"Inter-|\n face |bytes\n  eth0: {rx['n']} 10 0 0\n"
        adb = FakeAdb({"dumpsys package installer": sessao, "cat /proc/net/dev": rede,
                       "pm path": lambda c: "package:/x" if rel["t"] - inicio > 900 else ""})
        inicio = rel["t"]
        r = play.acompanhar(adb, "com.exemplo.app", lambda f, t: None, lambda: False, inicio + 1800)
        return r, rel["t"] - inicio

    def test_acompanhar_sessao_parada_desiste_em_5_min(self):
        # sessão do instalador existe mas não anda; a rede só tem o custo do adb (~17 KB/leitura)
        sessao = "Session 12:\n  appPackageName=com.exemplo.app mClientProgress=0.4\n"
        r, passou = self._acompanhar(sessao, 17_000)
        self.assertEqual(r, (False, "tempo esgotado"))
        self.assertLess(passou, 600)   # o vigia de 5 min, não os 30 min

    def test_acompanhar_com_rede_andando_espera(self):
        sessao = "Session 12:\n  appPackageName=com.exemplo.app mClientProgress=0.4\n"
        r, passou = self._acompanhar(sessao, 5_000_000)
        self.assertEqual(r, (True, ""))   # 15 min com a rede rápida: instalou

    def test_nunca_force_stop_depois_do_instalar(self):
        # depois do toque, a página dá erro e a Aurora cai na tela inicial: nada de force-stop
        self.patch(play, "SEM_RECONHECER", 0.0001)
        erro = xml(("com.aurora.store", "Falhou", False), ("com.aurora.store", "Tentar novamente"),
                   ("com.aurora.store", "Para você", False))
        estado = {"tela": AURORA_XML}
        orig_tocar = play.tocar

        def tocar(a, e, *k):
            r = orig_tocar(a, e, *k)
            if r:
                estado["tela"] = erro
            return r
        self.patch(play, "tocar", tocar)
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "", "cat ": lambda c: estado["tela"]})
        ok, det = self._instalar(adb, limite=60)
        self.assertEqual((ok, det), (False, "aurora-visivel"))
        self.assertEqual(adb.taps, [centro(1)])
        self.assertFalse(any("force-stop" in c for c in adb.cmds))

    def test_nao_toca_instalar_na_tela_inicial_da_aurora(self):
        self.patch(play, "SEM_RECONHECER", 0.0001)
        inicio = xml(("com.aurora.store", "Para você", False), ("com.aurora.store", "Instalar"))
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "", "cat ": inicio})
        ok, det = self._instalar(adb, limite=60)
        self.assertEqual((ok, det), (False, "aurora-visivel"))
        self.assertEqual(adb.taps, [])

    def test_link_com_url_do_pacote_abre(self):
        self.assertTrue(play.mostra_pacote(["market://details?id=com.exemplo.app"], "com.exemplo.app"))
        self.assertTrue(play.mostra_pacote(["com.exemplo.app"], "com.exemplo.app"))
        self.assertFalse(play.mostra_pacote(["com.exemplo.app.falso"], "com.exemplo.app"))
        self.assertFalse(play.mostra_pacote(["xcom.exemplo.app"], "com.exemplo.app"))

    def test_download_parado_mostra_aurora(self):
        # depois do "Instalar", tela e sessão sem mudar por SEM_AVANCO (5 min): para e mostra a
        # Aurora — mesmo com o /proc/net/dev crescendo ~17 KB por volta (o custo do próprio adb)
        rel = self._relogio()
        inicio = rel["t"]
        rx = {"n": 0}

        def rede(c):
            rx["n"] += 17_000
            return f"Inter-|\n face |bytes\n    lo: 5 0\n  eth0: {rx['n']} 10 0 0\n"
        baixando = xml(("com.aurora.store", "Na fila", False), ("com.aurora.store", "Cancelar"))
        estado = {"tela": AURORA_XML}
        orig_tocar = play.tocar

        def tocar(a, e, *k):
            r = orig_tocar(a, e, *k)
            if r:
                estado["tela"] = baixando
            return r
        self.patch(play, "tocar", tocar)
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "", "cat /proc/net/dev": rede,
                       "cat ": lambda c: estado["tela"]})
        ok, det = self._instalar(adb, limite=1800)
        self.assertEqual((ok, det), (False, "aurora-visivel"))   # não "tempo esgotado"
        self.assertEqual(adb.taps, [centro(1)])   # só um "Instalar": nada de re-toque com download na fila
        self.assertGreater(rx["n"], 0)            # o sinal da rede entrou no teste
        self.assertLess(rel["t"] - inicio, 600)   # o vigia de 5 min, não os 30 min

    def _com_instalador(self, sessao):
        """Depois do toque em Instalar, o diálogo do instalador do Android fica na frente."""
        estado = {"tocou": False, "confirmou": False}
        self.patch(janelas, "topo", lambda a: INSTALADOR_TOPO if estado["tocou"] else AURORA_TOPO)
        orig_tocar = play.tocar

        def tocar(a, e, pacotes=(play.AURORA,)):
            r = orig_tocar(a, e, pacotes)
            if r and pacotes == play.INSTALADORES:
                estado["confirmou"] = True
            elif r:
                estado["tocou"] = True
            return r
        self.patch(play, "tocar", tocar)
        self.patch(play, "SEM_RECONHECER", 0.0001)
        instalador = xml(("com.android.packageinstaller", "Deseja instalar este app?", False),
                         ("com.android.packageinstaller", "Cancelar"), ("com.android.packageinstaller", "Instalar"))
        adb = FakeAdb({"am start": "Starting: Intent", "uiautomator dump": "",
                       "cat ": lambda c: instalador if estado["tocou"] else AURORA_XML,
                       "dumpsys package installer": sessao,
                       "pm path": lambda c: "package:/x" if estado["confirmou"] else ""})
        return self._instalar(adb, limite=60), adb

    def test_confirma_instalador_do_android_so_com_sessao_da_aurora(self):
        (ok, _), adb = self._com_instalador(
            "Session 12:\\n  appPackageName=com.exemplo.app installerPackageName=com.aurora.store\\n")
        self.assertTrue(ok)
        self.assertEqual(adb.taps, [centro(1), centro(2)])   # Instalar (Aurora), Instalar (Android)

    def test_instalador_de_outro_app_nao_confirma(self):
        (ok, det), adb = self._com_instalador(
            "Session 12:\\n  appPackageName=com.malicioso installerPackageName=com.aurora.store\\n"
            "Session 13:\\n  appPackageName=com.exemplo.app installerPackageName=com.outro.loja\\n")
        self.assertEqual((ok, det), (False, "aurora-visivel"))   # a pessoa decide na janela
        self.assertEqual(adb.taps, [centro(1)])               # só o Instalar da Aurora


# ======================================================================== Aurora visível

class Abrir(Base):
    def test_abre_aurora_sem_login(self):
        adb = FakeAdb({"am start": "Starting: Intent", "pm path com.aurora.store": "package:/system/app/A.apk"})
        self.patch(play, "ligar", lambda *a, **k: play.Adb())
        self.patch(play, "Adb", lambda: adb)
        self.patch(play, "mostrar_janela", lambda espera=6: True)
        self.patch(janelas, "imersao", lambda a: None)
        self.patch(janelas, "garantir_lojas", lambda a: True)
        self.assertTrue(play.abrir("com.whatsapp"))
        start = next(c for c in adb.cmds if c.startswith("am start"))
        self.assertIn("-n com.aurora.store/.ComposeActivity -a android.intent.action.SHOW_APP_INFO "
                      "--es android.intent.extra.PACKAGE_NAME com.whatsapp", start)
        self.assertFalse(any("ADD_ACCOUNT" in c or "dumpsys account" in c for c in adb.cmds))
        self.assertEqual(self.modos, ["Waydroid"])
        self.assertTrue(janelas.trava_livre())

    def test_abrir_recua_para_market_se_o_componente_falha(self):
        def start(c):
            return "Error: Activity class {com.aurora.store/.ComposeActivity} does not exist." \
                if "ComposeActivity" in c else "Starting: Intent"
        adb = FakeAdb({"am start": start, "pm path com.aurora.store": "package:/system/app/A.apk"})
        self.patch(play, "ligar", lambda *a, **k: play.Adb())
        self.patch(play, "Adb", lambda: adb)
        self.patch(play, "mostrar_janela", lambda espera=6: True)
        self.patch(janelas, "imersao", lambda a: None)
        self.patch(janelas, "garantir_lojas", lambda a: True)
        self.assertTrue(play.abrir("com.whatsapp"))
        starts = [c for c in adb.cmds if c.startswith("am start")]
        self.assertEqual(len(starts), 2)
        self.assertIn("-d market://details?id=com.whatsapp -p com.aurora.store", starts[1])

    def test_sem_aurora(self):
        self.patch(play, "ligar", lambda *a, **k: play.Adb())
        self.patch(play, "Adb", lambda: FakeAdb())
        with self.assertRaises(play.ErroPlay) as c:
            play.abrir()
        self.assertEqual(str(c.exception), "sem-aurora")


class Lojas(Base):
    def setUp(self):
        super().setUp()
        janelas._lojas["ok"] = False
        self.addCleanup(janelas._lojas.update, ok=False)

    def test_permissoes_sem_dialogo(self):
        adb = FakeAdb({"pm path": "package:/system/x.apk",
                       "appops get com.aurora.store": "REQUEST_INSTALL_PACKAGES: allow"})
        self.assertTrue(janelas.garantir_lojas(adb))
        self.assertIn("appops set com.aurora.store REQUEST_INSTALL_PACKAGES allow", adb.cmds)
        self.assertIn("pm grant com.google.android.gms android.permission.ACCESS_FINE_LOCATION", adb.cmds)
        self.assertIn("cmd deviceidle whitelist +com.google.android.gms", adb.cmds)
        n = len(adb.cmds)
        self.assertTrue(janelas.garantir_lojas(adb))   # uma vez só
        self.assertEqual(len(adb.cmds), n)

    def test_sem_aurora_nao_mexe(self):
        adb = FakeAdb()
        self.assertFalse(janelas.garantir_lojas(adb))
        self.assertFalse(any(c.startswith(("appops set", "pm grant")) for c in adb.cmds))


# ======================================================================== abrir um app

class Lancar(Base):
    def setUp(self):
        super().setUp()
        self.patch(play, "ligar", lambda *a, **k: play.Adb())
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

    def test_simbactl_falhando_nao_fecha(self):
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

class PartidaLeve(Base):
    """Saber se o Android acordou sem o `waydroid status` (400 ms de processador cada)."""

    def test_endereco_vem_do_arquivo(self):
        f = janelas.PASTA / "enderecos"
        f.write_text("1798822017 00:16:3e:f9:d3:03 192.168.240.112 WayDroid-x86-64-Device 01:00\n")
        self.patch(janelas, "ENDERECOS", f)
        self.patch(janelas, "_run", lambda argv, timeout=20: self.fail(argv))
        for estado, ip in (("RUNNING", "192.168.240.112"), ("FROZEN", "192.168.240.112"), ("STOPPED", None), (None, None)):
            self.patch(janelas, "sessao_dbus", lambda e=estado: e)
            self.assertEqual(janelas.ip_android(), ip)
        f.write_text("")   # ligando, ainda sem rede
        self.assertIsNone(janelas.ip_android())

    def test_sem_rede_nao_chama_adb_connect(self):
        feitos = []
        self.patch(janelas, "ip_android", lambda: "10.0.0.2")
        self.patch(janelas, "responde", lambda ip, porta=5555, limite=0.4: False)
        self.patch(janelas, "_run", lambda argv, timeout=20: feitos.append(argv))
        self.assertFalse(janelas.Adb().conectar())
        self.assertFalse([c for c in feitos if "connect" in c])


class ResolucaoPresa(Base):
    """Resolução forçada gravada: app deitado e espremido, e partida 10 s mais lenta."""

    def test_tira(self):
        adb = FakeAdb({"settings get global display_size_forced": "1941,1200\n"})
        self.assertTrue(janelas.soltar_resolucao(adb))
        self.assertIn("wm size reset", adb.cmds)

    def test_sem_nada_gravado_nao_mexe(self):
        adb = FakeAdb({"settings get global display_size_forced": "null\n"})
        self.assertTrue(janelas.soltar_resolucao(adb))
        self.assertNotIn("wm size reset", adb.cmds)

    def test_android_ligando_tenta_de_novo(self):
        self.patch(janelas, "monitor", lambda: (0, 0, 1366, 736))
        self.assertFalse(janelas.ajustar_tela(FakeAdb({"settings get": None})))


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
    def test_app_e_aurora_abrem_por_cima_da_tela_inicial(self):
        src = (RAIZ / "apk/play.py").read_text()
        import re
        starts = re.findall(r'adb\.sh\("am", "start",[^)]*\)', src, re.S)
        self.assertTrue(starts)
        for s in starts:
            self.assertTrue("TAREFA_NA_HOME" in s or "TAREFA_NOVA" in s or "0x10204000" in s, s)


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
        self.patch(play, "ligar", lambda *a, **k: play.Adb())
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


class Cartao(Lancar):
    """O cartão animado (simba-barra abrindo) acompanha a abertura."""
    # os avisos sem cartão já são conferidos em Lancar
    test_android_sem_resposta_nao_diz_desinstalado = test_app_desinstalado = None

    def setUp(self):
        super().setUp()
        self.recados, self.cartoes, self.tem = [], [], True
        self.patch(play, "diz", lambda r: self.recados.append(r) or self.tem)
        self.patch(play, "cartao", self.cartoes.append)

    def _adb(self, start="Starting: Intent"):
        adb = FakeAdb({"cmd package resolve-activity": "com.pou/.Main\n", "am start": start})
        self.patch(play, "Adb", lambda: adb)
        return adb

    def test_sai_quando_o_app_aparece(self):
        self._adb()
        self.assertTrue(play.lancar("com.pou", self.Aviso()))
        self.assertEqual(self.cartoes, ["com.pou"])
        self.assertEqual([r for r in self.recados if r], ["abrindo", "pronto"])
        self.assertEqual(janelas.FRENTE.read_text(), "com.pou\n")

    def test_erro_fica_no_cartao_sem_notificacao(self):
        self._adb("Error: Activity class does not exist.")
        self.assertFalse(play.lancar("com.pou", self.Aviso()))
        self.assertTrue(self.recados[-1].startswith("erro "))
        self.assertFalse([a for a in self.avisos if a != "fechado"])

    def test_sem_cartao_o_erro_vira_notificacao(self):
        self._adb("Error: Activity class does not exist.")
        self.tem = False
        self.assertFalse(play.lancar("com.pou", self.Aviso()))
        self.assertEqual(self.avisos[-1][2], True)

    def test_app_ja_na_frente_nao_mostra_cartao(self):
        self._adb()
        self.janelas = [{"class": "Waydroid"}]
        janelas.gravar_frente("com.pou")
        self.assertTrue(play.lancar("com.pou", self.Aviso()))
        self.assertEqual(self.cartoes, [])
        self.assertTrue(play.lancar("com.outro", self.Aviso()) in (True, False))
        self.assertEqual(self.cartoes, ["com.outro"])


LIGAR_ORIGINAL = play.ligar


class Ligar(Base):
    def setUp(self):
        super().setUp()
        self.recados, self.runs = [], []
        self.patch(play, "diz", lambda r: self.recados.append(r) or True)
        self.patch(janelas, "_run", lambda argv, timeout=20: self.runs.append(" ".join(argv)))
        self.adb = FakeAdb({"getprop sys.boot_completed": "1\n"})
        self.patch(play, "Adb", lambda: self.adb)

    def test_ja_ligado_nao_religa(self):
        self.patch(janelas, "sessao_dbus", lambda: "FROZEN")
        self.assertIs(LIGAR_ORIGINAL(), self.adb)
        self.assertEqual((self.recados, self.runs), ([], []))

    def test_desligado_liga_avisa_e_aprende_o_tempo(self):
        estados = iter(["STOPPED", "STOPPED", "RUNNING", "RUNNING"])
        self.patch(janelas, "sessao_dbus", lambda: next(estados))
        self.assertIs(LIGAR_ORIGINAL(), self.adb)
        self.assertEqual(self.recados, ["ligando 20"])
        self.assertTrue(any("waydroid session start" in r for r in self.runs))
        self.assertIn("s", json.loads(janelas.LIGAR.read_text()))
        self.assertEqual(janelas.tempo_de_ligar(), 5)   # nunca menos que 5 s de previsão

    def test_que_nao_responde_desiste(self):
        self.patch(janelas, "sessao_dbus", lambda: "RUNNING")
        self.adb.respostas = {}
        self.assertIsNone(LIGAR_ORIGINAL(limite=0.05))

    def test_aquecer_so_quando_vale(self):
        pref = _TMP / "cfg/simba/android.json"
        self.patch(play, "PREFERENCIAS", pref)
        self.patch(janelas, "sessao_dbus", lambda: "STOPPED")
        ligou = []
        self.patch(play, "ligar", lambda *a, **k: ligou.append(1) or self.adb)
        self.assertTrue(play.aquecer())      # nunca abriu app Android: não liga
        self.assertEqual(ligou, [])
        play.gravar_preferencia_pronto("sempre")
        play.aquecer()
        self.assertEqual(ligou, [1])
        play.gravar_preferencia_pronto("nunca")
        play.aquecer()
        play.aquecer(forcar=True)            # nem a Loja passa por cima do "nunca"
        self.assertEqual(ligou, [1])

    def test_desenhou(self):
        saida = ("  topResumedActivity=ActivityRecord{1 u0 com.pou/.Main t5}\n"
                 "  * Hist  #0: ActivityRecord{1 u0 com.pou/.Main t5}\n     reportedDrawn=%s reportedVisible=true\n"
                 "  * Hist  #0: ActivityRecord{2 u0 com.simba.inicio/.Inicio t1}\n     reportedDrawn=true\n")
        for v, r in (("true", True), ("false", False)):
            self.assertEqual(janelas.desenhou(FakeAdb({"dumpsys activity": saida % v}), "com.pou"), r)
        self.assertFalse(janelas.desenhou(FakeAdb({"dumpsys activity": saida % "true"}), "com.outro"))
        self.assertFalse(janelas.desenhou(FakeAdb(), "com.pou"))


# ======================================================================== android-root (microG)

ROOT = RAIZ / "apk/android-root"


class AndroidRoot(unittest.TestCase):
    """android-root com `source` (só as funções), overlay numa pasta temporária, APKs falsos por
    file:// e waydroid/systemctl falsos que só registram. Nada de root, nada de Android."""

    def setUp(self):
        self.d = Path(tempfile.mkdtemp(prefix="android-root-", dir=_TMP))
        self.overlay = self.d / "overlay"
        self.bin = self.d / "bin"
        self.bin.mkdir()
        self.log = self.d / "chamadas.log"
        self.apks = {}
        for k in ("gms", "companion", "aurora"):
            f = self.d / f"{k}.apk"
            with zipfile.ZipFile(f, "w") as z:
                z.writestr("AndroidManifest.xml", k)
                if k != "aurora":
                    z.writestr("lib/x86_64/lib{0}.so".format(k), "elf")
                    z.writestr("lib/arm64-v8a/lib{0}.so".format(k), "elf")
            self.apks[k] = (f"file://{f}", hashlib.sha256(f.read_bytes()).hexdigest())
        # Google Play antigo (MindTheGapps) + Widevine, como numa máquina preparada antes
        for rel in ("system/product/priv-app/Phonesky/Phonesky.apk", "system/product/priv-app/GmsCore/GmsCore.apk",
                    "system/product/etc/init/gapps.rc", "system/system_ext/priv-app/SetupWizard/SetupWizard.apk",
                    "system/addon.d/addond_head", "system/lib64/libhoudini.so",
                    "vendor/bin/hw/android.hardware.drm-service-lazy.widevine"):
            (self.overlay / rel).parent.mkdir(parents=True, exist_ok=True)
            (self.overlay / rel).write_text("x")
        self.falso("systemctl", 'case "$*" in "is-active -q waydroid-container.service") exit ${ATIVO:-0};; esac; exit 0')
        # waydroid shell: getprop → 1; pm path → onde o pacote está (PM_PATH); pm list packages -f →
        # PM_DATA = pacotes do Google ainda atualizados em /data (uninstall-system-updates tira da
        # lista); MORTO = quantas vezes o pm não responde (sistema do Android caiu e está voltando)
        d = self.d
        self.falso("waydroid", f'''
case "$*" in
  *getprop*) echo 1;;
  *"pm list packages"*)
    m=$(cat "{d}/morto" 2>/dev/null || echo "${{MORTO:-0}}")
    if [ "$m" -gt 0 ]; then echo $((m - 1)) > "{d}/morto"; exit 0; fi
    echo 0 > "{d}/morto"
    echo "package:/system/priv-app/Settings/Settings.apk=com.android.settings"
    for p in $PM_DATA; do grep -qx "$p" "{d}/removidos" 2>/dev/null || echo "package:/data/app/~~x==/$p-1==/base.apk=$p"; done;;
  *uninstall-system-updates*) for a in "$@"; do last=$a; done; echo "$last" >> "{d}/removidos";;
  *"pm path"*) echo "${{PM_PATH:-package:/system/priv-app/x.apk}}";;
esac; exit 0''')

    def falso(self, nome, corpo):
        f = self.bin / nome
        f.write_text(f'#!/bin/sh\necho "{nome} $*" >> "{self.log}"\n{corpo}\n')
        f.chmod(0o755)

    def rodar(self, comando, **env):
        script = (f'source "{ROOT}"; exigir_root() {{ :; }}; OVERLAY="{self.overlay}"; SYS="$OVERLAY/system"; '
                  f'DADOS="{self.d}/dados"; MICROG_DIR="$DADOS/microg"; '
                  + "".join(f'MICROG_APK[{k}]="{u} {h}"; ' for k, (u, h) in self.apks.items())
                  + comando)
        e = dict(os.environ, PATH=f"{self.bin}:{os.environ['PATH']}", ESPERA_PAUSA="0", **env)
        r = subprocess.run(["bash", "-c", script], capture_output=True, text=True, env=e, timeout=120)
        return r, (self.log.read_text().splitlines() if self.log.exists() else [])

    def test_sintaxe(self):
        self.assertEqual(subprocess.run(["bash", "-n", str(ROOT)]).returncode, 0)

    def test_sem_certificado_do_google(self):
        src = ROOT.read_text()
        self.assertNotIn("ws_rodar certified", src)
        self.assertNotIn("certificado)", src)
        self.assertNotIn("install gapps", src)

    def test_privapp_xml_bate_com_o_microg_fixado(self):
        """Faltar uma permissão privilegiada na allowlist = bootloop (enforce). Lista calculada do
        manifest de com.google.android.gms 252432036 e com.android.vending 84022636."""
        import xml.etree.ElementTree as ET
        r, _ = self.rodar('printf "%s" "$PRIVAPP_XML"; echo; printf "%s" "${MICROG_APK[gms]} ${MICROG_APK[companion]}"')
        self.assertIn("252432036", ROOT.read_text())
        self.assertIn("84022636", ROOT.read_text())
        raiz = ET.fromstring(r.stdout[:r.stdout.rindex("</permissions>") + 14])
        perms = {p.get("package"): {x.get("name").split(".")[-1] for x in p} for p in raiz}
        self.assertEqual(perms["com.google.android.gms"], {
            "CHANGE_DEVICE_IDLE_TEMP_WHITELIST", "DUMP", "INSTALL_LOCATION_PROVIDER", "INTERACT_ACROSS_USERS",
            "LOCATION_HARDWARE", "MANAGE_USB", "MODIFY_PHONE_STATE", "NETWORK_SCAN",
            "START_ACTIVITIES_FROM_BACKGROUND", "UPDATE_APP_OPS_STATS", "UPDATE_DEVICE_STATS", "WATCH_APPOPS"})
        self.assertEqual(perms["com.android.vending"], {"DELETE_PACKAGES", "INSTALL_PACKAGES", "INTERACT_ACROSS_USERS"})

    def test_estado_mostra_google_e_microg(self):
        r, _ = self.rodar("tem_google && echo google; tem_microg || echo sem-microg")
        self.assertEqual(r.stdout.split(), ["google", "sem-microg"])

    def test_play_oficial_com_aurora_esta_pronto(self):
        """A Loja pedia a senha de administrador para "preparar" um Android que já funcionava."""
        import importlib.util
        spec = importlib.util.spec_from_file_location("simba_apk_estado", ROOT.parent / "app.py")
        m = importlib.util.module_from_spec(spec); spec.loader.exec_module(m)
        base = dict(pacote="sim", sistema="sim", servico="sim", arm="sim")
        for google, microg, aurora, pronto, migra in (
                ("sim", "nao", "sim", True, False), ("sim", "nao", "nao", False, True), ("nao", "sim", "sim", True, False),
                ("nao", "nao", "nao", False, False), ("nao", "nao", "sim", False, False)):
            est = dict(base, google=google, microg=microg, aurora=aurora)
            self.assertEqual((m.android_pronto(est), m.precisa_migrar(est)), (pronto, migra), est)
        self.assertFalse(m.android_pronto(dict(base, google="sim", microg="nao", aurora="sim", servico="nao")))

    def test_estado_informa_a_aurora(self):
        r, _ = self.rodar("estado")
        self.assertIn("aurora=nao", r.stdout)
        r, _ = self.rodar('mkdir -p "$SYS/app/AuroraStore"; touch "$SYS/app/AuroraStore/AuroraStore.apk"; estado')
        self.assertIn("aurora=sim", r.stdout)

    def test_hash_errado_nao_instala(self):
        self.apks["gms"] = (self.apks["gms"][0], "0" * 64)
        r, _ = self.rodar("instalar_microg; echo rc=$?")
        self.assertIn("rc=1", r.stdout)
        self.assertFalse((self.overlay / "system/priv-app").exists())

    def test_migracao_completa_e_idempotente(self):
        r, log = self.rodar("migrar_microg --sem-reiniciar")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("REINICIAR", r.stdout)
        sistema = self.overlay / "system"
        self.assertFalse((sistema / "product/priv-app/Phonesky").exists())
        self.assertFalse((sistema / "product/etc/init/gapps.rc").exists())
        self.assertFalse((sistema / "system_ext/priv-app/SetupWizard").exists())
        self.assertTrue((sistema / "lib64/libhoudini.so").exists())                              # ARM fica
        self.assertTrue((self.overlay / "vendor/bin/hw/android.hardware.drm-service-lazy.widevine").exists())  # Netflix
        self.assertTrue((sistema / "priv-app/MicroGGmsCore/MicroGGmsCore.apk").exists())
        self.assertTrue((sistema / "priv-app/MicroGGmsCore/lib/x86_64/libgms.so").exists())
        self.assertTrue((sistema / "priv-app/MicroGCompanion/MicroGCompanion.apk").exists())
        self.assertTrue((sistema / "app/AuroraStore/AuroraStore.apk").exists())
        self.assertTrue((sistema / "etc/permissions/privapp-permissions-simba-microg.xml").exists())
        texto = "\n".join(log)   # o "sh -c" tem várias linhas
        self.assertIn("pm clear", texto)
        self.assertFalse(any("restart" in c or "session" in c for c in log), log)   # --sem-reiniciar
        # de novo: nada a fazer (só confere se sobrou algo do Google em /data)
        self.log.unlink()
        r, log = self.rodar("migrar_microg --sem-reiniciar")
        self.assertEqual((r.returncode, r.stdout.strip()), (0, "OK"))
        self.assertFalse([c for c in log if "uninstall" in c or "pm clear" in c or "restart" in c], log)

    def test_sem_flag_reinicia_o_container(self):
        r, log = self.rodar("migrar_microg")
        self.assertIn("PRONTO", r.stdout)
        self.assertIn("systemctl restart waydroid-container.service", log)

    def test_android_desligado_nao_mexe(self):
        r, log = self.rodar("migrar_microg --sem-reiniciar", ATIVO="3")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("ERRO ligue o Android", r.stdout)
        self.assertTrue((self.overlay / "system/product/priv-app/Phonesky/Phonesky.apk").exists())
        self.assertFalse((self.overlay / "system/priv-app").exists())

    def test_atualizacao_do_google_que_ficou_nao_troca(self):
        # o falso ignora o uninstall deste pacote: continua em /data depois de todas as rodadas
        (self.d / "removidos").write_text("")
        self.falso("waydroid", 'case "$*" in *getprop*) echo 1;; *"pm list packages"*) '
                   'echo "package:/data/app/~~x==/com.google.android.gms-1==/base.apk=com.google.android.gms";; esac; exit 0')
        r, _ = self.rodar("migrar_microg --sem-reiniciar")
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("ERRO", r.stdout)
        self.assertTrue((self.overlay / "system/product/priv-app/Phonesky/Phonesky.apk").exists())
        self.assertFalse((self.overlay / "system/priv-app").exists())

    def test_android_caiu_no_meio_da_limpeza(self):
        """Desfazer a atualização do GMS derruba o sistema do Android: o pm fica mudo por um tempo.
        Mudo não pode virar "nada sobrou" — espera voltar, confere e só então troca o overlay;
        a Play Store (com.android.vending) que estava em /data também sai, e o GMS vai por último."""
        r, log = self.rodar("migrar_microg --sem-reiniciar", MORTO="0",
                            PM_DATA="com.google.android.gms com.android.vending")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        rem = (self.d / "removidos").read_text().split()
        self.assertEqual(rem, ["com.android.vending", "com.google.android.gms"])
        (self.d / "morto").write_text("3")   # caiu: o pm não responde 3 vezes
        r, _ = self.rodar("google_em_data; echo rc=$?")
        self.assertIn("rc=1", r.stdout)       # sem resposta ≠ lista vazia
        r, _ = self.rodar("esperar_android && echo voltou")
        self.assertIn("voltou", r.stdout)

    def test_ja_migrada_com_sobra_em_data(self):
        """Máquina já com microG, mas a Play Store do Google ficou em /data (o Android ignora o
        Companion): desfaz só a atualização, sem apagar os dados do microG, e pede reinício."""
        self.rodar("migrar_microg --sem-reiniciar")
        self.log.unlink()
        (self.d / "removidos").unlink(missing_ok=True)
        r, log = self.rodar("migrar_microg --sem-reiniciar", PM_DATA="com.android.vending")
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("REINICIAR", r.stdout)
        self.assertEqual((self.d / "removidos").read_text().split(), ["com.android.vending"])
        self.assertFalse([c for c in log if "pm clear" in c], log)

    def test_preparar_trata_erro_da_migracao_como_aviso(self):
        src = ROOT.read_text()
        self.assertIn("( migrar_microg --sem-reiniciar ) | sed -u 's/^ERRO /AVISO /'", src)


# ======================================================================== isolamento

class ZZIsolamento(unittest.TestCase):
    def test_nada_chegou_ao_compositor(self):
        chamadas = REGISTRO.read_text().splitlines() if REGISTRO.exists() else []
        self.assertFalse([c for c in chamadas if c.startswith("simbactl") and "dispatch" in c], chamadas)


if __name__ == "__main__":
    unittest.main(verbosity=2)
