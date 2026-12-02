#!/usr/bin/env python3
"""Apps Android sem mostrar o Android: abrir um app e instalar apps da Google Play pela Aurora Store.

A Loja é a vitrine; quem baixa e instala apps da Google Play é a Aurora Store (com.aurora.store,
do F-Droid), com uma conta ANÔNIMA dela — sem conta Google e sem o Google Play oficial, que no
Waydroid nunca é "certificado" (o Google bloqueia o login até a pessoa registrar o aparelho em
google.com/android/uncertified). Os serviços do Google que os apps pedem vêm do microG. A Loja
nunca baixa APK da Play. Este módulo:
  - lancar():   abre um app na janela única, já mostrando o app (menu, atalhos, "Abrir");
  - abrir():    mostra a Aurora Store (página de um app, busca) numa janela de celular;
  - instalar(): abre a página do app na Aurora numa janela escondida, toca em "Instalar"
                (uiautomator pelo adb, só em elementos da Aurora), confirma o instalador do
                Android SÓ para a sessão desse app vinda da Aurora e acompanha até ele aparecer.

Por que "modo tela única" (waydroid.active_apps = Waydroid): no modo "uma janela por app"
o Waydroid fotografa a janela anterior a cada troca de tarefa (Aurora → instalador do Android,
por exemplo) e essa foto derruba o compositor do Android (snapshot_inactive_app_window → mmap
falha → SIGSEGV, até o Waydroid de 2026-11). No modo tela única há uma janela só ("Waydroid",
do tamanho da tela do Android) e nenhuma foto. Ao terminar, volta a "none" e a janela some.

Regras (ver janelas.py):
  - quem mexe na janela única pega a trava global (janelas.Trava, flock em play.lock); abrir
    um app "fura a fila": pede a vez e o dono atual termina logo (a instalação
    escondida para de tocar na tela e só acompanha o download);
  - o app/tela sobe ANTES de a janela aparecer: ela já nasce mostrando o app;
  - nunca fecha uma janela Android da pessoa: a instalação espera ela fechar;
  - nada no `finally` lança; se o processo morrer, a faxina do simba-android-janelas desfaz.

    play.py lancar <pacote>       abre o app (usado pelo simba-android-abrir)
    play.py abrir [pacote]        mostra a Aurora Store
    play.py instalar <pacote>     instala pela Aurora Store (escondido), mostrando o progresso
"""
import json
import os
import re
import subprocess
import sys
import threading
import time
import xml.etree.ElementTree as ET
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import janelas  # noqa: E402

sys.path.insert(0, "/usr/share/simba-apps/idiomas")
try:
    from simba_i18n import t as _t  # noqa: E402
except ImportError:  # fora do Simba (testes)
    def _t(s, *a):
        for i, v in enumerate(a, 1):
            s = s.replace(f"%{i}", str(v))
        return s

ESTADO = janelas.PASTA
OCULTO = janelas.OCULTO     # enquanto existir, a janela "Waydroid" nasce escondida
AURORA = "com.aurora.store"
# quem mostra "Deseja instalar este app?" quando a Aurora instala por sessão
INSTALADORES = ("com.android.packageinstaller", "com.google.android.packageinstaller")
PACOTE = re.compile(r"[A-Za-z0-9_]+(\.[A-Za-z0-9_]+)+")
# NEW_TASK | TASK_ON_HOME: a tarefa aberta fica por cima da tela inicial (preta) — ao terminar, o
# Android volta a ela (a janela fecha), não a uma tarefa antiga que ficou na pilha
TAREFA_NA_HOME = "0x10004000"
SEM_RECONHECER = 45   # s sem reconhecer a tela da Aurora → mostra a Aurora para a pessoa resolver


class ErroPlay(Exception):
    """Código do problema (a Loja traduz): android, sem-aurora, pago, pacote, interrompido,
    aurora-visivel, ocupado."""


# ---------------------------------------------------------------- Android (nada aqui lança)

_run = janelas._run
descongelar = janelas.descongelar
modo = janelas.definir_modo_waydroid
Adb = janelas.Adb


def _waydroid(*args, timeout=30):
    r = _run(["waydroid", *args], timeout=timeout)
    return r if r is not None else subprocess.CompletedProcess(args, 1, "", "")


def pronto(adb, espera=120):
    """Espera o Android terminar de iniciar (sys.boot_completed) e o adb responder. A sessão
    "RUNNING" e o `waydroid app list` respondem antes disso; com o Android ainda subindo, a
    janela única mostraria a animação/tela inicial."""
    fim = time.time() + espera
    while True:
        if (adb.sh("getprop", "sys.boot_completed", timeout=10) or "").strip() == "1":
            return True
        if time.time() > fim:
            return False
        descongelar()
        time.sleep(2)


def instalado(adb, pkg):
    return bool((adb.sh("pm", "path", pkg) or "").strip())


def am_ok(saida):
    """`am start` devolve 0 mesmo quando falha: o erro vem no texto."""
    return saida is not None and not re.search(r"^(Error|Exception|Warning: Activity not started)", saida, re.M)


def atividade(adb, pkg):
    """Atividade principal do app ("pacote/atividade"), como o launcher abriria.
    None = o Android não respondeu; "" = o app não está instalado (ou não tem tela inicial)."""
    out = adb.sh("cmd", "package", "resolve-activity", "--brief", "-a", "android.intent.action.MAIN",
                 "-c", "android.intent.category.LAUNCHER", pkg, timeout=15)
    if out is None:
        return None
    comp = next((l.strip() for l in reversed(out.splitlines()) if "/" in l), None)
    return comp if comp and comp.startswith(pkg + "/") else ""


def _sessao():
    """Liga a sessão do Android se preciso (o mesmo que a Loja faz, apk/app.py garantir_sessao)."""
    import importlib.util
    try:
        spec = importlib.util.spec_from_file_location("simba_apk_sessao", Path(__file__).resolve().parent / "app.py")
        m = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(m)
    except Exception:  # noqa: BLE001
        return True   # sem o módulo, tenta assim mesmo
    return m.sessao_ativa() or m.garantir_sessao()


def _seguro(f, *a, **k):
    """Para o `finally`: um passo que falha não impede os outros."""
    try:
        return f(*a, **k)
    except Exception:  # noqa: BLE001
        return None


# ---------------------------------------------------------------- tela (uiautomator)

def tela(adb, pacotes=(AURORA,)):
    """Elementos da Aurora (ou de `pacotes`) na tela: [{texto, desc, id, clicavel, ativo, centro}].
    Nós de outro pacote (o app que a pessoa abriu por cima, um diálogo do sistema) são ignorados."""
    if adb.sh("uiautomator", "dump", "/data/local/tmp/simba-play.xml", timeout=20) is None:
        return []
    xml = adb.sh("cat", "/data/local/tmp/simba-play.xml") or ""
    try:
        raiz = ET.fromstring(xml[xml.find("<"):])
    except ET.ParseError:
        return []
    out = []
    for n in raiz.iter("node"):
        if n.get("package") not in pacotes:
            continue
        m = re.match(r"\[(\d+),(\d+)\]\[(\d+),(\d+)\]", n.get("bounds", ""))
        if not m:
            continue
        x1, y1, x2, y2 = map(int, m.groups())
        out.append({"texto": n.get("text") or "", "desc": n.get("content-desc") or "",
                    "id": n.get("resource-id") or "", "clicavel": n.get("clickable") == "true",
                    "ativo": n.get("enabled") == "true", "centro": ((x1 + x2) // 2, (y1 + y2) // 2)})
    return out


def _rotulo(e):
    return (e["texto"] or e["desc"]).strip()


def achar(elems, *rotulos):
    """1º elemento cujo texto/descrição é exatamente um dos rótulos (sem diferenciar maiúsculas)."""
    alvo = {r.lower() for r in rotulos}
    for e in elems:
        if _rotulo(e).lower() in alvo and e["ativo"]:
            return e
    return None


def tocar(adb, e, pacotes=(AURORA,)):
    """Toca só se a tela ainda é da instalação escondida e a Aurora (ou um de `pacotes`) está na
    frente — conferido logo antes do toque (entre o dump e o toque a pessoa pode ter aberto um app)."""
    if not OCULTO.exists() or janelas.pedido():
        return False
    top = janelas.topo(adb)
    if not top or not any(top.startswith(p + "/") for p in pacotes):
        return False
    return adb.sh("input", "tap", str(e["centro"][0]), str(e["centro"][1])) is not None


# rótulos da Aurora Store 4.8 (pt-BR e inglês, dos recursos do APK) e do instalador do Android
INSTALAR = ("Instalar", "Install")
ATUALIZAR = ("Atualizar", "Update")
ABRIR = ("Abrir", "Open")
DESINSTALAR = ("Desinstalar", "Uninstall")
CANCELAR = ("Cancelar", "Cancel")
# depois do toque em "Instalar" (pedido da pessoa): avisos da própria Aurora
ACEITAR = ("OK", "Ok", "Okay", "Continuar", "Continue")
PULAR = ("Pular", "Skip", "Agora não", "Not now", "Mais tarde", "Later")
# 1º uso da Aurora: boas-vindas → permissões (já dadas pelo adb, janelas.garantir_lojas) →
# compatibilidade (microG) → conta: anônima, nunca Google
CONFIGURAR = ("Avançar", "Next", "Concluir", "Finish")
ANONIMO = ("Anônimo", "Anonymous", "Adicionar conta anônima", "Add anonymous account")
CONFIGURACAO = re.compile(r"^(Boas-vindas|Welcome|Permissões|Permissions|Compatibilidade de apps|"
                          r"App Compatibility)$", re.I)
# "Continuar na Aurora Store?" (link market:// vindo de fora, opção "Confirmar links externos")
CONFIRMAR_LINK = re.compile(r"^(Continuar na Aurora Store\?|Continue to Aurora Store\?)$", re.I)
GOOGLE_LOGIN = ("Conectar-se com Google", "Sign in with Google")
PRECO = re.compile(r"^(R\$|US\$|\$|€|£)\s?\d|^(Comprar em|Buy @)\s", re.I)


def progresso_na_tela(elems):
    """Fração do download pelo texto da Aurora ("45%" / "12 MB de 30 MB"), ou None."""
    for e in elems:
        m = re.search(r"(\d{1,3})\s?%", _rotulo(e))
        if m and int(m.group(1)) <= 100:
            return int(m.group(1)) / 100
    return None


def progresso_sessao(adb, pkg):
    """Fração da sessão do instalador do Android (a Aurora grava nela); None se não há."""
    out = adb.sh("dumpsys", "package", "installer", timeout=15) or ""
    for bloco in out.split("Session ")[1:]:
        if not _da_sessao(bloco, pkg):
            continue
        m = re.search(r"mClientProgress=([0-9.]+)", bloco) or re.search(r"mProgress=([0-9.]+)", bloco)
        if m:
            f = float(m.group(1))
            return f if 0 <= f <= 1 else 0.0
        return 0.0
    return None


def _da_sessao(bloco, pkg):
    return re.search(rf"\b(appPackageName|mPackageName)={re.escape(pkg)}\b", bloco) is not None


def sessao_da_aurora(adb, pkg):
    """Há uma sessão do instalador do Android para `pkg` criada pela Aurora? Só então o "Instalar"
    do diálogo do Android é a confirmação do que a pessoa pediu na Loja (e não outro app)."""
    out = adb.sh("dumpsys", "package", "installer", timeout=15) or ""
    for bloco in out.split("Session ")[1:]:
        if _da_sessao(bloco, pkg) and re.search(
                rf"\b(installerPackageName|mInstallerPackageName|installerUid)=({re.escape(AURORA)}|\S*aurora)", bloco):
            return True
    return False


# ---------------------------------------------------------------- janela

def esconder(sim):
    ESTADO.mkdir(parents=True, exist_ok=True)
    if sim:
        OCULTO.write_text(str(time.time()))   # quem é o dono diz a trava (flock), não um pid
    else:
        OCULTO.unlink(missing_ok=True)


def focar(endereco):
    if endereco:
        janelas._disp(f"hl.dsp.focus({{ window = 'address:{endereco}' }})")


def mostrar_janela(espera=6):
    """Traz a janela única ("Waydroid") para a área de trabalho atual e foca: ela pode estar
    escondida (special:simba-android) ou atrás de outras janelas."""
    fim = time.time() + espera
    while time.time() < fim:
        j = next((c for c in janelas.janelas_android() if c.get("class") == "Waydroid"), None)
        if j:
            ws = j.get("workspace") or {}
            if str(ws.get("name", "")).startswith("special"):
                r = _run(["hyprctl", "activeworkspace", "-j"], timeout=5)
                try:
                    atual = json.loads(r.stdout).get("id") if r else None
                except ValueError:
                    atual = None
                if atual is not None:
                    janelas._disp(f"hl.dsp.window.move({{ workspace = '{atual}', follow = true, "
                                  f"window = 'address:{j['address']}' }})")
            focar(j["address"])
            return True
        time.sleep(0.3)
    return False


def fechar_janelas(espera=8):
    """Fecha as janelas do Android (active_apps = none) e espera sumirem. Só para janelas que
    NÃO são da pessoa (as do próprio fluxo, as do modo antigo). Nunca lança."""
    if not janelas.janelas_android():
        return
    modo("none")
    fim = time.time() + espera
    while janelas.janelas_android() and time.time() < fim:
        time.sleep(0.3)


def esperar_sem_janelas(aviso=None, cancelado=lambda: False):
    """Login/instalação não fecham o app que a pessoa está usando: esperam ela fechá-lo,
    avisando com aviso(minimizado) — minimizado=True quando o app Android aberto está escondido
    (minimizado), para a pessoa saber onde procurá-lo. False se cancelado ou se alguém pediu
    a vez (abriu outro app)."""
    while True:
        js = janelas.janelas_android(estrito=True)
        if js == []:
            return True
        if cancelado() or janelas.pedido():
            return False
        if js and aviso:
            aviso(all(str((c.get("workspace") or {}).get("name", "")).startswith("special") for c in js))
        time.sleep(1)


AVISO_FECHAR = {   # (instalar, minimizado) → texto (a Loja traduz)
    ("instalar", False): "Feche o app Android aberto para instalar…",
    ("instalar", True): "Feche o app Android minimizado para instalar…",
}


def legado_fechar():
    """Janelas do modo antigo ("waydroid.<pacote>", uma por app) derrubam o Android na troca de
    tarefa: fecham antes de usar a janela única."""
    if any(c.get("class") != "Waydroid" for c in janelas.janelas_android()):
        fechar_janelas()


# ---------------------------------------------------------------- abrir um app

class Aviso:
    """Notificação substituível ("Abrindo…" → erro), fechada quando o app aparece."""

    def __init__(self):
        self.id = None

    def mostrar(self, titulo, corpo="", urgente=False):
        argv = ["notify-send", "-a", _t("Android"), "-i", "simba-android", "-p"]
        if self.id:
            argv += ["-r", self.id]
        if urgente:
            argv += ["-u", "critical"]
        r = _run(argv + [titulo, corpo], timeout=5)
        if r and r.stdout.strip().isdigit():
            self.id = r.stdout.strip()

    def fechar(self):
        if self.id:
            _run(["gdbus", "call", "--session", "-d", "org.freedesktop.Notifications", "-o",
                  "/org/freedesktop/Notifications", "-m", "org.freedesktop.Notifications.CloseNotification",
                  self.id], timeout=5)
            self.id = None


def nome_app(pkg):
    try:
        from gi.repository import GLib
        k = janelas._keyfile(janelas.APPS / f"waydroid.{pkg}.desktop")
        return k.get_locale_string("Desktop Entry", "Name", None) or pkg
    except Exception:  # noqa: BLE001
        return pkg


def lancar(pkg, aviso=None):
    """Abre um app Android na janela única ("Waydroid"), mostrando só o app: ele sobe ANTES de
    a janela aparecer (ela nunca nasce na tela inicial do Android). No modo "uma janela por
    app" qualquer troca de tarefa (jogo que abre a loja, compartilhar...) derrubaria o
    Android. Se a janela já está aberta, o app vem para a frente nela.
    Liga o Android se preciso, avisa ("Abrindo…") se demorar e explica se não deu."""
    if not PACOTE.fullmatch(pkg or ""):
        return False
    aviso = aviso or Aviso()
    nome = nome_app(pkg)
    import fcntl
    run = Path(os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}") / "simba-android"
    run.mkdir(parents=True, exist_ok=True)   # tmpfs: as travas por app somem ao sair da sessão
    unico = open(run / f"abrir-{pkg}.lock", "a+")   # duplo clique = um só
    try:
        fcntl.flock(unico, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        unico.close()
        return True
    demorou = threading.Timer(3, lambda: aviso.mostrar(_t("Abrindo %1…", nome)))   # só se demorar
    demorou.daemon = True
    demorou.start()
    trava = janelas.Trava(f"abrir {pkg}")
    erro = None
    try:
        if not _sessao():
            erro = _t("O Android não iniciou. Tente de novo.")
            return False
        descongelar()
        adb = Adb()
        if not pronto(adb):
            erro = _t("O Android não respondeu. Tente de novo.")
            return False
        comp = atividade(adb, pkg)
        if comp is None:
            erro = _t("O Android não respondeu. Tente de novo.")
            return False
        if not comp:
            erro = _t("Este app não está mais instalado no Android.")
            return False
        if not trava.esperar(limite=40, furar=True):
            erro = _t("O Android está ocupado. Tente de novo em instantes.")
            return False
        esconder(False)
        legado_fechar()
        _seguro(janelas.preparar_orientacao, pkg)   # deitado/em pé como o app pede, antes da janela
        if not any(j.get("class") == "Waydroid" for j in janelas.janelas_android()):
            janelas.publicar_tamanho()
        janelas.imersao(adb)
        descongelar()   # fechar janelas (active_apps = none) pode ter deixado o Android dormir
        r = adb.sh("am", "start", "-a", "android.intent.action.MAIN", "-c", "android.intent.category.LAUNCHER",
                   "-f", "0x10204000", "-n", comp, timeout=30)
        # NEW_TASK|RESET_TASK_IF_NEEDED (como o launcher) | TASK_ON_HOME: voltando até o fim do app
        # cai na tela inicial preta (e a janela fecha), nunca numa tarefa antiga (a Aurora da instalação)
        if not am_ok(r):
            erro = _t("O Android não conseguiu abrir o app.")
            return False
        if not modo("Waydroid") or not mostrar_janela(espera=30):   # Android lento: a janela demora
            erro = _t("O app abriu, mas a janela não apareceu. Tente de novo.")
            return False
        time.sleep(1.5)   # com a trava: o vigia não fecha a janela enquanto o app desenha
        return True
    finally:
        demorou.cancel()
        if demorou.is_alive():
            demorou.join(6)   # o "Abrindo…" já estava saindo: espera para poder fechá-lo
        trava.soltar()
        unico.close()
        if erro:
            aviso.mostrar(_t("Não foi possível abrir %1", nome), erro, urgente=True)
        else:
            aviso.fechar()


# ---------------------------------------------------------------- Aurora visível

def abrir(pkg=None, termo=None, url=None):
    """Mostra a Aurora Store (página de um app, uma busca ou a inicial) numa janela de celular,
    no modo tela única. Liga o Android se preciso. Levanta ErroPlay("android") se o Android não
    responder e ErroPlay("sem-aurora") se a Aurora não está no Android (preparo antigo)."""
    if not _sessao():
        raise ErroPlay("android")
    descongelar()
    adb = Adb()
    if not pronto(adb):
        raise ErroPlay("android")
    if not instalado(adb, AURORA):
        raise ErroPlay("sem-aurora")
    _seguro(janelas.garantir_lojas, adb)
    if pkg and not PACOTE.fullmatch(pkg):
        pkg = None
    if not url and (pkg or termo):
        import urllib.parse
        url = (f"market://details?id={pkg}" if pkg
               else f"market://search?q={urllib.parse.quote(termo or '')}&c=apps")
    trava = janelas.Trava("aurora")
    if not trava.esperar(limite=40, furar=True):
        raise ErroPlay("ocupado")
    try:
        esconder(False)
        legado_fechar()
        if not any(j.get("class") == "Waydroid" for j in janelas.janelas_android()):
            janelas.publicar_tamanho()
        janelas.imersao(adb)
        descongelar()
        # a Aurora sobe antes da janela aparecer: a janela já nasce nela, sem a tela inicial
        if url:
            r = adb.sh("am", "start", "-f", TAREFA_NA_HOME, "-a", "android.intent.action.VIEW", "-d", url, "-p", AURORA)
        else:
            r = adb.sh("am", "start", "-f", TAREFA_NA_HOME, "-a", "android.intent.action.MAIN",
                       "-c", "android.intent.category.LAUNCHER", "-p", AURORA)
        if not am_ok(r):
            raise ErroPlay("android")
        if not modo("Waydroid") or not mostrar_janela(espera=30):   # Android lento: a janela demora
            raise ErroPlay("android")
        time.sleep(1.5)
        return True
    finally:
        trava.soltar()


# ---------------------------------------------------------------- instalar

def instalar(pkg, progresso=lambda f, t: None, cancelado=lambda: False, limite=1800):
    """Instala `pkg` (app da Google Play) pela Aurora Store, escondida. progresso(fração|None, texto).
    Devolve (ok, detalhe). Levanta ErroPlay("sem-aurora") se a Aurora não está no Android,
    "android" se ele não responde, "pago" se o app é pago (a Aurora anônima só baixa apps
    grátis), "pacote" se o nome é inválido.

    Toques, sempre conferindo o app da frente logo antes (tocar):
      - na Aurora: 1º uso (Avançar/Concluir, conta "Anônimo" — nunca "Conectar-se com Google"),
        "Continuar na Aurora Store?" e o "Instalar" da página do app;
      - no instalador do Android ("Deseja instalar este app?"): só depois do nosso toque em
        "Instalar" e só se há uma sessão para ESTE pacote criada pela Aurora (sessao_da_aurora).
    Qualquer outra tela por 45 s: a Aurora aparece para a pessoa resolver (aurora-visivel)."""
    if not PACOTE.fullmatch(pkg or ""):
        raise ErroPlay("pacote")
    descongelar()
    adb = Adb()
    if not pronto(adb):
        raise ErroPlay("android")
    if instalado(adb, pkg):
        return True, "já instalado"
    if not instalado(adb, AURORA):
        raise ErroPlay("sem-aurora")
    _seguro(janelas.garantir_lojas, adb)   # permissão de instalar, notificações (sem diálogo)
    if not esperar_sem_janelas(lambda mini: progresso(None, AVISO_FECHAR[("instalar", mini)]), cancelado):
        return False, "interrompido" if janelas.pedido() else "cancelado"
    trava = janelas.Trava(f"instalar {pkg}")
    if not trava.esperar(cancelado=cancelado, aviso=lambda: progresso(None, "Aguardando outra instalação…")):
        return False, "cancelado"
    visivel = False   # a Aurora foi mostrada à pessoa: a janela agora é dela, não fechar
    try:
        if janelas.janelas_android(estrito=True) is None:
            return False, "android"
        if janelas.janelas_android(estrito=True) != []:
            return False, "interrompido"   # um app abriu enquanto esperava a vez
        esconder(True)
        janelas.publicar_tamanho()
        progresso(None, "Abrindo a Aurora Store…")
        descongelar()
        r = adb.sh("am", "start", "-f", TAREFA_NA_HOME, "-a", "android.intent.action.VIEW", "-d",
                   f"market://details?id={pkg}", "-p", AURORA)
        if not am_ok(r):
            return False, "android"
        modo("Waydroid")
        tocou, ultimo_toque, reconhecido = False, 0, time.time()
        fim = time.time() + limite

        def mostrar_aurora():
            """Tela que não sabemos tratar (erro da Aurora, app incompatível, permissão que faltou,
            1º uso diferente...): para de automatizar e mostra a Aurora para a pessoa."""
            nonlocal visivel
            esconder(False)
            if not mostrar_janela(espera=8):
                return False, "android"
            visivel = True
            return False, "aurora-visivel"

        while time.time() < fim:
            descongelar()   # sem janela (alguém fechou) o Android congela e o adb trava
            if cancelado():
                if tocou and (c := achar(tela(adb), *CANCELAR)):
                    tocar(adb, c)
                return False, "cancelado"
            if instalado(adb, pkg):
                progresso(1, "Instalado")
                return True, ""
            if janelas.pedido():
                # a pessoa abriu um app: a tela é dela. Se o download já começou, segue só
                # pelo instalador do Android, sem tocar em nada e sem a trava
                if not tocou:
                    return False, "interrompido"
                _seguro(esconder, False)
                _seguro(fechar_janelas)
                trava.soltar()
                return acompanhar(adb, pkg, progresso, cancelado, fim)
            top = janelas.topo(adb) or ""
            if tocou and top.startswith(tuple(p + "/" for p in INSTALADORES)):
                # "Deseja instalar este app?" do Android: confirma só a sessão deste app vinda da Aurora
                d = achar(tela(adb, INSTALADORES), *INSTALAR, *ATUALIZAR)
                if d and sessao_da_aurora(adb, pkg) and tocar(adb, d, INSTALADORES):
                    reconhecido = time.time()
                    progresso(None, "Instalando…")
                    time.sleep(2)
                    continue
                # diálogo do instalador que não é nosso para confirmar: não conta como progresso
                if time.time() - reconhecido > SEM_RECONHECER:
                    return mostrar_aurora()
                time.sleep(1.5)
                continue
            elems = tela(adb)
            rotulos = [_rotulo(e) for e in elems]
            if elems and (not tocou or time.time() - ultimo_toque > 20):
                botao = achar(elems, *INSTALAR)
                if botao and tocar(adb, botao):
                    tocou, ultimo_toque, reconhecido = True, time.time(), time.time()
                    progresso(None, "Baixando pela Aurora Store…")
                    time.sleep(2)
                    continue
                if not tocou and any(PRECO.match(_rotulo(e)) for e in elems if e["clicavel"]):
                    raise ErroPlay("pago")
            # telas da própria Aurora. Antes do toque em "Instalar" (o pedido da pessoa), só o
            # 1º uso (Avançar/Concluir nas telas de configuração, conta anônima) e o "Continuar na
            # Aurora Store?"; depois, também os avisos dela (OK/Pular). Nunca o login com Google.
            d = None
            if any(CONFIRMAR_LINK.match(r) for r in rotulos):
                d = achar(elems, *ACEITAR)
            elif any(CONFIGURACAO.match(r) for r in rotulos):
                d = achar(elems, *CONFIGURAR)
            elif achar(elems, *GOOGLE_LOGIN) or achar(elems, *ANONIMO):
                d = achar(elems, *ANONIMO)
            elif tocou and elems:
                d = achar(elems, *ACEITAR) or achar(elems, *PULAR)
            if d and tocar(adb, d):
                reconhecido = time.time()
            f = progresso_na_tela(elems) if elems else None
            if tocou and f is None:
                f = progresso_sessao(adb, pkg)
            if tocou and (f is not None or achar(elems, *CANCELAR)):
                reconhecido = time.time()
                progresso(f, "Baixando pela Aurora Store…" if f is None or f < 1 else "Instalando…")
            elif elems and achar(elems, *ABRIR, *DESINSTALAR):
                reconhecido = time.time()   # terminando de instalar
            if time.time() - reconhecido > SEM_RECONHECER:
                return mostrar_aurora()
            time.sleep(1.5)
        return False, "tempo esgotado"
    finally:
        # estado local primeiro, depois o Android (nada lança), por fim a trava
        if trava.f:
            oculto = OCULTO.exists()
            _seguro(esconder, False)
            if oculto and not visivel:
                _seguro(fechar_janelas)
        trava.soltar()


def acompanhar(adb, pkg, progresso, cancelado, fim):
    """Download já começado, mas a tela agora é da pessoa: acompanha pelo instalador do Android."""
    sem_sessao = 0
    while time.time() < fim:
        descongelar()
        if cancelado():
            return False, "cancelado"
        if instalado(adb, pkg):
            progresso(1, "Instalado")
            return True, ""
        f = progresso_sessao(adb, pkg)
        sem_sessao = 0 if f is not None else sem_sessao + 1
        if sem_sessao >= 30:   # ~1 min sem sessão de instalação: a Aurora parou
            return False, "interrompido"
        progresso(f, "Baixando pela Aurora Store…")
        time.sleep(2)
    return False, "tempo esgotado"


def main(argv):
    try:
        if argv[:1] == ["lancar"] and len(argv) > 1:
            return 0 if lancar(argv[1]) else 1
        if argv[:1] == ["abrir"]:
            return 0 if abrir(argv[1] if len(argv) > 1 else None) else 1
        if argv[:1] == ["instalar"] and len(argv) > 1:
            ok, det = instalar(argv[1], lambda f, t: print(f"{'' if f is None else round(f * 100)}% {t}", flush=True))
            print("ok" if ok else f"falhou: {det}")
            return 0 if ok else 1
    except ErroPlay as e:
        print(f"erro: {e}")
        return 2
    print(__doc__)
    return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
