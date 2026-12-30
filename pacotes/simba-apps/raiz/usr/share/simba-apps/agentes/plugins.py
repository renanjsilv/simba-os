"""Plugins dos Agentes: serviços de fora que o chat e os agentes passam a usar.

Por enquanto um só, o Higgsfield (vídeos e imagens por IA). Usa o programa oficial (`higgsfield`,
github.com/higgsfield-ai/cli) com o login da própria pessoa: nada de chave de API, e o gasto sai
dos créditos do plano dela. Aqui não há interface: a tela é plugins_ui.py e o comando dos agentes
é o simba-plugins.
"""
import contextlib
import datetime
import fcntl
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import tarfile
import tempfile
import threading
import time
import urllib.error
import urllib.request

HOME = Path.home()
BASE = HOME / ".local/share/agentes/plugins"
CONFIG = HOME / ".config/agentes/plugins.json"


class Erro(Exception):
    """Mensagem pronta para a pessoa. `tipo` diz o que fazer: login, espaco, creditos, rede…"""

    def __init__(self, texto, tipo="outro", detalhe=""):
        super().__init__(texto)
        self.tipo, self.detalhe = tipo, detalhe


# ── arquivos ─────────────────────────────────────────────────────────────────
def _ler(arq, padrao):
    try:
        d = json.loads(arq.read_text())
        return d if isinstance(d, type(padrao)) else padrao
    except (OSError, ValueError):
        return padrao


def _gravar(arq, dados):
    arq.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    tmp = arq.with_name(f"{arq.name}.{os.getpid()}.{threading.get_ident()}.tmp")
    tmp.write_text(json.dumps(dados, ensure_ascii=False, indent=1))
    tmp.replace(arq)


@contextlib.contextmanager
def _trava(arq):
    """O app e o simba-plugins mexem nos mesmos arquivos ao mesmo tempo."""
    arq.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
    with open(arq, "a") as f:
        fcntl.flock(f, fcntl.LOCK_EX)
        yield


def _baixar(url, limite=60 * 1024 * 1024, espera=30):
    req = urllib.request.Request(url, headers={"User-Agent": "simba-agentes"})
    with urllib.request.urlopen(req, timeout=espera) as r:
        dados = r.read(limite + 1)
    if len(dados) > limite:
        raise Erro("O arquivo é grande demais.", "rede")
    return dados


# ── modelos de vídeo da tela ─────────────────────────────────────────────────
# Só os que valem a pena para quem está começando; os agentes usam o catálogo inteiro.
# `extra(com_imagem)`: parâmetros que mudam conforme há ou não uma imagem de partida.
MODELOS = [
    {"id": "seedance_2_5", "nome": "Seedance 2.5", "sobre": "Melhor qualidade geral. Bom para quase tudo.",
     "duracao": [5, 10, 15, 30], "formato": ["16:9", "9:16", "1:1"], "resolucao": ["720p", "1080p"],
     "extra": lambda img: ["--mode", "omni_reference" if img else "t2v"]},
    {"id": "kling3_0_turbo", "nome": "Kling 3.0 Turbo", "sobre": "Mais rápido e econômico. Bom para testar ideias.",
     "duracao": [5, 10], "formato": ["16:9", "9:16", "1:1"], "resolucao": ["720p", "1080p"]},
    {"id": "veo3_1", "nome": "Google Veo 3.1", "sobre": "Muito realista, com cara de cinema.",
     "duracao": [4, 6, 8], "formato": ["16:9", "9:16"], "resolucao": []},
    {"id": "seedance_2_0", "nome": "Seedance 2.0", "sobre": "O que chega a 4K.",
     "duracao": [5, 10], "formato": ["16:9", "9:16", "1:1"], "resolucao": ["720p", "1080p", "4k"]},
]


def modelo(ident):
    return next((m for m in MODELOS if m["id"] == ident), None)


def _dentro(d, *chaves):
    """O primeiro valor com um destes nomes, no próprio objeto ou um nível abaixo."""
    if isinstance(d, list):
        d = d[0] if d else {}
    if not isinstance(d, dict):
        return None
    for k in chaves:
        if d.get(k) not in (None, ""):
            return d[k]
    for v in d.values():
        if isinstance(v, dict):
            for k in chaves:
                if v.get(k) not in (None, ""):
                    return v[k]
    return None


def _lista(d, *nomes):
    if isinstance(d, dict):
        d = next((d[k] for k in (*nomes, "items", "data") if isinstance(d.get(k), list)), [d] if d.get("id") else [])
    return d if isinstance(d, list) else []


def explicar(texto):
    """Erro do programa (em inglês) → Erro em linguagem comum."""
    t = re.sub(r"\x1b\[[0-9;]*m", "", str(texto or "")).strip()
    b = t.lower().replace("_", " ")
    regras = [
        (r"session expired|not authenticated|auth login|stored credentials|invalid.?token|http 401", "login",
         "O login do Higgsfield venceu. Entre de novo na conta."),
        (r"no workspace selected|workspace set", "espaco", "Falta escolher o espaço de trabalho do Higgsfield."),
        (r"minimum .*plan required", "plano",
         "O plano gratuito do Higgsfield não cria vídeos por aqui. É preciso o plano Basic ou um maior."),
        (r"insufficient|not enough|out of credits|no credits|http 402|payment required|top.?up", "creditos",
         "Os créditos do Higgsfield não são suficientes para este pedido."),
        (r"upgrade|requires? .*plan|subscription|http 403", "plano", "O seu plano do Higgsfield não inclui este pedido."),
        (r"nsfw|ip.detected|content policy|moderat|flagged", "conteudo",
         "O Higgsfield recusou este conteúdo. Mude a descrição ou a imagem e tente de novo."),
        (r"http 429|too many requests|rate limit", "espera", "Muitos pedidos seguidos. Espere um minuto e tente de novo."),
        (r"captcha|datadome|cloudflare", "espera", "O site do Higgsfield bloqueou por um momento. Tente de novo em 30 segundos."),
        (r"no response received|dial tcp|no such host|timeout|connection|http 5\d\d", "rede",
         "Não deu para falar com o Higgsfield. Confira a internet e tente de novo."),
        (r"unknown params|invalid values|missing required|unknown model", "pedido",
         "O Higgsfield não aceitou uma das opções escolhidas."),
    ]
    for padrao, tipo, msg in regras:
        if re.search(padrao, b):
            return Erro(msg, tipo, t[:400])
    return Erro("O Higgsfield não conseguiu concluir o pedido.", "outro", t[:400])


class Plugin:
    """O que todo plugin tem: ligado ou não nos agentes, conectado ou não, e as instruções deles."""
    id = nome = instrucao = lembrete = ""

    # ── ligado nos agentes ───────────────────────────────────────────────────
    def _lembrar(self, **k):
        with _trava(CONFIG.with_suffix(".trava")):
            cfg = _ler(CONFIG, {})
            novo = dict(cfg.get(self.id) or {}, **k)
            if novo != cfg.get(self.id):
                _gravar(CONFIG, dict(cfg, **{self.id: novo}))

    def _lembrado(self):
        return _ler(CONFIG, {}).get(self.id) or {}

    def ligado(self):
        return bool(self._lembrado().get("ligado", True))

    def disponivel(self):
        """Pronto para os agentes, sem consultar a internet."""
        return self.instalado() and self.ligado() and bool(self._lembrado().get("conectado"))

    def instalado(self):
        return True

    def ligar(self, sim):
        self._lembrar(ligado=bool(sim))

    def esquecer_tudo(self):
        with _trava(CONFIG.with_suffix(".trava")):
            cfg = _ler(CONFIG, {})
            cfg.pop(self.id, None)
            _gravar(CONFIG, cfg)


class Higgsfield(Plugin):
    id = "higgsfield"
    nome = "Higgsfield"
    PASTA = BASE / "higgsfield"
    PROGRAMA = PASTA / "higgsfield"
    TRABALHOS = PASTA / "trabalhos.json"
    REPO = "https://github.com/higgsfield-ai/cli"
    SITE = "https://higgsfield.ai"
    PRECOS = "https://higgsfield.ai/pricing"
    SKILLS_REPO = "higgsfield-ai/skills"
    SKILL = "higgsfield-generate"
    FIM = ("completed", "failed", "nsfw", "canceled", "cancelled", "ip_detected")

    # ── programa ─────────────────────────────────────────────────────────────
    def instalado(self):
        return os.access(self.PROGRAMA, os.X_OK)

    def versao(self):
        return _ler(self.PASTA / "versao.json", {}).get("versao", "")

    def versao_nova(self):
        """Número da versão mais recente (pelo redirecionamento, que não tem limite de consultas)."""
        req = urllib.request.Request(f"{self.REPO}/releases/latest", method="HEAD", headers={"User-Agent": "simba-agentes"})
        with urllib.request.urlopen(req, timeout=20) as r:
            m = re.search(r"/tag/v(\d+(?:\.\d+)+)$", r.geturl())
        if not m:
            raise Erro("Não deu para descobrir a versão do Higgsfield.", "rede")
        return m.group(1)

    def instalar(self, avisar=lambda _t: None):
        """Baixa o programa oficial, confere a assinatura do arquivo e guarda na pasta da pessoa."""
        arq = {"x86_64": "amd64", "aarch64": "arm64"}.get(platform.machine())
        if not arq:
            raise Erro("O Higgsfield não tem programa para este tipo de computador.")
        try:
            avisar("Procurando a versão mais recente…")
            v = self.versao_nova()
            nome = f"hf_{v}_linux_{arq}.tar.gz"
            base = f"{self.REPO}/releases/download/v{v}/"
            avisar("Baixando o programa oficial…")
            somas = _baixar(base + "checksums.txt", 100_000).decode()
            pacote = _baixar(base + nome)
        except (urllib.error.URLError, OSError) as e:
            raise Erro("Não deu para baixar o Higgsfield. Confira a internet e tente de novo.", "rede", str(e)) from e
        avisar("Conferindo o arquivo…")
        certa = next((li.split()[0] for li in somas.splitlines() if li.split()[1:] in ([nome], ["*" + nome])), None)
        if not certa or hashlib.sha256(pacote).hexdigest() != certa:
            raise Erro("O arquivo baixado não confere com o original. Nada foi instalado; tente de novo.", "rede")
        self.PASTA.mkdir(parents=True, exist_ok=True, mode=0o700)
        with tarfile.open(fileobj=io.BytesIO(pacote), mode="r:gz") as t:
            membro = next((m for m in t.getmembers() if m.isfile() and os.path.basename(m.name) in ("hf", "higgsfield")), None)
            if membro is None:
                raise Erro("O pacote do Higgsfield mudou de formato. Atualize o Simba OS e tente de novo.")
            dados = t.extractfile(membro).read()
        fd, tmp = tempfile.mkstemp(dir=self.PASTA)
        with os.fdopen(fd, "wb") as f:
            f.write(dados)
        os.chmod(tmp, 0o755)
        os.replace(tmp, self.PROGRAMA)
        _gravar(self.PASTA / "versao.json", {"versao": v})
        self._atalho(True)
        return v

    def _atalho(self, criar):
        """~/.local/bin/higgsfield, para os agentes acharem. Nunca por cima de um que não é nosso."""
        a = HOME / ".local/bin/higgsfield"
        nosso = a.is_symlink() and os.readlink(a) == str(self.PROGRAMA)
        if criar and not nosso and not a.exists() and not a.is_symlink():
            a.parent.mkdir(parents=True, exist_ok=True)
            a.symlink_to(self.PROGRAMA)
        elif not criar and nosso:
            a.unlink()

    def ambiente(self):
        env = dict(os.environ, HIGGSFIELD_DISABLE_TELEMETRY="1", HIGGSFIELD_NO_UPDATE_CHECK="1", NO_COLOR="1")
        for k in ("SIMBA_CHAT", "SIMBA_NAVEGADOR"):
            env.pop(k, None)
        return env

    def rodar(self, *args, espera=60):
        """Roda o programa com --json e devolve a resposta já lida."""
        if not self.instalado():
            raise Erro("O Higgsfield ainda não está instalado.", "instalar")
        try:
            r = subprocess.run([str(self.PROGRAMA), *args, "--json"], stdin=subprocess.DEVNULL, capture_output=True,
                               text=True, timeout=espera, env=self.ambiente(), cwd=str(HOME))
        except subprocess.TimeoutExpired as e:
            raise Erro("O Higgsfield demorou demais para responder. Tente de novo.", "rede") from e
        except OSError as e:
            raise Erro("O programa do Higgsfield não abriu. Instale de novo.", "instalar", str(e)) from e
        if r.returncode:
            raise explicar(r.stderr or r.stdout)
        try:
            return json.loads(r.stdout or "null")
        except ValueError:
            return r.stdout.strip()

    # ── conta ────────────────────────────────────────────────────────────────
    def comando_login(self):
        return [str(self.PROGRAMA), "auth", "login"]

    def espacos(self):
        return [{"id": str(e["id"]), "nome": e.get("name") or e.get("display_name") or "",
                 "plano": e.get("plan_type") or "", "creditos": e.get("credits")}
                for e in _lista(self.rodar("workspace", "list"), "workspaces") if isinstance(e, dict) and e.get("id")]

    def escolher_espaco(self, ident):
        self.rodar("workspace", "set", ident)

    def conta(self):
        """{"email", "plano", "creditos"}. Se só houver um espaço de trabalho, escolhe sozinho."""
        try:
            d = self.rodar("account", "status")
        except Erro as e:
            if e.tipo != "espaco":
                raise
            todos = self.espacos()
            if len(todos) != 1:
                raise
            self.escolher_espaco(todos[0]["id"])
            d = self.rodar("account", "status")
        cred = _dentro(d, "credits", "credits_exact", "balance", "available_credits")
        try:
            cred = float(cred)
        except (TypeError, ValueError):
            cred = None
        return {"email": str(_dentro(d, "email") or ""), "creditos": cred,
                "plano": str(_dentro(d, "subscription_plan_type", "plan_type", "plan") or "")}

    def estado(self):
        """Onde a pessoa está: instalar → entrar → espaco → pronto (ou erro, sem mudar de etapa)."""
        if not self.instalado():
            return {"etapa": "instalar"}
        try:
            c = self.conta()
        except Erro as e:
            if e.tipo == "login":
                self._lembrar(conectado=False)
                return {"etapa": "entrar"}
            if e.tipo == "espaco":
                return {"etapa": "espaco"}
            return {"etapa": "erro", "erro": str(e), "tipo": e.tipo, "detalhe": e.detalhe}
        self._lembrar(conectado=True)
        return {"etapa": "pronto", "conta": c}

    def sair(self):
        try:
            self.rodar("auth", "logout")
        finally:
            self._lembrar(conectado=False)

    # ── ligado nos agentes ───────────────────────────────────────────────────
    def ligar(self, sim):
        import skills
        self._lembrar(ligado=bool(sim))
        if (skills.BASE / self.SKILL / "SKILL.md").exists():
            (skills.ligar if sim else skills.desligar)(self.SKILL)

    def instalar_skill(self):
        """O guia oficial do Higgsfield para os agentes; sem ele o plugin também funciona."""
        import skills
        if not (skills.BASE / self.SKILL / "SKILL.md").exists():
            skills.instalar(self.SKILLS_REPO, self.SKILL)

    def remover(self):
        """Tira o programa, o login e a skill. Os vídeos ficam na pasta da pessoa."""
        import skills
        if self.instalado():
            try:
                self.sair()
            except Erro:
                pass
        if self.SKILL in skills._registro():
            skills.remover(self.SKILL)
        self._atalho(False)
        shutil.rmtree(self.PASTA, ignore_errors=True)
        self.esquecer_tudo()

    # ── criar ────────────────────────────────────────────────────────────────
    def _opcoes(self, ident, prompt, duracao=None, formato=None, resolucao=None, imagem=None):
        m = modelo(ident)
        args = [ident, "--prompt", prompt]
        for nome, valor in (("--duration", duracao), ("--aspect_ratio", formato), ("--resolution", resolucao)):
            if valor:
                args += [nome, str(valor)]
        if m and m.get("extra"):
            args += m["extra"](bool(imagem))
        if imagem:
            args += ["--start-image", str(imagem)]
        return args

    def custo(self, ident, prompt, **op):
        """Créditos que o pedido vai gastar; None se o Higgsfield não informar.
        Vai sem a imagem: ela não muda o preço e seria enviada a cada mudança."""
        op.pop("imagem", None)
        d = self.rodar("generate", "cost", *self._opcoes(ident, prompt, **op))
        v = d if isinstance(d, (int, float, str)) else _dentro(d, "credits_exact", "credits", "cost", "total")
        m = re.search(r"\d+(?:\.\d+)?", str(v if v is not None else ""))
        return float(m.group()) if m else None

    def criar(self, ident, prompt, origem="app", **op):
        """Manda criar e guarda o pedido: se o app fechar, o vídeo não se perde."""
        d = self.rodar("generate", "create", *self._opcoes(ident, prompt, **op), espera=300)
        d = d[0] if isinstance(d, list) and d else d
        jid = d if isinstance(d, str) else _dentro(d, "id", "job_id")
        if not jid and isinstance(d, dict) and d.get("job_ids"):
            jid = d["job_ids"][0]
        if not jid or not re.fullmatch(r"[\w-]{6,80}", str(jid)):
            raise Erro("O Higgsfield aceitou o pedido, mas não disse o número dele. Veja o vídeo no site.",
                       "outro", json.dumps(d)[:400])
        t = {"id": str(jid), "modelo": ident, "prompt": prompt, "status": "queued", "criado": time.time(),
             "origem": origem, **{k: v for k, v in op.items() if v and k != "imagem"}}
        self._mudar(str(jid), t)
        return t

    # ── pedidos em andamento e prontos ───────────────────────────────────────
    def trabalhos(self):
        return sorted(_ler(self.TRABALHOS, {}).values(), key=lambda t: -t.get("criado", 0))

    def pendentes(self):
        return [t for t in self.trabalhos() if t.get("status") not in self.FIM or
                (t.get("status") == "completed" and not t.get("arquivo") and not t.get("erro"))]

    def _mudar(self, jid, novo):
        with _trava(self.PASTA / "trabalhos.trava"):
            todos = _ler(self.TRABALHOS, {})
            if novo is None:
                todos.pop(jid, None)
            else:
                todos[jid] = dict(todos.get(jid) or {}, **novo)
            _gravar(self.TRABALHOS, todos)
            return todos.get(jid)

    def esquecer(self, jid):
        self._mudar(jid, None)

    @staticmethod
    def pasta_videos():
        try:
            p = subprocess.run(["xdg-user-dir", "VIDEOS"], capture_output=True, text=True, timeout=5).stdout.strip()
        except (OSError, subprocess.SubprocessError):
            p = ""
        p = Path(p) if p and Path(p) != HOME else HOME / "Videos"
        return p / "Higgsfield"

    def acompanhar(self, jid):
        """Uma consulta ao pedido; se ficou pronto, baixa. Devolve o pedido atualizado."""
        d = self.rodar("generate", "get", jid)
        st = str(_dentro(d, "status", "job_status") or "in_progress").lower()
        novo = {"status": st}
        if st == "completed":
            url = _dentro(d, "result_url", "video_url", "url", "min_result_url")
            if not url:
                novo["erro"] = "O vídeo ficou pronto, mas o Higgsfield não mandou o endereço. Veja no site."
            else:
                self._mudar(jid, novo)
                return self._trazer(jid, str(url))
        elif st in ("nsfw", "ip_detected"):
            novo["erro"] = "O Higgsfield recusou este conteúdo. Mude a descrição ou a imagem e tente de novo."
        elif st in self.FIM:
            novo["erro"] = str(_dentro(d, "error", "message") or "O Higgsfield não conseguiu criar este vídeo.")[:300]
        return self._mudar(jid, novo)

    def _trazer(self, jid, url):
        if not url.startswith("https://"):
            return self._mudar(jid, {"erro": "O endereço do vídeo não é seguro. Veja no site."})
        with _trava(self.PASTA / f"baixar-{jid}.trava"):
            t = _ler(self.TRABALHOS, {}).get(jid) or {}
            if t.get("arquivo"):        # o app e o comando do agente acompanham o mesmo pedido
                return t
            ext = Path(url.split("?")[0]).suffix.lower()
            ext = ext if re.fullmatch(r"\.(mp4|webm|mov|png|jpe?g|webp|gif|mp3|wav)", ext) else ".mp4"
            slug = re.sub(r"[^\w]+", "-", t.get("prompt", ""))[:40].strip("-").lower() or "video"
            pasta = self.pasta_videos()
            pasta.mkdir(parents=True, exist_ok=True)
            quando = datetime.datetime.fromtimestamp(t.get("criado") or time.time())
            destino = pasta / f"{quando:%Y-%m-%d %H%M} {slug} {jid[:6]}{ext}"
            parte = destino.with_name("." + destino.name + ".parte")
            try:
                req = urllib.request.Request(url, headers={"User-Agent": "simba-agentes"})
                with urllib.request.urlopen(req, timeout=60) as r, open(parte, "wb") as f:
                    shutil.copyfileobj(r, f, 1 << 20)
                    tam = r.headers.get("Content-Length")
                if tam and parte.stat().st_size != int(tam):
                    raise OSError("download incompleto")
                parte.replace(destino)
            except (urllib.error.URLError, OSError) as e:
                parte.unlink(missing_ok=True)
                raise Erro("O vídeo está pronto, mas não deu para baixar agora. Vou tentar de novo.", "rede", str(e)) from e
        (self.PASTA / f"baixar-{jid}.trava").unlink(missing_ok=True)
        return self._mudar(jid, {"arquivo": str(destino), "url": url, "pronto": time.time()})


HIGGSFIELD = Higgsfield()
TODOS = [HIGGSFIELD]        # plugins_mais.py acrescenta os outros


class Vigia:
    """Acompanha os pedidos em andamento fora da interface, mesmo com a Central fechada."""
    INTERVALO = 6

    def __init__(self, plugin, avisar):
        self.p, self.avisar = plugin, avisar
        self._trava = threading.Lock()
        self._rodando = False

    def acordar(self):
        with self._trava:
            if self._rodando or not self.p.pendentes():
                return
            self._rodando = True
        threading.Thread(target=self._rodar, daemon=True).start()

    def _rodar(self):
        falhas = 0
        while True:
            with self._trava:
                pend = self.p.pendentes()
                if not pend:
                    self._rodando = False
                    return
            for t in pend:
                try:
                    novo = self.p.acompanhar(t["id"])
                    falhas = 0
                except Erro as e:
                    falhas += 1
                    if e.tipo in ("login", "espaco", "instalar"):   # só volta quando a pessoa resolver
                        with self._trava:
                            self._rodando = False
                        self.avisar(None, e)
                        return
                    continue
                if novo and (novo.get("status") != t.get("status") or novo.get("arquivo") or novo.get("erro")):
                    self.avisar(novo, None)
            time.sleep(min(self.INTERVALO * (1 + falhas), 60))


# ── o que os agentes ficam sabendo ───────────────────────────────────────────
INSTRUCAO_HIGGSFIELD = """[Plugin do chat: Higgsfield (vídeos e imagens por IA)]
A pessoa conectou a conta dela do Higgsfield. Quando ela pedir um vídeo gerado por IA, use:
  simba-plugins higgsfield video "descrição da cena" [--modelo seedance_2_5] [--duracao 5] [--formato 16:9|9:16|1:1] [--resolucao 720p|1080p] [--imagem foto.png]
O comando mostra o custo em créditos e pede a confirmação da pessoa na conversa, cria, espera, salva em Vídeos/Higgsfield, mostra o vídeo na conversa e imprime o caminho do arquivo. Rode com tempo limite de 10 minutos; se o tempo acabar antes, NÃO crie outro: continue com `simba-plugins higgsfield esperar <id>`. Escreva a descrição em inglês, detalhada (cena, movimento da câmera, luz, estilo). `simba-plugins higgsfield modelos` lista os modelos; `simba-plugins higgsfield conta` mostra os créditos.
Para o que esse comando não faz (imagens, anúncios, áudio, trocar formato, dublagem), use o programa oficial `higgsfield` (skill higgsfield-generate; `higgsfield --help`). Ele gasta créditos sem perguntar: antes, veja o custo com `higgsfield generate cost …` e confirme com `simba-chat perguntar`. O plano gratuito não cria nada por aqui: é preciso o Basic ou maior. Se faltar login, peça para a pessoa abrir Plugins › Higgsfield aqui no app; não rode `higgsfield auth login`."""


Higgsfield.instrucao = INSTRUCAO_HIGGSFIELD
Higgsfield.lembrete = "vídeo por IA: `simba-plugins higgsfield video \"descrição\"`"


def instrucoes():
    return [p.instrucao for p in TODOS if p.disponivel()]


def lembretes():
    itens = [f"{p.nome} ({p.lembrete})" for p in TODOS if p.disponivel()]
    return ["[Plugins conectados] " + "; ".join(itens) + ". Detalhes: `simba-plugins --help`."] if itens else []
