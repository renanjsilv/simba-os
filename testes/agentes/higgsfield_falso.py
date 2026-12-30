#!/usr/bin/env python3
"""Imita o programa `higgsfield` 1.2.5 (respostas copiadas do verdadeiro em 2026-12-30), sem rede.
Estado em $HOME/hf.json: {"login","espacos","espaco","creditos","jobs","falha"}."""
import json, os, pathlib, subprocess, sys, tempfile, time  # noqa: E401
E = pathlib.Path(os.environ["HOME"]) / "hf.json"
d = json.loads(E.read_text()) if E.exists() else {}
a = [x for x in sys.argv[1:] if x != "--json"]
with open(E.with_name("hf.log"), "a") as f:
    f.write(json.dumps(sys.argv[1:]) + "\n")


def gravar():
    t = E.with_name(f"hf.{os.getpid()}"); t.write_text(json.dumps(d)); t.replace(E)  # noqa: E702


def sair(msg, rc):
    print(msg, file=sys.stderr); sys.exit(rc)  # noqa: E702


def op(n):
    return a[a.index(n) + 1] if n in a else None


if a[:2] == ["auth", "login"]:
    p = tempfile.mkdtemp(prefix="higgsfield-auth-", dir=os.environ["HOME"]) + "/sign-in.html"
    open(p, "w").write('<!doctype html><html><head><meta http-equiv="refresh" content="0;url=https://clerk.higgsfield.ai/oauth/authorize?a=1&amp;b=2"></head></html>')
    print("Opening browser for authentication...\nIf browser does not open, open this file in your browser: file://" + p, flush=True)
    subprocess.run(["xdg-open", "file://" + p])
    while not E.with_name("aprovado").exists():
        time.sleep(0.05)
    d = json.loads(E.read_text()) if E.exists() else {}
    d["login"] = True; gravar(); print("Successfully authenticated."); sys.exit(0)  # noqa: E702
if a[:2] == ["auth", "logout"]:
    d["login"] = False; gravar(); sys.exit(0)  # noqa: E702
if not d.get("login"):
    sair("Error: Not authenticated.\nHint: Run: higgsfield auth login", 2)
if a[:2] == ["workspace", "list"]:
    print(json.dumps(d.get("espacos") or [{"id": "e-1", "name": None, "plan_type": "free", "credits": 0, "is_selected": False}])); sys.exit()  # noqa: E702
if a[:2] == ["workspace", "set"]:
    d["espaco"] = a[2]; gravar(); print("Selected workspace: " + a[2]); sys.exit()  # noqa: E702
if not d.get("espaco"):
    sair("Error: No workspace selected.\nHint: Run: higgsfield workspace set <workspace_id>", 4)
if a[:2] == ["account", "status"]:
    print(json.dumps({"email": "ana@exemplo.com", "credits": d.get("creditos", 0), "subscription_plan_type": d.get("plano", "free")}))
elif a[:2] == ["generate", "cost"]:
    print(json.dumps({"credits": {"seedance_2_5": 7, "kling3_0_turbo": 1.5}.get(a[2], 4) * int(op("--duration") or 5)}))
elif a[:2] == ["generate", "create"]:
    if d.get("falha"):
        sair("Error: " + d["falha"], 1)
    if op("--start-image") and not os.path.isfile(op("--start-image")):
        sair("Error: file not found", 1)
    j = f"job-{len(d.get('jobs', {})) + 1:04d}"
    d.setdefault("jobs", {})[j] = 0; d["creditos"] = d.get("creditos", 0) - 7.5; gravar(); print(json.dumps([j]))  # noqa: E702
elif a[:2] == ["generate", "get"]:
    n = d["jobs"][a[2]] = d["jobs"][a[2]] + 1; gravar()  # noqa: E702
    st = "queued" if n < 2 else "in_progress" if n < 3 else d.get("fim", "completed")
    print(json.dumps({"id": a[2], "status": st, "result_url": "https://cdn.exemplo/v.mp4" if st == "completed" else None}))
else:
    sair("Error: unknown command", 1)
