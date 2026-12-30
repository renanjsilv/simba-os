"""Área Plugins › Higgsfield do zero ao vídeo pronto, na janela de verdade, com o programa de mentira.

    python3 testes/agentes/plugins_janela.py [pasta das fotos] [claro|escuro] [LARGURAxALTURA]
Roda no compositor invisível (~/Work/simba-compositor), com casa e D-Bus próprios.
"""
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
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
sys.path.insert(0, str(RAIZ / "share/simba-apps/agentes"))
import app as A  # noqa: E402
import motor as M  # noqa: E402
import plugins as P  # noqa: E402
import plugins_ui as U  # noqa: E402
import skills as S  # noqa: E402
import video  # noqa: E402
from gi.repository import Adw, GLib, Gtk  # noqa: E402

M.atualizar_modelos_vencidos = lambda: {}
A.MainWindow._instalar_padrao = lambda w: None
S.instalar = lambda *a, **k: {}
P.Vigia.INTERVALO = 0.4
H = P.HIGGSFIELD
falhas, sites = [], []
U._abrir_site = lambda u: sites.append(u) or True
mp4 = home / "v.mp4"
subprocess.run(["ffmpeg", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=640x360:r=24:d=2", "-pix_fmt", "yuv420p", str(mp4)], check=True)


class Resposta(io.BytesIO):
    headers = {}


P.urllib.request.urlopen = lambda *a, **k: Resposta(mp4.read_bytes())
P.Higgsfield.versao_nova = lambda s: "1.2.6"
tentativas = []


def instalar(self, avisar=lambda _t: None):
    tentativas.append(1)
    if len(tentativas) == 1:
        raise P.Erro("Não deu para baixar o Higgsfield. Confira a internet e tente de novo.", "rede")
    avisar("Baixando o programa oficial…")
    self.PASTA.mkdir(parents=True, exist_ok=True)
    shutil.copy(AQUI.parent / "higgsfield_falso.py", self.PROGRAMA)
    P._gravar(self.PASTA / "versao.json", {"versao": "1.2.5" if len(tentativas) == 2 else "1.2.6"})
    return self.versao()


P.Higgsfield.instalar = instalar


def estado(**k):
    a = home / "hf.json"
    d = json.loads(a.read_text()) if a.exists() else {}
    a.write_text(json.dumps(dict(d, **k)))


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


def roteiro(w):
    Adw.StyleManager.get_default().set_color_scheme(
        Adw.ColorScheme.FORCE_DARK if os.environ["TEMA"] == "escuro" else Adw.ColorScheme.FORCE_LIGHT)
    yield 0.8
    w._abrir_central("plugins")
    yield 0.4
    t = w.tela_plugins
    checar("Conectar" in textos(t), "a área Plugins mostra o Higgsfield para conectar")
    yield from foto(w, "1-lista")
    t.ir("higgsfield")
    hf = t.hf
    yield from ate(lambda: hf.etapa == "instalar")
    checar(hf.etapa == "instalar", "começa pela preparação")
    yield from foto(w, "2-comecar")
    hf.btn_instalar.emit("clicked")
    yield from ate(lambda: hf.situacao.tipo == "erro")
    checar("internet" in hf.situacao.get_label() and hf.btn_instalar.get_sensitive(), "sem internet: explica e deixa tentar de novo")
    hf.btn_instalar.emit("clicked")
    yield from ate(lambda: hf.etapa == "entrar")
    checar(hf.etapa == "entrar", "depois de preparar vai sozinho para o login")
    hf.btn_abrir.emit("clicked")
    yield from ate(lambda: sites)
    checar(sites == ["https://clerk.higgsfield.ai/oauth/authorize?a=1&b=2"], f"abre o site oficial ({sites})")
    yield from foto(w, "3-entrar")
    t.voltar(); t.ir("higgsfield")  # noqa: E702
    yield 0.3
    checar(hf.sessao is not None and "Esperando" in hf.situacao.get_label(), "sair e voltar não perde o login em andamento")
    estado(espacos=[{"id": "a", "name": "Casa", "plan_type": "pro", "credits": 90}, {"id": "b", "name": None, "plan_type": "free", "credits": 0}])
    (home / "aprovado").touch()
    yield from ate(lambda: hf.etapa == "espaco" and "Casa" in textos(hf))
    checar("Pro · 90 créditos" in textos(hf) and "Pessoal" in textos(hf), "dois espaços: pergunta qual paga")
    yield from foto(w, "4-espaco")
    next(r for r in todos(hf, Adw.ActionRow) if r.get_title() == "Casa").emit("activated")
    yield from ate(lambda: hf.etapa == "pronto")
    yield 0.3
    checar(hf.etapa == "pronto" and "plano gratuito não cria" in textos(hf), "conectado; plano gratuito avisa e mostra os planos")
    hf._por_texto("Um gato astronauta")
    yield from ate(lambda: "Custa" in hf.lbl_custo.get_label())
    checar("35 créditos" in hf.lbl_custo.get_label() and not hf.btn_criar.get_sensitive() and hf.btn_planos.get_visible(),
           f"custo maior que o saldo não deixa criar ({hf.lbl_custo.get_label()})")
    yield from foto(w, "5-sem-creditos")
    estado(creditos=60, plano="basic")
    hf.lido = 0
    w._plugins_foco()
    if not w.is_active():
        hf.atualizar()
    yield from ate(lambda: hf.conta["creditos"] == 60)
    yield 0.2
    checar(hf.btn_criar.get_sensitive() and "gratuito" not in textos(hf), "assinou o plano: a tela libera sozinha")
    hf.op_modelo.set_selected(1)
    checar(not hf.btn_criar.get_sensitive(), "mudou a opção: espera o custo novo")
    yield from ate(lambda: hf.btn_criar.get_sensitive())
    checar("7,5 créditos" in hf.lbl_custo.get_label(), f"custo novo ({hf.lbl_custo.get_label()})")
    checar(hf._prompt() == "Um gato astronauta", "atualizar a conta não apaga o que foi escrito")
    yield from foto(w, "6-pronto-para-criar")
    hf.btn_criar.emit("clicked")
    hf.btn_criar.emit("clicked")
    yield from ate(lambda: H.trabalhos())
    yield from ate(lambda: list(todos(hf, video.QuadroVideo)), 12)
    q = list(todos(hf, video.QuadroVideo))
    checar(len(q) == 1 and len(H.trabalhos()) == 1, f"dois cliques, um vídeo só ({len(q)}, {len(H.trabalhos())})")
    checar(Path(H.trabalhos()[0]["arquivo"]).stat().st_size == mp4.stat().st_size, "arquivo salvo na pasta de vídeos")
    q[0].botao.emit("clicked")
    yield from ate(lambda: q[0].media and q[0].media.get_timestamp() > 300_000)
    checar(q[0].media and q[0].media.get_timestamp() > 300_000, "o vídeo toca na tela")
    hf.atualizar()
    yield 0.6
    checar(q[0].media is not None and q[0].get_root() is not None, "atualizar a lista não para o vídeo")
    v = hf.rolagem.get_vadjustment()
    v.set_value(hf.cx_videos.compute_bounds(hf.corpo)[1].get_y() - 20)
    yield from foto(w, "7-video")
    v.set_value(v.get_upper())
    yield from foto(w, "8-ajustes")
    checar(hf.btn_atualizar.get_visible(), "avisa que há versão nova do programa")
    hf.btn_atualizar.emit("clicked")
    yield from ate(lambda: not hf.btn_atualizar.get_visible())
    checar("1.2.6" in hf.linha_versao.get_subtitle(), "atualiza o programa")
    checar(any("simba-plugins" in x for x in P.instrucoes()), "os agentes ficam sabendo do plugin")
    # criar com a Central fechada: o pedido continua
    estado(falha="Insufficient credits")
    hf._enviar()
    yield from ate(lambda: not hf.enviando)
    checar("não são suficientes" in hf.lbl_custo.get_label(), "recusa do servidor aparece em português")
    estado(falha="")
    hf._enviar()
    yield from ate(lambda: len(H.trabalhos()) == 2)
    w._fechar_central()
    yield 0.6
    checar(w.tela_plugins is None, "a Central fechou")
    yield from ate(lambda: not H.pendentes(), 12)
    checar(not H.pendentes() and all(x.get("arquivo") for x in H.trabalhos()), "o segundo vídeo chegou com a tela fechada")
    w._abrir_central("plugins")
    yield 0.4
    t = w.tela_plugins
    checar("Pronto" in textos(t), "a lista mostra Pronto")
    t.ir("higgsfield")
    yield from ate(lambda: t.hf.etapa == "pronto")
    next(r for r in todos(t.hf, Adw.ActionRow) if r.get_title().startswith("Crie um vídeo")).emit("activated")
    yield 0.5
    checar(not w.central_aberta and w._texto_escrito().startswith("Crie um vídeo de 5"), "exemplo vai para o campo do chat")
    yield from foto(w, "9-chat")
    w._abrir_central("plugins")
    yield 0.4
    w.tela_plugins.ir("higgsfield")
    yield 0.6
    _ = [w._central_voltar_passo(), w._central_voltar_passo()]
    checar(_ == [True, False], "Esc volta à lista e depois fecha")
    H.remover()
    checar(not H.instalado() and not P.instrucoes() and list(H.pasta_videos().glob("*.mp4")), "remover tira tudo, menos os vídeos")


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
app.set_application_id(f"com.simba.AgentesPluginsTeste{os.getpid()}")
app.run([sys.argv[0]])
print("RESULTADO:", f"{len(falhas)} falha(s)" if falhas else "OK", flush=True)
os._exit(bool(falhas))
