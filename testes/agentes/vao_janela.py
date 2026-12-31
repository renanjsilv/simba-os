"""O fim da rolagem é o fim da conversa: nada de espaço vazio depois da última resposta.

    testes/agentes/vao_janela.sh       VAO_FOTO=arquivo.png fotografa o fim da conversa
"""
import json
import os
from pathlib import Path
import sys
import tempfile

RAIZ = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr"
_tmp = tempfile.TemporaryDirectory(prefix="agentes-vao-")
home = Path(_tmp.name)
bin_ = home / ".local/bin"
bin_.mkdir(parents=True)
(home / "Work").mkdir()
TEXTO = """São sete. Cada uma prova que um programa ou atualização veio mesmo de você:

| Chave | Pasta no repositório | Se você a perder |
|---|---|---|
""" + "\n".join(f"| **Pacote número {i}** | `pasta-do-pacote-{i}` | os computadores com o sistema recusam as "
                "atualizações até confiarem numa chave nova, e a pessoa precisa instalar de novo |" for i in range(7)) + """

As mais críticas são a dos **pacotes** e a do navegador, porque afetam quem já instalou.

## O que fazer
- **Primeiro:** guarde a cópia num lugar seguro, fora deste computador, e confira se ela abre direito.
- **Depois:** veja o arquivo `~/.local/share/exemplo` e o passo a passo em [exemplo](https://example.com).

```bash
echo um
echo dois
```

Quer que eu faça isso agora? Eu guardaria uma cópia do arquivo antigo, por garantia."""
(bin_ / "claude").write_text(f'''#!/usr/bin/python3
import json, sys, time
if "-p" not in sys.argv:
    print("2.1.0"); sys.exit()
def diz(d): print(json.dumps(d), flush=True)
T = {TEXTO!r}
diz({{"type": "system", "subtype": "init", "session_id": "s1", "model": "claude-haiku-5-5"}})
for i in range(3):
    diz({{"type": "assistant", "message": {{"id": f"r{{i}}", "content": [{{"type": "text", "text": "Vou conferir mais uma parte antes de responder, para não falar de memória."}}]}}}})
    diz({{"type": "assistant", "message": {{"id": f"m{{i}}", "content": [{{"type": "tool_use", "id": f"t{{i}}", "name": "Bash", "input": {{"command": f"echo {{i}}"}}}}]}}}})
    time.sleep(0.2)
    diz({{"type": "user", "message": {{"content": [{{"type": "tool_result", "tool_use_id": f"t{{i}}", "content": "ok\\\\n" * 30}}]}}}})
diz({{"type": "assistant", "message": {{"id": "z", "content": [{{"type": "text", "text": T}}]}}}})
diz({{"type": "result", "subtype": "success", "is_error": False, "result": T, "session_id": "s1"}})
''')
(bin_ / "claude").chmod(0o755)
(home / ".config/agentes").mkdir(parents=True)
(home / ".config/agentes/config.json").write_text(json.dumps({"ordem": ["claude"], "inativos": []}))
os.environ.update(HOME=str(home), AGENTES_DEV="1", PATH=f"{bin_}:/usr/bin",
                  AGENTES_LIB=str(RAIZ / "share/simba-apps/agentes"))
for k in ("CLAUDE_CONFIG_DIR", "XDG_CACHE_HOME", "XDG_CONFIG_HOME", "XDG_STATE_HOME", "XDG_DATA_HOME",
          "SIMBA_CHAT", "SIMBA_CHAT_CONVERSA", "SIMBA_NAVEGADOR"):
    os.environ.pop(k, None)
sys.path.insert(0, str(RAIZ / "share/simba-apps/agentes"))
import motor as M  # noqa: E402
import app as A  # noqa: E402
import titulos  # noqa: E402
from gi.repository import GLib, Graphene, Gsk, Gtk  # noqa: E402

assert M.HOME == home
titulos.gerar = lambda m: None
M.atualizar_modelos_vencidos = lambda: {}
M.ia_local.tem_modelo = lambda: False
M.ia_local.melhor_instalado = lambda livre=False: ""
falhas = []


def filhos(w):
    f = w.get_first_child()
    while f is not None:
        yield f
        f = f.get_next_sibling()


def fundo(w, ref):
    """Onde termina, em `ref`, o último texto, botão ou imagem que aparece de verdade."""
    # (sem get_mapped: no Broadway a janela some por um instante ao trocar de largura)
    if not w.get_visible() or not w.get_child_visible() or w.get_height() <= 0:
        return 0
    y = 0
    if isinstance(w, (Gtk.Label, Gtk.TextView, Gtk.Button, Gtk.Picture, Gtk.Image)):
        h = w.get_height()
        if isinstance(w, Gtk.TextView):   # a altura do texto, não a que ele recebeu
            r = w.get_iter_location(w.get_buffer().get_end_iter())
            h = w.buffer_to_window_coords(Gtk.TextWindowType.WIDGET, 0, r.y + r.height)[1]
        elif isinstance(w, Gtk.Label):
            h = w.get_layout().get_pixel_size()[1]
        ok, p = w.compute_point(ref, Graphene.Point().init(0, h))
        y = p.y if ok else 0
    return max([y] + [fundo(f, ref) for f in filhos(w)])


def medir(w, nome):
    adj = w.scroller.get_vadjustment()
    vao = adj.get_upper() - fundo(w.box_mensagens, w.coluna)
    longe = adj.get_upper() - adj.get_page_size() - adj.get_value()
    ok = vao < 60 and longe < 3
    print(f"{'  ok  ' if ok else '  FALHOU  '}{nome}: vão {vao:.0f}px, a {longe:.0f}px do fim, altura {adj.get_upper():.0f}, "
          f"coluna {w.coluna.get_width()}", flush=True)
    if not ok:
        falhas.append(nome)
        ref = w.box_mensagens
        for card in list(filhos(ref))[-2:]:
            ver(card, ref, 0)


def ver(w, ref, n):
    if n > 5 or not w.get_visible():
        return
    larg, alt = w.get_width(), w.get_height()
    m, nat = w.measure(Gtk.Orientation.VERTICAL, larg)[:2]
    if alt > m + 20 or nat > m + 20:
        print("     ", "  " * n, type(w).__name__, w.get_css_classes(), f"{larg}x{alt} mede {m}/{nat}", flush=True)
    for f in filhos(w):
        ver(f, ref, n + 1)


def ate(cond, limite=12):
    for _ in range(int(limite / 0.05)):
        if cond():
            return
        yield 0.05


def fotografar(w, arq):
    foto = Gtk.Snapshot()
    Gtk.WidgetPaintable.new(w).snapshot(foto, w.get_width(), w.get_height())
    r = Gsk.CairoRenderer()
    r.realize(None)
    if (no := foto.to_node()) is not None:
        r.render_texture(no, Graphene.Rect().init(0, 0, w.get_width(), w.get_height())).save_to_png(arq)
    r.unrealize()


def roteiro(w):
    yield 0.8
    w.dropdown.escolher([i["id"] for i in w.dropdown_items].index("claude"))
    for i in range(3):
        w.text_input_buf.set_text("quais são as chaves? " * (1 + 6 * i))
        w._on_enviar()
        yield 0.3
        yield from ate(lambda: not w.execucoes)
        yield 0.9
        medir(w, f"resposta {i + 1}")
    if not list(filhos(w.box_mensagens)):
        falhas.append("a conversa não apareceu")
    if os.environ.get("VAO_FOTO"):
        fotografar(w, os.environ["VAO_FOTO"])
    for aberto in (True, False):
        w.split_detalhes.set_show_sidebar(aberto)
        yield 0.9
        medir(w, f"Detalhes {'aberto' if aberto else 'fechado'}")
    for larg in (760, 1500):
        w.unmaximize()
        w.set_default_size(larg, 800)
        yield 0.9
        medir(w, f"janela de {larg}")
    cid = w.conversa_id
    w._limpar_chat()
    yield 0.3
    w._abrir_da_barra(next(c for c in w._listar_conversas() if c["id"] == cid))
    yield 1.2
    medir(w, "conversa reaberta")


class App(A.App):
    def do_activate(self):
        w = A.MainWindow(self)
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
app.set_application_id(f"com.simba.AgentesVaoTeste{os.getpid()}")
app.run([sys.argv[0]])
print("RESULTADO:", f"{len(falhas)} falha(s)" if falhas else "OK", flush=True)
os.chdir("/")
_tmp.cleanup()
os._exit(bool(falhas))
