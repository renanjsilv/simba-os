"""Central de agentes e contas a mais, na janela de verdade (com CLIs falsas): navegar, ordenar,
testar, adicionar conta, entrar, usar e remover.

    testes/agentes/contas_janela.sh      CONTAS_FOTOS=/pasta grava as telas
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

RAIZ = Path(__file__).resolve().parents[2] / "pacotes/simba-apps/raiz/usr"
_tmp = tempfile.TemporaryDirectory(prefix="agentes-contas-")
home = Path(_tmp.name)
bin_ = home / ".local/bin"
bin_.mkdir(parents=True)
(bin_ / "claude").write_text(r'''#!/usr/bin/python3
import json, os, sys
from pathlib import Path
d = os.environ.get("CLAUDE_CONFIG_DIR")
if sys.argv[1:3] == ["auth", "login"]:
    quem = (Path(os.environ["HOME"]) / "quem").read_text()
    if quem == "espera":
        import time; time.sleep(60)
    j = Path(d or os.environ["HOME"]) / ".claude.json"
    c = json.loads(j.read_text()) if j.exists() else {}
    c["oauthAccount"] = {"accountUuid": quem, "organizationUuid": "o", "emailAddress": quem + "@exemplo.com"}
    j.write_text(json.dumps(c))
    (Path(d or os.environ["HOME"] + "/.claude") / ".credentials.json").write_text('{"claudeAiOauth": {"accessToken": "x"}}')
elif "-p" in sys.argv:
    print(json.dumps({"type": "system", "subtype": "init", "session_id": "s1", "model": "claude-haiku-5-5"}))
    print(json.dumps({"type": "assistant", "message": {"id": "m", "content": [{"type": "text", "text": f"pasta={d}"}]}}))
    print(json.dumps({"type": "result", "subtype": "success", "is_error": False, "result": f"pasta={d}", "session_id": "s1"}))
else:
    print("2.1.0")
''')
(bin_ / "claude").chmod(0o755)
for n in ("codex", "opencode", "grok"):
    (bin_ / n).write_text("#!/bin/sh\necho 1.0.0\n")
    (bin_ / n).chmod(0o755)
(home / "Work").mkdir()
(home / ".claude").mkdir()
(home / ".claude/.credentials.json").write_text('{"claudeAiOauth": {"accessToken": "x"}}')
(home / ".claude.json").write_text(json.dumps({"oauthAccount": {"accountUuid": "pessoal", "organizationUuid": "o",
                                                                "emailAddress": "pessoal@exemplo.com"}}))
(home / ".config/agentes").mkdir(parents=True)
(home / ".config/agentes/config.json").write_text(json.dumps({"ordem": ["claude", "copilot", "opencode", "pi", "codex", "grok"], "inativos": ["grok", "pi"]}))
os.environ.update(HOME=str(home), AGENTES_DEV="1", PATH=str(bin_),
                  AGENTES_LIB=str(RAIZ / "share/simba-apps/agentes"))
for k in ("CLAUDE_CONFIG_DIR", "CODEX_HOME", "XDG_CACHE_HOME", "SIMBA_CHAT", "SIMBA_NAVEGADOR"):
    os.environ.pop(k, None)
sys.path.insert(0, str(RAIZ / "share/simba-apps/agentes"))
import motor as M  # noqa: E402
import app as A  # noqa: E402
import titulos  # noqa: E402
from gi.repository import Adw, Gdk, GLib, Gtk  # noqa: E402

assert M.HOME == home
titulos.gerar = lambda m: None
M.ia_local.tem_modelo = lambda: False       # os modelos deste computador não entram no teste
M.ia_local.melhor_instalado = lambda livre=False: ""
M.atualizar_modelos_vencidos = lambda: {}
_run = subprocess.run


atualizados, recado = [], []


def run(cmd, *a, **k):   # a Central chama /usr/bin/agentes: usa o do repositório
    if list(cmd[:2]) == ["/usr/bin/agentes", "atualizar"]:   # nunca pelo mise de verdade
        atualizados.append(cmd[2])
        time.sleep(0.6)
        return subprocess.CompletedProcess(cmd, int(cmd[2] == "grok"), "", "")
    if cmd[0] == "/usr/bin/agentes":
        cmd = [sys.executable, str(RAIZ / "bin/agentes")] + list(cmd[1:])
    return _run(cmd, *a, **k)


subprocess.run = run
alertas, _novo = [], Adw.AlertDialog.new
Adw.AlertDialog.new = lambda *a: alertas.append(_novo(*a)) or alertas[-1]
falhas = []
FOTOS = os.environ.get("CONTAS_FOTOS")


def checar(cond, msg):
    print(("  ok  " if cond else "  FALHOU  ") + msg, flush=True)
    if not cond:
        falhas.append(msg)


def foto(w, nome):
    """Só com CONTAS_FOTOS; insiste porque no meio de uma animação não há quadro pronto."""
    if FOTOS and os.environ.get("CONTAS_GRIM"):
        yield 0.6
        _run(["/usr/bin/grim", f"{FOTOS}/{nome}.png"])
        return
    for _ in range(30 if FOTOS else 0):
        s = Gtk.Snapshot()
        Gtk.WidgetPaintable.new(w).snapshot(s, w.get_width(), w.get_height())
        no = s.to_node()
        if no is not None:
            w.get_native().get_renderer().render_texture(no, None).save_to_png(f"{FOTOS}/{nome}.png")
            return
        yield 0.1


def linhas(w, so_visiveis=False):
    out, i = [], 0
    while (x := w.central_lista.get_row_at_index(i)) is not None:
        if not so_visiveis or x.get_mapped():
            out.append(x.pagina)
        i += 1
    return out


def ate(cond, limite=12):
    """Espera a condição (em vez de um tempo fixo)."""
    for _ in range(int(limite / 0.1)):
        if cond():
            return
        yield 0.1


def roteiro(w):
    quem = home / "quem"
    avisar = w._toast_central
    w._toast_central = lambda t: (recado.append(t), avisar(t))
    yield 0.5
    print("telas da Central")
    agora = time.time()
    w.janelas_uso["claude"] = {"5h": 0.78, "7d": 0.31}
    w.janelas_volta["claude"] = {"5h": agora + 4800, "7d": agora + 3 * 86400}
    w._abrir_central()
    yield from ate(lambda: w.central_estado and not w.central_carregando and not w.central_pendente)
    checar(w.pilha.get_visible_child_name() == "central", "ocupa a janela inteira")
    menu = linhas(w)
    checar(menu[:2] == ["geral", "ag:claude"] and not {"ordem", "adicionar"} & set(menu), "menu com agentes, sem as páginas que saíram")
    checar(any("Codex" in p[1] for p in w._pendencias()), "Codex sem conta aparece no que pede atenção")
    checar(not any("OpenCode" in p[1] for p in w._pendencias()), "OpenCode grátis não pede conta")
    yield from ate(lambda: not w.pilha.get_transition_running())
    checar(not w.pilha.get_transition_running(), "troca de tela termina")
    yield from foto(w, "0-geral")
    checar(w._frase_ordem().startswith("No Automático, o Claude Code responde"), "frase da troca automática")
    checar([a["id"] for a in w._na_fila()] == ["claude", "opencode"], "fila só com quem está ligado e com conta")
    checar(w.central_widgets["troca"].get_active(), "a visão geral tem o interruptor da troca")
    w.central_widgets["troca"].set_active(False)
    yield from ate(lambda: M.ler_config(verificar=False)["trocaAutomatica"] is False)
    checar(M.ler_config(verificar=False)["trocaAutomatica"] is False, "desligar a troca grava")
    yield 0.4
    w.central_widgets["troca"].set_active(True)
    yield from ate(lambda: M.ler_config(verificar=False)["trocaAutomatica"] is True)

    print("atualizar tudo")
    yield from ate(lambda: not w.central_carregando and not w.central_refresh_id)
    for a in w.central_estado["agentes"]:
        if a["id"] in ("claude", "opencode", "grok"):
            a["atualizacao"] = {"pendente": True, "versao_atual": "1.0.0", "versao_nova": "1.1.0"}
    w._render_central()
    checar("tudo" in w.central_widgets and "3" in w.central_widgets["tudo"].get_label(), "botão com a quantidade")
    yield from foto(w, "0-atualizar")
    w.central_widgets["tudo"].emit("clicked")
    yield 0.2
    checar([p[3] for p in w._pendencias() if "versão nova" in p[1]].count(None) == 2, "um por vez, os outros na fila")
    yield from foto(w, "0-atualizando")
    yield from ate(lambda: w.central_lote is None)
    checar(atualizados == ["claude", "opencode", "grok"] and recado and "Grok" in recado[-1] and "Claude" not in recado[-1],
           f"atualizou os três em sequência e disse qual falhou ({atualizados}, {recado[-1:]})")
    yield from ate(lambda: not w.central_carregando and not w.central_refresh_id)
    w._soltar_agente("opencode", "claude", False)
    yield from ate(lambda: M.ler_config(verificar=False)["ordem"][0] == "opencode")
    checar(M.ler_config(verificar=False)["ordem"][:2] == ["opencode", "claude"], "arrastar grava a ordem")
    checar([a["id"] for a in w._na_fila()] == ["opencode", "claude"], "a fila mostra a ordem nova")
    w._mover_agente("opencode", 1)
    yield from ate(lambda: M.ler_config(verificar=False)["ordem"][0] == "claude")
    checar(M.ler_config(verificar=False)["ordem"][:2] == ["claude", "opencode"], "seta grava a ordem")
    w.central_busca.set_text("chatgpt")
    yield 0.4
    vis = [x for x in linhas(w, True)]
    checar(vis == ["ag:codex"], f"busca acha pelo assunto ({vis})")
    w.central_busca.set_text("")

    checar(not {"ag:copilot", "ag:pi"} & set(menu) and not set(M.APOSENTADOS)
           & {x["id"] for x in w.central_estado["agentes"]}, "os agentes aposentados não aparecem")

    print("telas que eram janelas à parte")
    for nome, pronto in (("uso", lambda: isinstance(w.uso_rolagem.get_child(), Gtk.Viewport)),
                         ("ia", lambda: w.ia_info), ("nuvem", lambda: w.nuvem_aberta),
                         ("skills", lambda: w.tela_skills.estado.get_label()), ("prefs", lambda: True)):
        w._central_ir(nome)
        yield from ate(pronto, 6)
        yield 0.3 if not FOTOS else 1.5
        visivel = w.central_corpo.get_visible_child_name()
        checar(bool(pronto()) and visivel == (nome if nome != "prefs" else "telas") and w.get_visible_dialog() is None
               and w.central_lista.get_selected_row().pagina == nome, f"{nome}: abre dentro da Central")
        yield from foto(w, "8-" + nome)
    w._central_ir("nuvem")
    w._nuvem_ir_pronto()
    w._on_window_key_pressed(None, Gdk.KEY_Escape, 0, Gdk.ModifierType(0))
    checar(w.central_aberta and w.nuvem_nav.get_visible_page().get_tag() == "inicio", "Esc volta um passo, sem sair")
    w._gravar_pref("avisarFim", False)
    w._pasta_inicial(str(home / ".config"))
    checar(json.loads((home / ".config/agentes/janela.json").read_text())["pastaInicial"] == str(home / ".config")
           and w._pref("avisarFim", True) is False, "preferências gravadas")
    w.btn_seguro.set_active(True)
    checar(M.ler_config(verificar=False)["seguro"] is True, "somente leitura é o mesmo ajuste do chat")
    w.btn_seguro.set_active(False)
    w._fechar_central()
    yield 0.6
    checar(not w.nuvem_aberta and not w.ia_aberta and w.central_corpo.get_child_by_name("uso") is None, "fechar libera as telas")
    w._abrir_painel_uso()
    yield 0.5
    checar(w.central_corpo.get_visible_child_name() == "uso", "botão do chat abre direto na tela")
    yield from ate(lambda: not w.central_carregando and not w.central_pendente)

    print("página do agente")
    w._central_ir("ag:codex")
    checar("teste" not in w.central_widgets, "sem conta: oferece entrar, não testar")
    w._central_ir("ag:claude")
    yield 0.4
    checar("pessoal@exemplo.com" in w.central_widgets["conta"].get_subtitle(), "e-mail da conta principal")
    r = M.testar("claude")
    checar(r["ok"] and "pasta=None" in r["texto"], "Testar: responde")
    w.central_widgets["usar"].set_active(False)
    yield from ate(lambda: "claude" in M.ler_config(verificar=False)["inativos"])
    checar("claude" in M.ler_config(verificar=False)["inativos"], "desligar grava")
    yield 0.5
    w.central_widgets["usar"].set_active(True)
    yield from ate(lambda: "claude" not in M.ler_config(verificar=False)["inativos"])
    yield from ate(lambda: not w.central_carregando and not w.central_refresh_id)
    velho = json.loads(json.dumps(w.central_estado))   # leitura começada antes do clique, que chega depois
    antes = w.central_mudancas
    for ligado in (False, True, False):
        w.central_widgets["usar"].set_active(ligado)
    w._central_recebeu(velho, False, antes)
    checar(w._central_agente("claude")["ativo"] is False, "leitura atrasada não desfaz o clique")
    yield from ate(lambda: not w.central_fila._work_queue.qsize() and not w.central_carregando and not w.central_refresh_id
                   and "claude" in M.ler_config(verificar=False)["inativos"])
    yield 1.5
    yield from ate(lambda: not w.central_carregando and not w.central_refresh_id)
    checar("claude" in M.ler_config(verificar=False)["inativos"] and not w.central_widgets["usar"].get_active(),
           "cliques rápidos: vale o último")
    w.central_widgets["usar"].set_active(True)
    yield from ate(lambda: "claude" not in M.ler_config(verificar=False)["inativos"])
    yield 1.2
    yield from ate(lambda: not w.central_carregando and not w.central_refresh_id)
    w._pedir_conta("claude", "Claude Code")
    yield 1.5
    yield from foto(w, "1-pedir")
    checar(bool(alertas) and alertas[-1].get_mapped(), "pede o nome da conta")
    alertas[-1].get_extra_child().set_text("Desisti")
    quem.write_text("espera")
    alertas[-1].emit("response", "entrar")
    alertas[-1].force_close()

    print("desistir do login não deixa conta pela metade")
    yield from ate(lambda: w.login_dialog)
    yield 0.5
    checar(M.AGENTES.get("claude-2", {}).get("contaNome") == "Desisti", "conta criada para o login")
    w.login_dialog.force_close()
    yield from ate(lambda: "claude-2" not in M.AGENTES)
    checar("claude-2" not in M.AGENTES and not (M.contas.PASTA / "claude-2").exists(), "sumiu ao fechar")

    print("entrar na mesma conta avisa; entrar na outra liga")
    quem.write_text("pessoal")
    w._adicionar_conta("claude", "Trabalho")
    aid = w.conta_nova
    yield from ate(lambda: w.login_btn_repetir.get_visible())
    checar("mesma conta" in w.login_status.get_label(), "avisa que é a mesma conta")
    yield 1
    yield from foto(w, "2-repetida")
    quem.write_text("trabalho")
    w._login_iniciar(aid)
    yield from ate(lambda: w.login_btn_fim.get_visible())
    checar(w.login_btn_fim.get_visible() and w.conta_nova is None, "login concluído")
    w.login_dialog.force_close()
    yield from ate(lambda: f"ag:{aid}" in linhas(w) and (w._central_agente(aid) or {}).get("contaEmail"))
    yield 0.5
    checar(aid in M.AGENTES, "conta fica depois do login")
    m = linhas(w)
    checar(m.index(f"ag:{aid}") == m.index("ag:claude") + 1, "no menu, logo abaixo do agente dela")
    w._central_ir(f"ag:{aid}")
    checar(w.central_widgets["conta"].get_title() == "trabalho@exemplo.com", "Central mostra o e-mail dela")
    checar(json.loads((home / ".claude.json").read_text())["oauthAccount"]["accountUuid"] == "pessoal",
           "a conta principal continua a mesma")
    yield 0.5
    yield from foto(w, "4-central-extra")

    print("as duas contas na fila do Automático")
    w._central_ir("geral")
    yield 0.4
    checar(aid not in [a["id"] for a in w._na_fila()] and f"fora:{aid}" in w.central_widgets, "conta a mais começa fora, com um toque para entrar")
    w.central_widgets[f"fora:{aid}"].emit("clicked")
    yield from ate(lambda: aid in M.candidatos(M.ler_config(verificar=False), cascata=True))
    fila = [a["id"] for a in w._na_fila()]
    checar(fila[:2] == ["claude", aid], f"as duas contas do Claude na fila ({fila})")
    yield 0.4
    yield from foto(w, "3-duas-contas")
    w._mover_agente(aid, -1)
    yield from ate(lambda: M.candidatos(M.ler_config(verificar=False), cascata=True)[0] == aid)
    checar(M.candidatos(M.ler_config(verificar=False), cascata=True)[:2] == [aid, "claude"], "dá para passar uma na frente da outra")
    yield 0.4
    w.central_widgets["tirar:opencode"].emit("clicked")
    yield from ate(lambda: "opencode" not in M.candidatos(M.ler_config(verificar=False), cascata=True))
    c = M.ler_config(verificar=False)
    checar("opencode" not in M.candidatos(c, cascata=True) and "opencode" in M.candidatos(c)
           and "opencode" not in [a["id"] for a in w._na_fila()], "o × tira da fila e deixa no seletor")
    yield from ate(lambda: not w.central_carregando and not w.central_refresh_id)
    yield 1.5
    checar("opencode" not in [a["id"] for a in w._na_fila()], "continua fora depois de reler o estado")
    w._central_ir("ag:opencode")
    checar(not w.central_widgets["cascata"].get_active(), "a página do agente mostra o mesmo ajuste")
    w.central_widgets["cascata"].set_active(True)
    yield from ate(lambda: "opencode" in M.candidatos(M.ler_config(verificar=False), cascata=True))
    checar("opencode" in M.candidatos(M.ler_config(verificar=False), cascata=True), "e coloca de volta")
    w._mover_agente(aid, 1)
    yield from ate(lambda: M.candidatos(M.ler_config(verificar=False), cascata=True)[0] == "claude")
    w._central_ir("ag:claude")
    yield 0.5
    yield from foto(w, "3-central-principal")
    w.set_default_size(560, 800)
    yield from ate(w.central_split.get_collapsed, 5)
    print("   larguras:", w.get_width(), w.central_pagina.get_width(), w.pilha.measure(Gtk.Orientation.HORIZONTAL, -1)[:2])
    checar(w.central_split.get_collapsed(), "janela estreita recolhe o menu")
    yield 1.2 if FOTOS else 0
    yield from foto(w, "6-estreita")
    if FOTOS:
        for p in ("uso", "ia", "nuvem", "skills", "prefs"):
            w._central_ir(p)
            yield 1
            yield from foto(w, "9-estreita-" + p)
        w.set_default_size(1900, 1000)
        for p in ("geral", "ag:claude"):
            w._central_ir(p)
            yield 1.2
            yield from foto(w, "7-larga-" + p[:5].replace(":", ""))
    w.set_default_size(1280, 860)
    yield 0.4

    print("cada conta responde com o próprio login")
    w._on_window_key_pressed(None, Gdk.KEY_Escape, 0, Gdk.ModifierType(0))
    checar(w.pilha.get_visible_child_name() == "chat" and not w.central_aberta, "Esc volta ao chat")
    ids = [i["id"] for i in w.dropdown_items]
    checar(ids.index(aid) == ids.index("claude") + 1, "as duas no seletor, lado a lado")
    checar([i["nome"] for i in w.dropdown_items].count("IA local") == 1 and not {"local", "livre"} <= set(ids),
           "uma entrada só para a IA local")
    w._escolheu_agente(ids.index("local"), w.dropdown_items[ids.index("local")])
    yield 0.3
    checar(w.central_atual == "ia" and w.central_aberta and w.dropdown.atual()["id"] == "auto",
           "IA local sem modelo: abre a tela de escolher e baixar, sem prender o seletor nela")
    w._fechar_central()
    checar("trabalho@" in w.dropdown_items[ids.index(aid)]["sub"], "seletor mostra o e-mail")
    for a, esperado in ((aid, str(M.contas.PASTA / aid)), ("claude", "None")):
        w.dropdown.escolher([i["id"] for i in w.dropdown_items].index(a))
        w.text_input_buf.set_text("oi")
        w._on_enviar()
        yield 0.2
        yield from ate(lambda: not w._rodando())
        r = [m for m in w.conversa_mensagens if m["tipo"] == "assistant"][-1]
        checar(r["agente"] == a and f"pasta={esperado}" in r["texto"], f"{a} usou o login dele")
    yield from foto(w, "5-chat")

    print("Esc na Central não interrompe a resposta")
    w.text_input_buf.set_text("demora")
    w._on_enviar()
    w._abrir_central()
    w._on_window_key_pressed(None, Gdk.KEY_Escape, 0, Gdk.ModifierType(0))
    checar(not w.interrompido, "resposta continua")
    yield from ate(lambda: not w._rodando())

    print("remover")
    w.dropdown.escolher([i["id"] for i in w.dropdown_items].index(aid))
    M.remover_conta(aid)
    w._carregar_agentes()
    checar(aid not in [i["id"] for i in w.dropdown_items] and w.dropdown.atual()["id"] == "auto",
           "sai do seletor e volta ao Automático")
    checar((home / ".claude/.credentials.json").exists(), "login principal intacto")




class App(A.App):
    def do_activate(self):
        w = A.MainWindow(self)
        w.unmaximize()
        w.set_default_size(1280, 860)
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
app.set_application_id(f"com.simba.AgentesContasTeste{os.getpid()}")   # não se mistura com outro teste aberto
app.run([sys.argv[0]])
print("RESULTADO:", f"{len(falhas)} falha(s)" if falhas else "OK", flush=True)
os.chdir("/")
_tmp.cleanup()
os._exit(bool(falhas))
