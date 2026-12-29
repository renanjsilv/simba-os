"""Arquivos na rede dentro do programa do Windows: liga a Rede e a pasta do Explorador, mostra os pedidos, os avisos
e a janela de ajustes. Tudo que toca a rede ou o disco roda fora do fio da janela."""
import logging
import os
import sys
import threading
import tkinter as tk
from tkinter import filedialog

from . import tk_estilo as E

log = logging.getLogger("simba-remoto.rede")


class Arquivos:
    """`na_tela(fn)`: roda fn no fio da janela. `notificar(titulo, texto)`: aviso perto do relógio."""

    def __init__(self, root, na_tela, notificar):
        self.root, self.na_tela, self.notificar = root, na_tela, notificar
        self.rede = self.pasta = self.janela = None
        self.dialogo = None
        self.mudou = threading.Event()

    def iniciar(self):
        threading.Thread(target=self._iniciar, daemon=True, name="arquivos").start()

    def _iniciar(self):
        from .rede import Rede, publicar_local
        try:
            rede = Rede(self._perguntar, self._aviso)
            rede.iniciar()
        except OSError as e:                      # porta ocupada (outra conta do Windows aberta): o resto segue
            log.warning("arquivos na rede: %s", e)
            return
        self.rede = rede
        publicar_local(rede)
        if sys.platform == "win32":
            try:
                from .pasta_windows import PastaWindows
                p = PastaWindows(self.notificar)
                p.rede = rede
                p.iniciar()
                rede.montador = self.pasta = p
            except Exception:                     # Windows antigo ou disco sem suporte: enviar e receber seguem
                log.exception("pasta do Explorador")
        while not rede.sair.is_set():
            self.mudou.wait()
            self.mudou.clear()
            if rede.sair.is_set():
                return
            try:
                if self.pasta:
                    self.pasta.atualizar()
            except Exception:
                log.exception("atualizar a pasta")
            self.na_tela(self._redesenhar)

    def parar(self):
        if self.rede:
            r, self.rede = self.rede, None
            try:
                r.parar()
            except Exception:
                log.exception("parar arquivos")
            self.mudou.set()
            from .rede import _ficha_local
            _ficha_local().unlink(missing_ok=True)

    def ocupado(self):
        return bool(self.rede and any(t["estado"] in ("preparando", "esperando", "enviando")
                                      for t in list(self.rede.transf.values())))

    # ── a Rede chama (fora do fio da janela)
    def _perguntar(self, info):
        if os.environ.get("SIMBA_REMOTO_TESTE_ARQUIVOS"):
            r = os.environ["SIMBA_REMOTO_TESTE_ARQUIVOS"]
            return {"aceito": r != "nao", "gravar": r != "ver", "sempre": r == "sempre"}
        from .perfil import ler_foto
        from .rede import PRAZO_PEDIDO
        pronto, res = threading.Event(), {"aceito": False, "respondeu": False}

        def responder(r):
            res.update(r)
            pronto.set()

        def abrir():
            from .telas_tk import DialogoArquivos
            self.dialogo = DialogoArquivos(self.root, {**info, "foto": ler_foto(info)}, responder)
            self.root.bell()
        self.na_tela(abrir)
        if not pronto.wait(PRAZO_PEDIDO + 3):
            self.na_tela(lambda: self.dialogo and self.dialogo.cancelar())
        return dict(res)

    def _aviso(self, tipo, d):
        if tipo == "aparelhos":
            self.mudou.set()
        elif tipo == "chegou":
            self.notificar(f"{d['nome']} enviou para você", f"{os.path.basename(d['arquivo'])}, em Downloads › Simba Remoto")
        elif tipo == "transferencia" and d["estado"] == "pronto":
            self.notificar(f"Enviado para {d['nome']}", "1 arquivo" if d["n"] == 1 else f"{d['n']} arquivos")
        elif tipo == "transferencia" and d["estado"] == "erro":
            self.notificar(f"Não foi possível enviar para {d['nome']}", d["motivo"].capitalize())

    # ── janela de ajustes
    def abrir(self, base):
        if self.janela and self.janela.winfo_exists():
            self.janela.lift()
            self.janela.focus_force()
            return
        self.janela = base("Arquivos na rede")
        self.corpo = tk.Frame(self.janela.caixa, bg=E.CARTAO)
        self.corpo.pack(fill="both", expand=True)
        self._redesenhar()

    def _ajustar(self, **d):
        threading.Thread(target=lambda: self.rede and self.rede.ajustar(d), daemon=True).start()

    def _linha(self, titulo, sub="", texto=None, cmd=None):
        f = tk.Frame(self.corpo, bg=E.CAMPO, padx=E.px(12), pady=E.px(8))
        f.pack(fill="x", pady=(0, E.px(6)))
        t = tk.Frame(f, bg=E.CAMPO)
        t.pack(side="left", fill="x", expand=True)
        tk.Label(t, text=titulo, bg=E.CAMPO, fg=E.TEXTO, font=E.fonte(10), anchor="w").pack(fill="x")
        if sub:
            tk.Label(t, text=sub, bg=E.CAMPO, fg=E.APAGADO, font=E.fonte(8), anchor="w").pack(fill="x")
        if texto:
            E.Botao(f, texto, cmd, estilo="fantasma", tam=9, pady=2).pack(side="right")
        return f

    def _titulo(self, texto):
        tk.Label(self.corpo, text=texto, bg=E.CARTAO, fg=E.TEXTO, font=E.fonte(10, "bold"), anchor="w").pack(
            fill="x", pady=(E.px(12), E.px(6)))

    def _redesenhar(self):
        if not (self.janela and self.janela.winfo_exists()):
            return
        for w in self.corpo.winfo_children():
            w.destroy()
        tk.Frame(self.corpo, bg=E.CARTAO, width=E.px(440), height=1).pack()
        if not self.rede:
            tk.Label(self.corpo, text="Os arquivos na rede não puderam ser ligados. Feche outras cópias do Simba Remoto "
                     "e abra este programa de novo.", bg=E.CARTAO, fg=E.APAGADO, font=E.fonte(9), justify="left",
                     wraplength=E.px(430)).pack(anchor="w")
            return
        r = self.rede.resumo()
        f = self._linha("Aparecer para os aparelhos da rede", "Desligado: ninguém encontra este computador")
        E.Interruptor(f, r["visivel"], ao_mudar=lambda v: self._ajustar(visivel=v)).pack(side="right")
        if self.pasta:
            E.Botao(self.corpo, "Abrir a pasta Simba Remoto", lambda: os.startfile(str(self.pasta.raiz)),
                    estilo="principal", tam=10).pack(fill="x", pady=(E.px(4), 0))

        self._titulo("Aparelhos")
        for a in r["aparelhos"]:
            estado = ("Na rede" if a["perto"] else "Fora da rede") + (", acesso permitido" if a["liberado"] else "")
            self._linha(a["nome"], estado, "Esquecer" if a["liberado"] else None,
                        lambda i=a["id"]: self._ajustar(esquecer=i))
        if not r["aparelhos"]:
            self._linha("Nenhum aparelho encontrado", "Abra o Simba Remoto no outro aparelho, na mesma rede")

        self._titulo("Pastas que os outros podem ver")
        for n, c in r["pastas"].items():
            self._linha(n, c, "Tirar", lambda n=n: self._ajustar(pastas={k: v for k, v in r["pastas"].items() if k != n}))
        E.Botao(self.corpo, "Adicionar pasta…", lambda: self._adicionar(r["pastas"]), estilo="fantasma", tam=9).pack(anchor="w")

        self._titulo("Quem entra sem perguntar")
        for x in r["liberados"]:
            self._linha(x["nome"], "Vê, copia e envia" if x["gravar"] else "Só vê e copia", "Tirar",
                        lambda i=x["id"]: self._ajustar(tirar=i))
        if not r["liberados"]:
            self._linha("Ninguém por enquanto")

    def _adicionar(self, pastas):
        c = filedialog.askdirectory(parent=self.janela, title="Pasta que os outros podem ver")
        if c:
            c = os.path.normpath(c)
            base = os.path.basename(c) or c.replace(":", "").strip("\\/") or "Pasta"
            n, i = base, 2
            while n in pastas:
                n, i = f"{base} ({i})", i + 1
            self._ajustar(pastas={**pastas, n: c})
