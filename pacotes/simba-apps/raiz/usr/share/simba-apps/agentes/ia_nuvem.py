"""IA sem censura na nuvem, de graça: o mesmo Ollama da IA local, mas numa GPU do Kaggle.

O Kaggle dá ~30 h/semana de GPU (2× T4, 16 GB cada) para contas com telefone verificado.
ligar() envia um notebook privado que instala o Ollama, baixa o modelo do Hugging Face e
abre um túnel (trycloudflare.com) até um proxy que só aceita a senha gerada aqui. O
endereço sai no registro ao vivo do notebook, que só o dono lê. Parado por OCIOSO minutos
sem pedidos, o notebook se desliga sozinho para não gastar a cota.

Sem GTK, para servir à CLI `simba-ia-local --nuvem` e aos testes.
"""
import base64
import json
import os
from pathlib import Path
import re
import secrets
import time
import urllib.error
import urllib.request

import ia_local as L

API = "https://api.kaggle.com/v1"
ESTADO = L.ESTADO.parent / "nuvem"
ARQ_ESTADO = ESTADO / "servidor.json"
CACHE_REC = ESTADO / "recomendados.json"
CONFIG = L.HOME / ".config/agentes/nuvem.json"
SLUG = "simba-ia-sem-censura"
OCIOSO = 30          # minutos sem pedidos até desligar sozinho
TETO_GB = 22         # modelo + contexto precisam caber nos 2× 15 GB das T4

# A "máquina" do Kaggle, no formato de ia_local.hardware(), para recomendar modelos.
HW_KAGGLE = {"ram": 29.0, "ramLivre": 28.0, "cpu": "Kaggle", "nucleos": 4, "avx2": True,
             "gpus": [{"nome": "2× NVIDIA T4", "vram": 30.0, "marca": "nvidia", "cc": 7.5}],
             "gpu": {"nome": "2× NVIDIA T4", "vram": 30.0, "marca": "nvidia", "cc": 7.5},
             "cabe": 27.0, "banda": 18.0, "vramUtil": 27.0}


class ErroNuvem(Exception):
    pass


class ErroEspera(ErroNuvem):
    """A GPU pedida por outro processo não veio (pausada ou falhou lá): não é falha desta tentativa."""


# ── configuração e credenciais ───────────────────────────────────────────────
def config():
    try:
        c = json.loads(CONFIG.read_text())
    except (OSError, ValueError):
        c = {}
    if not c.get("senha"):
        c["senha"] = secrets.token_urlsafe(32)
        gravar_config(c)
    return c


def gravar_config(c):
    CONFIG.parent.mkdir(parents=True, exist_ok=True)
    tmp = CONFIG.with_suffix(".tmp")
    tmp.write_text(json.dumps(c, ensure_ascii=False, indent=1))
    os.chmod(tmp, 0o600)
    tmp.replace(CONFIG)


def _credenciais():
    """(cabeçalho Authorization, usuário) — token novo (~/.kaggle/access_token) ou kaggle.json."""
    usuario = config().get("usuario", "")
    tok = os.environ.get("KAGGLE_API_TOKEN", "")
    p = L.HOME / ".kaggle/access_token"
    if not tok and p.exists():
        tok = p.read_text().strip()
    if tok:
        return f"Bearer {tok}", usuario
    try:
        j = json.loads((L.HOME / ".kaggle/kaggle.json").read_text())
        b = base64.b64encode(f"{j['username']}:{j['key']}".encode()).decode()
        return f"Basic {b}", usuario or j["username"]
    except (OSError, ValueError, KeyError):
        return "", usuario


def configurado():
    auth, usuario = _credenciais()
    return bool(auth and usuario)


TOKEN_RE = re.compile(r"KGAT_[A-Za-z0-9_-]{16,}")
USUARIO_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_-]{1,39}$")


def ler_token(texto):
    """Token da API do Kaggle num texto colado (token novo KGAT_… ou o kaggle.json antigo)."""
    texto = (texto or "").strip()
    m = TOKEN_RE.search(texto)
    if m:
        return {"token": m.group(0)}
    try:
        j = json.loads(texto)
        if j.get("username") and j.get("key"):
            return {"usuario": j["username"], "kaggle_json": {"username": j["username"], "key": j["key"]}}
    except (ValueError, AttributeError):
        pass
    return {}


def salvar_credenciais(usuario, token="", kaggle_json=None):
    """Guarda a conta ligada pelo assistente (arquivos só do dono, 0600)."""
    usuario = (usuario or "").strip().lstrip("@")
    if not USUARIO_RE.match(usuario):
        raise ErroNuvem("Nome de usuário do Kaggle inválido.")
    pasta = L.HOME / ".kaggle"
    pasta.mkdir(mode=0o700, exist_ok=True)
    if token:
        arq, dado = pasta / "access_token", token.strip()
    elif kaggle_json:
        arq, dado = pasta / "kaggle.json", json.dumps(kaggle_json)
    else:
        arq, dado = None, ""
    if arq:
        tmp = arq.with_suffix(".tmp")
        fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        with os.fdopen(fd, "w") as f:
            f.write(dado)
        tmp.replace(arq)
    c = config()
    c["usuario"] = usuario
    if arq:
        c["arquivoSimba"] = str(arq)
    gravar_config(c)


def desconectar():
    """Desliga a GPU e esquece a conta (só apaga a chave que o assistente criou)."""
    try:
        desligar()
    except Exception:  # noqa: BLE001
        pass
    c = config()
    arq = c.pop("arquivoSimba", "")
    if arq and Path(arq).parent == L.HOME / ".kaggle":
        Path(arq).unlink(missing_ok=True)
    for k in ("usuario", "modelo"):
        c.pop(k, None)
    gravar_config(c)


def _auth_de(token="", kaggle_json=None):
    if token:
        return f"Bearer {token.strip()}"
    if kaggle_json:
        return "Basic " + base64.b64encode(f"{kaggle_json['username']}:{kaggle_json['key']}".encode()).decode()
    return ""


def validar(token="", kaggle_json=None):
    """Cota da semana usando a chave nova, sem gravar nada (para conferir antes de salvar)."""
    return cota(_auth_de(token, kaggle_json))


def _api(servico, metodo, corpo=None, timeout=30, auth=None):
    if not auth:
        auth, _ = _credenciais()
    if not auth:
        raise ErroNuvem("Conta do Kaggle não ligada. Abra “Sem censura na nuvem” na Central de agentes.")
    req = urllib.request.Request(f"{API}/{servico}/{metodo}", data=json.dumps(corpo or {}).encode(),
                                 headers={"Authorization": auth, "Content-Type": "application/json", **L.UA})
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            txt = r.read()
            return json.loads(txt) if txt.strip() else {}
    except urllib.error.HTTPError as e:
        try:
            msg = json.loads(e.read()).get("message") or str(e)
        except (ValueError, OSError):
            msg = str(e)
        if e.code in (401, 403):
            msg = ("O Kaggle recusou a conta (token vencido ou telefone não verificado). "
                   + ("" if msg.startswith("HTTP Error") else msg)).strip()
        raise ErroNuvem(msg) from e


def cota(auth=None):
    """Horas de GPU usadas e o total da semana."""
    r = _api("kernels.KernelsApiService", "GetAcceleratorQuotaStatistics", auth=auth, timeout=15)
    g = r.get("gpuQuota") or {}
    seg = lambda v: float(str(v or "0").rstrip("s") or 0)  # noqa: E731  ("12345.6s" no JSON do protobuf)
    return {"usadas": round(seg(g.get("timeUsed")) / 3600, 1), "total": round(seg(g.get("totalTimeAllowed")) / 3600, 1),
            "renova": r.get("quotaRefreshTime", "")}


# ── o notebook que roda no Kaggle ────────────────────────────────────────────
NOTEBOOK = r'''
# Simba OS: IA sem censura na GPU do Kaggle. Gerado pelo app Agentes; não precisa mexer.
import http.client, http.server, json, os, re, subprocess, sys, threading, time, urllib.request
SENHA, MODELO, OCIOSO, CONTEXTO = __SENHA__, __MODELO__, __OCIOSO__ * 60, __CONTEXTO__
ultimo = [time.time()]; ativos = [0]; usado = [False]
def log(*a): print(*a, flush=True)

log("SIMBA_ETAPA instalando o Ollama")
subprocess.run("(command -v zstd || apt-get install -y -qq zstd) >/dev/null 2>&1; "
               "curl -fsSL https://ollama.com/install.sh | sh >/dev/null 2>&1", shell=True)
os.makedirs("/tmp/ollama", exist_ok=True)
amb = dict(os.environ, OLLAMA_HOST="127.0.0.1:11434", OLLAMA_MODELS="/tmp/ollama", OLLAMA_KEEP_ALIVE="-1",
           OLLAMA_FLASH_ATTENTION="1", OLLAMA_KV_CACHE_TYPE="q8_0",
           OLLAMA_CONTEXT_LENGTH=str(CONTEXTO))
ollama = subprocess.Popen(["ollama", "serve"], env=amb, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
for _ in range(60):
    try:
        urllib.request.urlopen("http://127.0.0.1:11434/api/version", timeout=2); break
    except OSError: time.sleep(1)

def baixar(nome):
    log("SIMBA_ETAPA baixando", nome)
    req = urllib.request.Request("http://127.0.0.1:11434/api/pull", data=json.dumps({"model": nome}).encode())
    marca = -10
    with urllib.request.urlopen(req, timeout=7200) as r:
        for linha in r:
            ev = json.loads(linha)
            if ev.get("error"): raise RuntimeError(ev["error"])
            if ev.get("total"):
                pct = ev.get("completed", 0) * 100 // ev["total"]
                if pct >= marca + 10: marca = pct; log("SIMBA_PROGRESSO", pct)
baixar(MODELO)
log("SIMBA_ETAPA carregando o modelo na GPU")
urllib.request.urlopen(urllib.request.Request("http://127.0.0.1:11434/api/generate",
                       data=json.dumps({"model": MODELO, "prompt": "", "keep_alive": -1,
                                        "options": {"num_ctx": CONTEXTO}}).encode()), timeout=900).read()

def desligar(motivo):
    log("SIMBA_FIM", motivo)
    for p in (ollama, globals().get("tunel")):
        try: p and p.kill()
        except Exception: pass
    os._exit(0)

class Proxy(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, *a): pass
    def _resp(self, cod, corpo):
        b = json.dumps(corpo).encode()
        self.send_response(cod); self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)
    def _tratar(self):
        if self.headers.get("Authorization") != "Bearer " + SENHA:
            return self._resp(401, {"error": "senha errada"})
        corpo = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        if self.path == "/simba/estado":
            return self._resp(200, {"modelo": MODELO, "ocioso": int(time.time() - ultimo[0]), "ativos": ativos[0]})
        if self.path == "/simba/desligar":
            self._resp(200, {"ok": True}); threading.Timer(1, desligar, ["pedido"]).start(); return
        if not self.path.startswith("/api/"):
            return self._resp(404, {"error": "não encontrado"})
        ultimo[0] = time.time(); ativos[0] += 1; usado[0] = True
        try:
            c = http.client.HTTPConnection("127.0.0.1", 11434, timeout=3600)
            c.request(self.command, self.path, body=corpo or None, headers={"Content-Type": "application/json"})
            r = c.getresponse()
            self.send_response(r.status)
            self.send_header("Content-Type", r.getheader("Content-Type") or "application/json")
            self.send_header("Transfer-Encoding", "chunked"); self.end_headers()
            while True:
                bloco = r.readline() if "ndjson" in (r.getheader("Content-Type") or "") else r.read(65536)
                if not bloco: break
                self.wfile.write(b"%x\r\n%s\r\n" % (len(bloco), bloco)); self.wfile.flush()
                ultimo[0] = time.time()
            self.wfile.write(b"0\r\n\r\n")
        except (BrokenPipeError, ConnectionResetError):
            self.close_connection = True   # o app desistiu (Parar) no meio da resposta
        finally:
            ativos[0] -= 1; ultimo[0] = time.time()
    do_GET = do_POST = do_DELETE = _tratar

srv = http.server.ThreadingHTTPServer(("127.0.0.1", 8000), Proxy)
threading.Thread(target=srv.serve_forever, daemon=True).start()

log("SIMBA_ETAPA abrindo o túnel")
subprocess.run("curl -fsSL -o /tmp/cloudflared https://github.com/cloudflare/cloudflared/releases/latest/download/"
               "cloudflared-linux-amd64 && chmod +x /tmp/cloudflared", shell=True)
tunel = subprocess.Popen(["/tmp/cloudflared", "tunnel", "--no-autoupdate", "--url", "http://127.0.0.1:8000"],
                         stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
def ler_tunel():
    for linha in tunel.stdout:
        m = re.search(r"https://[a-z0-9-]+\.trycloudflare\.com", linha)
        if m: log("SIMBA_URL", m.group(0))
    desligar("túnel caiu")
threading.Thread(target=ler_tunel, daemon=True).start()

ultimo[0] = time.time()
while True:
    time.sleep(30)
    # ninguém chegou a usar (o app desistiu ou pausou durante a espera): 10 min bastam
    limite = OCIOSO if usado[0] else min(OCIOSO, 600)
    if ativos[0] == 0 and time.time() - ultimo[0] > limite:
        desligar("ocioso")
'''


def script(modelo, senha, ocioso=OCIOSO, contexto=None):
    # mesmo contexto que o chat pede (senão o 1º pedido recarrega o modelo e passa dos 100 s do túnel)
    contexto = int(contexto or L.config().get("contexto") or 16384)
    return (NOTEBOOK.replace("__CONTEXTO__", str(contexto)).replace("__SENHA__", json.dumps(senha)).replace("__MODELO__", json.dumps(modelo))
            .replace("__OCIOSO__", str(int(ocioso))))


# ── estado do servidor ───────────────────────────────────────────────────────
def _ler_estado():
    try:
        return json.loads(ARQ_ESTADO.read_text())
    except (OSError, ValueError):
        return {}


def _gravar_estado(d):
    ESTADO.mkdir(parents=True, exist_ok=True)
    # troca atômica: quem lê no meio da escrita veria "sem pedido" e desistiria de esperar
    tmp = ARQ_ESTADO.with_suffix(f".{os.getpid()}.tmp")
    tmp.write_text(json.dumps(d, ensure_ascii=False))
    tmp.replace(ARQ_ESTADO)


def _servidor(url, caminho, timeout=8):
    req = urllib.request.Request(url + caminho, data=b"{}",
                                 headers={"Authorization": f"Bearer {config()['senha']}", **L.UA})
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.load(r)


def estado():
    """{"ligado", "ligando", "url", "modelo", "ocioso"} — confere no próprio servidor.
    Ligando, traz também "etapa" e "pct"; se a última tentativa falhou, "erro"."""
    e = _ler_estado()
    if e.get("url"):
        try:
            info = _servidor(e["url"], "/simba/estado")
            return {"ligado": True, "ligando": False, "url": e["url"], "ocioso": info.get("ocioso", 0),
                    "modelo": info.get("modelo", e.get("modelo", ""))}
        except (OSError, ValueError):
            # o túnel morreu (desligou sozinho por ociosidade): esquece, para não esperar de novo
            if time.time() - float(e.get("desde") or 0) > 300:
                _gravar_estado({"modelo": e.get("modelo", "")})
    ligando = bool(e.get("pedido")) and not e.get("url") and time.time() - float(e["pedido"]) < 1500 \
        and _ligando_vivo(e)
    return {"ligado": False, "ligando": ligando, "url": "", "modelo": e.get("modelo", ""),
            "etapa": e.get("etapa", "") if ligando else "", "pct": e.get("pct") if ligando else None,
            "erro": "" if ligando else e.get("erro", "")}


def _ligando_vivo(e):
    """O processo que pediu a GPU ainda espera por ela? (senão o "ligando" é resto de uma falha)"""
    try:
        os.kill(int(e.get("pid") or 0), 0)
        return bool(e.get("pid"))
    except (OSError, ValueError):
        return False


def status_kernel():
    _, usuario = _credenciais()
    r = _api("kernels.KernelsApiService", "GetKernelSessionStatus", {"userName": usuario, "kernelSlug": SLUG})
    return str(r.get("status") or "").lower()   # "running", "queued", "complete", "error"…


def _logs():
    """Linhas do registro ao vivo do notebook (eventos SSE)."""
    auth, usuario = _credenciais()
    req = urllib.request.Request(f"{API}/kernels/logs/stream/{usuario}/{SLUG}",
                                 headers={"Authorization": auth, "Accept": "text/event-stream, */*", **L.UA})
    with urllib.request.urlopen(req, timeout=120) as r:
        if "event-stream" not in (r.headers.get("Content-Type") or ""):
            for ev in json.loads(r.read() or b"[]"):
                yield str(ev.get("data", "")).strip()
            return
        for linha in r:
            linha = linha.decode(errors="replace").strip()
            if not linha.startswith("data:"):
                continue
            dado = linha[5:].strip()
            if dado == "END_OF_LOG":
                return
            try:
                yield str(json.loads(dado).get("data", "")).strip()
            except ValueError:
                yield dado


def modelo_padrao():
    """O melhor modelo sem censura que cabe nas T4 (ao vivo do Hugging Face, cache de 24 h)."""
    c = config()
    if c.get("modelo"):
        return c["modelo"]
    for d in recomendados().get("livre") or []:
        nome = next((a["nome"] for a in d["arquivos"] if a["quant"] == d["indicado"]), "")
        if nome:
            return nome
    raise ErroNuvem("Não achei um modelo sem censura no Hugging Face agora. Tente de novo em instantes.")


def recomendados(forcar=False):
    """Recomendações para a GPU da nuvem, só com o que cabe (TETO_GB)."""
    r = L.recomendados(forcar=forcar, hw=HW_KAGGLE, cache=CACHE_REC)
    for tipo in ("livre", "geral"):
        ok = []
        for d in r.get(tipo) or []:
            arqs = [a for a in d["arquivos"] if a["tamanho"] / 1e9 <= TETO_GB and a["nota"] != "dividido"]
            if arqs:
                ind = d["indicado"] if any(a["quant"] == d["indicado"] for a in arqs) else L.indicar(arqs)
                if ind:
                    ok.append(dict(d, arquivos=arqs, indicado=ind))
        r[tipo] = ok
    return r


def ligar(modelo="", avisar=lambda etapa, pct=None: None, esperar=1500):
    """Liga (ou reaproveita) o servidor na nuvem e devolve {"url", "modelo"}. A etapa e a falha ficam
    no estado, para o painel e a barra do chat mostrarem (quem liga pode ser outro processo)."""
    def avisar_e_guardar(etapa, pct=None):
        avisar(etapa, pct)
        e = _ler_estado()
        if e.get("pid") == os.getpid() and e.get("pedido") and not e.get("pausado") \
                and (e.get("etapa"), e.get("pct")) != (etapa, pct):
            _gravar_estado(dict(e, etapa=etapa, pct=pct))
    try:
        return _ligar(modelo, avisar_e_guardar, esperar)
    except (ErroNuvem, OSError) as ex:
        e = _ler_estado()
        if not isinstance(ex, ErroEspera) and not e.get("url") and not e.get("pausado"):
            _gravar_estado({"modelo": e.get("modelo", ""),
                            "erro": str(ex) if isinstance(ex, ErroNuvem) else
                            "Sem conexão com o Kaggle. Verifique a internet."})
        raise


def _ligar(modelo, avisar, esperar):
    e = estado()
    if e.get("ligando"):
        # outra janela/processo já pediu a GPU: espera por ela em vez de pedir outra
        avisar("A GPU já está ligando…")
        fim = time.time() + esperar
        while time.time() < fim:
            time.sleep(3)
            bruto = _ler_estado()
            if bruto.get("url"):
                break
            if not bruto.get("pedido") or bruto.get("pausado") or not _ligando_vivo(bruto):
                raise ErroEspera("A GPU da nuvem foi pausada ou não ligou. Tente de novo.")
        for _ in range(40):
            e = estado()
            if e["ligado"]:
                return e
            time.sleep(3)
        raise ErroNuvem("A GPU da nuvem demorou demais para ficar pronta.")
    modelo = modelo or modelo_padrao()
    if e["ligado"] and (e["modelo"] == modelo or not modelo):
        return e
    if e["ligado"]:
        desligar()
    if not configurado():
        raise ErroNuvem("Conta do Kaggle não ligada. Abra “Sem censura na nuvem” na Central de agentes.")
    _gravar_estado({"modelo": modelo, "pedido": time.time(), "pid": os.getpid()})
    avisar("Pedindo uma GPU grátis ao Kaggle…")
    r = _api("kernels.KernelsApiService", "SaveKernel", {
        "slug": f"{_credenciais()[1]}/{SLUG}", "newTitle": SLUG, "text": script(modelo, config()["senha"]),
        "language": "python", "kernelType": "script", "isPrivate": True, "enableGpu": True,
        "enableInternet": True, "machineShape": "NvidiaTeslaT4", "sessionTimeoutSeconds": 12 * 3600})
    if r.get("error") or r.get("errors"):
        raise ErroNuvem(_traduzir(r.get("error") or "; ".join(map(str, r["errors"]))))
    if not r.get("versionNumber"):
        # sem versão nova o notebook não roda: antes ficava "na fila" até desistir (25 min)
        raise ErroNuvem("O Kaggle não aceitou ligar o notebook agora. Tente de novo em instantes "
                        f"ou veja em kaggle.com/code (“{SLUG}”).")
    _gravar_estado({"modelo": modelo, "pedido": time.time(), "pid": os.getpid()})
    fim = time.time() + esperar
    url, vistas = "", 0
    while time.time() < fim:
        st = ""
        try:
            st = status_kernel()
        except ErroNuvem:
            pass
        if _ler_estado().get("pausado"):
            raise ErroNuvem("GPU da nuvem pausada.")
        if "error" in st or "cancel" in st or ("complete" in st and time.time() - _ler_estado().get("pedido", 0) > 60):
            raise ErroNuvem("O notebook do Kaggle parou antes de ficar pronto. Veja em kaggle.com/code "
                            f"(“{SLUG}”) ou tente de novo.")
        if "running" not in st:
            minutos = int((time.time() - (fim - esperar)) // 60)
            avisar("Esperando uma GPU livre no Kaggle (fila)…" + (f" {minutos} min" if minutos else ""))
            time.sleep(5)
            continue
        try:
            for n, linha in enumerate(_logs()):
                if n < vistas:
                    continue      # o registro recomeça do início a cada reconexão
                vistas = n + 1
                if linha.startswith("SIMBA_ETAPA"):
                    etapa = linha.split(" ", 1)[1].strip()
                    avisar(etapa[:1].upper() + etapa[1:] + "…")
                elif linha.startswith("SIMBA_PROGRESSO"):
                    avisar("Baixando o modelo na nuvem…", int(linha.split()[1]))
                elif linha.startswith("SIMBA_URL"):
                    url = linha.split()[1]
                    break
                elif linha.startswith("SIMBA_FIM"):
                    raise ErroNuvem("O servidor da nuvem se desligou: " + linha[10:])
                elif re.search(r"Traceback|Error:", linha):
                    avisar("Problema no notebook: " + linha[:160])
        except (OSError, ValueError):
            time.sleep(3)
        if url:
            break
    if not url:
        raise ErroNuvem("A GPU da nuvem demorou demais para ficar pronta.")
    _gravar_estado({"modelo": modelo, "url": url, "desde": time.time()})
    # o endereço do túnel leva alguns segundos para valer no DNS
    for _ in range(40):
        if estado()["ligado"]:
            break
        time.sleep(3)
    return {"url": url, "modelo": modelo, "ligado": True}


def desligar():
    """Pausa: desliga o notebook (para de gastar a cota). A próxima mensagem liga de novo."""
    e = _ler_estado()
    ok = False
    if e.get("url"):
        try:
            _servidor(e["url"], "/simba/desligar")
            ok = True
        except (OSError, ValueError):
            pass
    elif e.get("pedido"):
        # ainda ligando: avisa quem espera e para o processo que pediu
        _gravar_estado(dict(e, pausado=True))
        try:
            os.kill(int(e.get("pid") or 0), 15)
        except (OSError, ValueError):
            pass
        ok = True
    _gravar_estado({"modelo": e.get("modelo", "")})
    return ok


def _traduzir(msg):
    m = str(msg)
    if re.search(r"phone|verif", m, re.I):
        return "O Kaggle só libera GPU e internet com o telefone verificado: kaggle.com/settings → Phone verification."
    if re.search(r"quota|limit", m, re.I):
        return "A cota grátis de GPU desta semana acabou. Ela renova toda semana."
    return m


def opcoes_modelo():
    """Para o seletor do chat: o escolhido + as recomendações guardadas (sem consultar a rede)."""
    ops, vistos = [], set()
    escolhido = config().get("modelo", "")
    try:
        rec = json.loads(CACHE_REC.read_text()).get("livre") or []
    except (OSError, ValueError):
        rec = []
    nomes = ([escolhido] if escolhido else []) + [
        next((a["nome"] for a in d["arquivos"] if a["quant"] == d["indicado"] and a["tamanho"] / 1e9 <= TETO_GB), "")
        for d in rec]
    for n in nomes:
        if n and n not in vistos:
            vistos.add(n)
            ops.append({"valor": n, "rotulo": L.rotulo(n), "detalhe": "sem censura · GPU da nuvem"})
    return ops


def usar():
    """Aponta o ia_local para o servidor da nuvem (para a CLI)."""
    e = _ler_estado()
    L.OLLAMA = e["url"].rstrip("/")
    L.TOKEN = config()["senha"]
    return e.get("modelo", "")
