"""Janela do Simba Remoto para Windows (Tkinter). Mesmo servidor/protocolo da versão do Simba OS.

A janela abre na hora: o servidor (aiortc/av/numpy, pesados) é importado e iniciado numa thread."""
import asyncio
import logging
import os
import queue
import sys
import threading
import tkinter as tk

from . import tk_estilo as E
from .config import (carregar_config, definir_senha, novo_codigo, obter_recentes, remover_recente,
                     salvar_config)
from .sinal import formatar_codigo
from .versao import VERSAO

log = logging.getLogger("simba-remoto")
SLOGAN = "Acesse seus computadores de qualquer lugar"


def _recurso(nome):
    base = getattr(sys, "_MEIPASS", os.path.dirname(os.path.abspath(__file__)))
    return os.path.join(base, nome)


def _centralizar(janela, pai=None):
    janela.update_idletasks()
    w, h = janela.winfo_reqwidth(), janela.winfo_reqheight()
    if pai is not None and pai.winfo_ismapped():
        x = pai.winfo_rootx() + (pai.winfo_width() - w) // 2
        y = pai.winfo_rooty() + (pai.winfo_height() - h) // 3
    else:
        x = (janela.winfo_screenwidth() - w) // 2
        y = (janela.winfo_screenheight() - h) // 3
    janela.geometry(f"+{max(0, x)}+{max(0, y)}")


class Abas(tk.Frame):
    """Faixa de abas no topo: Início, uma por conexão e o "+"."""

    FUNDO = "#0F1012"

    def __init__(self, pai, escolher, fechar, nova):
        super().__init__(pai, bg=self.FUNDO, height=E.px(38))
        self.pack_propagate(False)
        self.escolher, self.fechar = escolher, fechar
        self.itens = {}                     # visualizador (None = Início) -> peças da aba
        self.mais = E.Botao(self, "+", nova, estilo="plano", tam=13, padx=12, pady=2)
        self.mais.pack(side="left", padx=E.px(4))
        self.por(None, "Início")
        self.marcar(None)

    def por(self, qual, nome, cor=None):
        """Cria a aba ou atualiza nome e cor do ponto."""
        p = self.itens.get(qual)
        if p is None:
            f = tk.Frame(self, bg=self.FUNDO, cursor="hand2")
            p = self.itens[qual] = {"f": f, "risco": tk.Frame(f, bg=self.FUNDO, height=E.px(2))}
            p["risco"].pack(side="top", fill="x")
            if qual is not None:
                p["ponto"] = E.Ponto(f, E.AVISO, tam=8)
                p["ponto"].pack(side="left", padx=(E.px(12), 0))
            p["nome"] = tk.Label(f, bg=self.FUNDO, fg=E.APAGADO, font=E.fonte(10))
            p["nome"].pack(side="left", padx=(E.px(8 if qual is not None else 16), E.px(4 if qual is not None else 16)))
            for w in (f, p["nome"], p.get("ponto")):
                if w is not None:
                    w.bind("<Button-1>", lambda e: self.escolher(qual))
                    if qual is not None:
                        w.bind("<Button-2>", lambda e: self.fechar(qual))
            if qual is not None:
                p["x"] = E.Botao(f, "✕", lambda: self.fechar(qual), estilo="fantasma", tam=8, padx=6, pady=2)
                p["x"].pack(side="left", padx=(0, E.px(6)))
            f.pack(side="left", fill="y", before=self.mais)
        p["texto"] = nome
        if cor:
            p["ponto"].cor(cor)
        self._nomes()

    def tirar(self, qual):
        self.itens.pop(qual)["f"].destroy()
        self._nomes()

    def _nomes(self):
        limite = 24 if len(self.itens) <= 5 else 12 if len(self.itens) <= 8 else 6
        for p in self.itens.values():
            t = p["texto"]
            p["nome"].config(text=t if len(t) <= limite else t[:limite - 1] + "…")

    def marcar(self, qual):
        for k, p in self.itens.items():
            cor = E.FUNDO if k is qual else self.FUNDO
            for nome in ("f", "nome", "ponto", "x"):
                if nome in p:
                    p[nome].config(bg=cor)
            if "x" in p:
                p["x"]._fundo = cor
            p["nome"].config(fg=E.TEXTO if k is qual else E.APAGADO)
            p["risco"].config(bg=E.TEXTO if k is qual else self.FUNDO)


class App:
    def __init__(self, codigo_inicial=None, segundo_plano=False):
        E.configurar_dpi()
        self.root = tk.Tk()
        E.iniciar_escala(self.root)
        self.root.withdraw()
        self.root.title("Simba Remoto")
        self.root.configure(bg=E.FUNDO)
        try:
            self.icone = tk.PhotoImage(file=_recurso("simba.png"))
            if sys.platform != "win32":
                self.root.iconphoto(True, self.icone)
            fator = max(1, self.icone.width() // E.px(40))
            self.icone_peq = self.icone.subsample(fator) if fator > 1 else self.icone
        except Exception:
            self.icone = self.icone_peq = None
        if sys.platform == "win32":
            try:
                self.root.iconbitmap(default=_recurso("simba.ico"))
            except Exception:
                pass

        self.eventos = queue.Queue()
        self.loop = None
        self.servidor = None
        self.dialogos = {}
        self.painel = None
        self.conversas = {}             # chave do aparelho -> ConversaJanela
        self.cfg = carregar_config()
        self.bandeja = None
        self.avisou_bandeja = False
        self.saindo = False

        self._montar()
        self.root.update_idletasks()
        largura, alt = self._tamanho_ideal()
        self.root.minsize(min(largura, E.px(860)), E.px(400))
        # tamanho e lugar de quando a janela é restaurada; ela abre maximizada
        x = (self.root.winfo_screenwidth() - largura) // 2
        y = (self.root.winfo_screenheight() - alt) // 3
        self.restaurada = f"{largura}x{alt}+{max(0, x)}+{max(0, y)}"
        self.root.geometry(self.restaurada)
        self.maximizada = True
        self._iniciar_bandeja()
        if not (segundo_plano and self.bandeja):
            self._aparecer()
        E.janela_escura(self.root)
        self.root.protocol("WM_DELETE_WINDOW", self._fechar)
        self.root.after(80, self._processar_eventos)
        # o servidor começa depois que a janela já apareceu
        self.root.after(50, self._iniciar_servidor)
        from .arquivos_tk import Arquivos
        self.arquivos = Arquivos(self.root, lambda fn: self.eventos.put(("fazer", fn)),
                                 lambda t, s: self.eventos.put(("fazer", lambda: self.bandeja and self.bandeja.avisar(t, s))))
        self.arquivos.iniciar()
        from .perfil import foto_conta
        threading.Thread(target=foto_conta, daemon=True, name="foto").start()     # já pronta ao conectar
        self.versao_nova = None
        if sys.platform == "win32":
            from . import atualizar
            for ms in (15_000, 90_000):              # quem trouxe esta versão pode ainda estar fechando
                self.root.after(ms, atualizar.limpar_windows)
            atualizar.vigiar(lambda x: self.eventos.put(("versao", x["versao"])))
        if self._instalavel(perguntar=True) and not codigo_inicial and not segundo_plano:
            self.root.after(1500, self._dialogo_instalar)
        if codigo_inicial:
            self.root.after(300, lambda: self._conectar(codigo_inicial))

    # ------------------------------------------------------------------ interface
    def _montar(self):
        r = self.root
        # conteúdo com rolagem (a janela pode ficar mais alta que a tela em escala 150%)
        # tudo numa janela só: a aba Início e uma aba por conexão
        self.aba = None                     # conexão mostrada; None = Início
        self.conexoes = []
        self.em_tela_cheia = False
        self.faixa = Abas(r, self.mostrar_aba, self.fechar_aba, self.ir_para_inicio)
        self.faixa.pack(fill="x", side="top")
        r.bind("<F11>", lambda e: self.aba and self.tela_cheia(not self.em_tela_cheia))
        self.aviso_versao = tk.Frame(r, bg=E.CARTAO, padx=E.px(20), pady=E.px(8))      # aparece com versão nova
        self.lbl_versao = tk.Label(self.aviso_versao, bg=E.CARTAO, fg=E.TEXTO, font=E.fonte(10))
        self.lbl_versao.pack(side="left")
        E.Botao(self.aviso_versao, "Atualizar agora", self._atualizar_agora, estilo="principal", tam=9,
                pady=4).pack(side="right")
        self.tela = tk.Canvas(r, bg=E.FUNDO, highlightthickness=0, bd=0)
        self.tela.pack(fill="both", expand=True)
        base = self.base = tk.Frame(self.tela, bg=E.FUNDO, padx=E.px(20), pady=E.px(18))
        self._id_base = self.tela.create_window(0, 0, window=base, anchor="nw")
        base.bind("<Configure>", lambda e: self._area_rolagem())
        self.tela.bind("<Configure>", self._encaixar)
        r.bind_all("<MouseWheel>", self._rolar)
        r.bind_all("<Button-4>", lambda e: self.aba or self.tela.yview_scroll(-2, "units"))
        r.bind_all("<Button-5>", lambda e: self.aba or self.tela.yview_scroll(2, "units"))

        # cabeçalho (igual ao celular)
        cab = tk.Frame(base, bg=E.FUNDO)
        cab.pack(fill="x")

        # duas colunas (janela 16:9): acessar à esquerda, este computador à direita
        colunas = tk.Frame(base, bg=E.FUNDO)
        colunas.pack(fill="both", expand=True, pady=(E.px(18), 0))
        colunas.columnconfigure(0, weight=1, uniform="col")
        colunas.columnconfigure(1, weight=1, uniform="col")
        esq = tk.Frame(colunas, bg=E.FUNDO)
        esq.grid(row=0, column=0, sticky="new", padx=(0, E.px(12)))
        dir_ = tk.Frame(colunas, bg=E.FUNDO)
        dir_.grid(row=0, column=1, sticky="new", padx=(E.px(12), 0))
        if self.icone_peq:
            tk.Label(cab, image=self.icone_peq, bg=E.FUNDO).pack(side="left", padx=(0, E.px(12)))
        t = tk.Frame(cab, bg=E.FUNDO)
        t.pack(side="left")
        tk.Label(t, text="Simba Remoto", bg=E.FUNDO, fg=E.TEXTO, font=E.fonte(17, "bold")).pack(anchor="w")
        tk.Label(t, text=SLOGAN, bg=E.FUNDO, fg=E.APAGADO, font=E.fonte(9)).pack(anchor="w")
        self.bt_menu = E.Botao(cab, "⋯", self._abrir_menu, estilo="fantasma", tam=14, padx=10, pady=0)
        self.bt_menu.pack(side="right")
        self.menu = tk.Menu(r, tearoff=0, bg=E.CARTAO, fg=E.TEXTO, activebackground=E.HOVER,
                            activeforeground=E.TEXTO, bd=0, font=E.fonte(9))
        self.menu.add_command(label="Nome e foto", command=self._dialogo_nome)
        self.menu.add_command(label="Arquivos na rede", command=lambda: self.arquivos.abrir(self._dialogo_base))
        self.menu.add_command(label="Gerar novo endereço", command=self._novo_codigo)
        self.menu.add_command(label="Esquecer aparelhos confiáveis", command=self._esquecer_aparelhos)
        if self._instalavel():
            self.menu.add_command(label="Instalar neste computador…", command=self._dialogo_instalar)
        self.menu.add_command(label="Sobre o Simba Remoto", command=self._sobre)
        self.menu.add_separator()
        self.menu.add_command(label="Sair", command=self._sair)

        # --- acessar outro computador
        c = E.Cartao(esq)
        c.pack(fill="x")
        tk.Label(c, text="Endereço do computador", bg=E.CARTAO, fg=E.TEXTO,
                 font=E.fonte(11, "bold")).pack(anchor="w")
        tk.Label(c, text="Os 9 dígitos que aparecem no Simba Remoto do outro computador.",
                 bg=E.CARTAO, fg=E.APAGADO, font=E.fonte(9)).pack(anchor="w", pady=(E.px(2), E.px(12)))
        self.campo_codigo = E.Campo(c, dica="000 000 000", tam=20, centro=True, width=12)
        self.campo_codigo.pack(fill="x")
        self.campo_codigo.entrada.bind("<KeyRelease>", self._formatar_codigo)
        self.campo_codigo.entrada.bind("<Return>", lambda e: self._conectar())
        self.bt_conectar = E.Botao(c, "Conectar", self._conectar, estilo="principal", tam=11, peso="bold",
                                   padx=20, pady=12)
        self.bt_conectar.pack(fill="x", pady=(E.px(12), 0))
        self.lbl_aviso_codigo = tk.Label(c, text="", bg=E.CARTAO, fg=E.AVISO, font=E.fonte(8))
        self.lbl_aviso_codigo.pack(anchor="w")

        # --- nesta rede / recentes
        self.caixa_vizinhos = tk.Frame(esq, bg=E.FUNDO)
        self.caixa_vizinhos.pack(fill="x")
        self.vizinhos = []
        self.caixa_recentes = tk.Frame(esq, bg=E.FUNDO)
        self.caixa_recentes.pack(fill="x")

        # --- este computador
        c = E.Cartao(dir_)
        c.pack(fill="x")
        topo = tk.Frame(c, bg=E.CARTAO)
        topo.pack(fill="x")
        tk.Label(topo, text="Este computador", bg=E.CARTAO, fg=E.TEXTO, font=E.fonte(11, "bold")).pack(side="left")
        self.bt_copiar = E.Botao(topo, "Copiar", self._copiar, estilo="plano", tam=9, padx=10, pady=3)
        self.bt_copiar.pack(side="right")
        tk.Label(c, text="Passe este endereço para quem vai acessar.", bg=E.CARTAO, fg=E.APAGADO,
                 font=E.fonte(9)).pack(anchor="w", pady=(E.px(2), 0))
        self.lbl_codigo = tk.Label(c, text=formatar_codigo(self.cfg["codigo"]), bg=E.CARTAO, fg=E.TEXTO,
                                   font=E.fonte(26, "bold"))
        self.lbl_codigo.pack(pady=(E.px(8), E.px(10)))

        est = tk.Frame(c, bg=E.CAMPO, padx=E.px(14), pady=E.px(10))
        est.pack(fill="x")
        self.ponto_estado = E.Ponto(est, E.AVISO, tam=8)
        self.ponto_estado.pack(side="left", padx=(0, E.px(12)))
        tx = tk.Frame(est, bg=E.CAMPO)
        tx.pack(side="left", fill="x", expand=True)
        self.lbl_estado = tk.Label(tx, text="Preparando…", bg=E.CAMPO, fg=E.TEXTO, font=E.fonte(10, "bold"),
                                   anchor="w")
        self.lbl_estado.pack(fill="x")
        self.lbl_sub_estado = tk.Label(tx, text="Só um instante", bg=E.CAMPO, fg=E.APAGADO,
                                       font=E.fonte(8), anchor="w", justify="left", wraplength=E.px(380))
        self.lbl_sub_estado.pack(fill="x")
        self.bt_desconectar = E.Botao(est, "Desconectar", self._desconectar, estilo="perigo", tam=9, pady=4)

        # --- acesso sem supervisão
        c = E.Cartao(dir_)
        c.pack(fill="x", pady=(E.px(18), 0))
        a = tk.Frame(c, bg=E.CARTAO)
        a.pack(fill="x")
        txa = tk.Frame(a, bg=E.CARTAO)
        txa.pack(side="left", fill="x", expand=True)
        tk.Label(txa, text="Acesso sem supervisão", bg=E.CARTAO, fg=E.TEXTO, font=E.fonte(10, "bold")).pack(anchor="w")
        tk.Label(txa, text="Entre neste computador com uma senha, sem precisar que alguém aceite.",
                 bg=E.CARTAO, fg=E.APAGADO, font=E.fonte(8), justify="left").pack(anchor="w")
        self.lbl_senha = tk.Label(txa, text="", bg=E.CARTAO, fg=E.DESTAQUE, font=E.fonte(8, "underline"),
                                  cursor="hand2")
        self.lbl_senha.pack(anchor="w", pady=(E.px(4), 0))
        self.lbl_senha.bind("<Button-1>", lambda e: self._dialogo_senha())
        self.interruptor = E.Interruptor(a, ao_mudar=self._alternar_auto)
        self.interruptor.pack(side="right")
        self._atualizar_senha()

        # --- como funciona (mesmos textos do celular)
        c = E.Cartao(dir_)
        c.pack(fill="x", pady=(E.px(18), 0))
        for i, (simbolo, titulo, sub) in enumerate((
                ("raio", "Conexão Instantânea",
                 "Acesse e controle outros computadores com alta velocidade e baixa latência."),
                ("telas", "Multiplataforma", "Conecte com computadores Linux e Windows, e também pelo celular."),
                ("cadeado", "Criptografia de ponta a ponta",
                 "Sua transmissão de tela e comandos de mouse e teclado são totalmente protegidos."))):
            ln = tk.Frame(c, bg=E.CARTAO)
            ln.pack(fill="x", pady=(0 if i == 0 else E.px(10), 0))
            E.icone(ln, simbolo, tam=12, width=2, anchor="n").pack(side="left", anchor="n", padx=(0, E.px(8)))
            col = tk.Frame(ln, bg=E.CARTAO)
            col.pack(side="left", fill="x", expand=True)
            tk.Label(col, text=titulo, bg=E.CARTAO, fg=E.TEXTO, font=E.fonte(10, "bold")).pack(anchor="w")
            tk.Label(col, text=sub, bg=E.CARTAO, fg=E.APAGADO, font=E.fonte(8), justify="left", anchor="w",
                     wraplength=E.px(420)).pack(anchor="w", fill="x")
        self._atualizar_recentes()

    def _encaixar(self, e):
        """Janela larga (maximizada): o conteúdo fica no centro, sem esticar."""
        largura = min(e.width, E.px(1240))
        self.tela.itemconfigure(self._id_base, width=largura)
        self.tela.coords(self._id_base, (e.width - largura) // 2, 0)
        self._area_rolagem()

    def _area_rolagem(self):
        self.tela.configure(scrollregion=(0, 0, self.tela.winfo_width(), self.base.winfo_reqheight()))

    def _rolar(self, e):
        if self.aba is None and self.tela.winfo_height() < self.base.winfo_reqheight():
            self.tela.yview_scroll(int(-e.delta / 120) * 2, "units")

    def _abrir_menu(self):
        self.menu.tk_popup(self.bt_menu.winfo_rootx(), self.bt_menu.winfo_rooty() + self.bt_menu.winfo_height())

    def _sobre(self):
        d = self._dialogo_base("Sobre")
        tk.Label(d.caixa, text=f"Simba Remoto {VERSAO}", bg=E.CARTAO, fg=E.TEXTO,
                 font=E.fonte(13, "bold")).pack(anchor="w")
        tk.Label(d.caixa, text=f"{SLOGAN}. Rápido, gratuito e com criptografia de ponta a ponta "
                               "— no Linux, no Windows e no celular.\n\nSimba OS",
                 bg=E.CARTAO, fg=E.APAGADO, font=E.fonte(9), wraplength=E.px(340), justify="left"
                 ).pack(anchor="w", pady=(E.px(6), E.px(14)))
        E.Botao(d.caixa, "Fechar", d.destroy, estilo="principal").pack(anchor="e")
        _centralizar(d, self.root)

    # ------------------------------------------------------------------ acessar
    def _formatar_codigo(self, e=None):
        if e is not None and e.keysym in ("Left", "Right", "Home", "End", "Tab", "Return"):
            return
        ent = self.campo_codigo.entrada
        if self.campo_codigo._mostrando_dica:
            return
        d = "".join(c for c in ent.get() if c.isdigit())[:9]
        fmt = " ".join(d[i:i + 3] for i in range(0, len(d), 3))
        if fmt != ent.get():
            ent.delete(0, tk.END)
            ent.insert(0, fmt)
            ent.icursor(tk.END)
        self.lbl_aviso_codigo.config(text="")
        if len(d) == 9:
            self._preaquecer(d)         # enquanto a pessoa vai até o botão, o caminho já é preparado

    def _preaquecer(self, codigo):
        if self.loop and self.servidor and getattr(self.servidor, "canal", None):
            self.loop.call_soon_threadsafe(self.servidor.preaquecer, codigo)

    def _conectar(self, codigo=None):
        texto = codigo if codigo is not None else self.campo_codigo.get()
        d = "".join(c for c in texto if c.isdigit())
        if len(d) != 9:
            self.lbl_aviso_codigo.config(text="O endereço tem 9 dígitos.")
            self.campo_codigo.entrada.focus_set()
            return
        if d == self.cfg.get("codigo"):
            self.lbl_aviso_codigo.config(text="Esse é o endereço deste próprio computador.")
            return
        self.lbl_aviso_codigo.config(text="")
        self.campo_codigo.limpar()
        aberta = next((v for v in self.conexoes if v.codigo == d), None)
        if aberta:                          # já tem aba para este computador
            self.mostrar_aba(aberta)
            if aberta.estado == "parado":
                aberta.tentar_de_novo()
            return
        from .visualizador_tk import VisualizadorTk
        pronto = bool(self.loop and self.servidor and getattr(self.servidor, "canal", None))
        v = VisualizadorTk(self.root, self, d, self.cfg.get("nome"),
                           servidor=self.servidor if pronto else None, loop=self.loop if pronto else None)
        self.conexoes.append(v)
        self.aba_mudou(v)
        self.mostrar_aba(v)
        self.root.after(1500, self._atualizar_recentes)

    # ------------------------------------------------------------------ abas
    def aba_ativa(self, v):
        return self.aba is v

    def aba_mudou(self, v):
        """Nome e estado da conexão na aba."""
        if v not in self.conexoes:
            return
        self.faixa.por(v, v.nome, {"conectado": E.OK, "parado": E.PERIGO}.get(v.estado, E.AVISO))
        self.faixa.marcar(self.aba)
        self._titulo()

    def _titulo(self):
        self.root.title(f"{self.aba.nome} — Simba Remoto" if self.aba else "Simba Remoto")

    def mostrar_aba(self, v):
        if v is self.aba:
            return
        antes, self.aba = self.aba, v
        if antes is not None:
            antes.mostrada(False)
        (antes or self.tela).pack_forget()
        (v or self.tela).pack(fill="both", expand=True)
        self.faixa.marcar(v)
        self._titulo()
        if v is None:
            if self.em_tela_cheia:
                self.tela_cheia(False)
            self.root.focus_set()
        else:
            v.mostrada(True)

    def ir_para_inicio(self):
        self.mostrar_aba(None)
        self.campo_codigo.entrada.focus_set()

    def fechar_aba(self, v, esperar=False):
        if v not in self.conexoes:
            return
        if v is self.aba:
            self.ir_para_inicio()
        self.conexoes.remove(v)
        self.faixa.tirar(v)
        v.encerrar(esperar)
        self._atualizar_recentes()

    def _fechar_conexoes(self, esperar=False):
        for v in list(self.conexoes):
            self.fechar_aba(v, esperar)

    def tela_cheia(self, sim):
        self.em_tela_cheia = sim
        self.root.attributes("-fullscreen", sim)
        if sim:
            self.faixa.pack_forget()
        else:
            self.faixa.pack(fill="x", side="top", before=self.aba or self.tela)
        if self.aba:
            self.aba.tela_cheia_mudou(sim)

    def _secao(self, pai, titulo, viva=False):
        for w in pai.winfo_children():
            w.destroy()
        pai.configure(height=1)                     # Tk não encolhe um quadro que ficou vazio
        t = tk.Frame(pai, bg=E.FUNDO)
        t.pack(fill="x", pady=(E.px(18), E.px(8)), padx=(E.px(4), 0))
        if viva:
            E.Ponto(t, E.OK, tam=8).pack(side="left", padx=(0, E.px(8)))
        tk.Label(t, text=titulo, bg=E.FUNDO, fg=E.TEXTO if viva else E.APAGADO,
                 font=E.fonte(10, "bold")).pack(side="left")
        cartao = tk.Frame(pai, bg=E.CARTAO, pady=E.px(4))
        cartao.pack(fill="x")
        return cartao

    def _atualizar_vizinhos(self, lista):
        self.vizinhos = lista
        if not lista:
            for w in self.caixa_vizinhos.winfo_children():
                w.destroy()
            self.caixa_vizinhos.configure(height=1)
        else:
            cartao = self._secao(self.caixa_vizinhos, "Nesta rede", viva=True)
            for v in lista[:6]:
                self._linha_pc(cartao, v["codigo"], v["nome"],
                               f"{formatar_codigo(v['codigo'])} · {'Windows' if v.get('so') == 'windows' else 'Linux'}",
                               E.OK, remover=False)
        self._atualizar_recentes()

    def _atualizar_recentes(self):
        na_rede = {v["codigo"] for v in self.vizinhos}
        recentes = [r for r in obter_recentes() if r.get("codigo") not in na_rede][:5]
        if not recentes:
            for w in self.caixa_recentes.winfo_children():
                w.destroy()
            self.caixa_recentes.configure(height=1)
        else:
            cartao = self._secao(self.caixa_recentes, "Recentes")
            for r in recentes:
                cod = r.get("codigo", "")
                nome = r.get("nome") or cod
                self._linha_pc(cartao, cod, formatar_codigo(cod) if nome == cod else nome,
                               "" if nome == cod else formatar_codigo(cod), E.APAGADO)
        self._ajustar_altura()

    def _linha_pc(self, pai, cod, nome, detalhe, cor, remover=True):
        linha = tk.Frame(pai, bg=E.CARTAO, cursor="hand2", padx=E.px(12), pady=E.px(8))
        linha.pack(fill="x")
        ic = (tk.Label(linha, text="●", bg=E.CARTAO, fg=cor, font=E.fonte(11)) if cor == E.OK
              else E.icone(linha, "pc", cor=E.APAGADO, tam=12))
        ic.pack(side="left", padx=(0, E.px(12)))
        tx = tk.Frame(linha, bg=E.CARTAO)
        tx.pack(side="left", fill="x", expand=True)
        n = tk.Label(tx, text=nome, bg=E.CARTAO, fg=E.TEXTO, font=E.fonte(10), anchor="w")
        n.pack(fill="x")
        cl = tk.Label(tx, text=detalhe, bg=E.CARTAO, fg=E.APAGADO, font=E.fonte(8), anchor="w")
        if detalhe:
            cl.pack(fill="x")
        seta = tk.Label(linha, text="›", bg=E.CARTAO, fg=E.APAGADO, font=E.fonte(14))
        seta.pack(side="right")
        x = tk.Label(linha, text="✕" if remover else "", bg=E.CARTAO, fg="#5c5e65", font=E.fonte(9),
                     padx=E.px(8), cursor="hand2")
        x.pack(side="right")
        partes = (linha, ic, tx, n, cl, seta, x)

        def hover(cor, ps=partes):
            for p in ps:
                p.config(bg=cor)
        for p in partes:
            p.bind("<Enter>", lambda e, h=hover: h(E.HOVER))
            p.bind("<Leave>", lambda e, h=hover: h(E.CARTAO))
        for p in partes[:-1]:
            p.bind("<Button-1>", lambda e, cd=cod: self._conectar(cd))
        if remover:
            x.bind("<Button-1>", lambda e, cd=cod: self._remover_recente(cd))

    def _remover_recente(self, codigo):
        remover_recente(codigo)
        self._atualizar_recentes()

    def _tamanho_ideal(self):
        """Janela 16:9; cresce na altura só se o conteúdo não couber (até 90% da tela)."""
        largura = min(E.px(1120), int(self.root.winfo_screenwidth() * 0.92))
        alt = max(largura * 9 // 16, self.base.winfo_reqheight() + self.faixa.winfo_reqheight())
        return largura, min(alt, int(self.root.winfo_screenheight() * 0.9))

    def _ajustar_altura(self):
        self.root.update_idletasks()
        if self.aba is None and self.root.state() == "normal" and hasattr(self, "tela") and self.root.winfo_ismapped():
            _l, alt = self._tamanho_ideal()
            if alt > self.root.winfo_height():
                self.root.geometry(f"{self.root.winfo_width()}x{alt}")

    # ------------------------------------------------------------------ este PC
    def _copiar(self):
        self.root.clipboard_clear()
        self.root.clipboard_append(self.cfg["codigo"])
        self.bt_copiar.config(text="Copiado ✓")
        self.root.after(1500, lambda: self.bt_copiar.config(text="Copiar"))

    def _estado(self, titulo, sub, cor=E.OK, conectado=False):
        self.lbl_estado.config(text=titulo)
        self.lbl_sub_estado.config(text=sub)
        self.ponto_estado.cor(cor)
        if conectado:
            self.bt_desconectar.pack(side="right", padx=(E.px(8), 0))
        else:
            self.bt_desconectar.pack_forget()

    def _atualizar_senha(self):
        tem = bool(self.cfg.get("senha_chave"))
        self.lbl_senha.config(text="Trocar senha" if tem else "Definir senha")
        self.interruptor.definir(bool(self.cfg.get("autonomo")) and tem)

    def _alternar_auto(self, ligado):
        if ligado:
            if not self.cfg.get("senha_chave"):
                self.interruptor.definir(False)
                self._dialogo_senha()
                return
            self.cfg["autonomo"] = True
            salvar_config(self.cfg)
        else:
            self.cfg = definir_senha(None)
        if self.servidor:
            self.servidor.cfg = self.cfg
        self._atualizar_senha()

    def _dialogo_base(self, titulo):
        d = tk.Toplevel(self.root, bg=E.FUNDO)
        d.title(titulo)
        d.transient(self.root)
        d.resizable(False, False)
        d.caixa = E.Cartao(d, padding=22)
        d.caixa.pack(fill="both", expand=True, padx=1, pady=1)
        E.janela_escura(d)
        return d

    # ------------------------------------------------------------- instalar (opcional, só no Windows)
    def _instalavel(self, perguntar=False):
        if sys.platform != "win32":
            return False
        from . import instalar_windows as I
        return I.perguntar() if perguntar else I.disponivel()

    def _dialogo_instalar(self):
        from . import instalar_windows as I
        d = self._dialogo_base("Instalar o Simba Remoto")
        cx = d.caixa
        tk.Label(cx, text="Instalar neste computador?", bg=E.CARTAO, fg=E.TEXTO,
                 font=E.fonte(13, "bold")).pack(anchor="w")
        txt = tk.Label(cx, text="O programa vai para Arquivos de Programas e aparece no menu Iniciar. "
                                "O Windows vai pedir sua permissão.\n\nSe preferir, continue usando sem instalar: "
                                "funciona igual.", bg=E.CARTAO, fg=E.APAGADO, font=E.fonte(9), justify="left",
                       wraplength=E.px(400))
        txt.pack(anchor="w", pady=(E.px(6), E.px(12)))
        tk.Frame(cx, bg=E.CARTAO, width=E.px(410), height=1).pack()      # largura fixa: o texto muda depois
        atalho = tk.BooleanVar(master=d, value=True)
        tk.Checkbutton(cx, text="Criar atalho na área de trabalho", variable=atalho, bg=E.CARTAO, fg=E.TEXTO,
                       selectcolor=E.CAMPO, activebackground=E.CARTAO, activeforeground=E.TEXTO, font=E.fonte(10),
                       bd=0, highlightthickness=0).pack(anchor="w")
        bt = tk.Frame(cx, bg=E.CARTAO)
        bt.pack(fill="x", pady=(E.px(18), 0))
        ocupado, resultado = [False], queue.Queue()
        todos = [True]

        def nao():
            if not ocupado[0]:
                I.decidir()
                d.destroy()

        def trabalhar(area, para_todos):
            try:
                resultado.put(("ok", I.instalar(para_todos, area)))
            except PermissionError:
                resultado.put(("sem permissão", None))
            except Exception as ex:
                log.exception("instalar")
                resultado.put(("erro", ex))

        def instalar():
            if ocupado[0]:
                return
            ocupado[0] = True
            b_sim.ativar(False)
            b_nao.ativar(False)
            txt.config(text="Instalando… O Simba Remoto abre de novo sozinho quando terminar.")
            threading.Thread(target=trabalhar, args=(atalho.get(), todos[0]), daemon=True, name="instalar").start()
            acompanhar()

        def acompanhar():
            try:
                como, valor = resultado.get_nowait()
            except queue.Empty:
                self.root.after(100, acompanhar)
                return
            if como == "ok":
                try:
                    I.abrir_instalado(valor)
                except OSError:
                    log.exception("abrir o instalado")
                    txt.config(text="Instalado. Abra o Simba Remoto pelo menu Iniciar.")
                    ocupado[0] = False
                    b_nao.config(text="Fechar")
                    b_nao.ativar(True)
                    return
                self._sair()
                return
            ocupado[0] = False
            b_sim.ativar(True)
            b_nao.ativar(True)
            if como == "sem permissão" and todos[0]:
                todos[0] = False
                txt.config(text="Sem a permissão de administrador, dá para instalar só para você: o programa fica na "
                                "sua pasta de usuário, com os mesmos atalhos.")
                b_sim.config(text="Instalar só para mim")
            else:
                txt.config(text=f"Não foi possível instalar: {valor or 'permissão recusada'}")
                b_sim.config(text="Tentar de novo")

        b_sim = E.Botao(bt, "Instalar", instalar, estilo="principal", peso="bold")
        b_sim.pack(side="right")
        b_nao = E.Botao(bt, "Usar sem instalar", nao)
        b_nao.pack(side="right", padx=E.px(8))
        d.protocol("WM_DELETE_WINDOW", nao)
        _centralizar(d, self.root)
        d.grab_set()
        self._instalar_agora = instalar

    def _dialogo_senha(self):
        d = self._dialogo_base("Senha de acesso")
        cx = d.caixa
        tk.Label(cx, text="Senha de acesso", bg=E.CARTAO, fg=E.TEXTO,
                 font=E.fonte(12, "bold")).pack(anchor="w")
        tk.Label(cx, text="Com ela, você entra neste computador de qualquer lugar\n"
                          "sem precisar que alguém aceite. Use pelo menos 8 caracteres.",
                 bg=E.CARTAO, fg=E.APAGADO, font=E.fonte(9), justify="left").pack(anchor="w", pady=(E.px(4), E.px(12)))
        e1 = E.Campo(cx, dica="Senha", senha=True, width=32)
        e1.pack(fill="x", pady=(0, E.px(8)))
        e2 = E.Campo(cx, dica="Repita a senha", senha=True, width=32)
        e2.pack(fill="x")
        aviso = tk.Label(cx, text="", bg=E.CARTAO, fg="#ff8a80", font=E.fonte(9))
        aviso.pack(anchor="w", pady=(E.px(6), 0))

        def salvar(*_):
            a, b = e1.get(), e2.get()
            if len(a) < 8:
                aviso.config(text="Use pelo menos 8 caracteres.")
                return
            if a != b:
                aviso.config(text="As senhas não são iguais.")
                return
            self.cfg = definir_senha(a)
            if self.servidor:
                self.servidor.cfg = self.cfg
            self._atualizar_senha()
            d.destroy()
        bt = tk.Frame(cx, bg=E.CARTAO)
        bt.pack(fill="x", pady=(E.px(12), 0))
        E.Botao(bt, "Salvar", salvar, estilo="principal", peso="bold").pack(side="right")
        E.Botao(bt, "Cancelar", d.destroy).pack(side="right", padx=E.px(8))
        if self.cfg.get("senha_chave"):
            def desligar():
                self.cfg = definir_senha(None)
                if self.servidor:
                    self.servidor.cfg = self.cfg
                self._atualizar_senha()
                d.destroy()
            E.Botao(bt, "Remover senha", desligar, estilo="fantasma").pack(side="left")
        e1.entrada.bind("<Return>", lambda e: e2.entrada.focus_set())
        e2.entrada.bind("<Return>", salvar)
        _centralizar(d, self.root)
        e1.entrada.focus_set()
        d.grab_set()

    # ------------------------------------------------------------------ servidor
    def _iniciar_servidor(self):
        def rodar():
            from .host import Servidor          # importa aiortc/av/numpy aqui, fora da interface
            self.loop = asyncio.new_event_loop()
            asyncio.set_event_loop(self.loop)
            self.servidor = Servidor(aprovar=self._aprovar,
                                     evento=lambda tipo, dados: self.eventos.put(("evento", tipo, dados)))
            try:
                self.loop.run_until_complete(self.servidor.iniciar())
            except Exception as e:
                log.exception("servidor")
                self.eventos.put(("evento", "erro", {"texto": f"Falha ao iniciar: {e}"}))
            self.loop.run_forever()
        threading.Thread(target=rodar, daemon=True, name="servidor").start()

    def _parar_servidor(self):
        self._fechar_conexoes(esperar=True)         # usam o mesmo loop
        if self.loop and self.servidor:
            try:
                asyncio.run_coroutine_threadsafe(self.servidor.parar(), self.loop).result(5)
            except Exception:
                pass
            self.loop.call_soon_threadsafe(self.loop.stop)
        self.loop = self.servidor = None

    async def _aprovar(self, info):
        fut = self.loop.create_future()
        loop = self.loop
        sid = info.get("sid")

        def responder(r):
            loop.call_soon_threadsafe(lambda: fut.done() or fut.set_result(r))
        self.eventos.put(("pedido", info, responder))
        try:
            return await asyncio.wait_for(fut, 62)
        except asyncio.TimeoutError:
            self.eventos.put(("fechar_pedido", sid))
            return False
        except asyncio.CancelledError:
            self.eventos.put(("fechar_pedido", sid))
            raise

    def _processar_eventos(self):
        try:
            while True:
                ev = self.eventos.get_nowait()
                try:
                    if ev[0] == "pedido":
                        self._dialogo_pedido(*ev[1:])
                    elif ev[0] == "bandeja":
                        self._comando_bandeja(ev[1])
                    elif ev[0] == "fazer":
                        ev[1]()
                    elif ev[0] == "versao":
                        self._versao_pronta(ev[1])
                    elif ev[0] == "fechar_pedido":
                        self._fechar_dialogo(ev[1])
                    else:
                        self._evento(ev[1], ev[2])
                except Exception:
                    log.exception("evento %s", ev[0])
        except queue.Empty:
            pass
        self.root.after(100, self._processar_eventos)

    def _dialogo_pedido(self, info, responder):
        from .telas_tk import DialogoPedido
        sid = info.get("sid")
        self._fechar_dialogo(sid)

        def r(res):
            self.dialogos.pop(sid, None)
            responder(res)
        self.dialogos[sid] = DialogoPedido(self.root, info, r)
        self.root.bell()

    def _fechar_dialogo(self, sid):
        d = self.dialogos.pop(sid, None)
        if d:
            d.cancelar()

    def _painel_sessoes(self, lista):
        if self.painel is None:
            from .telas_tk import PainelSessoes
            self.painel = PainelSessoes(self.root, self._desconectar,
                                        lambda x: self._abrir_conversa(x.get("chave"), x.get("nome"), x.get("foto")))
        self.painel.atualizar(lista)

    def _esquecer_aparelhos(self):
        if self.loop and self.servidor:
            self.loop.call_soon_threadsafe(self.servidor.esquecer_aparelhos)
        else:
            cfg = carregar_config()
            cfg["aparelhos"] = {}
            salvar_config(cfg)
        self.lbl_sub_estado.config(text="Aparelhos confiáveis esquecidos: todos vão pedir aceite de novo")

    def _evento(self, tipo, d):
        seguro = "Criptografia de ponta a ponta"
        if tipo == "vizinhos":
            self._atualizar_vizinhos(d.get("lista", []))
        elif tipo == "pronto":
            for r in obter_recentes()[:3]:          # recentes já ficam com o caminho preparado
                self._preaquecer(r.get("codigo", ""))
            self._estado("Pronto para receber conexões", "Aguardando um pedido pelo endereço acima")
        elif tipo == "pedido":
            self._estado(f"Pedido de {d.get('nome') or 'alguém'}", "Aceite ou recuse na janela do pedido", E.AVISO)
        elif tipo == "pedido_cancelado":
            self._fechar_dialogo(d.get("sid"))
        elif tipo == "sessoes":
            self._painel_sessoes(d.get("lista", []))
            ativas = {x.get("chave") for x in d.get("lista", []) if x.get("chat")}
            for chave, j in self.conversas.items():
                j.definir_conectado(chave in ativas)
        elif tipo == "conversa":
            self._conversa(d)
        elif tipo == "aparelho_confiavel":
            self.lbl_sub_estado.config(text=f"{d.get('nome') or 'Aparelho confiável'} entrou sem pedir aceite")
        elif tipo == "conectando":
            self._estado(f"Conectando com {d['nome']}…", "Iniciando transmissão segura…", E.AVISO)
        elif tipo == "conectado":
            total = d.get("total", 1)
            titulo = f"{total} conexões ativas" if total > 1 else f"{d['nome']} está conectado"
            self._estado(titulo, seguro, E.OK, True)
        elif tipo == "sessao_encerrada":
            restantes = d.get("restantes", 0)
            if restantes > 0:
                self._estado(f"{restantes} conexões ativas", ", ".join(d.get("nomes", [])), E.OK, True)
            else:
                self._estado("Pronto para receber conexões", "Conexão encerrada")
        elif tipo == "autonomo":
            self._estado(f"{d['nome']} entrou com a senha", seguro, E.OK, True)
        elif tipo == "reconectado":
            self._estado(f"{d['nome']} reconectou", seguro, E.OK, True)
        elif tipo == "senha_errada":
            self.lbl_sub_estado.config(text=f"Tentativa com senha errada: {d['nome']}")
        elif tipo in ("desconectado", "recusado"):
            self._estado("Pronto para receber conexões",
                         "Conexão encerrada" if tipo == "desconectado" else "Pedido recusado")
        elif tipo == "erro":
            self.lbl_sub_estado.config(text=d.get("texto", "Algo deu errado"))

    # ---- conversa (mensagens e arquivos com quem está conectado)
    def _abrir_conversa(self, chave, nome, foto, mostrar=True):
        if not chave or not self.servidor:
            return None
        j = self.conversas.get(chave)
        if j is None:
            from .telas_tk import ConversaJanela
            s = lambda f: (lambda *a: self.loop and self.loop.call_soon_threadsafe(f, *a))  # noqa: E731
            j = ConversaJanela(self.root, chave, nome or "?", foto, {
                "texto": s(self.servidor.enviar_texto), "arquivo": s(self.servidor.oferecer_arquivo),
                "responder": s(self.servidor.responder_arquivo), "cancelar": s(self.servidor.cancelar_arquivo)})
            self.conversas[chave] = j
        if mostrar:
            j.mostrar()
        return j

    def _conversa(self, d):
        msg = d.get("msg") or {}
        j = self.conversas.get(d.get("chave"))
        de_fora = msg.get("de") == "outro" and (j is None or msg.get("id") not in j.bolhas)
        j = self._abrir_conversa(d.get("chave"), d.get("nome"), d.get("foto"), mostrar=de_fora)
        if j is None:
            return
        j.mensagem(msg)
        if de_fora and self.bandeja:
            nome = d.get("nome") or "Alguém"
            if msg.get("tipo") == "arquivo":
                self.bandeja.avisar(f"{nome} quer enviar um arquivo", f"{msg.get('nome')} — escolha onde salvar.")
            else:
                self.bandeja.avisar(nome, msg.get("texto", "")[:200])

    def _avisar(self, titulo, texto):
        if self.bandeja:
            self.bandeja.avisar(titulo, texto)
        self.lbl_sub_estado.config(text=f"{titulo}: {texto}")

    def _desconectar(self, sid=None):
        if self.loop and self.servidor:
            self.loop.call_soon_threadsafe(self.servidor.desconectar, sid)

    def _dialogo_nome(self):
        d = self._dialogo_base("Nome deste computador")
        tk.Label(d.caixa, text="Nome deste computador", bg=E.CARTAO, fg=E.TEXTO,
                 font=E.fonte(12, "bold")).pack(anchor="w")
        tk.Label(d.caixa, text="É o nome que aparece para quem se conecta a você.", bg=E.CARTAO, fg=E.APAGADO,
                 font=E.fonte(9)).pack(anchor="w", pady=(E.px(4), E.px(12)))
        e = E.Campo(d.caixa, width=32)
        e.pack(fill="x")
        e.set(self.cfg.get("nome", ""))
        self._escolha_foto(d)

        def salvar(*_):
            nome = e.get().strip()
            if nome:
                self.cfg["nome"] = nome
                salvar_config(self.cfg)
                if self.servidor:
                    self.servidor.cfg = self.cfg
            d.destroy()
        bt = tk.Frame(d.caixa, bg=E.CARTAO)
        bt.pack(fill="x", pady=(E.px(14), 0))
        E.Botao(bt, "Salvar", salvar, estilo="principal", peso="bold").pack(side="right")
        E.Botao(bt, "Cancelar", d.destroy).pack(side="right", padx=E.px(8))
        e.entrada.bind("<Return>", salvar)
        _centralizar(d, self.root)
        e.entrada.focus_set()
        d.grab_set()

    def _escolha_foto(self, d):
        """Sua foto: a da conta do Windows, ou outra escolhida aqui."""
        from tkinter import filedialog, messagebox
        from . import perfil as P
        from .telas_tk import foto_redonda
        tk.Label(d.caixa, text="Sua foto aparece para quem está no outro computador.", bg=E.CARTAO, fg=E.APAGADO,
                 font=E.fonte(9)).pack(anchor="w", pady=(E.px(14), E.px(8)))
        linha = tk.Frame(d.caixa, bg=E.CARTAO)
        linha.pack(fill="x")
        aviso = tk.Label(d.caixa, text="", bg=E.CARTAO, fg=E.APAGADO, font=E.fonte(8), justify="left",
                         wraplength=E.px(360))
        aviso.pack(anchor="w", pady=(E.px(8), 0))

        def desenhar():
            for w in linha.winfo_children():
                w.destroy()
            foto_redonda(linha, P.nome_pessoa() or self.cfg.get("nome"), P.foto_conta(), 56, E.CARTAO).pack(side="left")
            E.Botao(linha, "Escolher foto…", escolher).pack(side="left", padx=(E.px(12), E.px(6)))
            if P.motivo:
                aviso.config(text=P.motivo)
            if P.arquivo_foto().is_file():
                E.Botao(linha, "Usar a da conta", lambda: (P.definir_foto(None), desenhar())).pack(side="left")

        def escolher():
            c = filedialog.askopenfilename(parent=d, title="Escolher foto",
                                           filetypes=[("Imagens", "*.jpg *.jpeg *.png *.webp *.bmp")])
            if c and not P.definir_foto(c):
                messagebox.showerror("Foto", "Não foi possível abrir essa imagem.", parent=d)
            desenhar()
        desenhar()

    def _novo_codigo(self):
        d = self._dialogo_base("Novo endereço")
        tk.Label(d.caixa, text="Gerar um novo endereço?", bg=E.CARTAO, fg=E.TEXTO,
                 font=E.fonte(12, "bold")).pack(anchor="w")
        tk.Label(d.caixa, text="Quem usa o endereço atual não vai mais conseguir conectar,\n"
                               "e a senha de acesso precisa ser definida de novo.",
                 bg=E.CARTAO, fg=E.APAGADO, font=E.fonte(9), justify="left").pack(anchor="w", pady=(E.px(4), E.px(14)))
        bt = tk.Frame(d.caixa, bg=E.CARTAO)
        bt.pack(fill="x")

        def gerar():
            d.destroy()
            self._parar_servidor()
            novo_codigo()
            self.cfg = carregar_config()
            self.lbl_codigo.config(text=formatar_codigo(self.cfg["codigo"]))
            self._atualizar_senha()
            self._estado("Preparando…", "Novo endereço", E.AVISO)
            self._iniciar_servidor()
        E.Botao(bt, "Gerar", gerar, estilo="principal", peso="bold").pack(side="right")
        E.Botao(bt, "Cancelar", d.destroy).pack(side="right", padx=E.px(8))
        _centralizar(d, self.root)
        d.grab_set()

    # ------------------------------------------------------------- bandeja
    def _iniciar_bandeja(self):
        """Ícone na área de notificação: o X só esconde e o PC segue pronto para acesso."""
        if sys.platform != "win32":
            return
        from . import inicio
        from .bandeja_windows import Bandeja
        inicio.padrao()
        b = Bandeja(_recurso("simba.ico"), lambda nome: self.eventos.put(("bandeja", nome)),
                    lambda: f"Endereço: {formatar_codigo(self.cfg['codigo'])}  (copiar)",
                    inicio.ligado)
        self.bandeja = b if b.hwnd else None

    def _comando_bandeja(self, nome):
        if nome == "abrir":
            self._mostrar()
        elif nome == "copiar":
            self.root.clipboard_clear()
            self.root.clipboard_append(self.cfg["codigo"])
            if self.bandeja:
                self.bandeja.avisar("Endereço copiado", formatar_codigo(self.cfg["codigo"]))
        elif nome == "auto":
            from . import inicio
            try:
                inicio.definir(not inicio.ligado())
            except OSError:
                log.exception("iniciar com o Windows")
        elif nome == "sair":
            self._sair()

    def _aparecer(self):
        """Mostra a janela como estava (maximizada na primeira vez)."""
        escondida = self.root.state() == "withdrawn"
        if sys.platform == "win32" and self.root.state() == "iconic":
            E.desminimizar(self.root)               # volta como estava, maximizada ou não
        else:
            self.root.deiconify()
        if sys.platform == "win32":
            E.icone_janela(self.root, _recurso("simba.ico"))
            if escondida and self.maximizada:
                # o "zoomed" do Tk não pegou no Windows de verdade: mostra a janela e pede ao próprio Windows,
                # como o botão de maximizar; confere algumas vezes enquanto ela termina de aparecer
                self.root.update_idletasks()
                E.maximizar(self.root)
                for ms in (150, 500, 1200):
                    self.root.after(ms, self._conferir_maximizada)

    def _conferir_maximizada(self):
        if self.maximizada and not self.em_tela_cheia and self.root.state() != "withdrawn":
            E.maximizar(self.root)

    def _mostrar(self):
        self._aparecer()
        self.root.lift()
        self.root.focus_force()
        self.root.attributes("-topmost", True)
        self.root.after(200, lambda: self.root.attributes("-topmost", False))

    def _fechar(self):
        if not self.bandeja:
            self._sair()
            return
        self._fechar_conexoes()
        self.maximizada = E.maximizada(self.root)
        self.root.withdraw()
        if not self.avisou_bandeja:
            self.avisou_bandeja = True
            self.bandeja.avisar("O Simba Remoto continua ligado",
                                "Este PC segue pronto para acesso. Abra ou saia pelo ícone perto do relógio.")

    # ------------------------------------------------------------------ atualização
    def _versao_pronta(self, versao):
        from . import instalar_windows as I
        self.versao_nova = versao
        self.lbl_versao.config(text=f"A versão {versao} do Simba Remoto está pronta.")
        self.aviso_versao.pack(fill="x", side="top", after=self.faixa)
        if I.precisa_permissao() and self.bandeja and self.root.state() == "withdrawn":
            self.bandeja.avisar(f"Simba Remoto {versao}", "Abra o Simba Remoto e clique em Atualizar agora.")
        self.root.after(1000, self._atualizar_se_ocioso)

    def _em_uso(self):
        return bool(self.conexoes or self.dialogos or (self.servidor and self.servidor.sessoes)
                    or self.arquivos.ocupado())

    def _atualizar_se_ocioso(self):
        """Só com a janela escondida e ninguém conectado; em Arquivos de Programas o Windows exige um clique."""
        from . import atualizar, instalar_windows as I
        if self.root.state() == "withdrawn" and not self._em_uso() and not I.precisa_permissao() \
                and not atualizar.ja_tentou(self.versao_nova):
            self._aplicar_versao("--segundo-plano")
            return
        self.root.after(30_000, self._atualizar_se_ocioso)

    def _atualizar_agora(self):
        if self._em_uso():
            self.lbl_versao.config(text="Encerre a conexão atual e clique em Atualizar agora.")
            return
        self._aplicar_versao()

    def _aplicar_versao(self, *como):
        from . import atualizar, instalar_windows as I
        versao, self.versao_nova = self.versao_nova, None
        try:
            atualizar.anotar_tentativa(versao)
            I.aplicar_atualizacao(atualizar.baixado(versao), *como)
        except OSError:
            log.exception("atualizar")
            self.lbl_versao.config(text="Não foi possível atualizar agora. O Simba Remoto tenta de novo mais tarde.")
            if "--nao-abrir" in como:
                self._sair()
            return
        self._sair()

    def _sair(self):
        if self.saindo:                         # o pedido de sair pode chegar mais de uma vez
            return
        if self.versao_nova:                    # sai e já deixa a versão nova no lugar
            from . import instalar_windows as I
            if not I.precisa_permissao():
                self._aplicar_versao("--nao-abrir")
                return
        self.saindo = True
        self.arquivos.parar()
        self._parar_servidor()
        if self.bandeja:
            self.bandeja.fechar()
        self.root.destroy()

    def rodar(self):
        self.root.mainloop()


def main(codigo_alvo=None, segundo_plano=False):
    fmt = "%(asctime)s %(name)s %(message)s"
    if sys.stderr is None:           # .exe sem console: registro em %APPDATA%\Simba Remoto\simba-remoto.log
        from .config import CONFIG
        try:
            CONFIG.mkdir(parents=True, exist_ok=True)
            arq = CONFIG / "simba-remoto.log"
            if arq.exists() and arq.stat().st_size > 2_000_000:
                arq.unlink()
            logging.basicConfig(level=logging.INFO, format=fmt, filename=str(arq), encoding="utf-8")
        except OSError:
            pass
    else:
        logging.basicConfig(level=logging.INFO, format=fmt)
    for n in ("aioice", "aiortc"):
        logging.getLogger(n).setLevel(logging.WARNING)
    if sys.platform == "win32":
        from .instalar_windows import ao_iniciar
        if ao_iniciar(sys.argv[1:], segundo_plano):
            return
        from .bandeja_windows import ja_aberto
        if ja_aberto():          # já roda (talvez só na bandeja): ele aparece e esta cópia sai
            return
    App(codigo_inicial=codigo_alvo, segundo_plano=segundo_plano).rodar()
