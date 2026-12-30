"""Conversas respondendo ao mesmo tempo, na janela de verdade e com agentes falsos: o andamento de cada
uma (passos, raciocínio, cronômetro, fila, pergunta, troca de agente) segue com outra na tela.

    testes/agentes/paralelo_janela.sh       PARALELO_FOTO=arquivo.png fotografa a volta à conversa
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

RAIZ = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr"
_tmp = tempfile.TemporaryDirectory(prefix="agentes-paralelo-")
home = Path(_tmp.name)
bin_ = home / ".local/bin"
bin_.mkdir(parents=True)
CHAT = f"{sys.executable} {RAIZ / 'bin/simba-chat'}"
(home / "Work").mkdir()
(bin_ / "claude").write_text(f'''#!/usr/bin/python3
import json, os, subprocess, sys, time
if "-p" not in sys.argv:
    print("2.1.0"); sys.exit()
(open({str(home / "pedido.txt")!r}, "w")).write(" ".join(sys.argv))
def diz(d): print(json.dumps(d), flush=True)
n = [0]
def usa(nome, entrada, faz=None):
    n[0] += 1
    diz({{"type": "assistant", "message": {{"id": f"m{{n[0]}}", "content": [{{"type": "tool_use", "id": f"t{{n[0]}}", "name": nome, "input": entrada}}]}}}})
    r = subprocess.run(faz, shell=True, capture_output=True, text=True) if faz else None
    time.sleep(1.4)
    diz({{"type": "user", "message": {{"content": [{{"type": "tool_result", "tool_use_id": f"t{{n[0]}}", "content": (r.stdout + r.stderr) if r else "ok"}}]}}}})
def chat(args): usa("Bash", {{"command": "simba-chat " + args}}, {CHAT!r} + " " + args)
diz({{"type": "system", "subtype": "init", "session_id": "s1", "model": "claude-haiku-5-5"}})
p = " ".join(sys.argv)
ultimo = p[max(p.rfind(x) for x in ("LONGA", "PERGUNTA", "LIMITE", "CURTA")):]
if ultimo.startswith("LONGA"):
    nome = ultimo.split()[0]
    chat(f'plano "Preparando {{nome}}" "Terminando {{nome}}"')
    diz({{"type": "assistant", "message": {{"id": "r", "content": [{{"type": "thinking", "thinking": f"raciocínio de {{nome}}"}}]}}}})
    for i in range(5):
        usa("Bash", {{"command": f"echo {{nome}} {{i}}"}})
elif ultimo.startswith("PERGUNTA"):
    chat('perguntar "Qual cor?" "Azul" "Verde"')
elif ultimo.startswith("LIMITE"):
    time.sleep(1)
    print(open({str(Path(__file__).parent / "fixtures/claude-limite.sintetico.ndjson")!r}).read(), flush=True)
    sys.exit()
diz({{"type": "assistant", "message": {{"id": "z", "content": [{{"type": "text", "text": "A calculadora está pronta. Ela soma, subtrai, multiplica e divide, e guarda as últimas contas."}}]}}}})
diz({{"type": "result", "subtype": "success", "is_error": False, "result": "A calculadora está pronta. Ela soma, subtrai, multiplica e divide, e guarda as últimas contas.", "session_id": "s1"}})
''')
(bin_ / "claude").chmod(0o755)
(home / ".config/agentes").mkdir(parents=True)
(home / ".config/agentes/config.json").write_text(json.dumps({"ordem": ["claude"], "inativos": []}))
fotografar = os.environ.get("PARALELO_NADA")
os.environ.update(HOME=str(home), AGENTES_DEV="1", PATH=f"{bin_}:/usr/bin",
                  AGENTES_LIB=str(RAIZ / "share/simba-apps/agentes"))
for k in ("CLAUDE_CONFIG_DIR", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_DATA_HOME",
          "SIMBA_CHAT", "SIMBA_CHAT_CONVERSA", "SIMBA_NAVEGADOR"):
    os.environ.pop(k, None)
sys.path.insert(0, str(RAIZ / "share/simba-apps/agentes"))
import motor as M  # noqa: E402
import app as A  # noqa: E402
import rascunhos  # noqa: E402
import titulos  # noqa: E402
from gi.repository import GdkPixbuf, GLib, Gtk  # noqa: E402

assert M.HOME == home
titulos.gerar = lambda m: None
M.atualizar_modelos_vencidos = lambda: {}
M.ia_local.tem_modelo = lambda: False
M.ia_local.melhor_instalado = lambda livre=False: ""
falhas = []
# uma "calculadora": fundo escuro com teclas
pb = GdkPixbuf.Pixbuf.new(GdkPixbuf.Colorspace.RGB, False, 8, 960, 640)
pb.fill(0x20242cff)
pb.new_subpixbuf(60, 50, 840, 120).fill(0xe8f0e0ff)
for i in range(16):
    pb.new_subpixbuf(60 + (i % 4) * 215, 200 + (i // 4) * 105, 195, 85).fill(0xe07a3aff if i % 4 == 3 else 0x4a5160ff)
pb.savev(str(home / "Work/tela.png"), "png", [], [])


def checar(cond, msg):
    print(("  ok  " if cond else "  FALHOU  ") + msg, flush=True)
    if not cond:
        falhas.append(msg)


def foto(nome):
    if fotografar:
        yield 0.5
        subprocess.run(fotografar % nome, shell=True)


def ate(cond, limite=15):
    for _ in range(int(limite / 0.05)):
        if cond():
            return
        yield 0.05


def achar(w, classe):
    if w.has_css_class(classe):
        yield w
    f = w.get_first_child()
    while f is not None:
        yield from achar(f, classe)
        f = f.get_next_sibling()


def etapas(w):
    d, saida = w.detalhes, []
    f = d.caixa_plano.get_first_child()
    while f is not None:
        saida.append(next(c for c in ("feito", "fazendo", "pendente", "parado") if f.has_css_class(c)))
        f = f.get_next_sibling()
    return saida if d.secao_plano.get_visible() else None


def caixa(w):
    return w.text_input_buf.get_text(*w.text_input_buf.get_bounds(), True)


def abrir(w, cid):
    w._abrir_da_barra(next(c for c in w._listar_conversas() if c["id"] == cid))


def enviar(w, texto):
    w.text_input_buf.set_text(texto)
    w._on_enviar()


def ids_passos(w):
    return [p.get("entrada", {}).get("command") or p.get("entrada", {}).get("comando") or p.get("texto", "")
            for p in w.ativo_bloco.passos]


def fotografar_janela(w, arq):
    from gi.repository import Graphene, Gsk
    pintura = Gtk.WidgetPaintable.new(w)
    foto = Gtk.Snapshot()
    pintura.snapshot(foto, w.get_width(), w.get_height())
    r = Gsk.CairoRenderer()
    r.realize(None)
    if (no := foto.to_node()) is not None:   # None: a janela ainda não foi desenhada
        r.render_texture(no, Graphene.Rect().init(0, 0, w.get_width(), w.get_height())).save_to_png(arq)
    r.unrealize()


def salvo(cid):
    return json.loads((A.CONVERSAS / f"{cid}.json").read_text())["mensagens"]


def roteiro(w):
    yield 0.8
    w.split_detalhes.set_show_sidebar(True)
    w.dropdown.escolher([i["id"] for i in w.dropdown_items].index("claude"))
    enviar(w, "LONGA-A")
    a, bloco_a = w.conversa_id, w.ativo_bloco
    yield from ate(lambda: len(bloco_a.passos) >= 3)
    n_a = len(bloco_a.passos)
    w._limpar_chat()
    enviar(w, "LONGA-B")
    b, bloco_b = w.conversa_id, w.ativo_bloco
    checar(set(w.execucoes) == {a, b}, "duas conversas respondendo ao mesmo tempo")
    yield from ate(lambda: len(bloco_b.passos) >= 3 and len(bloco_a.passos) > n_a)
    checar(len(bloco_a.passos) > n_a, f"A continua ganhando passos fora da tela ({n_a} → {len(bloco_a.passos)})")
    checar(not any("LONGA-A" in x for x in ids_passos(w)), "nada de A aparece em B")
    enviar(w, "CURTA da fila de B")
    abrir(w, a)
    yield 0.3
    checar(w.ativo_bloco is bloco_a and bloco_a.vivo and bloco_a.get_mapped(), "de volta a A: o mesmo Pensando, vivo")
    checar(any(p["tipo"] == "pensamento" for p in bloco_a.passos) and "Pensando há" in bloco_a.texto_cabecalho(),
           f"com o raciocínio e o cronômetro ({bloco_a.texto_cabecalho()})")
    checar(bloco_a._relogio and w.detalhes.bloco is bloco_a and w.btn_parar.get_visible(), "Detalhes e Parar são os de A")
    checar([i["texto"] for i in bloco_a.plano()] == ["Preparando LONGA-A", "Terminando LONGA-A"], "e o plano de A")
    if os.environ.get("PARALELO_FOTO"):
        fotografar_janela(w, os.environ["PARALELO_FOTO"])
    for _ in range(4):   # vai e volta sem parar
        abrir(w, b)
        yield 0.1
        abrir(w, a)
        yield 0.1
    checar(bloco_a.vivo and w.ativo_bloco is bloco_a, "ir e voltar várias vezes não perde o andamento")
    yield from ate(lambda: not w.execucoes, 25)
    checar(not w.btn_parar.get_visible() and not bloco_a.vivo, "A termina na tela")
    for cid, nome in ((a, "LONGA-A"), (b, "LONGA-B")):
        m = next(x for x in salvo(cid) if x["tipo"] == "assistant")
        n = sum(f"echo {nome}" in json.dumps(p) for p in m["passos"])
        checar(n == 5 and m.get("raciocinio") == f"raciocínio de {nome}" and "pensou" in m,
               f"{nome} guardou todos os passos e o raciocínio ({n})")
    checar([x["tipo"] for x in salvo(b)] == ["user", "assistant"] * 2 and salvo(b)[3]["texto"],
           "a fila de B saiu e foi respondida com A na tela")
    # pergunta feita por uma conversa fora da tela
    w._limpar_chat()
    enviar(w, "PERGUNTA")
    c = w.conversa_id
    abrir(w, a)
    yield from ate(lambda: w.estados.get(c, {}).get("perguntas"))
    checar(not w.perguntas and not list(achar(w.box_mensagens, "pergunta-card")), "a pergunta não aparece em outra conversa")
    enviar(w, "CURTA")
    yield from ate(lambda: a not in w.execucoes)
    checar(len(w.estados[c]["perguntas"]) == 1, "o fim de outra resposta não cancela a pergunta")
    abrir(w, c)
    checar(len(w.perguntas) == 1 and len(list(achar(w.box_mensagens, "pergunta-card"))) == 1, "e espera na conversa dela")
    w.perguntas[0]["concluir"]("Azul")
    yield from ate(lambda: c not in w.execucoes)
    checar(any("Azul" in m.get("texto", "") for m in salvo(c)), "respondida")
    # limite atingido fora da tela: outro agente continua
    M.candidatos = lambda c, pular=(), **k: [x for x in ("claude", "opencode") if x not in pular]
    M.esgotado_ate = lambda x: None
    M.marcar_esgotado = lambda x, ate=None: None
    montar = M.montar_comando
    M.montar_comando = lambda x, *r, **k: montar(x, *r, **k) if x == "claude" else ["/bin/sleep", "0.5"]
    w._limpar_chat()
    enviar(w, "LIMITE")
    d = w.conversa_id
    abrir(w, a)
    yield from ate(lambda: d not in w.execucoes)
    checar([m["tipo"] for m in salvo(d)] == ["user", "assistant", "handover", "assistant"],
           "limite fora da tela: o próximo agente assume")
    checar(w.conversa_id == a and len(salvo(a)) == 4, "sem mexer na conversa aberta")
    # apagar e renomear uma conversa que responde fora da tela
    w._limpar_chat()
    enviar(w, "LONGA-E")
    e = w.conversa_id
    abrir(w, a)
    yield 0.5
    dialogos = []
    apresentar, A.Adw.AlertDialog.present = A.Adw.AlertDialog.present, lambda self, _p: dialogos.append(self)
    w._apagar_da_barra({"id": e, "titulo": "x"})
    A.Adw.AlertDialog.present = apresentar
    dialogos[0].emit("response", "apagar")
    yield 1.5
    checar(e not in w.execucoes and e not in w.estados and not (A.CONVERSAS / f"{e}.json").exists(),
           "apagar encerra a resposta e a conversa não volta")
    checar(not w.estados and not w.em_fundo, "nenhum estado esquecido na memória")


class App(A.App):
    def do_activate(self):
        w = A.MainWindow(self)
        if not fotografar:
            w.unmaximize()
            w.set_default_size(1366, 768)
        w.present()
        g = roteiro(w)

        def passo():
            try:
                GLib.timeout_add(int(next(g) * 1000), passo)
            except StopIteration:
                self.quit()
            except Exception:  # noqa: BLE001
                import traceback
                traceback.print_exc()
                falhas.append("exceção")
                self.quit()
            return False
        GLib.timeout_add(100, passo)

    def do_command_line(self, _cl):
        self.activate()
        return 0


app = App()
app.set_application_id(f"com.simba.AgentesParaleloTeste{os.getpid()}")
app.run([sys.argv[0]])
print("RESULTADO:", f"{len(falhas)} falha(s)" if falhas else "OK", flush=True)
os.chdir("/")
_tmp.cleanup()
os._exit(bool(falhas))
