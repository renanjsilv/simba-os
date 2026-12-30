"""Cenas animadas das Boas-vindas, desenhadas na placa de vídeo pelo GTK (base: agentes/animacoes.py).

Cada cena é uma função do tempo `t`, em laço; com "reduzir animações" ligado mostra o QUADRO, parada."""
import math
import os
import sys

sys.path.append(os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "agentes"))
from animacoes import Cena, PARADO, cor, hexa, mistura, mola, suave
from simba_i18n import t as _t
from gi.repository import Adw, Gdk, GLib, Graphene, Gsk, Gtk

ARTE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "arte")
CORES = dict(fundo="#121212", texto="#ececec", realce="#ececec", sobre="#121212", escuro=True)   # app.aplicar_tema troca
_texturas = {}
R = Graphene.Rect
VERDE = hexa("#35b36b")


def ret(x, y, w, h):
    return R().init(x, y, w, h)


def ponto(x, y):
    return Graphene.Point().init(x, y)


def fase(t, ini, dur):
    return min(1.0, max(0.0, (t - ini) / dur))


def vai(t, ini, dur):
    """0→1 suave nas duas pontas (movimentos do cursor e trocas)."""
    x = fase(t, ini, dur)
    return x * x * (3 - 2 * x)


def entre(t, ini, fim, d=0.35):
    """Aparece em `ini`, some em `fim`."""
    return fase(t, ini, d) * (1 - fase(t, fim - d, d))


def textura(nome):
    if nome not in _texturas:
        _texturas[nome] = Gdk.Texture.new_from_filename(os.path.join(ARTE, nome))
    return _texturas[nome]


class C(Cena):
    LARGURA, ALTURA, CICLO, QUADRO = 460, 380, 10.0, 5.0

    def __init__(self, **k):
        super().__init__(can_target=False, **k)
        self.fixo = None               # capturas: tempo congelado
        self.ativa = False             # o carrossel deixa todas mapeadas: só a da página da vez anima
        self.set_accessible_role(Gtk.AccessibleRole.PRESENTATION)

    def recomecar(self):
        if self.ativa:
            super().recomecar()

    def ligar(self, sim):
        if sim and not self.ativa:
            self.ativa = True
            self.recomecar()
        elif not sim and self.ativa:
            self.ativa = False
            self._parar()

    def desenhar(self, s, t):
        t = self.QUADRO if t == PARADO else t
        t = t if self.fixo is None else self.fixo
        self.fundo, self.tinta = hexa(CORES["fundo"]), hexa(CORES["texto"])
        self.realce, self.sobre = hexa(CORES["realce"]), hexa(CORES["sobre"])
        self.placa = mistura(self.fundo, self.tinta, 0.07) if CORES["escuro"] else hexa("#ffffff")
        self.placa2 = mistura(self.fundo, self.tinta, 0.14 if CORES["escuro"] else 0.08)
        self.linha = mistura(self.fundo, self.tinta, 0.20 if CORES["escuro"] else 0.16)
        self.fraca = mistura(self.tinta, self.fundo, 0.40)
        self.cena(s, t % self.CICLO if self.CICLO else t, t)

    # -- peças
    def arte(self, base):
        return textura(f"{base}-{'escuro' if CORES['escuro'] else 'claro'}.png")

    def papel(self):
        return textura("lago-pier.png" if CORES["escuro"] else "claro-mar.png")

    def imagem(self, s, tex, x, y, w, h, r=0, foco=0.5):
        """Imagem cobrindo o retângulo; `foco`: que parte sobra à vista na horizontal."""
        e = max(w / tex.get_width(), h / tex.get_height())
        tw, th = tex.get_width() * e, tex.get_height() * e
        s.push_rounded_clip(self.forma(x, y, w, h, r))
        s.append_scaled_texture(tex, Gsk.ScalingFilter.TRILINEAR if e < 1 else Gsk.ScalingFilter.NEAREST,
                                ret(x - (tw - w) * foco, y - (th - h) / 2, tw, th))
        s.pop()

    def traco(self, s, caminho, c, g=2.0):
        p = Gsk.Path.parse(caminho) if isinstance(caminho, str) else caminho
        tr = Gsk.Stroke.new(g)
        tr.set_line_cap(Gsk.LineCap.ROUND)
        tr.set_line_join(Gsk.LineJoin.ROUND)
        s.append_stroke(p, tr, c)

    def cheio(self, s, caminho, c):
        s.append_fill(Gsk.Path.parse(caminho) if isinstance(caminho, str) else caminho, Gsk.FillRule.WINDING, c)

    def surgir(self, s, x, y, f, feito, sobe=10):
        """Desenha `feito()` crescendo a partir de (x, y), com f de 0 a 1."""
        if f <= 0:
            return
        if f >= 1:
            return feito()
        e = 0.9 + 0.1 * mola(f)
        s.push_opacity(suave(f * 1.4))
        s.save()
        s.translate(ponto(x, y + sobe * (1 - suave(f))))
        s.scale(e, e)
        s.translate(ponto(-x, -y))
        feito()
        s.restore()
        s.pop()

    def cursor(self, s, x, y, aperto=0.0):
        if aperto > 0:
            self.bola(s, x, y, 5 + 13 * aperto, None, cor(self.tinta, 0.7 * (1 - aperto)), 2)
        p = f"M{x} {y}l0 17.5l4.6 -4.2l3 6.6l3 -1.4l-3 -6.4l6.2 -0.4z"
        self.cheio(s, p, hexa("#111111"))
        self.traco(s, p, hexa("#ffffff"), 1.3)

    def tecla(self, s, txt, x, y, f, larg=None):
        """Tecla com relevo; f = quanto está apertada."""
        w = larg or max(34, self.medida(txt, 13, 700) + 22)
        d = 4 * (1 - f)
        self.caixa(s, x, y, w, 34, 8, self.linha)
        self.caixa(s, x, y - d, w, 32, 8, mistura(self.placa2, self.realce, 0.85 * f), self.linha)
        self.escrita(s, txt, x + w / 2, y - d + 16, 13, 700, mistura(self.tinta, self.sobre, f), centro=True)
        return w

    def janela(self, s, x, y, w, h, r=12):
        self.sombra(s, x, y, w, h, r, 2.2)
        self.caixa(s, x, y, w, h, r, self.placa, self.linha)

    def botoes(self, s, x, y):
        for i in range(3):
            self.bola(s, x - i * 13, y, 3, cor(self.tinta, 0.28))

    def pasta(self, s, x, y, l, c=None):
        c = c or mistura(self.fundo, self.tinta, 0.62)
        h = l * 0.74
        self.caixa(s, x, y - h / 2, l * 0.46, h * 0.5, 2.5, mistura(c, self.fundo, 0.3))
        self.caixa(s, x, y - h / 2 + h * 0.16, l, h * 0.84, 3, c)


# ─────────────────────────────────────────────────────────── início e fim
class Retrato(C):
    """O retrato do Simba se montando pixel por pixel; depois ele pisca."""
    LARGURA, ALTURA, CICLO, QUADRO = 460, 270, 0, 4.0
    PX = 7
    TONS = dict(K="#0b0b0b", D="#3c3c3c", G="#8f8f8f", L="#c9c9c9", W="#ffffff")

    def __init__(self, **k):
        super().__init__(**k)
        with open(os.path.join(ARTE, "retrato.txt")) as f:
            linhas = [li.rstrip("\n") for li in f if not li.startswith("#")]
        self.px = []
        tons = {a: hexa(b) for a, b in self.TONS.items()}
        for j, li in enumerate(linhas):
            for i, ch in enumerate(li):
                if ch == ".":
                    continue
                acaso = math.sin(i * 12.9898 + j * 78.233) * 43758.5453 % 1
                ang = math.atan2(j - 17, i - 17.5) + (acaso - 0.5)
                olho = 14 <= j <= 17 and (6 <= i <= 12 or 23 <= i <= 29) and ch in "KL"
                self.px.append((i * self.PX + 104, j * self.PX + 14, tons[ch], ang, acaso,
                                math.hypot(j - 17, i - 17.5) / 24, tons["G"] if olho and j < 17 else None))
        self.no = None

    def cena(self, s, _t0, t):
        for i in range(22):     # poeira de pixels ao fundo
            a = math.sin(i * 91.7) * 1000 % 1
            b = math.sin(i * 47.3) * 1000 % 1
            y = (b * 270 - t * (5 + 9 * a)) % 270
            self.caixa(s, a * 456, y, 4, 4, 0, cor(self.tinta, 0.16 * math.sin(math.pi * y / 270) * suave(t / 1.5)))
        if t < 2.0:
            for x, y, c, ang, acaso, dist, _o in self.px:
                f = suave(fase(t, 0.1 + dist * 0.55 + acaso * 0.25, 0.85))
                if f <= 0:
                    continue
                longe = (1 - f) * (90 + 120 * acaso)
                s.append_color(cor(c, f * 1.5), ret(x + math.cos(ang) * longe, y + math.sin(ang) * longe,
                                                    self.PX + 0.4, self.PX + 0.4))
            return
        if self.no is None:     # montado: um desenho só, guardado
            grupos = []
            for pisca in (False, True):
                g = Gtk.Snapshot()
                for x, y, c, _a, _b, _d, o in self.px:
                    g.append_color(o if pisca and o else c, ret(x, y, self.PX + 0.4, self.PX + 0.4))
                grupos.append(g.to_node())
            self.no = grupos
        k = (t - 2.0) % 3.6
        s.append_node(self.no[1 if 1.0 < k < 1.13 or 1.3 < k < 1.4 else 0])


class Pronto(C):
    LARGURA, ALTURA, CICLO, QUADRO = 460, 250, 0, 3.0

    def cena(self, s, _t0, t):
        x, y = 230, 125
        for i in range(46):
            a, b = math.sin(i * 12.99) * 4375 % 1, math.sin(i * 78.2) * 4375 % 1
            f = fase(t, 0.35, 1.5 + b)
            ang, d = i * math.tau / 46 + a, (70 + 150 * b) * suave(f)
            tam = 4 + 5 * a
            if 0 < f < 1:
                self.caixa(s, x + math.cos(ang) * d, y + math.sin(ang) * d * 0.72 + 46 * f * f, tam, tam, 0,
                           cor(mistura(self.tinta, self.fundo, 0.5 * a), 1 - f))
        for i in range(2):
            f = ((t - 1) / 3 + i / 2) % 1 if t > 1 else 0
            self.bola(s, x, y, 64 + 38 * f, None, cor(self.tinta, 0.22 * (1 - f) if f else 0), 1.5)
        r = 64 * mola(fase(t, 0, 0.5))
        self.bola(s, x, y, r, self.realce)
        if t > 0.35:
            self.certo(s, x, y, 58, fase(t, 0.35, 0.45), self.sobre)


# ─────────────────────────────────────────────────────────── internet e conta
class Wifi(C):
    LARGURA, ALTURA, CICLO, QUADRO = 240, 130, 2.4, 1.9

    def cena(self, s, t, t0):
        for i, (r, g) in enumerate(((30, 10), (56, 10), (82, 10))):
            f = suave(fase(t0, 0.15 + i * 0.15, 0.4))
            brilho = 0.35 + 0.65 * math.exp(-((t - 0.5 - i * 0.35) / 0.32) ** 2)
            d = r * 0.7071
            self.traco(s, f"M{120 - d} {112 - d}A{r} {r} 0 0 1 {120 + d} {112 - d}", cor(self.tinta, f * brilho), g)
        self.bola(s, 120, 110, 7.5 * mola(fase(t0, 0, 0.4)), self.tinta)


class Conta(C):
    LARGURA, ALTURA, CICLO, QUADRO = 520, 215, 4.0, 1.5

    def cena(self, s, t, t0):
        for i, x in enumerate((26, 374)):
            def pc(x=x):
                self.caixa(s, x, 112, 120, 76, 8, self.placa, self.linha, 2)
                self.imagem(s, self.papel(), x + 6, 118, 108, 64, 4)
                self.caixa(s, x - 12, 191, 144, 8, 4, self.linha)
            self.surgir(s, x + 60, 190, fase(t0, 0.15 * i, 0.5), pc)
        for i in range(4):
            f = ((t0 - 0.7) / 4 + i / 4) % 1 if t0 > 0.7 else -1
            if f < 0:
                continue
            a, b = ((86, 118), (240, 84)) if f < 0.5 else ((280, 84), (434, 118))
            u = vai(f % 0.5, 0.02, 0.44)
            x, y = a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u - 46 * math.sin(math.pi * u)
            al = min(1, 5 * math.sin(math.pi * min(1, (f % 0.5) / 0.48)))
            self.caixa(s, x - 12, y - 14, 24, 28, 5, cor(self.placa2, al), cor(self.linha, al))
            self.icone(s, ("folder-pictures-symbolic", "folder-documents-symbolic", "folder-music-symbolic",
                           "preferences-desktop-wallpaper-symbolic")[i], x, y, 14, cor(self.tinta, al))

        def nuvem():
            p = "M218 128a27 27 0 0 1 3 -54a38 38 0 0 1 72 -8a31 31 0 0 1 14 62z"
            self.cheio(s, p, self.placa2)
            self.traco(s, p, self.fraca, 2.5)
            s.save()
            s.translate(ponto(262, 96))
            s.rotate(t0 * 90)
            self.traco(s, "M-15 -4a15.5 15.5 0 0 1 27 -6M15 4a15.5 15.5 0 0 1 -27 6M13 -18v9h-9M-13 18v-9h9", self.tinta, 3.6)
            s.restore()
        self.surgir(s, 260, 100, fase(t0, 0.3, 0.5), nuvem)


# ─────────────────────────────────────────────────────────── Explorador
class Explorador(C):
    """Início → Simba Remoto → Nuvem, com as abas e o esmaecer do programa de verdade."""
    CICLO, QUADRO = 12.0, 2.5
    X, Y, W, H = 8, 34, 444, 312
    LADO = [("go-home-symbolic", "Início"), ("folder-pictures-symbolic", "Galeria"),
            ("folder-download-symbolic", "Downloads"), ("folder-documents-symbolic", "Documentos"),
            ("computer-symbolic", "Este Computador"), ("phone-symbolic", "Simba Remoto"),
            ("weather-overcast-symbolic", "Nuvem"), ("network-workgroup-symbolic", "Rede"),
            ("user-trash-symbolic", "Lixeira")]

    def cena(self, s, t, t0):
        sai = 1 - fase(t, 11.6, 0.4) if t0 > 11 else 1
        s.push_opacity(max(0.001, sai))
        self.surgir(s, 230, 190, fase(t, 0, 0.5), lambda: self.app(s, t))
        s.pop()

    def app(self, s, t):
        X, Y, W, H = self.X, self.Y, self.W, self.H
        self.janela(s, X, Y, W, H)
        pagina = 0 if t < 4 else 1 if t < 8 else 2
        inicio = (0, 4, 8)[pagina]
        # lateral
        self.caixa(s, X + 1, Y + 1, 118, H - 2, 11, cor(self.tinta, 0.035))
        alvo = (0, 5, 6)[pagina]
        antes = (0, 0, 5)[pagina]
        marca = antes + (alvo - antes) * vai(t, inicio, 0.3)
        self.caixa(s, X + 8, Y + 22 + marca * 29 - 12, 104, 24, 7, cor(self.tinta, 0.11))
        for i, (ic, nome) in enumerate(self.LADO):
            c = self.tinta if i == alvo else self.fraca
            self.icone(s, ic, X + 20, Y + 22 + i * 29, 12, c)
            self.escrita(s, _t(nome), X + 33, Y + 22 + i * 29, 10.5, 600 if i == alvo else 400, c, largura=80)
        # abas
        x0 = X + 130
        nomes = ["Início", "Simba Remoto", "Nuvem"][:pagina + 1]
        for i, n in enumerate(nomes):
            f = suave(fase(t, (0, 4, 8)[i], 0.3)) if i else 1
            w = 86
            ax = x0 + i * 90
            usa = i == pagina
            self.caixa(s, ax, Y + 9, w * f, 22, 7, cor(self.tinta, 0.11 if usa else 0.03))
            self.escrita(s, _t(n), ax + w / 2, Y + 20, 10, 600 if usa else 400,
                         cor(self.tinta if usa else self.fraca, f), centro=True)
        self.botoes(s, X + W - 14, Y + 20)
        # página, com o esmaecer
        if t - inicio < 0.3 and pagina:
            f = fase(t, inicio, 0.3)
            s.push_opacity(1 - f)
            self.conteudo(s, pagina - 1, 99)
            s.pop()
            s.push_opacity(max(0.001, f))
            self.conteudo(s, pagina, t - inicio)
            s.pop()
        else:
            self.conteudo(s, pagina, t - inicio)
        # cursor
        pts = [(1.5, 300, 262), (3.0, X + 66, Y + 24 + 5 * 29), (5.2, X + 66, Y + 24 + 5 * 29), (6.0, 300, 262),
               (7.4, X + 66, Y + 24 + 6 * 29), (9.0, X + 66, Y + 24 + 6 * 29), (10.0, 330, 285)]
        x, y = pts[0][1:]
        for (ta, xa, ya), (tb, xb, yb) in zip(pts, pts[1:]):
            if t >= ta:
                u = vai(t, ta, tb - ta)
                x, y = xa + (xb - xa) * u, ya + (yb - ya) * u - 14 * math.sin(math.pi * u)
        if t > 1.1:
            s.push_opacity(max(0.001, fase(t, 1.1, 0.3)))
            ap = max((fase(t, k, 0.45) if k <= t < k + 0.45 else 0) for k in (3.85, 7.85))
            self.cursor(s, x, y, ap)
            s.pop()

    def conteudo(self, s, pagina, t):
        x, y, w = self.X + 130, self.Y + 40, self.W - 142
        self.imagem(s, self.arte(("inicio", "remoto", "nuvem")[pagina]), x, y, w, 62, 8, foco=1.0)
        a, b = Gsk.ColorStop(), Gsk.ColorStop()      # véu para o título ler bem sobre a arte
        a.offset, a.color, b.offset, b.color = 0.35, cor(self.placa, 0.92), 1, cor(self.placa, 0)
        s.push_rounded_clip(self.forma(x, y, w, 62, 8))
        s.append_linear_gradient(ret(x, y, 230, 62), ponto(x, y), ponto(x + 230, y), [a, b])
        s.pop()
        self.escrita(s, _t(("Início", "Simba Remoto", "Nuvem")[pagina]), x + 12, y + 25, 18, 700)
        self.escrita(s, _t(("Tudo à mão", "Aparelhos da sua rede", "Suas contas, como pastas")[pagina]), x + 12, y + 45, 9.5,
                     400, self.fraca)
        itens = ([("folder-symbolic", "Documentos", ""), ("folder-symbolic", "Downloads", ""),
                  ("folder-symbolic", "Imagens", ""), ("folder-symbolic", "Músicas", ""),
                  ("folder-symbolic", "Vídeos", ""), ("folder-symbolic", "Projetos", "")],
                 [("phone-symbolic", "Celular", "Fotos, vídeos, músicas"), ("computer-symbolic", "Notebook", "Windows"),
                  ("computer-symbolic", "PC da sala", "Simba OS")],
                 [("G", "Google Drive", ""), ("O", "OneDrive", ""), ("D", "Dropbox", ""), ("i", "iCloud Drive", ""),
                  ("N", "Nextcloud", ""), ("network-server-symbolic", "SFTP / FTP", "")])[pagina]
        lw = (w - 10) / 2
        for i, (ic, nome, det) in enumerate(itens):
            ch = 44 if pagina != 1 else 52
            cx, cy = x + (i % 2) * (lw + 10), y + 76 + (i // 2) * (ch + 8)

            def cartao(ic=ic, nome=nome, det=det, cx=cx, cy=cy, ch=ch):
                self.caixa(s, cx, cy, lw, ch, 8, cor(self.tinta, 0.05), cor(self.tinta, 0.10))
                m = cy + ch / 2
                if ic == "folder-symbolic":
                    self.pasta(s, cx + 11, m, 25)
                elif len(ic) == 1:
                    self.bola(s, cx + 23, m, 12, self.placa2, self.linha)
                    self.escrita(s, ic, cx + 23, m, 12, 700, centro=True)
                else:
                    self.icone(s, ic, cx + 23, m, 20)
                self.escrita(s, _t(nome), cx + 46, m - (7 if det else 0), 11, 600, largura=lw - 52)
                if det:
                    self.escrita(s, _t(det), cx + 46, m + 8, 9, 400, self.fraca, largura=lw - 50)
            self.surgir(s, cx + lw / 2, cy + ch / 2, fase(t, 0.15 + i * 0.07, 0.4), cartao)
        if pagina == 1 and t > 1.2:      # fotos do celular chegando prontas
            for i in range(4):
                def mini(i=i):
                    self.imagem(s, textura(("claro-mar.png", "montanhas-lua.png", "claro-floresta.png", "floresta-neblina.png")[i]),
                                x + i * 75, y + 200, 68, 46, 6, foco=0.3 + 0.15 * i)
                self.surgir(s, x + i * 75 + 34, y + 222, fase(t, 1.2 + i * 0.12, 0.4), mini)


# ─────────────────────────────────────────────────────────── Roda de Arquivos
def pedaco(cx, cy, ang, passo, fora, dentro, vao=2.0, k=8.0):
    """Fatia da roda com cantos arredondados (mesmo desenho de simba-barra/src/roda)."""
    def p(r, a):
        return f"{cx + r * math.cos(a):.2f} {cy + r * math.sin(a):.2f}"
    ini, fim = ang - passo / 2, ang + passo / 2

    def l(r):
        return math.asin(vao / r)
    f, d = fora, dentro
    return Gsk.Path.parse(
        f"M{p(f, ini + l(f) + k / f)}A{f} {f} 0 0 1 {p(f, fim - l(f) - k / f)}"
        f"Q{p(f, fim - l(f))} {p(f - k, fim - l(f - k))}L{p(d + k, fim - l(d + k))}"
        f"Q{p(d, fim - l(d))} {p(d, fim - l(d) - k / d)}A{d} {d} 0 0 0 {p(d, ini + l(d) + k / d)}"
        f"Q{p(d, ini + l(d))} {p(d + k, ini + l(d + k))}L{p(f - k, ini + l(f - k))}Q{p(f, ini + l(f))} {p(f, ini + l(f) + k / f)}Z")


class Roda(C):
    """Shift + botão direito: a roda abre, a foto vira PDF."""
    CICLO, QUADRO = 9.0, 3.6
    CX, CY, FORA, DENTRO = 286, 192, 118, 50
    ABAS = ("Converter", "Ferramentas", "Ações")
    OPS = (["JPG", "PNG", "WEBP", "HEIC", "TIFF", "AVIF", "BMP", "PDF"],
           ["Reduzir para 1280", "Comprimir", "Tirar metadados", "Girar 90°", "Tons de cinza"],
           ["Copiar caminho", "Mostrar na pasta", "Abrir", "Pré-visualizar", "Excluir"])

    def __init__(self, **k):
        super().__init__(**k)
        self.fatias = {n: [pedaco(0, 0, -math.pi / 2 + i * math.tau / n, math.tau / n, self.FORA, self.DENTRO)
                           for i in range(n)] for n in (8, 5)}

    def cena(self, s, t, t0):
        self.surgir(s, 230, 190, fase(t0, 0, 0.5), lambda: self.mesa(s, t))

    def arquivo(self, s, x, y, nome, pdf, sel):
        if sel:
            self.caixa(s, x - 36, y - 32, 72, 78, 8, cor(hexa("#ffffff"), 0.20), cor(hexa("#ffffff"), 0.35))
        if pdf:
            self.caixa(s, x - 17, y - 24, 34, 44, 4, hexa("#ffffff"))
            self.caixa(s, x - 17, y - 2, 34, 14, 0, hexa("#d6333f"))
            self.escrita(s, "PDF", x, y + 5, 9, 800, hexa("#ffffff"), centro=True)
        else:
            self.imagem(s, textura("montanhas-lua.png"), x - 26, y - 20, 52, 36, 4)
            self.caixa(s, x - 26, y - 20, 52, 36, 4, None, hexa("#ffffff"), 2)
        self.escrita(s, nome, x, y + 33, 10, 600, hexa("#ffffff"), centro=True)

    def mesa(self, s, t):
        self.sombra(s, 8, 12, 444, 356, 14, 2)
        self.imagem(s, textura("floresta-neblina.png") if CORES["escuro"] else textura("claro-floresta.png"), 8, 12, 444, 356, 14)
        self.caixa(s, 8, 12, 444, 356, 14, cor(hexa("#000000"), 0.12 if CORES["escuro"] else 0.35), self.linha)
        aberta = suave(fase(t, 1.5, 0.35)) * (1 - fase(t, 6.3, 0.2))
        self.arquivo(s, 66, 82, _t("foto.png"), False, 1.0 < t < 6.6)
        if t > 6.9:
            self.surgir(s, 66, 180, fase(t, 6.9, 0.45), lambda: self.arquivo(s, 66, 180, _t("foto.pdf"), True, False))
        if aberta > 0:
            self.caixa(s, 8, 12, 444, 356, 14, cor(hexa("#000000"), 0.25 * aberta))
            aba = 0 if t < 2.7 else 1 if t < 3.5 else 2 if t < 4.3 else 0
            troca = max(k for k in (1.5, 2.7, 3.5, 4.3) if k <= t)
            s.push_opacity(max(0.001, aberta))
            s.save()
            s.translate(ponto(self.CX, self.CY))
            e = 0.75 + 0.25 * mola(fase(t, 1.5, 0.4))
            s.scale(e, e)
            self.roda(s, t, aba, t - troca)
            s.restore()
            s.pop()
        # teclas
        ap = entre(t, 0.7, 6.4, 0.15)
        s.push_opacity(max(0.001, entre(t, 0.2, 8.8)))
        self.caixa(s, 18, 316, 172, 44, 12, cor(self.placa, 0.94), self.linha)
        w = self.tecla(s, "Shift", 26, 323, ap if t < 2.5 else 0)
        self.escrita(s, "+", 26 + w + 10, 338, 13, 700, centro=True)
        self.escrita(s, _t("botão direito"), 26 + w + 22, 338, 11.5, 600)
        s.pop()
        if t > 6.9:
            def aviso():
                self.sombra(s, 246, 304, 194, 52, 10, 2)
                self.caixa(s, 246, 304, 194, 52, 10, self.placa, self.linha)
                self.bola(s, 268, 330, 10, self.realce)
                self.certo(s, 268, 330, 9, fase(t, 7.15, 0.35), self.sobre)
                self.escrita(s, _t("Pronto · 1 arquivo"), 286, 322, 11.5, 700)
                self.escrita(s, _t("foto.pdf"), 286, 338, 10, 400, self.fraca)
            s.push_opacity(max(0.001, 1 - fase(t, 8.6, 0.35)))
            self.surgir(s, 343, 330, fase(t, 6.9, 0.4), aviso)
            s.pop()
        # cursor
        a = -math.pi / 2 + 7 * math.tau / 8
        px, py = self.CX + 84 * math.cos(a), self.CY + 84 * math.sin(a)
        u, v = vai(t, 0.1, 0.8), vai(t, 4.5, 0.9)
        x, y = 210 + (70 - 210) * u, 260 + (86 - 260) * u
        if t > 1.7:
            k = vai(t, 1.7, 0.8)
            x, y = 70 + (self.CX + 20 - 70) * k, 86 + (self.CY + 12 - 86) * k
        if t > 4.5:
            x, y = self.CX + 20 + (px - self.CX - 20) * v, self.CY + 12 + (py - self.CY - 12) * v
        self.cursor(s, x, y, max(fase(t, k, 0.45) if k <= t < k + 0.45 else 0 for k in (1.3, 6.1)))

    def roda(self, s, t, aba, dt):
        F = self.FORA + 6
        self.sombra(s, -F, -F, 2 * F, 2 * F, F, 3)
        self.bola(s, 0, 0, F, self.placa, self.linha)
        ops = self.OPS[aba]
        n = len(ops)
        sel = 7 if aba == 0 and t > 5.0 else None
        for i, op in enumerate(ops):
            f = suave(fase(dt, i * 0.025, 0.22))
            on = sel == i
            self.cheio(s, self.fatias[n][i], cor(self.realce if on else self.placa2, f))
            a = -math.pi / 2 + i * math.tau / n
            x, y = 87 * math.cos(a), 87 * math.sin(a)
            pal = _t(op).split(" ")
            linhas = pal if len(pal) > 1 else [_t(op)]
            if len(linhas) > 2:
                linhas = [" ".join(pal[:2]), " ".join(pal[2:])]
            for j, li in enumerate(linhas):
                self.escrita(s, li, x, y + (j - (len(linhas) - 1) / 2) * 13, 12 if n == 8 else 10.5, 700,
                             cor(self.sobre if on else self.tinta, f), centro=True)
        if sel is None:
            self.escrita(s, _t("foto.png"), 0, -7, 12, 700, centro=True)
            self.escrita(s, _t("Imagem"), 0, 9, 10, 400, self.fraca, centro=True)
        else:
            self.escrita(s, "PDF", 0, -7, 14, 800, centro=True)
            self.escrita(s, _t("foto.png"), 0, 9, 10, 400, self.fraca, centro=True)
        ws = [self.medida(_t(a), 11, 600) + 22 for a in self.ABAS]
        x = -sum(ws) / 2
        self.caixa(s, x - 4, -F - 38, sum(ws) + 8, 30, 15, self.placa, self.linha)
        for i, a in enumerate(self.ABAS):
            if i == aba:
                self.caixa(s, x, -F - 34, ws[i], 22, 11, self.realce)
            self.escrita(s, _t(a), x + ws[i] / 2, -F - 23, 11, 600, self.sobre if i == aba else self.tinta, centro=True)
            x += ws[i]


# ─────────────────────────────────────────────────────────── Simba Remoto
class Remoto(C):
    """Primeiro o celular controla o computador; depois as fotos dele aparecem no Explorador."""
    CICLO, QUADRO = 11.0, 7.6
    PC = (10, 60, 318, 200)
    CEL = (346, 92, 104, 214)

    def cena(self, s, t, t0):
        x, y, w, h = self.PC
        cx, cy, cw, ch = self.CEL
        ligado = suave(fase(t, 1.3, 0.5)) * (1 - fase(t, 5.2, 0.4))
        arq = suave(fase(t, 5.5, 0.5)) * (1 - fase(t, 10.6, 0.4))

        def pc():
            self.sombra(s, x, y, w, h, 12, 2)
            self.caixa(s, x + w / 2 - 22, y + h, 44, 24, 0, self.linha)
            self.caixa(s, x + w / 2 - 54, y + h + 22, 108, 8, 4, self.linha)
            self.caixa(s, x, y, w, h, 12, self.placa, self.linha, 2)
            self.imagem(s, self.papel(), x + 8, y + 8, w - 16, h - 16, 6)
        self.surgir(s, x + w / 2, y + h, fase(t0, 0, 0.5), pc)

        def cel():
            self.sombra(s, cx, cy, cw, ch, 18, 2.4)
            self.caixa(s, cx, cy, cw, ch, 18, self.placa, self.linha, 2)
            self.caixa(s, cx + 6, cy + 6, cw - 12, ch - 12, 13, self.fundo)
        self.surgir(s, cx + cw / 2, cy + ch, fase(t0, 0.2, 0.5), cel)
        if t0 < 0.7:
            return
        # 1. endereço de 9 dígitos no celular
        dig = "482 915 307"
        a = entre(t, 0.0, 1.6, 0.25) if t0 < 11 else entre(t, 0.1, 1.6, 0.25)
        if a > 0:
            m = cx + cw / 2
            self.icone(s, "computer-symbolic", m, cy + 66, 26, cor(self.tinta, a))
            self.caixa(s, cx + 13, cy + 94, cw - 26, 26, 7, cor(self.placa2, a), cor(self.linha, a))
            n = int(len(dig) * fase(t, 0.35 if t0 > 11 else 0.7, 0.6))
            self.escrita(s, dig[:n], m, cy + 107, 11, 700, cor(self.tinta, a), centro=True)
            self.caixa(s, cx + 13, cy + 128, cw - 26, 24, 12, cor(self.realce, a))
            self.escrita(s, _t("Conectar"), m, cy + 140, 10, 700, cor(self.sobre, a), centro=True)
        # a tela do computador dentro do celular, deitada no meio
        jan = mola(fase(t, 3.1, 0.45)) * (1 - fase(t, 5.1, 0.3))
        px, py = 0.24 + 0.36 * vai(t, 2.0, 1.0) - 0.2 * vai(t, 3.8, 0.9), 0.72 - 0.34 * vai(t, 2.0, 1.0) + 0.3 * vai(t, 3.8, 0.9)

        def area(ax, ay, aw, ah):
            if jan > 0:
                jw, jh = aw * 0.52 * jan, ah * 0.56 * jan
                jx, jy = ax + aw * 0.60 - jw / 2, ay + ah * 0.44 - jh / 2
                self.caixa(s, jx, jy, jw, jh, 0.02 * aw, self.placa, self.linha)
                for i in range(3):
                    self.caixa(s, jx + jw * 0.1, jy + jh * (0.24 + 0.2 * i), jw * (0.7, 0.8, 0.5)[i], jh * 0.09, 3, cor(self.tinta, 0.3))
        if ligado > 0:
            s.push_opacity(ligado)
            ex, ey, ew, eh = x + 8, y + 8, w - 16, h - 16
            area(ex, ey, ew, eh)
            self.cursor(s, ex + ew * px, ey + eh * py, fase(t, 3.0, 0.45) if 3.0 <= t < 3.45 else 0)
            mw, mh = cw - 12, (cw - 12) * eh / ew
            my = cy + ch / 2 - mh / 2
            self.imagem(s, self.papel(), cx + 6, my, mw, mh, 2)
            area(cx + 6, my, mw, mh)
            fx, fy = cx + 6 + mw * px, my + mh * py
            toque = 0.5 + 0.5 * math.sin(t * 6)
            self.bola(s, fx, fy, 8 + 2 * toque, cor(self.tinta, 0.25), cor(self.tinta, 0.8), 1.5)
            s.pop()
        # ondas entre os dois
        forca = max(ligado, arq)
        for i in range(9):
            f = i / 8
            onda = 0.5 + 0.5 * math.sin(t * 7 + f * 7 * (1 if t < 5.3 else -1))
            self.bola(s, 250 + 148 * f, 52 + 32 * f - 34 * math.sin(math.pi * f), 1.6 + 1.6 * onda,
                      cor(self.tinta, forca * (0.2 + 0.7 * onda)))
        # 2. arquivos
        fotos = ("claro-mar.png", "montanhas-lua.png", "claro-floresta.png", "floresta-neblina.png", "claro-neve.png", "lago-pier.png")
        if arq > 0:
            s.push_opacity(arq)
            jx, jy, jw, jh = x + 30, y + 24, w - 60, h - 46
            self.janela(s, jx, jy, jw, jh, 9)
            self.icone(s, "phone-symbolic", jx + 16, jy + 15, 13)
            self.escrita(s, _t("Simba Remoto") + "  ›  " + _t("Celular"), jx + 28, jy + 15, 10.5, 600)
            self.botoes(s, jx + jw - 12, jy + 15)
            self.escrita(s, _t("Fotos"), cx + 16, cy + 24, 11, 700)
            for i, n in enumerate(fotos):
                gx, gy = cx + 12 + (i % 2) * 42, cy + 38 + (i // 2) * 50
                self.imagem(s, textura(n), gx, gy, 38, 46, 5)
                dx, dy = jx + 14 + (i % 3) * 78, jy + 34 + (i // 3) * 58
                u = vai(t, 6.2 + i * 0.28, 0.75)
                if u > 0:
                    fx, fy = gx + (dx - gx) * u, gy + (dy - gy) * u - 46 * math.sin(math.pi * u)
                    self.imagem(s, textura(n), fx, fy, 38 + 32 * u, 46 + 4 * u, 5)
            s.pop()
        # legenda do momento
        for ini, fim, txt, ic in ((1.5, 5.4, "Controle a tela de longe", "input-mouse-symbolic"),
                                  (5.7, 10.8, "Arquivos dos aparelhos no Explorador", "folder-symbolic")):
            a = entre(t, ini, fim)
            if a > 0:
                lw = self.medida(_t(txt), 12.5, 600) + 48
                lx, ly = 230 - lw / 2, 330 + 6 * (1 - a)
                self.caixa(s, lx, ly, lw, 32, 16, cor(self.placa2, a), cor(self.linha, a))
                self.icone(s, ic, lx + 20, ly + 16, 14, cor(self.tinta, a))
                self.escrita(s, _t(txt), lx + 34, ly + 16, 12.5, 600, cor(self.tinta, a))


# ─────────────────────────────────────────────────────────── Draco e Agentes
class Draco(C):
    CICLO, QUADRO = 12.0, 2.9
    FALAS = (("“Que horas são?”", "São três e vinte da tarde."), ("“Abre o Spotify”", "Abrindo o Spotify."),
             ("“Me lembra às 15h”", "Combinado, aviso às 15h."))

    def brilho(self):
        """A luz do orbe como imagem pronta: o gradiente da placa de vídeo travava 0,6 s na primeira vez."""
        a, b = self.tinta, mistura(self.tinta, self.fundo, 0.55)
        chave = (a.to_string(), b.to_string())
        if getattr(self, "_brilho", (None,))[0] != chave:
            n, px = 192, bytearray()
            for j in range(n):
                for i in range(n):      # vai de -1,5 a 1,5 raios do gradiente
                    d = min(1, math.hypot(i + 0.5 - n / 2, j + 0.5 - n / 2) * 3 / n)
                    px += bytes(round(255 * (p + (q - p) * d)) for p, q in
                                ((a.red, b.red), (a.green, b.green), (a.blue, b.blue))) + b"\xff"
            self._brilho = chave, Gdk.MemoryTexture.new(n, n, Gdk.MemoryFormat.R8G8B8A8, GLib.Bytes.new(bytes(px)), n * 4)
        return self._brilho[1]

    def cena(self, s, t, t0):
        i, k = int(t // 4), t % 4
        ouvindo, falando = entre(k, 0.3, 1.9, 0.2), entre(k, 2.0, 3.7, 0.25)
        x, y = 230, 138
        for j in range(3):
            f = (t0 / 2.6 + j / 3) % 1
            self.bola(s, x, y, 70 + 55 * f, None, cor(self.tinta, (0.08 + 0.25 * max(ouvindo, falando)) * (1 - f)), 1.5)
        r = 68 * mola(fase(t0, 0, 0.5)) + 2.5 * math.sin(t0 * 2) + 3 * falando
        self.bola(s, x, y, r + 14, cor(self.tinta, 0.05))
        s.push_rounded_clip(self.forma(x - r, y - r, 2 * r, 2 * r, r))
        r = max(r, 0.1)
        gx, gy = x - 22 + 14 * math.sin(t0 * 0.9), y - 26 + 8 * math.cos(t0 * 0.7)
        s.append_texture(self.brilho(), ret(gx - 2.4 * r, gy - 2.4 * r, 4.8 * r, 4.8 * r))
        s.pop()
        for j in range(7):
            forca = 0.16 + ouvindo * abs(math.sin(t0 * 9 + j * 1.7) * math.sin(t0 * 4.1 + j)) \
                + 0.75 * falando * abs(math.sin(t0 * 6 + j * 0.8))
            h = 10 + 58 * min(1, forca) * (1 - abs(j - 3) * 0.17)
            self.caixa(s, x - 45 + j * 14, y - h / 2, 7, h, 3.5, cor(self.fundo, 0.92))
        pergunta, resposta = (_t(f) for f in self.FALAS[i])
        n = int(len(pergunta) * fase(k, 0.4, 1.1))
        a = entre(k, 0.3, 3.95, 0.2)
        if n:
            self.escrita(s, pergunta[:n], x, 262, 17, 600, cor(self.tinta, a), centro=True)
        b = entre(k, 2.0, 3.95, 0.25)
        if b > 0:
            self.escrita(s, resposta, x, 289 + 5 * (1 - b), 14, 400, cor(self.fraca, b), centro=True)
        self.tecla(s, "F10", x - 28, 326, entre(k, 0.2, 1.9, 0.12), 56)


class Agentes(C):
    CICLO, QUADRO = 10.0, 6.6

    def cena(self, s, t, t0):
        s.push_opacity(max(0.001, 1 - fase(t, 9.6, 0.4)))
        self.surgir(s, 230, 190, fase(t, 0, 0.5), lambda: self.chat(s, t))
        s.pop()

    def chat(self, s, t):
        X, Y, W, H = 8, 20, 444, 340
        self.janela(s, X, Y, W, H)
        self.escrita(s, _t("Agentes"), X + 18, Y + 20, 12, 700)
        self.botoes(s, X + W - 14, Y + 20)
        fala = _t("Cria um site para minha loja")
        n = int(len(fala) * fase(t, 0.7, 1.2))
        lw = self.medida(fala, 12.5, 500) + 30
        enviada = suave(fase(t, 2.1, 0.35))
        # campo de escrever
        self.caixa(s, X + 16, Y + H - 46, W - 32, 32, 16, cor(self.tinta, 0.06), cor(self.tinta, 0.12))
        if t < 2.1:
            w = self.escrita(s, fala[:n], X + 32, Y + H - 30, 12, 400) if n else 0
            if t % 0.9 < 0.5:
                self.caixa(s, X + 34 + w, Y + H - 38, 1.5, 16, 0, self.tinta)
        else:
            self.escrita(s, _t("Peça o que quiser…"), X + 32, Y + H - 30, 12, 400, self.fraca)
            self.caixa(s, X + W - 18 - lw, Y + 44 + 200 * (1 - enviada), lw, 32, 14, cor(self.realce, enviada))
            self.escrita(s, fala, X + W - 3 - lw, Y + 60 + 200 * (1 - enviada), 12.5, 500, cor(self.sobre, enviada))
        self.bola(s, X + W - 34, Y + H - 30, 12, self.realce)
        self.traco(s, f"M{X + W - 34} {Y + H - 25}v-10m-4 4l4 -4l4 4", self.sobre, 1.8)
        for i, nome in enumerate(("Entendendo o pedido", "Criando o layout", "Testando os botões")):
            ini = 2.7 + i * 1.0
            f = suave(fase(t, 2.5 + i * 0.12, 0.35))
            if f <= 0:
                continue
            y = Y + 106 + i * 32
            feito = t > ini + 0.9
            if feito:
                self.bola(s, X + 32, y, 9 * mola(fase(t, ini + 0.9, 0.3)), VERDE)
                self.certo(s, X + 32, y, 8, fase(t, ini + 1.0, 0.3), hexa("#ffffff"))
            else:
                self.bola(s, X + 32, y, 8, None, cor(self.tinta, 0.25 * f), 2)
                if t > ini:
                    a = t * 6
                    self.traco(s, f"M{X + 32 + 7 * math.cos(a)} {y + 7 * math.sin(a)}A7 7 0 0 1 "
                                  f"{X + 32 + 7 * math.cos(a + 1.8)} {y + 7 * math.sin(a + 1.8)}", self.tinta, 2)
            self.escrita(s, _t(nome), X + 50, y, 12, 600 if t > ini and not feito else 400,
                         cor(self.tinta if t > ini else self.fraca, f), largura=150)

        def site():
            x, y, w, h = X + 214, Y + 92, 212, 190
            self.sombra(s, x, y, w, h, 10, 2)
            self.caixa(s, x, y, w, h, 10, self.placa2, self.linha)
            for j in range(3):
                self.bola(s, x + 12 + j * 10, y + 11, 3, cor(self.tinta, 0.3))
            self.imagem(s, textura("claro-mar.png"), x + 10, y + 24, w - 20, 66, 5)
            self.escrita(s, _t("Minha Loja"), x + 22, y + 58, 16, 800, hexa("#1b1b1b"))
            for j in range(3):
                f = fase(t, 6.0 + j * 0.15, 0.35)

                def prod(j=j):
                    px = x + 10 + j * 65
                    self.caixa(s, px, y + 100, 60, 78, 6, self.placa, self.linha)
                    self.caixa(s, px + 6, y + 106, 48, 36, 4, cor(self.tinta, 0.16))
                    self.icone(s, ("camera-photo-symbolic", "audio-headphones-symbolic", "phone-symbolic")[j], px + 30, y + 124, 18)
                    self.caixa(s, px + 6, y + 149, 40, 5, 2, cor(self.tinta, 0.35))
                    self.caixa(s, px + 6, y + 160, 48, 11, 5, self.realce)
                self.surgir(s, x + 40 + j * 65, y + 139, f, prod)
        self.surgir(s, X + 320, Y + 190, fase(t, 5.5, 0.45), site)


# ─────────────────────────────────────────────────────────── aparência
# ─────────────────────────────────────────────────────────── Loja e escritório
class Loja(C):
    CICLO, QUADRO = 9.0, 4.6
    APPS = (("applications-games-symbolic", "Jogos", 0), ("camera-photo-symbolic", "Fotos", 0),
            ("audio-headphones-symbolic", "Música", 1), ("mail-send-symbolic", "Mensagens", 1),
            ("applications-graphics-symbolic", "Desenho", 0), ("camera-video-symbolic", "Vídeo", 0),
            ("accessories-dictionary-symbolic", "Estudo", 1), ("x-office-calendar-symbolic", "Agenda", 1))

    def cena(self, s, t, t0):
        x0, y0, l = 14, 62, 99
        for i, (ic, nome, android) in enumerate(self.APPS):
            x, y = x0 + (i % 4) * (l + 12), y0 + (i // 4) * 136
            ini = 1.4 + (i * 5 % 8) * 0.55       # ordem salteada
            p = fase(t, ini, 1.0)
            y += 2.5 * math.sin(t0 * 1.6 + i)

            def bloco(x=x, y=y, ic=ic, nome=nome, android=android, p=p, ini=ini):
                self.caixa(s, x, y, l, 122, 16, self.placa, self.linha)
                m = x + l / 2
                pulo = 1 + 0.14 * math.sin(math.pi * fase(t, ini + 1.0, 0.35))
                r = 23 * pulo
                self.caixa(s, m - r, y + 40 - r, 2 * r, 2 * r, 13, self.realce if p >= 1 else self.placa2)
                self.icone(s, ic, m, y + 40, 24 * pulo, self.sobre if p >= 1 else self.fraca)
                self.escrita(s, _t(nome), m, y + 78, 11.5, 600, centro=True)
                if 0 < p < 1:
                    self.caixa(s, x + 18, y + 99, l - 36, 5, 2.5, self.placa2)
                    self.caixa(s, x + 18, y + 99, (l - 36) * p, 5, 2.5, self.realce)
                else:
                    txt = "Android" if android else "Linux"
                    w = self.medida(txt, 9.5, 600) + 16
                    self.caixa(s, m - w / 2, y + 92, w, 18, 9, cor(self.tinta, 0.08))
                    self.escrita(s, txt, m, y + 101, 9.5, 600, self.fraca, centro=True)
            s.push_opacity(max(0.001, 1 - fase(t, 8.7, 0.3) * (0 if t0 < 8 else 1)))
            self.surgir(s, x + l / 2, y + 61, fase(t, i * 0.07, 0.45), bloco)
            s.pop()


class Escritorio(C):
    LARGURA, ALTURA, CICLO, QUADRO = 520, 215, 6.0, 3.0

    def cena(self, s, t, t0):
        for i, (cl, letra) in enumerate((("#2b6be3", "W"), ("#1f9d57", "X"), ("#e2672b", "P"), ("#d6333f", "PDF"))):
            f = mola(fase(t0, 0.1 + i * 0.1, 0.55))
            s.save()
            s.translate(ponto(260 + (i - 1.5) * 112 * f, 112 + abs(i - 1.5) * 7 - 5 * math.sin(math.pi * fase(t, i * 1.4 + 0.6, 0.6))))
            s.rotate((i - 1.5) * 5 * f)
            self.sombra(s, -46, -62, 92, 124, 8, 1.6)
            self.caixa(s, -46, -62, 92, 124, 8, self.placa, self.linha, 1.5)
            self.caixa(s, -34, -50, 34 if len(letra) == 1 else 42, 26, 6, hexa(cl))
            self.escrita(s, letra, -17 if len(letra) == 1 else -13, -37, 15 if len(letra) == 1 else 13, 800, hexa("#ffffff"), centro=True)
            k = fase(t0, 0.6 + i * 0.25, 1.3)
            if i == 1:
                for a in range(3):
                    for b in range(4):
                        v = fase(k, (a + b * 3) / 13, 0.12)
                        self.caixa(s, -34 + a * 23.5, -12 + b * 16, 21, 13, 2, cor(self.tinta, 0.07 + 0.14 * v * ((a * 7 + b * 5) % 3) / 2))
            elif i == 2:
                self.caixa(s, -34, 44, 68, 2, 1, cor(self.tinta, 0.3))
                for a in range(4):
                    h = (22, 38, 30, 52)[a] * suave(fase(k, a * 0.15, 0.5))
                    self.caixa(s, -32 + a * 17.5, 44 - h, 12, h, 2, cor(self.tinta, 0.3 + 0.12 * a))
            else:
                for a in range(5):
                    lw = (68, 60, 68, 48, 34)[a] * suave(fase(k, a * 0.18, 0.25))
                    self.caixa(s, -34, -10 + a * 13, lw, 5, 2.5, cor(self.tinta, 0.28))
            s.restore()


# ─────────────────────────────────────────────────────────── entrada dos textos
class Surge(Adw.Bin):
    """Embrulho que faz o conteúdo subir e aparecer quando a página chega. Só muda o desenho, não o tamanho."""

    def __init__(self, filho, atraso=0.0, **k):
        super().__init__(child=filho, **k)
        self.atraso, self.f, self._id = atraso, 1.0, 0

    def esconder(self):
        if self._id:
            self.remove_tick_callback(self._id)
            self._id = 0
        if self.get_settings().get_property("gtk-enable-animations"):
            self.f = 0.0
            self.queue_draw()

    def tocar(self):
        if self._id or not self.get_settings().get_property("gtk-enable-animations"):
            return
        self.f, ini = 0.0, [0]

        def tique(_w, relogio):
            agora = relogio.get_frame_time() / 1e6
            ini[0] = ini[0] or agora
            self.f = suave(fase(agora - ini[0], self.atraso, 0.5))
            self.queue_draw()
            if self.f >= 1:
                self._id = 0
                return False
            return True
        self._id = self.add_tick_callback(tique)

    def do_snapshot(self, s):
        filho = self.get_child()
        if filho is None:
            return
        if self.f >= 1:
            return self.snapshot_child(filho, s)
        s.push_opacity(max(0.001, self.f))
        s.translate(ponto(0, 16 * (1 - self.f)))
        self.snapshot_child(filho, s)
        s.pop()
