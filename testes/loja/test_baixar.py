#!/usr/bin/env python3
"""Downloads da Loja contra servidores locais: inteiro, sem faixas, espelho adulterado, queda no
meio, cancelamento, e vitrine guardada. Uso: test_baixar.py"""
import hashlib, http.server, json, os, sys, tempfile, threading, time, unittest
sys.dont_write_bytecode = True
TMP = tempfile.mkdtemp(); os.environ["XDG_CACHE_HOME"] = TMP
sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../pacotes/simba-apps/raiz/usr/share/simba-apps/loja"))
import baixar as b, fontes as f  # noqa: E402
D, X = os.urandom(30 << 20), os.urandom(30 << 20)
S = hashlib.sha256(D).hexdigest(); P = TMP + "/p.bin"; caido = [0]


def serv(dados, faixa=True, cai=False):
    class H(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"
        def log_message(*a): pass
        def do_GET(s):
            fora = lambda: cai and time.time() < caido[0]
            if fora(): s.close_connection = True; return
            r = s.headers.get("Range")
            if r and faixa:
                a, z = map(int, r[6:].split("-")); q = dados[a:z + 1]; s.send_response(206)
                s.send_header("Content-Range", f"bytes {a}-{z}/{len(dados)}")
            else: q = dados; s.send_response(200)
            s.send_header("Content-Length", str(len(q))); s.end_headers()
            for i in range(0, len(q), 65536):
                if fora(): s.close_connection = True; return
                s.wfile.write(q[i:i + 65536]); time.sleep(.004)
    h = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H); h.handle_error = lambda *a: 0
    threading.Thread(target=h.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{h.server_port}/a.apk"


class Baixar(unittest.TestCase):
    def setUp(self): self.e = f.enderecos
    def tearDown(self): f.enderecos = self.e
    def test_inteiro(self):
        v = []; self.assertTrue(b.em_pedacos([serv(D)], P, "t", lambda n, t: v.append(n)))
        self.assertEqual(f._sha256(P), S); self.assertEqual(v, sorted(v)); self.assertEqual(v[-1], len(D))
    def test_sem_faixas_usa_o_simples(self):
        u = serv(D, False); self.assertFalse(b.em_pedacos([u], P, "t"))
        f.baixar_arquivo(u, TMP + "/q", S); self.assertEqual(f._sha256(TMP + "/q"), S)
    def test_espelho_adulterado(self):
        bom, ruim = serv(D), serv(X); f.enderecos = lambda u: [bom, ruim]
        f.baixar_arquivo(bom, TMP + "/r", S); self.assertEqual(f._sha256(TMP + "/r"), S)
        with self.assertRaises(f.ErroFonte): f.baixar_arquivo(ruim, TMP + "/s", S)
        self.assertFalse(os.path.exists(TMP + "/s"))
    def test_queda_no_meio(self):
        u = serv(D, cai=True); threading.Timer(.3, lambda: caido.__setitem__(0, time.time() + 4)).start()
        t = time.time(); self.assertTrue(b.em_pedacos([u], P, "t")); self.assertEqual(f._sha256(P), S); self.assertGreater(time.time() - t, 3)
    def test_cancelar(self):
        t = time.time()
        with self.assertRaises(InterruptedError): f.baixar_arquivo(serv(D), TMP + "/c", S, None, lambda: time.time() - t > .2)
        self.assertFalse(os.path.exists(TMP + "/c.parcial")); self.assertLess(time.time() - t, 2)
    def test_ritmo(self):
        r = f.Ritmo(); self.assertEqual(r.texto(0, 100 << 20), ""); time.sleep(1.1)
        self.assertRegex(r.texto(2 << 20, 100 << 20), r"^1,\d MB/s · ")
    def test_vitrine_guardada(self):
        n = [0]
        def ficha(i): n[0] += 1; return {"id": i, "v": n[0]}
        f._ficha = ficha; f.CACHE.mkdir(parents=True, exist_ok=True); l = ["a", "b", "c"]
        (f.CACHE / "x.json").write_text(json.dumps({"t": time.time() - 2 * 86400, "pacotes": l, "apps": [{"id": "a", "v": "velha"}]}))
        self.assertEqual(f.colecao_mista("x", l)[0]["v"], "velha"); time.sleep(.4)
        self.assertNotEqual(f.colecao_mista("x", l)[0]["v"], "velha")


if __name__ == "__main__": unittest.main()
