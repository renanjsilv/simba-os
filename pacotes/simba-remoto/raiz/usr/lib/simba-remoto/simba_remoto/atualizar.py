"""Atualização pelo GitHub (Windows e Linux): github.com/renanjsilv/simba-remoto.

Cada lançamento traz atualizacao.json e a assinatura dele. Nada é aceito sem assinatura Ed25519 da chave
embutida aqui e sem a soma do arquivo conferir: uma conta do GitHub invadida não basta para trocar o programa.

Linux: o programa (só Python) vai para ~/.local/share/simba-remoto/versoes/<versão> e o arquivo `atual` aponta para
ela; o lançador usa essa cópia na próxima abertura. As bibliotecas continuam vindo do pacote do sistema.
Windows: o .exe novo é baixado; quando ninguém está usando, ele mesmo toma o lugar do antigo (instalar_windows)."""
import hashlib
import json
import logging
import os
from pathlib import Path
import shutil
import sys
import threading
import time
import urllib.request

from .versao import VERSAO

log = logging.getLogger("simba-remoto")
BASE = os.environ.get("SIMBA_REMOTO_ATUALIZACOES") or "https://github.com/renanjsilv/simba-remoto/releases/"
CHAVE = bytes.fromhex("78296f65fdafb22bb78df557a840cfc4532adae3b15f61b8263c8bf606dfff5c")
SISTEMA = "windows" if sys.platform == "win32" else "linux"
if sys.platform == "win32":
    PASTA = Path(os.environ.get("LOCALAPPDATA") or Path.home()) / "Simba Remoto"
else:
    PASTA = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share") / "simba-remoto"
SEIS_HORAS = 6 * 3600


def numeros(v):
    """"1.17.0" -> (1, 17, 0); None se não for uma versão."""
    p = str(v).strip().split(".")
    return tuple(int(x) for x in p) if len(p) == 3 and all(x.isdigit() for x in p) else None


def conferir(resumo, assinatura, chave=CHAVE):
    from cryptography.exceptions import InvalidSignature
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
    try:
        Ed25519PublicKey.from_public_bytes(chave).verify(assinatura, resumo)
    except InvalidSignature:
        raise ValueError("assinatura inválida; atualização recusada") from None
    return json.loads(resumo)


def _abrir(caminho, espera=30):
    return urllib.request.urlopen(urllib.request.Request(BASE + caminho, headers={"User-Agent": "SimbaRemoto"}),
                                  timeout=espera)


def _ler(caminho, limite):
    with _abrir(caminho) as r:
        b = r.read(limite + 1)
    if len(b) > limite:
        raise ValueError("resposta grande demais")
    return b


def _baixar(item, destino, limite):
    destino.parent.mkdir(parents=True, exist_ok=True)
    tmp = destino.with_name(destino.name + ".parte")
    soma, n = hashlib.sha256(), 0
    try:
        with _abrir("download/" + item["caminho"], 60) as r, open(tmp, "wb") as f:
            while b := r.read(256 << 10):
                n += len(b)
                if n > limite:
                    raise ValueError("arquivo grande demais")
                soma.update(b)
                f.write(b)
        if soma.hexdigest() != item["sha256"]:
            raise ValueError("arquivo baixado não confere; atualização recusada")
        os.replace(tmp, destino)
    finally:
        tmp.unlink(missing_ok=True)


# ------------------------------------------------------------------ Linux
def _base_do_sistema():
    """Versão do pacote do sistema (lançador e bibliotecas)."""
    try:
        return numeros(Path(os.environ.get("SIMBA_REMOTO_SISTEMA") or "/usr/lib/simba-remoto", "versao").read_text())
    except OSError:
        return None


def _instalar_linux(r):
    import zipfile
    item = r["linux"]
    base = _base_do_sistema()
    if base is None or base < (numeros(item["base"]) or ()):
        log.info("atualização %s: precisa antes do pacote do sistema %s", r["versao"], item["base"])
        return False
    # uma pasta por versão: quem está aberto continua lendo os módulos da sua
    versoes = PASTA / "versoes"
    obra, final, zipado = versoes / "obra", versoes / r["versao"], PASTA / "baixado.zip"
    shutil.rmtree(obra, ignore_errors=True)
    obra.mkdir(parents=True)
    try:
        _baixar(item, zipado, 50 << 20)
        with zipfile.ZipFile(zipado) as z:
            z.extractall(obra)
        if not (obra / "simba_remoto/__main__.py").is_file():
            raise ValueError("pacote incompleto")
        shutil.rmtree(final, ignore_errors=True)
        obra.rename(final)
    finally:
        zipado.unlink(missing_ok=True)
        shutil.rmtree(obra, ignore_errors=True)
    tmp = PASTA / "atual.novo"
    tmp.write_text(r["versao"])
    os.replace(tmp, PASTA / "atual")
    return True


def abriu_bem():
    """A cópia atualizada abriu: tira a marca que faria o lançador voltar à do sistema, e as cópias antigas."""
    if sys.platform == "win32":
        return
    try:
        (PASTA / "abrindo").unlink(missing_ok=True)
        atual = numeros((PASTA / "atual").read_text())
        for v in (PASTA / "versoes").iterdir():
            if (numeros(v.name) or ()) < min(atual, numeros(VERSAO)):
                shutil.rmtree(v, ignore_errors=True)
    except (OSError, TypeError):
        pass


# ------------------------------------------------------------------ Windows
def _instalar_windows(r):
    if not getattr(sys, "frozen", False) or "WindowsApps" in sys.executable:      # a loja atualiza a dela
        return False
    pasta = PASTA / "Atualizacao"
    destino = pasta / f"SimbaRemoto-{r['versao']}.exe"
    if destino.is_file():
        if hashlib.sha256(destino.read_bytes()).hexdigest() == r["windows"]["sha256"]:
            return True
    for v in pasta.glob("*"):
        try:
            v.unlink()
        except OSError:
            pass
    _baixar(r["windows"], destino, 300 << 20)
    return True


def limpar_windows():
    """O .exe baixado já virou o instalado: não fica ocupando espaço."""
    for v in (PASTA / "Atualizacao").glob("SimbaRemoto-*.exe"):
        if (numeros(v.stem.split("-")[-1]) or ()) <= numeros(VERSAO):
            try:
                v.unlink()
            except OSError:
                pass


def baixado(versao):
    return PASTA / "Atualizacao" / f"SimbaRemoto-{versao}.exe"


def ja_tentou(versao):
    """Aplicar sozinho, no máximo uma vez por dia para a mesma versão: se falhar, não fica reabrindo o programa."""
    try:
        v, quando = (PASTA / "tentativa").read_text().split()
        return v == versao and 0 <= time.time() - float(quando) < 86400
    except (OSError, ValueError):
        return False


def anotar_tentativa(versao):
    PASTA.mkdir(parents=True, exist_ok=True)
    (PASTA / "tentativa").write_text(f"{versao} {time.time()}")


# ------------------------------------------------------------------
def verificar():
    """Procura, confere e baixa. Devolve o resumo se há versão nova pronta para usar; senão None."""
    resumo = _ler("latest/download/atualizacao.json", 64 << 10)
    r = conferir(resumo, _ler("latest/download/atualizacao.json.sig", 1 << 10))
    nova = numeros(r["versao"])
    if nova is None or nova <= numeros(VERSAO) or SISTEMA not in r:
        return None
    if SISTEMA == "linux":
        try:
            if numeros((PASTA / "atual").read_text()) == nova:
                return r                      # já baixada, à espera de reabrir
        except OSError:
            pass
    return r if (_instalar_windows if SISTEMA == "windows" else _instalar_linux)(r) else None


def vigiar(pronta, primeira=15):
    """Em segundo plano: agora e a cada 6 horas. pronta(resumo) é chamada desta thread, uma vez por versão."""
    def rodar():
        time.sleep(float(os.environ.get("SIMBA_REMOTO_ESPERA", primeira)))
        avisada = None
        while True:
            try:
                r = verificar()
                if r and r["versao"] != avisada:
                    avisada = r["versao"]
                    log.info("versão %s baixada", avisada)
                    pronta(r)
            except Exception as e:  # noqa: BLE001 — sem internet, GitHub fora do ar: tenta na próxima
                log.info("atualização: %s", e)
            time.sleep(SEIS_HORAS)
    threading.Thread(target=rodar, daemon=True, name="atualizar").start()
