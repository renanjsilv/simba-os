"""Portuguese text as it is spoken, for the voices that can't read numbers by themselves.

  falado("Custa R$ 12,50") -> ["Custa", "", "doze reais e cinquenta centavos"]

One item per word of the text (split at spaces), so the caption on the screen stays in sync.
"""
import re

UNI = ("zero um dois três quatro cinco seis sete oito nove dez onze doze treze quatorze quinze "
       "dezesseis dezessete dezoito dezenove").split()
DEZ = "_ _ vinte trinta quarenta cinquenta sessenta setenta oitenta noventa".split()
CEM = ("_ cento duzentos trezentos quatrocentos quinhentos seiscentos setecentos oitocentos "
       "novecentos").split()
MESES = "janeiro fevereiro março abril maio junho julho agosto setembro outubro novembro dezembro".split()
ORD = ("_ primeiro segundo terceiro quarto quinto sexto sétimo oitavo nono").split()
ORD_DEZ = ("_ décimo vigésimo trigésimo quadragésimo quinquagésimo sexagésimo septuagésimo "
           "octogésimo nonagésimo").split()
# unit: (one, many, feminine)
UNIDADES = {"%": ("por cento", "por cento", 0), "°C": ("grau", "graus", 0), "ºC": ("grau", "graus", 0),
            "°": ("grau", "graus", 0), "km": ("quilômetro", "quilômetros", 0), "m": ("metro", "metros", 0),
            "cm": ("centímetro", "centímetros", 0), "mm": ("milímetro", "milímetros", 0),
            "kg": ("quilo", "quilos", 0), "g": ("grama", "gramas", 0), "mg": ("miligrama", "miligramas", 0),
            "ml": ("mililitro", "mililitros", 0), "L": ("litro", "litros", 0), "l": ("litro", "litros", 0),
            "KB": ("quilobyte", "quilobytes", 0), "MB": ("megabyte", "megabytes", 0),
            "GB": ("gigabyte", "gigabytes", 0), "TB": ("terabyte", "terabytes", 0),
            "h": ("hora", "horas", 1), "min": ("minuto", "minutos", 0), "s": ("segundo", "segundos", 0),
            "ms": ("milissegundo", "milissegundos", 0), "km/h": ("quilômetro por hora", "quilômetros por hora", 0),
            "Mbps": ("megabit por segundo", "megabits por segundo", 0), "GHz": ("gigahertz", "gigahertz", 0),
            "Hz": ("hertz", "hertz", 0), "x": ("vez", "vezes", 1)}
MOEDAS = {"R$": ("real", "reais", 0), "US$": ("dólar", "dólares", 0), "$": ("dólar", "dólares", 0),
          "€": ("euro", "euros", 0), "£": ("libra", "libras", 1)}
CHEIAS = {"Sr.": "senhor", "Sra.": "senhora", "Dr.": "doutor", "Dra.": "doutora", "etc.": "etcétera.",
          "ex.:": "exemplo:", "nº": "número", "n.º": "número", "&": "e", "+": "mais", "=": "igual a",
          "vs": "versus", "vs.": "versus", "-": ",", "–": ",", "—": ",", "•": "", "|": ",", "/": "ou",
          "→": ",", "*": ""}
# feminine words that don't end in -a(s), and masculine ones that do
FEM = {"vez", "vezes", "noite", "noites", "mãe", "mães", "mulher", "mulheres", "pessoas", "opções", "opção",
       "sessão", "sessões", "reunião", "reuniões", "versão", "versões", "atualização", "atualizações",
       "notificação", "notificações", "ligação", "ligações", "configurações", "partes", "parte", "cidades",
       "cidade", "fotos", "foto", "redes", "rede", "chaves", "chave", "atividades", "mensagens", "mensagem",
       "imagens", "imagem", "viagens", "viagem", "páginas", "ações", "ação", "informações", "gerações", "aves"}
MASC = {"dia", "dias", "programa", "programas", "problema", "problemas", "sistema", "sistemas", "mapa", "mapas",
        "tema", "temas", "planeta", "planetas", "grama", "gramas", "quilograma", "quilogramas", "miligramas",
        "idiomas", "idioma", "telefonema", "telefonemas", "cinema", "cinemas", "artista", "artistas", "clima",
        "pijamas", "a", "para", "na", "nas", "da", "das", "às", "as", "já", "contra", "ainda", "agora", "era",
        "mas", "cada", "nada", "uma", "pela"}


def feminino(s):
    """um, dois, duzentos... -> uma, duas, duzentas"""
    s = re.sub(r"\bum\b(?! mil)", "uma", s)
    return re.sub(r"(duz|trez|quatroc|quinh|seisc|setec|oitoc|novec)entos\b", r"\1entas", re.sub(r"\bdois\b(?! [mbt]r?ilh)", "duas", s))


def _ate999(n):
    if n == 100:
        return "cem"
    p = []
    if n >= 100:
        p.append(CEM[n // 100])
        n %= 100
    if n >= 20:
        p.append(DEZ[n // 10])
        n %= 10
        if n:
            p.append(UNI[n])
    elif n or not p:
        p.append(UNI[n])
    return " e ".join(p)


def inteiro(n):
    if n < 1000:
        return _ate999(n)
    grupos, r = [], []
    while n:
        grupos.append(n % 1000)
        n //= 1000
    if len(grupos) > 5:
        return ""
    for i in range(len(grupos) - 1, -1, -1):
        g = grupos[i]
        if not g:
            continue
        nome = ("", "mil", ("milhão", "milhões"), ("bilhão", "bilhões"), ("trilhão", "trilhões"))[i]
        t = _ate999(g) if i != 1 or g > 1 else ""
        if nome:
            t = (t + " " + (nome if isinstance(nome, str) else nome[g > 1])).strip()
        r.append((t, g))
    s = r[0][0]
    for k, (t, g) in enumerate(r[1:], 1):
        s += (" e " if k == len(r) - 1 and (g < 100 or g % 100 == 0) else ", " if len(r) > 2 else " ") + t
    return s


def _valor(s):
    """"1.234,5" / "3.5" -> ("1234", "5")"""
    if re.fullmatch(r"\d{1,3}(\.\d{3})+(,\d+)?", s):
        s = s.replace(".", "")
    a, _, b = s.replace(",", ".").partition(".")
    return a, b


def numero(s, fem=False):
    a, b = _valor(s)
    if len(a) > 1 and a[0] == "0" or len(a) > 15:   # codes and phone numbers: digit by digit
        return " ".join(UNI[int(c)] for c in a + b)
    r = inteiro(int(a))
    if b:
        zeros = len(b) - len(b.lstrip("0"))
        r += " vírgula " + " ".join(["zero"] * zeros + ([inteiro(int(b))] if b.strip("0") else []))
    return feminino(r) if fem else r


def ordinal(n, fem):
    if not 0 < n < 100:
        return numero(str(n))
    p = [ORD_DEZ[n // 10]] if n >= 10 else []
    if n % 10:
        p.append(ORD[n % 10])
    return " ".join(x[:-1] + "a" if fem else x for x in p)


def dinheiro(s, moeda):
    um, mais, fem = MOEDAS[moeda]
    a, b = _valor(s)
    n, r = int(a), ""
    if n or not b.strip("0"):
        r = numero(a, fem)
        r += " de " if re.search(r"(lhão|lhões)$", r) else " "
        r += um if n == 1 else mais
    c = int((b + "0")[:2]) if b else 0
    if c:
        r += (" e " if r else "") + inteiro(c) + (" centavo" if c == 1 else " centavos")
    return r


NUM = r"\d+(?:[.,]\d+)*"
GRANDES = {"mil", "milhão", "milhões", "bilhão", "bilhões", "trilhão", "trilhões"}


def _palavra(w, antes, depois):
    """One word, with the ones around it; None = the next word already says it."""
    if w in CHEIAS:
        return CHEIAS[w]
    if w in MOEDAS and re.match(NUM, depois):
        return ""
    m = re.fullmatch(r"([\"“'(\[]*)(.*?)([\"”')\],.;:!?…]*)", w)
    abre, n, fim = m.groups()
    dep = re.sub(r"[^\wÀ-ÿ%°/]+$", "", depois)
    fim = fim.replace(")", ",") if fim == ")" else fim

    def sai(s):
        return s + fim
    if (m := re.fullmatch(r"(R\$|US\$|\$|€|£)(" + NUM + ")", n)) or antes in MOEDAS and re.fullmatch(NUM, n):
        moeda, valor = m.groups() if m else (antes, n)
        if dep in GRANDES:    # "R$ 3 milhões": "três", then "milhões de reais"
            return sai(numero(valor))
        return sai(dinheiro(valor, moeda))
    if m := re.fullmatch(r"(\d{1,2}):(\d{2})(?::\d{2})?h?|(\d{1,2})h(\d{2})(?:min)?", n):
        h, mi = (m[1], m[2]) if m[1] else (m[3], m[4])
        if int(h) < 25 and int(mi) < 60:
            r = feminino(inteiro(int(h)))
            return sai(r + (" horas" if int(h) != 1 else " hora") if mi == "00" else
                       r + " e " + ("meia" if mi == "30" and int(h) < 13 else inteiro(int(mi))))
    if m := re.fullmatch(r"(\d{1,2})/(\d{1,2})(?:/(\d{4}|\d{2}))?", n):
        d, mes = int(m[1]), int(m[2])
        if 0 < d < 32 and 0 < mes < 13 and (m[3] or d > 12 or mes > 9 or antes.lower() in ("dia", "em", "até", "de")):
            ano = m[3] and (m[3] if len(m[3]) == 4 else "20" + m[3])
            return sai(("primeiro" if d == 1 else inteiro(d)) + " de " + MESES[mes - 1]
                       + (" de " + inteiro(int(ano)) if ano else ""))
        return sai(f"{inteiro(d)} barra {inteiro(mes)}" + (" barra " + numero(m[3]) if m[3] else ""))
    if m := re.fullmatch(r"(\d{1,2})([ºª°])", n):
        if m[2] != "°":
            return sai(ordinal(int(m[1]), m[2] == "ª"))
    if m := re.fullmatch(r"([-−+]?)(" + NUM + r")([%°ºA-Za-z/]*)", n):
        sinal, valor, un = m.groups()
        sinal = {"-": "menos ", "−": "menos ", "+": "mais "}.get(sinal, "")
        so = un or (dep if dep in UNIDADES and dep != "x" else "")
        if so in UNIDADES:
            um, mais, fem = UNIDADES[so]
            r = sinal + numero(valor, fem)
            return sai(r + " " + (um if valor in ("1", "0", "-1") else mais)) if un else r
        if not un:
            if valor.count(".") > 1 and not re.fullmatch(r"\d{1,3}(\.\d{3})+", valor):   # version, IP
                return sai(sinal + " ponto ".join(numero(x) for x in valor.split(".")))
            fem = dep.lower() in FEM or dep.lower() not in MASC and re.search(r"[aã]s?$", dep.lower()) is not None
            return sai(sinal + numero(valor, fem))
        return sai(sinal + numero(valor) + " " + (" ".join(un) if un.isupper() and len(un) < 4 else un))
    if n in UNIDADES and re.search(NUM + r"$", antes):   # "10 km": the number was the word before
        um, mais, _ = UNIDADES[n]
        return sai(um if antes in ("1", "0") else mais)
    if n in GRANDES and len(antes) and re.fullmatch(NUM, antes):
        return None
    if re.search(r"https?://|www\.", n):
        return sai(re.sub(r"https?://|www\.|/$", "", n).split("/")[0].replace(".", " ponto "))
    if re.fullmatch(r"[\w-]+(\.[\w-]+)+", n) and not re.search(r"\d", n):
        return sai(n.replace(".", " ponto "))
    if re.search(r"\d", n):                         # "MP3", "F10": letters and numbers apart
        return sai(re.sub(r"\d+", lambda m: " " + numero(m[0]) + " ", n.replace("-", " ")).strip())
    return abre + re.sub(r"[*_`#]+", "", w[len(abre):])


def falado(texto):
    ps = texto.split()
    r = []
    for i, w in enumerate(ps):
        antes, depois = ps[i - 1] if i else "", ps[i + 1] if i + 1 < len(ps) else ""
        s = _palavra(w, antes, depois)
        if s is None:   # milhões: does money come with it?
            s = w
            if i > 1 and ps[i - 2] in MOEDAS:
                lim = re.match(r"(\w+)(.*)", w)
                s = lim[1] + (" de " if lim[1] != "mil" else " ") + MOEDAS[ps[i - 2]][1] + lim[2]
        r.append(" ".join(s.split()))
    return r


if __name__ == "__main__":
    import sys
    print(" ".join(x for x in falado(" ".join(sys.argv[1:])) if x))
