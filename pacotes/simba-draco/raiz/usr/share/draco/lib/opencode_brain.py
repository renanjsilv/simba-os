#!/usr/bin/env python3
"""OpenCode answering by voice: its free models (no account, no key) or, if the person chose one,
a model of a service connected in it.

Talks to Draco's own warm OpenCode server (ia_server.py) and prints lines in the shape
the draco script already reads from Claude Code (stream-json): an "assistant" line for
each tool it uses (shown on the orb), a "fala" line for each sentence as soon as it is
written (so the voice starts before the answer ends) and one final "result" line.
Without the server (did not start), falls back to `opencode run`, slower and no "fala".

  opencode_brain.py [--continue] [--] <pedido>
  opencode_brain.py [--continue] --input-format stream-json   gets ready and waits for the
                  request on stdin (one line, as Claude Code reads it); EOF without one = leave

The model comes from $DRACO_MODELO ("" = the best free one available). When a free
model is out (limit reached, retired), it is set aside for a while and the next free
one is tried, before anything was said. The instructions are the same prompt.md,
passed as OpenCode "instructions"; the conversation memory is the OpenCode session
saved in $RUN/opencode.session (--continue reuses it).
"""
import http.client
import json
import os
import queue
import re
import subprocess
import sys
import threading
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import config  # noqa: E402
import ia_server  # noqa: E402

RUN = os.path.join(os.environ.get("XDG_RUNTIME_DIR", "/tmp"), "draco")
SESSAO = os.path.join(RUN, "opencode.session")
LIMITE = ("limit", "quota", "rate", "unavailable", "no-route", "429", "exhausted", "overloaded", "demorou")
SEM_RESPOSTA = (4.5, 8)  # s without a sign from the model (1st try, the others): try the next one
SEM_AVANCO = 90     # s without any event in the middle of an answer (a slow tool): give up
LENTO = 600         # s a model that did not answer in time is left aside

# What shows on the orb while each dr-* command runs (OpenCode's shell has no "description")
ACOES = {
    "dr-app": "Abrindo o app", "dr-arquivos": "Procurando nos arquivos", "dr-fotos": "Vendo as fotos",
    "dr-key": "Usando o teclado", "dr-lembrete": "Cuidando do lembrete", "dr-maps": "Vendo no mapa",
    "dr-midia": "Controlando a mídia", "dr-sistema": "Ajustando o sistema", "dr-spotify": "Abrindo no Spotify",
    "dr-tela": "Olhando a tela", "dr-web": "Pesquisando na web", "dr-whatsapp": "Abrindo o WhatsApp",
    "dr-win": "Organizando as janelas", "dr-youtube": "Procurando no YouTube"}
FERRAMENTAS = {"shell": "Executando no computador", "bash": "Executando no computador", "read": "Lendo um arquivo",
               "edit": "Editando um arquivo", "write": "Escrevendo um arquivo", "glob": "Procurando arquivos",
               "grep": "Procurando nos arquivos", "webfetch": "Lendo uma página", "websearch": "Pesquisando na web",
               "skill": "Vendo como se faz", "task": "Trabalhando nisso"}
try:
    sys.path.append("/usr/share/simba-apps/idiomas")
    from simba_i18n import t as _t  # noqa: E402
except ImportError:
    def _t(s, *_a):
        return s


def emit(obj):
    print(json.dumps(obj, ensure_ascii=False), flush=True)


def tool_line(name, desc):
    emit({"type": "assistant", "message": {"content": [
        {"type": "tool_use", "name": name, "input": {"description": desc}}]}})


def describe(part):
    st = part.get("state") or {}
    inp = st.get("input") or {}
    return st.get("title") if st.get("title") and st.get("title") != part.get("tool") else \
        inp.get("description") or inp.get("command") or inp.get("url") or inp.get("filePath") or part.get("tool", "")


def acao(nome, entrada):
    """Short text for the orb: what this tool call is doing, in the person's words."""
    entrada = entrada if isinstance(entrada, dict) else {}
    if entrada.get("description"):
        return str(entrada["description"])
    m = re.search(r"(?:^|[\s/;&|(])(dr-[a-z]+)\b", str(entrada.get("command", "")))
    return _t((ACOES.get(m.group(1)) if m else None) or FERRAMENTAS.get(nome, "Trabalhando nisso"))


# end of a sentence: . ! ? … (quotes may close it) and then space; or a line break
FRASE = re.compile(r"[.!?…]+[\"”»')\]]*(?=\s)|\n+")
ABREVIA = re.compile(r"(?:^|\s)(?:sr|sra|dr|dra|prof|av|ex|etc|nº|no|vs|mr|mrs|ms|st|[A-Z])\.$", re.I)


def limpar(texto):
    """What must not be read aloud: markdown marks."""
    texto = re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", texto)
    texto = re.sub(r"^\s*(?:[-*•]|#+)\s+", "", texto, flags=re.M)
    return re.sub(r"\s+", " ", re.sub(r"\*\*|__|`", "", texto)).strip()


class Frases:
    """Cuts the text into sentences as it arrives; `sair` gets each one, ready to be spoken."""

    def __init__(self, sair):
        self.sair, self.resto, self.ditas = sair, "", []

    def mais(self, texto):
        self.resto += texto
        ini = 0
        while m := FRASE.search(self.resto, ini):
            pedaco = self.resto[:m.end()]
            # "Dr. Silva", "3. item", or too short to stand alone ("Pronto!" + the rest follows)
            if ABREVIA.search(pedaco.rstrip()) or re.search(r"(?:^|\s)\d+\.$", pedaco):
                ini = m.end()
                continue
            self.resto, ini = self.resto[m.end():], 0
            self._dizer(pedaco)

    def fim(self):
        pedaco, self.resto = self.resto, ""
        self._dizer(pedaco)

    def _dizer(self, pedaco):
        pedaco = limpar(pedaco)
        if re.search(r"\w", pedaco):
            self.ditas.append(pedaco)
            self.sair(pedaco)


def guardados():
    try:
        with open(ia_server.MODELOS) as f:
            return json.load(f)
    except (OSError, ValueError):
        return []


def primeira_lista(ia):
    """Very first use: nothing kept yet, so wait for the server to know its models (~2 s)."""
    fim = time.monotonic() + 5
    while not guardados() and time.monotonic() < fim:
        try:
            if ia.modelos():
                return
        except (OSError, ValueError, ia_server.ErroIa, http.client.HTTPException):
            pass
        time.sleep(0.1)


def variante(ia, model):
    """The lightest thinking the model accepts (a voice answer needs speed); "" = its default.
    None = the server knows the models and this one is not there."""
    dono, nome = model.split("/", 1)
    lista = ia.modelos() or guardados()   # just started: it doesn't know them yet
    m = next((m for m in lista if m.get("id") == nome and m.get("providerID", "opencode") == dono), None)
    if m is None:   # of other services, only what was chosen is known to be there
        return None if lista and dono == "opencode" else ""
    vs = [v.get("id") if isinstance(v, dict) else v for v in m.get("variants") or []]
    return next((v for v in ("low", "minimal", "none") if v in vs), "")


def pelo_servidor(ia, model, prompt, session, frases, espera):
    """One request through the warm server: (error, session id, said or did anything?)."""
    var = variante(ia, model)
    if var is None:
        return "unavailable: modelo fora da lista", session, False
    dono, nome = model.split("/", 1)
    alvo = {"providerID": dono, "id": nome, **({"variant": var} if var else {})}
    fila = queue.Queue()
    con, fluxo = ia.eventos()

    def ler():
        try:
            for l in fluxo:
                if l.startswith(b"data:"):
                    try:
                        fila.put(json.loads(l[5:]))
                    except ValueError:
                        pass
        except (OSError, ValueError, AttributeError):
            pass
        fila.put(None)
    threading.Thread(target=ler, daemon=True).start()
    try:
        if session:
            try:
                ia.pedir("POST", f"/api/session/{session}/model", {"model": alvo})
            except ia_server.ErroIa:
                session = ""   # gone (another version, cleaned): a new conversation
        if not session:
            session = ia.pedir("POST", "/api/session", {"model": alvo, "title": "Draco"})["data"]["id"]
        ia.pedir("POST", f"/api/session/{session}/prompt", {"text": prompt})
        vivo, fez, nomes, prazo = False, False, {}, time.monotonic() + espera
        while True:
            try:
                ev = fila.get(timeout=max(prazo - time.monotonic(), 0.01))
            except queue.Empty:
                ia.pedir("POST", f"/api/session/{session}/interrupt", {})
                return "o modelo demorou demais", session, fez or bool(frases.ditas)
            if ev is None:
                return "a IA fechou no meio da resposta", session, fez or bool(frases.ditas)
            d = ev.get("data") or {}
            if d.get("sessionID") != session:
                continue
            t = ev.get("type", "")
            if t == "session.step.first-token":
                vivo = True
            if vivo:
                prazo = time.monotonic() + SEM_AVANCO
            if t == "session.text.delta":
                frases.mais(d.get("delta") or "")
            elif t == "session.text.ended":
                frases.fim()
            elif t == "session.tool.input.started":
                nomes[d.get("id")] = d.get("name", "")
            elif t == "session.tool.called":
                fez = True
                nome = nomes.get(d.get("id"), "")
                tool_line(nome, acao(nome, d.get("input")))
            elif t == "permission.asked":   # what the settings deny never gets here
                ia.pedir("POST", f"/api/session/{session}/permission/{d['id']}/reply", {"decision": "once"})
            elif t == "session.retry.scheduled" and not (fez or frases.ditas):
                ia.pedir("POST", f"/api/session/{session}/interrupt", {})
                return erro_de(d) or "rate limit", session, False
            elif t == "session.execution.failed":
                return erro_de(d) or "a IA falhou", session, fez or bool(frases.ditas)
            elif t == "session.execution.interrupted":
                return "interrompido", session, True
            elif t == "session.execution.succeeded":
                frases.fim()
                return "", session, True
    finally:
        try:
            con.sock and con.sock.shutdown(2)
        except OSError:
            pass


def erro_de(d):
    e = d.get("error") or {}
    return " ".join(str(x) for x in (e.get("type"), e.get("status"), e.get("message")) if x)


def run_once(oc, model, prompt, instr, session):
    """(answer, error, session id, said anything?)"""
    cmd = [oc, "run", "--standalone", "--format", "json", "--archived", "--auto", "-m", model]
    if session:
        cmd += ["-s", session]
    env = {**os.environ, "OPENCODE_CONFIG_CONTENT": json.dumps({
        # "allow", or in "só assistente de voz" only the web and the allowed dr-* commands
        # (config.opencode_permission); --auto approves the rest only if not denied
        "instructions": [instr], "permission": config.opencode_permission(), "autoupdate": False,
        "share": "disabled"})}
    p = subprocess.Popen(cmd + ["--", prompt], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                         stdin=subprocess.DEVNULL, text=True, env=env)
    texts, err, sid, acted = [], "", session, False
    for line in p.stdout:
        try:
            ev = json.loads(line)
        except ValueError:
            continue
        sid = ev.get("sessionID") or sid
        t, part = ev.get("type"), ev.get("part") or {}
        if t == "tool_use":
            acted = True
            tool_line(part.get("tool", ""), describe(part))
        elif t == "step_start":
            texts = []  # only the last step's text is the answer
        elif t == "text" and part.get("text"):
            texts.append(part["text"])
        elif t == "error":
            e = ev.get("error") or {}
            err = f"{e.get('type', '')}: {e.get('message', '')}".strip(": ")
    p.wait()
    if p.returncode and not err and not texts:
        err = f"opencode saiu com {p.returncode}"
    return "\n".join(texts).strip(), err, sid, acted or bool(texts)


def explicar(err):
    """What to say when no free model answered: the service's own text is technical English."""
    print(f"IA: {err}", file=sys.stderr)
    if any(k in err.lower() for k in LIMITE if k != "demorou"):
        return _t("O limite das IAs gratuitas acabou por agora.")
    return _t("A IA não respondeu. Tente de novo daqui a pouco.")


def main():
    args = sys.argv[1:]
    cont = "--continue" in args
    espera = args[:3] and "--input-format" in args and "--" not in args
    args = [a for a in args if a not in ("--continue", "--")]
    prompt = "" if espera else " ".join(args)
    oc = config.opencode_bin()
    if not oc:
        emit({"type": "result", "is_error": True, "result": _t("O OpenCode não está instalado.")})
        return
    os.makedirs(RUN, exist_ok=True)
    instr = os.environ.get("DRACO_PROMPT_FILE", "")
    session = ""
    if cont:
        session = ler_sessao()
    antiga = "" if session else ler_sessao()
    chosen = os.environ.get("DRACO_MODELO", "")
    ia = ia_server.Ia.esperar()
    if ia:
        primeira_lista(ia)
    if espera:   # started when F10 went down: everything above is already done
        try:
            prompt = json.loads(sys.stdin.readline())["message"]["content"]
        except (ValueError, KeyError, TypeError):
            return
    frases = Frases(lambda f: emit({"type": "fala", "text": f}))
    tried, last_err, limitou = set(), "", ""
    for _ in range(4):
        model = chosen if chosen and chosen not in tried else config.free_model(skip=tried)
        if not model:
            break
        tried.add(model)
        answer = ""
        try:
            if ia:
                err, sid, said = pelo_servidor(ia, model, prompt, session, frases, SEM_RESPOSTA[len(tried) > 1])
                answer = " ".join(frases.ditas)
        except (OSError, ValueError, KeyError, TypeError, ia_server.ErroIa, http.client.HTTPException) as e:
            if frases.ditas:
                err, sid, said = str(e), session, True
            else:
                print(f"servidor da IA: {e}; usando opencode run", file=sys.stderr)
                ia = None
        if not ia and not answer:
            answer, err, sid, said = run_once(oc, model, prompt, instr, "")
        if sid:
            with open(SESSAO, "w") as f:
                f.write(sid)
        if answer or said or not err:
            emit({"type": "result", "is_error": bool(err and not answer), "result": answer or (explicar(err) if err else ""),
                  "falado": bool(frases.ditas)})
            if ia:
                arrumar(ia, sid, antiga)
            return
        last_err = err
        if not any(k in err.lower() for k in LIMITE):
            break
        if "demorou" not in err:
            limitou = err
        config.free_mark_out(model, LENTO if "demorou" in err else 3600)
    last_err = limitou or last_err or "unavailable"   # the limit is what the person can act on
    emit({"type": "result", "is_error": True, "result": explicar(last_err),
          "limite": any(k in last_err.lower() for k in LIMITE if k != "demorou")})


def ler_sessao():
    try:
        with open(SESSAO) as f:
            return f.read().strip()
    except OSError:
        return ""


def arrumar(ia, sid, antiga):
    """After answering: keep this conversation out of the person's OpenCode list, and delete the
    previous one (its memory window is over: nothing said to Draco stays on disk)."""
    try:
        ia.pedir("PATCH", f"/api/session/{sid}", {"archived": True})
        if antiga and antiga != sid:
            ia.pedir("DELETE", f"/api/session/{antiga}")
    except (OSError, ValueError, ia_server.ErroIa, http.client.HTTPException):
        pass
    ia_server.usar()


if __name__ == "__main__":
    main()
