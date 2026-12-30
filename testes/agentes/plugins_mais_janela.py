"""Área Plugins: GitHub, Google Drive, Canva e Telegram do zero ao uso, na janela de verdade, com serviços de mentira.

    python3 testes/agentes/plugins_mais_janela.py [pasta das fotos] [claro|escuro] [LARGURAxALTURA]
Roda no compositor invisível (~/Work/simba-compositor), com casa e D-Bus próprios.
"""
import json
import os
from pathlib import Path
import threading
import time
import sys

AQUI = Path(__file__).resolve()
RAIZ = AQUI.parents[2] / "pacotes/simba-apps/raiz/usr"
if "--dentro" not in sys.argv:
    sys.path.insert(0, str(Path.home() / "Work/simba-compositor/testes"))
    from ambiente import Simba
    args = sys.argv[1:] + ["", "", ""][len(sys.argv) - 1:]
    s = Simba(tamanho=args[2] or "1366x900")
    fotos = args[0] or s.dir
    os.makedirs(fotos, exist_ok=True)
    casa = Path(s.dir) / "casa"
    (casa / ".config/agentes").mkdir(parents=True)
    (casa / ".config/agentes/config.json").write_text(json.dumps({"ordem": ["claude"], "inativos": []}))
    (casa / ".local/bin").mkdir(parents=True)
    (casa / ".local/bin/claude").write_text("#!/bin/sh\necho 2.1.0\n")
    (casa / ".local/bin/claude").chmod(0o755)
    try:
        env = dict(AGENTES_DEV="1", PATH=f"{casa}/.local/bin:/usr/bin", GSK_RENDERER="gl", GTK_A11Y="none", LANG="pt_BR.UTF-8",
                   AGENTES_LIB=str(RAIZ / "share/simba-apps/agentes"), CLAUDE_CONFIG_DIR=str(casa / ".claude"),
                   PYTHONDONTWRITEBYTECODE="1", TEMA=args[1] or "claro")
        for k in ("SIMBA_CHAT", "SIMBA_CHAT_CONVERSA", "SIMBA_NAVEGADOR", "CODEX_HOME"):
            s.env.pop(k, None)
        p = s.abrir(sys.executable, str(AQUI), fotos, "--dentro", env=env)
        p.wait(55)
        print("\n".join(li for li in s.registro().splitlines() if not li.startswith("simba")))
    finally:
        s.fechar()
    sys.exit(p.returncode)

fotos = sys.argv[1]
home = Path.home()
assert "/simba-" in str(home), home      # nunca a casa de verdade
sys.path[:0] = [str(RAIZ / "share/simba-apps/agentes"), str(AQUI.parent)]
import servicos_falsos as F  # noqa: E402
import app as A  # noqa: E402
import motor as M  # noqa: E402
import plugins as P  # noqa: E402
import plugins_ui as U  # noqa: E402
import skills as S  # noqa: E402
import plugins_mais as X  # noqa: E402
import plugins_mais_ui as Z  # noqa: E402
from gi.repository import Adw, GLib, Gtk  # noqa: E402

M.atualizar_modelos_vencidos = lambda: {}
A.MainWindow._instalar_padrao = lambda w: None
S.instalar = lambda *a, **k: {}
falhas, sites = [], []
U._abrir_site = lambda u: sites.append(u) or True
F.ligar(X)
CHAVE = "123456:" + "A" * 35

# gh de mentira: pede o Enter antes de abrir a página, como o verdadeiro
gh = home / ".local/bin/gh"
gh.write_text(f"""#!/bin/sh
case "$1 $2" in
"auth login") echo "! One-time code (AB12-CD34) copied to clipboard"; printf "Press Enter to open https://github.com/login/device in your browser... "; read x
  $BROWSER https://github.com/login/device; while [ ! -e {home}/gh-ok ]; do sleep 0.1; done; touch {home}/gh-conta;;
"auth logout") rm {home}/gh-conta {home}/gh-ok;;
"auth setup-git") touch {home}/gh-git;;
"api user") [ -e {home}/gh-conta ] || {{ echo "gh auth login" >&2; exit 4; }}; echo '{{"login":"ana","name":"Ana Souza"}}';;
"repo list") echo '[{{"nameWithOwner":"ana/receitas","description":"Site de receitas da família","visibility":"PRIVATE","url":"https://github.com/ana/receitas"}},{{"nameWithOwner":"ana/fotos","description":"","visibility":"PUBLIC","url":"https://github.com/ana/fotos"}}]';;
esac
""")
gh.chmod(0o755)


def checar(cond, msg):
    print(("  ok  " if cond else "  FALHOU  ") + msg, flush=True)
    if not cond:
        falhas.append(msg)


def ate(cond, limite=8):
    for _ in range(int(limite / 0.05)):
        if cond():
            return
        yield 0.05


def todos(w, tipo):
    if isinstance(w, tipo):
        yield w
    f = w.get_first_child()
    while f is not None:
        yield from todos(f, tipo)
        f = f.get_next_sibling()


def textos(w):
    return " | ".join(x.get_label() for x in todos(w, Gtk.Label) if x.get_mapped())


def foto(w, nome):
    yield 0.5
    pt = Gtk.WidgetPaintable.new(w)
    yield 0.2
    s = Gtk.Snapshot()
    pt.snapshot(s, w.get_width(), w.get_height())
    no = s.to_node()
    if no is not None:
        w.get_renderer().render_texture(no, None).save_to_png(f"{fotos}/{nome}.png")


def linha(w, titulo):
    return next(r for r in todos(w, Adw.ActionRow) if r.get_title().startswith(titulo))


def botao(w, rotulo):
    return next(b for b in todos(w, Gtk.Button) if b.get_label() == rotulo and b.get_mapped())


def roteiro(w):
    Adw.StyleManager.get_default().set_color_scheme(
        Adw.ColorScheme.FORCE_DARK if os.environ["TEMA"] == "escuro" else Adw.ColorScheme.FORCE_LIGHT)
    yield 0.8
    w._abrir_central("plugins")
    yield 0.4
    t = w.tela_plugins
    checar(all(p.nome in textos(t) for p in P.TODOS), "a lista mostra os cinco plugins")
    yield from foto(w, "1-lista")

    # GitHub
    t.ir("github")
    g = t.telas["github"]
    yield from ate(lambda: g.etapa == "entrar")
    g.btn_abrir.emit("clicked")
    yield from ate(lambda: sites)
    checar(sites == ["https://github.com/login/device"] and "AB12-CD34" in textos(g), f"GitHub: código na tela e página aberta ({sites})")
    yield from foto(w, "2-github-codigo")
    (home / "gh-ok").touch()
    yield from ate(lambda: g.etapa == "pronto" and "receitas" in textos(g))
    checar("Ana Souza" in textos(g) and "Privado" in textos(g) and (home / "gh-git").exists(), "GitHub: conectado, com os projetos")
    yield from foto(w, "3-github")
    g._sair()
    yield from ate(lambda: g.etapa == "entrar")
    checar(g.etapa == "entrar" and not X.GITHUB.disponivel(), "GitHub: sair volta ao começo")

    # Google Drive
    sites.clear()
    F.arquivo("backup-simba-conta", "Simba Conta.tar")
    F.arquivo("escolhido-0001", "Contrato do aluguel", "application/vnd.google-apps.document")
    t.ir("google-drive")
    d = t.telas["google-drive"]
    yield from ate(lambda: d.etapa == "entrar")
    yield from foto(w, "4-drive-entrar")
    d.btn_abrir.emit("clicked")
    yield from ate(lambda: sites)
    t.voltar(); t.ir("google-drive")  # noqa: E702
    checar(d.sessao is not None, "Drive: sair e voltar não perde o login")
    d._cancelar()
    checar(d.sessao is None and d.btn_abrir.get_sensitive(), "Drive: dá para cancelar")
    d.btn_abrir.emit("clicked")
    yield from ate(lambda: len(sites) == 2)
    threading.Thread(target=F.aprovar, args=(sites[-1],), kwargs={"error": "access_denied"}).start()
    yield from ate(lambda: d.situacao.tipo == "erro")
    checar("não foi permitido" in d.situacao.get_label(), "Drive: recusa explicada")
    d.btn_abrir.emit("clicked")
    yield from ate(lambda: len(sites) == 3)
    threading.Thread(target=F.aprovar, args=(sites[-1],)).start()
    yield from ate(lambda: d.etapa == "pronto" and "Nenhum arquivo ainda" in textos(d))
    checar("ana@exemplo.com" in textos(d) and "Simba Conta" not in textos(d), "Drive: conectado e o backup não aparece")
    d.btn_escolher.emit("clicked")
    yield from ate(lambda: len(sites) == 4)
    threading.Thread(target=F.aprovar, args=(sites[-1],), kwargs={"picked_file_ids": "escolhido-0001"}).start()
    yield from ate(lambda: "Contrato" in textos(d))
    checar("Escolhido por você" in textos(d) and not d.escolhendo, "Drive: arquivo escolhido entra na lista")
    yield from foto(w, "5-drive")
    next(b for b in todos(d.grupo, Gtk.Button) if b.get_icon_name() == "window-close-symbolic").emit("clicked")
    yield from ate(lambda: "Contrato" not in textos(d))
    checar("Contrato" not in textos(d), "Drive: tirar o acesso")

    # Canva
    t.ir("canva")
    c = t.telas["canva"]
    yield from ate(lambda: c.etapa == "entrar")
    c.btn_abrir.emit("clicked")
    yield from ate(lambda: len(sites) == 5)
    yield from foto(w, "6-canva-entrar")
    threading.Thread(target=F.aprovar, args=(sites[-1],)).start()
    yield from ate(lambda: c.etapa == "pronto")
    checar(c.etapa == "pronto" and X.CANVA.disponivel(), "Canva: conectado")
    yield from foto(w, "7-canva")

    # Telegram
    t.ir("telegram")
    g = t.telas["telegram"]
    yield from ate(lambda: g.etapa == "entrar")
    yield from foto(w, "8-telegram-chave")
    g.campo.set_text("qualquer coisa")
    g.btn_continuar.emit("clicked")
    yield from ate(lambda: g.situacao.tipo == "erro")
    checar("não parece a chave" in g.situacao.get_label(), "Telegram: chave errada explicada")
    g.campo.set_text("Use this token: " + CHAVE)
    g.btn_continuar.emit("clicked")
    yield from ate(lambda: g.novo)
    checar(list(todos(g, Gtk.Picture)) and "@teste_bot" in textos(g), "Telegram: mostra o código para o celular")
    yield from foto(w, "9-telegram-qr")
    F.T["updates"].append(F.mensagem(1, "/start " + g.novo["codigo"]))
    yield from ate(lambda: g.etapa == "pronto")
    checar("Ana" in textos(g), "Telegram: pareado")
    yield from foto(w, "10-telegram")
    g.btn_teste.emit("clicked")
    yield from ate(lambda: any("teste" in str(x) for x in F.T["enviados"]))
    checar(any("teste" in str(x) for x in F.T["enviados"]), "Telegram: mensagem de teste sai")
    t.voltar()
    yield 0.4
    yield from foto(w, "11-lista-pronta")
    checar(textos(t).count("Pronto") == 3 and len(P.instrucoes()) == 3, "três conectados na lista e nas instruções dos agentes")

    # a pergunta do agente respondida pelo celular
    w._fechar_central()
    yield 0.3
    type(w).is_active = lambda s: False
    w._trazer_janela = lambda: None
    veio = []
    w._adicionar_pergunta("Posso trocar o título?", ["Não", "Sim"], veio.append)
    yield from ate(lambda: any("Posso trocar" in str(x) for x in F.T["enviados"]))
    dado = json.loads(next(e for m, e in F.T["enviados"] if "Posso trocar" in str(e))["reply_markup"])["inline_keyboard"][1][0]["callback_data"]
    F.T["updates"].append({"update_id": 9, "callback_query": {"id": "c", "from": {"id": 42}, "data": dado}})
    yield from ate(lambda: veio)
    checar(veio == [{"ok": True, "resposta": "Sim"}] and not w.perguntas, f"pergunta respondida no celular ({veio})")
    n = len(F.T["enviados"])
    w._adicionar_pergunta("Outra?", ["A"], veio.append)
    yield from ate(lambda: len(F.T["enviados"]) > n)
    w.perguntas[0]["concluir"]("A")
    yield from ate(lambda: any("no computador" in str(x) for x in F.T["enviados"][n:]))
    checar(any("no computador" in str(x) for x in F.T["enviados"][n:]) and len(veio) == 2, "respondida no computador: o celular fica sabendo")
    n = len(F.T["enviados"])
    Z.avisar_no_celular("Claude", "Receitas", 60)
    Z.avisar_no_celular("Claude", "Receitas", 200)
    yield from ate(lambda: len(F.T["enviados"]) > n)
    yield 0.3
    checar(len(F.T["enviados"]) == n + 1, "avisa só resposta demorada")


class App(A.App):
    def do_activate(self):
        w = A.MainWindow(self)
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
app.set_application_id(f"com.simba.AgentesPluginsMaisTeste{os.getpid()}")
app.run([sys.argv[0]])
print("RESULTADO:", f"{len(falhas)} falha(s)" if falhas else "OK", flush=True)
os._exit(bool(falhas))
