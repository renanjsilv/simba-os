#!/usr/bin/env python3
"""A janela do chat cabe na tela em qualquer largura? Abre a vitrine (VITRINE_MEDIR) num compositor
invisível de cada largura, com resposta, imagem lida, limite de uso e Detalhes abertos; falha se algo cortar.
uso: larguras.py [largura…]   fotos em /tmp/larguras"""
import concurrent.futures, os, sys, time
sys.path.insert(0, os.path.expanduser("~/Work/simba-compositor/testes"))
import ambiente
AQUI = os.path.dirname(os.path.abspath(__file__)); FOTOS = "/tmp/larguras"; os.makedirs(FOTOS, exist_ok=True)
CASOS = [(int(l), letra) for l in (sys.argv[1:] or (640, 800, 900, 1024, 1200, 1366, 1600, 1920)) for letra in ("0.7273", "1")]
def caso(c):
    l, letra = c; s = ambiente.Simba(tamanho=f"{l}x768"); nome = f"{FOTOS}/{l}-{letra}"
    try:
        with open(nome + ".txt", "w") as f:
            import subprocess
            subprocess.run([sys.executable, AQUI + "/vitrine.py"], stdout=f, stderr=subprocess.STDOUT, timeout=50, env={**s.env, "GSK_RENDERER": "cairo",
                "VITRINE_LETRA": letra, "VITRINE_USO": "0.51", "VITRINE_MEDIR": os.environ.get("VITRINE_MEDIR", "1"), "VITRINE_CONVERSAS": "1", "VITRINE_TEMA": "escuro", "VITRINE_EXPANDIR": "1",
                "VITRINE_FIXTURE": "claude-ferramenta.ndjson", "VITRINE_ACAO": os.environ.get("ACAO", "agente"), "VITRINE_IMAGEM": "/tmp/larga.png", "VITRINE_TAM": f"{l}x736", "VITRINE_AGENTE": "claude",
                "VITRINE_MAX": "1", "VITRINE_FOTOS": f"4:{nome}.png", "VITRINE_DURACAO": "9"})
        t = open(nome + ".txt").read(); return letra, [x for x in t.split("\n") if x.startswith(("ok  ", "CORTA"))] or ["CORTA sem medida: " + t[-600:]]
    finally:
        s.fechar()
with concurrent.futures.ThreadPoolExecutor(4) as ex: r = list(ex.map(caso, CASOS))
for letra, l in r:
    for x in l: print(x, "letra", letra)
sys.exit(any(x.startswith("CORTA") for _, l in r for x in l))
