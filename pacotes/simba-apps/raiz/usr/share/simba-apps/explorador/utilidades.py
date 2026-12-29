"""Explorador de Arquivos: configuração, formatação, ícones e miniaturas."""
import hashlib
import json
import os
import subprocess
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import gi
import sys as _sys, os as _os  # noqa: E401
_sys.path.insert(0, _os.path.expanduser("/usr/share/simba-apps/idiomas"))
from simba_i18n import t as _t, DECIMAL as _DEC  # noqa: E402  (traduções: /usr/share/simba-apps/idiomas)

gi.require_version("Gtk", "4.0")
gi.require_version("GdkPixbuf", "2.0")
from gi.repository import GdkPixbuf, Gio, GLib  # noqa: E402

HOME = Path.home()
CONFIG = HOME / ".config/explorador/config.json"

# Atributos lidos de cada arquivo (DirectoryList / query_info)
ATRIBUTOS = ",".join([
    "standard::name", "standard::display-name", "standard::type", "standard::size", "standard::icon",
    # fast-content-type: só pelo nome (o content-type lê o começo do arquivo, o que numa
    # pasta de nuvem significa baixá-lo)
    "standard::symbolic-icon", "standard::fast-content-type", "standard::is-hidden", "standard::is-backup",
    "standard::is-symlink", "standard::target-uri", "standard::edit-name",
    "time::modified", "time::created", "time::access", "unix::mode", "owner::user",
    "access::can-read", "access::can-write", "access::can-execute", "access::can-trash", "access::can-delete",
    "access::can-rename", "thumbnail::path", "thumbnail::failed", "trash::orig-path", "trash::deletion-date",
])
# (sem filesystem::free/size: viraria um statfs por arquivo — numa nuvem, uma consulta à API cada)


def tipo(info):
    """Tipo MIME do item (content-type, se lido, senão o rápido pelo nome)."""
    # has_attribute antes: get_content_type() sem o atributo lido gera um GLib-CRITICAL por
    # item (milhares por janela, todos indo para o journal no modo residente)
    if info.has_attribute("standard::content-type"):
        ct = info.get_content_type()
        if ct:
            return ct
    return info.get_attribute_string("standard::fast-content-type") or ""


# Pastas montadas de nuvem (rclone): sem miniaturas nem leitura de conteúdo nelas.
_nuvens = {"t": 0.0, "pontos": ()}


def pontos_nuvem():
    agora = time.monotonic()
    if agora - _nuvens["t"] > 3:
        pts = []
        try:
            for l in open("/proc/self/mounts"):
                c = l.split()
                if len(c) > 2 and c[2].startswith("fuse.rclone") and "/simba-remoto/rede/" not in c[1]:
                    pts.append(c[1].encode().decode("unicode_escape"))
        except OSError:
            pass
        _nuvens["t"], _nuvens["pontos"] = agora, tuple(pts)
    return _nuvens["pontos"]


def em_nuvem(caminho_):
    return bool(caminho_) and any(caminho_ == p or caminho_.startswith(p + "/") for p in pontos_nuvem())


def pasta_xdg(tipo, padrao):
    p = GLib.get_user_special_dir(tipo)
    return Path(p) if p else HOME / padrao


PASTAS = [  # (id, nome, ícone, caminho)
    ("desktop", _t("Área de Trabalho"), "user-desktop", pasta_xdg(GLib.UserDirectory.DIRECTORY_DESKTOP, _t("Desktop"))),
    ("downloads", _t("Downloads"), "folder-download", pasta_xdg(GLib.UserDirectory.DIRECTORY_DOWNLOAD, _t("Downloads"))),
    ("documentos", _t("Documentos"), "folder-documents", pasta_xdg(GLib.UserDirectory.DIRECTORY_DOCUMENTS, _t("Documents"))),
    ("imagens", _t("Imagens"), "folder-pictures", pasta_xdg(GLib.UserDirectory.DIRECTORY_PICTURES, _t("Pictures"))),
    ("musicas", _t("Músicas"), "folder-music", pasta_xdg(GLib.UserDirectory.DIRECTORY_MUSIC, _t("Music"))),
    ("videos", _t("Vídeos"), "folder-videos", pasta_xdg(GLib.UserDirectory.DIRECTORY_VIDEOS, _t("Videos"))),
]
ICONE_PASTA = {str(p): i for _, _, i, p in PASTAS}
ICONE_PASTA[str(HOME)] = "user-home"
NOME_PASTA = {str(p): n for _, n, _, p in PASTAS}
NOME_PASTA[str(HOME)] = os.environ.get("USER", "Pasta pessoal").capitalize()


# ── configuração ────────────────────────────────────────────────────────────
PADRAO = {
    "fixados": [str(p) for _, _, _, p in PASTAS],
    "favoritos": [],
    "visao": "grande",            # extragrande | grande | media | pequena | lista | detalhes | blocos
    "ordem": "nome", "desc": False,
    "ocultos": False, "extensoes": True,
    "painel": "",                 # "" | "detalhes" | "visualizar"
    "lateral": 240,
    "abrirEm": "inicio",          # inicio | pessoal
    "cliqueUnico": False,
    "visaoPorPasta": {},
}


def ler_config():
    try:
        c = json.loads(CONFIG.read_text())
    except (OSError, ValueError):
        c = {}
    out = dict(PADRAO)
    out.update(c)
    return out


_trava_cfg = threading.Lock()


def gravar_config(c):
    with _trava_cfg:
        CONFIG.parent.mkdir(parents=True, exist_ok=True)
        tmp = CONFIG.with_suffix(".tmp")
        tmp.write_text(json.dumps(c, ensure_ascii=False, indent=1))
        tmp.replace(CONFIG)


# ── formatação ──────────────────────────────────────────────────────────────
def tamanho(n):
    if n is None:
        return ""
    for u in ("bytes", "KB", "MB", "GB", "TB"):
        if n < 1024 or u == "TB":
            if u == "bytes":
                return f"{n} bytes" if n != 1 else _t("1 byte")
            return f"{n:.1f} {u}".replace(".", _DEC) if n < 100 else f"{n:.0f} {u}"
        n /= 1024
    return ""


def data(dt):
    """GLib.DateTime → '02/11/2026 14:30' (hoje: 'Hoje, 14:30')."""
    if dt is None:
        return ""
    local = dt.to_local()
    agora = GLib.DateTime.new_now_local()
    if local.get_year() == agora.get_year() and local.get_day_of_year() == agora.get_day_of_year():
        return _t("Hoje, ") + local.format("%H:%M")
    ontem = agora.add_days(-1)
    if local.get_year() == ontem.get_year() and local.get_day_of_year() == ontem.get_day_of_year():
        return _t("Ontem, ") + local.format("%H:%M")
    return local.format("%d/%m/%Y %H:%M")


def tipo_desc(info):
    if info.get_file_type() == Gio.FileType.DIRECTORY:
        return _t("Pasta de arquivos")
    ct = tipo(info)
    d = Gio.content_type_get_description(ct) if ct else ""
    return d[:1].upper() + d[1:] if d else _t("Arquivo")


def arquivo_de(info):
    return info.get_attribute_object("standard::file")


def eh_pasta(info):
    return info.get_file_type() in (Gio.FileType.DIRECTORY, Gio.FileType.MOUNTABLE)


def caminho(gfile):
    return gfile.get_path() if gfile else None


def info_de(gfile):
    """FileInfo com standard::file (como os itens do Gtk.DirectoryList)."""
    try:
        i = gfile.query_info(ATRIBUTOS, Gio.FileQueryInfoFlags.NONE, None)
    except GLib.Error:
        return None
    i.set_attribute_object("standard::file", gfile)
    return i


def nome_livre(pasta, nome):
    """'foto.png' → 'foto (2).png' se já existir (Windows: 'foto - Cópia')."""
    alvo = Path(pasta) / nome
    if not alvo.exists() and not alvo.is_symlink():
        return alvo
    base, ext = os.path.splitext(nome)
    if base.endswith(".tar"):
        base, ext = base[:-4], ".tar" + ext
    n = 2
    while True:
        alvo = Path(pasta) / f"{base} ({n}){ext}"
        if not alvo.exists() and not alvo.is_symlink():
            return alvo
        n += 1


def abrir_terminal(pasta):
    subprocess.Popen(["xdg-terminal-exec", f"--dir={pasta}"], start_new_session=True,
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


# ── miniaturas (padrão freedesktop: ~/.cache/thumbnails) ────────────────────
CACHE_MINI = HOME / ".cache/thumbnails"
_falhas = set()
_executor = ThreadPoolExecutor(max_workers=3)
_executor_remoto = ThreadPoolExecutor(max_workers=6)      # esperam a rede, não o processador
MAX_INTEIRO = 8 << 20
IMAGENS = ("image/",)
VIDEOS = ("video/",)


APK = "application/vnd.android.package-archive"


def miniaturavel(ct):
    return bool(ct) and (ct.startswith(IMAGENS) or ct.startswith(VIDEOS) or ct in ("application/pdf", APK)) \
        and ct not in ("image/x-icon",)


def _icone_apk(origem, lado):
    """Ícone do próprio app Android (lido do APK, sem instalar) — o .apk aparece como o app."""
    import sys as _s
    if "/usr/share/simba-apps/apk" not in _s.path:
        _s.path.insert(0, "/usr/share/simba-apps/apk")
    import apk_info
    png = apk_info.icone_png(origem, lado)
    if not png:
        raise OSError("APK sem ícone")
    ld = GdkPixbuf.PixbufLoader()
    ld.write(png)
    ld.close()
    return ld.get_pixbuf()


def _arquivo_mini(uri, grande):
    pasta = CACHE_MINI / ("x-large" if grande else "large")
    return pasta / (hashlib.md5(uri.encode()).hexdigest() + ".png")


def copia_em_cache(caminho_, tamanho_):
    """Arquivo completo no cache do rclone mount (~/.cache/rclone/vfs/<remote>/...) ou None."""
    raiz = str(HOME / _t("Nuvem"))
    if not caminho_.startswith(raiz + "/"):
        return None
    rel = caminho_[len(raiz) + 1:]
    try:
        # o cache é esparso: só vale se os metadados disserem que o arquivo inteiro está lá
        meta = json.loads((HOME / ".cache/rclone/vfsMeta" / rel).read_text())
        rs = meta.get("Rs") or []
        inteiro = len(rs) == 1 and rs[0].get("Pos") == 0 and rs[0].get("Size") == meta.get("Size") == tamanho_
        return str(HOME / ".cache/rclone/vfs" / rel) if inteiro and tamanho_ > 0 else None
    except (OSError, ValueError, AttributeError):
        return None


# ── Status de sincronização estilo OneDrive ──────────────────────────────────
_sync_cache = {"t": 0.0, "pastas": set(), "sincronizando": False, "pausado": False, "erro": False}


def info_sincronizacao():
    agora = time.monotonic()
    if agora - _sync_cache["t"] > 2.0:
        pastas = set()
        sincronizando = False
        pausado = False
        erro = False

        cfg_path = HOME / ".config/conta/config.json"
        est_path = HOME / ".local/state/conta/estado.json"

        if cfg_path.exists():
            try:
                c = json.loads(cfg_path.read_text())
                cats = c.get("categorias", {})
                if cats.get("documentos", True):
                    pastas.add(str(HOME / "Documents"))
                    pastas.add(str(HOME / "Documentos"))
                if cats.get("imagens", True):
                    pastas.add(str(HOME / "Pictures"))
                    pastas.add(str(HOME / "Imagens"))
                pastas.add(str(HOME / "Desktop"))
                pastas.add(str(HOME / "Área de trabalho"))
                for p in c.get("pastas_personalizadas", []):
                    alvo = HOME / p if not os.path.isabs(p) else Path(p)
                    pastas.add(str(alvo))
            except Exception:
                pass

        if est_path.exists():
            try:
                e = json.loads(est_path.read_text())
                sincronizando = bool(e.get("sincronizando"))
                pausado = bool(e.get("pausado"))
                erro = e.get("resultado") == "erro"
            except Exception:
                pass

        _sync_cache["t"] = agora
        _sync_cache["pastas"] = pastas
        _sync_cache["sincronizando"] = sincronizando
        _sync_cache["pausado"] = pausado
        _sync_cache["erro"] = erro

    return _sync_cache


def status_arquivo(caminho_, info_=None):
    """Retorna (tipo, icone, dica) ou None para arquivos sem status de nuvem.
    Tipos: 'ok' (check verde), 'syncing' (setas circulares), 'cloud' (nuvem azul),
           'paused' (âmbar), 'error' (vermelho)."""
    if not caminho_:
        return None

    # 1. Pastas e arquivos dentro de Nuvem (rclone mounts: OneDrive, Google Drive, etc.)
    if em_nuvem(caminho_):
        if info_ and eh_pasta(info_):
            return ("ok", "simba-sync-ok-symbolic", _t("Disponível neste dispositivo"))
        sz = info_.get_size() if info_ else 0
        if copia_em_cache(caminho_, sz):
            return ("ok", "simba-sync-ok-symbolic", _t("Disponível neste dispositivo"))
        return ("cloud", "simba-sync-offline-symbolic", _t("Disponível quando conectado"))

    # 2. Pastas sincronizadas com Simba Conta (Google Drive)
    info_sync = info_sincronizacao()
    for p in info_sync["pastas"]:
        if caminho_ == p or caminho_.startswith(p + "/"):
            if info_sync["pausado"]:
                return ("paused", "simba-sync-paused-symbolic", _t("Sincronização pausada"))
            if info_sync["erro"]:
                return ("error", "simba-sync-alert-symbolic", _t("Erro de sincronização"))
            if info_sync["sincronizando"]:
                mtime = info_.get_modification_date_time() if info_ else None
                if mtime and (time.time() - mtime.to_unix() < 120):
                    return ("syncing", "simba-sync-syncing-symbolic", _t("Sincronizando…"))
            return ("ok", "simba-sync-ok-symbolic", _t("Disponível neste dispositivo"))

    return None


def _gerar_remota(origem, ct, uri, mtime, lado, destino, tam):
    """Foto de um aparelho do Simba Remoto: ele manda a prévia pronta (alguns KB), não o arquivo."""
    import remoto                              # aqui: o remoto usa este módulo
    tmp = destino.with_suffix(f".{os.getpid()}.{threading.get_ident()}.png")
    try:
        b = remoto.miniatura(origem, lado)
        if b:
            ld = GdkPixbuf.PixbufLoader()
            ld.write(b)
            ld.close()
            pb = ld.get_pixbuf()
        elif ct.startswith(IMAGENS) and tam <= MAX_INTEIRO:      # aparelho que ainda não faz prévias
            pb = GdkPixbuf.Pixbuf.new_from_file_at_scale(origem, lado, lado, True)
            pb = pb.apply_embedded_orientation() or pb
        else:
            _falhas.add(uri)
            return None
        pb.savev(str(tmp), "png", ["tEXt::Thumb::URI", "tEXt::Thumb::MTime", "compression"], [uri, str(mtime), "1"])
        tmp.replace(destino)
        return str(destino)
    except GLib.Error:
        _falhas.add(uri)
    except Exception:  # noqa: BLE001            a rede caiu: vale tentar de novo depois
        pass
    tmp.unlink(missing_ok=True)
    return None


def _gerar(gfile, ct, mtime, grande, local=None, mini=None):
    uri = gfile.get_uri()
    destino = _arquivo_mini(uri, grande)
    try:
        if destino.exists():
            pb = GdkPixbuf.Pixbuf.new_from_file(str(destino))
            if pb.get_option("tEXt::Thumb::MTime") == str(mtime):
                return str(destino)
    except GLib.Error:
        pass
    origem = local or gfile.get_path()
    if not origem or uri in _falhas:
        return None
    lado = 512 if grande else 256
    destino.parent.mkdir(parents=True, exist_ok=True)
    if mini is not None:
        return _gerar_remota(origem, ct, uri, mtime, lado, destino, mini)
    tmp = destino.with_suffix(f".{os.getpid()}.{threading.get_ident()}.png")
    try:
        if ct == APK:
            pb = _icone_apk(origem, lado)
        elif ct.startswith(IMAGENS):
            pb = GdkPixbuf.Pixbuf.new_from_file_at_scale(origem, lado, lado, True)
            pb = pb.apply_embedded_orientation() or pb
        else:
            if ct.startswith(VIDEOS):
                cmd = ["ffmpegthumbnailer", "-i", origem, "-o", str(tmp), "-s", str(lado), "-c", "png", "-t", "15%"]
            else:
                cmd = ["pdftoppm", "-png", "-singlefile", "-scale-to", str(lado), "-f", "1", "-l", "1", origem, str(tmp)[:-4]]
            subprocess.run(cmd, capture_output=True, timeout=25)
            if not tmp.exists():
                raise OSError(_t("sem imagem"))
            pb = GdkPixbuf.Pixbuf.new_from_file(str(tmp))
        pb.savev(str(tmp), "png", ["tEXt::Thumb::URI", "tEXt::Thumb::MTime"], [uri, str(mtime)])
        tmp.replace(destino)
        return str(destino)
    except Exception:  # noqa: BLE001
        _falhas.add(uri)
        try:
            tmp.unlink()
        except OSError:
            pass
        return None


def _textura(caminho):
    """Decodifica o PNG fora do laço do GTK (GdkTexture é imutável, pode nascer em outra thread)."""
    from gi.repository import Gdk
    try:
        return Gdk.Texture.new_from_filename(caminho)
    except Exception:  # noqa: BLE001
        return None


def pedir_miniatura(info, grande, pronto, vivo=None):
    """Gera/acha a miniatura em segundo plano; pronto(textura) no laço do GTK.
    vivo(): o item ainda está na tela? (rolando rápido, os que já passaram não entram na frente)
    Nada de decodificar imagem na thread principal: abrir pasta/Início não engasga."""
    gfile = arquivo_de(info)
    ct = tipo(info)
    mtime = info.get_attribute_uint64("time::modified")
    if not gfile or not miniaturavel(ct):
        return
    local = None
    if em_nuvem(gfile.get_path()):
        # gerar baixaria o arquivo inteiro da nuvem: só se já estiver no cache do rclone
        local = copia_em_cache(gfile.get_path(), info.get_size())
        if not local:
            return
    pronta = None
    if not grande:
        pronta = info.get_attribute_byte_string("thumbnail::path") if info.has_attribute("thumbnail::path") else None

    import remoto                              # aqui: o remoto usa este módulo
    distante = remoto.dentro(gfile.get_path()) and remoto.rapido()

    def trabalho():
        if vivo and not vivo():
            return
        r = pronta if pronta and os.path.exists(pronta) else _gerar(gfile, ct, mtime, grande, local,
                                                                    info.get_size() if distante else None)
        tex = _textura(r) if r else None
        if tex is not None:
            GLib.idle_add(pronto, tex)
    # só depois de a janela montar os itens: as threads disputariam o Python com ela e a pasta demoraria a aparecer
    GLib.idle_add(lambda: ((_executor_remoto if distante else _executor).submit(trabalho), False)[1], priority=GLib.PRIORITY_LOW)


def mostrar_uso(barra, legenda, usado, total, curto=False):
    """Barra + texto de espaço de um disco ou nuvem. Conta acima da cota (nuvem cujo
    plano diminuiu) não estoura a barra: fica cheia, vermelha e diz quanto passou."""
    frac = usado / total
    barra.set_value(min(1.0, max(0.0, frac)))
    barra.set_visible(True)
    if frac >= 0.9:
        barra.add_css_class("cheio")
    if usado > total:
        acima = tamanho(usado - total)
        legenda.set_label(_t("Cheio · %1 acima do limite de %2", acima, tamanho(total)) if curto else
                          _t("Armazenamento cheio · %1 usados de %2 (%3 acima do limite)", tamanho(usado), tamanho(total), acima))
        legenda.add_css_class("perigo")
        legenda.set_tooltip_text(_t("Libere espaço ou aumente o plano: enquanto estiver acima do limite, "
                                 "arquivos novos não são enviados para a nuvem."))
    else:
        legenda.set_label(_t("%1 livres de %2", tamanho(total - usado), tamanho(total)))


def mini_no_icone(info, img):
    """Ícones pequenos (lista, detalhes, recentes): troca o ícone do tipo pela miniatura
    de verdade quando ela fica pronta. Linhas são recicladas: um token por pedido."""
    token = object()
    img._token_mini = token
    if not miniaturavel(tipo(info)):
        return

    def pronto(tex):
        if getattr(img, "_token_mini", None) is token:
            img.set_from_paintable(tex)
        return False
    pedir_miniatura(info, False, pronto, lambda: getattr(img, "_token_mini", None) is token)


def tempo():
    return time.monotonic()


def coords(widget, alvo, x, y):
    """translate_coordinates em qualquer versão do PyGObject: (x, y) ou (ok, x, y)."""
    r = widget.translate_coordinates(alvo, x, y)
    if r is None:
        return x, y
    return (r[1], r[2]) if len(r) == 3 else (r[0], r[1])


def retangulo(x, y, w=1, h=1):
    from gi.repository import Gdk
    r = Gdk.Rectangle()
    r.x, r.y, r.width, r.height = int(x), int(y), int(w), int(h)
    return r


# ── liberar memória de widgets descartados ──────────────────────────────────
# As funções Python ligadas a sinais (e header/filter/sort funcs) ficam presas pelo lado C:
# um ciclo que o coletor do Python não enxerga. Sem desmontar, cada pasta visitada e cada
# janela fechada ficavam inteiras na memória (uns 7 MB por janela no Explorador residente).
def coletar(raiz):
    """Tudo que é só desta árvore: widgets, gestos/atalhos, fábricas e modelos das listas,
    ações. Objetos compartilhados (copiador, monitor de volumes, estilo) não entram."""
    from gi.repository import Gtk
    vistos, pilha, todos = set(), [raiz], []
    while pilha:
        o = pilha.pop()
        if o is None or id(o) in vistos:
            continue
        vistos.add(id(o))
        todos.append(o)
        if isinstance(o, Gtk.Widget):
            c = o.get_first_child()
            while c is not None:
                pilha.append(c)
                c = c.get_next_sibling()
            ctl = o.observe_controllers()
            pilha.extend(ctl.get_item(k) for k in range(ctl.get_n_items()))
            # fábricas: só têm sinais nossos. Os modelos não entram (o GTK liga sinais internos
            # neles); quem os criou solta os seus em liberar()
            if isinstance(o, (Gtk.ListView, Gtk.GridView)):
                pilha.append(o.get_factory())
            elif isinstance(o, Gtk.ColumnView):
                cols = o.get_columns()
                pilha.extend(cols.get_item(k).get_factory() for k in range(cols.get_n_items()))
        if isinstance(o, Gio.ActionMap):
            pilha.extend(o.lookup_action(n) for n in o.list_actions())
    return todos


def liberar(todos, poupar=()):
    """Desliga os sinais e solta as referências Python do que coletar() juntou. Quem tem
    liberar() (Vista, Inicio, Lateral…) solta antes o que só ele sabe (modelos, globais)."""
    from gi.repository import GObject
    for o in todos:
        if hasattr(type(o), "liberar"):
            try:
                o.liberar()
            except Exception:  # noqa: BLE001
                pass
        if not any(o is x for x in poupar):
            GObject.signal_handlers_destroy(o)
        d = getattr(o, "__dict__", None)
        if d:
            d.clear()
    todos.clear()
    return False


def descartar_depois(widget):
    """Widget que acabou de sair da tela (página trocada): desmonta num instante, sem pressa."""
    todos = coletar(widget)
    GLib.timeout_add(300, liberar, todos)

