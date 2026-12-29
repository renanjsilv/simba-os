"""Arquivos entre aparelhos da mesma rede (a pasta "Simba Remoto" do explorador). Ver PROTOCOLO.md.

Separado do acesso à tela: porta 21120, UDP para se achar e HTTPS para conversar. Cada aparelho tem
um certificado próprio e o endereço dele É a impressão digital (SHA-256) do certificado; quem conecta
confere antes de mandar qualquer coisa. Entrar depende de alguém aceitar do outro lado: o aceite
devolve uma ficha secreta, guardada só se a pessoa marcou "nunca mais perguntar".

Quem recebe só mostra as pastas escolhidas, e ninguém apaga, renomeia ou substitui nada de longe.
Só biblioteca padrão (+ cryptography para criar o certificado): este processo fica sempre aberto.
"""
import base64
import datetime
import hashlib
import hmac
import http.client
import http.server
import ipaddress
import json
import logging
import mimetypes
import os
import secrets
import shutil
import signal
import socket
import ssl
import subprocess
import sys
import threading
import time
from email.utils import formatdate
from pathlib import Path
from urllib.parse import parse_qs, quote, unquote, urlsplit
from xml.sax.saxutils import escape

from .arquivos import nome_seguro, pasta_downloads
from .config import CONFIG, carregar_config
from .perfil import meu_perfil, sistema
from .sinal import _broadcasts

log = logging.getLogger("simba-remoto.rede")
PORTA = int(os.environ.get("SIMBA_REMOTO_PORTA_ARQUIVOS") or 21120)
ANUNCIO, CONSULTA = b"SRF1", b"SRFQ"
VALIDADE = 75               # segundos sem anúncio: saiu da rede
PRAZO_PEDIDO = 60
FICHA_CURTA = 12 * 3600     # aceite sem "nunca mais perguntar"
BLOCO = 256 * 1024
PASTA = CONFIG / "arquivos"


_trava_arq = threading.Lock()


def _privado(arq, texto):
    """Grava de uma vez só, legível apenas pelo dono (vários fios podem gravar o mesmo arquivo)."""
    with _trava_arq:
        arq.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
        tmp = arq.with_name(arq.name + ".novo")
        with os.fdopen(os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w", encoding="utf-8") as f:
            f.write(texto)
        os.replace(tmp, arq)


def identidade():
    """(certificado, chave, id). Criados na primeira vez."""
    cert, chave = PASTA / "certificado.pem", PASTA / "chave.pem"
    if not (cert.exists() and chave.exists()):
        from cryptography import x509
        from cryptography.hazmat.primitives import hashes, serialization
        from cryptography.hazmat.primitives.asymmetric import ec
        from cryptography.x509.oid import NameOID
        k = ec.generate_private_key(ec.SECP256R1())
        nome = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "Simba Remoto")])
        hoje = datetime.datetime.now(datetime.timezone.utc)
        c = (x509.CertificateBuilder().subject_name(nome).issuer_name(nome).public_key(k.public_key())
             .serial_number(x509.random_serial_number()).not_valid_before(hoje - datetime.timedelta(days=2))
             .not_valid_after(hoje + datetime.timedelta(days=365 * 40)).sign(k, hashes.SHA256()))
        _privado(chave, k.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                                        serialization.NoEncryption()).decode())
        _privado(cert, c.public_bytes(serialization.Encoding.PEM).decode())
    der = ssl.PEM_cert_to_DER_cert(cert.read_text())
    return str(cert), str(chave), hashlib.sha256(der).hexdigest()


def pastas_padrao():
    """As pastas pessoais: {nome mostrado: caminho}."""
    casa = Path.home()
    saida = {}
    if sys.platform == "win32":
        pares = (("Documentos", "Documents"), ("Downloads", "Downloads"), ("Imagens", "Pictures"),
                 ("Músicas", "Music"), ("Vídeos", "Videos"))
        chaves = {"Documents": "Personal", "Downloads": "{374DE290-123F-4565-9164-39C4925E467B}",
                  "Pictures": "My Pictures", "Music": "My Music", "Videos": "My Video"}
        import winreg
        for nome, d in pares:
            p = casa / d
            try:
                with winreg.OpenKey(winreg.HKEY_CURRENT_USER,
                                    r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders") as k:
                    p = Path(os.path.expandvars(winreg.QueryValueEx(k, chaves[d])[0]))
            except OSError:
                pass
            if p.is_dir():
                saida[nome] = str(p)
        return saida
    dirs = {}
    try:
        base = Path(os.environ.get("XDG_CONFIG_HOME", casa / ".config"))
        for linha in (base / "user-dirs.dirs").read_text().splitlines():
            if linha.startswith("XDG_") and "=" in linha:
                k, v = linha.split("=", 1)
                dirs[k] = v.strip().strip('"').replace("$HOME", str(casa))
    except OSError:
        pass
    for k, nome in (("DOCUMENTS", "Documentos"), ("DOWNLOAD", "Downloads"), ("PICTURES", "Imagens"),
                    ("MUSIC", "Músicas"), ("VIDEOS", "Vídeos")):
        p = dirs.get(f"XDG_{k}_DIR")
        if p and os.path.isdir(p) and os.path.realpath(p) != os.path.realpath(casa):
            saida[nome] = p
    return saida


def nome_livre(pasta, nome):
    """Nunca substitui: "foto.jpg" vira "foto (2).jpg"."""
    p = Path(pasta) / nome
    base, ext = os.path.splitext(nome)
    n = 2
    while os.path.lexists(p):
        p = Path(pasta) / f"{base} ({n}){ext}"
        n += 1
    return p


class Erro(Exception):
    def __init__(self, codigo, motivo):
        super().__init__(motivo)
        self.codigo, self.motivo = codigo, motivo


# ───────────────────────────────────────────────── estado guardado
class Estado:
    """~/.config/simba-remoto/arquivos/estado.json"""

    def __init__(self):
        self.trava = threading.RLock()
        self.arq = PASTA / "estado.json"
        try:
            self.d = json.loads(self.arq.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            self.d = {}
        self.d.setdefault("visivel", True)
        self.d.setdefault("pastas", None)        # None = pastas pessoais; senão {nome: caminho}
        self.d.setdefault("liberados", {})       # quem entra aqui: id -> {ficha (hash), nome, so, gravar}
        self.d.setdefault("fichas", {})          # onde este aparelho entra: id -> {ficha, nome, so, ip, gravar}

    def salvar(self):
        with self.trava:
            _privado(self.arq, json.dumps(self.d, indent=2, ensure_ascii=False))

    def pastas(self):
        p = self.d["pastas"]
        return {n: c for n, c in (pastas_padrao() if p is None else p).items() if os.path.isdir(c)}


def _hash(ficha):
    return hashlib.sha256(ficha.encode()).hexdigest()


# ───────────────────────────────────────────────── arquivos daqui
def resolver(pastas, caminho):
    """Caminho virtual ("/Documentos/a.txt") → caminho real, sem nunca sair das pastas escolhidas."""
    partes = [p for p in caminho.split("/") if p]
    if not partes:
        return None
    if any(p in (".", "..") or p.startswith(".") or "\\" in p or "\0" in p or
           (sys.platform == "win32" and ":" in p) for p in partes) or partes[0] not in pastas:
        raise Erro(404, "não encontrado")
    raiz = os.path.realpath(pastas[partes[0]])
    real = os.path.realpath(os.path.join(raiz, *partes[1:]))
    if real != raiz and os.path.commonpath([raiz, real]) != raiz:
        raise Erro(404, "não encontrado")     # atalho que aponta para fora
    # um atalho dentro da pasta não pode revelar o que está oculto
    if any(p.startswith(".") for p in os.path.relpath(real, raiz).split(os.sep) if p != "."):
        raise Erro(404, "não encontrado")
    return real


def _oculto(e):
    if e.name.startswith("."):
        return True
    if sys.platform == "win32":
        try:
            return bool(e.stat(follow_symlinks=False).st_file_attributes & 0x6)   # oculto ou de sistema
        except OSError:
            return True
    return False


def listar(pastas, caminho):
    real = resolver(pastas, caminho)
    if real is None:
        return [{"n": n, "d": True, "t": 0, "m": int(os.stat(c).st_mtime)} for n, c in pastas.items()]
    saida = []
    try:
        with os.scandir(real) as it:
            for e in it:
                if _oculto(e) or e.name.endswith(".simba-parte"):
                    continue
                try:
                    if e.is_symlink():
                        resolver(pastas, caminho.rstrip("/") + "/" + e.name)
                    st = e.stat()
                    pasta = e.is_dir()
                    if not pasta and not e.is_file():
                        continue
                    e.name.encode()
                except (OSError, Erro, UnicodeError):
                    continue
                saida.append({"n": e.name, "d": pasta, "t": 0 if pasta else st.st_size, "m": int(st.st_mtime)})
    except NotADirectoryError:
        raise Erro(400, "não é uma pasta")
    except FileNotFoundError:
        raise Erro(404, "não encontrado")
    except PermissionError:
        raise Erro(403, "sem permissão")
    return sorted(saida, key=lambda i: (not i["d"], i["n"].lower()))


def faixa(cabecalho, tam):
    """"bytes=a-b" → (início, fim exclusivo, é parcial)."""
    if not cabecalho or not cabecalho.startswith("bytes=") or "," in cabecalho:
        return 0, tam, False
    a, _, b = cabecalho[6:].partition("-")
    try:
        if a:
            ini, fim = int(a), min(int(b) + 1 if b else tam, tam)
        else:
            ini, fim = max(0, tam - int(b)), tam
    except ValueError:
        return 0, tam, False
    if ini >= tam or ini >= fim:
        raise Erro(416, "faixa inválida")
    return ini, fim, True


# ───────────────────────────────────────────────── servidores HTTP
class _Base(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    timeout = 90
    server_version, sys_version = "SimbaRemoto", ""

    def log_message(self, *a):
        pass

    def _json(self, d, codigo=200):
        b = json.dumps(d, ensure_ascii=False).encode()
        self.send_response(codigo)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        if self.command != "HEAD":
            self.wfile.write(b)

    def _corpo(self, maximo=256 * 1024):
        try:
            n = int(self.headers.get("Content-Length") or 0)
        except ValueError:
            n = -1
        if n < 0 or n > maximo:
            self.close_connection = True
            raise Erro(413, "grande demais")
        try:
            d = json.loads(self.rfile.read(n) or b"{}")
        except ValueError:
            raise Erro(400, "pedido inválido")
        if not isinstance(d, dict):
            raise Erro(400, "pedido inválido")
        return d

    def _rodar(self, fn):
        self._respondeu = False
        try:
            fn()
        except Erro as e:
            self.close_connection = True      # pode ter sobrado corpo sem ler
            try:
                self._json({"ok": False, "motivo": e.motivo}, e.codigo)
            except OSError:
                pass
        except (OSError, ssl.SSLError) as e:
            self.close_connection = True
            log.debug("conexão: %s", e)
        except Exception:
            self.close_connection = True
            log.exception("erro atendendo %s", self.command)


class _Externo(_Base):
    """O que os outros aparelhos veem."""

    def _quem(self, gravar=False):
        r = self.server.rede.conferir(self.headers.get("Authorization") or "")
        if not r:
            raise Erro(401, "precisa de permissão")
        if gravar and not r.get("gravar"):
            raise Erro(403, "este aparelho não aceita receber arquivos seus")
        return r

    def do_GET(self):
        self._rodar(self._get)

    do_HEAD = do_GET

    def _get(self):
        rede, u = self.server.rede, urlsplit(self.path)
        c = (parse_qs(u.query).get("c") or ["/"])[0]
        if u.path == "/info":
            return self._json(rede.cartao())
        quem = self._quem()
        if u.path == "/lista":
            return self._json({"itens": listar(rede.estado.pastas(), c), "gravar": bool(quem.get("gravar"))})
        if u.path != "/arq":
            raise Erro(404, "não encontrado")
        real = resolver(rede.estado.pastas(), c)
        if not real or not os.path.isfile(real):
            raise Erro(404, "não encontrado")
        with open(real, "rb") as f:
            tam = os.fstat(f.fileno()).st_size
            ini, fim, parcial = faixa(self.headers.get("Range"), tam)
            self.send_response(206 if parcial else 200)
            self.send_header("Content-Type", mimetypes.guess_type(real)[0] or "application/octet-stream")
            self.send_header("Content-Length", str(fim - ini))
            self.send_header("Accept-Ranges", "bytes")
            if parcial:
                self.send_header("Content-Range", f"bytes {ini}-{fim - 1}/{tam}")
            self.end_headers()
            if self.command == "HEAD":
                return
            f.seek(ini)
            resta = fim - ini
            while resta:
                b = f.read(min(BLOCO, resta))
                if not b:
                    self.close_connection = True      # o arquivo encolheu no meio
                    return
                self.wfile.write(b)
                resta -= len(b)

    def do_POST(self):
        self._rodar(self._post)

    def _post(self):
        rede, u = self.server.rede, urlsplit(self.path)
        if u.path == "/pedir":
            return self._json(rede.receber_pedido(self._corpo(), self.client_address[0]))
        if u.path == "/pasta":
            self._quem(gravar=True)
            d = self._corpo()
            destino = rede.destino(str(d.get("c") or ""))
            p = nome_livre(destino, nome_seguro(d.get("n") or "Pasta"))
            p.mkdir()
            return self._json({"ok": True, "n": p.name})
        raise Erro(404, "não encontrado")

    def do_PUT(self):
        self._rodar(self._put)

    def _put(self):
        """PUT /arq?c=<pasta de destino, ~ = Downloads/Simba Remoto>&n=<nome>&resta=<quantos faltam>"""
        rede, u = self.server.rede, urlsplit(self.path)
        quem = self._quem(gravar=True)
        if u.path != "/arq":
            raise Erro(404, "não encontrado")
        q = parse_qs(u.query)
        try:
            tam = int(self.headers["Content-Length"])
            assert tam >= 0
        except (TypeError, ValueError, AssertionError):
            raise Erro(411, "faltou o tamanho")
        destino = rede.destino((q.get("c") or [""])[0])
        if shutil.disk_usage(destino).free < tam + 64 * 1024 * 1024:
            raise Erro(507, "não há espaço no outro aparelho")
        parte = Path(destino) / f".{secrets.token_hex(8)}.simba-parte"
        try:
            with open(parte, "xb") as f:
                resta = tam
                while resta:
                    b = self.rfile.read(min(BLOCO, resta))
                    if not b:
                        raise Erro(400, "a conexão caiu no meio")
                    f.write(b)
                    resta -= len(b)
            with rede.trava_nome:
                final = nome_livre(destino, nome_seguro((q.get("n") or ["arquivo"])[0]))
                os.rename(parte, final)
        finally:
            parte.unlink(missing_ok=True)
        self._json({"ok": True, "n": final.name})
        rede.chegou(quem, final, (q.get("resta") or ["0"])[0] == "0")


class _Local(_Base):
    """Só para este computador (127.0.0.1 + senha): o explorador (/api) e a montagem (/dav)."""

    def _get(self):
        self._entrar()
        if self.path == "/api/estado":
            return self._json(self.server.rede.resumo())
        self._dav()

    def do_GET(self):
        self._rodar(self._get)

    do_HEAD = do_GET

    def _entrar(self):
        certo = "Basic " + base64.b64encode(f"simba:{self.server.rede.senha}".encode()).decode()
        if not hmac.compare_digest((self.headers.get("Authorization") or "").encode(), certo.encode()):
            raise Erro(401, "senha")

    def do_POST(self):
        def fn():
            self._entrar()
            d, rede = self._corpo(4 << 20), self.server.rede
            if self.path == "/api/mini":
                b = rede.miniatura(d.get("id"), str(d.get("c")), int(d.get("lado") or 256))
                self.send_response(200)
                self.send_header("Content-Type", "image/jpeg")
                self.send_header("Content-Length", str(len(b)))
                self.end_headers()
                return self.wfile.write(b)
            acao = {"/api/pedir": lambda: rede.pedir(d["id"]),
                    "/api/abrir": lambda: rede.abrir(d["id"]),
                    "/api/enviar": lambda: rede.enviar(d["id"], d["arquivos"], d.get("destino") or ""),
                    "/api/cancelar": lambda: rede.cancelar(d["tid"]),
                    "/api/lista": lambda: rede.listar_agora(d["id"], d["c"]),
                    "/api/ajustes": lambda: rede.ajustar(d)}.get(self.path)
            if not acao:
                raise Erro(404, "não encontrado")
            try:
                self._json({"ok": True, **(acao() or {})})
            except KeyError as e:
                raise Erro(400, f"faltou {e}")
        self._rodar(fn)

    def do_OPTIONS(self):
        self.send_response(200)
        self.send_header("DAV", "1")
        self.send_header("Allow", "OPTIONS, GET, HEAD, PROPFIND")
        self.send_header("Content-Length", "0")
        self.end_headers()

    def _alvo(self):
        partes = unquote(urlsplit(self.path).path).split("/", 3)      # '', 'dav', id, resto
        if len(partes) < 3 or partes[1] != "dav":
            raise Erro(404, "não encontrado")
        return partes[2], "/" + (partes[3] if len(partes) > 3 else "").strip("/")

    def _dav(self):
        aid, caminho = self._alvo()
        cab = {"Range": self.headers["Range"]} if self.headers.get("Range") else {}
        con, r = self.server.rede.chamar(aid, self.command, "/arq?c=" + quote(caminho, safe=""), cab=cab)
        try:
            self.send_response(r.status)
            for k in ("Content-Type", "Content-Length", "Content-Range", "Accept-Ranges"):
                if r.getheader(k):
                    self.send_header(k, r.getheader(k))
            self.end_headers()
            if self.command != "HEAD":
                enviado, esperado = 0, int(r.getheader("Content-Length") or 0)
                while b := r.read(BLOCO):
                    self.wfile.write(b)
                    enviado += len(b)
                if enviado < esperado:
                    self.close_connection = True
        finally:
            con.close()

    def do_PROPFIND(self):
        def fn():
            self._entrar()
            n = int(self.headers.get("Content-Length") or 0)
            self.rfile.read(min(n, 1 << 20))
            aid, caminho = self._alvo()
            rede = self.server.rede
            if caminho == "/":
                eu = {"n": "", "d": True, "t": 0, "m": 0}
            else:
                pai, _, nome = caminho.rpartition("/")
                eu = next((i for i in rede.listar_em(aid, pai or "/") if i["n"] == nome), None)
                if not eu:
                    raise Erro(404, "não encontrado")
            base = f"/dav/{aid}" + ("" if caminho == "/" else caminho)
            itens = [(base, eu)]
            if self.headers.get("Depth") != "0" and eu["d"]:
                itens += [(f"{base}/{i['n']}", i) for i in rede.listar_em(aid, caminho, novo=True)]
            x = ['<?xml version="1.0" encoding="utf-8"?><D:multistatus xmlns:D="DAV:">']
            for cam, i in itens:
                x.append(f"<D:response><D:href>{escape(quote(cam))}{'/' if i['d'] else ''}</D:href><D:propstat><D:prop>"
                         f"<D:displayname>{escape(i['n'])}</D:displayname>"
                         f"<D:getlastmodified>{formatdate(i['m'], usegmt=True)}</D:getlastmodified>"
                         + ("<D:resourcetype><D:collection/></D:resourcetype>" if i["d"] else
                            f"<D:resourcetype/><D:getcontentlength>{i['t']}</D:getcontentlength>")
                         + "</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>")
            b = ("".join(x) + "</D:multistatus>").encode()
            self.send_response(207)
            self.send_header("Content-Type", "application/xml; charset=utf-8")
            self.send_header("Content-Length", str(len(b)))
            self.end_headers()
            self.wfile.write(b)
        self._rodar(fn)


class _Servidor(http.server.ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = sys.platform != "win32"     # no Windows isso deixaria outro programa roubar a porta
    MAX = 64

    def __init__(self, onde, classe, rede, ctx=None):
        self.rede, self.ctx = rede, ctx
        self.vagas = threading.BoundedSemaphore(self.MAX)
        super().__init__(onde, classe)

    def verify_request(self, request, addr):
        # só a rede local: mesmo com a porta exposta, ninguém de fora entra
        ip = ipaddress.ip_address(addr[0])
        return ip.is_private or ip.is_link_local or ip.is_loopback

    def process_request(self, request, addr):
        if not self.vagas.acquire(blocking=False):
            return self.shutdown_request(request)
        super().process_request(request, addr)

    def process_request_thread(self, request, addr):
        try:
            if self.ctx:
                request.settimeout(10)
                try:
                    request = self.ctx.wrap_socket(request, server_side=True)
                except (OSError, ssl.SSLError):
                    return self.shutdown_request(request)
            super().process_request_thread(request, addr)
        finally:
            self.vagas.release()

    def handle_error(self, request, addr):
        log.debug("erro com %s", addr, exc_info=True)


# ───────────────────────────────────────────────── a rede
class Rede:
    """`perguntar(info)` -> {"aceito", "gravar", "sempre"} (bloqueia até a pessoa responder);
    `avisar(tipo, **dados)`: "aparelhos", "transferencia", "chegou"."""

    def __init__(self, perguntar, avisar=None, montar=None):
        self.perguntar, self._avisar, self.montador = perguntar, avisar, montar
        self.estado = Estado()
        self.cert, self.chave, self.id = identidade()
        self.vizinhos = {}          # id -> {nome, so, ip, porta, visto}
        self.curtas = {}            # hash da ficha -> {nome, so, gravar, expira} (aceites desta vez)
        self.fichas_curtas = {}     # id -> ficha dos outros que não pediram para lembrar
        self.trava, self.trava_nome = threading.RLock(), threading.Lock()
        self.pedido = threading.Lock()
        self.castigo = {}           # ip -> até quando não pergunta de novo
        self.transf = {}            # tid -> dict
        self.cache = {}             # (id, caminho) -> (quando, itens)
        self.abertas = {}           # id -> [(conexão, desde quando)] prontas para mais miniaturas
        self.senha = secrets.token_urlsafe(24)
        self.sair = threading.Event()
        self.sock = None
        self.ctx_cliente = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
        self.ctx_cliente.check_hostname = False
        self.ctx_cliente.verify_mode = ssl.CERT_NONE       # quem confere é ligar(), pela impressão digital
        self.ctx_cliente.minimum_version = ssl.TLSVersion.TLSv1_2

    def avisar(self, tipo, **d):
        if self._avisar:
            try:
                self._avisar(tipo, d)
            except Exception:
                log.exception("aviso %s", tipo)

    # ── ligar e desligar
    def iniciar(self):
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.minimum_version = ssl.TLSVersion.TLSv1_2
        ctx.load_cert_chain(self.cert, self.chave)
        self.externo = _Servidor(("0.0.0.0", PORTA), _Externo, self, ctx)
        self.local = _Servidor(("127.0.0.1", 0), _Local, self)
        self.porta_local = self.local.server_address[1]
        s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        if sys.platform != "win32":
            s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        s.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
        s.bind(("0.0.0.0", PORTA))
        self.sock = s
        for fn in (self.externo.serve_forever, self.local.serve_forever, self._ouvir, self._laco):
            threading.Thread(target=fn, daemon=True).start()
        log.info("arquivos na rede: porta %d, id %s…", PORTA, self.id[:8])

    def parar(self):
        self.sair.set()
        if self.estado.d["visivel"]:
            self._mandar(ANUNCIO + json.dumps({"id": self.id, "tchau": 1}).encode())
        if self.montador:
            self.montador.soltar_tudo()
        for x in (self.externo, self.local):
            x.shutdown()
            x.server_close()
        self.sock.close()

    # ── achar os outros
    def cartao(self):
        return {"id": self.id, "n": carregar_config()["nome"][:40], "s": sistema(), "p": PORTA, "v": 1}

    def _mandar(self, pacote, addr=None):
        for a in ([addr] if addr else [(d, PORTA) for d in _broadcasts()]):
            try:
                self.sock.sendto(pacote, a)
            except OSError:
                pass

    def _anunciar(self, addr=None):
        if self.estado.d["visivel"]:
            self._mandar(ANUNCIO + json.dumps(self.cartao(), ensure_ascii=False).encode(), addr)

    def procurar(self):
        self._mandar(CONSULTA)
        for f in list(self.estado.d["fichas"].values()):       # redes que não repassam broadcast
            if f.get("ip"):
                self._mandar(CONSULTA, (f["ip"], PORTA))

    def _ouvir(self):
        while not self.sair.is_set():
            try:
                dados, addr = self.sock.recvfrom(4096)
            except OSError:
                if self.sair.wait(0.2):
                    return
                continue
            if dados[:4] == CONSULTA:
                self._anunciar(addr)
            elif dados[:4] == ANUNCIO:
                try:
                    self._anuncio(json.loads(dados[4:].decode()), addr[0])
                except (ValueError, TypeError, AttributeError):
                    pass

    def _anuncio(self, d, ip):
        aid = str(d.get("id") or "")
        if len(aid) != 64 or aid == self.id or not ipaddress.ip_address(ip).is_private:
            return
        with self.trava:
            antes = self.vizinhos.get(aid)
            if d.get("tchau"):
                # anúncio não é assinado: um "tchau" só faz conferir de novo já
                if antes and antes["ip"] == ip:
                    antes["visto"] = min(antes["visto"], time.time() - VALIDADE + 8)
                return
            nome = "".join(c for c in str(d.get("n") or "Aparelho") if c.isprintable())[:40]
            novo = {"nome": nome, "so": str(d.get("s") or "")[:10],
                    "ip": ip, "porta": int(d.get("p") or PORTA), "visto": time.time()}
            self.vizinhos[aid] = novo
        if not antes or (antes["nome"], antes["ip"]) != (novo["nome"], novo["ip"]):
            f = self.estado.d["fichas"].get(aid)
            if f and (f.get("ip"), f.get("nome")) != (ip, nome):
                f.update(ip=ip, nome=nome)
                self.estado.salvar()
            self.avisar("aparelhos")

    def _laco(self):
        n = 0
        while not self.sair.is_set():
            if n % 2 == 0 or n < 4:
                self._anunciar()
                self.procurar()
            if self.sair.wait(1 if n < 3 else 10):
                return
            n += 1
            corte = time.time() - VALIDADE
            with self.trava:
                foram = [i for i, v in self.vizinhos.items() if v["visto"] < corte]
                for i in foram:
                    del self.vizinhos[i]
                self.curtas = {k: v for k, v in self.curtas.items() if v["expira"] > time.time()}
                self.cache = {k: v for k, v in self.cache.items() if time.time() - v[0] < 10}
            if foram:
                if self.montador:
                    for i in foram:
                        self.montador.soltar(i)
                self.avisar("aparelhos")

    # ── quem entra aqui
    def conferir(self, autorizacao):
        if not autorizacao.startswith("Bearer ") or not self.estado.d["visivel"]:
            return None
        h = _hash(autorizacao[7:])
        with self.trava:
            c = self.curtas.get(h)
            if c and c["expira"] > time.time():
                return c
            for aid, v in self.estado.d["liberados"].items():
                if hmac.compare_digest(v["ficha"], h):
                    return v
        return None

    def receber_pedido(self, d, ip):
        if not self.estado.d["visivel"]:
            raise Erro(403, "este aparelho não está aceitando pedidos")
        if self.castigo.get(ip, 0) > time.time():
            raise Erro(429, "o pedido foi recusado há pouco; tente de novo em alguns segundos")
        if not self.pedido.acquire(blocking=False):
            raise Erro(429, "há outro pedido esperando resposta")
        try:
            limpo = lambda k, n: "".join(c for c in str(d.get(k) or "") if c.isprintable())[:n]  # noqa: E731
            info = {"id": limpo("id", 64), "nome": limpo("nome", 40) or "Alguém", "so": limpo("so", 10),
                    "ap": limpo("ap", 40), "foto": str(d.get("foto") or "")[:120_000], "ip": ip,
                    "pastas": list(self.estado.pastas())}
            r = self.perguntar(info) or {}
        finally:
            self.pedido.release()
        if not r.get("aceito"):
            self.castigo[ip] = time.time() + 20
            return {"ok": False, "motivo": "recusado" if r.get("respondeu", True) else "ninguém respondeu"}
        ficha = secrets.token_urlsafe(32)
        dado = {"ficha": _hash(ficha), "nome": info["nome"], "so": info["so"], "ap": info["ap"],
                "gravar": bool(r.get("gravar")), "desde": int(time.time())}
        if r.get("sempre"):
            with self.trava:
                chave = info["id"] or secrets.token_hex(16)
                antigo = self.estado.d["liberados"].get(chave)
                # o id de quem pede não é provado: não deixa um pedido novo derrubar um aparelho já liberado
                if antigo:
                    chave = f"{chave[:32]}-{secrets.token_hex(8)}"
                self.estado.d["liberados"][chave] = dado
                self.estado.salvar()
            self.avisar("aparelhos")
        else:
            self.curtas[dado["ficha"]] = {**dado, "expira": time.time() + FICHA_CURTA}
        return {"ok": True, "ficha": ficha, "gravar": dado["gravar"], "sempre": bool(r.get("sempre"))}

    def destino(self, c):
        """Onde guardar o que chega: a pasta pedida; "~" (ou nada) é Downloads/Simba Remoto."""
        c = c.strip("/") or "~"
        pastas = self.estado.pastas()
        if c.split("/")[0] == "~":
            p = pasta_downloads() / "Simba Remoto"
            p.mkdir(parents=True, exist_ok=True)
            pastas = {"~": str(p)}
        real = resolver(pastas, c)
        if not os.path.isdir(real):
            raise Erro(404, "a pasta não existe mais")
        return real

    def chegou(self, quem, arquivo, ultimo):
        log.info("recebido de %s: %d bytes", quem["nome"], arquivo.stat().st_size if arquivo.exists() else 0)
        if ultimo:
            self.avisar("chegou", nome=quem["nome"], arquivo=str(arquivo))

    # ── entrar nos outros
    def _onde(self, aid):
        v = self.vizinhos.get(aid)
        if v:
            return v["ip"], v["porta"], v["nome"]
        raise Erro(503, "o aparelho não está na rede")

    def _ficha(self, aid):
        f = self.estado.d["fichas"].get(aid)
        return (f or self.fichas_curtas.get(aid) or {}).get("ficha")

    def ligar(self, aid, prazo=8):
        ip, porta, _ = self._onde(aid)
        con = http.client.HTTPSConnection(ip, porta, timeout=prazo, context=self.ctx_cliente)
        try:
            con.connect()
            visto = hashlib.sha256(con.sock.getpeercert(True)).hexdigest()
        except (OSError, ssl.SSLError):
            con.close()
            raise Erro(503, "o aparelho não respondeu")
        if visto != aid:                       # outro aparelho nesse endereço: não manda nada
            con.close()
            raise Erro(502, "o aparelho não é quem diz ser")
        return con

    def chamar(self, aid, metodo, caminho, corpo=None, cab=None, prazo=None):
        ficha = self._ficha(aid)
        if not ficha:
            raise Erro(401, "precisa de permissão")
        con = self.ligar(aid)
        try:
            con.sock.settimeout(prazo or 60)
            con.request(metodo, caminho, corpo, {"Authorization": f"Bearer {ficha}", **(cab or {})})
            r = con.getresponse()
        except (OSError, http.client.HTTPException):
            con.close()
            raise Erro(503, "a conexão com o aparelho caiu")
        if r.status >= 400:
            try:
                motivo = json.loads(r.read(4096)).get("motivo", "")
            except (ValueError, OSError, AttributeError):
                motivo = ""
            con.close()
            if r.status == 401:                # tiraram a permissão do outro lado
                self.esquecer(aid)
            raise Erro(r.status, motivo or "não deu certo")
        return con, r

    def _pedir_json(self, aid, metodo, caminho, corpo=None):
        con, r = self.chamar(aid, metodo, caminho, corpo)
        try:
            return json.loads(r.read())
        except (OSError, ValueError, http.client.HTTPException):
            raise Erro(503, "a conexão com o aparelho caiu")
        finally:
            con.close()

    def listar_em(self, aid, caminho, novo=False):
        k = (aid, caminho)
        c = self.cache.get(k)
        if c and time.time() - c[0] < (1 if novo else 5):
            return c[1]
        # nomes que não cabem num caminho daqui ficam de fora (nunca confiar no outro lado)
        itens = [i for i in self._pedir_json(aid, "GET", "/lista?c=" + quote(caminho, safe=""))["itens"]
                 if isinstance(i.get("n"), str) and i["n"] not in ("", ".", "..") and not set(i["n"]) & set("/\0")]
        self.cache[k] = (time.time(), itens)
        return itens

    def listar_agora(self, aid, caminho):
        """Para o explorador: a lista de uma vez, sem passar pela montagem (que perguntaria arquivo por arquivo)."""
        antes = (self.cache.get((aid, caminho)) or (0, None))[1]
        itens = self.listar_em(aid, caminho, novo=True)
        if antes is not None and antes != itens and self.montador:
            self.montador.renovar(aid)         # senão um arquivo novo aparece aqui e não abre lá
        return {"itens": itens}

    def miniatura(self, aid, caminho, lado):
        """JPEG pequeno feito pelo outro aparelho. As conexões ficam abertas um pouco: vêm muitas em seguida."""
        ficha = self._ficha(aid)
        if not ficha:
            raise Erro(401, "precisa de permissão")
        while True:
            with self.trava:
                vivas = self.abertas.setdefault(aid, [])
                con, quando = vivas.pop() if vivas else (None, 0)
            if con and time.monotonic() - quando > 12:       # o outro lado fecha aos 20 s
                con.close()
                continue
            usada = con is not None
            con = con or self.ligar(aid)
            try:
                con.sock.settimeout(30)
                con.request("GET", f"/mini?c={quote(caminho, safe='')}&l={lado}", None,
                            {"Authorization": f"Bearer {ficha}", "Connection": "keep-alive"})
                r = con.getresponse()
                b = r.read(4 << 20)
            except (OSError, http.client.HTTPException):
                con.close()
                if usada:
                    continue                   # caiu enquanto esperava: tenta numa nova
                raise Erro(503, "a conexão com o aparelho caiu")
            if r.status == 200 and not r.will_close and r.isclosed():
                with self.trava:
                    vivas.append((con, time.monotonic()))
            else:
                con.close()
            if r.status != 200:
                raise Erro(r.status, "sem prévia")
            return b

    def esquecer(self, aid):
        with self.trava:
            self.fichas_curtas.pop(aid, None)
            if self.estado.d["fichas"].pop(aid, None):
                self.estado.salvar()
        if self.montador:
            self.montador.soltar(aid)
        self.avisar("aparelhos")

    def pedir(self, aid):
        """Pede acesso e espera a pessoa do outro lado (até PRAZO_PEDIDO)."""
        ip, _, nome = self._onde(aid)
        con = self.ligar(aid)
        try:
            con.sock.settimeout(PRAZO_PEDIDO + 15)
            corpo = json.dumps({"id": self.id, **meu_perfil()}).encode()
            con.request("POST", "/pedir", corpo)
            r = json.loads(con.getresponse().read())
        except (OSError, ValueError, http.client.HTTPException):
            raise Erro(503, "a conexão com o aparelho caiu")
        finally:
            con.close()
        if not r.get("ok"):
            raise Erro(403, r.get("motivo") or "recusado")
        dado = {"ficha": r["ficha"], "nome": nome, "so": self.vizinhos.get(aid, {}).get("so", ""), "ip": ip,
                "gravar": bool(r.get("gravar"))}
        with self.trava:
            if r.get("sempre"):
                self.estado.d["fichas"][aid] = dado
                self.estado.salvar()
            else:
                self.estado.d["fichas"].pop(aid, None)
                self.fichas_curtas[aid] = dado
        self.avisar("aparelhos")

    def abrir(self, aid):
        """Garante a permissão e devolve a pasta onde os arquivos do aparelho aparecem."""
        if not self._ficha(aid):
            self.pedir(aid)
        else:
            try:
                self.listar_em(aid, "/", novo=True)
            except Erro as e:
                if e.codigo != 401:
                    raise
                self.pedir(aid)
        pasta = self.montador.montar(aid) if self.montador else ""
        self.avisar("aparelhos")
        return {"pasta": pasta}

    # ── enviar
    def enviar(self, aid, arquivos, destino=""):
        arquivos = [str(a) for a in arquivos if os.path.exists(a)]
        if not arquivos:
            raise Erro(400, "nenhum arquivo")
        nome = (self.vizinhos.get(aid) or self.estado.d["fichas"].get(aid) or {}).get("nome", "aparelho")
        tid = secrets.token_hex(6)
        t = {"tid": tid, "id": aid, "nome": nome, "estado": "preparando", "feito": 0, "tam": 0, "n": len(arquivos),
             "motivo": "", "quando": time.time()}
        self.transf[tid] = t
        for k in sorted(self.transf, key=lambda k: self.transf[k]["quando"])[:-20]:
            if self.transf[k]["estado"] in ("pronto", "erro", "cancelado"):
                del self.transf[k]
        threading.Thread(target=self._enviar, args=(t, aid, arquivos, destino), daemon=True).start()
        return {"tid": tid}

    def cancelar(self, tid):
        t = self.transf.get(tid)
        if t and t["estado"] in ("preparando", "esperando", "enviando"):
            t["estado"] = "cancelado"
            self.avisar("transferencia", **t)

    def _enviar(self, t, aid, arquivos, destino):
        def mudar(estado, motivo=""):
            if t["estado"] != "cancelado":
                t.update(estado=estado, motivo=motivo)
                self.avisar("transferencia", **t)
        try:
            fila, pastas = [], []                      # (caminho, tamanho, pasta relativa); pastas a criar
            for a in arquivos:
                if os.path.isdir(a):
                    base = os.path.dirname(os.path.abspath(a))
                    for raiz, ds, fs in os.walk(a):
                        rel = os.path.relpath(raiz, base).replace(os.sep, "/")
                        pastas.append(rel)
                        for f in fs:
                            p = os.path.join(raiz, f)
                            if os.path.isfile(p):
                                fila.append((p, os.path.getsize(p), rel))
                elif os.path.isfile(a):
                    fila.append((a, os.path.getsize(a), ""))
            t.update(tam=sum(x[1] for x in fila), n=len(fila))
            if not self._ficha(aid):
                mudar("esperando")
                self.pedir(aid)
            mudar("enviando")
            onde = {"": destino.strip("/") or "~"}            # pasta relativa daqui → caminho lá
            for rel in pastas:
                pai, _, nome = rel.rpartition("/")
                r = self._pedir_json(aid, "POST", "/pasta", json.dumps({"c": "/" + onde[pai], "n": nome}).encode())
                onde[rel] = f"{onde[pai]}/{r['n']}"
            for i, (p, tam, rel) in enumerate(fila):
                self._mandar_arquivo(t, aid, p, tam, onde[rel], len(fila) - i - 1)
                if t["estado"] == "cancelado":
                    return
            self.cache = {k: v for k, v in self.cache.items() if k[0] != aid}
            mudar("pronto")
        except Erro as e:
            mudar("erro", e.motivo)
        except OSError as e:
            mudar("erro", f"não consegui ler: {e.strerror or e}")
        except Exception:
            log.exception("envio")
            mudar("erro", "não deu certo")

    def _mandar_arquivo(self, t, aid, caminho, tam, destino, resta):
        ultimo = [0.0]

        def pedacos():
            falta = tam
            with open(caminho, "rb") as f:
                while falta:
                    if t["estado"] == "cancelado":
                        raise ConnectionAbortedError
                    b = f.read(min(BLOCO, falta))
                    if not b:
                        raise ConnectionAbortedError("o arquivo mudou durante o envio")
                    yield b
                    falta -= len(b)
                    t["feito"] += len(b)
                    if time.monotonic() - ultimo[0] > 0.3:
                        ultimo[0] = time.monotonic()
                        self.avisar("transferencia", **t)
        q = f"/arq?c={quote('/' + destino, safe='')}&n={quote(os.path.basename(caminho), safe='')}&resta={resta}"
        try:
            con, r = self.chamar(aid, "PUT", q, pedacos(), {"Content-Length": str(tam)}, prazo=120)
        except Erro:
            if t["estado"] == "cancelado":
                return
            raise
        try:
            r.read()
        finally:
            con.close()

    # ── para o explorador
    def resumo(self):
        e, saida = self.estado.d, []
        with self.trava:
            for aid in dict.fromkeys([*self.vizinhos, *e["fichas"]]):
                v, f = self.vizinhos.get(aid), e["fichas"].get(aid) or self.fichas_curtas.get(aid)
                d = v or f
                saida.append({"id": aid, "nome": d["nome"], "so": d["so"], "perto": bool(v), "liberado": bool(f),
                              "gravar": bool(f and f.get("gravar")), "sempre": aid in e["fichas"],
                              "pasta": self.montador.pasta(aid) if self.montador else ""})
        saida.sort(key=lambda a: (not a["perto"], not a["liberado"], a["nome"].lower()))
        return {"nome": carregar_config()["nome"], "visivel": e["visivel"], "pastas": self.estado.pastas(),
                "pastas_padrao": e["pastas"] is None, "aparelhos": saida,
                "liberados": [{"id": k, "nome": v["nome"], "so": v["so"], "gravar": v["gravar"], "desde": v["desde"]}
                              for k, v in e["liberados"].items()],
                "transferencias": sorted(self.transf.values(), key=lambda t: t["quando"])}

    def ajustar(self, d):
        with self.trava:
            e = self.estado.d
            if "visivel" in d:
                e["visivel"] = bool(d["visivel"])
            if "pastas" in d:
                e["pastas"] = None if d["pastas"] is None else {
                    str(n).replace("/", "-").lstrip(".") or "Pasta": str(c) for n, c in d["pastas"].items() if os.path.isdir(c)}
            if d.get("tirar"):                          # quem entra aqui deixa de entrar
                e["liberados"].pop(d["tirar"], None)
            if d.get("tirar_todos"):
                e["liberados"], self.curtas = {}, {}
            self.estado.salvar()
        if d.get("esquecer"):
            self.esquecer(d["esquecer"])
        if d.get("visivel"):
            self._anunciar()
        self.avisar("aparelhos")
        return self.resumo()


# ───────────────────────────────────────────────── falar com o serviço (explorador, janela do app)
def _ficha_local():
    base = os.environ.get("XDG_RUNTIME_DIR") if sys.platform != "win32" else None
    return Path(base or PASTA) / "simba-remoto" / "arquivos.json" if base else PASTA / "local.json"


def publicar_aparelhos(rede):
    """Lista pronta para o explorador ler na hora e vigiar (sem perguntar nada ao serviço)."""
    _privado(_ficha_local().with_name("aparelhos.json"), json.dumps(rede.resumo()["aparelhos"], ensure_ascii=False))


def publicar_local(rede):
    _privado(_ficha_local(), json.dumps({"porta": rede.porta_local, "senha": rede.senha, "pid": os.getpid(), "lista": 1}))


def local(acao, dados=None, prazo=100):
    """Chama o serviço deste computador. Levanta Erro (503 se ele não está rodando)."""
    try:
        f = json.loads(_ficha_local().read_text())
        con = http.client.HTTPConnection("127.0.0.1", f["porta"], timeout=prazo)
        cab = {"Authorization": "Basic " + base64.b64encode(f"simba:{f['senha']}".encode()).decode()}
        con.request("GET" if dados is None else "POST", f"/api/{acao}",
                    None if dados is None else json.dumps(dados), cab)
        r = con.getresponse()
        d = json.loads(r.read())
    except (OSError, ValueError, KeyError, http.client.HTTPException):
        raise Erro(503, "o Simba Remoto não está aberto")
    if r.status >= 400:
        raise Erro(r.status, d.get("motivo", ""))
    return d


# ───────────────────────────────────────────────── montagem no Linux
class MontagemRclone:
    """Cada aparelho aberto vira uma pasta de verdade, só de leitura (enviar é pelo serviço, que mostra o
    andamento e o erro; numa montagem comum a cópia "termina" antes de chegar)."""

    def __init__(self):
        self.raiz = Path(os.environ.get("XDG_RUNTIME_DIR") or f"/run/user/{os.getuid()}") / "simba-remoto/rede"
        self.rede = None
        self.ativas = {}             # id -> (processo, pasta)
        self.trava = threading.RLock()
        self._limpar()

    def _limpar(self):
        """Montagens que sobraram de um serviço que morreu."""
        if self.raiz.is_dir():
            for p in self.raiz.iterdir():
                subprocess.run(["fusermount3", "-uzq", str(p)], check=False)
                try:
                    p.rmdir()
                except OSError:
                    pass

    def pasta(self, aid):
        m = self.ativas.get(aid)
        return str(m[1]) if m and m[0].poll() is None else ""

    def montar(self, aid):
        with self.trava:
            if self.pasta(aid):
                return self.pasta(aid)
            self.soltar(aid)
            nome = nome_seguro(self.rede._onde(aid)[2]).lstrip(".") or "Aparelho"
            usadas = {m[1].name for m in self.ativas.values()}
            n, unico = 2, nome
            while unico in usadas:
                unico, n = f"{nome} ({n})", n + 1
            p = self.raiz / unico
            p.mkdir(parents=True, exist_ok=True, mode=0o700)
            oculta = subprocess.run(["rclone", "obscure", "-"], input=self.rede.senha, capture_output=True,
                                    text=True, check=True).stdout.strip()
            amb = {**os.environ, "RCLONE_WEBDAV_URL": f"http://127.0.0.1:{self.rede.porta_local}/dav/{aid}",
                   "RCLONE_WEBDAV_USER": "simba", "RCLONE_WEBDAV_PASS": oculta, "RCLONE_WEBDAV_VENDOR": "other",
                   "RCLONE_CONFIG": "/dev/null", "GOMEMLIMIT": "64MiB"}
            proc = subprocess.Popen(
                ["rclone", "mount", ":webdav:", str(p), "--read-only", "--vfs-cache-mode", "off", "--dir-cache-time", "3s",
                 "--attr-timeout", "1s", "--poll-interval", "0", "--retries", "1", "--low-level-retries", "2",
                 "--timeout", "30s", "--contimeout", "5s", "--buffer-size", "4M", "--no-checksum", "--umask", "077",
                 "--log-level", "ERROR"], env=amb, stdin=subprocess.DEVNULL)
            for _ in range(100):
                if os.path.ismount(p):
                    self.ativas[aid] = (proc, p)
                    return str(p)
                if proc.poll() is not None:
                    break
                time.sleep(0.05)
            proc.kill()
            proc.wait()
            raise Erro(500, "não consegui abrir a pasta do aparelho")

    def renovar(self, aid):
        """A pasta mudou no aparelho: a montagem esquece as listas que guardou."""
        m = self.ativas.get(aid)
        if m and m[0].poll() is None:
            m[0].send_signal(signal.SIGHUP)

    def soltar(self, aid):
        with self.trava:
            m = self.ativas.pop(aid, None)
        if m:
            subprocess.run(["fusermount3", "-uzq", str(m[1])], check=False)
            m[0].terminate()
            try:
                m[0].wait(3)
            except subprocess.TimeoutExpired:
                m[0].kill()
                m[0].wait()
            try:
                m[1].rmdir()
            except OSError:
                pass

    def soltar_tudo(self):
        for aid in list(self.ativas):
            self.soltar(aid)
