"""Leitura de APK sem ferramentas do Android SDK.

Lê o AndroidManifest.xml binário (AXML) e a tabela de recursos (resources.arsc) para tirar
nome do app (no idioma da sessão, quando o APK tem), pacote, versão, SDK mínimo, ABIs
nativas e o ícone. Ícone: PNG/WebP da maior densidade; se o app só tiver ícone adaptativo
(XML), monta fundo + frente, convertendo VectorDrawable em SVG quando preciso.

    info = ler("app.apk")        → dict (nome, pacote, versao, ...)
    png  = icone_png("app.apk", 256)  → bytes PNG ou None
"""
import io
import os
import re
import struct
import zipfile
from xml.sax.saxutils import escape

# ids dos atributos do Android (android.R.attr)
ATTR = {
    0x01010001: "label", 0x01010002: "icon", 0x01010003: "name", 0x0101021b: "versionCode",
    0x0101021c: "versionName", 0x0101020c: "minSdkVersion", 0x01010270: "targetSdkVersion",
    0x0101052c: "roundIcon", 0x01010199: "drawable",
}

T_NULL, T_REF, T_ATTR, T_STRING, T_FLOAT, T_DIM, T_FRAC, T_DYNREF = 0, 1, 2, 3, 4, 5, 6, 7
T_INT_DEC, T_INT_HEX, T_BOOL = 0x10, 0x11, 0x12
T_COLOR_ARGB8, T_COLOR_RGB8, T_COLOR_ARGB4, T_COLOR_RGB4 = 0x1C, 0x1D, 0x1E, 0x1F


class ErroApk(Exception):
    pass


# ---------------------------------------------------------------- pool de strings

def _pool(dados, ini):
    _t, hsz, tam, n, _estilos, flags, ini_str, _ini_est = struct.unpack_from("<HHIIIIII", dados, ini)
    utf8 = bool(flags & 0x100)
    offs = struct.unpack_from(f"<{n}I", dados, ini + hsz)
    base = ini + ini_str
    out = []
    for o in offs:
        p = base + o
        try:
            if utf8:
                c = dados[p]; p += 1
                if c & 0x80:
                    p += 1
                c = dados[p]; p += 1
                if c & 0x80:
                    c = ((c & 0x7F) << 8) | dados[p]; p += 1
                out.append(dados[p:p + c].decode("utf-8", "replace"))
            else:
                c = struct.unpack_from("<H", dados, p)[0]; p += 2
                if c & 0x8000:
                    c = ((c & 0x7FFF) << 16) | struct.unpack_from("<H", dados, p)[0]; p += 2
                out.append(dados[p:p + c * 2].decode("utf-16-le", "replace"))
        except (IndexError, struct.error):
            out.append("")
    return out, ini + tam


# ---------------------------------------------------------------- XML binário

class No:
    def __init__(self, tag, attrs):
        self.tag, self.attrs, self.filhos = tag, attrs, []

    def __repr__(self):
        return f"<{self.tag} {self.attrs}>"

    def achar(self, tag):
        for f in self.filhos:
            if f.tag == tag:
                return f
        return None


def axml(dados):
    """Árvore de No; attrs = {nome: (tipo, valor)} com valor já em str para T_STRING."""
    if len(dados) < 8 or struct.unpack_from("<H", dados, 0)[0] != 0x0003:
        raise ErroApk("XML binário inválido")
    strings, resmap = [], []
    p = struct.unpack_from("<H", dados, 2)[0]
    raiz = No("#raiz", {})
    pilha = [raiz]
    while p + 8 <= len(dados):
        tipo, hsz, tam = struct.unpack_from("<HHI", dados, p)
        if tam < 8:
            break
        if tipo == 0x0001:
            strings, _ = _pool(dados, p)
        elif tipo == 0x0180:
            resmap = list(struct.unpack_from(f"<{(tam - hsz) // 4}I", dados, p + hsz))
        elif tipo == 0x0102:
            e = p + hsz
            _ns, nome, a_ini, a_tam, a_n = struct.unpack_from("<IIHHH", dados, e)
            attrs = {}
            for i in range(a_n):
                a = e + a_ini + i * a_tam
                _ans, anome, bruto, _s, _r, dt, d = struct.unpack_from("<IIIHBBI", dados, a)
                rid = resmap[anome] if anome < len(resmap) else 0
                chave = (strings[anome] if anome < len(strings) else "") or ATTR.get(rid, "")
                if not chave:
                    continue
                if dt == T_STRING:
                    v = strings[d] if d < len(strings) else ""
                elif bruto != 0xFFFFFFFF and bruto < len(strings) and dt not in (T_REF, T_DYNREF):
                    v = strings[bruto]
                    dt = T_STRING
                else:
                    v = d
                attrs[chave] = (dt, v)
            no = No(strings[nome] if nome < len(strings) else "", attrs)
            pilha[-1].filhos.append(no)
            pilha.append(no)
        elif tipo == 0x0103:
            if len(pilha) > 1:
                pilha.pop()
        p += tam
    return raiz.filhos[0] if raiz.filhos else raiz


# ---------------------------------------------------------------- resources.arsc

class Recursos:
    """Mapa res_id → [(config, tipo, valor)] só com entradas simples (não "bags")."""

    def __init__(self, dados):
        self.valores = {}
        self.nomes_tipo = {}
        if not dados or struct.unpack_from("<H", dados, 0)[0] != 0x0002:
            self.strings = []
            return
        hsz = struct.unpack_from("<H", dados, 2)[0]
        p = hsz
        self.strings = []
        while p + 8 <= len(dados):
            tipo, phsz, tam = struct.unpack_from("<HHI", dados, p)
            if tam < 8:
                break
            if tipo == 0x0001:
                self.strings, _ = _pool(dados, p)
            elif tipo == 0x0200:
                self._pacote(dados, p, phsz, tam)
            p += tam

    def _pacote(self, d, ini, hsz, tam):
        pid = struct.unpack_from("<I", d, ini + 8)[0]
        off_tipos = struct.unpack_from("<I", d, ini + 8 + 4 + 256)[0]
        tipos, _ = _pool(d, ini + off_tipos)
        p, fim = ini + hsz, ini + tam
        while p + 8 <= fim:
            t, h, sz = struct.unpack_from("<HHI", d, p)
            if sz < 8:
                break
            if t == 0x0201:
                self._tipo(d, p, h, pid, tipos)
            p += sz

    def _tipo(self, d, ini, hsz, pid, tipos):
        tid, flags, _r, n, ent_ini = struct.unpack_from("<BBHII", d, ini + 8)
        cfg = ini + 20
        csz = struct.unpack_from("<I", d, cfg)[0]
        lang = d[cfg + 8:cfg + 10]
        pais = d[cfg + 10:cfg + 12]
        dens = struct.unpack_from("<H", d, cfg + 14)[0] if csz >= 16 else 0
        lingua = lang.rstrip(b"\0").decode("latin1") if lang[:1] and not lang[0] & 0x80 else ""
        regiao = pais.rstrip(b"\0").decode("latin1") if pais[:1] and not pais[0] & 0x80 else ""
        conf = (lingua, regiao, dens)
        self.nomes_tipo[tid] = tipos[tid - 1] if 0 < tid <= len(tipos) else ""
        offs = ini + hsz
        base = ini + ent_ini
        pares = []
        if flags & 0x01:  # esparso: (índice u16, offset/4 u16)
            for i in range(n):
                idx, o = struct.unpack_from("<HH", d, offs + i * 4)
                pares.append((idx, o * 4))
        elif flags & 0x02:  # offsets de 16 bits
            for i in range(n):
                o = struct.unpack_from("<H", d, offs + i * 2)[0]
                if o != 0xFFFF:
                    pares.append((i, o * 4))
        else:
            for i in range(n):
                o = struct.unpack_from("<I", d, offs + i * 4)[0]
                if o != 0xFFFFFFFF:
                    pares.append((i, o))
        for idx, o in pares:
            e = base + o
            try:
                esz, eflags, chave = struct.unpack_from("<HHI", d, e)
            except struct.error:
                continue
            if eflags & 0x08:  # compacto (Android 14+): tipo no alto das flags, dado no lugar da chave
                dt, val = eflags >> 8, chave
            elif eflags & 0x01:
                continue  # bag (estilo, array...) — não usado aqui
            else:
                _vs, _z, dt, val = struct.unpack_from("<HBBI", d, e + esz)
            rid = (pid << 24) | (tid << 16) | idx
            if dt == T_STRING:
                val = self.strings[val] if val < len(self.strings) else ""
            self.valores.setdefault(rid, []).append((conf, dt, val))

    def tipo_de(self, rid):
        return self.nomes_tipo.get((rid >> 16) & 0xFF, "")

    def resolver(self, dt, v, linguas=(), profundidade=0):
        """Segue referências até um valor concreto (string, cor...), escolhendo pelo idioma."""
        while dt in (T_REF, T_DYNREF) and profundidade < 10:
            cands = self.valores.get(v)
            if not cands:
                return dt, v
            dt, v = self._melhor(cands, linguas)
            profundidade += 1
        return dt, v

    @staticmethod
    def _melhor(cands, linguas):
        def nota(c):
            (lg, rg, dens), _dt, _v = c
            for i, (ql, qr) in enumerate(linguas):
                if lg == ql and (not qr or rg == qr):
                    return (0, i, 0)
                if lg == ql:
                    return (0, i, 1)
            return (1, 0 if not lg else 1, 0)
        c = min(cands, key=nota)
        return c[1], c[2]

    def arquivos(self, rid):
        """Todos os caminhos (por densidade) de um recurso de arquivo: [(densidade, caminho)]."""
        out = []
        for (lg, _rg, dens), dt, v in self.valores.get(rid, []):
            if dt == T_STRING and v:
                out.append((dens, v))
            elif dt in (T_REF, T_DYNREF):
                out += self.arquivos(v)
        return out


# ---------------------------------------------------------------- APK

def _linguas():
    lg = os.environ.get("SIMBA_IDIOMA") or os.environ.get("LC_ALL") or os.environ.get("LC_MESSAGES") or os.environ.get("LANG") or "pt_BR"
    lg = lg.split(".")[0]
    partes = lg.split("_")
    out = [(partes[0], partes[1] if len(partes) > 1 else "")]
    if partes[0] != "en":
        out.append(("en", ""))
    return out


class Apk:
    def __init__(self, caminho):
        try:
            self.zip = zipfile.ZipFile(caminho)
        except (zipfile.BadZipFile, OSError) as e:
            raise ErroApk(f"não é um APK válido: {e}") from e
        nomes = set(self.zip.namelist())
        if "AndroidManifest.xml" not in nomes:
            raise ErroApk("APK sem AndroidManifest.xml")
        self.nomes = nomes
        self.manifesto = axml(self.zip.read("AndroidManifest.xml"))
        try:
            self.res = Recursos(self.zip.read("resources.arsc"))
        except KeyError:
            self.res = Recursos(b"")

    def _valor(self, no, chave):
        if no is None or chave not in no.attrs:
            return None
        dt, v = self.res.resolver(*no.attrs[chave], linguas=_linguas())
        if dt == T_STRING:
            return v
        if dt in (T_INT_DEC, T_INT_HEX):
            return v
        return None

    def info(self):
        m = self.manifesto
        app = m.achar("application")
        sdk = m.achar("uses-sdk")
        nome = self._valor(app, "label")
        if not nome:  # sem rótulo no <application>: o da atividade principal
            for at in (app.filhos if app else []):
                if at.tag in ("activity", "activity-alias") and _eh_principal(at):
                    nome = self._valor(at, "label")
                    if nome:
                        break
        pacote = m.attrs.get("package", (0, ""))[1]
        abis = sorted({n.split("/")[1] for n in self.nomes if n.startswith("lib/") and n.count("/") >= 2 and n.endswith(".so")})
        perms = [f.attrs.get("name", (0, ""))[1] for f in m.filhos if f.tag in ("uses-permission", "uses-permission-sdk-23")]
        return {
            "nome": nome or pacote,
            "pacote": pacote,
            "versao": str(self._valor(m, "versionName") or self._valor(m, "versionCode") or ""),
            "codigo_versao": self._valor(m, "versionCode"),
            "sdk_minimo": self._valor(sdk, "minSdkVersion"),
            "abis": abis,
            "permissoes": [p for p in perms if isinstance(p, str)],
            "split": "split" in m.attrs,
        }

    def orientacao(self):
        """'retrato' | 'paisagem' | 'livre': screenOrientation da atividade principal."""
        app = self.manifesto.achar("application")
        ats = [at for at in (app.filhos if app else []) if at.tag in ("activity", "activity-alias")]
        principal = next((at for at in ats if _eh_principal(at)), None)
        if principal is not None and principal.tag == "activity-alias":
            alvo = principal.attrs.get("targetActivity", (0, ""))[1]
            principal = next((at for at in ats if at.tag == "activity" and at.attrs.get("name", (0, ""))[1] == alvo), principal)
        if principal is None:
            return "livre"
        dt, v = principal.attrs.get("screenOrientation", (T_INT_DEC, -1))
        if dt not in (T_INT_DEC, T_INT_HEX):
            return "livre"
        v = struct.unpack("<i", struct.pack("<I", v & 0xFFFFFFFF))[0]
        if v in (1, 7, 9, 12):    # portrait, sensorPortrait, reversePortrait, userPortrait
            return "retrato"
        if v in (0, 6, 8, 11):    # landscape, sensorLandscape, reverseLandscape, userLandscape
            return "paisagem"
        return "livre"

    def tem_lancador(self):
        """Tem atividade com ícone na tela inicial (category LAUNCHER)?"""
        app = self.manifesto.achar("application")
        return any(at.tag in ("activity", "activity-alias") and _eh_principal(at) for at in (app.filhos if app else []))

    # ------------------------------------------------------------ ícone
    def icone_png(self, tam=256):
        app = self.manifesto.achar("application")
        cands = []
        for chave in ("icon", "roundIcon"):
            if app is not None and chave in app.attrs and app.attrs[chave][0] in (T_REF, T_DYNREF):
                cands.append(app.attrs[chave][1])
        for rid in cands:
            png = self._render_recurso(rid, tam)
            if png:
                return png
        # sem referência utilizável: o maior ic_launcher que houver no APK
        soltos = [n for n in self.nomes if re.search(r"(mipmap|drawable)[^/]*/ic_launcher\.(png|webp)$", n)]
        if soltos:
            return _redimensionar(self.zip.read(max(soltos, key=lambda n: self.zip.getinfo(n).file_size)), tam)
        return None

    def _render_recurso(self, rid, tam, prof=0):
        if prof > 6:
            return None
        arqs = self.res.arquivos(rid)
        imagens = [(d, c) for d, c in arqs if re.search(r"\.(png|webp|jpg)$", c, re.I) and c in self.nomes]
        imagens = [(d, c) for d, c in imagens if d not in (0xFFFE,)] or imagens
        if imagens:
            _d, c = max(imagens, key=lambda x: (x[0] if x[0] < 0xFFFE else 0, self.zip.getinfo(x[1]).file_size))
            return _redimensionar(self.zip.read(c), tam)
        xmls = [c for _d, c in arqs if c.endswith(".xml") and c in self.nomes]
        for c in xmls:
            try:
                no = axml(self.zip.read(c))
            except (ErroApk, struct.error):
                continue
            png = self._render_xml(no, tam, prof)
            if png:
                return png
        return None

    def _render_xml(self, no, tam, prof):
        if no.tag == "adaptive-icon":
            camadas = []
            for parte in ("background", "foreground"):
                f = no.achar(parte)
                if f is None:
                    continue
                camadas.append(self._camada(f, prof))
            camadas = [c for c in camadas if c]
            if not camadas:
                return None
            return _compor_adaptativo(camadas, tam)
        if no.tag == "vector":
            svg = self._vetor_svg(no)
            return _svg_png(svg, tam) if svg else None
        if no.tag in ("bitmap", "inset", "layer-list"):
            for chave in ("src", "drawable"):
                if chave in no.attrs and no.attrs[chave][0] in (T_REF, T_DYNREF):
                    return self._render_recurso(no.attrs[chave][1], tam, prof + 1)
            for f in no.filhos:
                r = self._render_xml(f, tam, prof + 1)
                if r:
                    return r
        if no.tag == "item":
            if "drawable" in no.attrs and no.attrs["drawable"][0] in (T_REF, T_DYNREF):
                return self._render_recurso(no.attrs["drawable"][1], tam, prof + 1)
        return None

    def _camada(self, f, prof):
        """Uma camada do ícone adaptativo: ('cor', argb) | ('png', bytes) | None."""
        if "drawable" in f.attrs:
            dt, v = f.attrs["drawable"]
            dt2, v2 = self.res.resolver(dt, v)
            if T_COLOR_ARGB8 <= dt2 <= T_COLOR_RGB4:
                return ("cor", v2)
            if dt in (T_REF, T_DYNREF):
                # cor como recurso (@color/x) aparece como arquivo XML de seletor ou valor direto
                png = self._render_recurso(v, 432, prof + 1)
                return ("png", png) if png else None
        for filho in f.filhos:  # drawable inline (<inset>, <vector>...)
            png = self._render_xml(filho, 432, prof + 1)
            if png:
                return ("png", png)
        return None

    def _cor(self, a):
        if a is None:
            return None
        dt, v = a
        dt, v = self.res.resolver(dt, v)
        if T_COLOR_ARGB8 <= dt <= T_COLOR_RGB4:
            return v
        if dt == T_STRING and v.startswith("#"):
            h = v[1:]
            if len(h) in (3, 4):
                h = "".join(c * 2 for c in h)
            if len(h) == 6:
                h = "FF" + h
            try:
                return int(h, 16)
            except ValueError:
                return None
        return None

    def _num(self, a, padrao=0.0):
        if a is None:
            return padrao
        dt, v = self.res.resolver(*a)
        if dt == T_FLOAT:
            return struct.unpack("<f", struct.pack("<I", v))[0]
        if dt == T_DIM:
            return _complexo(v)
        if dt in (T_INT_DEC, T_INT_HEX):
            return float(v)
        if dt == T_STRING:
            try:
                return float(re.sub(r"[a-z]+$", "", v))
            except ValueError:
                return padrao
        return padrao

    def _vetor_svg(self, no):
        vw = self._num(no.attrs.get("viewportWidth"), 24) or 24
        vh = self._num(no.attrs.get("viewportHeight"), 24) or 24
        corpo = []

        def texto(a):
            if a is None:
                return None
            dt, v = self.res.resolver(*a)
            return v if dt == T_STRING else None

        def andar(n, saida):
            for f in n.filhos:
                if f.tag == "group":
                    px, py = self._num(f.attrs.get("pivotX")), self._num(f.attrs.get("pivotY"))
                    tx, ty = self._num(f.attrs.get("translateX")), self._num(f.attrs.get("translateY"))
                    sx, sy = self._num(f.attrs.get("scaleX"), 1), self._num(f.attrs.get("scaleY"), 1)
                    rot = self._num(f.attrs.get("rotation"))
                    tr = (f"translate({tx + px} {ty + py}) rotate({rot}) scale({sx} {sy}) translate({-px} {-py})")
                    dentro = []
                    andar(f, dentro)
                    saida.append(f'<g transform="{tr}">' + "".join(dentro) + "</g>")
                elif f.tag == "path":
                    d = texto(f.attrs.get("pathData"))
                    if not d:
                        continue
                    fill = self._cor(f.attrs.get("fillColor"))
                    stroke = self._cor(f.attrs.get("strokeColor"))
                    attrs = [f'd="{escape(d)}"']
                    if fill is not None:
                        attrs.append(f'fill="{_hex(fill)}" fill-opacity="{((fill >> 24) & 0xFF) / 255 * self._num(f.attrs.get("fillAlpha"), 1):.3f}"')
                    elif "fillColor" in f.attrs or f.achar("aapt:attr") is not None:
                        attrs.append('fill="#888888"')  # gradiente: aproximação
                    else:
                        attrs.append('fill="none"')
                    if stroke is not None:
                        attrs.append(f'stroke="{_hex(stroke)}" stroke-width="{self._num(f.attrs.get("strokeWidth"), 0)}" stroke-opacity="{((stroke >> 24) & 0xFF) / 255:.3f}"')
                    if "fillType" in f.attrs and self._num(f.attrs["fillType"]) == 1:
                        attrs.append('fill-rule="evenodd"')
                    saida.append("<path " + " ".join(attrs) + "/>")
                elif f.tag == "clip-path":
                    pass  # recorte: ignorado (raro em ícones; não muda o reconhecimento)
        andar(no, corpo)
        if not corpo:
            return None
        alfa = self._num(no.attrs.get("alpha"), 1)
        return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{vw}" height="{vh}" viewBox="0 0 {vw} {vh}">'
                f'<g opacity="{alfa}">' + "".join(corpo) + "</g></svg>")


def _eh_principal(atividade):
    for filtro in atividade.filhos:
        if filtro.tag != "intent-filter":
            continue
        cats = {c.attrs.get("name", (0, ""))[1] for c in filtro.filhos if c.tag == "category"}
        if "android.intent.category.LAUNCHER" in cats:
            return True
    return False


def _complexo(v):
    mant = (v >> 8) & 0xFFFFFF
    if mant & 0x800000:
        mant -= 0x1000000
    raiz = (v >> 4) & 0x3
    return mant * (1.0, 1 / (1 << 7), 1 / (1 << 15), 1 / (1 << 23))[raiz]


def _hex(argb):
    return "#%06x" % (argb & 0xFFFFFF)


# ---------------------------------------------------------------- imagem (GdkPixbuf + cairo)

def _pixbuf(dados):
    import gi
    gi.require_version("GdkPixbuf", "2.0")
    from gi.repository import GdkPixbuf
    ld = GdkPixbuf.PixbufLoader()
    ld.write(dados)
    ld.close()
    return ld.get_pixbuf()


def _png(pb):
    ok, buf = pb.save_to_bufferv("png", [], [])
    return bytes(buf) if ok else None


def _redimensionar(dados, tam):
    try:
        import gi
        gi.require_version("GdkPixbuf", "2.0")
        from gi.repository import GdkPixbuf
        pb = _pixbuf(dados)
        if pb.get_width() != tam:
            pb = pb.scale_simple(tam, tam, GdkPixbuf.InterpType.HYPER)
        return _png(pb)
    except Exception:
        return None


def _svg_png(svg, tam):
    try:
        import gi
        gi.require_version("GdkPixbuf", "2.0")
        from gi.repository import GdkPixbuf
        ld = GdkPixbuf.PixbufLoader.new_with_mime_type("image/svg+xml")
        ld.set_size(tam, tam)
        ld.write(svg.encode())
        ld.close()
        return _png(ld.get_pixbuf())
    except Exception:
        return None


def _compor_adaptativo(camadas, tam):
    """Fundo + frente (108 dp, área visível = 72 dp centrais) num quadrado arredondado."""
    try:
        import cairo
        import gi
        gi.require_version("Gdk", "4.0")
        gi.require_version("GdkPixbuf", "2.0")
        from gi.repository import GdkPixbuf
    except Exception:
        return None
    sup = cairo.ImageSurface(cairo.FORMAT_ARGB32, tam, tam)
    cr = cairo.Context(sup)
    r = tam * 0.22
    cr.new_sub_path()
    cr.arc(tam - r, r, r, -1.5708, 0)
    cr.arc(tam - r, tam - r, r, 0, 1.5708)
    cr.arc(r, tam - r, r, 1.5708, 3.1416)
    cr.arc(r, r, r, 3.1416, 4.7124)
    cr.close_path()
    cr.clip()
    cheio = tam * 108 / 72
    margem = (cheio - tam) / 2
    if camadas[0][0] == "png" and len(camadas) == 1:
        cr.set_source_rgb(1, 1, 1)
        cr.paint()
    for tipo, val in camadas:
        if tipo == "cor":
            cr.set_source_rgba(((val >> 16) & 255) / 255, ((val >> 8) & 255) / 255, (val & 255) / 255, ((val >> 24) & 255) / 255)
            cr.paint()
            continue
        try:
            pb = _pixbuf(val).scale_simple(int(cheio), int(cheio), GdkPixbuf.InterpType.HYPER)
        except Exception:
            continue
        ok, png = pb.save_to_bufferv("png", [], [])
        img = cairo.ImageSurface.create_from_png(io.BytesIO(bytes(png)))
        cr.set_source_surface(img, -margem, -margem)
        cr.paint()
    out = io.BytesIO()
    sup.write_to_png(out)
    return out.getvalue()


# ---------------------------------------------------------------- atalhos

def miniatura(caminho, grande=False):
    """Miniatura do .apk (ícone do app) no cache freedesktop (~/.cache/thumbnails/{large,x-large}),
    o mesmo que Explorador, Nautilus e área de trabalho usam. Devolve o caminho do PNG ou None."""
    import hashlib
    from urllib.parse import quote
    caminho = os.path.abspath(caminho)
    try:
        mtime = str(int(os.stat(caminho).st_mtime))
    except OSError:
        return None
    uri = "file://" + quote(caminho)
    pasta = os.path.join(os.environ.get("XDG_CACHE_HOME") or os.path.expanduser("~/.cache"), "thumbnails",
                         "x-large" if grande else "large")
    destino = os.path.join(pasta, hashlib.md5(uri.encode()).hexdigest() + ".png")
    try:
        pb = _pixbuf(open(destino, "rb").read())
        if pb.get_option("tEXt::Thumb::MTime") == mtime:
            return destino
    except Exception:
        pass
    png = icone_png(caminho, 512 if grande else 256)
    if not png:
        return None
    try:
        os.makedirs(pasta, exist_ok=True)
        tmp = f"{destino}.{os.getpid()}.png"
        _pixbuf(png).savev(tmp, "png", ["tEXt::Thumb::URI", "tEXt::Thumb::MTime"], [uri, mtime])
        os.replace(tmp, destino)
        return destino
    except Exception:
        return None


def ler(caminho):
    return Apk(caminho).info()


def icone_png(caminho, tam=256):
    try:
        return Apk(caminho).icone_png(tam)
    except Exception:
        return None


if __name__ == "__main__":
    import json
    import sys
    if sys.argv[1:2] == ["--orientacao"]:
        print(Apk(sys.argv[2]).orientacao())
        sys.exit(0)
    if sys.argv[1:2] == ["--miniatura"]:  # thumbnailer freedesktop: --miniatura <entrada> <saída.png> <tamanho>
        png = icone_png(sys.argv[2], int(sys.argv[4]) if len(sys.argv) > 4 else 256)
        if not png:
            sys.exit(1)
        open(sys.argv[3], "wb").write(png)
        sys.exit(0)
    a = Apk(sys.argv[1])
    print(json.dumps(a.info(), ensure_ascii=False, indent=1))
    if len(sys.argv) > 2:
        png = a.icone_png(256)
        if png:
            open(sys.argv[2], "wb").write(png)
            print("ícone:", sys.argv[2])
        else:
            print("sem ícone")
