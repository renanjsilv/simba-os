#!/usr/bin/env python3
"""simba-android-janelas — deixa as janelas dos apps Android do tamanho certo e com cara de app.

Modo emulador: o Waydroid roda em janela única (multi_windows desligado) — o Android desenha a
tela inteira em RGB (vídeos funcionam; no modo "uma janela por app" a camada de vídeo YUV ia
direto ao compositor, que não aceita YUV, e o vídeo sumia) e a tela do Android acompanha o tamanho
da janela. Os apps abrem na janela única "Waydroid" (play.py lancar). Este serviço:
  - na primeira janela da sessão: escala do Android proporcional ao monitor, teclado virtual
    escondido com teclado físico e barras do Android escondidas (só o app aparece);
  - todas as janelas Android têm SEMPRE o mesmo tamanho (= tela do Android): em pé (celular
    9:16), deitado (16:10) ou maximizado. Botões da barra de título (plugin janelas-nativo):
    girar → `janelas.py girar`, maximizar → `janelas.py maximizar`, ✕ → `janelas.py fechar`;
  - fecha a janela única quando ela mostra a "casca" do celular (tela inicial, recentes): a
    pessoa nunca vê o Android inteiro — exceto enquanto o play.py é dono da janela (play.lock);
  - faxina: se um play.py morreu no meio (Loja fechada à força), desfaz o que ele deixou;
  - atalhos: os waydroid.<pacote>.desktop que o Waydroid recria (e as cópias deles na Área de
    trabalho) abrem pelo simba-android-abrir; apps de sistema do Android ficam fora do menu.

Escala e teclado pelo adb do Waydroid (rede interna waydroid0) com a chave do usuário,
autorizada uma vez pelo `android-root autorizar-adb`; a janela pelo simbactl. Sem root.

    simba-android-janelas                       serviço
    simba-android-janelas ajustar <pacote>      ajusta agora (testes)
    simba-android-janelas corrigir-atalho <arq> atalho de app Android → simba-android-abrir
"""
import fcntl
import json
import os
import re
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

PASTA = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state")) / "simba-android"
APPS = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share")) / "applications"
# apps do próprio Android: fora do menu (só os apps funcionam, o "celular" não aparece). A loja
# dos apps é a Aurora Store (com.aurora.store, fora destes prefixos: fica no menu); o
# com.android.vending agora é o microG Companion (sem tela útil) e as Configurações do microG
# (com.google.android.gms) também saem.
SISTEMA = ("com.android.", "org.lineageos.", "com.google.android.", "android.", "com.simba.inicio")
SISTEMA_MANTER = set()
AURORA = "com.aurora.store"
MICROG = "com.google.android.gms"
ALTURA_DP = 900   # altura útil da tela em dp: janela de celular fica com cara de celular

# estado compartilhado com o play.py
TRAVA = PASTA / "play.lock"          # dono da janela única (flock: solta sozinho se o processo morrer)
DONO = PASTA / "dono.json"           # quem tem a trava (informativo)
PEDIDO = PASTA / "pedido"            # alguém (abrir um app) quer a janela: o dono termina logo
OCULTO = PASTA / "play-oculto"       # instalação escondida: janela "Waydroid" nasce em special:
ANTES = PASTA / "play-antes.json"    # modo das janelas de antes do login (login deitado/max)
LOGIN_ANDROID = PASTA / "login-android"   # teclado virtual/barras mudados pelo login
ALVO = PASTA / "adb-alvo"            # último "ip:5555" que respondeu (botão voltar)
OCULTA = "special:simba-android"
IMERSAO = "immersive.full=*"         # sem barra de status nem de navegação: só o app
IME = "com.android.inputmethod.latin/.LatinIME"
# tela inicial do Simba: uma atividade preta e vazia no lugar do launcher do Android. Ao sair de um
# app (✕ do app, voltar até o fim, Início), o que aparece por um instante é preto — nunca o
# launcher, a gaveta de apps ou as Configurações — e o vigia fecha a janela. Fonte e build em
# ~/simba-os/android/simba-inicio (construir.sh, que lê INICIO_VERSAO daqui); instalada/atualizada
# por garantir_inicio() (adb install + set-home-activity, sem reiniciar) no preparo da Loja
# (apk/app.py) e no serviço simba-android-janelas.
INICIO_PKG = "com.simba.inicio"
INICIO = f"{INICIO_PKG}/.Inicio"
INICIO_APK = Path(__file__).resolve().parent / "simba-inicio.apk"
INICIO_VERSAO = 1   # versionCode do simba-inicio.apk (o construir.sh usa este número)
# telas "de celular": se uma delas estiver na frente da janela única, ela fecha
CASCAS = ("com.android.launcher3/", "com.android.settings/.FallbackHome", "RecentsActivity", f"{INICIO_PKG}/")
# ✕ na Aurora não mata os downloads dela; microG/Companion são serviços
NUNCA_MATAR = ("com.google.android.gms", "com.android.vending", "com.android.settings",
               "com.android.systemui", "com.google.android.gsf", AURORA, INICIO_PKG)
# o que está na frente durante o login do Google (para a faxina saber que a janela é do login)
LOGIN_PACOTES = ("com.google.android.gms/", "com.android.settings/", "com.google.android.setupwizard/",
                 "com.google.android.gsf.login/")


sys.path.insert(0, "/usr/share/simba-apps/idiomas")
try:
    from simba_i18n import t as _t  # noqa: E402
except ImportError:  # fora do Simba (testes)
    def _t(s, *a):
        for i, v in enumerate(a, 1):
            s = s.replace(f"%{i}", str(v))
        return s


def log(*a):
    print(*a, flush=True)


def _run(argv, timeout=20):
    """subprocess.run que nunca lança: devolve None em erro/tempo esgotado."""
    try:
        return subprocess.run(argv, capture_output=True, text=True, timeout=timeout)
    except (OSError, subprocess.SubprocessError):
        return None


ENDERECOS = Path("/var/lib/misc/dnsmasq.waydroid0.leases")   # o mesmo arquivo que o `waydroid status` lê


def ip_android():
    """Endereço do Android ligado, ou None. Lê o arquivo direto: o `waydroid status` custa 400 ms
    de processador, e é chamado várias vezes justo enquanto o Android liga."""
    try:
        campos = ENDERECOS.read_text().split()
        ip = campos[2] if len(campos) > 2 else ""
        if ip[:1].isdigit():
            return ip if sessao_dbus() not in ("STOPPED", None) else None
        return None   # ligando: ainda sem rede
    except OSError:
        pass
    r = _run(["waydroid", "status"])
    for l in (r.stdout if r else "").splitlines():
        if l.startswith("IP address:"):
            ip = l.split(":", 1)[1].strip()
            return ip if ip[:1].isdigit() else None
    return None


def responde(ip, porta=5555, limite=0.4):
    import socket   # noqa: PLC0415
    try:
        with socket.create_connection((ip, porta), timeout=limite):
            return True
    except OSError:
        return False


class Adb:
    def __init__(self):
        self.alvo = None

    def conectar(self):
        # o último endereço que respondeu quase sempre é o de agora: sem perguntar ao Waydroid
        try:
            alvo = ALVO.read_text().strip()
        except OSError:
            alvo = ""
        if alvo:
            self.alvo = alvo
            if self._estado() == "device":
                return True
        ip = ip_android()
        if not ip:
            self.alvo = None
            return False
        if not responde(ip):   # ainda ligando: o `adb connect` ficaria segundos esperando
            self.alvo = None
            return False
        self.alvo = f"{ip}:5555"
        for _ in range(2):
            r = _run(["adb", "connect", self.alvo], timeout=15)
            ok = bool(r) and "connected" in r.stdout and "unauthorized" not in r.stdout + r.stderr
            estado = self._estado() if ok else ""
            if estado == "device":
                try:
                    ALVO.write_text(self.alvo)   # para o botão voltar (rápido, sem waydroid status)
                except OSError:
                    pass
                return True
            # "offline" (o Android dormiu/acordou com a conexão aberta): o `adb connect` responde
            # "already connected" e o aparelho segue offline até um disconnect. Só nesse caso: um
            # disconnect por lentidão derrubaria os comandos de outros processos (Loja, vigia)
            if "offline" not in estado:
                return False
            _run(["adb", "disconnect", self.alvo], timeout=10)
        return False

    def _estado(self):
        r = _run(["adb", "-s", self.alvo, "get-state"], timeout=10)
        if not r:
            return ""
        return r.stdout.strip() if r.returncode == 0 else r.stderr.strip()

    def sh(self, *cmd, timeout=30):
        for _ in range(2):
            if not self.alvo and not self.conectar():
                return None
            r = _run(["adb", "-s", self.alvo, "shell", *cmd], timeout=timeout)
            if r is None:
                return None
            if r.returncode == 0:
                return r.stdout.replace("\r", "")
            if any(x in r.stderr for x in ("unauthorized", "not found", "offline", "closed")):
                self.alvo = None
                continue
            return None
        return None


def sessao_dbus():
    """Estado da sessão do Android pelo serviço do Waydroid (~15 ms, contra ~300 ms do
    `waydroid status`): "RUNNING", "FROZEN", "STOPPED"... ou None se não deu para saber."""
    r = _run(["gdbus", "call", "--system", "-d", "id.waydro.Container", "-o", "/ContainerManager",
              "-m", "id.waydro.ContainerManager.GetSession"], timeout=5)
    if not r or r.returncode:
        return None
    m = re.search(r"'state': '([A-Z]+)'", r.stdout)
    return m.group(1) if m else "STOPPED"


UNIDADE_SESSAO = "simba-android-sessao"
LIGAR = PASTA / "ligar.json"   # {"s": segundos que o Android levou para ligar da última vez}


def tempo_de_ligar():
    try:
        return min(max(float(json.loads(LIGAR.read_text())["s"]), 5), 90)
    except (OSError, ValueError, KeyError, TypeError):
        return 20.0


def ligar_android():
    """Liga a sessão do Android se está desligada (não espera). True se teve de ligar."""
    if sessao_dbus() not in ("STOPPED", None):
        return False
    try:   # conexão adb da sessão anterior: responderia "device" sem ninguém do outro lado
        _run(["adb", "disconnect", ALVO.read_text().strip()], timeout=5)
        ALVO.unlink()
    except OSError:
        pass
    _run(["systemctl", "--user", "reset-failed", UNIDADE_SESSAO], timeout=10)
    _run(["systemd-run", "--user", "--collect", f"--unit={UNIDADE_SESSAO}",
          "-p", "Description=Android (Waydroid) do Simba OS", "waydroid", "session", "start"], timeout=20)
    return True


def descongelar():
    _run(["gdbus", "call", "--system", "-d", "id.waydro.Container", "-o", "/ContainerManager",
          "-m", "id.waydro.ContainerManager.Unfreeze"], timeout=15)


def definir_modo_waydroid(valor):
    """waydroid.active_apps: "Waydroid" (tela única) ou "none" (nenhuma janela). Nunca lança.
    Descongela antes: com o contêiner congelado o `prop set` trava/recongela."""
    descongelar()
    r = _run(["waydroid", "prop", "set", "waydroid.active_apps", valor], timeout=30)
    return bool(r) and r.returncode == 0


# ---------------------------------------------------------------- trava (dono da janela única)

class Trava:
    """Quem mexe na janela única (abrir app, Aurora, instalação) pega esta trava antes.
    É um flock: se o processo morrer, o sistema solta sozinho e a faxina desfaz o resto."""

    def __init__(self, acao, registrar=True):
        self.acao, self.registrar, self.f = acao, registrar, None

    def tentar(self):
        PASTA.mkdir(parents=True, exist_ok=True)
        f = open(TRAVA, "a+")
        try:
            fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            f.close()
            return False
        self.f = f
        if self.registrar:
            try:
                DONO.write_text(json.dumps({"pid": os.getpid(), "acao": self.acao, "t": time.time()}))
            except OSError:
                pass
        return True

    def esperar(self, limite=None, cancelado=lambda: False, aviso=None, furar=False):
        """Espera a trava. furar=True (abrir um app): pede ao dono atual que termine logo."""
        fim = time.time() + limite if limite else None
        while not self.tentar():
            if furar:
                pedir_vez()
            if cancelado() or (fim and time.time() > fim):
                if furar:
                    PEDIDO.unlink(missing_ok=True)
                return False
            if aviso:
                aviso()
            time.sleep(0.3)
        if furar:
            PEDIDO.unlink(missing_ok=True)
        return True

    def soltar(self):
        if not self.f:
            return
        if self.registrar:
            DONO.unlink(missing_ok=True)
        try:
            fcntl.flock(self.f, fcntl.LOCK_UN)
            self.f.close()
        except OSError:
            pass
        self.f = None


def trava_livre():
    """Ninguém é dono da janela única agora?"""
    t = Trava("conferir", registrar=False)
    if not t.tentar():
        return False
    t.soltar()
    return True


def pedir_vez():
    PASTA.mkdir(parents=True, exist_ok=True)
    PEDIDO.write_text(str(time.time()))


def pedido():
    """Alguém pediu a janela (nos últimos 60 s)?"""
    try:
        return time.time() - PEDIDO.stat().st_mtime < 60
    except OSError:
        return False


# ---------------------------------------------------------------- Android: o que está na frente

def desenhou(adb, pkg):
    """A tela do app já apareceu (o Android marcou o primeiro desenho)? False também sem adb."""
    out = adb.sh("dumpsys", "activity", "activities", timeout=10) or ""
    m = re.search(r"topResumedActivity=\S+ u0 " + re.escape(pkg) + "/", out)
    if not m:
        return False
    for bloco in re.split(r"\* Hist\s+#", out)[1:]:
        if f" {pkg}/" in bloco.split("\n", 1)[0]:
            return "reportedDrawn=true" in bloco or "nowVisible=true" in bloco
    return False


def topo(adb):
    """Atividade na frente ("pacote/atividade") ou None se não deu para saber (sem adb, sem a
    linha topResumedActivity, "=null" durante uma troca de tela)."""
    out = adb.sh("dumpsys", "activity", "activities", timeout=10)
    if not out:
        return None
    for l in out.splitlines():
        if "topResumedActivity=" in l:
            m = re.search(r"u0 ([A-Za-z0-9._]+/[A-Za-z0-9._$]+)", l)
            return m.group(1) if m else None
    return None


_home = {"t": 0, "v": None}


def home_atual(adb):
    """Componente da tela inicial (HOME) do Android, com cache de 5 min."""
    if _home["v"] is None or time.time() - _home["t"] > 300:
        out = adb.sh("cmd", "package", "resolve-activity", "--brief", "-a", "android.intent.action.MAIN",
                     "-c", "android.intent.category.HOME", timeout=10) or ""
        comp = next((l.strip() for l in reversed(out.splitlines()) if "/" in l), None)
        if comp:
            _home.update(v=comp, t=time.time())
    return _home["v"]


def _completo(comp):
    """"pacote/.Atividade" → "pacote/pacote.Atividade" (o dumpsys e o resolve-activity abreviam)."""
    pkg, _, atv = (comp or "").partition("/")
    return f"{pkg}/{pkg}{atv}" if atv.startswith(".") else comp


def e_casca(adb, top):
    """A atividade na frente é a "casca" do celular (tela inicial de qualquer launcher, recentes)?
    A HOME descoberta compara a ATIVIDADE exata: com duas telas iniciais sem padrão, o Android
    responde o seletor (android/…ResolverActivity) — aí ela é ignorada, senão todo diálogo do
    pacote "android" (ChooserActivity de compartilhar, por exemplo) fecharia a janela."""
    if not top:
        return False
    if any(x in top for x in CASCAS):
        return True
    h = home_atual(adb)
    if not h or h.startswith("android/") or "ResolverActivity" in h:
        return False
    return _completo(top) == _completo(h)


# ---------------------------------------------------------------- monitor e tamanho

def monitor():
    """(x, y, largura, altura) úteis do monitor em foco (sem a barra), em pixels lógicos."""
    r = _run(["simbactl", "monitors", "-j"], timeout=10)
    try:
        mons = json.loads(r.stdout) if r else []
    except ValueError:
        return None
    m = next((m for m in mons if m.get("focused")), mons[0] if mons else None)
    if not m:
        return None
    esc = m.get("scale") or 1
    w, h = round(m["width"] / esc), round(m["height"] / esc)
    res = m.get("reserved") or [0, 0, 0, 0]   # esquerda, topo, direita, baixo
    return m["x"] + res[0], m["y"] + res[1], w - res[0] - res[2], h - res[1] - res[3]


def _versao_instalada(adb):
    out = adb.sh("dumpsys", "package", INICIO_PKG, timeout=15)
    if out is None:
        return None
    m = re.search(r"versionCode=(\d+)", out)
    return int(m.group(1)) if m else 0


def _home_na_pilha(adb):
    """Atividades das tarefas "home" que o Android já tem abertas (a que ele retoma ao ir para
    a tela inicial), sem a FallbackHome do boot. None se não respondeu."""
    out = adb.sh("dumpsys", "activity", "recents", timeout=15)
    if out is None:
        return None
    return [m.group(1) for m in re.finditer(r"type=home [AI]=(?:\d+:)?([A-Za-z0-9._]+)", out)
            if "FallbackHome" not in m.group(0)]


def garantir_inicio(adb):
    """Tela inicial preta do Simba como HOME do Android (ver INICIO_PKG). Só adb install,
    cmd package set-home-activity e, sem janela aberta, troca a tarefa HOME que já estava na
    pilha (senão o Android seguiria retomando o launcher antigo até reiniciar). Não reinicia
    nada. Devolve True se a tela preta é a HOME."""
    if not INICIO_APK.exists() or (not adb.alvo and not adb.conectar()):
        return False
    versao = _versao_instalada(adb)
    if versao is None:
        return False
    if versao < INICIO_VERSAO:
        r = _run(["adb", "-s", adb.alvo, "install", "-r", str(INICIO_APK)], timeout=120)
        if not r or "Success" not in r.stdout:
            log(f"tela inicial do Simba: não instalou ({(r.stdout + r.stderr).strip()[-200:] if r else 'adb'})")
            return False
        log(f"tela inicial do Simba instalada (versão {INICIO_VERSAO})")
    if home_atual(adb) != INICIO:
        adb.sh("cmd", "package", "set-home-activity", INICIO, timeout=15)
        _home.update(v=None, t=0)
    ok = home_atual(adb) == INICIO
    if not ok:
        log(f"tela inicial do Simba: não virou a HOME ({_home['v']})")
        return False
    pilha = _home_na_pilha(adb)   # a 1ª é a que o Android retoma; as outras são registros parados
    if pilha and pilha[0] != INICIO_PKG:
        if janelas_android(estrito=True) == []:   # com janela aberta, apareceria: fica para depois
            for p in set(pilha) - {INICIO_PKG}:
                adb.sh("am", "force-stop", p, timeout=15)
            adb.sh("am", "start", "-a", "android.intent.action.MAIN", "-c", "android.intent.category.HOME",
                   timeout=15)
            log(f"tela inicial do Simba: tarefa HOME antiga ({', '.join(sorted(set(pilha)))}) trocada")
        else:
            return False   # o serviço tenta de novo quando não houver janela
    return True


# permissões que a Aurora e o microG pediriam num diálogo no 1º uso: dadas pelo adb (shell pode
# conceder permissões de execução e appops), para a instalação escondida não parar num diálogo e
# o Self-Check do microG ficar verde. Só as que cada um declara (o pm ignora as outras).
PERMISSOES_LOJAS = {
    AURORA: ("android.permission.POST_NOTIFICATIONS",),
    MICROG: ("android.permission.ACCESS_COARSE_LOCATION", "android.permission.ACCESS_FINE_LOCATION",
             "android.permission.ACCESS_BACKGROUND_LOCATION", "android.permission.READ_PHONE_STATE",
             "android.permission.GET_ACCOUNTS", "android.permission.POST_NOTIFICATIONS"),
    "com.android.vending": ("android.permission.POST_NOTIFICATIONS",),
}
_lojas = {"ok": False}


def garantir_lojas(adb):
    """Aurora pode instalar apps (appop REQUEST_INSTALL_PACKAGES) e notificar; microG com as
    permissões do Self-Check e fora da economia de bateria (notificações push). Idempotente e
    barato (uma vez por processo depois de dar certo); nada lança. False se a Aurora não está."""
    if _lojas["ok"]:
        return True
    if not (adb.sh("pm", "path", AURORA, timeout=15) or "").strip():
        return False
    adb.sh("appops", "set", AURORA, "REQUEST_INSTALL_PACKAGES", "allow", timeout=15)
    for pkg, perms in PERMISSOES_LOJAS.items():
        if pkg != AURORA and not (adb.sh("pm", "path", pkg, timeout=15) or "").strip():
            continue
        for perm in perms:
            adb.sh("pm", "grant", pkg, perm, timeout=15)
    for pkg in (MICROG, AURORA):
        adb.sh("cmd", "deviceidle", "whitelist", f"+{pkg}", timeout=15)
    _lojas["ok"] = "allow" in (adb.sh("appops", "get", AURORA, "REQUEST_INSTALL_PACKAGES", timeout=15) or "")
    return _lojas["ok"]


def imersao(adb):
    """Barras do Android escondidas (o `waydroid app launch` volta a mostrar a de navegação)."""
    if (adb.sh("settings", "get", "global", "policy_control") or "").strip() != IMERSAO:
        adb.sh("settings", "put", "global", "policy_control", IMERSAO)


def soltar_resolucao(adb):
    """Tira a resolução forçada que tenha ficado gravada: a tela do Android é sempre a da janela.
    Com ela o app aparece deitado e espremido e, na próxima vez que o Android liga, a interface
    dele cai no meio e a partida demora uns 10 s a mais. False: o Android não respondeu."""
    forcado = adb.sh("settings", "get", "global", "display_size_forced")
    if forcado is None:
        return False
    if forcado.strip() not in ("", "null"):
        if adb.sh("wm", "size", "reset") is None:
            return False
        log(f"resolução forçada retirada ({forcado.strip()})")
    return True


def ajustar_tela(adb):
    mon = monitor()
    if not mon:
        return False
    # pelo monitor, não pela tela do Android (ela muda junto com a janela)
    dens = max(120, round(mon[3] * 160 / ALTURA_DP))
    atual = adb.sh("settings", "get", "secure", "display_density_forced")
    if atual is None:
        return False   # ainda ligando: quem chama tenta de novo na próxima janela
    if atual.strip() != str(dens):
        adb.sh("wm", "density", str(dens))
        log(f"escala do Android: {dens} dpi")
    if not soltar_resolucao(adb):
        return False
    adb.sh("settings", "put", "secure", "show_ime_with_hard_keyboard", "0")
    imersao(adb)
    # o app decide a própria orientação (forçar deitado foi desfeito a pedido do usuário)
    if "true" in (adb.sh("wm", "get-ignore-orientation-request") or ""):
        adb.sh("wm", "set-ignore-orientation-request", "false")
    adb.sh("settings", "delete", "global", "force_resizable_activities")
    return True


BARRA = 32   # barra de título do plugin janelas-nativo (desenhada acima do conteúdo)
MODO = PASTA / "modo.json"   # {"orientacao": "retrato"|"paisagem", "max": bool}
# orientação de cada app: a do APK (screenOrientation da atividade principal, como o
# desenvolvedor pensou) e a escolha da pessoa no botão girar, que vale mais
ORIENTACOES = PASTA / "orientacoes.json"   # {pkg: {"apk": ..., "mtime": ..., "escolha": ...}}
DADOS_ANDROID = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share")) / "waydroid/data/app"


FRENTE = PASTA / "frente"   # pacote do app na janela única: a barra mostra o nome e o ícone dele


def gravar_frente(pkg):
    try:
        if FRENTE.exists() and FRENTE.read_text().strip() == (pkg or ""):
            if time.time() - FRENTE.stat().st_mtime > 3600:
                os.utime(FRENTE)   # a data diz quando foi o último uso (play.vale_aquecer)
            return
        PASTA.mkdir(parents=True, exist_ok=True)
        novo = FRENTE.with_suffix(".novo")
        novo.write_text((pkg or "") + "\n")
        novo.replace(FRENTE)
    except OSError:
        pass


def modo():
    try:
        m = json.loads(MODO.read_text())
    except (OSError, ValueError):
        m = {}
    return {"orientacao": m.get("orientacao", "retrato"), "max": bool(m.get("max"))}


def gravar_modo(m):
    MODO.parent.mkdir(parents=True, exist_ok=True)
    MODO.write_text(json.dumps(m))


def alvo():
    """(x, y, largura, altura) do CONTEÚDO de toda janela Android; x/y None = centralizar.
    Todas as janelas Android têm sempre o mesmo tamanho: é o tamanho da tela do Android."""
    mon = monitor()
    if not mon:
        return None
    mx, my, mw, mh = mon
    m = modo()
    util = mh - BARRA
    if m["max"]:
        return mx, my + BARRA, mw, util
    if m["orientacao"] == "paisagem":
        w = mw * 80 // 100
        h = w * 10 // 16
        if h > util * 92 // 100:
            h = util * 92 // 100
            w = h * 16 // 10
    else:
        h = util * 92 // 100
        w = h * 9 // 16
    return None, None, w, h


TAMANHO = PASTA / "tamanho"   # "L A": lido pelo janelas.lua (regra de nascimento)
_publicado = None


def publicar_tamanho(a=None):
    """Faz toda janela Android nova NASCER com o tamanho atual (regra do compositor via
    janelas.android_tamanho). Sem isso a janela nova vem de outro tamanho, o Waydroid ajusta a
    tela do Android a ela antes de fotografar a anterior e o Android cai ("Box doesn't fit")."""
    global _publicado
    a = a or alvo()
    if not a or _publicado == (a[2], a[3]):
        return
    TAMANHO.parent.mkdir(parents=True, exist_ok=True)
    TAMANHO.write_text(f"{a[2]} {a[3]}\n")
    _run(["simbactl", "dispatch", f"janelas.android_tamanho({a[2]}, {a[3]})"], timeout=5)
    _publicado = (a[2], a[3])


def e_android(c):
    return str(c.get("class", "")).startswith("waydroid.") or c.get("class") == "Waydroid"


def janelas_android(estrito=False):
    """Janelas Android abertas. Se o simbactl falhar: [] (ou None com estrito, para quem não pode
    confundir "não sei" com "não há janela")."""
    r = _run(["simbactl", "clients", "-j"], timeout=5)
    try:
        cli = json.loads(r.stdout) if r else None
    except ValueError:
        cli = None
    if not isinstance(cli, list):
        return None if estrito else []
    return [c for c in cli if isinstance(c, dict) and e_android(c)]


def _disp(cmd):
    _run(["simbactl", "dispatch", cmd], timeout=5)


def aplicar(c, a, forcar_posicao=False):
    """Põe a janela c no tamanho-alvo a. Devolve True se mudou algo."""
    jan = f"address:{c['address']}"
    x, y, w, h = a
    mudou = False
    if c.get("fullscreen"):
        _disp(f"simba.dsp.window.fullscreen_state({{ internal = 0, client = 0, window = '{jan}' }})")
    if not c.get("floating"):
        _disp(f"simba.dsp.window.float({{ action = 'set', window = '{jan}' }})")
    if list(c.get("size", [])) != [w, h]:
        _disp(f"simba.dsp.window.resize({{ x = {w}, y = {h}, window = '{jan}' }})")
        mudou = True
    if x is not None and list(c.get("at", [])) != [x, y]:
        _disp(f"simba.dsp.window.move({{ x = {x}, y = {y}, window = '{jan}' }})")
    elif x is None and (mudou or forcar_posicao):
        _disp(f"simba.dsp.window.center({{ window = '{jan}' }})")
    return mudou


def aplicar_todas(forcar_posicao=False):
    a = alvo()
    if not a:
        return
    publicar_tamanho(a)
    for c in janelas_android():
        aplicar(c, a, forcar_posicao)


def _orientacoes():
    try:
        d = json.loads(ORIENTACOES.read_text())
        return d if isinstance(d, dict) else {}
    except (OSError, ValueError):
        return {}


def _gravar_orientacoes(d):
    try:
        ORIENTACOES.parent.mkdir(parents=True, exist_ok=True)
        ORIENTACOES.write_text(json.dumps(d))
    except OSError:
        pass


def _apk_instalado(pkg):
    """base.apk do app instalado no Android (a pasta de dados do Waydroid é legível pela
    pessoa): lido daqui, sem adb."""
    return next(iter(sorted(DADOS_ANDROID.glob(f"*/{pkg}-*/base.apk"), key=lambda p: -p.stat().st_mtime)), None)


def _orientacao_apk(caminho):
    """'retrato' | 'paisagem' | 'livre' do manifesto (apk_info.Apk.orientacao)."""
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    import apk_info
    return apk_info.Apk(str(caminho)).orientacao()


def orientacao_do_app(pkg):
    """Orientação em que o app abre: a escolhida pela pessoa (botão girar) ou a do
    desenvolvedor (manifesto). Sem preferência declarada ("livre"): em pé, como um celular."""
    d = _orientacoes()
    e = d.get(pkg) or {}
    if e.get("escolha") in ("retrato", "paisagem"):
        return e["escolha"]
    apk = _apk_instalado(pkg)
    if apk:
        mt = apk.stat().st_mtime
        if e.get("mtime") != mt or "apk" not in e:   # app atualizado: lê de novo
            try:
                e = {**e, "apk": _orientacao_apk(apk), "mtime": mt}
            except Exception as ex:  # noqa: BLE001
                log(f"{pkg}: orientação do APK ilegível ({ex})")
                e = {**e, "apk": "livre", "mtime": mt}
            d[pkg] = e
            _gravar_orientacoes(d)
    return "paisagem" if e.get("apk") == "paisagem" else "retrato"


def lembrar_orientacao(pkg, ori):
    d = _orientacoes()
    d[pkg] = {**(d.get(pkg) or {}), "escolha": ori}
    _gravar_orientacoes(d)


def preparar_orientacao(pkg):
    """Antes de abrir `pkg` (com a trava, ANTES de a janela aparecer): a tela do Android vira
    a orientação do app. Mudar o tamanho com a janela aberta derruba o Android, por isso, se ela
    estiver aberta (outro app), fecha antes — o app novo vai ocupá-la de qualquer jeito.
    Devolve True se mudou."""
    quer = orientacao_do_app(pkg)
    m = modo()
    if m["orientacao"] == quer and not (m["max"] and quer == "retrato"):
        return False
    if any(c.get("class") == "Waydroid" for c in janelas_android()):
        definir_modo_waydroid("none")
        fim = time.time() + 8
        while janelas_android() and time.time() < fim:
            time.sleep(0.3)
    gravar_modo({"orientacao": quer, "max": m["max"] and quer == "paisagem"})
    aplicar_todas(forcar_posicao=True)
    publicar_tamanho()
    log(f"{pkg}: abre {'deitado' if quer == 'paisagem' else 'em pé'}")
    return True


def girar():
    """Botão de orientação: em pé ↔ deitado (sai do maximizado). O app que aceita paisagem
    passa a ocupar a janela deitada inteira; o que só funciona em pé fica com faixas.
    A escolha fica guardada para o app da frente: ele volta a abrir assim."""
    m = modo()
    m["orientacao"] = "retrato" if (m["orientacao"] == "paisagem" and not m["max"]) else "paisagem"
    m["max"] = False
    top = topo(Adb()) if any(c.get("class") == "Waydroid" for c in janelas_android()) else None
    if reabrir_unica(lambda: gravar_modo(m)):
        log(f"orientação: {m['orientacao']}")
        pkg = (top or "").split("/")[0]
        if pkg and not e_casca(Adb(), top) and not pkg.startswith(SISTEMA):
            lembrar_orientacao(pkg, m["orientacao"])
            log(f"{pkg}: passa a abrir {'deitado' if m['orientacao'] == 'paisagem' else 'em pé'}")


def maximizar():
    """Botão maximizar: ocupa a área útil inteira (deitado) ↔ volta ao tamanho de antes."""
    m = modo()
    m["max"] = not m["max"]
    if reabrir_unica(lambda: gravar_modo(m)):
        log("maximizado" if m["max"] else "restaurado")


def voltar():
    """Botão "voltar" da barra de título (sem a barra de navegação do Android): tecla Voltar.
    Direto pelo último endereço do adb (sem `waydroid status`/connect: cada clique conta)."""
    try:
        alvo = ALVO.read_text().strip()
    except OSError:
        alvo = ""
    if alvo:
        r = _run(["adb", "-s", alvo, "shell", "input", "keyevent", "4"], timeout=5)
        if r and r.returncode == 0:
            return True
    return Adb().sh("input", "keyevent", "4", timeout=10) is not None


def fechar(pkg):
    """Botão ✕ / Super+W de um app Android. Fechar a janela pelo compositor derruba o Android ao
    abrir o próximo app (o Waydroid tenta fotografar a janela que sumiu), por isso:
      - janela única: encerra o app da frente (como tirá-lo dos recentes) e fecha a janela
        (active_apps = none). Nunca encerra a Aurora, o microG, Configurações ou a
        interface do Android — ✕ na Aurora mataria os downloads —, nem nada
        enquanto o play.py é dono da janela: aí só fecha a janela (ele vê e termina);
      - janela de um app (modo antigo): encerra o app no Android."""
    adb = Adb()
    if pkg == "Waydroid":
        top = topo(adb) if trava_livre() else None
        alvo_pkg = top.split("/")[0] if top else None
        if alvo_pkg and not alvo_pkg.startswith(NUNCA_MATAR) and not e_casca(adb, top):
            adb.sh("am", "force-stop", alvo_pkg)
        else:
            alvo_pkg = None
        definir_modo_waydroid("none")
        log(f"Waydroid: fechado ({alvo_pkg or 'só a janela'})")
        return True
    if not re.fullmatch(r"[A-Za-z0-9._]+", pkg or ""):
        return False
    ok = pkg.startswith(NUNCA_MATAR) or adb.sh("am", "force-stop", pkg) is not None
    if not ok:  # sem adb: último recurso
        for c in janelas_android():
            if c["class"] == f"waydroid.{pkg}":
                _disp(f"simba.dsp.window.close({{ window = 'address:{c['address']}' }})")
    log(f"{pkg}: fechado" + ("" if ok else " (pela janela)"))
    return True


def ajustar_app(pkg, endereco):
    """Janela nova: tamanho-alvo exato (o de todas as janelas Android) e posição.
    Diferença de 1 px já derruba tudo: ao trocar de app o Waydroid guarda uma foto da janela
    com o tamanho da tela do Android, o compositor recusa se não couber ("wp_viewport: Box
    doesn't fit"), desconecta o Waydroid e o Android cai."""
    a = alvo()
    c = next((c for c in janelas_android() if c["address"].removeprefix("0x") == endereco.removeprefix("0x")), None)
    if a and c:
        aplicar(c, a, forcar_posicao=True)
    log(f"{pkg}: janela {a[2]}x{a[3]}" if a else f"{pkg}: janela aberta")
    return True


def eventos():
    sig = os.environ.get("SIMBA_INSTANCIA")
    run = os.environ.get("XDG_RUNTIME_DIR", f"/run/user/{os.getuid()}")
    if not sig:
        dirs = sorted(Path(run, "compositor").glob("*/.socket2.sock"), key=lambda p: p.stat().st_mtime)
        caminho = str(dirs[-1]) if dirs else None
    else:
        caminho = f"{run}/compositor/{sig}/.socket2.sock"
    if not caminho:
        raise SystemExit("Simba não encontrado")
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.connect(caminho)
    buf = b""
    while True:
        d = s.recv(4096)
        if not d:
            raise SystemExit("Simba fechou o socket de eventos")   # systemd reinicia (on-failure)
        buf += d
        while b"\n" in buf:
            linha, buf = buf.split(b"\n", 1)
            yield linha.decode(errors="replace")


def reabrir_unica(mudar):
    """Girar/maximizar com a janela única aberta: redimensionar a janela viva faz o Android não
    acompanhar e cair. Fecha a janela, muda o modo e reabre (o app continua onde estava).
    Com a trava: login/instalação/abertura em andamento → não mexe (tente de novo depois)."""
    t = Trava("girar")
    if not t.tentar():
        log("janela ocupada (login, instalação ou app abrindo): girar/maximizar ignorado")
        _run(["notify-send", "-a", _t("Android"), "-i", "simba-android", _t("Aguarde um instante"),
              _t("O Android está abrindo um app, um login ou uma instalação. Tente girar de novo em seguida.")],
             timeout=5)
        return False
    try:
        unica = any(c.get("class") == "Waydroid" for c in janelas_android())
        if unica:
            definir_modo_waydroid("none")
            fim = time.time() + 8
            while janelas_android() and time.time() < fim:
                time.sleep(0.3)
        mudar()
        aplicar_todas(forcar_posicao=True)
        if unica:
            definir_modo_waydroid("Waydroid")
        return True
    finally:
        t.soltar()


def vigiar_tela_unica(adb, android, _ult={"t": 0, "vezes": 0}):
    """Janela "Waydroid" mostrando a "casca" do celular (tela inicial, recentes) → fecha
    (waydroid.active_apps = none): a pessoa nunca vê o Android inteiro.
    Não fecha enquanto o play.py é dono da janela (ele abre o app ANTES de mostrar a janela e
    cuida do login/instalação), nem quando não dá para saber o que está na frente."""
    if not any(c.get("class") == "Waydroid" for c in android) or not trava_livre():
        _ult["vezes"] = 0
        return
    if time.time() - _ult["t"] < 0.3:
        return
    _ult["t"] = time.time()
    top = topo(adb)
    if not e_casca(adb, top):
        _ult["vezes"] = 0
        if top:
            gravar_frente(top.split("/")[0])
        return   # um app na frente, ou não sei: não arrisca
    # Duas leituras seguidas (~0,4 s): um app que troca de tarefa no splash (abre a atividade
    # principal numa tarefa nova) passa um instante pela tela inicial — fechar na 1ª leitura
    # matava a janela dele. Com a tela inicial do Simba (preta) essa espera não mostra nada.
    _ult["vezes"] += 1
    if _ult["vezes"] < 2:
        return
    _ult["vezes"] = 0
    definir_modo_waydroid("none")
    log(f"tela inicial do Android na janela única ({top}): fechada")


# ---------------------------------------------------------------- login e faxina

def janela_do_login(adb):
    """A janela única aberta ainda é a do login (Google/Configurações na frente)? Sem certeza
    (adb fora, troca de tela), responde que não: melhor adiar a restauração que fechar o app
    que a pessoa abriu."""
    top = topo(adb)
    return bool(top) and top.startswith(LOGIN_PACOTES)


def restaurar_login(adb, pode_fechar=lambda adb: True, timeout=15):
    """Desfaz o que o login mudou, cada passo isolado (nada aqui lança):
      - Android (teclado virtual ligado e escolhido, barras escondidas): só esquece a marca
        quando o adb respondeu — Android desligado = tenta de novo depois;
      - tamanho das janelas de antes do login: só com a janela fechada (mudar o tamanho com ela
        aberta derruba o Android). Com uma janela aberta, só a fecha se pode_fechar(adb) — na
        faxina, só se ela ainda é a do login abandonado; se for um app da pessoa, adia."""
    if LOGIN_ANDROID.exists():
        ok = True
        for cmd in (("ime", "enable", IME), ("ime", "set", IME),
                    ("settings", "put", "global", "policy_control", IMERSAO)):
            try:
                ok = adb.sh(*cmd, timeout=timeout) is not None and ok
            except Exception:  # noqa: BLE001
                ok = False
        if ok:
            LOGIN_ANDROID.unlink(missing_ok=True)
    if not ANTES.exists():
        return
    try:
        js = janelas_android(estrito=True)
        if js is None:
            return   # simbactl falhou: não sei se há janela aberta
        if js:
            if not pode_fechar(adb):
                return   # app da pessoa na janela (maximizada): restaura quando ela fechar
            definir_modo_waydroid("none")
            fim = time.time() + 8
            while janelas_android(estrito=True) != [] and time.time() < fim:
                time.sleep(0.3)
        if janelas_android(estrito=True) == []:
            try:
                gravar_modo(json.loads(ANTES.read_text()))
            except (OSError, ValueError):
                pass
            ANTES.unlink(missing_ok=True)
            aplicar_todas(forcar_posicao=True)
    except Exception as e:  # noqa: BLE001
        log(f"restaurar login: {e}")


_faxina = {"t": 0}


def faxina(adb):
    """Um play.py morreu sem limpar (Loja fechada à força, sessão encerrada): com a trava livre,
    desfaz o que ficou — janela escondida aberta (active_apps = none), modo do login
    (deitado/maximizado), teclado virtual desligado, barras do Android. Devolve True se agiu."""
    if not (OCULTO.exists() or ANTES.exists() or LOGIN_ANDROID.exists() or DONO.exists()):
        return False
    if time.time() - _faxina["t"] < 5:
        return False   # Android desligado: não martelar o adb
    _faxina["t"] = time.time()
    t = Trava("faxina", registrar=False)
    if not t.tentar():
        return False   # dono vivo: não é lixo
    descongelar()   # congelado, cada adb esperaria o prazo inteiro segurando a trava
    try:
        DONO.unlink(missing_ok=True)
        if OCULTO.exists():
            if any(c.get("class") == "Waydroid" for c in janelas_android()):
                definir_modo_waydroid("none")
            OCULTO.unlink(missing_ok=True)
            log("faxina: instalação escondida abandonada fechada")
        if ANTES.exists() or LOGIN_ANDROID.exists():
            restaurar_login(adb, pode_fechar=janela_do_login, timeout=5)
            log("faxina: login abandonado desfeito" + ("" if not (ANTES.exists() or LOGIN_ANDROID.exists())
                                                        else " (parte fica para depois)"))
    finally:
        t.soltar()
    return True


# ---------------------------------------------------------------- atalhos (.desktop)

def _keyfile(caminho):
    from gi.repository import GLib
    k = GLib.KeyFile()
    k.load_from_file(str(caminho), GLib.KeyFileFlags.KEEP_COMMENTS | GLib.KeyFileFlags.KEEP_TRANSLATIONS)
    return k


def _reparar(caminho):
    """.desktop corrompido pela versão de 2026-11-30 (sobra "[pt_BR]=…" da ação removida por
    regex): fica só o grupo [Desktop Entry], até a primeira linha inválida."""
    linhas, dentro = [], False
    for l in caminho.read_text(errors="replace").splitlines():
        if l.strip() == "[Desktop Entry]":
            dentro = True
            linhas.append(l)
            continue
        if not dentro:
            continue
        if l.startswith("[") or (l.strip() and "=" not in l and not l.startswith("#")):
            break
        linhas.append(l)
    if not dentro:
        return False
    caminho.write_text("\n".join(linhas).rstrip("\n") + "\n")
    return True


def corrigir_atalho(caminho, pkg=None):
    """Atalho de um app Android da pessoa: abre pelo simba-android-abrir (janela única) e sem a
    ação "App Settings" (abre as Configurações do Android inteiras pelo `waydroid app intent`).
    Pelo GLib.KeyFile — editar o texto com regex corrompeu atalhos com Name[pt_BR] na ação.
    Devolve True se mudou o arquivo."""
    from gi.repository import GLib
    caminho = Path(caminho)
    mudou = False
    try:
        k = _keyfile(caminho)
    except GLib.Error:
        if not _reparar(caminho):
            return False
        try:
            k = _keyfile(caminho)
        except GLib.Error:
            return False
        mudou = True
    try:
        exe = k.get_string("Desktop Entry", "Exec")
    except GLib.Error:
        exe = ""
    m = re.match(r"^(?:waydroid app launch|simba-android-abrir) ([A-Za-z0-9._]+)\s*$", exe)
    if not m:
        if mudou:
            k.save_to_file(str(caminho))
        return mudou
    novo = f"simba-android-abrir {pkg or m.group(1)}"
    if exe != novo:
        k.set_string("Desktop Entry", "Exec", novo)
        mudou = True
    if k.has_group("Desktop Action app-settings"):
        k.remove_group("Desktop Action app-settings")
        mudou = True
    try:
        acoes = [a for a in k.get_string_list("Desktop Entry", "Actions") if a]
    except GLib.Error:
        acoes = None
    if acoes is not None and "app-settings" in acoes:
        acoes.remove("app-settings")
        if acoes:
            k.set_string_list("Desktop Entry", "Actions", acoes)
        else:
            k.remove_key("Desktop Entry", "Actions")
        mudou = True
    if mudou:
        k.save_to_file(str(caminho))
    return mudou


_area_dir = []


def _area():
    if not _area_dir:
        r = _run(["xdg-user-dir", "DESKTOP"], timeout=5)
        _area_dir.append(Path((r.stdout.strip() if r else "") or Path.home() / "Desktop"))
    return _area_dir[0]


def esconder_sistema(_cache={"mtime": None, "area": None}):
    """Tira do menu a interface completa do Android ("Waydroid") e os apps de sistema
    (Configurações, Contatos, Arquivos...): por eles a pessoa navegaria pelo Android inteiro.
    Atalhos dos apps da pessoa (menu e cópias na Área de trabalho) abrem pelo simba-android-abrir.
    O Waydroid recria os atalhos a cada sessão, por isso é conferido sempre (barato: só
    relê a pasta quando ela muda)."""
    try:
        mt = APPS.stat().st_mtime
    except OSError:
        mt = None
    if mt is not None and mt != _cache["mtime"]:
        sobrepor = APPS / "Waydroid.desktop"   # o do pacote waydroid, sobreposto pelo do usuário
        if not sobrepor.exists() and Path("/usr/share/applications/Waydroid.desktop").exists():
            try:
                sobrepor.write_text("[Desktop Entry]\nType=Application\nName=Waydroid\nExec=waydroid\nNoDisplay=true\n")
            except OSError:
                pass
        for f in APPS.glob("waydroid.*.desktop"):
            pkg = f.name[9:-8]
            try:
                if pkg in SISTEMA_MANTER or not pkg.startswith(SISTEMA):
                    if corrigir_atalho(f, pkg):
                        log(f"{pkg}: atalho abre pelo simba-android-abrir")
                    continue
                t = f.read_text()
                if "\nNoDisplay=true" not in t:
                    t = t.replace("[Desktop Entry]\n", "[Desktop Entry]\nNoDisplay=true\n", 1)
                    f.write_text(t)
                    log(f"{pkg}: fora do menu (app de sistema do Android)")
            except Exception as e:  # noqa: BLE001
                log(f"{pkg}: atalho: {e}")
        try:
            _cache["mtime"] = APPS.stat().st_mtime
        except OSError:
            pass
    # cópias na Área de trabalho (o atalho-area copia o .desktop do menu)
    area = _area()
    try:
        amt = area.stat().st_mtime
    except OSError:
        return
    if amt == _cache["area"]:
        return
    for f in area.glob("*.desktop"):
        try:
            t = f.read_text(errors="replace")
            if ("waydroid app launch" in t or "Desktop Action app-settings" in t or "\n[pt_BR]=" in t) \
                    and corrigir_atalho(f):
                os.chmod(f, 0o755)   # o save_to_file recria o arquivo: sem +x/confiável não abre
                _run(["gio", "set", str(f), "metadata::trusted", "true"], timeout=5)
                log(f"área de trabalho: {f.name} abre pelo simba-android-abrir")
        except Exception as e:  # noqa: BLE001
            log(f"área de trabalho: {f.name}: {e}")
    try:
        _cache["area"] = area.stat().st_mtime
    except OSError:
        pass


# ---------------------------------------------------------------- serviço

_inicio = {"ok": False, "t": 0, "falhas": 0}


def inicio(adb):
    """Põe a tela inicial preta no lugar (garantir_inicio) uma vez por sessão do serviço, só sem
    janela Android e com a trava (um app abrindo nesse instante veria a troca de HOME). Tenta de
    novo a cada minuto enquanto não der (Android desligado, adb fora)."""
    if _inicio["ok"] or _inicio["falhas"] >= 10 or time.time() - _inicio["t"] < 60:
        return
    _inicio["t"] = time.time()
    if not ip_android():
        return   # Android desligado
    t = Trava("tela inicial", registrar=False)
    if not t.tentar():
        return
    try:
        descongelar()   # sem janela o Waydroid congela: cada adb esperaria o prazo com a trava
        if (adb.sh("getprop", "sys.boot_completed", timeout=5) or "").strip() != "1":
            return
        _inicio["ok"] = garantir_inicio(adb)
        try:
            garantir_lojas(adb)   # Aurora/microG sem diálogos de permissão no 1º uso
        except Exception as e:  # noqa: BLE001
            log(f"lojas: {e}")
        if not _inicio["ok"] and janelas_android(estrito=True) == []:
            _inicio["falhas"] += 1   # falhou sem janela aberta (ex.: APK com outra chave)
            if _inicio["falhas"] >= 10:
                log("tela inicial do Simba: desisto até o serviço reiniciar (veja as mensagens acima)")
    finally:
        t.soltar()


_android_abertas = set()    # endereços (sem 0x) das janelas Android, mantidos pelos eventos do compositor
_acordar = threading.Event()
_conferir = {"t": 0.0}


_ligada = {"t": -99.0, "v": False}


def sessao_ligada():
    """O Android está ligado (mesmo dormindo)? Conferido a cada 15 s."""
    if time.monotonic() - _ligada["t"] > 15:
        _ligada.update(t=time.monotonic(), v=sessao_dbus() not in ("STOPPED",))
    return _ligada["v"]


def guardar_tamanho():
    """Laço do vigia: devolve o tamanho-alvo às janelas Android que alguém redimensionou/pôs em
    tela cheia (Super+↑, arrastar a borda...) — sem isso a próxima troca de app derruba o
    Android (ver ajustar_app) —, fecha a "casca" do celular, faz a faxina e cuida dos atalhos."""
    import threading

    def volta(adb):
        if _android_abertas or time.monotonic() >= _conferir["t"]:
            android = janelas_android()
            _android_abertas.clear()
            _android_abertas.update(str(c.get("address", "")).removeprefix("0x") for c in android)
            _conferir["t"] = time.monotonic() + 60   # confere de vez em quando (evento perdido)
        else:
            android = []
        try:
            vigiar_tela_unica(adb, android)
        except Exception as e:  # noqa: BLE001
            log(f"tela única: {e}")
        a = alvo() if android else None
        if a:
            publicar_tamanho(a)   # monitor trocado/escala nova
        for c in android:
            try:
                if aplicar(c, a):
                    log(f"{c['class'][9:]}: tamanho devolvido ({c.get('size')} → {a[2]}x{a[3]})")
            except Exception as e:  # noqa: BLE001
                log(f"guarda: {e}")
        for f in (esconder_sistema, lambda: faxina(adb)):
            try:
                f()
            except Exception as e:  # noqa: BLE001
                log(f"faxina/atalhos: {e}")
        if not android:
            try:
                inicio(adb)
            except Exception as e:  # noqa: BLE001
                log(f"tela inicial do Simba: {e}")
        return android

    def laco():
        adb = Adb()
        while True:
            _acordar.clear()
            try:
                android = volta(adb)
            except Exception as e:  # noqa: BLE001 — nada mata o vigia
                log(f"vigia: {e}")
                android = []
            # sem janela Android: dorme até uma abrir (evento do compositor, ver servico) — antes
            # perguntava ao simbactl a cada 3 s; os 3 s ficam para a faxina e os atalhos
            # (3 s sem Android nenhum ligado eram 1% de CPU o dia inteiro, à toa)
            _acordar.wait(0.4 if android else 3 if sessao_ligada() else 20)

    threading.Thread(target=laco, daemon=True).start()


# ---------------------------------------------------------------- app que fecha sozinho

AVISADOS_CRASH = set()   # um aviso por app por sessão do serviço


def motivo_crash(texto, pkg):
    """Lê `logcat -b crash` e diz por que o `pkg` caiu: "arm" (só roda em celular: o tradutor
    ARM→x86 houdini falhou), "erro" (outra falha) ou None (não caiu)."""
    blocos, atual = [], []
    for l in texto.splitlines():
        if ("AndroidRuntime: FATAL EXCEPTION" in l or "*** *** ***" in l) and atual:
            blocos.append("\n".join(atual))
            atual = []
        atual.append(l)
    if atual:
        blocos.append("\n".join(atual))
    motivo = None
    for b in blocos:
        if f"Process: {pkg}," not in b and f">>> {pkg} <<<" not in b and f"/{pkg}-" not in b:
            continue
        motivo = "arm" if ("libhoudini" in b or "houdini64" in b or "/lib/arm" in b) else (motivo or "erro")
    return motivo


def vigiar_crash(pkg, titulo_janela="", segundos=40):
    """Abriu o app: se o processo principal morrer nesse tempo com registro de falha, avisa
    (antes a janela só sumia e a pessoa não sabia se era o PC, a internet ou o app)."""
    if pkg in AVISADOS_CRASH or pkg == "Waydroid":
        return
    adb = Adb()
    adb.sh("logcat", "-b", "crash", "-c", timeout=10)   # só falhas desta abertura
    viu_vivo = False
    fim = time.monotonic() + segundos
    while time.monotonic() < fim:
        time.sleep(2)
        vivo = bool((adb.sh("pidof", pkg, timeout=10) or "").strip())
        viu_vivo = viu_vivo or vivo
        if vivo or not viu_vivo:
            continue
        motivo = motivo_crash(adb.sh("logcat", "-b", "crash", "-d", timeout=15) or "", pkg)
        if not motivo:
            return   # fechou normalmente (a pessoa saiu do app)
        AVISADOS_CRASH.add(pkg)
        nome = titulo_janela.strip() or pkg
        if motivo == "arm":
            titulo = _t("Este app não funciona no PC")
            texto = _t("{} foi feito só para celular e fechou ao abrir. Procure a versão para "
                       "navegador ou para computador.").format(nome)
        else:
            titulo = _t("O app fechou com um erro")
            texto = _t("{} fechou sozinho logo depois de abrir. Tente abrir de novo; se "
                       "continuar, ele pode não ser compatível com o PC.").format(nome)
        log(f"{pkg}: caiu ({motivo})")
        _run(["notify-send", "-a", _t("Android"), "-i", "simba-android", titulo, texto])
        return


def servico():
    for f in PASTA.glob("abrir-*.lock"):   # versão anterior guardava aqui (acumulavam)
        f.unlink(missing_ok=True)
    esconder_sistema()
    publicar_tamanho()
    guardar_tamanho()
    adb = Adb()
    tela_ok = False
    for ev in eventos():
        if ev.startswith("closewindow>>"):
            if ev[13:] in _android_abertas:
                _android_abertas.discard(ev[13:])
                _acordar.set()
            continue
        # só janela nova (openwindow>>endereço,ws,classe,título): depois a pessoa redimensiona à vontade
        if not ev.startswith("openwindow>>"):
            continue
        partes = ev[12:].split(",", 3)
        if len(partes) < 3:
            continue
        classe = partes[2]
        if classe != "Waydroid" and not classe.startswith("waydroid."):
            continue
        pkg = classe[9:] if classe.startswith("waydroid.") else "Waydroid"
        _android_abertas.add(partes[0].removeprefix("0x"))
        _acordar.set()
        if pkg in ("com.google.android.gms", "com.android.systemui"):
            continue
        try:
            if not tela_ok:
                tela_ok = ajustar_tela(adb)
            ajustar_app(pkg, partes[0])   # tamanho exato (tela cheia derruba o Android)
            threading.Thread(target=vigiar_crash, args=(pkg, partes[3] if len(partes) > 3 else ""), daemon=True).start()
            if pkg == "Waydroid" and OCULTO.exists():
                # a Loja está instalando pela Aurora: a janela trabalha escondida
                _disp(f"simba.dsp.window.move({{ workspace = '{OCULTA}', follow = false, "
                      f"window = 'address:0x{partes[0].removeprefix('0x')}' }})")
                log("Waydroid: escondida (Loja instalando pela Aurora)")
        except Exception as e:  # noqa: BLE001 — um app estranho não derruba o serviço
            log(f"{pkg}: erro {e}")


def main(argv):
    if argv[:1] == ["fechar"] and len(argv) > 1:
        return 0 if fechar(argv[1]) else 1
    if argv[:1] == ["girar"]:
        girar()
        return 0
    if argv[:1] == ["voltar"]:
        return 0 if voltar() else 1
    if argv[:1] == ["maximizar"]:
        maximizar()
        return 0
    if argv[:1] == ["corrigir-atalho"] and len(argv) > 1:   # usado pelo atalho-area
        corrigir_atalho(Path(argv[1]))
        return 0
    if argv[:1] == ["ajustar"] and len(argv) > 1:   # ajustar <pacote>: a janela aberta dele
        ajustar_tela(Adb())
        end = next((c["address"] for c in janelas_android() if c["class"] in (f"waydroid.{argv[1]}", argv[1])), None)
        return 0 if end and ajustar_app(argv[1], end) else 1
    servico()
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
