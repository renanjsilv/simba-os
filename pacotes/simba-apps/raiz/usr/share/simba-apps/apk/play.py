#!/usr/bin/env python3
"""Apps Android sem mostrar o Android: abrir um app, login do Google e instalação pela Play.

A Loja é a vitrine; quem baixa e instala apps da Google Play é a Play Store OFICIAL, com a conta
Google da pessoa (nunca baixamos APK da Play). Este módulo:
  - lancar():   abre um app na janela única, já mostrando o app (menu, atalhos, "Abrir");
  - abrir():    mostra a Play (página de um app, busca) numa janela de celular;
  - entrar():   abre só a tela de login do Google; fecha sozinha quando a conta aparece;
  - instalar(): abre a página do app na Play numa janela escondida, toca em "Instalar"
                (uiautomator pelo adb, só em elementos da Play) e acompanha até o app aparecer.

Por que "modo tela única" (waydroid.active_apps = Waydroid): no modo "uma janela por app"
o Waydroid fotografa a janela anterior a cada troca de tarefa (Play → login do Google, por
exemplo) e essa foto derruba o compositor do Android (snapshot_inactive_app_window → mmap
falha → SIGSEGV, até o Waydroid de 2026-11). No modo tela única há uma janela só ("Waydroid",
do tamanho da tela do Android) e nenhuma foto. Ao terminar, volta a "none" e a janela some.

Regras (ver janelas.py):
  - quem mexe na janela única pega a trava global (janelas.Trava, flock em play.lock); abrir
    um app "fura a fila": pede a vez e o dono atual termina logo (login cancela; instalação
    escondida para de tocar na tela e só acompanha o download);
  - o app/tela sobe ANTES de a janela aparecer: ela já nasce mostrando o app;
  - nunca fecha uma janela Android da pessoa: login/instalação esperam ela fechar;
  - nada no `finally` lança; se o processo morrer, a faxina do simba-android-janelas desfaz.

    play.py conta                 e-mail da conta Google do Android (ou nada)
    play.py lancar <pacote>       abre o app (usado pelo simba-android-abrir)
    play.py abrir [pacote]        mostra a Play
    play.py entrar                abre o login e espera a conta aparecer
    play.py instalar <pacote>     instala pela Play (escondido), mostrando o progresso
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
ANTES = janelas.ANTES
PLAY = "com.android.vending"
PACOTE = re.compile(r"[A-Za-z0-9_]+(\.[A-Za-z0-9_]+)+")
IMERSAO_PADRAO = janelas.IMERSAO
IME = janelas.IME
# NEW_TASK | TASK_ON_HOME: a tarefa aberta fica por cima da tela inicial (preta) — ao terminar, o
# Android volta a ela (a janela fecha), não a uma tarefa antiga que ficou na pilha
TAREFA_NA_HOME = "0x10004000"
SEM_RECONHECER = 45   # s sem reconhecer a tela da Play → mostra a Play para a pessoa resolver


class ErroPlay(Exception):
    """Código do problema (a Loja traduz): android, login, pago, pacote, interrompido,
    play-visivel, ocupado."""


# ---------------------------------------------------------------- Android (nada aqui lança)

_run = janelas._run
descongelar = janelas.descongelar
modo = janelas.definir_modo_waydroid
Adb = janelas.Adb


def _waydroid(*args, timeout=30):
    r = _run(["waydroid", *args], timeout=timeout)
    return r if r is not None else subprocess.CompletedProcess(args, 1, "", "")


def conta(adb=None, estrito=False):
    """E-mail da conta Google no Android, ou None. estrito: se o Android não respondeu (adb fora,
    Android ainda iniciando), levanta ErroPlay("android") em vez de dizer "sem conta"."""
    adb = adb or Adb()
    out = adb.sh("dumpsys", "account")
    if estrito and (out is None or "Accounts:" not in out):
        raise ErroPlay("android")
    m = re.search(r"Account \{name=([^,]+), type=com\.google\}", out or "")
    return m.group(1) if m else None


def pronto(adb, espera=120):
    """Espera o Android terminar de iniciar (sys.boot_completed) e o adb responder. A sessão
    "RUNNING" e o `waydroid app list` respondem antes disso; com o Android ainda subindo, a conta
    do Google não aparece e a janela única mostra a animação/tela inicial."""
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

def tela(adb):
    """Elementos DA PLAY na tela: [{texto, desc, id, clicavel, ativo, centro}]. Nós de outro
    pacote (o app que a pessoa abriu por cima, um diálogo do sistema) são ignorados."""
    if adb.sh("uiautomator", "dump", "/data/local/tmp/simba-play.xml", timeout=20) is None:
        return []
    xml = adb.sh("cat", "/data/local/tmp/simba-play.xml") or ""
    try:
        raiz = ET.fromstring(xml[xml.find("<"):])
    except ET.ParseError:
        return []
    out = []
    for n in raiz.iter("node"):
        if n.get("package") != PLAY:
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


def tocar(adb, e):
    """Toca só se a tela ainda é da instalação escondida e a Play está na frente — conferido
    logo antes do toque (entre o dump e o toque a pessoa pode ter aberto um app)."""
    if not OCULTO.exists() or janelas.pedido():
        return False
    top = janelas.topo(adb)
    if not top or not top.startswith(PLAY + "/"):
        return False
    return adb.sh("input", "tap", str(e["centro"][0]), str(e["centro"][1])) is not None


# rótulos dos botões da página de detalhes da Play (pt-BR e inglês)
INSTALAR = ("Instalar", "Install")
ABRIR = ("Abrir", "Open", "Jogar", "Play")
DESINSTALAR = ("Desinstalar", "Uninstall")
CANCELAR = ("Cancelar", "Cancel")
ACEITAR = ("Aceitar", "Accept", "Concordo", "I agree", "Continuar", "Continue", "Ok", "OK")
ACEITAR_TERMOS = ("Aceitar", "Accept", "Concordo", "I agree")
TERMOS = re.compile(r"Termos de Servi[cç]o|Terms of Service", re.I)
PULAR = ("Pular", "Skip", "Agora não", "Not now", "Mais tarde", "Later", "Não, obrigado", "No thanks")
FAZER_LOGIN = ("Fazer login", "Sign in", "Entrar")
PRECO = re.compile(r"^(R\$|US\$|\$|€|£)\s?\d")


def progresso_na_tela(elems):
    """Fração do download pelo texto da Play ("45%" / "12 MB de 30 MB"), ou None."""
    for e in elems:
        m = re.search(r"(\d{1,3})\s?%", _rotulo(e))
        if m and int(m.group(1)) <= 100:
            return int(m.group(1)) / 100
    return None


def progresso_sessao(adb, pkg):
    """Fração da sessão do instalador do Android (a Play baixa direto para ela); None se não há."""
    out = adb.sh("dumpsys", "package", "installer", timeout=15) or ""
    for bloco in out.split("Session ")[1:]:
        if f"appPackageName={pkg}" not in bloco:
            continue
        m = re.search(r"mClientProgress=([0-9.]+)", bloco) or re.search(r"mProgress=([0-9.]+)", bloco)
        if m:
            f = float(m.group(1))
            return f if 0 <= f <= 1 else 0.0
        return 0.0
    return None


# ---------------------------------------------------------------- janela

def esconder(sim):
    ESTADO.mkdir(parents=True, exist_ok=True)
    if sim:
        OCULTO.write_text(str(time.time()))   # quem é o dono diz a trava (flock), não um pid
    else:
        OCULTO.unlink(missing_ok=True)


def janela_ativa():
    """(endereço, é Android?) da janela em foco."""
    r = _run(["hyprctl", "activewindow", "-j"], timeout=5)
    try:
        j = json.loads(r.stdout) if r else None
    except ValueError:
        j = None
    if not isinstance(j, dict) or not j.get("address"):
        return None, False
    return j["address"], janelas.e_android(j)


def focar(endereco):
    if endereco:
        janelas._disp(f"hl.dsp.focus({{ window = 'address:{endereco}' }})")


def devolver_foco(endereco):
    """Volta o foco a quem pediu (a Loja) — só se ele ainda está no Android ou em lugar nenhum:
    se a pessoa foi para outra janela no meio do login, não rouba o foco dela."""
    if not endereco:
        return
    agora, android = janela_ativa()
    if agora is None or android:
        focar(endereco)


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


AVISO_FECHAR = {   # (instalar|login, minimizado) → texto (a Loja traduz)
    ("instalar", False): "Feche o app Android aberto para instalar…",
    ("instalar", True): "Feche o app Android minimizado para instalar…",
    ("login", False): "Feche o app Android aberto para entrar na conta Google…",
    ("login", True): "Feche o app Android minimizado para entrar na conta Google…",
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
    app" qualquer troca de tarefa (jogo que abre a Play/login, compartilhar...) derrubaria o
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
        # cai na tela inicial preta (e a janela fecha), nunca numa tarefa antiga (a Play da instalação)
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


# ---------------------------------------------------------------- Play visível

def abrir(pkg=None, termo=None, url=None):
    """Mostra a Play Store (página de um app, uma busca ou a inicial) numa janela de celular,
    no modo tela única. Liga o Android se preciso; sem conta Google, pede o login antes.
    Levanta ErroPlay("android") se o Android não responder."""
    if not _sessao():
        raise ErroPlay("android")
    descongelar()
    adb = Adb()
    if not pronto(adb):
        raise ErroPlay("android")
    if not conta(adb, estrito=True) and not entrar():
        return False
    if pkg and not PACOTE.fullmatch(pkg):
        pkg = None
    if not url and (pkg or termo):
        import urllib.parse
        url = (f"market://details?id={pkg}" if pkg
               else f"market://search?q={urllib.parse.quote(termo or '')}&c=apps")
    trava = janelas.Trava("play")
    if not trava.esperar(limite=40, furar=True):
        raise ErroPlay("ocupado")
    try:
        esconder(False)
        legado_fechar()
        if not any(j.get("class") == "Waydroid" for j in janelas.janelas_android()):
            janelas.publicar_tamanho()
        janelas.imersao(adb)
        descongelar()
        # a Play sobe antes da janela aparecer: a janela já nasce nela, sem a tela inicial
        if url:
            r = adb.sh("am", "start", "-f", TAREFA_NA_HOME, "-a", "android.intent.action.VIEW", "-d", url, "-p", PLAY)
        else:
            r = adb.sh("am", "start", "-f", TAREFA_NA_HOME, "-a", "android.intent.action.MAIN",
                       "-c", "android.intent.category.LAUNCHER", "-p", PLAY)
        if not am_ok(r):
            raise ErroPlay("android")
        if not modo("Waydroid") or not mostrar_janela(espera=30):   # Android lento: a janela demora
            raise ErroPlay("android")
        time.sleep(1.5)
        return True
    finally:
        trava.soltar()


# ---------------------------------------------------------------- login

def tela_cheia_login():
    """Login deitado ocupando a área útil inteira (modo "maximizado" do simba-android-janelas,
    que mantém a janela no tamanho exato da tela do Android). O "antes" fica num arquivo: se o
    login for interrompido, a restauração (aqui ou na faxina) volta ao modo certo."""
    ESTADO.mkdir(parents=True, exist_ok=True)
    if not ANTES.exists():
        ANTES.write_text(json.dumps(janelas.modo()))
    janelas.gravar_modo({**janelas.modo(), "max": True})
    janelas.aplicar_todas(forcar_posicao=True)


def entrar(espera=900, aviso=lambda s: None, cancelado=lambda: False):
    """Login do Google do Android, deitado e ocupando a tela. Devolve o e-mail ou None
    (cancelado / fechado). Quando a conta aparece, a tela do Android fecha sozinha e o foco
    volta para quem pediu (a Loja). Levanta ErroPlay("android") se o Android não responder e
    ErroPlay("interrompido") se a pessoa abriu um app Android no meio."""
    descongelar()   # congelado, o adb trava
    adb = Adb()
    if not pronto(adb):
        raise ErroPlay("android")
    if c := conta(adb, estrito=True):
        return c
    if not esperar_sem_janelas(lambda mini: aviso(AVISO_FECHAR[("login", mini)]), cancelado):
        if janelas.pedido():
            raise ErroPlay("interrompido")
        return None
    trava = janelas.Trava("login")
    if not trava.esperar(cancelado=cancelado):
        return None
    foco = None
    try:
        if c := conta(adb, estrito=True):   # outro login terminou enquanto esperava
            return c
        if janelas.janelas_android(estrito=True) is None:
            raise ErroPlay("android")
        if janelas.janelas_android(estrito=True) != []:
            raise ErroPlay("interrompido")   # um app abriu nesse meio-tempo
        foco, _ = janela_ativa()
        esconder(False)
        tela_cheia_login()
        janelas.LOGIN_ANDROID.write_text(str(time.time()))   # para a faxina, se morrermos
        # sem barras do Android: só o login
        adb.sh("settings", "put", "global", "policy_control", IMERSAO_PADRAO)
        # o assistente de configuração do Google cai em loop no Waydroid (sem Wi-Fi) e cobre o login
        adb.sh("pm", "disable-user", "--user", "0", "com.google.android.setupwizard")
        # teclado virtual desligado: com ele aberto, digitar no teclado físico fazia o login receber
        # um "voltar" e se cancelar (no computador ele não faz falta)
        adb.sh("ime", "disable", IME)
        # a tela de login sobe ANTES de a janela aparecer: a janela já nasce nela
        descongelar()
        r = adb.sh("am", "start", "-f", TAREFA_NA_HOME, "-a", "android.settings.ADD_ACCOUNT_SETTINGS", "--esa", "account_types",
                   "com.google")
        if not am_ok(r):
            raise ErroPlay("android")
        if not modo("Waydroid") or not mostrar_janela(espera=30):   # Android lento: a janela demora
            raise ErroPlay("android")
        aviso("login")
        fim = time.time() + espera
        viu, sumiu, casca = False, 0, 0
        while time.time() < fim:
            if cancelado():
                return None
            if janelas.pedido():
                raise ErroPlay("interrompido")
            time.sleep(2)
            if c := conta(adb):
                return c
            js = janelas.janelas_android(estrito=True)
            if js is None:
                continue   # hyprctl falhou: não é "janela sumiu"
            aberta = any(j.get("class") == "Waydroid" for j in js)
            viu = viu or aberta
            sumiu = 0 if aberta else sumiu + 1
            if (viu and sumiu >= 2) or (not viu and sumiu >= 15):
                return None   # login fechado (✕) ou a janela nunca abriu
            # saiu do login para a tela inicial (Início/voltar): cancelado
            casca = casca + 1 if aberta and janelas.e_casca(adb, janelas.topo(adb)) else 0
            if casca >= 2:
                return conta(adb)   # concluído agora há pouco (a tela de login fecha e cai na preta)
        return None
    finally:
        # login concluído (conta apareceu) ou cancelado: estado local primeiro, depois o
        # Android (cada passo isolado; o que falhar a faxina refaz), por fim a trava
        _seguro(esconder, False)
        _seguro(janelas.restaurar_login, adb)
        _seguro(devolver_foco, foco)
        trava.soltar()


# ---------------------------------------------------------------- instalar

def instalar(pkg, progresso=lambda f, t: None, cancelado=lambda: False, limite=1800):
    """Instala `pkg` pela Play Store oficial, escondida. progresso(fração|None, texto).
    Devolve (ok, detalhe). Levanta ErroPlay("login") se não há conta Google no Android,
    "android" se ele não responde, "pago" se o app é pago, "pacote" se o nome é inválido."""
    if not PACOTE.fullmatch(pkg or ""):
        raise ErroPlay("pacote")
    descongelar()
    adb = Adb()
    if not pronto(adb):
        raise ErroPlay("android")
    if not conta(adb, estrito=True):
        raise ErroPlay("login")
    if instalado(adb, pkg):
        return True, "já instalado"
    if not esperar_sem_janelas(lambda mini: progresso(None, AVISO_FECHAR[("instalar", mini)]), cancelado):
        return False, "interrompido" if janelas.pedido() else "cancelado"
    trava = janelas.Trava(f"instalar {pkg}")
    if not trava.esperar(cancelado=cancelado, aviso=lambda: progresso(None, "Aguardando outra instalação…")):
        return False, "cancelado"
    visivel = False   # a Play foi mostrada à pessoa: a janela agora é dela, não fechar
    try:
        if janelas.janelas_android(estrito=True) is None:
            return False, "android"
        if janelas.janelas_android(estrito=True) != []:
            return False, "interrompido"   # um app abriu enquanto esperava a vez
        esconder(True)
        janelas.publicar_tamanho()
        progresso(None, "Abrindo a Google Play…")
        descongelar()
        r = adb.sh("am", "start", "-f", TAREFA_NA_HOME, "-a", "android.intent.action.VIEW", "-d",
                   f"market://details?id={pkg}", "-p", PLAY)
        if not am_ok(r):
            return False, "android"
        modo("Waydroid")
        tocou, ultimo_toque, reconhecido = False, 0, time.time()
        fim = time.time() + limite

        def mostrar_play():
            """Tela da Play que não sabemos tratar (termos, conta, incompatível, Play Protect,
            pedir login de novo...): para de automatizar e mostra a Play para a pessoa."""
            nonlocal visivel
            esconder(False)
            if not mostrar_janela(espera=8):
                return False, "android"
            visivel = True
            return False, "play-visivel"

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
            elems = tela(adb)
            if elems and achar(elems, *FAZER_LOGIN):
                return mostrar_play()   # a conta existe mas a Play quer o login de novo
            if elems and (not tocou or time.time() - ultimo_toque > 20):
                botao = achar(elems, *INSTALAR)
                if botao and tocar(adb, botao):
                    tocou, ultimo_toque, reconhecido = True, time.time(), time.time()
                    progresso(None, "Baixando pela Google Play…")
                    time.sleep(2)
                    continue
                if not tocou and any(PRECO.match(_rotulo(e)) for e in elems if e["clicavel"]):
                    raise ErroPlay("pago")
            # diálogos da Play. Antes do toque em "Instalar" (que é o pedido da pessoa), só
            # "Pular"/"Agora não" e o aceite dos TERMOS DA PLAY no 1º uso — nunca um "Aceitar"
            # qualquer (permissões); depois do toque, também permissões antigas e "Continuar"
            if tocou:
                d = achar(elems, *ACEITAR) or achar(elems, *PULAR) if elems else None
            else:
                termos = any(TERMOS.search(_rotulo(e)) for e in elems or ())
                d = achar(elems, *PULAR) or (achar(elems, *ACEITAR_TERMOS) if termos else None)
            if d:
                if tocar(adb, d):
                    reconhecido = time.time()
            f = progresso_na_tela(elems) if elems else None
            if tocou and f is None:
                f = progresso_sessao(adb, pkg)
            if tocou and (f is not None or achar(elems, *CANCELAR)):
                reconhecido = time.time()
                progresso(f, "Baixando pela Google Play…" if f is None or f < 1 else "Instalando…")
            elif elems and achar(elems, *ABRIR, *DESINSTALAR):
                reconhecido = time.time()   # terminando de instalar
            if time.time() - reconhecido > SEM_RECONHECER:
                return mostrar_play()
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
        if sem_sessao >= 30:   # ~1 min sem sessão de instalação: a Play parou
            return False, "interrompido"
        progresso(f, "Baixando pela Google Play…")
        time.sleep(2)
    return False, "tempo esgotado"


def main(argv):
    try:
        if argv[:1] == ["conta"]:
            c = conta()
            print(c or "")
            return 0 if c else 1
        if argv[:1] == ["lancar"] and len(argv) > 1:
            return 0 if lancar(argv[1]) else 1
        if argv[:1] == ["abrir"]:
            return 0 if abrir(argv[1] if len(argv) > 1 else None) else 1
        if argv[:1] == ["entrar"]:
            c = entrar()
            print(c or "")
            return 0 if c else 1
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
