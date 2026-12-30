"""Telegram, Google e Canva de mentira num servidor local, para os testes dos plugins."""
import http.server
import json
import re
import threading
import time
import urllib.parse as U

T = {"updates": [], "enviados": [], "chaves": {"123456:" + "A" * 35}, "leitores": 0, "max_leitores": 0}
G = {"arquivos": {}, "email": "ana@exemplo.com", "tokens": 0, "revogado": False, "picker": "", "escopo": "https://www.googleapis.com/auth/drive.file", "pedidos": []}
C = {"valido": "", "n": 0, "chamadas": [], "renova": "", "sse": True, "registros": []}
FERRAMENTAS = [
    {"name": "search-designs", "description": "Procura designs", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": True}},
    {"name": "generate-design", "description": "Cria um design", "inputSchema": {"type": "object"}, "annotations": {"readOnlyHint": False, "destructiveHint": False}},
    {"name": "delete-asset", "description": "Apaga", "inputSchema": {"type": "object"}, "annotations": {}},
]


def arquivo(ident, nome, mime="text/plain", marca=False, dados=b"oi", edita=True):
    G["arquivos"][ident] = {"id": ident, "name": nome, "mimeType": mime, "modifiedTime": "2026-01-01T00:00:00Z", "webViewLink": "https://drive/x",
                            "capabilities": {"canEdit": edita}, "appProperties": {"simbaAgentes": "1"} if marca else {}, "trashed": False, "_d": dados}


class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_a):
        pass

    def r(self, corpo, cod=200, tipo="application/json", **cab):
        b = corpo if isinstance(corpo, bytes) else json.dumps(corpo).encode()
        self.send_response(cod)
        self.send_header("Content-Type", tipo)
        self.send_header("Content-Length", str(len(b)))
        for k, v in cab.items():
            self.send_header(k.replace("_", "-"), v)
        self.end_headers()
        self.wfile.write(b)

    def tudo(self):
        n = int(self.headers.get("Content-Length") or 0)
        self.corpo = self.rfile.read(n)
        u = U.urlparse(self.path)
        self.cam, self.q = u.path, dict(U.parse_qsl(u.query))
        if self.cam.startswith("/bot") or self.cam.startswith("/file/bot"):
            return self.telegram()
        if self.cam in ("/register", "/token", "/mcp"):
            return self.canva()
        return self.google()
    do_GET = do_POST = do_PUT = do_PATCH = tudo

    # ── Telegram ──
    def telegram(self):
        if self.cam.startswith("/file/"):
            return self.r(b"conteudo-da-foto", tipo="image/jpeg")
        chave, met = self.cam[4:].split("/", 1)
        if chave not in T["chaves"]:
            return self.r({"ok": False, "error_code": 401}, 401)
        multi = "multipart" in (self.headers.get("Content-Type") or "")
        d = {} if multi else dict(U.parse_qsl(self.corpo.decode()))
        if met == "getMe":
            return self.r({"ok": True, "result": {"username": "teste_bot"}})
        if met == "getUpdates":
            T["leitores"] += 1
            T["max_leitores"] = max(T["max_leitores"], T["leitores"])
            fim = time.time() + min(int(d.get("timeout", 0)), 1)
            desde = int(d.get("offset") or 0)
            while not (us := [u for u in T["updates"] if u["update_id"] >= desde]) and time.time() < fim:
                time.sleep(0.03)
            T["leitores"] -= 1
            return self.r({"ok": True, "result": us})
        if met == "getFile":
            return self.r({"ok": True, "result": {"file_path": "photos/f.jpg"}})
        T["enviados"].append((met, self.corpo if multi else d))
        if met == "sendPhoto" and b"ruim.png" in self.corpo:
            return self.r({"ok": False, "description": "PHOTO_INVALID_DIMENSIONS"}, 400)
        return self.r({"ok": True, "result": {"message_id": len(T["enviados"])}})

    # ── Google ──
    def google(self):
        c, q = self.cam, self.q
        G["pedidos"].append((self.command, self.path))
        if c == "/gtoken":
            d = dict(U.parse_qsl(self.corpo.decode()))
            if d["grant_type"] == "refresh_token" and G["revogado"]:
                return self.r({"error": "invalid_grant"}, 400)
            G["tokens"] += 1
            r = {"access_token": f"g{G['tokens']}", "expires_in": 3600, "scope": G["escopo"]}
            return self.r(dict(r, refresh_token="rg") if d["grant_type"] == "authorization_code" else r)
        if not (self.headers.get("Authorization") or "").startswith("Bearer g") and c != "/subir":
            return self.r({}, 401)
        A = G["arquivos"]
        lim = {k: v for k, v in (A.get(c.split("/")[4]) or {}).items() if k != "_d"} if c.startswith("/drive/v3/files/") else {}
        if c == "/drive/v3/about":
            return self.r({"user": {"displayName": "Ana", "emailAddress": G["email"]}})
        if c == "/drive/v3/files" and self.command == "GET":
            pasta = "mimeType='application/vnd.google-apps.folder'" in q["q"]
            assert "simbaAgentes" in q["q"], "busca sem a marca enxergaria o backup"
            return self.r({"files": [{k: v for k, v in f.items() if k != "_d"} for f in A.values() if f["appProperties"].get("simbaAgentes")
                                     and not f["trashed"] and (f["mimeType"].endswith("folder") == pasta)]})
        if c == "/drive/v3/files":
            d = json.loads(self.corpo)
            arquivo("pasta-nova-1", d["name"], d["mimeType"], True)
            return self.r({"id": "pasta-nova-1"})
        if c.startswith("/upload/drive/v3/files"):
            d = json.loads(self.corpo or b"{}")
            i = c.split("/")[5] if self.command == "PATCH" else f"arquivo-novo-{len(A)}"
            if self.command == "POST":
                arquivo(i, d["name"], d.get("mimeType", "x/y"), bool(d.get("appProperties")))
                A[i]["parents"] = d["parents"]
            return self.r({}, Location=f"http://{self.headers['Host']}/subir?i={i}")
        if c == "/subir":
            A[q["i"]]["_d"] = self.corpo
            return self.r({k: v for k, v in A[q["i"]].items() if k != "_d"})
        if not lim:
            return self.r({"error": {}}, 404)
        if c.endswith("/export"):
            return self.r(("exportado " + q["mimeType"]).encode(), tipo="x/y")
        return self.r(A[lim["id"]]["_d"], tipo="x/y") if q.get("alt") == "media" else self.r(lim)

    # ── Canva ──
    def canva(self):
        if self.cam == "/register":
            C["registros"].append(json.loads(self.corpo))
            return self.r({"client_id": "cli"}, 201)
        if self.cam == "/token":
            d = dict(U.parse_qsl(self.corpo.decode()))
            if d["grant_type"] == "refresh_token" and d["refresh_token"] != C["renova"]:
                return self.r({"error": "invalid_grant"}, 400)
            C["n"] += 1
            C["valido"], C["renova"] = f"c{C['n']}", f"r{C['n']}"
            time.sleep(0.05)
            return self.r({"access_token": C["valido"], "refresh_token": C["renova"], "expires_in": 3600})
        if self.headers.get("Authorization") != "Bearer " + C["valido"]:
            return self.r({}, 401)
        m = json.loads(self.corpo)
        if m["method"] != "initialize" and self.headers.get("Mcp-Session-Id") != "s1":
            return self.r({}, 400)
        if "id" not in m:
            return self.r(b"", 202)
        if m["method"] == "tools/list":
            cur = m["params"].get("cursor")
            res = {"tools": FERRAMENTAS[2:]} if cur else {"tools": FERRAMENTAS[:2], "nextCursor": "2"}
        elif m["method"] == "tools/call":
            C["chamadas"].append(m["params"])
            if m["params"]["arguments"].get("ruim"):
                return self.r({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32602, "message": "Invalid params"}})
            res = {"content": [{"type": "text", "text": "feito: " + m["params"]["name"]}]}
        else:
            res = {"protocolVersion": "2025-06-18"}
        r = {"jsonrpc": "2.0", "id": m["id"], "result": res}
        if C["sse"]:
            aviso = {"jsonrpc": "2.0", "method": "notifications/progress"}
            return self.r(f"event: message\ndata: {json.dumps(aviso)}\n\nevent: message\ndata: {json.dumps(r)}\n\n".encode(),
                          tipo="text/event-stream", Mcp_Session_Id="s1")
        return self.r(r, Mcp_Session_Id="s1")


def ligar(X):
    """Sobe o servidor e aponta os motores de `plugins_mais` para ele."""
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
    srv.daemon_threads = True
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    b = f"http://127.0.0.1:{srv.server_port}"
    X.Telegram.API = b
    X.GoogleDrive.API, X.GoogleDrive.TOKEN = b, b + "/gtoken"
    X.GoogleDrive._credencial = lambda s: {"client_id": "id", "client_secret": "seg"}
    X.Canva.BASE, X.Canva.MCP = b, b + "/mcp"
    return b


def aprovar(url, **extra):
    """Faz o papel do navegador: a pessoa aprovou e a página volta para o programa."""
    import urllib.request
    q = dict(U.parse_qsl(U.urlparse(url).query))
    assert q["code_challenge_method"] == "S256" and re.fullmatch(r"http://127\.0\.0\.1:\d+/callback", q["redirect_uri"])
    alvo = q["redirect_uri"] + "?" + U.urlencode({"state": q["state"], **({} if "error" in extra else {"code": "abc"}), **extra})
    with urllib.request.urlopen(alvo) as r:
        return r.read().decode()


def mensagem(uid, texto="", de=42, **k):
    return {"update_id": uid, "message": {"message_id": uid, "date": int(time.time()), "chat": {"id": de, "type": "private"},
                                          "from": {"id": de, "first_name": "Ana"}, "text": texto, **k}}
