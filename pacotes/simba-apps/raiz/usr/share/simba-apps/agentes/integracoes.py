"""Integrações do chat para os agentes (`simba-chat`), no mesmo molde do navegador embutido.

O chat abre um socket Unix ($XDG_RUNTIME_DIR/simba-chat/<app>-<pid>.sock, passado aos
agentes em SIMBA_CHAT). Cada conexão manda uma linha JSON {"cmd": ..., ...} e recebe
uma linha JSON de resposta. Comandos:

  perguntar   pergunta com botões de resposta na conversa; espera a pessoa escolher
  mostrar     abre um arquivo no painel de código ao lado da conversa (acompanha mudanças)
  codigo      mostra um texto no painel de código (lang, titulo, texto)
  notificar   avisa a pessoa (notificação do sistema + linha na conversa)
  fechar      fecha o painel de código
  plano       etapas da tarefa (itens), mostradas em Detalhes › Plano
  passo       a etapa que começa agora (n; "fim" conclui todas)
  resultado   imagem ou vídeo do que foi criado (arquivo, legenda), no fim da resposta
"""
import json
import os
from pathlib import Path

import gi
gi.require_version("Gtk", "4.0")
from gi.repository import Gio, GLib  # noqa: E402

COMANDOS = ("perguntar", "mostrar", "codigo", "notificar", "fechar", "estado",
            "plano", "passo", "resultado")


def novo_plano(textos, anterior=()):
    """Etapas de `simba-chat plano`: a 1ª já em andamento; replanejar mantém o que já foi feito."""
    feitas = {i["texto"] for i in anterior or () if i.get("estado") == "feito"}
    itens = []
    for t in textos or []:
        t = " ".join(str(t).split())[:120]
        if t:
            itens.append({"texto": t, "estado": "feito" if t in feitas else "pendente"})
    itens = itens[:12]
    for i in itens:
        if i["estado"] == "pendente":
            i["estado"] = "fazendo"
            break
    return itens


def avancar_plano(itens, n):
    """Começa a etapa `n` (as anteriores ficam feitas); "fim" conclui todas. None se `n` não existe."""
    itens = [dict(i) for i in itens or []]
    if str(n).lower() in ("fim", "end"):
        n = len(itens) + 1
    try:
        n = int(n)
    except (TypeError, ValueError):
        return None
    if not itens or not 1 <= n <= len(itens) + 1:
        return None
    for k, i in enumerate(itens, 1):
        i["estado"] = "feito" if k < n else "fazendo" if k == n else "pendente"
    return itens


class Servidor:
    def __init__(self, tratar):
        """`tratar(pedido, responder)` roda na thread da interface."""
        self.tratar = tratar
        self.servico = None
        self.socket = None
        self._conexoes = set()

    def iniciar(self, nome):
        base = Path(os.environ.get("XDG_RUNTIME_DIR") or f"/tmp/simba-{os.getuid()}") / "simba-chat"
        base.mkdir(parents=True, exist_ok=True)
        os.chmod(base, 0o700)
        caminho = base / f"{nome}-{os.getpid()}.sock"
        try:
            caminho.unlink()
        except FileNotFoundError:
            pass
        self.servico = Gio.SocketService()
        self.servico.add_address(Gio.UnixSocketAddress.new(str(caminho)), Gio.SocketType.STREAM,
                                 Gio.SocketProtocol.DEFAULT, None)
        os.chmod(caminho, 0o600)
        self.servico.connect("incoming", self._on_conexao)
        self.servico.start()
        self.socket = str(caminho)
        return self.socket

    def parar(self):
        if self.servico:
            self.servico.stop()
            self.servico.close()
            self.servico = None
        if self.socket:
            try:
                os.unlink(self.socket)
            except OSError:
                pass
            self.socket = None

    def _on_conexao(self, _servico, conexao, _origem):
        self._conexoes.add(conexao)
        entrada = Gio.DataInputStream.new(conexao.get_input_stream())
        entrada.read_line_async(GLib.PRIORITY_DEFAULT, None, self._on_linha, conexao)
        return True

    def _on_linha(self, entrada, resultado, conexao):
        try:
            linha, _n = entrada.read_line_finish_utf8(resultado)
            pedido = json.loads(linha or "{}")
        except Exception as e:  # noqa: BLE001
            self._responder(conexao, {"ok": False, "erro": f"pedido inválido: {e}"})
            return
        if pedido.get("cmd") not in COMANDOS:
            self._responder(conexao, {"ok": False, "erro": f"comando desconhecido: {pedido.get('cmd')}",
                                      "comandos": list(COMANDOS)})
            return
        respondido = [False]

        def responder(r):
            if not respondido[0]:
                respondido[0] = True
                self._responder(conexao, r)
        try:
            self.tratar(pedido, responder)
        except Exception as e:  # noqa: BLE001
            responder({"ok": False, "erro": str(e)})

    def _responder(self, conexao, resposta):
        dados = (json.dumps(resposta, ensure_ascii=False) + "\n").encode()
        try:
            conexao.get_output_stream().write_all(dados, None)
            conexao.close(None)
        except GLib.Error:
            pass
        self._conexoes.discard(conexao)


INSTRUCAO_AGENTE = """[Ferramentas do chat do Simba OS: simba-chat]
Além do navegador, o chat tem estas ferramentas, pelo terminal:
  simba-chat perguntar "Pergunta?" "Opção 1" "Opção 2" ...   mostra botões na conversa e espera a pessoa escolher; a escolha (ou o que ela digitou) sai na saída padrão. Use quando precisar de uma decisão do usuário no meio da tarefa, em vez de terminar a resposta só para perguntar. Pode demorar: rode com tempo limite longo (até 10 min).
  simba-chat plano "Etapa 1" "Etapa 2" ...   mostra à pessoa, ao lado da conversa, o plano da tarefa com a etapa atual em andamento. É a sua primeira ação em todo pedido para criar, mudar, corrigir, instalar ou investigar algo, mesmo que pareça rápido; dispense só em perguntas e conversas. De 3 a 7 etapas curtas (2 a 5 palavras), no idioma da pessoa, sem termos técnicos, no gerúndio ("Definindo a linguagem", "Criando o layout", "Testando os botões"). A 1ª já começa em andamento.
  simba-chat passo N     ao começar a etapa N (as anteriores ficam concluídas); simba-chat passo fim quando terminar tudo. Só o agente principal atualiza o plano; junte com o próximo comando (&&) para não gastar tempo.
  simba-chat resultado <imagem ou vídeo> ["legenda"]   mostra no fim da resposta uma imagem do que você criou, ou um vídeo (mp4, webm…) ou GIF, que toca ali mesmo na conversa: use vídeo quando o que importa é o movimento. Sempre que criar ou mudar algo que dá para ver (site, programa com janela, jogo, desenho, gráfico, documento), tire uma foto dele pronto e funcionando e envie antes da resposta final. Página web: `simba-navegador abrir <endereço ou arquivo>` e `simba-navegador captura foto.png`. Programa: fotografe só a janela dele, nunca a tela inteira da pessoa. Não use para correções que não mudam nada visível.
  simba-chat mostrar <arquivo> [--linha N]   abre o arquivo no painel ao lado da conversa (código acompanha as mudanças; imagem aparece; vídeo toca). Use ao criar ou alterar um arquivo que a pessoa vai querer ver inteiro.
  simba-chat codigo <linguagem> "<título>" < arquivo   mostra um texto no painel de código.
  simba-chat notificar "texto"     avisa a pessoa (notificação do sistema), ex.: ao terminar algo demorado.
  simba-chat fechar                 fecha o painel de código.

A pessoa acompanha o trabalho só pela conversa: ela não vê o seu raciocínio nem a saída dos comandos. Antes de cada etapa, e quando descobrir algo importante, escreva na conversa uma ou duas frases simples: o que descobriu e o que vai fazer agora. Antes de algo demorado (testes, compilação, download), diga o que é e para que serve. Não passe vários minutos sem escrever nada. Se a ferramenta de comandos aceitar uma descrição, preencha no idioma da pessoa e sem termos técnicos: ela aparece na tela."""

# conversa retomada: o agente já leu as instruções (ou começou antes de estes comandos existirem)
LEMBRETE = """[Lembrete do chat] Pedido para criar, mudar, corrigir ou investigar algo: a primeira ação é `simba-chat plano "Etapa 1" "Etapa 2" ...` (3 a 7, curtas, no idioma da pessoa); depois rode `simba-chat passo N` ao começar cada uma e `simba-chat passo fim` no final. A pessoa só vê o que você escreve na conversa: antes de cada etapa, ao descobrir algo e antes de algo demorado, escreva uma ou duas frases simples dizendo o que achou e o que vai fazer. Criou ou mudou algo que dá para ver: antes da resposta final, fotografe o resultado (página web: `simba-navegador captura foto.png`) e rode `simba-chat resultado <imagem ou vídeo> "legenda"` (vídeo toca na própria conversa)."""

INSTRUCAO_LIVRE = """[Modo livre do chat]
O usuário deixou este chat no modo livre: você tem autonomia para executar comandos e alterar arquivos nesta máquina sem pedir aprovação. Quando um passo precisar de um comando, execute-o você mesmo em vez de pedir para o usuário rodar. Para comandos de administrador use `sudo -A <comando>` (o Simba mostra uma janela de senha com o comando visível); nunca peça a senha no chat. Antes de algo destrutivo ou difícil de desfazer (apagar dados, formatar, mexer em boot), pergunte com `simba-chat perguntar`."""
