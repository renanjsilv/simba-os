#!/usr/bin/env python3
"""Fotografa o assistente "Sem censura na nuvem", a Central e a tela de login sem abrir nada
na tela (rode por vitrine_nuvem.sh). HOME temporário; o Kaggle é aberto de verdade só nas
páginas públicas, e a chave usada é falsa (testa o caminho de erro). O "claude" do login é
um script falso, para não abrir login nenhum de verdade.

Fotos em /tmp/nuvem-*.png.
"""
import json
import os
from pathlib import Path
import sys
import tempfile

AQUI = Path(__file__).resolve().parent
PACOTE = AQUI.parents[1] / "pacotes/simba-apps/raiz"
RAIZ = PACOTE / "usr/share/simba-apps/agentes"
home = Path(tempfile.mkdtemp(prefix="agentes-nuvem-"))
falsos = home / "bin"
falsos.mkdir()
(falsos / "claude").write_text("#!/bin/sh\n[ \"$1\" = --version ] && { echo 9.9.9; exit 0; }\n"
                               "echo 'Opening browser to sign in…'; echo 'https://claude.ai/oauth/authorize?code=teste';"
                               " sleep 2; echo 'Login successful.'; exit 0\n")
(falsos / "claude").chmod(0o755)
os.environ["HOME"] = str(home)
os.environ["AGENTES_DEV"] = "1"
os.environ["AGENTES_LIB"] = str(RAIZ)
os.environ["PATH"] = f"{falsos}:{PACOTE}/usr/bin:/usr/bin"
(home / ".config/agentes").mkdir(parents=True)
(home / ".config/agentes/config.json").write_text(json.dumps(
    {"ordem": ["claude", "opencode"], "inativos": [], "trocaAutomatica": True, "esperar": 8, "modelos": {},
     "seguro": False}))
(home / ".local/state/agentes").mkdir(parents=True)
(home / ".local/state/agentes/padrao-instalado").write_text("1")
(home / "Work").mkdir()
sys.path.insert(0, str(RAIZ))
import app as A  # noqa: E402
from gi.repository import GLib, Gtk  # noqa: E402

PASSOS = []


class Vitrine(A.App):
    def do_command_line(self, _cl):
        self.do_activate()
        return 0

    def do_activate(self):
        # no Broadway as animações de abrir diálogo param depois do 1º: sem animação, sai igual
        Gtk.Settings.get_default().set_property("gtk-enable-animations", False)
        w = A.MainWindow(self)
        w.unmaximize()
        w.set_default_size(1024, 760)
        w.present()

        def foto(nome, tentativa=0):
            snap = Gtk.Snapshot()
            Gtk.WidgetPaintable.new(w).snapshot(snap, w.get_width(), w.get_height())
            d = w.get_visible_dialog()
            if d is not None and nome.startswith(("9", "10", "11", "12", "13")):
                print("  diálogo", type(d).__name__, d.get_width(), d.get_height(), d.get_mapped(),
                      d.get_child().get_width() if d.get_child() else None, flush=True)
            if d is not None and d.get_width() > 0:
                # o diálogo pode não entrar na foto da janela: desenha por cima, centralizado
                from gi.repository import Graphene
                snap.save()
                snap.translate(Graphene.Point().init((w.get_width() - d.get_width()) / 2,
                                                     (w.get_height() - d.get_height()) / 2))
                Gtk.WidgetPaintable.new(d).snapshot(snap, d.get_width(), d.get_height())
                snap.restore()
            no = snap.to_node()
            if no is None:
                if tentativa < 15:
                    GLib.timeout_add(200, foto, nome, tentativa + 1)
                return False
            w.get_native().get_renderer().render_texture(no, None).save_to_png(f"/tmp/nuvem-{nome}.png")
            print("foto:", f"/tmp/nuvem-{nome}.png", flush=True)
            return False

        def pagina():
            return w.nuvem_nav.get_visible_page().get_tag() if w.nuvem_dialog else None

        def token_falso():
            w.nuvem_row_usuario.set_text("usuario-teste")
            w.nuvem_row_token.set_text("KGAT_00000000000000000000falso")
            w._nuvem_conferir()

        def configurado_falso():
            (home / ".kaggle").mkdir(exist_ok=True)
            (home / ".kaggle/access_token").write_text("KGAT_00000000000000000000falso")
            import ia_nuvem as N
            c = N.config()
            c["usuario"] = "usuario-teste"
            N.gravar_config(c)
            A.M.ativar_ia_nuvem()
            w._carregar_agentes()

        roteiro = [
            (2, lambda: w._abrir_nuvem()),
            (1, lambda: foto("1-inicio")),
            (0, lambda: w._nuvem_ir_login()),
            (9, lambda: (foto("2-login"), print("página:", pagina(), w.nuvem_web.get_uri(), flush=True))),
            (0, lambda: w._nuvem_ir_telefone() if w.nuvem_nav.get_visible_page().get_tag() == "login" else None),
            (6, lambda: foto("3-telefone")),
            (0, lambda: w._nuvem_ir_token()),
            (4, lambda: foto("4-token")),
            (0, token_falso),
            (12, lambda: (foto("5-token-erro"), print("erro mostrado:", w.nuvem_lbl_token.get_label(), flush=True))),
            (0, lambda: w._nuvem_ir_modelo()),
            (20, lambda: foto("6-modelo")),
            (0, lambda: w._nuvem_ir_pronto()),
            (1, lambda: foto("7-pronto")),
            (0, lambda: w.nuvem_dialog.close()),
            (1, configurado_falso),
            (1, lambda: w._abrir_sessao_nuvem()),
            (5, lambda: (foto("8-chat-barra"), print("barra:", w.barra_nuvem_lbl.get_label(),
                                                      w.barra_nuvem_btn.get_label(), flush=True))),
            (0, lambda: w._abrir_nuvem()),
            (6, lambda: foto("9-painel")),
            (0, lambda: w.nuvem_dialog.close()),
            (1, lambda: w._abrir_central()),
            (1, lambda: foto("10-central-instantanea")),
            (8, lambda: foto("11-central")),
            (0, lambda: w.central_dialog.close()),
            (1, lambda: w._entrar_agente("claude")),
            (1, lambda: foto("12-login-rodando")),
            (5, lambda: (foto("13-login-fim"), print("login:", w.login_status.get_label(), flush=True))),
            (0, lambda: self.quit()),
        ]

        def proximo(i=0):
            if i >= len(roteiro):
                return False
            espera, acao = roteiro[i]
            try:
                acao()
            except Exception as e:  # noqa: BLE001
                import traceback
                traceback.print_exc()
                print("FALHOU no passo", i, e, flush=True)
            GLib.timeout_add(max(200, espera * 1000), proximo, i + 1)
            return False

        GLib.timeout_add(1500, proximo)


Vitrine().run([])
