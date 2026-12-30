"""Boas-vindas na janela de verdade, no compositor invisível (~/Work/simba-compositor).

    janela.py navegar | parado | pressa | fotos [pasta] [idioma]      GSK_RENDERER=gl|vulkan
navegar: troca de telas, botões e pausas com a placa "zerada"; parado: com as animações desligadas.
"""
import os
from pathlib import Path
import sys
import time

AQUI = Path(__file__).resolve()
U = AQUI.parents[2] / "pacotes/simba-apps/raiz/usr/share/simba-apps"
modo = sys.argv[1]
if "--dentro" not in sys.argv:
    sys.path.insert(0, str(Path.home() / "Work/simba-compositor/testes"))
    from ambiente import Simba
    s = Simba(tamanho="1366x768")
    t = Path(s.dir) / "casa/.local/state/simba/current/theme"
    t.mkdir(parents=True)
    (t / "colors.toml").write_text('background = "#121212"\nforeground = "#ececec"\naccent = "#8a8a8a"\n')
    (t.parent / "theme.name").write_text("black")
    lingua = sys.argv[3] if len(sys.argv) > 3 else "pt_BR"
    env = dict(LANG=lingua + ".UTF-8", LC_ALL=lingua + ".UTF-8", GTK_A11Y="none", GSK_RENDERER=os.environ.get("GSK_RENDERER", "gl"),
               PATH=s.dir + "/bin:/usr/bin")     # XDG_CACHE_HOME falso: placa sem nada pronto, como no 1º uso
    try:
        p = s.abrir(sys.executable, str(AQUI), *sys.argv[1:3], *(["-"] if len(sys.argv) < 3 else []), "--dentro", env=env)
        p.wait(55)
        print("\n".join(li for li in s.registro().splitlines() if not li.startswith("simba")))
    finally:
        s.fechar()
    sys.exit(p.returncode)

assert "/simba-" in os.environ["HOME"]
sys.path[:0] = [str(U / "boas-vindas")]
import builtins  # noqa: E402,F401
fonte = (U / "boas-vindas/app.py").read_text().replace('"/usr/share/simba-apps/idiomas"', repr(str(U / "idiomas")))
import types  # noqa: E402
A = types.ModuleType("bv")
A.__file__ = str(U / "boas-vindas/app.py")
exec(compile(fonte, A.__file__, "exec"), A.__dict__)
K = A.K
from gi.repository import Gdk, GLib, Gtk  # noqa: E402

A.Janela.opencode_conferir = lambda w: w.oc_status.set_label("OpenCode 2.7.0")
A.redes_wifi = lambda: [("Casa", 90, True, True), ("Casa 5G", 78, True, False)]
A.internet_ok = lambda: True
A.Janela.aquecer_navegador = A.Janela.atualizar_conta = lambda *a, **k: None
A.primeiro_nome = lambda: "Renan"
A.achar_desktop = lambda *n: n[0]
chamados, falhas = [], []
A.rodar = lambda cmd: (chamados.append(cmd[0]), True)[1]


def checar(c, m):
    print(("  ok  " if c else "  FALHOU  ") + m, flush=True)
    if not c:
        falhas.append(m)


def todos(w):
    yield w
    f = w.get_first_child()
    while f:
        yield from todos(f)
        f = f.get_next_sibling()


def foto(w, nome):
    w._pt = getattr(w, "_pt", None) or Gtk.WidgetPaintable.new(w)
    s = Gtk.Snapshot()
    w._pt.snapshot(s, w.get_width(), w.get_height())
    w.get_renderer().render_texture(s.to_node(), None).save_to_png(f"{sys.argv[2]}/{nome}.png")


def ate(c, s=8):
    for _ in range(int(s / .05)):
        if c():
            return
        yield .05


def roteiro(w):
    t0 = time.monotonic()
    if modo == "navegar":
        yield 1.0
        checar(w.cenas[0][0].t > 0.5, "a animação começa na hora")
        yield from ate(lambda: getattr(w, "preparada", False), 15)
        checar(getattr(w, "preparada", False), f"efeitos preparados em {time.monotonic() - t0:.2f} s ({type(w.get_renderer()).__name__})")
    nomes = list(w.PAG)
    ligadas = lambda: [nomes[i] for i, cs in enumerate(w.cenas) for c in cs if c.ativa]  # noqa: E731
    if modo == "pressa":      # sai clicando antes de o preparo acabar
        for i in range(1, 12):
            yield .9
            w.proximo.emit("clicked")
        yield 1.2
        checar(round(w.carrossel.get_position()) == 11 and all(s.f == 1 for s in w.surgem[11])
               and not any(c.fixo is not None for cs in w.cenas for c in cs), "com pressa: chega ao fim, tudo à vista")
        return
    if modo == "fotos":
        os.makedirs(sys.argv[2], exist_ok=True)
        for n, i in w.PAG.items():
            w.carrossel.scroll_to(w.carrossel.get_nth_page(i), False)
            yield 1.0
            for c in w.cenas[i]:
                c.fixo = c.QUADRO
                c.queue_draw()
            yield .15
            foto(w, f"{i:02}-{n}")
        return
    if modo == "parado":
        for i in range(12):
            yield .15
            checar(round(w.carrossel.get_position()) == i and all(s.f == 1 for s in w.surgem[i])
                   and all(c.t == K.PARADO and not c._tick for c in w.cenas[i]), f"{nomes[i]}: quadro final, sem movimento")
            if i < 11:
                w.ir(1)
        return
    pausas, ult = [], [0]

    def quadro(_w, r):
        a = r.get_frame_time() / 1e3
        if ult[0] and a - ult[0] > 150:
            pausas.append((round(a - ult[0]), nomes[round(w.carrossel.get_position())], round(w.carrossel.get_position(), 2)))
        ult[0] = a
        return True
    w.add_tick_callback(quadro)
    yield .8
    checar(ligadas() == ["inicio"], f"só a 1ª cena anima ({ligadas()})")
    for i in range(1, 12):
        w.proximo.emit("clicked")
        yield 1.0
        lig = set(ligadas())
        checar(round(w.carrossel.get_position()) == i and lig <= {nomes[i]} and all(s.f == 1 or s._id for s in w.surgem[i]),
               f"{nomes[i]}: chegou, só ela anima, textos entraram")
    checar(not getattr(w, "teclas_id", 0), "teclas dos atalhos param fora da página")
    checar(max((p[0] for p in pausas), default=0) < 400, f"sem travar na troca de telas (acima de 150 ms: {pausas})")
    w.tecla(None, Gdk.KEY_Left, 0, Gdk.ModifierType(0))
    yield .8
    checar(round(w.carrossel.get_position()) == 10 and w.teclas_id, "seta volta, e os atalhos animam")
    for _ in range(3):
        w.ir(-1)
        yield .1
    yield 1.2
    checar(round(w.carrossel.get_position()) == 7 and set(ligadas()) == {"agentes"}, f"cliques rápidos: 3 telas exatas ({ligadas()})")
    for b in todos(w.carrossel):
        if isinstance(b, Gtk.Button) and b.has_css_class("acao") and b.get_visible() and b is not w.oc_atualizar and b is not w.conta_botao:
            b.emit("clicked")
    checar(chamados == ["explorador", "simba-remoto", "xdg-open", "draco", "simba-agentes", "simba-loja"] + ["gtk-launch"] * 4,
           f"botões abrem os programas ({chamados})")
    w.carrossel.scroll_to(w.carrossel.get_nth_page(11), False)
    yield .5
    w.proximo.emit("clicked")
    yield .5
    checar(os.path.exists(A.MARCADOR), "Começar a usar: fecha e não volta sozinha")


class App(A.App):
    def do_activate(self):
        if modo == "parado":
            Gtk.Settings.get_default().set_property("gtk-enable-animations", False)
        self.hold()
        w = A.Janela(self)
        w.present()
        g = roteiro(w)

        def anda():
            try:
                GLib.timeout_add(int(next(g) * 1000), anda)
            except StopIteration:
                self.quit()
            except Exception:  # noqa: BLE001
                import traceback
                traceback.print_exc()
                falhas.append("x")
                self.quit()
            return False
        GLib.timeout_add(20, anda)


App().run([])
print("RESULTADO:", f"{len(falhas)} falha(s)" if falhas else "OK", flush=True)
os._exit(bool(falhas))
