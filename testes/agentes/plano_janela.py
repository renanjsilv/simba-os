"""Plano em Detalhes, imagem lida e imagem do resultado, na janela de verdade. O agente é falso, mas
chama o simba-chat do repositório pelo socket do chat, como os de verdade.

    testes/agentes/plano_janela.sh       PLANO_FOTO='comando %s.png' fotografa cada tela
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

RAIZ = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr"
_tmp = tempfile.TemporaryDirectory(prefix="agentes-plano-")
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
    entrada = dict(entrada, description="Confere as contas da calculadora") if nome == "Bash" else entrada
    n[0] += 1
    diz({{"type": "assistant", "message": {{"id": f"m{{n[0]}}", "content": [{{"type": "tool_use", "id": f"t{{n[0]}}", "name": nome, "input": entrada}}]}}}})
    r = subprocess.run(faz, shell=True, capture_output=True, text=True) if faz else None
    time.sleep(1.4)
    diz({{"type": "user", "message": {{"content": [{{"type": "tool_result", "tool_use_id": f"t{{n[0]}}", "content": (r.stdout + r.stderr) if r else "ok"}}]}}}})
def chat(args): usa("Bash", {{"command": "simba-chat " + args}}, {CHAT!r} + " " + args)
diz({{"type": "system", "subtype": "init", "session_id": "s1", "model": "claude-haiku-5-5"}})
if "calculadora" in " ".join(sys.argv):
    chat('plano "Definindo a linguagem de programação" "Criando o layout" "Programando os botões" "Testando as contas"')
    chat("passo 2")
    for b in ({{"type": "thinking", "thinking": ""}}, {{"type": "thinking", "thinking": "Achei a causa: a soma estava trocada. Vou corrigir e testar de novo."}}):
        diz({{"type": "assistant", "message": {{"id": "recado", "content": [b]}}}})
    usa("Bash", {{"command": "python3 -c 'print(2+3)'"}})
    usa("Read", {{"file_path": {str(home / "Work/tela.png")!r}}})
    chat("passo 3")
    chat('resultado {home / "Work/tela.png"} "Calculadora pronta, com histórico"')
    chat("passo 4")
diz({{"type": "assistant", "message": {{"id": "z", "content": [{{"type": "text", "text": "A calculadora está pronta. Ela soma, subtrai, multiplica e divide, e guarda as últimas contas."}}]}}}})
diz({{"type": "result", "subtype": "success", "is_error": False, "result": "A calculadora está pronta. Ela soma, subtrai, multiplica e divide, e guarda as últimas contas.", "session_id": "s1"}})
''')
(bin_ / "claude").chmod(0o755)
(home / ".config/agentes").mkdir(parents=True)
(home / ".config/agentes/config.json").write_text(json.dumps({"ordem": ["claude"], "inativos": []}))
fotografar = os.environ.get("PLANO_FOTO")
os.environ.update(HOME=str(home), AGENTES_DEV="1", PATH=f"{bin_}:/usr/bin",
                  AGENTES_LIB=str(RAIZ / "share/simba-apps/agentes"))
for k in ("CLAUDE_CONFIG_DIR", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_DATA_HOME",
          "SIMBA_CHAT", "SIMBA_CHAT_CONVERSA", "SIMBA_NAVEGADOR"):
    os.environ.pop(k, None)
sys.path.insert(0, str(RAIZ / "share/simba-apps/agentes"))
import motor as M  # noqa: E402
import app as A  # noqa: E402
import atividade  # noqa: E402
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


def roteiro(w):
    yield 0.8
    w.split_detalhes.set_show_sidebar(True)
    checar(etapas(w) is None, "sem plano: a seção não aparece")
    w.dropdown.escolher([i["id"] for i in w.dropdown_items].index("claude"))
    w.text_input_buf.set_text("crie uma calculadora")
    w._on_enviar()
    yield from ate(lambda: etapas(w))
    if not etapas(w):
        print("   ", w.ativo_texto, w.execucoes.keys(), [p.get("saida") for p in w.ativo_bloco.passos])
    checar(etapas(w) == ["fazendo"] + ["pendente"] * 3, f"plano aparece com a 1ª etapa em andamento ({etapas(w)})")
    checar(w.detalhes.secao_plano.compute_bounds(w)[1].get_y() < w.detalhes.btn_pasta.compute_bounds(w)[1].get_y(),
           "fica acima de Ambiente")
    yield from foto("1-plano")
    yield from ate(lambda: etapas(w)[:2] == ["feito", "fazendo"])
    checar(etapas(w) == ["feito", "fazendo", "pendente", "pendente"], "passo 2: a 1ª fica concluída")
    b = w.ativo_bloco
    checar(b.etapa.get_visible() and b.etapa.get_label() == "Etapa 2 de 4 · Criando o layout",
           f"etapa atual na própria conversa ({b.etapa.get_label()})")
    yield from ate(lambda: "Achei a causa" in w.ativo_mensagem.texto)
    checar("Achei a causa" in w.ativo_mensagem.texto and "Achei a causa" not in b.raciocinio,
           "recado do agente aparece na conversa, no meio do trabalho")
    yield from ate(lambda: any(p["tipo"] == "comando" and "python3" in str(p.get("entrada")) for p in b.passos))
    checar(any(p["texto"] == "Confere as contas da calculadora" for p in b.passos), "ação descrita em palavras, sem o comando")
    if os.environ.get("RECADO_FOTO"):
        from gi.repository import Graphene, Gsk
        w.split_detalhes.set_show_sidebar(False)
        yield 0.6
        foto_ = Gtk.Snapshot()
        Gtk.WidgetPaintable.new(w).snapshot(foto_, w.get_width(), w.get_height())
        r = Gsk.CairoRenderer()
        r.realize(None)
        if (no := foto_.to_node()) is not None:   # None: a janela ainda não foi desenhada
            r.render_texture(no, Graphene.Rect().init(0, 0, w.get_width(), w.get_height())).save_to_png(os.environ["RECADO_FOTO"])
        r.unrealize()
        w.split_detalhes.set_show_sidebar(True)
    yield from ate(lambda: getattr(b.ultimo_linha, "imagem", None))
    img = b.ultimo_linha.imagem
    # a área rolável dá só o mínimo a cada filho: com mínimo zero, a foto virava uma tirinha
    alt, larg = (img.measure(o, -1)[0] for o in (Gtk.Orientation.VERTICAL, Gtk.Orientation.HORIZONTAL))
    checar(alt >= 250 and larg <= 190, f"imagem lida não achata nem alarga a janela (mínimo {larg}×{alt})")
    yield from foto("2-lendo")
    cid = w.conversa_id
    yield from ate(lambda: w.ativo_registro.get("resultado"))
    # outra conversa no meio do trabalho: o plano continua chegando na conversa certa
    w._nova_conversa_do_historico()
    checar(w.conversa_id != cid and etapas(w) is None, "conversa nova no meio do trabalho: sem o plano da outra")
    yield from ate(lambda: not w.execucoes, 20)
    yield 0.3
    salvo = json.loads((A.CONVERSAS / f"{cid}.json").read_text())["mensagens"][-1]
    checar([i["estado"] for i in salvo["plano"]] == ["feito"] * 4, "no fim, todas concluídas e guardadas na conversa")
    copia = Path(salvo["resultado"][0]["arquivo"])
    checar(copia.is_file() and copia.parent.name == cid, "imagem guardada junto da conversa")
    (home / "Work/tela.png").unlink()
    w._esvaziar_chat_visual()
    w._carregar_conversa(next(c for c in w._listar_conversas() if c["id"] == cid), None)
    yield 0.6
    checar(etapas(w) == ["feito"] * 4, f"reabrir a conversa mostra o plano ({etapas(w)})")
    res = [r for r in achar(w.box_mensagens, "resultado") if r.get_visible()]
    q = res[0].get_first_child() if res else None
    checar(q is not None and q.measure(Gtk.Orientation.VERTICAL, -1)[0] >= 300, "imagem grande no fim da resposta")
    abertos, abrir = [], atividade.anexos.abrir
    atividade.anexos.abrir = abertos.append
    q.emit("clicked")
    atividade.anexos.abrir = abrir
    checar(abertos == [copia], "clicar abre no programa padrão")
    w._scroll_para_fim(forcar=True)
    yield from foto("3-resultado")
    ped = (home / "pedido.txt").read_text()
    checar("simba-chat plano" in ped and "simba-chat resultado" in ped, "o agente recebe a instrução")
    w.text_input_buf.set_text("obrigado")
    w._on_enviar()
    yield from ate(lambda: not w.execucoes and w.finalizado)
    yield 0.4
    ped = (home / "pedido.txt").read_text()
    checar("[Lembrete do chat]" in ped and "[Ferramentas do chat" not in ped, "conversa retomada: só o lembrete curto")
    checar(not w.ultimo_bloco.etapa.get_visible(), "terminou: sem etapa")
    checar(etapas(w) is None, "resposta simples não herda o plano da anterior")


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
app.set_application_id(f"com.simba.AgentesPlanoTeste{os.getpid()}")
app.run([sys.argv[0]])
print("RESULTADO:", f"{len(falhas)} falha(s)" if falhas else "OK", flush=True)
os.chdir("/")
_tmp.cleanup()
os._exit(bool(falhas))
