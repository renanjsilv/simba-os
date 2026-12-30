"""Os passo a passo da Central (IA local e Sem censura na nuvem) do começo ao fim, na janela de
verdade, sem rede: o site do Kaggle é uma página de mentira com o mesmo endereço, e os modelos, os
downloads e a conferência da chave são falsos.

    testes/agentes/guias_janela.sh       GUIAS_FOTO='comando %s.png' fotografa cada tela
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import types

RAIZ = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr"
_tmp = tempfile.TemporaryDirectory(prefix="agentes-guias-")
home = Path(_tmp.name)
bin_ = home / ".local/bin"
bin_.mkdir(parents=True)
for n in ("claude", "opencode"):
    (bin_ / n).write_text("#!/bin/sh\necho 1.0.0\n")
    (bin_ / n).chmod(0o755)
(home / "Work").mkdir()
(home / ".config/agentes").mkdir(parents=True)
(home / ".config/agentes/config.json").write_text(json.dumps({"ordem": ["opencode"], "inativos": []}))
fotografar = os.environ.get("GUIAS_FOTO")
os.environ.update(HOME=str(home), AGENTES_DEV="1", PATH=f"{bin_}:{os.environ['PATH'] if fotografar else '/usr/bin'}",
                  AGENTES_LIB=str(RAIZ / "share/simba-apps/agentes"))
for k in ("CLAUDE_CONFIG_DIR", "CODEX_HOME", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_DATA_HOME",
          "SIMBA_CHAT", "SIMBA_NAVEGADOR", "KAGGLE_API_TOKEN", "OLLAMA_MODELS"):
    os.environ.pop(k, None)
sys.path.insert(0, str(RAIZ / "share/simba-apps/agentes"))
import motor as M  # noqa: E402
import app as A  # noqa: E402
import ia_local as L  # noqa: E402
import ia_nuvem as N  # noqa: E402
import ia_local_ui  # noqa: E402
import nuvem_ui  # noqa: E402
import titulos  # noqa: E402
from gi.repository import Gdk, GLib, Gtk  # noqa: E402

assert M.HOME == home and L.HOME == home
titulos.gerar = lambda m: None
M.atualizar_modelos_vencidos = lambda: {}
falhas = []


def checar(cond, msg):
    print(("  ok  " if cond else "  FALHOU  ") + msg, flush=True)
    if not cond:
        falhas.append(msg)


# ── mundo de mentira ─────────────────────────────────────────────────────────
def modelo(nome, params, gb, nota="otimo", tps=20.0):
    rid = f"alguem/{nome}-GGUF"
    return {"id": rid, "params": params, "indicado": "Q4_K_M", "downloads": 120000, "visao": params > 5,
            "arquivos": [{"quant": "Q4_K_M", "tamanho": int(gb * 1e9), "nota": nota, "tps": tps,
                          "nome": f"hf.co/{rid}:Q4_K_M"}]}


REC = {"livre": [modelo("Leao-9B-Uncensored", 9, 5.6), modelo("Tigre-4B-abliterated", 4, 2.6),
                 modelo("Onca-27B-heretic", 27, 16.5, "lento", 1.0)],
       "geral": [modelo("Gato-8B-Instruct", 8, 4.9), modelo("Puma-3B-Instruct", 3, 2.0)]}
motor, inst = [False], []
L.recomendados = lambda *a, **k: json.loads(json.dumps(REC))
L.ollama_instalado = lambda: motor[0]
L.servidor_ativo = lambda: False
L.instalados = lambda: list(inst)
N.recomendados = lambda *a, **k: {"livre": [modelo("Leao-35B-Uncensored", 35, 21), *REC["livre"][:2]]}


def baixar(nome, feito=0.0, fim=False, erro=None):
    L.BAIXANDO.mkdir(parents=True, exist_ok=True)
    d = {"nome": nome, "status": "Baixando", "total": 5_600_000_000, "feito": int(5.6e9 * feito), "pid": os.getpid()}
    if fim:
        d["fim"] = time.time()
    if erro:
        d["erro"] = erro
    L._arquivo_download(nome).write_text(json.dumps(d))


livre = [3e9]
ia_local_ui.shutil = types.SimpleNamespace(disk_usage=lambda _p: types.SimpleNamespace(free=livre[0]))
L.iniciar_download = baixar


def cancelar(nome):      # o "processo" do download é este teste: só esquece o registro
    L._arquivo_download(nome).unlink(missing_ok=True)


L.cancelar_download = cancelar
COTA = {"usadas": 6.5, "total": 30.0, "renova": "2027-01-02T00:00:00Z"}
chaves = []


def validar(token="", kj=None):
    chaves.append(token)
    if "ruim" in token:
        raise N.ErroNuvem("O Kaggle recusou a conta (token vencido ou telefone não verificado).")
    return COTA


N.validar = validar
N.cota = lambda auth=None: COTA
ligou = []
_popen = subprocess.Popen


def popen(cmd, *a, **k):
    if cmd[:3] == ["simba-ia-local", "nuvem", "ligar"]:
        ligou.append(1)
        return None
    return _popen(cmd, *a, **k)


subprocess.Popen = popen
tel, chave_na_pagina = ["Not verified"], [""]


def site(uri):
    """(html, endereço final) da página de mentira."""
    base = "<body style='font:16px sans-serif;margin:32px;background:#fff;color:#222'>"
    if uri.endswith("/me"):
        return base + "perfil", nuvem_ui.KAGGLE + "/ana-teste"
    if "/account/login" in uri:
        return base + "<h1>Welcome to Kaggle</h1><button>Sign in with Google</button>", uri
    return (base + "<h1>Settings</h1><div style='height:900px'>…</div>"
            f"<div><h3>Phone verification</h3><p>Your account status</p><button>{tel[0]}</button></div>"
            "<div style='height:900px'>…</div><h3>API</h3><button id=g>Generate New Token</button>"
            f"<p>{chave_na_pagina[0]}</p><div style='height:900px'></div>"), uri


def ate(cond, limite=10):
    for _ in range(int(limite / 0.1)):
        if cond():
            return
        yield 0.1


def foto(nome):
    if fotografar:
        yield 1.2
        subprocess.run((fotografar % nome).split(), check=False)


def ler(w, js):
    out = []
    w.nuvem_web.evaluate_javascript(js, -1, None, None, None,
                                    lambda v, r, *_: out.append(v.evaluate_javascript_finish(r).to_string()), None)
    yield from ate(lambda: out)
    return out[0] if out else ""


def esc(w):
    w._on_window_key_pressed(None, Gdk.KEY_Escape, 0, Gdk.ModifierType(0))


def tem_texto(raiz, texto):
    if isinstance(raiz, Gtk.Label) and texto in raiz.get_label() and raiz.get_visible():
        return True
    f = raiz.get_first_child()
    while f is not None:
        if tem_texto(f, texto):
            return True
        f = f.get_next_sibling()
    return False


def roteiro(w):
    yield 0.5
    print("ordem do menu: verdes, pendências, cinza")
    w._abrir_central()
    yield from ate(lambda: w.central_estado and not w.central_carregando and not w.central_pendente)
    real, real_lista = w._situacao, w._central_lista_agentes
    cores = {"claude": "neutro", "claude-2": "ok", "codex": "aviso", "opencode": "ok", "grok": "neutro"}
    w._situacao = lambda a: (cores[a["id"]], cores[a["id"]])
    w._central_lista_agentes = lambda instalados=True: [{"id": i} for i in ("claude", "grok", "codex", "claude-2", "opencode")]
    extra, M.contas.eh_extra = M.contas.eh_extra, lambda i: i.endswith("-2")
    base, M.base = M.base, lambda i: i.split("-")[0]
    ids = [a["id"] for a in w._central_ordenados()]
    checar(ids == ["opencode", "claude-2", "codex", "claude", "grok"], f"cinza sempre abaixo ({ids})")
    cores["claude"] = "ok"
    ids = [a["id"] for a in w._central_ordenados()]
    checar(ids == ["claude", "claude-2", "opencode", "codex", "grok"], f"conta a mais junto do agente dela ({ids})")
    M.contas.eh_extra, M.base = extra, base
    del w._situacao, w._central_lista_agentes
    checar(w._situacao == real and w._central_lista_agentes == real_lista, "teste desfeito")

    print("IA local: do zero à conversa")
    w._central_ir("ia")
    yield from ate(lambda: w.ia_fase and w.ia_fase[0] == "escolher" and w.ia_fase[2])
    leao, gato = REC["livre"][0]["arquivos"][0]["nome"], REC["geral"][0]["arquivos"][0]["nome"]
    checar(w.ia_fase[2] == leao and tem_texto(w.ia_cartao, "Instalar e baixar"), "sem nada: um modelo e um botão")
    checar(not w.ia_g_inst.get_visible() and len(w.ia_linhas_rec) == 2, "os outros ficam abaixo, sem repetir")
    yield from foto("ia-1-escolher")
    w._ia_mudar_tipo("geral")
    checar(w.ia_fase[2] == gato, "Geral troca a sugestão")
    w._ia_mudar_tipo("livre")
    w.ia_instalando = True
    w._ia_atualizar_botoes()
    checar(w.ia_fase == ("motor",), "instalando o motor aparece no cartão")
    yield from foto("ia-2-motor")
    w._ia_motor_pronto(False, leao)
    checar(tem_texto(w.ia_cartao, "senha foi cancelada") and tem_texto(w.ia_cartao, "Tentar de novo"), "senha cancelada: explica e repete")
    motor[0] = True
    w._ia_motor_pronto(True, leao)
    checar(tem_texto(w.ia_cartao, "Falta espaço no disco") and not L.downloads(), "disco cheio: avisa antes de baixar")
    livre[0] = 1e12
    w._ia_clicou_baixar(leao)
    yield from ate(lambda: w.ia_fase[0] == "baixando")
    checar(w.ia_fase == ("baixando", leao), "motor pronto: o download começa sozinho")
    baixar(leao, 0.37)
    yield 1.0
    checar("37%" in w.ia_lbl_barra.get_label(), f"progresso ({w.ia_lbl_barra.get_label()})")
    yield from foto("ia-3-baixando")
    baixar(leao, 0.5, True, "Sem espaço em disco.")
    yield 1.0
    checar(w.ia_fase[0] == "escolher" and tem_texto(w.ia_cartao, "Sem espaço"), "download falhou: diz por quê")
    w._ia_clicou_baixar(leao)
    inst.append({"nome": leao, "rotulo": L.rotulo(leao), "tamanho": 5_600_000_000, "livre": True, "modificado": 1})
    baixar(leao, 1.0, True)
    yield from ate(lambda: w.ia_fase[0] == "novo")
    checar(w.ia_fase == ("novo", leao) and tem_texto(w.ia_cartao, "Conversar"), "terminou: convida a conversar")
    yield from foto("ia-4-pronto")
    checar(w.ia_g_inst.get_visible() and w.ia_tg is not None and len(w.ia_linhas_rec) == 3, "modelo na lista e outros para baixar")
    w.ia_nav.push_by_tag("buscar")
    yield 0.4
    yield from foto("ia-5-buscar")
    esc(w)
    checar(w.central_aberta and w.ia_nav.get_visible_page().get_tag() == "casa", "Esc sai da busca, não da Central")

    print("nuvem: do zero à conversa")
    w._central_ir("nuvem")
    yield from foto("nuvem-1-inicio")
    web = w._nuvem_webview()
    idas = []

    def load(uri):
        idas.append(uri)
        web.load_html(*site(uri))
    web.load_uri = load
    w._nuvem_ir_login()
    yield 1.0
    checar(w._nuvem_tag() == "login" and "/account/login" in web.get_uri(), "passo 1 mostra o site")
    yield from foto("nuvem-2-login")
    load(nuvem_ui.KAGGLE + "/me")
    yield from ate(lambda: w._nuvem_tag() == "telefone")
    checar(w._nuvem_tag() == "telefone" and w.nuvem_usuario == "ana-teste", "entrou: segue sozinho e sabe o usuário")
    esc(w)
    yield 1.0
    checar(w._nuvem_tag() == "login" and tem_texto(w.nuvem_st_login, "ana-teste"), "voltar ao login não empurra para a frente")
    load(nuvem_ui.KAGGLE + "/me")
    w.nuvem_esperando_login = True
    yield from ate(lambda: w._nuvem_tag() == "telefone")
    yield from ate(lambda: w.nuvem_tel == "nao")
    checar(w.nuvem_tel == "nao", "lê que o telefone não foi verificado")
    marcado = yield from ler(w, "(document.querySelector('[data-simba-guia]')||{}).textContent + '|' + (scrollY > 100)")
    yield 0.8
    checar(marcado.startswith("Not verified"), f"contorna onde clicar ({marcado})")
    yield from foto("nuvem-3-telefone")
    w.nuvem_btn_tel.emit("clicked")
    checar(w._nuvem_tag() == "telefone" and w.nuvem_st_tel.tipo == "erro", "avisa antes de seguir sem verificar")
    tel[0] = "Verified"
    load(nuvem_ui.URL_CONTA)
    yield from ate(lambda: w.nuvem_tel == "sim")
    checar(w.nuvem_tel == "sim" and w.nuvem_btn_tel.get_label() == "Continuar", "percebe quando verificou")
    w.nuvem_btn_tel.emit("clicked")
    checar(w._nuvem_tag() == "token", "passo da chave")
    yield 1.6
    yield from foto("nuvem-4-chave")
    chave_na_pagina[0] = "KGAT_ruimruimruimruimruim"
    load(nuvem_ui.URL_CONTA)
    yield from ate(lambda: w.nuvem_lbl_token.tipo == "erro")
    yield 3
    checar(chaves == ["KGAT_ruimruimruimruimruim"] and w._nuvem_tag() == "token", f"chave recusada: tenta uma vez só ({len(chaves)})")
    yield from foto("nuvem-4b-recusada")
    chave_na_pagina[0] = "KGAT_boaboaboaboaboaboaboa"
    load(nuvem_ui.URL_CONTA)
    yield from ate(lambda: w._nuvem_tag() == "modelo")
    checar(w._nuvem_tag() == "modelo" and N.configurado(), "chave boa: confere e segue sozinho")
    yield from ate(lambda: "Leao-35B" in w.nuvem_modelo)
    checar("Leao-35B" in w.nuvem_modelo, "recomendado já vem marcado")
    yield from foto("nuvem-5-modelo")
    w._nuvem_ir_pronto()
    yield from foto("nuvem-6-pronto")
    w._nuvem_concluir()
    yield 0.5
    checar(not w.central_aberta and ligou and w.dropdown.atual().get("id") == "nuvem", "termina no chat, já ligando")

    print("nuvem: painel")
    w._abrir_nuvem()
    yield from ate(lambda: w.nuvem_lbl_gpu.get_label() == "Pronta para usar")
    yield from ate(lambda: "23,5" in w.nuvem_row_cota.get_title())
    checar("Restam 23,5 de 30 h" in w.nuvem_row_cota.get_title() and "/01" in w.nuvem_row_cota.get_subtitle(), "horas que restam")
    yield from foto("nuvem-7-painel")
    N._gravar_estado({"modelo": "m", "pedido": time.time(), "pid": os.getpid(), "etapa": "Baixando o modelo na nuvem…", "pct": 40})
    w._nuvem_painel_atualizar()
    yield from ate(lambda: "40%" in w.nuvem_sub_gpu.get_label())
    checar(w.nuvem_barra_gpu.get_visible() and "40%" in w.nuvem_sub_gpu.get_label(), "etapa de quem está ligando")
    yield from foto("nuvem-8-ligando")
    N._gravar_estado({"modelo": "m", "erro": "A cota grátis de GPU desta semana acabou. Ela renova toda semana."})
    yield from ate(lambda: w.nuvem_lbl_gpu.get_label() == "Não deu para ligar", 6)
    checar("cota" in w.nuvem_sub_gpu.get_label(), "a falha aparece sozinha, com o motivo")
    yield from foto("nuvem-9-falha")
    w._nuvem_ir_modelo_painel()
    esc(w)
    w._nuvem_ir_modelo_painel()      # sem esperar a página antiga sair
    checar(w._nuvem_tag() == "modelo", "trocar modelo pelo painel, mesmo voltando e avançando depressa")
    esc(w)
    w._nuvem_avancar(w._nuvem_pg_inicio())
    w.nuvem_externo = True
    w._nuvem_ir_login()
    yield 0.3
    checar(tem_texto(w.nuvem_nav.get_visible_page().corpo.moldura, "Continue no seu navegador"), "dá para fazer no navegador da pessoa")
    yield from foto("nuvem-10-externo")
    w._fechar_central()
    yield 0.6
    checar(not w.nuvem_aberta and not w.ia_aberta, "fechar libera as telas")


class App(A.App):
    def do_command_line(self, _cl):
        self.do_activate()
        return 0

    def do_activate(self):
        w = A.MainWindow(self)
        w.present()
        passos = roteiro(w)

        def andar():
            try:
                espera = next(passos)
            except StopIteration:
                self.quit()
                return False
            except Exception:  # noqa: BLE001
                import traceback
                traceback.print_exc()
                falhas.append("exceção")
                self.quit()
                return False
            GLib.timeout_add(int(espera * 1000), andar)
            return False
        GLib.timeout_add(300, andar)


app = App()
app.set_application_id(f"com.simba.AgentesGuiasTeste{os.getpid()}")   # senão se junta a outro teste aberto e não testa nada
app.run([])
print("TUDO CERTO" if not falhas else f"{len(falhas)} FALHA(S): {falhas}")
sys.stdout.flush()
os._exit(bool(falhas))
