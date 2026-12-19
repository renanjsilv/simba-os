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

    def __init__(self, root, info, responder):
        self._responder = responder
        self._respondido = False
        self.restante = PRAZO
        self.sid = info.get("sid")
        d = self.janela = tk.Toplevel(root, bg=E.FUNDO)
        d.title("Simba Remoto - pedido de acesso")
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
        tk.Label(tx, text="quer acessar este computador", bg=E.FUNDO, fg=E.APAGADO, font=E.fonte(11),
                 anchor="w").pack(fill="x", pady=(E.px(2), E.px(10)))
        chips = tk.Frame(tx, bg=E.FUNDO)
        chips.pack(anchor="w")
        desc = descricao_aparelho(info)
        if desc:
            _chip(chips, desc).pack(side="left", padx=(0, E.px(8)))
        _chip(chips, "Criptografado").pack(side="left")

        op = tk.Frame(cx, bg=E.FUNDO)
        op.pack(fill="x", pady=(E.px(20), 0))
        self.controle = self._opcao(op, "Controlar mouse e teclado", "Desligado: a pessoa só vê a tela", True)
        self.sempre = self._opcao(op, "Sempre aceitar deste aparelho", "Entra direto nas próximas vezes", False)

        bt = tk.Frame(cx, bg=E.FUNDO)
        bt.pack(fill="x", pady=(E.px(18), 0))
        _botao(bt, "Aceitar", lambda: self.responder(True), VERDE, VERDE_HOVER).pack(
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

    def _opcao(self, pai, titulo, sub, valor):
        linha = tk.Frame(pai, bg=E.CARTAO, padx=E.px(14), pady=E.px(10))
        linha.pack(fill="x", pady=(0, E.px(8)))
        t = tk.Frame(linha, bg=E.CARTAO)
        t.pack(side="left", fill="x", expand=True)
        tk.Label(t, text=titulo, bg=E.CARTAO, fg=E.TEXTO, font=E.fonte(10), anchor="w").pack(fill="x")
        tk.Label(t, text=sub, bg=E.CARTAO, fg="#77787C", font=E.fonte(8), anchor="w").pack(fill="x")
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
        self._responder({"aceito": aceito, "controle": self.controle.valor,
                         "sempre": aceito and self.sempre.valor})
        self.janela.destroy()

    def cancelar(self):
        self._respondido = True
        try:
            self.janela.destroy()
        except tk.TclError:
            pass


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

    def __init__(self, root, desconectar):
        self.root = root
        self._desconectar = desconectar
        d = self.janela = tk.Toplevel(root, bg=E.FUNDO)
        d.title("Simba Remoto - acesso ativo")
        d.resizable(False, False)
        d.attributes("-topmost", True)
        E.janela_escura(d)
        d.protocol("WM_DELETE_WINDOW", d.withdraw)
        self.caixa = tk.Frame(d, bg=E.FUNDO, padx=E.px(12), pady=E.px(12))
        self.caixa.pack(fill="both", expand=True)
        self.lista = tk.Frame(self.caixa, bg=E.FUNDO)
        self.lista.pack(fill="x")
        self.todos = E.Botao(self.caixa, "Desconectar todos", lambda: self._desconectar(None), tam=10,
                             peso="bold", pady=8)
        self.tempos = []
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
        if not lista:
            d.withdraw()
            return
        d.deiconify()
        self._posicionar()
        d.after(80, self._posicionar)                # o tamanho real só fica certo depois de mostrar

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
