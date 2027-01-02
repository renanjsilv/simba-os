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
    play.py aquecer [--agora]     liga o Android em segundo plano, se vale a pena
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
TAREFA_NOVA = "0x1000c000"   # TAREFA_NA_HOME | CLEAR_TASK: recria a tela da tarefa
SEM_RECONHECER = 45   # s sem reconhecer a tela da Aurora → mostra a Aurora para a pessoa resolver
SEM_AVANCO = 300      # s depois do "Instalar" sem o download andar nem a tela mudar → idem
TOQUES_POR_TELA = 5   # toques no mesmo tipo de tela (1º uso, conta, diálogo, aviso) que renovam o vigia
# download andando = o Android recebendo pelo menos isto por segundo. O próprio adb (TCP até o
# Android) custa ~20 KB por volta do laço (~3,5 KB/s; medido em 2026-12-02; ~12 KiB/s sem a
# pausa, no pior caso), parado ~0,1 KB/s
REDE_TAXA = 32 * 1024
REABRIR_MAX = 3       # voltas à página do app depois da conta anônima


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
        time.sleep(0.4)


def abrir_pagina(adb, pkg):
    """Página do app na Aurora pelo componente dela (SHOW_APP_INFO): o market:// passa pelo
    "Continuar na Aurora Store?" (DeepLinkConfirmActivity, opção "Confirmar links externos").
    Aurora antiga sem esse caminho: market://. Devolve a saída do `am start`."""
    r = adb.sh("am", "start", "-f", TAREFA_NA_HOME, "-n", f"{AURORA}/.ComposeActivity",
               "-a", "android.intent.action.SHOW_APP_INFO", "--es", "android.intent.extra.PACKAGE_NAME", pkg)
    if am_ok(r):
        return r
    return adb.sh("am", "start", "-f", TAREFA_NA_HOME, "-a", "android.intent.action.VIEW", "-d",
                  f"market://details?id={pkg}", "-p", AURORA)


def inicio_aurora(adb):
    """Aurora pela tela inicial dela: é por onde passam o 1º uso e a conta anônima (a página
    aberta direto, sem conta, só mostra um erro)."""
    # recria a tela: com a página do erro na frente, só trazer a tarefa não bastaria
    return adb.sh("am", "start", "-f", TAREFA_NOVA, "-a", "android.intent.action.MAIN",
                  "-c", "android.intent.category.LAUNCHER", "-p", AURORA)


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


def ligar(cancelado=lambda: False, limite=150):
    """Deixa o Android ligado e respondendo: Adb pronto ou None. Já ligado custa ~50 ms (sem o
    `waydroid status`/`app list`, ~300 ms cada). Aprende quanto demora, para a barra do cartão."""
    t0 = time.monotonic()
    ligou = janelas.ligar_android()
    if ligou:
        diz(f"ligando {janelas.tempo_de_ligar():.0f}")
    adb = Adb()
    while time.monotonic() - t0 < limite and not cancelado():
        if not ligou or janelas.sessao_dbus() not in ("STOPPED", None):
            descongelar()
            if (adb.sh("getprop", "sys.boot_completed", timeout=5) or "").strip() == "1":
                if ligou:
                    try:
                        janelas.LIGAR.write_text(json.dumps({"s": round(time.monotonic() - t0, 1)}))
                    except OSError:
                        pass
                return adb
        # os primeiros segundos são sempre do Android subindo: perguntar antes só atrapalha
        time.sleep(1 if ligou and time.monotonic() - t0 < 8 else 0.3)
    return None


# ---------------------------------------------------------------- cartão "abrindo" (simba-barra abrindo)

def diz(recado):
    """Conta o andamento ao cartão animado; False se ele não está na tela."""
    import socket
    run = os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}"
    try:
        with socket.socket(socket.AF_UNIX) as s:
            s.settimeout(1)
            s.connect(f"{run}/simba-abrindo.sock")
            s.sendall(recado.encode())
        return True
    except OSError:
        return False


def cartao(pkg):
    """Mostra o cartão já, antes de falar com o Android. Sem a barra nova: nada (vale o aviso)."""
    try:
        subprocess.Popen(["simba-barra", "abrindo", pkg, str(os.getpid())], stdin=subprocess.DEVNULL,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True)
    except OSError:
        pass


def esperar_desenho(adb, pkg, limite=4.0):
    """O cartão só sai quando o app já desenhou a primeira tela (sem quadro preto no meio)."""
    fim = time.monotonic() + limite
    while time.monotonic() < fim and not janelas.desenhou(adb, pkg):
        time.sleep(0.12)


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
ABRIR = ("Abrir", "Open")   # app instalado; também o botão do "Continuar na Aurora Store?"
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
LOGIN = re.compile(r"^(Conecte-se à sua conta do Google Play|Sign in to your Google Play account)$", re.I)
# abas da tela inicial da Aurora: a conta anônima terminou de entrar
INICIO = ("Para você", "For you", "Atualizações", "Updates")
# página sem conta (sem o 1º uso) ou sem internet: só o erro e "Tentar novamente"
TENTAR = ("Tentar novamente", "Retry", "Try again")
PRECO = re.compile(r"^(R\$|US\$|\$|€|£)\s?\d|^(Comprar em|Buy @)\s", re.I)


def progresso_na_tela(elems):
    """Fração do download pelo texto da Aurora ("45%" / "12 MB de 30 MB"), ou None."""
    for e in elems:
        m = re.search(r"(\d{1,3})\s?%", _rotulo(e))
        if m and int(m.group(1)) <= 100:
            return int(m.group(1)) / 100
    return None


def bytes_recebidos(adb):
    """Bytes recebidos pela rede do Android (/proc/net/dev, todas as interfaces menos lo), ou
    None. A Aurora 4.8 não mostra porcentagem nem cria a sessão do instalador antes do fim do
    download: a taxa disto (REDE_TAXA) é o sinal de que ele anda. Conta o Android inteiro (o
    tráfego por app, netstats, só é gravado de tempos em tempos e não há xt_qtaguid); durante a
    instalação é quase só a Aurora, e um falso "anda" só adia o vigia."""
    total = None
    for l in (adb.sh("cat", "/proc/net/dev", timeout=10) or "").splitlines():
        nome, _, resto = l.partition(":")
        campos = resto.split()
        if not resto or nome.strip() == "lo" or not campos or not campos[0].isdigit():
            continue
        total = (total or 0) + int(campos[0])
    return total


def mostra_pacote(rotulos, pkg):
    """O diálogo "Continuar na Aurora Store?" mostra o link: o pacote como palavra exata
    (sozinho ou dentro da URL market://details?id=...), nunca um prefixo de outro pacote."""
    p = re.compile(rf"(?<![\w.]){re.escape(pkg)}(?![\w.])")
    return any(p.search(r) for r in rotulos)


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
        janelas._disp(f"simba.dsp.focus({{ window = 'address:{endereco}' }})")


def mostrar_janela(espera=6):
    """Traz a janela única ("Waydroid") para a área de trabalho atual e foca: ela pode estar
    escondida (special:simba-android) ou atrás de outras janelas."""
    fim = time.time() + espera
    while time.time() < fim:
        j = next((c for c in janelas.janelas_android() if c.get("class") == "Waydroid"), None)
        if j:
            ws = j.get("workspace") or {}
            if str(ws.get("name", "")).startswith("special"):
                r = _run(["simbactl", "activeworkspace", "-j"], timeout=5)
                try:
                    atual = json.loads(r.stdout).get("id") if r else None
                except ValueError:
                    atual = None
                if atual is not None:
                    janelas._disp(f"simba.dsp.window.move({{ workspace = '{atual}', follow = true, "
                                  f"window = 'address:{j['address']}' }})")
            focar(j["address"])
            return True
        time.sleep(0.08)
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
    aberta = next((c for c in janelas.janelas_android() if c.get("class") == "Waydroid"), None)
    try:
        na_frente = bool(aberta) and janelas.FRENTE.read_text().strip() == pkg
    except OSError:
        na_frente = False
    if not na_frente:   # já é o app da janela: só trazer para a frente, sem cartão
        cartao(pkg)
    # sem o cartão (barra antiga, fora do Simba), a notificação de sempre, só se demorar
    demorou = threading.Timer(3, lambda: diz("") or aviso.mostrar(_t("Abrindo %1…", nome)))
    demorou.daemon = True
    demorou.start()
    trava = janelas.Trava(f"abrir {pkg}")
    erro = None
    try:
        adb = ligar()
        if not adb:
            erro = _t("O Android não respondeu. Tente de novo.")
            return False
        diz("abrindo")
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
            janelas.soltar_resolucao(adb)   # antes da janela: o app já nasce no tamanho certo
        janelas.imersao(adb)
        descongelar()   # fechar janelas (active_apps = none) pode ter deixado o Android dormir
        r = adb.sh("am", "start", "-a", "android.intent.action.MAIN", "-c", "android.intent.category.LAUNCHER",
                   "-f", "0x10204000", "-n", comp, timeout=30)
        # NEW_TASK|RESET_TASK_IF_NEEDED (como o launcher) | TASK_ON_HOME: voltando até o fim do app
        # cai na tela inicial preta (e a janela fecha), nunca numa tarefa antiga (a Aurora da instalação)
        if not am_ok(r):
            erro = _t("O Android não conseguiu abrir o app.")
            return False
        janelas.gravar_frente(pkg)   # a barra já nasce com o nome e o ícone do app
        if not modo("Waydroid") or not mostrar_janela(espera=30):   # Android lento: a janela demora
            erro = _t("O app abriu, mas a janela não apareceu. Tente de novo.")
            return False
        # com a trava: o vigia não fecha a janela enquanto o app desenha
        t = time.monotonic()
        esperar_desenho(adb, pkg)
        diz("pronto")
        time.sleep(max(0, 1.5 - (time.monotonic() - t)))
        return True
    finally:
        demorou.cancel()
        if demorou.is_alive():
            demorou.join(6)   # o "Abrindo…" já estava saindo: espera para poder fechá-lo
        trava.soltar()
        unico.close()
        if erro and diz(f"erro {erro}"):
            aviso.fechar()   # o cartão já explica
        elif erro:
            aviso.mostrar(_t("Não foi possível abrir %1", nome), erro, urgente=True)
        else:
            aviso.fechar()


# ---------------------------------------------------------------- Android pronto antes de precisar

PREFERENCIAS = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config")) / "simba/android.json"


def preferencia_pronto():
    """"auto" (padrão), "sempre" ou "nunca": deixar o Android ligado em segundo plano."""
    try:
        v = json.loads(PREFERENCIAS.read_text()).get("pronto")
    except (OSError, ValueError, AttributeError):
        v = None
    return v if v in ("sempre", "nunca") else "auto"


def gravar_preferencia_pronto(v):
    try:
        d = json.loads(PREFERENCIAS.read_text())
        d = d if isinstance(d, dict) else {}
    except (OSError, ValueError):
        d = {}
    PREFERENCIAS.parent.mkdir(parents=True, exist_ok=True)
    PREFERENCIAS.write_text(json.dumps({**d, "pronto": v}))


def memoria_livre():
    """GB que dá para usar agora."""
    try:
        mem = dict(l.split(":", 1) for l in Path("/proc/meminfo").read_text().splitlines())
        return int(mem["MemAvailable"].split()[0]) / 1024 / 1024
    except (OSError, ValueError, KeyError):
        return 0


def vale_aquecer():
    """No automático: só para quem abriu um app Android nos últimos 7 dias, com memória sobrando
    (o Android ocupa ~1,5 GB; dormindo não gasta processador) e sem a bateria no fim."""
    p = preferencia_pronto()
    if p != "auto":
        return p == "sempre"
    try:
        if time.time() - janelas.FRENTE.stat().st_mtime > 7 * 86400:
            return False
    except OSError:
        return False
    if memoria_livre() < 6:
        return False
    for b in Path("/sys/class/power_supply").glob("BAT*/status"):
        try:
            if b.read_text().strip() == "Discharging" and int(b.with_name("capacity").read_text()) < 30:
                return False
        except (OSError, ValueError):
            pass
    return True


def aquecer(forcar=False):
    """Liga o Android sem mostrar nada, para o primeiro app do dia já abrir depressa."""
    # forcar: a pessoa está na página de um app Android na Loja
    if not (forcar and preferencia_pronto() != "nunca" and memoria_livre() > 3) and not vale_aquecer():
        return True
    if janelas.sessao_dbus() != "STOPPED":
        return True   # já ligado, ou sem o serviço do Waydroid
    return bool(ligar())


# ---------------------------------------------------------------- Aurora visível

def abrir(pkg=None, termo=None, url=None):
    """Mostra a Aurora Store (página de um app, uma busca ou a inicial) numa janela de celular,
    no modo tela única. Liga o Android se preciso. Levanta ErroPlay("android") se o Android não
    responder e ErroPlay("sem-aurora") se a Aurora não está no Android (preparo antigo)."""
    cartao(AURORA)
    try:
        ok = _abrir(pkg, termo, url)
        diz("pronto")
        return ok
    except BaseException:
        diz("fim")   # quem chamou (a Loja) explica o erro
        raise


def _abrir(pkg, termo, url):
    adb = ligar()
    if not adb:
        raise ErroPlay("android")
    diz("abrindo")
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
        if pkg and not termo and url == f"market://details?id={pkg}":
            r = abrir_pagina(adb, pkg)   # sem o "Continuar na Aurora Store?"
        elif url:
            r = adb.sh("am", "start", "-f", TAREFA_NA_HOME, "-a", "android.intent.action.VIEW", "-d", url, "-p", AURORA)
        else:
            r = adb.sh("am", "start", "-f", TAREFA_NA_HOME, "-a", "android.intent.action.MAIN",
                       "-c", "android.intent.category.LAUNCHER", "-p", AURORA)
        if not am_ok(r):
            raise ErroPlay("android")
        janelas.gravar_frente(AURORA)
        if not modo("Waydroid") or not mostrar_janela(espera=30):   # Android lento: a janela demora
            raise ErroPlay("android")
        esperar_desenho(adb, AURORA, limite=3)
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
        "Continuar na Aurora Store?" (só do link deste app) e o "Instalar" da página do app;
      - no instalador do Android ("Deseja instalar este app?"): só depois do nosso toque em
        "Instalar" e só se há uma sessão para ESTE pacote criada pela Aurora (sessao_da_aurora).
    Qualquer outra tela por 45 s, ou 5 min sem o download andar nem a tela mudar depois do
    "Instalar": a Aurora aparece para a pessoa resolver (aurora-visivel)."""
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
        if not am_ok(abrir_pagina(adb, pkg)):
            return False, "android"
        modo("Waydroid")
        tocou, ultimo_toque, reconhecido = False, 0, time.monotonic()
        toques = 0          # toques em "Instalar": de novo só se nada começou, no máximo 3
        reabrir = False     # conta anônima feita: voltar à página do app
        erros = 0           # página com erro ("Tentar novamente") antes do toque
        avanco, marca = time.monotonic(), None   # depois do toque: última mudança real (download/tela)
        rede = None         # (instante, bytes recebidos) da volta anterior: taxa da rede
        reaberturas = 0
        por_tela = {}       # tipo de tela → (toques, rótulos no último toque)
        fim = time.monotonic() + limite

        def mostrar_aurora():
            """Tela que não sabemos tratar (erro da Aurora, app incompatível, permissão que faltou,
            1º uso diferente...) ou instalação parada: para de automatizar e mostra a Aurora."""
            nonlocal visivel
            esconder(False)
            if not mostrar_janela(espera=8):
                return False, "android"
            visivel = True
            return False, "aurora-visivel"

        while time.monotonic() < fim:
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
            if tocou and time.monotonic() - avanco > SEM_AVANCO:
                return mostrar_aurora()   # nem o download nem a tela mudam: parado
            top = janelas.topo(adb) or ""
            if tocou and top.startswith(tuple(p + "/" for p in INSTALADORES)):
                # "Deseja instalar este app?" do Android: confirma só a sessão deste app vinda da Aurora
                d = achar(tela(adb, INSTALADORES), *INSTALAR, *ATUALIZAR)
                if d and sessao_da_aurora(adb, pkg) and tocar(adb, d, INSTALADORES):
                    reconhecido = time.monotonic()
                    progresso(None, "Instalando…")
                    time.sleep(2)
                    continue
                # diálogo do instalador que não é nosso para confirmar: não conta como progresso
                if time.monotonic() - reconhecido > SEM_RECONHECER:
                    return mostrar_aurora()
                time.sleep(1.5)
                continue
            elems = tela(adb)
            rotulos = [_rotulo(e) for e in elems]
            dialogo = any(CONFIRMAR_LINK.match(r) for r in rotulos)   # "Continuar na Aurora Store?"
            configurar = any(CONFIGURACAO.match(r) for r in rotulos)
            login = any(LOGIN.match(r) for r in rotulos) or bool(
                achar(elems, *ANONIMO) and achar(elems, "Google", *GOOGLE_LOGIN))
            pagina = bool(elems) and not (dialogo or configurar or login)
            if reabrir and (tocou or reaberturas >= REABRIR_MAX):
                reabrir = False   # chega de voltar à página: o vigia de 45 s decide
            if reabrir and pagina and achar(elems, *INICIO):
                # conta pronta, Aurora na tela inicial dela: volta à página do app. A Aurora só
                # usa a conta nova depois de reiniciar (a página dava erro); antes do "Instalar"
                # nada nosso está baixando — depois dele, nunca force-stop
                reabrir = False
                reaberturas += 1
                adb.sh("am", "force-stop", AURORA)
                if am_ok(abrir_pagina(adb, pkg)):
                    reconhecido = time.monotonic()
                time.sleep(3)
                continue
            f = None
            if tocou:
                f = progresso_na_tela(elems) if elems else None
                if f is None:
                    f = progresso_sessao(adb, pkg)
                agora = (None if f is None else round(f, 3), tuple(rotulos))
                # taxa por volta, não o total: o adb sozinho somaria 64 KB em poucos segundos
                t, recebidos = time.monotonic(), bytes_recebidos(adb)
                rapida = (recebidos is not None and rede is not None and t > rede[0]
                          and (recebidos - rede[1]) / (t - rede[0]) >= REDE_TAXA)
                rede = (t, recebidos) if recebidos is not None else None
                if agora != marca or rapida:
                    marca, avanco = agora, time.monotonic()
            baixando = tocou and (f is not None or bool(achar(elems, *CANCELAR)))
            # "Instalar" só na página do app; de novo (a cada 20 s, até 3 vezes) só se o download
            # não começou — tocar com ele andando poderia reiniciá-lo
            # (nunca na tela inicial da Aurora: lá os "Instalar" são de outros apps)
            if pagina and not baixando and not achar(elems, *INICIO) and (
                    not tocou or (time.monotonic() - ultimo_toque > 20 and toques < 3)):
                botao = achar(elems, *INSTALAR)
                if botao and tocar(adb, botao):
                    tocou, ultimo_toque, reconhecido = True, time.monotonic(), time.monotonic()
                    toques += 1
                    progresso(None, "Baixando pela Aurora Store…")
                    time.sleep(1)
                    continue
                if not tocou and any(PRECO.match(_rotulo(e)) for e in elems if e["clicavel"]):
                    raise ErroPlay("pago")
            # telas da própria Aurora. Antes do toque em "Instalar" (o pedido da pessoa), só o
            # 1º uso (Avançar/Concluir nas telas de configuração, conta anônima) e o "Continuar na
            # Aurora Store?" deste app; depois, também os avisos dela (OK/Pular). Nunca o login com Google.
            d, tipo = None, None
            if dialogo:
                if mostra_pacote(rotulos, pkg):   # o diálogo mostra o pacote do link: só o nosso
                    d, tipo = achar(elems, *ABRIR, *ACEITAR), "dialogo"
            elif configurar:
                d, tipo = achar(elems, *CONFIGURAR), "configurar"
            elif login:
                d, tipo = achar(elems, *ANONIMO), "login"
            elif not tocou and achar(elems, *TENTAR) and not achar(elems, *INSTALAR):
                # página com erro: sem conta (a página aberta direto pula o 1º uso) ou sem internet.
                # 1ª vez: a Aurora pela tela inicial dela (1º uso, conta); depois, a página de novo
                erros += 1
                if erros <= 3:
                    if erros > 1 and not tocou:
                        adb.sh("am", "force-stop", AURORA)   # antes do "Instalar": nada baixando
                    r = inicio_aurora(adb) if erros == 1 else abrir_pagina(adb, pkg)
                    if am_ok(r):
                        reconhecido = time.monotonic()
                        reabrir = erros == 1
                    time.sleep(3)
                    continue
            elif tocou and elems:
                d, tipo = achar(elems, *ACEITAR) or achar(elems, *PULAR), "aviso"
            if d and tocar(adb, d):
                # só renova o vigia se a tela mudou desde o último toque desse tipo, e até
                # TOQUES_POR_TELA vezes: a Aurora que volta sempre ao login (serviço anônimo fora
                # do ar) ou um aviso que reaparece não giram até o limite
                n, antes = por_tela.get(tipo, (0, None))
                por_tela[tipo] = (n + 1, tuple(rotulos))
                if n < TOQUES_POR_TELA and tuple(rotulos) != antes:
                    reconhecido = time.monotonic()
                if login:
                    reabrir = True   # depois da conta, a Aurora vai à tela inicial dela
            if baixando:
                reconhecido = time.monotonic()
                progresso(f, "Baixando pela Aurora Store…" if f is None or f < 1 else "Instalando…")
            elif tocou and pagina and achar(elems, *ABRIR, *DESINSTALAR):
                reconhecido = time.monotonic()   # página do app: terminando de instalar
            if time.monotonic() - reconhecido > SEM_RECONHECER:
                return mostrar_aurora()
            time.sleep(0.7)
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
    """Download já começado, mas a tela agora é da pessoa: acompanha pelo instalador do Android.
    `fim` em time.monotonic(). SEM_AVANCO sem a fração mudar nem a rede andar: "tempo esgotado"
    (a Aurora não está visível para a pessoa resolver)."""
    sem_sessao = 0
    marca, avanco, rede = None, time.monotonic(), None
    while time.monotonic() < fim:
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
        t, recebidos = time.monotonic(), bytes_recebidos(adb)
        rapida = (recebidos is not None and rede is not None and t > rede[0]
                  and (recebidos - rede[1]) / (t - rede[0]) >= REDE_TAXA)
        rede = (t, recebidos) if recebidos is not None else None
        agora = None if f is None else round(f, 3)
        if agora != marca or rapida:
            marca, avanco = agora, t
        elif t - avanco > SEM_AVANCO:
            return False, "tempo esgotado"   # sessão parada
        progresso(f, "Baixando pela Aurora Store…")
        time.sleep(2)
    return False, "tempo esgotado"


def main(argv):
    try:
        if argv[:1] == ["lancar"] and len(argv) > 1:
            return 0 if lancar(argv[1]) else 1
        if argv[:1] == ["aquecer"]:
            return 0 if aquecer("--agora" in argv) else 1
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
