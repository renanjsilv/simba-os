"""Pedido de acesso, painel de conexões ativas e foto redonda em Tk (Windows).

Mesmo desenho das telas GTK (telas_gtk.py). A foto usa o Pillow quando existe (recorte redondo);
sem ele, PNG direto pelo Tk e, sem foto, um círculo com as iniciais.
"""
import io
import time
import tkinter as tk

from . import tk_estilo as E
from .perfil import descricao_aparelho, iniciais

VERDE, VERDE_HOVER = "#2F9E57", "#36B064"
VERMELHO, VERMELHO_HOVER = "#D9443F", "#E5524D"
CORES_INICIAIS = ["#E2574C", "#3D7BD9", "#2F9E57", "#A45CD6", "#D98A2B", "#2B9CA8"]
PRAZO = 60
RECOLHER_EM = 8000       # ms até o painel virar a pílula do canto (se o mouse não estiver nele)


def _botao(pai, texto, cmd, fundo, hover, tam=11, padx=18, pady=10):
    b = E.Botao(pai, texto, cmd, tam=tam, peso="bold", padx=padx, pady=pady)
    b._fundo, b._hover, b._cor = fundo, hover, "#ffffff"
    b.config(bg=fundo, fg="#ffffff")
    return b


def foto_redonda(pai, nome, foto, lado, fundo):
    """Canvas com a foto redonda (ou as iniciais num círculo colorido)."""
    lado = E.px(lado)
    c = tk.Canvas(pai, width=lado, height=lado, bg=fundo, highlightthickness=0)
    img = None
    if foto:
        try:
            from PIL import Image, ImageDraw, ImageTk
            im = Image.open(io.BytesIO(foto)).convert("RGBA").resize((lado * 2, lado * 2), Image.LANCZOS)
            mascara = Image.new("L", im.size, 0)
            ImageDraw.Draw(mascara).ellipse((0, 0, im.size[0] - 1, im.size[1] - 1), fill=255)
            im.putalpha(mascara)
            im = im.resize((lado, lado), Image.LANCZOS)
            img = ImageTk.PhotoImage(im)
        except Exception:
            try:
                if foto[:8] == b"\x89PNG\r\n\x1a\n":
                    import base64
                    img = tk.PhotoImage(data=base64.b64encode(foto).decode())
                    f = max(1, img.width() // lado)
                    img = img.subsample(f, f) if f > 1 else img
            except tk.TclError:
                img = None
    if img is not None:
        c.create_image(lado // 2, lado // 2, image=img)
        c.imagem = img                              # sem referência o Tk apaga a imagem
    else:
        cor = CORES_INICIAIS[sum(map(ord, str(nome or "?"))) % len(CORES_INICIAIS)]
        c.create_oval(1, 1, lado - 1, lado - 1, fill=cor, outline=cor)
        c.create_text(lado // 2, lado // 2, text=iniciais(nome), fill="#ffffff",
                      font=E.fonte(max(9, int(lado / E.px(1) * 0.3)), "bold"))
    return c


def _chip(pai, texto):
    return tk.Label(pai, text=texto, bg=E.HOVER, fg="#CFCFCB", font=E.fonte(9), padx=E.px(10), pady=E.px(3))


class DialogoPedido:
    """responder(dict) uma vez: {aceito, controle, sempre}."""
    TITULO = "Simba Remoto - pedido de acesso"
    FRASE = "quer acessar este computador"
    ACEITAR = "Aceitar"

    def __init__(self, root, info, responder):
        self._responder = responder
        self._respondido = False
        self.restante = PRAZO
        self.sid = info.get("sid")
        d = self.janela = tk.Toplevel(root, bg=E.FUNDO)
        d.title(self.TITULO)
        d.resizable(False, False)
        d.attributes("-topmost", True)
        E.janela_escura(d)
        cx = tk.Frame(d, bg=E.FUNDO, padx=E.px(24), pady=E.px(22))
        cx.pack(fill="both", expand=True)

        topo = tk.Frame(cx, bg=E.FUNDO)
        topo.pack(fill="x")
        foto_redonda(topo, info.get("nome"), info.get("foto"), 100, E.FUNDO).pack(side="left")
        tx = tk.Frame(topo, bg=E.FUNDO)
        tx.pack(side="left", padx=(E.px(18), 0), fill="x", expand=True)
        tk.Label(tx, text=info.get("nome") or "Alguém", bg=E.FUNDO, fg=E.TEXTO, font=E.fonte(17, "bold"),
                 anchor="w", wraplength=E.px(330), justify="left").pack(fill="x")
        tk.Label(tx, text=self.FRASE, bg=E.FUNDO, fg=E.APAGADO, font=E.fonte(11),
                 anchor="w").pack(fill="x", pady=(E.px(2), E.px(10)))
        chips = tk.Frame(tx, bg=E.FUNDO)
        chips.pack(anchor="w")
        desc = descricao_aparelho(info)
        if desc:
            _chip(chips, desc).pack(side="left", padx=(0, E.px(8)))
        _chip(chips, "Criptografado").pack(side="left")

        op = tk.Frame(cx, bg=E.FUNDO)
        op.pack(fill="x", pady=(E.px(20), 0))
        self._opcoes(op, info)

        bt = tk.Frame(cx, bg=E.FUNDO)
        bt.pack(fill="x", pady=(E.px(18), 0))
        _botao(bt, self.ACEITAR, lambda: self.responder(True), VERDE, VERDE_HOVER).pack(
            side="left", fill="x", expand=True)
        _botao(bt, "Recusar", lambda: self.responder(False), VERMELHO, VERMELHO_HOVER, padx=34).pack(
            side="left", padx=(E.px(10), 0))
        self.nota = tk.Label(cx, text="", bg=E.FUNDO, fg="#77787C", font=E.fonte(9))
        self.nota.pack(pady=(E.px(12), 0))
        self._atualizar_nota()
        d.protocol("WM_DELETE_WINDOW", lambda: self.responder(False))
        self._timer = d.after(1000, self._tique)
        d.update_idletasks()
        x = (d.winfo_screenwidth() - d.winfo_reqwidth()) // 2
        y = (d.winfo_screenheight() - d.winfo_reqheight()) // 3
        d.geometry(f"+{x}+{y}")
        d.lift()
        d.focus_force()
        try:
            import ctypes
            ctypes.windll.user32.FlashWindow(ctypes.windll.user32.GetParent(d.winfo_id()), True)
        except Exception:
            pass

    def _opcoes(self, op, info):
        self.controle = self._opcao(op, "Controlar mouse e teclado", "Desligado: a pessoa só vê a tela", True)
        self.sempre = self._opcao(op, "Sempre aceitar deste aparelho", "Entra direto nas próximas vezes", False)

    def _resposta(self, aceito):
        return {"aceito": aceito, "controle": self.controle.valor, "sempre": aceito and self.sempre.valor}

    def _opcao(self, pai, titulo, sub, valor):
        linha = tk.Frame(pai, bg=E.CARTAO, padx=E.px(14), pady=E.px(10))
        linha.pack(fill="x", pady=(0, E.px(8)))
        t = tk.Frame(linha, bg=E.CARTAO)
        t.pack(side="left", fill="x", expand=True)
        tk.Label(t, text=titulo, bg=E.CARTAO, fg=E.TEXTO, font=E.fonte(10), anchor="w").pack(fill="x")
        tk.Label(t, text=sub, bg=E.CARTAO, fg="#77787C", font=E.fonte(8), anchor="w").pack(fill="x")
        if valor is None:
            return None
        sw = E.Interruptor(linha, valor)
        sw.pack(side="right")
        return sw

    def _atualizar_nota(self):
        m, s = divmod(max(self.restante, 0), 60)
        self.nota.config(text=f"Só aceite se você conhece esta pessoa. O pedido é recusado sozinho em {m}:{s:02d}.")

    def _tique(self):
        self.restante -= 1
        if self.restante <= 0:
            self.responder(False)
            return
        self._atualizar_nota()
        self._timer = self.janela.after(1000, self._tique)

    def responder(self, aceito):
        if self._respondido:
            return
        self._respondido = True
        self._responder(self._resposta(aceito))
        self.janela.destroy()

    def cancelar(self):
        self._respondido = True
        try:
            self.janela.destroy()
        except tk.TclError:
            pass


class DialogoArquivos(DialogoPedido):
    """Pedido para ver os arquivos deste computador. responder(dict): {aceito, gravar, sempre, respondeu}."""
    TITULO = "Simba Remoto - pedido de arquivos"
    FRASE = "quer acessar os arquivos deste computador"
    ACEITAR = "Permitir"

    def _opcoes(self, op, info):
        self._opcao(op, "Ver e copiar arquivos", ", ".join(info.get("pastas") or []) or "Nenhuma pasta escolhida", None)
        self.gravar = self._opcao(op, "Enviar arquivos para cá", "Desligado: a pessoa só vê e copia", True)
        self.sempre = self._opcao(op, "Nunca mais perguntar para este aparelho", "Entra direto nas próximas vezes", False)

    def _resposta(self, aceito):
        return {"aceito": aceito, "gravar": self.gravar.valor, "respondeu": self.restante > 0,
                "sempre": aceito and self.sempre.valor}


def _area_util(janela):
    """Canto inferior direito da área livre da tela (fora da barra de tarefas)."""
    try:
        import ctypes
        from ctypes import wintypes
        r = wintypes.RECT()
        if ctypes.windll.user32.SystemParametersInfoW(0x30, 0, ctypes.byref(r), 0):    # SPI_GETWORKAREA
            return r.right, r.bottom
    except Exception:
        pass
    return janela.winfo_screenwidth(), janela.winfo_screenheight() - E.px(56)


class PainelSessoes:
    """Janela fixa no canto com quem está conectado e Desconectar para cada um."""

    def __init__(self, root, desconectar, conversa=None):
        self.root = root
        self._desconectar = desconectar
        self._conversa = conversa                 # fn(info da sessão): abre a conversa
        d = self.janela = tk.Toplevel(root, bg=E.FUNDO)
        d.title("Simba Remoto - acesso ativo")
        d.resizable(False, False)
        d.attributes("-topmost", True)
        E.janela_escura(d)
        # fechar/minimizar não some com o painel: vira a barrinha do canto (igual ao automático)
        d.protocol("WM_DELETE_WINDOW", lambda: self.recolher() if self.lista_atual else d.withdraw())
        d.bind("<Unmap>", self._minimizou)
        self.caixa = tk.Frame(d, bg=E.FUNDO, padx=E.px(12), pady=E.px(12))
        self.caixa.pack(fill="both", expand=True)
        self.lista = tk.Frame(self.caixa, bg=E.FUNDO)
        self.lista.pack(fill="x")
        self.todos = E.Botao(self.caixa, "Desconectar todos", lambda: self._desconectar(None), tam=10,
                             peso="bold", pady=8)
        self.tempos = []
        # recolhido: só as fotos e um resumo; clique abre de novo
        self.pilula = tk.Frame(d, bg=E.CARTAO, padx=E.px(8), pady=E.px(6), cursor="hand2")
        self.sids = set()
        self.lista_atual = []
        self._timer = None
        self.recolhido = False
        d.withdraw()
        self._tique()

    def atualizar(self, lista):
        for w in self.lista.winfo_children():
            w.destroy()
        self.tempos = []
        for s in lista:
            self._cartao(s)
        if len(lista) > 1:
            self.todos.pack(fill="x", pady=(E.px(2), 0))
        else:
            self.todos.pack_forget()
        d = self.janela
        self.lista_atual = list(lista)
        sids = {x.get("sid") for x in lista}
        novos = sids - self.sids
        self.sids = sids
        if not lista:
            self._parar_timer()
            d.withdraw()
            return
        if novos or not self.recolhido:
            self.expandir()                 # alguém entrou: mostra completo e recolhe depois
        else:
            self._montar_pilula()
            self._mostrar()

    def _mostrar(self):
        d = self.janela
        d.deiconify()
        self._posicionar()
        d.after(80, self._posicionar)                # o tamanho real só fica certo depois de mostrar

    def expandir(self):
        self.recolhido = False
        self.pilula.pack_forget()
        self.caixa.pack(fill="both", expand=True)
        self._mostrar()
        self._agendar()

    def recolher(self):
        self._parar_timer()
        if not self.lista_atual:
            return
        self.recolhido = True
        self.caixa.pack_forget()
        self._montar_pilula()
        self.pilula.pack(fill="both", expand=True)
        self._mostrar()

    def _montar_pilula(self):
        for w in self.pilula.winfo_children():
            w.destroy()
        ls = self.lista_atual
        for x in ls[:3]:
            foto_redonda(self.pilula, x.get("nome"), x.get("foto"), 28, E.CARTAO).pack(side="left", padx=(0, E.px(2)))
        texto = (ls[0].get('nome') or 'Alguém') if len(ls) == 1 else f"{len(ls)} pessoas"
        tk.Label(self.pilula, text=texto, bg=E.CARTAO, fg=E.TEXTO, font=E.fonte(10, "bold")).pack(
            side="left", padx=(E.px(6), E.px(8)))
        if any(x.get("pausado") for x in ls):
            estado, cor = "pausado", "#E0A84F"
        elif all(not x.get("controle", True) for x in ls):
            estado, cor = "vendo", "#9FB8E8"
        else:
            estado, cor = "controlando", "#6FCF8F"
        tk.Label(self.pilula, text=f"● {estado}", bg=E.CARTAO, fg=cor, font=E.fonte(9)).pack(side="left")
        tk.Label(self.pilula, text="  ⌃", bg=E.CARTAO, fg=E.APAGADO, font=E.fonte(10)).pack(side="left")
        for w in [self.pilula] + self.pilula.winfo_children():
            w.bind("<Button-1>", lambda e: self.expandir())
            w.configure(cursor="hand2")

    def _minimizou(self, e):
        if e.widget is self.janela and self.janela.state() == "iconic" and self.lista_atual:
            self.janela.after(50, lambda: (self.janela.deiconify(), self.recolher()))

    def _agendar(self):
        self._parar_timer()
        self._timer = self.janela.after(RECOLHER_EM, self._tempo_acabou)

    def _parar_timer(self):
        if self._timer:
            self.janela.after_cancel(self._timer)
            self._timer = None

    def _tempo_acabou(self):
        self._timer = None
        d = self.janela
        px_, py_ = d.winfo_pointerxy()
        dentro = (d.winfo_rootx() <= px_ < d.winfo_rootx() + d.winfo_width()
                  and d.winfo_rooty() <= py_ < d.winfo_rooty() + d.winfo_height())
        if dentro:
            self._agendar()                 # a pessoa está com o mouse no painel: espera mais
        else:
            self.recolher()

    def _posicionar(self):
        d = self.janela
        d.update_idletasks()
        dx, dy = _area_util(d)
        x = dx - d.winfo_reqwidth() - E.px(16)
        y = dy - d.winfo_reqheight() - E.px(16)
        d.geometry(f"+{x}+{y}")
        d.lift()

    def _cartao(self, s):
        c = tk.Frame(self.lista, bg=E.CARTAO, padx=E.px(10), pady=E.px(9))
        c.pack(fill="x", pady=(0, E.px(8)))
        foto_redonda(c, s.get("nome"), s.get("foto"), 44, E.CARTAO).pack(side="left")
        t = tk.Frame(c, bg=E.CARTAO)
        t.pack(side="left", fill="x", expand=True, padx=(E.px(10), E.px(10)))
        tk.Label(t, text=s.get("nome") or "?", bg=E.CARTAO, fg=E.TEXTO, font=E.fonte(10, "bold"),
                 anchor="w").pack(fill="x")
        sub = tk.Label(t, text="", bg=E.CARTAO, fg=E.APAGADO, font=E.fonte(8), anchor="w")
        sub.pack(fill="x")
        self.tempos.append((sub, s))
        if s.get("pausado"):
            estado, cor = "Pausado enquanto você usa o mouse", "#E0A84F"
        elif not s.get("controle", True):
            estado, cor = "Só vendo a tela", "#9FB8E8"
        else:
            estado, cor = "Vendo e controlando", "#6FCF8F"
        tk.Label(t, text=estado, bg=E.CARTAO, fg=cor, font=E.fonte(8), anchor="w").pack(fill="x")
        _botao(c, "Desconectar", lambda sid=s.get("sid"): self._desconectar(sid), VERMELHO, VERMELHO_HOVER,
               tam=9, padx=12, pady=6).pack(side="right")
        if s.get("chat") and self._conversa:
            E.Botao(c, "Conversa", lambda x=s: self._conversa(x),
                    tam=9, padx=10, pady=6).pack(side="right", padx=(0, E.px(6)))
        self._texto_tempo(sub, s)

    def _texto_tempo(self, lbl, s):
        desc = descricao_aparelho(s)
        ini = s.get("inicio")
        tempo = ""
        if ini:
            d = int(time.time() - ini)
            h, r = divmod(d, 3600)
            m, seg = divmod(r, 60)
            tempo = f"há {h}:{m:02d}:{seg:02d}" if h else f"há {m:02d}:{seg:02d}"
        try:
            lbl.config(text=" · ".join(x for x in (desc, tempo) if x))
        except tk.TclError:
            pass

    def _tique(self):
        for lbl, s in self.tempos:
            self._texto_tempo(lbl, s)
        self.janela.after(1000, self._tique)


# ------------------------------------------------------------------------------------- conversa
AZUL_EU = "#2E5E9E"
CINZA_OUTRO = "#2A2C31"


def _hora(t):
    return time.strftime("%H:%M", time.localtime(t or time.time()))


def _tam(n):
    from .arquivos import tamanho_legivel
    return tamanho_legivel(n)


class ConversaJanela:
    """Conversa com quem está conectado (mesmo desenho da versão GTK). `acoes`: texto, arquivo,
    responder, cancelar — todas recebem a chave da conversa."""

    def __init__(self, root, chave, nome, foto, acoes):
        self.root, self.chave, self.nome, self.acoes = root, chave, nome, acoes
        self.bolhas = {}                 # id -> (frame da linha, msg)
        self.conectado = True
        d = self.janela = tk.Toplevel(root, bg=E.FUNDO)
        d.title(f"Conversa com {nome}")
        d.geometry(f"{E.px(420)}x{E.px(580)}")
        d.minsize(E.px(340), E.px(360))
        E.janela_escura(d)
        d.protocol("WM_DELETE_WINDOW", d.withdraw)
        topo = tk.Frame(d, bg=E.CARTAO, padx=E.px(12), pady=E.px(8))
        topo.pack(fill="x")
        foto_redonda(topo, nome, foto, 34, E.CARTAO).pack(side="left")
        tt = tk.Frame(topo, bg=E.CARTAO)
        tt.pack(side="left", padx=E.px(10))
        tk.Label(tt, text=nome, bg=E.CARTAO, fg=E.TEXTO, font=E.fonte(11, "bold"), anchor="w").pack(fill="x")
        self.lbl_estado = tk.Label(tt, text="conectado", bg=E.CARTAO, fg="#6FCF8F", font=E.fonte(8), anchor="w")
        self.lbl_estado.pack(fill="x")
        # lista rolável
        meio = tk.Frame(d, bg=E.FUNDO)
        meio.pack(fill="both", expand=True)
        self.canvas = tk.Canvas(meio, bg=E.FUNDO, highlightthickness=0)
        barra = tk.Scrollbar(meio, orient="vertical", command=self.canvas.yview)
        self.canvas.configure(yscrollcommand=barra.set)
        barra.pack(side="right", fill="y")
        self.canvas.pack(side="left", fill="both", expand=True)
        self.lista = tk.Frame(self.canvas, bg=E.FUNDO, padx=E.px(10), pady=E.px(10))
        self._janela_lista = self.canvas.create_window(0, 0, window=self.lista, anchor="nw")
        self.lista.bind("<Configure>", lambda e: self.canvas.configure(scrollregion=self.canvas.bbox("all")))
        self.canvas.bind("<Configure>", lambda e: self.canvas.itemconfigure(self._janela_lista, width=e.width))
        for w in (self.canvas, self.lista):
            w.bind("<MouseWheel>", lambda e: self.canvas.yview_scroll(int(-e.delta / 120), "units"))
        self.vazio = tk.Label(self.lista, text="Mande mensagens e arquivos para quem está conectado.\n"
                                               "Cada arquivo só é salvo depois que a pessoa aceitar.",
                              bg=E.FUNDO, fg=E.APAGADO, font=E.fonte(9), justify="center")
        self.vazio.pack(pady=E.px(120))
        # campo de mensagem
        baixo = tk.Frame(d, bg="#1E1F23", padx=E.px(8), pady=E.px(8))
        baixo.pack(fill="x", side="bottom")
        self.bt_anexo = E.Botao(baixo, "Arquivo…", self._escolher, tam=9, padx=10, pady=6)
        self.bt_anexo.pack(side="left")
        self.entrada = tk.Entry(baixo, bg=CINZA_OUTRO, fg=E.TEXTO, insertbackground=E.TEXTO, relief="flat",
                                font=E.fonte(10))
        self.entrada.pack(side="left", fill="x", expand=True, padx=E.px(8), ipady=E.px(6))
        self.entrada.bind("<Return>", lambda e: self._enviar())
        self.bt_enviar = E.Botao(baixo, "Enviar", self._enviar, estilo="principal", tam=9, peso="bold",
                                 padx=12, pady=6)
        self.bt_enviar.pack(side="right")

    def mostrar(self):
        self.janela.deiconify()
        self.janela.lift()

    def ativa(self):
        try:
            return self.janela.focus_displayof() is not None and self.janela.state() == "normal"
        except tk.TclError:
            return False

    def definir_conectado(self, sim):
        self.conectado = sim
        self.lbl_estado.config(text="conectado" if sim else "desconectado", fg="#6FCF8F" if sim else "#E0A84F")
        estado = "normal" if sim else "disabled"
        self.entrada.config(state=estado)
        for b in (self.bt_anexo, self.bt_enviar):
            b._ativo = sim
            b.config(fg=b._cor if sim else E.APAGADO)
        for id in list(self.bolhas):
            self._redesenhar(id)

    def mensagem(self, msg):
        if self.vazio.winfo_ismapped():
            self.vazio.pack_forget()
        id = msg["id"]
        if id in self.bolhas:
            self.bolhas[id] = (self.bolhas[id][0], msg)
        else:
            linha = tk.Frame(self.lista, bg=E.FUNDO)
            linha.pack(fill="x", pady=E.px(4))
            self.bolhas[id] = (linha, msg)
        self._redesenhar(id)
        self.janela.after(50, lambda: self.canvas.yview_moveto(1.0))

    def _redesenhar(self, id):
        linha, msg = self.bolhas[id]
        for w in linha.winfo_children():
            w.destroy()
        eu = msg.get("de") == "eu"
        cor = AZUL_EU if eu else CINZA_OUTRO
        b = tk.Frame(linha, bg=cor, padx=E.px(12), pady=E.px(8))
        b.pack(side="right" if eu else "left")
        if msg.get("tipo") == "texto":
            tk.Label(b, text=msg.get("texto", ""), bg=cor, fg="#FFFFFF", font=E.fonte(10), justify="left",
                     wraplength=E.px(270), anchor="w").pack(fill="x")
        else:
            self._arquivo(b, msg, eu, cor)
        tk.Label(b, text=_hora(msg.get("hora")), bg=cor, fg="#B9BCC4", font=E.fonte(7), anchor="e").pack(fill="x")

    def _arquivo(self, b, msg, eu, cor):
        tk.Label(b, text=msg.get("nome", "arquivo"), bg=cor, fg="#FFFFFF", font=E.fonte(10, "bold"), anchor="w",
                 wraplength=E.px(260), justify="left").pack(fill="x")
        tk.Label(b, text=_tam(msg.get("tam")), bg=cor, fg="#C9CCD2", font=E.fonte(8), anchor="w").pack(fill="x")
        est, tam = msg.get("estado"), msg.get("tam") or 0
        textos = {"oferta": "" if eu else "Quer enviar este arquivo. Aceita?",
                  "aguardando": f"Aguardando {self.nome} aceitar…", "aceito": "Aceito, começando…",
                  "recusado": "Recusado" if eu else "Você recusou", "cancelado": "Cancelado",
                  "entregue": f"Entregue para {self.nome}"}
        if est in ("enviando", "recebendo"):
            larg = E.px(240)
            c = tk.Canvas(b, width=larg, height=E.px(5), bg="#14151A", highlightthickness=0)
            c.pack(fill="x", pady=(E.px(6), E.px(2)))
            frac = min(1.0, (msg.get("feito") or 0) / tam) if tam else 0
            c.create_rectangle(0, 0, int(larg * frac), E.px(5), fill="#8FB8F0", width=0)
            texto = ("Enviando" if est == "enviando" else "Recebendo") + f" · {_tam(msg.get('feito'))} de {_tam(tam)}"
        elif est == "salvo":
            texto = f"Salvo em {msg.get('caminho', '')}"
        elif est == "erro":
            texto = msg.get("motivo") or "Não foi possível transferir."
        else:
            texto = textos.get(est, "")
        if texto:
            tk.Label(b, text=texto, bg=cor, fg="#FF8A80" if est == "erro" else "#C9CCD2", font=E.fonte(8),
                     anchor="w", justify="left", wraplength=E.px(260)).pack(fill="x", pady=(E.px(2), 0))
        bts = tk.Frame(b, bg=cor)
        id = msg["id"]
        if est == "oferta" and not eu and self.conectado:
            _botao(bts, "Salvar como…", lambda: self._salvar_como(msg), VERDE, VERDE_HOVER, tam=9, padx=10,
                   pady=5).pack(side="right")
            E.Botao(bts, "Recusar", lambda: self.acoes["responder"](self.chave, id, None), tam=9, padx=10,
                    pady=5).pack(side="right", padx=(0, E.px(6)))
        elif est in ("aguardando", "aceito", "enviando", "recebendo") and self.conectado:
            E.Botao(bts, "Cancelar", lambda: self.acoes["cancelar"](self.chave, id), tam=9, padx=10,
                    pady=5).pack(side="right")
        elif est == "salvo" and msg.get("caminho"):
            E.Botao(bts, "Abrir", lambda: _abrir(msg["caminho"]), estilo="principal", tam=9, padx=10,
                    pady=5).pack(side="right")
            E.Botao(bts, "Mostrar na pasta", lambda: _mostrar_na_pasta(msg["caminho"]), tam=9, padx=10,
                    pady=5).pack(side="right", padx=(0, E.px(6)))
        if bts.winfo_children():
            bts.pack(fill="x", pady=(E.px(6), 0))

    def _enviar(self):
        t = self.entrada.get().strip()
        if t and self.conectado:
            self.acoes["texto"](self.chave, t)
            self.entrada.delete(0, "end")

    def _escolher(self):
        from tkinter import filedialog
        for c in filedialog.askopenfilenames(parent=self.janela, title="Enviar arquivo") or ():
            self.acoes["arquivo"](self.chave, c)

    def _salvar_como(self, msg):
        from tkinter import filedialog
        from .arquivos import pasta_downloads
        c = filedialog.asksaveasfilename(parent=self.janela, title="Salvar arquivo",
                                         initialdir=str(pasta_downloads()), initialfile=msg.get("nome", "arquivo"))
        if c:
            self.acoes["responder"](self.chave, msg["id"], c)


def _abrir(caminho):
    import os
    import subprocess
    import sys
    try:
        if sys.platform == "win32":
            os.startfile(caminho)  # noqa: S606
        else:
            subprocess.Popen(["xdg-open", caminho])
    except OSError:
        pass


def _mostrar_na_pasta(caminho):
    import os
    import subprocess
    import sys
    try:
        if sys.platform == "win32":
            subprocess.Popen(["explorer", "/select,", os.path.normpath(caminho)])
        else:
            subprocess.Popen(["xdg-open", os.path.dirname(caminho)])
    except OSError:
        pass
