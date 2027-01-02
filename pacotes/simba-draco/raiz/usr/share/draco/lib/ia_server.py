#!/usr/bin/env python3
"""Draco's free AI kept warm: a private `opencode serve`, only while Draco is in use.

`opencode run` starts the whole program for every request (~5 s before the first word).
Here one private server (127.0.0.1, random port and password) is started when F10 goes
down (draco-ia.service) and answers over HTTP, streaming the text as it is written
(first word in ~1.5 s). It leaves by itself after DRACO_IA_OCIOSO minutes without use
(default 15; 0 = stays), giving the ~300 MB back.

  ia_server.py serve      run it (foreground; systemd: draco-ia.service)
  ia_server.py ligar      make sure it is running (returns right away)

Used by opencode_brain.py (class Ia). State in $XDG_RUNTIME_DIR/draco/ia.json (0600).
"""
import base64
import fcntl
import hashlib
import http.client
import json
import os
import secrets
import signal
import socket
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import config  # noqa: E402

RUN = os.path.join(os.environ.get("XDG_RUNTIME_DIR", "/tmp"), "draco")
ESTADO = os.path.join(RUN, "ia.json")
USO = os.path.join(RUN, "ia.uso")          # mtime = last request
PROMPT = os.path.join(RUN, "prompt-opencode.md")
WORKDIR = os.path.join(config.DATA, "workdir")
UNIDADE = "draco-ia.service"
MODELOS = os.path.join(config.CACHE, "gratis-servidor.json")   # what the server said last time


def configuracao():
    """The OpenCode config of Draco's server; changing it (permissions) restarts the server."""
    return json.dumps({"instructions": [PROMPT], "permission": config.opencode_permission(),
                       "autoupdate": False, "share": "disabled"}, sort_keys=True)


def chave():
    oc = config.opencode_bin()
    try:
        versao = os.stat(os.path.realpath(oc)).st_mtime_ns
    except OSError:
        versao = 0
    return hashlib.sha256(f"{configuracao()}|{oc}|{versao}".encode()).hexdigest()[:16]


def estado():
    try:
        with open(ESTADO) as f:
            return json.load(f)
    except (OSError, ValueError):
        return {}


def usar():
    with open(USO, "a"):
        os.utime(USO)


def ligar():
    """Start the server if it isn't there. Never blocks."""
    os.makedirs(RUN, exist_ok=True)
    usar()
    e = estado()
    if e.get("chave") == chave() and e.get("pid") and os.path.exists(f"/proc/{e['pid']}"):
        return
    acao = "restart" if e else "start"   # other permissions/version: a new one
    r = subprocess.run(["systemctl", "--user", acao, "--no-block", UNIDADE], capture_output=True)
    if r.returncode:   # no systemd (tests) or unit not known yet (package just installed)
        subprocess.Popen([sys.executable, "-I", os.path.abspath(__file__), "serve"], start_new_session=True,
                         stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def serve():
    oc = config.opencode_bin()
    if not oc:
        return 0
    os.makedirs(RUN, exist_ok=True)
    os.makedirs(WORKDIR, exist_ok=True)
    trava = open(os.path.join(RUN, "ia.lock"), "w")
    for _ in range(30):   # a restart: the previous one is leaving
        try:
            fcntl.flock(trava, fcntl.LOCK_EX | fcntl.LOCK_NB)
            break
        except OSError:
            time.sleep(0.1)
    else:
        return 0
    if not os.path.exists(PROMPT):
        open(PROMPT, "a").close()
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        porta = s.getsockname()[1]
    senha, k = secrets.token_urlsafe(24), chave()
    env = {**os.environ, "OPENCODE_CONFIG_CONTENT": configuracao(), "OPENCODE_PASSWORD": senha,
           "OPENCODE_SERVER_PASSWORD": senha, "PATH": config.CODIGO + "/bin:" + os.environ.get("PATH", "/usr/bin")}
    p = subprocess.Popen([oc, "serve", "--hostname", "127.0.0.1", "--port", str(porta)], cwd=WORKDIR, env=env,
                         stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def sair(*_):
        raise SystemExit(0)
    signal.signal(signal.SIGTERM, sair)
    ocioso = float(os.environ.get("DRACO_IA_OCIOSO", "15") or 0) * 60
    try:
        ia = Ia({"porta": porta, "senha": senha})
        fim = time.monotonic() + 30
        while p.poll() is None and time.monotonic() < fim:
            try:
                ia.pedir("GET", "/api/model", limite=10)   # answers = ready (and warms the models)
                break
            except (OSError, http.client.HTTPException, ValueError, ErroIa):   # 503 = still starting
                time.sleep(0.05)
        else:
            return 1
        tmp = ESTADO + ".novo"
        with os.fdopen(os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600), "w") as f:
            json.dump({"porta": porta, "senha": senha, "chave": k, "pid": p.pid}, f)
        os.replace(tmp, ESTADO)
        usar()
        fim = time.monotonic() + 30
        while p.poll() is None and time.monotonic() < fim:   # the list is empty for the first ~2 s
            try:
                if ia.modelos():
                    break
            except (OSError, http.client.HTTPException, ValueError, ErroIa):
                pass
            time.sleep(0.3)
        while p.poll() is None:
            time.sleep(5)
            if ocioso and time.time() - os.path.getmtime(USO) > ocioso:
                return 0
        return 1
    finally:
        if estado().get("pid") == p.pid:
            os.unlink(ESTADO)
        p.terminate()
        try:
            p.wait(5)
        except subprocess.TimeoutExpired:
            p.kill()


class ErroIa(Exception):
    pass


class Ia:
    """HTTP client of the server above."""

    def __init__(self, e):
        self.e = e
        self.cab = {"Authorization": "Basic " + base64.b64encode(f"opencode:{e['senha']}".encode()).decode(),
                    "Content-Type": "application/json"}

    @classmethod
    def esperar(cls, limite=8.0):
        """The running server (started if needed), or None after `limite` seconds."""
        ligar()
        k, fim = chave(), time.monotonic() + limite
        while time.monotonic() < fim:
            e = estado()
            if e.get("chave") == k:
                return cls(e)
            time.sleep(0.03)
        return None

    def pedir(self, metodo, caminho, corpo=None, limite=15):
        c = http.client.HTTPConnection("127.0.0.1", self.e["porta"], timeout=limite)
        try:
            c.request(metodo, caminho, None if corpo is None else json.dumps(corpo), self.cab)
            r = c.getresponse()
            dados = r.read()
        finally:
            c.close()
        if r.status >= 400:
            raise ErroIa(f"{r.status}: {dados[:300].decode(errors='replace')}")
        return json.loads(dados) if dados.strip() else None

    def modelos(self):
        """The server's models, kept on disk for the next time (it takes ~2 s to know them after it
        starts, and `opencode models` takes ~5 s); the kept ones while it doesn't know."""
        lista = [{k: m.get(k) for k in ("id", "providerID", "variants")}
                 for m in (self.pedir("GET", "/api/model") or {}).get("data") or []]
        if config.save_free_models([f"{m.get('providerID') or 'opencode'}/{m['id']}" for m in lista]):
            tmp = f"{MODELOS}.{os.getpid()}"
            with open(tmp, "w") as f:
                json.dump(lista, f)
            os.replace(tmp, MODELOS)
        return lista

    def eventos(self):
        """(connection, line reader) of the event stream; open it before asking."""
        c = http.client.HTTPConnection("127.0.0.1", self.e["porta"], timeout=10)
        c.request("GET", "/api/event", None, self.cab)
        r = c.getresponse()
        if r.status >= 400:
            raise ErroIa(f"eventos: {r.status}")
        if c.sock:
            c.sock.settimeout(None)   # quiet while a tool runs; the reader is a thread of its own
        return c, r


if __name__ == "__main__":
    if sys.argv[1:] == ["serve"]:
        sys.exit(serve())
    if sys.argv[1:] == ["ligar"]:
        ligar()
    else:
        sys.exit(__doc__)
