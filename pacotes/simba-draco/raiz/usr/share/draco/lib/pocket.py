"""Natural voice on this computer: Kyutai's Pocket TTS in Portuguese (CC-BY 4.0), converted by
ferramentas/draco-voz/exportar.py. It starts to speak in ~0.15 s and goes on while it is still
making the rest. Uses only what Draco already has: onnxruntime, numpy, tokenizers.

  Pocket().falar(text, voice) -> int16 chunks, 24 kHz      (numbers already in words: extenso.py)

Files: ~/.local/share/draco/models/natural (draco-preparar)
"""
import os, threading

DIR = os.path.expanduser("~/.local/share/draco/models/natural")
RATE = 24000
VOZES = {"rafael": ("Rafael", "masculina"), "lola": ("Lola", "feminina"), "jane": ("Jane", "feminina"),
         "caro_davy": ("Carol", "feminina")}
URL = os.environ.get("DRACO_VOZ_URL") or "https://github.com/renanjsilv/simba-os/releases/download/draco-voz-1/"
ARQUIVOS = {   # name: (size, sha256)
    "corpo.onnx": (86247412, "c59d539bd3c071283554b1e24efe1735775200eca71c3e49ad362428f1bcfab9"),
    "som.onnx": (41282030, "710e43a374ec883d90f011bb5bfab80d923e0c3e022b31da1bea2e551a7d5d23"),
    "letras.npy": (8196224, "a0c3eb09206c12925c3ce297a6265a1a66d1ae7a6b397b06d6fcfda684e6e00d"),
    "letras.json": (247014, "b33e269f7f042a763080d71ba087d74d2f6759674b238a723c028e436b1a25ab"),
    "rafael.npy": (3121280, "afb1bf50c13f701e9a0519f16be031d94dbda76da70587fed4b165dcaf038889"),
    "lola.npy": (2728064, "8a732bb066c4f89c4ee4d33fd09a67be85b00c31553470a0fc8aa1f28a4c7b5b"),
    "jane.npy": (3661952, "e03983f8ea5907c797efe4d001544bbb1932ece9c9a2b64ed6cef2ee3cefe97e"),
    "caro_davy.npy": (2531456, "5232106c9eb8fbf0be16b837112fc6ad69787e6f5a36c9ea9b936d3385341201"),
}


def _falta(nome):
    try:
        return os.path.getsize(os.path.join(DIR, nome)) != ARQUIVOS[nome][0]
    except OSError:
        return True


def pronto(voz="rafael"):
    return voz in VOZES and not any(_falta(n) for n in ARQUIVOS if not n.endswith(".npy") or n in ("letras.npy", voz + ".npy"))


def baixar(andamento=lambda feito, total: None):
    """Download what is missing; a file only gets its name when it is whole and right."""
    import hashlib
    import urllib.request
    os.makedirs(DIR, exist_ok=True)
    faltam = [n for n in ARQUIVOS if _falta(n)]
    total, feito = sum(ARQUIVOS[n][0] for n in faltam), 0
    for nome in faltam:
        parte, conta = os.path.join(DIR, nome + ".parte"), hashlib.sha256()
        with urllib.request.urlopen(URL + nome, timeout=30) as r, open(parte, "wb") as f:
            while b := r.read(1 << 18):
                f.write(b)
                conta.update(b)
                feito += len(b)
                andamento(feito, total)
        if conta.hexdigest() != ARQUIVOS[nome][1]:
            os.unlink(parte)
            raise OSError(f"{nome}: veio diferente do esperado")
        os.replace(parte, os.path.join(DIR, nome))


class Pocket:
    TEMPERATURA = 0.3
    CALADO = 6       # frames: saying "it's over" this early is a mistake (the word wouldn't come out)
    FALANDO = -4.0   # above this, it's over

    def __init__(self, fios=2):
        import numpy as np
        import onnxruntime as rt
        from tokenizers import Tokenizer
        self.np, self.tranca, self.vozes = np, threading.Lock(), {}

        def abrir(nome):
            o = rt.SessionOptions()
            o.intra_op_num_threads, o.inter_op_num_threads = fios, 1
            o.log_severity_level = 3
            return rt.InferenceSession(os.path.join(DIR, nome), o, providers=["CPUExecutionProvider"])
        self.corpo, self.som = abrir("corpo.onnx"), abrir("som.onnx")
        self.vetores = np.load(os.path.join(DIR, "letras.npy")).astype(np.float32)
        self.letras = Tokenizer.from_file(os.path.join(DIR, "letras.json"))
        e = self.som.get_inputs()
        self.vazios = {x.name: np.zeros(x.shape, np.float32) for x in e[3:]}
        self.vazios["antes"] = np.zeros([0] + e[1].shape[1:], np.float32)

    def voz(self, nome):
        if nome not in self.vozes:
            self.vozes[nome] = self.np.load(os.path.join(DIR, nome + ".npy")).astype(self.np.float32)
        return self.vozes[nome]

    def falar(self, texto, voz="rafael", parar=lambda: False):
        np = self.np
        texto = " ".join(texto.translate({ord(c): None for c in "\"“”„«»()[]"}).replace("–", ",").split())
        if not any(c.isalnum() for c in texto):
            return
        texto = texto[0].upper() + texto[1:]
        if texto[-1].isalnum():
            texto += "."
        folga = 5 if len(texto.split()) <= 4 else 3    # frames after the model says it's over
        with self.tranca:
            ids = self.letras.encode(texto).ids
            limite = int((len(ids) / 3 + 2) * 12.5)
            inicio = self.voz(voz)
            n = len(inicio)
            memoria = np.empty((n + len(ids) + 1 + limite,) + inicio.shape[1:], np.float32)
            memoria[:n] = inicio
            entra = self.vetores[ids + [-1]][None]     # the text and "start speaking"
            som, pos, fim, junto, quantos, feitos = dict(self.vazios), 0, None, [], 1, 0
            for passo in range(limite):
                if parar():
                    return
                ruido = np.random.normal(0, self.TEMPERATURA ** 0.5, (1, 32)).astype(np.float32)
                latente, entra, eos, novo = self.corpo.run(None, {"entra": entra, "antes": memoria[:n], "ruido": ruido})
                memoria[n:n + len(novo)] = novo
                n += len(novo)
                if fim is None and passo >= self.CALADO and eos[0][0] > self.FALANDO:
                    fim = passo
                if fim is not None and passo >= fim + folga:
                    break
                junto.append(latente)
                if len(junto) >= quantos:   # few at a time at first (it starts sooner), then more
                    yield self._sonorizar(junto, som, pos)
                    pos += len(junto)
                    feitos, junto = feitos + 1, []
                    quantos = min(1 + feitos, 5)
            if junto:
                yield self._sonorizar(junto, som, pos)

    def _sonorizar(self, junto, som, pos):
        np = self.np
        r = self.som.run(None, {"latentes": np.stack(junto, 1), "pos": np.array([pos * 16]), **som})
        for nome, v in zip(som, r[2:]):
            som[nome] = v
        som["antes"] = r[1]
        return (np.clip(r[0], -1, 1) * 32767).astype(np.int16).tobytes()
