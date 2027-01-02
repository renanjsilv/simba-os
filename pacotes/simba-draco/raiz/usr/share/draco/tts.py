#!/usr/bin/env python3
"""Draco speech server: keeps the voice loaded so replies start instantly.

Voices (VOZ in the settings): "natural:rafael" = on this computer, natural and the quickest
(lib/pocket.py, ~0.1 s); "pt_BR-..." = Piper, on this computer (instant, a bit
robotic, light); "edge:pt-BR-..." = Microsoft's neural voices (natural, free, over the
internet: ~1 s more to start). If the neural voice fails or takes over EDGE_WAIT s,
the local Piper voice (VOZ_LOCAL) speaks instead.

  tts.py serve                      run the server (needs the piper venv python)
  tts.py say [--levels FILE] TEXT   speak TEXT; blocks until it finishes playing
  tts.py say [--levels FILE] --fluxo   speak each line of stdin as it arrives (the AI is
                                    still writing the rest); ends when stdin closes

While speaking, FILE receives "d <total ms>" and then one loudness value (0..1)
per ~1/30 s, in sync with playback; the on-screen orb reads it. It also gets "w <ms>"
when each word (split at spaces) starts: exactly one per word, so the orb lights them as
they're spoken (pauses at commas and periods made the even-paced caption drift).
Killing a `say` client stops its speech immediately (that's how cancel works),
and a new `say` interrupts the previous one.
"""
import array, collections, json, math, os, queue, re, select, socket, subprocess, sys, threading, time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "lib"))

RUN = os.path.join(os.environ.get("XDG_RUNTIME_DIR", "/tmp"), "draco")
SOCK = os.path.join(RUN, "tts.sock")
DATA = os.path.expanduser("~/.local/share/draco")
VOICE = os.path.join(DATA, "voices", "pt_BR-faber-medium.onnx")
CONFIG = os.path.expanduser("~/.config/draco/config.env")


EDGE_WAIT = (2.5, 4.0)  # s for the neural voice to make a sound (1st piece, the others); then the local one speaks
EDGE_RESERVA = 1.5 # s without the neural voice: the local one prepares the same piece meanwhile, just in case
EDGE_FOLGA = 180   # s using only the local voice after the neural one failed: no waiting for nothing in each answer
EDGE_OUTRA = 1.2   # s: it usually takes 1-2 s, but about 1 in 5 requests fails or gets stuck: ask again in parallel
EDGE_VEZES = 3     # requests for the same piece, at most
SAIDA_MS = 70      # from writing the sound to hearing it (measured), so the words don't light up early


def setting(key):
    try:
        for line in open(CONFIG):
            if line.startswith(key + "="):
                return line.split("=", 1)[1].strip().strip("'\"")
    except OSError:
        pass
    return ""


def _lingua():
    import sys as _s
    _s.path.insert(0, os.path.expanduser("/usr/share/simba-apps/idiomas"))
    from simba_i18n import idioma
    l = idioma()
    return "pt" if not l or l.startswith("pt") else l.split("_")[0]


LINGUA = _lingua()
SUF = "" if LINGUA == "pt" else "_" + LINGUA.upper()
# voz padrão de cada idioma quando nada foi escolhido, igual a VOZ_PADRAO de lib/config.py
# (português: Rafael; inglês: neural Andrew), e a Piper que fala quando ela não pode
PADRAO = {"pt": ("natural:rafael", "pt_BR-faber-medium"), "en": ("edge:en-US-AndrewNeural", "en_US-ryan-medium")}.get(LINGUA, ("", ""))


def chosen_voice():
    """(voice: "edge:..." , "natural:..." or None, Piper .onnx path) from the settings of the session
    language (VOZ/VOZ_LOCAL in Portuguese, VOZ_EN/VOZ_LOCAL_EN in English; lib/config.py restarts
    this server). The Piper one speaks when the other can't."""
    voz = setting("VOZ" + SUF) or PADRAO[0] or PADRAO[1]
    melhor = voz if voz.startswith(("edge:", "natural:")) else None
    local = (setting("VOZ_LOCAL" + SUF) or PADRAO[1]) if melhor else voz
    path = os.path.join(DATA, "voices", (local or "") + ".onnx")
    if local and os.path.exists(path):
        return melhor, path
    alt = os.path.join(DATA, "voices", PADRAO[1] + ".onnx")
    return melhor, alt if os.path.exists(alt) else VOICE
PYTHON = os.path.join(DATA, "venv", "bin", "python")


def loudness(raw):
    s = array.array("h", raw)
    if not s:
        return 0.0
    rms = math.sqrt(sum(x * x for x in s) / len(s)) / 32768.0
    db = 20 * math.log10(max(rms, 1e-6))
    return min(max((db + 52) / 36, 0.0), 1.0)


class Reserva:
    """The Piper voice, loaded only when it is needed."""

    def __init__(self, path):
        self.path, self.voz, self.tranca = path, None, threading.Lock()

    def synthesize(self, text):
        with self.tranca:
            if not self.voz:
                from piper import PiperVoice
                self.voz = PiperVoice.load(self.path)
        return self.voz.synthesize(text)


def abrir_natural(nome):
    """The natural voice, or None (files missing, too old a computer...): Piper speaks."""
    try:
        import pocket
        if not pocket.pronto(nome):
            return None
        p = pocket.Pocket(fios=min(max((os.cpu_count() or 2) // 2, 1), 3))
        p.nome = nome
        for _ in p.falar("Oi.", nome):   # the very first one is slower: get it over with
            pass
        return p
    except Exception as e:
        print("voz natural:", e, file=sys.stderr)
        return None


def serve():

    os.makedirs(RUN, exist_ok=True)
    # Only one server: two clients starting at once used to leave two running.
    lockf = open(os.path.join(RUN, "tts.lock"), "w")
    try:
        import fcntl
        fcntl.flock(lockf, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        sys.exit(0)
    melhor, piper_path = chosen_voice()
    tipo, _, nome = (melhor or "").partition(":")
    voice = (nome if tipo == "edge" else None, Reserva(piper_path), abrir_natural(nome) if tipo == "natural" else None)
    if not voice[0] and not voice[2]:
        next(iter(voice[1].synthesize("Oi.")), None)
    try:
        os.unlink(SOCK)
    except FileNotFoundError:
        pass
    srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    srv.bind(SOCK)
    srv.listen(4)

    lock = threading.Lock()
    current = {"stop": None}
    # Ocioso por DRACO_TTS_OCIOSO minutos (padrão 20, como o draco-stt; 0 = residente):
    # sai e devolve a memória (~140 MB). O próximo `say` sobe o servidor de novo (~1 s).
    ocioso_min = float(setting("DRACO_TTS_OCIOSO") or os.environ.get("DRACO_TTS_OCIOSO", "20") or 0)
    estado = {"ativos": 0, "ultimo": time.monotonic()}

    def handle(conn):
        with lock:
            estado["ativos"] += 1
        try:
            _handle(conn)
        finally:
            with lock:
                estado["ativos"] -= 1
                estado["ultimo"] = time.monotonic()

    def _handle(conn):
        stop = threading.Event()
        with lock:
            if current["stop"]:
                current["stop"].set()
            current["stop"] = stop
        try:
            entrada = conn.makefile()
            req = json.loads(entrada.readline() or "{}")
            textos = queue.Queue()
            if req.get("fluxo"):
                def receber():
                    try:
                        for l in entrada:
                            m = json.loads(l)
                            if m.get("fim"):
                                break
                            textos.put(m.get("text", ""))
                    except (OSError, ValueError):
                        pass
                    textos.put(None)
                threading.Thread(target=receber, daemon=True).start()
            else:
                textos.put(req.get("text", ""))
                textos.put(None)
            speak(voice, textos, req.get("levels"), conn, stop)
            conn.sendall(b"ok\n")
        except (OSError, ValueError):
            pass
        finally:
            conn.close()

    srv.settimeout(30)
    while True:
        try:
            conn, _ = srv.accept()
        except socket.timeout:
            with lock:
                parado = estado["ativos"] == 0 and time.monotonic() - estado["ultimo"] > ocioso_min * 60
            if ocioso_min > 0 and parado:
                try:
                    os.unlink(SOCK)
                except OSError:
                    pass
                return
            continue
        conn.settimeout(None)
        with lock:
            estado["ultimo"] = time.monotonic()
        threading.Thread(target=handle, args=(conn,), daemon=True).start()


CHAR_MS = {"piper": 62, "edge": 110, "natural": 58}  # ms of audio per character of text, roughly (measured)


class Marcas:
    """When each word of `text` (split at spaces, like the orb does) starts, from the voice's own
    word events, which split differently ("15h45", "R$ 10"): always one mark per word."""

    def __init__(self, text):
        self.text, self.pos, self.feitas = text, 0, 0
        self.inicios = [m.start() for m in re.finditer(r"\S+", text)]

    def palavra(self, dita, ms):
        """The voice started saying `dita` at `ms`: marks for the words that begin up to there."""
        i = self.text.find(dita, self.pos)
        if i < 0:
            return []
        self.pos = i + len(dita)
        n = sum(1 for x in self.inicios if x < self.pos)
        r = [("w", ms)] * (n - self.feitas)
        self.feitas = max(self.feitas, n)
        return r

    def resto(self, ms):
        r = [("w", ms)] * (len(self.inicios) - self.feitas)
        self.feitas = len(self.inicios)
        return r

    def como_dito(self, ditas):
        """The voice says other words ("42%" -> "quarenta e dois por cento"; extenso.py): `ditas` has
        one item for each word of the text, and the marks go where those are spoken."""
        self.inicios, self.text = [], ""
        for d in ditas:
            self.inicios.append(len(self.text))
            self.text += d + " " if d else ""
        self.inicios = [min(i, max(len(self.text) - 1, 0)) for i in self.inicios]
        return self

    def ja(self, raw, rate, previsto):
        """Still generating: the marks of the words that are surely in the sound made so far."""
        antes, self.feitas = self.feitas, 0
        ate = len(raw) * 500 / rate - 250
        r = [m for m in self.parelhas(raw, rate, max(previsto, ate + 250))[antes:] if m[1] <= max(ate, 0)]
        self.feitas = antes + len(r)
        return r

    def parelhas(self, raw, rate, total=None):
        """No word events (Piper): spread by length, holding on to the pauses heard in the sound
        (each comma, period... goes with the silence nearest to where it should be)."""
        self.feitas = len(self.inicios)
        total, tam = total or len(raw) * 500 / rate, max(len(self.text.rstrip()), 1)
        pausas, ini = [], None
        for i, mudo in enumerate(mudos(raw, rate) + [False]):
            if mudo and ini is None:
                ini = i
            elif not mudo and ini is not None:
                if i - ini >= 6:
                    pausas.append((ini * 10, i * 10))
                ini = None
        # (character, ms when the voice stops there, ms when it goes on)
        pontos = [(0, 0, 0)]
        for m in re.finditer(r"[,;:.!?…—]+\s+(?=\S)", self.text):
            c0, _, t0 = pontos[-1]
            previsto = t0 + (total - t0) * (m.start() - c0) / max(tam - c0, 1)
            perto = [p for p in pausas if p[0] > t0 and abs(p[0] - previsto) < 200 + 0.25 * (previsto - t0)]
            if perto:
                a, b = min(perto, key=lambda p: abs(p[0] - previsto))
                pontos.append((m.end(), a, b))
        pontos.append((tam, total, total))
        r = []
        for x in self.inicios:
            k = max(i for i, p in enumerate(pontos[:-1]) if p[0] <= x)
            (c0, _, t0), (c1, t1, _) = pontos[k], pontos[k + 1]
            r.append(("w", round(t0 + (t1 - t0) * (x - c0) / max(c1 - c0, 1))))
        return r


def mudos(raw, rate, chao=200):
    """For each 10 ms of the sound: is it silence (never louder than `chao`)?"""
    import numpy as np
    q = rate // 100
    a = np.frombuffer(raw[:len(raw) // (2 * q) * 2 * q], dtype=np.int16).reshape(-1, q)
    return (np.abs(a.astype(np.int32)).max(axis=1) < chao).tolist()


class Aparador:
    """Takes out the silence the voices leave around each piece (~0.1 s before, ~0.8 s after):
    `pausa` ms stay at the end. `cortado` = ms taken from the start (the word marks move by it)."""

    def __init__(self, rate, text, chao=200):
        self.chao = chao   # before the first word, a breath (natural voice) also counts as silence
        fim = text.rstrip("\"”»')] ")[-1:]
        self.rate, self.pausa = rate, 130 if fim == "," else 220 if fim in ";:" else 380
        self.resto = self.preso = b""
        self.comecou, self.cortado = False, 0

    def mais(self, raw):
        self.resto += raw
        q = self.rate // 100 * 2
        n = len(self.resto) // q * q
        bloco, self.resto = self.resto[:n], self.resto[n:]
        sai = []
        for i, mudo in enumerate(mudos(bloco, self.rate, 200 if self.comecou else self.chao)):
            p = bloco[i * q:(i + 1) * q]
            if mudo:
                self.preso += p
                continue
            if not self.comecou:   # 30 ms stay: a soft first consonant is almost silence
                self.comecou = True
                fica = self.preso[-(3 if self.chao == 200 else 6) * q:]
                self.cortado = (len(self.preso) - len(fica)) // q * 10
                self.preso = fica
            sai += [self.preso, p]
            self.preso = b""
        return b"".join(sai)

    def fim(self):
        return self.preso[:self.rate // 100 * 2 * (self.pausa // 10)] if self.comecou else b""


def pedacos(text, primeiro, inteiras=False):
    """The pieces to synthesize: one per sentence, and long ones stop at a comma (short pieces are
    ready sooner, and the next ones are made while they play); the first piece of the answer is the
    shortest, but lasts enough to cover the wait for the second. Splits only at spaces: the words
    stay the same. `inteiras`: the voice speaks while it generates, so the first piece needn't be short."""
    r = []
    primeiro = primeiro and not inteiras
    for f in re.split(r"(?<=[^\s.]{3}[.!?…])\s+", text.strip()):
        while len(f) > (60 if primeiro and not r else 110):
            cortes = [m for m in re.finditer(r"[,;:]\s+", f) if m.start() >= 25 and len(f) - m.end() >= 20]
            if not cortes:
                break
            perto = [m for m in cortes if m.start() <= 100]
            m = cortes[0] if not perto or (primeiro and not r) else perto[-1]
            r.append(f[:m.start() + 1])
            f = f[m.end():]
        if r and len(r[-1]) < 12 and len(r[-1]) + len(f) < 60:   # "Pronto!": not worth a request of its own
            r[-1] += " " + f
        else:
            r.append(f)
    return [p for p in r if p.strip()]


def reamostrar(raw, de, para):
    if de == para:
        return raw
    import numpy as np
    a = np.frombuffer(raw, dtype=np.int16)
    n = int(len(a) * para / de)
    return np.interp(np.arange(n) * de / para, np.arange(len(a)), a).astype(np.int16).tobytes()


class Linhas:
    """Connections to the neural voice, opened before there is anything to say (connecting takes
    ~0.5 s) and used again for the next sentences. Everything runs in one asyncio thread."""
    IDADE = 40   # s: older than this, open a new one

    def __init__(self):
        import asyncio
        self.loop, self.livres, self.abrindo, self.sessao = asyncio.new_event_loop(), [], 0, None
        threading.Thread(target=self.loop.run_forever, daemon=True).start()

    async def _ligar(self):
        import aiohttp
        import edge_tts.communicate as c
        if not self.sessao or self.sessao.closed:
            self.sessao = aiohttp.ClientSession(trust_env=True)
        ws = await self.sessao.ws_connect(
            f"{c.WSS_URL}&ConnectionId={c.connect_id()}&Sec-MS-GEC={c.DRM.generate_sec_ms_gec()}"
            f"&Sec-MS-GEC-Version={c.SEC_MS_GEC_VERSION}",
            compress=15, headers=c.DRM.headers_with_muid(c.WSS_HEADERS), ssl=c._SSL_CTX)
        await ws.send_str(
            f"X-Timestamp:{c.date_to_string()}\r\nContent-Type:application/json; charset=utf-8\r\n"
            "Path:speech.config\r\n\r\n"
            '{"context":{"synthesis":{"audio":{"metadataoptions":{"sentenceBoundaryEnabled":"false",'
            '"wordBoundaryEnabled":"true"},"outputFormat":"audio-24khz-48kbitrate-mono-mp3"}}}}\r\n')
        return ws

    def preparar(self, n=2):
        """Have `n` connections ready soon; never blocks."""
        import asyncio

        async def mais():
            await self._limpar()
            faltam = n - len(self.livres) - self.abrindo
            for _ in range(max(faltam, 0)):
                self.abrindo += 1
                try:
                    self.livres.append((time.monotonic(), await asyncio.wait_for(self._ligar(), 6)))
                except Exception:   # offline...: edge_stream finds out by itself
                    return
                finally:
                    self.abrindo -= 1
            self.loop.call_later(self.IDADE + 1, lambda: asyncio.ensure_future(self._limpar()))
        asyncio.run_coroutine_threadsafe(mais(), self.loop)

    async def _limpar(self):
        velhas = [x for x in self.livres if x[1].closed or time.monotonic() - x[0] > self.IDADE]
        self.livres = [x for x in self.livres if x not in velhas]
        for _, ws in velhas:
            await ws.close()

    async def falar(self, name, text, halt):
        """Same items as edge_tts's stream(), over a ready connection."""
        import html
        import aiohttp
        import edge_tts
        import edge_tts.communicate as c
        await self._limpar()
        nasceu, ws = self.livres.pop() if self.livres else (time.monotonic(), await self._ligar())
        inteira = False
        try:
            com = edge_tts.Communicate(text, name, boundary="WordBoundary")
            parte = next(iter(com.texts))
            await ws.send_str(c.ssml_headers_plus_data(c.connect_id(), c.date_to_string(),
                                                       c.mkssml(com.tts_config, parte)))
            async for m in ws:
                if halt.is_set():
                    return
                if m.type == aiohttp.WSMsgType.BINARY:
                    som = m.data[2 + int.from_bytes(m.data[:2], "big"):]
                    if som:
                        yield {"type": "audio", "data": som}
                elif m.type == aiohttp.WSMsgType.TEXT:
                    cab, _, corpo = m.data.partition("\r\n\r\n")
                    if "Path:turn.end" in cab:
                        inteira = True
                        return
                    if "Path:audio.metadata" in cab:
                        for d in json.loads(corpo)["Metadata"]:
                            if d.get("Type") == "WordBoundary":
                                yield {"type": "WordBoundary", "offset": d["Data"]["Offset"],
                                       "text": html.unescape(d["Data"]["text"]["Text"])}
                else:
                    return
        finally:
            if inteira and not ws.closed:
                self.livres.append((nasceu, ws))
            else:
                await ws.close()


LINHAS = []   # the Linhas of this server, made on first use


def linhas():
    if not LINHAS:
        LINHAS.append(Linhas())
    return LINHAS[0]


def edge_stream(name, text, out, halt):
    """Microsoft neural voice -> 24 kHz PCM chunks into `out` (None at the end)."""
    import asyncio
    import edge_tts
    dec = subprocess.Popen(["ffmpeg", "-nostdin", "-loglevel", "error", "-probesize", "32", "-analyzeduration", "0",
                            "-fflags", "nobuffer", "-f", "mp3", "-i", "pipe:0",
                            "-f", "s16le", "-ac", "1", "-ar", "24000", "pipe:1"],
                           stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)

    def read():
        while True:
            b = dec.stdout.read(4800)  # 0.1 s
            if not b:
                break
            out.put((b, 24000))
    reader = threading.Thread(target=read, daemon=True)
    reader.start()

    async def feed():
        veio = False
        try:
            async for ch in linhas().falar(name, text, halt):
                veio = True
                usar(ch)
        except Exception:   # refused, or another edge_tts version: its own way, slower
            if veio:
                raise
        if not veio and not halt.is_set():
            async for ch in edge_tts.Communicate(text, name, boundary="WordBoundary").stream():
                if halt.is_set():
                    break
                usar(ch)

    def usar(ch):
        if ch["type"] == "audio":
            dec.stdin.write(ch["data"])
            dec.stdin.flush()
        elif ch["type"] == "WordBoundary":
            for m in marcas.palavra(ch["text"], round(ch["offset"] / 1e4)):  # 100 ns ticks -> ms
                out.put(m)
    marcas = Marcas(text)
    try:
        asyncio.run_coroutine_threadsafe(asyncio.wait_for(feed(), 60), linhas().loop).result()
    except Exception:
        pass
    finally:
        try:
            dec.stdin.close()
        except OSError:
            pass
        if halt.is_set():
            dec.kill()
        reader.join()
        dec.wait()
        out.put(None)


SEM_EDGE = [0.0]   # until when the neural voice is left aside


def speak(voice, textos, levels_path, conn, stop):
    """Play while synthesizing: `textos` (queue, None at the end) brings the pieces of the answer
    as the AI writes them; each one is synthesized while the previous plays, and silence fills
    any gap, so the sound never stalls or skips. The orb gets an estimated duration ("d"),
    corrected as the pieces come."""
    halt = threading.Event()

    def cancelled():
        if stop.is_set() or halt.is_set():
            return True
        r, _, _ = select.select([conn], [], [], 0)
        try:
            return bool(r) and conn.recv(1, socket.MSG_PEEK) == b""  # client went away
        except OSError:
            return True

    pieces = queue.Queue()
    edge, piper, natural = voice
    engine = ["natural" if natural else "edge" if edge and time.monotonic() > SEM_EDGE[0] else "piper"]
    if engine[0] == "edge":
        linhas().preparar(2)   # the AI is still thinking: be connected when its first sentence comes
    jobs = queue.Queue(maxsize=3)   # sentences being synthesized ahead, in order

    def parar():
        return halt.is_set() or stop.is_set()

    def guardar(job):
        while not parar():
            try:
                return jobs.put(job, timeout=0.5)
            except queue.Full:
                pass

    def pedir(text):
        got, h = queue.Queue(), threading.Event()
        threading.Thread(target=edge_stream, args=(edge, text, got, h), daemon=True).start()
        return got, h, []

    def adiantar():
        primeiro = True
        while (inteiro := textos.get()) is not None and not parar():
            for text in pedacos(inteiro, primeiro, engine[0] == "natural"):
                vezes, primeiro = 2 if primeiro else 1, False   # the person is waiting for the first one
                achado = queue.Queue()
                if engine[0] == "edge":   # the retries happen here, while the previous pieces play
                    threading.Thread(target=lambda *a: achado.put(quem_responde(*a)), daemon=True,
                                     args=(text, [pedir(text) for _ in range(vezes)], EDGE_WAIT[vezes == 1])).start()
                guardar((text, achado))
        guardar(None)

    def quem_responde(text, pedidos, limite):
        """The request that makes a sound first, with that sound; None = none in time."""
        vivos, t0, certo = list(pedidos), time.monotonic(), None
        try:
            certo = esperar_som(text, pedidos, vivos, t0, limite)
            return certo
        finally:
            for p in pedidos:
                if not certo or p is not certo[0]:
                    p[1].set()

    def esperar_som(text, pedidos, vivos, t0, limite):
        while not parar() and time.monotonic() - t0 < limite:
            for p in list(vivos):
                try:
                    item = p[0].get_nowait()
                except queue.Empty:
                    continue
                if item is None:
                    vivos.remove(p)
                elif item[0] == "w":   # word timings may come before the sound
                    p[2].append(item)
                else:
                    return p, item
            if len(pedidos) < EDGE_VEZES and (not vivos or time.monotonic() - t0 > EDGE_OUTRA * len(pedidos)):
                pedidos.append(pedir(text))
                vivos.append(pedidos[-1])
            elif not vivos:
                return None
            time.sleep(0.005)
        return None

    def por_edge(text, espera):
        """False = no sound in time (offline, too slow): use the local voice."""
        try:
            achado = espera.get(timeout=EDGE_RESERVA)
        except queue.Empty:
            reserva[text] = sintetizar(text)
            achado = espera.get()
        if not achado:
            if not parar():
                SEM_EDGE[0] = time.monotonic() + EDGE_FOLGA
            return parar()
        (got, h, marcas), item = achado
        try:
            ap, n, feitas = Aparador(24000, text), 0, 0
            pieces.put(("frase", text))
            while item is not None and not parar():
                if item[0] == "w":
                    marcas.append(item)
                elif som := ap.mais(item[0]):
                    pieces.put((som, 24000))
                    n += len(som)
                if ap.comecou:
                    for _, ms in marcas:
                        pieces.put(("w", max(ms - ap.cortado, 0)))
                    feitas += len(marcas)
                    marcas.clear()
                try:
                    item = got.get(timeout=15)
                except queue.Empty:
                    item = None
            for _ in range(len(text.split()) - feitas):
                pieces.put(("w", n * 500 // 24000))
            if fim := ap.fim():
                pieces.put((fim, 24000))
            return True
        finally:
            h.set()

    reserva = {}

    def sintetizar(text):
        audio, rate = b"", 22050
        for chunk in piper.synthesize(text):
            if parar():
                break
            audio, rate = audio + chunk.audio_int16_bytes, chunk.sample_rate
        return audio, rate

    def por_piper(text):
        audio, rate = reserva.pop(text, None) or sintetizar(text)
        if parar():
            return
        ap = Aparador(rate, text)
        if audio := ap.mais(audio):
            pieces.put(("frase", text))
            for w in Marcas(text).parelhas(audio, rate):
                pieces.put(w)
            pieces.put((audio + ap.fim(), rate))

    def por_natural(text):
        """Speaks while it generates. False = it failed: the other voice says it."""
        from extenso import falado
        ditas = falado(text)
        dito, marcas = " ".join(d for d in ditas if d), Marcas(text).como_dito(ditas)
        ap, raw, t0, feito, guardado = Aparador(24000, text, 900), b"", time.monotonic(), 0, []
        sai = guardado.append
        previsto = len(dito) * CHAR_MS["natural"]
        sai(("frase", text))
        try:
            for som in natural.falar(dito, natural.nome, parar):
                feito += len(som) * 500 / 24000
                if som := ap.mais(som):
                    raw += som
                    for m in marcas.ja(raw, 24000, previsto):
                        sai(m)
                    sai((som, 24000))
                # Weak or busy computer: hold on to just enough sound for it not to run out midway
                ritmo = feito / max((time.monotonic() - t0) * 1000, 1)
                if guardado and raw and feito >= max(previsto, feito) * (1 - 0.85 * ritmo):
                    for g in guardado:
                        pieces.put(g)
                    guardado, sai = [], pieces.put
        except Exception as e:
            print("voz natural:", e, file=sys.stderr)
            return bool(raw)
        if parar() or not raw:
            return parar() or not re.search(r"\w", dito)
        feitas = marcas.feitas
        for m in guardado + marcas.parelhas(raw, 24000)[feitas:] + [(ap.fim(), 24000)]:
            pieces.put(m)
        return True

    def proximo():
        while not parar():
            try:
                return jobs.get(timeout=0.5)
            except queue.Empty:
                pass
        return None

    def produce():
        try:
            while (job := proximo()) is not None and not parar():
                if engine[0] == "edge" and por_edge(*job) or engine[0] == "natural" and por_natural(job[0]):
                    continue
                engine[0] = "piper"   # and stays: a second try would only add another wait
                por_piper(job[0])
        finally:
            pieces.put(None)
    threading.Thread(target=adiantar, daemon=True).start()
    threading.Thread(target=produce, daemon=True).start()

    first, guardados = None, []
    while not (first and isinstance(first[0], bytes)):
        try:
            first = pieces.get(timeout=0.1)   # nothing to say yet: still notice a cancel
        except queue.Empty:
            if cancelled():
                break
            continue
        if first is None:
            return
        guardados.append(first)
    if not first or not isinstance(first[0], bytes) or cancelled():
        halt.set()
        textos.put(None)
        return
    rate = first[1]

    out = open(levels_path, "w", buffering=1) if levels_path else None
    if out:
        frase = next((g[1] for g in guardados if g[0] == "frase"), "")
        out.write(f"d {len(frase) * CHAR_MS[engine[0]]}\n")  # starts the orb's clock

    play = subprocess.Popen(
        ["pw-play", "--raw", "--rate", str(rate), "--channels", "1", "--format", "s16", "-"],
        stdin=subprocess.PIPE, stderr=subprocess.DEVNULL)
    step = (rate // 30) * 2
    lead = 0.08  # keep pw-play slightly ahead so levels match what you hear
    start = time.monotonic()
    sent = 0  # bytes played so far, silence included
    buf, done = b"", False
    # Word marks count only the voice's own sound: a silence that had to be put in the middle
    # (slow network, AI still writing) pushes the words after it, exactly as it pushes the sound.
    voz_veio = voz_foi = base = 0      # bytes of voice: received, played, before the current sentence
    marcas = collections.deque()       # when each word starts, in bytes of voice

    def chegou(item):
        nonlocal buf, done, voz_veio, base
        if item is None:
            done = True
        elif item[0] == "frase":
            base = voz_veio
        elif item[0] == "w":
            marcas.append(base + item[1] * rate // 1000 * 2)
        else:
            som = reamostrar(item[0], item[1], rate)
            buf += som
            voz_veio += len(som)

    for g in guardados:
        chegou(g)
    try:
        while buf or not done:
            while not done:   # everything that is ready: the marks must be here before their sound
                try:
                    chegou(pieces.get_nowait())
                except queue.Empty:
                    break
            if not buf and done:
                break
            if len(buf) < step and not done:   # almost there? a moment more, instead of a hole in a word
                try:
                    chegou(pieces.get(timeout=0.02))
                    continue
                except queue.Empty:
                    pass
            if cancelled():
                halt.set()
                play.kill()
                play.wait()
                return
            piece, buf = buf[:step], buf[step:]
            if out:
                while marcas and marcas[0] < voz_foi + len(piece):   # words that start in this piece
                    out.write(f"w {(sent + max(marcas.popleft() - voz_foi, 0)) * 500 // rate + SAIDA_MS}\n")
            voz_foi += len(piece)
            if len(piece) < step:   # nothing more to play yet: silence keeps the clock
                piece += b"\0" * (step - len(piece))
            play.stdin.write(piece)
            play.stdin.flush()
            sent += len(piece)
            if out:
                out.write(f"{loudness(piece):.3f}\n")
            ahead = start + sent / 2 / rate - lead - time.monotonic()
            if ahead > 0:
                time.sleep(ahead)
        play.stdin.close()
        while play.poll() is None:
            if cancelled():
                play.kill()
                play.wait()
                return
            time.sleep(0.03)
    except BrokenPipeError:
        pass
    finally:
        halt.set()
        textos.put(None)
        if out:
            out.write("0\n")
            out.close()


def say(text, levels, fluxo=False):
    def connect():
        s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        s.connect(SOCK)
        return s

    try:
        s = connect()
    except OSError:
        subprocess.Popen([PYTHON, os.path.abspath(__file__), "serve"],
                         start_new_session=True,
                         stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        for _ in range(100):
            time.sleep(0.05)
            try:
                s = connect()
                break
            except OSError:
                continue
        else:
            sys.exit("draco tts: server did not start")
    def mandar(**m):
        s.sendall((json.dumps(m) + "\n").encode())
    if fluxo:
        def ler():
            try:
                for l in sys.stdin:
                    mandar(text=l.strip())
                mandar(fim=True)
            except OSError:   # replaced by a newer speech
                pass
        mandar(levels=levels, fluxo=True)
        threading.Thread(target=ler, daemon=True).start()
    else:
        mandar(text=text, levels=levels)
    s.recv(16)  # returns when playback ends


if __name__ == "__main__":
    args = sys.argv[1:]
    if args[:1] == ["serve"]:
        serve()
    elif args[:1] == ["say"]:
        levels = None
        if args[1:2] == ["--levels"]:
            levels, args = args[2], args[2:]
        say(" ".join(args[1:]), levels, fluxo=args[1:] == ["--fluxo"])
    else:
        sys.exit(__doc__)
