"""Boas-vindas e tela de entrar, na janela de verdade (casa temporária e programas falsos).

    testes/agentes/boasvindas_janela.sh
"""
import json
import os
from pathlib import Path
import sys
import tempfile

RAIZ = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr"
_tmp = tempfile.TemporaryDirectory(prefix="agentes-bv-")
home = Path(_tmp.name)
bin_ = home / ".local/bin"
bin_.mkdir(parents=True)
FALSOS = {
    "claude": r'''[ "$2" = login ] || { echo 2.1; exit 0; }
[ -e "$HOME/falha" ] && { echo "Login failed: Request failed"; exit 1; }
"$BROWSER" https://claude.com/cai/y; echo 'visit: https://claude.ai/oauth/x'; printf 'Paste code here if prompted > '
read x; mkdir -p ~/.claude; echo '{"a":"bbbbb"}' > ~/.claude/.credentials.json
echo '{"oauthAccount":{"accountUuid":"u","emailAddress":"voce@exemplo.com"}}' > ~/.claude.json''',
    "grok": r'''[ "$1" = login ] || exit 0
"$BROWSER" https://accounts.x.ai/d; printf 'Confirm this code in your browser:\n\n  43QR-P7M7\n'; echo $$ > "$HOME/grok.pid"; sleep 60''',
    "opencode": r'''[ "$2" = login ] || { echo '[]'; exit 0; }
echo "$@" > "$HOME/args"; echo '◆  Enter your Groq API key'; read k; echo "$k" > "$HOME/chave"; echo '■  Invalid key'; exit 1''',
    "codex": "echo 1.0",
}
for n, t in FALSOS.items():
    (bin_ / n).write_text("#!/bin/bash\n" + t + "\n")
    (bin_ / n).chmod(0o755)
(home / ".config/agentes").mkdir(parents=True)
(home / ".config/agentes/config.json").write_text(json.dumps({"ordem": ["claude", "opencode", "codex", "grok"], "inativos": []}))
os.environ.update(HOME=str(home), AGENTES_DEV="1", PATH=f"{bin_}:/usr/bin", AGENTES_LIB=str(RAIZ / "share/simba-apps/agentes"))
for k in ("CLAUDE_CONFIG_DIR", "CODEX_HOME", "XDG_CACHE_HOME", "SIMBA_CHAT", "SIMBA_NAVEGADOR"):
    os.environ.pop(k, None)
sys.path.insert(0, str(RAIZ / "share/simba-apps/agentes"))
import motor as M  # noqa: E402
import app as A  # noqa: E402
import login_ui as U  # noqa: E402
from gi.repository import Gdk, GLib, Gtk  # noqa: E402

assert M.HOME == home
A.MainWindow._instalar_padrao = lambda w: None
M.atualizar_modelos_vencidos = lambda: {}
abertos, falhas = [], []
U.abrir_no_navegador = abertos.append


def checar(cond, msg):
    print(("  ok  " if cond else "  FALHOU  ") + msg, flush=True)
    if not cond:
        falhas.append(msg)


def ate(cond, limite=10):
    for _ in range(int(limite / 0.1)):
        if cond():
            return
        yield 0.1


def tecla(w, k):
    return w._on_window_key_pressed(None, k, 0, Gdk.ModifierType(0))


def widgets(w):
    f = w.get_first_child()
    while f:
        yield f
        yield from widgets(f)
        f = f.get_next_sibling()


def tem_terminal(w):
    return any("Terminal" in type(x).__name__ for x in widgets(w))


def roteiro(w):
    print("primeira vez")
    yield 0.5
    checar(w.bv is not None and w.pilha.get_visible_child_name() == "boasvindas", "abre sozinha na primeira vez")
    n = w.bv_carrossel.get_n_pages()
    for i in range(1, n):
        w.bv_proximo.emit("clicked")
        yield from ate(lambda: round(w.bv_carrossel.get_position(), 2) == i, 5)
        checar(round(w.bv_carrossel.get_position()) == i, f"tela {i + 1} de {n}")
    tecla(w, Gdk.KEY_Left)
    yield from ate(lambda: round(w.bv_carrossel.get_position(), 2) == n - 2, 5)
    checar(round(w.bv_carrossel.get_position()) == n - 2, "seta volta")
    minimo = w.bv.measure(Gtk.Orientation.HORIZONTAL, -1)[0]
    checar(minimo <= 480, f"cabe em janela estreita ({minimo})")
    checar(w.bv.measure(Gtk.Orientation.VERTICAL, 640)[0] <= 560, "cabe em tela baixa")

    print("entrar dali mesmo")
    w.bv_linhas["claude"].emit("activated")
    yield from ate(lambda: w.login_url)
    checar(w.login_dialog is not None and w.login_url == "https://claude.com/cai/y" and not abertos, "endereço pronto; só abre no clique")
    checar(not tem_terminal(w), "nenhum terminal à vista")
    w.login_btn_abrir.emit("clicked")
    checar(abertos == ["https://claude.com/cai/y"], "abre o navegador")
    yield from ate(lambda: w.login_cx_colar.get_visible())
    checar(w.login_cx_colar.get_visible() and w.login_url_codigo == "https://claude.ai/oauth/x", "aceita código colado")
    w.login_campo.set_text("abc#def")
    w._login_enviar_codigo()
    yield from ate(lambda: w.login_btn_fim.get_visible())
    checar(w.login_texto.get_label() == "voce@exemplo.com" and w.login_halo.estado == "ok", "sucesso com o e-mail")
    checar(w.bv_linhas["claude"].get_subtitle() != "", "as boas-vindas mostram a conta ligada")
    w.login_btn_conversar.emit("clicked")
    yield 0.6
    checar(w.login_dialog is None and w.bv is None and w.pilha.get_visible_child_name() == "chat"
           and w.dropdown.atual()["id"] == "claude", "Conversar leva ao chat com ele escolhido")
    checar(w._pref("boasVindasVista") is True, "não volta a aparecer")
    w._boas_vindas_se_primeira()
    checar(w.bv is None, "segunda abertura: direto no chat")

    print("erros e desistência")
    (home / "falha").touch()
    w._entrar_agente("claude")
    yield from ate(lambda: w.login_btn_repetir.get_visible())
    checar(w.login_halo.estado == "erro" and "Request failed" in w.login_texto.get_label(),
           "login que falha não vale, mesmo com uma conta antiga guardada")
    (home / "falha").unlink()
    w.login_btn_repetir.emit("clicked")
    yield from ate(lambda: w.login_url)
    checar(w.login_btn_abrir.get_visible() and w.login_halo.estado == "espera", "tentar de novo recomeça")
    w._entrar_agente("grok")
    yield from ate(lambda: w.login_cx_codigo.get_visible() and (home / "grok.pid").exists())
    checar(w.login_aid == "grok" and w.login_codigo.get_label() == "43QR-P7M7", "código para conferir")
    pid = int((home / "grok.pid").read_text())
    w.login_dialog.force_close()
    yield from ate(lambda: not Path(f"/proc/{pid}").exists())
    checar(not Path(f"/proc/{pid}").exists() and w.login_dialog is None, "fechar encerra o programa")

    print("chave de API")
    w._entrar_agente("opencode")
    w._login_outras()
    w._login_pedir_chave("chave:groq", "Groq")
    checar(not w.login_btn_chave.get_sensitive(), "sem chave não entra")
    w.login_campo_chave.set_text("gsk_123456789")
    w.login_btn_chave.emit("clicked")
    yield from ate(lambda: w.login_btn_repetir.get_visible())
    checar((home / "chave").read_text().strip() == "gsk_123456789" and "gsk" not in (home / "args").read_text(),
           "a chave chega ao programa sem passar pela linha de comando")
    checar(w.login_halo.estado == "erro" and w.login_chave is None, "chave recusada avisa e é esquecida")
    w.login_dialog.force_close()

    print("rever")
    w._abrir_central("prefs")
    yield 0.5
    w.central_widgets["boasvindas"].emit("activated")
    checar(w.bv is not None and not w.central_aberta, "Preferências abre de novo")
    tecla(w, Gdk.KEY_Escape)
    yield 0.5
    checar(w.bv is None and w.pilha.get_child_by_name("boasvindas") is None, "Esc fecha")


class App(A.App):
    def do_command_line(self, cl):
        A.App.do_command_line(self, cl)
        w = self.props.active_window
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
        return 0


app = App()
app.set_application_id(f"com.simba.AgentesBoasVindasTeste{os.getpid()}")
app.run([sys.argv[0]])
print("RESULTADO:", f"{len(falhas)} falha(s)" if falhas else "OK", flush=True)
os.chdir("/")
