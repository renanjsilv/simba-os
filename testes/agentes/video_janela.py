"""Vídeo e GIF tocando na conversa e no painel ao lado, na janela de verdade.

    python3 testes/agentes/video_janela.py [pasta das fotos]
Roda no compositor invisível (~/Work/simba-compositor), com casa e D-Bus próprios.
"""
import json
import os
from pathlib import Path
import subprocess
import sys

AQUI = Path(__file__).resolve()
RAIZ = AQUI.parents[2] / "pacotes/simba-apps/raiz/usr"
if "--dentro" not in sys.argv:
    sys.path.insert(0, str(Path.home() / "Work/simba-compositor/testes"))
    from ambiente import Simba
    s = Simba(tamanho="1366x768")
    fotos = sys.argv[1] if len(sys.argv) > 1 else s.dir
    os.makedirs(fotos, exist_ok=True)
    casa = Path(s.dir) / "casa"
    (casa / ".config/agentes").mkdir(parents=True)
    (casa / ".config/agentes/config.json").write_text(json.dumps({"ordem": ["claude"], "inativos": []}))
    (casa / ".local/bin").mkdir(parents=True)
    (casa / ".local/bin/claude").write_text("#!/bin/sh\necho 2.1.0\n")
    (casa / ".local/bin/claude").chmod(0o755)
    try:
        env = dict(AGENTES_DEV="1", PATH=f"{casa}/.local/bin:/usr/bin", GSK_RENDERER="gl", GTK_A11Y="none", LANG="pt_BR.UTF-8",
                   AGENTES_LIB=str(RAIZ / "share/simba-apps/agentes"), CLAUDE_CONFIG_DIR=str(casa / ".claude"))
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
import anexos  # noqa: E402
import motor as M  # noqa: E402
import video  # noqa: E402
from gi.repository import GLib, Gtk  # noqa: E402

M.atualizar_modelos_vencidos = lambda: {}
A.MainWindow._instalar_padrao = lambda w: None
falhas = []
cid = "teste-video"
pasta = A.CONVERSAS / "imagens" / cid
pasta.mkdir(parents=True)


def ff(nome, *a):
    subprocess.run(["ffmpeg", "-v", "error", "-y", *a, str(pasta / nome)], check=True)


fonte = ["-f", "lavfi", "-i", "testsrc2=s=1000x640:r=30:d=4"]
ff("a.mp4", *fonte, "-c:v", "libx264", "-pix_fmt", "yuv420p")
ff("b.webm", "-f", "lavfi", "-i", "testsrc=s=360x640:r=30:d=1", "-c:v", "libvpx-vp9", "-cpu-used", "8")
ff("c.gif", "-f", "lavfi", "-i", "testsrc=s=400x240:r=10:d=1")
(pasta / "ruim.mp4").write_bytes(b"isto nao e um video" * 90)
ff("fixa.gif", "-f", "lavfi", "-i", "color=red:s=300x200", "-frames:v", "1")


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


def foto(w, nome):
    yield 0.4
    pt = Gtk.WidgetPaintable.new(w)
    yield 0.2
    s = Gtk.Snapshot()
    pt.snapshot(s, w.get_width(), w.get_height())
    no = s.to_node()
    if no is not None:
        w.get_renderer().render_texture(no, None).save_to_png(f"{fotos}/{nome}.png")


def roteiro(w):
    yield 0.8
    msgs = [{"tipo": "user", "texto": "me mostre a prévia"},
            {"tipo": "assistant", "agente": "claude", "texto": "Pronto, aqui está.", "resultado": [
                {"arquivo": str(pasta / n), "legenda": leg} for n, leg in
                (("a.mp4", "Prévia"), ("b.webm", "Em pé"), ("c.gif", "GIF"), ("fixa.gif", "Parada"), ("ruim.mp4", "Quebrado"))]}]
    arq = A.CONVERSAS / f"{cid}.json"
    arq.write_text(json.dumps({"id": cid, "titulo": "Vídeo", "mensagens": msgs, "agente": "claude"}))
    w._carregar_conversa(next(c for c in w._listar_conversas() if c["id"] == cid), None)
    yield 1.5
    qs = list(todos(w.box_mensagens, video.QuadroVideo))
    checar([q.arq.name for q in qs] == ["a.mp4", "b.webm", "c.gif", "ruim.mp4"], f"vídeos e GIF animado viram player; GIF parado não ({[q.arq.name for q in qs]})")
    a, b, c, ruim = qs
    checar(all(q.media is None for q in qs), "nada é aberto antes do play")
    checar(a.foto.get_paintable().get_intrinsic_width() == 1000, "capa do vídeo aparece")
    checar(500 <= a.get_width() <= 560 and a.foto.get_height() == 340, f"tamanho na conversa ({a.get_width()}×{a.foto.get_height()})")
    checar(b.foto.get_height() == 340 and b.get_width() <= 290, f"vídeo em pé não fica largo ({b.get_width()})")
    y = [q.get_height() for q in qs]
    w.scroller.get_vadjustment().set_value(0)
    yield from foto(w, "1-capa")
    a.botao.emit("clicked")
    yield from ate(lambda: a.media and a.media.get_timestamp() > 700_000)
    checar(a.media and a.media.get_timestamp() > 700_000, "play: o vídeo anda dentro da conversa")
    checar(a.controles.get_visible() and not a.botao.get_visible(), "barra de tempo no lugar do botão")
    checar(a.media.get_duration() == 4_000_000, "duração certa")
    yield from foto(w, "2-tocando")
    checar([q.get_height() for q in qs][1:] == y[1:] and abs(a.get_height() - y[0]) <= 4, f"a conversa não pula ao tocar ({y[0]} → {a.get_height()})")
    # a resposta terminou/salvou de novo enquanto ele assiste
    c.botao.emit("clicked")
    yield from ate(lambda: c.media and c.media.get_timestamp() > 0)
    checar(c.media.get_playing() and not a.media.get_playing(), "GIF toca, e o outro vídeo pausa")
    yield 1.6
    checar(c.media.get_playing(), "GIF repete sozinho")
    b.botao.emit("clicked")
    yield from ate(lambda: b.media and b.media.get_ended(), 6)
    checar(b.media.get_ended() and b.botao.get_visible(), "webm toca até o fim e o play volta")
    b.botao.emit("clicked")
    yield from ate(lambda: b.media.get_playing() and b.media.get_timestamp() < 900_000, 3)
    checar(b.media.get_playing(), "play de novo recomeça")
    ruim.botao.emit("clicked")
    yield from ate(lambda: ruim.media is None and "player" in ruim.aviso.get_label())
    checar("player" in ruim.aviso.get_label() and ruim.aviso.get_visible(), "arquivo que não toca avisa")
    abertos, abrir = [], anexos.abrir
    anexos.abrir = abertos.append
    a.btn_abrir.emit("clicked")
    anexos.abrir = abrir
    checar(abertos == [pasta / "a.mp4"], "botão abre no player do computador")
    erro = w.painel_codigo.mostrar_arquivo(str(pasta / "a.mp4"))
    checar(erro is None, f"painel ao lado aceita vídeo ({erro})")
    q = w.painel_codigo.pilha.get_child_by_name("video")
    checar(q is not None and w.painel_codigo.pilha.get_visible_child_name() == "video", "o painel mostra o player")
    checar(w.painel_codigo.mostrar_arquivo(str(home / ".config/agentes/config.json")) is None
           and w.painel_codigo.pilha.get_child_by_name("video") is None, "abrir outro arquivo tira o vídeo do painel")
    # resultado pedido pelo agente, sem recriar o que está tocando
    destino = anexos.guardar_resultado(pasta / "a.mp4", pasta)
    checar(destino is not None and destino.stat().st_size == (pasta / "a.mp4").stat().st_size, "simba-chat resultado guarda vídeo")
    a.botao.emit("clicked")
    yield 0.5
    m = a.media
    w._nova_conversa_do_historico()
    yield 0.5
    checar(not m.get_playing(), "trocar de conversa para o vídeo")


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
app.set_application_id(f"com.simba.AgentesVideoTeste{os.getpid()}")
app.run([sys.argv[0]])
print("RESULTADO:", f"{len(falhas)} falha(s)" if falhas else "OK", flush=True)
os._exit(bool(falhas))
