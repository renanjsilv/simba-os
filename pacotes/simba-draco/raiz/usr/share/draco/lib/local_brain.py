"""The local AI (Ollama, the model chosen in "Agentes de IA") answering by voice.

The app's own way in (simba-ia-local) sends long instructions and general tools: on a computer
without a big GPU, reading them takes minutes. Here the instructions are short and always the same,
and `aquecer` makes the model read them while the person is still speaking, so only the question is
left to read. Its one tool runs Draco's own commands (dr-*), one at a time and without a shell:
a small model must not run anything it makes up.
"""
import json
import os
import shlex
import subprocess
import urllib.error

import config
from simba_i18n import t as _t

CTX = 8192
VOLTAS = 5
# what "pode mexer em tudo" adds to the voice-only list (config.VOICE_ONLY_TOOLS)
MAIS = {"dr-sistema": "*", "dr-tela": "*", "dr-arquivos": "*", "dr-whatsapp": "*"}

REGRAS = """Você é o Draco, assistente de voz do computador do {nome}. Responda em português do Brasil, como um amigo \
prestativo, em 1 ou 2 frases curtas: a resposta é lida em voz alta. Sem listas, markdown, emojis ou links.
O pedido vem de reconhecimento de voz e pode ter erros. Se for uma pergunta que você sabe, responda direto. \
Não invente: para fatos atuais (notícias, tempo, preços, jogos), busque com dr-web.
Para agir no computador, chame a ferramenta "comando" com uma linha destas, trocando o que está entre aspas:
dr-app abrir "nome" | dr-app fechar "nome"
dr-web buscar "pergunta"
dr-sistema volume 40 | volume +10 | volume mudo | brilho 70 | bateria
dr-midia pausar | continuar | proxima
dr-spotify tocar "busca"
dr-youtube tocar "busca"
dr-lembrete em "20 minutos" "texto" | as "21h" "texto" | timer "10 minutos" | lista
dr-maps rota "destino\""""
REGRAS_MAIS = """
dr-arquivos pasta "downloads" | abrir-recente pdf | buscar "nome"
dr-whatsapp enviar "nome" "mensagem" | anotar "texto"
dr-sistema bluetooth conectar "nome" | nao-perturbe liga | luz-noturna liga | print | bloquear"""
REGRAS_FIM = """
Só diga que fez algo depois que o comando confirmar. Depois, conte o resultado em uma frase."""
FERRAMENTA = [{"type": "function", "function": {
    "name": "comando", "description": "Executa um comando dr-* e devolve o resultado.",
    "parameters": {"type": "object", "required": ["linha"], "properties": {"linha": {"type": "string"}}}}}]


def regras(so_voz, nome):
    r = REGRAS.format(nome=nome) + ("" if so_voz else REGRAS_MAIS) + REGRAS_FIM
    if config.LING != "pt":
        r += "\n" + _t("Responda sempre em português do Brasil.")
    return r


def permitido(linha, so_voz):
    """The command as a list, or None when it isn't one of Draco's."""
    try:
        p = shlex.split(linha)
    except ValueError:
        return None
    if not p:
        return None
    subs = (config.VOICE_ONLY_TOOLS if so_voz else {**config.VOICE_ONLY_TOOLS, **MAIS}).get(p[0])
    if not subs or subs != "*" and (len(p) < 2 or p[1] not in subs):
        return None
    return p


def executar(linha, so_voz):
    p = permitido(linha, so_voz)
    if not p:
        return "Comando não permitido. Use só os da lista, um por vez."
    try:
        r = subprocess.run([os.path.join(config.CODIGO, "bin", p[0]), *p[1:]], stdin=subprocess.DEVNULL,
                           capture_output=True, text=True, errors="replace", timeout=90)
    except subprocess.TimeoutExpired:
        return "O comando demorou demais e foi parado."
    except OSError as e:
        return f"Erro: {e}"
    s = "\n".join(x for x in (r.stdout.strip(), r.stderr.strip()) if x) or "feito"
    return s[:1800] + (f"\n(falhou: código {r.returncode})" if r.returncode else "")


class Local:
    def __init__(self, ia, modelo, so_voz, nome):
        self.ia, self.modelo, self.so_voz = ia, modelo, so_voz
        self.sistema = {"role": "system", "content": regras(so_voz, nome)}
        self.tools = self.pensa = True

    def _corpo(self, msgs, **op):
        c = {"model": self.modelo, "stream": True, "keep_alive": "30m", "messages": [self.sistema, *msgs],
             "options": {"num_ctx": CTX, "temperature": 0.4, **op}}
        if self.pensa:
            c["think"] = False
        if self.tools:
            c["tools"] = FERRAMENTA
        return c

    def _pedir(self, msgs, **op):
        """The pieces of the answer; what the model doesn't support is dropped and asked again."""
        for _ in range(3):
            try:
                with self.ia._req("/api/chat", self._corpo(msgs, **op), timeout=240) as r:
                    for linha in r:
                        d = json.loads(linha)
                        if d.get("error"):
                            raise RuntimeError(d["error"])
                        yield d.get("message") or {}
                return
            except urllib.error.HTTPError as e:
                try:
                    erro = json.loads(e.read()).get("error") or str(e)
                except (ValueError, OSError):
                    erro = str(e)
                if self.pensa and "think" in erro.lower():
                    self.pensa = False
                elif self.tools and "tool" in erro.lower():
                    self.tools = False
                else:
                    raise RuntimeError(erro) from e

    def aquecer(self, turnos=()):
        """Loads the model and leaves the instructions (and the conversation) already read."""
        if not self.ia.iniciar_servidor():
            return
        for _ in self._pedir(mensagens(turnos) or [{"role": "user", "content": "oi"}], num_predict=1):
            pass

    def responder(self, pedido, turnos, mais, acao, fim):
        """mais(text) for each piece written, acao(command) before each action, fim() closes a sentence."""
        if not self.ia.iniciar_servidor():
            raise RuntimeError(_t("A IA local não abriu."))
        msgs = [*mensagens(turnos), {"role": "user", "content": pedido}]
        feitos = set()
        for volta in range(VOLTAS):
            texto, chamadas, pensando = "", [], False
            for m in self._pedir(msgs, num_predict=400):
                t = m.get("content") or ""
                texto += t
                if "<think>" in t:
                    pensando = True
                if t and not pensando:
                    mais(t)
                if "</think>" in t:
                    pensando = False
                chamadas += [c.get("function") or {} for c in m.get("tool_calls") or []]
            fim()
            if not chamadas:
                return
            msgs.append({"role": "assistant", "content": texto, "tool_calls": [{"function": c} for c in chamadas]})
            for c in chamadas:
                a = c.get("arguments") or {}
                linha = str(a.get("linha") or "") if isinstance(a, dict) else str(a)
                if linha in feitos:      # small models sometimes ask for the same thing again and again
                    saida = "Isso já foi feito. Responda agora."
                else:
                    feitos.add(linha)
                    acao(linha)
                    saida = executar(linha, self.so_voz)
                msgs.append({"role": "tool", "tool_name": "comando", "content": saida})


def mensagens(turnos):
    return [{"role": "user" if i % 2 == 0 else "assistant", "content": x} for i, (_q, x) in enumerate(turnos)]
