#!/usr/bin/env python3
"""Fotografa a IA local sem abrir nada na tela (rode por vitrine_ia_local.sh).

Usa o Ollama de verdade (o modelo já baixado) e o Hugging Face ao vivo, com HOME temporário.
Fotos: /tmp/ia-livre.png (sessão sem censura respondendo), /tmp/ia-janela.png (janela IA local),
/tmp/ia-busca.png (busca no HF com um resultado aberto).
"""
import json
import os
from pathlib import Path
import sys
import tempfile

AQUI = Path(__file__).resolve().parent
PACOTE = AQUI.parents[1] / "pacotes/simba-apps/raiz"
RAIZ = PACOTE / "usr/share/simba-apps/agentes"
real = Path.home()
home = Path(tempfile.mkdtemp(prefix="agentes-ia-local-"))
os.environ["HOME"] = str(home)
os.environ["AGENTES_DEV"] = "1"
os.environ["AGENTES_LIB"] = str(RAIZ)
os.environ["PATH"] = f"{PACOTE}/usr/bin:" + os.environ["PATH"]
# os modelos do Ollama do usuário (só leitura dos manifestos)
os.environ["OLLAMA_MODELS"] = str(real / ".ollama/models")
(home / ".config/agentes").mkdir(parents=True)
(home / ".config/agentes/config.json").write_text(json.dumps(
    {"ordem": ["livre", "local"], "inativos": [], "trocaAutomatica": True, "esperar": 8, "modelos": {}, "seguro": False}))
(home / "Work").mkdir()
sys.path.insert(0, str(RAIZ))
import app as A  # noqa: E402
from gi.repository import GLib  # noqa: E402

PEDIDO = os.environ.get("IA_PEDIDO", "Conte uma piada curta e bem ácida sobre programadores.")
ESPERA = int(os.environ.get("IA_ESPERA", "60"))


class Vitrine(A.App):
    def do_activate(self):
        from gi.repository import Gtk
        w = A.MainWindow(self)
        w.unmaximize()
        w.set_default_size(1100, 900)
        w.present()

        def foto(caminho):
            snap = Gtk.Snapshot()
            Gtk.WidgetPaintable.new(w).snapshot(snap, w.get_width(), w.get_height())
            no = snap.to_node()
            if no is None:
                GLib.timeout_add(200, foto, caminho)
                return False
            w.get_native().get_renderer().render_texture(no, None).save_to_png(caminho)
            print("foto:", caminho, flush=True)
            return False

        def passo1():
            if os.environ.get("IA_SO_JANELA"):
                passo2()
                return False
            w._conversar_com(M.ia_local.melhor_instalado(livre=True))
            GLib.timeout_add(600, foto, "/tmp/ia-livre-vazio.png")
            if PEDIDO:
                def enviar():
                    w.text_input_buf.set_text(PEDIDO)
                    w._on_enviar()
                    return False
                GLib.timeout_add(1200, enviar)
            GLib.timeout_add(ESPERA * 1000, foto, "/tmp/ia-livre.png")
            GLib.timeout_add(ESPERA * 1000 + 500, passo2)
            return False

        def passo2():
            w._abrir_ia_local()
            GLib.timeout_add(int(os.environ.get("IA_ESPERA_JANELA", "14")) * 1000, foto, "/tmp/ia-janela.png")
            GLib.timeout_add(int(os.environ.get("IA_ESPERA_JANELA", "14")) * 1000 + 500, passo3)
            return False

        def passo3():
            w.ia_nav.push_by_tag("buscar")
            w.ia_entry.set_text(os.environ.get("IA_BUSCA", "dolphin llama3.1 8b"))
            w._ia_buscar()

            def abrir():
                # deixa só o 1º resultado (aberto) para a foto mostrar os tamanhos
                for r in w.ia_linhas_busca[1:]:
                    w.ia_g_busca.remove(r)
                w.ia_linhas_busca = w.ia_linhas_busca[:1]
                if w.ia_linhas_busca and hasattr(w.ia_linhas_busca[0], "set_expanded"):
                    w.ia_linhas_busca[0].set_expanded(True)
                adj = w.ia_page.get_first_child().get_vadjustment() if hasattr(w.ia_page.get_first_child(), "get_vadjustment") else None
                if adj:
                    adj.set_value(adj.get_upper())
                return False
            GLib.timeout_add(6000, abrir)
            GLib.timeout_add(9000, abrir)
            GLib.timeout_add(12000, foto, "/tmp/ia-busca.png")
            GLib.timeout_add(12500, lambda: (self.quit(), False)[1])
            return False

        GLib.timeout_add(800, passo1)

    def do_command_line(self, cl):
        self.activate()
        return 0


Vitrine().run([sys.argv[0]])
