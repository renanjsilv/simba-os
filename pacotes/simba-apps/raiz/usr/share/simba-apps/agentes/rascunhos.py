"""Rascunho de cada conversa: o que está escrito (e anexado) e ainda não foi enviado.

Trocar de conversa esvazia a caixa de texto; o rascunho volta quando a conversa é reaberta, mesmo
depois de fechar o programa. A chave "" é a da conversa nova, que ainda não tem id.
"""
import json
import os
from pathlib import Path

from gi.repository import GLib

ARQUIVO = Path.home() / ".local/state/simba/agents/rascunhos.json"


def ler():
    try:
        dados = json.loads(ARQUIVO.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    if not isinstance(dados, dict):
        return {}
    return {c: {"texto": str(r.get("texto") or ""), "anexos": [str(a) for a in r.get("anexos") or []]}
            for c, r in dados.items() if isinstance(r, dict)}


def gravar(rascunhos):
    try:
        ARQUIVO.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
        temporario = ARQUIVO.with_suffix(".json.tmp")
        temporario.write_text(json.dumps(rascunhos, ensure_ascii=False), encoding="utf-8")
        os.chmod(temporario, 0o600)
        os.replace(temporario, ARQUIVO)
    except OSError:
        pass


class RascunhosMixin:
    def _iniciar_rascunhos(self):
        self.rascunhos = ler()
        self.rascunho_fonte = 0
        self.rascunho_mudo = False   # a caixa está sendo trocada pelo programa, não pela pessoa

    def _texto_escrito(self):
        return self.text_input_buf.get_text(*self.text_input_buf.get_bounds(), True)

    def _definir_rascunho(self, cid, texto, arquivos):
        if texto.strip() or arquivos:
            self.rascunhos[cid or ""] = {"texto": texto, "anexos": list(arquivos)}
        elif self.rascunhos.pop(cid or "", None) is None:
            return
        if not self.rascunho_fonte:
            self.rascunho_fonte = GLib.timeout_add(500, self._gravar_rascunhos)

    def _gravar_rascunhos(self):
        if self.rascunho_fonte:
            GLib.source_remove(self.rascunho_fonte)
            self.rascunho_fonte = 0
            gravar(self.rascunhos)
        return False

    def _rascunho_mudou(self):
        """A pessoa escreveu, apagou, enviou ou mexeu nos anexos da conversa aberta."""
        if not self.rascunho_mudo:
            self._definir_rascunho(self.conversa_id, self._texto_escrito(), self.anexos_pendentes)

    def _esvaziar_caixa(self):
        """Limpa a caixa ao trocar de conversa, sem mexer no rascunho guardado."""
        self.rascunho_mudo = True
        try:
            self.text_input_buf.set_text("")
            self._limpar_anexos()
        finally:
            self.rascunho_mudo = False

    def _restaurar_rascunho(self):
        """Põe na caixa o que estava escrito na conversa que acabou de abrir."""
        self._esvaziar_caixa()
        r = self.rascunhos.get(self.conversa_id or "")
        if not r:
            return
        self.rascunho_mudo = True
        try:
            self.text_input_buf.set_text(r["texto"])
            self.text_input_buf.place_cursor(self.text_input_buf.get_end_iter())
            for caminho in r["anexos"]:
                if Path(caminho).exists():
                    self._adicionar_anexo(caminho)
        finally:
            self.rascunho_mudo = False

    def _fila_para_rascunho(self, cid, fila):
        """Mensagens que esperavam a vez e não vão mais sair sozinhas voltam para o rascunho da conversa."""
        if not fila:
            return
        r = self.rascunhos.get(cid or "") or {"texto": "", "anexos": []}
        textos = [i["texto"] for i in fila if i["texto"]] + ([r["texto"]] if r["texto"].strip() else [])
        arquivos = [str(a) for i in fila for a in i.get("anexos") or []] + r["anexos"]
        fila.clear()
        self._definir_rascunho(cid, "\n\n".join(textos), dict.fromkeys(arquivos))
