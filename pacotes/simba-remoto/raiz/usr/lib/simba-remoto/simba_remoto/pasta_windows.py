"""Windows: a pasta "Simba Remoto" no Explorador de Arquivos, pela mesma API do OneDrive (Cloud Files).

Cada aparelho da rede é uma pasta; o conteúdo só é pedido quando alguém abre, e os bytes só vêm quando o
arquivo é lido (a nuvenzinha azul). Soltar um arquivo ali é enviar. Apagar e renomear são recusados: lá não
se mexe em nada. A pasta é só um espelho: ao fechar o programa ela esvazia, e o que ainda não tinha sido
enviado vai para Downloads\\Simba Remoto. Também cria o "Enviar com o Simba Remoto" do botão direito."""
import ctypes
from ctypes import wintypes as W
import logging
import os
from pathlib import Path
import shutil
import sys
import threading
import time
from urllib.parse import quote
import winreg

from .arquivos import nome_seguro, pasta_downloads
from .config import CONFIG

log = logging.getLogger("simba-remoto.pasta")
CLSID = "{6B1C5D0E-7A43-4F0B-9C52-51A1B0E3D7C4}"
NOME = "Simba Remoto"
CLASSES = r"Software\Classes"
VERBOS = [rf"{CLASSES}\*\shell\SimbaRemoto", rf"{CLASSES}\Directory\shell\SimbaRemoto"]
I64, PV, HR = ctypes.c_longlong, ctypes.c_void_p, ctypes.c_long
FALHOU, SEM_REDE, NEGADO = 0xC000CF12, 0xC000CF11, 0xC000CF18         # STATUS_CLOUD_FILE_*
MB = 1 << 20
PASTA = CONFIG / "arquivos"


def _s(nome, *campos):
    return type(nome, (ctypes.Structure,), {"_fields_": list(campos)})


GUID = _s("GUID", ("b", ctypes.c_ubyte * 16))
REGISTRO = _s("REGISTRO", ("StructSize", W.ULONG), ("Nome", W.LPCWSTR), ("Versao", W.LPCWSTR), ("RaizId", PV), ("RaizIdTam", W.DWORD),
              ("FileId", PV), ("FileIdTam", W.DWORD), ("ProviderId", GUID))
POLITICAS = _s("POLITICAS", ("StructSize", W.ULONG), ("Hid", W.USHORT), ("HidMod", W.USHORT), ("Pop", W.USHORT), ("PopMod", W.USHORT),
               ("InSync", W.ULONG), ("HardLink", W.ULONG), ("Gerencia", W.ULONG))
PROCESSO = _s("PROCESSO", ("StructSize", W.DWORD), ("Pid", W.DWORD), ("Imagem", W.LPCWSTR), ("Pacote", W.LPCWSTR), ("App", W.LPCWSTR),
              ("Linha", W.LPCWSTR), ("Sessao", W.DWORD))
INFO = _s("INFO", ("StructSize", W.DWORD), ("Conexao", I64), ("Contexto", PV), ("VolGuid", W.LPCWSTR), ("VolDos", W.LPCWSTR),
          ("VolSerie", W.DWORD), ("RaizFileId", I64), ("RaizId", PV), ("RaizIdTam", W.DWORD), ("FileId", I64), ("Tam", I64),
          ("Ident", PV), ("IdentTam", W.DWORD), ("Caminho", W.LPCWSTR), ("Transf", I64), ("Prior", ctypes.c_ubyte), ("Corr", PV),
          ("Processo", ctypes.POINTER(PROCESSO)), ("Pedido", I64))
_DADOS = _s("_DADOS", ("Flags", ctypes.c_int), ("Ini", I64), ("Tam", I64), ("OptIni", I64), ("OptTam", I64))
PARAMS = _s("PARAMS", ("ParamSize", W.ULONG), ("Dados", _DADOS))      # o union começa no byte 8; Cancel tem o mesmo começo
CRIAR = _s("CRIAR", ("Nome", W.LPCWSTR), ("Criacao", I64), ("Acesso", I64), ("Escrita", I64), ("Mudanca", I64), ("Atrib", W.DWORD),
           ("Tam", I64), ("Ident", PV), ("IdentTam", W.DWORD), ("Flags", ctypes.c_int), ("Result", HR), ("Usn", I64))
OPINFO = _s("OPINFO", ("StructSize", W.ULONG), ("Tipo", ctypes.c_int), ("Conexao", I64), ("Transf", I64), ("Corr", PV), ("Status", PV),
            ("Pedido", I64))
OP_DADOS = _s("OP_DADOS", ("ParamSize", W.ULONG), ("_", W.ULONG), ("Flags", ctypes.c_int), ("Status", ctypes.c_uint), ("Buffer", PV),
              ("Ini", I64), ("Tam", I64))
OP_LISTA = _s("OP_LISTA", ("ParamSize", W.ULONG), ("_", W.ULONG), ("Flags", ctypes.c_int), ("Status", ctypes.c_uint), ("Total", I64),
              ("Lista", ctypes.POINTER(CRIAR)), ("N", W.DWORD), ("Feitos", W.DWORD))
OP_ACK = _s("OP_ACK", ("ParamSize", W.ULONG), ("_", W.ULONG), ("Flags", ctypes.c_int), ("Status", ctypes.c_uint))
_FN = getattr(ctypes, "WINFUNCTYPE", ctypes.CFUNCTYPE)
RETORNO = _FN(None, ctypes.POINTER(INFO), ctypes.POINTER(PARAMS))
TABELA = _s("TABELA", ("Tipo", ctypes.c_int), ("Fn", RETORNO))


def _api():
    c = ctypes.WinDLL("cldapi")
    c.CfRegisterSyncRoot.argtypes = [W.LPCWSTR, ctypes.POINTER(REGISTRO), ctypes.POINTER(POLITICAS), ctypes.c_int]
    c.CfUnregisterSyncRoot.argtypes = [W.LPCWSTR]
    c.CfConnectSyncRoot.argtypes = [W.LPCWSTR, ctypes.POINTER(TABELA), PV, ctypes.c_int, ctypes.POINTER(I64)]
    c.CfDisconnectSyncRoot.argtypes = [I64]
    c.CfExecute.argtypes = [ctypes.POINTER(OPINFO), PV]
    c.CfCreatePlaceholders.argtypes = [W.LPCWSTR, ctypes.POINTER(CRIAR), W.DWORD, ctypes.c_int, ctypes.POINTER(W.DWORD)]
    c.CfUpdatePlaceholder.argtypes = [W.HANDLE, PV, PV, W.DWORD, PV, W.DWORD, ctypes.c_int, PV, PV]
    for f in (c.CfRegisterSyncRoot, c.CfUnregisterSyncRoot, c.CfConnectSyncRoot, c.CfDisconnectSyncRoot, c.CfExecute,
              c.CfCreatePlaceholders, c.CfUpdatePlaceholder):
        f.restype = HR
    c.CfGetPlaceholderStateFromFindData.argtypes = [ctypes.POINTER(W.WIN32_FIND_DATAW)]
    c.CfGetPlaceholderStateFromFindData.restype = ctypes.c_uint
    return c


def _ok(r, o_que):
    if r < 0:
        raise OSError(f"{o_que}: 0x{r & 0xFFFFFFFF:08x}")


def _tempo(seg):
    return (int(seg) + 11644473600) * 10_000_000


class PastaWindows:
    """O `montador` da Rede no Windows (ver rede.MontagemRclone para a mesma interface no Linux)."""

    def __init__(self, avisar=None):
        self.raiz = Path(os.environ.get("SIMBA_REMOTO_RAIZ") or Path.home() / NOME)
        self.rede = None
        self.avisar = avisar or (lambda t, s: None)
        self.nomes = {}             # nome da pasta -> id do aparelho
        self.nossos = {}            # caminho relativo ("Galaxy/DCIM") -> {nome: (pasta?, tamanho, data)}
        self.trava = threading.RLock()
        self.cheias = {}            # pasta respondida -> quando
        self.parados = set()        # leituras canceladas (chave da transferência)
        self.pedindo = set()
        self.mexidos = {}           # caminho novo solto aqui -> quando mudou pela última vez
        self.enviando = set()
        self.limpando = True
        self.sair = threading.Event()
        self.con = I64(0)

    # ── ligar e desligar
    def iniciar(self):
        self.c = _api()
        k = self.k = ctypes.WinDLL("kernel32", use_last_error=True)
        k.CreateFileW.argtypes = [W.LPCWSTR, W.DWORD, W.DWORD, PV, W.DWORD, W.DWORD, W.HANDLE]
        k.CreateFileW.restype = W.HANDLE
        k.CloseHandle.argtypes = [W.HANDLE]
        k.FindFirstFileW.argtypes = [W.LPCWSTR, ctypes.POINTER(W.WIN32_FIND_DATAW)]
        k.FindFirstFileW.restype = W.HANDLE
        k.FindClose.argtypes = [W.HANDLE]
        k.ReadDirectoryChangesW.argtypes = [W.HANDLE, PV, W.DWORD, W.BOOL, W.DWORD, ctypes.POINTER(W.DWORD), PV, PV]
        k.CancelIoEx.argtypes = [W.HANDLE, PV]
        try:                        # sem isto o Windows esconde deste processo quem é da nuvem
            ctypes.WinDLL("ntdll").RtlSetProcessPlaceholderCompatibilityMode(ctypes.c_char(2))
        except (OSError, AttributeError):
            pass
        self.raiz.mkdir(parents=True, exist_ok=True)
        from .versao import VERSAO
        import uuid
        self._id = ctypes.create_string_buffer(b"/")
        r = REGISTRO(ctypes.sizeof(REGISTRO), NOME, VERSAO, ctypes.cast(self._id, PV), 1, ctypes.cast(self._id, PV), 1,
                     GUID((ctypes.c_ubyte * 16)(*uuid.UUID(CLSID).bytes_le)))
        p = POLITICAS(ctypes.sizeof(POLITICAS), 1, 4, 0, 0, 0, 0, 0)       # baixa aos poucos; o Windows pode liberar espaço
        _ok(self.c.CfRegisterSyncRoot(str(self.raiz), ctypes.byref(r), ctypes.byref(p), 1 | 2 | 4), "registrar a pasta")
        # precisam continuar vivos enquanto a pasta estiver ligada
        self._fns = [RETORNO(f) for f in (self._cb_dados, self._cb_cancelar, self._cb_lista, self._cb_apagar, self._cb_renomear)]
        self._tab = (TABELA * 6)(*[TABELA(t, f) for t, f in zip((0, 2, 3, 9, 11), self._fns)], TABELA(-1, RETORNO()))
        _ok(self.c.CfConnectSyncRoot(str(self.raiz), self._tab, None, 2 | 8, ctypes.byref(self.con)), "ligar a pasta")
        self._esvaziar()
        self.limpando = False
        for fn in (self._vigiar, self._laco):
            threading.Thread(target=fn, daemon=True, name="pasta").start()
        self._barra_lateral(True)
        self.atualizar()

    def soltar_tudo(self):
        self.sair.set()
        if not self.con.value:
            return
        self.limpando = True
        try:
            self._esvaziar()
        finally:
            if getattr(self, "_vig", None):
                self.k.CancelIoEx(self._vig, None)
            self.c.CfDisconnectSyncRoot(self.con)
            self.con = I64(0)
            self._barra_lateral(False)
            menu([])

    def _da_nuvem(self, caminho):
        d = W.WIN32_FIND_DATAW()
        h = self.k.FindFirstFileW("\\\\?\\" + str(caminho), ctypes.byref(d))
        if h in (None, W.HANDLE(-1).value):
            return False
        self.k.FindClose(h)
        return bool(self.c.CfGetPlaceholderStateFromFindData(ctypes.byref(d)) & 1)

    def _esvaziar(self, pasta=None):
        """Tira o espelho. O que a pessoa soltou e não chegou a ser enviado é guardado, nunca apagado."""
        pasta = Path(pasta or self.raiz)
        try:
            itens = list(os.scandir(pasta))
        except OSError as erro:
            log.info("esvaziar: %s", erro)
            return
        for e in itens:
            p = Path(e.path)
            try:
                if e.is_dir(follow_symlinks=False) and self._da_nuvem(p):
                    self._esvaziar(p)
                    p.rmdir()
                elif self._da_nuvem(p):
                    p.unlink()
                elif e.name.lower() == "desktop.ini":
                    p.unlink()
                else:
                    from .rede import nome_livre
                    d = pasta_downloads() / NOME / "Não enviados"
                    d.mkdir(parents=True, exist_ok=True)
                    shutil.move(str(p), str(nome_livre(d, e.name)))
                    log.warning("guardado o que não foi enviado: %s", d)
                    self.avisar(f"{e.name} não foi enviado", "O aparelho saiu da rede. Guardei em Downloads › Simba Remoto › Não enviados.")
            except OSError as erro:
                log.info("esvaziar: %s", erro)

    # ── aparelhos (interface usada pela Rede)
    def pasta(self, aid):
        n = next((n for n, i in list(self.nomes.items()) if i == aid), None)
        return str(self.raiz / n) if n else ""

    def montar(self, aid):
        self.atualizar()
        n = Path(self.pasta(aid)).name
        if n:
            self._refazer(n)
        return self.pasta(aid)

    def soltar(self, aid):
        self.atualizar()

    def atualizar(self):
        """As pastas de fora são os aparelhos que estão na rede agora."""
        if not self.con.value or self.limpando:
            return
        with self.trava:
            perto = {a["id"]: a for a in self.rede.resumo()["aparelhos"] if a["perto"]}
            for n, aid in list(self.nomes.items()):
                if aid not in perto:
                    self._esvaziar(self.raiz / n)
                    try:
                        (self.raiz / n).rmdir()
                    except OSError as e:
                        log.info("tirar %s: %s", n, e)
                        continue
                    del self.nomes[n]
                    self.nossos = {k: v for k, v in self.nossos.items() if k.split("/")[0] != n}
            for aid, a in perto.items():
                if aid in self.nomes.values():
                    continue
                base = nome_seguro(a["nome"])
                n, i = base, 2
                while n.lower() in {x.lower() for x in self.nomes}:
                    n, i = f"{base} ({i})", i + 1
                self._criar(self.raiz, aid, "", [{"n": n, "d": True, "t": 0, "m": time.time()}], ident=aid)
                self.nomes[n] = aid
            menu([(n, i) for n, i in self.nomes.items() if perto[i]["gravar"] or not perto[i]["liberado"]])

    # ── marcadores
    def _montar_lista(self, aid, caminho, itens, ident=None):
        v = (CRIAR * max(1, len(itens)))()
        guardar = []
        for x, i in zip(v, itens):
            b = (ident or f"{aid}{caminho.rstrip('/')}/{i['n']}").encode()
            buf = ctypes.create_string_buffer(b, len(b))
            guardar.append(buf)
            t = _tempo(max(0, i["m"]))
            x.Nome, x.Criacao, x.Acesso, x.Escrita, x.Mudanca = i["n"], t, t, t, t
            x.Atrib, x.Tam = (0x10, 0) if i["d"] else (0x80, i["t"])
            x.Ident, x.IdentTam, x.Flags = ctypes.cast(buf, PV), len(b), 2           # já em dia
        return v, guardar

    def _criar(self, onde, aid, caminho, itens, ident=None):
        if itens:
            v, guardar = self._montar_lista(aid, caminho, itens, ident)
            self.c.CfCreatePlaceholders(str(onde), v, len(itens), 0, ctypes.byref(W.DWORD()))
            del guardar

    @staticmethod
    def _cabem(itens):
        """Só nomes que o Windows aceita (o celular pode ter "a:b" ou dois que só mudam em maiúsculas)."""
        vistos, saida = set(), []
        for i in itens:
            if nome_seguro(i["n"]) == i["n"] and i["n"].lower() not in vistos and i["n"].lower() != "desktop.ini":
                vistos.add(i["n"].lower())
                saida.append(i)
        return saida

    def _refazer(self, rel):
        """Acerta uma pasta já aberta com o que há no aparelho agora."""
        n, _, resto = rel.partition("/")
        aid = self.nomes.get(n)
        if not aid or rel not in self.nossos:
            return
        itens = {i["n"]: i for i in self._cabem(self.rede.listar_em(aid, "/" + resto, novo=True))}
        self._acertar(rel, aid, "/" + resto, itens, criar=True)

    def _acertar(self, rel, aid, caminho, itens, criar):
        with self.trava:
            tem = self.nossos.setdefault(rel, {})
            onde = self.raiz / rel
            for nome, velho in list(tem.items()):
                i = itens.get(nome)
                if i and (velho[0] and i["d"] or velho == (i["d"], i["t"], i["m"])):
                    continue
                p = onde / nome
                try:
                    if velho[0]:
                        self._esvaziar(p)
                        p.rmdir()
                    elif p.exists():
                        p.unlink()
                    del tem[nome]
                except OSError as e:                      # aberto num programa: fica para a próxima
                    log.info("acertar %s", e)
            novos = [i for nome, i in itens.items() if nome not in tem and not (onde / nome).exists()]
            for i in novos:
                tem[i["n"]] = (i["d"], i["t"], i["m"])
            if criar:
                self._criar(onde, aid, caminho, novos)
            return novos

    # ── o Explorador pediu alguma coisa (vem de fios do Windows: copiar o que importa e responder em outro)
    def _pedido(self, info):
        i = info.contents
        ident = ctypes.string_at(i.Ident, i.IdentTam).decode() if i.Ident else "/"
        proc = i.Processo.contents if i.Processo else None
        aid, _, resto = ident.partition("/")
        return {"op": (i.Conexao, i.Transf, i.Pedido), "aid": aid, "caminho": "/" + resto, "tam": i.Tam,
                "pid": proc.Pid if proc else 0, "imagem": (proc.Imagem or "") if proc else ""}

    def _executar(self, d, tipo, params):
        o = OPINFO(ctypes.sizeof(OPINFO), tipo, d["op"][0], d["op"][1], None, None, d["op"][2])
        params.ParamSize = ctypes.sizeof(params)
        r = self.c.CfExecute(ctypes.byref(o), ctypes.byref(params))
        if r < 0:
            log.info("operação %d em %s: 0x%08x", tipo, d["caminho"], r & 0xFFFFFFFF)
        return r

    def _cb_lista(self, info, params):
        try:
            d = self._pedido(info)
            threading.Thread(target=self._responder_lista, args=(d,), daemon=True).start()
        except Exception:
            log.exception("lista")

    def _responder_lista(self, d):
        itens, status, rel = [], 0, None
        try:
            # quando é este programa que olha, é para esvaziar: não há o que buscar
            if not self.limpando and d["aid"] and d["pid"] != os.getpid():
                n = next((n for n, i in list(self.nomes.items()) if i == d["aid"]), None)
                rel = (n + d["caminho"]).rstrip("/")
                if not self._permitido(d):
                    status = NEGADO
                else:
                    todos = {i["n"]: i for i in self._cabem(self.rede.listar_em(d["aid"], d["caminho"], novo=True))}
                    itens = self._acertar(rel, d["aid"], d["caminho"], todos, criar=False)
        except Exception as e:
            log.info("abrir %s: %s", d["caminho"], e)
            status = SEM_REDE if getattr(e, "codigo", 0) == 503 else FALHOU
        v, guardar = self._montar_lista(d["aid"], d["caminho"], itens if not status else [])
        n = len(itens) if not status else 0
        # 2 = pasta preenchida: sem isto o Windows pergunta de novo sem parar e ninguém consegue soltar nada nela
        r = self._executar(d, 4, OP_LISTA(0, 0, 0 if status else 2, status, n, v if n else None, n, 0))
        del guardar
        if rel and not status and r >= 0:
            self.cheias[rel] = time.monotonic()

    def _reabrir(self, rel):
        """Na próxima vez que alguém olhar esta pasta, o Windows pergunta de novo o que há nela."""
        h = self.k.CreateFileW(str(self.raiz / rel), 0x100, 7, None, 3, 0x02200000, None)       # só atributos, sem seguir
        if h not in (None, W.HANDLE(-1).value):
            r = self.c.CfUpdatePlaceholder(h, None, None, 0, None, 0, 8, None, None)
            self.k.CloseHandle(h)
            if r < 0:
                log.info("reabrir %s: 0x%08x", rel, r & 0xFFFFFFFF)

    def _permitido(self, d):
        """Sem permissão ainda: pede, mas só quando é a pessoa abrindo no Explorador (nunca indexador ou antivírus)."""
        from .rede import Erro
        aid = d["aid"]
        if self.rede._ficha(aid):
            return True
        if not d["imagem"].lower().endswith(("explorer.exe", os.environ.get("SIMBA_REMOTO_TESTE_EXE", "explorer.exe"))):
            return False
        nome = self.rede._onde(aid)[2]
        fim = threading.Event()

        def pedir():
            try:
                self.rede.pedir(aid)
                if fim.is_set():
                    self.avisar(f"{nome} permitiu o acesso", "Abra a pasta dele de novo no Simba Remoto.")
            except Erro as e:
                self.avisar(f"{nome}: sem acesso", e.motivo.capitalize())
            finally:
                self.pedindo.discard(aid)
        if aid not in self.pedindo:
            self.pedindo.add(aid)
            self.avisar(f"Esperando a permissão de {nome}", "Apareceu um pedido na tela dele. Assim que permitirem, os arquivos abrem.")
            threading.Thread(target=pedir, daemon=True).start()
        for _ in range(100):                       # o Windows desiste da pasta em 60 s
            if self.rede._ficha(aid):
                return True
            if aid not in self.pedindo:
                return False
            time.sleep(0.5)
        fim.set()
        return False

    def _cb_dados(self, info, params):
        try:
            d = self._pedido(info)
            d["ini"], d["n"] = params.contents.Dados.Ini, params.contents.Dados.Tam
            self.parados.discard(d["op"][1])
            threading.Thread(target=self._mandar_dados, args=(d,), daemon=True).start()
        except Exception:
            log.exception("dados")

    def _mandar_dados(self, d):
        pos, fim = d["ini"], min(d["ini"] + d["n"], d["tam"])
        try:
            con, r = self.rede.chamar(d["aid"], "GET", "/arq?c=" + quote(d["caminho"], safe=""),
                                      cab={"Range": f"bytes={pos}-{fim - 1}"})
            try:
                if not (r.getheader("Content-Range") or "").endswith(f"/{d['tam']}"):
                    raise OSError("o arquivo mudou no aparelho")
                while pos < fim:
                    if d["op"][1] in self.parados:
                        return
                    b = r.read(min(MB, fim - pos))            # blocos de 1 MB: múltiplos de 4 KB, menos o último
                    if not b or (len(b) % 4096 and pos + len(b) != d["tam"]):
                        raise OSError("a conexão caiu no meio")
                    buf = ctypes.create_string_buffer(b, len(b))
                    if self._executar(d, 0, OP_DADOS(0, 0, 0, 0, ctypes.cast(buf, PV), pos, len(b))) < 0:
                        return
                    pos += len(b)
            finally:
                con.close()
        except Exception as e:
            log.info("ler %s: %s", d["caminho"], e)
            self._executar(d, 0, OP_DADOS(0, 0, 0, SEM_REDE if getattr(e, "codigo", 0) == 503 else FALHOU, None, pos, max(1, fim - pos)))
        finally:
            self.parados.discard(d["op"][1])

    def _cb_cancelar(self, info, params):
        self.parados.add(info.contents.Transf)

    def _ack(self, info, tipo):
        try:
            d = self._pedido(info)
            nosso = d["pid"] == os.getpid()
            self._executar(d, tipo, OP_ACK(0, 0, 0, 0 if nosso else NEGADO))
            if not nosso:
                log.info("recusado apagar ou renomear no aparelho")
        except Exception:
            log.exception("ack")

    def _cb_apagar(self, info, params):
        self._ack(info, 6)

    def _cb_renomear(self, info, params):
        self._ack(info, 7)

    # ── soltar aqui é enviar
    def _vigiar(self):
        self._vig = self.k.CreateFileW(str(self.raiz), 1, 7, None, 3, 0x02000000, None)
        buf = (W.DWORD * 16384)()
        while not self.sair.is_set():
            n = W.DWORD(0)
            if not self.k.ReadDirectoryChangesW(self._vig, buf, ctypes.sizeof(buf), True, 0x1 | 0x2 | 0x8 | 0x10, ctypes.byref(n), None, None):
                break
            b, pos = ctypes.string_at(buf, n.value), 0
            while pos + 12 <= len(b):
                prox, acao, tam = (int.from_bytes(b[pos + k:pos + k + 4], "little") for k in (0, 4, 8))
                rel = b[pos + 12:pos + 12 + tam].decode("utf-16-le", "replace").replace("\\", "/")
                if acao in (1, 3, 5):
                    self._novo(rel)
                if not prox:
                    break
                pos += prox
        self.k.CloseHandle(self._vig)
        self._vig = None

    def _novo(self, rel):
        """Marca o item mais de fora que não é do espelho (numa pasta solta, a pasta inteira vai de uma vez)."""
        partes = rel.split("/")
        if self.limpando or len(partes) < 2 or partes[0] not in self.nomes:
            return
        for k in range(1, len(partes)):
            if partes[k] not in self.nossos.get("/".join(partes[:k]), {}):
                topo = "/".join(partes[:k + 1])
                if partes[k].lower() != "desktop.ini" and not partes[k].startswith("~$"):
                    self.mexidos[topo] = time.monotonic()
                return

    def _retrato(self, p):
        if p.is_dir():
            return sorted((str(x), x.stat().st_size, x.stat().st_mtime) for x in p.rglob("*"))
        return [(p.stat().st_size, p.stat().st_mtime)]

    def _livre(self, p):
        """Ninguém mais escrevendo?"""
        for x in ([p] if p.is_file() else [f for f in p.rglob("*") if f.is_file()]):
            h = self.k.CreateFileW(str(x), 0x80000000, 0x1, None, 3, 0, None)          # leitura, sem deixar escrever
            if h in (None, W.HANDLE(-1).value):
                return False
            self.k.CloseHandle(h)
        return True

    def _laco(self):
        while not self.sair.wait(0.7):
            for rel, quando in list(self.cheias.items()):
                if time.monotonic() - quando > 6:
                    self.cheias.pop(rel, None)
                    self._reabrir(rel)
            try:
                for aid, arquivos in pedidos().items():
                    if aid in self.nomes.values():
                        self.rede.enviar(aid, arquivos)
            except Exception:
                log.exception("botão direito")
            for rel, quando in list(self.mexidos.items()):
                if time.monotonic() - quando < 1.8 or rel in self.enviando:
                    continue
                p = self.raiz / rel
                try:
                    if not p.exists() or self._da_nuvem(p):
                        del self.mexidos[rel]
                    elif self._livre(p):
                        del self.mexidos[rel]
                        self.enviando.add(rel)
                        threading.Thread(target=self._enviar, args=(rel, p), daemon=True).start()
                except OSError:
                    pass

    def _enviar(self, rel, p):
        try:
            nome, *meio, _ = rel.split("/")
            aid = self.nomes[nome]
            antes = self._retrato(p)
            tid = self.rede.enviar(aid, [str(p)], "/".join(meio))["tid"]
            while (t := self.rede.transf.get(tid)) and t["estado"] in ("preparando", "esperando", "enviando"):
                time.sleep(0.2)
            if t and t["estado"] == "pronto" and self._retrato(p) == antes:
                # chegou inteiro do outro lado: a cópia daqui dá lugar ao espelho
                shutil.rmtree(p) if p.is_dir() else p.unlink()
            self._refazer("/".join([nome, *meio]))
        except Exception as e:
            log.info("enviar %s", e)
        finally:
            self.enviando.discard(rel)

    # ── barra lateral do Explorador (como manda a Microsoft para provedores de nuvem)
    def _barra_lateral(self, ligar):
        base, area = rf"{CLASSES}\CLSID\{CLSID}", rf"Software\Microsoft\Windows\CurrentVersion\Explorer\Desktop\NameSpace\{CLSID}"
        esconder = r"Software\Microsoft\Windows\CurrentVersion\Explorer\HideDesktopIcons\NewStartPanel"
        try:
            if ligar:
                SZ, EXP, DW = winreg.REG_SZ, winreg.REG_EXPAND_SZ, winreg.REG_DWORD
                for sub, nome, tipo, v in (
                        ("", "", SZ, NOME), ("", "System.IsPinnedToNameSpaceTree", DW, 1), ("", "SortOrderIndex", DW, 0x42),
                        (r"\DefaultIcon", "", EXP, _icone()), (r"\InProcServer32", "", EXP, r"%systemroot%\system32\shell32.dll"),
                        (r"\Instance", "CLSID", SZ, "{0E5AAE11-A475-4c5b-AB00-C66DE400274E}"),
                        (r"\Instance\InitPropertyBag", "Attributes", DW, 0x11),
                        (r"\Instance\InitPropertyBag", "TargetFolderPath", EXP, str(self.raiz)),
                        (r"\ShellFolder", "FolderValueFlags", DW, 0x28), (r"\ShellFolder", "Attributes", DW, 0xF080004D)):
                    _gravar(base + sub, nome, tipo, v)
                _gravar(esconder, CLSID, DW, 1)
                _gravar(area, "", SZ, NOME)
            else:
                _apagar(area)
                _apagar(base)
            ctypes.WinDLL("shell32").SHChangeNotify(0x08000000, 0, None, None)
        except OSError as e:
            log.warning("barra lateral: %s", e)


# ───────────────────────────────────────────────── registro e botão direito
def _icone():
    return f"{sys.executable},0" if getattr(sys, "frozen", False) else str(Path(__file__).parent.parent.parent / "windows/simba.ico")


def _gravar(chave, nome, tipo, valor):
    with winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER, chave, 0, winreg.KEY_WRITE) as k:
        winreg.SetValueEx(k, nome, 0, tipo, valor)


def _apagar(chave):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, chave, 0, winreg.KEY_ALL_ACCESS) as k:
            while True:
                try:
                    _apagar(chave + "\\" + winreg.EnumKey(k, 0))
                except OSError:
                    break
        winreg.DeleteKey(winreg.HKEY_CURRENT_USER, chave)
    except OSError:
        pass


_menu_atual = [None]
ENVIAR = PASTA / "enviar"                       # pedidos do SimbaEnviar.exe (windows/enviar.c)
AUXILIAR = PASTA / "SimbaEnviar.exe"


def _instalar_auxiliar():
    """O programa é um arquivo só, que se desempacota ao abrir: o auxiliar precisa de um lugar fixo."""
    if not getattr(sys, "frozen", False):
        return AUXILIAR.exists()
    ENVIAR.mkdir(parents=True, exist_ok=True)
    novo = (Path(sys._MEIPASS) / AUXILIAR.name).read_bytes()
    if not AUXILIAR.exists() or AUXILIAR.read_bytes() != novo:
        AUXILIAR.write_bytes(novo)
    return True


def pedidos():
    """O que o botão direito pediu: {aparelho: [arquivos]}. Vários arquivos escolhidos juntos viram um envio só."""
    todos = list(ENVIAR.glob("*.txt"))
    if not todos or time.time() - max(a.stat().st_mtime for a in todos) < 0.5:
        return {}
    sh, saida = ctypes.WinDLL("shell32"), {}
    sh.CommandLineToArgvW.argtypes, sh.CommandLineToArgvW.restype = [W.LPCWSTR, PV], ctypes.POINTER(W.LPWSTR)
    for a in sorted(todos):
        linha, n = a.read_bytes().decode("utf-16-le", "surrogatepass"), ctypes.c_int()
        a.unlink()
        v = sh.CommandLineToArgvW(linha, ctypes.byref(n))
        if v and n.value > 2:
            saida.setdefault(v[1], []).extend(v[2:n.value])
    return saida


def menu(aparelhos):
    """Botão direito › Enviar com o Simba Remoto › aparelho, e o mesmo em "Enviar para" (que manda vários de uma vez)."""
    if _menu_atual[0] == aparelhos:
        return
    _menu_atual[0] = list(aparelhos)
    para = Path(os.environ.get("APPDATA", "")) / "Microsoft/Windows/SendTo"
    try:
        for a in para.glob("* (Simba Remoto).lnk"):
            a.unlink()
        for v in VERBOS:
            _apagar(v)
        if not aparelhos or not _instalar_auxiliar():
            return
        from .instalar_windows import _atalho
        for v in VERBOS:
            _gravar(v, "MUIVerb", winreg.REG_SZ, "Enviar com o Simba Remoto")
            _gravar(v, "Icon", winreg.REG_SZ, _icone())
            _gravar(v, "SubCommands", winreg.REG_SZ, "")
            for n, (nome, aid) in enumerate(aparelhos[:12]):
                _gravar(rf"{v}\shell\{n:02d}", "MUIVerb", winreg.REG_SZ, nome.replace("&", "&&"))
                _gravar(rf"{v}\shell\{n:02d}\command", "", winreg.REG_SZ, f'"{AUXILIAR}" {aid} "%1"')
        for nome, aid in aparelhos[:12]:
            _atalho(para / f"{nome} (Simba Remoto).lnk", AUXILIAR, aid, _icone().removesuffix(",0"))
    except OSError as e:
        log.warning("botão direito: %s", e)


def desfazer():
    """Ao desinstalar: tira a pasta e os atalhos (os arquivos não enviados ficam onde estão)."""
    menu([])
    AUXILIAR.unlink(missing_ok=True)
    p = PastaWindows()
    p._barra_lateral(False)
    try:
        _api().CfUnregisterSyncRoot(str(p.raiz))
        p.raiz.rmdir()
    except OSError:
        pass
