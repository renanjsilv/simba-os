#!/usr/bin/env python3
"""Teste de integração da janela do chat, sem tela e sem gastar cota.

    testes/agentes/janela_integracao.sh

Roda a MainWindow de verdade (GTK no backend Broadway, HOME temporário) com um
"agente" falso que reproduz as saídas gravadas em fixtures/ aos poucos, como a
CLI real faria. Verifica: texto em tempo real, fila de mensagens, retomada da
sessão certa, interrupção (sem finalizar duas vezes) e troca por limite.
"""
import base64
import json
import os
from pathlib import Path
import sys
import tempfile

AQUI = Path(__file__).resolve().parent
RAIZ = AQUI.parents[1] / "pacotes/simba-apps/raiz/usr/share/simba-apps/agentes"

home = Path(tempfile.mkdtemp(prefix="agentes-teste-"))
os.environ["HOME"] = str(home)
os.environ["AGENTES_DEV"] = "1"
os.environ.pop("XDG_CACHE_HOME", None)  # prints colados vão para o HOME temporário
# captura de tela falsa: nunca fotografa a tela de verdade
_bin = home / "bin"
_bin.mkdir()
(_bin / "simba-capture-screenshot").write_text(
    "#!/bin/bash\nf=\"$SIMBA_SCREENSHOT_DIR/screenshot-teste.png\"\n"
    "printf '\\x89PNG\\r\\n\\x1a\\n' > \"$f\"\necho \"$f\"\n")
(_bin / "simba-capture-screenshot").chmod(0o755)
os.environ["PATH"] = f"{_bin}:{os.environ['PATH']}"
(home / ".config/agentes").mkdir(parents=True)
(home / ".config/agentes/config.json").write_text(json.dumps(
    {"ordem": ["claude"], "inativos": [], "trocaAutomatica": True, "esperar": 8, "modelos": {}, "seguro": False}))
(home / "Work").mkdir()

sys.path.insert(0, str(RAIZ))
import motor as M  # noqa: E402
import app as A  # noqa: E402
from gi.repository import GLib, Gtk  # noqa: E402

FALSO = home / "agente_falso.py"
FALSO.write_text('''import sys, time
linhas = open(sys.argv[1]).read().splitlines()
atraso = float(sys.argv[2])
for l in linhas:
    print(l, flush=True)
    time.sleep(atraso)
time.sleep(float(sys.argv[3]) if len(sys.argv) > 3 else 0)  # processo que não sai
''')
chamadas = []
roteiro = []  # fixture e atraso de cada execução, na ordem


def montar_falso(a, pedido, cfg, sessao=None, continuar=False, seguro=False):
    fixture, atraso, *resto = roteiro.pop(0)
    chamadas.append({"agente": a, "pedido": pedido, "sessao": sessao, "continuar": continuar, "seguro": seguro})
    return [sys.executable, str(FALSO), str(AQUI / "fixtures" / fixture), str(atraso)] + [str(x) for x in resto]


M.montar_comando = montar_falso
M.candidatos = lambda c, pular=(), verificar=True, seguro=False, cascata=False: [a for a in ["claude"] if a not in pular]
M.esgotado_ate = lambda a: None
M.marcar_esgotado = lambda a, ate=None: None
falhas = []


def checar(cond, msg):
    print(("  ok  " if cond else "  FALHOU  ") + msg)
    if not cond:
        falhas.append(msg)


class Teste:
    def __init__(self, win, app):
        self.win, self.app = win, app
        self.passos = iter(self.roteiro())
        GLib.timeout_add(300, self.proximo)

    def proximo(self):
        try:
            espera = next(self.passos)
        except StopIteration:
            self.app.quit()
            return False
        except Exception as e:  # noqa: BLE001
            import traceback
            traceback.print_exc()
            falhas.append(f"exceção: {e}")
            self.app.quit()
            return False
        GLib.timeout_add(int(espera * 1000), self.proximo)
        return False

    def enviar(self, texto):
        self.win.text_input_buf.set_text(texto)
        self.win._on_enviar()

    def esperar_fim(self):
        while self.win._rodando():
            yield 0.1

    def roteiro(self):
        w = self.win
        textos_vistos = []
        orig = w._render_parcial

        def espiar():
            textos_vistos.append(w.ativo_texto)
            return orig()
        w._render_parcial = espiar

        print("0) janela parada não fica ocupando o processador")
        import resource
        yield 0.3
        antes = resource.getrusage(resource.RUSAGE_SELF).ru_utime
        yield 1.0
        gasto = resource.getrusage(resource.RUSAGE_SELF).ru_utime - antes
        checar(gasto < 0.3, f"CPU com a janela parada: {gasto:.2f}s em 1s")

        print("0b) Muse no navegador: abre o site sem trocar o agente do chat")
        if w.navegador is not None:
            abertos, abrir = [], w.navegador.abrir
            w.navegador.abrir = abertos.append
            antes = w.dropdown.atual().get("id")
            w.dropdown.escolher(next(i for i, it in enumerate(w.dropdown_items) if it["id"] == "muse-site"))
            checar(abertos == ["https://muse.ai"], "abre o muse.ai")
            checar(w.dropdown.atual().get("id") == antes, "o agente escolhido continua o mesmo")
            w.navegador.abrir = abrir

        print("1) resposta com ferramenta, em tempo real")
        roteiro.append(("claude-ferramenta.ndjson", 0.15))
        self.enviar("o que tem nesta pasta?")
        yield 0.4
        # bloco "Pensando" abaixo do texto; o status aparece só nele (sem "•••" repetido)
        bl, msg, dg = self.win.ativo_bloco, self.win.ativo_mensagem, self.win.ativo_digitando
        filhos, f = [], (msg.get_parent().get_first_child() if msg and msg.get_parent() else None)
        while f is not None:
            filhos.append(f)
            f = f.get_next_sibling()
        checar(bl in filhos and filhos.index(msg) < filhos.index(bl) and dg is None,
               "Texto acima do Pensando, sem indicador de digitação duplicado")
        print("2) mensagem enviada durante a resposta vai para a fila")
        roteiro.append(("claude-ferramenta.ndjson", 0.05))
        self.enviar("e o tamanho?")
        checar(len(w.fila) == 1, "mensagem entrou na fila")
        yield from self.esperar_fim()
        checar(any(0 < len(t) < len("Há um único arquivo: `a.txt` (3 bytes).") for t in textos_vistos),
               "texto apareceu em partes antes do fim (markdown parcial)")
        primeira = next(m for m in w.conversa_mensagens if m["tipo"] == "assistant")
        checar(primeira["texto"] == "Há um único arquivo: `a.txt` (3 bytes).", "texto final da 1ª resposta")
        checar(primeira.get("modelo") == "claude-haiku-5-5", "badge com o modelo real do stream")
        checar(primeira.get("uso", {}).get("custo", 0) > 0, "uso/custo guardado na resposta")
        checar(w.sessoes.get("claude") == "491b53f0-6b17-4a5e-961c-02b9bbd45d15", "id da sessão capturado")
        yield 0.3  # a fila é despachada no fim da 1ª execução
        checar(len(w.fila) == 0 and len(chamadas) == 2, "fila despachada automaticamente")
        checar(chamadas[1]["sessao"] == "491b53f0-6b17-4a5e-961c-02b9bbd45d15",
               "2º pedido retoma a sessão certa (--resume <id>)")
        checar("Você está retomando" not in chamadas[1]["pedido"], "sem reenviar o histórico quando há sessão")
        yield from self.esperar_fim()

        print("3) interromper no meio")
        roteiro.append(("claude-ferramenta.ndjson", 0.4))
        self.enviar("faça algo demorado")
        yield 0.6
        roteiro.append(("claude-ferramenta.ndjson", 0.01))
        self.enviar("isto fica na fila")
        finalizacoes = []
        orig_fin = w._finalizar_resposta

        def contar(*a, **k):
            if not w.finalizado:
                finalizacoes.append(1)
            return orig_fin(*a, **k)
        w._finalizar_resposta = contar
        w._interromper()
        yield 1.5  # tempo para a thread antiga terminar e (não) finalizar de novo
        checar(len(finalizacoes) == 1, "resposta finalizada uma única vez")
        ultima = [m for m in w.conversa_mensagens if m["tipo"] == "assistant"][-1]
        checar(ultima.get("interrompida") and "Interrompido" in ultima["texto"], "marcada como interrompida")
        ini, fim = w.text_input_buf.get_bounds()
        checar(w.text_input_buf.get_text(ini, fim, True) == "isto fica na fila", "fila voltou para a caixa de texto")
        w._finalizar_resposta = orig_fin
        w.text_input_buf.set_text("")
        roteiro.clear()

        print("4) depois de interromper, o próximo pedido avisa o agente")
        roteiro.append(("claude-ferramenta.ndjson", 0.01))
        self.enviar("continue")
        checar(chamadas[-1]["pedido"].startswith("(A sua resposta anterior foi interrompida"), "aviso de interrupção")
        yield from self.esperar_fim()

        print("5) limite atingido → troca (sem outro agente: avisa e para)")
        roteiro.append(("claude-limite.sintetico.ndjson", 0.01))
        self.enviar("mais uma")
        yield from self.esperar_fim()
        yield 0.3
        sistemas = [m for m in w.conversa_mensagens if m["tipo"] == "sistema"]
        checar(any("Limite de uso atingido" in m["texto"] for m in sistemas), "aviso de limite na conversa")

        print("6) resposta que só *fala* de limite não troca de agente")
        p = A.AgentStreamParser(lambda s: None, lambda t: None, lambda d: None, agente="claude")
        p.feed('{"type":"assistant","message":{"content":[{"type":"text","text":"O rate limit foi atingido; tente novamente após o reset."}]}}\n')
        checar(not w._limite_atingido(p, 0), "sem troca falsa")

        print("7) conversa salva com as sessões")
        w._salvar_conversa()
        dados = json.loads(next((home / ".local/state/simba/agents/conversas").glob("*.json")).read_text())
        checar(dados.get("sessoes", {}).get("claude"), "sessões gravadas no histórico")
        yield 0.1

        print("8) colar um print (Ctrl+V com imagem) vira anexo e vai no pedido")
        from gi.repository import Gdk
        clip = w.text_input.get_clipboard()
        pixels = GLib.Bytes.new(bytes([255, 0, 0, 255]) * 16)
        textura = Gdk.MemoryTexture.new(4, 4, Gdk.MemoryFormat.R8G8B8A8, pixels, 16)
        clip.set_content(Gdk.ContentProvider.new_for_value(textura))
        w.text_input.grab_focus()
        w.text_input.emit("paste-clipboard")
        yield 0.8
        checar(len(w.anexos_pendentes) == 1 and Path(w.anexos_pendentes[0]).is_file(), "print colado virou anexo (PNG salvo)")
        checar(w.btn_enviar.get_sensitive(), "dá para enviar só com a imagem")
        caminho = w.anexos_pendentes[0] if w.anexos_pendentes else "?"
        roteiro.append(("claude-ferramenta.ndjson", 0.01))
        self.enviar("o que tem no print?")
        checar(caminho in chamadas[-1]["pedido"] and "o que tem no print?" in chamadas[-1]["pedido"],
               "caminho da imagem vai no pedido ao agente")
        ultima_user = [m for m in w.conversa_mensagens if m["tipo"] == "user"][-1]
        checar(ultima_user.get("anexos") == [caminho] and ultima_user["texto"] == "o que tem no print?",
               "anexo registrado na conversa (texto sem o caminho)")
        checar(not w.anexos_pendentes and not w.box_anexos.get_visible(), "faixa de anexos limpa depois de enviar")
        yield from self.esperar_fim()

        print("9) Ctrl+V com texto continua colando texto")
        clip.set_content(Gdk.ContentProvider.new_for_value("texto colado"))
        w.text_input_buf.set_text("")
        w.text_input.emit("paste-clipboard")
        yield 0.5
        ini, fim = w.text_input_buf.get_bounds()
        checar(w.text_input_buf.get_text(ini, fim, True) == "texto colado" and not w.anexos_pendentes,
               "texto colado normalmente, sem anexo")
        w.text_input_buf.set_text("")

        print("10) trocar o agente no meio da resposta não troca quem está respondendo")
        roteiro.append(("claude-ferramenta.ndjson", 0.2))
        self.enviar("pedido longo")
        yield 0.2
        w.dropdown.escolher(0)
        checar(w.agente_atual == "claude", "agente_atual continua sendo o que responde")
        yield from self.esperar_fim()

        print("11) busca na conversa (Ctrl+F)")
        w._abrir_busca()
        yield 0.5
        foco = w.get_focus()
        checar(foco is not None and foco.is_ancestor(w.busca_entrada), "Ctrl+F põe o foco no campo de busca")
        w.busca_entrada.set_text("ARQUIVO")  # sem diferenciar maiúsculas/acentos
        w._buscar()
        n = len(w.busca_resultados)
        checar(n >= 1, f"achou as ocorrências ({n})")
        checar(" de " in w.busca_contagem.get_label(), "contagem 'n de m' na barra")
        yield 0.5
        checar(w._busca_ativa(), "barra continua aberta depois de achar")
        antes = w.busca_indice
        w._busca_ir(1)
        checar(n == 1 or w.busca_indice != antes, "Enter vai para a próxima")
        w.busca_entrada.set_text("zzz-nao-existe")
        w._buscar()
        checar(not w.busca_resultados, "termo inexistente: nada encontrado")
        w._fechar_busca()
        yield 0.2
        checar(not w._busca_ativa(), "Esc/fechar some com a barra")
        roteiro.append(("claude-ferramenta.ndjson", 0.05))
        self.enviar("resposta enquanto busco")
        w._abrir_busca()
        yield from self.esperar_fim()
        yield 0.2
        foco = w.get_focus()
        checar(foco is not None and (foco is w.busca_entrada or foco.is_ancestor(w.busca_entrada)),
               "fim da resposta não rouba o foco da busca")
        w._fechar_busca()

        print("12) painel de uso e custo")
        import painel
        periodos, agentes = painel.coletar()
        checar(periodos["hoje"]["respostas"] >= 1 and "claude" in agentes, "respostas de hoje somadas")
        checar(periodos["30d"]["custo"] > 0, "custo somado do uso salvo")
        w._abrir_painel_uso()
        yield 0.8
        dlg = w.get_visible_dialog()
        checar(dlg is not None, "painel aberto sobre o chat")
        conteudo = dlg.get_child().get_content().get_child() if dlg else None
        conteudo = conteudo.get_child() if isinstance(conteudo, A.Gtk.Viewport) else conteudo
        checar(isinstance(conteudo, A.Gtk.Box), "painel montou o conteúdo (cartões e tabela)")
        if dlg:
            dlg.close()

        print("13) capturar área da tela anexa o print")
        w._capturar_tela()
        yield 1.5
        checar(any(a.endswith("screenshot-teste.png") for a in w.anexos_pendentes), "print capturado virou anexo")
        checar(w.get_visible(), "janela voltou depois da captura")
        w._limpar_anexos()

        print("15) subagente em segundo plano aparece na atividade (não parece travado)")
        roteiro.append(("claude-subagente-fundo.ndjson", 0.01))
        self.enviar("lance um subagente")
        yield from self.esperar_fim()
        ultima = [m for m in w.conversa_mensagens if m["tipo"] == "assistant"][-1]
        checar(any(p.get("tipo") == "subagente" for p in ultima.get("passos", [])), "subagente na linha do tempo")
        checar(any(p.get("pai") for p in ultima.get("passos", [])), "ações do subagente aninhadas nele")
        checar(ultima["texto"].rstrip().endswith("terminou") and not ultima.get("interrompida"),
               "as rodadas seguintes entram na mesma resposta")
        checar(ultima.get("uso", {}).get("subagentes", 0) > 20000, "tokens do subagente contados")

        print("16) vigia: respondeu mas o processo não sai → conclui sozinho, sem erro")
        A.VIGIA_PASSO, A.VIGIA_SAIDA, A.VIGIA_AVISO, A.VIGIA_MINIMO = 1, 2, 1, 3
        roteiro.append(("claude-ferramenta.ndjson", 0.01, 600))
        self.enviar("responda e fique pendurado")
        yield 1.0
        pid = w.proc.pid if w.proc else None
        checar(w._rodando(), "ainda rodando logo depois da resposta")
        yield 4.5
        ultima = [m for m in w.conversa_mensagens if m["tipo"] == "assistant"][-1]
        checar(not w._rodando() and not ultima.get("interrompida"), "concluída normalmente pelo vigia")
        checar(ultima["texto"] == "Há um único arquivo: `a.txt` (3 bytes).", "texto preservado")
        yield 2.5
        checar(pid is not None and not os.path.exists(f"/proc/{pid}"), "processo pendurado foi encerrado")

        print("17) vigia: agente sem dar sinal → cancela sozinho e avisa o próximo pedido")
        mudo = home / "mudo.ndjson"
        mudo.write_text('{"type":"system","subtype":"init","model":"claude-haiku-5-5","session_id":"s-mudo"}\n')
        A.M.montar_comando = lambda a, pedido, cfg, **k: (
            chamadas.append({"agente": a, "pedido": pedido}) or [sys.executable, str(FALSO), str(mudo), "0", "600"])
        cfg_arq = home / ".config/agentes/config.json"
        cfg = json.loads(cfg_arq.read_text())
        cfg["semSinalMin"] = 0.01
        cfg_arq.write_text(json.dumps(cfg))
        self.enviar("trave")
        yield 2.2
        checar(w._rodando(), "dentro do limite ainda roda")
        checar("sem novidade" in (w.ativo_bloco.texto_cabecalho() or ""), "status conta o tempo sem novidade")
        pid = w.proc.pid if w.proc else None
        yield 3.0
        ultima = [m for m in w.conversa_mensagens if m["tipo"] == "assistant"][-1]
        checar(not w._rodando() and ultima.get("interrompida") and "Cancelado automaticamente" in ultima["texto"],
               "cancelada automaticamente e marcada na conversa")
        yield 2.5
        checar(pid is not None and not os.path.exists(f"/proc/{pid}"), "processo travado foi encerrado")
        A.M.montar_comando = montar_falso
        roteiro.append(("claude-ferramenta.ndjson", 0.01))
        self.enviar("continue")
        checar("cancelada automaticamente pelo chat" in chamadas[-1]["pedido"], "próximo pedido avisa o agente")
        yield from self.esperar_fim()

        print("18) vigia: mesma ação repetida sem parar → cancela sozinho")
        laco = home / "laco.ndjson"
        laco.write_text('{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Bash",'
                        '"input":{"command":"ls"}}]}}\n' * 400)
        A.M.montar_comando = lambda a, pedido, cfg, **k: [sys.executable, str(FALSO), str(laco), "0.02"]
        self.enviar("entre em laço")
        yield 3.5
        ultima = [m for m in w.conversa_mensagens if m["tipo"] == "assistant"][-1]
        checar(not w._rodando() and "repetiu a mesma ação" in ultima["texto"], "laço cancelado")
        A.M.montar_comando = montar_falso
        w.interrompido = False

        print("19) trocar o modelo não congela a janela (nem durante uma resposta)")
        import time as tm
        A.M.modelos = lambda a, atualizar=False: [{"valor": "claude-fable-5-2", "rotulo": "Fable 5.2"},
                                                  {"valor": "claude-opus-5-5", "rotulo": "Opus 5.5"}]
        w.dropdown.selecionar_id("claude")
        w._carregar_agentes()
        checar(w.modelo_dropdown.get_visible() and len(w.modelo_opcoes) == 3, "seletor de modelo com as opções")
        pior = 0.0
        for i in range(12):
            t0 = tm.monotonic()
            w.modelo_dropdown.escolher(1 + i % 2)
            pior = max(pior, tm.monotonic() - t0)
            yield 0.05
        cfg = json.loads((home / ".config/agentes/config.json").read_text())
        checar(cfg["modelos"].get("claude") == "claude-opus-5-5", "modelo gravado na configuração")
        checar(pior < 0.5, f"cada troca leva pouco ({pior * 1000:.0f} ms no pior caso)")
        checar(w.dropdown.atual().get("id") == "claude", "agente escolhido continua o mesmo")
        checar(w.modelo_dropdown.rotulo.get_label() == "Opus 5.5", "botão mostra o modelo novo")
        roteiro.append(("claude-ferramenta.ndjson", 0.2))
        self.enviar("pedido durante a troca")
        yield 0.3
        w.modelo_dropdown.escolher(1)
        w.modelo_dropdown.popup()
        yield 0.2
        w.modelo_dropdown.popdown()
        yield 0.2
        checar(w._rodando() and w.agente_atual == "claude", "trocar modelo no meio da resposta não a derruba")
        yield from self.esperar_fim()
        w.modelo_dropdown.escolher(0)
        w.dropdown.escolher(0)

        print("20) simba-chat: pergunta com botões, painel de código, notificar")
        import json as js2
        import socket as sk2

        def pedir_chat(dados, espera_ms=6000, durante=None):
            with sk2.socket(sk2.AF_UNIX, sk2.SOCK_STREAM) as s:
                s.setblocking(False)
                s.connect(w.integracoes.socket)
                s.sendall((js2.dumps(dados) + "\n").encode())
                buf, t0 = b"", tm.monotonic()
                while tm.monotonic() - t0 < espera_ms / 1000:
                    try:
                        buf += s.recv(65536)
                    except BlockingIOError:
                        pass
                    if buf.endswith(b"\n"):
                        break
                    ctx = A.GLib.MainContext.default()
                    while ctx.pending():
                        ctx.iteration(False)
                    if durante:
                        durante()
                return js2.loads(buf or b"{}")

        checar(bool(w.integracoes.socket) and os.path.exists(w.integracoes.socket), "socket do simba-chat aberto")
        roteiro.append(("claude-ferramenta.ndjson", 0.3, 5))
        self.enviar("faça e me pergunte")
        yield 0.2

        def clicar_opcao():
            if w.perguntas:
                card = w.perguntas[0]["card"]
                fb = card.get_first_child().get_next_sibling().get_next_sibling()
                fb.get_child_at_index(1).get_child().emit("clicked")
        r = pedir_chat({"cmd": "perguntar", "pergunta": "Apagar os temporários?", "opcoes": ["Sim", "Não"]},
                       durante=clicar_opcao)
        checar(r.get("ok") and r.get("resposta") == "Não", f"resposta do botão volta ao agente ({r})")
        checar(any("Apagar os temporários? → Não" in str(m.get("texto")) for m in w.conversa_mensagens),
               "pergunta e resposta ficam na conversa")
        # pergunta sem resposta é cancelada quando a resposta do agente termina
        w._interromper()
        yield 0.3
        roteiro.append(("claude-ferramenta.ndjson", 0.1))
        self.enviar("outra")
        yield 0.2
        r = pedir_chat({"cmd": "perguntar", "pergunta": "Continuar?", "opcoes": ["Sim"]}, espera_ms=8000)
        checar(not r.get("ok") and "terminou" in r.get("erro", ""), f"pergunta pendente cancelada no fim da resposta ({r}, rodando={w._rodando()}, fila={len(w.fila)})")
        yield from self.esperar_fim()

        arq = home / "Work" / "exemplo.py"
        arq.write_text("print('oi')\n")
        r = pedir_chat({"cmd": "mostrar", "arquivo": str(arq), "linha": 1})
        yield 0.2
        checar(r.get("ok") and w.painel_codigo.get_visible() and w.lateral.get_visible(), "arquivo aberto no painel")
        checar(w.painel_codigo.texto() == "print('oi')\n", "conteúdo do arquivo no painel")
        arq.write_text("print('mudou')\n")
        yield 1.5
        checar(w.painel_codigo.texto() == "print('mudou')\n", "painel acompanha o arquivo alterado")
        r = pedir_chat({"cmd": "mostrar", "arquivo": str(home / "nao-existe.py")})
        checar(not r.get("ok") and r.get("erro"), "arquivo inexistente devolve erro")
        r = pedir_chat({"cmd": "codigo", "lang": "python", "titulo": "Trecho", "texto": "x = 1"})
        checar(r.get("ok") and w.painel_codigo.texto() == "x = 1", "texto mostrado no painel")
        if w.navegador:
            w.navegador.mostrar()
            yield 0.2
            checar(w.navegador.get_visible() and not w.painel_codigo.get_visible(), "navegador substitui o painel")
            w.navegador.esconder()
            yield 0.2
            checar(not w.lateral.get_visible(), "lado direito some quando os dois fecham")
            w._mostrar_codigo_lateral("python", "y = 2")
        r = pedir_chat({"cmd": "fechar"})
        yield 0.2
        checar(r.get("ok") and not w.painel_codigo.get_visible() and not w.lateral.get_visible(), "painel fechado")
        r = pedir_chat({"cmd": "notificar", "texto": "Compilação terminou"})
        checar(r.get("ok"), "notificar respondeu ok")
        r = pedir_chat({"cmd": "xyz"})
        checar(not r.get("ok") and "comandos" in r, "comando desconhecido lista os comandos")
        import integracoes as I
        checar("simba-chat perguntar" in I.INSTRUCAO_AGENTE and "sudo -A" in I.INSTRUCAO_LIVRE,
               "instruções explicam as ferramentas e o modo livre")

        if w.navegador and w.navegador.socket:
            print("14) agente fecha o navegador e o chat volta ao foco")
            import json as js_
            import socket as sk
            import navegador as N

            def pedir(dados):
                with sk.socket(sk.AF_UNIX, sk.SOCK_STREAM) as s:
                    s.setblocking(False)
                    s.connect(w.navegador.socket)
                    s.sendall((js_.dumps(dados) + "\n").encode())
                    buf = b""
                    for _ in range(200):
                        try:
                            buf += s.recv(65536)
                        except BlockingIOError:
                            pass
                        if buf.endswith(b"\n"):
                            break
                        ctx = A.GLib.MainContext.default()
                        while ctx.pending():
                            ctx.iteration(False)
                    return js_.loads(buf or b"{}")

            w.navegador.mostrar()
            yield 0.3
            checar(w.navegador.get_visible() and w.btn_navegador.get_active(), "navegador aberto")
            checar(pedir({"cmd": "fechar"}).get("ok"), "comando fechar respondeu ok")
            yield 0.3
            checar(not w.navegador.get_visible() and not w.btn_navegador.get_active(), "navegador escondido")
            checar(w.get_focus() is w.text_input, "foco de volta na caixa de mensagem")
            checar("simba-navegador fechar" in N.INSTRUCAO_AGENTE, "instrução ensina o agente a fechar")
            checar(N._corpo_js('let a = 2; a * 3').endswith("return (function(){ return (a * 3); })();"),
                   "js com várias instruções devolve a última")

        print("21) painéis laterais: conversas à esquerda e detalhes à direita")
        checar(hasattr(w, "barra") and hasattr(w, "detalhes"), "painéis de conversas e detalhes criados")
        checar(w.btn_barra.get_visible() and w.btn_detalhes.get_visible(), "botões dos painéis laterais no cabeçalho")
        w.btn_detalhes.set_active(True)
        yield 0.2
        checar(w.split_detalhes.get_show_sidebar(), "painel de detalhes abre pelo botão")
        checar(w.detalhes.lbl_pasta.get_label() != "", "ambiente: pasta de trabalho exibida")
        checar(w.detalhes.lbl_modo.get_label() != "", "ambiente: modo livre/leitura exibido")
        agentes_lst = w.detalhes.agentes_listados()
        checar(len(agentes_lst) >= 1, "painel de detalhes lista o agente principal")
        # clicar num agente: tela com o pedido dele e só os comandos dele, ao vivo
        import atividade as _at
        bl = _at.BlocoPensando(vivo=True, base=str(home))
        bl.pedido = "Arrume o build"
        w.detalhes.mostrar_bloco(bl, agente="Claude")
        bl.passo({"id": "c0", "tipo": "comando", "nome": "Bash", "texto": "Rodando: make",
                  "entrada": {"comando": "make"}, "estado": "ok"})
        bl.passo({"id": "s1", "tipo": "subagente", "nome": "Agent", "texto": "Subagente: Procurar erros",
                  "entrada": {"pedido": "Procure os erros de compilação em src/", "descricao": "Procurar erros"},
                  "estado": "rodando"})
        bl.passo({"id": "s1a", "pai": "s1", "tipo": "comando", "nome": "Bash", "texto": "Rodando: grep",
                  "entrada": {"comando": "grep -rn error src"}, "estado": "ok"})
        yield 0.4
        checar([n for n, _e in w.detalhes.agentes_listados()][1:] == ["Procurar erros"], "subagente listado nos agentes")
        w.detalhes.abrir_agente("s1")
        yield 0.4
        tela = w.detalhes.tela_agente
        checar(w.detalhes.telas.get_visible_child_name() == "agente", "clicar no agente abre a tela dele")
        checar("erros de compilação" in tela.lbl_pedido.get_label(), "tela do subagente mostra o pedido que ele recebeu")
        checar(list(tela.lista.linhas) == ["s1a"], "tela do subagente mostra só os comandos dele")
        bl.passo({"id": "s1b", "pai": "s1", "tipo": "comando", "nome": "Bash", "texto": "Rodando: ls",
                  "entrada": {"comando": "ls src"}, "estado": "rodando"})
        bl.passo({"id": "c1", "tipo": "comando", "nome": "Bash", "texto": "Rodando: git status",
                  "entrada": {"comando": "git status"}, "estado": "rodando"})
        yield 0.4
        checar(list(tela.lista.linhas) == ["s1a", "s1b"], "comando novo do subagente entra ao vivo (e o do principal não)")
        bl.passo({"id": "s1", "estado": "ok", "resultado": "Achei 2 erros em src/main.c"})
        yield 0.4
        checar(tela.cartao_resultado.get_visible() and "2 erros" in tela.lbl_resultado.get_label(),
               "resultado do subagente aparece no fim")
        w.detalhes._voltar()
        w.detalhes.abrir_agente("principal")
        yield 0.4
        checar(tela.lbl_pedido.get_label() == "Arrume o build", "agente principal mostra o pedido da pessoa")
        checar(list(tela.lista.linhas) == ["c0", "s1", "c1"], "principal: comandos dele e o subagente numa linha só")
        checar(tela.lista.linhas["s1"].filhos is None, "principal não repete os comandos do subagente")
        w.detalhes._voltar()
        yield 0.3
        checar(w.detalhes.telas.get_visible_child_name() == "geral" and not bl.listas_agente,
               "voltar mostra a lista de agentes e solta a tela")
        w.detalhes.mostrar_bloco(None)
        w.btn_barra.set_active(True)
        w.btn_detalhes.set_active(True)
        yield 0.3
        checar(w.split_barra.get_show_sidebar(), "painel de conversas abre pelo botão")
        # os dois painéis abertos juntos não podem esconder nem empurrar Detalhes
        # para fora da janela (regressão: o chat largo empurrava e a tela travava)
        ok, area = w.detalhes.compute_bounds(w)
        checar(area.size.width > 100 and area.origin.x + area.size.width <= w.get_width() + 2,
               "com Conversas aberta, Detalhes fica visível dentro da janela")
        largo = Gtk.Label(label="X" * 400)   # texto sem quebra, mais largo que a janela
        w.box_mensagens.append(largo)
        yield 0.4
        ok, area = w.detalhes.compute_bounds(w)
        checar(area.origin.x + area.size.width <= w.get_width() + 2,
               "conteúdo largo não empurra o painel de Detalhes para fora")
        largo.unparent()
        w._ajustar_detalhes()
        yield 0.5
        checar(w.split_barra.get_show_sidebar() and w.split_detalhes.get_show_sidebar(),
               "reavaliar os painéis mantém os dois abertos (sem laço/travamento)")
        # teste do bloco pensando: dentro dele só o último pensamento/ação
        ultimo = getattr(w, "ultimo_bloco", None)
        if ultimo is not None:
            ultimo.expandir(True)
            yield 0.2
            checar(ultimo.ultimo_linha is not None, "bloco pensando aberto mostra só o último pensamento/passo")
            checar(ultimo.btn_detalhes.get_visible(), "botão para abrir painel de detalhes presente no bloco pensando")
            # imagem lida pelo agente: miniatura clicável dentro do "Pensando"
            captura = home / "captura.png"
            captura.write_bytes(base64.b64decode(
                "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg=="))
            ultimo.passo({"id": "img-teste", "tipo": "leitura", "nome": "read",
                          "entrada": {"arquivo": str(captura)}, "texto": "Lendo: captura.png",
                          "estado": "rodando"})
            yield 0.3
            linha_img = ultimo.ultimo_linha
            checar(linha_img is not None and getattr(linha_img, "imagem", None) is not None,
                   "imagem lida aparece no bloco Pensando e pode ser clicada")
            if getattr(linha_img, "imagem", None) is not None:
                checar(linha_img.imagem.get_child() is not None, "miniatura da imagem montada")
                import atividade
                visor = atividade._abrir_imagem(linha_img, captura)
                yield 0.2
                checar(isinstance(visor, Gtk.Window) and visor.get_visible(),
                       "clicar na imagem abre o visualizador")
                visor.close()
            # numa resposta em andamento, a imagem lida abre o bloco sozinho
            import atividade
            novo = atividade.BlocoPensando(vivo=True, base=str(home))
            w.box_mensagens.append(novo)
            novo.passo({"id": "img-teste-2", "tipo": "leitura", "nome": "read",
                        "entrada": {"arquivo": str(captura)}, "texto": "Lendo: captura.png",
                        "estado": "rodando"})
            yield 0.2
            checar(novo.aberto(), "ler imagem abre o bloco Pensando sozinho")
            checar(getattr(novo.ultimo_linha, "imagem", None) is not None,
                   "bloco aberto sozinho já mostra a miniatura")
            checar(novo.revelador.get_reveal_child(), "conteúdo do bloco auto-aberto fica visível")
            novo.unparent()


class AppTeste(A.App):
    def do_activate(self):
        win = A.MainWindow(self)
        win.present()
        self.teste = Teste(win, self)

    def do_command_line(self, cl):
        self.activate()
        return 0


AppTeste().run([sys.argv[0]])
print("\nRESULTADO:", "OK" if not falhas else f"{len(falhas)} falha(s)")
sys.exit(1 if falhas else 0)
