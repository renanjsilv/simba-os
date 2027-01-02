"""Draco's AIs are the ones of the "Agentes de IA" app: same list, accounts, models, usage limits.

What is signed in there works here; what is signed in from Draco shows up there. Only the choice
of which one answers by voice (CEREBRO) and, if the person wants, a lighter model for it
(MODELO_<ID>) belong to Draco. The source is the app's own engine (motor.py); $AGENTES_LIB points
to another copy (tests).
"""
import datetime
import os
import re
import sys

LIB = os.environ.get("AGENTES_LIB") or "/usr/share/simba-apps/agentes"
if LIB not in sys.path:
    sys.path.append(LIB)
import motor as M  # noqa: E402

sys.path.append("/usr/share/simba-apps/idiomas")
from simba_i18n import t as _t  # noqa: E402

# What the person reads in the picker; the rest of the text comes from the app.
SOBRE = {
    "claude": "Muito capaz e obediente. Usa a sua conta Claude.",
    "codex": "O ChatGPT. Usa a sua conta da OpenAI.",
    "agy": "O Gemini, do Google. Usa a sua conta Google.",
    "grok": "Da xAI. Usa a sua conta do Grok.",
    "opencode": "De graça e sem conta. Pronto para usar.",
    "local": "Roda só neste computador, sem internet. Nada sai daqui.",
    "nuvem": "Modelos grandes numa placa de vídeo grátis do Kaggle.",
}
RAPIDO = re.compile(r"haiku|flash|mini|nano|lite|spark|fast|instant", re.I)
# Claude: measured on Draco's own requests, Opus takes ~2 s more per request than Sonnet
AUTO_CLAUDE = "sonnet"
NOMES = (  # what the person may call each one, by voice
    ("claude", r"\bcl[áa]ud[ei]?\b|\bclod\b|anthropic"), ("codex", r"chat ?gpt|\bgpt\b|codex|open ?ai"),
    ("agy", r"gemini|g[êe]mini|antigravity|google"), ("grok", r"\bgrok?\b|\bgroque?\b|xai"),
    ("opencode", r"open ?code|gr[áa]tis|gratuit|de gra[çc]a"),
    ("local", r"\blocal\b|(neste|nesse|deste|meu) computador|sem internet|offline"),
    ("nuvem", r"nuvem|kaggle"))


def chave(a):
    """MODELO_<ID> of this agent in Draco's settings."""
    return "MODELO_IA_LOCAL" if a in M.LOCAIS else "MODELO_" + a.upper().replace("-", "_")


def config_app():
    return M.ler_config(verificar=False)


def real(a, app=None):
    """"local" is one choice for the person, and two inside (with and without the free-speech models)."""
    return M.ia_local_atual(app or config_app()) if a in M.LOCAIS else a


def motor_de(a):
    """How Draco runs it: "claude" and "opencode" have their own fast way in."""
    return {"claude": "claude", "opencode": "opencode"}.get(M.base(a), "agente")


def nome(a):
    return _t("IA local") if a in M.LOCAIS else _t("IA na nuvem") if a == "nuvem" else M.nome_agente(a)


def existe(a):
    config_app()   # the extra accounts enter the list
    return a in M.AGENTES


def gratis_daqui(m):
    return M.eh_gratis(m)


def modelo(a, cfg, app=None):
    """The model Draco asks for; "" = the tool's own default. Free OpenCode: always ""
    (lib/opencode_brain.py picks the best one available at that moment)."""
    app = app or config_app()
    meu = cfg.get(chave(a), "")
    r = real(a, app)
    if r in M.LOCAIS:      # only what is downloaded; the chosen one may have been removed
        tem = {m["nome"] for m in M.ia_local.instalados()}
        return next((m for m in (meu, M.modelo_escolhido(r, app)) if m in tem), M.ia_local.melhor_instalado())
    if meu in ("", "agentes"):
        if not meu and M.base(a) == "claude":
            return AUTO_CLAUDE
        m = M.modelo_escolhido(r, app)
        return "" if M.base(a) == "opencode" and (not meu or not m) and (not m or gratis_daqui(m)) else m
    return meu


def situacao(a, app=None, verificar=False):
    """(state, text): pronto | esgotado | entrar | instalar | baixar | configurar"""
    app = app or config_app()
    r = real(a, app)
    if not M._achar(r):
        if a in M.LOCAIS:
            return "baixar", _t("Falta escolher e baixar um modelo")
        if a == "nuvem":
            return "configurar", _t("Falta conectar o Kaggle")
        return "instalar", _t("Ainda não está neste computador")
    ate = M.esgotado_ate(r)
    if ate:
        return "esgotado", _t("O limite acabou; volta %1", quando(ate))
    if M.AGENTES[r].get("gratis"):
        return "pronto", _t("Grátis, sem conta")
    if M.AGENTES[r].get("local"):
        return "pronto", _t("Pode demorar para responder; um modelo menor é mais rápido") if local_devagar(app) else _t("Neste computador")
    if a == "nuvem":
        return "pronto", _t("Configurada")
    con = M.conectado(r, verificar=verificar)
    if con is False:
        return "entrar", _t("Falta entrar na conta")
    email = ""
    try:
        email = M.contas.identidade(r)[0]
    except Exception:  # noqa: BLE001
        pass
    return "pronto", email or (_t("Conta conectada") if con else _t("Instalado; toque em Testar para conferir a conta"))


def quando(iso):
    """"hoje às 15h40", "amanhã às 9h", "dia 5 às 10h\""""
    try:
        d = datetime.datetime.fromisoformat(iso.replace("Z", "+00:00")).astimezone()
    except (AttributeError, ValueError):
        return _t("mais tarde")
    dias = (d.date() - datetime.date.today()).days
    h = f"{d.hour}h" + (f"{d.minute:02d}" if d.minute else "")
    as_ = _t("à %1", h) if d.hour == 1 else _t("às %1", h)
    return (_t("hoje %1", as_) if dias == 0 else _t("amanhã %1", as_) if dias == 1 else
            _t("dia %1 %2", d.strftime("%d/%m"), as_))


# logos of the app (agentes/logos); "-symbolic" ones are painted in the colour of the text
LOGOS = {"agy": "antigravity", "local": "ollama", "livre": "ollama"}


def logo(b):
    for fim in ("", "-symbolic"):
        p = os.path.join(LIB, "logos", f"simba-ia-{LOGOS.get(b, b)}{fim}.svg")
        if os.path.exists(p):
            return p
    return ""


def local_devagar(app):
    """A spoken answer wants ~8 words a second or more; bigger models than that make the person wait."""
    L, m = M.ia_local, modelo("local", {}, app)
    tam = next((x["tamanho"] for x in L.instalados() if x["nome"] == m), 0) / 1e9
    return tam and L.velocidade(tam, L.hardware()) < 9


def lista(cfg, verificar=False):
    """Everything the picker shows, best first: ready, then what needs one step."""
    app = config_app()
    ids, vistos = [], set()
    for a in [*app["ordem"], "opencode", *M.AGENTES, "local"]:
        a = "local" if a in M.LOCAIS else a
        if a not in vistos and (a in M.AGENTES):
            vistos.add(a)
            ids.append(a)
    so_voz = cfg.get("PERMISSAO") == "voz"
    r = []
    for a in ids:
        re_, b = real(a, app), M.base(a)
        estado, msg = situacao(a, app, verificar)
        serve = not so_voz or motor_de(a) != "agente" or a == "local" or M.suporta_seguro(re_)
        r.append({
            "id": a, "nome": nome(a), "base": b, "sobre": _t(SOBRE.get(b, "")), "estado": estado, "msg": msg,
            "gratis": b in ("opencode", "nuvem"), "local": a == "local", "extra": a != b,
            "icone": logo(b), "motor": motor_de(a),
            "nosAgentes": re_ not in app["inativos"] and re_ in app["ordem"],
            "serve": serve, "instalando": M_instalando(a), "escolhido": cfg.get(chave(a), ""),
            "modelo": rotulo(a, modelo(a, cfg, app), app),
        })
    peso = {"pronto": 0, "esgotado": 1, "entrar": 2, "baixar": 3, "configurar": 4, "instalar": 5}
    r.sort(key=lambda x: peso[x["estado"]])
    return r


def M_instalando(a):
    """Is the app installing it right now? (the mark `agentes instalar` leaves)"""
    try:
        pid = int((M.ESTADO / f"instalando-{a}").read_text().strip() or 0)
        return bool(pid) and os.path.exists(f"/proc/{pid}")
    except (OSError, ValueError):
        return False


def rotulo(a, m, app=None):
    if not m:
        return _t("Automático")
    return bonito(M.rotulo_modelo(real(a, app), m))


def bonito(r):
    """"opencode/deepseek-v4.1-flash-free" -> "Deepseek V4.1 Flash"; "claude-opus-5-6" -> "Claude Opus 5.6" """
    if " " in r:
        return r
    r = re.sub(r"-free$", "", r.split("/")[-1])
    r = re.sub(r"(?<=-\d)-(?=\d\b)", ".", r)
    return " ".join(p if not p[:1].islower() else p.upper() if p in ("gpt", "glm", "vl") else p[0].upper() + p[1:]
                    for p in re.split(r"[-_\s]", r) if p)


def modelos(a, cfg, atualizar=False):
    """The picker of one AI: its models in the app, plus Draco's automatic choice."""
    app = config_app()
    r = real(a, app)
    b = M.base(a)
    do_app = M.modelo_escolhido(r, app)
    auto = {"claude": _t("Automático: Sonnet, rápido para conversar"),
            "opencode": _t("Automático: o melhor grátis do momento")}.get(b, _t("O mesmo do app Agentes de IA"))
    out = [{"id": "", "nome": auto, "tags": ["recomendado"]}]
    if b in ("claude", "opencode") and do_app:
        out.append({"id": "agentes", "nome": _t("O mesmo do app Agentes de IA (%1)", rotulo(a, do_app, app)), "tags": []})
    for o in M.modelos(r, atualizar=atualizar):
        if o.get("valor"):
            tags = [t for t, ok in (("grátis", b == "opencode" and gratis_daqui(o["valor"])),
                                    ("mais rápido", RAPIDO.search(o["valor"]))) if ok]
            out.append({"id": o["valor"], "nome": bonito(o.get("rotulo") or o["valor"]), "tags": tags})
    atual = cfg.get(chave(a), "")
    if atual and atual not in {o["id"] for o in out}:
        out.append({"id": atual, "nome": rotulo(a, atual, app), "tags": []})
    return {"modelos": out, "fonte": "", "erro": None, "atual": atual}


# ---------------------------------------------------------------- the limit is over

def limite(a, texto, ate=None, certeza=False):
    """If `texto` (what the AI answered) says the usage limit is over: note it for the app and for
    Draco, and return what to say. None = it is another error."""
    if not certeza and not M.detectar_limite(texto):
        return None
    r = real(a)
    antes, ate = M.esgotado_ate(r), ate or hora_do_texto(texto)
    M.marcar_esgotado(r, ate)
    volta = ate or antes
    if M.AGENTES.get(r, {}).get("gratis"):
        frase = _t("O limite das IAs gratuitas acabou por agora.")
    elif volta:
        frase = _t("O limite do %1 acabou e volta %2.", nome(a), quando(volta))
    else:
        frase = _t("O limite do %1 acabou por agora.", nome(a))
    return frase


def hora_do_texto(texto):
    """"... resets 3pm" -> when, in ISO; None if it doesn't say, or only the day."""
    m = re.search(r"resets?\s+(?:at\s+)?(\d{1,2})(?::(\d{2}))?\s*(am|pm)\b", texto, re.I)
    if not m:
        return None
    agora = datetime.datetime.now().astimezone()
    d = agora.replace(hour=int(m[1]) % 12 + (12 if m[3].lower() == "pm" else 0), minute=int(m[2] or 0), second=0, microsecond=0)
    return (d if d > agora else d + datetime.timedelta(days=1)).isoformat()


SIM = re.compile(r"\b(sim|quero|queria|pode|claro|troca[r]?|troque|muda[r]?|mude|ok|okay|bora|isso|aceito|abr[ae]|abrir|"
                 r"yes|sure|switch|change|open)\b", re.I)
NAO = re.compile(r"\b(n[ãa]o|agora n[ãa]o|depois|deixa|esquece|nada|no|nope|later)\b", re.I)
TROCAR = re.compile(r"\b(troc|mud|use\b|usar\b|switch|change)", re.I)
ASSUNTO = re.compile(r"\b(ia|i\.a\.|intelig[êe]ncia|modelo|agente|assistente|ai|model)\b", re.I)


def pedido_de_troca(texto, esperando, cfg):
    """What the person said about changing the AI: ("usar", id) | ("abrir", "") | ("nao", "") | None.
    esperando: Draco has just asked "do you want to change?"."""
    curto = len(texto.split()) <= (12 if esperando else 9)
    quer = TROCAR.search(texto)
    if not curto or not (esperando or quer):
        return None
    alvo = next((b for b, r in NOMES if re.search(r, texto, re.I)), None)
    if alvo and (quer or esperando):
        mesmos = [x for x in lista(cfg) if x["base"] == alvo or x["id"] == alvo]
        bom = next((x for x in mesmos if x["estado"] == "pronto" and x["serve"]), None)
        return ("usar", bom["id"]) if bom else ("abrir", "")
    if quer and ASSUNTO.search(texto):
        return "abrir", ""
    if not esperando:
        return None
    if NAO.search(texto) and not quer:
        return "nao", ""
    return ("abrir", "") if SIM.search(texto) else None
