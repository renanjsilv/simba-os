"""Conversa com o login oficial de cada agente sem mostrar terminal nenhum.

O programa do agente roda num terminal invisível. Daqui saem só os acontecimentos que a tela de
entrar precisa: o endereço para abrir, o código para conferir, "cole o código", o erro e o fim.
O endereço que o programa abriria no navegador é capturado: quem abre é o app, no clique da pessoa.
Senhas ficam no navegador; chaves de API vão pelo teclado do terminal, nunca na linha de comando.
"""
import fcntl
import html
import os
import pty
import re
import select
import shutil
import signal
import struct
import subprocess
import tempfile
import termios
import threading
import time
import urllib.parse

URL = re.compile(r"https://[^\s\"'<>│]+(?=\s)")     # só inteiro: com o espaço ou a quebra que vem depois
CODIGO = re.compile(r"\bcode\b[^\n]*\n?\s*(?:│\s*)?\b([A-Z0-9]{4,6}-[A-Z0-9]{4,6})\b", re.I)
PEDE_CODIGO = re.compile(r"paste (?:the authorization )?code", re.I)
PEDE_ENTER = re.compile(r"Press Enter to open", re.I)      # GitHub: só espera a pessoa depois do Enter
PEDE_CHAVE = re.compile(r"\bAPI key\b", re.I)
CODIGO_RUIM = re.compile(r"doesn't look like the full code|invalid code", re.I)
ENTRAR_COM = re.compile(r"Select login method", re.I)
DEU_ERRO = re.compile(r"Got an error:\s*([^\n]+)", re.I)
ENCAMINHA = re.compile(r"""http-equiv=["']?refresh["']?[^>]*?url=(https://[^"'>\s]+)""", re.I)
OSC = re.compile(r"\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)")
COR = re.compile(r"\x1b\[[0-9;]*m")
CSI = re.compile(r"\x1b\[[0-9;?<>=]*[ -/]*[@-~]|\x1b[()][A-Z0-9]|\x1b[=>78]")

# Formas de entrar: (id, comando, tipo). tipo "navegador" espera a pessoa no site; "chave" digita a chave.
FORMAS = {
    "claude": {"conta": ["claude", "auth", "login"], "console": ["claude", "auth", "login", "--console"]},
    "codex": {"conta": ["codex", "login"], "aparelho": ["codex", "login", "--device-auth"],
              "chave": ["codex", "login", "--with-api-key"]},
    "agy": {"conta": ["agy"]},
    "grok": {"conta": ["grok", "login"]},
    "opencode": {"conta": ["opencode", "auth", "login", "opencode", "--method", "device"],
                 "openai": ["opencode", "auth", "login", "openai", "--method", "chatgpt-browser"],
                 "xai": ["opencode", "auth", "login", "xai", "--method", "device"]},
}
# provedores com chave de API no OpenCode: id → (nome, precisa dizer o método)
CHAVES = {"openrouter": ("OpenRouter", False), "anthropic": ("Anthropic", False), "openai": ("OpenAI", True),
          "google": ("Google Gemini", True), "groq": ("Groq", False), "deepseek": ("DeepSeek", False),
          "mistral": ("Mistral", False), "xai": ("xAI", True)}


def comando(base, forma="conta"):
    if base == "opencode" and forma.startswith("chave:"):
        prov = forma[6:]
        if not re.fullmatch(r"[a-z0-9][a-z0-9._-]*", prov):
            raise ValueError(prov)
        return ["opencode", "auth", "login", prov] + (["--method", "key"] if CHAVES.get(prov, ("", False))[1] else [])
    return list(FORMAS[base][forma])


def limpar(txt):
    """Texto legível do que o programa escreveu no terminal."""
    txt = COR.sub("", OSC.sub("", txt))
    return CSI.sub(" ", txt).replace("\r\n", "\n").replace("\r", "\n")


def motivo(txt):
    """A última linha que explica o erro, sem os enfeites do terminal."""
    linhas = [re.sub(r"^[\s│┌└◇◆■●○◒◐◓◑▪_]+", "", x).strip() for x in limpar(txt).split("\n")]
    marcadas = [re.sub(r"^\s*■\s*", "", x).strip() for x in limpar(txt).split("\n") if x.strip().startswith("■")]
    uteis = [x for x in linhas if len(x) > 3 and x not in ("Failed", "Done") and "https://" not in x
             and not PEDE_CODIGO.search(x)]
    return (marcadas or uteis or [""])[-1][:220]


class Sessao:
    """Um login em andamento. `avisar(tipo, valor)` é chamado de outra linha de execução:
    url, url_codigo, codigo, pede_codigo, codigo_ruim, conectado, fim (código de saída, motivo)."""

    def __init__(self, cmd, env, avisar, chave=None, conferir=None):
        self.cmd, self.avisar, self.chave, self.conferir = cmd, avisar, chave, conferir
        self.env = dict(env)
        self.parado = False
        self.texto = ""
        self._ditos = set()
        self._paginas = {}
        self._proc = self._fd = self._dir = None
        self._trava = threading.Lock()

    def iniciar(self):
        self._dir = tempfile.mkdtemp(prefix="simba-entrar-", dir=os.environ.get("XDG_RUNTIME_DIR") or None)
        self._urls = os.path.join(self._dir, "urls")
        abre = os.path.join(self._dir, "xdg-open")
        with open(abre, "w") as f:
            f.write(f"#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{self._urls}'\n")
        os.chmod(abre, 0o700)
        self.env.update(BROWSER=abre, PATH=f"{self._dir}:{self.env.get('PATH', '/usr/bin')}", TERM="xterm-256color")
        threading.Thread(target=self._rodar, daemon=True).start()
        return self

    def _dizer(self, tipo, valor=None, uma_vez=True):
        if self.parado or (uma_vez and (tipo, valor) in self._ditos):
            return
        self._ditos.add((tipo, valor))
        self.avisar(tipo, valor)

    def _rodar(self):
        try:
            self._abrir()
        except OSError as e:
            self._dizer("fim", (127, str(e)))
            self._limpar()
            return
        try:
            rc = self._acompanhar()
        finally:
            self._encerrar()
            self._limpar()
        self._dizer("fim", (rc, self._sem_chave(motivo(self.texto))))

    def _abrir(self):
        mestre, escravo = pty.openpty()
        # largo, para nenhum endereço quebrar em duas linhas
        fcntl.ioctl(escravo, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 1000, 0, 0))
        pela_entrada = "--with-api-key" in self.cmd
        achado = shutil.which(self.cmd[0], path=self.env["PATH"])
        if not achado:
            os.close(mestre)
            os.close(escravo)
            raise FileNotFoundError(self.cmd[0])
        try:
            with self._trava:
                if self.parado:
                    raise InterruptedError("parado")
                self._proc = subprocess.Popen(
                    ["/usr/bin/setsid"] + ([] if pela_entrada else ["-c"]) + [achado] + self.cmd[1:],
                    stdin=subprocess.PIPE if pela_entrada else escravo, stdout=escravo, stderr=escravo,
                    env=self.env, cwd=self.env.get("HOME") or None)
                self._fd = mestre
        except OSError:
            os.close(mestre)
            raise
        finally:
            os.close(escravo)
        if pela_entrada:
            try:
                self._proc.stdin.write((self.chave or "").encode() + b"\n")
                self._proc.stdin.close()
            except OSError:
                pass

    def _acompanhar(self):
        bruto, comeco, conferido = b"", time.monotonic(), 0.0
        while not self.parado:
            fim = self._proc.poll() is not None
            pronto, _, _ = select.select([self._fd], [], [], 0 if fim else 0.2)
            if pronto:
                try:
                    pedaco = os.read(self._fd, 65536)
                except OSError:
                    pedaco = b""
                if not pedaco and fim:
                    break
                if not pedaco:
                    time.sleep(0.1)
                bruto = (bruto + pedaco)[-200000:]
                # programas de tela cheia perguntam ao terminal onde está o cursor e o que ele é
                if b"\x1b[6n" in pedaco:
                    self._escrever("\x1b[1;1R")
                if b"\x1b[c" in pedaco:
                    self._escrever("\x1b[?62c")
                self.texto = limpar(bruto.decode("utf-8", "replace"))
            elif fim:
                break
            self._entender(time.monotonic() - comeco)
            if self.conferir and time.monotonic() - conferido > 4 and ("url" in self._tipos() or time.monotonic() - comeco > 8):
                if self.conferir():      # o Antigravity não termina sozinho: pergunta se a conta já entrou
                    self._dizer("conectado")
                    return 0
                conferido = time.monotonic()
        return self._proc.wait() if self._proc.poll() is not None else -1

    def _da_pagina(self, u):
        """O Higgsfield abre uma página local que só encaminha para o site: vale o endereço de dentro."""
        if not u.startswith("file:///"):
            return u
        arq = urllib.parse.unquote(u[7:])
        if u not in self._paginas:
            try:
                with open(arq) as f:
                    m = ENCAMINHA.search(f.read(20000))
            except (OSError, ValueError):
                return ""
            self._paginas[u] = html.unescape(m.group(1)) if m else ""
        return self._paginas[u]

    def _tipos(self):
        return {t for t, _v in self._ditos}

    def _entender(self, passou):
        t = self.texto
        abertas = []
        try:
            with open(self._urls) as f:
                abertas = [u for u in map(self._da_pagina, f.read().split("\n")) if u.startswith("https://")]
        except OSError:
            pass
        escritas = [u.rstrip(".,)") for u in URL.findall(t)]
        if abertas:
            self._dizer("url", abertas[-1])
            if escritas and escritas[-1] != abertas[-1]:
                self._dizer("url_codigo", escritas[-1])
        elif escritas and "url" not in self._tipos() and passou > 2.5:
            self._dizer("url", escritas[-1])      # o programa não abre o navegador sozinho
        if m := CODIGO.search(URL.sub(" ", t)):
            self._dizer("codigo", m.group(1).upper())
        if PEDE_CODIGO.search(t):
            self._dizer("pede_codigo")
        if "enter" not in self._tipos() and PEDE_ENTER.search(t):
            self._ditos.add(("enter", None))
            self._escrever("\r")
        ruins = len(CODIGO_RUIM.findall(t))
        if ruins:
            self._dizer("codigo_ruim", ruins)
        if m := DEU_ERRO.search(t):
            self._dizer("fim", (1, m.group(1).strip()[:220]))
            self.parado = True
        if ENTRAR_COM.search(t) and "agy" == os.path.basename(self.cmd[0]) and "metodo" not in self._tipos():
            self._ditos.add(("metodo", None))
            self._escrever("\r")                  # 1. Continue with Google
        if self.chave and "--with-api-key" not in self.cmd and "chave" not in self._tipos() and PEDE_CHAVE.search(t):
            self._ditos.add(("chave", None))
            time.sleep(0.3)
            self._escrever(self.chave + "\r")

    def _sem_chave(self, txt):
        return txt.replace(self.chave, "•••") if self.chave else txt

    def _escrever(self, txt):
        with self._trava:
            if self._fd is None:
                return
            try:
                os.write(self._fd, txt.encode())
            except OSError:
                pass

    def enviar(self, codigo):
        """O código que o site mostrou, colado pela pessoa."""
        self._escrever(re.sub(r"[\s\x00-\x1f]", "", codigo) + "\r")

    def parar(self):
        """Desistiu: encerra o programa e tudo que ele abriu."""
        self.parado = True
        threading.Thread(target=self._encerrar, daemon=True).start()

    def _encerrar(self):
        with self._trava:
            p = self._proc
        if p is None:
            return
        for sinal, espera in ((signal.SIGTERM, 2), (signal.SIGKILL, 2)):
            if p.poll() is not None:
                break
            try:
                os.killpg(p.pid, sinal)      # o setsid fez dele o líder do próprio grupo
            except OSError:
                pass
            try:
                p.wait(espera)
            except subprocess.TimeoutExpired:
                pass

    def _limpar(self):
        with self._trava:
            fd, self._fd = self._fd, None
        if fd is not None:
            os.close(fd)
        shutil.rmtree(self._dir, ignore_errors=True)
        for u in self._paginas:      # quem desiste no meio deixaria a página de login para trás
            pasta = os.path.dirname(urllib.parse.unquote(u[7:]))
            if os.path.basename(pasta).startswith("higgsfield-auth-"):
                shutil.rmtree(pasta, ignore_errors=True)
