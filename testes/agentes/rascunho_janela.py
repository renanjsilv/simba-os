"""Rascunho por conversa, na janela de verdade e com um agente falso: trocar de conversa não perde
o que estava escrito, anexado ou esperando na fila.

    testes/agentes/rascunho_janela.sh
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

RAIZ = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr"
_tmp = tempfile.TemporaryDirectory(prefix="agentes-rascunho-")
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
if "calculadora" in " ".join(sys.argv):
    chat('plano "Definindo a linguagem de programação" "Criando o layout" "Programando os botões" "Testando as contas"')
    chat("passo 2")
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
fotografar = os.environ.get("RASCUNHO_FOTO")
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


def roteiro(w):
    yield 0.8
    w.dropdown.escolher([i["id"] for i in w.dropdown_items].index("claude"))
    ids = []
    for texto in ("primeira", "segunda"):
        w._limpar_chat()
        enviar(w, texto)
        ids.append(w.conversa_id)
        yield from ate(lambda: not w.execucoes)
        yield 0.2
    a, b = ids
    checar(caixa(w) == "", "depois de enviar, a caixa fica vazia")
    longo = "um super texto\n" * 200
    w.text_input_buf.set_text(longo)
    w._adicionar_anexo(home / "Work/tela.png")
    abrir(w, a)
    checar(caixa(w) == "" and not w.anexos_pendentes, "a outra conversa abre com a caixa vazia")
    w.text_input_buf.set_text("rascunho da primeira")
    abrir(w, b)
    checar(caixa(w) == longo, "voltar traz o texto inteiro")
    checar(w.anexos_pendentes == [str(home / "Work/tela.png")], "e o anexo")
    w._limpar_chat()
    checar(caixa(w) == "", "conversa nova começa vazia")
    w.text_input_buf.set_text("ideia nova")
    abrir(w, a)
    checar(caixa(w) == "rascunho da primeira", "cada conversa tem o seu")
    w._limpar_chat()
    checar(caixa(w) == "ideia nova", "a conversa nova também guarda o rascunho")
    w._usar_sugestao("sugestão")
    checar(caixa(w) == "ideia nova\n\nsugestão", "sugestão não apaga o que foi escrito")
    yield 0.8
    disco = json.loads(rascunhos.ARQUIVO.read_text())
    checar(disco[b]["texto"] == longo and disco[a]["texto"] == "rascunho da primeira", "gravados em disco")
    w2 = A.MainWindow(w.get_application())
    checar(caixa(w2) == "ideia nova\n\nsugestão", "abrir o programa de novo traz o rascunho")
    abrir(w2, b)
    checar(caixa(w2) == longo, "inclusive o das conversas")
    w2.destroy()
    # resposta em andamento, com mensagem na fila e rascunho
    abrir(w, a)
    enviar(w, "calculadora")
    yield 0.3
    enviar(w, "mensagem na fila")
    w.text_input_buf.set_text("ainda escrevendo")
    abrir(w, b)
    abrir(w, a)
    checar(w._rodando(a) and caixa(w) == "ainda escrevendo", "vale com a resposta em andamento")
    checar(len(w.fila) == 1 and w.fila[0]["widgets"]["linha"].get_parent() is w.box_mensagens,
           "a mensagem na fila continua na tela")
    abrir(w, b)
    yield from ate(lambda: not w.execucoes, 25)
    checar(caixa(w) == longo, "o fim da outra resposta não mexe nesta caixa")
    abrir(w, a)
    checar(caixa(w) == "ainda escrevendo", "o rascunho continua lá")
    checar([m["texto"] for m in w.conversa_mensagens if m["tipo"] == "user"][-1] == "mensagem na fila",
           "a mensagem da fila foi enviada mesmo com a conversa fora da tela")
    w._on_enviar()
    yield from ate(lambda: not w.execucoes)
    abrir(w, b)
    abrir(w, a)
    checar(caixa(w) == "", "enviado não volta como rascunho")
    yield 0.8
    checar(a not in json.loads(rascunhos.ARQUIVO.read_text()), "nem fica no disco")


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
app.set_application_id(f"com.simba.AgentesRascunhoTeste{os.getpid()}")
app.run([sys.argv[0]])
print("RESULTADO:", f"{len(falhas)} falha(s)" if falhas else "OK", flush=True)
os.chdir("/")
_tmp.cleanup()
os._exit(bool(falhas))
