"""Fontes da Loja do Simba OS (sem interface): Flathub, F-Droid, Google Play, flatpak e Android.

Tudo aqui é bloqueante (rede/subprocessos): a interface chama de threads.

Um "app" é um dict:
    tipo      "linux" | "android"
    origem    "flathub" | "fdroid" | "play" | "android"  (android = instalado de outra fonte)
    id        app id do Flathub ou nome do pacote Android
    nome, resumo, icone (URL) | icone_nome (ícone do tema) | icone_arq (arquivo local)
    dev, verificado, ...

Uso pela linha de comando (testes e o indexador, que roda em processo separado porque o índice
do F-Droid tem ~75 MB e lê-lo custa ~600 MB de memória por alguns segundos):
    python3 -I fontes.py indexar <index-v2.json> <saida.json>
    python3 -I fontes.py buscar <termo>
"""
import configparser
import hashlib
import json
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

sys.path.insert(0, "/usr/share/simba-apps/idiomas")
try:
    from simba_i18n import t as _t  # noqa: E402
except ImportError:  # fora do Simba (testes)
    def _t(s, *a):
        for i, v in enumerate(a, 1):
            s = s.replace(f"%{i}", str(v))
        return s

CACHE = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "simba-loja"
DADOS = Path(os.environ.get("XDG_DATA_HOME", Path.home() / ".local/share"))
APPS_DESKTOP = DADOS / "applications"
UA = "SimbaLoja/1.0 (+https://github.com/simba-os)"

FLATHUB_API = "https://flathub.org/api/v2"
FDROID_REPO = "https://f-droid.org/repo"
ESPELHOS_FDROID = (   # da lista oficial do F-Droid
    "https://mirror.fcix.net/fdroid/repo", "https://plug-mirror.rcac.purdue.edu/fdroid/repo",
    "https://mirrors.dotsrc.org/fdroid/repo", "https://ftp.fau.de/fdroid/repo")
FDROID_BUSCA = "https://search.f-droid.org/api/search_apps"
# repositórios Android no formato do F-Droid (index-v2), em ordem de preferência quando um app
# está em mais de um. Todos distribuem os APKs com permissão dos autores (apps livres).
REPOS_ANDROID = [
    ("fdroid", "F-Droid", FDROID_REPO),
    ("izzy", "IzzyOnDroid", "https://apt.izzysoft.de/fdroid/repo"),
    ("guardian", "Guardian Project", "https://guardianproject.info/fdroid/repo"),
]
REPO_URL = {r[0]: r[2] for r in REPOS_ANDROID}
REPO_NOME = {r[0]: r[1] for r in REPOS_ANDROID}
PLAY_WEB = "https://play.google.com/store"
UA_NAVEGADOR = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36"
ANDROID_SDK = 33            # LineageOS 20 = Android 13
ABI_PREFERIDAS = ("x86_64", "x86")
INDICE_VALIDADE = 24 * 3600  # baixa o índice do F-Droid no máximo 1x por dia

# apps livres conhecidos (vitrine "Apps Android" do Início), na ordem em que aparecem
FDROID_DESTAQUES = [
    "org.schabi.newpipe", "org.videolan.vlc", "app.organicmaps", "org.fossify.gallery",
    "com.nextcloud.client", "org.mozilla.fennec_fdroid", "de.danoeh.antennapod", "org.wikipedia",
    "org.localsend.localsend_app", "com.beemdevelopment.aegis", "net.thunderbird.android",
    "org.fossify.notes", "org.fossify.math", "com.duckduckgo.mobile.android", "org.tasks",
    "com.github.libretube", "org.breezyweather", "org.kde.kdeconnect_tp", "com.ichi2.anki",
    "com.shatteredpixel.shatteredpixeldungeon", "com.kunzisoft.keepass.libre", "im.vector.app",
    "me.zhanghai.android.files", "net.osmand.plus",
]

# vitrines da Google Play no Início/aba Android: o que as pessoas mais usam no Brasil (só vitrine:
# a instalação é pela Aurora Store, que baixa da Play sem conta Google). Pacote que sumir da Play some da vitrine sozinho.
PLAY_POPULARES = [
    "com.whatsapp", "com.instagram.android", "com.zhiliaoapp.musically",
    "com.mercadolibre", "com.shopee.br", "br.com.brainweb.ifood", "com.spotify.music",
    "com.netflix.mediaclient", "com.ubercab", "com.taxis99", "org.telegram.messenger",
    "com.openai.chatgpt", "com.lemon.lvoverseas", "com.canva.editor", "com.kwai.video", "com.duolingo", "com.globo.globotv",
    "com.waze", "com.pinterest", "com.discord", "br.gov.meugovbr",
]
PLAY_JOGOS = [
    "com.roblox.client", "com.kiloo.subwaysurf", "com.supercell.brawlstars", "com.king.candycrushsaga",
    "com.supercell.clashroyale", "com.kitkagames.fallbuddies", "com.innersloth.spacemafia",
    "com.supercell.clashofclans", "com.miniclip.eightballpool", "me.pou.app", "com.mojang.minecraftpe",
    "com.ea.gp.fifamobile", "com.outfit7.mytalkingtom2", "com.fingersoft.hillclimb",
    "com.imangi.templerun2", "com.playrix.homescapes",
]

# coleções editoriais do Início (Android pela Play + Linux pelo Flathub, intercalados):
# (id, título, subtítulo, rótulo, itens "play:<pacote>" | "flathub:<app-id>")
COLECOES = [
    ("compras", "Compras e entregas", "Do mercado à comida, sem sair de casa", "Compras",
     ["play:com.mercadolibre", "play:com.shopee.br", "play:br.com.brainweb.ifood", "play:com.amazon.mShop.android.shopping",
      "play:com.luizalabs.mlapp", "play:com.alibaba.aliexpresshd", "play:com.zzkko", "play:com.grability.rappi"]),
    ("maratona", "Maratona de séries", "Filmes, séries, novelas e música", "Entretenimento",
     ["play:com.netflix.mediaclient", "flathub:com.spotify.Client", "play:com.globo.globotv",
      "flathub:com.stremio.Stremio", "play:com.disney.disneyplus", "flathub:org.videolan.VLC",
      "play:com.amazon.avod.thirdpartyclient", "play:com.wbd.stream", "play:com.google.android.youtube",
      "play:deezer.android.app"]),
    ("criar", "Crie como profissional", "Fotos, vídeos, design e 3D", "Criatividade",
     ["play:com.canva.editor", "flathub:org.kde.kdenlive", "play:com.lemon.lvoverseas", "flathub:org.gimp.GIMP",
      "flathub:com.obsproject.Studio", "play:com.adobe.lrmobile", "flathub:org.blender.Blender",
      "flathub:org.kde.krita", "flathub:org.inkscape.Inkscape"]),
    ("amigos", "Jogue com os amigos", "No celular e no computador", "Jogos",
     ["play:com.roblox.client", "flathub:com.valvesoftware.Steam", "play:com.kitkagames.fallbuddies",
      "flathub:org.prismlauncher.PrismLauncher", "play:com.innersloth.spacemafia", "flathub:com.heroicgameslauncher.hgl",
      "play:com.supercell.brawlstars", "flathub:net.lutris.Lutris", "play:com.miniclip.eightballpool"]),
    ("trabalho", "Trabalho e estudos", "Escreva, organize, reúna e aprenda", "Produtividade",
     ["flathub:org.libreoffice.LibreOffice", "play:com.openai.chatgpt", "flathub:md.obsidian.Obsidian",
      "play:com.duolingo", "flathub:us.zoom.Zoom", "play:com.microsoft.teams", "flathub:com.visualstudio.code",
      "flathub:com.slack.Slack", "flathub:org.onlyoffice.desktopeditors"]),
    ("conversas", "Conversas e redes", "Fale com todo mundo, do celular ou do PC", "Social",
     ["play:com.whatsapp", "flathub:org.telegram.desktop", "play:com.instagram.android", "flathub:com.discordapp.Discord",
      "play:com.facebook.katana", "play:com.twitter.android", "play:com.instagram.barcelona",
      "play:com.linkedin.android", "play:com.snapchat.android"]),
]

# Apps que se recusam a abrir no Android do Simba (Waydroid): bancos e carteiras exigem um celular
# certificado pelo Google (Play Integrity "dispositivo", chave de fábrica no chip) e fecham de
# propósito em emulador. Não há imagem de Android para PC que passe sem falsificar um celular, e o
# Simba não falsifica. A Loja não oferece "Instalar": mostra o aviso e o site do banco.
# pacote → site para usar no navegador ("" = sem alternativa conhecida)
BLOQUEIA_ANDROID_PC = {
    "com.nu.production": "https://app.nubank.com.br",
    "br.com.intermedium": "https://internetbanking.bancointer.com.br",
    "com.picpay": "https://picpay.com",
    "com.mercadopago.wallet": "https://www.mercadopago.com.br",
    "com.itau": "https://www.itau.com.br",
    "com.bradesco": "https://banco.bradesco",
    "br.com.bb.android": "https://www.bb.com.br",
    "br.gov.caixa.tem": "",
    "br.com.gabba.Caixa": "https://internetbanking.caixa.gov.br",
    "com.c6bank.app": "https://www.c6bank.com.br",
    "com.santander.app": "https://www.santander.com.br",
    "com.btg.pactual.banking": "https://www.btgpactual.com",
    "br.com.uol.ps.myaccount": "https://pagbank.com.br",
    "com.neon": "https://neon.com.br",
    "br.com.bancopan": "https://www.bancopan.com.br",
    "com.sicredi.app": "https://www.sicredi.com.br",
    "br.com.sicoob.sisbr.app": "https://www.sicoob.com.br",
    "br.com.xp.carteira": "https://www.xpi.com.br",
}
_BANCO_NO_NOME = re.compile(r"\b(banco|bank|banking|internet banking)\b", re.I)


def bloqueia_android_pc(app):
    """(bloqueia, site) — app da Play que fecha sozinho no Android do PC (banco, carteira)."""
    if (app or {}).get("tipo") != "android" or app.get("origem") != "play":
        return False, ""
    pkg = app.get("id_play") or app.get("id") or ""
    if pkg in BLOQUEIA_ANDROID_PC:
        return True, BLOQUEIA_ANDROID_PC[pkg]
    # banco fora da lista: categoria Finanças e "banco/bank" no nome
    cat = app.get("categoria") or app.get("resumo") or ""
    if re.search(r"Finan(ças|ce)", cat) and _BANCO_NO_NOME.search(app.get("nome") or ""):
        return True, ""
    return False, ""


# categorias da Loja → (categoria principal do Flathub, categorias do F-Droid)
CATEGORIAS = [
    ("jogos", "Jogos", "applications-games-symbolic", "game",
     {"Puzzle Game", "Board Game", "Casual Game", "Action Game", "Educational Game", "Games", "Game Helper",
      "Strategy Game", "Arcade Game", "Card Game", "Sports Game", "Adventure Game", "Racing Game"}),
    ("internet", "Internet e conversas", "network-wireless-symbolic", "network",
     {"Internet", "Messaging", "Social Network", "Phone & SMS", "News", "Email", "Browser"}),
    ("multimidia", "Música e vídeo", "folder-music-symbolic", "audiovideo",
     {"Multimedia", "Online Media Player", "Local Media Player", "Recorder", "Podcast", "Music Practice Tool"}),
    ("graficos", "Fotos e desenho", "applications-graphics-symbolic", "graphics",
     {"Graphics", "Camera", "Wallpaper", "Gallery"}),
    ("produtividade", "Produtividade", "x-office-document-symbolic", "office",
     {"Writing", "Note", "Task", "Calendar & Agenda", "Finance Manager", "Time Tracker", "Schedule", "Reading",
      "Ebook Reader"}),
    ("educacao", "Educação", "accessories-dictionary-symbolic", "education",
     {"Science & Education", "Translation & Dictionary", "Educational Game"}),
    ("desenvolvimento", "Desenvolvimento", "utilities-terminal-symbolic", "development",
     {"Development"}),
    ("utilitarios", "Utilitários", "applications-utilities-symbolic", "utility",
     {"System", "Calculator", "Clock", "Alarm Clock", "File Transfer", "Weather", "Security", "Password & 2FA",
      "Keyboard & IME", "File Manager"}),
]


class SemInternet(Exception):
    """Sem conexão (ou o servidor não respondeu)."""


class ErroFonte(Exception):
    """A fonte respondeu, mas com erro."""


# ---------------------------------------------------------------- HTTP

def http(url, dados=None, timeout=20, tentativas=2):
    cab = {"User-Agent": UA, "Accept": "application/json"}
    corpo = None
    if dados is not None:
        corpo = json.dumps(dados).encode()
        cab["Content-Type"] = "application/json"
    ultimo = None
    for i in range(tentativas):
        try:
            req = urllib.request.Request(url, data=corpo, headers=cab)
            with urllib.request.urlopen(req, timeout=timeout) as r:
                return r.read()
        except urllib.error.HTTPError as e:
            if e.code == 404:
                raise ErroFonte("404") from e
            ultimo = ErroFonte(f"HTTP {e.code}")
        except (urllib.error.URLError, TimeoutError, OSError) as e:
            ultimo = SemInternet(str(e))
        if i + 1 < tentativas:
            time.sleep(0.8)
    raise ultimo


def http_json(url, dados=None, timeout=20):
    try:
        return json.loads(http(url, dados, timeout))
    except ValueError as e:
        raise ErroFonte("resposta inválida") from e


def baixar_imagem(url):
    """Bytes da imagem (cache em disco ~/.cache/simba-loja/img, 30 dias)."""
    arq = CACHE / "img" / hashlib.sha1(url.encode()).hexdigest()
    try:
        if arq.exists() and time.time() - arq.stat().st_mtime < 30 * 86400:
            return arq.read_bytes()
    except OSError:
        pass
    b = http(url, timeout=30, tentativas=1)
    try:
        arq.parent.mkdir(parents=True, exist_ok=True)
        tmp = arq.with_suffix(".tmp")
        tmp.write_bytes(b)
        tmp.replace(arq)
    except OSError:
        pass
    return b


def baixar_arquivo(url, destino, sha256=None, progresso=None, cancelado=lambda: False):
    """Baixa para `destino` (com .parcial) e confere o sha256. progresso(baixado, total).
    Com sha256, pega pedaços ao mesmo tempo do servidor e dos espelhos dele (baixar.py); sem
    isso, ou se não der, uma conexão só."""
    destino = Path(destino)
    parcial = destino.with_name(destino.name + ".parcial")
    if sha256:
        import baixar
        try:
            if baixar.em_pedacos(enderecos(url), parcial, UA, progresso, cancelado) \
                    and _sha256(parcial) == sha256.lower():
                parcial.replace(destino)
                return destino
        except InterruptedError:
            parcial.unlink(missing_ok=True)
            raise
        except OSError:
            pass   # sem espaço, por exemplo: o caminho simples explica o erro
    return _baixar_simples(url, destino, parcial, sha256, progresso, cancelado)


def enderecos(url):
    """O mesmo arquivo no servidor e nos espelhos oficiais do F-Droid (o sha256 do índice confere)."""
    if url.startswith(FDROID_REPO + "/"):
        return [url] + [e + url[len(FDROID_REPO):] for e in ESPELHOS_FDROID]
    return [url]


def _sha256(arq):
    with open(arq, "rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def _baixar_simples(url, destino, parcial, sha256, progresso, cancelado):
    h = hashlib.sha256()
    try:
        req = urllib.request.Request(url, headers={"User-Agent": UA})
        with urllib.request.urlopen(req, timeout=30) as r, open(parcial, "wb") as f:
            total = int(r.headers.get("Content-Length") or 0)
            n = 0
            while True:
                if cancelado():
                    raise InterruptedError
                bloco = r.read(256 * 1024)
                if not bloco:
                    break
                f.write(bloco)
                h.update(bloco)
                n += len(bloco)
                if progresso:
                    progresso(n, total)
    except InterruptedError:
        parcial.unlink(missing_ok=True)
        raise
    except urllib.error.HTTPError as e:
        parcial.unlink(missing_ok=True)
        raise ErroFonte(f"HTTP {e.code}") from e
    except (urllib.error.URLError, TimeoutError, OSError) as e:
        parcial.unlink(missing_ok=True)
        raise SemInternet(str(e)) from e
    if sha256 and h.hexdigest() != sha256.lower():
        parcial.unlink(missing_ok=True)
        raise ErroFonte("sha256")
    parcial.replace(destino)
    return destino


# ---------------------------------------------------------------- texto

def texto_de_html(s):
    """AppStream/F-Droid (HTML simples) → marcação Pango segura."""
    if not s:
        return ""
    s = re.sub(r"\s+", " ", s)
    s = re.sub(r"(?i)<br\s*/?>", "\n", s)
    s = re.sub(r"(?i)</p>\s*", "\n\n", s)
    s = re.sub(r"(?i)<li[^>]*>\s*", "\n  •  ", s)
    s = re.sub(r"(?i)</(ul|ol)>\s*", "\n\n", s)
    s = re.sub(r"(?i)<(/?)(b|strong)>", lambda m: f"<{m.group(1)}b>", s)
    s = re.sub(r"(?i)<(/?)(i|em)>", lambda m: f"<{m.group(1)}i>", s)
    s = re.sub(r"(?i)<(?!/?[bi]>)[^>]*>", "", s)          # o resto das tags some
    # escapa tudo menos <b> <i>
    partes = re.split(r"(</?[bi]>)", s)
    s = "".join(p if re.fullmatch(r"</?[bi]>", p) else
                p.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", '"')
                 .replace("&#39;", "'").replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")
                for p in partes)
    s = "\n".join(l.strip() for l in s.split("\n"))
    s = re.sub(r"\n{3,}", "\n\n", s).strip()
    # tags sem par quebram o Pango: confere
    for t in ("b", "i"):
        if s.count(f"<{t}>") != s.count(f"</{t}>"):
            s = s.replace(f"<{t}>", "").replace(f"</{t}>", "")
    return s


def normalizar(s):
    import unicodedata
    s = unicodedata.normalize("NFKD", (s or "").lower())
    return "".join(c for c in s if not unicodedata.combining(c))


# ---------------------------------------------------------------- Flathub

def _app_flathub(h):
    return {
        "tipo": "linux", "origem": "flathub", "id": h.get("app_id") or h.get("id"),
        "nome": h.get("name") or h.get("app_id"), "resumo": h.get("summary") or "",
        "icone": h.get("icon"), "dev": h.get("developer_name") or "",
        "verificado": bool(h.get("verification_verified")),
        "instalacoes": h.get("installs_last_month"),
        "livre": h.get("is_free_license"),
        "categoria": (h.get("main_categories")[0] if isinstance(h.get("main_categories"), list) and h.get("main_categories")
                      else h.get("main_categories") or ""),
    }


GUARDADO_SERVE = 30 * 86400   # vitrine guardada há menos que isso aparece na hora; a nova vem por trás
_renovando = set()


def _renovar(chave, func):
    """Roda func() em segundo plano, uma por chave: a vitrine nova fica pronta para a próxima vez."""
    import threading
    if chave in _renovando:
        return
    _renovando.add(chave)

    def corre():
        try:
            func()
        except Exception:  # noqa: BLE001  (sem internet: fica a guardada)
            pass
        finally:
            _renovando.discard(chave)
    threading.Thread(target=corre, daemon=True).start()


def _guardar(arq, dados):
    try:
        arq.parent.mkdir(parents=True, exist_ok=True)
        tmp = arq.with_suffix(f".{os.getpid()}.tmp")
        tmp.write_text(json.dumps(dados))
        tmp.replace(arq)
    except OSError:
        pass


def flathub_colecao(nome, n=24, pagina=1):
    """Vitrine do Flathub: a guardada aparece na hora e é renovada por trás (a cada 6 h)."""
    arq = CACHE / f"flathub-{nome.replace('/', '-')}-{n}-{pagina}.json"

    def baixar():
        apps = _flathub_colecao(nome, n, pagina)
        if apps:
            _guardar(arq, {"t": time.time(), "apps": apps})
        return apps
    try:
        c = json.loads(arq.read_text())
        idade = time.time() - c["t"]
        if c["apps"] and idade < GUARDADO_SERVE:
            if idade > 6 * 3600:
                _renovar(arq.name, baixar)
            return c["apps"]
    except (OSError, ValueError, KeyError, TypeError):
        pass
    return baixar()


def _flathub_colecao(nome, n, pagina):
    """popular | trending | recently-updated | recently-added | category/<cat>"""
    d = http_json(f"{FLATHUB_API}/collection/{nome}?page={pagina}&per_page={n}")
    return [_app_flathub(h) for h in d.get("hits", []) if h.get("type", "desktop-application") != "addon"]


def flathub_buscar(termo, n=30):
    d = http_json(f"{FLATHUB_API}/search", {"query": termo, "hitsPerPage": n})
    return [_app_flathub(h) for h in d.get("hits", [])][:n]


def flathub_detalhes(app_id):
    d = http_json(f"{FLATHUB_API}/appstream/{urllib.parse.quote(app_id)}")
    if not isinstance(d, dict) or not d.get("id"):
        raise ErroFonte("404")
    capturas = []
    for s in d.get("screenshots") or []:
        tams = s.get("sizes") or []
        # a maior até ~1200 px de largura
        boas = sorted(tams, key=lambda z: int(z.get("width") or 0))
        escolha = None
        for z in boas:
            if int(z.get("width") or 0) <= 1300:
                escolha = z
        escolha = escolha or (boas[0] if boas else None)
        if escolha and escolha.get("src"):
            capturas.append(escolha["src"])
    versao, data = "", None
    for r in d.get("releases") or []:
        if r.get("type", "stable") == "stable":
            versao, data = r.get("version") or "", int(r.get("timestamp") or 0) or None
            break
    tam_baixar = tam_inst = None
    try:
        s = http_json(f"{FLATHUB_API}/summary/{urllib.parse.quote(app_id)}")
        tam_inst = s.get("installed_size")
        tam_baixar = (s.get("branches") or {}).get("stable", {}).get("download_size")
    except (SemInternet, ErroFonte):
        pass
    urls = d.get("urls") or {}
    meta = d.get("metadata") or {}
    return {
        "tipo": "linux", "origem": "flathub", "id": d["id"], "nome": d.get("name") or d["id"],
        "resumo": d.get("summary") or "", "descricao": texto_de_html(d.get("description") or ""),
        "icone": d.get("icon"), "dev": d.get("developer_name") or "",
        "verificado": bool(meta.get("flathub::verification::verified")),
        "capturas": capturas[:8], "versao": versao, "data": data,
        "categoria": next(iter(d.get("categories") or []), ""),
        "licenca": _licenca(d.get("project_license")), "livre": d.get("is_free_license"),
        "site": urls.get("homepage") or "", "tam_baixar": tam_baixar, "tam_instalado": tam_inst,
        "categorias": d.get("categories") or [],
    }


def _licenca(l):
    if not l:
        return ""
    if l.startswith("LicenseRef-proprietary"):
        return "proprietária"
    return l.replace(" AND ", " e ").replace(" OR ", " ou ")


# ---------------------------------------------------------------- flatpak (local)

def _flatpak(*args, timeout=60):
    try:
        r = subprocess.run(["flatpak", *args], capture_output=True, text=True, timeout=timeout,
                           env={**os.environ, "LC_ALL": "C.UTF-8"})
    except (OSError, subprocess.TimeoutExpired):
        return None
    return r.stdout if r.returncode == 0 else None


def flatpak_disponivel():
    import shutil
    return shutil.which("flatpak") is not None


def flatpak_instalados():
    """{app_id: {nome, versao, tamanho, instalacao}} dos apps flatpak (system e user)."""
    out = _flatpak("list", "--app", "--columns=application,name,version,size,installation,origin")
    apps = {}
    for l in (out or "").splitlines():
        c = l.split("\t")
        if len(c) < 5 or not c[0]:
            continue
        apps[c[0]] = {"nome": c[1] or c[0], "versao": c[2], "tamanho": c[3], "instalacao": c[4],
                      "remoto": c[5] if len(c) > 5 else ""}
    return apps


def flatpak_atualizacoes():
    """[{id, versao}] dos apps com atualização (instalação system); None se não deu para ver."""
    out = _flatpak("remote-ls", "--system", "--updates", "--app", "--columns=application,version", timeout=120)
    if out is None:
        return None
    ups = []
    for l in out.splitlines():
        c = l.split("\t")
        if c and c[0] and c[0] != "Application ID":
            ups.append({"id": c[0], "versao": c[1] if len(c) > 1 else ""})
    return ups


def flatpak_argv(acao, app_id=None, instalacao="system"):
    base = ["flatpak"]
    loc = "--user" if instalacao == "user" else "--system"
    if acao == "instalar":
        return base + ["install", "-y", "--noninteractive", loc, "flathub", app_id]
    if acao == "remover":
        return base + ["uninstall", "-y", "--noninteractive", loc, app_id]
    if acao == "atualizar":
        return base + ["update", "-y", "--noninteractive", loc] + ([app_id] if app_id else [])
    raise ValueError(acao)


def flatpak_desktop(app_id):
    for p in (Path("/var/lib/flatpak/exports/share/applications"), DADOS / "flatpak/exports/share/applications"):
        f = p / f"{app_id}.desktop"
        if f.exists():
            return f
    return None


# ---------------------------------------------------------------- F-Droid

def _loc(campo, prefs=None):
    """Escolhe o idioma: pt-BR > pt > en-US > en > qualquer."""
    if not isinstance(campo, dict):
        return campo
    prefs = prefs or ("pt-BR", "pt", "pt-PT", "en-US", "en", "en-GB")
    for p in prefs:
        if p in campo and campo[p]:
            return campo[p]
    for v in campo.values():
        if v:
            return v
    return None


def _versao_boa(versoes):
    """Versão estável mais nova que roda no Android do Simba (x86_64; ARM só se não houver)."""
    cands = []
    for v in versoes.values():
        m = v.get("manifest") or {}
        if v.get("releaseChannels"):
            continue  # beta
        sdk = (m.get("usesSdk") or {}).get("minSdkVersion") or 1
        if sdk > ANDROID_SDK:
            continue
        abis = m.get("nativecode") or []
        nativa = not abis or any(a in ABI_PREFERIDAS for a in abis)
        cands.append((nativa, m.get("versionCode") or 0, v))
    if not cands:
        return None
    cands.sort(key=lambda c: (c[0], c[1]), reverse=True)
    v = cands[0][2]
    m = v["manifest"]
    f = v.get("file") or {}
    return {"n": m.get("versionName") or "", "c": m.get("versionCode") or 0, "f": f.get("name"),
            "h": f.get("sha256"), "t": f.get("size"), "m": (m.get("usesSdk") or {}).get("minSdkVersion"),
            "abi": m.get("nativecode") or [], "data": v.get("added"),
            "novo": _loc(v.get("whatsNew"))}


def indexar(origem, destino):
    """index-v2.json do F-Droid → índice enxuto da Loja (só o que ela usa)."""
    with open(origem, encoding="utf-8") as f:
        d = json.load(f)
    apps = {}
    for pkg, p in d.get("packages", {}).items():
        m = p.get("metadata") or {}
        v = _versao_boa(p.get("versions") or {})
        if not v:
            continue
        ic = _loc(m.get("icon"))
        caps = _loc(((m.get("screenshots") or {}).get("phone")) or {}) or []
        apps[pkg] = {
            "n": _loc(m.get("name")) or pkg, "r": _loc(m.get("summary")) or "",
            "d": _loc(m.get("description")) or "", "i": ic.get("name") if isinstance(ic, dict) else None,
            "c": m.get("categories") or [], "a": m.get("authorName") or "", "w": m.get("webSite") or "",
            "l": m.get("license") or "", "u": m.get("lastUpdated"), "ad": m.get("added"),
            "s": [c.get("name") for c in caps if isinstance(c, dict) and c.get("name")][:8],
            "af": sorted((list((p.get("versions") or {}).values())[0].get("antiFeatures") or {}).keys())
                  if p.get("versions") else [],
            "v": v,
        }
    tmp = Path(str(destino) + ".tmp")
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump({"gerado": time.time(), "apps": apps}, f, ensure_ascii=False, separators=(",", ":"))
    tmp.replace(destino)
    return len(apps)


class RepoFdroid:
    """Um repositório no formato do F-Droid → índice enxuto em ~/.cache/simba-loja/<id>.json
    (baixado no máximo 1x/dia)."""

    def __init__(self, rid="fdroid", nome="F-Droid", url=FDROID_REPO):
        self.rid, self.nome, self.url = rid, nome, url
        self.apps = None
        self.erro = None

    @property
    def arq(self):
        return CACHE / f"{self.rid}.json"

    def carregar(self, forcar=False, guardado=False):
        """Bloqueante. Usa o cache se for de menos de 1 dia; se não, baixa e reindexa.
        Se a rede falhar, fica com o cache velho (se houver).
        guardado: a Loja aberta usa já o de até uma semana e baixa o novo por trás."""
        CACHE.mkdir(parents=True, exist_ok=True)
        idade = time.time() - self.arq.stat().st_mtime if self.arq.exists() else None
        if not forcar and idade is not None and idade < INDICE_VALIDADE:
            if self._ler():
                return self.apps
        if guardado and idade is not None and idade < 7 * 86400 and self._ler():
            _renovar(f"indice-{self.rid}", self._atualizar)
            return self.apps
        try:
            self._atualizar()
        except (SemInternet, ErroFonte, OSError, subprocess.SubprocessError) as e:
            self.erro = e
            if self.apps is None and self.arq.exists():
                self._ler()
            if self.apps is None:
                raise
        else:
            self._ler()
        return self.apps

    def _ler(self):
        try:
            with open(self.arq, encoding="utf-8") as f:
                self.apps = json.load(f)["apps"]
            return True
        except (OSError, ValueError, KeyError):
            return False

    def _atualizar(self):
        entrada = http_json(f"{self.url}/entry.json", timeout=30)
        idx = entrada.get("index") or {}
        sha = idx.get("sha256")
        marca = CACHE / f"{self.rid}.sha256"
        if sha and self.arq.exists() and marca.exists() and marca.read_text().strip() == sha:
            os.utime(self.arq)  # o índice não mudou: renova a validade
            return
        pasta = CACHE / f"{self.rid}-baixando"
        pasta.mkdir(parents=True, exist_ok=True)
        bruto = pasta / "index-v2.json"
        # gzip na transferência: ~24 MB em vez de ~75 MB
        req = urllib.request.Request(f"{self.url}/index-v2.json",
                                     headers={"User-Agent": UA, "Accept-Encoding": "gzip"})
        h = hashlib.sha256()
        try:
            with urllib.request.urlopen(req, timeout=60) as r, open(bruto, "wb") as f:
                import zlib
                gz = "gzip" in (r.headers.get("Content-Encoding") or "")
                dz = zlib.decompressobj(16 + zlib.MAX_WBITS) if gz else None
                while True:
                    b = r.read(512 * 1024)
                    if not b:
                        break
                    if dz:
                        b = dz.decompress(b)
                    f.write(b)
                    h.update(b)
                if dz:
                    resto = dz.flush()
                    f.write(resto)
                    h.update(resto)
        except (urllib.error.URLError, TimeoutError, OSError) as e:
            bruto.unlink(missing_ok=True)
            raise SemInternet(str(e)) from e
        if sha and h.hexdigest() != sha:
            bruto.unlink(missing_ok=True)
            raise ErroFonte(f"índice do {self.nome} com sha256 diferente do anunciado")
        # processo separado: o pico de memória some quando ele termina
        r = subprocess.run([sys.executable, "-I", str(Path(__file__).resolve()), "indexar", str(bruto), str(self.arq)],
                           capture_output=True, text=True, timeout=300)
        bruto.unlink(missing_ok=True)
        if r.returncode != 0:
            raise ErroFonte(f"falha ao ler o índice do {self.nome}: " + (r.stderr or "")[-300:])
        if sha:
            marca.write_text(sha)


class IndiceFdroid:
    """Todos os repositórios de REPOS_ANDROID num índice só (o 1º que tiver o app ganha).
    Só falha se nenhum repositório carregar; os outros ficam com o cache velho ou de fora."""

    def __init__(self):
        self.repos = [RepoFdroid(*r) for r in REPOS_ANDROID]
        self.apps = None
        self.erro = None

    def carregar(self, forcar=False, guardado=False):
        from concurrent.futures import ThreadPoolExecutor

        def um(repo):
            try:
                repo.carregar(forcar, guardado)
            except (SemInternet, ErroFonte, OSError, subprocess.SubprocessError) as e:
                repo.erro = e
        with ThreadPoolExecutor(max_workers=len(self.repos)) as ex:
            list(ex.map(um, self.repos))
        apps = {}
        for repo in self.repos:
            for pkg, e in (repo.apps or {}).items():
                if pkg not in apps:
                    e["_r"] = repo.rid
                    apps[pkg] = e
        erros = [r.erro for r in self.repos if r.erro is not None]
        self.erro = erros[0] if erros else None
        if not apps:
            raise self.erro or ErroFonte("nenhum repositório Android respondeu")
        self.apps = apps
        return self.apps

    # ---- consultas (com o índice carregado)
    def app(self, pkg):
        e = (self.apps or {}).get(pkg)
        return _app_fdroid(pkg, e) if e else None

    def destaques(self):
        return [a for a in (self.app(p) for p in FDROID_DESTAQUES) if a]

    def recentes(self, n=24):
        """Atualizados recentemente, entre os que já existem há mais de 1 ano (menos ruído)."""
        agora = time.time() * 1000
        lst = [(e.get("u") or 0, p) for p, e in (self.apps or {}).items()
               if e.get("i") and e.get("s") and (agora - (e.get("ad") or agora)) > 365 * 86400 * 1000]
        lst.sort(reverse=True)
        return [self.app(p) for _, p in lst[:n]]

    def categoria(self, cats, n=60):
        agora = time.time() * 1000
        destaque = {p: i for i, p in enumerate(FDROID_DESTAQUES)}
        lst = []
        for p, e in (self.apps or {}).items():
            if not cats.intersection(e.get("c") or []):
                continue
            recente = (agora - (e.get("u") or 0)) < 400 * 86400 * 1000
            nota = (p in destaque, recente, bool(e.get("s")), bool(e.get("i")), -(e.get("ad") or agora))
            lst.append((nota, p))
        lst.sort(reverse=True)
        return [self.app(p) for _, p in lst[:n]]

    def buscar(self, termo, n=30):
        """Busca local (plano B quando o search.f-droid.org não responde)."""
        t = normalizar(termo)
        lst = []
        for p, e in (self.apps or {}).items():
            nome, res = normalizar(e.get("n")), normalizar(e.get("r"))
            if t in nome:
                lst.append((0 if nome.startswith(t) else 1, p))
            elif t in res or t in p.lower():
                lst.append((2, p))
        lst.sort()
        return [self.app(p) for _, p in lst[:n]]


def _app_fdroid(pkg, e):
    v = e.get("v") or {}
    rid = e.get("_r") or "fdroid"
    base = REPO_URL.get(rid, FDROID_REPO)
    return {
        "tipo": "android", "origem": "fdroid", "repo": rid, "repo_nome": REPO_NOME.get(rid, "F-Droid"),
        "id": pkg, "nome": e.get("n") or pkg,
        "resumo": e.get("r") or "", "descricao": texto_de_html(e.get("d") or ""),
        "icone": f"{base}{e['i']}" if e.get("i") else None, "dev": e.get("a") or "",
        "capturas": [f"{base}{s}" for s in e.get("s") or []],
        "versao": v.get("n") or "", "version_code": v.get("c"), "data": int((e.get("u") or 0) / 1000) or None,
        "licenca": e.get("l") or "", "livre": True, "site": e.get("w") or "",
        "tam_baixar": v.get("t"), "apk": f"{base}{v['f']}" if v.get("f") else None,
        "sha256": v.get("h"), "abis": v.get("abi") or [], "antifeatures": e.get("af") or [],
        "categorias": e.get("c") or [], "novidades": v.get("novo") or "",
    }


def fdroid_buscar(termo, indice=None, n=30):
    """search.f-droid.org (relevância boa) enriquecido pelo índice; plano B: busca no índice."""
    try:
        d = http_json(f"{FDROID_BUSCA}?q={urllib.parse.quote(termo)}", timeout=15)
    except (SemInternet, ErroFonte):
        if indice is not None and indice.apps:
            return indice.buscar(termo, n)
        raise
    out = []
    # o termo no nome (índice local, que tem nomes em português) vem antes da relevância do site
    if indice is not None and indice.apps:
        t = normalizar(termo)
        out = [a for a in indice.buscar(termo, n) if t in normalizar(a["nome"])][:8]
    for a in d.get("apps") or []:
        pkg = (a.get("url") or "").rstrip("/").rsplit("/", 1)[-1]
        if not pkg:
            continue
        if any(x["id"] == pkg for x in out):
            continue
        completo = indice.app(pkg) if indice is not None and indice.apps else None
        if indice is not None and indice.apps and not completo:
            continue  # não roda no Android do Simba (SDK/ABI) ou saiu do repositório
        app = completo or {"tipo": "android", "origem": "fdroid", "id": pkg, "nome": a.get("name") or pkg,
                           "resumo": a.get("summary") or "", "dev": ""}
        app["icone"] = app.get("icone") or a.get("icon")
        out.append(app)
    if indice is not None and indice.apps:
        # o site só conhece o F-Droid: os outros repositórios (IzzyOnDroid…) vêm do índice local
        vistos = {a["id"] for a in out}
        locais = [a for a in indice.buscar(termo, n) if a["id"] not in vistos]
        outros = [a for a in locais if a.get("repo") != "fdroid"][:10]
        out = mesclar(out, outros) if outros else out
        if len(out) < 5:
            vistos = {a["id"] for a in out}
            out += [a for a in locais if a["id"] not in vistos]
    return out[:n]


# ---------------------------------------------------------------- Google Play (só vitrine)
# A Loja lê a página pública de busca da Play (a mesma que um navegador recebe) para mostrar
# nome, ícone, nota e capturas. Instalar é sempre pela Aurora Store dentro do Android (conta
# anônima dela, sem conta Google): a Loja nunca baixa APKs da Play.

_RE_PKG = re.compile(r"^[A-Za-z][\w]*(\.[\w]+)+$")


def _play_blocos(html):
    for m in re.finditer(r"AF_initDataCallback\(\{key: '(ds:\d+)'.*?data:(.*?), sideChannel: \{\}\}\);</script>",
                         html, re.S):
        try:
            yield m.group(1), json.loads(m.group(2))
        except ValueError:
            continue


def _g(o, *caminho):
    try:
        for i in caminho:
            o = o[i]
        return o
    except (IndexError, KeyError, TypeError):
        return None


def _play_img(u, tam):
    return f"{u}={tam}" if isinstance(u, str) and u.startswith("https://") else None


def _play_app(pkg, nome, icone, capturas, nota, categoria, dev, descricao, instalacoes, gratis):
    resumo = " · ".join(x for x in (f"★ {nota}" if nota else "", categoria or "", "" if gratis else "Pago") if x)
    return {
        "tipo": "android", "origem": "play", "id": pkg, "id_play": pkg, "nome": nome or pkg,
        "resumo": resumo, "dev": dev or "", "icone": _play_img(icone, "w256"),
        "capturas": [c for c in (_play_img(u, "h720") for u in capturas or []) if c][:8],
        "descricao": texto_de_html(descricao or ""), "nota": nota or "", "categoria": categoria or "",
        "instalacoes": instalacoes or "", "gratis": gratis, "livre": False, "licenca": "proprietária",
        "site": f"{PLAY_WEB}/apps/details?id={pkg}",
    }


def _play_item_lista(it):
    """Resultado comum da busca: [[pkg, 7], ícone, capturas, nome, [nota], categoria, ...]."""
    pkg = _g(it, 0, 0)
    if not isinstance(pkg, str) or not _RE_PKG.match(pkg) or _g(it, 0, 1) != 7 or not isinstance(_g(it, 3), str):
        return None
    preco = _g(it, 8, 1, 0, 0)
    return _play_app(pkg, _g(it, 3), _g(it, 1, 3, 2), [_g(c, 3, 2) for c in _g(it, 2) or []], _g(it, 4, 0),
                     _g(it, 5), _g(it, 14), _g(it, 13, 1), _g(it, 15), preco in (0, None))


def _play_item_destaque(it):
    """O 1º resultado, em destaque, tem outro formato (o mesmo da página de detalhes)."""
    d = _g(it, 2)
    m = None
    for x in d or []:  # o link "details?id=<pacote>" (sem outros parâmetros) muda de posição
        u = _g(x, 0, 2)
        if isinstance(u, str) and (m := re.fullmatch(r"https://play\.google\.com/store/apps/details\?id=([\w.]+)", u)):
            break
    if not d or not m:
        return None
    return _play_de_detalhe(m.group(1), d)


def _play_de_detalhe(pkg, d):
    """Bloco no formato da página de detalhes (o do destaque da busca é o mesmo)."""
    if not isinstance(_g(d, 0, 0), str):
        return None
    preco = _g(d, 57, 0, 0, 0, 0, 1, 0, 0)
    return _play_app(pkg, _g(d, 0, 0), _g(d, 95, 0, 3, 2), [_g(c, 3, 2) for c in _g(d, 78, 0) or []],
                     _g(d, 51, 0, 0), _g(d, 79, 0, 0, 0), _g(d, 68, 0), _g(d, 72, 0, 1), _g(d, 13, 0),
                     preco in (0, None))


def play_buscar(termo, n=20, idioma="pt_BR", pais="BR"):
    q = urllib.parse.urlencode({"q": termo, "c": "apps", "hl": idioma, "gl": pais})
    try:
        req = urllib.request.Request(f"{PLAY_WEB}/search?{q}", headers={
            "User-Agent": UA_NAVEGADOR, "Accept-Language": idioma.replace("_", "-")})
        with urllib.request.urlopen(req, timeout=15) as r:
            html = r.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        raise ErroFonte(f"HTTP {e.code}") from e
    except (urllib.error.URLError, TimeoutError, OSError) as e:
        raise SemInternet(str(e)) from e
    out, vistos = [], set()

    def anda(o, prof=0):
        if prof > 14 or not isinstance(o, list):
            return
        a = _play_item_lista(o) if len(o) > 15 else None
        if a is None and len(o) > 2 and isinstance(_g(o, 2), list) and len(o[2]) > 95:
            a = _play_item_destaque(o)
        if a:
            if a["id"] not in vistos:
                vistos.add(a["id"])
                out.append(a)
            return
        for x in o:
            anda(x, prof + 1)
    for _k, d in _play_blocos(html):
        anda(d)
    return out[:n]


def play_detalhes(pkg, idioma="pt_BR", pais="BR"):
    """Ficha pública de um app na Play (nome, ícone, capturas, nota, categoria) ou None."""
    if not _RE_PKG.match(pkg or ""):
        return None
    q = urllib.parse.urlencode({"id": pkg, "hl": idioma, "gl": pais})
    try:
        req = urllib.request.Request(f"{PLAY_WEB}/apps/details?{q}", headers={
            "User-Agent": UA_NAVEGADOR, "Accept-Language": idioma.replace("_", "-")})
        with urllib.request.urlopen(req, timeout=15) as r:
            html = r.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        if e.code == 404:
            return None   # saiu da Play (ou não existe no Brasil)
        raise ErroFonte(f"HTTP {e.code}") from e
    except (urllib.error.URLError, TimeoutError, OSError) as e:
        raise SemInternet(str(e)) from e
    for _k, d in _play_blocos(html):
        f = _g(d, 1, 2)   # ds:5 → [_, [_, _, ficha]]; procura pela forma, não pela chave
        if isinstance(f, list) and len(f) > 95 and (a := _play_de_detalhe(pkg, f)):
            return a
    return None


_travas_play = {}


def play_colecao(nome, pacotes, validade=24 * 3600):
    """Vitrine da Play a partir de uma lista de pacotes, na mesma ordem; guardada por um dia
    (sem internet, a última guardada). Pedidos simultâneos da mesma vitrine (Início, herói, aba
    Android) baixam uma vez só: o segundo espera e lê o que o primeiro guardou."""
    return colecao_mista(f"play-{nome}", [f"play:{p}" for p in pacotes], validade)


def _ficha(item):
    origem, _, ident = item.partition(":")
    if origem == "play":
        return play_detalhes(ident)
    try:
        return flathub_detalhes(ident)
    except ErroFonte:
        return None   # saiu do Flathub


def colecao_mista(nome, itens, validade=24 * 3600):
    """Fichas completas (ícone, capturas, nota/categoria) de "play:<pacote>" e
    "flathub:<app-id>", na ordem dada; guardadas por um dia em ~/.cache/simba-loja/<nome>.json."""
    import threading
    with _travas_play.setdefault(nome, threading.Lock()):
        return _colecao_mista(nome, itens, validade)


def _colecao_mista(nome, pacotes, validade, renovar=False):
    arq = CACHE / f"{nome}.json"
    try:
        c = json.loads(arq.read_text())
        idade = time.time() - c["t"]
        if c.get("pacotes") == pacotes and c["apps"] and idade < (GUARDADO_SERVE if not renovar else validade):
            if idade >= validade:   # a de ontem aparece já; a de hoje fica para a próxima
                _renovar(nome, lambda: _colecao_mista(nome, pacotes, validade, renovar=True))
            return c["apps"]
    except (OSError, ValueError, KeyError, TypeError):
        c = None
    from concurrent.futures import ThreadPoolExecutor
    erros = []

    def um(pkg):
        try:
            return _ficha(pkg)
        except (SemInternet, ErroFonte) as e:
            erros.append(e)
            return None
    with ThreadPoolExecutor(6) as ex:
        apps = [a for a in ex.map(um, pacotes) if a]
    if not apps:
        if c and c.get("apps"):
            return c["apps"]
        if erros:
            raise erros[0]
        return []
    if len(erros) < len(pacotes) // 2:   # internet instável: não grava uma vitrine pela metade
        _guardar(arq, {"t": time.time(), "pacotes": pacotes, "apps": apps})
    return apps


# ---------------------------------------------------------------- Android (local)

SISTEMA_ANDROID = ("com.android.", "org.lineageos.", "com.google.android.", "android.")


def android_instalados():
    """{pacote: {nome, icone_arq}} pelos atalhos do menu (não precisa ligar o Android).
    Apps do próprio sistema Android (Configurações, Câmera…) ficam de fora."""
    apps = {}
    for f in sorted(APPS_DESKTOP.glob("waydroid.*.desktop")):
        pkg = f.name[len("waydroid."):-len(".desktop")]
        if pkg.startswith(SISTEMA_ANDROID):
            continue
        cp = configparser.ConfigParser(interpolation=None, strict=False)
        try:
            cp.read(f, encoding="utf-8")
            e = cp["Desktop Entry"]
        except (configparser.Error, KeyError, OSError):
            continue
        if e.get("NoDisplay", "").lower() == "true":
            continue
        nome = e.get("Name[pt_BR]") or e.get("Name") or pkg
        apps[pkg] = {"nome": nome, "icone_arq": e.get("Icon") or ""}
    return apps


def android_versoes():
    """{pacote: versionCode} dos apps instalados pelo usuário, via adb. None se o Android estiver
    desligado ou o adb não estiver autorizado (não liga o Android por conta própria)."""
    try:
        out = subprocess.run(["waydroid", "status"], capture_output=True, text=True, timeout=15).stdout
    except (OSError, subprocess.TimeoutExpired):
        return None
    if not any(l.split(":")[0].strip() == "Session" and "RUNNING" in l for l in out.splitlines()):
        return None
    try:
        sys.path.insert(0, "/usr/share/simba-apps/apk")
        import janelas  # noqa: E402
        adb = janelas.Adb()
        if not adb.conectar():
            return None
        out = adb.sh("pm", "list", "packages", "-3", "--show-versioncode")
    except Exception:  # noqa: BLE001
        return None
    if out is None:
        return None
    vers = {}
    for l in out.splitlines():
        m = re.match(r"package:(\S+)\s+versionCode:(\d+)", l.strip())
        if m:
            vers[m.group(1)] = int(m.group(2))
    return vers


def play_abrir(pkg=None, termo=None, url=None):
    """Abre a Aurora Store (página de um app da Google Play, uma busca) numa janela de celular.
    Quem faz é apk/play.py: modo tela única do Waydroid e intent com o pacote da Aurora explícito
    (sem seletor "abrir com"). Ver lá por que nunca `waydroid app launch/intent`."""
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "apk"))
    import play
    return play.abrir(pkg, termo, url)


def _abrir_play_cli(*a, **k):
    """Chamada por link (simba-play-link.desktop): sem traceback se o Android não responde."""
    try:
        return play_abrir(*a, **k)
    except Exception as e:  # noqa: BLE001
        print(f"aurora: {e}", file=sys.stderr)
        corpo = (_t("A Aurora Store ainda não está no Android. Abra a Loja e prepare o Android de novo.")
                 if str(e) == "sem-aurora" else _t("O Android não respondeu. Tente de novo."))
        try:
            subprocess.run(["notify-send", "-a", _t("Loja"), "-i", "simba-android",
                            _t("Não foi possível abrir a Aurora Store"), corpo], timeout=5)
        except OSError:
            pass
        return False


# ---------------------------------------------------------------- utilidades

class Ritmo:
    """Velocidade e tempo que falta, suavizados, a partir dos bytes já baixados."""

    def __init__(self):
        self.pontos = []

    def texto(self, n, total, dec=","):
        """"4,2 MB/s · faltam 2 min" ("" enquanto não dá para saber)."""
        t = time.monotonic()
        if self.pontos and n < self.pontos[-1][1]:
            self.pontos = []
        if not self.pontos or t - self.pontos[-1][0] >= 0.4:
            self.pontos.append((t, n))
        while len(self.pontos) > 2 and t - self.pontos[1][0] > 5:
            self.pontos.pop(0)
        t0, n0 = self.pontos[0]
        if t - t0 < 1 or n <= n0:
            return ""
        v = (n - n0) / (t - t0)
        falta = max(total - n, 0) / v if total else 0
        txt = f"{tamanho(v, dec)}/s"
        if falta >= 90:
            txt += " · " + _t("faltam %1 min", round(falta / 60))
        elif falta >= 3:
            txt += " · " + _t("faltam %1 s", int(falta // 5 * 5 + 5))
        return txt


def tamanho(n, dec=","):
    if not n:
        return ""
    n = float(n)
    for u in ("B", "KB", "MB", "GB"):
        if n < 1024 or u == "GB":
            return (f"{n:.0f} {u}" if u in ("B", "KB") else f"{n:.1f} {u}").replace(".", dec)
        n /= 1024


def mesclar(*listas):
    """Intercala resultados (1º de cada fonte, 2º de cada…), sem repetir."""
    out, vistos = [], set()
    for i in range(max((len(l) for l in listas), default=0)):
        for l in listas:
            if i < len(l):
                a = l[i]
                k = (a["tipo"], a["id"])
                if k not in vistos:
                    vistos.add(k)
                    out.append(a)
    return out


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "indexar":
        print(indexar(sys.argv[2], sys.argv[3]))
    elif len(sys.argv) in (2, 3) and sys.argv[1] == "abrir-play":
        # link market:// ou play.google.com (navegador, outros apps) → Aurora: simba-play-link.desktop
        u = sys.argv[2] if len(sys.argv) == 3 else ""
        m = re.match(r"(?:market://|https://play\.google\.com/store/apps/)(details|search)\?(.*)", u)
        q = urllib.parse.parse_qs(m.group(2)) if m else {}
        if m and m.group(1) == "details" and q.get("id"):
            ok = _abrir_play_cli(q["id"][0])
        elif m and q.get("q"):
            ok = _abrir_play_cli(termo=q["q"][0])
        else:
            ok = _abrir_play_cli()
        sys.exit(0 if ok else 1)
    elif len(sys.argv) >= 3 and sys.argv[1] == "play":
        for a in play_buscar(" ".join(sys.argv[2:])):
            print(f"{a['id']:45} {a['nome'][:30]:30} {a['resumo']:30} {a['dev'][:20]:20} caps={len(a['capturas'])} "
                  f"ic={'s' if a['icone'] else 'n'} {'grátis' if a['gratis'] else 'pago'}")
    elif len(sys.argv) >= 3 and sys.argv[1] == "buscar":
        termo = " ".join(sys.argv[2:])
        ind = IndiceFdroid()
        ind.carregar()
        for a in mesclar(flathub_buscar(termo, 10), fdroid_buscar(termo, ind, 10)):
            print(f"{a['tipo']:8} {a['origem']:8} {a['id']:45} {a['nome']}")
    else:
        print(__doc__)
