#!/usr/bin/env python3
"""Any agent of the "Agentes de IA" app answering by voice: Codex (ChatGPT), Antigravity (Gemini),
Grok, the local AI (Ollama) and the one in the cloud (Kaggle). Claude Code and OpenCode have
their own faster way in (bin/draco, opencode_brain.py).

Runs the agent exactly as the app does (motor.montar_comando) and prints the lines bin/draco reads:
"assistant" for what it is doing, "fala" for each sentence as it is written, "result" at the end
("limite": true when its usage limit is over: Draco offers to change).

  agente_brain.py [--continue] [--] <request>
  agente_brain.py [--continue] --input-format stream-json   waits for the request on stdin

$DRACO_AGENTE = which one; $DRACO_PROMPT_FILE = Draco's instructions, which go in front of the first
message. The conversation is the agent's own session when it can be resumed by id; for the others,
the last turns are kept in $RUN (memory only) and sent along. Never "continue the last one": it
could be the person's own work.
"""
import json
import os
import re
import signal
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import agentes as A  # noqa: E402
import config  # noqa: E402
from opencode_brain import Frases, acao, emit, tool_line  # noqa: E402
from simba_i18n import t as _t  # noqa: E402

sys.path.append(A.LIB)
from parser import AgentStreamParser  # noqa: E402

RUN = os.path.join(os.environ.get("XDG_RUNTIME_DIR", "/tmp"), "draco")
WORKDIR = os.path.join(config.DATA, "workdir")
CALADO = {"local": 240, "livre": 240, "nuvem": 240}   # s without any sign: give up (loading a model is slow)
TURNOS, TAMANHO = 6, 4000
# what the tools print (in English, as if it were the answer) when the account is signed out
SEM_CONTA = re.compile(r"authentication (?:required|failed)|not (?:logged|signed) in|(?:please|must|need to) (?:log|sign) ?in|"
                       r"login required|unauthori[sz]ed|invalid api key|(?:session|token) (?:has )?expired", re.I)


def memoria(a):
    try:
        with open(os.path.join(RUN, f"agente-{a}.json")) as f:
            return json.load(f)
    except (OSError, ValueError):
        return {}


def lembrar(a, d):
    with open(os.path.join(RUN, f"agente-{a}.json"), "w") as f:
        os.fchmod(f.fileno(), 0o600)
        json.dump(d, f, ensure_ascii=False)


def montar(r, pedido, antes):
    """(command, sent the instructions?)"""
    cfg, app = config.load(), A.config_app()
    so_voz = cfg.get("PERMISSAO") == "voz"
    app = {**app, "modelos": {**(app.get("modelos") or {})}}
    m = A.modelo(os.environ["DRACO_AGENTE"], cfg, app)
    if m:
        app["modelos"][r] = m
    sessao = antes.get("sessao") if A.M.AGENTES[r].get("retomar") else None
    texto = pedido
    if not sessao:
        try:
            with open(os.environ.get("DRACO_PROMPT_FILE", "")) as f:
                regras = f.read().strip()
        except OSError:
            regras = ""
        try:     # Draco's commands: Claude Code and OpenCode read this file by themselves
            with open(os.path.join(WORKDIR, "CLAUDE.md")) as f:
                regras += "\n\n# CLAUDE.md\n" + f.read().strip()
        except OSError:
            pass
        conversa = "\n".join(f"{q}: {x}" for q, x in antes.get("turnos", []))
        texto = "\n\n".join(x for x in (
            regras, conversa and "## Conversa até aqui\n" + conversa, "## Pedido de agora (responda só a ele, em voz alta)\n" + pedido) if x)
    cmd = A.M.montar_comando(r, texto, app, sessao=sessao, seguro=so_voz)
    cmd[0] = A.M._achar(r) or cmd[0]
    if A.M.base(r) == "codex":   # a spoken answer needs speed, not long thinking
        cmd[2:2] = ["-c", 'model_reasoning_effort="low"']
    return cmd


def nome_pessoa():
    import pwd
    try:
        g = pwd.getpwuid(os.getuid()).pw_gecos.split(",")[0].split()
    except KeyError:
        g = []
    return g[0] if g else os.environ.get("USER", "")


def local(a, r, pedido, cont):
    """The AI of this computer: lib/local_brain.py. `pedido` is a function (waits for the speech)."""
    import threading
    from local_brain import Local
    cfg = config.load()
    ia = Local(A.M.ia_local, A.modelo(a, cfg), cfg.get("PERMISSAO") == "voz", nome_pessoa())
    turnos = (memoria(r) if cont else {}).get("turnos", [])
    quente = None
    if pedido.espera:
        def esquentar():
            try:
                ia.aquecer(turnos)
            except (OSError, ValueError, RuntimeError) as e:
                print(f"IA local: {e}", file=sys.stderr)
        quente = threading.Thread(target=esquentar, daemon=True)
        quente.start()
    texto = pedido()
    if not texto:
        return None
    if quente:
        quente.join(1.5)
        if quente.is_alive():     # first question in a while: say why it takes longer
            tool_line("Bash", _t("Acordando a IA local"))
        quente.join()
    frases = Frases(lambda f: emit({"type": "fala", "text": f}))
    try:
        ia.responder(texto, turnos, frases.mais, lambda c: tool_line("Bash", acao("bash", {"command": c})), frases.fim)
    except (OSError, ValueError, RuntimeError) as e:
        print(f"IA local: {e}", file=sys.stderr)
    frases.fim()
    dito = " ".join(frases.ditas)
    if not dito:
        return emit({"type": "result", "is_error": True, "result": _t("O %1 não respondeu. Tente de novo ou escolha outra IA.", A.nome(a))})
    lembrar(r, {"turnos": (turnos + [["Pessoa", texto[:TAMANHO]], ["Draco", dito[:TAMANHO]]])[-2 * 3:]})
    return emit({"type": "result", "is_error": False, "result": dito, "falado": True})


class Pedido:
    def __init__(self, args):
        self.espera = "--input-format" in args and "--" not in args
        self.args = args

    def __call__(self):
        if not self.espera:
            return " ".join(x for x in self.args if x not in ("--continue", "--"))
        try:
            return json.loads(sys.stdin.readline())["message"]["content"]
        except (ValueError, KeyError, TypeError):
            return None


def main():
    args = sys.argv[1:]
    cont = "--continue" in args
    pedir = Pedido(args)
    a = os.environ["DRACO_AGENTE"]
    os.makedirs(RUN, exist_ok=True)
    os.makedirs(WORKDIR, exist_ok=True)
    if not A.existe(a):
        return emit({"type": "result", "is_error": True, "result": _t("Essa IA não existe mais. Escolha outra nos ajustes do Draco.")})
    r = A.real(a)
    estado, msg = A.situacao(a)
    if estado == "pronto" and r in A.M.LOCAIS:
        return local(a, r, pedir, cont)
    if config.load().get("PERMISSAO") == "voz" and not A.M.suporta_seguro(r):
        estado, msg = "bloqueado", _t("O %1 não funciona no modo só assistente de voz.", A.nome(a))
    pedido = pedir()
    if not pedido:
        return None
    if estado not in ("pronto", "esgotado"):
        return emit({"type": "result", "is_error": True, "trocar": True, "result": f"{A.nome(a)}: {msg}."})
    antes = memoria(r) if cont else {}
    saiu = []

    def dizer(f):
        if saiu or (len(frases.ditas) < 2 and SEM_CONTA.search(f)):
            saiu.append(f)
        else:
            emit({"type": "fala", "text": f})
    frases = Frases(dizer)
    passos = set()

    def evento(e):
        if e.get("ev") != "passo" or not e.get("nome"):
            return
        pid = e.get("id")
        if pid in passos:
            return
        passos.add(pid)
        frases.fim()
        dados = e.get("entrada") or {}
        entrada = {k: dados[c] for k, c in (("command", "comando"), ("description", "descricao")) if dados.get(c)}
        tool_line(e.get("nome") or "", acao((e.get("nome") or "").lower(), entrada))
    p = AgentStreamParser(lambda _s: None, frases.mais, lambda _d: None, agente=A.M.base(r), on_evento=evento)
    env = {**os.environ, **A.M.contas.ambiente(r)}
    for k in ("SIMBA_NAVEGADOR", "SIMBA_CHAT"):
        env.pop(k, None)
    proc = subprocess.Popen(montar(r, pedido, antes), cwd=WORKDIR, env=env, stdin=subprocess.DEVNULL,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    signal.signal(signal.SIGTERM, lambda *_: (proc.kill(), sys.exit(1)))
    import codecs
    import select
    ler, cru, visto = codecs.getincrementaldecoder("utf-8")("replace"), "", time.monotonic()
    while True:
        pronto, _, _ = select.select([proc.stdout], [], [], 1)
        if pronto:
            b = os.read(proc.stdout.fileno(), 65536)
            if not b:
                break
            x = ler.decode(b)
            cru = (cru + x)[-20000:]
            p.feed(x)
            visto = time.monotonic()
        elif time.monotonic() - visto > CALADO.get(r, 90):
            proc.kill()
            break
    proc.wait()
    p.finish()
    frases.fim()
    texto = " ".join(frases.ditas)
    # an error that came as plain text must not be read aloud, but it may be the limit
    acabou = p.limite or (not frases.ditas or proc.returncode) and A.M.detectar_limite("\n".join((p.erro or "", cru)))
    if acabou:
        ate = None
        if p.limite_ate:
            import datetime
            ate = datetime.datetime.fromtimestamp(float(p.limite_ate), datetime.timezone.utc).isoformat()
        frase = A.limite(a, p.erro or cru, ate, certeza=True)
        return emit({"type": "result", "is_error": True, "limite": True, "result": frase})
    if saiu or (not texto and SEM_CONTA.search(p.erro or cru)):
        print(f"IA {r}: {(' '.join(saiu) or p.erro or cru)[-300:]}", file=sys.stderr)
        return emit({"type": "result", "is_error": True, "trocar": True,
                     "result": _t("O %1 pede para entrar na conta de novo.", A.nome(a))})
    if not texto:
        print(f"IA {r}: saiu com {proc.returncode}: {(p.erro or cru)[-600:]}", file=sys.stderr)
        return emit({"type": "result", "is_error": True, "result": _t("O %1 não respondeu. Tente de novo ou escolha outra IA.", A.nome(a))})
    turnos = (antes.get("turnos", []) + [["Pessoa", pedido[:TAMANHO]], ["Draco", texto[:TAMANHO]]])[-2 * TURNOS:]
    lembrar(r, {"sessao": p.sessao, "turnos": turnos})
    return emit({"type": "result", "is_error": False, "result": texto, "falado": True})


if __name__ == "__main__":
    main()
