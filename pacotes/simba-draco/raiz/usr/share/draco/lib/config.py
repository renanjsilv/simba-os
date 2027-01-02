#!/usr/bin/env python3
"""Draco settings: which AI answers, which service transcribes, voice and timings.

Lives in ~/.config/draco: config.env (plain settings, KEY="value") and chaves/<provider>
(keys of the cloud transcription, 0600). The settings window (Super+F10) and the draco script
both go through this file. The AIs are the ones of the "Agentes de IA" app (lib/agentes.py).

  config.py status             everything, as JSON (for the settings window)
  config.py pronto             exit 0 if an AI is configured (else 1)
  config.py env                shell exports for the draco script (eval "$(config.py env)")
  config.py set <CHAVE> <valor>
  config.py chave <serviço>    store the API key from $DRACO_CHAVE or stdin ("" removes it)
  config.py usar <agente>      this AI answers from now on
  config.py testar <agente|serviço>  check that it works, as JSON {"ok": bool, "msg": "..."}
  config.py modelos <agente|serviço> [--atualizar]   the models it offers, as JSON
  config.py modelo <agente|serviço> <id>   choose one only for Draco (MODELO_<ID>; "" = automatic)
  (for the speech recognition, `testar`, `modelos` and `modelo` take --fala: "local" is also an AI)
  config.py limite <agente>    stdin = the AI's error: if its usage limit is over, notes it, prints
                               what to say and exits 0
  config.py troca [--esperando] <texto>   did the person ask to change the AI? prints "usar <id>",
                               "abrir" or "nao"; exit 1 = no, it is an ordinary request
  config.py voz-baixar         download the natural voice (progress in voz-baixando)
  config.py ouvir [segundos]   record the mic (default 5 s) and transcribe it with the chosen
                               service, as JSON {"ok", "msg", "texto", "tempo"} (the "Testar" button)
"""
import json
import os
import shlex
import subprocess
import sys
import time

HOME = os.path.expanduser("~")
DIR = os.path.join(HOME, ".config", "draco")
ENV = os.path.join(DIR, "config.env")
KEYS = os.path.join(DIR, "chaves")
DATA = os.path.join(HOME, ".local", "share", "draco")
CODIGO = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))  # /usr/share/draco
CLAUDE = os.path.join(HOME, ".local", "share", "mise", "installs", "claude", "latest", "claude")
CACHE = os.path.join(HOME, ".cache", "draco", "modelos")
OPENCODE = os.path.join(HOME, ".local", "share", "mise", "installs", "opencode", "latest",
                        "node_modules", ".bin", "opencode")
FREE_OUT = os.path.join(HOME, ".cache", "draco", "gratis-esgotados.json")  # model -> until (epoch)
# Free models that handled Draco's tools best, in order; any other "-free" one comes after.
FREE_PREFERRED = ["deepseek-v4.1-flash-free", "glm-5.3-flash-free", "minimax-m3.1-flash-free",
                  "mimo-v2.6-flash-free", "nemotron-3.5-super-vl-free"]

# The AIs Draco had before (2027-01) -> the same one in the "Agentes de IA" app. The services with
# a key of their own left; their keys stay in chaves/ untouched.
ANTIGAS = {"gratis": "opencode", "assinatura": "claude", "anthropic": "opencode", "openrouter": "opencode",
           "nvidia": "opencode", "zai": "opencode", "deepseek": "opencode", "kimi": "opencode"}
# Transcription: OpenAI-style /audio/transcriptions with verbose_json word timestamps
# (lib/transcript.py needs them to find "Draco"), or Whisper on this computer.
STTS = [
    # Parakeet on this computer (lib/stt_server.py, draco-stt.service; MODELO_LOCAL). With a
    # cloud service chosen, it is also the automatic reserve (no network, slow, key refused).
    {"id": "local", "nome": "Neste computador", "desc": "Sem internet nem chave; quase tão preciso quanto a nuvem",
     "recomendado": True},
    {"id": "groq", "nome": "Groq", "desc": "Whisper large, rápido e grátis, pela internet",
     "base": "https://api.groq.com/openai/v1", "modelo": "whisper-large-v3-turbo",
     "url_chave": "https://console.groq.com/keys"},
    {"id": "openai", "nome": "OpenAI", "desc": "Whisper da OpenAI, pago por uso",
     "base": "https://api.openai.com/v1", "modelo": "whisper-1",
     "url_chave": "https://platform.openai.com/api-keys"},
]
# Model chosen per transcription service (MODELO_<ID>); empty = this default.
DEFAULT_MODEL = {"groq": "whisper-large-v3-turbo", "openai": "whisper-1", "local": "parakeet"}
# Speech recognition on this computer, measured on an i5-8250U (pt-BR, 124 clips of 2-10 s;
# ~/.cache/stt-bench). Parakeet stays loaded (draco-stt.service) and transcribes while F10
# is held; the Whisper ones load on every request (lib/stt_local.py).
LOCAL_MODELS = [
    {"id": "parakeet", "nome": "Parakeet Ultra", "tags": ["recomendado"],
     "desc": "~0,7 s depois de soltar o F10, erra ~5% das palavras (a nuvem: ~4%), ~850 MB sempre na memória"},
    {"id": "base", "nome": "Whisper base", "tags": [], "desc": "~1 s, erra ~14% das palavras, ~600 MB ao transcrever"},
    {"id": "small", "nome": "Whisper small", "tags": [], "desc": "~3 s, erra ~9%, ~1,2 GB ao transcrever"},
    {"id": "tiny", "nome": "Whisper tiny", "tags": ["mais leve"], "desc": "~0,5 s, erra ~26%, ~450 MB ao transcrever"},
]
# PERMISSAO: what the AI may do. "total" = anything (files, terminal, keys); "voz" = only a
# voice assistant: answers, web, media, reminders, apps and volume; no files, no terminal
# (enforced in the tool permissions of Claude Code / OpenCode, see VOICE_ONLY_TOOLS).
# The dr-* helpers it may still run in "voz", with the subcommands allowed ("*" = all).
VOICE_ONLY_TOOLS = {
    "dr-web": "*", "dr-midia": "*", "dr-spotify": "*", "dr-youtube": "*", "dr-lembrete": "*",
    "dr-maps": "*", "dr-fotos": "*", "dr-app": "*",
    "dr-sistema": ("status", "volume", "brilho", "bateria"),
    "dr-tela": ("texto", "janela", "ver"), "dr-win": ("list", "find", "focus"),
}
# Microsoft's neural voices (free, online; tts.py falls back to the local VOZ_LOCAL).
# Measured time to the first sound: Antonio/Francisca ~1.0 s, Thalita ~2.3 s; the
# "Multilingual" voices from other languages arrive slower than real time (stutter).
# Idioma da sessão (/usr/share/simba-apps/idiomas): o Draco ouve, pensa e fala nele. Cada idioma tem a
# sua voz guardada (VOZ/VOZ_LOCAL em português, VOZ_EN/VOZ_LOCAL_EN em inglês…).
sys.path.insert(0, "/usr/share/simba-apps/idiomas")
from simba_i18n import t as _t, n as _n, idioma as _idioma  # noqa: E402
_l = _idioma()
LING = "pt" if not _l or _l.startswith("pt") else _l.split("_")[0]
SUF = "" if LING == "pt" else "_" + LING.upper()
VOZ_KEY, VOZ_LOCAL_KEY = "VOZ" + SUF, "VOZ_LOCAL" + SUF
EDGE_POR_LINGUA = {
    "pt": [("pt-BR-AntonioNeural", "Antonio", _n("masculina")), ("pt-BR-FranciscaNeural", "Francisca", _n("feminina")),
           ("pt-BR-ThalitaMultilingualNeural", "Thalita", _n("feminina, a mais natural, ~1 s mais lenta para começar"))],
    "en": [("en-US-AndrewNeural", "Andrew", _n("masculina")), ("en-US-AvaNeural", "Ava", _n("feminina")),
           ("en-US-EmmaNeural", "Emma", _n("feminina"))],
}
EDGE_VOICES = EDGE_POR_LINGUA.get(LING, EDGE_POR_LINGUA["en"])
PIPER_PREFIXO = {"pt": "pt_BR-", "en": "en_US-"}.get(LING, LING + "_")
# The natural one (lib/pocket.py) speaks as soon as it is downloaded; until then, the local one.
VOZ_PADRAO = {"pt": ("natural:rafael", "pt_BR-faber-medium"), "en": ("edge:en-US-AndrewNeural", "en_US-ryan-medium")}
# Out of the box (new install, nothing chosen yet): the free AI (OpenCode, no account;
# draco-preparar installs it) and speech recognition on this computer (Parakeet).
DEFAULTS = {"CEREBRO": "opencode", "TRANSCRICAO": "local", "VOZ": "natural:rafael", "VOZ_LOCAL": "pt_BR-faber-medium",
            "VOZ_EN": VOZ_PADRAO["en"][0], "VOZ_LOCAL_EN": VOZ_PADRAO["en"][1],
            "MEMORIA": "10",
            "PERMISSAO": "total",  # "total" | "voz" (see VOICE_ONLY_TOOLS)
            "APRESENTADO": "",     # "1" once the person went through the first-use screen
            **{f"MODELO_{p['id'].upper()}": "" for p in STTS if p["id"] != "local"}, "MODELO_LOCAL": ""}
LIMITS = {"MEMORIA": (0, 120)}
# Settings of the removed "Draco" wake word (2026-11): dropped from config.env on the next save.
OBSOLETE = ("ESPERA", "SILENCIO", "LIMIAR")


def provider(pid):
    return next((p for p in STTS if p["id"] == pid), None)


def ag():
    """The app's agents (lib/agentes.py); imported only when needed (~0.15 s)."""
    import agentes
    return agentes


def model_key(pid, stt=False):
    """Where the chosen model is kept. MODELO_LOCAL is the speech recognition (it came first), so
    the local AI uses MODELO_IA_LOCAL."""
    return f"MODELO_{pid.upper()}" if stt else ag().chave(pid)


def migrate():
    """Carry over what older versions wrote: the Groq key was ~/.local/share/draco/groq.key; the AIs
    were a list of Draco's own (ANTIGAS) and now are the ones of the "Agentes de IA" app."""
    if not os.path.exists(ENV):
        old = os.path.join(DATA, "groq.key")
        if os.path.exists(old) and not get_key("groq"):
            set_key("groq", open(old).read().strip())
            save({"TRANSCRICAO": "groq"})
        return
    cfg = load(raw=True)
    antigas = [k for k in (*(f"MODELO_{a.upper()}" for a in ANTIGAS), "MODELO", "CEREBRO_MODELO") if k in cfg]
    if not antigas and cfg.get("CEREBRO", "opencode") not in ANTIGAS:
        return
    changes = {"APRESENTADO": cfg.get("APRESENTADO") or "1"}   # already in use: no first-use screen
    if cfg.get("CEREBRO") in ANTIGAS:
        changes["CEREBRO"] = ANTIGAS[cfg["CEREBRO"]]
    if cfg.get("MODELO_ASSINATURA"):
        changes["MODELO_CLAUDE"] = cfg["MODELO_ASSINATURA"]
    if cfg.get("MODELO_GRATIS"):
        changes["MODELO_OPENCODE"] = cfg["MODELO_GRATIS"]
    if cfg.get("VOZ") == "pt_BR-faber-medium":   # the old default, written by any save: now it is Rafael
        changes["VOZ"] = VOZ_PADRAO["pt"][0]
    save(changes, drop=antigas)


def load(raw=False):
    cfg = {} if raw else dict(DEFAULTS)
    try:
        with open(ENV) as f:
            for line in f:
                line = line.strip()
                if line and not line.startswith("#") and "=" in line:
                    k, v = line.split("=", 1)
                    cfg[k.strip()] = " ".join(shlex.split(v)) if v.strip() else ""
    except OSError:
        pass
    return cfg


def save(changes, drop=()):
    cfg = load()
    cfg.update(changes)
    for k in (*drop, *OBSOLETE):
        cfg.pop(k, None)
    os.makedirs(DIR, exist_ok=True)
    tmp = ENV + ".tmp"
    with open(tmp, "w") as f:
        f.write("# Draco: configurações (Super+F10 abre a tela; /usr/share/draco/lib/config.py)\n")
        for k, v in cfg.items():
            f.write(f"{k}={shlex.quote(str(v))}\n")
    os.replace(tmp, ENV)


def get_key(pid):
    try:
        with open(os.path.join(KEYS, pid)) as f:
            return f.read().strip()
    except OSError:
        return ""


def set_key(pid, value):
    os.makedirs(KEYS, mode=0o700, exist_ok=True)
    path = os.path.join(KEYS, pid)
    if not value:
        if os.path.exists(path):
            os.unlink(path)
        return
    fd = os.open(path + ".tmp", os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as f:
        f.write(value.strip() + "\n")
    os.replace(path + ".tmp", path)


def opencode_bin():
    # o do sistema (pacote da ISO) primeiro; depois o do mise; por último o PATH, sem o atalho
    # preguiçoso de ~/.local/bin (ele baixa pelo mise e falhava na 1ª inicialização)
    for p in ("/usr/bin/opencode", OPENCODE):
        if os.path.exists(p):
            return p
    import shutil
    achado = shutil.which("opencode") or ""
    if achado.startswith(os.path.join(HOME, ".local", "bin")):
        try:
            if "exec mise x" in open(achado, errors="replace").read(400):
                return shutil.which("opencode", path=os.environ.get("PATH", "").replace(
                    os.path.join(HOME, ".local", "bin"), "")) or achado
        except OSError:
            pass
    return achado


def free_models(refresh=False, velha=False):
    """The free OpenCode models right now ("opencode/<id>-free"), best first; cached 6 h
    (velha: any age will do, the person is waiting for an answer)."""
    path = os.path.join(CACHE, "gratis-lista.json")
    if not refresh:
        try:
            if velha or time.time() - os.path.getmtime(path) < 6 * 3600:
                with open(path) as f:
                    return json.load(f)
        except (OSError, ValueError):
            pass
    oc = opencode_bin()
    if not oc:
        return []
    try:
        out = subprocess.run([oc, "models", "--standalone"], capture_output=True, text=True, timeout=60).stdout
    except (OSError, subprocess.SubprocessError):
        out = ""
    return save_free_models([l.strip() for l in out.splitlines()])


def save_free_models(ids):
    """Keep the free ones of `ids` ("opencode/<id>"), best first. Draco's AI server calls this every
    time it starts (ia_server.py), so a request never waits for the slow `opencode models` (~5 s)."""
    path = os.path.join(CACHE, "gratis-lista.json")
    ids = [i for i in ids if i.startswith("opencode/") and i.endswith("-free")]
    rank = lambda m: (FREE_PREFERRED.index(m.split("/", 1)[1]) if m.split("/", 1)[1] in FREE_PREFERRED
                      else len(FREE_PREFERRED), m)
    ids.sort(key=rank)
    if ids:
        os.makedirs(CACHE, exist_ok=True)
        tmp = f"{path}.{os.getpid()}"
        with open(tmp, "w") as f:
            json.dump(ids, f)
        os.replace(tmp, path)
    return ids


def _free_out():
    try:
        with open(FREE_OUT) as f:
            return {m: t for m, t in json.load(f).items() if t > time.time()}
    except (OSError, ValueError):
        return {}


def free_mark_out(model, seconds=3600):
    """A free model hit its limit: skip it for a while (lib/opencode_brain.py)."""
    out = _free_out()
    out[model] = time.time() + seconds
    os.makedirs(os.path.dirname(FREE_OUT), exist_ok=True)
    with open(FREE_OUT, "w") as f:
        json.dump(out, f)


def free_model(skip=()):
    """The best free model not out of quota (nor in skip); "" if none."""
    out = _free_out()
    lst = free_models(velha=True)
    for m in lst:
        if m not in out and m not in skip:
            return m
    return next((m for m in lst if m not in skip), "")


def install_opencode():
    if opencode_bin():
        return True
    try:
        subprocess.run(["agentes", "instalar", "opencode"], stdin=subprocess.DEVNULL,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=900)
    except (OSError, subprocess.SubprocessError):
        pass
    return bool(opencode_bin())


def brain_state(cfg, check_login=True):
    """(can it answer?, text). check_login=False: only what is already known, without running the
    tool (`config.py env`, at every F10). Out of its limit still counts: it says so by voice."""
    a = cfg.get("CEREBRO", "")
    if a == "opencode":   # the quick way in, without loading the app's engine
        return (True, _t("Grátis, sem conta")) if opencode_bin() else (False, _t("Ainda não está neste computador"))
    A = ag()
    if not a or not A.existe(a):
        return False, _t("nenhuma IA escolhida")
    estado, msg = A.situacao(a, verificar=check_login)
    return estado in ("pronto", "esgotado"), msg


VENV_PY = os.path.join(DATA, "venv", "bin", "python")


def local_stt_ok():
    return os.path.exists(VENV_PY)


def stt_state(cfg):
    pid = cfg.get("TRANSCRICAO", "local")
    if pid == "local":
        return (True, "neste computador") if local_stt_ok() else (False, "falta preparar o Draco (draco preparar)")
    return (True, "chave salva") if get_key(pid) else (False, "falta a chave")


def model_of(cfg, pid):
    """The model of a transcription service."""
    return cfg.get(f"MODELO_{pid.upper()}") or DEFAULT_MODEL.get(pid, "")


def brain_env(cfg):
    """Environment to run Claude Code as the chosen account, with Draco's model."""
    A, a = ag(), cfg.get("CEREBRO", "")
    if A.M.base(a) != "claude" or not A.existe(a):
        return {}
    env, m = dict(A.M.contas.ambiente(a)), A.modelo(a, cfg)
    if m:
        env["ANTHROPIC_MODEL"] = m
    return env


def stt():
    """(base url, key, model) of the transcription service, or None for local Whisper."""
    cfg = load()
    p = provider(cfg.get("TRANSCRICAO", "local"))
    if not p or not p.get("base") or not get_key(p["id"]):
        return None
    return p["base"], get_key(p["id"]), model_of(cfg, p["id"]) or p["modelo"]


def number(cfg, k):
    try:
        v = float(cfg.get(k, DEFAULTS[k]))
    except ValueError:
        v = float(DEFAULTS[k])
    lo, hi = LIMITS[k]
    return min(max(v, lo), hi)


def voices():
    d = os.path.join(DATA, "voices")
    names = sorted(f[:-5] for f in os.listdir(d) if f.endswith(".onnx") and f.startswith(PIPER_PREFIXO)) if os.path.isdir(d) else []
    out = []
    if LING == "pt":
        import pocket
        out = [{"id": "natural:" + v, "nome": n, "tipo": "natural", "desc": _t(desc), "pronta": pocket.pronto(v)}
               for v, (n, desc) in pocket.VOZES.items()]
    return (out + [{"id": "edge:" + v, "nome": n, "tipo": "internet", "desc": _t(desc), "pronta": True} for v, n, desc in EDGE_VOICES] +
            [{"id": n, "nome": n.split("-")[1].capitalize() if "-" in n else n, "tipo": "simples", "desc": "", "pronta": True} for n in names])


VOZ_BAIXANDO = os.path.join(os.environ.get("XDG_RUNTIME_DIR", "/tmp"), "draco", "voz-baixando")


def voice_progress():
    """0..1 while the natural voice is being downloaded; None when it isn't."""
    try:
        pid, feito = open(VOZ_BAIXANDO).read().split()
        return float(feito) if os.path.exists(f"/proc/{pid}") else None
    except (OSError, ValueError):
        return None


def voice_download():
    """The natural voice's files (also called by draco-preparar)."""
    import pocket
    if voice_progress() is not None:
        return 0
    os.makedirs(os.path.dirname(VOZ_BAIXANDO), exist_ok=True)

    def andamento(feito, total):
        with open(VOZ_BAIXANDO + ".n", "w") as f:
            f.write(f"{os.getpid()} {feito / max(total, 1):.3f}")
        os.replace(VOZ_BAIXANDO + ".n", VOZ_BAIXANDO)
    andamento(0, 1)
    try:
        pocket.baixar(andamento)
    except (OSError, ValueError) as e:
        print(f"voz natural: {e}", file=sys.stderr)
        return 1
    finally:
        os.unlink(VOZ_BAIXANDO)
    restart_voice()
    return 0


def status():
    cfg = load()
    s_ok, s_msg = stt_state(cfg)
    A = ag()
    lst, atual = A.lista(cfg), cfg.get("CEREBRO", "")
    eu = next((a for a in lst if a["id"] == atual), None)

    def card(p):
        return {**p, "tem_chave": bool(get_key(p["id"])), "precisa_chave": p["id"] != "local",
                "modelo": model_of(cfg, p["id"])}
    return {
        "pronto": bool(eu and eu["estado"] in ("pronto", "esgotado")), "apresentado": cfg.get("APRESENTADO") == "1",
        "cerebro": atual, "agentes": lst,
        "transcricao": {"id": cfg["TRANSCRICAO"], "ok": s_ok, "msg": s_msg},
        "transcricoes": [card(p) for p in STTS],
        "voz": cfg.get(VOZ_KEY) or DEFAULTS.get(VOZ_KEY, ""), "vozes": voices(), "vozBaixando": voice_progress(),
        "lingua": LING, "memoria": number(cfg, "MEMORIA"),
        "permissao": "voz" if cfg.get("PERMISSAO") == "voz" else "total",
    }


def opencode_auto():
    """OpenCode without a model chosen for Draco: one of the person's own services if that is what
    the app uses, else "" (the best free one, lib/opencode_brain.py)."""
    try:
        with open(os.path.join(HOME, ".config", "agentes", "config.json")) as f:
            m = (json.load(f).get("modelos") or {}).get("opencode") or ""
    except (OSError, ValueError, AttributeError):
        m = ""
    return "" if not m or m.endswith("-free") else m


def env():
    cfg = load()
    out = {"DRACO_PRONTO": "1" if brain_state(cfg, check_login=False)[0] else "",
           "DRACO_VOZ": cfg.get(VOZ_KEY) or DEFAULTS.get(VOZ_KEY, ""), "DRACO_LINGUA": LING, "DRACO_MEMORIA": str(int(number(cfg, "MEMORIA") * 60))}
    s = stt()
    out.update(DRACO_STT_URL=s[0], DRACO_STT_KEY=s[1], DRACO_STT_MODELO=s[2]) if s else \
        out.update(DRACO_STT_URL="", DRACO_STT_KEY="", DRACO_STT_MODELO="")
    a = cfg.get("CEREBRO", "")
    livre = a == "opencode" and not cfg.get("MODELO_OPENCODE")
    A = None if livre else ag()
    out["DRACO_AGENTE"] = a
    out["DRACO_MOTOR"] = "opencode" if livre else A.motor_de(a)
    out["DRACO_MODELO"] = opencode_auto() if livre else A.modelo(a, cfg) if A.existe(a) else ""
    out["DRACO_CLAUDE_ENV"] = " ".join(f"{k}={shlex.quote(v)}" for k, v in brain_env(cfg).items()) if out["DRACO_MOTOR"] == "claude" else ""
    out["DRACO_PERMISSAO"] = "voz" if cfg.get("PERMISSAO") == "voz" else "total"
    out["DRACO_STT_LOCAL"] = model_of(cfg, "local")
    if out["DRACO_PERMISSAO"] == "voz":
        out["DRACO_CLAUDE_PERMS"] = " ".join(shlex.quote(a) for a in claude_voice_only_args())
    for k, v in out.items():
        print(f"{k}={shlex.quote(v)}")


def voice_only_bash():
    """Bash command patterns the AI may run in "só assistente de voz" mode."""
    pats = []
    for cmd, subs in VOICE_ONLY_TOOLS.items():
        for prefix in (cmd, os.path.join(CODIGO, "bin", cmd)):
            pats += [f"{prefix} *"] if subs == "*" else [f"{prefix} {s} *" for s in subs] + [f"{prefix} {s}" for s in subs]
    return pats


def claude_voice_only_args():
    """Claude Code flags for "voz": only web tools and the allowed dr-* commands; any other
    Bash command, and reading/editing files, is denied (-p cannot ask, so it is refused)."""
    return ["--tools", "Bash,WebSearch,WebFetch",
            "--allowedTools", ",".join(["WebSearch", "WebFetch"] + [f"Bash({p})" for p in voice_only_bash()]),
            "--disallowedTools", "Read,Edit,Write,NotebookEdit"]


def draco_skills():
    """Draco's own skills (workdir) and the one about the desktop."""
    try:
        nomes = sorted(os.listdir(os.path.join(DATA, "workdir", ".claude", "skills")))
    except OSError:
        nomes = []
    return nomes + ["simba"]


def opencode_permission(cfg=None):
    """OpenCode's "permission" config for the current PERMISSAO (lib/opencode_brain.py)."""
    cfg = cfg or load()
    if cfg.get("PERMISSAO") != "voz":
        # Everything allowed, but out of every request what a voice answer never uses: the skills made
        # for the other agents (documents, design...) and the tools for plans and sub-agents. Their
        # descriptions were most of what the AI had to read before its first word.
        return {"*": "allow", "skill": {"*": "deny", **{s: "allow" for s in draco_skills()}},
                **{t: "deny" for t in ("task", "subagent", "todowrite", "todoread", "question", "plan_enter", "plan_exit")}}
    return {"*": "deny", "bash": {"*": "deny", **{p: "allow" for p in voice_only_bash()}},
            "webfetch": "allow", "websearch": "allow", "todowrite": "allow", "todoread": "allow"}


def http_json(url, headers, timeout=15):
    """(status, data, text of the error)"""
    import urllib.error  # here: ~140 ms to import
    import urllib.request
    try:
        with urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": "draco/1.0", **headers}),
                                    timeout=timeout) as r:
            return r.status, json.load(r), ""
    except urllib.error.HTTPError as e:
        return e.code, None, e.read(300).decode(errors="ignore")
    except (urllib.error.URLError, OSError, ValueError) as e:
        return 0, None, str(e)


# ---------------------------------------------------------------- available models

def fetch_models(pid):
    """(models, source, error) of one transcription service."""
    key = get_key(pid)
    if pid == "local":
        return [{"id": m["id"], "nome": m["nome"], "tags": m["tags"], "desc": m["desc"]} for m in LOCAL_MODELS], \
            "Neste computador", None
    p = provider(pid)
    if key:
        code, data, _ = http_json(p["base"] + "/models", {"Authorization": f"Bearer {key}"})
        if code == 200 and data:
            # word timestamps (to find "Draco") only come from the Whisper models
            ws = sorted((m["id"] for m in data.get("data", []) if m["id"].startswith("whisper")), reverse=True)
            return [{"id": w, "nome": w, "tags": ["recomendado"] if w == p["modelo"] else []} for w in ws], p["nome"], None
    return [{"id": p["modelo"], "nome": p["modelo"], "tags": ["recomendado"]}], p["nome"], \
        None if key else "salve a chave para ver a lista"


def models(pid, refresh=False):
    os.makedirs(CACHE, exist_ok=True)
    path = os.path.join(CACHE, f"{pid}.json")
    if not refresh:
        try:
            if time.time() - os.path.getmtime(path) < 6 * 3600:
                with open(path) as f:
                    res = json.load(f)
                res["atual"] = model_of(load(), pid)
                return res
        except (OSError, ValueError):
            pass
    lst, source, err = fetch_models(pid)
    res = {"modelos": lst, "fonte": source, "erro": err}
    if lst and not err:
        with open(path, "w") as f:
            json.dump(res, f, ensure_ascii=False)
    res["atual"] = model_of(load(), pid)
    return res


def test(pid, stt=False):
    """Does it work? An AI answers a tiny real question; a transcription service checks the key."""
    if not stt:
        return test_brain(pid)
    p = provider(pid)
    if pid == "local":
        if not local_stt_ok():
            return {"ok": False, "msg": "falta preparar o Draco (draco preparar)"}
        if model_of(load(), "local") == "parakeet":
            if not os.path.exists(os.path.join(DATA, "models", "parakeet", "encoder-model.int8.onnx")):
                return {"ok": False, "msg": "falta baixar o modelo (draco preparar)"}
            r = subprocess.run([sys.executable, "-I", os.path.join(CODIGO, "lib", "stt_server.py"), "ping"],
                               capture_output=True, text=True)
            return {"ok": True, "msg": "pronto, na memória" if r.returncode == 0 else "pronto (o serviço draco-stt está parado)"}
        ok = subprocess.run([VENV_PY, "-c", "import faster_whisper"], capture_output=True).returncode == 0
        return {"ok": ok, "msg": "pronto" if ok else "falta o faster-whisper (draco preparar)"}
    key = get_key(pid)
    if not key:
        return {"ok": False, "msg": "falta a chave"}
    code, _, body = http_json(p["base"] + "/models", {"Authorization": f"Bearer {key}"})
    if code == 200:
        return {"ok": True, "msg": "chave válida"}
    if code in (401, 403):
        return {"ok": False, "msg": "chave recusada"}
    return {"ok": False, "msg": f"erro {code or 'de conexão'}: {body[:120]}"}


def test_brain(a):
    A = ag()
    if not A.existe(a):
        return {"ok": False, "msg": _t("IA desconhecida")}
    if a == "opencode":
        if not install_opencode():
            return {"ok": False, "msg": _t("Não consegui instalar o OpenCode; verifique a internet.")}
        env = {**os.environ, "DRACO_MODELO": A.modelo(a, load())}
        try:
            r = subprocess.run([sys.executable, os.path.join(CODIGO, "lib", "opencode_brain.py"), "Responda apenas: ok"],
                               capture_output=True, text=True, timeout=120, env=env, cwd=DATA if os.path.isdir(DATA) else HOME)
            res = json.loads([l for l in r.stdout.splitlines() if l.startswith("{")][-1])
        except subprocess.TimeoutExpired:
            return {"ok": False, "msg": _t("Não respondeu em %1 s.", 120)}
        except (ValueError, IndexError, OSError):
            return {"ok": False, "msg": _t("Terminou sem responder.")}
        return {"ok": not res.get("is_error"), "msg": _t("Funcionando") if not res.get("is_error") else (res.get("result") or "")[:160]}
    if a == "local":      # Draco's own way in; testing also leaves the model awake for the first question
        from local_brain import Local
        t, cfg = time.monotonic(), load()
        try:
            ia = Local(A.M.ia_local, A.modelo(a, cfg), cfg.get("PERMISSAO") == "voz", os.environ.get("USER", ""))
            if not A.M.ia_local.iniciar_servidor():
                return {"ok": False, "msg": _t("A IA local não abriu.")}
            ia.aquecer()
        except (OSError, ValueError, RuntimeError) as e:
            return {"ok": False, "msg": str(e)[:200]}
        return {"ok": True, "msg": _t("Funcionando (respondeu em %1 s)", f"{time.monotonic() - t:.0f}")}
    r = A.M.testar(A.real(a), limite=90)
    return {"ok": r["ok"], "msg": _t("Funcionando (respondeu em %1 s)", str(r["seg"]).replace(".", ",")) if r["ok"] else r["texto"][:200]}


def use(a):
    """This AI answers from now on. In the app it isn't turned on by itself: the Central suggests it."""
    A = ag()
    if not A.existe(a):
        sys.exit(f"IA desconhecida: {a}")
    save({"CEREBRO": a})


def mic_name():
    """Description of the default microphone (PipeWire), for the test's messages."""
    try:
        out = subprocess.run(["wpctl", "inspect", "@DEFAULT_AUDIO_SOURCE@"], capture_output=True, text=True, timeout=3).stdout
        for line in out.splitlines():
            if "node.description" in line or "node.nick" in line:
                return line.split("=", 1)[1].strip().strip('"')
    except (OSError, subprocess.SubprocessError):
        pass
    return ""


def transcribe(wav, cfg=None):
    """(text, seconds it took, service used) with the chosen service; local if none or it fails."""
    cfg = cfg or load()
    t = time.time()
    s = stt()
    if s:
        base, key, model = s
        try:
            out = subprocess.run(["curl", "-sS", "--max-time", "15", f"{base}/audio/transcriptions",
                                  "-H", f"Authorization: Bearer {key}", "-F", f"model={model}", "-F", f"language={LING}",
                                  "-F", "temperature=0", "-F", "response_format=json", "-F", f"file=@{wav}"],
                                 capture_output=True, text=True, timeout=20).stdout
            return json.loads(out)["text"].strip(), time.time() - t, provider(cfg.get("TRANSCRICAO"))["nome"]
        except (subprocess.SubprocessError, OSError, ValueError, KeyError, TypeError):
            t = time.time()
    if not local_stt_ok():
        return None, 0, ""
    r = subprocess.run([VENV_PY, os.path.join(CODIGO, "lib", "stt_local.py"), wav, model_of(cfg, "local")],
                       capture_output=True, text=True, timeout=300)
    if r.returncode:
        return None, 0, ""
    return r.stdout.strip(), time.time() - t, "neste computador"


def listen_test(seconds=5.0, pid=None):
    """The "Testar" button of the speech recognition: record the mic and transcribe it,
    so it tests the real thing (microphone + service), not just the key."""
    import tempfile
    import wave
    import array
    cfg = load()
    if pid and provider(pid):
        cfg = {**cfg, "TRANSCRICAO": pid}
    pid = cfg.get("TRANSCRICAO", "local")
    if pid != "local" and not get_key(pid):
        return {"ok": False, "msg": "falta a chave"}
    fd, wav = tempfile.mkstemp(prefix="draco-teste-", suffix=".wav")
    os.close(fd)
    try:
        try:
            rec = subprocess.Popen(["pw-record", "--rate", "16000", "--channels", "1", "--format", "s16", wav],
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        except OSError:
            return {"ok": False, "msg": "não consegui abrir o microfone (pw-record)"}
        time.sleep(seconds)
        rec.terminate()
        rec.wait(5)
        try:
            with wave.open(wav) as w:
                pcm = array.array("h", w.readframes(w.getnframes()))
        except (OSError, EOFError, wave.Error):
            pcm = array.array("h")
        mic = mic_name()
        peak = max((abs(x) for x in pcm), default=0)
        if peak < 300:  # ~-40 dB: nothing reached the microphone
            return {"ok": False, "msg": _t("o microfone não captou som (%1); confira a entrada de áudio").replace(
                "%1", mic or _t("entrada padrão"))}
        text, took, used = transcribe(wav, cfg)
        if text is None:
            return {"ok": False, "msg": "o reconhecimento falhou; confira a internet ou a chave"}
        if not text:
            return {"ok": False, "msg": "não entendi nada; fale mais perto do microfone"}
        took_s = f"{took:.1f}".replace(".", "," if LING == "pt" else ".")
        return {"ok": True, "texto": text, "tempo": round(took, 2),
                "msg": _t("ouvi: “%1” (%2 s, %3)").replace("%1", text).replace("%2", took_s).replace("%3", _t(used))}
    finally:
        os.unlink(wav)


def restart_voice():
    subprocess.run(["pkill", "-f", "draco/tts.py serve"], capture_output=True)


def main():
    migrate()
    args = sys.argv[1:]
    cmd = args[0] if args else "status"
    if cmd == "status":
        print(json.dumps(status(), ensure_ascii=False))
    elif cmd == "pronto":
        sys.exit(0 if brain_state(load(), check_login=False)[0] else 1)
    elif cmd == "env":
        env()
    elif cmd == "set":
        k, v = args[1], args[2] if len(args) > 2 else ""
        if k not in DEFAULTS:
            sys.exit(f"configuração desconhecida: {k}")
        if k == "VOZ":
            k = VOZ_KEY      # a voz escolhida vale para o idioma atual
        save({k: v, **({VOZ_LOCAL_KEY: v} if k == VOZ_KEY and not v.startswith(("edge:", "natural:")) else {})})
        if k == VOZ_KEY:
            restart_voice()
    elif cmd == "chave":
        if not provider(args[1]):
            sys.exit("serviço desconhecido")
        # the key comes in $DRACO_CHAVE (settings window) or stdin, never on the command line
        set_key(args[1], os.environ["DRACO_CHAVE"] if "DRACO_CHAVE" in os.environ else sys.stdin.read())
        try:
            os.unlink(os.path.join(CACHE, f"{args[1]}.json"))  # a new key may see other models
        except OSError:
            pass
    elif cmd == "usar":
        use(args[1])
    elif cmd == "testar":
        print(json.dumps(test(args[1], "--fala" in args), ensure_ascii=False))
    elif cmd == "limite":
        frase = ag().limite(args[1], sys.stdin.read())
        if not frase:
            sys.exit(1)
        print(frase)
    elif cmd == "troca":
        r = ag().pedido_de_troca(" ".join(x for x in args[1:] if x != "--esperando"), "--esperando" in args, load())
        if not r:
            sys.exit(1)
        print(" ".join(r).strip())
    elif cmd == "nome":
        print(ag().nome(args[1]))
    elif cmd == "voz-baixar":
        sys.exit(voice_download())
    elif cmd == "ouvir":
        sec = 5.0
        pid = None
        for a in args[1:]:
            try:
                sec = float(a)
            except ValueError:
                pid = a
        print(json.dumps(listen_test(sec, pid), ensure_ascii=False))
    elif cmd == "modelos":
        r = models(args[1], "--atualizar" in args) if "--fala" in args else \
            ag().modelos(args[1], load(), "--atualizar" in args)
        print(json.dumps(r, ensure_ascii=False))
    elif cmd == "modelo":
        fala = "--fala" in args
        args = [x for x in args if x != "--fala"]
        save({model_key(args[1], fala): args[2] if len(args) > 2 else ""})
    else:
        sys.exit(__doc__)


if __name__ == "__main__":
    main()
