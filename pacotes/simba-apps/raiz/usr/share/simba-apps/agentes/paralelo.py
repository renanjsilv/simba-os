"""Várias conversas respondendo ao mesmo tempo, cada uma com o estado e a tela dela.

A janela trabalha sempre com "a conversa atual" (self.ativo_bloco, self.fila, self.box_mensagens…).
Ao sair de uma conversa que ainda responde, esse conjunto inteiro é guardado, com os widgets vivos.
O que chega para ela roda em `_na_conversa`, que põe o conjunto dela no lugar só durante a chamada:
os passos, o texto, a fila e a troca de agente funcionam igual, à vista ou não.
"""
from gi.repository import GLib, Gtk

# atributo → valor numa conversa nova
ESTADO = {
    "conversa_id": lambda: None, "conversa_criada": lambda: None, "conversa_mensagens": list,
    "conversa_titulo_manual": lambda: None, "_titulo_na_barra": lambda: None,
    "sessoes": dict, "conversas_iniciadas": set, "usados": set, "fila": list, "perguntas": list,
    "agente_atual": lambda: None, "proc": lambda: None, "finalizado": lambda: True, "exec_atual": lambda: 0,
    "inicio_agente": lambda: 0.0, "interrompido": lambda: False, "anterior_passagem": lambda: None,
    "precisa_contexto": lambda: False, "render_fonte": lambda: 0, "salvar_fonte": lambda: 0,
    "ativo_texto": str, "ativo_mensagem": lambda: None, "ativo_bloco": lambda: None,
    "ativo_digitando": lambda: None, "ativo_duracao_lbl": lambda: None, "ativo_card": lambda: None,
    "ativo_modelo": lambda: None, "ativo_parser": lambda: None, "ativo_renderizado": lambda: False,
    "ativo_registro": lambda: None, "ativo_trechos": list, "ativo_prefixo": str, "ultimo_bloco": lambda: None,
}
# a conversa seguinte começa com os mesmos; cada uma guarda os seus
HERDADOS = ("work_dir", "agente_escolhido")


def nova_caixa():
    caixa = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, spacing=14)
    caixa.set_hexpand(True)
    caixa.set_margin_top(18)
    caixa.set_margin_bottom(18)
    return caixa


class ParaleloMixin:
    def _iniciar_paralelo(self):
        self.estados = {}        # cid → estado das conversas que respondem fora da tela
        self.segurar = set()     # sem processo por um instante, mas vão continuar (ex.: trocando de modelo)
        self.em_fundo = False    # rodando algo de uma conversa que não está na tela
        self.uso_sujo = False
        self.agente_escolhido = None
        for nome, novo in ESTADO.items():
            setattr(self, nome, novo())

    def _tirar_estado(self):
        return {n: getattr(self, n) for n in (*ESTADO, *HERDADOS, "box_mensagens")}

    def _por_estado(self, estado):
        for nome, valor in estado.items():
            setattr(self, nome, valor)

    def _mostrar_caixa(self):
        """Põe na tela as mensagens da conversa atual."""
        antiga = self.moldura_mensagens.get_first_child()
        if antiga is not self.box_mensagens:
            if antiga is not None:
                self.moldura_mensagens.remove(antiga)
            self.moldura_mensagens.append(self.box_mensagens)

    def _sair_da_conversa(self):
        """Guarda a conversa da tela se ela ainda responde e deixa uma nova no lugar."""
        cid = self.conversa_id
        if cid not in self.execucoes and cid not in self.segurar:
            return False
        self.agente_escolhido = self.dropdown.atual().get("id")
        self.estados[cid] = self._tirar_estado()
        self._por_estado({n: novo() for n, novo in ESTADO.items()})
        self.box_mensagens = nova_caixa()
        self._mostrar_caixa()
        return True

    def _na_conversa(self, cid, fn, *args, **kw):
        """Roda `fn` com o estado da conversa `cid`; False se ela já não está em andamento."""
        if cid == self.conversa_id:
            return fn(*args, **kw)
        estado = self.estados.pop(cid, None)
        if estado is None:
            return False
        aqui, antes = self._tirar_estado(), self.em_fundo
        self._por_estado(estado)
        self.em_fundo = True
        try:
            return fn(*args, **kw)
        finally:
            if cid in self.execucoes or cid in self.segurar:
                self.estados[cid] = self._tirar_estado()
            self._por_estado(aqui)
            self.em_fundo = antes
            if self.uso_sujo and not antes:
                self.uso_sujo = False
                self._atualizar_uso_ui()

    def _depois(self, ms, fn):
        """timeout_add que vale para a conversa de agora, mesmo se outra estiver aberta na hora."""
        cid = self.conversa_id
        return GLib.timeout_add(ms, lambda: (self._na_conversa(cid, fn), False)[1])
